// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! What changed INSIDE the patch files between two revisions.
//!
//! Upstream is a patch series, so most of its commits change patch files. A refreshed patch differs in
//! every hunk header and index line although it makes the same change; a patch with one new line looks
//! no different in a diffstat. This tool compares what each patch does:
//! ```text
//!     same      the patch adds and removes the same lines in the same files; only context, offsets
//!               or index lines moved
//!     changed   lines the patch adds or removes were gained or lost (--show prints them)
//!     added, deleted
//!
//!     thoron-audit patch-delta REPO BASE TARGET [PATH ...] [--show] [--json]
//! ```
//! BASE and TARGET are commits or trees, so a folder of patches can be compared with upstream's:
//! ```text
//!     thoron-audit patch-delta . <upstream commit> HEAD:source/overlay other/<name>.patch --show
//! ```
//! Like audit-diff it only reads: the file list comes from `git diff --raw -z`, contents are read by
//! blob id, and each hunk is consumed by the line counts its header declares, so a line that looks like a
//! header cannot hide a change. Lines outside the hunks (file names, modes, binary payloads, the text
//! above the first file) are compared as well; only `index` lines and hunk headers are left out.

use std::collections::{BTreeSet, HashMap};
use std::io::Write;
use std::sync::LazyLock;

use crate::py::repr;

use crate::audit_diff::{changes, git, read_blobs, REGULAR_OR_LINK};
use crate::help::PATCH_DELTA_DESCRIPTION;
use crate::py::{decode_replace, int, strip, PyError};
use crate::pyre::{Re, Text};
use thoron_common::pyargs::{Namespace, Nargs, Opt, Parser};
use thoron_common::pyjson::{self, Style, Value};

static PATCH_NAME_RE: LazyLock<Re> = LazyLock::new(|| Re::new(r"\.(patch|diff)$"));
static HUNK_RE: LazyLock<Re> = LazyLock::new(|| Re::anchored(r"^@@ -\d+(?:,(\d+))? \+\d+(?:,(\d+))? @@"));
static INDEX_RE: LazyLock<Re> = LazyLock::new(|| Re::anchored(r"^index [0-9a-f]+\.\.[0-9a-f]+( \d+)?$"));

/// A `collections.Counter` of (inner file, line).
pub type Counter = HashMap<(String, String), u64>;

/// Counter of (inner file, line): the "+" and "-" lines of every hunk and the lines outside hunks.
pub fn inner_lines(text: &str) -> Counter {
    let lines: Vec<&str> = text.split('\n').map(|line| line.trim_end_matches('\r')).collect();
    let mut found = Counter::new();
    let mut current = String::new();
    let mut i = 0;
    while i < lines.len() {
        let line = lines[i];
        i += 1;
        let Some(caps) = HUNK_RE.captures(&Text::new(line)) else {
            if line.starts_with("diff --git ") && line.contains(" b/") {
                current = line.split_once(" b/").map_or("", |(_, rest)| rest).to_string();
            } else if line.starts_with("--- ") || line.starts_with("+++ ") {
                let name = line[4..].split('\t').next().unwrap_or("");
                if name != "/dev/null" {
                    // a patch without `diff --git` lines
                    current = name
                        .strip_prefix("a/")
                        .or_else(|| name.strip_prefix("b/"))
                        .unwrap_or(name)
                        .to_string();
                }
            }
            if !line.is_empty() && !INDEX_RE.search_str(line) {
                *found.entry((current.clone(), line.to_string())).or_default() += 1;
            }
            continue;
        };
        let left = |group: Option<&str>| group.map_or(1, |g| int(g).unwrap_or(0));
        let (mut old_left, mut new_left) = (left(caps.group(1)), left(caps.group(2)));
        while (old_left > 0 || new_left > 0) && i < lines.len() {
            let body = lines[i];
            i += 1;
            if body.starts_with('\\') {
                continue;
            }
            if body.starts_with('+') {
                new_left -= 1;
                *found.entry((current.clone(), body.to_string())).or_default() += 1;
            } else if body.starts_with('-') {
                old_left -= 1;
                *found.entry((current.clone(), body.to_string())).or_default() += 1;
            } else {
                old_left -= 1;
                new_left -= 1;
            }
        }
    }
    found
}

/// `sorted((a - b).elements())`.
fn gained(a: &Counter, b: &Counter) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for (key, &count) in a {
        let rest = count.saturating_sub(b.get(key).copied().unwrap_or(0));
        out.extend(std::iter::repeat_n(key.clone(), rest as usize));
    }
    out.sort();
    out
}

fn tree(repo: &str, rev: &str) -> Result<String, PyError> {
    if rev.starts_with('-') {
        return Err(PyError::value(format!("refusing option-like revision {}", repr(rev))));
    }
    let sha = git(repo, &["rev-parse", "--verify", rev], None)?;
    let sha = strip(&decode_replace(&sha)).to_string();
    let tree = git(repo, &["rev-parse", "--verify", &format!("{sha}^{{tree}}")], None)?;
    Ok(strip(&decode_replace(&tree)).to_string())
}

/// One patch file that differs between the two trees.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub path: String,
    pub state: String,
    pub gained: Vec<(String, String)>,
    pub lost: Vec<(String, String)>,
}

/// One entry per patch file that differs between the two trees: path, state, gained, lost.
pub fn compare(repo: &str, base: &str, target: &str, paths: &[String]) -> Result<Vec<Entry>, PyError> {
    let (base_tree, target_tree) = (tree(repo, base)?, tree(repo, target)?);
    let changes: Vec<_> = changes(repo, &base_tree, &target_tree)?
        .into_iter()
        .filter(|c| PATCH_NAME_RE.search_str(&c.path) && (paths.is_empty() || paths.contains(&c.path)))
        .collect();
    let mut shas = BTreeSet::new();
    for c in &changes {
        if matches!(c.status.as_str(), "M" | "T")
            && REGULAR_OR_LINK.contains(&c.old_mode.as_str())
            && REGULAR_OR_LINK.contains(&c.new_mode.as_str())
        {
            shas.insert(c.old_sha.clone());
            shas.insert(c.new_sha.clone());
        }
    }
    let blobs = read_blobs(repo, &shas.into_iter().collect::<Vec<_>>())?;
    let mut entries = Vec::new();
    for c in changes {
        let state = match c.status.as_str() {
            "A" => "added",
            "D" => "deleted",
            _ => "changed",
        };
        let mut entry = Entry {
            path: c.path,
            state: state.to_string(),
            gained: Vec::new(),
            lost: Vec::new(),
        };
        if let (Some(old), Some(new)) = (blobs.get(&c.old_sha), blobs.get(&c.new_sha)) {
            let (old, new) = (inner_lines(&decode_replace(old)), inner_lines(&decode_replace(new)));
            entry.gained = gained(&new, &old);
            entry.lost = gained(&old, &new);
            if entry.gained.is_empty() && entry.lost.is_empty() {
                entry.state = "same".to_string();
            }
        }
        entries.push(entry);
    }
    Ok(entries)
}

fn to_json(entries: &[Entry]) -> String {
    let pairs = |lines: &[(String, String)]| {
        Value::List(
            lines
                .iter()
                .map(|(inner, line)| Value::List(vec![Value::str(inner), Value::str(line)]))
                .collect(),
        )
    };
    let value = Value::List(
        entries
            .iter()
            .map(|e| {
                Value::Map(
                    vec![
                        ("path".into(), Value::str(&e.path)),
                        ("state".into(), Value::str(&e.state)),
                        ("gained".into(), pairs(&e.gained)),
                        ("lost".into(), pairs(&e.lost)),
                    ]
                    .into(),
                )
            })
            .collect(),
    );
    pyjson::dumps(&value, Style::default().indent(1))
}

pub(crate) fn parser() -> Parser {
    Parser::new(
        "thoron-audit patch-delta",
        PATCH_DELTA_DESCRIPTION,
        vec![
            Opt::positional("repo"),
            Opt::positional("base"),
            Opt::positional("target"),
            Opt::positional("paths")
                .nargs(Nargs::ZeroOrMore)
                .help("only these patch files (paths as in the trees)"),
            Opt::flag("--show").help("print the lines a changed patch gained or lost"),
            Opt::flag("--json").help("machine-readable output"),
        ],
    )
}

fn run(args: &Namespace, out: &mut dyn Write) -> Result<i32, PyError> {
    let entries = compare(
        args.get("repo").unwrap_or(""),
        args.get("base").unwrap_or(""),
        args.get("target").unwrap_or(""),
        &args.list("paths"),
    )?;
    if args.flag("json") {
        let _ = writeln!(out, "{}", to_json(&entries));
        return Ok(0);
    }
    for entry in &entries {
        let detail = if entry.state == "changed" {
            format!("  ({} gained, {} lost)", entry.gained.len(), entry.lost.len())
        } else {
            String::new()
        };
        let _ = writeln!(out, "{:<8} {}{detail}", entry.state, entry.path);
        if args.flag("show") {
            for (kind, lines) in [("lost", &entry.lost), ("gained", &entry.gained)] {
                for (inner, line) in lines {
                    let _ = writeln!(out, "    {kind:<6} [{inner}] {line}");
                }
            }
        }
    }
    let count = |state: &str| entries.iter().filter(|e| e.state == state).count();
    let _ = writeln!(
        out,
        "{} patch file(s): {} same, {} changed, {} added, {} deleted",
        entries.len(),
        count("same"),
        count("changed"),
        count("added"),
        count("deleted")
    );
    Ok(0)
}

/// The tool: its arguments (`argv` without the program), output on `out`, errors on `err`; the exit status.
pub fn main(argv: &[String], out: &mut dyn Write, err: &mut dyn Write) -> i32 {
    let args = match parser().parse(argv) {
        Ok(args) => args,
        Err(stop) => return stop.write(out, err),
    };
    match run(&args, out) {
        Ok(code) => code,
        Err(error) => {
            let _ = writeln!(err, "{error}");
            1
        }
    }
}
