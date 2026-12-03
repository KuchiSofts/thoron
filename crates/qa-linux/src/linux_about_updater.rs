// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! tools/qa/linux_about_updater_check.py: the About page and the updater of a Linux copy (ROADMAP P3.23), run on
//! Windows. Its whole description is [`DOC`], the help of `thoron-qa-linux linux-about-updater-check`. Inside the
//! test machine it runs `thoron-qa-linux about-updater-check` of the Linux build of the tools (it ran
//! tools/qa/about_updater_check.py there).

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use thoron_common::pyargs::{Kind, Opt};
use thoron_qa::error::Result;
use thoron_qa::linux_package_check::{read, wsl_path};
use thoron_qa::py;
use thoron_qa::wsl_test_vm as vm;

use crate::cli;
use crate::machine::{self, push, tail, Read, Steps};

pub use crate::texts::{LINUX_ABOUT_UPDATER_DOC as DOC, LINUX_ABOUT_UPDATER_SCRIPT as SCRIPT};

pub const STEPS: [&str; 2] = ["deb", "portable"];

/// The programs of the Linux build that go into the machine.
pub const PROGRAMS: [&str; 1] = ["thoron-qa-linux"];

/// What the results say, step by step; `read(name)` gives a result file's text ("" when missing).
pub fn problems(read: Read) -> Steps {
    let mut out = machine::steps(&STEPS);
    if read("install_exit") != "0" {
        push(
            &mut out,
            "deb",
            format!("the .deb did not install: {}", tail(&read("apt-install.txt"), 300)),
        );
    }
    if read("unpack_exit") != "0" {
        push(&mut out, "portable", "the portable package did not unpack");
    }
    for step in STEPS {
        if read(&format!("{step}_exit")) != "0" {
            push(
                &mut out,
                step,
                format!(
                    "about_updater_check: {}",
                    py::strip(tail(&read(&format!("{step}.txt")), 400))
                ),
            );
        }
    }
    out
}

/// One machine: put back to its clean state, the .deb installed and the portable copy unpacked, each checked.
#[allow(clippy::too_many_arguments)]
pub fn run_machine(
    name: &str,
    root: &Path,
    work: &Path,
    deb: &Path,
    archive: &Path,
    expect_key: bool,
    linux_tools: &Path,
) -> Result<Steps> {
    vm::restore(root, name)?;
    let folder = work.join(name);
    machine::fresh(&folder)?;
    let script = folder.join("check.sh");
    fs::write(&script, SCRIPT)?;
    let tools = folder.join("tools");
    machine::linux_tools(linux_tools, &tools, &PROGRAMS)?;
    let args = vec![
        "bash".to_string(),
        wsl_path(&script)?,
        wsl_path(&folder)?,
        wsl_path(deb)?,
        wsl_path(archive)?,
        wsl_path(&tools)?,
        if expect_key { "--expect-key" } else { "" }.to_string(),
    ];
    let done = machine::as_root(name, &args, 2400.0)?;
    machine::keep(&folder.join("run-output.txt"), &done)?;
    let out = folder.join("out");
    Ok(problems(&|n| read(&out, n)))
}

/// The command line.
pub struct Options {
    pub deb: PathBuf,
    pub archive: PathBuf,
    pub root: PathBuf,
    pub work: PathBuf,
    pub machines: Vec<String>,
    pub expect_key: bool,
    pub linux_tools: PathBuf,
}

pub fn main(a: &Options, out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    let mut failed = 0;
    for name in machine::machines(&a.machines) {
        let _ = writeln!(out, "== {name}");
        let found = run_machine(
            &name,
            &a.root,
            &machine::resolve(&a.work),
            &machine::resolve(&a.deb),
            &machine::resolve(&a.archive),
            a.expect_key,
            &a.linux_tools,
        );
        match found {
            Ok(steps) => failed += machine::print_steps(out, &steps),
            Err(e) => return machine::stopped(err, &e),
        }
    }
    machine::verdict(out, "LINUX ABOUT UPDATER CHECK", failed)
}

pub fn cli(argv: &[String], out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    let opts = [
        Opt::new("--deb", Kind::Text).required(),
        Opt::new("--archive", Kind::Text).required(),
        Opt::new("--root", Kind::Text).required(),
        Opt::new("--work", Kind::Text).required(),
        Opt::new("--machine", Kind::List),
        Opt::new("--expect-key", Kind::Flag),
        Opt::new("--linux-tools", Kind::Text).required().help(cli::LINUX_TOOLS),
    ];
    let prog = format!("{} linux-about-updater-check", cli::PROGRAM);
    let description = cli::doc(DOC, "linux_about_updater_check", "linux-about-updater-check");
    let a = match cli::parse(&prog, &description, &opts, argv, out, err) {
        Ok(a) => a,
        Err(code) => return code,
    };
    let path = |name: &str| PathBuf::from(a.get(name).unwrap_or_default());
    let options = Options {
        deb: path("--deb"),
        archive: path("--archive"),
        root: path("--root"),
        work: path("--work"),
        machines: a.list("--machine"),
        expect_key: a.flag("--expect-key"),
        linux_tools: path("--linux-tools"),
    };
    main(&options, out, err)
}
