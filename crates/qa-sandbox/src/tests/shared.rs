// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! What the checks share: the help, the script written for the Sandbox, the programs copied in.

use std::fs;

use super::Temp;
use crate::shared::*;

#[test]
fn test_the_help_names_this_program() {
    let text = "    py -3 -I tools/qa/sandbox_smartscreen_check.py --installer <x> --work <scratch>";
    assert_eq!(
        doc(text, "sandbox_smartscreen_check.py", "sandbox-smartscreen-check"),
        "    thoron-qa-sandbox sandbox-smartscreen-check --installer <x> --work <scratch>"
    );
}

#[test]
fn test_the_script_has_a_bom_and_crlf_line_ends() {
    let temp = Temp::new("script");
    let file = temp.path().join("run.ps1");
    write_script(&file, "a\nb\n").unwrap();
    assert_eq!(fs::read(&file).unwrap(), b"\xef\xbb\xbfa\r\nb\r\n");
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
fn test_every_check_has_a_command_of_its_script() {
    for (name, script, _, _) in crate::CHECKS {
        assert_eq!(format!("{}.py", name.replace('-', "_")), *script);
    }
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
