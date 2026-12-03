// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! tools/qa/linux_sse4_smoke_check.py: the Linux SSE4 package on an emulated processor without AVX (ROADMAP
//! P2.7), run on Windows. Its whole description is [`DOC`], the help of `thoron-qa-linux linux-sse4-smoke-check`.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use thoron_common::pyargs::{Kind, Opt};
use thoron_qa::error::Result;
use thoron_qa::linux_package_check::{read, wsl_path};
use thoron_qa::wsl_test_vm as vm;

use crate::cli;
use crate::machine::{self, head, push, repr, tail, Read, Steps};

pub use crate::texts::{SSE4_DOC as DOC, SSE4_PAGE as PAGE, SSE4_SCRIPT as SCRIPT};

pub const STEPS: [&str; 4] = ["install", "version", "page", "control"];
pub const CPU: &str = "Westmere";

/// What the results say, step by step; `read(name)` gives a result file's text ("" when missing).
pub fn problems(read: Read) -> Steps {
    let mut out = machine::steps(&STEPS);
    for (name, what) in [
        ("qemu_exit", "QEMU"),
        ("sse4_exit", "the SSE4 package"),
        ("avx2_exit", "the AVX2 package"),
    ] {
        if read(name) != "0" {
            push(
                &mut out,
                "install",
                format!("{what} did not install (exit {})", repr(&read(name))),
            );
        }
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
        if !read(&format!("dom-{run}.txt")).contains("sse4 smoke 42") {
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
    if read("dom-control.txt").contains("sse4 smoke 42") {
        push(
            &mut out,
            "control",
            "the AVX2 package printed the page on a processor without AVX: the emulation did not refuse AVX, so \
             the SSE4 result shows nothing",
        );
    } else if read("avx2_exit") == "0" && read("control-exit").is_empty() {
        push(&mut out, "control", "the AVX2 package's start left no result");
    }
    out
}

/// One machine: put back to its clean state, both packages installed and run in turn.
pub fn run_machine(name: &str, root: &Path, work: &Path, deb: &Path, control: &Path) -> Result<Steps> {
    vm::restore(root, name)?;
    let folder = work.join(name);
    machine::fresh(&folder)?;
    let script = folder.join("check.sh");
    fs::write(&script, SCRIPT.replace("$CPU", CPU))?;
    let out = folder.join("out");
    let args = vec![
        "env".to_string(),
        format!("PAGE_URL={PAGE}"),
        "bash".into(),
        wsl_path(&script)?,
        wsl_path(deb)?,
        wsl_path(control)?,
        wsl_path(&out)?,
    ];
    let done = machine::as_root(name, &args, 7200.0)?;
    machine::keep(&folder.join("run-output.txt"), &done)?;
    Ok(problems(&|n| read(&out, n)))
}

/// The command line.
pub struct Options {
    pub deb: PathBuf,
    pub control: PathBuf,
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
            &machine::resolve(&a.deb),
            &machine::resolve(&a.control),
        );
        match found {
            Ok(steps) => failed += machine::print_steps(out, &steps),
            Err(e) => return machine::stopped(err, &e),
        }
    }
    machine::verdict(out, "LINUX SSE4 SMOKE CHECK", failed)
}

pub fn cli(argv: &[String], out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    let opts = [
        Opt::new("--deb", Kind::Text).required(),
        Opt::new("--control", Kind::Text).required(),
        Opt::new("--root", Kind::Text).required(),
        Opt::new("--work", Kind::Text).required(),
        Opt::new("--machine", Kind::List),
    ];
    let prog = format!("{} linux-sse4-smoke-check", cli::PROGRAM);
    let description = cli::doc(DOC, "linux_sse4_smoke_check", "linux-sse4-smoke-check");
    let a = match cli::parse(&prog, &description, &opts, argv, out, err) {
        Ok(a) => a,
        Err(code) => return code,
    };
    let path = |name: &str| PathBuf::from(a.get(name).unwrap_or_default());
    let options = Options {
        deb: path("--deb"),
        control: path("--control"),
        root: path("--root"),
        work: path("--work"),
        machines: a.list("--machine"),
    };
    main(&options, out, err)
}
