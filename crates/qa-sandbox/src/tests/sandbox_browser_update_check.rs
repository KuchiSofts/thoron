// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! tools/qa/tests/test_sandbox_browser_update_check.py: the parts of the check that need no Sandbox (ROADMAP
//! P3.20, P3.6), and what runs inside it that can run here (the stand-in's files, the sign-in proxy on the
//! loopback).

use std::fs;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::Path;
use std::thread;
use std::time::Duration;

use base64::Engine;
use regex::Regex;
use serde_json::{json, Value};
use thoron_qa::about_updater_states_check::{test_key, VARIANT};
use thoron_qa::sandbox_install_check::Results;

use super::{merge, object, Temp};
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
    let r = with("texts", Value::Array(texts));
    assert!(problems(&r, OLDER, NEWER, false).iter().any(|f| f.contains("Chromium")));
}

/// release.py's `installed_update_check_problems()` for a Windows build that is not the first release: how it
/// reads the report (tools/release/release.py, not ported yet).
fn release_gate(text: &str, version: &str, previous: &str) -> Vec<String> {
    let line = |pattern: &str| Regex::new(&format!("(?m){pattern}")).unwrap();
    let mut out = Vec::new();
    let build = line(r"^Build: (\S+)$").captures(text).map(|c| c[1].to_string());
    if build.as_deref() != Some(version) {
        out.push("build".to_string());
    }
    let source = line(r"^From: (\S+)$").captures(text).map(|c| c[1].to_string());
    if source.as_deref() != Some(previous) {
        out.push("from".to_string());
    }
    if !line(r"^Previous installer: \S+\.exe$").is_match(text) {
        out.push("installer".to_string());
    }
    if !line(r"^SANDBOX BROWSER UPDATE CHECK: PASSED$").is_match(text) {
        out.push("passed".to_string());
    }
    out
}

#[test]
fn test_the_report_passes_release_prepares_gate() {
    let temp = Temp::new("report");
    let report = temp.path().join("r.txt");
    let text = report_text(
        &format!("thoron_{OLDER}_AVX2_mini_installer.exe"),
        OLDER,
        NEWER,
        false,
        &[],
    );
    thoron_qa::files::write_text(&report, &text).unwrap();
    let read = thoron_qa::files::read_text(&report).unwrap();
    assert_eq!(release_gate(&read, NEWER, OLDER), Vec::<String>::new());
    let failed = report_text("x.exe", OLDER, NEWER, true, &["update: no relaunch".to_string()]);
    assert!(!release_gate(&failed, NEWER, OLDER).is_empty());
    assert_eq!(
        failed,
        "Installed update check (thoron-qa-sandbox sandbox-browser-update-check)\nBuild: 159.0.8154.1301\n\
         From: 159.0.8154.1300\nPrevious installer: x.exe\nRoute: a proxy that asks for a Windows (NTLM) sign-in\n\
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

fn prepared(temp: &Temp, ntlm_proxy: bool) -> std::path::PathBuf {
    let d = temp.path();
    let (older, newer) = (d.join("older.exe"), d.join("newer.exe"));
    fs::write(&older, b"older installer").unwrap();
    fs::write(&newer, b"newer installer").unwrap();
    let work = d.join("work");
    prepare(&older, &newer, &work, &test_key(), OLDER, NEWER, None, ntlm_proxy).unwrap();
    work
}

fn script_of(work: &Path) -> String {
    let bytes = fs::read(work.join("in/run.ps1")).unwrap();
    assert_eq!(&bytes[..3], b"\xef\xbb\xbf");
    String::from_utf8(bytes[3..].to_vec()).unwrap().replace("\r\n", "\n")
}

#[test]
fn test_through_the_sign_in_proxy_there_is_no_direct_route() {
    let temp = Temp::new("route");
    let run = script_of(&prepared(&temp, true));
    assert!(run.contains("--proxy-server=http://127.0.0.1:3128"));
    assert!(!run.contains("MAP github.com"));
    assert!(run.contains("'ntlm'"));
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
    let run = script_of(&work);
    // the stand-in makes its certificate in the Sandbox and the script hands its hash to the browser
    assert!(run.contains("'serve-github', '4443', 'direct', ('\"' + $pin + '\"')"));
    assert!(run.contains("$flags += \"--ignore-certificate-errors-spki-list=$spki\""));
    assert!(!run.replace("@(", "").replace("@{", "").contains('@')); // every place filled
    assert!(!run.contains("python"));
    assert!(fs::read_to_string(work.join("in/read_status.js"))
        .unwrap()
        .contains("shown"));
    let config = fs::read_to_string(work.join("thoron-test.wsb")).unwrap();
    assert!(config.contains("<Networking>Disable</Networking>"));
    serde_json::from_slice::<Value>(&raw).unwrap();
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
        assert!(script_of(&work).contains(&format!("'C:\\ThoronTest\\in\\tools\\{name}.exe'")));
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
    assert!(release_file(&format!("{release}thoron-x-installer.exe"), &www).is_some());
    assert!(release_file("/other/thoron-x-installer.exe", &www).is_none());
    assert!(release_file(&format!("{release}..%5Coutside.exe"), &www).is_none());
    assert!(release_file(&format!("{release}.."), &www).is_none());
    assert!(release_file(release, &www).is_none());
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
