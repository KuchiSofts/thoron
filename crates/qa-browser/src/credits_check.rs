// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! `thoron-qa-browser credits-check`: chrome://credits lists what Thoron is built from, checked offline (ROADMAP P2.5).

use std::io::Write;
use std::path::{Path, PathBuf};

use thoron_common::pyjson::Value;
use thoron_qa::adblock_site_switch_check::devtools_port;
use thoron_qa::error::{Error, Result};
use thoron_qa::{files, py};

use crate::util;

/// The module's docstring: the help of `thoron-qa-browser credits-check`.
pub const DOC: &str = r#"chrome://credits lists what Thoron is built from, checked offline (ROADMAP P2.5).

Chromium's credits page lists its own third-party code. Thoron adds what it is built from besides that:
Thorium, uBlock Origin's scriptlets and resources, the filter lists it ships, the patch sources, and the
ad-blocking engine (adblock-rust). The page is made at build time from the third-party folders the browser
depends on, so an entry is missing when its folder is not one of them. Steps:

    listed    each entry is on the page, with a licence text of its own
    texts     Thorium's entry carries the BSD licence with its copyright line, the uBlock Origin entry the
              GNU General Public License version 3, the filter lists' entry names every shipped list

    thoron-qa-browser credits-check --browser <out>\thoron.exe --work <scratch dir>
Exit status 0 only when every step passes.
"#;

pub const PAGE: &str = "chrome://credits/";
/// The entries, by the name the page shows.
pub const ENTRIES: [&str; 5] = [
    "Thorium",
    "uBlock Origin scriptlets and redirect resources",
    "Filter lists shipped with Thoron adblock",
    "Patches from other browser projects",
    "adblock",
];
/// What an entry's licence text must hold.
pub const TEXTS: [(&str, &[&str]); 4] = [
    ("Thorium", &["BSD 3-Clause License", "Alexander Frick"]),
    (
        "uBlock Origin scriptlets and redirect resources",
        &["GNU GENERAL PUBLIC LICENSE", "Version 3, 29 June 2007"],
    ),
    (
        "Filter lists shipped with Thoron adblock",
        &[
            "EasyList and EasyPrivacy",
            "uBlock filters",
            "Online Malicious URL Blocklist",
            "Creative Commons Attribution-ShareAlike 3.0 Unported",
        ],
    ),
    (
        "Patches from other browser projects",
        &["Bromite and Cromite", "ungoogled-chromium", "PATCH_LICENSES.md"],
    ),
];
/// Each product of the page: its name and its licence text.
pub const READ: &str = r#"JSON.stringify(Array.from(document.querySelectorAll('.product')).map((p) => ({
  name: (p.querySelector('.title') || {}).textContent || '',
  text: (p.querySelector('.licence, .license') || {}).textContent || '',
})))"#;

fn field(p: &Value, key: &str) -> Result<String> {
    p.get(key).map(py::str).ok_or_else(|| Error::key(key))
}

/// `{p["name"].strip(): p[key]}`: a later product of the same name counts.
fn by_name(products: &[Value], key: &str) -> Result<Vec<(String, String)>> {
    let mut out: Vec<(String, String)> = Vec::new();
    for p in products {
        let name = py::strip(&field(p, "name")?).to_string();
        let value = field(p, key)?;
        match out.iter_mut().find(|(n, _)| *n == name) {
            Some(entry) => entry.1 = value,
            None => out.push((name, value)),
        }
    }
    Ok(out)
}

fn lookup<'a>(names: &'a [(String, String)], name: &str) -> Option<&'a str> {
    names.iter().find(|(n, _)| n == name).map(|(_, v)| v.as_str())
}

pub fn listed_problems(products: &[Value]) -> Result<Vec<String>> {
    let mut names: Vec<(String, Value)> = Vec::new();
    for p in products {
        let name = py::strip(&field(p, "name")?).to_string();
        match names.iter_mut().find(|(n, _)| *n == name) {
            Some(entry) => entry.1 = p.clone(),
            None => names.push((name, p.clone())),
        }
    }
    let repr = thoron_common::python::repr;
    let mut out: Vec<String> = ENTRIES
        .iter()
        .filter(|name| !names.iter().any(|(n, _)| n == *name))
        .map(|name| format!("listed: {} is not on the page", repr(name)))
        .collect();
    for name in ENTRIES {
        if let Some((_, p)) = names.iter().find(|(n, _)| n == name) {
            if py::strip(&field(p, "text")?).chars().count() < 100 {
                out.push(format!("listed: {} has no licence text", repr(name)));
            }
        }
    }
    Ok(out)
}

pub fn texts_problems(products: &[Value]) -> Result<Vec<String>> {
    let names = by_name(products, "text")?;
    let repr = thoron_common::python::repr;
    let mut out = Vec::new();
    for (name, wants) in TEXTS {
        let Some(text) = lookup(&names, name) else {
            continue;
        };
        for want in wants {
            if !text.contains(want) {
                out.push(format!("texts: {} does not hold {}", repr(name), repr(want)));
            }
        }
    }
    Ok(out)
}

/// The check; its problems.
pub fn run(browser: &Path, work: &Path, out: &mut dyn Write) -> Result<Vec<String>> {
    let profile = files::mkdtemp("credits-", work)?;
    let args = vec![
        util::text(browser),
        "--headless=new".into(),
        format!("--user-data-dir={}", util::text(&profile)),
        "--no-first-run".into(),
        "--no-default-browser-check".into(),
        "--disable-background-networking".into(),
        "--disable-component-update".into(),
        "--host-resolver-rules=MAP * ~NOTFOUND, EXCLUDE 127.0.0.1".into(),
        "--remote-debugging-address=127.0.0.1".into(),
        "--remote-debugging-port=0".into(),
        "about:blank".into(),
    ];
    let mut proc = util::start(&args)?;
    let mut port = None;
    let mut problems = Vec::new();
    let ran = (|| -> Result<()> {
        let found = devtools_port(&profile)?;
        port = Some(found);
        let mut ws = util::open_tab(found, PAGE)?;
        py::sleep(4.0);
        let reply = util::evaluate(&mut ws, READ)?;
        ws.close();
        let products = util::loads_or(&util::result_value(&reply)?, "[]")?;
        let products = products
            .as_array()
            .cloned()
            .ok_or_else(|| Error::Value(format!("not a list: {}", py::repr(&products))))?;
        let steps = [
            ("listed", listed_problems(&products)?),
            ("texts", texts_problems(&products)?),
        ];
        for (name, found) in steps {
            let _ = writeln!(
                out,
                "{}  {name}: {} entries on the page",
                if found.is_empty() { "PASS" } else { "FAIL" },
                products.len()
            );
            problems.extend(found);
        }
        Ok(())
    })();
    let uncaught = match ran {
        Err(e) if util::caught(&e) => {
            problems.push(format!("the run failed: {e}"));
            None
        }
        Err(e) => Some(e),
        Ok(()) => None,
    };
    util::close_or_stop(port, &mut proc, &profile)?;
    files::rmtree(&profile);
    match uncaught {
        Some(e) => Err(e),
        None => Ok(problems),
    }
}

/// The command line.
pub struct Options {
    pub browser: PathBuf,
    pub work: PathBuf,
}

/// `main()` once the command line is read; the exit code.
pub fn main(a: &Options, out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    let problems = match std::fs::create_dir_all(&a.work)
        .map_err(Error::from)
        .and_then(|()| run(&thoron_common::paths::resolve(&a.browser), &a.work, out))
    {
        Ok(problems) => problems,
        Err(e) => return util::complain(err, &e),
    };
    for problem in &problems {
        let _ = writeln!(out, "{problem}");
    }
    if problems.is_empty() {
        let _ = writeln!(out, "CREDITS CHECK: PASSED");
        0
    } else {
        let _ = writeln!(out, "CREDITS CHECK: FAILED ({} problem(s))", problems.len());
        1
    }
}
