// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! Paths as Python's pathlib gives them.

use std::fs;
use std::path::{Component, Path, PathBuf};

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

/// `path.resolve().as_uri()`: a `file:` URI, every byte but letters, digits and `_.-~/` written as %XX.
pub fn file_uri(path: &Path) -> String {
    let resolved = resolve(path);
    let text = resolved.to_string_lossy().replace('\\', "/");
    let quote = |text: &str| -> String {
        let mut out = String::new();
        for byte in text.bytes() {
            if byte.is_ascii_alphanumeric() || b"_.-~/".contains(&byte) {
                out.push(byte as char);
            } else {
                out.push_str(&format!("%{byte:02X}"));
            }
        }
        out
    };
    let bytes = text.as_bytes();
    if cfg!(windows) && bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        format!("file:///{}{}", &text[..2], quote(&text[2..]))
    } else if cfg!(windows) {
        format!("file:{}", quote(&text))
    } else {
        format!("file://{}", quote(&text))
    }
}
