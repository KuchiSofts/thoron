// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! tar archives, read and written as Python's tarfile module did for the tools these programs replace: the
//! same headers byte for byte (pax and GNU formats, Python's defaults for every field it was not given, the
//! archive padded to whole records of 10240 bytes) and the same reading of ustar, pax and GNU long names.

use std::io::{self, Write};

pub const BLOCK: usize = 512;
const RECORD: u64 = 20 * 512;

pub const REGULAR: u8 = b'0';
pub const OLD_REGULAR: u8 = 0;
pub const HARD_LINK: u8 = b'1';
pub const SYMLINK: u8 = b'2';
pub const DIRECTORY: u8 = b'5';
const CONTIGUOUS: u8 = b'7';
const GNU_SPARSE: u8 = b'S';
const GNU_LONGNAME: u8 = b'L';
const GNU_LONGLINK: u8 = b'K';
const PAX_LOCAL: u8 = b'x';
const PAX_GLOBAL: u8 = b'g';
const SOLARIS_PAX: u8 = b'X';
const POSIX_MAGIC: &[u8; 8] = b"ustar\x0000";
const GNU_MAGIC: &[u8; 8] = b"ustar  \x00";

/// One member of an archive (Python's TarInfo).
#[derive(Clone, Debug)]
pub struct Member {
    pub name: String,
    pub mode: i64,
    pub uid: i64,
    pub gid: i64,
    pub size: i64,
    pub mtime: i64,
    pub kind: u8,
    pub linkname: String,
    pub uname: String,
    pub gname: String,
    pub devmajor: i64,
    pub devminor: i64,
    /// Where its data starts in the archive.
    pub data_at: usize,
}

impl Member {
    /// A member as `tarfile.TarInfo(name)` makes it: a regular file of mode 0644, every other field empty.
    pub fn new(name: &str) -> Member {
        Member {
            name: name.to_string(),
            mode: 0o644,
            uid: 0,
            gid: 0,
            size: 0,
            mtime: 0,
            kind: REGULAR,
            linkname: String::new(),
            uname: String::new(),
            gname: String::new(),
            devmajor: 0,
            devminor: 0,
            data_at: 0,
        }
    }

    pub fn isfile(&self) -> bool {
        matches!(self.kind, REGULAR | OLD_REGULAR | CONTIGUOUS | GNU_SPARSE)
    }

    pub fn isdir(&self) -> bool {
        self.kind == DIRECTORY
    }

    pub fn issym(&self) -> bool {
        self.kind == SYMLINK
    }
}

fn supported(kind: u8) -> bool {
    matches!(
        kind,
        REGULAR
            | OLD_REGULAR
            | HARD_LINK
            | SYMLINK
            | b'3'
            | b'4'
            | DIRECTORY
            | b'6'
            | CONTIGUOUS
            | GNU_LONGNAME
            | GNU_LONGLINK
            | GNU_SPARSE
            | PAX_LOCAL
            | PAX_GLOBAL
            | SOLARIS_PAX
    )
}

// ----- reading -----------------------------------------------------------------------------------------------

/// A header that cannot be read (Python's HeaderError and its kinds).
enum Header {
    Empty,
    Truncated,
    EndOfFile,
    Invalid(&'static str),
}

impl Header {
    fn text(&self) -> &'static str {
        match self {
            Header::Empty => "empty header",
            Header::Truncated => "truncated header",
            Header::EndOfFile => "end of file header",
            Header::Invalid(text) => text,
        }
    }
}

/// A NUL-ended text field.
fn nts(field: &[u8]) -> String {
    let end = field.iter().position(|b| *b == 0).unwrap_or(field.len());
    String::from_utf8_lossy(&field[..end]).into_owned()
}

/// A number field: octal digits, or base-256 when its first byte says so.
fn nti(field: &[u8]) -> Result<i64, Header> {
    if field[0] == 0o200 || field[0] == 0o377 {
        let mut n: i128 = 0;
        for b in &field[1..] {
            n = (n << 8) + *b as i128;
        }
        if field[0] == 0o377 {
            n -= 1i128 << (8 * (field.len() - 1));
        }
        return Ok(n.clamp(i64::MIN as i128, i64::MAX as i128) as i64);
    }
    let end = field.iter().position(|b| *b == 0).unwrap_or(field.len());
    let text = std::str::from_utf8(&field[..end]).map_err(|_| Header::Invalid("invalid header"))?;
    let text = text.trim_matches(|c: char| c.is_whitespace());
    if text.is_empty() {
        return Ok(0);
    }
    let (negative, digits) = match text.as_bytes()[0] {
        b'-' => (true, &text[1..]),
        b'+' => (false, &text[1..]),
        _ => (false, text),
    };
    let digits = digits
        .strip_prefix("0o")
        .or_else(|| digits.strip_prefix("0O"))
        .unwrap_or(digits);
    let clean: String = digits.chars().filter(|c| *c != '_').collect();
    if clean.is_empty() || digits.starts_with('_') || digits.ends_with('_') || digits.contains("__") {
        return Err(Header::Invalid("invalid header"));
    }
    let n = i64::from_str_radix(&clean, 8).map_err(|_| Header::Invalid("invalid header"))?;
    Ok(if negative { -n } else { n })
}

fn checksums(block: &[u8]) -> (i64, i64) {
    let mut unsigned: i64 = 256;
    let mut signed: i64 = 256;
    for (i, b) in block.iter().enumerate() {
        if (148..156).contains(&i) {
            continue;
        }
        unsigned += *b as i64;
        signed += *b as i8 as i64;
    }
    (unsigned, signed)
}

fn from_block(block: &[u8]) -> Result<Member, Header> {
    if block.is_empty() {
        return Err(Header::Empty);
    }
    if block.len() != BLOCK {
        return Err(Header::Truncated);
    }
    if block.iter().all(|b| *b == 0) {
        return Err(Header::EndOfFile);
    }
    let checksum = nti(&block[148..156])?;
    let (unsigned, signed) = checksums(block);
    if checksum != unsigned && checksum != signed {
        return Err(Header::Invalid("bad checksum"));
    }
    let mut member = Member {
        name: nts(&block[0..100]),
        mode: nti(&block[100..108])?,
        uid: nti(&block[108..116])?,
        gid: nti(&block[116..124])?,
        size: nti(&block[124..136])?,
        mtime: nti(&block[136..148])?,
        kind: block[156],
        linkname: nts(&block[157..257]),
        uname: nts(&block[265..297]),
        gname: nts(&block[297..329]),
        devmajor: nti(&block[329..337])?,
        devminor: nti(&block[337..345])?,
        data_at: 0,
    };
    let prefix = nts(&block[345..500]);
    if member.kind == OLD_REGULAR && member.name.ends_with('/') {
        member.kind = DIRECTORY;
    }
    if member.kind == GNU_SPARSE {
        // the old GNU sparse structures: read as Python reads them, their numbers must be numbers
        let mut at = 386;
        for _ in 0..4 {
            if nti(&block[at..at + 12]).is_err() || nti(&block[at + 12..at + 24]).is_err() {
                break;
            }
            at += 24;
        }
        nti(&block[483..495])?;
    }
    if member.isdir() {
        member.name = member.name.trim_end_matches('/').to_string();
    }
    if !prefix.is_empty() && !matches!(member.kind, GNU_LONGNAME | GNU_LONGLINK | GNU_SPARSE) {
        member.name = format!("{prefix}/{}", member.name);
    }
    Ok(member)
}

fn blocks(size: i64) -> usize {
    let size = size.max(0) as usize;
    size.div_ceil(BLOCK) * BLOCK
}

fn pax_records(data: &[u8]) -> Result<Vec<(String, String)>, Header> {
    let mut out = Vec::new();
    let mut at = 0;
    while at < data.len() && data[at] != 0 {
        let space = data[at..]
            .iter()
            .position(|b| *b == b' ')
            .ok_or(Header::Invalid("invalid header"))?;
        let length: usize = std::str::from_utf8(&data[at..at + space])
            .ok()
            .and_then(|t| t.parse().ok())
            .ok_or(Header::Invalid("invalid header"))?;
        if length < space + 2 || at + length > data.len() {
            return Err(Header::Invalid("invalid header"));
        }
        let record = &data[at + space + 1..at + length - 1];
        let equals = record
            .iter()
            .position(|b| *b == b'=')
            .ok_or(Header::Invalid("invalid header"))?;
        out.push((
            String::from_utf8_lossy(&record[..equals]).into_owned(),
            String::from_utf8_lossy(&record[equals + 1..]).into_owned(),
        ));
        at += length;
    }
    Ok(out)
}

fn pax_number(value: &str) -> i64 {
    let value = value.trim();
    value
        .parse::<i64>()
        .ok()
        .or_else(|| value.parse::<f64>().ok().map(|f| f as i64))
        .unwrap_or(0)
}

fn apply_pax(member: &mut Member, headers: &[(String, String)]) {
    for (key, value) in headers {
        match key.as_str() {
            "GNU.sparse.name" | "path" => member.name = value.trim_end_matches('/').to_string(),
            "GNU.sparse.size" | "GNU.sparse.realsize" | "size" => member.size = pax_number(value),
            "linkpath" => member.linkname = value.clone(),
            "mtime" => member.mtime = pax_number(value),
            "uid" => member.uid = pax_number(value),
            "gid" => member.gid = pax_number(value),
            "uname" => member.uname = value.clone(),
            "gname" => member.gname = value.clone(),
            _ => {}
        }
    }
}

/// The members of an archive held in memory, in order, as `for item in tarfile.open(...)` gives them; the
/// error is Python's ReadError text.
pub fn read(data: &[u8]) -> Result<Vec<Member>, String> {
    let mut members = Vec::new();
    let mut global: Vec<(String, String)> = Vec::new();
    let mut offset = 0usize;
    loop {
        if offset > data.len() {
            return Err("unexpected end of data".into());
        }
        let start = offset;
        match read_one(data, &mut offset, &mut global) {
            Ok(member) => members.push(member),
            Err((header, subsequent)) => {
                if subsequent {
                    return Err(header.text().into());
                }
                match header {
                    Header::Empty if start == 0 => return Err("empty file".into()),
                    _ if start == 0 => return Err(header.text().into()),
                    _ => return Ok(members),
                }
            }
        }
    }
}

fn block_at(data: &[u8], at: usize) -> &[u8] {
    &data[at.min(data.len())..(at + BLOCK).min(data.len())]
}

/// One member from `offset` on, with the pax and GNU headers before it applied; the error says whether it came
/// from a header after such a header (Python's SubsequentHeaderError, never quiet).
fn read_one(data: &[u8], offset: &mut usize, global: &mut Vec<(String, String)>) -> Result<Member, (Header, bool)> {
    let mut member = from_block(block_at(data, *offset)).map_err(|h| (h, false))?;
    *offset += BLOCK;
    let mut subsequent = false;
    let mut local: Option<Vec<(String, String)>> = None;
    loop {
        match member.kind {
            GNU_LONGNAME | GNU_LONGLINK => {
                let end = (*offset + blocks(member.size)).min(data.len());
                let text = nts(&data[(*offset).min(data.len())..end]);
                *offset += blocks(member.size);
                let kind = member.kind;
                let mut next = from_block(block_at(data, *offset)).map_err(|h| (h, true))?;
                *offset += BLOCK;
                if kind == GNU_LONGNAME {
                    next.name = text;
                } else {
                    next.linkname = text;
                }
                if next.isdir() {
                    next.name = next.name.strip_suffix('/').unwrap_or(&next.name).to_string();
                }
                member = next;
                subsequent = true;
            }
            PAX_LOCAL | PAX_GLOBAL | SOLARIS_PAX => {
                let end = (*offset + member.size.max(0) as usize).min(data.len());
                let records = pax_records(&data[(*offset).min(data.len())..end]).map_err(|h| (h, subsequent))?;
                *offset += blocks(member.size);
                if member.kind == PAX_GLOBAL {
                    global.extend(records);
                } else {
                    let mut headers = global.clone();
                    headers.extend(records);
                    local = Some(headers);
                }
                let mut next = from_block(block_at(data, *offset)).map_err(|h| (h, true))?;
                *offset += BLOCK;
                if let Some(headers) = &local {
                    apply_pax(&mut next, headers);
                }
                member = next;
                subsequent = true;
            }
            _ => break,
        }
    }
    let _ = subsequent;
    member.data_at = *offset;
    if member.isfile() || !supported(member.kind) {
        *offset += blocks(member.size);
    }
    if local.is_none() && !global.is_empty() {
        apply_pax(&mut member, global);
    }
    if member.isdir() {
        member.name = member.name.trim_end_matches('/').to_string();
    }
    Ok(member)
}

/// The data of a regular file member (what `extractfile(member).read()` gives).
pub fn data<'a>(archive: &'a [u8], member: &Member) -> Result<&'a [u8], String> {
    let end = member.data_at + member.size.max(0) as usize;
    if end > archive.len() {
        return Err("unexpected end of data".into());
    }
    Ok(&archive[member.data_at..end])
}

// ----- writing -----------------------------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Format {
    /// POSIX.1-2001 (Python's PAX_FORMAT, its default): ustar headers, a pax header before one that does not fit.
    Pax,
    /// GNU (Python's GNU_FORMAT): long names in ././@LongLink members, big numbers in base 256.
    Gnu,
    Ustar,
}

fn octal(n: i64, digits: usize, format: Format) -> io::Result<Vec<u8>> {
    let limit = 8i128.pow(digits as u32 - 1);
    let wide = n as i128;
    if (0..limit).contains(&wide) {
        let mut out = format!("{:0width$o}", n, width = digits - 1).into_bytes();
        out.push(0);
        return Ok(out);
    }
    let big = 256i128.pow(digits as u32 - 1);
    if format == Format::Gnu && (-big..big).contains(&wide) {
        let mut value = if wide >= 0 {
            wide
        } else {
            256i128.pow(digits as u32) + wide
        };
        let mut out = vec![if wide >= 0 { 0o200u8 } else { 0o377u8 }];
        let mut tail = Vec::new();
        for _ in 0..digits - 1 {
            tail.push((value & 0xff) as u8);
            value >>= 8;
        }
        tail.reverse();
        out.extend(tail);
        return Ok(out);
    }
    Err(io::Error::other("overflow in number field"))
}

fn field(text: &[u8], length: usize) -> Vec<u8> {
    let mut out = text[..text.len().min(length)].to_vec();
    out.resize(length, 0);
    out
}

fn ascii_replace(text: &str) -> Vec<u8> {
    text.chars()
        .map(|c| if c.is_ascii() { c as u8 } else { b'?' })
        .collect()
}

struct Info<'a> {
    name: Vec<u8>,
    mode: i64,
    uid: i64,
    gid: i64,
    size: i64,
    mtime: i64,
    kind: u8,
    linkname: Vec<u8>,
    magic: &'a [u8; 8],
    uname: Vec<u8>,
    gname: Vec<u8>,
    devmajor: i64,
    devminor: i64,
}

fn header_block(info: &Info, format: Format) -> io::Result<Vec<u8>> {
    let device = matches!(info.kind, b'3' | b'4');
    let (major, minor) = if device {
        (octal(info.devmajor, 8, format)?, octal(info.devminor, 8, format)?)
    } else {
        (vec![0; 8], vec![0; 8])
    };
    let mut block = Vec::with_capacity(BLOCK);
    block.extend(field(&info.name, 100));
    block.extend(octal(info.mode & 0o7777, 8, format)?);
    block.extend(octal(info.uid, 8, format)?);
    block.extend(octal(info.gid, 8, format)?);
    block.extend(octal(info.size, 12, format)?);
    block.extend(octal(info.mtime, 12, format)?);
    block.extend(b"        ");
    block.push(info.kind);
    block.extend(field(&info.linkname, 100));
    block.extend(info.magic);
    block.extend(field(&info.uname, 32));
    block.extend(field(&info.gname, 32));
    block.extend(major);
    block.extend(minor);
    block.extend(field(b"", 155));
    block.resize(BLOCK, 0);
    let sum: i64 =
        256 + block[..148].iter().map(|b| *b as i64).sum::<i64>() + block[156..].iter().map(|b| *b as i64).sum::<i64>();
    let text = format!("{sum:06o}\0");
    block[148..148 + text.len()].copy_from_slice(text.as_bytes());
    Ok(block)
}

fn payload(data: &[u8]) -> Vec<u8> {
    let mut out = data.to_vec();
    out.resize(data.len().div_ceil(BLOCK) * BLOCK, 0);
    out
}

fn pseudo(name: &str, kind: u8, size: usize, magic: &'static [u8; 8]) -> Info<'static> {
    Info {
        name: name.as_bytes().to_vec(),
        mode: 0,
        uid: 0,
        gid: 0,
        size: size as i64,
        mtime: 0,
        kind,
        linkname: Vec::new(),
        magic,
        uname: Vec::new(),
        gname: Vec::new(),
        devmajor: 0,
        devminor: 0,
    }
}

/// The header blocks of a member as `TarInfo.tobuf(format)` writes them.
pub fn header(member: &Member, format: Format) -> io::Result<Vec<u8>> {
    let mut name = member.name.clone();
    if member.kind == DIRECTORY && !name.ends_with('/') {
        name.push('/');
    }
    match format {
        Format::Gnu => {
            let mut out = Vec::new();
            let link = member.linkname.as_bytes();
            if link.len() > 100 {
                let mut text = link.to_vec();
                text.push(0);
                out.extend(header_block(
                    &pseudo("././@LongLink", GNU_LONGLINK, text.len(), GNU_MAGIC),
                    Format::Ustar,
                )?);
                out.extend(payload(&text));
            }
            if name.len() > 100 {
                let mut text = name.as_bytes().to_vec();
                text.push(0);
                out.extend(header_block(
                    &pseudo("././@LongLink", GNU_LONGNAME, text.len(), GNU_MAGIC),
                    Format::Ustar,
                )?);
                out.extend(payload(&text));
            }
            out.extend(header_block(
                &Info {
                    name: name.as_bytes().to_vec(),
                    mode: member.mode,
                    uid: member.uid,
                    gid: member.gid,
                    size: member.size,
                    mtime: member.mtime,
                    kind: member.kind,
                    linkname: link.to_vec(),
                    magic: GNU_MAGIC,
                    uname: member.uname.as_bytes().to_vec(),
                    gname: member.gname.as_bytes().to_vec(),
                    devmajor: member.devmajor,
                    devminor: member.devminor,
                },
                Format::Gnu,
            )?);
            Ok(out)
        }
        Format::Pax | Format::Ustar => {
            let mut records: Vec<(&str, String)> = Vec::new();
            for (key, text, length) in [
                ("path", &name, 100),
                ("linkpath", &member.linkname, 100),
                ("uname", &member.uname, 32),
                ("gname", &member.gname, 32),
            ] {
                if !text.is_ascii() || text.chars().count() > length {
                    records.push((key, text.clone()));
                }
            }
            let mut numbers = [member.uid, member.gid, member.size, member.mtime];
            for (at, (key, digits)) in [("uid", 8u32), ("gid", 8), ("size", 12), ("mtime", 12)]
                .iter()
                .enumerate()
            {
                if !(0..8i64.pow(digits - 1)).contains(&numbers[at]) {
                    records.push((key, numbers[at].to_string()));
                    numbers[at] = 0;
                }
            }
            let mut out = Vec::new();
            if !records.is_empty() {
                let mut body = Vec::new();
                for (key, value) in &records {
                    let length = key.len() + value.len() + 3;
                    // the record's length counts its own digits
                    let mut p = 0;
                    loop {
                        let n = length + p.to_string().len();
                        if n == p {
                            break;
                        }
                        p = n;
                    }
                    body.extend(format!("{p} {key}={value}\n").into_bytes());
                }
                out.extend(header_block(
                    &pseudo("././@PaxHeader", PAX_LOCAL, body.len(), POSIX_MAGIC),
                    Format::Ustar,
                )?);
                out.extend(payload(&body));
            }
            out.extend(header_block(
                &Info {
                    name: ascii_replace(&name),
                    mode: member.mode,
                    uid: numbers[0],
                    gid: numbers[1],
                    size: numbers[2],
                    mtime: numbers[3],
                    kind: member.kind,
                    linkname: ascii_replace(&member.linkname),
                    magic: POSIX_MAGIC,
                    uname: ascii_replace(&member.uname),
                    gname: ascii_replace(&member.gname),
                    devmajor: member.devmajor,
                    devminor: member.devminor,
                },
                Format::Ustar,
            )?);
            Ok(out)
        }
    }
}

/// An archive being written (Python's `tarfile.open(mode="w")`), into any writer.
pub struct Writer<W: Write> {
    out: W,
    format: Format,
    offset: u64,
}

impl<W: Write> Writer<W> {
    pub fn new(out: W, format: Format) -> Writer<W> {
        Writer { out, format, offset: 0 }
    }

    /// `addfile(member, data)`: the header, then the data padded to whole blocks.
    pub fn add(&mut self, member: &Member, data: Option<&[u8]>) -> io::Result<()> {
        let head = header(member, self.format)?;
        self.out.write_all(&head)?;
        self.offset += head.len() as u64;
        if let Some(data) = data {
            let size = member.size.max(0) as usize;
            let body = &data[..size.min(data.len())];
            if body.len() < size {
                return Err(io::Error::other("unexpected end of data"));
            }
            self.out.write_all(body)?;
            let pad = (BLOCK - size % BLOCK) % BLOCK;
            self.out.write_all(&vec![0; pad])?;
            self.offset += (size + pad) as u64;
        }
        Ok(())
    }

    /// The two empty blocks that end an archive and the padding to a whole record; the writer is given back.
    pub fn finish(mut self) -> io::Result<W> {
        self.out.write_all(&[0; 2 * BLOCK])?;
        self.offset += 2 * BLOCK as u64;
        let rest = self.offset % RECORD;
        if rest > 0 {
            self.out.write_all(&vec![0; (RECORD - rest) as usize])?;
        }
        Ok(self.out)
    }
}
