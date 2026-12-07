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
    // the help is wrapped for the terminal's width, as argparse wraps it: a fixed one here
    let out = Command::new(PROGRAM).args(args).env("COLUMNS", "80").output().unwrap();
    (
        out.status.code(),
        String::from_utf8_lossy(&out.stdout).into(),
        String::from_utf8_lossy(&out.stderr).into(),
    )
}

/// argparse's usage line for a terminal 80 wide.
const USAGE: &str = "usage: thoron-exe-rename [-h] [--thoron THORON] [--thorium THORIUM]
                         [--backup-dir BACKUP_DIR]
                         {plan,apply,restore}
";

#[test]
fn its_help_and_its_arguments() {
    // the Python tool's argparse: its usage, help and words on stderr, exit status 2
    let (code, out, _) = run(&["--help".as_ref()]);
    assert_eq!(code, Some(0));
    assert!(
        out.starts_with(&format!(
            "{USAGE}\nMove a Thoron install made before the program file rename"
        )),
        "{out}"
    );
    assert!(
        out.ends_with(
            "    thoron-exe-rename restore --backup-dir <same folder>\n\npositional arguments:\n  \
             {plan,apply,restore}\n\noptions:\n  -h, --help            show this help message and exit\n  --thoron \
             THORON\n  --thorium THORIUM\n  --backup-dir BACKUP_DIR\n"
        ),
        "{out}"
    );
    for (args, error) in [
        (&[][..], "the following arguments are required: action"),
        (
            &["bogus"],
            "argument action: invalid choice: 'bogus' (choose from plan, apply, restore)",
        ),
        (&["plan", "apply"], "unrecognized arguments: apply"),
        (&["plan", "--bogus", "x"], "unrecognized arguments: --bogus x"),
        (
            &["plan", "--backup-dir"],
            "argument --backup-dir: expected one argument",
        ),
    ] {
        let args: Vec<&std::ffi::OsStr> = args.iter().map(|arg| arg.as_ref()).collect();
        let (code, out, err) = run(&args);
        assert_eq!((code, out.as_str()), (Some(2), ""));
        assert_eq!(err, format!("{USAGE}thoron-exe-rename: error: {error}\n"));
    }
}

#[cfg(windows)]
#[test]
fn refusals_that_change_nothing() {
    // parser.error(...) of the Python tool, after the command line was read
    let (code, out, err) = run(&["restore".as_ref()]);
    assert_eq!((code, out.as_str()), (Some(2), ""));
    assert_eq!(
        err,
        format!("{USAGE}thoron-exe-rename: error: restore needs --backup-dir\n")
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
