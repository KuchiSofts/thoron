// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The tests of `thoron-qa wsl-test-vm`: what needs no WSL; only test machines are ever named.

use std::cell::RefCell;
use std::path::Path;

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

#[cfg(windows)]
#[test]
fn restore_names_the_folders_as_python_writes_them() {
    // Python passes str(Path): a root given with "/" reaches wsl.exe with "\" (checked with the restored
    // Python tool), and the time limits are 60 s for the listing and 900 s for the rest
    let tmp = Temp::new("vm-slashes");
    std::fs::create_dir_all(tmp.path().join("clean")).unwrap();
    std::fs::write(tmp.path().join("clean").join("thoron-test-2404.tar"), b"tar").unwrap();
    let root = std::path::PathBuf::from(tmp.path().display().to_string().replace('\\', "/"));
    let calls: RefCell<Vec<(Vec<String>, f64)>> = RefCell::default();
    let wsl = |args: &[&str], timeout: f64| -> Result<Output> {
        calls
            .borrow_mut()
            .push((args.iter().map(|a| a.to_string()).collect(), timeout));
        let listing: Vec<u8> = "thoron-test-2404\r\n"
            .encode_utf16()
            .flat_map(|u| u.to_le_bytes())
            .collect();
        Ok(Output {
            code: 0,
            stdout: if args[0] == "--list" { listing } else { Vec::new() },
            stderr: Vec::new(),
        })
    };
    restore_with(&wsl, &root, "thoron-test-2404").unwrap();
    let base = tmp.path().display().to_string();
    let calls = calls.borrow();
    assert_eq!(calls[0], (vec!["--list".to_string(), "--quiet".to_string()], 60.0));
    assert_eq!(
        calls[1],
        (vec!["--unregister".to_string(), "thoron-test-2404".to_string()], 900.0)
    );
    assert_eq!(
        calls[2],
        (
            vec![
                "--import".to_string(),
                "thoron-test-2404".to_string(),
                format!("{base}\\thoron-test-2404"),
                format!("{base}\\clean\\thoron-test-2404.tar"),
            ],
            900.0
        )
    );
    let none = std::path::PathBuf::from(format!("{}/none", base.replace('\\', "/")));
    assert_eq!(
        restore_with(&wsl, &none, "thoron-test-2404").unwrap_err().to_string(),
        format!("no clean snapshot of thoron-test-2404 at {base}\\none\\clean\\thoron-test-2404.tar")
    );
}

/// ROADMAP P2.36: a check's script tells apt to wait ten minutes for dpkg's lock, first thing after its `#!` line.
#[test]
fn test_a_script_waits_for_dpkgs_lock() {
    assert_eq!(APT_LOCK_WAIT, "DPkg::Lock::Timeout \"600\";");
    assert_eq!(APT_LOCK_WAIT_FILE, "/etc/apt/apt.conf.d/99thoron-check-lock-wait");
    let first = "# Ubuntu's daily apt jobs stopped, and apt waits for dpkg's lock (ROADMAP P2.36)\n\
                 systemctl stop apt-daily.timer apt-daily-upgrade.timer apt-daily.service apt-daily-upgrade.service \
                 unattended-upgrades.service 2>/dev/null || true\n\
                 echo 'DPkg::Lock::Timeout \"600\";' > /etc/apt/apt.conf.d/99thoron-check-lock-wait\n";
    assert_eq!(
        waiting_for_dpkg_lock("#!/bin/bash\nset -u\napt-get update -qq\n"),
        format!("#!/bin/bash\n{first}set -u\napt-get update -qq\n")
    );
    // a script without a `#!` line gets it at its very start
    assert_eq!(
        waiting_for_dpkg_lock("apt-get update\n"),
        format!("{first}apt-get update\n")
    );
}

#[test]
fn test_the_start_menu_folder_is_a_test_machines_only() {
    let programs = Path::new("Programs");
    assert_eq!(
        start_menu_folder(programs, "thoron-test-2404").unwrap(),
        programs.join("thoron-test-2404")
    );
    for name in [
        "Ubuntu",
        "Ubuntu-24.04",
        "docker-desktop",
        "thoron-test-",
        "thoron-test-../x",
        "thoron-test-a\\b",
        "",
    ] {
        assert!(matches!(start_menu_folder(programs, name), Err(Error::Vm(_))), "{name}");
        assert!(
            matches!(remove_start_menu_folder_in(programs, name), Err(Error::Vm(_))),
            "{name}"
        );
    }
}

#[test]
fn test_a_test_machines_start_menu_folder_goes_with_its_shortcuts_only() {
    let tmp = Temp::new("vm-start-menu");
    let programs = tmp.path();
    // none there: nothing to do
    assert_eq!(remove_start_menu_folder_in(programs, "thoron-test-2404").unwrap(), 0);
    // an empty folder, as WSLg leaves it, and one with shortcuts: gone
    std::fs::create_dir(programs.join("thoron-test-2404")).unwrap();
    assert_eq!(remove_start_menu_folder_in(programs, "thoron-test-2404").unwrap(), 0);
    assert!(!programs.join("thoron-test-2404").exists());
    std::fs::create_dir(programs.join("thoron-test-2604")).unwrap();
    std::fs::write(programs.join("thoron-test-2604").join("Files.lnk"), b"x").unwrap();
    std::fs::write(programs.join("thoron-test-2604").join("Terminal.LNK"), b"x").unwrap();
    assert_eq!(remove_start_menu_folder_in(programs, "thoron-test-2604").unwrap(), 2);
    assert!(!programs.join("thoron-test-2604").exists());
    // anything that is not a shortcut stays, and the folder with it; other distributions' folders are not touched
    std::fs::create_dir(programs.join("thoron-test-2404")).unwrap();
    std::fs::write(programs.join("thoron-test-2404").join("a.lnk"), b"x").unwrap();
    std::fs::write(programs.join("thoron-test-2404").join("notes.txt"), b"x").unwrap();
    std::fs::create_dir(programs.join("Ubuntu")).unwrap();
    std::fs::write(programs.join("Ubuntu").join("Ubuntu.lnk"), b"x").unwrap();
    assert_eq!(remove_start_menu_folder_in(programs, "thoron-test-2404").unwrap(), 1);
    assert!(programs.join("thoron-test-2404").join("notes.txt").is_file());
    assert!(!programs.join("thoron-test-2404").join("a.lnk").exists());
    assert!(programs.join("Ubuntu").join("Ubuntu.lnk").is_file());
}
