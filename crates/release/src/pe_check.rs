// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

#![doc = include_str!("doc/pe_check.txt")]

use std::collections::HashSet;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use regex::Regex;

use crate::elf_check::{path_key, relative, rglob};
use crate::py;
use thoron_common::pyargs::{Opt, Parser};

pub const DOC: &str = include_str!("doc/pe_check.txt");

pub const MOST_IMPORTS: usize = 4096;

/// Chromium's own helpers that Chromium links without hardware shadow stacks (CET), so a build of it has them so
/// too; every other x64 program must have it (ROADMAP S.20, open until these get it).
pub const WITHOUT_CET_UPSTREAM: [&str; 3] = ["chrome_proxy.exe", "chrome_pwa_launcher.exe", "notification_helper.exe"];

pub fn machine_name(machine: u16) -> String {
    match machine {
        0x8664 => "x64".into(),
        0xAA64 => "arm64".into(),
        0x14C => "x86".into(),
        0xA641 => "arm64ec".into(),
        0x1C4 => "arm".into(),
        other => format!("{other:#x}"),
    }
}

fn runtime(name: &str) -> bool {
    static RE: std::sync::OnceLock<Regex> = std::sync::OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"(?i)^(msvcp\d+.*|vcruntime\d+.*|concrt\d+.*|vccorlib\d+.*|ucrtbased|msvcr\d+.*)\.dll\n?\z")
            .unwrap()
    })
    .is_match(&py::ignorecase(name))
}

fn api_set(name: &str) -> bool {
    static RE: std::sync::OnceLock<Regex> = std::sync::OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(?i)^(api|ext)-ms-[a-z0-9-]+\.dll\n?\z").unwrap())
        .is_match(&py::ignorecase(name))
}

/// Why a file is not a PE file this check can read: its own reason, or a field read past the end of the file
/// (Python's struct.error).
#[derive(Debug, PartialEq, Eq)]
pub struct PeError(pub String);

/// The parts of a PE file this check needs: its machine and the DLLs it imports.
pub struct Pe<'a> {
    data: &'a [u8],
    pub machine: u16,
    /// The optional header's DllCharacteristics: ASLR, high-entropy ASLR, DEP, Control Flow Guard.
    pub dll_characteristics: u16,
    pe32_plus: bool,
    directories: Vec<(u32, u32)>,
    sections: Vec<(u64, u64, u64, u64)>,
}

fn word(data: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([data[at], data[at + 1]])
}

fn dword(data: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(data[at..at + 4].try_into().unwrap_or_default())
}

/// A 32-bit field, or Python's struct.error when it lies past the end.
fn dword_checked(data: &[u8], at: usize) -> Result<u32, PeError> {
    if at + 4 > data.len() {
        return Err(PeError(format!(
            "unpack_from requires a buffer of at least {} bytes for unpacking 4 bytes at offset {at} (actual buffer size is {})",
            at + 4,
            data.len()
        )));
    }
    Ok(dword(data, at))
}

impl<'a> Pe<'a> {
    pub fn new(data: &'a [u8]) -> Result<Pe<'a>, PeError> {
        if data.len() < 64 || &data[..2] != b"MZ" {
            return Err(PeError("no MZ header".into()));
        }
        let pe = dword(data, 0x3C) as usize;
        if pe + 24 > data.len() || &data[pe..pe + 4] != b"PE\0\0" {
            return Err(PeError("no PE header".into()));
        }
        let machine = word(data, pe + 4);
        let sections = word(data, pe + 6) as usize;
        let optional_size = word(data, pe + 20) as usize;
        let optional = pe + 24;
        if optional + optional_size > data.len() || optional_size < 2 {
            return Err(PeError("the optional header is cut off".into()));
        }
        let magic = word(data, optional);
        let (dirs_at, count_at) = match magic {
            0x20B => (optional + 112, optional + 108), // PE32+
            0x10B => (optional + 96, optional + 92),   // PE32
            _ => return Err(PeError(format!("unknown optional header {magic:#x}"))),
        };
        let dll_characteristics = if optional + 72 <= data.len() {
            word(data, optional + 70)
        } else {
            0
        };
        let count = dword_checked(data, count_at)?.min(16) as usize;
        let directories = (0..count)
            .filter(|i| dirs_at + 8 * i + 8 <= optional + optional_size)
            .map(|i| (dword(data, dirs_at + 8 * i), dword(data, dirs_at + 8 * i + 4)))
            .collect();
        let table = optional + optional_size;
        let mut list = Vec::new();
        for i in 0..sections {
            let at = table + 40 * i;
            if at + 40 > data.len() {
                return Err(PeError("the section table is cut off".into()));
            }
            let vsize = dword(data, at + 8) as u64;
            let va = dword(data, at + 12) as u64;
            let raw_size = dword(data, at + 16) as u64;
            let raw_ptr = dword(data, at + 20) as u64;
            list.push((va, vsize.max(raw_size), raw_ptr, raw_size));
        }
        Ok(Pe {
            data,
            machine,
            dll_characteristics,
            pe32_plus: magic == 0x20B,
            directories,
            sections: list,
        })
    }

    pub fn offset(&self, rva: u64) -> Option<u64> {
        self.sections
            .iter()
            .find(|(va, size, _, raw_size)| *va <= rva && rva < va + size && rva - va < *raw_size)
            .map(|(va, _, raw_ptr, _)| raw_ptr + rva - va)
    }

    pub fn string(&self, rva: u64) -> Result<String, PeError> {
        let at = self
            .offset(rva)
            .ok_or_else(|| PeError("a name lies outside the file".into()))?;
        let start = (at as usize).min(self.data.len());
        let window = &self.data[start..(start + 260).min(self.data.len())];
        let end = window
            .iter()
            .position(|b| *b == 0)
            .ok_or_else(|| PeError("a name has no end".into()))?;
        Ok(window[..end]
            .iter()
            .map(|b| if b.is_ascii() { *b as char } else { '\u{fffd}' })
            .collect())
    }

    fn directory(&self, index: usize) -> (u32, u32) {
        self.directories.get(index).copied().unwrap_or((0, 0))
    }

    /// Control Flow Guard is really there: the header asks for it and the load configuration says the code was
    /// built with its checks (GuardFlags, IMAGE_GUARD_CF_INSTRUMENTED).
    fn guard_cf(&self) -> bool {
        const GUARD_CF: u16 = 0x4000;
        if self.dll_characteristics & GUARD_CF == 0 {
            return false;
        }
        let (rva, _) = self.directory(10);
        let Some(at) = self.offset(rva as u64).filter(|_| rva != 0).map(|a| a as usize) else {
            return false;
        };
        let flags_at = if self.pe32_plus { 0x90 } else { 0x58 };
        if at + flags_at + 4 > self.data.len() || (dword(self.data, at) as usize) < flags_at + 4 {
            return false;
        }
        dword(self.data, at + flags_at) & 0x100 != 0
    }

    /// The program may use hardware shadow stacks: its debug directory's extended characteristics
    /// (IMAGE_DEBUG_TYPE_EX_DLLCHARACTERISTICS) say IMAGE_DLLCHARACTERISTICS_EX_CET_COMPAT.
    fn cet_compatible(&self) -> bool {
        let (rva, size) = self.directory(6);
        let Some(at) = self.offset(rva as u64).filter(|_| rva != 0).map(|a| a as usize) else {
            return false;
        };
        (0..(size as usize / 28).min(64)).any(|i| {
            let entry = at + 28 * i;
            if entry + 28 > self.data.len() || dword(self.data, entry + 12) != 20 {
                return false;
            }
            let (len, raw) = (
                dword(self.data, entry + 16) as usize,
                dword(self.data, entry + 24) as usize,
            );
            len >= 4 && raw + 4 <= self.data.len() && dword(self.data, raw) & 1 != 0
        })
    }

    /// The exploit mitigations this program lacks (ROADMAP S.20); `name` is its file name.
    pub fn missing_mitigations(&self, name: &str) -> Vec<&'static str> {
        let mut missing = Vec::new();
        if self.dll_characteristics & 0x40 == 0 {
            missing.push("ASLR");
        }
        if self.pe32_plus && self.dll_characteristics & 0x20 == 0 {
            missing.push("high-entropy ASLR");
        }
        if self.dll_characteristics & 0x100 == 0 {
            missing.push("DEP");
        }
        if !self.guard_cf() {
            missing.push("Control Flow Guard");
        }
        let exempt = WITHOUT_CET_UPSTREAM.contains(&name.to_lowercase().as_str());
        if self.machine == 0x8664 && !exempt && !self.cet_compatible() {
            missing.push("hardware shadow stacks (CET)");
        }
        missing
    }

    /// The DLLs of the import table, then those of the delay-import table.
    pub fn imports(&self) -> Result<Vec<String>, PeError> {
        let mut names = Vec::new();
        for (index, entry_size, name_field, what) in [(1, 20, 3, "import"), (13, 32, 1, "delay-import")] {
            let (rva, _) = self.directory(index);
            if rva == 0 {
                continue;
            }
            let at = self
                .offset(rva as u64)
                .ok_or_else(|| PeError(format!("the {what} table lies outside the file")))?
                as usize;
            for i in 0..MOST_IMPORTS {
                if at + entry_size * i + entry_size > self.data.len() {
                    return Err(PeError(format!("the {what} table is cut off")));
                }
                let entry: Vec<u32> = (0..entry_size / 4)
                    .map(|k| dword(self.data, at + entry_size * i + 4 * k))
                    .collect();
                if entry.iter().all(|v| *v == 0) {
                    break;
                }
                names.push(self.string(entry[name_field] as u64)?);
            }
        }
        Ok(names)
    }
}

/// The file version a Windows program holds in its version resource (`158.0.8127.3000`): the FileVersion of the
/// fixed part (VS_FIXEDFILEINFO) of its VS_VERSIONINFO, as Explorer shows it. None when it holds none. The
/// resource is found by its key, `VS_VERSION_INFO` in UTF-16, which the fixed part follows on the next 32-bit
/// boundary; a key that no fixed part follows is passed over.
pub fn file_version(data: &[u8]) -> Option<String> {
    const SIGNATURE: [u8; 4] = 0xFEEF_04BDu32.to_le_bytes();
    let key: Vec<u8> = "VS_VERSION_INFO\0".encode_utf16().flat_map(u16::to_le_bytes).collect();
    let mut from = 0;
    while let Some(found) = data.get(from..)?.windows(key.len()).position(|w| w == key.as_slice()) {
        // the structure starts 6 bytes before its key (wLength, wValueLength, wType): 38 bytes with the key, padded
        // to 40 from its start; a file whose structure is not on a 32-bit boundary is read both ways
        let at = from + found;
        for place in [at + 34, (at + key.len()).next_multiple_of(4)] {
            if data.get(place..place + 4) == Some(&SIGNATURE[..]) && place + 16 <= data.len() {
                let (ms, ls) = (dword(data, place + 8), dword(data, place + 12));
                return Some(format!("{}.{}.{}.{}", ms >> 16, ms & 0xFFFF, ls >> 16, ls & 0xFFFF));
            }
        }
        from = at + 2;
    }
    None
}

/// The Chromium versions a program holds as text (`160.0.8195.1901`: three digits, 0, a build of four or five
/// digits, a patch), each once, in the order they first appear. A program built on `//base/version_info` without
/// a version resource (ThoronSetup.exe) holds the version of chrome/VERSION it was built with this way. A run of
/// digits and dots is read whole, so a version is never a part of a longer number.
pub fn text_versions(data: &[u8]) -> Vec<String> {
    static RUN: std::sync::OnceLock<regex::bytes::Regex> = std::sync::OnceLock::new();
    static VERSION: std::sync::OnceLock<Regex> = std::sync::OnceLock::new();
    let run = RUN.get_or_init(|| regex::bytes::Regex::new(r"[0-9][0-9.]*[0-9]").expect("a valid pattern"));
    let version =
        VERSION.get_or_init(|| Regex::new(r"^[0-9]{3}\.0\.[0-9]{4,5}\.[0-9]{1,5}$").expect("a valid pattern"));
    let mut found: Vec<String> = Vec::new();
    for m in run.find_iter(data) {
        let text = String::from_utf8_lossy(m.as_bytes());
        if version.is_match(&text) && !found.iter().any(|f| *f == text) {
            found.push(text.into_owned());
        }
    }
    found
}

/// The processor a PE file is built for (its COFF header's machine), read without the rest.
pub fn file_machine(data: &[u8]) -> Result<u16, PeError> {
    if data.len() < 64 || &data[..2] != b"MZ" {
        return Err(PeError("no MZ header".into()));
    }
    let pe = dword(data, 0x3C) as usize;
    if pe + 6 > data.len() || &data[pe..pe + 4] != b"PE\0\0" {
        return Err(PeError("no PE header".into()));
    }
    Ok(word(data, pe + 4))
}

pub fn machine_of(variant: &str) -> Result<u16, PeError> {
    let parts: Vec<&str> = variant.split('-').collect();
    if parts.len() == 3 && parts[0] == "win" {
        match parts[1] {
            "x64" => return Ok(0x8664),
            "arm64" => return Ok(0xAA64),
            _ => {}
        }
    }
    Err(PeError(format!("{variant} is not a Windows variant this check knows")))
}

/// `Path.suffix`: the name's last `.part`, empty for a name that ends with a dot or only begins with one.
pub fn suffix(path: &Path) -> String {
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    match name.rfind('.') {
        Some(at) if at > 0 && at < name.len() - 1 => name[at..].to_string(),
        _ => String::new(),
    }
}

fn name_of(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

pub fn system_names(system32: Option<&Path>) -> HashSet<String> {
    let Some(system32) = system32.filter(|p| p.is_dir()) else {
        return HashSet::new();
    };
    // a library may have another ending: bthprops.cpl (Bluetooth), winspool.drv
    let Ok(entries) = fs::read_dir(system32) else {
        return HashSet::new();
    };
    entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| [".dll", ".drv", ".exe", ".cpl", ".ocx"].contains(&suffix(p).to_lowercase().as_str()))
        .map(|p| name_of(&p).to_lowercase())
        .collect()
}

/// Why a folder could not be checked: a refusal of the check, or an error of the system reading a file, which
/// Python did not catch (`path.read_bytes()` outside the `try`).
#[derive(Debug)]
pub enum FolderError {
    Pe(PeError),
    Os(thoron_common::python::OsError),
}

/// The problems of every program and library in `folder`, and how many files were read; an error reading a file
/// is the refusal's text (the release's gate shows it so).
pub fn check_folder(folder: &Path, variant: &str, system: &HashSet<String>) -> Result<(Vec<String>, usize), PeError> {
    check_folder_full(folder, variant, system).map_err(|e| match e {
        FolderError::Pe(e) => e,
        FolderError::Os(e) => PeError(e.message),
    })
}

/// [`check_folder`], with the system's errors apart.
pub fn check_folder_full(
    folder: &Path,
    variant: &str,
    system: &HashSet<String>,
) -> Result<(Vec<String>, usize), FolderError> {
    let want = machine_of(variant).map_err(FolderError::Pe)?;
    let mut files: Vec<PathBuf> = rglob(folder)
        .into_iter()
        .filter(|p| p.is_file() && [".exe", ".dll"].contains(&suffix(p).to_lowercase().as_str()))
        .collect();
    files.sort_by_key(|p| path_key(p));
    let packaged: HashSet<String> = files.iter().map(|p| name_of(p).to_lowercase()).collect();
    let mut problems = Vec::new();
    for path in &files {
        let rel = relative(path, folder);
        let data =
            fs::read(path).map_err(|e| FolderError::Os(thoron_common::python::open_error(&e, &py::path_str(path))))?;
        let read = Pe::new(&data).and_then(|pe| {
            let missing = pe.missing_mitigations(&name_of(path));
            pe.imports().map(|imports| (pe.machine, imports, missing))
        });
        let (machine, imports, missing) = match read {
            Ok(found) => found,
            Err(e) => {
                problems.push(format!("{rel}: not a PE file this check can read ({})", e.0));
                continue;
            }
        };
        if machine != want {
            problems.push(format!(
                "{rel}: built for {}, not {}",
                machine_name(machine),
                machine_name(want)
            ));
        }
        if !missing.is_empty() {
            problems.push(mitigations_text(&rel, &missing));
        }
        for name in imports {
            let low = name.to_lowercase();
            if runtime(&low) && !packaged.contains(&low) {
                problems.push(format!(
                    "{rel}: imports {name}, Visual Studio's runtime, which a clean PC does not have"
                ));
            } else if !(packaged.contains(&low) || api_set(&low) || system.contains(&low) || runtime(&low)) {
                problems.push(format!(
                    "{rel}: imports {name}, which is neither in the package nor part of Windows"
                ));
            }
        }
    }
    Ok((problems, files.len()))
}

/// The problem line of a program without some of its exploit mitigations.
pub fn mitigations_text(file: &str, missing: &[&str]) -> String {
    format!("{file}: built without {} (ROADMAP S.20)", missing.join(", "))
}

/// Why a Windows program read from `data` may not ship for its exploit mitigations; nothing when it is no PE
/// file (the machine check says that).
pub fn mitigation_problems(file: &str, data: &[u8]) -> Vec<String> {
    match Pe::new(data) {
        Ok(pe) => {
            let missing = pe.missing_mitigations(file);
            if missing.is_empty() {
                Vec::new()
            } else {
                vec![mitigations_text(file, &missing)]
            }
        }
        Err(_) => Vec::new(),
    }
}

pub fn main(argv: &[String], out: &mut dyn Write, err: &mut dyn Write) -> i32 {
    let parser = Parser::new(
        "thoron-release pe-check",
        DOC,
        vec![
            Opt::value("--folder")
                .required()
                .help("the package's browser folder (Chrome-bin)"),
            Opt::value("--variant")
                .required()
                .help("win-x64-avx2, win-x64-sse4 or win-arm64-armv8"),
            Opt::value("--system32"),
        ],
    );
    let a = match parser.parse(argv) {
        Ok(a) => a,
        Err(stop) => return stop.write(out, err),
    };
    let system32 = match a.get("--system32") {
        Some(path) => PathBuf::from(path),
        None => {
            let root = std::env::var_os("SystemRoot")
                .map(PathBuf::from)
                .unwrap_or_else(|| PathBuf::from(r"C:\Windows"));
            root.join("System32")
        }
    };
    let folder = PathBuf::from(a.get("--folder").unwrap_or_default());
    let found = check_folder_full(
        &folder,
        a.get("--variant").unwrap_or_default(),
        &system_names(Some(&system32)),
    );
    let (problems, count) = match found {
        Ok(found) => found,
        Err(FolderError::Pe(e)) => {
            let _ = writeln!(err, "pe check: {}", e.0);
            return 2;
        }
        // an OSError Python did not catch: its traceback's last line, exit status 1
        Err(FolderError::Os(e)) => {
            let _ = writeln!(err, "{e}");
            return 1;
        }
    };
    for problem in &problems {
        let _ = writeln!(err, "pe check: {problem}");
    }
    let verdict = if problems.is_empty() {
        "OK".to_string()
    } else {
        format!("{} problem(s)", problems.len())
    };
    let _ = writeln!(out, "pe check: {count} programs and libraries, {verdict}");
    if problems.is_empty() {
        0
    } else {
        1
    }
}
