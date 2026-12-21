// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The tests of `thoron-docs check`.

use std::fs;
use std::path::{Path, PathBuf};

use super::Temp;
use crate::check::*;

const LEGEND: &str =
    "Status legend: \u{2b1c} todo \u{b7} \u{1f504} in progress \u{b7} \u{2705} done \u{b7} \u{26d4} blocked\n";

/// What `check_docs.main(["--root", root] + extra)` prints and returns; the private list is one that is not there.
fn main(root: &Path, private: bool) -> (u8, String) {
    let mut out = Vec::new();
    let code = run(root, private, &root.join("no-such-private-list.txt"), &mut out).unwrap();
    (code, String::from_utf8(out).unwrap())
}

fn private(root: &Path, files: &[PathBuf], list: Option<&Path>) -> Vec<String> {
    check_private(root, files, list).unwrap()
}

fn links(root: &Path, files: &[PathBuf]) -> Vec<String> {
    check_links(root, files).unwrap()
}

#[test]
fn test_broken_relative_link_reported() {
    let t = Temp::new();
    let a = t.write("a.md", "[x](docs/missing.md)\n");
    let problems = links(t.root(), &[a]);
    assert_eq!(problems.len(), 1);
    assert!(problems[0].contains("a.md:1"), "{problems:?}");
}

#[test]
fn test_valid_links_and_anchors_pass() {
    let t = Temp::new();
    t.write("docs/b.md", "# sec\n");
    let a = t.write("a.md", "[x](docs/b.md#sec) [y](https://e.org) [z](#top)\n\n## Top\n");
    assert_eq!(links(t.root(), &[a]), Vec::<String>::new());
}

#[test]
fn test_changelog_requires_unreleased() {
    let t = Temp::new();
    let bad = t.write("bad/CHANGELOG.md", "# Changelog\n\n## [1.0.0] - 2026-01-01\n");
    let good = t.write(
        "good/CHANGELOG.md",
        "# Changelog\n\n## [Unreleased]\n\n## [1.0.0] - 2026-01-01\n",
    );
    assert_eq!(check_changelog(&bad).unwrap().len(), 1);
    assert_eq!(check_changelog(&good).unwrap(), Vec::<String>::new());
}

#[test]
fn test_changelog_keeps_its_short_form() {
    let t = Temp::new();
    let good = t.write(
        "good/CHANGELOG.md",
        "# Changelog\n\nOne line per change.\n\n## [Unreleased]\n\n### Added\n\n- **Tabs:** a change wrapped\n  onto a \
         second line.\n\n### Security\n\n- **Updates:** signed.\n\n## [0.1.1] - 2026-12-01\n\nBuilt on Chromium \
         158.0.8127.30.\n\n### Fixed\n\n- **Tabs:** kept.\n",
    );
    assert_eq!(check_changelog(&good).unwrap(), Vec::<String>::new());
    let bad = t.write(
        "bad/CHANGELOG.md",
        "# Changelog\n\n## [Unreleased]\n\n### Added\n\n- **Tabs:** new.\n\nThe reason is a long story.\n\n### \
         Performance\n\n- faster\n",
    );
    assert_eq!(
        check_changelog(&bad).unwrap(),
        [
            "CHANGELOG.md:9: not a change (`- text`, one line per change) and not a section heading",
            "CHANGELOG.md:11: `### Performance`: the sections are Added, Changed, Fixed, Removed, Security",
        ]
    );
}

#[test]
fn test_wiki_pages_link_to_pages_that_exist() {
    let t = Temp::new();
    t.write(
        "docs/wiki/Home.md",
        "# Thoron\n\n[Install](Install) and [its steps](Install#the-steps), [the source](https://example.org/x), \
         [up](#thoron).\n",
    );
    t.write(
        "docs/wiki/Install.md",
        "# Install\n\n## The steps\n\nBack to [home](Home).\n",
    );
    t.write("docs/wiki/_Sidebar.md", "- [Install](Install)\n");
    assert_eq!(check_wiki(t.root()).unwrap(), Vec::<String>::new());
    t.write(
        "docs/wiki/_Sidebar.md",
        "- [Install](Install)\n- [Updates](Updates)\n- [x](Install#no-such)\n- [y](install)\n- [z](#nowhere)\n",
    );
    assert_eq!(
        check_wiki(t.root()).unwrap(),
        [
            "docs/wiki/_Sidebar.md:2: no wiki page -> Updates",
            "docs/wiki/_Sidebar.md:3: broken anchor -> Install#no-such",
            "docs/wiki/_Sidebar.md:4: no wiki page -> install",
            "docs/wiki/_Sidebar.md:5: broken anchor -> #nowhere",
        ]
    );
}

#[test]
fn test_a_wiki_needs_its_home_page_and_main_checks_the_wiki() {
    let t = Temp::new();
    t.write("README.md", "# ok\n");
    t.write("docs/wiki/Install.md", "# Install\n");
    assert_eq!(
        check_wiki(t.root()).unwrap(),
        ["docs/wiki: no Home.md; a wiki needs its home page"]
    );
    let (code, out) = main(t.root(), false);
    assert_eq!(code, 1);
    assert!(out.contains("docs/wiki: no Home.md"), "{out}");
    t.write("docs/wiki/Home.md", "# Thoron\n\n[Install](Install)\n");
    assert_eq!(main(t.root(), false).0, 0);
}

#[test]
fn test_roadmap_duplicate_ids_and_legend() {
    let t = Temp::new();
    let bad = t.write(
        "bad/ROADMAP.md",
        "Last updated: 2026-11-07\n- [ ] **P1.1** one\n- [x] **P1.1** two\n",
    );
    let good = t.write(
        "good/ROADMAP.md",
        &format!("Last updated: 2026-11-07\n{LEGEND}- [ ] **P1.1** one\n- [x] **S.2** two\n"),
    );
    assert!(check_roadmap(&bad).unwrap().len() >= 2);
    assert_eq!(check_roadmap(&good).unwrap(), Vec::<String>::new());
}

#[test]
fn test_private_path_detected_without_echo() {
    let t = Temp::new();
    let doc = t.write("README.md", "Data lives in C:\\Users\\Someone\\x here.\n"); // privacy-check: allow
    let problems = private(t.root(), &[doc], None);
    assert_eq!(problems.len(), 1);
    assert!(!problems.iter().any(|p| p.contains("Someone")));
}

#[test]
fn test_private_list_entry_detected_without_echo() {
    let t = Temp::new();
    let secrets = t.write("private.txt", "SecretWord\n\n");
    let doc = t.write("README.md", "nothing to see: secretword\n");
    let problems = private(t.root(), &[doc], Some(&secrets));
    assert_eq!(problems.len(), 1);
    assert!(!problems.iter().any(|p| p.to_lowercase().contains("secret")));
}

// --- review I3: realistic personal paths, list encodings, scope, root ------------------

#[test]
fn test_private_path_variants_detected() {
    let samples = [
        "c:\\users\\someone\\x",  // privacy-check: allow
        "/c/Users/Someone/x",     // privacy-check: allow
        "/mnt/c/Users/Someone/x", // privacy-check: allow
        "/home/Someone/x",        // privacy-check: allow
        "/Users/someone/x",       // privacy-check: allow
    ];
    for sample in samples {
        let t = Temp::new();
        let doc = t.write("README.md", &format!("path: {sample}\n"));
        let problems = private(t.root(), &[doc], None);
        assert_eq!(problems.len(), 1, "{sample}: {problems:?}");
        assert!(!problems.iter().any(|p| p.to_lowercase().contains("someone")));
    }
}

#[test]
fn test_urls_with_users_segment_not_flagged() {
    let t = Temp::new();
    let doc = t.write(
        "README.md",
        "see https://api.github.com/users/octocat and /home/user/x\n",
    );
    assert_eq!(private(t.root(), &[doc], None), Vec::<String>::new());
}

#[test]
fn test_test_machine_account_not_flagged() {
    let t = Temp::new();
    let doc = t.write("check.py", "runuser -u tester -- mkdir -p /home/tester/portable\n");
    assert_eq!(private(t.root(), &[doc], None), Vec::<String>::new());
}

#[test]
fn test_private_list_with_bom_or_utf16_is_read() {
    let t = Temp::new();
    let doc = t.write("README.md", "mentions secretword here\n");
    let text = "SecretWord\r\nOther\r\n";
    let utf8_sig = [b"\xef\xbb\xbf".as_slice(), text.as_bytes()].concat();
    let utf16: Vec<u8> = [0xfeffu16]
        .into_iter()
        .chain(text.encode_utf16())
        .flat_map(u16::to_le_bytes)
        .collect();
    for (name, bytes) in [("utf-8-sig", utf8_sig), ("utf-16", utf16)] {
        let list = t.root().join(format!("list-{name}.txt"));
        fs::write(&list, bytes).unwrap();
        assert_eq!(
            private(t.root(), std::slice::from_ref(&doc), Some(&list)).len(),
            1,
            "{name}"
        );
    }
}

#[test]
fn test_allow_marker_skips_line() {
    let t = Temp::new();
    let doc = t.write("README.md", "fixture C:\\Users\\Someone\\x  privacy-check: allow\n"); // privacy-check: allow
    assert_eq!(private(t.root(), &[doc], None), Vec::<String>::new());
}

#[test]
fn test_long_dashes_flagged() {
    let t = Temp::new();
    let (em, en) = ('\u{2014}', '\u{2013}');
    let bad = t.write("README.md", &format!("one {em} two\nsizes 16{en}512\nfine - here\n"));
    let problems = check_dashes(t.root(), &[bad]).unwrap();
    assert_eq!(problems.len(), 2, "{problems:?}");
    assert!(problems[0].starts_with("README.md:1:"));
    let good = t.write("docs/ok.md", "only - short - dashes\n");
    assert_eq!(check_dashes(t.root(), &[good]).unwrap(), Vec::<String>::new());
}

#[test]
fn test_a_backslash_turned_into_a_control_character_is_flagged() {
    let t = Temp::new();
    let doc = t.root().join("docs").join("run.md");
    fs::create_dir_all(doc.parent().unwrap()).unwrap();
    fs::write(
        &doc,
        "# Run\r\n\r\n`py tools\release\release.py`\r\nsee C:\u{c}older\na\ttab is fine\n",
    )
    .unwrap();
    let problems = check_control_chars(t.root(), std::slice::from_ref(&doc)).unwrap();
    let wheres: Vec<&str> = problems.iter().map(|p| p.split(": control").next().unwrap()).collect();
    assert_eq!(wheres, ["docs/run.md:3", "docs/run.md:3", "docs/run.md:4"]);
    assert!(
        problems[0].ends_with("control character b'\\r' (a damaged backslash in a path?)"),
        "{problems:?}"
    );
    assert!(problems[2].contains("control character b'\\x0c'"), "{problems:?}");
    let good = t.root().join("docs").join("ok.md");
    fs::write(&good, "line\r\nother\nlast\tcell\n").unwrap();
    assert_eq!(check_control_chars(t.root(), &[good]).unwrap(), Vec::<String>::new());
}

#[test]
fn test_a_character_nobody_sees_is_flagged() {
    let t = Temp::new();
    let doc = t.root().join("docs").join("note.md");
    fs::create_dir_all(doc.parent().unwrap()).unwrap();
    // a reordered word, a word split unseen, and a message in tag characters
    fs::write(
        &doc,
        "# Note\r\nthe file is \u{202e}txt.exe\r\npass\u{200b}word\nplain\u{e0049}\u{e0067}\n",
    )
    .unwrap();
    let problems = check_hidden_chars(t.root(), std::slice::from_ref(&doc)).unwrap();
    assert_eq!(
        problems,
        [
            "docs/note.md:2: invisible character U+202E (a text direction control): a reader does not see it",
            "docs/note.md:3: invisible character U+200B (a zero-width character): a reader does not see it",
            "docs/note.md:4: invisible character U+E0049 (a tag character): a reader does not see it",
            "docs/note.md:4: invisible character U+E0067 (a tag character): a reader does not see it",
        ]
    );
    // what else draws nothing: a filler, a run of variation selectors, a line separator
    let more = t.root().join("docs").join("more.md");
    fs::write(
        &more,
        "a\u{3164}b\nA\u{fe01}\u{e0101}\nfirst\u{2028}second\nA\u{fe0f}\n",
    )
    .unwrap();
    assert_eq!(
        check_hidden_chars(t.root(), std::slice::from_ref(&more)).unwrap(),
        [
            "docs/more.md:1: invisible character U+3164 (an invisible filler): a reader does not see it",
            "docs/more.md:2: invisible character U+FE01 (a variation selector): a reader does not see it",
            "docs/more.md:2: invisible character U+E0101 (a variation selector): a reader does not see it",
            "docs/more.md:3: invisible character U+2028 (a line separator): a reader does not see it",
            "docs/more.md:4: invisible character U+FE0F (a variation selector): a reader does not see it",
        ]
    );
    // the selector that asks for the picture form of a sign is seen as that sign
    fs::write(&more, "done \u{2705}\u{fe0f} and warned \u{26a0}\u{fe0f}\n").unwrap();
    assert_eq!(
        check_hidden_chars(t.root(), std::slice::from_ref(&more)).unwrap(),
        Vec::<String>::new()
    );
    // a file that is not UTF-8 cannot be read for them
    fs::write(&more, b"# Title\nfine\nbroken \xff\xfe here\n").unwrap();
    assert_eq!(
        check_hidden_chars(t.root(), &[more]).unwrap(),
        ["docs/more.md:3: not UTF-8 text: it cannot be read for invisible characters"]
    );
    // a byte order mark at the start is an encoding mark; anywhere else it is a zero-width character
    let marked = t.root().join("docs").join("marked.md");
    fs::write(
        &marked,
        "\u{feff}# Title\nan accent \u{e9} and a sign \u{2705} are seen\n",
    )
    .unwrap();
    assert_eq!(
        check_hidden_chars(t.root(), std::slice::from_ref(&marked)).unwrap(),
        Vec::<String>::new()
    );
    fs::write(&marked, "# Title\nmid\u{feff}dle\n").unwrap();
    assert_eq!(check_hidden_chars(t.root(), &[marked]).unwrap().len(), 1);
}

#[test]
fn test_main_requires_readme_at_root() {
    let t = Temp::new();
    assert_eq!(main(t.root(), false).0, 2);
}

#[test]
fn test_main_scans_owned_python_files_for_private_data() {
    let t = Temp::new();
    t.write("README.md", "# ok\n");
    t.write("tools/x.py", "P = 'C:\\\\Users\\\\Someone\\\\x'\n"); // privacy-check: allow
    assert_eq!(main(t.root(), true).0, 1);
}

// --- nothing that describes one particular PC -----------------------------------------

#[test]
fn test_a_path_on_a_drive_other_than_c_is_flagged_without_echo() {
    let samples = [
        "build under X:\\work\\out",        // privacy-check: allow
        "copy it to x:/work/out",           // privacy-check: allow
        "swapFile=X:\\\\work\\\\swap.vhdx", // privacy-check: allow
        "$repo = 'X:\\path\\to\\repo'",     // privacy-check: allow
    ];
    for sample in samples {
        let t = Temp::new();
        let doc = t.write("README.md", &format!("{sample}\n"));
        let problems = private(t.root(), &[doc], None);
        assert_eq!(problems.len(), 1, "{sample}: {problems:?}");
        assert!(problems[0].contains("drive"));
        assert!(!problems[0].contains("work"));
    }
}

#[test]
fn test_c_drive_placeholders_and_urls_are_not_taken_for_a_drive() {
    let t = Temp::new();
    let doc = t.write(
        "README.md",
        "C:\\thoron-build\\out, c:/x, <drive>:\\x, %LOCALAPPDATA%\\x\nhttps://e.org/a file:///C:/x git@github.com:a/b\na \
         regex [a-z]:[\\\\/] and a ratio 10:/2 and key:/value\n",
    );
    assert_eq!(private(t.root(), &[doc], None), Vec::<String>::new());
}

#[test]
fn test_a_hardware_model_is_flagged() {
    let samples = [
        "CPU: Core i5-9400",   // privacy-check: allow
        "an AMD Ryzen 5 3600", // privacy-check: allow
        "GeForce RTX 3060",    // privacy-check: allow
        "Xeon E5 box",         // privacy-check: allow
    ]; // privacy-check: allow
    for sample in samples {
        let t = Temp::new();
        let doc = t.write("README.md", &format!("measured on {sample}\n"));
        let problems = private(t.root(), &[doc], None);
        assert_eq!(problems.len(), 1, "{sample}: {problems:?}");
        assert!(problems[0].contains("hardware"));
    }
}

#[test]
fn test_a_hardware_class_is_not_flagged() {
    let t = Temp::new();
    let doc = t.write(
        "README.md",
        "a 16-core / 32-thread desktop CPU with 64 GB of RAM\nAVX2 needs Haswell, Ryzen or newer; Core 2 is not enough\n",
    );
    assert_eq!(private(t.root(), &[doc], None), Vec::<String>::new());
}

#[test]
fn test_main_scans_scripts_and_every_doc_folder_of_ours() {
    for rel in [
        "tools/build/env.ps1",
        "tools/x.sh",
        "docs/security/NET.md",
        "docs/perf/run.md",
        "docs/new/x.md",
    ] {
        let t = Temp::new();
        t.write("README.md", "# ok\n");
        t.write(rel, "root is X:\\work here\n"); // privacy-check: allow
        assert_eq!(main(t.root(), true).0, 1, "{rel}");
    }
}

#[test]
fn test_main_refuses_a_character_nobody_sees_in_every_file_of_ours_and_in_a_patch() {
    for rel in [
        "SUPPORT.md",
        ".github/pull_request_template.md",
        ".github/DISCUSSION_TEMPLATE/ideas.yml",
        ".github/workflows/checks.yml",
        "docs/security/NET.md",
        "crates/x/src/lib.rs",
        "source/overlay/other/ks-x.patch",
    ] {
        let t = Temp::new();
        t.write("README.md", "# ok\n");
        t.write(rel, "pass\u{200b}word\n");
        assert_eq!(main(t.root(), false).0, 1, "{rel}");
        t.write(rel, "password\n");
        assert_eq!(main(t.root(), false).0, 0, "{rel}");
    }
    // a long dash in a patch is other people's text and stays
    let t = Temp::new();
    t.write("README.md", "# ok\n");
    t.write("source/overlay/other/ks-x.patch", "+// a range 1\u{2013}2\n");
    assert_eq!(main(t.root(), false).0, 0);
    // and in a file of ours it is refused, also under .github
    t.write(".github/ISSUE_TEMPLATE/config.yml", "about: a range 1\u{2013}2\n");
    assert_eq!(main(t.root(), false).0, 1);
}

#[test]
fn test_upstream_reference_docs_are_not_ours_to_judge() {
    let t = Temp::new();
    t.write("README.md", "# ok\n");
    t.write("docs/upstream/BUILDING.md", "root is X:\\work here\n"); // privacy-check: allow
    assert_eq!(main(t.root(), true).0, 0);
}

// --- review I4: every link form, exact case, inside the repository ---------------------

fn assert_one_broken(t: &Temp, text: &str) {
    let a = t.write("a.md", text);
    let problems = links(t.root(), &[a]);
    assert_eq!(problems.len(), 1, "{problems:?}");
}

#[test]
fn test_reference_style_link_checked() {
    let t = Temp::new();
    assert_one_broken(&t, "see [x][r]\n\n[r]: missing.md\n");
}

#[test]
fn test_badge_outer_link_checked() {
    let t = Temp::new();
    t.write("ok.png", "x");
    assert_one_broken(&t, "[![b](ok.png)](missing.md)\n");
}

#[test]
fn test_html_href_and_src_checked() {
    let t = Temp::new();
    let a = t.write(
        "a.md",
        "<a href=\"missing.md\">x</a> <img src=\"nope.png\"> <a href=\"https://e.org\">e</a>\n",
    );
    assert_eq!(links(t.root(), &[a]).len(), 2);
}

#[test]
fn test_case_mismatch_is_broken() {
    let t = Temp::new();
    t.write("docs/real.md", "x");
    assert_one_broken(&t, "[x](docs/REAL.md)\n");
}

#[test]
fn test_link_outside_root_is_broken() {
    let t = Temp::new();
    let name = t.root().file_name().unwrap().to_string_lossy().into_owned();
    let outside = t.root().parent().unwrap().join(format!("{name}-outside.md"));
    fs::write(&outside, "x").unwrap();
    let result = std::panic::catch_unwind(|| assert_one_broken(&t, &format!("[x](../{name}-outside.md)\n")));
    fs::remove_file(&outside).unwrap();
    result.unwrap();
}

#[test]
fn test_link_to_gitignored_file_is_broken() {
    let t = Temp::new();
    t.git_init();
    let root = t.root();
    fs::write(root.join(".gitignore"), "secret.md\n").unwrap();
    fs::write(root.join("secret.md"), "x").unwrap();
    fs::write(root.join("public.md"), "x").unwrap();
    let a = root.join("README.md");
    fs::write(&a, "[s](secret.md) [p](public.md)\n").unwrap();
    let problems = links(root, &[a]);
    assert_eq!(problems.len(), 1, "{problems:?}");
    assert!(problems[0].contains("secret.md"));
}

// --- section anchors must exist (GitHub heading slugs) -----------------------------------

#[test]
fn test_broken_anchor_reported() {
    let t = Temp::new();
    t.write("ROADMAP.md", "## P0 - Foundation\n");
    assert_one_broken(&t, "[p0](ROADMAP.md#p0--foundation)\n");
}

#[test]
fn test_valid_anchors_pass() {
    let t = Temp::new();
    t.write("ROADMAP.md", "## P0 - Foundation\n## Quality & performance (Q)\n");
    let a = t.write(
        "a.md",
        "[p0](ROADMAP.md#p0---foundation) [q](ROADMAP.md#quality--performance-q) [t](#top)\n\n## Top\n",
    );
    assert_eq!(links(t.root(), &[a]), Vec::<String>::new());
}

// --- what the Rust program does itself -----------------------------------------------------

#[test]
fn every_check_reports_in_its_order_and_the_count_comes_last() {
    let t = Temp::new();
    t.write(
        "README.md",
        "[x](missing.md)\n<!-- roadmap:start -->\n<!-- roadmap:end -->\n",
    );
    t.write("CHANGELOG.md", "# Changelog\n");
    t.write(
        "ROADMAP.md",
        &format!("Last updated: 2026-11-07\n{LEGEND}\n## P0 - x\n- [ ] **P0.1** one\n"),
    );
    let (code, out) = main(t.root(), true);
    assert_eq!(code, 1);
    let note = format!(
        "note: no private-strings list at {}; only built-in patterns are checked",
        thoron_common::paths::display(&t.root().join("no-such-private-list.txt"))
    );
    let lines: Vec<&str> = out.lines().collect();
    assert_eq!(
        lines,
        [
            note.as_str(),
            "README.md:1: broken link -> missing.md",
            "CHANGELOG.md: missing '## [Unreleased]' section",
            "README.md: roadmap section is out of date; run thoron-docs roadmap",
            "check_docs: 3 problem(s)",
        ]
    );
}

#[test]
fn a_missing_readme_names_the_root_as_python_shows_it() {
    let t = Temp::new();
    let given = format!("{}/./", t.root().to_string_lossy());
    let mut out = Vec::new();
    assert_eq!(run(Path::new(&given), false, Path::new("none"), &mut out).unwrap(), 2);
    let shown = thoron_common::paths::path_str(&given);
    assert_eq!(
        String::from_utf8(out).unwrap(),
        format!("check_docs: {shown} has no README.md; pass --root <repository root>\n")
    );
}

#[test]
fn hardware_and_paths_need_a_word_boundary() {
    let t = Temp::new();
    // a number of two digits is no model, a model inside a word is none, and a path after a word is none
    let doc = t.write("README.md", "ryzen 50\nxryzen 5 x\nsee a/Users/x\nx/home/y\n"); // privacy-check: allow
    assert_eq!(private(t.root(), &[doc], None), Vec::<String>::new());
    let doc = t.write("README.md", "ryzen 5, ok\n(/home/bob/x)\n"); // privacy-check: allow
    assert_eq!(private(t.root(), &[doc], None).len(), 2);
}

#[test]
fn test_a_roadmap_dated_before_its_newest_task_note_is_a_problem() {
    let t = Temp::new();
    let stale = t.write(
        "stale/ROADMAP.md",
        &format!("Last updated: 2026-12-07\n{LEGEND}- [ ] **Q.10** a report · 2026-12-11: first part\n"),
    );
    assert_eq!(
        check_roadmap(&stale).unwrap(),
        ["ROADMAP.md: 'Last updated: 2026-12-07' is older than its newest task note (2026-12-11)"]
    );
    let current = t.write(
        "current/ROADMAP.md",
        &format!("**Last updated:** 2026-12-11\n{LEGEND}- [ ] **Q.10** a report · 2026-12-11: first part\n"),
    );
    assert_eq!(check_roadmap(&current).unwrap(), Vec::<String>::new());
}

#[test]
fn test_roadmap_lone_pipe_does_not_hide_later_table_errors() {
    let t = Temp::new();
    let file = t.write(
        "ROADMAP.md",
        &format!(
            "Last updated: 2026-12-21\n{LEGEND}  |  \n\
             ## Upstream issue map\n\
             | #1 | one | P1.1 | ⬜ |\n"
        ),
    );
    assert_eq!(
        check_roadmap(&file).unwrap(),
        ["ROADMAP.md:5: Upstream issue map names unknown task P1.1"]
    );
}

#[test]
fn test_roadmap_next_lists_only_open_tasks_including_inside_ranges() {
    let t = Temp::new();
    let file = t.write(
        "ROADMAP.md",
        &format!(
            "Last updated: 2026-12-21\n{LEGEND}## Next\n\
             | | Work | Tasks |\n\
             |:-:|---|---|\n\
             | 🔄 | Follow up on Q.2 | P2b.4 - P2b.5, Q.1 |\n\
             | ⬜ | List with a literal \\| | P2b.4, Q.2, P3.7 |\n\
             | ⬜ | Range | Q.1 - Q.3 |\n\
             | ⬜ | Gap | Q.3-Q.5 |\n\
             ## Tasks\n\
             - [ ] **P2b.4** first · 🔄\n\
             - [ ] **P2b.5** second · ⛔\n\
             - [ ] **Q.1** open\n\
             - [x] **Q.2** done\n\
             - [ ] **Q.3** open\n\
             - [ ] **Q.5** open\n"
        ),
    );
    assert_eq!(
        check_roadmap(&file).unwrap(),
        [
            "ROADMAP.md:7: Next lists completed task Q.2",
            "ROADMAP.md:7: Next names unknown task P3.7",
            "ROADMAP.md:8: Next lists completed task Q.2",
            "ROADMAP.md:9: Next names unknown task Q.4",
        ]
    );
}

#[test]
fn test_roadmap_now_and_later_follow_the_next_rules_and_each_row_icon_matches_its_tasks() {
    let t = Temp::new();
    let file = t.write(
        "ROADMAP.md",
        &format!(
            "Last updated: 2026-12-21\n{LEGEND}## Now\n\
             | | Work | Tasks |\n\
             |:-:|---|---|\n\
             | 🔄 | **Right**: in progress | Q.1, P2b.4 |\n\
             | ⬜ | **Wrong icon**: one task is in progress | Q.1 - Q.3 |\n\
             ## Next\n\
             | 🔄 | **Wrong icon**: none started | Q.3 |\n\
             ## Later\n\
             | ⬜ | **Done**: finished | Q.2 |\n\
             | ⬜ | **Unknown**: missing | Q.9 |\n\
             | ⬜ | **Bad item**: not a task | soon |\n\
             | ⛔ | **Right**: blocked | P2b.5 |\n\
             ## Waiting on\n\
             | ⬜ | **Left alone** | Q.2 |\n\
             ## Tasks\n\
             - [ ] **P2b.4** first · 🔄\n\
             - [ ] **P2b.5** second · ⛔\n\
             - [ ] **Q.1** open\n\
             - [x] **Q.2** done\n\
             - [ ] **Q.3** open\n"
        ),
    );
    assert_eq!(
        check_roadmap(&file).unwrap(),
        [
            "ROADMAP.md:7: Now lists completed task Q.2",
            "ROADMAP.md:9: Next status is 🔄, but its tasks are ⬜",
            "ROADMAP.md:11: Later lists completed task Q.2",
            "ROADMAP.md:12: Later names unknown task Q.9",
            "ROADMAP.md:13: Later needs a task ID or a range in one track, not 'soon'",
        ]
    );
}

#[test]
fn test_roadmap_next_rejects_bad_ranges_and_stops_at_the_first_gap() {
    let t = Temp::new();
    let file = t.write(
        "ROADMAP.md",
        &format!(
            "Last updated: 2026-12-21\n{LEGEND}## Next\n\
             | ⬜ | Reversed | Q.3 - Q.1 |\n\
             | ⬜ | Mixed | Q.1 - S.2 |\n\
             | ⬜ | Too large | Q.1-Q.4294967296 |\n\
             | ⬜ | Missing | Q.1-Q.4294967295 |\n\
             - [ ] **Q.1** open\n"
        ),
    );
    let problems = check_roadmap(&file).unwrap();
    assert_eq!(problems.len(), 4);
    assert!(problems[..3]
        .iter()
        .all(|p| p.contains("Next needs a task ID or a range")));
    assert_eq!(problems[3], "ROADMAP.md:7: Next names unknown task Q.2");
}

#[test]
fn test_roadmap_tables_must_match_task_statuses() {
    let t = Temp::new();
    let stale = t.write(
        "stale/ROADMAP.md",
        &format!(
            "**Last updated:** 2026-12-11\n\
             {LEGEND}\
             ## Phase summary\n\
             | Phase | Goal | Status | Exit criteria | Depends on |\n\
             |---|---|---|---|---|\n\
             | [P0](#p0) | Done | ✅ | - | - |\n\
             | [P1](#p1) | Active | ⬜ | - | P0 |\n\
             \n\
             ## Tasks\n\
             - [x] **P0.1** foundation · ✅ 2026-12-11\n\
             - [x] **P1.1** done part · ✅ 2026-12-11\n\
             - [ ] **P1.2** open part · 🔄\n\
             - [x] **S.10** endpoints · ✅ 2026-12-11\n\
             \n\
             ## Upstream issue map\n\
             | Upstream issue | Summary | Thoron task | Status |\n\
             |---|---|---|---|\n\
             | #1 | one | S.10 | ⬜ |\n\
             | #2 | two | P1.1, P1.2 | ✅ |\n\
             | #3 | three | P9.9 | ⬜ |\n"
        ),
    );
    let problems = check_roadmap(&stale).unwrap();
    assert!(
        problems
            .iter()
            .any(|p| p.contains("Phase summary status for P1 is ⬜, but its tasks are 🔄")),
        "{problems:?}"
    );
    assert!(
        problems
            .iter()
            .any(|p| p.contains("Upstream issue map status for S.10 is ⬜, but its task(s) are ✅")),
        "{problems:?}"
    );
    assert!(
        problems
            .iter()
            .any(|p| p.contains("Upstream issue map status for P1.1, P1.2 is ✅, but its task(s) are 🔄")),
        "{problems:?}"
    );
    assert!(
        problems
            .iter()
            .any(|p| p.contains("Upstream issue map names unknown task P9.9")),
        "{problems:?}"
    );

    let synced = t.write(
        "synced/ROADMAP.md",
        &format!(
            "**Last updated:** 2026-12-11\n\
             {LEGEND}\
             ## Phase summary\n\
             | Phase | Goal | Status | Exit criteria | Depends on |\n\
             |---|---|---|---|---|\n\
             | [P0](#p0) | Done | ✅ | - | - |\n\
             | [P1](#p1) | Active | 🔄 | - | P0 |\n\
             \n\
             ## Tasks\n\
             - [x] **P0.1** foundation · ✅ 2026-12-11\n\
             - [x] **P1.1** done part · ✅ 2026-12-11\n\
             - [ ] **P1.2** open part · 🔄\n\
             - [x] **S.10** endpoints · ✅ 2026-12-11\n\
             \n\
             ## Upstream issue map\n\
             | Upstream issue | Summary | Thoron task | Status |\n\
             |---|---|---|---|\n\
             | #1 | one | S.10 | ✅ |\n\
             | #2 | two | P1.1, P1.2 | 🔄 |\n"
        ),
    );
    assert_eq!(check_roadmap(&synced).unwrap(), Vec::<String>::new());
}

#[test]
fn test_the_readme_names_the_chromium_and_the_release_of_the_source() {
    let t = Temp::new();
    t.write("source/UPSTREAM.json", "{\n  \"chromium\": \"160.0.8195.45\"\n}\n");
    t.write(
        "CHANGELOG.md",
        "# Changelog\n\n## [Unreleased]\n\n## [0.1.11] - 2026-12-20\n\n## [0.1.10] - 2026-12-17\n",
    );
    let stale = "# Thoron\n\n[![Chromium](https://img.shields.io/badge/Chromium-159.0.8154.34-24292f?style=flat-square)](CHANGELOG.md)\n\n> **Thoron 0.1.10 is out** for Windows.\n\n| Windows | **Available**: 0.1.11 |\n";
    t.write("README.md", stale);
    assert_eq!(
        check_readme_versions(t.root()).unwrap(),
        [
            "README.md: the Chromium badge says 159.0.8154.34, source/UPSTREAM.json says 160.0.8195.45",
            "README.md: says 0.1.10 is the release that is out, the newest in CHANGELOG.md is 0.1.11",
        ]
    );
    let (code, out) = main(t.root(), false);
    assert_eq!(code, 1);
    assert!(out.contains("the Chromium badge says 159.0.8154.34"), "{out}");
    t.write(
        "README.md",
        &stale
            .replace("159.0.8154.34", "160.0.8195.45")
            .replace("0.1.10 is out", "0.1.11 is out"),
    );
    assert_eq!(check_readme_versions(t.root()).unwrap(), Vec::<String>::new());
    assert_eq!(main(t.root(), false).0, 0);
}
