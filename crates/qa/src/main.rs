// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! thoron-qa: the QA tools the checks share, as one program with a command each: `cdp`, `bench`,
//! `sandbox-install-check`, `wsl-test-vm` and `linux-package-check` take the arguments of tools/qa/cdp.py,
//! bench.py, sandbox_install_check.py, wsl_test_vm.py and linux_package_check.py and print what they print.

use std::io::{self, Write};
use std::path::PathBuf;
use std::process::ExitCode;

use thoron_common::pyargs::{self as args, Kind, Namespace, Opt, Stop};
use thoron_qa::{bench, cdp, linux_package_check, sandbox_install_check, texts, wsl_test_vm};

const USAGE: &str = "\
usage: thoron-qa <command> [arguments]

The QA tools Thoron's checks share (tools/qa), 1:1 with the Python ones:
    cdp                    a WebUI page's text and picture through DevTools (tools/qa/cdp.py)
    bench                  the offline benchmark harness (tools/qa/bench.py)
    sandbox-install-check  the installer on a clean Windows, in Windows Sandbox (tools/qa/sandbox_install_check.py)
    wsl-test-vm            the Ubuntu test machines in WSL: list, restore, run (tools/qa/wsl_test_vm.py)
    linux-package-check    the Linux package on clean Ubuntu machines (tools/qa/linux_package_check.py)

thoron-qa <command> -h shows a command's own help.";

/// The docstring as the program's help: its command lines name this program.
fn doc(text: &str, script: &str, command: &str) -> String {
    text.replace(&format!("py -3 -I tools/qa/{script}"), &format!("thoron-qa {command}"))
}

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
    let a = match read(
        "thoron-qa cdp",
        &doc(texts::CDP_DOC, "cdp.py", "cdp"),
        &opts,
        argv,
        None,
    ) {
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
    ];
    let a = match read(
        "thoron-qa bench",
        &doc(texts::BENCH_DOC, "bench.py", "bench"),
        &opts,
        argv,
        None,
    ) {
        Ok(a) => a,
        Err(code) => return code,
    };
    let options = bench::Options {
        browser: path(&a, "--browser"),
        work: path(&a, "--work"),
        runs: a.int("--runs").unwrap_or(5),
        startup_runs: a.int("--startup-runs").unwrap_or(bench::STARTUP_RUNS),
        warmup: a.int("--warmup").unwrap_or(1),
        profiles: a.flag("--profiles"),
        profile_windows: a.flag("--profile-windows"),
        series: a.int("--series").unwrap_or(1),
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
        Opt::new("--timeout", Kind::Float),
    ];
    let description = doc(
        texts::SANDBOX_INSTALL_DOC,
        "sandbox_install_check.py",
        "sandbox-install-check",
    );
    let a = match read("thoron-qa sandbox-install-check", &description, &opts, argv, None) {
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
        timeout: a.float("--timeout").unwrap_or(900.0),
    };
    ExitCode::from(sandbox_install_check::main(
        &options,
        &mut io::stdout(),
        &mut io::stderr(),
    ))
}

fn wsl_test_vm_main(argv: &[String]) -> ExitCode {
    let description = doc(texts::WSL_VM_DOC, "wsl_test_vm.py", "wsl-test-vm");
    let prog = "thoron-qa wsl-test-vm";
    let actions = ["list", "restore", "run"];
    let action = argv.first().map(String::as_str).unwrap_or("");
    if action == "-h" || action == "--help" {
        print!("usage: {prog} [-h] {{list,restore,run}} ...\n\n{}\n\npositional arguments:\n  {{list,restore,run}}\n\noptions:\n  -h, --help          show this help message and exit\n", description.trim_end());
        return ExitCode::SUCCESS;
    }
    if !actions.contains(&action) {
        let text = if action.is_empty() {
            "the following arguments are required: action".to_string()
        } else {
            format!(
                "argument action: invalid choice: {} (choose from 'list', 'restore', 'run')",
                thoron_common::python::repr(action)
            )
        };
        eprint!("usage: {prog} [-h] {{list,restore,run}} ...\n{prog}: error: {text}\n");
        return ExitCode::from(2);
    }
    let mut opts = vec![Opt::new("--root", Kind::Text).required()];
    if action != "list" {
        opts.push(Opt::new("--name", Kind::Text).required());
    }
    if action == "run" {
        opts.push(Opt::new("--timeout", Kind::Float));
    }
    let sub = format!("{prog} {action}");
    let rest = if action == "run" { Some("command") } else { None };
    let a = match read(&sub, "", &opts, &argv[1..], rest) {
        Ok(a) => a,
        Err(code) => return code,
    };
    let root = path(&a, "--root");
    let name = a.get("--name").unwrap_or_default().to_string();
    let todo = match action {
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
    let description = doc(
        texts::LINUX_PACKAGE_DOC,
        "linux_package_check.py",
        "linux-package-check",
    );
    let a = match read("thoron-qa linux-package-check", &description, &opts, argv, None) {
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
        "cdp" => cdp_main(rest),
        "bench" => bench_main(rest),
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
