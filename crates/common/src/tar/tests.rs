// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

use super::*;
use crate::{sha256, xz};
use std::fs;
use std::path::Path;

const EPOCH: i64 = 315_532_800;

fn data(name: &str) -> Vec<u8> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/tar").join(name);
    fs::read(&path).unwrap_or_else(|error| panic!("{}: {error}", path.display()))
}

fn member(name: &str, kind: u8) -> Header {
    Header {
        kind,
        ..Header::new(name)
    }
}

type Members = Vec<(Header, Option<Vec<u8>>)>;

/// The members tests/data/tar/{ustar,gnu,pax}.tar were written with, by Python 3.12's tarfile.
fn base() -> Members {
    let long = format!("top/{}name.bin", "sub-folder/".repeat(9));
    let mut long_data: Vec<u8> = (0..=255u8).chain(0..=255u8).collect();
    long_data.extend([b'x'; 188]);
    vec![
        (
            Header {
                mode: 0o755,
                mtime: EPOCH,
                ..member("top", DIRECTORY)
            },
            None,
        ),
        (
            Header {
                mtime: EPOCH,
                ..member("top/readme.txt", REGULAR)
            },
            Some(b"hello\n".to_vec()),
        ),
        (
            Header {
                mtime: EPOCH,
                ..member("top/empty", REGULAR)
            },
            Some(Vec::new()),
        ),
        (
            Header {
                linkname: "readme.txt".into(),
                mode: 0o777,
                mtime: EPOCH,
                ..member("top/link", SYMLINK)
            },
            None,
        ),
        (
            Header {
                linkname: "top/readme.txt".into(),
                mtime: EPOCH,
                ..member("top/hard", HARD_LINK)
            },
            None,
        ),
        (
            Header {
                mtime: EPOCH,
                mode: 0o600,
                ..member(&long, REGULAR)
            },
            Some(long_data),
        ),
        (
            Header {
                mode: 0o4755,
                uid: 1000,
                gid: 1000,
                uname: "builder".into(),
                gname: "staff".into(),
                mtime: 1_700_000_000,
                ..member("top/tool", REGULAR)
            },
            Some(b"#!/bin/sh\necho hi\n".to_vec()),
        ),
        (
            Header {
                devmajor: 1,
                devminor: 3,
                mode: 0o666,
                ..member("top/null", CHAR_DEVICE)
            },
            None,
        ),
        (member("top/fifo", FIFO), None),
        (
            Header {
                mode: 0o700,
                ..member("top/sub/", DIRECTORY)
            },
            None,
        ),
        (
            Header {
                mtime: EPOCH,
                ..member("top/na\u{ef}ve-\u{444}\u{430}\u{439}\u{43b}.txt", REGULAR)
            },
            Some("\u{fc}n\u{ef}code\n".as_bytes().to_vec()),
        ),
        (member(&"x".repeat(100), REGULAR), Some(b"exactly one hundred".to_vec())),
    ]
}

fn extra_long() -> Members {
    vec![
        (
            member(&format!("top/{}end.txt", "very-long-folder-name-".repeat(8)), REGULAR),
            Some(b"long".to_vec()),
        ),
        (
            Header {
                linkname: format!("../{}end", "target-".repeat(20)),
                ..member("top/longlink", SYMLINK)
            },
            None,
        ),
        (
            Header {
                uid: (1 << 21) + 5,
                gid: 7,
                mtime: EPOCH,
                ..member("top/bigid", REGULAR)
            },
            Some(b"id".to_vec()),
        ),
        (
            Header {
                mtime: -1,
                ..member("top/before-1970", REGULAR)
            },
            Some(b"old".to_vec()),
        ),
    ]
}

fn pax_extra() -> Members {
    vec![
        (
            Header {
                uname: "b\u{fc}cher".into(),
                gname: "g".repeat(40),
                ..member("top/owner", REGULAR)
            },
            Some(b"o".to_vec()),
        ),
        (
            Header {
                pax: vec![("comment".into(), "made by a test".into())],
                ..member("top/commented", REGULAR)
            },
            Some(b"c".to_vec()),
        ),
    ]
}

fn write(format: Format, members: &Members) -> Vec<u8> {
    let mut writer = Writer::new(Vec::new(), format);
    for (header, content) in members {
        match content {
            Some(bytes) => writer.add_data(header, bytes).unwrap(),
            None => writer.add(header).unwrap(),
        }
    }
    writer.finish().unwrap()
}

#[test]
fn the_bytes_are_the_ones_python_writes() {
    assert!(write(Format::Ustar, &base()) == data("ustar.tar"));
    assert!(write(Format::Gnu, &[base(), extra_long()].concat()) == data("gnu.tar"));
    assert!(write(Format::Pax, &[base(), extra_long(), pax_extra()].concat()) == data("pax.tar"));
}

#[test]
fn what_python_refuses_is_refused() {
    let refusal = |format, header: Header| header_bytes(&header, format).unwrap_err().to_string();
    let long_link = Header {
        linkname: "l".repeat(101),
        ..member("a", SYMLINK)
    };
    assert_eq!(refusal(Format::Ustar, long_link), "linkname is too long");
    assert_eq!(
        refusal(Format::Ustar, member(&"n".repeat(101), REGULAR)),
        "name is too long"
    );
    let big = Header {
        uid: 1 << 21,
        ..member("a", REGULAR)
    };
    assert_eq!(refusal(Format::Ustar, big.clone()), "overflow in number field");
    assert!(header_bytes(&big, Format::Gnu).is_ok());
    assert!(header_bytes(&big, Format::Pax).is_ok());
    let huge = Header {
        uid: 1 << 56,
        ..member("a", REGULAR)
    };
    assert_eq!(refusal(Format::Gnu, huge), "overflow in number field");
    // fewer bytes than the header says
    let mut writer = Writer::new(Vec::new(), Format::Pax);
    let short = Header {
        size: 10,
        ..member("a", REGULAR)
    };
    let error = writer.add_reader(&short, &mut &b"abc"[..]).unwrap_err();
    assert_eq!(error.to_string(), "unexpected end of data");
}

/// A member as tests/data/tar/expected.txt has it: what Python's tarfile reads, a line each.
fn line(archive: &str, header: &Header, content: &[u8]) -> String {
    let pax: Vec<String> = header.pax.iter().map(|(k, v)| format!("{k}={v}")).collect();
    let digest = if header.is_file() {
        sha256::hex(&sha256::digest(content))
    } else {
        "-".into()
    };
    [
        archive.to_string(),
        header.name.clone(),
        header.kind.to_string(),
        format!("{:o}", header.mode),
        header.uid.to_string(),
        header.gid.to_string(),
        header.size.to_string(),
        header.mtime.to_string(),
        header.linkname.clone(),
        header.uname.clone(),
        header.gname.clone(),
        header.devmajor.to_string(),
        header.devminor.to_string(),
        pax.join("|"),
        digest,
    ]
    .join("\t")
}

#[test]
fn archives_are_read_as_python_reads_them() {
    // written by Python's tarfile, GNU tar 1.35 (--format=gnu, and --format=posix with a global record) and
    // Windows' bsdtar 3.8 (--format pax)
    let mut lines = Vec::new();
    for archive in [
        "ustar.tar",
        "gnu.tar",
        "pax.tar",
        "gnutar-gnu.tar",
        "gnutar-posix.tar",
        "bsdtar-pax.tar",
    ] {
        let bytes = data(archive);
        let mut reader = Reader::new(&bytes[..]);
        while let Some(header) = reader.next_member().unwrap() {
            let content = reader.data().unwrap();
            lines.push(line(archive, &header, &content));
        }
    }
    let expected = String::from_utf8(data("expected.txt")).unwrap();
    let expected: Vec<&str> = expected.lines().collect();
    assert_eq!(lines.len(), expected.len());
    for (got, want) in lines.iter().zip(expected) {
        assert_eq!(got, want);
    }
}

#[test]
fn members_of_an_archive_in_memory_are_the_reader_s() {
    for archive in ["ustar.tar", "gnu.tar", "pax.tar", "gnutar-posix.tar"] {
        let bytes = data(archive);
        let mut reader = Reader::new(&bytes[..]);
        let mut want = Vec::new();
        while let Some(header) = reader.next_member().unwrap() {
            want.push((header, reader.data().unwrap()));
        }
        let got = members(&bytes).unwrap();
        assert_eq!(got.len(), want.len(), "{archive}");
        for ((header, content), (want_header, want_content)) in got.iter().zip(&want) {
            assert_eq!((header, *content), (want_header, &want_content[..]), "{archive}");
        }
    }
    // a file's data cut short, as thoron-release's reader said it
    let mut writer = Writer::new(Vec::new(), Format::Pax);
    writer.add_data(&member("a", REGULAR), &[7u8; 600]).unwrap();
    let whole = writer.finish().unwrap();
    for cut in [BLOCK + 100, BLOCK + 600, 2 * BLOCK + 100] {
        assert_eq!(
            members(&whole[..cut]).unwrap_err().to_string(),
            "unexpected end of data",
            "{cut}"
        );
    }
    assert_eq!(members(&whole[..3 * BLOCK]).unwrap().len(), 1);
    assert_eq!(members(b"").unwrap_err().to_string(), "empty file");
}

#[test]
fn data_left_unread_is_skipped() {
    let bytes = data("gnu.tar");
    let mut reader = Reader::new(&bytes[..]);
    let mut names = Vec::new();
    while let Some(header) = reader.next_member().unwrap() {
        if header.name == "top/readme.txt" {
            let mut first = [0u8; 2];
            reader.read_exact(&mut first).unwrap();
            assert_eq!(&first, b"he");
        }
        names.push(header.name);
    }
    assert_eq!(names.len(), 16);
    assert_eq!(names[15], "top/before-1970");
}

#[test]
fn damage_is_reported_as_python_reports_it() {
    let error = |bytes: &[u8]| Reader::new(bytes).next_member().unwrap_err().to_string();
    assert_eq!(error(b""), "empty file");
    assert_eq!(error(&[1u8; 100]), "truncated header");
    let mut bytes = data("ustar.tar");
    bytes[0] ^= 1;
    assert_eq!(error(&bytes), "bad checksum");
    bytes[0] ^= 1;
    bytes[148..156].copy_from_slice(b"9999999\0");
    assert_eq!(error(&bytes), "invalid header");
    // only zeros: an empty archive
    assert!(Reader::new(&[0u8; 1024][..]).next_member().unwrap().is_none());

    // cut inside a member's data (Python: "unexpected end of data" after two members), or after it (the end)
    let bytes = data("ustar.tar");
    let names = |cut: usize| {
        let mut reader = Reader::new(&bytes[..cut]);
        let mut names = Vec::new();
        while let Ok(Some(header)) = reader.next_member() {
            names.push(header.name);
        }
        names
    };
    assert_eq!(names(1536), ["top", "top/readme.txt"]);
    let mut reader = Reader::new(&bytes[..1100]);
    let mut seen = 0;
    let result = loop {
        match reader.next_member() {
            Ok(Some(_)) => seen += 1,
            other => break other,
        }
    };
    assert_eq!(result.unwrap_err().to_string(), "unexpected end of data");
    assert_eq!(seen, 2);
    let mut reader = Reader::new(&bytes[..1027]);
    reader.next_member().unwrap();
    reader.next_member().unwrap();
    assert_eq!(reader.data().unwrap_err().to_string(), "unexpected end of data");

    // a damaged header after the first ends the archive, as in Python
    let mut bytes = data("ustar.tar");
    bytes[1536] ^= 1;
    let mut reader = Reader::new(&bytes[..]);
    assert_eq!(reader.next_member().unwrap().unwrap().name, "top");
    assert_eq!(reader.next_member().unwrap().unwrap().name, "top/readme.txt");
    assert!(reader.next_member().unwrap().is_none());

    // an extended header with nothing after it
    let pax = write(Format::Pax, &vec![(member(&"p".repeat(120), REGULAR), None)]);
    assert_eq!(error(&pax[..1024]), "empty header");
    let gnu = write(Format::Gnu, &vec![(member(&"p".repeat(120), REGULAR), None)]);
    assert_eq!(error(&gnu[..1024]), "empty header");
}

#[test]
fn a_tar_xz_is_written_and_read_back() {
    let folder = std::env::temp_dir().join(format!("thoron-tar-test-{}", std::process::id()));
    fs::create_dir_all(&folder).unwrap();
    let path = folder.join("package.tar.xz");
    let members = [base(), extra_long(), pax_extra()].concat();
    let mut writer = Writer::new(xz::Writer::create(&path, 1).unwrap(), Format::Pax);
    for (header, content) in &members {
        match content {
            Some(bytes) => writer.add_data(header, bytes).unwrap(),
            None => writer.add(header).unwrap(),
        }
    }
    writer.finish().unwrap().finish().unwrap();
    let plain = xz::decompress(&fs::read(&path).unwrap()).unwrap();
    assert!(plain == data("pax.tar"));
    let mut reader = Reader::new(xz::Decoder::new(fs::File::open(&path).unwrap()));
    let mut count = 0;
    while let Some(header) = reader.next_member().unwrap() {
        let (want, content) = &members[count];
        assert_eq!(header.name, want.name.trim_end_matches('/'));
        if let Some(content) = content {
            assert_eq!(&reader.data().unwrap(), content);
        }
        count += 1;
    }
    assert_eq!(count, members.len());
    drop(reader);
    fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn numbers_are_read_as_python_reads_them() {
    let read = |field: &[u8]| number(field).ok();
    assert_eq!(read(b"0000644\0"), Some(0o644));
    assert_eq!(read(b"     644"), Some(0o644));
    assert_eq!(read(b"644 \0\0\0\0"), Some(0o644));
    assert_eq!(read(b"\0\0\0\0\0\0\0\0"), Some(0));
    assert_eq!(read(b"0o17\0\0\0\0"), Some(0o17));
    assert_eq!(read(b"1_7\0\0\0\0\0"), Some(0o17));
    assert_eq!(read(b"-7\0\0\0\0\0\0"), Some(-7));
    assert_eq!(read(b"8\0\0\0\0\0\0\0"), None);
    assert_eq!(read(b"1__7\0\0\0\0"), None);
    assert_eq!(read(&[0o200, 0, 0, 0, 0, 0x20, 0, 5]), Some((1 << 21) + 5));
    assert_eq!(read(&[0o377; 12]), Some(-1));
}

/// A header block whose size field holds `size` (base-256, as GNU writes what octal cannot hold).
fn sized(name: &str, kind: u8, size: u64) -> Vec<u8> {
    let mut header = member(name, kind);
    header.size = size;
    header_bytes(&header, Format::Gnu).unwrap()
}

/// A regular member "b.txt" holding "abc", then the end of the archive.
fn small_and_end() -> Vec<u8> {
    let mut out = Writer::new(Vec::new(), Format::Gnu);
    out.add_data(&Header::new("b.txt"), b"abc").unwrap();
    out.finish().unwrap()
}

#[test]
fn a_size_of_2_64_minus_1_is_data_cut_short_not_an_overflow() {
    // also run under `cargo test --release`, where an overflow would wrap instead of panicking
    let size = u64::MAX;
    let mut big = sized("a.bin", REGULAR, size);
    big.extend([b'x'; 600]);
    big.extend(small_and_end());
    assert_eq!(
        &big[124..136],
        &[0o200, 0, 0, 0, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff]
    );

    // the data and its padding pass 2^64 bytes: Python's stream reads to the end, then "unexpected end of data"
    let mut reader = Reader::new(&big[..]);
    let header = reader.next_member().unwrap().unwrap();
    assert_eq!((header.name.as_str(), header.size), ("a.bin", size));
    assert_eq!(reader.next_member().unwrap_err().to_string(), "unexpected end of data");
    assert!(reader.next_member().unwrap().is_none());
    // its data: what there is, then the same error (with room for 1 MiB at first, not for the size)
    let mut reader = Reader::new(&big[..]);
    reader.next_member().unwrap();
    assert_eq!(reader.data().unwrap_err().to_string(), "unexpected end of data");
    assert_eq!(members(&big).unwrap_err().to_string(), "unexpected end of data");
    // a size whose padding makes 2^64 exactly, and one a whole number of blocks short of it
    for size in [u64::MAX - 100, u64::MAX - 511] {
        let mut archive = sized("a.bin", REGULAR, size);
        archive.extend(small_and_end());
        let mut reader = Reader::new(&archive[..]);
        assert_eq!(reader.next_member().unwrap().unwrap().size, size);
        assert_eq!(
            reader.next_member().unwrap_err().to_string(),
            "unexpected end of data",
            "{size}"
        );
    }

    // an extended member of that size: all the rest is its data, so the header after it is missing (Python's
    // stream: "empty header")
    for kind in [GNU_LONG_NAME, GNU_LONG_LINK, PAX_EXTENDED, PAX_GLOBAL, SOLARIS_EXTENDED] {
        let mut archive = sized("././@LongLink", kind, size);
        let mut payload = b"15 path=abcdef\n".to_vec();
        payload.resize(BLOCK, 0);
        archive.extend(payload);
        archive.extend(small_and_end());
        assert_eq!(
            Reader::new(&archive[..]).next_member().unwrap_err().to_string(),
            "empty header",
            "{}",
            kind as char
        );
        assert_eq!(members(&archive).unwrap_err().to_string(), "empty header");
    }
}

#[test]
fn a_chain_of_extended_members_is_read_by_a_loop() {
    // a global header, a long name, a pax header, then the member: the nearest applied first, as Python's
    // recursion does (the long name, the farthest, wins over the pax path)
    let mut archive = pax_member(
        &[("uname".into(), "g".into()), ("gname".into(), "h".into())],
        PAX_GLOBAL,
    )
    .unwrap();
    archive.extend(gnu_long("outer/name", GNU_LONG_NAME).unwrap());
    archive.extend(
        pax_member(
            &[("path".into(), "inner".into()), ("uname".into(), "x".into())],
            PAX_EXTENDED,
        )
        .unwrap(),
    );
    archive.extend(small_and_end());
    let read = members(&archive).unwrap();
    assert_eq!(read.len(), 1);
    let (header, content) = &read[0];
    assert_eq!(header.name, "outer/name");
    assert_eq!((header.uname.as_str(), header.gname.as_str()), ("x", "h"));
    let pax: Vec<(&str, &str)> = header.pax.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
    assert_eq!(pax, [("uname", "x"), ("gname", "h"), ("path", "inner")]);
    assert_eq!(*content, b"abc");

    // 500 extended members before a header are read (the first one's name wins); one more is refused
    let chain = |count: usize| {
        let mut archive = Vec::new();
        for index in 0..count {
            archive.extend(gnu_long(&format!("name-{index}"), GNU_LONG_NAME).unwrap());
        }
        archive.extend(small_and_end());
        archive
    };
    let longest = chain(500);
    assert_eq!(members(&longest).unwrap()[0].0.name, "name-0");
    assert_eq!(members(&chain(501)).unwrap_err().to_string(), "invalid header");
    // after the first member too: an error of a header after an extended one, not the end of the archive
    let mut archive = small_and_end();
    archive.truncate(2 * BLOCK);
    archive.extend(chain(501));
    assert_eq!(members(&archive).unwrap_err().to_string(), "invalid header");
    // after a member, a damaged header ends the archive; after an extended member, it is an error
    let mut damaged = small_and_end();
    damaged[0] ^= 1;
    let mut archive = small_and_end();
    archive.truncate(2 * BLOCK);
    let mut extended = archive.clone();
    archive.extend(&damaged);
    assert_eq!(members(&archive).unwrap().len(), 1);
    extended.extend(gnu_long("long", GNU_LONG_NAME).unwrap());
    extended.extend(&damaged);
    assert_eq!(members(&extended).unwrap_err().to_string(), "bad checksum");
}
