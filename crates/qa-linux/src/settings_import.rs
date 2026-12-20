// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! `thoron-qa-linux linux-settings-import-check`: settings' import from another browser of the Chromium family, on
//! Linux (ROADMAP P3.14), run on Windows. Its whole description, its help, is [`DOC`]; `probe` is the part that runs
//! inside the test machine (Linux only). Its "v10" password, new tab and DevTools call are thoron-qa's
//! ([`thoron_qa::linux_settings_import_check`]), which the portable lock check shares.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use thoron_common::pyjson::{json, Value};
use thoron_qa::error::Result;
use thoron_qa::linux_keyring_check::SavedPassword;
use thoron_qa::linux_package_check::{read, wsl_path};
use thoron_qa::py;
use thoron_qa::wsl_test_vm as vm;

use crate::cli;
use crate::dark_mode::probe_results;
use crate::keyring::{self, check_opts, probe_opts, site, KDE_SCRIPT, KDE_SESSION};
use crate::machine::{self, head, push, tail, Steps};

pub use crate::texts::{
    SETTINGS_IMPORT_DOC as DOC, SETTINGS_IMPORT_IMPORT_JS as IMPORT_JS, SETTINGS_IMPORT_SCRIPT as SCRIPT,
};
pub use thoron_qa::linux_settings_import_check::{FIXED_PASSWORD, V10_KEY};

pub const KEYRING_PASSWORD: SavedPassword<'static> = SavedPassword {
    url: "https://example.org/login",
    username: "thoron-import-keyring",
    password: "made-up-keyring-secret",
};

/// The made-up cookie: name, value and domain.
pub struct Cookie {
    pub name: &'static str,
    pub value: &'static str,
    pub domain: &'static str,
}

pub const COOKIE: Cookie = Cookie {
    name: "thoron_import",
    value: "made-up-cookie-value",
    domain: "example.org",
};
pub const BOOKMARK: &str = "https://example.org/thoron-import-bookmark";
pub const HISTORY: &str = "https://example.org/thoron-import-history";
pub const STEPS: [&str; 8] = [
    "source",
    "listed",
    "import",
    "passwords",
    "cookie",
    "the data",
    "the report",
    "untouched",
];
pub const WATCHED: [&str; 5] = [
    "Default/Bookmarks",
    "Default/History",
    "Default/Login Data",
    "Default/Cookies",
    "Local State",
];

/// The programs of the Linux build that go into the machine.
pub const PROGRAMS: [&str; 1] = ["thoron-qa-linux"];

/// The command the KDE session runs this check's probe with (as with `linux-keyring-check --desktop kde`).
pub const COMMAND: &str = "linux-settings-import-check";

// ----- inside the test machine ------------------------------------------------------------------------------------

/// Now, as Chromium stores times: microseconds since 1601-01-01.
pub fn chromium_now() -> i64 {
    ((py::time() + 11644473600.0) * 1_000_000.0) as i64
}

/// The bookmarks file Thorium's closed profile gets: the made-up bookmark on its bookmarks bar.
pub fn bookmarks_text(now: i64) -> String {
    let node = json!({"date_added": now.to_string(), "guid": "6f1e2d3c-4b5a-4968-8776-655443322110", "id": "5",
                      "name": "Thoron import bookmark", "type": "url", "url": BOOKMARK});
    let mut roots = thoron_common::pyjson::Map::new();
    let folders = [
        ("bookmark_bar", "0bc5d13f-2cba-5d74-951f-3f233fe6c908", "Bookmarks bar"),
        ("other", "82b081ec-3dd3-529c-8475-ab6c344590dd", "Other bookmarks"),
        ("synced", "4cf2e351-0e85-532b-bb37-df045d8f8d0f", "Mobile bookmarks"),
    ];
    for (i, (name, guid, title)) in folders.into_iter().enumerate() {
        let children = if name == "bookmark_bar" {
            vec![node.clone()]
        } else {
            Vec::new()
        };
        roots.insert(
            name.into(),
            json!({"children": children, "date_added": now.to_string(), "date_modified": "0", "guid": guid,
                   "id": (i + 1).to_string(), "name": title, "type": "folder"}),
        );
    }
    py::dumps(&json!({"roots": roots, "version": 1}))
}

#[cfg(unix)]
pub use probe::probe;

#[cfg(unix)]
mod probe {
    use std::path::Path;

    use thoron_common::pyjson::{json, Map, Value};
    use thoron_common::sha256;
    use thoron_common::sqlite::{self, Connection};
    use thoron_qa::error::{Error, Result};
    use thoron_qa::files;
    use thoron_qa::linux_keyring_check::Browser;
    use thoron_qa::linux_settings_import_check::{add_fixed_password, call, page};
    use thoron_qa::py;

    use super::{bookmarks_text, chromium_now, COOKIE, HISTORY, IMPORT_JS, KEYRING_PASSWORD, WATCHED};
    use crate::dark_mode::named;

    fn db_error(e: sqlite::Error) -> Error {
        Error::Runtime(format!("sqlite3.{}", e.python_name()))
    }

    fn add_bookmark_and_history(profile: &Path) -> Result<()> {
        let now = chromium_now();
        files::write_text(&profile.join("Default").join("Bookmarks"), &bookmarks_text(now))?;
        let db = Connection::open(&profile.join("Default").join("History"), false).map_err(db_error)?;
        db.run(
            "INSERT INTO urls (url, title, visit_count, typed_count, last_visit_time, hidden) VALUES (?, ?, 1, 1, ?, 0)",
            &[HISTORY.into(), "Thoron import history".into(), now.into()],
        )
        .map_err(db_error)?;
        Ok(())
    }

    /// The SHA-256 of each of Thorium's watched files.
    pub fn hashes(profile: &Path) -> Result<Value> {
        let mut out = Map::new();
        for name in WATCHED {
            let path = profile.join(name);
            if path.is_file() {
                out.insert(name.into(), json!(sha256::hex(&sha256::file(&path)?)));
            }
        }
        Ok(Value::Map(out))
    }

    fn cookies(browser: &Browser) -> Result<Value> {
        let all = call(&browser.page, "Network.getAllCookies", 30.0, json!({}))?;
        // `[{k: c.get(k) for k in (...)} for c in cookies if c.get("name") == COOKIE["name"]]`, the cookies read
        // with Python's get and iteration
        let cookies = py::get_of(&all, "cookies")?.cloned().unwrap_or_else(|| json!([]));
        let mut found = Vec::new();
        for c in py::iter_of(&cookies)? {
            if !py::eq_of(py::get_of(&c, "name")?, &json!(COOKIE.name)) {
                continue;
            }
            let mut kept = Map::new();
            for k in ["name", "value", "domain", "secure", "httpOnly"] {
                kept.insert(k.into(), py::get_of(&c, k)?.cloned().unwrap_or(Value::Null));
            }
            found.push(Value::Map(kept));
        }
        Ok(Value::List(found))
    }

    /// Run in the machine's D-Bus session: Thorium's profile made, Thoron's import of it, what came over.
    pub fn probe(_tools: &Path, out: &Path, store: &str) -> Result<u8> {
        let home = std::path::PathBuf::from(std::env::var_os("HOME").unwrap_or_default());
        let thorium = home.join(".config/thorium");
        let thoron = home.join(".config/thoron");
        let mut found = Map::new();
        let done = (|| -> Result<()> {
            let mut b = Browser::start("/usr/bin/thorium-browser", &thorium, store)?;
            found.insert("source_added".into(), b.add(&KEYRING_PASSWORD)?);
            let expires = py::time() + 30.0 * 86400.0;
            let set = call(
                &b.page,
                "Network.setCookie",
                30.0,
                json!({"name": COOKIE.name, "value": COOKIE.value, "domain": COOKIE.domain, "path": "/",
                       "secure": true, "httpOnly": true, "expires": expires}),
            )?;
            found.insert(
                "source_cookie".into(),
                py::get_of(&set, "success")?.cloned().unwrap_or(Value::Null),
            );
            py::sleep(40.0); // Chromium writes cookies to disk every 30 seconds
            b.close();
            py::sleep(10.0);
            add_fixed_password(&thorium)?;
            add_bookmark_and_history(&thorium)?;
            py::sleep(30.0); // the import refuses a profile written a moment ago
            found.insert("before".into(), hashes(&thorium)?);
            let mut b = Browser::start("/usr/bin/thoron-browser", &thoron, store)?;
            let settings = page(b.port, "chrome://settings/importData")?;
            let value = call(
                &settings,
                "Runtime.evaluate",
                300.0,
                json!({"expression": IMPORT_JS, "returnByValue": true, "awaitPromise": true}),
            )?;
            // `json.loads(value.get("result", {}).get("value") or "{}")`: a value that is no text is json.loads'
            // TypeError
            let result = py::get_of(&value, "result")?.cloned().unwrap_or_else(|| json!({}));
            let text = py::or_else(
                py::get_of(&result, "value")?.cloned().unwrap_or(Value::Null),
                json!("{}"),
            );
            found.insert("import".into(), py::loads_of(&text)?);
            py::sleep(5.0);
            found.insert("cookies_now".into(), cookies(&b)?);
            py::sleep(40.0); // Chromium writes cookies to disk every 30 seconds
            b.close();
            py::sleep(5.0);
            found.insert("after".into(), hashes(&thorium)?);
            let mut b = Browser::start("/usr/bin/thoron-browser", &thoron, store)?;
            found.insert("readable".into(), b.readable()?);
            found.insert("cookies".into(), cookies(&b)?);
            b.close();
            let bookmarks = thoron.join("Default").join("Bookmarks");
            let text = if bookmarks.is_file() {
                files::read_text(&bookmarks)?
            } else {
                String::new()
            };
            found.insert("bookmarks".into(), json!(text));
            let db = Connection::open(&thoron.join("Default").join("History"), true).map_err(db_error)?;
            let rows = db
                .rows("SELECT url FROM urls WHERE url = ?", &[HISTORY.into()])
                .map_err(db_error)?;
            let urls: Vec<Value> = rows
                .iter()
                .map(|r| json!(r.first().and_then(|v| v.as_text()).unwrap_or_default()))
                .collect();
            drop(db);
            found.insert("history".into(), Value::List(urls));
            let report = thoron.join("Default").join("Thoron import report.json");
            let text = if report.is_file() {
                files::read_text(&report)?
            } else {
                String::new()
            };
            found.insert("report".into(), json!(text));
            Ok(())
        })();
        if let Err(e) = done {
            found.insert("error".into(), Value::from(named(&e)));
        }
        files::write_text(out, &py::dumps(&Value::Map(found)))?;
        Ok(0)
    }
}

/// The probe runs inside a Linux test machine only.
#[cfg(not(unix))]
pub fn probe(_tools: &Path, _out: &Path, _store: &str) -> Result<u8> {
    Err(thoron_qa::error::Error::Os(
        "the probe runs inside a Linux test machine".into(),
    ))
}

// ----- on Windows -------------------------------------------------------------------------------------------------

/// What failed, by step.
pub fn problems(found: &Value) -> Result<Steps> {
    let mut out = machine::steps(&STEPS);
    let get = |key: &str| py::get_of(found, key);
    let or_dict = |v: Option<&Value>| py::or_else(v.cloned().unwrap_or(Value::Null), json!({}));
    if py::truthy_of(get("error")?) {
        push(
            &mut out,
            "source",
            format!("the probe stopped: {}", py::str(py::index_of(found, "error")?)),
        );
    }
    if !py::eq_of(get("source_added")?, &json!("added")) || !matches!(get("source_cookie")?, Some(Value::Bool(true))) {
        push(
            &mut out,
            "source",
            format!(
                "Thorium: password {}, cookie {}",
                py::repr_of(get("source_added")?),
                py::repr_of(get("source_cookie")?)
            ),
        );
    }
    // `names = (found.get("import") or {}).get("names") or []`
    let import = or_dict(get("import")?);
    let names = py::or_else(py::get_of(&import, "names")?.cloned().unwrap_or(Value::Null), json!([]));
    // `"Thorium" not in names or any("Thoron" in n for n in names)`
    let mut listed = !py::in_of("Thorium", &names)?;
    if !listed {
        for n in py::iter_of(&names)? {
            if py::in_of("Thoron", &n)? {
                listed = true;
                break;
            }
        }
    }
    if listed {
        push(&mut out, "listed", format!("the dialog lists {}", py::str(&names)));
    }
    let import = or_dict(get("import")?);
    let status = py::get_of(&import, "status")?;
    if !py::eq_of(status, &json!("succeeded")) {
        push(
            &mut out,
            "import",
            format!("the import ended with {}", py::repr_of(status)),
        );
    }
    let readable = or_dict(get("readable")?);
    for entry in [KEYRING_PASSWORD, FIXED_PASSWORD] {
        if !keyring::has_password(&readable, &entry)? {
            push(
                &mut out,
                "passwords",
                format!("{} is not readable in Thoron: {}", site(&entry), py::str(&readable)),
            );
        }
    }
    for (when, key) in [
        ("right after the import", "cookies_now"),
        ("after a restart", "cookies"),
    ] {
        // `any(c.get("value") == COOKIE["value"] and c.get("secure") and c.get("httpOnly") for c in ... or [])`
        let jar = py::or_else(get(key)?.cloned().unwrap_or(Value::Null), json!([]));
        let mut kept = false;
        for c in py::iter_of(&jar)? {
            if py::eq_of(py::get_of(&c, "value")?, &json!(COOKIE.value))
                && py::truthy_of(py::get_of(&c, "secure")?)
                && py::truthy_of(py::get_of(&c, "httpOnly")?)
            {
                kept = true;
                break;
            }
        }
        if !kept {
            push(
                &mut out,
                "cookie",
                format!(
                    "{when} the cookie is not in Thoron's jar as it was: {}",
                    py::str_of(get(key)?)
                ),
            );
        }
    }
    // Chromium puts imported bookmarks straight onto an empty bookmarks bar, into a folder of their own otherwise
    let bookmarks = py::or_else(get("bookmarks")?.cloned().unwrap_or(Value::Null), json!(""));
    if !py::in_of(BOOKMARK, &bookmarks)? {
        push(&mut out, "the data", "the bookmark is not in Thoron's bookmarks");
    }
    if !py::eq_of(get("history")?, &json!([HISTORY])) {
        push(
            &mut out,
            "the data",
            format!(
                "the history entry is not in Thoron's history: {}",
                py::str_of(get("history")?)
            ),
        );
    }
    let text = py::or_else(get("report")?.cloned().unwrap_or(Value::Null), json!(""));
    if !py::truthy(&text) {
        push(&mut out, "the report", "there is no import report");
    } else {
        for secret in [
            "example.org",
            "example.net",
            KEYRING_PASSWORD.password,
            FIXED_PASSWORD.password,
            COOKIE.value,
            KEYRING_PASSWORD.username,
        ] {
            if py::in_of(secret, &text)? {
                push(
                    &mut out,
                    "the report",
                    format!("the report holds a value ({}...)", head(secret, 12)),
                );
            }
        }
        if !py::in_of("Thorium", &text)? {
            push(&mut out, "the report", "the report does not name Thorium");
        }
    }
    if !py::truthy_of(get("before")?) || !py::eq_of(get("before")?, get("after")?.unwrap_or(&Value::Null)) {
        let before = or_dict(get("before")?);
        let after = or_dict(get("after")?);
        // `set(before) | set(after)`: each set is made whole before the next (its items must be hashable)
        let as_set = |v: &Value| -> Result<Vec<Value>> {
            let items = py::iter_of(v)?;
            if let Some(k) = items.iter().find(|k| matches!(k, Value::List(_) | Value::Map(_))) {
                return Err(thoron_qa::error::Error::Type(format!(
                    "unhashable type: '{}'",
                    k.type_name()
                )));
            }
            Ok(items)
        };
        let mut keys: Vec<Value> = Vec::new();
        for k in as_set(&before)?.into_iter().chain(as_set(&after)?) {
            if !keys.iter().any(|x| py::eq(x, &k)) {
                keys.push(k);
            }
        }
        let mut changed = Vec::new();
        for k in keys {
            // `(found.get("before") or {}).get(k)`: a key that is not a text is in no dict the probe wrote
            let of = |m: &Value| -> Result<Value> {
                match &k {
                    Value::Str(t) => Ok(py::get_of(m, &t.to_string_lossy())?.cloned().unwrap_or(Value::Null)),
                    _ => {
                        py::get_of(m, "")?;
                        Ok(Value::Null)
                    }
                }
            };
            if !py::eq(&of(&before)?, &of(&after)?) {
                changed.push(k);
            }
        }
        let changed = py::sorted(&Value::List(changed))?;
        push(
            &mut out,
            "untouched",
            format!("Thorium's files changed: {}", py::str(&Value::List(changed))),
        );
    }
    Ok(out)
}

/// One machine: put back to its clean state, both browsers installed with the desktop's keyring, the probe run.
#[allow(clippy::too_many_arguments)]
pub fn run_machine(
    name: &str,
    root: &Path,
    work: &Path,
    deb: &Path,
    upstream: &Path,
    desktop: &str,
    linux_tools: &Path,
) -> Result<(Steps, Value)> {
    vm::restore(root, name)?;
    let folder = work.join(name);
    machine::fresh(&folder)?;
    let script = folder.join("check.sh");
    let mut extra = Vec::new();
    if desktop == "kde" {
        // KDE's KWallet, made and opened as at sign-in (linux-keyring-check --desktop kde)
        fs::write(&script, vm::waiting_for_dpkg_lock(KDE_SCRIPT))?;
        fs::write(folder.join("kde-session.sh"), KDE_SESSION)?;
        extra.push(COMMAND.to_string());
    } else {
        fs::write(&script, vm::waiting_for_dpkg_lock(SCRIPT))?;
    }
    let tools = folder.join("tools");
    machine::linux_tools(linux_tools, &tools, &PROGRAMS)?;
    let mut args = vec![
        "bash".to_string(),
        wsl_path(&script)?,
        wsl_path(&folder)?,
        wsl_path(deb)?,
        wsl_path(upstream)?,
        wsl_path(&tools)?,
    ];
    args.extend(extra);
    let done = machine::as_root(name, &args, 2400.0)?;
    machine::keep(&folder.join("run-output.txt"), &done)?;
    let out = folder.join("out");
    if read(&out, "install_exit") != "0" {
        let issue = format!(
            "the packages did not install: {}",
            tail(&read(&out, "apt-install.txt"), 400)
        );
        return Ok((vec![("install".into(), vec![issue])], json!({})));
    }
    let found = probe_results(&read(&out, "probe.json"));
    if !py::truthy(&found) {
        let issue = format!("the probe wrote nothing: {}", tail(&read(&out, "probe.txt"), 400));
        return Ok((vec![("probe".into(), vec![issue])], json!({})));
    }
    Ok((problems(&found)?, found))
}

/// The command line.
pub type Options = keyring::Options;

pub fn main(a: &Options, out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    let mut failed = 0;
    for name in machine::machines(&a.machines) {
        let kind = if a.desktop == "kde" {
            "KDE, KWallet"
        } else {
            "GNOME, its keyring"
        };
        let _ = writeln!(out, "== {name} ({kind})");
        let found = run_machine(
            &name,
            &a.root,
            &machine::resolve(&a.work),
            &machine::resolve(&a.deb),
            &machine::resolve(&a.upstream),
            &a.desktop,
            &a.linux_tools,
        );
        match found {
            Ok((steps, _)) => failed += machine::print_steps(out, &steps),
            Err(e) => return machine::stopped(err, &e),
        }
    }
    machine::verdict(out, "LINUX SETTINGS IMPORT CHECK", failed)
}

pub fn cli(argv: &[String], out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    let (opts, probe_opts) = (check_opts(), probe_opts());
    let prog = format!("{} {COMMAND}", cli::PROGRAM);
    let (a, is_probe) = match cli::parse_with_probe(&prog, DOC, &opts, &probe_opts, argv, out, err) {
        Ok(parsed) => parsed,
        Err(code) => return code,
    };
    let path = |name: &str| PathBuf::from(a.get(name).unwrap_or_default());
    if is_probe {
        let store = a.get("--store").unwrap_or("gnome-libsecret");
        return probe(&path("--tools"), &path("--out"), store).unwrap_or_else(|e| machine::stopped(err, &e));
    }
    let needed = ["--deb", "--upstream", "--root", "--work", "--linux-tools"];
    if needed.iter().any(|n| a.get(n).is_none()) {
        return cli::error(
            &cli::usage_with_probe(&prog, &opts),
            &prog,
            "--deb, --upstream, --root, --work and --linux-tools are needed",
            err,
        );
    }
    let options = Options {
        deb: path("--deb"),
        upstream: path("--upstream"),
        root: path("--root"),
        work: path("--work"),
        machines: a.list("--machine"),
        desktop: a.get("--desktop").unwrap_or("gnome").to_string(),
        linux_tools: path("--linux-tools"),
    };
    main(&options, out, err)
}
