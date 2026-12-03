// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! Text as the Python tools printed it (thoron-common's): a path as `str(Path(...))` writes it, an OSError as
//! `str(exc)` words it, and `bytes.strip()`.

use std::io;
use std::path::Path;

pub use thoron_common::python::strip_bytes;

/// `str(Path(path))`: the separators of the system, no `.` step, no doubled or trailing separator.
pub fn path_text(path: &Path) -> String {
    thoron_common::paths::display(path)
}

/// `Path(path).name`: the last step of the path, or nothing.
pub fn path_name(path: &Path) -> String {
    thoron_common::paths::name(&path_text(path))
}

/// `str(exc)` of the OSError that opening `path` raises in Python: `[Errno 2] No such file or directory: 'x'`.
pub fn os_error(error: &io::Error, path: &Path) -> String {
    thoron_common::python::open_error(error, &path_text(path)).message
}
