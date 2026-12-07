// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The program itself, as a person runs it: its help, its arguments, and what it prints for made-up folders (never
//! the user's own: the environment's folders are made up here).

use std::fs;
use std::path::PathBuf;
use std::process::Command;

const PROGRAM: &str = env!("CARGO_BIN_EXE_thoron-detect");

struct Temp(PathBuf);

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn temp(name: &str) -> Temp {
    let root = std::env::temp_dir().join(format!("thoron-detect-cli-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(&root).unwrap();
    Temp(root)
}

/// The program with made-up user folders under `root` and a terminal 80 wide: exit status, stdout, stderr.
fn run(root: &std::path::Path, args: &[&str]) -> (Option<i32>, String, String) {
    let out = Command::new(PROGRAM)
        .args(args)
        .env("COLUMNS", "80")
        .env("LOCALAPPDATA", root.join("Local"))
        .env("APPDATA", root.join("Roaming"))
        .output()
        .unwrap();
    (
        out.status.code(),
        String::from_utf8(out.stdout).unwrap(),
        String::from_utf8(out.stderr).unwrap(),
    )
}

const USAGE: &str = "usage: thoron-detect [-h] [--json]\n";

#[test]
fn the_help_is_the_python_tool_s_argparse_help() {
    let tmp = temp("help");
    for flag in ["--help", "-h"] {
        let (code, out, err) = run(&tmp.0, &[flag]);
        assert_eq!((code, err.as_str()), (Some(0), ""));
        assert!(
            out.starts_with(&format!(
                "{USAGE}\nWhich browsers of the Chromium family this Windows user has, and their profiles (ROADMAP \
                 P3.13, I9).\n"
            )),
            "{out}"
        );
        assert!(
            out.ends_with(
                "    thoron-detect --json\n\noptions:\n  -h, --help  show this help message and exit\n  --json\n"
            ),
            "{out}"
        );
    }
}

#[test]
fn wrong_arguments_are_refused_as_argparse_refused_them() {
    let tmp = temp("wrong");
    for (args, error) in [
        (&["--bogus"][..], "unrecognized arguments: --bogus"),
        (&["--json", "x"], "unrecognized arguments: x"),
        (&["--json=1"], "argument --json: ignored explicit argument '1'"),
    ] {
        let (code, out, err) = run(&tmp.0, args);
        assert_eq!((code, out.as_str()), (Some(2), ""));
        assert_eq!(err, format!("{USAGE}thoron-detect: error: {error}\n"));
    }
    // a unique beginning of an option is the option
    let (code, out, _) = run(&tmp.0, &["--js"]);
    assert_eq!((code, out.as_str()), (Some(0), "[]\n"));
}

#[test]
fn what_it_finds_in_made_up_folders() {
    let tmp = temp("finds");
    let thorium = tmp.0.join("Local").join("Thorium").join("User Data");
    fs::create_dir_all(thorium.join("Default")).unwrap();
    fs::write(thorium.join("Default").join("Preferences"), "{}").unwrap();
    fs::write(
        thorium.join("Local State"),
        r#"{"profile": {"info_cache": {"Default": {"name": "Café"}}}}"#,
    )
    .unwrap();
    fs::write(thorium.join("lockfile"), "").unwrap();
    let (code, out, _) = run(&tmp.0, &[]);
    assert_eq!(code, Some(0));
    assert_eq!(
        out,
        "Thorium (running: close it before an import): 1 profile(s)\n  Default: Caf\u{e9}\n"
    );
    let (code, out, _) = run(&tmp.0, &["--json"]);
    assert_eq!(code, Some(0));
    assert_eq!(
        out,
        format!(
            "[\n  {{\n    \"browser\": \"Thorium\",\n    \"folder\": {},\n    \"running\": true,\n    \"profiles\": \
             [\n      {{\n        \"folder\": \"Default\",\n        \"name\": \"Caf\u{e9}\"\n      }}\n    ]\n  }}\n]\n",
            thoron_common::pyjson::dumps(
                &thoron_common::pyjson::Value::str(&thorium.display().to_string()),
                thoron_common::pyjson::Style::default()
            )
        )
    );
    let empty = temp("empty");
    let (code, out, _) = run(&empty.0, &[]);
    assert_eq!(
        (code, out.as_str()),
        (Some(0), "no browser of the Chromium family was found for this user\n")
    );
}
