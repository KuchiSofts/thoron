// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The tests of `thoron-qa-adblock-ui adblock-grid-check`: native ad blocking, the menu's grid of rules: the offline
//! check (ROADMAP P5.45).

use thoron_common::pyjson::{json, Value};

use crate::adblock_grid_check as gc;

const AD: &str = "ads.example";

fn grid(rows: Vec<Value>, changed: bool) -> Value {
    json!({"hidden": false, "changed": changed, "rows": rows})
}

fn types() -> Vec<Value> {
    (0..gc::TYPE_ROWS)
        .map(|i| json!({"name": format!("t{i}"), "n": "", "type": true, "global": "", "local": ""}))
        .collect()
}

fn host_row(name: &str, n: &str) -> Value {
    json!({"name": name, "n": n, "type": false, "global": "", "local": ""})
}

#[test]
fn test_a_good_grid() {
    let mut rows = types();
    rows.extend([
        host_row(gc::PAGE_HOST, ""),
        host_row(gc::OTHER_HOST, "1"),
        host_row(AD, "1/1"),
    ]);
    assert_eq!(gc::rows_problems(&grid(rows, false), AD).unwrap(), Vec::<String>::new());
}

#[test]
fn test_what_is_missing_is_named() {
    let mut rows: Vec<Value> = types().into_iter().take(3).collect();
    rows.extend([host_row(gc::OTHER_HOST, "1"), host_row(AD, "1")]);
    let found = gc::rows_problems(&grid(rows, true), AD).unwrap();
    assert_eq!(found.len(), 4, "{found:?}");
    assert_eq!(
        gc::rows_problems(&json!({"hidden": true}), AD).unwrap(),
        ["rows: the grid is not shown"]
    );
    assert_eq!(
        found[1],
        "rows: the page's own host is not the first (['other-grid.test', 'ads.example'])"
    );
}

#[test]
fn test_each_step_as_wanted() {
    let block = gc::saved_rule(gc::PAGE_HOST, gc::OTHER_HOST, "block");
    let cases = [
        (
            "block",
            json!({"other": false, "ad": false, "changed": true, "saved": "", "local": "block set"}),
        ),
        (
            "save",
            json!({"changed": false, "saved": format!("{block}\n"), "local": "block set"}),
        ),
        (
            "allow",
            json!({"other": false, "ad": true, "changed": true, "saved": format!("{block}\n"), "local": "allow set"}),
        ),
        (
            "revert",
            json!({"other": false, "ad": false, "changed": false, "saved": format!("{block}\n"), "local": ""}),
        ),
        (
            "inherit",
            json!({"changed": true, "local": "block inherited", "global": "block set"}),
        ),
        (
            "cleared",
            json!({"other": true, "changed": false, "saved": "# mine\n", "local": ""}),
        ),
    ];
    for (step, seen) in cases {
        assert_eq!(
            gc::step_problems(step, &seen, AD).unwrap(),
            Vec::<String>::new(),
            "{step}"
        );
    }
}

#[test]
fn test_what_differs_is_named() {
    let found = gc::step_problems(
        "block",
        &json!({"other": true, "ad": false, "changed": false,
                "saved": gc::saved_rule(gc::PAGE_HOST, gc::OTHER_HOST, "block"), "local": "block inherited"}),
        AD,
    )
    .unwrap();
    assert_eq!(found.len(), 4, "{found:?}");
    assert_eq!(
        found,
        [
            "block: other is True, not False",
            "block: changed is False, not True",
            "block: the local cell shows 'block inherited', not 'block set'",
            "block: My rules on disk have 'grid-check.test other-grid.test * block'",
        ]
    );
    let found = gc::step_problems(
        "cleared",
        &json!({"other": true, "changed": false, "saved": format!("* {} * block\n", gc::OTHER_HOST), "local": ""}),
        AD,
    )
    .unwrap();
    assert_eq!(found.len(), 1, "{found:?}");
}

#[test]
fn test_the_page() {
    let html = gc::page_html(AD);
    assert!(html.contains(&format!("src=\"http://{AD}/ad.png\"")));
    assert!(html.contains(&format!("src=\"http://{}/lib.js\"", gc::OTHER_HOST)));
}

#[test]
fn test_shown_and_saved() {
    let rule = gc::saved_rule(gc::PAGE_HOST, gc::OTHER_HOST, "block");
    let before = json!({"shown": true, "lines": format!("+ {rule}")});
    assert_eq!(
        gc::for_now_problems(&before, &format!("{rule}\n"), &json!({"shown": false})).unwrap(),
        Vec::<String>::new()
    );
    assert_eq!(
        gc::for_now_problems(&json!({"shown": false}), "", &json!({"shown": true}))
            .unwrap()
            .len(),
        3
    );
}

/// What the grid never gives, judged as Python 3.12 judged it (its words recorded).
#[test]
fn test_a_grid_of_another_shape_ends_as_python_ended() {
    use crate::adblock_grid_check::{for_now_problems, rows_problems, PAGE_HOST};
    use thoron_common::pyjson::json;
    let rows = |grid: thoron_common::pyjson::Value| rows_problems(&grid, "ads.example").map_err(|e| e.line());
    assert_eq!(
        rows(json!({"rows": 5})),
        Err("TypeError: 'int' object is not iterable".into())
    );
    assert_eq!(rows(json!({"rows": [{"name": "a"}]})), Err("KeyError: 'type'".into()));
    assert_eq!(rows(json!({"rows": [{"type": false}]})), Err("KeyError: 'name'".into()));
    assert_eq!(
        rows(json!([1])),
        Err("AttributeError: 'list' object has no attribute 'get'".into())
    );
    assert_eq!(
        rows(json!({"rows": ["ab"]})),
        Err("TypeError: string indices must be integers, not 'str'".into())
    );
    assert_eq!(
        rows(json!({"rows": [{"name": PAGE_HOST, "type": false, "n": 5}]})),
        Ok(vec![
            "rows: 0 type rows, not 7".to_string(),
            "rows: no row with requests for the other host (None)".to_string(),
            "rows: the ad host's row does not show it blocked (None)".to_string(),
        ])
    );
    assert_eq!(
        for_now_problems(&json!({"shown": 1, "lines": 5}), "", &json!({})).map_err(|e| e.line()),
        Err("AttributeError: 'int' object has no attribute 'splitlines'".into())
    );
}
