// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The two programs themselves: their help, a refusal each, and the Sandbox's ceremony refused outside a Sandbox.

use std::process::Command;

const CEREMONY: &str = env!("CARGO_BIN_EXE_thoron-key-ceremony");
const SANDBOX: &str = env!("CARGO_BIN_EXE_thoron-key-ceremony-sandbox");

fn run(program: &str, args: &[&str]) -> (Option<i32>, String, String) {
    let out = Command::new(program).args(args).output().unwrap();
    (
        out.status.code(),
        String::from_utf8_lossy(&out.stdout).into(),
        String::from_utf8_lossy(&out.stderr).into(),
    )
}

#[test]
fn the_help_and_the_refusals() {
    let (code, out, _) = run(CEREMONY, &["--help"]);
    assert_eq!(code, Some(0));
    assert!(out.contains("thoron-key-ceremony restore-test --backup"));

    let folder = std::env::temp_dir().join(format!("thoron-kc-cli-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("a.jpg"), b"x").unwrap();
    let path = folder.to_string_lossy().into_owned();
    let (code, _, err) = run(CEREMONY, &["lock", "--keys", &path]);
    assert_eq!(code, Some(1));
    assert!(
        err.starts_with("key ceremony: ") && err.contains("nothing was deleted"),
        "{err}"
    );
    assert!(folder.join("a.jpg").exists());
    let (code, _, err) = run(CEREMONY, &["show", "--public", &path]);
    assert_eq!(code, Some(1));
    assert!(err.contains("PUBLIC-KEYS.json"), "{err}");
    let _ = std::fs::remove_dir_all(&folder);
    let (code, _, err) = run(CEREMONY, &["backup", "--keys", "k"]);
    assert_eq!(code, Some(2));
    assert!(err.contains("the following arguments are required: --out"), "{err}");

    let (code, out, _) = run(SANDBOX, &["--help"]);
    assert_eq!(code, Some(0));
    assert!(out.contains("thoron-key-ceremony-sandbox --out <new folder>"));
    let (code, _, err) = run(SANDBOX, &[]);
    assert_eq!(code, Some(2));
    assert!(err.contains("--out is needed (or --restore-test)"), "{err}");
    let (code, _, err) = run(SANDBOX, &["--restore-test", "x.thoronkeys"]);
    assert_eq!(
        (code, err.as_str()),
        (Some(1), "key ceremony: --restore-test needs --public\n")
    );
    // outside a Windows Sandbox the ceremony refuses, and nothing is shut down
    let (code, _, err) = run(SANDBOX, &["--in-sandbox"]);
    assert_eq!(code, Some(1));
    assert!(err.contains("nothing was done"), "{err}");
}
