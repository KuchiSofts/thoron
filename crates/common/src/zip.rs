// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! .zip files written and read as Python's zipfile module did for the tools these programs replace: the same
//! headers byte for byte (version 2.0, Python's flags, zip64 fields only where Python wrote them, the local
//! header written again with the sizes once the data is in), the data deflated as zlib deflates it, and the
//! same reading, with zipfile's refusals for a damaged file.

use std::fs::{File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::Path;

use crate::deflate::{crc32, Deflater};
use crate::inflate::Decompress;
use crate::python::repr;

pub const STORED: u16 = 0;
pub const DEFLATED: u16 = 8;
/// Python's ZIP64_LIMIT: from this size on, zip64 fields are written.
const ZIP64_LIMIT: u64 = (1 << 31) - 1;
const ZIP_FILECOUNT_LIMIT: usize = (1 << 16) - 1;
const ZIP64_VERSION: u8 = 45;
const DEFAULT_VERSION: u8 = 20;

/// One entry of a .zip (Python's ZipInfo).
#[derive(Clone, Debug)]
pub struct ZipInfo {
    pub filename: String,
    pub orig_filename: String,
    pub date_time: [u16; 6],
    pub compress_type: u16,
    /// The deflate level of a new entry (None: zlib's default, 6).
    pub compress_level: Option<i32>,
    pub create_system: u8,
    pub create_version: u8,
    pub extract_version: u8,
    pub reserved: u8,
    pub flag_bits: u16,
    pub crc: u32,
    pub compress_size: u64,
    pub file_size: u64,
    pub header_offset: u64,
    pub internal_attr: u16,
    pub external_attr: u32,
    pub extra: Vec<u8>,
    pub comment: Vec<u8>,
    /// Where the next entry (by place) or the central directory starts, for an entry read (`_end_offset`).
    pub end_offset: Option<u64>,
}

impl ZipInfo {
    /// `zipfile.ZipInfo(name, date_time=...)`; refused for a time before 1980.
    pub fn new(name: &str, date_time: [u16; 6]) -> Result<ZipInfo, String> {
        let mut name = name.split('\0').next().unwrap_or("").to_string();
        if cfg!(windows) {
            name = name.replace('\\', "/");
        }
        if date_time[0] < 1980 {
            return Err("ZIP does not support timestamps before 1980".into());
        }
        Ok(ZipInfo {
            orig_filename: name.clone(),
            filename: name,
            date_time,
            compress_type: STORED,
            compress_level: None,
            create_system: if cfg!(windows) { 0 } else { 3 },
            create_version: DEFAULT_VERSION,
            extract_version: DEFAULT_VERSION,
            reserved: 0,
            flag_bits: 0,
            crc: 0,
            compress_size: 0,
            file_size: 0,
            header_offset: 0,
            internal_attr: 0,
            external_attr: 0,
            extra: Vec::new(),
            comment: Vec::new(),
            end_offset: None,
        })
    }

    pub fn is_dir(&self) -> bool {
        self.filename.ends_with('/')
    }

    fn dos_time(&self) -> (u16, u16) {
        let dt = self.date_time;
        let date = ((dt[0].wrapping_sub(1980)) << 9) | (dt[1] << 5) | dt[2];
        let time = (dt[3] << 11) | (dt[4] << 5) | (dt[5] / 2);
        (date, time)
    }

    /// The name as stored, and the flags with the UTF-8 bit when it is not ASCII.
    fn encoded(&self) -> (Vec<u8>, u16) {
        if self.filename.is_ascii() {
            (self.filename.as_bytes().to_vec(), self.flag_bits)
        } else {
            (self.filename.as_bytes().to_vec(), self.flag_bits | 0x800)
        }
    }

    /// The local header (Python's `FileHeader(zip64)`).
    fn local_header(&mut self, zip64: bool) -> io::Result<Vec<u8>> {
        let (date, time) = self.dos_time();
        let (crc, mut compress_size, mut file_size) = if self.flag_bits & 0x08 != 0 {
            (0, 0, 0)
        } else {
            (self.crc, self.compress_size, self.file_size)
        };
        let mut extra = self.extra.clone();
        let mut min_version = 0;
        if zip64 {
            extra.extend(1u16.to_le_bytes());
            extra.extend(16u16.to_le_bytes());
            extra.extend(file_size.to_le_bytes());
            extra.extend(compress_size.to_le_bytes());
        }
        if file_size > ZIP64_LIMIT || compress_size > ZIP64_LIMIT {
            if !zip64 {
                return Err(io::Error::other("Filesize would require ZIP64 extensions"));
            }
            file_size = 0xffff_ffff;
            compress_size = 0xffff_ffff;
            min_version = ZIP64_VERSION;
        }
        self.extract_version = self.extract_version.max(min_version);
        self.create_version = self.create_version.max(min_version);
        let (name, flags) = self.encoded();
        let mut out = b"PK\x03\x04".to_vec();
        out.push(self.extract_version);
        out.push(self.reserved);
        out.extend(flags.to_le_bytes());
        out.extend(self.compress_type.to_le_bytes());
        out.extend(time.to_le_bytes());
        out.extend(date.to_le_bytes());
        out.extend(crc.to_le_bytes());
        out.extend((compress_size as u32).to_le_bytes());
        out.extend((file_size as u32).to_le_bytes());
        out.extend((name.len() as u16).to_le_bytes());
        out.extend((extra.len() as u16).to_le_bytes());
        out.extend(name);
        out.extend(extra);
        Ok(out)
    }
}

/// The time a .zip holds for `epoch` seconds since 1970 (`time.gmtime(epoch)[:6]`).
pub fn date_time(epoch: i64) -> [u16; 6] {
    let (y, m, d, hour, minute, second) = crate::python::gmtime(epoch);
    [y as u16, m as u16, d as u16, hour as u16, minute as u16, second as u16]
}

/// A .zip being written (Python's `zipfile.ZipFile(path, "w" or "x")`, or of a `BytesIO`), into a file or any
/// output that can seek.
pub struct Writer<W: Write + Seek = File> {
    file: W,
    filelist: Vec<ZipInfo>,
    start_dir: u64,
}

impl Writer<File> {
    /// A new .zip at `path`; with `exclusive` it must not be there yet (mode "x").
    pub fn create(path: &Path, exclusive: bool) -> io::Result<Writer> {
        let file = if exclusive {
            OpenOptions::new().write(true).create_new(true).open(path)?
        } else {
            File::create(path)?
        };
        Ok(Writer {
            file,
            filelist: Vec::new(),
            start_dir: 0,
        })
    }
}

impl<W: Write + Seek> Writer<W> {
    /// A new .zip written into `out` from its start (`zipfile.ZipFile(BytesIO(), "w")`).
    pub fn new(out: W) -> Writer<W> {
        Writer {
            file: out,
            filelist: Vec::new(),
            start_dir: 0,
        }
    }

    /// `ZipFile.open(info, "w")` and the data copied in from `source` 1 MiB at a time; `info.file_size` is what
    /// it was declared to be (it decides whether the local header has zip64 fields).
    pub fn write_from(&mut self, mut info: ZipInfo, source: &mut dyn Read) -> io::Result<()> {
        info.compress_size = 0;
        info.crc = 0;
        info.flag_bits = 0;
        if info.external_attr == 0 {
            info.external_attr = 0o600 << 16;
        }
        let zip64 = info.file_size as f64 * 1.05 > ZIP64_LIMIT as f64;
        self.file.seek(SeekFrom::Start(self.start_dir))?;
        info.header_offset = self.start_dir;
        let head = info.local_header(zip64)?;
        self.file.write_all(&head)?;
        let mut deflater = (info.compress_type == DEFLATED).then(|| Deflater::new(info.compress_level.unwrap_or(-1)));
        let (mut crc, mut size, mut compressed) = (0u32, 0u64, 0u64);
        let mut buffer = vec![0u8; 1 << 20];
        loop {
            let read = read_full(source, &mut buffer)?;
            if read == 0 {
                break;
            }
            let data = &buffer[..read];
            crc = crc32(data, crc);
            size += read as u64;
            let out = match deflater.as_mut() {
                Some(d) => d.compress(data),
                None => data.to_vec(),
            };
            compressed += out.len() as u64;
            self.file.write_all(&out)?;
        }
        if let Some(d) = deflater.as_mut() {
            let out = d.finish();
            compressed += out.len() as u64;
            self.file.write_all(&out)?;
        }
        info.compress_size = compressed;
        info.crc = crc;
        info.file_size = size;
        if !zip64 {
            if size > ZIP64_LIMIT {
                return Err(io::Error::other("File size too large, try using force_zip64"));
            }
            if compressed > ZIP64_LIMIT {
                return Err(io::Error::other("Compressed size too large, try using force_zip64"));
            }
        }
        self.start_dir = self.file.stream_position()?;
        self.file.seek(SeekFrom::Start(info.header_offset))?;
        let head = info.local_header(zip64)?;
        self.file.write_all(&head)?;
        self.file.seek(SeekFrom::Start(self.start_dir))?;
        self.filelist.push(info);
        Ok(())
    }

    /// `ZipFile.writestr(info, data)`.
    pub fn writestr(&mut self, mut info: ZipInfo, data: &[u8]) -> io::Result<()> {
        info.file_size = data.len() as u64;
        let mut source = data;
        self.write_from(info, &mut source)
    }

    /// The central directory and its end written; the output given back.
    pub fn close(mut self) -> io::Result<W> {
        self.file.seek(SeekFrom::Start(self.start_dir))?;
        let mut out = Vec::new();
        for info in &self.filelist {
            let (date, time) = info.dos_time();
            let mut extra: Vec<u64> = Vec::new();
            let (file_size, compress_size) = if info.file_size > ZIP64_LIMIT || info.compress_size > ZIP64_LIMIT {
                extra.push(info.file_size);
                extra.push(info.compress_size);
                (0xffff_ffffu64, 0xffff_ffffu64)
            } else {
                (info.file_size, info.compress_size)
            };
            let header_offset = if info.header_offset > ZIP64_LIMIT {
                extra.push(info.header_offset);
                0xffff_ffff
            } else {
                info.header_offset
            };
            let mut extra_data = info.extra.clone();
            let mut min_version = 0;
            if !extra.is_empty() {
                let mut zip64 = Vec::new();
                zip64.extend(1u16.to_le_bytes());
                zip64.extend((8 * extra.len() as u16).to_le_bytes());
                for v in &extra {
                    zip64.extend(v.to_le_bytes());
                }
                zip64.extend(strip_extra(&extra_data, 1));
                extra_data = zip64;
                min_version = ZIP64_VERSION;
            }
            let (name, flags) = info.encoded();
            out.extend(b"PK\x01\x02");
            out.push(info.create_version.max(min_version));
            out.push(info.create_system);
            out.push(info.extract_version.max(min_version));
            out.push(info.reserved);
            out.extend(flags.to_le_bytes());
            out.extend(info.compress_type.to_le_bytes());
            out.extend(time.to_le_bytes());
            out.extend(date.to_le_bytes());
            out.extend(info.crc.to_le_bytes());
            out.extend((compress_size as u32).to_le_bytes());
            out.extend((file_size as u32).to_le_bytes());
            out.extend((name.len() as u16).to_le_bytes());
            out.extend((extra_data.len() as u16).to_le_bytes());
            out.extend((info.comment.len() as u16).to_le_bytes());
            out.extend(0u16.to_le_bytes());
            out.extend(info.internal_attr.to_le_bytes());
            out.extend(info.external_attr.to_le_bytes());
            out.extend((header_offset as u32).to_le_bytes());
            out.extend(name);
            out.extend(extra_data);
            out.extend(&info.comment);
        }
        let pos2 = self.start_dir + out.len() as u64;
        let mut count = self.filelist.len() as u64;
        let mut size = pos2 - self.start_dir;
        let mut offset = self.start_dir;
        if count as usize > ZIP_FILECOUNT_LIMIT || offset > ZIP64_LIMIT || size > ZIP64_LIMIT {
            out.extend(b"PK\x06\x06");
            out.extend(44u64.to_le_bytes());
            out.extend(45u16.to_le_bytes());
            out.extend(45u16.to_le_bytes());
            out.extend(0u32.to_le_bytes());
            out.extend(0u32.to_le_bytes());
            out.extend(count.to_le_bytes());
            out.extend(count.to_le_bytes());
            out.extend(size.to_le_bytes());
            out.extend(offset.to_le_bytes());
            out.extend(b"PK\x06\x07");
            out.extend(0u32.to_le_bytes());
            out.extend(pos2.to_le_bytes());
            out.extend(1u32.to_le_bytes());
            count = count.min(0xffff);
            size = size.min(0xffff_ffff);
            offset = offset.min(0xffff_ffff);
        }
        out.extend(b"PK\x05\x06");
        out.extend(0u16.to_le_bytes());
        out.extend(0u16.to_le_bytes());
        out.extend((count as u16).to_le_bytes());
        out.extend((count as u16).to_le_bytes());
        out.extend((size as u32).to_le_bytes());
        out.extend((offset as u32).to_le_bytes());
        out.extend(0u16.to_le_bytes());
        self.file.write_all(&out)?;
        self.file.flush()?;
        Ok(self.file)
    }
}

fn read_full(source: &mut dyn Read, buffer: &mut [u8]) -> io::Result<usize> {
    let mut filled = 0;
    while filled < buffer.len() {
        match source.read(&mut buffer[filled..]) {
            Ok(0) => break,
            Ok(n) => filled += n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
    }
    Ok(filled)
}

/// `extra` without its fields of the kind `tag`.
fn strip_extra(extra: &[u8], tag: u16) -> Vec<u8> {
    let mut out = Vec::new();
    let mut at = 0;
    while at + 4 <= extra.len() {
        let kind = u16::from_le_bytes([extra[at], extra[at + 1]]);
        let len = u16::from_le_bytes([extra[at + 2], extra[at + 3]]) as usize;
        let end = (at + 4 + len).min(extra.len());
        if kind != tag {
            out.extend(&extra[at..end]);
        }
        at = at + 4 + len;
    }
    out
}

// ----- reading -----------------------------------------------------------------------------------------------

/// Why a .zip or one of its entries could not be read, by the kind of Python's error.
#[derive(Debug, PartialEq, Eq)]
pub enum ZipError {
    /// zipfile.BadZipFile
    Bad(String),
    /// zlib.error
    Zlib(String),
    /// EOFError: the entry's data ends early
    Eof,
    /// OSError
    Os(String),
    /// NotImplementedError and RuntimeError (an encrypted entry, another compression)
    Other(String),
}

impl std::fmt::Display for ZipError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ZipError::Bad(t) | ZipError::Zlib(t) | ZipError::Os(t) | ZipError::Other(t) => f.write_str(t),
            ZipError::Eof => Ok(()),
        }
    }
}

const CP437: [char; 128] = [
    'Ç', 'ü', 'é', 'â', 'ä', 'à', 'å', 'ç', 'ê', 'ë', 'è', 'ï', 'î', 'ì', 'Ä', 'Å', 'É', 'æ', 'Æ', 'ô', 'ö', 'ò', 'û',
    'ù', 'ÿ', 'Ö', 'Ü', '¢', '£', '¥', '₧', 'ƒ', 'á', 'í', 'ó', 'ú', 'ñ', 'Ñ', 'ª', 'º', '¿', '⌐', '¬', '½', '¼', '¡',
    '«', '»', '░', '▒', '▓', '│', '┤', '╡', '╢', '╖', '╕', '╣', '║', '╗', '╝', '╜', '╛', '┐', '└', '┴', '┬', '├', '─',
    '┼', '╞', '╟', '╚', '╔', '╩', '╦', '╠', '═', '╬', '╧', '╨', '╤', '╥', '╙', '╘', '╒', '╓', '╫', '╪', '┘', '┌', '█',
    '▄', '▌', '▐', '▀', 'α', 'ß', 'Γ', 'π', 'Σ', 'σ', 'µ', 'τ', 'Φ', 'Θ', 'Ω', 'δ', '∞', 'φ', 'ε', '∩', '≡', '±', '≥',
    '≤', '⌠', '⌡', '÷', '≈', '°', '∙', '·', '√', 'ⁿ', '²', '■', '\u{a0}',
];

fn cp437(data: &[u8]) -> String {
    data.iter()
        .map(|b| {
            if *b < 128 {
                *b as char
            } else {
                CP437[(*b - 128) as usize]
            }
        })
        .collect()
}

fn decode_name(data: &[u8], utf8: bool) -> Result<String, ZipError> {
    if utf8 {
        crate::python::decode(data).map_err(ZipError::Other)
    } else {
        Ok(cp437(data))
    }
}

fn u16_at(d: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([d[at], d[at + 1]])
}

fn u32_at(d: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([d[at], d[at + 1], d[at + 2], d[at + 3]])
}

fn u64_at(d: &[u8], at: usize) -> u64 {
    u64::from_le_bytes(d[at..at + 8].try_into().unwrap_or_default())
}

/// A .zip opened for reading (Python's `zipfile.ZipFile(file)`), from a file or any input that can seek.
pub struct Reader<R: Read + Seek = File> {
    file: R,
    pub infos: Vec<ZipInfo>,
}

fn os(e: io::Error) -> ZipError {
    ZipError::Os(e.to_string())
}

impl<R: Read + Seek> Reader<R> {
    /// The central directory of the .zip `source` holds, read as zipfile reads it.
    pub fn new(mut source: R) -> Result<Reader<R>, ZipError> {
        let infos = Self::directory(&mut source)?;
        Ok(Reader { file: source, infos })
    }

    fn end_record(file: &mut R) -> Result<Option<(Vec<u64>, u64)>, ZipError> {
        let size = file.seek(SeekFrom::End(0)).map_err(os)?;
        let not_zip = || ZipError::Bad("File is not a zip file".into());
        let (record, location) = if size >= 22 {
            file.seek(SeekFrom::Start(size - 22)).map_err(|_| not_zip())?;
            let mut data = [0u8; 22];
            file.read_exact(&mut data).map_err(|_| not_zip())?;
            if &data[..4] == b"PK\x05\x06" && data[20..22] == [0, 0] {
                (data.to_vec(), size - 22)
            } else {
                let start = size.saturating_sub((1 << 16) + 22);
                file.seek(SeekFrom::Start(start)).map_err(os)?;
                let mut data = Vec::new();
                file.read_to_end(&mut data).map_err(os)?;
                let Some(at) = data.windows(4).rposition(|w| w == b"PK\x05\x06") else {
                    return Ok(None);
                };
                if at + 22 > data.len() {
                    return Ok(None);
                }
                (data[at..at + 22].to_vec(), start + at as u64)
            }
        } else {
            return Ok(None);
        };
        let mut fields = vec![
            u16_at(&record, 4) as u64,
            u16_at(&record, 6) as u64,
            u16_at(&record, 8) as u64,
            u16_at(&record, 10) as u64,
            u32_at(&record, 12) as u64,
            u32_at(&record, 16) as u64,
        ];
        let mut location = location;
        // the zip64 end of central directory, when its locator stands just before
        if location >= 20 {
            file.seek(SeekFrom::Start(location - 20)).map_err(os)?;
            let mut locator = [0u8; 20];
            if file.read_exact(&mut locator).is_ok() && &locator[..4] == b"PK\x06\x07" {
                let disk = u32_at(&locator, 4);
                let disks = u32_at(&locator, 16);
                if disk != 0 || disks > 1 {
                    return Err(ZipError::Bad(
                        "zipfiles that span multiple disks are not supported".into(),
                    ));
                }
                if location >= 20 + 56 {
                    file.seek(SeekFrom::Start(location - 20 - 56)).map_err(os)?;
                    let mut record = [0u8; 56];
                    if file.read_exact(&mut record).is_ok() && &record[..4] == b"PK\x06\x06" {
                        fields = vec![
                            u32_at(&record, 16) as u64,
                            u32_at(&record, 20) as u64,
                            u64_at(&record, 24),
                            u64_at(&record, 32),
                            u64_at(&record, 40),
                            u64_at(&record, 48),
                        ];
                        location -= 20 + 56;
                        return Ok(Some((fields, location)));
                    }
                }
            }
        }
        let _ = &mut fields;
        Ok(Some((fields, location)))
    }

    fn directory(file: &mut R) -> Result<Vec<ZipInfo>, ZipError> {
        let Some((fields, location)) = Self::end_record(file)? else {
            return Err(ZipError::Bad("File is not a zip file".into()));
        };
        let (size_cd, offset_cd) = (fields[4], fields[5]);
        // "concat": what stands before the .zip when it was put after another file
        let concat = location as i128 - size_cd as i128 - offset_cd as i128;
        let start_dir = offset_cd as i128 + concat;
        if start_dir < 0 {
            return Err(ZipError::Bad("Bad offset for central directory".into()));
        }
        file.seek(SeekFrom::Start(start_dir as u64)).map_err(os)?;
        let mut data = Vec::new();
        file.take(size_cd).read_to_end(&mut data).map_err(os)?;
        let mut infos = Vec::new();
        let mut at = 0usize;
        while (at as u64) < size_cd {
            if at + 46 > data.len() {
                return Err(ZipError::Bad("Truncated central directory".into()));
            }
            let c = &data[at..at + 46];
            if &c[..4] != b"PK\x01\x02" {
                return Err(ZipError::Bad("Bad magic number for central directory".into()));
            }
            let name_len = u16_at(c, 28) as usize;
            let extra_len = u16_at(c, 30) as usize;
            let comment_len = u16_at(c, 32) as usize;
            let flags = u16_at(c, 8);
            let take = |from: usize, len: usize| data[from.min(data.len())..(from + len).min(data.len())].to_vec();
            let raw_name = take(at + 46, name_len);
            let name = decode_name(&raw_name, flags & 0x800 != 0)?;
            let mut x = ZipInfo::new(&name, [1980, 1, 1, 0, 0, 0]).map_err(ZipError::Other)?;
            x.orig_filename = name.clone();
            x.extra = take(at + 46 + name_len, extra_len);
            x.comment = take(at + 46 + name_len + extra_len, comment_len);
            x.create_version = c[4];
            x.create_system = c[5];
            x.extract_version = c[6];
            x.reserved = c[7];
            x.flag_bits = flags;
            x.compress_type = u16_at(c, 10);
            let (t, d) = (u16_at(c, 12), u16_at(c, 14));
            x.crc = u32_at(c, 16);
            x.compress_size = u32_at(c, 20) as u64;
            x.file_size = u32_at(c, 24) as u64;
            x.internal_attr = u16_at(c, 36);
            x.external_attr = u32_at(c, 38);
            x.header_offset = u32_at(c, 42) as u64;
            if x.extract_version > 63 {
                return Err(ZipError::Other(format!(
                    "zip file version {:.1}",
                    x.extract_version as f64 / 10.0
                )));
            }
            x.date_time = [
                (d >> 9) + 1980,
                (d >> 5) & 0xF,
                d & 0x1F,
                t >> 11,
                (t >> 5) & 0x3F,
                (t & 0x1F) * 2,
            ];
            decode_extra(&mut x, crc32(&raw_name, 0))?;
            x.header_offset = (x.header_offset as i128 + concat) as u64;
            infos.push(x);
            at += 46 + name_len + extra_len + comment_len;
        }
        // each entry ends where the next one by place starts, the last where the directory starts (Python 3.12)
        let mut order: Vec<usize> = (0..infos.len()).collect();
        order.sort_by_key(|&i| std::cmp::Reverse(infos[i].header_offset));
        let mut end_offset = start_dir as u64;
        for i in order {
            infos[i].end_offset = Some(end_offset);
            end_offset = infos[i].header_offset;
        }
        Ok(infos)
    }

    /// The entry named `name` (the last one, when the name is there twice).
    pub fn getinfo(&self, name: &str) -> Option<&ZipInfo> {
        self.infos.iter().rev().find(|i| i.filename == name)
    }

    /// The data of an entry (`ZipFile.open(info).read(limit)`): the CRC is checked when the whole entry is
    /// read, as Python checks it at the end of the data.
    pub fn read(&mut self, info: &ZipInfo, limit: Option<usize>) -> Result<Vec<u8>, ZipError> {
        let mut out = Vec::new();
        self.stream(info, limit, &mut |piece| out.extend_from_slice(piece))?;
        Ok(out)
    }

    /// The data of an entry handed to `sink` piece by piece, as `read` reads it.
    pub fn stream(
        &mut self,
        info: &ZipInfo,
        limit: Option<usize>,
        sink: &mut dyn FnMut(&[u8]),
    ) -> Result<(), ZipError> {
        let mut member = self.open(info)?;
        match limit {
            // read(): _read1(MAX_N) until the end
            None => {
                while !member.eof {
                    sink(&member.read1(MAX_N)?);
                }
            }
            Some(n) => sink(&member.read(n)?),
        }
        Ok(())
    }

    /// `ZipFile.open(info)`: the local header checked, the data ready to be read.
    fn open<'a>(&'a mut self, info: &'a ZipInfo) -> Result<ExtFile<'a>, ZipError> {
        self.file.seek(SeekFrom::Start(info.header_offset)).map_err(os)?;
        let mut head = [0u8; 30];
        let got = read_full(&mut self.file, &mut head).map_err(os)?;
        if got != 30 {
            return Err(ZipError::Bad("Truncated file header".into()));
        }
        if &head[..4] != b"PK\x03\x04" {
            return Err(ZipError::Bad("Bad magic number for file header".into()));
        }
        let name_len = u16_at(&head, 26) as usize;
        let extra_len = u16_at(&head, 28) as usize;
        let mut raw_name = vec![0u8; name_len];
        let got = read_full(&mut self.file, &mut raw_name).map_err(os)?;
        raw_name.truncate(got);
        self.file.seek(SeekFrom::Current(extra_len as i64)).map_err(os)?;
        if info.flag_bits & 0x20 != 0 {
            return Err(ZipError::Other("compressed patched data (flag bit 5)".into()));
        }
        if info.flag_bits & 0x40 != 0 {
            return Err(ZipError::Other("strong encryption (flag bit 6)".into()));
        }
        let name = decode_name(&raw_name, u16_at(&head, 6) & 0x800 != 0)?;
        if name != info.orig_filename {
            return Err(ZipError::Bad(format!(
                "File name in directory {} and header {} differ.",
                repr(&info.orig_filename),
                bytes_repr(&raw_name)
            )));
        }
        let data_start = self.file.stream_position().map_err(os)?;
        // a size from the file can be near 2^64: past the end either way (Python's integers do not wrap)
        if info
            .end_offset
            .is_some_and(|end| data_start.checked_add(info.compress_size).is_none_or(|e| e > end))
        {
            return Err(ZipError::Bad(format!(
                "Overlapped entries: {} (possible zip bomb)",
                repr(&info.orig_filename)
            )));
        }
        if info.flag_bits & 0x1 != 0 {
            return Err(ZipError::Other(format!(
                "File {} is encrypted, password required for extraction",
                repr(&info.filename)
            )));
        }
        let inflate = match info.compress_type {
            STORED => None,
            DEFLATED => Some(Decompress::new()),
            // bzip2 and LZMA, which Python reads, are refused; any other method Python refuses with these words too
            _ => return Err(ZipError::Other("That compression method is not supported".into())),
        };
        Ok(ExtFile {
            file: &mut self.file,
            compress_left: info.compress_size,
            left: info.file_size,
            eof: false,
            crc: 0,
            expected_crc: info.crc,
            name: &info.filename,
            inflate,
            readbuffer: Vec::new(),
            offset: 0,
        })
    }

    /// What testzip() does with an entry: `while f.read(2 ** 20): pass`. An entry whose data is whole is read
    /// once with a fast inflater; anything else (damaged data, a wrong size or CRC-32, an error) is read again as
    /// Python reads it, so the outcome and its words are Python's.
    fn testread(&mut self, info: &ZipInfo) -> Result<(), ZipError> {
        let mut member = self.open(info)?;
        if member.whole_fast() {
            return Ok(());
        }
        let mut member = self.open(info)?;
        while !member.read(1 << 20)?.is_empty() {}
        Ok(())
    }

    /// `ZipFile.testzip()`: the name of the first entry whose data does not read back with its checksum.
    pub fn testzip(&mut self) -> Result<Option<String>, ZipError> {
        let infos = self.infos.clone();
        for info in &infos {
            let found = self.getinfo(&info.filename).cloned().unwrap_or_else(|| info.clone());
            match self.testread(&found) {
                Ok(_) => {}
                Err(ZipError::Bad(_)) => return Ok(Some(info.filename.clone())),
                Err(e) => return Err(e),
            }
        }
        Ok(None)
    }
}

/// zipfile's ZipExtFile.MIN_READ_SIZE and MAX_N.
const MIN_READ_SIZE: usize = 4096;
const MAX_N: usize = (1 << 31) - 1;

/// `ZipExtFile`: an entry's data read as zipfile reads it, from the start of its data: the compressed bytes taken
/// at least 4096 at a time, inflated as zlib inflates them, cut at the entry's size, the CRC-32 checked at the end.
struct ExtFile<'a> {
    file: &'a mut dyn Read,
    compress_left: u64,
    left: u64,
    eof: bool,
    crc: u32,
    expected_crc: u32,
    name: &'a str,
    inflate: Option<Decompress>,
    readbuffer: Vec<u8>,
    offset: usize,
}

impl ExtFile<'_> {
    /// Whether the entry's data is whole: all of its compressed bytes read, inflated to the end of the stream
    /// (flate2 on zlib-rs), exactly its size and its CRC-32. False is no verdict: the caller reads it again the
    /// exact way, which also meets any read error where Python's reading meets it.
    fn whole_fast(&mut self) -> bool {
        let mut input = vec![0u8; 1 << 20];
        let mut output = vec![0u8; 1 << 20];
        let mut inflater = self.inflate.is_some().then(|| flate2::Decompress::new(false));
        let mut hasher = crc32fast::Hasher::new();
        let (mut size, mut ended) = (0u64, false);
        while self.compress_left > 0 {
            let want = (input.len() as u64).min(self.compress_left) as usize;
            let Ok(got) = read_full(self.file, &mut input[..want]) else {
                return false;
            };
            if got == 0 {
                return false;
            }
            self.compress_left -= got as u64;
            let Some(inflater) = inflater.as_mut() else {
                hasher.update(&input[..got]);
                size += got as u64;
                if size > self.left {
                    return false;
                }
                continue;
            };
            let mut at = 0;
            while at < got && !ended {
                let (before_in, before_out) = (inflater.total_in(), inflater.total_out());
                let Ok(status) = inflater.decompress(&input[at..got], &mut output, flate2::FlushDecompress::None)
                else {
                    return false;
                };
                let used = (inflater.total_in() - before_in) as usize;
                let made = (inflater.total_out() - before_out) as usize;
                hasher.update(&output[..made]);
                size += made as u64;
                if size > self.left {
                    return false;
                }
                at += used;
                ended = status == flate2::Status::StreamEnd;
                if used == 0 && made == 0 && !ended {
                    return false;
                }
            }
            if ended && (at < got || self.compress_left > 0) {
                // bytes after the end of the stream: left to the exact reader
                return false;
            }
        }
        if let Some(inflater) = inflater.as_mut() {
            while !ended {
                let before_out = inflater.total_out();
                let Ok(status) = inflater.decompress(&[], &mut output, flate2::FlushDecompress::Finish) else {
                    return false;
                };
                let made = (inflater.total_out() - before_out) as usize;
                hasher.update(&output[..made]);
                size += made as u64;
                if size > self.left {
                    return false;
                }
                ended = status == flate2::Status::StreamEnd;
                if made == 0 && !ended {
                    return false;
                }
            }
        }
        size == self.left && hasher.finalize() == self.expected_crc
    }

    /// `_read2(n)`: at least MIN_READ_SIZE bytes of the compressed data, EOFError when the file ends first.
    fn read2(&mut self, n: usize) -> Result<Vec<u8>, ZipError> {
        if self.compress_left == 0 {
            return Ok(Vec::new());
        }
        let n = (n.max(MIN_READ_SIZE) as u64).min(self.compress_left) as usize;
        let mut data = vec![0u8; n];
        let got = read_full(self.file, &mut data).map_err(os)?;
        data.truncate(got);
        self.compress_left -= got as u64;
        if got == 0 {
            return Err(ZipError::Eof);
        }
        Ok(data)
    }

    /// `_read1(n)`: one read of the compressed data, inflated.
    fn read1(&mut self, n: usize) -> Result<Vec<u8>, ZipError> {
        if self.eof || n == 0 {
            return Ok(Vec::new());
        }
        let mut data = if self.inflate.is_some() {
            let mut data = self
                .inflate
                .as_ref()
                .map(|d| d.unconsumed_tail.clone())
                .unwrap_or_default();
            if n > data.len() {
                let more = self.read2(n - data.len())?;
                data.extend(more);
            }
            let Some(inflate) = self.inflate.as_mut() else {
                return Ok(Vec::new());
            };
            let mut out = inflate
                .decompress(&data, n.max(MIN_READ_SIZE))
                .map_err(|e| ZipError::Zlib(e.0))?;
            self.eof = inflate.eof || (self.compress_left == 0 && inflate.unconsumed_tail.is_empty());
            if self.eof {
                out.extend(inflate.flush());
            }
            out
        } else {
            let data = self.read2(n)?;
            self.eof = self.compress_left == 0;
            data
        };
        data.truncate(usize::try_from(self.left).unwrap_or(usize::MAX).min(data.len()));
        self.left -= data.len() as u64;
        if self.left == 0 {
            self.eof = true;
        }
        self.crc = crc32(&data, self.crc);
        if self.eof && self.crc != self.expected_crc {
            return Err(ZipError::Bad(format!("Bad CRC-32 for file {}", repr(self.name))));
        }
        Ok(data)
    }

    /// `read(n)`.
    fn read(&mut self, n: usize) -> Result<Vec<u8>, ZipError> {
        let end = n + self.offset;
        if end < self.readbuffer.len() {
            let out = self.readbuffer[self.offset..end].to_vec();
            self.offset = end;
            return Ok(out);
        }
        let mut n = end - self.readbuffer.len();
        let mut out = self.readbuffer[self.offset..].to_vec();
        self.readbuffer.clear();
        self.offset = 0;
        while n > 0 && !self.eof {
            let data = self.read1(n)?;
            if n < data.len() {
                out.extend_from_slice(&data[..n]);
                self.readbuffer = data;
                self.offset = n;
                break;
            }
            n -= data.len();
            out.extend(data);
        }
        Ok(out)
    }
}

/// Python's zip64 and Unicode path fields of an entry read.
fn decode_extra(x: &mut ZipInfo, name_crc: u32) -> Result<(), ZipError> {
    let extra = x.extra.clone();
    let mut at = 0;
    while at + 4 <= extra.len() {
        let tp = u16_at(&extra, at);
        let ln = u16_at(&extra, at + 2) as usize;
        if at + 4 + ln > extra.len() {
            return Err(ZipError::Bad(format!("Corrupt extra field {tp:04x} (size={ln})")));
        }
        let data = &extra[at + 4..at + 4 + ln];
        if tp == 0x0001 {
            let mut fields = data
                .chunks_exact(8)
                .map(|c| u64::from_le_bytes(c.try_into().unwrap_or_default()));
            for (field, value) in [(0, x.file_size), (1, x.compress_size), (2, x.header_offset)] {
                if value == 0xffff_ffff {
                    let Some(v) = fields.next() else {
                        let name = ["File size", "Compress size", "Header offset"][field];
                        return Err(ZipError::Bad(format!("Corrupt zip64 extra field. {name} not found.")));
                    };
                    match field {
                        0 => x.file_size = v,
                        1 => x.compress_size = v,
                        _ => x.header_offset = v,
                    }
                }
            }
        } else if tp == 0x7075 {
            if data.len() < 5 {
                return Err(ZipError::Bad("Corrupt unicode path extra field (0x7075)".into()));
            }
            if data[0] == 1 && u32_at(data, 1) == name_crc {
                let name = crate::python::decode(&data[5..]).map_err(|_| {
                    ZipError::Bad("Corrupt unicode path extra field (0x7075): invalid utf-8 bytes".into())
                })?;
                if !name.is_empty() {
                    x.filename = sanitize(&name);
                }
            }
        }
        at += 4 + ln;
    }
    Ok(())
}

/// Python's `_sanitize_filename`: no NUL and what follows, `/` for the system's separator.
fn sanitize(name: &str) -> String {
    let name = name.split('\0').next().unwrap_or("");
    if cfg!(windows) {
        name.replace('\\', "/")
    } else {
        name.to_string()
    }
}

/// Python's repr of bytes: `b'...'`.
pub fn bytes_repr(data: &[u8]) -> String {
    let quote = if data.contains(&b'\'') && !data.contains(&b'"') {
        '"'
    } else {
        '\''
    };
    let mut out = format!("b{quote}");
    for &b in data {
        match b {
            b'\\' => out.push_str("\\\\"),
            b'\n' => out.push_str("\\n"),
            b'\r' => out.push_str("\\r"),
            b'\t' => out.push_str("\\t"),
            b if b as char == quote => {
                out.push('\\');
                out.push(quote);
            }
            0x20..=0x7e => out.push(b as char),
            _ => out.push_str(&format!("\\x{b:02x}")),
        }
    }
    out.push(quote);
    out
}
