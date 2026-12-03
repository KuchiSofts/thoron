// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

#![doc = include_str!("doc/launcher_variants_check.txt")]

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use thoron_qa::error::Result;
use thoron_qa::files;

use crate::portable_launcher_check as pl;
use crate::util;
use crate::winsys;

pub const VERSION: &str = "158.0.8127.3010";

/// A case: the variant file's text (None: no file), the processor assumed ("": the real one), the exit wanted,
/// and words of the message (None: no message).
pub type Case = (Option<&'static str>, &'static str, i64, Option<&'static str>);

pub const CASES: [Case; 12] = [
    (None, "", 0, None),
    (Some("win-x64-avx2\r\n"), "", 0, None),
    (Some("win-x64-avx512\n"), "", 0, None),
    (Some("win-x64-avx512\n"), "avx2", 3, Some("AVX-512")),
    (Some("win-x64-avx512\n"), "sse4", 3, Some("AVX-512")),
    (Some("win-x64-avx2\n"), "avx2", 0, None),
    (Some("win-x64-avx2\n"), "sse4", 3, Some("made for processors with AVX2")),
    (Some("win-x64-sse4\n"), "sse4", 0, None),
    (Some("win-x64-sse4\n"), "old", 3, Some("too old")),
    (Some("win-x64-avx2x\n"), "", 3, Some("does not know")),
    (Some("win-x64-avx3\n"), "", 3, Some("does not know")),
    (Some("\u{feff}win-x64-avx2\n"), "", 3, Some("does not know")),
];

pub fn real_avx512() -> bool {
    cfg!(windows) && winsys::processor_feature(41)
}

pub fn judge(code: i64, said: &str, want: i64, words: Option<&str>) -> bool {
    code == want
        && match words {
            None => said.is_empty(),
            Some(words) => said.contains(words),
        }
}

fn shown(text: Option<&str>) -> String {
    text.map_or("None".into(), thoron_common::python::repr)
}

/// The launcher's message in its file, as UTF-16 (strict, as Python reads it).
fn message_of(path: &Path) -> Result<String> {
    if !path.exists() {
        return Ok(String::new());
    }
    let bytes = fs::read(path)?;
    let units: Vec<u16> = bytes
        .chunks_exact(2)
        .map(|p| u16::from_le_bytes([p[0], p[1]]))
        .collect();
    if bytes.len() % 2 == 1 {
        return Err(thoron_qa::Error::Value(
            "'utf-16-le' codec can't decode the message: truncated data".into(),
        ));
    }
    String::from_utf16(&units).map_err(|_| thoron_qa::Error::Value("'utf-16-le' codec can't decode the message".into()))
}

pub fn run(
    launcher: &Path,
    stand_in: &Path,
    work: &Path,
    dumpbin: Option<&Path>,
    out: &mut dyn Write,
) -> Result<Vec<String>> {
    if work.exists() {
        fs::remove_dir_all(work)?;
    }
    let package = work.join("ThoronPortable");
    fs::create_dir_all(package.join("Application").join(VERSION))?;
    files::copy2(launcher, &package.join("Thoron.exe"))?;
    files::copy2(stand_in, &package.join("Application").join(VERSION).join("thoron.exe"))?;
    files::write_text(&package.join("Application").join("current"), &format!("{VERSION}\n"))?;
    let message = work.join("message.txt");
    let mut problems = Vec::new();
    for (text, cpu, want, words) in CASES {
        if cpu.is_empty() && text.is_some_and(|t| t.contains("avx512")) && !real_avx512() {
            let _ = writeln!(out, "SKIP  {} on the real processor: it has no AVX-512", shown(text));
            continue;
        }
        let _ = fs::remove_file(package.join("variant"));
        if let Some(text) = text {
            fs::write(package.join("variant"), text.as_bytes())?;
        }
        let _ = fs::remove_file(&message);
        let mut command = Command::new(package.join("Thoron.exe"));
        command
            .env_remove("THORON_LAUNCHER_ASSUME_CPU")
            .env("THORON_LAUNCHER_MESSAGE_FILE", &message);
        if !cpu.is_empty() {
            command.env("THORON_LAUNCHER_ASSUME_CPU", cpu);
        }
        let mut proc = thoron_qa::process::Process::spawn(&mut command)?;
        let code = match proc.wait_timeout(60.0) {
            Ok(code) => code,
            Err(e) => {
                proc.kill();
                let _ = proc.wait();
                let line = package.join("Thoron.exe").display().to_string();
                return Err(match e {
                    thoron_qa::Error::Expired(_) => thoron_qa::Error::Expired(format!(
                        "Command '{}' timed out after 60 seconds",
                        util::list(&[line])
                    )),
                    other => other,
                });
            }
        };
        let said = message_of(&message)?;
        let ok = judge(code, &said, want, words);
        let on = if cpu.is_empty() { "the real processor" } else { cpu };
        let start: String = said.chars().take(60).collect();
        let _ = writeln!(
            out,
            "{}  {} on {on}: exit {code} {start}",
            if ok { "PASS" } else { "FAIL" },
            shown(text)
        );
        if !ok {
            problems.push(format!("{} on {on}: exit {code}, not {want}", shown(text)));
        }
    }
    if let Some(dumpbin) = dumpbin {
        let done = Command::new(dumpbin)
            .args(["/nologo", "/disasm"])
            .arg(launcher)
            .stdin(Stdio::null())
            .output()?;
        let found = pl::avx_found(&files::universal_newlines(&String::from_utf8_lossy(&done.stdout)));
        let verdict = if found.is_empty() { "PASS" } else { "FAIL" };
        let listed = if found.is_empty() {
            "none in the launcher own code".to_string()
        } else {
            util::list(&found)
        };
        let _ = writeln!(out, "{verdict}  no-avx: {listed}");
        problems.extend(found.iter().map(|f| format!("no-avx: {f}")));
    }
    files::rmtree(work);
    Ok(problems)
}

pub const PROG: &str = "thoron-qa-portable launcher-variants-check";

pub fn main(argv: &[String], out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    use thoron_common::pyargs::{Kind, Opt};
    let opts = [
        Opt::new("--launcher", Kind::Text).required(),
        Opt::new("--stand-in", Kind::Text)
            .required()
            .help("a program that ends by itself, for the browser"),
        Opt::new("--work", Kind::Text)
            .required()
            .help("a scratch folder; `launcher-variants` is made in it"),
        Opt::new("--dumpbin", Kind::Text),
    ];
    let a = match crate::parse(PROG, crate::texts::LAUNCHER_VARIANTS_CHECK, &opts, argv, out, err) {
        Ok(a) => a,
        Err(code) => return code,
    };
    if !cfg!(windows) {
        let _ = writeln!(err, "launcher variants: Windows only");
        return 2;
    }
    let path = |name: &str| PathBuf::from(a.get(name).unwrap_or_default());
    let dumpbin = a.get("--dumpbin").map(PathBuf::from);
    let problems = match run(
        &path("--launcher"),
        &path("--stand-in"),
        &path("--work").join("launcher-variants"),
        dumpbin.as_deref(),
        out,
    ) {
        Ok(problems) => problems,
        Err(e) => return crate::crashed(&e, err),
    };
    if problems.is_empty() {
        let _ = writeln!(out, "LAUNCHER VARIANTS CHECK: PASSED");
        0
    } else {
        let _ = writeln!(out, "LAUNCHER VARIANTS CHECK: FAILED ({} problem(s))", problems.len());
        1
    }
}
