// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! `thoron-qa-mail update-fuzz`: coverage-guided fuzzing of the updater's readers (ROADMAP S.2, U9): seeds made with
//! thoron-update-manifest and the format of thoron-release's delta, and a timed run of a libFuzzer target. The
//! whole text is [`crate::texts::UPDATE_FUZZ_DOC`].

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::LazyLock;

use regex::Regex;
use serde_json::{json, Value};
use thoron_common::{sha1, sha256};
use thoron_qa::about_updater_states_check::{manifest_error, manifest_value};
use thoron_qa::error::Result;
use thoron_qa::{files, process, py};
use thoron_update_manifest as mf;

pub const URL: &str = "https://github.com/KuchiSofts/thoron/releases/download/v0.1.2/";
pub const FROM: &str = "158.0.8127.3010";
pub const TO: &str = "158.0.8127.6500";
/// An hour before the clock of the manifest fuzzer.
pub const PUBLISHED: i64 = 1795000000 - 3600;
/// The first byte of a manifest seed picks the copy: copies of several kinds, builds and channels.
pub const PICKS: [u8; 7] = [0x00, 0x01, 0x03, 0x05, 0x11, 0x21, 0x41];

/// `_entry(name, size)`.
fn entry(name: &str, size: i64) -> Value {
    json!({"url": format!("{URL}{name}"), "size": size,
           "sha256": sha256::hex(&sha256::digest(name.as_bytes()))})
}

/// `manifests()`: valid manifests of several shapes: full packages, deltas, both kinds, several builds, critical.
pub fn manifests() -> Result<Vec<Vec<u8>>> {
    let mut out = vec![mf::example()];
    let shapes = [
        json!({"win-x64-avx2": {"installed": {"full": entry("i.exe", 104857600)}}}),
        json!({"win-x64-avx2": {"installed": {"full": entry("i.exe", 104857600),
                                              "deltas": {FROM: entry("d.delta", 9437184)}},
                                "portable": {"full": entry("p.zip", 157286400),
                                             "deltas": {FROM: entry("pd.delta", 8388608)}}}}),
        json!({"win-x64-sse4": {"portable": {"full": entry("s.zip", 150000000)}},
               "win-arm64-armv8": {"installed": {"full": entry("a.exe", 99000000)}},
               "linux-x64-avx2": {"portable": {"full": entry("l.tar.xz", 120000000)}}}),
    ];
    let hosts = mf::Hosts::new(&["github.com"]).map_err(manifest_error)?;
    for (i, packages) in shapes.iter().enumerate() {
        for channel in ["stable", "beta"] {
            let new = mf::NewManifest {
                channel: channel.into(),
                version: TO.into(),
                thoron_version: "0.1.2".into(),
                critical: (i % 2 == 1).into(),
                min_updater_version: "158.0.8127.3000".into(),
                packages: manifest_value(packages),
                published: PUBLISHED,
                valid_days: mf::DEFAULT_VALID_DAYS,
                previous: None,
            };
            out.push(mf::build(&new, &hosts).map_err(manifest_error)?);
        }
    }
    Ok(out)
}

/// `delta_lists()`: a delta's file list (delta.json) with one, two and three files.
pub fn delta_lists() -> Vec<Vec<u8>> {
    let sha = "0123456789abcdef".repeat(4);
    let files = [
        json!({"path": "thoron.dll", "size": 200000000, "sha256": sha, "how": "patch",
               "from_path": "thoron.dll", "from_sha256": sha}),
        json!({"path": "Locales/de.pak", "size": 400000, "sha256": sha, "how": "same",
               "from_path": "Locales/de.pak", "from_sha256": sha}),
        json!({"path": "Installer/setup.exe", "size": 3000000, "sha256": sha, "how": "whole"}),
    ];
    [1, 2, 3]
        .iter()
        .map(|n| {
            let list = json!({"format": 1, "from": FROM, "to": TO, "files": files[..*n].to_vec()});
            py::dumps_indent(&list, 1).into_bytes()
        })
        .collect()
}

/// `write_seeds(out)`: the seeds written as `seed-<sha1>` into `out/manifest` and `out/delta_list`; how many of
/// each.
pub fn write_seeds(out: &Path) -> Result<Value> {
    files::mkdir(&out.join("manifest"), true, true)?;
    files::mkdir(&out.join("delta_list"), true, true)?;
    let (mut manifests_written, mut lists_written) = (0, 0);
    for data in manifests()? {
        for pick in PICKS {
            let mut seed = vec![pick];
            seed.extend_from_slice(&data);
            let name = format!("seed-{}", sha1::hex(&sha1::digest(&seed)));
            std::fs::write(out.join("manifest").join(name), &seed)?;
            manifests_written += 1;
        }
    }
    for data in delta_lists() {
        let name = format!("seed-{}", sha1::hex(&sha1::digest(&data)));
        std::fs::write(out.join("delta_list").join(name), &data)?;
        lists_written += 1;
    }
    Ok(json!({"manifest": manifests_written, "delta_list": lists_written}))
}

static DONE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"Done (\d+) runs in (\d+) second").expect("a pattern"));
static COV: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\bcov: (\d+) ft: (\d+)").expect("a pattern"));

/// What a libFuzzer run says of itself.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Found {
    pub runs: Option<i64>,
    pub seconds: Option<i64>,
    pub coverage: Option<i64>,
    pub features: Option<i64>,
    pub findings: Vec<String>,
    pub error: bool,
    pub exit: Option<i64>,
    pub wall_seconds: Option<i64>,
}

/// The names in `folder` that `pattern*` matches, sorted (Windows' names in any case, as pathlib globs them there).
fn glob(folder: &Path, prefix: &str) -> Vec<String> {
    let Ok(entries) = std::fs::read_dir(folder) else {
        return Vec::new();
    };
    let mut names: Vec<String> = entries
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| {
            if cfg!(windows) {
                n.to_lowercase().starts_with(prefix)
            } else {
                n.starts_with(prefix)
            }
        })
        .collect();
    names.sort();
    names
}

/// `summary(log, artifacts)`: inputs run, coverage reached, crashes written.
pub fn summary(log: &str, artifacts: &Path) -> Found {
    let done = DONE.captures_iter(log).last();
    let cov = COV.captures_iter(log).last();
    let mut findings = Vec::new();
    for prefix in ["crash-", "leak-", "timeout-", "oom-"] {
        findings.extend(glob(artifacts, prefix));
    }
    Found {
        runs: done.as_ref().and_then(|m| py::int(&m[1])),
        seconds: done.as_ref().and_then(|m| py::int(&m[2])),
        coverage: cov.as_ref().and_then(|m| py::int(&m[1])),
        features: cov.as_ref().and_then(|m| py::int(&m[2])),
        findings,
        error: log.contains("ERROR: AddressSanitizer") || log.contains("==ERROR"),
        exit: None,
        wall_seconds: None,
    }
}

fn shown(n: Option<i64>) -> String {
    n.map(|n| n.to_string()).unwrap_or_else(|| "None".into())
}

/// `report(name, found)`: the run's verdict (NOT RUN, CLEAN or FOUND) and what it reached.
pub fn report(name: &str, found: &Found) -> String {
    let verdict = if found.runs.is_none_or(|runs| runs == 0) {
        "NOT RUN"
    } else if found.findings.is_empty() && !found.error {
        "CLEAN"
    } else {
        "FOUND"
    };
    let mut lines = vec![
        format!("{name}: {verdict}"),
        format!("- inputs run: {} in {} s", shown(found.runs), shown(found.seconds)),
        format!(
            "- coverage: {} edges, {} features",
            shown(found.coverage),
            shown(found.features)
        ),
    ];
    lines.extend(found.findings.iter().map(|f| format!("- finding: {f}")));
    lines.join("\n") + "\n"
}

/// The fuzzer's command line.
pub fn command(fuzzer: &Path, corpus: &Path, dictionary: Option<&Path>, seconds: i64, artifacts: &Path) -> Vec<String> {
    let mut command = vec![
        fuzzer.display().to_string(),
        corpus.display().to_string(),
        format!("-max_total_time={seconds}"),
        format!("-artifact_prefix={}\\", artifacts.display()),
        "-print_final_stats=1".into(),
        "-timeout=10".into(),
        "-rss_limit_mb=2048".into(),
        "-max_len=65536".into(),
    ];
    if let Some(dictionary) = dictionary {
        command.push(format!("-dict={}", dictionary.display()));
    }
    command
}

/// `run(fuzzer, corpus, dictionary, seconds, artifacts)`: the target run for a time; what it says, and its log.
pub fn run(
    fuzzer: &Path,
    corpus: &Path,
    dictionary: Option<&Path>,
    seconds: i64,
    artifacts: &Path,
) -> Result<(Found, String)> {
    files::mkdir(artifacts, true, true)?;
    let args = command(fuzzer, corpus, dictionary, seconds, artifacts);
    let started = py::monotonic();
    let done = process::run(Command::new(&args[0]).args(&args[1..]), Some((seconds + 600) as f64))?;
    let text = |bytes: &[u8]| files::universal_newlines(&String::from_utf8_lossy(bytes));
    let log = text(&done.stdout) + &text(&done.stderr);
    let mut found = summary(&log, artifacts);
    found.exit = Some(done.code);
    found.wall_seconds = Some(py::round(py::monotonic() - started, 0) as i64);
    Ok((found, log))
}

/// The command line of `run`, as read.
pub struct RunArgs {
    pub fuzzer: PathBuf,
    pub corpus: PathBuf,
    pub dictionary: Option<PathBuf>,
    pub seconds: i64,
    pub artifacts: PathBuf,
    pub log: Option<PathBuf>,
    pub md: Option<PathBuf>,
}

/// `seeds --out <folder>`.
pub fn main_seeds(out_folder: &Path, out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    match write_seeds(out_folder) {
        Ok(count) => {
            let _ = writeln!(out, "{}", py::dumps(&count));
            0
        }
        Err(e) => crate::common::ended(err, &e),
    }
}

/// `run ...`: the report printed (and written into `--md`); 0 only for a clean run.
pub fn main_run(a: &RunArgs, out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    let (found, log) = match run(&a.fuzzer, &a.corpus, a.dictionary.as_deref(), a.seconds, &a.artifacts) {
        Ok(done) => done,
        Err(e) => return crate::common::ended(err, &e),
    };
    if let Some(path) = &a.log {
        if let Err(e) = files::write_text(path, &log) {
            return crate::common::ended(err, &e.into());
        }
    }
    let stem = a
        .fuzzer
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    let text = report(&stem, &found);
    let _ = writeln!(out, "{text}");
    if let Some(path) = &a.md {
        if let Err(e) = files::write_text_newline(path, &text, "\n") {
            return crate::common::ended(err, &e.into());
        }
    }
    let verdict = text.split_once(": ").map(|(_, rest)| rest).unwrap_or("");
    if verdict.starts_with("CLEAN") {
        0
    } else {
        1
    }
}
