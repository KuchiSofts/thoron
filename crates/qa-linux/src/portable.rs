// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! `thoron-qa-linux linux-portable-check`: the Linux portable package on a clean Ubuntu machine (ROADMAP P2.9, P3.12),
//! run on Windows. Its whole description, its help, is [`DOC`]. Inside the machine it runs `thoron-qa cdp` and
//! `thoron-qa-linux linux-portable-update` of the Linux build of the tools.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use thoron_common::pyargs::{Kind, Opt};
use thoron_qa::error::Result;
use thoron_qa::linux_package_check::{read, sandbox_on, wsl_path};
use thoron_qa::py;
use thoron_qa::wsl_test_vm as vm;

use crate::cli;
use crate::machine::{self, head, push, repr, tail, Steps};
use crate::portable_update;

pub use crate::texts::{PORTABLE_DOC as DOC, PORTABLE_SCRIPT as SCRIPT};

pub const MACHINE: &str = "thoron-test-2404";
pub const FOLDER: &str = "Thoron portable \u{e9} \u{422}\u{435}\u{441}\u{442}";
pub const MOVED: &str = "Thoron moved \u{fc} \u{416}";

/// The programs of the Linux build that go into the machine.
pub const PROGRAMS: [&str; 2] = ["thoron-qa", "thoron-qa-linux"];

/// What the results in `out` say, step by step.
pub fn problems(out: &Path) -> Steps {
    let r = |name: &str| read(out, name);
    let mut found = machine::steps(&["starts", "moved", "sandbox"]);
    if r("reached") != "done" {
        push(
            &mut found,
            "starts",
            format!(
                "the run stopped (deps {}, unpack {})",
                repr(&r("deps_exit")),
                repr(&r("unpack_exit"))
            ),
        );
    }
    if r("first-ran") != "running" {
        push(
            &mut found,
            "starts",
            format!("the browser did not stay open 20 s: {}", tail(&r("first-run.txt"), 300)),
        );
    }
    if !r("first-version.json").contains("\"Browser\"") {
        push(
            &mut found,
            "starts",
            format!("DevTools did not answer: {}", repr(head(&r("first-version.json"), 200))),
        );
    }
    if r("profile-made") != "yes" {
        push(&mut found, "starts", "the package's own User Data holds no profile");
    }
    if !r("config-thoron").is_empty() {
        push(&mut found, "starts", "the portable copy wrote into ~/.config/thoron");
    }
    if r("moved-ran") != "running" || r("moved-profile") != "yes" {
        push(
            &mut found,
            "moved",
            "after the move the browser did not open on the package's own profile",
        );
    }
    if !r("moved-version.json").contains("\"Browser\"") {
        push(
            &mut found,
            "moved",
            format!(
                "DevTools did not answer after the move: {}",
                repr(head(&r("moved-version.json"), 200))
            ),
        );
    }
    // the launcher ends with the browser's own exit code: 128 and the signal when a crash ended it
    for (file, step) in [("first-exit", "starts"), ("moved-exit", "moved")] {
        if ["132", "133", "134", "135", "136", "139"].contains(&r(file).as_str()) {
            push(
                &mut found,
                step,
                format!("the browser crashed while it closed (exit code {})", r(file)),
            );
        }
    }
    for (file, step) in [("first-stayed", "starts"), ("moved-stayed", "moved")] {
        if !r(file).is_empty() {
            push(
                &mut found,
                step,
                format!("the browser was asked to close and {}", r(file)),
            );
        }
    }
    machine::extend(&mut found, "sandbox", sandbox_on(&r("sandbox.txt")));
    let update = r("update.json");
    if update.is_empty() && !r("update.txt").is_empty() {
        found.push((
            "update".into(),
            vec![format!(
                "the update ran and wrote no results: {}",
                tail(&r("update.txt"), 300)
            )],
        ));
    }
    if !update.is_empty() {
        let steps = match py::loads(&update) {
            Ok(results) => portable_update::problems(&results, &format!("/home/tester/{MOVED}/ThoronPortable")),
            Err(_) => vec![(
                "update".into(),
                vec![format!(
                    "the update's results could not be read: {}",
                    repr(head(&update, 200))
                )],
            )],
        };
        for (step, issues) in steps {
            found.push((format!("update: {step}"), issues));
        }
    }
    found
}

/// The command line.
pub struct Options {
    pub archive: PathBuf,
    pub deb: PathBuf,
    pub root: PathBuf,
    pub work: PathBuf,
    pub machine: String,
    pub linux_tools: PathBuf,
}

fn run(a: &Options) -> Result<Steps> {
    vm::restore(&a.root, &a.machine)?;
    let work = machine::resolve(&a.work);
    machine::fresh(&work)?;
    machine::linux_tools(&a.linux_tools, &work.join("tools"), &PROGRAMS)?;
    let script = work.join("check.sh");
    fs::write(
        &script,
        vm::waiting_for_dpkg_lock(&SCRIPT.replace("__FOLDER__", FOLDER).replace("__MOVED__", MOVED)),
    )?;
    let args = vec![
        "bash".to_string(),
        wsl_path(&script)?,
        wsl_path(&work)?,
        wsl_path(&machine::resolve(&a.archive))?,
        wsl_path(&machine::resolve(&a.deb))?,
    ];
    let done = machine::as_root(&a.machine, &args, 2400.0)?;
    machine::keep(&work.join("run-output.txt"), &done)?;
    Ok(problems(&work.join("out")))
}

pub fn main(a: &Options, out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    let steps = match run(a) {
        Ok(steps) => steps,
        Err(e) => return machine::stopped(err, &e),
    };
    let failed = machine::print_steps(out, &steps);
    machine::verdict(out, "LINUX PORTABLE CHECK", failed)
}

pub fn cli(argv: &[String], out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    let opts = [
        Opt::new("--archive", Kind::Text).required(),
        Opt::new("--deb", Kind::Text).required(),
        Opt::new("--root", Kind::Text).required(),
        Opt::new("--work", Kind::Text).required(),
        Opt::new("--machine", Kind::Text).choices(&vm::MACHINES),
        Opt::new("--linux-tools", Kind::Text).required().help(cli::LINUX_TOOLS),
    ];
    let prog = format!("{} linux-portable-check", cli::PROGRAM);
    let a = match cli::parse(&prog, DOC, &opts, argv, out, err) {
        Ok(a) => a,
        Err(code) => return code,
    };
    let path = |name: &str| PathBuf::from(a.get(name).unwrap_or_default());
    let options = Options {
        archive: path("--archive"),
        deb: path("--deb"),
        root: path("--root"),
        work: path("--work"),
        machine: a.get("--machine").unwrap_or(MACHINE).to_string(),
        linux_tools: path("--linux-tools"),
    };
    main(&options, out, err)
}
