// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The Python that runs the scripts Chromium and upstream ship (GRIT, gnrt, the patch steps of upstream's setup).
//! Thoron's own tools are not Python, so a build PC needs no Python of its own: depot_tools downloads one, and on
//! Windows that one has no `py` launcher and no `python` on `PATH`, only depot_tools' `python3.bat`.

use std::ffi::OsStr;
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Stdio};

/// The file in which depot_tools says where its own Python is (its `python3.bat` reads it).
const RELDIR_FILE: &str = "python3_bin_reldir.txt";

/// The program and its first arguments. On Windows: the launcher `py -3` when there is one, else the Python
/// depot_tools downloaded ([`depot_tools_python`]), else `python`. `python3` elsewhere.
pub fn python() -> (String, Vec<String>) {
    if !cfg!(windows) {
        return ("python3".into(), Vec::new());
    }
    let launcher = Command::new("py")
        .args(["-3", "-c", ""])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|status| status.success())
        .unwrap_or(false);
    if launcher {
        return ("py".into(), vec!["-3".into()]);
    }
    if let Some(own) = std::env::var_os("PATH").and_then(|path| depot_tools_python(&path)) {
        return (own.to_string_lossy().into_owned(), Vec::new());
    }
    ("python".into(), Vec::new())
}

/// depot_tools' own Python, found as typing `python3` in the build window finds it: the first folder of `path`
/// that holds `python3_bin_reldir.txt`, which names the folder of `python3.exe` below it. None when no folder
/// of `path` is a depot_tools that has downloaded its Python.
///
/// Only a folder given in full is looked at (never the current folder), and the Python must lie inside it.
pub fn depot_tools_python(path: &OsStr) -> Option<PathBuf> {
    std::env::split_paths(path).find_map(|folder| {
        if !folder.is_absolute() {
            return None;
        }
        let said = fs::read_to_string(folder.join(RELDIR_FILE)).ok()?;
        let below = Path::new(said.trim());
        if below.as_os_str().is_empty() || !below.components().all(|part| matches!(part, Component::Normal(_))) {
            return None;
        }
        let program = folder.join(below).join("python3.exe");
        program.is_file().then_some(program)
    })
}
