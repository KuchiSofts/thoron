// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! Open windows, tabs and tab groups of a Chromium-family profile, read from its session files (ROADMAP P3.15).
//!
//! A profile keeps them in `Sessions/`: `Session_<time>` holds the windows that come back on the next start and
//! `Tabs_<time>` the recently closed tabs, windows and groups. Both are Chromium's SNSS format: a header (`SNSS`,
//! version 3), then commands, each a 16-bit size, an 8-bit id and its contents (a fixed structure or a
//! base::Pickle); the browser replays the commands to rebuild its windows. This crate replays them the same way
//! (components/sessions/core: session_service_commands.cc, tab_restore_service_impl.cc) and trusts no byte of
//! them: every read is bounds-checked, the file size, the counts and the work are capped, a command it does not
//! know or cannot read is skipped and counted, and bad input gives [`SessionError`], never a crash or a hang.
//!
//! What a reading gives: the windows in order (type, show state, bounds, the selected tab), each window's tabs in
//! order (pinned, group, the current navigation, and every navigation with its URL, title and index), the groups
//! (title, colour, collapsed) and the recently closed entries. Encrypted session files (`Sessions_Encrypted/`,
//! version 5) are not read; the browser writes a clear copy in `Sessions/` beside them.
//!
//! The import copies the session the source browser would restore (its newest `Session_` and `Tabs_` files) into
//! a Thoron profile, never moving anything; the source is hashed before and after, and each file written is
//! checked by SHA-256 against what was meant to be written. The copy is the source byte for byte except in two
//! ways, and it must read exactly as the source does: (1) commands this reader cannot use (another vendor's own,
//! or damaged ones) are left out, because the browser stops reading a session at the first such command and loses
//! the rest; (2) each tab group's link to the source profile's saved groups is taken out, because Thoron would
//! take a group linked to a saved group it does not know for one deleted elsewhere and close it with its tabs;
//! unlinked, Thoron restores it and saves it as its own.
//!
//! This is the Rust program that replaced the Python tool (and `thoron-fuzz-sessions` its fuzzer): the
//! same command lines (argparse's usage, help and errors), readings, refusals, words and exit codes. Where it
//! differs, it is on purpose:
//! - an import that fails after Thoron's own session was set aside (`--set-aside`) takes back what it wrote and
//!   brings Thoron's own session back (the Python tool left it in its folder); when it cannot, its words name the
//!   folder;
//! - the `Local State` that `--restore-on-next-start` writes is on the disk before it replaces the old one;
//! - outside Windows a browser that runs is also seen by its `SingletonLock` link (the Python tool looked for
//!   `lockfile`, which Chromium makes on Windows only);
//! - the words of an error the operating system reports are Rust's, the lines printed end with LF, and an error
//!   the Python tool did not catch is said in one line instead of a traceback (the fuzzer's `--repeat` too).

pub mod fuzz;

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fmt;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

pub use thoron_common::paths::resolve;
use thoron_common::sha256;
pub use thoron_import_profile::ImportError;
use thoron_import_profile::QUIET_SECONDS;

use thoron_common::pyargs::{Command, Namespace, Opt, Parser};
use thoron_common::pyjson::{self, Text, Value};

// --- limits: no input makes the reader use more memory or time than these allow ------------------------------

/// A heavy real session is a few MB.
pub const MOST_FILE_BYTES: usize = 64 * 1024 * 1024;
pub const MOST_COMMANDS: usize = 2_000_000;
pub const MOST_WINDOWS: usize = 1_000;
pub const MOST_TABS: usize = 20_000;
pub const MOST_GROUPS: usize = 20_000;
/// Per tab; a browser keeps 50.
pub const MOST_NAVIGATIONS: usize = 1_000;
/// In all tabs together.
pub const MOST_ALL_NAVIGATIONS: i64 = 200_000;
/// Recently closed; a browser keeps 25.
pub const MOST_ENTRIES: usize = 1_000;
/// Steps of replay (a prune walks a tab's navigations).
pub const MOST_WORK: u64 = 30_000_000;
pub const MOST_LOCAL_STATE_BYTES: u64 = 8 * 1024 * 1024;

pub const SIGNATURE: &[u8; 4] = b"SNSS";
/// kFileVersionWithMarker; 5 is the encrypted one.
pub const VERSION: i32 = 3;
pub const ENCRYPTED_VERSIONS: [i32; 3] = [2, 4, 5];
/// kInitialStateMarkerCommandId: the file holds a complete state after it.
pub const MARKER: u8 = 255;
pub const FORMAT: &str = "thoron-session-reading";

pub const COLOURS: [&str; 9] = [
    "grey", "blue", "red", "yellow", "green", "pink", "purple", "cyan", "orange",
];
pub const WINDOW_TYPES: [&str; 5] = ["normal", "popup", "app", "devtools", "app_popup"];

/// PersistedWindowShowState (Session_ files); 6 and 7 were docked and detached, read as normal.
fn show_state(value: i32) -> &'static str {
    match value {
        2 => "minimized",
        3 => "maximized",
        5 => "fullscreen",
        _ => "normal",
    }
}

/// SerializedWindowShowState (Tabs_ files).
fn closed_show_state(value: i32) -> Option<&'static str> {
    Some(match value {
        0 => "default",
        1 => "normal",
        2 => "minimized",
        3 => "maximized",
        4 => "inactive",
        5 => "fullscreen",
        _ => return None,
    })
}

// Session_ command ids (session_service_commands.cc)
pub const S_TAB_WINDOW: u8 = 0;
pub const S_TAB_INDEX: u8 = 2;
pub const S_PRUNED_BACK: u8 = 5;
pub const S_NAVIGATION: u8 = 6;
pub const S_SELECTED_NAVIGATION: u8 = 7;
pub const S_SELECTED_TAB: u8 = 8;
pub const S_WINDOW_TYPE: u8 = 9;
pub const S_WINDOW_BOUNDS2: u8 = 10;
pub const S_PRUNED_FRONT: u8 = 11;
pub const S_PINNED: u8 = 12;
pub const S_APP_ID: u8 = 13;
pub const S_WINDOW_BOUNDS3: u8 = 14;
pub const S_WINDOW_APP_NAME: u8 = 15;
pub const S_TAB_CLOSED: u8 = 16;
pub const S_WINDOW_CLOSED: u8 = 17;
pub const S_USER_AGENT: u8 = 18;
pub const S_SESSION_STORAGE: u8 = 19;
pub const S_ACTIVE_WINDOW: u8 = 20;
pub const S_LAST_ACTIVE: u8 = 21;
pub const S_WORKSPACE2: u8 = 23;
pub const S_PRUNED: u8 = 24;
pub const S_TAB_GROUP: u8 = 25;
pub const S_GROUP_METADATA2: u8 = 27;
pub const S_TAB_GUID: u8 = 28;
pub const S_USER_AGENT2: u8 = 29;
pub const S_TAB_DATA: u8 = 30;
pub const S_WINDOW_TITLE: u8 = 31;
pub const S_ALL_WORKSPACES: u8 = 32;
pub const S_TAB_EXTRA: u8 = 33;
pub const S_WINDOW_EXTRA: u8 = 34;
pub const S_PLATFORM_ID: u8 = 35;
pub const S_SPLIT_TAB: u8 = 36;
pub const S_SPLIT_DATA: u8 = 37;
// Tabs_ command ids (tab_restore_service_impl.cc)
pub const T_NAVIGATION: u8 = 1;
pub const T_RESTORED: u8 = 2;
pub const T_WINDOW_OLD: u8 = 3;
pub const T_SELECTED_NAVIGATION: u8 = 4;
pub const T_PINNED: u8 = 5;
pub const T_APP_ID: u8 = 6;
pub const T_WINDOW_APP_NAME: u8 = 7;
pub const T_USER_AGENT: u8 = 8;
pub const T_WINDOW: u8 = 9;
pub const T_GROUP_DATA: u8 = 10;
pub const T_USER_AGENT2: u8 = 11;
pub const T_WINDOW_TITLE: u8 = 12;
pub const T_CREATE_GROUP: u8 = 13;
pub const T_TAB_EXTRA: u8 = 14;
pub const T_CREATE_SPLIT: u8 = 15;
pub const T_SPLIT_DATA: u8 = 16;

/// FILE_ATTRIBUTE_REPARSE_POINT: junctions and symbolic links
#[cfg(windows)]
const REPARSE_POINT: u32 = 0x400;

/// The input is not a session file this reader accepts; the only error bad input gives.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionError(pub String);

impl fmt::Display for SessionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

fn error<T>(text: impl Into<String>) -> Result<T, SessionError> {
    Err(SessionError(text.into()))
}

/// The limits a reading keeps to (the tests lower them).
#[derive(Debug, Clone, Copy)]
pub struct Limits {
    pub file_bytes: usize,
    pub commands: usize,
    pub windows: usize,
    pub tabs: usize,
    pub groups: usize,
    pub navigations: usize,
    pub all_navigations: i64,
    pub entries: usize,
    pub work: u64,
}

impl Limits {
    pub const DEFAULT: Limits = Limits {
        file_bytes: MOST_FILE_BYTES,
        commands: MOST_COMMANDS,
        windows: MOST_WINDOWS,
        tabs: MOST_TABS,
        groups: MOST_GROUPS,
        navigations: MOST_NAVIGATIONS,
        all_navigations: MOST_ALL_NAVIGATIONS,
        entries: MOST_ENTRIES,
        work: MOST_WORK,
    };
}

impl Default for Limits {
    fn default() -> Self {
        Limits::DEFAULT
    }
}

// --- the file: header and commands ----------------------------------------------------------------------------

/// What was seen of a file: whether it has the marker (the browser only uses a file that has it), whether it ends
/// cleanly (a torn last command is dropped, as the browser does), and how many commands it holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Info {
    pub marker: bool,
    pub complete: bool,
    pub commands: u64,
}

fn check_header(data: &[u8], limits: &Limits) -> Result<(), SessionError> {
    if data.len() > limits.file_bytes {
        return error(format!(
            "larger than {} MB; not a session this reader accepts",
            limits.file_bytes / (1024 * 1024)
        ));
    }
    if data.is_empty() {
        return error("the file is empty");
    }
    if data.len() < 8 || &data[..4] != SIGNATURE {
        return error("not a session file (no SNSS header)");
    }
    let version = i32::from_le_bytes([data[4], data[5], data[6], data[7]]);
    if ENCRYPTED_VERSIONS.contains(&version) {
        return error(format!(
            "an encrypted session file (version {version}); the browser keeps a clear copy"
        ));
    }
    if version != VERSION {
        return error(format!(
            "session file version {version} is not supported (only {VERSION})"
        ));
    }
    Ok(())
}

/// The commands of a file one by one, the marker left out; `info` holds what was seen so far.
struct Commands<'a> {
    data: &'a [u8],
    pos: usize,
    most: usize,
    info: Info,
}

impl<'a> Commands<'a> {
    fn new(data: &'a [u8], limits: &Limits) -> Result<Commands<'a>, SessionError> {
        check_header(data, limits)?;
        Ok(Commands {
            data,
            pos: 8,
            most: limits.commands,
            info: Info {
                marker: false,
                complete: true,
                commands: 0,
            },
        })
    }

    fn next(&mut self) -> Result<Option<(u8, &'a [u8])>, SessionError> {
        let end = self.data.len();
        while self.pos < end {
            let pos = self.pos;
            if end - pos < 2 {
                self.info.complete = false;
                break;
            }
            let size = self.data[pos] as usize | (self.data[pos + 1] as usize) << 8;
            if size < 1 || size > end - pos - 2 {
                self.info.complete = false;
                break;
            }
            let cid = self.data[pos + 2];
            self.pos = pos + 2 + size;
            if cid == MARKER {
                self.info.marker = true;
                continue;
            }
            self.info.commands += 1;
            if self.info.commands > self.most as u64 {
                return error(format!(
                    "more than {} commands; not a session this reader accepts",
                    self.most
                ));
            }
            return Ok(Some((cid, &self.data[pos + 3..pos + 2 + size])));
        }
        self.pos = end;
        Ok(None)
    }
}

/// A command: its id and its contents.
pub type RawCommand = (u8, Vec<u8>);

/// The commands of an SNSS file as (id, contents), the marker left out, and what was seen.
pub fn split_commands(data: &[u8]) -> Result<(Vec<RawCommand>, Info), SessionError> {
    let mut commands = Commands::new(data, &Limits::DEFAULT)?;
    let mut out = Vec::new();
    while let Some((cid, payload)) = commands.next()? {
        out.push((cid, payload.to_vec()));
    }
    Ok((out, commands.info))
}

/// A reader of base::Pickle contents with base::PickleIterator's rules: 4-byte alignment, and after a failed read
/// every later read fails too. Each read gives None when the data is short.
pub struct Pickle<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> Pickle<'a> {
    pub fn new(payload: &'a [u8]) -> Pickle<'a> {
        let empty = Pickle { data: &[], pos: 0 };
        if payload.len() < 4 {
            return empty;
        }
        let size = u32::from_le_bytes([payload[0], payload[1], payload[2], payload[3]]) as usize;
        if size > payload.len() - 4 {
            return empty;
        }
        let header = payload.len() - size;
        if header % 4 != 0 {
            return empty;
        }
        Pickle {
            data: payload,
            pos: header,
        }
    }

    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        if n > self.data.len() - self.pos {
            self.pos = self.data.len();
            return None;
        }
        let out = &self.data[self.pos..self.pos + n];
        self.pos = (self.pos + n + (4 - n % 4) % 4).min(self.data.len());
        Some(out)
    }

    fn array<const N: usize>(&mut self) -> Option<[u8; N]> {
        self.take(N).and_then(|raw| raw.try_into().ok())
    }

    pub fn int(&mut self) -> Option<i32> {
        self.array().map(i32::from_le_bytes)
    }

    pub fn u32(&mut self) -> Option<u32> {
        self.array().map(u32::from_le_bytes)
    }

    pub fn i64(&mut self) -> Option<i64> {
        self.array().map(i64::from_le_bytes)
    }

    pub fn u64(&mut self) -> Option<u64> {
        self.array().map(u64::from_le_bytes)
    }

    pub fn double(&mut self) -> Option<f64> {
        self.array().map(f64::from_le_bytes)
    }

    pub fn bool(&mut self) -> Option<bool> {
        self.take(1).map(|raw| raw[0] != 0)
    }

    pub fn bytes(&mut self) -> Option<&'a [u8]> {
        match self.int() {
            Some(n) if n >= 0 => self.take(n as usize),
            _ => {
                self.pos = self.data.len();
                None
            }
        }
    }

    pub fn string(&mut self) -> Option<String> {
        self.bytes().map(|raw| String::from_utf8_lossy(raw).into_owned())
    }

    pub fn string16_raw(&mut self) -> Option<&'a [u8]> {
        match self.int() {
            Some(n) if n >= 0 => self.take((n as usize).saturating_mul(2)),
            _ => {
                self.pos = self.data.len();
                None
            }
        }
    }

    pub fn string16(&mut self) -> Option<String> {
        self.string16_raw().map(utf16_lossy)
    }

    /// What follows the fields read so far (fields a newer browser may add).
    pub fn rest(&self) -> &'a [u8] {
        &self.data[self.pos..]
    }

    pub fn token(&mut self) -> Option<String> {
        let (high, low) = (self.u64(), self.u64());
        Some(format!("{:016x}{:016x}", high?, low?))
    }

    fn token_pair(&mut self) -> Option<(u64, u64)> {
        let (high, low) = (self.u64(), self.u64());
        Some((high?, low?))
    }
}

/// UTF-16 (little endian), a lone surrogate as U+FFFD (Python's `decode("utf-16-le", "replace")`).
fn utf16_lossy(raw: &[u8]) -> String {
    let units: Vec<u16> = raw.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
    String::from_utf16_lossy(&units)
}

fn i32_at(p: &[u8], at: usize) -> i32 {
    i32::from_le_bytes([p[at], p[at + 1], p[at + 2], p[at + 3]])
}

fn u64_at(p: &[u8], at: usize) -> u64 {
    u64::from_le_bytes(p[at..at + 8].try_into().unwrap_or([0; 8]))
}

/// SessionID::FromSerializedValue
fn session_id(value: i32) -> i32 {
    if value > 0 {
        value
    } else {
        -1
    }
}

fn colour(value: u32) -> &'static str {
    // TabGroupVisualData falls back to grey
    COLOURS.get(value as usize).copied().unwrap_or("grey")
}

/// One navigation of a tab.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Navigation {
    pub index: i64,
    pub url: String,
    pub title: String,
}

/// The index, URL and title of a SerializedNavigationEntry; None when its required fields are not all there.
fn navigation(p: &mut Pickle) -> Option<Navigation> {
    let (index, url, title) = (p.int(), p.string(), p.string16());
    let (page_state, transition) = (p.bytes(), p.int());
    page_state?;
    transition?;
    Some(Navigation {
        index: index? as i64,
        url: url?,
        title: title?,
    })
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Why {
    Unknown,
    Malformed,
    OverLimit,
}

/// What a reader skipped, by kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Skipped {
    pub unknown: u64,
    pub malformed: u64,
    pub over_limit: u64,
}

impl Skipped {
    fn to_value(self) -> Value {
        Value::map(vec![
            ("unknown", Value::int(self.unknown as i64)),
            ("malformed", Value::int(self.malformed as i64)),
            ("over_limit", Value::int(self.over_limit as i64)),
        ])
    }
}

struct Budget<'l> {
    limits: &'l Limits,
    work: u64,
    /// held in all tabs together
    navigations: i64,
    /// closed tabs made (Tabs_ files)
    tabs: usize,
    skipped: Skipped,
    unknown_ids: BTreeSet<u8>,
    /// the command being replayed
    index: i64,
    /// the commands skipped as unknown or malformed: they change nothing
    dropped: Vec<i64>,
}

impl<'l> Budget<'l> {
    fn new(limits: &'l Limits) -> Budget<'l> {
        Budget {
            limits,
            work: 0,
            navigations: 0,
            tabs: 0,
            skipped: Skipped::default(),
            unknown_ids: BTreeSet::new(),
            index: -1,
            dropped: Vec::new(),
        }
    }

    fn spend(&mut self, steps: u64) -> Result<(), SessionError> {
        self.work += steps;
        if self.work > self.limits.work {
            return error("the file takes too long to read; not a session this reader accepts");
        }
        Ok(())
    }

    fn skip(&mut self, why: Why, cid: Option<u8>) {
        match why {
            Why::Unknown => self.skipped.unknown += 1,
            Why::Malformed => self.skipped.malformed += 1,
            Why::OverLimit => self.skipped.over_limit += 1,
        }
        if why != Why::OverLimit && self.dropped.last() != Some(&self.index) {
            self.dropped.push(self.index);
        }
        if let Some(cid) = cid {
            if self.unknown_ids.len() < 64 {
                self.unknown_ids.insert(cid);
            }
        }
    }
}

fn first_at_or_after(navs: &[Navigation], index: i64) -> usize {
    navs.partition_point(|n| n.index < index)
}

fn put_navigation(navs: &mut Vec<Navigation>, nav: Navigation, budget: &mut Budget) -> Result<bool, SessionError> {
    budget.spend(1)?;
    let i = first_at_or_after(navs, nav.index);
    if i < navs.len() && navs[i].index == nav.index {
        navs[i] = nav;
        return Ok(true);
    }
    if navs.len() >= budget.limits.navigations || budget.navigations >= budget.limits.all_navigations {
        return Ok(false);
    }
    budget.navigations += 1;
    navs.insert(i, nav);
    Ok(true)
}

/// The position of the current navigation: the first one at or after its index, else the last.
fn resolved_current(navs: &[Navigation], current: i64) -> i64 {
    let i = first_at_or_after(navs, current);
    if i == navs.len() {
        navs.len() as i64 - 1
    } else {
        i as i64
    }
}

fn navigations_value(navs: &[Navigation]) -> Value {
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
}

fn opt_str(text: &Option<String>) -> Value {
    text.as_deref().map_or(Value::Null, Value::str)
}

fn bounds_value(bounds: &Option<[i64; 4]>) -> Value {
    match bounds {
        None => Value::Null,
        Some(b) => Value::List(b.iter().map(|v| Value::int(*v)).collect()),
    }
}

fn unknown_ids_value(ids: &[u8]) -> Value {
    Value::List(ids.iter().map(|id| Value::int(*id as i64)).collect())
}

// --- Session_: the windows that come back ----------------------------------------------------------------------

/// A window's type: its name, or the number when it has none.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WindowType {
    Named(&'static str),
    Number(i32),
}

impl WindowType {
    fn of(value: i32) -> WindowType {
        match WINDOW_TYPES.get(value as usize) {
            Some(name) if value >= 0 => WindowType::Named(name),
            _ => WindowType::Number(value),
        }
    }
}

/// A tab group of a window.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Group {
    pub id: String,
    pub title: String,
    pub color: &'static str,
    pub collapsed: bool,
}

/// A tab of a window: its pages, the current one (a position) and its group.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tab {
    pub id: i64,
    pub pinned: bool,
    pub group: Option<String>,
    pub current: i64,
    pub navigations: Vec<Navigation>,
}

/// A window as the browser would restore it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Window {
    pub id: i64,
    pub kind: WindowType,
    pub show_state: &'static str,
    pub bounds: Option<[i64; 4]>,
    pub selected_tab: i64,
    pub user_title: String,
    pub app_name: String,
    pub tabs: Vec<Tab>,
    pub groups: Vec<Group>,
}

impl Window {
    pub fn to_value(&self) -> Value {
        Value::map(vec![
            ("id", Value::int(self.id)),
            (
                "type",
                match &self.kind {
                    WindowType::Named(name) => Value::str(name),
                    WindowType::Number(n) => Value::int(*n as i64),
                },
            ),
            ("show_state", Value::str(self.show_state)),
            ("bounds", bounds_value(&self.bounds)),
            ("selected_tab", Value::int(self.selected_tab)),
            ("user_title", Value::str(&self.user_title)),
            ("app_name", Value::str(&self.app_name)),
            (
                "tabs",
                Value::List(
                    self.tabs
                        .iter()
                        .map(|t| {
                            Value::map(vec![
                                ("id", Value::int(t.id)),
                                ("pinned", Value::Bool(t.pinned)),
                                ("group", opt_str(&t.group)),
                                ("current", Value::int(t.current)),
                                ("navigations", navigations_value(&t.navigations)),
                            ])
                        })
                        .collect(),
                ),
            ),
            (
                "groups",
                Value::List(
                    self.groups
                        .iter()
                        .map(|g| {
                            Value::map(vec![
                                ("id", Value::str(&g.id)),
                                ("title", Value::str(&g.title)),
                                ("color", Value::str(g.color)),
                                ("collapsed", Value::Bool(g.collapsed)),
                            ])
                        })
                        .collect(),
                ),
            ),
        ])
    }
}

/// The reading of a `Session_` file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionReading {
    pub windows: Vec<Window>,
    pub active_window: Option<usize>,
    pub commands: u64,
    pub marker: bool,
    pub complete: bool,
    pub skipped: Skipped,
    pub unknown_ids: Vec<u8>,
}

impl SessionReading {
    /// The reading without the counts of how it was read: what a copy must keep.
    pub fn essence(&self) -> SessionReading {
        SessionReading {
            commands: 0,
            skipped: Skipped::default(),
            unknown_ids: Vec::new(),
            ..self.clone()
        }
    }

    pub fn to_value(&self) -> Value {
        Value::Map(self.pairs().into())
    }

    fn pairs(&self) -> Vec<(Text, Value)> {
        pyjson::pairs(vec![
            (
                "windows",
                Value::List(self.windows.iter().map(Window::to_value).collect()),
            ),
            (
                "active_window",
                self.active_window.map_or(Value::Null, |i| Value::int(i as i64)),
            ),
            ("commands", Value::int(self.commands as i64)),
            ("marker", Value::Bool(self.marker)),
            ("complete", Value::Bool(self.complete)),
            ("skipped", self.skipped.to_value()),
            ("unknown_ids", unknown_ids_value(&self.unknown_ids)),
        ])
    }
}

struct STab {
    id: i32,
    window: Option<i32>,
    visual: i32,
    current: i64,
    pinned: bool,
    group: Option<String>,
    navs: Vec<Navigation>,
}

struct SWindow {
    id: i32,
    kind: Option<i32>,
    selected: i32,
    bounds: Option<[i64; 4]>,
    show: &'static str,
    user_title: String,
    app_name: String,
}

struct SGroup {
    title: String,
    colour: &'static str,
    collapsed: bool,
}

enum Outcome {
    Skipped,
    Done,
    Active(i32),
}

struct SessionReplay<'b, 'l> {
    tabs: BTreeMap<i32, STab>,
    windows: BTreeMap<i32, SWindow>,
    groups: HashMap<String, SGroup>,
    budget: &'b mut Budget<'l>,
}

impl SessionReplay<'_, '_> {
    fn tab(&mut self, tid: i32) -> Option<&mut STab> {
        let tid = session_id(tid);
        if !self.tabs.contains_key(&tid) {
            if self.tabs.len() >= self.budget.limits.tabs {
                return None;
            }
            self.tabs.insert(
                tid,
                STab {
                    id: tid,
                    window: None,
                    visual: -1,
                    current: -1,
                    pinned: false,
                    group: None,
                    navs: Vec::new(),
                },
            );
        }
        self.tabs.get_mut(&tid)
    }

    fn window(&mut self, wid: i32) -> Option<&mut SWindow> {
        let wid = session_id(wid);
        if !self.windows.contains_key(&wid) {
            if self.windows.len() >= self.budget.limits.windows {
                return None;
            }
            self.windows.insert(
                wid,
                SWindow {
                    id: wid,
                    kind: None,
                    selected: -1,
                    bounds: None,
                    show: "default",
                    user_title: String::new(),
                    app_name: String::new(),
                },
            );
        }
        self.windows.get_mut(&wid)
    }

    fn group_exists_or_fits(&mut self, token: &str) -> bool {
        if self.groups.contains_key(token) {
            return true;
        }
        if self.groups.len() >= self.budget.limits.groups {
            return false;
        }
        self.groups.insert(
            token.to_string(),
            SGroup {
                title: String::new(),
                colour: "grey",
                collapsed: false,
            },
        );
        true
    }

    fn bad(&mut self) -> Result<Outcome, SessionError> {
        self.budget.skip(Why::Malformed, None);
        Ok(Outcome::Skipped)
    }

    fn full(&mut self) -> Result<Outcome, SessionError> {
        self.budget.skip(Why::OverLimit, None);
        Ok(Outcome::Skipped)
    }

    /// ProcessTabNavigationPathPrunedCommand: `count` navigations from `index` are gone.
    fn prune(&mut self, tid: i32, index: i64, count: i64) -> Result<(), SessionError> {
        let tid = session_id(tid);
        let Some(tab) = self.tabs.get_mut(&tid) else {
            return Ok(());
        };
        self.budget.spend(1 + tab.navs.len() as u64)?;
        let end = index + count;
        if index <= tab.current && tab.current < end {
            tab.current = index - 1;
        } else if tab.current >= end {
            tab.current -= count;
        }
        let (lo, hi) = (first_at_or_after(&tab.navs, index), first_at_or_after(&tab.navs, end));
        self.budget.navigations -= hi.saturating_sub(lo) as i64;
        tab.navs.drain(lo..hi.max(lo));
        for nav in &mut tab.navs {
            if nav.index >= index {
                nav.index -= count;
            }
        }
        Ok(())
    }

    /// Replay one command. A command skipped as unknown or malformed changes nothing (a copy may leave it out).
    fn replay(&mut self, cid: u8, payload: &[u8]) -> Result<Outcome, SessionError> {
        match cid {
            S_TAB_WINDOW
            | S_TAB_INDEX
            | S_SELECTED_NAVIGATION
            | S_PRUNED_BACK
            | S_PRUNED_FRONT
            | S_SELECTED_TAB
            | S_WINDOW_TYPE => {
                if payload.len() != 8 {
                    return self.bad();
                }
                let (first, value) = (i32_at(payload, 0), i32_at(payload, 4));
                match cid {
                    S_TAB_WINDOW => {
                        let Some(t) = self.tab(value) else { return self.full() };
                        t.window = Some(session_id(first));
                    }
                    S_SELECTED_TAB | S_WINDOW_TYPE => {
                        let Some(w) = self.window(first) else {
                            return self.full();
                        };
                        if cid == S_SELECTED_TAB {
                            w.selected = value;
                        } else {
                            // a window without a type is a constrained one, which is dropped
                            w.kind = Some(value);
                        }
                    }
                    _ => {
                        let Some(t) = self.tab(first) else { return self.full() };
                        match cid {
                            S_TAB_INDEX => t.visual = value,
                            S_SELECTED_NAVIGATION => t.current = value as i64,
                            S_PRUNED_BACK => {
                                let len = t.navs.len();
                                let cut = first_at_or_after(&t.navs, value as i64);
                                t.navs.truncate(cut);
                                self.budget.spend(len as u64)?;
                                self.budget.navigations -= (len - cut) as i64;
                            }
                            _ => {
                                if value <= 0 {
                                    return self.bad();
                                }
                                self.prune(first, 0, value as i64)?;
                            }
                        }
                    }
                }
                Ok(Outcome::Done)
            }
            S_PRUNED => {
                if payload.len() != 12 {
                    return self.bad();
                }
                let (tid, index, count) = (i32_at(payload, 0), i32_at(payload, 4), i32_at(payload, 8));
                if index < 0 || count <= 0 {
                    return self.bad();
                }
                if self.tab(tid).is_none() {
                    return self.full();
                }
                self.prune(tid, index as i64, count as i64)?;
                Ok(Outcome::Done)
            }
            S_NAVIGATION => {
                let mut p = Pickle::new(payload);
                let tid = p.int();
                let nav = if tid.is_some() { navigation(&mut p) } else { None };
                let (Some(tid), Some(nav)) = (tid, nav) else {
                    return self.bad();
                };
                if self.tab(tid).is_none() {
                    return self.full();
                }
                let tid = session_id(tid);
                let Some(t) = self.tabs.get_mut(&tid) else {
                    return self.full();
                };
                if !put_navigation(&mut t.navs, nav, self.budget)? {
                    return self.full();
                }
                Ok(Outcome::Done)
            }
            S_WINDOW_BOUNDS3 | S_WINDOW_BOUNDS2 => {
                if payload.len() != 24 {
                    return self.bad();
                }
                let fields: Vec<i32> = (0..6).map(|i| i32_at(payload, 4 * i)).collect();
                let last = if cid == S_WINDOW_BOUNDS3 {
                    show_state(fields[5])
                } else if payload[20] != 0 {
                    "maximized"
                } else {
                    "normal"
                };
                let Some(w) = self.window(fields[0]) else {
                    return self.full();
                };
                w.bounds = Some([fields[1] as i64, fields[2] as i64, fields[3] as i64, fields[4] as i64]);
                w.show = last;
                Ok(Outcome::Done)
            }
            S_TAB_CLOSED | S_WINDOW_CLOSED => {
                if payload.len() != 16 {
                    return self.bad();
                }
                let id = session_id(i32_at(payload, 0));
                if cid == S_TAB_CLOSED {
                    if let Some(gone) = self.tabs.remove(&id) {
                        self.budget.navigations -= gone.navs.len() as i64;
                    }
                } else {
                    self.windows.remove(&id);
                }
                Ok(Outcome::Done)
            }
            S_PINNED => {
                if payload.len() != 8 {
                    return self.bad();
                }
                let pinned = payload[4] != 0;
                let Some(t) = self.tab(i32_at(payload, 0)) else {
                    return self.full();
                };
                t.pinned = pinned;
                Ok(Outcome::Done)
            }
            S_TAB_GROUP | S_SPLIT_TAB => {
                if payload.len() != 32 {
                    return self.bad();
                }
                let group = if payload[24] != 0 {
                    Some(format!("{:016x}{:016x}", u64_at(payload, 8), u64_at(payload, 16)))
                } else {
                    None
                };
                let Some(t) = self.tab(i32_at(payload, 0)) else {
                    return self.full();
                };
                if cid == S_TAB_GROUP {
                    t.group = group;
                }
                Ok(Outcome::Done)
            }
            S_GROUP_METADATA2 => {
                let mut p = Pickle::new(payload);
                let token = p.token();
                let title = if token.is_some() { p.string16() } else { None };
                let colour_value = if title.is_some() { p.u32() } else { None };
                let (Some(token), Some(title), Some(colour_value)) = (token, title, colour_value) else {
                    return self.bad();
                };
                let collapsed = p.bool();
                // a saved group must name its saved id
                if p.bool() == Some(true) && p.string().is_none() {
                    return self.bad();
                }
                if !self.group_exists_or_fits(&token) {
                    return self.full();
                }
                if let Some(g) = self.groups.get_mut(&token) {
                    g.title = title;
                    g.colour = colour(colour_value);
                    g.collapsed = collapsed == Some(true);
                }
                Ok(Outcome::Done)
            }
            S_ACTIVE_WINDOW => {
                if payload.len() != 4 {
                    return self.bad();
                }
                Ok(Outcome::Active(session_id(i32_at(payload, 0))))
            }
            S_LAST_ACTIVE | S_ALL_WORKSPACES => {
                let want = if cid == S_LAST_ACTIVE { 16 } else { 8 };
                if payload.len() == want {
                    Ok(Outcome::Done)
                } else {
                    self.bad()
                }
            }
            S_APP_ID | S_WINDOW_APP_NAME | S_WINDOW_TITLE | S_USER_AGENT | S_SESSION_STORAGE | S_WORKSPACE2
            | S_TAB_GUID => {
                let mut p = Pickle::new(payload);
                let (owner, text) = (p.int(), p.string());
                let (Some(owner), Some(text)) = (owner, text) else {
                    return self.bad();
                };
                if cid == S_TAB_GUID && !is_uuid(&text) {
                    return self.bad();
                }
                if cid == S_WINDOW_APP_NAME || cid == S_WINDOW_TITLE {
                    let Some(w) = self.window(owner) else {
                        return self.full();
                    };
                    if cid == S_WINDOW_APP_NAME {
                        w.app_name = text;
                    } else {
                        w.user_title = text;
                    }
                }
                Ok(Outcome::Done)
            }
            S_USER_AGENT2 => {
                let mut p = Pickle::new(payload);
                if p.int().is_none() || p.string().is_none() {
                    return self.bad();
                }
                match p.bool() {
                    None => self.bad(),
                    Some(true) if p.string().is_none() => self.bad(),
                    Some(_) => Ok(Outcome::Done),
                }
            }
            S_TAB_EXTRA | S_WINDOW_EXTRA => {
                let mut p = Pickle::new(payload);
                if p.int().is_some() && p.string().is_some() && p.string().is_some() {
                    Ok(Outcome::Done)
                } else {
                    self.bad()
                }
            }
            S_TAB_DATA => {
                let mut p = Pickle::new(payload);
                if p.int().is_none() {
                    return self.bad();
                }
                let Some(count) = p.int() else { return self.bad() };
                for _ in 0..count.max(0) {
                    self.budget.spend(1)?;
                    if p.string().is_none() || p.string().is_none() {
                        return self.bad();
                    }
                }
                Ok(Outcome::Done)
            }
            S_PLATFORM_ID => {
                if Pickle::new(payload).string().is_some() {
                    Ok(Outcome::Done)
                } else {
                    self.bad()
                }
            }
            S_SPLIT_DATA => {
                let mut p = Pickle::new(payload);
                if p.token().is_some() && p.double().is_some() && p.string().is_some() {
                    Ok(Outcome::Done)
                } else {
                    self.bad()
                }
            }
            _ => {
                self.budget.skip(Why::Unknown, Some(cid));
                Ok(Outcome::Skipped)
            }
        }
    }

    /// AddTabsToWindows, SortTabsBasedOnVisualOrderAndClear and UpdateSelectedTabIndex, then the reading.
    fn out(self, active: Option<i32>, info: Info) -> SessionReading {
        let mut members: HashMap<i32, Vec<&STab>> = HashMap::new();
        for t in self.tabs.values() {
            let Some(w) = t.window.and_then(|wid| self.windows.get(&wid)) else {
                continue;
            };
            if t.navs.is_empty() {
                continue;
            }
            members.entry(w.id).or_default().push(t);
        }
        let mut windows = Vec::new();
        for (wid, w) in &self.windows {
            let (Some(kind), Some(tabs)) = (w.kind, members.get_mut(wid)) else {
                // constrained or empty: the browser drops it
                continue;
            };
            tabs.sort_by_key(|t| (t.visual, t.id));
            let selected = tabs.iter().position(|t| t.visual == w.selected).unwrap_or(0);
            let (mut groups, mut seen, mut out_tabs) = (Vec::new(), HashSet::new(), Vec::new());
            for t in tabs.iter() {
                if let Some(token) = &t.group {
                    if seen.insert(token.clone()) {
                        let (title, color, collapsed) = match self.groups.get(token) {
                            Some(g) => (g.title.clone(), g.colour, g.collapsed),
                            None => (String::new(), "grey", false),
                        };
                        groups.push(Group {
                            id: token.clone(),
                            title,
                            color,
                            collapsed,
                        });
                    }
                }
                out_tabs.push(Tab {
                    id: t.id as i64,
                    pinned: t.pinned,
                    group: t.group.clone(),
                    current: resolved_current(&t.navs, t.current),
                    navigations: t.navs.clone(),
                });
            }
            windows.push(Window {
                id: *wid as i64,
                kind: WindowType::of(kind),
                show_state: w.show,
                bounds: w.bounds,
                selected_tab: selected as i64,
                user_title: w.user_title.clone(),
                app_name: w.app_name.clone(),
                tabs: out_tabs,
                groups,
            });
        }
        let active_window = active.and_then(|a| windows.iter().position(|w| w.id == a as i64));
        SessionReading {
            windows,
            active_window,
            commands: info.commands,
            marker: info.marker,
            complete: info.complete,
            skipped: self.budget.skipped,
            unknown_ids: self.budget.unknown_ids.iter().copied().collect(),
        }
    }
}

fn is_uuid(text: &str) -> bool {
    let b = text.as_bytes();
    b.len() == 36
        && b.iter().enumerate().all(|(i, c)| {
            if matches!(i, 8 | 13 | 18 | 23) {
                *c == b'-'
            } else {
                c.is_ascii_hexdigit()
            }
        })
}

/// The reading of a `Session_` file: its windows, tabs and groups as the browser would restore them.
pub fn read_session(data: &[u8]) -> Result<SessionReading, SessionError> {
    read_session_with(data, &Limits::DEFAULT)
}

pub fn read_session_with(data: &[u8], limits: &Limits) -> Result<SessionReading, SessionError> {
    replay_session(data, &mut Budget::new(limits))
}

fn replay_session(data: &[u8], budget: &mut Budget) -> Result<SessionReading, SessionError> {
    let mut commands = Commands::new(data, budget.limits)?;
    let mut replay = SessionReplay {
        tabs: BTreeMap::new(),
        windows: BTreeMap::new(),
        groups: HashMap::new(),
        budget,
    };
    let mut active = None;
    let mut index = 0i64;
    while let Some((cid, payload)) = commands.next()? {
        replay.budget.index = index;
        index += 1;
        replay.budget.spend(1)?;
        if let Outcome::Active(id) = replay.replay(cid, payload)? {
            active = Some(id);
        }
    }
    Ok(replay.out(active, commands.info))
}

// --- Tabs_: recently closed ------------------------------------------------------------------------------------

/// A closed tab's group, as the reading shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClosedGroup {
    pub title: String,
    pub color: &'static str,
    pub collapsed: bool,
}

/// A recently closed tab, alone or in a window, group or split.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClosedTab {
    pub pinned: bool,
    pub group: Option<ClosedGroup>,
    pub current: i64,
    pub navigations: Vec<Navigation>,
}

impl ClosedTab {
    fn pairs(&self) -> Vec<(&'static str, Value)> {
        let group = match &self.group {
            None => Value::Null,
            Some(g) => Value::map(vec![
                ("title", Value::str(&g.title)),
                ("color", Value::str(g.color)),
                ("collapsed", Value::Bool(g.collapsed)),
            ]),
        };
        vec![
            ("pinned", Value::Bool(self.pinned)),
            ("group", group),
            ("current", Value::int(self.current)),
            ("navigations", navigations_value(&self.navigations)),
        ]
    }
}

/// One recently closed entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Entry {
    Tab(ClosedTab),
    Window {
        kind: &'static str,
        show_state: &'static str,
        bounds: Option<[i64; 4]>,
        selected_tab: i64,
        user_title: String,
        tabs: Vec<ClosedTab>,
    },
    Group {
        title: String,
        color: &'static str,
        tabs: Vec<ClosedTab>,
    },
    Split {
        tabs: Vec<ClosedTab>,
    },
}

impl Entry {
    pub fn kind(&self) -> &'static str {
        match self {
            Entry::Tab(_) => "tab",
            Entry::Window { .. } => "window",
            Entry::Group { .. } => "group",
            Entry::Split { .. } => "split",
        }
    }

    pub fn tabs(&self) -> &[ClosedTab] {
        match self {
            Entry::Tab(t) => std::slice::from_ref(t),
            Entry::Window { tabs, .. } | Entry::Group { tabs, .. } | Entry::Split { tabs } => tabs,
        }
    }

    pub fn to_value(&self) -> Value {
        let mut pairs = vec![("kind", Value::str(self.kind()))];
        match self {
            Entry::Tab(t) => {
                pairs.extend(t.pairs());
                return Value::map(pairs);
            }
            Entry::Window {
                kind,
                show_state,
                bounds,
                selected_tab,
                user_title,
                ..
            } => pairs.extend([
                ("type", Value::str(kind)),
                ("show_state", Value::str(show_state)),
                ("bounds", bounds_value(bounds)),
                ("selected_tab", Value::int(*selected_tab)),
                ("user_title", Value::str(user_title)),
            ]),
            Entry::Group { title, color, .. } => {
                pairs.extend([("title", Value::str(title)), ("color", Value::str(color))])
            }
            Entry::Split { .. } => {}
        }
        let tabs = self.tabs().iter().map(|t| Value::map(t.pairs())).collect();
        pairs.push(("tabs", Value::List(tabs)));
        Value::map(pairs)
    }
}

/// The reading of a `Tabs_` file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClosedReading {
    pub entries: Vec<Entry>,
    pub commands: u64,
    pub marker: bool,
    pub complete: bool,
    pub skipped: Skipped,
    pub unknown_ids: Vec<u8>,
}

impl ClosedReading {
    /// The reading without the counts of how it was read: what a copy must keep.
    pub fn essence(&self) -> ClosedReading {
        ClosedReading {
            commands: 0,
            skipped: Skipped::default(),
            unknown_ids: Vec::new(),
            ..self.clone()
        }
    }

    pub fn to_value(&self) -> Value {
        Value::Map(self.pairs().into())
    }

    fn pairs(&self) -> Vec<(Text, Value)> {
        pyjson::pairs(vec![
            (
                "entries",
                Value::List(self.entries.iter().map(Entry::to_value).collect()),
            ),
            ("commands", Value::int(self.commands as i64)),
            ("marker", Value::Bool(self.marker)),
            ("complete", Value::Bool(self.complete)),
            ("skipped", self.skipped.to_value()),
            ("unknown_ids", unknown_ids_value(&self.unknown_ids)),
        ])
    }
}

/// A closed tab while it is read (its group keeps its id, which the reading leaves out).
struct CTab {
    original_id: i32,
    current: i64,
    pinned: bool,
    group: Option<ClosedGroup>,
    navs: Vec<Navigation>,
}

impl CTab {
    fn new() -> CTab {
        CTab {
            original_id: -1,
            current: 0,
            pinned: false,
            group: None,
            navs: Vec::new(),
        }
    }

    fn valid(&self) -> bool {
        !self.navs.is_empty() && 0 <= self.current && self.current < self.navs.len() as i64
    }

    fn out(&self) -> ClosedTab {
        ClosedTab {
            pinned: self.pinned,
            group: self.group.clone(),
            current: self.current,
            navigations: self.navs.clone(),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Holds {
    Window,
    Group,
    Split,
}

/// A window, group or split while it is read: its tabs are places in the list of all tabs.
struct Container {
    holds: Holds,
    original_id: i32,
    window_type: &'static str,
    show_state: &'static str,
    bounds: Option<[i64; 4]>,
    selected: i64,
    user_title: String,
    app_name: String,
    title: String,
    color: &'static str,
    tabs: Vec<usize>,
}

enum Item {
    Tab(usize),
    Container(Container),
}

impl Item {
    fn original_id(&self, tabs: &[CTab]) -> i32 {
        match self {
            Item::Tab(t) => tabs[*t].original_id,
            Item::Container(c) => c.original_id,
        }
    }
}

/// (the entry, its original id, how many tabs follow) of a window, group or split command; None when it cannot
/// be read.
fn closed_container(cid: u8, payload: &[u8]) -> Option<(Container, i32, i64)> {
    let blank = |holds| Container {
        holds,
        original_id: -1,
        window_type: "normal",
        show_state: "default",
        bounds: None,
        selected: 0,
        user_title: String::new(),
        app_name: String::new(),
        title: String::new(),
        color: "grey",
        tabs: Vec::new(),
    };
    if cid == T_WINDOW_OLD {
        if payload.len() != 24 && payload.len() != 12 {
            return None;
        }
        let (wid, selected, count) = (i32_at(payload, 0), i32_at(payload, 4), i32_at(payload, 8));
        if count <= 0 {
            return None;
        }
        let mut window = blank(Holds::Window);
        window.selected = selected as i64;
        return Some((window, session_id(wid), count as i64));
    }
    let mut p = Pickle::new(payload);
    if cid == T_WINDOW {
        let (wid, selected, count, _time) = (p.int(), p.int(), p.int(), p.i64());
        let (x, y, width, height, show) = (p.int(), p.int(), p.int(), p.int(), p.int());
        let workspace = p.string();
        let (wid, selected, count, _time, x, y, width, height, show, _workspace) = (
            wid?, selected?, count?, _time?, x?, y?, width?, height?, show?, workspace?,
        );
        let window_type = p.int().unwrap_or(0);
        let show_state = closed_show_state(show)?;
        if width < 0 || height < 0 || !(0..WINDOW_TYPES.len() as i32).contains(&window_type) {
            return None;
        }
        if count <= 0 {
            return None;
        }
        let mut window = blank(Holds::Window);
        window.window_type = WINDOW_TYPES[window_type as usize];
        window.show_state = show_state;
        window.bounds = if (x, y, width, height) == (0, 0, 0, 0) {
            None
        } else {
            Some([x as i64, y as i64, width as i64, height as i64])
        };
        window.selected = selected as i64;
        return Some((window, session_id(wid), count as i64));
    }
    if cid == T_CREATE_GROUP {
        let token = p.token();
        let ids = if token.is_some() {
            (p.int(), p.int(), p.int())
        } else {
            (None, None, None)
        };
        let (gid, count) = match ids {
            (Some(gid), Some(count), Some(_)) => (gid, count),
            _ => return None,
        };
        let title = p.string16()?;
        let colour_value = p.u32()?;
        let saved = p.bool();
        if saved == Some(true) && p.string().is_none_or(|s| s.is_empty()) {
            return None;
        }
        p.i64()?;
        if count <= 0 {
            return None;
        }
        let mut group = blank(Holds::Group);
        group.title = title;
        group.color = colour(colour_value);
        return Some((group, session_id(gid), count as i64));
    }
    // T_CREATE_SPLIT
    let token = p.token();
    let sid = if token.is_some() { p.int() } else { None };
    let sid = sid?;
    p.i64()?;
    Some((blank(Holds::Split), session_id(sid), 2))
}

fn closed_tab_command(cid: u8, payload: &[u8], t: &mut CTab, budget: &mut Budget) -> Result<bool, SessionError> {
    if cid == T_PINNED {
        // only written for a pinned tab; its contents do not matter
        t.pinned = true;
        return Ok(true);
    }
    let mut p = Pickle::new(payload);
    Ok(match cid {
        T_NAVIGATION => {
            let nav = if p.int().is_some() { navigation(&mut p) } else { None };
            let Some(mut nav) = nav else { return Ok(false) };
            if t.navs.len() >= budget.limits.navigations || budget.navigations >= budget.limits.all_navigations {
                budget.skip(Why::OverLimit, None);
                return Ok(true);
            }
            // the browser numbers them by their order
            nav.index = t.navs.len() as i64;
            t.navs.push(nav);
            budget.navigations += 1;
            budget.spend(1)?;
            true
        }
        T_GROUP_DATA => {
            let token = p.token();
            let title = p.string16();
            let colour_value = if title.is_some() { p.u32() } else { None };
            let (Some(_token), Some(title), Some(colour_value)) = (token, title, colour_value) else {
                return Ok(false);
            };
            if p.bool() == Some(true) && p.string().is_none_or(|s| s.is_empty()) {
                return Ok(false);
            }
            let collapsed = p.bool();
            t.group = Some(ClosedGroup {
                title,
                color: colour(colour_value),
                collapsed: collapsed == Some(true),
            });
            true
        }
        T_APP_ID | T_USER_AGENT => p.int().is_some() && p.string().is_some(),
        T_USER_AGENT2 => {
            if p.int().is_none() || p.string().is_none() {
                return Ok(false);
            }
            match p.bool() {
                None => false,
                Some(has_metadata) => !has_metadata || p.string().is_some(),
            }
        }
        T_TAB_EXTRA => p.int().is_some() && p.string().is_some() && p.string().is_some(),
        _ => p.token().is_some(), // T_SPLIT_DATA
    })
}

/// The reading of a `Tabs_` file: the recently closed tabs, windows, groups and splits, newest first.
pub fn read_closed(data: &[u8]) -> Result<ClosedReading, SessionError> {
    read_closed_with(data, &Limits::DEFAULT)
}

pub fn read_closed_with(data: &[u8], limits: &Limits) -> Result<ClosedReading, SessionError> {
    replay_closed(data, &mut Budget::new(limits))
}

/// The replay of CreateEntriesFromCommands. The browser drops the whole list at the first command it cannot use;
/// here such a command is skipped (it changes nothing) and the rest is read.
fn replay_closed(data: &[u8], budget: &mut Budget) -> Result<ClosedReading, SessionError> {
    let mut commands = Commands::new(data, budget.limits)?;
    let mut tabs: Vec<CTab> = Vec::new();
    let mut entries: Vec<Item> = Vec::new();
    // an open entry: the tab whose commands follow, and the window, group or split whose tabs are to come
    let mut tab: Option<usize> = None;
    let mut holder: Option<(usize, i64)> = None;
    let holding = |entries: &Vec<Item>, holder: &Option<(usize, i64)>, kind: Holds| match holder {
        Some((at, _)) => matches!(entries.get(*at), Some(Item::Container(c)) if c.holds == kind),
        None => false,
    };
    let remove = |entries: &mut Vec<Item>, tabs: &[CTab], budget: &mut Budget, original_id: i32| {
        if original_id == -1 {
            return Ok(());
        }
        for i in 0..entries.len() {
            budget.spend(1)?;
            if entries[i].original_id(tabs) == original_id {
                entries.remove(i);
                return Ok(());
            }
        }
        Ok::<(), SessionError>(())
    };
    let mut index = 0i64;
    while let Some((cid, payload)) = commands.next()? {
        budget.index = index;
        index += 1;
        budget.spend(1)?;
        match cid {
            T_RESTORED => {
                if payload.len() != 4
                    || holding(&entries, &holder, Holds::Window)
                    || holding(&entries, &holder, Holds::Group)
                {
                    budget.skip(Why::Malformed, None);
                    continue;
                }
                tab = None;
                holder = None;
                remove(&mut entries, &tabs, budget, session_id(i32_at(payload, 0)))?;
            }
            T_WINDOW | T_WINDOW_OLD | T_CREATE_GROUP | T_CREATE_SPLIT => {
                let parsed = closed_container(cid, payload);
                let (Some((mut container, original_id, count)), None) = (parsed, holder) else {
                    budget.skip(Why::Malformed, None);
                    continue;
                };
                if entries.len() >= budget.limits.entries {
                    budget.skip(Why::OverLimit, None);
                    tab = None;
                    holder = None;
                    continue;
                }
                remove(&mut entries, &tabs, budget, original_id)?;
                container.original_id = original_id;
                entries.push(Item::Container(container));
                holder = Some((entries.len() - 1, count));
            }
            T_SELECTED_NAVIGATION => {
                let (id, current) = match payload.len() {
                    16 | 8 => (i32_at(payload, 0), i32_at(payload, 4)),
                    _ => {
                        budget.skip(Why::Malformed, None);
                        continue;
                    }
                };
                if budget.tabs >= budget.limits.tabs {
                    budget.skip(Why::OverLimit, None);
                    tab = None;
                    continue;
                }
                budget.tabs += 1;
                let mut t = CTab::new();
                t.current = current as i64;
                t.original_id = session_id(id);
                match holder {
                    Some((at, count)) => {
                        tabs.push(t);
                        if let Some(Item::Container(c)) = entries.get_mut(at) {
                            c.tabs.push(tabs.len() - 1);
                        }
                        holder = if count - 1 <= 0 { None } else { Some((at, count - 1)) };
                        budget.spend(1)?;
                    }
                    None => {
                        if entries.len() >= budget.limits.entries {
                            budget.skip(Why::OverLimit, None);
                            tab = None;
                            continue;
                        }
                        remove(&mut entries, &tabs, budget, session_id(id))?;
                        tabs.push(t);
                        entries.push(Item::Tab(tabs.len() - 1));
                    }
                }
                tab = Some(tabs.len() - 1);
            }
            T_NAVIGATION | T_PINNED | T_GROUP_DATA | T_APP_ID | T_USER_AGENT | T_USER_AGENT2 | T_TAB_EXTRA
            | T_SPLIT_DATA => {
                let Some(t) = tab.and_then(|t| tabs.get_mut(t)) else {
                    budget.skip(Why::Malformed, None);
                    continue;
                };
                if !closed_tab_command(cid, payload, t, budget)? {
                    budget.skip(Why::Malformed, None);
                }
            }
            T_WINDOW_APP_NAME | T_WINDOW_TITLE => {
                let mut p = Pickle::new(payload);
                let (owner, text) = (p.int(), p.string());
                let window = match holder {
                    Some((at, _)) => match entries.get_mut(at) {
                        Some(Item::Container(c)) if c.holds == Holds::Window => Some(c),
                        _ => None,
                    },
                    None => None,
                };
                let (Some(window), Some(_), Some(text)) = (window, owner, text) else {
                    budget.skip(Why::Malformed, None);
                    continue;
                };
                if cid == T_WINDOW_APP_NAME {
                    window.app_name = text;
                } else {
                    window.user_title = text;
                }
            }
            _ => budget.skip(Why::Unknown, Some(cid)),
        }
    }
    let mut out = Vec::new();
    for item in entries.iter().rev() {
        match item {
            Item::Tab(t) => {
                if tabs[*t].valid() {
                    out.push(Entry::Tab(tabs[*t].out()));
                }
            }
            Item::Container(c) => {
                let members: Vec<&CTab> = c.tabs.iter().map(|t| &tabs[*t]).collect();
                if c.holds == Holds::Window && !(0 <= c.selected && c.selected < members.len() as i64) {
                    continue;
                }
                if c.holds == Holds::Split && members.len() != 2 {
                    continue;
                }
                if !members.iter().all(|t| t.valid()) {
                    continue;
                }
                let closed: Vec<ClosedTab> = members.iter().map(|t| t.out()).collect();
                out.push(match c.holds {
                    Holds::Window => Entry::Window {
                        kind: c.window_type,
                        show_state: c.show_state,
                        bounds: c.bounds,
                        selected_tab: c.selected,
                        user_title: c.user_title.clone(),
                        tabs: closed,
                    },
                    Holds::Group => Entry::Group {
                        title: c.title.clone(),
                        color: c.color,
                        tabs: closed,
                    },
                    Holds::Split => Entry::Split { tabs: closed },
                });
            }
        }
    }
    let info = commands.info;
    Ok(ClosedReading {
        entries: out,
        commands: info.commands,
        marker: info.marker,
        complete: info.complete,
        skipped: budget.skipped,
        unknown_ids: budget.unknown_ids.iter().copied().collect(),
    })
}

// --- a profile's files -----------------------------------------------------------------------------------------

/// Python's `strerror` of an error: the system's words without the code.
pub fn strerror(error: &io::Error) -> String {
    let text = error.to_string();
    let text = match text.rfind(" (os error ") {
        Some(at) => &text[..at],
        None => &text,
    };
    text.strip_suffix('.').unwrap_or(text).to_string()
}

fn name_of(path: &Path) -> String {
    path.file_name().unwrap_or_default().to_string_lossy().into_owned()
}

/// Whether `path` is a link or a junction (never followed).
pub fn is_link(path: &Path) -> bool {
    let Ok(meta) = fs::symlink_metadata(path) else {
        return false;
    };
    #[cfg(windows)]
    let reparse = std::os::windows::fs::MetadataExt::file_attributes(&meta) & REPARSE_POINT != 0;
    #[cfg(not(windows))]
    let reparse = false;
    meta.file_type().is_symlink() || reparse
}

/// The time in the name of a `<prefix>_<time>` file (`^(Session|Tabs)_([0-9]{1,19})$`).
fn file_time(name: &str, prefix: &str) -> Option<u64> {
    let name = name.strip_suffix('\n').unwrap_or(name);
    let (kind, digits) = name.split_once('_')?;
    if !(kind == "Session" || kind == "Tabs") || kind != prefix {
        return None;
    }
    if digits.is_empty() || digits.len() > 19 || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    digits.parse().ok()
}

/// The `<prefix>_<time>` files of a `Sessions` folder, newest first; links and junctions are left out.
pub fn session_files(sessions: &Path, prefix: &str) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let Ok(entries) = fs::read_dir(sessions) else {
        return Vec::new();
    };
    for entry in entries {
        let Ok(entry) = entry else { return Vec::new() };
        let name = entry.file_name();
        let Some(time) = name.to_str().and_then(|name| file_time(name, prefix)) else {
            continue;
        };
        let path = entry.path();
        let Ok(meta) = fs::symlink_metadata(&path) else {
            return Vec::new();
        };
        if is_link(&path) {
            continue;
        }
        if meta.is_file() {
            let key = if cfg!(windows) {
                name_of(&path).to_lowercase()
            } else {
                name_of(&path)
            };
            found.push((time, key, path));
        }
    }
    found.sort_by(|a, b| (b.0, &b.1).cmp(&(a.0, &a.1)));
    found.into_iter().map(|(_, _, path)| path).collect()
}

/// A file's bytes, refused before reading when it is larger than a session can be.
pub fn read_bytes(path: &Path) -> Result<Vec<u8>, SessionError> {
    read_bytes_with(path, &Limits::DEFAULT)
}

pub fn read_bytes_with(path: &Path, limits: &Limits) -> Result<Vec<u8>, SessionError> {
    let most = limits.file_bytes;
    let larger = || SessionError(format!("{} is larger than {} MB", name_of(path), most / (1024 * 1024)));
    let cannot = |e: io::Error| SessionError(format!("{} cannot be read ({})", name_of(path), strerror(&e)));
    let meta = fs::metadata(path).map_err(cannot)?;
    if meta.len() > most as u64 {
        return Err(larger());
    }
    let mut data = Vec::new();
    File::open(path)
        .and_then(|f| f.take(most as u64 + 1).read_to_end(&mut data))
        .map_err(cannot)?;
    if data.len() > most {
        return Err(larger());
    }
    Ok(data)
}

/// The file of `prefix` the browser would open (the newest one with a complete state), its reading, and notes on
/// the newer files it passed over.
pub struct Newest<R> {
    pub path: Option<PathBuf>,
    pub reading: Option<R>,
    pub notes: Vec<String>,
}

fn newest_of<R>(
    files: Vec<PathBuf>,
    read: impl Fn(&[u8]) -> Result<R, SessionError>,
    marker: impl Fn(&R) -> bool,
) -> Newest<R> {
    let mut notes = Vec::new();
    for path in files {
        let reading = match read_bytes(&path).and_then(|data| read(&data)) {
            Ok(reading) => reading,
            Err(e) => {
                notes.push(format!("{}: {e}", name_of(&path)));
                continue;
            }
        };
        if !marker(&reading) {
            notes.push(format!(
                "{}: no complete state in it (the browser passes over it too)",
                name_of(&path)
            ));
            continue;
        }
        return Newest {
            path: Some(path),
            reading: Some(reading),
            notes,
        };
    }
    Newest {
        path: None,
        reading: None,
        notes,
    }
}

pub fn newest_session(profile: &Path) -> Newest<SessionReading> {
    newest_of(session_files(&profile.join("Sessions"), "Session"), read_session, |r| {
        r.marker
    })
}

pub fn newest_closed(profile: &Path) -> Newest<ClosedReading> {
    newest_of(session_files(&profile.join("Sessions"), "Tabs"), read_closed, |r| {
        r.marker
    })
}

/// The reading of a profile folder: the session that comes back, the recently closed entries, and notes.
pub fn read_profile(profile: &Path) -> Value {
    let session = newest_session(profile);
    let closed = newest_closed(profile);
    let mut notes = session.notes;
    notes.extend(closed.notes);
    if session.path.is_none() && !session_files(&profile.join("Sessions_Encrypted"), "Session").is_empty() {
        notes.push("only encrypted session files were found; this reader does not decrypt them".into());
    }
    let with_file = |path: Option<PathBuf>, pairs: Option<Vec<(Text, Value)>>| match (path, pairs) {
        (Some(path), Some(pairs)) => {
            let mut all = vec![(Text::from("file"), Value::str(&name_of(&path)))];
            all.extend(pairs);
            Value::Map(all.into())
        }
        _ => Value::Null,
    };
    Value::map(vec![
        ("format", Value::str(FORMAT)),
        ("version", Value::int(1)),
        ("session", with_file(session.path, session.reading.map(|r| r.pairs()))),
        ("closed", with_file(closed.path, closed.reading.map(|r| r.pairs()))),
        ("notes", Value::List(notes.iter().map(|n| Value::str(n)).collect())),
    ])
}

/// How many windows, tabs, groups and pinned tabs a session holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Counts {
    pub windows: usize,
    pub tabs: usize,
    pub groups: usize,
    pub pinned: usize,
}

pub fn counts(windows: &[Window]) -> Counts {
    Counts {
        windows: windows.len(),
        tabs: windows.iter().map(|w| w.tabs.len()).sum(),
        groups: windows.iter().map(|w| w.groups.len()).sum(),
        pinned: windows.iter().flat_map(|w| &w.tabs).filter(|t| t.pinned).count(),
    }
}

// --- the import ------------------------------------------------------------------------------------------------

fn hash_file(path: &Path) -> io::Result<String> {
    sha256::file(path).map(|d| sha256::hex(&d))
}

fn hash_bytes(data: &[u8]) -> String {
    sha256::hex(&sha256::digest(data))
}

/// Whether a browser has `profile` open: its `lockfile`, or the one of the folder above; outside Windows also the
/// `SingletonLock` link of either, read as Chromium reads it (as thoron-import-profile does; the Python tool looked
/// for `lockfile` only, which Chromium makes on Windows only).
pub fn running(profile: &Path) -> bool {
    let up = profile.parent();
    if profile.join("lockfile").exists() || up.is_some_and(|up| up.join("lockfile").exists()) {
        return true;
    }
    !cfg!(windows) && (thoron_import_profile::running(profile) || up.is_some_and(thoron_import_profile::running))
}

/// The parts of `path` as Python compares them: without regard to case on Windows.
fn parts(path: &Path) -> Vec<String> {
    path.components()
        .map(|part| {
            let text = part.as_os_str().to_string_lossy();
            if cfg!(windows) {
                text.to_lowercase()
            } else {
                text.into_owned()
            }
        })
        .collect()
}

/// `dest == source or source in dest.parents or dest in source.parents`
pub fn overlap(a: &Path, b: &Path) -> bool {
    let (a, b) = (parts(a), parts(b));
    a.starts_with(&b) || b.starts_with(&a)
}

pub fn now() -> f64 {
    match SystemTime::now().duration_since(UNIX_EPOCH) {
        Ok(after) => after.as_secs_f64(),
        Err(before) => -before.duration().as_secs_f64(),
    }
}

/// `time.strftime('%Y%m%d-%H%M%S', time.gmtime(seconds))`.
pub fn utc_stamp(seconds: i64) -> String {
    let (year, month, day, hour, minute, second) = thoron_common::python::gmtime(seconds);
    format!("{year:04}{month:02}{day:02}-{hour:02}{minute:02}{second:02}")
}

fn refused(text: impl Into<String>) -> ImportError {
    ImportError::Refused(text.into())
}

fn failed(text: impl Into<String>) -> ImportError {
    ImportError::VerificationFailed(text.into())
}

/// Puts Thoron's own session files in a folder inside `target` named for this time, when there are any, and
/// writes each of `planned` as a new file (never over one that is there), synced to the disk. What was written
/// goes into `copied`; a refusal names the file that is already there. When it fails, what it wrote goes and
/// Thoron's own session comes back ([`undo_write`]).
pub fn write_session(
    target: &Path,
    own: &[PathBuf],
    planned: &[(String, Vec<u8>)],
    copied: &mut Vec<PathBuf>,
    source_word: &str,
) -> Result<Option<String>, ImportError> {
    let fail = |path: &Path, e: io::Error| {
        if e.kind() == io::ErrorKind::AlreadyExists {
            refused(format!(
                "{} already exists in the Thoron profile; nothing more was written",
                path.display()
            ))
        } else {
            refused(format!("writing the session failed ({e}); {source_word}"))
        }
    };
    fs::create_dir_all(target).map_err(|e| fail(target, e))?;
    if !target.is_dir() {
        return Err(fail(target, io::Error::from(io::ErrorKind::AlreadyExists)));
    }
    let mut aside_name = None;
    let mut write = || -> Result<(), ImportError> {
        if !own.is_empty() {
            let name = format!("Thoron before import {}", utc_stamp(now().floor() as i64));
            let aside = target.join(&name);
            fs::create_dir(&aside).map_err(|e| fail(&aside, e))?;
            aside_name = Some(name);
            for path in own {
                fs::rename(path, aside.join(path.file_name().unwrap_or_default())).map_err(|e| fail(path, e))?;
            }
        }
        for (name, data) in planned {
            let path = target.join(name);
            let mut file = OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&path)
                .map_err(|e| fail(&path, e))?;
            copied.push(path.clone());
            file.write_all(data)
                .and_then(|()| file.flush())
                .and_then(|()| file.sync_all())
                .map_err(|e| fail(&path, e))?;
        }
        Ok(())
    };
    match write() {
        Ok(()) => Ok(aside_name),
        Err(error) => Err(undo_write(target, aside_name.as_deref(), copied, error)),
    }
}

/// Puts the Thoron profile back after an import that did not hold (the Python tool left it as it was then): the
/// files written go, and Thoron's own session files come back from the folder they were put aside in, which goes
/// once it is empty. When they cannot all come back, `error` names that folder.
pub fn undo_write(target: &Path, aside: Option<&str>, copied: &[PathBuf], error: ImportError) -> ImportError {
    for path in copied {
        let _ = fs::remove_file(path);
    }
    let Some(name) = aside else { return error };
    let folder = target.join(name);
    let mut left = false;
    if let Ok(entries) = fs::read_dir(&folder) {
        for entry in entries.flatten() {
            let back = target.join(entry.file_name());
            // never over a file that is there now
            if back.exists() || fs::rename(entry.path(), &back).is_err() {
                left = true;
            }
        }
    }
    if left || fs::remove_dir(&folder).is_err() {
        let note = format!("; Thoron's own session is still in {}", folder.display());
        return match error {
            ImportError::Refused(text) => ImportError::Refused(text + &note),
            ImportError::VerificationFailed(text) => ImportError::VerificationFailed(text + &note),
            uncaught @ ImportError::Uncaught { .. } => uncaught,
        };
    }
    error
}

/// What the tests change about an import: when a source counts as quiet, and which session files a folder holds.
pub struct Hooks<'a> {
    pub quiet_seconds: f64,
    pub session_files: &'a dyn Fn(&Path, &str) -> Vec<PathBuf>,
}

impl Hooks<'_> {
    pub fn standard() -> Hooks<'static> {
        Hooks {
            quiet_seconds: QUIET_SECONDS,
            session_files: &session_files,
        }
    }
}

/// What an import did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Imported {
    pub files: Vec<String>,
    pub verified: bool,
    pub source_unchanged: bool,
    pub set_aside: Option<String>,
    pub unlinked_groups: u64,
    pub left_out: u64,
    pub counts: Counts,
    pub closed: usize,
    pub notes: Vec<String>,
}

/// Copy the session the source browser would restore (its newest `Session_` file with a complete state, and the
/// newest `Tabs_` one) into the Thoron profile `dest`. The source is only read and is hashed before and after;
/// each copy is checked by SHA-256. Thoron's own session files, if any, are kept in a folder inside `Sessions/`
/// when `set_aside` is true; otherwise their presence refuses the import.
pub fn import_sessions(source: &Path, dest: &Path, set_aside: bool) -> Result<Imported, ImportError> {
    import_sessions_with(source, dest, set_aside, &Hooks::standard())
}

pub fn import_sessions_with(
    source: &Path,
    dest: &Path,
    set_aside: bool,
    hooks: &Hooks,
) -> Result<Imported, ImportError> {
    let (source, dest) = (resolve(source), resolve(dest));
    if !source.is_dir() {
        return Err(refused(format!("{} is not a profile folder", source.display())));
    }
    if !dest.join("Preferences").is_file() {
        return Err(refused(format!(
            "{} is not a Thoron profile that has started: start Thoron once and close it, then import the tabs \
             (a new profile does not restore a session)",
            dest.display()
        )));
    }
    if overlap(&source, &dest) {
        return Err(refused("the source and destination folders overlap"));
    }
    if running(&source) {
        return Err(refused("the source browser is running; close it completely first"));
    }
    if running(&dest) {
        return Err(refused("Thoron is running; close it completely first"));
    }
    for folder in [source.join("Sessions"), dest.join("Sessions")] {
        if is_link(&folder) {
            return Err(refused(format!(
                "{} is a link or junction; refusing to follow it",
                folder.display()
            )));
        }
    }
    let files = |prefix| (hooks.session_files)(&source.join("Sessions"), prefix);
    let session = newest_of(files("Session"), read_session, |r| r.marker);
    let mut notes = session.notes;
    let (Some(session_path), Some(session_reading)) = (session.path, session.reading) else {
        let more = if notes.is_empty() {
            String::new()
        } else {
            format!(" ({})", notes.join("; "))
        };
        return Err(refused(format!("the source has no session to import{more}")));
    };
    let closed = newest_of(files("Tabs"), read_closed, |r| r.marker);
    notes.extend(closed.notes);
    let mut wanted = vec![(session_path, "Session")];
    if let Some(path) = closed.path {
        wanted.push((path, "Tabs"));
    }
    let paths: Vec<PathBuf> = wanted.iter().map(|(p, _)| p.clone()).collect();
    if let Some(fresh) = thoron_import_profile::recently_written(&paths, now(), hooks.quiet_seconds) {
        return Err(refused(format!(
            "the source's session was written a moment ago ({fresh}), so its browser may still be closing; wait \
             half a minute and import again"
        )));
    }
    let mut before = Vec::new();
    for (path, _) in &wanted {
        let digest = hash_file(path)
            .map_err(|e| refused(format!("{} cannot be read ({e}); nothing was changed", name_of(path))))?;
        before.push(digest);
    }
    // what is written (prepare_copy): the source's bytes without what Thoron would stop at and without the links
    // to the source's saved groups; it must read as the source does, with nothing left that a reader skips
    let (mut planned, mut unlinked, mut left_out) = (Vec::new(), 0, 0);
    for ((path, prefix), digest) in wanted.iter().zip(&before) {
        let prepared = read_bytes(path).and_then(|data| {
            let (new, done) = prepare_copy(&data, prefix)?;
            let same = if *prefix == "Session" {
                let (a, b) = (read_session(&data)?, read_session(&new)?);
                a.essence() == b.essence() && b.skipped.unknown == 0 && b.skipped.malformed == 0
            } else {
                let (a, b) = (read_closed(&data)?, read_closed(&new)?);
                a.essence() == b.essence() && b.skipped.unknown == 0 && b.skipped.malformed == 0
            };
            Ok((data, new, done, same))
        });
        let (data, new, done, same) = prepared.map_err(|e| refused(format!("{e}; nothing was changed")))?;
        if hash_bytes(&data) != *digest {
            return Err(failed(format!(
                "{} of the source changed while it was read; nothing was changed",
                name_of(path)
            )));
        }
        if !same {
            return Err(failed(format!(
                "{} would not read as the source does; nothing was changed",
                name_of(path)
            )));
        }
        planned.push((name_of(path), new));
        if *prefix == "Session" {
            unlinked += done.unlinked_groups;
        }
        left_out += done.left_out;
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
    let mut copied = Vec::new();
    let aside = write_session(&target, &own, &planned, &mut copied, "the source is unchanged")?;
    let bad: Vec<String> = copied
        .iter()
        .filter(|p| {
            let want = planned
                .iter()
                .find(|(name, _)| *name == name_of(p))
                .map(|(_, data)| hash_bytes(data));
            hash_file(p).ok() != want
        })
        .map(|p| name_of(p))
        .collect();
    // from here on a failure takes back what was written and brings Thoron's own session back
    let undo = |error| Err(undo_write(&target, aside.as_deref(), &copied, error));
    if !bad.is_empty() {
        return undo(failed(format!(
            "{} differ after writing and were removed; the source is unchanged",
            thoron_common::python::list(&bad)
        )));
    }
    let changed: Vec<String> = wanted
        .iter()
        .zip(&before)
        .filter(|((p, _), digest)| !p.is_file() || hash_file(p).ok().as_ref() != Some(*digest))
        .map(|((p, _), _)| name_of(p))
        .collect();
    if !changed.is_empty() {
        return undo(failed(format!(
            "{} of the source changed during the import; something else wrote to it",
            thoron_common::python::list(&changed)
        )));
    }
    if running(&source) || running(&dest) {
        return undo(refused(
            "a browser was started during the import; close both and import again",
        ));
    }
    Ok(Imported {
        files: wanted.iter().map(|(p, _)| name_of(p)).collect(),
        verified: true,
        source_unchanged: true,
        set_aside: aside,
        unlinked_groups: unlinked,
        left_out,
        counts: counts(&session_reading.windows),
        closed: closed.reading.map_or(0, |r| r.entries.len()),
        notes,
    })
}

/// Python's text mode: `\r\n` and a lone `\r` read as `\n`.
fn universal_newlines(text: &str) -> String {
    if !text.contains('\r') {
        return text.to_string();
    }
    text.replace("\r\n", "\n").replace('\r', "\n")
}

/// Make the next start of the browser restore its last session once, as after an update (`was.restarted` in
/// `Local State`, which the browser clears when it reads it). The file is replaced in one step.
pub fn restore_on_next_start(user_data: &Path) -> Result<(), ImportError> {
    restore_on_next_start_with(user_data, &mut |from, to| fs::rename(from, to))
}

/// The same, with `replace` putting the new file in place of the old one (the tests make it fail).
pub fn restore_on_next_start_with(
    user_data: &Path,
    replace: &mut dyn FnMut(&Path, &Path) -> io::Result<()>,
) -> Result<(), ImportError> {
    let state_file = user_data.join("Local State");
    let cannot = |why: String| refused(format!("Local State cannot be read ({why}); it was not changed"));
    let meta = fs::metadata(&state_file).map_err(|e| cannot(e.to_string()))?;
    if meta.len() > MOST_LOCAL_STATE_BYTES {
        return Err(refused("Local State is larger than it can be; it was not changed"));
    }
    let raw = fs::read(&state_file).map_err(|e| cannot(e.to_string()))?;
    let text = std::str::from_utf8(&raw).map_err(|e| cannot(thoron_common::python::utf8_error(&raw, e)))?;
    let mut state = pyjson::loads(&universal_newlines(text)).map_err(|e| cannot(e.to_string()))?;
    if !state.is_map() {
        return Err(refused("Local State is not what a browser writes; it was not changed"));
    }
    if !state.get("was").is_some_and(Value::is_map) {
        state.set("was", Value::Map(Default::default()));
    }
    if let Some(was) = state.get_mut("was") {
        was.set("restarted", Value::Bool(true));
    }
    let text = pyjson::dumps_bytes(
        &state,
        pyjson::Style::default().separators(",", ":").ensure_ascii(false),
    );
    let tmp = state_file.with_file_name("Local State.thoron-import");
    let written = (|| {
        let unwritable = |why: String| refused(format!("Local State could not be written ({why}); it was not changed"));
        // text that holds a lone surrogate is no UTF-8: Python's write_text raised UnicodeEncodeError, which its
        // `except OSError` let through (Local State unchanged, the temporary file taken away)
        let text = std::str::from_utf8(&text).map_err(|_| {
            let points: Vec<u32> = pyjson::Text::from_wtf8(text.clone()).code_points().collect();
            ImportError::Uncaught {
                kind: "UnicodeEncodeError".into(),
                text: thoron_common::python::utf8_encode_error(&points).unwrap_or_default(),
            }
        })?;
        // on the disk before it takes the real one's place, so a power cut leaves the old file or the whole new one
        File::create(&tmp)
            .and_then(|mut file| {
                file.write_all(text.as_bytes())?;
                file.sync_all()
            })
            .map_err(|e| unwritable(e.to_string()))?;
        let back = fs::read(&tmp).map_err(|e| unwritable(e.to_string()))?;
        let back = std::str::from_utf8(&back)
            .ok()
            .and_then(|text| pyjson::loads(&universal_newlines(text)).ok());
        if back.as_ref() != Some(&state) {
            return Err(refused("Local State did not read back as written; it was not changed"));
        }
        replace(&tmp, &state_file).map_err(|e| unwritable(e.to_string()))
    })();
    let _ = fs::remove_file(&tmp);
    written
}

// --- writing (for tests, the fuzzer and golden files) ----------------------------------------------------------

/// Writes base::Pickle contents the way the browser does (each field padded to 4 bytes).
#[derive(Debug, Clone, Default)]
pub struct PickleWriter {
    body: Vec<u8>,
}

impl PickleWriter {
    pub fn new() -> PickleWriter {
        PickleWriter::default()
    }

    fn add(&mut self, raw: &[u8]) -> &mut PickleWriter {
        self.body.extend_from_slice(raw);
        self.body.resize(self.body.len() + (4 - raw.len() % 4) % 4, 0);
        self
    }

    pub fn int(&mut self, v: i32) -> &mut PickleWriter {
        self.add(&v.to_le_bytes())
    }

    pub fn u32(&mut self, v: u32) -> &mut PickleWriter {
        self.add(&v.to_le_bytes())
    }

    pub fn i64(&mut self, v: i64) -> &mut PickleWriter {
        self.add(&v.to_le_bytes())
    }

    pub fn u64(&mut self, v: u64) -> &mut PickleWriter {
        self.add(&v.to_le_bytes())
    }

    pub fn double(&mut self, v: f64) -> &mut PickleWriter {
        self.add(&v.to_le_bytes())
    }

    /// Pickle::WriteBool writes an int.
    pub fn bool(&mut self, v: bool) -> &mut PickleWriter {
        self.int(i32::from(v))
    }

    pub fn bytes(&mut self, v: &[u8]) -> &mut PickleWriter {
        let mut raw = (v.len() as i32).to_le_bytes().to_vec();
        raw.extend_from_slice(v);
        self.add(&raw)
    }

    pub fn string(&mut self, v: &str) -> &mut PickleWriter {
        self.bytes(v.as_bytes())
    }

    pub fn string16(&mut self, v: &str) -> &mut PickleWriter {
        let raw: Vec<u8> = v.encode_utf16().flat_map(u16::to_le_bytes).collect();
        self.string16_raw(&raw)
    }

    pub fn string16_raw(&mut self, raw: &[u8]) -> &mut PickleWriter {
        let mut all = ((raw.len() / 2) as i32).to_le_bytes().to_vec();
        all.extend_from_slice(raw);
        self.add(&all)
    }

    /// Bytes as they are (the rest of a pickle that was read, already padded).
    pub fn raw(&mut self, v: &[u8]) -> &mut PickleWriter {
        self.body.extend_from_slice(v);
        self
    }

    /// A tab group's token, as 32 hex digits.
    pub fn token(&mut self, v: &str) -> &mut PickleWriter {
        let high = u64::from_str_radix(v.get(..16).unwrap_or(""), 16).unwrap_or(0);
        let low = u64::from_str_radix(v.get(16..).unwrap_or(""), 16).unwrap_or(0);
        self.u64(high).u64(low)
    }

    pub fn done(&self) -> Vec<u8> {
        let mut out = (self.body.len() as u32).to_le_bytes().to_vec();
        out.extend_from_slice(&self.body);
        out
    }
}

/// The contents of an UpdateTabNavigation command, every field as SerializedNavigationEntry writes it.
pub fn navigation_pickle(tab_id: i32, index: i32, url: &str, title: &str, timestamp: i64) -> Vec<u8> {
    let mut w = PickleWriter::new();
    w.int(tab_id)
        .int(index)
        .string(url)
        .string16(title)
        .string("")
        .int(0)
        .int(0)
        .string("");
    w.int(0)
        .string("")
        .bool(false)
        .i64(timestamp)
        .string16("")
        .int(200)
        .int(0)
        .int(0)
        .i64(-1)
        .i64(-1)
        .i64(-1);
    w.int(0).done()
}

/// One command: its size, its id and its contents (at most 65534 bytes, as the browser writes them).
pub fn command(cid: u8, contents: &[u8]) -> Vec<u8> {
    assert!(contents.len() <= 0xFFFE, "a command holds at most 65534 bytes");
    let mut out = ((contents.len() + 1) as u16).to_le_bytes().to_vec();
    out.push(cid);
    out.extend_from_slice(contents);
    out
}

/// An SNSS file of the given commands (each already made by `command`), with the marker after them.
pub fn snss(commands: &[Vec<u8>], marker: bool, version: i32) -> Vec<u8> {
    let mut out = SIGNATURE.to_vec();
    out.extend_from_slice(&version.to_le_bytes());
    for c in commands {
        out.extend_from_slice(c);
    }
    if marker {
        out.extend(command(MARKER, b""));
    }
    out
}

// --- changing a file command by command ------------------------------------------------------------------------

/// Every command of a file, the marker included, in its place; and the bytes after the last whole one.
pub fn raw_commands(data: &[u8]) -> Result<(Vec<RawCommand>, Vec<u8>), SessionError> {
    check_header(data, &Limits::DEFAULT)?;
    let (mut out, mut pos) = (Vec::new(), 8);
    while data.len() - pos >= 2 {
        let size = data[pos] as usize | (data[pos + 1] as usize) << 8;
        if size < 1 || size > data.len() - pos - 2 {
            break;
        }
        if out.len() > MOST_COMMANDS {
            return error(format!(
                "more than {MOST_COMMANDS} commands; not a session this reader accepts"
            ));
        }
        out.push((data[pos + 2], data[pos + 3..pos + 2 + size].to_vec()));
        pos += 2 + size;
    }
    Ok((out, data[pos..].to_vec()))
}

/// The file with each command's contents replaced by `change(id, contents)`; every other byte as it was.
pub fn rewrite(data: &[u8], change: &mut dyn FnMut(u8, Vec<u8>) -> Vec<u8>) -> Result<Vec<u8>, SessionError> {
    let (commands, tail) = raw_commands(data)?;
    let mut out = data[..8].to_vec();
    for (cid, payload) in commands {
        out.extend(command(cid, &change(cid, payload)));
    }
    out.extend(tail);
    Ok(out)
}

/// S_GROUP_METADATA2 without its saved-group link: (contents, token), or None when it has no link.
fn unsaved_metadata(payload: &[u8]) -> Option<(Vec<u8>, (u64, u64))> {
    let mut p = Pickle::new(payload);
    let token = p.token_pair()?;
    let title = p.string16_raw()?;
    let colour = p.u32()?;
    let collapsed = p.bool()?;
    if p.bool() != Some(true) || p.string().is_none() {
        return None;
    }
    let mut w = PickleWriter::new();
    w.u64(token.0)
        .u64(token.1)
        .string16_raw(title)
        .u32(colour)
        .bool(collapsed)
        .bool(false);
    Some((w.raw(p.rest()).done(), token))
}

/// T_GROUP_DATA (a closed tab's group) without its saved-group link.
fn unsaved_closed_group_data(payload: &[u8]) -> Option<(Vec<u8>, (u64, u64))> {
    let mut p = Pickle::new(payload);
    let token = p.token_pair()?;
    let title = p.string16_raw()?;
    let colour = p.u32()?;
    if p.bool() != Some(true) || p.string().is_none_or(|s| s.is_empty()) {
        return None;
    }
    let collapsed = p.bool();
    let mut w = PickleWriter::new();
    w.u64(token.0).u64(token.1).string16_raw(title).u32(colour).bool(false);
    if let Some(collapsed) = collapsed {
        w.bool(collapsed);
    }
    Some((w.raw(p.rest()).done(), token))
}

/// T_CREATE_GROUP (a closed group) without its saved-group link.
fn unsaved_closed_group(payload: &[u8]) -> Option<(Vec<u8>, (u64, u64))> {
    let mut p = Pickle::new(payload);
    let token = p.token_pair()?;
    let ids = (p.int(), p.int(), p.int());
    let (Some(a), Some(b), Some(c)) = ids else { return None };
    let title = p.string16_raw()?;
    let colour = p.u32()?;
    if p.bool() != Some(true) || p.string().is_none_or(|s| s.is_empty()) {
        return None;
    }
    let timestamp = p.i64()?;
    let mut w = PickleWriter::new();
    w.u64(token.0).u64(token.1).int(a).int(b).int(c).string16_raw(title);
    w.u32(colour).bool(false).i64(timestamp).raw(p.rest());
    Some((w.done(), token))
}

/// The file with every tab group's link to the source profile's saved groups taken out, and how many groups had
/// one. Thoron, finding a restored group linked to a saved group its own profile does not know, takes it for a
/// group deleted elsewhere and closes it with its tabs (TabGroupSyncService::ConnectLocalTabGroup); an unlinked
/// group is restored and saved as Thoron's own. Nothing else changes.
pub fn unlink_saved_groups(data: &[u8], prefix: &str) -> Result<(Vec<u8>, usize), SessionError> {
    let mut tokens = HashSet::new();
    let mut change = |cid: u8, payload: Vec<u8>| {
        let changed = match (prefix == "Session", cid) {
            (true, S_GROUP_METADATA2) => unsaved_metadata(&payload),
            (false, T_GROUP_DATA) => unsaved_closed_group_data(&payload),
            (false, T_CREATE_GROUP) => unsaved_closed_group(&payload),
            _ => None,
        };
        match changed {
            Some((new, token)) => {
                tokens.insert(token);
                new
            }
            None => payload,
        }
    };
    let out = rewrite(data, &mut change)?;
    Ok((out, tokens.len()))
}

/// What the import did to a file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Prepared {
    pub unlinked_groups: u64,
    pub left_out: u64,
}

/// What the import writes for a session file (`prefix` "Session" or "Tabs"): its bytes without the commands this
/// reader skips as unknown or malformed, and with the groups' saved-group links taken out (`unlink_saved_groups`).
/// Thoron's own replay stops at the first command it cannot use and loses everything after it, so another
/// vendor's commands or a damaged one must not reach it. Every other command stays byte for byte and in order;
/// the copy reads as the source does.
pub fn prepare_copy(data: &[u8], prefix: &str) -> Result<(Vec<u8>, Prepared), SessionError> {
    let mut budget = Budget::new(&Limits::DEFAULT);
    if prefix == "Session" {
        replay_session(data, &mut budget)?;
    } else {
        replay_closed(data, &mut budget)?;
    }
    let left_out: HashSet<i64> = budget.dropped.iter().copied().collect();
    let (commands, tail) = raw_commands(data)?;
    let mut kept = data[..8].to_vec();
    let mut index = 0i64;
    for (cid, payload) in commands {
        if cid != MARKER {
            index += 1;
            if left_out.contains(&(index - 1)) {
                continue;
            }
        }
        kept.extend(command(cid, &payload));
    }
    kept.extend(tail);
    let (cleaned, groups) = unlink_saved_groups(&kept, prefix)?;
    Ok((
        cleaned,
        Prepared {
            unlinked_groups: groups as u64,
            left_out: left_out.len() as u64,
        },
    ))
}

// --- command line ----------------------------------------------------------------------------------------------

/// The help's description: the Python tool's docstring, its command lines as this program has them.
pub const DESCRIPTION: &str = "\
Open windows, tabs and tab groups of a Chromium-family profile, read from its session files (ROADMAP P3.15).

A profile keeps them in `Sessions/`: `Session_<time>` holds the windows that come back on the next start and
`Tabs_<time>` the recently closed tabs, windows and groups. Both are Chromium's SNSS format: a header (`SNSS`,
version 3), then commands, each a 16-bit size, an 8-bit id and its contents (a fixed structure or a
base::Pickle); the browser replays the commands to rebuild its windows. This module replays them the same way
(components/sessions/core: session_service_commands.cc, tab_restore_service_impl.cc) and trusts no byte of
them: every read is bounds-checked, the file size, the counts and the work are capped, a command it does not know
or cannot read is skipped and counted, and bad input raises `SessionError`, never another exception or a hang.

What a reading gives: the windows in order (type, show state, bounds, the selected tab), each window's tabs in
order (pinned, group, the current navigation, and every navigation with its URL, title and index), the groups
(title, colour, collapsed) and the recently closed entries. Encrypted session files (`Sessions_Encrypted/`,
version 5) are not read; the browser writes a clear copy in `Sessions/` beside them.

    thoron-sessions read --profile \"<User Data>\\Default\"     (or --file <a Session_ or Tabs_ file>)
        prints the reading as JSON; it only reads (titles and addresses are the person's own: keep them on the PC)
    thoron-sessions import --from \"<User Data>\\Default\" --to \"<Thoron User Data>\\Default\"
        [--set-aside] [--restore-on-next-start]
        copies the session the source browser would restore (its newest `Session_` and `Tabs_` files) into a
        Thoron profile, never moving anything; the source is hashed before and after, and each file written is
        checked by SHA-256 against what was meant to be written. The copy is the source byte for byte except in
        two ways, and it must read exactly as the source does: (1) commands this reader cannot use (another
        vendor's own, or damaged ones) are left out, because the browser stops reading a session at the first
        such command and loses the rest; (2) each tab group's link to the source profile's saved groups is taken
        out, because Thoron would take a group linked to a saved group it does not know for one deleted elsewhere
        and close it with its tabs; unlinked, Thoron restores it and saves it as its own. Refused while either
        browser runs, for a Thoron profile that has never started, and when the Thoron profile has a session of
        its own (`--set-aside` keeps that one in a folder inside `Sessions/`). `--restore-on-next-start` makes
        the next start of Thoron open the imported windows once, the way it does after an update (`was.restarted`
        in `Local State`), without changing the start-up setting.
";

/// The command line as the Python tool's argparse read it: `read` (a profile or one file) and `import`.
pub fn parser() -> Parser {
    let read = Parser::new(
        "thoron-sessions read",
        "",
        vec![
            Opt::value("--profile").help("a profile folder, such as <User Data>\\Default"),
            Opt::value("--file").help("one Session_ or Tabs_ file"),
        ],
    )
    .exclusive(&["--profile", "--file"], true);
    let import = Parser::new(
        "thoron-sessions import",
        "",
        vec![
            Opt::value("--from")
                .dest("source")
                .required()
                .help("the source profile folder"),
            Opt::value("--to")
                .dest("dest")
                .required()
                .help("the Thoron profile folder"),
            Opt::flag("--set-aside").help("keep Thoron's own session in a folder inside Sessions"),
            Opt::flag("--restore-on-next-start").help("the next start of Thoron opens the imported windows once"),
        ],
    );
    Parser::new("thoron-sessions", DESCRIPTION, Vec::new()).commands(
        Some("command"),
        true,
        vec![
            Command {
                name: "read",
                help: Some("print what a profile's session files hold, as JSON"),
                parser: read,
            },
            Command {
                name: "import",
                help: Some("copy a profile's session into a Thoron profile"),
                parser: import,
            },
        ],
    )
}

/// `type=Path`: the text as `str(Path(text))` gives it (an empty one is the current folder).
fn path_arg(a: &Namespace, key: &str) -> PathBuf {
    PathBuf::from(thoron_common::paths::path_str(a.get(key).unwrap_or_default()))
}

/// The program: `read` or `import`, as `thoron-sessions` runs it. Its exit status: 0 done, 1 an import refused or
/// not verified, 2 a file that is no session or arguments it does not take.
pub fn main_with(args: &[String], hooks: &Hooks, out: &mut dyn Write, err: &mut dyn Write) -> i32 {
    main_for(args, hooks, out, err, thoron_common::pyargs::terminal_columns())
}

/// [`main_with`], its help and errors wrapped for a terminal `columns` wide.
pub fn main_for(args: &[String], hooks: &Hooks, out: &mut dyn Write, err: &mut dyn Write, columns: i64) -> i32 {
    let a = match parser().parse_for(args, columns) {
        Ok(a) => a,
        Err(stop) => return stop.write(out, err),
    };
    if a.get("command") == Some("read") {
        let reading = if a.get("--profile").is_some() {
            Ok(read_profile(&path_arg(&a, "--profile")))
        } else {
            let file = path_arg(&a, "--file");
            read_bytes(&file).and_then(|data| {
                if name_of(&file).starts_with("Tabs") {
                    read_closed(&data).map(|r| r.to_value())
                } else {
                    read_session(&data).map(|r| r.to_value())
                }
            })
        };
        return match reading {
            Ok(reading) => {
                let _ = out.write_all(&pyjson::dumps_bytes(
                    &reading,
                    pyjson::Style::default().indent(2).ensure_ascii(false),
                ));
                let _ = writeln!(out);
                0
            }
            Err(e) => {
                let _ = writeln!(err, "sessions: {e}");
                2
            }
        };
    }
    let (source, dest) = (path_arg(&a, "source"), path_arg(&a, "dest"));
    let restore = a.flag("--restore-on-next-start");
    let done = import_sessions_with(&source, &dest, a.flag("--set-aside"), hooks).and_then(|done| {
        if restore {
            let profile = resolve(&dest);
            restore_on_next_start(profile.parent().unwrap_or(&profile))?;
        }
        Ok(done)
    });
    let done = match done {
        Ok(done) => done,
        // what the Python tool did not catch ended it with a traceback, said here in its last line
        Err(e @ ImportError::Uncaught { .. }) => {
            let _ = writeln!(err, "{}", e.traceback_line());
            return 1;
        }
        Err(e) => {
            let _ = writeln!(out, "sessions: {e}");
            return 1;
        }
    };
    let c = done.counts;
    let _ = writeln!(
        out,
        "tabs: copied {}, every file verified; {} window(s), {} tab(s), {} group(s), {} pinned, {} recently \
         closed",
        done.files.join(" and "),
        c.windows,
        c.tabs,
        c.groups,
        c.pinned,
        done.closed
    );
    if done.unlinked_groups > 0 {
        let _ = writeln!(
            out,
            "  {} group(s) come over as Thoron's own: their link to the other browser's saved groups is left \
             out, or Thoron would close them",
            done.unlinked_groups
        );
    }
    if done.left_out > 0 {
        let _ = writeln!(
            out,
            "  {} command(s) Thoron cannot use (another browser's own, or damaged) are left out, or Thoron \
             would stop reading the session there",
            done.left_out
        );
    }
    if let Some(aside) = &done.set_aside {
        let _ = writeln!(out, "  Thoron's own session is kept in Sessions\\{aside}");
    }
    for note in &done.notes {
        let _ = writeln!(out, "  passed over: {note}");
    }
    if restore {
        let _ = writeln!(out, "  the next start of Thoron opens them");
    }
    0
}

#[cfg(test)]
mod tests;
