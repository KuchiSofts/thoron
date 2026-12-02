// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The program itself, as a person runs it: its arguments and its refusals (nothing here changes the registry or
//! a shortcut).

use std::process::Command;

const PROGRAM: &str = env!("CARGO_BIN_EXE_thoron-exe-rename");

#[cfg(windows)]
struct Temp(std::path::PathBuf);

#[cfg(windows)]
impl Temp {
    fn new(name: &str) -> Temp {
        let root = std::env::temp_dir().join(format!("thoron-er-cli-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        Temp(root)
    }
}

#[cfg(windows)]
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn run(args: &[&std::ffi::OsStr]) -> (Option<i32>, String, String) {
    let out = Command::new(PROGRAM).args(args).output().unwrap();
    (
        out.status.code(),
        String::from_utf8_lossy(&out.stdout).into(),
        String::from_utf8_lossy(&out.stderr).into(),
    )
}

#[test]
fn its_help_and_its_arguments() {
    let (code, out, _) = run(&["--help".as_ref()]);
    assert_eq!(code, Some(0));
    assert!(
        out.starts_with("Move a Thoron install made before the program file rename"),
        "{out}"
    );
    assert!(
        out.contains("thoron-exe-rename restore --backup-dir <same folder>"),
        "{out}"
    );
    let (code, _, err) = run(&[]);
    assert_eq!(code, Some(2));
    assert!(
        err.starts_with("thoron-exe-rename: the following arguments are required: action"),
        "{err}"
    );
    let (code, _, err) = run(&["bogus".as_ref()]);
    assert_eq!(code, Some(2));
    assert!(
        err.starts_with(
            "thoron-exe-rename: argument action: invalid choice: 'bogus' (choose from 'plan', 'apply', 'restore')"
        ),
        "{err}"
    );
    let (code, _, err) = run(&["plan".as_ref(), "apply".as_ref()]);
    assert_eq!(code, Some(2));
    assert!(
        err.starts_with("thoron-exe-rename: unrecognized arguments: apply"),
        "{err}"
    );
    let (code, _, err) = run(&["plan".as_ref(), "--backup".as_ref(), "x".as_ref()]);
    assert_eq!(code, Some(2));
    assert!(err.starts_with("thoron-exe-rename: unknown argument --backup"), "{err}");
}

#[cfg(windows)]
#[test]
fn refusals_that_change_nothing() {
    let (code, _, err) = run(&["restore".as_ref()]);
    assert_eq!(code, Some(2));
    assert!(
        err.starts_with("thoron-exe-rename: restore needs --backup-dir"),
        "{err}"
    );
    let tmp = Temp::new("refused");
    let folder = tmp.0.join("Thorium").join("Application");
    let (code, out, _) = run(&["plan".as_ref(), "--thoron".as_ref(), folder.as_os_str()]);
    assert_eq!(code, Some(1));
    assert_eq!(
        out,
        format!(
            "refused, nothing changed: {} is not a Thoron program folder (...\\Thoron\\Application)\n",
            folder.display()
        )
    );
    // a folder given with '/' and a trailing one is written as pathlib wrote it
    let given = format!("{}/Thoron/Application/", tmp.0.display());
    let (code, out, _) = run(&["plan".as_ref(), "--thoron".as_ref(), given.as_ref()]);
    assert_eq!(code, Some(1));
    assert_eq!(
        out,
        format!(
            "refused, nothing changed: {} is missing: install the build with thoron.exe first\n",
            tmp.0.join("Thoron").join("Application").join("thoron.exe").display()
        )
    );
    // an undo record that is not there
    let (code, _, err) = run(&[
        "restore".as_ref(),
        "--backup-dir".as_ref(),
        tmp.0.join("nothing").as_os_str(),
    ]);
    assert_eq!(code, Some(1));
    assert!(err.starts_with("thoron-exe-rename: "), "{err}");
}
