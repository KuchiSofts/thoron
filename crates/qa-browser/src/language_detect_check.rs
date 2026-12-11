// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! `thoron-qa-browser language-detect-check`: a page's language is found without a download from Google, checked
//! offline (ROADMAP S.15).

use std::io::Write;
use std::path::{Path, PathBuf};

use thoron_common::pyjson::Value;
use thoron_qa::adblock_site_switch_check::{devtools_port, open};
use thoron_qa::cdp::WebSocket;
use thoron_qa::error::{Error, Result};
use thoron_qa::http::Server;
use thoron_qa::{files, py};

use crate::util;

/// The module's docstring: the help of `thoron-qa-browser language-detect-check`.
pub const DOC: &str = r#"A page's language is found without a download from Google, checked offline (ROADMAP S.15).

Chromium finds a page's language (for "Translate this page?") with a model it downloads from Google's
optimization guide at every start. Thoron does not ask that service, so it uses the detector that is built in
(CLD3). Here local pages (127.0.0.1) in three languages are opened while `chrome://translate-internals` is
open, which lists what was detected for each page; no outside name can be resolved, so nothing leaves the PC
and no model can arrive. Steps:

    plain     pages that do not say their language (French, English): the detector names it
    declared  a page that says its language (Spanish, `<html lang="es">`): the same language is adopted
    built-in  every detection was made by the built-in detector (CLD3)

    thoron-qa-browser language-detect-check --browser <out>\thoron.exe --work <scratch dir>
Exit status 0 only when every step passes.
"#;

pub const INTERNALS_URL: &str = "chrome://translate-internals/";
pub const BUILT_IN: &str = "CLD3";
pub const WAIT_S: f64 = 6.0;
pub const FRENCH: &str = "Le petit village se trouve au bord de la rivière, entre deux collines couvertes de forêts. \
                          Chaque matin, le boulanger ouvre sa boutique avant le lever du soleil et les habitants \
                          viennent chercher leur pain encore chaud. Les enfants traversent le vieux pont de pierre \
                          pour aller à l'école, pendant que les pêcheurs préparent leurs filets. Le dimanche, tout le \
                          monde se retrouve sur la place du marché pour acheter des légumes, du fromage et des \
                          fleurs.";
pub const ENGLISH: &str = "The small village lies beside the river, between two hills covered with forest. Every \
                           morning the baker opens his shop before sunrise and the neighbours come to fetch their \
                           bread while it is still warm. The children cross the old stone bridge on their way to \
                           school, while the fishermen get their nets ready. On Sunday everybody meets in the market \
                           square to buy vegetables, cheese and flowers.";
pub const SPANISH: &str = "El pequeño pueblo está a la orilla del río, entre dos colinas cubiertas de bosques. Cada \
                           mañana el panadero abre su tienda antes de que salga el sol y los vecinos vienen a buscar \
                           su pan todavía caliente. Los niños cruzan el viejo puente de piedra para ir a la escuela, \
                           mientras los pescadores preparan sus redes. El domingo todo el mundo se encuentra en la \
                           plaza del mercado para comprar verduras, queso y flores.";
/// path -> (the language the page says it is in, its text, the language it is in)
pub const PAGES: [(&str, (&str, &str, &str)); 3] = [
    ("/plain-fr", ("", FRENCH, "fr")),
    ("/plain-en", ("", ENGLISH, "en")),
    ("/declared-es", ("es", SPANISH, "es")),
];
pub const READ_LOG: &str = r#"(() => JSON.stringify(Array.from(document.querySelectorAll('#tabpanel-detection-logs tbody tr'),
  (tr) => { const cell = (name) => (tr.querySelector('.detection-logs-' + name) || {}).textContent || '';
    return {url: cell('url'), declared: cell('html-root-language'), detected: cell('cld-language'),
            by: cell('detection-model-version'), adopted: cell('adopted-language')}; })))()"#;

/// One row of the internals page's detection log.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Row {
    pub url: String,
    pub declared: String,
    pub detected: String,
    pub by: String,
    pub adopted: String,
}

pub fn page(declared: &str, text: &str) -> Vec<u8> {
    let lang = if declared.is_empty() {
        String::new()
    } else {
        format!(" lang=\"{declared}\"")
    };
    let paragraphs: String = (0..3).map(|_| format!("<p>{text}</p>")).collect();
    format!(
        "<!doctype html><html{lang}><head><meta charset=\"utf-8\"><title>page</title></head>\
         <body><h1>page</h1>{paragraphs}</body></html>"
    )
    .into_bytes()
}

/// The language code of what the internals page shows ("fr - French", "fr", "").
pub fn code(shown: &str) -> String {
    let first = py::strip(shown).split(' ').next().unwrap_or("");
    first.split('-').next().unwrap_or("").to_lowercase()
}

/// `code(value)` of a cell as Python ran it: what is not a text has no `strip` (AttributeError).
fn code_of(value: &Value) -> Result<String> {
    Ok(code(&py::text_for(value, "strip")?))
}

/// `r.get("url", "").split("?")[0]`.
fn path_of(row: &Value) -> Result<String> {
    let empty = Value::Str("".into());
    let url = py::text_for(py::get_of(row, "url")?.unwrap_or(&empty), "split")?;
    Ok(url.split('?').next().unwrap_or("").to_string())
}

/// `row_for(rows, path)`: the last row whose address ends with `path`.
pub fn row_for(rows: &Value, path: &str) -> Result<Option<Value>> {
    let mut found = None;
    for r in py::iter_of(rows)? {
        if path_of(&r)?.ends_with(path) {
            found = Some(r);
        }
    }
    Ok(found)
}

pub fn plain_problems(rows: &Value) -> Result<Vec<String>> {
    let repr = thoron_common::python::repr;
    let mut out = Vec::new();
    for (path, (declared, _, language)) in PAGES {
        if !declared.is_empty() {
            continue;
        }
        match row_for(rows, path)? {
            None => out.push(format!("plain: no detection was listed for {path}")),
            Some(row) => {
                let detected = py::index_of(&row, "detected")?;
                let wrong = code_of(detected)? != language || code_of(py::index_of(&row, "adopted")?)? != language;
                if wrong {
                    out.push(format!(
                        "plain: {path} is in {}; detected {}, adopted {}",
                        repr(language),
                        py::repr(detected),
                        py::repr(py::index_of(&row, "adopted")?)
                    ));
                }
            }
        }
    }
    Ok(out)
}

pub fn declared_problems(rows: &Value) -> Result<Vec<String>> {
    let repr = thoron_common::python::repr;
    let mut out = Vec::new();
    for (path, (declared, _, language)) in PAGES {
        if declared.is_empty() {
            continue;
        }
        match row_for(rows, path)? {
            None => out.push(format!("declared: no detection was listed for {path}")),
            Some(row) => {
                let adopted = py::index_of(&row, "adopted")?;
                if code_of(adopted)? != language {
                    out.push(format!(
                        "declared: {path} says {} and is in {}; adopted {}",
                        repr(declared),
                        repr(language),
                        py::repr(adopted)
                    ));
                }
            }
        }
    }
    Ok(out)
}

pub fn built_in_problems(rows: &Value) -> Result<Vec<String>> {
    let mut seen = Vec::new();
    for r in py::iter_of(rows)? {
        // `any(r.get("url", "").split("?")[0].endswith(p) for p in PAGES)`
        let path = path_of(&r)?;
        if PAGES.iter().any(|(p, _)| path.ends_with(p)) {
            seen.push(r);
        }
    }
    if seen.is_empty() {
        return Ok(vec!["built-in: no detection was listed".into()]);
    }
    let mut other = Vec::new();
    for r in &seen {
        let by = py::strip(&py::text_for(py::index_of(r, "by")?, "strip")?).to_string();
        if by != BUILT_IN {
            other.push(by);
        }
    }
    other.sort_by(|a, b| a.chars().map(u32::from).cmp(b.chars().map(u32::from)));
    other.dedup();
    if other.is_empty() {
        Ok(Vec::new())
    } else {
        Ok(vec![format!(
            "built-in: detections were made by {}, not only by {BUILT_IN}",
            thoron_common::python::list(&other)
        )])
    }
}

/// `[(r["url"].rsplit("/", 1)[-1], r["detected"], r["adopted"], r["by"]) for r in rows]`, as printed.
pub fn shown(rows: &Value) -> Result<String> {
    let mut parts = Vec::new();
    for r in py::iter_of(rows)? {
        let url = py::text_for(py::index_of(&r, "url")?, "rsplit")?;
        let last = Value::Str(url.rsplit('/').next().unwrap_or("").into());
        let items = [
            last,
            py::index_of(&r, "detected")?.clone(),
            py::index_of(&r, "adopted")?.clone(),
            py::index_of(&r, "by")?.clone(),
        ];
        parts.push(format!(
            "({})",
            items.iter().map(py::repr).collect::<Vec<_>>().join(", ")
        ));
    }
    Ok(format!("[{}]", parts.join(", ")))
}

/// The local pages, served from when this is made until it is dropped.
pub fn pages() -> Result<Server> {
    Ok(Server::start(|request, reply| {
        if request.method != "GET" {
            let _ = reply.send_error(501, Some(&format!("Unsupported method ('{}')", request.method)));
            return;
        }
        let path = request.path.split('?').next().unwrap_or("");
        let found = PAGES.iter().find(|(p, _)| *p == path);
        let body = found.map_or_else(|| b"none".to_vec(), |(_, (declared, text, _))| page(declared, text));
        reply.send_response(if found.is_some() { 200 } else { 404 });
        reply.send_header("Content-Type", "text/html; charset=utf-8");
        reply.send_header("Content-Length", &body.len().to_string());
        if reply.end_headers().is_ok() {
            let _ = reply.write(&body);
        }
    })?)
}

impl Row {
    /// The row as the internals page's script gives it.
    pub fn value(&self) -> Value {
        thoron_common::pyjson::json!({"url": self.url, "declared": self.declared, "detected": self.detected,
                                       "by": self.by, "adopted": self.adopted})
    }
}

/// The check; its problems.
pub fn run(browser: &Path, work: &Path, out: &mut dyn Write) -> Result<Vec<String>> {
    let profile = files::mkdtemp("language-", work)?;
    let mut problems = Vec::new();
    let mut server = pages()?;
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
    let mut proc = match util::start(&args) {
        Ok(proc) => proc,
        Err(e) => {
            server.shutdown();
            return Err(e);
        }
    };
    let mut port = None;
    let mut ws: Option<WebSocket> = None;
    let ran = (|| -> Result<()> {
        let found = devtools_port(&profile)?;
        port = Some(found);
        let internals = ws.insert(util::open_tab(found, INTERNALS_URL)?);
        py::sleep(3.0);
        for (path, _) in PAGES {
            open(found, &format!("http://127.0.0.1:{}{path}", server.port()))?;
            py::sleep(WAIT_S);
        }
        let reply = util::evaluate(internals, READ_LOG)?;
        let rows = util::loads_or(&util::result_value(&reply)?, "[]")?;
        // the three steps are all worked out before anything is printed, as Python's tuple of them was
        let steps = [
            ("plain", plain_problems(&rows)?),
            ("declared", declared_problems(&rows)?),
            ("built-in", built_in_problems(&rows)?),
        ];
        for (name, found) in steps {
            let shown = shown(&rows)?;
            let _ = writeln!(
                out,
                "{}  {name}: {shown}",
                if found.is_empty() { "PASS" } else { "FAIL" }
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
    if let Some(ws) = ws {
        ws.close();
    }
    let closed = util::close_or_stop(port, &mut proc, &profile);
    if closed.is_ok() {
        files::rmtree(&profile);
    }
    server.shutdown();
    closed?;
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
        let _ = writeln!(out, "LANGUAGE CHECK: PASSED");
        0
    } else {
        let _ = writeln!(out, "LANGUAGE CHECK: FAILED ({} problem(s))", problems.len());
        1
    }
}
