// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! depot_tools' own Python, found on a `PATH` as its python3.bat finds it.

use std::fs;
use std::path::{Path, PathBuf};

use crate::python::TempDir;
use crate::python_program::depot_tools_python;

/// A folder as depot_tools leaves it after its first run: the file that names the Python's folder, and the
/// program in it.
fn depot_tools(folder: &Path, said: &str, program_below: Option<&str>) {
    fs::create_dir_all(folder).unwrap();
    fs::write(folder.join("python3_bin_reldir.txt"), said).unwrap();
    if let Some(below) = program_below {
        let bin = folder.join(below);
        fs::create_dir_all(&bin).unwrap();
        fs::write(bin.join("python3.exe"), b"").unwrap();
    }
}

fn path_of(folders: &[PathBuf]) -> std::ffi::OsString {
    std::env::join_paths(folders).unwrap()
}

#[test]
fn the_python_depot_tools_downloaded_is_found_on_the_path() {
    let work = TempDir::new("thoron-python-program-").unwrap();
    let plain = work.path().join("plain");
    let depot = work.path().join("depot_tools");
    fs::create_dir_all(&plain).unwrap();
    // what depot_tools writes: the folder, then a line end
    let below = Path::new("bootstrap-3@3_11_9_chromium_41_bin")
        .join("python3")
        .join("bin");
    let below = below.to_str().unwrap();
    depot_tools(&depot, &format!("{below}\r\n"), Some(below));
    let found = depot_tools_python(&path_of(&[plain.clone(), depot.clone()]));
    assert_eq!(found, Some(depot.join(below).join("python3.exe")));
    // a folder of the path that is not a depot_tools is passed by
    assert_eq!(depot_tools_python(&path_of(&[plain])), None);
    assert_eq!(depot_tools_python(std::ffi::OsStr::new("")), None);
}

#[test]
fn a_depot_tools_that_has_not_downloaded_its_python_is_passed_by() {
    let work = TempDir::new("thoron-python-program-").unwrap();
    // never run: no file at all
    let fresh = work.path().join("fresh");
    fs::create_dir_all(&fresh).unwrap();
    // the file is there, the program is not (a download that did not end)
    let half = work.path().join("half");
    depot_tools(&half, "bootstrap\\python3\\bin", None);
    let ready = work.path().join("ready");
    depot_tools(&ready, "py", Some("py"));
    assert_eq!(depot_tools_python(&path_of(&[fresh.clone(), half.clone()])), None);
    assert_eq!(
        depot_tools_python(&path_of(&[fresh, half, ready.clone()])),
        Some(ready.join("py").join("python3.exe"))
    );
}

#[test]
fn a_python_outside_its_depot_tools_is_not_taken() {
    let work = TempDir::new("thoron-python-program-").unwrap();
    let outside = work.path().join("outside");
    fs::create_dir_all(&outside).unwrap();
    fs::write(outside.join("python3.exe"), b"").unwrap();
    // the file points above its folder, or names a full path
    let up = work.path().join("up");
    depot_tools(&up, "..\\outside", None);
    depot_tools(&work.path().join("up2"), "../outside", None);
    let full = work.path().join("full");
    depot_tools(&full, outside.to_str().unwrap(), None);
    let empty = work.path().join("empty");
    depot_tools(&empty, "  \n", None);
    fs::write(empty.join("python3.exe"), b"").unwrap();
    for folder in [up, work.path().join("up2"), full, empty] {
        assert_eq!(
            depot_tools_python(&path_of(std::slice::from_ref(&folder))),
            None,
            "{folder:?}"
        );
    }
}

#[test]
fn the_current_folder_is_never_looked_at() {
    // an empty entry or a relative one of the path means the current folder to the system; a file planted there
    // must not choose the Python
    let name = format!("thoron-python-program-{}", std::process::id());
    let here = TempDir::adopt(std::env::current_dir().unwrap().join(&name));
    depot_tools(here.path(), "bin", Some("bin"));
    // one folder, below the current one: named from there it is passed by, named in full it is taken
    assert!(Path::new(&name).join("bin").join("python3.exe").is_file());
    assert_eq!(
        depot_tools_python(&path_of(&[PathBuf::from(&name), PathBuf::new()])),
        None
    );
    assert_eq!(
        depot_tools_python(&path_of(&[PathBuf::new(), here.path().to_path_buf()])),
        Some(here.path().join("bin").join("python3.exe"))
    );
}
