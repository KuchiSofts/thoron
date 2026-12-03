// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! Zip files and gzip data as Python's `zipfile` and `gzip` read and write them, for what the checks need: the
//! entries of a delta package (stored or deflated), a copy with entries changed, and `gzip.decompress` with its
//! three kinds of failure (a bad header or check sum, data that ends early, deflate data that is broken).

use crate::py::Crash;
use flate2::{Compress, Compression, Decompress, FlushCompress, FlushDecompress, Status};

const STORED: u16 = 0;
const DEFLATED: u16 = 8;

/// One entry of a zip file, its data unpacked.
#[derive(Debug, Clone)]
pub struct Entry {
    pub name: String,
    pub method: u16,
    pub time: u16,
    pub date: u16,
    pub made_by: u16,
    pub external: u32,
    pub data: Vec<u8>,
}

fn bad_zip(text: &str) -> Crash {
    Crash(format!("zipfile.BadZipFile: {text}"))
}

fn u16_at(b: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(b.get(at..at + 2)?.try_into().ok()?))
}

fn u32_at(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(at..at + 4)?.try_into().ok()?))
}

/// Every entry of the zip file `data`, in the order its central directory lists them.
pub fn entries(data: &[u8]) -> Result<Vec<Entry>, Crash> {
    let not_zip = || bad_zip("File is not a zip file");
    let lowest = data.len().saturating_sub(22 + 65535);
    let end = (lowest..=data.len().saturating_sub(22))
        .rev()
        .find(|&at| data[at..].starts_with(b"PK\x05\x06"))
        .ok_or_else(not_zip)?;
    let count = u16_at(data, end + 10).ok_or_else(not_zip)? as usize;
    let size = u32_at(data, end + 12).ok_or_else(not_zip)? as usize;
    let offset = u32_at(data, end + 16).ok_or_else(not_zip)? as usize;
    if count == 0xFFFF || size == 0xFFFF_FFFF || offset == 0xFFFF_FFFF {
        return Err(bad_zip("zip64 archives are not read by this check"));
    }
    // a zip file with something before it (a program): the directory is where its size says, before the end
    let base = end
        .checked_sub(size + offset)
        .ok_or_else(|| bad_zip("Bad magic number for central directory"))?;
    let mut at = base + offset;
    let mut out = Vec::with_capacity(count);
    for _ in 0..count {
        let fail = || bad_zip("Bad magic number for central directory");
        if !data.get(at..).is_some_and(|rest| rest.starts_with(b"PK\x01\x02")) {
            return Err(fail());
        }
        let made_by = u16_at(data, at + 4).ok_or_else(fail)?;
        let flags = u16_at(data, at + 8).ok_or_else(fail)?;
        let method = u16_at(data, at + 10).ok_or_else(fail)?;
        let time = u16_at(data, at + 12).ok_or_else(fail)?;
        let date = u16_at(data, at + 14).ok_or_else(fail)?;
        let crc = u32_at(data, at + 16).ok_or_else(fail)?;
        let packed = u32_at(data, at + 20).ok_or_else(fail)? as usize;
        let name_len = u16_at(data, at + 28).ok_or_else(fail)? as usize;
        let extra_len = u16_at(data, at + 30).ok_or_else(fail)? as usize;
        let comment_len = u16_at(data, at + 32).ok_or_else(fail)? as usize;
        let external = u32_at(data, at + 38).ok_or_else(fail)?;
        let local = u32_at(data, at + 42).ok_or_else(fail)? as usize + base;
        let raw_name = data.get(at + 46..at + 46 + name_len).ok_or_else(fail)?;
        let name = if flags & 0x800 != 0 {
            String::from_utf8_lossy(raw_name).into_owned()
        } else {
            raw_name.iter().map(|b| cp437(*b)).collect()
        };
        at += 46 + name_len + extra_len + comment_len;
        if !data.get(local..).is_some_and(|rest| rest.starts_with(b"PK\x03\x04")) {
            return Err(bad_zip("Bad magic number for file header"));
        }
        let local_name = u16_at(data, local + 26).ok_or_else(fail)? as usize;
        let local_extra = u16_at(data, local + 28).ok_or_else(fail)? as usize;
        let start = local + 30 + local_name + local_extra;
        let packed = data
            .get(start..start + packed)
            .ok_or_else(|| bad_zip("Truncated file header"))?;
        let unpacked = match method {
            STORED => packed.to_vec(),
            DEFLATED => {
                inflate_all(packed).ok_or_else(|| Crash("zlib.error: Error -3 while decompressing data".into()))?
            }
            other => {
                return Err(Crash(format!(
                    "NotImplementedError: That compression method is not supported ({other})"
                )))
            }
        };
        if crc32fast::hash(&unpacked) != crc {
            return Err(bad_zip(&format!("Bad CRC-32 for file {}", crate::py::repr(&name))));
        }
        out.push(Entry {
            name,
            method,
            time,
            date,
            made_by,
            external,
            data: unpacked,
        });
    }
    Ok(out)
}

/// `ZipFile(path).read(name)`.
pub fn read(data: &[u8], name: &str) -> Result<Vec<u8>, Crash> {
    entries(data)?
        .into_iter()
        .find(|e| e.name == name)
        .map(|e| e.data)
        .ok_or_else(|| {
            Crash(format!(
                "KeyError: \"There is no item named {} in the archive\"",
                crate::py::repr(name)
            ))
        })
}

/// A zip file of `entries`, each written with its own method, time and attributes.
pub fn write(entries: &[Entry]) -> Result<Vec<u8>, Crash> {
    let mut out = Vec::new();
    let mut directory = Vec::new();
    for e in entries {
        let packed = match e.method {
            STORED => e.data.clone(),
            DEFLATED => deflate(&e.data),
            other => {
                return Err(Crash(format!(
                    "NotImplementedError: That compression method is not supported ({other})"
                )))
            }
        };
        let crc = crc32fast::hash(&e.data);
        let name = e.name.as_bytes();
        let flags: u16 = if e.name.is_ascii() { 0 } else { 0x800 };
        let offset = out.len() as u32;
        let version: u16 = 20;
        let mut header = Vec::new();
        header.extend_from_slice(&version.to_le_bytes());
        header.extend_from_slice(&flags.to_le_bytes());
        header.extend_from_slice(&e.method.to_le_bytes());
        header.extend_from_slice(&e.time.to_le_bytes());
        header.extend_from_slice(&e.date.to_le_bytes());
        header.extend_from_slice(&crc.to_le_bytes());
        header.extend_from_slice(&(packed.len() as u32).to_le_bytes());
        header.extend_from_slice(&(e.data.len() as u32).to_le_bytes());
        header.extend_from_slice(&(name.len() as u16).to_le_bytes());
        header.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(b"PK\x03\x04");
        out.extend_from_slice(&header);
        out.extend_from_slice(name);
        out.extend_from_slice(&packed);
        directory.extend_from_slice(b"PK\x01\x02");
        directory.extend_from_slice(&((e.made_by & 0xFF00) | version).to_le_bytes());
        directory.extend_from_slice(&header);
        directory.extend_from_slice(&[0; 6]); // comment length, disk, internal attributes
        directory.extend_from_slice(&e.external.to_le_bytes());
        directory.extend_from_slice(&offset.to_le_bytes());
        directory.extend_from_slice(name);
    }
    let start = out.len() as u32;
    out.extend_from_slice(&directory);
    out.extend_from_slice(b"PK\x05\x06\0\0\0\0");
    out.extend_from_slice(&(entries.len() as u16).to_le_bytes());
    out.extend_from_slice(&(entries.len() as u16).to_le_bytes());
    out.extend_from_slice(&(directory.len() as u32).to_le_bytes());
    out.extend_from_slice(&start.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    Ok(out)
}

/// Raw deflate data unpacked whole; None when it is broken or ends early.
fn inflate_all(packed: &[u8]) -> Option<Vec<u8>> {
    match inflate(packed) {
        Inflated::Done(data, _) => Some(data),
        _ => None,
    }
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

fn deflate(data: &[u8]) -> Vec<u8> {
    let mut state = Compress::new(Compression::new(6), false);
    let mut out = Vec::with_capacity(data.len() / 2 + 64);
    loop {
        if out.capacity() - out.len() < 64 * 1024 {
            out.reserve(64 * 1024);
        }
        let input = &data[state.total_in() as usize..];
        match state.compress_vec(input, &mut out, FlushCompress::Finish) {
            Ok(Status::StreamEnd) => return out,
            Ok(_) => continue,
            Err(_) => return out,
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
        if crc != crc32fast::hash(&unpacked) {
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

/// A byte of a name in a zip file without the UTF-8 flag: code page 437, as Python reads it.
fn cp437(byte: u8) -> char {
    const HIGH: &str = "ÇüéâäàåçêëèïîìÄÅÉæÆôöòûùÿÖÜ¢£¥₧ƒáíóúñÑªº¿⌐¬½¼¡«»░▒▓│┤╡╢╖╕╣║╗╝╜╛┐└┴┬├─┼╞╟╚╔╩╦╠═╬╧╨╤╥╙╘╒╓╫╪┘┌█▄▌▐▀αßΓπΣσµτΦΘΩδ∞φε∩≡±≥≤⌠⌡÷≈°∙·√ⁿ²■\u{a0}";
    if byte < 0x80 {
        byte as char
    } else {
        HIGH.chars().nth(usize::from(byte - 0x80)).unwrap_or('\u{fffd}')
    }
}
