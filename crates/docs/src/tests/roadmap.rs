// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The tests of `thoron-docs roadmap`.

use super::Temp;
use crate::roadmap::*;

const ROADMAP: &str = "# Roadmap
**Last updated:** 2026-11-07

## P0 - Foundation
- [x] **P0.1** Set up the repo - *Role:* Owner \u{b7} *Depends:* - \u{b7} *Done when:* done \u{b7} \u{2705} 2026-11-07
- [ ] **P0.2** Write the docs - *Role:* Docs \u{b7} *Depends:* P0.1 \u{b7} *Done when:* written \u{b7} \u{1f504}

## P1 - Build environment
- [ ] **P1.1** Toolchain - *Role:* Release \u{b7} *Depends:* P0 \u{b7} *Done when:* builds
- [ ] **P1.2** Blocked thing - *Role:* Release \u{b7} *Depends:* P1.1 \u{b7} *Done when:* x \u{b7} \u{26d4} waiting

### Security (S)
- [x] **S.1** Audit - *Role:* Security \u{b7} *Depends:* - \u{b7} *Done when:* y \u{b7} \u{2705} 2026-11-07
";

#[test]
fn test_github_slug_matches_github_rules() {
    assert_eq!(github_slug("P0 - Foundation"), "p0---foundation");
    assert_eq!(github_slug("P3 - Updater v1 + Import"), "p3---updater-v1--import");
    assert_eq!(github_slug("Quality & performance (Q)"), "quality--performance-q");
    assert_eq!(
        github_slug("16. Owner decisions log (2026-11-07)"),
        "16-owner-decisions-log-2026-11-07"
    );
}

#[test]
fn test_parse_sections_tasks_and_states() {
    let sections = parse_roadmap(ROADMAP);
    let titles: Vec<&str> = sections.iter().map(|s| s.title.as_str()).collect();
    assert_eq!(titles, ["P0 - Foundation", "P1 - Build environment", "Security (S)"]);
    let p0: Vec<(&str, &str, &str)> = sections[0]
        .tasks
        .iter()
        .map(|t| (t.id.as_str(), t.title.as_str(), t.state.as_str()))
        .collect();
    assert_eq!(
        p0,
        [
            ("P0.1", "Set up the repo", "done"),
            ("P0.2", "Write the docs", "in progress")
        ]
    );
    assert_eq!(sections[1].tasks[1].state.as_str(), "blocked");
}

#[test]
fn test_render_has_overall_and_per_section_progress() {
    let block = render(&parse_roadmap(ROADMAP), "2026-11-07");
    assert!(block.starts_with("### 40% complete\n"));
    assert!(block.contains("**2 of 5** tasks done"));
    assert!(block.contains("**P0** [Foundation](ROADMAP.md#p0---foundation)"));
    assert!(block.contains("| 1 / 2 |"));
    assert!(block.contains("- \u{1f504} **P0.2** Write the docs")); // under way, and in the folded list
    let (summary, all) = block.split_once("#### Every task").unwrap();
    assert!(summary.split_once("#### Up next").unwrap().1.contains("P1.1"));
    assert!(!summary.contains("P1.2"));
    assert!(all.contains("P1.2"));
}

#[test]
fn blocked_tasks_alone_do_not_create_an_up_next_list() {
    let mut sections = parse_roadmap(ROADMAP);
    sections[1].tasks[0].state = State::Blocked;
    let block = render(&sections, "2026-11-07");
    assert!(!block.contains("#### Up next"));
    assert!(block.contains("**2 of 5** tasks done"));
    assert!(block.contains("**P1.1** Toolchain"));
}

#[test]
fn test_update_readme_is_idempotent_and_detects_staleness() {
    let readme = "# Title\n<!-- roadmap:start -->\nold\n<!-- roadmap:end -->\nfooter\n";
    let once = update_readme(readme, "NEW BLOCK\n", None).unwrap();
    assert_eq!(update_readme(&once, "NEW BLOCK\n", None).unwrap(), once);
    assert!(once.starts_with("# Title\n") && once.ends_with("footer\n"));
    assert!(is_stale(readme, "NEW BLOCK\n", None).unwrap());
    assert!(!is_stale(&once, "NEW BLOCK\n", None).unwrap());
}

#[test]
fn test_update_readme_requires_markers() {
    assert!(update_readme("no markers", "x", None).is_err());
}

#[test]
fn test_badge_region_updated_when_present() {
    let sections = parse_roadmap(ROADMAP);
    let readme = [
        "<!-- progress-badge:start -->",
        "old",
        "<!-- progress-badge:end -->",
        "<!-- roadmap:start -->",
        "<!-- roadmap:end -->",
        "",
    ]
    .join("\n");
    let (block, badge) = (render(&sections, "2026-11-07"), render_badge(&sections));
    let out = update_readme(&readme, &block, Some(&badge)).unwrap();
    assert!(out.contains("roadmap-40%25"));
    assert!(!out.contains("old"));
    assert!(!is_stale(&out, &block, Some(&badge)).unwrap());
}

// RustTrackTests

#[test]
fn test_tasks_of_the_rust_track_are_counted() {
    let text =
        "### Rust tools (R)\n\n- [x] **R.1** Workspace - *Role:* Release \u{b7} *Depends:* - \u{b7} *Done when:* \
                builds \u{b7} \u{2705} 2026-12-02\n- [ ] **R.2** User tools - *Role:* Release \u{b7} *Depends:* R.1 \
                \u{b7} *Done when:* ported\n";
    let sections = parse_roadmap(text);
    let ids: Vec<&str> = sections[0].tasks.iter().map(|t| t.id.as_str()).collect();
    assert_eq!(ids, ["R.1", "R.2"]);
    let states: Vec<&str> = sections[0].tasks.iter().map(|t| t.state.as_str()).collect();
    assert_eq!(states, ["done", "todo"]);
}

// --- what the Rust program does itself -----------------------------------------------------

/// The whole section for ROADMAP above.
const RENDERED: &str = "### 40% complete

`\u{2588}\u{2588}\u{2588}\u{2588}\u{2588}\u{2588}\u{2588}\u{2588}\u{2591}\u{2591}\u{2591}\u{2591}\u{2591}\u{2591}\u{2591}\u{2591}\u{2591}\u{2591}\u{2591}\u{2591}` **2 of 5** tasks done \u{b7} 1 in progress \u{b7} updated 2026-11-07

#### Phases

| | Area | Progress | Done |
|:-:|---|---|--:|
| \u{1f504} | **P0** [Foundation](ROADMAP.md#p0---foundation) | `\u{2588}\u{2588}\u{2588}\u{2588}\u{2588}\u{2588}\u{2588}\u{2588}\u{2588}\u{2588}\u{2591}\u{2591}\u{2591}\u{2591}\u{2591}\u{2591}\u{2591}\u{2591}\u{2591}\u{2591}` 50% | 1 / 2 |
| \u{26d4} | **P1** [Build environment](ROADMAP.md#p1---build-environment) | `\u{2591}\u{2591}\u{2591}\u{2591}\u{2591}\u{2591}\u{2591}\u{2591}\u{2591}\u{2591}\u{2591}\u{2591}\u{2591}\u{2591}\u{2591}\u{2591}\u{2591}\u{2591}\u{2591}\u{2591}` 0% | 0 / 2 |

#### Tracks

| | Area | Progress | Done |
|:-:|---|---|--:|
| \u{2705} | **S** [Security](ROADMAP.md#security-s) | `\u{2588}\u{2588}\u{2588}\u{2588}\u{2588}\u{2588}\u{2588}\u{2588}\u{2588}\u{2588}\u{2588}\u{2588}\u{2588}\u{2588}\u{2588}\u{2588}\u{2588}\u{2588}\u{2588}\u{2588}` 100% | 1 / 1 |

#### Now

- \u{1f504} **P0.2** Write the docs

#### Up next

- \u{2b1c} **P1.1** Toolchain

#### Every task

Generated from [ROADMAP.md](ROADMAP.md), where each task has its owner, its condition of done and its record.

<details>
<summary>\u{1f504} <b>P0 \u{b7} Foundation</b> \u{b7} 1 / 2</summary>

- \u{2705} **P0.1** Set up the repo
- \u{1f504} **P0.2** Write the docs

</details>
<details>
<summary>\u{26d4} <b>P1 \u{b7} Build environment</b> \u{b7} 0 / 2</summary>

- \u{2b1c} **P1.1** Toolchain
- \u{26d4} **P1.2** Blocked thing

</details>
<details>
<summary>\u{2705} <b>S \u{b7} Security</b> \u{b7} 1 / 1</summary>

- \u{2705} **S.1** Audit

</details>
";

#[test]
fn the_section_is_rendered_byte_for_byte() {
    assert_eq!(render(&parse_roadmap(ROADMAP), "2026-11-07"), RENDERED);
    assert_eq!(
        render_badge(&parse_roadmap(ROADMAP)),
        "[![Roadmap progress](https://img.shields.io/badge/roadmap-40%25-7B2FF7?style=flat-square)](#roadmap)\n"
    );
}

#[test]
fn short_titles_stop_at_the_first_sentence_and_a_long_one_at_its_colon() {
    assert_eq!(short_title("Ship it. Then more"), "Ship it");
    let long = format!("Keep sign-ins: {}", "x".repeat(100));
    assert_eq!(short_title(&long), "Keep sign-ins");
    assert_eq!(
        short_title("Packaging: installer and zip"),
        "Packaging: installer and zip"
    );
    assert_eq!(
        code_and_name("Quality & performance (Q)"),
        ("Q".to_string(), "Quality & performance".to_string())
    );
}

#[test]
fn ties_round_to_even_as_python_rounds() {
    // 1 of 8 is 12.5%, which Python rounds to 12; 20 * 1 / 8 = 2.5 cells round to 2
    let text = format!(
        "## P0 - x\n{}",
        (1..=8)
            .map(|i| format!("- [{}] **P0.{i}** t\n", if i == 1 { 'x' } else { ' ' }))
            .collect::<String>()
    );
    let block = render(&parse_roadmap(&text), "unknown");
    assert!(block.starts_with("### 12% complete"), "{block}");
    assert!(block.contains("`\u{2588}\u{2588}\u{2591}"), "{block}");
}

#[test]
fn the_readme_is_written_with_unix_line_ends_and_only_when_it_changes() {
    let t = Temp::new();
    t.write("ROADMAP.md", ROADMAP);
    let readme = t.root().join("README.md");
    std::fs::write(
        &readme,
        "# T\r\n<!-- roadmap:start -->\r\nold\r\n<!-- roadmap:end -->\r\n",
    )
    .unwrap();
    assert_eq!(
        run(t.root(), true).unwrap(),
        ("README roadmap section is out of date".to_string(), 1)
    );
    assert_eq!(
        run(t.root(), false).unwrap(),
        ("README.md roadmap section updated".to_string(), 0)
    );
    let written = std::fs::read_to_string(&readme).unwrap();
    assert_eq!(
        written,
        format!("# T\n<!-- roadmap:start -->\n{RENDERED}<!-- roadmap:end -->\n")
    );
    assert_eq!(
        run(t.root(), false).unwrap(),
        ("README.md roadmap section already current".to_string(), 0)
    );
    assert_eq!(
        run(t.root(), true).unwrap(),
        ("README roadmap section is current".to_string(), 0)
    );
    assert!(!t.root().join("README.md.tmp").exists());
}
