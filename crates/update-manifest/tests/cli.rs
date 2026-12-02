// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The program itself, as a release runs it: its help, the example on its output, a check and a mistake.

use std::process::Command;

const PROGRAM: &str = env!("CARGO_BIN_EXE_thoron-update-manifest");

fn run(args: &[&str]) -> (Option<i32>, Vec<u8>, String) {
    let out = Command::new(PROGRAM).args(args).output().unwrap();
    (
        out.status.code(),
        out.stdout,
        String::from_utf8_lossy(&out.stderr).into(),
    )
}

#[test]
fn the_help_the_example_a_check_and_a_mistake() {
    let (code, out, _) = run(&["--help"]);
    assert_eq!(code, Some(0));
    assert!(String::from_utf8(out)
        .unwrap()
        .contains("thoron-update-manifest verify update.json"));

    let (code, out, _) = run(&["example"]);
    assert_eq!(code, Some(0));
    assert_eq!(out, thoron_update_manifest::example());

    let folder = std::env::temp_dir().join(format!("thoron-um-cli-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    let manifest = folder.join("update.json");
    let written = manifest.to_string_lossy().into_owned();
    assert_eq!(run(&["example", "--out", &written]).0, Some(0));
    let (code, out, _) = run(&["validate", &written]);
    assert_eq!(code, Some(0));
    assert_eq!(
        String::from_utf8(out).unwrap(),
        "manifest: OK, Thoron 0.1.2 (build 158.0.8127.4500), channel stable, serial 2026120100, good until \
         2026-12-31T12:00:00Z\n"
    );
    let (code, out, _) = run(&["example", "--out", &written]);
    assert_eq!(code, Some(1));
    assert!(String::from_utf8(out)
        .unwrap()
        .ends_with("exists; a file is never overwritten\n"));
    let _ = std::fs::remove_dir_all(&folder);

    let (code, _, err) = run(&["sign", "update.json", "--key", "k"]);
    assert_eq!(code, Some(2));
    assert!(
        err.contains("error: the following arguments are required: --public-key"),
        "{err}"
    );
    let (code, _, err) = run(&["publish"]);
    assert_eq!(code, Some(2));
    assert!(err.contains("invalid choice: 'publish'"), "{err}");
}
