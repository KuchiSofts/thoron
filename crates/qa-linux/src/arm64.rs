// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! tools/qa/linux_arm64_smoke_check.py: the Linux ARM64 package run under emulation (ROADMAP P2b.3), run on
//! Windows. Its whole description is [`DOC`], the help of `thoron-qa-linux linux-arm64-smoke-check`.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;

use thoron_common::pyargs::{Kind, Opt};
use thoron_qa::error::Result;
use thoron_qa::linux_package_check::{read, wsl_path};
use thoron_qa::process;
use thoron_qa::wsl_test_vm as vm;

use crate::cli;
use crate::machine::{self, head, push, repr, tail, Read, Steps};

pub use crate::texts::{ARM64_DOC as DOC, ARM64_PAGE as PAGE, ARM64_SCRIPT as SCRIPT};

pub const STEPS: [&str; 3] = ["install", "version", "page"];

/// What the results say, step by step; `read(name)` gives a result file's text ("" when missing).
pub fn problems(read: Read) -> Steps {
    let mut out = machine::steps(&STEPS);
    if read("qemu_exit") != "0" {
        push(
            &mut out,
            "install",
            format!(
                "QEMU and ARM64's C library did not install: {}",
                tail(&read("apt-qemu.txt"), 300)
            ),
        );
    }
    if read("install_exit") != "0" {
        push(
            &mut out,
            "install",
            format!(
                "the ARM64 package did not install: {}",
                tail(&read("apt-thoron.txt"), 300)
            ),
        );
    }
    if !read("file.txt").contains("aarch64") {
        push(
            &mut out,
            "install",
            format!(
                "the installed program is not an ARM64 one: {}",
                head(&read("file.txt"), 120)
            ),
        );
    }
    if read("version_exit") != "0" || !read("version.txt").starts_with("Thoron ") {
        push(
            &mut out,
            "version",
            format!(
                "--version gave {}: {}",
                repr(&read("version_exit")),
                repr(head(&read("version.txt"), 120))
            ),
        );
    }
    for run in ["first", "second"] {
        if !read(&format!("dom-{run}.txt")).contains("arm64 smoke 42") {
            push(
                &mut out,
                "page",
                format!(
                    "the {run} start gave {} and no page: {}",
                    repr(&read(&format!("{run}-exit"))),
                    repr(tail(&read(&format!("stderr-{run}.txt")), 200))
                ),
            );
        }
    }
    out
}

/// One machine: put back to its clean state, the package installed, the machine restarted, the program run.
pub fn run_machine(name: &str, root: &Path, work: &Path, deb: &Path) -> Result<Steps> {
    vm::restore(root, name)?;
    let folder = work.join(name);
    machine::fresh(&folder)?;
    let script = folder.join("check.sh");
    fs::write(&script, SCRIPT)?;
    let out = folder.join("out");
    let distro = vm::checked_name(name)?;
    for step in ["install", "run"] {
        if step == "run" {
            // the emulation of ARM64 children works from the machine's next start on; only this test machine
            process::run(Command::new("wsl.exe").args(["--terminate", distro]), Some(120.0))?;
        }
        let args = vec![
            "env".to_string(),
            format!("PAGE_URL={PAGE}"),
            "bash".into(),
            wsl_path(&script)?,
            wsl_path(deb)?,
            wsl_path(&out)?,
            step.into(),
        ];
        let done = machine::as_root(name, &args, 3600.0)?;
        machine::keep(&folder.join(format!("run-{step}.txt")), &done)?;
    }
    Ok(problems(&|n| read(&out, n)))
}

/// The command line.
pub struct Options {
    pub deb: PathBuf,
    pub root: PathBuf,
    pub work: PathBuf,
    pub machines: Vec<String>,
}

pub fn main(a: &Options, out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    let mut failed = 0;
    for name in machine::machines(&a.machines) {
        let _ = writeln!(out, "== {name}");
        match run_machine(&name, &a.root, &machine::resolve(&a.work), &machine::resolve(&a.deb)) {
            Ok(steps) => failed += machine::print_steps(out, &steps),
            Err(e) => return machine::stopped(err, &e),
        }
    }
    machine::verdict(out, "LINUX ARM64 SMOKE CHECK", failed)
}

pub fn cli(argv: &[String], out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    let opts = [
        Opt::new("--deb", Kind::Text).required(),
        Opt::new("--root", Kind::Text).required(),
        Opt::new("--work", Kind::Text).required(),
        Opt::new("--machine", Kind::List),
    ];
    let prog = format!("{} linux-arm64-smoke-check", cli::PROGRAM);
    let description = cli::doc(DOC, "linux_arm64_smoke_check", "linux-arm64-smoke-check");
    let a = match cli::parse(&prog, &description, &opts, argv, out, err) {
        Ok(a) => a,
        Err(code) => return code,
    };
    let options = Options {
        deb: PathBuf::from(a.get("--deb").unwrap_or_default()),
        root: PathBuf::from(a.get("--root").unwrap_or_default()),
        work: PathBuf::from(a.get("--work").unwrap_or_default()),
        machines: a.list("--machine"),
    };
    main(&options, out, err)
}
