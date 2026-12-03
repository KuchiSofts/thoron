// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! tools/qa/linux_per_user_install_check.py: Thoron installed for one Linux user, with its update timer (ROADMAP
//! P3.10, design 7.5a), run on Windows. Its whole description is [`DOC`], the help of
//! `thoron-qa-linux linux-per-user-install-check`.

use std::collections::BTreeSet;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use thoron_common::pyargs::{Kind, Opt};
use thoron_qa::error::Result;
use thoron_qa::linux_package_check::{read, wsl_path};
use thoron_qa::py;
use thoron_qa::wsl_test_vm as vm;

use crate::cli;
use crate::machine::{self, head, list_repr, push, repr, tail, Read, Steps};

pub use crate::texts::{PER_USER_DOC as DOC, PER_USER_SCRIPT as SCRIPT};

pub const STEPS: [&str; 5] = ["no admin", "install", "timer run", "profile", "removed"];

fn lines(text: &str) -> BTreeSet<String> {
    py::splitlines(text)
        .into_iter()
        .filter(|line| !py::strip(line).is_empty())
        .map(String::from)
        .collect()
}

/// What the results say, step by step; `read(name)` gives a result file's text ("" when missing).
pub fn problems(read: Read) -> Steps {
    let mut out = machine::steps(&STEPS);
    if read("deps_exit") != "0" {
        push(
            &mut out,
            "install",
            format!(
                "the browser's libraries did not install: {}",
                tail(&read("apt-deps.txt"), 200)
            ),
        );
    }
    if !read("sudo-asked.txt").is_empty() {
        push(
            &mut out,
            "no admin",
            format!(
                "administrator rights were asked for: {}",
                head(&read("sudo-asked.txt"), 200)
            ),
        );
    }
    if read("install_exit") != "0" {
        push(
            &mut out,
            "install",
            format!(
                "the install ended with {}: {}",
                repr(&read("install_exit")),
                tail(&read("install.txt"), 300)
            ),
        );
    }
    let dest = lines(&read("dest.txt"));
    for name in ["Application", "thoron", "per-user", "install-for-this-user"] {
        if !dest.contains(name) {
            push(&mut out, "install", format!("~/.local/share/thoron holds no {name}"));
        }
    }
    if dest.contains("User Data") {
        push(&mut out, "install", "~/.local/share/thoron holds a profile folder");
    }
    if py::strip(&read("timer-enabled.txt")) != "enabled" || !read("timers.txt").contains("thoron-update.timer") {
        push(
            &mut out,
            "install",
            format!(
                "the timer is not enabled: {}",
                repr(py::strip(&read("timer-enabled.txt")))
            ),
        );
    }
    let shown = read("service-show.txt");
    if read("service_exit") != "0" || !shown.contains("Result=success") || !shown.contains("ExecMainStatus=0") {
        push(
            &mut out,
            "timer run",
            format!(
                "the timer's job gave {}: {} {}",
                repr(&read("service_exit")),
                repr(py::strip(&shown)),
                repr(tail(&read("service-start.txt"), 200))
            ),
        );
    } else {
        let seconds = read("service_seconds");
        let seconds = if seconds.is_empty() {
            "9999".to_string()
        } else {
            seconds
        };
        if py::int(&seconds).is_none_or(|s| s > 300) {
            push(
                &mut out,
                "timer run",
                format!("the timer's job took {} s", read("service_seconds")),
            );
        }
    }
    // a headless start keeps its profile in ~/.config/thoron-headless (Chromium's rule), a start with a window
    // in ~/.config/thoron: both are the usual ones, never in the program's folder
    if py::strip(&read("profiles.txt")).is_empty() {
        push(&mut out, "profile", "the installed copy made no profile in ~/.config");
    }
    if lines(&read("dest-after-start.txt")).contains("User Data") {
        push(
            &mut out,
            "profile",
            "the installed copy made a profile in its program folder",
        );
    }
    if read("remove_exit") != "0" {
        push(
            &mut out,
            "removed",
            format!(
                "--remove ended with {}: {}",
                repr(&read("remove_exit")),
                tail(&read("remove.txt"), 200)
            ),
        );
    }
    if read("timers-after.txt").contains("thoron-update") {
        push(&mut out, "removed", "the timer is still there");
    }
    let before = lines(&read("before.txt"));
    // the browser's own data stays, as a profile does: its profiles, and the NSS certificate store Chromium
    // makes for the user on Linux (~/.local/share/pki, shared by every program that uses NSS); what the system
    // makes in a user's folder that is not Thoron's (an empty folder systemd made stays)
    let system = [
        "./.config",
        "./.local",
        "./.local/share",
        "./.config/systemd",
        "./.config/systemd/user",
        "./.local/share/applications",
        "./.local/share/systemd",
        "./.local/share/systemd/timers",
    ];
    let left: Vec<String> = lines(&read("after.txt"))
        .into_iter()
        .filter(|p| !before.contains(p))
        .filter(|p| !(p.starts_with("./.config/thoron") || p.starts_with("./.local/share/pki")))
        .filter(|p| !system.contains(&p.as_str()) && !p.starts_with("./.cache/") && p != "./.cache")
        .collect();
    if !left.is_empty() {
        push(
            &mut out,
            "removed",
            format!("left in the user's folder: {}", list_repr(&left[..left.len().min(8)])),
        );
    }
    out
}

/// One machine: put back to its clean state, the package unpacked, installed for the user and removed.
pub fn run_machine(name: &str, root: &Path, work: &Path, archive: &Path, deb: &Path) -> Result<Steps> {
    vm::restore(root, name)?;
    let folder = work.join(name);
    machine::fresh(&folder)?;
    let script = folder.join("check.sh");
    fs::write(&script, SCRIPT)?;
    let args = vec![
        "bash".to_string(),
        wsl_path(&script)?,
        wsl_path(&folder)?,
        wsl_path(archive)?,
        wsl_path(deb)?,
    ];
    let done = machine::as_root(name, &args, 3600.0)?;
    machine::keep(&folder.join("run-output.txt"), &done)?;
    let out = folder.join("out");
    Ok(problems(&|n| read(&out, n)))
}

/// The command line.
pub struct Options {
    pub archive: PathBuf,
    pub deb: PathBuf,
    pub root: PathBuf,
    pub work: PathBuf,
    pub machines: Vec<String>,
}

pub fn main(a: &Options, out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    let mut failed = 0;
    for name in machine::machines(&a.machines) {
        let _ = writeln!(out, "== {name}");
        let found = run_machine(
            &name,
            &a.root,
            &machine::resolve(&a.work),
            &machine::resolve(&a.archive),
            &machine::resolve(&a.deb),
        );
        match found {
            Ok(steps) => failed += machine::print_steps(out, &steps),
            Err(e) => return machine::stopped(err, &e),
        }
    }
    machine::verdict(out, "LINUX PER-USER INSTALL CHECK", failed)
}

pub fn cli(argv: &[String], out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    let opts = [
        Opt::new("--archive", Kind::Text).required(),
        Opt::new("--deb", Kind::Text).required(),
        Opt::new("--root", Kind::Text).required(),
        Opt::new("--work", Kind::Text).required(),
        Opt::new("--machine", Kind::List),
    ];
    let prog = format!("{} linux-per-user-install-check", cli::PROGRAM);
    let description = cli::doc(DOC, "linux_per_user_install_check", "linux-per-user-install-check");
    let a = match cli::parse(&prog, &description, &opts, argv, out, err) {
        Ok(a) => a,
        Err(code) => return code,
    };
    let path = |name: &str| PathBuf::from(a.get(name).unwrap_or_default());
    let options = Options {
        archive: path("--archive"),
        deb: path("--deb"),
        root: path("--root"),
        work: path("--work"),
        machines: a.list("--machine"),
    };
    main(&options, out, err)
}
