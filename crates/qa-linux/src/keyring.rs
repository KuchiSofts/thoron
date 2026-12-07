// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! `thoron-qa-linux linux-keyring-check`: saved passwords on Linux with GNOME's keyring or KDE's KWallet (ROADMAP
//! P3.16, P5.8), run on Windows. Its whole description, its help, is [`DOC`]; `probe` is the part that runs inside the
//! test machine (Linux only). The KDE scripts and the browser on its password page are thoron-qa's
//! ([`thoron_qa::linux_keyring_check`]), which the settings import check shares.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use regex::Regex;
use thoron_common::pyargs::{Kind, Opt};
use thoron_common::pyjson::{json, Value};
use thoron_qa::error::{Error, Result};
use thoron_qa::linux_keyring_check::SavedPassword;
use thoron_qa::linux_package_check::{read, wsl_path};
use thoron_qa::py;
use thoron_qa::wsl_test_vm as vm;

use crate::cli;
use crate::dark_mode::probe_results;
use crate::machine::{self, push, repr, tail, Steps};

pub use crate::texts::{KEYRING_DOC as DOC, KEYRING_SCRIPT as SCRIPT};
pub use thoron_qa::linux_keyring_check::{KDE_SCRIPT, KDE_SESSION};

pub const FIRST: SavedPassword<'static> = SavedPassword {
    url: "https://example.org/login",
    username: "thoron-keyring-test",
    password: "made-up-secret-one",
};
pub const SECOND: SavedPassword<'static> = SavedPassword {
    url: "https://example.com/sign-in",
    username: "thoron-keyring-test",
    password: "made-up-secret-two",
};
pub const STEPS: [&str; 4] = ["thorium saves", "imported", "thoron saves", "one key"];

/// The programs of the Linux build that go into the machine.
pub const PROGRAMS: [&str; 2] = ["thoron-qa-linux", "thoron-import-profile"];

// ----- inside the test machine ------------------------------------------------------------------------------------

#[cfg(unix)]
pub use probe::{plain_in, probe, stored};

#[cfg(unix)]
mod probe {
    use std::path::Path;
    use std::process::Command;

    use thoron_common::pyjson::{json, Map, Value};
    use thoron_common::sqlite::{self, Connection};
    use thoron_qa::error::{Error, Result};
    use thoron_qa::files;
    use thoron_qa::linux_keyring_check::Browser;
    use thoron_qa::process;
    use thoron_qa::py;

    use super::{FIRST, SECOND};
    use crate::dark_mode::named;
    use crate::machine::tail;

    fn db_error(e: sqlite::Error) -> Error {
        Error::Runtime(format!("sqlite3.{}", e.python_name()))
    }

    /// The first three bytes of every saved password's encrypted value in Login Data ("v11": GNOME's key).
    pub fn stored(profile: &Path) -> Result<Vec<String>> {
        let db = Connection::open(&profile.join("Default").join("Login Data"), true).map_err(db_error)?;
        let rows = db.rows("SELECT password_value FROM logins", &[]).map_err(db_error)?;
        Ok(rows
            .iter()
            .map(|row| {
                let value: &[u8] = match row.first() {
                    Some(sqlite::Value::Blob(bytes)) => bytes,
                    Some(sqlite::Value::Text(text)) => text.as_bytes(),
                    _ => &[],
                };
                value[..value.len().min(3)]
                    .iter()
                    .map(|&b| if b < 128 { b as char } else { '\u{fffd}' })
                    .collect()
            })
            .collect())
    }

    /// Whether a made-up password is in Login Data as it is.
    pub fn plain_in(profile: &Path) -> Result<bool> {
        let data = std::fs::read(profile.join("Default").join("Login Data"))?;
        Ok([FIRST, SECOND]
            .iter()
            .any(|e| data.windows(e.password.len()).any(|w| w == e.password.as_bytes())))
    }

    /// Run in the machine's D-Bus session: Thorium saves, the profile is copied, Thoron reads and saves.
    pub fn probe(tools: &Path, out: &Path, store: &str) -> Result<u8> {
        let home = std::path::PathBuf::from(std::env::var_os("HOME").unwrap_or_default());
        let thorium = home.join(".config/thorium");
        let thoron = home.join(".config/thoron");
        let mut found = Map::new();
        let done = (|| -> Result<()> {
            let mut b = Browser::start("/usr/bin/thorium-browser", &thorium, store)?;
            found.insert("thorium_added".into(), b.add(&FIRST)?);
            py::sleep(3.0);
            b.close();
            found.insert("thorium_stored".into(), json!(stored(&thorium)?));
            found.insert("thorium_plain".into(), json!(plain_in(&thorium)?));
            py::sleep(35.0); // the copy waits until the closed browser has written its last files
            let copy = process::run(
                Command::new(tools.join("thoron-import-profile"))
                    .arg("--from")
                    .arg(&thorium)
                    .arg("--to")
                    .arg(&thoron),
                Some(600.0),
            )?;
            found.insert("import_exit".into(), json!(copy.code));
            let mut text = copy.stdout.clone();
            text.extend_from_slice(&copy.stderr);
            let text = String::from_utf8_lossy(&text).into_owned();
            found.insert("import_text".into(), json!(tail(&text, 600)));
            let mut b = Browser::start("/usr/bin/thoron-browser", &thoron, store)?;
            found.insert("imported_readable".into(), b.readable()?);
            found.insert("thoron_added".into(), b.add(&SECOND)?);
            py::sleep(3.0);
            b.close();
            let mut b = Browser::start("/usr/bin/thoron-browser", &thoron, store)?;
            found.insert("after_restart".into(), b.readable()?);
            b.close();
            found.insert("thoron_stored".into(), json!(stored(&thoron)?));
            found.insert("thoron_plain".into(), json!(plain_in(&thoron)?));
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

/// `entry["url"].split("/")[2]`: the site of a saved password.
pub fn site(entry: &SavedPassword) -> String {
    entry.url.split('/').nth(2).unwrap_or_default().to_string()
}

/// Whether `readable` (site: what the page read back) has the password of `entry` readable.
pub fn readable_has(readable: &Value, entry: &SavedPassword) -> bool {
    let site = site(entry);
    readable
        .as_object()
        .is_some_and(|map| map.iter().any(|(s, text)| s.contains(&site) && text == entry.password))
}

/// `any(_site(entry) in site and text == entry["password"] for site, text in readable.items())`, as Python ran it
/// on what the probe wrote: `.items()` of what is not a dict is AttributeError.
pub fn has_password(readable: &Value, entry: &SavedPassword) -> Result<bool> {
    let Value::Map(map) = readable else {
        return Err(Error::Attribute(format!(
            "'{}' object has no attribute 'items'",
            readable.type_name()
        )));
    };
    let site = site(entry);
    Ok(map
        .iter()
        .any(|(s, text)| s.contains_text(&site.as_str().into()) && py::eq(text, &json!(entry.password))))
}

/// `found.get(key) or {}`.
pub fn or_empty(found: &Value, key: &str) -> Value {
    found
        .get(key)
        .filter(|v| py::truthy(v))
        .cloned()
        .unwrap_or_else(|| json!({}))
}

fn names(gdbus_reply: &str) -> Vec<String> {
    static RE: OnceLock<Regex> = OnceLock::new();
    let re = RE.get_or_init(|| Regex::new(r"'([^']*)'").expect("a fixed pattern"));
    re.captures_iter(gdbus_reply).map(|c| c[1].to_string()).collect()
}

/// KWallet's `kdewallet` after the run: its folder `Chromium Keys` holds `Chromium Safe Storage` and nothing else,
/// and neither browser made a folder of its own.
pub fn wallet_problems(folders: &str, chromium_keys: &str) -> Vec<String> {
    let mut issues = Vec::new();
    let found = names(folders);
    if !found.iter().any(|n| n == "Chromium Keys") {
        issues.push(format!(
            "the wallet has no `Chromium Keys` folder (its folders: {})",
            repr(py::strip(folders))
        ));
    }
    for own in ["Thorium Keys", "Thoron Keys"] {
        if found.iter().any(|n| n == own) {
            issues.push(format!("the wallet has a folder of its own, `{own}`"));
        }
    }
    if names(chromium_keys) != ["Chromium Safe Storage"] {
        issues.push(format!(
            "`Chromium Keys` holds {} (want only `Chromium Safe Storage`)",
            repr(py::strip(chromium_keys))
        ));
    }
    issues
}

/// What failed, by step; `keyring` is GNOME's (secret-tool's lists by application), `wallet` what
/// [`wallet_problems`] found in KWallet instead.
pub fn problems(found: &Value, keyring: &[(&str, String)], wallet: Option<Vec<String>>) -> Result<Steps> {
    let mut out = machine::steps(&STEPS);
    let get = |key: &str| py::get_of(found, key);
    if py::truthy_of(get("error")?) {
        push(
            &mut out,
            "thorium saves",
            format!("the probe stopped: {}", py::str(py::index_of(found, "error")?)),
        );
    }
    if !py::eq_of(get("thorium_added")?, &json!("added"))
        || !py::eq_of(get("thorium_stored")?, &json!(["v11"]))
        || py::truthy_of(get("thorium_plain")?)
    {
        push(
            &mut out,
            "thorium saves",
            format!(
                "Thorium: added {}, stored as {}, plain text in the file: {}",
                py::repr_of(get("thorium_added")?),
                py::repr_of(get("thorium_stored")?),
                py::str_of(get("thorium_plain")?)
            ),
        );
    }
    let readable = py::or_else(get("imported_readable")?.cloned().unwrap_or(Value::Null), json!({}));
    if !py::eq_of(get("import_exit")?, &json!(0)) {
        push(
            &mut out,
            "imported",
            format!("the copy failed: {}", py::repr_of(get("import_text")?)),
        );
    }
    if !has_password(&readable, &FIRST)? {
        push(
            &mut out,
            "imported",
            format!("Thoron does not read Thorium's password: {}", py::str(&readable)),
        );
    }
    let after = py::or_else(get("after_restart")?.cloned().unwrap_or(Value::Null), json!({}));
    for entry in [FIRST, SECOND] {
        if !has_password(&after, &entry)? {
            push(
                &mut out,
                "thoron saves",
                format!("after a restart {} is not readable: {}", site(&entry), py::str(&after)),
            );
        }
    }
    // `found.get("thoron_added") != "added" or sorted(found.get("thoron_stored") or []) != [...] or ...`: `or`
    // stops at the first true part, so sorted runs only when Thoron's password was added
    let thoron_bad = !py::eq_of(get("thoron_added")?, &json!("added"))
        || {
            let stored = py::sorted(&py::or_else(
                get("thoron_stored")?.cloned().unwrap_or(Value::Null),
                json!([]),
            ))?;
            !py::eq(&Value::List(stored), &json!(["v11", "v11"]))
        }
        || py::truthy_of(get("thoron_plain")?);
    if thoron_bad {
        push(
            &mut out,
            "thoron saves",
            format!(
                "Thoron: added {}, stored as {}, plain text in the file: {}",
                py::repr_of(get("thoron_added")?),
                py::repr_of(get("thoron_stored")?),
                py::str_of(get("thoron_plain")?)
            ),
        );
    }
    if let Some(wallet) = wallet {
        machine::extend(&mut out, "one key", wallet);
        return Ok(out);
    }
    let of = |app: &str| {
        keyring
            .iter()
            .find(|(name, _)| *name == app)
            .map(|(_, text)| text.as_str())
            .unwrap_or("")
    };
    let keys = of("chromium")
        .split("[/")
        .filter(|block| block.contains("Chromium Safe Storage"))
        .count();
    if keys != 1 {
        push(
            &mut out,
            "one key",
            format!("{keys} `Chromium Safe Storage` entries in the keyring (want 1)"),
        );
    }
    for app in ["thorium", "thoron"] {
        if of(app).contains("label = ") {
            push(
                &mut out,
                "one key",
                format!("the keyring holds an entry of its own for {app}"),
            );
        }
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
    out: &mut dyn Write,
) -> Result<Steps> {
    vm::restore(root, name)?;
    let folder = work.join(name);
    machine::fresh(&folder)?;
    let script = folder.join("check.sh");
    let kde = desktop == "kde";
    fs::write(&script, if kde { KDE_SCRIPT } else { SCRIPT })?;
    if kde {
        fs::write(folder.join("kde-session.sh"), KDE_SESSION)?;
    }
    let tools = folder.join("tools");
    machine::linux_tools(linux_tools, &tools, &PROGRAMS)?;
    let args = vec![
        "bash".to_string(),
        wsl_path(&script)?,
        wsl_path(&folder)?,
        wsl_path(deb)?,
        wsl_path(upstream)?,
        wsl_path(&tools)?,
    ];
    let done = machine::as_root(name, &args, 1800.0)?;
    machine::keep(&folder.join("run-output.txt"), &done)?;
    let results = folder.join("out");
    let r = |n: &str| read(&results, n);
    if r("install_exit") != "0" {
        return Ok(vec![(
            "install".into(),
            vec![format!(
                "the packages did not install: {}",
                tail(&r("apt-install.txt"), 400)
            )],
        )]);
    }
    let found = probe_results(&r("probe.json"));
    if !py::truthy(&found) {
        return Ok(vec![(
            "probe".into(),
            vec![format!("the probe wrote nothing: {}", tail(&r("probe.txt"), 400))],
        )]);
    }
    if kde {
        let _ = writeln!(
            out,
            "   KWallet {}; the wallet opened at sign-in: {}",
            r("kde"),
            r("wallet-open.txt")
        );
        let wallet = wallet_problems(&r("wallet-folders.txt"), &r("wallet-chromium-keys.txt"));
        return problems(&found, &[], Some(wallet));
    }
    let keyring: Vec<(&str, String)> = ["chromium", "thorium", "thoron"]
        .into_iter()
        .map(|app| (app, r(&format!("keyring-{app}.txt"))))
        .collect();
    problems(&found, &keyring, None)
}

/// The command line.
pub struct Options {
    pub deb: PathBuf,
    pub upstream: PathBuf,
    pub root: PathBuf,
    pub work: PathBuf,
    pub machines: Vec<String>,
    pub desktop: String,
    pub linux_tools: PathBuf,
}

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
            out,
        );
        match found {
            Ok(steps) => failed += machine::print_steps(out, &steps),
            Err(e) => return machine::stopped(err, &e),
        }
    }
    machine::verdict(out, "LINUX KEYRING CHECK", failed)
}

/// The options of `probe`, as this check and the settings import check have them.
pub fn probe_opts() -> [Opt; 3] {
    [
        Opt::new("--tools", Kind::Text).required(),
        Opt::new("--out", Kind::Text).required(),
        Opt::new("--store", Kind::Text).help("\"desktop\": the browser chooses (no --password-store)"),
    ]
}

/// The options of the check, as this check and the settings import check have them.
pub fn check_opts() -> [Opt; 7] {
    [
        Opt::new("--deb", Kind::Text),
        Opt::new("--upstream", Kind::Text),
        Opt::new("--root", Kind::Text),
        Opt::new("--work", Kind::Text),
        Opt::new("--machine", Kind::List),
        Opt::new("--desktop", Kind::Text).choices(&["gnome", "kde"]),
        Opt::new("--linux-tools", Kind::Text).help(cli::LINUX_TOOLS),
    ]
}

pub fn cli(argv: &[String], out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    let (opts, probe_opts) = (check_opts(), probe_opts());
    let prog = format!("{} linux-keyring-check", cli::PROGRAM);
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
