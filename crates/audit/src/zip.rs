// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! ZIP archives read as Python 3.12.8's zipfile reads them (Lib/zipfile/__init__.py): the end record (with a
//! comment or ZIP64), the central directory, file names (CP437, or UTF-8 with the flag or the Unicode path extra
//! field), members stored, deflated, bzip2 or LZMA, and the same refusals: a bad header, overlapping entries,
//! encryption, damaged compressed data, a CRC mismatch.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

use crate::py::repr;
use miniz_oxide::inflate::stream::{inflate, InflateState};
use miniz_oxide::{DataFormat, MZError, MZFlush, MZStatus};
use thoron_common::deflate::crc32;

use crate::bzip2::Bz2Decompressor;
use crate::lzma::ZipLzma;
use crate::py::{bytes_repr, decode_utf8, open, PyError};
use crate::pychars::CP437_HIGH;

const END_SIG: &[u8] = b"PK\x05\x06";
const END_SIZE: i64 = 22;
const END64_LOCATOR_SIG: &[u8] = b"PK\x06\x07";
const END64_LOCATOR_SIZE: i64 = 20;
const END64_SIG: &[u8] = b"PK\x06\x06";
const END64_SIZE: i64 = 56;
const CENTRAL_SIG: &[u8] = b"PK\x01\x02";
const CENTRAL_SIZE: usize = 46;
const LOCAL_SIG: &[u8] = b"PK\x03\x04";
const LOCAL_SIZE: usize = 30;
const MAX_COMMENT: i64 = 65535;
const MAX_EXTRACT_VERSION: u8 = 63;
const UTF8_FLAG: u16 = 1 << 11;
const STORED: u16 = 0;
const DEFLATED: u16 = 8;
const BZIP2: u16 = 12;
const LZMA: u16 = 14;
const MIN_READ_SIZE: usize = 4096;
/// `ZipExtFile.read` size the release check reads with (`1 << 20`).
pub const READ_SIZE: usize = 1 << 20;

/// One member of the archive (`ZipInfo`).
#[derive(Debug, Clone)]
pub struct Member {
    pub orig_filename: String,
    pub filename: String,
    pub flag_bits: u16,
    pub compress_type: u16,
    pub crc: u32,
    pub compress_size: u64,
    pub file_size: u64,
    pub header_offset: i128,
    pub external_attr: u32,
    end_offset: Option<i128>,
}

impl Member {
    /// `ZipInfo.is_dir()`.
    pub fn is_dir(&self) -> bool {
        self.filename.ends_with('/') || (cfg!(windows) && self.filename.ends_with('\\'))
    }

    /// `repr(ZipInfo)`.
    fn repr(&self) -> String {
        let mut out = format!("<ZipInfo filename={}", repr(&self.filename));
        if self.compress_type != STORED {
            out.push_str(&format!(" compress_type={}", compressor_name(self.compress_type)));
        }
        let (hi, lo) = (self.external_attr >> 16, self.external_attr & 0xFFFF);
        if hi != 0 {
            out.push_str(&format!(" filemode={}", repr(&filemode(hi))));
        }
        if lo != 0 {
            out.push_str(&format!(" external_attr={lo:#x}"));
        }
        let isdir = self.is_dir();
        if !isdir || self.file_size != 0 {
            out.push_str(&format!(" file_size={}", self.file_size));
        }
        if (!isdir || self.compress_size != 0) && (self.compress_type != STORED || self.file_size != self.compress_size)
        {
            out.push_str(&format!(" compress_size={}", self.compress_size));
        }
        out.push('>');
        out
    }
}

fn compressor_name(kind: u16) -> String {
    let name = match kind {
        0 => "store",
        1 => "shrink",
        2..=5 => "reduce",
        6 | 10 => "implode",
        7 => "tokenize",
        8 => "deflate",
        9 => "deflate64",
        12 => "bzip2",
        14 => "lzma",
        18 => "terse",
        19 => "lz77",
        97 => "wavpack",
        98 => "ppmd",
        other => return other.to_string(),
    };
    name.to_string()
}

/// `stat.filemode` (the C version Python uses).
fn filemode(mode: u32) -> String {
    let kind = match mode & 0o170000 {
        0o100000 => '-',
        0o040000 => 'd',
        0o120000 => 'l',
        0o060000 => 'b',
        0o020000 => 'c',
        0o010000 => 'p',
        0o140000 => 's',
        _ => '?',
    };
    let bit = |b: u32, c: char| if mode & b != 0 { c } else { '-' };
    let exec = |x: u32, special: u32, set: char, unset: char| match (mode & special != 0, mode & x != 0) {
        (true, true) => set,
        (true, false) => unset,
        (false, true) => 'x',
        (false, false) => '-',
    };
    [
        kind,
        bit(0o400, 'r'),
        bit(0o200, 'w'),
        exec(0o100, 0o4000, 's', 'S'),
        bit(0o040, 'r'),
        bit(0o020, 'w'),
        exec(0o010, 0o2000, 's', 'S'),
        bit(0o004, 'r'),
        bit(0o002, 'w'),
        exec(0o001, 0o1000, 't', 'T'),
    ]
    .iter()
    .collect()
}

/// `_sanitize_filename`: cut at the first NUL; the system's separator becomes "/".
fn sanitize(name: &str) -> String {
    let name = name.split('\0').next().unwrap_or("");
    if cfg!(windows) {
        name.replace('\\', "/")
    } else {
        name.to_string()
    }
}

fn cp437(data: &[u8]) -> String {
    data.iter()
        .map(|&b| {
            if b < 0x80 {
                b as char
            } else {
                CP437_HIGH[usize::from(b - 0x80)]
            }
        })
        .collect()
}

fn name_of(data: &[u8], flags: u16) -> Result<String, PyError> {
    if flags & UTF8_FLAG != 0 {
        decode_utf8(data).map(str::to_string)
    } else {
        Ok(cp437(data))
    }
}

fn u16_at(data: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([data[at], data[at + 1]])
}

fn u32_at(data: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(data[at..at + 4].try_into().expect("4 bytes"))
}

fn u64_at(data: &[u8], at: usize) -> u64 {
    u64::from_le_bytes(data[at..at + 8].try_into().expect("8 bytes"))
}

/// Reads up to `count` bytes from `at` (fewer at the end of the file), as a Python file's read does.
fn read_at(file: &mut File, at: i128, count: u64) -> Result<Vec<u8>, PyError> {
    let at = u64::try_from(at).map_err(|_| PyError::new("OSError", "[Errno 22] Invalid argument"))?;
    file.seek(SeekFrom::Start(at))
        .map_err(|e| PyError::new("OSError", e.to_string()))?;
    let mut data = Vec::new();
    file.by_ref()
        .take(count)
        .read_to_end(&mut data)
        .map_err(|e| PyError::new("OSError", e.to_string()))?;
    Ok(data)
}

/// The end record: (signature, size of the central directory, its offset, where the record is).
struct End {
    zip64: bool,
    size_cd: u64,
    offset_cd: u64,
    location: i128,
}

/// `_EndRecData`; None when there is none (an OSError on the way counts as none too).
fn end_record(file: &mut File, filesize: i128) -> Result<Option<End>, PyError> {
    if filesize < i128::from(END_SIZE) {
        return Ok(None);
    }
    let data = read_at(file, filesize - i128::from(END_SIZE), END_SIZE as u64)?;
    if data.len() == END_SIZE as usize && data.starts_with(END_SIG) && data.ends_with(b"\0\0") {
        let end = End {
            zip64: false,
            size_cd: u64::from(u32_at(&data, 12)),
            offset_cd: u64::from(u32_at(&data, 16)),
            location: filesize - i128::from(END_SIZE),
        };
        return end_record64(file, filesize, -i128::from(END_SIZE), end).map(Some);
    }
    let comment_start = (filesize - i128::from(MAX_COMMENT) - i128::from(END_SIZE)).max(0);
    let data = read_at(file, comment_start, (MAX_COMMENT + END_SIZE) as u64)?;
    let Some(start) = data.windows(4).rposition(|w| w == END_SIG) else {
        return Ok(None);
    };
    let record = &data[start..data.len().min(start + END_SIZE as usize)];
    if record.len() != END_SIZE as usize {
        return Ok(None);
    }
    let end = End {
        zip64: false,
        size_cd: u64::from(u32_at(record, 12)),
        offset_cd: u64::from(u32_at(record, 16)),
        location: comment_start + start as i128,
    };
    end_record64(file, filesize, comment_start + start as i128 - filesize, end).map(Some)
}

/// `_EndRecData64`: the ZIP64 end record, when its locator is there.
fn end_record64(file: &mut File, filesize: i128, offset: i128, end: End) -> Result<End, PyError> {
    let at = filesize + offset - i128::from(END64_LOCATOR_SIZE);
    if at < 0 {
        return Ok(end);
    }
    let data = read_at(file, at, END64_LOCATOR_SIZE as u64)?;
    if data.len() != END64_LOCATOR_SIZE as usize || !data.starts_with(END64_LOCATOR_SIG) {
        return Ok(end);
    }
    let (disk, disks) = (u32_at(&data, 4), u32_at(&data, 16));
    if disk != 0 || disks > 1 {
        return Err(PyError::bad_zip("zipfiles that span multiple disks are not supported"));
    }
    let at = filesize + offset - i128::from(END64_LOCATOR_SIZE) - i128::from(END64_SIZE);
    if at < 0 {
        // the seek raises OSError, which the caller turns into "File is not a zip file"
        return Err(PyError::new("OSError", ""));
    }
    let data = read_at(file, at, END64_SIZE as u64)?;
    if data.len() != END64_SIZE as usize || !data.starts_with(END64_SIG) {
        return Ok(end);
    }
    Ok(End {
        zip64: true,
        size_cd: u64_at(&data, 40),
        offset_cd: u64_at(&data, 48),
        location: end.location,
    })
}

/// An open archive (`zipfile.ZipFile(path)`).
pub struct Archive {
    file: File,
    pub members: Vec<Member>,
}

impl Archive {
    /// Opens `path` (shown as `name` in errors) and reads its central directory.
    pub fn open(path: &Path, name: &str) -> Result<Archive, PyError> {
        let mut file = open(path, name)?;
        let filesize = i128::from(
            file.seek(SeekFrom::End(0))
                .map_err(|e| PyError::new("OSError", e.to_string()))?,
        );
        let not_zip = || PyError::bad_zip("File is not a zip file");
        let end = match end_record(&mut file, filesize) {
            Ok(Some(end)) => end,
            Ok(None) => return Err(not_zip()),
            Err(e) if e.kind == "OSError" => return Err(not_zip()),
            Err(e) => return Err(e),
        };
        let mut concat = end.location - i128::from(end.size_cd) - i128::from(end.offset_cd);
        if end.zip64 {
            concat -= i128::from(END64_SIZE + END64_LOCATOR_SIZE);
        }
        let start_dir = i128::from(end.offset_cd) + concat;
        if start_dir < 0 {
            return Err(PyError::bad_zip("Bad offset for central directory"));
        }
        let data = read_at(&mut file, start_dir, end.size_cd)?;
        let mut members = Vec::new();
        let (mut total, mut pos) = (0u128, 0usize);
        while total < u128::from(end.size_cd) {
            if data.len() < pos + CENTRAL_SIZE {
                return Err(PyError::bad_zip("Truncated central directory"));
            }
            let cd = &data[pos..pos + CENTRAL_SIZE];
            if !cd.starts_with(CENTRAL_SIG) {
                return Err(PyError::bad_zip("Bad magic number for central directory"));
            }
            pos += CENTRAL_SIZE;
            let (name_len, extra_len, comment_len) = (
                usize::from(u16_at(cd, 28)),
                usize::from(u16_at(cd, 30)),
                usize::from(u16_at(cd, 32)),
            );
            let mut take = |len: usize| {
                let part = &data[pos.min(data.len())..(pos + len).min(data.len())];
                pos += len;
                part
            };
            let raw_name = take(name_len);
            let name_crc = crc32(raw_name, 0);
            let flag_bits = u16_at(cd, 8);
            let orig_filename = name_of(raw_name, flag_bits)?;
            let extra = take(extra_len).to_vec();
            take(comment_len);
            let extract_version = cd[6];
            let mut member = Member {
                filename: sanitize(&orig_filename),
                orig_filename,
                flag_bits,
                compress_type: u16_at(cd, 10),
                crc: u32_at(cd, 16),
                compress_size: u64::from(u32_at(cd, 20)),
                file_size: u64::from(u32_at(cd, 24)),
                header_offset: i128::from(u32_at(cd, 42)),
                external_attr: u32_at(cd, 38),
                end_offset: None,
            };
            if extract_version > MAX_EXTRACT_VERSION {
                return Err(PyError::new(
                    "NotImplementedError",
                    format!("zip file version {:.1}", f64::from(extract_version) / 10.0),
                ));
            }
            decode_extra(&mut member, &extra, name_crc)?;
            member.header_offset += concat;
            members.push(member);
            total += (CENTRAL_SIZE + name_len + extra_len + comment_len) as u128;
        }
        // each member ends where the next one (by offset) starts, the last where the directory starts
        let mut order: Vec<usize> = (0..members.len()).collect();
        order.sort_by_key(|&i| std::cmp::Reverse(members[i].header_offset));
        let mut end_offset = start_dir;
        for i in order {
            members[i].end_offset = Some(end_offset);
            end_offset = members[i].header_offset;
        }
        Ok(Archive { file, members })
    }

    /// `ZipFile.open(member)`: checks the local header and returns a reader of the member's data.
    pub fn open_member(&mut self, member: &Member) -> Result<MemberReader<'_>, PyError> {
        let header = read_at(&mut self.file, member.header_offset, LOCAL_SIZE as u64)?;
        if header.len() != LOCAL_SIZE {
            return Err(PyError::bad_zip("Truncated file header"));
        }
        if !header.starts_with(LOCAL_SIG) {
            return Err(PyError::bad_zip("Bad magic number for file header"));
        }
        let name_len = u64::from(u16_at(&header, 26));
        let extra_len = i128::from(u16_at(&header, 28));
        let raw_name = read_at(&mut self.file, member.header_offset + LOCAL_SIZE as i128, name_len)?;
        let data_start = member.header_offset + LOCAL_SIZE as i128 + raw_name.len() as i128 + extra_len;
        if member.flag_bits & (1 << 5) != 0 {
            return Err(PyError::new(
                "NotImplementedError",
                "compressed patched data (flag bit 5)",
            ));
        }
        if member.flag_bits & (1 << 6) != 0 {
            return Err(PyError::new("NotImplementedError", "strong encryption (flag bit 6)"));
        }
        if name_of(&raw_name, u16_at(&header, 6))? != member.orig_filename {
            return Err(PyError::bad_zip(format!(
                "File name in directory {} and header {} differ.",
                repr(&member.orig_filename),
                bytes_repr(&raw_name)
            )));
        }
        if member
            .end_offset
            .is_some_and(|end| data_start + i128::from(member.compress_size) > end)
        {
            return Err(PyError::bad_zip(format!(
                "Overlapped entries: {} (possible zip bomb)",
                repr(&member.orig_filename)
            )));
        }
        if member.flag_bits & 1 != 0 {
            return Err(PyError::runtime(format!(
                "File {} is encrypted, password required for extraction",
                member.repr()
            )));
        }
        let (inflater, other) = match member.compress_type {
            STORED => (None, None),
            DEFLATED => (Some(Inflater::new()), None),
            BZIP2 => (None, Some(Other::Bzip2(Box::default()))),
            LZMA => (None, Some(Other::Lzma(ZipLzma::new()))),
            _ => {
                return Err(PyError::new(
                    "NotImplementedError",
                    "That compression method is not supported",
                ))
            }
        };
        Ok(MemberReader {
            file: &mut self.file,
            pos: data_start,
            compress_left: member.compress_size,
            left: member.file_size,
            eof: false,
            inflater,
            other,
            crc: 0,
            expected_crc: member.crc,
            name: member.filename.clone(),
            buffer: Vec::new(),
            offset: 0,
        })
    }
}

/// `ZipInfo._decodeExtra`: ZIP64 sizes and offset, and the Unicode path field.
fn decode_extra(member: &mut Member, extra: &[u8], name_crc: u32) -> Result<(), PyError> {
    let mut extra = extra;
    while extra.len() >= 4 {
        let (kind, len) = (u16_at(extra, 0), usize::from(u16_at(extra, 2)));
        if len + 4 > extra.len() {
            return Err(PyError::bad_zip(format!("Corrupt extra field {kind:04x} (size={len})")));
        }
        let mut data = &extra[4..len + 4];
        if kind == 0x0001 {
            let mut field = |name: &str| -> Result<u64, PyError> {
                if data.len() < 8 {
                    return Err(PyError::bad_zip(format!(
                        "Corrupt zip64 extra field. {name} not found."
                    )));
                }
                let value = u64_at(data, 0);
                data = &data[8..];
                Ok(value)
            };
            if member.file_size == 0xFFFF_FFFF_FFFF_FFFF || member.file_size == 0xFFFF_FFFF {
                member.file_size = field("File size")?;
            }
            if member.compress_size == 0xFFFF_FFFF {
                member.compress_size = field("Compress size")?;
            }
            if member.header_offset == 0xFFFF_FFFF {
                member.header_offset = i128::from(field("Header offset")?);
            }
        } else if kind == 0x7075 {
            if data.len() < 5 {
                return Err(PyError::bad_zip("Corrupt unicode path extra field (0x7075)"));
            }
            if data[0] == 1 && u32_at(data, 1) == name_crc {
                let name = decode_utf8(&data[5..])
                    .map_err(|_| PyError::bad_zip("Corrupt unicode path extra field (0x7075): invalid utf-8 bytes"))?;
                if !name.is_empty() {
                    member.filename = sanitize(name);
                }
            }
        }
        extra = &extra[len + 4..];
    }
    Ok(())
}

/// zlib's raw-deflate `decompressobj(-15)`.
struct Inflater {
    state: Box<InflateState>,
    eof: bool,
    tail: Vec<u8>,
}

impl Inflater {
    fn new() -> Inflater {
        Inflater {
            state: InflateState::new_boxed(DataFormat::Raw),
            eof: false,
            tail: Vec::new(),
        }
    }

    /// `decompress(data, max_length)`; what it leaves of `data` stays in `tail`.
    fn decompress(&mut self, data: &[u8], max_length: usize) -> Result<Vec<u8>, PyError> {
        let mut out = vec![0u8; max_length];
        let (mut used, mut written) = (0, 0);
        loop {
            let result = inflate(&mut self.state, &data[used..], &mut out[written..], MZFlush::None);
            used += result.bytes_consumed;
            written += result.bytes_written;
            match result.status {
                Ok(MZStatus::StreamEnd) => {
                    self.eof = true;
                    break;
                }
                Ok(_) if written == max_length || result.bytes_consumed + result.bytes_written == 0 => break,
                Ok(_) => {}
                Err(MZError::Buf) => break,
                Err(_) => {
                    return Err(PyError::new(
                        "zlib.error",
                        "Error -3 while decompressing data: invalid deflate data",
                    ))
                }
            }
        }
        out.truncate(written);
        self.tail = if self.eof { Vec::new() } else { data[used..].to_vec() };
        Ok(out)
    }

    /// `flush()`: what is still held back; never an error.
    fn flush(&mut self) -> Vec<u8> {
        let data = std::mem::take(&mut self.tail);
        let mut out = Vec::new();
        let mut buffer = vec![0u8; 64 * 1024];
        let mut used = 0;
        loop {
            let result = inflate(&mut self.state, &data[used..], &mut buffer, MZFlush::None);
            used += result.bytes_consumed;
            out.extend_from_slice(&buffer[..result.bytes_written]);
            match result.status {
                Ok(MZStatus::StreamEnd) => {
                    self.eof = true;
                    break;
                }
                Ok(_) if result.bytes_consumed + result.bytes_written > 0 => {}
                _ => break,
            }
        }
        out
    }
}

/// The decompressors zipfile hands the data to whole pieces at a time (`bz2.BZ2Decompressor`, zipfile's
/// `LZMADecompressor`).
enum Other {
    Bzip2(Box<Bz2Decompressor>),
    Lzma(ZipLzma),
}

impl Other {
    fn decompress(&mut self, data: &[u8]) -> Result<Vec<u8>, PyError> {
        match self {
            Other::Bzip2(d) => d.decompress(data),
            Other::Lzma(d) => d.decompress(data),
        }
    }

    fn eof(&self) -> bool {
        match self {
            Other::Bzip2(d) => d.eof,
            Other::Lzma(d) => d.eof,
        }
    }
}

/// `ZipExtFile`: a member's data, read as Python reads it (the CRC-32 is checked at the end).
pub struct MemberReader<'a> {
    file: &'a mut File,
    pos: i128,
    compress_left: u64,
    left: u64,
    eof: bool,
    inflater: Option<Inflater>,
    other: Option<Other>,
    crc: u32,
    expected_crc: u32,
    name: String,
    buffer: Vec<u8>,
    offset: usize,
}

impl MemberReader<'_> {
    /// `_read2`.
    fn read2(&mut self, n: usize) -> Result<Vec<u8>, PyError> {
        if self.compress_left == 0 {
            return Ok(Vec::new());
        }
        let n = (n.max(MIN_READ_SIZE) as u64).min(self.compress_left);
        let data = read_at(self.file, self.pos, n)?;
        self.pos += data.len() as i128;
        self.compress_left -= data.len() as u64;
        if data.is_empty() {
            return Err(PyError::new("EOFError", ""));
        }
        Ok(data)
    }

    /// `_read1`.
    fn read1(&mut self, n: usize) -> Result<Vec<u8>, PyError> {
        if self.eof || n == 0 {
            return Ok(Vec::new());
        }
        let mut data = match &mut self.inflater {
            Some(inflater) => {
                let mut data = std::mem::take(&mut inflater.tail);
                if n > data.len() {
                    let more = self.read2(n - data.len())?;
                    data.extend_from_slice(&more);
                }
                let inflater = self.inflater.as_mut().expect("an inflater");
                let mut out = inflater.decompress(&data, n.max(MIN_READ_SIZE))?;
                self.eof = inflater.eof || (self.compress_left == 0 && inflater.tail.is_empty());
                if self.eof {
                    out.extend(inflater.flush());
                }
                out
            }
            None => {
                let data = self.read2(n)?;
                match &mut self.other {
                    Some(other) => {
                        let out = other.decompress(&data)?;
                        self.eof = other.eof() || self.compress_left == 0;
                        out
                    }
                    None => {
                        self.eof = self.compress_left == 0;
                        data
                    }
                }
            }
        };
        data.truncate(usize::try_from(self.left).unwrap_or(usize::MAX).min(data.len()));
        self.left -= data.len() as u64;
        if self.left == 0 {
            self.eof = true;
        }
        self.crc = crc32(&data, self.crc);
        if self.eof && self.crc != self.expected_crc {
            return Err(PyError::bad_zip(format!("Bad CRC-32 for file {}", repr(&self.name))));
        }
        Ok(data)
    }

    /// `read(n)`.
    pub fn read(&mut self, n: usize) -> Result<Vec<u8>, PyError> {
        let end = n + self.offset;
        if end < self.buffer.len() {
            let out = self.buffer[self.offset..end].to_vec();
            self.offset = end;
            return Ok(out);
        }
        let mut n = end - self.buffer.len();
        let mut out = self.buffer[self.offset..].to_vec();
        self.buffer.clear();
        self.offset = 0;
        while n > 0 && !self.eof {
            let data = self.read1(n)?;
            if n < data.len() {
                out.extend_from_slice(&data[..n]);
                self.buffer = data;
                self.offset = n;
                break;
            }
            n -= data.len();
            out.extend_from_slice(&data);
        }
        Ok(out)
    }
}
