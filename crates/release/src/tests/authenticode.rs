// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! Authenticode signing of the Windows programs (ROADMAP S.8): the command lines and the reading of the check,
//! with stand-ins for signtool and PowerShell (the real signing is checked in Windows Sandbox).

use std::path::{Path, PathBuf};

use super::support::{put, Temp};
use crate::authenticode as ac;
use crate::run::Done;
use thoron_common::pyjson::{self, Value};

const THUMB: &str = "0123456789abcdef0123456789abcdef01234567";
const TS: &str = "http://timestamp.example.com/rfc3161";

fn done(code: i32, stdout: &str, stderr: &str) -> Done {
    Done {
        code: Some(code),
        stdout: stdout.as_bytes().to_vec(),
        stderr: stderr.as_bytes().to_vec(),
    }
}

fn entry(path: &str, status: &str, timestamped: bool, signer: &str) -> Value {
    Value::map(vec![
        ("path", Value::str(path)),
        ("status", Value::str(status)),
        ("timestamped", Value::Bool(timestamped)),
        ("signer", Value::str(signer)),
    ])
}

fn check_lines(entries: &[Value]) -> String {
    entries
        .iter()
        .map(|e| pyjson::dumps(e, pyjson::Style::default()))
        .collect::<Vec<_>>()
        .join("\n")
}

fn files_dir() -> Temp {
    let dir = Temp::new("ac");
    for name in [
        "thoron.exe",
        "1.0/chrome.dll",
        "1.0/Locales/en-US.pak",
        "1.0/notification_helper.exe",
    ] {
        put(&dir.join(name), b"MZ");
    }
    dir
}

#[test]
fn test_a_folder_gives_its_programs_and_libraries() {
    let dir = files_dir();
    let mut names: Vec<String> = ac::files_of(std::slice::from_ref(&dir.0))
        .unwrap()
        .iter()
        .map(|p| crate::elf_check::relative(p, dir.path()))
        .collect();
    names.sort();
    assert_eq!(
        names,
        vec!["1.0/chrome.dll", "1.0/notification_helper.exe", "thoron.exe"]
    );
}

#[test]
fn test_what_is_not_a_program_or_not_there_is_refused() {
    let dir = files_dir();
    assert!(ac::files_of(&[dir.join("1.0").join("Locales").join("en-US.pak")]).is_err());
    assert!(ac::files_of(&[dir.join("missing.exe")]).is_err());
}

#[test]
fn test_sha256_digests_a_timestamp_and_the_store_certificate() {
    let commands = ac::sign_commands(
        Path::new("signtool.exe"),
        THUMB,
        TS,
        "Thoron",
        &[PathBuf::from("a.exe")],
    )
    .unwrap();
    let want: Vec<String> = [
        "signtool.exe",
        "sign",
        "/sha1",
        &THUMB.to_uppercase(),
        "/fd",
        "sha256",
        "/tr",
        TS,
        "/td",
        "sha256",
        "/d",
        "Thoron",
        "a.exe",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    assert_eq!(commands, vec![want]);
    // never a key file or a password on the command line
    for flag in ["/f", "/p", "/csp", "/kc"] {
        assert!(!commands[0].iter().any(|a| a == flag));
    }
}

#[test]
fn test_many_files_go_in_batches() {
    let files: Vec<PathBuf> = (0..ac::BATCH + 3).map(|n| PathBuf::from(format!("{n}.dll"))).collect();
    let commands = ac::sign_commands(Path::new("signtool.exe"), THUMB, TS, "Thoron", &files).unwrap();
    assert_eq!(
        commands.iter().map(|c| c.len() - 12).collect::<Vec<_>>(),
        vec![ac::BATCH, 3]
    );
}

#[test]
fn test_a_bad_thumbprint_or_timestamp_is_refused() {
    let one = [PathBuf::from("a.exe")];
    assert!(ac::sign_commands(Path::new("signtool.exe"), "not-a-thumbprint", TS, "Thoron", &one).is_err());
    assert!(ac::sign_commands(
        Path::new("signtool.exe"),
        THUMB,
        "timestamp.example.com",
        "Thoron",
        &one
    )
    .is_err());
}

#[test]
fn test_the_newest_sdk_signtool_is_found() {
    let root = Temp::new("sdk");
    for version in ["10.0.22621.0", "10.0.28000.0", "10.0.9200.0"] {
        put(&root.join(version).join("x64").join("signtool.exe"), b"MZ");
    }
    assert_eq!(
        ac::find_signtool_in(root.path()),
        Some(root.join("10.0.28000.0").join("x64").join("signtool.exe"))
    );
}

// Windows paths, as signtool's PowerShell reports them: Authenticode is checked on Windows only
#[cfg(windows)]
#[test]
fn test_every_file_must_be_trusted_and_timestamped() {
    let files: Vec<PathBuf> = [
        r"C:\r\good.exe",
        r"C:\r\untrusted.dll",
        r"C:\r\nostamp.dll",
        r"C:\r\missing.exe",
    ]
    .iter()
    .map(PathBuf::from)
    .collect();
    let out = check_lines(&[
        entry(r"C:\r\good.exe", "Valid", true, "CN=Thoron"),
        entry(r"C:\r\untrusted.dll", "UnknownError", true, "CN=x"),
        entry(r"C:\r\nostamp.dll", "Valid", false, "CN=Thoron"),
    ]);
    let problems = ac::check(&files, &mut |_, _| Ok(done(0, &out, ""))).unwrap();
    let mut names: Vec<String> = problems
        .iter()
        .map(|(p, _)| p.file_name().unwrap().to_string_lossy().into_owned())
        .collect();
    names.sort();
    assert_eq!(names, vec!["missing.exe", "nostamp.dll", "untrusted.dll"]);
    let why = |f: &PathBuf| problems.iter().find(|(p, _)| p == f).map(|(_, w)| w.clone()).unwrap();
    assert!(why(&files[1]).contains("UnknownError"));
    assert!(why(&files[2]).contains("without a timestamp"));
}

#[cfg(windows)]
#[test]
fn test_paths_are_compared_as_windows_does() {
    let out = check_lines(&[entry(r"c:\R\Good.EXE", "Valid", true, "CN=T")]);
    let problems = ac::check(&[PathBuf::from(r"C:\r\good.exe")], &mut |_, _| Ok(done(0, &out, ""))).unwrap();
    assert_eq!(problems, vec![]);
}

#[test]
fn test_signing_then_checking() {
    let mut calls: Vec<String> = Vec::new();
    let out = check_lines(&[entry("a.exe", "Valid", true, "CN=Thoron")]);
    let mut run = |command: &[String], _: u64| {
        calls.push(command[0].clone());
        Ok(if command[0] == "powershell" {
            done(0, &out, "")
        } else {
            done(0, "", "")
        })
    };
    let signed = ac::sign(
        &[PathBuf::from("a.exe")],
        THUMB,
        TS,
        Some(Path::new("signtool.exe")),
        "Thoron",
        &mut run,
    );
    assert_eq!(signed, Ok(Ok(())));
    assert_eq!(calls, vec!["signtool.exe", "powershell"]);
}

#[test]
fn test_a_signtool_failure_or_a_bad_result_stops_it() {
    let one = [PathBuf::from("a.exe")];
    let mut failing = |_: &[String], _: u64| Ok(done(1, "", "SignTool Error: No certificates were found"));
    assert!(matches!(
        ac::sign(&one, THUMB, TS, Some(Path::new("signtool.exe")), "Thoron", &mut failing),
        Ok(Err(_))
    ));
    let out = check_lines(&[entry("a.exe", "NotSigned", false, "")]);
    let mut run = |command: &[String], _: u64| {
        Ok(if command[0] == "powershell" {
            done(0, &out, "")
        } else {
            done(0, "", "")
        })
    };
    assert!(matches!(
        ac::sign(&one, THUMB, TS, Some(Path::new("signtool.exe")), "Thoron", &mut run),
        Ok(Err(_))
    ));
}

#[test]
fn test_a_signtool_that_cannot_start_ends_as_python_did() {
    // sign() did not catch the OSError of subprocess.run: Python's traceback ended with its class and text
    let dir = files_dir();
    let mut gone = |_: &[String], _: u64| Err("[WinError 2] The system cannot find the file specified".to_string());
    let argv: Vec<String> = [
        "sign",
        "--thumbprint",
        THUMB,
        "--timestamp",
        TS,
        "--signtool",
        "nothere.exe",
        &dir.join("thoron.exe").to_string_lossy(),
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    let (mut out, mut err) = (Vec::new(), Vec::new());
    assert_eq!(ac::main_with(&argv, &mut out, &mut err, &mut gone), 1);
    assert_eq!(
        String::from_utf8(err).unwrap(),
        "FileNotFoundError: [WinError 2] The system cannot find the file specified\n"
    );
    assert!(out.is_empty());
}

#[test]
fn test_the_class_of_an_uncaught_error() {
    use crate::run::exception_line;
    assert_eq!(
        exception_line("[WinError 5] Access is denied"),
        "PermissionError: [WinError 5] Access is denied"
    );
    assert_eq!(
        exception_line("[Errno 2] No such file or directory: 'x'"),
        "FileNotFoundError: [Errno 2] No such file or directory: 'x'"
    );
    assert_eq!(
        exception_line("Command '['a']' timed out after 3600 seconds"),
        "subprocess.TimeoutExpired: Command '['a']' timed out after 3600 seconds"
    );
    assert_eq!(
        exception_line("[WinError 193] %1 is not a valid Win32 application"),
        "OSError: [WinError 193] %1 is not a valid Win32 application"
    );
}

#[cfg(windows)]
fn dacl_of(path: &Path) -> String {
    // Windows PowerShell with its own module path: one inherited from PowerShell 7 (as on GitHub's runners) keeps
    // Get-Acl from loading
    let out = std::process::Command::new("powershell")
        .env_remove("PSModulePath")
        .args(["-NoProfile", "-NonInteractive", "-Command"])
        .arg(format!(
            "(Get-Acl -LiteralPath '{}').Sddl",
            path.to_string_lossy().replace('\'', "''")
        ))
        .output()
        .unwrap();
    let sddl = String::from_utf8_lossy(&out.stdout).trim().to_string();
    sddl[sddl.find("D:").unwrap()..].to_string()
}

#[cfg(windows)]
#[test]
fn test_the_check_script_is_written_where_only_its_owner_may_write() {
    // tempfile.TemporaryDirectory() of Python 3.12.4 and later: a protected owner-only ACL, so no other account can
    // swap check.ps1 before PowerShell runs it (the ACL as Windows keeps it, the same as for a folder of Python's mkdtemp)
    let out = check_lines(&[entry("a.exe", "Valid", true, "CN=Thoron")]);
    let mut seen = Vec::new();
    let mut run = |command: &[String], timeout: u64| {
        let script = PathBuf::from(&command[6]);
        let folder = script.parent().unwrap().to_path_buf();
        let name = folder.file_name().unwrap().to_string_lossy().into_owned();
        assert!(name.starts_with("tmp") && name.len() == 11, "{name}");
        assert_eq!(timeout, 1800);
        seen.push(dacl_of(&folder));
        Ok(done(0, &out, ""))
    };
    assert_eq!(ac::check(&[PathBuf::from("a.exe")], &mut run), Ok(Vec::new()));
    assert_eq!(
        seen,
        vec!["D:P(A;OICI;FA;;;OW)(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)".to_string()]
    );
}

#[cfg(windows)]
#[test]
fn test_a_delta_scratch_folder_is_owner_only() {
    let base = Temp::new("ac-private");
    let made = crate::delta::mkdtemp("delta-", Some(base.path())).unwrap();
    assert!(made.file_name().unwrap().to_string_lossy().starts_with("delta-"));
    assert_eq!(dacl_of(&made), "D:P(A;OICI;FA;;;OW)(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)");
}
