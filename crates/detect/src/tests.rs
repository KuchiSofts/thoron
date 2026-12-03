// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! Finding the browsers of the Chromium family and their profiles (ROADMAP P3.13).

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

fn user_data(root: &Path, rel: &str, profiles: &[(&str, &str)], running: bool) -> PathBuf {
    let mut folder = root.to_path_buf();
    folder.extend(rel.split('/'));
    fs::create_dir_all(&folder).unwrap();
    let cache: serde_json::Map<String, Value> = profiles
        .iter()
        .map(|(name, shown)| (name.to_string(), serde_json::json!({ "name": shown })))
        .collect();
    fs::write(
        folder.join("Local State"),
        serde_json::json!({ "profile": { "info_cache": cache } }).to_string(),
    )
    .unwrap();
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

const STAGE_BROWSERS: [&str; 6] = ["Brave", "Chrome", "Edge", "Opera", "Thorium", "Vivaldi"];

#[test]
fn every_browser_of_the_stage_is_found() {
    let s = stage();
    let found = run(&s.env);
    assert_eq!(names(&found), STAGE_BROWSERS);
    let found = by_name(&found);
    let shown: Vec<&str> = found["Thorium"].profiles.iter().map(|p| p.name.as_str()).collect();
    assert_eq!(shown, ["Person 1", "Work"]);
    assert_eq!(
        found["Opera"].profiles,
        vec![Profile {
            folder: ".".into(),
            name: "Default".into()
        }]
    );
}

#[test]
fn a_running_browser_is_said_to_run() {
    let s = stage();
    let found = by_name(&run(&s.env));
    assert!(found["Chrome"].running);
    assert!(!found["Thorium"].running);
}

#[test]
fn a_profile_without_its_folder_or_with_a_strange_name_is_left_out() {
    let s = stage();
    let folder = s.root.join("Local").join("Thorium").join("User Data");
    let mut state: Value = serde_json::from_str(&fs::read_to_string(folder.join("Local State")).unwrap()).unwrap();
    let cache = state["profile"]["info_cache"].as_object_mut().unwrap();
    cache.insert("Profile 9".into(), serde_json::json!({ "name": "gone" }));
    cache.insert("../../x".into(), serde_json::json!({ "name": "escape" }));
    fs::write(folder.join("Local State"), state.to_string()).unwrap();
    let folders: Vec<String> = profiles_of(&folder, false).into_iter().map(|p| p.folder).collect();
    assert_eq!(folders, ["Default", "Profile 1"]);
}

#[test]
fn only_the_current_user_s_folders_are_looked_at() {
    let s = stage();
    assert!(run(&HashMap::new()).is_empty());
    let nothing = HashMap::from([("LOCALAPPDATA".to_string(), s.root.join("nothing").into_os_string())]);
    assert!(run(&nothing).is_empty());
}

#[test]
fn another_user_s_and_system_wide_folders_are_never_looked_at() {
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
    let shown: Vec<&str> = found
        .iter()
        .flat_map(|b| b.profiles.iter().map(|p| p.name.as_str()))
        .collect();
    for theirs in ["Theirs", "Theirs too", "Shared"] {
        assert!(!shown.contains(&theirs));
    }
}

#[test]
fn a_broken_local_state_gives_no_profile() {
    let s = stage();
    let folder = s.root.join("Local").join("Vivaldi").join("User Data");
    fs::write(folder.join("Local State"), "not json").unwrap();
    assert!(profiles_of(&folder, false).is_empty());
}

#[test]
fn a_crafted_local_state_gives_no_profile_and_no_error() {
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
fn a_local_state_larger_than_it_can_be_is_not_read() {
    let s = stage();
    let folder = s.root.join("Local").join("Thorium").join("User Data");
    assert!(profiles_of_limited(&folder, false, 10).is_empty());
    assert_eq!(profiles_of(&folder, false).len(), 2);
}

#[test]
fn the_json_keeps_the_order_and_the_person_s_names_as_they_are() {
    let found = vec![Browser {
        browser: "Chrome".into(),
        folder: PathBuf::from("C:\\Users\\x\\AppData\\Local\\Google\\Chrome\\User Data"), // privacy-check: allow
        running: true,
        profiles: vec![Profile {
            folder: "Default".into(),
            name: "Café \"work\"".into(),
        }],
    }];
    let text = to_json(&found);
    let parsed: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(parsed[0]["profiles"][0]["name"], "Café \"work\"");
    let keys: Vec<usize> = ["\"browser\"", "\"folder\"", "\"running\"", "\"profiles\""]
        .iter()
        .map(|k| text.find(k).unwrap())
        .collect();
    assert!(keys.windows(2).all(|w| w[0] < w[1]));
    assert!(text.contains("Café")); // not escaped to \u codes
    assert_eq!(to_json(&[]), "[]");
    assert!(to_text(&[]).contains("no browser of the Chromium family"));
    assert!(to_text(&found).starts_with("Chrome (running: close it before an import): 1 profile(s)\n  Default: Café"));
}

#[test]
fn a_profile_name_is_cut_at_100_characters_and_falls_back_to_the_folder() {
    let long = "é".repeat(150);
    assert_eq!(shown_name(Some(&Value::String(long)), "Default").chars().count(), 100);
    assert_eq!(
        shown_name(Some(&Value::String(String::new())), "Profile 2"),
        "Profile 2"
    );
    assert_eq!(shown_name(None, "Profile 2"), "Profile 2");
    assert_eq!(shown_name(Some(&serde_json::json!(7)), "P"), "7");
}
