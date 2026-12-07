// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! What the checks share: the help and the programs copied in.

use std::fs;

use super::Temp;
use crate::shared::*;

#[test]
fn test_the_help_names_this_program() {
    // each check's help names this program and the check's command, never a Python script
    for (name, doc, _) in crate::CHECKS {
        assert!(doc.contains(&format!("{PROGRAM} {name} ")), "{name}");
        assert!(!doc.contains(".py"), "{name}");
    }
}

#[test]
fn test_the_programs_are_copied_and_a_missing_one_is_refused() {
    let temp = Temp::new("tools");
    let tools = temp.path().join("release");
    fs::create_dir_all(&tools).unwrap();
    fs::write(tools.join("thoron-detect.exe"), b"MZ").unwrap();
    let dest = temp.path().join("in").join("tools");
    copy_tools(&tools, &[("thoron-detect", "thoron-detect")], &dest).unwrap();
    assert_eq!(fs::read(dest.join("thoron-detect.exe")).unwrap(), b"MZ");
    let refused = copy_tools(&tools, &[("thoron-sessions", "thoron-sessions")], &dest).unwrap_err();
    assert_eq!(
        refused.0,
        format!(
            "--tools {} has no thoron-sessions.exe (cargo build --release -p thoron-sessions builds it)",
            tools.display()
        )
    );
}

#[test]
fn test_an_exception_is_named_as_type_e_name_names_it() {
    // f"{type(e).__name__}: {e}" of the Python: the class without its module
    let json = thoron_qa::Error::Value("Expecting value: line 1 column 1 (char 0)".into());
    assert_eq!(json.kind(), "json.decoder.JSONDecodeError");
    assert_eq!(type_name(&json), "JSONDecodeError");
    assert_eq!(type_name(&thoron_qa::Error::Os("<urlopen error x>".into())), "URLError");
    assert_eq!(type_name(&thoron_qa::Error::Runtime("x".into())), "RuntimeError");
}
