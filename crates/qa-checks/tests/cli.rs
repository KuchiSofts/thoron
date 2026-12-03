// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The programs themselves, as a person runs them: their help, a wrong command line, line ends as Python's.

use std::process::Command;

const PROGRAMS: [&str; 9] = [
    env!("CARGO_BIN_EXE_thoron-updater-handoff-check"),
    env!("CARGO_BIN_EXE_thoron-delta-apply-check"),
    env!("CARGO_BIN_EXE_thoron-perf-gate"),
    env!("CARGO_BIN_EXE_thoron-cpu-trace"),
    env!("CARGO_BIN_EXE_thoron-sandbox-sse4-sde-check"),
    env!("CARGO_BIN_EXE_thoron-sandbox-sse4-sde-inside"),
    env!("CARGO_BIN_EXE_thoron-profile-check"),
    env!("CARGO_BIN_EXE_thoron-adblock-update-check"),
    env!("CARGO_BIN_EXE_thoron-identity-check"),
];

fn run(program: &str, args: &[&str]) -> (Option<i32>, String, String) {
    let out = Command::new(program).args(args).env_remove("COLUMNS").output().unwrap();
    (
        out.status.code(),
        String::from_utf8(out.stdout).unwrap(),
        String::from_utf8(out.stderr).unwrap(),
    )
}

#[test]
fn every_program_prints_its_help() {
    for program in PROGRAMS {
        let (code, out, err) = run(program, &["--help"]);
        assert_eq!((code, err.as_str()), (Some(0), ""), "{program}");
        assert!(out.starts_with("usage: thoron-"), "{program}: {out}");
        assert!(out.contains("\noptions:\n  -h, --help "), "{program}: {out}");
        assert!(
            !out.contains('\r'),
            "{program}: printed lines end with LF on every system"
        );
    }
}

#[test]
fn a_wrong_command_line_is_refused_with_status_2() {
    for program in PROGRAMS {
        let (code, out, err) = run(program, &["--no-such-option"]);
        assert_eq!((code, out.as_str()), (Some(2), ""), "{program}");
        assert!(err.contains(": error: "), "{program}: {err}");
    }
}

#[test]
fn the_updater_must_be_there() {
    let program = env!("CARGO_BIN_EXE_thoron-updater-handoff-check");
    let missing = std::env::temp_dir()
        .join("thoron-qa-cli-no-updater")
        .join("thoron_update.exe");
    let (code, out, err) = run(
        program,
        &["--updater", &missing.display().to_string(), "--work", "unused"],
    );
    assert_eq!((code, out.as_str()), (Some(2), ""));
    assert_eq!(err, "updater hand-off: the updater is not there\n");
}

#[test]
fn the_sse4_program_inside_stops_outside_the_sandbox() {
    // it would end every browser and shut the PC down: run here, it only says where it belongs
    let out = Command::new(env!("CARGO_BIN_EXE_thoron-sandbox-sse4-sde-inside"))
        .env("USERNAME", "someone")
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(2));
    assert_eq!(String::from_utf8_lossy(&out.stdout), "only inside Windows Sandbox\n");
    assert!(out.stderr.is_empty());
}
