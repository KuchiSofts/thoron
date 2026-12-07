// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The tests of `thoron-qa-sandbox sandbox-first-run-check`: the parts of the check that do not need Windows Sandbox.

use std::cell::{Cell, RefCell};
use std::path::Path;
use std::rc::Rc;

use thoron_common::powershell::{self, Ps};
use thoron_common::pyjson::{json, Map, Value};

use super::fake_system::FakeSystem;
use super::{merge, object, Temp};
use crate::logon::{self, System};
use crate::sandbox_first_run_check::*;

fn before() -> Value {
    json!({"http": "", "https": "", "html": ""})
}

fn good() -> Map {
    object(json!({"installed": true, "choices_before": before(),
        "first_tabs": ["chrome://thoron-welcome/", "chrome://newtab/"],
        "default_state": "{\"id\":1,\"result\":{\"result\":{\"type\":\"string\",\"value\":\"{\\\"button\\\":true,\\\"already\\\":false}\"}}}",
        "default_settings_opened": true, "choices_after_default": before(),
        "import_tabs": ["chrome://settings/importData", "chrome://newtab/"],
        "second_tabs": ["chrome://newtab/"], "choices_after": before(), "done": true}))
}

fn step<'a>(found: &'a Problems, name: &str) -> &'a Vec<String> {
    &found.iter().find(|(s, _)| s == name).unwrap().1
}

fn count(found: &Problems) -> usize {
    found.iter().map(|(_, v)| v.len()).sum()
}

#[test]
fn test_a_first_start_that_did_what_the_page_says() {
    let found = problems(&good());
    assert_eq!(count(&found), 0, "{found:?}");
}

#[test]
fn test_each_promise_that_is_not_kept() {
    let with = |key: &str, value: Value| {
        let mut b = before().as_object().unwrap().clone();
        b.insert(key.into(), value);
        Value::Map(b)
    };
    let cases = [
        (
            json!({"first_tabs": ["chrome://newtab/"]}),
            "first start",
            "not the welcome page",
        ),
        (json!({"first_tabs": []}), "first start", "not the welcome page"),
        (
            json!({"default_state": "{\"value\":\"{\\\"button\\\":false,\\\"already\\\":true}\"}"}),
            "default",
            "does not offer",
        ),
        (
            json!({"default_settings_opened": false}),
            "default",
            "settings page did not open",
        ),
        (
            json!({"choices_after_default": with("http", json!("ThoronHTML"))}),
            "default",
            "changed without the person",
        ),
        (
            json!({"import_tabs": ["chrome://thoron-welcome/"]}),
            "import",
            "import dialog did not open",
        ),
        (
            json!({"second_tabs": ["chrome://thoron-welcome/"]}),
            "declined",
            "came again",
        ),
        (json!({"second_tabs": []}), "declined", "did not start"),
        (
            json!({"choices_after": with("html", json!("ThoronHTML"))}),
            "declined",
            "changed",
        ),
    ];
    for (change, name, words) in cases {
        let found = problems(&merge(&[&good(), &object(change.clone())]));
        assert_eq!(step(&found, name).len(), 1, "{change:?}: {found:?}");
        assert!(step(&found, name)[0].contains(words), "{change:?}: {found:?}");
        assert_eq!(count(&found), 1, "{change:?}: {found:?}");
    }
}

#[test]
fn test_a_single_tab_saved_as_a_string_still_counts() {
    let found = problems(&merge(&[
        &good(),
        &object(json!({"first_tabs": "chrome://thoron-welcome/"})),
    ]));
    assert!(step(&found, "first start").is_empty());
}

// --- inside the Sandbox --------------------------------------------------------------------------------------------

const RESULTS: &str = r"C:\ThoronTest\out\results.json";
const HTTP: &str = r"HKCU:\Software\Microsoft\Windows\Shell\Associations\UrlAssociations\http\UserChoice";
const HTTPS: &str = r"HKCU:\Software\Microsoft\Windows\Shell\Associations\UrlAssociations\https\UserChoice";
const HTML: &str = r"HKCU:\Software\Microsoft\Windows\CurrentVersion\Explorer\FileExts\.html\UserChoice";
const WELCOME_TAB: &str = "chrome://thoron-welcome/";
const NEW_TAB: &str = "chrome://newtab/";

/// How the browser of a test behaves.
#[derive(Clone, Copy)]
struct Browser {
    /// Chromium's first-run screens come first.
    intro: bool,
    /// The welcome page opens.
    welcome: bool,
    /// The default-browser button starts Windows' Settings app.
    settings_app: bool,
    /// How many times the welcome page says it has not loaded yet.
    loading: usize,
    /// Its pages have a DevTools socket.
    sockets: bool,
}

const GOOD: Browser = Browser {
    intro: true,
    welcome: true,
    settings_app: true,
    loading: 1,
    sockets: true,
};

fn tab(n: usize, url: &str, sockets: bool) -> Value {
    let mut tab = json!({"type": "page", "url": url, "id": n.to_string()});
    if sockets {
        tab["webSocketDebuggerUrl"] = json!(format!("ws://127.0.0.1:9333/devtools/page/{n}"));
    }
    tab
}

/// DevTools' answer to Runtime.evaluate, as Chrome sends it.
fn answer(value: Value) -> String {
    let kind = if value.is_boolean() { "boolean" } else { "string" };
    thoron_qa::py::compact(&json!({"id": 1, "result": {"result": {"type": kind, "value": value}}}))
}

/// The Sandbox with the installer in `in`, Thoron's program where the installer puts it, and a browser that
/// behaves as `browser` says.
fn sandbox(browser: Browser) -> FakeSystem {
    let mut s = FakeSystem::sandbox();
    s.put(r"C:\ThoronTest\in\install\thoron_AVX2_mini_installer.exe", b"MZ");
    s.put(
        &format!(r"{}\Thoron\Application\thoron.exe", s.env("LOCALAPPDATA")),
        b"MZ",
    );
    s.window_programs = vec![r"Application\thoron.exe"];
    s.texts = RefCell::new(vec![
        (HTTP.into(), "ProgId".into(), "MSEdgeHTM".into()),
        (HTTPS.into(), "ProgId".into(), "MSEdgeHTM".into()),
        (HTML.into(), "ProgId".into(), "MSEdgeHTM".into()),
    ]);
    let tabs: Rc<RefCell<Vec<Value>>> = Rc::new(RefCell::new(Vec::new()));
    let sockets = browser.sockets;
    let first = if browser.intro {
        vec![tab(1, "chrome://intro/", sockets)]
    } else if browser.welcome {
        vec![tab(2, WELCOME_TAB, sockets), tab(3, NEW_TAB, sockets)]
    } else {
        vec![tab(3, NEW_TAB, sockets)]
    };
    let starts = Rc::new(Cell::new(0usize));
    let listed = Rc::clone(&tabs);
    let seen = Rc::clone(&starts);
    s.rest = Some(Box::new(move |s: &FakeSystem, _url: &str| {
        if !s.running("thoron") {
            return Err("Unable to connect to the remote server".into());
        }
        // each start of the browser opens its first tabs
        let started = s
            .processes
            .borrow()
            .iter()
            .filter(|(p, _)| p.ends_with("thoron.exe"))
            .count();
        if started != seen.get() {
            seen.set(started);
            *listed.borrow_mut() = if started == 1 {
                first.clone()
            } else {
                vec![tab(4, NEW_TAB, sockets)]
            };
        }
        Ok(Value::List(listed.borrow().clone()))
    }));
    let loading = Cell::new(browser.loading);
    s.devtools = Some(Box::new(move |s: &FakeSystem, _socket: &str, message: &str| {
        let message: Value = thoron_common::pyjson::loads(message).unwrap();
        let expression = message["params"]["expression"].as_str().unwrap().to_string();
        Ok(if expression == intro_press() {
            *tabs.borrow_mut() = if browser.welcome {
                vec![tab(2, WELCOME_TAB, sockets), tab(3, NEW_TAB, sockets)]
            } else {
                vec![tab(3, NEW_TAB, sockets)]
            };
            answer(json!("pressed"))
        } else if expression == LOADED {
            let left = loading.get();
            loading.set(left.saturating_sub(1));
            answer(json!(left == 0))
        } else if expression == DEFAULT_STATE {
            answer(json!("{\"button\":true,\"already\":false}"))
        } else if expression == DEFAULT_CLICK {
            if browser.settings_app {
                s.others.borrow_mut().push("SystemSettings");
            }
            answer(json!("clicked"))
        } else if expression == IMPORT_CLICK {
            tabs.borrow_mut().push(tab(5, IMPORT, sockets));
            answer(json!("clicked"))
        } else {
            panic!("unexpected {expression}")
        })
    }));
    s
}

fn results(s: &FakeSystem) -> Map {
    object(thoron_common::pyjson::loads(s.text(RESULTS).unwrap().trim_start_matches('\u{feff}')).unwrap())
}

/// The steps that matter, in order: programs started and ended, pages read, what was asked of them.
fn steps(s: &FakeSystem) -> Vec<String> {
    s.done
        .borrow()
        .iter()
        .filter_map(|line| {
            if let Some(rest) = line.strip_prefix("send ") {
                let (socket, message) = rest.split_once(' ').unwrap();
                let message: Value = thoron_common::pyjson::loads(message).unwrap();
                let expression = message["params"]["expression"].as_str().unwrap();
                let what = match expression {
                    e if e == intro_press() => "intro press",
                    LOADED => "loaded?",
                    DEFAULT_STATE => "default state",
                    DEFAULT_CLICK => "default click",
                    IMPORT_CLICK => "import click",
                    _ => "?",
                };
                Some(format!("ask {} {what}", socket.rsplit('/').next().unwrap()))
            } else if line.starts_with("start ")
                || line.starts_with("kill ")
                || line.starts_with("close ")
                || line.starts_with("copy ")
                || line.starts_with("wait ")
                || line.starts_with("GET ")
                || line.starts_with("New-Item")
                || line == "Stop-Computer -Force"
            {
                Some(line.clone())
            } else {
                None
            }
        })
        .collect()
}

#[test]
fn test_the_first_run_screens_the_welcome_page_and_a_second_start_are_followed() {
    let s = sandbox(GOOD);
    let mut out = Vec::new();
    assert_eq!(logon(&s, &mut out), 0);
    let local = s.env("LOCALAPPDATA");
    let temp = s.env("TEMP");
    let list = "GET http://127.0.0.1:9333/json/list -TimeoutSec 10";
    let browser = format!(
        "start {local}\\Thoron\\Application\\thoron.exe --user-data-dir=\"{local}\\Thoron\\First run test\" \
         --remote-debugging-port=9333"
    );
    let expected: Vec<String> = [
        &format!(r"copy C:\ThoronTest\in\install\thoron_AVX2_mini_installer.exe {temp}\installer.exe"),
        &format!(r"start {temp}\installer.exe --silent --do-not-launch-chrome"),
        "wait 0 300000",
        &browser,
        list,
        "ask 1 intro press",
        list,
        list,
        "ask 2 loaded?",
        "ask 2 loaded?",
        "ask 2 default state",
        "ask 2 default click",
        "kill SystemSettings",
        "ask 2 import click",
        list,
        "close 101",
        "kill thoron",
        &browser,
        list,
        "close 102",
        "kill thoron",
        "Stop-Computer -Force",
    ]
    .map(String::from)
    .to_vec();
    assert_eq!(steps(&s), expected);
    let found = results(&s);
    assert_eq!(found["intro"], json!(["chrome://intro/"]));
    assert_eq!(found["first_tabs"], json!([WELCOME_TAB, NEW_TAB]));
    assert_eq!(found["default_settings_opened"], json!(true));
    assert_eq!(found["import_tabs"], json!([WELCOME_TAB, NEW_TAB, IMPORT]));
    assert_eq!(found["second_tabs"], json!([NEW_TAB]));
    let edge = json!({"http": "MSEdgeHTM", "https": "MSEdgeHTM", "html": "MSEdgeHTM"});
    assert_eq!(found["choices_before"], edge);
    assert_eq!(found["choices_after"], edge);
    assert_eq!(found["reached"], json!("declined: closed and started again"));
    assert!(!found.contains_key("error"));
    // the page's own answer is kept as DevTools sent it, which the check reads
    assert_eq!(
        found["default_state"],
        json!("{\"id\":1,\"result\":{\"result\":{\"type\":\"string\",\"value\":\"{\\\"button\\\":true,\\\"already\\\":false}\"}}}")
    );
    let keys: Vec<String> = found.keys().map(|k| k.to_string_lossy()).collect();
    assert_eq!(
        keys,
        [
            "reached",
            "installed",
            "choices_before",
            "intro",
            "first_tabs",
            "default_state",
            "default_click",
            "default_settings_opened",
            "choices_after_default",
            "import_click",
            "import_tabs",
            "second_tabs",
            "choices_after",
            "done"
        ]
    );
    // and the check finds nothing wrong
    assert_eq!(problems(&found).iter().map(|(_, v)| v.len()).sum::<usize>(), 0);
    // it never sets a default browser itself: no registry key or value is written
    assert!(!s.done.borrow().iter().any(|l| l.starts_with("New-Item")));
    let trace = s.text(r"C:\ThoronTest\out\trace.txt").unwrap();
    assert!(trace.contains("12:34:56 step: install\r\n12:34:56 step: first start\r\n12:34:56 step: default\r\n"));
    assert!(trace.ends_with("12:34:56 step: declined: closed and started again\r\n12:34:56 done\r\n"));
}

#[test]
fn test_no_welcome_page_and_no_settings_app_are_what_the_check_reports() {
    let s = sandbox(Browser {
        intro: false,
        welcome: false,
        ..GOOD
    });
    assert_eq!(logon(&s, &mut Vec::new()), 0);
    let found = results(&s);
    assert_eq!(found["intro"], json!([]));
    assert_eq!(found["first_tabs"], json!([NEW_TAB]));
    assert!(!found.contains_key("default_state"));
    assert!(!s.done.borrow().iter().any(|l| l.starts_with("send ")));
    let by_step = problems(&found);
    let first = &by_step.iter().find(|(s, _)| s == "first start").unwrap().1;
    assert_eq!(first.len(), 1);

    // the button pressed, but Windows' Settings app never came: 30 one-second waits
    let s = sandbox(Browser {
        settings_app: false,
        loading: 0,
        ..GOOD
    });
    assert_eq!(logon(&s, &mut Vec::new()), 0);
    let found = results(&s);
    assert_eq!(found["default_settings_opened"], json!(false));
    let done = s.done.borrow();
    // the message escapes ' as \u0027 (JavaScriptSerializer)
    let click = done
        .iter()
        .position(|l| l.contains(r"make-default\u0027).click()"))
        .unwrap();
    let kill = done.iter().position(|l| l == "kill SystemSettings").unwrap();
    let waits = done[click..kill].iter().filter(|l| *l == "sleep 1000").count();
    assert_eq!(waits, 30);
}

#[test]
fn test_a_page_that_never_says_it_loaded_is_read_after_30_s() {
    let s = sandbox(Browser { loading: 1000, ..GOOD });
    assert_eq!(logon(&s, &mut Vec::new()), 0);
    let asked = s
        .done
        .borrow()
        .iter()
        .filter(|l| l.contains("document.readyState"))
        .count();
    assert_eq!(asked, 61);
    assert_eq!(results(&s)["default_settings_opened"], json!(true));
}

#[test]
fn test_what_throws_ends_the_steps_with_its_words() {
    // DevTools does not answer on the page's socket
    let mut s = sandbox(GOOD);
    s.devtools = None;
    assert_eq!(logon(&s, &mut Vec::new()), 0);
    let found = results(&s);
    assert_eq!(found["error"], json!(logon::SOCKET_FAILED));
    assert_eq!(found["intro"], json!(["chrome://intro/"]));
    assert_eq!(found["reached"], json!("first start"));
    assert_eq!(found["done"], json!(true));
    assert_eq!(s.done.borrow().last().unwrap(), "Stop-Computer -Force");

    // a page without a socket
    let s = sandbox(Browser { sockets: false, ..GOOD });
    assert_eq!(logon(&s, &mut Vec::new()), 0);
    assert_eq!(
        results(&s)["error"],
        json!("Exception calling \"ConnectAsync\" with \"2\" argument(s): \"Value cannot be null.\r\nParameter name: uri\"")
    );

    // no installer in `in`
    let s = sandbox(GOOD);
    s.files
        .borrow_mut()
        .remove(r"C:\ThoronTest\in\install\thoron_AVX2_mini_installer.exe");
    assert_eq!(logon(&s, &mut Vec::new()), 0);
    let found = results(&s);
    assert_eq!(found["error"], json!(logon::NULL_PATH));
    assert_eq!(found["reached"], json!("install"));

    // the installer does not start
    let mut s = sandbox(GOOD);
    s.not_starting = vec![format!(r"{}\installer.exe", s.env("TEMP"))];
    assert_eq!(logon(&s, &mut Vec::new()), 0);
    let error = results(&s)["error"].as_str().unwrap().to_string();
    assert!(
        error.starts_with("This command cannot be run due to the error: "),
        "{error}"
    );
}

#[test]
fn test_outside_the_sandbox_it_stops_at_once() {
    let s = FakeSystem::elsewhere();
    let mut out = Vec::new();
    assert_eq!(logon(&s, &mut out), 2);
    assert!(s.done.borrow().is_empty());
    assert_eq!(String::from_utf8(out).unwrap(), "only inside Windows Sandbox\n");
}

#[test]
fn test_tabs_are_pages_case_ignored_and_their_addresses_kept_as_powershell_keeps_them() {
    let mut s = FakeSystem::sandbox();
    s.rest = Some(Box::new(|_: &FakeSystem, _: &str| {
        Ok(
            json!([{"type": "page", "url": "a"}, {"type": "PAGE", "url": 7}, {"type": "other", "url": "c"},
                  {"type": "page"}]),
        )
    }));
    let found = tabs(&s);
    assert_eq!(found.len(), 3);
    let r = Ps::ordered([
        ("urls", urls(&found)),
        ("one", Ps::List(vec![Ps::from("x")])),
        ("none", Ps::List(Vec::new())),
        ("intro", Ps::List(Vec::new())),
    ]);
    // measured: PowerShell 5.1's ConvertTo-Json of the same
    let measured = "{\n    \"urls\":  [\n                 \"a\",\n                 7,\n                 null\n             ],\n    \
                    \"one\":  [\n                \"x\"\n            ],\n    \"none\":  [\n\n             ],\n    \
                    \"intro\":  [\n\n              ]\n}";
    assert_eq!(powershell::convert_to_json(&r, 5).replace("\r\n", "\n"), measured);
    // one target that is not in a list is still looked at; a list that could not be read is none
    s.rest = Some(Box::new(|_: &FakeSystem, _: &str| {
        Ok(json!({"type": "page", "url": "solo"}))
    }));
    assert_eq!(tabs(&s).len(), 1);
    s.rest = None;
    assert!(tabs(&s).is_empty());
}

#[test]
fn test_registry_values_are_written_as_powershell_writes_them() {
    let text = |s: &str| -> Vec<u8> { s.encode_utf16().flat_map(u16::to_le_bytes).collect() };
    assert_eq!(logon::registry_value_text(1, &text("MSEdgeHTM\0")), "MSEdgeHTM");
    assert_eq!(logon::registry_value_text(1, &text("ChromeHTML")), "ChromeHTML");
    assert_eq!(
        logon::registry_value_text(2, &text("%THORON_TEST_NOT_SET_7%\\x\0")),
        "%THORON_TEST_NOT_SET_7%\\x"
    );
    assert_eq!(logon::registry_value_text(4, &(-1i32).to_le_bytes()), "-1");
    assert_eq!(
        logon::registry_value_text(11, &(1i64 << 40).to_le_bytes()),
        "1099511627776"
    );
    assert_eq!(logon::registry_value_text(7, &text("a\0\0b\0\0")), "a  b");
    assert_eq!(logon::registry_value_text(3, &[1, 2, 255]), "1 2 255");
    assert_eq!(logon::registry_value_text(3, &[]), "");
    let value = |name: &str| (name == "A").then(|| "x".to_string());
    assert_eq!(logon::expand_variables("%A%-%B%-%%-%A", &value), "x-%B%-%%-%A");
    assert_eq!(logon::expand_variables("no names", &value), "no names");
    // a choice that is not there is empty
    let s = FakeSystem::sandbox();
    assert_eq!(
        choices(&s),
        Ps::ordered([("http", Ps::from("")), ("https", Ps::from("")), ("html", Ps::from(""))])
    );
    assert_eq!(logon::first_bytes("abcdef", 4), "abcd");
    assert_eq!(logon::first_bytes("ab", logon::SOCKET_BUFFER), "ab");
}

#[test]
fn test_the_sandbox_starts_the_steps_at_logon_with_the_program_from_tools() {
    let wsb = crate::sandbox_first_run_check::wsb(Path::new("work"));
    assert!(
        wsb.contains(r"<Command>C:\ThoronTest\in\tools\thoron-qa-sandbox-inside.exe first-run-logon</Command>"),
        "{wsb}"
    );
    assert!(crate::inside_commands().iter().any(|(name, _)| *name == LOGON));
    // a --tools without the program is refused before anything is made
    let temp = Temp::new("first-run-tools");
    let work = temp.path().join("work");
    let argv: Vec<String> = [
        "--installer",
        "i.exe",
        "--work",
        work.to_str().unwrap(),
        "--tools",
        temp.path().to_str().unwrap(),
    ]
    .map(String::from)
    .to_vec();
    let (mut out, mut err) = (Vec::new(), Vec::new());
    assert_ne!(main(&argv, &mut out, &mut err), 0);
    assert!(String::from_utf8(err)
        .unwrap()
        .contains("has no thoron-qa-sandbox-inside.exe"));
    assert!(!work.exists());
}
