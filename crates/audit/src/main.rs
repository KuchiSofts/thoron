// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! thoron-audit: security checks of upstream changes and releases, one subcommand per check.

use std::io::{self, Write};
use std::process::ExitCode;

use thoron_audit::{audit_diff, binary_policy, chrome_watch, compare_release, crx_id, patch_delta};

/// The usage line argparse would write for the six checks, before the overview.
const USAGE_LINE: &str =
    "usage: thoron-audit [-h] {audit-diff,patch-delta,crx-id,binary-policy,compare-release,chrome-watch} ...";

const USAGE: &str = "\
Security checks that run before every upstream merge and before every release. They only read; they never run
anything from the code or archives they inspect.

Usage:
    thoron-audit audit-diff REPO BASE TARGET [--section files|hosts|patterns|security|all] [--json] [--strict]
    thoron-audit patch-delta REPO BASE TARGET [PATH ...] [--show] [--json]
    thoron-audit crx-id FILE.crx [--expect EXTENSION_ID]
    thoron-audit binary-policy [--root .] [--allowlist tools/audit/binary_allowlist.txt]
    thoron-audit compare-release RELEASE.zip INSTALL_DIR [--strict]
    thoron-audit chrome-watch --feed-json FILE [--upstream source/UPSTREAM.json] [--blog-xml FILE] [--json] [--issue-body FILE] [--fail-on-update]
Each check explains itself with -h.";

type Tool = fn(&[String], &mut dyn Write, &mut dyn Write) -> i32;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args_os()
        .skip(1)
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    let Some(command) = args.first() else {
        eprintln!("{USAGE_LINE}\nthoron-audit: which check?\n\n{USAGE}");
        return ExitCode::from(2);
    };
    let tool: Tool = match command.as_str() {
        "audit-diff" => audit_diff::main,
        "patch-delta" => patch_delta::main,
        "crx-id" => crx_id::main,
        "binary-policy" => binary_policy::main,
        "compare-release" => compare_release::main,
        "chrome-watch" => chrome_watch::main,
        "-h" | "--help" => {
            println!("{USAGE_LINE}\n\n{USAGE}");
            return ExitCode::SUCCESS;
        }
        other => {
            eprintln!("{USAGE_LINE}\nthoron-audit: unknown check {other}\n\n{USAGE}");
            return ExitCode::from(2);
        }
    };
    let (stdout, stderr) = (io::stdout(), io::stderr());
    let (mut out, mut err) = (io::BufWriter::new(stdout.lock()), stderr.lock());
    let code = tool(&args[1..], &mut out, &mut err);
    let _ = out.flush();
    ExitCode::from(u8::try_from(code).unwrap_or(1))
}
