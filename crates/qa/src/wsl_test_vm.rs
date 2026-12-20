// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! `thoron-qa wsl-test-vm`: Ubuntu test machines that go back to a clean state in one step (ROADMAP Q.6), as WSL
//! distributions. Its whole description is [`WSL_VM_DOC`], the help of `thoron-qa wsl-test-vm`.
//!
//! Only distributions whose name starts with `thoron-test-` are ever touched ([`checked_name`] refuses any other
//! before WSL is called at all); a person's own distributions are never named, stopped or changed.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::error::{Error, Result};
use crate::process::{self, Output};
use crate::{files, py};

pub use crate::texts::WSL_VM_DOC;

pub const PREFIX: &str = "thoron-test-";
pub const MACHINES: [&str; 2] = ["thoron-test-2404", "thoron-test-2604"];

/// How WSL is called: `wsl.exe` with these arguments and a time limit. Tests give their own.
pub type Wsl<'a> = &'a dyn Fn(&[&str], f64) -> Result<Output>;

/// `_wsl()`: wsl.exe run to its end, its output kept.
pub fn wsl(args: &[&str], timeout: f64) -> Result<Output> {
    process::run(Command::new("wsl.exe").args(args), Some(timeout))
}

/// `_text()`: wsl.exe's own messages are UTF-16; a command's output inside a distribution is not.
pub fn text(raw: &[u8]) -> String {
    if raw.starts_with(&[0xff, 0xfe]) || (raw.len() > 1 && raw[1] == 0) {
        let units: Vec<u16> = raw.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
        let mut out = String::from_utf16_lossy(&units);
        if raw.len() % 2 == 1 {
            out.push('\u{fffd}');
        }
        return out;
    }
    String::from_utf8_lossy(raw).into_owned()
}

/// The name when it is a test machine's; [`Error::Vm`] for any other.
pub fn checked_name(name: &str) -> Result<&str> {
    let rest = name.strip_prefix(PREFIX);
    let alnum = rest
        .map(|rest| rest.replace('-', ""))
        .is_some_and(|s| !s.is_empty() && s.chars().all(char::is_alphanumeric));
    if !alnum {
        return Err(Error::Vm(format!(
            "{} is not a test machine (its name must start with {})",
            thoron_common::python::repr(name),
            thoron_common::python::repr(PREFIX)
        )));
    }
    Ok(name)
}

/// The WSL distributions there are.
pub fn installed(wsl: Wsl) -> Result<Vec<String>> {
    let out = text(&wsl(&["--list", "--quiet"], 60.0)?.stdout);
    Ok(py::splitlines(&out)
        .into_iter()
        .map(|line| py::strip(line).trim_matches('\0').to_string())
        .filter(|line| !line.is_empty())
        .collect())
}

/// Where a machine's clean snapshot is.
pub fn snapshot(root: &Path, name: &str) -> Result<PathBuf> {
    Ok(root.join("clean").join(format!("{}.tar", checked_name(name)?)))
}

/// The machine thrown away and imported again from its clean snapshot, and the Start menu folder WSLg made for it on
/// this PC taken away ([`remove_start_menu_folder_in`]).
pub fn restore(root: &Path, name: &str) -> Result<()> {
    restore_with(&wsl, root, name)?;
    #[cfg(windows)]
    if let Some(programs) = crate::win::shell_folder(crate::win::CSIDL_PROGRAMS) {
        remove_start_menu_folder_in(&programs, name)?;
    }
    Ok(())
}

/// The folder WSLg makes in the person's Start menu programs (`programs`) for a distribution's desktop apps when it
/// runs: `<programs>\<name>`, for a test machine only ([`checked_name`]).
pub fn start_menu_folder(programs: &Path, name: &str) -> Result<PathBuf> {
    Ok(programs.join(checked_name(name)?))
}

/// A test machine's Start menu folder taken away, so a check leaves nothing in the Start menu: only the `.lnk` files
/// in it (never one reached through a link, and nothing in a folder that is a link), then the folder itself once
/// nothing else is in it. How many shortcuts went.
pub fn remove_start_menu_folder_in(programs: &Path, name: &str) -> Result<usize> {
    let folder = start_menu_folder(programs, name)?;
    let os = |e: std::io::Error, path: &Path| files::os_error(&e, path);
    match std::fs::symlink_metadata(&folder) {
        Ok(meta) if meta.is_dir() && !is_link(&meta) => {}
        _ => return Ok(0),
    }
    let mut removed = 0;
    for entry in std::fs::read_dir(&folder).map_err(|e| os(e, &folder))? {
        let path = entry.map_err(|e| os(e, &folder))?.path();
        let meta = std::fs::symlink_metadata(&path).map_err(|e| os(e, &path))?;
        if meta.is_file() && !is_link(&meta) && path.extension().is_some_and(|x| x.eq_ignore_ascii_case("lnk")) {
            std::fs::remove_file(&path).map_err(|e| os(e, &path))?;
            removed += 1;
        }
    }
    if std::fs::read_dir(&folder).map_err(|e| os(e, &folder))?.next().is_none() {
        std::fs::remove_dir(&folder).map_err(|e| os(e, &folder))?;
    }
    Ok(removed)
}

/// A symbolic link, or on Windows any reparse point (a junction too).
fn is_link(meta: &std::fs::Metadata) -> bool {
    #[cfg(windows)]
    let reparse = {
        use std::os::windows::fs::MetadataExt;
        meta.file_attributes() & 0x400 != 0 // FILE_ATTRIBUTE_REPARSE_POINT
    };
    #[cfg(not(windows))]
    let reparse = false;
    reparse || meta.file_type().is_symlink()
}

pub fn restore_with(wsl: Wsl, root: &Path, name: &str) -> Result<()> {
    let name = checked_name(name)?;
    let tar = snapshot(root, name)?;
    if !tar.is_file() {
        return Err(Error::Vm(format!(
            "no clean snapshot of {name} at {}",
            files::py_path(&tar)
        )));
    }
    let both = |done: &Output| {
        let mut all = done.stdout.clone();
        all.extend_from_slice(&done.stderr);
        py::strip(&text(&all)).to_string()
    };
    if installed(wsl)?.iter().any(|n| n == name) {
        let done = wsl(&["--unregister", name], 900.0)?;
        if done.code != 0 {
            return Err(Error::Vm(format!("{name} could not be removed: {}", both(&done))));
        }
    }
    let place = root.join(name);
    std::fs::create_dir_all(&place).map_err(|e| files::os_error(&e, &place))?;
    // str(path): the separators as Python writes them
    let place_text = files::py_path(&place);
    let tar_text = files::py_path(&tar);
    let done = wsl(&["--import", name, &place_text, &tar_text], 900.0)?;
    if done.code != 0 {
        return Err(Error::Vm(format!("{name} could not be imported: {}", both(&done))));
    }
    Ok(())
}

/// What a check's script does first (ROADMAP P2.36): Ubuntu's daily apt jobs stopped, the same five units on 24.04
/// and 26.04 (a running unattended upgrade is asked to stop and finishes the package it is on; the stop waits for
/// it), so they hold dpkg's lock no longer than that...
pub const APT_JOBS_STOP: &str = "systemctl stop apt-daily.timer apt-daily-upgrade.timer apt-daily.service \
                                 apt-daily-upgrade.service unattended-upgrades.service 2>/dev/null || true";
/// ...and the apt setting it then writes, and where: apt waits up to ten minutes for dpkg's lock instead of stopping
/// at once.
pub const APT_LOCK_WAIT: &str = "DPkg::Lock::Timeout \"600\";";
pub const APT_LOCK_WAIT_FILE: &str = "/etc/apt/apt.conf.d/99thoron-check-lock-wait";

/// A script a check runs as root in a test machine, made to wait for dpkg's lock: on a fresh machine Ubuntu's
/// unattended upgrades may hold it while the check installs, and apt then stops at once ("Could not get lock
/// /var/lib/dpkg/lock-frontend"). Right after its `#!` line the script runs [`APT_JOBS_STOP`] and writes
/// [`APT_LOCK_WAIT`] into apt's configuration, so every apt and apt-get it starts waits for whatever still holds the
/// lock, those of the tools it runs included. dpkg itself has no such wait, so the scripts change packages with
/// apt-get only (a removal too, never `dpkg -r`); dpkg's queries and `dpkg --add-architecture` take no lock.
/// shortcut: `apt-get update` takes the package lists' own lock, which this setting does not cover (apt stops at once
/// when Ubuntu's daily update holds it); no check has met it so far; wait for that lock too if one does.
pub fn waiting_for_dpkg_lock(script: &str) -> String {
    let first = format!(
        "# Ubuntu's daily apt jobs stopped, and apt waits for dpkg's lock (ROADMAP P2.36)\n{APT_JOBS_STOP}\n\
         echo '{APT_LOCK_WAIT}' > {APT_LOCK_WAIT_FILE}\n"
    );
    match script.split_once('\n') {
        Some((shebang, rest)) if shebang.starts_with("#!") => format!("{shebang}\n{first}{rest}"),
        _ => first + script,
    }
}

/// `command` as the machine's user `tester`; its output is passed on. Its exit code.
pub fn run(name: &str, command: &[String], timeout: f64, out: &mut dyn Write, err: &mut dyn Write) -> Result<i64> {
    let mut args = vec!["-d", checked_name(name)?, "-u", "tester", "--"];
    args.extend(command.iter().map(String::as_str));
    let done = wsl(&args, timeout)?;
    let _ = out.write_all(text(&done.stdout).as_bytes());
    let _ = err.write_all(text(&done.stderr).as_bytes());
    Ok(done.code)
}

/// What `thoron-qa wsl-test-vm` is asked to do.
pub enum Action {
    List {
        root: PathBuf,
    },
    Restore {
        root: PathBuf,
        name: String,
    },
    Run {
        name: String,
        timeout: f64,
        command: Vec<String>,
    },
}

/// `main()`: the exit code (the command's own for `run`).
pub fn main(action: &Action, out: &mut dyn Write, err: &mut dyn Write) -> i64 {
    let done = (|| -> Result<i64> {
        match action {
            Action::List { root } => {
                let have = installed(&wsl)?;
                for name in MACHINES {
                    let _ = writeln!(
                        out,
                        "{name}: {}, clean snapshot {}",
                        if have.iter().any(|n| n == name) {
                            "installed"
                        } else {
                            "not installed"
                        },
                        if snapshot(root, name)?.is_file() {
                            "there"
                        } else {
                            "missing"
                        }
                    );
                }
                Ok(0)
            }
            Action::Restore { root, name } => {
                restore(root, name)?;
                let _ = writeln!(out, "{name}: restored to its clean snapshot");
                Ok(0)
            }
            Action::Run { name, timeout, command } => {
                let command = match command.split_first() {
                    Some((first, rest)) if first == "--" => rest,
                    _ => command.as_slice(),
                };
                run(name, command, *timeout, out, err)
            }
        }
    })();
    match done {
        Ok(code) => code,
        Err(e) if matches!(e, Error::Vm(_) | Error::Expired(_)) || e.is_os() => {
            let _ = writeln!(out, "error: {e}");
            1
        }
        Err(e) => {
            let _ = writeln!(err, "{}", e.line());
            1
        }
    }
}
