// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The program itself, as a person runs it: its help and the command lines it refuses (no browser is started).

use std::process::Command;

const PROGRAM: &str = env!("CARGO_BIN_EXE_thoron-demo");

// argparse's own layout (Python 3.12, 80 columns): the second line lines up under the first option
const USAGE: &str = concat!(
    "usage: thoron-demo [-h] --browser BROWSER --scene {probe,adblock,mail,shots}\n",
    "                   --out OUT [--work WORK] [--keep-frames]\n",
);

fn run(args: &[&str]) -> (i32, String, String) {
    let out = Command::new(PROGRAM).args(args).output().unwrap();
    (
        out.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

#[test]
fn help_is_the_docstring_and_the_options() {
    let (code, out, err) = run(&["--help"]);
    assert_eq!((code, err.as_str()), (0, ""));
    assert!(out.starts_with(USAGE), "{out}");
    assert!(out.contains("\n\nThoron's demo recordings: the animated pictures in the README and the wiki, made again"));
    assert!(out.contains("    thoron-demo --browser <out>\\thoron.exe --scene adblock --out docs/media\n"));
    assert!(out.contains("\noptions:\n  -h, --help            show this help message and exit\n"));
    let indent = " ".repeat(24);
    assert!(out.contains(&format!(
        "  --scene {{probe,adblock,mail,shots}}\n{indent}probe: one picture and the elements UI Automation\n\
         {indent}sees, for a new scene\n"
    )));
    assert!(out.ends_with("  --keep-frames\n"), "{out}");
}

#[test]
fn every_required_option_is_asked_for() {
    let (code, out, err) = run(&[]);
    assert_eq!((code, out.as_str()), (2, ""));
    assert_eq!(
        err,
        format!("{USAGE}thoron-demo: error: the following arguments are required: --browser, --scene, --out\n")
    );
}

#[test]
fn a_scene_it_does_not_know_is_refused() {
    let (code, _, err) = run(&["--browser", "b.exe", "--scene", "video", "--out", "o"]);
    assert_eq!(code, 2);
    assert!(err.ends_with(
        "thoron-demo: error: argument --scene: invalid choice: 'video' (choose from probe, adblock, mail, shots)\n"
    ));
    let (code, _, err) = run(&[
        "--browser",
        "b.exe",
        "--scene",
        "shots",
        "--out",
        "o",
        "--keep-frames=yes",
    ]);
    assert_eq!(code, 2);
    assert!(err.ends_with("thoron-demo: error: argument --keep-frames: ignored explicit argument 'yes'\n"));
}
