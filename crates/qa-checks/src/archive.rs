// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! Zip files and gzip data as Python's `zipfile` and `gzip` read and write them, for what the checks need: the
//! entries of a delta package and a copy with entries changed (thoron-common's zip, with Python's errors as a
//! traceback ends), and `gzip.decompress` with its three kinds of failure (a bad header or check sum, data that ends
//! early, deflate data that is broken).

use std::io::Cursor;

use crate::py::Crash;
use thoron_common::py_gzip;
use thoron_common::zip::{Reader, Writer, ZipError, ZipInfo};

/// One entry of a zip file (its `ZipInfo`) and its data unpacked.
pub type Entry = (ZipInfo, Vec<u8>);

/// A zip error as the last line of Python's traceback says it.
fn crash(error: ZipError) -> Crash {
    Crash(match error {
        ZipError::Bad(text) => format!("zipfile.BadZipFile: {text}"),
        ZipError::Zlib(text) => format!("zlib.error: {text}"),
        ZipError::Eof => "EOFError".into(),
        ZipError::Os(text) => format!("OSError: {text}"),
        ZipError::Other(text) if text.contains("password required") => format!("RuntimeError: {text}"),
        ZipError::Other(text) if text.starts_with("'utf-8' codec") => format!("UnicodeDecodeError: {text}"),
        ZipError::Other(text) => format!("NotImplementedError: {text}"),
    })
}

/// Every entry of the zip file `data` with its data (`[(info, z.read(info)) for info in z.infolist()]`), in the
/// order its central directory lists them.
pub fn entries(data: &[u8]) -> Result<Vec<Entry>, Crash> {
    let mut reader = Reader::new(Cursor::new(data)).map_err(crash)?;
    let infos = reader.infos.clone();
    infos
        .into_iter()
        .map(|info| {
            let unpacked = reader.read(&info, None).map_err(crash)?;
            Ok((info, unpacked))
        })
        .collect()
}

/// `ZipFile(path).read(name)`: the last entry of that name.
pub fn read(data: &[u8], name: &str) -> Result<Vec<u8>, Crash> {
    let mut reader = Reader::new(Cursor::new(data)).map_err(crash)?;
    let Some(info) = reader.getinfo(name).cloned() else {
        return Err(Crash(format!(
            "KeyError: \"There is no item named {} in the archive\"",
            crate::py::repr(name)
        )));
    };
    reader.read(&info, None).map_err(crash)
}

/// A zip file of `entries`, each written as `ZipFile(out, "w").writestr(info, data)` writes it: with the entry's
/// own compression, time and attributes.
pub fn write(entries: &[Entry]) -> Result<Vec<u8>, Crash> {
    let failed = |error: std::io::Error| Crash(format!("OSError: {error}"));
    let mut writer = Writer::new(Cursor::new(Vec::new()));
    for (info, data) in entries {
        writer.writestr(info.clone(), data).map_err(failed)?;
    }
    Ok(writer.close().map_err(failed)?.into_inner())
}

/// Why `gzip.decompress` failed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GzipError {
    /// BadGzipFile (an OSError): a header or check sum that is wrong.
    Bad(String),
    /// EOFError: the data ends early.
    Eof,
    /// zlib.error: the deflate data is broken; zlib's words.
    Zlib(String),
}

impl GzipError {
    pub fn crash(&self) -> Crash {
        Crash(match self {
            GzipError::Bad(text) => format!("gzip.BadGzipFile: {text}"),
            GzipError::Eof => format!("EOFError: {}", py_gzip::EOF_TEXT),
            GzipError::Zlib(text) => format!("zlib.error: {text}"),
        })
    }
}

/// `gzip.decompress(data)`: every member, zero bytes between members skipped (thoron-common's).
pub fn gunzip(data: &[u8]) -> Result<Vec<u8>, GzipError> {
    let read = py_gzip::decompress(data);
    match read.stop {
        None => Ok(read.data),
        Some(py_gzip::Stop::BadGzip(text)) => Err(GzipError::Bad(text)),
        Some(py_gzip::Stop::Eof) => Err(GzipError::Eof),
        Some(py_gzip::Stop::Zlib(text)) => Err(GzipError::Zlib(text)),
    }
}
