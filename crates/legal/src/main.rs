// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! thoron-legal: the patch licence inventory, the patches' Origin/Author/License lines, and the check that patches
//! without a licence are withheld.

use std::io::{self, Write};
use std::path::PathBuf;
use std::process::ExitCode;

use thoron_common::paths::repository;
use thoron_common::pyargs::{Command, Namespace, Opt, Parser};
use thoron_legal::{headers, licenses, unlicensed};

const OVERVIEW: &str = "\
Thoron's licence tools for the upstream patch series.

    thoron-legal patch-licenses --tree <upstream tree> --credits CREDITS.md
        --research tools/legal/patch_origins.tsv [--source <upstream tag>] --out docs/legal/PATCH_LICENSES.md
    thoron-legal patch-headers lint --tree <upstream tree> --research tools/legal/patch_origins.tsv
    thoron-legal patch-headers add --tree <upstream tree> --credits CREDITS.md --research tools/legal/patch_origins.tsv
    thoron-legal unlicensed-patches check [--repo <repository>] [--tree <series tree>] [--release]

thoron-legal <command> --help tells more about each.
";

/// The Python patch-licenses tool's docstring (its command line now this program's).
const PATCH_LICENSES: &str = "\
Licence inventory of every patch in an upstream patch series (ROADMAP L.1).

Priority: `Origin:` / `License:` header lines in the patch; otherwise our audited research row
(`--research`, a TSV: patch, origin, license, evidence); otherwise the patch's row in
`docs/PATCHES.md`, matched against the project/licence table in `CREDITS.md`; otherwise UNKNOWN.
A patch that draws on a project whose licence is not yet confirmed stays UNKNOWN (never guessed);
one whose author publishes no licence at all is NOT STATED.
    thoron-legal patch-licenses --tree <upstream tree> --credits CREDITS.md         \
--research tools/legal/patch_origins.tsv --out docs/legal/PATCH_LICENSES.md
Exit status 1 while any patch is UNKNOWN or NOT STATED, or a research row names a patch not in the series.
";

/// The Python patch-headers tool's docstring.
const PATCH_HEADERS: &str = "\
Origin, Author and License lines in every patch of the series (ROADMAP S.7).

`lint` names every patch whose text before the first diff lacks one of the three lines, and every
header whose licence differs from the audited research. `add` writes the lines into patches that have
none, from the research in tools/legal/patch_origins.tsv (via patch_licenses.classify); an existing
header is never changed.
    thoron-legal patch-headers lint --tree <upstream tree> --research tools/legal/patch_origins.tsv
    thoron-legal patch-headers add --tree <upstream tree> --credits CREDITS.md --research tools/legal/patch_origins.tsv
";

/// The Python unlicensed-patches tool's docstring.
const UNLICENSED_PATCHES: &str = "\
The patches whose authors publish no licence stay out of the published source (ROADMAP L.1).

Four records must agree, and `check` names every place where they do not:
    docs/legal/PATCH_LICENSES.md       the inventory: its rows marked NOT STATED are the patches without a licence
    tools/legal/patch_origins.tsv      the research: NOT STATED there and in the inventory for the same patches
    source/UPSTREAM.json, overlay/     each of them is withheld (recorded by hash only) and not in the overlay;
                                       nothing else is withheld except the files in OTHER_WITHHELD
    docs/legal/UNLICENSED_PATCHES.md   each of them has a section with the decision
A row marked UNKNOWN is a problem too. With `--tree` the patch series is read as well: every patch has a row
in the inventory, and a patch header says NOT STATED for exactly these patches. With `--release` a patch that
still has no licence is itself a problem, because a release may not carry it.
    thoron-legal unlicensed-patches check [--repo <repository>] [--tree <series tree>] [--release]
Exit status: 0 the records agree, 1 they do not.
";

const TOOLS: [&str; 3] = ["patch-licenses", "patch-headers", "unlicensed-patches"];

/// The command line of the program itself: which tool.
fn overview() -> Parser {
    Parser::new("thoron-legal", OVERVIEW, Vec::new()).commands(
        None,
        true,
        TOOLS
            .iter()
            .map(|name| Command::new("thoron-legal", name, "", Vec::new()))
            .collect(),
    )
}

/// The command line of `thoron-legal patch-licenses`, as the Python tool's argparse read it.
fn patch_licenses_parser() -> Parser {
    Parser::new(
        "thoron-legal patch-licenses",
        PATCH_LICENSES,
        vec![
            Opt::value("--tree").required(),
            Opt::value("--credits").required(),
            Opt::value("--out").required(),
            Opt::value("--source").default("the upstream patch series"),
            Opt::value("--research").help("audited origins TSV (tools/legal/patch_origins.tsv)"),
        ],
    )
}

/// The command line of `thoron-legal patch-headers`, as the Python tool's argparse read it: `lint` and `add`.
fn patch_headers_parser() -> Parser {
    let prog = "thoron-legal patch-headers";
    let opts = |add: bool| {
        let mut opts = vec![Opt::value("--tree").required(), Opt::value("--research").required()];
        if add {
            opts.push(Opt::value("--credits").required());
        }
        opts
    };
    Parser::new(prog, PATCH_HEADERS, Vec::new()).commands(
        Some("cmd"),
        true,
        vec![
            Command::new(prog, "lint", "", opts(false)),
            Command::new(prog, "add", "", opts(true)),
        ],
    )
}

/// The command line of `thoron-legal unlicensed-patches`, as the Python tool's argparse read it: `check`.
fn unlicensed_patches_parser() -> Parser {
    let prog = "thoron-legal unlicensed-patches";
    Parser::new(prog, UNLICENSED_PATCHES, Vec::new()).commands(
        Some("cmd"),
        true,
        vec![Command::new(
            prog,
            "check",
            "",
            vec![
                Opt::value("--repo"),
                Opt::value("--tree").help("the patch series' tree; its patches and headers are read too"),
                Opt::flag("--release").help("a patch that still has no licence is a problem"),
            ],
        )],
    )
}

fn say_all(lines: &[String], to_stderr: bool) {
    for line in lines {
        if to_stderr {
            eprintln!("{line}");
        } else {
            println!("{line}");
        }
    }
}

/// What stops a tool: the last line of Python's traceback, exit status 1.
fn fail(text: &str) -> ExitCode {
    let _ = io::stdout().flush();
    eprintln!("{text}");
    ExitCode::from(1)
}

fn read(parser: Parser, args: &[String]) -> Result<Namespace, ExitCode> {
    parser.parse(args).map_err(|stop| ExitCode::from(stop.print() as u8))
}

fn path(options: &Namespace, name: &str) -> PathBuf {
    PathBuf::from(options.get(name).unwrap_or_default())
}

fn patch_licenses(args: &[String]) -> ExitCode {
    let options = match read(patch_licenses_parser(), args) {
        Ok(options) => options,
        Err(code) => return code,
    };
    let source = options.get("--source").unwrap_or("the upstream patch series");
    let research = options.get("--research").map(PathBuf::from);
    let out = path(&options, "--out");
    match licenses::run(
        &path(&options, "--tree"),
        &path(&options, "--credits"),
        &out,
        source,
        research.as_deref(),
    ) {
        Ok((lines, code)) => {
            say_all(&lines, false);
            ExitCode::from(code)
        }
        Err(text) => fail(&text),
    }
}

fn patch_headers(args: &[String]) -> ExitCode {
    let options = match read(patch_headers_parser(), args) {
        Ok(options) => options,
        Err(code) => return code,
    };
    let (tree, research) = (path(&options, "--tree"), path(&options, "--research"));
    if options.get("cmd") == Some("lint") {
        return match headers::run_lint(&tree, &research) {
            Ok((problems, line, code)) => {
                say_all(&problems, true);
                println!("{line}");
                ExitCode::from(code)
            }
            Err(text) => fail(&text),
        };
    }
    match headers::run_add(&tree, &path(&options, "--credits"), &research, &mut io::stderr()) {
        Ok(line) => {
            println!("{line}");
            ExitCode::SUCCESS
        }
        Err(text) => fail(&text),
    }
}

fn unlicensed_patches(args: &[String]) -> ExitCode {
    let options = match read(unlicensed_patches_parser(), args) {
        Ok(options) => options,
        Err(code) => return code,
    };
    let repo = options.get("--repo").map_or_else(repository, PathBuf::from);
    let tree = options.get("--tree").map(PathBuf::from);
    match unlicensed::check(&repo, tree.as_deref(), options.flag("--release")) {
        Ok((bare, found)) => {
            let problems: Vec<String> = found.iter().map(|p| format!("unlicensed_patches: {p}")).collect();
            say_all(&problems, true);
            println!(
                "unlicensed patches: {} without a licence, {} problem(s)",
                bare.len(),
                found.len()
            );
            ExitCode::from(u8::from(!found.is_empty()))
        }
        Err(text) => fail(&text),
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args_os()
        .skip(1)
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    let done = match args.first().map(String::as_str) {
        Some("patch-licenses") => patch_licenses(&args[1..]),
        Some("patch-headers") => patch_headers(&args[1..]),
        Some("unlicensed-patches") => unlicensed_patches(&args[1..]),
        _ => {
            return match overview().parse(&args) {
                Ok(_) => ExitCode::from(2),
                Err(stop) => ExitCode::from(stop.print() as u8),
            }
        }
    };
    let _ = io::stdout().flush();
    done
}
