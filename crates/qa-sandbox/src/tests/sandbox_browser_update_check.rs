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
use thoron_qa::about_updater_states_check::{
    asks_relaunch, downloads_note, test_key, waits_its_turn, SIGNED_FILES, VARIANT,
};
use thoron_qa::sandbox_install_check::Results;

use super::fake_system::FakeSystem;
use super::{merge, object, Temp};
use crate::browser_update_cases::{self as cases, Case};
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
        (
            "text_after",
            json!("Nearly up to date! Relaunch Thoron to finish updating."),
            "not up to date",
        ),
        ("marker_kept", json!(false), "profile: the file"),
        ("compare_exit", json!(1), "thoron-profile-check"),
    ];
    for (field, value, words) in cases {
        let found = problems(&with(field, value), OLDER, NEWER, false);
        assert!(found.iter().any(|f| f.contains(words)), "{field}: {found:?}");
    }
}

/// What `drive update` kept while an older build with the staged take-up waited its turn (ROADMAP P3.29).
fn waited() -> Results {
    merge(&[
        &good(),
        &object(json!({
            "take_up": {"line": TAKE_UP_LINE, "served": [], "folders": [OLDER], "new_exe": false, "pressed": "pressed"},
            "take_up_logged": true,
        })),
    ])
}

const TAKE_UP_LINE: &str = "Thoron 0.1.2 (159.0.8154.1301) is available: it installs by itself within 48 hours, as \
                            copies take a new version in turns; press Check again to install it now.";

#[test]
fn test_an_older_build_that_waited_its_turn_passes_and_one_without_the_take_up_too() {
    assert!(waited_its_turn(&waited()));
    assert_eq!(problems(&waited(), OLDER, NEWER, false), Vec::<String>::new());
    // a build before Thoron 0.1.11 installs at once: no problem, the check says so in a NOTE
    assert!(!waited_its_turn(&good()));
    assert!(!waited_its_turn(&with("take_up", Value::Null)));
    assert!(waits_its_turn(TAKE_UP_LINE) && !asks_relaunch(TAKE_UP_LINE));
    for left in ["28 hours", "an hour"] {
        assert!(waits_its_turn(&TAKE_UP_LINE.replace("48 hours", left)), "{left}");
    }
    assert!(asks_relaunch("Nearly up to date! Relaunch Thoron to finish updating."));
    assert!(!waits_its_turn(
        "Nearly up to date! Relaunch Thoron to finish updating."
    ));
}

#[test]
fn test_what_the_copy_did_while_it_waited_its_turn_is_named() {
    let turn = |field: &str, value: Value| {
        let mut r = waited();
        if let Some(Value::Map(map)) = r.get_mut("take_up") {
            map.insert(field.into(), value);
        }
        problems(&r, OLDER, NEWER, false)
    };
    let served = json!(["200 /KuchiSofts/thoron/releases/download/v0.1.2/thoron-x-installer.exe"]);
    for (found, words) in [
        (turn("served", served), "asked for while the copy waited"),
        (turn("new_exe", json!(true)), "installed while it waited"),
        (turn("folders", json!([OLDER, NEWER])), "installed while it waited"),
        (
            turn("pressed", json!("hidden")),
            "Check again could not be pressed ('hidden')",
        ),
        (
            problems(
                &merge(&[&waited(), &object(json!({"take_up_logged": false}))]),
                OLDER,
                NEWER,
                false,
            ),
            "reason=take_up",
        ),
    ] {
        assert_eq!(found.len(), 1, "{words}: {found:?}");
        assert!(found[0].contains(words), "{words}: {found:?}");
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
        served: temp.path().join("served.txt"),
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
        "take_up",
        "take_up_logged",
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
    // P3.29: the copy's take-up record holds a share of 1 (no BOM: the browser reads the word `share`), written
    // before the start that updates; this older build did not wait
    let local = s.env("LOCALAPPDATA");
    assert_eq!(s.text(&format!(r"{local}\Thoron\Update\take-up")).unwrap(), "share 1\n");
    assert_eq!(found["take_up"], json!(null));
    assert_eq!(found["take_up_logged"], json!(false));
    assert!(!waited_its_turn(&found));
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
fn test_an_older_build_with_the_take_up_waits_its_turn_then_check_again_installs_it() {
    let mut s = updater(false);
    let log = format!(r"{}\Thoron\Update\update.log", s.env("LOCALAPPDATA"));
    s.on_start.retain(|(start, _)| *start != 6);
    let updated = app(&s);
    s.on_start.push((
        6,
        Box::new(move |s: &FakeSystem| {
            let mut texts = vec![json!("Checking for updates"), json!(TAKE_UP_LINE)];
            texts.extend(TEXTS.iter().skip(1).map(|t| json!(t)));
            let turn = json!({"line": TAKE_UP_LINE, "served": [], "folders": [OLDER], "new_exe": false,
                              "pressed": "pressed"});
            let seen = json!({"texts": texts, "beats": [], "errors": [], "take_up": turn});
            s.put(
                r"C:\ThoronTest\out\drive-update.json",
                thoron_qa::py::compact(&seen).as_bytes(),
            );
            s.put(
                &log,
                b"2026-12-19T10:00:00Z available version=159.0.8154.1301 reason=take_up installed=159.0.8154.1300\n",
            );
            s.put(&format!(r"{updated}\{NEWER}\thoron.dll"), b"MZ");
            s.put(&format!(r"{updated}\new_thoron.exe"), b"MZ");
        }),
    ));
    let mut out = Vec::new();
    assert_eq!(logon(&s, Some("direct"), &mut out), 0);
    let found = results(&s);
    assert!(waited_its_turn(&found));
    assert_eq!(found["take_up"]["pressed"], json!("pressed"));
    assert_eq!(found["take_up_logged"], json!(true));
    assert_eq!(problems(&found, OLDER, NEWER, false), Vec::<String>::new());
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

/// The files under `folder` that are a manifest or its signature by their name, each from `folder` with `/`.
fn signed_under(folder: &Path) -> Vec<String> {
    fn walk(at: &Path, under: &str, found: &mut Vec<String>) {
        let Ok(entries) = fs::read_dir(at) else {
            return;
        };
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            let path = format!("{under}{name}");
            if entry.path().is_dir() {
                walk(&entry.path(), &format!("{path}/"), found);
            } else if name.starts_with("update.json") {
                found.push(path);
            }
        }
    }
    let mut found = Vec::new();
    walk(folder, "", &mut found);
    found.sort();
    found
}

#[test]
fn test_what_the_key_signed_for_a_run_is_removed_from_its_work_folder() {
    let temp = Temp::new("forget");
    let d = temp.path();
    let none = Vec::<String>::new();
    // the update of an installed copy: the manifest the stand-in serves, and its signature
    let work = prepared(&temp, false);
    // what the copies are made from goes before the copies (out\www): a Sandbox that is still open has nothing left
    // to copy by then
    assert_eq!(
        signed_folders(),
        ["in/halt/1", "in/halt/2", "in/halt/3", "in/www", "out/www"]
    );
    assert_eq!(signed_under(&work), ["in/www/update.json", "in/www/update.json.sig"]);
    assert_eq!(forget_signed(&work), none);
    assert_eq!(signed_under(&work), none);
    // nothing else went: the package the manifest named, and the Sandbox's configuration
    assert_eq!(fs::read_dir(work.join("in/www")).unwrap().count(), 1);
    assert!(work.join("thoron-test.wsb").is_file());
    // once more, and for a work folder that was never made, there is nothing to remove and nothing to say
    assert_eq!(forget_signed(&work), none);
    assert_eq!(forget_signed(&d.join("never made")), none);
    // the update of a portable copy
    let (old_package, new_package) = (d.join("thoron-old-portable.zip"), d.join("thoron-new-portable.zip"));
    package(&old_package, OLDER);
    package(&new_package, NEWER);
    let portable = d.join("work-portable");
    prepare_portable(&old_package, &new_package, &portable, &test_key(), None).unwrap();
    assert_eq!(
        signed_under(&portable),
        ["in/www/update.json", "in/www/update.json.sig"]
    );
    assert_eq!(forget_signed(&portable), none);
    assert_eq!(signed_under(&portable), none);
    // every case beside the update: what it prepares on this PC, and what the script in the Sandbox puts into
    // out\www for the stand-in to serve (--halt does, each of its three manifests in its turn)
    let (older, newer) = (d.join("older.exe"), d.join("newer.exe"));
    for case in Case::ALL {
        let work = d.join(format!("work-{}", case.name()));
        cases::prepare(case, &older, &newer, &work, &test_key(), OLDER, NEWER, None).unwrap();
        fs::create_dir_all(work.join("out/www")).unwrap();
        for name in SIGNED_FILES {
            fs::write(work.join("out/www").join(name), b"as the Sandbox left it").unwrap();
        }
        let signed = signed_under(&work);
        let folders = if case == Case::Halt { 5 } else { 2 };
        assert_eq!(signed.len(), 2 * folders, "{}: {signed:?}", case.name());
        assert_eq!(forget_signed(&work), none, "{}", case.name());
        assert_eq!(signed_under(&work), none, "{}", case.name());
    }
    // a file that is held is said by its name, as a problem of the run, and the others go all the same: a folder is
    // in the place of the manifest the Sandbox left
    let held = d.join("work-held");
    fs::create_dir_all(held.join("out/www/update.json")).unwrap();
    fs::write(held.join("out/www/update.json/held"), "x").unwrap();
    fs::create_dir_all(held.join("in/halt/2")).unwrap();
    fs::write(held.join("in/halt/2/update.json.sig"), "x").unwrap();
    let left = forget_signed(&held);
    assert_eq!(left.len(), 1, "{left:?}");
    let said = "out/www/update.json, which the key signed for this run, could not be removed from the run's folder (";
    assert!(left[0].starts_with(said), "{left:?}");
    assert!(left[0].ends_with("): delete it by hand"), "{left:?}");
    assert!(!held.join("in/halt/2/update.json.sig").exists());
}

#[test]
fn test_a_sandbox_is_waited_for_and_one_that_stays_is_said() {
    use std::cell::Cell;
    // none open: nothing to wait for, whatever the grace
    assert!(!outstays(&|| false, 0.0));
    assert!(!outstays(&|| false, 30.0));
    // one that never goes is said once its grace is over, and not asked for longer
    let asked = Cell::new(0);
    let stays = || {
        asked.set(asked.get() + 1);
        true
    };
    assert!(outstays(&stays, 0.0));
    assert_eq!(asked.get(), 1);
    // one that goes while it is waited for is no problem: it is looked at again after a moment
    let asked = Cell::new(0);
    let goes = || {
        asked.set(asked.get() + 1);
        asked.get() == 1
    };
    assert!(!outstays(&goes, 30.0));
    assert_eq!(asked.get(), 2);
    assert!(STILL_OPEN.starts_with("Windows Sandbox is still open after the run: close it"));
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
    let over = temp.path().join("no-over");
    let server = serve_files(&www, &over, &log).unwrap();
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
fn test_the_stand_in_serves_a_file_from_the_over_folder_first() {
    let temp = Temp::new("www-over");
    let www = temp.path().join("www");
    let over = temp.path().join("out/www");
    fs::create_dir_all(&www).unwrap();
    fs::create_dir_all(&over).unwrap();
    fs::write(www.join("x.exe"), b"from www x").unwrap();
    fs::write(www.join("y.exe"), b"from www y").unwrap();
    fs::write(over.join("x.exe"), b"from over x").unwrap();
    let log = temp.path().join("served.txt");
    let server = serve_files(&www, &over, &log).unwrap();
    let x = String::from_utf8(served_answer(&server, "x.exe")).unwrap();
    assert!(x.contains("\r\n\r\nfrom over x"), "{x}");
    assert!(!x.contains("from www"), "{x}");
    let y = String::from_utf8(served_answer(&server, "y.exe")).unwrap();
    assert!(y.contains("\r\n\r\nfrom www y"), "{y}");
    // a folder that is not there changes nothing: www answers as before
    let missing = temp.path().join("no-over");
    let server = serve_files(&www, &missing, &log).unwrap();
    let y = String::from_utf8(served_answer(&server, "y.exe")).unwrap();
    assert!(y.contains("\r\n\r\nfrom www y"), "{y}");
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
    let over = temp.path().join("no-over");
    let server = serve_files(&www, &over, &folder).unwrap();
    assert_eq!(served_answer(&server, "x.exe"), b"");
    assert_eq!(served_answer(&server, "missing.exe"), b"");
    // a file the browser may not read: logged as found, then read_bytes() raises
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        let log = temp.path().join("served.txt");
        let over = temp.path().join("no-over");
        let server = serve_files(&www, &over, &log).unwrap();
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

// --- --portable: two browsers of one portable copy update it at once (ROADMAP P3.36) ------------------------------

const COPY: &str = r"C:\Users\WDAGUtilityAccount\AppData\Local\Temp\two-at-once\ThoronPortable"; // privacy-check: allow (Windows Sandbox's own account)

/// update.log of a copy whose two browsers met: one installed, the other found the update busy, then installed
/// what was already in place.
fn met_log() -> Value {
    json!([
        "20261219T100000Z look_started trigger=page",
        "20261219T100000Z look_started trigger=page",
        "20261219T100005Z busy version=159.0.8154.1301 reason=busy installed=159.0.8154.1300",
        "20261219T100030Z installed version=159.0.8154.1301 reason=update installed=159.0.8154.1300",
        "20261219T100300Z look_started trigger=page",
        "20261219T100330Z installed version=159.0.8154.1301 reason=update installed=159.0.8154.1300",
    ])
}

/// What `--portable` keeps when everything did what it should.
fn two_at_once() -> Results {
    object(json!({
        "current_before": [OLDER], "server_running": true, "first_start": true, "second_start": true,
        "texts_9335": TEXTS, "texts_9336": ["Checking for updates"], "again_on": 9336, "again_texts": TEXTS,
        "update_log": met_log(), "both_closed": true, "current_after": [NEWER, OLDER],
        "folders_after": [OLDER, NEWER, "Update"], "third_start": true, "running_versions": [NEWER],
        "text_after": "Thoron is up to date", "third_closed": true,
    }))
}

#[test]
fn test_two_browsers_that_met_and_ended_with_one_update_pass() {
    assert_eq!(portable_problems(&two_at_once(), OLDER, NEWER), Vec::<String>::new());
    // the one that held the lock may be either
    let swapped = merge(&[
        &two_at_once(),
        &object(json!({"texts_9335": ["Checking for updates"], "texts_9336": TEXTS, "again_on": 9335})),
    ]);
    assert_eq!(portable_problems(&swapped, OLDER, NEWER), Vec::<String>::new());
}

#[test]
fn test_two_browsers_newer_than_0_1_11_download_the_release_once() {
    // P3.42: 0.1.11's own browsers download it twice, a newer one only once
    let (last, next) = ("160.0.8195.4500", "160.0.8195.4501");
    let with = |older: &str, downloads: usize| {
        let mut log = met_log().as_array().unwrap().clone();
        for _ in 0..downloads {
            log.push(json!("20261219T100020Z download_done version=160.0.8195.4502"));
        }
        let r = merge(&[
            &two_at_once(),
            &object(json!({"update_log": log, "current_before": [older], "current_after": [NEWER, older]})),
        ]);
        portable_problems(&r, older, NEWER)
    };
    assert_eq!(with(last, 2), Vec::<String>::new());
    assert_eq!(with(next, 1), Vec::<String>::new());
    // what was not counted is said
    assert!(downloads_note(last).unwrap().contains(last));
    assert_eq!(downloads_note(next), None);
    for n in [0, 2] {
        assert_eq!(
            with(next, n),
            [format!(
                "two at once: update.log has {n} downloads (download_done), not one"
            )]
        );
    }
}

#[test]
fn test_what_went_wrong_with_two_at_once_is_named() {
    let failed = "The update couldn't be installed. Thoron keeps running the version it has.";
    let mut log = met_log().as_array().unwrap().clone();
    log.push(json!(
        "20261219T100330Z failed version=159.0.8154.1301 reason=install_failed"
    ));
    let cases = [
        (
            "texts_9335",
            json!(["Checking for updates"]),
            "neither line asked for a relaunch",
        ),
        (
            "update_log",
            json!(["20261219T100030Z installed version=159.0.8154.1301"]),
            "the two did not meet",
        ),
        (
            "update_log",
            json!(["20261219T100005Z busy reason=busy"]),
            "update.log has no install",
        ),
        ("update_log", Value::List(log), "update.log: 20261219T100330Z failed"),
        (
            "again_texts",
            json!(["Checking for updates", failed]),
            "did not ask for a relaunch after its next look",
        ),
        ("current_after", json!([OLDER]), "relaunch: current names"),
        (
            "folders_after",
            json!([OLDER, NEWER, format!("{NEWER}.staging")]),
            "the Application folder holds",
        ),
        ("running_versions", json!([OLDER]), "relaunch: the copy runs"),
        ("text_after", json!("Thoron is out of date"), "not up to date"),
        (
            "text_after",
            json!("Nearly up to date! Relaunch Thoron to finish updating."),
            "not up to date",
        ),
        ("second_start", json!(false), "did not both start"),
    ];
    for (field, value, words) in cases {
        let found = portable_problems(
            &merge(&[&two_at_once(), &object(json!({ field: value }))]),
            OLDER,
            NEWER,
        );
        assert!(found.iter().any(|f| f.contains(words)), "{field}: {words}: {found:?}");
    }
    let r = merge(&[
        &two_at_once(),
        &object(json!({"again_texts": ["Checking for updates", failed]})),
    ]);
    assert!(portable_problems(&r, OLDER, NEWER)
        .iter()
        .any(|f| f.contains("a line says")));
}

/// A Sandbox where two browsers of the copy meet. Its starts, by number: 0 the stand-in, 1 the launcher, 2 the
/// second browser, 3 drive update (9335, it installs), 4 drive update (9336, busy: it never ends by itself), 5 drive
/// update again (9336), 6 drive close (9336), 7 drive close (9335), 8 the launcher, 9 drive after, 10 drive close.
fn two_browsers() -> FakeSystem {
    let mut s = FakeSystem::sandbox();
    s.put(r"C:\ThoronTest\in\portable.zip", b"PK");
    s.archive = vec![
        ("ThoronPortable/Thoron.exe", b"MZ"),
        ("ThoronPortable/Application/current", b"159.0.8154.1300\n"),
        ("ThoronPortable/Application/159.0.8154.1300/thoron.exe", b"MZ"),
    ];
    s.dirs.borrow_mut().push(COPY.into());
    s.window_programs = vec!["Thoron.exe", "thoron.exe"];
    s.running_starts = vec![0, 4];
    s.rest = Some(Box::new(|s: &FakeSystem, _url: &str| {
        if s.running("thoron") {
            Ok(json!([{"type": "page", "url": "chrome://newtab/"}]))
        } else {
            Err("Unable to connect to the remote server".into())
        }
    }));
    let pin = format!(r"{}\github-spki.txt", s.env("TEMP"));
    let drove = |name: &'static str, texts: Value| {
        move |s: &FakeSystem| {
            let seen = json!({"texts": texts, "beats": [], "errors": []});
            s.put(
                &format!(r"C:\ThoronTest\out\drive-{name}.json"),
                thoron_qa::py::compact(&seen).as_bytes(),
            );
        }
    };
    let log = |s: &FakeSystem| {
        let lines: Vec<String> = met_log()
            .as_array()
            .unwrap()
            .iter()
            .map(|l| l.as_str().unwrap().to_string())
            .collect();
        s.put(
            &format!(r"{COPY}\Application\Update\update.log"),
            lines.join("\n").as_bytes(),
        );
    };
    let first = drove("update-9335", json!(TEXTS));
    s.on_start = vec![
        (
            0,
            Box::new(move |s: &FakeSystem| s.put(&pin, format!("{PIN}\r\n").as_bytes())),
        ),
        (
            3,
            Box::new(move |s: &FakeSystem| {
                first(s);
                s.put(&format!(r"{COPY}\Application\{NEWER}\thoron.exe"), b"MZ");
                s.put(
                    &format!(r"{COPY}\Application\current"),
                    format!("{NEWER}\n{OLDER}\n").as_bytes(),
                );
            }),
        ),
        (4, Box::new(drove("update-9336", json!(["Checking for updates"])))),
        (
            5,
            Box::new(move |s: &FakeSystem| {
                drove("update-again", json!(TEXTS))(s);
                log(s);
            }),
        ),
        (7, Box::new(end_browser)),
        (
            8,
            Box::new(|s: &FakeSystem| {
                s.listed
                    .borrow_mut()
                    .push((4100, format!(r"{COPY}\Application\{NEWER}\thoron.exe")));
            }),
        ),
        (
            9,
            Box::new(drove("after", json!(["Checking for updates", "Thoron is up to date"]))),
        ),
        (10, Box::new(end_browser)),
    ];
    s
}

#[test]
fn test_two_browsers_of_a_portable_copy_update_it_at_once_and_the_busy_one_looks_again() {
    let s = two_browsers();
    let mut out = Vec::new();
    assert_eq!(logon(&s, Some("portable"), &mut out), 0);
    let found = results(&s);
    assert_eq!(
        portable_problems(&found, OLDER, NEWER),
        Vec::<String>::new(),
        "{found:?}"
    );
    assert_eq!(found["again_on"], json!(9336));
    // a share of 0, so both install at once (P3.29)
    assert_eq!(
        s.text(&format!(r"{COPY}\Application\Update\take-up")).as_deref(),
        Some("share 0\n")
    );
    let starts = starts(&s);
    assert!(
        starts[2].starts_with(&format!(r"start {COPY}\Application\{OLDER}\thoron.exe ")),
        "{starts:?}"
    );
    assert!(starts[2].contains("--remote-debugging-port=9336") && !starts[2].contains("9335"));
    assert!(starts[2].contains(&format!(r#""--user-data-dir={COPY}\second-profile""#)));
    assert!(starts[1].starts_with(&format!(r"start {COPY}\Thoron.exe ")) && starts[1].contains("=9335"));
    assert!(starts[3].contains(r#"drive update 9335 "C:\ThoronTest\out\drive-update-9335.json""#));
    assert!(starts[4].contains(r#"drive update 9336 "C:\ThoronTest\out\drive-update-9336.json""#));
    assert!(starts[5].contains(r#"drive again 9336 "C:\ThoronTest\out\drive-update-again.json""#));
    assert!(starts[6].contains("drive close 9336"));
    assert!(
        s.done.borrow().iter().any(|l| l == "kill 4"),
        "the busy one's drive is stopped"
    );
    assert_eq!(s.done.borrow().last().map(String::as_str), Some("Stop-Computer -Force"));
}

/// A portable package that starts `version` (stored, as `thoron-release portable build` writes it).
fn package(path: &Path, version: &str) {
    let mut z = thoron_common::zip::Writer::create(path, false).unwrap();
    let at = |name: String| thoron_common::zip::ZipInfo::new(&name, [2026, 12, 19, 0, 0, 0]).unwrap();
    z.writestr(at("ThoronPortable/Thoron.exe".into()), b"MZ").unwrap();
    z.writestr(
        at("ThoronPortable/Application/current".into()),
        format!("{version}\n").as_bytes(),
    )
    .unwrap();
    z.writestr(at(format!("ThoronPortable/Application/{version}/thoron.exe")), b"MZ")
        .unwrap();
    z.close().unwrap();
}

#[test]
fn test_the_manifest_names_the_newer_package_for_a_portable_copy() {
    let temp = Temp::new("portable");
    let d = temp.path();
    let (older, newer) = (d.join("thoron-old-portable.zip"), d.join("thoron-new-portable.zip"));
    package(&older, OLDER);
    package(&newer, NEWER);
    assert_eq!(package_version(&older).unwrap(), OLDER);
    let work = d.join("work");
    assert_eq!(
        prepare_portable(&older, &newer, &work, &test_key(), None).unwrap(),
        (OLDER.to_string(), NEWER.to_string())
    );
    assert_eq!(
        fs::read(work.join("in/portable.zip")).unwrap(),
        fs::read(&older).unwrap()
    );
    let www = work.join("in/www");
    let name = format!("thoron-{NEWER}-{VARIANT}-portable.zip");
    assert_eq!(fs::read(www.join(&name)).unwrap(), fs::read(&newer).unwrap());
    let (raw, sig) = (
        fs::read(www.join("update.json")).unwrap(),
        fs::read(www.join("update.json.sig")).unwrap(),
    );
    let hosts = thoron_update_manifest::Hosts::new(thoron_update_manifest::DEFAULT_HOSTS).unwrap();
    let public = thoron_update_manifest::public_key_of(&test_key());
    let data = thoron_update_manifest::verify(&raw, &sig, &public, &hosts).unwrap();
    assert_eq!(data.get("version").and_then(|v| v.as_str()), Some(NEWER));
    let url = data
        .get("packages")
        .and_then(|p| p.get(VARIANT))
        .and_then(|v| v.get("portable"))
        .and_then(|i| i.get("full"))
        .and_then(|f| f.get("url"))
        .and_then(|u| u.as_str())
        .unwrap();
    assert!(url.ends_with(&format!("/v{NEWER_THORON}/{name}")), "{url}");
    let config = fs::read_to_string(work.join("thoron-test.wsb")).unwrap();
    assert!(config.contains("browser-update-logon portable</Command>"), "{config}");
    // two packages of one version are no update
    assert!(prepare_portable(&older, &older, &work, &test_key(), None).is_err());
}

#[test]
fn test_portable_takes_none_of_the_installed_options() {
    let run = |args: &[&str]| {
        let argv: Vec<String> = args.iter().map(|a| a.to_string()).collect();
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let code = main(&argv, &mut out, &mut err);
        (code, String::from_utf8(err).unwrap())
    };
    let (code, err) = run(&[
        "--portable",
        "a.zip",
        "--newer",
        "b.zip",
        "--installer",
        "c.exe",
        "--work",
        "w",
    ]);
    assert_eq!(code, 2);
    assert!(err.contains("error: --portable takes no --installer"), "{err}");
    let (code, err) = run(&[
        "--portable",
        "a.zip",
        "--newer",
        "b.zip",
        "--through-ntlm-proxy",
        "--work",
        "w",
    ]);
    assert_eq!(code, 2);
    assert!(err.contains("--portable takes no --through-ntlm-proxy"), "{err}");
    let (code, err) = run(&["--newer", "b.exe", "--work", "w"]);
    assert_eq!(code, 2);
    assert!(err.contains("error: give --installer, or --portable"), "{err}");
}
