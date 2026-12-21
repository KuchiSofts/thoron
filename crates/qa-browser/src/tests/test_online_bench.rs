// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The tests of `thoron-qa-browser online-bench`: the parts of the benchmark that do not need a browser or the network.

use std::fs;
use std::path::{Path, PathBuf};

use super::{assert_almost, Temp};
use crate::online_bench as ob;
use thoron_qa::setting::{Setting, FLAGS_FILE};

fn settings_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("tools")
        .join("qa")
        .join("settings")
}

#[test]
fn test_the_first_number_is_the_score() {
    assert_eq!(ob::score_of("23.4"), Some(23.4));
    assert_eq!(ob::score_of("1,234.5 ± 2.1"), Some(1234.5)); // a comma groups thousands
    assert_eq!(ob::score_of("312.07 ± 1.3"), Some(312.07));
    assert_eq!(ob::score_of("Score: 1612"), Some(1612.0));
    assert_eq!(ob::score_of(""), None);
    assert_eq!(ob::score_of("Running..."), None);
}

#[test]
fn test_the_three_suites() {
    let mut names: Vec<&str> = ob::SUITES.iter().map(|(name, _)| *name).collect();
    names.sort();
    assert_eq!(names, ["jetstream2", "motionmark", "speedometer3"]);
    assert_eq!(names, ob::SUITE_NAMES);
    for (_, suite) in &ob::SUITES {
        assert!(suite.url.starts_with("https://browserbench.org/"));
    }
}

#[test]
fn test_a_covered_window_is_not_slowed_down() {
    assert!(ob::KEEP_RENDERING.contains(&"--disable-backgrounding-occluded-windows"));
    assert!(ob::KEEP_RENDERING.contains(&"--disable-renderer-backgrounding"));
}

#[test]
fn test_summary() {
    let s = ob::summarise(&[10.0, 11.0, 12.0]);
    assert_eq!((s["median"].as_f64(), s["runs"].as_i64()), (Some(11.0), Some(3)));
    assert_almost(s["spread_pct"].as_f64().unwrap(), 18.2, 1);
}

#[test]
fn test_q15_settings_load_check_and_merge_with_keep_rendering() {
    let dir = settings_dir();
    let scratch = Temp::new("q15-settings");
    let browser = scratch.0.join("thoron.exe");
    let profile = scratch.0.join("profile");
    let base = ob::suite_args(&browser, &profile, "https://browserbench.org/Speedometer3.0/");

    let code_cache_off = Setting::read(&dir.join("code-cache-off.json")).unwrap();
    assert_eq!(code_cache_off.name, "code-cache-off");
    ob::check_setting(&browser, &code_cache_off).unwrap();
    let args = code_cache_off.args(&base).unwrap();
    assert!(args.iter().any(|a| a == "--v8-cache-options=none"));
    assert_eq!(args.iter().filter(|a| a.starts_with("--disable-features=")).count(), 1);
    assert!(code_cache_off.record().is_some());

    let inline_cache = Setting::read(&dir.join("inline-script-cache.json")).unwrap();
    assert_eq!(inline_cache.name, "inline-script-cache");
    ob::check_setting(&browser, &inline_cache).unwrap();
    let args = inline_cache.args(&base).unwrap();
    assert!(args.iter().any(|a| a == "--enable-features=InlineScriptCache"));
    assert!(args
        .iter()
        .any(|a| a == "--disable-features=CalculateNativeWinOcclusion"));
    assert!(inline_cache.record().is_some());

    let hints_off = Setting::read(&dir.join("local-compile-hints-off.json")).unwrap();
    assert_eq!(hints_off.name, "local-compile-hints-off");
    ob::check_setting(&browser, &hints_off).unwrap();
    let args = hints_off.args(&base).unwrap();
    // Merged with KEEP_RENDERING's --disable-features=CalculateNativeWinOcclusion into one switch.
    let disable_flags: Vec<&String> = args.iter().filter(|a| a.starts_with("--disable-features=")).collect();
    assert_eq!(disable_flags.len(), 1);
    assert_eq!(
        disable_flags[0],
        "--disable-features=CalculateNativeWinOcclusion,LocalCompileHints"
    );
    assert!(hints_off.record().is_some());
}

#[test]
fn test_q15_conflicting_v8_cache_switch_and_flags_file_are_refused() {
    let dir = settings_dir();
    let scratch = Temp::new("q15-refuse");
    let browser = scratch.0.join("thoron.exe");
    let work = scratch.0.join("work");

    // Passing a second --v8-cache-options with a different value on top of code-cache-off stops online-bench before
    // creating --work on every platform.
    let conflict = Setting::read(&dir.join("code-cache-off.json"))
        .unwrap()
        .with_switches(&["--v8-cache-options=code".to_string()])
        .unwrap();
    let err = ob::check_setting(&browser, &conflict).unwrap_err();
    assert!(err.to_string().contains("--v8-cache-options"), "{err}");
    let conflict_opts = ob::Options {
        browser: browser.clone(),
        label: "Thoron".into(),
        work: work.clone(),
        runs: 1,
        suites: vec!["speedometer3".into()],
        json: None,
        setting: conflict,
    };
    let (mut out, mut err_buf) = (Vec::new(), Vec::new());
    let code = ob::main(&conflict_opts, &mut out, &mut err_buf);
    assert_ne!(code, 0);
    assert!(!work.exists());
    let err_text = String::from_utf8_lossy(&err_buf);
    assert!(err_text.contains("--v8-cache-options"), "{err_text}");

    // On Windows, a thoron-flags.conf beside the browser stops online-bench before creating --work.
    #[cfg(windows)]
    {
        fs::write(scratch.0.join(FLAGS_FILE), "--v8-cache-options=code\n").unwrap();
        let clean = Setting::read(&dir.join("local-compile-hints-off.json")).unwrap();
        let opts = ob::Options {
            browser: browser.clone(),
            label: "Thoron".into(),
            work: work.clone(),
            runs: 1,
            suites: vec!["speedometer3".into()],
            json: None,
            setting: clean,
        };
        let (mut out, mut err_buf) = (Vec::new(), Vec::new());
        let code = ob::main(&opts, &mut out, &mut err_buf);
        assert_ne!(code, 0);
        assert!(!work.exists());
        let err_text = String::from_utf8_lossy(&err_buf);
        assert!(err_text.contains(FLAGS_FILE), "{err_text}");
    }

    // On Linux, thoron-flags.conf is read from $XDG_CONFIG_HOME/thoron rather than beside the browser.
    #[cfg(not(windows))]
    {
        let xdg = scratch.0.join("xdg");
        let flags = xdg.join("thoron").join(FLAGS_FILE);
        fs::create_dir_all(flags.parent().unwrap()).unwrap();
        fs::write(&flags, "--v8-cache-options=code\n").unwrap();
        let found = thoron_qa::setting::flags_files_with(&browser, |name| {
            (name == "XDG_CONFIG_HOME").then(|| xdg.as_os_str().to_os_string())
        });
        assert_eq!(found, vec![flags]);
    }
}
