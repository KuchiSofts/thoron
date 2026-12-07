// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The tests of `thoron-legal patch-licenses`.

use super::Temp;
use crate::licenses::*;

const CREDITS: &str = "| Project | Link | Licence of the project |
|---|---|---|
| Bromite | https://github.com/bromite/bromite | GPL-3.0 |
| enable-chromium-hevc-hardware-decoding (StaZhu) | https://github.com/StaZhu/enable-chromium-hevc-hardware-decoding | MIT |
| Debian Chromium packaging | https://salsa.debian.org/chromium-team/chromium | see licence inventory (ROADMAP **L.1**) |
";
const PATCHES_MD: &str = "| Patch | Source |
|---|---|
| [`bromite-thing.patch`](../other/bromite-thing.patch) | From [Bromite](https://github.com/bromite/bromite) flags work |
| [`hevc.patch`](../other/hevc.patch) | [StaZhu/enable-chromium-hevc-hardware-decoding](https://github.com/StaZhu/enable-chromium-hevc-hardware-decoding) HEVC |
| [`debian-fix.patch`](../other/debian-fix.patch) | Debian packaging fix from https://salsa.debian.org/chromium-team/chromium |
| [`mystery.patch`](../other/mystery.patch) | does something useful |
";

fn project<'p>(projects: &'p Projects, name: &str) -> &'p Project {
    &projects.iter().find(|(n, _)| n == name).unwrap().1
}

// PatchLicenseTests

#[test]
fn test_load_projects_from_credits_table() {
    let projects = load_projects(CREDITS);
    assert_eq!(project(&projects, "Bromite").license, "GPL-3.0");
    assert_eq!(project(&projects, "Debian Chromium packaging").license, "UNKNOWN");
}

#[test]
fn test_header_wins() {
    let projects = load_projects(CREDITS);
    let text = "Origin: Some Project https://example.org\nAuthor: A Person\nLicense: BSD-3-Clause\n---\n";
    let row = classify(text, PATCHES_MD, "bromite-thing.patch", &projects, None);
    assert_eq!(
        (row.origin.as_str(), row.license.as_str()),
        ("Some Project https://example.org", "BSD-3-Clause")
    );
    assert!(row.evidence.contains("header"));
}

#[test]
fn test_patches_md_mapping() {
    let projects = load_projects(CREDITS);
    let row = classify(
        "diff --git a/x b/x\n",
        PATCHES_MD,
        "bromite-thing.patch",
        &projects,
        None,
    );
    assert_eq!((row.origin.as_str(), row.license.as_str()), ("Bromite", "GPL-3.0"));
    assert_eq!(classify("", PATCHES_MD, "hevc.patch", &projects, None).license, "MIT");
}

#[test]
fn test_unknown_flagged_and_sorted_first() {
    let projects = load_projects(CREDITS);
    let rows: Vec<Row> = ["bromite-thing.patch", "mystery.patch", "debian-fix.patch"]
        .iter()
        .map(|n| classify("", PATCHES_MD, n, &projects, None))
        .collect();
    assert_eq!(rows[1].license, "UNKNOWN");
    assert_eq!(rows[2].license, "UNKNOWN"); // project known, licence still pending
    let table = render_table(&rows, "the upstream patch series");
    let body: Vec<&str> = table.lines().filter(|l| l.starts_with("| `")).collect();
    assert!(body[0].starts_with("| `debian-fix.patch`") || body[0].starts_with("| `mystery.patch`"));
    assert!(body.last().unwrap().starts_with("| `bromite-thing.patch`"));
    assert!(!table.contains("](../")); // relative links from PATCHES.md are flattened
}

#[test]
fn test_conditional_series_lines_resolve_to_the_patch_file() {
    let t = Temp::new();
    t.write(
        "patch_scripts/series/series",
        "[raspi] other/a.patch\n[sse2] third_party/angle: other/SSE2/b.patch\nv8: other/c.patch\nother/d.patch\n",
    );
    assert_eq!(
        series_patches(t.root()).unwrap(),
        ["other/a.patch", "other/SSE2/b.patch", "other/c.patch", "other/d.patch"]
    );
}

// test_runs_as_a_script is in tests/cli.rs, where the program is built for it.

/// What `patch_licenses.main(args)` returns; the inventory is written to `out`.
fn main(
    tree: &std::path::Path,
    credits: &std::path::Path,
    out: &std::path::Path,
    research: Option<&std::path::Path>,
) -> (u8, String) {
    let (lines, code) = run(tree, credits, out, "the upstream patch series", research).unwrap();
    (code, lines.join("\n"))
}

#[test]
fn test_exit_code_reflects_unknowns() {
    let t = Temp::new();
    let tree = t.root().join("tree");
    t.write("tree/docs/PATCHES.md", PATCHES_MD);
    t.write("tree/other/bromite-thing.patch", "diff\n");
    t.write("tree/other/mystery.patch", "diff\n");
    let credits = t.write("CREDITS.md", CREDITS);
    let out = t.root().join("out.md");
    t.write(
        "tree/patch_scripts/series/series",
        "chrome: other/bromite-thing.patch\n",
    );
    assert_eq!(main(&tree, &credits, &out, None).0, 0);
    t.write(
        "tree/patch_scripts/series/series",
        "# comment\nchrome: other/bromite-thing.patch\nchrome: other/mystery.patch\n",
    );
    assert_eq!(main(&tree, &credits, &out, None).0, 1);
    assert!(thoron_common::python::read_text(&out)
        .unwrap()
        .contains("mystery.patch"));
}

const RESEARCH: &str = "patch\torigin\tlicense\tevidence
# comment lines and blank lines are ignored

mystery.patch\tThorium (Alex313031)\tBSD-3-Clause\tno match in the compared projects
bromite-thing.patch\tCromite\tGPL-3.0\t120 of 130 added lines identical to Cromite X.patch
unclear.patch\tChromium_Clang (RobRich999)\tNOT STATED\tauthor publishes no licence
";

// ResearchTests

#[test]
fn test_load_research_reads_rows() {
    let research = load_research(RESEARCH).unwrap();
    let names: Vec<&str> = research.keys().map(String::as_str).collect();
    assert_eq!(names, ["bromite-thing.patch", "mystery.patch", "unclear.patch"]);
    assert_eq!(research["unclear.patch"].license, "NOT STATED");
}

#[test]
fn test_load_research_rejects_bad_rows() {
    let bad = [
        "patch\torigin\tlicense\tevidence\nx.patch\tA\tBSD-3-Clause\n".to_string(), // missing column
        "patch\torigin\tlicense\tevidence\nx.patch\tA\tPublic-ish\te\n".to_string(), // not an allowed licence
        "patch\torigin\tlicense\tevidence\nx.patch\tA\tMIT\te\nx.patch\tB\tMIT\te\n".to_string(), // duplicate
        format!(
            "patch\torigin\tlicense\tevidence\nx.patch\tA\tMIT\tsee {} here\n",
            '\u{2014}'
        ), // long dash
        "patch\torigin\tlicense\tevidence\nx.patch\tA\tUNKNOWN\te\n".to_string(),   // research never says UNKNOWN
    ];
    for text in bad {
        assert!(load_research(&text).is_err(), "{text}");
    }
}

#[test]
fn test_research_beats_patches_md_but_not_the_header() {
    let (projects, research) = (load_projects(CREDITS), load_research(RESEARCH).unwrap());
    let row = classify("diff\n", PATCHES_MD, "bromite-thing.patch", &projects, Some(&research));
    assert_eq!((row.origin.as_str(), row.license.as_str()), ("Cromite", "GPL-3.0"));
    assert!(row.evidence.starts_with("research: "));
    let row = classify("diff\n", PATCHES_MD, "mystery.patch", &projects, Some(&research));
    assert_eq!(row.license, "BSD-3-Clause");
    let header = "License: MIT\n---\n";
    assert_eq!(
        classify(header, PATCHES_MD, "mystery.patch", &projects, Some(&research)).license,
        "MIT"
    );
}

#[test]
fn test_header_that_agrees_with_research_keeps_the_research_evidence() {
    let (projects, research) = (load_projects(CREDITS), load_research(RESEARCH).unwrap());
    let header = "Origin: Cromite\nAuthor: uazo\nLicense: GPL-3.0\n\ndiff\n";
    let row = classify(header, PATCHES_MD, "bromite-thing.patch", &projects, Some(&research));
    assert_eq!(row.license, "GPL-3.0");
    assert!(row.evidence.starts_with("research: "), "{}", row.evidence);
}

#[test]
fn test_header_that_agrees_with_patches_md_keeps_that_evidence() {
    let projects = load_projects(CREDITS);
    let plain = classify("diff\n", PATCHES_MD, "bromite-thing.patch", &projects, None); // no research row
    let header = format!(
        "Origin: {}\nAuthor: x\nLicense: {}\n\ndiff\n",
        plain.origin, plain.license
    );
    let row = classify(&header, PATCHES_MD, "bromite-thing.patch", &projects, None);
    assert_eq!(row.evidence, plain.evidence);
}

#[test]
fn test_not_stated_project_licence_is_kept_distinct() {
    let projects =
        load_projects("| Chromium_Clang (RobRich999) | https://github.com/RobRich999/Chromium_Clang | not stated |\n");
    assert_eq!(project(&projects, "Chromium_Clang (RobRich999)").license, "NOT STATED");
}

#[test]
fn test_not_stated_is_flagged_in_the_table() {
    let (projects, research) = (load_projects(CREDITS), load_research(RESEARCH).unwrap());
    let row = classify("diff\n", PATCHES_MD, "unclear.patch", &projects, Some(&research));
    let table = render_table(&[row], "the upstream patch series");
    assert!(table.contains("**NOT STATED**"));
    assert!(table.contains("NOT STATED: 1"));
}

#[test]
fn test_the_table_is_read_back_as_it_was_written() {
    let rows = vec![
        Row::new(
            "a.patch",
            "Thorium (Alex313031, gz83); idea from Iridium",
            "BSD-3-Clause",
            "research: x",
        ),
        Row::new(
            "b.patch",
            "ungoogled-chromium, Bromite",
            "BSD-3-Clause AND GPL-3.0",
            "y",
        ),
        Row::new("c.patch", "Chromium_Clang (RobRich999)", NOT_STATED, "z"),
    ];
    let mut read = read_table(&render_table(&rows, "the upstream patch series"));
    read.sort_by(|a, b| a.patch.cmp(&b.patch));
    assert_eq!(read, rows);
    let names: Vec<Vec<String>> = rows.iter().map(|r| origin_names(&r.origin)).collect();
    assert_eq!(
        names,
        [
            vec!["Thorium", "Iridium"],
            vec!["ungoogled-chromium", "Bromite"],
            vec!["Chromium_Clang"]
        ]
    );
    assert_eq!(
        read_table("# Patch licence inventory\n\n| Patch | Origin | Licence | Evidence |\n|---|---|---|---|\n"),
        []
    );
}

#[test]
fn test_main_fails_on_not_stated_and_on_stale_research() {
    let t = Temp::new();
    let tree = t.root().join("tree");
    t.write("tree/docs/PATCHES.md", PATCHES_MD);
    for n in ["mystery.patch", "unclear.patch"] {
        t.write(&format!("tree/other/{n}"), "diff\n");
    }
    let credits = t.write("CREDITS.md", CREDITS);
    let out = t.root().join("out.md");
    let series = "tree/patch_scripts/series/series";
    t.write(series, "chrome: other/mystery.patch\n");
    let research = t.write(
        "origins.tsv",
        "patch\torigin\tlicense\tevidence\nmystery.patch\tThorium\tBSD-3-Clause\te\n",
    );
    assert_eq!(main(&tree, &credits, &out, Some(&research)).0, 0);
    t.write(series, "chrome: other/mystery.patch\nchrome: other/unclear.patch\n");
    let without_bromite = RESEARCH.replace(
        "bromite-thing.patch\tCromite\tGPL-3.0\t120 of 130 added lines identical to Cromite X.patch\n",
        "",
    );
    t.write("origins.tsv", &without_bromite);
    assert_eq!(main(&tree, &credits, &out, Some(&research)).0, 1); // NOT STATED blocks a release
    t.write("origins.tsv", RESEARCH); // names bromite-thing.patch, not in the series
    let (code, printed) = main(&tree, &credits, &out, Some(&research));
    assert_eq!(code, 1);
    assert!(printed.contains("bromite-thing.patch")); // stale research row is reported
}

// --- what the Rust program does itself -----------------------------------------------------

#[test]
fn the_inventory_reads_as_the_python_tool_writes_it() {
    let rows = vec![
        Row::new("b.patch", "Bromite", "GPL-3.0", "y"),
        Row::new("A.patch", "unknown", UNKNOWN, "x"),
        Row::new("c.patch", "Someone", NOT_STATED, "z"),
    ];
    assert_eq!(
        render_table(&rows, "M159"),
        "# Patch licence inventory

Generated by `thoron-legal patch-licenses` from M159: each patch's header, else our audited
research in `tools/legal/patch_origins.tsv` (method: `docs/legal/PATCH_ORIGINS.md`), else its row in
the upstream `docs/PATCHES.md`, matched against the project licences in `CREDITS.md`. Rows marked
**UNKNOWN** need research and rows marked **NOT STATED** need the author's permission (or a rewrite)
before the first release (ROADMAP **L.1**).

Summary: GPL-3.0: 1, NOT STATED: 1, UNKNOWN: 1 (total 3)

| Patch | Origin | Licence | Evidence |
|---|---|---|---|
| `A.patch` | unknown | **UNKNOWN** | x |
| `c.patch` | Someone | **NOT STATED** | z |
| `b.patch` | Bromite | GPL-3.0 | y |
"
    );
}

#[test]
fn cells_are_cleaned_and_cut_as_python_cuts_them() {
    let projects = load_projects(CREDITS);
    let long = format!(
        "| [`long.patch`](x) | {} [a link](http://e.org) \u{2014} {} |\n",
        "\u{e9}".repeat(150),
        "x".repeat(20)
    );
    let row = classify("", &long, "long.patch", &projects, None);
    assert_eq!(row.license, UNKNOWN);
    assert_eq!(row.evidence.chars().count(), 160);
    assert!(row.evidence.ends_with("...") && row.evidence.starts_with(&"\u{e9}".repeat(150)));
    // a project's name counts only as a whole word, not inside another
    let row = classify("", "| `w.patch` | the Bromite-ish fork |\n", "w.patch", &projects, None);
    assert_eq!(row.license, UNKNOWN);
    let row = classify("", "| `w.patch` | after bromite's work |\n", "w.patch", &projects, None);
    assert_eq!(row.license, "GPL-3.0");
    let row = classify(
        "",
        "| `w.patch` | a backport of crrev.com/1 |\n",
        "w.patch",
        &projects,
        None,
    );
    assert_eq!(
        (row.origin.as_str(), row.license.as_str()),
        ("Chromium", "BSD-3-Clause")
    );
}
