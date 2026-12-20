// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! `thoron-qa-linux linux-dark-mode-check`: Thoron on Linux follows the desktop's light and dark style while it runs
//! (ROADMAP P2.22), run on Windows. Its whole description, its help, is [`DOC`]; `probe` is the part that runs inside
//! the test machine.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;

use thoron_common::pyargs::{Kind, Opt};
use thoron_common::pyjson::{json, Map, Value};
use thoron_qa::bench;
use thoron_qa::cdp::WebSocket;
use thoron_qa::error::{Error, Result};
use thoron_qa::files;
use thoron_qa::http;
use thoron_qa::linux_package_check::{read, wsl_path};
use thoron_qa::py;
use thoron_qa::wsl_test_vm as vm;

use crate::cli;
use crate::machine::{self, tail};

pub use crate::texts::{DARK_MODE_DOC as DOC, DARK_MODE_SCHEME_JS as SCHEME_JS, DARK_MODE_SCRIPT as SCRIPT};

/// The steps: their name, the style set, and whether it is dark.
pub const STEPS: [(&str, &str, bool); 3] = [
    ("starts light", "default", false),
    ("goes dark", "prefer-dark", true),
    ("back light", "default", false),
];

/// The programs of the Linux build that go into the machine.
pub const PROGRAMS: [&str; 1] = ["thoron-qa-linux"];

/// `f"{type(exc).__name__}: {exc}"`.
pub fn named(e: &Error) -> String {
    format!("{}: {e}", e.kind())
}

// ----- inside the test machine ------------------------------------------------------------------------------------

fn targets(port: u16) -> Result<Vec<Value>> {
    let listed = http::get_json(&format!("http://127.0.0.1:{port}/json/list"), 10.0)?;
    // iterated as Python iterates what it is given
    py::iter_of(&listed)
}

fn evaluate(target: &Value, expression: &str) -> Result<Value> {
    let mut ws = WebSocket::of_target(target, 30.0)?;
    let got = ws.call(
        "Runtime.evaluate",
        json!({"expression": expression, "returnByValue": true}),
    );
    ws.close();
    let got = got?;
    // `...["result"].get("value")`
    let result = py::subscript(&got, &json!("result"))?;
    Ok(py::get_of(&result, "value")?.cloned().unwrap_or(Value::Null))
}

/// Run in the machine's D-Bus session: start Thoron, switch the style, read what pages see.
pub fn probe(browser: &Path, out: &Path) -> Result<u8> {
    let work = files::mkdtemp("thoron-dark-", &std::env::temp_dir())?;
    let profile = work.join("profile");
    let port_file = profile.join("DevToolsActivePort");
    let args = vec![
        browser.display().to_string(),
        format!("--user-data-dir={}", profile.display()),
        "--no-first-run".into(),
        "--no-default-browser-check".into(),
        "--remote-debugging-address=127.0.0.1".into(),
        "--remote-debugging-port=0".into(),
        "--ozone-platform=wayland".into(),
        "data:text/html,<title>page</title>light or dark".into(),
    ];
    let mut proc = bench::spawn(&args, true)?;
    let mut results = Map::new();
    let mut steps = Map::new();
    let mut no_page = false;
    let done = (|| -> Result<()> {
        let end = py::monotonic() + 30.0;
        while py::monotonic() < end && !port_file.is_file() {
            py::sleep(0.5);
        }
        let text = files::read_text(&port_file)?;
        let first = py::split(&text).first().map(|s| s.to_string());
        let first = first.ok_or_else(|| Error::Index("list index out of range".into()))?;
        let port = py::int(&first).and_then(|p| u16::try_from(p).ok()).ok_or_else(|| {
            Error::Value(format!(
                "invalid literal for int() with base 10: {}",
                machine::repr(&first)
            ))
        })?;
        py::sleep(3.0);
        // `next(x for x in _targets(port) if x.get("url", "").startswith("data:"))`, as Python reads each
        let mut found = None;
        for t in targets(port)? {
            let url = py::get_of(&t, "url")?.cloned().unwrap_or_else(|| json!(""));
            if py::text_for(&url, "startswith")?.starts_with("data:") {
                found = Some(t);
                break;
            }
        }
        let Some(page) = found else {
            // next() of no target: Python's StopIteration
            no_page = true;
            return Ok(());
        };
        let settings = http::put_json(
            &format!("http://127.0.0.1:{port}/json/new?chrome://settings/appearance"),
            10.0,
        )?;
        py::sleep(4.0);
        for (name, style, dark) in STEPS {
            let _ = Command::new("gsettings")
                .args(["set", "org.gnome.desktop.interface", "color-scheme", style])
                .status();
            let want = if dark { "dark" } else { "light" };
            let mut seen = json!({});
            let end = py::monotonic() + 10.0;
            while py::monotonic() < end {
                seen = json!({"page": evaluate(&page, SCHEME_JS)?, "settings": evaluate(&settings, SCHEME_JS)?});
                if seen == json!({"page": want, "settings": want}) {
                    break;
                }
                py::sleep(0.5);
            }
            steps.insert(name.into(), json!({"want": want, "seen": seen}));
        }
        Ok(())
    })();
    results.insert("steps".into(), Value::Map(steps));
    if let Err(e) = done {
        results.insert("error".into(), Value::from(named(&e)));
    } else if no_page {
        results.insert("error".into(), Value::str("StopIteration: "));
    }
    bench::stop(&mut proc, &work);
    files::write_text(out, &py::dumps(&Value::Map(results)))?;
    Ok(0)
}

// ----- on Windows -------------------------------------------------------------------------------------------------

/// What the probe's results say is wrong.
pub fn problems(found: &Value) -> Result<Vec<String>> {
    let mut out = Vec::new();
    if py::truthy_of(py::get_of(found, "error")?) {
        out.push(format!("the probe stopped: {}", py::str(py::index_of(found, "error")?)));
    }
    // `steps = found.get("steps") or {}`, then `steps.get(name)` and `step.get("seen")` on what the probe wrote
    let steps = py::or_else(py::get_of(found, "steps")?.cloned().unwrap_or(Value::Null), json!({}));
    for (name, _style, dark) in STEPS {
        let step = py::get_of(&steps, name)?.filter(|s| py::truthy(s));
        let want = if dark { "dark" } else { "light" };
        match step {
            None => out.push(format!("{name}: not reached")),
            Some(step) => {
                let seen = py::get_of(step, "seen")?;
                if !py::eq_of(seen, &json!({"page": want, "settings": want})) {
                    out.push(format!(
                        "{name}: wanted {want}, the page and Settings saw {}",
                        py::str_of(seen)
                    ));
                }
            }
        }
    }
    Ok(out)
}

/// One machine: put back to its clean state, the .deb and the portal installed, the probe run in a D-Bus session.
pub fn run_machine(name: &str, root: &Path, work: &Path, deb: &Path, linux_tools: &Path) -> Result<Vec<String>> {
    vm::restore(root, name)?;
    let folder = work.join(name);
    machine::fresh(&folder)?;
    let script = folder.join("check.sh");
    fs::write(&script, vm::waiting_for_dpkg_lock(SCRIPT))?;
    let tools = folder.join("tools");
    machine::linux_tools(linux_tools, &tools, &PROGRAMS)?;
    let args = vec![
        "bash".to_string(),
        wsl_path(&script)?,
        wsl_path(&folder)?,
        wsl_path(deb)?,
        wsl_path(&tools)?,
    ];
    let done = machine::as_root(name, &args, 1800.0)?;
    machine::keep(&folder.join("run-output.txt"), &done)?;
    let out = folder.join("out");
    if read(&out, "install_exit") != "0" {
        return Ok(vec![format!(
            "the packages did not install: {}",
            tail(&read(&out, "apt-install.txt"), 400)
        )]);
    }
    let found = probe_results(&read(&out, "probe.json"));
    if !py::truthy(&found) {
        return Ok(vec![format!(
            "the probe wrote nothing: {}",
            tail(&read(&out, "probe.txt"), 400)
        )]);
    }
    problems(&found)
}

/// `json.loads(text or "{}")`, {} when it is not JSON.
pub fn probe_results(text: &str) -> Value {
    let text = if text.is_empty() { "{}" } else { text };
    py::loads(text).unwrap_or_else(|_| json!({}))
}

/// The command line.
pub struct Options {
    pub deb: PathBuf,
    pub root: PathBuf,
    pub work: PathBuf,
    pub machines: Vec<String>,
    pub linux_tools: PathBuf,
}

pub fn main(a: &Options, out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    let mut failed = 0;
    for name in machine::machines(&a.machines) {
        let found = run_machine(
            &name,
            &a.root,
            &machine::resolve(&a.work),
            &machine::resolve(&a.deb),
            &a.linux_tools,
        );
        let issues = match found {
            Ok(issues) => issues,
            Err(e) => return machine::stopped(err, &e),
        };
        let _ = writeln!(out, "{}  {name}", if issues.is_empty() { "PASS" } else { "FAIL" });
        for issue in &issues {
            let _ = writeln!(out, "      {issue}");
        }
        failed += issues.len();
    }
    machine::verdict(out, "LINUX DARK MODE CHECK", failed)
}

pub fn cli(argv: &[String], out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    let opts = [
        Opt::new("--deb", Kind::Text),
        Opt::new("--root", Kind::Text),
        Opt::new("--work", Kind::Text),
        Opt::new("--machine", Kind::List),
        Opt::new("--linux-tools", Kind::Text).help(cli::LINUX_TOOLS),
    ];
    let probe_opts = [
        Opt::new("--browser", Kind::Text).required(),
        Opt::new("--out", Kind::Text).required(),
    ];
    let prog = format!("{} linux-dark-mode-check", cli::PROGRAM);
    let (a, is_probe) = match cli::parse_with_probe(&prog, DOC, &opts, &probe_opts, argv, out, err) {
        Ok(parsed) => parsed,
        Err(code) => return code,
    };
    let path = |name: &str| PathBuf::from(a.get(name).unwrap_or_default());
    if is_probe {
        return probe(&path("--browser"), &path("--out")).unwrap_or_else(|e| machine::stopped(err, &e));
    }
    let needed = ["--deb", "--root", "--work", "--linux-tools"];
    if needed.iter().any(|n| a.get(n).is_none()) {
        return cli::error(
            &cli::usage_with_probe(&prog, &opts),
            &prog,
            "--deb, --root, --work and --linux-tools are needed",
            err,
        );
    }
    let options = Options {
        deb: path("--deb"),
        root: path("--root"),
        work: path("--work"),
        machines: a.list("--machine"),
        linux_tools: path("--linux-tools"),
    };
    main(&options, out, err)
}
