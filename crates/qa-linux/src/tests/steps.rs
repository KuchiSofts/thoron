// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! What the checks' results mean: the Python tests of thoron-qa-linux's `linux-arm64-smoke-check`,
//! `linux-sse4-smoke-check`, `linux-per-user-install-check`, `linux-dark-mode-check`, `linux-keyring-check`,
//! `linux-settings-import-check`, `linux-portable-check`, `linux-portable-lock-check`, `linux-portable-update` and
//! `widevine-check`, under the same names.

use thoron_common::pyjson::{json, Value};

use super::{failed_names, failing, reader, Temp, SANDBOX};
use crate::machine::{issues, Steps};

fn files(pairs: &[(&'static str, &str)]) -> Vec<(&'static str, String)> {
    pairs.iter().map(|(n, t)| (*n, t.to_string())).collect()
}

fn with(good: &[(&'static str, &str)], changes: &[(&'static str, &str)]) -> Vec<(&'static str, String)> {
    let mut all = files(good);
    all.extend(files(changes));
    all
}

mod arm64 {
    use super::*;
    use crate::arm64::problems;

    const GOOD: [(&str, &str); 9] = [
        ("qemu_exit", "0"),
        ("install_exit", "0"),
        ("file.txt", "ELF 64-bit LSB pie executable, ARM aarch64"),
        ("version_exit", "0"),
        ("version.txt", "Thoron 158.0.8127.65"),
        ("dom-first.txt", "<p id=\"x\">arm64 smoke 42</p>"),
        ("dom-second.txt", "<p id=\"x\">arm64 smoke 42</p>"),
        ("first-exit", "0"),
        ("second-exit", "0"),
    ];

    fn found(changes: &[(&'static str, &str)]) -> Steps {
        problems(&reader(with(&GOOD, changes)))
    }

    #[test]
    fn test_a_good_run_has_none() {
        assert_eq!(failing(&found(&[])), Steps::new());
    }

    #[test]
    fn test_each_failure_lands_in_its_step() {
        for (step, change) in [
            ("install", ("install_exit", "100")),
            ("install", ("file.txt", "ELF x86-64")),
            ("version", ("version_exit", "133")),
            ("page", ("dom-second.txt", "")),
        ] {
            let got = found(&[change]);
            assert_eq!(failed_names(&got), [step], "{change:?}");
        }
    }
}

mod sse4 {
    use super::*;
    use crate::sse4::problems;

    const GOOD: [(&str, &str); 11] = [
        ("qemu_exit", "0"),
        ("sse4_exit", "0"),
        ("avx2_exit", "0"),
        ("version_exit", "0"),
        ("version.txt", "Thoron 158.0.8127.65"),
        ("dom-first.txt", "<p id=\"x\">sse4 smoke 42</p>"),
        ("dom-second.txt", "<p id=\"x\">sse4 smoke 42</p>"),
        ("first-exit", "0"),
        ("second-exit", "0"),
        ("dom-control.txt", ""),
        ("control-exit", "132"),
    ];

    fn found(changes: &[(&'static str, &str)]) -> Steps {
        problems(&reader(with(&GOOD, changes)))
    }

    #[test]
    fn test_a_good_run_has_none() {
        assert_eq!(failing(&found(&[])), Steps::new());
    }

    #[test]
    fn test_each_failure_lands_in_its_step() {
        for (step, change) in [
            ("install", ("sse4_exit", "100")),
            ("version", ("version_exit", "132")),
            ("page", ("dom-first.txt", "")),
            ("control", ("dom-control.txt", "<p>sse4 smoke 42</p>")),
        ] {
            let got = found(&[change]);
            assert_eq!(failed_names(&got), [step], "{change:?}");
        }
    }
}

mod per_user {
    use super::*;
    use crate::per_user::problems;

    const BEFORE: &str = "./.bashrc\n./.profile\n";

    fn good() -> Vec<(&'static str, String)> {
        let after = format!(
            "{BEFORE}./.config\n./.config/thoron-headless\n./.config/thoron-headless/Default\n./.local\n\
             ./.local/share\n./.local/share/pki\n./.local/share/pki/nssdb\n"
        );
        let mut all = files(&[
            ("deps_exit", "0"),
            ("install_exit", "0"),
            (
                "dest.txt",
                "Application\nREADME.txt\ninstall-for-this-user\nper-user\nthoron\nvariant\n",
            ),
            ("timer-enabled.txt", "enabled\n"),
            ("timers.txt", "... thoron-update.timer thoron-update.service"),
            ("service_exit", "0"),
            ("service_seconds", "1"),
            ("service-show.txt", "Result=success\nExecMainStatus=0\n"),
            ("profiles.txt", "/home/tester/.config/thoron-headless\n"),
            ("dest-after-start.txt", "Application\nthoron\n"),
            ("remove_exit", "0"),
            ("timers-after.txt", "0 timers listed."),
            ("before.txt", BEFORE),
        ]);
        all.push(("after.txt", after));
        all
    }

    fn found(changes: Vec<(&'static str, String)>) -> Steps {
        let mut all = good();
        all.extend(changes);
        problems(&reader(all))
    }

    #[test]
    fn test_a_good_run_has_none() {
        assert_eq!(failing(&found(Vec::new())), Steps::new());
    }

    #[test]
    fn test_each_failure_lands_in_its_step() {
        let good = reader(good());
        for (step, change) in [
            ("no admin", ("sudo-asked.txt", "sudo apparmor_parser -r x".to_string())),
            ("install", ("timer-enabled.txt", "disabled".to_string())),
            ("install", ("dest.txt", good("dest.txt") + "User Data\n")),
            (
                "timer run",
                ("service-show.txt", "Result=exit-code\nExecMainStatus=127\n".to_string()),
            ),
            (
                "profile",
                ("dest-after-start.txt", "Application\nUser Data\n".to_string()),
            ),
            ("removed", ("after.txt", good("after.txt") + "./.local/share/thoron\n")),
        ] {
            let got = found(vec![change.clone()]);
            assert_eq!(failed_names(&got), [step], "{change:?}");
        }
    }
}

mod dark_mode {
    use super::*;
    use crate::dark_mode::{problems, STEPS};

    fn found(dark_seen: Option<Value>) -> Value {
        let light = json!({"page": "light", "settings": "light"});
        let dark = json!({"page": "dark", "settings": "dark"});
        json!({"steps": {"starts light": {"want": "light", "seen": light},
                         "goes dark": {"want": "dark", "seen": dark_seen.unwrap_or(dark)},
                         "back light": {"want": "light", "seen": light}}})
    }

    #[test]
    fn test_a_browser_that_follows_the_style_passes() {
        assert_eq!(problems(&found(None)).unwrap(), Vec::<String>::new());
    }

    #[test]
    fn test_a_page_or_settings_that_stays_light_is_found() {
        assert_eq!(
            problems(&found(Some(json!({"page": "dark", "settings": "light"}))))
                .unwrap()
                .len(),
            1
        );
        assert_eq!(
            problems(&found(Some(json!({"page": "light", "settings": "light"}))))
                .unwrap()
                .len(),
            1
        );
    }

    #[test]
    fn test_a_missing_step_or_an_error_is_found() {
        let mut partial = found(None);
        partial["steps"].as_object_mut().unwrap().remove("back light");
        assert_eq!(problems(&partial).unwrap(), ["back light: not reached"]);
        assert_eq!(
            problems(&json!({"error": "no DevTools port", "steps": {}}))
                .unwrap()
                .len(),
            4
        );
    }

    #[test]
    fn test_the_steps_switch_both_ways() {
        let styles: Vec<&str> = STEPS.iter().map(|s| s.1).collect();
        assert_eq!(styles, ["default", "prefer-dark", "default"]);
    }

    #[test]
    fn test_the_issue_shows_what_was_seen_as_python_prints_it() {
        let got = problems(&found(Some(json!({"page": "dark", "settings": "light"})))).unwrap();
        assert_eq!(
            got,
            ["goes dark: wanted dark, the page and Settings saw {'page': 'dark', 'settings': 'light'}"]
        );
    }
}

mod keyring {
    use super::*;
    use crate::keyring::{problems, wallet_problems, FIRST, KDE_SCRIPT, KDE_SESSION, SECOND};

    const KEYRING: &str = "[/org/freedesktop/secrets/collection/login/1]
label = Chromium Safe Storage
secret = made-up
attribute.application = chromium
";

    fn good() -> Value {
        json!({
            "thorium_added": "added", "thorium_stored": ["v11"], "thorium_plain": false, "import_exit": 0,
            "imported_readable": {"https://example.org": FIRST.password},
            "thoron_added": "added",
            "after_restart": {"https://example.org": FIRST.password, "https://example.com": SECOND.password},
            "thoron_stored": ["v11", "v11"], "thoron_plain": false,
        })
    }

    fn changed(change: Value) -> Value {
        let mut found = good();
        for (k, v) in change.as_object().unwrap() {
            found[k] = v.clone();
        }
        found
    }

    fn chromium(text: &str) -> Vec<(&'static str, String)> {
        vec![("chromium", text.to_string())]
    }

    #[test]
    fn test_a_good_run_passes() {
        assert_eq!(
            failing(&problems(&good(), &chromium(KEYRING), None).unwrap()),
            Steps::new()
        );
    }

    #[test]
    fn test_each_failure_is_named_in_its_step() {
        for (step, change) in [
            ("thorium saves", json!({"thorium_stored": ["v10"]})),
            (
                "imported",
                json!({"imported_readable": {"https://example.org": "error: no"}}),
            ),
            (
                "thoron saves",
                json!({"after_restart": {"https://example.org": FIRST.password}}),
            ),
        ] {
            let got = problems(&changed(change), &chromium(KEYRING), None).unwrap();
            assert!(!issues(&got, step).is_empty(), "{step}");
        }
        let got = problems(&changed(json!({"thoron_plain": true})), &chromium(KEYRING), None).unwrap();
        assert!(!issues(&got, "thoron saves").is_empty());
    }

    #[test]
    fn test_the_key_is_one_entry_shared_by_both() {
        assert!(!issues(&problems(&good(), &chromium(""), None).unwrap(), "one key").is_empty());
        let doubled = format!("{KEYRING}{KEYRING}");
        assert!(!issues(&problems(&good(), &chromium(&doubled), None).unwrap(), "one key").is_empty());
        let own = KEYRING.replace("chromium", "thoron");
        let keyring = vec![("chromium", KEYRING.to_string()), ("thoron", own)];
        assert!(!issues(&problems(&good(), &keyring, None).unwrap(), "one key").is_empty());
    }

    const FOLDERS: &str = "(['Chromium Keys'],)\n";
    const KEYS: &str = "(['Chromium Safe Storage'],)\n";

    #[test]
    fn test_a_good_wallet_passes() {
        assert_eq!(wallet_problems(FOLDERS, KEYS), Vec::<String>::new());
        let found = problems(&good(), &[], Some(wallet_problems(FOLDERS, KEYS))).unwrap();
        assert_eq!(failing(&found), Steps::new());
    }

    #[test]
    fn test_a_missing_or_doubled_key_and_a_folder_of_its_own_fail() {
        assert!(!wallet_problems("(@as [],)", KEYS).is_empty());
        assert!(!wallet_problems(FOLDERS, "(@as [],)").is_empty());
        assert!(!wallet_problems(FOLDERS, "(['Chromium Safe Storage', 'Other'],)").is_empty());
        assert!(!wallet_problems("(['Chromium Keys', 'Thoron Keys'],)", KEYS).is_empty());
        assert!(!wallet_problems("(['Chromium Keys', 'Thorium Keys'],)", KEYS).is_empty());
        let got = problems(&good(), &[], Some(vec!["x".into()])).unwrap();
        assert!(!issues(&got, "one key").is_empty());
    }

    #[test]
    fn test_the_desktop_store_gives_no_switch() {
        assert!(KDE_SESSION.contains("--store desktop"));
        assert!(KDE_SESSION.contains("pamOpen"));
        assert!(KDE_SESSION.contains("Prompt on Open=false"));
        assert!(KDE_SCRIPT.contains("openssl"));
    }

    #[test]
    fn test_the_issues_read_as_python_prints_them() {
        let got = problems(&changed(json!({"thorium_stored": ["v10"]})), &chromium(KEYRING), None).unwrap();
        assert_eq!(
            issues(&got, "thorium saves"),
            ["Thorium: added 'added', stored as ['v10'], plain text in the file: False"]
        );
        assert_eq!(
            wallet_problems("(@as [],)", KEYS),
            ["the wallet has no `Chromium Keys` folder (its folders: '(@as [],)')"]
        );
    }
}

mod settings_import {
    use super::*;
    use crate::keyring::{KDE_SCRIPT, KDE_SESSION};
    use crate::settings_import::*;

    fn good() -> Value {
        json!({
            "source_added": "added", "source_cookie": true,
            "import": {"names": ["Thorium", "Bookmarks HTML File"], "status": "succeeded"},
            "readable": {"https://example.org/": KEYRING_PASSWORD.password,
                         "https://example.net/": FIXED_PASSWORD.password},
            "cookies": [{"name": COOKIE.name, "value": COOKIE.value, "domain": ".example.org",
                         "secure": true, "httpOnly": true}],
            "cookies_now": [{"name": COOKIE.name, "value": COOKIE.value, "domain": ".example.org",
                             "secure": true, "httpOnly": true}],
            "bookmarks": format!("{{\"name\": \"Thoron import bookmark\", \"url\": \"{BOOKMARK}\"}}"),
            "history": [HISTORY],
            "report": "{\"source\": \"Thorium\", \"imported\": {\"bookmarks\": 1, \"history\": 1, \"passwords\": 2, \"cookies\": 1}}",
            "before": {"Default/Login Data": "a"}, "after": {"Default/Login Data": "a"},
        })
    }

    #[test]
    fn test_a_good_run_has_none() {
        assert_eq!(failing(&problems(&good()).unwrap()), Steps::new());
    }

    #[test]
    fn test_each_failure_lands_in_its_step() {
        type Spoil = fn(&mut Value);
        let cases: [(&str, Spoil); 8] = [
            ("listed", |f| f["import"]["names"] = json!(["Thorium", "Thoron"])),
            ("import", |f| f["import"]["status"] = json!("failed")),
            ("passwords", |f| {
                f["readable"].as_object_mut().unwrap().remove("https://example.net/");
            }),
            ("cookie", |f| f["cookies"][0]["httpOnly"] = json!(false)),
            ("the data", |f| f["history"] = json!([])),
            ("the report", |f| {
                let report = format!("{}{}", f["report"].as_str().unwrap(), COOKIE.value);
                f["report"] = json!(report);
            }),
            ("untouched", |f| f["after"] = json!({"Default/Login Data": "b"})),
            ("source", |f| f["source_cookie"] = json!(false)),
        ];
        for (step, spoil) in cases {
            let mut found = good();
            spoil(&mut found);
            let got = problems(&found).unwrap();
            assert!(!issues(&got, step).is_empty(), "{step}");
            assert_eq!(failed_names(&got), [step], "{step}");
        }
    }

    #[test]
    fn test_no_report_or_no_hashes_is_a_problem() {
        let mut found = good();
        found["report"] = json!("");
        found["before"] = json!({});
        let got = problems(&found).unwrap();
        assert!(!issues(&got, "the report").is_empty());
        assert!(!issues(&got, "untouched").is_empty());
    }

    #[test]
    fn test_the_kde_session_runs_the_check_it_is_given() {
        // --desktop kde runs this check's own probe in the KDE session of the keyring check
        assert!(KDE_SCRIPT.contains("CHECK=\"${5:-linux-keyring-check}\""));
        assert!(KDE_SESSION.contains("\"$TOOLS/thoron-qa-linux\" \"$CHECK\" probe"));
        assert!(KDE_SCRIPT.contains("openssl")); // this probe writes a "v10" value with it
        assert_eq!(COMMAND, "linux-settings-import-check");
    }

    #[test]
    fn test_the_probe_takes_the_store() {
        let _probe: fn(&std::path::Path, &std::path::Path, &str) -> thoron_qa::error::Result<u8> = probe;
        type Machine = fn(
            &str,
            &std::path::Path,
            &std::path::Path,
            &std::path::Path,
            &std::path::Path,
            &str,
            &std::path::Path,
        ) -> thoron_qa::error::Result<(Steps, Value)>;
        let _desktop: Machine = run_machine;
    }

    #[test]
    fn test_the_bookmarks_are_written_as_python_writes_them() {
        let text = bookmarks_text(13_400_000_000_000_000);
        assert!(text.starts_with(
            "{\"roots\": {\"bookmark_bar\": {\"children\": [{\"date_added\": \"13400000000000000\", \"guid\": \
             \"6f1e2d3c-4b5a-4968-8776-655443322110\", \"id\": \"5\", \"name\": \"Thoron import bookmark\", \"type\": \
             \"url\", \"url\": \"https://example.org/thoron-import-bookmark\"}], \"date_added\": \"13400000000000000\""
        ));
        assert!(text.ends_with("\"name\": \"Mobile bookmarks\", \"type\": \"folder\"}}, \"version\": 1}"));
    }
}

mod portable {
    use super::*;
    use crate::portable::{problems, FOLDER, MOVED, SCRIPT};

    fn write(folder: &std::path::Path, files: &[(&str, Option<&str>)]) {
        for (name, text) in files {
            if let Some(text) = text {
                thoron_qa::files::write_text(&folder.join(name), text).unwrap();
            }
        }
    }

    fn good() -> Vec<(&'static str, Option<&'static str>)> {
        vec![
            ("reached", Some("done")),
            ("deps_exit", Some("0")),
            ("unpack_exit", Some("0")),
            ("first-ran", Some("running")),
            ("first-version.json", Some("{\"Browser\": \"Chrome/158.0.8127.65\"}")),
            ("profile-made", Some("yes")),
            ("first-exit", Some("0")),
            ("moved-ran", Some("running")),
            ("moved-version.json", Some("{\"Browser\": \"Chrome/158.0.8127.65\"}")),
            ("moved-exit", Some("0")),
            ("moved-profile", Some("yes")),
            ("sandbox.txt", Some(SANDBOX)),
        ]
    }

    fn found(changes: &[(&'static str, Option<&'static str>)]) -> Steps {
        let tmp = Temp::new("portable");
        let mut all = good();
        for (name, value) in changes {
            match all.iter_mut().find(|(n, _)| n == name) {
                Some(have) => have.1 = *value,
                None => all.push((name, *value)),
            }
        }
        write(tmp.path(), &all);
        problems(tmp.path())
    }

    #[test]
    fn test_a_good_run_passes() {
        assert_eq!(failing(&found(&[])), Steps::new());
    }

    #[test]
    fn test_each_failure_is_named() {
        assert!(!issues(&found(&[("first-ran", None)]), "starts").is_empty());
        assert!(issues(&found(&[("moved-version.json", None)]), "moved")[0].contains("did not answer after the move"));
        for (file, step) in [("first-exit", "starts"), ("moved-exit", "moved")] {
            assert_eq!(
                issues(&found(&[(file, Some("139"))]), step),
                ["the browser crashed while it closed (exit code 139)"]
            );
            assert!(issues(&found(&[(file, Some("143"))]), step).is_empty());
        }
        for (file, step) in [("first-stayed", "starts"), ("moved-stayed", "moved")] {
            assert_eq!(
                issues(&found(&[(file, Some("did not close within 60 s"))]), step),
                ["the browser was asked to close and did not close within 60 s"]
            );
        }
        assert!(!issues(&found(&[("config-thoron", Some("yes"))]), "starts").is_empty());
        assert!(!issues(&found(&[("moved-profile", None)]), "moved").is_empty());
        assert!(!issues(&found(&[("sandbox.txt", Some(""))]), "sandbox").is_empty());
    }

    #[test]
    fn test_the_folders_have_spaces_and_other_letters() {
        for name in [FOLDER, MOVED] {
            assert!(name.contains(' '));
            assert!(name.chars().any(|c| c as u32 > 127));
        }
        assert!(!SCRIPT.replace("__FOLDER__", FOLDER).contains("__FOLDER__"));
    }

    #[test]
    fn test_the_update_s_steps_are_named_after_it() {
        let results = thoron_qa::py::compact(&json!({"older": "1.0.0.1", "newer": "1.0.0.2"}));
        let got = found(&[("update.json", Some(Box::leak(results.into_boxed_str())))]);
        assert!(got.iter().any(|(s, _)| s == "update: start"));
        let got = found(&[("update.txt", Some("Traceback"))]);
        assert_eq!(
            issues(&got, "update"),
            ["the update ran and wrote no results: Traceback"]
        );
    }
}

mod portable_lock {
    use crate::portable_lock::*;

    #[test]
    fn test_a_values_tag_is_its_first_three_bytes() {
        let mut long = b"t10".to_vec();
        long.extend([b'x'; 30]);
        assert_eq!(tag_of(&long), "t10");
        assert_eq!(tag_of(b"v11abc"), "v11");
        assert_eq!(tag_of(b"v1"), "");
    }

    #[test]
    fn test_values_with_another_tag_are_named_by_place() {
        let found = tags_problems(
            &[
                (
                    "Login Data:logins.password_value".into(),
                    vec!["t10".into(), "v10".into()],
                ),
                ("Cookies:cookies.encrypted_value".into(), vec!["t10".into()]),
            ],
            &["t10"],
        );
        assert_eq!(found.len(), 1);
        assert!(found[0].contains("Login Data:logins.password_value"));
        assert_eq!(
            found[0],
            "Login Data:logins.password_value: 2 value(s), tags ['t10', 'v10'], not ['t10']"
        );
        assert_eq!(
            tags_problems(
                &[(
                    "Cookies:cookies.encrypted_value".into(),
                    vec!["t10".into(), "t10".into()]
                )],
                &["t10"]
            ),
            Vec::<String>::new()
        );
    }

    #[test]
    fn test_only_the_key_of_a_value_opens_it() {
        use base64::Engine;
        let text = |key: [u8; 32]| base64::engine::general_purpose::STANDARD.encode(key);
        let sealed = |plain: &[u8]| sealed_with(&text([1; 32]), plain).unwrap();
        // Chromium's own value counts among all of them, and no lock's key opens it
        let values = [
            (
                "Login Data:logins.password_value".to_string(),
                vec![sealed(b"one"), b"v10chromiums".to_vec()],
            ),
            ("Cookies:cookies.encrypted_value".to_string(), vec![sealed(b"")]),
        ];
        assert_eq!(opened_by(&text([1; 32]), &values), (2, 3));
        assert_eq!(opened_by(&text([2; 32]), &values), (0, 3));
        // no key was kept, a key that is none, a value cut short
        assert_eq!(opened_by("None", &values), (0, 3));
        assert_eq!(opened_by("not base64", &values), (0, 3));
        assert_eq!(sealed_with("None", b"one"), None);
        let short = [("Cookies:cookies.encrypted_value".to_string(), vec![b"t10abc".to_vec()])];
        assert_eq!(opened_by(&text([1; 32]), &short), (0, 1));
    }

    #[test]
    fn test_questions_are_counted_by_kind() {
        let log: Vec<String> = [
            "ZENITY [--entry] [--hide-text]",
            "ZENITY [--error] [--text=x]",
            "ZENITY [--entry]",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        assert_eq!(asked(&log, "--entry"), 2);
        assert_eq!(asked(&log, "--question"), 0);
    }

    #[test]
    fn test_one_bit_changes() {
        let data = [0u8; 64];
        let changed = flipped(&data, 30);
        assert_eq!(data.iter().zip(&changed).filter(|(a, b)| a != b).count(), 1);
        assert_eq!(changed.len(), data.len());
    }

    #[test]
    fn test_the_stand_in_zenity_types_one_line_and_never_the_command_line() {
        assert!(FAKE_ZENITY.contains("head -n 1 \"$TYPED\""));
        assert!(FAKE_ZENITY.contains("printf '%s\\n' \"$line\""));
        // a question is answered "start without them" unless the check says Quit
        assert!(FAKE_ZENITY.contains("exit \"${ANSWER:-0}\""));
        assert!(!SCRIPT.contains(PASSPHRASE));
    }

    #[test]
    fn test_every_step_is_reported() {
        let unique: std::collections::BTreeSet<&str> = STEPS.iter().copied().collect();
        assert_eq!(unique.len(), STEPS.len());
        assert!(STEPS.contains(&"unlock"));
        assert!(!ARGS.join(" ").contains("--no-sandbox"));
    }
}

mod portable_lock_edges {
    use crate::portable_lock_edges::*;

    #[test]
    fn test_the_script_is_the_lock_check_s_with_its_own_probe_strace_and_the_holder() {
        let script = script();
        assert!(script.contains("' linux-portable-lock-edges-check probe --tools"));
        assert!(!script.contains("linux-portable-lock-check"));
        assert!(
            script.contains("gnome-keyring libsecret-tools strace libsqlite3-0 > "),
            "{script}"
        );
        // root's holder runs before the probe and ends after it, and Local State is writable again
        let at = |text: &str| script.find(text).unwrap_or_else(|| panic!("no {text}"));
        assert!(at("holder=$!") < at("dbus-run-session") && at("dbus-run-session") < at("kill \"$holder\""));
        assert!(at("kill \"$holder\"; chattr -i") < at("echo done > \"$out/reached\""));
        assert!(!script.contains(crate::portable_lock::PASSPHRASE));
    }

    #[test]
    fn test_strace_holds_only_the_deletion_of_the_key_file_before_or_after_it() {
        let key = "/home/tester/a b/User Data/Thoron Portable Key";
        let before = strace(Hold::Before, key, "/tmp/log");
        assert_eq!(before[..6], ["strace", "-f", "-o", "/tmp/log", "-P", key]);
        assert!(
            before.contains(&"inject=unlink,unlinkat:delay_enter=600000000".to_string()),
            "{before:?}"
        );
        let after = strace(Hold::After, key, "/tmp/log");
        assert!(
            after.contains(&"inject=unlink,unlinkat:delay_exit=600000000".to_string()),
            "{after:?}"
        );
    }

    #[test]
    fn test_a_process_s_session_and_its_readable_memory_are_read_from_proc() {
        // the fourth field after the name; a name may hold spaces and brackets
        assert_eq!(session_of("17 (a) b) S 1 17 12 0 -1 4194560"), Some(12));
        assert_eq!(session_of("17"), None);
        assert_eq!(
            readable_mapping("55d0c000-55d0e000 rw-p 00000000 00:00 0   [heap]"),
            Some((0x55d0c000, 0x2000))
        );
        assert_eq!(readable_mapping("55d0c000-55d0e000 ---p 00000000 00:00 0"), None);
        assert_eq!(readable_mapping(""), None);
        assert_eq!(copies(b"a key, a key", b"key"), 2);
        assert_eq!(copies(b"ke", b"key"), 0);
    }

    #[test]
    fn test_every_step_is_reported_and_described() {
        let unique: std::collections::BTreeSet<&str> = STEPS.iter().copied().collect();
        assert_eq!(unique.len(), STEPS.len());
        for step in STEPS {
            assert!(DOC.contains(&format!("\n    {step} ")), "{step}");
        }
        // the report prints the launcher's output under this name
        assert!(!STEPS.contains(&"launcher"));
    }
}

mod portable_update {
    use super::*;
    use crate::portable_update::*;

    const PKG: &str = "/home/tester/a b/ThoronPortable";

    fn start(version: &str) -> Value {
        json!({"executable_path": format!("{PKG}/Application/{version}/thoron"),
               "profile_path": format!("{PKG}/User Data/Default"), "home": HOME})
    }

    fn good() -> Value {
        json!({"older": "158.0.8127.65", "newer": "158.0.8127.66", "start": start("158.0.8127.65"),
               "apply": [0, "applied"], "update": start("158.0.8127.66"),
               "status": [0, "current: 158.0.8127.66\nprevious: 158.0.8127.65\n"], "rollback_cli": [0, ""],
               "rollback": start("158.0.8127.65")})
    }

    #[test]
    fn test_versions_and_files() {
        assert_eq!(newer_than("158.0.8127.65").unwrap(), "158.0.8127.66");
        let tmp = Temp::new("files-list");
        std::fs::create_dir(tmp.path().join("a")).unwrap();
        std::fs::write(tmp.path().join("a").join("b.pak"), b"x").unwrap();
        assert_eq!(
            files_list(tmp.path()).unwrap(),
            vec![json!({"path": "a/b.pak", "size": 1,
                        "sha256": "2d711642b726b04401627ca9fbac32f5c8530fb1903cc4db02258717921a4881"})]
        );
    }

    #[test]
    fn test_a_good_update_passes() {
        assert_eq!(failing(&problems(&good(), PKG)), Steps::new());
    }

    #[test]
    fn test_each_failure_is_named() {
        type Change = fn(&mut Value);
        let cases: [(&str, Change); 4] = [
            ("update", |f| f["update"] = start("158.0.8127.65")),
            ("status", |f| f["status"] = json!([0, "current: 158.0.8127.65\n"])),
            ("rollback", |f| {
                f["rollback"]["home"] = json!("https://example.com/other")
            }),
            ("start", |f| {
                f["start"]["profile_path"] = json!("/home/tester/.config/thoron/Default");
            }),
        ];
        for (step, change) in cases {
            let mut found = good();
            change(&mut found);
            assert!(!issues(&problems(&found, PKG), step).is_empty(), "{step}");
        }
    }

    #[test]
    fn test_the_files_are_listed_as_pathlib_sorts_them() {
        let tmp = Temp::new("files-order");
        std::fs::create_dir(tmp.path().join("a")).unwrap();
        std::fs::write(tmp.path().join("a").join("z"), b"1").unwrap();
        std::fs::write(tmp.path().join("a-b"), b"2").unwrap();
        let listed: Vec<String> = files_list(tmp.path())
            .unwrap()
            .iter()
            .map(|f| f["path"].as_str().unwrap().to_string())
            .collect();
        // part by part: "a" before "a-b", so a/z comes first
        assert_eq!(listed, ["a/z", "a-b"]);
    }
}

mod widevine {
    use regex::Regex;

    use super::*;
    use crate::widevine::*;

    #[test]
    fn test_absent() {
        assert_eq!(
            absent_problems(&json!({"version": "0.0.0.0", "status": "new"})).unwrap(),
            Vec::<String>::new()
        );
        assert!(!absent_problems(&Value::Null).unwrap().is_empty());
        assert!(!absent_problems(&json!({"version": "4.10.2891.0"})).unwrap().is_empty());
    }

    #[test]
    fn test_fetched() {
        assert_eq!(
            fetched_problems(&json!({"version": "4.10.2891.0"})).unwrap(),
            Vec::<String>::new()
        );
        assert!(!fetched_problems(&json!({"version": "0.0.0.0"})).unwrap().is_empty());
        assert!(!fetched_problems(&Value::Null).unwrap().is_empty());
    }

    #[test]
    fn test_keys() {
        assert_eq!(
            keys_problems(&json!({"access": true, "message": 1234})).unwrap(),
            Vec::<String>::new()
        );
        assert!(
            keys_problems(&json!({"access": false, "error": "NotSupportedError: x"})).unwrap()[0]
                .contains("NotSupportedError")
        );
        assert!(!keys_problems(&json!({"access": true, "message": 0}))
            .unwrap()
            .is_empty());
    }

    #[test]
    fn test_plays() {
        let moving = [
            json!({"time": 0.0, "error": ""}),
            Value::Null,
            json!({"time": 3.2, "error": ""}),
        ];
        assert_eq!(plays_problems(&moving).unwrap(), Vec::<String>::new());
        assert!(!plays_problems(&[Value::Null, Value::Null]).unwrap().is_empty());
        assert!(
            !plays_problems(&[json!({"time": 0.0, "error": ""}), json!({"time": 0.4, "error": ""})])
                .unwrap()
                .is_empty()
        );
        assert!(plays_problems(&[json!({"time": 0.0, "error": "decode"})]).unwrap()[0].contains("failed"));
    }

    #[test]
    fn test_the_component_asked_for_is_widevine_s() {
        assert!(ASK.contains(WIDEVINE_ID));
        assert!(VERSION.contains(WIDEVINE_ID));
    }

    #[test]
    fn test_the_player_is_pinned_and_checked() {
        assert!(Regex::new(r"^https://cdnjs\.cloudflare\.com/.+/\d+\.\d+\.\d+/")
            .unwrap()
            .is_match(PLAYER_JS));
        assert!(PLAYER_PAGE.contains(&format!("integrity=\"{PLAYER_SRI}\"")));
        assert!(PLAYER_SRI.starts_with("sha384-"));
        assert!(PLAYER_PAGE.contains(LICENCE));
        assert!(PLAYER_PAGE.contains(STREAM));
        assert!(PLAYER_PAGE.contains(PLAYER_JS));
    }

    #[test]
    fn test_a_still_stream_is_named_with_its_times() {
        assert_eq!(
            plays_problems(&[json!({"time": 0.0, "error": ""}), json!({"time": 0.44, "error": ""})]).unwrap(),
            ["plays: the stream's time did not move on (0.0 s to 0.4 s)"]
        );
        assert_eq!(
            fetched_problems(&json!({"version": "0.0.0.0"})).unwrap(),
            ["fetched: the module was not installed ({'version': '0.0.0.0'})"]
        );
    }
}

mod about_updater {
    use super::*;
    use crate::linux_about_updater;

    #[test]
    fn test_the_linux_check_names_each_copy() {
        let files = vec![
            ("install_exit", "1".to_string()),
            ("apt-install.txt", "E: no".to_string()),
        ];
        let got = linux_about_updater::problems(&reader(files));
        assert_eq!(issues(&got, "deb")[0], "the .deb did not install: E: no");
        assert_eq!(issues(&got, "portable")[0], "the portable package did not unpack");
        assert_eq!(issues(&got, "portable")[1], "about_updater_check: ");
    }
}

/// A time that is a bool is shown as Python's `:.1f` shows it (recorded from Python 3.12).
#[test]
fn a_bool_time_is_shown_as_python_shows_it() {
    let samples = [json!({"time": true, "error": ""}), json!({"time": 1.5, "error": ""})];
    assert_eq!(
        crate::widevine::plays_problems(&samples).unwrap(),
        vec!["plays: the stream's time did not move on (1.0 s to 1.5 s)".to_string()]
    );
}
