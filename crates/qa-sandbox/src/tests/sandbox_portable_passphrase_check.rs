// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The tests of `thoron-qa-sandbox sandbox-portable-passphrase-check`: the parts of the check that need no Sandbox.

use std::fs;
use std::path::Path;

use thoron_common::powershell::{self, Ps};
use thoron_common::pyjson::{json, Value};

use super::fake_system::FakeSystem;
use super::Temp;
use crate::logon;
use crate::sandbox_portable_passphrase_check::*;

fn write(folder: &Path, name: &str, data: Value) {
    fs::write(folder.join(name), thoron_qa::py::dumps(&data)).unwrap();
}

#[test]
fn test_kept_settings_pass() {
    let tmp = Temp::new("kept");
    let out = tmp.path();
    write(out, "Preferences.json", json!({"session": {"restore_on_startup": 4}}));
    write(
        out,
        "Secure-Preferences.json",
        json!({"homepage": HOME, "session": {"startup_urls": STARTUP}}),
    );
    assert_eq!(settings_problems(out).unwrap(), Vec::<String>::new());
}

#[test]
fn test_a_reset_is_found() {
    let tmp = Temp::new("reset");
    let out = tmp.path();
    write(
        out,
        "Preferences.json",
        json!({"prefs": {"preference_reset_time": "13400000000000000"}}),
    );
    write(out, "Secure-Preferences.json", json!({"session": {"startup_urls": []}}));
    let found = settings_problems(out).unwrap();
    assert_eq!(found.len(), 3, "{found:?}");
}

/// Settings files of another shape end the check as Python 3.12 ended it (its words recorded).
#[test]
fn test_settings_of_another_shape_end_as_python_ended() {
    let ended = |prefs: Value| {
        let tmp = Temp::new("shape");
        write(tmp.path(), "Preferences.json", prefs);
        settings_problems(tmp.path()).map_err(|e| e.line())
    };
    assert_eq!(
        ended(json!([])),
        Err("AttributeError: 'list' object has no attribute 'items'".into())
    );
    assert_eq!(
        ended(json!({"homepage": HOME, "session": "x"})),
        Err("AttributeError: 'str' object has no attribute 'get'".into())
    );
    assert_eq!(
        ended(json!({"homepage": HOME, "session": "", "prefs": null})).map(|f| f.len()),
        Ok(1)
    );
}

#[test]
fn test_nothing_saved_is_a_problem() {
    let tmp = Temp::new("nothing");
    assert_eq!(settings_problems(tmp.path()).unwrap().len(), 1);
}

#[test]
fn test_a_moved_copy_asks_once_when_its_lock_was_removed_and_never_otherwise() {
    let found = |values: [bool; 4]| {
        let names = [
            "never_first_asked",
            "never_first_started",
            "never_second_asked",
            "never_second_started",
        ];
        let mut map = thoron_common::pyjson::Map::new();
        for (name, value) in names.iter().zip(values) {
            map.insert((*name).into(), json!(value));
        }
        map
    };
    let asked_once = found([true, true, false, true]);
    assert_eq!(moved_problems(&asked_once, "never", true), Vec::<String>::new());
    assert_eq!(moved_problems(&asked_once, "never", false).len(), 1);
    let quiet = found([false, true, false, true]);
    assert_eq!(moved_problems(&quiet, "never", false), Vec::<String>::new());
    assert_eq!(moved_problems(&quiet, "never", true).len(), 1);
    // asked again, and a browser that never came
    assert_eq!(
        moved_problems(&found([true, true, true, false]), "never", true).len(),
        2
    );
    // a Sandbox that did not get that far
    assert_eq!(moved_problems(&asked_once, "removed", true).len(), 4);
}

// --- inside the Sandbox --------------------------------------------------------------------------------------------

const SANDBOX_HOME: &str = r"C:\Users\WDAGUtilityAccount"; // privacy-check: allow (the Sandbox's account)
const RESULTS: &str = r"C:\ThoronTest\out\results.json";
const COOKIE: &str = r"C:\ThoronTest\out\cookie.txt";

fn copy() -> String {
    format!(r"{SANDBOX_HOME}\Documents\ThoronPortable")
}

fn port_file() -> String {
    format!(r"{}\User Data\DevToolsActivePort", copy())
}

/// A Sandbox with the locked copy and expect.json in `in`: the copy asks for its passphrase, writes its port file
/// once unlocked and sends its cookie to the page; `change` changes it before the logon runs.
fn logged_on(make: &dyn Fn() -> FakeSystem, change: impl FnOnce(&mut FakeSystem)) -> (FakeSystem, u8, String) {
    let mut system = make();
    let input = r"C:\ThoronTest\in";
    system.put(
        &format!(r"{input}\expect.json"),
        br#"{"passphrase": "correct horse", "port": 8123}"#,
    );
    let portable = format!(r"{input}\ThoronPortable");
    system.put(&format!(r"{portable}\Thoron.exe"), b"MZ");
    system.put(
        &format!(r"{portable}\User Data\DevToolsActivePort"),
        b"9999\n/devtools/browser/old\n",
    );
    system.put(
        &format!(r"{portable}\User Data\Default\Preferences"),
        b"{\"homepage\": 1}",
    );
    system.put(&format!(r"{portable}\User Data\Default\Secure Preferences"), b"{}");
    // the fake's launcher (Thoron.exe) opens a browser window: two processes of the browser
    system.dialogs = std::cell::RefCell::new(vec![(4001, 77)]);
    system.on_press = vec![(port_file(), b"51234\r\n/devtools/browser/new\r\n".to_vec())];
    system.cookie_sent = Some("thoronportable=abc; other=1");
    change(&mut system);
    let mut out = Vec::new();
    let code = logon(&system, &mut out);
    (system, code, String::from_utf8(out).unwrap())
}

fn ps_of(value: &Value) -> Ps {
    match value {
        Value::Bool(b) => Ps::Bool(*b),
        Value::Str(s) => Ps::Str(s.to_string_lossy()),
        Value::Map(map) => Ps::Ordered(map.iter().map(|(k, v)| (k.to_string_lossy(), ps_of(v))).collect()),
        other => panic!("not written by the logon: {other:?}"),
    }
}

/// out\results.json as the logon left it, checked to be what ConvertTo-Json -Depth 5 wrote for it.
fn results(system: &FakeSystem) -> Ps {
    let text = system.text(RESULTS).expect("results.json");
    let text = text.strip_prefix('\u{feff}').expect("a BOM first");
    let text = text.strip_suffix("\r\n").expect("a CRLF last");
    let ps = ps_of(&thoron_common::pyjson::loads(text).unwrap());
    assert_eq!(powershell::convert_to_json(&ps, 5), text);
    ps
}

#[test]
fn test_the_logon_unlocks_the_copy_and_records_what_the_new_pc_sent() {
    let (system, code, out) = logged_on(&FakeSystem::sandbox, |_| {});
    assert_eq!((code, out.as_str()), (0, ""));
    assert_eq!(
        results(&system),
        Ps::ordered([
            ("reached", Ps::from("settings")),
            ("asked", Ps::Bool(true)),
            ("started", Ps::Bool(true)),
            ("cookie", Ps::from("thoronportable=abc; other=1")),
            ("done", Ps::Bool(true)),
        ])
    );
    let steps = system.done.borrow().clone();
    let copy = copy();
    let expected = [
        format!(r"copy C:\ThoronTest\in\ThoronPortable {copy} -Recurse"),
        format!(r"Remove-Item {}", port_file()),
        format!(r"listen 8123 {COOKIE}"),
        "sleep 3000".into(),
        format!(
            r"start {copy}\Thoron.exe {}",
            "--headless=new --no-first-run --no-default-browser-check --remote-debugging-address=127.0.0.1 \
             --remote-debugging-port=0 about:blank"
        ),
        "find dialog 102 of [4000, 4001]".into(),
        "sleep 300".into(),
        format!("Set-Content {RESULTS}"),
        "set text 77 102 correct horse".into(),
        "press 77 1".into(),
        format!("Set-Content {RESULTS}"),
        "sleep 3000".into(),
        "PUT http://127.0.0.1:51234/json/new?http%3A%2F%2F127.0.0.1%3A8123%2Fget".into(),
        format!("Set-Content {RESULTS}"),
        "sleep 20000".into(),
        format!(r"copy {copy}\User Data\Default\Preferences C:\ThoronTest\out\Preferences.json"),
        format!(r"copy {copy}\User Data\Default\Secure Preferences C:\ThoronTest\out\Secure-Preferences.json"),
        "kill thoron".into(),
        "stop pages".into(),
        format!("Set-Content {RESULTS}"),
        "sleep 2000".into(),
        "shutdown.exe /s /t 0".into(),
    ];
    let mut last = 0;
    for line in &expected {
        last += steps[last..]
            .iter()
            .position(|s| s == line)
            .unwrap_or_else(|| panic!("{line} after step {last}\n{steps:#?}"))
            + 1;
    }
    assert_eq!(steps.last().unwrap(), "shutdown.exe /s /t 0");
    // what the check reads next is there
    assert!(system.text(r"C:\ThoronTest\out\Preferences.json").is_some());
}

#[test]
fn test_the_moved_copies_are_started_twice_each_with_their_own_user_data() {
    let (system, _, _) = logged_on(&FakeSystem::sandbox, |s| {
        for (name, _) in MOVED {
            s.put(&format!(r"C:\ThoronTest\in\{name}\Local State"), name.as_bytes());
        }
    });
    let found = results(&system);
    // the fake shows its window at every start
    for (name, _) in MOVED {
        for start in ["first", "second"] {
            assert_eq!(found.get(&format!("{name}_{start}_asked")), Some(&Ps::Bool(true)));
            assert_eq!(found.get(&format!("{name}_{start}_started")), Some(&Ps::Bool(true)));
        }
    }
    let data = format!(r"{}\User Data", copy());
    assert_eq!(system.text(&format!(r"{data}\Local State")).as_deref(), Some("never"));
    let steps = system.done.borrow();
    for step in ["find dialog 6 of [4000, 4001]", "press 77 6"] {
        assert_eq!(steps.iter().filter(|s| *s == step).count(), 4, "{step}");
    }
    let gone = format!("Remove-Item {data} -Recurse");
    let end = steps
        .iter()
        .position(|s| *s == gone)
        .expect("the locked copy's data goes");
    assert!(steps[..end].iter().any(|s| s == "kill thoron"));
    assert_eq!(steps.last().unwrap(), "shutdown.exe /s /t 0");
}

#[test]
fn test_a_copy_that_neither_asks_nor_starts_is_waited_for_and_recorded() {
    // no process of the copy, no window and no port file: 90 s for the window at 300 ms, then 90 s for the port
    // file at 500 ms
    let (system, _, _) = logged_on(&FakeSystem::sandbox, |s| {
        s.dialogs.borrow_mut().clear();
        s.on_press.clear();
        s.launches = false;
    });
    let found = results(&system);
    assert_eq!(found.get("asked"), Some(&Ps::Bool(false)));
    assert_eq!(found.get("started"), Some(&Ps::Bool(false)));
    assert_eq!(found.get("reached"), Some(&Ps::from("start")));
    assert_eq!(found.get("cookie"), None);
    let steps = system.done.borrow();
    assert_eq!(steps.iter().filter(|s| *s == "sleep 300").count(), 300);
    assert_eq!(steps.iter().filter(|s| *s == "sleep 500").count(), 180);
    assert!(!steps.iter().any(|s| s.starts_with("PUT ")));
    assert!(steps.iter().any(|s| s == "kill thoron"));
}

#[test]
fn test_what_threw_ends_the_steps_and_the_pc_still_shuts_down() {
    // DevTools did not answer: Invoke-WebRequest threw
    let (system, _, _) = logged_on(&FakeSystem::sandbox, |s| {
        s.put_error = Some("Unable to connect to the remote server".into());
    });
    let found = results(&system);
    assert_eq!(found.get("reached"), Some(&Ps::from("cookie")));
    assert_eq!(
        found.get("error"),
        Some(&Ps::from("Unable to connect to the remote server"))
    );
    let steps = system.done.borrow();
    // the browser and the page were stopped inside the try, so not after a throw
    assert!(!steps.iter().any(|s| s == "kill thoron" || s == "stop pages"));
    assert_eq!(steps.last().unwrap(), "shutdown.exe /s /t 0");
    drop(steps);
    // an empty port file: .Trim() was called on $null
    let (system, _, _) = logged_on(&FakeSystem::sandbox, |s| s.on_press = vec![(port_file(), Vec::new())]);
    assert_eq!(
        results(&system).get("error"),
        Some(&Ps::from("You cannot call a method on a null-valued expression."))
    );
    // a copy that does not start: Start-Process threw
    let launcher = format!(r"{}\Thoron.exe", copy());
    let (system, _, _) = logged_on(&FakeSystem::sandbox, |s| s.not_starting = vec![launcher]);
    let found = results(&system);
    assert_eq!(found.get("reached"), Some(&Ps::from("start")));
    assert_eq!(
        found.get("error"),
        Some(&Ps::Str(logon::start_failed(&std::io::Error::from_raw_os_error(2))))
    );
}

#[test]
fn test_no_cookie_sent_is_recorded_as_empty() {
    let (system, _, _) = logged_on(&FakeSystem::sandbox, |s| s.cookie_sent = None);
    let found = results(&system);
    assert_eq!(found.get("cookie"), Some(&Ps::from("")));
    assert_eq!(system.done.borrow().iter().filter(|s| *s == "sleep 500").count(), 60);
    assert_eq!(found.get("error"), None);
}

#[test]
fn test_what_the_check_wrote_is_read_as_the_script_read_it() {
    let system = FakeSystem::sandbox();
    let path = r"C:\ThoronTest\in\expect.json";
    system.put(path, br#"{"passphrase": "p", "port": 8123}"#);
    assert_eq!(expected(&system, path), Ok(("p".into(), "8123".into())));
    // ConvertFrom-Json of nothing went on with $null (measured)
    system.put(path, b"");
    assert_eq!(expected(&system, path), Ok((String::new(), String::new())));
    assert_eq!(expected(&system, r"C:\none.json"), Ok((String::new(), String::new())));
    system.put(path, b"nope{");
    assert!(expected(&system, path).is_err());
    // measured: EscapeDataString of Windows PowerShell 5.1
    assert_eq!(
        escape_data_string("http://127.0.0.1:8123/get?a=b c&d~e_f.g-h!*'()"),
        "http%3A%2F%2F127.0.0.1%3A8123%2Fget%3Fa%3Db%20c%26d~e_f.g-h!*'()"
    );
    assert_eq!(escape_data_string("\u{e9}"), "%C3%A9");
}

#[test]
fn test_invoke_webrequests_errors_are_its_own_words() {
    // measured: the answer's text without its HTML tags, else .NET's words for the status
    assert_eq!(logon::web_error(404, "Not Found", b"Unknown thing"), "Unknown thing");
    assert_eq!(
        logon::web_error(405, "Method Not Allowed", b""),
        "The remote server returned an error: (405) Method Not Allowed."
    );
    assert_eq!(
        logon::web_error(500, "Server Error", b"<html><body><p>Broken</p></body></html"),
        "Broken</html"
    );
    assert_eq!(
        logon::web_failure("<urlopen error [WinError 10061] refused>"),
        "Unable to connect to the remote server"
    );
    assert_eq!(
        logon::web_failure("<urlopen error timed out>"),
        "The operation has timed out."
    );
}

#[test]
fn test_the_page_writes_down_the_cookie_it_gets() {
    use crate::logon::System;
    use std::io::{Read, Write};
    let temp = Temp::new("cookie-page");
    let file = temp.path().join("cookie.txt");
    // a free port, let go of before the page takes it
    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let real = logon::Real::default();
    real.record_cookies(port, file.to_str().unwrap());
    let mut answer = String::new();
    for _ in 0..100 {
        if let Ok(mut stream) = std::net::TcpStream::connect(("127.0.0.1", port)) {
            stream
                .write_all(b"GET /get HTTP/1.1\r\nHost: 127.0.0.1\r\nCookie: thoronportable=abc\r\n\r\n")
                .unwrap();
            stream.read_to_string(&mut answer).unwrap();
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    real.stop_pages();
    assert!(answer.starts_with("HTTP/1.1 200 OK\r\n"), "{answer}");
    assert!(answer.ends_with("\r\n\r\nseen"), "{answer}");
    assert_eq!(fs::read(&file).unwrap(), b"\xef\xbb\xbfthoronportable=abc\r\n");
}

#[test]
fn test_the_check_refuses_without_the_program_inside() {
    let temp = Temp::new("passphrase-tools");
    let work = temp.path().join("work");
    let argv: Vec<String> = [
        "--chrome-bin",
        "c",
        "--launcher",
        "l",
        "--updater",
        "u",
        "--work",
        work.to_str().unwrap(),
        "--tools",
        temp.path().to_str().unwrap(),
    ]
    .map(String::from)
    .to_vec();
    let (mut out, mut err) = (Vec::new(), Vec::new());
    assert_ne!(main(&argv, &mut out, &mut err), 0);
    let said = String::from_utf8(err).unwrap();
    assert!(said.contains("has no thoron-qa-sandbox-inside.exe"), "{said}");
    assert!(!work.exists());
}

#[test]
fn test_the_sandbox_starts_the_steps_at_logon() {
    let wsb = crate::sandbox_portable_passphrase_check::wsb(Path::new("work"));
    assert!(
        wsb.contains(
            r"<Command>C:\ThoronTest\in\tools\thoron-qa-sandbox-inside.exe portable-passphrase-logon</Command>"
        ),
        "{wsb}"
    );
    assert!(crate::inside_commands().iter().any(|(name, _)| *name == LOGON));
}

#[test]
fn test_the_logon_refuses_outside_the_sandbox() {
    let (system, code, out) = logged_on(&FakeSystem::elsewhere, |_| {});
    assert_eq!((code, out.as_str()), (2, "only inside Windows Sandbox\n"));
    assert!(system.text(RESULTS).is_none());
    assert!(!system
        .done
        .borrow()
        .iter()
        .any(|s| s.starts_with("start ") || s.starts_with("shutdown")));
}
