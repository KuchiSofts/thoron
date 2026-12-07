// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The tests of `thoron-qa-adblock-lists adblock-resources-check`: signed updates of Thoron adblock's scriptlets: the
//! offline check (ROADMAP P5.23).

use base64::engine::general_purpose::STANDARD;
use base64::Engine;
use thoron_adblock_resources as ar;
use thoron_common::pyjson::{json, Value};
use thoron_qa::py;

use super::{golden, repr, TempDir};
use crate::adblock_resources_check as rc;

fn shipped() -> String {
    py::dumps(
        &json!([{"name": "noop.js", "aliases": [], "kind": {"mime": "application/javascript"},
                       "content": STANDARD.encode(b"(function() {})();")}]),
    )
}

// BuiltInKeyTests

#[test]
fn test_the_key_comes_from_the_builds_settings() {
    let d = TempDir::new("resources-test-");
    let browser = d.0.join("thoron.exe");
    // no settings next to the program
    assert_eq!(rc::built_in_key(&browser).unwrap(), None);
    std::fs::write(d.0.join("args.gn"), "thoron_adblock_resources_public_key = \"\"\n").unwrap();
    assert_eq!(rc::built_in_key(&browser).unwrap(), None);
    std::fs::write(
        d.0.join("args.gn"),
        "is_official_build = true\nthoron_adblock_resources_public_key = \"lGdv/94S9QTJ9YSGaw0=\"\n",
    )
    .unwrap();
    assert_eq!(
        rc::built_in_key(&browser).unwrap().as_deref(),
        Some("lGdv/94S9QTJ9YSGaw0=")
    );
}

// StepTests

#[test]
fn test_the_marking_scriptlet_is_added() {
    let items = py::loads(&rc::with_mark(&shipped(), "A").unwrap()).unwrap();
    let names: Vec<Value> = items.as_array().unwrap().iter().map(|i| i["name"].clone()).collect();
    assert_eq!(names, vec![json!("noop.js"), json!("thoron-resources-mark.js")]);
    let last = items.as_array().unwrap().last().unwrap();
    let code = STANDARD.decode(last["content"].as_str().unwrap()).unwrap();
    assert!(String::from_utf8(code).unwrap().contains("'A'"));
}

#[test]
fn test_a_forged_file_no_longer_verifies() {
    let (private, public) = ar::keygen().unwrap();
    let signed = ar::sign(&rc::with_mark(&shipped(), "A").unwrap(), rc::NEW, &private).unwrap();
    assert_eq!(ar::verify(&signed, &public).as_deref(), Some(rc::NEW));
    assert_eq!(ar::verify(&rc::forge(&signed).unwrap(), &public), None);
}

#[test]
fn test_the_stored_serial() {
    let d = TempDir::new("resources-test-");
    let profile = &d.0;
    assert_eq!(rc::stored_serial(profile).unwrap(), None);
    std::fs::create_dir(profile.join("Thoron Adblock")).unwrap();
    std::fs::write(
        profile.join("Thoron Adblock").join("resources.signed"),
        "thoron-adblock-resources 1\nserial: 2026120200\nsignature: x\n\n[]",
    )
    .unwrap();
    assert_eq!(rc::stored_serial(profile).unwrap().as_deref(), Some("2026120200"));
}

#[test]
fn test_step_problems() {
    assert!(rc::step_problems("s", &json!("A"), Some("A"), Some("1"), Some("1")).is_empty());
    assert_eq!(
        rc::step_problems("s", &Value::Null, Some("A"), None, Some("1")).len(),
        2
    );
}

#[test]
fn test_the_texts_are_the_python_checks() {
    assert_eq!(
        rc::with_mark(golden::RESOURCES_SHIPPED, "A").unwrap(),
        golden::RESOURCES_WITH_MARK
    );
    assert_eq!(
        repr(&rc::step_problems("s", &Value::Null, Some("A"), None, Some("1"))),
        golden::RESOURCES_STEP
    );
}

#[test]
fn test_what_is_no_resource_list_is_refused() {
    let (private, _) = ar::keygen().unwrap();
    for (text, words) in [
        ("{}", "not a list of resources"),
        ("[]", "not a list of resources"),
        ("[{\"name\": \"a\"}]", "not a resource: {'name': 'a'}"),
        ("[{\"name\": \"a\", \"kind\": {}, \"content\": \"%%\"}]", ""),
    ] {
        let e = ar::sign(text, rc::NEW, &private).unwrap_err();
        assert!(e.to_string().contains(words), "{text}: {e}");
    }
    assert!(ar::sign(&shipped(), "20261201", &private)
        .unwrap_err()
        .to_string()
        .contains("ten digits"));
}

#[test]
fn test_the_server_hands_out_the_update_when_there_is_one() {
    let lists = [("easylist".to_string(), "||ads.test^\n".to_string())];
    let server = rc::Server::start(lists.into_iter().collect()).unwrap();
    let get = |path: &str| {
        thoron_qa::http::fetch(
            "GET",
            &format!("http://127.0.0.1:{}{path}", server.port),
            None,
            &[],
            10.0,
        )
        .unwrap()
    };
    assert_eq!(get(rc::RESOURCES_PATH).status, 404);
    assert_eq!(server.resource_requests(), 1);
    server.set_resources(Some("signed"));
    let reply = get(rc::RESOURCES_PATH);
    assert_eq!((reply.status, reply.body.as_slice()), (200, &b"signed"[..]));
    assert_eq!(server.resource_requests(), 2);
    assert_eq!(get("/lists/easylist.txt").body, b"||ads.test^\n");
    assert_eq!(get("/lists/other.txt").status, 404);
    assert!(String::from_utf8(get("/page.html?x").body)
        .unwrap()
        .contains("<title>resources</title>"));
    assert_eq!(get("/page.html").header("Cache-Control"), Some("no-store"));
}
