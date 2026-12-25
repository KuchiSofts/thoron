// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The tests of `thoron-qa-mail thoron-setup-check`: the parts of the check that do not need ThoronSetup; and its copy
//! of `thoron-release`'s `setup_problems`, as the Python release tool's tests checked it.

use thoron_update_manifest as mf;

use super::Temp;
use crate::thoron_setup_check::*;

#[test]
fn test_a_release_the_reference_tool_accepts() {
    let tmp = Temp::new("setup-release");
    release(tmp.path(), b"MZ a stand-in", "158.0.8127.3000", false, None).unwrap();
    let data = std::fs::read(tmp.path().join("update.json")).unwrap();
    let signature = std::fs::read(tmp.path().join("update.json.sig")).unwrap();
    let public = mf::public_key_of(&thoron_common::sha256::digest(TEST_KEY_PHRASE));
    assert!(mf::signature_holds(&data, &signature, &public));
    let manifest: thoron_common::pyjson::Value = thoron_common::pyjson::loads_bytes(&data).unwrap();
    assert_eq!(
        manifest["packages"]["win-x64-avx2"]["installed"]["full"]["size"],
        thoron_common::py_json!(b"MZ a stand-in".len())
    );
    assert!(tmp.path().join(installer()).is_file());
    release(&tmp.path().join("f"), b"x", "158.0.8127.3000", true, None).unwrap();
    assert!(!mf::signature_holds(
        &std::fs::read(tmp.path().join("f").join("update.json")).unwrap(),
        &std::fs::read(tmp.path().join("f").join("update.json.sig")).unwrap(),
        &public
    ));
}

#[test]
fn test_judge() {
    assert!(judge(0, "Thoron 0.1.2 is installed.", 0, "is installed"));
    assert!(!judge(5, "Thoron 0.1.2 is installed.", 0, "is installed"));
    assert!(!judge(0, "", 0, "is installed"));
}

#[test]
fn test_every_case_of_the_python_check() {
    let cases = cases();
    let names: Vec<&str> = cases.iter().map(|c| c.name).collect();
    assert_eq!(
        names,
        [
            "good",
            "changed",
            "forged",
            "expired",
            "processor sse4",
            "processor old",
            "too old",
            "scheduled newer",
            "scheduled same",
            "scheduled installed is newer",
            "scheduled notify",
            "scheduled off",
            "scheduled keeps its build",
            "scheduled metered",
            "scheduled waits its turn",
            "scheduled refused before",
            "scheduled replayed",
            "by hand every user",
            "by hand newer installed",
            "by hand cancelled",
            "by hand installs"
        ]
    );
    let wants: Vec<i64> = cases.iter().map(|c| c.want).collect();
    assert_eq!(
        wants,
        [6, 5, 2, 2, 3, 3, 7, 6, 8, 8, 9, 9, 3, 10, 11, 16, 2, 16, 17, 18, 0]
    );
    // P3.45, P3.47: the runs by hand tell the stand-in how to end, and only the last one installs
    let ends: Vec<Option<u8>> = cases.iter().map(|c| c.how.ends_with).collect();
    assert_eq!(&ends[..17], &[None; 17]);
    assert_eq!(&ends[17..], &[Some(3), Some(4), Some(125), Some(0)]);
    assert!(cases[17..]
        .iter()
        .all(|c| c.how.program.is_some() && c.extra.is_empty()));
    assert_eq!(cases[14].how.share, Some(1.0));
    assert!(cases[14].how.no_installer);
    // P3.47: the daily look of a release refused before has nothing to download
    assert_eq!(cases[15].how.refused_before, Some("every_user_copy"));
    assert!(cases[15].how.no_installer && cases[15].extra[0] == "--scheduled");
    assert!(cases.iter().filter(|c| c.how.refused_before.is_some()).count() == 1);
    // P3.49: nor has the one older than what a browser of the copy accepted
    assert!(cases[16].how.seen_by_a_browser && cases[16].how.no_installer && cases[16].extra[0] == "--scheduled");
    assert!(cases.iter().filter(|c| c.how.seen_by_a_browser).count() == 1);
    // and the run by hand whose installer ends with 4 writes the record over the seed's every_user_copy
    assert_eq!(cases[18].how.kept_after, Some("newer_installed"));
    assert!(cases.iter().filter(|c| c.how.kept_after.is_some()).count() == 1);
    assert!(cases
        .iter()
        .filter(|c| ![
            "scheduled waits its turn",
            "scheduled refused before",
            "scheduled replayed"
        ]
        .contains(&c.name))
        .all(|c| !c.how.no_installer));
    assert!(cases
        .iter()
        .filter(|c| c.name != "scheduled waits its turn")
        .all(|c| c.how.share.is_none()));
    assert!(cases[3].extra[0].starts_with("--now="));
    assert_eq!(cases[8].how.program, Some(&["158.0.8127.3010", VERSION][..]));
    assert_eq!(cases[10].how.mode, Some("notify"));
}

#[test]
fn test_the_shipped_setup_holds_no_test_switch() {
    let tmp = Temp::new("setup-shipped");
    let shipped = tmp.path().join("ThoronSetup.exe");
    std::fs::write(&shipped, b"MZ a real program").unwrap();
    assert!(setup_problems(&shipped).is_empty());
    std::fs::write(&shipped, b"MZ --from-folder= --message-file=").unwrap();
    assert_eq!(
        setup_problems(&shipped),
        [
            "ThoronSetup.exe holds 'from-folder': it is the build for tests",
            "ThoronSetup.exe holds 'message-file': it is the build for tests"
        ]
    );
    std::fs::write(&shipped, b"not a program").unwrap();
    assert_eq!(setup_problems(&shipped), ["ThoronSetup.exe is not a Windows program"]);
    assert_eq!(
        setup_problems(&tmp.path().join("missing.exe")),
        ["missing.exe cannot be read"]
    );
}

// ROADMAP P3.32: the daily looks' lines are found by their reason, and a log with an address is refused.
#[test]
fn the_daily_looks_lines_are_read_from_update_log() {
    let tmp = Temp::new("setup-log");
    let update = tmp.path().join("Update");
    std::fs::create_dir_all(&update).unwrap();
    let mut log = String::new();
    for (exit, reason) in [
        (6, "installer_failed installer=1"),
        (8, "up_to_date"),
        (9, "mode_notify"),
        (9, "mode_off"),
        (10, "metered"),
        (11, "take_up"),
        (16, "refused_before"),
        (2, "replayed"),
    ] {
        log += &format!(
            "20261219T101500Z setup_ended scheduled=yes exit={exit} reason={reason} installed=158.0.8127.3010\n"
        );
    }
    for (exit, reason) in [
        (16, "every_user_copy installer=3"),
        (17, "newer_installed installer=4"),
        (18, "cancelled installer=125"),
        (0, "installed installer=0"),
    ] {
        log += &format!(
            "20261219T101500Z setup_ended scheduled=no exit={exit} reason={reason} installed=158.0.8127.3010\n"
        );
    }
    std::fs::write(update.join("update.log"), &log).unwrap();
    std::fs::write(update.join("last-verified"), "verified 1796130000\n").unwrap();
    assert!(log_problems(&update).is_empty(), "{:?}", log_problems(&update));
    std::fs::write(
        update.join("update.log"),
        log.replace("reason=metered", "reason=https://github.com"),
    )
    .unwrap();
    let found = log_problems(&update);
    assert!(
        found.contains(&"update.log: no daily look ended with metered".to_string()),
        "{found:?}"
    );
    // ROADMAP P3.45: the installer's own exit code is named
    std::fs::write(update.join("update.log"), log.replace(" installer=1 ", " ")).unwrap();
    assert_eq!(
        log_problems(&update),
        ["update.log: no daily look ended with installer_failed"]
    );
    // the run by hand is told from the daily looks
    std::fs::write(update.join("update.log"), log.replace("scheduled=no", "scheduled=yes")).unwrap();
    assert_eq!(
        log_problems(&update),
        [
            "update.log: no run by hand ended with every_user_copy",
            "update.log: no run by hand ended with newer_installed",
            "update.log: no run by hand ended with cancelled",
            "update.log: no run by hand ended with installed"
        ]
    );
    // P3.47: each names the installer's code
    std::fs::write(update.join("update.log"), log.replace(" installer=125", "")).unwrap();
    assert_eq!(
        log_problems(&update),
        ["update.log: no run by hand ended with cancelled"]
    );
    assert!(
        found.contains(&"update.log: the log holds an address".to_string()),
        "{found:?}"
    );
}
