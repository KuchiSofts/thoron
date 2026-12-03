// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The tests of tools/credits/tests/test_contributors.py, under the same names, and the program's own.

use super::*;
use serde_json::json;
use thoron_common::python::TempDir;

fn list(value: Value) -> Vec<Value> {
    value.as_array().unwrap().clone()
}

fn lines(text: &str) -> Vec<String> {
    splitlines(strip(text)).into_iter().map(str::to_string).collect()
}

#[test]
fn test_render_orders_and_excludes_bots() {
    let data = list(json!([
        {"type": "User", "login": "a", "contributions": 5},
        {"type": "User", "login": "b", "contributions": 9},
        {"type": "Anonymous", "name": "Zed", "contributions": 5},
        {"type": "Bot", "login": "x[bot]", "contributions": 50},
    ]));
    assert_eq!(
        lines(&render_contributors(&data).unwrap()),
        [
            "- [@b](https://github.com/b) (9 commits)",
            "- [@a](https://github.com/a) (5 commits)",
            "- Zed (5 commits)"
        ]
    );
    assert!(!render_contributors(&data).unwrap().contains("x[bot]"));
}

#[test]
fn test_replace_section_idempotent() {
    let text = format!("before\n{START}\nold\n{END}\nafter\n");
    let once = replace_section(&text, "- new\n", START, END).unwrap();
    let twice = replace_section(&once, "- new\n", START, END).unwrap();
    assert_eq!(once, twice);
    assert!(once.starts_with("before\n") && once.ends_with("after\n"));
    assert!(once.contains("- new"));
    assert!(!once.contains("old"));
}

#[test]
fn test_replace_section_requires_markers() {
    assert!(replace_section("no markers here", "- x\n", START, END).is_err());
}

#[test]
fn test_bot_like_anonymous_names_excluded() {
    let data = list(json!([
        {"type": "Anonymous", "name": "CI", "contributions": 1},
        {"type": "Anonymous", "name": "github-actions[bot]", "contributions": 3},
        {"type": "Anonymous", "name": "Real Person", "contributions": 1},
    ]));
    assert_eq!(
        lines(&render_contributors(&data).unwrap()),
        ["- Real Person (1 commit)"]
    );
}

#[test]
fn test_main_keeps_file_when_markers_missing() {
    let tmp = TempDir::new("thoron-test-").unwrap();
    let credits = tmp.path().join("CREDITS.md");
    let original = "# Credits\nhand-written text, no markers\n";
    fs::write(&credits, original).unwrap();
    let data = tmp.path().join("c.json");
    fs::write(&data, r#"[{"type": "User", "login": "a", "contributions": 1}]"#).unwrap();
    let done = run(
        "Alex313031/thorium",
        &credits.to_string_lossy(),
        Some(&data.to_string_lossy()),
    );
    assert!(done.is_err());
    assert_eq!(fs::read_to_string(&credits).unwrap(), original);
}

// --- what the Rust program does itself -----------------------------------------------------

#[test]
fn the_section_is_rewritten_with_unix_line_ends_and_counted() {
    let tmp = TempDir::new("thoron-test-").unwrap();
    let credits = tmp.path().join("CREDITS.md");
    fs::write(&credits, format!("# Credits\r\n{START}\r\nold\r\n{END}\r\nend\r\n")).unwrap();
    let data = tmp.path().join("c.json");
    fs::write(
        &data,
        r#"[{"type": "User", "login": "a", "contributions": 2}, {"type": "Anonymous", "name": "B"}]"#,
    )
    .unwrap();
    let file = credits.to_string_lossy().into_owned();
    assert_eq!(
        run("x/y", &file, Some(&data.to_string_lossy())).unwrap(),
        format!("{file}: 2 contributor entries written")
    );
    assert_eq!(
        fs::read_to_string(&credits).unwrap(),
        format!("# Credits\n{START}\n- [@a](https://github.com/a) (2 commits)\n- B (0 commits)\n{END}\nend\n")
    );
    assert!(!tmp.path().join("CREDITS.md.tmp").exists());
}

#[test]
fn pages_of_the_github_api_are_read_one_after_another() {
    let items = pages("[{\"login\": \"a\"}]\n[{\"login\": \"b\"}][]\n").unwrap();
    assert_eq!(items.len(), 2);
    assert!(pages("{\"a\": 1}").is_err());
    assert!(pages("[1] x").is_err());
    assert_eq!(pages(" \n").unwrap(), Vec::<Value>::new());
}

#[test]
fn counts_and_names_as_python_reads_them() {
    let data = list(json!([
        {"type": "Anonymous", "name": "Text count", "contributions": " 1_0 "},
        {"type": "Anonymous", "name": "cut", "contributions": 3.9},
        {"type": "Anonymous", "contributions": 1},
        {"type": "User", "login": "", "name": "No login", "contributions": 1},
        {"type": "Anonymous", "name": "Build Bot", "contributions": 1},
    ]));
    assert_eq!(
        lines(&render_contributors(&data).unwrap()),
        [
            "- Text count (10 commits)",
            "- cut (3 commits)",
            "- No login (1 commit)",
            "- Unknown contributor (1 commit)"
        ]
    );
    assert!(render_contributors(&list(json!([{"contributions": null}]))).is_err());
    assert!(render_contributors(&list(json!(["a"]))).is_err());
}
