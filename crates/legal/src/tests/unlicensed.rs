// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The tests of `thoron-legal unlicensed-patches`: the patches without a licence stay withheld and are the only ones
//! (ROADMAP L.1).

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use super::{Temp, DIFF};
use crate::licenses::{render_table, Row, NOT_STATED};
use crate::unlicensed::*;

fn rows() -> Vec<Row> {
    vec![
        Row::new("ours.patch", "Thoron", "BSD-3-Clause", "patch header"),
        Row::new("bare.patch", "Somebody", NOT_STATED, "research: no licence"),
    ]
}

fn inventory() -> String {
    render_table(&rows(), "the upstream patch series")
}

const RESEARCH: &str = "patch\torigin\tlicense\tevidence\nbare.patch\tSomebody\tNOT STATED\tno licence is published\n";

fn upstream() -> String {
    format!(
        "{{\"withheld\": {{\"other/bare.patch\": \"{}\", \"other/thorium-default-api-keys.patch\": \"{}\"}}}}",
        "0".repeat(40),
        "1".repeat(40)
    )
}

fn overlay() -> BTreeSet<String> {
    BTreeSet::from([
        "other/ours.patch".to_string(),
        "patch_scripts/series/series".to_string(),
    ])
}

const DECISIONS: &str = "# Patches without a licence\n\n## 1. `bare.patch`\n\nDrop it.\n";

fn header(licence: &str) -> String {
    format!("Origin: x\nAuthor: x\nLicense: {licence}\n\n")
}

/// The records as the test's RecordTests.problems gives them, with some changed.
struct Records {
    inventory_md: String,
    research_tsv: String,
    upstream_json: String,
    overlay: BTreeSet<String>,
    decisions_md: String,
    release: bool,
}

impl Records {
    fn new() -> Records {
        Records {
            inventory_md: inventory(),
            research_tsv: RESEARCH.to_string(),
            upstream_json: upstream(),
            overlay: overlay(),
            decisions_md: DECISIONS.to_string(),
            release: false,
        }
    }

    fn problems(&self) -> Vec<String> {
        problems(
            &self.inventory_md,
            &self.research_tsv,
            &self.upstream_json,
            &self.overlay,
            &self.decisions_md,
            self.release,
        )
        .unwrap()
    }
}

fn keys_only() -> String {
    format!(
        "{{\"withheld\": {{\"other/thorium-default-api-keys.patch\": \"{}\"}}}}",
        "1".repeat(40)
    )
}

// RecordTests

#[test]
fn test_records_that_agree_have_no_problem() {
    assert_eq!(without_licence(&inventory()), ["bare.patch"]);
    assert_eq!(Records::new().problems(), Vec::<String>::new());
}

#[test]
fn test_a_patch_without_a_licence_must_be_withheld() {
    let records = Records {
        upstream_json: keys_only(),
        ..Records::new()
    };
    assert_eq!(
        records.problems(),
        ["bare.patch: no licence, but not withheld in source/UPSTREAM.json"]
    );
}

#[test]
fn test_it_must_not_be_in_the_overlay_and_neither_may_the_credentials() {
    let mut more = overlay();
    more.extend([
        "other/bare.patch".to_string(),
        "other/thorium-default-api-keys.patch".to_string(),
    ]);
    let found = Records {
        overlay: more,
        ..Records::new()
    }
    .problems();
    assert_eq!(found.len(), 2);
    assert!(found.iter().all(|p| p.contains("it is published")));
}

#[test]
fn test_nothing_else_is_withheld() {
    let more = format!(
        "{{\"withheld\": {{\"other/bare.patch\": \"{}\", \"other/ours.patch\": \"{}\"}}}}",
        "0".repeat(40),
        "2".repeat(40)
    );
    assert_eq!(
        Records {
            upstream_json: more,
            ..Records::new()
        }
        .problems(),
        ["other/ours.patch: withheld in source/UPSTREAM.json, but it has a licence and is no known exception"]
    );
}

#[test]
fn test_the_research_must_say_the_same() {
    let licensed = RESEARCH.replace("NOT STATED", "MIT");
    assert_eq!(
        Records {
            research_tsv: licensed,
            ..Records::new()
        }
        .problems(),
        ["bare.patch: NOT STATED in the inventory, MIT in the research"]
    );
    let empty = Records {
        research_tsv: "patch\torigin\tlicense\tevidence\n".to_string(),
        ..Records::new()
    };
    assert!(empty.problems()[0].contains("no row in the research"));
    // a header that names a licence wins in the inventory; the research row then shows the difference
    let mut turned = rows();
    turned[1].license = "BSD-3-Clause".to_string();
    let found = Records {
        inventory_md: render_table(&turned, "the upstream patch series"),
        ..Records::new()
    }
    .problems();
    assert!(found.contains(&"bare.patch: NOT STATED in the research, BSD-3-Clause in the inventory".to_string()));
    assert!(found.contains(
        &"other/bare.patch: withheld in source/UPSTREAM.json, but it has a licence and is no known exception"
            .to_string()
    ));
}

#[test]
fn test_every_one_has_a_decision() {
    let records = Records {
        decisions_md: "# Patches without a licence\n\nbare.patch is mentioned.\n".to_string(),
        ..Records::new()
    };
    assert_eq!(
        records.problems(),
        ["bare.patch: no section in docs/legal/UNLICENSED_PATCHES.md"]
    );
}

#[test]
fn test_unknown_is_a_problem() {
    let mut more = rows();
    more.push(Row::new("new.patch", "unknown", "UNKNOWN", "x"));
    let records = Records {
        inventory_md: render_table(&more, "the upstream patch series"),
        ..Records::new()
    };
    assert_eq!(
        records.problems(),
        ["new.patch: the inventory says UNKNOWN; research it first"]
    );
}

#[test]
fn test_a_release_may_not_carry_one() {
    assert_eq!(
        Records {
            release: true,
            ..Records::new()
        }
        .problems(),
        ["bare.patch: still without a licence; a release may not carry it"]
    );
    let resolved = Records {
        inventory_md: render_table(&rows()[..1], "the upstream patch series"),
        research_tsv: String::new(),
        upstream_json: keys_only(),
        release: true,
        ..Records::new()
    };
    assert_eq!(resolved.problems(), Vec::<String>::new());
}

// TreeTests

fn tree(t: &Temp, patches: &[(&str, String)]) -> PathBuf {
    let mut series = String::new();
    for (name, text) in patches {
        t.write(&format!("other/{name}"), text);
        series.push_str(&format!("other/{name}\n"));
    }
    t.write("patch_scripts/series/series", &series);
    t.root().to_path_buf()
}

#[test]
fn test_a_series_that_matches_the_inventory() {
    let t = Temp::new();
    let tree = tree(
        &t,
        &[
            ("ours.patch", header("BSD-3-Clause") + DIFF),
            ("bare.patch", header("NOT STATED") + DIFF),
        ],
    );
    assert_eq!(tree_problems(&tree, &inventory()).unwrap(), Vec::<String>::new());
}

#[test]
fn test_a_patch_without_a_row_and_a_row_without_a_patch() {
    let t = Temp::new();
    let tree = tree(
        &t,
        &[
            ("ours.patch", header("BSD-3-Clause") + DIFF),
            ("new.patch", header("MIT") + DIFF),
        ],
    );
    let found = tree_problems(&tree, &inventory()).unwrap();
    assert_eq!(found.len(), 2);
    assert!(found[0].contains("new.patch: in the series, but the inventory has no row for it"));
    assert_eq!(found[1], "bare.patch: a row in the inventory, but not in the series");
}

#[test]
fn test_headers_say_not_stated_for_exactly_these_patches() {
    let t = Temp::new();
    // the header is read wherever it stands before the diff, also below a long description
    let long = "A description.\n".repeat(60);
    let tree = tree(
        &t,
        &[
            ("ours.patch", long + &header("NOT STATED") + DIFF),
            ("bare.patch", header("MIT") + DIFF),
        ],
    );
    assert_eq!(
        tree_problems(&tree, &inventory()).unwrap(),
        [
            "ours.patch: its header says NOT STATED, the inventory says it has a licence",
            "bare.patch: its header says MIT, the inventory says NOT STATED",
        ]
    );
}

// RepositoryTests

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("..")
}

#[test]
fn test_the_repository_agrees_with_itself() {
    let (bare, found) = check(&repo(), None, false).unwrap();
    assert_eq!(found, Vec::<String>::new());
    let json =
        thoron_common::pyjson::loads(&thoron_common::python::read_text(&repo().join(UPSTREAM)).unwrap()).unwrap();
    let withheld: BTreeSet<String> = json
        .get("withheld")
        .and_then(|w| w.as_map())
        .unwrap()
        .iter()
        .map(|(p, _)| thoron_common::paths::name(&p.to_string_lossy()))
        .collect();
    let mut wanted: BTreeSet<String> = bare.into_iter().collect();
    wanted.extend(OTHER_WITHHELD.iter().map(|p| thoron_common::paths::name(p)));
    assert_eq!(withheld, wanted);
}

#[test]
fn test_check_names_a_missing_record_and_main_reports() {
    let t = Temp::new();
    assert_eq!(
        check(t.root(), None, false).unwrap(),
        (
            Vec::new(),
            vec!["docs/legal/PATCH_LICENSES.md is not in the repository".to_string()]
        )
    );
    // what main prints for it: tests/cli.rs, where the program is built
}
