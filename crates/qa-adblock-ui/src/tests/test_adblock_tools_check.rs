// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The tests of `thoron-qa-adblock-ui adblock-tools-check`: native ad blocking, the tools of chrome://adblock: the
//! offline check (ROADMAP P5.54).

use thoron_common::pyjson::{json, Value};

use crate::adblock_tools_check as tc;

fn row(name: &str) -> Value {
    row_of(name, "allowed", "image")
}

fn row_of(name: &str, kind: &str, type_: &str) -> Value {
    json!({"kind": kind, "type": type_, "url": format!("http://{}/{name}", tc::PLAIN_HOST)})
}

fn with(base: &Value, changes: Value) -> Value {
    let mut out = base.clone();
    for (k, v) in changes.as_object().unwrap() {
        out[k] = v.clone();
    }
    out
}

#[test]
fn test_the_bad_line_alone_is_named() {
    let head = "These lines are not filters this blocker can use: ";
    assert_eq!(
        tc::filters_problems(&format!("{head}{} (unrecognised option)", tc::BAD_FILTER)),
        Vec::<String>::new()
    );
    assert_eq!(tc::filters_problems("Your filters were saved and are in use.").len(), 1);
    let found = tc::filters_problems(&format!("{head}{} (x) | {} (y)", tc::GOOD_FILTER, tc::BAD_FILTER));
    assert_eq!(found.len(), 1);
    assert!(found[0].contains("good filter"));
}

#[test]
fn test_the_hide_rules_that_hid_something() {
    let mut hidden: Vec<&str> = tc::HIDDEN.to_vec();
    hidden.sort();
    let mut rows: Vec<Value> = hidden
        .iter()
        .map(|u| json!({"kind": "blocked", "type": "cosmetic", "url": u, "shown": "hidden"}))
        .collect();
    rows.extend(
        tc::INJECTED
            .iter()
            .map(|u| json!({"kind": "blocked", "type": "scriptlet", "url": u, "shown": "injected"})),
    );
    let mut more = rows.clone();
    more.push(row("pic.png"));
    assert_eq!(
        tc::hidden_problems(&Value::List(more), &json!(1)).unwrap(),
        Vec::<String>::new()
    );
    assert_eq!(tc::hidden_problems(&json!(rows[..1]), &json!(1)).unwrap().len(), 2);
    assert_eq!(tc::hidden_problems(&json!(rows), &Value::Null).unwrap().len(), 1);
    rows[0]["shown"] = json!("blocked");
    assert_eq!(tc::hidden_problems(&json!(rows), &json!(1)).unwrap().len(), 1);
    assert_eq!(
        tc::hidden_problems(&json!(rows), &json!(1)).unwrap(),
        ["hidden: they are shown as ['blocked', 'hidden']"]
    );
    assert!(tc::page_html().contains("class=\"thoron-promo\""));
}

#[test]
fn test_types() {
    let rows = vec![
        json!({"kind": "blocked", "type": "image", "url": format!("http://{}/ad.png", tc::BLOCKED_HOST)}),
        row("pic.png"),
        row_of("plain.js", "allowed", "script"),
    ];
    assert_eq!(
        tc::types_problems(&json!(["image", "script"]), &json!(rows), &json!(rows[2..])).unwrap(),
        Vec::<String>::new()
    );
    assert_eq!(
        tc::types_problems(&json!(["image"]), &json!(rows), &json!(rows[2..]))
            .unwrap()
            .len(),
        1
    );
    assert_eq!(
        tc::types_problems(&json!(["image", "script"]), &json!(rows), &json!(rows))
            .unwrap()
            .len(),
        1
    );
    assert_eq!(
        tc::types_problems(&json!(["image", "script"]), &json!(rows[1..]), &json!(rows[2..]))
            .unwrap()
            .len(),
        1
    );
}

#[test]
fn test_pause_and_clear() {
    assert_eq!(
        tc::pause_problems(
            &json!([row("pic.png")]),
            &json!([row("while-paused.png")]),
            &json!("Resume")
        )
        .unwrap(),
        Vec::<String>::new()
    );
    assert_eq!(
        tc::pause_problems(&json!([row("while-paused.png")]), &json!([]), &json!("Pause"))
            .unwrap()
            .len(),
        3
    );
    assert_eq!(
        tc::clear_problems(&json!([]), &json!([row("after-clear.png")])).unwrap(),
        Vec::<String>::new()
    );
    assert_eq!(
        tc::clear_problems(&json!([row("x.png")]), &json!([row("while-paused.png")]))
            .unwrap()
            .len(),
        3
    );
}

#[test]
fn test_export() {
    let rows = [row("after-clear.png")];
    let url = rows[0]["url"].as_str().unwrap().to_string();
    let text = format!("2026-01-01T00:00:00.000Z\tlet through\timage\t3p\t{url}\n");
    assert_eq!(tc::export_problems(&text, &json!(rows)).unwrap(), Vec::<String>::new());
    assert_eq!(tc::export_problems("", &json!(rows)).unwrap().len(), 2);
    assert_eq!(
        tc::export_problems(&format!("a\tb\tc\t{url}\n"), &json!(rows))
            .unwrap()
            .len(),
        1
    );
}

#[test]
fn test_sites() {
    let exported = tc::WANTED_SITES.join("\n") + "\n";
    assert_eq!(
        tc::sites_problems(&json!("3 sites were allowed."), &json!(tc::WANTED_SITES), &exported).unwrap(),
        Vec::<String>::new()
    );
    assert_eq!(
        tc::sites_problems(&json!("0 sites were allowed."), &json!([]), "")
            .unwrap()
            .len(),
        7
    );
}

#[test]
fn test_the_import_file_has_each_kind_of_line() {
    let lines: Vec<&str> = tc::IMPORTED_SITES.lines().collect();
    assert!(lines.contains(&"imported-one.test"));
    assert!(lines.iter().any(|line| line.starts_with("[*.]")));
    assert!(lines.iter().any(|line| line.starts_with("https://")));
    assert!(lines.iter().any(|line| line.starts_with('#')));
}

#[test]
fn test_rules() {
    let rule_box = format!("* a.test * noop\n{}", tc::IMPORTED_RULES);
    assert_eq!(tc::rules_problems(&rule_box, &rule_box), Vec::<String>::new());
    assert_eq!(tc::rules_problems("", "x").len(), 2);
}

#[test]
fn test_look() {
    let seen = json!({"settings-accent": "#ff0000", "settings-titles": 0, "menu-accent": "#ff0000",
                      "menu-titles": 0, "storage": "Storage used: 12.3 MB", "reloaded": true});
    assert_eq!(tc::look_problems(&seen), Vec::<String>::new());
    assert_eq!(
        tc::look_problems(&with(
            &seen,
            json!({"menu-titles": 3, "storage": "", "reloaded": false})
        ))
        .len(),
        3
    );
}

#[test]
fn test_colorblind() {
    assert_eq!(
        tc::colorblind_problems(true, &json!({"class": true, "allow": "#1a73e8"})).unwrap(),
        Vec::<String>::new()
    );
    assert_eq!(
        tc::colorblind_problems(false, &json!({"class": false, "allow": "#1e8e3e"})).unwrap(),
        Vec::<String>::new()
    );
    assert_eq!(
        tc::colorblind_problems(true, &json!({"class": true, "allow": "#1e8e3e"}))
            .unwrap()
            .len(),
        1
    );
    assert_eq!(
        tc::colorblind_problems(false, &json!({"class": false, "allow": "#1a73e8"}))
            .unwrap()
            .len(),
        1
    );
    // both shades named at once, as a page that is light or dark by itself writes them
    assert_eq!(
        tc::colorblind_problems(true, &json!({"class": true, "allow": "light-dark(#1a73e8, #8ab4f8)"})).unwrap(),
        Vec::<String>::new()
    );
    assert_eq!(
        tc::colorblind_problems(false, &json!({"class": false, "allow": "light-dark(#1e8e3e, #81c995)"})).unwrap(),
        Vec::<String>::new()
    );
}

#[test]
fn test_info() {
    let text = "Thoron 158.0.8127.3006\nLists in use:\n  EasyList (100 rules)\nMy filters: 1 rules\n\
                My rules: 1 lines\nAllowed sites: 3, sites with switches: 0\nSettings changed: colorblind: true\n\
                Last looked for updates: never\n";
    assert_eq!(tc::info_problems(text), Vec::<String>::new());
    assert_eq!(
        tc::info_problems(&format!("{text}http://{}/\n", tc::PAGE_HOST)).len(),
        1
    );
    assert_eq!(tc::info_problems("").len(), 7);
    // any Chromium the build is on (P2.28: 159), but always the four-part build number
    assert_eq!(
        tc::info_problems(&text.replace("Thoron 158.0.8127.3006", "Thoron 159.0.8154.1300")),
        Vec::<String>::new()
    );
    assert_eq!(
        tc::info_problems(&text.replace("Thoron 158.0.8127.3006", "Thoron 0.1.1")).len(),
        1
    );
    assert_eq!(tc::info_problems("")[0], "info: the first line is []");
}

#[test]
fn test_the_page() {
    let html = tc::page_html();
    assert!(html.contains(&format!("src=\"http://{}/ad.png\"", tc::BLOCKED_HOST)));
    assert!(html.contains(&format!("src=\"http://{}/plain.js\"", tc::PLAIN_HOST)));
    assert!(html.contains(tc::TITLE));
    assert!(tc::request("x").contains(&format!("//{}/x.png", tc::PLAIN_HOST)));
}

#[test]
fn a_saved_file_is_read_once_it_is_complete() {
    let dir = std::env::temp_dir().join(format!("thoron-qa-g2-tools-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("my-rules-1.txt.crdownload"), "partial").unwrap();
    assert_eq!(tc::wait_file(&dir, "my-rules-*.txt", 0.6).unwrap(), "");
    std::fs::write(dir.join("my-rules-1.txt"), "a\r\nb\n").unwrap();
    assert_eq!(tc::wait_file(&dir, "my-rules-*.txt", 5.0).unwrap(), "a\nb\n");
    let _ = std::fs::remove_dir_all(&dir);
}

/// Rows and answers a page never gives, judged as Python 3.12 judged them (its words recorded).
#[test]
fn test_rows_and_answers_of_another_shape_end_as_python_ended() {
    fn line(r: thoron_qa::error::Result<Vec<String>>) -> String {
        match r {
            Ok(found) => format!("{found:?}"),
            Err(e) => e.line(),
        }
    }
    let both = json!(["image", "script"]);
    let none = json!([]);
    for (rows, script, want) in [
        (json!(5), json!([]), "TypeError: 'int' object is not iterable"),
        (
            json!(["x"]),
            json!([]),
            "TypeError: string indices must be integers, not 'str'",
        ),
        (json!([{"url": "u"}]), json!([]), "KeyError: 'kind'"),
        (
            json!([{"kind": "blocked", "url": 5}]),
            json!([]),
            "TypeError: argument of type 'int' is not iterable",
        ),
        (json!([]), Value::Null, "TypeError: 'NoneType' object is not iterable"),
        (
            json!([]),
            json!({"a": 1}),
            "TypeError: string indices must be integers, not 'str'",
        ),
    ] {
        assert_eq!(
            line(tc::types_problems(&both, &rows, &script)),
            want,
            "{rows:?} {script:?}"
        );
    }
    assert_eq!(
        line(tc::types_problems(&json!(5), &none, &none)),
        "TypeError: argument of type 'int' is not iterable"
    );
    assert_eq!(
        line(tc::hidden_problems(
            &json!([{"type": "scriptlet", "url": [1]}]),
            &json!(1)
        )),
        "TypeError: unhashable type: 'list'"
    );
    assert_eq!(
        line(tc::hidden_problems(
            &json!([{"type": "cosmetic", "url": 1, "shown": "hidden"}, {"type": "cosmetic", "url": "a", "shown": "hidden"}]),
            &json!(1)
        )),
        "TypeError: '<' not supported between instances of 'str' and 'int'"
    );
    assert_eq!(
        line(tc::hidden_problems(
            &json!([{"type": "cosmetic", "url": "a", "shown": [1]}]),
            &json!(1)
        )),
        "TypeError: unhashable type: 'list'"
    );
    assert_eq!(
        line(tc::pause_problems(&json!(5), &none, &json!("Resume"))),
        "TypeError: 'int' object is not iterable"
    );
    assert_eq!(
        line(tc::clear_problems(&json!(5), &none)),
        "TypeError: object of type 'int' has no len()"
    );
    assert_eq!(
        line(tc::export_problems("", &json!(5))),
        "TypeError: object of type 'int' has no len()"
    );
    assert_eq!(
        line(tc::export_problems("", &json!([{"url": 1}, {"url": "a"}]))),
        "TypeError: '<' not supported between instances of 'str' and 'int'"
    );
    assert_eq!(
        line(tc::sites_problems(&json!("3 sites were allowed."), &json!(5), "")),
        "TypeError: argument of type 'int' is not iterable"
    );
    assert_eq!(
        line(tc::colorblind_problems(true, &json!([]))),
        "AttributeError: 'list' object has no attribute 'get'"
    );
    assert_eq!(
        line(tc::colorblind_problems(true, &json!({"class": true, "allow": 5}))),
        "AttributeError: 'int' object has no attribute 'lower'"
    );
    // `is True` fails first, so the colour is never read
    assert_eq!(
        tc::colorblind_problems(true, &json!({"class": 1, "allow": 5})).unwrap(),
        ["colorblind: with the setting on the menu has {'class': 1, 'allow': 5}"]
    );
}
