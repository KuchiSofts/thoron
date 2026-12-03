// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! What these programs say as Python said it for the tools they replace (thoron-common's): a path as pathlib
//! writes it, a file's text as `Path.read_text()` reads it, and an error of the system or of a UTF-8 decoding in
//! Python's words.

use std::path::Path;

pub use thoron_common::python::{
    decode, fixed, is_space, list, repr, split, splitlines, strip, universal_newlines, utf8_error,
};

/// A path as `str(pathlib.Path(...))` writes it: Windows' separator on Windows, no repeated separator, no `.`
/// part and no separator at the end.
pub fn path_str(path: &Path) -> String {
    thoron_common::paths::display(path)
}

/// An error opening or reading a file as Python's `open()` says it: `[Errno 2] No such file or directory: 'x'`.
pub fn open_error(error: &std::io::Error, path: &Path) -> String {
    thoron_common::python::open_error(error, &path_str(path)).message
}

/// An error of a call to the system as Python's `os` functions say it: on Windows `[WinError 3] The system cannot
/// find the path specified: 'x'`, elsewhere as `open_error`.
pub fn os_error(error: &std::io::Error, path: &Path) -> String {
    thoron_common::python::os_error(error, &path_str(path)).message
}

/// Text read as `Path.read_text(encoding="utf-8")` reads it: line ends made `\n`; with `sig` a byte order mark
/// at the start is left out (`utf-8-sig`). The error is Python's, for an `OSError` or a `UnicodeDecodeError`.
pub fn read_text(path: &Path, sig: bool) -> Result<String, ReadError> {
    let read = if sig {
        thoron_common::python::read_text_sig(path)
    } else {
        thoron_common::python::read_text(path)
    };
    read.map_err(|e| {
        if thoron_common::python::is_decode_error(&e) {
            ReadError::Decode(e.to_string())
        } else {
            ReadError::Os(open_error(&e, path))
        }
    })
}

/// Why a file's text could not be read: the system's error, or bytes that are not UTF-8 (a `ValueError` in
/// Python, which some tools catch and some do not).
#[derive(Debug)]
pub enum ReadError {
    Os(String),
    Decode(String),
}

impl std::fmt::Display for ReadError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ReadError::Os(text) | ReadError::Decode(text) => f.write_str(text),
        }
    }
}

/// `tempfile.mkdtemp(prefix=prefix, dir=dir)` as Python 3.12.4 and later make it: a new folder named `prefix` and
/// eight random characters that only its owner may use. On Windows Python gives it a protected ACL of full control
/// for SYSTEM, the Administrators and the owner (`os.mkdir(path, 0o700)`, CVE-2024-4030); thoron-common's
/// `try_mkdtemp` makes the same name with the temp folder's inherited rights there, so the release tools use this
/// one for the folders a script or a patch is written to. The error names the folder it tried to make.
pub fn mkdtemp_private(
    prefix: &str,
    dir: Option<&Path>,
) -> Result<std::path::PathBuf, (std::io::Error, std::path::PathBuf)> {
    #[cfg(not(windows))]
    {
        thoron_common::python::try_mkdtemp(prefix, dir)
    }
    #[cfg(windows)]
    {
        const LETTERS: &[u8] = b"abcdefghijklmnopqrstuvwxyz0123456789_";
        let dir = dir.map_or_else(std::env::temp_dir, Path::to_path_buf);
        for _ in 0..10000 {
            let mut random = [0u8; 8];
            thoron_common::random::fill(&mut random).map_err(|e| (e, dir.clone()))?;
            let name: String = random
                .iter()
                .map(|b| LETTERS[*b as usize % LETTERS.len()] as char)
                .collect();
            let path = dir.join(format!("{prefix}{name}"));
            match private::create_dir(&path) {
                Ok(()) => return Ok(thoron_common::paths::abspath(&path)),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                // Windows refuses a name of a folder being removed: Python tries another while `dir` can be written
                Err(e)
                    if e.kind() == std::io::ErrorKind::PermissionDenied
                        && std::fs::metadata(&dir).is_ok_and(|m| m.is_dir() && !m.permissions().readonly()) =>
                {
                    continue
                }
                Err(e) => return Err((e, path)),
            }
        }
        Err((
            std::io::Error::new(
                std::io::ErrorKind::AlreadyExists,
                "No usable temporary directory name found",
            ),
            dir,
        ))
    }
}

#[cfg(windows)]
mod private {
    use std::ffi::c_void;
    use std::os::windows::ffi::OsStrExt;
    use std::path::Path;

    #[repr(C)]
    struct SecurityAttributes {
        length: u32,
        descriptor: *mut c_void,
        inherit: i32,
    }

    #[link(name = "advapi32")]
    extern "system" {
        fn ConvertStringSecurityDescriptorToSecurityDescriptorW(
            sddl: *const u16,
            revision: u32,
            descriptor: *mut *mut c_void,
            size: *mut u32,
        ) -> i32;
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn CreateDirectoryW(path: *const u16, attributes: *const SecurityAttributes) -> i32;
        fn LocalFree(memory: *mut c_void) -> *mut c_void;
    }

    /// The DACL CPython gives `os.mkdir(path, 0o700)` on Windows: protected, inherited by what is made inside,
    /// full control for SYSTEM, the Administrators and the owner.
    pub const OWNER_ONLY: &str = "D:P(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)(A;OICI;FA;;;OW)";

    /// `CreateDirectoryW` with the owner-only DACL, as CPython's `os.mkdir(path, 0o700)`.
    pub fn create_dir(path: &Path) -> std::io::Result<()> {
        let sddl: Vec<u16> = OWNER_ONLY.encode_utf16().chain(Some(0)).collect();
        let wide: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
        let mut descriptor: *mut c_void = std::ptr::null_mut();
        let mut size = 0u32;
        // SAFETY: `sddl` is a NUL-terminated UTF-16 string; `descriptor` and `size` are valid out pointers. The
        // descriptor the call allocates is freed with LocalFree below.
        let converted = unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(sddl.as_ptr(), 1, &mut descriptor, &mut size)
        };
        if converted == 0 {
            return Err(std::io::Error::last_os_error());
        }
        let attributes = SecurityAttributes {
            length: std::mem::size_of::<SecurityAttributes>() as u32,
            descriptor,
            inherit: 0,
        };
        // SAFETY: `wide` is a NUL-terminated UTF-16 path and `attributes` points at a valid security descriptor
        // for the length of the call.
        let made = unsafe { CreateDirectoryW(wide.as_ptr(), &attributes) };
        let error = (made == 0).then(std::io::Error::last_os_error);
        // SAFETY: `descriptor` was allocated by ConvertStringSecurityDescriptorToSecurityDescriptorW and is not used
        // after this.
        unsafe { LocalFree(descriptor) };
        match error {
            Some(error) => Err(error),
            None => Ok(()),
        }
    }
}
