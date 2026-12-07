// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! What this crate takes from Python's standard library, against what Python gives.

use std::fs;

use super::{args, Temp};
use crate::util;
use thoron_release::zip::{self, ZipInfo};

#[test]
fn test_normpath_as_os_path_has_it() {
    assert_eq!(
        util::normpath_for("c:\\SCRATCH\\a folder\\.\\ThoronPortable", true), // privacy-check: allow
        "c:\\SCRATCH\\a folder\\ThoronPortable"                               // privacy-check: allow
    );
    assert_eq!(util::normpath_for("C:/x//y/../z/", true), "C:\\x\\z"); // privacy-check: allow
    assert_eq!(util::normpath_for("..\\a\\..\\..\\b", true), "..\\..\\b");
    assert_eq!(
        util::normpath_for("\\\\server\\share\\a\\..\\b", true),
        "\\\\server\\share\\b"
    );
    assert_eq!(util::normpath_for("", true), ".");
    assert_eq!(util::normpath_for("/a//b/./c/../d", false), "/a/b/d");
    assert_eq!(util::normpath_for("//a/b", false), "//a/b");
    assert_eq!(util::normpath_for("///a/b", false), "/a/b");
    assert_eq!(util::normpath_for("../x/..", false), "..");
}

#[test]
fn test_b64decode_as_python_reads_by_default() {
    assert_eq!(util::b64decode("RFBBUEk=").unwrap(), b"DPAPI");
    // what is not of the alphabet is passed over
    assert_eq!(util::b64decode("RFB BUE\nk=").unwrap(), b"DPAPI");
    assert_eq!(util::b64decode("%%%").unwrap(), b"");
    assert_eq!(util::b64decode("YQ==trailing").unwrap(), b"a"); // a complete pad ends the data
    assert_eq!(util::b64decode("YQ").unwrap_err(), "Incorrect padding");
    assert_eq!(
        util::b64decode("YWJjZ").unwrap_err(),
        "Invalid base64-encoded string: number of data characters (5) cannot be 1 more than a multiple of 4"
    );
}

#[test]
fn test_list2cmdline_as_subprocess_writes_it() {
    let line = util::list2cmdline(&args(&["a b", "", "x\"y", "c:\\dir\\", "d\\\"e", "plain"])); // privacy-check: allow
    assert_eq!(line, "\"a b\" \"\" x\\\"y c:\\dir\\ d\\\\\\\"e plain"); // privacy-check: allow
    assert_eq!(util::list2cmdline(&args(&["has space\\"])), "\"has space\\\\\"");
}

#[test]
fn test_extractall_keeps_every_member_inside() {
    let tmp = Temp::new("extract");
    let archive = tmp.path().join("a.zip");
    let mut z = zip::Writer::create(&archive, true).unwrap();
    for (name, data) in [
        ("top/a.txt", b"a".as_slice()),
        ("../outside.txt", b"never outside"),
        ("top/sub/", b""),
    ] {
        let info = ZipInfo::new(name, zip::date_time(315_532_800)).unwrap();
        z.writestr(info, data).unwrap();
    }
    z.close().unwrap();
    let place = tmp.path().join("place");
    util::extractall(&archive, &place).unwrap();
    assert_eq!(fs::read(place.join("top").join("a.txt")).unwrap(), b"a");
    assert!(place.join("top").join("sub").is_dir());
    assert_eq!(fs::read(place.join("outside.txt")).unwrap(), b"never outside");
    assert!(!tmp.path().join("outside.txt").exists());
}

#[test]
fn test_an_exception_is_named_as_type_e_name_names_it() {
    // f"{type(e).__name__}: {e}" and repr(e) of the Python: the class without its module
    let json = thoron_qa::Error::Value("Expecting value: line 1 column 1 (char 0)".into());
    assert_eq!(crate::util::type_name(&json), "JSONDecodeError");
    assert_eq!(
        crate::session_golden::exception_repr(&json),
        "JSONDecodeError('Expecting value: line 1 column 1 (char 0)')"
    );
    assert_eq!(
        crate::util::type_name(&thoron_qa::Error::Os("HTTP Error 404: x".into())),
        "HTTPError"
    );
}
