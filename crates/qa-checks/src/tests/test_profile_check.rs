// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! Profile compatibility check (ROADMAP Q.7): the Python tests of `thoron-profile-check`.

use super::{json, run_cli, Temp};
use crate::profile_check as pc;
use crate::values::num;
use std::fs;
use std::path::{Path, PathBuf};
use thoron_common::pyjson::{dumps, loads, Style, Value};
use thoron_common::sqlite::Connection;

const G1: (u64, u64) = (0x1111, 0x2222);
const G2: (u64, u64) = (0x3333, 0x4444);
const SECRET_KEY: &str = "c2VjcmV0LWtleS12YWx1ZQ==";

fn rec(cmd: u8, payload: &[u8]) -> Vec<u8> {
    let mut out = ((payload.len() + 1) as u16).to_le_bytes().to_vec();
    out.push(cmd);
    out.extend_from_slice(payload);
    out
}

fn snss(records: &[Vec<u8>], version: i32) -> Vec<u8> {
    let mut out = b"SNSS".to_vec();
    out.extend(version.to_le_bytes());
    for r in records {
        out.extend(r);
    }
    out
}

fn tab_window(window: i32, tab: i32) -> Vec<u8> {
    rec(0, &[window.to_le_bytes(), tab.to_le_bytes()].concat())
}

fn tab_closed(tab: i32) -> Vec<u8> {
    rec(16, &[&tab.to_le_bytes()[..], &[0; 4], &0i64.to_le_bytes()].concat())
}

fn window_closed(window: i32) -> Vec<u8> {
    rec(17, &[&window.to_le_bytes()[..], &[0; 4], &0i64.to_le_bytes()].concat())
}

fn pinned(tab: i32) -> Vec<u8> {
    rec(12, &[&tab.to_le_bytes()[..], &[1], &[0; 3]].concat())
}

fn tab_group(tab: i32, token: Option<(u64, u64)>) -> Vec<u8> {
    let (hi, lo) = token.unwrap_or((0, 0));
    let payload = [
        &tab.to_le_bytes()[..],
        &[0; 4],
        &hi.to_le_bytes(),
        &lo.to_le_bytes(),
        &[u8::from(token.is_some())],
        &[0; 7],
    ]
    .concat();
    rec(25, &payload)
}

fn group_meta(token: (u64, u64), title: &str, color: u32) -> Vec<u8> {
    let text: Vec<u8> = title.encode_utf16().flat_map(u16::to_le_bytes).collect();
    let mut body = [token.0.to_le_bytes(), token.1.to_le_bytes()].concat();
    body.extend((title.encode_utf16().count() as i32).to_le_bytes());
    body.extend(&text);
    body.extend(vec![0u8; (4 - text.len() % 4) % 4]);
    // color, collapsed, has saved guid
    body.extend([color.to_le_bytes(), 0i32.to_le_bytes(), 0i32.to_le_bytes()].concat());
    rec(27, &[&(body.len() as u32).to_le_bytes()[..], &body].concat())
}

fn session() -> Vec<u8> {
    snss(
        &[
            tab_window(1, 10),
            tab_window(1, 11),
            tab_window(1, 12),
            tab_window(2, 20),
            group_meta(G1, "Shopping", 3),
            tab_group(10, Some(G1)),
            tab_group(11, Some(G1)),
            group_meta(G2, "Videos", 5),
            tab_group(20, Some(G2)),
            pinned(10),
            tab_closed(12),
        ],
        3,
    )
}

fn counts(s: &Value) -> (i64, i64, i64) {
    let n = |k: &str| match s.get(k) {
        Some(n @ Value::Int(_)) => n.as_int().unwrap_or(-1),
        _ => -1,
    };
    (n("windows"), n("tabs"), n("pinned"))
}

#[test]
fn test_counts_live_windows_tabs_pins_and_groups() {
    let s = pc::session_summary(&session());
    assert_eq!(counts(&s), (2, 3, 1));
    assert_eq!(
        s.get("groups").unwrap(),
        &json(r#"[{"title": "Shopping", "color": 3, "tabs": 2}, {"title": "Videos", "color": 5, "tabs": 1}]"#)
    );
}

#[test]
fn test_closed_window_takes_its_tabs() {
    let s = pc::session_summary(&snss(&[tab_window(1, 10), tab_window(2, 20), window_closed(2)], 3));
    assert_eq!((counts(&s).0, counts(&s).1), (1, 1));
}

#[test]
fn test_tab_leaving_a_group() {
    let records = [
        tab_window(1, 10),
        group_meta(G1, "A", 1),
        tab_group(10, Some(G1)),
        tab_group(10, None),
    ];
    assert_eq!(
        pc::session_summary(&snss(&records, 3)).get("groups").unwrap(),
        &json("[]")
    );
}

#[test]
fn test_encrypted_or_foreign_files_are_reported_not_parsed() {
    assert_eq!(
        pc::session_summary(&snss(&[tab_window(1, 1)], 5)),
        json(r#"{"encrypted": true}"#)
    );
    assert_eq!(pc::session_summary(b"not a session"), json(r#"{"unreadable": true}"#));
}

/// The test's User Data folder, as setUp makes it.
struct Profile {
    tmp: Temp,
    ud: PathBuf,
}

fn database(path: &Path, sql: &str) {
    let db = Connection::open(path, false).unwrap();
    db.execute(sql).unwrap();
}

impl Profile {
    fn new(name: &str) -> Profile {
        let tmp = Temp::new(&format!("profile-{name}"));
        let ud = tmp.path().join("User Data");
        let prof = ud.join("Default");
        fs::create_dir_all(prof.join("Sessions")).unwrap();
        fs::create_dir_all(prof.join("Network")).unwrap();
        let local_state = format!(
            r#"{{"os_crypt": {{"encrypted_key": "{SECRET_KEY}"}}, "profile": {{"info_cache": {{"Default": {{"name": "Person 1"}}}}}}}}"#
        );
        fs::write(ud.join("Local State"), local_state).unwrap();
        fs::write(
            prof.join("Bookmarks"),
            r#"{"roots": {"bookmark_bar": {"type": "folder", "children": [{"type": "url", "url": "https://a.example/"},
                {"type": "folder", "children": [{"type": "url", "url": "https://b.example/"}]}]},
                "other": {"type": "folder", "children": [{"type": "url", "url": "https://c.example/"}]}}}"#,
        )
        .unwrap();
        database(
            &prof.join("Login Data"),
            "CREATE TABLE logins (origin_url TEXT, password_value BLOB);\
             INSERT INTO logins VALUES ('https://a/', X'7631307878'), ('https://a/', X'7631307878'), \
             ('https://a/', X'7631307878');",
        );
        database(
            &prof.join("Network").join("Cookies"),
            "CREATE TABLE cookies (host_key TEXT, encrypted_value BLOB);\
             INSERT INTO cookies VALUES ('a', X'763130616263'), ('b', X'763130646566'), ('c', X'');\
             INSERT INTO cookies VALUES ('d', 'plain');",
        );
        fs::write(
            prof.join("Secure Preferences"),
            r#"{"session": {"restore_on_startup": 1}, "extensions": {"settings": {"aaaa": {"disable_reasons": []},
                "bbbb": {"disable_reasons": [1]}}}}"#,
        )
        .unwrap();
        fs::write(
            prof.join("Preferences"),
            r#"{"extensions": {"settings": {"cccc": {}}}}"#,
        )
        .unwrap();
        fs::write(prof.join("Sessions").join("Session_100"), snss(&[tab_window(1, 1)], 3)).unwrap();
        fs::write(prof.join("Sessions").join("Session_200"), session()).unwrap();
        Profile { tmp, ud }
    }

    fn snapshot(&self) -> Value {
        pc::snapshot(&self.ud).unwrap()
    }

    fn set_startup(&self, value: Option<i64>, place: &str) {
        let path = self.ud.join("Default").join(place);
        let mut prefs = loads(&fs::read_to_string(&path).unwrap()).unwrap();
        prefs.remove("session");
        if let Some(value) = value {
            prefs.set("session", crate::dict! {"restore_on_startup" => value});
        }
        fs::write(&path, dumps(&prefs, Style::default())).unwrap();
    }

    fn restores(&self) -> Value {
        self.snapshot()
            .get("profiles")
            .unwrap()
            .get("Default")
            .unwrap()
            .get("restores_session")
            .unwrap()
            .clone()
    }
}

/// The value at `keys` in `v`, to change it.
fn at<'a>(v: &'a mut Value, keys: &[&str]) -> &'a mut Value {
    keys.iter().fold(v, |v, k| v.get_mut(k).unwrap())
}

fn default(v: &mut Value) -> &mut Value {
    at(v, &["profiles", "Default"])
}

fn set(v: &mut Value, key: &str, value: Value) {
    v.set(key, value);
}

fn compare(before: &Value, after: &Value) -> Vec<String> {
    pc::compare(before, after).unwrap()
}

fn none() -> Vec<String> {
    Vec::new()
}

#[test]
fn test_snapshot_counts_without_secrets() {
    let p = Profile::new("counts");
    let snap = p.snapshot();
    let d = snap.get("profiles").unwrap().get("Default").unwrap();
    assert_eq!(d.get("bookmarks").unwrap(), &Value::int(3));
    assert_eq!(d.get("passwords").unwrap(), &Value::int(3));
    assert_eq!(
        d.get("cookies").unwrap(),
        &json(r#"{"total": 4, "expired": 0, "v10": 2, "empty": 1, "other": 1}"#)
    );
    assert_eq!(d.get("extensions_enabled").unwrap(), &json(r#"["aaaa", "cccc"]"#));
    assert_eq!(d.get("session").unwrap().get("tabs").unwrap(), &Value::int(3)); // the newest Session_ file
    assert_eq!(
        snap.get("os_crypt").unwrap(),
        &json(r#"{"dpapi_key": true, "app_bound_key": false}"#)
    );
    let text = dumps(&snap, Style::default());
    assert!(!text.contains(SECRET_KEY));
    assert!(!text.contains("a.example"));
    // the cookies' kinds in the order they came, as Python's dict kept them
    assert!(dumps(d.get("cookies").unwrap(), Style::default()).starts_with(r#"{"total": 4, "expired": 0, "v10": 2,"#));
}

#[test]
fn test_compare_identical_is_clean() {
    let p = Profile::new("identical");
    let snap = p.snapshot();
    assert_eq!(compare(&snap, &loads(&dumps(&snap, Style::default())).unwrap()), none());
}

#[test]
fn test_compare_flags_every_kind_of_loss() {
    let p = Profile::new("loss");
    let before = p.snapshot();
    let mut after = before.clone();
    let d = default(&mut after);
    set(d, "passwords", Value::int(2));
    set(d, "bookmarks", Value::int(2));
    set(d, "extensions_enabled", json(r#"["aaaa"]"#));
    let groups = at(d, &["session", "groups"]);
    if let Value::List(items) = groups {
        items.truncate(1);
    }
    set(d, "cookies", json(r#"{"total": 1, "v20": 1}"#));
    set(at(&mut after, &["os_crypt"]), "app_bound_key", Value::Bool(true));
    let problems = compare(&before, &after).join("\n");
    for word in ["passwords", "bookmarks", "cccc", "Videos", "cookies", "app-bound"] {
        assert!(problems.contains(word), "{word}: {problems}");
    }
}

#[test]
fn test_cookies_that_had_expired_may_go() {
    // a copy of an older backup: cookies whose time ran out since are deleted at the next start
    let p = Profile::new("expired");
    let now = ((crate::py::now() + pc::CHROMIUM_EPOCH_OFFSET_S as f64) * 1_000_000.0) as i64;
    let day = 86_400_000_000i64;
    let mut rows: Vec<String> = (0..90)
        .map(|i| format!("('k{i}', X'76313078', 1, {})", now + day))
        .collect();
    rows.extend((0..10).map(|i| format!("('e{i}', X'76313078', 1, {})", now - day))); // expired
    rows.push("('s', X'76313078', 0, 0)".to_string()); // a session cookie: no expiry
    database(
        &p.ud.join("Default").join("Network").join("Cookies"),
        &format!(
            "DROP TABLE cookies; CREATE TABLE cookies (host_key TEXT, encrypted_value BLOB, has_expires INTEGER, \
             expires_utc INTEGER); INSERT INTO cookies VALUES {};",
            rows.join(", ")
        ),
    );
    let before = p.snapshot();
    let cookies = before
        .get("profiles")
        .unwrap()
        .get("Default")
        .unwrap()
        .get("cookies")
        .unwrap();
    assert_eq!(
        (cookies.get("total").unwrap(), cookies.get("expired").unwrap()),
        (&Value::int(101), &Value::int(10))
    );
    let mut after = before.clone();
    set(
        default(&mut after),
        "cookies",
        json(r#"{"total": 91, "expired": 0, "v10": 91}"#),
    ); // the expired went
    let about_cookies = |after: &Value| -> Vec<String> {
        compare(&before, after)
            .into_iter()
            .filter(|p| p.contains("cookies"))
            .collect()
    };
    assert_eq!(about_cookies(&after), none());
    set(
        default(&mut after),
        "cookies",
        json(r#"{"total": 85, "expired": 0, "v10": 85}"#),
    ); // and six more
    let found = about_cookies(&after);
    assert_eq!(found.len(), 1);
    assert!(found[0].contains("10 had expired"));
    assert_eq!(
        found[0],
        "Default: cookies 101 -> 85 (more than normal expiry; 10 had expired)"
    );
}

#[test]
fn test_snapshot_records_whether_the_profile_continues_where_it_left_off() {
    let p = Profile::new("restores");
    assert_eq!(p.restores(), Value::Bool(true)); // 1: the last session
    for (value, expected) in [(Some(6), true), (Some(5), false), (Some(4), false), (None, false)] {
        p.set_startup(value, "Secure Preferences");
        let got = p.restores();
        assert!(matches!(got, Value::Bool(b) if b == expected), "{value:?}");
    }
    p.set_startup(Some(1), "Preferences"); // where other systems keep it
    assert!(matches!(p.restores(), Value::Bool(true)));
    p.set_startup(Some(5), "Secure Preferences"); // the protected file wins
    assert!(matches!(p.restores(), Value::Bool(false)));
    fs::write(p.ud.join("Default").join("Preferences"), "not json").unwrap();
    assert!(p.restores().is_null());
}

fn one_tab() -> Value {
    json(r#"{"windows": 1, "tabs": 1, "pinned": 0, "groups": []}"#)
}

#[test]
fn test_tabs_are_not_compared_when_a_start_opens_a_new_tab_page() {
    let p = Profile::new("no-restore");
    p.set_startup(Some(5), "Secure Preferences");
    let before = p.snapshot();
    let mut after = before.clone();
    set(default(&mut after), "session", one_tab());
    assert_eq!(compare(&before, &after), none());
    let notes = pc::notes(&before).unwrap();
    assert_eq!(notes.len(), 1);
    assert!(notes[0].contains("Default"));
    assert!(notes[0].contains("not compared"));
    set(default(&mut after), "bookmarks", Value::int(0)); // every other loss still counts
    assert_eq!(compare(&before, &after), ["Default: bookmarks 3 -> 0"]);
}

#[test]
fn test_no_note_about_tabs_for_a_profile_that_had_none() {
    let p = Profile::new("no-tabs");
    p.set_startup(Some(5), "Secure Preferences");
    let mut before = p.snapshot();
    set(
        default(&mut before),
        "session",
        json(r#"{"windows": 0, "tabs": 0, "pinned": 0, "groups": []}"#),
    );
    assert_eq!(pc::notes(&before).unwrap(), none());
}

#[test]
fn test_tabs_are_compared_when_the_profile_continues_where_it_left_off() {
    let p = Profile::new("restore");
    let before = p.snapshot();
    let mut after = before.clone();
    set(default(&mut after), "session", one_tab());
    assert!(compare(&before, &after)
        .iter()
        .any(|line| line.contains("open tabs 3 -> 1")));
    assert_eq!(pc::notes(&before).unwrap(), none());
}

#[test]
fn test_a_snapshot_from_an_older_tool_compares_tabs_as_before() {
    let p = Profile::new("older-tool");
    let mut before = p.snapshot();
    default(&mut before).remove("restores_session");
    let mut after = before.clone();
    set(default(&mut after), "session", one_tab());
    assert!(compare(&before, &after)
        .iter()
        .any(|line| line.contains("open tabs 3 -> 1")));
    assert_eq!(pc::notes(&before).unwrap(), none());
}

#[test]
fn test_missing_profile_is_a_problem() {
    let p = Profile::new("missing");
    let before = p.snapshot();
    let mut after = before.clone();
    set(&mut after, "profiles", json("{}"));
    assert!(compare(&before, &after).iter().any(|p| p.contains("Default")));
}

#[test]
fn test_snapshot_refuses_a_folder_that_is_not_user_data() {
    let p = Profile::new("not-user-data");
    // the parent folder, not "User Data"
    assert!(matches!(pc::snapshot(p.tmp.path()), Err(pc::Failure::Refused(_))));
    fs::write(p.ud.join("Local State"), "{}").unwrap();
    let refused = pc::snapshot(&p.ud);
    // no profile listed
    let Err(pc::Failure::Refused(text)) = refused else {
        panic!("{refused:?}")
    };
    assert_eq!(
        text,
        format!("{}: no profile folders listed in 'Local State'", p.ud.display())
    );
}

#[test]
fn test_snapshot_refuses_a_running_browser() {
    let p = Profile::new("running");
    fs::write(p.ud.join("lockfile"), b"").unwrap();
    let refused = pc::snapshot(&p.ud);
    let Err(pc::Failure::Refused(text)) = refused else {
        panic!("{refused:?}")
    };
    assert!(text.contains("running"));
}

#[test]
fn test_unreadable_database_is_recorded_not_counted_as_zero() {
    let p = Profile::new("unreadable-db");
    let before = p.snapshot();
    fs::write(p.ud.join("Default").join("Login Data"), b"this is not a database").unwrap();
    let after = p.snapshot();
    assert!(after
        .get("profiles")
        .unwrap()
        .get("Default")
        .unwrap()
        .get("passwords")
        .unwrap()
        .is_null());
    assert!(compare(&before, &after)
        .iter()
        .any(|p| p.contains("passwords") && p.contains("unreadable")));
    assert!(!compare(&after, &before).is_empty()); // unreadable before hides losses: a problem too
}

#[test]
fn test_unreadable_session_before_is_a_problem() {
    let p = Profile::new("unreadable-session");
    let mut before = p.snapshot();
    let after = before.clone();
    set(default(&mut before), "session", json(r#"{"unreadable": true}"#));
    assert!(compare(&before, &after).iter().any(|p| p.contains("session")));
}

#[test]
fn test_duplicate_groups_are_counted() {
    let p = Profile::new("duplicate-groups");
    let mut before = p.snapshot();
    let after = before.clone();
    let groups = at(&mut before, &["profiles", "Default", "session", "groups"]);
    let Value::List(items) = groups else { panic!() };
    let first = items[0].clone();
    items.push(first.clone()); // two identical groups
    let title = first.get("title").unwrap().py_str();
    assert!(compare(&before, &after).iter().any(|p| p.contains(&title)));
}

#[test]
fn test_a_group_that_gained_a_tab_lost_nothing() {
    // after days of use (-Verify of the daily update) the person may have added tabs to a group
    let p = Profile::new("gained");
    let before = p.snapshot();
    let mut after = before.clone();
    let session = at(&mut after, &["profiles", "Default", "session"]);
    let Value::List(groups) = at(session, &["groups"]) else {
        panic!()
    };
    let tabs = num(groups[0].get("tabs").unwrap()).unwrap().f64() as i64;
    set(&mut groups[0], "tabs", Value::int(tabs + 1));
    set(session, "tabs", Value::int(4));
    assert_eq!(compare(&before, &after), none());
}

#[test]
fn test_a_group_with_fewer_tabs_or_another_colour_is_a_problem() {
    let p = Profile::new("fewer");
    let before = p.snapshot();
    let group = |snap: &mut Value| -> Value {
        let Value::List(groups) = at(snap, &["profiles", "Default", "session", "groups"]) else {
            panic!()
        };
        groups[0].clone()
    };
    let g = group(&mut before.clone());
    let (title, tabs, color) = (
        g.get("title").unwrap().py_str(),
        num(g.get("tabs").unwrap()).unwrap().f64() as i64,
        num(g.get("color").unwrap()).unwrap().f64() as i64,
    );
    let mut fewer = before.clone();
    let Value::List(groups) = at(&mut fewer, &["profiles", "Default", "session", "groups"]) else {
        panic!()
    };
    set(&mut groups[0], "tabs", Value::int(tabs - 1));
    assert!(compare(&before, &fewer)
        .iter()
        .any(|p| p.contains("fewer tabs") && p.contains(&title)));
    let mut recoloured = before.clone();
    let Value::List(groups) = at(&mut recoloured, &["profiles", "Default", "session", "groups"]) else {
        panic!()
    };
    set(&mut groups[0], "color", Value::int(color + 1));
    let found = compare(&before, &recoloured);
    assert!(found.iter().any(|p| p.contains("missing") && p.contains(&title)));
    assert!(found.contains(&"Default: tab group 'Shopping' (colour 3, 2 tabs) missing".to_string()));
}

#[test]
fn test_stale_session_of_an_active_profile_is_a_problem() {
    let p = Profile::new("stale");
    let mut before = p.snapshot();
    let same = before.clone();
    set(&mut before, "last_active_profiles", json(r#"["Default"]"#));
    let problems = compare(&before, &same);
    assert!(problems.iter().any(|p| p.contains("did not write")), "{problems:?}");
    assert_eq!(
        problems[0],
        "Default: the new version did not write a session (same file Session_200), so this compares the old \
         session with itself"
    );
    set(&mut before, "last_active_profiles", json("[]"));
    assert_eq!(compare(&before, &same), none());
}

#[test]
fn test_cli_snapshot_and_compare() {
    let p = Profile::new("cli");
    let (out1, out2) = (p.tmp.path().join("before.json"), p.tmp.path().join("after.json"));
    let ud = p.ud.display().to_string();
    let (code, printed, _) = run_cli(pc::cli, &["snapshot", &ud, "--out", &out1.display().to_string()]);
    assert_eq!(code, 0);
    assert_eq!(
        printed,
        "Default: 2 windows, 3 tabs, 2 groups; 3 bookmarks, 3 passwords, 4 cookies, 2 extensions enabled\n"
    );
    assert_eq!(
        run_cli(pc::cli, &["snapshot", &ud, "--out", &out2.display().to_string()]).0,
        0
    );
    let compared = run_cli(
        pc::cli,
        &["compare", &out1.display().to_string(), &out2.display().to_string()],
    );
    assert_eq!(
        (compared.0, compared.1.as_str()),
        (0, "profile check: 1:1 on every checked item\n")
    );
    // the file as Python wrote it: two spaces a level, text not escaped, line ends of the system
    let written = fs::read_to_string(&out2).unwrap();
    assert!(written.starts_with(if cfg!(windows) {
        "{\r\n  \"os_crypt\": {\r\n"
    } else {
        "{\n  \"os_crypt\": {\n"
    }));
    let mut data = loads(&crate::py::universal_newlines(&written)).unwrap();
    set(default(&mut data), "passwords", Value::int(0));
    fs::write(&out2, dumps(&data, Style::default())).unwrap();
    let compared = run_cli(
        pc::cli,
        &["compare", &out1.display().to_string(), &out2.display().to_string()],
    );
    assert_eq!(compared.0, 1);
    assert_eq!(compared.1, "Default: passwords 3 -> 0\nprofile check: 1 problem(s)\n");
    // a refused snapshot says why, on stdout, with status 1
    let refused = run_cli(
        pc::cli,
        &["snapshot", &p.tmp.path().display().to_string(), "--out", "x.json"],
    );
    assert_eq!(refused.0, 1);
    assert!(refused.1.starts_with("profile check: ") && refused.1.contains("no readable 'Local State'"));
}

/// `settings.update(...)` of what a profile holds, as Python 3.12's dict.update took it (its answers recorded).
#[test]
fn test_the_settings_are_merged_as_python_merged_them() {
    let merged = |given: &str| {
        let mut settings = vec![(Value::from("a"), Value::Map(Default::default()))];
        let given = json(given);
        pc::update(&mut settings, &given).map(|()| settings).map_err(|e| e.0)
    };
    let pairs = |items: &[(Value, Value)]| Ok(items.to_vec());
    let empty = || Value::Map(Default::default());
    assert_eq!(
        merged(r#"[["b", {}]]"#),
        pairs(&[("a".into(), empty()), ("b".into(), empty())])
    );
    assert_eq!(merged(r#"["ab"]"#), pairs(&[("a".into(), "b".into())]));
    assert_eq!(
        merged(r#"["xyz"]"#),
        Err("ValueError: dictionary update sequence element #0 has length 3; 2 is required".into())
    );
    assert_eq!(
        merged("[5]"),
        Err("TypeError: cannot convert dictionary update sequence element #0 to a sequence".into())
    );
    assert_eq!(
        merged("[null]"),
        Err("TypeError: cannot convert dictionary update sequence element #0 to a sequence".into())
    );
    assert_eq!(merged("[[[1], {}]]"), Err("TypeError: unhashable type: 'list'".into()));
    assert_eq!(
        merged(r#"[{"k": 1, "j": 2}]"#),
        pairs(&[("a".into(), empty()), ("k".into(), "j".into())])
    );
    assert_eq!(
        merged(r#""ab""#),
        Err("ValueError: dictionary update sequence element #0 has length 1; 2 is required".into())
    );
    assert_eq!(merged(r#""""#), pairs(&[("a".into(), empty())]));
    assert_eq!(merged("5"), Err("TypeError: 'int' object is not iterable".into()));
    assert_eq!(
        merged("null"),
        Err("TypeError: 'NoneType' object is not iterable".into())
    );
    // True and 1 are one key, the first one kept
    assert_eq!(
        merged(r#"[[true, {}], [1, {"state": 0}]]"#),
        pairs(&[("a".into(), empty()), (Value::Bool(true), json(r#"{"state": 0}"#))])
    );
}
