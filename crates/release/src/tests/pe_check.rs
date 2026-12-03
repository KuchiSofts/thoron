// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! Tests of pe_check (ROADMAP P2b.1) on small PE files made here.

use std::collections::HashSet;

use super::support::{put, Temp};
use crate::pe_check as pc;

fn pack(out: &mut [u8], at: usize, values: &[u32]) {
    for (i, v) in values.iter().enumerate() {
        out[at + 4 * i..at + 4 * i + 4].copy_from_slice(&v.to_le_bytes());
    }
}

/// A minimal PE32+ file: one section holding the import and delay-import tables and the DLL names.
pub fn make_pe(machine: u16, imports: &[&str], delayed: &[&str]) -> Vec<u8> {
    let (section_rva, section_raw, section_size) = (0x1000u32, 0x200usize, 0x400usize);
    let imp_at = 0;
    let delay_at = imp_at + 20 * (imports.len() + 1);
    let names_at = delay_at + 32 * (delayed.len() + 1);
    let mut body = vec![0u8; section_size];
    let mut cursor = names_at;
    for (i, name) in imports.iter().enumerate() {
        pack(&mut body, imp_at + 20 * i, &[1, 0, 0, section_rva + cursor as u32, 1]);
        body[cursor..cursor + name.len()].copy_from_slice(name.as_bytes());
        body[cursor + name.len()] = 0;
        cursor += name.len() + 1;
    }
    for (i, name) in delayed.iter().enumerate() {
        pack(
            &mut body,
            delay_at + 32 * i,
            &[1, section_rva + cursor as u32, 1, 1, 1, 0, 0, 0],
        );
        body[cursor..cursor + name.len()].copy_from_slice(name.as_bytes());
        body[cursor + name.len()] = 0;
        cursor += name.len() + 1;
    }
    let mut dos = vec![0u8; 0x40];
    dos[..2].copy_from_slice(b"MZ");
    dos[0x3C..0x40].copy_from_slice(&0x40u32.to_le_bytes());
    let mut coff = b"PE\0\0".to_vec();
    coff.extend(machine.to_le_bytes());
    coff.extend(1u16.to_le_bytes());
    coff.extend([0u8; 12]);
    coff.extend(240u16.to_le_bytes());
    coff.extend(0x22u16.to_le_bytes());
    let mut optional = vec![0u8; 240];
    optional[0..2].copy_from_slice(&0x20Bu16.to_le_bytes());
    pack(&mut optional, 108, &[16]);
    if !imports.is_empty() {
        pack(
            &mut optional,
            112 + 8,
            &[section_rva + imp_at as u32, 20 * (imports.len() as u32 + 1)],
        );
    }
    if !delayed.is_empty() {
        pack(
            &mut optional,
            112 + 8 * 13,
            &[section_rva + delay_at as u32, 32 * (delayed.len() as u32 + 1)],
        );
    }
    let mut section = b".idata\0\0".to_vec();
    for v in [
        section_size as u32,
        section_rva,
        section_size as u32,
        section_raw as u32,
        0,
        0,
    ] {
        section.extend(v.to_le_bytes());
    }
    section.extend([0u8; 4]);
    section.extend(0xC0000040u32.to_le_bytes());
    let mut head = [dos, coff, optional, section].concat();
    head.resize(section_raw, 0);
    head.extend(body);
    head
}

#[test]
fn test_machine_and_both_import_tables() {
    let data = make_pe(0xAA64, &["KERNEL32.dll", "chrome_elf.dll"], &["bthprops.cpl"]);
    let pe = pc::Pe::new(&data).unwrap();
    assert_eq!(pe.machine, 0xAA64);
    assert_eq!(
        pe.imports().unwrap(),
        vec!["KERNEL32.dll", "chrome_elf.dll", "bthprops.cpl"]
    );
}

#[test]
fn test_what_is_no_pe_file() {
    let mut cut = make_pe(0x8664, &["a.dll"], &[]);
    cut.truncate(0x150);
    let mut zm = b"ZM".to_vec();
    zm.extend([0; 300]);
    let mut mz = b"MZ".to_vec();
    mz.extend([0; 10]);
    for data in [b"".to_vec(), mz, cut, zm] {
        assert!(pc::Pe::new(&data).and_then(|pe| pe.imports()).is_err());
    }
}

#[test]
fn test_variants() {
    assert_eq!(pc::machine_of("win-arm64-armv8"), Ok(0xAA64));
    assert_eq!(pc::machine_of("win-x64-sse4"), Ok(0x8664));
    assert!(pc::machine_of("linux-x64-avx2").is_err());
}

fn system(names: &[&str]) -> HashSet<String> {
    names.iter().map(|n| n.to_string()).collect()
}

#[test]
fn test_a_good_arm64_package() {
    let root = Temp::new("pe");
    let thoron = make_pe(
        0xAA64,
        &["chrome_elf.dll", "KERNEL32.dll", "api-ms-win-core-synch-l1-2-0.dll"],
        &[],
    );
    put(&root.join("thoron.exe"), &thoron);
    put(
        &root.join("158.0.8127.6500/chrome_elf.dll"),
        &make_pe(0xAA64, &["ntdll.dll"], &["bthprops.cpl"]),
    );
    put(&root.join("158.0.8127.6500/notes.txt"), b"not a program");
    let known = system(&["kernel32.dll", "ntdll.dll", "bthprops.cpl"]);
    assert_eq!(
        pc::check_folder(root.path(), "win-arm64-armv8", &known).unwrap(),
        (vec![], 2)
    );
}

#[test]
fn test_what_is_found() {
    let root = Temp::new("pe");
    put(&root.join("thoron.exe"), &make_pe(0x8664, &["KERNEL32.dll"], &[]));
    let dll = make_pe(0xAA64, &["MSVCP140.dll", "vcruntime140_1.dll", "nowhere.dll"], &[]);
    put(&root.join("158.0.8127.6500/chrome.dll"), &dll);
    put(&root.join("158.0.8127.6500/broken.dll"), b"MZ broken");
    let known = system(&["kernel32.dll", "msvcp140.dll"]);
    let (problems, _) = pc::check_folder(root.path(), "win-arm64-armv8", &known).unwrap();
    let has = |p: &str| problems.iter().any(|x| x == p);
    assert!(has("thoron.exe: built for x64, not arm64"), "{problems:?}");
    assert!(has(
        "158.0.8127.6500/chrome.dll: imports MSVCP140.dll, Visual Studio's runtime, which a clean PC does not have"
    ));
    assert!(has(
        "158.0.8127.6500/chrome.dll: imports vcruntime140_1.dll, Visual Studio's runtime, which a clean PC does not \
         have"
    ));
    assert!(has(
        "158.0.8127.6500/chrome.dll: imports nowhere.dll, which is neither in the package nor part of Windows"
    ));
    assert!(problems
        .iter()
        .any(|p| p.starts_with("158.0.8127.6500/broken.dll: not a PE file")));
    assert_eq!(problems.len(), 5, "{problems:?}");
}

#[test]
fn test_a_runtime_the_package_carries_is_fine() {
    let root = Temp::new("pe");
    put(&root.join("thoron.exe"), &make_pe(0x8664, &["vcruntime140.dll"], &[]));
    put(&root.join("vcruntime140.dll"), &make_pe(0x8664, &[], &[]));
    assert_eq!(
        pc::check_folder(root.path(), "win-x64-avx2", &HashSet::new())
            .unwrap()
            .0,
        Vec::<String>::new()
    );
}

#[cfg(windows)]
#[test]
fn test_a_file_that_cannot_be_read_ends_as_python_did() {
    // path.read_bytes() was outside the try: Python's traceback ended with the OSError, exit status 1
    use std::os::windows::fs::OpenOptionsExt;
    let root = Temp::new("pc-locked");
    let dll = root.join("locked.dll");
    std::fs::write(&dll, b"MZ").unwrap();
    let _lock = std::fs::OpenOptions::new().read(true).share_mode(0).open(&dll).unwrap();
    let argv: Vec<String> = ["--folder", &root.path().to_string_lossy(), "--variant", "win-x64-avx2"]
        .iter()
        .map(|s| s.to_string())
        .collect();
    let (mut out, mut err) = (Vec::new(), Vec::new());
    assert_eq!(pc::main(&argv, &mut out, &mut err), 1);
    let shown = crate::py::path_str(&dll);
    assert_eq!(
        String::from_utf8(err).unwrap(),
        format!(
            "PermissionError: [Errno 13] Permission denied: {}\n",
            crate::py::repr(&shown)
        )
    );
    assert!(out.is_empty());
}

#[cfg(unix)]
#[test]
fn test_a_file_that_cannot_be_read_ends_as_python_did() {
    use std::os::unix::fs::PermissionsExt;
    let root = Temp::new("pc-locked");
    let dll = root.join("locked.dll");
    std::fs::write(&dll, b"MZ").unwrap();
    std::fs::set_permissions(&dll, std::fs::Permissions::from_mode(0o000)).unwrap();
    if std::fs::read(&dll).is_ok() {
        return; // run as root: every file can be read
    }
    let argv: Vec<String> = ["--folder", &root.path().to_string_lossy(), "--variant", "win-x64-avx2"]
        .iter()
        .map(|s| s.to_string())
        .collect();
    let (mut out, mut err) = (Vec::new(), Vec::new());
    assert_eq!(pc::main(&argv, &mut out, &mut err), 1);
    let shown = crate::py::path_str(&dll);
    assert_eq!(
        String::from_utf8(err).unwrap(),
        format!(
            "PermissionError: [Errno 13] Permission denied: {}\n",
            crate::py::repr(&shown)
        )
    );
    std::fs::set_permissions(&dll, std::fs::Permissions::from_mode(0o644)).unwrap();
}
