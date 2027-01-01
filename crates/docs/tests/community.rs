// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! Check the links people follow before they post on GitHub (D.5, D.12). No network requests.

const SUPPORT: &str = include_str!("../../../SUPPORT.md");
const CHOOSER: &str = include_str!("../../../.github/ISSUE_TEMPLATE/config.yml");
const BUG: &str = include_str!("../../../.github/ISSUE_TEMPLATE/bug-report.yml");
const ARM: &str = include_str!("../../../.github/ISSUE_TEMPLATE/arm-beta-report.yml");
const QUESTIONS: &str = include_str!("../../../.github/DISCUSSION_TEMPLATE/q-a.yml");
const IDEAS: &str = include_str!("../../../.github/DISCUSSION_TEMPLATE/ideas.yml");
const PULL_REQUEST: &str = include_str!("../../../.github/pull_request_template.md");

#[test]
fn public_forms_cover_the_windows_product_targets() {
    for (name, text) in [("bug", BUG), ("question", QUESTIONS), ("idea", IDEAS), ("ARM64", ARM)] {
        assert!(text.contains("Windows 11"), "{name} omits Windows 11");
        assert!(text.contains("ARM64"), "{name} omits ARM64");
        if name != "ARM64" {
            assert!(text.contains("x64"), "{name} omits x64");
        }
        for target in ["Linux", "Ubuntu", ".deb", ".tar.xz"] {
            assert!(!text.contains(target), "{name} still offers {target}");
        }
    }
}

#[test]
fn every_public_form_points_to_private_reporting() {
    let private = "https://github.com/KuchiSofts/thoron/security/advisories/new";
    for (name, text) in [
        ("support", SUPPORT),
        ("issue chooser", CHOOSER),
        ("bug report", BUG),
        ("ARM64 report", ARM),
        ("question", QUESTIONS),
        ("idea", IDEAS),
        ("pull request", PULL_REQUEST),
    ] {
        assert!(text.contains(private), "{name} needs a private reporting link");
    }
}

#[test]
fn support_and_the_issue_chooser_link_to_the_same_discussion_forms() {
    for category in ["q-a", "ideas"] {
        let url = format!("https://github.com/KuchiSofts/thoron/discussions/new?category={category}");
        let destination = format!("url: {url}");
        assert!(CHOOSER.lines().any(|line| line.trim() == destination));
        assert!(SUPPORT.contains(&format!("]({url})")));
    }
}

#[test]
fn support_links_to_both_issue_forms() {
    for form in ["bug-report.yml", "arm-beta-report.yml"] {
        let link = format!("](https://github.com/KuchiSofts/thoron/issues/new?template={form})");
        assert!(SUPPORT.contains(&link), "missing link to {form}");
    }
}

#[test]
fn both_discussion_forms_link_to_the_bug_report() {
    let bug_link = "](https://github.com/KuchiSofts/thoron/issues/new?template=bug-report.yml)";
    assert!(QUESTIONS.contains(bug_link));
    assert!(IDEAS.contains(bug_link));
}

fn version_prompt(form: &str) -> &str {
    let (_, fields) = form.split_once("id: version").expect("missing version field");
    fields.split("  - type:").next().unwrap()
}

#[test]
fn a_startup_failure_can_be_reported_without_a_version() {
    assert!(version_prompt(BUG).contains("Unknown"));
}

#[test]
fn version_prompts_do_not_suggest_an_old_build() {
    let build = regex::Regex::new(r"\b\d+\.\d+\.\d+\b").unwrap();
    for (name, form) in [("bug report", BUG), ("question", QUESTIONS)] {
        assert!(!build.is_match(version_prompt(form)), "{name} quotes a fixed version");
    }
}
