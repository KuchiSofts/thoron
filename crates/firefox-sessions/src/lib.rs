// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! Open windows, tabs and tab groups of a Firefox profile, and the same in a Thoron profile (ROADMAP P4.8).
//!
//! Firefox keeps its session in `sessionstore.jsonlz4` (written when it quits) and, while it runs, in
//! `sessionstore-backups/recovery.jsonlz4`. Both are Mozilla's "mozLz4" file: the magic `mozLz40\0`, the size of
//! the contents (32 bits) and the contents as one LZ4 block; the contents are JSON: the windows in order, each with
//! its tabs (each tab's pages, `entries`, and the current one, `index`, counted from 1), the chosen tab
//! (`selected`, from 1), the tab groups (`groups`: id, name, colour, collapsed) and the recently closed tabs
//! (`_closedTabs`).
//!
//! This crate trusts no byte of it: the file size, the unpacked size, the counts and the lengths are capped, the
//! LZ4 block is checked as it is unpacked (by this crate's own decoder), every value is checked for its type, and
//! bad input gives a [`SessionError`], never a crash or a hang. What a reading gives is the reading of
//! thoron-sessions (the same keys), so the rest of Thoron's import treats both browsers alike:
//!
//!   - only web pages come over (http, https, ftp and file addresses); Firefox's own pages (about:,
//!     moz-extension:, view-source:, ...) have no meaning in Thoron and are counted in `dropped`, and a tab left
//!     with no page is dropped as Chromium does;
//!   - a group gets a stable id made from Firefox's (SHA-256), its name and its colour (Firefox's "gray" is
//!     "grey");
//!   - a pinned tab is never in a group, and the pinned tabs of a window come first, as Thoron needs them.
//!
//! This is the Rust program that replaced the Python tool (its fuzzer is `thoron-fuzz-firefox-sessions` now): the
//! same command lines (argparse's usage, help and errors), readings, refusals, words and exit codes. Where it
//! differs, it is on purpose:
//! - a title or a page address of hundreds of MB costs what a short one does (only what can come over is
//!   looked at), with the same reading;
//! - an import that fails after Thoron's own session was set aside brings it back (as thoron-sessions does);
//! - outside Windows a running Firefox is also seen by its `lock` link and the lock on `.parentlock` (the Python
//!   tool looked for `parent.lock`, which Firefox makes on Windows);
//! - the JSON printed is UTF-8 on every system (the Python tool wrote the system's code page to a pipe on Windows,
//!   and stopped with a traceback at a character outside it), the words of an error the operating system
//!   reports are Rust's, and an error the Python tool did not catch is said in the last line of its traceback.

pub mod fuzz;

use std::collections::HashMap;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use thoron_common::paths;
use thoron_common::pyargs::{Command, Namespace, Opt, Parser};
use thoron_common::pyjson::{self, Text, Value};
use thoron_common::sha256;
pub use thoron_sessions::{
    command, counts, is_link, navigation_pickle, read_bytes, read_session, resolve, restore_on_next_start, running,
    session_files, snss, Counts, Group, Hooks, ImportError, Navigation, PickleWriter, SessionError, SessionReading,
    Tab, Window, WindowType,
};
use thoron_sessions::{fuzz::Fixed, FORMAT};

/// The input is not a Firefox session this reader accepts: a [`SessionError`], as in the Python tool.
pub type FirefoxSessionError = SessionError;

pub const MAGIC: &[u8; 8] = b"mozLz40\0";
pub const MOST_FILE_BYTES: usize = 64 * 1024 * 1024;
pub const MOST_UNPACKED_BYTES: usize = 256 * 1024 * 1024;
pub const MOST_WINDOWS: usize = thoron_sessions::MOST_WINDOWS;
pub const MOST_TABS: usize = thoron_sessions::MOST_TABS;
/// Per tab, the newest kept around the current one (Chromium keeps 50).
pub const MOST_NAVIGATIONS: usize = 50;
/// A page address longer than this does not come over.
pub const MOST_URL_BYTES: usize = 16 * 1024;
pub const MOST_TITLE_CHARS: usize = 1024;
pub const WEB_SCHEMES: [&str; 4] = ["http:", "https:", "ftp:", "file:"];
pub const SESSION_FILES: [&str; 3] = [
    "sessionstore.jsonlz4",
    "sessionstore-backups/recovery.jsonlz4",
    "sessionstore-backups/recovery.baklz4",
];

fn colour_of(name: &[u8]) -> Option<&'static str> {
    Some(match name {
        b"gray" | b"grey" => "grey",
        b"blue" => "blue",
        b"red" => "red",
        b"yellow" => "yellow",
        b"green" => "green",
        b"pink" => "pink",
        b"purple" => "purple",
        b"cyan" => "cyan",
        b"orange" => "orange",
        _ => return None,
    })
}

fn size_mode(name: &[u8]) -> Option<&'static str> {
    Some(match name {
        b"normal" => "normal",
        b"maximized" => "maximized",
        b"minimized" => "minimized",
        b"fullscreen" => "fullscreen",
        _ => return None,
    })
}

fn error<T>(text: impl Into<String>) -> Result<T, SessionError> {
    Err(SessionError(text.into()))
}

// --- the file: mozLz4 ------------------------------------------------------------------------------------------

/// The contents of a mozLz4 file: the LZ4 block unpacked and checked against the size the header names.
pub fn decode_mozlz4(data: &[u8]) -> Result<Vec<u8>, SessionError> {
    if data.len() > MOST_FILE_BYTES {
        return error(format!("larger than {} MB", MOST_FILE_BYTES / (1024 * 1024)));
    }
    if data.len() < 12 || &data[..8] != MAGIC {
        return error("not a Firefox session file (no mozLz4 header)");
    }
    let size = u32::from_le_bytes([data[8], data[9], data[10], data[11]]) as usize;
    if size > MOST_UNPACKED_BYTES {
        return error(format!(
            "it says it unpacks to more than {} MB",
            MOST_UNPACKED_BYTES / (1024 * 1024)
        ));
    }
    lz4_block(&data[12..], size)
}

/// One LZ4 block (the format of lz4's LZ4_decompress_safe), unpacked to exactly `size` bytes. Each sequence is a
/// token (literals in its high four bits, the copy's length less 4 in its low four, 15 meaning more bytes follow,
/// each adding up to 255), its literals, and a copy of earlier output (a 16-bit offset back); the last sequence
/// has literals only. Every run and copy is checked against the input, the output and `size`.
pub fn lz4_block(src: &[u8], size: usize) -> Result<Vec<u8>, SessionError> {
    let n = src.len();
    // each byte of input makes at most 255 of output: a file that names a size it cannot reach reserves no more
    let mut out: Vec<u8> = Vec::with_capacity(size.min(n.saturating_mul(255)));
    let mut i = 0usize;
    let more = |i: &mut usize, mut count: u64| -> Result<u64, SessionError> {
        loop {
            let Some(&b) = src.get(*i) else {
                return error("the packed contents end inside a length");
            };
            *i += 1;
            count += b as u64;
            if b != 255 {
                return Ok(count);
            }
        }
    };
    loop {
        let Some(&token) = src.get(i) else {
            return error("the packed contents end before their last literals");
        };
        i += 1;
        let mut literals = (token >> 4) as u64;
        if literals == 15 {
            literals = more(&mut i, literals)?;
        }
        if literals > (n - i) as u64 || out.len() as u64 + literals > size as u64 {
            return error("a run of literals goes past the end");
        }
        let literals = literals as usize;
        out.extend_from_slice(&src[i..i + literals]);
        i += literals;
        if i == n {
            break; // the last sequence has literals only
        }
        if n - i < 2 {
            return error("the packed contents end inside an offset");
        }
        let offset = src[i] as usize | (src[i + 1] as usize) << 8;
        i += 2;
        if offset == 0 || offset > out.len() {
            return error("a copy reaches before the start");
        }
        let mut length = (token & 15) as u64;
        if length == 15 {
            length = more(&mut i, length)?;
        }
        length += 4;
        if out.len() as u64 + length > size as u64 {
            return error("a copy goes past the size the file names");
        }
        // byte by byte: an overlapping copy repeats the last `offset` bytes
        let start = out.len() - offset;
        out.reserve(length as usize);
        for k in 0..length as usize {
            let b = out[start + k];
            out.push(b);
        }
    }
    if out.len() != size {
        return error(format!("unpacks to {} bytes, not the {size} it names", out.len()));
    }
    Ok(out)
}

/// A mozLz4 file of `contents`, all literals (valid LZ4; for tests, the fuzzer and made-up sessions).
pub fn encode_mozlz4(contents: &[u8]) -> Vec<u8> {
    let literals = contents.len();
    let mut out = MAGIC.to_vec();
    out.extend_from_slice(&(literals as u32).to_le_bytes());
    out.push((literals.min(15) as u8) << 4);
    if literals >= 15 {
        let rest = literals - 15;
        out.extend(std::iter::repeat_n(0xFF, rest / 255));
        out.push((rest % 255) as u8);
    }
    out.extend_from_slice(contents);
    out
}

// --- the contents ----------------------------------------------------------------------------------------------

/// A string as Thoron can store it, at most `most` characters: lone surrogates (which JSON allows) become U+FFFD;
/// "" for anything else. Only the first 2 * `most` code points are looked at (a pair held as two code points makes
/// one character), so a title of hundreds of MB costs what a short one does.
fn clean_text(value: Option<&Value>, most: usize) -> String {
    let Some(Value::Str(text)) = value else {
        return String::new();
    };
    let head = Text::from_code_points(text.code_points().take(most.saturating_mul(2)));
    first_chars(head.to_string_lossy(), most)
}

fn first_chars(text: String, most: usize) -> String {
    match text.char_indices().nth(most) {
        Some((at, _)) => text[..at].to_string(),
        None => text,
    }
}

fn web_url(value: Option<&Value>) -> Option<String> {
    let Some(Value::Str(text)) = value else { return None };
    // cleaned, an address is at least 2/3 as long in UTF-8 as it is held (a pair held as two 3-byte code points
    // becomes one 4-byte character): one held longer than that is refused before it is cleaned, as it would be after
    if text.as_bytes().len() > MOST_URL_BYTES * 3 / 2 {
        return None;
    }
    let url = text.to_string_lossy();
    let lower = url.to_lowercase();
    if !WEB_SCHEMES.iter().any(|scheme| lower.starts_with(scheme)) || url.len() > MOST_URL_BYTES {
        return None;
    }
    Some(url)
}

/// An integer (never a bool) or the default: Python's `_int`.
fn int_or(value: Option<&Value>, default: i64) -> i64 {
    value.and_then(Value::int_value).unwrap_or(default)
}

/// A group id as Python compares it (True is 1), and as it prints it (`str(fid)`).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
enum Key {
    Text(Vec<u8>),
    Number(String),
}

fn group_key(value: Option<&Value>) -> Option<(Key, Vec<u8>)> {
    Some(match value? {
        Value::Str(text) => (Key::Text(text.as_bytes().to_vec()), text.utf8_replace()),
        Value::Int(digits) => (Key::Number(digits.clone()), digits.as_bytes().to_vec()),
        Value::Bool(b) => (
            Key::Number(if *b { "1" } else { "0" }.into()),
            if *b { b"True".to_vec() } else { b"False".to_vec() },
        ),
        _ => return None,
    })
}

/// A 128-bit group id (32 hex digits) made from Firefox's own, the same each time.
fn group_id(window_index: usize, shown: &[u8]) -> String {
    let mut text = format!("firefox-group:{window_index}:").into_bytes();
    text.extend_from_slice(shown);
    sha256::hex(&sha256::digest(&text))[..32].to_string()
}

/// What a reading left out.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Dropped {
    pub windows: u64,
    pub tabs: u64,
    pub navigations: u64,
    pub malformed: u64,
}

impl Dropped {
    pub fn to_value(self) -> Value {
        Value::map(vec![
            ("windows", Value::int(self.windows as i64)),
            ("tabs", Value::int(self.tabs as i64)),
            ("navigations", Value::int(self.navigations as i64)),
            ("malformed", Value::int(self.malformed as i64)),
        ])
    }
}

/// One Firefox tab as a tab of the reading (without its id and group).
#[derive(Debug, Clone)]
struct FTab {
    pinned: bool,
    current: i64,
    navigations: Vec<Navigation>,
    group: Option<(Key, Vec<u8>)>,
}

impl PartialEq for FTab {
    /// Python's `==` between the tabs' dicts (`list.index` finds the first equal one).
    fn eq(&self, other: &FTab) -> bool {
        self.pinned == other.pinned
            && self.current == other.current
            && self.navigations == other.navigations
            && self.group.as_ref().map(|g| &g.0) == other.group.as_ref().map(|g| &g.0)
    }
}

/// One Firefox tab, or None when no page of it can come.
fn read_tab(state: Option<&Value>, dropped: &mut Dropped) -> Option<FTab> {
    let Some(state @ Value::Map(_)) = state else {
        dropped.malformed += 1;
        return None;
    };
    let Some(entries) = state.get("entries").and_then(Value::as_list) else {
        dropped.malformed += 1;
        return None;
    };
    let len = entries.len() as i64;
    // Firefox counts from 1; missing means the last
    let current = int_or(state.get("index"), len)
        .saturating_sub(1)
        .max(0)
        .min((len - 1).max(0));
    // around the current page, at most MOST_NAVIGATIONS pages, newest kept as Chromium keeps them
    let most = MOST_NAVIGATIONS as i64;
    let first = (current - most / 2).min(len - most).max(0);
    let (mut navigations, mut new_current) = (Vec::new(), 0);
    for index in first..len.min(first + most) {
        let entry = &entries[index as usize];
        let url = if entry.is_map() {
            web_url(entry.get("url"))
        } else {
            None
        };
        let Some(url) = url else {
            dropped.navigations += 1;
            continue;
        };
        if index <= current {
            new_current = navigations.len() as i64;
        }
        navigations.push(Navigation {
            index: navigations.len() as i64,
            url,
            title: clean_text(entry.get("title"), MOST_TITLE_CHARS),
        });
    }
    dropped.navigations += (len - len.min(most)) as u64;
    if navigations.is_empty() {
        dropped.tabs += 1;
        return None;
    }
    Some(FTab {
        pinned: matches!(state.get("pinned"), Some(Value::Bool(true))),
        current: new_current,
        navigations,
        group: group_key(state.get("groupId")),
    })
}

/// A recently closed tab of a Firefox reading.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClosedTab {
    pub current: i64,
    pub navigations: Vec<Navigation>,
}

/// The reading of a Firefox session, in the terms of `thoron_sessions::read_session`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FirefoxReading {
    pub windows: Vec<Window>,
    pub active_window: Option<usize>,
    pub closed_tabs: Vec<ClosedTab>,
    pub dropped: Dropped,
}

impl FirefoxReading {
    pub fn to_value(&self) -> Value {
        let navs = |navs: &[Navigation]| {
            Value::List(
                navs.iter()
                    .map(|n| {
                        Value::map(vec![
                            ("index", Value::int(n.index)),
                            ("url", Value::str(&n.url)),
                            ("title", Value::str(&n.title)),
                        ])
                    })
                    .collect(),
            )
        };
        Value::map(vec![
            ("format", Value::str(FORMAT)),
            ("source", Value::str("firefox")),
            (
                "windows",
                Value::List(self.windows.iter().map(Window::to_value).collect()),
            ),
            (
                "active_window",
                self.active_window.map_or(Value::Null, |i| Value::int(i as i64)),
            ),
            (
                "closed_tabs",
                Value::List(
                    self.closed_tabs
                        .iter()
                        .map(|t| {
                            Value::map(vec![
                                ("pinned", Value::Bool(false)),
                                ("current", Value::int(t.current)),
                                ("navigations", navs(&t.navigations)),
                            ])
                        })
                        .collect(),
                ),
            ),
            ("dropped", self.dropped.to_value()),
        ])
    }
}

/// The reading of a Firefox session file (mozLz4), in the terms of `thoron_sessions::read_session`.
pub fn read_firefox_session(data: &[u8]) -> Result<FirefoxReading, SessionError> {
    let contents = decode_mozlz4(data)?;
    let not_json = |name: &str| SessionError(format!("the contents are not the JSON Firefox writes ({name})"));
    let text = std::str::from_utf8(&contents).map_err(|_| not_json("UnicodeDecodeError"))?;
    let state = pyjson::loads(text).map_err(|e| not_json(e.python_name()))?;
    read_state(&state)
}

/// The reading of Firefox's session state (the JSON, already parsed).
pub fn read_state(state: &Value) -> Result<FirefoxReading, SessionError> {
    let windows = match state {
        Value::Map(_) => state.get("windows").and_then(Value::as_list),
        _ => None,
    };
    let Some(windows) = windows else {
        return error("not a Firefox session (no list of windows)");
    };
    if windows.len() > MOST_WINDOWS {
        return error(format!("more than {MOST_WINDOWS} windows"));
    }
    let mut dropped = Dropped::default();
    let (mut out_windows, mut closed_tabs, mut next_id, mut all_tabs) = (Vec::new(), Vec::new(), 1i64, 0usize);
    let selected_window = int_or(state.get("selectedWindow"), 1).saturating_sub(1);
    let mut active = None;
    for (wi, window) in windows.iter().enumerate() {
        let tabs = if window.is_map() {
            window.get("tabs").and_then(Value::as_list)
        } else {
            None
        };
        let Some(tabs) = tabs else {
            dropped.malformed += 1;
            continue;
        };
        if all_tabs + tabs.len() > MOST_TABS {
            return error(format!("more than {MOST_TABS} tabs"));
        }
        all_tabs += tabs.len();
        let mut groups_in: HashMap<Key, &Value> = HashMap::new();
        for g in window.get("groups").and_then(Value::as_list).unwrap_or(&[]) {
            if g.is_map() {
                if let Some((key, _)) = group_key(g.get("id")) {
                    groups_in.insert(key, g);
                }
            }
        }
        let chosen = int_or(window.get("selected"), 1).saturating_sub(1);
        let (mut kept, mut chosen_kept) = (Vec::new(), None);
        for (ti, tab_state) in tabs.iter().enumerate() {
            let Some(tab) = read_tab(Some(tab_state), &mut dropped) else {
                continue;
            };
            if ti as i64 == chosen {
                chosen_kept = Some(kept.len());
            }
            kept.push(tab);
        }
        if kept.is_empty() {
            dropped.windows += 1;
            continue;
        }
        // pinned tabs first, never in a group; a group's tabs side by side (Firefox keeps them so)
        let order: Vec<&FTab> = kept
            .iter()
            .filter(|t| t.pinned)
            .chain(kept.iter().filter(|t| !t.pinned))
            .collect();
        let selected_tab = chosen_kept
            .and_then(|c| order.iter().position(|t| **t == kept[c]))
            .unwrap_or(0);
        let (mut tabs_out, mut groups_out, mut seen) = (Vec::new(), Vec::new(), HashMap::<Key, String>::new());
        let mut previous: Option<Key> = None;
        for t in order {
            let fid = if t.pinned { None } else { t.group.as_ref() };
            let mut gid = None;
            if let Some((key, shown)) = fid {
                if let Some(g) = groups_in.get(key) {
                    if !seen.contains_key(key) || previous.as_ref() == Some(key) {
                        // a group's tabs stay side by side: a tab that comes back to a group after others is left
                        // out of it
                        gid = seen.get(key).cloned();
                        if gid.is_none() {
                            let id = group_id(wi, shown);
                            seen.insert(key.clone(), id.clone());
                            groups_out.push(Group {
                                id: id.clone(),
                                title: clean_text(g.get("name"), MOST_TITLE_CHARS),
                                color: g
                                    .get("color")
                                    .and_then(Value::as_text)
                                    .map(Text::as_bytes)
                                    .and_then(colour_of)
                                    .unwrap_or("grey"),
                                collapsed: matches!(g.get("collapsed"), Some(Value::Bool(true))),
                            });
                            gid = Some(id);
                        }
                    }
                }
            }
            previous = if gid.is_some() {
                fid.map(|(key, _)| key.clone())
            } else {
                None
            };
            tabs_out.push(Tab {
                id: next_id,
                pinned: t.pinned,
                group: gid,
                current: t.current,
                navigations: t.navigations.clone(),
            });
            next_id += 1;
        }
        if wi as i64 == selected_window {
            active = Some(out_windows.len());
        }
        let bound = |key: &str| int_or(window.get(key), 0).clamp(i32::MIN as i64, i32::MAX as i64);
        out_windows.push(Window {
            id: next_id,
            kind: WindowType::Named("normal"),
            show_state: window
                .get("sizemode")
                .and_then(Value::as_text)
                .map(Text::as_bytes)
                .and_then(size_mode)
                .unwrap_or("normal"),
            bounds: Some([bound("screenX"), bound("screenY"), bound("width"), bound("height")]),
            selected_tab: selected_tab as i64,
            user_title: String::new(),
            app_name: String::new(),
            tabs: tabs_out,
            groups: groups_out,
        });
        next_id += 1;
        for closed in window.get("_closedTabs").and_then(Value::as_list).unwrap_or(&[]) {
            let state = if closed.is_map() { closed.get("state") } else { None };
            if let Some(tab) = read_tab(state, &mut dropped) {
                closed_tabs.push(ClosedTab {
                    current: tab.current,
                    navigations: tab.navigations,
                });
            }
        }
    }
    let active_window = active.or(if out_windows.is_empty() { None } else { Some(0) });
    Ok(FirefoxReading {
        windows: out_windows,
        active_window,
        closed_tabs,
        dropped,
    })
}

/// What in a session's contents names a user folder (a golden file must not).
pub fn private_problems(contents: &[u8]) -> Vec<String> {
    let text = String::from_utf8_lossy(contents);
    // privacy-check: allow
    let needles = [
        "\\Users\\",
        "\\\\Users\\\\",
        "/Users/", // privacy-check: allow
        "/home/",  // privacy-check: allow
        "C:\\\\Users",
        "AppData",
    ];
    needles
        .iter()
        .filter(|n| text.contains(*n))
        .map(|n| n.to_string())
        .collect()
}

// --- a Thoron session file -------------------------------------------------------------------------------------

/// A Thoron session file (`Session_`, SNSS) holding the windows, as Chromium writes one
/// (session_service_commands.cc): each window's bounds and type, each tab's window, place, pinned state, group
/// and pages, the chosen page of each tab, the groups' names, colours and collapsed state, the chosen tab of each
/// window and the active window.
pub fn to_snss(windows: &[Window], active_window: Option<usize>, timestamp: i64) -> Vec<u8> {
    use thoron_sessions::*;
    let mut commands = Vec::new();
    let (mut window_id, mut tab_id) = (1i32, 1000i32);
    let mut window_ids = Vec::new();
    for w in windows {
        window_ids.push(window_id);
        let [x, y, width, height] = w.bounds.unwrap_or([0; 4]).map(|v| v as i32);
        let show = match w.show_state {
            "minimized" => 2,
            "maximized" => 3,
            "fullscreen" => 5,
            _ => 1,
        };
        let bounds = Fixed::new().i(window_id).i(x).i(y).i(width).i(height).i(show);
        commands.push(command(S_WINDOW_BOUNDS3, &bounds.done()));
        commands.push(command(S_WINDOW_TYPE, &Fixed::new().i(window_id).i(0).done()));
        for (index, t) in w.tabs.iter().enumerate() {
            commands.push(command(S_TAB_WINDOW, &Fixed::new().i(window_id).i(tab_id).done()));
            commands.push(command(S_TAB_INDEX, &Fixed::new().i(tab_id).i(index as i32).done()));
            if t.pinned {
                commands.push(command(S_PINNED, &Fixed::new().i(tab_id).b(true).x(3).done()));
            }
            if let Some(group) = &t.group {
                let high = u64::from_str_radix(group.get(..16).unwrap_or("0"), 16).unwrap_or(0);
                let low = u64::from_str_radix(group.get(16..).unwrap_or("0"), 16).unwrap_or(0);
                let fixed = Fixed::new().i(tab_id).x(4).uq(high).uq(low).b(true).x(7);
                commands.push(command(S_TAB_GROUP, &fixed.done()));
            }
            for nav in &t.navigations {
                let pickle = navigation_pickle(tab_id, nav.index as i32, &nav.url, &nav.title, timestamp);
                commands.push(command(S_NAVIGATION, &pickle));
            }
            commands.push(command(
                S_SELECTED_NAVIGATION,
                &Fixed::new().i(tab_id).i(t.current as i32).done(),
            ));
            tab_id = tab_id.wrapping_add(1);
        }
        for g in &w.groups {
            let colour = COLOURS.iter().position(|c| *c == g.color).unwrap_or(0) as u32;
            let mut pickle = PickleWriter::new();
            pickle
                .token(&g.id)
                .string16(&g.title)
                .u32(colour)
                .bool(g.collapsed)
                .bool(false);
            commands.push(command(S_GROUP_METADATA2, &pickle.done()));
        }
        commands.push(command(
            S_SELECTED_TAB,
            &Fixed::new().i(window_id).i(w.selected_tab as i32).done(),
        ));
        window_id = window_id.wrapping_add(1);
    }
    if let Some(active) = active_window.and_then(|a| window_ids.get(a)) {
        commands.push(command(S_ACTIVE_WINDOW, &Fixed::new().i(*active).done()));
    }
    snss(&commands, true, VERSION)
}

/// Where a Thoron session file's reading (`got`) differs from the reading it was made from (`want`), ids aside.
pub fn same_session(want: (&[Window], Option<usize>), got: (&[Window], Option<usize>)) -> Vec<String> {
    type Plain<'a> = (
        &'a str,
        i64,
        Vec<(&'a str, &'a str, bool)>,
        Vec<(bool, Option<usize>, i64, Vec<(&'a str, &'a str)>)>,
    );
    fn plain(windows: &[Window]) -> Vec<Plain<'_>> {
        windows
            .iter()
            .map(|w| {
                let ids: Vec<&str> = w.groups.iter().map(|g| g.id.as_str()).collect();
                let groups = w
                    .groups
                    .iter()
                    .map(|g| (g.title.as_str(), g.color, g.collapsed))
                    .collect();
                let tabs = w
                    .tabs
                    .iter()
                    .map(|t| {
                        let group = t
                            .group
                            .as_deref()
                            .map(|id| ids.iter().position(|i| *i == id).unwrap_or(usize::MAX));
                        let navs = t
                            .navigations
                            .iter()
                            .map(|n| (n.url.as_str(), n.title.as_str()))
                            .collect();
                        (t.pinned, group, t.current, navs)
                    })
                    .collect();
                (w.show_state, w.selected_tab, groups, tabs)
            })
            .collect()
    }
    let (a, b) = (plain(want.0), plain(got.0));
    if a.len() != b.len() {
        return vec![format!("{} windows, not {}", b.len(), a.len())];
    }
    let mut problems = Vec::new();
    for (i, (x, y)) in a.iter().zip(&b).enumerate() {
        let differs = [
            ("show_state", x.0 != y.0),
            ("selected_tab", x.1 != y.1),
            ("groups", x.2 != y.2),
            ("tabs", x.3 != y.3),
        ];
        for (key, differ) in differs {
            if differ {
                problems.push(format!("window {i}: {key} differs"));
            }
        }
    }
    if want.1 != got.1 {
        problems.push("the active window differs".into());
    }
    problems
}

// --- a profile -------------------------------------------------------------------------------------------------

/// Firefox holds `parent.lock` open while it runs (on Windows a file it locks; elsewhere a link). On Linux it marks
/// the profile with its `lock` link and an fcntl lock on `.parentlock`, which are looked at too (the Python tool
/// looked for `parent.lock` only).
pub fn firefox_running(profile: &Path) -> bool {
    #[cfg(unix)]
    if unix_lock::held(profile) {
        return true;
    }
    let lock = profile.join("parent.lock");
    let is_symlink = fs::symlink_metadata(&lock).is_ok_and(|m| m.file_type().is_symlink());
    if !lock.exists() && !is_symlink {
        return false;
    }
    if cfg!(not(windows)) {
        return is_symlink;
    }
    match fs::OpenOptions::new().read(true).write(true).open(&lock) {
        Ok(_) => false,
        // PermissionError: what Windows says of a file another program holds or locks
        Err(e) => {
            e.kind() == std::io::ErrorKind::PermissionDenied
                || matches!(
                    e.raw_os_error(),
                    Some(5 | 16 | 19 | 32 | 33 | 65 | 82 | 83 | 108 | 132 | 158 | 167)
                )
        }
    }
}

/// How Firefox marks a profile it runs on Linux: the link `lock` ("<address>:+<process id>") and an fcntl lock on
/// `.parentlock` (the file stays when Firefox ends; only the lock tells).
#[cfg(unix)]
mod unix_lock {
    use std::fs;
    use std::os::unix::io::AsRawFd;
    use std::path::Path;

    pub fn held(profile: &Path) -> bool {
        link_is_live(&profile.join("lock")) || fcntl_locked(&profile.join(".parentlock"))
    }

    /// The `lock` link names a process that is there (one that ended without removing it does not count).
    fn link_is_live(lock: &Path) -> bool {
        let Ok(meta) = fs::symlink_metadata(lock) else {
            return false;
        };
        if !meta.file_type().is_symlink() {
            return false;
        }
        let Ok(target) = fs::read_link(lock) else { return true };
        let target = target.to_string_lossy();
        let Some(pid) = target.rsplit_once(":+").and_then(|(_, pid)| pid.parse::<i32>().ok()) else {
            return true;
        };
        // SAFETY: signal 0 only asks whether the process exists.
        if unsafe { libc::kill(pid, 0) } == 0 {
            return true;
        }
        std::io::Error::last_os_error().raw_os_error() != Some(libc::ESRCH)
    }

    /// Another process holds a lock on the file (F_GETLK asks without taking one).
    fn fcntl_locked(path: &Path) -> bool {
        let Ok(file) = fs::OpenOptions::new().read(true).write(true).open(path) else {
            return false;
        };
        // SAFETY: a plain C structure, all zero is a valid value of it.
        let mut query: libc::flock = unsafe { std::mem::zeroed() };
        query.l_type = libc::F_WRLCK as _;
        query.l_whence = libc::SEEK_SET as _;
        // SAFETY: an open file and a flock structure the call reads and fills.
        let done = unsafe { libc::fcntl(file.as_raw_fd(), libc::F_GETLK, &mut query as *mut libc::flock) };
        done == 0 && query.l_type != libc::F_UNLCK as _
    }
}

fn name_of(path: &Path) -> String {
    path.file_name().unwrap_or_default().to_string_lossy().into_owned()
}

fn modified(path: &Path) -> Option<f64> {
    let meta = fs::metadata(path).ok()?;
    if !meta.is_file() || fs::symlink_metadata(path).ok()?.file_type().is_symlink() {
        return None;
    }
    Some(thoron_common::python::st_time(meta.modified().ok()?))
}

/// The session file Firefox would restore (the newest one that reads), its reading and notes on the others.
pub fn newest_session(profile: &Path) -> (Option<PathBuf>, Option<FirefoxReading>, Vec<String>) {
    let backups_is_link = is_link(&profile.join("sessionstore-backups"));
    let mut candidates: Vec<(f64, PathBuf)> = SESSION_FILES
        .iter()
        .filter(|name| !(backups_is_link && name.starts_with("sessionstore-backups/")))
        .map(|name| profile.join(name))
        .filter_map(|path| modified(&path).map(|time| (time, path)))
        .collect();
    // sorted(candidates, reverse=True): (st_mtime, path) tuples, a path compared by its parts as pathlib does
    thoron_common::pysort::sort_reverse(&mut candidates, |a, b| {
        if a.0 == b.0 {
            paths::sort_key(&a.1) < paths::sort_key(&b.1)
        } else {
            a.0 < b.0
        }
    });
    let mut notes = Vec::new();
    for (_, path) in candidates {
        match read_bytes(&path).and_then(|data| read_firefox_session(&data)) {
            Ok(reading) => return (Some(path), Some(reading), notes),
            Err(e) => notes.push(format!("{}: {e}", name_of(&path))),
        }
    }
    (None, None, notes)
}

/// What an import did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Imported {
    pub file: String,
    pub written: String,
    pub set_aside: Option<String>,
    pub counts: Counts,
    pub closed: usize,
    pub dropped: Dropped,
    pub notes: Vec<String>,
}

impl Imported {
    pub fn to_value(&self) -> Value {
        let c = self.counts;
        Value::map(vec![
            ("file", Value::str(&self.file)),
            ("written", Value::str(&self.written)),
            ("verified", Value::Bool(true)),
            ("source_unchanged", Value::Bool(true)),
            ("set_aside", self.set_aside.as_deref().map_or(Value::Null, Value::str)),
            ("windows", Value::int(c.windows as i64)),
            ("tabs", Value::int(c.tabs as i64)),
            ("groups", Value::int(c.groups as i64)),
            ("pinned", Value::int(c.pinned as i64)),
            ("closed", Value::int(self.closed as i64)),
            ("dropped", self.dropped.to_value()),
            ("notes", Value::List(self.notes.iter().map(|n| Value::str(n)).collect())),
        ])
    }
}

fn refused(text: impl Into<String>) -> ImportError {
    ImportError::Refused(text.into())
}

fn failed(text: impl Into<String>) -> ImportError {
    ImportError::VerificationFailed(text.into())
}

fn hash_file(path: &Path) -> Option<String> {
    sha256::file(path).ok().map(|d| sha256::hex(&d))
}

/// Write the session Firefox would restore into the Thoron profile `dest` as a session file of its own. The
/// Firefox files are only read, and hashed before and after; the file written is read back and must hold the
/// same windows, tabs, pages and groups. `now` is the time the session is written at (seconds since 1970).
pub fn import_session(
    source: &Path,
    dest: &Path,
    set_aside: bool,
    now: Option<f64>,
    hooks: &Hooks,
) -> Result<Imported, ImportError> {
    let (source, dest) = (resolve(source), resolve(dest));
    if !source.is_dir() {
        return Err(refused(format!("{} is not a Firefox profile folder", source.display())));
    }
    if !dest.join("Preferences").is_file() {
        return Err(refused(format!(
            "{} is not a Thoron profile that has started: start Thoron once and close it, then import the tabs \
             (a new profile does not restore a session)",
            dest.display()
        )));
    }
    if thoron_sessions::overlap(&source, &dest) {
        return Err(refused("the source and destination folders overlap"));
    }
    if firefox_running(&source) {
        return Err(refused("Firefox is running; close it completely first"));
    }
    if running(&dest) {
        return Err(refused("Thoron is running; close it completely first"));
    }
    if is_link(&source.join("sessionstore-backups")) {
        return Err(refused(format!(
            "{} is a link or junction; refusing to follow it",
            source.join("sessionstore-backups").display()
        )));
    }
    if is_link(&dest.join("Sessions")) {
        return Err(refused(format!(
            "{} is a link or junction; refusing to follow it",
            dest.join("Sessions").display()
        )));
    }
    let (path, reading, notes) = newest_session(&source);
    let (Some(path), Some(reading)) = (path, reading) else {
        let more = if notes.is_empty() {
            String::new()
        } else {
            format!(" ({})", notes.join("; "))
        };
        return Err(refused(format!("the Firefox profile has no session to import{more}")));
    };
    let fresh = thoron_import_profile::recently_written(
        std::slice::from_ref(&path),
        thoron_sessions::now(),
        hooks.quiet_seconds,
    );
    if let Some(fresh) = fresh {
        return Err(refused(format!(
            "Firefox wrote its session a moment ago ({fresh}), so it may still be closing; wait half a minute and \
             import again"
        )));
    }
    let Some(before) = hash_file(&path) else {
        return Err(refused(format!(
            "{} cannot be read; nothing was changed",
            name_of(&path)
        )));
    };
    if reading.windows.is_empty() {
        return Err(refused("the Firefox session has no window with a web page to import"));
    }
    // Chromium's session time: microseconds since 1601-01-01 (the file name and the pages' timestamps)
    let when = ((now.unwrap_or_else(thoron_sessions::now) + 11_644_473_600.0) * 1_000_000.0) as i64;
    let data = to_snss(&reading.windows, reading.active_window, when);
    let problems = match read_session(&data) {
        Ok(back) => same_session(
            (&reading.windows, reading.active_window),
            (&back.windows, back.active_window),
        ),
        Err(e) => vec![e.0],
    };
    if let Some(first) = problems.first() {
        return Err(failed(format!(
            "the Thoron session would not hold Firefox's ({first}); nothing was changed"
        )));
    }
    let target = dest.join("Sessions");
    let mut own = (hooks.session_files)(&target, "Session");
    own.extend((hooks.session_files)(&target, "Tabs"));
    if !own.is_empty() && !set_aside {
        return Err(refused(format!(
            "the Thoron profile has a session of its own ({} file(s)) that the import would replace; nothing was \
             changed (--set-aside keeps it in a folder inside Sessions)",
            own.len()
        )));
    }
    let name = format!("Session_{when}");
    let mut copied = Vec::new();
    let planned = [(name.clone(), data)];
    let aside = thoron_sessions::write_session(&target, &own, &planned, &mut copied, "Firefox's files are unchanged")?;
    // from here on a failure takes back what was written and brings Thoron's own session back (the Python tool left
    // Thoron's session aside)
    let undo = |error| Err(thoron_sessions::undo_write(&target, aside.as_deref(), &copied, error));
    if hash_file(&target.join(&name)) != Some(sha256::hex(&sha256::digest(&planned[0].1))) {
        return undo(failed(format!(
            "{name} differs after writing and was removed; Firefox's files are unchanged"
        )));
    }
    if !path.is_file() || hash_file(&path).as_ref() != Some(&before) {
        return undo(failed(format!(
            "{} of Firefox changed during the import; something else wrote to it",
            name_of(&path)
        )));
    }
    if firefox_running(&source) || running(&dest) {
        return undo(refused(
            "a browser was started during the import; close both and import again",
        ));
    }
    Ok(Imported {
        file: name_of(&path),
        written: name,
        set_aside: aside,
        counts: counts(&reading.windows),
        closed: reading.closed_tabs.len(),
        dropped: reading.dropped,
        notes,
    })
}

// --- command line ----------------------------------------------------------------------------------------------

/// The help's description: the Python tool's docstring, its command lines as this program has them.
pub const DESCRIPTION: &str = "\
Open windows, tabs and tab groups of a Firefox profile, and the same in a Thoron profile (ROADMAP P4.8).

Firefox keeps its session in `sessionstore.jsonlz4` (written when it quits) and, while it runs, in
`sessionstore-backups/recovery.jsonlz4`. Both are Mozilla's \"mozLz4\" file: the magic `mozLz40\\0`, the size of
the contents (32 bits) and the contents as one LZ4 block; the contents are JSON: the windows in order, each with
its tabs (each tab's pages, `entries`, and the current one, `index`, counted from 1), the chosen tab (`selected`,
from 1), the tab groups (`groups`: id, name, colour, collapsed) and the recently closed tabs (`_closedTabs`).

This module trusts no byte of it: the file size, the unpacked size, the counts and the lengths are capped, the
LZ4 block is checked as it is unpacked, every value is checked for its type, and bad input raises
`FirefoxSessionError` (a `sessions.SessionError`), never another exception or a hang. What a reading gives is the
reading of `thoron-sessions` (the same keys), so the rest of Thoron's import treats both browsers alike:

  - only web pages come over (http, https, ftp and file addresses); Firefox's own pages (about:, moz-extension:,
    view-source:, ...) have no meaning in Thoron and are counted in `dropped`, and a tab left with no page is
    dropped as Chromium does;
  - a group gets a stable id made from Firefox's (SHA-256), its name and its colour (Firefox's \"gray\" is \"grey\");
  - a pinned tab is never in a group, and the pinned tabs of a window come first, as Thoron needs them.

    thoron-firefox-sessions read --file <profile>\\sessionstore.jsonlz4
        prints the reading as JSON (titles and addresses are the person's own: keep them on the PC)
    thoron-firefox-sessions import --from <Firefox profile folder> --to \"<Thoron User Data>\\Default\"
        [--set-aside] [--restore-on-next-start]
        writes the session Firefox would restore as a Thoron session file (`Sessions/Session_<time>`), checked by
        reading it back; Firefox's files are only read, and hashed before and after. Refused while either browser
        runs, for a Thoron profile that has never started, and when the Thoron profile has a session of its own
        (`--set-aside` keeps that one in a folder inside `Sessions/`); `--restore-on-next-start` as in
        thoron-sessions.
";

/// The command line as the Python tool's argparse read it: `read` and `import`.
pub fn parser() -> Parser {
    let read = Parser::new(
        "thoron-firefox-sessions read",
        "",
        vec![Opt::value("--file").required()],
    );
    let import = Parser::new(
        "thoron-firefox-sessions import",
        "",
        vec![
            Opt::value("--from").dest("source").required(),
            Opt::value("--to").dest("dest").required(),
            Opt::flag("--set-aside"),
            Opt::flag("--restore-on-next-start"),
        ],
    );
    Parser::new("thoron-firefox-sessions", DESCRIPTION, Vec::new()).commands(
        Some("command"),
        true,
        vec![
            Command {
                name: "read",
                help: Some("print what a Firefox session file holds, as JSON"),
                parser: read,
            },
            Command {
                name: "import",
                help: Some("write Firefox's session into a Thoron profile"),
                parser: import,
            },
        ],
    )
}

/// `type=Path`: the text as `str(Path(text))` gives it (an empty one is the current folder).
fn path_arg(a: &Namespace, key: &str) -> PathBuf {
    PathBuf::from(thoron_common::paths::path_str(a.get(key).unwrap_or_default()))
}

/// The program, as `thoron-firefox-sessions` runs it. Its exit status: 0 done, 1 a file that is no session or an
/// import refused or not verified, 2 arguments it does not take.
pub fn main_with(args: &[String], hooks: &Hooks, out: &mut dyn Write, err: &mut dyn Write) -> i32 {
    main_for(args, hooks, out, err, thoron_common::pyargs::terminal_columns())
}

/// [`main_with`], its help and errors wrapped for a terminal `columns` wide.
pub fn main_for(args: &[String], hooks: &Hooks, out: &mut dyn Write, err: &mut dyn Write, columns: i64) -> i32 {
    let a = match parser().parse_for(args, columns) {
        Ok(a) => a,
        Err(stop) => return stop.write(out, err),
    };
    let print = |value: &Value, out: &mut dyn Write| {
        let _ = out.write_all(&pyjson::dumps_bytes(
            value,
            pyjson::Style::default().indent(1).ensure_ascii(false),
        ));
        let _ = writeln!(out);
        0
    };
    if a.get("command") == Some("read") {
        return match read_bytes(&path_arg(&a, "--file")).and_then(|data| read_firefox_session(&data)) {
            Ok(reading) => print(&reading.to_value(), out),
            Err(e) => {
                let _ = writeln!(err, "firefox session: {e}");
                1
            }
        };
    }
    let (source, dest) = (path_arg(&a, "source"), path_arg(&a, "dest"));
    let restore = a.flag("--restore-on-next-start");
    let done = import_session(&source, &dest, a.flag("--set-aside"), None, hooks).and_then(|done| {
        let mut value = done.to_value();
        if restore {
            let profile = resolve(&dest);
            restore_on_next_start(profile.parent().unwrap_or(&profile))?;
            value.set("restore_on_next_start", Value::Bool(true));
        }
        Ok(value)
    });
    match done {
        Ok(value) => print(&value, out),
        // what the Python tool did not catch ended it with a traceback, said here in its last line
        Err(e @ ImportError::Uncaught { .. }) => {
            let _ = writeln!(err, "{}", e.traceback_line());
            1
        }
        Err(e) => {
            let _ = writeln!(err, "firefox session import: {e}");
            1
        }
    }
}

#[cfg(test)]
mod tests;
