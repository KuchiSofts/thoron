// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! Tests for thoron-release symbols-check (ROADMAP Q.5).

use std::fs;

use crate::symbols_check as sc;

use super::support::{arg, Temp};

fn to_utf16le(s: &str) -> Vec<u8> {
    let mut out = Vec::with_capacity(s.len() * 2);
    for b in s.as_bytes() {
        out.push(*b);
        out.push(0);
    }
    out
}

fn run(args: &[String]) -> (i32, String, String) {
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = sc::main(args, &mut out, &mut err);
    (code, String::from_utf8(out).unwrap(), String::from_utf8(err).unwrap())
}

#[test]
fn test_clean_symbol_folder_passes_and_skips_metadata() {
    let tmp = Temp::new("sym-clean");
    // Relative source paths and generic runner/builder names are clean.
    let clean_win = format!(
        "Microsoft C/C++ MSF 7.00\0../../chrome/browser/ui/browser.cc\0C:\\Users\\{}\\work\\src\\a.cc\0",
        "runner"
    );
    let clean_unix = format!("MSF\0/{}/{}/src/main.cc\0", "home", "builder");
    fs::write(tmp.join("chrome.dll.pdb"), clean_win.as_bytes()).unwrap();
    fs::write(tmp.join("thoron.exe.pdb"), clean_unix.as_bytes()).unwrap();
    fs::write(tmp.join("SHA256SUMS"), b"deadbeef  chrome.dll.pdb\n").unwrap();
    fs::write(tmp.join("BUILDINFO-159.0.8154.3404-win-x64-avx2.json"), b"{}").unwrap();

    let (code, out, err) = run(&["--folder".into(), arg(tmp.path())]);
    assert_eq!(code, 0, "{out}{err}");
    assert_eq!(out, "symbols check: 2 symbol file(s), OK\n");
    assert!(err.is_empty(), "{err}");
}

#[test]
fn test_catches_windows_user_non_c_drive_and_unix_home_paths() {
    let tmp = Temp::new("sym-dirty");
    let win_user = format!("header\0C:\\Users\\{}\\thoron\\src\\main.cc\0", "alice");
    let other_drive = format!("header\0{}:\\work\\chromium\\src\\chrome.cc\0", 'D');
    let unix_home = format!("ELF\0/{}/{}/build/src/app.cc\0", "home", "bob");
    fs::write(tmp.join("chrome.dll.pdb"), win_user.as_bytes()).unwrap();
    fs::write(tmp.join("thoron.exe.pdb"), other_drive.as_bytes()).unwrap();
    fs::write(tmp.join("thoron.debug"), unix_home.as_bytes()).unwrap();

    let (code, out, err) = run(&["--folder".into(), arg(tmp.path())]);
    assert_eq!(code, 1, "{out}{err}");
    assert_eq!(out, "symbols check: 3 symbol file(s), 3 problem(s)\n");
    assert!(err.contains("chrome.dll.pdb: Windows user profile path"), "{err}");
    assert!(
        err.contains(&format!("thoron.exe.pdb: non-C: Windows drive path ({}:\\...)", 'D')),
        "{err}"
    );
    assert!(err.contains("thoron.debug: Unix home path (home/<name>)"), "{err}");
    // Private user names are never echoed in output.
    assert!(!err.contains("alice"), "{err}");
    assert!(!err.contains("bob"), "{err}");
}

#[test]
fn test_catches_utf16le_paths_and_forbid_tokens_without_echoing_secret() {
    let tmp = Temp::new("sym-utf16");
    let mut data = vec![0u8; 31]; // odd alignment on purpose
    let win_user = format!("C:\\Users\\{}\\repo\\file.cc", "mallory");
    data.extend_from_slice(&to_utf16le(&win_user));
    data.extend_from_slice(&[0, 0, 0]);
    data.extend_from_slice(&to_utf16le("my-secret-build-host"));
    fs::write(tmp.join("app.pdb"), &data).unwrap();

    let (code, out, err) = run(&[
        "--folder".into(),
        arg(tmp.path()),
        "--forbid".into(),
        "MY-SECRET-BUILD-HOST".into(),
    ]);
    assert_eq!(code, 1, "{out}{err}");
    assert!(
        err.contains("Windows user profile path") && err.contains("UTF-16LE"),
        "{err}"
    );
    assert!(
        err.contains("matches forbidden token #1") && err.contains("UTF-16LE"),
        "{err}"
    );
    assert!(!err.to_lowercase().contains("my-secret-build-host"), "{err}");
    assert!(!err.to_lowercase().contains("mallory"), "{err}");
}

#[test]
fn test_catches_match_spanning_chunk_boundary() {
    let tmp = Temp::new("sym-boundary");
    // Place a forbidden path right across the 1 MiB chunk boundary.
    let mut data = vec![0x41u8; 1024 * 1024 - 10];
    let boundary_path = format!(" {}:\\build-root\\chromium\\src\\a.cc ", 'E');
    data.extend_from_slice(boundary_path.as_bytes());
    data.extend_from_slice(&[0x42u8; 64]);
    fs::write(tmp.join("huge.pdb"), &data).unwrap();

    let (findings, count) = sc::check_folder(tmp.path(), &[]).unwrap();
    assert_eq!(count, 1);
    assert_eq!(findings.len(), 1);
    assert!(findings[0].category.contains(&format!("{}:\\...", 'E')), "{findings:?}");
}

#[test]
fn test_refuses_empty_or_missing_folder() {
    let tmp = Temp::new("sym-empty");
    fs::write(tmp.join("SHA256SUMS"), b"").unwrap();
    let (code, out, err) = run(&["--folder".into(), arg(tmp.path())]);
    assert_eq!(code, 1);
    assert!(err.contains("no symbol files"), "{err}");
    assert!(out.contains("0 symbol file(s), 1 problem(s)"), "{out}");

    let missing = tmp.join("does-not-exist");
    let (code, _, err) = run(&["--folder".into(), arg(&missing)]);
    assert_eq!(code, 2);
    assert!(err.contains("not a folder"), "{err}");
}
