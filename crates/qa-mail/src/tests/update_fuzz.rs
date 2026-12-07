// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The tests of `thoron-qa-mail update-fuzz`: what needs no fuzzer.

use thoron_update_manifest as mf;

use super::Temp;
use crate::update_fuzz::*;

#[test]
fn test_every_manifest_seed_is_a_manifest_the_reference_reads() {
    let hosts = mf::Hosts::new(&["github.com"]).unwrap();
    for data in manifests().unwrap() {
        let content = mf::parse(&data, &hosts).unwrap();
        let channel = content.get("channel").and_then(|c| c.as_str()).unwrap();
        assert!(["stable", "beta"].contains(&channel));
    }
}

#[test]
fn test_the_delta_lists_have_the_format_of_the_delta_tool() {
    for data in delta_lists() {
        let d: thoron_common::pyjson::Value = thoron_common::pyjson::loads_bytes(&data).unwrap();
        assert_eq!(
            (d["format"].as_i64(), d["from"].as_str(), d["to"].as_str()),
            (Some(1), Some(FROM), Some(TO))
        );
        assert!(!d["files"].as_array().unwrap().is_empty());
    }
    // as json.dumps(..., indent=1) writes it
    let first = String::from_utf8(delta_lists()[0].clone()).unwrap();
    assert!(first.starts_with("{\n \"format\": 1,\n \"from\": \"158.0.8127.3010\",\n \"to\": \"158.0.8127.6500\",\n \"files\": [\n  {\n   \"path\": \"thoron.dll\","));
}

#[test]
fn test_seeds_are_written_with_the_byte_that_picks_the_copy() {
    let tmp = Temp::new("fuzz-seeds");
    let count = write_seeds(tmp.path()).unwrap();
    assert_eq!(
        count["manifest"].as_u64().unwrap() as usize,
        manifests().unwrap().len() * 7
    );
    assert_eq!(thoron_qa::py::dumps(&count), "{\"manifest\": 49, \"delta_list\": 3}");
    let mut names: Vec<_> = std::fs::read_dir(tmp.path().join("manifest"))
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .collect();
    names.sort();
    let first = std::fs::read(&names[0]).unwrap();
    assert!(PICKS.contains(&first[0]));
    assert_eq!(&first[1..2], b"{");
    // each seed is named by its SHA-1
    let name = names[0].file_name().unwrap().to_string_lossy().into_owned();
    assert_eq!(
        name,
        format!(
            "seed-{}",
            thoron_common::sha1::hex(&thoron_common::sha1::digest(&first))
        )
    );
}

const LOG: &str = "INFO: Seed: 1
#2\tINITED cov: 812 ft: 1040 corp: 49/40Kb exec/s: 0 rss: 60Mb
#65536\tpulse  cov: 1290 ft: 3120 corp: 300/200Kb exec/s: 2184 rss: 90Mb
Done 7864320 runs in 3601 second(s)
";

#[test]
fn test_a_clean_run() {
    let tmp = Temp::new("fuzz-clean");
    let found = summary(LOG, tmp.path());
    assert_eq!(
        (found.runs, found.seconds, found.coverage, found.features),
        (Some(7864320), Some(3601), Some(1290), Some(3120))
    );
    assert!(report("x", &found).starts_with("x: CLEAN"));
    assert_eq!(
        report("x", &found),
        "x: CLEAN\n- inputs run: 7864320 in 3601 s\n- coverage: 1290 edges, 3120 features\n"
    );
}

#[test]
fn test_a_crash_or_a_sanitizer_report_is_a_finding() {
    let tmp = Temp::new("fuzz-crash");
    std::fs::write(tmp.path().join("crash-0a1b"), b"x").unwrap();
    let found = summary(LOG, tmp.path());
    assert_eq!(found.findings, ["crash-0a1b"]);
    assert!(report("x", &found).contains("FOUND"));
    assert!(report("x", &found).ends_with("- finding: crash-0a1b\n"));
    let sanitized = summary(&format!("{LOG}==12==ERROR: AddressSanitizer: heap"), tmp.path());
    assert!(report("x", &sanitized).contains("FOUND"));
}

#[test]
fn test_a_run_that_never_started_is_not_clean() {
    let tmp = Temp::new("fuzz-none");
    let text = report("x", &summary("cannot open corpus", tmp.path()));
    assert!(text.contains("NOT RUN"));
    assert_eq!(
        text,
        "x: NOT RUN\n- inputs run: None in None s\n- coverage: None edges, None features\n"
    );
}

#[test]
fn test_the_fuzzer_s_command_line() {
    let tmp = Temp::new("fuzz-command");
    let artifacts = tmp.path().join("found");
    let line = command(
        std::path::Path::new("f.exe"),
        std::path::Path::new("corpus"),
        Some(std::path::Path::new("m.dict")),
        60,
        &artifacts,
    );
    assert_eq!(
        line,
        [
            "f.exe".to_string(),
            "corpus".into(),
            "-max_total_time=60".into(),
            format!("-artifact_prefix={}\\", artifacts.display()),
            "-print_final_stats=1".into(),
            "-timeout=10".into(),
            "-rss_limit_mb=2048".into(),
            "-max_len=65536".into(),
            "-dict=m.dict".into(),
        ]
    );
}
