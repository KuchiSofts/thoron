// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! Files and folders as the Python checks handle them: `tempfile.mkdtemp`, `shutil.rmtree(..., ignore_errors=True)`,
//! `shutil.copy2`, and text read and written in text mode (\n written as \r\n on Windows, any line end read as
//! \n).

use std::fs;
use std::io;
use std::path::{Component, Path, PathBuf};

/// The line end Python's text files get on this system.
pub const LINESEP: &str = if cfg!(windows) { "\r\n" } else { "\n" };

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

/// `tempfile.mkdtemp(prefix=prefix, dir=dir)`: a new folder of its own (only its owner may use it on Linux), its
/// absolute path.
pub fn mkdtemp(prefix: &str, dir: &Path) -> io::Result<PathBuf> {
    const LETTERS: &[u8] = b"abcdefghijklmnopqrstuvwxyz0123456789_";
    for _ in 0..10000 {
        let mut random = [0u8; 8];
        urandom(&mut random)?;
        let name: String = random
            .iter()
            .map(|b| LETTERS[*b as usize % LETTERS.len()] as char)
            .collect();
        let path = dir.join(format!("{prefix}{name}"));
        #[allow(unused_mut)]
        let mut builder = fs::DirBuilder::new();
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            builder.mode(0o700);
        }
        match builder.create(&path) {
            Ok(()) => return Ok(abspath(&path)),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    }
    Err(io::Error::new(
        io::ErrorKind::AlreadyExists,
        "No usable temporary directory name found",
    ))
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

/// `path.write_text(text, encoding="utf-8")`: each \n written as this system's line end.
pub fn write_text(path: &Path, text: &str) -> io::Result<()> {
    write_text_newline(path, text, LINESEP)
}

/// `path.write_text(text, encoding="utf-8", newline=newline)`: each \n written as `newline`.
pub fn write_text_newline(path: &Path, text: &str, newline: &str) -> io::Result<()> {
    if newline == "\n" {
        fs::write(path, text)
    } else {
        fs::write(path, text.replace('\n', newline))
    }
}

/// Text as Python's text mode reads it: \r\n and \r become \n.
pub fn universal_newlines(text: &str) -> String {
    text.replace("\r\n", "\n").replace('\r', "\n")
}

/// `path.read_text(encoding="utf-8")`: an error for bytes that are not UTF-8, as Python gives one.
pub fn read_text(path: &Path) -> io::Result<String> {
    let bytes = fs::read(path)?;
    let text = String::from_utf8(bytes).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
    Ok(universal_newlines(&text))
}

/// `path.read_text(encoding="utf-8", errors="replace")`.
pub fn read_text_lossy(path: &Path) -> io::Result<String> {
    let bytes = fs::read(path)?;
    Ok(universal_newlines(&String::from_utf8_lossy(&bytes)))
}
