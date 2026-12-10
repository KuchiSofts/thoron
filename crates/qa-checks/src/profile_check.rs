// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! Profile compatibility check: did a new browser version keep a profile 1:1? (ROADMAP Q.7)
//!
//! `snapshot` summarises a `User Data` folder: per profile the open windows, tabs, pinned tabs and tab groups
//! (name, colour, tab count) from the newest session file; the number of bookmarks, saved passwords and cookies
//! (and how cookies are encrypted); and the enabled extensions. It also records whether `Local State` holds a
//! DPAPI key and an app-bound key.
//!
//! It never decrypts anything and never writes a secret, a URL or a cookie value: only counts, extension IDs,
//! tab-group names and key *presence*. It opens databases read-only and refuses to run while the browser is
//! running (`lockfile` present) or on a folder that is not a `User Data` folder. Anything it cannot read is
//! recorded as unreadable, never as zero, and `compare` reports it, so an unreadable "before" can never hide a
//! loss. If a profile that was open at exit kept the same session file, `compare` reports that the new version
//! did not write one.
//!
//! It also records whether a profile continues where it left off. One that does not opens a new tab page at a
//! start, so its earlier tabs are not expected back: `compare` leaves them out and says so.
//!
//! `compare` lists everything the second snapshot lost: fewer passwords, bookmarks or tabs, missing or changed
//! tab groups, extensions no longer enabled, a cookie loss beyond normal expiry, or a new app-bound encryption
//! key (which the older version could not read after a rollback).
//!
//! ```text
//! thoron-profile-check snapshot "<User Data>" --out before.json
//! thoron-profile-check compare before.json after.json
//! ```
//!
//! Exit status 1 when compare finds a problem. This is `thoron-profile-check`, the Rust program of the Python profile
//! check: the Windows Sandbox and Linux test machine checks run it inside their machines. The update rehearsal
//! (`thoron-qa-portable profile-rehearsal`) uses this module.

use crate::py::{self, Crash};
use crate::values::Num;
use crate::{crashed, stop};
use std::collections::BTreeMap;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use thoron_common::pyargs::{Command, Opt, Parser};
use thoron_common::pyjson::{self, Style, Text, Value};
use thoron_common::sqlite::{self, Value as Cell};

pub const PROG: &str = "thoron-profile-check";
pub const DOC: &str = r#"Profile compatibility check: did a new browser version keep a profile 1:1? (ROADMAP Q.7)

`snapshot` summarises a `User Data` folder: per profile the open windows, tabs, pinned tabs and tab
groups (name, colour, tab count) from the newest session file; the number of bookmarks, saved
passwords and cookies (and how cookies are encrypted); and the enabled extensions. It also records
whether `Local State` holds a DPAPI key and an app-bound key.

It never decrypts anything and never writes a secret, a URL or a cookie value: only counts,
extension IDs, tab-group names and key *presence*. It opens databases read-only and refuses to run
while the browser is running (`lockfile` present) or on a folder that is not a `User Data` folder.
Anything it cannot read is recorded as unreadable, never as zero, and `compare` reports it, so an
unreadable "before" can never hide a loss. If a profile that was open at exit kept the same session
file, `compare` reports that the new version did not write one.

It also records whether a profile continues where it left off. One that does not opens a new tab page
at a start, so its earlier tabs are not expected back: `compare` leaves them out and says so.

`compare` lists everything the second snapshot lost: fewer passwords, bookmarks or tabs, missing or
changed tab groups, extensions no longer enabled, a cookie loss beyond normal expiry, or a new
app-bound encryption key (which the older version could not read after a rollback).
    thoron-profile-check snapshot "<User Data>" --out before.json
    thoron-profile-check compare before.json after.json
Exit status 1 when compare finds a problem.
"#;

pub const CMD_SET_TAB_WINDOW: u8 = 0;
pub const CMD_PINNED: u8 = 12;
pub const CMD_TAB_CLOSED: u8 = 16;
pub const CMD_WINDOW_CLOSED: u8 = 17;
pub const CMD_SET_TAB_GROUP: u8 = 25;
pub const CMD_TAB_GROUP_METADATA2: u8 = 27;
/// Of the cookies not yet expired when counted, this share may expire meanwhile.
pub const COOKIE_LOSS_TOLERANCE: f64 = 0.02;
/// Chromium counts microseconds since 1601, Unix seconds since 1970.
pub const CHROMIUM_EPOCH_OFFSET_S: i64 = 11_644_473_600;
/// A browser without a window never writes one.
pub const NO_NEW_SESSION: &str = "the new version did not write a session";
/// session.restore_on_startup: the last tabs (6: and some pages); else a new tab page or pages.
pub const RESTORES_LAST_SESSION: [i64; 2] = [1, 6];

/// Why a snapshot was not taken: refused (the message `profile check:` prints), or ended as an exception.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Failure {
    Refused(String),
    Crash(Crash),
}

impl From<Crash> for Failure {
    fn from(crash: Crash) -> Failure {
        Failure::Crash(crash)
    }
}

/// `struct.unpack_from` of 4 bytes at `offset` (from the end when negative); None where Python's raises.
fn bytes4_at(buf: &[u8], offset: i64) -> Option<[u8; 4]> {
    let n = buf.len() as i64;
    let at = if offset < 0 { offset + n } else { offset };
    if at < 0 || n - at < 4 {
        return None;
    }
    buf[at as usize..at as usize + 4].try_into().ok()
}

fn i32_at(buf: &[u8], offset: usize) -> i32 {
    i32::from_le_bytes(buf[offset..offset + 4].try_into().unwrap_or_default())
}

fn u64_at(buf: &[u8], offset: usize) -> u64 {
    u64::from_le_bytes(buf[offset..offset + 8].try_into().unwrap_or_default())
}

/// `buf[start:end]` with Python's rules for negative and out-of-range bounds.
fn slice(buf: &[u8], start: i64, end: i64) -> &[u8] {
    let n = buf.len() as i64;
    let bound = |i: i64| if i < 0 { (i + n).max(0) } else { i.min(n) };
    let (s, e) = (bound(start), bound(end));
    if s >= e {
        &[]
    } else {
        &buf[s as usize..e as usize]
    }
}

/// The records of a session file: (command, payload).
fn records(data: &[u8]) -> Vec<(u8, &[u8])> {
    let mut out = Vec::new();
    let mut pos = 8;
    while pos + 2 <= data.len() {
        let size = u16::from_le_bytes([data[pos], data[pos + 1]]) as usize;
        pos += 2;
        if size == 0 || pos + size > data.len() {
            break;
        }
        out.push((data[pos], &data[pos + 1..pos + size]));
        pos += size;
    }
    out
}

/// A string16 of a pickle at `pos`: its text and the aligned position after it.
fn pickle_string16(buf: &[u8], pos: i64) -> Option<(String, i64)> {
    let length = i64::from(i32::from_le_bytes(bytes4_at(buf, pos)?));
    let pos = pos + 4;
    let raw = slice(buf, pos, pos + 2 * length);
    let pos = pos + 2 * length;
    Some((py::utf16le(raw), pos + (-pos).rem_euclid(4)))
}

/// Replay a Chromium session file (SNSS version 3) into live windows, tabs and tab groups.
pub fn session_summary(data: &[u8]) -> Value {
    if data.len() < 8 || &data[..4] != b"SNSS" {
        return crate::dict! {"unreadable" => true};
    }
    let version = i32_at(data, 4);
    if version != 3 {
        return if version == 5 {
            crate::dict! {"encrypted" => true}
        } else {
            crate::dict! {"unreadable" => true}
        };
    }
    #[derive(Default)]
    struct Tab {
        pinned: bool,
        group: Option<(u64, u64)>,
        window: Option<i32>,
    }
    let mut tabs: BTreeMap<i32, Tab> = BTreeMap::new();
    let mut groups: Vec<((u64, u64), (String, i64))> = Vec::new();
    for (cmd, p) in records(data) {
        match cmd {
            CMD_SET_TAB_WINDOW if p.len() >= 8 => {
                let (window, tab) = (i32_at(p, 0), i32_at(p, 4));
                tabs.entry(tab).or_default().window = Some(window);
            }
            CMD_TAB_CLOSED if p.len() >= 4 => {
                tabs.remove(&i32_at(p, 0));
            }
            CMD_WINDOW_CLOSED if p.len() >= 4 => {
                let window = i32_at(p, 0);
                tabs.retain(|_, v| v.window != Some(window));
            }
            CMD_PINNED if p.len() >= 5 => {
                tabs.entry(i32_at(p, 0)).or_default().pinned = p[4] != 0;
            }
            CMD_SET_TAB_GROUP if p.len() >= 25 => {
                let (tab, hi, lo, has) = (i32_at(p, 0), u64_at(p, 8), u64_at(p, 16), p[24] != 0);
                tabs.entry(tab).or_default().group = has.then_some((hi, lo));
            }
            CMD_TAB_GROUP_METADATA2 if p.len() >= 4 + 16 + 4 => {
                let token = (u64_at(p, 4), u64_at(p, 12));
                let Some((title, pos)) = pickle_string16(p, 20) else {
                    continue;
                };
                let Some(color) = bytes4_at(p, pos) else { continue };
                let meta = (title, i64::from(u32::from_le_bytes(color)));
                match groups.iter_mut().find(|(g, _)| *g == token) {
                    Some(slot) => slot.1 = meta,
                    None => groups.push((token, meta)),
                }
            }
            _ => {}
        }
    }
    let live: Vec<&Tab> = tabs.values().filter(|t| t.window.is_some()).collect();
    let mut counts: Vec<((u64, u64), i64)> = Vec::new();
    for tab in &live {
        if let Some(group) = tab.group {
            match counts.iter_mut().find(|(g, _)| *g == group) {
                Some(slot) => slot.1 += 1,
                None => counts.push((group, 1)),
            }
        }
    }
    let mut group_list: Vec<(String, i64, i64)> = counts
        .iter()
        .map(|(g, n)| {
            let (title, color) = groups
                .iter()
                .find(|(token, _)| token == g)
                .map(|(_, meta)| meta.clone())
                .unwrap_or((String::new(), -1));
            (title, color, *n)
        })
        .collect();
    group_list.sort();
    let mut windows: Vec<i32> = live.iter().filter_map(|t| t.window).collect();
    windows.sort_unstable();
    windows.dedup();
    crate::dict! {
        "windows" => windows.len(),
        "tabs" => live.len(),
        "pinned" => live.iter().filter(|t| t.pinned).count(),
        "groups" => group_list
            .into_iter()
            .map(|(title, color, tabs)| crate::dict! {"title" => title, "color" => color, "tabs" => tabs})
            .collect::<Vec<_>>(),
    }
}

/// Rows of a read-only query: none when the database does not exist, None when it exists but cannot be read.
fn sqlite_rows(path: &Path, query: &str) -> Option<Vec<Vec<Cell>>> {
    if !path.is_file() {
        return Some(Vec::new());
    }
    sqlite::immutable_rows(path, query)
}

fn not_iterable(value: &Value) -> Crash {
    Crash(format!("TypeError: '{}' object is not iterable", value.type_name()))
}

fn no_attribute(value: &Value, attribute: &str) -> Crash {
    Crash(format!(
        "AttributeError: '{}' object has no attribute '{attribute}'",
        value.type_name()
    ))
}

/// The bookmarks (nodes of type "url") in a node and all its children.
fn count_bookmarks(node: &Value) -> Result<i64, Crash> {
    let mut count = 0;
    let mut stack = vec![node];
    while let Some(node) = stack.pop() {
        if !node.is_map() {
            continue;
        }
        if node.get("type").is_some_and(|t| *t == Value::str("url")) {
            count += 1;
        }
        match node.get("children") {
            None | Some(Value::Str(_)) | Some(Value::Map(_)) => {}
            Some(Value::List(children)) => stack.extend(children.iter().rev()),
            Some(other) => return Err(not_iterable(other)),
        }
    }
    Ok(count)
}

/// Parsed JSON: an empty object when the file does not exist, None when it exists but cannot be read.
fn json_file(path: &Path) -> Option<Value> {
    if !path.is_file() {
        return Some(Value::Map(Default::default()));
    }
    let value = py::read_text(path).ok().and_then(|text| pyjson::loads(&text).ok())?;
    value.is_map().then_some(value)
}

/// `d.get(key, default)` of a value that must be an object.
fn get_or<'a>(value: &'a Value, key: &str, default: &'a Value) -> Result<&'a Value, Crash> {
    match value {
        d @ Value::Map(_) => Ok(d.get(key).unwrap_or(default)),
        other => Err(no_attribute(other, "get")),
    }
}

fn get<'a>(value: &'a Value, key: &str) -> Result<Option<&'a Value>, Crash> {
    match value {
        d @ Value::Map(_) => Ok(d.get(key)),
        other => Err(no_attribute(other, "get")),
    }
}

/// `value[key]`.
fn item<'a>(value: &'a Value, key: &str) -> Result<&'a Value, Crash> {
    match value {
        d @ Value::Map(_) => d.get(key).ok_or_else(|| Crash(format!("KeyError: {}", py::repr(key)))),
        Value::List(_) => Err(Crash(
            "TypeError: list indices must be integers or slices, not str".into(),
        )),
        other => Err(Crash(format!(
            "TypeError: '{}' object is not subscriptable",
            other.type_name()
        ))),
    }
}

/// `key in value`.
fn contains(value: &Value, key: &str) -> Result<bool, Crash> {
    match value {
        d @ Value::Map(_) => Ok(d.get(key).is_some()),
        Value::List(items) => Ok(items.iter().any(|v| *v == Value::str(key))),
        Value::Str(text) => Ok(key.is_empty() || text.as_bytes().windows(key.len()).any(|w| w == key.as_bytes())),
        other => Err(Crash(format!(
            "TypeError: argument of type '{}' is not iterable",
            other.type_name()
        ))),
    }
}

/// Whether a session file's name ends in a number, and the number (as digits, compared by value).
fn session_number(path: &Path) -> (usize, String) {
    let name = py::name_of(path);
    let last = name.rsplit('_').next().unwrap_or("");
    if !last.is_empty() && last.bytes().all(|b| b.is_ascii_digit()) {
        let digits = last.trim_start_matches('0');
        (digits.len(), digits.to_string())
    } else {
        (0, String::new())
    }
}

/// The modification time as Python's `st_mtime` gives it.
fn mtime(path: &Path) -> Result<f64, Crash> {
    let modified = fs::metadata(path)
        .and_then(|m| m.modified())
        .map_err(|e| py::ReadError::Os(py::os_error(&e, path)).crash())?;
    Ok(thoron_common::python::st_time(modified))
}

/// Counts for one profile. A value that could not be read is None (or {"unreadable": True}), never 0.
pub fn profile_summary(profile: &Path) -> Result<Value, Crash> {
    let mut out = Value::Map(Default::default());
    let empty = Value::Map(Default::default());
    let bookmarks = match json_file(&profile.join("Bookmarks")) {
        None => Value::Null,
        Some(file) => match get_or(&file, "roots", &empty)? {
            Value::Map(roots) => {
                let mut total = 0;
                for (_, root) in roots {
                    total += count_bookmarks(root)?;
                }
                Value::int(total)
            }
            other => return Err(no_attribute(other, "values")),
        },
    };
    out.set("bookmarks", bookmarks);

    let mut passwords = Some(0i64);
    for name in ["Login Data", "Login Data For Account"] {
        match sqlite_rows(&profile.join(name), "SELECT COUNT(*) FROM logins") {
            None => {
                passwords = None;
                break;
            }
            Some(rows) => {
                if let Some(Cell::Integer(n)) = rows.first().and_then(|row| row.first()) {
                    passwords = passwords.map(|p| p + n);
                }
            }
        }
    }
    out.set("passwords", Value::from(passwords));

    let cookies_db = [profile.join("Network").join("Cookies"), profile.join("Cookies")]
        .into_iter()
        .find(|p| p.is_file());
    // With each cookie whether it had already expired when it was counted: the browser deletes those at its next
    // start, so their going is no loss (a copy of an older backup holds many). Only the expiry is read, never a
    // value. A table without the expiry columns is counted as before.
    let now = ((py::now() + CHROMIUM_EPOCH_OFFSET_S as f64) * 1_000_000.0) as i64;
    let rows = match &cookies_db {
        None => Some(Vec::new()),
        Some(db) => sqlite_rows(
            db,
            &format!(
                "SELECT substr(encrypted_value, 1, 3), has_expires = 1 AND expires_utc > 0 AND expires_utc < {now} \
                 FROM cookies"
            ),
        )
        .or_else(|| sqlite_rows(db, "SELECT substr(encrypted_value, 1, 3), 0 FROM cookies")),
    };
    let cookies = match rows {
        None => crate::dict! {"unreadable" => true},
        Some(rows) => {
            let mut counts: Vec<(String, i64)> = vec![("total".into(), 0), ("expired".into(), 0)];
            for row in &rows {
                let prefix: Option<Vec<u8>> = match row.first() {
                    Some(Cell::Blob(bytes)) => Some(bytes.clone()),
                    Some(Cell::Text(text)) => Some(text.as_bytes().to_vec()),
                    Some(Cell::Integer(n)) => Some(n.to_string().into_bytes()),
                    Some(Cell::Real(x)) => Some(py::float_repr(*x).into_bytes()),
                    Some(Cell::Null) | None => None,
                };
                let expired = match row.get(1) {
                    Some(Cell::Integer(n)) => *n != 0,
                    Some(Cell::Real(x)) => *x != 0.0,
                    Some(Cell::Text(t)) => !t.is_empty(),
                    Some(Cell::Blob(b)) => !b.is_empty(),
                    _ => false,
                };
                let key = match prefix {
                    Some(p) if p.len() >= 3 && p[0] == b'v' && p[1].is_ascii_digit() && p[2].is_ascii_digit() => {
                        String::from_utf8_lossy(&p).into_owned()
                    }
                    Some(p) if !p.is_empty() => "other".to_string(),
                    _ => "empty".to_string(),
                };
                match counts.iter_mut().find(|(k, _)| *k == key) {
                    Some(slot) => slot.1 += 1,
                    None => counts.push((key, 1)),
                }
                counts[0].1 += 1;
                counts[1].1 += i64::from(expired);
            }
            Value::map(counts.into_iter().map(|(k, n)| (k, Value::int(n))))
        }
    };
    out.set("cookies", cookies);

    // a dict by key: kept as pairs, since `update` can give it keys of any type that hashes
    let mut settings: Vec<(Value, Value)> = Vec::new();
    let mut readable = true;
    let mut startup: Option<Value> = None;
    // the second is the protected one, and wins
    for name in ["Preferences", "Secure Preferences"] {
        let Some(prefs) = json_file(&profile.join(name)) else {
            readable = false;
            break;
        };
        let extensions = get_or(&prefs, "extensions", &empty)?;
        update(&mut settings, get_or(extensions, "settings", &empty)?)?;
        if let Some(session) = get(&prefs, "session")?.filter(|session| session.is_map()) {
            if let Some(value) = session.get("restore_on_startup") {
                startup = Some(value.clone());
            }
        }
    }
    let enabled = if readable {
        // `sorted(k for k, v in settings.items() if ...)`: the keys as they are, sorted as Python sorts them
        let ids: Vec<Value> = settings
            .iter()
            .filter(|(_, d)| {
                d.is_map()
                    && !d.get("disable_reasons").is_some_and(Value::truthy)
                    && !d.get("state").is_some_and(|s| *s == Value::int(0))
            })
            .map(|(k, _)| k.clone())
            .collect();
        Value::List(thoron_qa::py::sorted(&Value::List(ids)).map_err(|e| Crash(e.line()))?)
    } else {
        Value::Null
    };
    out.set("extensions_enabled", enabled);
    // Does a start bring the last tabs back? Without the setting a browser opens a new tab page.
    let restores = if readable {
        Value::Bool(startup.is_some_and(|s| RESTORES_LAST_SESSION.iter().any(|n| s == Value::int(*n))))
    } else {
        Value::Null
    };
    out.set("restores_session", restores);

    // glob("Session_*"): on Windows without regard to case (the names are given in lower case there)
    let start = if cfg!(windows) { "session_" } else { "Session_" };
    let mut sessions = py::glob(&profile.join("Sessions"), |name| name.starts_with(start));
    sessions.sort_by_cached_key(|p| session_number(p));
    match sessions.last() {
        Some(last) => {
            let data = fs::read(last).map_err(|e| py::ReadError::Os(py::os_error(&e, last)).crash())?;
            out.set("session", session_summary(&data));
            out.set(
                "session_file",
                crate::dict! {"name" => py::name_of(last), "mtime" => mtime(last)?},
            );
        }
        None => {
            out.set("session", crate::dict! {"missing" => true});
            out.set("session_file", Value::Null);
        }
    }
    Ok(out)
}

/// `list(value)`.
fn as_list(value: &Value) -> Result<Vec<Value>, Crash> {
    match value {
        Value::List(items) => Ok(items.clone()),
        Value::Map(pairs) => Ok(pairs.iter().map(|(k, _)| Value::Str(k.clone())).collect()),
        Value::Str(text) => Ok(text
            .code_points()
            .map(|cp| Value::Str(Text::from_code_points([cp])))
            .collect()),
        other => Err(not_iterable(other)),
    }
}

/// Summarise a closed browser's `User Data` folder. Refuses a running browser or a wrong folder.
pub fn snapshot(user_data: &Path) -> Result<Value, Failure> {
    let shown = user_data.display();
    if user_data.join("lockfile").exists() {
        return Err(Failure::Refused(format!(
            "{shown}: the browser is running (lockfile present); close it completely first"
        )));
    }
    let state = json_file(&user_data.join("Local State"));
    let state = match state {
        Some(state) if user_data.join("Local State").is_file() => state,
        _ => {
            return Err(Failure::Refused(format!(
                "{shown}: no readable 'Local State'; pass the browser's 'User Data' folder"
            )))
        }
    };
    let empty = Value::Map(Default::default());
    let os_crypt = get_or(&state, "os_crypt", &empty)?;
    let profile = get_or(&state, "profile", &empty)?;
    let listed: Vec<String> = match get_or(profile, "info_cache", &empty)? {
        Value::Map(pairs) => pairs.iter().map(|(k, _)| k.to_string_lossy()).collect(),
        other => as_list(other)?
            .iter()
            .map(|v| match v {
                Value::Str(name) => Ok(name.to_string_lossy()),
                other => Err(Crash(format!(
                    "TypeError: unsupported operand type(s) for /: 'WindowsPath' and '{}'",
                    other.type_name()
                ))),
            })
            .collect::<Result<_, Crash>>()?,
    };
    let names: Vec<String> = listed.into_iter().filter(|n| user_data.join(n).is_dir()).collect();
    if names.is_empty() {
        return Err(Failure::Refused(format!(
            "{shown}: no profile folders listed in 'Local State'"
        )));
    }
    let key = |name: &str| -> Result<bool, Crash> { Ok(get(os_crypt, name)?.is_some_and(Value::truthy)) };
    let os_crypt = crate::dict! {
        "dpapi_key" => key("encrypted_key")?,
        "app_bound_key" => key("app_bound_encrypted_key")?,
    };
    let last_active = as_list(get_or(profile, "last_active_profiles", &Value::List(Vec::new()))?)?;
    let mut profiles = Value::Map(Default::default());
    for name in &names {
        profiles.set(name, profile_summary(&user_data.join(name))?);
    }
    Ok(crate::dict! {
        "os_crypt" => os_crypt,
        "last_active_profiles" => last_active,
        "profiles" => profiles,
    })
}

fn num(value: &Value) -> Result<Num, Crash> {
    crate::values::num(value).ok_or_else(|| {
        Crash(format!(
            "TypeError: unsupported operand type(s): '{}'",
            value.type_name()
        ))
    })
}

/// `settings.update(given)` as Python's dict.update takes what a profile holds: a dict's items, else a pair from
/// each element of what iterates (a text of two letters and a dict of two keys are pairs too), with Python's
/// errors for anything else.
pub fn update(settings: &mut Vec<(Value, Value)>, given: &Value) -> Result<(), Crash> {
    let crash = |e: thoron_qa::error::Error| Crash(e.line());
    let mut set = |key: Value, value: Value| match settings.iter_mut().find(|(k, _)| *k == key) {
        Some(slot) => slot.1 = value,
        None => settings.push((key, value)),
    };
    if let Value::Map(found) = given {
        for (k, v) in found {
            set(Value::Str(k.clone()), v.clone());
        }
        return Ok(());
    }
    for (i, element) in thoron_qa::py::iter_of(given).map_err(crash)?.iter().enumerate() {
        let parts = match element {
            Value::List(_) | Value::Str(_) | Value::Map(_) => thoron_qa::py::iter_of(element).map_err(crash)?,
            _ => {
                return Err(Crash(format!(
                    "TypeError: cannot convert dictionary update sequence element #{i} to a sequence"
                )))
            }
        };
        if parts.len() != 2 {
            return Err(Crash(format!(
                "ValueError: dictionary update sequence element #{i} has length {}; 2 is required",
                parts.len()
            )));
        }
        thoron_qa::py::hashable(&parts[0]).map_err(crash)?;
        set(parts[0].clone(), parts[1].clone());
    }
    Ok(())
}

/// `a < b` of two values.
fn less(a: &Value, b: &Value) -> Result<bool, Crash> {
    match (a, b) {
        (Value::Str(x), Value::Str(y)) => Ok(x < y),
        _ => match (crate::values::num(a), crate::values::num(b)) {
            (Some(x), Some(y)) => Ok(x.lt(y)),
            _ => Err(Crash(format!(
                "TypeError: '<' not supported between instances of '{}' and '{}'",
                a.type_name(),
                b.type_name()
            ))),
        },
    }
}

/// Everything the second snapshot lost.
pub fn compare(before: &Value, after: &Value) -> Result<Vec<String>, Crash> {
    let mut problems = Vec::new();
    let flag = |snap: &Value, key: &str| -> Result<bool, Crash> {
        Ok(get(item(snap, "os_crypt")?, key)?.is_some_and(Value::truthy))
    };
    if flag(after, "app_bound_key")? && !flag(before, "app_bound_key")? {
        problems.push(
            "Local State gained an app-bound key: cookies re-encrypted this way cannot be read by the older \
             version after a rollback"
                .to_string(),
        );
    }
    if flag(before, "dpapi_key")? && !flag(after, "dpapi_key")? {
        problems.push("Local State lost its DPAPI key".to_string());
    }
    let Value::Map(profiles) = item(before, "profiles")? else {
        return Err(no_attribute(item(before, "profiles")?, "items"));
    };
    let after_profiles = item(after, "profiles")?;
    let null = Value::Null;
    let last_active = get_or(before, "last_active_profiles", &null)?;
    for (name, b) in profiles {
        let name = &name.to_string_lossy();
        let Some(a) = get(after_profiles, name)?.filter(|a| !a.is_null()) else {
            problems.push(format!("{name}: profile missing"));
            continue;
        };
        for key in ["passwords", "bookmarks", "extensions_enabled"] {
            for (side, snap) in [("before", b), ("after", a)] {
                if get(snap, key)?.is_none_or(Value::is_null) {
                    problems.push(format!("{name}: {key} unreadable {side}, so nothing can be verified"));
                }
            }
        }
        for key in ["passwords", "bookmarks"] {
            let (bv, av) = (get(b, key)?, get(a, key)?);
            if let (Some(bv), Some(av)) = (bv.filter(|v| !v.is_null()), av.filter(|v| !v.is_null())) {
                if less(av, bv)? {
                    problems.push(format!("{name}: {key} {} -> {}", bv.py_str(), av.py_str()));
                }
            }
        }
        let (be, ae) = (get(b, "extensions_enabled")?, get(a, "extensions_enabled")?);
        if let (Some(be), Some(ae)) = (be.filter(|v| !v.is_null()), ae.filter(|v| !v.is_null())) {
            let (be, ae) = (as_list(be)?, as_list(ae)?);
            let mut lost: Vec<String> = Vec::new();
            for ext in &be {
                if !ae.iter().any(|x| x == ext) {
                    let Value::Str(id) = ext else {
                        return Err(Crash(format!(
                            "TypeError: sequence item 0: expected str instance, {} found",
                            ext.type_name()
                        )));
                    };
                    let id = id.to_string_lossy();
                    if !lost.contains(&id) {
                        lost.push(id);
                    }
                }
            }
            lost.sort();
            if !lost.is_empty() {
                problems.push(format!("{name}: extensions no longer enabled: {}", lost.join(", ")));
            }
        }
        let (bc, ac) = (item(b, "cookies")?, item(a, "cookies")?);
        if contains(bc, "unreadable")? || contains(ac, "unreadable")? {
            let side = if contains(bc, "unreadable")? { "before" } else { "after" };
            problems.push(format!("{name}: cookies unreadable {side}"));
        } else {
            // those already expired when they were counted go at the start; of the rest, 2 % may expire meanwhile
            let zero = Value::int(0);
            let expired = get_or(bc, "expired", &zero)?;
            let kept = num(item(bc, "total")?)?.minus(num(expired)?);
            let limit = kept.f64() * (1.0 - COOKIE_LOSS_TOLERANCE);
            if num(item(ac, "total")?)?.f64() < limit {
                problems.push(format!(
                    "{name}: cookies {} -> {} (more than normal expiry; {} had expired)",
                    item(bc, "total")?.py_str(),
                    item(ac, "total")?.py_str(),
                    expired.py_str()
                ));
            }
            if less(get_or(bc, "v20", &zero)?, get_or(ac, "v20", &zero)?)? {
                problems.push(format!("{name}: cookies re-encrypted with the app-bound scheme (v20)"));
            }
        }
        let was_open = match last_active {
            Value::Null => false,
            other => contains(other, name)?,
        };
        problems.extend(compare_sessions(name, b, a, was_open)?);
    }
    Ok(problems)
}

/// What `compare` leaves out for a good reason, said aloud so that nobody takes it for checked.
pub fn notes(before: &Value) -> Result<Vec<String>, Crash> {
    let Value::Map(profiles) = item(before, "profiles")? else {
        return Err(no_attribute(item(before, "profiles")?, "items"));
    };
    let mut out = Vec::new();
    for (name, p) in profiles {
        let name = &name.to_string_lossy();
        let no_restore = matches!(get(p, "restores_session")?, Some(Value::Bool(false)));
        if !no_restore {
            continue;
        }
        let empty = Value::Map(Default::default());
        if get(get_or(p, "session", &empty)?, "tabs")?.is_some_and(Value::truthy) {
            out.push(format!(
                "{name}: tabs and tab groups not compared: this profile does not continue where it left off, so a \
                 start opens a new tab page and the earlier tabs are not expected back"
            ));
        }
    }
    Ok(out)
}

type GroupCounts = Vec<((Value, Value), Vec<Value>)>;

/// Groups by (title, colour), each with its tab counts, largest first.
fn by_name(groups: &Value) -> Result<GroupCounts, Crash> {
    let mut out: GroupCounts = Vec::new();
    let items = match groups {
        Value::List(items) => items.clone(),
        other => as_list(other)?,
    };
    for g in &items {
        let key = (item(g, "title")?.clone(), item(g, "color")?.clone());
        let tabs = item(g, "tabs")?.clone();
        match out.iter_mut().find(|(k, _)| k.0 == key.0 && k.1 == key.1) {
            Some(slot) => slot.1.push(tabs),
            None => out.push((key, vec![tabs])),
        }
    }
    for (_, counts) in &mut out {
        // sorted(v, reverse=True): Python's sort, which stops at the first pair `<` refuses
        let mut failed = None;
        thoron_common::pysort::sort_reverse(counts, |x, y| {
            if failed.is_some() {
                return false;
            }
            less(x, y).unwrap_or_else(|e| {
                failed = Some(e);
                false
            })
        });
        if let Some(e) = failed {
            return Err(e);
        }
    }
    Ok(out)
}

fn compare_sessions(name: &str, b: &Value, a: &Value, was_open: bool) -> Result<Vec<String>, Crash> {
    if matches!(get(b, "restores_session")?, Some(Value::Bool(false))) {
        return Ok(Vec::new()); // a start opens a new tab page: see notes()
    }
    let (bs, as_) = (item(b, "session")?, item(a, "session")?);
    if contains(bs, "missing")? {
        return Ok(Vec::new()); // no session before: no tabs that could be lost
    }
    if contains(bs, "encrypted")? || contains(bs, "unreadable")? {
        return Ok(vec![format!(
            "{name}: session unreadable before, so tabs and tab groups cannot be verified"
        )]);
    }
    for k in ["encrypted", "unreadable", "missing"] {
        if contains(as_, k)? {
            return Ok(vec![format!("{name}: session not readable after the change")]);
        }
    }
    let mut problems = Vec::new();
    let (bf, af) = (get(b, "session_file")?, get(a, "session_file")?);
    if let (true, Some(bf), Some(af)) = (was_open, bf.filter(|v| v.truthy()), af.filter(|v| v.truthy())) {
        if item(af, "name")? == item(bf, "name")? && num(item(af, "mtime")?)?.f64() <= num(item(bf, "mtime")?)?.f64() {
            problems.push(format!(
                "{name}: {NO_NEW_SESSION} (same file {}), so this compares the old session with itself",
                item(af, "name")?.py_str()
            ));
        }
    }
    for key in ["windows", "tabs", "pinned"] {
        let (now, then) = (item(as_, key)?, item(bs, key)?);
        if less(now, then)? {
            problems.push(format!("{name}: open {key} {} -> {}", then.py_str(), now.py_str()));
        }
    }
    // A group is kept when a group of the same name and colour is there with at least as many tabs: one the
    // person added a tab to lost nothing (a check after days of use sees that); groups of one name and colour
    // are paired largest with largest.
    let after_groups = by_name(item(as_, "groups")?)?;
    for ((title, color), counts) in by_name(item(bs, "groups")?)? {
        let kept = after_groups
            .iter()
            .find(|(k, _)| k.0 == title && k.1 == color)
            .map(|(_, v)| v.as_slice())
            .unwrap_or(&[]);
        for (i, tabs) in counts.iter().enumerate() {
            let now = kept.get(i);
            let lost = match now {
                None => true,
                Some(now) => less(now, tabs)?,
            };
            if lost {
                let what = match now {
                    None => "missing".to_string(),
                    Some(now) => format!("has fewer tabs ({})", now.py_str()),
                };
                problems.push(format!(
                    "{name}: tab group '{}' (colour {}, {} tabs) {what}",
                    title.py_str(),
                    color.py_str(),
                    tabs.py_str()
                ));
            }
        }
    }
    Ok(problems)
}

/// One profile of a snapshot in a line: counts only.
pub fn summary_line(name: &str, p: &Value) -> Result<String, Crash> {
    let sess = item(p, "session")?;
    let tabs = if contains(sess, "tabs")? {
        let shown = |key: &str| -> Result<String, Crash> { Ok(get(sess, key)?.map_or("None".into(), Value::py_str)) };
        let groups = match get(sess, "groups")? {
            None => 0,
            Some(groups) => as_list(groups)?.len(),
        };
        format!(
            "{} windows, {} tabs, {groups} groups",
            shown("windows")?,
            shown("tabs")?
        )
    } else {
        as_list(sess)?.iter().map(Value::py_str).collect::<Vec<_>>().join(", ")
    };
    let ext = item(p, "extensions_enabled")?;
    let ext = if ext.is_null() {
        "unreadable".to_string()
    } else {
        as_list(ext)?.len().to_string()
    };
    let cookies = get(item(p, "cookies")?, "total")?.map_or("unreadable".to_string(), Value::py_str);
    Ok(format!(
        "{name}: {tabs}; {} bookmarks, {} passwords, {cookies} cookies, {ext} extensions enabled",
        item(p, "bookmarks")?.py_str(),
        item(p, "passwords")?.py_str()
    ))
}

fn load(path: &Path) -> Result<Value, Crash> {
    let text = py::read_text(path).map_err(|e| e.crash())?;
    pyjson::loads(&text).map_err(|e| Crash(format!("{}: {e}", e.qualified_name())))
}

/// The program: `snapshot` or `compare`.
pub fn cli(argv: &[String], out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    let parser = Parser::new(PROG, DOC, Vec::new()).commands(
        Some("cmd"),
        true,
        vec![
            Command::new(
                PROG,
                "snapshot",
                "",
                vec![Opt::positional("user_data"), Opt::value("--out").required()],
            ),
            Command::new(
                PROG,
                "compare",
                "",
                vec![Opt::positional("before"), Opt::positional("after")],
            ),
        ],
    );
    let a = match parser.parse(argv) {
        Ok(a) => a,
        Err(exit) => return stop(exit.into(), out, err),
    };
    let arg = |name: &str| -> PathBuf { py::path(a.get(name).unwrap_or_default()) };
    if a.get("cmd") == Some("snapshot") {
        let snap = match snapshot(&arg("user_data")) {
            Ok(snap) => snap,
            Err(Failure::Refused(text)) => {
                let _ = writeln!(out, "profile check: {text}");
                return 1;
            }
            Err(Failure::Crash(crash)) => return crashed(crash, err),
        };
        let file = arg("out");
        if let Err(e) = py::write_text(
            &file,
            &pyjson::dumps(&snap, Style::default().indent(2).ensure_ascii(false)),
        ) {
            return crashed(py::ReadError::Os(py::os_error(&e, &file)).crash(), err);
        }
        if let Some(Value::Map(profiles)) = snap.get("profiles") {
            for (name, p) in profiles {
                match summary_line(&name.to_string_lossy(), p) {
                    Ok(line) => {
                        let _ = writeln!(out, "{line}");
                    }
                    Err(crash) => return crashed(crash, err),
                }
            }
        }
        return 0;
    }
    let found = load(&arg("before")).and_then(|before| {
        let after = load(&arg("after"))?;
        let problems = compare(&before, &after)?;
        let notes = notes(&before)?;
        Ok((problems, notes))
    });
    let (problems, notes) = match found {
        Ok(found) => found,
        Err(crash) => return crashed(crash, err),
    };
    for line in problems.iter().chain(&notes) {
        let _ = writeln!(out, "{line}");
    }
    if problems.is_empty() {
        let _ = writeln!(out, "profile check: 1:1 on every checked item");
    } else {
        let _ = writeln!(out, "profile check: {} problem(s)", problems.len());
    }
    u8::from(!problems.is_empty())
}
