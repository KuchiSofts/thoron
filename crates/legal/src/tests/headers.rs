// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The tests of `thoron-legal patch-headers`: Origin, Author and License lines in every patch (ROADMAP S.7).

use std::collections::BTreeMap;

use super::{Temp, DIFF};
use crate::headers::*;
use crate::licenses::{Research, Row};

fn ours() -> String {
    format!("Thoron: a fix.\n\nOrigin: Thoron\nAuthor: KuchiSofts\nLicense: BSD-3-Clause\n\n{DIFF}")
}

fn row() -> Row {
    Row::new("", "Thorium (Alex313031, gz83)", "BSD-3-Clause", "x")
}

fn fields(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
    pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect()
}

// FieldTests

#[test]
fn test_fields_only_from_the_text_before_the_diff() {
    assert_eq!(
        header_fields(&ours()),
        fields(&[
            ("origin", "Thoron"),
            ("author", "KuchiSofts"),
            ("license", "BSD-3-Clause")
        ])
    );
    // a License: line inside the diff (for example in a changed source file) does not count
    assert_eq!(header_fields(&format!("{DIFF}+License: MIT\n")), fields(&[]));
}

#[test]
fn test_missing() {
    assert!(missing(&ours()).is_empty());
    assert_eq!(missing(DIFF), ["Origin", "Author", "License"]);
}

// AddTests

#[test]
fn test_adds_lines_from_research_before_the_diff() {
    let out = add_header(DIFF, &row()).unwrap();
    assert!(out.ends_with(DIFF));
    assert_eq!(
        header_fields(&out),
        fields(&[
            ("origin", "Thorium (Alex313031, gz83)"),
            ("author", "Alex313031, gz83"),
            ("license", "BSD-3-Clause")
        ])
    );
    assert!(out
        .split("diff --git")
        .next()
        .unwrap()
        .contains("docs/legal/PATCH_ORIGINS.md"));
}

#[test]
fn test_author_falls_back_to_the_origin() {
    let out = add_header(DIFF, &Row::new("", "Chromium, Thorium", "BSD-3-Clause", "x")).unwrap();
    assert_eq!(header_fields(&out)["author"], "Chromium, Thorium");
}

#[test]
fn test_several_projects_list_every_author() {
    let row = Row::new(
        "",
        "Thorium, RobRich999, electron-chromium-codecs (Muril-o)",
        "NOT STATED",
        "x",
    );
    let fields = header_fields(&add_header(DIFF, &row).unwrap());
    assert_eq!(
        fields["author"],
        "Thorium, RobRich999, electron-chromium-codecs (Muril-o)"
    );
    assert_eq!(fields["license"], "NOT STATED");
}

#[test]
fn test_idempotent_and_never_overwrites() {
    let once = add_header(DIFF, &row()).unwrap();
    assert_eq!(add_header(&once, &row()).unwrap(), once);
    assert_eq!(add_header(&ours(), &row()).unwrap(), ours()); // an existing header is never replaced
}

#[test]
fn test_partial_header_raises() {
    let err = add_header(&format!("Origin: Thoron\nLicense: MIT\n\n{DIFF}"), &row()).unwrap_err();
    assert!(err.contains("Author"), "{err}");
}

#[test]
fn test_keeps_an_existing_description_and_crlf() {
    let text = format!("Upstream description.\r\n\r\n{}", DIFF.replace('\n', "\r\n"));
    let out = add_header(&text, &row()).unwrap();
    assert!(out.contains("Upstream description."));
    assert!(!out.replace("\r\n", "").contains('\n'));
}

// LintTests

#[test]
fn test_lint_names_patches_without_headers() {
    let t = Temp::new();
    t.write("other/ours.patch", &ours());
    t.write("other/theirs.patch", DIFF);
    t.write("patch_scripts/series/series", "other/ours.patch\nother/theirs.patch\n");
    let problems = lint(t.root(), None).unwrap();
    assert_eq!(problems.len(), 1);
    assert!(problems[0].contains("theirs.patch"));
}

#[test]
fn test_header_licence_must_match_the_research() {
    let t = Temp::new();
    t.write("other/a.patch", &add_header(DIFF, &row()).unwrap());
    t.write("patch_scripts/series/series", "other/a.patch\n");
    let research = |licence: &str| -> Research {
        Research::from([("a.patch".to_string(), Row::new("a.patch", "x", licence, "x"))])
    };
    assert_eq!(
        lint(t.root(), Some(&research("BSD-3-Clause"))).unwrap(),
        Vec::<String>::new()
    );
    assert!(lint(t.root(), Some(&research("GPL-3.0")))
        .unwrap()
        .iter()
        .any(|p| p.contains("GPL-3.0")));
}

// --- what the Rust program does itself -----------------------------------------------------

#[test]
fn add_keeps_the_patch_s_own_bytes_and_skips_unknown_licences() {
    let t = Temp::new();
    let mut theirs = b"An upstream fix \xff.\n\n".to_vec();
    theirs.extend_from_slice(DIFF.as_bytes());
    std::fs::create_dir_all(t.root().join("other")).unwrap();
    std::fs::write(t.root().join("other/theirs.patch"), &theirs).unwrap();
    t.write("other/mystery.patch", DIFF);
    t.write("other/ours.patch", &ours());
    t.write(
        "patch_scripts/series/series",
        "other/theirs.patch\nother/mystery.patch\nother/ours.patch\n",
    );
    t.write("docs/PATCHES.md", "| [`theirs.patch`](x) | From Thorium |\n");
    t.write("CREDITS.md", "| Project | Link | Licence |\n");
    t.write("origins.tsv", "patch\torigin\tlicense\tevidence\n");
    let mut said = Vec::new();
    let line = run_add(
        t.root(),
        &t.root().join("CREDITS.md"),
        &t.root().join("origins.tsv"),
        &mut said,
    )
    .unwrap();
    assert_eq!(line, "patch headers: added to 1 patch(es)");
    assert_eq!(
        String::from_utf8(said).unwrap(),
        "patch_headers: other/mystery.patch: licence unknown, not changed\n"
    );
    let written = std::fs::read(t.root().join("other/theirs.patch")).unwrap();
    let header =
        "Origin: Thorium\nAuthor: Thorium\nLicense: BSD-3-Clause\nSource and evidence: Thoron's licence research, \
                  docs/legal/PATCH_ORIGINS.md\n\n";
    assert_eq!(written, [header.as_bytes(), &theirs].concat());
    let (problems, line, code) = run_lint(t.root(), &t.root().join("origins.tsv")).unwrap();
    assert_eq!(
        problems,
        ["patch_headers: other/mystery.patch: no Origin, Author, License line"]
    );
    assert_eq!((line.as_str(), code), ("patch headers: 1 problem(s)", 1));
}
