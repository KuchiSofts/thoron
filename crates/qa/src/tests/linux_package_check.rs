// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The tests of `thoron-qa linux-package-check`: the reading of a machine's results.

use std::path::Path;

use thoron_common::pyjson::json;

use super::Temp;
use crate::files;
use crate::linux_package_check::*;

const SANDBOX: &str = "Sandbox Status
Layer 1 Sandbox  Namespace
PID namespaces  Yes
Network namespaces  Yes
Seccomp-BPF sandbox  Yes
Seccomp-BPF sandbox supports TSYNC  Yes
Ptrace Protection  Yes
You are adequately sandboxed.";

fn good() -> Vec<(&'static str, String)> {
    let files_txt = "/.\n/opt\n/opt/kuchisofts/thoron\n/opt/kuchisofts/thoron/thoron\n\
                     /opt/kuchisofts/thoron/resources.pak\n/usr/share/applications/thoron.desktop\n\
                     /usr/share/doc/thoron-browser/copyright\n";
    [
        ("reached", "done"),
        ("install_exit", "0"),
        ("upstream_exit", "0"),
        ("upgrade_exit", "0"),
        ("lintian_exit", "0"),
        ("files.txt", files_txt),
        ("upstream-files.txt", "/.\n/opt\n/opt/chromium.org/thorium/thorium\n/usr/share/applications/thorium-browser.desktop\n"),
        (
            "regular-files.txt",
            "/opt/kuchisofts/thoron/thoron\n/opt/kuchisofts/thoron/resources.pak\n/usr/share/applications/thoron.desktop\n",
        ),
        ("upstream-regular-files.txt", "/opt/chromium.org/thorium/thorium\n/usr/share/applications/thorium-browser.desktop\n"),
        ("which-thoron.txt", "/usr/bin/thoron"),
        ("which-thorium.txt", "/usr/bin/thorium-browser"),
        ("desktop.txt", "thoron.desktop\nthorium-browser.desktop\n"),
        ("thoron-ran", "running"),
        ("thorium-ran", "running"),
        ("thoron-again-ran", "running"),
        ("config-dirs.txt", "thoron\nthorium\n"),
        ("sandbox.txt", SANDBOX),
        ("lintian.txt", "W: a warning only\n"),
        ("version.txt", "158.0.8127.6504-1"),
        ("version-after.txt", "158.0.8127.6504-1+upgradetest1"),
        ("profile-made", "yes"),
        ("profile-kept", "same"),
        ("remove_exit", "0"),
        ("after-remove.txt", "profile"),
    ]
    .into_iter()
    .map(|(k, v)| (k, v.to_string()))
    .collect()
}

fn good_file(name: &str) -> String {
    good().into_iter().find(|(k, _)| *k == name).map(|(_, v)| v).unwrap()
}

/// Files of the results changed for a case (None: the file is not there).
type Changes<'a> = Vec<(&'a str, Option<&'a str>)>;

/// The findings of a machine whose results are the good ones with `changes` (None: the file is not there).
fn found(changes: &[(&str, Option<&str>)], online: bool) -> Problems {
    let tmp = Temp::new("linux-found");
    let mut all: Vec<(String, Option<String>)> = good().into_iter().map(|(k, v)| (k.to_string(), Some(v))).collect();
    for (k, v) in changes {
        all.retain(|(name, _)| name != k);
        all.push((k.to_string(), v.map(String::from)));
    }
    for (name, text) in all {
        if let Some(text) = text {
            files::write_text(&tmp.path().join(name), &text).unwrap();
        }
    }
    problems(tmp.path(), online)
}

fn step<'a>(found: &'a Problems, name: &str) -> &'a Vec<String> {
    &found
        .iter()
        .find(|(s, _)| s == name)
        .unwrap_or_else(|| panic!("no step {name}"))
        .1
}

#[test]
fn test_a_good_machine_passes() {
    let f = found(&[], false);
    assert!(f.iter().all(|(_, v)| v.is_empty()), "{f:?}");
    assert_eq!(
        f.iter().map(|(s, _)| s.as_str()).collect::<Vec<_>>(),
        vec!["install", "names", "coexists", "sandbox", "lintian", "upgrade", "remove"]
    );
}

#[test]
fn test_each_failure_is_named_in_its_step() {
    let named = good_file("files.txt") + "/opt/kuchisofts/thoron/thorium_shell\n";
    let not_adequate = SANDBOX.replace("You are adequately", "You are not adequately");
    let cases: Vec<(&str, Changes)> = vec![
        ("install", vec![("install_exit", Some("100"))]),
        ("names", vec![("files.txt", Some(&named))]),
        ("coexists", vec![("config-dirs.txt", Some("thoron\n"))]),
        ("sandbox", vec![("sandbox.txt", Some(&not_adequate))]),
        (
            "lintian",
            vec![("lintian.txt", Some("E: thoron-browser: something wrong\n"))],
        ),
        ("upgrade", vec![("profile-kept", Some("changed"))]),
        ("remove", vec![("after-remove.txt", Some("program\nprofile"))]),
    ];
    for (name, change) in cases {
        assert!(!step(&found(&change, false), name).is_empty(), "{name}");
    }
}

#[test]
fn test_no_profile_is_named_as_such_not_as_a_loss() {
    // the browser never made its profile (a display that does not answer): upgrade and removal cannot be checked
    // for it, and the findings say so instead of a lost profile
    let f = found(&[("profile-made", None), ("after-remove.txt", Some(""))], false);
    assert!(step(&f, "upgrade")
        .iter()
        .any(|x| x.contains("no profile was there to compare")));
    assert!(step(&f, "remove")
        .iter()
        .any(|x| x.contains("no profile was there to keep")));
    assert!(!step(&f, "remove").iter().any(|x| x.contains("took the profile")));
}

#[test]
fn test_lintian_that_could_not_read_the_package_fails() {
    let f = found(
        &[
            ("lintian.txt", Some("n is not a readable file\n")),
            ("lintian_exit", Some("2")),
        ],
        false,
    );
    assert!(!step(&f, "lintian").is_empty());
    assert!(!step(
        &found(&[("lintian.txt", Some("")), ("lintian_exit", Some("2"))], false),
        "lintian"
    )
    .is_empty());
    let warned = found(
        &[
            ("lintian.txt", Some("W: thoron-browser: a warning\n")),
            ("lintian_exit", Some("0")),
        ],
        false,
    );
    assert!(step(&warned, "lintian").is_empty());
}

#[test]
fn test_a_file_both_packages_own_is_found() {
    let shared = good_file("upstream-regular-files.txt") + "/usr/share/applications/thoron.desktop\n";
    let f = found(&[("upstream-regular-files.txt", Some(&shared))], false);
    assert_eq!(
        step(&f, "coexists"),
        &vec!["files that belong to both packages: ['/usr/share/applications/thoron.desktop']".to_string()]
    );
}

#[test]
fn test_widevine_counts_only_online() {
    assert!(!found(&[], false).iter().any(|(s, _)| s == "widevine"));
    assert!(!step(&found(&[("widevine_exit", Some("1"))], true), "widevine").is_empty());
    assert!(step(&found(&[("widevine_exit", Some("0"))], true), "widevine").is_empty());
}

#[test]
fn test_a_stopped_run_says_where() {
    assert!(step(&found(&[("reached", Some("lintian"))], false), "install")
        .join(" ")
        .contains("lintian"));
}

#[test]
fn test_paths_and_pages() {
    assert_eq!(
        wsl_path(Path::new(r"C:\thoron-build\qa work\x.deb")).unwrap(),
        "/mnt/c/thoron-build/qa work/x.deb"
    );
    assert_eq!(sandbox_on(SANDBOX), Vec::<String>::new());
    assert_eq!(sandbox_on("").len(), 1);
    assert_eq!(lintian_errors("W: x\nE: y\nI: z"), vec!["E: y"]);
    assert_eq!(
        owned_files("/opt/a/b.so\n/usr/bin/thoron\n")
            .into_iter()
            .collect::<Vec<_>>(),
        vec!["/opt/a/b.so", "/usr/bin/thoron"]
    );
}

#[test]
fn test_the_report_and_its_json() {
    let tmp = Temp::new("linux-report");
    let results = vec![json!({"machine": "thoron-test-2404", "version": "159.0.1-1",
        "problems": {"install": [], "names": ["named after Thorium: x"]}, "sandbox_evidence": "ok"})];
    let path = tmp.path().join("r.json");
    let mut out = Vec::new();
    assert_eq!(report(&results, Some(&path), &mut out).unwrap(), 1);
    assert_eq!(
        String::from_utf8(out).unwrap(),
        "== thoron-test-2404 (thoron-browser 159.0.1-1)\nPASS  install\nFAIL  names\n      named after Thorium: x\n\
         LINUX PACKAGE CHECK: FAILED (1 problem(s))\n"
    );
    let written = std::fs::read_to_string(&path).unwrap();
    let nl = if cfg!(windows) { "\r\n" } else { "\n" };
    assert!(
        written.starts_with(&format!("[{nl} {{{nl}  \"machine\": \"thoron-test-2404\",{nl}")),
        "{written}"
    );
}

#[test]
fn test_long_outputs_keep_their_end_as_python_slices_them() {
    let tmp = Temp::new("linux-tail");
    files::write_text(&tmp.path().join("install_exit"), "100").unwrap();
    let said = format!("{}{}", "x".repeat(500), "\u{e9}nd");
    files::write_text(&tmp.path().join("apt-install.txt"), &said).unwrap();
    let f = problems(tmp.path(), false);
    let tail: String = said.chars().skip(said.chars().count() - 400).collect();
    assert!(step(&f, "install").contains(&format!("apt could not install the package: {tail}")));
}

#[test]
fn test_the_script_is_the_pythons() {
    assert!(SCRIPT.starts_with("#!/bin/bash\n# Other work may share this WSL machine"));
    assert!(SCRIPT.ends_with("step done\n"));
    assert!(SCRIPT.contains("\"$TOOLS/thoron-qa\" cdp --browser /usr/bin/thoron-browser"));
    assert!(!SCRIPT.contains("python3"));
    assert!(!SCRIPT.contains('\r'));
}
