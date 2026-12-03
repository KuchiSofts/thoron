// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The part of tools/qa/sandbox_import_guide_check.py (the import guide followed on a clean Windows, ROADMAP
//! D.2) that the other Sandbox checks use: a copy of Python for the Sandbox, the interpreter and its standard
//! library only.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::error::{Error, Result};
use crate::files;
use crate::process;
use crate::py;

/// The folders of the standard library left out of the copy, at any depth.
pub const PYTHON_SKIP: [&str; 8] = [
    "site-packages",
    "test",
    "tests",
    "idlelib",
    "tkinter",
    "turtledemo",
    "ensurepip",
    "__pycache__",
];

/// `sys.base_prefix` of the Python the checks run with (`py -3` on Windows, `python3` elsewhere): the folder of the
/// interpreter itself, not of a virtual environment.
pub fn python_base() -> Result<PathBuf> {
    let mut command = if cfg!(windows) {
        let mut command = Command::new("py");
        command.arg("-3");
        command
    } else {
        Command::new("python3")
    };
    command.args(["-I", "-c", "import sys; print(sys.base_prefix)"]);
    let out = process::run(&mut command, Some(60.0))?;
    let base = py::strip(&out.text()).to_string();
    if out.code != 0 || base.is_empty() {
        let why = String::from_utf8_lossy(&out.stderr);
        return Err(Error::Runtime(format!("no Python to copy: {}", py::strip(&why))));
    }
    Ok(PathBuf::from(base))
}

/// fnmatch's comparison of names: without regard to case on Windows.
fn name_key(name: &str) -> String {
    if cfg!(windows) {
        name.to_lowercase()
    } else {
        name.to_string()
    }
}

/// `shutil.copytree(source, dest, ignore=...)`: a new folder with the same files and folders (links followed),
/// without the names `skip` says to leave out, at every depth.
fn copytree_skipping(source: &Path, dest: &Path, skip: &dyn Fn(&str) -> bool) -> io::Result<()> {
    if dest.exists() {
        return Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            format!("{} exists", dest.display()),
        ));
    }
    fs::create_dir_all(dest)?;
    for entry in fs::read_dir(source)? {
        let entry = entry?;
        let name = entry.file_name().to_string_lossy().into_owned();
        if skip(&name) {
            continue;
        }
        let from = entry.path();
        let to = dest.join(entry.file_name());
        if fs::metadata(&from)?.is_dir() {
            copytree_skipping(&from, &to, skip)?;
        } else {
            files::copy2(&from, &to)?;
        }
    }
    let times = fs::FileTimes::new().set_modified(fs::metadata(source)?.modified()?);
    // copystat of a folder; a system that cannot set a folder's times keeps the copy as it is
    let _ = fs::File::open(dest).and_then(|f| f.set_times(times));
    Ok(())
}

/// `copy_python(dest)` from the Python at `base` (`sys.base_prefix`): the interpreter and its standard library,
/// nothing that was installed into it. `dest` must not exist yet.
pub fn copy_python_from(base: &Path, dest: &Path) -> Result<()> {
    if dest.exists() {
        // FileExistsError, as Path.mkdir(parents=True) raises it
        let why = if cfg!(windows) {
            "[WinError 183] Cannot create a file when that file already exists"
        } else {
            "[Errno 17] File exists"
        };
        let shown = thoron_common::python::repr(&dest.display().to_string());
        return Err(Error::Os(format!("{why}: {shown}")));
    }
    fs::create_dir_all(dest)?;
    for entry in fs::read_dir(base)? {
        let entry = entry?;
        if name_key(&entry.file_name().to_string_lossy()).ends_with(".dll") {
            files::copy2(&entry.path(), dest)?;
        }
    }
    for name in ["python.exe", "pythonw.exe"] {
        files::copy2(&base.join(name), dest)?;
    }
    let tk = |name: &str| {
        let name = name_key(name);
        name.starts_with("tcl") || name.starts_with("tk") || name.starts_with("_tkinter")
    };
    copytree_skipping(&base.join("DLLs"), &dest.join("DLLs"), &tk)?;
    copytree_skipping(&base.join("Lib"), &dest.join("Lib"), &|name| {
        PYTHON_SKIP.contains(&name)
    })?;
    Ok(())
}

/// `copy_python(dest)`: the interpreter the checks run with and its standard library, nothing that was installed
/// into it.
pub fn copy_python(dest: &Path) -> Result<()> {
    copy_python_from(&python_base()?, dest)
}
