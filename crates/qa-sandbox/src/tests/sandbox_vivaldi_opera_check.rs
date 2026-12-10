// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The tests of `thoron-qa-sandbox sandbox-vivaldi-opera-check`: the parts of the check that need no Sandbox, and what
//! runs in the Sandbox in place of Python.

use std::fs;
use std::path::Path;

use thoron_common::pyjson::{json, Map, Value};

use super::fake_system::FakeSystem;
use super::{object, Temp};
use crate::logon::{self, System};
use crate::sandbox_vivaldi_opera_check::*;
use crate::xml;

fn reading(urls: &[&str]) -> String {
    let tabs: Vec<Value> = urls.iter().map(|u| json!({"navigations": [{"url": u}]})).collect();
    thoron_qa::py::compact(&json!({"session": {"windows": [{"tabs": tabs}]}}))
}

fn steps<'a>(found: &'a [(String, Vec<String>)], name: &str) -> &'a Vec<String> {
    &found.iter().find(|(s, _)| s == name).unwrap().1
}

#[test]
fn test_both_found_and_read() {
    let found = object(json!({"vivaldi_installed": true, "opera_installed": true,
        "detect": thoron_qa::py::compact(&json!([{"browser": "Vivaldi"}, {"browser": "Opera"}])),
        "vivaldi_tabs": reading(&["http://127.0.0.1:47640/p/thoron-tab-one", "http://127.0.0.1:47640/p/thoron-tab-two"]),
        "opera_tabs": reading(&["http://127.0.0.1:47640/p/thoron-tab-two", "http://127.0.0.1:47640/p/thoron-tab-one"])}));
    assert_eq!(
        problems(&found).unwrap(),
        vec![("Vivaldi".to_string(), vec![]), ("Opera".to_string(), vec![])]
    );
}

#[test]
fn test_missing_pieces_are_named() {
    let found = object(
        json!({"vivaldi_installed": true, "detect": thoron_qa::py::compact(&json!([{"browser": "Vivaldi"}])),
        "vivaldi_tabs": reading(&["http://127.0.0.1:47640/p/thoron-tab-one"]), "opera_tabs": "not json"}),
    );
    let result = problems(&found).unwrap();
    assert_eq!(steps(&result, "Vivaldi").len(), 1);
    assert_eq!(steps(&result, "Opera").len(), 3);
    assert_eq!(steps(&result, "Opera")[1], "detect: Opera not listed (['Vivaldi'])");
    assert_eq!(
        steps(&result, "Vivaldi")[0],
        "tabs: Vivaldi's open tabs lack ['thoron-tab-two'] (files: None)"
    );
}

#[test]
fn test_tab_urls() {
    assert_eq!(tab_urls(&json!(reading(&["a", "b"]))).unwrap(), vec!["a", "b"]);
    assert_eq!(tab_urls(&json!("{}")).unwrap(), Vec::<String>::new());
    assert_eq!(tab_urls(&json!("x")).unwrap(), Vec::<String>::new());
}

#[test]
fn test_a_missing_program_is_refused_before_anything_is_started() {
    let temp = Temp::new("vivaldi");
    let root = temp.path();
    let (detect, sessions, tools, work) = (
        root.join("thoron-detect.exe"),
        root.join("thoron-sessions.exe"),
        root.join("release"),
        root.join("work"),
    );
    let refused = run(&detect, &sessions, &tools, &work, 1.0).unwrap_err();
    assert_eq!(
        refused.0,
        format!(
            "--detect {} is not there (cargo build --release -p thoron-detect builds it)",
            detect.display()
        )
    );
    fs::write(&detect, b"MZ").unwrap();
    fs::write(&sessions, b"MZ").unwrap();
    fs::create_dir(&tools).unwrap();
    fs::write(tools.join("thoron-qa-sandbox-inside.exe"), b"MZ").unwrap();
    let refused = run(&detect, &sessions, &tools, &work, 1.0).unwrap_err();
    assert!(refused
        .0
        .contains("no thoron-qa-portable.exe (cargo build --release -p thoron-qa-portable builds it)"));
    assert!(!work.exists());
}

#[test]
fn test_the_report_names_vivaldis_version() {
    let found = object(
        json!({"vivaldi_installed": true, "opera_installed": true, "vivaldi_version": "7.1",
        "detect": thoron_qa::py::compact(&json!([{"browser": "Vivaldi"}, {"browser": "Opera"}])),
        "vivaldi_tabs": reading(&["/p/thoron-tab-one", "/p/thoron-tab-two"]),
        "opera_tabs": reading(&["/p/thoron-tab-one"]), "opera_session_files": ["Session_1"]}),
    );
    let mut out = Vec::new();
    assert_eq!(report(&found, &mut out, &mut Vec::new()), 1);
    assert_eq!(
        String::from_utf8(out).unwrap(),
        "PASS  Vivaldi 7.1\nFAIL  Opera\n    tabs: Opera's open tabs lack ['thoron-tab-two'] (files: ['Session_1'])\n\
         VIVALDI AND OPERA: FAILED\n"
    );
    let mut out = Vec::new();
    assert_eq!(
        report(&object(json!({"error": "no end"})), &mut out, &mut Vec::new()),
        1
    );
    assert_eq!(
        String::from_utf8(out).unwrap(),
        "VIVALDI AND OPERA: NOT CHECKED (no end)\n"
    );
}

// --- inside the Sandbox --------------------------------------------------------------------------------------------

const RESULTS: &str = r"C:\ThoronTest\out\results.json";
const SETUP_URL: &str = "https://downloads.example.com/Vivaldi.7.1.3570.39.x64.exe";
const PAGE_ONE: &str = "http://127.0.0.1:47640/p/thoron-tab-one";
const PAGE_TWO: &str = "http://127.0.0.1:47640/p/thoron-tab-two";

fn feed() -> String {
    format!(
        "\u{feff}<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<!-- the newest first -->\n<rss version=\"2.0\" \
         xmlns:sparkle=\"http://www.andymatuschak.org/xml-namespaces/sparkle\"><channel><title>Vivaldi</title>\
         <item><title>7.1</title><description><![CDATA[<b>new</b>]]></description><enclosure url=\"{SETUP_URL}\" \
         sparkle:version=\"7.1.3570.39\" length=\"1\" type=\"application/octet-stream\"/></item><item><enclosure \
         url=\"https://downloads.example.com/old.exe\" sparkle:version=\"7.0\"/></item></channel></rss>"
    )
}

/// The Sandbox with its network: Vivaldi's feed, both browsers installed where they install themselves (Opera's
/// launcher and its versioned program, and Opera's profile in its folder itself), each one's session, and what
/// the programs print.
fn sandbox() -> FakeSystem {
    let mut s = FakeSystem::sandbox();
    let local = s.env("LOCALAPPDATA");
    let roaming = s.env("APPDATA");
    s.web_texts = vec![(VIVALDI_FEED, Ok(feed()))];
    s.unresolved.set(1);
    s.put(&format!(r"{local}\Vivaldi\Application\vivaldi.exe"), b"MZ");
    s.put(&format!(r"{local}\Programs\Opera\115.0.5322.68\opera.exe"), b"MZ");
    s.put(&format!(r"{local}\Programs\Opera\opera.exe"), b"MZ");
    s.put(&format!(r"{local}\Vivaldi\User Data\Default\Sessions\Tabs_5"), b"t");
    s.put(&format!(r"{local}\Vivaldi\User Data\Default\Sessions\Session_5"), b"s");
    s.put(
        &format!(r"{roaming}\Opera Software\Opera Stable\Sessions\Session_9"),
        b"s",
    );
    // the page server, Vivaldi's setup, Vivaldi, Opera's setup, Opera, the two golden runs, detect, two readings
    let detect = thoron_qa::py::compact(&json!([{"browser": "Vivaldi"}, {"browser": "Opera"}]));
    s.printed_by_start = vec![
        (5, b"golden: 2 tabs\r\n".to_vec(), Vec::new()),
        (6, b"golden: 2 tabs\r\n".to_vec(), b"a note\r\n".to_vec()),
        (7, detect.into_bytes(), Vec::new()),
        (8, reading(&[PAGE_ONE, PAGE_TWO]).into_bytes(), Vec::new()),
        (9, reading(&[PAGE_TWO, PAGE_ONE]).into_bytes(), Vec::new()),
    ];
    s
}

fn results(s: &FakeSystem) -> Map {
    object(thoron_common::pyjson::loads(s.text(RESULTS).unwrap().trim_start_matches('\u{feff}')).unwrap())
}

#[test]
fn test_both_browsers_are_installed_opened_and_read() {
    let s = sandbox();
    assert_eq!(logon(&s, &mut Vec::new()), 0);
    let found = results(&s);
    let keys: Vec<String> = found.keys().map(|k| k.to_string_lossy()).collect();
    assert_eq!(
        keys,
        [
            "reached",
            "vivaldi_version",
            "vivaldi_installed",
            "vivaldi_left_running",
            "opera_installed",
            "opera_left_running",
            "vivaldi_golden_exit",
            "vivaldi_golden",
            "opera_golden_exit",
            "opera_golden",
            "detect_exit",
            "detect",
            "vivaldi_tabs_exit",
            "vivaldi_tabs",
            "vivaldi_tabs_errors",
            "vivaldi_session_files",
            "opera_tabs_exit",
            "opera_tabs",
            "opera_tabs_errors",
            "opera_session_files",
            "done"
        ]
    );
    assert_eq!(found["vivaldi_version"], json!("7.1.3570.39"));
    assert_eq!(found["opera_golden"], json!("golden: 2 tabs\r\na note\r\n"));
    assert_eq!(found["vivaldi_session_files"], json!(["Session_5", "Tabs_5"]));
    assert_eq!(found["opera_session_files"], json!(["Session_9"]));
    assert_eq!(found["vivaldi_tabs_errors"], json!(""));
    assert_eq!(
        problems(&found).unwrap(),
        vec![("Vivaldi".to_string(), vec![]), ("Opera".to_string(), vec![])]
    );

    let (home, local, temp) = (s.env("USERPROFILE"), s.env("LOCALAPPDATA"), s.env("TEMP"));
    assert_eq!(
        s.text(&format!(r"{home}\pages\thoron-tab-two.html")).unwrap(),
        "<title>thoron-tab-two</title>two\r\n"
    );
    let done = s.done.borrow();
    let pages = format!("{PAGE_ONE} {PAGE_TWO}");
    let inside = logon::inside_program();
    for line in [
        format!("start {inside} serve-pages 47640 -WindowStyle Hidden"),
        format!("web {VIVALDI_FEED} -TimeoutSec 100"),
        format!(r"download {SETUP_URL} {home}\Downloads\Vivaldi.x64.exe"),
        format!(r"start {home}\Downloads\Vivaldi.x64.exe --vivaldi-silent --do-not-launch-chrome"),
        format!(r"start {local}\Vivaldi\Application\vivaldi.exe --no-first-run --no-default-browser-check {pages}"),
        format!(r"download {OPERA_URL} {home}\Downloads\OperaSetup.exe"),
        // the launcher Opera puts in its folder, before the folders are gone into
        format!(r"start {local}\Programs\Opera\opera.exe --no-first-run --no-default-browser-check {pages}"),
        format!(
            r#"start C:\ThoronTest\in\tools\thoron-qa-portable.exe session-golden --browser unused --work {temp} --out "C:\ThoronTest\out\golden\vivaldi" --from-profile "{local}\Vivaldi\User Data\Default" -NoNewWindow > {temp}\tool-out.txt 2> {temp}\tool-err.txt (in C:\ThoronTest\in\tools)"#
        ),
        "kill 0".to_string(),
        format!(
            r"start C:\ThoronTest\in\thoron-detect.exe --json -NoNewWindow > {temp}\program-out.txt 2> {temp}\program-err.txt"
        ),
        "kill vivaldi".to_string(),
        "kill opera".to_string(),
    ] {
        assert!(done.contains(&line), "{line}\n{done:#?}");
    }
    let roaming = s.env("APPDATA");
    assert!(done
        .iter()
        .any(|l| l.contains(&format!(r#"--profile "{roaming}\Opera Software\Opera Stable" "#))));
    assert_eq!(done.iter().filter(|l| *l == "resolve update.vivaldi.com").count(), 2);
    assert_eq!(done.last().unwrap(), "shutdown.exe /s /t 0");
}

#[test]
fn test_a_feed_that_cannot_be_used_ends_the_steps_with_its_words() {
    let run = |answer: Result<String, String>| {
        let mut s = sandbox();
        s.web_texts = vec![(VIVALDI_FEED, answer)];
        logon(&s, &mut Vec::new());
        results(&s)
    };
    let found = run(Ok("<rss><channel>".into()));
    assert_eq!(found["reached"], json!("vivaldi download"));
    assert_eq!(
        found["error"],
        json!(
            "Cannot convert value \"<rss><channel>\" to type \"System.Xml.XmlDocument\". Error: \"Unexpected end of \
             file has occurred. The following elements are not closed: channel, rss.\""
        )
    );
    assert!(!found.contains_key("vivaldi_version"));

    // no enclosure: the version is $null and Invoke-WebRequest was given no address
    let found = run(Ok("<rss><channel><item><title>x</title></item></channel></rss>".into()));
    assert_eq!(found["vivaldi_version"], Value::Null);
    assert_eq!(found["error"], json!(NO_URI));
    let found = run(Ok(String::new()));
    assert_eq!(found["error"], json!(NO_URI));

    let found = run(Err(
        "The remote server returned an error: (503) Server Unavailable.".into()
    ));
    assert_eq!(
        found["error"],
        json!("The remote server returned an error: (503) Server Unavailable.")
    );
    assert!(!found.contains_key("vivaldi_version"));
}

#[test]
fn test_a_browser_that_did_not_install_is_passed_by() {
    let mut s = sandbox();
    let local = s.env("LOCALAPPDATA");
    s.files
        .borrow_mut()
        .remove(&format!(r"{local}\Vivaldi\Application\vivaldi.exe"));
    s.download_errors = vec![("opera.com", "The operation timed out.".into())];
    logon(&s, &mut Vec::new());
    let found = results(&s);
    assert_eq!(found["vivaldi_installed"], json!(false));
    assert!(!found.contains_key("vivaldi_left_running"));
    assert_eq!(found["reached"], json!("opera download"));
    assert_eq!(found["error"], json!("The operation timed out."));
}

#[test]
fn test_a_session_reader_that_never_ends_leaves_no_errors() {
    let mut s = sandbox();
    s.hanging = vec![r"C:\ThoronTest\in\thoron-sessions.exe".to_string()];
    logon(&s, &mut Vec::new());
    let found = results(&s);
    assert_eq!(found["vivaldi_tabs_exit"], json!("timeout"));
    assert_eq!(found["vivaldi_tabs"], json!(""));
    assert_eq!(found["vivaldi_tabs_errors"], Value::Null);
    assert!(!found.contains_key("error"));
}

#[test]
fn test_outside_the_sandbox_it_stops_at_once() {
    let s = FakeSystem::elsewhere();
    assert_eq!(logon(&s, &mut Vec::new()), 2);
    assert!(s.done.borrow().is_empty());
}

#[test]
fn test_the_sandbox_runs_the_rust_programs_at_logon() {
    let wsb = wsb(Path::new("work"));
    assert!(
        wsb.contains(r"<Command>C:\ThoronTest\in\tools\thoron-qa-sandbox-inside.exe vivaldi-opera-logon</Command>"),
        "{wsb}"
    );
    assert!(wsb.contains("<Networking>Enable</Networking>"));
    assert!(crate::inside_commands().iter().any(|(name, _)| *name == LOGON));
}

#[test]
fn test_the_feed_is_read_as_powershell_reads_xml() {
    let doc = xml::parse(&feed()).unwrap();
    let enclosures = first_enclosures(&doc);
    assert_eq!(attribute_of(&enclosures, "url"), [SETUP_URL]);
    // the prefix is left out and case is ignored, as PowerShell's XML adapter finds them
    assert_eq!(attribute_of(&enclosures, "VERSION"), ["7.1.3570.39"]);
    let item = doc.named("channel").next().unwrap().named("item").next().unwrap();
    assert_eq!(item.named("description").next().unwrap().text, "<b>new</b>");
    // two addresses are refused as Invoke-WebRequest refused them
    assert_eq!(the_uri(&["a".into(), "b".into()]), Err(URIS.to_string()));
    assert_eq!(the_uri(&[String::new()]), Err(NO_URI.to_string()));

    let doc = xml::parse("<!DOCTYPE a [<!ENTITY x 'y'>]><a b='1 &amp; 2' c=\"&#x41;&#66;\">t &lt; u</a>").unwrap();
    assert_eq!(doc.attribute("b"), Some("1 & 2"));
    assert_eq!(doc.attribute("c"), Some("AB"));
    assert_eq!(doc.text, "t < u");
    assert_eq!(
        xml::parse("<a><b></a>"),
        Err("The 'b' start tag does not match the end tag of 'a'.".to_string())
    );
    assert_eq!(
        xml::parse("<a/><b/>"),
        Err("There are multiple root elements.".to_string())
    );
    assert_eq!(xml::parse("  "), Err("Root element is missing.".to_string()));
    assert_eq!(
        xml::parse("<a>&nbsp;</a>"),
        Err("Reference to undeclared entity 'nbsp'.".to_string())
    );
    let deep = "<a>".repeat(xml::MOST_DEPTH + 1);
    assert_eq!(xml::parse(&deep), Err("The document is nested too deeply.".to_string()));
    // a document that is not an rss feed has no enclosures
    assert!(first_enclosures(&xml::parse("<feed><channel/></feed>").unwrap()).is_empty());
}
