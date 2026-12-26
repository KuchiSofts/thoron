// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! Release notes generator (ROADMAP P2.13).

use std::fs;
use std::path::{Path, PathBuf};

use regex::Regex;

use super::support::{arg, git_as, run, Temp};
use crate::changelog as cl;
use thoron_common::pyjson::{self, Value};

fn strings(items: &[&str]) -> Vec<String> {
    items.iter().map(|s| s.to_string()).collect()
}

fn group<'a>(groups: &'a [(String, Vec<String>)], name: &str) -> &'a Vec<String> {
    &groups.iter().find(|(n, _)| n == name).unwrap().1
}

#[test]
fn test_prefixes_group_and_are_stripped() {
    let groups = cl::group_commits(&strings(&[
        "sec: close a hole",
        "fix: tab colours",
        "perf: faster start",
        "ui: new icon",
        "build: faster CI",
        "docs: guide",
        "Something else",
        "Merge pull request #9 from x/y",
    ]));
    assert_eq!(group(&groups, "Security"), &strings(&["close a hole"]));
    assert_eq!(group(&groups, "Fixes"), &strings(&["tab colours"]));
    assert_eq!(group(&groups, "Performance"), &strings(&["faster start"]));
    assert_eq!(group(&groups, "User interface"), &strings(&["new icon"]));
    assert_eq!(group(&groups, "Build"), &strings(&["faster CI"]));
    assert_eq!(group(&groups, "Documentation"), &strings(&["guide"]));
    assert_eq!(group(&groups, "Other changes"), &strings(&["Something else"]));
    assert!(!groups
        .iter()
        .any(|(_, l)| l.iter().any(|s| s == "Merge pull request #9 from x/y")));
}

#[test]
fn test_security_comes_first() {
    assert_eq!(cl::CATEGORIES[0], "Security");
}

#[test]
fn test_issue_references() {
    assert_eq!(
        cl::issues(&["Fixes #12", "closes #3 and fixes #12", "see #99"]),
        vec!["3", "12"]
    );
}

#[test]
fn test_issue_numbers_as_python_reads_them() {
    // `\d` takes the digits of any script, int() reads them, and an int has no limit
    assert_eq!(
        cl::issues(&[
            "fixes #\u{661}\u{662}",
            "fixes #007",
            "closes #123456789012345678901234567890123456789012"
        ]),
        vec!["7", "12", "123456789012345678901234567890123456789012"]
    );
}

#[test]
fn test_added_removed_refreshed() {
    let pairs = |p: &[(&str, &str)]| {
        p.iter()
            .map(|(a, b)| (a.to_string(), b.to_string()))
            .collect::<Vec<_>>()
    };
    let old = pairs(&[("other/a.patch", "A"), ("other/b.patch", "B"), ("other/c.patch", "C")]);
    let new = pairs(&[("other/a.patch", "A"), ("other/b.patch", "B2"), ("other/d.patch", "D")]);
    let ch = cl::series_changes(&old, &new);
    assert_eq!(
        ch,
        [
            ("added".to_string(), strings(&["d.patch"])),
            ("removed".to_string(), strings(&["c.patch"])),
            ("refreshed".to_string(), strings(&["b.patch"]))
        ]
    );
}

fn fix(cve: &str, severity: &str, title: &str) -> Value {
    Value::map(vec![
        ("cve", Value::str(cve)),
        ("severity", Value::str(severity)),
        ("title", Value::str(title)),
    ])
}

#[test]
fn test_sorted_by_severity_then_cve() {
    let fixes = [
        fix("CVE-2026-2", "Medium", "m"),
        fix("CVE-2026-3", "Critical", "c"),
        fix("CVE-2026-1", "High", "h"),
    ];
    let sorted = cl::sort_security(&fixes).unwrap();
    let cves: Vec<&str> = sorted.iter().map(|f| f.get("cve").unwrap().as_str().unwrap()).collect();
    assert_eq!(cves, vec!["CVE-2026-3", "CVE-2026-1", "CVE-2026-2"]);
}

#[test]
fn test_unknown_severity_is_refused() {
    assert!(cl::sort_security(&[fix("CVE-1", "Spicy", "x")]).is_err());
}

#[test]
fn test_every_problem_of_a_security_list_is_named() {
    let good = fix("CVE-2026-1", "High", "Use after free in V8");
    let mut exploited = good.clone();
    if let Value::Map(pairs) = &mut exploited {
        pairs.push(("exploited".into(), Value::Bool(true)));
    }
    assert_eq!(
        cl::security_problems(&Value::List(vec![good.clone(), exploited])),
        Vec::<String>::new()
    );
    for wrong in [
        Value::List(vec![]),
        Value::Map(Default::default()),
        Value::Null,
        Value::str("CVE-2026-1"),
        good.clone(),
    ] {
        assert_eq!(
            cl::security_problems(&wrong),
            vec!["a security list is a JSON list of at least one fix (leave it out when there is none)"]
        );
    }
    let mut two_lines = fix("CVE-2026-1", "High", "two\nlines");
    if let Value::Map(pairs) = &mut two_lines {
        pairs[1].1 = Value::int(3);
    }
    let list = Value::List(vec![
        good,
        Value::str("CVE-2026-2"),
        Value::map(vec![("cve", Value::str("")), ("severity", Value::str("Spicy"))]),
        two_lines,
    ]);
    assert_eq!(
        cl::security_problems(&list),
        vec![
            "fix 2: must be an object with cve, severity and title",
            "fix 3: cve must be one line of text",
            "fix 3: severity must be one of Critical, High, Medium, Low",
            "fix 3: title must be one line of text",
            "fix 4: severity must be one line of text",
            "fix 4: title must be one line of text",
        ]
    );
}

#[test]
fn test_a_security_list_is_read_from_its_file_or_refused_as_a_whole() {
    let fixes = Value::List(vec![fix("CVE-2026-1", "High", "Use after free in V8")]);
    let tmp = Temp::new("notes");
    let path = tmp.join("security.json");
    for bom in [false, true] {
        // with or without a byte order mark
        let mut data = if bom { b"\xef\xbb\xbf".to_vec() } else { Vec::new() };
        data.extend(pyjson::dumps(&fixes, pyjson::Style::default()).into_bytes());
        fs::write(&path, data).unwrap();
        assert_eq!(cl::read_security(&path), Ok(Ok(fixes.as_list().unwrap().to_vec())));
    }
    let one = pyjson::dumps(
        &Value::List(vec![Value::map(vec![("cve", Value::str("CVE-2026-1"))])]),
        pyjson::Style::default(),
    );
    for (content, says) in [
        ("[".to_string(), "security.json is not JSON"),
        (
            "[]".to_string(),
            "security.json: a security list is a JSON list of at least one fix",
        ),
        (
            one,
            "security.json: fix 1: severity must be one line of text; fix 1: title must be",
        ),
    ] {
        fs::write(&path, content.as_bytes()).unwrap();
        let refused = cl::read_security(&path).unwrap().unwrap_err();
        assert!(refused.0.contains(says), "{}", refused.0);
    }
}

const SHORT: &str = "# Changelog

All notable changes, one line per change.
- a list in the opening is not a change

## [Unreleased]

### Added

- **Updates:** the browser looks for a new version by itself.
- **Portable:** a package that runs without installing,
  from any folder,
  also from a USB drive.

### Fixed

- **Tabs:** tab groups are kept.

## [0.1.1] - 2026-12-01

Built on Chromium 158.0.8127.30.

### Security

- **Updates:** the update manifest is signed.

[Unreleased]: https://example.org/compare
";

fn sections(pairs: &[(&str, &[&str])]) -> cl::Sections {
    pairs.iter().map(|(n, l)| (n.to_string(), strings(l))).collect()
}

#[test]
fn test_the_changes_by_version_and_section() {
    let (versions, problems) = cl::short_changelog(SHORT);
    assert_eq!(problems, vec![]);
    assert_eq!(
        versions.iter().map(|(n, _)| n.as_str()).collect::<Vec<_>>(),
        vec!["Unreleased", "0.1.1"]
    );
    assert_eq!(
        versions[0].1,
        sections(&[
            (
                "Added",
                &[
                    "**Updates:** the browser looks for a new version by itself.",
                    "**Portable:** a package that runs without installing, from any folder, also from a USB drive."
                ]
            ),
            ("Fixed", &["**Tabs:** tab groups are kept."])
        ])
    );
    assert_eq!(
        versions[1].1,
        sections(&[("Security", &["**Updates:** the update manifest is signed."])])
    );
    // a Windows checkout
    assert_eq!(cl::short_changelog(&SHORT.replace('\n', "\r\n")), (versions, vec![]));
}

#[test]
fn test_what_is_not_in_the_short_form_is_named_by_its_line() {
    let not_a_change = "not a change (`- text`, one line per change) and not a section heading";
    for (name, text, found) in [
        (
            "a paragraph",
            "## [Unreleased]\n\n### Added\n\n- a\n\nIt took a while.\n",
            vec![(7, not_a_change.to_string())],
        ),
        (
            "another section",
            "## [Unreleased]\n\n### Performance\n\n- faster\n",
            vec![(
                3,
                "`### Performance`: the sections are Added, Changed, Fixed, Removed, Security".to_string(),
            )],
        ),
        (
            "a section twice",
            "## [Unreleased]\n\n### Added\n\n- a\n\n### Fixed\n\n- b\n\n### Added\n\n- c\n",
            vec![(11, "`### Added` is there twice under one version".to_string())],
        ),
        (
            "a change under no section",
            "## [Unreleased]\n\n- a\n",
            vec![(
                3,
                "a change outside Added, Changed, Fixed, Removed, Security".to_string(),
            )],
        ),
        (
            "a list inside a change",
            "## [Unreleased]\n\n### Added\n\n- a\n  - b\n",
            vec![(6, not_a_change.to_string())],
        ),
        (
            "another bullet",
            "## [Unreleased]\n\n### Added\n\n* a\n",
            vec![(5, not_a_change.to_string())],
        ),
        (
            "a change without text",
            "## [Unreleased]\n\n### Added\n\n- \n",
            vec![(5, not_a_change.to_string())],
        ),
        (
            "a wrapped part after an empty line",
            "## [Unreleased]\n\n### Added\n\n- a\n\n  b\n",
            vec![(7, not_a_change.to_string())],
        ),
        (
            "a deeper heading",
            "## [Unreleased]\n\n### Added\n\n#### Tabs\n\n- a\n",
            vec![(5, not_a_change.to_string())],
        ),
        (
            "a version twice",
            "## [0.1.1] - 2026-12-01\n\n## [0.1.1] - 2026-12-02\n",
            vec![(3, "[0.1.1] is there twice".to_string())],
        ),
        (
            "a heading that names no version",
            "## Unreleased\n",
            vec![(
                1,
                "a version heading is `## [0.1.1] - YYYY-MM-DD` or `## [Unreleased]`".to_string(),
            )],
        ),
    ] {
        assert_eq!(cl::short_changelog(text).1, found, "{name}");
    }
}

#[test]
fn test_a_release_takes_its_own_section_or_what_waits() {
    assert_eq!(
        cl::release_changes(SHORT, Some("0.1.1")).unwrap(),
        (
            "0.1.1".to_string(),
            sections(&[("Security", &["**Updates:** the update manifest is signed."])])
        )
    );
    for version in [Some("0.1.2"), None] {
        let (name, changes) = cl::release_changes(SHORT, version).unwrap();
        assert_eq!(
            (
                name.as_str(),
                changes.iter().map(|(n, _)| n.as_str()).collect::<Vec<_>>()
            ),
            ("Unreleased", vec!["Added", "Fixed"])
        );
    }
}

#[test]
fn test_a_release_without_a_change_or_with_a_changelog_in_another_form_is_refused() {
    let long = format!("## [Unreleased]\n\n### Added\n\n- a\n{}", "\ntext\n".repeat(7));
    let mut last = String::new();
    for (text, version, says) in [
        (
            "## [Unreleased]\n\n### Added\n".to_string(),
            None,
            "the changelog lists no change under [Unreleased]",
        ),
        (
            "## [Unreleased]\n\n### Added\n\n- a\n\n## [0.1.2] - 2026-12-01\n".to_string(),
            Some("0.1.2"),
            "the changelog lists no change under [0.1.2]",
        ),
        (
            "## [0.1.1] - 2026-12-01\n\n### Added\n\n- a\n".to_string(),
            Some("0.1.2"),
            "the changelog has no [Unreleased] section",
        ),
        (
            long,
            None,
            "the changelog is not in its short form: line 7: not a change (`- text`, one line per change) and not a \
             section heading; line 9: ",
        ),
    ] {
        let refused = cl::release_changes(&text, version).unwrap_err();
        assert!(refused.0.contains(says), "{}", refused.0);
        last = refused.0;
    }
    assert!(last.ends_with("; and 2 more"));
}

/// Two repositories with commits, the release's and upstream's, and the notes of their changes.
struct Repos {
    tmp: Temp,
    repo: PathBuf,
    up: PathBuf,
    base: String,
    up_base: String,
}

fn commit(repo: &Path, subject: &str, body: &str, author: &str) -> String {
    let p = repo.join("f.txt");
    let before = fs::read_to_string(&p).unwrap_or_default();
    fs::write(&p, format!("{before}{subject}\n")).unwrap();
    git_as(repo, author, &["add", "-A"]);
    let message = if body.is_empty() {
        subject.to_string()
    } else {
        format!("{subject}\n\n{body}")
    };
    git_as(repo, author, &["commit", "-q", "-m", &message]);
    git_as(repo, author, &["rev-parse", "HEAD"])
}

impl Repos {
    fn new() -> Repos {
        let tmp = Temp::new("notes");
        let repo = tmp.join("thoron");
        let up = tmp.join("upstream");
        for r in [&repo, &up] {
            fs::create_dir_all(r).unwrap();
            git_as(r, "Dev", &["init", "-q"]);
        }
        let base = commit(&repo, "docs: start", "", "Dev");
        commit(&repo, "sec: refuse Google API keys", "Fixes #7", "Dev");
        commit(&repo, "fix: keep tab groups", "", "Dev");
        let up_base = commit(&up, "M158 start", "", "gz83");
        commit(&up, "Refresh patches", "", "gz83");
        commit(&up, "Fix FFmpeg on Linux", "", "Alex313031");
        commit(&up, "Fix FFmpeg on ARM", "", "Alex313031");
        Repos {
            tmp,
            repo,
            up,
            base,
            up_base,
        }
    }

    fn release(&self) -> cl::Release {
        cl::Release {
            version: "158.0.8127.3000".into(),
            chromium_old: "156.0.8078.80".into(),
            chromium_new: "158.0.8127.30".into(),
            repo: self.repo.clone(),
            since: self.base.clone(),
            upstream: Some(self.up.clone()),
            upstream_since: Some(self.up_base.clone()),
            series: Some([
                ("added".into(), strings(&["ks-x.patch"])),
                ("removed".into(), strings(&["GPC.patch"])),
                ("refreshed".into(), vec![]),
            ]),
            security: Some(vec![fix("CVE-2026-9", "High", "Use after free in V8")]),
            artifacts: Some(vec![format!("{}  thoron_AVX2_mini_installer.exe", "a".repeat(64))]),
            ..Default::default()
        }
    }

    fn notes(&self, change: impl FnOnce(&mut cl::Release)) -> String {
        let mut release = self.release();
        change(&mut release);
        cl::render(&release).unwrap()
    }
}

fn changes(pairs: &[(&str, &[&str])]) -> Option<cl::Sections> {
    Some(sections(pairs))
}

#[test]
fn test_sections_in_design_order() {
    let r = Repos::new();
    let text = r.notes(|_| {});
    let order = [
        "# Thoron 158.0.8127.3000",
        "## Chromium",
        "## Thoron changes",
        "## Upstream Thorium",
        "## Patches",
        "## Fixed issues",
        "## Downloads",
        "## Credits",
    ];
    let positions: Vec<usize> = order.iter().map(|h| text.find(h).unwrap()).collect();
    let mut sorted = positions.clone();
    sorted.sort();
    assert_eq!(positions, sorted);
}

#[test]
fn test_patches_that_were_not_compared_are_not_said_to_be_the_same() {
    let r = Repos::new();
    assert!(!r.notes(|n| n.series = None).contains("## Patches"));
}

#[test]
fn test_the_patches_changed_since_a_release_come_from_git() {
    let tmp = Temp::new("patches");
    let repo = tmp.join("repo");
    let folder = repo.join("source/overlay/other");
    let series = repo.join("source/overlay/patch_scripts/series");
    fs::create_dir_all(&folder).unwrap();
    fs::create_dir_all(&series).unwrap();
    let git = |args: &[&str]| git_as(&repo, "t", args);
    let write = |name: &str, text: &str| fs::write(folder.join(name), text).unwrap();
    git(&["init", "-q"]);
    for name in ["same", "changed", "gone", "waiting", "resting", "back"] {
        write(&format!("{name}.patch"), "one\n");
    }
    write("note.txt", "one\n");
    let first =
        "# the series\nother/same.patch\nv8: other/changed.patch\nother/gone.patch\n[sse2] other/resting.patch\n\
                 # other/back.patch\n";
    fs::write(series.join("series"), first).unwrap();
    git(&["add", "-A"]);
    git(&["commit", "-q", "-m", "first"]);
    git(&["tag", "v0.1.1"]);
    write("changed.patch", "two\n");
    write("waiting.patch", "two\n"); // in neither series
    write("note.txt", "two\n");
    write("new.patch", "one\n");
    fs::remove_file(folder.join("gone.patch")).unwrap();
    // resting.patch leaves the series and back.patch returns to it, both with their file as it was
    let second =
        "other/same.patch\nv8: other/changed.patch\n# other/resting.patch\nother/back.patch\nother/new.patch\n";
    fs::write(series.join("series"), second).unwrap();
    git(&["add", "-A"]);
    git(&["commit", "-q", "-m", "second"]);
    write("same.patch", "not committed\n");
    assert_eq!(
        cl::overlay_changes(&repo, "v0.1.1").unwrap(),
        [
            ("added".into(), strings(&["back.patch", "new.patch"])),
            ("removed".into(), strings(&["gone.patch", "resting.patch"])),
            ("refreshed".into(), strings(&["changed.patch"])),
        ]
    );
    assert!(cl::overlay_changes(&repo, "v0.0.9").is_err());
}

#[test]
fn test_content() {
    let r = Repos::new();
    let text = r.notes(|_| {});
    for part in [
        "Chromium 156.0.8078.80 to 158.0.8127.30",
        "CVE-2026-9",
        "refuse Google API keys",
        "#7",
        "ks-x.patch",
        "GPC.patch",
        "thoron_AVX2_mini_installer.exe",
    ] {
        assert!(text.contains(part), "{part}");
    }
    assert!(text.find("### Security").unwrap() < text.find("### Fixes").unwrap());
}

#[test]
fn test_upstream_commits_are_credited_by_author() {
    let r = Repos::new();
    let text = r.notes(|_| {});
    assert!(text.contains("Fix FFmpeg on Linux (Alex313031)"));
    assert!(text.contains("Refresh patches (gz83)"));
    assert!(text.contains("Alex313031 (2 commits)"));
}

#[test]
fn test_house_style_and_no_emails() {
    let r = Repos::new();
    let text = r.notes(|n| n.security = Some(vec![fix("CVE-1", "Low", "a \u{2014} b")]));
    assert!(!text.contains('\u{2014}'));
    assert!(!text.contains('\u{2013}'));
    assert!(!text.contains("@example.org"));
}

fn source(banner: Option<&str>) -> cl::Source {
    cl::Source {
        tag: "v0.1.2".into(),
        commit: "0".repeat(40),
        chromium_tag: "158.0.8127.30".into(),
        licences: "thoron-158.0.8127.3000-licenses.zip".into(),
        banner: banner.map(String::from),
    }
}

#[test]
fn test_the_release_banner_opens_the_notes_when_the_release_names_it() {
    let r = Repos::new();
    let url =
        "https://raw.githubusercontent.com/example/thoron/v0.1.2/branding/thoron/social/thoron-release-banner.png";
    let text = r.notes(|n| {
        n.thoron_version = Some("0.1.2".into());
        n.source = Some(source(Some(url)));
    });
    assert!(text.starts_with(&format!("![Thoron]({url})\n\n# Thoron 0.1.2\n\n")));
    assert!(!r.notes(|n| n.thoron_version = Some("0.1.2".into())).starts_with("!["));
}

#[test]
fn test_thorons_changes_come_from_the_short_changelog_when_it_is_given() {
    let r = Repos::new();
    let text = r.notes(|n| {
        n.changes = Some(cl::release_changes(SHORT, None).unwrap().1);
        n.thoron_version = Some("0.1.2".into());
    });
    assert!(text.starts_with(
        "# Thoron 0.1.2\n\nThoron 0.1.2 (build 158.0.8127.3000) is based on Chromium 158.0.8127.30 and the Thorium \
         patch series.\n"
    ));
    assert!(text.contains(
        "## Thoron changes\n\n### Added\n\n- **Updates:** the browser looks for a new version by itself.\n- \
         **Portable:** a package that runs without installing, from any folder, also from a USB drive.\n\n### \
         Fixed\n\n- **Tabs:** tab groups are kept.\n\n## Upstream Thorium"
    ));
    assert!(!text.contains("refuse Google API keys")); // the commits are not listed beside it
    assert!(text.contains("## Fixed issues\n\n#7")); // and still say which issues were fixed
    assert!(text.contains("Fix FFmpeg on Linux (Alex313031)"));
    let ordered = r.notes(|n| {
        n.changes = changes(&[
            ("Security", &["s"]),
            ("Removed", &["r"]),
            ("Added", &["a"]),
            ("Changed", &[]),
        ])
    });
    assert!(ordered.contains("### Added\n\n- a\n\n### Removed\n\n- r\n\n### Security\n\n- s\n"));
    assert!(!ordered.contains("### Changed"));
    assert!(r
        .notes(|n| n.changes = changes(&[]))
        .contains("## Thoron changes\n\nNo changes of our own."));
}

#[test]
fn test_changes_for_those_who_build_thoron_are_folded_not_dropped() {
    let r = Repos::new();
    let text = r.notes(|n| {
        n.changes = changes(&[
            (
                "Added",
                &[
                    "**Import:** extensions arrive off.",
                    "**QA tools:** a new check.",
                    "**Docs:** a guide.",
                ],
            ),
            (
                "Fixed",
                &["**Release:** the notes are signed.", "**Updates:** a clear line."],
            ),
        ])
    });
    let (shown, folded) = text.split_once("<details>").unwrap();
    assert!(shown.contains("- **Import:** extensions arrive off."));
    assert!(shown.contains("- **Updates:** a clear line."));
    assert!(!shown.contains("QA tools"));
    assert!(folded
        .contains("<summary>Behind the scenes: 3 changes to how Thoron is built, checked and documented</summary>"));
    assert!(folded.contains(
        "**Added**\n\n- **QA tools:** a new check.\n- **Docs:** a guide.\n\n**Fixed**\n\n- **Release:** the notes are \
         signed.\n\n</details>"
    ));
    assert!(!r
        .notes(|n| n.changes = changes(&[("Added", &["**Import:** extensions arrive off."])]))
        .contains("<details>"));
}

#[test]
fn test_security_is_never_folded_and_one_change_is_one() {
    let r = Repos::new();
    let text = r.notes(|n| {
        n.changes = changes(&[
            ("Security", &["**Repository:** a leaked upstream key is removed."]),
            ("Added", &["**docs:** a guide."]),
        ])
    });
    let (shown, folded) = text.split_once("<details>").unwrap();
    assert!(shown.contains("### Security\n\n- **Repository:** a leaked upstream key is removed."));
    assert!(folded
        .contains("<summary>Behind the scenes: 1 change to how Thoron is built, checked and documented</summary>"));
    assert!(folded.contains("- **docs:** a guide.")); // the label's case does not matter
}

#[test]
fn test_every_label_of_the_changelog_that_names_tooling_is_folded() {
    // a new label for the people who build Thoron ("Checks", "Test tools") must be added to BEHIND_THE_SCENES, or it
    // lands on the first screen of the notes
    let tooling =
        Regex::new(r"(?i)\b(qa|docs?|release|releases|build|builds|checks?|tests?|tools?|legal|repository|guides?)\b")
            .unwrap();
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../CHANGELOG.md");
    let text = crate::py::read_text(&path, false).unwrap();
    // what waits under [Unreleased], or right after a release, the newest release's section
    let newest = Regex::new(r"(?m)^## \[(\d[^\]]*)\]").unwrap();
    let version = newest.captures(&text).map(|c| c[1].to_string());
    let (_, changes) = cl::release_changes(&text, None)
        .or_else(|_| cl::release_changes(&text, version.as_deref()))
        .unwrap();
    let mut labels: Vec<String> = changes
        .iter()
        .flat_map(|(_, lines)| lines.iter().map(|l| cl::label_of(l)))
        .collect();
    labels.sort();
    labels.dedup();
    let behind: Vec<String> = cl::BEHIND_THE_SCENES.iter().map(|b| b.to_lowercase()).collect();
    let missed: Vec<&String> = labels
        .iter()
        .filter(|l| tooling.is_match(l) && !behind.contains(&l.to_lowercase()))
        .collect();
    assert_eq!(missed, Vec::<&String>::new());
}

#[test]
fn test_a_label_with_many_lines_is_folded_into_a_block_of_its_own() {
    let r = Repos::new();
    let many: Vec<String> = (1..=10).map(|i| format!("**Ad blocking:** change {i}.")).collect();
    let mut added = vec!["**Import:** one.".to_string()];
    added.extend(many.iter().cloned());
    added.push("**Mail:** two.".into());
    let text = r.notes(|n| n.changes = Some(vec![("Added".into(), added)]));
    assert!(text.contains(
        "### Added\n\n- **Import:** one.\n\n<details>\n<summary>Ad blocking (10 changes)</summary>\n\n- **Ad blocking:** \
         change 1."
    ));
    assert!(text.contains("- **Ad blocking:** change 10.\n\n</details>\n\n- **Mail:** two."));
    let few = r.notes(|n| n.changes = Some(vec![("Added".into(), many[..8].to_vec())]));
    assert!(!few.contains("<details>"));
}

#[test]
fn test_the_source_and_the_licences_are_named_when_given() {
    let r = Repos::new();
    assert!(!r.notes(|_| {}).contains("## Source and licences"));
    let text = r.notes(|n| {
        n.source = Some(cl::Source {
            commit: "0123456789abcdef0123456789abcdef01234567".into(),
            ..source(None)
        })
    });
    assert!(text.contains(
        "## Source and licences\n\nThe source of this release is the tag `v0.1.2` of this repository (commit \
         `0123456789abcdef0123456789abcdef01234567`), applied to Chromium at its tag `158.0.8127.30`. Parts of Thoron \
         are under the GNU General Public License version 3; `NOTICE` says which. Its text and the other licence \
         texts are in `thoron-158.0.8127.3000-licenses.zip`, and in the browser at `chrome://credits`.\n\n## Credits"
    ));
    assert!(text.find("## Downloads").unwrap() < text.find("## Source and licences").unwrap());
}

fn cli_args(r: &Repos, out: &Path) -> Vec<String> {
    strings(&[
        "--version",
        "158.0.8127.3000",
        "--chromium-old",
        "156.0.8078.80",
        "--chromium-new",
        "158.0.8127.30",
        "--repo",
        &arg(&r.repo),
        "--since",
        &r.base,
        "--out",
        &arg(out),
    ])
}

fn main_of(args: &[String]) -> (i32, String, String) {
    let refs: Vec<&str> = args.iter().map(String::as_str).collect();
    run(cl::main, &refs)
}

#[test]
fn test_cli_takes_the_changes_from_the_changelog() {
    let r = Repos::new();
    let changelog = r.tmp.join("CHANGELOG.md");
    fs::write(&changelog, SHORT).unwrap();
    let out = r.tmp.join("NOTES.md");
    let mut args = cli_args(&r, &out);
    args.extend(strings(&["--changelog", &arg(&changelog)]));
    let mut with_version = args.clone();
    with_version.extend(strings(&["--thoron-version", "0.1.1"]));
    assert_eq!(main_of(&with_version).0, 0);
    let text = fs::read_to_string(&out).unwrap();
    assert!(text.contains("# Thoron 0.1.1\n"));
    assert!(text.contains("### Security\n\n- **Updates:** the update manifest is signed.\n"));
    assert!(!text.contains("tab groups are kept"));
    fs::write(&changelog, SHORT.replace("### Fixed", "### Fixes")).unwrap();
    fs::remove_file(&out).unwrap();
    let (code, _, said) = main_of(&args);
    assert_eq!(code, 2);
    assert!(
        said.contains("changelog: the changelog is not in its short form: line 15: `### Fixes`"),
        "{said}"
    );
    assert!(!out.exists());
}

#[test]
fn test_cli_writes_the_notes() {
    let r = Repos::new();
    let sec = r.tmp.join("security.json");
    fs::write(
        &sec,
        pyjson::dumps(
            &Value::List(vec![fix("CVE-2026-9", "High", "x")]),
            pyjson::Style::default(),
        ),
    )
    .unwrap();
    let out = r.tmp.join("NOTES.md");
    let mut args = cli_args(&r, &out);
    args.extend(strings(&["--security", &arg(&sec)]));
    assert_eq!(main_of(&args).0, 0);
    assert!(fs::read_to_string(&out).unwrap().contains("CVE-2026-9"));
}

#[test]
fn test_cli_refuses_a_security_list_that_is_none() {
    let r = Repos::new();
    let sec = r.tmp.join("security.json");
    let fixes = Value::List(vec![Value::map(vec![
        ("cve", Value::str("CVE-2026-9")),
        ("severity", Value::str("High")),
    ])]);
    fs::write(&sec, pyjson::dumps(&fixes, pyjson::Style::default())).unwrap();
    let out = r.tmp.join("NOTES.md");
    let mut args = cli_args(&r, &out);
    args.extend(strings(&["--security", &arg(&sec)]));
    let (code, _, said) = main_of(&args);
    assert_eq!(code, 2);
    assert!(said.contains("changelog: security.json: fix 1: title must be one line of text"));
    assert!(!out.exists());
}

#[test]
fn test_a_sums_line_without_a_file_name_is_refused_as_python_did() {
    // `l.split(None, 1)` of a hash followed only by white space gives one part: Python could not unpack it
    let r = Repos::new();
    for line in [format!("{}   ", "a".repeat(64)), "justoneword".to_string()] {
        let mut release = r.release();
        release.artifacts = Some(vec![line.clone()]);
        let refused = cl::render(&release).unwrap_err();
        assert_eq!(
            refused.to_string(),
            "not enough values to unpack (expected 2, got 1)",
            "{line:?}"
        );
    }
}

#[test]
fn test_notes_that_cannot_be_written_end_as_python_did() {
    // write_text() was outside the try: the traceback's last line names the OSError's own class
    let r = Repos::new();
    let base = r.release();
    let out = r.repo.join("no").join("NOTES.md");
    let argv: Vec<String> = [
        "--version",
        &base.version,
        "--chromium-old",
        &base.chromium_old,
        "--chromium-new",
        &base.chromium_new,
        "--repo",
        &r.repo.to_string_lossy(),
        "--since",
        &base.since,
        "--out",
        &out.to_string_lossy(),
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    let (mut stdout, mut stderr) = (Vec::new(), Vec::new());
    assert_eq!(cl::main(&argv, &mut stdout, &mut stderr), 1);
    let shown = crate::py::repr(&crate::py::path_str(&out));
    assert_eq!(
        String::from_utf8(stderr).unwrap(),
        format!("FileNotFoundError: [Errno 2] No such file or directory: {shown}\n")
    );
}

#[test]
fn test_perf_report_is_linked_and_summarised_in_notes() {
    let r = Repos::new();
    let perf_dir = r.repo.join("docs").join("perf");
    fs::create_dir_all(&perf_dir).unwrap();
    let report = perf_dir.join("2026-12-11-0.1.1-to-0.1.2.md");
    fs::write(
        &report,
        "# Thoron 0.1.2 against Thoron 0.1.1 (ROADMAP Q.9), 2026-12-11\n\n\
         ## Summary\n\n\
         - Faster or lower: Start-up (1 profile) (-10.9%, -35.0 ms).\n\
         - Release performance gate (Q.3): no regression.\n\n\
         ## Offline measures\n",
    )
    .unwrap();

    let parsed = cl::read_perf_report(
        &r.repo,
        &report,
        Some(crate::release::perf_report_url(
            "KuchiSofts/thoron",
            "v0.1.2",
            "docs/perf/2026-12-11-0.1.1-to-0.1.2.md",
        )),
    )
    .unwrap();
    assert_eq!(parsed.path, "docs/perf/2026-12-11-0.1.1-to-0.1.2.md");
    assert_eq!(parsed.summary.len(), 2);

    let mut release = r.release();
    release.perf_report = Some(parsed);
    let notes = cl::render(&release).unwrap();
    assert!(notes.contains("## Performance\n"));
    assert!(notes.contains(
        "[`docs/perf/2026-12-11-0.1.1-to-0.1.2.md`](https://github.com/KuchiSofts/thoron/blob/v0.1.2/docs/perf/2026-12-11-0.1.1-to-0.1.2.md)"
    ));
    assert!(notes.contains("- Faster or lower: Start-up (1 profile) (-10.9%, -35.0 ms)."));
    assert!(notes.find("## Performance").unwrap() < notes.find("## Downloads").unwrap());

    // CLI wiring with --perf-report relative to --repo
    let out = r.tmp.join("NOTES.md");
    let mut args = cli_args(&r, &out);
    args.extend(strings(&["--perf-report", "docs/perf/2026-12-11-0.1.1-to-0.1.2.md"]));
    let (code, _, err) = main_of(&args);
    assert_eq!(code, 0, "stderr: {err}");
    let cli_notes = fs::read_to_string(&out).unwrap();
    assert!(cli_notes.contains("[`docs/perf/2026-12-11-0.1.1-to-0.1.2.md`](docs/perf/2026-12-11-0.1.1-to-0.1.2.md)"));
}

#[test]
fn test_perf_report_refuses_outside_docs_perf_empty_and_non_markdown() {
    let r = Repos::new();
    let perf_dir = r.repo.join("docs").join("perf");
    fs::create_dir_all(&perf_dir).unwrap();

    let outside = r.tmp.join("outside.md");
    fs::write(&outside, "# Outside\n").unwrap();
    let err = cl::read_perf_report(&r.repo, &outside, None).unwrap_err();
    assert!(err.0.contains("must live inside docs/perf/"));

    let empty = perf_dir.join("empty.md");
    fs::write(&empty, "  \n").unwrap();
    let err = cl::read_perf_report(&r.repo, &empty, None).unwrap_err();
    assert!(err.0.contains("is empty"));

    let json = perf_dir.join("raw.json");
    fs::write(&json, "{}\n").unwrap();
    let err = cl::read_perf_report(&r.repo, &json, None).unwrap_err();
    assert!(err.0.contains("must be a .md file"));
}
