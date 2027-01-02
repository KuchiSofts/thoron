// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! What a release owes after it is published (`thoron-release follow-up`; ROADMAP Q.3, Q.4, Q.9).
//!
//! A release goes out before its long measurements: `prepare` asks for a short soak of the build and for
//! everything else as before, and the full soak, the benchmark and the before-and-after speed report follow the
//! release. Nothing is left out, it is only moved, and this module keeps the books:
//!
//! - one record a release in the repository, `docs/perf/follow-up/<Thoron version>.json`, with one entry for each
//!   item the release owes: `owed`, `passed` with a short summary of its evidence, or `failed` with a note that
//!   says what is done about it;
//! - `prepare` writes it: it is the step that knows the version, the build, the variant and the evidence given
//!   before publishing. The variants of a release are prepared one after the other, so each is merged into the
//!   record the repository already holds, and an item whose full evidence was given is `passed` at once;
//! - `follow-up record` takes an item's evidence afterwards, checked by the gate that asked for it before a
//!   release, and `follow-up check` prints what each release owes;
//! - the gate `follow-up` of the next release's `prepare` refuses it while the newest release, or any record of
//!   a version below the one prepared, still owes an item: a release tag that was not fetched hides nothing.
//!
//! An item is `passed` only with a summary and the SHA-256 of its evidence file, and no file is the evidence of
//! two items. The record holds no path and no time. It is written by these tools only and read as what a person
//! may have changed: what does not have the form they write is a problem. The form is all they can check: the
//! evidence files are not in the repository, so the record is read by a person like any other change. The full
//! text is in `doc/follow_up.txt`, the program's `--help`.

use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use regex::Regex;
use thoron_common::pyargs::{Command, Namespace, Opt, Parser};
use thoron_common::pyjson::{self, Value};

use super::*;
use crate::perf_gate;

pub const DOC: &str = include_str!("../doc/follow_up.txt");
/// The program's name and command, as its messages and its help name it.
pub const PROG: &str = "thoron-release follow-up";
/// Where the records are in the repository: one file a release, named for its Thoron version.
pub const FOLDER: &str = "docs/perf/follow-up";
/// The layout of a record. A record of another layout is not read as this one.
pub const SCHEMA: i64 = 1;
/// The longest summary or note a record holds, in characters: one short line.
pub const LONGEST_LINE: usize = 400;

/// The release an item's evidence is checked for.
pub struct Release<'a> {
    pub repo: &'a Path,
    /// Thoron's own version, three numbers.
    pub thoron: &'a str,
    /// The build number, four numbers.
    pub build: &'a str,
    /// The SHA-256 of the build's browser binary for the variant whose evidence is checked (ROADMAP Q.16): a soak or
    /// a benchmark must name it. None for a record made before Q.16, which holds none: nothing is held against it.
    pub binary: Option<&'a str>,
    /// The variant the evidence is given for (`linux-x64-avx2`): the one that is prepared, or the one `record` is
    /// told; None when `record` is told none. A benchmark, which is always a variant's, is compared with the
    /// baseline of that variant's system.
    pub variant: Option<&'a str>,
}

/// An item's evidence, checked: the short summary the record keeps, or why it is refused.
pub type Checked = Result<String, Vec<String>>;

/// One kind of evidence that follows a release.
pub struct Kind {
    /// As the record and `--failed` name it.
    pub name: &'static str,
    /// As a line names it; `{hours}` is the full soak's.
    what: &'static str,
    /// Owed by each variant of a release, or once by the release.
    pub per_variant: bool,
    /// The first release that owes it. A record of an older release does not hold it.
    pub since: &'static str,
    /// The option that gives its evidence, to `prepare` and to `follow-up record`.
    pub option: &'static str,
    /// The help of that option of `follow-up record`.
    pub help: &'static str,
    /// The gate that asked for it before a release, at full strength.
    pub check: fn(&Release, &Path) -> Result<Checked, Error>,
    /// Where the repository keeps the evidence once it passed, for the release after to be compared with it;
    /// `follow-up record` puts it there.
    pub kept: Option<&'static str>,
}

/// Every kind of evidence that follows a release. Another kind is one more entry here (its gate, and the first
/// release that owes it); `prepare` takes its evidence before publishing when `PrepareArgs::evidence` names its
/// option.
pub const KINDS: &[Kind] = &[
    Kind {
        name: "soak",
        what: "the {hours} h soak",
        per_variant: true,
        since: FOLLOW_UP_SINCE,
        option: "--soak",
        help: "thoron-qa-browser soak's report of a full run of the release's build (ROADMAP Q.4)",
        check: soak_evidence,
        kept: None,
    },
    Kind {
        name: "bench",
        what: "the benchmark",
        per_variant: true,
        since: FOLLOW_UP_SINCE,
        option: "--bench",
        help: "thoron-qa bench --series 3's result for the release's build, which its \"version\" names; it is \
               compared with docs/perf/baseline.json, a Linux variant's with docs/perf/baseline-linux.json \
               (ROADMAP Q.3)",
        check: bench_evidence,
        kept: None,
    },
    Kind {
        name: "perf-report",
        what: "the before-and-after speed report",
        per_variant: false,
        since: FOLLOW_UP_SINCE,
        option: "--perf-report",
        help: "the release's before-and-after speed report in docs/perf/ (ROADMAP Q.9); its title names the \
               release, as thoron-qa-browser update-perf --after-label \"Thoron <version>\" writes it",
        check: report_evidence,
        kept: None,
    },
    Kind {
        name: "page-load",
        what: "the page loads",
        per_variant: false,
        since: PAGE_LOAD_SINCE,
        option: "--page-load",
        help: "thoron-qa-browser page-load run --json's result for the release's build, replayed from the \
               recording; it is compared with docs/perf/page-load-baseline.json (ROADMAP Q.11)",
        check: page_load_run_evidence,
        kept: Some(crate::page_load_gate::BASELINE),
    },
];

impl Kind {
    /// As a line names it: "the 8 h soak".
    pub fn what(&self) -> String {
        self.what.replace("{hours}", &hours_text(SOAK_HOURS))
    }

    /// As a line names it for a variant: "the 8 h soak of win-x64-avx2".
    pub fn named(&self, variant: Option<&str>) -> String {
        match variant {
            Some(variant) => format!("{} of {variant}", self.what()),
            None => self.what(),
        }
    }
}

/// The kind of that name.
pub fn kind(name: &str) -> Option<&'static Kind> {
    KINDS.iter().find(|k| k.name == name)
}

/// The kinds of evidence the release of that Thoron version owes; none for a release before the first that owes
/// anything, and none for what is no Thoron version.
pub fn kinds_for(thoron: &str) -> Vec<&'static Kind> {
    let Ok(key) = version::thoron_key(thoron) else {
        return Vec::new();
    };
    KINDS
        .iter()
        .filter(|k| version::thoron_key(k.since).is_ok_and(|since| key >= since))
        .collect()
}

fn search<'t>(cell: &'static OnceLock<Regex>, pattern: &str, text: &'t str) -> Option<regex::Captures<'t>> {
    cell.get_or_init(|| Regex::new(pattern).expect("a valid pattern"))
        .captures(text)
}

/// What the record keeps of a soak report: its hours and its trend, as numbers read from it. Nothing else of the
/// report goes into the repository.
pub fn soak_summary(report: &str) -> String {
    static HOURS: OnceLock<Regex> = OnceLock::new();
    static TREND: OnceLock<Regex> = OnceLock::new();
    let number = |found: Option<regex::Captures>| found.and_then(|c| thoron_common::python::float(&c[1]));
    let hours = number(search(&HOURS, r"(?m)^Soak: (\d+(?:\.\d+)?) h,", report));
    let trend = number(search(
        &TREND,
        r"(?m)^\s*trend over the second half \([^()\n]*\): ([+-]?\d+(?:\.\d+)?) MB per hour",
        report,
    ));
    let hours = hours.map_or_else(|| "passed".to_string(), |h| format!("{h:.2} h"));
    match trend {
        Some(trend) => format!("{hours}; trend over the second half {trend:+.2} MB per hour"),
        None => hours,
    }
}

fn soak_evidence(release: &Release, report: &Path) -> Result<Checked, Error> {
    let problems = soak_problems(Some(report), release.build)?;
    if !problems.is_empty() {
        return Ok(Err(problems));
    }
    Ok(Ok(soak_summary(&read_text(report, false)?)))
}

fn bench_evidence(release: &Release, bench: &Path) -> Result<Checked, Error> {
    let system = release
        .variant
        .map_or(perf_gate::System::Windows, perf_gate::System::of_variant);
    let problems = benchmark_problems(
        release.repo,
        bench,
        Some(release.thoron),
        release.build,
        release.binary,
        system,
    )?;
    if !problems.is_empty() {
        return Ok(Err(problems));
    }
    Ok(Ok(format!(
        "no regression against {} that {} does not explain",
        system.baseline(),
        perf_gate::EXPLAINED
    )))
}

fn report_evidence(release: &Release, report: &Path) -> Result<Checked, Error> {
    let read = match read_perf_report(release.repo, report) {
        Ok(read) => read,
        Err(error) => return Ok(Err(vec![error.text()])),
    };
    let problems = perf_report_problems(release.repo, report, release.thoron);
    Ok(if problems.is_empty() {
        Ok(read.path)
    } else {
        Err(problems)
    })
}

fn page_load_run_evidence(release: &Release, run: &Path) -> Result<Checked, Error> {
    let before = page_load_before(release.repo, release.thoron);
    let before = before.as_ref().map(|(thoron, build)| (thoron.as_str(), build.as_str()));
    page_load_evidence(release.repo, run, release.thoron, release.build, before)
}

/// The release whose run of page loads the one of Thoron `thoron` is compared with, its version and its build:
/// the newest release before it whose record has the page loads passed, or that did not owe them (the last
/// release before the first that does: its run is kept by hand). A release whose page loads are owed or failed
/// is stepped over: a run that was refused is no measure for the next one. `None` when no record before it
/// stands.
pub fn page_load_before(repo: &Path, thoron: &str) -> Option<(String, String)> {
    let limit = version::thoron_key(thoron).ok()?;
    let mut earlier: Vec<String> = glob(&records_folder(repo), "*.json")
        .iter()
        .filter_map(|path| name_of(path).strip_suffix(".json").map(str::to_string))
        .filter(|v| is_plain_version(v) && version::thoron_key(v).is_ok_and(|key| key < limit))
        .collect();
    earlier.sort_by_key(|v| std::cmp::Reverse(version::thoron_key(v).unwrap_or_default()));
    earlier.into_iter().find_map(|v| {
        let record = read(repo, &v).ok()??;
        let stands = match record.items.iter().find(|item| item.kind == "page-load") {
            Some(item) => matches!(item.state, State::Passed { .. }),
            None => true,
        };
        stands.then_some((v, record.build))
    })
}

/// An item's evidence, checked by its gate and then hashed: the state the record keeps, or why it is refused. The
/// evidence of a variant's item must name the build's binary when the record holds it (ROADMAP Q.16).
pub fn evidence(kind: &Kind, release: &Release, path: &Path) -> Result<Result<State, Vec<String>>, Error> {
    let other_binary = match release.binary.filter(|_| kind.per_variant) {
        Some(binary) => evidence_binary_problems(binary, None, &[(kind.option, Some(path))]),
        None => Vec::new(),
    };
    Ok(match (kind.check)(release, path)? {
        Ok(_) if !other_binary.is_empty() => Err(other_binary),
        Ok(summary) if is_line(&summary) => Ok(State::Passed {
            summary,
            sha256: sha256_file(&evidence_file(release.repo, path))?,
        }),
        Ok(_) => Err(vec!["its evidence gives no short line to record".into()]),
        Err(mut problems) => {
            problems.extend(other_binary);
            Err(problems)
        }
    })
}

/// Whether a text is a Thoron version as a release tag and a record's name write it: three plain numbers.
pub fn is_plain_version(text: &str) -> bool {
    version::thoron_key(text).is_ok_and(|k| format!("{}.{}.{}", k[0], k[1], k[2]) == text)
}

/// Whether a text is one short line: what a summary and a note are.
pub fn is_line(text: &str) -> bool {
    !text.trim().is_empty() && text.chars().count() <= LONGEST_LINE && !text.chars().any(char::is_control)
}

/// Whether a text is a SHA-256 as these tools write it: 64 digits of lower-case hex.
pub fn is_sha256(text: &str) -> bool {
    text.len() == 64 && text.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

// --- the record --------------------------------------------------------------------------------------------------

/// Where an item stands.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum State {
    Owed,
    /// With the short summary of its evidence, and the SHA-256 of the evidence file as it was given: a pass
    /// without it is none. The record holds no path and no time of the file.
    Passed {
        summary: String,
        sha256: String,
    },
    /// With the note that says what is done about it. It is empty only in a record a person changed, and the gate
    /// refuses that.
    Failed(String),
}

/// One item a release owes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    /// Its kind's name.
    pub kind: &'static str,
    /// The variant it is of; None for an item of the release.
    pub variant: Option<String>,
    pub state: State,
}

impl Item {
    /// As a line names it: "the 8 h soak of win-x64-avx2".
    pub fn named(&self) -> String {
        match kind(self.kind) {
            Some(kind) => kind.named(self.variant.as_deref()),
            None => self.kind.to_string(),
        }
    }

    /// Whether the next release waits for it: it is owed, or failed and no note says what is done about it.
    pub fn open(&self) -> bool {
        match &self.state {
            State::Owed => true,
            State::Passed { .. } => false,
            State::Failed(note) => note.trim().is_empty(),
        }
    }
}

/// The follow-up record of one release.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Record {
    /// Thoron's own version, three numbers.
    pub thoron: String,
    /// The build number, four numbers.
    pub build: String,
    /// The SHA-256 of the build's browser binary, by variant (ROADMAP Q.16): `prepare` writes each variant's, and a
    /// soak or a benchmark of that variant must name it. A record made before Q.16 holds none.
    pub binaries: BTreeMap<String, String>,
    pub items: Vec<Item>,
}

/// The record's name in the repository, as a line names it.
pub fn record_name(thoron: &str) -> String {
    format!("{FOLDER}/{thoron}.json")
}

/// The folder of the records in the repository.
pub fn records_folder(repo: &Path) -> PathBuf {
    FOLDER.split('/').fold(repo.to_path_buf(), |path, part| path.join(part))
}

/// The record's file in the repository.
pub fn record_path(repo: &Path, thoron: &str) -> PathBuf {
    records_folder(repo).join(format!("{thoron}.json"))
}

impl Record {
    pub fn new(thoron: &str, build: &str) -> Record {
        Record {
            thoron: thoron.to_string(),
            build: build.to_string(),
            binaries: BTreeMap::new(),
            items: Vec::new(),
        }
    }

    /// The variants the record names, sorted.
    pub fn variants(&self) -> Vec<String> {
        let mut found: Vec<String> = self.items.iter().filter_map(|i| i.variant.clone()).collect();
        found.sort();
        found.dedup();
        found
    }

    fn place(&self, kind: &Kind, variant: Option<&str>) -> Option<usize> {
        self.items
            .iter()
            .position(|i| i.kind == kind.name && i.variant.as_deref() == variant)
    }

    /// The item of that kind, of that variant when it is a variant's.
    pub fn item(&self, kind: &Kind, variant: Option<&str>) -> Option<&Item> {
        self.place(kind, variant).map(|at| &self.items[at])
    }

    /// The item set to `state`; added when the record does not hold it yet.
    pub fn set(&mut self, kind: &Kind, variant: Option<&str>, state: State) {
        match self.place(kind, variant) {
            Some(at) => self.items[at].state = state,
            None => self.items.push(Item {
                kind: kind.name,
                variant: variant.map(String::from),
                state,
            }),
        }
    }

    /// The items in the order a record is written in: the variants by name, each with its kinds in the order of
    /// [`KINDS`], then the release's own.
    pub fn sort(&mut self) {
        let order = |item: &Item| {
            (
                item.variant.is_none(),
                item.variant.clone(),
                KINDS.iter().position(|k| k.name == item.kind),
            )
        };
        self.items.sort_by_key(order);
    }

    /// The other item whose evidence is the file of that SHA-256, as a line names it. No file is the evidence of
    /// two items: a soak or a benchmark of one variant says nothing of another.
    pub fn other_with(&self, kind: &Kind, variant: Option<&str>, sha256: &str) -> Option<String> {
        self.items
            .iter()
            .filter(|item| !(item.kind == kind.name && item.variant.as_deref() == variant))
            .find(|item| matches!(&item.state, State::Passed { sha256: held, .. } if held == sha256))
            .map(Item::named)
    }

    /// What `prepare` writes for `variant`: its items and the release's own. An item is `passed` at once when
    /// the evidence given before publishing (`given`, by kind) already holds at full strength; else it stays as
    /// the record had it (another run of `prepare` on this build, or `follow-up record`), and is `owed` when the
    /// record did not hold it. Nothing is ever turned back into `owed`. The lines returned say what was given
    /// at full strength and still is not passed.
    pub fn take(
        &mut self,
        repo: &Path,
        variant: &str,
        given: &dyn Fn(&Kind) -> Option<PathBuf>,
    ) -> Result<Vec<String>, Error> {
        let (thoron, build) = (self.thoron.clone(), self.build.clone());
        let binary = self.binaries.get(variant).cloned();
        let release = Release {
            repo,
            thoron: &thoron,
            build: &build,
            binary: binary.as_deref(),
            variant: Some(variant),
        };
        let mut said = Vec::new();
        for kind in kinds_for(release.thoron) {
            let variant = kind.per_variant.then_some(variant);
            let full = match given(kind) {
                Some(path) => evidence(kind, &release, &path)?.ok(),
                None => None,
            };
            if let Some(State::Passed { summary, sha256 }) = full {
                match self.other_with(kind, variant, &sha256) {
                    None => {
                        self.set(kind, variant, State::Passed { summary, sha256 });
                        continue;
                    }
                    Some(other) => said.push(format!(
                        "{} is not passed by the file that is already the evidence of {other}",
                        kind.named(variant)
                    )),
                }
            }
            if self.place(kind, variant).is_none() {
                self.set(kind, variant, State::Owed);
            }
        }
        self.sort();
        Ok(said)
    }

    /// One line for each item the next release waits for, naming the release and the item.
    pub fn open_lines(&self) -> Vec<String> {
        let thoron = &self.thoron;
        self.items
            .iter()
            .filter(|item| item.open())
            .map(|item| {
                let named = item.named();
                let option = kind(item.kind).map_or("", |k| k.option);
                match item.state {
                    State::Failed(_) => format!(
                        "Thoron {thoron}: {named} failed and no note says what is done about it (thoron-release \
                         follow-up record --failed {} --note)",
                        item.kind
                    ),
                    _ => format!(
                        "Thoron {thoron} still owes {named}: measure it and give it to thoron-release follow-up \
                         record {option}"
                    ),
                }
            })
            .collect()
    }

    /// The record as its file holds it.
    pub fn to_json(&self) -> String {
        let items: Vec<Value> = self
            .items
            .iter()
            .map(|item| {
                let mut pairs = vec![("item", Value::str(item.kind))];
                if let Some(variant) = &item.variant {
                    pairs.push(("variant", Value::str(variant)));
                }
                match &item.state {
                    State::Owed => pairs.push(("state", Value::str("owed"))),
                    State::Passed { summary, sha256 } => {
                        pairs.push(("state", Value::str("passed")));
                        pairs.push(("summary", Value::str(summary)));
                        pairs.push(("sha256", Value::str(sha256)));
                    }
                    State::Failed(note) => {
                        pairs.push(("state", Value::str("failed")));
                        pairs.push(("note", Value::str(note)));
                    }
                }
                Value::map(pairs)
            })
            .collect();
        let mut pairs = vec![
            ("schema", Value::int(SCHEMA)),
            ("thoron_version", Value::str(&self.thoron)),
            ("build", Value::str(&self.build)),
        ];
        // a record of a release before ROADMAP Q.16 holds none, and is written as it was
        if !self.binaries.is_empty() {
            pairs.push((
                "binaries",
                Value::map(self.binaries.iter().map(|(v, h)| (v.as_str(), Value::str(h)))),
            ));
        }
        pairs.push(("items", Value::List(items)));
        let record = Value::map(pairs);
        pyjson::dumps(&record, pyjson::Style::default().indent(2)) + "\n"
    }
}

/// The keys of a JSON object, each of which must be one of `known`.
fn only_keys(value: &Value, known: &[&str], of: &str) -> Result<(), String> {
    let Some(pairs) = value.as_map() else {
        return Err(format!("{of} is not a JSON object"));
    };
    match pairs
        .iter()
        .find(|(key, _)| !key.as_str().is_some_and(|k| known.contains(&k)))
    {
        Some((key, _)) => Err(format!("{of} has a key these tools do not write ({})", key.repr())),
        None => Ok(()),
    }
}

/// The text of a key of a JSON object; None when the key is not there.
fn text_of<'v>(value: &'v Value, key: &str, of: &str) -> Result<Option<&'v str>, String> {
    match value.get(key) {
        None => Ok(None),
        Some(found) => found
            .as_str()
            .map(Some)
            .ok_or_else(|| format!("{of} has a {key} that is not text")),
    }
}

fn parse_item(value: &Value, kinds: &[&'static Kind]) -> Result<Item, String> {
    only_keys(
        value,
        &["item", "variant", "state", "summary", "sha256", "note"],
        "an item",
    )?;
    let Some(name) = text_of(value, "item", "an item")? else {
        return Err("an item has no name".into());
    };
    let Some(kind) = kinds.iter().find(|k| k.name == name) else {
        return Err(format!(
            "it names an item this release does not owe ({})",
            py::repr(name)
        ));
    };
    let of = format!("the item {}", kind.name);
    let variant = text_of(value, "variant", &of)?;
    match (kind.per_variant, variant) {
        (true, None) => return Err(format!("{of} names no variant")),
        (true, Some(variant)) if !is_variant(variant) || variant.ends_with('\n') => {
            return Err(format!("{of} names a variant that is none ({})", py::repr(variant)))
        }
        (false, Some(_)) => return Err(format!("{of} is the release's and names a variant")),
        _ => {}
    }
    let state = match (
        text_of(value, "state", &of)?,
        text_of(value, "summary", &of)?,
        text_of(value, "sha256", &of)?,
        text_of(value, "note", &of)?,
    ) {
        (Some("owed"), None, None, None) => State::Owed,
        (Some("passed"), Some(summary), Some(sha256), None) if is_line(summary) && is_sha256(sha256) => State::Passed {
            summary: summary.to_string(),
            sha256: sha256.to_string(),
        },
        (Some("passed"), _, _, None) => {
            return Err(format!(
                "{of} is passed without one short line that sums up its evidence and the SHA-256 of its evidence \
                 file: an item is set passed by prepare or follow-up record, from a file they checked"
            ))
        }
        (Some("failed"), None, None, note) => match note.map(str::trim).unwrap_or_default() {
            note if note.is_empty() || is_line(note) => State::Failed(note.to_string()),
            _ => return Err(format!("{of} has a note that is not one short line")),
        },
        (state, _, _, _) => {
            return Err(format!(
                "{of} is not in order (state {}): an item is owed, passed with a summary, or failed with a note",
                state.map_or_else(|| "None".to_string(), py::repr)
            ))
        }
    };
    Ok(Item {
        kind: kind.name,
        variant: variant.map(String::from),
        state,
    })
}

/// A record from its file's text, which must be the record of Thoron `thoron` as these tools write it: every key
/// known, the version the file is named for, a build number, and for each variant it names every item a variant
/// owes, each once, beside the release's own. The error is why it is not one.
pub fn parse(text: &str, thoron: &str) -> Result<Record, String> {
    if !is_plain_version(thoron) {
        return Err(format!("is named for no Thoron version ({})", py::repr(thoron)));
    }
    let value = pyjson::loads(text).map_err(|error| format!("is not JSON: {error}"))?;
    let because = |why: String| format!("is not a follow-up record: {why}");
    only_keys(
        &value,
        &["schema", "thoron_version", "build", "binaries", "items"],
        "it",
    )
    .map_err(because)?;
    if value.get("schema").and_then(Value::as_int) != Some(SCHEMA) {
        return Err(because(format!("its schema is not {SCHEMA}")));
    }
    let named = text_of(&value, "thoron_version", "it").map_err(because)?;
    if named != Some(thoron) {
        return Err(because(format!(
            "it is the record of Thoron {}, not {thoron}",
            named.unwrap_or("None")
        )));
    }
    let build = match text_of(&value, "build", "it").map_err(because)? {
        Some(build) if version::key(build).is_ok() && !build.ends_with('\n') => build,
        _ => return Err(because("it names no build number of four numbers".into())),
    };
    let Some(list) = value.get("items").and_then(Value::as_list) else {
        return Err(because("it has no list of items".into()));
    };
    let kinds = kinds_for(thoron);
    let mut record = Record::new(thoron, build);
    if let Some(binaries) = value.get("binaries") {
        let Some(pairs) = binaries.as_map().filter(|pairs| !pairs.is_empty()) else {
            return Err(because(
                "its binaries are not an object of variants and their SHA-256".into(),
            ));
        };
        for (variant, hash) in pairs {
            match (variant.as_str(), hash.as_str()) {
                (Some(variant), Some(hash)) if is_variant(variant) && !variant.ends_with('\n') && is_sha256(hash) => {
                    record.binaries.insert(variant.to_string(), hash.to_string());
                }
                _ => {
                    return Err(because(format!(
                        "its binaries name a variant or a SHA-256 that is none ({})",
                        variant.repr()
                    )))
                }
            }
        }
    }
    for entry in list {
        let item = parse_item(entry, &kinds).map_err(because)?;
        if record
            .items
            .iter()
            .any(|i| i.kind == item.kind && i.variant == item.variant)
        {
            return Err(because(format!("it names {} twice", item.named())));
        }
        if let State::Passed { sha256, .. } = &item.state {
            let kind = kinds
                .iter()
                .find(|k| k.name == item.kind)
                .expect("a kind parse_item found");
            if let Some(other) = record.other_with(kind, item.variant.as_deref(), sha256) {
                return Err(because(format!(
                    "{} and {other} have the same evidence file: each item has evidence of its own",
                    item.named()
                )));
            }
        }
        record.items.push(item);
    }
    let variants = record.variants();
    if variants.is_empty() {
        return Err(because("it names no variant".into()));
    }
    if let Some(other) = record.binaries.keys().find(|v| !variants.contains(v)) {
        return Err(because(format!(
            "its binaries name a variant it has no item of ({other})"
        )));
    }
    // binaries name every variant or none (a record made before ROADMAP Q.16): a variant left out would have its
    // evidence recorded without the check
    if let Some(missing) = variants
        .iter()
        .find(|v| !record.binaries.is_empty() && !record.binaries.contains_key(*v))
    {
        return Err(because(format!("its binaries name no SHA-256 of {missing}")));
    }
    for kind in &kinds {
        let needed: Vec<Option<&str>> = if kind.per_variant {
            variants.iter().map(|v| Some(v.as_str())).collect()
        } else {
            vec![None]
        };
        if let Some(missing) = needed.into_iter().find(|v| record.item(kind, *v).is_none()) {
            return Err(because(format!("it does not name {}", kind.named(missing))));
        }
    }
    Ok(record)
}

/// The record of Thoron `thoron` in the repository; None when there is none. The error is why the file is not a
/// record (it follows the file's name in a line).
pub fn read(repo: &Path, thoron: &str) -> Result<Option<Record>, String> {
    if !is_plain_version(thoron) {
        // never a file name: a version is three plain numbers before it names a file
        return Err(format!("is named for no Thoron version ({})", py::repr(thoron)));
    }
    let path = record_path(repo, thoron);
    if std::fs::symlink_metadata(&path).is_err() {
        return Ok(None);
    }
    let text = match py::read_text(&path, false) {
        Ok(text) => text,
        Err(py::ReadError::Os(text)) => return Err(format!("could not be read ({})", class_of(&text))),
        Err(py::ReadError::Decode(_)) => return Err("is not UTF-8 text".into()),
    };
    parse(&text, thoron).map(Some)
}

/// The record written into the repository, for a person to commit with the release's docs. It is written only
/// when it reads back as what it is.
pub fn write(repo: &Path, record: &Record) -> Result<PathBuf, Error> {
    let text = record.to_json();
    if parse(&text, &record.thoron).as_ref() != Ok(record) {
        return refuse(format!(
            "{} would not read back as it is written; nothing was written",
            record_name(&record.thoron)
        ));
    }
    let path = record_path(repo, &record.thoron);
    make_dirs(&parent_of(&path))?;
    // whole or not at all: written beside the record, then moved over it, so that a write that is cut short
    // leaves the record as it was (the name ends in .tmp, which nothing reads as a record)
    let beside = path.with_file_name(format!("{}.tmp", name_of(&path)));
    write_lf(&beside, &text)?;
    if let Err(error) = std::fs::rename(&beside, &path) {
        let _ = std::fs::remove_file(&beside);
        return Err(open_error(&error, &path));
    }
    Ok(path)
}

/// The record `prepare` goes on from, read before anything is packaged: the one the repository holds when it is
/// of this build (another variant of the release was prepared before), else a new one. A record of another build
/// that holds nothing but owed items starts again; that build is returned to be said. One that holds a result is
/// not started again: the release it is of may be published already, with its tag not fetched here. The error is
/// a whole line: a file that is no record is never written over.
pub fn begin(repo: &Path, thoron: &str, build: &str) -> Result<(Record, Option<String>), String> {
    match read(repo, thoron) {
        Ok(Some(record)) if record.build == build => Ok((record, None)),
        Ok(Some(record)) if record.items.iter().any(|item| item.state != State::Owed) => Err(format!(
            "{} is the record of build {} and has results ({} item(s) passed or failed), and this build is {build}: \
             a record with results is not started again. If build {} was never published, delete the file by hand \
             and prepare again",
            record_name(thoron),
            record.build,
            record.items.iter().filter(|item| item.state != State::Owed).count(),
            record.build
        )),
        Ok(Some(record)) => Ok((Record::new(thoron, build), Some(record.build))),
        Ok(None) => Ok((Record::new(thoron, build), None)),
        Err(why) => Err(format!(
            "{} {why}; it is not written over: put it right from the repository's history, or remove it when no \
             variant of Thoron {thoron} is prepared yet",
            record_name(thoron)
        )),
    }
}

// --- the gates ---------------------------------------------------------------------------------------------------

fn no_record(thoron: &str) -> String {
    format!(
        "Thoron {thoron} has no follow-up record ({}): prepare writes it with the release, so put it back from the \
         repository's history",
        record_name(thoron)
    )
}

/// What the published release Thoron `thoron` still owes, one line an item: an item that is owed, one that failed
/// without a note, or a record that is missing or is none. A release before the first that owes anything owes
/// nothing; what is no version is a problem, never a release that owes nothing.
pub fn release_problems(repo: &Path, thoron: &str) -> Vec<String> {
    if version::thoron_key(thoron).is_err() {
        return vec![format!(
            "{} is not a Thoron version, so what the release owes is not found",
            py::repr(thoron)
        )];
    }
    if kinds_for(thoron).is_empty() {
        return Vec::new();
    }
    match read(repo, thoron) {
        Ok(Some(record)) => record.open_lines(),
        Ok(None) => vec![no_record(thoron)],
        Err(why) => vec![format!("Thoron {thoron}: {} {why}", record_name(thoron))],
    }
}

/// What the newest earlier release's follow-up record says of its browser binary for one variant, used to verify
/// the baseline of a paired 1 h soak (ROADMAP Q.17).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PreviousBaseline {
    pub thoron: String,
    pub build: String,
    pub binary: String,
}

/// The expected baseline build and browser binary hash for a paired 1 h soak (ROADMAP Q.17): taken from the
/// newest earlier release's follow-up record (the same set of earlier releases [`gate_problems`] checks).
/// Returns an explanation when no earlier record exists, the newest earlier record is missing or unreadable, or
/// it names no `binaries[variant]`.
pub fn previous_baseline(
    repo: &Path,
    tags: &[String],
    preparing: Option<&str>,
    variant: &str,
) -> Result<PreviousBaseline, String> {
    let limit = preparing.and_then(|v| version::thoron_key(v).ok());
    let mut versions: Vec<String> = version::latest_thoron(tags)
        .into_iter()
        .filter(|v| match (limit, version::thoron_key(v)) {
            (Some(limit), Ok(key)) => key < limit,
            _ => true,
        })
        .collect();
    for thoron in records_below(repo, preparing).0 {
        if !versions.contains(&thoron) {
            versions.push(thoron);
        }
    }
    versions.sort_by_key(|v| version::thoron_key(v).unwrap_or_default());
    let Some(thoron) = versions.pop() else {
        return Err(
            "a paired soak needs a previous release's follow-up record in docs/perf/follow-up/: run a solo soak when \
             there is no previous release"
                .into(),
        );
    };
    let name = record_name(&thoron);
    let record = match read(repo, &thoron) {
        Ok(Some(record)) => record,
        Ok(None) => {
            return Err(format!(
                "the paired soak needs the previous release's follow-up record ({name}), which is missing"
            ))
        }
        Err(why) => {
            return Err(format!(
                "the previous release's follow-up record ({name}) cannot be read: {why}"
            ))
        }
    };
    match record.binaries.get(variant) {
        Some(hash) if is_sha256(hash) => Ok(PreviousBaseline {
            thoron: record.thoron,
            build: record.build,
            binary: hash.clone(),
        }),
        _ => Err(format!(
            "{name} names no browser binary (binaries.{variant}) for {variant}, so a paired soak cannot be verified \
             against it"
        )),
    }
}

/// The versions the repository holds a record of that are below `preparing` (every one, with no version to
/// prepare or one that cannot be read), as the folder lists them; and the files of the folder that are named for
/// no version. The record of `preparing` itself is never among them.
fn records_below(repo: &Path, preparing: Option<&str>) -> (Vec<String>, Vec<String>) {
    let limit = preparing.and_then(|v| version::thoron_key(v).ok());
    let (mut below, mut unnamed) = (Vec::new(), Vec::new());
    for path in glob(&records_folder(repo), "*.json") {
        let file = name_of(&path);
        let Some(thoron) = file.strip_suffix(".json").filter(|v| is_plain_version(v)) else {
            unnamed.push(file);
            continue;
        };
        let lower = match (limit, version::thoron_key(thoron)) {
            (Some(limit), Ok(key)) => key < limit,
            _ => true,
        };
        if lower {
            below.push(thoron.to_string());
        }
    }
    (below, unnamed)
}

/// Whether the folder of the records is there and cannot be listed: a file in its place, no right to read it, a
/// drive that went away. `glob` reads such a folder as an empty one, which is what a first release has, so the
/// gates that count on the records ask this too. A folder that is not there holds no record.
fn records_unlisted(repo: &Path) -> bool {
    matches!(std::fs::read_dir(records_folder(repo)), Err(error) if error.kind() != std::io::ErrorKind::NotFound)
}

/// The newest version below `preparing` the repository holds a record of, whatever the release was made for and
/// whether the record can be read or not (`releases_before_with` says that).
pub fn newest_before(repo: &Path, preparing: Option<&str>) -> Option<String> {
    let (versions, _) = records_below(repo, preparing);
    versions
        .into_iter()
        .max_by_key(|v| version::thoron_key(v).unwrap_or_default())
}

/// The releases before Thoron `preparing` that were made for `variant`, by the repository's own books and not by
/// what a person gives `prepare`: the records of the versions below `preparing` that name it, lowest first.
/// The record of `preparing` itself is not asked: the prepare of another variant may have written it, and so may
/// this one, run before. Second, a line for each record below that is no record, and one for a folder of records
/// that cannot be listed: what they name is not known.
pub fn releases_before_with(repo: &Path, preparing: Option<&str>, variant: &str) -> (Vec<Record>, Vec<String>) {
    let (mut versions, _) = records_below(repo, preparing);
    versions.sort_by_key(|v| version::thoron_key(v).unwrap_or_default());
    let (mut named, mut unread) = (Vec::new(), Vec::new());
    if records_unlisted(repo) {
        unread.push(format!("{FOLDER} cannot be listed"));
    }
    for thoron in versions {
        match read(repo, &thoron) {
            Ok(Some(record)) if record.variants().iter().any(|v| v == variant) => named.push(record),
            Ok(_) => {}
            Err(why) => unread.push(format!("{} {why}", record_name(&thoron))),
        }
    }
    (named, unread)
}

/// The gate `follow-up` of `prepare`: why Thoron `preparing` may not be released yet. The newest release among
/// `tags` must owe nothing, and so must every record the repository holds of a version below `preparing`,
/// whatever the tags say: a release that was published from its draft has its tag on GitHub, and here only once
/// the tags are fetched. With no version to prepare, every record counts. A file of the folder that is named for
/// no version is a problem too, and so is a folder of records that is there and cannot be listed. A first release
/// (no tag, no record) owes nothing.
pub fn gate_problems(repo: &Path, tags: &[String], preparing: Option<&str>) -> Vec<String> {
    let released = version::released(tags);
    let mut versions: Vec<String> = version::latest_thoron(tags).into_iter().collect();
    let (below, unnamed) = records_below(repo, preparing);
    let mut out: Vec<String> = unnamed
        .iter()
        .map(|file| {
            format!("{FOLDER}/{file} is named for no Thoron version: the folder holds the records of releases only")
        })
        .collect();
    if records_unlisted(repo) {
        out.push(format!(
            "{FOLDER} cannot be listed, so what the releases before owe is not known"
        ));
    }
    for thoron in below {
        if !versions.contains(&thoron) {
            versions.push(thoron);
        }
    }
    versions.sort_by_key(|v| version::thoron_key(v).unwrap_or_default());
    for thoron in &versions {
        let found = release_problems(repo, thoron);
        let untagged = !found.is_empty() && !released.iter().any(|v| v == thoron);
        out.extend(found);
        if untagged {
            out.push(format!(
                "Thoron {thoron} has a record and no release tag in this repository: fetch the tags. If that build \
                 was never published, delete {} by hand",
                record_name(thoron)
            ));
        }
    }
    out
}

/// Why the records of `repo` are behind the releases: a release that GitHub lists as published, of a version below
/// `thoron` that owes a record (Thoron 0.1.10 on), has none here. The gates that read the earlier records then pass
/// over that release: `left_out_problems` does not ask for its variants, and the gate `follow-up` of `prepare`
/// did not ask what it owes. The repository's own tags cannot say this, since a checkout whose records are behind
/// has the tags it had then. `published` is GitHub's answer, read as what anyone may have written: only a tag that
/// is `v` and a version of three plain numbers names a record that is looked for. Whether those releases still
/// owe an item is for `prepare`'s gate to say, which is why a folder that was prepared with such a checkout is
/// prepared again; a record that cannot be read is `left_out_problems`' to say.
pub fn behind_problems(repo: &Path, published: &[String], thoron: &str) -> Vec<String> {
    let Ok(this) = version::thoron_key(thoron) else {
        return Vec::new();
    };
    let mut before: Vec<([u32; 3], &str)> = published
        .iter()
        .filter_map(|tag| tag.strip_prefix('v'))
        .filter(|version| is_plain_version(version) && !kinds_for(version).is_empty())
        .filter_map(|version| version::thoron_key(version).ok().map(|key| (key, version)))
        .filter(|(key, _)| *key < this)
        .collect();
    before.sort();
    before.dedup();
    before
        .into_iter()
        .filter(|(_, version)| matches!(read(repo, version), Ok(None)))
        .map(|(_, version)| {
            format!(
                "Thoron {version} is published, and {} is not in the repository: this checkout is behind the \
                 releases, so what the releases before this one were made for and owe is not known. Bring main \
                 up to date. A folder that was prepared with this checkout is prepared again, since the gates \
                 of prepare read the same records. Then run publish again",
                record_name(version)
            )
        })
        .collect()
}

/// Why a release folder may not become the draft of Thoron `thoron` yet: the repository holds no record of what
/// the release owes afterwards, the record is not of the folder's build, or the record and the folder (its build
/// records) do not name the same variants. A release is not published without its books, and its books are of
/// what goes out: a variant the record names and the folder lacks would owe the measurements of a build nobody
/// has. A version that is not one is a problem too: what cannot be read as a version is never read as a release
/// that owes nothing.
pub fn publish_problems(repo: &Path, dist: &Path, thoron: &str) -> Vec<String> {
    if !is_plain_version(thoron) {
        return vec![format!(
            "{} is not a Thoron version of three plain numbers, so the record of what the release owes is not found",
            py::repr(thoron)
        )];
    }
    if kinds_for(thoron).is_empty() {
        return Vec::new();
    }
    let name = record_name(thoron);
    let record = match read(repo, thoron) {
        Ok(Some(record)) => record,
        Ok(None) => {
            return vec![format!(
                "no {name} in the repository: prepare writes it, and a release is not published without the record \
                 of what it owes afterwards"
            )]
        }
        Err(why) => return vec![format!("{name} {why}")],
    };
    let mut out = Vec::new();
    let variants = record.variants();
    let records = glob(dist, "BUILDINFO-*.json");
    if records.is_empty() {
        out.push(format!(
            "the folder holds no build record (BUILDINFO-*.json) to hold {name} against"
        ));
    }
    for path in records {
        let file = name_of(&path);
        let Some(found) = buildinfo_name_re().captures(&file) else {
            out.push(format!(
                "{file} is not named as a build record is (BUILDINFO-<build>-<variant>.json), so {name} cannot be \
                 held against it"
            ));
            continue;
        };
        let (build, variant) = (&found[1], &found[2]);
        if build != record.build {
            out.push(format!(
                "{name} is the record of build {}, and the folder holds build {build}",
                record.build
            ));
        } else if !variants.iter().any(|v| v == variant) {
            out.push(format!(
                "{name} does not name {variant}, which the folder holds: prepare each variant with this repository"
            ));
        }
    }
    // and the other way round: what the record names was prepared with this repository
    let held = held_variants(dist);
    if !held.is_empty() {
        out.extend(variants.iter().filter(|v| !held.contains(v)).map(|variant| {
            format!(
                "{name} names {variant}, and the folder holds no build of it: combine the folder of every variant \
                 that was prepared. For a release without {variant}, delete {name} by hand in every checkout (the \
                 release is not published yet), prepare the other variants again, and give publish --without \
                 {variant} when an earlier release was made for it"
            )
        }));
    }
    out
}

/// Why the folder would leave copies of a variant without a release (ROADMAP P3.23): a release before Thoron
/// `thoron` was made for a variant the folder holds no build of, so copies of that variant would be offered
/// nothing by this release, and nothing says that it is meant. `without` names the variants that are left out on
/// purpose (`publish --without`); each must be one an earlier release was made for and the folder does not hold,
/// so that a name written wrongly is not passed over.
///
/// Every earlier release counts, not the newest alone, and nothing remembers a `--without`: a variant that was
/// left out of one release (an urgent release whose other variants follow, a fix while one platform's package
/// cannot be made) is asked for again by the next. Held to the newest release alone, the release after such a
/// one would drop the variant for good without anybody deciding it.
///
/// What the earlier releases were made for is read from the repository's records, as `releases_before_with`
/// reads it for one variant, and not from a manifest a person gives. The record of a halted release counts:
/// copies of it are out and wait for the fix. A record that cannot be read stops the release, and so do a file
/// of the folder that is named for no version (a record copied under another name would be passed over) and a
/// folder of records that cannot be listed: what the earlier releases were made for is not known. A folder
/// without a build record and a version that is none are `publish_problems`' to say.
pub fn left_out_problems(repo: &Path, dist: &Path, thoron: &str, without: &[String]) -> Vec<String> {
    let held = held_variants(dist);
    if held.is_empty() || !is_plain_version(thoron) {
        return Vec::new();
    }
    let unknown = "so what the releases before were made for is not known";
    if records_unlisted(repo) {
        return vec![format!("{FOLDER} cannot be listed, {unknown}")];
    }
    let (mut versions, unnamed) = records_below(repo, Some(thoron));
    versions.sort_by_key(|v| version::thoron_key(v).unwrap_or_default());
    // each variant a release before was made for, with the newest such release
    let mut newest: BTreeMap<String, String> = BTreeMap::new();
    let mut unread: Vec<String> = unnamed
        .iter()
        .map(|file| {
            format!(
                "{FOLDER}/{file} is named for no Thoron version, {unknown}: the folder holds the records of releases \
                 only"
            )
        })
        .collect();
    for version in versions {
        match read(repo, &version) {
            Ok(Some(record)) => newest.extend(record.variants().into_iter().map(|v| (v, version.clone()))),
            Ok(None) => {}
            Err(why) => unread.push(format!(
                "{} {why}, {unknown}: put it right from the repository's history",
                record_name(&version)
            )),
        }
    }
    if !unread.is_empty() {
        return unread;
    }
    let mut out: Vec<String> = newest
        .iter()
        .filter(|(variant, _)| !held.contains(variant) && !without.contains(variant))
        .map(|(variant, version)| {
            format!(
                "Thoron {version} is the newest release made for {variant}, and the folder holds no build of it: \
                 copies of {variant} would be offered nothing by this release. Prepare it and combine it in, or \
                 give --without {variant} when it is left out on purpose"
            )
        })
        .collect();
    for variant in without {
        if held.contains(variant) {
            out.push(format!("--without {variant}: the folder holds a build of it"));
        } else if !newest.contains_key(variant) {
            out.push(format!(
                "--without {variant}: no release before Thoron {thoron} was made for it"
            ));
        }
    }
    out
}

// --- the command line --------------------------------------------------------------------------------------------

const COMMANDS: [(&str, &str); 2] = [
    (
        "record",
        "take the evidence of what a release owes, or say that an item failed",
    ),
    ("check", "print what each release still owes"),
];

fn repo_option() -> Opt {
    Opt::value("--repo")
        .required()
        .help("the repository that holds the records (docs/perf/follow-up) and whose tags are the releases")
}

fn record_parser() -> Parser {
    let mut opts = vec![
        repo_option(),
        Opt::value("--version")
            .required()
            .help("the release's Thoron version (0.1.10)"),
        Opt::value("--variant").help("the variant a soak or a benchmark is of (win-x64-avx2)"),
    ];
    opts.extend(KINDS.iter().map(|kind| Opt::value(kind.option).help(kind.help)));
    opts.extend([
        Opt::value("--failed")
            .metavar("ITEM")
            .help("the item that failed (soak, bench, perf-report, page-load); with --note"),
        Opt::value("--note").help("one line that says what is done about the failed item"),
    ]);
    Parser::new(format!("{PROG} record"), "", opts)
}

fn check_parser() -> Parser {
    Parser::new(
        format!("{PROG} check"),
        "",
        vec![
            repo_option(),
            Opt::value("--version").help("one release only (0.1.10); default: every release"),
        ],
    )
}

/// The program, as its tool's `main`: the exit status.
pub fn main(argv: &[String], out: &mut dyn Write, err: &mut dyn Write) -> i32 {
    main_with(&Hooks::default(), argv, out, err)
}

/// `main` with the outside world of `hooks` (the tests' seam): the repository's tags.
pub fn main_with(hooks: &Hooks, argv: &[String], out: &mut dyn Write, err: &mut dyn Write) -> i32 {
    let commands = COMMANDS
        .iter()
        .map(|(name, help)| Command {
            name,
            help: Some(*help),
            parser: match *name {
                "record" => record_parser(),
                _ => check_parser(),
            },
        })
        .collect();
    let parser = Parser::new(PROG, DOC, Vec::new()).commands(Some("cmd"), true, commands);
    let a = match parser.parse(argv) {
        Ok(a) => a,
        Err(stop) => return stop.write(out, err),
    };
    let done = match a.get("cmd").unwrap_or_default() {
        "record" => record_command(&a, out, err),
        _ => check_command(&a, hooks, out, err),
    };
    match done {
        Ok(code) => code,
        Err(Error::Crash(text)) => {
            // a gate stopped as its Python script did, with a traceback; its last line names the exception
            let _ = writeln!(err, "{text}");
            1
        }
        Err(error) => {
            let _ = writeln!(err, "follow-up: {error}");
            2
        }
    }
}

/// A path given on the command line, as `Path(text)` makes it (an empty one is `.`).
fn path_arg(text: &str) -> PathBuf {
    if text.is_empty() {
        PathBuf::from(".")
    } else {
        PathBuf::from(text)
    }
}

/// `record`: the evidence checked, then the record written. Nothing is written when anything is refused.
fn record_command(a: &Namespace, out: &mut dyn Write, err: &mut dyn Write) -> Result<i32, Error> {
    let repo = path_arg(a.get("--repo").unwrap_or_default());
    let thoron = a.get("--version").unwrap_or_default();
    if !is_plain_version(thoron) {
        return refuse(format!(
            "--version is not a Thoron version of three plain numbers: {}",
            py::repr(thoron)
        ));
    }
    let kinds = kinds_for(thoron);
    if kinds.is_empty() {
        return refuse(format!(
            "Thoron {thoron} owes nothing: the releases before {FOLLOW_UP_SINCE} passed every gate before they were \
             published"
        ));
    }
    let name = record_name(thoron);
    let mut record = match read(&repo, thoron) {
        Ok(Some(record)) => record,
        Ok(None) => {
            return refuse(format!(
                "no {name} in the repository: thoron-release release prepare writes the record with the release, \
                 and nothing else makes one"
            ))
        }
        Err(why) => return refuse(format!("{name} {why}")),
    };
    // evidence of something this release does not owe is said, not passed over
    if let Some(early) = KINDS
        .iter()
        .find(|k| a.get(k.option).is_some() && !kinds.iter().any(|owed| owed.name == k.name))
    {
        return refuse(format!(
            "Thoron {thoron} does not owe {}: the releases from {} on do ({})",
            early.what(),
            early.since,
            early.option
        ));
    }
    let given: Vec<(&'static Kind, PathBuf)> = kinds
        .iter()
        .filter_map(|kind| a.get(kind.option).map(|path| (*kind, path_arg(path))))
        .collect();
    let failed = match a.get("--failed") {
        None => None,
        Some(item) => match kinds.iter().find(|k| k.name == item) {
            Some(kind) => Some(*kind),
            None => {
                return refuse(format!(
                    "--failed names no item of Thoron {thoron} ({}): its items are {}",
                    py::repr(item),
                    kinds.iter().map(|k| k.name).collect::<Vec<_>>().join(", ")
                ))
            }
        },
    };
    let note = a.get("--note").map(str::trim);
    match (failed, note) {
        (Some(_), _) if !given.is_empty() => {
            return refuse("--failed goes alone: give evidence in a call of its own");
        }
        (Some(_), None) => return refuse("--failed needs --note: one line that says what is done about it"),
        (Some(_), Some(note)) if !is_line(note) => {
            return refuse(format!(
                "--note is one line of at most {LONGEST_LINE} characters that says what is done about the failed \
                 item"
            ));
        }
        (None, Some(_)) => return refuse("--note: only with --failed"),
        (None, None) if given.is_empty() => {
            return refuse(format!(
                "nothing to record: give {} or --failed",
                kinds.iter().map(|k| k.option).collect::<Vec<_>>().join(", ")
            ));
        }
        _ => {}
    }
    let asked: Vec<&'static Kind> = given.iter().map(|(kind, _)| *kind).chain(failed).collect();
    let variant = a.get("--variant");
    let named = record.variants();
    match variant {
        Some(variant) if !asked.iter().any(|k| k.per_variant) => {
            return refuse(format!(
                "--variant {variant}: {} is the release's, not a variant's",
                asked.iter().map(|k| k.what()).collect::<Vec<_>>().join(", ")
            ));
        }
        Some(variant) if !named.iter().any(|v| v == variant) => {
            return refuse(format!(
                "{name} names no variant {}: its variants are {}",
                py::repr(variant),
                named.join(", ")
            ));
        }
        None if asked.iter().any(|k| k.per_variant) => {
            return refuse(format!(
                "--variant is needed: {} is measured for each variant ({})",
                asked
                    .iter()
                    .filter(|k| k.per_variant)
                    .map(|k| k.what())
                    .collect::<Vec<_>>()
                    .join(", "),
                named.join(", ")
            ));
        }
        _ => {}
    }
    let of = |kind: &Kind| variant.filter(|_| kind.per_variant);
    let build = record.build.clone();
    // the build's binary of the variant (ROADMAP Q.16); a record made before Q.16 holds none
    let binary = variant.and_then(|v| record.binaries.get(v)).cloned();
    if let (Some(variant), None) = (variant, &binary) {
        let _ = writeln!(
            out,
            "follow-up: note: {name} holds no binary_sha256 of {variant} (it was made before ROADMAP Q.16), so the \
             evidence is not held against the build's binary"
        );
    }
    let release = Release {
        repo: &repo,
        thoron,
        build: &build,
        binary: binary.as_deref(),
        variant,
    };
    let mut problems = Vec::new();
    let mut said = Vec::new();
    for (kind, path) in &given {
        let named = kind.named(of(kind));
        match evidence(kind, &release, path)? {
            Ok(State::Passed { summary, sha256 }) => match record.other_with(kind, of(kind), &sha256) {
                Some(other) => problems.push(format!(
                    "{named}: this file is already the evidence of {other}: each item has evidence of its own"
                )),
                None => {
                    said.push(format!("{named} passed ({summary}; sha256 {sha256})"));
                    record.set(kind, of(kind), State::Passed { summary, sha256 });
                }
            },
            Ok(_) => problems.push(format!("{named}: its evidence gives no state to record")),
            Err(found) => problems.extend(found.into_iter().map(|p| format!("{named}: {p}"))),
        }
    }
    if !problems.is_empty() {
        for problem in &problems {
            let _ = writeln!(err, "follow-up: {problem}");
        }
        let _ = writeln!(out, "follow-up: {} problem(s); nothing was recorded", problems.len());
        return Ok(1);
    }
    if let (Some(kind), Some(note)) = (failed, note) {
        said.push(format!("{} failed: {note}", kind.named(of(kind))));
        record.set(kind, of(kind), State::Failed(note.to_string()));
    }
    record.sort();
    write(&repo, &record)?;
    for line in &said {
        let _ = writeln!(out, "follow-up: Thoron {thoron}: {line}");
    }
    // evidence the release after is compared with takes its place in the repository now, and only now: before
    // it passed it would have been compared with itself
    for (kind, path) in &given {
        if let Some(kept) = kind.kept {
            let to = kept.split('/').fold(repo.clone(), |path, part| path.join(part));
            if let Some(folder) = to.parent() {
                make_dirs(folder)?;
            }
            copy2(&evidence_file(&repo, path), &to)?;
            let _ = writeln!(
                out,
                "follow-up: {kept} is now this run: the release after is compared with it. Commit it with the record"
            );
        }
    }
    let open = record.items.iter().filter(|item| item.open()).count();
    let _ = match open {
        0 => writeln!(
            out,
            "follow-up: {name} is written; Thoron {thoron} owes nothing more. Commit it"
        ),
        n => writeln!(
            out,
            "follow-up: {name} is written; Thoron {thoron} still owes {n} item(s). Commit it"
        ),
    };
    Ok(0)
}

/// Only a missing folder counts as empty. An error partway through the listing can hide a release.
fn checked_records(repo: &Path) -> std::io::Result<Vec<PathBuf>> {
    let entries = match std::fs::read_dir(records_folder(repo)) {
        Ok(entries) => entries,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e),
    };
    let mut paths = Vec::new();
    for entry in entries {
        let entry = entry?;
        if fnmatch(&entry.file_name().to_string_lossy(), "*.json") {
            paths.push(entry.path());
        }
    }
    sort_paths(&mut paths);
    Ok(paths)
}

/// `check`: what each release owes, and the exit status 1 when something is owed.
fn check_command(a: &Namespace, hooks: &Hooks, out: &mut dyn Write, err: &mut dyn Write) -> Result<i32, Error> {
    let repo = path_arg(a.get("--repo").unwrap_or_default());
    let only = a.get("--version");
    if let Some(thoron) = only.filter(|v| !is_plain_version(v)) {
        return refuse(format!(
            "--version is not a Thoron version of three plain numbers: {}",
            py::repr(thoron)
        ));
    }
    let tags = (hooks.release_tags)(&repo).map_err(Error::Release)?;
    // every release that owes anything (a tag without its record is said), and every record the repository holds
    let mut problems = Vec::new();
    let versions = if let Some(only) = only {
        // The one release requested, whether or not it is tagged or has a record yet.
        Vec::from_iter((!kinds_for(only).is_empty()).then(|| only.to_string()))
    } else {
        let mut versions: Vec<String> = version::released(&tags)
            .into_iter()
            .filter(|v| !kinds_for(v).is_empty())
            .collect();
        let records = checked_records(&repo).unwrap_or_else(|_| {
            problems.push(format!(
                "{FOLDER} cannot be listed, so what the releases owe is unknown"
            ));
            Vec::new()
        });
        for path in records {
            let file = name_of(&path);
            match file.strip_suffix(".json").filter(|v| is_plain_version(v)) {
                Some(thoron) => versions.push(thoron.to_string()),
                None => problems.push(format!("{FOLDER}/{file} is named for no Thoron version")),
            }
        }
        versions.sort_by_key(|v| version::thoron_key(v).unwrap_or_default());
        versions.dedup();
        versions
    };
    let mut owed = 0;
    for thoron in &versions {
        let record = match read(&repo, thoron) {
            Ok(Some(record)) => record,
            Ok(None) => {
                problems.push(no_record(thoron));
                continue;
            }
            Err(why) => {
                problems.push(format!("Thoron {thoron}: {} {why}", record_name(thoron)));
                continue;
            }
        };
        let _ = writeln!(out, "Thoron {thoron} (build {}):", record.build);
        for item in &record.items {
            let named = item.named();
            let _ = match &item.state {
                State::Owed => writeln!(out, "    owed    {named}"),
                State::Passed { summary, sha256 } => {
                    writeln!(out, "    passed  {named}: {summary}; sha256 {sha256}")
                }
                State::Failed(note) if note.is_empty() => writeln!(out, "    failed  {named}: no note"),
                State::Failed(note) => writeln!(out, "    failed  {named}: {note}"),
            };
            if item.open() {
                owed += 1;
            }
        }
    }
    for problem in &problems {
        let _ = writeln!(err, "follow-up: {problem}");
    }
    if owed == 0 && problems.is_empty() {
        let _ = writeln!(out, "follow-up: nothing is owed");
        return Ok(0);
    }
    let _ = writeln!(
        out,
        "follow-up: {owed} item(s) owed, {} record(s) missing or not in order",
        problems.len()
    );
    Ok(1)
}
