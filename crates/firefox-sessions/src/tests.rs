// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The tests of `thoron-firefox-sessions`: the Python tool's tests, under the same names, and the ones for what the
//! Rust program does itself (its own LZ4 decoder, and readings and fuzzer inputs that are the Python tool's).

use super::*;
use std::fs::File;
use std::time::{Duration, SystemTime};
use thoron_common::pyrandom::Random;
use thoron_common::python::repr;

fn golden_folder() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tools/migrate/tests/data/sessions/firefox")
}

fn page(n: impl std::fmt::Display) -> String {
    format!(r#"{{"url": "https://example.com/{n}", "title": "Page {n}"}}"#)
}

/// A session's JSON text, packed as Firefox packs it.
fn packed(state: &str) -> Vec<u8> {
    let value = pyjson::loads(state).unwrap();
    encode_mozlz4(&pyjson::dumps_bytes(&value, pyjson::Style::default()))
}

fn read(state: &str) -> FirefoxReading {
    read_firefox_session(&packed(state)).unwrap()
}

fn urls(navigations: &[Navigation]) -> Vec<&str> {
    navigations.iter().map(|n| n.url.as_str()).collect()
}

fn session_error<T: std::fmt::Debug>(result: Result<T, SessionError>) -> String {
    match result {
        Err(e) => e.0,
        Ok(done) => panic!("read: {done:?}"),
    }
}

fn refusal<T: std::fmt::Debug>(result: Result<T, ImportError>) -> String {
    match result {
        Err(e) => e.to_string(),
        Ok(done) => panic!("not refused: {done:?}"),
    }
}

// --- Lz4Tests --------------------------------------------------------------------------------------------------

#[test]
fn test_all_literals_round_trip() {
    for size in [0usize, 1, 14, 15, 16, 269, 270, 271, 5000] {
        let mut rng = Random::new(size as i64);
        let data: Vec<u8> = (0..size).map(|_| rng.randrange(256) as u8).collect();
        assert_eq!(decode_mozlz4(&encode_mozlz4(&data)).unwrap(), data);
    }
}

#[test]
fn test_copies_and_overlapping_copies() {
    // "abc" then a copy of 9 from 3 back (overlapping) then literals "xyz"
    let mut block = vec![0x35];
    block.extend(b"abc");
    block.extend(3u16.to_le_bytes());
    block.push(0x30);
    block.extend(b"xyz");
    assert_eq!(lz4_block(&block, 3 + 9 + 3).unwrap(), b"abcabcabcabcxyz");
    let mut long_copy = vec![0x1F, b'a'];
    long_copy.extend(1u16.to_le_bytes());
    long_copy.extend([255, 3, 0x10, b'b']);
    let mut want = vec![b'a'; 1 + 277];
    want.push(b'b');
    assert_eq!(lz4_block(&long_copy, 1 + 15 + 255 + 3 + 4 + 1).unwrap(), want);
}

#[test]
fn test_bad_blocks_are_refused() {
    let with_offset = |offset: u16| {
        let mut block = vec![0x10, b'a'];
        block.extend(offset.to_le_bytes());
        block.extend([0x10, b'b']);
        block
    };
    let bad: [(&str, Vec<u8>); 6] = [
        ("a copy before the start", with_offset(2)),
        ("offset zero", with_offset(0)),
        ("end inside an offset", vec![0x10, b'a', 0x01]),
        ("end inside a length", vec![0xF0, 0xFF]),
        ("literals past the end", vec![0x50, b'a', b'b']),
        ("nothing", vec![]),
    ];
    for (name, block) in bad {
        assert!(lz4_block(&block, 100).is_err(), "{name}");
    }
}

#[test]
fn test_the_size_must_be_exact_and_capped() {
    let data = encode_mozlz4(b"hello");
    for size in [4u32, 6, 0] {
        let mut wrong = data.clone();
        wrong[8..12].copy_from_slice(&size.to_le_bytes());
        assert!(decode_mozlz4(&wrong).is_err());
    }
    let mut huge = data.clone();
    huge[8..12].copy_from_slice(&(MOST_UNPACKED_BYTES as u32 + 1).to_le_bytes());
    assert!(session_error(decode_mozlz4(&huge)).contains("more than"));
    let mut other = b"mozLz41\0".to_vec();
    other.extend(&data[8..]);
    assert!(session_error(decode_mozlz4(&other)).contains("no mozLz4 header"));
}

#[test]
fn the_lz4_decoder_says_what_is_wrong() {
    // each check of the block names its own fault, as the Python tool's did
    let cases: [(Vec<u8>, usize, &str); 7] = [
        (vec![], 1, "the packed contents end before their last literals"),
        (vec![0xF0, 0xFF], 100, "the packed contents end inside a length"),
        (vec![0x50, b'a'], 100, "a run of literals goes past the end"),
        (vec![0x10, b'a', 0x01], 100, "the packed contents end inside an offset"),
        (
            vec![0x10, b'a', 0x02, 0x00, 0x00],
            100,
            "a copy reaches before the start",
        ),
        (
            vec![0x1F, b'a', 0x01, 0x00, 0x00],
            5,
            "a copy goes past the size the file names",
        ),
        (vec![0x20, b'a', b'b'], 3, "unpacks to 2 bytes, not the 3 it names"),
    ];
    for (block, size, want) in cases {
        assert_eq!(session_error(lz4_block(&block, size)), want);
    }
}

// --- GoldenTests: a session Firefox 160 itself wrote (thoron-qa-portable firefox-session-golden) ---------------

fn golden_data() -> Vec<u8> {
    fs::read(golden_folder().join("sessionstore.jsonlz4")).unwrap()
}

#[test]
fn test_the_reading_is_the_expected_one() {
    let expected = pyjson::loads(&fs::read_to_string(golden_folder().join("expected.json")).unwrap()).unwrap();
    assert_eq!(read_firefox_session(&golden_data()).unwrap().to_value(), expected);
}

const TITLE: &str = "Thoron session test ";

/// session-golden's `plan_problems` (crates/qa-portable) for the session it builds: where a reading differs from it.
fn plan_problems(reading: &FirefoxReading) -> Vec<String> {
    let url = &reading.windows[0].tabs[0].navigations[0].url;
    let base = &url[..url.find("/p/").unwrap() + 3];
    // (pages, current, pinned, group)
    type Planned = (&'static [&'static str], i64, bool, Option<usize>);
    let first: [Planned; 5] = [
        (&["pinned-1", "pinned-2"], 1, true, None),
        (&["work-a1", "work-a2", "work-a3"], 1, false, Some(0)),
        (&["work-b1"], 0, false, Some(0)),
        (&["later-c1", "later-c2"], 1, false, Some(1)),
        (&["plain-d1", "plain-d2", "plain-d3"], 2, false, None),
    ];
    let second: [Planned; 2] = [
        (&["notes-e1"], 0, false, Some(0)),
        (&["other-f1", "other-f2"], 1, false, None),
    ];
    let groups1 = [("Work", "blue", false), ("Later", "red", true)];
    let groups2 = [("Notes \u{e9}\u{fc}", "green", false)];
    let windows = [
        ("normal", 4i64, &first[..], &groups1[..]),
        ("minimized", 1, &second[..], &groups2[..]),
    ];
    let mut problems = Vec::new();
    type Got<'a> = Vec<(bool, Option<usize>, i64, &'a [Navigation])>;
    let same_tabs = |problems: &mut Vec<String>, where_: &str, want: &[Planned], got: Got| {
        if want.len() != got.len() {
            problems.push(format!("{where_}: {} tabs, not {}", got.len(), want.len()));
            return;
        }
        for (i, ((names, current, pinned, group), (g_pinned, g_group, g_current, navs))) in
            want.iter().zip(got).enumerate()
        {
            let py_bool = |b: bool| if b { "True" } else { "False" };
            let py_opt = |g: Option<usize>| g.map_or("None".to_string(), |g| g.to_string());
            if *pinned != g_pinned {
                problems.push(format!(
                    "{where_} tab {i}: pinned is {}, not {}",
                    py_bool(g_pinned),
                    py_bool(*pinned)
                ));
            }
            if *group != g_group {
                problems.push(format!(
                    "{where_} tab {i}: group is {}, not {}",
                    py_opt(g_group),
                    py_opt(*group)
                ));
            }
            if *current != g_current {
                problems.push(format!("{where_} tab {i}: current is {g_current}, not {current}"));
            }
            let want_urls: Vec<String> = names.iter().map(|n| format!("{base}{n}")).collect();
            if urls(navs) != want_urls {
                problems.push(format!("{where_} tab {i}: history differs"));
            } else if !names
                .iter()
                .zip(navs)
                .all(|(n, nav)| nav.title.is_empty() || nav.title == format!("{TITLE}{n}"))
            {
                problems.push(format!("{where_} tab {i}: titles differ"));
            }
        }
    };
    if reading.windows.len() != windows.len() {
        return vec![format!("{} windows, not {}", reading.windows.len(), windows.len())];
    }
    for (i, ((show, selected, tabs, groups), w)) in windows.iter().zip(&reading.windows).enumerate() {
        if w.kind != WindowType::Named("normal") {
            problems.push(format!("window {i}: type is not 'normal'"));
        }
        if w.show_state != *show {
            problems.push(format!(
                "window {i}: show_state is {}, not {}",
                repr(w.show_state),
                repr(show)
            ));
        }
        if w.selected_tab != *selected {
            problems.push(format!(
                "window {i}: selected_tab is {}, not {selected}",
                w.selected_tab
            ));
        }
        let got_groups: Vec<(&str, &str, bool)> = w
            .groups
            .iter()
            .map(|g| (g.title.as_str(), g.color, g.collapsed))
            .collect();
        if got_groups != *groups {
            problems.push(format!("window {i}: groups differ"));
        }
        let ids: Vec<&str> = w.groups.iter().map(|g| g.id.as_str()).collect();
        let got = w
            .tabs
            .iter()
            .map(|t| {
                let group = t.group.as_deref().and_then(|g| ids.iter().position(|id| *id == g));
                (t.pinned, group, t.current, t.navigations.as_slice())
            })
            .collect();
        same_tabs(&mut problems, &format!("window {i}"), tabs, got);
    }
    if reading.active_window != Some(0) {
        problems.push("the active window differs".into());
    }
    let closed: [Planned; 1] = [(&["closed-x1", "closed-x2"], 1, false, None)];
    let got = reading
        .closed_tabs
        .iter()
        .map(|t| (false, None, t.current, t.navigations.as_slice()))
        .collect();
    same_tabs(&mut problems, "recently closed", &closed, got);
    problems
}

#[test]
fn test_it_is_the_session_that_was_built() {
    let reading = read_firefox_session(&golden_data()).unwrap();
    // Firefox headless calls its first window maximized; everything else is as built
    assert_eq!(
        plan_problems(&reading),
        ["window 0: show_state is 'maximized', not 'normal'"]
    );
}

#[test]
fn test_it_names_nothing_of_the_pc_it_was_made_on() {
    assert!(private_problems(&decode_mozlz4(&golden_data()).unwrap()).is_empty());
    assert_eq!(private_problems(br"C:\Users\x"), [r"\Users\"]); // privacy-check: allow
}

#[test]
fn test_the_thoron_file_reads_back_as_the_same_session() {
    let reading = read_firefox_session(&golden_data()).unwrap();
    let back = read_session(&to_snss(
        &reading.windows,
        reading.active_window,
        13_400_000_000_000_000,
    ))
    .unwrap();
    assert!(same_session(
        (&reading.windows, reading.active_window),
        (&back.windows, back.active_window)
    )
    .is_empty());
    assert!(back.marker);
    assert_eq!(back.skipped.unknown + back.skipped.malformed, 0);
    assert_eq!(
        counts(&back.windows),
        Counts {
            windows: 2,
            tabs: 7,
            groups: 3,
            pinned: 1
        }
    );
}

// --- ReadingTests ----------------------------------------------------------------------------------------------

#[test]
fn test_only_web_pages_come_over() {
    let tabs = format!(
        r#"[{{"entries": [{{"url": "about:newtab"}}]}},
            {{"entries": [{{"url": "about:home"}}, {}, {{"url": "moz-extension://x/a.html"}}, {}], "index": 3}},
            {{"entries": [{{"url": "javascript:alert(1)"}}, {{"url": "data:text/html,x"}}]}},
            {{"entries": [{{"url": "file:///C:/notes.html", "title": "Notes"}}, {{"url": "ftp://example.com/f"}}]}}]"#,
        page(1),
        page(2)
    );
    let r = read(&format!(r#"{{"windows": [{{"tabs": {tabs}, "selected": 2}}]}}"#));
    let w = &r.windows[0];
    let all: Vec<Vec<&str>> = w.tabs.iter().map(|t| urls(&t.navigations)).collect();
    assert_eq!(
        all,
        [
            vec!["https://example.com/1", "https://example.com/2"],
            vec!["file:///C:/notes.html", "ftp://example.com/f"]
        ]
    );
    assert_eq!(w.tabs[0].current, 0); // Firefox's page 3 (an extension's) was the current
    assert_eq!(w.selected_tab, 0);
    assert_eq!(
        r.dropped,
        Dropped {
            windows: 0,
            tabs: 2,
            navigations: 5,
            malformed: 0
        }
    );
}

#[test]
fn test_the_current_page_and_long_histories() {
    let long: Vec<String> = (0..200).map(page).collect();
    let r = read(&format!(
        r#"{{"windows": [{{"tabs": [{{"entries": [{p1}, {p2}, {p3}]}},
            {{"entries": [{p1}, {p2}], "index": 99}}, {{"entries": [{p1}, {p2}], "index": -4}},
            {{"entries": [{long}], "index": 150}}]}}]}}"#,
        p1 = page(1),
        p2 = page(2),
        p3 = page(3),
        long = long.join(", ")
    ));
    let tabs = &r.windows[0].tabs;
    assert_eq!(tabs[..3].iter().map(|t| t.current).collect::<Vec<_>>(), [2, 1, 0]);
    let long_tab = &tabs[3];
    assert_eq!(long_tab.navigations.len(), MOST_NAVIGATIONS);
    assert_eq!(
        long_tab.navigations[long_tab.current as usize].url,
        "https://example.com/149"
    );
    assert_eq!(
        long_tab.navigations.iter().map(|n| n.index).collect::<Vec<_>>(),
        (0..MOST_NAVIGATIONS as i64).collect::<Vec<_>>()
    );
    assert_eq!(r.dropped.navigations, 150);
}

#[test]
fn test_groups_pins_and_order() {
    let tabs = format!(
        r#"[{{"entries": [{}], "groupId": "g1"}}, {{"entries": [{}], "pinned": true, "groupId": "g1"}},
            {{"entries": [{}], "groupId": "g1"}}, {{"entries": [{}]}},
            {{"entries": [{}], "groupId": "g1"}},
            {{"entries": [{}], "groupId": "g2"}}, {{"entries": [{}], "groupId": "missing"}}]"#,
        page(1),
        page(2),
        page(3),
        page(4),
        page(5),
        page(6),
        page(7)
    );
    let groups = r#"[{"id": "g1", "name": "One", "color": "gray", "collapsed": true},
                     {"id": "g2", "name": "Two", "color": "violet"}]"#;
    let r = read(&format!(
        r#"{{"windows": [{{"tabs": {tabs}, "groups": {groups}, "selected": 3}}]}}"#
    ));
    let w = &r.windows[0];
    let last: String = w
        .tabs
        .iter()
        .map(|t| t.navigations[0].url.chars().last().unwrap())
        .collect();
    assert_eq!(last, "2134567"); // pinned first
    assert!(w.tabs[0].pinned);
    assert!(w.tabs[0].group.is_none()); // a pinned tab is in no group
    let g1 = w.groups[0].id.clone();
    let middle: Vec<Option<&str>> = w.tabs[1..4].iter().map(|t| t.group.as_deref()).collect();
    assert_eq!(middle, [Some(g1.as_str()), Some(g1.as_str()), None]);
    assert!(w.tabs[4].group.is_none()); // groups stay side by side
    assert_eq!(w.tabs[5].group.as_deref(), Some(w.groups[1].id.as_str()));
    assert!(w.tabs[6].group.is_none());
    let looks: Vec<(&str, &str, bool)> = w
        .groups
        .iter()
        .map(|g| (g.title.as_str(), g.color, g.collapsed))
        .collect();
    assert_eq!(looks, [("One", "grey", true), ("Two", "grey", false)]);
    assert_eq!(w.selected_tab, 2); // page 3, after the pinned move
    assert_ne!(w.groups[0].id, w.groups[1].id);
    assert!(g1.len() == 32 && g1.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)));
    let again = read(&format!(r#"{{"windows": [{{"tabs": {tabs}, "groups": {groups}}}]}}"#));
    assert_eq!(again.windows[0].groups[0].id, g1);
}

#[test]
fn test_windows_and_the_active_one() {
    let r = read(&format!(
        r#"{{"windows": [{{"tabs": [{{"entries": [{{"url": "about:blank"}}]}}]}},
            {{"tabs": [{{"entries": [{}]}}], "sizemode": "minimized",
              "screenX": 1099511627776, "screenY": -5, "width": "wide", "height": 300}}],
            "selectedWindow": 2}}"#,
        page(1)
    ));
    assert_eq!(r.windows.len(), 1);
    assert_eq!(r.active_window, Some(0));
    assert_eq!(r.windows[0].show_state, "minimized");
    assert_eq!(r.windows[0].bounds, Some([(1 << 31) - 1, -5, 0, 300]));
    assert_eq!(r.dropped.windows, 1);
}

#[test]
fn test_text_is_kept_as_thoron_can_store_it() {
    let raw = format!(
        r#"{{"windows":[{{"tabs":[{{"entries":[{{"url":"https://example.com/\ud800","title":"a\ud800b"}},{{"url":"https://example.com/ok","title":"{}"}}]}}]}}]}}"#,
        "t".repeat(3000)
    );
    let r = read_firefox_session(&encode_mozlz4(raw.as_bytes())).unwrap();
    let navs = &r.windows[0].tabs[0].navigations;
    assert_eq!(navs[0].title, "a\u{fffd}b");
    assert_eq!(navs[1].title.chars().count(), MOST_TITLE_CHARS);
    let long_url = page("x".repeat(MOST_URL_BYTES + 1));
    let r = read(&format!(
        r#"{{"windows": [{{"tabs": [{{"entries": [{long_url}, {}]}}]}}]}}"#,
        page(1)
    ));
    assert_eq!(urls(&r.windows[0].tabs[0].navigations), ["https://example.com/1"]);
}

#[test]
fn test_recently_closed_tabs() {
    let r = read(&format!(
        r#"{{"windows": [{{"tabs": [{{"entries": [{}]}}],
            "_closedTabs": [{{"state": {{"entries": [{}, {}], "index": 1}}}},
                            {{"state": {{"entries": [{{"url": "about:blank"}}]}}}}, "junk"]}}]}}"#,
        page(1),
        page(8),
        page(9)
    ));
    let lasts: Vec<String> = r
        .closed_tabs
        .iter()
        .map(|t| t.navigations.iter().map(|n| n.url.chars().last().unwrap()).collect())
        .collect();
    assert_eq!(lasts, ["89"]);
    assert_eq!(r.closed_tabs[0].current, 0);
}

#[test]
fn test_what_is_not_a_session_is_refused_with_its_own_error() {
    let many = format!(r#"{{"windows": [{}{{}}]}}"#, "{},".repeat(MOST_WINDOWS + 1));
    let cases: Vec<Vec<u8>> = vec![
        b"".to_vec(),
        b"mozLz40\0".to_vec(),
        encode_mozlz4(b"\xff\xfe"),
        encode_mozlz4(&b"[".repeat(100_000)),
        encode_mozlz4(b"[]"),
        encode_mozlz4(br#"{"windows": {}}"#),
        encode_mozlz4(b"1e999999"),
        encode_mozlz4(many.as_bytes()),
        encode_mozlz4(&b"9".repeat(5000)),
        vec![b'x'; MOST_FILE_BYTES + 1],
    ];
    for data in cases {
        assert!(
            read_firefox_session(&data).is_err(),
            "{:?}",
            &data[..data.len().min(20)]
        );
    }
    // FirefoxSessionError is a SessionError: the same type here
    let _: SessionError = read_firefox_session(b"").unwrap_err();
    // and each names what Python named
    let named = |data: &[u8]| session_error(read_firefox_session(&encode_mozlz4(data)));
    assert_eq!(
        named(b"\xff"),
        "the contents are not the JSON Firefox writes (UnicodeDecodeError)"
    );
    assert_eq!(
        named(b"[1,]"),
        "the contents are not the JSON Firefox writes (JSONDecodeError)"
    );
    assert_eq!(
        named(&b"[".repeat(3000)),
        "the contents are not the JSON Firefox writes (RecursionError)"
    );
    assert_eq!(
        named(&b"9".repeat(5000)),
        "the contents are not the JSON Firefox writes (ValueError)"
    );
    assert_eq!(named(b"[]"), "not a Firefox session (no list of windows)");
}

#[test]
fn test_too_many_tabs_is_refused() {
    let tabs = vec![r#"{"entries": []}"#; MOST_TABS + 1].join(", ");
    let text = session_error(read_firefox_session(&packed(&format!(
        r#"{{"windows": [{{"tabs": [{tabs}]}}]}}"#
    ))));
    assert!(text.contains("more than"), "{text}");
}

// --- ImportTests -----------------------------------------------------------------------------------------------

struct Import {
    root: PathBuf,
    firefox: PathBuf,
    thoron: PathBuf,
}

impl Import {
    fn new(name: &str) -> Import {
        let root = std::env::temp_dir().join(format!("thoron-ff-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let root = resolve(&{
            fs::create_dir_all(&root).unwrap();
            root
        });
        let firefox = root.join("firefox").join("abcd.default-release");
        fs::create_dir_all(&firefox).unwrap();
        let thoron = root.join("thoron").join("User Data").join("Default");
        fs::create_dir_all(&thoron).unwrap();
        fs::write(thoron.join("Preferences"), "{}").unwrap();
        fs::write(thoron.parent().unwrap().join("Local State"), "{}").unwrap();
        let me = Import { root, firefox, thoron };
        me.put("sessionstore.jsonlz4", &golden_data(), 3600);
        me
    }

    fn put(&self, name: &str, data: &[u8], age: u64) -> PathBuf {
        let path = self.firefox.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, data).unwrap();
        let when = SystemTime::now() - Duration::from_secs(age);
        File::options()
            .write(true)
            .open(&path)
            .unwrap()
            .set_modified(when)
            .unwrap();
        path
    }

    fn import(&self, set_aside: bool) -> Result<Imported, ImportError> {
        import_session(&self.firefox, &self.thoron, set_aside, None, &Hooks::standard())
    }
}

impl Drop for Import {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

#[test]
fn test_the_session_comes_over_and_reads_as_firefox_s() {
    let t = Import::new("comes-over");
    let before = fs::read(t.firefox.join("sessionstore.jsonlz4")).unwrap();
    let done = import_session(&t.firefox, &t.thoron, false, Some(1_800_000_000.0), &Hooks::standard()).unwrap();
    assert_eq!(
        done.written,
        format!("Session_{}", (1_800_000_000i64 + 11_644_473_600) * 1_000_000)
    );
    let c = done.counts;
    assert_eq!((c.windows, c.tabs, c.groups, c.pinned), (2, 7, 3, 1));
    let written = read_session(&fs::read(t.thoron.join("Sessions").join(&done.written)).unwrap()).unwrap();
    let firefox = read_firefox_session(&before).unwrap();
    assert!(same_session(
        (&firefox.windows, firefox.active_window),
        (&written.windows, written.active_window)
    )
    .is_empty());
    assert_eq!(fs::read(t.firefox.join("sessionstore.jsonlz4")).unwrap(), before);
    restore_on_next_start(t.thoron.parent().unwrap()).unwrap();
    let state = pyjson::loads(&fs::read_to_string(t.thoron.parent().unwrap().join("Local State")).unwrap()).unwrap();
    assert_eq!(state.get("was").unwrap().get("restarted"), Some(&Value::Bool(true)));
}

#[test]
fn the_command_line_ends_on_an_uncaught_error_as_python_did() {
    // firefox_sessions.py caught only SessionError, ImportRefused and VerificationFailed: the UnicodeEncodeError of
    // a Local State with a lone surrogate ended it with a traceback, said here in its last line
    let t = Import::new("cli-surrogate");
    let state = t.thoron.parent().unwrap().join("Local State");
    let doc = r#"{"a":"\udc00\ud800","\u00e9\ud83d\ude00":1}"#;
    fs::write(&state, doc).unwrap();
    let (from, to) = (
        t.firefox.to_string_lossy().into_owned(),
        t.thoron.to_string_lossy().into_owned(),
    );
    let (code, out, err) = run_main(&["import", "--from", &from, "--to", &to, "--restore-on-next-start"]);
    assert_eq!((code, out.as_str()), (1, ""));
    assert_eq!(
        err,
        "UnicodeEncodeError: 'utf-8' codec can't encode characters in position 6-7: surrogates not allowed\n"
    );
    assert_eq!(fs::read_to_string(&state).unwrap(), doc);
}

#[test]
fn test_the_newest_file_that_reads_is_taken() {
    let t = Import::new("newest");
    let newer = packed(&format!(
        r#"{{"windows": [{{"tabs": [{{"entries": [{}]}}]}}]}}"#,
        page(1)
    ));
    t.put("sessionstore-backups/recovery.jsonlz4", &newer, 600);
    t.put("sessionstore-backups/recovery.baklz4", b"damaged", 60);
    let (path, reading, notes) = newest_session(&t.firefox);
    assert_eq!(name_of(&path.unwrap()), "recovery.jsonlz4");
    assert_eq!(counts(&reading.unwrap().windows).tabs, 1);
    assert_eq!(notes.len(), 1);
}

#[test]
fn test_refusals() {
    let t = Import::new("refusals");
    let elsewhere = t.thoron.parent().unwrap().join("Profile 9");
    let text = refusal(import_session(&t.firefox, &elsewhere, false, None, &Hooks::standard()));
    assert!(text.contains("has started"), "{text}");
    t.put("sessionstore.jsonlz4", &golden_data(), 1);
    assert!(refusal(t.import(false)).contains("a moment ago"));
    t.put(
        "sessionstore.jsonlz4",
        &packed(r#"{"windows": [{"tabs": [{"entries": [{"url": "about:home"}]}]}]}"#),
        3600,
    );
    assert!(refusal(t.import(false)).contains("no window with a web page"));
    fs::remove_file(t.firefox.join("sessionstore.jsonlz4")).unwrap();
    assert!(refusal(t.import(false)).contains("no session to import"));
    assert!(!t.thoron.join("Sessions").exists());
}

#[test]
fn test_thoron_s_own_session_is_kept_aside_only_when_asked() {
    let t = Import::new("aside");
    fs::create_dir(t.thoron.join("Sessions")).unwrap();
    let own = t.thoron.join("Sessions").join("Session_13400000000000000");
    fs::write(&own, snss(&[], true, thoron_sessions::VERSION)).unwrap();
    assert!(refusal(t.import(false)).contains("session of its own"));
    let done = t.import(true).unwrap();
    assert!(!own.exists());
    assert!(t
        .thoron
        .join("Sessions")
        .join(done.set_aside.unwrap())
        .join(name_of(&own))
        .is_file());
}

#[cfg(windows)]
#[test]
fn test_a_running_firefox_is_refused() {
    use std::os::windows::fs::OpenOptionsExt;
    const FILE_FLAG_DELETE_ON_CLOSE: u32 = 0x0400_0000;
    let t = Import::new("running");
    // no sharing, deleted on close: as Firefox holds its lock
    let lock = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(true)
        .share_mode(0)
        .custom_flags(FILE_FLAG_DELETE_ON_CLOSE)
        .open(t.firefox.join("parent.lock"))
        .unwrap();
    assert!(firefox_running(&t.firefox));
    assert!(refusal(t.import(false)).contains("Firefox is running"));
    drop(lock);
    assert!(!firefox_running(&t.firefox));
}

fn run_main(args: &[&str]) -> (i32, String, String) {
    let args: Vec<String> = args.iter().map(|a| a.to_string()).collect();
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = main_with(&args, &Hooks::standard(), &mut out, &mut err);
    (code, String::from_utf8(out).unwrap(), String::from_utf8(err).unwrap())
}

#[test]
fn the_command_line_reads_imports_and_says_why_not() {
    let t = Import::new("cli");
    let file = t.firefox.join("sessionstore.jsonlz4").to_string_lossy().into_owned();
    let (code, out, _) = run_main(&["read", "--file", &file]);
    assert_eq!(code, 0);
    // json.dumps(reading, ensure_ascii=False, indent=1), as expected.json holds it
    let expected = fs::read_to_string(golden_folder().join("expected.json")).unwrap();
    assert_eq!(out.trim_end(), expected.trim_end());
    let (from, to) = (
        t.firefox.to_string_lossy().into_owned(),
        t.thoron.to_string_lossy().into_owned(),
    );
    let (code, out, _) = run_main(&["import", "--from", &from, "--to", &to, "--restore-on-next-start"]);
    assert_eq!(code, 0, "{out}");
    let done = pyjson::loads(&out).unwrap();
    assert_eq!(done.get("windows"), Some(&Value::int(2)));
    assert_eq!(done.get("restore_on_next_start"), Some(&Value::Bool(true)));
    assert!(
        out.starts_with("{\n \"file\": \"sessionstore.jsonlz4\",\n \"written\": \"Session_"),
        "{out}"
    );
    let (code, _, err) = run_main(&["import", "--from", &from, "--to", &to]);
    assert_eq!(code, 1);
    assert!(
        err.starts_with("firefox session import: ") && err.contains("session of its own"),
        "{err}"
    );
    let (code, _, err) = run_main(&["read", "--file", &t.root.join("missing").to_string_lossy()]);
    assert_eq!(code, 1);
    assert!(err.starts_with("firefox session: missing cannot be read"), "{err}");
    let (code, _, _) = run_main(&["read"]);
    assert_eq!(code, 2);
}

// --- FuzzTests -------------------------------------------------------------------------------------------------

#[test]
fn test_a_fixed_run_finds_nothing() {
    let states = fuzz::corpus();
    for seed in 20_261_117..20_261_117 + 400 {
        let data = fuzz::mutate(&mut Random::new(seed), &states);
        assert_eq!(fuzz::check(&data), Ok(()), "seed {seed}");
    }
}

#[test]
fn test_a_made_up_session_reads_back_from_thoron_s_file() {
    for state in fuzz::made_up() {
        let data = encode_mozlz4(&pyjson::dumps_bytes(&state, pyjson::Style::default()));
        assert_eq!(fuzz::check(&data), Ok(()));
    }
}

// --- what the Rust program does itself -------------------------------------------------------------------------

#[test]
fn inputs_and_readings_are_the_python_tool_s() {
    // 600 inputs of the fuzzer from seed 20261117, as the Python fuzzer made them (each from fresh edge values), and
    // their readings as the Python tool gave them: `json.dumps(reading, ensure_ascii=False, indent=1)` or its
    // error, and the Thoron session file made from it
    let states = fuzz::corpus();
    assert_eq!(states.len(), 4);
    let (mut inputs, mut readings, mut errors) = (sha256::Sha256::new(), sha256::Sha256::new(), 0);
    for seed in 20_261_117..20_261_117 + 600 {
        let data = fuzz::mutate(&mut Random::new(seed), &states);
        inputs.update(&sha256::digest(&data));
        match read_firefox_session(&data) {
            Err(e) => {
                errors += 1;
                readings.update(format!("E:{e}").as_bytes());
            }
            Ok(reading) => {
                readings.update(&pyjson::dumps_bytes(
                    &reading.to_value(),
                    pyjson::Style::default().indent(1).ensure_ascii(false),
                ));
                if !reading.windows.is_empty() {
                    readings.update(&to_snss(
                        &reading.windows,
                        reading.active_window,
                        13_400_000_000_000_000,
                    ));
                }
            }
        }
    }
    let inputs = sha256::hex(&inputs.finish());
    let readings = sha256::hex(&readings.finish());
    assert_eq!(
        (errors, &inputs[..16], &readings[..16]),
        (415, "2c1734704ced4e56", "29342dadc8fc5086")
    );
}

#[test]
fn group_ids_are_python_s_values() {
    // True is 1 to Python: a tab of group true is in group 1, and its id is made from "True"
    let state = format!(
        r#"{{"windows": [{{"tabs": [{{"entries": [{}], "groupId": true}}, {{"entries": [{}], "groupId": 1}}],
            "groups": [{{"id": 1, "name": "One"}}]}}]}}"#,
        page(1),
        page(2)
    );
    let r = read(&state);
    let w = &r.windows[0];
    assert_eq!(w.groups.len(), 1);
    assert_eq!(w.tabs[0].group, w.tabs[1].group);
    assert_eq!(
        w.groups[0].id,
        sha256::hex(&sha256::digest(b"firefox-group:0:True"))[..32]
    );
    // "1" is not 1
    let state = state.replace(r#""id": 1"#, r#""id": "1""#);
    assert!(read(&state).windows[0].groups.is_empty());
}

// --- what the review asked for (2026-12-03) ----------------------------------------------------------------

/// One LZ4 sequence: `literals`, then the last byte of them repeated `repeat` more times (a copy 1 byte back).
fn lz4_run(literals: &[u8], repeat: usize) -> Vec<u8> {
    let mut out = Vec::new();
    let length = |out: &mut Vec<u8>, mut rest: usize| {
        while rest >= 255 {
            out.push(255);
            rest -= 255;
        }
        out.push(rest as u8);
    };
    let (lit, copy) = (literals.len(), repeat - 4);
    out.push(((lit.min(15) as u8) << 4) | copy.min(15) as u8);
    if lit >= 15 {
        length(&mut out, lit - 15);
    }
    out.extend_from_slice(literals);
    out.extend_from_slice(&1u16.to_le_bytes());
    if copy >= 15 {
        length(&mut out, copy - 15);
    }
    out
}

#[test]
fn a_huge_title_and_address_from_a_small_file_are_cut_and_left_out() {
    // a file of a few kB that unpacks to a title and an address of 4 MB each
    const N: usize = 4 << 20;
    let first: &[u8] = br#"{"windows":[{"tabs":[{"entries":[{"url":"https://example.com/a","title":"x"#;
    let second: &[u8] = br#""},{"url":"https://example.com/y"#;
    let tail: &[u8] = br#"","title":"t"},{"url":"https://example.com/b","title":"\ud800b"}]}]}]}"#;
    let mut block = lz4_run(first, N - 1);
    block.extend(lz4_run(second, N - 1));
    block.push(15 << 4);
    block.push((tail.len() - 15) as u8);
    block.extend_from_slice(tail);
    let size = block.len();
    assert!(size < 100_000, "{size}");
    let unpacked = first.len() + second.len() + tail.len() + 2 * (N - 1);
    let mut file = b"mozLz40\0".to_vec();
    file.extend_from_slice(&(unpacked as u32).to_le_bytes());
    file.extend_from_slice(&block);
    let r = read_firefox_session(&file).unwrap();
    let navs = &r.windows[0].tabs[0].navigations;
    assert_eq!(urls(navs), ["https://example.com/a", "https://example.com/b"]);
    assert_eq!(navs[0].title, "x".repeat(MOST_TITLE_CHARS));
    assert_eq!(navs[1].title, "\u{fffd}b");
    assert_eq!(r.dropped.navigations, 1);
}

#[test]
fn a_failed_import_brings_thoron_s_own_session_back() {
    let t = Import::new("undo");
    let sessions = t.thoron.join("Sessions");
    fs::create_dir(&sessions).unwrap();
    let own = sessions.join("Session_13400000000000000");
    fs::write(&own, b"thoron's own").unwrap();
    // the file the import writes is there already and not taken for Thoron's own: the write fails after Thoron's
    // own session was set aside
    let now = 1_800_000_000.0;
    let written = sessions.join(format!("Session_{}", ((now + 11_644_473_600.0) * 1_000_000.0) as i64));
    fs::write(&written, b"keep").unwrap();
    let only_own = |folder: &Path, prefix: &str| {
        session_files(folder, prefix)
            .into_iter()
            .filter(|path| *path != written)
            .collect()
    };
    let hooks = Hooks {
        quiet_seconds: 0.0,
        session_files: &only_own,
    };
    let text = refusal(import_session(&t.firefox, &t.thoron, true, Some(now), &hooks));
    assert!(text.contains("already exists"), "{text}");
    let mut names: Vec<String> = fs::read_dir(&sessions)
        .unwrap()
        .flatten()
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    assert_eq!(names, [name_of(&own), name_of(&written)]);
    assert_eq!(fs::read(&own).unwrap(), b"thoron's own");
    assert_eq!(fs::read(&written).unwrap(), b"keep");
}

#[cfg(unix)]
#[test]
fn a_running_firefox_is_seen_by_its_lock_link_outside_windows() {
    let t = Import::new("lock-link");
    assert!(!firefox_running(&t.firefox));
    let lock = t.firefox.join("lock");
    std::os::unix::fs::symlink(format!("127.0.0.1:+{}", std::process::id()), &lock).unwrap();
    assert!(firefox_running(&t.firefox));
    assert!(refusal(t.import(false)).contains("Firefox is running"));
    // one that names a process that has ended does not count
    fs::remove_file(&lock).unwrap();
    std::os::unix::fs::symlink(format!("127.0.0.1:+{}", i32::MAX), &lock).unwrap();
    assert!(!firefox_running(&t.firefox));
    // a .parentlock that no process holds is what Firefox leaves when it ends
    fs::write(t.firefox.join(".parentlock"), b"").unwrap();
    assert!(!firefox_running(&t.firefox));
}

fn folder_link(link: &Path, target: &Path, junction: bool) -> bool {
    if junction {
        return cfg!(windows)
            && std::process::Command::new("cmd")
                .args(["/c", "mklink", "/J"])
                .arg(link)
                .arg(target)
                .output()
                .is_ok_and(|out| out.status.success());
    }
    #[cfg(windows)]
    return std::os::windows::fs::symlink_dir(target, link).is_ok();
    #[cfg(unix)]
    return std::os::unix::fs::symlink(target, link).is_ok();
}

fn remove_link(link: &Path) {
    if fs::remove_dir(link).is_err() {
        let _ = fs::remove_file(link);
    }
}

#[test]
fn test_a_sessions_folder_that_is_a_link_or_junction_is_refused() {
    // THREAT_MODEL I4: nothing outside the two profiles is read or written through a link or junction.
    let t = Import::new("links");
    let outside = t.root.join("Outside");
    fs::create_dir(&outside).unwrap();
    let backups = t.root.join("Held backups");
    fs::create_dir(&backups).unwrap();
    let newest = packed(&format!(
        r#"{{"windows": [{{"tabs": [{{"entries": [{}]}}]}}]}}"#,
        page(1)
    ));
    fs::write(backups.join("recovery.jsonlz4"), &newest).unwrap();
    let mut made = 0;
    for junction in [false, true] {
        // Destination Sessions folder as link or junction must be refused.
        if !folder_link(&t.thoron.join("Sessions"), &outside, junction) {
            continue;
        }
        made += 1;
        let text = refusal(t.import(false));
        remove_link(&t.thoron.join("Sessions"));
        assert!(text.contains("link or junction"), "{text}");
        assert!(fs::read_dir(&outside).unwrap().next().is_none());

        // Source sessionstore-backups folder as link or junction must be refused.
        assert!(folder_link(&t.firefox.join("sessionstore-backups"), &backups, junction));
        let (picked, _, _) = newest_session(&t.firefox);
        assert_eq!(
            picked.as_deref(),
            Some(t.firefox.join("sessionstore.jsonlz4").as_path())
        );
        let text = refusal(t.import(false));
        remove_link(&t.firefox.join("sessionstore-backups"));
        assert!(text.contains("link or junction"), "{text}");
        assert!(!t.thoron.join("Sessions").exists());
    }
    if made == 0 {
        eprintln!("this system can make no link to a folder: not checked");
    }
}

#[test]
fn test_a_session_file_that_is_a_link_is_passed_over() {
    // THREAT_MODEL I4: a symlink session file in the Firefox profile is never followed.
    let t = Import::new("file-link");
    let outside = t.root.join("outside.jsonlz4");
    let outside_data = packed(&format!(
        r#"{{"windows": [{{"tabs": [{{"entries": [{}]}}]}}]}}"#,
        page(9)
    ));
    fs::write(&outside, &outside_data).unwrap();
    fs::remove_file(t.firefox.join("sessionstore.jsonlz4")).unwrap();
    let link = t.firefox.join("sessionstore.jsonlz4");
    #[cfg(windows)]
    let made = std::os::windows::fs::symlink_file(&outside, &link).is_ok();
    #[cfg(unix)]
    let made = std::os::unix::fs::symlink(&outside, &link).is_ok();
    if !made {
        eprintln!("this system can make no link to a file: not checked");
        return;
    }
    let (path, reading, _) = newest_session(&t.firefox);
    assert!(path.is_none() && reading.is_none());
    let text = refusal(t.import(false));
    assert!(text.contains("no session to import"), "{text}");
}
