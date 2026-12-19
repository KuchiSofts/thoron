// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The tests of `thoron-qa-mail about-updater-states-check`: the parts of the check that do not need a browser (the
//! server and the proxy speak TLS: Windows only).

use std::cell::RefCell;
use std::path::{Path, PathBuf};

use thoron_common::pyjson::json;
use thoron_qa::about_updater_states_check::{bump, entry, signed, test_key, GH_REPO, VARIANT};
use thoron_release::zip;
use thoron_update_manifest as mf;

use super::Temp;
use crate::about_updater_states_check::*;

/// The public half the test key build trusts (chrome/browser/thoron_update/args.gni).
fn test_public() -> Vec<u8> {
    thoron_common::base64::decode_text("9i/S9Os0cVBrrPIeJJEiTNqJucILUa97MBNquyuERHM=", true).unwrap()
}

fn hosts() -> mf::Hosts {
    mf::Hosts::new(mf::DEFAULT_HOSTS).unwrap()
}

#[test]
fn test_the_test_key_is_the_one_the_test_build_trusts() {
    assert_eq!(mf::public_key_of(&test_key()).to_vec(), test_public());
    assert_ne!(mf::public_key_of(&other_key()).to_vec(), test_public());
}

#[test]
fn test_manifests_verify_with_the_test_key_and_not_with_the_other() {
    let tmp = Temp::new("states-verify");
    let package = tmp.path().join("thoron-158.0.8127.6501-win-x64-avx2-portable.zip");
    std::fs::write(&package, b"package").unwrap();
    let packages = json!({VARIANT: {"portable": {"full": entry(&package, "v0.1.2").unwrap()}}});
    let (raw, sig) = signed("158.0.8127.6501", &packages, None, &test_key(), "0.1.2").unwrap();
    let data = mf::verify(&raw, &sig, &test_public(), &hosts()).unwrap();
    assert_eq!(data.get("version").unwrap().as_str(), Some("158.0.8127.6501"));
    let url = data
        .get("packages")
        .and_then(|p| p.get(VARIANT))
        .and_then(|p| p.get("portable"))
        .and_then(|p| p.get("full"))
        .and_then(|p| p.get("url"))
        .and_then(|u| u.as_str())
        .unwrap()
        .to_string();
    assert_eq!(
        url,
        format!(
            "https://github.com/{GH_REPO}/releases/download/v0.1.2/thoron-158.0.8127.6501-win-x64-avx2-portable.zip"
        )
    );
    let (raw, sig) = signed("158.0.8127.6501", &packages, None, &other_key(), "0.1.1").unwrap();
    assert!(matches!(
        mf::verify(&raw, &sig, &test_public(), &hosts()),
        Err(mf::Error::Signature(_))
    ));
    let (raw, sig) = signed(
        "158.0.8127.6502",
        &packages,
        Some("158.0.8127.6501"),
        &test_key(),
        "0.1.1",
    )
    .unwrap();
    let data = mf::verify(&raw, &sig, &test_public(), &hosts()).unwrap();
    assert_eq!(
        data.get("min_updater_version").unwrap().as_str(),
        Some("158.0.8127.6501")
    );
}

#[test]
fn test_a_key_file_signs_the_cases_in_place_of_the_test_key() {
    // ROADMAP P3.20: a release build trusts the real key; a throwaway key stands in for it here
    let tmp = Temp::new("states-key");
    let key = thoron_common::sha256::digest(b"a throwaway key for this test");
    let key_file = tmp.path().join("update-manifest.key");
    std::fs::write(&key_file, format!("{}\n", thoron_common::base64::encode(&key))).unwrap();
    let seen: RefCell<Option<[u8; 32]>> = RefCell::new(None);
    let run = |_: &Args, key: &[u8; 32], _: &mut dyn std::io::Write| {
        seen.borrow_mut().get_or_insert(*key);
        Ok(Vec::new())
    };
    let hooks = Hooks {
        windows: true,
        run: &run,
    };
    let args = |manifest_key: Option<PathBuf>| Args {
        chrome_bin: tmp.path().to_path_buf(),
        launcher: "l.exe".into(),
        updater: "u.exe".into(),
        work: tmp.path().to_path_buf(),
        through_proxy: false,
        manifest_key,
        modes: Default::default(),
    };
    let (mut out, mut err) = (Vec::new(), Vec::new());
    assert_eq!(main_with(&hooks, &args(Some(key_file.clone())), &mut out, &mut err), 0);
    assert_eq!(*seen.borrow(), Some(key));
    std::fs::write(&key_file, "not a key\n").unwrap();
    let mut out = Vec::new();
    assert_eq!(main_with(&hooks, &args(Some(key_file.clone())), &mut out, &mut err), 1);
    assert_eq!(
        String::from_utf8(out).unwrap(),
        "ABOUT UPDATER STATES CHECK: the key could not be read (ValueError)\n"
    );
    let mut out = Vec::new();
    let missing = tmp.path().join("no-such.key");
    assert_eq!(main_with(&hooks, &args(Some(missing)), &mut out, &mut err), 1);
    assert_eq!(
        String::from_utf8(out).unwrap(),
        "ABOUT UPDATER STATES CHECK: the key could not be read (FileNotFoundError)\n"
    );
    // elsewhere than Windows there is nothing to check
    let elsewhere = Hooks {
        windows: false,
        run: &run,
    };
    let mut out = Vec::new();
    assert_eq!(main_with(&elsewhere, &args(None), &mut out, &mut err), 0);
    assert_eq!(
        String::from_utf8(out).unwrap(),
        "ABOUT UPDATER STATES CHECK: not on Windows, nothing to check\n"
    );
}

#[test]
fn test_the_newer_package_is_the_same_files_under_the_newer_folder() {
    let tmp = Temp::new("states-zip");
    let source = tmp.path().join("old.zip");
    let mut z = zip::Writer::create(&source, false).unwrap();
    for (name, data) in [
        ("ThoronPortable/Thoron.exe", &b"launcher"[..]),
        ("ThoronPortable/Application/current", b"158.0.8127.6500\n"),
        ("ThoronPortable/Application/158.0.8127.6500/thoron.exe", b"browser"),
    ] {
        let mut info = zip::ZipInfo::new(name, [2026, 1, 2, 3, 4, 6]).unwrap();
        info.compress_type = 8;
        z.writestr(info, data).unwrap();
    }
    z.close().unwrap();
    let target = renamed_package(
        &source,
        "158.0.8127.6500",
        "158.0.8127.6501",
        &tmp.path().join("new.zip"),
    )
    .unwrap();
    let mut z = zip::open(&target).unwrap();
    let mut names: Vec<String> = z.infos.iter().map(|i| i.filename.clone()).collect();
    names.sort();
    assert_eq!(
        names,
        [
            "ThoronPortable/Application/158.0.8127.6501/thoron.exe",
            "ThoronPortable/Application/current",
            "ThoronPortable/Thoron.exe"
        ]
    );
    let info = z
        .getinfo("ThoronPortable/Application/158.0.8127.6501/thoron.exe")
        .unwrap()
        .clone();
    assert_eq!(z.read(&info, None).unwrap(), b"browser");
    assert!(z.infos.iter().all(|i| i.compress_type == 0));
}

#[test]
fn test_versions_are_counted_up_in_the_last_part() {
    assert_eq!(bump("158.0.8127.6500", 1).unwrap(), "158.0.8127.6501");
    assert_eq!(bump("158.0.8127.6599", 2).unwrap(), "158.0.8127.6601");
}

/// The SubjectPublicKeyInfo of a certificate in PEM, as `cryptography` gives it.
#[cfg(windows)]
fn spki_of(pem: &str) -> Vec<u8> {
    use thoron_common::der;
    let body: String = pem.lines().filter(|l| !l.starts_with("-----")).collect();
    let certificate = thoron_common::base64::decode_text(&body, true).unwrap();
    let (_, content, _) = der::read(&certificate).unwrap();
    let (_, to_be_signed, _) = der::read(content).unwrap();
    let parts = der::items(to_be_signed).unwrap();
    let (tag, spki) = parts[6];
    der::tlv(tag, spki)
}

/// A request through TLS to the server, pinned to its certificate; the whole answer.
#[cfg(windows)]
fn fetch(
    stream: std::net::TcpStream,
    certificate: &thoron_common::tls::Certificate,
    server_name: &str,
    path: &str,
) -> Vec<u8> {
    use std::io::{Read, Write};
    let mut tls = thoron_common::tls::connect(stream, server_name, &certificate.fingerprint()).unwrap();
    tls.write_all(format!("GET {path} HTTP/1.1\r\nHost: github.com\r\nConnection: close\r\n\r\n").as_bytes())
        .unwrap();
    let mut reply = Vec::new();
    let mut block = [0u8; 4096];
    loop {
        match tls.read(&mut block) {
            Ok(0) | Err(_) => break,
            Ok(n) => reply.extend_from_slice(&block[..n]),
        }
    }
    reply
}

#[cfg(windows)]
#[test]
fn test_the_server_answers_as_github_with_its_own_certificate() {
    use std::net::TcpStream;
    let tmp = Temp::new("states-server");
    let made = thoron_qa::about_updater_states_check::certificate(tmp.path()).unwrap();
    let server = Server::start(&made.certificate).unwrap();
    server
        .served()
        .files
        .insert("update.json".into(), Body::Bytes(b"{}".to_vec()));
    let path = format!("/{GH_REPO}/releases/latest/download/update.json");
    let connect = || {
        let stream = TcpStream::connect(("127.0.0.1", server.port)).unwrap();
        stream
            .set_read_timeout(Some(std::time::Duration::from_secs(10)))
            .unwrap();
        stream
    };
    let reply = fetch(connect(), &made.certificate, "127.0.0.1", &path);
    assert!(
        reply.starts_with(b"HTTP/1.1 200 OK\r\n"),
        "{}",
        String::from_utf8_lossy(&reply)
    );
    assert!(reply.ends_with(b"\r\n\r\n{}"));
    let reply = fetch(
        connect(),
        &made.certificate,
        "127.0.0.1",
        &path.replace("update.json", "update.key"),
    );
    assert!(reply.starts_with(b"HTTP/1.1 404 "));
    let pem = std::fs::read_to_string(&made.cert_file).unwrap();
    assert_eq!(
        made.spki,
        thoron_common::base64::encode(&thoron_common::sha256::digest(&spki_of(&pem)))
    );
    // the key file's form is thoron-common's (its TLS tests)
    assert_eq!(made.key_file, tmp.path().join("server.key"));
    assert!(made.key_file.is_file());
}

#[cfg(windows)]
#[test]
fn test_the_proxy_tunnels_to_github_only() {
    // ROADMAP P4.3: the update reaches the browser only through the proxy
    use std::io::{Read, Write};
    use std::net::TcpStream;
    let tmp = Temp::new("states-proxy");
    let made = thoron_qa::about_updater_states_check::certificate(tmp.path()).unwrap();
    let server = Server::start(&made.certificate).unwrap();
    let proxy = ConnectProxy::start(server.port).unwrap();
    server
        .served()
        .files
        .insert("update.json".into(), Body::Bytes(b"{}".to_vec()));
    let mut raw = TcpStream::connect(("127.0.0.1", proxy.port)).unwrap();
    raw.set_read_timeout(Some(std::time::Duration::from_secs(10))).unwrap();
    raw.write_all(b"CONNECT github.com:443 HTTP/1.1\r\nHost: github.com:443\r\n\r\n")
        .unwrap();
    let mut answer = Vec::new();
    let mut byte = [0u8; 1];
    while !answer.ends_with(b"\r\n\r\n") {
        raw.read_exact(&mut byte).unwrap();
        answer.push(byte[0]);
    }
    assert!(answer.starts_with(b"HTTP/1.1 200"));
    let reply = fetch(
        raw,
        &made.certificate,
        "github.com",
        &format!("/{GH_REPO}/releases/latest/download/update.json"),
    );
    assert!(reply.starts_with(b"HTTP/1.1 200"));
    assert!(reply.ends_with(b"{}"));
    let mut raw = TcpStream::connect(("127.0.0.1", proxy.port)).unwrap();
    raw.set_read_timeout(Some(std::time::Duration::from_secs(10))).unwrap();
    raw.write_all(b"CONNECT example.org:443 HTTP/1.1\r\n\r\n").unwrap();
    let mut block = [0u8; 1024];
    let n = raw.read(&mut block).unwrap();
    assert!(block[..n].starts_with(b"HTTP/1.1 403"));
    assert_eq!(proxy.tunnels(), ["github.com:443", "example.org:443"]);
}

#[test]
fn test_the_proxy_refuses_what_is_not_a_connect() {
    use std::io::{Read, Write};
    let proxy = ConnectProxy::start(9).unwrap();
    let mut raw = std::net::TcpStream::connect(("127.0.0.1", proxy.port)).unwrap();
    raw.set_read_timeout(Some(std::time::Duration::from_secs(10))).unwrap();
    raw.write_all(b"GET http://github.com/ HTTP/1.1\r\n\r\n").unwrap();
    let mut answer = Vec::new();
    raw.read_to_end(&mut answer).unwrap();
    assert_eq!(answer, b"HTTP/1.1 405 Method Not Allowed\r\nContent-Length: 0\r\n\r\n");
    assert!(proxy.tunnels().is_empty());
}

#[test]
fn test_through_the_proxy_there_is_no_direct_route() {
    let tmp = Temp::new("states-args");
    let args = browser_args(tmp.path(), 4443, "spki", Some(3128));
    assert!(args.contains(&"--proxy-server=http://127.0.0.1:3128".to_string()));
    assert!(args.contains(&"--host-resolver-rules=MAP * ~NOTFOUND, EXCLUDE 127.0.0.1".to_string()));
    assert!(!args.iter().any(|a| a.contains("MAP github.com")));
    let direct = browser_args(tmp.path(), 4443, "spki", None);
    assert!(!direct.iter().any(|a| a.starts_with("--proxy-server")));
    assert!(direct.iter().any(|a| a.contains("MAP github.com 127.0.0.1:4443")));
    assert_eq!(direct[0], tmp.path().join("Thoron.exe").display().to_string());
    assert!(direct.contains(&"--ignore-certificate-errors-spki-list=spki".to_string()));
}

#[test]
fn test_every_case_has_a_line_to_look_for() {
    let mut names: Vec<&str> = CASES.iter().map(|(n, _)| *n).collect();
    names.sort();
    assert_eq!(
        names,
        [
            "cannot verify",
            "error",
            "needs installer",
            "no package",
            "no release",
            "up to date"
        ]
    );
    assert!(thoron_qa::about_updater_states_check::updating().is_match("Updating Thoron (42%)"));
    assert!(thoron_qa::about_updater_states_check::relaunch()
        .is_match("Nearly up to date! Relaunch Thoron to finish updating."));
    // each case's words, in any case
    assert!(pattern(case("up to date")).is_match("Thoron is UP TO DATE"));
    assert!(pattern(case("no release")).is_match("Thoron is up to date"));
    assert!(pattern(case("cannot verify"))
        .is_match("Thoron couldn't ver\u{130}fy the update information, so nothing was installed"));
    assert!(pattern(case("error")).is_match("The update server isn't available right now (HTTP 503). Try again later."));
    assert!(!pattern(case("error")).is_match("Thoron is up to date"));
}

#[test]
fn test_the_lines_seen_are_printed_as_python_prints_them() {
    assert_eq!(
        seen_repr(&[(0.3, "Checking for updates".into()), (3.0, "Updating (5%)".into())]),
        "[(0.3, 'Checking for updates'), (3.0, 'Updating (5%)')]"
    );
    assert_eq!(seen_repr(&[]), "[]");
    // the browsers of a copy: the processes whose program lies in its folder, in any case, nowhere else
    let folder = Path::new(r"C:\qa\states-copy");
    assert!(runs_inside(Some(r"C:\qa\states-copy\thoron.exe"), folder));
    assert!(runs_inside(Some(r"c:\QA\STATES-COPY\159.0\thoron_updater.exe"), folder));
    assert!(!runs_inside(Some(r"C:\qa\states-copy2\thoron.exe"), folder));
    assert!(!runs_inside(Some(r"C:\qa\states-copy"), folder));
    assert!(!runs_inside(None, folder));
    // the folder's text is a name, never a pattern
    assert!(runs_inside(Some(r"C:\qa\[x]\thoron.exe"), Path::new(r"C:\qa\[x]")));
    assert!(!runs_inside(Some(r"C:\qa\x\thoron.exe"), Path::new(r"C:\qa\[x]")));
}

/// The stand-in reads requests as Python's BaseHTTPRequestHandler does (side by side with the Python one): a HEAD
/// is refused with the headers of a page but no page, a request line it cannot read gets the 400 page, HTTP/2 the
/// 505 page, and a path that starts with "//" is the same path with one.
#[cfg(windows)]
#[test]
fn test_the_server_reads_requests_as_python_s_handler_does() {
    use std::io::{Read, Write};
    use std::net::TcpStream;
    let tmp = Temp::new("states-requests");
    let made = thoron_qa::about_updater_states_check::certificate(tmp.path()).unwrap();
    let server = Server::start(&made.certificate).unwrap();
    server
        .served()
        .files
        .insert("update.json".into(), Body::Bytes(b"{}".to_vec()));
    let ask = |request: &str| -> String {
        let stream = TcpStream::connect(("127.0.0.1", server.port)).unwrap();
        stream
            .set_read_timeout(Some(std::time::Duration::from_secs(10)))
            .unwrap();
        let mut tls = thoron_common::tls::connect(stream, "127.0.0.1", &made.certificate.fingerprint()).unwrap();
        tls.write_all(request.as_bytes()).unwrap();
        let mut reply = Vec::new();
        let _ = tls.read_to_end(&mut reply);
        String::from_utf8_lossy(&reply).into_owned()
    };
    let head = ask(&format!(
        "HEAD /{GH_REPO}/releases/x/update.json HTTP/1.1\r\nHost: g\r\n\r\n"
    ));
    assert!(
        head.starts_with("HTTP/1.1 501 Unsupported method ('HEAD')\r\n"),
        "{head}"
    );
    // the page's headers, as Python sends them, and no page
    assert!(head.ends_with("Content-Length: 357\r\n\r\n"), "{head}");
    let broken = ask("BROKEN\r\n\r\n");
    // a line of one word names no version: the answer is HTTP/0.9's, the page alone
    assert!(
        broken.starts_with("<!DOCTYPE HTML>") && broken.contains("Bad request syntax ('BROKEN')"),
        "{broken}"
    );
    let two = ask(&format!("GET /{GH_REPO}/releases/x/update.json HTTP/2.0\r\n\r\n"));
    // refused before the version is taken: the page alone too
    assert!(
        two.starts_with("<!DOCTYPE HTML>") && two.contains("Invalid HTTP version (2.0)"),
        "{two}"
    );
    let doubled = ask(&format!(
        "GET //{GH_REPO}/releases/x/update.json HTTP/1.1\r\nConnection: close\r\n\r\n"
    ));
    assert!(
        doubled.starts_with("HTTP/1.1 200 OK\r\n") && doubled.ends_with("\r\n\r\n{}"),
        "{doubled}"
    );
}

// ROADMAP P3.26: the page's switch is set as a person sets it, with only the three words.
#[test]
fn the_switch_scripts_name_the_page_s_own_elements() {
    let set = js_set_mode("notify");
    assert!(set.contains("el.id === 'thoronUpdateModeSelect'"));
    assert!(set.contains("s.value = \"notify\";"));
    assert!(set.contains("new Event('change', {bubbles: true})"));
    assert!(js_switch().contains("thoronUpdateModeSelect"));
    assert!(js_press_check_again().contains("el.id === 'checkAgain'"));
    for words in [TELL_ONLY, OFF_NOT_LOOKED, OFF_TOLD, CRITICAL] {
        assert!(pattern(words).is_match(&words.to_uppercase()), "{words}");
    }
}

// ROADMAP P3.29, P3.32: the line under the status is read by its own element, and the new cases' words are found
// as the page writes them.
#[test]
fn the_note_script_names_the_page_s_own_element() {
    assert!(js_note().contains("el.id === 'thoronUpdateNote'"));
    for words in [TAKE_UP, HALTED, BLOCKED, NOTE_VERIFIED, NOTE_OVERDUE] {
        assert!(pattern(words).is_match(&words.to_uppercase()), "{words}");
    }
    assert!(pattern(HALTED).is_match(
        "This version of Thoron is newer than the release Thoron offers now, for example because it was halted after \
         its release, so nothing was installed. The fix or the next release comes through updates."
    ));
    assert!(pattern(NOTE_OVERDUE).is_match(
        "Thoron hasn't been able to verify its update information since December 1, 2026, so it may be missing \
         security fixes."
    ));
}

// ROADMAP P3.29: every copy starts with a take-up record of a share of 0 (installs at once); a case of the wait
// writes 1.
#[test]
fn a_copy_starts_with_a_share_of_nothing_to_wait() {
    let tmp = Temp::new("states-share");
    let base = tmp.path().join("base");
    std::fs::create_dir_all(base.join("Application")).unwrap();
    std::fs::create_dir_all(base.join("User Data")).unwrap();
    std::fs::write(base.join("User Data").join("old"), "x").unwrap();
    let copy = copy_portable(&base, &tmp.path().join("copy")).unwrap();
    let record = copy.join("Application").join("Update").join("take-up");
    assert_eq!(std::fs::read_to_string(&record).unwrap(), "share 0\n");
    assert!(!copy.join("User Data").exists());
    seed_take_up_share(&copy, 1.0).unwrap();
    assert_eq!(std::fs::read_to_string(&record).unwrap(), "share 1\n");
    back_date_last_verified(&copy, 20).unwrap();
    let record = std::fs::read_to_string(copy.join("Application").join("Update").join("last-verified")).unwrap();
    assert!(record.starts_with("verified ") && record.ends_with('\n'), "{record}");
}

// ROADMAP P3.32: a read of update.log finds no path, name or address, and only lines of codes and numbers.
#[test]
fn a_log_with_a_path_a_name_or_an_address_is_found() {
    let copy = Path::new("C:\\copies\\overdue");
    let good = "20261219T101500Z look_started asked=no installed=160.0.8195.4500\n\
                20261219T101500Z failed reason=network_error_105 installed=160.0.8195.4500\n";
    assert!(log_problems(good, copy).is_empty(), "{:?}", log_problems(good, copy));
    assert_eq!(log_problems("", copy), vec!["the log is empty".to_string()]);
    let address = "20261219T101500Z failed reason=https://github.com/x\n";
    let found = log_problems(address, copy);
    assert!(found.iter().any(|p| p == "the log holds an address"), "{found:?}");
    assert!(found.iter().any(|p| p.contains("not codes and numbers")), "{found:?}");
    let path = "20261219T101500Z failed reason=c:\\copies\\overdue\n";
    let found = log_problems(path, copy);
    assert!(found.iter().any(|p| p == "the log holds the copy's path"), "{found:?}");
    assert!(found.iter().any(|p| p == "the log holds a path"), "{found:?}");
}

// The scheduled case finds the app menu's button by its name or the short label of a badge on it, Chromium's
// "Action required" (a global error of low severity) included, and nothing else of the toolbar.
#[test]
fn the_app_menu_button_is_found_by_its_name_or_its_badge() {
    for name in [
        "Customize and control Thoron",
        "Update",
        "Error",
        "Action required",
        "Action Required",
    ] {
        assert!(is_app_menu_button(name), "{name}");
    }
    for name in [
        "Thoron adblock: nothing to block on this page",
        "Tab search",
        "Thoron M-Notifier",
        "You",
        "",
    ] {
        assert!(!is_app_menu_button(name), "{name}");
    }
    assert_eq!(MENU_TRIES, 4);
}
