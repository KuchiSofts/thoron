// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! thoron-qa: the QA tools the checks share, as one program with a command each: `cdp`, `bench`,
//! `sandbox-install-check`, `wsl-test-vm` and `linux-package-check` take the arguments of the Python tools of the
//! same names and print what they printed.

use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use thoron_common::pyargs::{self as args, Kind, Namespace, Opt, Stop};
use thoron_qa::{bench, cdp, fuzz_run, linux_package_check, sandbox_install_check, setting, texts, wsl_test_vm};

const USAGE: &str = "\
usage: thoron-qa <command> [arguments]

The QA tools Thoron's checks share, 1:1 with the Python ones:
    cdp                    a WebUI page's text and picture through DevTools
    bench                  the offline benchmark harness
    fuzz-run               the weekly fuzzing run of Thoron's own parsers
    sandbox-install-check  the installer on a clean Windows, in Windows Sandbox
    wsl-test-vm            the Ubuntu test machines in WSL: list, restore, run
    linux-package-check    the Linux package on clean Ubuntu machines

thoron-qa <command> -h shows a command's own help.";

fn read(
    prog: &str,
    description: &str,
    opts: &[Opt],
    argv: &[String],
    rest: Option<&'static str>,
) -> Result<Namespace, ExitCode> {
    match args::parse(prog, description, opts, argv, rest) {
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

fn path(parsed: &Namespace, name: &str) -> PathBuf {
    PathBuf::from(parsed.get(name).unwrap_or_default())
}

fn cdp_main(argv: &[String]) -> ExitCode {
    let opts = [
        Opt::new("--browser", Kind::Text).required(),
        Opt::new("--work", Kind::Text).required(),
        Opt::new("--page", Kind::Text).required(),
        Opt::new("--png", Kind::Text).required(),
        Opt::new("--text", Kind::Text),
        Opt::new("--start-wait", Kind::Float).help("seconds to wait for the browser to start"),
        Opt::new("--settle", Kind::Float).help("seconds the page gets before it is read"),
    ];
    let a = match read("thoron-qa cdp", texts::CDP_DOC, &opts, argv, None) {
        Ok(a) => a,
        Err(code) => return code,
    };
    let options = cdp::Options {
        browser: path(&a, "--browser"),
        work: path(&a, "--work"),
        page: a.get("--page").unwrap_or_default().to_string(),
        png: path(&a, "--png"),
        text: a.get("--text").map(PathBuf::from),
        start_wait: a.float("--start-wait").unwrap_or(30.0),
        settle: a.float("--settle").unwrap_or(4.0),
    };
    ExitCode::from(cdp::main(&options, &mut io::stdout(), &mut io::stderr()))
}

fn bench_main(argv: &[String]) -> ExitCode {
    let opts = [
        Opt::new("--browser", Kind::Text).required(),
        Opt::new("--work", Kind::Text).required(),
        Opt::new("--runs", Kind::Int),
        Opt::new("--startup-runs", Kind::Int)
            .help("runs of the start-up (default 30: it varies most from one run to the next)"),
        Opt::new("--warmup", Kind::Int).help("runs measured first and dropped (default 1)"),
        Opt::new("--profiles", Kind::Flag)
            .help("also start-up with 4 profiles: until the profile picker such a start shows has loaded"),
        Opt::new("--profile-windows", Kind::Flag).help(
            "only start-up with 4 profiles that open their windows at once: until the four windows' pages are there \
             (real, minimized windows)",
        ),
        Opt::new("--series", Kind::Int)
            .help("make the whole measurement this many times and report how far the medians of the series spread (default 1)"),
        Opt::new("--label", Kind::Text),
        Opt::new("--out", Kind::Text).required(),
        Opt::new("--md", Kind::Text),
        Opt::new("--browser-arg", Kind::List).help(
            "a switch for every browser started, as --browser-arg=--enable-features=X (repeat for more): one build \
             measured with a feature on and off",
        ),
        Opt::new("--setting", Kind::Text)
            .help("a setting under test: a file of tools/qa/settings (its switches and preferences)"),
        Opt::new("--tabs", Kind::Int).help("measure only the memory with this many tabs (2 or more)"),
        Opt::new("--busy-tabs", Kind::Int).help(
            "measure only the CPU with this many tabs in the background running timers and animations (1 or more)",
        ),
        Opt::new("--different-sites", Kind::Flag)
            .help("with --tabs: each tab a page of its own site, site-<i>.test on this PC"),
    ];
    let a = match read("thoron-qa bench", texts::BENCH_DOC, &opts, argv, None) {
        Ok(a) => a,
        Err(code) => return code,
    };
    if a.int("--tabs").is_some_and(|n| n < 2) {
        eprintln!("thoron-qa bench: --tabs is 2 or more");
        return ExitCode::from(2);
    }
    if a.int("--tabs").is_some() && a.flag("--profile-windows") {
        eprintln!("thoron-qa bench: --tabs measures only the memory: give it without --profile-windows");
        return ExitCode::from(2);
    }
    if a.flag("--different-sites") && a.int("--tabs").is_none() {
        eprintln!("thoron-qa bench: --different-sites needs --tabs");
        return ExitCode::from(2);
    }
    if a.int("--busy-tabs").is_some_and(|n| n < 1) {
        eprintln!("thoron-qa bench: --busy-tabs is 1 or more");
        return ExitCode::from(2);
    }
    if a.int("--busy-tabs").is_some()
        && (a.int("--tabs").is_some() || a.flag("--profile-windows") || a.flag("--profiles"))
    {
        eprintln!("thoron-qa bench: --busy-tabs measures only the CPU: give it alone");
        return ExitCode::from(2);
    }
    // the setting file's switches and --browser-arg are one setting; a flags file the browser would read, or a
    // switch given twice, stops the run before anything starts
    let setting = match a.get("--setting") {
        Some(file) => setting::Setting::read(Path::new(file)),
        None => Ok(setting::Setting::default()),
    }
    .and_then(|s| s.with_switches(&a.list("--browser-arg")))
    .and_then(|s| bench::use_setting(s, &path(&a, "--browser")));
    if let Err(e) = setting {
        eprintln!("thoron-qa bench: {e}");
        return ExitCode::from(2);
    }
    let options = bench::Options {
        browser: path(&a, "--browser"),
        work: path(&a, "--work"),
        runs: a.int("--runs").unwrap_or(5),
        startup_runs: a.int("--startup-runs").unwrap_or(bench::STARTUP_RUNS),
        warmup: a.int("--warmup").unwrap_or(1),
        profiles: a.flag("--profiles"),
        profile_windows: a.flag("--profile-windows"),
        series: a.int("--series").unwrap_or(1),
        tabs: a.int("--tabs"),
        busy_tabs: a.int("--busy-tabs"),
        different_sites: a.flag("--different-sites"),
        label: a.get("--label").unwrap_or_default().to_string(),
        out: path(&a, "--out"),
        md: a.get("--md").map(PathBuf::from),
    };
    ExitCode::from(bench::main(
        &bench::Env::default(),
        &options,
        &mut io::stdout(),
        &mut io::stderr(),
    ))
}

fn sandbox_install_main(argv: &[String]) -> ExitCode {
    let opts = [
        Opt::new("--installer", Kind::Text).required(),
        Opt::new("--work", Kind::Text)
            .required()
            .help("a scratch folder; shared with the Sandbox"),
        Opt::new("--update", Kind::Text).help("a newer build's installer, installed while the first one runs"),
        Opt::new("--installed-delta", Kind::Text).help("an installed copy's delta (P4.1), applied after the start"),
        Opt::new("--delta-updater", Kind::Text).help("the thoron_update.exe that applies it"),
        Opt::new("--delta-to", Kind::Text).help("the version the delta makes"),
        Opt::new("--system-level", Kind::Flag)
            .help("install for every user of the PC (Program Files), not for the user who runs it"),
        Opt::new("--update-without-admin", Kind::Flag).help("install the update without administrator rights (P3.54)"),
        Opt::new("--timeout", Kind::Float),
        Opt::new("--tools", Kind::Text).help(sandbox_install_check::TOOLS_HELP),
    ];
    let a = match read(
        "thoron-qa sandbox-install-check",
        texts::SANDBOX_INSTALL_DOC,
        &opts,
        argv,
        None,
    ) {
        Ok(a) => a,
        Err(code) => return code,
    };
    let options = sandbox_install_check::Options {
        installer: path(&a, "--installer"),
        work: path(&a, "--work"),
        update: a.get("--update").map(PathBuf::from),
        installed_delta: a.get("--installed-delta").map(PathBuf::from),
        delta_updater: a.get("--delta-updater").map(PathBuf::from),
        delta_to: a.get("--delta-to").map(String::from),
        system_level: a.flag("--system-level"),
        update_without_admin: a.flag("--update-without-admin"),
        timeout: a.float("--timeout").unwrap_or(900.0),
        tools: a.get("--tools").map(PathBuf::from),
    };
    ExitCode::from(sandbox_install_check::main(
        &options,
        &mut io::stdout(),
        &mut io::stderr(),
    ))
}

fn wsl_test_vm_main(argv: &[String]) -> ExitCode {
    const ACTIONS: &[(&str, &str)] = &[("list", ""), ("restore", ""), ("run", "")];
    // add_subparsers(dest="action", required=True), as argparse reads it (an unknown option before the action
    // is set aside, abbreviations, "--")
    let parser = args::Parser::with_commands(
        "thoron-qa wsl-test-vm",
        texts::WSL_VM_DOC,
        "action",
        ACTIONS,
        |action| {
            let mut opts = vec![Opt::new("--root", Kind::Text).required()];
            if action != "list" {
                opts.push(Opt::new("--name", Kind::Text).required());
            }
            if action == "run" {
                opts.push(Opt::new("--timeout", Kind::Float));
                opts.push(Opt::positional("command").nargs(args::Nargs::Remainder));
            }
            opts
        },
    );
    let a = match parser.parse(argv) {
        Ok(a) => a,
        Err(Stop::Help(text)) => {
            let _ = io::stdout().write_all(text.as_bytes());
            return ExitCode::SUCCESS;
        }
        Err(Stop::Error(text)) => {
            let _ = io::stderr().write_all(text.as_bytes());
            return ExitCode::from(2);
        }
    };
    let action = a.get("action").unwrap_or_default().to_string();
    let root = path(&a, "--root");
    let name = a.get("--name").unwrap_or_default().to_string();
    let todo = match action.as_str() {
        "list" => wsl_test_vm::Action::List { root },
        "restore" => wsl_test_vm::Action::Restore { root, name },
        _ => wsl_test_vm::Action::Run {
            name,
            timeout: a.float("--timeout").unwrap_or(3600.0),
            command: a.list("command"),
        },
    };
    let code = wsl_test_vm::main(&todo, &mut io::stdout(), &mut io::stderr());
    let _ = io::stdout().flush();
    std::process::exit(code as i32)
}

fn linux_package_main(argv: &[String]) -> ExitCode {
    let opts = [
        Opt::new("--deb", Kind::Text).required(),
        Opt::new("--upstream", Kind::Text).required(),
        Opt::new("--root", Kind::Text)
            .required()
            .help("the test machines' folder (wsl-test-vm --root)"),
        Opt::new("--work", Kind::Text).required(),
        Opt::new("--machine", Kind::List).choices(&wsl_test_vm::MACHINES),
        Opt::new("--online", Kind::Flag),
        Opt::new("--netlog", Kind::Flag).help("also log the hosts a fresh profile contacts (S.10)"),
        Opt::new("--ozone", Kind::Text).choices(&["wayland", "x11"]).help(
            "how the browser reaches WSLg's display; x11 when its Wayland stalls every browser (it can, after WSLg \
             restarted, until WSL does)",
        ),
        Opt::new("--json", Kind::Text),
        Opt::new("--linux-tools", Kind::Text).required().help(
            "the Linux build of Thoron's tools (the target folder cargo-linux.sh built them in, release or debug): \
             its programs run inside the test machine",
        ),
    ];
    let a = match read(
        "thoron-qa linux-package-check",
        texts::LINUX_PACKAGE_DOC,
        &opts,
        argv,
        None,
    ) {
        Ok(a) => a,
        Err(code) => return code,
    };
    let options = linux_package_check::Options {
        deb: path(&a, "--deb"),
        upstream: path(&a, "--upstream"),
        root: path(&a, "--root"),
        work: path(&a, "--work"),
        machines: a.list("--machine"),
        online: a.flag("--online"),
        netlog: a.flag("--netlog"),
        ozone: a.get("--ozone").unwrap_or("wayland").to_string(),
        json: a.get("--json").map(PathBuf::from),
        linux_tools: path(&a, "--linux-tools"),
    };
    ExitCode::from(linux_package_check::main(
        &options,
        &mut io::stdout(),
        &mut io::stderr(),
    ))
}

fn fuzz_run_main(argv: &[String]) -> ExitCode {
    let opts = [
        Opt::new("--build", Kind::Text)
            .required()
            .help("the out dir of the fuzzing build (is_asan and use_libfuzzer)"),
        Opt::new("--work", Kind::Text)
            .required()
            .help("the corpora, findings and logs; kept from one run to the next"),
        Opt::new("--fuzzer", Kind::List).help("a fuzzer to run (repeat for more); default: all of Thoron's"),
        Opt::new("--seconds", Kind::Int).help("how long each fuzzer runs (default 3600)"),
        Opt::new("--md", Kind::Text).required(),
        Opt::new("--json", Kind::Text),
    ];
    let a = match read("thoron-qa fuzz-run", fuzz_run::DOC, &opts, argv, None) {
        Ok(a) => a,
        Err(code) => return code,
    };
    let options = fuzz_run::Options {
        build: path(&a, "--build"),
        work: path(&a, "--work"),
        fuzzers: a.list("--fuzzer"),
        seconds: a.int("--seconds").unwrap_or(3600).max(1) as u64,
        md: path(&a, "--md"),
        json: a.get("--json").map(PathBuf::from),
    };
    ExitCode::from(fuzz_run::main(&options, &mut io::stdout(), &mut io::stderr()))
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
        "cdp" => cdp_main(rest),
        "bench" => bench_main(rest),
        "fuzz-run" => fuzz_run_main(rest),
        "sandbox-install-check" => sandbox_install_main(rest),
        "wsl-test-vm" => wsl_test_vm_main(rest),
        "linux-package-check" => linux_package_main(rest),
        "-h" | "--help" => {
            println!("{USAGE}");
            ExitCode::SUCCESS
        }
        other => {
            eprintln!("thoron-qa: unknown command {other}\n\n{USAGE}");
            ExitCode::from(2)
        }
    }
}
