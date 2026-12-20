// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! What a Thoron package may contain (ROADMAP P2.6, P2.20, P2.21).

use super::support::{arg, put, run, Temp};
use crate::package_audit as pa;

const GOOD_WIN: &[&str] = &[
    "Chrome-bin/thoron.exe",
    "Chrome-bin/chrome_proxy.exe",
    "Chrome-bin/158.0.8127.3000/chrome.dll",
    "Chrome-bin/158.0.8127.3000/Installer/setup.exe",
    "Chrome-bin/158.0.8127.3000/Locales/en-US.pak",
    "Chrome-bin/158.0.8127.3000/resources.pak",
    "Chrome-bin/158.0.8127.3000/chrome_elf.dll",
];
const GOOD_LINUX: &[&str] = &[
    "opt/kuchisofts/thoron/thoron",
    "opt/kuchisofts/thoron/thoron-browser",
    "usr/bin/thoron-browser",
    "usr/share/applications/thoron-browser.desktop",
    "opt/kuchisofts/thoron/chromedriver",
    "opt/kuchisofts/thoron/locales/en-US.pak",
];

fn with(base: &[&str], more: &[&str]) -> Vec<String> {
    base.iter().chain(more).map(|s| s.to_string()).collect()
}

#[test]
fn test_clean_packages_pass() {
    assert_eq!(pa::audit(GOOD_WIN, "win"), Vec::<String>::new());
    assert_eq!(pa::audit(GOOD_LINUX, "linux"), Vec::<String>::new());
}

#[test]
fn test_bundled_widevine_is_refused() {
    for name in [
        "Chrome-bin/158.0.8127.3000/WidevineCdm/_platform_specific/win_x64/widevinecdm.dll",
        "opt/kuchisofts/thoron/WidevineCdm/_platform_specific/linux_x64/libwidevinecdm.so",
    ] {
        let problems = pa::audit(&with(GOOD_WIN, &[name]), "win");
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
        assert!(!pa::audit(&[name], "win").is_empty(), "{name}");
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
        assert!(!pa::audit(&[name], "linux").is_empty(), "{name}");
    }
}

#[test]
fn test_content_shell_resources_are_refused_on_windows() {
    // only test builds make them (ROADMAP P2.33)
    for name in [
        "Chrome-bin/158.0.8127.3000/content_shell.pak",
        "Chrome-bin/158.0.8127.3000/shell_resources.pak",
        "Chrome-bin/158.0.8127.3000/ui_resources_100_percent.pak",
        "Chrome-bin/158.0.8127.3000/content_resources.pak",
        "Chrome-bin/158.0.8127.3000/ui_test.pak",
    ] {
        assert!(!pa::audit(&with(GOOD_WIN, &[name]), "win").is_empty(), "{name}");
    }
    // the Linux package needs this one
    let linux = with(GOOD_LINUX, &["opt/kuchisofts/thoron/ui_resources_100_percent.pak"]);
    assert_eq!(pa::audit(&linux, "linux"), Vec::<String>::new());
}

#[test]
fn test_the_program_must_be_there() {
    assert!(pa::audit(&GOOD_WIN[1..], "win")
        .iter()
        .any(|p| p.contains("thoron.exe")));
    assert!(pa::audit(&GOOD_LINUX[1..], "linux")
        .iter()
        .any(|p| p.contains("thoron")));
}

#[test]
fn test_credit_text_files_are_allowed() {
    // licence and credits files may name Thorium; they are text, not product names
    let names = with(GOOD_WIN, &["Chrome-bin/158.0.8127.3000/credits_thorium.html"]);
    assert_eq!(pa::audit(&names, "win"), Vec::<String>::new());
}

#[test]
fn test_7z_listing_is_parsed() {
    let listing = concat!(
        "7-Zip 25.01\n\nListing archive: chrome.7z\n\n--\nPath = chrome.7z\nType = 7z\n\n----------\n",
        "Path = Chrome-bin\nFolder = +\n\nPath = Chrome-bin\\thoron.exe\nFolder = -\nSize = 10\n\n",
        "Path = Chrome-bin\\158.0.8127.3000\\chrome.dll\nFolder = -\n"
    );
    assert_eq!(
        pa::parse_7z_listing(listing).unwrap(),
        vec![
            "Chrome-bin",
            "Chrome-bin/thoron.exe",
            "Chrome-bin/158.0.8127.3000/chrome.dll"
        ]
    );
}

#[test]
fn test_cli_on_a_folder() {
    let root = Temp::new("audit");
    for n in GOOD_WIN {
        put(&root.join(n), b"x");
    }
    assert_eq!(run(pa::main, &["--dir", &arg(root.path()), "--platform", "win"]).0, 0);
    put(&root.join("Chrome-bin/thor_ver"), b"x");
    assert_eq!(run(pa::main, &["--dir", &arg(root.path()), "--platform", "win"]).0, 1);
}

#[test]
fn test_paths_are_normalised_and_platforms_checked() {
    // from thoron-qa's copy (the Linux package check's)
    assert_eq!(
        pa::audit(&[r".\Chrome-bin\thoron.exe", "  "], "win"),
        Vec::<String>::new()
    );
    assert_eq!(
        pa::audit(&["/opt/kuchisofts/thoron/thoron", "./usr/lib/thorium.so"], "linux"),
        vec!["named after Thorium: usr/lib/thorium.so"]
    );
    assert_eq!(
        pa::audit_checked::<&str>(&[], "mac").unwrap_err(),
        "unknown platform 'mac'"
    );
    assert_eq!(pa::audit_checked(&["Chrome-bin/thoron.exe"], "win"), Ok(Vec::new()));
}

#[test]
fn test_7z_failure_text_as_python_reads_it() {
    // text=True made "\r\n" one character before the 200 were counted
    let stderr = format!("boom\r\n{}\r\n", "y".repeat(250));
    let said = pa::failure_text(stderr.as_bytes());
    assert_eq!(said, format!("boom\n{}", "y".repeat(195)));
    assert_eq!(pa::failure_text(b"  only\r\n"), "only");
}

#[cfg(windows)]
#[test]
fn test_a_program_that_is_not_there_in_python_words() {
    // Python leaves out the trailing dot of the system's message
    let error = std::io::Error::from_raw_os_error(2);
    assert_eq!(
        crate::run::spawn_error(&error, "7z"),
        "[WinError 2] The system cannot find the file specified"
    );
}

#[test]
fn test_a_program_on_no_folder_of_path_in_python_words() {
    // Rust's own search of PATH says "program not found" without a code of the system; Python had the system's
    let error = std::io::Error::new(std::io::ErrorKind::NotFound, "program not found");
    let said = crate::run::spawn_error(&error, "7z");
    if cfg!(windows) {
        assert_eq!(said, "[WinError 2] The system cannot find the file specified");
    } else {
        assert_eq!(said, "[Errno 2] No such file or directory: '7z'");
    }
    let missing = crate::run::output(&["thoron-no-such-program-anywhere".to_string()], None)
        .err()
        .unwrap();
    assert!(
        missing.starts_with(if cfg!(windows) { "[WinError 2] " } else { "[Errno 2] " }),
        "{missing}"
    );
}

#[test]
fn test_a_dotted_or_dotless_i_matches_as_in_python() {
    // re.IGNORECASE of Python takes U+0130 and U+0131 for `i`: such names are found as Python found them
    let names: Vec<String> = [
        "thoron.exe",
        "thor\u{130}um.dll",
        "lib/thor\u{131}um.so",
        "W\u{130}DEVINE/x.dll",
        "credits/thorium_l\u{131}cense.txt",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    assert_eq!(
        pa::audit(&names, "win"),
        vec![
            "named after Thorium: thor\u{130}um.dll".to_string(),
            "named after Thorium: lib/thor\u{131}um.so".to_string(),
            "Widevine must not be bundled: W\u{130}DEVINE/x.dll".to_string(),
        ]
    );
    assert_eq!(crate::py::ignorecase("ap\u{130}-ms-w\u{131}n"), "api-ms-win");
}

#[test]
fn test_files_of_another_version_are_found_by_name() {
    const REMEDY: &str = "delete the *.manifest of other versions from the out folder, delete chrome.7z there, and \
                          build mini_installer again";
    let version = "158.0.8127.3000";
    // the build's own folder and manifest, and names that only look like a version
    let clean = with(
        GOOD_WIN,
        &[
            "Chrome-bin/158.0.8127.3000/158.0.8127.3000.manifest",
            "Chrome-bin/158.0.8127.3000/chrome.dll.manifest",
            "Chrome-bin/158.0.8127.3000/1.2.3.manifest",
            "Chrome-bin/158.0.8127.3000/Extensions/1.2.3.4_0/manifest.json",
            "Chrome-bin/158.0.8127.3000/notes-158.0.8127.2900.manifest",
        ],
    );
    assert_eq!(pa::other_versions(&clean, version), Vec::<String>::new());
    assert_eq!(pa::other_versions(&Vec::<String>::new(), version), Vec::<String>::new());
    // an out folder used for one release after the other: the installer's file list took every manifest
    let mut reused = clean.clone();
    reused.extend(with(
        &[],
        &[
            "Chrome-bin/158.0.8127.3000/158.0.8127.2900.manifest",
            "Chrome-bin\\158.0.8127.3000\\158.0.8127.3001.MANIFEST",
        ],
    ));
    assert_eq!(
        pa::other_versions(&reused, version),
        [
            format!(
                "Chrome-bin/158.0.8127.3000/158.0.8127.2900.manifest is the manifest of another version \
                 (158.0.8127.2900; this build is 158.0.8127.3000): {REMEDY}"
            ),
            format!(
                "Chrome-bin/158.0.8127.3000/158.0.8127.3001.MANIFEST is the manifest of another version \
                 (158.0.8127.3001; this build is 158.0.8127.3000): {REMEDY}"
            ),
        ]
    );
    // a second version folder, and a folder that is all another version's: each is named once
    let two = with(
        GOOD_WIN,
        &[
            "Chrome-bin/158.0.8127.2900/chrome.dll",
            "Chrome-bin/158.0.8127.2900/Locales/en-US.pak",
            "Chrome-bin/158.0.8127.2900/158.0.8127.2900.manifest",
        ],
    );
    assert_eq!(
        pa::other_versions(&two, version),
        [
            format!("Chrome-bin/158.0.8127.2900/ is the folder of another version (this build is 158.0.8127.3000): {REMEDY}"),
            format!(
                "Chrome-bin/158.0.8127.2900/158.0.8127.2900.manifest is the manifest of another version \
                 (158.0.8127.2900; this build is 158.0.8127.3000): {REMEDY}"
            ),
        ]
    );
    // a browser folder's own names, which begin at the version folder
    assert_eq!(
        pa::other_versions(&["thoron.exe", "158.0.8127.3000/chrome.dll"], "158.0.8127.3001"),
        [format!(
            "158.0.8127.3000/ is the folder of another version (this build is 158.0.8127.3001): {REMEDY}"
        )]
    );
}
