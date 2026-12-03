// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! thoron-qa-browser: Thoron's checks of browser features and performance, one program with a command each. Every
//! command takes the arguments of its Python check in tools/qa and prints what it printed.

use std::io::{self, Write};
use std::path::PathBuf;
use std::process::ExitCode;

use thoron_common::pyargs::{self as args, Kind, Namespace, Opt, Stop};
use thoron_qa_browser::{
    codec_check, cookie_persistence_check, credits_check, glic_check, language_detect_check, online_bench,
    password_check, safe_browsing_check, sandbox_check, site_crash_check, soak, video_check,
};

const PROGRAM: &str = "thoron-qa-browser";

const USAGE: &str = "\
usage: thoron-qa-browser <command> [arguments]

Thoron's checks of browser features and performance (tools/qa), 1:1 with the Python ones:
    online-bench              Speedometer, JetStream and MotionMark online (online_bench.py)
    soak                      hours of tabs opened and closed, and a limit on memory growth (soak.py)
    sandbox-check             the sandbox of the running browser and its negative control (sandbox_check.py)
    codec-check               video plays with a picture and without dropped frames (codec_check.py)
    video-check               every common video and audio format played to its end (video_check.py)
    safe-browsing-check       phishing and malware test pages are blocked, ONLINE (safe_browsing_check.py)
    credits-check             chrome://credits lists what Thoron is built from (credits_check.py)
    glic-check                Chromium's Gemini plumbing is not loaded or shown (glic_check.py)
    language-detect-check     a page's language is found without a download (language_detect_check.py)
    cookie-persistence-check  sign-ins survive restarts and updates (cookie_persistence_check.py)
    site-crash-check          does a site crash the browser's page, online (site_crash_check.py)
    password-check            passwords are saved, kept and filled in again (password_check.py)

thoron-qa-browser <command> -h shows a command's own help.";

/// The docstring as the command's help: its command lines name this program.
fn doc(text: &str, command: &str) -> String {
    let script = format!("{}.py", command.replace('-', "_"));
    text.replace(&format!("py -3 -I tools/qa/{script}"), &format!("{PROGRAM} {command}"))
}

fn read(command: &str, description: &str, opts: &[Opt], argv: &[String]) -> Result<Namespace, ExitCode> {
    let prog = format!("{PROGRAM} {command}");
    match args::parse(&prog, &doc(description, command), opts, argv, None) {
        Ok(parsed) => Ok(parsed),
        Err(Stop::Help(text)) => {
            let _ = io::stdout().write_all(text.as_bytes());
            Err(ExitCode::SUCCESS)
        }
        Err(Stop::Error(text)) => {
            let _ = io::stderr().write_all(text.as_bytes());
            Err(ExitCode::from(2))
        }
    }
}

/// `parser.error(text)`: the usage line, the error, exit code 2.
fn refuse(command: &str, opts: &[Opt], text: &str) -> ExitCode {
    let prog = format!("{PROGRAM} {command}");
    eprint!("{}\n{prog}: error: {text}\n", args::usage(&prog, opts, None));
    ExitCode::from(2)
}

fn path(parsed: &Namespace, name: &str) -> PathBuf {
    PathBuf::from(parsed.get(name).unwrap_or_default())
}

fn text(parsed: &Namespace, name: &str, default: &str) -> String {
    parsed.get(name).unwrap_or(default).to_string()
}

fn finish(code: u8) -> ExitCode {
    let _ = io::stdout().flush();
    ExitCode::from(code)
}

macro_rules! parse {
    ($command:expr, $doc:expr, $opts:expr, $argv:expr) => {
        match read($command, $doc, &$opts, $argv) {
            Ok(parsed) => parsed,
            Err(code) => return code,
        }
    };
}

fn online_bench_main(argv: &[String]) -> ExitCode {
    let opts = [
        Opt::new("--browser", Kind::Text).required(),
        Opt::new("--label", Kind::Text),
        Opt::new("--work", Kind::Text).required(),
        Opt::new("--runs", Kind::Int),
        Opt::new("--suite", Kind::List)
            .choices(&online_bench::SUITE_NAMES)
            .help("default: all three"),
        Opt::new("--json", Kind::Text),
        Opt::new("--switch", Kind::List)
            .help("one more browser switch, written --switch=--name=value; may be repeated"),
    ];
    let a = parse!("online-bench", online_bench::DOC, opts, argv);
    let options = online_bench::Options {
        browser: path(&a, "--browser"),
        label: text(&a, "--label", "browser"),
        work: path(&a, "--work"),
        runs: a.int("--runs").unwrap_or(3),
        suites: a.list("--suite"),
        json: a.get("--json").map(PathBuf::from),
        switches: a.list("--switch"),
    };
    finish(online_bench::main(&options, &mut io::stdout(), &mut io::stderr()))
}

fn soak_main(argv: &[String]) -> ExitCode {
    let opts = [
        Opt::new("--browser", Kind::Text).required(),
        Opt::new("--work", Kind::Text)
            .required()
            .help("scratch folder for the throwaway profile"),
        Opt::new("--duration", Kind::Text).help("how long to churn: 8h, 30m, 600s"),
        Opt::new("--interval", Kind::Text).help("time between settled samples"),
        Opt::new("--threshold", Kind::Float).help("growth of the settled memory that fails the run, in MB per hour"),
        Opt::new("--tabs", Kind::Int).help("tabs opened and closed in every round"),
        Opt::new("--settle", Kind::Text).help(
            "how long the number of the browser's processes must stand still before a settled sample (it waits at \
             most six times as long)",
        ),
        Opt::new("--csv", Kind::Text).help("every sample (default: soak.csv in --work)"),
        Opt::new("--report", Kind::Text).help("the short report (default: soak.txt in --work)"),
    ];
    let a = parse!("soak", soak::DOC, opts, argv);
    // type=seconds: each length read as argparse reads a value of that type
    let mut lengths = Vec::new();
    for (name, default) in [("--duration", "8h"), ("--interval", "5m"), ("--settle", "10s")] {
        let given = a.get(name).unwrap_or(default);
        match soak::seconds(given) {
            Ok(value) => lengths.push(value),
            Err(_) => {
                let shown = thoron_common::python::repr(given);
                return refuse(
                    "soak",
                    &opts,
                    &format!("argument {name}: invalid seconds value: {shown}"),
                );
            }
        }
    }
    let threshold = a.float("--threshold").unwrap_or(soak::THRESHOLD_MB_PER_HOUR);
    let tabs = a.int("--tabs").unwrap_or(6);
    if tabs < 1 || threshold <= 0.0 {
        return refuse("soak", &opts, "--tabs and --threshold must be positive");
    }
    let options = soak::Options {
        browser: path(&a, "--browser"),
        work: path(&a, "--work"),
        duration: lengths[0],
        interval: lengths[1],
        threshold,
        tabs,
        settle: lengths[2],
        csv: a.get("--csv").map(PathBuf::from),
        report: a.get("--report").map(PathBuf::from),
    };
    finish(soak::main(&options, &mut io::stdout(), &mut io::stderr()))
}

fn sandbox_check_main(argv: &[String]) -> ExitCode {
    let opts = [
        Opt::new("--browser", Kind::Text).required(),
        Opt::new("--work", Kind::Text)
            .required()
            .help("scratch folder for the throwaway profiles"),
        Opt::new("--evidence", Kind::Text).help("where the evidence is written (default: sandbox.txt in --work)"),
        Opt::new("--switch", Kind::List).help(
            "an extra switch for the checked browser, to see the check fail on a weakened one, for example \
             --switch=--disable-gpu-sandbox (may be given more than once)",
        ),
    ];
    let a = parse!("sandbox-check", sandbox_check::DOC, opts, argv);
    let options = sandbox_check::Options {
        browser: path(&a, "--browser"),
        work: path(&a, "--work"),
        evidence: a.get("--evidence").map(PathBuf::from),
        switches: a.list("--switch"),
    };
    finish(sandbox_check::main(
        sandbox_check::system(),
        &options,
        &mut io::stdout(),
        &mut io::stderr(),
    ))
}

fn codec_check_main(argv: &[String]) -> ExitCode {
    let opts = [
        Opt::new("--browser", Kind::Text).required(),
        Opt::new("--work", Kind::Text).required(),
        Opt::new("--media", Kind::Text)
            .required()
            .help("the folder of the clips"),
        Opt::new("--make-media", Kind::Flag).help("write the clips with ffmpeg first"),
        Opt::new("--ffmpeg", Kind::Text),
        Opt::new("--adapter", Kind::Text).choices(&["all", "default"]),
        Opt::new("--seconds", Kind::Float).help("seconds counted, after the first 2"),
        Opt::new("--drops", Kind::Float).help("percent of the frames that may be dropped"),
        Opt::new("--json", Kind::Text),
    ];
    let a = parse!("codec-check", codec_check::DOC, opts, argv);
    let options = codec_check::Options {
        browser: path(&a, "--browser"),
        work: path(&a, "--work"),
        media: path(&a, "--media"),
        make_media: a.flag("--make-media"),
        ffmpeg: text(&a, "--ffmpeg", "ffmpeg"),
        adapter: text(&a, "--adapter", "all"),
        seconds: a.float("--seconds").unwrap_or(5.0),
        drops: a.float("--drops").unwrap_or(1.0),
        json: a.get("--json").map(PathBuf::from),
    };
    finish(codec_check::main(&options, &mut io::stdout(), &mut io::stderr()))
}

fn video_check_main(argv: &[String]) -> ExitCode {
    let opts = [
        Opt::new("--browser", Kind::Text).required(),
        Opt::new("--work", Kind::Text).required(),
        Opt::new("--out", Kind::Text),
    ];
    let a = parse!("video-check", video_check::DOC, opts, argv);
    let options = video_check::Options {
        browser: path(&a, "--browser"),
        work: path(&a, "--work"),
        out: a.get("--out").map(PathBuf::from),
    };
    finish(video_check::main(&options, &mut io::stdout(), &mut io::stderr()))
}

fn safe_browsing_check_main(argv: &[String]) -> ExitCode {
    let opts = [
        Opt::new("--browser", Kind::Text).required(),
        Opt::new("--work", Kind::Text)
            .required()
            .help("scratch folder for the throwaway profile"),
        Opt::new("--wait", Kind::Float)
            .help("seconds to wait for the first list before the first page counts as open (default 330)"),
        Opt::new("--safe-browsing", Kind::Text)
            .choices(&["on", "off"])
            .help("off: the profile starts with Safe Browsing switched off"),
        Opt::new("--no-google-keys", Kind::Flag)
            .help("start the browser with Chromium's placeholder in place of Google's API keys"),
        Opt::new("--downloads", Kind::Flag).help("also try the test site's downloads"),
        Opt::new("--page", Kind::List).help("one more address to open (not counted)"),
        Opt::new("--switch", Kind::List).help("one more switch for the browser"),
    ];
    let a = parse!("safe-browsing-check", safe_browsing_check::DOC, opts, argv);
    let options = safe_browsing_check::Options {
        browser: path(&a, "--browser"),
        work: path(&a, "--work"),
        wait: a.float("--wait").unwrap_or(safe_browsing_check::WAIT_S),
        safe_browsing: text(&a, "--safe-browsing", "on"),
        no_google_keys: a.flag("--no-google-keys"),
        downloads: a.flag("--downloads"),
        pages: a.list("--page"),
        switches: a.list("--switch"),
    };
    finish(safe_browsing_check::main(
        &options,
        &mut io::stdout(),
        &mut io::stderr(),
    ))
}

/// --browser and --work: what the offline page checks take.
fn browser_and_work(
    command: &str,
    doc: &str,
    work_help: &'static str,
    argv: &[String],
) -> Result<(PathBuf, PathBuf), ExitCode> {
    let opts = [
        Opt::new("--browser", Kind::Text).required(),
        Opt::new("--work", Kind::Text).required().help(work_help),
    ];
    let a = read(command, doc, &opts, argv)?;
    Ok((path(&a, "--browser"), path(&a, "--work")))
}

fn credits_check_main(argv: &[String]) -> ExitCode {
    let (browser, work) = match browser_and_work(
        "credits-check",
        credits_check::DOC,
        "scratch folder for the throwaway profile",
        argv,
    ) {
        Ok(found) => found,
        Err(code) => return code,
    };
    let options = credits_check::Options { browser, work };
    finish(credits_check::main(&options, &mut io::stdout(), &mut io::stderr()))
}

fn glic_check_main(argv: &[String]) -> ExitCode {
    let (browser, work) = match browser_and_work(
        "glic-check",
        glic_check::DOC,
        "scratch folder for the throwaway profiles",
        argv,
    ) {
        Ok(found) => found,
        Err(code) => return code,
    };
    let options = glic_check::Options { browser, work };
    finish(glic_check::main(&options, &mut io::stdout(), &mut io::stderr()))
}

fn language_detect_check_main(argv: &[String]) -> ExitCode {
    let (browser, work) = match browser_and_work(
        "language-detect-check",
        language_detect_check::DOC,
        "scratch folder for the throwaway profile",
        argv,
    ) {
        Ok(found) => found,
        Err(code) => return code,
    };
    let options = language_detect_check::Options { browser, work };
    finish(language_detect_check::main(
        &options,
        &mut io::stdout(),
        &mut io::stderr(),
    ))
}

fn cookie_persistence_check_main(argv: &[String]) -> ExitCode {
    let opts = [
        Opt::new("--older", Kind::Text)
            .required()
            .help("the build before the update"),
        Opt::new("--newer", Kind::Text)
            .required()
            .help("the build after it (the same one is allowed)"),
        Opt::new("--work", Kind::Text).required(),
    ];
    let a = parse!("cookie-persistence-check", cookie_persistence_check::DOC, opts, argv);
    let options = cookie_persistence_check::Options {
        older: path(&a, "--older"),
        newer: path(&a, "--newer"),
        work: path(&a, "--work"),
    };
    finish(cookie_persistence_check::main(
        &options,
        &mut io::stdout(),
        &mut io::stderr(),
    ))
}

fn site_crash_check_main(argv: &[String]) -> ExitCode {
    let opts = [
        Opt::new("--browser", Kind::Text).required(),
        Opt::new("--work", Kind::Text).required(),
        Opt::new("--url", Kind::List),
        Opt::new("--seconds", Kind::Float),
    ];
    let a = parse!("site-crash-check", site_crash_check::DOC, opts, argv);
    let options = site_crash_check::Options {
        browser: path(&a, "--browser"),
        work: path(&a, "--work"),
        urls: a.list("--url"),
        seconds: a.float("--seconds").unwrap_or(60.0),
    };
    finish(site_crash_check::main(&options, &mut io::stdout(), &mut io::stderr()))
}

fn password_check_main(argv: &[String]) -> ExitCode {
    let (browser, work) = match browser_and_work(
        "password-check",
        password_check::DOC,
        "scratch folder for the throwaway profile",
        argv,
    ) {
        Ok(found) => found,
        Err(code) => return code,
    };
    let options = password_check::Options { browser, work };
    finish(password_check::main(&options, &mut io::stdout(), &mut io::stderr()))
}

fn main() -> ExitCode {
    let argv: Vec<String> = std::env::args_os()
        .skip(1)
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    let Some(command) = argv.first() else {
        eprintln!("{USAGE}");
        return ExitCode::from(2);
    };
    let rest = &argv[1..];
    match command.replace('_', "-").as_str() {
        "online-bench" => online_bench_main(rest),
        "soak" => soak_main(rest),
        "sandbox-check" => sandbox_check_main(rest),
        "codec-check" => codec_check_main(rest),
        "video-check" => video_check_main(rest),
        "safe-browsing-check" => safe_browsing_check_main(rest),
        "credits-check" => credits_check_main(rest),
        "glic-check" => glic_check_main(rest),
        "language-detect-check" => language_detect_check_main(rest),
        "cookie-persistence-check" => cookie_persistence_check_main(rest),
        "site-crash-check" => site_crash_check_main(rest),
        "password-check" => password_check_main(rest),
        "-h" | "--help" => {
            println!("{USAGE}");
            ExitCode::SUCCESS
        }
        other => {
            eprintln!("{PROGRAM}: unknown command {other}\n\n{USAGE}");
            ExitCode::from(2)
        }
    }
}
