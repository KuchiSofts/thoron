// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The tests of `thoron-qa-sandbox sandbox-browser-update-check`: the parts of the check that need no Sandbox (ROADMAP
//! P3.20, P3.6), and what runs inside it that can run here (the stand-in's files, the sign-in proxy on the loopback).

use std::fs;
use std::io::{Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::thread;
use std::time::Duration;

use base64::Engine;
use thoron_common::pyjson::{json, Value};
use thoron_qa::about_updater_states_check::{test_key, VARIANT};
use thoron_qa::sandbox_install_check::Results;

use super::fake_system::FakeSystem;
use super::{merge, object, Temp};
use crate::logon::{self, System};
use crate::sandbox_browser_update_check::*;

const OLDER: &str = "159.0.8154.1300";
const NEWER: &str = "159.0.8154.1301";

fn good() -> Results {
    object(json!({
        "installed_version": OLDER, "server_running": true, "first_start": true, "first_closed": true,
        "snapshot_before": 0, "texts": ["Checking for updates", "Updating Thoron (40%)", "Updating Thoron (100%)",
                                        "Nearly up to date! Relaunch Thoron to finish updating."],
        "folders_after_update": [OLDER, NEWER], "new_exe_waiting": true, "second_closed": true, "third_start": true,
        "running_version": NEWER, "new_exe_left": false, "text_after": "Thoron is up to date", "marker_kept": true,
        "compare_exit": 0, "done": true,
    }))
}

fn with(field: &str, value: Value) -> Results {
    merge(&[&good(), &object(json!({ field: value }))])
}

#[test]
fn test_a_good_run_passes() {
    assert_eq!(problems(&good(), OLDER, NEWER, false), Vec::<String>::new());
}

#[test]
fn test_each_failure_is_named() {
    let cases = [
        ("installed_version", json!(""), "install:"),
        ("texts", json!(["Checking for updates"]), "relaunch"),
        ("new_exe_waiting", json!(false), "in-use update"),
        ("running_version", json!(OLDER), "relaunch: thoron.exe"),
        ("new_exe_left", json!(true), "still there"),
        ("text_after", json!("Thoron could not update"), "not up to date"),
        ("marker_kept", json!(false), "profile: the file"),
        ("compare_exit", json!(1), "thoron-profile-check"),
    ];
    for (field, value, words) in cases {
        let found = problems(&with(field, value), OLDER, NEWER, false);
        assert!(found.iter().any(|f| f.contains(words)), "{field}: {found:?}");
    }
}

#[test]
fn test_a_line_naming_chromium_is_a_problem() {
    let mut texts = vec![json!("Chromium is up to date")];
    texts.extend(good()["texts"].as_array().unwrap().iter().cloned());
    let r = with("texts", Value::List(texts));
    assert!(problems(&r, OLDER, NEWER, false).iter().any(|f| f.contains("Chromium")));
}

/// The gate of `thoron-release release prepare --installed-update-check` on a report, for a Windows build that is
/// not the first release.
fn release_gate(report: &Path, version: &str, previous: &str) -> Vec<String> {
    thoron_release::release::installed_update_check_problems(Some(report), version, previous, false, "win").unwrap()
}

#[test]
fn test_the_report_passes_release_prepares_gate() {
    let temp = Temp::new("report");
    let report = temp.path().join("r.txt");
    let text = report_text(
        &format!("thoron_{OLDER}_AVX2_mini_installer.exe"),
        OLDER,
        NEWER,
        &"ef".repeat(32),
        false,
        &[],
    );
    // ROADMAP Q.16: the hash of the binary it updated to, which prepare holds against the build's own
    assert!(text.contains(&format!("\nFrom: {OLDER}\nbinary_sha256: {}\n", "ef".repeat(32))));
    thoron_qa::files::write_text(&report, &text).unwrap();
    assert_eq!(release_gate(&report, NEWER, OLDER), Vec::<String>::new());
    let failed = report_text("x.exe", OLDER, NEWER, "", true, &["update: no relaunch".to_string()]);
    thoron_qa::files::write_text(&report, &failed).unwrap();
    assert_eq!(
        release_gate(&report, NEWER, OLDER),
        ["the installed update check did not pass"]
    );
    assert_eq!(
        failed,
        "Installed update check (thoron-qa-sandbox sandbox-browser-update-check)\nBuild: 159.0.8154.1301\n\
         From: 159.0.8154.1300\nbinary_sha256: unknown\nPrevious installer: x.exe\nRoute: a proxy that asks for a Windows (NTLM) sign-in\n\
         Problem: update: no relaunch\nSANDBOX BROWSER UPDATE CHECK: FAILED\n"
    );
}

#[test]
fn test_the_challenge_is_a_well_formed_ntlm_type_2() {
    let msg = challenge(1_700_000_000.0, [7; 8]);
    let u16_at = |at: usize| u16::from_le_bytes([msg[at], msg[at + 1]]) as usize;
    let u32_at = |at: usize| u32::from_le_bytes([msg[at], msg[at + 1], msg[at + 2], msg[at + 3]]);
    assert_eq!(&msg[..8], b"NTLMSSP\0");
    assert_eq!(u32_at(8), 2);
    let (name_len, name_off) = (u16_at(12), u32_at(16) as usize);
    let (info_len, info_off) = (u16_at(40), u32_at(44) as usize);
    let name: Vec<u16> = msg[name_off..name_off + name_len]
        .chunks(2)
        .map(|c| u16::from_le_bytes([c[0], c[1]]))
        .collect();
    assert_eq!(String::from_utf16(&name).unwrap(), "THORONTEST");
    assert_eq!(info_off + info_len, msg.len());
    let flags = u32_at(20);
    assert!(flags & 0x00800000 != 0 && flags & 0x00000200 != 0); // target info, NTLM
    assert_eq!(&msg[24..32], &[7; 8]);
    // the target info ends with MsvAvEOL
    assert_eq!(&msg[msg.len() - 4..], b"\0\0\0\0");
}

#[test]
fn test_the_proxy_findings() {
    let good_proxy = with(
        "proxy",
        json!([
            "10:00:00 asked for an NTLM sign-in",
            "10:00:00 NTLM message 1",
            "10:00:00 NTLM message 3",
            "10:00:00 tunnel to github.com:443"
        ]),
    );
    assert_eq!(problems(&good_proxy, OLDER, NEWER, true), Vec::<String>::new());
    // the objects PowerShell makes of Get-Content lines
    let objects = with(
        "proxy",
        json!([{"value": "asked for an NTLM sign-in"}, {"value": "NTLM message 1"},
               {"value": "NTLM message 3"}, {"value": "tunnel to github.com:443"}]),
    );
    assert_eq!(problems(&objects, OLDER, NEWER, true), Vec::<String>::new());
    let no_sign_in = with("proxy", json!(["10:00:00 tunnel to github.com:443"]));
    assert!(problems(&no_sign_in, OLDER, NEWER, true)
        .iter()
        .any(|f| f.contains("NTLM message 3")));
}

fn read_reply(conn: &mut TcpStream) -> String {
    let mut got = Vec::new();
    while !got.windows(4).any(|w| w == b"\r\n\r\n") {
        let mut block = [0u8; 4096];
        let n = conn.read(&mut block).unwrap();
        assert!(
            n > 0,
            "the proxy closed the connection: {}",
            String::from_utf8_lossy(&got)
        );
        got.extend_from_slice(&block[..n]);
    }
    String::from_utf8_lossy(&got).into_owned()
}

fn ntlm(message: &[u8]) -> String {
    base64::engine::general_purpose::STANDARD.encode(message)
}

#[test]
fn test_the_log_never_holds_what_the_sign_in_sent() {
    // the NTLM answer carries the account's name: the proxy notes only which message came
    let temp = Temp::new("proxy");
    let log = temp.path().join("proxy.txt");
    let upstream = TcpListener::bind("127.0.0.1:0").unwrap();
    let upstream_port = upstream.local_addr().unwrap().port();
    thread::spawn(move || {
        let (mut conn, _) = upstream.accept().unwrap();
        let mut block = [0u8; 64];
        let n = conn.read(&mut block).unwrap();
        conn.write_all(&block[..n]).unwrap();
    });
    let proxy = TcpListener::bind("127.0.0.1:0").unwrap();
    let proxy_port = proxy.local_addr().unwrap().port();
    let proxy_log = log.clone();
    let handler = thread::spawn(move || {
        let (conn, _) = proxy.accept().unwrap();
        proxy_connection(conn, upstream_port, &proxy_log);
    });
    let mut conn = TcpStream::connect(("127.0.0.1", proxy_port)).unwrap();
    conn.set_read_timeout(Some(Duration::from_secs(20))).unwrap();
    let connect = "CONNECT github.com:443 HTTP/1.1\r\nHost: github.com:443\r\n";
    conn.write_all(format!("{connect}\r\n").as_bytes()).unwrap();
    let first = read_reply(&mut conn);
    assert!(first.starts_with("HTTP/1.1 407 "), "{first}");
    assert!(first.contains("\r\nProxy-Authenticate: NTLM\r\n"), "{first}");
    let mut negotiate = b"NTLMSSP\0".to_vec();
    negotiate.extend_from_slice(&1u32.to_le_bytes());
    negotiate.extend_from_slice(&[0u8; 20]);
    conn.write_all(format!("{connect}Proxy-Authorization: NTLM {}\r\n\r\n", ntlm(&negotiate)).as_bytes())
        .unwrap();
    let second = read_reply(&mut conn);
    let offered = second
        .split("Proxy-Authenticate: NTLM ")
        .nth(1)
        .unwrap()
        .split("\r\n")
        .next()
        .unwrap();
    let offered = base64::engine::general_purpose::STANDARD.decode(offered).unwrap();
    assert_eq!(&offered[8..12], &2u32.to_le_bytes());
    let account: Vec<u8> = "someone-secret".encode_utf16().flat_map(u16::to_le_bytes).collect();
    let mut answer = b"NTLMSSP\0".to_vec();
    answer.extend_from_slice(&3u32.to_le_bytes());
    answer.extend_from_slice(&account);
    conn.write_all(format!("{connect}Proxy-Authorization: NTLM {}\r\n\r\n", ntlm(&answer)).as_bytes())
        .unwrap();
    assert!(read_reply(&mut conn).starts_with("HTTP/1.1 200 Connection established\r\n\r\n"));
    conn.write_all(b"through").unwrap();
    let mut echoed = [0u8; 7];
    conn.read_exact(&mut echoed).unwrap();
    assert_eq!(&echoed, b"through");
    drop(conn);
    handler.join().unwrap();
    let lines: Vec<String> = fs::read_to_string(&log).unwrap().lines().map(str::to_string).collect();
    assert_eq!(lines.len(), 4, "{lines:?}");
    let text = lines.join("\n");
    assert!(!text.contains("someone") && !text.contains(&ntlm(&answer)));
    // the log as the script hands it back passes the check's reading
    let r = with("proxy", json!(lines));
    assert_eq!(problems(&r, OLDER, NEWER, true), Vec::<String>::new());
}

#[test]
fn test_the_proxy_refuses_anything_but_github() {
    let temp = Temp::new("refused");
    let log = temp.path().join("proxy.txt");
    let proxy = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = proxy.local_addr().unwrap().port();
    let proxy_log = log.clone();
    let handler = thread::spawn(move || {
        let (conn, _) = proxy.accept().unwrap();
        proxy_connection(conn, 1, &proxy_log);
    });
    let mut conn = TcpStream::connect(("127.0.0.1", port)).unwrap();
    conn.write_all(b"GET http://example.com/ HTTP/1.1\r\n\r\n").unwrap();
    assert!(read_reply(&mut conn).starts_with("HTTP/1.1 403 Forbidden\r\n"));
    handler.join().unwrap();
    let text = fs::read_to_string(&log).unwrap();
    assert!(
        text.trim_end().ends_with(" refused ['GET', 'http://example.com/']"),
        "{text}"
    );
}

/// What `Proxy.handle()` did with what a client sent (then the client's sending side shut): what it raised, and
/// all it answered.
fn proxy_raised(sent: &[u8], upstream: u16, log: &Path) -> (std::result::Result<(), String>, String) {
    let proxy = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = proxy.local_addr().unwrap().port();
    let log = log.to_path_buf();
    let handler = thread::spawn(move || {
        let (conn, _) = proxy.accept().unwrap();
        proxy_handle(conn, upstream, &log)
    });
    let mut conn = TcpStream::connect(("127.0.0.1", port)).unwrap();
    conn.set_read_timeout(Some(Duration::from_secs(20))).unwrap();
    conn.write_all(sent).unwrap();
    conn.shutdown(Shutdown::Write).unwrap();
    let mut got = Vec::new();
    let _ = conn.read_to_end(&mut got);
    (handler.join().unwrap(), String::from_utf8_lossy(&got).into_owned())
}

#[test]
fn test_what_the_proxy_raised_is_pythons_exception() {
    let temp = Temp::new("proxy-raised");
    let log = temp.path().join("proxy.txt");
    let connect = "CONNECT github.com:443 HTTP/1.1\r\nHost: github.com:443\r\n";
    let asked = |auth: &str| format!("{connect}Proxy-Authorization: NTLM {auth}\r\n\r\n").into_bytes();
    // base64.b64decode's refusals
    assert_eq!(
        proxy_raised(&asked("QQ="), 1, &log).0,
        Err("binascii.Error: Incorrect padding".into())
    );
    assert_eq!(
        proxy_raised(&asked("QUJDR"), 1, &log).0,
        Err(
            "binascii.Error: Invalid base64-encoded string: number of data characters (5) cannot be 1 more than a \
             multiple of 4"
                .into()
        )
    );
    let mut latin = asked("QUJD");
    latin.splice(connect.len() + 26..connect.len() + 26, [0xe9u8]);
    assert_eq!(
        proxy_raised(&latin, 1, &log).0,
        Err("ValueError: string argument should contain only ASCII characters".into())
    );
    // an NTLM message too short for its kind: struct.unpack's refusal
    let short = ntlm(b"NTLMSSP\0\x01\x00");
    assert_eq!(
        proxy_raised(&asked(&short), 1, &log).0,
        Err("struct.error: unpack requires a buffer of 4 bytes".into())
    );
    // signed in, but the stand-in is not there: socket.create_connection's refusal
    let gone = TcpListener::bind("127.0.0.1:0").unwrap();
    let gone_port = gone.local_addr().unwrap().port();
    drop(gone);
    let mut answer = b"NTLMSSP\0".to_vec();
    answer.extend_from_slice(&3u32.to_le_bytes());
    let (raised, answered) = proxy_raised(&asked(&ntlm(&answer)), gone_port, &log);
    let raised = raised.unwrap_err();
    assert!(raised.starts_with("ConnectionRefusedError: "), "{raised}");
    assert_eq!(answered, "");
    // each step was noted before it raised
    let notes: Vec<String> = fs::read_to_string(&log)
        .unwrap()
        .lines()
        .map(|l| l.split_once(' ').unwrap().1.to_string())
        .collect();
    assert_eq!(notes, ["NTLM message 3", "tunnel to github.com:443"]);
    // no sign-in asked for, and the client ends: nothing raised
    let (raised, answered) = proxy_raised(format!("{connect}\r\n").as_bytes(), 1, &log);
    assert_eq!(raised, Ok(()));
    assert!(answered.starts_with("HTTP/1.1 407 "), "{answered}");
}

#[test]
fn test_a_proxy_log_that_cannot_be_written_ends_the_connection() {
    // proxy_note's open() raised: the connection ends before the proxy answers
    let temp = Temp::new("proxy-log-folder");
    let folder = temp.path().join("proxy.txt");
    fs::create_dir_all(&folder).unwrap();
    let (raised, answered) = proxy_raised(b"GET http://example.com/ HTTP/1.1\r\n\r\n", 1, &folder);
    let raised = raised.unwrap_err();
    let named = thoron_common::python::repr(&thoron_qa::files::py_path(&folder));
    let expected = if cfg!(windows) {
        format!("PermissionError: [Errno 13] Permission denied: {named}")
    } else {
        format!("IsADirectoryError: [Errno 21] Is a directory: {named}")
    };
    assert_eq!(raised, expected);
    assert_eq!(answered, "");
}

#[test]
fn test_the_drive_saves_what_it_saw_and_a_last_save_that_fails_ends_it() {
    let temp = Temp::new("drive");
    let gone = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = gone.local_addr().unwrap().port();
    drop(gone);
    let mut drive = Drive {
        port,
        read: String::new(),
        app: temp.path().join("app"),
        out: temp.path().join("close.json"),
        trace: temp.path().join("trace.txt"),
        found: Default::default(),
    };
    // no browser: what close raised is noted, and the file saved
    drive.run("close").unwrap();
    let saved: Value = thoron_common::pyjson::loads(&fs::read_to_string(&drive.out).unwrap()).unwrap();
    let errors = saved["errors"].as_array().unwrap();
    assert_eq!(errors.len(), 1, "{saved:?}");
    assert!(errors[0].as_str().unwrap().starts_with("close: "), "{saved:?}");
    // the file is a folder: the last save() raises, and the script ends with it
    drive.out = temp.path().join("folder.json");
    fs::create_dir_all(&drive.out).unwrap();
    let raised = drive.run("nothing").unwrap_err().line();
    let named = thoron_common::python::repr(&thoron_qa::files::py_path(&drive.out));
    let expected = if cfg!(windows) {
        format!("PermissionError: [Errno 13] Permission denied: {named}")
    } else {
        format!("IsADirectoryError: [Errno 21] Is a directory: {named}")
    };
    assert_eq!(raised, expected);
}

const RESULTS: &str = r"C:\ThoronTest\out\results.json";
const INSIDE_EXE: &str = r"C:\ThoronTest\in\tools\thoron-qa-sandbox-inside.exe";
const PROFILE_CHECK: &str = r"C:\ThoronTest\in\tools\thoron-profile-check.exe";
const PIN: &str = "pin-of-the-stand-in";
const TEXTS: [&str; 4] = [
    "Checking for updates",
    "Updating Thoron (40%)",
    "Updating Thoron (100%)",
    "Nearly up to date! Relaunch Thoron to finish updating.",
];

fn app(s: &FakeSystem) -> String {
    format!(r"{}\Thoron\Application", s.env("LOCALAPPDATA"))
}

fn data(s: &FakeSystem) -> String {
    format!(r"{}\Thoron\User Data", s.env("LOCALAPPDATA"))
}

/// The browser ended, as `drive close` ends it.
fn end_browser(s: &FakeSystem) {
    s.browsers.set(0);
    s.windows.borrow_mut().clear();
}

/// A Sandbox where everything does what it should. Its starts, by number: 0 the installer, 1 the stand-in, 2 Thoron,
/// 3 drive close, 4 the snapshot before, 5 Thoron, 6 drive update, 7 drive close (the new thoron.exe moved in), 8
/// Thoron, 9 drive after, 10 drive close, 11 the snapshot after, 12 the comparison.
fn updater(ntlm: bool) -> FakeSystem {
    let mut s = FakeSystem::sandbox();
    s.put(r"C:\ThoronTest\in\install\thoron-159-installer.exe", b"MZ");
    s.window_programs = vec![r"Application\thoron.exe"];
    s.running_starts = vec![1];
    s.rest = Some(Box::new(|s: &FakeSystem, _url: &str| {
        if s.running("thoron") {
            Ok(json!([{"type": "page", "url": "chrome://newtab/"}]))
        } else {
            Err("Unable to connect to the remote server".into())
        }
    }));
    s.printed_by_start = vec![(12, b"same\r\n".to_vec(), Vec::new())];
    let (app, temp) = (app(&s), s.env("TEMP"));
    let exe = format!(r"{app}\thoron.exe");
    let new_exe = format!(r"{app}\new_thoron.exe");
    let installed = (exe.clone(), app.clone());
    let pin = format!(r"{temp}\github-spki.txt");
    let (updated, moved) = (app.clone(), (exe, new_exe));
    s.on_start = vec![
        (
            0,
            Box::new(move |s: &FakeSystem| {
                let (exe, app) = &installed;
                s.put(exe, b"MZ");
                s.put(&format!(r"{app}\{OLDER}\thoron.dll"), b"MZ");
                s.versions.borrow_mut().push((exe.clone(), OLDER.into()));
            }),
        ),
        (
            1,
            Box::new(move |s: &FakeSystem| {
                s.put(&pin, format!("{PIN}\r\n").as_bytes());
                if ntlm {
                    let lines = "12:00:01 asked for an NTLM sign-in\r\n12:00:01 NTLM message 1\r\n\
                                 12:00:02 NTLM message 3\r\n12:00:02 tunnel to github.com:443\r\n";
                    s.put(r"C:\ThoronTest\out\proxy.txt", lines.as_bytes());
                }
            }),
        ),
        (3, Box::new(end_browser)),
        (
            6,
            Box::new(move |s: &FakeSystem| {
                let seen = json!({"texts": TEXTS, "beats": [], "errors": []});
                s.put(
                    r"C:\ThoronTest\out\drive-update.json",
                    thoron_qa::py::compact(&seen).as_bytes(),
                );
                s.put(&format!(r"{updated}\{NEWER}\thoron.dll"), b"MZ");
                s.put(&format!(r"{updated}\new_thoron.exe"), b"MZ");
            }),
        ),
        (
            7,
            Box::new(move |s: &FakeSystem| {
                end_browser(s);
                let (exe, new_exe) = &moved;
                s.files.borrow_mut().remove(new_exe);
                s.versions.borrow_mut().push((exe.clone(), NEWER.into()));
            }),
        ),
        (
            9,
            Box::new(|s: &FakeSystem| {
                let seen = json!({"texts": ["Checking for updates", "Thoron is up to date"], "errors": []});
                s.put(
                    r"C:\ThoronTest\out\drive-after.json",
                    thoron_qa::py::compact(&seen).as_bytes(),
                );
            }),
        ),
        (10, Box::new(end_browser)),
    ];
    s
}

fn results_text(s: &FakeSystem) -> String {
    s.text(RESULTS).unwrap().trim_start_matches('\u{feff}').to_string()
}

fn results(s: &FakeSystem) -> Results {
    object(thoron_common::pyjson::loads(&results_text(s)).unwrap())
}

fn starts(s: &FakeSystem) -> Vec<String> {
    s.done
        .borrow()
        .iter()
        .filter(|line| line.starts_with("start "))
        .cloned()
        .collect()
}

#[test]
fn test_the_installed_thoron_updates_itself_and_the_check_passes_what_the_steps_found() {
    let s = updater(false);
    // the browser the copy updated to (ROADMAP Q.16)
    s.put(&format!(r"{}\{NEWER}\chrome.dll", app(&s)), b"the updated browser");
    let mut out = Vec::new();
    assert_eq!(logon(&s, Some("direct"), &mut out), 0);
    let found = results(&s);
    assert_eq!(problems(&found, OLDER, NEWER, false), Vec::<String>::new());
    // the findings in the script's order
    let text = results_text(&s);
    let keys = [
        "reached",
        "install_exit",
        "installed_version",
        "server_running",
        "first_start",
        "first_closed",
        "snapshot_before",
        "second_start",
        "texts",
        "update_errors",
        "new_exe_waiting",
        "folders_after_update",
        "second_closed",
        "third_start",
        "running_version",
        "binary_sha256",
        "new_exe_left",
        "text_after",
        "after_errors",
        "third_closed",
        "marker_kept",
        "snapshot_after",
        "compare_exit",
        "compare",
        "proxy",
        "done",
    ];
    let at: Vec<usize> = keys
        .iter()
        .map(|key| text.find(&format!("\"{key}\":")).unwrap_or_else(|| panic!("{key}")))
        .collect();
    assert!(at.windows(2).all(|pair| pair[0] < pair[1]), "{text}");
    assert_eq!(found["reached"], json!("profile"));
    assert_eq!(
        found["binary_sha256"],
        json!(thoron_qa::binary::bytes_sha256(b"the updated browser"))
    );
    assert_eq!(found["install_exit"], json!(0));
    assert_eq!(found["texts"], json!(TEXTS));
    assert_eq!(found["update_errors"], json!([]));
    assert_eq!(found["folders_after_update"], json!([OLDER, NEWER]));
    assert_eq!(found["text_after"], json!("Thoron is up to date"));
    assert_eq!(found["after_errors"], json!([]));
    assert_eq!(found["compare"], json!("same\r\n"));
    assert_eq!(found["proxy"], json!([]));
    assert_eq!(
        s.text(&format!(r"{}\Default\update-marker.txt", data(&s))).unwrap(),
        "\u{feff}kept?\r\n"
    );
    let (app, data, temp) = (app(&s), data(&s), s.env("TEMP"));
    let thoron = format!(
        r#"start {app}\thoron.exe --no-first-run --no-default-browser-check --lang=en-US --remote-debugging-port=9335 "--host-resolver-rules=MAP github.com 127.0.0.1:4443, MAP * ~NOTFOUND, EXCLUDE 127.0.0.1" --ignore-certificate-errors-spki-list={PIN}"#
    );
    let drive = |what: &str| {
        format!(
            r#"start {INSIDE_EXE} drive {what} 9335 "C:\ThoronTest\out\drive-{what}.json" -NoNewWindow 2> C:\ThoronTest\out\drive-{what}-err.txt"#
        )
    };
    let snapshot = |name: &str| {
        format!(
            r#"start {PROFILE_CHECK} snapshot "{data}" --out "C:\ThoronTest\out\profile-{name}.json" -NoNewWindow > C:\ThoronTest\out\profile-{name}.txt 2> C:\ThoronTest\out\profile-{name}-err.txt"#
        )
    };
    assert_eq!(
        starts(&s),
        vec![
            format!(r"start {temp}\installer.exe --silent --do-not-launch-chrome"),
            format!(r#"start {INSIDE_EXE} serve-github 4443 direct "{temp}\github-spki.txt" -WindowStyle Hidden"#),
            thoron.clone(),
            drive("close"),
            snapshot("before"),
            thoron.clone(),
            drive("update"),
            drive("close"),
            thoron,
            drive("after"),
            drive("close"),
            snapshot("after"),
            format!(
                r#"start {PROFILE_CHECK} compare "C:\ThoronTest\out\profile-before.json" "C:\ThoronTest\out\profile-after.json" -NoNewWindow > C:\ThoronTest\out\profile-compare.txt 2> C:\ThoronTest\out\profile-compare-err.txt"#
            ),
        ]
    );
    // the drives have their time and 60 s more; the installer and the profile checks five minutes
    let done = s.done.borrow();
    for wait in [
        "wait 0 300000",
        "wait 3 90000",
        "wait 4 300000",
        "wait 6 960000",
        "wait 9 150000",
    ] {
        assert!(done.iter().any(|line| line == wait), "{wait}");
    }
    assert_eq!(done.last().unwrap(), "Stop-Computer -Force");
}

#[test]
fn test_through_the_sign_in_proxy_the_steps_keep_its_log() {
    let s = updater(true);
    assert_eq!(logon(&s, Some("ntlm"), &mut Vec::new()), 0);
    let found = results(&s);
    assert_eq!(problems(&found, OLDER, NEWER, true), Vec::<String>::new());
    assert_eq!(found["proxy"].as_array().unwrap().len(), 4);
    assert_eq!(found["proxy"][3], json!("12:00:02 tunnel to github.com:443"));
    let starts = starts(&s);
    assert!(starts[1].contains(" serve-github 4443 ntlm "), "{}", starts[1]);
    assert!(
        starts[2].contains(
            r#" --proxy-server=http://127.0.0.1:3128 "--host-resolver-rules=MAP * ~NOTFOUND, EXCLUDE 127.0.0.1" --ignore"#
        ),
        "{}",
        starts[2]
    );
}

#[test]
fn test_what_the_drives_did_not_write_is_kept_as_powershell_kept_it() {
    // no JSON from `drive update` and `drive after`: @($null.texts) is a list of one $null (measured)
    let mut s = updater(false);
    s.on_start.retain(|(start, _)| *start != 6 && *start != 9);
    assert_eq!(logon(&s, Some("direct"), &mut Vec::new()), 0);
    let found = results(&s);
    assert_eq!(found["texts"], json!([null]));
    assert_eq!(found["update_errors"], json!([null]));
    assert_eq!(found["new_exe_waiting"], json!(false));
    assert_eq!(found["folders_after_update"], json!([OLDER]));
    assert_eq!(found["text_after"], json!(""));
    assert_eq!(found["after_errors"], json!([null]));

    // a single text, and an empty list of texts
    let mut s = updater(false);
    s.on_start.retain(|(start, _)| *start != 9);
    s.on_start.push((
        9,
        Box::new(|s: &FakeSystem| {
            let seen = json!({"texts": "Thoron is up to date", "errors": ["late"]});
            s.put(
                r"C:\ThoronTest\out\drive-after.json",
                thoron_qa::py::compact(&seen).as_bytes(),
            );
        }),
    ));
    assert_eq!(logon(&s, Some("direct"), &mut Vec::new()), 0);
    let found = results(&s);
    assert_eq!(found["text_after"], json!("Thoron is up to date"));
    assert_eq!(found["after_errors"], json!(["late"]));
}

#[test]
fn test_a_drive_that_does_not_end_is_stopped_and_thoron_found_still_running() {
    let mut s = updater(false);
    s.hanging = vec![INSIDE_EXE.to_string()];
    s.on_start.retain(|(start, _)| *start != 3);
    assert_eq!(logon(&s, Some("direct"), &mut Vec::new()), 0);
    let found = results(&s);
    assert_eq!(found["first_start"], json!(true));
    assert_eq!(found["first_closed"], json!(false));
    let done = s.done.borrow();
    assert!(done.iter().any(|line| line == "kill 3"));
    let trace = s.text(r"C:\ThoronTest\out\trace.txt").unwrap();
    assert!(trace.contains("12:34:56 drive close stopped after 90 s\r\n"), "{trace}");
}

#[test]
fn test_a_program_without_a_version_resource_has_no_version() {
    let s = updater(false);
    s.versions.borrow_mut().clear();
    let exe = format!(r"{}\thoron.exe", app(&s));
    s.put(&exe, b"MZ");
    assert_eq!(s.file_version(&exe), None);
    // the installer that installs nothing: '' as the script wrote it, and $null for the version read later
    let mut s = updater(false);
    s.on_start.retain(|(start, _)| *start != 0);
    assert_eq!(logon(&s, Some("direct"), &mut Vec::new()), 0);
    let found = results(&s);
    assert_eq!(found["installed_version"], json!(""));
    assert_eq!(found["running_version"], json!(null));
    // no version that runs, so no binary of it
    assert_eq!(found["binary_sha256"], json!(""));
}

#[test]
fn test_what_throws_ends_the_steps_with_its_words() {
    // no installer in `in`
    let s = updater(false);
    s.files
        .borrow_mut()
        .remove(r"C:\ThoronTest\in\install\thoron-159-installer.exe");
    assert_eq!(logon(&s, Some("direct"), &mut Vec::new()), 0);
    let found = results(&s);
    assert_eq!(found["error"], json!(logon::NULL_PATH));
    assert_eq!(found["reached"], json!("install"));
    assert_eq!(found["done"], json!(true));
    assert_eq!(s.done.borrow().last().unwrap(), "Stop-Computer -Force");

    // the stand-in does not start
    let mut s = updater(false);
    s.not_starting = vec![INSIDE_EXE.to_string()];
    assert_eq!(logon(&s, Some("direct"), &mut Vec::new()), 0);
    let found = results(&s);
    assert_eq!(found["reached"], json!("server"));
    let error = found["error"].as_str().unwrap();
    assert!(
        error.starts_with("This command cannot be run due to the error: "),
        "{error}"
    );
}

#[test]
fn test_outside_the_sandbox_or_without_its_way_it_stops_at_once() {
    let s = FakeSystem::elsewhere();
    let mut out = Vec::new();
    assert_eq!(logon(&s, Some("direct"), &mut out), 2);
    assert!(s.done.borrow().is_empty());
    assert_eq!(String::from_utf8(out).unwrap(), "only inside Windows Sandbox\n");
    let s = FakeSystem::sandbox();
    assert_eq!(logon(&s, Some("both"), &mut Vec::new()), 2);
    assert_eq!(logon(&s, None, &mut Vec::new()), 2);
    assert!(s.files.borrow().is_empty());
}

fn prepared(temp: &Temp, ntlm_proxy: bool) -> std::path::PathBuf {
    let d = temp.path();
    let (older, newer) = (d.join("older.exe"), d.join("newer.exe"));
    fs::write(&older, b"older installer").unwrap();
    fs::write(&newer, b"newer installer").unwrap();
    let work = d.join("work");
    prepare(&older, &newer, &work, &test_key(), OLDER, NEWER, None, ntlm_proxy).unwrap();
    work
}

#[test]
fn test_through_the_sign_in_proxy_there_is_no_direct_route() {
    let temp = Temp::new("route");
    let work = prepared(&temp, true);
    let config = fs::read_to_string(work.join("thoron-test.wsb")).unwrap();
    assert!(
        config.contains(
            r"<Command>C:\ThoronTest\in\tools\thoron-qa-sandbox-inside.exe browser-update-logon ntlm</Command>"
        ),
        "{config}"
    );
    let flags = browser_flags(true);
    assert!(flags.contains(&"--proxy-server=http://127.0.0.1:3128".to_string()));
    assert!(!flags.iter().any(|flag| flag.contains("MAP github.com")));
    assert_eq!(
        browser_flags(false)[4],
        "\"--host-resolver-rules=MAP github.com 127.0.0.1:4443, MAP * ~NOTFOUND, EXCLUDE 127.0.0.1\""
    );
    assert!(crate::inside_commands().iter().any(|(name, _)| *name == LOGON));
}

#[test]
fn test_the_manifest_names_the_newer_installer_for_an_installed_copy() {
    let temp = Temp::new("manifest");
    let work = prepared(&temp, false);
    let www = work.join("in/www");
    let (raw, sig) = (
        fs::read(www.join("update.json")).unwrap(),
        fs::read(www.join("update.json.sig")).unwrap(),
    );
    let hosts = thoron_update_manifest::Hosts::new(thoron_update_manifest::DEFAULT_HOSTS).unwrap();
    let public = thoron_update_manifest::public_key_of(&test_key());
    let data = thoron_update_manifest::verify(&raw, &sig, &public, &hosts).unwrap();
    assert_eq!(data.get("version").and_then(|v| v.as_str()), Some(NEWER));
    assert_eq!(data.get("min_updater_version").and_then(|v| v.as_str()), Some(OLDER));
    let full = data
        .get("packages")
        .and_then(|p| p.get(VARIANT))
        .and_then(|v| v.get("installed"))
        .and_then(|i| i.get("full"))
        .unwrap();
    let url = full.get("url").and_then(|u| u.as_str()).unwrap();
    assert!(
        url.ends_with(&format!("/v{NEWER_THORON}/thoron-{NEWER}-{VARIANT}-installer.exe")),
        "{url}"
    );
    assert_eq!(
        fs::read(www.join(format!("thoron-{NEWER}-{VARIANT}-installer.exe"))).unwrap(),
        b"newer installer"
    );
    // the Sandbox starts the steps at logon; no script is written
    assert!(!work.join("in/run.ps1").exists());
    assert!(fs::read_to_string(work.join("in/read_status.js"))
        .unwrap()
        .contains("shown"));
    let config = fs::read_to_string(work.join("thoron-test.wsb")).unwrap();
    assert!(config.contains("<Networking>Disable</Networking>"));
    assert!(
        config.contains(
            r"<Command>C:\ThoronTest\in\tools\thoron-qa-sandbox-inside.exe browser-update-logon direct</Command>"
        ),
        "{config}"
    );
    thoron_common::pyjson::loads_bytes(&raw).unwrap();
}

#[test]
fn test_the_programs_are_copied_in_from_tools() {
    let temp = Temp::new("tools");
    let d = temp.path();
    let tools = d.join("release");
    fs::create_dir_all(&tools).unwrap();
    for (name, _) in PROGRAMS {
        fs::write(tools.join(format!("{name}.exe")), name.as_bytes()).unwrap();
    }
    let (older, newer) = (d.join("older.exe"), d.join("newer.exe"));
    fs::write(&older, b"o").unwrap();
    fs::write(&newer, b"n").unwrap();
    let work = d.join("work");
    prepare(&older, &newer, &work, &test_key(), OLDER, NEWER, Some(&tools), false).unwrap();
    for (name, _) in PROGRAMS {
        assert_eq!(
            fs::read(work.join("in/tools").join(format!("{name}.exe"))).unwrap(),
            name.as_bytes()
        );
    }
}

#[test]
fn test_the_stand_in_serves_the_release_files_only() {
    let temp = Temp::new("www");
    let www = temp.path().join("www");
    fs::create_dir_all(&www).unwrap();
    fs::write(www.join("thoron-x-installer.exe"), b"installer bytes").unwrap();
    fs::write(temp.path().join("outside.exe"), b"no").unwrap();
    let release = "/KuchiSofts/thoron/releases/download/v0.1.2/";
    assert!(release_file(&format!("{release}thoron-x-installer.exe"), &www)
        .unwrap()
        .is_some());
    assert!(release_file("/other/thoron-x-installer.exe", &www).unwrap().is_none());
    assert!(release_file(&format!("{release}..%5Coutside.exe"), &www)
        .unwrap()
        .is_none());
    assert!(release_file(&format!("{release}.."), &www).unwrap().is_none());
    assert!(release_file(release, &www).unwrap().is_none());
    let log = temp.path().join("served.txt");
    let sent = format!(
        "GET {release}thoron-x-installer.exe HTTP/1.1\r\nHost: github.com\r\n\r\n\
         GET {release}missing.exe HTTP/1.1\r\nHost: github.com\r\nConnection: close\r\n\r\n\
         HEAD {release}thoron-x-installer.exe HTTP/1.1\r\nHost: github.com\r\n\r\n"
    );
    let server = serve_files(&www, &log).unwrap();
    let mut conn = TcpStream::connect(("127.0.0.1", server.port())).unwrap();
    conn.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
    conn.write_all(sent.as_bytes()).unwrap();
    let mut answered = String::new();
    conn.read_to_string(&mut answered).unwrap();
    // the SERVE script's BaseHTTPRequestHandler: its server's name and the date first, the connection closed
    // after the request that asked for it (the HEAD after it is never read)
    assert!(
        answered.starts_with("HTTP/1.1 200 OK\r\nServer: BaseHTTP/0.6 thoron-qa\r\nDate: "),
        "{answered}"
    );
    assert!(!answered.contains("HEAD"), "{answered}");
    assert!(answered.starts_with("HTTP/1.1 200 OK\r\n"), "{answered}");
    assert!(answered.contains("\r\nContent-Length: 15\r\nCache-Control: no-store\r\n\r\ninstaller bytes"));
    assert!(answered.contains("installer bytesHTTP/1.1 404 Not Found\r\n"));
    let served = fs::read_to_string(&log).unwrap();
    let lines: Vec<&str> = served.lines().collect();
    assert_eq!(
        lines,
        vec![
            format!("200 {release}thoron-x-installer.exe"),
            format!("404 {release}missing.exe")
        ]
    );
}

#[test]
fn test_the_stand_in_joins_a_name_as_pathlib_does() {
    // measured with Python 3.12.8: WWW / name, then is_file() and parent == WWW
    let temp = Temp::new("www-join");
    let www = temp.path().join("www");
    fs::create_dir_all(&www).unwrap();
    fs::write(www.join("x.exe"), b"x").unwrap();
    let release = "/KuchiSofts/thoron/releases/download/v0.1.2/";
    let served = |name: &str| release_file(&format!("{release}{name}"), &www).unwrap();
    if cfg!(windows) {
        // a name with www's own drive (in any case) is the file under www, named with the name's drive
        let text = www.to_string_lossy().into_owned();
        let drive = text.chars().next().unwrap();
        for letter in [drive.to_ascii_lowercase(), drive.to_ascii_uppercase()] {
            assert_eq!(
                served(&format!("{letter}:x.exe")),
                Some(PathBuf::from(format!("{letter}:{}", &text[2..])).join("x.exe"))
            );
        }
        let other = if drive.eq_ignore_ascii_case(&'q') { 'r' } else { 'q' };
        assert_eq!(served(&format!("{other}:x.exe")), None);
        // the file's own stream is the file
        assert_eq!(served("x.exe::$DATA"), Some(www.join("x.exe::$DATA")));
        for name in [r"\:x", "1:x.exe", "x.exe:", &format!("{}:", drive.to_ascii_lowercase())] {
            assert_eq!(served(name), None, "{name}");
        }
    } else {
        // no drives: the colon is part of the name
        fs::write(www.join("c:x.exe"), b"x").unwrap();
        assert_eq!(served("c:x.exe"), Some(www.join("c:x.exe")));
    }
}

/// What the stand-in answered one request, until it closed the connection.
fn served_answer(server: &thoron_qa::http::Server, name: &str) -> Vec<u8> {
    let mut conn = TcpStream::connect(("127.0.0.1", server.port())).unwrap();
    conn.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
    let path = format!("/KuchiSofts/thoron/releases/download/v0.1.2/{name}");
    conn.write_all(format!("GET {path} HTTP/1.1\r\nHost: github.com\r\nConnection: close\r\n\r\n").as_bytes())
        .unwrap();
    let mut answered = Vec::new();
    let _ = conn.read_to_end(&mut answered);
    answered
}

#[test]
fn test_what_the_stand_ins_handler_raised_ends_the_connection_without_an_answer() {
    // do_GET raised: nothing more is sent, the connection ends, and the server reports it on stderr
    let temp = Temp::new("www-raised");
    let www = temp.path().join("www");
    fs::create_dir_all(&www).unwrap();
    fs::write(www.join("x.exe"), b"x").unwrap();
    // the log is a folder: open(LOG, "a") raises before the request is answered
    let folder = temp.path().join("served-folder");
    fs::create_dir_all(&folder).unwrap();
    let server = serve_files(&www, &folder).unwrap();
    assert_eq!(served_answer(&server, "x.exe"), b"");
    assert_eq!(served_answer(&server, "missing.exe"), b"");
    // a file the browser may not read: logged as found, then read_bytes() raises
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        let log = temp.path().join("served.txt");
        let server = serve_files(&www, &log).unwrap();
        let held = fs::OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(www.join("x.exe"))
            .unwrap();
        assert_eq!(served_answer(&server, "x.exe"), b"");
        drop(held);
        let answered = String::from_utf8(served_answer(&server, "x.exe")).unwrap();
        assert!(answered.starts_with("HTTP/1.1 200 OK\r\n"), "{answered}");
        let lines = fs::read_to_string(&log).unwrap();
        let path = "/KuchiSofts/thoron/releases/download/v0.1.2/x.exe";
        assert_eq!(lines, format!("200 {path}\r\n200 {path}\r\n"));
    }
}

#[test]
fn test_a_programs_version_is_read_from_its_resource_without_powershell() {
    // a file without a version resource, or none at all: PowerShell printed nothing
    let temp = Temp::new("update-version");
    let text = temp.path().join("notes.txt");
    fs::write(&text, b"no version here").unwrap();
    assert_eq!(file_version(&text).unwrap(), "");
    assert_eq!(file_version(&temp.path().join("none.exe")).unwrap(), "");
    // Windows' own programs have one (the same text as PowerShell's, checked by hand on 7 files)
    if cfg!(windows) {
        let root = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into());
        let found = file_version(&Path::new(&root).join("System32").join("cmd.exe")).unwrap();
        let first = found.split('.').next().unwrap_or_default();
        assert!(first.parse::<u32>().is_ok() && found.contains('.'), "{found}");
    }
}

// the Sandbox is Windows: a name there is UTF-16
#[cfg(windows)]
#[test]
fn test_the_beats_name_a_folder_as_pythons_str_of_it() {
    use std::os::windows::ffi::OsStringExt;
    let tmp = Temp::new("beat-folders");
    let app = tmp.path().join("Application");
    assert!(crate::sandbox_browser_update_check::app_folders(&app)
        .unwrap()
        .is_empty());
    // a lone surrogate in a folder's name: Python's str keeps it, json.dumps writes it \udXXX
    let lone = std::ffi::OsString::from_wide(&[0x31, 0xd800]);
    for name in [
        std::ffi::OsString::from("2.0"),
        lone,
        std::ffi::OsString::from("\u{e9}"),
    ] {
        fs::create_dir_all(app.join(name)).unwrap();
    }
    fs::write(app.join("thoron.exe"), b"").unwrap();
    let folders = crate::sandbox_browser_update_check::app_folders(&app).unwrap();
    assert_eq!(thoron_qa::py::dumps(&json!(folders)), r#"["1\ud800", "2.0", "\u00e9"]"#);
}

#[test]
fn test_the_manifest_names_the_variant_of_the_installer() {
    use std::path::Path;
    let of = crate::sandbox_browser_update_check::variant_of;
    assert_eq!(of(Path::new("thoron_SSE4.2_mini_installer.exe")), "win-x64-sse4");
    assert_eq!(of(Path::new("thoron-1.0-win-x64-sse4-installer.exe")), "win-x64-sse4");
    assert_eq!(of(Path::new("thoron_AVX2_mini_installer.exe")), "win-x64-avx2");
    assert_eq!(
        of(Path::new("thoron-1.0-win-arm64-armv8-installer.exe")),
        "win-arm64-armv8"
    );
}
