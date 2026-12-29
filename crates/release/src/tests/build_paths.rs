// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The tests of the build-path check of `release prepare` (ROADMAP P2.31).

use std::fs;
use std::path::{Path, PathBuf};

use thoron_common::tar::{self, Header};
use thoron_common::{deflate, xz};

use super::elf_check::ar_member;
use super::portable_linux::deb_with;
use super::support::Temp;
use crate::release as rel;

fn utf16(text: &str) -> Vec<u8> {
    text.encode_utf16().flat_map(u16::to_le_bytes).collect()
}

fn pattern(paths: &[&str]) -> regex::bytes::Regex {
    rel::path_pattern(&paths.iter().map(|p| p.to_string()).collect::<Vec<_>>()).unwrap()
}

fn found(paths: &[&str], data: &[u8]) -> usize {
    rel::path_problems("a.exe", data, &pattern(paths)).len()
}

#[test]
fn test_the_paths_are_looked_for_with_forward_slashes_and_once() {
    // a folder that is not there, absolute on this system, given with a slash at the end and without
    let (with_end, without) = if cfg!(windows) {
        (r"C:\thoron-no-such\src\", "C:/thoron-no-such/src")
    } else {
        ("/thoron-no-such/src/", "/thoron-no-such/src")
    };
    let paths = rel::build_paths(
        &[Path::new(with_end), Path::new(without)],
        Some("someone"),
        Some("BUILDPC"),
    );
    assert_eq!(paths, [without, "/Users/someone/", "/home/someone/", "//BUILDPC/"]); // privacy-check: allow
    assert!(rel::build_paths(&[], Some(""), None).is_empty());
}

#[test]
fn test_a_relative_folder_is_looked_for_as_the_folder_it_names() {
    // `--repo .` is the folder prepare runs in, never the dot; `src` is never the bare word
    // as written, then with links followed: the folder prepare runs in either way, never the dot
    let written = std::path::absolute(".").unwrap().to_string_lossy().replace('\\', "/");
    let paths = rel::build_paths(&[Path::new("."), Path::new("src")], None, None);
    assert_eq!(paths[0], written.trim_start_matches("//?/").trim_end_matches('/'));
    assert!(paths.iter().all(|p| p.len() > 3 && p != "src"));
}

#[test]
fn test_a_path_is_found_with_either_slash_in_any_case_and_as_utf16() {
    let paths = ["C:/work/src", "/Users/someone/"]; // privacy-check: allow
    assert_eq!(found(&paths, br"panicked at C:\Work\SRC\lib.rs"), 1);
    assert_eq!(found(&paths, b"c:/work/src/lib.rs"), 1);
    assert_eq!(found(&paths, &utf16(r"C:\Users\someone\x")), 1); // privacy-check: allow
                                                                 // the name alone is no path; another folder is not this one
    assert_eq!(found(&paths, b"someone wrote this"), 0);
    assert_eq!(found(&paths, b"C:/work/srd"), 0);
    assert_eq!(found(&paths, b""), 0);
}

#[test]
fn test_an_escaped_path_with_doubled_slashes_is_found() {
    let paths = ["C:/work/src"];
    assert_eq!(found(&paths, br#"{"file": "C:\\work\\src\\lib.rs"}"#), 1);
    assert_eq!(found(&paths, &utf16(r"C:\\work\\src")), 1);
}

#[test]
fn test_what_was_found_is_counted_and_never_shown() {
    let problems = rel::path_problems("a.exe", b"C:/work/src/a C:/work/src/b", &pattern(&["C:/work/src"]));
    assert_eq!(
        problems,
        ["a.exe holds a path of the build PC in 2 place(s); build it with its paths remapped (docs/release/TOOLS.md)"]
    );
    assert!(!problems[0].contains("work"));
}

#[test]
fn test_a_name_with_letters_outside_ascii_is_found_too() {
    let paths = ["/Users/J\u{f6}rg/"]; // privacy-check: allow
    assert_eq!(found(&paths, "C:\\Users\\J\u{f6}rg\\x".as_bytes()), 1); // privacy-check: allow
    assert_eq!(found(&paths, &utf16("C:/Users/J\u{f6}rg/x")), 1); // privacy-check: allow
}

#[test]
fn test_every_file_of_a_folder_is_listed_by_its_path_from_the_root() {
    let tmp = Temp::new("build-paths");
    let root = tmp.path();
    fs::create_dir_all(root.join("160.0.1/Locales")).unwrap();
    fs::write(root.join("thoron.exe"), b"x").unwrap();
    fs::write(root.join("160.0.1/Locales/en-US.pak"), b"x").unwrap();
    let names: Vec<String> = rel::files_under(root, root).into_iter().map(|(n, _)| n).collect();
    assert_eq!(names, ["160.0.1/Locales/en-US.pak", "thoron.exe"]);
}

#[test]
fn test_the_check_fails_closed() {
    let tmp = Temp::new("build-paths");
    let paths = vec!["C:/work/src".to_string()];
    // nothing to look for is a problem, not a pass
    assert_eq!(
        rel::shipped_path_problems(&[], None, &[]),
        ["no folder of the build PC to look for"]
    );
    // a folder where a file should be cannot be read: a problem; a missing file is left to the checks that ask
    let folder: PathBuf = tmp.path().join("a-folder");
    fs::create_dir_all(&folder).unwrap();
    let missing = tmp.path().join("missing.exe");
    let problems = rel::shipped_path_problems(&[("a.exe".into(), folder), ("m.exe".into(), missing)], None, &paths);
    assert_eq!(problems.len(), 1);
    assert!(problems[0].starts_with("a.exe could not be read"), "{problems:?}");
    // a package that is no package
    let bad = tmp.path().join("thoron.deb");
    fs::write(&bad, b"not a deb").unwrap();
    let problems = rel::shipped_path_problems(&[], Some(&bad), &paths);
    assert!(problems[0].starts_with("thoron.deb could not be read"), "{problems:?}");
}

#[test]
fn test_every_file_the_linux_package_installs_is_read() {
    let tmp = Temp::new("build-paths");
    let deb = tmp.path().join("thoron.deb");
    let files = vec![
        ("opt/kuchisofts/thoron/thoron".to_string(), b"ELF".to_vec()),
        (
            "opt/kuchisofts/thoron/libEGL.so".to_string(),
            b"built in /home/someone/src".to_vec(), // privacy-check: allow
        ),
    ];
    fs::write(&deb, deb_with(&files, "160.0.8195.4500", &[], &[])).unwrap();
    let paths = vec!["/home/someone/".to_string()]; // privacy-check: allow
    assert_eq!(
        rel::shipped_path_problems(&[], Some(&deb), &paths),
        ["thoron.deb: opt/kuchisofts/thoron/libEGL.so holds a path of the build PC in 1 place(s); build it with its \
          paths remapped (docs/release/TOOLS.md)"]
    );
}

/// A tar member's header as dpkg-deb writes it: the file `./name`, owned by the user and the group `owner` ("":
/// it names no owner).
fn owned(name: &str, owner: &str) -> Header {
    let mut header = Header::new(&format!("./{name}"));
    header.uname = owner.into();
    header.gname = owner.into();
    header
}

/// A .deb of a control archive and a data archive, each given as its members: a header, and a file's bytes. The
/// archives are tars of `format`: dpkg-deb writes GNU tars, with the owner's name in the header itself.
fn deb_of(format: tar::Format, control: &[(Header, &[u8])], data: &[(Header, &[u8])]) -> Vec<u8> {
    let archive = |members: &[(Header, &[u8])]| {
        let mut writer = tar::Writer::new(Vec::new(), format);
        for (header, bytes) in members {
            if header.kind == tar::SYMLINK {
                writer.add(header).unwrap();
            } else {
                writer.add_data(header, bytes).unwrap();
            }
        }
        xz::compress(&writer.finish().unwrap(), 6).unwrap()
    };
    let mut out = b"!<arch>\n".to_vec();
    out.extend(ar_member("debian-binary", b"2.0\n"));
    out.extend(ar_member("control.tar.xz", &archive(control)));
    out.extend(ar_member("data.tar.xz", &archive(data)));
    out
}

/// A package holds more than the bytes of the files it installs: the control archive with dpkg's scripts and
/// lists, the names and link targets of both archives, and the owner of each member. A package made outside
/// fakeroot names the user who built it in every member: the one place a release would carry the bare name.
#[test]
fn test_the_linux_package_is_read_beyond_the_files_it_installs() {
    let tmp = Temp::new("build-paths");
    let deb = tmp.path().join("thoron.deb");
    let paths = vec!["/home/someone/".to_string()]; // privacy-check: allow
    let problems = |control: &[(Header, &[u8])], data: &[(Header, &[u8])]| {
        fs::write(&deb, deb_of(tar::Format::Gnu, control, data)).unwrap();
        rel::shipped_path_problems(&[], Some(&deb), &paths)
    };
    let program = || (owned("opt/kuchisofts/thoron/thoron", "root"), &b"ELF"[..]);
    let control = || (owned("control", "root"), &b"Package: thoron-browser\n"[..]);
    // a package as fakeroot makes it holds nothing of the build PC; neither does a member that names no owner and
    // has root's numbers
    let nobody = (owned("opt/kuchisofts/thoron/resources.pak", ""), &b"PAK"[..]);
    assert_eq!(problems(&[control()], &[program(), nobody]), Vec::<String>::new());
    // a script of the control archive that holds a path
    let script = (
        owned("postinst", "root"),
        &b"#!/bin/sh\n# made in /home/someone/out\n"[..], // privacy-check: allow
    );
    assert_eq!(
        problems(&[control(), script], &[program()]),
        [
            "thoron.deb: control archive: postinst holds a path of the build PC in 1 place(s); build it with its \
          paths remapped (docs/release/TOOLS.md)"
        ]
    );
    // a link whose target is a path of the build PC
    let mut link = owned("opt/kuchisofts/thoron/lib.so", "root");
    link.kind = tar::SYMLINK;
    link.linkname = "/home/someone/out/lib.so".into(); // privacy-check: allow
    assert_eq!(
        problems(&[control()], &[program(), (link, &b""[..])]),
        [
            "thoron.deb: data.tar.xz names a path of the build PC in 1 member(s): a file's name, a link's target or a \
          pax record"
        ]
    );
    // made outside fakeroot: each member names the user who built it, or that user's group; the name is not shown
    let mut group_only = owned("opt/kuchisofts/thoron/libEGL.so", "root");
    group_only.gname = "someone".into();
    let found = problems(
        &[(owned("control", "someone"), &b"Package: thoron-browser\n"[..])],
        &[
            (owned("opt/kuchisofts/thoron/thoron", "someone"), &b"ELF"[..]),
            (group_only, &b"ELF"[..]),
            program(),
        ],
    );
    let said = |members: usize, archive: &str| {
        format!(
            "thoron.deb: {members} member(s) of {archive} are not owned by root: a package made outside fakeroot is \
             owned by the user who built it, by name or by number"
        )
    };
    assert_eq!(found, [said(1, "control.tar.xz"), said(2, "data.tar.xz")]);
    assert!(found.iter().all(|line| !line.contains("someone")));
    // a number is an owner too: a member that names nobody, or root, and is another user's or group's by number
    let mut by_number = owned("opt/kuchisofts/thoron/resources.pak", "");
    by_number.uid = 1000;
    let mut by_group = owned("opt/kuchisofts/thoron/libEGL.so", "root");
    by_group.gid = 1000;
    let mut control_by_number = owned("control", "root");
    control_by_number.uid = 1000;
    let found = problems(
        &[(control_by_number, &b"Package: thoron-browser\n"[..])],
        &[(by_number, &b"PAK"[..]), (by_group, &b"ELF"[..]), program()],
    );
    assert_eq!(found, [said(1, "control.tar.xz"), said(2, "data.tar.xz")]);
    assert!(found.iter().all(|line| !line.contains("1000")));
    // a pax tar keeps a name its header has no room for in a record of its own: it is read as well
    let long = "someone".repeat(6);
    let member = (owned("opt/kuchisofts/thoron/thoron", &long), &b"ELF"[..]);
    fs::write(&deb, deb_of(tar::Format::Pax, &[control()], &[member])).unwrap();
    assert_eq!(
        rel::shipped_path_problems(&[], Some(&deb), &paths),
        [said(1, "data.tar.xz")]
    );
}

/// A pax tar says more of a member than its header has room for, in records of any name. Each record is read for
/// the build PC's paths, also one that fills no field of the header, and an owner's number given in a record
/// counts as the header's.
#[test]
fn test_the_records_of_a_pax_tar_are_read() {
    let tmp = Temp::new("build-paths");
    let deb = tmp.path().join("thoron.deb");
    let paths = vec!["/home/someone/".to_string()]; // privacy-check: allow
    let problems = |member: Header| {
        let control = (owned("control", "root"), &b"Package: thoron-browser\n"[..]);
        fs::write(&deb, deb_of(tar::Format::Pax, &[control], &[(member, &b"ELF"[..])])).unwrap();
        rel::shipped_path_problems(&[], Some(&deb), &paths)
    };
    let program = || owned("opt/kuchisofts/thoron/thoron", "root");
    assert_eq!(problems(program()), Vec::<String>::new());
    // a record that is no field of the header: a comment
    let folder = "/home/someone/out"; // privacy-check: allow
    let mut noted = program();
    noted.pax = vec![("comment".into(), format!("made in {folder}"))];
    assert_eq!(
        problems(noted),
        [
            "thoron.deb: data.tar.xz names a path of the build PC in 1 member(s): a file's name, a link's target or a \
          pax record"
        ]
    );
    // a comment that holds no path is nothing
    let mut noted = program();
    noted.pax = vec![("comment".into(), "made by the packaging step".into())];
    assert_eq!(problems(noted), Vec::<String>::new());
    // the owner's number in a record
    let mut numbered = program();
    numbered.pax = vec![("uid".into(), "1000".into())];
    let not_roots = "thoron.deb: 1 member(s) of data.tar.xz are not owned by root: a package made outside fakeroot \
                     is owned by the user who built it, by name or by number";
    assert_eq!(problems(numbered), [not_roots]);
    // a record of the owner stands in the place of the header's field, which keeps what it replaced: whatever
    // the record gives, root's number and name too, the member is not seen to be root's
    for (key, value) in [("uid", "0"), ("gid", "none"), ("uname", "root"), ("gname", "root")] {
        let mut hidden = program();
        hidden.pax = vec![(key.into(), value.into())];
        assert_eq!(problems(hidden), [not_roots], "{key}");
    }
}

/// The package's changelog says when the package was made. Chromium's packaging step writes that date in UTC and
/// then runs debchange on the entry, which writes the time of the build machine's own zone when it sets the date.
/// A date with another offset than +0000 tells where the package was built. The offset is counted, never shown.
#[test]
fn test_a_changelog_that_gives_the_build_pcs_time_zone_is_a_problem() {
    let tmp = Temp::new("build-paths");
    let deb = tmp.path().join("thoron.deb");
    let paths = vec!["/home/someone/".to_string()]; // privacy-check: allow
    let problems = |name: &str, bytes: &[u8]| {
        let control = (owned("control", "root"), &b"Package: thoron-browser\n"[..]);
        fs::write(
            &deb,
            deb_of(tar::Format::Gnu, &[control], &[(owned(name, "root"), bytes)]),
        )
        .unwrap();
        rel::shipped_path_problems(&[], Some(&deb), &paths)
    };
    let entry = |offset: &str| {
        format!(
            "thoron-browser (160.0.8195.8002-1) stable; urgency=low\n\n  * Release Notes: none\n\n -- KuchiSofts \
             <KuchiSofts@users.noreply.github.com>  Mon, 02 Feb 2026 {} {offset}\n",
            ["12", "00", "00"].join(":")
        )
    };
    let log = "usr/share/doc/thoron-browser/changelog.Debian.gz";
    let said = |name: &str| {
        format!(
            "thoron.deb: {name} gives 1 date(s) in a time zone other than UTC, which tells where the package was \
             built; build the package with TZ=UTC"
        )
    };
    assert_eq!(
        problems(log, &deflate::gzip(entry("+0000").as_bytes())),
        Vec::<String>::new()
    );
    for offset in ["+0545", "-0930", "-0000"] {
        let found = problems(log, &deflate::gzip(entry(offset).as_bytes()));
        assert_eq!(found, [said(log)]);
        assert!(!found[0].contains(offset), "{found:?}");
    }
    // a changelog that is not packed is read as it is
    let plain = "usr/share/doc/thoron-browser/changelog";
    assert_eq!(problems(plain, entry("+0545").as_bytes()), [said(plain)]);
    // only a changelog is asked: another file may hold any date
    assert_eq!(
        problems("opt/kuchisofts/thoron/notes.txt", entry("+0545").as_bytes()),
        Vec::<String>::new()
    );
    // a changelog that cannot be opened is a problem, not a pass
    assert_eq!(
        problems(log, b"\x1f\x8bgarbage"),
        [format!(
            "thoron.deb: {log} could not be unpacked, so what it holds was not looked at"
        )]
    );
    // nor is one whose dates cannot be seen to be in UTC: packed in a way that is not read, with its zone given
    // by a name, or with a date in another form than debchange's
    let unseen = |name: &str| {
        format!(
            "thoron.deb: {name} gives no date with its offset from UTC, as debchange writes it, so its dates cannot \
             be seen to be in UTC"
        )
    };
    let as_xz = "usr/share/doc/thoron-browser/changelog.Debian.xz";
    assert_eq!(
        problems(as_xz, &xz::compress(entry("+0545").as_bytes(), 6).unwrap()),
        [unseen(as_xz)]
    );
    assert_eq!(problems(log, &deflate::gzip(entry("CET").as_bytes())), [unseen(log)]);
    let iso = format!(
        " -- KuchiSofts  2026-02-02T{}{}\n",
        ["12", "00", "00"].join(":"),
        ["+05", "45"].join(":")
    );
    assert_eq!(problems(log, &deflate::gzip(iso.as_bytes())), [unseen(log)]);
    assert_eq!(problems(plain, b"thoron-browser: no entry yet\n"), [unseen(plain)]);
    // an entry in UTC does not pass the one beside it, whose closing line names its zone or gives no date
    let closes = |entries: usize| {
        format!(
            "thoron.deb: {log} closes {entries} of its entries with a date that has no offset from UTC, as \
             debchange writes it, so that date cannot be seen to be in UTC"
        )
    };
    let two = format!("{}\n{}", entry("+0000"), entry("CET"));
    assert_eq!(problems(log, &deflate::gzip(two.as_bytes())), [closes(1)]);
    let three = format!("{two}\nthoron-browser (1-1) stable; urgency=low\n\n -- KuchiSofts\n");
    assert_eq!(problems(log, &deflate::gzip(three.as_bytes())), [closes(2)]);
    // both said of one changelog: a closing line that is not read, and a date in another zone
    let mixed = format!("{}\n{}", entry("+0545"), entry("CET"));
    assert_eq!(problems(log, &deflate::gzip(mixed.as_bytes())), [closes(1), said(log)]);
}

/// A file the package installs packed is read unpacked too: what gzip holds is not found in its bytes. One that
/// cannot be unpacked is a problem, whatever it is and whichever archive holds it.
#[test]
fn test_a_packed_file_of_the_linux_package_is_read_unpacked() {
    let tmp = Temp::new("build-paths");
    let deb = tmp.path().join("thoron.deb");
    let paths = vec!["/home/someone/".to_string()]; // privacy-check: allow
    fn members<'a>(files: &[(&str, &'a [u8])]) -> Vec<(Header, &'a [u8])> {
        files
            .iter()
            .map(|(name, bytes)| (owned(name, "root"), *bytes))
            .collect()
    }
    let problems = |control: &[(&str, &[u8])], data: &[(&str, &[u8])]| {
        fs::write(&deb, deb_of(tar::Format::Gnu, &members(control), &members(data))).unwrap();
        rel::shipped_path_problems(&[], Some(&deb), &paths)
    };
    let said = |file: &str| {
        format!(
            "thoron.deb: {file} (unpacked) holds a path of the build PC in 1 place(s); build it with its paths \
             remapped (docs/release/TOOLS.md)"
        )
    };
    let unread = |file: &str| format!("thoron.deb: {file} could not be unpacked, so what it holds was not looked at");
    let control: (&str, &[u8]) = ("control", b"Package: thoron-browser\n");
    let page = "usr/share/man/man1/thoron-browser.1.gz";
    let log = "usr/share/doc/thoron-browser/changelog.Debian.gz";
    // a text long enough to be packed, with a folder of the build PC in it
    let folder = "/home/someone/out"; // privacy-check: allow
    let made_in = format!(
        "{}made in {folder}\n",
        ".\\\" the manual page of the browser\n".repeat(8)
    );
    let entry = format!(
        "thoron-browser (160.0.8195.8002-1) stable; urgency=low\n\n  * Built in {folder}\n\n -- KuchiSofts  Mon, \
         02 Feb 2026 {} +0000\n",
        ["12", "00", "00"].join(":")
    );
    // packed files that hold nothing of the build PC
    let clean = deflate::gzip(b".\\\" the manual page of the browser\n");
    assert_eq!(problems(&[control], &[(page, clean.as_slice())]), Vec::<String>::new());
    // a manual page and a changelog with a path inside: not seen in the packed bytes, found unpacked
    let packed = deflate::gzip(made_in.as_bytes());
    assert!(!String::from_utf8_lossy(&packed).contains("someone"));
    assert_eq!(problems(&[control], &[(page, packed.as_slice())]), [said(page)]);
    let packed_log = deflate::gzip(entry.as_bytes());
    assert_eq!(problems(&[control], &[(log, packed_log.as_slice())]), [said(log)]);
    // the control archive's files are read the same way
    assert_eq!(
        problems(&[control, ("notes.gz", packed.as_slice())], &[(page, clean.as_slice())]),
        [said("control archive: notes.gz")]
    );
    // what is named as packed and cannot be unpacked is a problem, in either archive and whatever it is
    let other = "opt/kuchisofts/thoron/data.GZ";
    assert_eq!(
        problems(
            &[control, ("notes.gz", &b"not gzip"[..])],
            &[(page, &b"\x1f\x8bgarbage"[..]), (other, &b"not gzip either"[..])]
        ),
        [unread("control archive: notes.gz"), unread(page), unread(other)]
    );
}
