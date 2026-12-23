// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The program as a person runs it: its commands, their help, and the refusals that come before anything is
//! started (no browser is ever started here).

use std::path::PathBuf;
use std::process::{Command, Output};

const PROGRAM: &str = env!("CARGO_BIN_EXE_thoron-qa-browser");

const COMMANDS: [(&str, &str); 12] = [
    ("online-bench", "The online benchmark suites (ROADMAP Q.1)"),
    ("soak", "Memory-leak soak test (ROADMAP Q.4)"),
    ("sandbox-check", "Sandbox verification for a release (ROADMAP S.5)"),
    ("codec-check", "Video plays, with a picture and without dropped frames"),
    (
        "video-check",
        "Video and audio in Thoron: every common format played for real",
    ),
    ("safe-browsing-check", "Phishing and malware test pages are blocked"),
    ("credits-check", "chrome://credits lists what Thoron is built from"),
    ("glic-check", "Chromium's Gemini plumbing is not loaded or shown"),
    (
        "language-detect-check",
        "A page's language is found without a download from Google",
    ),
    ("cookie-persistence-check", "Sign-ins survive restarts and updates"),
    ("site-crash-check", "Does a site crash the browser's page"),
    ("password-check", "Passwords are saved, kept and filled in again"),
];

fn run(args: &[&str]) -> Output {
    Command::new(PROGRAM).args(args).output().unwrap()
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

/// A folder for one test, removed afterwards.
struct Temp(PathBuf);

impl Temp {
    fn new(name: &str) -> Temp {
        let path = std::env::temp_dir()
            .join("thoron-qa-browser-cli")
            .join(format!("{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).unwrap();
        Temp(path)
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn without_a_command_it_says_what_there_is() {
    let out = run(&[]);
    assert_eq!(out.status.code(), Some(2));
    let usage = text(&out.stderr);
    for (command, _) in COMMANDS {
        assert!(usage.contains(&format!("    {command} ")), "{command}");
    }
    assert!(!usage.contains(".py"), "{usage}");
    assert_eq!(run(&["nothing"]).status.code(), Some(2));
    assert_eq!(run(&["--help"]).status.code(), Some(0));
}

#[test]
fn each_command_has_the_python_checks_help() {
    for (command, words) in COMMANDS {
        let out = run(&[command, "-h"]);
        assert_eq!(out.status.code(), Some(0), "{command}");
        let help = text(&out.stdout);
        assert!(help.contains(words), "{command}: {help}");
        assert!(
            !help.contains("py -3 -I tools/qa/"),
            "{command}: its command lines name this program"
        );
        assert!(help.contains(&format!("    thoron-qa-browser {command} ")), "{command}");
        assert!(
            help.starts_with(&format!("usage: thoron-qa-browser {command} [-h]")),
            "{command}"
        );
    }
    // the underscore names of the Python files are taken too
    assert_eq!(run(&["site_crash_check", "-h"]).status.code(), Some(0));
}

#[test]
fn a_missing_argument_is_refused_before_anything_starts() {
    for (command, _) in COMMANDS {
        let out = run(&[command]);
        assert_eq!(out.status.code(), Some(2), "{command}");
        assert!(
            text(&out.stderr).contains("error: the following arguments are required: "),
            "{command}"
        );
    }
    let out = run(&["online-bench", "--browser", "b", "--work", "w", "--suite", "octane"]);
    assert_eq!(out.status.code(), Some(2));
    assert!(text(&out.stderr)
        .contains("argument --suite: invalid choice: 'octane' (choose from jetstream2, motionmark, speedometer3)"));
}

#[test]
fn the_soak_test_reads_lengths_of_time_and_wants_positive_limits() {
    let out = run(&["soak", "--browser", "b", "--work", "w", "--duration", "0"]);
    assert_eq!(out.status.code(), Some(2));
    let said = text(&out.stderr);
    assert!(said.starts_with("usage: thoron-qa-browser soak [-h] --browser BROWSER --work WORK"));
    assert!(said.ends_with("thoron-qa-browser soak: error: argument --duration: invalid seconds value: '0'\n"));
    // argparse reads a length as it comes to it, before it looks for the required options
    let out = run(&["soak", "--settle", "5x"]);
    assert_eq!(out.status.code(), Some(2));
    assert!(
        text(&out.stderr).ends_with("thoron-qa-browser soak: error: argument --settle: invalid seconds value: '5x'\n")
    );
    for limit in [["--tabs", "0"], ["--threshold", "0"]] {
        let out = run(&["soak", "--browser", "b", "--work", "w", limit[0], limit[1]]);
        assert_eq!(out.status.code(), Some(2));
        assert!(text(&out.stderr).ends_with("error: --tabs and --threshold must be positive\n"));
    }
}

#[test]
fn the_soak_test_refuses_a_run_too_short_for_its_samples_before_it_makes_anything() {
    let work = std::env::temp_dir().join(format!("thoron-soak-refused-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&work);
    // an hour with the default of a sample each 5 minutes: 13 samples, 20 are needed
    let out = run(&[
        "soak",
        "--browser",
        "b",
        "--work",
        work.to_str().unwrap(),
        "--duration",
        "1h",
    ]);
    assert_eq!(out.status.code(), Some(2));
    let said = text(&out.stderr);
    assert!(said.starts_with("usage: thoron-qa-browser soak [-h] --browser BROWSER --work WORK"));
    assert!(said.ends_with(
        "thoron-qa-browser soak: error: --duration and --interval allow 13 settled sample(s) at most, 20 are needed: \
         run longer, or with a shorter --interval (a run of 1 h takes them with --interval 2m)\n"
    ));
    assert!(!work.exists(), "nothing was made");
}

#[test]
fn the_codec_check_without_clips_starts_nothing() {
    let tmp = Temp::new("codec");
    let media = tmp.0.join("media");
    std::fs::create_dir(&media).unwrap();
    let out = Command::new(PROGRAM)
        .args(["codec-check", "--browser", "no-browser.exe", "--work"])
        .arg(tmp.0.join("work"))
        .arg("--media")
        .arg(&media)
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1));
    assert_eq!(
        text(&out.stdout),
        "CODEC CHECK: FAILED (no clips in --media; --make-media writes them)\n"
    );
    assert!(tmp.0.join("work").is_dir());
}

#[test]
fn the_video_check_needs_ffmpeg() {
    let tmp = Temp::new("video");
    let out = Command::new(PROGRAM)
        .args(["video-check", "--browser", "no-browser.exe", "--work"])
        .arg(tmp.0.join("work"))
        .env("PATH", "")
        .current_dir(&tmp.0)
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1));
    assert_eq!(
        text(&out.stdout),
        "video check: ffmpeg is needed to make the test clips\n"
    );
    assert!(!tmp.0.join("work").exists());
}

#[test]
#[cfg(not(windows))]
fn the_sandbox_check_is_not_run_where_it_cannot_judge() {
    let tmp = Temp::new("sandbox");
    let work = tmp.0.join("work");
    let out = Command::new(PROGRAM)
        .args(["sandbox-check", "--browser", "no-browser"])
        .arg("--work")
        .arg(&work)
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(2));
    assert!(text(&out.stdout).starts_with("SANDBOX CHECK: NOT RUN"));
    assert!(!work.exists());
}

#[test]
fn a_setting_under_test_is_checked_before_anything_starts() {
    let tmp = Temp::new("setting");
    let bad = tmp.0.join("bad.json");
    std::fs::write(&bad, r#"{"name": "bad", "switches": ["--remote-debugging-port=9222"]}"#).unwrap();
    let good = tmp.0.join("good.json");
    std::fs::write(&good, r#"{"name": "good", "switches": ["--disable-quic"]}"#).unwrap();
    let (bad, good) = (bad.to_str().unwrap(), good.to_str().unwrap());
    let sites = tmp.0.join("sites.txt");
    std::fs::write(&sites, "https://example.com/\n").unwrap();
    let sites_file = sites.to_str().unwrap();
    for command in [
        &["online-bench", "--browser", "b.exe", "--work", "w", "--setting", bad][..],
        &["soak", "--browser", "b.exe", "--work", "w", "--setting", bad],
        &[
            "codec-check",
            "--browser",
            "b.exe",
            "--work",
            "w",
            "--media",
            "m",
            "--setting",
            bad,
        ],
        &[
            "page-load",
            "record",
            "--browser",
            "b.exe",
            "--sites",
            sites_file,
            "--archive",
            "a",
            "--work",
            "w",
            "--setting",
            bad,
        ],
    ] {
        let out = run(command);
        assert_eq!(out.status.code(), Some(2), "{command:?}");
        assert!(
            text(&out.stderr).contains("the harness gives --remote-debugging-port itself"),
            "{command:?}: {}",
            text(&out.stderr)
        );
    }
    let page_load = |setting: String| {
        run(&[
            "page-load",
            "run",
            "--browser",
            "Thoron=b.exe",
            "--sites",
            sites.to_str().unwrap(),
            "--online",
            "--work",
            "w",
            "--setting",
            &setting,
        ])
    };
    for (setting, said) in [
        (format!("Chrome={good}"), "name a --browser label, once"),
        (
            format!("Thoron={bad}"),
            "the harness gives --remote-debugging-port itself",
        ),
        (good.to_string(), "write label=file"),
    ] {
        let out = page_load(setting.clone());
        assert_eq!(out.status.code(), Some(2), "{setting}");
        assert!(text(&out.stderr).contains(said), "{setting}: {}", text(&out.stderr));
    }
}

/// The program run with `APPDATA` and `XDG_CONFIG_HOME` in `dir`, so no flags file of this PC is read.
fn run_in(dir: &std::path::Path, args: &[&str]) -> Output {
    Command::new(PROGRAM)
        .args(args)
        .env("APPDATA", dir.join("appdata"))
        .env("XDG_CONFIG_HOME", dir.join("config"))
        .output()
        .unwrap()
}

#[test]
fn a_flags_file_or_a_switch_given_twice_stops_a_run_before_anything_starts() {
    let tmp = Temp::new("flags");
    let app = tmp.0.join("app");
    std::fs::create_dir_all(&app).unwrap();
    std::fs::create_dir_all(tmp.0.join("config").join("thoron")).unwrap();
    let browser = app.join("thoron.exe");
    let browser = browser.to_str().unwrap();
    // a second program with no flags file beside it, so each side of update-perf is checked on its own
    let other = tmp.0.join("other").join("thoron.exe");
    let other = other.to_str().unwrap();
    let sites = tmp.0.join("sites.txt");
    std::fs::write(&sites, "https://example.com/\n").unwrap();
    let sites = sites.to_str().unwrap();
    let twice = tmp.0.join("twice.json");
    std::fs::write(&twice, r#"{"name": "twice", "switches": ["--no-first-run=0"]}"#).unwrap();
    let twice = twice.to_str().unwrap();
    let work = tmp.0.join("work");
    let w = work.to_str().unwrap();
    let label = format!("A={browser}");
    let with_twice = format!("A={twice}");
    let update_perf = |before, after| {
        vec![
            "update-perf",
            "run",
            "--before",
            before,
            "--after",
            after,
            "--before-label",
            "a",
            "--after-label",
            "b",
            "--work",
            w,
            "--out",
            w,
        ]
    };
    let runs: [Vec<&str>; 7] = [
        vec!["soak", "--browser", browser, "--work", w],
        vec![
            "page-load",
            "run",
            "--browser",
            &label,
            "--sites",
            sites,
            "--online",
            "--work",
            w,
        ],
        vec![
            "page-load",
            "record",
            "--browser",
            browser,
            "--sites",
            sites,
            "--archive",
            w,
            "--work",
            w,
        ],
        vec!["online-bench", "--browser", browser, "--work", w, "--runs", "1"],
        vec!["codec-check", "--browser", browser, "--work", w, "--media", w],
        update_perf(browser, other),
        update_perf(other, browser),
    ];
    // a setting that gives a switch the tool gives too, with another value
    for args in &runs[..5] {
        let mut args = args.clone();
        match args[0] {
            "page-load" if args[1] == "run" => args.extend(["--setting", &with_twice]),
            _ => args.extend(["--setting", twice]),
        }
        let out = run_in(&tmp.0, &args);
        assert_ne!(out.status.code(), Some(0), "{args:?}");
        assert!(
            text(&out.stderr).contains("would be given --no-first-run twice"),
            "{args:?}: {}",
            text(&out.stderr)
        );
        assert!(!work.exists(), "{args:?}");
    }
    // a flags file the browser would read: beside it on Windows, in $XDG_CONFIG_HOME/thoron on Linux
    let file = if cfg!(windows) {
        app.join("thoron-flags.conf")
    } else {
        tmp.0.join("config").join("thoron").join("thoron-flags.conf")
    };
    std::fs::write(&file, "--no-sandbox\n").unwrap();
    for args in &runs {
        let out = run_in(&tmp.0, args);
        assert_ne!(out.status.code(), Some(0), "{args:?}");
        assert!(
            // the file name only: the tool names the long path, the runner's TEMP can be an 8.3 short one
            text(&out.stderr).contains("thoron-flags.conf exists"),
            "{args:?}: {}",
            text(&out.stderr)
        );
        assert!(!work.exists(), "{args:?}");
    }
}

#[test]
fn the_release_speed_report_takes_no_switches() {
    let out = run(&[
        "update-perf",
        "run",
        "--before",
        "a.exe",
        "--after",
        "b.exe",
        "--before-label",
        "a",
        "--after-label",
        "b",
        "--work",
        "w",
        "--out",
        "o.md",
        "--switch=--disable-quic",
    ]);
    assert_eq!(out.status.code(), Some(2));
    assert!(
        text(&out.stderr).contains("unrecognized arguments: --switch=--disable-quic"),
        "{}",
        text(&out.stderr)
    );
}

#[test]
fn a_follow_link_list_with_one_address_is_refused_and_names_the_line() {
    let tmp = Temp::new("follow-link");
    let sites = tmp.0.join("sites.txt");
    std::fs::write(&sites, "https://example.com/\n").unwrap();
    let out = run(&[
        "page-load",
        "run",
        "--browser",
        "Thoron=b.exe",
        "--sites",
        sites.to_str().unwrap(),
        "--online",
        "--work",
        "w",
        "--follow-link",
    ]);
    assert_eq!(out.status.code(), Some(2));
    let said = text(&out.stderr);
    assert!(
        said.contains("sites.txt: line 1: write a page and the page it links to"),
        "{said}"
    );
}

#[test]
fn a_replay_says_the_setting_its_archive_was_recorded_with() {
    let tmp = Temp::new("archive-setting");
    let archive = tmp.0.join("archive");
    std::fs::create_dir_all(&archive).unwrap();
    std::fs::write(archive.join("index.json"), "[]\n").unwrap();
    std::fs::write(
        archive.join("pages.json"),
        r#"{"https://example.com/": "Example", "setting": {"name": "adblock-off", "switches": ["--disable-features=ThoronNativeAdblock"], "local_state": {}, "preferences": {}}}"#,
    )
    .unwrap();
    let sites = tmp.0.join("sites.txt");
    std::fs::write(&sites, "https://example.com/\n").unwrap();
    let missing = tmp.0.join("app").join("thoron.exe");
    let label = format!("A={}", missing.display());
    let out = run_in(
        &tmp.0,
        &[
            "page-load",
            "run",
            "--browser",
            &label,
            "--sites",
            sites.to_str().unwrap(),
            "--archive",
            archive.to_str().unwrap(),
            "--work",
            tmp.0.join("work").to_str().unwrap(),
            "--runs",
            "1",
        ],
    );
    assert!(
        text(&out.stdout).contains(
            "the archive was recorded with the setting under test adblock-off: \
             --disable-features=ThoronNativeAdblock"
        ),
        "{}",
        text(&out.stdout)
    );
}
