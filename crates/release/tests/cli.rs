// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The program itself, as a person runs it: a tool by its name, its refusals and exit status.

use std::process::Command;

const PROGRAM: &str = env!("CARGO_BIN_EXE_thoron-release");

fn run(args: &[&str]) -> (Option<i32>, String, String) {
    let out = Command::new(PROGRAM).args(args).output().unwrap();
    (
        out.status.code(),
        String::from_utf8_lossy(&out.stdout).into(),
        String::from_utf8_lossy(&out.stderr).into(),
    )
}

#[test]
fn test_the_tools_are_listed_and_an_unknown_one_is_refused() {
    let (code, out, _) = run(&["--help"]);
    assert_eq!(code, Some(0));
    for tool in [
        "version",
        "changelog",
        "delta",
        "portable",
        "portable-linux",
        "package-audit",
        "pe-check",
        "elf-check",
        "symbols-check",
        "authenticode",
        "apt-repo",
        "release",
        "follow-up",
    ] {
        assert!(out.contains(&format!("    {tool} ")), "{tool}");
    }
    let (code, _, err) = run(&["nothing"]);
    assert_eq!(code, Some(2));
    assert!(err.contains("unknown tool nothing"));
    assert_eq!(run(&[]).0, Some(2));
}

#[test]
fn test_a_tool_answers_as_its_python_tool_did() {
    let (code, out, _) = run(&[
        "version",
        "check",
        "--new-thoron",
        "0.1.2",
        "--previous-thoron",
        "0.1.1",
    ]);
    assert_eq!((code, out.as_str()), (Some(0), "version: OK\n"));
    let (code, out, err) = run(&[
        "version",
        "check",
        "--new",
        "158.0.8127.3000",
        "--previous",
        "158.0.8127.3000",
    ]);
    assert_eq!((code, out.as_str()), (Some(1), "version: refused\n"));
    assert_eq!(
        err,
        "version: 158.0.8127.3000 is not higher than the previous release 158.0.8127.3000\n"
    );
    // the underscore of the Python file's name is taken too
    assert_eq!(
        run(&["package_audit", "--list", "x", "--dir", "y", "--platform", "win"]).0,
        Some(2)
    );
}

#[test]
fn test_refusals_of_the_command_line_are_argparses() {
    let (code, _, err) = run(&["version", "set"]);
    assert_eq!(code, Some(2));
    assert_eq!(
        err,
        "usage: thoron-release version set [-h] --src SRC --rebuild REBUILD\nthoron-release version set: error: the \
         following arguments are required: --src, --rebuild\n"
    );
    let (code, _, err) = run(&[
        "portable",
        "build",
        "--chrome-bin",
        "a",
        "--launcher",
        "b",
        "--updater",
        "c",
        "--dist",
        "d",
        "--variant",
        "win-x64-avx512",
    ]);
    assert_eq!(code, Some(2));
    assert!(err.contains(
        "error: argument --variant: invalid choice: 'win-x64-avx512' (choose from win-x64-avx2, win-x64-sse4, \
         win-arm64-armv8)"
    ));
    let (code, _, err) = run(&["elf-check", "--deb", "a.deb", "--dir", "b", "--variant", "linux-x64"]);
    assert_eq!(code, Some(2));
    assert!(err.contains("error: argument --dir: not allowed with argument --deb"));
    let (code, _, err) = run(&[
        "version",
        "thoron",
        "--src",
        ".",
        "--to",
        "0.1.1",
        "--rebuild",
        "x",
        "--repo",
        ".",
    ]);
    assert_eq!(code, Some(2));
    assert!(err.contains("error: argument --rebuild: invalid int value: 'x'"));
    let (code, out, err) = run(&["version", "rebuild", "--src", ".", "--to", "1"]);
    assert_eq!((code, out.as_str()), (Some(2), ""));
    assert!(
        err.starts_with("version: `rebuild` raises nothing on its own any more"),
        "{err}"
    );
}

#[test]
fn test_a_program_it_runs_reads_this_ones_standard_input() {
    // subprocess.run without input left the program the caller's standard input (a signing command may ask for
    // its passphrase there): a 7-Zip stand-in reads the archive's one path from it
    use std::io::Write;
    let dir = std::env::temp_dir().join(format!("thoron-rel-stdin-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let archive = dir.join("chrome.7z");
    std::fs::write(&archive, b"").unwrap();
    #[cfg(windows)]
    let (seven, platform, path) = {
        let seven = dir.join("7z.cmd");
        std::fs::write(
            &seven,
            "@echo off\r\nset /p NAME=\r\necho.\r\necho ----------\r\necho Path = %NAME%\r\n",
        )
        .unwrap();
        (seven, "win", "thoron.exe")
    };
    #[cfg(unix)]
    let (seven, platform, path) = {
        // written by a shell, not by this test program: a fork another test thread made while this one held the
        // file open for writing would keep it busy (ETXTBSY) when the tool runs it
        let seven = dir.join("7z");
        let mut shell = Command::new("/bin/sh")
            .args(["-c", "cat > \"$1\" && chmod 755 \"$1\"", "sh"])
            .arg(&seven)
            .stdin(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        shell
            .stdin
            .take()
            .unwrap()
            .write_all(b"#!/bin/sh\nread NAME\necho\necho ----------\necho \"Path = $NAME\"\n")
            .unwrap();
        assert!(shell.wait().unwrap().success());
        (seven, "linux", "opt/kuchisofts/thoron/thoron")
    };
    let mut child = Command::new(PROGRAM)
        .args(["package-audit", "--archive"])
        .arg(&archive)
        .arg("--sevenzip")
        .arg(&seven)
        .args(["--platform", platform])
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(format!("{path}\n").as_bytes())
        .unwrap();
    let out = child.wait_with_output().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(String::from_utf8_lossy(&out.stdout), "package audit: OK (1 entries)\n");
    assert_eq!(out.status.code(), Some(0));
}
