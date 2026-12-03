// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! Rebase report: how an upstream Thorium patch series fits a newer Chromium (ROADMAP P1.8, P2.1).
//!
//! Each patch is applied, in series order, to a temporary git index of its repository, so the checkout's working
//! tree and real index are never touched. Later patches see the effect of earlier ones, as in a real apply.

use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::py::{self, Failure, Result};
use thoron_common::pyargs::{Opt, Parser};

pub const DESCRIPTION: &str = "\
Rebase report: how an upstream Thorium patch series fits a newer Chromium (ROADMAP P1.8, P2.1).

Each patch is applied, in series order, to a temporary git index of its repository, so the
checkout's working tree and real index are never touched. Later patches see the effect of earlier
ones, as in a real apply. Status per patch:
    applied          applies exactly;
    fuzz             applies only with reduced context (git apply -C1); needs a refresh;
    already applied  its changes are already in this Chromium;
    rejected         does not apply; needs a rebase;
    missing          the patch file or the directory it applies in does not exist.

    thoron-build rebase-report --tree <upstream tree> --src <chromium src>
        --chromium 158.0.8127.30 --out docs/build/M158_REBASE_REPORT.md [--condition raspi]
Exit status 1 if any patch is rejected or missing.";

pub const STATUS_ORDER: [&str; 5] = ["applied", "fuzz", "already applied", "rejected", "missing"];
/// As upstream's setup.py copies them.
pub const OVERLAY_COMPONENTS: [&str; 5] = ["chrome", "components", "content", "third_party", "ui"];

/// One line of the series.
#[derive(Debug, Clone, PartialEq)]
pub struct Entry {
    pub root: String,
    pub patch: String,
    pub conditions: Vec<String>,
}

/// Series lines: `[condition] <apply root>: <patch>` or `<patch>` (applied in src).
pub fn parse_series(text: &str) -> Vec<Entry> {
    let mut entries = Vec::new();
    for raw in py::splitlines(text) {
        let mut line = py::strip(raw).to_string();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let mut conditions = Vec::new();
        while line.starts_with('[') && line.contains(']') {
            let close = line.find(']').unwrap_or(0);
            for c in line[1..close].split(',') {
                let c = py::strip(c);
                if !c.is_empty() {
                    conditions.push(c.to_lowercase());
                }
            }
            line = py::strip(&line[close + 1..]).to_string();
        }
        let (root, patch) = match line.split_once(':') {
            Some((root, patch)) => (py::strip(root).to_string(), py::strip(patch).to_string()),
            None => (".".to_string(), line.clone()),
        };
        entries.push(Entry {
            root: if root.is_empty() { ".".into() } else { root },
            patch,
            conditions,
        });
    }
    entries
}

/// The entries whose conditions are all enabled.
pub fn select(entries: &[Entry], enabled: &BTreeSet<String>) -> Vec<Entry> {
    entries
        .iter()
        .filter(|e| e.conditions.iter().all(|c| enabled.contains(c)))
        .cloned()
        .collect()
}

/// Changes to this process's environment for a git command.
pub type Env = Vec<(&'static str, OsString)>;

/// What a git command run in text mode gave (UTF-8 with replacement, universal newlines).
pub struct Done {
    pub code: i32,
    pub stdout: String,
    pub stderr: String,
}

/// `git -C <cwd> <args>`, its output as text.
pub fn git(args: &[String], cwd: &Path, env: Option<&Env>) -> Result<Done> {
    let mut cmd = Command::new("git");
    cmd.arg("-C").arg(py::show(cwd)).args(args);
    for (key, value) in env.into_iter().flatten() {
        cmd.env(key, value);
    }
    let out = py::run(cmd, None)?;
    Ok(Done {
        code: out.status.code().unwrap_or(-1),
        stdout: py::universal_newlines(&String::from_utf8_lossy(&out.stdout)),
        stderr: py::universal_newlines(&String::from_utf8_lossy(&out.stderr)),
    })
}

pub fn strs(items: &[&str]) -> Vec<String> {
    items.iter().map(|s| s.to_string()).collect()
}

/// What git said about a patch that does not apply: its first two errors, without the checkouts' own paths.
pub fn detail(stderr: &str, private_prefixes: &[String]) -> String {
    let errors: Vec<&str> = py::splitlines(stderr)
        .into_iter()
        .map(py::strip)
        .filter(|l| l.starts_with("error:"))
        .take(2)
        .collect();
    let mut text = errors.join("; ");
    for prefix in private_prefixes {
        text = text
            .replace(prefix.as_str(), "")
            .replace(&prefix.replace('\\', "/"), "");
    }
    text = text.replace('|', "/");
    if text.chars().count() <= 200 {
        text
    } else {
        format!("{}...", py::head(&text, 197))
    }
}

/// Puts upstream's overlay files (<tree>/src/<component>/...) into the scratch index, byte for byte, because
/// setup.py copies them into the checkout before the series runs.
pub fn add_overlay(tree: &Path, repo: &Path, env: &Env) -> Result<()> {
    let mut entries = Vec::new();
    let src = tree.join("src");
    for component in OVERLAY_COMPONENTS {
        let base = src.join(component);
        if !base.is_dir() {
            continue;
        }
        for f in py::files_below(&base) {
            let args = strs(&["hash-object", "-w", "--no-filters"])
                .into_iter()
                .chain([py::show(&f)])
                .collect::<Vec<_>>();
            let blob = git(&args, repo, Some(env))?.stdout;
            let rel = py::relative_to(&f, &src).map(|r| py::as_posix(&r)).unwrap_or_default();
            entries.push(format!("100644 {}\t{rel}\0", py::strip(&blob)));
        }
    }
    if !entries.is_empty() {
        // bytes and NUL separators: text mode on Windows would turn "\n" into "\r\n" and git would then ignore
        // every path
        let mut cmd = Command::new("git");
        cmd.args(["update-index", "-z", "--index-info"]).current_dir(repo);
        for (key, value) in env {
            cmd.env(key, value);
        }
        let out = py::run(cmd, Some(entries.concat().as_bytes()))?;
        let err = py::strip(&String::from_utf8_lossy(&out.stderr)).to_string();
        if !out.status.success() || !err.is_empty() {
            return Err(Failure::new(
                "RuntimeError",
                format!("cannot add the upstream overlay: {err}"),
            ));
        }
    }
    Ok(())
}

/// The scratch environment of one repository: new objects go to a scratch store, the checkout's own objects are
/// only read.
pub fn scratch_env(tmp: &Path, name: &str, git_dir: &str) -> Env {
    vec![
        (
            "GIT_INDEX_FILE",
            OsString::from(py::show(&tmp.join(format!("index-{name}")))),
        ),
        (
            "GIT_OBJECT_DIRECTORY",
            OsString::from(py::show(&tmp.join(format!("objects-{name}")))),
        ),
        (
            "GIT_ALTERNATE_OBJECT_DIRECTORIES",
            OsString::from(py::show(&PathBuf::from(git_dir).join("objects"))),
        ),
    ]
}

/// One patch's line of the report.
#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    pub patch: String,
    pub root: String,
    pub status: String,
    pub detail: String,
}

pub fn check_series(tree: &Path, src: &Path, conditions: &BTreeSet<String>) -> Result<Vec<Row>> {
    let (tree, src) = (py::resolve(tree), py::resolve(src));
    let enabled: BTreeSet<String> = conditions.iter().map(|c| c.to_lowercase()).collect();
    let series = py::read_text(&tree.join("patch_scripts").join("series").join("series"))?;
    let entries = select(&parse_series(&series), &enabled);
    let sep = std::path::MAIN_SEPARATOR;
    let private = [format!("{}{sep}", py::show(&tree)), format!("{}{sep}", py::show(&src))];
    let mut rows = Vec::new();
    let tmp = py::temp_dir("thoron-rebase-")?;
    let mut envs: BTreeMap<String, Env> = BTreeMap::new();
    for e in &entries {
        let mut row = Row {
            patch: e.patch.clone(),
            root: e.root.clone(),
            status: String::new(),
            detail: String::new(),
        };
        let (patch, apply_dir) = (tree.join(&e.patch), src.join(&e.root));
        if !patch.is_file() || !apply_dir.is_dir() {
            row.status = "missing".into();
            row.detail = if !patch.is_file() {
                "patch file not found".into()
            } else {
                format!("no directory {}", e.root)
            };
            rows.push(row);
            continue;
        }
        let repo_root = py::strip(&git(&strs(&["rev-parse", "--show-toplevel"]), &apply_dir, None)?.stdout).to_string();
        let repo_path = PathBuf::from(py::path_str(&repo_root));
        if !envs.contains_key(&repo_root) {
            let n = envs.len();
            let git_dir =
                py::strip(&git(&strs(&["rev-parse", "--absolute-git-dir"]), &repo_path, None)?.stdout).to_string();
            let objects = tmp.path().join(format!("objects-{n}"));
            std::fs::create_dir(&objects).map_err(|e| py::os_call_error(&e, &objects))?;
            let env = scratch_env(tmp.path(), &n.to_string(), &git_dir);
            if git(&strs(&["read-tree", "HEAD"]), &repo_path, Some(&env))?.code != 0 {
                return Err(Failure::new("RuntimeError", format!("cannot read HEAD of {}", e.root)));
            }
            if py::same_path(&py::resolve(&repo_path), &src) {
                add_overlay(&tree, &repo_path, &env)?;
            }
            envs.insert(repo_root.clone(), env);
        }
        let env = &envs[&repo_root];
        let rel = match py::relative_to(&apply_dir, &py::resolve(&repo_path)) {
            Some(rel) => py::as_posix(&rel),
            None => {
                return Err(Failure::new(
                    "ValueError",
                    format!(
                        "{} is not in the subpath of {}",
                        py::repr(&py::show(&apply_dir)),
                        py::repr(&py::show(&py::resolve(&repo_path)))
                    ),
                ))
            }
        };
        let mut base = strs(&["apply", "--cached"]);
        if rel != "." {
            base.push(format!("--directory={rel}"));
        }
        let attempt = |extra: &[&str]| -> Result<Done> {
            let mut args = base.clone();
            args.extend(strs(extra));
            args.push(py::show(&patch));
            git(&args, &repo_path, Some(env))
        };
        let exact = attempt(&[])?;
        if exact.code == 0 {
            row.status = "applied".into();
        } else if attempt(&["--check", "--reverse"])?.code == 0 {
            row.status = "already applied".into();
        } else if attempt(&["-C1"])?.code == 0 {
            row.status = "fuzz".into();
        } else {
            row.status = "rejected".into();
            row.detail = detail(&exact.stderr, &private);
        }
        rows.push(row);
    }
    Ok(rows)
}

fn counts(rows: &[Row]) -> String {
    STATUS_ORDER
        .iter()
        .filter_map(|s| {
            let n = rows.iter().filter(|r| r.status == *s).count();
            (n > 0).then(|| format!("{s}: {n}"))
        })
        .collect::<Vec<_>>()
        .join(", ")
}

pub fn render(rows: &[Row], title: &str, chromium: &str) -> String {
    let summary = format!("{} (total {})", counts(rows), rows.len());
    let mut out = vec![
        format!("# Rebase report: {title} on Chromium {chromium}"),
        String::new(),
        // deliberately this program's name, where the Python named its own path (gone with it)
        "Generated by `thoron-build rebase-report`. Every patch is applied in series order to a".into(),
        "temporary git index, so the checkout itself is never changed. **fuzz** means the patch".into(),
        "applies only with reduced context and should be refreshed; **rejected** means it needs a".into(),
        "rebase. This is the starting point for the rebase (ROADMAP **P2.1**).".into(),
        String::new(),
        format!("Summary: {summary}"),
        String::new(),
        "| # | Patch | Applies in | Status | Detail |".into(),
        "|---|---|---|---|---|".into(),
    ];
    for (i, r) in rows.iter().enumerate() {
        let status = if r.status == "rejected" || r.status == "missing" {
            format!("**{}**", r.status)
        } else {
            r.status.clone()
        };
        out.push(format!(
            "| {} | `{}` | `{}` | {status} | {} |",
            i + 1,
            r.patch,
            r.root,
            r.detail
        ));
    }
    out.join("\n") + "\n"
}

pub fn parser(prog: &str) -> Parser {
    Parser::new(
        prog,
        DESCRIPTION,
        vec![
            Opt::value("--tree").required(),
            Opt::value("--src").required(),
            Opt::value("--chromium")
                .required()
                .help("Chromium version of --src, for the report title"),
            Opt::value("--out").required(),
            Opt::append("--condition"),
            Opt::value("--title"),
        ],
    )
}

pub fn main(prog: &str, argv: &[String]) -> u8 {
    let a = match parser(prog).parse(argv) {
        Ok(a) => a,
        Err(stop) => return stop.print() as u8,
    };
    let conditions: BTreeSet<String> = a.list("--condition").into_iter().collect();
    let run = || -> Result<u8> {
        let rows = check_series(
            Path::new(a.get("--tree").unwrap_or("")),
            Path::new(a.get("--src").unwrap_or("")),
            &conditions,
        )?;
        let out = PathBuf::from(a.get("--out").unwrap_or(""));
        if let Some(parent) = out.parent().filter(|p| !p.as_os_str().is_empty()) {
            py::mkdirs(parent)?;
        }
        let title = a.get("--title").unwrap_or("upstream Thorium patch series");
        py::write_bytes(&out, render(&rows, title, a.get("--chromium").unwrap_or("")).as_bytes())?;
        println!("{} -> {}", counts(&rows), py::show(&out));
        let bad = rows.iter().any(|r| r.status == "rejected" || r.status == "missing");
        Ok(u8::from(bad))
    };
    match run() {
        Ok(code) => code,
        Err(failure) => crate::crash(&failure),
    }
}
