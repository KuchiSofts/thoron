// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The tests of the other checks' shared parts, under the names of their Python tests: the updater's
//! (`thoron-qa-mail about-updater-states-check`), the Sandbox checks' (`thoron-qa-sandbox
//! sandbox-vivaldi-opera-check`), the Linux checks' (`thoron-qa-linux linux-keyring-check` and
//! `linux-settings-import-check`), the session pages' (`thoron-qa-portable session-import-check`), the portable
//! copy's (`thoron-qa-portable portable-passphrase-check`) and the online benchmark's (`thoron-qa-browser
//! online-bench`); and what this crate's ports do beyond them.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::path::Path;
use std::time::Duration;

use thoron_common::pyjson::{json, Value};
use thoron_common::sqlite::{self, Connection};

use crate::about_updater_check::READ_STATUS;
use crate::about_updater_states_check::*;
use crate::error::Error;
use crate::http;
use crate::linux_keyring_check::{self as keyring, KDE_SCRIPT, KDE_SESSION};
use crate::linux_settings_import_check::{self as settings_import, FIXED_PASSWORD, V10_KEY};
use crate::online_bench::KEEP_RENDERING;
use crate::portable_passphrase_check::{CookieServer, KEY_FILE, PAGE_URL, PASSPHRASE};
use crate::sandbox_vivaldi_opera_check::{tab_urls, wsb};
use crate::session_golden::{name_re, page, PageServer, TITLE};

#[test]
fn test_versions_are_counted_up_in_the_last_part() {
    assert_eq!(bump("158.0.8127.6500", 1).unwrap(), "158.0.8127.6501");
    assert_eq!(bump("158.0.8127.6599", 2).unwrap(), "158.0.8127.6601");
    assert!(matches!(bump("158.0.8127", 1), Err(Error::Index(_))));
    assert!(matches!(bump("158.0.8127.x", 1), Err(Error::Value(_))));
}

#[test]
fn test_every_case_has_a_line_to_look_for() {
    // the cases themselves move with the check
    assert!(updating().is_match("Updating Thoron (42%)"));
    assert_eq!(&updating().captures("Updating Thoron (42 %)").unwrap()[1], "42");
    assert!(relaunch().is_match("Nearly up to date! Relaunch Thoron to finish updating."));
    assert!(checking().is_match("Checking for updates"));
    assert!(checking().is_match("CHECK\u{130}NG"));
    assert!(!checking().is_match("Thoron is up to date"));
    assert!(up_to_date("Thoron is up to date"));
    assert!(!up_to_date("Nearly up to date! Relaunch Thoron to finish updating."));
    for (name, says) in [
        ("Update", true),
        ("Thoron (Update is available)", true),
        ("Updates not verified", false),
        ("Thoron", false),
    ] {
        assert_eq!(says_update(name), says, "{name}");
    }
}

#[test]
fn test_the_test_key_and_a_package_s_entry() {
    // hashlib.sha256(b"thoron-update test vectors: a key for tests only, never a release key").digest()
    assert_eq!(
        thoron_common::sha256::hex(&test_key()),
        "90f77ec780a866a7f978a74bd64e9ef374a08834c381e48b9fa7f0634836c0bd"
    );
    let tmp = super::Temp::new("updater-entry");
    let package = tmp.path().join("thoron-158.0.8127.6501-win-x64-avx2-portable.zip");
    std::fs::write(&package, b"package").unwrap();
    // as mf.file_entry() writes it, the url as test_manifests_verify_with_the_test_key_and_not_with_the_other
    // reads it back
    assert_eq!(
        crate::py::dumps(&entry(&package, "v0.1.2").unwrap()),
        "{\"url\": \"https://github.com/KuchiSofts/thoron/releases/download/v0.1.2/\
         thoron-158.0.8127.6501-win-x64-avx2-portable.zip\", \"size\": 7, \
         \"sha256\": \"bc4a71180870f7945155fbb02f4b0a2e3faa2a62d6d31b7039013055ed19869a\"}"
    );
    assert_eq!(GH_REPO, "KuchiSofts/thoron");
    assert_eq!((VARIANT, THORON_VERSION), ("win-x64-avx2", "0.1.1"));
}

#[test]
fn test_the_about_page_s_line_is_read_as_json() {
    assert!(READ_STATUS.starts_with("\n(() => {"));
    assert!(READ_STATUS.contains("el.id === 'updateStatusMessage'"));
    assert!(READ_STATUS.contains(
        "return JSON.stringify({found: true, shown, text: (line.innerText || '').trim().slice(0, 300), based});"
    ));
}

fn reading(urls: &[&str]) -> String {
    let tabs: Vec<_> = urls.iter().map(|u| json!({"navigations": [{"url": u}]})).collect();
    crate::py::dumps(&json!({"session": {"windows": [{"tabs": tabs}]}}))
}

#[test]
fn test_tab_urls() {
    assert_eq!(tab_urls(&json!(reading(&["a", "b"]))).unwrap(), ["a", "b"]);
    assert!(tab_urls(&json!("{}")).unwrap().is_empty());
    assert!(tab_urls(&json!("x")).unwrap().is_empty());
}

/// Readings of another shape end `tab_urls` as Python 3.12 ended it (its answers recorded).
#[test]
fn tab_urls_of_readings_of_another_shape_ends_as_python_ended() {
    let read = |reading: Value| tab_urls(&reading).map_err(|e| e.line());
    assert_eq!(
        read(json!(5)),
        Err("TypeError: the JSON object must be str, bytes or bytearray, not int".to_string())
    );
    assert_eq!(
        read(json!("{\"session\": 5}")),
        Err("AttributeError: 'int' object has no attribute 'get'".to_string())
    );
    assert_eq!(read(json!("[1]")), Ok(vec![]));
    assert_eq!(
        read(json!("{\"session\": {\"windows\": 5}}")),
        Err("TypeError: 'int' object is not iterable".to_string())
    );
    assert_eq!(
        read(json!("{\"session\": {\"windows\": [5]}}")),
        Err("AttributeError: 'int' object has no attribute 'get'".to_string())
    );
    assert_eq!(
        read(json!(
            "{\"session\": {\"windows\": [{\"tabs\": [{\"navigations\": [{\"url\": 5}]}]}]}}"
        )),
        Ok(vec!["5".to_string()])
    );
    assert_eq!(
        read(json!(
            "{\"windows\": [{\"tabs\": [{\"entries\": [{\"url\": \"a\"}]}]}]}"
        )),
        Ok(vec![])
    );
    assert_eq!(read(json!("\"x\"")), Ok(vec![]));
}

#[test]
fn test_the_sandbox_has_its_network_on() {
    let config = wsb(Path::new("w&x"), "a-logon & more");
    assert!(config.contains("<Networking>Enable</Networking><MemoryInMB>6144</MemoryInMB>"));
    assert!(config.contains(&format!(
        "<HostFolder>{}</HostFolder>",
        Path::new("w&x").join("in").display().to_string().replace('&', "&amp;")
    )));
    assert!(config.contains("<SandboxFolder>C:\\ThoronTest\\out</SandboxFolder><ReadOnly>false</ReadOnly>"));
    assert!(config.ends_with("<Command>a-logon &amp; more</Command></LogonCommand></Configuration>"));
}

#[test]
fn test_the_desktop_store_gives_no_switch() {
    assert!(KDE_SESSION.contains("--store desktop"));
    assert!(KDE_SESSION.contains("pamOpen"));
    assert!(KDE_SESSION.contains("Prompt on Open=false"));
    let args = keyring::browser_command("thoron", Path::new("p"), "desktop");
    assert!(!args.iter().any(|a| a.starts_with("--password-store")));
    let args = keyring::browser_command("thoron", Path::new("p"), "gnome-libsecret");
    assert!(args.contains(&"--password-store=gnome-libsecret".to_string()));
    assert_eq!(args.last().unwrap(), "about:blank");
}

#[test]
fn test_the_kde_session_runs_the_check_it_is_given() {
    assert!(KDE_SCRIPT.contains("CHECK=\"${5:-linux-keyring-check}\""));
    assert!(KDE_SESSION.contains("\"$TOOLS/thoron-qa-linux\" \"$CHECK\" probe"));
    // this probe writes a "v10" value with it
    assert!(KDE_SCRIPT.contains("openssl"));
}

#[test]
fn test_the_password_page_s_answers() {
    let entry = keyring::SavedPassword {
        url: "https://example.org",
        username: "u\"1",
        password: "p\u{e9}",
    };
    assert_eq!(
        keyring::add_expression(&entry),
        "chrome.passwordsPrivate.addPassword({url: \"https://example.org\", username: \"u\\\"1\", \
         password: \"p\\u00e9\", note: '', useAccountStore: false}).then(() => 'added', e => 'failed: ' + e)"
    );
    assert_eq!(keyring::readable_of(&json!("{\"a\": \"b\"}")), json!({"a": "b"}));
    assert_eq!(keyring::readable_of(&json!(null)), json!({"error": "None"}));
    assert_eq!(keyring::readable_of(&json!("not json")), json!({"error": "not json"}));
    assert_eq!(
        keyring::evaluated(&json!({"result": {"type": "string", "value": "added"}})).unwrap(),
        json!("added")
    );
    assert_eq!(
        keyring::evaluated(&json!({"result": {"type": "object"}, "exceptionDetails": {"text": "x"}})).unwrap(),
        json!({"text": "x"})
    );
    assert_eq!(
        keyring::evaluated(&json!({"result": {"type": "undefined"}})).unwrap(),
        json!(null)
    );
    // a reply of another shape: Python's error (recorded from Python 3.12)
    assert_eq!(
        keyring::evaluated(&json!({"result": [1]})).map_err(|e| e.line()),
        Err("AttributeError: 'list' object has no attribute 'get'".to_string())
    );
    assert_eq!(
        keyring::evaluated(&json!({"result": null})).map_err(|e| e.line()),
        Err("AttributeError: 'NoneType' object has no attribute 'get'".to_string())
    );
    assert_eq!(keyring::evaluated(&json!({"exceptionDetails": 5})).unwrap(), json!(5));
}

#[test]
fn test_a_second_password_is_a_copy_of_the_first_row() {
    let tmp = super::Temp::new("fixed-password");
    std::fs::create_dir_all(tmp.path().join("Default")).unwrap();
    let path = tmp.path().join("Default").join("Login Data");
    {
        let db = Connection::open(&path, false).unwrap();
        db.execute(
            "CREATE TABLE logins (id INTEGER PRIMARY KEY, origin_url TEXT, action_url TEXT, signon_realm TEXT, \
             username_value TEXT, password_value BLOB, date_created INTEGER); \
             INSERT INTO logins VALUES (7, 'https://example.org/', '', 'https://example.org/', 'first', x'763131aa', \
             13350000000000000);",
        )
        .unwrap();
    }
    settings_import::add_fixed_password_with(tmp.path(), &|| Ok(b"v10\x01\x02".to_vec())).unwrap();
    let db = Connection::open(&path, true).unwrap();
    let rows = db
        .rows(
            "SELECT origin_url, action_url, signon_realm, username_value, password_value, date_created \
             FROM logins ORDER BY id",
            &[],
        )
        .unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!(
        rows[1],
        vec![
            sqlite::Value::Text(FIXED_PASSWORD.url.into()),
            sqlite::Value::Text(FIXED_PASSWORD.url.into()),
            sqlite::Value::Text("https://example.net/".into()),
            sqlite::Value::Text(FIXED_PASSWORD.username.into()),
            sqlite::Value::Blob(b"v10\x01\x02".to_vec()),
            sqlite::Value::Integer(13350000000000000),
        ]
    );
    assert_eq!(V10_KEY.len(), 32);
}

#[test]
fn test_the_page_server_names_each_page() {
    let text = String::from_utf8(page("work-a1")).unwrap();
    assert!(text.contains("<title>Thoron session test work-a1</title>"));
    assert!(name_re().is_match("/p/work-a1") && !name_re().is_match("/p/../x"));
    assert_eq!(TITLE, "Thoron session test ");
}

// from qa-portable, which had a copy of the page server
#[test]
fn test_the_page_server_serves_the_pages() {
    let server = PageServer::start(0).unwrap();
    let reply = http::fetch("GET", &format!("{}work-a1", server.base), None, &[], 10.0).unwrap();
    assert_eq!((reply.status, reply.body.clone()), (200, page("work-a1")));
    assert_eq!(reply.header("Cache-Control"), Some("no-store"));
    let missing = http::fetch("GET", &format!("{}../x", server.base), None, &[], 10.0).unwrap();
    assert_eq!((missing.status, missing.body), (404, b"not found".to_vec()));
    drop(server);
}

#[test]
fn test_the_page_server_keeps_its_connection_for_the_next_page() {
    let server = PageServer::start(0).unwrap();
    assert_eq!(server.base, format!("http://127.0.0.1:{}/p/", server.port));
    let stream = TcpStream::connect(("127.0.0.1", server.port)).unwrap();
    stream.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    let mut writer = stream.try_clone().unwrap();
    let mut reader = BufReader::new(stream);
    // two pages over one connection (HTTP/1.1), then a missing one that closes it
    for (path, status, body) in [
        ("/p/a1", "HTTP/1.1 200 OK", page("a1")),
        ("/p/b-2", "HTTP/1.1 200 OK", page("b-2")),
        ("/x", "HTTP/1.1 404 Not Found", b"not found".to_vec()),
    ] {
        let close = if path == "/x" { "Connection: close\r\n" } else { "" };
        write!(writer, "GET {path} HTTP/1.1\r\nHost: 127.0.0.1\r\n{close}\r\n").unwrap();
        let mut line = String::new();
        reader.read_line(&mut line).unwrap();
        assert_eq!(line.trim_end(), status);
        let mut length = 0;
        loop {
            line.clear();
            reader.read_line(&mut line).unwrap();
            if line.trim().is_empty() {
                break;
            }
            if let Some(n) = line.strip_prefix("Content-Length: ") {
                length = n.trim().parse().unwrap();
            }
        }
        let mut got = vec![0u8; length];
        reader.read_exact(&mut got).unwrap();
        assert_eq!(got, body);
    }
    let mut rest = Vec::new();
    reader.read_to_end(&mut rest).unwrap();
    assert!(rest.is_empty());
}

#[test]
fn test_sets_and_shows_the_cookie() {
    let mut server = CookieServer::start().unwrap();
    assert_eq!(server.value.len(), 24);
    assert!(server
        .value
        .bytes()
        .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase()));
    let reply = http::fetch("GET", &server.url("/set"), None, &[], 10.0).unwrap();
    assert!(reply
        .header("Set-Cookie")
        .unwrap()
        .contains(&format!("thoronportable={}", server.value)));
    let reply = http::fetch("GET", &server.url("/get"), None, &[("Cookie", "a=b")], 10.0).unwrap();
    assert_eq!(reply.body, b"a=b");
    server.close();
}

#[test]
fn test_the_portable_page_and_its_key() {
    assert_eq!(PAGE_URL, "chrome://thoron-portable/");
    assert_eq!(KEY_FILE, "Thoron Portable Key");
    assert_eq!(PASSPHRASE.split(' ').count(), 4);
}

#[test]
fn test_a_covered_window_is_not_slowed_down() {
    assert!(KEEP_RENDERING.contains(&"--disable-backgrounding-occluded-windows"));
    assert!(KEEP_RENDERING.contains(&"--disable-renderer-backgrounding"));
}

#[cfg(windows)]
#[test]
fn test_the_buttons_on_one_line_are_told_apart_by_where_they_are() {
    use crate::adblock_icon_check::{row, ICON};
    use crate::win::Button;
    let button = |name: &str, x: i64, y: i64, h: i64| Button {
        name: name.into(),
        x,
        y,
        w: 24,
        h,
    };
    let toolbar = button("Thoron adblock: 0 blocked on this page", -3269, 10, 28);
    assert!(toolbar.name.starts_with(ICON));
    let buttons = vec![
        button("menu", -3200, 12, 24),
        toolbar.clone(),
        button("back", -3400, 15, 28),
        button("low", -3350, 17, 28),
        button("tab", -3300, 60, 28),
        button("star", -3380, 4, 28),
    ];
    let names: Vec<String> = row(&buttons, &toolbar).into_iter().map(|b| b.name).collect();
    assert_eq!(names, ["back", "star", toolbar.name.as_str(), "menu"]);
}

// the removal every update check shares (THREAT_MODEL U7)

#[test]
fn test_what_the_key_signed_is_removed_from_each_folder_of_a_run() {
    let tmp = super::Temp::new("forget-signed");
    let run = tmp.path().join("run");
    let folders = ["in/www", "in/halt/1", "out/www"];
    let names = |folder: &str| -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(run.join(folder))
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    };
    for folder in folders {
        std::fs::create_dir_all(run.join(folder)).unwrap();
        for name in ["update.json", "update.json.sig", "kept.zip"] {
            std::fs::write(run.join(folder).join(name), "x").unwrap();
        }
    }
    assert_eq!(SIGNED_FILES, ["update.json", "update.json.sig"]);
    assert_eq!(forget_signed(&run, &folders), Vec::<String>::new());
    for folder in folders {
        assert_eq!(names(folder), ["kept.zip"], "{folder}");
    }
    // nothing there is no problem: a run that stopped before it signed, a folder that was never made
    assert_eq!(forget_signed(&run, &folders), Vec::<String>::new());
    assert_eq!(forget_signed(&run, &["never/made"]), Vec::<String>::new());
    assert_eq!(
        forget_signed(&tmp.path().join("no such run"), &folders),
        Vec::<String>::new()
    );
    // a folder that is not named is left alone
    std::fs::create_dir_all(run.join("elsewhere")).unwrap();
    std::fs::write(run.join("elsewhere/update.json"), "x").unwrap();
    assert_eq!(forget_signed(&run, &folders), Vec::<String>::new());
    assert!(run.join("elsewhere/update.json").is_file());
    // a file that cannot be removed is said by its name, from the run's folder, and the others go all the same: a
    // folder is in the manifest's place here, and its signature and another folder's manifest are removed
    std::fs::create_dir_all(run.join("in/www/update.json")).unwrap();
    std::fs::write(run.join("in/www/update.json/held"), "x").unwrap();
    std::fs::write(run.join("in/www/update.json.sig"), "x").unwrap();
    std::fs::write(run.join("out/www/update.json"), "x").unwrap();
    let left = forget_signed(&run, &folders);
    assert_eq!(left.len(), 1, "{left:?}");
    let said = "in/www/update.json, which the key signed for this run, could not be removed from the run's folder (";
    assert!(left[0].starts_with(said), "{left:?}");
    assert!(left[0].ends_with("): delete it by hand"), "{left:?}");
    assert!(!run.join("in/www/update.json.sig").exists());
    assert!(!run.join("out/www/update.json").exists());
}

// from qa-sandbox, which had a copy of signed() (it now uses signed_packages)

#[test]
fn test_signed_makes_a_manifest_its_key_signs() {
    use thoron_common::pyjson::Value as Manifest;
    let packages = Manifest::map([(
        VARIANT,
        Manifest::map([(
            "installed",
            Manifest::map([(
                "full",
                Manifest::map([
                    (
                        "url",
                        Manifest::from("https://github.com/KuchiSofts/thoron/releases/download/v0.1.1/a.exe"),
                    ),
                    ("size", Manifest::from(3)),
                    (
                        "sha256",
                        Manifest::from(thoron_common::sha256::hex(&thoron_common::sha256::digest(b"abc"))),
                    ),
                ]),
            )]),
        )]),
    )]);
    let (raw, sig) = signed_packages("159.0.8154.3400", packages, None, &test_key(), THORON_VERSION).unwrap();
    assert!(thoron_update_manifest::signature_holds(
        &raw,
        &sig,
        &thoron_update_manifest::public_key_of(&test_key())
    ));
    let data = crate::py::loads_bytes(&raw).unwrap();
    assert_eq!(data["channel"], json!("stable"));
    assert_eq!(data["version"], json!("159.0.8154.3400"));
    assert_eq!(data["min_updater_version"], json!("159.0.8154.3400")); // the version itself when not given
    assert_eq!(data["thoron_version"], json!("0.1.1"));
    assert_eq!(data["critical"], json!(false));
}

// ROADMAP P3.32: the names a log may not hold are the ones given (the Sandbox's own account and computer, read
// there), each as a whole word of the log; what was found is named, never quoted.
#[test]
fn a_log_holding_the_names_given_is_found_as_words_only() {
    let log = "20261220T101500Z failed reason=network_error_105 installed=160.0.8195.4501\n";
    assert!(log_problems_of(log, r"C:\copies\Thoron", "Someone", "PC-1").is_empty());
    let named = "20261220T101500Z failed reason=someone installed=1\n20261220T101501Z pc reason=x\n";
    assert_eq!(
        log_problems_of(named, r"C:\copy", "Someone", "PC"),
        ["the log holds the user's name", "the log holds the computer's name"]
    );
    // a name that is only a part of a word, and an empty name, are not found
    assert!(log_problems_of("20261220T101500Z failed reason=someones\n", r"C:\copy", "Someone", "").is_empty());
}
