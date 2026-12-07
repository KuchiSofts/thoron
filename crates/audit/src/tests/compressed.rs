// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The bzip2 and LZMA readers against what Python 3.12's `bz2.BZ2Decompressor` and zipfile's `LZMADecompressor`
//! gave for the same input, piece by piece (tests/data/compressed_vectors.txt, made-up data: good streams, cut ones,
//! damaged ones, a randomised bzip2 block, LZMA properties Python refuses), and compare-release on ZIP archives
//! with stored, deflated, bzip2 and LZMA members (written by zipfile, kept as hex in tests/data/methods_zips.txt),
//! with the lines the Python compare-release printed for them.

use std::fs;
use std::path::{Path, PathBuf};

use super::gitfixture::{remove_tree, temp_dir};
use crate::bzip2::Bz2Decompressor;
use crate::compare_release;
use crate::lzma::ZipLzma;

fn data(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("data")
        .join(name)
}

fn unhex(text: &str) -> Vec<u8> {
    (0..text.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&text[i..i + 2], 16).expect("hex"))
        .collect()
}

/// What each piece gave, written as the vectors write Python's answers.
fn decode(kind: &str, pieces: &[Vec<u8>]) -> String {
    let mut bz = Bz2Decompressor::new();
    let mut lz = ZipLzma::new();
    let mut got = Vec::new();
    for piece in pieces {
        let (result, eof) = if kind == "b" {
            let result = bz.decompress(piece);
            (result, bz.eof)
        } else {
            let result = lz.decompress(piece);
            (result, lz.eof)
        };
        match result {
            Ok(out) => {
                let digest = thoron_common::sha256::hex(&thoron_common::sha256::digest(&out));
                got.push(format!("{}:{}:{}", out.len(), &digest[..16], u8::from(eof)));
                if eof {
                    break;
                }
            }
            Err(e) => {
                got.push(format!("{}: {}", e.kind, e.message));
                break;
            }
        }
    }
    got.join(" | ")
}

#[test]
fn test_bzip2_and_lzma_read_as_python_reads_them() {
    let text = fs::read_to_string(data("compressed_vectors.txt")).unwrap();
    let mut count = 0;
    for (number, line) in text.lines().enumerate() {
        let (input, expected) = line.split_once('\t').expect("a tab");
        let (kind, pieces) = input.split_once(' ').expect("a kind");
        let pieces: Vec<Vec<u8>> = pieces.split(',').map(unhex).collect();
        assert_eq!(decode(kind, &pieces), expected, "vector {}", number + 1);
        count += 1;
    }
    assert_eq!(count, 120);
}

/// The Python compare-release's answers for the same archives and the same installed files.
#[test]
fn test_compare_release_reads_every_method_python_reads() {
    let tmp = temp_dir();
    let inst = tmp.join("inst");
    fs::create_dir_all(&inst).unwrap();
    let members: [(&str, Vec<u8>); 4] = [
        ("stored.txt", b"stored data\n".repeat(100)),
        ("deflated.txt", b"deflated data\n".repeat(1000)),
        ("bz.bin", [vec![b'x'; 40000], vec![b'y'; 40000]].concat()),
        ("lz.bin", b"hello lzma ".repeat(3000)),
    ];
    for (name, content) in &members {
        fs::write(inst.join(name), content).unwrap();
    }
    // the archives, kept as hex (the repository keeps no .zip files)
    for line in fs::read_to_string(data("methods_zips.txt")).unwrap().lines() {
        let (name, hex) = line.split_once('\t').expect("a tab");
        fs::write(tmp.join(name), unhex(hex)).unwrap();
    }
    let cases = [
        (
            "methods.zip",
            0,
            "identical: 4 | different: 0 | missing: 0 | extra: 0\nRESULT: identical to release\n",
            "",
        ),
        ("methods-bad-bzip2.zip", 1, "", "OSError: Invalid data stream\n"),
        ("methods-bad-lzma.zip", 1, "", "_lzma.LZMAError: Corrupt input data\n"),
        (
            "methods-bad-crc.zip",
            1,
            "",
            "zipfile.BadZipFile: Bad CRC-32 for file 'T/lz.bin'\n",
        ),
    ];
    for (zip, code, stdout, stderr) in cases {
        let argv = [
            tmp.join(zip).to_string_lossy().into_owned(),
            inst.to_string_lossy().into_owned(),
        ];
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let got = compare_release::main(&argv, &mut out, &mut err);
        assert_eq!(
            (
                got,
                String::from_utf8_lossy(&out).as_ref(),
                String::from_utf8_lossy(&err).as_ref()
            ),
            (code, stdout, stderr),
            "{zip}"
        );
    }
    remove_tree(&tmp);
}
