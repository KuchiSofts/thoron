// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

use super::*;
use crate::sha256;

/// The files in tests/data/xz, with the length and SHA-256 of what they hold. `python-*` were written by Python
/// 3.12's `lzma.compress` (preset 6), the others by XZ Utils 5.8 (`xz -T1` with the options their names say:
/// several blocks, sizes in the block headers from `-T2`, other lc/lp/pb, chunks stored uncompressed, a 4 KiB
/// dictionary that the 3 MB of data wrap around many times).
const FILES: [(&str, usize, &str); 12] = [
    (
        "python-preset6.xz",
        200_000,
        "ab16cc0f560946895bd96b821dec8c75a0a8eacfe308652a86536542fbe84527",
    ),
    (
        "python-empty.xz",
        0,
        "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855",
    ),
    (
        "check-none.xz",
        20_000,
        "e526593ed6d18f6ab1fd50aebc6175bf16d5c3c5fddd5a41086e19d0fcf92c1e",
    ),
    (
        "check-crc32.xz",
        20_000,
        "e526593ed6d18f6ab1fd50aebc6175bf16d5c3c5fddd5a41086e19d0fcf92c1e",
    ),
    (
        "check-sha256.xz",
        20_000,
        "e526593ed6d18f6ab1fd50aebc6175bf16d5c3c5fddd5a41086e19d0fcf92c1e",
    ),
    (
        "blocks.xz",
        200_000,
        "ab16cc0f560946895bd96b821dec8c75a0a8eacfe308652a86536542fbe84527",
    ),
    (
        "sizes-in-headers.xz",
        200_000,
        "ab16cc0f560946895bd96b821dec8c75a0a8eacfe308652a86536542fbe84527",
    ),
    (
        "lc0-lp2-pb0.xz",
        200_000,
        "ab16cc0f560946895bd96b821dec8c75a0a8eacfe308652a86536542fbe84527",
    ),
    (
        "lc4-pb4.xz",
        200_000,
        "ab16cc0f560946895bd96b821dec8c75a0a8eacfe308652a86536542fbe84527",
    ),
    (
        "incompressible.xz",
        60_000,
        "112f442709c2339190f9c7ebbff484b0569f6b16b36184f4c9c613ea23e20cef",
    ),
    (
        "dict4k-wraps.xz",
        3_000_000,
        "a1d15485964ea8b797bda0cc8953cddc07a6d9ffbaa1432ed172dcacdc64dee8",
    ),
    (
        "one-byte.xz",
        1,
        "2d711642b726b04401627ca9fbac32f5c8530fb1903cc4db02258717921a4881",
    ),
];

fn data(name: &str) -> Vec<u8> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/xz").join(name);
    fs::read(&path).unwrap_or_else(|error| panic!("{}: {error}", path.display()))
}

/// Text-like bytes that compress, the same on every run.
fn sample(length: usize, seed: u32) -> Vec<u8> {
    let words: [&[u8]; 8] = [
        b"thoron ",
        b"update ",
        b"package ",
        b"the ",
        b"a ",
        b"folder\n",
        b"link ",
        b"file ",
    ];
    let mut state = seed.wrapping_mul(2_654_435_761) | 1;
    let mut out = Vec::with_capacity(length + 8);
    while out.len() < length {
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        out.extend_from_slice(words[(state % 8) as usize]);
        if state % 97 == 0 {
            out.extend_from_slice(&state.to_le_bytes());
        }
    }
    out.truncate(length);
    out
}

fn noise(length: usize, seed: u64) -> Vec<u8> {
    let mut state = seed | 1;
    (0..length)
        .map(|_| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            (state >> 24) as u8
        })
        .collect()
}

#[test]
fn crcs_are_the_standard_s() {
    // the check values of the CRC catalogue for "123456789"
    assert_eq!(crc32(b"123456789", 0), 0xcbf4_3926);
    assert_eq!(crc64(0, b"123456789"), 0x995d_c9bb_df19_39fa);
    assert_eq!(crc32(b"56789", crc32(b"1234", 0)), 0xcbf4_3926);
    assert_eq!(crc64(crc64(0, b"12345"), b"6789"), 0x995d_c9bb_df19_39fa);
    assert_eq!((crc32(b"", 0), crc64(0, b"")), (0, 0));
}

#[test]
fn every_file_gives_its_bytes() {
    for (name, length, digest) in FILES {
        let out = decompress(&data(name)).unwrap_or_else(|error| panic!("{name}: {error}"));
        assert_eq!(out.len(), length, "{name}");
        assert_eq!(sha256::hex(&sha256::digest(&out)), digest, "{name}");
    }
}

#[test]
fn the_decoder_gives_the_same_bytes_read_in_any_pieces() {
    for (name, length, digest) in FILES {
        for piece in [1usize, 7, 4096, 1 << 20] {
            if piece == 1 && length > 300_000 {
                continue;
            }
            let packed = data(name);
            let mut decoder = Decoder::new(&packed[..]);
            let mut out = Vec::new();
            let mut buffer = vec![0u8; piece];
            loop {
                let n = decoder.read(&mut buffer).unwrap();
                if n == 0 {
                    break;
                }
                out.extend_from_slice(&buffer[..n]);
            }
            assert_eq!(out.len(), length, "{name} in pieces of {piece}");
            assert_eq!(
                sha256::hex(&sha256::digest(&out)),
                digest,
                "{name} in pieces of {piece}"
            );
            // the end stays the end
            assert_eq!(decoder.read(&mut buffer).unwrap(), 0);
        }
    }
}

#[test]
fn errors_say_what_python_says() {
    assert_eq!(Error::Format.to_string(), "Input format not supported by decoder");
    assert_eq!(Error::Data.to_string(), "Corrupt input data");
    assert_eq!(Error::Options.to_string(), "Invalid or unsupported options");
    assert_eq!(
        Error::Truncated.to_string(),
        "Compressed data ended before the end-of-stream marker was reached"
    );
    assert!(matches!(decompress(b""), Err(Error::Truncated)));
    assert!(matches!(decompress(b"not xz at all"), Err(Error::Format)));
    assert!(matches!(
        decompress(&data("python-preset6.xz")[..6]),
        Err(Error::Truncated)
    ));
    // reading through Decoder: what LZMAFile raises
    let mut out = Vec::new();
    let error = Decoder::new(&data("python-preset6.xz")[..5000])
        .read_to_end(&mut out)
        .unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::UnexpectedEof);
    assert_eq!(error.to_string(), TRUNCATED_FILE);
    let mut damaged = data("check-crc32.xz");
    damaged[100] ^= 0x55;
    let error = Decoder::new(&damaged[..]).read_to_end(&mut out).unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::InvalidData);
    assert_eq!(error.to_string(), "Corrupt input data");
}

#[test]
fn a_filter_other_than_lzma2_is_refused() {
    // `xz --x86 --lzma2`: the BCJ filter for x86 code before LZMA2
    assert!(matches!(decompress(&data("x86-filter.xz")), Err(Error::Options)));
}

#[test]
fn every_cut_is_truncated() {
    let whole = data("check-crc32.xz");
    for length in 0..whole.len() {
        match decompress(&whole[..length]) {
            Err(Error::Truncated) => {}
            other => panic!("cut at {length}: {:?}", other.map(|out| out.len())),
        }
    }
}

#[test]
fn every_damaged_byte_is_found() {
    for name in ["check-crc32.xz", "check-sha256.xz", "one-byte.xz"] {
        let whole = data(name);
        for at in 0..whole.len() {
            for flip in [0x01u8, 0x80] {
                let mut damaged = whole.clone();
                damaged[at] ^= flip;
                if let Ok(out) = decompress(&damaged) {
                    panic!("{name}: byte {at} ^ {flip:#x} read as {} bytes", out.len());
                }
            }
        }
    }
}

#[test]
fn streams_that_follow_are_read_and_what_is_not_a_stream_ends_the_data() {
    let one = data("check-crc32.xz");
    let first = decompress(&one).unwrap();
    let joined = [one.clone(), one.clone()].concat();
    assert_eq!(decompress(&joined).unwrap(), [first.clone(), first.clone()].concat());
    // as Python: padding after a stream, or bytes that are not xz, end the data there
    let padded = [one.clone(), vec![0; 4], one.clone()].concat();
    assert_eq!(decompress(&padded).unwrap(), first);
    let trailing = [one.clone(), b"junk".to_vec()].concat();
    assert_eq!(decompress(&trailing).unwrap(), first);
    let mut out = Vec::new();
    Decoder::new(&trailing[..]).read_to_end(&mut out).unwrap();
    assert_eq!(out, first);
    // a damaged second stream is an error, unlike Python, which ignores an error in a later stream (and gives the
    // first stream's data): a damaged package is not passed as good
    let mut damaged = joined.clone();
    let at = one.len() + 100;
    damaged[at] ^= 0x55;
    assert!(matches!(decompress(&damaged), Err(Error::Data)));
}

#[test]
fn a_stream_header_cut_short_after_a_stream_is_truncated_data_as_in_python() {
    // what Python 3.12's lzma.decompress and LZMAFile say for these bytes after a stream
    let one = data("check-crc32.xz");
    let first = decompress(&one).unwrap();
    let mut header = HEADER_MAGIC.to_vec();
    header.extend([0, 1]);
    header.extend(crc32(&[0, 1], 0).to_le_bytes());
    let mut cut: Vec<Vec<u8>> = (1..=12).map(|length| header[..length].to_vec()).collect();
    // liblzma waits for 12 bytes before it judges them: any start with 0xFD
    cut.extend([b"\xfdjunk".to_vec(), b"\xfd7zjunk".to_vec()]);
    for trailing in &cut {
        let packed = [one.as_slice(), trailing].concat();
        let error = decompress(&packed).unwrap_err();
        assert!(matches!(error, Error::Truncated), "{trailing:x?}: {error}");
        assert_eq!(
            error.to_string(),
            "Compressed data ended before the end-of-stream marker was reached"
        );
        let mut out = Vec::new();
        let error = Decoder::new(&packed[..]).read_to_end(&mut out).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::UnexpectedEof);
        assert_eq!(error.to_string(), TRUNCATED_FILE);
    }
    // 12 bytes that are not a good header end the data (Python ignores liblzma's error on them)
    let mut bad_check = header.clone();
    bad_check[8] ^= 1;
    let junk = [&[0xfd][..], &[b'j'; 12]].concat();
    for trailing in [bad_check, junk] {
        let packed = [one.as_slice(), &trailing].concat();
        assert_eq!(decompress(&packed).unwrap(), first, "{trailing:x?}");
        let mut out = Vec::new();
        Decoder::new(&packed[..]).read_to_end(&mut out).unwrap();
        assert_eq!(out, first);
    }
}

#[test]
fn the_system_s_encoder_writes_what_python_writes() {
    // the same liblzma: lzma.compress(data) of Python and xz::compress(data, 6) give the same bytes
    for name in ["python-preset6.xz", "python-empty.xz"] {
        let packed = data(name);
        let plain = decompress(&packed).unwrap();
        assert!(compress(&plain, 6).unwrap() == packed, "{name}");
    }
}

#[test]
fn what_the_system_s_encoder_writes_is_read_back() {
    let cases = [
        Vec::new(),
        b"x".to_vec(),
        sample(300_000, 1),
        noise(200_000, 2),
        [sample(500_000, 3), noise(100_000, 4), sample(2_600_000, 5)].concat(),
    ];
    for (index, plain) in cases.iter().enumerate() {
        for preset in [0, 1, 6] {
            let packed = compress(plain, preset).unwrap();
            assert_eq!(&packed[..6], HEADER_MAGIC);
            let out = decompress(&packed).unwrap();
            assert!(out == *plain, "case {index}, preset {preset}");
        }
    }
    assert_eq!(compress(b"", 10).unwrap_err().kind(), io::ErrorKind::InvalidInput);
}

#[test]
fn writer_makes_the_file_and_leaves_nothing_else() {
    let folder = std::env::temp_dir().join(format!("thoron-xz-test-\u{e9}t\u{e9} {}", std::process::id()));
    fs::create_dir_all(&folder).unwrap();
    let target = folder.join("archive \u{442}.tar.xz");
    let plain = sample(1_500_000, 9);
    let mut writer = Writer::create(&target, 1).unwrap();
    for piece in plain.chunks(77_777) {
        writer.write_all(piece).unwrap();
    }
    writer.finish().unwrap();
    let names: Vec<_> = fs::read_dir(&folder)
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    assert_eq!(names, [target.file_name().unwrap().to_os_string()]);
    let packed = fs::read(&target).unwrap();
    assert!(packed == compress(&plain, 1).unwrap());
    let mut out = Vec::new();
    Decoder::new(File::open(&target).unwrap())
        .read_to_end(&mut out)
        .unwrap();
    assert!(out == plain);
    // dropped before it is finished: no file, and no temporary one
    fs::remove_file(&target).unwrap();
    let mut unfinished = Writer::create(&target, 1).unwrap();
    unfinished.write_all(b"never mind").unwrap();
    drop(unfinished);
    assert_eq!(fs::read_dir(&folder).unwrap().count(), 0);
    fs::remove_dir(&folder).unwrap();
}
