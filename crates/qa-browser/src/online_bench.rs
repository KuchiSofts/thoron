// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! `thoron-qa-browser online-bench`: the online benchmark suites (ROADMAP Q.1), Speedometer 3.0, JetStream 2.1 and
//! MotionMark 1.3.1 from browserbench.org, in a real window, each run with a throwaway profile of its own.

use std::io::Write;
use std::path::{Path, PathBuf};

use regex::Regex;
use thoron_common::pyjson::{json, Map, Value};
use thoron_qa::adblock_site_switch_check::devtools_port;
use thoron_qa::cdp::WebSocket;
use thoron_qa::error::{Error, Result};
use thoron_qa::setting::Setting;
use thoron_qa::{files, py};

use crate::util;

/// The module's docstring: the help of `thoron-qa-browser online-bench`.
pub const DOC: &str = r#"The online benchmark suites (ROADMAP Q.1): Speedometer 3.0, JetStream 2.1 and MotionMark 1.3.1, as published on
browserbench.org, in a real window on the screen (they measure frames as a person sees them), each with a
throwaway profile of its own.

    speedometer3   ?startAutomatically=true; the score is #result-number (runs per minute, higher is better)
    jetstream2     JetStream.start() once its Start button is there; the score is the one in #result-summary
                   (higher is better); never ?report=true, which posts the results to the site
    motionmark     benchmarkController.startBenchmark(); the score is #results-score (higher is better)

This is an online measurement: the pages come from browserbench.org; nothing is sent but the requests for them.
Run nothing else on the PC meanwhile (the numbers are only comparable between quiet runs).

A setting under test (ROADMAP Q.15): --setting <file> starts every run with the switches of a file of
tools/qa/settings and writes its preferences into the run's new profile first; --switch adds switches of one's
own. Both are recorded in the result under "setting".
    thoron-qa-browser online-bench --browser <out>\thoron.exe --label "Thoron 158" --work <scratch dir>
        [--runs 3] [--suite speedometer3 --suite jetstream2 --suite motionmark] [--json <file>]
        [--setting tools/qa/settings/<name>.json]
"#;

/// A window that another window covers, or that is not in front, is slowed down by Chromium (fewer frames,
/// slower timers): the suites, which count frames, would then measure the desktop. These keep every run the same.
pub const KEEP_RENDERING: [&str; 4] = [
    "--disable-backgrounding-occluded-windows",
    "--disable-renderer-backgrounding",
    "--disable-background-timer-throttling",
    "--disable-features=CalculateNativeWinOcclusion",
];

/// One suite: its address, what starts it (None: it starts by itself), what reads its score, and how long it may
/// take.
pub struct Suite {
    pub url: &'static str,
    pub start: Option<&'static str>,
    pub done: &'static str,
    pub minutes: i64,
    /// What the page shows of its progress, added to the message when no score comes (None: nothing to add).
    pub progress: Option<&'static str>,
}

/// The suites, in the order they run by default.
pub const SUITES: [(&str, Suite); 3] = [
    (
        "speedometer3",
        Suite {
            url: "https://browserbench.org/Speedometer3.0/?startAutomatically=true",
            start: None,
            done: "(() => { const s = document.getElementById('summary'); const n = document.getElementById(\
                   'result-number'); return s && n && getComputedStyle(s).display !== 'none' && n.textContent.trim() \
                   ? n.textContent.trim() : ''; })()",
            minutes: 12,
            progress: None,
        },
    ),
    (
        "jetstream2",
        Suite {
            url: "https://browserbench.org/JetStream2.1/",
            // started only once its own "Start Test" button is there (its resources are loaded); never with
            // ?report=true, which would post the results to the site
            start: Some(
                "document.querySelector('#status a.button') && typeof JetStream !== 'undefined' ? \
                 (JetStream.start(), 'started') : ''",
            ),
            done: "(() => { const r = document.querySelector('#result-summary .score'); return r && r.textContent.\
                   trim() ? r.textContent.trim() : ''; })()",
            minutes: 20,
            // what the status line says ("Loading 12 of 64" before the start), the test that runs and every test
            // that failed (a failed test stops the suite)
            progress: Some(
                "[document.getElementById('status')?.textContent.trim()].concat([...document.querySelectorAll(\
                 '#results .benchmark')].filter(e => e.classList.contains(\
                 'benchmark-running') || e.querySelector('.score')?.textContent === 'error').map(e => e.id.slice(10) + \
                 (e.querySelector('.score')?.textContent === 'error' ? ' failed' : ' running'))).filter(t => t).join(', ')",
            ),
        },
    ),
    (
        "motionmark",
        Suite {
            url: "https://browserbench.org/MotionMark1.3.1/",
            start: Some(
                "typeof benchmarkController !== 'undefined' ? (benchmarkController.startBenchmark(), 'started') : ''",
            ),
            done: "(() => { const r = document.getElementById('results-score'); return r && r.textContent.trim() && \
                   /[0-9]/.test(r.textContent) ? r.textContent.trim() : ''; })()",
            minutes: 20,
            progress: None,
        },
    ),
];

/// The names of the suites, sorted (the choices of --suite).
pub const SUITE_NAMES: [&str; 3] = ["jetstream2", "motionmark", "speedometer3"];

/// The suite of that name.
pub fn suite(name: &str) -> Result<&'static Suite> {
    SUITES
        .iter()
        .find(|(n, _)| *n == name)
        .map(|(_, s)| s)
        .ok_or_else(|| Error::key(name))
}

/// The score in what a suite shows: the first number (a "± ..." after it is left out).
pub fn score_of(text: &str) -> Option<f64> {
    static NUMBER: std::sync::OnceLock<Regex> = std::sync::OnceLock::new();
    let number = NUMBER.get_or_init(|| Regex::new(r"\d+(?:\.\d+)?").expect("the pattern is valid"));
    // a comma groups thousands
    let plain = text.replace(',', "");
    number.find(&plain).and_then(|m| m.as_str().parse().ok())
}

/// `score_of(value or "")` of what the page gave: the score in a text; what is not a text is Python's
/// AttributeError ("'float' object has no attribute 'replace'").
fn score_of_value(value: Value) -> Result<Option<f64>> {
    match &py::or_else(value, json!("")) {
        Value::Str(text) => Ok(score_of(&text.to_string_lossy())),
        other => Err(Error::Attribute(format!(
            "'{}' object has no attribute 'replace'",
            other.type_name()
        ))),
    }
}

/// One run of a suite on the build as it ships; its score. [`Error::Runtime`] when it could not be started or gave
/// no score in time.
pub fn run_suite(browser: &Path, name: &str, work: &Path) -> Result<f64> {
    run_suite_with(browser, name, work, &Setting::default())
}

/// The command line of a suite's browser, before its setting.
pub(crate) fn suite_args(browser: &Path, profile: &Path, url: &str) -> Vec<String> {
    let mut args = vec![
        util::text(browser),
        format!("--user-data-dir={}", util::text(profile)),
        "--no-first-run".into(),
        "--no-default-browser-check".into(),
        "--disable-background-networking".into(),
        "--disable-component-update".into(),
        "--disable-extensions".into(),
    ];
    args.extend(KEEP_RENDERING.iter().map(|s| s.to_string()));
    args.extend([
        "--window-position=40,40".into(),
        "--window-size=1280,900".into(),
        "--remote-debugging-port=0".into(),
        url.into(),
    ]);
    args
}

/// An error when the browser would read a flags file, or `setting` would give it a switch twice; checked before
/// anything starts.
pub fn check_setting(browser: &Path, setting: &Setting) -> Result<()> {
    thoron_qa::setting::refuse_flags_files(browser)?;
    setting
        .args(&suite_args(browser, Path::new("profile"), "about:blank"))
        .map(|_| ())
}

/// One run of a suite with a setting under test; its score.
pub fn run_suite_with(browser: &Path, name: &str, work: &Path, setting: &Setting) -> Result<f64> {
    let suite = suite(name)?;
    let profile = files::mkdtemp(&format!("{name}-"), work)?;
    // joined with KEEP_RENDERING's --disable-features: Chromium reads only the last of a switch given twice
    let args = setting
        .write_prefs(&profile, "Default")
        .and_then(|()| setting.args(&suite_args(browser, &profile, suite.url)));
    let args = match args {
        Ok(args) => args,
        Err(e) => {
            files::rmtree(&profile);
            return Err(e);
        }
    };
    let mut proc = util::start(&args)?;
    let mut port = None;
    let result = (|| -> Result<f64> {
        let found = devtools_port(&profile)?;
        port = Some(found);
        let mut ws = util::first_page(found)?;
        let measured = (|| -> Result<f64> {
            let end = py::monotonic() + 60.0;
            if let Some(start) = suite.start {
                // the page loads, then the suite is started
                let mut started = false;
                while py::monotonic() < end {
                    let got = util::evaluate(&mut ws, start)?;
                    if py::eq(&util::result_value(&got)?, &json!("started")) {
                        started = true;
                        break;
                    }
                    py::sleep(1.0);
                }
                if !started {
                    return Err(Error::Runtime(with_progress(
                        format!("{name} could not be started"),
                        &mut ws,
                        suite,
                    )));
                }
            }
            let end = py::monotonic() + suite.minutes as f64 * 60.0;
            while py::monotonic() < end {
                py::sleep(5.0);
                let got = util::evaluate(&mut ws, suite.done)?;
                if let Some(value) = score_of_value(util::result_value(&got)?)? {
                    return Ok(value);
                }
                // a test that throws stops the whole suite: no use waiting out the minutes
                if suite.progress.is_some() {
                    let shown = with_progress(String::new(), &mut ws, suite);
                    if shown.contains(" failed") {
                        return Err(Error::Runtime(format!("{name} stopped at a test that failed{shown}")));
                    }
                }
            }
            Err(Error::Runtime(with_progress(
                format!("{name} gave no score within {} minutes", suite.minutes),
                &mut ws,
                suite,
            )))
        })();
        ws.close();
        measured
    })();
    // a browser that does not close is ended, so the next run never measures beside it
    if util::close_or_stop(port, &mut proc, &profile).is_err() {
        thoron_qa::bench::stop(&mut proc, &profile);
    }
    files::rmtree(&profile);
    result
}

/// `message`, with what the page shows of the suite's progress when it has a way to say it. Best effort: a page that
/// no longer answers adds nothing.
fn with_progress(mut message: String, ws: &mut WebSocket, suite: &Suite) -> String {
    if let Some(progress) = suite.progress {
        if let Ok(shown) = util::evaluate(ws, progress).and_then(|got| util::result_value(&got)) {
            if let Some(shown) = shown.as_str().filter(|s| !s.is_empty()) {
                message.push_str(&format!(" (the page shows: {shown})"));
            }
        }
    }
    message
}

/// The median of the runs, how far they spread around it (percent), their number and the values.
pub fn summarise(values: &[f64]) -> Map {
    let middle = py::median(values);
    let spread = if middle != 0.0 {
        100.0 * py::range(values) / middle
    } else {
        0.0
    };
    let mut out = Map::new();
    out.insert("median".into(), json!(py::round(middle, 2)));
    out.insert("spread_pct".into(), json!(py::round(spread, 1)));
    out.insert("runs".into(), json!(values.len()));
    out.insert(
        "values".into(),
        Value::List(values.iter().map(|v| json!(py::round(*v, 2))).collect()),
    );
    out
}

/// The command line.
pub struct Options {
    pub browser: PathBuf,
    pub label: String,
    pub work: PathBuf,
    pub runs: i64,
    /// --suite, each time it was given (empty: all three).
    pub suites: Vec<String>,
    pub json: Option<PathBuf>,
    /// The setting under test, with the --switch switches (none: the build as it ships).
    pub setting: Setting,
}

/// `main()`: every run of every suite, the summary printed (and written to --json); the exit code.
pub fn main(a: &Options, out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    if let Err(e) = check_setting(&a.browser, &a.setting).and_then(|()| Ok(std::fs::create_dir_all(&a.work)?)) {
        return util::complain(err, &e);
    }
    let mut results = Map::new();
    results.insert("browser".into(), json!(a.label));
    if let Some(setting) = a.setting.record() {
        results.insert("setting".into(), setting);
    }
    let names: Vec<String> = if a.suites.is_empty() {
        SUITES.iter().map(|(n, _)| n.to_string()).collect()
    } else {
        a.suites.clone()
    };
    for name in &names {
        let mut values = Vec::new();
        for n in 0..a.runs.max(0) {
            match run_suite_with(&a.browser, name, &a.work, &a.setting) {
                Ok(value) => {
                    values.push(value);
                    let _ = writeln!(out, "{name} run {}: {}", n + 1, py::format_g(value));
                    let _ = out.flush();
                }
                Err(Error::Runtime(text)) => {
                    let _ = writeln!(err, "{name} run {}: {text}", n + 1);
                    let _ = err.flush();
                }
                Err(e) => return util::complain(err, &e),
            }
        }
        if !values.is_empty() {
            results.insert(name.clone().into(), Value::Map(summarise(&values)));
        }
    }
    let text = py::dumps_indent(&Value::Map(results.clone()), 1);
    if let Some(path) = &a.json {
        if let Err(e) = files::write_text(path, &format!("{text}\n")) {
            return util::complain(err, &e.into());
        }
    }
    let _ = writeln!(out, "{text}");
    if names.iter().all(|name| results.contains_key(name)) {
        0
    } else {
        1
    }
}
