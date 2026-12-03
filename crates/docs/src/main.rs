// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! thoron-docs: the docs and privacy linter, the README's roadmap section, and the wiki's publication.

use std::io::{self, BufWriter, Write};
use std::path::PathBuf;
use std::process::ExitCode;

use thoron_common::paths::repository;
use thoron_docs::{check, roadmap, wiki};
use thoron_pytext::args::{parse, ArgError, Spec};

const USAGE: &str = "\
Thoron's docs tools.

Usage:
    thoron-docs check [--root REPO] [--private]
    thoron-docs roadmap [--root REPO] [--check]
    thoron-docs publish-wiki --repo <owner>/<name> [--source docs/wiki] [--dry-run]

The repository is the one that holds the current folder unless --root names it.
thoron-docs <command> --help tells more about each.";

const CHECK: &str = "\
Docs and privacy linter - part of the definition of done for every change.

Checks: relative links (inline, reference-style, nested badges, HTML href/src) resolve to files that
exist with exact case, inside the repository and not git-ignored; CHANGELOG has [Unreleased],
well-formed releases and the short form (one line per change under Added, Changed, Fixed, Removed and
Security); the wiki pages in docs/wiki have a home page and link only to pages that exist; ROADMAP has
its date, legend and unique task IDs; with --private, every text
file we author contains no personal paths, personal e-mails or entries from the owner's
private-strings list (never echoed), and nothing that describes one particular PC: no path on a
drive other than C: (examples use the C: drive or a <placeholder>) and no exact CPU or GPU model (a build
note names the class: cores and memory). A line containing \"privacy-check: allow\" is skipped (test
fixtures only).
    thoron-docs check [--root REPO] [--private]

    --root REPO   repository root (default: the repository holding the current folder)
    --private     also scan files we author for personal data";

const ROADMAP: &str = "\
Generate the README's roadmap and progress section from ROADMAP.md, the single source of truth.

Rewrites only the text between <!-- roadmap:start --> and <!-- roadmap:end --> in README.md.
`thoron-docs check` fails when that section is out of date, so every change keeps it current.
    thoron-docs roadmap [--root REPO] [--check]

    --check   exit 1 if README.md is out of date; write nothing";

const PUBLISH_WIKI: &str = "\
Publish the project wiki from `docs/wiki/` (ROADMAP D.9).

The wiki's pages live in the repository, so they are reviewed, linted and versioned with everything else.
This copies them to the wiki of the GitHub repository: every `*.md` directly in `docs/wiki/` becomes a
page, and a page that is gone from there is removed. It is a step of every release.

    thoron-docs publish-wiki --repo <owner>/<name> [--source docs/wiki] [--dry-run]

It clones the wiki into a temporary folder, copies, commits with time stamps in UTC and pushes. GitHub
creates a wiki's repository only when its first page is saved on the website; until then this says so.
Exit status: 0 published or nothing to do, 1 it could not publish.

    --repo       <owner>/<name> on GitHub
    --dry-run    show what would change; publish nothing";

fn refuse(text: &str, usage: &str) -> ExitCode {
    eprintln!("thoron-docs: {text}\n\n{usage}");
    ExitCode::from(2)
}

fn fail(text: impl std::fmt::Display) -> ExitCode {
    eprintln!("thoron-docs: {text}");
    ExitCode::from(1)
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some((command, rest)) = args.split_first() else {
        return refuse("a command is needed", USAGE);
    };
    let (usage, specs): (&str, &[Spec]) = match command.as_str() {
        "check" => (CHECK, &[Spec::value("--root"), Spec::flag("--private")]),
        "roadmap" => (ROADMAP, &[Spec::value("--root"), Spec::flag("--check")]),
        "publish-wiki" => (
            PUBLISH_WIKI,
            &[Spec::value("--repo"), Spec::value("--source"), Spec::flag("--dry-run")],
        ),
        "-h" | "--help" => {
            println!("{USAGE}");
            return ExitCode::SUCCESS;
        }
        other => return refuse(&format!("unknown command {other}"), USAGE),
    };
    let options = match parse(rest, specs) {
        Ok(options) => options,
        Err(ArgError::Help) => {
            println!("{usage}");
            return ExitCode::SUCCESS;
        }
        Err(ArgError::Usage(text)) => return refuse(&text, usage),
    };
    let root = options.value("--root").map_or_else(repository, PathBuf::from);
    match command.as_str() {
        "check" => {
            let mut out = BufWriter::new(io::stdout().lock());
            let done = check::run(
                &root,
                options.flag("--private"),
                &check::private_strings_file(),
                &mut out,
            );
            let _ = out.flush();
            match done {
                Ok(code) => ExitCode::from(code),
                Err(e) => fail(e),
            }
        }
        "roadmap" => match roadmap::run(&root, options.flag("--check")) {
            Ok((line, code)) => {
                println!("{line}");
                ExitCode::from(code)
            }
            Err(e) => fail(e),
        },
        _ => {
            let repo = match options.required("--repo") {
                Ok(repo) => repo,
                Err(ArgError::Usage(text)) => return refuse(&text, usage),
                Err(ArgError::Help) => return ExitCode::SUCCESS,
            };
            let source = options
                .value("--source")
                .map_or_else(|| repository().join("docs").join("wiki"), PathBuf::from);
            let dry_run = options.flag("--dry-run");
            match wiki::publish(repo, &source, dry_run, None, None) {
                Ok(touched) => {
                    println!("{}", wiki::summary(&touched, dry_run));
                    ExitCode::SUCCESS
                }
                Err(e) => {
                    println!("wiki: {e}");
                    ExitCode::from(1)
                }
            }
        }
    }
}
