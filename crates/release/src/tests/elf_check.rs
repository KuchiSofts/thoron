// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! Every program and library of a Linux package is built for its variant's processor (ROADMAP P2b.2).

use thoron_common::{tar, xz};

use super::support::{arg, run, Temp};
use crate::elf_check as check;

/// A minimal ELF file: the header, one program header (the loader's name, when given).
pub fn elf(machine: u16, interpreter: Option<&str>, bits: u8, order: u8) -> Vec<u8> {
    if bits == 32 {
        let mut out = b"\x7fELF".to_vec();
        out.extend([1, order, 1]);
        out.extend([0; 9]);
        out.extend(2u16.to_le_bytes());
        out.extend(machine.to_le_bytes());
        out.extend([0; 44]);
        return out;
    }
    let body: Vec<u8> = interpreter.map(|i| [i.as_bytes(), b"\0"].concat()).unwrap_or_default();
    let phnum: u16 = if interpreter.is_some() { 1 } else { 0 };
    let mut out = b"\x7fELF".to_vec();
    out.extend([2, order, 1]);
    out.extend([0; 9]);
    out.extend(2u16.to_le_bytes());
    out.extend(machine.to_le_bytes());
    out.extend(1u32.to_le_bytes());
    out.extend(0u64.to_le_bytes());
    out.extend(64u64.to_le_bytes());
    out.extend(0u64.to_le_bytes());
    out.extend(0u32.to_le_bytes());
    for v in [64u16, 56, phnum, 64, 0, 0] {
        out.extend(v.to_le_bytes());
    }
    if interpreter.is_some() {
        out.extend(check::PT_INTERP.to_le_bytes());
        out.extend(4u32.to_le_bytes());
        for v in [64u64 + 56, 0, 0, body.len() as u64, body.len() as u64, 1] {
            out.extend(v.to_le_bytes());
        }
    }
    out.extend(body);
    out
}

pub fn elf64(machine: u16, interpreter: Option<&str>) -> Vec<u8> {
    elf(machine, interpreter, 64, 1)
}

/// A plain tar (Python's default, pax) of regular files named `./<name>`.
pub fn tar_of(files: &[(&str, Vec<u8>)]) -> Vec<u8> {
    let mut writer = tar::Writer::new(Vec::new(), tar::Format::Pax);
    for (name, data) in files {
        writer.add_data(&tar::Header::new(&format!("./{name}")), data).unwrap();
    }
    writer.finish().unwrap()
}

pub fn ar_member(name: &str, content: &[u8]) -> Vec<u8> {
    let mut out = format!(
        "{:<16}{:<12}{:<6}{:<6}{:<8}{:<10}`\n",
        format!("{name}/"),
        0,
        0,
        0,
        "100644",
        content.len()
    )
    .into_bytes();
    out.extend(content);
    if content.len() % 2 == 1 {
        out.push(b'\n');
    }
    out
}

fn deb(files: &[(&str, Vec<u8>)], compressed: bool) -> Vec<u8> {
    let raw = tar_of(files);
    let data = if compressed {
        xz::compress(&raw, 6).unwrap()
    } else {
        raw
    };
    let name = if compressed { "data.tar.xz" } else { "data.tar" };
    let mut out = b"!<arch>\n".to_vec();
    out.extend(ar_member("debian-binary", b"2.0\n"));
    out.extend(ar_member("control.tar.xz", &xz::compress(b"", 6).unwrap()));
    out.extend(ar_member(name, &data));
    out
}

#[test]
fn test_the_header_and_the_loader_are_read() {
    let info = check::read_elf(&elf64(183, Some("/lib/ld-linux-aarch64.so.1"))).unwrap();
    assert_eq!(
        (info.bits, info.little, info.machine, info.interpreter.as_deref()),
        (64, true, 183, Some("/lib/ld-linux-aarch64.so.1"))
    );
    assert_eq!(check::read_elf(&elf64(62, None)).unwrap().interpreter, None);
}

#[test]
fn test_damaged_files_are_refused_with_a_reason() {
    let mut odd = b"\x7fELF".to_vec();
    odd.extend([9, 1]);
    odd.extend([0; 80]);
    let mut mz = b"MZ".to_vec();
    mz.extend([0; 100]);
    for data in [b"".to_vec(), b"\x7fELF".to_vec(), mz, odd] {
        assert!(check::read_elf(&data).is_err());
    }
    let mut cut = elf64(183, Some("/lib/ld-linux-aarch64.so.1"));
    cut[64 + 8..64 + 16].copy_from_slice(&(10u64.pow(6)).to_le_bytes()); // the loader's name far past the end
    assert!(check::read_elf(&cut).is_err());
}

fn package(machine: u16, loader: &str) -> Vec<(String, Vec<u8>)> {
    vec![
        (check::PROGRAM.to_string(), elf64(machine, Some(loader))),
        ("opt/kuchisofts/thoron/libEGL.so".into(), elf64(machine, None)),
        ("opt/kuchisofts/thoron/resources.pak".into(), b"PAK".to_vec()),
        ("usr/share/doc/thoron-browser/copyright".into(), b"text".to_vec()),
    ]
}

fn items(files: &[(String, Vec<u8>)]) -> impl Iterator<Item = (&str, &[u8])> {
    files.iter().map(|(n, d)| (n.as_str(), d.as_slice()))
}

#[test]
fn test_a_package_for_its_processor_passes() {
    let files = package(183, "/lib/ld-linux-aarch64.so.1");
    assert_eq!(check::check(items(&files), "linux-arm64"), (vec![], 2));
    let files = package(62, "/lib64/ld-linux-x86-64.so.2");
    assert_eq!(check::check(items(&files), "linux-x64").0, Vec::<String>::new());
}

#[test]
fn test_a_file_for_another_processor_or_loader_fails() {
    let mut files = package(183, "/lib/ld-linux-aarch64.so.1");
    files.push(("opt/kuchisofts/thoron/libvk_swiftshader.so".into(), elf64(62, None)));
    files.push((
        "opt/kuchisofts/thoron/chrome_crashpad_handler".into(),
        elf64(183, Some("/lib64/ld-linux-x86-64.so.2")),
    ));
    files.push(("opt/kuchisofts/thoron/old.so".into(), elf(40, None, 32, 1)));
    let (problems, _) = check::check(items(&files), "linux-arm64");
    assert_eq!(problems.len(), 4, "{problems:?}"); // x86-64; the x86-64 loader; 32-bit; and ARM 32-bit
    assert!(problems.iter().any(|p| p.contains("x86-64, not AArch64")));
}

#[test]
fn test_a_package_without_elf_files_or_the_program_fails() {
    assert_eq!(
        check::check([("a.txt", &b"x"[..])], "linux-x64").0,
        vec!["no ELF file in the package"]
    );
    let lib = elf64(62, None);
    assert!(check::check([("opt/x.so", &lib[..])], "linux-x64").0[0].contains("is not in the package"));
}

#[test]
fn test_the_portable_package_layout_counts_as_well() {
    let mut files = vec![
        (
            "ThoronPortable/Application/158.0.8127.65/thoron".to_string(),
            elf64(183, Some("/lib/ld-linux-aarch64.so.1")),
        ),
        (
            "ThoronPortable/Application/158.0.8127.65/thoron_update".to_string(),
            elf64(183, Some("/lib/ld-linux-aarch64.so.1")),
        ),
        ("ThoronPortable/thoron".to_string(), b"#!/bin/sh\n".to_vec()),
    ];
    assert_eq!(check::check(items(&files), "linux-arm64"), (vec![], 2));
    files.remove(0);
    assert!(check::check(items(&files), "linux-arm64").0[0].contains("is not in the package"));
}

#[test]
fn test_a_deb_is_read_without_unpacking_it() {
    let tmp = Temp::new("elf");
    for compressed in [true, false] {
        let path = tmp.join(&format!("thoron-{compressed}.deb"));
        let files = package(183, "/lib/ld-linux-aarch64.so.1");
        let named: Vec<(&str, Vec<u8>)> = files.iter().map(|(n, d)| (n.as_str(), d.clone())).collect();
        std::fs::write(&path, deb(&named, compressed)).unwrap();
        let read = check::deb_files(&path).unwrap();
        assert_eq!(check::check(items(&read), "linux-arm64"), (vec![], 2));
        assert_eq!(run(check::main, &["--deb", &arg(&path), "--variant", "linux-x64"]).0, 1);
    }
    let bad = tmp.join("bad.deb");
    std::fs::write(&bad, b"not a deb").unwrap();
    assert_eq!(
        run(check::main, &["--deb", &arg(&bad), "--variant", "linux-arm64"]).0,
        1
    );
}

#[test]
fn test_what_follows_the_data_member_is_never_read() {
    // Python's generator stopped at data.tar: junk after it (a size that is not a number) was no error there
    let tmp = Temp::new("elf-junk");
    let path = tmp.join("thoron.deb");
    let files = package(183, "/lib/ld-linux-aarch64.so.1");
    let named: Vec<(&str, Vec<u8>)> = files.iter().map(|(n, d)| (n.as_str(), d.clone())).collect();
    let mut data = deb(&named, true);
    let mut junk = format!("{:<48}{:<10}`\n", "junk/", "12x").into_bytes();
    junk.extend(b"x".repeat(12));
    data.extend(&junk);
    std::fs::write(&path, &data).unwrap();
    assert_eq!(
        check::check(items(&check::deb_files(&path).unwrap()), "linux-arm64"),
        (vec![], 2)
    );
    // read whole, the same junk is Python's ValueError
    assert_eq!(
        check::ar_members(&data).unwrap_err().to_string(),
        "ValueError: invalid literal for int() with base 10: '12x'"
    );
    let members: Vec<String> = check::ArMembers::new(&data).take(3).map(|m| m.unwrap().0).collect();
    assert_eq!(members, vec!["debian-binary", "control.tar.xz", "data.tar.xz"]);
}

#[test]
fn test_a_damaged_gzip_member_as_python_s_tarfile_met_it() {
    // tarfile read the gzip stream as it went: an error counted only where it asked for the bytes past it
    let tar_bytes = {
        let mut writer = tar::Writer::new(Vec::new(), tar::Format::Gnu);
        let mut info = tar::Header::new("./opt/kuchisofts/thoron/thoron");
        info.mode = 0o755;
        writer
            .add_data(&info, &elf64(62, Some("/lib64/ld-linux-x86-64.so.2")))
            .unwrap();
        let big: Vec<u8> = (0..40_000u32).map(|i| ((i * 31 + (i >> 7)) % 251) as u8).collect();
        writer.add_data(&tar::Header::new("./opt/big.bin"), &big).unwrap();
        writer.finish().unwrap()
    };
    let gz = thoron_common::deflate::gzip(&tar_bytes);
    let says = |data: &[u8]| match check::untar("data.tar.gz", data) {
        Ok(raw) => format!("ok {}", raw.len()),
        Err(e) => e.to_string(),
    };
    assert_eq!(says(&gz), format!("ok {}", tar_bytes.len()));
    let mut bad_magic = gz.clone();
    bad_magic[0] = b'P';
    assert_eq!(says(&bad_magic), "not a gzip file");
    assert_eq!(
        says(&gz[..6]),
        "EOFError: Compressed file ended before the end-of-stream marker was reached"
    );
    assert_eq!(
        says(&gz[..gz.len() / 2]),
        "EOFError: Compressed file ended before the end-of-stream marker was reached"
    );
    let mut corrupt = gz[..10].to_vec();
    corrupt.extend([0xff; 40]);
    corrupt.extend(&gz[50..]);
    assert_eq!(
        says(&corrupt),
        "zlib error: Error -3 while decompressing data: invalid block type"
    );
    // what follows the archive's end was never read: trailing junk or a broken trailer passes
    let mut junk = gz.clone();
    junk.extend(b"garbage");
    assert_eq!(says(&junk), format!("ok {}", tar_bytes.len()));
}
