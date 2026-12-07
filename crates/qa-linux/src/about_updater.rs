// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! `thoron-qa-linux about-updater-check`: what the About page says about updates, and what the updater asks for,
//! in a real build (ROADMAP P3.9, P3.20). The Linux about-and-updater check runs it inside its test machines (it
//! ran the Python file there). The check itself is thoron-qa-mail's ([`thoron_qa_mail::about_updater_check`]); its
//! whole description is [`DOC`], with this program's name in its command line.

use std::io::Write;
use std::path::PathBuf;

use thoron_common::pyargs::{Kind, Opt};
use thoron_qa_mail::about_updater_check;

use crate::cli;

pub use thoron_qa_mail::texts::ABOUT_UPDATER_DOC as DOC;

pub fn cli(argv: &[String], out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    let opts = [
        Opt::new("--browser", Kind::Text).required(),
        Opt::new("--work", Kind::Text)
            .required()
            .help("a scratch folder; `about-updater` is made in it"),
        Opt::new("--expect-key", Kind::Flag).help("the build has an update key"),
        Opt::new("--wait", Kind::Float).help("seconds the About page is given (default 8)"),
    ];
    let prog = format!("{} about-updater-check", cli::PROGRAM);
    let description = DOC.replace("thoron-qa-mail about-updater-check", &prog);
    let a = match cli::parse(&prog, &description, &opts, argv, out, err) {
        Ok(a) => a,
        Err(code) => return code,
    };
    about_updater_check::main(
        &PathBuf::from(a.get("--browser").unwrap_or_default()),
        &PathBuf::from(a.get("--work").unwrap_or_default()),
        a.flag("--expect-key"),
        a.float("--wait").unwrap_or(8.0),
        out,
        err,
    )
}
