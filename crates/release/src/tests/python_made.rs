// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The packages these programs write, byte for byte against packages the Python tools made from the same made-up
//! inputs (tests/data/python-made, made with the Python tools as they were before they were removed): the
//! portable .zip, the Linux portable .tar.xz and its update .zip, a .delta, and the APT index (Packages,
//! Packages.gz).
//!
//! One member of the Linux portable .tar.xz is not held to the Python's bytes: the launcher, which is text of this
//! program and changes with the browser (the portable lock's fixes changed it first). Its data is held to
//! `LAUNCHER_TEXT`. The rest of the tar is the Python's: every byte before the launcher's header and after its
//! data, its header as tarfile writes it for the new length, and the zeros at the end by tarfile's rule. The .xz is
//! what this system's liblzma makes of that tar at the package's preset, and the same liblzma packs the Python's
//! tar into the Python's .xz.

use std::fs;
use std::path::{Path, PathBuf};

use super::support::{copytree, Temp};
use crate::{apt_repo, delta, portable, portable_linux};
use thoron_common::{deflate, xz};

const VERSION: &str = "158.0.8127.3000";

fn data(rel: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("data")
        .join("python-made")
        .join(rel)
}

fn read(path: &Path) -> Vec<u8> {
    fs::read(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

/// A tar's blocks are 512 bytes: a member's header is the block before its data, and its data ends on a block.
const BLOCK: usize = 512;
/// tarfile fills an archive up to a whole record.
const RECORD: usize = 10240;

/// Where `data`, a member's data as `tar_members` gave it, starts in `tar`.
fn offset_in(tar: &[u8], data: &[u8]) -> usize {
    assert!(tar.as_ptr_range().contains(&data.as_ptr()));
    data.as_ptr() as usize - tar.as_ptr() as usize
}

/// Where the launcher's data lies in a Linux portable package's tar.
fn launcher_at(tar: &[u8]) -> std::ops::Range<usize> {
    let name = format!("{}/{}", portable_linux::FOLDER, portable_linux::LAUNCHER);
    let members = portable_linux::tar_members(tar).unwrap();
    let (_, data) = members
        .iter()
        .find(|(header, _)| header.name == name)
        .expect("the launcher is a member (a damaged header before it ends the archive)");
    let start = offset_in(tar, data);
    start..start + data.len()
}

/// The header block of the member whose data starts at `data`, as tarfile writes it for data of `size` bytes: the
/// size as 11 octal digits and a NUL, and the checksum (the sum of the block's bytes with spaces in the checksum's
/// place) as 6 octal digits, a NUL and a space.
fn header_for_size(tar: &[u8], data: usize, size: usize) -> Vec<u8> {
    let mut block = tar[data - BLOCK..data].to_vec();
    block[124..136].copy_from_slice(format!("{size:011o}\0").as_bytes());
    block[148..156].fill(b' ');
    let sum: u32 = block.iter().map(|byte| u32::from(*byte)).sum();
    block[148..156].copy_from_slice(format!("{sum:06o}\0 ").as_bytes());
    block
}

/// What follows the member whose data ends at `end`, without the zeros that end a tar (their number follows the
/// length of what is before them: `ends_as_tarfile_ends` holds them).
fn after(tar: &[u8], end: usize) -> &[u8] {
    let rest = &tar[end.next_multiple_of(BLOCK)..];
    &rest[..rest.len() - rest.iter().rev().take_while(|byte| **byte == 0).count()]
}

/// How tarfile ends an archive: nothing but zeros after the last member's data, its block filled, two blocks of
/// zeros, and then zeros up to a whole record.
fn ends_as_tarfile_ends(tar: &[u8]) -> bool {
    let members = portable_linux::tar_members(tar).unwrap();
    let (_, data) = members.last().unwrap();
    let end = offset_in(tar, data) + data.len();
    tar[end..].iter().all(|byte| *byte == 0)
        && tar.len() == (end.next_multiple_of(BLOCK) + 2 * BLOCK).next_multiple_of(RECORD)
}

#[test]
fn test_the_portable_zip_is_the_pythons() {
    let tmp = Temp::new("pm-portable");
    copytree(&data("portable"), &tmp.join("in"));
    let made = portable::build(
        &tmp.join("in").join("Chrome-bin"),
        &tmp.join("dist"),
        "win-x64-avx2",
        &tmp.join("in").join("thoron_launcher.exe"),
        &tmp.join("in").join("thoron_update.exe"),
        portable::EPOCH,
        true,
    )
    .unwrap();
    assert!(read(&made.zip.unwrap()) == read(&data("portable/python.zip")));
}

#[test]
fn test_the_linux_package_and_its_update_zip_are_the_pythons() {
    let tmp = Temp::new("pm-linux");
    let archive = portable_linux::build(
        &data("linux/thoron.deb"),
        &tmp.join("dist"),
        "linux-x64-avx2",
        portable_linux::EPOCH,
        None,
    )
    .unwrap();
    let (ours_xz, pythons_xz) = (read(&archive), read(&data("linux/python.tar.xz")));
    let ours = xz::decompress(&ours_xz).unwrap();
    let pythons = xz::decompress(&pythons_xz).unwrap();
    // the tar inside is this program's own: always Python's, but for the launcher, which is this program's text
    let (at, pythons_at) = (launcher_at(&ours), launcher_at(&pythons));
    assert!(ours[at.clone()] == *portable_linux::LAUNCHER_TEXT.as_bytes());
    assert_eq!(at.start, pythons_at.start);
    assert!(
        ours[..at.start - BLOCK] == pythons[..at.start - BLOCK],
        "the members before the launcher"
    );
    // the rule gives the Python's own header back, so it is the Python's; ours follows it for the new length
    assert!(
        header_for_size(&pythons, pythons_at.start, pythons_at.len())
            == pythons[pythons_at.start - BLOCK..pythons_at.start]
    );
    assert!(
        ours[at.start - BLOCK..at.start] == header_for_size(&pythons, pythons_at.start, at.len()),
        "the launcher's header"
    );
    assert!(
        ours[at.end..at.end.next_multiple_of(BLOCK)]
            .iter()
            .all(|byte| *byte == 0),
        "the zeros that fill the launcher's last block"
    );
    assert!(
        after(&ours, at.end) == after(&pythons, pythons_at.end),
        "the members after the launcher"
    );
    assert!(
        ends_as_tarfile_ends(&pythons) && ends_as_tarfile_ends(&ours),
        "the end of the archive"
    );
    // the .xz around it is what the system's liblzma (Windows' tar.exe, the xz program elsewhere) makes of that tar
    // at preset 9
    assert!(
        xz::compress(&ours, 9).unwrap() == ours_xz,
        "the package's .xz is not what this system's liblzma makes of its tar at preset 9"
    );
    // and that is Python's bytes where that liblzma encodes as the one Python shipped
    assert!(
        xz::compress(&pythons, 9).unwrap() == pythons_xz,
        "this system's liblzma packs Python's tar into other bytes than Python's lzma"
    );
    let update = portable_linux::update_zip(&archive, &tmp.join("up")).unwrap();
    assert_eq!(
        update.file_name().unwrap().to_string_lossy(),
        format!("thoron-{VERSION}-linux-x64-avx2-update.zip")
    );
    assert!(read(&update) == read(&data("linux/python-update.zip")));
}

#[test]
fn test_the_delta_is_the_pythons() {
    let tmp = Temp::new("pm-delta");
    copytree(&data("delta"), &tmp.join("in"));
    let out = tmp.join("made.delta");
    // a Zucchini that makes no patch: every changed file goes whole, as with Python's run
    let mut tool = |line: &[String]| -> Result<i64, String> {
        assert_eq!(line[1], "-gen", "no patch is applied: {line:?}");
        Ok(1)
    };
    let report = delta::make(
        &tmp.join("in").join("old"),
        &tmp.join("in").join("new"),
        Path::new("zucchini.exe"),
        &out,
        Some(tmp.path()),
        &mut tool,
    )
    .unwrap();
    assert_eq!((report.from.as_str(), report.to.as_str()), (VERSION, "158.0.8127.3001"));
    assert!(read(&out) == read(&data("delta/python.delta")));
}

#[test]
fn test_the_apt_index_is_the_pythons() {
    let mut stanzas = Vec::new();
    for (name, variant) in [
        ("linux-x64-avx2", "linux-x64-avx2"),
        ("linux-arm64-armv8", "linux-arm64-armv8"),
    ] {
        let deb = read(&data(&format!("apt/thoron-{VERSION}-{name}.deb")));
        let made = apt_repo::variant_deb(&deb, variant).unwrap();
        // named for its variant already: the same file, never written again with a time
        assert!(made == deb);
        let file = apt_repo::deb_name(&apt_repo::control_of(&made).unwrap()).unwrap();
        stanzas.push(apt_repo::packages_stanza(&made, &file).unwrap());
    }
    let packages = stanzas.join("\n").into_bytes();
    assert!(packages == read(&data("apt/python-Packages")));
    // made on Windows: byte 9 is the system zlib names (10 there, 3 on Linux), as Python's gzip writes it
    let mut want = read(&data("apt/python-Packages.gz"));
    want[9] = if cfg!(windows) { 10 } else { 3 };
    assert!(deflate::gzip(&packages) == want);
}
