// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The tests of `thoron-detect` (finding the browsers of the Chromium family and their profiles, ROADMAP P3.13):
//! the Python tool's tests, under the same names, and the ones for what the Rust program does itself.

use super::*;
use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};

struct Stage {
    root: PathBuf,
    env: HashMap<String, OsString>,
}

impl Drop for Stage {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

/// `{"profile": {"info_cache": {folder: {"name": shown}}}}`, as `json.dumps` writes it.
fn local_state(profiles: &[(&str, &str)]) -> String {
    let cache = profiles
        .iter()
        .map(|(name, shown)| (*name, Value::map([("name", Value::str(shown))])));
    let state = Value::map([("profile", Value::map([("info_cache", Value::map(cache))]))]);
    pyjson::dumps(&state, pyjson::Style::default())
}

fn user_data(root: &Path, rel: &str, profiles: &[(&str, &str)], running: bool) -> PathBuf {
    let mut folder = root.to_path_buf();
    folder.extend(rel.split('/'));
    fs::create_dir_all(&folder).unwrap();
    fs::write(folder.join("Local State"), local_state(profiles)).unwrap();
    for (name, _) in profiles {
        fs::create_dir_all(folder.join(name)).unwrap();
        fs::write(folder.join(name).join("Preferences"), "{}").unwrap();
    }
    if running {
        fs::write(folder.join("lockfile"), "").unwrap();
    }
    folder
}

fn stage() -> Stage {
    static COUNT: AtomicUsize = AtomicUsize::new(0);
    let root = std::env::temp_dir().join(format!(
        "thoron-detect-{}-{}",
        std::process::id(),
        COUNT.fetch_add(1, Ordering::SeqCst)
    ));
    let _ = fs::remove_dir_all(&root);
    let (local, roaming) = (root.join("Local"), root.join("Roaming"));
    user_data(
        &local,
        "Thorium/User Data",
        &[("Default", "Person 1"), ("Profile 1", "Work")],
        false,
    );
    user_data(&local, "Google/Chrome/User Data", &[("Default", "Me")], true);
    user_data(&local, "Microsoft/Edge/User Data", &[("Default", "Profile 1")], false);
    user_data(
        &local,
        "BraveSoftware/Brave-Browser/User Data",
        &[("Default", "Brave")],
        false,
    );
    user_data(&local, "Vivaldi/User Data", &[("Default", "V")], false);
    let opera = roaming.join("Opera Software").join("Opera Stable");
    fs::create_dir_all(&opera).unwrap();
    fs::write(opera.join("Local State"), "{}").unwrap();
    fs::write(opera.join("Preferences"), "{}").unwrap();
    let env = HashMap::from([
        ("LOCALAPPDATA".to_string(), local.into_os_string()),
        ("APPDATA".to_string(), roaming.into_os_string()),
    ]);
    Stage { root, env }
}

fn run(env: &HashMap<String, OsString>) -> Vec<Browser> {
    detect(&|name| env.get(name).cloned())
}

fn by_name(found: &[Browser]) -> HashMap<String, Browser> {
    found.iter().map(|b| (b.browser.clone(), b.clone())).collect()
}

fn names(found: &[Browser]) -> Vec<String> {
    let mut names: Vec<String> = found.iter().map(|b| b.browser.clone()).collect();
    names.sort();
    names
}

fn shown(profiles: &[Profile]) -> Vec<String> {
    profiles.iter().map(|p| p.name.to_string_lossy()).collect()
}

const STAGE_BROWSERS: [&str; 6] = ["Brave", "Chrome", "Edge", "Opera", "Thorium", "Vivaldi"];

#[test]
fn test_every_browser_of_the_stage_is_found() {
    let s = stage();
    let found = run(&s.env);
    assert_eq!(names(&found), STAGE_BROWSERS);
    let found = by_name(&found);
    assert_eq!(shown(&found["Thorium"].profiles), ["Person 1", "Work"]);
    assert_eq!(
        found["Opera"].profiles,
        vec![Profile {
            folder: ".".into(),
            name: "Default".into()
        }]
    );
}

#[test]
fn test_a_running_browser_is_said_to_run() {
    let s = stage();
    let found = by_name(&run(&s.env));
    assert!(found["Chrome"].running);
    assert!(!found["Thorium"].running);
}

#[test]
fn test_a_profile_without_its_folder_or_with_a_strange_name_is_left_out() {
    let s = stage();
    let folder = s.root.join("Local").join("Thorium").join("User Data");
    let text = local_state(&[
        ("Default", "Person 1"),
        ("Profile 1", "Work"),
        ("Profile 9", "gone"),
        ("../../x", "escape"),
    ]);
    fs::write(folder.join("Local State"), text).unwrap();
    let folders: Vec<String> = profiles_of(&folder, false)
        .into_iter()
        .map(|p| p.folder.to_string_lossy())
        .collect();
    assert_eq!(folders, ["Default", "Profile 1"]);
}

#[test]
fn test_only_the_current_user_s_folders_are_looked_at() {
    let s = stage();
    assert!(run(&HashMap::new()).is_empty());
    let nothing = HashMap::from([("LOCALAPPDATA".to_string(), s.root.join("nothing").into_os_string())]);
    assert!(run(&nothing).is_empty());
}

#[test]
fn test_another_user_s_and_system_wide_folders_are_never_looked_at() {
    // threat model I9: only the current user's own profile locations
    let s = stage();
    let someone_else = s.root.join("Users").join("someone else");
    let theirs = someone_else.join("AppData").join("Local");
    user_data(&theirs, "Google/Chrome/User Data", &[("Default", "Theirs")], false);
    user_data(&theirs, "Chromium/User Data", &[("Default", "Theirs too")], false);
    let shared = s.root.join("ProgramData");
    user_data(&shared, "Chromium/User Data", &[("Default", "Shared")], false);
    let mut env = s.env.clone();
    for name in ["PROGRAMDATA", "ALLUSERSPROFILE", "PUBLIC", "PROGRAMFILES"] {
        env.insert(name.into(), shared.clone().into_os_string());
    }
    env.insert("SYSTEMDRIVE".into(), s.root.clone().into_os_string());
    env.insert("USERPROFILE".into(), someone_else.clone().into_os_string());
    env.insert("HOMEPATH".into(), someone_else.into_os_string());
    let found = run(&env);
    assert_eq!(names(&found), STAGE_BROWSERS);
    let own = [PathBuf::from(&s.env["LOCALAPPDATA"]), PathBuf::from(&s.env["APPDATA"])];
    for b in &found {
        assert!(
            own.iter().any(|base| b.folder.starts_with(base)),
            "{}",
            b.folder.display()
        );
    }
    let all: Vec<String> = found.iter().flat_map(|b| shown(&b.profiles)).collect();
    for theirs in ["Theirs", "Theirs too", "Shared"] {
        assert!(!all.iter().any(|name| name == theirs));
    }
}

#[test]
fn test_a_broken_local_state_gives_no_profile() {
    let s = stage();
    let folder = s.root.join("Local").join("Vivaldi").join("User Data");
    fs::write(folder.join("Local State"), "not json").unwrap();
    assert!(profiles_of(&folder, false).is_empty());
}

#[test]
fn test_a_crafted_local_state_gives_no_profile_and_no_error() {
    // threat model I3: another browser's file may hold anything
    let s = stage();
    let folder = s.root.join("Local").join("Vivaldi").join("User Data");
    let deep = "[".repeat(200_000);
    for text in [
        deep.as_str(),
        r#"{"profile": []}"#,
        r#"{"profile": {"info_cache": []}}"#,
        r#"{"profile": {"info_cache": 5}}"#,
        r#"{"profile": null}"#,
        "[]",
        r#""text""#,
    ] {
        fs::write(folder.join("Local State"), text).unwrap();
        assert!(
            profiles_of(&folder, false).is_empty(),
            "{}",
            &text[..text.len().min(40)]
        );
    }
    // the other browsers are found as before
    let found = by_name(&run(&s.env));
    assert!(found["Vivaldi"].profiles.is_empty());
    assert_eq!(found["Thorium"].profiles.len(), 2);
}

#[test]
fn test_a_local_state_larger_than_it_can_be_is_not_read() {
    let s = stage();
    let folder = s.root.join("Local").join("Thorium").join("User Data");
    assert!(profiles_of_limited(&folder, false, 10).is_empty());
    assert_eq!(profiles_of(&folder, false).len(), 2);
}

// --- what the Rust program does itself ---------------------------------------------------------------------

#[test]
fn the_json_keeps_the_order_and_the_person_s_names_as_they_are() {
    let found = vec![Browser {
        browser: "Chrome".into(),
        folder: PathBuf::from("C:\\Users\\x\\AppData\\Local\\Google\\Chrome\\User Data"), // privacy-check: allow
        running: true,
        profiles: vec![Profile {
            folder: "Default".into(),
            name: "Caf\u{e9} \"work\"".into(),
        }],
    }];
    let text = String::from_utf8(to_json(&found)).unwrap();
    let parsed = pyjson::loads(&text).unwrap();
    let profile = &parsed.as_list().unwrap()[0].get("profiles").unwrap().as_list().unwrap()[0];
    assert_eq!(profile.get("name"), Some(&Value::str("Caf\u{e9} \"work\"")));
    let keys: Vec<usize> = ["\"browser\"", "\"folder\"", "\"running\"", "\"profiles\""]
        .iter()
        .map(|k| text.find(k).unwrap())
        .collect();
    assert!(keys.windows(2).all(|w| w[0] < w[1]));
    assert!(text.contains("Caf\u{e9}")); // not escaped to \u codes
    assert_eq!(to_json(&[]), b"[]");
    assert_eq!(
        to_text(&[]),
        b"no browser of the Chromium family was found for this user\n"
    );
    assert!(String::from_utf8(to_text(&found))
        .unwrap()
        .starts_with("Chrome (running: close it before an import): 1 profile(s)\n  Default: Caf\u{e9}"));
}

#[test]
fn a_profile_name_is_python_s_str_of_it_cut_at_100_characters() {
    let folder = Text::from("Profile 2");
    let name = |json: &str| shown_name(Some(&pyjson::loads(json).unwrap()), &folder).to_string_lossy();
    assert_eq!(name(&format!("\"{}\"", "\u{e9}".repeat(150))).chars().count(), 100);
    // nothing that counts as true: the folder's name
    for falsy in ["\"\"", "0", "0.0", "false", "null", "[]", "{}"] {
        assert_eq!(name(falsy), "Profile 2", "{falsy}");
    }
    assert_eq!(shown_name(None, &folder).to_string_lossy(), "Profile 2");
    // str() of what it holds otherwise, as Python writes it
    assert_eq!(name("7"), "7");
    assert_eq!(name("1.5e300"), "1.5e+300");
    assert_eq!(name("1e400"), "inf");
    assert_eq!(name("NaN"), "nan");
    assert_eq!(name("123456789012345678901234567890"), "123456789012345678901234567890");
    assert_eq!(name("true"), "True");
    assert_eq!(name(r#"["a", 1, null]"#), "['a', 1, None]");
    assert_eq!(name(r#"{"a": "b"}"#), "{'a': 'b'}");
}

#[test]
fn a_lone_surrogate_is_printed_as_python_printed_it() {
    // print() with errors="replace" in UTF-8: a lone surrogate is "?"
    let found = vec![Browser {
        browser: "Edge".into(),
        folder: PathBuf::from("E"),
        running: false,
        profiles: vec![Profile {
            folder: "Default".into(),
            name: shown_name(Some(&pyjson::loads(r#""a\ud800b""#).unwrap()), &Text::from("Default")),
        }],
    }];
    assert_eq!(to_text(&found), b"Edge: 1 profile(s)\n  Default: a?b\n");
    let json = String::from_utf8(to_json(&found)).unwrap();
    assert!(json.contains("\"name\": \"a?b\""), "{json}");
}

#[test]
fn the_folders_are_written_as_pathlib_writes_them() {
    let sep = thoron_common::paths::SEP;
    let want = |parts: &[&str]| PathBuf::from(parts.join(&sep.to_string()));
    assert_eq!(
        folder_of("root", "Thorium/User Data"),
        want(&["root", "Thorium", "User Data"])
    );
    assert_eq!(
        folder_of("root/", "Thorium/User Data"),
        want(&["root", "Thorium", "User Data"])
    );
    assert_eq!(folder_of(".", "Thorium/User Data"), want(&["Thorium", "User Data"]));
    if cfg!(windows) {
        assert_eq!(folder_of(r"C:\x\\y\", "A/B"), PathBuf::from(r"C:\x\y\A\B"));
        assert_eq!(folder_of("C:/x", "A/B"), PathBuf::from(r"C:\x\A\B"));
        assert_eq!(folder_of(r"C:\", "A/B"), PathBuf::from(r"C:\A\B"));
        assert_eq!(folder_of("C:", "A/B"), PathBuf::from(r"C:A\B"));
    }
}
