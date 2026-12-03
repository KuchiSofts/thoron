// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! Regenerate the upstream-contributor list in CREDITS.md from GitHub, as tools/credits/contributors.py does.
//!
//! Rewrites only the text between `<!-- contributors:start -->` and `<!-- contributors:end -->`. Anonymous
//! contributors are credited by name only (their e-mail is never written). Bots are excluded.

use std::fs;
use std::path::Path;
use std::process::Command;
use std::sync::OnceLock;

use regex::Regex;
use serde_json::Value;
use thoron_common::python::{read_text, splitlines, strip, universal_newlines, SPACE};

pub const START: &str = "<!-- contributors:start -->";
pub const END: &str = "<!-- contributors:end -->";

/// What stops the tool (Python raised an exception).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Error(pub String);

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

fn bot_name_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    // Python's `$` also matches before a last "\n"
    R.get_or_init(|| {
        Regex::new(&format!(r"(?i)\[bot\]\n?$|^ci\n?$|^github-actions|[{SPACE}_-]bot\n?$")).expect("a valid pattern")
    })
}

fn truthy(value: Option<&Value>) -> bool {
    match value {
        None | Some(Value::Null) => false,
        Some(Value::Bool(b)) => *b,
        Some(Value::Number(n)) => n.as_f64().is_some_and(|f| f != 0.0),
        Some(Value::String(s)) => !s.is_empty(),
        Some(Value::Array(a)) => !a.is_empty(),
        Some(Value::Object(o)) => !o.is_empty(),
    }
}

fn entry(value: &Value) -> Result<&serde_json::Map<String, Value>, Error> {
    value
        .as_object()
        .ok_or_else(|| Error(format!("a contributor is not an object: {value}")))
}

/// `entry.get("login") or entry.get("name") or "Unknown contributor"`, which must be text.
fn display_name(entry: &serde_json::Map<String, Value>) -> Result<String, Error> {
    for key in ["login", "name"] {
        if truthy(entry.get(key)) {
            return match &entry[key] {
                Value::String(s) => Ok(s.clone()),
                other => Err(Error(format!("the {key} of a contributor is not text: {other}"))),
            };
        }
    }
    Ok("Unknown contributor".to_string())
}

fn is_text(value: Option<&Value>, text: &str) -> bool {
    value.and_then(Value::as_str) == Some(text)
}

fn is_bot(entry: &serde_json::Map<String, Value>) -> bool {
    if is_text(entry.get("type"), "Bot")
        || entry
            .get("login")
            .and_then(Value::as_str)
            .is_some_and(|l| l.ends_with("[bot]"))
    {
        return true;
    }
    is_text(entry.get("type"), "Anonymous")
        && entry
            .get("name")
            .and_then(Value::as_str)
            .is_some_and(|n| bot_name_re().is_match(n))
}

/// Python's `int()` of a whole number, a number with a fraction (cut off), a truth value or a text of digits.
fn python_int(value: Option<&Value>) -> Result<i128, Error> {
    let bad = |v: &Value| Error(format!("the contributions of a contributor are not a number: {v}"));
    match value {
        None => Ok(0),
        Some(Value::Number(n)) => match (n.as_i64(), n.as_u64(), n.as_f64()) {
            (Some(i), _, _) => Ok(i128::from(i)),
            (_, Some(u), _) => Ok(i128::from(u)),
            (_, _, Some(f)) if f.is_finite() => Ok(f.trunc() as i128),
            _ => Err(bad(value.expect("a number"))),
        },
        Some(Value::Bool(b)) => Ok(i128::from(*b)),
        Some(Value::String(s)) => {
            let digits = strip(s).replace('_', "");
            let ok = !strip(s).starts_with('_') && !strip(s).ends_with('_') && !strip(s).contains("__");
            digits
                .parse::<i128>()
                .ok()
                .filter(|_| ok)
                .ok_or_else(|| bad(value.expect("a text")))
        }
        Some(other) => Err(bad(other)),
    }
}

/// The list: people by number of commits (most first), then by name; bots left out.
pub fn render_contributors(contribs: &[Value]) -> Result<String, Error> {
    let mut people = Vec::new();
    for value in contribs {
        let c = entry(value)?;
        if !is_bot(c) {
            people.push((python_int(c.get("contributions"))?, display_name(c)?, c));
        }
    }
    people.sort_by_key(|a| (-a.0, a.1.to_lowercase()));
    let mut lines = Vec::new();
    for (count, name, c) in people {
        let unit = if count == 1 { "commit" } else { "commits" };
        if is_text(c.get("type"), "User") && truthy(c.get("login")) {
            let login = c["login"].as_str().unwrap_or(&name);
            lines.push(format!("- [@{login}](https://github.com/{login}) ({count} {unit})"));
        } else {
            lines.push(format!("- {name} ({count} {unit})"));
        }
    }
    Ok(lines.join("\n") + "\n")
}

/// The text with what stands between `start` and `end` replaced by `body`; Err (Python's ValueError) without them.
pub fn replace_section(text: &str, body: &str, start: &str, end: &str) -> Result<String, Error> {
    match (text.find(start), text.find(end)) {
        (Some(i), Some(j)) if j >= i => Ok(format!(
            "{}{start}\n{}\n{}",
            &text[..i],
            body.trim_end_matches('\n'),
            &text[j..]
        )),
        _ => Err(Error(format!("markers {start} ... {end} not found"))),
    }
}

/// The JSON values one after another in `out` (what `gh api --paginate` prints: one array per page), their items
/// together.
pub fn pages(out: &str) -> Result<Vec<Value>, Error> {
    let mut items = Vec::new();
    let mut rest = out;
    loop {
        rest = rest.trim_start_matches(thoron_common::python::is_space);
        if rest.is_empty() {
            return Ok(items);
        }
        let mut stream = serde_json::Deserializer::from_str(rest).into_iter::<Value>();
        let page = match stream.next() {
            Some(Ok(page)) => page,
            Some(Err(e)) => return Err(Error(e.to_string())),
            None => return Ok(items),
        };
        let used = stream.byte_offset();
        match page {
            Value::Array(list) => items.extend(list),
            other => return Err(Error(format!("a page is not a list: {other}"))),
        }
        rest = &rest[used..];
    }
}

/// The contributors of `repo` as GitHub lists them (`gh api`, read only), anonymous ones included.
pub fn fetch(repo: &str) -> Result<Vec<Value>, Error> {
    let output = Command::new("gh")
        .args([
            "api",
            "--paginate",
            &format!("repos/{repo}/contributors?anon=1&per_page=100"),
        ])
        .output()
        .map_err(|e| Error(format!("gh: {e}")))?;
    if !output.status.success() {
        return Err(Error(format!(
            "gh api failed: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        )));
    }
    let text = String::from_utf8(output.stdout).map_err(|e| Error(e.to_string()))?;
    pages(&universal_newlines(&text))
}

/// What `thoron-credits` does: the list from `from_json` (or GitHub) written into `file`. Returns the line it
/// prints; nothing is written when the file has no markers.
pub fn run(repo: &str, file: &str, from_json: Option<&str>) -> Result<String, Error> {
    let data = match from_json {
        Some(path) => {
            let text = read_text(Path::new(path)).map_err(|e| Error(e.to_string()))?;
            match serde_json::from_str::<Value>(&text).map_err(|e| Error(e.to_string()))? {
                Value::Array(list) => list,
                other => return Err(Error(format!("the contributors are not a list: {other}"))),
            }
        }
        None => fetch(repo)?,
    };
    let text = read_text(Path::new(file)).map_err(|e| Error(e.to_string()))?;
    let body = render_contributors(&data)?;
    let updated = replace_section(&text, &body, START, END)?; // fails before anything is written
    let temporary = format!("{file}.tmp");
    fs::write(&temporary, updated).map_err(|e| Error(e.to_string()))?;
    fs::rename(&temporary, file).map_err(|e| Error(e.to_string()))?; // the file is either old or new, never partial
    Ok(format!(
        "{file}: {} contributor entries written",
        splitlines(strip(&body)).len()
    ))
}

#[cfg(test)]
mod tests;
