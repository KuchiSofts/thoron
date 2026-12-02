// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The program itself: its help, and a file that is not signed.

use std::process::Command;

const PROGRAM: &str = env!("CARGO_BIN_EXE_thoron-adblock-resources");

#[test]
fn the_help_and_a_refusal() {
    let out = Command::new(PROGRAM).arg("--help").output().unwrap();
    assert_eq!(out.status.code(), Some(0));
    assert!(String::from_utf8_lossy(&out.stdout).contains("thoron-adblock-resources sign --resources"));
    let file = std::env::temp_dir().join(format!("thoron-ar-cli-{}.signed", std::process::id()));
    std::fs::write(
        &file,
        "thoron-adblock-resources 1\nserial: 2026120100\nsignature: AAAA\n\n[]",
    )
    .unwrap();
    let key = "11qYAYKxCrfVS/7TyWQHOg7hcvPapiMlrwIaaPcHURo=";
    let out = Command::new(PROGRAM)
        .arg("verify")
        .arg(&file)
        .args(["--public-key", key])
        .output()
        .unwrap();
    let _ = std::fs::remove_file(&file);
    assert_eq!(out.status.code(), Some(1));
    assert_eq!(
        String::from_utf8_lossy(&out.stdout),
        "REFUSED: the signature does not hold\n"
    );
}
