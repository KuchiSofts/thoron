// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The tests of tools/migrate/tests/test_sessions.py, under the same names: golden files of real browsers read to
//! their JSON, the browser's replay rules, bad input (cut, flipped, oversized) that gives SessionError and nothing
//! else, the import and the fuzzer. Then the ones for what the Rust program does itself: Python's JSON, random
//! numbers and number formats, which the readings and the fuzzer's inputs must match.

use super::*;
use crate::fuzz::Fixed;
use crate::pyjson::{JsonError, Style};
use crate::pyrandom::Random;
use std::collections::BTreeMap;
use std::time::Duration;

const BROWSERS: [&str; 3] = ["chrome", "thorium", "thoron"];

fn golden_folder() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tools/migrate/tests/data/sessions")
}

fn find(folder: &Path, prefix: &str) -> PathBuf {
    let mut found: Vec<PathBuf> = fs::read_dir(folder)
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .filter(|p| name_of(p).starts_with(prefix))
        .collect();
    found.sort();
    found.remove(0)
}

fn parse_file(path: &Path) -> Value {
    pyjson::parse(&fs::read_to_string(path).unwrap()).unwrap()
}

/// (its Session_ file, its Tabs_ file, its expected.json)
fn golden(browser: &str) -> (PathBuf, PathBuf, Value) {
    let folder = golden_folder().join(browser);
    (
        find(&folder, "Session_"),
        find(&folder, "Tabs_"),
        parse_file(&folder.join("expected.json")),
    )
}

fn ii(a: i32, b: i32) -> Vec<u8> {
    Fixed::new().i(a).i(b).done()
}

fn cmd(cid: u8, fixed: Fixed) -> Vec<u8> {
    command(cid, &fixed.done())
}

fn nav(tab: i32, index: i32, url: &str, title: &str) -> Vec<u8> {
    navigation_pickle(tab, index, url, title, 0)
}

fn window(wid: i32, kind: i32) -> Vec<u8> {
    command(S_WINDOW_TYPE, &ii(wid, kind))
}

fn tab(wid: i32, tid: i32, visual: i32, urls: &[&str]) -> Vec<Vec<u8>> {
    let mut out = vec![
        command(S_TAB_WINDOW, &ii(wid, tid)),
        command(S_TAB_INDEX, &ii(tid, visual)),
    ];
    for (i, u) in urls.iter().enumerate() {
        out.push(command(S_NAVIGATION, &nav(tid, i as i32, u, &u.to_uppercase())));
    }
    out.push(command(S_SELECTED_NAVIGATION, &ii(tid, urls.len() as i32 - 1)));
    out
}

fn metadata(token: (u64, u64), title: &str, colour: u32, collapsed: bool, saved: Option<&str>) -> Vec<u8> {
    let mut w = PickleWriter::new();
    w.u64(token.0)
        .u64(token.1)
        .string16(title)
        .u32(colour)
        .bool(collapsed)
        .bool(saved.is_some());
    if let Some(saved) = saved {
        w.string(saved);
    }
    command(S_GROUP_METADATA2, &w.done())
}

fn file(commands: Vec<Vec<u8>>) -> Vec<u8> {
    snss(&commands, true, VERSION)
}

fn join(parts: Vec<Vec<Vec<u8>>>) -> Vec<Vec<u8>> {
    parts.into_iter().flatten().collect()
}

fn urls(navigations: &[Navigation]) -> Vec<&str> {
    navigations.iter().map(|n| n.url.as_str()).collect()
}

/// A folder for one test, removed afterwards; resolved, as the tool resolves the folders it is given.
struct Temp(PathBuf);

impl Temp {
    fn new(name: &str) -> Temp {
        let root = std::env::temp_dir().join(format!("thoron-sessions-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        Temp(resolve(&root))
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn snapshot(root: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    let mut found = BTreeMap::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(folder) = stack.pop() {
        let Ok(entries) = fs::read_dir(&folder) else { continue };
        for entry in entries.flatten() {
            let path = entry.path();
            if is_link(&path) {
                continue;
            }
            if path.is_dir() {
                stack.push(path);
            } else {
                found.insert(path.strip_prefix(root).unwrap().to_path_buf(), fs::read(&path).unwrap());
            }
        }
    }
    found
}

fn names_in(folder: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(folder)
        .unwrap()
        .flatten()
        .map(|e| name_of(&e.path()))
        .collect();
    names.sort();
    names
}

fn refusal<T: fmt::Debug>(result: Result<T, ImportError>) -> String {
    match result {
        Err(e) => e.to_string(),
        Ok(done) => panic!("not refused: {done:?}"),
    }
}

fn session_error<T: fmt::Debug>(result: Result<T, SessionError>) -> String {
    match result {
        Err(e) => e.0,
        Ok(done) => panic!("read: {done:?}"),
    }
}

// --- GoldenTests -----------------------------------------------------------------------------------------------

#[test]
fn test_each_browser_reads_to_its_json() {
    for browser in BROWSERS {
        let (session, tabs, expected) = golden(browser);
        let reading = read_session(&fs::read(&session).unwrap()).unwrap();
        assert_eq!(&reading.to_value(), expected.get("session").unwrap(), "{browser}");
        let closed = read_closed(&fs::read(&tabs).unwrap()).unwrap();
        assert_eq!(&closed.to_value(), expected.get("closed").unwrap(), "{browser}");
    }
}

#[test]
fn test_vivaldi_and_opera_read_to_their_json() {
    // each browser's own session (made in Windows Sandbox by sandbox_vivaldi_opera_check.py): one window with the
    // two local pages it was opened with; no recently closed list was written
    for browser in ["vivaldi", "opera"] {
        let folder = golden_folder().join(browser);
        let expected = parse_file(&folder.join("expected.json"));
        let reading = read_session(&fs::read(find(&folder, "Session_")).unwrap()).unwrap();
        assert_eq!(&reading.to_value(), expected.get("session").unwrap(), "{browser}");
        let all: Vec<&str> = reading
            .windows
            .iter()
            .flat_map(|w| &w.tabs)
            .flat_map(|t| urls(&t.navigations))
            .collect();
        assert_eq!(
            all,
            [
                "http://127.0.0.1:47640/p/thoron-tab-one",
                "http://127.0.0.1:47640/p/thoron-tab-two"
            ]
        );
    }
}

#[test]
fn test_the_golden_sessions_hold_what_was_built() {
    for browser in BROWSERS {
        // the reading is the expected one (test_each_browser_reads_to_its_json)
        let reading = read_session(&fs::read(golden(browser).0).unwrap()).unwrap();
        assert_eq!(
            counts(&reading.windows),
            Counts {
                windows: 2,
                tabs: 7,
                groups: 3,
                pinned: 1
            }
        );
        let (first, second) = (&reading.windows[0], &reading.windows[1]);
        let looks: Vec<(&str, &str, bool)> = first
            .groups
            .iter()
            .map(|g| (g.title.as_str(), g.color, g.collapsed))
            .collect();
        assert_eq!(looks, [("Work", "blue", false), ("Later", "red", true)]);
        assert_eq!(second.groups[0].title, "Notes \u{e9}\u{fc}");
        assert_eq!(
            (first.selected_tab, second.selected_tab, reading.active_window),
            (4, 1, Some(0))
        );
        assert_eq!((first.show_state, second.show_state), ("normal", "minimized"));
        let gone_back = &first.tabs[1];
        assert_eq!((gone_back.navigations.len(), gone_back.current), (3, 1));
        assert!(first.tabs[0].pinned);
        assert_eq!(reading.skipped, Skipped::default());
        assert!(reading.marker && reading.complete);
    }
}

#[test]
fn test_copying_a_golden_file_command_by_command_gives_its_bytes() {
    for browser in BROWSERS {
        let (session, tabs, _) = golden(browser);
        for path in [session, tabs] {
            let data = fs::read(path).unwrap();
            assert_eq!(rewrite(&data, &mut |_, payload| payload).unwrap(), data);
        }
    }
}

/// What in `text` names a path, an address or a page of a PC: the Python test's patterns, by hand.
fn private_hit(text: &str) -> Option<String> {
    let chars: Vec<char> = text.chars().collect();
    let letter = |c: char| c.is_ascii_alphabetic();
    let word = |c: char| c.is_alphanumeric() || c == '_';
    let slash = |c: char| c == '\\' || c == '/';
    for i in 0..chars.len() {
        let at = |k: usize| chars.get(i + k).copied().unwrap_or('\0');
        // (?<![A-Za-z])[A-Za-z]:[\\/]
        if letter(at(0)) && at(1) == ':' && slash(at(2)) && (i == 0 || !letter(chars[i - 1])) {
            return Some(chars[i..i + 3].iter().collect());
        }
        // (?i)[\\/]users[\\/]
        if slash(at(0)) && slash(at(6)) && chars[i + 1..i + 6].iter().collect::<String>().to_lowercase() == "users" {
            return Some("users".into());
        }
        // [\w.+-]+@[\w-]+\.[A-Za-z]{2,}
        if at(0) == '@' && i > 0 && (word(chars[i - 1]) || ".+-".contains(chars[i - 1])) {
            let mut j = i + 1;
            while j < chars.len() && (word(chars[j]) || chars[j] == '-') {
                j += 1;
            }
            // the domain's last dot, followed by two letters, ends the address
            for dot in i + 2..=j.min(chars.len().saturating_sub(1)) {
                if chars.get(dot) == Some(&'.')
                    && chars.get(dot + 1).is_some_and(|c| letter(*c))
                    && chars.get(dot + 2).is_some_and(|c| letter(*c))
                    && chars[i + 1..dot].iter().all(|c| word(*c) || *c == '-')
                {
                    return Some("an e-mail address".into());
                }
            }
        }
    }
    for needle in ["file:", "extension:"] {
        if text.contains(needle) {
            return Some(needle.into());
        }
    }
    // https?://(?!127\.0\.0\.1:47615(?![0-9]))
    for scheme in ["http://", "https://"] {
        let mut from = 0;
        while let Some(at) = text[from..].find(scheme) {
            let rest = &text[from + at + scheme.len()..];
            let local = rest
                .strip_prefix("127.0.0.1:47615")
                .is_some_and(|after| !after.chars().next().is_some_and(|c| c.is_ascii_digit()));
            if !local {
                return Some(rest.chars().take(30).collect());
            }
            from += at + scheme.len();
        }
    }
    None
}

#[test]
fn test_the_golden_files_hold_no_path_address_or_page_of_a_pc() {
    let latin1 = |raw: &[u8]| raw.iter().map(|b| *b as char).collect::<String>();
    let utf16 = |raw: &[u8]| utf16_lossy(&raw[..raw.len() / 2 * 2]);
    for browser in BROWSERS {
        let (session, tabs, _) = golden(browser);
        for path in [session, tabs, golden_folder().join(browser).join("expected.json")] {
            let raw = fs::read(&path).unwrap();
            for text in [latin1(&raw), utf16(&raw), utf16(&raw[1..])] {
                let found = private_hit(&text);
                assert!(found.is_none(), "{browser}/{} holds {found:?}", name_of(&path));
            }
        }
    }
    // the check finds what it looks for
    for bad in [
        r"C:\Users\x", // privacy-check: allow
        "/users/x",    // privacy-check: allow
        "a.b@example.com",
        "http://example.com",
        "file:x",
    ] {
        assert!(private_hit(bad).is_some(), "{bad}");
    }
    assert!(private_hit("http://127.0.0.1:47615/p/x").is_none());
    assert!(private_hit("http://127.0.0.1:476150/p/x").is_some());
}

// --- BadInputTests ---------------------------------------------------------------------------------------------

fn chrome_files() -> (Vec<u8>, Vec<u8>) {
    let (session, tabs, _) = golden("chrome");
    (fs::read(session).unwrap(), fs::read(tabs).unwrap())
}

fn read_any(data: &[u8]) {
    if let Ok(reading) = read_session(data) {
        pyjson::dumps(&reading.to_value(), &Style::python(true));
    }
    if let Ok(reading) = read_closed(data) {
        pyjson::dumps(&reading.to_value(), &Style::python(true));
    }
}

#[test]
fn test_headers_that_are_refused() {
    let cases: [(&[u8], &str); 6] = [
        (b"", "empty"),
        (b"SNS", "SNSS"),
        (b"XXXX\x03\x00\x00\x00", "SNSS"),
        (b"SNSS\x01\x00\x00\x00", "version 1"),
        (b"SNSS\x05\x00\x00\x00", "encrypted"),
        (b"SNSS\x04\x00\x00\x00", "encrypted"),
    ];
    for (data, why) in cases {
        let text = session_error(read_session(data));
        assert!(text.contains(why), "{text}");
    }
    // Python also refused text that is not bytes; here the reader takes nothing but bytes
}

#[test]
fn test_every_cut_reads_or_is_refused() {
    let (data, _) = chrome_files();
    let mut offsets: Vec<usize> = (0..80).collect();
    offsets.extend((80..data.len()).step_by(61));
    offsets.push(data.len() - 1);
    for n in offsets {
        read_any(&data[..n]);
    }
    let reading = read_session(&data[..data.len() - 5]).unwrap();
    assert!(!reading.complete);
}

#[test]
fn test_flipped_bits_read_or_are_refused() {
    let (session, tabs) = chrome_files();
    let mut rng = Random::new(7);
    for data in [session, tabs] {
        for _ in 0..250 {
            let mut flipped = data.clone();
            for _ in 0..rng.randint(1, 6) {
                let i = rng.randrange(flipped.len());
                flipped[i] ^= 1 << rng.randrange(8);
            }
            read_any(&flipped);
        }
    }
}

#[test]
fn test_a_huge_command_size_is_a_torn_end() {
    let mut data = file(vec![window(1, 0)]);
    data.extend_from_slice(&0xFFFFu16.to_le_bytes());
    data.push(S_TAB_WINDOW);
    data.extend_from_slice(&[0; 10]);
    let reading = read_session(&data).unwrap();
    assert_eq!((reading.complete, reading.commands), (false, 1));
    let mut short = file(vec![]);
    short.push(0);
    assert!(!read_session(&short).unwrap().complete);
    let mut zero = file(vec![]);
    zero.extend_from_slice(b"\x00\x00\x07"); // size 0
    assert!(!read_session(&zero).unwrap().complete);
}

#[test]
fn test_huge_lengths_inside_a_pickle_are_malformed_commands() {
    for length in [0x7FFF_FFFFu32, 0xFFFF_FFFF, 0x8000_0000, 40] {
        // a tab, an index, then the address's length
        let body = Fixed::new()
            .i(2)
            .i(0)
            .done()
            .into_iter()
            .chain(length.to_le_bytes())
            .collect::<Vec<u8>>();
        let mut payload = (body.len() as u32).to_le_bytes().to_vec();
        payload.extend(body);
        let reading = read_session(&file(vec![window(1, 0), command(S_NAVIGATION, &payload)])).unwrap();
        assert_eq!(reading.skipped.malformed, 1);
    }
    let mut bad = 0xFFFF_FFF0u32.to_le_bytes().to_vec();
    bad.extend([0; 8]);
    let bad_pickle = command(S_NAVIGATION, &bad);
    assert_eq!(read_session(&file(vec![bad_pickle])).unwrap().skipped.malformed, 1);
}

#[test]
fn test_a_file_larger_than_the_limit_is_refused_before_it_is_read() {
    let (data, _) = chrome_files();
    let tmp = Temp::new("larger");
    let big = tmp.0.join("Session_1");
    fs::write(&big, &data).unwrap();
    let small = Limits {
        file_bytes: 1000,
        ..Limits::DEFAULT
    };
    assert!(session_error(read_bytes_with(&big, &small)).contains("larger"));
    assert!(session_error(read_session_with(&data, &small)).contains("larger"));
    assert!(session_error(read_bytes(&tmp.0.join("missing"))).contains("cannot be read"));
}

#[test]
fn test_too_many_commands_or_too_much_work_is_refused() {
    let (data, _) = chrome_files();
    let few = Limits {
        commands: 10,
        ..Limits::DEFAULT
    };
    assert!(session_error(read_session_with(&data, &few)).contains("commands"));
    let addresses: Vec<String> = (0..400).map(|i| format!("http://127.0.0.1/{i}")).collect();
    let refs: Vec<&str> = addresses.iter().map(String::as_str).collect();
    let mut many = vec![window(1, 0)];
    many.extend(tab(1, 2, 0, &refs));
    for _ in 0..2000 {
        many.push(cmd(S_PRUNED, Fixed::new().i(2).i(5000).i(1)));
    }
    let started = std::time::Instant::now();
    let little = Limits {
        work: 50_000,
        ..Limits::DEFAULT
    };
    assert!(session_error(read_session_with(&file(many), &little)).contains("too long"));
    assert!(started.elapsed() < Duration::from_secs(5));
}

#[test]
fn test_counts_past_the_limits_are_skipped_and_counted() {
    let mut commands = vec![window(1, 0)];
    for tid in 2..12 {
        commands.extend(tab(1, tid, tid, &[&format!("http://127.0.0.1/{tid}")]));
    }
    let three = Limits {
        tabs: 3,
        ..Limits::DEFAULT
    };
    let reading = read_session_with(&file(commands), &three).unwrap();
    assert_eq!(reading.windows[0].tabs.len(), 3);
    assert!(reading.skipped.over_limit > 0);
    let two = Limits {
        navigations: 2,
        ..Limits::DEFAULT
    };
    let reading = read_session_with(
        &file(join(vec![vec![window(1, 0)], tab(1, 2, 0, &["a", "b", "c", "d"])])),
        &two,
    )
    .unwrap();
    assert_eq!(urls(&reading.windows[0].tabs[0].navigations), ["a", "b"]);
}

#[test]
fn test_unknown_and_malformed_commands_are_skipped_and_counted() {
    let data = file(join(vec![
        vec![window(1, 0)],
        tab(1, 2, 0, &["http://127.0.0.1/a"]),
        vec![
            command(99, b"anything"),
            command(200, b""),
            cmd(S_PINNED, Fixed::new().i(2)),
            command(S_GROUP_METADATA2, b"\x01\x02"),
            command(S_ACTIVE_WINDOW, &ii(1, 1)),
        ],
    ]));
    let reading = read_session(&data).unwrap();
    assert_eq!(
        reading.skipped,
        Skipped {
            unknown: 2,
            malformed: 3,
            over_limit: 0
        }
    );
    assert_eq!(reading.unknown_ids, [99, 200]);
    assert_eq!(urls(&reading.windows[0].tabs[0].navigations), ["http://127.0.0.1/a"]);
}

#[test]
fn test_text_that_is_not_valid_unicode_is_replaced() {
    let payload = PickleWriter::new()
        .int(2)
        .int(0)
        .bytes(b"http://127.0.0.1/\xff")
        .string16_raw(b"\x00\xd8")
        .bytes(b"")
        .int(0)
        .done();
    let reading = read_session(&file(vec![
        window(1, 0),
        command(S_TAB_WINDOW, &ii(1, 2)),
        command(S_NAVIGATION, &payload),
    ]))
    .unwrap();
    let nav = &reading.windows[0].tabs[0].navigations[0];
    assert_eq!(
        (nav.url.as_str(), nav.title.as_str()),
        ("http://127.0.0.1/\u{fffd}", "\u{fffd}")
    );
    pyjson::dumps(&reading.to_value(), &Style::python(true));
}

// --- ReplayTests: the browser's rules (session_service_commands.cc), on small made-up files --------------------

#[test]
fn test_order_windows_and_what_is_dropped() {
    let data = file(join(vec![
        vec![
            window(5, 0),
            window(3, 0),
            cmd(S_WINDOW_BOUNDS3, Fixed::new().i(3).i(1).i(2).i(30).i(40).i(2)),
        ],
        tab(5, 10, 1, &["b"]),
        tab(5, 11, 0, &["a"]),
        tab(5, 12, 1, &["c"]),
        tab(3, 13, 0, &["x"]),
        tab(7, 14, 0, &["no type, a constrained window"]),
        vec![
            command(S_TAB_INDEX, &ii(15, 0)),
            command(S_NAVIGATION, &nav(15, 0, "no window", "")),
        ],
        tab(3, 16, 1, &[]),
        vec![
            command(S_SELECTED_TAB, &ii(5, 1)),
            command(S_SELECTED_TAB, &ii(3, 9)),
            cmd(S_ACTIVE_WINDOW, Fixed::new().i(5)),
        ],
    ]));
    let reading = read_session(&data).unwrap();
    // by id: the order they opened
    assert_eq!(reading.windows.iter().map(|w| w.id).collect::<Vec<_>>(), [3, 5]);
    let second: Vec<Vec<&str>> = reading.windows[1].tabs.iter().map(|t| urls(&t.navigations)).collect();
    assert_eq!(second, [["a"], ["b"], ["c"]]);
    assert_eq!(reading.windows[1].selected_tab, 1); // visual index 1, first by id
    assert_eq!(reading.windows[0].selected_tab, 0); // no tab at 9: the first
    assert_eq!(
        (reading.windows[0].show_state, reading.windows[0].bounds),
        ("minimized", Some([1, 2, 30, 40]))
    );
    assert_eq!(reading.active_window, Some(1));
    assert_eq!(reading.windows[0].tabs.len(), 1); // a tab without pages is dropped
}

#[test]
fn test_closing_a_tab_or_a_window() {
    let data = file(join(vec![
        vec![window(1, 0), window(2, 0)],
        tab(1, 3, 0, &["a"]),
        tab(1, 4, 1, &["b"]),
        tab(2, 5, 0, &["c"]),
        vec![
            cmd(S_TAB_CLOSED, Fixed::new().i(3).x(4).q(0)),
            cmd(S_WINDOW_CLOSED, Fixed::new().i(2).x(4).q(0)),
        ],
    ]));
    let reading = read_session(&data).unwrap();
    let all: Vec<Vec<Vec<&str>>> = reading
        .windows
        .iter()
        .map(|w| w.tabs.iter().map(|t| urls(&t.navigations)).collect())
        .collect();
    assert_eq!(all, [[["b"]]]);
}

#[test]
fn test_navigations_are_replaced_pruned_and_the_current_one_found() {
    let data = file(join(vec![
        vec![window(1, 0)],
        tab(1, 2, 0, &["a", "b", "c", "d", "e"]),
        vec![
            command(S_NAVIGATION, &nav(2, 1, "b2", "B2")), // same index: replaced
            command(S_SELECTED_NAVIGATION, &ii(2, 3)),
            cmd(S_PRUNED, Fixed::new().i(2).i(0).i(2)), // a and b2 gone, d is at 1
        ],
    ]));
    let reading = read_session(&data).unwrap();
    let t = &reading.windows[0].tabs[0];
    assert_eq!(urls(&t.navigations), ["c", "d", "e"]);
    assert_eq!(t.navigations.iter().map(|n| n.index).collect::<Vec<_>>(), [0, 1, 2]);
    assert_eq!(t.current, 1);
    let data = file(join(vec![
        vec![window(1, 0)],
        tab(1, 2, 0, &["a", "b", "c"]),
        vec![
            command(S_PRUNED_BACK, &ii(2, 1)),
            command(S_SELECTED_NAVIGATION, &ii(2, 7)),
        ],
    ]));
    let reading = read_session(&data).unwrap();
    let t = &reading.windows[0].tabs[0];
    assert_eq!((urls(&t.navigations), t.current), (vec!["a"], 0)); // past the end: the last
    let data = file(join(vec![
        vec![window(1, 0)],
        tab(1, 2, 0, &["a", "b", "c"]),
        vec![command(S_PRUNED_FRONT, &ii(2, 2)), command(S_PRUNED_FRONT, &ii(2, 0))], // 0 is malformed
    ]));
    let reading = read_session(&data).unwrap();
    assert_eq!(
        (urls(&reading.windows[0].tabs[0].navigations), reading.skipped.malformed),
        (vec!["c"], 1)
    );
}

#[test]
fn test_pinned_tabs_groups_and_their_looks() {
    let (work, other) = ((1u64, 2u64), (0xFFFF_FFFF_FFFF_FFFFu64, 3u64));
    let group = |tid: i32, token: (u64, u64), on: bool| {
        cmd(S_TAB_GROUP, Fixed::new().i(tid).x(4).uq(token.0).uq(token.1).b(on).x(7))
    };
    let data = file(join(vec![
        vec![window(1, 0)],
        tab(1, 2, 0, &["p"]),
        vec![cmd(S_PINNED, Fixed::new().i(2).b(true).x(3))],
        tab(1, 3, 1, &["g1"]),
        tab(1, 4, 2, &["g2"]),
        tab(1, 5, 3, &["h"]),
        vec![
            group(4, other, true),
            group(3, work, true),
            group(5, work, true),
            group(5, (0, 0), false),
            metadata(
                work,
                "Work \u{5d0}",
                4,
                true,
                Some("0e4c1a34-5f7c-4b1e-9d2a-6f3b8c2d1e0f"),
            ),
            metadata(work, "Work", 99, false, None), // the last one counts; 99 is grey
        ],
    ]));
    let reading = read_session(&data).unwrap();
    let w = &reading.windows[0];
    assert_eq!(
        w.tabs.iter().map(|t| t.pinned).collect::<Vec<_>>(),
        [true, false, false, false]
    );
    assert_eq!(
        w.groups.iter().map(|g| g.id.as_str()).collect::<Vec<_>>(),
        ["00000000000000010000000000000002", "ffffffffffffffff0000000000000003"]
    );
    // a group without looks: plain
    let looks: Vec<(&str, &str, bool)> = w
        .groups
        .iter()
        .map(|g| (g.title.as_str(), g.color, g.collapsed))
        .collect();
    assert_eq!(looks, [("Work", "grey", false), ("", "grey", false)]);
    assert_eq!(
        w.tabs.iter().map(|t| t.group.is_none()).collect::<Vec<_>>(),
        [true, false, false, true]
    );
}

#[test]
fn test_an_older_bounds_command_and_window_types() {
    let data = file(join(vec![
        vec![
            window(1, 1),
            cmd(S_WINDOW_BOUNDS2, Fixed::new().i(1).i(0).i(0).i(5).i(6).b(true).x(3)),
        ],
        tab(1, 2, 0, &["a"]),
        vec![window(3, 17)],
        tab(3, 4, 0, &["b"]),
    ]));
    let reading = read_session(&data).unwrap();
    let (first, second) = (&reading.windows[0], &reading.windows[1]);
    assert_eq!(
        (&first.kind, first.show_state, &second.kind),
        (&WindowType::Named("popup"), "maximized", &WindowType::Number(17))
    );
    assert_eq!(second.to_value().get("type"), Some(&Value::int(17)));
}

// --- ClosedTests: the recently closed list (tab_restore_service_impl.cc) ---------------------------------------

fn entry_tab(tid: i32, names: &[&str], current: i32) -> Vec<Vec<u8>> {
    let mut out = vec![cmd(T_SELECTED_NAVIGATION, Fixed::new().i(tid).i(current).q(0))];
    for (i, n) in names.iter().enumerate() {
        out.push(command(T_NAVIGATION, &nav(tid, 40 + i as i32, n, n)));
    }
    out
}

fn tab_urls(entry: &Entry) -> Vec<&str> {
    match entry {
        Entry::Tab(t) => urls(&t.navigations),
        _ => panic!("not a tab"),
    }
}

#[test]
fn test_tabs_windows_and_groups_newest_first() {
    let group = PickleWriter::new()
        .u64(1)
        .u64(2)
        .int(30)
        .int(1)
        .int(9)
        .string16("G")
        .u32(2)
        .bool(false)
        .i64(0)
        .done();
    let mut window_fields = PickleWriter::new();
    window_fields
        .int(20)
        .int(1)
        .int(2)
        .i64(0)
        .int(0)
        .int(0)
        .int(0)
        .int(0)
        .int(3)
        .string("");
    let data = file(join(vec![
        entry_tab(1, &["a", "b"], 1),
        vec![cmd(T_PINNED, Fixed::new().b(true))],
        vec![command(T_WINDOW, &window_fields.int(0).done())],
        entry_tab(2, &["w1"], 0),
        entry_tab(3, &["w2"], 0),
        vec![command(T_CREATE_GROUP, &group)],
        entry_tab(4, &["g"], 0),
    ]));
    let entries = read_closed(&data).unwrap().entries;
    assert_eq!(
        entries.iter().map(Entry::kind).collect::<Vec<_>>(),
        ["group", "window", "tab"]
    );
    let Entry::Tab(t) = &entries[2] else { panic!() };
    assert_eq!((t.pinned, t.current, urls(&t.navigations)), (true, 1, vec!["a", "b"]));
    assert_eq!(t.navigations.iter().map(|n| n.index).collect::<Vec<_>>(), [0, 1]); // numbered by order
    let Entry::Window {
        show_state,
        selected_tab,
        bounds,
        tabs,
        ..
    } = &entries[1]
    else {
        panic!()
    };
    assert_eq!((*show_state, *selected_tab, *bounds), ("maximized", 1, None));
    assert_eq!(
        tabs.iter().map(|t| urls(&t.navigations)).collect::<Vec<_>>(),
        [["w1"], ["w2"]]
    );
    let Entry::Group { title, color, .. } = &entries[0] else {
        panic!()
    };
    assert_eq!((title.as_str(), *color), ("G", "red"));
}

#[test]
fn test_a_restored_entry_leaves_and_invalid_ones_are_dropped() {
    let data = file(join(vec![
        entry_tab(1, &["a"], 0),
        entry_tab(2, &["b"], 0),
        vec![cmd(T_RESTORED, Fixed::new().i(1))],
        entry_tab(3, &[], 0),
        entry_tab(5, &["c"], 4),
        vec![command(T_NAVIGATION, &nav(9, 0, "x", "x"))],
    ]));
    let reading = read_closed(&data).unwrap();
    assert_eq!(reading.entries.iter().map(tab_urls).collect::<Vec<_>>(), [["b"]]);
    let data = file(vec![
        command(T_NAVIGATION, &nav(9, 0, "x", "x")),
        cmd(T_PINNED, Fixed::new().b(true)),
        command(77, b""),
    ]);
    let reading = read_closed(&data).unwrap();
    assert_eq!(
        (reading.entries.len(), reading.skipped.malformed, reading.unknown_ids),
        (0, 2, vec![77])
    );
}

// --- ProfileTests ----------------------------------------------------------------------------------------------

struct Profile {
    tmp: Temp,
    profile: PathBuf,
}

impl Profile {
    fn new(name: &str) -> Profile {
        let tmp = Temp::new(name);
        let profile = tmp.0.join("User Data").join("Default");
        fs::create_dir_all(profile.join("Sessions")).unwrap();
        Profile { tmp, profile }
    }

    fn put(&self, name: &str, data: &[u8]) -> PathBuf {
        let path = self.profile.join("Sessions").join(name);
        fs::write(&path, data).unwrap();
        path
    }
}

#[test]
fn test_the_newest_file_with_a_complete_state_is_read() {
    let p = Profile::new("newest");
    let old = file(join(vec![vec![window(1, 0)], tab(1, 2, 0, &["old"])]));
    p.put("Session_9", &old);
    p.put(
        "Session_10",
        &file(join(vec![vec![window(1, 0)], tab(1, 2, 0, &["new"])])),
    );
    let unfinished = snss(
        &join(vec![vec![window(1, 0)], tab(1, 2, 0, &["unfinished"])]),
        false,
        VERSION,
    );
    p.put("Session_11", &unfinished);
    p.put("Session_12", b"SNSS\x05\x00\x00\x00");
    p.put("Session_x", &old);
    p.put("Tabs_3", &file(vec![]));
    let names: Vec<String> = session_files(&p.profile.join("Sessions"), "Session")
        .iter()
        .map(|p| name_of(p))
        .collect();
    assert_eq!(names, ["Session_12", "Session_11", "Session_10", "Session_9"]);
    let reading = read_profile(&p.profile);
    let session = reading.get("session").unwrap();
    assert_eq!(session.get("file"), Some(&Value::str("Session_10")));
    let first_tab = &session.get("windows").unwrap().as_list().unwrap()[0]
        .get("tabs")
        .unwrap()
        .as_list()
        .unwrap()[0];
    let navs = first_tab.get("navigations").unwrap().as_list().unwrap();
    assert_eq!(navs[0].get("url"), Some(&Value::str("new")));
    assert_eq!(navs.len(), 1);
    assert_eq!(reading.get("closed").unwrap().get("file"), Some(&Value::str("Tabs_3")));
    assert_eq!(reading.get("notes").unwrap().as_list().unwrap().len(), 2);
}

#[test]
fn test_nothing_to_read() {
    let p = Profile::new("nothing");
    let reading = read_profile(&p.tmp.0.join("nowhere"));
    assert_eq!(
        (reading.get("session"), reading.get("closed"), reading.get("notes")),
        (Some(&Value::Null), Some(&Value::Null), Some(&Value::List(Vec::new())))
    );
    fs::create_dir(p.profile.join("Sessions_Encrypted")).unwrap();
    fs::write(
        p.profile.join("Sessions_Encrypted").join("Session_1"),
        b"SNSS\x05\x00\x00\x00",
    )
    .unwrap();
    let reading = read_profile(&p.profile);
    let note = reading.get("notes").unwrap().as_list().unwrap()[0]
        .text()
        .unwrap()
        .to_vec();
    assert!(String::from_utf8(note).unwrap().contains("encrypted"));
}

fn run_main(args: &[&str], hooks: &Hooks) -> (i32, String, String) {
    let args: Vec<String> = args.iter().map(|a| a.to_string()).collect();
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = main_with(&args, hooks, &mut out, &mut err);
    (code, String::from_utf8(out).unwrap(), String::from_utf8(err).unwrap())
}

#[test]
fn test_the_command_line_only_reads() {
    let p = Profile::new("cli-read");
    let path = p.put("Session_5", &fs::read(golden("thorium").0).unwrap());
    let before = fs::read(&path).unwrap();
    let (profile, file_arg) = (
        p.profile.to_string_lossy().into_owned(),
        path.to_string_lossy().into_owned(),
    );
    let (code, out, _) = run_main(&["read", "--profile", &profile], &Hooks::standard());
    assert_eq!(code, 0);
    assert_eq!(pyjson::parse(&out).unwrap().get("format"), Some(&Value::str(FORMAT)));
    let (code, out, _) = run_main(&["read", "--file", &file_arg], &Hooks::standard());
    assert_eq!(code, 0);
    let commands = read_session(&before).unwrap().commands as i64;
    assert_eq!(
        pyjson::parse(&out).unwrap().get("commands"),
        Some(&Value::int(commands))
    );
    assert_eq!(fs::read(&path).unwrap(), before);
    let bad = p.put("Session_6", b"nope");
    let (code, _, err) = run_main(&["read", "--file", &bad.to_string_lossy()], &Hooks::standard());
    assert_eq!(code, 2);
    assert!(err.starts_with("sessions: "), "{err}");
}

// --- ImportTests -----------------------------------------------------------------------------------------------

struct Import {
    tmp: Temp,
    src: PathBuf,
    dst: PathBuf,
    expected: Value,
}

/// Written just before: test_a_session_written_a_moment_ago_is_refused has the wait.
fn quiet() -> Hooks<'static> {
    Hooks {
        quiet_seconds: 0.0,
        session_files: &session_files,
    }
}

impl Import {
    fn new(name: &str) -> Import {
        let tmp = Temp::new(&format!("tabs-import-{name}"));
        let src = tmp.0.join("Chrome").join("User Data").join("Default");
        fs::create_dir_all(src.join("Sessions")).unwrap();
        let (session, tabs, expected) = golden("chrome");
        for f in [session, tabs] {
            fs::copy(&f, src.join("Sessions").join(f.file_name().unwrap())).unwrap();
        }
        let dst = tmp.0.join("Thoron").join("User Data").join("Default");
        let me = Import {
            tmp,
            src,
            dst,
            expected,
        };
        me.put_src(
            "Session_1",
            &file(join(vec![vec![window(1, 0)], tab(1, 2, 0, &["an older session"])])),
        );
        fs::create_dir_all(&me.dst).unwrap();
        fs::write(me.dst.join("Preferences"), "{}").unwrap();
        fs::write(
            me.user_data().join("Local State"),
            r#"{"os_crypt": {"encrypted_key": "k"}, "was": {"x": 1}}"#,
        )
        .unwrap();
        me
    }

    fn user_data(&self) -> PathBuf {
        self.dst.parent().unwrap().to_path_buf()
    }

    fn put_src(&self, name: &str, data: &[u8]) {
        fs::write(self.src.join("Sessions").join(name), data).unwrap();
    }

    fn import(&self, set_aside: bool) -> Result<Imported, ImportError> {
        import_sessions_with(&self.src, &self.dst, set_aside, &quiet())
    }
}

fn without_file(value: &Value) -> Value {
    let Value::Map(pairs) = value else {
        panic!("not an object")
    };
    Value::Map(
        pairs
            .iter()
            .filter(|(k, _)| k != b"file")
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect(),
    )
}

#[test]
fn test_the_newest_session_comes_over_verified_and_reads_the_same() {
    let t = Import::new("newest");
    let before = snapshot(&t.src);
    let done = t.import(false).unwrap();
    assert_eq!(snapshot(&t.src), before); // the source is never changed
    let mut files = done.files.clone();
    files.sort();
    let mut golden_names: Vec<String> = names_in(&golden_folder().join("chrome"))
        .into_iter()
        .filter(|n| n.contains('_'))
        .collect();
    golden_names.sort();
    assert_eq!(files, golden_names);
    let c = done.counts;
    assert_eq!((c.windows, c.tabs, c.groups, c.pinned, done.closed), (2, 7, 3, 1, 3));
    assert!(done.verified && done.source_unchanged);
    let reading = read_profile(&t.dst);
    assert_eq!(
        &without_file(reading.get("session").unwrap()),
        t.expected.get("session").unwrap()
    );
    assert_eq!(
        &without_file(reading.get("closed").unwrap()),
        t.expected.get("closed").unwrap()
    );
}

#[test]
fn test_the_links_to_the_source_s_saved_groups_are_left_out() {
    let t = Import::new("unlinked");
    let done = t.import(false).unwrap();
    assert_eq!(done.unlinked_groups, 3);
    for name in &done.files {
        let copied = fs::read(t.dst.join("Sessions").join(name)).unwrap();
        let original = fs::read(t.src.join("Sessions").join(name)).unwrap();
        let prefix = name.split('_').next().unwrap();
        let changed: &[u8] = if prefix == "Session" {
            &[S_GROUP_METADATA2]
        } else {
            &[T_GROUP_DATA, T_CREATE_GROUP]
        };
        assert_ne!(copied, original);
        // nothing linked is left
        assert_eq!(unlink_saved_groups(&copied, prefix).unwrap(), (copied.clone(), 0));
        assert_eq!(unlink_saved_groups(&original, prefix).unwrap().0, copied);
        let kept = |data: &[u8]| -> Vec<(u8, Vec<u8>)> {
            raw_commands(data)
                .unwrap()
                .0
                .into_iter()
                .filter(|(c, _)| !changed.contains(c))
                .collect()
        };
        assert_eq!(kept(&original), kept(&copied)); // every other command as it was
    }
}

#[test]
fn test_commands_thoron_would_stop_at_are_left_out_of_the_copy() {
    let t = Import::new("left-out");
    let vendor = command(120, b"another browser's own data");
    let damaged = cmd(S_PINNED, Fixed::new().i(2));
    let commands = join(vec![
        vec![window(1, 0)],
        tab(1, 2, 0, &["http://127.0.0.1/a"]),
        vec![vendor.clone()],
        tab(1, 3, 1, &["http://127.0.0.1/b"]),
        vec![damaged.clone(), cmd(S_PINNED, Fixed::new().i(3).b(true).x(3))],
    ]);
    let original = file(commands.clone());
    let (copy, done) = prepare_copy(&original, "Session").unwrap();
    assert_eq!(
        done,
        Prepared {
            unlinked_groups: 0,
            left_out: 2
        }
    );
    assert_eq!(
        copy,
        file(commands.into_iter().filter(|c| *c != vendor && *c != damaged).collect())
    );
    assert_eq!(
        read_session(&copy).unwrap().essence(),
        read_session(&original).unwrap().essence()
    );
    assert_eq!(read_session(&copy).unwrap().skipped, Skipped::default());
    for name in ["Session_13439326313952943", "Session_1"] {
        let _ = fs::remove_file(t.src.join("Sessions").join(name));
    }
    t.put_src("Session_7", &original);
    let done = t.import(false).unwrap();
    assert_eq!(done.left_out, 2);
    assert_eq!(fs::read(t.dst.join("Sessions").join("Session_7")).unwrap(), copy);
}

#[test]
fn test_a_skipped_command_in_the_closed_list_changes_nothing() {
    let mut window_fields = PickleWriter::new();
    window_fields
        .int(20)
        .int(0)
        .int(2)
        .i64(0)
        .int(0)
        .int(0)
        .int(0)
        .int(0)
        .int(1)
        .string("");
    let tab_of = vec![
        cmd(T_SELECTED_NAVIGATION, Fixed::new().i(5).i(0).q(0)),
        command(T_NAVIGATION, &nav(5, 0, "w1", "")),
    ];
    let restored_too_early = cmd(T_RESTORED, Fixed::new().i(99));
    let data = file(join(vec![
        vec![command(T_WINDOW, &window_fields.int(0).done())],
        tab_of,
        vec![
            restored_too_early.clone(),
            cmd(T_SELECTED_NAVIGATION, Fixed::new().i(6).i(0).q(0)),
            command(T_NAVIGATION, &nav(6, 0, "w2", "")),
        ],
    ]));
    let reading = read_closed(&data).unwrap();
    let windows: Vec<Vec<Vec<&str>>> = reading
        .entries
        .iter()
        .map(|e| e.tabs().iter().map(|t| urls(&t.navigations)).collect())
        .collect();
    assert_eq!(windows, [[["w1"], ["w2"]]]);
    let (copy, done) = prepare_copy(&data, "Tabs").unwrap();
    assert_eq!(done.left_out, 1);
    assert!(!copy
        .windows(restored_too_early.len())
        .any(|w| w == restored_too_early.as_slice()));
    assert_eq!(read_closed(&copy).unwrap().essence(), reading.essence());
}

#[test]
fn test_a_session_written_a_moment_ago_is_refused() {
    // THREAT_MODEL I2: the source's browser may still be closing (the golden files keep their old dates)
    let t = Import::new("moment");
    for entry in fs::read_dir(t.src.join("Sessions")).unwrap().flatten() {
        File::options()
            .write(true)
            .open(entry.path())
            .unwrap()
            .set_modified(SystemTime::now())
            .unwrap();
    }
    let before = snapshot(&t.tmp.0);
    let waiting = Hooks {
        quiet_seconds: 15.0,
        session_files: &session_files,
    };
    let text = refusal(import_sessions_with(&t.src, &t.dst, false, &waiting));
    assert!(text.contains("a moment ago"), "{text}");
    assert_eq!(snapshot(&t.tmp.0), before);
}

#[test]
fn test_refusals_change_nothing() {
    let t = Import::new("refusals");
    let src_lock = t.src.parent().unwrap().join("lockfile");
    fs::write(&src_lock, b"").unwrap();
    let before = snapshot(&t.tmp.0);
    assert!(refusal(t.import(false)).contains("source browser is running"));
    assert_eq!(snapshot(&t.tmp.0), before);
    fs::remove_file(&src_lock).unwrap();
    let dst_lock = t.user_data().join("lockfile");
    fs::write(&dst_lock, b"").unwrap();
    assert!(refusal(t.import(false)).contains("Thoron is running"));
    fs::remove_file(&dst_lock).unwrap();
    fs::remove_file(t.dst.join("Preferences")).unwrap();
    assert!(refusal(t.import(false)).contains("start Thoron once"));
    fs::write(t.dst.join("Preferences"), "{}").unwrap();
    assert!(refusal(import_sessions_with(&t.dst, &t.dst, false, &quiet())).contains("overlap"));
    let missing = import_sessions_with(&t.tmp.0.join("missing"), &t.dst, false, &quiet());
    assert!(refusal(missing).contains("not a profile folder"));
    let empty = t.tmp.0.join("Empty").join("Default");
    fs::create_dir_all(&empty).unwrap();
    assert!(refusal(import_sessions_with(&empty, &t.dst, false, &quiet())).contains("no session"));
    assert!(!t.dst.join("Sessions").exists());
}

#[test]
fn test_thoron_s_own_session_is_refused_or_set_aside() {
    let t = Import::new("own");
    let own = t.dst.join("Sessions");
    fs::create_dir(&own).unwrap();
    fs::write(own.join("Session_5"), b"thoron's own").unwrap();
    fs::write(own.join("Tabs_5"), b"thoron's closed").unwrap();
    let before = snapshot(&t.dst);
    assert!(refusal(t.import(false)).contains("session of its own"));
    assert_eq!(snapshot(&t.dst), before);
    let done = t.import(true).unwrap();
    let aside = own.join(done.set_aside.as_ref().unwrap());
    assert_eq!(fs::read(aside.join("Session_5")).unwrap(), b"thoron's own");
    assert_eq!(fs::read(aside.join("Tabs_5")).unwrap(), b"thoron's closed");
    let reading = read_profile(&t.dst);
    assert_eq!(
        reading.get("session").unwrap().get("file"),
        Some(&Value::str(&done.files[0]))
    );
}

#[test]
fn test_a_file_already_there_is_never_written_over() {
    let t = Import::new("there");
    let own = t.dst.join("Sessions");
    fs::create_dir(&own).unwrap();
    let name = name_of(&find(&golden_folder().join("chrome"), "Tabs_"));
    fs::write(own.join(&name), b"keep").unwrap();
    // Thoron's own files are looked at too late for this case: hide them
    let hidden = |folder: &Path, prefix: &str| {
        if folder == own {
            Vec::new()
        } else {
            session_files(folder, prefix)
        }
    };
    let hooks = Hooks {
        quiet_seconds: 0.0,
        session_files: &hidden,
    };
    let text = refusal(import_sessions_with(&t.src, &t.dst, false, &hooks));
    assert!(text.contains("already exists"), "{text}");
    assert_eq!(fs::read(own.join(&name)).unwrap(), b"keep");
}

#[test]
fn test_restore_on_next_start() {
    let t = Import::new("restore");
    let state = t.user_data().join("Local State");
    restore_on_next_start(&t.user_data()).unwrap();
    let written = parse_file(&state);
    let want = pyjson::parse(r#"{"os_crypt": {"encrypted_key": "k"}, "was": {"x": 1, "restarted": true}}"#).unwrap();
    assert_eq!(written, want);
    // in Python's own form: one line, no spaces, the new key last
    assert_eq!(
        fs::read_to_string(&state).unwrap(),
        r#"{"os_crypt":{"encrypted_key":"k"},"was":{"x":1,"restarted":true}}"#
    );
    assert_eq!(names_in(&t.user_data()), ["Default", "Local State"]);
    fs::write(&state, "{broken").unwrap();
    let text = refusal(restore_on_next_start(&t.user_data()));
    assert!(text.contains("cannot be read"), "{text}");
    assert_eq!(
        text,
        "Local State cannot be read (Expecting property name enclosed in double quotes: line 1 column 2 (char 1)); \
         it was not changed"
    );
    assert_eq!(fs::read_to_string(&state).unwrap(), "{broken");
    fs::write(&state, "[]").unwrap();
    assert!(refusal(restore_on_next_start(&t.user_data())).contains("not what a browser writes"));
}

#[test]
fn test_the_temporary_local_state_goes_on_failure_too() {
    // threat model I8: the file written before the switch lies beside Local State, inside the destination, and
    // is deleted whether the switch works or not
    let t = Import::new("restore-fails");
    let state = t.user_data().join("Local State");
    let before = fs::read(&state).unwrap();
    let mut full = |_: &Path, _: &Path| Err(io::Error::other("the disk is full"));
    let text = refusal(restore_on_next_start_with(&t.user_data(), &mut full));
    assert!(text.contains("could not be written"), "{text}");
    assert_eq!(fs::read(&state).unwrap(), before);
    assert_eq!(names_in(&t.user_data()), ["Default", "Local State"]);
}

/// Makes `link` point at the folder `target`: a junction (Windows only, needs no rights) or a symbolic link.
/// False when this system cannot make that kind.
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

/// Removes the link or junction at `link`, never what it points at.
fn remove_link(link: &Path) {
    if fs::remove_dir(link).is_err() {
        let _ = fs::remove_file(link);
    }
}

fn copy_tree(from: &Path, to: &Path) {
    fs::create_dir_all(to).unwrap();
    for entry in fs::read_dir(from).unwrap().flatten() {
        fs::copy(entry.path(), to.join(entry.file_name())).unwrap();
    }
}

#[test]
fn test_a_sessions_folder_that_is_a_link_or_junction_is_refused() {
    // threat model I4: nothing outside the two profiles is read or written through a link
    let t = Import::new("links");
    let held = t.tmp.0.join("Held elsewhere");
    fs::rename(t.src.join("Sessions"), &held).unwrap();
    let outside = t.tmp.0.join("Outside");
    fs::create_dir(&outside).unwrap();
    let mut made = 0;
    for junction in [false, true] {
        if !folder_link(&t.src.join("Sessions"), &held, junction) {
            continue;
        }
        made += 1;
        let text = refusal(t.import(false));
        remove_link(&t.src.join("Sessions"));
        assert!(text.contains("link or junction"), "{text}");
        assert!(!t.dst.join("Sessions").exists());
        copy_tree(&held, &t.src.join("Sessions"));
        assert!(folder_link(&t.dst.join("Sessions"), &outside, junction));
        let text = refusal(t.import(false));
        remove_link(&t.dst.join("Sessions"));
        fs::remove_dir_all(t.src.join("Sessions")).unwrap();
        assert!(text.contains("link or junction"), "{text}");
        assert!(fs::read_dir(&outside).unwrap().next().is_none());
    }
    assert!(held.is_dir());
    if made == 0 {
        eprintln!("this system can make no link to a folder: not checked");
    }
}

#[test]
fn test_a_session_file_that_is_a_link_is_passed_over() {
    let t = Import::new("file-link");
    let outside = t.tmp.0.join("outside session");
    fs::write(
        &outside,
        file(join(vec![
            vec![window(1, 0)],
            tab(1, 2, 0, &["http://127.0.0.1/outside"]),
        ])),
    )
    .unwrap();
    // newer than every real one
    let link = t.src.join("Sessions").join("Session_99999999999999999");
    #[cfg(windows)]
    let made = std::os::windows::fs::symlink_file(&outside, &link).is_ok();
    #[cfg(unix)]
    let made = std::os::unix::fs::symlink(&outside, &link).is_ok();
    if !made {
        eprintln!("this system can make no link to a file: not checked");
        return;
    }
    assert!(!session_files(&t.src.join("Sessions"), "Session").contains(&link));
    let done = t.import(false).unwrap();
    assert!(!done.files.contains(&name_of(&link)));
    assert!(!t.dst.join("Sessions").join(name_of(&link)).exists());
}

#[test]
fn test_the_command_line_import() {
    let t = Import::new("cli");
    let (src, dst) = (
        t.src.to_string_lossy().into_owned(),
        t.dst.to_string_lossy().into_owned(),
    );
    let (code, text, _) = run_main(
        &["import", "--from", &src, "--to", &dst, "--restore-on-next-start"],
        &quiet(),
    );
    assert_eq!(code, 0, "{text}");
    assert!(text.contains("2 window(s), 7 tab(s), 3 group(s), 1 pinned"), "{text}");
    assert!(text.contains("3 group(s) come over as Thoron's own"), "{text}");
    let state = parse_file(&t.user_data().join("Local State"));
    assert_eq!(state.get("was").unwrap().get("restarted"), Some(&Value::Bool(true)));
    let (code, text, _) = run_main(&["import", "--from", &src, "--to", &dst], &quiet());
    assert_eq!(code, 1);
    assert!(text.contains("session of its own"), "{text}");
}

// --- FuzzerTests: a fixed short run keeps every promise the import relies on, and the fuzzer does tell a reader
// that breaks one (threat model I3; the long runs are by hand) ---------------------------------------------------

#[test]
fn test_a_fixed_run_of_mutated_inputs_reads_or_is_refused() {
    let inputs = fuzz::corpus();
    // the golden files and the made-up ones
    assert!(inputs.len() >= 2 * BROWSERS.len() + 2);
    for seed in 0..300 {
        let data = fuzz::mutate(&mut Random::new(seed), &inputs);
        assert_eq!(fuzz::check(&data), Ok(()), "seed {seed}");
    }
}

#[test]
fn test_the_same_seed_gives_the_same_input() {
    let inputs = fuzz::corpus();
    assert_eq!(
        fuzz::mutate(&mut Random::new(7), &inputs),
        fuzz::mutate(&mut Random::new(7), &inputs)
    );
}

fn run_fuzzer(fuzzer: &fuzz::Fuzzer, args: &[&str]) -> (i32, String, String) {
    let args: Vec<String> = args.iter().map(|a| a.to_string()).collect();
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = fuzz::main_with(fuzzer, &args, &mut out, &mut err, &|| {});
    (code, String::from_utf8(out).unwrap(), String::from_utf8(err).unwrap())
}

#[test]
fn test_a_reader_that_breaks_its_promise_is_found() {
    let inputs = fuzz::corpus();
    let mutate = |rng: &mut Random| fuzz::mutate(rng, &inputs);
    let crashing = |_: &[u8]| -> Result<SessionReading, SessionError> { panic!("index out of range: a crash") };
    let broken_check = |data: &[u8]| fuzz::check_with(data, &crashing);
    let (code, _, err) = run_fuzzer(&fuzz::fuzzer(&inputs, &mutate, &broken_check), &["--repeat", "1"]);
    assert_eq!(code, 1);
    assert!(err.contains("panic: index out of range"), "{err}");
    let (code, out, _) = run_fuzzer(&fuzz::fuzzer(&inputs, &mutate, &fuzz::check), &["--repeat", "1"]);
    assert_eq!(code, 0);
    assert!(out.contains("no crash"), "{out}");
}

// --- what the Rust program does itself -------------------------------------------------------------------------

#[test]
fn the_fuzzer_s_inputs_are_the_python_fuzzer_s() {
    // the first inputs of seeds 0.. and a digest of 2000 of them, as tools/migrate/fuzz_sessions.py made them
    let inputs = fuzz::corpus();
    assert_eq!(inputs.len(), 14);
    let first: Vec<(usize, String)> = (0..3)
        .map(|seed| {
            let data = fuzz::mutate(&mut Random::new(seed), &inputs);
            (data.len(), sha256::hex(&sha256::digest(&data))[..16].to_string())
        })
        .collect();
    assert_eq!(
        first,
        [
            (484, "866a854c805b971b".to_string()),
            (17898, "7cdf7a251cc89297".to_string()),
            (558, "e30d6115f693e442".to_string())
        ]
    );
    let mut all = sha256::Sha256::new();
    for seed in 0..2000 {
        all.update(&sha256::digest(&fuzz::mutate(&mut Random::new(seed), &inputs)));
    }
    assert_eq!(&sha256::hex(&all.finish())[..16], "6f4a2088a19317e6");
}

#[test]
fn readings_are_the_python_reader_s_on_fuzzed_inputs() {
    // for 1000 inputs of the fuzzer, as Python's sessions.py gave them: each reading as `json.dumps(reading,
    // ensure_ascii=False, indent=2)` or its error, the unlinked file, and the import's copy with what it did
    let inputs = fuzz::corpus();
    let mut all = sha256::Sha256::new();
    let mut errors = 0;
    for seed in 0..1000 {
        let data = fuzz::mutate(&mut Random::new(seed), &inputs);
        for prefix in ["Session", "Tabs"] {
            let reading = if prefix == "Session" {
                read_session(&data).map(|r| r.to_value())
            } else {
                read_closed(&data).map(|r| r.to_value())
            };
            let reading = match reading {
                Ok(reading) => reading,
                Err(e) => {
                    errors += 1;
                    all.update(format!("E:{e}").as_bytes());
                    continue;
                }
            };
            all.update(&pyjson::dumps(&reading, &Style::indented(2, false)));
            all.update(&unlink_saved_groups(&data, prefix).unwrap().0);
            let (copy, done) = prepare_copy(&data, prefix).unwrap();
            all.update(&copy);
            all.update(
                format!(
                    "{{\"unlinked_groups\": {}, \"left_out\": {}}}",
                    done.unlinked_groups, done.left_out
                )
                .as_bytes(),
            );
        }
    }
    assert_eq!((errors, &sha256::hex(&all.finish())[..16]), (10, "da4f5f58a4ccdbaf"));
}

#[test]
fn the_built_in_golden_files_are_all_of_them() {
    let mut on_disk = Vec::new();
    for browser in names_in(&golden_folder()) {
        let folder = golden_folder().join(&browser);
        if !folder.is_dir() {
            continue;
        }
        for name in names_in(&folder) {
            if name.starts_with("Session_") || name.starts_with("Tabs_") {
                on_disk.push(format!("{browser}/{name}"));
            }
        }
    }
    let built_in: Vec<String> = fuzz::GOLDEN.iter().map(|(name, _)| name.to_string()).collect();
    assert_eq!(built_in, on_disk);
    for (name, data) in fuzz::GOLDEN {
        assert_eq!(fs::read(golden_folder().join(name)).unwrap(), data);
    }
}

#[test]
fn python_s_random_numbers() {
    // random.Random(12345): [randrange(10) x5], random(), randbytes(7), randint(1, 64), choice('abcdef')
    let mut r = Random::new(12345);
    let five: Vec<usize> = (0..5).map(|_| r.randrange(10)).collect();
    assert_eq!(five, [6, 0, 4, 5, 3]);
    assert_eq!(r.random(), 0.27024484102434043);
    assert_eq!(r.randbytes(7), [0x50, 0xaa, 0xac, 0x6f, 0x5f, 0x64, 0x29]);
    assert_eq!(r.randint(1, 64), 48);
    assert_eq!(*r.choice(&['a', 'b', 'c', 'd', 'e', 'f']), 'a');
    assert_eq!(Random::new(-7).randrange(1000), 331);
    assert_eq!(Random::new(0).randrange(1000), 864);
    assert_eq!(Random::new((1 << 40) + 3).randrange(1000), 225);
}

#[test]
fn python_s_json_errors() {
    let cases = [
        ("[1,]", "Expecting value: line 1 column 4 (char 3)"),
        (
            "{\"a\":1,}",
            "Expecting property name enclosed in double quotes: line 1 column 8 (char 7)",
        ),
        ("", "Expecting value: line 1 column 1 (char 0)"),
        (" ", "Expecting value: line 1 column 2 (char 1)"),
        ("[1 2]", "Expecting ',' delimiter: line 1 column 4 (char 3)"),
        ("{\"a\" 1}", "Expecting ':' delimiter: line 1 column 6 (char 5)"),
        (
            "{1:2}",
            "Expecting property name enclosed in double quotes: line 1 column 2 (char 1)",
        ),
        ("\"abc", "Unterminated string starting at: line 1 column 1 (char 0)"),
        ("\"a\\x\"", "Invalid \\escape: line 1 column 3 (char 2)"),
        ("\"\\u12\"", "Invalid \\uXXXX escape: line 1 column 3 (char 2)"),
        ("\"\\u0041", "Invalid \\uXXXX escape: line 1 column 3 (char 2)"),
        ("[", "Expecting value: line 1 column 2 (char 1)"),
        ("nul", "Expecting value: line 1 column 1 (char 0)"),
        ("-", "Expecting value: line 1 column 1 (char 0)"),
        ("1e", "Extra data: line 1 column 2 (char 1)"),
        ("01", "Extra data: line 1 column 2 (char 1)"),
        ("\"a\nb\"", "Invalid control character at: line 1 column 3 (char 2)"),
        ("{\"a\":}", "Expecting value: line 1 column 6 (char 5)"),
        ("[1,", "Expecting value: line 1 column 4 (char 3)"),
        ("tru", "Expecting value: line 1 column 1 (char 0)"),
        ("[1,\n 2,]", "Expecting value: line 2 column 4 (char 7)"),
        (
            "\u{feff}{}",
            "Unexpected UTF-8 BOM (decode using utf-8-sig): line 1 column 1 (char 0)",
        ),
        ("{\"a\":1}x", "Extra data: line 1 column 8 (char 7)"),
        ("-Inf", "Expecting value: line 1 column 1 (char 0)"),
        ("[1.]", "Expecting ',' delimiter: line 1 column 3 (char 2)"),
        ("\"\\ud800\\u12\"", "Invalid \\uXXXX escape: line 1 column 9 (char 8)"),
        ("{\"a\":1,\"b\"}", "Expecting ':' delimiter: line 1 column 11 (char 10)"),
        ("[1]  \n x", "Extra data: line 2 column 2 (char 7)"),
    ];
    for (text, want) in cases {
        let got = pyjson::parse(text).map(|_| ()).unwrap_err();
        assert_eq!(got.to_string(), want, "{text:?}");
        assert_eq!(got.python_name(), "JSONDecodeError");
    }
    let deep = |n: usize| format!("{}{}", "[".repeat(n), "]".repeat(n));
    assert!(pyjson::parse(&deep(2997)).is_ok());
    let error = pyjson::parse(&deep(2998)).map(|_| ()).unwrap_err();
    assert_eq!(error, JsonError::Recursion { object: false });
    assert_eq!(
        error.to_string(),
        "maximum recursion depth exceeded while decoding a JSON array from a unicode string"
    );
    let objects = format!("{}1{}", "{\"a\":".repeat(2998), "}".repeat(2998));
    assert_eq!(
        pyjson::parse(&objects).map(|_| ()).unwrap_err(),
        JsonError::Recursion { object: true }
    );
    let long = pyjson::parse(&"9".repeat(4301)).map(|_| ()).unwrap_err();
    assert_eq!(
        long.to_string(),
        "Exceeds the limit (4300 digits) for integer string conversion: value has 4301 digits; use \
         sys.set_int_max_str_digits() to increase the limit"
    );
    assert_eq!(long.python_name(), "ValueError");
    assert!(pyjson::parse(&"9".repeat(4300)).is_ok());
    // a repeated key keeps its place and takes the last value; NaN and Infinity are read
    let v = pyjson::parse(r#"{"a": 1, "b": 2, "a": 3, "c": [NaN, -Infinity, -0, 1e999]}"#).unwrap();
    assert_eq!(
        pyjson::dumps_text(&v, &Style::python(true)),
        r#"{"a": 3, "b": 2, "c": [NaN, -Infinity, 0, Infinity]}"#
    );
}

#[test]
fn python_s_json_text() {
    let floats = [
        (1e16, "1e+16"),
        (1e-5, "1e-05"),
        (0.0001, "0.0001"),
        (123.456, "123.456"),
        (1e22, "1e+22"),
        (1.5e300, "1.5e+300"),
        (-0.0, "-0.0"),
        (0.0, "0.0"),
        (1e308, "1e+308"),
        (-0.5, "-0.5"),
        (1234567890123456.0, "1234567890123456.0"),
        (12345678901234567.0, "1.2345678901234568e+16"),
        (5e-324, "5e-324"),
        (2.5, "2.5"),
        (100.0, "100.0"),
        (1e15, "1000000000000000.0"),
        (0.1 + 0.2, "0.30000000000000004"),
    ];
    for (value, want) in floats {
        assert_eq!(pyjson::float_repr(value), want);
    }
    let v = pyjson::parse(r#"{"a": [1, 2, {"b": null}], "c": "\u00e9\u007f\u0001\n\u2028\ud83d\ude00"}"#).unwrap();
    assert_eq!(
        pyjson::dumps_text(&v, &Style::python(true)),
        r#"{"a": [1, 2, {"b": null}], "c": "\u00e9\u007f\u0001\n\u2028\ud83d\ude00"}"#
    );
    assert_eq!(
        pyjson::dumps_text(&v, &Style::python(false)),
        "{\"a\": [1, 2, {\"b\": null}], \"c\": \"\u{e9}\u{7f}\\u0001\\n\u{2028}\u{1f600}\"}"
    );
    let v = pyjson::parse(r#"{"a": [], "b": {}, "c": [1]}"#).unwrap();
    assert_eq!(
        pyjson::dumps_text(&v, &Style::indented(1, false)),
        "{\n \"a\": [],\n \"b\": {},\n \"c\": [\n  1\n ]\n}"
    );
    // a lone surrogate is kept, written as UTF-8 would write its code point, and cleaned as Python cleans it
    let lone = pyjson::parse(r#""a\ud800b""#).unwrap();
    assert_eq!(lone.text().unwrap(), b"a\xed\xa0\x80b");
    assert_eq!(pyjson::clean_text(lone.text().unwrap()), "a\u{fffd}b");
    assert_eq!(pyjson::utf8_replace(lone.text().unwrap()), b"a?b");
    assert_eq!(pyjson::clean_text(b"\xed\xa0\xbd\xed\xb8\x80"), "\u{1f600}"); // a pair held as two
                                                                              // Python's words for bytes that are not UTF-8
    let cases: [(&[u8], &str); 6] = [
        (
            b"\xff",
            "'utf-8' codec can't decode byte 0xff in position 0: invalid start byte",
        ),
        (
            b"ab\xe2\x82",
            "'utf-8' codec can't decode bytes in position 2-3: unexpected end of data",
        ),
        (
            b"ab\xe2",
            "'utf-8' codec can't decode byte 0xe2 in position 2: unexpected end of data",
        ),
        (
            b"\xe2\x28\xa1",
            "'utf-8' codec can't decode byte 0xe2 in position 0: invalid continuation byte",
        ),
        (
            b"\xed\xa0\x80",
            "'utf-8' codec can't decode byte 0xed in position 0: invalid continuation byte",
        ),
        (
            b"abc\xf0\x9f\x98",
            "'utf-8' codec can't decode bytes in position 3-5: unexpected end of data",
        ),
    ];
    for (bytes, want) in cases {
        let error = std::str::from_utf8(bytes).unwrap_err();
        assert_eq!(pyjson::utf8_error_text(bytes, &error), want);
    }
    for (value, want) in [
        (1.0, "1"),
        (20.0, "20"),
        (0.5, "0.5"),
        (1440.0, "1440"),
        (1e-5, "1e-05"),
        (123456789.0, "1.23457e+08"),
        (0.25, "0.25"),
        (1e6, "1e+06"),
        (999999.5, "1e+06"),
    ] {
        assert_eq!(fuzz::python_g(value), want);
    }
}

#[test]
fn values_are_compared_copied_and_dropped_without_recursion() {
    let deep = format!("{}{}", "[".repeat(2997), "]".repeat(2997));
    let a = pyjson::parse(&deep).unwrap();
    let b = a.clone();
    assert_eq!(a, b);
    assert_eq!(pyjson::dumps(&a, &Style::python(true)), deep.as_bytes());
    // Python's == between numbers
    assert_eq!(
        pyjson::parse("[1, true, 2.0]").unwrap(),
        pyjson::parse("[1.0, 1, 2]").unwrap()
    );
    assert_ne!(pyjson::parse("NaN").unwrap(), pyjson::parse("NaN").unwrap());
    assert_eq!(
        pyjson::parse(r#"{"a": 1, "b": 2}"#).unwrap(),
        pyjson::parse(r#"{"b": 2, "a": 1}"#).unwrap()
    );
}

#[test]
fn utc_stamps_are_python_s() {
    assert_eq!(utc_stamp(0), "19700101-000000");
    assert_eq!(utc_stamp(1_800_000_000), "20270115-080000");
    assert_eq!(utc_stamp(951_782_400), "20000229-000000");
}
