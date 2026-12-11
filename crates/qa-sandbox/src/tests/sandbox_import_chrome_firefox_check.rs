// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The tests of `thoron-qa-sandbox sandbox-import-chrome-firefox-check`: the Import guide's Chrome and Firefox sections
//! on a clean Windows (ROADMAP D.2): the reading of the results; and the page server handed in, not Python.

use std::path::Path;

use thoron_common::pyjson::{json, Map, Value};
use thoron_qa::sandbox_install_check::Results;

use super::fake_system::FakeSystem;
use super::{merge, object, Temp};
use crate::logon::{self, System};
use crate::sandbox_import_chrome_firefox_check::*;

fn pages() -> Vec<String> {
    MARKS.iter().map(|m| format!("http://127.0.0.1:47640/p/{m}")).collect()
}

fn tabs() -> Vec<Value> {
    pages().iter().map(|u| json!({"navigations": [{"url": u}]})).collect()
}

fn chrome_reading() -> String {
    thoron_qa::py::compact(&json!({"session": {"windows": [{"tabs": tabs()}]}}))
}

fn firefox_reading() -> String {
    thoron_qa::py::compact(&json!({"format": 1, "source": "firefox", "windows": [{"tabs": tabs()}]}))
}

fn good() -> Results {
    let mut chrome_opened = pages();
    chrome_opened.push("chrome://newtab/".into());
    object(json!({"thoron_installed": true, "thoron_profile": true,
        "chrome_installed": true, "chrome_read_exit": 0, "chrome_read": chrome_reading(),
        "chrome_import_exit": 0, "chrome_opened": chrome_opened,
        "firefox_installed": true, "firefox_read_exit": 0, "firefox_read": firefox_reading(),
        "firefox_import_exit": 0, "firefox_opened": pages()}))
}

fn step<'a>(found: &'a Steps, name: &str) -> &'a Vec<String> {
    &found.iter().find(|(s, _)| s == name).unwrap().1
}

use crate::sandbox_import_guide_check::Steps;

#[test]
fn test_a_good_run_passes() {
    let found = problems(&good()).unwrap();
    assert!(found.iter().all(|(_, v)| v.is_empty()), "{found:?}");
}

#[test]
fn test_each_failure_is_named_for_its_browser() {
    let cases = [
        ("chrome", json!({"chrome_opened": [pages()[0].clone()]})),
        ("firefox", json!({"firefox_import_exit": 1})),
    ];
    for (name, change) in cases {
        assert!(
            !step(&problems(&merge(&[&good(), &object(change)])).unwrap(), name).is_empty(),
            "{name}"
        );
    }
    assert!(!step(
        &problems(&merge(&[&good(), &object(json!({"firefox_read": "{}"}))])).unwrap(),
        "firefox"
    )
    .is_empty());
    assert_eq!(
        step(
            &problems(&merge(&[&good(), &object(json!({"chrome_installed": false}))])).unwrap(),
            "chrome"
        ),
        &vec!["chrome was not installed in the Sandbox".to_string()]
    );
    assert!(!step(
        &problems(&merge(&[&good(), &object(json!({"thoron_profile": false}))])).unwrap(),
        "first start"
    )
    .is_empty());
}

#[test]
fn test_both_readings_give_their_addresses() {
    assert_eq!(all_urls(&json!(chrome_reading())).unwrap(), pages());
    assert_eq!(all_urls(&json!(firefox_reading())).unwrap(), pages());
    assert_eq!(all_urls(&json!("not json")).unwrap(), Vec::<String>::new());
}

// --- inside the Sandbox --------------------------------------------------------------------------------------------

const RESULTS: &str = r"C:\ThoronTest\out\results.json";
const CHROME: &str = r"C:\Program Files\Google\Chrome\Application\chrome.exe";
const FIREFOX: &str = r"C:\Program Files\Mozilla Firefox\firefox.exe";

/// The Sandbox with the installer and the programs handed in, and what the installers put on it: Thoron, Chrome,
/// Firefox (with a profile that has no session before the one that has), and what the guide's programs print.
fn sandbox() -> FakeSystem {
    let mut s = FakeSystem::sandbox();
    let local = s.env("LOCALAPPDATA");
    let home = local.trim_end_matches(r"\AppData\Local").to_string();
    s.env.push(("USERPROFILE", home));
    s.put(r"C:\ThoronTest\in\install\thoron_AVX2_mini_installer.exe", b"MZ");
    s.put(&format!(r"{local}\Thoron\Application\thoron.exe"), b"MZ");
    s.put(&format!(r"{local}\Thoron\User Data\Default\Preferences"), b"{}");
    s.put(CHROME, b"MZ");
    s.put(FIREFOX, b"MZ");
    let profiles = format!(r"{}\Mozilla\Firefox\Profiles", s.env("APPDATA"));
    s.put(&format!(r"{profiles}\0aaa.default\times.json"), b"{}");
    s.put(
        &format!(r"{profiles}\abcd.default-release\sessionstore.jsonlz4"),
        b"mozLz40",
    );
    s.window_programs = vec![r"Application\thoron.exe"];
    // by the number of their start: thoron-sessions read and import, thoron-firefox-sessions read and import
    s.printed_by_start = vec![
        (8, chrome_reading().into_bytes(), Vec::new()),
        (9, b"imported\r\n".to_vec(), b"set aside\r\n".to_vec()),
        (11, firefox_reading().into_bytes(), Vec::new()),
        (12, b"imported\r\n".to_vec(), Vec::new()),
    ];
    s.rest = Some(Box::new(|s: &FakeSystem, _: &str| {
        if !s.running("thoron") {
            return Err("Unable to connect to the remote server".into());
        }
        let mut targets: Vec<Value> = pages().iter().map(|u| json!({"type": "page", "url": u})).collect();
        targets.push(json!({"type": "service_worker", "url": "chrome-extension://x/sw.js"}));
        Ok(Value::List(targets))
    }));
    s
}

fn results(s: &FakeSystem) -> Map {
    object(thoron_common::pyjson::loads(s.text(RESULTS).unwrap().trim_start_matches('\u{feff}')).unwrap())
}

/// The steps that matter, in order.
fn steps(s: &FakeSystem) -> Vec<String> {
    let skip = ["sleep ", "Set-Content ", "close ", "resolve "];
    s.done
        .borrow()
        .iter()
        .filter(|line| !skip.iter().any(|start| line.starts_with(start)))
        .cloned()
        .collect()
}

#[test]
fn test_the_browsers_are_installed_and_the_guide_followed() {
    let s = sandbox();
    s.unresolved.set(2);
    assert_eq!(logon(&s, &mut Vec::new()), 0);
    let local = s.env("LOCALAPPDATA");
    let temp = s.env("TEMP");
    let downloads = format!(r"{}\Downloads", s.env("USERPROFILE"));
    let programs = r"C:\ThoronTest\in\programs";
    let server = format!(r"start {programs}\thoron-qa-sandbox-inside.exe serve-pages 47640 -WindowStyle Hidden");
    let page_args = pages().join(" ");
    let thoron = format!(r"start {local}\Thoron\Application\thoron.exe --no-first-run --no-default-browser-check");
    let opens = format!("{thoron} --remote-debugging-port=9336");
    let list = "GET http://127.0.0.1:9336/json/list -TimeoutSec 10";
    let chrome_profile = format!(r#""{local}\Google\Chrome\User Data\Default""#);
    let thoron_profile = format!(r#""{local}\Thoron\User Data\Default""#);
    let ff_profile = format!(r"{}\Mozilla\Firefox\Profiles\abcd.default-release", s.env("APPDATA"));
    let tool = |program: &str, args: &str| {
        format!(
            r"start {programs}\{program} {args} -NoNewWindow > {temp}\tool-out.txt 2> {temp}\tool-err.txt (in {programs})"
        )
    };
    let expected: Vec<String> = vec![
        server.clone(),
        format!("mkdir {downloads}"),
        format!(r"copy C:\ThoronTest\in\install\thoron_AVX2_mini_installer.exe {temp}\installer.exe"),
        format!(r"start {temp}\installer.exe --silent --do-not-launch-chrome"),
        "wait 1 300000".into(),
        format!(r"download {CHROME_MSI_URL} {downloads}\googlechromestandaloneenterprise64.msi"),
        format!(r#"start msiexec.exe /i "{downloads}\googlechromestandaloneenterprise64.msi" /qn /norestart"#),
        "wait 2 900000".into(),
        format!("start {CHROME} --no-first-run --no-default-browser-check {page_args}"),
        "kill chrome".into(),
        format!(r"download {FIREFOX_URL} {downloads}\FirefoxSetup.exe"),
        format!(r"start {downloads}\FirefoxSetup.exe /S"),
        "wait 4 900000".into(),
        format!("start {FIREFOX} {page_args}"),
        "kill firefox".into(),
        "kill 0".into(),
        server,
        thoron,
        "kill thoron".into(),
        tool("thoron-sessions.exe", &format!("read --profile {chrome_profile}")),
        "wait 8 300000".into(),
        tool(
            "thoron-sessions.exe",
            &format!("import --from {chrome_profile} --to {thoron_profile} --set-aside --restore-on-next-start"),
        ),
        "wait 9 300000".into(),
        opens.clone(),
        list.into(),
        "kill thoron".into(),
        tool(
            "thoron-firefox-sessions.exe",
            &format!(r#"read --file "{ff_profile}\sessionstore.jsonlz4""#),
        ),
        "wait 11 300000".into(),
        tool(
            "thoron-firefox-sessions.exe",
            &format!(r#"import --from "{ff_profile}" --to {thoron_profile} --set-aside --restore-on-next-start"#),
        ),
        "wait 12 300000".into(),
        opens,
        list.into(),
        "kill thoron".into(),
        "kill 6".into(),
        "shutdown.exe /s /t 0".into(),
    ];
    assert_eq!(steps(&s), expected);
    // the network was waited for: two names that did not resolve, then one that did
    let resolved = s.done.borrow().iter().filter(|l| *l == "resolve dl.google.com").count();
    assert_eq!(resolved, 3);
    let found = results(&s);
    let keys: Vec<String> = found.keys().map(|k| k.to_string_lossy()).collect();
    assert_eq!(
        keys,
        [
            "reached",
            "thoron_installed",
            "chrome_installed",
            "chrome_left_running",
            "firefox_installed",
            "firefox_left_running",
            "thoron_left_running",
            "thoron_profile",
            "chrome_read_exit",
            "chrome_read",
            "chrome_import_exit",
            "chrome_import",
            "chrome_opened",
            "firefox_session_found",
            "firefox_read_exit",
            "firefox_read",
            "firefox_import_exit",
            "firefox_import",
            "firefox_opened",
            "done"
        ]
    );
    assert_eq!(found["reached"], json!("firefox tabs"));
    assert_eq!(found["chrome_import"], json!("imported\r\nset aside\r\n"));
    assert_eq!(found["chrome_opened"], json!(pages()));
    assert_eq!(found["firefox_read"], json!(firefox_reading()));
    // and the check finds nothing wrong
    let issues = problems(&found).unwrap();
    assert!(issues.iter().all(|(_, v)| v.is_empty()), "{issues:?}");
}

#[test]
fn test_browsers_that_did_not_install_are_skipped_and_written_down() {
    let s = sandbox();
    s.files
        .borrow_mut()
        .retain(|path, _| path != CHROME && path != FIREFOX && !path.contains("Mozilla"));
    assert_eq!(logon(&s, &mut Vec::new()), 0);
    let found = results(&s);
    assert_eq!(found["chrome_installed"], json!(false));
    assert_eq!(found["firefox_installed"], json!(false));
    assert_eq!(found["firefox_session_found"], json!(false));
    assert!(!found.contains_key("chrome_left_running"));
    assert!(!found.contains_key("firefox_read"));
    let done = s.done.borrow();
    assert!(!done.iter().any(|l| l.starts_with(&format!("start {CHROME}"))));
    assert!(!done.iter().any(|l| l.contains("thoron-firefox-sessions")));
}

#[test]
fn test_a_tool_that_hangs_is_ended_and_written_down_as_timeout() {
    let mut s = sandbox();
    s.hanging = vec![r"C:\ThoronTest\in\programs\thoron-sessions.exe".into()];
    assert_eq!(logon(&s, &mut Vec::new()), 0);
    let found = results(&s);
    assert_eq!(found["chrome_read_exit"], json!("timeout"));
    assert_eq!(found["chrome_read"], json!(""));
    assert_eq!(found["chrome_import"], json!(""));
    assert!(s.done.borrow().iter().any(|l| l == "kill 8"));
}

#[test]
fn test_what_throws_ends_the_steps_with_its_words() {
    // the download of Chrome's installer
    let mut s = sandbox();
    s.download_errors = vec![("dl.google.com", "the download failed".into())];
    assert_eq!(logon(&s, &mut Vec::new()), 0);
    let found = results(&s);
    assert_eq!(found["error"], json!("the download failed"));
    assert_eq!(found["reached"], json!("chrome"));
    assert_eq!(found["done"], json!(true));
    assert_eq!(s.done.borrow().last().unwrap(), "shutdown.exe /s /t 0");

    // the page server does not start: nothing is reached
    let mut s = sandbox();
    s.not_starting = vec![r"C:\ThoronTest\in\programs\thoron-qa-sandbox-inside.exe".into()];
    assert_eq!(logon(&s, &mut Vec::new()), 0);
    let found = results(&s);
    assert!(!found.contains_key("reached"));
    assert!(found["error"]
        .as_str()
        .unwrap()
        .starts_with("This command cannot be run due to the error: "));

    // no installer in `in`
    let s = sandbox();
    s.files
        .borrow_mut()
        .remove(r"C:\ThoronTest\in\install\thoron_AVX2_mini_installer.exe");
    assert_eq!(logon(&s, &mut Vec::new()), 0);
    assert_eq!(results(&s)["error"], json!(logon::NULL_PATH));
}

#[test]
fn test_outside_the_sandbox_it_stops_at_once() {
    let s = FakeSystem::elsewhere();
    let mut out = Vec::new();
    assert_eq!(logon(&s, &mut out), 2);
    assert!(s.done.borrow().is_empty());
}

#[test]
fn test_the_sandbox_starts_the_steps_at_logon_with_the_program_from_tools() {
    let wsb = crate::sandbox_import_chrome_firefox_check::wsb(Path::new("work"));
    assert!(
        wsb.contains(
            r"<Command>C:\ThoronTest\in\tools\thoron-qa-sandbox-inside.exe import-chrome-firefox-logon</Command>"
        ),
        "{wsb}"
    );
    assert!(crate::inside_commands().iter().any(|(name, _)| *name == LOGON));
    assert!(PROGRAMS.contains(&"thoron-qa-sandbox-inside.exe"));
    // a --tools without the programs is refused before anything is made
    let temp = Temp::new("chrome-firefox-tools");
    let work = temp.path().join("work");
    let argv: Vec<String> = [
        "--installer",
        "i.exe",
        "--tools",
        temp.path().to_str().unwrap(),
        "--work",
        work.to_str().unwrap(),
    ]
    .map(String::from)
    .to_vec();
    let (mut out, mut err) = (Vec::new(), Vec::new());
    assert_ne!(main(&argv, &mut out, &mut err), 0);
    assert!(String::from_utf8(err).unwrap().contains("lacks thoron-sessions.exe"));
    assert!(!work.exists());
}

#[test]
fn test_what_the_steps_say() {
    let found = problems(&merge(&[
        &good(),
        &object(
            json!({"firefox_read_exit": "timeout", "firefox_import_exit": 2, "firefox_import": "refused",
            "chrome_opened": "x"}),
        ),
    ]))
    .unwrap();
    assert_eq!(
        step(&found, "firefox"),
        &vec![
            "read: exit 'timeout', the pages are not both listed".to_string(),
            "import: exit 2: refused".to_string(),
        ]
    );
    assert_eq!(
        step(&found, "chrome"),
        &vec!["Thoron's next start did not open both pages: x".to_string()]
    );
}

/// Readings of another shape end `all_urls` as Python 3.12 ended it (its answers recorded).
#[test]
fn all_urls_of_readings_of_another_shape_ends_as_python_ended() {
    let read = |reading: Value| all_urls(&reading).map_err(|e| e.line());
    assert_eq!(
        read(json!(5)),
        Err("TypeError: the JSON object must be str, bytes or bytearray, not int".to_string())
    );
    assert_eq!(
        read(json!("{\"session\": 5}")),
        Err("AttributeError: 'int' object has no attribute 'get'".to_string())
    );
    assert_eq!(
        read(json!("[1]")),
        Err("AttributeError: 'list' object has no attribute 'get'".to_string())
    );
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
        Ok(vec!["a".to_string()])
    );
    assert_eq!(
        read(json!("\"x\"")),
        Err("AttributeError: 'str' object has no attribute 'get'".to_string())
    );
}
