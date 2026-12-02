// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! tools/qa/linux_package_check.py: Thoron's Linux package on clean Ubuntu machines (ROADMAP P2.4, P2.9, P2.21,
//! P2.6, S.5), run on Windows. Its whole description is [`LINUX_PACKAGE_DOC`], the help of
//! `thoron-qa linux-package-check`.
//!
//! The Linux checks share [`wsl_path`], [`read`] and [`sandbox_on`]. The script inside each machine
//! ([`SCRIPT`]) runs the Python tools of the repository there (cdp.py among them), so the repository's `tools`
//! folder is copied in: the program looks for it from the current folder up, then from its own place up.

use std::collections::BTreeSet;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;

use regex::Regex;
use serde_json::{json, Value};

use crate::error::{Error, Result};
use crate::files;
use crate::package_audit;
use crate::process;
use crate::py;
use crate::wsl_test_vm as vm;

pub use crate::texts::{LINUX_PACKAGE_DOC, SCRIPT};

/// What each step found wrong, by step, in the order the steps run.
pub type Problems = Vec<(String, Vec<String>)>;

/// A Windows path as WSL sees it: C:\a\b is /mnt/c/a/b. A path without a drive is an [`Error::Index`], as Python
/// gives one.
pub fn wsl_path(path: &Path) -> Result<String> {
    let text = path.display().to_string().replace('/', "\\");
    let (drive, rest) = if let Some(unc) = text.strip_prefix("\\\\") {
        // \\server\share: the drive is the two of them
        let mut parts = unc.splitn(3, '\\');
        let server = parts.next().unwrap_or("");
        let share = parts.next().unwrap_or("");
        (format!("\\\\{server}\\{share}"), parts.next().unwrap_or("").to_string())
    } else if text.as_bytes().get(1) == Some(&b':') {
        (text[..2].to_string(), text[2..].to_string())
    } else {
        (String::new(), text.clone())
    };
    let letter = drive
        .chars()
        .next()
        .ok_or_else(|| Error::Index("string index out of range".into()))?;
    let parts: Vec<&str> = rest.split('\\').filter(|p| !p.is_empty() && *p != ".").collect();
    Ok(format!("/mnt/{}/{}", letter.to_lowercase(), parts.join("/")))
}

/// The text of a file of the results (without the white space around it), "" when there is none.
pub fn read(folder: &Path, name: &str) -> String {
    files::read_text_lossy(&folder.join(name))
        .map(|t| py::strip(&t).to_string())
        .unwrap_or_default()
}

fn regex(pattern: &'static str, slot: &'static OnceLock<Regex>) -> &'static Regex {
    slot.get_or_init(|| Regex::new(pattern).expect("a fixed pattern"))
}

/// What chrome://sandbox's text says is missing; empty when the page says the sandbox is on.
pub fn sandbox_on(text: &str) -> Vec<String> {
    static NOT: OnceLock<Regex> = OnceLock::new();
    static ADEQUATE: OnceLock<Regex> = OnceLock::new();
    if text.is_empty() {
        return vec!["chrome://sandbox could not be read".into()];
    }
    let flat = py::split(text).join(" ");
    let mut problems = Vec::new();
    for layer in ["Seccomp-BPF sandbox", "Namespace"] {
        if !flat.to_lowercase().contains(&layer.to_lowercase()) {
            problems.push(format!("chrome://sandbox does not list {layer}"));
        }
    }
    if regex(r"(?i)you are not adequately sandboxed", &NOT).is_match(&flat) {
        problems.push("chrome://sandbox says the browser is not adequately sandboxed".into());
    } else if !regex(r"(?i)you are adequately sandboxed", &ADEQUATE).is_match(&flat) {
        problems.push("chrome://sandbox does not say the browser is adequately sandboxed".into());
    }
    problems
}

/// lintian's errors (its lines that start with "E: ").
pub fn lintian_errors(text: &str) -> Vec<String> {
    py::splitlines(text)
        .into_iter()
        .filter(|line| line.starts_with("E: "))
        .map(String::from)
        .collect()
}

/// The regular files of a package, from the machine's own listing of them (folders such as /usr or /opt are
/// shared by every package).
pub fn owned_files(listing: &str) -> BTreeSet<String> {
    py::splitlines(listing)
        .into_iter()
        .filter(|line| line.starts_with('/'))
        .map(|line| py::strip(line).to_string())
        .collect()
}

/// The last `n` characters of `text` (`text[-n:]`).
fn tail(text: &str, n: usize) -> &str {
    match text.char_indices().rev().nth(n.saturating_sub(1)) {
        Some((i, _)) if n > 0 => &text[i..],
        _ if n == 0 => "",
        _ => text,
    }
}

fn list_repr<S: AsRef<str>>(items: &[S]) -> String {
    let items: Vec<String> = items.iter().map(|s| s.as_ref().to_string()).collect();
    thoron_common::python::list(&items)
}

/// What each step found wrong in a machine's results folder.
pub fn problems(found: &Path, online: bool) -> Problems {
    let r = |name: &str| read(found, name);
    let (mut install, mut names, mut coexists, mut sandbox, mut lintian, mut upgrade, mut remove, mut widevine) = (
        Vec::new(),
        Vec::new(),
        Vec::new(),
        Vec::new(),
        Vec::new(),
        Vec::new(),
        Vec::new(),
        Vec::new(),
    );
    if r("reached") != "done" {
        let reached = r("reached");
        install.push(format!(
            "the run stopped at {}",
            if reached.is_empty() { "its start" } else { &reached }
        ));
    }
    if r("install_exit") != "0" {
        install.push(format!(
            "apt could not install the package: {}",
            tail(&r("apt-install.txt"), 400)
        ));
    }
    let listed = r("files.txt");
    if !listed.contains("/opt/kuchisofts/thoron/thoron") {
        install.push("the program /opt/kuchisofts/thoron/thoron is not among the package's files".into());
    }
    let paths: Vec<&str> = py::splitlines(&listed)
        .into_iter()
        .filter(|p| p.starts_with('/'))
        .collect();
    names.extend(package_audit::audit(&paths, "linux").unwrap_or_default());
    if r("upstream_exit") != "0" {
        coexists.push(format!(
            "upstream's thorium-browser did not install beside it: {}",
            tail(&r("apt-upstream.txt"), 400)
        ));
    }
    let ours = owned_files(&r("regular-files.txt"));
    let theirs = owned_files(&r("upstream-regular-files.txt"));
    let both: Vec<&String> = ours.intersection(&theirs).collect();
    if !both.is_empty() {
        coexists.push(format!(
            "files that belong to both packages: {}",
            list_repr(&both[..both.len().min(5)])
        ));
    }
    if r("which-thoron.txt").is_empty() || r("which-thorium.txt").is_empty() {
        coexists.push("`thoron-browser` or `thorium-browser` is not on the PATH".into());
    }
    let desktop_text = r("desktop.txt");
    let desktop = py::split(&desktop_text);
    if !desktop.iter().any(|d| d.starts_with("thoron")) || !desktop.iter().any(|d| d.starts_with("thorium")) {
        let thor: Vec<&str> = desktop.iter().copied().filter(|d| d.contains("thor")).collect();
        coexists.push(format!("a desktop entry is missing: {}", list_repr(&thor)));
    }
    for name in ["thoron", "thorium"] {
        if r(&format!("{name}-ran")) != "running" {
            coexists.push(format!(
                "{name} did not stay open for 20 s: {}",
                tail(&r(&format!("{name}-run.txt")), 300)
            ));
        }
    }
    let dirs_text = r("config-dirs.txt");
    let dirs = py::split(&dirs_text);
    if !dirs.contains(&"thoron") || !dirs.contains(&"thorium") {
        coexists.push(format!(
            "the two profiles are not in their own folders: ~/.config holds {}",
            list_repr(&dirs)
        ));
    }
    sandbox.extend(sandbox_on(&r("sandbox.txt")));
    let text = r("lintian.txt");
    let errors = lintian_errors(&text);
    let lintian_exit = r("lintian_exit");
    // lintian exits 0 with no error, 1 with errors, and 2 when it could not look at the package at all
    if !["0", "1"].contains(&lintian_exit.as_str()) || text.contains("not a readable file") {
        let shown = if text.is_empty() {
            r("apt-lintian.txt")
        } else {
            text.clone()
        };
        lintian.push(format!(
            "lintian did not look at the package (exit {}): {}",
            thoron_common::python::repr(&lintian_exit),
            tail(&shown, 200)
        ));
    }
    lintian.extend(errors.into_iter().take(20));
    if r("upgrade_exit") != "0" {
        upgrade.push(format!(
            "the higher version did not install: {}",
            tail(&r("apt-upgrade.txt"), 400)
        ));
    }
    if !r("version-after.txt").ends_with("+upgradetest1") {
        upgrade.push(format!(
            "the version after the upgrade is {}",
            thoron_common::python::repr(&r("version-after.txt"))
        ));
    }
    let made = r("profile-made") == "yes";
    if !made {
        upgrade.push(
            "no profile was there to compare: Thoron never got as far as making one (on WSL, a display that does \
             not answer stops it before that; see --ozone)"
                .into(),
        );
    } else if r("profile-kept") != "same" {
        upgrade.push("the upgrade changed the profile".into());
    }
    if r("thoron-again-ran") != "running" {
        upgrade.push("Thoron did not open again after the upgrade".into());
    }
    if online && r("widevine_exit") != "0" {
        widevine.push(format!("tools/qa/widevine_check.py: {}", tail(&r("widevine.txt"), 500)));
    }
    let left_text = r("after-remove.txt");
    let left = py::split(&left_text);
    if r("remove_exit") != "0" {
        remove.push(format!(
            "apt could not remove the package: {}",
            tail(&r("apt-remove.txt"), 300)
        ));
    }
    if left.contains(&"program") || left.contains(&"command") {
        let what: Vec<&str> = left.iter().copied().filter(|x| *x != "profile").collect();
        remove.push(format!("the removal left Thoron's {}", what.join(" and ")));
    }
    if !left.contains(&"profile") && made {
        remove.push("the removal took the profile with it".into());
    } else if !left.contains(&"profile") {
        remove.push("no profile was there to keep, so the removal could not be checked for it".into());
    }
    let mut out: Problems = vec![
        ("install".into(), install),
        ("names".into(), names),
        ("coexists".into(), coexists),
        ("sandbox".into(), sandbox),
        ("lintian".into(), lintian),
        ("upgrade".into(), upgrade),
        ("remove".into(), remove),
    ];
    if online {
        out.push(("widevine".into(), widevine));
    }
    out
}

/// The repository whose `tools` folder goes into the machines: the first folder holding tools/qa/cdp.py from the
/// current folder up, then from the program's own folder up.
pub fn repo() -> Result<PathBuf> {
    let mut starts = Vec::new();
    if let Ok(cwd) = std::env::current_dir() {
        starts.push(cwd);
    }
    if let Ok(exe) = std::env::current_exe() {
        starts.push(exe);
    }
    for start in starts {
        for folder in start.ancestors() {
            if folder.join("tools").join("qa").join("cdp.py").is_file() {
                return Ok(folder.to_path_buf());
            }
        }
    }
    Err(Error::Os(
        "the repository's tools folder was not found: run this from the repository".into(),
    ))
}

fn ignored(name: &str) -> bool {
    let name = if cfg!(windows) {
        name.to_lowercase()
    } else {
        name.to_string()
    };
    name == "__pycache__" || name.ends_with(".pyc")
}

/// `shutil.copytree(source, dest, ignore=ignore_patterns("__pycache__", "*.pyc"))`.
fn copy_tools(source: &Path, dest: &Path) -> Result<()> {
    fs::create_dir_all(dest)?;
    for entry in fs::read_dir(source)? {
        let entry = entry?;
        if ignored(&entry.file_name().to_string_lossy()) {
            continue;
        }
        let (from, to) = (entry.path(), dest.join(entry.file_name()));
        if fs::metadata(&from)?.is_dir() {
            copy_tools(&from, &to)?;
        } else {
            files::copy2(&from, &to)?;
        }
    }
    Ok(())
}

/// One machine's run: put back to its clean state, the check run inside it as root, its results read.
#[allow(clippy::too_many_arguments)]
pub fn run_machine(
    name: &str,
    root: &Path,
    work: &Path,
    deb: &Path,
    upstream: &Path,
    online: bool,
    netlog: bool,
    ozone: &str,
) -> Result<Value> {
    vm::restore(root, name)?;
    let folder = work.join(name);
    files::rmtree(&folder);
    fs::create_dir_all(&folder)?;
    let script = folder.join("check.sh");
    fs::write(&script, SCRIPT)?;
    let tools = folder.join("tools");
    copy_tools(&repo()?.join("tools"), &tools)?;
    let args = [
        wsl_path(&script)?,
        wsl_path(&folder)?,
        wsl_path(deb)?,
        wsl_path(upstream)?,
        wsl_path(&tools)?,
        if online { "1" } else { "0" }.to_string(),
        if netlog { "1" } else { "0" }.to_string(),
        ozone.to_string(),
    ];
    let done = process::run(
        Command::new("wsl.exe")
            .args(["-d", vm::checked_name(name)?, "-u", "root", "--", "bash"])
            .args(&args),
        Some(3600.0),
    )?;
    let mut output = done.stdout;
    output.extend_from_slice(&done.stderr);
    fs::write(folder.join("run-output.txt"), output)?;
    let out = folder.join("out");
    let found = problems(&out, online);
    let by_step: serde_json::Map<String, Value> =
        found.into_iter().map(|(step, issues)| (step, json!(issues))).collect();
    Ok(json!({
        "machine": name,
        "version": read(&out, "version.txt"),
        "problems": by_step,
        "sandbox_evidence": read(&out, "sandbox.txt"),
    }))
}

/// The command line of `thoron-qa linux-package-check`.
pub struct Options {
    pub deb: PathBuf,
    pub upstream: PathBuf,
    pub root: PathBuf,
    pub work: PathBuf,
    pub machines: Vec<String>,
    pub online: bool,
    pub netlog: bool,
    pub ozone: String,
    pub json: Option<PathBuf>,
}

/// Each machine's verdicts printed, the results written as JSON when asked, and the total. The exit code.
pub fn report(results: &[Value], json_path: Option<&Path>, out: &mut dyn Write) -> Result<u8> {
    let mut failed = 0;
    for r in results {
        let _ = writeln!(
            out,
            "== {} (thoron-browser {})",
            r.get("machine").map(py::str).unwrap_or_default(),
            r.get("version").map(py::str).unwrap_or_default()
        );
        for (step, issues) in r.get("problems").and_then(Value::as_object).into_iter().flatten() {
            let issues = issues.as_array().cloned().unwrap_or_default();
            let _ = writeln!(out, "{}  {step}", if issues.is_empty() { "PASS" } else { "FAIL" });
            for issue in &issues {
                let _ = writeln!(out, "      {}", py::str(issue));
            }
            failed += issues.len();
        }
    }
    if let Some(path) = json_path {
        files::write_text(path, &py::dumps_indent(&Value::Array(results.to_vec()), 1))?;
    }
    let verdict = if failed == 0 {
        "PASSED".to_string()
    } else {
        format!("FAILED ({failed} problem(s))")
    };
    let _ = writeln!(out, "LINUX PACKAGE CHECK: {verdict}");
    Ok(if failed == 0 { 0 } else { 1 })
}

/// `main()`: every machine asked for (both when none is), one after the other. The exit code.
pub fn main(a: &Options, out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    let resolve = thoron_common::paths::resolve;
    let machines: Vec<String> = if a.machines.is_empty() {
        vm::MACHINES.iter().map(|m| m.to_string()).collect()
    } else {
        a.machines.clone()
    };
    let done = (|| -> Result<u8> {
        let mut results = Vec::new();
        for m in &machines {
            results.push(run_machine(
                m,
                &a.root,
                &resolve(&a.work),
                &resolve(&a.deb),
                &resolve(&a.upstream),
                a.online,
                a.netlog,
                &a.ozone,
            )?);
        }
        report(&results, a.json.as_deref(), out)
    })();
    done.unwrap_or_else(|e| {
        let _ = writeln!(err, "{}: {e}", e.kind());
        1
    })
}
