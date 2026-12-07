// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! tar archives, read and written as Python's `tarfile` (3.12) reads and writes them: the portable `.tar.xz` of
//! Linux releases (pax format), the `control.tar` of a `.deb` (GNU format), the `data.tar` that dpkg-deb wrote.
//!
//! Writing gives the bytes `tarfile` gives for the same members in the same format (ustar, GNU or pax): the same
//! headers (Python's choices of octal fields, base-256 numbers, `././@LongLink` and `././@PaxHeader` members,
//! pax records only where the ustar fields cannot hold a value), the data padded to 512 bytes, and the end of
//! two empty blocks padded to a record of 10240 bytes.
//!
//! Reading follows `TarFile.next()`: ustar, GNU (long names and links) and pax (extended and global headers)
//! members, Python's names (a folder's name without its last `/`, the ustar prefix joined), the data after a
//! member only for regular files and unknown types. A damaged first header is an error; one later ends the
//! archive, as in Python. GNU sparse files are refused (no archive of Thoron's has them).

use std::fmt;
use std::io::{self, Read, Write};

pub const BLOCK: usize = 512;
pub const RECORD: usize = BLOCK * 20;

/// Member types (a header's type flag).
pub const REGULAR: u8 = b'0';
/// A regular file of old archives (a NUL type flag).
pub const REGULAR_OLD: u8 = 0;
pub const HARD_LINK: u8 = b'1';
pub const SYMLINK: u8 = b'2';
pub const CHAR_DEVICE: u8 = b'3';
pub const BLOCK_DEVICE: u8 = b'4';
pub const DIRECTORY: u8 = b'5';
pub const FIFO: u8 = b'6';
pub const CONTIGUOUS: u8 = b'7';
const GNU_LONG_NAME: u8 = b'L';
const GNU_LONG_LINK: u8 = b'K';
const GNU_SPARSE: u8 = b'S';
const PAX_EXTENDED: u8 = b'x';
const PAX_GLOBAL: u8 = b'g';
const SOLARIS_EXTENDED: u8 = b'X';

const SUPPORTED: [u8; 12] = [
    REGULAR,
    REGULAR_OLD,
    HARD_LINK,
    SYMLINK,
    DIRECTORY,
    FIFO,
    CONTIGUOUS,
    CHAR_DEVICE,
    BLOCK_DEVICE,
    GNU_LONG_NAME,
    GNU_LONG_LINK,
    GNU_SPARSE,
];

const POSIX_MAGIC: &[u8; 8] = b"ustar\x0000";
const GNU_MAGIC: &[u8; 8] = b"ustar  \x00";

/// The formats `tarfile` writes (its USTAR_FORMAT, GNU_FORMAT and PAX_FORMAT).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Ustar,
    Gnu,
    Pax,
}

/// A member's header: what Python's `TarInfo` holds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Header {
    pub name: String,
    pub mode: u32,
    pub uid: u64,
    pub gid: u64,
    pub size: u64,
    /// Seconds since 1970 (a pax time with a fraction is cut to the second, as `int(info.mtime)`).
    pub mtime: i64,
    /// The type flag: REGULAR, DIRECTORY, SYMLINK...
    pub kind: u8,
    pub linkname: String,
    pub uname: String,
    pub gname: String,
    pub devmajor: u32,
    pub devminor: u32,
    /// The pax records that came with the member, in their order (`TarInfo.pax_headers`). Written in the pax
    /// format they go first and win over the fields, as in Python: clear them when changing what they name.
    pub pax: Vec<(String, String)>,
}

impl Header {
    /// A regular file's header with `TarInfo(name)`'s values: mode 0o644, everything else zero or empty.
    pub fn new(name: &str) -> Header {
        Header {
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
            pax: Vec::new(),
        }
    }

    /// A regular file (`isfile()`): the ustar and old types, contiguous and sparse files.
    pub fn is_file(&self) -> bool {
        matches!(self.kind, REGULAR | REGULAR_OLD | CONTIGUOUS | GNU_SPARSE)
    }

    pub fn is_dir(&self) -> bool {
        self.kind == DIRECTORY
    }

    pub fn is_symlink(&self) -> bool {
        self.kind == SYMLINK
    }

    pub fn is_hard_link(&self) -> bool {
        self.kind == HARD_LINK
    }

    /// A character or block device, or a FIFO (`isdev()`).
    pub fn is_device(&self) -> bool {
        matches!(self.kind, CHAR_DEVICE | BLOCK_DEVICE | FIFO)
    }

    /// The value of the pax record `key`.
    pub fn pax_value(&self, key: &str) -> Option<&str> {
        self.pax.iter().find(|(k, _)| k == key).map(|(_, v)| v.as_str())
    }
}

/// Why an archive could not be read: `tarfile.ReadError` and its message, or the input's own error.
#[derive(Debug)]
pub enum Error {
    Read(String),
    Io(io::Error),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Error::Read(message) => f.write_str(message),
            Error::Io(error) => error.fmt(f),
        }
    }
}

impl std::error::Error for Error {}

impl From<io::Error> for Error {
    fn from(error: io::Error) -> Error {
        Error::Io(error)
    }
}

impl From<Error> for io::Error {
    fn from(error: Error) -> io::Error {
        match error {
            Error::Io(error) => error,
            Error::Read(message) => io::Error::new(io::ErrorKind::InvalidData, message),
        }
    }
}

// --- writing -------------------------------------------------------------------------------------------------

fn refused(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, message)
}

/// `stn`: `text` cut or filled with NULs to `length` bytes.
fn put_text(out: &mut Vec<u8>, text: &[u8], length: usize) {
    let take = text.len().min(length);
    out.extend_from_slice(&text[..take]);
    out.resize(out.len() + length - take, 0);
}

/// `itn`: a number field of `digits` bytes: octal and a NUL, or base-256 in the GNU format when octal cannot
/// hold it.
fn put_number(out: &mut Vec<u8>, value: i128, digits: u32, format: Format) -> io::Result<()> {
    if (0..8i128.pow(digits - 1)).contains(&value) {
        out.extend_from_slice(format!("{value:0width$o}", width = digits as usize - 1).as_bytes());
        out.push(0);
    } else if format == Format::Gnu && (-(256i128.pow(digits - 1))..256i128.pow(digits - 1)).contains(&value) {
        let (marker, mut n) = if value >= 0 {
            (0o200u8, value)
        } else {
            (0o377u8, 256i128.pow(digits) + value)
        };
        let mut bytes = vec![0u8; digits as usize - 1];
        for byte in bytes.iter_mut().rev() {
            *byte = (n & 0xff) as u8;
            n >>= 8;
        }
        out.push(marker);
        out.extend_from_slice(&bytes);
    } else {
        return Err(refused("overflow in number field"));
    }
    Ok(())
}

/// The fields of `_create_header`, in the encoding it was given (UTF-8, or ASCII with `?` for the pax format's
/// ustar header).
struct Fields<'a> {
    name: &'a [u8],
    mode: u32,
    uid: i128,
    gid: i128,
    size: i128,
    mtime: i128,
    kind: u8,
    linkname: &'a [u8],
    magic: &'a [u8; 8],
    uname: &'a [u8],
    gname: &'a [u8],
    devmajor: u32,
    devminor: u32,
    prefix: &'a [u8],
}

impl<'a> Fields<'a> {
    /// A header of a special member (`././@LongLink`, `././@PaxHeader`): only a name, a type and a size.
    fn special(name: &'a [u8], kind: u8, size: usize, magic: &'a [u8; 8]) -> Fields<'a> {
        Fields {
            name,
            mode: 0,
            uid: 0,
            gid: 0,
            size: size as i128,
            mtime: 0,
            kind,
            linkname: b"",
            magic,
            uname: b"",
            gname: b"",
            devmajor: 0,
            devminor: 0,
            prefix: b"",
        }
    }

    fn block(&self, format: Format) -> io::Result<Vec<u8>> {
        let mut out = Vec::with_capacity(BLOCK);
        put_text(&mut out, self.name, 100);
        put_number(&mut out, i128::from(self.mode & 0o7777), 8, format)?;
        put_number(&mut out, self.uid, 8, format)?;
        put_number(&mut out, self.gid, 8, format)?;
        put_number(&mut out, self.size, 12, format)?;
        put_number(&mut out, self.mtime, 12, format)?;
        out.extend_from_slice(b"        ");
        out.push(self.kind);
        put_text(&mut out, self.linkname, 100);
        out.extend_from_slice(self.magic);
        put_text(&mut out, self.uname, 32);
        put_text(&mut out, self.gname, 32);
        if matches!(self.kind, CHAR_DEVICE | BLOCK_DEVICE) {
            put_number(&mut out, i128::from(self.devmajor), 8, format)?;
            put_number(&mut out, i128::from(self.devminor), 8, format)?;
        } else {
            out.extend_from_slice(&[0; 16]);
        }
        put_text(&mut out, self.prefix, 155);
        out.resize(BLOCK, 0);
        let sum: u32 = out.iter().map(|&byte| u32::from(byte)).sum();
        out[148..155].copy_from_slice(format!("{sum:06o}\0").as_bytes());
        Ok(out)
    }
}

/// `payload` and NULs up to the next 512-byte border.
fn padded(mut payload: Vec<u8>) -> Vec<u8> {
    payload.resize(payload.len().div_ceil(BLOCK) * BLOCK, 0);
    payload
}

/// The ustar format's split of a long name into a prefix (up to 155 bytes) and a name (up to 100).
fn split_name(name: &str) -> io::Result<(&str, &str)> {
    let slashes: Vec<usize> = name.match_indices('/').map(|(at, _)| at).collect();
    for &at in &slashes {
        let (prefix, rest) = (&name[..at], &name[at + 1..]);
        if prefix.len() <= 155 && rest.len() <= 100 {
            return Ok((prefix, rest));
        }
    }
    Err(refused("name is too long"))
}

/// A pax header member of `records` (`_create_pax_generic_header`).
fn pax_member(records: &[(String, String)], kind: u8) -> io::Result<Vec<u8>> {
    let mut body = Vec::new();
    for (keyword, value) in records {
        let length = keyword.len() + value.len() + 3;
        // the record's length counts its own digits
        let mut total = 0;
        loop {
            let next = length + total.to_string().len();
            if next == total {
                break;
            }
            total = next;
        }
        body.extend_from_slice(format!("{total} {keyword}={value}\n").as_bytes());
    }
    let mut out = Fields::special(b"././@PaxHeader", kind, body.len(), POSIX_MAGIC).block(Format::Ustar)?;
    out.extend(padded(body));
    Ok(out)
}

/// What `tarfile` writes in the place of the 512 bytes of a header for a name or link too long (GNU format).
fn gnu_long(text: &str, kind: u8) -> io::Result<Vec<u8>> {
    let mut payload = text.as_bytes().to_vec();
    payload.push(0);
    let mut out = Fields::special(b"././@LongLink", kind, payload.len(), GNU_MAGIC).block(Format::Ustar)?;
    out.extend(padded(payload));
    Ok(out)
}

/// The fields of `header` as they are, with the name and prefix given.
fn fields<'a>(header: &'a Header, name: &'a [u8], magic: &'a [u8; 8], prefix: &'a [u8]) -> Fields<'a> {
    Fields {
        name,
        mode: header.mode,
        uid: i128::from(header.uid),
        gid: i128::from(header.gid),
        size: i128::from(header.size),
        mtime: i128::from(header.mtime),
        kind: header.kind,
        linkname: header.linkname.as_bytes(),
        magic,
        uname: header.uname.as_bytes(),
        gname: header.gname.as_bytes(),
        devmajor: header.devmajor,
        devminor: header.devminor,
        prefix,
    }
}

/// The header blocks `TarInfo.tobuf(format)` gives for `header` (the extended members before it included).
pub fn header_bytes(header: &Header, format: Format) -> io::Result<Vec<u8>> {
    let mut name = header.name.clone();
    if header.kind == DIRECTORY && !name.ends_with('/') {
        name.push('/');
    }
    match format {
        Format::Ustar => {
            if header.linkname.len() > 100 {
                return Err(refused("linkname is too long"));
            }
            let (prefix, short) = if name.len() > 100 {
                split_name(&name)?
            } else {
                ("", name.as_str())
            };
            fields(header, short.as_bytes(), POSIX_MAGIC, prefix.as_bytes()).block(Format::Ustar)
        }
        Format::Gnu => {
            let mut out = Vec::new();
            if header.linkname.len() > 100 {
                out.extend(gnu_long(&header.linkname, GNU_LONG_LINK)?);
            }
            if name.len() > 100 {
                out.extend(gnu_long(&name, GNU_LONG_NAME)?);
            }
            out.extend(fields(header, name.as_bytes(), GNU_MAGIC, b"").block(Format::Gnu)?);
            Ok(out)
        }
        Format::Pax => pax_header(header, &name),
    }
}

fn pax_header(header: &Header, name: &str) -> io::Result<Vec<u8>> {
    let mut records = header.pax.clone();
    let has = |records: &[(String, String)], key: &str| records.iter().any(|(k, _)| k == key);
    for (value, key, length) in [
        (name, "path", 100),
        (header.linkname.as_str(), "linkpath", 100),
        (header.uname.as_str(), "uname", 32),
        (header.gname.as_str(), "gname", 32),
    ] {
        if has(&records, key) {
            continue;
        }
        if !value.is_ascii() || value.len() > length {
            records.push((key.to_string(), value.to_string()));
        }
    }
    // numbers the ustar fields cannot hold: 0 there, the value in a record
    let mut numbers = [
        ("uid", i128::from(header.uid), 8),
        ("gid", i128::from(header.gid), 8),
        ("size", i128::from(header.size), 12),
        ("mtime", i128::from(header.mtime), 12),
    ];
    for (key, value, digits) in numbers.iter_mut() {
        if !(0..8i128.pow(*digits - 1)).contains(value) {
            if !has(&records, key) {
                records.push((key.to_string(), value.to_string()));
            }
            *value = 0;
        }
    }
    let ascii = |text: &str| -> Vec<u8> {
        text.chars()
            .map(|c| if c.is_ascii() { c as u8 } else { b'?' })
            .collect()
    };
    let (name, linkname, uname, gname) = (
        ascii(name),
        ascii(&header.linkname),
        ascii(&header.uname),
        ascii(&header.gname),
    );
    let fields = Fields {
        name: &name,
        mode: header.mode,
        uid: numbers[0].1,
        gid: numbers[1].1,
        size: numbers[2].1,
        mtime: numbers[3].1,
        kind: header.kind,
        linkname: &linkname,
        magic: POSIX_MAGIC,
        uname: &uname,
        gname: &gname,
        devmajor: header.devmajor,
        devminor: header.devminor,
        prefix: b"",
    };
    let mut out = if records.is_empty() {
        Vec::new()
    } else {
        pax_member(&records, PAX_EXTENDED)?
    };
    out.extend(fields.block(Format::Ustar)?);
    Ok(out)
}

/// Writes an archive as `tarfile.open(fileobj=out, mode="w", format=...)` does.
pub struct Writer<W: Write> {
    out: W,
    format: Format,
    offset: u64,
}

impl<W: Write> Writer<W> {
    pub fn new(out: W, format: Format) -> Writer<W> {
        Writer { out, format, offset: 0 }
    }

    /// `addfile(header)`: a member without data (a folder, a link, a device; or a file of size 0).
    pub fn add(&mut self, header: &Header) -> io::Result<()> {
        let blocks = header_bytes(header, self.format)?;
        self.out.write_all(&blocks)?;
        self.offset += blocks.len() as u64;
        Ok(())
    }

    /// `addfile(header, BytesIO(data))`, with the header's size set to the data's.
    pub fn add_data(&mut self, header: &Header, data: &[u8]) -> io::Result<()> {
        let mut header = header.clone();
        header.size = data.len() as u64;
        self.add_reader(&header, &mut &data[..])
    }

    /// `addfile(header, fileobj)`: the header, then `header.size` bytes of `data` (fewer is an error, as in
    /// Python), padded to 512 bytes.
    pub fn add_reader(&mut self, header: &Header, data: &mut dyn Read) -> io::Result<()> {
        self.add(header)?;
        let copied = io::copy(&mut data.take(header.size), &mut self.out)?;
        if copied != header.size {
            return Err(io::Error::new(io::ErrorKind::UnexpectedEof, "unexpected end of data"));
        }
        let padding = (BLOCK as u64 - header.size % BLOCK as u64) % BLOCK as u64;
        self.out.write_all(&[0u8; BLOCK][..padding as usize])?;
        self.offset += header.size + padding;
        Ok(())
    }

    /// `close()`: two empty blocks, NULs to the end of a 10240-byte record; the output handed back.
    pub fn finish(mut self) -> io::Result<W> {
        self.out.write_all(&[0u8; BLOCK * 2])?;
        self.offset += BLOCK as u64 * 2;
        let rest = (RECORD as u64 - self.offset % RECORD as u64) % RECORD as u64;
        self.out.write_all(&vec![0u8; rest as usize])?;
        self.out.flush()?;
        Ok(self.out)
    }
}

// --- reading -------------------------------------------------------------------------------------------------

/// Why a header could not be read (tarfile's HeaderError kinds and their messages).
enum Bad {
    Empty,
    Truncated,
    EndOfFile,
    Invalid(&'static str),
    /// A header after an extended one (whatever was wrong with it).
    Subsequent(String),
    Sparse,
    Io(io::Error),
}

impl Bad {
    fn message(&self) -> String {
        match self {
            Bad::Empty => "empty header".into(),
            Bad::Truncated => "truncated header".into(),
            Bad::EndOfFile => "end of file header".into(),
            Bad::Invalid(message) => (*message).into(),
            Bad::Subsequent(message) => message.clone(),
            Bad::Sparse => "GNU sparse files are not read".into(),
            Bad::Io(error) => error.to_string(),
        }
    }

    fn subsequent(self) -> Bad {
        match self {
            Bad::Io(error) => Bad::Io(error),
            Bad::Sparse => Bad::Sparse,
            other => Bad::Subsequent(other.message()),
        }
    }
}

impl From<io::Error> for Bad {
    fn from(error: io::Error) -> Bad {
        Bad::Io(error)
    }
}

/// An extended member read before the header it is for.
enum Extended {
    /// A GNU long name or link (its type) and its data.
    Long(u8, Vec<u8>),
    /// A pax extended header's records, the global ones before it included.
    Pax(Vec<(String, String)>),
    /// A pax global header (its records are already the reader's).
    Global,
}

/// `nts`: text up to the first NUL (bytes that are not UTF-8 become U+FFFD).
fn text(field: &[u8]) -> String {
    let end = field.iter().position(|&byte| byte == 0).unwrap_or(field.len());
    String::from_utf8_lossy(&field[..end]).into_owned()
}

/// `nti`: a number field, octal text (as Python's `int(text.strip() or "0", 8)` reads it) or base-256.
fn number(field: &[u8]) -> Result<i128, Bad> {
    let invalid = Bad::Invalid("invalid header");
    if field[0] == 0o200 || field[0] == 0o377 {
        if field.len() > 16 {
            return Err(invalid);
        }
        let mut n = 0i128;
        for &byte in &field[1..] {
            n = (n << 8) | i128::from(byte);
        }
        if field[0] == 0o377 {
            n = -(256i128.pow(field.len() as u32 - 1) - n);
        }
        return Ok(n);
    }
    let end = field.iter().position(|&byte| byte == 0).unwrap_or(field.len());
    let raw = std::str::from_utf8(&field[..end]).map_err(|_| Bad::Invalid("invalid header"))?;
    if !raw.is_ascii() {
        return Err(invalid);
    }
    // the white space str.strip() takes off, of ASCII
    python_octal(raw.trim_matches(|c: char| matches!(c, ' ' | '\t'..='\r' | '\x1c'..='\x1f'))).ok_or(invalid)
}

/// What `int(text or "0", 8)` gives for ASCII text already stripped: a sign, `0o`, digits with single `_`.
fn python_octal(text: &str) -> Option<i128> {
    if text.is_empty() {
        return Some(0);
    }
    let (negative, rest) = match text.as_bytes()[0] {
        b'-' => (true, &text[1..]),
        b'+' => (false, &text[1..]),
        _ => (false, text),
    };
    let (prefixed, digits) = match rest.get(..2) {
        Some("0o" | "0O") => (true, &rest[2..]),
        _ => (false, rest),
    };
    let digits = if prefixed {
        digits.strip_prefix('_').unwrap_or(digits)
    } else {
        digits
    };
    if digits.is_empty() || digits.starts_with('_') || digits.ends_with('_') || digits.contains("__") {
        return None;
    }
    let mut n = 0i128;
    for c in digits.chars().filter(|&c| c != '_') {
        n = n.checked_mul(8)?.checked_add(i128::from(c.to_digit(8)?))?;
    }
    Some(if negative { -n } else { n })
}

fn unsigned<T: TryFrom<i128>>(value: i128) -> Result<T, Bad> {
    T::try_from(value).map_err(|_| Bad::Invalid("invalid header"))
}

/// `TarInfo.frombuf`: a header from its 512 bytes.
fn from_block(block: &[u8]) -> Result<Header, Bad> {
    if block.is_empty() {
        return Err(Bad::Empty);
    }
    if block.len() != BLOCK {
        return Err(Bad::Truncated);
    }
    if block.iter().all(|&byte| byte == 0) {
        return Err(Bad::EndOfFile);
    }
    let checksum = number(&block[148..156])?;
    let unsigned_sum: i128 = 256
        + block[..148].iter().map(|&b| i128::from(b)).sum::<i128>()
        + block[156..].iter().map(|&b| i128::from(b)).sum::<i128>();
    let signed_sum: i128 = 256
        + block[..148].iter().map(|&b| i128::from(b as i8)).sum::<i128>()
        + block[156..].iter().map(|&b| i128::from(b as i8)).sum::<i128>();
    if checksum != unsigned_sum && checksum != signed_sum {
        return Err(Bad::Invalid("bad checksum"));
    }
    let mut header = Header {
        name: text(&block[0..100]),
        mode: (number(&block[100..108])? & 0xffff_ffff) as u32,
        uid: unsigned(number(&block[108..116])?)?,
        gid: unsigned(number(&block[116..124])?)?,
        size: unsigned(number(&block[124..136])?)?,
        mtime: unsigned(number(&block[136..148])?)?,
        kind: block[156],
        linkname: text(&block[157..257]),
        uname: text(&block[265..297]),
        gname: text(&block[297..329]),
        devmajor: unsigned(number(&block[329..337])?)?,
        devminor: unsigned(number(&block[337..345])?)?,
        pax: Vec::new(),
    };
    let prefix = text(&block[345..500]);
    // old archives mark a folder by a `/` at the end of a regular file's name
    if header.kind == REGULAR_OLD && header.name.ends_with('/') {
        header.kind = DIRECTORY;
    }
    if header.kind == GNU_SPARSE {
        return Err(Bad::Sparse);
    }
    if header.is_dir() {
        header.name = header.name.trim_end_matches('/').to_string();
    }
    if !prefix.is_empty() && ![GNU_LONG_NAME, GNU_LONG_LINK, GNU_SPARSE].contains(&header.kind) {
        header.name = format!("{prefix}/{}", header.name);
    }
    Ok(header)
}

/// `_apply_pax_info`: the fields that pax records replace.
fn apply_pax(header: &mut Header, records: &[(String, String)]) -> Result<(), Bad> {
    for (key, value) in records {
        match key.as_str() {
            "GNU.sparse.name" => header.name = value.clone(),
            "GNU.sparse.size" | "GNU.sparse.realsize" => {
                header.size = value.trim().parse().map_err(|_| Bad::Invalid("invalid header"))?
            }
            "path" => header.name = value.trim_end_matches('/').to_string(),
            "linkpath" => header.linkname = value.clone(),
            "uname" => header.uname = value.clone(),
            "gname" => header.gname = value.clone(),
            "size" => header.size = value.trim().parse().unwrap_or(0),
            "uid" => header.uid = value.trim().parse().unwrap_or(0),
            "gid" => header.gid = value.trim().parse().unwrap_or(0),
            "mtime" => header.mtime = value.trim().parse::<f64>().map(|t| t as i64).unwrap_or(0),
            _ => {}
        }
    }
    header.pax = records.to_vec();
    Ok(())
}

/// `_proc_pax`'s reading of the records `%d %s=%s\n`.
fn pax_records(data: &[u8]) -> Result<Vec<(String, String)>, Bad> {
    let invalid = Bad::Invalid("invalid header");
    let mut records = Vec::new();
    let mut at = 0;
    while at < data.len() && data[at] != 0 {
        let digits = data[at..].iter().take_while(|byte| byte.is_ascii_digit()).count();
        if digits == 0 || digits > 20 || data.get(at + digits) != Some(&b' ') {
            return Err(invalid);
        }
        let length: usize = std::str::from_utf8(&data[at..at + digits])
            .ok()
            .and_then(|digits| digits.parse().ok())
            .ok_or(Bad::Invalid("invalid header"))?;
        if length < 5 || at.checked_add(length).is_none_or(|end| end > data.len()) {
            return Err(invalid);
        }
        let end = at + length - 1;
        let record = data.get(at + digits + 1..end).ok_or(Bad::Invalid("invalid header"))?;
        let Some(equals) = record.iter().position(|&byte| byte == b'=') else {
            return Err(invalid);
        };
        if equals == 0 || data[end] != b'\n' {
            return Err(invalid);
        }
        records.push((
            String::from_utf8_lossy(&record[..equals]).into_owned(),
            String::from_utf8_lossy(&record[equals + 1..]).into_owned(),
        ));
        at += length;
    }
    Ok(records)
}

/// Reads an archive member by member, as iterating a `TarFile` opened for reading does.
pub struct Reader<R: Read> {
    input: R,
    /// Data bytes of the current member not read yet, and the padding after them.
    left: u64,
    padding: u64,
    /// The global pax records so far (`TarFile.pax_headers`).
    global: Vec<(String, String)>,
    first: bool,
    done: bool,
}

impl<R: Read> Reader<R> {
    pub fn new(input: R) -> Reader<R> {
        Reader {
            input,
            left: 0,
            padding: 0,
            global: Vec::new(),
            first: true,
            done: false,
        }
    }

    /// Up to `buf.len()` bytes: fewer only at the end of the input.
    fn fill(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let mut got = 0;
        while got < buf.len() {
            match self.input.read(&mut buf[got..]) {
                Ok(0) => break,
                Ok(n) => got += n,
                Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                Err(error) => return Err(error),
            }
        }
        Ok(got)
    }

    /// The `count` bytes of an extended member rounded up to whole blocks (fewer when the input ends). A count
    /// whose blocks pass 2^64 bytes reads all there is, as Python's read of `_block(size)` bytes does: the header
    /// after it is then missing ("empty header").
    fn blocks(&mut self, count: u64) -> Result<Vec<u8>, Bad> {
        let length = count.div_ceil(BLOCK as u64).saturating_mul(BLOCK as u64);
        let mut data = Vec::new();
        self.input.by_ref().take(length).read_to_end(&mut data)?;
        Ok(data)
    }

    /// `TarInfo.fromtarfile`: the next header, the extended members before it applied. Python reads a chain of
    /// extended members by recursion; here a loop reads it and keeps each member until the header after the chain
    /// comes, then applies them, the nearest first, as the recursion does. A chain longer than Python's recursion
    /// allows is refused. What goes wrong after the chain's first member is the error of a header after an
    /// extended one (Bad::Subsequent), as in Python.
    fn header(&mut self) -> Result<Header, Bad> {
        let at = |depth: usize, bad: Bad| if depth == 0 { bad } else { bad.subsequent() };
        let mut chain: Vec<Extended> = Vec::new();
        let mut header = loop {
            let depth = chain.len();
            if depth > 500 {
                return Err(at(depth, Bad::Invalid("invalid header")));
            }
            let mut block = [0u8; BLOCK];
            let got = self.fill(&mut block)?;
            let header = from_block(&block[..got]).map_err(|bad| at(depth, bad))?;
            match header.kind {
                GNU_LONG_NAME | GNU_LONG_LINK => {
                    let data = self.blocks(header.size)?;
                    chain.push(Extended::Long(header.kind, data));
                }
                PAX_EXTENDED | PAX_GLOBAL | SOLARIS_EXTENDED => {
                    let data = self.blocks(header.size)?;
                    let records = pax_records(&data).map_err(|bad| at(depth, bad))?;
                    let global = header.kind == PAX_GLOBAL;
                    let mut pax = if global { Vec::new() } else { self.global.clone() };
                    let target = if global { &mut self.global } else { &mut pax };
                    for (key, value) in records {
                        match target.iter_mut().find(|(k, _)| *k == key) {
                            Some(record) => record.1 = value,
                            None => target.push((key, value)),
                        }
                    }
                    chain.push(if global { Extended::Global } else { Extended::Pax(pax) });
                }
                _ => {
                    let mut header = header;
                    apply_pax(&mut header, &self.global).map_err(|bad| at(depth, bad))?;
                    if header.is_dir() {
                        header.name = header.name.trim_end_matches('/').to_string();
                    }
                    break header;
                }
            }
        };
        for (depth, extended) in chain.into_iter().enumerate().rev() {
            match extended {
                Extended::Long(kind, data) => {
                    if kind == GNU_LONG_NAME {
                        header.name = text(&data);
                    } else {
                        header.linkname = text(&data);
                    }
                    if header.is_dir() {
                        header.name = header.name.strip_suffix('/').unwrap_or(&header.name).to_string();
                    }
                }
                Extended::Pax(pax) => apply_pax(&mut header, &pax).map_err(|bad| at(depth, bad))?,
                Extended::Global => {}
            }
        }
        Ok(header)
    }

    /// The next member, or None at the end of the archive (`TarFile.next()`).
    pub fn next_member(&mut self) -> Result<Option<Header>, Error> {
        if self.done {
            return Ok(None);
        }
        // what is left of the member before, and its padding: they must be there, as Python checks (a size that
        // passes 2^64 bytes with its padding cannot be)
        let Some(skip) = self.left.checked_add(self.padding) else {
            self.done = true;
            return Err(Error::Read("unexpected end of data".into()));
        };
        if skip > 0 {
            let skipped = io::copy(&mut self.input.by_ref().take(skip), &mut io::sink())?;
            self.left = 0;
            self.padding = 0;
            if skipped != skip {
                self.done = true;
                return Err(Error::Read("unexpected end of data".into()));
            }
        }
        let first = std::mem::replace(&mut self.first, false);
        match self.header() {
            Ok(header) => {
                // data follows a regular file, and a member of a type tarfile does not know
                let data = if header.is_file() || !SUPPORTED.contains(&header.kind) {
                    header.size
                } else {
                    0
                };
                self.left = data;
                self.padding = (BLOCK as u64 - data % BLOCK as u64) % BLOCK as u64;
                Ok(Some(header))
            }
            Err(bad) => {
                self.done = true;
                match bad {
                    Bad::Io(error) => Err(Error::Io(error)),
                    Bad::Subsequent(message) => Err(Error::Read(message)),
                    Bad::Sparse => Err(Error::Read(Bad::Sparse.message())),
                    Bad::EndOfFile => Ok(None),
                    Bad::Empty if first => Err(Error::Read("empty file".into())),
                    other if first => Err(Error::Read(other.message())),
                    // a damaged header after the first ends the archive, as in Python
                    _ => Ok(None),
                }
            }
        }
    }

    /// The rest of the current member's data (all of it for a regular file; nothing for a folder or a link).
    pub fn data(&mut self) -> Result<Vec<u8>, Error> {
        // a header's size is only a promise: room for 1 MiB at first, more as the data comes
        let mut out = Vec::with_capacity(usize::try_from(self.left).unwrap_or(usize::MAX).min(1 << 20));
        match self.read_to_end(&mut out) {
            Ok(_) => Ok(out),
            Err(error) if error.kind() == io::ErrorKind::UnexpectedEof => Err(Error::Read(error.to_string())),
            Err(error) => Err(Error::Io(error)),
        }
    }
}

/// Every member of an archive held in memory, in order, each with its data (a regular file's, or a member of a
/// type tarfile does not know; empty for the others): iterating `tarfile.open(fileobj=BytesIO(archive))` and
/// `extractfile(member).read()`. Data cut short is an error, as when Python reads on past it.
pub fn members(archive: &[u8]) -> Result<Vec<(Header, &[u8])>, Error> {
    let mut reader = Reader::new(archive);
    let mut out = Vec::new();
    while let Some(header) = reader.next_member()? {
        let start = archive.len() - reader.input.len();
        let end = usize::try_from(reader.left)
            .ok()
            .and_then(|left| start.checked_add(left))
            .filter(|&end| end <= archive.len())
            .ok_or_else(|| Error::Read("unexpected end of data".into()))?;
        out.push((header, &archive[start..end]));
    }
    Ok(out)
}

impl<R: Read> Read for Reader<R> {
    /// The current member's data.
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.left == 0 || buf.is_empty() {
            return Ok(0);
        }
        let want = buf.len().min(usize::try_from(self.left).unwrap_or(usize::MAX));
        let got = self.input.read(&mut buf[..want])?;
        if got == 0 {
            self.done = true;
            return Err(io::Error::new(io::ErrorKind::UnexpectedEof, "unexpected end of data"));
        }
        self.left -= got as u64;
        Ok(got)
    }
}

#[cfg(test)]
mod tests;
