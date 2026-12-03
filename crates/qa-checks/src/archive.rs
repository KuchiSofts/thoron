// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! Zip files and gzip data as Python's `zipfile` and `gzip` read and write them, for what the checks need: the
//! entries of a delta package and a copy with entries changed (thoron-common's zip, with Python's errors as a
//! traceback ends), and `gzip.decompress` with its three kinds of failure (a bad header or check sum, data that ends
//! early, deflate data that is broken).

use std::io::Cursor;

use crate::py::Crash;
use flate2::{Decompress, FlushDecompress, Status};
use thoron_common::deflate::crc32;
use thoron_common::zip::{Reader, Writer, ZipError, ZipInfo};

/// One entry of a zip file (its `ZipInfo`) and its data unpacked.
pub type Entry = (ZipInfo, Vec<u8>);

/// A zip error as the last line of Python's traceback says it.
fn crash(error: ZipError) -> Crash {
    Crash(match error {
        ZipError::Bad(text) => format!("zipfile.BadZipFile: {text}"),
        ZipError::Zlib(text) => format!("zlib.error: {text}"),
        ZipError::Eof => "EOFError".into(),
        ZipError::Os(text) => format!("OSError: {text}"),
        ZipError::Other(text) if text.contains("password required") => format!("RuntimeError: {text}"),
        ZipError::Other(text) if text.starts_with("'utf-8' codec") => format!("UnicodeDecodeError: {text}"),
        ZipError::Other(text) => format!("NotImplementedError: {text}"),
    })
}

/// Every entry of the zip file `data` with its data (`[(info, z.read(info)) for info in z.infolist()]`), in the
/// order its central directory lists them.
pub fn entries(data: &[u8]) -> Result<Vec<Entry>, Crash> {
    let mut reader = Reader::new(Cursor::new(data)).map_err(crash)?;
    let infos = reader.infos.clone();
    infos
        .into_iter()
        .map(|info| {
            let unpacked = reader.read(&info, None).map_err(crash)?;
            Ok((info, unpacked))
        })
        .collect()
}

/// `ZipFile(path).read(name)`: the last entry of that name.
pub fn read(data: &[u8], name: &str) -> Result<Vec<u8>, Crash> {
    let mut reader = Reader::new(Cursor::new(data)).map_err(crash)?;
    let Some(info) = reader.getinfo(name).cloned() else {
        return Err(Crash(format!(
            "KeyError: \"There is no item named {} in the archive\"",
            crate::py::repr(name)
        )));
    };
    reader.read(&info, None).map_err(crash)
}

/// A zip file of `entries`, each written as `ZipFile(out, "w").writestr(info, data)` writes it: with the entry's
/// own compression, time and attributes.
pub fn write(entries: &[Entry]) -> Result<Vec<u8>, Crash> {
    let failed = |error: std::io::Error| Crash(format!("OSError: {error}"));
    let mut writer = Writer::new(Cursor::new(Vec::new()));
    for (info, data) in entries {
        writer.writestr(info.clone(), data).map_err(failed)?;
    }
    Ok(writer.close().map_err(failed)?.into_inner())
}

fn u16_at(b: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(b.get(at..at + 2)?.try_into().ok()?))
}

enum Inflated {
    /// The data, and how many bytes of the input the stream took.
    Done(Vec<u8>, usize),
    /// The input ended before the stream did.
    Short,
    Broken,
}

fn inflate(packed: &[u8]) -> Inflated {
    let mut state = Decompress::new(false);
    let mut out = Vec::with_capacity(packed.len() * 3 + 64);
    loop {
        if out.capacity() - out.len() < 64 * 1024 {
            out.reserve(out.capacity().max(64 * 1024));
        }
        let before_in = state.total_in();
        let before_out = state.total_out();
        let input = &packed[state.total_in() as usize..];
        match state.decompress_vec(input, &mut out, FlushDecompress::None) {
            Ok(Status::StreamEnd) => return Inflated::Done(out, state.total_in() as usize),
            Ok(_) => {
                if state.total_in() == before_in && state.total_out() == before_out && input.is_empty() {
                    return Inflated::Short;
                }
                if state.total_in() == before_in && state.total_out() == before_out {
                    // no progress with input and room left: the stream wants more than there is
                    return Inflated::Short;
                }
            }
            Err(_) => return Inflated::Broken,
        }
    }
}

/// Why `gzip.decompress` failed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GzipError {
    /// BadGzipFile (an OSError): a header or check sum that is wrong.
    Bad(String),
    /// EOFError: the data ends early.
    Eof,
    /// zlib.error: the deflate data is broken.
    Zlib,
}

impl GzipError {
    pub fn crash(&self) -> Crash {
        Crash(match self {
            GzipError::Bad(text) => format!("gzip.BadGzipFile: {text}"),
            GzipError::Eof => "EOFError: Compressed file ended before the end-of-stream marker was reached".into(),
            GzipError::Zlib => "zlib.error: Error -3 while decompressing data: invalid stored block lengths".into(),
        })
    }
}

/// `gzip.decompress(data)`: every member, zero bytes between members skipped.
pub fn gunzip(data: &[u8]) -> Result<Vec<u8>, GzipError> {
    let mut out = Vec::new();
    let mut data = data;
    loop {
        if data.is_empty() {
            return Ok(out);
        }
        let start = header(data)?;
        let (unpacked, used) = match inflate(&data[start..]) {
            Inflated::Done(unpacked, used) => (unpacked, used),
            Inflated::Short => return Err(GzipError::Eof),
            Inflated::Broken => return Err(GzipError::Zlib),
        };
        let rest = &data[start + used..];
        if rest.len() < 8 {
            return Err(GzipError::Eof);
        }
        let crc = u32::from_le_bytes(rest[..4].try_into().unwrap_or_default());
        let length = u32::from_le_bytes(rest[4..8].try_into().unwrap_or_default());
        if crc != crc32(&unpacked, 0) {
            return Err(GzipError::Bad("CRC check failed".into()));
        }
        if length != unpacked.len() as u32 {
            return Err(GzipError::Bad("Incorrect length of data produced".into()));
        }
        out.extend_from_slice(&unpacked);
        let mut rest = &rest[8..];
        while let [0, tail @ ..] = rest {
            rest = tail;
        }
        data = rest;
    }
}

/// The length of a gzip member's header.
fn header(data: &[u8]) -> Result<usize, GzipError> {
    let magic = &data[..2.min(data.len())];
    if magic != b"\x1f\x8b" {
        return Err(GzipError::Bad(format!("Not a gzipped file ({})", bytes_repr(magic))));
    }
    let fixed = data.get(2..10).ok_or(GzipError::Eof)?;
    if fixed[0] != 8 {
        return Err(GzipError::Bad("Unknown compression method".into()));
    }
    let flags = fixed[1];
    let mut at = 10;
    if flags & 4 != 0 {
        let extra = u16_at(data, at).ok_or(GzipError::Eof)? as usize;
        at += 2;
        data.get(at..at + extra).ok_or(GzipError::Eof)?;
        at += extra;
    }
    for flag in [8, 16] {
        if flags & flag != 0 {
            // a name or a comment, ended by a zero byte (or by the end of the data)
            while let Some(&byte) = data.get(at) {
                at += 1;
                if byte == 0 {
                    break;
                }
            }
        }
    }
    if flags & 2 != 0 {
        data.get(at..at + 2).ok_or(GzipError::Eof)?;
        at += 2;
    }
    Ok(at)
}

/// `repr(b)` of a few bytes.
fn bytes_repr(bytes: &[u8]) -> String {
    let mut out = String::from("b'");
    for &b in bytes {
        match b {
            b'\\' => out.push_str("\\\\"),
            b'\'' => out.push_str("\\'"),
            b'\t' => out.push_str("\\t"),
            b'\n' => out.push_str("\\n"),
            b'\r' => out.push_str("\\r"),
            0x20..=0x7e => out.push(b as char),
            _ => out.push_str(&format!("\\x{b:02x}")),
        }
    }
    out.push('\'');
    out
}
