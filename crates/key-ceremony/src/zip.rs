// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The zip inside a key backup: written byte for byte as Python's zipfile writes it (stored, in a fixed order, every
//! file dated 1980-01-01), and read as zipfile reads it, names and all. Only stored files are read: a backup holds
//! nothing else.

use thoron_common::deflate::crc32;

/// One entry as zipfile's `infolist()` gives it: the name as Python shows it, and its place.
pub struct Entry {
    pub filename: String,
    raw_name: Vec<u8>,
    flags: u16,
    method: u16,
    crc: u32,
    size: u32,
    offset: usize,
}

impl Entry {
    /// zipfile's `is_dir()`: the name ends with a slash.
    pub fn is_dir(&self) -> bool {
        self.filename.ends_with('/')
    }
}

/// The 128 characters of code page 437 above ASCII, as Python decodes a name without the UTF-8 flag.
const CP437: &str = "\u{c7}\u{fc}\u{e9}\u{e2}\u{e4}\u{e0}\u{e5}\u{e7}\
\u{ea}\u{eb}\u{e8}\u{ef}\u{ee}\u{ec}\u{c4}\u{c5}\
\u{c9}\u{e6}\u{c6}\u{f4}\u{f6}\u{f2}\u{fb}\u{f9}\
\u{ff}\u{d6}\u{dc}\u{a2}\u{a3}\u{a5}\u{20a7}\u{192}\
\u{e1}\u{ed}\u{f3}\u{fa}\u{f1}\u{d1}\u{aa}\u{ba}\
\u{bf}\u{2310}\u{ac}\u{bd}\u{bc}\u{a1}\u{ab}\u{bb}\
\u{2591}\u{2592}\u{2593}\u{2502}\u{2524}\u{2561}\u{2562}\u{2556}\
\u{2555}\u{2563}\u{2551}\u{2557}\u{255d}\u{255c}\u{255b}\u{2510}\
\u{2514}\u{2534}\u{252c}\u{251c}\u{2500}\u{253c}\u{255e}\u{255f}\
\u{255a}\u{2554}\u{2569}\u{2566}\u{2560}\u{2550}\u{256c}\u{2567}\
\u{2568}\u{2564}\u{2565}\u{2559}\u{2558}\u{2552}\u{2553}\u{256b}\
\u{256a}\u{2518}\u{250c}\u{2588}\u{2584}\u{258c}\u{2590}\u{2580}\
\u{3b1}\u{df}\u{393}\u{3c0}\u{3a3}\u{3c3}\u{b5}\u{3c4}\
\u{3a6}\u{398}\u{3a9}\u{3b4}\u{221e}\u{3c6}\u{3b5}\u{2229}\
\u{2261}\u{b1}\u{2265}\u{2264}\u{2320}\u{2321}\u{f7}\u{2248}\
\u{b0}\u{2219}\u{b7}\u{221a}\u{207f}\u{b2}\u{25a0}\u{a0}";

fn decode_name(raw: &[u8], flags: u16) -> String {
    let text = if flags & 0x800 != 0 {
        String::from_utf8_lossy(raw).into_owned()
    } else {
        let high: Vec<char> = CP437.chars().collect();
        raw.iter()
            .map(|b| {
                if *b < 0x80 {
                    *b as char
                } else {
                    high[*b as usize - 0x80]
                }
            })
            .collect()
    };
    // ZipInfo cuts a name at a NUL, and on Windows takes a backslash for a slash
    let text = match text.find('\0') {
        Some(at) => text[..at].to_string(),
        None => text,
    };
    if cfg!(windows) {
        text.replace('\\', "/")
    } else {
        text
    }
}

fn u16_at(b: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(b.get(at..at + 2)?.try_into().ok()?))
}

fn u32_at(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(at..at + 4)?.try_into().ok()?))
}

/// The entries of a zip, in the order of its central directory; an error when it is not one zipfile reads.
pub fn entries(zip: &[u8]) -> Result<Vec<Entry>, String> {
    let not_zip = || "File is not a zip file".to_string();
    // the end record: at the very end, or before a comment of at most 64 KiB
    let earliest = zip.len().saturating_sub(22 + 65535);
    let end = (earliest..=zip.len().saturating_sub(22))
        .rev()
        .find(|at| zip[*at..].starts_with(b"PK\x05\x06"))
        .ok_or_else(not_zip)?;
    let count = u16_at(zip, end + 10).ok_or_else(not_zip)? as usize;
    let size = u32_at(zip, end + 12).ok_or_else(not_zip)? as usize;
    let offset = u32_at(zip, end + 16).ok_or_else(not_zip)? as usize;
    if count == 0xFFFF || size == 0xFFFF_FFFF || offset == 0xFFFF_FFFF {
        return Err("a zip64 archive is not a key backup".into());
    }
    // data before the zip moves every offset by the same amount (zipfile's "concat")
    let concat = end.checked_sub(size + offset).ok_or_else(not_zip)?;
    let mut at = offset + concat;
    let stop = at + size;
    let mut out = Vec::new();
    while at < stop {
        if zip.get(at..at + 4) != Some(b"PK\x01\x02") {
            return Err("Bad magic number for central directory".into());
        }
        let get16 = |n: usize| u16_at(zip, at + n).ok_or_else(not_zip);
        let get32 = |n: usize| u32_at(zip, at + n).ok_or_else(not_zip);
        let flags = get16(8)?;
        let method = get16(10)?;
        let crc = get32(16)?;
        let packed = get32(20)?;
        let size = get32(24)?;
        let name_len = get16(28)? as usize;
        let extra_len = get16(30)? as usize;
        let comment_len = get16(32)? as usize;
        let header = get32(42)? as usize;
        let raw_name = zip.get(at + 46..at + 46 + name_len).ok_or_else(not_zip)?.to_vec();
        if packed != size && method == 0 {
            return Err(format!(
                "{}: stored, yet its sizes differ",
                decode_name(&raw_name, flags)
            ));
        }
        out.push(Entry {
            filename: decode_name(&raw_name, flags),
            raw_name,
            flags,
            method,
            crc,
            size,
            offset: header + concat,
        });
        at += 46 + name_len + extra_len + comment_len;
    }
    Ok(out)
}

/// The content of an entry, its CRC checked (zipfile's `read`).
pub fn read(zip: &[u8], entry: &Entry) -> Result<Vec<u8>, String> {
    let at = entry.offset;
    if zip.get(at..at + 4) != Some(b"PK\x03\x04") {
        return Err("Bad magic number for file header".into());
    }
    let short = || "Truncated file header".to_string();
    let name_len = u16_at(zip, at + 26).ok_or_else(short)? as usize;
    let extra_len = u16_at(zip, at + 28).ok_or_else(short)? as usize;
    let name = zip.get(at + 30..at + 30 + name_len).ok_or_else(short)?;
    if name != entry.raw_name.as_slice() {
        return Err(format!(
            "File name in directory {} and header {} differ.",
            thoron_common::python::repr(&entry.filename),
            thoron_common::python::repr(&String::from_utf8_lossy(name))
        ));
    }
    if entry.flags & 1 != 0 {
        return Err(format!(
            "File {} is encrypted, password required for extraction",
            thoron_common::python::repr(&entry.filename)
        ));
    }
    if entry.method != 0 {
        return Err("That compression method is not supported".into());
    }
    let start = at + 30 + name_len + extra_len;
    let data = zip.get(start..start + entry.size as usize).ok_or_else(short)?;
    if crc32(data, 0) != entry.crc {
        return Err(format!(
            "Bad CRC-32 for file {}",
            thoron_common::python::repr(&entry.filename)
        ));
    }
    Ok(data.to_vec())
}

/// A zip of `files` as Python writes `ZipFile(..., ZIP_STORED)` with `writestr(ZipInfo(name, (1980, 1, 1, 0, 0,
/// 0)), content)` for each: stored, in this order, every file dated 1980-01-01 at midnight.
pub fn pack(files: &[(String, Vec<u8>)]) -> Vec<u8> {
    // ZipInfo's create_system: 0 on Windows, 3 elsewhere
    let system: u8 = if cfg!(windows) { 0 } else { 3 };
    let (time, date): (u16, u16) = (0, 1 << 5 | 1);
    let mut out = Vec::new();
    let mut central = Vec::new();
    for (name, content) in files {
        let flags: u16 = if name.is_ascii() { 0 } else { 0x800 };
        let crc = crc32(content, 0);
        let offset = out.len() as u32;
        let size = content.len() as u32;
        out.extend_from_slice(b"PK\x03\x04");
        out.extend_from_slice(&[20, 0]);
        for field in [flags, 0, time, date] {
            out.extend_from_slice(&field.to_le_bytes());
        }
        for field in [crc, size, size] {
            out.extend_from_slice(&field.to_le_bytes());
        }
        out.extend_from_slice(&(name.len() as u16).to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(name.as_bytes());
        out.extend_from_slice(content);
        central.extend_from_slice(b"PK\x01\x02");
        central.extend_from_slice(&[20, system, 20, 0]);
        for field in [flags, 0, time, date] {
            central.extend_from_slice(&field.to_le_bytes());
        }
        for field in [crc, size, size] {
            central.extend_from_slice(&field.to_le_bytes());
        }
        for field in [name.len() as u16, 0, 0, 0, 0] {
            central.extend_from_slice(&field.to_le_bytes());
        }
        // external attributes: ?rw-------
        central.extend_from_slice(&(0o600u32 << 16).to_le_bytes());
        central.extend_from_slice(&offset.to_le_bytes());
        central.extend_from_slice(name.as_bytes());
    }
    let start = out.len() as u32;
    out.extend_from_slice(&central);
    out.extend_from_slice(b"PK\x05\x06");
    out.extend_from_slice(&[0, 0, 0, 0]);
    out.extend_from_slice(&(files.len() as u16).to_le_bytes());
    out.extend_from_slice(&(files.len() as u16).to_le_bytes());
    out.extend_from_slice(&(central.len() as u32).to_le_bytes());
    out.extend_from_slice(&start.to_le_bytes());
    out.extend_from_slice(&[0, 0]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_zip_is_python_s_byte_for_byte_and_reads_back() {
        let files = vec![
            ("update-manifest.key".to_string(), b"abc\r\n".to_vec()),
            ("apt-gnupg/x.kbx".to_string(), (0..10).collect()),
            ("public/PUBLIC-KEYS.json".to_string(), Vec::new()),
        ];
        let packed = pack(&files);
        // what Python's zipfile wrote for the same files on Windows (create_system 0; 3 elsewhere)
        let mut want = String::from(
            "504b0304140000000000000021004274b5ec0500000005000000130000007570646174652d6d616e69666573742e6b6579616263\
             0d0a504b03041400000000000000210046d76c450a0000000a0000000f0000006170742d676e7570672f782e6b62780001020304\
             0506070809504b030414000000000000002100000000000000000000000000170000007075626c69632f5055424c49432d4b4559\
             532e6a736f6e504b01021400140000000000000021004274b5ec0500000005000000130000000000000000000000800100000000\
             7570646174652d6d616e69666573742e6b6579504b010214001400000000000000210046d76c450a0000000a0000000f00000000\
             000000000000008001360000006170742d676e7570672f782e6b6278504b01021400140000000000000021000000000000000000\
             0000000017000000000000000000000080016d0000007075626c69632f5055424c49432d4b4559532e6a736f6e504b0506000000\
             0003000300c3000000a20000000000",
        );
        if !cfg!(windows) {
            want = want.replace("504b01021400", "504b01021403");
        }
        let shown: String = packed.iter().map(|b| format!("{b:02x}")).collect();
        assert_eq!(shown, want);
        let found = entries(&packed).unwrap();
        let back: Vec<(String, Vec<u8>)> = found
            .iter()
            .map(|e| (e.filename.clone(), read(&packed, e).unwrap()))
            .collect();
        assert_eq!(back, files);
        let mut damaged = packed.clone();
        damaged[30 + 19] ^= 1;
        assert!(read(&damaged, &entries(&damaged).unwrap()[0])
            .unwrap_err()
            .starts_with("Bad CRC-32"));
        assert!(entries(b"not a zip").is_err());
    }
}
