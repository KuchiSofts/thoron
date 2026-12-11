// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! `thoron-qa-adblock-engine adblock-htmlfilter-check`: what uBlock Origin does to an answer before the page reads it
//! (in Firefox; here in every page), checked end to end and offline (ROADMAP P5.66, P5.68): HTML filters (on the
//! page's structure too), `##^responseheader()` and `$replace`, brought by My filters. The whole text is
//! [`crate::texts::HTMLFILTER_DOC`].

use std::io::Write;
use std::path::Path;

use thoron_common::pyjson::{json, Value};
use thoron_qa::adblock_site_switch_check::devtools_port;
use thoron_qa::adblock_syntax_check::launch;
use thoron_qa::error::Result;
use thoron_qa::http::{Protocol, Server};
use thoron_qa::py;

use crate::common::{self, eval_checked, open_tab};
use crate::Options;

pub const SITE: &str = "filter-site.test";
pub const OTHER: &str = "other-site.test";
pub const SPARED: &str = "spared-site.test";
pub const SETTINGS_URL: &str = "chrome://adblock/";
pub const SETTLE_S: f64 = 3.0;
pub const TITLE: &str = "Thoron HTML filter check";
pub const MY_FILTERS: &str = concat!(
    "filter-site.test,spared-site.test##^script:has-text(thoron-detector)\n",
    "filter-site.test##^meta[http-equiv=\"refresh\"]\n",
    "filter-site.test##^responseheader(refresh)\n",
    "||filter-site.test^$replace=/thoronOldWord/thoronNewWord/g\n",
    "spared-site.test#@#^script:has-text(thoron-detector)\n",
    "filter-site.test##^html > head > link[rel=\"canonical\"]:not([href*=\"/recipes/\"]):upward(1) > ",
    "script:has-text(thoron-structure)\n",
    "filter-site.test##^body:not(:has(#player)) > script:has-text(thoron-gtm)\n",
);
pub const PAGE: &str = concat!(
    "<!doctype html><title>Thoron HTML filter check</title><link rel=\"canonical\" href=\"/news/1\">",
    "<script>window.structured = 'thoron-structure';</script>",
    "<script>window.detector = 'thoron-detector';</script>",
    "<script>window.kept = 'thoronOldWord';</script>",
    "<script src=\"/lib.js\"></script>",
    "<p id=\"word\">thoronOldWord</p><script>window.gtm = 'thoron-gtm';</script>",
);
/// Where the structure rules' conditions do not hold: a canonical address under /recipes/, a player.
pub const RECIPES: &str = concat!(
    "<!doctype html><title>Thoron HTML filter check recipes</title><link rel=\"canonical\" href=\"/recipes/1\">",
    "<script>window.structured = 'thoron-structure';</script><div id=\"player\"></div>",
    "<script>window.gtm = 'thoron-gtm';</script>",
);
pub const META_PAGE: &str = concat!(
    "<!doctype html><title>Thoron HTML filter check meta</title>",
    "<meta http-equiv=\"refresh\" content=\"1;url=/gone.html\"><p>meta</p>",
);
pub const LIB: &str = "window.fromLib = 'thoronOldWord';";
pub const READ: &str = concat!(
    "JSON.stringify({detector: window.detector || null, kept: window.kept || null, lib: window.fromLib || null,",
    " structured: window.structured || null, gtm: window.gtm || null,",
    " word: (document.getElementById('word') || {}).textContent || null,",
    " inPage: document.documentElement.outerHTML.includes('thoron-detector'), at: location.pathname})",
);

/// `html_problems()`: the script the rule names must not run nor be in the page; the other one must run.
pub fn html_problems(seen: &Value) -> Result<Vec<String>> {
    let mut out = Vec::new();
    let present = |key: &str| -> Result<bool> { Ok(common::pget(seen, key)?.is_some_and(|v| !v.is_null())) };
    if present("detector")? || py::truthy_of(common::pget(seen, "inPage")?) {
        out.push(format!(
            "html: the script the rule names ran or is in the page ({})",
            py::str(seen)
        ));
    }
    if !present("kept")? {
        out.push(format!("html: the other script did not run ({})", py::str(seen)));
    }
    Ok(out)
}

/// `stay_problems()`: the page must stay where it was.
pub fn stay_problems(step: &str, path: &str, want: &str) -> Vec<String> {
    if path == want {
        Vec::new()
    } else {
        vec![format!("{step}: the page went to {path}, not stayed at {want}")]
    }
}

/// `replace_problems()`: the text in the page and in its script must be replaced.
pub fn replace_problems(seen: &Value) -> Result<Vec<String>> {
    let want = "thoronNewWord";
    let mut out = Vec::new();
    for key in ["kept", "word", "lib"] {
        if !py::eq_of(common::pget(seen, key)?, &json!(want)) {
            out.push(format!(
                "replace: {key} is {}, not {}",
                py::repr_of(common::pget(seen, key)?),
                common::repr(want)
            ));
        }
    }
    Ok(out)
}

/// `logger_problems()`: the logger must list the HTML filter and the replacement that acted (`x in rows` and
/// `r.startswith(...)` as Python ran them on what the logger page gave).
pub fn logger_problems(rows: &Value) -> Result<Vec<String>> {
    let mut out = Vec::new();
    if !common::pcontains(rows, &json!("##^script:has-text(thoron-detector)"))? {
        out.push(format!("logger: the HTML filter is not listed ({})", py::str(rows)));
    }
    let mut listed = false;
    for r in common::pitems(rows)? {
        if py::text_for(&r, "startswith")?.starts_with("$replace=/thoronOldWord/") {
            listed = true;
            break;
        }
    }
    if !listed {
        out.push(format!("logger: the replacement is not listed ({})", py::str(rows)));
    }
    Ok(out)
}

/// `structure_problems()`: `here` is the page the rules' conditions hold on; `there` the one they do not.
pub fn structure_problems(here: &Value, there: &Value) -> Result<Vec<String>> {
    let present =
        |seen: &Value, key: &str| -> Result<bool> { Ok(common::pget(seen, key)?.is_some_and(|v| !v.is_null())) };
    let mut out = Vec::new();
    for key in ["structured", "gtm"] {
        if present(here, key)? {
            out.push(format!("structure: on the page the rules are for, {key} ran"));
        }
        if !present(there, key)? {
            out.push(format!(
                "structure: on the page whose structure is not theirs, {key} did not run"
            ));
        }
    }
    Ok(out)
}

/// `other_problems()`: a page the rules leave alone keeps all of it.
pub fn other_problems(step: &str, seen: &Value) -> Result<Vec<String>> {
    if !py::eq_of(common::pget(seen, "detector")?, &json!("thoron-detector"))
        || !py::eq_of(common::pget(seen, "kept")?, &json!("thoronOldWord"))
    {
        return Ok(vec![format!("{step}: the page was changed ({})", py::str(seen))]);
    }
    Ok(Vec::new())
}

fn html_server() -> Result<Server> {
    Ok(Server::start_methods(Protocol::Http11, &["GET"], |request, reply| {
        let path = request.path.split('?').next().unwrap_or("");
        let mut headers: Vec<(&str, &str)> = Vec::new();
        let html = "text/html; charset=utf-8";
        let header_page = format!("<!doctype html><title>{TITLE} header</title><p>header</p>");
        let (body, ctype): (&[u8], &str) = match path {
            "/lib.js" => (LIB.as_bytes(), "text/javascript"),
            "/recipes.html" => (RECIPES.as_bytes(), html),
            "/meta.html" => (META_PAGE.as_bytes(), html),
            "/header.html" => {
                headers.push(("Refresh", "1;url=/gone.html"));
                (header_page.as_bytes(), "text/html")
            }
            _ => (PAGE.as_bytes(), html),
        };
        reply.send_response(200);
        reply.send_header("Content-Type", ctype);
        reply.send_header("Content-Length", &body.len().to_string());
        reply.send_header("Cache-Control", "no-store");
        for (name, value) in headers {
            reply.send_header(name, value);
        }
        if reply.end_headers().is_ok() {
            let _ = reply.write(body);
        }
    })?)
}

/// `ASK`: a call of the settings page's own handler, its answer as JSON text.
pub fn ask(call: &str) -> String {
    format!(
        "(async () => {{ const {{sendWithPromise}} = await import('chrome://resources/js/cr.js');\n  \
         return JSON.stringify(await sendWithPromise({call})); }})()"
    )
}

/// `LOG_ROWS`: the logger's rows of the test page that an HTML filter or a replacement made.
pub fn log_rows() -> String {
    format!(
        "(async () => {{ const {{sendWithPromise}} = await import('chrome://resources/js/cr.js');\n  \
         const tab = (await sendWithPromise('getLog')).find((t) => t.title === {}) || {{entries: []}};\n  \
         return JSON.stringify(tab.entries.filter((e) => e.type === 'cosmetic' || e.type === 'replace').map((e) => e.url));\n\
         }})()",
        common::quoted(TITLE)
    )
}

/// `{k: seen.get(k) for k in keys}`.
fn pick(seen: &Value, keys: &[&str]) -> Result<Value> {
    let mut pairs = Vec::new();
    for k in keys {
        pairs.push((k.to_string(), common::pget(seen, k)?.cloned().unwrap_or(Value::Null)));
    }
    Ok(Value::Map(pairs.into_iter().collect()))
}

/// `run()`: every step on one profile; the problems.
pub fn run(browser: &Path, work: &Path, out: &mut dyn Write) -> Result<Vec<String>> {
    let mut problems: Vec<String> = Vec::new();
    let profile = common::mkdtemp("htmlfilter-", work)?;
    let mut report = |step: &str, found: Vec<String>, seen: String, problems: &mut Vec<String>| {
        let _ = writeln!(out, "{}  {step}: {seen}", common::verdict(&found));
        problems.extend(found);
    };
    let server = html_server()?;
    let mut proc = launch(browser, &profile, server.port(), &[SITE, OTHER, SPARED], true, &[])?;
    let mut port = None;
    let ran = (|| -> Result<()> {
        let devtools = devtools_port(&profile)?;
        port = Some(devtools);
        let mut settings = open_tab(devtools, SETTINGS_URL)?;
        let steps = (|| -> Result<()> {
            py::sleep(SETTLE_S);
            eval_checked(&mut settings, &ask("'setTrustMyFilters', true"))?;
            py::sleep(2.0);
            eval_checked(
                &mut settings,
                &ask(&format!("'setMyFilters', {}", common::quoted(MY_FILTERS))),
            )?;
            py::sleep(SETTLE_S + 1.0); // the rules are built in
            let visit = |host: &str, path: &str, wait: f64| -> Result<Value> {
                let mut page = open_tab(devtools, &format!("http://{host}{path}"))?;
                py::sleep(wait);
                let read = eval_checked(&mut page, READ).and_then(|v| common::loads_or(&v, "{}"));
                page.close();
                read
            };
            let seen = visit(SITE, "/page.html", SETTLE_S)?;
            report("html", html_problems(&seen)?, py::str(&seen), &mut problems);
            let there = visit(SITE, "/recipes.html", SETTLE_S)?;
            let keys = ["structured", "gtm"];
            // the problems first, then the shown value, as Python's report(...) arguments run
            let found = structure_problems(&seen, &there)?;
            let shown = json!([pick(&seen, &keys)?, pick(&there, &keys)?]);
            report("structure", found, py::str(&shown), &mut problems);
            let found = replace_problems(&seen)?;
            let shown = pick(&seen, &["kept", "word", "lib"])?;
            report("replace", found, py::str(&shown), &mut problems);
            for (step, path) in [("meta", "/meta.html"), ("header", "/header.html")] {
                let after = visit(SITE, path, SETTLE_S + 1.0)?;
                // `stay_problems(step, after.get("at", ""), path)`: `path == want` of what the page gave
                let at = common::pget(&after, "at")?.cloned().unwrap_or_else(|| json!(""));
                let found = if py::eq(&at, &json!(path)) {
                    Vec::new()
                } else {
                    vec![format!(
                        "{step}: the page went to {}, not stayed at {path}",
                        py::str(&at)
                    )]
                };
                report(step, found, py::str_of(common::pget(&after, "at")?), &mut problems);
            }
            py::sleep(2.0); // the logger asks every two seconds
            let rows = common::loads_or(&eval_checked(&mut settings, &log_rows())?, "[]")?;
            report("logger", logger_problems(&rows)?, py::str(&rows), &mut problems);
            for (step, host) in [("other", OTHER), ("except", SPARED)] {
                let seen = visit(host, "/page.html", SETTLE_S)?;
                let found = other_problems(step, &seen)?;
                let shown = pick(&seen, &["detector", "kept"])?;
                report(step, found, py::str(&shown), &mut problems);
            }
            Ok(())
        })();
        settings.close();
        steps
    })();
    match ran {
        Ok(()) => {}
        Err(e) if common::caught_all(&e) => problems.push(format!("the run failed: {e}")),
        Err(e) => {
            common::finish(port, &mut proc, &profile)?;
            return Err(e);
        }
    }
    common::finish(port, &mut proc, &profile)?;
    drop(server);
    Ok(problems)
}

/// `main()`: the run, the problems and the verdict; the exit code.
pub fn main(a: &Options, out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    if let Err(e) = std::fs::create_dir_all(&a.work) {
        return common::ended(err, e.into());
    }
    let problems = match run(&thoron_common::paths::resolve(&a.browser), &a.work, out) {
        Ok(problems) => problems,
        Err(e) => return common::ended(err, e.into()),
    };
    for problem in &problems {
        let _ = writeln!(out, "{problem}");
    }
    let _ = writeln!(out, "{}", common::summary("HTML FILTER", &problems));
    if problems.is_empty() {
        0
    } else {
        1
    }
}
