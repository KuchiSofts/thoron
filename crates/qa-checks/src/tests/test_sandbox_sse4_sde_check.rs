// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The Windows SSE4 check under Intel SDE (ROADMAP P2.7): what passes and what fails, from made-up results and
//! chip-check reports (the real run is in Windows Sandbox). tools/qa/tests/test_sandbox_sse4_sde_check.py.

use super::{json, Temp};
use crate::pyjson::Value;
use crate::sandbox_sse4_sde_check as sc;
use std::fs;
use std::path::{Path, PathBuf};

const ERROR: &str =
    "TID 0 SDE-ERROR: Executed instruction not valid for specified chip (WESTMERE): 0x1: vxorps xmm0, xmm0, xmm0\n";

fn good() -> Value {
    json(r#"{"done": true, "sse4-native-png": 1846, "sse4-sde-png": 0, "avx2-sde-png": 0}"#)
}

fn reports(out: &Path, build: &str, texts: &[&str]) {
    for (n, text) in texts.iter().enumerate() {
        fs::write(out.join(format!("{build}-chip-check.{n}.txt")), text).unwrap();
    }
}

fn step<'a>(found: &'a [(&'static str, Vec<String>)], name: &str) -> &'a Vec<String> {
    &found.iter().find(|(n, _)| *n == name).unwrap().1
}

#[test]
fn test_a_clean_sse4_build_and_a_refused_avx2_build_pass() {
    let out = Temp::new("sde-clean");
    reports(out.path(), "sse4", &["# $eof\n"; 5]);
    reports(out.path(), "avx2", &[ERROR]);
    let none: Vec<String> = Vec::new();
    assert_eq!(
        sc::problems(&good(), out.path()).unwrap(),
        [
            ("sse4, native", none.clone()),
            ("sse4, Westmere", none.clone()),
            ("avx2, control", none)
        ]
    );
}

#[test]
fn test_one_invalid_instruction_in_any_process_fails() {
    let out = Temp::new("sde-invalid");
    reports(
        out.path(),
        "sse4",
        &["# $eof\n", "# $eof\n", "# $eof\n", "# $eof\n", ERROR],
    );
    reports(out.path(), "avx2", &[ERROR]);
    let found = sc::problems(&good(), out.path()).unwrap();
    assert!(step(&found, "sse4, Westmere").contains(&"1 instruction(s) a Westmere lacks".to_string()));
}

#[test]
fn test_an_emulation_that_refuses_nothing_or_follows_no_child_fails() {
    let out = Temp::new("sde-nothing");
    reports(out.path(), "sse4", &["# $eof\n"]);
    reports(out.path(), "avx2", &["# $eof\n"]);
    let found = sc::problems(&good(), out.path()).unwrap();
    assert!(!step(&found, "avx2, control").is_empty());
    assert!(!step(&found, "sse4, Westmere").is_empty());
}

#[test]
fn test_no_page_on_the_real_processor_fails() {
    let out = Temp::new("sde-no-page");
    reports(out.path(), "sse4", &["# $eof\n"; 5]);
    reports(out.path(), "avx2", &[ERROR]);
    let mut found = good();
    found.as_dict_mut().unwrap().insert("sse4-native-png", Value::Int(0));
    assert!(!step(&sc::problems(&found, out.path()).unwrap(), "sse4, native").is_empty());
}

#[test]
fn test_the_sandbox_has_no_network_and_reads_the_builds_only() {
    let folders = [r"C:\w\in", r"C:\sde", r"C:\a", r"C:\b"].map(PathBuf::from);
    let names = ["in", "sde", "sse4", "avx2"];
    let read_only: Vec<(&str, &Path)> = names
        .iter()
        .copied()
        .zip(folders.iter().map(PathBuf::as_path))
        .collect();
    let config = sc::wsb(&read_only, Path::new(r"C:\o"));
    assert!(config.contains("<Networking>Disable</Networking>"));
    assert_eq!(config.matches("<ReadOnly>true</ReadOnly>").count(), 4);
    assert_eq!(config.matches("<ReadOnly>false</ReadOnly>").count(), 1);
    assert!(config.contains("<HostFolder>C:\\w\\in</HostFolder><SandboxFolder>C:\\Check\\in</SandboxFolder>"));
    assert!(
        sc::wsb(&[("in", Path::new("a&b<c>"))], Path::new("o")).contains("<HostFolder>a&amp;b&lt;c&gt;</HostFolder>")
    );
}
