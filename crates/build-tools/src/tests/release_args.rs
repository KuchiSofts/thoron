// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The tests of `thoron-build release-args`: Thoron's release build configuration (ROADMAP P2.17).

use std::collections::BTreeSet;

use super::{strings, write, Temp};
use crate::py;
use crate::release_args as ra;

/// Excerpt of upstream's other/AVX2/win_AVX2_args.gn (gz83 efc0fff).
const UPSTREAM_WIN: &str = "thorium_x86_profile = \"avx2_fma\"
target_os = \"win\"
is_official_build = true
disable_fieldtrial_testing_config = true
enable_reporting = false
enable_widevine = true
bundle_widevine_cdm = true
enable_cdm_storage_id = true
enable_rlz = true # promo
enable_hangout_services_extension = false
chrome_pgo_phase = 2
";
const UPSTREAM_LINUX: &str = "thorium_x86_profile = \"avx2_fma\"
target_os = \"linux\"
enable_reporting = false
enable_widevine = true
bundle_widevine_cdm = true
enable_hangout_services_extension = false
disable_fieldtrial_testing_config = true
";

fn value(args: &[(String, String)], name: &str) -> String {
    args.iter()
        .find(|(n, _)| n == name)
        .map(|(_, v)| v.clone())
        .unwrap_or_default()
}

#[test]
fn test_privacy_overrides_win() {
    let args = ra::parse(&ra::compose(UPSTREAM_WIN, "win", "upstream win_AVX2_args.gn").unwrap()).unwrap();
    assert_eq!(value(&args, "enable_rlz"), "false");
    assert_eq!(value(&args, "enable_cdm_storage_id"), "false");
    assert_eq!(value(&args, "bundle_widevine_cdm"), "false");
    assert_eq!(value(&args, "use_official_google_api_keys"), "false"); // added: upstream does not set it
    assert_eq!(value(&args, "enable_widevine"), "true");
    assert_eq!(value(&args, "enable_reporting"), "false");
}

#[test]
fn test_other_upstream_args_are_kept_unchanged_and_in_order() {
    let out = ra::compose(UPSTREAM_WIN, "win", "upstream").unwrap();
    let lines: Vec<&str> = py::splitlines(&out)
        .into_iter()
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .collect();
    assert_eq!(lines[0], "thorium_x86_profile = \"avx2_fma\"");
    assert!(lines.contains(&"chrome_pgo_phase = 2"));
    let at = |l: &str| lines.iter().position(|x| *x == l).unwrap();
    assert!(at("target_os = \"win\"") < at("chrome_pgo_phase = 2"));
}

#[test]
fn test_every_decision_carries_its_reason_on_its_line() {
    let out = ra::compose(UPSTREAM_WIN, "win", "upstream").unwrap();
    for d in ra::decisions("win").unwrap() {
        let line = py::splitlines(&out)
            .into_iter()
            .find(|l| l.starts_with(&format!("{} = ", d.name)))
            .unwrap();
        assert!(line.contains("# Thoron: "), "{}", d.name);
        assert!(line.contains(py::head(d.reason, 30)), "{}", d.name);
    }
}

#[test]
fn test_linux_gets_the_same_privacy_values() {
    let args = ra::parse(&ra::compose(UPSTREAM_LINUX, "linux", "upstream AVX2_args.gn").unwrap()).unwrap();
    assert_eq!(value(&args, "bundle_widevine_cdm"), "false");
    assert_eq!(value(&args, "enable_rlz"), "false");
    assert_eq!(value(&args, "use_official_google_api_keys"), "false");
}

/// Design 7.6a, call 1 (ROADMAP P3.27): Chromium's downgrade handling is off on every platform, and an args file
/// that leaves it on is refused.
#[test]
fn test_downgrade_processing_is_off_and_required() {
    for (upstream, platform) in [(UPSTREAM_WIN, "win"), (UPSTREAM_LINUX, "linux")] {
        let composed = ra::compose(upstream, platform, "u").unwrap();
        assert_eq!(
            value(&ra::parse(&composed).unwrap(), "enable_downgrade_processing"),
            "false"
        );
        let on = composed.replace(
            "enable_downgrade_processing = false",
            "enable_downgrade_processing = true",
        );
        let problems = ra::check(&on, platform).unwrap();
        assert_eq!(problems.len(), 1, "{platform}");
        assert!(
            problems[0].starts_with("enable_downgrade_processing must be false"),
            "{}",
            problems[0]
        );
        let unset: String = py::splitlines(&composed)
            .into_iter()
            .filter(|l| !l.starts_with("enable_downgrade_processing"))
            .map(|l| format!("{l}\n"))
            .collect();
        assert!(ra::check(&unset, platform).unwrap().join("\n").contains("found unset"));
    }
}

#[test]
fn test_idempotent() {
    let once = ra::compose(UPSTREAM_WIN, "win", "upstream").unwrap();
    assert_eq!(ra::compose(&once, "win", "upstream").unwrap(), once);
}

#[test]
fn test_header_names_the_source_and_the_tool() {
    let out = ra::compose(UPSTREAM_WIN, "win", "gz83 efc0fff other/AVX2/win_AVX2_args.gn").unwrap();
    let first = py::splitlines(&out)[0];
    assert!(first.contains("gz83 efc0fff other/AVX2/win_AVX2_args.gn"));
    // the tool that writes it (the Python script before it moved to Rust)
    assert!(first.contains("thoron-build release-args"));
}

#[test]
fn test_unknown_platform_raises() {
    assert!(ra::compose(UPSTREAM_WIN, "mac", "upstream").is_err_and(|f| f.is("ArgsError")));
}

#[test]
fn test_duplicate_upstream_arg_raises() {
    let failure = ra::compose(&format!("{UPSTREAM_WIN}enable_rlz = true\n"), "win", "upstream").unwrap_err();
    assert!(failure.is("ArgsError"));
    assert!(failure.message.contains("enable_rlz"));
}

#[test]
fn test_composed_args_pass() {
    assert_eq!(
        ra::check(&ra::compose(UPSTREAM_WIN, "win", "u").unwrap(), "win").unwrap(),
        Vec::<String>::new()
    );
    assert_eq!(
        ra::check(&ra::compose(UPSTREAM_LINUX, "linux", "u").unwrap(), "linux").unwrap(),
        Vec::<String>::new()
    );
}

#[test]
fn test_upstream_args_fail_with_named_problems() {
    let problems = ra::check(UPSTREAM_WIN, "win").unwrap().join("\n");
    for name in [
        "enable_rlz",
        "enable_cdm_storage_id",
        "bundle_widevine_cdm",
        "use_official_google_api_keys",
    ] {
        assert!(problems.contains(name), "{name}");
    }
}

#[test]
fn test_google_api_keys_are_refused() {
    let args = ra::compose(UPSTREAM_WIN, "win", "u").unwrap() + "google_api_key = \"AIzaSyExample\"\n";
    assert!(ra::check(&args, "win")
        .unwrap()
        .iter()
        .any(|p| p.contains("google_api_key")));
}

#[test]
fn test_empty_google_api_key_is_fine() {
    let args = ra::compose(UPSTREAM_WIN, "win", "u").unwrap() + "google_default_client_id = \"\"\n";
    assert_eq!(ra::check(&args, "win").unwrap(), Vec::<String>::new());
}

#[test]
fn test_cli_compose_then_check() {
    let tmp = Temp::new("thoron-test-");
    let (up, out) = (tmp.path().join("win_AVX2_args.gn"), tmp.path().join("args.gn"));
    write(&up, py::platform_newlines(UPSTREAM_WIN));
    let (up, out_text) = (up.to_string_lossy().into_owned(), out.to_string_lossy().into_owned());
    let prog = "thoron-build release-args";
    let compose = strings(&[
        "compose",
        "--upstream",
        &up,
        "--platform",
        "win",
        "--source",
        "u",
        "--out",
        &out_text,
    ]);
    assert_eq!(ra::main(prog, &compose), 0);
    assert!(!std::fs::read(&out).unwrap().contains(&b'\r')); // LF line ends, as Python wrote them
    assert_eq!(
        ra::main(prog, &strings(&["check", "--args", &out_text, "--platform", "win"])),
        0
    );
    assert_eq!(
        ra::main(prog, &strings(&["check", "--args", &up, "--platform", "win"])),
        1
    );
    assert_eq!(
        ra::main(prog, &strings(&["check", "--args", &up, "--platform", "mac"])),
        2
    );
}

#[test]
fn test_reasons_are_plain_and_house_style() {
    for d in ra::DECISIONS {
        assert!(d.reason.chars().next().is_some_and(char::is_uppercase), "{}", d.name);
        assert!(!d.reason.contains('\u{2014}'));
        assert!(!d.reason.contains('\u{2013}'));
        assert!(!d.reason.contains('\n'));
    }
}

#[test]
fn test_no_decision_is_listed_twice_per_platform() {
    for platform in ra::PLATFORMS {
        let names: Vec<&str> = ra::decisions(platform).unwrap().iter().map(|d| d.name).collect();
        let unique: BTreeSet<&str> = names.iter().copied().collect();
        assert_eq!(names.len(), unique.len(), "{platform}");
    }
}
