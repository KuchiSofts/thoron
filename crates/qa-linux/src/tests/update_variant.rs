// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The tests of the variant `thoron-qa-linux linux-browser-update-check` checks a package as (ROADMAP P3.23): it
//! is the one the package tells itself, in every mode, and a package that tells none is refused on this PC, before
//! any machine. None starts a machine or a browser.

use std::path::{Path, PathBuf};

use thoron_qa::about_updater_states_check::test_key;
use thoron_release::portable_linux as pl;
use thoron_update_manifest as mf;

use super::browser_update::{package, packed, VARIANT};
use super::Temp;
use crate::browser_update::*;

const OLDER: &str = "160.0.8195.8001";
pub(super) const SSE4: &str = "linux-x64-sse4";

/// The manifest the stand-in serves from `www`, verified with the test key.
pub(super) fn manifest(www: &Path) -> thoron_common::pyjson::Value {
    let hosts = mf::Hosts::new(mf::DEFAULT_HOSTS).unwrap();
    mf::verify(
        &std::fs::read(www.join("update.json")).unwrap(),
        &std::fs::read(www.join("update.json.sig")).unwrap(),
        &mf::public_key_of(&test_key()),
        &hosts,
    )
    .unwrap()
}

/// The variants the manifest names packages for.
pub(super) fn variants_of(data: &thoron_common::pyjson::Value) -> Vec<String> {
    match data.get("packages") {
        Some(thoron_common::pyjson::Value::Map(packages)) => {
            packages.keys().map(|name| name.to_string_lossy()).collect()
        }
        _ => Vec::new(),
    }
}

pub(super) fn names_in(folder: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(folder)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

/// A command line that names `archive` and nothing that is there.
fn options(archive: &Path) -> Options {
    Options {
        archive: archive.to_path_buf(),
        deb: PathBuf::from("no.deb"),
        root: PathBuf::from("no-machines"),
        work: PathBuf::from("no-work"),
        machine: MACHINE.to_string(),
        manifest_key: None,
        per_user: false,
        scheduled: false,
        case: None,
        linux_tools: PathBuf::from("no-tools"),
        previous: None,
        evidence: None,
    }
}

fn asked(given: &[&str]) -> Option<String> {
    refusal(&|name| given.contains(&name))
}

#[test]
fn a_package_says_its_version_and_its_variant() {
    let tmp = Temp::new("package-of");
    let found = package_of(&packed(&tmp.path().join("p.tar.xz"), OLDER, Some(SSE4), false)).unwrap();
    assert_eq!((found.version.as_str(), found.variant.as_str()), (OLDER, SSE4));
    let found = package_of(&package(&tmp.path().join("a.tar.xz"), true)).unwrap();
    assert_eq!(found.variant, VARIANT);
    for variant in pl::VARIANT_NAMES {
        let archive = packed(&tmp.path().join("each.tar.xz"), OLDER, Some(*variant), false);
        assert_eq!(package_of(&archive).unwrap().variant, *variant);
    }
}

#[test]
fn a_package_without_its_variant_file_is_refused() {
    let tmp = Temp::new("no-variant");
    let archive = packed(&tmp.path().join("bare.tar.xz"), OLDER, None, false);
    let error = package_of(&archive).unwrap_err().to_string();
    assert_eq!(
        error,
        "bare.tar.xz has no ThoronPortable/variant, so the variant its copies ask the manifest for is not known"
    );
    // no run is prepared from it, whatever the mode
    let folder = tmp.path().join("m");
    for script in [
        SCRIPT,
        BADGE_SCRIPT,
        TWO_SCRIPT,
        CRASHED_SCRIPT,
        QUESTION_SCRIPT,
        GO_BACK_SCRIPT,
    ] {
        let error = prepare_with(&archive, &folder, &test_key(), script).unwrap_err();
        assert!(error.to_string().contains("has no ThoronPortable/variant"), "{error}");
        assert!(!folder.exists());
    }
}

#[test]
fn a_variant_the_portable_tool_does_not_know_is_refused() {
    let tmp = Temp::new("unknown-variant");
    for variant in ["linux-x64-avx512", "win-x64-avx2", "", "linux-x64-avx2 linux-x64-sse4"] {
        let archive = packed(&tmp.path().join("odd.tar.xz"), OLDER, Some(variant), false);
        let error = package_of(&archive).unwrap_err().to_string();
        assert_eq!(
            error,
            format!(
                "odd.tar.xz: ThoronPortable/variant says {variant:?}, which is none of the variants a Linux \
                 package is made for (linux-arm64-armv8, linux-x64-avx2, linux-x64-sse4)"
            )
        );
        assert!(prepare(&archive, &tmp.path().join("m"), &test_key()).is_err());
    }
}

/// Every mode that serves a manifest names the package's own variant in it, and names its update `.zip` for it: a
/// copy asks for its variant, and is offered nothing under another.
#[test]
fn the_variant_of_an_sse4_package_reaches_the_manifest_in_every_mode() {
    let tmp = Temp::new("sse4-manifest");
    let archive = packed(&tmp.path().join("old.tar.xz"), OLDER, Some(SSE4), false);
    for (n, (script, releases)) in [
        (SCRIPT, vec!["www"]),
        (BADGE_SCRIPT, vec!["www"]),
        (TWO_SCRIPT, vec!["www"]),
        (CRASHED_SCRIPT, vec!["www", "www-after"]),
        (QUESTION_SCRIPT, vec!["www"]),
    ]
    .into_iter()
    .enumerate()
    {
        let folder = tmp.path().join(format!("m{n}"));
        prepare_with(&archive, &folder, &test_key(), script).unwrap();
        for release in releases {
            let www = folder.join(release);
            let data = manifest(&www);
            assert_eq!(variants_of(&data), [SSE4], "{release}");
            let version = data.get("version").and_then(|v| v.as_str()).unwrap().to_string();
            let zip_name = format!("thoron-{version}-{SSE4}-update.zip");
            assert_eq!(
                names_in(&www),
                [zip_name.as_str(), "update.json", "update.json.sig"],
                "{release}"
            );
            let url = data
                .get("packages")
                .and_then(|p| p.get(SSE4))
                .and_then(|v| v.get("portable"))
                .and_then(|p| p.get("full"))
                .and_then(|f| f.get("url"))
                .and_then(|u| u.as_str())
                .unwrap();
            assert!(url.ends_with(&format!("/{zip_name}")), "{url}");
        }
    }
    // the way back drives no update: its two later packages are made of an SSE4 package as of any other
    let folder = tmp.path().join("back");
    let (older, newer, _) = prepare_with(&archive, &folder, &test_key(), GO_BACK_SCRIPT).unwrap();
    assert_eq!((older.as_str(), newer.as_str()), (OLDER, "161.0.8195.8001"));
    for name in ["minor.tar.xz", "major.tar.xz"] {
        assert_eq!(package_of(&folder.join(name)).unwrap().variant, SSE4);
    }
}

#[test]
fn what_was_refused_before_is_refused_in_the_same_words() {
    let needs = "--scheduled needs --per-user: only the per-user install has the timer";
    assert_eq!(asked(&["--scheduled"]).as_deref(), Some(needs));
    let one = "--per-user, --badge, --two-at-once, --crashed-starts, --profile-question and --go-back are runs of \
               their own: give one of them";
    assert_eq!(asked(&["--badge", "--go-back"]).as_deref(), Some(one));
    let cases = [
        "--badge",
        "--two-at-once",
        "--crashed-starts",
        "--profile-question",
        "--go-back",
    ];
    for case in cases {
        assert_eq!(asked(&["--per-user", case]).as_deref(), Some(one), "{case}");
        // each is a run of its own, with either key
        assert_eq!(asked(&[case]), None, "{case}");
        assert_eq!(asked(&[case, "--manifest-key"]), None, "{case}");
    }
    for good in [&[][..], &["--per-user"], &["--per-user", "--scheduled"]] {
        assert_eq!(asked(good), None, "{good:?}");
    }
}

#[test]
fn a_run_is_held_to_its_package_before_any_machine() {
    let tmp = Temp::new("settled");
    let none = |_: &str| false;
    let archive = packed(&tmp.path().join("this.tar.xz"), OLDER, Some(SSE4), false);
    assert!(settled(&none, &options(&archive)).is_ok());
    let bare = packed(&tmp.path().join("bare.tar.xz"), OLDER, None, false);
    let error = settled(&none, &options(&bare)).unwrap_err().to_string();
    assert!(
        error.starts_with("bare.tar.xz has no ThoronPortable/variant"),
        "{error}"
    );
    let odd = packed(&tmp.path().join("odd.tar.xz"), OLDER, Some("linux-x64-avx512"), false);
    assert!(settled(&none, &options(&odd)).is_err());
    assert!(settled(&none, &options(&tmp.path().join("none.tar.xz"))).is_err());
    // the options are settled first: a refused mix of them is said, whatever the package is
    let refused = settled(&|name| name == "--scheduled", &options(&bare)).unwrap_err();
    assert!(
        refused.to_string().starts_with("--scheduled needs --per-user"),
        "{refused}"
    );
}
