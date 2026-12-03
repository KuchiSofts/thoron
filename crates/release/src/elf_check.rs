// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

#![doc = include_str!("doc/elf_check.txt")]

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use thoron_common::{tar, xz};

use crate::py;
use thoron_common::pyargs::{Opt, Parser};

pub const DOC: &str = include_str!("doc/elf_check.txt");

/// variant: (e_machine, its name, the loader a program of it names)
pub const VARIANTS: &[(&str, u16, &str, &str)] = &[
    ("linux-x64", 62, "x86-64", "/lib64/ld-linux-x86-64.so.2"),
    ("linux-arm64", 183, "AArch64", "/lib/ld-linux-aarch64.so.1"),
];
pub const PROGRAM: &str = "opt/kuchisofts/thoron/thoron";
pub const PT_INTERP: u32 = 3;

fn machine_name(machine: u16) -> String {
    match machine {
        3 => "i386".into(),
        40 => "ARM (32-bit)".into(),
        62 => "x86-64".into(),
        183 => "AArch64".into(),
        243 => "RISC-V".into(),
        other => other.to_string(),
    }
}

/// The same program in the portable package (thoron-release portable-linux): ThoronPortable/Application/<v>/thoron
pub fn portable_program(name: &str) -> bool {
    let name = name.strip_suffix('\n').unwrap_or(name);
    let Some(rest) = name.strip_suffix("/thoron") else {
        return false;
    };
    let Some((before, version)) = rest.rsplit_once('/') else {
        return false;
    };
    if version.is_empty() || !version.bytes().all(|b| b.is_ascii_digit() || b == b'.') {
        return false;
    }
    before == "ThoronPortable/Application" || before.ends_with("/ThoronPortable/Application")
}

/// Why something is not a package this check can read (Python's ElfError), or an error Python did not catch.
#[derive(Debug)]
pub enum ElfError {
    Elf(String),
    /// A ValueError of Python's own (a malformed `ar` header): the tool stopped with a traceback.
    Uncaught(String),
}

impl std::fmt::Display for ElfError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ElfError::Elf(text) | ElfError::Uncaught(text) => f.write_str(text),
        }
    }
}

/// The header of an ELF file.
#[derive(Debug, PartialEq, Eq)]
pub struct ElfInfo {
    pub bits: u8,
    pub little: bool,
    pub kind: u16,
    pub machine: u16,
    pub interpreter: Option<String>,
}

fn u16_at(data: &[u8], at: usize, little: bool) -> u16 {
    let b = [data[at], data[at + 1]];
    if little {
        u16::from_le_bytes(b)
    } else {
        u16::from_be_bytes(b)
    }
}

fn u32_at(data: &[u8], at: usize, little: bool) -> u32 {
    let b: [u8; 4] = data[at..at + 4].try_into().unwrap_or_default();
    if little {
        u32::from_le_bytes(b)
    } else {
        u32::from_be_bytes(b)
    }
}

fn u64_at(data: &[u8], at: usize, little: bool) -> u64 {
    let b: [u8; 8] = data[at..at + 8].try_into().unwrap_or_default();
    if little {
        u64::from_le_bytes(b)
    } else {
        u64::from_be_bytes(b)
    }
}

/// The header of an ELF file: its class, byte order, machine and the loader it names (or None).
pub fn read_elf(data: &[u8]) -> Result<ElfInfo, String> {
    if data.len() < 64 || &data[..4] != b"\x7fELF" {
        return Err("not an ELF file".into());
    }
    let bits = match data[4] {
        1 => 32,
        2 => 64,
        _ => 0,
    };
    let little = match data[5] {
        1 => Some(true),
        2 => Some(false),
        _ => None,
    };
    let (Some(little), true) = (little, bits != 0) else {
        return Err("an ELF class or byte order that does not exist".into());
    };
    let kind = u16_at(data, 16, little);
    let machine = u16_at(data, 18, little);
    let mut info = ElfInfo {
        bits,
        little,
        kind,
        machine,
        interpreter: None,
    };
    if bits == 32 {
        return Ok(info); // 32-bit files fail on their class; no need to read further
    }
    let phoff = u64_at(data, 32, little) as u128;
    let phentsize = u16_at(data, 54, little) as u128;
    let phnum = u16_at(data, 56, little) as u128;
    if phnum > 4096 || phentsize < 56 || phoff + phnum * phentsize > data.len() as u128 {
        if phnum != 0 {
            return Err("program headers outside the file".into());
        }
        return Ok(info);
    }
    for i in 0..phnum {
        let at = (phoff + i * phentsize) as usize;
        if u32_at(data, at, little) == PT_INTERP {
            let offset = u64_at(data, at + 8, little) as u128;
            let size = u64_at(data, at + 32, little) as u128;
            if offset + size > data.len() as u128 || size > 4096 {
                return Err("the loader's name is outside the file".into());
            }
            let name = &data[offset as usize..(offset + size) as usize];
            let name = &name[..name.iter().position(|b| *b == 0).unwrap_or(name.len())];
            info.interpreter = Some(
                name.iter()
                    .map(|b| if b.is_ascii() { *b as char } else { '\u{fffd}' })
                    .collect(),
            );
        }
    }
    Ok(info)
}

pub fn problems_of(name: &str, data: &[u8], variant: &str) -> Vec<String> {
    let Some(&(_, machine, machine_name_wanted, loader)) = VARIANTS.iter().find(|v| v.0 == variant) else {
        return vec![format!("{name}: unknown variant {variant}")];
    };
    let info = match read_elf(data) {
        Ok(info) => info,
        Err(e) => return vec![format!("{name}: {e}")],
    };
    let mut out = Vec::new();
    if info.bits != 64 || !info.little {
        out.push(format!(
            "{name}: {}-bit {}-endian, not 64-bit little-endian",
            info.bits,
            if info.little { "little" } else { "big" }
        ));
    }
    if info.machine != machine {
        out.push(format!(
            "{name}: built for {}, not {machine_name_wanted}",
            machine_name(info.machine)
        ));
    }
    if let Some(interpreter) = &info.interpreter {
        if !interpreter.is_empty() && interpreter != loader {
            out.push(format!("{name}: names the loader {interpreter}, not {loader}"));
        }
    }
    out
}

/// (name, bytes) of every member of an `ar` archive (a .deb).
pub fn ar_members(data: &[u8]) -> Result<Vec<(String, Vec<u8>)>, ElfError> {
    ArMembers::new(data).collect()
}

/// The members of an `ar` archive one by one, as Python's generator `_ar_members` gave them: a reader that stops at
/// the member it wants (data.tar, control.tar) never looks at what follows, so junk after it is no error. Where
/// Python's generator would go back or stand still (a negative size), this one stops: Python looped there.
pub struct ArMembers<'a> {
    data: &'a [u8],
    at: usize,
    done: bool,
}

impl<'a> ArMembers<'a> {
    pub fn new(data: &'a [u8]) -> ArMembers<'a> {
        ArMembers {
            data,
            at: 0,
            done: false,
        }
    }
}

impl Iterator for ArMembers<'_> {
    type Item = Result<(String, Vec<u8>), ElfError>;

    fn next(&mut self) -> Option<Self::Item> {
        if self.done {
            return None;
        }
        let data = self.data;
        if self.at == 0 {
            if !data.starts_with(b"!<arch>\n") {
                self.done = true;
                return Some(Err(ElfError::Elf("not a .deb (no ar archive)".into())));
            }
            self.at = 8;
        }
        let at = self.at;
        if at + 60 > data.len() {
            self.done = true;
            return None;
        }
        let header = &data[at..at + 60];
        let name: String = header[..16]
            .iter()
            .map(|b| if b.is_ascii() { *b as char } else { '\u{fffd}' })
            .collect();
        let name = py::strip(&name).trim_end_matches('/').to_string();
        let size_field = &header[48..58];
        let Some(text) = std::str::from_utf8(size_field).ok().filter(|t| t.is_ascii()) else {
            let byte = size_field.iter().position(|b| !b.is_ascii()).unwrap_or(0);
            self.done = true;
            return Some(Err(ElfError::Uncaught(format!(
                "UnicodeDecodeError: 'ascii' codec can't decode byte 0x{:02x} in position {byte}: ordinal not in range(128)",
                size_field[byte]
            ))));
        };
        let trimmed = py::strip(text);
        let size = if trimmed.is_empty() {
            0
        } else {
            match thoron_common::python::int64(trimmed) {
                Some(n) => n,
                None => {
                    self.done = true;
                    return Some(Err(ElfError::Uncaught(format!(
                        "ValueError: invalid literal for int() with base 10: {}",
                        py::repr(trimmed)
                    ))));
                }
            }
        };
        let start = (at + 60).min(data.len());
        let end = if size < 0 {
            start
        } else {
            (at + 60).saturating_add(size as usize).min(data.len())
        };
        let member = (name, data[start..end.max(start)].to_vec());
        let next = at as i128 + 60 + size as i128 + (size as i128).rem_euclid(2);
        if next <= at as i128 {
            self.done = true;
        } else {
            self.at = next.min(usize::MAX as i128) as usize;
        }
        Some(Ok(member))
    }
}

/// The data of a member named `*.tar`, `*.tar.xz` or `*.tar.gz` as a plain tar (its members are read by
/// `tar_members`).
pub fn untar(name: &str, member: &[u8]) -> Result<Vec<u8>, ElfError> {
    let raw = if name.ends_with(".xz") {
        xz::decompress(member).map_err(|e| ElfError::Elf(e.to_string()))?
    } else if name.ends_with(".gz") {
        gunzip_for_tar(member)?
    } else {
        member.to_vec()
    };
    Ok(raw)
}

/// Where Python's tarfile, reading a gzip stream as it goes (`tarfile.open(fileobj=..., mode="r:gz")`), first
/// asked for more than `data` holds.
#[derive(Debug, PartialEq, Eq)]
enum TarRead {
    /// Opening the archive: the first member's header (and the extended headers before it).
    Open,
    /// A later member's header.
    Header,
    /// A member's data, or what is passed over to reach the next header.
    Data,
    /// The archive ended within `data`: nothing more was read.
    Done,
}

fn tar_read_at(data: &[u8]) -> TarRead {
    let mut at = 0usize;
    let mut first = true;
    loop {
        if at + 512 > data.len() {
            return if first { TarRead::Open } else { TarRead::Header };
        }
        let block = &data[at..at + 512];
        if block.iter().all(|b| *b == 0) {
            return TarRead::Done;
        }
        let field = &block[124..136];
        let size: u64 = if field[0] & 0x80 != 0 {
            field[1..]
                .iter()
                .fold(0u64, |n, b| n.saturating_mul(256).saturating_add(u64::from(*b)))
        } else {
            let text: String = field.iter().map(|b| *b as char).collect();
            u64::from_str_radix(text.trim_matches(|c: char| c == '\0' || c == ' '), 8).unwrap_or(0)
        };
        let extended = matches!(block[156], b'x' | b'g' | b'L' | b'K');
        let end = (at as u64 + 512).saturating_add(size.div_ceil(512).saturating_mul(512));
        if end > data.len() as u64 {
            return match (extended, first) {
                (true, true) => TarRead::Open,
                (true, false) => TarRead::Header,
                _ => TarRead::Data,
            };
        }
        if !extended {
            first = false;
        }
        at = end as usize;
    }
}

/// A gzip member of a .deb as Python's tarfile met it: the gzip data read as `gzip.GzipFile` reads it, and an error
/// in it only where tarfile asked for the bytes past it, with the words and the class Python raised there. Opening
/// the archive, a stream that is not gzip is tarfile's "not a gzip file"; zlib's error under a header is tarfile's
/// "zlib error: ..."; an end inside the data, and zlib's error under a member's data, were not caught.
fn gunzip_for_tar(member: &[u8]) -> Result<Vec<u8>, ElfError> {
    use thoron_common::py_gzip::Stop;
    let read = thoron_common::py_gzip::decompress(member);
    let Some(stop) = read.stop else {
        return Ok(read.data);
    };
    let uncaught = |stop: &Stop| ElfError::Uncaught(format!("{}: {}", stop.class(), stop.text()));
    match (tar_read_at(&read.data), &stop) {
        (TarRead::Done, _) => Ok(read.data),
        (_, Stop::Eof) => Err(uncaught(&stop)),
        (TarRead::Open, Stop::BadGzip(_)) => Err(ElfError::Elf("not a gzip file".into())),
        (TarRead::Open | TarRead::Header, Stop::Zlib(text)) => Err(ElfError::Elf(format!("zlib error: {text}"))),
        (_, Stop::BadGzip(text)) => Err(ElfError::Elf(text.clone())),
        (TarRead::Data, Stop::Zlib(_)) => Err(uncaught(&stop)),
    }
}

/// The members of a plain tar, each with its data, read as Python reads them.
pub fn tar_members(raw: &[u8]) -> Result<Vec<(tar::Header, &[u8])>, ElfError> {
    tar::members(raw).map_err(|e| ElfError::Elf(e.to_string()))
}

/// `name.lstrip("./")`.
pub fn lstrip_dot_slash(name: &str) -> &str {
    name.trim_start_matches(['.', '/'])
}

/// (path, bytes) of every regular file in a .deb's data.tar.*.
pub fn deb_files(deb: &Path) -> Result<Vec<(String, Vec<u8>)>, ElfError> {
    let data = fs::read(deb).map_err(|e| ElfError::Elf(py::open_error(&e, deb)))?;
    for found in ArMembers::new(&data) {
        let (name, member) = found?;
        if name.starts_with("data.tar") {
            if name.ends_with(".zst") {
                return Err(ElfError::Elf(
                    "data.tar.zst: unpack the package with dpkg-deb and use --dir".into(),
                ));
            }
            let raw = untar(&name, &member)?;
            let mut out = Vec::new();
            for (item, bytes) in tar_members(&raw)?.iter().filter(|(m, _)| m.is_file()) {
                out.push((lstrip_dot_slash(&item.name).to_string(), bytes.to_vec()));
            }
            return Ok(out);
        }
    }
    Err(ElfError::Elf("the .deb has no data.tar".into()))
}

/// Every path below `root`, in the order Python 3.12's `Path.rglob("*")` gives them: each folder's entries
/// together, the folders in the order a top-down walk meets them.
pub fn rglob(root: &Path) -> Vec<PathBuf> {
    let mut folders = vec![root.to_path_buf()];
    let mut stack = vec![root.to_path_buf()];
    while let Some(folder) = stack.pop() {
        let Ok(entries) = fs::read_dir(&folder) else { continue };
        let dirs: Vec<PathBuf> = entries
            .flatten()
            .filter(|e| e.file_type().map(|t| t.is_dir()).unwrap_or(false))
            .map(|e| e.path())
            .collect();
        folders.extend(dirs.iter().cloned());
        stack.extend(dirs.into_iter().rev());
    }
    let mut out = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for folder in folders {
        let Ok(entries) = fs::read_dir(&folder) else { continue };
        for entry in entries.flatten() {
            let path = entry.path();
            if seen.insert(path.clone()) {
                out.push(path);
            }
        }
    }
    out
}

/// Python's order of paths (`sorted()` of Path objects): by their parts, without case on Windows.
pub fn path_key(path: &Path) -> Vec<String> {
    let text = py::path_str(path);
    if cfg!(windows) {
        text.to_lowercase().split('\\').map(String::from).collect()
    } else {
        text.split('/').map(String::from).collect()
    }
}

/// `path.relative_to(root).as_posix()`.
pub fn relative(path: &Path, root: &Path) -> String {
    let rel = path.strip_prefix(root).unwrap_or(path);
    rel.components()
        .map(|c| c.as_os_str().to_string_lossy().into_owned())
        .collect::<Vec<_>>()
        .join("/")
}

pub fn dir_files(folder: &Path) -> Result<Vec<(String, Vec<u8>)>, ElfError> {
    let mut paths = rglob(folder);
    paths.sort_by_key(|p| path_key(p));
    let mut out = Vec::new();
    for path in paths {
        let is_link = fs::symlink_metadata(&path)
            .map(|m| m.file_type().is_symlink())
            .unwrap_or(false);
        if path.is_file() && !is_link {
            let data = fs::read(&path).map_err(|e| ElfError::Elf(py::open_error(&e, &path)))?;
            out.push((relative(&path, folder), data));
        }
    }
    Ok(out)
}

pub fn check<'a>(files: impl IntoIterator<Item = (&'a str, &'a [u8])>, variant: &str) -> (Vec<String>, usize) {
    let (mut problems, mut elves, mut program) = (Vec::new(), 0, false);
    for (name, data) in files {
        if data.len() < 4 || &data[..4] != b"\x7fELF" {
            continue;
        }
        elves += 1;
        program |= name.ends_with(PROGRAM) || name == PROGRAM || portable_program(name);
        problems.extend(problems_of(name, data, variant));
    }
    if elves == 0 {
        problems.push("no ELF file in the package".into());
    } else if !program {
        problems.push(format!(
            "the program {PROGRAM} (or ThoronPortable/Application/<version>/thoron) is not in the package"
        ));
    }
    (problems, elves)
}

pub fn main(argv: &[String], out: &mut dyn Write, err: &mut dyn Write) -> i32 {
    let mut parser = Parser::new(
        "thoron-release elf-check",
        DOC,
        vec![
            Opt::value("--deb"),
            Opt::value("--dir"),
            Opt::value("--variant")
                .required()
                .choices(&["linux-arm64", "linux-x64"]),
        ],
    );
    parser.exclusive.push((vec!["--deb", "--dir"], true));
    let a = match parser.parse(argv) {
        Ok(a) => a,
        Err(stop) => return stop.write(out, err),
    };
    let variant = a.get("--variant").unwrap_or_default();
    let files = match (a.get("--deb"), a.get("--dir")) {
        (Some(deb), _) => deb_files(Path::new(deb)),
        (_, Some(dir)) => dir_files(Path::new(dir)),
        _ => Ok(Vec::new()),
    };
    let files = match files {
        Ok(files) => files,
        Err(ElfError::Uncaught(text)) => {
            let _ = writeln!(err, "{text}");
            return 1;
        }
        Err(ElfError::Elf(text)) => {
            let _ = writeln!(out, "ELF CHECK: could not read the package: {text}");
            return 1;
        }
    };
    let (problems, elves) = check(files.iter().map(|(n, d)| (n.as_str(), d.as_slice())), variant);
    for problem in &problems {
        let _ = writeln!(out, "  {problem}");
    }
    let verdict = if problems.is_empty() {
        "PASSED".to_string()
    } else {
        format!("FAILED ({} problem(s))", problems.len())
    };
    let _ = writeln!(out, "ELF CHECK ({variant}): {elves} ELF file(s); {verdict}");
    if problems.is_empty() {
        0
    } else {
        1
    }
}
