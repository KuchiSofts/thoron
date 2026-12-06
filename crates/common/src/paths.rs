// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! Paths as Python gives them: `str(Path(text))`, `Path.name`, `Path.as_posix()`, `Path.as_uri()`,
//! `Path.resolve()`, `Path.glob()` and the order `sorted()` puts paths in, `Path.home()`, and `os.path`'s join,
//! normpath, abspath and relpath.

use std::fs;
use std::path::{Component, Path, PathBuf};

use crate::python::quote_from_bytes;

/// The separator of this system's paths.
pub const SEP: char = if cfg!(windows) { '\\' } else { '/' };

/// `path` made absolute, with its links followed as far as it exists (Python's `Path.resolve()`).
pub fn resolve(path: &Path) -> PathBuf {
    let Ok(absolute) = std::path::absolute(path) else {
        return path.to_path_buf();
    };
    let mut out = PathBuf::new();
    let mut exists = true;
    for part in absolute.components() {
        match part {
            Component::Prefix(_) | Component::RootDir => out.push(part.as_os_str()),
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            Component::Normal(name) => {
                out.push(name);
                if exists {
                    match fs::canonicalize(&out) {
                        Ok(real) => out = plain(real),
                        Err(_) => exists = false,
                    }
                }
            }
        }
    }
    out
}

/// A path without Windows' `\\?\` prefix, as people write it.
pub fn plain(path: PathBuf) -> PathBuf {
    #[cfg(windows)]
    {
        let text = path.to_string_lossy();
        if let Some(rest) = text.strip_prefix(r"\\?\UNC\") {
            return PathBuf::from(format!(r"\\{rest}"));
        }
        if let Some(rest) = text.strip_prefix(r"\\?\") {
            if rest.as_bytes().get(1) == Some(&b':') {
                return PathBuf::from(rest);
            }
        }
    }
    path
}

/// `os.path.abspath`: absolute and without `.` and `..`, links not followed.
pub fn abspath(path: &Path) -> PathBuf {
    let joined = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()
            .map(|cwd| cwd.join(path))
            .unwrap_or_else(|_| path.to_path_buf())
    };
    let mut out = PathBuf::new();
    for part in joined.components() {
        match part {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

/// `path.resolve().as_uri()`: a `file:` URI, every byte but letters, digits and `_.-~/` written as %XX.
pub fn file_uri(path: &Path) -> String {
    as_uri(&resolve(path))
}

/// A path taken apart as pathlib takes it: drive, root and the names after them (no empty ones, no `.`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Parts {
    pub drive: String,
    pub root: String,
    pub tail: Vec<String>,
}

/// `ntpath.splitroot`: drive, root and the rest of a Windows path.
pub fn nt_splitroot(p: &str) -> (String, String, String) {
    let norm = p.replace('/', "\\");
    let b = norm.as_bytes();
    if b.first() == Some(&b'\\') {
        if b.get(1) == Some(&b'\\') {
            let start = if norm.get(..8).is_some_and(|s| s.eq_ignore_ascii_case("\\\\?\\UNC\\")) {
                8
            } else {
                2
            };
            let Some(index) = norm[start..].find('\\').map(|i| i + start) else {
                return (p.to_string(), String::new(), String::new());
            };
            let Some(index2) = norm[index + 1..].find('\\').map(|i| i + index + 1) else {
                return (p.to_string(), String::new(), String::new());
            };
            return (
                p[..index2].to_string(),
                p[index2..index2 + 1].to_string(),
                p[index2 + 1..].to_string(),
            );
        }
        return (String::new(), p[..1].to_string(), p[1..].to_string());
    }
    let second_is_colon = p.char_indices().nth(1).is_some_and(|(_, c)| c == ':');
    if second_is_colon {
        let after = p.char_indices().nth(2).map_or(p.len(), |(i, _)| i);
        let drive = &p[..after];
        let rest = &p[after..];
        if rest.starts_with(['\\', '/']) {
            return (drive.to_string(), rest[..1].to_string(), rest[1..].to_string());
        }
        return (drive.to_string(), String::new(), rest.to_string());
    }
    (String::new(), String::new(), p.to_string())
}

/// `posixpath.splitroot`.
pub fn posix_splitroot(p: &str) -> (String, String, String) {
    if !p.starts_with('/') {
        (String::new(), String::new(), p.to_string())
    } else if !p[1..].starts_with('/') || p[2..].starts_with('/') {
        (String::new(), "/".to_string(), p.trim_start_matches('/').to_string())
    } else {
        (String::new(), "//".to_string(), p[2..].to_string())
    }
}

/// `text` parsed as a `PureWindowsPath` (`windows`) or a `PurePosixPath`.
pub fn parse_as(text: &str, windows: bool) -> Parts {
    if text.is_empty() {
        return Parts {
            drive: String::new(),
            root: String::new(),
            tail: Vec::new(),
        };
    }
    let (sep, text) = if windows {
        ('\\', text.replace('/', "\\"))
    } else {
        ('/', text.to_string())
    };
    let (drive, mut root, rel) = if windows {
        nt_splitroot(&text)
    } else {
        posix_splitroot(&text)
    };
    if windows && root.is_empty() && drive.starts_with(sep) && !drive.ends_with(sep) {
        let count = drive.split(sep).count();
        let third = drive.split(sep).nth(2).unwrap_or("");
        if (count == 4 && third != "?" && third != ".") || count == 6 {
            root = sep.to_string();
        }
    }
    let tail = rel
        .split(sep)
        .filter(|x| !x.is_empty() && *x != ".")
        .map(str::to_string)
        .collect();
    Parts { drive, root, tail }
}

/// `text` parsed as a path of this system.
pub fn parse(text: &str) -> Parts {
    parse_as(text, cfg!(windows))
}

/// `str(PureWindowsPath(text))` or `str(PurePosixPath(text))`.
pub fn str_as(text: &str, windows: bool) -> String {
    let parts = parse_as(text, windows);
    let sep = if windows { "\\" } else { "/" };
    let out = if !parts.drive.is_empty() || !parts.root.is_empty() {
        format!("{}{}{}", parts.drive, parts.root, parts.tail.join(sep))
    } else if windows
        && parts
            .tail
            .first()
            .is_some_and(|first| !nt_splitroot(first).0.is_empty())
    {
        format!(".{sep}{}", parts.tail.join(sep))
    } else {
        parts.tail.join(sep)
    };
    if out.is_empty() {
        ".".to_string()
    } else {
        out
    }
}

/// `str(Path(text))` on this system: separators made one (`\` on Windows), `.` parts and a trailing separator
/// dropped, the empty path as `.`.
pub fn path_str(text: &str) -> String {
    str_as(text, cfg!(windows))
}

/// `str(Path(path))`.
pub fn display(path: &Path) -> String {
    path_str(&path.to_string_lossy())
}

/// `Path(text).as_posix()`.
pub fn as_posix(text: &str) -> String {
    let shown = path_str(text);
    if cfg!(windows) {
        shown.replace('\\', "/")
    } else {
        shown
    }
}

/// `Path(text).name`: the last name, or nothing.
pub fn name(text: &str) -> String {
    parse(text).tail.pop().unwrap_or_default()
}

/// `PurePosixPath(text).name`.
pub fn posix_name(text: &str) -> String {
    parse_as(text, false).tail.pop().unwrap_or_default()
}

/// `Path(text).stem`: the name without its last suffix.
pub fn stem(text: &str) -> String {
    let name = name(text);
    match name.rfind('.') {
        Some(i) if i > 0 && i < name.len() - 1 => name[..i].to_string(),
        _ => name,
    }
}

/// `path.as_uri()` for an absolute path: `file:///C:/a%20b/c` on Windows, `file:///a%20b/c` elsewhere.
pub fn as_uri(path: &Path) -> String {
    #[cfg(unix)]
    let bytes = std::os::unix::ffi::OsStrExt::as_bytes(path.as_os_str()).to_vec();
    #[cfg(not(unix))]
    let bytes = path.to_string_lossy().into_owned().into_bytes();
    let text = String::from_utf8_lossy(&bytes).into_owned();
    if cfg!(windows) {
        let parts = parse(&text);
        let posix = as_posix(&text);
        if parts.drive.chars().count() == 2 && parts.drive.ends_with(':') {
            let rest = &posix[parts.drive.len()..];
            return format!("file:///{}{}", parts.drive, quote_from_bytes(rest.as_bytes(), "/"));
        }
        if !parts.drive.is_empty() {
            return format!("file:{}", quote_from_bytes(posix.as_bytes(), "/"));
        }
        return format!("file://{}", quote_from_bytes(posix.as_bytes(), "/"));
    }
    let shown = path_str(&text);
    let shown_bytes = if shown == text { bytes } else { shown.into_bytes() };
    format!("file://{}", quote_from_bytes(&shown_bytes, "/"))
}

/// `Path.home()`: USERPROFILE (or HOMEDRIVE and HOMEPATH) on Windows, HOME elsewhere; `~` when there is none.
pub fn home() -> PathBuf {
    if cfg!(windows) {
        if let Some(profile) = std::env::var_os("USERPROFILE") {
            return PathBuf::from(profile);
        }
        if let Some(home_path) = std::env::var_os("HOMEPATH") {
            let drive = std::env::var_os("HOMEDRIVE").unwrap_or_default();
            return PathBuf::from(nt_join(&drive.to_string_lossy(), &home_path.to_string_lossy()));
        }
        return PathBuf::from("~");
    }
    std::env::var_os("HOME").map_or_else(|| PathBuf::from("~"), PathBuf::from)
}

/// The repository that holds the current folder: the nearest folder upwards with a `.git` in it, else the
/// current folder. What the Python tools found from their own place, the programs find from where they run.
pub fn repository() -> PathBuf {
    let here = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    let mut folder = here.as_path();
    loop {
        if folder.join(".git").exists() {
            return folder.to_path_buf();
        }
        match folder.parent() {
            Some(parent) => folder = parent,
            None => return here,
        }
    }
}

/// Whether file names compare as on this system: without regard to case on Windows.
pub fn same_name(a: &str, b: &str) -> bool {
    if cfg!(windows) {
        a.to_lowercase() == b.to_lowercase()
    } else {
        a == b
    }
}

/// What Python sorts a path by: its names, in lower case on Windows.
pub fn sort_key(path: &Path) -> Vec<String> {
    let shown = display(path);
    let shown = if cfg!(windows) {
        crate::python::lower(&shown)
    } else {
        shown
    };
    shown.split(SEP).map(str::to_string).collect()
}

/// The paths in the order `sorted()` gives Python's paths.
pub fn sort_paths(paths: &mut [PathBuf]) {
    paths.sort_by_cached_key(|p| sort_key(p));
}

/// `path.relative_to(base).as_posix()` of a path below `base` (the whole path, its parts joined with `/`, when it
/// is not below it).
pub fn relative_posix(path: &Path, base: &Path) -> String {
    let rel = path.strip_prefix(base).unwrap_or(path);
    rel.components()
        .map(|part| part.as_os_str().to_string_lossy().into_owned())
        .collect::<Vec<_>>()
        .join("/")
}

/// Whether Python 3.12's `Path.walk()` goes into a folder's entry: `entry.is_dir(follow_symlinks=False)`. On Windows
/// that is a folder that is no symbolic link, so a junction (and any other folder with a reparse point) is entered
/// and only a symbolic link to a folder is not; elsewhere a folder that is no link.
fn walks_into(entry: &fs::DirEntry) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const DIRECTORY: u32 = 0x10;
        const REPARSE_POINT: u32 = 0x400;
        const IO_REPARSE_TAG_SYMLINK: u32 = 0xA000_000C;
        // the listing's own data, links not followed (FindNextFileW's, as Python's scandir has it)
        let Ok(meta) = entry.metadata() else { return false };
        let attributes = meta.file_attributes();
        if attributes & DIRECTORY == 0 {
            return false;
        }
        attributes & REPARSE_POINT == 0 || reparse_tag(&entry.path()) != Some(IO_REPARSE_TAG_SYMLINK)
    }
    #[cfg(not(windows))]
    {
        entry.file_type().is_ok_and(|t| t.is_dir())
    }
}

/// The reparse tag of a folder's entry as its folder lists it (`WIN32_FIND_DATAW.dwReserved0`, which Python's
/// scandir reads); None when it cannot be listed.
#[cfg(windows)]
fn reparse_tag(path: &Path) -> Option<u32> {
    use std::os::windows::ffi::OsStrExt;
    #[repr(C)]
    struct FindData {
        attributes: u32,
        times: [u32; 6],
        size: [u32; 2],
        reserved0: u32,
        reserved1: u32,
        name: [u16; 260],
        alternate: [u16; 14],
    }
    #[link(name = "kernel32")]
    extern "system" {
        fn FindFirstFileW(name: *const u16, data: *mut FindData) -> isize;
        fn FindClose(handle: isize) -> i32;
    }
    // the whole path, so that a long one is read too (as std does it: \\?\ before a drive, \\?\UNC\ for a share)
    let full: Vec<u16> = std::path::absolute(path).ok()?.as_os_str().encode_wide().collect();
    let units = |text: &str| -> Vec<u16> { text.encode_utf16().collect() };
    let mut wide = if full.starts_with(&units(r"\\?\")) || full.starts_with(&units(r"\\.\")) {
        full
    } else if full.starts_with(&units(r"\\")) {
        [units(r"\\?\UNC\"), full[2..].to_vec()].concat()
    } else {
        [units(r"\\?\"), full].concat()
    };
    wide.push(0);
    // SAFETY: FindData is laid out as WIN32_FIND_DATAW and all zeros is a valid value of it.
    let mut data: FindData = unsafe { std::mem::zeroed() };
    // SAFETY: `wide` is a NUL-ended UTF-16 string that outlives the call, and `data` is a WIN32_FIND_DATAW to fill.
    let handle = unsafe { FindFirstFileW(wide.as_ptr(), &mut data) };
    if handle == -1 {
        return None;
    }
    // SAFETY: the handle came from FindFirstFileW and is closed once.
    unsafe { FindClose(handle) };
    const REPARSE_POINT: u32 = 0x400;
    Some(if data.attributes & REPARSE_POINT != 0 {
        data.reserved0
    } else {
        0
    })
}

/// The folders `**` stands for in Python 3.12's glob (`Path.rglob`, `Path.glob("**/...")`), in its order: `root`,
/// then, for each folder a top-down `Path.walk()` meets, the folders in it in the order the system lists them. As
/// Python's walk, a junction on Windows is entered (a loop of them goes on until the system refuses the path) and a
/// symbolic link to a folder is not; a folder that cannot be read is passed over.
pub fn recursive_folders(root: &Path) -> Vec<PathBuf> {
    let mut out = vec![root.to_path_buf()];
    let mut stack = vec![root.to_path_buf()];
    while let Some(folder) = stack.pop() {
        let Ok(entries) = fs::read_dir(&folder) else { continue };
        let folders: Vec<PathBuf> = entries.flatten().filter(walks_into).map(|e| e.path()).collect();
        out.extend(folders.iter().cloned());
        stack.extend(folders.into_iter().rev());
    }
    out
}

/// Every entry below `root`, as Python 3.12's `Path.rglob("*")` gives them, with whether each is a file (`is_file()`,
/// links followed): the entries of each folder of [`recursive_folders`] in turn, in the order the system lists them.
/// Nothing when `root` is not a folder.
pub fn rglob(root: &Path) -> Vec<(PathBuf, bool)> {
    let mut found = Vec::new();
    if !root.is_dir() {
        return found;
    }
    for folder in recursive_folders(root) {
        let Ok(entries) = fs::read_dir(&folder) else { continue };
        for entry in entries.flatten() {
            let path = entry.path();
            let is_file = fs::metadata(&path).is_ok_and(|m| m.is_file());
            found.push((path, is_file));
        }
    }
    found
}

/// `sorted(root.rglob("*"))`: files and folders, in pathlib's order.
pub fn rglob_sorted(root: &Path) -> Vec<PathBuf> {
    let mut paths: Vec<PathBuf> = rglob(root).into_iter().map(|(p, _)| p).collect();
    sort_paths(&mut paths);
    paths
}

/// `sorted(p for p in root.rglob("*") if p.is_file())`, in pathlib's order.
pub fn files_below(root: &Path) -> Vec<PathBuf> {
    let mut files: Vec<PathBuf> = rglob(root).into_iter().filter(|(_, f)| *f).map(|(p, _)| p).collect();
    sort_paths(&mut files);
    files
}

/// Whether `name` matches the glob `pattern` (`*` and `?`), as pathlib matches one name: without regard to case on
/// Windows.
pub fn glob_match(pattern: &str, name: &str) -> bool {
    let fold = |c: char| -> Vec<char> {
        if cfg!(windows) {
            c.to_lowercase().collect()
        } else {
            vec![c]
        }
    };
    let p: Vec<Vec<char>> = pattern.chars().map(fold).collect();
    let n: Vec<Vec<char>> = name.chars().map(fold).collect();
    let (mut pi, mut ni) = (0, 0);
    let mut star: Option<(usize, usize)> = None;
    while ni < n.len() {
        if pi < p.len() && p[pi] == ['*'] {
            star = Some((pi, ni));
            pi += 1;
        } else if pi < p.len() && (p[pi] == ['?'] || p[pi] == n[ni]) {
            pi += 1;
            ni += 1;
        } else if let Some((sp, sn)) = star {
            pi = sp + 1;
            ni = sn + 1;
            star = Some((sp, sn + 1));
        } else {
            return false;
        }
    }
    while pi < p.len() && p[pi] == ['*'] {
        pi += 1;
    }
    pi == p.len()
}

fn entries(folder: &Path) -> Vec<(String, PathBuf)> {
    let Ok(listing) = fs::read_dir(folder) else {
        return Vec::new();
    };
    listing
        .flatten()
        .map(|entry| (entry.file_name().to_string_lossy().into_owned(), entry.path()))
        .collect()
}

fn select(folder: &Path, parts: &[&str], out: &mut Vec<PathBuf>) {
    let Some((&first, rest)) = parts.split_first() else {
        out.push(folder.to_path_buf());
        return;
    };
    if first == "**" {
        let rest: &[&str] = &parts[parts.iter().take_while(|p| **p == "**").count()..];
        for start in recursive_folders(folder) {
            select(&start, rest, out);
        }
        return;
    }
    for (name, path) in entries(folder) {
        if !rest.is_empty() && !path.is_dir() {
            continue;
        }
        if glob_match(first, &name) {
            select(&folder.join(&name), rest, out);
        }
    }
}

/// `root.glob(pattern)`: the paths below `root` whose names match the pattern's (`*`, `?` and whole-name `**`),
/// hidden ones too, each once, in the order Python 3.12 gives them (`**` as [`recursive_folders`] has it).
pub fn glob(root: &Path, pattern: &str) -> Vec<PathBuf> {
    if !root.is_dir() {
        return Vec::new();
    }
    let parts: Vec<&str> = pattern
        .split(['/', SEP])
        .filter(|p| !p.is_empty() && *p != ".")
        .collect();
    let mut found = Vec::new();
    select(root, &parts, &mut found);
    let mut seen = std::collections::HashSet::new();
    found.retain(|p| seen.insert(sort_key(p)));
    found
}

/// `ntpath.join(a, b)`.
pub fn nt_join(a: &str, b: &str) -> String {
    let (mut drive, mut root, mut path) = nt_splitroot(a);
    let (b_drive, b_root, b_path) = nt_splitroot(b);
    if !b_root.is_empty() {
        if !b_drive.is_empty() || drive.is_empty() {
            drive = b_drive;
        }
        root = b_root;
        path = b_path;
    } else if !b_drive.is_empty() && b_drive != drive && b_drive.to_lowercase() != drive.to_lowercase() {
        drive = b_drive;
        root = b_root;
        path = b_path;
    } else {
        if !b_drive.is_empty() {
            drive = b_drive;
        }
        if !path.is_empty() && !path.ends_with(['\\', '/']) {
            path.push('\\');
        }
        path.push_str(&b_path);
    }
    if !path.is_empty() && root.is_empty() && !drive.is_empty() && !drive.ends_with([':', '\\', '/']) {
        return format!("{drive}\\{path}");
    }
    format!("{drive}{root}{path}")
}

/// `posixpath.join(a, b)`.
pub fn posix_join(a: &str, b: &str) -> String {
    if b.starts_with('/') {
        b.to_string()
    } else if a.is_empty() || a.ends_with('/') {
        format!("{a}{b}")
    } else {
        format!("{a}/{b}")
    }
}

/// `os.path.join(a, b)` on this system.
pub fn os_join(a: &str, b: &str) -> String {
    if cfg!(windows) {
        nt_join(a, b)
    } else {
        posix_join(a, b)
    }
}

/// `os.path.normpath(path)` on this system: `.` and doubled separators gone, `..` taken back, `\` on Windows.
pub fn os_normpath(path: &str) -> String {
    let (sep, prefix, rest) = if cfg!(windows) {
        let (drive, root, rest) = nt_splitroot(&path.replace('/', "\\"));
        ('\\', format!("{drive}{root}"), rest)
    } else {
        let (_, root, rest) = posix_splitroot(path);
        ('/', root, rest)
    };
    let rooted = prefix.ends_with(sep);
    let mut comps: Vec<&str> = Vec::new();
    for comp in rest.split(sep) {
        if comp.is_empty() || comp == "." {
            continue;
        }
        if comp == ".." {
            if comps.last().is_some_and(|last| *last != "..") {
                comps.pop();
                continue;
            }
            if comps.is_empty() && rooted {
                continue;
            }
        }
        comps.push(comp);
    }
    if prefix.is_empty() && comps.is_empty() {
        return ".".to_string();
    }
    format!("{prefix}{}", comps.join(&sep.to_string()))
}

/// `os.path.relpath(path, start)` on this system, or None when Python raises ValueError (another drive). Both are
/// made absolute as `os.path.abspath` does (on Windows by the system, which also drops trailing dots and spaces).
pub fn os_relpath(path: &str, start: &str) -> Option<String> {
    let absolute = |p: &str| -> String {
        let normal = os_normpath(p);
        let made = std::path::absolute(&normal).map_or(normal.clone(), |a| a.to_string_lossy().into_owned());
        if cfg!(windows) {
            made
        } else {
            os_normpath(&made)
        }
    };
    let (path_abs, start_abs) = (absolute(path), absolute(start));
    let (path_drive, path_rest, start_drive, start_rest) = if cfg!(windows) {
        let (pd, _, pr) = nt_splitroot(&path_abs);
        let (sd, _, sr) = nt_splitroot(&start_abs);
        (pd, pr, sd, sr)
    } else {
        let (_, _, pr) = posix_splitroot(&path_abs);
        let (_, _, sr) = posix_splitroot(&start_abs);
        (String::new(), pr, String::new(), sr)
    };
    let norm = |s: &str| {
        if cfg!(windows) {
            s.replace('/', "\\").to_lowercase()
        } else {
            s.to_string()
        }
    };
    if norm(&path_drive) != norm(&start_drive) {
        return None;
    }
    let split = |s: &str| -> Vec<String> {
        if s.is_empty() {
            Vec::new()
        } else {
            s.split(SEP).map(str::to_string).collect()
        }
    };
    let (start_list, path_list) = (split(&start_rest), split(&path_rest));
    let common = start_list
        .iter()
        .zip(&path_list)
        .take_while(|(a, b)| norm(a) == norm(b))
        .count();
    let mut rel: Vec<String> = vec!["..".to_string(); start_list.len() - common];
    rel.extend(path_list[common..].iter().cloned());
    if rel.is_empty() {
        return Some(".".to_string());
    }
    Some(rel.join(&SEP.to_string()))
}
