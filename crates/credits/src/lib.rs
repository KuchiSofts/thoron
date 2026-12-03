// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! Regenerate the upstream-contributor list in CREDITS.md from GitHub, as tools/credits/contributors.py does.
//!
//! Rewrites only the text between `<!-- contributors:start -->` and `<!-- contributors:end -->`. Anonymous
//! contributors are credited by name only (their e-mail is never written). Bots are excluded.
//!
//! The JSON is read as Python's json module reads it and every value is taken as Python takes it (integers of any
//! length, `int()` of a text or a float, `str.lower()`), so what stops the tool stops it with Python's exception.

use std::cmp::Ordering;
use std::fs;
use std::io;
use std::path::Path;
use std::process::Command;
use std::sync::OnceLock;

use regex::Regex;
use thoron_common::pyjson::{self, Text, Value};
use thoron_common::python::{
    self, is_decode_error, lower, open_error, read_text, repr, spawn_error, splitlines, strip, universal_newlines,
    SPACE,
};

pub const START: &str = "<!-- contributors:start -->";
pub const END: &str = "<!-- contributors:end -->";

/// What stops the tool: the exception Python raised (its class as a traceback names it, and its words).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Error {
    pub class: String,
    pub message: String,
}

impl Error {
    pub fn new(class: &str, message: impl Into<String>) -> Error {
        Error {
            class: class.to_string(),
            message: message.into(),
        }
    }

    fn os(error: &io::Error, filename: &str) -> Error {
        if is_decode_error(error) {
            return Error::new("UnicodeDecodeError", error.to_string());
        }
        let e = open_error(error, filename);
        Error::new(e.class, e.message)
    }

    fn json(error: &pyjson::Error) -> Error {
        Error::new(error.qualified_name(), error.to_string())
    }
}

impl std::fmt::Display for Error {
    /// The last line of Python's traceback: `ValueError: markers ... not found`.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.class, self.message)
    }
}

fn bot_name_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    // Python's `$` also matches before a last "\n"
    R.get_or_init(|| {
        Regex::new(&format!(r"(?i)\[bot\]\n?$|^ci\n?$|^github-actions|[{SPACE}_-]bot\n?$")).expect("a valid pattern")
    })
}

/// `entry.get(key)` of a contributor, which must be a dict (Python's AttributeError otherwise).
fn get<'v>(entry: &'v Value, key: &str) -> Result<Option<&'v Value>, Error> {
    if !entry.is_map() {
        return Err(Error::new(
            "AttributeError",
            format!("'{}' object has no attribute 'get'", entry.type_name()),
        ));
    }
    Ok(entry.get(key))
}

fn text_of(value: Option<&Value>) -> Option<String> {
    value.and_then(Value::as_text).map(Text::to_string_lossy)
}

fn is_text(value: Option<&Value>, text: &str) -> bool {
    value.and_then(Value::as_text).is_some_and(|t| *t == text)
}

/// `_is_bot(entry)`. Only a text can end with `[bot]` or match the bot names as `str()` writes a value.
fn is_bot(entry: &Value) -> Result<bool, Error> {
    if is_text(get(entry, "type")?, "Bot") || text_of(get(entry, "login")?).is_some_and(|l| l.ends_with("[bot]")) {
        return Ok(true);
    }
    Ok(is_text(get(entry, "type")?, "Anonymous")
        && text_of(get(entry, "name")?).is_some_and(|n| bot_name_re().is_match(&n)))
}

/// A Python int of any size: its sign and its decimal digits (no leading zero; zero is not negative).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Int {
    negative: bool,
    digits: String,
}

impl Int {
    fn new(negative: bool, digits: &str) -> Int {
        let digits = digits.trim_start_matches('0');
        let digits = if digits.is_empty() { "0" } else { digits };
        Int {
            negative: negative && digits != "0",
            digits: digits.to_string(),
        }
    }

    fn small(value: i64) -> Int {
        Int::new(value < 0, &value.unsigned_abs().to_string())
    }

    fn is_one(&self) -> bool {
        !self.negative && self.digits == "1"
    }

    /// The order of `-self` against `-other`.
    fn cmp_negated(&self, other: &Int) -> Ordering {
        other.cmp_value(self)
    }

    fn cmp_value(&self, other: &Int) -> Ordering {
        match (self.negative, other.negative) {
            (false, true) => Ordering::Greater,
            (true, false) => Ordering::Less,
            (negative, _) => {
                let size = self
                    .digits
                    .len()
                    .cmp(&other.digits.len())
                    .then(self.digits.cmp(&other.digits));
                if negative {
                    size.reverse()
                } else {
                    size
                }
            }
        }
    }
}

impl std::fmt::Display for Int {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}{}", if self.negative { "-" } else { "" }, self.digits)
    }
}

/// The exact whole part of a finite float, in decimal (`int(3.9)` is 3, `int(1e30)` is 1000000000000000019884624838656).
fn float_whole(x: f64) -> Int {
    let whole = x.trunc();
    if whole.abs() < 1e38 {
        let value = whole as i128;
        return Int::new(value < 0, &value.unsigned_abs().to_string());
    }
    let bits = whole.abs().to_bits();
    let exponent = ((bits >> 52) & 0x7ff) as i32 - 1075;
    let mantissa = (bits & ((1 << 52) - 1)) | (1 << 52);
    // little-endian decimal digits of mantissa * 2^exponent (exponent is positive this far out)
    let mut digits: Vec<u8> = mantissa.to_string().bytes().rev().map(|b| b - b'0').collect();
    for _ in 0..exponent {
        let mut carry = 0;
        for d in digits.iter_mut() {
            let v = *d * 2 + carry;
            *d = v % 10;
            carry = v / 10;
        }
        if carry > 0 {
            digits.push(carry);
        }
    }
    let text: String = digits.iter().rev().map(|d| char::from(b'0' + d)).collect();
    Int::new(whole < 0.0, &text)
}

/// Python's `int(text)` of a str: white space around it, a sign, decimal digits of any script, single `_` between
/// digits, at most 4300 digits.
fn int_of_text(text: &Text) -> Result<Int, Error> {
    let shown = text.to_string_lossy();
    let invalid = || {
        Error::new(
            "ValueError",
            format!("invalid literal for int() with base 10: {}", text.repr()),
        )
    };
    let body = strip(&shown);
    let (negative, rest) = match body.chars().next() {
        Some('-') => (true, &body[1..]),
        Some('+') => (false, &body[1..]),
        _ => (false, body),
    };
    let mut digits = String::new();
    let mut last_digit = false;
    for c in rest.chars() {
        if c == '_' {
            if !last_digit {
                return Err(invalid());
            }
            last_digit = false;
            continue;
        }
        let d = python::digit(c).ok_or_else(invalid)?;
        digits.push(char::from_digit(d, 10).expect("a digit"));
        last_digit = true;
    }
    if digits.is_empty() || !last_digit {
        return Err(invalid());
    }
    if digits.len() > 4300 {
        return Err(Error::new(
            "ValueError",
            format!(
                "Exceeds the limit (4300 digits) for integer string conversion: value has {} digits; use \
                 sys.set_int_max_str_digits() to increase the limit",
                digits.len()
            ),
        ));
    }
    Ok(Int::new(negative, &digits))
}

/// `int(c.get("contributions", 0))`.
fn contributions(entry: &Value) -> Result<Int, Error> {
    let not_a_number = |name: &str| {
        Error::new(
            "TypeError",
            format!("int() argument must be a string, a bytes-like object or a real number, not '{name}'"),
        )
    };
    match get(entry, "contributions")? {
        None => Ok(Int::small(0)),
        Some(Value::Int(digits)) => Ok(match digits.strip_prefix('-') {
            Some(rest) => Int::new(true, rest),
            None => Int::new(false, digits),
        }),
        Some(Value::Bool(b)) => Ok(Int::small(i64::from(*b))),
        Some(Value::Float(x)) if x.is_nan() => Err(Error::new("ValueError", "cannot convert float NaN to integer")),
        Some(Value::Float(x)) if x.is_infinite() => {
            Err(Error::new("OverflowError", "cannot convert float infinity to integer"))
        }
        Some(Value::Float(x)) => Ok(float_whole(*x)),
        Some(Value::Str(text)) => int_of_text(text),
        Some(other) => Err(not_a_number(other.type_name())),
    }
}

/// `_display_name(entry)`: `entry.get("login") or entry.get("name") or "Unknown contributor"`.
fn display_name(entry: &Value) -> Result<&Value, Error> {
    for key in ["login", "name"] {
        if let Some(value) = get(entry, key)?.filter(|v| v.truthy()) {
            return Ok(value);
        }
    }
    static UNKNOWN: OnceLock<Value> = OnceLock::new();
    Ok(UNKNOWN.get_or_init(|| Value::str("Unknown contributor")))
}

/// `_display_name(c).lower()`: the name must be a str.
fn lowered_name(entry: &Value) -> Result<String, Error> {
    match display_name(entry)? {
        Value::Str(text) => Ok(lower(&text.to_string_lossy())),
        other => Err(Error::new(
            "AttributeError",
            format!("'{}' object has no attribute 'lower'", other.type_name()),
        )),
    }
}

/// The items `for c in contribs` goes through: a list's items, a dict's keys, a str's characters.
pub fn items(contribs: &Value) -> Result<Vec<Value>, Error> {
    match contribs {
        Value::List(list) => Ok(list.clone()),
        Value::Map(pairs) => Ok(pairs.iter().map(|(k, _)| Value::Str(k.clone())).collect()),
        Value::Str(text) => Ok(text
            .code_points()
            .map(|cp| Value::Str(Text::from_code_points([cp])))
            .collect()),
        other => Err(Error::new(
            "TypeError",
            format!("'{}' object is not iterable", other.type_name()),
        )),
    }
}

/// The list: people by number of commits (most first), then by name; bots left out. Held as Python's text (a lone
/// surrogate stays one, for the writing to refuse as Python does).
pub fn render_contributors(contribs: &[Value]) -> Result<Text, Error> {
    let mut people = Vec::new();
    for c in contribs {
        if !is_bot(c)? {
            people.push(c);
        }
    }
    let mut keyed = Vec::new();
    for c in people {
        keyed.push((contributions(c)?, lowered_name(c)?, c));
    }
    keyed.sort_by(|a, b| a.0.cmp_negated(&b.0).then_with(|| a.1.cmp(&b.1)));
    let mut out = Text::new();
    for (count, _, c) in keyed {
        let unit = if count.is_one() { "commit" } else { "commits" };
        let login = get(c, "login")?.filter(|v| v.truthy());
        let (prefix, name, middle, suffix) = match login {
            Some(Value::Str(login)) if is_text(get(c, "type")?, "User") => (
                "- [@",
                login.clone(),
                Some(login.clone()),
                format!(") ({count} {unit})"),
            ),
            _ => {
                let Value::Str(name) = display_name(c)? else {
                    unreachable!("the name was lowered")
                };
                ("- ", name.clone(), None, format!(" ({count} {unit})"))
            }
        };
        out.push_str(prefix);
        out.push_text(&name);
        if let Some(login) = middle {
            out.push_str("](https://github.com/");
            out.push_text(&login);
        }
        out.push_str(&suffix);
        out.push_str("\n");
    }
    if out.is_empty() {
        out.push_str("\n");
    }
    Ok(out)
}

fn find(text: &[u32], needle: &str) -> Option<usize> {
    let needle: Vec<u32> = needle.chars().map(u32::from).collect();
    text.windows(needle.len()).position(|w| w == needle.as_slice())
}

/// `replace_section(text, body)`: what stands between `start` and `end` replaced by `body`; Python's ValueError
/// without them.
pub fn replace_section(text: &Text, body: &Text, start: &str, end: &str) -> Result<Text, Error> {
    let points: Vec<u32> = text.code_points().collect();
    match (find(&points, start), find(&points, end)) {
        (Some(i), Some(j)) if j >= i => {
            let mut body: Vec<u32> = body.code_points().collect();
            while body.last() == Some(&u32::from('\n')) {
                body.pop();
            }
            let mut out = Text::from_code_points(points[..i].iter().copied());
            out.push_str(start);
            out.push_str("\n");
            out.push_text(&Text::from_code_points(body));
            out.push_str("\n");
            out.push_text(&Text::from_code_points(points[j..].iter().copied()));
            Ok(out)
        }
        _ => Err(Error::new("ValueError", format!("markers {start} ... {end} not found"))),
    }
}

/// Where `json.JSONDecoder().raw_decode(out, pos)` puts an error: the position in the whole text.
fn decode_error_at(out: &[char], message: &'static str, pos: usize) -> Error {
    let line = out[..pos].iter().filter(|&&c| c == '\n').count() + 1;
    let column = pos - out[..pos].iter().rposition(|&c| c == '\n').map_or(0, |i| i + 1) + 1;
    Error::json(&pyjson::Error::Decode {
        message,
        pos,
        line,
        column,
    })
}

/// The JSON values one after another in `out` (what `gh api --paginate` prints: one array per page), their items
/// together, as `fetch` reads them with `raw_decode`.
pub fn pages(out: &str) -> Result<Vec<Value>, Error> {
    let chars: Vec<char> = out.chars().collect();
    let mut items = Vec::new();
    let mut pos = 0;
    while pos < chars.len() {
        while pos < chars.len() && python::is_space(chars[pos]) {
            pos += 1;
        }
        if pos >= chars.len() {
            break;
        }
        if chars[pos] == '\u{feff}' {
            return Err(decode_error_at(&chars, "Expecting value", pos));
        }
        let rest: String = chars[pos..].iter().collect();
        let (page, used) = match pyjson::loads(&rest) {
            Ok(page) => (page, chars.len() - pos),
            Err(pyjson::Error::Decode {
                message: "Extra data",
                pos: at,
                ..
            }) => {
                let prefix: String = chars[pos..pos + at].iter().collect();
                (pyjson::loads(&prefix).map_err(|e| Error::json(&e))?, at)
            }
            Err(pyjson::Error::Decode { message, pos: at, .. }) => {
                return Err(decode_error_at(&chars, message, pos + at))
            }
            Err(other) => return Err(Error::json(&other)),
        };
        items.extend(self::items(&page)?);
        pos += used;
    }
    Ok(items)
}

/// The command line `fetch` runs.
pub fn gh_args(repo: &str) -> [String; 4] {
    [
        "gh".to_string(),
        "api".to_string(),
        "--paginate".to_string(),
        format!("repos/{repo}/contributors?anon=1&per_page=100"),
    ]
}

/// The contributors of `repo` as GitHub lists them (`gh api`, read only), anonymous ones included.
pub fn fetch(repo: &str) -> Result<Vec<Value>, Error> {
    let args = gh_args(repo);
    let output = Command::new(&args[0])
        .args(&args[1..])
        .stdin(std::process::Stdio::inherit())
        .output()
        .map_err(|e| {
            let e = spawn_error(&e, &args[0]);
            Error::new(e.class, e.message)
        })?;
    let code = output.status.code().map_or(-1, |c| {
        if cfg!(windows) {
            i64::from(c as u32)
        } else {
            i64::from(c)
        }
    });
    read_gh(
        &args,
        &output.stdout,
        &output.stderr,
        code,
        cfg!(windows),
        &mut io::stderr(),
    )
}

/// What `subprocess.run(args, check=True, capture_output=True, text=True, encoding="utf-8")` makes of gh's output,
/// then its pages. run() decodes both streams before it looks at the exit status; with `threads` (Windows) each
/// is decoded by a thread of its own, which reports a stream that is not UTF-8 on `said` and leaves it None.
pub fn read_gh(
    args: &[String],
    stdout: &[u8],
    stderr: &[u8],
    code: i64,
    threads: bool,
    said: &mut dyn io::Write,
) -> Result<Vec<Value>, Error> {
    let (stdout, stderr) = (python::decode_utf8(stdout), python::decode_utf8(stderr));
    let text = if threads {
        for (thread, decoded) in [(1, &stdout), (2, &stderr)] {
            if let Err(message) = decoded {
                let _ = writeln!(
                    said,
                    "Exception in thread Thread-{thread} (_readerthread):
UnicodeDecodeError: {message}"
                );
            }
        }
        stdout.ok()
    } else {
        let text = stdout.map_err(|m| Error::new("UnicodeDecodeError", m))?;
        stderr.map_err(|m| Error::new("UnicodeDecodeError", m))?;
        Some(text)
    };
    if code != 0 {
        let list = args.iter().map(|a| repr(a)).collect::<Vec<_>>().join(", ");
        return Err(Error::new(
            "subprocess.CalledProcessError",
            format!("Command '[{list}]' returned non-zero exit status {code}."),
        ));
    }
    let text = text.ok_or_else(|| Error::new("TypeError", "object of type 'NoneType' has no len()"))?;
    pages(&universal_newlines(text))
}

/// The first run of lone surrogates in `text`, as Python's UTF-8 encoder refuses it.
fn encode_error(text: &Text) -> Option<Error> {
    let points: Vec<u32> = text.code_points().collect();
    let is_surrogate = |cp: u32| (0xD800..0xE000).contains(&cp);
    let first = points.iter().position(|&cp| is_surrogate(cp))?;
    let last = first + points[first..].iter().take_while(|&&cp| is_surrogate(cp)).count() - 1;
    let message = if first == last {
        format!(
            "'utf-8' codec can't encode character '\\u{:x}' in position {first}: surrogates not allowed",
            points[first]
        )
    } else {
        format!("'utf-8' codec can't encode characters in position {first}-{last}: surrogates not allowed")
    };
    Some(Error::new("UnicodeEncodeError", message))
}

/// `os.replace(src, dst)`'s OSError, which names both files.
fn replace_error(error: &io::Error, src: &str, dst: &str) -> Error {
    let e = python::os_error(error, src);
    let message = match e.message.rfind(": '") {
        Some(at) if e.message.starts_with('[') => format!("{}: {} -> {}", &e.message[..at], repr(src), repr(dst)),
        _ => e.message,
    };
    Error::new(e.class, message)
}

/// What `thoron-credits` does: the list from `from_json` (or GitHub) written into `file`. Returns the line it
/// prints; nothing is written when the file has no markers.
pub fn run(repo: &str, file: &str, from_json: Option<&str>) -> Result<String, Error> {
    let data = match from_json {
        Some(path) => {
            let text = read_text(Path::new(path)).map_err(|e| Error::os(&e, path))?;
            pyjson::loads(&text).map_err(|e| Error::json(&e))?
        }
        None => Value::List(fetch(repo)?),
    };
    let text = read_text(Path::new(file)).map_err(|e| Error::os(&e, file))?;
    let body = render_contributors(&items(&data)?)?;
    let updated = replace_section(&Text::from(text.as_str()), &body, START, END)?; // fails before anything is written
    let temporary = format!("{file}.tmp");
    let bytes = match encode_error(&updated) {
        Some(error) => {
            // Python opens the file, then fails to encode the text: the file is left empty
            fs::write(&temporary, b"").map_err(|e| Error::os(&e, &temporary))?;
            return Err(error);
        }
        None => updated.as_bytes().to_vec(),
    };
    fs::write(&temporary, bytes).map_err(|e| Error::os(&e, &temporary))?;
    // the file is either old or new, never partial
    fs::rename(&temporary, file).map_err(|e| replace_error(&e, &temporary, file))?;
    let shown = body.to_string_lossy();
    Ok(format!(
        "{file}: {} contributor entries written",
        splitlines(strip(&shown)).len()
    ))
}

#[cfg(test)]
mod tests;
