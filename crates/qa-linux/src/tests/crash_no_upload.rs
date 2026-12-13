// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! Tests for thoron-qa-linux crash-no-upload (docs/qa/CRASH_TRIAGE.md, section 1).

use std::fs;
use std::path::{Path, PathBuf};

use thoron_qa::process::Process;

use crate::crash_no_upload::{self, upload_findings};
use crate::netlog::Hooks;

use super::Temp;

fn fake_hooks(write_dump: Option<&'static str>, netlog_json: &'static str) -> Hooks {
    Hooks {
        spawn: Box::new(move |line: &[String]| {
            let profile = line
                .iter()
                .find_map(|a| a.strip_prefix("--user-data-dir="))
                .map(PathBuf::from)
                .unwrap();
            let log = line
                .iter()
                .find_map(|a| a.strip_prefix("--log-net-log="))
                .map(PathBuf::from)
                .unwrap();
            assert!(line.iter().any(|a| a == "chrome://crash"), "{line:?}");
            if let Some(rel) = write_dump {
                let dump = profile.join(rel);
                fs::create_dir_all(dump.parent().unwrap()).unwrap();
                fs::write(&dump, b"MDMPfake-minidump").unwrap();
            }
            fs::write(&log, netlog_json).unwrap();
            Ok(Process::fake(1))
        }),
        stop: Box::new(|_: &mut Process, _: &Path| {}),
        sleep: Box::new(|_: f64| {}),
        ..Hooks::default()
    }
}

const CLEAN_LOG: &str = r#"{"constants":{"clientInfo":{"name":"Thoron","version":"159.0.8154.3405"}},"events":[{"params":{"method":"GET","url":"https://example.invalid/list.txt"}},{"params":{"method":"POST","url":"http://127.0.0.1:9999/local"}}]}"#;

#[test]
fn test_clean_crash_writes_dump_and_sends_no_upload_and_cleans_profile() {
    let tmp = Temp::new("crash-clean");
    let hooks = fake_hooks(Some("Crashpad/reports/abc.dmp"), CLEAN_LOG);
    let args = vec![
        "--browser".into(),
        "thoron.exe".into(),
        "--work".into(),
        tmp.path().display().to_string(),
        "--wait".into(),
        "0".into(),
    ];
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = crash_no_upload::main_with(&args, &hooks, &mut out, &mut err);
    let out = String::from_utf8(out).unwrap();
    let err = String::from_utf8(err).unwrap();
    assert_eq!(code, 0, "{out}{err}");
    assert!(out.contains("build 159.0.8154.3405"), "{out}");
    assert!(out.contains("1 local dump(s) written"), "{out}");
    assert!(out.contains("OK (local dump written, 0 upload requests)"), "{out}");
    assert!(err.is_empty(), "{err}");
    // Throwaway profile and dump must be deleted after the check.
    let remaining: Vec<_> = fs::read_dir(tmp.path()).unwrap().collect();
    assert!(remaining.is_empty(), "left behind: {remaining:?}");
}

#[test]
fn test_linux_crash_reports_pending_folder_is_detected() {
    let tmp = Temp::new("crash-linux");
    let hooks = fake_hooks(Some("Crash Reports/pending/def.dmp"), CLEAN_LOG);
    let args = vec![
        "--browser".into(),
        "thoron".into(),
        "--work".into(),
        tmp.path().display().to_string(),
        "--wait".into(),
        "0".into(),
    ];
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = crash_no_upload::main_with(&args, &hooks, &mut out, &mut err);
    assert_eq!(
        code,
        0,
        "{}{}",
        String::from_utf8_lossy(&out),
        String::from_utf8_lossy(&err)
    );
}

#[test]
fn test_fails_when_no_dump_is_written() {
    let tmp = Temp::new("crash-nodump");
    let hooks = fake_hooks(None, CLEAN_LOG);
    let args = vec![
        "--browser".into(),
        "thoron.exe".into(),
        "--work".into(),
        tmp.path().display().to_string(),
        "--wait".into(),
        "0".into(),
    ];
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = crash_no_upload::main_with(&args, &hooks, &mut out, &mut err);
    let out = String::from_utf8(out).unwrap();
    let err = String::from_utf8(err).unwrap();
    assert_eq!(code, 1, "{out}{err}");
    assert!(err.contains("no crash dump was written"), "{err}");
    assert!(out.contains("FAIL"), "{out}");
}

#[test]
fn test_catches_crash_upload_url_and_non_loopback_post() {
    let dirty_log = r#"{
      "constants": { "clientInfo": { "version": "159.0.8154.3405" } },
      "events": [
        { "params": { "method": "POST", "url": "https://clients2.google.com/cr/report" } },
        { "params": { "url": "https://crash2.googleapis.com/upload", "method": "POST" } }
      ]
    }"#;
    let hits = upload_findings(dirty_log);
    assert!(
        hits.iter().any(|h| h.contains("clients2.google.com/cr/report")),
        "{hits:?}"
    );
    assert!(
        hits.iter().any(|h| h.contains("crash2.googleapis.com/upload")),
        "{hits:?}"
    );
    assert!(hits.iter().any(|h| h.contains("non-loopback POST")), "{hits:?}");

    let tmp = Temp::new("crash-upload");
    let hooks = fake_hooks(Some("Crashpad/reports/abc.dmp"), dirty_log);
    let args = vec![
        "--browser".into(),
        "thoron.exe".into(),
        "--work".into(),
        tmp.path().display().to_string(),
        "--wait".into(),
        "0".into(),
    ];
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = crash_no_upload::main_with(&args, &hooks, &mut out, &mut err);
    assert_eq!(code, 1);
    assert!(String::from_utf8_lossy(&err).contains("clients2.google.com/cr/report"));
}
