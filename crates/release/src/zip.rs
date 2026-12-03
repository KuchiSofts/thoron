// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! .zip files as Python's zipfile writes and reads them (thoron-common's zip), and a .zip opened by its path with
//! Python's words for a file that cannot be opened.

use std::fs::File;
use std::path::Path;

pub use thoron_common::zip::*;

/// `zipfile.ZipFile(path)`: the .zip at `path` opened for reading.
pub fn open(path: &Path) -> Result<Reader<File>, ZipError> {
    let file = File::open(path).map_err(|e| ZipError::Os(crate::py::open_error(&e, path)))?;
    Reader::new(file)
}
