// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The Windows portable package: the real check's own judgement (ROADMAP P2.8): the Python tests of
//! `thoron-qa-portable portable-check`.

use std::cell::RefCell;
use std::fs;
use std::path::{Path, PathBuf};

use thoron_common::pyjson::{json, Value};

use super::{args, put, text, Temp};
use crate::portable_check::{self as pc, Found, Hooks, Options};
use thoron_release::portable as po;

const VERSION: &str = "158.0.1.2";

fn package() -> PathBuf {
    PathBuf::from("C:\\scratch\\a folder\\ThoronPortable") // privacy-check: allow
}

/// The headers of a Windows program, as much as the audit reads, and nothing that runs (as the release tools'
/// tests make them).
fn program_head(subsystem: u16, tail: &[u8]) -> Vec<u8> {
    let at = 0x80usize;
    let mut head = vec![0u8; at + 24 + 240];
    head[..2].copy_from_slice(b"MZ");
    head[0x3C..0x40].copy_from_slice(&(at as u32).to_le_bytes());
    head[at..at + 4].copy_from_slice(b"PE\0\0");
    head[at + 4..at + 6].copy_from_slice(&0x8664u16.to_le_bytes());
    head[at + 22..at + 24].copy_from_slice(&0x22u16.to_le_bytes());
    head[at + 24..at + 26].copy_from_slice(&0x20Bu16.to_le_bytes());
    head[at + 24 + 68..at + 24 + 70].copy_from_slice(&subsystem.to_le_bytes());
    head.extend(tail);
    head
}

/// `parts()` of the Python tests of `thoron-release portable`: the launcher and the updater as the build writes them
/// into its out dir.
pub fn parts(root: &Path) -> (PathBuf, PathBuf) {
    fs::create_dir_all(root).unwrap();
    fs::write(root.join(po::BUILT_LAUNCHER), program_head(2, b"launcher")).unwrap(); // a window program
    fs::write(root.join(po::UPDATER), program_head(3, b"updater")).unwrap(); // a console program
    (root.join(po::BUILT_LAUNCHER), root.join(po::UPDATER))
}

fn good_at(package: &Path) -> Found {
    let browser = package.join("Application").join(VERSION).join("thoron.exe");
    Found {
        launcher: Some(0),
        launcher_s: Some(0.2),
        port_file: true,
        local_state: true,
        preferences: true,
        executable_path: Some(browser.display().to_string()),
        process: Some(browser.display().to_string()),
        profile_path: Some(package.join("User Data").join("Default").display().to_string()),
        command_line: Some(format!(
            "\"{}\" --host-resolver-rules=\"{}\" --flag",
            browser.display(),
            pc::OFFLINE
        )),
        before: Some(json!(16)),
        after: Some(json!(17)),
        saved: Some(json!(17)),
        left: 0,
        key: Some("the Windows account (DPAPI)".into()),
        ..Found::default()
    }
}

fn good() -> Found {
    good_at(&package())
}

/// The script a character belongs to, as the first word of its Unicode name says.
fn script(c: char) -> &'static str {
    match c as u32 {
        0x00C0..=0x024F => "LATIN",
        0x0400..=0x04FF => "CYRILLIC",
        0x3040..=0x309F => "HIRAGANA",
        0x30A0..=0x30FF => "KATAKANA",
        0x4E00..=0x9FFF => "CJK",
        0xAC00..=0xD7A3 => "HANGUL",
        _ => "OTHER",
    }
}

#[test]
fn test_the_folders() {
    // the names are built from code points
    assert!(include_str!("../portable_check.rs").is_ascii());
    let cases = pc::cases();
    let names: Vec<&str> = cases.iter().map(|c| c.name).collect();
    assert_eq!(names, ["spaces", "scripts", "signs"]);
    let every: Vec<&String> = cases.iter().flat_map(|c| [&c.first, &c.second]).collect();
    let mut unique = every.clone();
    unique.sort();
    unique.dedup();
    assert_eq!(unique.len(), every.len());
    let mut values: Vec<i64> = cases.iter().map(|c| c.value).chain([pc::DEFAULT]).collect();
    values.sort();
    values.dedup();
    assert_eq!(values.len(), 4);
    assert!(cases[0].first.contains("  "));
    let kinds: Vec<&str> = cases[1].first.chars().filter(|c| !c.is_ascii()).map(script).collect();
    for kind in ["LATIN", "CYRILLIC", "CJK", "HIRAGANA", "KATAKANA", "HANGUL"] {
        assert!(kinds.contains(&kind), "{kind}");
    }
    for folder in [&cases[2].first, &cases[2].second] {
        for sign in ['&', '%', '!'] {
            assert!(folder.contains(sign));
        }
    }
    assert!(cases[2].first.contains("%TEMP%")); // a .cmd launcher could not start from there
    for folder in every {
        // names Windows can make
        assert!(!folder.chars().any(|c| "<>:\"/\\|?*".contains(c)), "{folder}");
        assert!(!folder.ends_with([' ', '.']), "{folder}");
    }
}

#[test]
fn test_the_start_line_is_a_double_click_with_arguments() {
    let line = pc::start_line(&package());
    assert!(line.starts_with(&format!(
        "\"{}\" --headless=new ",
        package().join("Thoron.exe").display()
    )));
    assert!(line.contains(&format!("\"--host-resolver-rules={}\"", pc::OFFLINE)));
    assert!(line.contains("--remote-debugging-address=127.0.0.1 --remote-debugging-port=0"));
    assert!(!line.contains("user-data-dir")); // the profile's place is the launcher's business alone
}

#[test]
fn test_the_program_is_the_one_in_the_version_folder() {
    assert_eq!(
        pc::program(&package(), VERSION),
        package().join("Application").join(VERSION).join("thoron.exe")
    );
}

#[test]
fn test_a_good_start() {
    assert_eq!(
        pc::start_problems(&package(), VERSION, &good(), None),
        Vec::<String>::new()
    );
    if cfg!(windows) {
        // Windows does not tell upper and lower case apart
        let upper = Found {
            executable_path: Some(pc::program(&package(), VERSION).display().to_string().to_uppercase()),
            ..good()
        };
        assert_eq!(
            pc::start_problems(&package(), VERSION, &upper, None),
            Vec::<String>::new()
        );
    }
}

#[test]
fn test_what_a_start_can_get_wrong() {
    let elsewhere = "C:\\somewhere\\Thoron\\User Data\\Default"; // privacy-check: allow
    let p = package();
    let cases: Vec<(&str, Found)> = vec![
        (
            "the run failed: DevTools did not start",
            Found {
                error: Some("DevTools did not start".into()),
                ..good()
            },
        ),
        (
            "it waits for the browser",
            Found {
                launcher: None,
                ..good()
            },
        ),
        (
            "the launcher ended with 3 (this processor cannot run the package's variant), and said: AVX2",
            Found {
                launcher: Some(3),
                said: Some("AVX2".into()),
                ..good()
            },
        ),
        (
            "the launcher ended with 2 (no browser in the package)",
            Found {
                launcher: Some(2),
                ..good()
            },
        ),
        (
            "the launcher ended with 1 (an exit status it does not give)",
            Found {
                launcher: Some(1),
                ..good()
            },
        ),
        (
            "the browser names a program",
            Found {
                executable_path: Some("C:\\other\\Application\\thoron.exe".into()),
                ..good()
            }, // privacy-check: allow
        ),
        (
            "the browser names a program ",
            Found {
                executable_path: Some(p.join("Application").join("thoron.exe").display().to_string()),
                ..good()
            },
        ),
        (
            "Windows names a program",
            Found {
                process: Some("C:\\other\\Application\\thoron.exe".into()),
                ..good()
            }, // privacy-check: allow
        ),
        (
            "its profile is not the one in the folder",
            Found {
                profile_path: Some(elsewhere.into()),
                ..good()
            },
        ),
        (
            "did not reach the browser whole",
            Found {
                command_line: Some("thoron.exe --host-resolver-rules=MAP".into()),
                ..good()
            },
        ),
        (
            "the DevTools port file is not",
            Found {
                port_file: false,
                ..good()
            },
        ),
        (
            "Local State is not",
            Found {
                local_state: false,
                ..good()
            },
        ),
        (
            "Default\\Preferences is not",
            Found {
                preferences: false,
                ..good()
            },
        ),
        ("had to be stopped", Found { left: 1, ..good() }),
    ];
    for (want, found) in cases {
        let problems = pc::start_problems(&p, VERSION, &found, None);
        assert!(problems.iter().any(|x| x.contains(want.trim())), "{want}: {problems:?}");
    }
    assert!(!pc::start_problems(&p, "158.0.1.3", &good(), None).is_empty()); // another version started
                                                                             // nothing seen: everything is a problem
    assert_eq!(pc::start_problems(&p, VERSION, &Found::default(), None).len(), 8);
}

#[test]
fn test_a_drive_letter_on_the_folder() {
    let drive = PathBuf::from("C:\\");
    let found = Found {
        process: Some(pc::program(&package(), VERSION).display().to_string()),
        ..good_at(&drive)
    };
    assert_eq!(
        pc::start_problems(&drive, VERSION, &found, Some(&package())),
        Vec::<String>::new()
    );
    // without the folder behind the letter: elsewhere
    assert!(!pc::start_problems(&drive, VERSION, &found, None).is_empty());
    // the profile: the letter's
    assert!(!pc::start_problems(&drive, VERSION, &good(), Some(&package())).is_empty());
}

#[test]
fn test_the_setting() {
    let none: Vec<String> = Vec::new();
    assert_eq!(pc::setting_problems(&good(), 16, Some(17)), none);
    let read_back = Found {
        before: Some(json!(17)),
        after: None,
        ..good()
    };
    assert_eq!(pc::setting_problems(&read_back, 17, None), none);
    let not_new = Found {
        before: Some(json!(17)),
        ..good()
    };
    assert!(pc::setting_problems(&not_new, 16, Some(17))[0].contains("at the start"));
    let unchanged = Found {
        after: Some(json!(16)),
        ..good()
    };
    assert!(pc::setting_problems(&unchanged, 16, Some(17))[0].contains("after the change"));
    let unsaved = Found {
        saved: Some(json!(16)),
        ..good()
    };
    assert!(pc::setting_problems(&unsaved, 16, Some(17))[0].contains("on the disk"));
    let lost = Found {
        before: Some(json!(16)),
        saved: Some(json!(16)),
        ..good()
    };
    assert!(pc::setting_problems(&lost, 17, None)[0].contains("at the start")); // not read back
    assert_eq!(pc::setting_problems(&Found::default(), 16, Some(17)).len(), 3);
}

fn strings(items: &[&str]) -> Vec<String> {
    args(items)
}

#[test]
fn test_the_folder() {
    let top = strings(&["Application", "README.txt", "Thoron.exe", "User Data", "variant"]);
    let browser = strings(&[
        &format!("{VERSION}/{VERSION}/chrome.dll"),
        &format!("{VERSION}/thoron.exe"),
        &format!("{VERSION}/thoron_update.exe"),
        "current",
    ]);
    let beside = strings(&["Thoron spaces"]);
    let plus = |more: &str| [top.clone(), strings(&[more])].concat();
    assert!(pc::folder_problems(&top, &beside, &[], &browser, &browser).is_empty());
    assert!(!pc::folder_problems(&plus("debug.log"), &beside, &[], &browser, &browser).is_empty());
    assert!(!pc::folder_problems(&plus("Thoron.cmd"), &beside, &[], &browser, &browser).is_empty());
    let no_profile = [&top[..3], &top[4..]].concat();
    assert!(!pc::folder_problems(&no_profile, &beside, &[], &browser, &browser).is_empty());
    let two = strings(&["Thoron spaces", "User Data"]);
    assert!(pc::folder_problems(&top, &two, &[], &browser, &browser)[0].contains("beside"));
    assert!(
        pc::folder_problems(&top, &beside, &strings(&["User Data"]), &browser, &browser)[0]
            .contains("working directory")
    );
    let more = [browser.clone(), strings(&["debug.log"])].concat();
    assert!(pc::folder_problems(&top, &beside, &[], &browser, &more)[0].contains("debug.log"));
    // the updater's own two files may come, and hide nothing else that came or went
    let with = |names: &[&str]| -> Vec<String> { browser.iter().cloned().chain(strings(names)).collect() };
    let updater = with(&pc::UPDATER_FILES);
    assert!(pc::folder_problems(&top, &beside, &[], &browser, &updater).is_empty());
    let other = with(&["Update/start-guard", "Update/other", "Update/update.log"]);
    let said = pc::folder_problems(&top, &beside, &[], &browser, &other);
    assert_eq!(said.len(), 1);
    assert!(
        said[0].contains("Update/other") && !said[0].contains("start-guard"),
        "{said:?}"
    );
    assert!(pc::folder_problems(&top, &beside, &[], &browser, &strings(&pc::UPDATER_FILES)).len() == 1);
    // one that was there and went is a change
    assert!(pc::folder_problems(&top, &beside, &[], &updater, &browser)[0].contains("start-guard"));
}

fn names(items: &[(&str, Option<&[&str]>)]) -> pc::Names {
    items
        .iter()
        .map(|(label, list)| (label.to_string(), list.map(strings)))
        .collect()
}

#[test]
fn test_the_host() {
    let before = names(&[
        ("own", Some(&["Application", "User Data"])),
        ("profile", Some(&["Default", "Local State"])),
        ("none", None),
    ]);
    let none: Vec<String> = Vec::new();
    assert_eq!(pc::host_problems(&before, &before), none);
    let gone = names(&[
        ("own", Some(&["Application", "User Data"])),
        ("profile", Some(&["Default"])),
        ("none", None),
    ]);
    assert_eq!(pc::host_problems(&before, &gone), none); // the PC's own browser may remove a file
    let new = names(&[
        ("own", Some(&["Application", "User Data"])),
        ("profile", Some(&["Default", "DevToolsActivePort", "Local State"])),
        ("none", None),
    ]);
    assert_eq!(
        pc::host_problems(&before, &new),
        ["new in profile: ['DevToolsActivePort']"]
    );
    let made = names(&[
        ("own", Some(&["Application", "User Data"])),
        ("profile", Some(&["Default", "Local State"])),
        ("none", Some(&[])),
    ]);
    assert_eq!(pc::host_problems(&before, &made), ["none was made"]);
    assert_eq!(pc::host_problems(&Vec::new(), &Vec::new()), none);
}

fn keys(items: &[(&str, i64)]) -> pc::Keys {
    items.iter().map(|(k, t)| (k.to_string(), *t)).collect()
}

#[test]
fn test_the_registry_report() {
    let before = keys(&[("", 1), ("BLBeacon", 2), ("PreferenceMACs\\Default", 3)]);
    assert_eq!(pc::registry_report(None, None), "no key");
    assert!(pc::registry_report(None, Some(&before)).contains("the key was made, with ['BLBeacon'"));
    assert_eq!(
        pc::registry_report(Some(&before), Some(&before)),
        "new keys: none; written during the runs: none"
    );
    let after = keys(&[
        ("", 9),
        ("BLBeacon", 8),
        ("PreferenceMACs\\Default", 3),
        ("StabilityMetrics", 7),
    ]);
    assert_eq!(
        pc::registry_report(Some(&before), Some(&after)),
        "new keys: ['StabilityMetrics']; written during the runs: ['(the key itself)', 'BLBeacon']"
    );
}

#[test]
fn test_small_things() {
    let masked = pc::masked(&strings(&["scoped_dir12_345", "scoped_dir7_8", "a.tmp"]));
    assert_eq!(masked, [("a.tmp".to_string(), 1), ("scoped_dir#_#".to_string(), 2)]);
    assert_eq!(pc::masked_repr(&masked), "{'a.tmp': 1, 'scoped_dir#_#': 2}");
    use base64::Engine;
    let b64 = |bytes: &[u8]| base64::engine::general_purpose::STANDARD.encode(bytes);
    let key = b64(&[b"DPAPI".as_slice(), &[1u8; 20]].concat());
    assert_eq!(
        pc::key_kind(&json!({"os_crypt": {"encrypted_key": key}})).unwrap(),
        "the Windows account (DPAPI)"
    );
    assert_eq!(
        pc::key_kind(&json!({"os_crypt": {"encrypted_key": b64(b"other")}})).unwrap(),
        "another kind"
    );
    assert_eq!(pc::key_kind(&json!({})).unwrap(), "no key");
    assert_eq!(
        pc::key_kind(&json!({"os_crypt": {"encrypted_key": "%%%"}})).unwrap(),
        "another kind"
    );
    let settings = json!({"a": {"b": ["C:\\x\\Old Place\\y", 5, {"C:/x/old place": true}]}, "c": "elsewhere",
                          "at Old Place": 1});
    assert_eq!(
        pc::where_named(&settings, "old place", ""),
        ["a.b", "a.b (a name in it)", "(a name)"]
    );
    assert!(pc::where_named(&settings, "nowhere", "").is_empty());
    assert!(pc::same(Some(" c:\\SCRATCH\\a folder\\.\\ThoronPortable "), &package()) || !cfg!(windows));
    assert!(!pc::same(None, &package()));
    assert!(!pc::same(Some("C:\\scratch"), &package())); // privacy-check: allow
}

#[test]
fn test_what_a_start_left_on_the_disk() {
    let tmp = Temp::new("disk-facts");
    let profile = tmp.path().join("User Data");
    let nothing = pc::DiskFacts {
        local_state: false,
        preferences: false,
        saved: None,
        key: "no key".into(),
    };
    assert_eq!(pc::disk_facts(&profile).unwrap(), nothing);
    fs::create_dir_all(profile.join("Default")).unwrap();
    fs::write(profile.join("Local State"), r#"{"os_crypt": {}}"#).unwrap();
    let settings = json!({"webkit": {"webprefs": {"default_font_size": 19}}, "x": "was in an Old Place"});
    fs::write(
        profile.join("Default").join("Preferences"),
        thoron_qa::py::compact(&settings),
    )
    .unwrap();
    let saved = pc::DiskFacts {
        local_state: true,
        preferences: true,
        saved: Some(json!(19)),
        key: "no key".into(),
    };
    assert_eq!(pc::disk_facts(&profile).unwrap(), saved);
    assert_eq!(pc::mentions(&profile, "old place"), ["Default/Preferences: x"]);
    let found = pc::names_in(&[
        ("here".into(), profile.clone()),
        ("gone".into(), profile.join("nowhere")),
    ]);
    assert_eq!(
        found,
        vec![
            ("here".to_string(), Some(strings(&["Default", "Local State"]))),
            ("gone".to_string(), None),
        ]
    );
}

#[test]
fn test_unpacking_the_zip() {
    let tmp = Temp::new("unpack");
    let src = tmp.path().join("Chrome-bin");
    for name in ["thoron.exe".to_string(), format!("{VERSION}/chrome.dll")] {
        put(&src.join(name), b"x");
    }
    let (launcher, updater) = parts(&tmp.path().join("out"));
    let made = po::build(
        &src,
        &tmp.path().join("dist"),
        "win-x64-avx2",
        &launcher,
        &updater,
        po::EPOCH,
        true,
    )
    .unwrap();
    let archive = made.zip.clone().unwrap();
    assert_eq!(
        pc::unpack(&archive, &tmp.path().join("a place"), &made.package).unwrap(),
        Vec::<String>::new()
    );
    fs::write(made.package.join("Application").join("more.dll"), b"x").unwrap(); // the .zip is not this package's
    assert_eq!(
        pc::unpack(&archive, &tmp.path().join("another"), &made.package).unwrap(),
        ["the .zip does not unpack to the package's files"]
    );
}

#[test]
fn test_on_another_system_the_check_does_not_apply() {
    let hooks = Hooks {
        supported: &|| false,
        run: &|_, _| panic!("nothing may be started"),
    };
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let argv = args(&["--chrome-bin", "x", "--launcher", "l", "--updater", "u", "--work", "y"]);
    assert_eq!(pc::main_with(&hooks, &argv, &mut out, &mut err), 0);
    assert!(text(&out).contains("does not apply"));
}

#[test]
fn test_the_verdict() {
    for (problems, code, word) in [
        (Vec::<String>::new(), 0, "PASSED"),
        (vec!["host: new in x".to_string()], 1, "FAILED (1 problem(s))"),
    ] {
        let tmp = Temp::new("verdict");
        let seen: RefCell<Option<Options>> = RefCell::new(None);
        let run = |a: &Options, _: &mut dyn std::io::Write| {
            *seen.borrow_mut() = Some(a.clone());
            Ok(problems.clone())
        };
        let hooks = Hooks {
            supported: &|| true,
            run: &run,
        };
        let t = tmp.path().display().to_string();
        let argv = args(&[
            "--chrome-bin",
            &t,
            "--launcher",
            &tmp.path().join("l.exe").display().to_string(),
            "--updater",
            &tmp.path().join("u.exe").display().to_string(),
            "--work",
            &t,
            "--case",
            "signs",
        ]);
        let (mut out, mut err) = (Vec::new(), Vec::new());
        assert_eq!(pc::main_with(&hooks, &argv, &mut out, &mut err), code);
        let a = seen.borrow().clone().unwrap();
        let name = |p: &Path| p.file_name().unwrap().to_string_lossy().into_owned();
        assert_eq!([name(&a.launcher), name(&a.updater)], ["l.exe", "u.exe"]);
        assert_eq!(
            (a.variant.as_str(), a.drive_root, a.case.as_deref()),
            ("win-x64-avx2", false, Some("signs"))
        );
        assert!(text(&out).contains(&format!("PORTABLE CHECK: {word}")));
    }
}

#[test]
fn test_only_the_variants_the_launcher_knows() {
    let argv = args(&[
        "--chrome-bin",
        "x",
        "--launcher",
        "l",
        "--updater",
        "u",
        "--work",
        "y",
        "--variant",
        "win-x64-avx512",
    ]);
    let (mut out, mut err) = (Vec::new(), Vec::new());
    assert_eq!(pc::main(&argv, &mut out, &mut err), 2);
    assert!(text(&err).contains("invalid choice: 'win-x64-avx512'"));
}

/// Telling the check's own processes from every other one, tried on a process this test starts itself.
#[cfg(windows)]
mod process_tests {
    use super::*;
    use crate::winsys::{self, Started};
    use std::process::{Command, Stdio};

    /// A program that waits by itself and touches nothing outside this PC: ping of the PC's own address.
    fn waiting_child() -> std::process::Child {
        Command::new("ping")
            .args(["-n", "60", "127.0.0.1"])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap()
    }

    #[test]
    fn test_a_process_is_found_by_its_program_file_and_held() {
        let mut child = waiting_child();
        let pid = child.id();
        let program = winsys::program_of(pid).unwrap();
        let name = Path::new(&program).file_name().unwrap().to_string_lossy().into_owned();
        let found = pc::own_processes(&|_| true, &name).unwrap();
        assert!(found.iter().any(|(p, _)| *p == pid));
        assert!(pc::own_processes(&|_| false, &name).unwrap().is_empty());
        assert!(name.eq_ignore_ascii_case("ping.exe"));
        let only = pc::only(Path::new(&program));
        assert!(pc::own_processes(&only, &name).unwrap().iter().any(|(p, _)| *p == pid));
        let mut held = Started::new(pid).unwrap();
        assert_eq!(held.program().unwrap(), program);
        assert!(matches!(held.wait(Some(0.2)), Err(thoron_qa::error::Error::Expired(_))));
        child.kill().unwrap();
        assert_eq!(held.wait(Some(20.0)).unwrap(), 0);
        held.close();
        let _ = child.wait();
    }

    #[test]
    fn test_a_process_that_is_not_there() {
        assert_eq!(winsys::program_of(0), None);
        assert!(Started::new(0).is_err());
    }

    #[test]
    fn test_nothing_of_ours_runs_so_nothing_is_stopped() {
        let tmp = Temp::new("stop-own");
        assert_eq!(pc::stop_own(&|_| false, tmp.path(), 0.0).unwrap(), 0);
        assert_eq!(fs::read_dir(tmp.path()).unwrap().count(), 0);
    }

    #[test]
    fn test_a_free_drive_letter() {
        if let Some(letter) = pc::free_letter() {
            assert!(!Path::new(&format!("{letter}:\\")).exists());
        }
    }

    #[test]
    fn test_the_registry_listing_reads_names_and_times_only() {
        assert_eq!(pc::registry_keys("Software\\Thoron portable check, no such key"), None);
        let keys = pc::registry_keys("Environment").unwrap(); // a key every Windows account has
        assert!(keys.iter().any(|(k, _)| k.is_empty()));
    }
}

#[test]
fn test_the_deepest_json_read_fits_a_1_mb_stack() {
    // pyjson reads up to MOST_DEPTH levels; the main thread of a Windows program has 1 MB
    let depth = thoron_common::json::MOST_DEPTH;
    let text = "[".repeat(depth - 1) + r#""C:\\Old Place""# + &"]".repeat(depth - 1);
    let settings = thoron_common::pyjson::loads(&text).unwrap();
    let found = std::thread::Builder::new()
        .stack_size(1 << 20)
        .spawn(move || pc::where_named(&settings, "old place", "").len())
        .unwrap()
        .join()
        .unwrap();
    assert_eq!(found, 1);
}

/// Local State and Preferences of another shape end the check as Python 3.12 ended it (its words recorded).
#[test]
fn test_settings_files_of_another_shape_end_as_python_ended() {
    let kind = |v: Value| pc::key_kind(&v).map_err(|e| e.line());
    assert_eq!(
        kind(json!({"os_crypt": {"encrypted_key": 5}})),
        Err("TypeError: argument should be a bytes-like object or ASCII string, not 'int'".into())
    );
    assert_eq!(
        kind(json!({"os_crypt": "x"})),
        Err("AttributeError: 'str' object has no attribute 'get'".into())
    );
    assert_eq!(
        kind(json!([])),
        Err("AttributeError: 'list' object has no attribute 'get'".into())
    );
    assert_eq!(kind(json!({"os_crypt": null})), Ok("no key".into()));
    assert_eq!(
        kind(json!({"os_crypt": {"encrypted_key": "\u{e9}"}})),
        Ok("unreadable".into())
    );
    let ready = |v: Value| pc::version_ready(&v).map_err(|e| e.line());
    assert_eq!(
        ready(json!(5)),
        Err("TypeError: the JSON object must be str, bytes or bytearray, not int".into())
    );
    assert_eq!(
        ready(json!("[1]")),
        Err("TypeError: list indices must be integers or slices, not str".into())
    );
}
