// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

#![doc = include_str!("doc/authenticode.txt")]

use std::collections::HashMap;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use regex::Regex;

use crate::elf_check::{path_key, rglob};
use crate::pe_check::suffix;
use crate::py;
use crate::run::{self, Done};
use thoron_common::pyargs::{Nargs, Opt, Parser};
use thoron_common::pyjson;

pub const DOC: &str = include_str!("doc/authenticode.txt");

pub const SUFFIXES: &[&str] = &[".exe", ".dll"];
/// files per signtool call (a command line has a length limit)
pub const BATCH: usize = 50;
pub const SDK_BIN: &str = r"C:\Program Files (x86)\Windows Kits\10\bin";

/// One PowerShell call reads every file's signature: its status, whether a timestamp countersigns it, its signer.
pub const CHECK_SCRIPT: &str = r#"
$ErrorActionPreference = 'Stop'
foreach ($f in (Get-Content -LiteralPath $args[0] -Encoding UTF8)) {
  if (-not $f) { continue }
  $s = Get-AuthenticodeSignature -LiteralPath $f
  [pscustomobject]@{ path = [string]$f; status = [string]$s.Status; timestamped = [bool]$s.TimeStamperCertificate;
                     signer = [string]$s.SignerCertificate.Subject } | ConvertTo-Json -Compress
}
"#;

/// A refusal or a failure of signing or of the check.
#[derive(Debug, PartialEq, Eq)]
pub struct SigningError(pub String);

/// How other programs are run: the command line and the most seconds it may take. Tests give stand-ins.
pub type Runner<'a> = &'a mut dyn FnMut(&[String], u64) -> Result<Done, String>;

/// Programs run for real, stopped after their time (Python's `subprocess.run(..., timeout=...)`).
pub fn real_run(command: &[String], timeout: u64) -> Result<Done, String> {
    run::output_timeout(command, std::time::Duration::from_secs(timeout))
}

fn name_of(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// Every .exe and .dll of `paths`: a folder whole (recursively), a file as it is.
pub fn files_of(paths: &[PathBuf]) -> Result<Vec<PathBuf>, SigningError> {
    let mut found = Vec::new();
    for path in paths {
        if path.is_dir() {
            let mut inside: Vec<PathBuf> = rglob(path)
                .into_iter()
                .filter(|p| p.is_file() && SUFFIXES.contains(&suffix(p).to_lowercase().as_str()))
                .collect();
            inside.sort_by_key(|p| path_key(p));
            found.extend(inside);
        } else if path.is_file() {
            if !SUFFIXES.contains(&suffix(path).to_lowercase().as_str()) {
                return Err(SigningError(format!(
                    "{}: not a program or library (.exe, .dll)",
                    name_of(path)
                )));
            }
            found.push(path.clone());
        } else {
            return Err(SigningError(format!("{}: not there", py::path_str(path))));
        }
    }
    Ok(found)
}

/// The newest x64 signtool.exe of the Windows SDK in `sdk_bin`, or None.
pub fn find_signtool_in(sdk_bin: &Path) -> Option<PathBuf> {
    let version = |folder: &Path| -> Vec<u64> {
        name_of(folder)
            .split('.')
            .filter(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()))
            .map(|p| p.parse().unwrap_or(0))
            .collect()
    };
    let entries = fs::read_dir(sdk_bin).ok()?;
    let mut candidates: Vec<PathBuf> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|d| {
            let name = name_of(d);
            let matches = if cfg!(windows) {
                name.to_lowercase().starts_with("10.")
            } else {
                name.starts_with("10.")
            };
            matches && d.join("x64").join("signtool.exe").is_file()
        })
        .map(|d| d.join("x64").join("signtool.exe"))
        .collect();
    candidates.sort_by_key(|p| path_key(p));
    let mut best: Option<(PathBuf, Vec<u64>)> = None;
    for candidate in candidates {
        let v = version(candidate.parent()?.parent()?);
        if best.as_ref().is_none_or(|(_, b)| v > *b) {
            best = Some((candidate, v));
        }
    }
    best.map(|(p, _)| p)
}

/// The newest x64 signtool.exe of the Windows SDK, or None.
pub fn find_signtool() -> Option<PathBuf> {
    find_signtool_in(Path::new(SDK_BIN))
}

fn thumbprint_ok(text: &str) -> bool {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| Regex::new(r"^[0-9A-Fa-f]{40}\n?\z").unwrap())
        .is_match(text)
}

fn timestamp_ok(text: &str) -> bool {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| Regex::new(r#"^https?://[^\s"']+\n?\z"#).unwrap())
        .is_match(text)
}

/// signtool's command lines for `files`, in batches.
pub fn sign_commands(
    signtool: &Path,
    thumbprint: &str,
    timestamp: &str,
    description: &str,
    files: &[PathBuf],
) -> Result<Vec<Vec<String>>, SigningError> {
    if !thumbprint_ok(thumbprint) {
        return Err(SigningError(
            "the thumbprint is the certificate's SHA-1: 40 hexadecimal characters".into(),
        ));
    }
    if !timestamp_ok(timestamp) {
        return Err(SigningError(
            "the timestamp server is an http or https address (RFC 3161, the issuer's)".into(),
        ));
    }
    let head: Vec<String> = [
        &py::path_str(signtool),
        "sign",
        "/sha1",
        &thumbprint.to_uppercase(),
        "/fd",
        "sha256",
        "/tr",
        timestamp,
        "/td",
        "sha256",
        "/d",
        description,
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    Ok(files
        .chunks(BATCH)
        .map(|batch| {
            let mut line = head.clone();
            line.extend(batch.iter().map(|f| py::path_str(f)));
            line
        })
        .collect())
}

/// `os.path.normcase`: on Windows without case and with `\`.
fn normcase(path: &str) -> String {
    if cfg!(windows) {
        path.replace('/', "\\").to_lowercase()
    } else {
        path.to_string()
    }
}

/// Text as a Python text file on this system writes it: `\r\n` for every line feed on Windows.
fn text_file(text: &str) -> String {
    if cfg!(windows) {
        text.replace('\n', "\r\n")
    } else {
        text.to_string()
    }
}

fn scratch() -> std::io::Result<PathBuf> {
    let base = std::env::temp_dir();
    for n in 0..1000u32 {
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.subsec_nanos())
            .unwrap_or(0);
        let dir = base.join(format!(
            "tmp{:08x}",
            stamp ^ n.wrapping_mul(0x9e37_79b9) ^ std::process::id()
        ));
        if fs::create_dir(&dir).is_ok() {
            return Ok(dir);
        }
    }
    Err(std::io::Error::other("no scratch folder could be made"))
}

/// Python's `str()` of a JSON value read from the check.
fn shown(value: Option<&pyjson::Value>) -> String {
    match value {
        Some(pyjson::Value::Str(s)) => s.to_string_lossy(),
        Some(pyjson::Value::Bool(true)) => "True".into(),
        Some(pyjson::Value::Bool(false)) => "False".into(),
        Some(pyjson::Value::Null) | None => "None".into(),
        Some(other) => pyjson::dumps(other, pyjson::Style::default()),
    }
}

/// The problem of each file that is not signed, not trusted or not timestamped, in the files' order; empty when
/// all are. The error is one Python did not catch (a line of the check that is not JSON, a check that took too
/// long).
pub fn check(files: &[PathBuf], run: Runner) -> Result<Vec<(PathBuf, String)>, String> {
    if files.is_empty() {
        return Ok(Vec::new());
    }
    let tmp = scratch().map_err(|e| e.to_string())?;
    let done = (|| {
        let listing = tmp.join("files.txt");
        let names: Vec<String> = files.iter().map(|f| py::path_str(f)).collect();
        fs::write(&listing, text_file(&names.join("\n"))).map_err(|e| py::open_error(&e, &listing))?;
        let script = tmp.join("check.ps1");
        let mut body = b"\xef\xbb\xbf".to_vec();
        body.extend(text_file(CHECK_SCRIPT).into_bytes());
        fs::write(&script, body).map_err(|e| py::open_error(&e, &script))?;
        run(
            &[
                "powershell".to_string(),
                "-NoProfile".into(),
                "-NonInteractive".into(),
                "-ExecutionPolicy".into(),
                "Bypass".into(),
                "-File".into(),
                py::path_str(&script),
                py::path_str(&listing),
            ],
            1800,
        )
    })();
    let _ = fs::remove_dir_all(&tmp);
    let done = done?;
    let stdout = py::universal_newlines(&run::text(&done.stdout));
    let stderr = py::universal_newlines(&run::text(&done.stderr));
    let mut seen: HashMap<String, pyjson::Value> = HashMap::new();
    for line in py::splitlines(&stdout) {
        let line = py::strip(line);
        if line.starts_with('{') {
            let entry = pyjson::loads(line).map_err(|e| format!("json.decoder.JSONDecodeError: {e}"))?;
            let path = match entry.get("path") {
                Some(value) => shown(Some(value)),
                None => return Err("KeyError: 'path'".into()),
            };
            seen.insert(normcase(&path), entry);
        }
    }
    // a dict keyed by the path in Python: a file given twice has one problem, in its first place
    let mut problems: Vec<(PathBuf, String)> = Vec::new();
    let mut note = |f: &PathBuf, why: String| match problems.iter_mut().find(|(p, _)| path_key(p) == path_key(f)) {
        Some(pair) => pair.1 = why,
        None => problems.push((f.clone(), why)),
    };
    for f in files {
        let Some(entry) = seen.get(&normcase(&py::path_str(f))) else {
            let said: String = py::strip(&stderr).chars().take(200).collect();
            note(f, format!("its signature could not be read ({said})"));
            continue;
        };
        if entry.get("status") != Some(&pyjson::Value::str("Valid")) {
            note(
                f,
                format!("not signed as Windows trusts it ({})", shown(entry.get("status"))),
            );
        } else if !entry.get("timestamped").is_some_and(|v| v.truthy()) {
            note(
                f,
                format!("signed by {} but without a timestamp", shown(entry.get("signer"))),
            );
        }
    }
    Ok(problems)
}

/// Signs `files`, then checks them.
pub fn sign(
    files: &[PathBuf],
    thumbprint: &str,
    timestamp: &str,
    signtool: Option<&Path>,
    description: &str,
    run: Runner,
) -> Result<Result<(), SigningError>, String> {
    let Some(tool) = signtool.map(Path::to_path_buf).or_else(find_signtool) else {
        return Ok(Err(SigningError(
            "no signtool.exe: install the Windows SDK's signing tools, or give --signtool".into(),
        )));
    };
    let commands = match sign_commands(&tool, thumbprint, timestamp, description, files) {
        Ok(commands) => commands,
        Err(e) => return Ok(Err(e)),
    };
    for command in commands {
        let done = run(&command, 3600)?;
        if !done.ok() {
            let said = format!("{}{}", run::text(&done.stdout), run::text(&done.stderr));
            let said = py::strip(&py::universal_newlines(&said)).to_string();
            let chars: Vec<char> = said.chars().collect();
            let tail: String = chars[chars.len().saturating_sub(600)..].iter().collect();
            return Ok(Err(SigningError(format!(
                "signtool stopped with {}: {tail}",
                done.returncode()
            ))));
        }
    }
    let problems = check(files, run)?;
    if !problems.is_empty() {
        let text: Vec<String> = problems
            .iter()
            .map(|(p, why)| format!("{}: {why}", name_of(p)))
            .collect();
        return Ok(Err(SigningError(text.join("; "))));
    }
    Ok(Ok(()))
}

const COMMANDS: &[(&str, &str)] = &[("sign", ""), ("check", "")];

pub fn main(argv: &[String], out: &mut dyn Write, err: &mut dyn Write) -> i32 {
    main_with(argv, out, err, &mut real_run)
}

pub fn main_with(argv: &[String], out: &mut dyn Write, err: &mut dyn Write, run: Runner) -> i32 {
    let prog = "thoron-release authenticode";
    let parser = Parser::with_commands(prog, DOC, "action", COMMANDS, |action: &str| {
        let mut opts = if action == "sign" {
            vec![
                Opt::value("--thumbprint").required(),
                Opt::value("--timestamp").required(),
                Opt::value("--signtool"),
                Opt::value("--description"),
            ]
        } else {
            Vec::new()
        };
        opts.push(Opt::positional("paths").nargs(Nargs::OneOrMore));
        opts
    });
    let a = match parser.parse(argv) {
        Ok(a) => a,
        Err(stop) => return stop.write(out, err),
    };
    let action = a.get("action").unwrap_or_default().to_string();
    let paths: Vec<PathBuf> = a.list("paths").iter().map(PathBuf::from).collect();
    let refused = |err: &mut dyn Write, e: SigningError| {
        let _ = writeln!(err, "authenticode: {}", e.0);
        1
    };
    // an error Python did not catch: its traceback's last line
    let uncaught = |err: &mut dyn Write, text: String| {
        let _ = writeln!(err, "{}", run::exception_line(&text));
        1
    };
    let files = match files_of(&paths) {
        Ok(files) if files.is_empty() => return refused(err, SigningError("no .exe or .dll to sign".into())),
        Ok(files) => files,
        Err(e) => return refused(err, e),
    };
    if action == "sign" {
        let signtool = a.get("--signtool").map(PathBuf::from);
        let description = a.get("--description").unwrap_or("Thoron");
        return match sign(
            &files,
            a.get("--thumbprint").unwrap_or_default(),
            a.get("--timestamp").unwrap_or_default(),
            signtool.as_deref(),
            description,
            run,
        ) {
            Ok(Ok(())) => {
                let _ = writeln!(
                    out,
                    "authenticode: {} file(s) signed, timestamped and checked",
                    files.len()
                );
                0
            }
            Ok(Err(e)) => refused(err, e),
            Err(text) => uncaught(err, text),
        };
    }
    let problems = match check(&files, run) {
        Ok(problems) => problems,
        Err(text) => return uncaught(err, text),
    };
    for (path, why) in &problems {
        let _ = writeln!(out, "NOT SIGNED  {}: {why}", py::path_str(path));
    }
    let _ = writeln!(
        out,
        "authenticode: {} of {} file(s) signed and timestamped",
        files.len() - problems.len(),
        files.len()
    );
    if problems.is_empty() {
        0
    } else {
        1
    }
}
