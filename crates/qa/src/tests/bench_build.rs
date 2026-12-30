// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The build a benchmark names: `thoron-qa bench` reads it from the browser it measured, and the release tools
//! take a result only for that build (ROADMAP Q.3).

use std::fs;

use thoron_common::pyjson::json;

use super::Temp;
use crate::bench::*;
use crate::py;

#[test]
fn test_the_result_names_the_build_it_measured_whatever_the_label_says() {
    let tmp = Temp::new("bench-build");
    let folder = tmp.path().join("Chrome-bin");
    fs::create_dir_all(folder.join("158.0.8127.3010")).unwrap();
    let env = Env {
        run_startup: Box::new(|_, _, _, runs| Ok(vec![300.0; runs as usize])),
        run_memory: Box::new(|_, _, _, runs, _| Ok(vec![100.0; runs as usize])),
        run_idle_cpu: Box::new(|_, _, _, runs| Ok(vec![0.1; runs as usize])),
        ..Env::default()
    };
    let out = tmp.path().join("r.json");
    let a = Options {
        browser: folder.join("thoron.exe"),
        work: tmp.path().to_path_buf(),
        runs: 3,
        startup_runs: 3,
        warmup: 1,
        profiles: false,
        profile_windows: false,
        series: 1,
        tabs: None,
        busy_tabs: None,
        different_sites: false,
        label: "Thoron 159.0.1.2".into(),
        out: out.clone(),
        md: None,
    };
    let (mut printed, mut err) = (Vec::new(), Vec::new());
    assert_eq!(main(&env, &a, &mut printed, &mut err), 0);
    let written = py::loads(&fs::read_to_string(&out).unwrap()).unwrap();
    // the label is what a person called the browser; the build is read from the browser's own folder
    assert_eq!(written["browser"], json!("Thoron 159.0.1.2"));
    assert_eq!(written["version"], json!("158.0.8127.3010"));
    assert_eq!(build_of(&folder.join("thoron.exe")), "158.0.8127.3010");
    // the binary that ran is not there in this folder: the result says so with an empty hash
    assert_eq!(written["binary_sha256"], json!(""));
    // two version folders: which one ran is not known, so the result names none and the gate refuses it
    fs::create_dir_all(folder.join("158.0.8127.3000")).unwrap();
    assert_eq!(build_of(&folder.join("thoron.exe")), "");
}

/// On Linux the browser of a portable copy is inside its version folder, not beside it (ROADMAP P3.23).
#[test]
fn test_a_program_inside_its_version_folder_names_that_build() {
    let tmp = Temp::new("bench-inside");
    let folder = tmp.0.join("Application").join("160.0.8195.8002");
    fs::create_dir_all(folder.join("locales")).unwrap();
    assert_eq!(build_of(&folder.join("thoron")), "160.0.8195.8002");
    // a path that goes out of the folder and back is the same file
    fs::write(folder.join("thoron"), "").unwrap();
    assert_eq!(
        build_of(&folder.join("locales").join("..").join("thoron")),
        "160.0.8195.8002"
    );
    let other = tmp.0.join("Application").join("160.0.8195");
    fs::create_dir_all(&other).unwrap();
    assert_eq!(build_of(&other.join("thoron")), "");
}

/// ROADMAP Q.16: the result names the binary it measured, by its SHA-256, on Windows and on Linux alike.
#[test]
fn test_the_result_names_the_binary_it_measured() {
    let tmp = Temp::new("bench-binary");
    let folder = tmp.path().join("Chrome-bin");
    let browser = folder.join(if cfg!(windows) { "thoron.exe" } else { "thoron" });
    let binary = if cfg!(windows) {
        folder.join("158.0.8127.3010").join("chrome.dll")
    } else {
        browser.clone()
    };
    fs::create_dir_all(binary.parent().unwrap()).unwrap();
    fs::write(&browser, b"program").unwrap();
    fs::write(&binary, b"the measured browser").unwrap();
    let env = Env {
        run_startup: Box::new(|_, _, _, runs| Ok(vec![300.0; runs as usize])),
        run_memory: Box::new(|_, _, _, runs, _| Ok(vec![100.0; runs as usize])),
        run_idle_cpu: Box::new(|_, _, _, runs| Ok(vec![0.1; runs as usize])),
        ..Env::default()
    };
    let out = tmp.path().join("r.json");
    let a = Options {
        browser,
        work: tmp.path().to_path_buf(),
        runs: 3,
        startup_runs: 3,
        warmup: 1,
        profiles: false,
        profile_windows: false,
        series: 1,
        tabs: None,
        busy_tabs: None,
        different_sites: false,
        label: String::new(),
        out: out.clone(),
        md: None,
    };
    let (mut printed, mut err) = (Vec::new(), Vec::new());
    assert_eq!(main(&env, &a, &mut printed, &mut err), 0);
    let written = py::loads(&fs::read_to_string(&out).unwrap()).unwrap();
    assert_eq!(
        written["binary_sha256"],
        json!(crate::binary::bytes_sha256(b"the measured browser"))
    );
}
