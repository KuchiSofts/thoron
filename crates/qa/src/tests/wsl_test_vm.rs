// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! tools/qa/tests/test_wsl_test_vm.py: what needs no WSL; only test machines are ever named.

use std::cell::RefCell;

use super::Temp;
use crate::error::{Error, Result};
use crate::process::Output;
use crate::wsl_test_vm::*;

#[test]
fn test_only_test_machines() {
    for name in MACHINES {
        assert_eq!(checked_name(name).unwrap(), name);
    }
    for name in [
        "Ubuntu",
        "Ubuntu-24.04",
        "docker-desktop",
        "thoron-test-",
        "thoron-test-24 04",
        "thoron-test-../x",
        "THORON-TEST-2404",
        "xthoron-test-2404",
    ] {
        assert!(matches!(checked_name(name), Err(Error::Vm(_))), "{name}");
    }
    assert_eq!(
        checked_name("Ubuntu").unwrap_err().to_string(),
        "'Ubuntu' is not a test machine (its name must start with 'thoron-test-')"
    );
}

/// A wsl.exe that must not be called.
fn no_wsl() -> (RefCell<usize>, impl Fn(&[&str], f64) -> Result<Output>) {
    let calls = RefCell::new(0);
    (calls, |_: &[&str], _: f64| -> Result<Output> {
        panic!("wsl.exe was called")
    })
}

#[test]
fn test_restore_refuses_a_person_distribution_before_any_call() {
    let tmp = Temp::new("vm-person");
    let (_, wsl) = no_wsl();
    assert!(matches!(restore_with(&wsl, tmp.path(), "Ubuntu"), Err(Error::Vm(_))));
}

#[test]
fn test_restore_needs_its_snapshot() {
    let tmp = Temp::new("vm-snapshot");
    let (_, wsl) = no_wsl();
    let err = restore_with(&wsl, tmp.path(), "thoron-test-2404").unwrap_err();
    assert!(matches!(err, Error::Vm(_)));
    assert!(err.to_string().starts_with("no clean snapshot of thoron-test-2404 at "));
}

#[test]
fn test_text() {
    let utf16: Vec<u8> = "abc".encode_utf16().flat_map(|u| u.to_le_bytes()).collect();
    assert_eq!(text(&utf16), "abc");
    assert_eq!(text(b"tester\n"), "tester\n");
    // with its byte order mark, the mark stays a character as Python's utf-16-le keeps it
    assert_eq!(text(b"\xff\xfea\x00"), "\u{feff}a");
}

#[test]
fn test_restore_removes_and_imports_only_the_test_machine() {
    let tmp = Temp::new("vm-restore");
    std::fs::create_dir_all(tmp.path().join("clean")).unwrap();
    std::fs::write(tmp.path().join("clean").join("thoron-test-2604.tar"), b"tar").unwrap();
    let calls: RefCell<Vec<Vec<String>>> = RefCell::default();
    let wsl = |args: &[&str], _: f64| -> Result<Output> {
        calls.borrow_mut().push(args.iter().map(|a| a.to_string()).collect());
        let listing: Vec<u8> = "Ubuntu\r\nthoron-test-2604\r\n"
            .encode_utf16()
            .flat_map(|u| u.to_le_bytes())
            .collect();
        Ok(Output {
            code: 0,
            stdout: if args[0] == "--list" { listing } else { Vec::new() },
            stderr: Vec::new(),
        })
    };
    restore_with(&wsl, tmp.path(), "thoron-test-2604").unwrap();
    let calls = calls.borrow();
    assert_eq!(calls[0], vec!["--list", "--quiet"]);
    assert_eq!(calls[1], vec!["--unregister", "thoron-test-2604"]);
    assert_eq!(calls[2][..2], ["--import".to_string(), "thoron-test-2604".to_string()]);
    assert!(calls[2][2].ends_with("thoron-test-2604"));
    assert!(calls[2][3].ends_with("thoron-test-2604.tar"));
    assert_eq!(calls.len(), 3);
    assert!(tmp.path().join("thoron-test-2604").is_dir());
}

#[test]
fn test_a_failed_import_names_what_wsl_said() {
    let tmp = Temp::new("vm-import");
    std::fs::create_dir_all(tmp.path().join("clean")).unwrap();
    std::fs::write(tmp.path().join("clean").join("thoron-test-2404.tar"), b"tar").unwrap();
    let wsl = |args: &[&str], _: f64| -> Result<Output> {
        let said: Vec<u8> = "The file is damaged.\r\n"
            .encode_utf16()
            .flat_map(|u| u.to_le_bytes())
            .collect();
        Ok(Output {
            code: if args[0] == "--import" { 1 } else { 0 },
            stdout: said,
            stderr: Vec::new(),
        })
    };
    assert_eq!(
        restore_with(&wsl, tmp.path(), "thoron-test-2404").unwrap_err(),
        Error::Vm("thoron-test-2404 could not be imported: The file is damaged.".into())
    );
}

#[test]
fn test_run_refuses_a_persons_distribution_before_wsl_is_called() {
    // `run` with a person's distribution is refused before WSL is called, as Python prints it
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let action = Action::Run {
        name: "Ubuntu".into(),
        timeout: 1.0,
        command: vec!["--".into(), "id".into()],
    };
    assert_eq!(main(&action, &mut out, &mut err), 1);
    assert_eq!(
        String::from_utf8(out).unwrap(),
        "error: 'Ubuntu' is not a test machine (its name must start with 'thoron-test-')\n"
    );
}
