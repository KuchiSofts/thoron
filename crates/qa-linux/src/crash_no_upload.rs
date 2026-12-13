// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! `thoron-qa-linux crash-no-upload`: checks that a deliberate tab crash (`chrome://crash`) writes a local Crashpad
//! minidump on a fresh throwaway profile and uploads nothing to any crash server (docs/qa/CRASH_TRIAGE.md, section 1).

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use regex::Regex;
use thoron_common::pyargs::{Kind, Opt};
use thoron_qa::error::{Error, Result};
use thoron_qa::files;

use crate::cli;
use crate::machine;
use crate::netlog::{self, Hooks};

pub const DOC: &str = "\
Verify that a deliberate renderer crash writes a local minidump and uploads nothing (docs/qa/CRASH_TRIAGE.md,
section 1).

Starts the browser on a fresh throwaway profile with Chromium's network log enabled, opens chrome://crash, waits
for Crashpad to write a dump, closes the browser, and verifies:
  1. At least one .dmp file was written under Crashpad/reports (Windows) or Crash Reports (Linux).
  2. The network log contains no crash-report upload URL and no non-loopback HTTP POST request.

The throwaway profile (including the minidump) is always deleted before returning.

    thoron-qa-linux crash-no-upload --browser <thoron.exe> --work <scratch folder> [--wait 15]
";

const CRASH_UPLOAD_MARKERS: &[&str] = &[
    "clients2.google.com/cr/report",
    "clients2.google.com/cr/staging_report",
    "crash2.googleapis.com",
    "crashlytics.com",
    "/cr/report",
    "crash-reports",
];

fn regex(pattern: &str, slot: &'static OnceLock<Regex>) -> &'static Regex {
    slot.get_or_init(|| Regex::new(pattern).expect("a fixed pattern"))
}

fn is_loopback_host(host: &str) -> bool {
    let h = host.to_ascii_lowercase();
    h == "localhost" || h == "127.0.0.1" || h == "[::1]" || h == "::1" || h.starts_with("127.")
}

/// Finds all `.dmp` / `.mdmp` files inside the profile's Crashpad / Crash Reports folders.
pub fn find_dumps(profile: &Path) -> Vec<PathBuf> {
    let candidates = [
        profile.join("Crashpad").join("reports"),
        profile.join("Crash Reports").join("pending"),
        profile.join("Crash Reports").join("completed"),
        profile.join("Crash Reports"),
    ];
    let mut found = Vec::new();
    for dir in candidates {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_file() {
                continue;
            }
            let lower = path
                .file_name()
                .map(|n| n.to_string_lossy().to_ascii_lowercase())
                .unwrap_or_default();
            if (lower.ends_with(".dmp") || lower.ends_with(".mdmp")) && !found.contains(&path) {
                found.push(path);
            }
        }
    }
    found.sort();
    found
}

/// Inspects a Chromium netlog JSON text for crash-report uploads:
/// - any URL/location matching known crash-report upload markers;
/// - any event carrying both `"method": "POST"` and a non-loopback HTTP(S) URL.
pub fn upload_findings(log_text: &str) -> Vec<String> {
    static URL_RE: OnceLock<Regex> = OnceLock::new();
    static POST_URL_RE: OnceLock<Regex> = OnceLock::new();
    static URL_POST_RE: OnceLock<Regex> = OnceLock::new();

    let url_re = regex(r#""(?:url|original_url|location)"\s*:\s*"(https?://[^"]+)""#, &URL_RE);
    let post_then_url = regex(
        r#""method"\s*:\s*"POST"[^\}]{0,400}"(?:url|original_url)"\s*:\s*"(https?://([^/:"?#]+)[^"]*)""#,
        &POST_URL_RE,
    );
    let url_then_post = regex(
        r#""(?:url|original_url)"\s*:\s*"(https?://([^/:"?#]+)[^"]*)"[^\}]{0,400}"method"\s*:\s*"POST""#,
        &URL_POST_RE,
    );

    let mut findings = Vec::new();
    for cap in url_re.captures_iter(log_text) {
        let url = &cap[1];
        let lower = url.to_ascii_lowercase();
        if CRASH_UPLOAD_MARKERS.iter().any(|m| lower.contains(m)) {
            let msg = format!("crash upload URL in netlog: {url}");
            if !findings.contains(&msg) {
                findings.push(msg);
            }
        }
    }
    for rx in [post_then_url, url_then_post] {
        for cap in rx.captures_iter(log_text) {
            let url = &cap[1];
            let host = &cap[2];
            if !is_loopback_host(host) {
                let msg = format!("non-loopback POST request during crash check: {url}");
                if !findings.contains(&msg) {
                    findings.push(msg);
                }
            }
        }
    }
    findings
}

#[derive(Clone, Debug)]
pub struct CheckArgs {
    pub browser: PathBuf,
    pub work: PathBuf,
    pub wait: f64,
    pub keep_log: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Outcome {
    pub build: Option<String>,
    pub dump_count: usize,
    pub findings: Vec<String>,
}

impl Outcome {
    pub fn passed(&self) -> bool {
        self.dump_count >= 1 && self.findings.is_empty()
    }
}

pub fn run_check(hooks: &Hooks, args: &CheckArgs, err: &mut dyn Write) -> Result<Outcome> {
    std::fs::create_dir_all(&args.work)?;
    let profile = files::mkdtemp("crash-check-", &args.work)?;
    let name = profile
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "crash-check".into());
    let log = profile.parent().unwrap_or(&args.work).join(format!("{name}.json"));

    let outcome = (|| -> Result<Outcome> {
        let mut line = vec![args.browser.display().to_string()];
        line.extend(netlog::start_args(&profile, true));
        line.push(format!("--log-net-log={}", log.display()));
        line.push("--net-log-capture-mode=Default".into());
        line.push(netlog::OWN_DOWNLOADS.into());
        line.push("chrome://crash".into());

        let mut proc = (hooks.spawn)(&line)?;
        (hooks.sleep)(args.wait);
        (hooks.stop)(&mut proc, &profile);
        (hooks.sleep)(2.0);

        let dumps = find_dumps(&profile);
        let text = if log.is_file() {
            files::read_text_lossy(&log)?
        } else {
            String::new()
        };
        if args.keep_log {
            let _ = writeln!(
                err,
                "crash-no-upload: raw log kept (never commit it): {}",
                log.display()
            );
        } else {
            let _ = std::fs::remove_file(&log);
        }
        if text.is_empty() {
            return Err(Error::Runtime("the browser wrote no network log".into()));
        }
        let build = netlog::build_of(&text);
        let findings = upload_findings(&text);
        Ok(Outcome {
            build,
            dump_count: dumps.len(),
            findings,
        })
    })();

    // Always delete the throwaway profile and any crash minidumps it wrote.
    let _ = std::fs::remove_dir_all(&profile);
    outcome
}

pub fn main_with(argv: &[String], hooks: &Hooks, out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    let opts = [
        Opt::new("--browser", Kind::Text)
            .required()
            .help("the browser program to run"),
        Opt::new("--work", Kind::Text)
            .required()
            .help("scratch folder for the throwaway profile and network log"),
        Opt::new("--wait", Kind::Float)
            .default("15")
            .help("seconds to let Crashpad write the dump before closing (default 15)"),
        Opt::new("--keep-log", Kind::Flag).help("keep the raw network log on disk (never commit it)"),
    ];
    let a = match cli::parse(&format!("{} crash-no-upload", cli::PROGRAM), DOC, &opts, argv, out, err) {
        Ok(a) => a,
        Err(code) => return code,
    };
    let wait = a.float("--wait").unwrap_or(15.0);
    if wait < 0.0 {
        let _ = writeln!(err, "crash-no-upload: --wait must not be negative");
        return 2;
    }
    let args = CheckArgs {
        browser: PathBuf::from(a.get("--browser").unwrap_or_default()),
        work: PathBuf::from(a.get("--work").unwrap_or_default()),
        wait,
        keep_log: a.flag("--keep-log"),
    };
    let outcome = match run_check(hooks, &args, err) {
        Ok(o) => o,
        Err(e) => return machine::stopped(err, &e),
    };
    if let Some(build) = &outcome.build {
        let _ = writeln!(out, "crash-no-upload: build {build}");
    }
    let _ = writeln!(out, "crash-no-upload: {} local dump(s) written", outcome.dump_count);
    if outcome.dump_count == 0 {
        let _ = writeln!(
            err,
            "crash-no-upload: no crash dump was written (Crashpad did not record chrome://crash)"
        );
    }
    for hit in &outcome.findings {
        let _ = writeln!(err, "crash-no-upload: {hit}");
    }
    if outcome.passed() {
        let _ = writeln!(out, "crash-no-upload: OK (local dump written, 0 upload requests)");
        0
    } else {
        let _ = writeln!(out, "crash-no-upload: FAIL");
        1
    }
}

pub fn cli(argv: &[String], out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    main_with(argv, &Hooks::default(), out, err)
}
