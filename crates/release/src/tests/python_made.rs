// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The packages these programs write, byte for byte against packages the Python tools made from the same made-up
//! inputs (tests/data/python-made, made with the Python tools as they were before they were removed): the
//! portable .zip, the Linux portable .tar.xz and its update .zip, a .delta, and the APT index (Packages,
//! Packages.gz).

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
    let ours = read(&archive);
    let pythons = read(&data("linux/python.tar.xz"));
    // the tar inside is this program's own: always Python's
    assert!(xz::decompress(&ours).unwrap() == xz::decompress(&pythons).unwrap());
    // the .xz around it is the system's liblzma (Windows' tar.exe, the xz program elsewhere): Python's bytes where
    // that liblzma encodes as the one Python shipped
    assert!(
        ours == pythons,
        "the .tar.xz holds Python's tar, but this system's liblzma packed it into other bytes than Python's lzma"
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
