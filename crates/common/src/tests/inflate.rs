// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The inflater against Python 3.12.8's zlib (zlib 1.3.1): each expected value is what Python gave for the same
//! data, read the same three ways:
//!
//! ```text
//! def one(stream):                      # decompressobj(-15).decompress(stream)
//!     d = zlib.decompressobj(-15)
//!     try:
//!         out = d.decompress(stream)
//!     except zlib.error as e:
//!         return 'err %s' % e
//!     return 'ok %d %s %d %d %d' % (len(out), sha(out), d.eof, len(d.unused_data), len(d.unconsumed_tail))
//! def chunked(stream, n, m):            # n bytes at a time, at most m out, as zipfile reads
//!     d = zlib.decompressobj(-15)
//!     outs = []
//!     pos = 0
//!     try:
//!         while True:
//!             data = d.unconsumed_tail
//!             if pos < len(stream) and len(data) < n:
//!                 data += stream[pos:pos + n - len(data)]
//!                 pos += n - len(d.unconsumed_tail)
//!             if not data and pos >= len(stream):
//!                 break
//!             out = d.decompress(data, m)
//!             outs.append(out)
//!             if d.eof:
//!                 break
//!         outs.append(d.flush())
//!     except zlib.error as e:
//!         return 'err %s after %d' % (e, sum(map(len, outs)))
//!     out = b''.join(outs)
//!     return 'ok %d %s %d %d %d' % (len(out), sha(out), d.eof, len(d.unused_data), len(d.unconsumed_tail))
//! def oneshot(stream):                  # zlib.decompress(stream, -15)
//!     try:
//!         out = zlib.decompress(stream, -15)
//!     except zlib.error as e:
//!         return 'err %s' % e
//!     return 'ok %d %s' % (len(out), sha(out))
//! def sha(b): return hashlib.sha256(b).hexdigest()[:12]
//! def h16(lines): return hashlib.sha256('\n'.join(lines).encode()).hexdigest()[:16]
//! ```

use crate::inflate::{self, Decompress};
use crate::pyrandom::Random;

fn sha(data: &[u8]) -> String {
    crate::sha256::hex(&crate::sha256::digest(data))[..12].to_string()
}

fn h16(lines: &[String]) -> String {
    crate::sha256::hex(&crate::sha256::digest(lines.join("\n").as_bytes()))[..16].to_string()
}

fn one(stream: &[u8]) -> String {
    let mut d = Decompress::new();
    match d.decompress(stream, 0) {
        Err(e) => format!("err {e}"),
        Ok(out) => format!(
            "ok {} {} {} {} {}",
            out.len(),
            sha(&out),
            u8::from(d.eof),
            d.unused_data.len(),
            d.unconsumed_tail.len()
        ),
    }
}

fn chunked(stream: &[u8], n: usize, m: usize) -> String {
    let mut d = Decompress::new();
    let mut outs: Vec<u8> = Vec::new();
    let mut pos = 0;
    loop {
        let mut data = d.unconsumed_tail.clone();
        let tail = data.len();
        if pos < stream.len() && tail < n {
            data.extend_from_slice(&stream[pos..(pos + n - tail).min(stream.len())]);
            pos += n - tail;
        }
        if data.is_empty() && pos >= stream.len() {
            break;
        }
        match d.decompress(&data, m) {
            Ok(out) => outs.extend(out),
            Err(e) => return format!("err {e} after {}", outs.len()),
        }
        if d.eof {
            break;
        }
    }
    outs.extend(d.flush());
    format!(
        "ok {} {} {} {} {}",
        outs.len(),
        sha(&outs),
        u8::from(d.eof),
        d.unused_data.len(),
        d.unconsumed_tail.len()
    )
}

fn oneshot(stream: &[u8]) -> String {
    match inflate::decompress(stream) {
        Err(e) => format!("err {e}"),
        Ok(out) => format!("ok {} {}", out.len(), sha(&out)),
    }
}

fn unhex(text: &str) -> Vec<u8> {
    (0..text.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&text[i..i + 2], 16).unwrap_or_default())
        .collect()
}

#[test]
fn damaged_data_is_refused_in_zlibs_words() {
    // (stream, the message of one(), chunked(stream, 1, 1) and oneshot())
    let cases = [
        ("5f", "invalid block type"),
        ("017800ffff", "invalid stored block lengths"),
        ("f44c47", "too many length or distance symbols"),
        ("d418a8e5", "invalid code lengths set"),
        ("9c000224", "invalid bit length repeat"),
        ("4c0b32ada181b5abac5d", "invalid code -- missing end-of-block"),
        (
            "edc1310900000800b02ac6f35210fb6311b7679b3d5db9b2244992f4aa03",
            "invalid literal/lengths set",
        ),
        (
            "1589310d00000c83b416aa5fc3baf010c062b0cacb0395d826cbd9989403",
            "invalid distances set",
        ),
        ("1a03", "invalid literal/length code"),
        ("03bd", "invalid distance code"),
        ("0393", "invalid distance too far back"),
    ];
    for (stream, message) in cases {
        let stream = unhex(stream);
        let want = format!("err Error -3 while decompressing data: {message}");
        assert_eq!(one(&stream), want);
        assert_eq!(chunked(&stream, 1, 1), format!("{want} after 0"));
        assert_eq!(oneshot(&stream), want);
    }
}

#[test]
fn whole_and_short_streams_read_as_zlib_reads_them() {
    // (stream, one(), chunked(stream, 1, 1), oneshot())
    let truncated = "err Error -5 while decompressing data: incomplete or truncated stream";
    let cases = [
        ("", "ok 0 e3b0c44298fc 0 0 0", "ok 0 e3b0c44298fc 0 0 0", truncated),
        ("03", "ok 0 e3b0c44298fc 0 0 0", "ok 0 e3b0c44298fc 0 0 0", truncated),
        (
            "0300",
            "ok 0 e3b0c44298fc 1 0 0",
            "ok 0 e3b0c44298fc 1 0 0",
            "ok 0 e3b0c44298fc",
        ),
        (
            "010000ffff",
            "ok 0 e3b0c44298fc 1 0 0",
            "ok 0 e3b0c44298fc 1 0 0",
            "ok 0 e3b0c44298fc",
        ),
        (
            "010100feff41",
            "ok 1 559aead08264 1 0 0",
            "ok 1 559aead08264 1 0 0",
            "ok 1 559aead08264",
        ),
        (
            "010100feff4142",
            "ok 1 559aead08264 1 1 0",
            "ok 1 559aead08264 1 0 0",
            "ok 1 559aead08264",
        ),
        (
            "4b4c4a0600",
            "ok 3 ba7816bf8f01 1 0 0",
            "ok 3 ba7816bf8f01 1 0 0",
            "ok 3 ba7816bf8f01",
        ),
        (
            "4b4c4a060000",
            "ok 3 ba7816bf8f01 1 1 0",
            "ok 3 ba7816bf8f01 1 0 0",
            "ok 3 ba7816bf8f01",
        ),
    ];
    for (stream, whole, pieces, at_once) in cases {
        let stream = unhex(stream);
        assert_eq!(one(&stream), whole);
        assert_eq!(chunked(&stream, 1, 1), pieces);
        assert_eq!(oneshot(&stream), at_once);
    }
}

#[test]
fn every_stream_of_one_or_two_bytes_reads_as_zlib_reads_it() {
    // short = [bytes([a]) for a in range(256)] + [bytes([a, b]) for a in range(256) for b in range(256)]
    // h16([one(s) + '|' + chunked(s, 1, 1) + '|' + oneshot(s) for s in short]); of one(): 48836 ok, 16464 "invalid
    // block type", 264 "invalid distance too far back", 128 "invalid literal/length code", 100 "invalid distance code"
    let mut short: Vec<Vec<u8>> = (0..=255u8).map(|a| vec![a]).collect();
    short.extend((0..=255u8).flat_map(|a| (0..=255u8).map(move |b| vec![a, b])));
    let lines: Vec<String> = short
        .iter()
        .map(|s| format!("{}|{}|{}", one(s), chunked(s, 1, 1), oneshot(s)))
        .collect();
    let count = |start: &str| lines.iter().filter(|line| line.starts_with(start)).count();
    assert_eq!(count("ok"), 48836);
    assert_eq!(
        count("err Error -3 while decompressing data: invalid block type"),
        16464
    );
    assert_eq!(
        count("err Error -3 while decompressing data: invalid distance too far back"),
        264
    );
    assert_eq!(
        count("err Error -3 while decompressing data: invalid literal/length code"),
        128
    );
    assert_eq!(
        count("err Error -3 while decompressing data: invalid distance code"),
        100
    );
    assert_eq!(h16(&lines), "baca4a2f636c3fea");
}

/// `damaged(seed)` (Python): streams of zlib's own deflate, each damaged once, read the three ways.
///
/// ```text
/// def damaged(seed):
///     r = random.Random(seed)
///     out = []
///     for _ in range(200):
///         n = r.randrange(1, 3000)
///         kind = r.randrange(4)
///         if kind == 0: data = bytes(r.randrange(4) + 97 for _ in range(n))
///         elif kind == 1: data = r.randbytes(n)
///         elif kind == 2: data = (b"thoron " * (n // 7 + 1))[:n]
///         else: data = bytes(r.randrange(256) if r.randrange(8) == 0 else 32 for _ in range(n))
///         stream = bytearray(zlib.compress(data, r.choice([4, 6, 9]), -15))
///         op = r.randrange(4)
///         if op == 0:
///             at = r.randrange(len(stream) * 8); stream[at // 8] ^= 1 << (at % 8)
///         elif op == 1:
///             del stream[r.randrange(len(stream)):]
///         elif op == 2:
///             stream[r.randrange(len(stream))] = r.randrange(256)
///         else:
///             stream += r.randbytes(r.randrange(1, 20))
///         stream = bytes(stream)
///         n = r.choice([1, 7, 64, 4096]); m = r.choice([0, 1, 100])
///         out.append(one(stream) + '|' + chunked(stream, n, m) + '|' + oneshot(stream))
///     return out
/// ```
fn damaged(seed: i64) -> Vec<String> {
    let mut r = Random::new(seed);
    let mut out = Vec::new();
    for _ in 0..200 {
        let n = r.randrange_from(1, 3000);
        let data: Vec<u8> = match r.randrange(4) {
            0 => (0..n).map(|_| r.randrange(4) as u8 + 97).collect(),
            1 => r.randbytes(n),
            2 => b"thoron ".iter().cycle().take(n).copied().collect(),
            _ => (0..n)
                .map(|_| {
                    if r.randrange(8) == 0 {
                        r.randrange(256) as u8
                    } else {
                        32
                    }
                })
                .collect(),
        };
        let level = *r.choice(&[4, 6, 9]);
        let mut stream = crate::deflate::compress(&data, level);
        match r.randrange(4) {
            0 => {
                let at = r.randrange(stream.len() * 8);
                stream[at / 8] ^= 1 << (at % 8);
            }
            1 => {
                let at = r.randrange(stream.len());
                stream.truncate(at);
            }
            2 => {
                // Python works out the value before the place
                let value = r.randrange(256) as u8;
                let at = r.randrange(stream.len());
                stream[at] = value;
            }
            _ => {
                let n = r.randrange_from(1, 20);
                stream.extend(r.randbytes(n));
            }
        }
        let n = *r.choice(&[1, 7, 64, 4096]);
        let m = *r.choice(&[0, 1, 100]);
        out.push(format!(
            "{}|{}|{}",
            one(&stream),
            chunked(&stream, n, m),
            oneshot(&stream)
        ));
    }
    out
}

#[test]
fn damaged_streams_stop_where_zlib_stops() {
    // h16(damaged(seed)), seeds 0 to 4; together they meet every message but "invalid block type" and "too many
    // length or distance symbols" (above), and "incomplete or truncated stream" 275 times
    let python = [
        "5a78055137f2c9fb",
        "9a5e09d18a0b408a",
        "ded5c63fcb4e1afd",
        "685a9e6e8e546968",
        "7b088b7df6998de0",
    ];
    let mut far = 0;
    for (seed, want) in python.iter().enumerate() {
        let lines = damaged(seed as i64);
        far += lines
            .iter()
            .filter(|line| line.starts_with("err Error -3 while decompressing data: invalid distance too far back"))
            .count();
        assert_eq!(h16(&lines), *want, "seed {seed}");
    }
    assert!(far > 0);
}

#[test]
fn a_stream_read_in_pieces_gives_what_it_gave_whole() {
    let data: Vec<u8> = (0..100_000u32).map(|i| (i * 7 % 251) as u8 ^ (i / 300) as u8).collect();
    let stream = crate::deflate::compress(&data, 9);
    let mut d = Decompress::new();
    let mut out = Vec::new();
    for piece in stream.chunks(1000) {
        let mut input = std::mem::take(&mut d.unconsumed_tail);
        input.extend_from_slice(piece);
        out.extend(d.decompress(&input, 777).unwrap_or_default());
    }
    while !d.eof {
        let input = d.unconsumed_tail.clone();
        out.extend(d.decompress(&input, 777).unwrap_or_default());
    }
    assert!(out == data);
    assert!(inflate::decompress(&stream).is_ok_and(|whole| whole == data));
}

// --- the .zip reader on it ------------------------------------------------------------------------------------------

/// A bit flipped, or (byte, value) set.
type Damage = Result<usize, (usize, u8)>;

/// What Python's zipfile gives for every entry: `z.read(info)`, `z.open(info).read(100)`, then `z.testzip()`.
fn zip_outcome(zip: &[u8]) -> String {
    use crate::zip::{Reader, ZipError};
    let said = |e: ZipError| match e {
        ZipError::Bad(text) => format!("BadZipFile: {text}"),
        ZipError::Zlib(text) => format!("error: {text}"),
        ZipError::Eof => "EOFError: ".into(),
        ZipError::Os(text) => format!("OSError: {text}"),
        ZipError::Other(text) => format!("NotImplementedError: {text}"),
    };
    let mut reader = match Reader::new(std::io::Cursor::new(zip)) {
        Ok(reader) => reader,
        Err(e) => return format!("open {}", said(e)),
    };
    let mut out = Vec::new();
    for info in reader.infos.clone() {
        for limit in [None, Some(100)] {
            out.push(match reader.read(&info, limit) {
                Ok(data) => format!("ok {} {}", data.len(), sha(&data)),
                Err(e) => said(e),
            });
        }
    }
    out.push(match reader.testzip() {
        Ok(None) => "testzip None".into(),
        Ok(Some(name)) => format!("testzip {}", crate::python::repr(&name)),
        Err(e) => format!("testzip {}", said(e)),
    });
    out.join(" | ")
}

#[test]
fn damaged_zip_entries_stop_where_zipfile_stops() {
    // with zipfile.ZipFile(buf, 'w') as z: two entries, ZipInfo(name, (1980, 1, 1, 0, 0, 0)), ZIP_DEFLATED:
    // a.bin = bytes(((i * 7 % 251) ^ (i // 300)) & 255 for i in range(20000)), b.txt = b'thoron ' * 500; then a
    // bit flipped or a byte set in a.bin's deflate data (from byte 35 on)
    let mut writer = crate::zip::Writer::new(std::io::Cursor::new(Vec::new()));
    let a: Vec<u8> = (0..20000u32).map(|i| ((i * 7 % 251) ^ (i / 300)) as u8).collect();
    for (name, data) in [("a.bin", a), ("b.txt", b"thoron ".repeat(500))] {
        let mut info = crate::zip::ZipInfo::new(name, [1980, 1, 1, 0, 0, 0]).unwrap_or_else(|e| panic!("{e}"));
        info.compress_type = crate::zip::DEFLATED;
        // as Python writes it on Windows (create_system 0) on every system, for the same bytes
        info.create_system = 0;
        writer.writestr(info, &data).unwrap_or_else(|e| panic!("{e}"));
    }
    let zip = writer.close().unwrap_or_else(|e| panic!("{e}")).into_inner();
    assert_eq!((zip.len(), sha(&zip).as_str()), (10644, "1e162b3bc179"));
    let b = "ok 3500 053370b57a0e | ok 100 c83c8bb7b016";
    let whole = format!("ok 20000 ea5e17b6d81d | ok 100 e8fd2c4f3a45 | {b} | testzip None");
    let zlib = |message: &str| {
        let error = format!("error: Error -3 while decompressing data: {message}");
        format!("{error} | {error} | {b} | testzip {error}")
    };
    let crc = |part: &str| format!("BadZipFile: Bad CRC-32 for file 'a.bin' | ok 100 {part} | {b} | testzip 'a.bin'");
    // (bit flipped or (byte, value) set, Python's outcome)
    let cases: [(Damage, String); 17] = [
        (Ok(0), whole.clone()),
        (Ok(1), zlib("invalid block type")),
        (Ok(2), zlib("invalid stored block lengths")),
        (Ok(9), zlib("too many length or distance symbols")),
        (Ok(30), zlib("invalid code lengths set")),
        (Ok(100), zlib("invalid literal/lengths set")),
        (Ok(400), zlib("invalid distances set")),
        (Ok(1000), crc("badd89cdbfed")),
        (Ok(3000), crc("e8fd2c4f3a45")),
        (Ok(5000), crc("e8fd2c4f3a45")),
        (Ok(83349), whole.clone()),
        (Err((0, 0xff)), zlib("invalid block type")),
        (Err((1, 0)), zlib("invalid code lengths set")),
        (Err((5, 0x55)), zlib("invalid code lengths set")),
        (Err((50, 0)), zlib("invalid distances set")),
        (Err((200, 0xff)), crc("e8fd2c4f3a45")),
        (Err((10418, 0)), whole.clone()),
    ];
    assert_eq!(zip_outcome(&zip), whole);
    for (damage, want) in cases {
        let mut damaged = zip.clone();
        match damage {
            Ok(bit) => damaged[35 + bit / 8] ^= 1 << (bit % 8),
            Err((at, value)) => damaged[35 + at] = value,
        }
        assert_eq!(zip_outcome(&damaged), want, "{damage:?}");
    }
}

#[test]
fn a_distance_before_the_start_is_refused_by_testzip_as_zlib_refuses_it() {
    // one fixed-Huffman block: a match of 258 at distance 1 with nothing before it, then the end; its CRC-32 and
    // size are those of 258 zero bytes, which an inflater that reads before the start as zeros would make.
    // Python: zlib.error "invalid distance too far back"
    let (name, data, crc, size) = (b"z.bin", [0x1b, 0x05, 0x00], 0xae69_bf9a_u32, 258u32);
    let mut zip = Vec::new();
    let fields = |zip: &mut Vec<u8>| {
        zip.extend([8, 0, 0, 0, 0x21, 0]); // deflated, 1980-01-01 00:00
        zip.extend(crc.to_le_bytes());
        zip.extend((data.len() as u32).to_le_bytes());
        zip.extend(size.to_le_bytes());
        zip.extend((name.len() as u16).to_le_bytes());
        zip.extend([0, 0]);
    };
    zip.extend(b"PK\x03\x04\x14\x00\x00\x00");
    fields(&mut zip);
    zip.extend(name);
    zip.extend(data);
    let directory = zip.len() as u32;
    zip.extend(b"PK\x01\x02\x14\x00\x14\x00\x00\x00");
    fields(&mut zip);
    zip.extend([0; 14]); // comment, disk, attributes, header offset 0
    zip.extend(name);
    let length = zip.len() as u32 - directory;
    zip.extend(b"PK\x05\x06\x00\x00\x00\x00\x01\x00\x01\x00");
    zip.extend(length.to_le_bytes());
    zip.extend(directory.to_le_bytes());
    zip.extend([0, 0]);
    let outcome = zip_outcome(&zip);
    assert!(
        outcome.ends_with("testzip error: Error -3 while decompressing data: invalid distance too far back"),
        "{outcome}"
    );
}

/// What zlib-rs (the zip reader's fast check) reads from a whole raw stream: Some(data) only when it reaches the
/// end of the stream.
fn fast_inflate(stream: &[u8]) -> Option<Vec<u8>> {
    let mut inflater = flate2::Decompress::new(false);
    let mut out = Vec::with_capacity(1 << 16);
    loop {
        let at = inflater.total_in() as usize;
        let before = inflater.total_out();
        out.reserve(1 << 16);
        let status = inflater
            .decompress_vec(&stream[at..], &mut out, flate2::FlushDecompress::Finish)
            .ok()?;
        if status == flate2::Status::StreamEnd {
            return Some(out);
        }
        if inflater.total_out() == before && inflater.total_in() as usize == at {
            return None;
        }
    }
}

#[test]
fn what_the_fast_check_reads_whole_the_exact_reader_reads_the_same() {
    // a stored, a fixed-Huffman and a dynamic-Huffman stream (levels 0, 1 and 9), every bit of each flipped in
    // turn: whenever zlib-rs reads one to its end, the zlib-compatible reader must read the same bytes, so the
    // fast check never accepts an entry that Python's zipfile refuses
    let text: Vec<u8> = (0..3000u32)
        .map(|i| b"thoron reads what zlib reads "[(i % 29) as usize] ^ ((i / 97) as u8 & 3))
        .collect();
    let (mut compared, mut cases) = (0, 0);
    for (data, level) in [
        (&text[..200], 0),
        (&b"abcabcabd"[..], 1),
        (&text[..], 1),
        (&text[..], 9),
    ] {
        let stream = crate::deflate::compress(data, level);
        assert_eq!(fast_inflate(&stream).as_deref(), Some(data));
        for bit in 0..stream.len() * 8 {
            let mut damaged = stream.clone();
            damaged[bit / 8] ^= 1 << (bit % 8);
            cases += 1;
            if let Some(fast) = fast_inflate(&damaged) {
                compared += 1;
                assert_eq!(
                    crate::inflate::decompress(&damaged).ok(),
                    Some(fast),
                    "level {level}, bit {bit}"
                );
            }
        }
    }
    assert!(
        cases > 3_000 && compared > 1_000,
        "{cases} cases, {compared} read whole"
    );
}
