// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! Move a Thoron install made before the program file rename (thorium.exe -> thoron.exe) over (ROADMAP P2.20).
//!
//! Run it once, after installing a build that has `thoron.exe`, with Thoron closed. It:
//! - retargets shortcuts (desktop, Start menu, taskbar pins) from `<Thoron>\Application\thorium.exe` to
//!   `thoron.exe`, keeping their arguments (for example a profile);
//! - rewrites per-user registry values that still name the old file (ProgIDs, Open-with, uninstall entry);
//! - gives the `App Paths\thorium.exe` entry back to Thorium, which an earlier Thoron install took over
//!   (or removes it when Thorium is not installed);
//! - moves the leftover Thorium-named files out of Thoron's folder (`thorium.exe`, `thor_ver`, icons).
//!
//! It never reads or changes `User Data`, Thorium's folder, or any Thorium registry entry other than
//! restoring `App Paths\thorium.exe` to Thorium's own path. Every changed value, shortcut and file is
//! saved first in a new backup folder, and `restore` puts everything back.
//!
//! `thoron-exe-rename` is the Python tool as a Rust program: the same command line (argparse's usage, help and
//! errors), plan, words, undo record (`plan.json`, byte for byte) and exit codes. The registry is read and written
//! through Windows' own functions as Python's `winreg` does it; shortcuts through the shell's own COM objects
//! (IShellLinkW, IPersistFile), which WScript.Shell used under the Python tool's PowerShell, with the same fields,
//! limits and bytes; the running programs through WMI's Win32_Process and the desktop through
//! SHGetKnownFolderPath, as PowerShell read them. No PowerShell is started. Where it differs, it is on purpose:
//! - a backup folder given as a relative path is written in `plan.json` in full, so `restore` finds the moved
//!   files from any folder, and a record that names them relatively (the Python tool's) is read against the
//!   backup folder `restore` is given (the Python tool looked in the current folder);
//! - a shortcut whose name or fields have letters outside the system's ANSI code page is read and written as it
//!   is (WScript.Shell read such a shortcut as empty and wrote such letters as `?`);
//! - a file such as `x.lnk2` (which Windows' `*.lnk` filter matched by its short 8.3 name) is no shortcut, where
//!   WScript.Shell refused it and the whole run failed; a desktop folder Windows does not know is passed over
//!   (PowerShell failed on its empty path);
//! - the repository a backup must stay out of is Thoron's own (found above the program or the current folder);
//! - an error the Python tool did not catch (a missing or broken undo record, the registry refusing a change) is
//!   `thoron-exe-rename: <words>` on stderr with exit status 1 instead of a traceback, and the words of an error
//!   the operating system reports are Rust's (a shortcut or the process list that cannot be read: Windows' words
//!   where they were `PowerShell failed: ...`).

pub mod links;
pub mod paths;
#[cfg(windows)]
pub mod shell_link;
#[cfg(windows)]
pub mod windows;

use std::fmt;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use paths::{inside, norm};
use thoron_adopt_portable::text::{decode_text, encode_text};
use thoron_common::pyjson::{self, Style, Text, Value};

pub const OLD_EXE: &str = "thorium.exe";
pub const NEW_EXE: &str = "thoron.exe";
pub const TOP_LEFTOVERS: [&str; 2] = [OLD_EXE, "thor_ver"];
pub const VERSION_LEFTOVERS: [&str; 4] = ["thorium.ico", "thorium.svg", "thorium_shell.ico", "thorium_shell.exe"];
pub const APP_PATHS: &str = r"Software\Microsoft\Windows\CurrentVersion\App Paths";
pub const LEGACY_APP_PATHS_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\App Paths\thorium.exe";
pub const SCAN_ROOTS: [&str; 4] = [
    r"Software\Classes",
    r"Software\Clients",
    r"Software\Microsoft\Windows\CurrentVersion\Uninstall",
    APP_PATHS,
];
/// REG_SZ, REG_EXPAND_SZ
pub const STRING_KINDS: [u32; 2] = [1, 2];
pub const CLOUD_NAMES: [&str; 6] = [
    "google drive",
    "my drive",
    "onedrive",
    "dropbox",
    "icloud drive",
    "iclouddrive",
];
pub const PLAN_FILE: &str = "plan.json";

/// Why the program stopped: a refusal before anything changed (the Python tool's MigrationRefused), or a failure
/// on the way (an error the Python tool did not catch).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Failure {
    Refused(String),
    Failed(String),
}

impl fmt::Display for Failure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Failure::Refused(text) | Failure::Failed(text) => f.write_str(text),
        }
    }
}

impl From<io::Error> for Failure {
    fn from(error: io::Error) -> Failure {
        Failure::Failed(error.to_string())
    }
}

fn refused(text: impl Into<String>) -> Failure {
    Failure::Refused(text.into())
}

fn failed(text: impl Into<String>) -> Failure {
    Failure::Failed(text.into())
}

/// A registry value as Python's `winreg` gives it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RegValue {
    /// an empty binary value (`None`)
    None,
    /// REG_DWORD, REG_QWORD
    Int(u64),
    /// REG_SZ, REG_EXPAND_SZ, in UTF-16 as the registry holds it
    Str(Vec<u16>),
    /// REG_MULTI_SZ
    Multi(Vec<Vec<u16>>),
    /// anything else
    Bytes(Vec<u8>),
}

/// Text in UTF-16, as the registry holds it.
pub fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().collect()
}

/// UTF-16 as text, a lone surrogate as U+FFFD.
pub fn narrow(units: &[u16]) -> String {
    String::from_utf16_lossy(units)
}

impl RegValue {
    pub fn text(text: &str) -> RegValue {
        RegValue::Str(wide(text))
    }
}

/// The values of one key: name, value, kind.
pub type Values = Vec<(String, RegValue, u32)>;

/// One value found under the roots that are read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    pub key: String,
    pub name: String,
    pub value: RegValue,
    pub kind: u32,
}

/// A shortcut as it is read.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Link {
    pub path: String,
    pub target: String,
    pub arguments: String,
    pub working_dir: String,
    pub icon: String,
}

/// What the program reads and changes: the per-user registry, the shortcuts and the running programs (Windows'
/// own in the program, an in-memory one in the tests).
pub trait Backend {
    fn processes(&mut self) -> Result<Vec<String>, Failure>;
    fn read_values(&mut self, roots: &[&str]) -> Result<Vec<Row>, Failure>;
    fn read_key(&mut self, key: &str) -> Result<Option<Values>, Failure>;
    fn set_value(&mut self, key: &str, name: &str, value: &RegValue, kind: u32) -> Result<(), Failure>;
    fn write_key(&mut self, key: &str, values: &Values) -> Result<(), Failure>;
    fn delete_key(&mut self, key: &str) -> Result<(), Failure>;
    fn shortcuts(&mut self, dirs: &[String]) -> Result<Vec<Link>, Failure>;
    fn set_shortcut(&mut self, path: &str, target: &str, working_dir: &str, icon: &str) -> Result<(), Failure>;
}

/// A shortcut's target, working folder and icon.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinkState {
    pub target: String,
    pub working_dir: String,
    pub icon: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Retarget {
    pub path: String,
    pub old: LinkState,
    pub new: LinkState,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ValueChange {
    pub key: String,
    pub name: String,
    pub kind: u32,
    pub old: Vec<u16>,
    pub new: Vec<u16>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Keep,
    Restore,
    Delete,
}

impl Action {
    pub fn as_str(self) -> &'static str {
        match self {
            Action::Keep => "keep",
            Action::Restore => "restore",
            Action::Delete => "delete",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppPaths {
    pub action: Action,
    pub old: Option<Values>,
    pub new: Option<Values>,
}

/// What would change.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Plan {
    pub app_dir: String,
    pub shortcuts: Vec<Retarget>,
    pub values: Vec<ValueChange>,
    pub app_paths: AppPaths,
    pub files: Vec<String>,
}

/// A leftover file and where it went in the backup.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Moved {
    pub from: String,
    pub to: String,
}

fn text(path: &Path) -> String {
    path.display().to_string()
}

fn name_of(path: &Path) -> String {
    path.file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// A path's parent as pathlib gives it: a root is its own parent.
fn parent(path: &Path) -> &Path {
    path.parent().unwrap_or(path)
}

/// Paths in the order Python sorts them (without regard to case on Windows).
fn sort_paths(paths: &mut [PathBuf]) {
    paths.sort_by_cached_key(|path| {
        let name = text(path);
        if cfg!(windows) {
            name.to_lowercase()
        } else {
            name
        }
    });
}

/// The simple lowercase of a character, as Python's `re` compares with IGNORECASE, with the letters `re` takes
/// as the same beyond that (its `_equivalences`: long s and s, dotless i and i, the Greek symbol forms).
fn fold(c: u32) -> u32 {
    let lower = char::from_u32(c)
        .and_then(|ch| ch.to_lowercase().next())
        .map_or(c, u32::from);
    const SAME: [&[u32]; 16] = [
        &[0x69, 0x131],
        &[0x73, 0x17f],
        &[0xb5, 0x3bc],
        &[0x345, 0x3b9, 0x1fbe],
        &[0x390, 0x1fd3],
        &[0x3b0, 0x1fe3],
        &[0x3b2, 0x3d0],
        &[0x3b5, 0x3f5],
        &[0x3b8, 0x3d1],
        &[0x3ba, 0x3f0],
        &[0x3c0, 0x3d6],
        &[0x3c1, 0x3f1],
        &[0x3c2, 0x3c3],
        &[0x3c6, 0x3d5],
        &[0x1e61, 0x1e9b],
        &[0xfb05, 0xfb06],
    ];
    SAME.iter().find(|set| set.contains(&lower)).map_or(lower, |set| set[0])
}

/// The code points of UTF-16 text, a lone surrogate as itself.
fn code_points(units: &[u16]) -> Vec<u32> {
    char::decode_utf16(units.iter().copied())
        .map(|unit| unit.map_or_else(|lone| u32::from(lone.unpaired_surrogate()), u32::from))
        .collect()
}

fn to_units(points: &[u32]) -> Vec<u16> {
    let mut out = Vec::with_capacity(points.len());
    let mut buffer = [0u16; 2];
    for &point in points {
        match char::from_u32(point) {
            Some(c) => out.extend_from_slice(c.encode_utf16(&mut buffer)),
            None => out.push(point as u16),
        }
    }
    out
}

/// `re.sub(re.escape(old), lambda _: new, text, flags=re.IGNORECASE)`.
fn replace_path(text: &[u16], old: &str, new: &str) -> Vec<u16> {
    let text = code_points(text);
    let old: Vec<u32> = old.chars().map(|c| fold(u32::from(c))).collect();
    let new: Vec<u32> = new.chars().map(u32::from).collect();
    let mut out = Vec::with_capacity(text.len());
    let mut i = 0;
    while i < text.len() {
        let matches = !old.is_empty()
            && i + old.len() <= text.len()
            && text[i..i + old.len()].iter().zip(&old).all(|(a, b)| fold(*a) == *b);
        if matches {
            out.extend_from_slice(&new);
            i += old.len();
        } else {
            out.push(text[i]);
            i += 1;
        }
    }
    to_units(&out)
}

/// What would change, without changing anything.
pub fn plan(
    app_dir: &Path,
    thorium_app_dir: &Path,
    backend: &mut dyn Backend,
    shortcut_dirs: &[String],
) -> Result<Plan, Failure> {
    if name_of(app_dir).to_lowercase() != "application" || name_of(parent(app_dir)).to_lowercase() != "thoron" {
        return Err(refused(format!(
            "{} is not a Thoron program folder (...\\Thoron\\Application)",
            app_dir.display()
        )));
    }
    if inside(&text(app_dir), &text(parent(thorium_app_dir))) || inside(&text(thorium_app_dir), &text(parent(app_dir)))
    {
        return Err(refused("the Thoron and Thorium folders overlap"));
    }
    let (old, new) = (app_dir.join(OLD_EXE), app_dir.join(NEW_EXE));
    let (old_text, new_text) = (text(&old), text(&new));
    if !new.is_file() {
        return Err(refused(format!(
            "{new_text} is missing: install the build with {NEW_EXE} first"
        )));
    }
    let mut running: Vec<String> = backend
        .processes()?
        .into_iter()
        .filter(|path| !path.is_empty() && inside(path, &text(app_dir)))
        .collect();
    if !running.is_empty() {
        running.sort();
        running.dedup();
        return Err(refused(format!(
            "Thoron is running; close it completely first: {}",
            running.join(", ")
        )));
    }

    let mut shortcuts = Vec::new();
    for link in backend.shortcuts(shortcut_dirs)? {
        if norm(&link.target) != norm(&old_text) {
            continue;
        }
        let icon = link.icon;
        let (icon_path, index) = icon.rsplit_once(',').unwrap_or((&icon, ""));
        let new_icon = if !icon_path.is_empty() && norm(icon_path) == norm(&old_text) {
            if index.is_empty() {
                new_text.clone()
            } else {
                format!("{new_text},{index}")
            }
        } else {
            icon.clone()
        };
        shortcuts.push(Retarget {
            path: link.path,
            old: LinkState {
                target: link.target,
                working_dir: link.working_dir.clone(),
                icon: icon.clone(),
            },
            new: LinkState {
                target: new_text.clone(),
                working_dir: link.working_dir,
                icon: new_icon,
            },
        });
    }

    let mut values = Vec::new();
    let old_lower = old_text.to_lowercase();
    for row in backend.read_values(&SCAN_ROOTS)? {
        if inside(&row.key, LEGACY_APP_PATHS_KEY) || !STRING_KINDS.contains(&row.kind) {
            continue;
        }
        let RegValue::Str(units) = &row.value else { continue };
        if narrow(units).to_lowercase().contains(&old_lower) {
            values.push(ValueChange {
                new: replace_path(units, &old_text, &new_text),
                old: units.clone(),
                key: row.key,
                name: row.name,
                kind: row.kind,
            });
        }
    }

    let current = backend.read_key(LEGACY_APP_PATHS_KEY)?;
    let mut app_paths = AppPaths {
        action: Action::Keep,
        old: current.clone(),
        new: current.clone(),
    };
    let default = current
        .as_ref()
        .and_then(|values| values.iter().find(|(name, ..)| name.is_empty()))
        .map(|(_, value, _)| value);
    if let Some(RegValue::Str(units)) = default {
        if norm(&narrow(units)) == norm(&old_text) {
            let thorium_exe = thorium_app_dir.join(OLD_EXE);
            app_paths = if thorium_exe.is_file() {
                AppPaths {
                    action: Action::Restore,
                    old: current,
                    new: Some(vec![
                        (String::new(), RegValue::text(&text(&thorium_exe)), 1),
                        ("Path".into(), RegValue::text(&text(thorium_app_dir)), 1),
                    ]),
                }
            } else {
                AppPaths {
                    action: Action::Delete,
                    old: current,
                    new: None,
                }
            };
        }
    }

    let mut files: Vec<String> = TOP_LEFTOVERS
        .iter()
        .map(|name| app_dir.join(name))
        .filter(|path| path.is_file())
        .map(|path| text(&path))
        .collect();
    let mut version_dirs = Vec::new();
    for entry in fs::read_dir(app_dir)? {
        let path = entry?.path();
        if path.is_dir() {
            version_dirs.push(path);
        }
    }
    sort_paths(&mut version_dirs);
    for version_dir in version_dirs {
        for name in VERSION_LEFTOVERS {
            if version_dir.join(name).is_file() {
                files.push(text(&version_dir.join(name)));
            }
        }
    }
    Ok(Plan {
        app_dir: text(app_dir),
        shortcuts,
        values,
        app_paths,
        files,
    })
}

/// The git repository a backup must stay out of: Thoron's own, the one this program comes from (the Python tool
/// refused the repository it was in). It is found above the program (run from its build folder) or above the
/// current folder, and it is Thoron's when it holds this program's source; another repository that merely holds
/// the current folder is not refused, as it was not by the Python tool.
pub fn repositories() -> Vec<PathBuf> {
    let starts = [
        std::env::current_exe()
            .ok()
            .and_then(|exe| exe.parent().map(Path::to_path_buf)),
        std::env::current_dir().ok(),
    ];
    let mut found: Vec<PathBuf> = Vec::new();
    for start in starts.into_iter().flatten() {
        let repo = start.ancestors().find(|folder| folder.join(".git").exists());
        if let Some(repo) = repo.filter(|repo| repo.join("crates").join("exe-rename").join("Cargo.toml").is_file()) {
            if !found.iter().any(|known| known == repo) {
                found.push(repo.to_path_buf());
            }
        }
    }
    found
}

/// `os.path.abspath`, as pathlib writes it.
fn absolute(path: &Path) -> PathBuf {
    let made = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
    let made = text(&made);
    // Windows' own GetFullPathNameW already took out `.` and `..`; Python's POSIX abspath does it by text
    let made = if cfg!(windows) { made } else { paths::normpath(&made) };
    PathBuf::from(paths::pure_path(&made))
}

fn check_backup_dir(backup_dir: &Path) -> Result<(), Failure> {
    let resolved = absolute(backup_dir);
    if resolved.exists() {
        return Err(refused(format!(
            "backup folder {} already exists; use a new one",
            resolved.display()
        )));
    }
    if repositories().iter().any(|repo| inside(&text(&resolved), &text(repo))) {
        return Err(refused("the backup folder must not be inside the repository"));
    }
    let clouds: Vec<String> = ["OneDrive", "OneDriveConsumer", "OneDriveCommercial"]
        .iter()
        .filter_map(|name| std::env::var(name).ok())
        .filter(|value| !value.is_empty())
        .collect();
    let synced = resolved.components().any(|part| {
        let part = part.as_os_str().to_string_lossy().to_lowercase();
        CLOUD_NAMES.contains(&part.as_str()) || part.starts_with("onedrive")
    });
    if synced || clouds.iter().any(|cloud| inside(&text(&resolved), cloud)) {
        return Err(refused(
            "the backup folder must be on a local drive that is not cloud-synced",
        ));
    }
    Ok(())
}

/// `shutil.move` of a file: renamed, or copied and the original removed when it cannot be renamed.
fn move_file(from: &Path, to: &Path) -> io::Result<()> {
    if fs::rename(from, to).is_ok() {
        return Ok(());
    }
    fs::copy(from, to)?;
    fs::remove_file(from)
}

fn reg_json(value: &RegValue) -> Result<Value, Failure> {
    Ok(match value {
        RegValue::None => Value::Null,
        RegValue::Int(n) => Value::Int(n.to_string()),
        RegValue::Str(units) => Value::Str(Text::from_utf16(units)),
        RegValue::Multi(items) => Value::List(items.iter().map(|units| Value::Str(Text::from_utf16(units))).collect()),
        RegValue::Bytes(_) => return Err(failed("Object of type bytes is not JSON serializable")),
    })
}

fn values_json(values: &Option<Values>) -> Result<Value, Failure> {
    let Some(values) = values else { return Ok(Value::Null) };
    let mut pairs = Vec::new();
    for (name, value, kind) in values {
        pairs.push((
            Text::from(name),
            Value::List(vec![reg_json(value)?, Value::Int(kind.to_string())]),
        ));
    }
    Ok(Value::Map(pairs.into()))
}

fn map(pairs: Vec<(&str, Value)>) -> Value {
    Value::map(pairs)
}

fn texts(items: &[String]) -> Value {
    Value::List(items.iter().map(|item| Value::str(item)).collect())
}

fn link_json(state: &LinkState) -> Value {
    map(vec![
        ("target", Value::str(&state.target)),
        ("working_dir", Value::str(&state.working_dir)),
        ("icon", Value::str(&state.icon)),
    ])
}

/// The undo record an apply writes, as the Python tool wrote it (`json.dumps(dict(plan, moved=moved), indent=1)`).
pub fn plan_json(plan: &Plan, moved: &[Moved]) -> Result<String, Failure> {
    let shortcuts = plan
        .shortcuts
        .iter()
        .map(|s| {
            map(vec![
                ("path", Value::str(&s.path)),
                ("old", link_json(&s.old)),
                ("new", link_json(&s.new)),
            ])
        })
        .collect();
    let values = plan
        .values
        .iter()
        .map(|v| {
            map(vec![
                ("key", Value::str(&v.key)),
                ("name", Value::str(&v.name)),
                ("kind", Value::Int(v.kind.to_string())),
                ("old", Value::Str(Text::from_utf16(&v.old))),
                ("new", Value::Str(Text::from_utf16(&v.new))),
            ])
        })
        .collect();
    let app_paths = map(vec![
        ("action", Value::str(plan.app_paths.action.as_str())),
        ("old", values_json(&plan.app_paths.old)?),
        ("new", values_json(&plan.app_paths.new)?),
    ]);
    let moved = moved
        .iter()
        .map(|m| map(vec![("from", Value::str(&m.from)), ("to", Value::str(&m.to))]))
        .collect();
    let record = map(vec![
        ("app_dir", Value::str(&plan.app_dir)),
        ("shortcuts", Value::List(shortcuts)),
        ("values", Value::List(values)),
        ("app_paths", app_paths),
        ("files", texts(&plan.files)),
        ("moved", Value::List(moved)),
    ]);
    Ok(pyjson::dumps(&record, Style::default().indent(1)))
}

/// Save everything the plan changes into a new backup folder, then make the changes.
pub fn apply(plan: &Plan, backend: &mut dyn Backend, backup_dir: &Path) -> Result<(), Failure> {
    check_backup_dir(backup_dir)?;
    if let Some(above) = backup_dir.parent().filter(|above| !above.as_os_str().is_empty()) {
        fs::create_dir_all(above)?;
    }
    fs::create_dir(backup_dir)?;
    // where the files go is written down in full, so `restore` finds them from any folder (the Python tool wrote
    // what it was given, a relative path too)
    let base = absolute(backup_dir);
    let moved: Vec<Moved> = plan
        .files
        .iter()
        .enumerate()
        .map(|(i, file)| Moved {
            from: file.clone(),
            to: text(&base.join("files").join(format!("{i}_{}", name_of(Path::new(file))))),
        })
        .collect();
    let record = plan_json(plan, &moved)?;
    fs::write(backup_dir.join(PLAN_FILE), encode_text(&record))?;
    if !moved.is_empty() {
        fs::create_dir(backup_dir.join("files"))?;
    }
    for m in &moved {
        move_file(Path::new(&m.from), Path::new(&m.to))?;
    }
    for v in &plan.values {
        backend.set_value(&v.key, &v.name, &RegValue::Str(v.new.clone()), v.kind)?;
    }
    match plan.app_paths.action {
        Action::Restore => {
            backend.write_key(LEGACY_APP_PATHS_KEY, plan.app_paths.new.as_ref().unwrap_or(&Vec::new()))?
        }
        Action::Delete => backend.delete_key(LEGACY_APP_PATHS_KEY)?,
        Action::Keep => {}
    }
    for s in &plan.shortcuts {
        backend.set_shortcut(&s.path, &s.new.target, &s.new.working_dir, &s.new.icon)?;
    }
    Ok(())
}

/// `record[key]`, as the Python tool read the undo record (a missing key was its KeyError).
fn field<'a>(record: &'a Value, key: &str) -> Result<&'a Value, Failure> {
    record.get(key).ok_or_else(|| failed(format!("KeyError: '{key}'")))
}

fn field_text(record: &Value, key: &str) -> Result<String, Failure> {
    field(record, key)?
        .as_text()
        .map(Text::to_string_lossy)
        .ok_or_else(|| failed(format!("the undo record's {key} is not text")))
}

fn items(value: &Value) -> Result<&[Value], Failure> {
    match value {
        Value::List(items) => Ok(items),
        _ => Err(failed(format!(
            "'{}' object is not iterable as a list",
            value.type_name()
        ))),
    }
}

fn int_of(value: &Value) -> Option<u64> {
    match value {
        Value::Int(digits) => digits.parse().ok(),
        Value::Bool(value) => Some(u64::from(*value)),
        _ => None,
    }
}

/// A value of the undo record as Python's `winreg` takes it back.
fn reg_of(value: &Value) -> Result<RegValue, Failure> {
    Ok(match value {
        Value::Null => RegValue::None,
        Value::Str(text) => RegValue::Str(text.to_utf16()),
        Value::List(items) => RegValue::Multi(
            items
                .iter()
                .map(|item| match item {
                    Value::Str(text) => Ok(text.to_utf16()),
                    _ => Err(failed("Could not convert the data to the specified type.")),
                })
                .collect::<Result<_, _>>()?,
        ),
        other => {
            RegValue::Int(int_of(other).ok_or_else(|| failed("Could not convert the data to the specified type."))?)
        }
    })
}

fn kind_of(value: &Value) -> Result<u32, Failure> {
    int_of(value)
        .and_then(|kind| u32::try_from(kind).ok())
        .ok_or_else(|| failed("the undo record holds a kind that is not a number"))
}

/// Undo an apply from its backup folder.
pub fn restore(backup_dir: &Path, backend: &mut dyn Backend) -> Result<(), Failure> {
    let bytes = fs::read(backup_dir.join(PLAN_FILE))?;
    let text = decode_text(&bytes).map_err(failed)?;
    let record = pyjson::loads(&text).map_err(|error| failed(error.to_string()))?;
    for s in items(field(&record, "shortcuts")?)? {
        let old = field(s, "old")?;
        backend.set_shortcut(
            &field_text(s, "path")?,
            &field_text(old, "target")?,
            &field_text(old, "working_dir")?,
            &field_text(old, "icon")?,
        )?;
    }
    let app_paths = field(&record, "app_paths")?;
    let action = field_text(app_paths, "action")?;
    if action == "restore" || action == "delete" {
        let Value::Map(pairs) = field(app_paths, "old")? else {
            return Err(failed("the undo record's App Paths entry is not a set of values"));
        };
        let mut values = Values::new();
        for (name, pair) in pairs {
            let [value, kind] = items(pair)? else {
                return Err(failed("too many values to unpack (expected 2)"));
            };
            values.push((name.to_string_lossy(), reg_of(value)?, kind_of(kind)?));
        }
        backend.write_key(LEGACY_APP_PATHS_KEY, &values)?;
    }
    for v in items(field(&record, "values")?)? {
        backend.set_value(
            &field_text(v, "key")?,
            &field_text(v, "name")?,
            &reg_of(field(v, "old")?)?,
            kind_of(field(v, "kind")?)?,
        )?;
    }
    for m in items(field(&record, "moved")?)? {
        let (from, mut to) = (
            PathBuf::from(field_text(m, "from")?),
            PathBuf::from(field_text(m, "to")?),
        );
        // a record an older apply wrote with a relative backup folder: the file is in this one's `files`
        if to.is_relative() {
            to = backup_dir.join("files").join(name_of(&to));
        }
        if to.is_file() && !from.exists() {
            move_file(&to, &from)?;
        }
    }
    Ok(())
}

/// What the program prints of a plan.
pub fn summary(plan: &Plan) -> String {
    let mut lines = vec![
        format!("Thoron folder: {}", plan.app_dir),
        format!("Shortcuts to retarget: {}", plan.shortcuts.len()),
    ];
    lines.extend(plan.shortcuts.iter().map(|s| format!("  {}", s.path)));
    lines.push(format!("Registry values to update: {}", plan.values.len()));
    lines.extend(plan.values.iter().map(|v| {
        let name = if v.name.is_empty() { "(default)" } else { &v.name };
        format!("  HKCU\\{} [{name}]", v.key)
    }));
    lines.push(format!("App Paths\\{OLD_EXE}: {}", plan.app_paths.action.as_str()));
    lines.push(format!("Leftover files to move into the backup: {}", plan.files.len()));
    lines.extend(plan.files.iter().map(|file| format!("  {file}")));
    lines.join("\n")
}

#[cfg(test)]
mod tests;
