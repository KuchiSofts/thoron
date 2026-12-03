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

fn help(program: &str, args: &[&str], columns: &str) -> (Option<i32>, String) {
    let out = Command::new(program)
        .args(args)
        .env("COLUMNS", columns)
        .output()
        .unwrap();
    (out.status.code(), String::from_utf8_lossy(&out.stdout).into())
}

#[test]
fn test_the_help_is_argparse_s() {
    // what tools/release/key_ceremony.py and key_ceremony_sandbox.py printed, their docstrings naming these programs
    let top = format!(
        "usage: thoron-key-ceremony [-h] {{make,backup,restore-test,unlock,lock,show}} ...\n\n{}\npositional \
         arguments:\n  {{make,backup,restore-test,unlock,lock,show}}\n\noptions:\n  -h, --help            show this \
         help message and exit\n",
        thoron_key_ceremony::cli::DOC
    );
    for flag in ["--help", "-h"] {
        assert_eq!(help(CEREMONY, &[flag], "100"), (Some(0), top.clone()));
    }
    let make = "usage: thoron-key-ceremony make [-h] --out OUT [--allow-network]\n\noptions:\n  -h, --help       show \
                this help message and exit\n  --out OUT\n  --allow-network  make test keys on a computer with a \
                network\n";
    assert_eq!(help(CEREMONY, &["make", "-h"], "80"), (Some(0), make.to_string()));
    let (code, text) = help(CEREMONY, &["show", "--help"], "80");
    assert_eq!(
        (code, text.as_str()),
        (
            Some(0),
            "usage: thoron-key-ceremony show [-h] --public PUBLIC\n\noptions:\n  -h, --help       show this help \
             message and exit\n  --public PUBLIC\n"
        )
    );
    let sandbox = format!(
        "usage: thoron-key-ceremony-sandbox [-h] [--out OUT]\n                                   [--restore-test \
         RESTORE_TEST]\n                                   [--public PUBLIC]\n                                   \
         [--passphrase-file PASSPHRASE_FILE]\n                                   [--make-passphrase \
         MAKE_PASSPHRASE]\n                                   [--copy-to COPY_TO] [--timeout TIMEOUT]\n\n{}\n\
         options:\n  -h, --help            show this help message and exit\n  --out OUT             a new folder: \
         the encrypted backup and public/\n  --restore-test RESTORE_TEST\n                        only the restore \
         test of this backup, in the Sandbox\n  --public PUBLIC       with --restore-test: the public halves as \
         published\n  --passphrase-file PASSPHRASE_FILE\n                        with --restore-test: the file the \
         passphrase is in\n  --make-passphrase MAKE_PASSPHRASE\n                        a new file: a random \
         passphrase is made and kept there\n  --copy-to COPY_TO     another folder for the backup\n  --timeout \
         TIMEOUT     seconds to wait for the ceremony\n",
        thoron_key_ceremony::sandbox::DOC
    );
    for flag in ["--help", "-h"] {
        assert_eq!(help(SANDBOX, &[flag], "80"), (Some(0), sandbox.clone()));
    }
    // a subcommand's mistake shows its own usage, as argparse's subparser did
    let (code, _, err) = run(CEREMONY, &["unlock", "--backup", "b"]);
    assert_eq!(code, Some(2));
    assert!(
        err.starts_with("usage: thoron-key-ceremony unlock [-h] --backup BACKUP --out OUT\nthoron-key-ceremony unlock: error: the following arguments are required: --out\n"),
        "{err}"
    );
}

#[test]
fn test_no_gpg_ends_as_python_s_uncaught_error() {
    // subprocess raised FileNotFoundError for a missing gpg, which key_ceremony.py did not catch: the traceback's
    // last line, exit status 1; what make had written is wiped
    let folder = std::env::temp_dir().join(format!("thoron-kc-nogpg-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    let path = folder.join("k").to_string_lossy().into_owned();
    let out = Command::new(CEREMONY)
        .args(["make", "--out", &path, "--allow-network"])
        .env(
            "PATH",
            if cfg!(windows) {
                r"C:\Windows\system32"
            } else {
                "/nonexistent"
            },
        )
        .output()
        .unwrap();
    let err = String::from_utf8_lossy(&out.stderr);
    let want = if cfg!(windows) {
        "FileNotFoundError: [WinError 2] The system cannot find the file specified
"
        .to_string()
    } else {
        "FileNotFoundError: [Errno 2] No such file or directory: 'gpg'
"
        .to_string()
    };
    assert_eq!((out.status.code(), err.as_ref()), (Some(1), want.as_str()));
    assert!(!folder.join("k").exists());
    let _ = std::fs::remove_dir_all(&folder);
}
