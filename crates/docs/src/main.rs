// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! thoron-docs: the docs and privacy linter, the README's roadmap section, and the wiki's publication.

use std::io::{self, BufWriter, Write};
use std::path::PathBuf;
use std::process::ExitCode;

use thoron_common::paths::repository;
use thoron_common::pyargs::{Opt, Parser};
use thoron_docs::{check, hidden, names, roadmap, wiki};

const USAGE: &str = "\
usage: thoron-docs [-h] {check,roadmap,names,hidden,publish-wiki} ...

Thoron's docs tools.

Commands:
    thoron-docs check [--root REPO] [--private]
    thoron-docs roadmap [--root REPO] [--check]
    thoron-docs names [--root REPO] [--at-most N] [--list]
    thoron-docs hidden --files-from FILE [--root REPO] [--allow-binary] [--allow-missing]
    thoron-docs publish-wiki --repo <owner>/<name> [--source docs/wiki] [--dry-run]

The repository is the one that holds the current folder unless --root names it.
thoron-docs <command> --help tells more about each.";

const CHECK: &str = "\
Docs and privacy linter - part of the definition of done for every change.

Checks: relative links (inline, reference-style, nested badges, HTML href/src) resolve to files that
exist with exact case, inside the repository and not git-ignored; CHANGELOG has [Unreleased],
well-formed releases and the short form (one line per change under Added, Changed, Fixed, Removed and
Security); the wiki pages in docs/wiki have a home page and link only to pages that exist; ROADMAP has
its date, legend and unique task IDs; the README's Chromium badge names the Chromium of
source/UPSTREAM.json and its release lines the newest release of the CHANGELOG; with --private, every text
file we author contains no personal paths, personal e-mails or entries from the owner's
private-strings list (never echoed), and nothing that describes one particular PC: no path on a
drive other than C: (examples use the C: drive or a <placeholder>) and no exact CPU or GPU model (a build
note names the class: cores and memory). A line containing \"privacy-check: allow\" is skipped (test
fixtures only).
    thoron-docs check [--root REPO] [--private]";

const ROADMAP: &str = "\
Generate the README's roadmap and progress section from ROADMAP.md, the single source of truth.

Rewrites only the text between <!-- roadmap:start --> and <!-- roadmap:end --> in README.md.
`thoron-docs check` fails when that section is out of date, so every change keeps it current.
    thoron-docs roadmap [--root REPO] [--check]";

const NAMES: &str = "\
Count the places of the repository that still say Thorium: Thoron is the name everywhere.

Kept, because the law or a fact needs them: CREDITS.md, NOTICE, LICENSE, docs/legal and tools/legal,
copyright lines, the Origin and Author headers of inherited patches, links to the upstream repositories,
and the released entries of CHANGELOG.md. Tracked file names that say Thorium count too.
    thoron-docs names [--root REPO] [--at-most N] [--list]
Exit status: 0, or 1 when more than N places say Thorium.";

const HIDDEN: &str = "\
Check the files named in a list for invisible characters in their content and in their names.

The list file holds one path per line, or paths separated by NUL bytes when it holds a NUL byte.
Paths are relative to the repository root. A path outside the repository or a symbolic link is a
problem. A path that is not there is a problem, or with --allow-missing is named and counted; a
folder is named and counted.
A file that is not UTF-8 and holds no NUL byte is always a problem.
For the files a change touches, make the list with `git diff --name-only -z --diff-filter=d`:
without -z git quotes an unusual name and the path is not found, and --diff-filter=d leaves out the
files the change deletes. Nothing in a listed file is run, and no link is followed.
The files are read as they are on disk, so the folder must hold what the change holds, byte for
byte: check it out with `* !working-tree-encoding !filter !ident !eol -text` in
`.git/info/attributes`, or a change's own .gitattributes decides which bytes are written.
    thoron-docs hidden --files-from FILE [--root REPO] [--allow-binary] [--allow-missing]
Exit status: 0, or 1 when a file has a problem.";

const PUBLISH_WIKI: &str = "\
Publish the project wiki from `docs/wiki/` (ROADMAP D.9).

The wiki's pages live in the repository, so they are reviewed, linted and versioned with everything else.
This copies them to the wiki of the GitHub repository: every `*.md` directly in `docs/wiki/` becomes a
page, and a page that is gone from there is removed. It is a step of every release.

    thoron-docs publish-wiki --repo <owner>/<name> [--source docs/wiki] [--dry-run]

It clones the wiki into a temporary folder, copies, commits with time stamps in UTC and pushes. GitHub
creates a wiki's repository only when its first page is saved on the website; until then this says so.
Exit status: 0 published or nothing to do, 1 it could not publish.";

fn refuse(text: &str) -> ExitCode {
    eprintln!("thoron-docs: {text}\n\n{USAGE}");
    ExitCode::from(2)
}

/// The end of a command Python ended with a traceback: its last line, exit status 1.
fn fail(text: impl std::fmt::Display) -> ExitCode {
    eprintln!("{text}");
    ExitCode::from(1)
}

/// Each command's command line, as its Python tool's argparse read it.
fn parser(command: &str) -> Option<Parser> {
    let prog = format!("thoron-docs {command}");
    Some(match command {
        "check" => Parser::new(
            prog,
            CHECK,
            vec![
                Opt::value("--root").help("repository root (default: the repository holding the current folder)"),
                Opt::flag("--private").help("also scan files we author for personal data"),
            ],
        ),
        "roadmap" => Parser::new(
            prog,
            ROADMAP,
            vec![
                Opt::value("--root"),
                Opt::flag("--check").help("exit 1 if README.md is out of date; write nothing"),
            ],
        ),
        "names" => Parser::new(
            prog,
            NAMES,
            vec![
                Opt::value("--root"),
                Opt::value("--at-most").help("exit 1 when more places than this still say Thorium"),
                Opt::flag("--list").help("print every place, not the count per folder"),
            ],
        ),
        "hidden" => Parser::new(
            prog,
            HIDDEN,
            vec![
                Opt::value("--root"),
                Opt::value("--files-from")
                    .required()
                    .help("file listing the paths to check, one per line or separated by NUL"),
                Opt::flag("--allow-binary")
                    .help("a picture, font, archive or media file with a NUL byte in its first 8000 bytes is binary: named and counted, not a problem; any other file with one is still a problem"),
                Opt::flag("--allow-missing")
                    .help("a listed path that is not there is named and counted, not a problem"),
            ],
        ),
        "publish-wiki" => Parser::new(
            prog,
            PUBLISH_WIKI,
            vec![
                Opt::value("--repo").required().help("<owner>/<name> on GitHub"),
                Opt::value("--source"),
                Opt::flag("--dry-run").help("show what would change; publish nothing"),
            ],
        ),
        _ => return None,
    })
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some((command, rest)) = args.split_first() else {
        return refuse("a command is needed");
    };
    if command == "-h" || command == "--help" {
        println!("{USAGE}");
        return ExitCode::SUCCESS;
    }
    let Some(parser) = parser(command) else {
        return refuse(&format!("unknown command {command}"));
    };
    let options = match parser.parse(rest) {
        Ok(options) => options,
        Err(stop) => return ExitCode::from(stop.print() as u8),
    };
    let root = options.get("--root").map_or_else(repository, PathBuf::from);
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
                Err(e) => fail(check::exception(&e)),
            }
        }
        "roadmap" => match roadmap::run(&root, options.flag("--check")) {
            Ok((line, code)) => {
                println!("{line}");
                ExitCode::from(code)
            }
            Err(e) => fail(e),
        },
        "names" => {
            let at_most = match options.get("--at-most").map(str::parse::<usize>) {
                None => None,
                Some(Ok(n)) => Some(n),
                Some(Err(_)) => return refuse("--at-most takes a number"),
            };
            let mut out = BufWriter::new(io::stdout().lock());
            let done = names::run(&root, at_most, options.flag("--list"), &mut out);
            let _ = out.flush();
            match done {
                Ok(code) => ExitCode::from(code),
                Err(e) => fail(e),
            }
        }
        "hidden" => {
            let list = PathBuf::from(options.get("--files-from").unwrap_or_default());
            let mut out = BufWriter::new(io::stdout().lock());
            let done = hidden::run(
                &root,
                &list,
                options.flag("--allow-binary"),
                options.flag("--allow-missing"),
                &mut out,
            );
            let _ = out.flush();
            match done {
                Ok(code) => ExitCode::from(code),
                Err(e) => fail(e),
            }
        }
        _ => {
            // required: the parser has refused a command line without it
            let repo = options.get("--repo").unwrap_or_default();
            let source = options
                .get("--source")
                .map_or_else(|| repository().join("docs").join("wiki"), PathBuf::from);
            let dry_run = options.flag("--dry-run");
            match wiki::publish(repo, &source, dry_run, None, None) {
                Ok(touched) => {
                    println!("{}", wiki::summary(&touched, dry_run));
                    ExitCode::SUCCESS
                }
                Err(wiki::Failure::Wiki(e)) => {
                    println!("wiki: {e}");
                    ExitCode::from(1)
                }
                Err(wiki::Failure::Crash(e)) => fail(e),
            }
        }
    }
}
