// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! thoron-demo: Thoron's demo recordings, made again from a build (the port of the Python demo recorder, with
//! its arguments and what it printed).

use std::io::{self, Write};
use std::path::PathBuf;
use std::process::ExitCode;

use thoron_common::pyargs::{self as args, Kind, Opt, Stop};
use thoron_demo::{run, Options, DOC, SCENES};

const PROGRAM: &str = "thoron-demo";

fn main() -> ExitCode {
    let argv: Vec<String> = std::env::args().skip(1).collect();
    let opts = [
        Opt::new("--browser", Kind::Text).required(),
        Opt::new("--scene", Kind::Text)
            .required()
            .choices(&SCENES)
            .help("probe: one picture and the elements UI Automation sees, for a new scene"),
        Opt::new("--out", Kind::Text).required(),
        Opt::new("--work", Kind::Text),
        Opt::new("--keep-frames", Kind::Flag),
    ];
    let a = match args::parse(PROGRAM, DOC, &opts, &argv, None) {
        Ok(parsed) => parsed,
        Err(Stop::Help(text)) => {
            let _ = io::stdout().write_all(text.as_bytes());
            return ExitCode::SUCCESS;
        }
        Err(Stop::Error(text)) => {
            let _ = io::stderr().write_all(text.as_bytes());
            return ExitCode::from(2);
        }
    };
    let options = Options {
        browser: PathBuf::from(a.get("--browser").unwrap_or_default()),
        scene: a.get("--scene").unwrap_or_default().to_string(),
        out: PathBuf::from(a.get("--out").unwrap_or_default()),
        work: a.get("--work").map(PathBuf::from),
        keep_frames: a.flag("--keep-frames"),
    };
    let mut out = io::stdout();
    let result = run(&options, &mut out);
    let _ = out.flush();
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            // an uncaught error, as Python ends with it: its last line, exit status 1
            eprintln!("{}: {e}", thoron_demo::class_of(&e));
            ExitCode::from(1)
        }
    }
}
