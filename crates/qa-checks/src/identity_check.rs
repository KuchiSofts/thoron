// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! Where a person can still read "Thorium" in a Thoron build, checked offline (ROADMAP B.3).
//!
//! Reads an unpacked build (the folder that holds thoron.exe) and, when given, its mini installer. Nothing is
//! started. It looks at:
//! - the version resource of every program file: what Windows shows as a file's properties;
//! - the string tables of the installer and of the setup program packed in it (--sevenzip unpacks that one): the
//!   dialog texts, the name in Windows' list of apps and on the Start menu;
//! - the text in the program files and in the resource packs (.pak): pages, menus, prompts and every
//!   translation. Entries packed with gzip are read; entries packed with brotli are read when --brotli names the
//!   brotli program of the build tree, and counted as unread otherwise.
//!
//! Every "Thorium" found is sorted:
//!
//! ```text
//! seen      the product name where a person reads it: to fix
//! unsorted  a kind of text this check does not know: look at it, then fix it or add it to a list below
//! identity  names an installed copy is found by (registry keys): kept until a migration exists
//! kept      credits and licence texts, and the name of the browser a profile is imported from
//! chromeos  texts about ChromeOS ("ThoriumOS") that only a ChromeOS build shows; the few a Windows or Linux
//!           build shows say ChromeOS, and one of those under upstream's name again is "seen"
//! internal  names in code and files that no page shows (switches, resource and file names)
//! ```
//!
//! What only a running browser decides (a default, a switch) is not in the files: this check does not see it.
//!
//! ```text
//! thoron-identity-check --build <Chrome-bin> [--installer <mini installer>]
//!     [--sevenzip <7za.exe>] [--brotli <brotli.exe>] [--work <scratch dir>] [--json <file>]
//! ```
//!
//! Exit status 0 only when nothing is "seen" or "unsorted". This is `thoron-identity-check`, the Rust program that
//! replaced the Python identity check. Python's regular expressions looked around a match (`(?<!...)`, `(?!...)`) and
//! took `\w` and `\b` by Python's idea of a letter; here those checks are written out by hand, with the same result.

use crate::archive::{gunzip, GzipError};
use crate::py::{self, Crash};
use crate::{crashed, stop};
use regex::bytes::Regex as BytesRegex;
use regex::Regex;
use std::ffi::OsStr;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::LazyLock;
use thoron_common::pyargs::{Opt, Parser};
use thoron_common::pyjson::{self, Style, Value};

pub const PROG: &str = "thoron-identity-check";
pub const DOC: &str = r#"Where a person can still read "Thorium" in a Thoron build, checked offline (ROADMAP B.3).

Reads an unpacked build (the folder that holds thoron.exe) and, when given, its mini installer. Nothing is
started. It looks at:
  - the version resource of every program file: what Windows shows as a file's properties;
  - the string tables of the installer and of the setup program packed in it (--sevenzip unpacks that one):
    the dialog texts, the name in Windows' list of apps and on the Start menu;
  - the text in the program files and in the resource packs (.pak): pages, menus, prompts and every
    translation. Entries packed with gzip are read; entries packed with brotli are read when --brotli names
    the brotli program of the build tree, and counted as unread otherwise.
Every "Thorium" found is sorted:
    seen      the product name where a person reads it: to fix
    unsorted  a kind of text this check does not know: look at it, then fix it or add it to a list below
    identity  names an installed copy is found by (registry keys): kept until a migration exists
    kept      credits and licence texts, and the name of the browser a profile is imported from
    chromeos  texts about ChromeOS ("ThoriumOS") that only a ChromeOS build shows; the few a Windows or Linux
              build shows say ChromeOS, and one of those under upstream's name again is "seen"
    internal  names in code and files that no page shows (switches, resource and file names)
What only a running browser decides (a default, a switch) is not in the files: this check does not see it.

    thoron-identity-check --build <Chrome-bin> [--installer <mini installer>]
        [--sevenzip <7za.exe>] [--brotli <brotli.exe>] [--work <scratch dir>] [--json <file>]
Exit status 0 only when nothing is "seen" or "unsorted".
"#;

pub const CLASSES: [&str; 6] = ["seen", "unsorted", "identity", "kept", "chromeos", "internal"];
pub const PROGRAM_SUFFIXES: [&str; 2] = [".exe", ".dll"];
pub const RT_STRING: &str = "6";
pub const RT_VERSION: &str = "16";
/// What a mini installer carries packed.
pub const PAYLOAD_TYPES: [&str; 3] = ["B7", "BL", "BN"];
pub const BROTLI_MAGIC: &[u8] = b"\x1e\x9b";
/// What decoding puts in place of bytes that are no text.
pub const NOT_TEXT: char = '\u{fffd}';
pub const WINDOW: usize = 120;

/// A letter, digit or underscore as Python's `\w` takes it.
const W: &str = r"\p{L}\p{N}_";

fn regex(pattern: &str) -> Regex {
    Regex::new(&pattern.replace("W", W)).expect("a pattern of the identity check")
}

/// "thorium" in any case, as Python's case-insensitive match takes it (also with a dotless or dotted capital i).
static NAME: LazyLock<Regex> = LazyLock::new(|| regex(r"[tT][hH][oO][rR][iIİı][uU][mM]"));
static WORD: LazyLock<Regex> = LazyLock::new(|| regex(r"^[W]$"));
/// Shown to a person although the text around it would be kept or internal.
const SEEN_ANYWAY: [&str; 2] = [
    "thorium.rocks/welcome",               // the page opened on the first start
    "Alex313031/thorium\">$i18n{company}", // the link on Thoron's own company line
];
/// Names an installed copy is found by: not renamed without a migration (docs/build/IDENTITY_LEFT.md).
static IDENTITY: LazyLock<Regex> = LazyLock::new(|| {
    regex(
        r"(?i)software\\(?:m[iıİ]crosoft\\w[iıİ]ndows\\currentvers[iıİ]on\\un[iıİ]nstall\\)?thor[iıİ]um(?:\\nat[iıİ]vemessag[iıİ]nghosts|[^W]|$)",
    )
});
/// What upstream's string step calls ChromeOS.
const UPSTREAM_OS: &str = "ThoriumOS";
/// The texts about ChromeOS that a Windows or Linux build shows: the name of a helper process in the task manager,
/// the permission texts of extensions made for ChromeOS, a line of the page info, and the start of the Persian
/// sign-in prompt before payment settings change (after its right-to-left mark), which named upstream's ChromeOS
/// build where the browser is meant. The identity step makes them say ChromeOS, and Thoron in the prompt
/// (`OS_MESSAGES` and `PERSIAN_PROMPT` of thoron-identity). `{}` is the system's name: with upstream's, the text
/// is seen.
pub const DESKTOP_OS_TEXTS: [&str; 10] = [
    "{} System Image Writer",
    "Add remote apps to the {} launcher",
    "Run {} diagnostic tests",
    "Subscribe to {} system events",
    "Manage {} audio settings",
    "Read {} device information and data",
    "Read {} device and component serial numbers",
    "Read {} network information",
    "synced across your {} devices",
    "\u{200f}{} device ",
];
static DESKTOP_OS: LazyLock<Vec<String>> = LazyLock::new(|| {
    DESKTOP_OS_TEXTS
        .iter()
        .map(|text| text.replace("{}", UPSTREAM_OS))
        .collect()
});
/// Credits and licences. The names of upstream's interface design and icon set were kept here until the flags
/// that carry them were given the browser's name (2026-12-17): a text with one of them is seen now.
const KEEP: [&[&str]; 6] = [
    &["Alex313031"],                                             // a line that names the upstream author
    &["based on Thorium", "Thorium by ", "the Thorium project"], // Thoron's own "based on" lines
    &["Thorium source code is available"],                       // the credits page: upstream's source
    &["<span class=\"title\">Thorium</span>"],                   // the credits page: upstream's entry
    &["Thorium Authors"],                                        // the page that lists upstream's authors
    &[
        "Neither the name of",
        "Redistribution and use",
        "BSD 3-Clause",
        "THE SOFTWARE IS PROVIDED",
    ], // licences
];
/// What the importer calls the browser a profile is brought from, and the folder that browser keeps its data in
/// (the importer's list of known browsers, beside Chrome, Edge and the others): another product's name, which
/// stays. It counts only as a whole text among the own strings of the files the importer is built into
/// ([`IMPORTER_FILES`]): the same word in another program (the launcher, the installer, `chrome_elf.dll`), a
/// page, a menu, a translation or a file's properties is still seen. What this cannot tell apart is another
/// place of the browser's own code that holds exactly this word.
pub const IMPORTED_FROM: [&str; 2] = ["Thorium", "Thorium\\User Data"];

/// The files the importer is built into: the browser's library on Windows, the browser's program on Linux.
pub const IMPORTER_FILES: [&str; 2] = ["chrome.dll", "thoron"];

/// Whether a found text is one of [`IMPORTED_FROM`] among the own strings of one of [`IMPORTER_FILES`].
pub fn imported_from(item: &Found) -> bool {
    let name = item.file.rsplit('/').next().unwrap_or("");
    item.place == "text" && IMPORTER_FILES.contains(&name) && IMPORTED_FROM.contains(&py::strip(&item.text))
}

/// Names no page shows. A match counts when it covers the found name.
static INTERNAL: LazyLock<Vec<Regex>> = LazyLock::new(|| {
    [
        r"thorium[-_][W.\-]*",                         // thorium-2024, thorium_version.txt
        r"[W.\-/]*[-_]thorium(?:[.\-][W.\-]*|[^W]|$)", // disable-thorium-icons, images/hazard_thorium.svg
        r"[W]*Thorium[A-Z0-9][W]*",                    // kStarThoriumIcon, Thorium2024, a feature's name
        r"thorium[A-Z0-9][W]*",                        // thoriumInternalUrlSchemeBranding
        r"[W]*THORIUM[W]*",                            // THORIUM_DEBUG, IDR_THORIUM_FOLDER_CLOSED
        r"thorium:(?://)?",                            // the address alias, shown only when its flag is on
        r"\[thorium[W\-]*\]|\{thorium[W]*\}",          // style and template names
    ]
    .iter()
    .map(|p| regex(p))
    .collect()
});
static UTF16_NAME: LazyLock<BytesRegex> =
    LazyLock::new(|| BytesRegex::new(r"(?i-u)t\x00h\x00o\x00r\x00i\x00u\x00m\x00").expect("the UTF-16 name"));
static BYTES_NAME: LazyLock<BytesRegex> = LazyLock::new(|| BytesRegex::new(r"(?i-u)thorium").expect("the name"));

/// Whether Python's `\w` takes `c`.
fn is_word(c: char) -> bool {
    let mut buf = [0u8; 4];
    WORD.is_match(c.encode_utf8(&mut buf))
}

/// The byte where the text `n` characters before `at` starts, and where it ends `n` characters after `end`.
fn window(text: &str, at: usize, end: usize, n: usize) -> &str {
    let start = text[..at].char_indices().rev().nth(n - 1).map_or(0, |(i, _)| i);
    let stop = text[end..].char_indices().nth(n).map_or(text.len(), |(i, _)| end + i);
    &text[start..stop]
}

/// `Thorium(?:OS|Vox|bit\b|base\b|box\b)` at `at`.
fn chromeos_at(text: &str, at: usize) -> bool {
    let Some(after) = text[at..].strip_prefix("Thorium") else {
        return false;
    };
    if after.starts_with("OS") || after.starts_with("Vox") {
        return true;
    }
    ["bit", "base", "box"].iter().any(|word| {
        after
            .strip_prefix(word)
            .is_some_and(|tail| tail.chars().next().is_none_or(|c| !is_word(c)))
    })
}

/// `(?<![/\\.@%_])Thorium(?![A-Z0-9_/\\]|\.\w)` at `at`.
fn seen_at(text: &str, at: usize) -> bool {
    if text[..at].chars().next_back().is_some_and(|c| "/\\.@%_".contains(c)) {
        return false;
    }
    let Some(after) = text[at..].strip_prefix("Thorium") else {
        return false;
    };
    let mut next = after.chars();
    match next.next() {
        Some(c) if c.is_ascii_uppercase() || c.is_ascii_digit() || "_/\\".contains(c) => false,
        Some('.') => !next.next().is_some_and(is_word),
        _ => true,
    }
}

/// The class of a text: the most serious one of the names in it.
pub fn classify(text: &str) -> &'static str {
    let mut worst = CLASSES.len() - 1;
    let whole = py::strip(text);
    let covers = |m: &regex::Match, p: &Regex| p.find_iter(text).any(|i| i.start() <= m.start() && m.end() <= i.end());
    for m in NAME.find_iter(text) {
        let near = window(text, m.start(), m.end(), WINDOW);
        let found = if SEEN_ANYWAY.iter().any(|p| near.contains(p)) || DESKTOP_OS.iter().any(|p| near.contains(p)) {
            "seen"
        } else if covers(&m, &IDENTITY) {
            "identity"
        } else if KEEP
            .iter()
            .any(|alternatives| alternatives.iter().any(|p| near.contains(p)))
        {
            "kept"
        } else if chromeos_at(text, m.start()) {
            "chromeos"
        } else if seen_at(text, m.start()) {
            "seen"
        } else if whole.to_lowercase() == "thorium" || INTERNAL.iter().any(|p| covers(&m, p)) {
            "internal"
        } else {
            "unsorted"
        };
        let index = CLASSES.iter().position(|c| *c == found).unwrap_or(worst);
        worst = worst.min(index);
    }
    CLASSES[worst]
}

/// A read past the end of the data: struct.error, or the ValueError of an address in no section.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PeError(pub String);

impl PeError {
    pub fn crash(&self) -> Crash {
        Crash(self.0.clone())
    }
}

fn unpack<const N: usize>(data: &[u8], at: usize) -> Result<[u8; N], PeError> {
    at.checked_add(N)
        .and_then(|end| data.get(at..end))
        .and_then(|bytes| bytes.try_into().ok())
        .ok_or_else(|| {
            PeError(format!(
                "struct.error: unpack_from requires a buffer of at least {} bytes for unpacking {N} bytes at offset \
                 {at} (actual buffer size is {})",
                at.saturating_add(N),
                data.len()
            ))
        })
}

fn u16_at(data: &[u8], at: usize) -> Result<usize, PeError> {
    Ok(u16::from_le_bytes(unpack(data, at)?) as usize)
}

fn u32_of(bytes: &[u8], at: usize) -> usize {
    u32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]]) as usize
}

/// Two u32 read together ("<II").
fn pair_at(data: &[u8], at: usize) -> Result<(usize, usize), PeError> {
    let bytes: [u8; 8] = unpack(data, at)?;
    Ok((u32_of(&bytes, 0), u32_of(&bytes, 4)))
}

/// `data[start:end]`, cut to the data.
fn cut(data: &[u8], start: usize, end: usize) -> &[u8] {
    let start = start.min(data.len());
    &data[start..end.clamp(start, data.len())]
}

/// A resource: (type, name, file offset, size).
pub type Resource = (String, String, usize, usize);

struct Pe<'a> {
    data: &'a [u8],
    /// (virtual size, virtual address, raw size, raw address) of each section
    sections: Vec<(usize, usize, usize, usize)>,
    base: usize,
}

impl Pe<'_> {
    fn offset(&self, address: usize) -> Result<usize, PeError> {
        for &(virtual_size, virtual_at, raw_size, raw_at) in &self.sections {
            if virtual_at <= address && address < virtual_at + virtual_size.max(raw_size) {
                return Ok(address - virtual_at + raw_at);
            }
        }
        Err(PeError("ValueError: resource outside every section".into()))
    }

    fn name_of(&self, value: usize) -> Result<String, PeError> {
        if value & 0x8000_0000 != 0 {
            let at = self.base + (value & 0x7FFF_FFFF);
            let length = u16_at(self.data, at)?;
            Ok(py::utf16le(cut(self.data, at + 2, at + 2 + 2 * length)))
        } else {
            Ok(value.to_string())
        }
    }

    fn walk(&self, directory: usize, path: &[String], out: &mut Vec<Resource>) -> Result<(), PeError> {
        let counts: [u8; 4] = unpack(self.data, self.base + directory + 12)?;
        let named = usize::from(u16::from_le_bytes([counts[0], counts[1]]));
        let by_id = usize::from(u16::from_le_bytes([counts[2], counts[3]]));
        for i in 0..named + by_id {
            let (name, target) = pair_at(self.data, self.base + directory + 16 + 8 * i)?;
            let mut here = path.to_vec();
            here.push(self.name_of(name)?);
            if target & 0x8000_0000 != 0 {
                if here.len() < 3 {
                    self.walk(target & 0x7FFF_FFFF, &here, out)?;
                }
            } else {
                let (address, size) = pair_at(self.data, self.base + target)?;
                let name = here.get(1).cloned().unwrap_or_default();
                out.push((here[0].clone(), name, self.offset(address)?, size));
            }
        }
        Ok(())
    }
}

/// (type, name, file offset, size) of every resource of a program file; empty when it has none.
pub fn pe_resources(data: &[u8]) -> Result<Vec<Resource>, PeError> {
    if !data.starts_with(b"MZ") || data.len() < 0x40 {
        return Ok(Vec::new());
    }
    let pe = u32_of(&unpack::<4>(data, 0x3C)?, 0);
    if cut(data, pe, pe.saturating_add(4)) != b"PE\0\0" {
        return Ok(Vec::new());
    }
    let count = u16_at(data, pe + 6)?;
    let opt_size = u16_at(data, pe + 20)?;
    let opt = pe + 24;
    let magic = u16_at(data, opt)?;
    let (rva, _) = pair_at(data, opt + if magic == 0x20B { 112 } else { 96 } + 16)?;
    if rva == 0 {
        return Ok(Vec::new());
    }
    let mut sections = Vec::with_capacity(count);
    for i in 0..count {
        let fields: [u8; 16] = unpack(data, opt + opt_size + 40 * i + 8)?;
        sections.push((
            u32_of(&fields, 0),
            u32_of(&fields, 4),
            u32_of(&fields, 8),
            u32_of(&fields, 12),
        ));
    }
    let mut pe = Pe {
        data,
        sections,
        base: 0,
    };
    pe.base = pe.offset(rva)?;
    let mut out = Vec::new();
    pe.walk(0, &[], &mut out)?;
    Ok(out)
}

/// The named texts of a version resource (ProductName, FileDescription, ...), in their order.
pub fn version_strings(blob: &[u8]) -> Vec<(String, String)> {
    fn nodes(blob: &[u8], mut pos: usize, end: usize, depth: u8, out: &mut Vec<(String, String)>) {
        while pos + 6 <= end {
            let length = usize::from(u16::from_le_bytes([blob[pos], blob[pos + 1]]));
            let value_length = usize::from(u16::from_le_bytes([blob[pos + 2], blob[pos + 3]]));
            let kind = u16::from_le_bytes([blob[pos + 4], blob[pos + 5]]);
            if length < 6 {
                return;
            }
            let stop = (pos + length).min(end);
            let mut key_end = pos + 6;
            while key_end + 2 <= stop && cut(blob, key_end, key_end + 2) != b"\0\0" {
                key_end += 2;
            }
            let key = py::utf16le(cut(blob, pos + 6, key_end));
            let value = (key_end + 2 + 3) & !3;
            if depth == 3 {
                let size = if kind == 1 { 2 * value_length } else { value_length };
                let text = py::utf16le(cut(blob, value, (value + size).min(stop)));
                let text = text.split('\0').next().unwrap_or("").to_string();
                match out.iter_mut().find(|(k, _)| *k == key) {
                    Some(slot) => slot.1 = text,
                    None => out.push((key, text)),
                }
            } else if depth == 0 {
                nodes(blob, (value + value_length + 3) & !3, stop, 1, out);
            } else if depth == 2 || key == "StringFileInfo" {
                nodes(blob, value, stop, depth + 1, out);
            }
            pos = (stop + 3) & !3;
        }
    }
    let mut out = Vec::new();
    nodes(blob, 0, blob.len(), 0, &mut out);
    out
}

/// The texts of one block of a string table, by their number.
pub fn string_table(blob: &[u8], block: i64) -> Vec<(i64, String)> {
    let mut out = Vec::new();
    let mut pos = 0;
    for i in 0..16 {
        if pos + 2 > blob.len() {
            break;
        }
        let length = usize::from(u16::from_le_bytes([blob[pos], blob[pos + 1]]));
        pos += 2;
        if length > 0 {
            out.push(((block - 1) * 16 + i, py::utf16le(cut(blob, pos, pos + 2 * length))));
        }
        pos += 2 * length;
    }
    out
}

/// (number, bytes) of every entry of a resource pack (format 4 or 5).
pub fn pak_entries(data: &[u8]) -> Result<Vec<(u16, &[u8])>, PeError> {
    let version = u32_of(&unpack::<4>(data, 0)?, 0);
    let (count, pos) = match version {
        5 => (u16_at(data, 8)?, 12),
        4 => (u32_of(&unpack::<4>(data, 4)?, 0), 9),
        other => {
            return Err(PeError(format!(
                "ValueError: resource pack format {other} is not known"
            )))
        }
    };
    let mut index = Vec::with_capacity(count.min(1 << 20) + 1);
    for i in 0..=count {
        let fields: [u8; 6] = unpack(data, pos + 6 * i)?;
        index.push((u16::from_le_bytes([fields[0], fields[1]]), u32_of(&fields, 2)));
    }
    Ok(index
        .windows(2)
        .map(|pair| (pair[0].0, cut(data, pair[0].1, pair[1].1)))
        .collect())
}

/// Latin text only: UTF-16 text in a program's code is that, and anything wider would read 8-bit neighbours as
/// letters. Translated texts live in string tables and packs, which are read entry by entry.
fn printable(unit: u16) -> bool {
    (32..0x180).contains(&unit) && unit != 127
}

/// Each place where the name stands in raw bytes, as 8-bit or as UTF-16 text, with the text around it.
pub fn texts_in(data: &[u8], skip: &[(usize, usize)]) -> Vec<String> {
    let skipped = |at: usize| skip.iter().any(|(a, b)| *a <= at && at < *b);
    let mut out = Vec::new();
    for m in UTF16_NAME.find_iter(data) {
        if skipped(m.start()) {
            continue;
        }
        let lowest = m.start().saturating_sub(2 * WINDOW);
        let mut start = m.start();
        while start >= 2 && start - 2 >= lowest && printable(u16::from_le_bytes([data[start - 2], data[start - 1]])) {
            start -= 2;
        }
        let highest = data.len().min(m.end() + 2 * WINDOW);
        let mut end = m.end();
        while end + 2 <= highest && printable(u16::from_le_bytes([data[end], data[end + 1]])) {
            end += 2;
        }
        out.push(py::utf16le(&data[start..end]));
    }
    for m in BYTES_NAME.find_iter(data) {
        if skipped(m.start()) {
            continue;
        }
        let text_byte = |b: u8| b >= 32 && b != 127;
        let lowest = m.start().saturating_sub(WINDOW);
        let mut start = m.start();
        while start > lowest && text_byte(data[start - 1]) {
            start -= 1;
        }
        let highest = data.len().min(m.end() + WINDOW);
        let mut end = m.end();
        while end < highest && text_byte(data[end]) {
            end += 1;
        }
        // bytes that are not text end the text on that side
        let before = String::from_utf8_lossy(&data[start..m.start()]).into_owned();
        let before = before.rsplit(NOT_TEXT).next().unwrap_or("");
        let after = String::from_utf8_lossy(&data[m.end()..end]).into_owned();
        let after = after.split(NOT_TEXT).next().unwrap_or("");
        let whole = format!("{before}{}{after}", String::from_utf8_lossy(m.as_bytes()));
        out.push(py::split_words(&whole).join(" "));
    }
    out
}

/// One thing found: the file, where in it, the text, and its class once sorted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    pub file: String,
    pub place: String,
    pub text: String,
    pub class: &'static str,
}

fn found(file: &str, place: String, text: String) -> Found {
    Found {
        file: file.to_string(),
        place,
        text,
        class: "",
    }
}

/// Version texts: (name, value) in their order.
pub type Version = Vec<(String, String)>;

/// Findings of one program file and its version texts.
pub fn scan_program(name: &str, data: &[u8]) -> (Vec<Found>, Version) {
    let (mut out, mut skip, mut version) = (Vec::new(), Vec::new(), Vec::new());
    let resources = pe_resources(data).unwrap_or_default();
    for (kind, res_name, start, size) in resources {
        let blob = cut(data, start, start + size);
        let span = (start, start + size);
        if kind == RT_VERSION {
            version = version_strings(blob);
            skip.push(span);
            for (k, v) in &version {
                if NAME.is_match(v) {
                    out.push(found(name, format!("properties: {k}"), v.clone()));
                }
            }
        } else if kind == RT_STRING && !res_name.is_empty() && res_name.bytes().all(|b| b.is_ascii_digit()) {
            skip.push(span);
            let block = res_name.parse::<i64>().unwrap_or(0);
            for (n, t) in string_table(blob, block) {
                if NAME.is_match(&t) {
                    out.push(found(name, format!("string {n}"), t));
                }
            }
        } else if PAYLOAD_TYPES.contains(&kind.as_str()) {
            skip.push(span);
        }
    }
    for t in texts_in(data, &skip) {
        out.push(found(name, "text".into(), t));
    }
    (out, version)
}

fn io_crash(err: std::io::Error, path: &Path) -> Crash {
    py::ReadError::Os(py::os_error(&err, path)).crash()
}

/// Unpack brotli entries with the build tree's brotli program (each starts with grit's 8-byte header).
pub fn unbrotli(blobs: &[(String, Vec<u8>)], program: &str, work: &Path) -> Result<Vec<(String, Vec<u8>)>, Crash> {
    fs::create_dir_all(work).map_err(|e| io_crash(e, work))?;
    for (name, blob) in blobs {
        let file = work.join(format!("{name}.br"));
        fs::write(&file, cut(blob, 8, blob.len())).map_err(|e| io_crash(e, &file))?;
    }
    for batch in blobs.chunks(200) {
        let mut command = Command::new(program);
        command.args(["-d", "-f"]);
        command.args(batch.iter().map(|(name, _)| work.join(format!("{name}.br"))));
        command
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .map_err(|e| crate::process::not_started(program.as_ref(), &e))?;
    }
    let mut out = Vec::new();
    for (name, _) in blobs {
        let unpacked = work.join(name);
        if unpacked.is_file() {
            out.push((name.clone(), fs::read(&unpacked).map_err(|e| io_crash(e, &unpacked))?));
        }
    }
    Ok(out)
}

/// `re.sub(r"\W", "_", name)`.
fn safe_name(name: &str) -> String {
    name.chars().map(|c| if is_word(c) { c } else { '_' }).collect()
}

/// Findings of one resource pack and the number of entries that could not be read.
pub fn scan_pak(
    name: &str,
    data: &[u8],
    brotli: Option<&str>,
    work: Option<&Path>,
) -> Result<(Vec<Found>, usize), Crash> {
    let unpacked_pak;
    let data = if data.starts_with(b"\x1f\x8b") {
        unpacked_pak = gunzip(data).map_err(|e| e.crash())?;
        &unpacked_pak[..]
    } else {
        data
    };
    let mut out = Vec::new();
    let mut packed: Vec<(String, Vec<u8>)> = Vec::new();
    for (number, blob) in pak_entries(data).map_err(|e| e.crash())? {
        let mut blob = blob.to_vec();
        if blob.starts_with(b"\x1f\x8b") {
            match gunzip(&blob) {
                Ok(unpacked) => blob = unpacked,
                Err(e @ GzipError::Zlib(_)) => return Err(e.crash()),
                Err(_) => {}
            }
        } else if blob.starts_with(BROTLI_MAGIC) {
            let key = number.to_string();
            match packed.iter_mut().find(|(k, _)| *k == key) {
                Some(slot) => slot.1 = blob,
                None => packed.push((key, blob)),
            }
            continue;
        }
        for t in texts_in(&blob, &[]) {
            out.push(found(name, format!("entry {number}"), t));
        }
    }
    let mut unread = packed.len();
    if let (false, Some(brotli), Some(work)) = (packed.is_empty(), brotli, work) {
        let unpacked = unbrotli(&packed, brotli, &work.join(safe_name(name)))?;
        unread -= unpacked.len();
        for (number, blob) in unpacked {
            for t in texts_in(&blob, &[]) {
                out.push(found(name, format!("entry {number}"), t));
            }
        }
    }
    Ok((out, unread))
}

/// What a mini installer carries packed, by resource name (the browser archive and the setup program).
pub fn installer_payloads(data: &[u8]) -> Result<Vec<(String, Vec<u8>)>, PeError> {
    let mut out: Vec<(String, Vec<u8>)> = Vec::new();
    for (kind, name, start, size) in pe_resources(data)? {
        if !PAYLOAD_TYPES.contains(&kind.as_str()) {
            continue;
        }
        let blob = cut(data, start, start + size).to_vec();
        match out.iter_mut().find(|(n, _)| *n == name) {
            Some(slot) => slot.1 = blob,
            None => out.push((name, blob)),
        }
    }
    Ok(out)
}

/// `next(folder.rglob("setup.exe"), None)`: the first `setup.exe` (any case on Windows) in Python 3.12's order.
fn find_setup(folder: &Path) -> Option<PathBuf> {
    thoron_common::paths::glob(folder, "**/setup.exe").into_iter().next()
}

/// The setup program out of a mini installer's payload, unpacked with 7-Zip into the scratch folder.
pub fn unpack_setup(payloads: &[(String, Vec<u8>)], sevenzip: &str, work: &Path) -> Result<Option<PathBuf>, Crash> {
    for (name, blob) in payloads {
        if !name.to_uppercase().starts_with("SETUP") {
            continue;
        }
        fs::create_dir_all(work).map_err(|e| io_crash(e, work))?;
        let packed = work.join(name.to_lowercase());
        fs::write(&packed, blob).map_err(|e| io_crash(e, &packed))?;
        if blob.starts_with(b"MZ") {
            return Ok(Some(packed));
        }
        let into = format!("-o{}", work.display());
        Command::new(sevenzip)
            .args([OsStr::new("x"), OsStr::new("-y"), OsStr::new(&into), packed.as_os_str()])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .map_err(|e| crate::process::not_started(sevenzip.as_ref(), &e))?;
        return Ok(find_setup(work));
    }
    Ok(None)
}

/// Everything found, each with its class, the version texts of the program files and what was not read.
#[derive(Debug, Clone, Default)]
pub struct Scan {
    pub found: Vec<Found>,
    pub properties: Vec<(String, Version)>,
    pub notes: Vec<String>,
}

fn set_properties(properties: &mut Vec<(String, Version)>, name: String, version: Version) {
    match properties.iter_mut().find(|(n, _)| *n == name) {
        Some(slot) => slot.1 = version,
        None => properties.push((name, version)),
    }
}

/// Reads a build folder and an installer, sorting every name found.
pub fn scan(
    build: Option<&Path>,
    installer: Option<&Path>,
    sevenzip: Option<&str>,
    brotli: Option<&str>,
    work: Option<&Path>,
) -> Result<Scan, Crash> {
    let mut result = Scan::default();
    let mut unread = 0;
    if let Some(build) = build {
        for path in py::files_under(build) {
            let name = py::relative_posix(&path, build);
            let data = fs::read(&path).map_err(|e| io_crash(e, &path))?;
            let suffix = py::suffix(&path).to_lowercase();
            let part = if suffix == ".pak" {
                let pak_work = work.map(|w| w.join("pak"));
                let (part, missed) = scan_pak(&name, &data, brotli, pak_work.as_deref())?;
                unread += missed;
                part
            } else if PROGRAM_SUFFIXES.contains(&suffix.as_str()) {
                let (part, version) = scan_program(&name, &data);
                if !version.is_empty() {
                    set_properties(&mut result.properties, name.clone(), version);
                }
                part
            } else {
                texts_in(&data, &[])
                    .into_iter()
                    .map(|t| found(&name, "text".into(), t))
                    .collect()
            };
            result.found.extend(part);
        }
    }
    if let Some(installer) = installer {
        let data = fs::read(installer).map_err(|e| io_crash(e, installer))?;
        let name = py::name_of(installer);
        let (part, version) = scan_program(&name, &data);
        result.found.extend(part);
        set_properties(&mut result.properties, name.clone(), version);
        let setup = match (sevenzip, work) {
            (Some(sevenzip), Some(work)) => {
                let payloads = installer_payloads(&data).map_err(|e| e.crash())?;
                unpack_setup(&payloads, sevenzip, &work.join("setup"))?
            }
            _ => None,
        };
        match setup {
            Some(setup) => {
                let inner = format!("{name}: setup.exe");
                let data = fs::read(&setup).map_err(|e| io_crash(e, &setup))?;
                let (part, version) = scan_program(&inner, &data);
                result.found.extend(part);
                set_properties(&mut result.properties, inner, version);
            }
            None => result
                .notes
                .push("the setup program inside the installer was not read (give --sevenzip)".into()),
        }
    }
    if unread > 0 {
        result.notes.push(format!(
            "{unread} packed page(s) and script(s) were not read (give --brotli)"
        ));
    }
    for item in &mut result.found {
        // a file's properties describe the product itself: credits there never name Thorium, so any hit is shown
        item.class = if item.place.starts_with("properties:") {
            "seen"
        } else if imported_from(item) {
            "kept"
        } else {
            classify(&item.text)
        };
    }
    Ok(result)
}

/// `Counter.most_common()`: by count, the first seen first among equals.
fn most_common(counts: &[(String, usize)]) -> Vec<(String, usize)> {
    let mut sorted = counts.to_vec();
    sorted.sort_by_key(|a| std::cmp::Reverse(a.1));
    sorted
}

fn count(counts: &mut Vec<(String, usize)>, key: String) {
    match counts.iter_mut().find(|(k, _)| *k == key) {
        Some(slot) => slot.1 += 1,
        None => counts.push((key, 1)),
    }
}

/// The result as lines: every text to fix, the rest counted by kind.
pub fn report(result: &Scan, examples: usize) -> Vec<String> {
    let mut lines = Vec::new();
    let of_class = |class: &str| -> Vec<&Found> { result.found.iter().filter(|f| f.class == class).collect() };
    for name in ["seen", "unsorted"] {
        let items = of_class(name);
        lines.push(format!("{name}: {}", items.len()));
        let mut per_file: Vec<(String, Vec<(String, usize)>)> = Vec::new();
        for f in &items {
            let key = format!(
                "[{}] {}",
                f.place.split(' ').next().unwrap_or(""),
                py::prefix(&f.text, 150)
            );
            match per_file.iter_mut().find(|(file, _)| *file == f.file) {
                Some(slot) => count(&mut slot.1, key),
                None => per_file.push((f.file.clone(), vec![(key, 1)])),
            }
        }
        per_file.sort_by(|a, b| a.0.cmp(&b.0));
        for (file, texts) in &per_file {
            let ranked = most_common(texts);
            let shown = if texts.len() <= 40 {
                &ranked[..]
            } else {
                &ranked[..examples.min(ranked.len())]
            };
            let total: usize = texts.iter().map(|(_, n)| n).sum();
            lines.push(format!("  {file}: {total} in {} text(s)", texts.len()));
            lines.extend(shown.iter().map(|(text, _)| format!("    {text}")));
            if shown.len() < texts.len() {
                lines.push(format!("    ... and {} more text(s)", texts.len() - shown.len()));
            }
        }
    }
    for name in ["identity", "kept", "chromeos", "internal"] {
        let items = of_class(name);
        let mut files: Vec<&str> = items.iter().map(|f| f.file.as_str()).collect();
        files.sort_unstable();
        files.dedup();
        lines.push(format!("{name}: {} in {} file(s)", items.len(), files.len()));
        if name == "identity" {
            let mut counts = Vec::new();
            for f in &items {
                count(&mut counts, py::prefix(&f.text, 100).to_string());
            }
            lines.extend(
                most_common(&counts)
                    .into_iter()
                    .map(|(text, n)| format!("  {text} ({n})")),
            );
        }
    }
    lines.extend(result.notes.iter().map(|n| format!("note: {n}")));
    lines
}

/// The result as `json.dumps(result, indent=1)` writes it.
pub fn to_json(result: &Scan) -> String {
    let found: Vec<Value> = result
        .found
        .iter()
        .map(|f| {
            crate::dict! {
                "file" => f.file.as_str(),
                "where" => f.place.as_str(),
                "text" => f.text.as_str(),
                "class" => f.class,
            }
        })
        .collect();
    let properties = Value::map(result.properties.iter().map(|(file, version)| {
        let texts = Value::map(version.iter().map(|(k, v)| (k.clone(), Value::str(v.as_str()))));
        (file.clone(), texts)
    }));
    let value = crate::dict! {
        "found" => found,
        "properties" => properties,
        "notes" => result.notes.iter().map(|n| Value::str(n.as_str())).collect::<Vec<_>>(),
    };
    pyjson::dumps(&value, Style::default().indent(1))
}

/// The program: its command line, the scan, the report and the verdict.
pub fn cli(argv: &[String], out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    let parser = Parser::new(
        PROG,
        DOC,
        vec![
            Opt::value("--build").help("the unpacked build: the folder that holds thoron.exe"),
            Opt::value("--installer").help("the mini installer of the same build"),
            Opt::value("--sevenzip").help("7-Zip program, to read the setup program inside the installer"),
            Opt::value("--brotli").help("brotli program of the build tree, to read the pages packed with it"),
            Opt::value("--work").help("scratch folder (a temporary one when not given)"),
            Opt::value("--json").help("write everything found to this file"),
        ],
    );
    let a = match parser.parse(argv) {
        Ok(a) => a,
        Err(exit) => return stop(exit.into(), out, err),
    };
    let build = a.get("build").map(py::path);
    let installer = a.get("installer").map(py::path);
    if build.is_none() && installer.is_none() {
        let _ = write!(err, "{}", parser.error("give --build, --installer or both"));
        return 2;
    }
    let given_work = a.get("work").map(py::path);
    let work = match &given_work {
        Some(work) => work.clone(),
        None => match py::mkdtemp("identity-check-", None) {
            Ok(work) => work,
            Err(e) => return crashed(io_crash(e, &std::env::temp_dir()), err),
        },
    };
    let scanned = scan(
        build.as_deref(),
        installer.as_deref(),
        a.get("sevenzip"),
        a.get("brotli"),
        Some(&work),
    );
    if given_work.is_none() {
        py::rmtree_quiet(&work);
    }
    let result = match scanned {
        Ok(result) => result,
        Err(crash) => return crashed(crash, err),
    };
    if let Some(file) = a.get("json").map(py::path) {
        if let Err(e) = py::write_text(&file, &to_json(&result)) {
            return crashed(io_crash(e, &file), err);
        }
    }
    for line in report(&result, 3) {
        let _ = writeln!(out, "{line}");
    }
    let installer_name = installer.as_deref().map(py::name_of).unwrap_or_default();
    let mut properties: Vec<&(String, Version)> = result.properties.iter().collect();
    properties.sort_by(|a, b| a.0.cmp(&b.0));
    for (file, version) in properties {
        if file.ends_with("thoron.exe") || file.ends_with("setup.exe") || *file == installer_name {
            let shown: Vec<String> = [
                "ProductName",
                "FileDescription",
                "CompanyName",
                "LegalCopyright",
                "Comments",
            ]
            .iter()
            .filter_map(|k| {
                version
                    .iter()
                    .find(|(name, _)| name == k)
                    .map(|(_, v)| format!("{k}={v}"))
            })
            .collect();
            let _ = writeln!(out, "properties of {file}: {}", shown.join("; "));
        }
    }
    let bad = result
        .found
        .iter()
        .filter(|f| f.class == "seen" || f.class == "unsorted")
        .count();
    let verdict = if bad == 0 {
        "OK".to_string()
    } else {
        format!("{bad} to fix or sort")
    };
    let _ = writeln!(out, "identity check: {verdict}");
    u8::from(bad > 0)
}
