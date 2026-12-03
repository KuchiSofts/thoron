// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! thoron-legal: the patch licence inventory, the patches' Origin/Author/License lines, and the check that patches
//! without a licence are withheld.

use std::io::{self, Write};
use std::path::PathBuf;
use std::process::ExitCode;

use thoron_common::paths::repository;
use thoron_legal::{headers, licenses, unlicensed};
use thoron_pytext::args::{parse, ArgError, Options, Spec};

const USAGE: &str = "\
Thoron's licence tools for the upstream patch series.

Usage:
    thoron-legal patch-licenses --tree <upstream tree> --credits CREDITS.md
        --research tools/legal/patch_origins.tsv [--source <upstream tag>] --out docs/legal/PATCH_LICENSES.md
    thoron-legal patch-headers lint --tree <upstream tree> --research tools/legal/patch_origins.tsv
    thoron-legal patch-headers add --tree <upstream tree> --credits CREDITS.md --research tools/legal/patch_origins.tsv
    thoron-legal unlicensed-patches check [--repo <repository>] [--tree <series tree>] [--release]

thoron-legal <command> --help tells more about each.";

const PATCH_LICENSES: &str = "\
Licence inventory of every patch in an upstream patch series (ROADMAP L.1).

Priority: `Origin:` / `License:` header lines in the patch; otherwise our audited research row
(`--research`, a TSV: patch, origin, license, evidence); otherwise the patch's row in
`docs/PATCHES.md`, matched against the project/licence table in `CREDITS.md`; otherwise UNKNOWN.
A patch that draws on a project whose licence is not yet confirmed stays UNKNOWN (never guessed);
one whose author publishes no licence at all is NOT STATED.
    thoron-legal patch-licenses --tree <upstream tree> --credits CREDITS.md \\
        --research tools/legal/patch_origins.tsv --out docs/legal/PATCH_LICENSES.md
Exit status 1 while any patch is UNKNOWN or NOT STATED, or a research row names a patch not in the series.

    --source     what the series is, for the inventory's first lines (default: the upstream patch series)
    --research   audited origins TSV (tools/legal/patch_origins.tsv)";

const PATCH_HEADERS: &str = "\
Origin, Author and License lines in every patch of the series (ROADMAP S.7).

`lint` names every patch whose text before the first diff lacks one of the three lines, and every
header whose licence differs from the audited research. `add` writes the lines into patches that have
none, from the research in tools/legal/patch_origins.tsv; an existing header is never changed.
    thoron-legal patch-headers lint --tree <upstream tree> --research tools/legal/patch_origins.tsv
    thoron-legal patch-headers add --tree <upstream tree> --credits CREDITS.md --research tools/legal/patch_origins.tsv";

const UNLICENSED_PATCHES: &str = "\
The patches whose authors publish no licence stay out of the published source (ROADMAP L.1).

Four records must agree, and `check` names every place where they do not:
    docs/legal/PATCH_LICENSES.md       the inventory: its rows marked NOT STATED are the patches without a licence
    tools/legal/patch_origins.tsv      the research: NOT STATED there and in the inventory for the same patches
    source/UPSTREAM.json, overlay/     each of them is withheld (recorded by hash only) and not in the overlay;
                                       nothing else is withheld except the files in OTHER_WITHHELD
    docs/legal/UNLICENSED_PATCHES.md   each of them has a section with the decision
A row marked UNKNOWN is a problem too. With `--tree` the patch series is read as well: every patch has a row
in the inventory, and a patch header says NOT STATED for exactly these patches. With `--release` a patch that
still has no licence is itself a problem, because a release may not carry it.
    thoron-legal unlicensed-patches check [--repo <repository>] [--tree <series tree>] [--release]
Exit status: 0 the records agree, 1 they do not.

    --repo      the repository (default: the one that holds the current folder)
    --tree      the patch series' tree; its patches and headers are read too
    --release   a patch that still has no licence is a problem";

fn refuse(text: &str, usage: &str) -> ExitCode {
    eprintln!("thoron-legal: {text}\n\n{usage}");
    ExitCode::from(2)
}

fn fail(text: &str) -> ExitCode {
    eprintln!("thoron-legal: {text}");
    ExitCode::from(1)
}

fn say_all(lines: &[String], to_stderr: bool) {
    for line in lines {
        if to_stderr {
            eprintln!("{line}");
        } else {
            println!("{line}");
        }
    }
}

/// The options of a command, or the exit status when they end the program (help or a usage error).
fn options(args: &[String], specs: &[Spec], usage: &str) -> Result<Options, ExitCode> {
    match parse(args, specs) {
        Ok(options) => Ok(options),
        Err(ArgError::Help) => {
            println!("{usage}");
            Err(ExitCode::SUCCESS)
        }
        Err(ArgError::Usage(text)) => Err(refuse(&text, usage)),
    }
}

/// The values of options that must be given, in their order.
fn required<'o>(options: &'o Options, names: &[&str], usage: &str) -> Result<Vec<&'o str>, ExitCode> {
    names
        .iter()
        .map(|name| match options.required(name) {
            Ok(value) => Ok(value),
            Err(ArgError::Usage(text)) => Err(refuse(&text, usage)),
            Err(ArgError::Help) => Err(ExitCode::SUCCESS),
        })
        .collect()
}

fn patch_licenses(args: &[String]) -> Result<ExitCode, ExitCode> {
    let specs = [
        Spec::value("--tree"),
        Spec::value("--credits"),
        Spec::value("--out"),
        Spec::value("--source"),
        Spec::value("--research"),
    ];
    let options = options(args, &specs, PATCH_LICENSES)?;
    let given = required(&options, &["--tree", "--credits", "--out"], PATCH_LICENSES)?;
    let (tree, credits, out) = (
        PathBuf::from(given[0]),
        PathBuf::from(given[1]),
        PathBuf::from(given[2]),
    );
    let source = options.value("--source").unwrap_or("the upstream patch series");
    let research = options.value("--research").map(PathBuf::from);
    match licenses::run(&tree, &credits, &out, source, research.as_deref()) {
        Ok((lines, code)) => {
            say_all(&lines, false);
            Ok(ExitCode::from(code))
        }
        Err(text) => Err(fail(&text)),
    }
}

fn patch_headers(args: &[String]) -> Result<ExitCode, ExitCode> {
    let Some((command, rest)) = args.split_first() else {
        return Err(refuse("lint or add is needed", PATCH_HEADERS));
    };
    let mut specs = vec![Spec::value("--tree"), Spec::value("--research")];
    match command.as_str() {
        "lint" => {}
        "add" => specs.push(Spec::value("--credits")),
        "-h" | "--help" => {
            println!("{PATCH_HEADERS}");
            return Ok(ExitCode::SUCCESS);
        }
        other => return Err(refuse(&format!("unknown command {other}; lint or add"), PATCH_HEADERS)),
    }
    let options = options(rest, &specs, PATCH_HEADERS)?;
    let names: &[&str] = if command == "add" {
        &["--tree", "--research", "--credits"]
    } else {
        &["--tree", "--research"]
    };
    let given = required(&options, names, PATCH_HEADERS)?;
    let (tree, research) = (PathBuf::from(given[0]), PathBuf::from(given[1]));
    if command == "lint" {
        return match headers::run_lint(&tree, &research) {
            Ok((problems, line, code)) => {
                say_all(&problems, true);
                println!("{line}");
                Ok(ExitCode::from(code))
            }
            Err(text) => Err(fail(&text)),
        };
    }
    let credits = PathBuf::from(given[2]);
    match headers::run_add(&tree, &credits, &research, &mut io::stderr()) {
        Ok(line) => {
            println!("{line}");
            Ok(ExitCode::SUCCESS)
        }
        Err(text) => Err(fail(&text)),
    }
}

fn unlicensed_patches(args: &[String]) -> Result<ExitCode, ExitCode> {
    match args.first().map(String::as_str) {
        Some("check") => {}
        Some("-h" | "--help") => {
            println!("{UNLICENSED_PATCHES}");
            return Ok(ExitCode::SUCCESS);
        }
        _ => return Err(refuse("check is needed", UNLICENSED_PATCHES)),
    }
    let specs = [Spec::value("--repo"), Spec::value("--tree"), Spec::flag("--release")];
    let options = options(&args[1..], &specs, UNLICENSED_PATCHES)?;
    let repo = options.value("--repo").map_or_else(repository, PathBuf::from);
    let tree = options.value("--tree").map(PathBuf::from);
    match unlicensed::check(&repo, tree.as_deref(), options.flag("--release")) {
        Ok((bare, found)) => {
            let problems: Vec<String> = found.iter().map(|p| format!("unlicensed_patches: {p}")).collect();
            say_all(&problems, true);
            println!(
                "unlicensed patches: {} without a licence, {} problem(s)",
                bare.len(),
                found.len()
            );
            Ok(ExitCode::from(u8::from(!found.is_empty())))
        }
        Err(text) => Err(fail(&text)),
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some((command, rest)) = args.split_first() else {
        return refuse("a command is needed", USAGE);
    };
    let done = match command.as_str() {
        "patch-licenses" => patch_licenses(rest),
        "patch-headers" => patch_headers(rest),
        "unlicensed-patches" => unlicensed_patches(rest),
        "-h" | "--help" => {
            println!("{USAGE}");
            return ExitCode::SUCCESS;
        }
        other => return refuse(&format!("unknown command {other}"), USAGE),
    };
    let _ = io::stdout().flush();
    done.unwrap_or_else(|code| code)
}
