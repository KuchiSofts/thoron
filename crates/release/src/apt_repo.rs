// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

#![doc = include_str!("doc/apt_repo.txt")]

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use thoron_common::{deflate, sha256, sha512, tar, xz};

use crate::elf_check::{self, lstrip_dot_slash};
use crate::{py, run};
use thoron_common::pyargs::{Opt, Parser};

pub const DOC: &str = include_str!("doc/apt_repo.txt");

pub const PACKAGE: &str = "thoron-browser";
pub const SSE4_PACKAGE: &str = "thoron-browser-sse4";
pub const TAG: &str = "apt";
pub const KEYRING: &str = "thoron-archive-keyring.gpg";
pub const KEYRING_PATH: &str = "/usr/share/keyrings/thoron-archive-keyring.gpg";
pub const DEFAULT_VALID_DAYS: i64 = 30;
/// variant -> package name (the variants of `thoron-release release`)
pub const PACKAGES: &[(&str, &str)] = &[
    ("linux-x64-avx2", PACKAGE),
    ("linux-x64-sse4", SSE4_PACKAGE),
    ("linux-arm64-armv8", PACKAGE),
];
pub const INDEX_FILES: &[&str] = &["Packages", "Packages.gz"];

/// A refusal or a failure of the repository (Python's AptError), or an error of Python's own under the tool.
#[derive(Debug, PartialEq, Eq)]
pub enum AptError {
    Apt(String),
    /// An error of a file, an archive or a decoding: its class as Python's traceback names it
    /// (`FileNotFoundError`, `KeyError`, `tools.release.elf_check.ElfError`, `_lzma.LZMAError`, ...) and `str()`
    /// of it. `resign` caught the OSErrors and KeyErrors (and said only their text); `build` caught none of them.
    Other {
        class: String,
        text: String,
    },
}

impl AptError {
    fn other(class: &str, text: impl Into<String>) -> AptError {
        AptError::Other {
            class: class.to_string(),
            text: text.into(),
        }
    }

    /// An error of the system as Python raised it.
    fn os(error: thoron_common::python::OsError) -> AptError {
        AptError::other(error.class, error.message)
    }

    /// A KeyError: its text is the key's repr.
    fn key(name: &str) -> AptError {
        AptError::other("KeyError", py::repr(name))
    }

    /// A program that could not be started (subprocess.run's OSError).
    fn spawn(text: String) -> AptError {
        let line = run::exception_line(&text);
        let class = line.strip_suffix(&format!(": {text}")).unwrap_or("OSError").to_string();
        AptError::Other { class, text }
    }

    /// The last line of Python's traceback for this error.
    pub fn traceback_line(&self) -> String {
        match self {
            AptError::Apt(text) => format!("tools.release.apt_repo.AptError: {text}"),
            AptError::Other { class, text } if text.is_empty() => class.clone(),
            AptError::Other { class, text } => format!("{class}: {text}"),
        }
    }

    /// Whether it is an OSError (gzip.BadGzipFile is one).
    pub fn is_os_error(&self) -> bool {
        matches!(self, AptError::Other { class, .. } if [
            "OSError",
            "FileNotFoundError",
            "PermissionError",
            "FileExistsError",
            "NotADirectoryError",
            "IsADirectoryError",
            "gzip.BadGzipFile",
        ]
        .contains(&class.as_str()))
    }

    /// Whether `resign` caught it (`except (AptError, OSError, KeyError)`).
    pub fn caught_by_resign(&self) -> bool {
        match self {
            AptError::Apt(_) => true,
            AptError::Other { class, .. } => self.is_os_error() || class == "KeyError",
        }
    }

    /// Whether it is a ValueError of Python's (ElfError, a decoding), which the release script's main caught.
    pub fn is_value_error(&self) -> bool {
        matches!(self, AptError::Other { class, .. } if [
            "tools.release.elf_check.ElfError",
            "ValueError",
            "UnicodeDecodeError",
            "UnicodeEncodeError",
        ]
        .contains(&class.as_str()))
    }
}

impl std::fmt::Display for AptError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            AptError::Apt(text) | AptError::Other { text, .. } => f.write_str(text),
        }
    }
}

fn apt<T>(text: impl Into<String>) -> Result<T, AptError> {
    Err(AptError::Apt(text.into()))
}

impl From<elf_check::ElfError> for AptError {
    fn from(e: elf_check::ElfError) -> AptError {
        match e {
            elf_check::ElfError::Elf(text) => AptError::other("tools.release.elf_check.ElfError", text),
            // the text of a ValueError of Python's own names its class already
            elf_check::ElfError::Uncaught(text) => match text.split_once(": ") {
                Some((class, rest)) => AptError::other(class, rest),
                None => AptError::other(&text, ""),
            },
        }
    }
}

/// `data.decode("utf-8")`: Python's UnicodeDecodeError when it is not UTF-8.
fn utf8(data: &[u8]) -> Result<String, AptError> {
    py::decode(data).map_err(|text| AptError::other("UnicodeDecodeError", text))
}

/// `gzip.decompress(data)` with Python's errors.
fn gunzip(data: &[u8]) -> Result<Vec<u8>, AptError> {
    let read = thoron_common::py_gzip::decompress(data);
    match read.stop {
        None => Ok(read.data),
        Some(stop) => Err(AptError::other(stop.class(), stop.text())),
    }
}

/// The fields of a control stanza, in order.
pub type Fields = Vec<(String, String)>;

fn field<'a>(fields: &'a Fields, name: &str) -> Option<&'a str> {
    // as `dict(fields)` reads them: a field given twice has its last value
    fields.iter().rev().find(|(n, _)| n == name).map(|(_, v)| v.as_str())
}

// ----- the .deb (an ar archive: debian-binary, control.tar.*, data.tar.*) ------------------------------------

/// An `ar` archive of `members`; as Python's `.encode("ascii")` and `assert len(header) == 60` did, a member name
/// that is not ASCII (a byte of 0x80 or more of the input .deb, read as U+FFFD) and a header that is not 60 bytes
/// are errors Python did not catch, and nothing is written.
fn ar(members: &[(String, Vec<u8>)], mtime: i64) -> Result<Vec<u8>, AptError> {
    let mut out = b"!<arch>\n".to_vec();
    for (name, data) in members {
        let header = format!(
            "{name:<16}{mtime:<12}{:<6}{:<6}{:<8}{:<10}`\n",
            0,
            0,
            "100644",
            data.len()
        );
        if let Some(error) = ascii_error(&header) {
            return Err(AptError::other("UnicodeEncodeError", error));
        }
        if header.len() != 60 {
            return Err(AptError::other("AssertionError", ""));
        }
        out.extend(header.into_bytes());
        out.extend(data);
        if data.len() % 2 == 1 {
            out.push(b'\n');
        }
    }
    Ok(out)
}

/// Python's UnicodeEncodeError of `text.encode("ascii")`, for its first run of characters that are not ASCII.
fn ascii_error(text: &str) -> Option<String> {
    let chars: Vec<char> = text.chars().collect();
    let start = chars.iter().position(|c| !c.is_ascii())?;
    let end = start + chars[start..].iter().take_while(|c| !c.is_ascii()).count();
    let what = if end - start == 1 {
        // UnicodeEncodeError.__str__ writes the character as an escape, never as itself
        let c = chars[start] as u32;
        let escape = match c {
            0..=0xff => format!("\\x{c:02x}"),
            0x100..=0xffff => format!("\\u{c:04x}"),
            _ => format!("\\U{c:08x}"),
        };
        format!("character '{escape}' in position {start}")
    } else {
        format!("characters in position {start}-{}", end - 1)
    };
    Some(format!("'ascii' codec can't encode {what}: ordinal not in range(128)"))
}

/// A control.tar member as a plain tar (its members are read by `tar_members`).
fn control_tar(member_name: &str, data: &[u8]) -> Result<Vec<u8>, AptError> {
    let raw = if member_name.ends_with(".xz") {
        xz::decompress(data).map_err(|e| AptError::other("_lzma.LZMAError", e.to_string()))?
    } else if member_name.ends_with(".gz") {
        gunzip(data)?
    } else {
        data.to_vec()
    };
    if member_name.ends_with(".zst") {
        return apt("control.tar.zst: this tool reads xz, gzip or plain tar");
    }
    Ok(raw)
}

/// The members of a plain tar, each with its data.
fn tar_members(raw: &[u8]) -> Result<Vec<(tar::Header, &[u8])>, AptError> {
    tar::members(raw).map_err(|e| AptError::other("tarfile.ReadError", e.to_string()))
}

/// A control stanza as (field, value) in order; a value's continuation lines are kept as they are.
pub fn parse_fields(text: &str) -> Result<Fields, AptError> {
    let mut fields: Fields = Vec::new();
    for line in py::splitlines(text) {
        if py::strip(line).is_empty() {
            continue;
        }
        if (line.starts_with(' ') || line.starts_with('\t')) && !fields.is_empty() {
            if let Some(last) = fields.last_mut() {
                last.1.push('\n');
                last.1.push_str(line);
            }
        } else if let Some((name, value)) = line.split_once(':') {
            fields.push((py::strip(name).to_string(), py::strip(value).to_string()));
        } else {
            let start: String = line.chars().take(60).collect();
            return apt(format!("a control line that is not a field: {}", py::repr(&start)));
        }
    }
    Ok(fields)
}

pub fn format_fields(fields: &Fields) -> String {
    fields
        .iter()
        .map(|(name, value)| format!("{name}: {value}\n"))
        .collect()
}

pub fn control_of(deb: &[u8]) -> Result<Fields, AptError> {
    // the members one by one, as Python's generator: what follows the control file is never read
    for found in elf_check::ArMembers::new(deb) {
        let (name, member) = found?;
        if name.starts_with("control.tar") {
            let raw = control_tar(&name, &member)?;
            for (item, data) in tar_members(&raw)? {
                if item.is_file() && lstrip_dot_slash(&item.name) == "control" {
                    let text = utf8(data)?;
                    return parse_fields(&text);
                }
            }
        }
    }
    apt("the .deb has no control file")
}

fn first_word(part: &str) -> &str {
    py::split(part).first().copied().unwrap_or("")
}

pub fn relations(value: &str, add: &[&str]) -> String {
    let mut have: Vec<String> = value
        .split(',')
        .map(py::strip)
        .filter(|p| !p.is_empty())
        .map(String::from)
        .collect();
    for name in add {
        if !have.iter().any(|part| first_word(part) == *name) {
            have.push(name.to_string());
        }
    }
    have.join(", ")
}

/// The seconds since 1970 now (UTC).
fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// The .deb as the release publishes it: the package named for its variant, conflicting with (and replacing) the
/// other x64 build. Only the control file changes; the program files are byte for byte the build's.
pub fn variant_deb(deb: &[u8], variant: &str) -> Result<Vec<u8>, AptError> {
    let Some(&(_, name)) = PACKAGES.iter().find(|(v, _)| *v == variant) else {
        return apt(format!("no package name for the variant {}", py::repr(variant)));
    };
    // the two x64 builds exclude each other; the ARM64 one is of another architecture
    let others: Vec<&str> = if variant == "linux-arm64-armv8" {
        Vec::new()
    } else {
        vec![if name == PACKAGE { SSE4_PACKAGE } else { PACKAGE }]
    };
    let members = elf_check::ar_members(deb)?;
    if members.first().map(|m| m.0.as_str()) != Some("debian-binary") || members.len() != 3 {
        return apt("not a .deb of three members (debian-binary, control.tar, data.tar)");
    }
    let fields = control_of(deb)?;
    let named = field(&fields, "Package") == Some(name);
    let related = others.iter().all(|other| {
        ["Conflicts", "Replaces"].iter().all(|rel| {
            field(&fields, rel)
                .unwrap_or("")
                .split(',')
                .filter(|p| !py::strip(p).is_empty())
                .any(|p| first_word(p) == *other)
        })
    });
    if named && related {
        return Ok(deb.to_vec()); // the release's own .deb, named already: the same file in the release and the repository
    }
    let mut out = Vec::new();
    for (member_name, data) in members {
        if !member_name.starts_with("control.tar") {
            out.push((member_name, data));
            continue;
        }
        let raw = control_tar(&member_name, &data)?;
        let mut new = tar::Writer::new(Vec::new(), tar::Format::Gnu);
        for (mut item, item_data) in tar_members(&raw)? {
            let mut content = if item.is_file() { Some(item_data.to_vec()) } else { None };
            if item.is_file() && lstrip_dot_slash(&item.name) == "control" {
                let text = utf8(content.as_deref().unwrap_or_default())?;
                let mut changed: Fields = Vec::new();
                for (f, value) in parse_fields(&text)? {
                    let value = match f.as_str() {
                        "Package" => name.to_string(),
                        "Conflicts" | "Replaces" => relations(&value, &others),
                        _ => value,
                    };
                    changed.push((f, value));
                }
                for f in ["Conflicts", "Replaces"] {
                    if !others.is_empty() && !changed.iter().any(|(n, _)| n == f) {
                        changed.push((f.to_string(), others.join(", ")));
                    }
                }
                let text = format_fields(&changed).into_bytes();
                item.size = text.len() as u64;
                content = Some(text);
            }
            match &content {
                Some(content) => new.add_data(&item, content),
                None => new.add(&item),
            }
            .map_err(|e| AptError::other("OSError", e.to_string()))?;
        }
        let tarred = new.finish().map_err(|e| AptError::other("OSError", e.to_string()))?;
        out.push((
            "control.tar.xz".to_string(),
            xz::compress(&tarred, 9).map_err(|e| AptError::other("_lzma.LZMAError", e.to_string()))?,
        ));
    }
    ar(&out, now())
}

pub fn deb_name(fields: &Fields) -> Result<String, AptError> {
    let get = |name: &str| field(fields, name).ok_or_else(|| AptError::key(name));
    Ok(format!(
        "{}_{}_{}.deb",
        get("Package")?,
        get("Version")?,
        get("Architecture")?
    ))
}

// ----- the repository's index and its Release ----------------------------------------------------------------

pub fn packages_stanza(deb: &[u8], filename: &str) -> Result<String, AptError> {
    let mut fields: Fields = control_of(deb)?
        .into_iter()
        .filter(|(n, _)| !["Filename", "Size", "MD5sum", "SHA256", "SHA512"].contains(&n.as_str()))
        .collect();
    fields.push(("Filename".into(), format!("{TAG}/{filename}")));
    fields.push(("Size".into(), deb.len().to_string()));
    fields.push(("SHA256".into(), sha256::hex(&sha256::digest(deb))));
    fields.push(("SHA512".into(), sha512::hex(&sha512::digest(deb))));
    Ok(format_fields(&fields))
}

/// `datetime.strftime("%a, %d %b %Y %H:%M:%S UTC")` of a time in seconds since 1970.
pub fn stamp(seconds: i64) -> String {
    const DAYS: [&str; 7] = ["Thu", "Fri", "Sat", "Sun", "Mon", "Tue", "Wed"];
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    let [y, m, d, hh, mm, ss] = crate::zip::date_time(seconds);
    let day = DAYS[seconds.div_euclid(86400).rem_euclid(7) as usize];
    format!(
        "{day}, {d:02} {} {y:04} {hh:02}:{mm:02}:{ss:02} UTC",
        MONTHS[(m - 1) as usize]
    )
}

pub fn release_text(files: &[(String, Vec<u8>)], architectures: &[String], now: i64, valid_days: i64) -> String {
    let mut arches: Vec<&String> = architectures.iter().collect();
    arches.sort();
    arches.dedup();
    // the suite is the folder the source names (`apt/`): apt warns when a flat repository's index names another
    // one, or none
    let mut lines = vec![
        "Origin: Thoron".to_string(),
        "Label: Thoron".into(),
        format!("Suite: {TAG}/"),
        format!(
            "Architectures: {}",
            arches.iter().map(|a| a.as_str()).collect::<Vec<_>>().join(" ")
        ),
        format!("Date: {}", stamp(now)),
        format!("Valid-Until: {}", stamp(now + valid_days * 86400)),
        "Acquire-By-Hash: no".into(),
        "Description: Thoron, signed by the owner's APT key".into(),
    ];
    let mut sorted: Vec<&(String, Vec<u8>)> = files.iter().collect();
    sorted.sort_by(|a, b| a.0.cmp(&b.0));
    for algo in ["SHA256", "SHA512"] {
        lines.push(format!("{algo}:"));
        for (name, data) in &sorted {
            let digest = if algo == "SHA256" {
                sha256::hex(&sha256::digest(data))
            } else {
                sha512::hex(&sha512::digest(data))
            };
            lines.push(format!(" {digest} {:>10} {name}", data.len()));
        }
    }
    lines.join("\n") + "\n"
}

/// True for the GnuPG of Git for Windows: a POSIX program, to which C:/x is a relative path.
fn posix_gpg() -> bool {
    cfg!(windows)
        && run::which("gpg")
            .and_then(|p| p.parent().map(|d| d.join("msys-2.0.dll").is_file()))
            .unwrap_or(false)
}

/// A path as the gpg found takes it: /c/x for Git's GnuPG, the path itself for any other.
pub fn gnupg_path(path: &Path) -> String {
    let absolute = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
    let text = py::path_str(&absolute).replace('\\', "/");
    let bytes = text.as_bytes();
    if posix_gpg() && bytes.len() > 2 && bytes[1] == b':' {
        return format!("/{}{}", text[..1].to_lowercase(), &text[2..]);
    }
    text
}

/// InRelease (clear-signed) and Release.gpg (detached, armoured), with gpg and the key in `gnupg_home`.
pub fn sign(release: &[u8], gnupg_home: &Path, key: &str) -> Result<(Vec<u8>, Vec<u8>), AptError> {
    let base: Vec<String> = [
        "gpg",
        "--homedir",
        &gnupg_path(gnupg_home),
        "--batch",
        "--yes",
        "--no-tty",
        "--local-user",
        key,
        "--digest-algo",
        "SHA512",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    let mut made = Vec::new();
    for extra in [vec!["--clearsign"], vec!["--armor", "--detach-sign"]] {
        let mut line = base.clone();
        line.extend(extra.iter().map(|s| s.to_string()));
        made.push(run::output(&line, Some(release)).map_err(AptError::spawn)?);
    }
    for done in &made {
        if !done.ok() || done.stdout.is_empty() {
            let said = run::text(&done.stderr);
            let chars: Vec<char> = said.chars().collect();
            let tail: String = chars[chars.len().saturating_sub(300)..].iter().collect();
            return apt(format!("gpg could not sign: {tail}"));
        }
    }
    let detached = made.pop().map(|d| d.stdout).unwrap_or_default();
    let inrelease = made.pop().map(|d| d.stdout).unwrap_or_default();
    Ok((inrelease, detached))
}

pub fn public_keyring(gnupg_home: &Path, key: &str) -> Result<Vec<u8>, AptError> {
    let line: Vec<String> = ["gpg", "--homedir", &gnupg_path(gnupg_home), "--batch", "--export", key]
        .iter()
        .map(|s| s.to_string())
        .collect();
    let done = run::output(&line, None).map_err(AptError::spawn)?;
    if !done.ok() || done.stdout.is_empty() {
        return apt("gpg could not export the public key");
    }
    Ok(done.stdout)
}

fn write_file(path: &Path, data: &[u8]) -> Result<(), AptError> {
    fs::write(path, data).map_err(|e| AptError::os(thoron_common::python::open_error(&e, &py::path_str(path))))
}

fn read_file(path: &Path) -> Result<Vec<u8>, AptError> {
    fs::read(path).map_err(|e| AptError::os(thoron_common::python::open_error(&e, &py::path_str(path))))
}

/// The repository's files in `out` (empty or missing): the packages named for their variants, the index, Release,
/// InRelease, Release.gpg and the public keyring for `Signed-By`.
pub fn build(
    debs: &[(PathBuf, String)],
    out: &Path,
    gnupg_home: &Path,
    key: &str,
    valid_days: i64,
    at: Option<i64>,
) -> Result<Vec<PathBuf>, AptError> {
    if out.exists() && fs::read_dir(out).map(|mut d| d.next().is_some()).unwrap_or(false) {
        return apt(format!("{} is not empty", py::path_str(out)));
    }
    if !(1..=90).contains(&valid_days) {
        return apt("--valid-days is 1 to 90: an index that never expires can be served again for good");
    }
    fs::create_dir_all(out).map_err(|e| AptError::os(thoron_common::python::os_error(&e, &py::path_str(out))))?;
    let now = at.unwrap_or_else(now);
    let (mut stanzas, mut architectures, mut written, mut seen) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    for (path, variant) in debs {
        let data = variant_deb(&read_file(path)?, variant)?;
        let fields = control_of(&data)?;
        let name = deb_name(&fields)?;
        let package = field(&fields, "Package").unwrap_or("").to_string();
        let architecture = field(&fields, "Architecture").unwrap_or("").to_string();
        if seen.contains(&(package.clone(), architecture.clone())) {
            return apt(format!("two packages {package} for {architecture}"));
        }
        seen.push((package, architecture.clone()));
        write_file(&out.join(&name), &data)?;
        written.push(out.join(&name));
        stanzas.push(packages_stanza(&data, &name)?);
        architectures.push(architecture);
    }
    let packages = stanzas.join("\n").into_bytes();
    let index = vec![
        ("Packages".to_string(), packages.clone()),
        ("Packages.gz".to_string(), deflate::gzip(&packages)),
    ];
    let release = release_text(&index, &architectures, now, valid_days).into_bytes();
    let (inrelease, detached) = sign(&release, gnupg_home, key)?;
    let mut files = index;
    files.push(("Release".into(), release));
    files.push(("InRelease".into(), inrelease));
    files.push(("Release.gpg".into(), detached));
    files.push((KEYRING.into(), public_keyring(gnupg_home, key)?));
    for (name, data) in &files {
        write_file(&out.join(name), data)?;
        written.push(out.join(name));
    }
    Ok(written)
}

/// A new Release, InRelease and Release.gpg for the repository in `folder`, its packages and index as they are:
/// before the index's Valid-Until passes when no new version came (the index is checked against the packages
/// first).
pub fn resign(
    folder: &Path,
    gnupg_home: &Path,
    key: &str,
    valid_days: i64,
    at: Option<i64>,
) -> Result<Vec<PathBuf>, AptError> {
    if !(1..=90).contains(&valid_days) {
        return apt("--valid-days is 1 to 90");
    }
    let packages = read_file(&folder.join("Packages"))?;
    let packed = read_file(&folder.join("Packages.gz"))?;
    if gunzip(&packed)? != packages {
        return apt("Packages.gz is not Packages");
    }
    let mut architectures = Vec::new();
    let text = utf8(&packages)?;
    for stanza in text.split("\n\n") {
        if py::strip(stanza).is_empty() {
            continue;
        }
        let fields = parse_fields(stanza)?;
        let filename = field(&fields, "Filename").ok_or_else(|| AptError::key("Filename"))?;
        let deb = folder.join(filename.split_once('/').map(|(_, rest)| rest).unwrap_or(filename));
        let sha = field(&fields, "SHA256").ok_or_else(|| AptError::key("SHA256"))?;
        let same = deb.is_file() && sha256::hex(&sha256::digest(&read_file(&deb)?)) == sha;
        if !same {
            let name = deb
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            return apt(format!("{name} is missing or not the one the index names"));
        }
        architectures.push(
            field(&fields, "Architecture")
                .ok_or_else(|| AptError::key("Architecture"))?
                .to_string(),
        );
    }
    let now = at.unwrap_or_else(now);
    let index = vec![("Packages".to_string(), packages), ("Packages.gz".to_string(), packed)];
    let release = release_text(&index, &architectures, now, valid_days).into_bytes();
    let (inrelease, detached) = sign(&release, gnupg_home, key)?;
    let keyring = public_keyring(gnupg_home, key)?;
    let mut written = Vec::new();
    for (name, data) in [
        ("Release", release),
        ("InRelease", inrelease),
        ("Release.gpg", detached),
        (KEYRING, keyring),
    ] {
        write_file(&folder.join(name), &data)?;
        written.push(folder.join(name));
    }
    Ok(written)
}

/// The person's /etc/apt/sources.list.d/thoron.sources (deb822): the flat repository, its keyring only.
pub fn sources_text(repo: &str) -> String {
    format!(
        "Types: deb\nURIs: https://github.com/{repo}/releases/download/\nSuites: {TAG}/\nSigned-By: {KEYRING_PATH}\n"
    )
}

const COMMANDS: &[(&str, &str)] = &[
    ("build", ""),
    ("resign", "sign the same repository again before its index expires"),
    ("sources", ""),
];

pub fn main(argv: &[String], out: &mut dyn Write, err: &mut dyn Write) -> i32 {
    let prog = "thoron-release apt-repo";
    let parser = Parser::with_commands(prog, DOC, "command", COMMANDS, |command: &str| match command {
        "build" => vec![
            Opt::append("--deb")
                .required()
                .help("a release .deb; its variant is read from its name (thoron-<version>-<variant>.deb)"),
            Opt::value("--out").required(),
            Opt::value("--gnupg-home").required(),
            Opt::value("--key").required().help("the signing key's fingerprint"),
            Opt::value("--valid-days").int(),
        ],
        "resign" => vec![
            Opt::value("--repo")
                .required()
                .help("the repository's folder (as build wrote it)"),
            Opt::value("--gnupg-home").required(),
            Opt::value("--key").required(),
            Opt::value("--valid-days").int(),
        ],
        _ => vec![Opt::value("--repo").required()],
    });
    let a = match parser.parse(argv) {
        Ok(a) => a,
        Err(stop) => return stop.write(out, err),
    };
    let command = a.get("command").unwrap_or_default().to_string();
    let get = |name: &str| a.get(name).unwrap_or_default().to_string();
    let valid_days = a.int("--valid-days").unwrap_or(DEFAULT_VALID_DAYS);
    let say = |out: &mut dyn Write, written: &[PathBuf]| {
        for f in written {
            let _ = writeln!(
                out,
                "{}",
                f.file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default()
            );
        }
    };
    match command.as_str() {
        "sources" => {
            let _ = write!(out, "{}", sources_text(&get("--repo")));
            0
        }
        "resign" => {
            match resign(
                Path::new(&get("--repo")),
                Path::new(&get("--gnupg-home")),
                &get("--key"),
                valid_days,
                None,
            ) {
                Ok(written) => {
                    say(out, &written);
                    0
                }
                // resign caught AptError, OSError and KeyError; anything else was a traceback
                Err(e) if e.caught_by_resign() => {
                    let _ = writeln!(err, "apt_repo: {e}");
                    1
                }
                Err(e) => {
                    let _ = writeln!(err, "{}", e.traceback_line());
                    1
                }
            }
        }
        _ => {
            let mut debs = Vec::new();
            for path in a.list("--deb").into_iter().map(PathBuf::from) {
                let name = path
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default();
                let Some((variant, _)) = PACKAGES.iter().find(|(v, _)| name.ends_with(&format!("-{v}.deb"))) else {
                    let _ = writeln!(
                        err,
                        "apt_repo: {name} names no variant (thoron-<version>-<variant>.deb)"
                    );
                    return 2;
                };
                debs.push((path, variant.to_string()));
            }
            match build(
                &debs,
                Path::new(&get("--out")),
                Path::new(&get("--gnupg-home")),
                &get("--key"),
                valid_days,
                None,
            ) {
                Ok(written) => {
                    say(out, &written);
                    0
                }
                Err(AptError::Apt(text)) => {
                    let _ = writeln!(err, "apt_repo: {text}");
                    1
                }
                // build caught only AptError
                Err(e) => {
                    let _ = writeln!(err, "{}", e.traceback_line());
                    1
                }
            }
        }
    }
}
