// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The patches whose authors publish no licence stay out of the published source (ROADMAP L.1), as
//! the Python unlicensed-patches tool checked it.
//!
//! Four records must agree, and `check` names every place where they do not:
//!     docs/legal/PATCH_LICENSES.md       the inventory: its rows marked NOT STATED are the patches without a licence
//!     tools/legal/patch_origins.tsv      the research: NOT STATED there and in the inventory for the same patches
//!     source/UPSTREAM.json, overlay/     each of them is withheld (recorded by hash only) and not in the overlay;
//!                                        nothing else is withheld except the files in OTHER_WITHHELD
//!     docs/legal/UNLICENSED_PATCHES.md   each of them has a section with the decision
//! A row marked UNKNOWN is a problem too. With `--tree` the patch series is read as well: every patch has a row in
//! the inventory, and a patch header says NOT STATED for exactly these patches. With `--release` a patch that still
//! has no licence is itself a problem, because a release may not carry it.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use thoron_common::paths::{glob, name as path_name, posix_name};
use thoron_common::pyjson::{self, Value};
use thoron_common::python::{read_text, read_text_lossy, repr, splitlines};

use crate::headers::header_fields;
use crate::licenses::{file_error, load_research, read_table, series_patches, NOT_STATED, UNKNOWN};

/// What stops the records' check: a ValueError that `check` reports as the one problem (a research row or JSON
/// that cannot be read), or any other exception, which ends the program (the last line of its traceback).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Failure {
    Value(String),
    Fatal(String),
}

pub const INVENTORY: &str = "docs/legal/PATCH_LICENSES.md";
pub const RESEARCH: &str = "tools/legal/patch_origins.tsv";
pub const UPSTREAM: &str = "source/UPSTREAM.json";
pub const OVERLAY: &str = "source/overlay";
pub const DECISIONS: &str = "docs/legal/UNLICENSED_PATCHES.md";
/// Withheld for another reason: it carries credentials that are not Thoron's (ROADMAP L.8).
pub const OTHER_WITHHELD: [&str; 1] = ["other/thorium-default-api-keys.patch"];

/// The patches the inventory marks NOT STATED, by name.
pub fn without_licence(inventory_md: &str) -> Vec<String> {
    let mut names: Vec<String> = read_table(inventory_md)
        .into_iter()
        .filter(|r| r.license == NOT_STATED)
        .map(|r| r.patch)
        .collect();
    names.sort();
    names
}

/// The paths source/UPSTREAM.json withholds: `set(json.loads(...).get("withheld", {}))`, each of them a str
/// (`PurePosixPath(path)` takes nothing else; for several other values the first in the list is named).
fn withheld(upstream_json: &str) -> Result<BTreeSet<String>, Failure> {
    let value = pyjson::loads(upstream_json).map_err(|e| match e.python_name() {
        "JSONDecodeError" | "ValueError" => Failure::Value(e.to_string()),
        _ => Failure::Fatal(format!("{}: {e}", e.qualified_name())),
    })?;
    let fatal = |class: &str, message: String| Failure::Fatal(format!("{class}: {message}"));
    if !value.is_map() {
        return Err(fatal(
            "AttributeError",
            format!("'{}' object has no attribute 'get'", value.type_name()),
        ));
    }
    let items: Vec<Value> = match value.get("withheld") {
        None => Vec::new(),
        Some(Value::Map(pairs)) => pairs.iter().map(|(k, _)| Value::Str(k.clone())).collect(),
        Some(Value::List(items)) => {
            let unhashable = items.iter().find(|i| i.is_list() || i.is_map());
            if let Some(item) = unhashable {
                return Err(fatal("TypeError", format!("unhashable type: '{}'", item.type_name())));
            }
            items.clone()
        }
        Some(Value::Str(text)) => text
            .code_points()
            .map(|cp| Value::Str(pyjson::Text::from_code_points([cp])))
            .collect(),
        Some(other) => {
            return Err(fatal(
                "TypeError",
                format!("'{}' object is not iterable", other.type_name()),
            ))
        }
    };
    let mut paths = BTreeSet::new();
    for item in &items {
        match item {
            Value::Str(text) => {
                paths.insert(text.to_string_lossy());
            }
            other => {
                return Err(fatal(
                    "TypeError",
                    format!(
                        "argument should be a str or an os.PathLike object where __fspath__ returns a str, not {}",
                        repr(other.type_name())
                    ),
                ))
            }
        }
    }
    Ok(paths)
}

/// Why the records disagree. `overlay` holds the paths of the files in source/overlay. Err for a research row or
/// JSON that cannot be read (a ValueError), or for what else Python raised on them.
pub fn problems(
    inventory_md: &str,
    research_tsv: &str,
    upstream_json: &str,
    overlay: &BTreeSet<String>,
    decisions_md: &str,
    release: bool,
) -> Result<Vec<String>, Failure> {
    let rows: BTreeMap<String, String> = read_table(inventory_md)
        .into_iter()
        .map(|r| (r.patch, r.license))
        .collect();
    let bare: BTreeSet<String> = without_licence(inventory_md).into_iter().collect();
    let mut out: Vec<String> = rows
        .iter()
        .filter(|(_, licence)| *licence == UNKNOWN)
        .map(|(name, _)| format!("{name}: the inventory says UNKNOWN; research it first"))
        .collect();
    let research = load_research(research_tsv).map_err(Failure::Value)?;
    for name in &bare {
        let found = research.get(name).map_or("no row", |r| r.license.as_str());
        if found != NOT_STATED {
            out.push(format!("{name}: NOT STATED in the inventory, {found} in the research"));
        }
    }
    for (name, row) in &research {
        if row.license == NOT_STATED && rows.contains_key(name) && !bare.contains(name) {
            out.push(format!(
                "{name}: NOT STATED in the research, {} in the inventory",
                rows[name]
            ));
        }
    }
    let withheld = withheld(upstream_json)?;
    let names: BTreeSet<String> = withheld.iter().map(|path| posix_name(path)).collect();
    out.extend(
        bare.difference(&names)
            .map(|name| format!("{name}: no licence, but not withheld in {UPSTREAM}")),
    );
    out.extend(
        withheld
            .iter()
            .filter(|path| !OTHER_WITHHELD.contains(&path.as_str()) && !bare.contains(&posix_name(path)))
            .map(|path| format!("{path}: withheld in {UPSTREAM}, but it has a licence and is no known exception")),
    );
    out.extend(
        overlay
            .iter()
            .filter(|path| bare.contains(&posix_name(path)) || OTHER_WITHHELD.contains(&path.as_str()))
            .map(|path| format!("{path}: in {OVERLAY}, so it is published; it must only be recorded by hash")),
    );
    let headings: Vec<&str> = splitlines(decisions_md)
        .into_iter()
        .filter(|l| l.starts_with('#'))
        .collect();
    out.extend(
        bare.iter()
            .filter(|name| !headings.iter().any(|line| line.contains(&format!("`{name}`"))))
            .map(|name| format!("{name}: no section in {DECISIONS}")),
    );
    if release {
        out.extend(
            bare.iter()
                .map(|name| format!("{name}: still without a licence; a release may not carry it")),
        );
    }
    Ok(out)
}

/// Why a patch series and the inventory disagree about which patches there are and which have no licence.
pub fn tree_problems(tree: &Path, inventory_md: &str) -> Result<Vec<String>, String> {
    let rows: BTreeSet<String> = read_table(inventory_md).into_iter().map(|r| r.patch).collect();
    let bare: BTreeSet<String> = without_licence(inventory_md).into_iter().collect();
    let series = series_patches(tree)?;
    let names: BTreeSet<String> = series.iter().map(|rel| path_name(rel)).collect();
    let mut out: Vec<String> = names
        .difference(&rows)
        .map(|name| {
            format!("{name}: in the series, but the inventory has no row for it; run thoron-legal patch-licenses")
        })
        .collect();
    out.extend(
        rows.difference(&names)
            .map(|name| format!("{name}: a row in the inventory, but not in the series")),
    );
    for rel in &series {
        let (path, name) = (tree.join(rel), path_name(rel));
        if !path.is_file() {
            continue;
        }
        let text = read_text_lossy(&path).map_err(|e| file_error(&e, &path))?;
        let fields = header_fields(&text);
        let said = fields.get("license").map_or("nothing", String::as_str);
        if (said == NOT_STATED) != bare.contains(&name) {
            let inventory = if bare.contains(&name) {
                NOT_STATED
            } else {
                "it has a licence"
            };
            out.push(format!(
                "{name}: its header says {said}, the inventory says {inventory}"
            ));
        }
    }
    Ok(out)
}

/// The patches without a licence and the problems found in the repository (and the series, if given). Err for what
/// stops the check (a record that is not UTF-8, a series that cannot be read).
pub fn check(repo: &Path, tree: Option<&Path>, release: bool) -> Result<(Vec<String>, Vec<String>), String> {
    let mut texts = BTreeMap::new();
    for rel in [INVENTORY, RESEARCH, UPSTREAM, DECISIONS] {
        let path = repo.join(rel);
        if !path.is_file() {
            return Ok((Vec::new(), vec![format!("{rel} is not in the repository")]));
        }
        texts.insert(rel, read_text(&path).map_err(|e| file_error(&e, &path))?);
    }
    let root = repo.join(OVERLAY);
    let overlay: BTreeSet<String> = glob(&root, "**/*")
        .into_iter()
        .filter(|p| p.is_file())
        .filter_map(|p| {
            let rel = p.strip_prefix(&root).ok()?;
            Some(
                rel.components()
                    .map(|c| c.as_os_str().to_string_lossy().into_owned())
                    .collect::<Vec<_>>()
                    .join("/"),
            )
        })
        .collect();
    let mut found = match problems(
        &texts[INVENTORY],
        &texts[RESEARCH],
        &texts[UPSTREAM],
        &overlay,
        &texts[DECISIONS],
        release,
    ) {
        Ok(found) => found,
        Err(Failure::Value(what)) => return Ok((Vec::new(), vec![what])),
        Err(Failure::Fatal(what)) => return Err(what),
    };
    if let Some(tree) = tree {
        found.extend(tree_problems(tree, &texts[INVENTORY])?);
    }
    Ok((without_licence(&texts[INVENTORY]), found))
}
