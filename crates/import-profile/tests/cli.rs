// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The program itself, as a person runs it: its arguments, an import, the report beside the destination.

use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, SystemTime};

const PROGRAM: &str = env!("CARGO_BIN_EXE_thoron-import-profile");

struct Temp(PathBuf);

impl Temp {
    fn new(name: &str) -> Temp {
        let root = std::env::temp_dir().join(format!("thoron-ip-cli-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        Temp(root)
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// A closed Thorium profile: written a minute ago, so no browser can still be closing it.
fn thorium(root: &Path) -> PathBuf {
    let source = root.join("Thorium").join("User Data");
    fs::create_dir_all(source.join("Default")).unwrap();
    fs::write(source.join("Local State"), "{}").unwrap();
    fs::write(source.join("Default").join("Preferences"), "{}").unwrap();
    fs::write(
        source.join("Default").join("Bookmarks"),
        r#"{"roots": {"other": {"type": "url"}}}"#,
    )
    .unwrap();
    let minute_ago = SystemTime::now() - Duration::from_secs(60);
    for file in ["Local State", "Default/Preferences", "Default/Bookmarks"] {
        File::options()
            .write(true)
            .open(source.join(file))
            .unwrap()
            .set_modified(minute_ago)
            .unwrap();
    }
    source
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

#[test]
fn an_import_then_one_into_a_profile_that_is_there() {
    let tmp = Temp::new("import");
    let source = thorium(&tmp.0);
    let dest = tmp.0.join("Thoron").join("User Data");
    let (code, out, _) = run(&["--from".as_ref(), source.as_os_str(), "--to".as_ref(), dest.as_os_str()]);
    assert_eq!(code, Some(0), "{out}");
    assert!(
        out.starts_with("import: copied 3 files (0.00 GB), every file verified\n  Default: 1 bookmarks,"),
        "{out}"
    );
    assert!(out.ends_with("  not brought over: nothing\n"), "{out}");
    let report = fs::read_to_string(tmp.0.join("Thoron").join("Thoron import report.json")).unwrap();
    assert!(report.starts_with("{"), "{report}");
    assert_eq!(
        fs::read(dest.join("Default").join("Bookmarks")).unwrap(),
        fs::read(source.join("Default").join("Bookmarks")).unwrap()
    );
    // again, now into a profile: refused, nothing changed
    let (code, out, _) = run(&["--from".as_ref(), source.as_os_str(), "--to".as_ref(), dest.as_os_str()]);
    assert_eq!(code, Some(1));
    assert!(out.starts_with("import: ") && out.trim_end().ends_with("already holds a profile; nothing was changed"));
}

#[test]
fn a_source_written_a_moment_ago_waits() {
    let tmp = Temp::new("moment");
    let source = thorium(&tmp.0);
    fs::write(source.join("Default").join("Preferences"), "{}").unwrap();
    let dest = tmp.0.join("Thoron");
    let from = format!("--from={}", source.display());
    let to = format!("--to={}", dest.display());
    let (code, out, _) = run(&[from.as_ref(), to.as_ref()]);
    assert_eq!(code, Some(1));
    assert_eq!(
        out,
        "import: the source was written a moment ago (Preferences), so its browser may still be closing; wait half \
         a minute and import again\n"
    );
    assert!(!dest.exists());
}

#[test]
fn wrong_arguments_are_refused_with_the_usage() {
    // the Python tool's argparse: its usage and words on stderr, exit status 2
    const USAGE: &str = "usage: thoron-import-profile [-h] --from SOURCE --to DEST\n";
    for (args, error) in [
        (&["--from", "x"][..], "the following arguments are required: --to"),
        (&["--to"], "argument --to: expected one argument"),
        (&["--from", "a", "--to", "b", "c"], "unrecognized arguments: c"),
    ] {
        let args: Vec<&std::ffi::OsStr> = args.iter().map(|arg| arg.as_ref()).collect();
        let (code, out, err) = run(&args);
        assert_eq!((code, out.as_str()), (Some(2), ""));
        assert_eq!(err, format!("{USAGE}thoron-import-profile: error: {error}\n"));
    }
    let (code, out, _) = run(&["--help".as_ref()]);
    assert_eq!(code, Some(0));
    assert!(out.starts_with(USAGE), "{out}");
    assert!(out.contains("\n    thoron-import-profile --from \"%LOCALAPPDATA%\\Thorium\\User Data\" --to"));
    assert!(out.ends_with(
        "\noptions:\n  -h, --help     show this help message and exit\n  --from SOURCE  Thorium 'User Data' \
         folder\n  --to DEST      Thoron 'User Data' folder\n"
    ));
}
