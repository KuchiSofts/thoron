// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! tools/qa/linux_portable_update.py: the update of a Linux portable copy (ROADMAP P3.12, P3.6), run inside a
//! Linux machine by the Linux portable check. Its whole description is [`DOC`], the help of
//! `thoron-qa-linux linux-portable-update`.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::{json, Map, Value};
use thoron_common::pyargs::{Kind, Opt};
use thoron_common::sha256;
use thoron_qa::bench;
use thoron_qa::cdp::WebSocket;
use thoron_qa::error::{Error, Result};
use thoron_qa::files;
use thoron_qa::http;
use thoron_qa::process;
use thoron_qa::py;

use crate::cli;
use crate::dark_mode::named;
use crate::machine::{self, head, list_repr, repr, tail, Steps};

pub use crate::texts::PORTABLE_UPDATE_DOC as DOC;

pub const HOME: &str = "https://example.org/thoron-portable-update";

/// The version with its last part counted up.
pub fn newer_than(version: &str) -> Result<String> {
    let mut parts: Vec<String> = version.split('.').map(String::from).collect();
    let last = parts.last().cloned().unwrap_or_default();
    let n = py::int(&last)
        .ok_or_else(|| Error::Value(format!("invalid literal for int() with base 10: {}", repr(&last))))?;
    if let Some(end) = parts.last_mut() {
        *end = (n + 1).to_string();
    }
    Ok(parts.join("."))
}

fn walk(folder: &Path, found: &mut Vec<PathBuf>) -> Result<()> {
    for entry in fs::read_dir(folder)? {
        let path = entry?.path();
        found.push(path.clone());
        let meta = fs::symlink_metadata(&path)?;
        if meta.is_dir() {
            walk(&path, found)?;
        }
    }
    Ok(())
}

fn parts(path: &Path) -> Vec<String> {
    path.components()
        .map(|c| c.as_os_str().to_string_lossy().into_owned())
        .collect()
}

/// The version's files as the updater checks them: path with '/', size, SHA-256.
pub fn files_list(folder: &Path) -> Result<Vec<Value>> {
    let mut found = Vec::new();
    walk(folder, &mut found)?;
    // sorted as pathlib sorts paths: part by part
    found.sort_by_key(|p| parts(p));
    let mut out = Vec::new();
    for path in found {
        let meta = fs::symlink_metadata(&path)?;
        if !meta.is_file() {
            continue;
        }
        let relative = path.strip_prefix(folder).unwrap_or(&path);
        out.push(json!({
            "path": parts(relative).join("/"),
            "size": meta.len(),
            "sha256": sha256::hex(&sha256::file(&path)?),
        }));
    }
    Ok(out)
}

fn evaluate(target: &Value, expression: &str) -> Result<Value> {
    let url = target
        .get("webSocketDebuggerUrl")
        .map(py::str)
        .ok_or_else(|| Error::key("webSocketDebuggerUrl"))?;
    let mut ws = WebSocket::new(&url)?;
    let got = ws.call(
        "Runtime.evaluate",
        json!({"expression": expression, "returnByValue": true, "awaitPromise": true}),
    );
    ws.close();
    Ok(got?
        .get("result")
        .and_then(|r| r.get("value"))
        .cloned()
        .unwrap_or(Value::Null))
}

/// Start the package through its launcher, read where the browser runs from and its home page, maybe set the home
/// page, and close it the normal way.
pub fn one_start(package: &Path, set_home: bool) -> Result<Value> {
    let port_file = package.join("User Data").join("DevToolsActivePort");
    let _ = fs::remove_file(&port_file);
    let args = vec![
        package.join("thoron").display().to_string(),
        "--headless=new".into(),
        "--no-first-run".into(),
        "--no-default-browser-check".into(),
        "--remote-debugging-address=127.0.0.1".into(),
        "--remote-debugging-port=0".into(),
        "about:blank".into(),
    ];
    let mut found = Map::new();
    let mut proc = bench::spawn(&args, true)?;
    let done = (|| -> Result<()> {
        let p = &mut proc;
        let end = py::monotonic() + 120.0;
        while py::monotonic() < end && !port_file.is_file() {
            py::sleep(0.5);
        }
        let text = files::read_text(&port_file)?;
        let first = py::split(&text).first().map(|s| s.to_string());
        let first = first.ok_or_else(|| Error::Index("list index out of range".into()))?;
        let port = py::int(&first)
            .and_then(|p| u16::try_from(p).ok())
            .ok_or_else(|| Error::Value(format!("invalid literal for int() with base 10: {}", repr(&first))))?;
        let version_page = http::put_json(&format!("http://127.0.0.1:{port}/json/new?chrome://version"), 10.0)?;
        py::sleep(3.0);
        found.insert(
            "executable_path".into(),
            evaluate(&version_page, "document.getElementById('executable_path').innerText")?,
        );
        found.insert(
            "profile_path".into(),
            evaluate(&version_page, "document.getElementById('profile_path').innerText")?,
        );
        let settings = http::put_json(&format!("http://127.0.0.1:{port}/json/new?chrome://settings/"), 10.0)?;
        py::sleep(3.0);
        if set_home {
            evaluate(
                &settings,
                &format!("chrome.settingsPrivate.setPref('homepage', '{HOME}', '').then(() => 'set')"),
            )?;
            py::sleep(2.0);
        }
        found.insert(
            "home".into(),
            evaluate(
                &settings,
                "chrome.settingsPrivate.getPref('homepage').then(p => p.value)",
            )?,
        );
        let browser = http::get_json(&format!("http://127.0.0.1:{port}/json/version"), 10.0)?;
        let url = browser
            .get("webSocketDebuggerUrl")
            .map(py::str)
            .ok_or_else(|| Error::key("webSocketDebuggerUrl"))?;
        let mut ws = WebSocket::new(&url)?;
        let closed = ws.call("Browser.close", json!({})); // a normal exit: the profile is saved
        ws.close();
        match closed {
            Err(e) if !e.is_os() => return Err(e),
            _ => {}
        }
        p.wait_timeout(60.0)?;
        Ok(())
    })();
    if let Err(e) = done {
        found.insert("error".into(), Value::String(named(&e)));
        bench::kill_tree(&mut proc);
    }
    py::sleep(2.0);
    Ok(Value::Object(found))
}

/// Python's name and text of an operating system error about `path`.
pub fn os_error(e: &std::io::Error, path: &Path) -> String {
    let name = match e.kind() {
        std::io::ErrorKind::NotFound => "FileNotFoundError",
        std::io::ErrorKind::PermissionDenied => "PermissionError",
        _ => "OSError",
    };
    let text = thoron_qa::error::os_text(e);
    format!("{name}: {text}: {}", repr(&path.display().to_string()))
}

/// The updater's exit code and output; a program that is not there or does not run is a result too.
pub fn cli_run(program: &Path, args: &[String]) -> Value {
    let done = process::run(Command::new(program).args(args), Some(600.0));
    match done {
        Ok(done) => {
            let mut text = String::from_utf8_lossy(&done.stdout).into_owned();
            text.push_str(&String::from_utf8_lossy(&done.stderr));
            json!([done.code, text])
        }
        Err(e) => {
            let grand = program.parent().and_then(Path::parent).unwrap_or(Path::new(""));
            let mut listing: Vec<String> = if grand.is_dir() {
                fs::read_dir(grand)
                    .map(|d| {
                        d.flatten()
                            .map(|e| e.file_name().to_string_lossy().into_owned())
                            .collect()
                    })
                    .unwrap_or_default()
            } else {
                Vec::new()
            };
            listing.sort();
            let why = match std::fs::metadata(program) {
                Err(io) => os_error(&io, program),
                Ok(_) => named(&e),
            };
            let name = grand
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            json!([-1, format!("{why}; in {name}: {}", list_repr(&listing))])
        }
    }
}

/// `shutil.copytree(source, dest, symlinks=True)`.
fn copytree_links(source: &Path, dest: &Path) -> Result<()> {
    fs::create_dir_all(dest)?;
    for entry in fs::read_dir(source)? {
        let entry = entry?;
        let (from, to) = (entry.path(), dest.join(entry.file_name()));
        let meta = fs::symlink_metadata(&from)?;
        if meta.file_type().is_symlink() {
            let target = fs::read_link(&from)?;
            #[cfg(unix)]
            std::os::unix::fs::symlink(&target, &to)?;
            #[cfg(not(unix))]
            {
                let _ = target;
                files::copy2(&from, &to)?;
            }
        } else if meta.is_dir() {
            copytree_links(&from, &to)?;
        } else {
            files::copy2(&from, &to)?;
        }
    }
    Ok(())
}

/// The whole update: start, apply, status, rollback, each start read.
pub fn run(package: &Path) -> Result<Value> {
    let app = package.join("Application");
    let current = files::read_text(&app.join("current"))?;
    let older = py::split(&current)
        .first()
        .map(|s| s.to_string())
        .ok_or_else(|| Error::Index("list index out of range".into()))?;
    let newer = newer_than(&older)?;
    let mut out = Map::new();
    out.insert("older".into(), json!(older));
    out.insert("newer".into(), json!(newer));
    out.insert("start".into(), one_start(package, true)?);
    let staged = app.join(format!("{newer}.staging"));
    copytree_links(&app.join(&older), &staged)?;
    let name = package
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let listing = package.parent().unwrap_or(package).join(format!("{name}.files.json"));
    files::write_text(&listing, &py::dumps(&Value::Array(files_list(&staged)?)))?;
    let root = format!("--root={}", app.display());
    out.insert(
        "apply".into(),
        cli_run(
            &app.join(&older).join("thoron_update"),
            &[
                root.clone(),
                format!("--apply={}", staged.display()),
                format!("--version={newer}"),
                format!("--files={}", listing.display()),
            ],
        ),
    );
    out.insert("update".into(), one_start(package, false)?);
    let updater = app.join(&newer).join("thoron_update");
    out.insert("status".into(), cli_run(&updater, &[root.clone(), "--status".into()]));
    out.insert(
        "rollback_cli".into(),
        cli_run(&updater, &[root, "--rollback".into(), "--confirm".into()]),
    );
    out.insert("rollback".into(), one_start(package, false)?);
    Ok(Value::Object(out))
}

/// What the results say is wrong, step by step.
pub fn problems(found: &Value, package: &str) -> Steps {
    let mut out = machine::steps(&["start", "update", "status", "rollback"]);
    let text_of = |key: &str| found.get(key).map(py::str).unwrap_or_else(|| "?".into());
    let (older, newer) = (text_of("older"), text_of("newer"));
    let started = |out: &mut Steps, step: &str, version: &str| {
        let s = found
            .get(step)
            .filter(|s| py::truthy(s))
            .cloned()
            .unwrap_or_else(|| json!({}));
        if py::truthy_of(s.get("error")) {
            machine::push(out, step, format!("{step}: {}", py::str_of(s.get("error"))));
        }
        let shown = |key: &str| s.get(key).map(py::str).unwrap_or_default();
        if !shown("executable_path").starts_with(&format!("{package}/Application/{version}/")) {
            machine::push(
                out,
                step,
                format!(
                    "{step}: ran {}, not version {version}",
                    py::repr_of(s.get("executable_path"))
                ),
            );
        }
        if !shown("profile_path").starts_with(&format!("{package}/User Data")) {
            machine::push(
                out,
                step,
                format!("{step}: the profile is {}", py::repr_of(s.get("profile_path"))),
            );
        }
        if !py::eq_of(s.get("home"), &json!(HOME)) {
            machine::push(
                out,
                step,
                format!("{step}: the home page is {}", py::repr_of(s.get("home"))),
            );
        }
    };
    let pair = |key: &str| -> (Value, String) {
        match found.get(key).filter(|v| py::truthy(v)).and_then(Value::as_array) {
            Some(pair) => (
                pair.first().cloned().unwrap_or(Value::Null),
                pair.get(1).map(py::str).unwrap_or_default(),
            ),
            None => (Value::Null, String::new()),
        }
    };
    started(&mut out, "start", &older);
    let (code, text) = pair("apply");
    if !py::eq(&code, &json!(0)) {
        machine::push(
            &mut out,
            "update",
            format!(
                "thoron_update --apply gave {}: {}",
                py::str(&code),
                tail(py::strip(&text), 300)
            ),
        );
    }
    started(&mut out, "update", &newer);
    let (code, text) = pair("status");
    if !py::eq(&code, &json!(0)) || !text.starts_with(&format!("current: {newer}\nprevious: {older}\n")) {
        machine::push(
            &mut out,
            "status",
            format!("--status gave {}: {}", py::str(&code), repr(head(&text, 200))),
        );
    }
    let (code, text) = pair("rollback_cli");
    if !py::eq(&code, &json!(0)) {
        machine::push(
            &mut out,
            "rollback",
            format!(
                "thoron_update --rollback gave {}: {}",
                py::str(&code),
                tail(py::strip(&text), 300)
            ),
        );
    }
    started(&mut out, "rollback", &older);
    out
}

pub fn cli(argv: &[String], out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    let opts = [
        Opt::new("--package", Kind::Text).required(),
        Opt::new("--out", Kind::Text).required(),
    ];
    let prog = format!("{} linux-portable-update", cli::PROGRAM);
    let description = cli::doc(DOC, "linux_portable_update", "linux-portable-update");
    let a = match cli::parse(&prog, &description, &opts, argv, out, err) {
        Ok(a) => a,
        Err(code) => return code,
    };
    let package = machine::resolve(Path::new(a.get("--package").unwrap_or_default()));
    let found = match run(&package) {
        Ok(found) => found,
        Err(e) => return machine::stopped(err, &e),
    };
    match files::write_text(Path::new(a.get("--out").unwrap_or_default()), &py::dumps(&found)) {
        Ok(()) => 0,
        Err(e) => machine::stopped(err, &e.into()),
    }
}
