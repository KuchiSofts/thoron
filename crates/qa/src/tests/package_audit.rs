// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The tests of `audit()` in tools/release/tests/test_package_audit.py.

use crate::package_audit::audit;

const GOOD_WIN: [&str; 7] = [
    "Chrome-bin/thoron.exe",
    "Chrome-bin/chrome_proxy.exe",
    "Chrome-bin/158.0.8127.3000/chrome.dll",
    "Chrome-bin/158.0.8127.3000/Installer/setup.exe",
    "Chrome-bin/158.0.8127.3000/Locales/en-US.pak",
    "Chrome-bin/158.0.8127.3000/resources.pak",
    "Chrome-bin/158.0.8127.3000/chrome_elf.dll",
];
const GOOD_LINUX: [&str; 6] = [
    "opt/kuchisofts/thoron/thoron",
    "opt/kuchisofts/thoron/thoron-browser",
    "usr/bin/thoron-browser",
    "usr/share/applications/thoron-browser.desktop",
    "opt/kuchisofts/thoron/chromedriver",
    "opt/kuchisofts/thoron/locales/en-US.pak",
];

fn with(base: &[&'static str], more: &'static str) -> Vec<&'static str> {
    let mut all = base.to_vec();
    all.push(more);
    all
}

#[test]
fn test_clean_packages_pass() {
    assert_eq!(audit(&GOOD_WIN, "win").unwrap(), Vec::<String>::new());
    assert_eq!(audit(&GOOD_LINUX, "linux").unwrap(), Vec::<String>::new());
}

#[test]
fn test_bundled_widevine_is_refused() {
    for name in [
        "Chrome-bin/158.0.8127.3000/WidevineCdm/_platform_specific/win_x64/widevinecdm.dll",
        "opt/kuchisofts/thoron/WidevineCdm/_platform_specific/linux_x64/libwidevinecdm.so",
    ] {
        let problems = audit(&with(&GOOD_WIN, name), "win").unwrap();
        assert!(problems.iter().any(|p| p.contains("Widevine")), "{name}");
    }
}

#[test]
fn test_names_after_thorium_are_refused() {
    for name in [
        "Chrome-bin/thorium.exe",
        "Chrome-bin/158.0.8127.3000/thorium.ico",
        "usr/bin/thorium-browser",
        "opt/chromium.org/thorium/thorium",
    ] {
        assert!(!audit(&[name], "win").unwrap().is_empty(), "{name}");
    }
}

#[test]
fn test_upstream_only_tools_are_refused() {
    for name in [
        "Chrome-bin/thor_ver",
        "usr/bin/pak",
        "opt/kuchisofts/thoron/pak",
        "usr/bin/thorium-shell",
        "Chrome-bin/158.0.8127.3000/thorium_shell.exe",
        "opt/kuchisofts/thoron/content_shell.pak",
    ] {
        assert!(!audit(&[name], "linux").unwrap().is_empty(), "{name}");
    }
}

#[test]
fn test_the_program_must_be_there() {
    assert!(audit(&GOOD_WIN[1..], "win")
        .unwrap()
        .iter()
        .any(|p| p.contains("thoron.exe")));
    assert!(audit(&GOOD_LINUX[1..], "linux")
        .unwrap()
        .iter()
        .any(|p| p.contains("thoron")));
}

#[test]
fn test_credit_text_files_are_allowed() {
    // licence and credits files may name Thorium; they are text, not product names
    let names = with(&GOOD_WIN, "Chrome-bin/158.0.8127.3000/credits_thorium.html");
    assert_eq!(audit(&names, "win").unwrap(), Vec::<String>::new());
}

#[test]
fn test_paths_are_normalised_and_platforms_checked() {
    assert_eq!(
        audit(&[r".\Chrome-bin\thoron.exe", "  "], "win").unwrap(),
        Vec::<String>::new()
    );
    assert_eq!(
        audit(&["/opt/kuchisofts/thoron/thoron", "./usr/lib/thorium.so"], "linux").unwrap(),
        vec!["named after Thorium: usr/lib/thorium.so"]
    );
    assert!(audit(&[], "mac").is_err());
}
