// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! Paths compared and written as the Python tool did: `os.path.normpath` and `os.path.normcase` (Windows' rules
//! on Windows, POSIX ones elsewhere) and the text of a `pathlib.Path`.

/// `os.sep`
pub const SEP: char = if cfg!(windows) { '\\' } else { '/' };

/// Whether Python's `str.strip()` takes `c` away.
fn is_space(c: char) -> bool {
    c.is_whitespace() || ('\u{1c}'..='\u{1f}').contains(&c)
}

/// `ntpath.splitroot`: the drive, the root and the rest, of a path whose separators are all '\'.
#[cfg(windows)]
fn splitroot(p: &str) -> (&str, &str, &str) {
    let mut chars = p.char_indices();
    let first = chars.next().map(|(_, c)| c);
    let second = chars.next();
    if first == Some('\\') {
        if second.map(|(_, c)| c) == Some('\\') {
            let start = if p.get(..8).is_some_and(|head| head.eq_ignore_ascii_case("\\\\?\\UNC\\")) {
                8
            } else {
                2
            };
            let Some(index) = p[start..].find('\\').map(|at| at + start) else {
                return (p, "", "");
            };
            let Some(index2) = p[index + 1..].find('\\').map(|at| at + index + 1) else {
                return (p, "", "");
            };
            return (&p[..index2], &p[index2..index2 + 1], &p[index2 + 1..]);
        }
        return ("", &p[..1], &p[1..]);
    }
    if let Some((at, ':')) = second {
        let end = at + 1;
        if p[end..].starts_with('\\') {
            return (&p[..end], &p[end..end + 1], &p[end + 1..]);
        }
        return (&p[..end], "", &p[end..]);
    }
    ("", "", p)
}

/// `os.path.normpath`: separators made one kind, `.` and `..` taken out where they can be.
#[cfg(windows)]
pub fn normpath(path: &str) -> String {
    if path.is_empty() {
        return ".".into();
    }
    let p = path.replace('/', "\\");
    let (drive, root, tail) = splitroot(&p);
    let mut parts: Vec<&str> = Vec::new();
    for part in tail.split('\\') {
        match part {
            "" | "." => {}
            ".." if parts.last().is_some_and(|last| *last != "..") => {
                parts.pop();
            }
            ".." if !root.is_empty() => {}
            _ => parts.push(part),
        }
    }
    let out = format!("{drive}{root}{}", parts.join("\\"));
    if out.is_empty() {
        ".".into()
    } else {
        out
    }
}

/// `os.path.normpath`: separators made one kind, `.` and `..` taken out where they can be.
#[cfg(not(windows))]
pub fn normpath(path: &str) -> String {
    if path.is_empty() {
        return ".".into();
    }
    let slashes = if path.starts_with("//") && !path.starts_with("///") {
        2
    } else {
        usize::from(path.starts_with('/'))
    };
    let mut parts: Vec<&str> = Vec::new();
    for part in path.split('/') {
        match part {
            "" | "." => {}
            ".." if slashes == 0 && parts.is_empty() || parts.last() == Some(&"..") => parts.push(part),
            ".." => {
                parts.pop();
            }
            _ => parts.push(part),
        }
    }
    let out = format!("{}{}", "/".repeat(slashes), parts.join("/"));
    if out.is_empty() {
        ".".into()
    } else {
        out
    }
}

/// `os.path.normcase`: on Windows '/' made '\' and the text lowercased as Windows lowercases it without regard
/// to a language (what Python 3.12 does, through LCMapStringEx); elsewhere the path itself.
#[cfg(windows)]
pub fn normcase(path: &str) -> String {
    #[link(name = "kernel32")]
    extern "system" {
        fn LCMapStringEx(
            locale: *const u16,
            flags: u32,
            source: *const u16,
            source_len: i32,
            dest: *mut u16,
            dest_len: i32,
            version: *const std::ffi::c_void,
            reserved: *const std::ffi::c_void,
            sort_handle: isize,
        ) -> i32;
    }
    const LCMAP_LOWERCASE: u32 = 0x100;
    if path.is_empty() {
        return String::new();
    }
    let source: Vec<u16> = path.replace('/', "\\").encode_utf16().collect();
    let invariant = [0u16];
    let Ok(len) = i32::try_from(source.len()) else {
        return path.replace('/', "\\").to_lowercase();
    };
    // SAFETY: the invariant locale's empty name, a source of the length given, no output (the size is asked).
    let size = unsafe {
        LCMapStringEx(
            invariant.as_ptr(),
            LCMAP_LOWERCASE,
            source.as_ptr(),
            len,
            std::ptr::null_mut(),
            0,
            std::ptr::null(),
            std::ptr::null(),
            0,
        )
    };
    if size <= 0 {
        return path.replace('/', "\\").to_lowercase();
    }
    let mut out = vec![0u16; size as usize];
    // SAFETY: as above, with an output buffer of the size the first call gave.
    let written = unsafe {
        LCMapStringEx(
            invariant.as_ptr(),
            LCMAP_LOWERCASE,
            source.as_ptr(),
            len,
            out.as_mut_ptr(),
            size,
            std::ptr::null(),
            std::ptr::null(),
            0,
        )
    };
    out.truncate(written.max(0) as usize);
    String::from_utf16_lossy(&out)
}

/// `os.path.normcase`: on Windows '/' made '\' and the text lowercased as Windows lowercases it without regard
/// to a language (what Python 3.12 does, through LCMapStringEx); elsewhere the path itself.
#[cfg(not(windows))]
pub fn normcase(path: &str) -> String {
    path.to_string()
}

/// The Python tool's `_norm`: `os.path.normcase(os.path.normpath(str(path).strip().strip('"')))`.
pub fn norm(path: &str) -> String {
    normcase(&normpath(path.trim_matches(is_space).trim_matches('"')))
}

/// The Python tool's `_inside`: `path` is `folder` or inside it, compared as `norm` gives them.
pub fn inside(path: &str, folder: &str) -> bool {
    let (path, folder) = (norm(path), norm(folder));
    path == folder || path.starts_with(&format!("{}{SEP}", folder.trim_end_matches(['\\', '/'])))
}

/// The text of `pathlib.Path(text)`: separators made one kind, empty and `.` parts left out.
#[cfg(windows)]
pub fn pure_path(text: &str) -> String {
    if text.is_empty() {
        return ".".into();
    }
    let p = text.replace('/', "\\");
    let (drive, root, tail) = splitroot(&p);
    let mut root = root.to_string();
    if root.is_empty() && drive.starts_with('\\') && !drive.ends_with('\\') {
        let parts: Vec<&str> = drive.split('\\').collect();
        if parts.len() == 4 && !"?.".contains(parts[2]) || parts.len() == 6 {
            root = "\\".into();
        }
    }
    let parts: Vec<&str> = tail
        .split('\\')
        .filter(|part| !part.is_empty() && *part != ".")
        .collect();
    if !drive.is_empty() || !root.is_empty() {
        format!("{drive}{root}{}", parts.join("\\"))
    } else if parts.first().is_some_and(|first| !splitroot(first).0.is_empty()) {
        format!(".\\{}", parts.join("\\"))
    } else if parts.is_empty() {
        ".".into()
    } else {
        parts.join("\\")
    }
}

/// The text of `pathlib.Path(text)`: separators made one kind, empty and `.` parts left out.
#[cfg(not(windows))]
pub fn pure_path(text: &str) -> String {
    let root = if !text.starts_with('/') {
        ""
    } else if !text[1..].starts_with('/') || text[2..].starts_with('/') {
        "/"
    } else {
        "//"
    };
    let parts: Vec<&str> = text
        .split('/')
        .filter(|part| !part.is_empty() && *part != ".")
        .collect();
    let out = format!("{root}{}", parts.join("/"));
    if out.is_empty() {
        ".".into()
    } else {
        out
    }
}

/// `os.path.join(a, b)` for a `b` that is a plain relative path.
pub fn join(a: &str, b: &str) -> String {
    if a.is_empty() || a.ends_with(['\\', '/']) && cfg!(windows) || a.ends_with('/') {
        format!("{a}{b}")
    } else {
        format!("{a}{SEP}{b}")
    }
}
