// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! Thoron's release build configuration (ROADMAP P2.17): upstream's args file for the platform with
//! Thoron's deliberate choices applied. `compose` writes each choice's reason next to its value; `check` refuses an
//! args file that differs from them or carries Google API keys. The full review is in docs/build/RELEASE_ARGS.md.

use std::path::PathBuf;

use regex::Regex;

use crate::py::{self, Failure, Result};
use thoron_common::pyargs::{Command, Opt, Parser};

pub const DESCRIPTION: &str = "\
Thoron's release build configuration (ROADMAP P2.17).

The release `args.gn` is upstream's args file for the platform with Thoron's deliberate
choices applied. Every choice that touches privacy or network contact is listed in DECISIONS, with
its reason; `compose` writes that reason next to the value, and `check` refuses an args file that
differs from them or carries Google API keys. The full review is in `docs/build/RELEASE_ARGS.md`.
    thoron-build release-args compose --upstream <upstream>/other/AVX2/win_AVX2_args.gn
        --platform win --source \"gz83 a6b4ebfd other/AVX2/win_AVX2_args.gn\" --out out/<dir>/args.gn
    thoron-build release-args check --args out/<dir>/args.gn --platform win";

pub const PLATFORMS: [&str; 2] = ["win", "linux"];
/// The program named in a composed file's first line. Deliberately this program, where the Python named its own
/// script path (which is gone); `compose` skips the line either way.
pub const TOOL: &str = "thoron-build release-args";

/// One deliberate choice.
#[derive(Debug, Clone, PartialEq)]
pub struct Decision {
    pub name: &'static str,
    /// GN literal.
    pub value: &'static str,
    pub platforms: &'static [&'static str],
    pub reason: &'static str,
}

const ALL: &[&str] = &PLATFORMS;

pub const DECISIONS: [Decision; 11] = [
    Decision {
        name: "enable_rlz",
        value: "false",
        platforms: ALL,
        reason: "Google's RLZ promotion-tracking library stays out; Chromium leaves it off for non-Google builds",
    },
    Decision {
        name: "enable_cdm_storage_id",
        value: "false",
        platforms: ALL,
        reason: "No per-device storage ID for DRM modules; without a private key it only read the machine ID",
    },
    Decision {
        name: "bundle_widevine_cdm",
        value: "false",
        platforms: ALL,
        reason: "Google's proprietary Widevine module is never shipped; Chromium downloads it when a site needs it",
    },
    Decision {
        name: "enable_widevine",
        value: "true",
        platforms: ALL,
        reason: "DRM video sites keep working; the module comes from Google's component updater only on demand",
    },
    Decision {
        name: "use_official_google_api_keys",
        value: "false",
        platforms: ALL,
        reason: "No Google API keys: sync, Google sign-in and other keyed Google services stay off",
    },
    Decision {
        name: "enable_reporting",
        value: "false",
        platforms: ALL,
        reason: "Web pages cannot make the browser send Reporting API or Network Error Logging reports",
    },
    Decision {
        name: "enable_hangout_services_extension",
        value: "false",
        platforms: ALL,
        reason: "No hidden component extension that gives Google Meet pages extra system information",
    },
    Decision {
        name: "disable_fieldtrial_testing_config",
        value: "true",
        platforms: ALL,
        reason: "No Google field-trial configuration compiled in; features keep their coded defaults",
    },
    Decision {
        name: "enable_downgrade_processing",
        value: "false",
        platforms: ALL,
        reason: "No start moves, deletes or replaces a profile because of a version (design 7.6a, call 1)",
    },
    // Thoron's public keys from the key ceremony (docs/release/KEYS.md, docs/release/keys/PUBLIC-KEYS.json)
    Decision {
        name: "thoron_update_public_key",
        value: "\"VfnqnfZ76GAmWa6V6UHYOoXcHLAKluq0TeqN+RvwvqI=\"",
        platforms: ALL,
        reason: "Thoron's update key: the built-in updater takes only an update.json it signed",
    },
    Decision {
        name: "thoron_adblock_resources_public_key",
        value: "\"lGdvmUJtZE+Lej3xAjNMkl3xiurR/94S9QTJ9YSGaw0=\"",
        platforms: ALL,
        reason: "Thoron adblock's resources key: only scriptlets and stand-ins it signed replace the shipped ones",
    },
];

fn args_error(message: impl Into<String>) -> Failure {
    Failure::new("ArgsError", message)
}

/// Google API keys and OAuth client IDs must never be set to a value in a release build.
fn is_key_arg(name: &str) -> bool {
    matches!(
        name,
        "google_api_key" | "google_default_client_id" | "google_default_client_secret"
    )
}

fn line_re() -> Regex {
    Regex::new(
        r"^(?P<name>[A-Za-z_][A-Za-z0-9_]*)[\s\x1c-\x1f]*=[\s\x1c-\x1f]*(?P<value>[^#]*?)[\s\x1c-\x1f]*(?:#.*)?$",
    )
    .expect("line")
}

pub fn decisions(platform: &str) -> Result<Vec<Decision>> {
    if !PLATFORMS.contains(&platform) {
        return Err(args_error(format!(
            "unknown platform {} (expected one of {})",
            py::repr(platform),
            PLATFORMS.join(", ")
        )));
    }
    Ok(DECISIONS
        .iter()
        .filter(|d| d.platforms.contains(&platform))
        .cloned()
        .collect())
}

/// name -> value of every assignment, in order; fails on an argument assigned twice.
pub fn parse(text: &str) -> Result<Vec<(String, String)>> {
    let re = line_re();
    let mut out: Vec<(String, String)> = Vec::new();
    for raw in py::splitlines(text) {
        let line = py::strip(raw);
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some(m) = re.captures(line) else {
            return Err(args_error(format!("cannot read args line: {}", py::repr(raw))));
        };
        let name = &m["name"];
        if out.iter().any(|(n, _)| n == name) {
            return Err(args_error(format!("{name} is assigned twice")));
        }
        out.push((name.to_string(), m["value"].to_string()));
    }
    Ok(out)
}

/// Upstream's args with Thoron's decisions applied (in place, or appended); idempotent.
pub fn compose(upstream: &str, platform: &str, source: &str) -> Result<String> {
    let wanted = decisions(platform)?;
    parse(upstream)?; // rejects duplicates and unreadable lines
    let re = line_re();
    let mut out = vec![
        format!("# Generated by {TOOL} from {source}. Do not edit; change DECISIONS in the tool instead."),
        "# Each '# Thoron:' comment is the reason for a deliberate choice (docs/build/RELEASE_ARGS.md).".to_string(),
    ];
    let mut seen: Vec<&str> = Vec::new();
    for raw in py::splitlines(upstream) {
        let line = py::strip(raw);
        if line == "# Thoron additions" {
            break; // a composed file: the additions are regenerated below
        }
        if line.starts_with("# Generated by ") || line.starts_with("# Each '# Thoron:'") || line.is_empty() {
            continue;
        }
        let m = if line.starts_with('#') { None } else { re.captures(line) };
        match m.and_then(|m| wanted.iter().find(|d| d.name == &m["name"])) {
            Some(d) => {
                out.push(format!("{} = {} # Thoron: {}", d.name, d.value, d.reason));
                seen.push(d.name);
            }
            None => out.push(py::rstrip(raw).to_string()),
        }
    }
    let missing: Vec<&Decision> = wanted.iter().filter(|d| !seen.contains(&d.name)).collect();
    if !missing.is_empty() {
        out.push("# Thoron additions".into());
        out.extend(
            missing
                .iter()
                .map(|d| format!("{} = {} # Thoron: {}", d.name, d.value, d.reason)),
        );
    }
    Ok(out.join("\n") + "\n")
}

/// Problems with a release args file: a decision missing or changed, or a Google key set.
pub fn check(text: &str, platform: &str) -> Result<Vec<String>> {
    let args = match parse(text) {
        Ok(args) => args,
        Err(failure) => return Ok(vec![failure.message]),
    };
    let mut problems = Vec::new();
    for d in decisions(platform)? {
        let have = args.iter().find(|(n, _)| n == d.name).map(|(_, v)| v.as_str());
        if have != Some(d.value) {
            problems.push(format!(
                "{} must be {} ({}); found {}",
                d.name,
                d.value,
                d.reason,
                have.unwrap_or("unset")
            ));
        }
    }
    for (name, value) in &args {
        if is_key_arg(name) && value != "\"\"" && value != "''" {
            problems.push(format!("{name} must not be set in a release build"));
        }
    }
    Ok(problems)
}

pub fn main(prog: &str, argv: &[String]) -> u8 {
    let options = |command: &str| {
        if command == "compose" {
            vec![
                Opt::value("--upstream").required(),
                Opt::value("--platform").required().choices(&PLATFORMS),
                Opt::value("--source")
                    .required()
                    .help("upstream ref and path, written into the header"),
                Opt::value("--out").required(),
            ]
        } else {
            vec![
                Opt::value("--args").required(),
                Opt::value("--platform").required().choices(&PLATFORMS),
            ]
        }
    };
    let commands = ["compose", "check"]
        .iter()
        .map(|name| Command {
            name,
            help: None,
            parser: Parser::new(format!("{prog} {name}"), "", options(name)),
        })
        .collect();
    let parser = Parser::new(prog, DESCRIPTION, Vec::new()).commands(Some("cmd"), true, commands);
    let a = match parser.parse(argv) {
        Ok(a) => a,
        Err(stop) => return stop.print() as u8,
    };
    let command = a.get("cmd").unwrap_or_default();
    let path = |name: &str| PathBuf::from(py::path_str(a.get(name).unwrap_or("")));
    let platform = a.get("--platform").unwrap_or("");
    let fail = |failure: Failure| -> u8 {
        if failure.is("ArgsError") || failure.is_os() || failure.name.starts_with("Unicode") {
            eprintln!("release_args: {failure}");
            2
        } else {
            crate::crash(&failure)
        }
    };
    if command == "compose" {
        let out = path("--out");
        let done = py::read_text(&path("--upstream"))
            .and_then(|upstream| compose(&upstream, platform, a.get("--source").unwrap_or("")))
            .and_then(|text| {
                if let Some(parent) = out.parent().filter(|p| !p.as_os_str().is_empty()) {
                    py::mkdirs(parent)?;
                }
                write_ascii(&out, &text)
            })
            .and_then(|()| decisions(platform));
        return match done {
            Ok(list) => {
                println!("wrote {} ({} Thoron decisions)", py::show(&out), list.len());
                0
            }
            Err(failure) => fail(failure),
        };
    }
    let problems = match py::read_text(&path("--args")).and_then(|text| check(&text, platform)) {
        Ok(problems) => problems,
        Err(failure) => return fail(failure),
    };
    for p in &problems {
        eprintln!("release_args: {p}");
    }
    if problems.is_empty() {
        println!("release args: OK");
        0
    } else {
        println!("release args: {} problem(s)", problems.len());
        1
    }
}

/// `write_text(text, encoding="ascii", newline="\n")`: the file is opened (emptied) first, so text outside ASCII
/// leaves it empty, with Python's UnicodeEncodeError.
fn write_ascii(path: &std::path::Path, text: &str) -> Result<()> {
    if let Some((i, c)) = text.chars().enumerate().find(|(_, c)| !c.is_ascii()) {
        py::write_bytes(path, b"")?;
        let code = c as u32;
        let shown = match code {
            0..=0xff => format!("'\\x{code:02x}'"),
            0x100..=0xffff => format!("'\\u{code:04x}'"),
            _ => format!("'\\U{code:08x}'"),
        };
        return Err(Failure::new(
            "UnicodeEncodeError",
            format!("'ascii' codec can't encode character {shown} in position {i}: ordinal not in range(128)"),
        ));
    }
    py::write_bytes(path, text.as_bytes())
}
