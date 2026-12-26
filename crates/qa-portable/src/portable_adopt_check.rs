// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

#![doc = include_str!("doc/portable_adopt_check.txt")]

use std::collections::BTreeMap;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use thoron_adopt_portable::{self as adopt_portable, AdoptError};
use thoron_common::pyjson::{json, Map, Value};
use thoron_common::sha256;
use thoron_qa::error::{Error, Result};
use thoron_qa::process::Process;
use thoron_qa::{files, py};

use crate::portable_passphrase_check as pp;
use crate::util;

pub const HOME: &str = "https://example.com/thoron-adopted-home";

pub fn junction(link: &Path, target: &Path) -> Result<()> {
    pp::junction(link, target)
}

pub fn unlink_junction(link: &Path) {
    pp::unlink_junction(link);
}

/// Every file below `root` with its SHA-256, by its path inside it.
pub fn hashes(root: &Path) -> Result<BTreeMap<String, String>> {
    let mut out = BTreeMap::new();
    for path in util::rglob_files(root)? {
        out.insert(
            util::posix(&path, root),
            sha256::hex(&sha256::digest(&fs::read(&path)?)),
        );
    }
    Ok(out)
}

pub fn start(exe: &Path, user_data: &Path, extra: &[&str]) -> Result<Process> {
    let _ = fs::remove_file(user_data.join("DevToolsActivePort"));
    let mut command = Command::new(exe);
    command
        .args([
            "--headless=new".to_string(),
            format!("--user-data-dir={}", user_data.display()),
            "--no-first-run".into(),
            "--no-default-browser-check".into(),
            "--disable-background-networking".into(),
            "--disable-component-update".into(),
            "--remote-debugging-address=127.0.0.1".into(),
            "--remote-debugging-port=0".into(),
        ])
        .args(extra)
        .arg("about:blank")
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    Process::spawn(&mut command)
}

pub fn home_page(session: &mut pp::Session) -> Result<Value> {
    session.go("chrome://settings/", 4.0)?;
    let value = session.run("new Promise((ok) => chrome.settingsPrivate.getPref('homepage', (p) => ok(p.value)))")?;
    Ok(if py::truthy(&value) { value } else { json!("") })
}

/// `str(taken["secrets"])`: `{'saved passwords': {'found': 0, 'readable': 0}, 'cookies': {...}}`.
pub fn secrets_shown(secrets: &adopt_portable::Secrets) -> String {
    let mut map = Map::new();
    for (what, counts) in secrets {
        map.insert(
            what.to_string().into(),
            json!({"found": counts.found, "readable": counts.readable}),
        );
    }
    py::repr(&Value::Map(map))
}

fn adopt_error(e: AdoptError) -> std::result::Result<Error, Error> {
    match e {
        AdoptError::Refused(text) | AdoptError::Failed(text) => Ok(Error::Value(text)),
        AdoptError::Os(e) => Ok(Error::from(e)),
        other => Err(Error::Runtime(other.to_string())),
    }
}

struct Check<'a> {
    out: &'a mut dyn Write,
    problems: Vec<String>,
}

impl Check<'_> {
    fn report(&mut self, name: &str, found: Vec<String>, detail: &str) {
        let verdict = if found.is_empty() { "PASS" } else { "FAIL" };
        let _ = writeln!(self.out, "{verdict}  {name}: {detail}");
        self.problems.extend(found);
    }
}

/// An error the Python check let through (its traceback), apart from the ones it reports as the run's failure.
struct Uncaught(Error);

fn steps(
    c: &mut Check,
    browser: &Path,
    upstream: &Path,
    thoron: &Path,
    cookies: &pp::CookieServer,
    session: &mut Option<pp::Session>,
) -> std::result::Result<(), std::result::Result<Error, Uncaught>> {
    let win = pp::Win32;
    let name = browser.file_name().unwrap_or_default();
    let parent = browser.parent().unwrap_or(browser);
    let caught = |e: Error| Ok::<Error, Uncaught>(e);
    // the upstream folder, made the way upstream's launcher starts Thorium
    fs::create_dir(upstream).map_err(|e| caught(e.into()))?;
    junction(&upstream.join("BIN"), parent).map_err(caught)?;
    let user_data = upstream.join("USER_DATA");
    let proc = start(
        &upstream.join("BIN").join(name),
        &user_data,
        &["--disable-encryption", "--disable-machine-id"],
    )
    .map_err(caught)?;
    *session = Some(pp::Session::new(proc, &user_data).map_err(caught)?);
    let s = session.as_mut().expect("just made");
    s.body(&cookies.url("/set")).map_err(caught)?;
    s.go("chrome://settings/", 4.0).map_err(caught)?;
    for (key, value) in [("homepage", json!(HOME)), ("homepage_is_newtabpage", json!(false))] {
        s.run(&format!(
            "new Promise((ok) => chrome.settingsPrivate.setPref({}, {}, '', () => ok(1)))",
            py::dumps(&json!(key)),
            py::dumps(&value)
        ))
        .map_err(caught)?;
    }
    s.close().map_err(caught)?;
    *session = None;
    py::sleep(2.0);
    unlink_junction(&upstream.join("BIN"));
    fs::create_dir(upstream.join("BIN")).map_err(|e| caught(e.into()))?; // the layout without the build in it, as the tool sees it
                                                                         // files are dated a minute ago, so the copy does not take the folder for one still being written
    let old = util::now() - 120.0;
    for path in util::rglob_any(&user_data).map_err(|e| caught(e.into()))? {
        util::utime(&path, old).map_err(|e| caught(e.into()))?;
    }
    let before = hashes(upstream).map_err(caught)?;

    // adopt
    fs::create_dir_all(thoron.join("Application")).map_err(|e| caught(e.into()))?;
    fs::write(thoron.join("Thoron.exe"), b"launcher stand-in").map_err(|e| caught(e.into()))?;
    files::write_text(&thoron.join("Application").join("current"), "v\n").map_err(|e| caught(e.into()))?;
    let taken = adopt_portable::adopt(upstream, thoron).map_err(|e| adopt_error(e).map_err(Uncaught))?;
    let state_text = files::read_text(&thoron.join("User Data").join("Local State")).map_err(|e| caught(e.into()))?;
    let state = thoron_common::pyjson::loads(&state_text).map_err(|e| caught(Error::Value(e.to_string())))?;
    let mut found = if hashes(upstream).map_err(caught)? == before {
        Vec::new()
    } else {
        vec!["adopt: the original changed".to_string()]
    };
    if taken.key_was != adopt_portable::UNPROTECTED {
        found.push(format!(
            "adopt: the upstream key was {}, not unprotected",
            thoron_common::python::repr(taken.key_was)
        ));
    }
    let (_, kept) = adopt_portable::read_key(&state).map_err(|e| adopt_error(e).map_err(Uncaught))?;
    if kept != adopt_portable::THIS_ACCOUNT {
        found.push("adopt: the copy's key is not protected".into());
    }
    let cookies_found = taken
        .secrets
        .iter()
        .find(|(what, _)| *what == "cookies")
        .map(|(_, counts)| counts.found)
        .ok_or_else(|| caught(Error::key("cookies")))?;
    if cookies_found < 1 {
        found.push("adopt: the cookie was not in the copy".into());
    }
    c.report("adopt", found, &secrets_shown(&taken.secrets));

    // opens
    let thoron_data = thoron.join("User Data");
    junction(&thoron.join("Application").join("v"), parent).map_err(caught)?;
    let exe = thoron.join("Application").join("v").join(name);
    let mut proc = start(&exe, &thoron_data, &[]).map_err(caught)?;
    let mut asked = false;
    let end = util::now() + 30.0;
    while util::now() < end && !thoron_data.join("DevToolsActivePort").exists() {
        if win.dialogs(proc.pid()).iter().any(|h| win.has(*h, pp::EDIT)) {
            asked = true;
            break;
        }
        py::sleep(0.2);
    }
    if asked {
        proc.kill();
        c.report(
            "opens",
            vec!["opens: the taken-over copy asked for a passphrase".into()],
            "asked",
        );
        return Ok(());
    }
    *session = Some(pp::Session::new(proc, &thoron_data).map_err(caught)?);
    let s = session.as_mut().expect("just made");
    let body = s.body(&cookies.url("/get")).map_err(caught)?;
    let seen = py::in_of(&format!("thoronportable={}", cookies.value), &body).map_err(caught)?;
    c.report(
        "opens",
        if seen {
            Vec::new()
        } else {
            vec!["opens: the cookie is not readable in Thoron".into()]
        },
        if seen { "cookie sent" } else { "" },
    );

    // settings
    let home = home_page(s).map_err(caught)?;
    let problems = if py::eq(&home, &json!(HOME)) {
        Vec::new()
    } else {
        vec![format!("settings: the home page is {}", py::repr(&home))]
    };
    c.report("settings", problems, &py::str(&home));

    // lock
    s.go_lock_page().map_err(caught)?;
    s.page(&pp::lock_script(&py::dumps(&json!(pp::PASSPHRASE)), false, 25))
        .map_err(caught)?;
    s.wait_true(pp::CONFIRM_SHOWN).map_err(caught)?;
    s.page("document.getElementById('lock').click();").map_err(caught)?;
    let said = s
        .wait_text("message", "locked with your passphrase", 90.0)
        .map_err(caught)?;
    s.close().map_err(caught)?;
    *session = None;
    let proc = start(&exe, &thoron_data, &[]).map_err(caught)?;
    let dialog = win.wait_dialog(proc.pid(), pp::EDIT, 60.0).map_err(caught)?;
    win.set_text(dialog, pp::EDIT, pp::PASSPHRASE);
    win.press(dialog, pp::IDOK);
    *session = Some(pp::Session::new(proc, &thoron_data).map_err(caught)?);
    let s = session.as_mut().expect("just made");
    let body = s.body(&cookies.url("/get")).map_err(caught)?;
    let seen = py::in_of(&format!("thoronportable={}", cookies.value), &body).map_err(caught)?;
    let mut found = if py::in_of("locked", &said).map_err(caught)? {
        Vec::new()
    } else {
        vec![format!("lock: the page said {}", py::repr(&said))]
    };
    if !seen {
        found.push("lock: the cookie is not readable after the passphrase".into());
    }
    c.report("lock", found, &py::str(&said));
    Ok(())
}

fn is_junction(link: &Path) -> bool {
    fs::symlink_metadata(link).is_ok_and(|m| m.file_type().is_symlink())
}

pub fn run(browser: &Path, work: &Path, out: &mut dyn Write) -> Result<Vec<String>> {
    if !cfg!(windows) {
        return Ok(vec!["this check runs on Windows only".into()]);
    }
    let root = files::mkdtemp("portable-adopt-", work)?;
    let (upstream, thoron) = (root.join("Thorium Portable"), root.join("ThoronPortable"));
    let cookies = pp::CookieServer::new()?;
    let mut c = Check {
        out,
        problems: Vec::new(),
    };
    let mut session = None;
    let ran = steps(&mut c, browser, &upstream, &thoron, &cookies, &mut session);
    let mut problems = std::mem::take(&mut c.problems);
    let uncaught = match ran {
        Ok(()) => None,
        Err(Ok(e)) if !matches!(e, Error::Index(_) | Error::Bench(_)) => {
            problems.push(format!("the run failed: {e}"));
            None
        }
        Err(Ok(e)) | Err(Err(Uncaught(e))) => Some(e),
    };
    pp::close_quietly(session);
    cookies.close();
    for link in [upstream.join("BIN"), thoron.join("Application").join("v")] {
        if is_junction(&link) {
            unlink_junction(&link);
        }
    }
    files::rmtree(&root);
    match uncaught {
        Some(e) => Err(e),
        None => Ok(problems),
    }
}

pub const PROG: &str = "thoron-qa-portable portable-adopt-check";

pub fn main(argv: &[String], out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    use thoron_common::pyargs::{Kind, Opt};
    let opts = [
        Opt::new("--browser", Kind::Text).required(),
        Opt::new("--work", Kind::Text)
            .required()
            .help("scratch folder for the test copies"),
    ];
    let a = match crate::parse(PROG, crate::texts::PORTABLE_ADOPT_CHECK, &opts, argv, out, err) {
        Ok(a) => a,
        Err(code) => return code,
    };
    let work = PathBuf::from(a.get("--work").unwrap_or_default());
    if let Err(e) = fs::create_dir_all(&work) {
        return crate::crashed(&e.into(), err);
    }
    let browser = crate::resolve(a.get("--browser").unwrap_or_default());
    let problems = match run(&browser, &crate::resolve(&work.to_string_lossy()), out) {
        Ok(problems) => problems,
        Err(e) => return crate::crashed(&e, err),
    };
    for problem in &problems {
        let _ = writeln!(out, "{problem}");
    }
    if problems.is_empty() {
        let _ = writeln!(out, "PORTABLE ADOPT CHECK: PASSED");
        0
    } else {
        let _ = writeln!(out, "PORTABLE ADOPT CHECK: FAILED ({} problem(s))", problems.len());
        1
    }
}
