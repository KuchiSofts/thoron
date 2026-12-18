// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The browser binary a measurement ran, by its SHA-256 (ROADMAP Q.16): which file it is on Windows and on Linux,
//! and the line a text report holds it on.

use std::fs;

use super::Temp;
use crate::binary::*;

fn put(path: &std::path::Path, data: &[u8]) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, data).unwrap();
}

#[test]
fn test_on_windows_the_binary_is_chrome_dll_of_the_version_folder() {
    let tmp = Temp::new("binary-windows");
    let folder = tmp.path().join("Chrome-bin");
    let exe = folder.join("thoron.exe");
    put(&exe, b"launcher");
    assert_eq!(browser_binary(&exe, true, None), None);
    assert_eq!(binary_sha256_on(&exe, true, None), "");
    // the one version folder beside the program
    put(&folder.join("158.0.8127.3000").join("chrome.dll"), b"engine 3000");
    assert_eq!(
        browser_binary(&exe, true, None),
        Some(folder.join("158.0.8127.3000").join("chrome.dll"))
    );
    assert_eq!(binary_sha256_on(&exe, true, None), bytes_sha256(b"engine 3000"));
    // after an update two of them: only the version that is named says which ran
    put(&folder.join("158.0.8127.3010").join("chrome.dll"), b"engine 3010");
    assert_eq!(browser_binary(&exe, true, None), None);
    assert_eq!(
        binary_sha256_on(&exe, true, Some("158.0.8127.3010")),
        bytes_sha256(b"engine 3010")
    );
    // a named version whose folder holds none is not another folder's
    assert_eq!(browser_binary(&exe, true, Some("158.0.8127.2900")), None);
    // a folder that is not named as a version is not one
    fs::remove_dir_all(folder.join("158.0.8127.3010")).unwrap();
    put(&folder.join("Extensions").join("chrome.dll"), b"not it");
    assert_eq!(binary_sha256_on(&exe, true, None), bytes_sha256(b"engine 3000"));
    // a build's out folder, or the program in the version folder: chrome.dll beside it
    let out = tmp.path().join("out");
    put(&out.join("thoron.exe"), b"program");
    put(&out.join("chrome.dll"), b"engine of the out folder");
    assert_eq!(
        binary_sha256_on(&out.join("thoron.exe"), true, Some("158.0.8127.3000")),
        bytes_sha256(b"engine of the out folder")
    );
}

#[test]
fn test_on_linux_the_binary_is_the_program_that_was_started() {
    let tmp = Temp::new("binary-linux");
    let program = tmp.path().join("opt").join("thoron");
    assert_eq!(browser_binary(&program, false, None), None);
    put(&program, b"\x7fELF the browser");
    assert_eq!(
        binary_sha256_on(&program, false, None),
        bytes_sha256(b"\x7fELF the browser")
    );
    // the version does not matter: the program is the browser
    assert_eq!(
        binary_sha256_on(&program, false, Some("158.0.8127.3000")),
        bytes_sha256(b"\x7fELF the browser")
    );
    #[cfg(unix)]
    {
        // a link (/usr/bin/thoron) is followed to the program it names
        let link = tmp.path().join("thoron-link");
        std::os::unix::fs::symlink(&program, &link).unwrap();
        assert_eq!(
            browser_binary(&link, false, None),
            Some(fs::canonicalize(&program).unwrap())
        );
    }
}

#[test]
fn test_the_hash_is_lower_case_hex_and_a_text_report_holds_it_on_a_line() {
    assert_eq!(
        bytes_sha256(b"abc"),
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
    assert_eq!(FIELD, "binary_sha256");
    assert_eq!(line(&"ab".repeat(32)), format!("binary_sha256: {}", "ab".repeat(32)));
    assert_eq!(line(""), "binary_sha256: unknown");
    // what a release reads back from it
    let text = format!("Build: 1.2.3.4\n{}\nSOAK: PASSED\n", line(&bytes_sha256(b"abc")));
    assert_eq!(
        thoron_release::release::evidence_binary(&text),
        Some(bytes_sha256(b"abc"))
    );
    assert_eq!(thoron_release::release::evidence_binary(&line("")), None);
}

#[test]
fn test_the_binary_of_a_deb_is_the_program_it_installs() {
    let tmp = Temp::new("binary-deb");
    let deb = tmp.path().join("thoron-browser_1_amd64.deb");
    assert_eq!(deb_binary_sha256(&deb), "");
    fs::write(&deb, b"!<arch>\n").unwrap();
    assert_eq!(deb_binary_sha256(&deb), "");
    // an `ar` archive with a plain data.tar that installs the program and a link to it
    let mut writer = thoron_common::tar::Writer::new(Vec::new(), thoron_common::tar::Format::Pax);
    for (name, data) in [
        (
            "./opt/kuchisofts/thoron/thoron",
            b"\x7fELF the stripped browser".as_slice(),
        ),
        ("./opt/kuchisofts/thoron/resources.pak", b"PAK".as_slice()),
    ] {
        writer.add_data(&thoron_common::tar::Header::new(name), data).unwrap();
    }
    let data = writer.finish().unwrap();
    let mut ar = b"!<arch>\n".to_vec();
    let header = format!(
        "{:<16}{:<12}{:<6}{:<6}{:<8}{:<10}`\n",
        "data.tar/",
        0,
        0,
        0,
        "100644",
        data.len()
    );
    ar.extend(header.into_bytes());
    ar.extend(&data);
    fs::write(&deb, ar).unwrap();
    assert_eq!(deb_binary_sha256(&deb), bytes_sha256(b"\x7fELF the stripped browser"));
}
