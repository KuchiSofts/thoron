// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! What the Sandbox checks of this crate share on top of thoron-qa's `sandbox_install_check` (the Sandbox's
//! configuration, its findings read, the Sandbox closed): the command line (each check's docstring as its help),
//! the script written for the Sandbox, the wait for its findings, and Thoron's Rust programs copied in where the
//! Python checks copied Python.

use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::json;
use thoron_common::pyargs::{self as args, Kind, Namespace, Opt, Stop};
use thoron_qa::py;
use thoron_qa::sandbox_install_check::{close_sandbox, read_results, Results, SANDBOX};

/// The program of the checks.
pub const PROGRAM: &str = "thoron-qa-sandbox";
/// The program that runs inside the Sandbox in place of Python (src/inside.rs).
pub const INSIDE_PROGRAM: &str = "thoron-qa-sandbox-inside";
/// Where the programs copied in are, inside the Sandbox (`<work>\in\tools` on the PC).
pub const TOOLS_INSIDE: &str = r"C:\ThoronTest\in\tools";
/// The help of `--tools`.
pub const TOOLS_HELP: &str =
    "the folder of Thoron's Rust programs as built (cargo build --release: target\\release); default: the folder \
     of this program";

/// `raise SystemExit(text)`: the text on stderr, exit status 1.
#[derive(Debug, Clone, PartialEq)]
pub struct SystemExit(pub String);

impl SystemExit {
    /// The text written to `err` and the exit status, as Python ends with it.
    pub fn exit(&self, err: &mut dyn Write) -> u8 {
        let _ = writeln!(err, "{}", self.0);
        1
    }
}

/// A command of the program inside the Sandbox: its name and its main (the arguments after the name; the exit
/// status).
pub type Inside = (&'static str, fn(&[String]) -> u8);

/// The docstring as the program's help: its command lines name this program and the check's command.
pub fn doc(text: &str, script: &str, command: &str) -> String {
    text.replace(&format!("py -3 -I tools/qa/{script}"), &format!("{PROGRAM} {command}"))
}

/// The command line of `thoron-qa-sandbox <command>` read as the Python check's argparse reads it: the parsed
/// options, or the exit status after the help (0) or a mistake (2) was written.
pub fn parse(
    command: &str,
    description: &str,
    opts: &[Opt],
    argv: &[String],
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> Result<Namespace, u8> {
    match args::parse(&format!("{PROGRAM} {command}"), description, opts, argv, None) {
        Ok(parsed) => Ok(parsed),
        Err(Stop::Help(text)) => {
            let _ = out.write_all(text.as_bytes());
            Err(0)
        }
        Err(Stop::Error(text)) => {
            let _ = err.write_all(text.as_bytes());
            Err(2)
        }
    }
}

/// The `--tools` option.
pub const fn tools_option() -> Opt {
    Opt::new("--tools", Kind::Text).help(TOOLS_HELP)
}

/// The folder `--tools` names, made absolute; without it, the folder this program is in (cargo puts every program
/// of the workspace there).
pub fn tools_folder(parsed: &Namespace) -> PathBuf {
    match parsed.get("--tools") {
        Some(folder) => thoron_common::paths::resolve(Path::new(folder)),
        None => std::env::current_exe()
            .ok()
            .and_then(|exe| exe.parent().map(Path::to_path_buf))
            .unwrap_or_default(),
    }
}

/// The file of a program in `tools` (Windows' name: the Sandbox runs Windows).
pub fn program(tools: &Path, name: &str) -> PathBuf {
    tools.join(format!("{name}.exe"))
}

/// Each program (its name and its cargo package) is in `tools`; else what to build, before anything is started.
pub fn check_tools(tools: &Path, programs: &[(&str, &str)]) -> Result<(), SystemExit> {
    for (name, package) in programs {
        if !program(tools, name).is_file() {
            return Err(SystemExit(format!(
                "--tools {} has no {name}.exe (cargo build --release -p {package} builds it)",
                tools.display()
            )));
        }
    }
    Ok(())
}

/// Each program (its name and its cargo package) copied from `tools` into `dest`; a missing one is refused before
/// anything is started.
pub fn copy_tools(tools: &Path, programs: &[(&str, &str)], dest: &Path) -> Result<(), SystemExit> {
    check_tools(tools, programs)?;
    std::fs::create_dir_all(dest).map_err(|e| SystemExit(format!("OSError: {e}")))?;
    for (name, _) in programs {
        let file = format!("{name}.exe");
        thoron_qa::files::copy2(&tools.join(&file), &dest.join(&file))
            .map_err(|e| SystemExit(format!("OSError: {e}")))?;
    }
    Ok(())
}

/// `path.write_text(text, encoding="utf-8-sig", newline="\r\n")`: UTF-8 with a BOM and CRLF line ends, as Windows
/// PowerShell reads a script best.
pub fn write_script(path: &Path, text: &str) -> io::Result<()> {
    let mut bytes = vec![0xef, 0xbb, 0xbf];
    bytes.extend_from_slice(text.replace('\n', "\r\n").as_bytes());
    std::fs::write(path, bytes)
}

/// `subprocess.Popen([SANDBOX, config])`: Windows Sandbox started with a configuration.
pub fn start(config: &Path) -> io::Result<()> {
    Command::new(SANDBOX).arg(config).spawn().map(|_| ())
}

/// The findings of `results` read every 5 s until the script says it is done or `timeout` seconds have passed;
/// then the Sandbox is closed, and a run without an end says how far it got (`error`).
pub fn wait(results: &Path, timeout: f64) -> Results {
    let end = py::monotonic() + timeout;
    let mut found = read_results(results);
    while py::monotonic() < end && !py::truthy_of(found.get("done")) {
        py::sleep(5.0);
        found = read_results(results);
    }
    close_sandbox(60.0);
    if !py::truthy_of(found.get("done")) {
        let reached = found.get("reached").map(py::str).unwrap_or_else(|| "nothing".into());
        found.insert(
            "error".into(),
            json!(format!(
                "no end within {} s; it got as far as: {reached}",
                py::format_g(timeout)
            )),
        );
    }
    found
}

/// `type(e).__name__`: the class of an exception without its module ("JSONDecodeError", "URLError"), as an
/// f-string prints it where a traceback would print `json.decoder.JSONDecodeError`.
pub fn type_name(e: &thoron_qa::Error) -> &'static str {
    let kind = e.kind();
    kind.rsplit('.').next().unwrap_or(kind)
}
