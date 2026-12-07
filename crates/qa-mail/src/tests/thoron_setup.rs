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
            "scheduled metered"
        ]
    );
    let wants: Vec<i64> = cases.iter().map(|c| c.want).collect();
    assert_eq!(wants, [0, 5, 2, 2, 3, 3, 7, 0, 8, 8, 9, 9, 3, 10]);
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
