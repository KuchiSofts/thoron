// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The tests of `thoron-credits`: the Python tool's tests, under the same names, and the program's own.

use super::*;
use thoron_common::python::TempDir;

fn list(json: &str) -> Vec<Value> {
    pyjson::loads(json).unwrap().into_list().unwrap()
}

fn lines(text: &Text) -> Vec<String> {
    let text = text.to_string_lossy();
    splitlines(strip(&text)).into_iter().map(str::to_string).collect()
}

fn section(text: &str, body: &str) -> Result<String, Error> {
    replace_section(&Text::from(text), &Text::from(body), START, END).map(|t| t.to_string_lossy())
}

#[test]
fn test_render_orders_and_excludes_bots() {
    let data = list(
        r#"[{"type": "User", "login": "a", "contributions": 5},
            {"type": "User", "login": "b", "contributions": 9},
            {"type": "Anonymous", "name": "Zed", "contributions": 5},
            {"type": "Bot", "login": "x[bot]", "contributions": 50}]"#,
    );
    assert_eq!(
        lines(&render_contributors(&data).unwrap()),
        [
            "- [@b](https://github.com/b) (9 commits)",
            "- [@a](https://github.com/a) (5 commits)",
            "- Zed (5 commits)"
        ]
    );
    assert!(!render_contributors(&data).unwrap().to_string_lossy().contains("x[bot]"));
}

#[test]
fn test_replace_section_idempotent() {
    let text = format!("before\n{START}\nold\n{END}\nafter\n");
    let once = section(&text, "- new\n").unwrap();
    let twice = section(&once, "- new\n").unwrap();
    assert_eq!(once, twice);
    assert!(once.starts_with("before\n") && once.ends_with("after\n"));
    assert!(once.contains("- new"));
    assert!(!once.contains("old"));
}

#[test]
fn test_replace_section_requires_markers() {
    assert_eq!(
        section("no markers here", "- x\n").unwrap_err().to_string(),
        format!("ValueError: markers {START} ... {END} not found")
    );
}

#[test]
fn test_bot_like_anonymous_names_excluded() {
    let data = list(
        r#"[{"type": "Anonymous", "name": "CI", "contributions": 1},
            {"type": "Anonymous", "name": "github-actions[bot]", "contributions": 3},
            {"type": "Anonymous", "name": "Real Person", "contributions": 1}]"#,
    );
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
    // a page that is a dict adds its keys, as list.extend(dict) does
    assert_eq!(pages("{\"a\": 1}").unwrap().len(), 1);
    assert_eq!(
        pages("[1] x").unwrap_err().to_string(),
        "json.decoder.JSONDecodeError: Expecting value: line 1 column 5 (char 4)"
    );
    assert_eq!(
        pages("[1]\n\n[2,]").unwrap_err().to_string(),
        "json.decoder.JSONDecodeError: Expecting value: line 3 column 4 (char 8)"
    );
    assert_eq!(pages(" \n").unwrap().len(), 0);
}

#[test]
fn counts_and_names_as_python_reads_them() {
    let data = list(
        r#"[{"type": "Anonymous", "name": "Text count", "contributions": " 1_0 "},
            {"type": "Anonymous", "name": "cut", "contributions": 3.9},
            {"type": "Anonymous", "contributions": 1},
            {"type": "User", "login": "", "name": "No login", "contributions": 1},
            {"type": "Anonymous", "name": "Build Bot", "contributions": 1},
            {"type": "Anonymous", "name": "big", "contributions": 1e30}]"#,
    );
    assert_eq!(
        lines(&render_contributors(&data).unwrap()),
        [
            "- big (1000000000000000019884624838656 commits)",
            "- Text count (10 commits)",
            "- cut (3 commits)",
            "- No login (1 commit)",
            "- Unknown contributor (1 commit)"
        ]
    );
}

/// Python's exceptions, word for word (checked against the Python tool).
#[test]
fn what_stops_it_is_what_stopped_python() {
    let error = |json: &str| {
        let data = pyjson::loads(json).unwrap();
        items(&data)
            .and_then(|items| render_contributors(&items))
            .unwrap_err()
            .to_string()
    };
    assert_eq!(
        error(r#"[{"contributions": null}]"#),
        "TypeError: int() argument must be a string, a bytes-like object or a real number, not 'NoneType'"
    );
    assert_eq!(error(r#"["a"]"#), "AttributeError: 'str' object has no attribute 'get'");
    assert_eq!(
        error(r#"{"a": 1}"#),
        "AttributeError: 'str' object has no attribute 'get'"
    );
    assert_eq!(error("5"), "TypeError: 'int' object is not iterable");
    assert_eq!(
        error(r#"[{"login": "n", "contributions": "x"}]"#),
        "ValueError: invalid literal for int() with base 10: 'x'"
    );
    // int() of a text exactly as Python's: U+001C is no space to it, and a NUL ends what it reads
    assert_eq!(
        error(r#"[{"login": "n", "contributions": "\u001c5"}]"#),
        r"ValueError: invalid literal for int() with base 10: '\x1c5'"
    );
    assert_eq!(
        error(&format!(
            r#"[{{"login": "n", "contributions": "{}\u0000"}}]"#,
            "1".repeat(5000)
        )),
        "ValueError: Exceeds the limit (4300 digits) for integer string conversion: value has 5000 digits; use \
         sys.set_int_max_str_digits() to increase the limit"
    );
    assert_eq!(
        error(r#"[{"login": "n", "contributions": NaN}]"#),
        "ValueError: cannot convert float NaN to integer"
    );
    assert_eq!(
        error(r#"[{"type": "User", "login": 5, "contributions": 1}]"#),
        "AttributeError: 'int' object has no attribute 'lower'"
    );
}

#[test]
fn a_huge_count_stays_exact() {
    let data = list(r#"[{"login": "a", "contributions": 123456789012345678901234567890}]"#);
    assert_eq!(
        lines(&render_contributors(&data).unwrap()),
        ["- a (123456789012345678901234567890 commits)"]
    );
}

/// gh's output as Python's subprocess.run read it (checked against the Python tool with a stand-in gh).
#[test]
fn gh_output_as_python_reads_it() {
    let args = gh_args("o/r");
    let mut said = Vec::new();
    let read = |out: &[u8], err: &[u8], code: i64, threads: bool, said: &mut Vec<u8>| {
        read_gh(&args, out, err, code, threads, said).map_err(|e| e.to_string())
    };
    assert_eq!(read(b"[1]\r\n[2]", b"", 0, true, &mut said).unwrap().len(), 2);
    assert_eq!(
        read(b"[]", b"", 3_221_225_477, true, &mut said).unwrap_err(),
        "subprocess.CalledProcessError: Command '['gh', 'api', '--paginate', \
         'repos/o/r/contributors?anon=1&per_page=100']' returned non-zero exit status 3221225477."
    );
    assert!(said.is_empty());
    // Windows: the reader thread reports it, the program goes on (stderr) or stops at len(None) (stdout)
    assert_eq!(read(b"[]", b"\xff", 0, true, &mut said).unwrap().len(), 0);
    assert_eq!(
        String::from_utf8_lossy(&said),
        "Exception in thread Thread-2 (_readerthread):\nUnicodeDecodeError: 'utf-8' codec can't decode byte 0xff in \
         position 0: invalid start byte\n"
    );
    assert_eq!(
        read(b"[\xff]", b"", 0, true, &mut Vec::new()).unwrap_err(),
        "TypeError: object of type 'NoneType' has no len()"
    );
    // elsewhere it is raised
    assert_eq!(
        read(b"[\xff]", b"", 0, false, &mut said).unwrap_err(),
        "UnicodeDecodeError: 'utf-8' codec can't decode byte 0xff in position 1: invalid start byte"
    );
}
