// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! thoron-qa-browser: Thoron's checks of browser features and performance, one program with a command each. Every
//! command takes the arguments of its Python check in tools/qa and prints what it printed.

use std::io::{self, Write};
use std::path::PathBuf;
use std::process::ExitCode;

use thoron_common::pyargs::{self as args, Kind, Namespace, Opt, Stop};
use thoron_qa_browser::{
    codec_check, cookie_persistence_check, credits_check, glic_check, internal_scheme_check, language_detect_check,
    online_bench, page_load, password_check, restored_tab_check, rust_readers_check, safe_browsing_check,
    sandbox_check, site_crash_check, soak, update_perf, video_check,
};

const PROGRAM: &str = "thoron-qa-browser";

const USAGE: &str = "\
usage: thoron-qa-browser <command> [arguments]

Thoron's checks of browser features and performance (tools/qa), 1:1 with the Python ones:
    online-bench              Speedometer, JetStream and MotionMark online
    page-load                 real sites loaded from a recording: paints and load times (Q.11)
    update-perf               before-and-after release speed test, charts and report (Q.9)
    soak                      hours of tabs opened and closed, and a limit on memory growth
    sandbox-check             the sandbox of the running browser and its negative control
    codec-check               video plays with a picture and without dropped frames
    video-check               every common video and audio format played to its end
    safe-browsing-check       phishing and malware test pages are blocked, ONLINE
    credits-check             chrome://credits lists what Thoron is built from
    glic-check                Chromium's Gemini plumbing is not loaded or shown
    language-detect-check     a page's language is found without a download
    cookie-persistence-check  sign-ins survive restarts and updates
    restored-tab-check        a discarded tab comes back with its scroll and form input
    site-crash-check          does a site crash the browser's page, online
    password-check            passwords are saved, kept and filled in again
    rust-readers-check        the Rust JPEG, ICO and Brotli readers match the C++ ones
    internal-scheme-check     thoron:// gives no more access to internal pages than chrome://

thoron-qa-browser <command> -h shows a command's own help.";

fn read(command: &str, description: &str, opts: &[Opt], argv: &[String]) -> Result<Namespace, ExitCode> {
    let prog = format!("{PROGRAM} {command}");
    match args::parse(&prog, description, opts, argv, None) {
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
        Opt::new("--setting", Kind::Text)
            .help("a setting under test: a file of tools/qa/settings (its switches and preferences)"),
    ];
    let a = parse!("online-bench", online_bench::DOC, opts, argv);
    let setting = match a.get("--setting") {
        Some(file) => thoron_qa::setting::Setting::read(std::path::Path::new(file)),
        None => Ok(thoron_qa::setting::Setting::default()),
    }
    .and_then(|s| s.with_switches(&a.list("--switch")));
    let setting = match setting {
        Ok(setting) => setting,
        Err(e) => {
            eprintln!("{PROGRAM} online-bench: {e}");
            return ExitCode::from(2);
        }
    };
    let options = online_bench::Options {
        browser: path(&a, "--browser"),
        label: text(&a, "--label", "browser"),
        work: path(&a, "--work"),
        runs: a.int("--runs").unwrap_or(3),
        suites: a.list("--suite"),
        json: a.get("--json").map(PathBuf::from),
        setting,
    };
    finish(online_bench::main(&options, &mut io::stdout(), &mut io::stderr()))
}

fn page_load_main(argv: &[String]) -> ExitCode {
    let Some(action) = argv.first().map(String::as_str) else {
        eprintln!("usage: {PROGRAM} page-load record|run|compare ... (-h for help)");
        return ExitCode::from(2);
    };
    let rest = &argv[1..];
    let sites = |a: &Namespace| -> Result<Vec<String>, ExitCode> {
        let file = path(a, "--sites");
        std::fs::read_to_string(&file)
            .map(|t| page_load::read_sites(&t))
            .map_err(|e| {
                eprintln!("{}: {e}", file.display());
                ExitCode::from(1)
            })
    };
    let link_pairs = |a: &Namespace| -> Result<Vec<(String, String)>, ExitCode> {
        let file = path(a, "--sites");
        let text = std::fs::read_to_string(&file).map_err(|e| {
            eprintln!("{}: {e}", file.display());
            ExitCode::from(2)
        })?;
        page_load::read_links(&text).map_err(|e| {
            eprintln!("{}: {e}", file.display());
            ExitCode::from(2)
        })
    };
    match action {
        "record" => {
            let opts = [
                Opt::new("--browser", Kind::Text).required(),
                Opt::new("--sites", Kind::Text).required(),
                Opt::new("--archive", Kind::Text).required(),
                Opt::new("--work", Kind::Text).required(),
                Opt::new("--setting", Kind::Text).help("a setting under test for the recording browser"),
                Opt::new("--follow-link", Kind::Flag)
                    .help("each line of --sites holds a page and the page it links to: click the link, then go back"),
            ];
            let a = parse!("page-load record", page_load::DOC, opts, rest);
            let sites = if a.flag("--follow-link") {
                let pairs = match link_pairs(&a) {
                    Ok(pairs) => pairs,
                    Err(code) => return code,
                };
                page_load::link_pages(&pairs)
            } else {
                match sites(&a) {
                    Ok(sites) => sites,
                    Err(code) => return code,
                }
            };
            let setting = match a
                .get("--setting")
                .map(|f| thoron_qa::setting::Setting::read(std::path::Path::new(f)))
            {
                None => thoron_qa::setting::Setting::default(),
                Some(Ok(setting)) => setting,
                Some(Err(e)) => {
                    eprintln!("{PROGRAM} page-load record: {e}");
                    return ExitCode::from(2);
                }
            };
            let options = page_load::RecordOptions {
                browser: path(&a, "--browser"),
                sites,
                archive: path(&a, "--archive"),
                work: path(&a, "--work"),
                setting,
            };
            finish(page_load::record(&options, &mut io::stdout(), &mut io::stderr()))
        }
        "run" => {
            let opts = [
                Opt::new("--browser", Kind::List)
                    .required()
                    .help("label=program; may be repeated"),
                Opt::new("--sites", Kind::Text).required(),
                Opt::new("--archive", Kind::Text),
                Opt::new("--online", Kind::Flag).help("load the live sites instead of the archive"),
                Opt::new("--work", Kind::Text).required(),
                Opt::new("--runs", Kind::Int),
                Opt::new("--json", Kind::Text),
                Opt::new("--report", Kind::Text),
                Opt::new("--setting", Kind::List)
                    .help("label=file: the browser of that label runs with a setting under test; may be repeated"),
                Opt::new("--follow-link", Kind::Flag)
                    .help("each line of --sites holds a page and the page it links to: click the link, then go back"),
            ];
            let a = parse!("page-load run", page_load::DOC, opts, rest);
            if a.flag("--online") == a.get("--archive").is_some() {
                eprintln!("{PROGRAM} page-load run: give either --archive or --online");
                return ExitCode::from(2);
            }
            let mut browsers = Vec::new();
            for item in a.list("--browser") {
                let Some((label, program)) = item.split_once('=') else {
                    eprintln!("{PROGRAM} page-load run: --browser {item}: write label=program");
                    return ExitCode::from(2);
                };
                browsers.push((label.to_string(), PathBuf::from(program)));
            }
            let mut settings = Vec::new();
            for item in a.list("--setting") {
                let Some((label, file)) = item.split_once('=') else {
                    eprintln!("{PROGRAM} page-load run: --setting {item}: write label=file");
                    return ExitCode::from(2);
                };
                if !browsers.iter().any(|(l, _)| l == label) || settings.iter().any(|(l, _)| l == label) {
                    eprintln!("{PROGRAM} page-load run: --setting {item}: name a --browser label, once");
                    return ExitCode::from(2);
                }
                match thoron_qa::setting::Setting::read(std::path::Path::new(file)) {
                    Ok(setting) => settings.push((label.to_string(), setting)),
                    Err(e) => {
                        eprintln!("{PROGRAM} page-load run: {e}");
                        return ExitCode::from(2);
                    }
                }
            }
            let (sites, next_pages) = if a.flag("--follow-link") {
                let pairs = match link_pairs(&a) {
                    Ok(pairs) => pairs,
                    Err(code) => return code,
                };
                let mut pages = Vec::new();
                let mut nexts = Vec::new();
                for (page, next) in pairs {
                    pages.push(page);
                    nexts.push(next);
                }
                (pages, Some(nexts))
            } else {
                let sites = match sites(&a) {
                    Ok(sites) => sites,
                    Err(code) => return code,
                };
                (sites, None)
            };
            let options = page_load::RunOptions {
                browsers,
                sites,
                archive: a.get("--archive").map(PathBuf::from),
                work: path(&a, "--work"),
                runs: a.int("--runs").unwrap_or(10).max(1) as usize,
                json: a.get("--json").map(PathBuf::from),
                report: a.get("--report").map(PathBuf::from),
                settings,
                next_pages,
            };
            finish(page_load::run(&options, &mut io::stdout(), &mut io::stderr()))
        }
        "compare" => {
            let opts = [
                Opt::new("--new", Kind::Text).required(),
                Opt::new("--previous", Kind::Text).required(),
                Opt::new("--browser", Kind::Text).help("the label to compare (default: the first browser)"),
                Opt::new("--limit", Kind::Float).help("percent slower allowed (default 5)"),
            ];
            let a = parse!("page-load compare", page_load::DOC, opts, rest);
            let read = |name: &str| -> Result<thoron_common::pyjson::Value, String> {
                let file = path(&a, name);
                let text = std::fs::read_to_string(&file).map_err(|e| format!("{}: {e}", file.display()))?;
                thoron_common::pyjson::loads(&text).map_err(|e| format!("{}: {e}", file.display()))
            };
            let (new, previous) = match (read("--new"), read("--previous")) {
                (Ok(new), Ok(previous)) => (new, previous),
                (Err(e), _) | (_, Err(e)) => {
                    eprintln!("{e}");
                    return ExitCode::from(1);
                }
            };
            let problems = page_load::compare(&new, &previous, a.get("--browser"), a.float("--limit").unwrap_or(5.0));
            for problem in &problems {
                eprintln!("page-load: {problem}");
            }
            if problems.is_empty() {
                println!("page-load: OK");
                finish(0)
            } else {
                finish(1)
            }
        }
        "-h" | "--help" => {
            println!("{}", page_load::DOC);
            ExitCode::SUCCESS
        }
        other => {
            eprintln!("{PROGRAM} page-load: unknown step {other:?} (record, run or compare)");
            ExitCode::from(2)
        }
    }
}

/// The Python soak test's `type=seconds`: a ValueError for anything that is not a length of time.
fn seconds(text: &str) -> Result<(), Option<String>> {
    soak::seconds(text).map(|_| ()).map_err(|_| None)
}

fn soak_main(argv: &[String]) -> ExitCode {
    let opts = [
        Opt::new("--browser", Kind::Text).required(),
        Opt::new("--work", Kind::Text)
            .required()
            .help("scratch folder for the throwaway profile"),
        Opt::new("--duration", Kind::Text)
            .typed("seconds", seconds)
            .help("how long to churn: 8h, 90m, 5400s (long enough for 20 settled samples, see --interval)"),
        Opt::new("--interval", Kind::Text)
            .typed("seconds", seconds)
            .help("time between settled samples"),
        Opt::new("--threshold", Kind::Float).help("growth of the settled memory that fails the run, in MB per hour"),
        Opt::new("--tabs", Kind::Int).help("tabs opened and closed in every round"),
        Opt::new("--settle", Kind::Text).typed("seconds", seconds).help(
            "how long the number of the browser's processes must stand still before a settled sample (it waits at \
             most six times as long)",
        ),
        Opt::new("--csv", Kind::Text).help("every sample (default: soak.csv in --work)"),
        Opt::new("--report", Kind::Text).help("the short report (default: soak.txt in --work)"),
        Opt::new("--baseline", Kind::Text)
            .help("previous release's browser, soaked beside --browser at the same time (ROADMAP Q.17)"),
        Opt::new("--setting", Kind::Text).help("a setting under test: a file of tools/qa/settings"),
    ];
    let a = parse!("soak", soak::DOC, opts, argv);
    let setting = match a
        .get("--setting")
        .map(|f| thoron_qa::setting::Setting::read(std::path::Path::new(f)))
    {
        None => thoron_qa::setting::Setting::default(),
        Some(Ok(setting)) => setting,
        Some(Err(e)) => {
            eprintln!("{PROGRAM} soak: {e}");
            return ExitCode::from(2);
        }
    };
    // type=seconds: argparse checked each length as it read it, so these are good
    let lengths: Vec<f64> = [("--duration", "8h"), ("--interval", "5m"), ("--settle", "10s")]
        .iter()
        .map(|(name, default)| soak::seconds(a.get(name).unwrap_or(default)).unwrap_or_default())
        .collect();
    let threshold = a.float("--threshold").unwrap_or(soak::THRESHOLD_MB_PER_HOUR);
    let tabs = a.int("--tabs").unwrap_or(6);
    if tabs < 1 || threshold <= 0.0 {
        return refuse("soak", &opts, "--tabs and --threshold must be positive");
    }
    // a run that cannot be judged is refused here, before a folder is made or a browser started
    if let Some(why) = soak::too_short(lengths[0], lengths[1]) {
        return refuse("soak", &opts, &why);
    }
    let options = soak::Options {
        browser: path(&a, "--browser"),
        baseline: a.get("--baseline").map(PathBuf::from),
        work: path(&a, "--work"),
        duration: lengths[0],
        interval: lengths[1],
        threshold,
        tabs,
        settle: lengths[2],
        csv: a.get("--csv").map(PathBuf::from),
        report: a.get("--report").map(PathBuf::from),
        setting,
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
        Opt::new("--setting", Kind::Text).help("a setting under test: a file of tools/qa/settings"),
    ];
    let a = parse!("codec-check", codec_check::DOC, opts, argv);
    let setting = match a
        .get("--setting")
        .map(|f| thoron_qa::setting::Setting::read(std::path::Path::new(f)))
    {
        None => thoron_qa::setting::Setting::default(),
        Some(Ok(setting)) => setting,
        Some(Err(e)) => {
            eprintln!("{PROGRAM} codec-check: {e}");
            return ExitCode::from(2);
        }
    };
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
        setting,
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

fn internal_scheme_check_main(argv: &[String]) -> ExitCode {
    let opts = [
        Opt::new("--browser", Kind::Text).required(),
        Opt::new("--work", Kind::Text).required(),
        Opt::new("--wait-ms", Kind::Int).help("how long each way in is given to end, in milliseconds"),
        Opt::new("--switch", Kind::List).help("extra switch passed to the browser; may be repeated"),
    ];
    let a = parse!("internal-scheme-check", internal_scheme_check::DOC, opts, argv);
    let options = internal_scheme_check::Options {
        browser: path(&a, "--browser"),
        work: path(&a, "--work"),
        wait_ms: a.int("--wait-ms").unwrap_or(2500).max(500) as u64,
        switches: a.list("--switch"),
    };
    finish(internal_scheme_check::main(
        &options,
        &mut io::stdout(),
        &mut io::stderr(),
    ))
}

fn rust_readers_check_main(argv: &[String]) -> ExitCode {
    let opts = [
        Opt::new("--browser", Kind::Text).required(),
        Opt::new("--work", Kind::Text)
            .required()
            .help("scratch folder for the throwaway profiles"),
        Opt::new("--samples", Kind::Text)
            .required()
            .help("the folder of sample pictures, sample.br and sample.txt"),
        Opt::new("--json", Kind::Text),
    ];
    let a = parse!("rust-readers-check", rust_readers_check::DOC, opts, argv);
    let options = rust_readers_check::Options {
        browser: path(&a, "--browser"),
        work: path(&a, "--work"),
        samples: path(&a, "--samples"),
        json: a.get("--json").map(PathBuf::from),
    };
    finish(rust_readers_check::main(&options, &mut io::stdout(), &mut io::stderr()))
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

fn restored_tab_check_main(argv: &[String]) -> ExitCode {
    let opts = [
        Opt::new("--browser", Kind::Text).required(),
        Opt::new("--work", Kind::Text)
            .required()
            .help("scratch folder for the throwaway profile"),
        Opt::new("--report", Kind::Text).help("write the Markdown report here"),
    ];
    let a = parse!("restored-tab-check", restored_tab_check::DOC, opts, argv);
    let options = restored_tab_check::Options {
        browser: path(&a, "--browser"),
        work: path(&a, "--work"),
        report: a.get("--report").map(PathBuf::from),
    };
    finish(restored_tab_check::main(&options, &mut io::stdout(), &mut io::stderr()))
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

fn update_perf_main(argv: &[String]) -> ExitCode {
    let Some(sub) = argv.first() else {
        eprintln!(
            "usage: {PROGRAM} update-perf {{report,run}} [arguments]\n\n{}",
            update_perf::DOC
        );
        return ExitCode::from(2);
    };
    let rest = &argv[1..];
    match sub.as_str() {
        "-h" | "--help" => {
            println!(
                "usage: {PROGRAM} update-perf {{report,run}} [arguments]\n\n{}",
                update_perf::DOC
            );
            ExitCode::SUCCESS
        }
        "report" => {
            let opts = [
                Opt::new("--before-offline", Kind::Text).help("Q.1 offline JSON from thoron-qa bench (before)"),
                Opt::new("--after-offline", Kind::Text).help("Q.1 offline JSON from thoron-qa bench (after)"),
                Opt::new("--before-online", Kind::Text).help("Q.1 online JSON from online-bench (before)"),
                Opt::new("--after-online", Kind::Text).help("Q.1 online JSON from online-bench (after)"),
                Opt::new("--before-label", Kind::Text).help("label for the previous release"),
                Opt::new("--after-label", Kind::Text).help("label for the new release"),
                Opt::new("--date", Kind::Text).help("report date YYYY-MM-DD (default: UTC today)"),
                Opt::new("--notes", Kind::Text).help("Markdown file explaining why measures changed"),
                Opt::new("--out", Kind::Text)
                    .required()
                    .help("output Markdown report path (e.g. docs/perf/2026-12-11-0.1.1-to-0.1.2.md)"),
            ];
            let a = parse!("update-perf report", update_perf::REPORT_DOC, opts, rest);
            let options = update_perf::ReportOptions {
                before_offline: a.get("--before-offline").map(PathBuf::from),
                after_offline: a.get("--after-offline").map(PathBuf::from),
                before_online: a.get("--before-online").map(PathBuf::from),
                after_online: a.get("--after-online").map(PathBuf::from),
                before_label: a.get("--before-label").map(String::from),
                after_label: a.get("--after-label").map(String::from),
                date: a.get("--date").map(String::from),
                notes: a.get("--notes").map(PathBuf::from),
                out: path(&a, "--out"),
            };
            finish(update_perf::report_main(&options, &mut io::stdout(), &mut io::stderr()))
        }
        "run" => {
            let opts = [
                Opt::new("--before", Kind::Text)
                    .required()
                    .help("previous release browser executable"),
                Opt::new("--after", Kind::Text)
                    .required()
                    .help("new release browser executable"),
                Opt::new("--before-label", Kind::Text)
                    .required()
                    .help("label for the previous release (e.g. Thoron 0.1.1)"),
                Opt::new("--after-label", Kind::Text)
                    .required()
                    .help("label for the new release (e.g. Thoron 0.1.2)"),
                Opt::new("--work", Kind::Text)
                    .required()
                    .help("scratch folder for throwaway profiles and raw JSON"),
                Opt::new("--out", Kind::Text)
                    .required()
                    .help("output Markdown report path"),
                Opt::new("--offline-only", Kind::Flag).help("skip online browserbench.org suites"),
                Opt::new("--runs", Kind::Int).help("offline memory/idle/4-profile runs per series (default 5)"),
                Opt::new("--startup-runs", Kind::Int).help("offline 1-profile start-up runs per series (default 30)"),
                Opt::new("--online-runs", Kind::Int).help("interleaved rounds per online suite (default 4)"),
                Opt::new("--series", Kind::Int).help("offline series count (default 3)"),
                Opt::new("--warmup", Kind::Int).help("offline warm-up runs dropped (default 1)"),
                Opt::new("--date", Kind::Text).help("report date YYYY-MM-DD (default: UTC today)"),
                Opt::new("--notes", Kind::Text).help("Markdown file explaining why measures changed"),
            ];
            let a = parse!("update-perf run", update_perf::RUN_DOC, opts, rest);
            let options = update_perf::RunOptions {
                before: path(&a, "--before"),
                after: path(&a, "--after"),
                before_label: text(&a, "--before-label", "Before"),
                after_label: text(&a, "--after-label", "After"),
                work: path(&a, "--work"),
                out: path(&a, "--out"),
                offline_only: a.flag("--offline-only"),
                runs: a.int("--runs").unwrap_or(5),
                startup_runs: a.int("--startup-runs").unwrap_or(30),
                online_runs: a.int("--online-runs").unwrap_or(4),
                series: a.int("--series").unwrap_or(3),
                warmup: a.int("--warmup").unwrap_or(1),
                date: a.get("--date").map(String::from),
                notes: a.get("--notes").map(PathBuf::from),
            };
            finish(update_perf::run_main(
                &update_perf::Runner::default(),
                &options,
                &mut io::stdout(),
                &mut io::stderr(),
            ))
        }
        other => {
            eprintln!(
                "usage: {PROGRAM} update-perf {{report,run}} [arguments]\n{PROGRAM} update-perf: error: unknown subcommand {other}"
            );
            ExitCode::from(2)
        }
    }
}

fn main() -> ExitCode {
    // children get only the standard handles named for them, as from Python's subprocess
    thoron_common::python::keep_std_handles_from_children();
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
        "page-load" => page_load_main(rest),
        "update-perf" => update_perf_main(rest),
        "soak" => soak_main(rest),
        "sandbox-check" => sandbox_check_main(rest),
        "codec-check" => codec_check_main(rest),
        "video-check" => video_check_main(rest),
        "safe-browsing-check" => safe_browsing_check_main(rest),
        "credits-check" => credits_check_main(rest),
        "glic-check" => glic_check_main(rest),
        "language-detect-check" => language_detect_check_main(rest),
        "cookie-persistence-check" => cookie_persistence_check_main(rest),
        "restored-tab-check" => restored_tab_check_main(rest),
        "site-crash-check" => site_crash_check_main(rest),
        "password-check" => password_check_main(rest),
        "rust-readers-check" => rust_readers_check_main(rest),
        "internal-scheme-check" => internal_scheme_check_main(rest),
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
