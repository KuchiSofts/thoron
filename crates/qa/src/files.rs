// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! Files and folders as the Python checks handle them: `tempfile.mkdtemp`, `shutil.rmtree(..., ignore_errors=True)`,
//! `shutil.copy2`, and text read and written in text mode (\n written as \r\n on Windows, any line end read as
//! \n).

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

pub use thoron_common::paths::abspath;
pub use thoron_common::python::{
    read_text, read_text_lossy, universal_newlines, write_text, write_text_newline, LINESEP,
};

/// `str(path)` as pathlib writes it: on Windows with `\` between the parts, without empty and `.` parts or a
/// trailing separator.
pub fn py_path(path: &Path) -> String {
    let text = path.to_string_lossy();
    let sep = if cfg!(windows) { '\\' } else { '/' };
    let text = if cfg!(windows) {
        text.replace('/', "\\")
    } else {
        text.into_owned()
    };
    // a drive ("C:") and the separators the path starts with are kept as they are
    let (drive, rest) = if cfg!(windows) && text.len() >= 2 && text.as_bytes()[1] == b':' {
        text.split_at(2)
    } else {
        text.split_at(0)
    };
    let leading = rest.len() - rest.trim_start_matches(sep).len();
    let root = match leading {
        0 => String::new(),
        2 => format!("{sep}{sep}"),
        _ => sep.to_string(),
    };
    let parts: Vec<&str> = rest
        .split(sep)
        .filter(|part| !part.is_empty() && *part != ".")
        .collect();
    let joined = format!("{drive}{root}{}", parts.join(&sep.to_string()));
    if joined.is_empty() {
        ".".into()
    } else {
        joined
    }
}

/// The C runtime's errno for a Windows error (`_dosmaperr`), as `open()` reports it.
#[cfg(windows)]
fn crt_errno(winerror: i32) -> i32 {
    match winerror {
        2 | 3 | 15 | 18 | 53 | 67 | 161 | 206 => 2,
        5 | 16 | 19..=36 | 65 | 82 | 83 | 108 | 132 | 158 | 167 => 13,
        80 | 183 => 17,
        4 => 24,
        6 | 114 | 130 => 9,
        7..=9 | 1816 => 12,
        10 => 7,
        11 | 188..=202 => 8,
        17 => 18,
        89 | 164 | 215 => 11,
        109 => 32,
        112 => 28,
        128 | 129 => 10,
        145 => 41,
        _ => 22,
    }
}

/// The C runtime's words for an errno (Microsoft's `strerror`).
#[cfg(windows)]
fn crt_strerror(errno: i32) -> &'static str {
    match errno {
        2 => "No such file or directory",
        7 => "Arg list too long",
        8 => "Exec format error",
        9 => "Bad file descriptor",
        10 => "No child processes",
        11 => "Resource temporarily unavailable",
        12 => "Not enough space",
        13 => "Permission denied",
        17 => "File exists",
        18 => "Cross-device link",
        24 => "Too many open files",
        28 => "No space left on device",
        32 => "Broken pipe",
        41 => "Directory not empty",
        _ => "Invalid argument",
    }
}

/// The OSError `open(path)` raises: "[Errno 2] No such file or directory: 'path'". Python opens files through the
/// C runtime, so on Windows the number and the words are the C runtime's, not the system's ([WinError ...]).
pub fn open_error(e: &io::Error, path: &Path) -> crate::Error {
    let name = thoron_common::python::repr(&py_path(path));
    #[cfg(windows)]
    let text = match e.raw_os_error() {
        Some(code) => {
            let errno = crt_errno(code);
            format!("[Errno {errno}] {}: {name}", crt_strerror(errno))
        }
        None => format!("{e}: {name}"),
    };
    #[cfg(not(windows))]
    let text = format!("{}: {name}", crate::error::os_text(e));
    crate::Error::Os(text)
}

/// The OSError of an `os` call on `path` (`os.mkdir`, `os.unlink`, `os.replace` ...): the system's own number and
/// words ("[WinError 3] The system cannot find the path specified: 'path'"), the path after them.
pub fn os_error(e: &io::Error, path: &Path) -> crate::Error {
    let text = format!(
        "{}: {}",
        crate::error::os_text(e),
        thoron_common::python::repr(&py_path(path))
    );
    match crate::Error::from(io::Error::new(e.kind(), "")) {
        crate::Error::Connection(_) => crate::Error::Connection(text),
        crate::Error::Timeout(_) => crate::Error::Timeout(text),
        _ => crate::Error::Os(text),
    }
}

/// `path.mkdir(parents=parents, exist_ok=exist_ok)` with pathlib's steps and errors: a missing parent made first
/// (when `parents`), and the OSError of the folder that could not be made, with its path.
pub fn mkdir(path: &Path, parents: bool, exist_ok: bool) -> crate::Result<()> {
    thoron_common::python::mkdir_at(path, false, parents, exist_ok).map_err(|(e, at)| os_error(&e, &at))
}

/// `path.read_text(encoding="utf-8", errors="replace")` with the OSError Python's open() raises ([`open_error`]).
pub fn read_text_lossy_py(path: &Path) -> crate::Result<String> {
    if cfg!(windows) && path.is_dir() {
        // the C runtime's open() refuses a folder
        return Err(crate::Error::Os(format!(
            "[Errno 13] Permission denied: {}",
            thoron_common::python::repr(&py_path(path))
        )));
    }
    read_text_lossy(path).map_err(|e| open_error(&e, path))
}

/// `path.write_text(text, encoding="utf-8")` with Python's errors: the OSError `open()` raises ([`open_error`]).
pub fn write_text_py(path: &Path, text: &str) -> crate::Result<()> {
    if cfg!(windows) && path.is_dir() {
        // the C runtime's open() refuses a folder
        return Err(crate::Error::Os(format!(
            "[Errno 13] Permission denied: {}",
            thoron_common::python::repr(&py_path(path))
        )));
    }
    write_text(path, text).map_err(|e| open_error(&e, path))
}

/// `path.read_text(encoding="utf-8")` with Python's errors: the OSError `open()` raises ([`open_error`]), or the
/// UnicodeDecodeError (a ValueError) for bytes that are not UTF-8.
pub fn read_text_py(path: &Path) -> crate::Result<String> {
    if cfg!(windows) && path.is_dir() {
        // CreateFile opens a folder; the C runtime's open() refuses it
        return Err(crate::Error::Os(format!(
            "[Errno 13] Permission denied: {}",
            thoron_common::python::repr(&py_path(path))
        )));
    }
    read_text(path).map_err(|e| {
        if thoron_common::python::is_decode_error(&e) {
            crate::Error::Value(e.to_string())
        } else {
            open_error(&e, path)
        }
    })
}

/// `tempfile.mkdtemp(prefix=prefix, dir=dir)`: a new folder of its own (only its owner may use it on Linux), its
/// absolute path.
pub fn mkdtemp(prefix: &str, dir: &Path) -> io::Result<PathBuf> {
    thoron_common::python::mkdtemp(prefix, Some(dir))
}

/// Random bytes from the operating system's own generator.
#[cfg(windows)]
pub fn urandom(buffer: &mut [u8]) -> io::Result<()> {
    #[link(name = "bcrypt")]
    extern "system" {
        fn BCryptGenRandom(algorithm: *mut core::ffi::c_void, buffer: *mut u8, length: u32, flags: u32) -> i32;
    }
    const BCRYPT_USE_SYSTEM_PREFERRED_RNG: u32 = 0x0000_0002;
    for chunk in buffer.chunks_mut(u32::MAX as usize) {
        // SAFETY: the pointer and the length describe `chunk`, which is valid for writes; no algorithm handle is
        // passed, as the flag asks.
        let status = unsafe {
            BCryptGenRandom(
                core::ptr::null_mut(),
                chunk.as_mut_ptr(),
                chunk.len() as u32,
                BCRYPT_USE_SYSTEM_PREFERRED_RNG,
            )
        };
        if status != 0 {
            return Err(io::Error::other(format!(
                "the system's random generator failed ({status:#x})"
            )));
        }
    }
    Ok(())
}

/// Random bytes from the operating system's own generator.
#[cfg(not(windows))]
pub fn urandom(buffer: &mut [u8]) -> io::Result<()> {
    use std::io::Read;
    fs::File::open("/dev/urandom")?.read_exact(buffer)
}

/// `shutil.rmtree(path, ignore_errors=True)`: everything that can be removed is, links are removed and never
/// followed, and nothing is reported.
pub fn rmtree(path: &Path) {
    let Ok(meta) = fs::symlink_metadata(path) else {
        return;
    };
    if is_link(&meta) || !meta.is_dir() {
        // Python refuses a link as the top (OSError, ignored): it is left as it is
        return;
    }
    remove_inside(path);
    let _ = fs::remove_dir(path);
}

fn remove_inside(folder: &Path) {
    let Ok(entries) = fs::read_dir(folder) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(meta) = fs::symlink_metadata(&path) else {
            continue;
        };
        if is_link(&meta) {
            // a link (a junction too) is removed, never followed; one to a folder is a folder entry on Windows
            if fs::remove_file(&path).is_err() {
                let _ = fs::remove_dir(&path);
            }
        } else if meta.is_dir() {
            remove_inside(&path);
            let _ = fs::remove_dir(&path);
        } else {
            let _ = fs::remove_file(&path);
        }
    }
}

#[cfg(windows)]
fn is_link(meta: &fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
    meta.file_type().is_symlink() || meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
}

#[cfg(not(windows))]
fn is_link(meta: &fs::Metadata) -> bool {
    meta.file_type().is_symlink()
}

/// `{f.relative_to(folder).as_posix(): sha256 of f.read_bytes() for f in sorted(folder.rglob("*")) if f.is_file()}`:
/// each file's SHA-256 (hex) by its path inside `folder`, in pathlib's order; Err with a file that could not be
/// read.
pub fn tree_hashes(folder: &Path) -> std::result::Result<Vec<(String, String)>, (io::Error, PathBuf)> {
    let mut out = Vec::new();
    for file in thoron_common::paths::files_below(folder) {
        let digest = thoron_common::sha256::file(&file).map_err(|e| (e, file.clone()))?;
        out.push((
            thoron_common::paths::relative_posix(&file, folder),
            thoron_common::sha256::hex(&digest),
        ));
    }
    Ok(out)
}

/// `shutil.copy2(source, dest)`: the bytes, and the times it was last changed and read.
pub fn copy2(source: &Path, dest: &Path) -> io::Result<()> {
    let dest = if dest.is_dir() {
        dest.join(source.file_name().unwrap_or_default())
    } else {
        dest.to_path_buf()
    };
    fs::copy(source, &dest)?;
    let meta = fs::metadata(source)?;
    let mut times = fs::FileTimes::new().set_modified(meta.modified()?);
    if let Ok(accessed) = meta.accessed() {
        times = times.set_accessed(accessed);
    }
    fs::OpenOptions::new().write(true).open(&dest)?.set_times(times)
}

/// `shutil.copytree(source, dest)`: a new folder with the same files and folders, links copied as links.
pub fn copytree(source: &Path, dest: &Path) -> io::Result<()> {
    fs::create_dir_all(dest)?;
    for entry in fs::read_dir(source)? {
        let entry = entry?;
        let from = entry.path();
        let to = dest.join(entry.file_name());
        let meta = fs::symlink_metadata(&from)?;
        if meta.file_type().is_symlink() {
            copy_link(&from, &to)?;
        } else if meta.is_dir() {
            copytree(&from, &to)?;
        } else {
            copy2(&from, &to)?;
        }
    }
    Ok(())
}

#[cfg(unix)]
fn copy_link(from: &Path, to: &Path) -> io::Result<()> {
    std::os::unix::fs::symlink(fs::read_link(from)?, to)
}

#[cfg(windows)]
fn copy_link(from: &Path, to: &Path) -> io::Result<()> {
    let target = fs::read_link(from)?;
    if fs::metadata(from).map(|m| m.is_dir()).unwrap_or(false) {
        std::os::windows::fs::symlink_dir(target, to)
    } else {
        std::os::windows::fs::symlink_file(target, to)
    }
}
