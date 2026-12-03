// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! gzip data read as Python's `gzip` module reads it, with its errors: every member, zeros between members
//! passed over, the header's fields, the CRC-32 and the length at the end of each member.
//!
//! A deflate stream that cannot be read is zlib's error -3; zlib names what it found wrong, and this reader (and
//! thoron-common's .zip reader) says "invalid block type" for every such error.

use thoron_common::deflate::crc32;

/// Why gzip data stopped being read, as Python raised it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Stop {
    /// `gzip.BadGzipFile` with its text.
    BadGzip(String),
    /// `EOFError`: the data ends inside a member.
    Eof,
    /// `zlib.error` with its text.
    Zlib(String),
}

/// What could be read and why the reading stopped (None: every member read whole).
#[derive(Debug)]
pub struct Read {
    pub data: Vec<u8>,
    pub stop: Option<Stop>,
}

pub const EOF_TEXT: &str = "Compressed file ended before the end-of-stream marker was reached";
pub const ZLIB_TEXT: &str = "Error -3 while decompressing data: invalid block type";

impl Stop {
    /// The class of the error as Python's traceback names it.
    pub fn class(&self) -> &'static str {
        match self {
            Stop::BadGzip(_) => "gzip.BadGzipFile",
            Stop::Eof => "EOFError",
            Stop::Zlib(_) => "zlib.error",
        }
    }

    /// `str()` of the error.
    pub fn text(&self) -> String {
        match self {
            Stop::BadGzip(text) | Stop::Zlib(text) => text.clone(),
            Stop::Eof => EOF_TEXT.to_string(),
        }
    }
}

/// The member header at `data[at..]`: where its deflate data starts, None at the end of the data (Python's
/// `_read_gzip_header` returning None), or why it is not a header.
fn header(data: &[u8], at: usize) -> Result<Option<usize>, Stop> {
    let rest = &data[at..];
    if rest.is_empty() {
        return Ok(None);
    }
    let magic = &rest[..rest.len().min(2)];
    if magic != b"\x1f\x8b" {
        return Err(Stop::BadGzip(format!(
            "Not a gzipped file ({})",
            thoron_common::zip::bytes_repr(magic)
        )));
    }
    if rest.len() < 10 {
        return Err(Stop::Eof);
    }
    if rest[2] != 8 {
        return Err(Stop::BadGzip("Unknown compression method".into()));
    }
    let flag = rest[3];
    let mut pos = 10;
    if flag & 4 != 0 {
        if rest.len() < pos + 2 {
            return Err(Stop::Eof);
        }
        let extra = u16::from_le_bytes([rest[pos], rest[pos + 1]]) as usize;
        pos += 2;
        if rest.len() < pos + extra {
            return Err(Stop::Eof);
        }
        pos += extra;
    }
    for bit in [8u8, 16] {
        if flag & bit != 0 {
            // a name or a comment: up to a zero byte or the end of the data
            match rest[pos..].iter().position(|b| *b == 0) {
                Some(end) => pos += end + 1,
                None => pos = rest.len(),
            }
        }
    }
    if flag & 2 != 0 {
        if rest.len() < pos + 2 {
            return Err(Stop::Eof);
        }
        pos += 2;
    }
    Ok(Some(at + pos))
}

/// `gzip.decompress(data)`: every member, or the first error with what was read before it.
pub fn decompress(input: &[u8]) -> Read {
    let mut data = Vec::new();
    let mut at = 0;
    loop {
        let start = match header(input, at) {
            Ok(Some(start)) => start,
            Ok(None) => return Read { data, stop: None },
            Err(stop) => return Read { data, stop: Some(stop) },
        };
        let mut inflate = flate2::Decompress::new(false);
        let mut member = Vec::new();
        let mut buffer = vec![0u8; 1 << 16];
        let ended = loop {
            let before_in = inflate.total_in() as usize;
            let before_out = inflate.total_out();
            let status = inflate.decompress(&input[start + before_in..], &mut buffer, flate2::FlushDecompress::None);
            let produced = (inflate.total_out() - before_out) as usize;
            member.extend_from_slice(&buffer[..produced]);
            match status {
                Ok(flate2::Status::StreamEnd) => break true,
                Ok(_) if produced == 0 && inflate.total_in() as usize == before_in => break false,
                Ok(_) => continue,
                Err(_) => {
                    data.extend(member);
                    return Read {
                        data,
                        stop: Some(Stop::Zlib(ZLIB_TEXT.into())),
                    };
                }
            }
        };
        let end = start + inflate.total_in() as usize;
        if !ended || input.len() < end + 8 {
            data.extend(member);
            return Read {
                data,
                stop: Some(Stop::Eof),
            };
        }
        let crc = u32::from_le_bytes(input[end..end + 4].try_into().unwrap_or_default());
        let length = u32::from_le_bytes(input[end + 4..end + 8].try_into().unwrap_or_default());
        if crc != crc32(&member, 0) {
            data.extend(member);
            return Read {
                data,
                stop: Some(Stop::BadGzip("CRC check failed".into())),
            };
        }
        if length != member.len() as u32 {
            data.extend(member);
            return Read {
                data,
                stop: Some(Stop::BadGzip("Incorrect length of data produced".into())),
            };
        }
        data.extend(member);
        at = end + 8;
        while at < input.len() && input[at] == 0 {
            at += 1;
        }
    }
}
