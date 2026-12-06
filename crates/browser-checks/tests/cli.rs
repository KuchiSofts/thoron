// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The program itself, as a person runs it: its command lines (checked against what Python's argparse printed and
//! read for the same ones, tests/data/argparse.json), an error Python did not catch, and a Manifest V2 check with
//! the stand-in browser.

use std::ffi::{OsStr, OsString};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use thoron_browser_checks::system::{mkdtemp, py_to_os, rmtree};
use thoron_browser_checks::value::{loads, Int, Value, MOST_DEPTH};
use thoron_browser_checks::{parse, Command as Check, Parse};

const PROGRAM: &str = env!("CARGO_BIN_EXE_thoron-browser-checks");

struct Temp(PathBuf);

impl Temp {
    fn new() -> Temp {
        Temp(mkdtemp("thoron-cli-", &std::env::temp_dir()).unwrap())
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        rmtree(&self.0);
    }
}

/// A stand-in browser: `cargo test` builds examples/<name>.rs into target/<profile>/examples, a few folders above
/// the test program.
fn fake(name: &str) -> PathBuf {
    let exe = std::env::current_exe().unwrap();
    let file = format!("{name}{}", std::env::consts::EXE_SUFFIX);
    exe.ancestors()
        .map(|dir| dir.join("examples").join(&file))
        .find(|path| path.is_file())
        .unwrap_or_else(|| panic!("examples/{file} is missing: `cargo test` builds examples/{name}.rs"))
}

fn run_in(dir: Option<&Path>, args: &[&OsStr], columns: Option<&str>) -> (Option<i32>, String, String) {
    let mut command = Command::new(PROGRAM);
    command.args(args);
    if let Some(dir) = dir {
        command.current_dir(dir);
    }
    match columns {
        Some(columns) => command.env("COLUMNS", columns),
        None => command.env_remove("COLUMNS"),
    };
    let out = command.output().unwrap();
    (
        out.status.code(),
        String::from_utf8_lossy(&out.stdout).into(),
        String::from_utf8_lossy(&out.stderr).into(),
    )
}

fn text(value: &Value) -> String {
    match value {
        Value::Str(text) => text.to_string_lossy(),
        other => panic!("not a string: {other:?}"),
    }
}

/// A path as Python spelled it on Windows, where the fixture was made, in this system's spelling.
fn spelled(value: &Value) -> PathBuf {
    let text = text(value);
    PathBuf::from(if cfg!(windows) { text } else { text.replace('\\', "/") })
}

#[test]
fn the_command_lines_read_as_python_argparse_read_them() {
    // made with Python 3.12: smoke.main and mv2_check.main given each command line (the program named as here,
    // the module text's command line as here), what they printed and their exit status; for the command lines
    // they accepted, the values they ran with
    let fixture = loads(include_str!("data/argparse.json"), MOST_DEPTH).unwrap();
    let Value::List(cases) = fixture else { panic!("a list") };
    for case in &cases {
        let field = |key: &str| case.index(key).unwrap();
        let Value::List(argv) = field("argv") else {
            panic!("argv")
        };
        let mut args: Vec<OsString> = vec![text(field("cmd")).into()];
        args.extend(argv.iter().map(|arg| match arg {
            Value::Str(arg) => py_to_os(arg),
            other => panic!("{other:?}"),
        }));
        let shown = format!("{args:?} at {} columns", text(field("columns")));
        match field("code") {
            Value::None => {
                let Value::List(ran) = field("ran") else { panic!("ran") };
                let Parse::Run(check) = parse(&args, 80) else {
                    panic!("{shown} is not read")
                };
                match check {
                    Check::Smoke {
                        browser,
                        work,
                        timeout,
                        jxl_sample,
                    } => {
                        assert_eq!(browser, spelled(&ran[0]), "{shown}");
                        assert_eq!(work, spelled(&ran[1]), "{shown}");
                        assert_eq!(Value::Int(timeout), ran[2], "{shown}");
                        assert_eq!(jxl_sample, (ran[3] != Value::None).then(|| spelled(&ran[3])), "{shown}");
                    }
                    Check::Mv2Check {
                        browser,
                        extension,
                        work,
                        timeout,
                        mode,
                    } => {
                        assert_eq!(browser, spelled(&ran[0]), "{shown}");
                        assert_eq!(extension.is_some(), ran[1] != Value::None, "{shown}");
                        assert_eq!(work, spelled(&ran[2]), "{shown}");
                        assert_eq!(Value::Int(timeout), ran[3], "{shown}");
                        let flags = [mode.headed, mode.bundled, mode.native, mode.visible].map(Value::Bool);
                        assert_eq!(flags.to_vec(), ran[4..8].to_vec(), "{shown}");
                    }
                }
            }
            Value::Int(code) => {
                let args: Vec<&OsStr> = args.iter().map(OsString::as_os_str).collect();
                let (got, stdout, stderr) = run_in(None, &args, Some(&text(field("columns"))));
                assert_eq!(
                    got.map(|c| Int::from(i64::from(c))),
                    Some(code.clone()),
                    "{shown}: {stderr}"
                );
                assert_eq!(stdout, text(field("stdout")), "{shown}");
                assert_eq!(stderr, text(field("stderr")), "{shown}");
            }
            other => panic!("{other:?}"),
        }
    }
}

#[test]
fn the_program_names_its_checks() {
    let (code, _, err) = run_in(None, &[], None);
    assert_eq!(code, Some(2));
    assert_eq!(
        err,
        "usage: thoron-browser-checks [-h] {smoke,mv2-check} ...\nthoron-browser-checks: error: the following \
         arguments are required: command\n"
    );
    let (code, _, err) = run_in(None, &["smok".as_ref()], None);
    assert_eq!(code, Some(2));
    assert!(err.ends_with("error: argument command: invalid choice: 'smok' (choose from 'smoke', 'mv2-check')\n"));
    let (code, out, _) = run_in(None, &["--help".as_ref()], None);
    assert_eq!(code, Some(0));
    assert!(
        out.starts_with("usage: thoron-browser-checks [-h] {smoke,mv2-check} ...\n"),
        "{out}"
    );
}

#[test]
fn an_error_python_did_not_catch_ends_the_program_as_it_did() {
    // the JPEG XL sample is read before any browser starts; Python's open() error, its last traceback line
    let tmp = Temp::new();
    let browser = fake("fake_browser");
    let args: [&OsStr; 7] = [
        "smoke".as_ref(),
        "--browser".as_ref(),
        browser.as_os_str(),
        "--work".as_ref(),
        "work".as_ref(),
        "--jxl-sample".as_ref(),
        "nope.jxl".as_ref(),
    ];
    let (code, out, err) = run_in(Some(&tmp.0), &args, None);
    assert_eq!(code, Some(1));
    assert_eq!(out, "");
    assert_eq!(
        err,
        "FileNotFoundError: [Errno 2] No such file or directory: 'nope.jxl'\n"
    );
    assert!(tmp.0.join("work").is_dir());
}

#[test]
fn a_manifest_v2_check_with_the_stand_in_browser() {
    let tmp = Temp::new();
    let ext = tmp.0.join("ext");
    fs::create_dir(&ext).unwrap();
    let work = tmp.0.join("work");
    let browser = fake("fake_mv2_browser");
    let args: [&OsStr; 7] = [
        "mv2-check".as_ref(),
        "--browser".as_ref(),
        browser.as_os_str(),
        "--extension".as_ref(),
        ext.as_os_str(),
        "--work".as_ref(),
        work.as_os_str(),
    ];
    let (code, out, err) = run_in(None, &args, None);
    assert_eq!(code, Some(0), "{out}{err}");
    assert!(
        out.starts_with(
            "{\n  \"verdict\": \"works\",\n  \"reasons\": [\n    \"network blocking: yes (ad requests reaching the \
             server: 0 with the extension, 10 without)\",\n    \"cosmetic filtering: yes\"\n  ],\n  \"control\": {\n    \
             \"ok\": true,\n    \"exit_code\": 0,\n    \"ad_requests\": 10,\n    \"ad_hits\": [\n      0,\n      1,\n"
        ),
        "{out}"
    );
    let report = out.strip_suffix("MV2 CHECK: WORKS\n").expect("the verdict line");
    let report = loads(report, MOST_DEPTH).unwrap();
    let page = report.index("with_extension").unwrap().index("page").unwrap();
    assert_eq!(page.index("ad_element_hidden").unwrap(), &Value::Bool(true));
    assert_eq!(
        report
            .index("with_extension")
            .unwrap()
            .index("late_ad_requests")
            .unwrap(),
        &Value::int(0)
    );
    // the throwaway profiles are gone
    assert_eq!(fs::read_dir(&work).unwrap().count(), 0);
}
