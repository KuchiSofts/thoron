// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The README's roadmap and progress section, generated from ROADMAP.md, the single source of truth.
//!
//! Only the text between `<!-- roadmap:start -->` and `<!-- roadmap:end -->` in README.md is rewritten (and the
//! badge between `<!-- progress-badge:start -->` and `<!-- progress-badge:end -->`). `thoron-docs check` fails
//! when that section is out of date, so every change keeps it current.

use std::fs;
use std::io;
use std::path::Path;
use std::sync::OnceLock;

use regex::Regex;
use thoron_common::paths::display;
use thoron_common::python::{
    is_decode_error, is_word, open_error, os_error, read_text, rstrip, splitlines, strip, SPACE,
};

pub const START: &str = "<!-- roadmap:start -->";
pub const END: &str = "<!-- roadmap:end -->";
pub const BADGE_START: &str = "<!-- progress-badge:start -->";
pub const BADGE_END: &str = "<!-- progress-badge:end -->";
const BAR_WIDTH: u64 = 20;
const NEXT_COUNT: usize = 6;

fn heading_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| Regex::new(&format!(r"^(#{{2,3}})[{SPACE}]+(.+?)[{SPACE}]*$")).expect("a valid pattern"))
}

fn task_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| {
        Regex::new(&format!(
            r"^[{SPACE}]*- \[([ xX])\] \*\*((?:P\d+b?|S|Q|D|L|B|R)\.\d+)\*\*[{SPACE}]+(.*)$"
        ))
        .expect("a valid pattern")
    })
}

fn last_updated_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| {
        Regex::new(&format!(r"Last updated:?\**[{SPACE}]*(\d{{4}}-\d{{2}}-\d{{2}})")).expect("a valid pattern")
    })
}

/// Where a task stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    Done,
    Blocked,
    InProgress,
    Todo,
}

impl State {
    pub fn as_str(self) -> &'static str {
        match self {
            State::Done => "done",
            State::Blocked => "blocked",
            State::InProgress => "in progress",
            State::Todo => "todo",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Task {
    pub id: String,
    pub title: String,
    pub state: State,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Section {
    pub title: String,
    pub slug: String,
    pub tasks: Vec<Task>,
}

/// GitHub's heading anchor: lower case, punctuation dropped (letters, digits, `_` and `-` stay), spaces as `-`.
pub fn github_slug(heading: &str) -> String {
    let lowered = strip(heading).to_lowercase();
    lowered
        .chars()
        .filter(|&c| is_word(c) || c == '-' || c == ' ')
        .collect::<String>()
        .replace(' ', "-")
}

/// The sections of ROADMAP.md that have tasks, with their tasks.
pub fn parse_roadmap(text: &str) -> Vec<Section> {
    let mut sections: Vec<Section> = Vec::new();
    for line in splitlines(text) {
        if let Some(heading) = heading_re().captures(line) {
            let title = heading[2].to_string();
            sections.push(Section {
                slug: github_slug(&title),
                title,
                tasks: Vec::new(),
            });
            continue;
        }
        let (Some(task), Some(current)) = (task_re().captures(line), sections.last_mut()) else {
            continue;
        };
        let rest = &task[3];
        let state = if task[1].to_lowercase() == "x" {
            State::Done
        } else if rest.contains('\u{26d4}') {
            State::Blocked
        } else if rstrip(rest).ends_with('\u{1f504}') {
            State::InProgress
        } else {
            State::Todo
        };
        let title = strip(rest.split(" - *Role:*").next().unwrap_or_default()).to_string();
        current.tasks.push(Task {
            id: task[2].to_string(),
            title,
            state,
        });
    }
    sections.retain(|s| !s.tasks.is_empty());
    sections
}

/// Python's `round(numerator / denominator)`: to the nearest, ties to even.
fn round_ratio(numerator: u64, denominator: u64) -> u64 {
    (numerator as f64 / denominator as f64).round_ties_even() as u64
}

fn bar(done: u64, total: u64) -> String {
    let filled = if total > 0 {
        round_ratio(BAR_WIDTH * done, total)
    } else {
        0
    };
    "\u{2588}".repeat(filled as usize) + &"\u{2591}".repeat((BAR_WIDTH - filled) as usize)
}

fn done_count(tasks: &[Task]) -> u64 {
    tasks.iter().filter(|t| t.state == State::Done).count() as u64
}

/// The icon of a task, as ROADMAP.md's legend has it.
fn icon(state: State) -> &'static str {
    match state {
        State::Done => "\u{2705}",
        State::InProgress => "\u{1f504}",
        State::Blocked => "\u{26d4}",
        State::Todo => "\u{2b1c}",
    }
}

/// The icon of an area: done, blocked somewhere, under way, or not started.
fn area_icon(tasks: &[Task]) -> &'static str {
    let done = done_count(tasks);
    if done == tasks.len() as u64 {
        icon(State::Done)
    } else if tasks.iter().any(|t| t.state == State::Blocked) {
        icon(State::Blocked)
    } else if done > 0 || tasks.iter().any(|t| t.state == State::InProgress) {
        icon(State::InProgress)
    } else {
        icon(State::Todo)
    }
}

/// An area's short code and name: "P0 - Foundation" is P0 and Foundation, "Security (S)" is S and Security.
pub fn code_and_name(title: &str) -> (String, String) {
    if let Some((code, name)) = title.split_once(" - ") {
        return (code.to_string(), name.to_string());
    }
    if let (Some(open), true) = (title.rfind(" ("), title.ends_with(')')) {
        return (title[open + 2..title.len() - 1].to_string(), title[..open].to_string());
    }
    (String::new(), title.to_string())
}

/// A task's title up to its first full stop, for the short lists (the folded lists keep the whole title).
/// A long first sentence is cut where its explanation starts, after a colon.
pub fn short_title(title: &str) -> &str {
    let first = title.split_once(". ").map_or(title, |(first, _)| first);
    match first.split_once(": ") {
        Some((head, _)) if first.chars().count() > 100 => head,
        _ => first,
    }
}

fn area_table(out: &mut Vec<String>, sections: &[&Section]) {
    out.push("| | Area | Progress | Done |".to_string());
    out.push("|:-:|---|---|--:|".to_string());
    for s in sections {
        let d = done_count(&s.tasks);
        let n = s.tasks.len() as u64;
        let (code, name) = code_and_name(&s.title);
        let pct = round_ratio(100 * d, n.max(1));
        out.push(format!(
            "| {} | **{code}** [{name}](ROADMAP.md#{}) | `{}` {pct}% | {d} / {n} |",
            area_icon(&s.tasks),
            s.slug,
            bar(d, n),
        ));
    }
}

/// The section's text: the share done, a table of the phases and one of the tracks, what is under way and next,
/// and every task in a folded list per area.
pub fn render(sections: &[Section], last_updated: &str) -> String {
    let tasks: Vec<&Task> = sections.iter().flat_map(|s| &s.tasks).collect();
    let done = tasks.iter().filter(|t| t.state == State::Done).count() as u64;
    let total = tasks.len() as u64;
    let pct = if total > 0 { round_ratio(100 * done, total) } else { 0 };
    let active = tasks.iter().filter(|t| t.state == State::InProgress).count();
    let mut out = vec![
        format!("### {pct}% complete"),
        String::new(),
        format!(
            "`{}` **{done} of {total}** tasks done \u{b7} {active} in progress \u{b7} updated {last_updated}",
            bar(done, total)
        ),
        String::new(),
        "#### Phases".to_string(),
        String::new(),
    ];
    let (phases, tracks): (Vec<&Section>, Vec<&Section>) = sections.iter().partition(|s| s.title.starts_with('P'));
    area_table(&mut out, &phases);
    if !tracks.is_empty() {
        out.extend([String::new(), "#### Tracks".to_string(), String::new()]);
        area_table(&mut out, &tracks);
    }
    let phase_tasks: Vec<&Task> = phases.iter().flat_map(|s| &s.tasks).collect();
    let now: Vec<&Task> = phase_tasks
        .iter()
        .copied()
        .filter(|t| t.state == State::InProgress)
        .collect();
    let next: Vec<&Task> = phase_tasks
        .iter()
        .copied()
        .filter(|t| matches!(t.state, State::Todo | State::Blocked))
        .collect();
    if !now.is_empty() {
        out.extend([String::new(), "#### Now".to_string(), String::new()]);
        for t in now.iter().take(NEXT_COUNT) {
            out.push(format!("- {} **{}** {}", icon(t.state), t.id, short_title(&t.title)));
        }
    }
    let room = NEXT_COUNT.saturating_sub(now.len().min(NEXT_COUNT)).max(3);
    if !next.is_empty() {
        out.extend([String::new(), "#### Up next".to_string(), String::new()]);
        for t in next.iter().take(room) {
            out.push(format!("- {} **{}** {}", icon(t.state), t.id, short_title(&t.title)));
        }
    }
    out.extend([
        String::new(),
        "#### Every task".to_string(),
        String::new(),
        "Generated from [ROADMAP.md](ROADMAP.md), where each task has its owner, its condition of done and its \
         record."
            .to_string(),
        String::new(),
    ]);
    for s in sections {
        let (code, name) = code_and_name(&s.title);
        let label = if code.is_empty() {
            name
        } else {
            format!("{code} \u{b7} {name}")
        };
        out.push("<details>".to_string());
        out.push(format!(
            "<summary>{} <b>{label}</b> \u{b7} {} / {}</summary>",
            area_icon(&s.tasks),
            done_count(&s.tasks),
            s.tasks.len()
        ));
        out.push(String::new());
        for t in &s.tasks {
            out.push(format!("- {} **{}** {}", icon(t.state), t.id, t.title));
        }
        out.push(String::new());
        out.push("</details>".to_string());
    }
    out.join("\n") + "\n"
}

pub fn render_badge(sections: &[Section]) -> String {
    let tasks: Vec<&Task> = sections.iter().flat_map(|s| &s.tasks).collect();
    let done = tasks.iter().filter(|t| t.state == State::Done).count() as u64;
    let pct = if tasks.is_empty() {
        0
    } else {
        round_ratio(100 * done, tasks.len() as u64)
    };
    format!("[![Roadmap progress](https://img.shields.io/badge/roadmap-{pct}%25-7B2FF7?style=flat-square)](#roadmap)\n")
}

/// The text with what stands between `start` and `end` replaced by `body`; Err (Python's ValueError) without them.
pub fn replace_between(text: &str, start: &str, end: &str, body: &str) -> Result<String, String> {
    match (text.find(start), text.find(end)) {
        (Some(i), Some(j)) if j >= i => Ok(format!(
            "{}{start}\n{}\n{}",
            &text[..i],
            body.trim_end_matches('\n'),
            &text[j..]
        )),
        _ => Err(format!("README markers {start} ... {end} not found")),
    }
}

/// The README with its roadmap section (and its badge, when it has the badge's markers) generated anew.
pub fn update_readme(readme: &str, block: &str, badge: Option<&str>) -> Result<String, String> {
    let updated = replace_between(readme, START, END, block)?;
    let Some(badge) = badge else { return Ok(updated) };
    let Some(i) = updated.find(BADGE_START) else {
        return Ok(updated);
    };
    // inline (no line breaks) so the badge stays in the same paragraph as its neighbours
    match updated.find(BADGE_END) {
        Some(j) if j >= i => Ok(format!(
            "{}{BADGE_START}{}{}",
            &updated[..i],
            strip(badge),
            &updated[j..]
        )),
        _ => Err(format!("README markers {BADGE_START} ... {BADGE_END} out of order")),
    }
}

pub fn is_stale(readme: &str, block: &str, badge: Option<&str>) -> Result<bool, String> {
    Ok(update_readme(readme, block, badge)? != readme)
}

fn sections(root: &Path) -> io::Result<(Vec<Section>, String)> {
    let text = read_text(&root.join("ROADMAP.md"))?;
    let last = last_updated_re()
        .captures(&text)
        .map_or("unknown".to_string(), |m| m[1].to_string());
    Ok((parse_roadmap(&text), last))
}

/// The section generated from `root`'s ROADMAP.md.
pub fn build_block(root: &Path) -> io::Result<String> {
    let (sections, last_updated) = sections(root)?;
    Ok(render(&sections, &last_updated))
}

/// The badge generated from `root`'s ROADMAP.md.
pub fn build_badge(root: &Path) -> io::Result<String> {
    Ok(render_badge(&sections(root)?.0))
}

/// The error of `path.read_text(encoding="utf-8")` as the last line of Python's traceback.
pub fn read_error(e: &io::Error, path: &Path) -> String {
    if is_decode_error(e) {
        format!("UnicodeDecodeError: {e}")
    } else {
        open_error(e, &display(path)).to_string()
    }
}

/// What `thoron-docs roadmap` does: README.md brought up to date (or, with `check`, only compared). Returns the
/// line it prints and its exit status; Err for what stops it, as the last line of the traceback the Python tool
/// ended with (a file that cannot be read, `ValueError: README markers ... not found`).
pub fn run(root: &Path, check: bool) -> Result<(String, u8), String> {
    let readme_path = root.join("README.md");
    let readme = read_text(&readme_path).map_err(|e| read_error(&e, &readme_path))?;
    let roadmap = root.join("ROADMAP.md");
    let block = build_block(root).map_err(|e| read_error(&e, &roadmap))?;
    let badge = build_badge(root).map_err(|e| read_error(&e, &roadmap))?;
    let value_error = |text: String| format!("ValueError: {text}");
    if check {
        let stale = is_stale(&readme, &block, Some(&badge)).map_err(value_error)?;
        let line = if stale {
            "README roadmap section is out of date"
        } else {
            "README roadmap section is current"
        };
        return Ok((line.to_string(), u8::from(stale)));
    }
    let updated = update_readme(&readme, &block, Some(&badge)).map_err(value_error)?;
    if updated == readme {
        return Ok(("README.md roadmap section already current".to_string(), 0));
    }
    let temporary = root.join("README.md.tmp");
    fs::write(&temporary, &updated).map_err(|e| open_error(&e, &display(&temporary)).to_string())?;
    // os.replace names both files
    fs::rename(&temporary, &readme_path).map_err(|e| {
        format!(
            "{} -> {}",
            os_error(&e, &display(&temporary)),
            thoron_common::python::repr(&display(&readme_path))
        )
    })?;
    Ok(("README.md roadmap section updated".to_string(), 0))
}
