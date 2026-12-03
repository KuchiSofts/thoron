// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! Take over an upstream Thorium portable folder into a Thoron portable copy (ROADMAP P4.10, design 7.8). Windows.
//!
//! Upstream Thorium's portable package starts its browser with `--disable-encryption`, which keeps the key of the
//! saved passwords and cookies in its `USER_DATA\Local State` unprotected: anyone who holds the drive can read
//! them. Thoron never does that. This program, with the original left exactly as it was:
//!
//! 1. copies the folder into the Thoron copy's empty `User Data` (the copy of `thoron-import-profile`: every file
//!    checked by SHA-256, the source read only and found unchanged afterwards);
//! 2. writes the copy's `Local State` with the key already protected, the way an unlocked Thoron copy keeps it
//!    (Windows' DPAPI for the account running the program), so the copy never holds it in the clear;
//! 3. checks that every saved password and cookie of every profile in the copy decrypts with the key the copy
//!    now holds (AES-256-GCM, done by Windows' own CNG);
//! 4. only then gives the folder its name, `User Data`.
//!
//! The person then starts the Thoron copy and locks it with a passphrase on chrome://thoron-portable, which writes
//! the key file and opens it again before it counts (P4.9). The program asks for no passphrase and writes no key
//! file: the passphrase is typed into Thoron only. The report holds counts only, never a value.
//!
//! This is `tools/migrate/adopt_portable.py` as a Rust program: the same checks, words, report and exit codes,
//! and the copy's `Local State` written byte for byte as the Python tool wrote it. Where it differs, it is safer
//! on purpose:
//! - the Python tool copied `Local State` as it was and rewrote it afterwards, so the clear key reached the
//!   destination drive (and stayed in its free space); here the copy's `Local State` is written once, with the
//!   key protected, and the clear key is never written there. That file gets the time it was written, as the
//!   Python tool's rewrite gave it, and not the source's read-only mark (with one, the Python tool failed);
//! - the unfinished copy (`User Data.adopting`) also goes when the program panics or its console is closed, and a
//!   source that is that folder or holds it is refused before anything is removed (the Python tool removed it);
//! - a `Local State` whose `thoron_portable` is not an object, or nested deeper than Python reads, and a saved
//!   password or cookie stored as text or as a real number stopped the Python tool with a traceback (exit status
//!   1); here it is `not taken over: <Python's words>` (exit status 1).
//!
//! The key's bytes, the `Local State` files and texts read here and the key's base64 in them are set to zero when
//! they go; what the JSON reader and the base64 decoder hold for a moment while they work is not.
//!
//! The words of an error the operating system reports are Rust's, and the databases are opened by their path, so a
//! `#` in it is a name (the Python tool could not read them then).

pub mod os;
pub mod text;

use std::fmt;
use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;

use thoron_common::base64;
use thoron_common::json::{self as report, Out};
use thoron_common::paths::resolve;
use thoron_common::pyjson::{self, Style, Text, Value};
use thoron_common::python::repr;
use thoron_common::sqlite::{self, Value as Cell};
pub use thoron_import_profile::{import_profile, import_profile_with, overlap, Hooks, ImportError, Replace, STOPPED};

pub const DPAPI_PREFIX: &[u8] = b"DPAPI";
pub const KEY_BYTES: usize = 32;
pub const ADOPTING: &str = "User Data.adopting";
/// The copies of the databases are read in a folder of this name inside the copy (THREAT_MODEL I8).
pub const SCRATCH_PREFIX: &str = ".thoron-adopt-";
/// (what, the database in a profile, the table, the column of encrypted values)
pub const SECRETS: [(&str, &str, &str, &str); 2] = [
    ("saved passwords", "Login Data", "logins", "password_value"),
    ("cookies", "Network/Cookies", "cookies", "encrypted_value"),
];
/// How the upstream folder kept its key: Thorium's `--disable-encryption`, or a DPAPI blob of this account.
pub const UNPROTECTED: &str = "unprotected";
pub const THIS_ACCOUNT: &str = "this account";

/// Why a takeover did not happen.
#[derive(Debug)]
pub enum AdoptError {
    /// The folders are not what the takeover needs (the Python tool's AdoptRefused).
    Refused(String),
    /// The copy was refused or did not hold (import_profile's ImportRefused and VerificationFailed).
    Import(ImportError),
    /// The operating system could not do what was asked.
    Os(io::Error),
    /// A file or database that could not be read.
    Failed(String),
    /// The person stopped it (Ctrl+C).
    Stopped,
}

impl fmt::Display for AdoptError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            AdoptError::Refused(text) | AdoptError::Failed(text) => f.write_str(text),
            AdoptError::Import(error) => error.fmt(f),
            AdoptError::Os(error) => error.fmt(f),
            AdoptError::Stopped => f.write_str("stopped"),
        }
    }
}

impl From<io::Error> for AdoptError {
    fn from(error: io::Error) -> AdoptError {
        AdoptError::Os(error)
    }
}

fn refused(text: impl Into<String>) -> AdoptError {
    AdoptError::Refused(text.into())
}

fn verification_failed(text: impl Into<String>) -> AdoptError {
    AdoptError::Import(ImportError::VerificationFailed(text.into()))
}

fn check_stopped() -> Result<(), AdoptError> {
    if STOPPED.load(Ordering::SeqCst) {
        return Err(AdoptError::Stopped);
    }
    Ok(())
}

/// The 32-byte key of the saved passwords and cookies; zeroed when it goes.
#[derive(PartialEq, Eq)]
pub struct Key([u8; KEY_BYTES]);

impl Key {
    pub fn new(bytes: [u8; KEY_BYTES]) -> Key {
        Key(bytes)
    }

    pub fn bytes(&self) -> &[u8; KEY_BYTES] {
        &self.0
    }
}

impl fmt::Debug for Key {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Key(..)")
    }
}

impl Drop for Key {
    fn drop(&mut self) {
        os::wipe(&mut self.0);
    }
}

fn key_of(bytes: &[u8]) -> Option<Key> {
    Some(Key(bytes.try_into().ok()?))
}

/// Whether Python counts a JSON value as true.
/// The profile key of an upstream portable `Local State`, and how it was kept: "unprotected" (Thorium's
/// --disable-encryption: "DPAPI" and the 32 bytes themselves) or "this account" (a real DPAPI blob this Windows
/// account opens). Refused otherwise: another account's key, or Chrome's app-bound key.
pub fn read_key(local_state: &Value) -> Result<(Key, &'static str), AdoptError> {
    let crypt = local_state
        .get("os_crypt")
        .filter(|crypt| matches!(crypt, Value::Map(_)));
    let Some(mut text) = crypt
        .and_then(|crypt| crypt.get("encrypted_key"))
        .and_then(Value::as_text)
        .map(Text::to_string_lossy)
    else {
        return Err(refused("its Local State holds no key for passwords and cookies"));
    };
    if crypt
        .and_then(|crypt| crypt.get("app_bound_encrypted_key"))
        .is_some_and(Value::truthy)
    {
        return Err(refused(
            "its passwords and cookies are locked to the browser that made them (app-bound)",
        ));
    }
    let decoded = base64::decode_text(&text, true).ok().map(os::Secret);
    os::wipe_string(&mut text);
    let Some(stored) = decoded else {
        return Err(refused("its Local State's key is not readable"));
    };
    let Some(body) = stored.0.strip_prefix(DPAPI_PREFIX) else {
        return Err(refused("its Local State's key is in a form Thoron does not know"));
    };
    if let Some(key) = key_of(body) {
        return Ok((key, UNPROTECTED));
    }
    match os::dpapi(body, false).and_then(|key| key_of(&key.0)) {
        Some(key) => Ok((key, THIS_ACCOUNT)),
        None => Err(refused(
            "its key is protected for another Windows account or PC; start it there with Thorium and export the \
             passwords instead",
        )),
    }
}

/// `key` as an unlocked Thoron copy keeps it in Local State.
pub fn protected_key(key: &Key) -> Result<String, AdoptError> {
    match os::dpapi(key.bytes(), true) {
        Some(blob) if !blob.0.is_empty() => Ok(base64::encode(&[DPAPI_PREFIX, &blob.0].concat())),
        _ => Err(refused("Windows did not protect the key for this account")),
    }
}

/// A value Chromium encrypted on Windows ("v10", AES-256-GCM: a 12-byte nonce, then the text and its tag).
pub fn decrypts(value: &[u8], key: &Key) -> bool {
    if !value.starts_with(b"v10") || value.len() < 3 + 12 + 16 {
        return false;
    }
    os::open(key.bytes(), &value[3..15], &value[15..]).is_some()
}

/// How many values of one kind a copy holds and how many of them decrypt.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Counts {
    pub found: u64,
    pub readable: u64,
}

pub type Secrets = Vec<(&'static str, Counts)>;

/// A folder made for this run, as Python's `tempfile.mkdtemp(prefix=..., dir=...)` makes it.
fn make_scratch(near: &Path) -> io::Result<PathBuf> {
    const NAME: &[u8] = b"abcdefghijklmnopqrstuvwxyz0123456789_";
    for _ in 0..1000 {
        let name: String = os::random(8)
            .iter()
            .map(|byte| NAME[usize::from(*byte) % NAME.len()] as char)
            .collect();
        let folder = near.join(format!("{SCRATCH_PREFIX}{name}"));
        #[cfg(unix)]
        let builder = {
            let mut builder = fs::DirBuilder::new();
            std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
            builder
        };
        #[cfg(not(unix))]
        let builder = fs::DirBuilder::new();
        match builder.create(&folder) {
            Ok(()) => return Ok(folder),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error),
        }
    }
    Err(io::Error::new(
        io::ErrorKind::AlreadyExists,
        "No usable temporary directory name found",
    ))
}

/// The folders of `user_data` that are profiles (they hold `Preferences`), in the order Python sorts paths.
fn profiles(user_data: &Path) -> io::Result<Vec<PathBuf>> {
    let mut found = Vec::new();
    for entry in fs::read_dir(user_data)? {
        let path = entry?.path();
        if path.is_dir() && path.join("Preferences").is_file() {
            found.push(path);
        }
    }
    found.sort_by_cached_key(|path| {
        let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
        if cfg!(windows) {
            name.to_lowercase()
        } else {
            name
        }
    });
    Ok(found)
}

/// `from` copied to `to`, its bytes only (Python's `shutil.copyfile`).
fn copy_file(from: &Path, to: &Path) -> io::Result<()> {
    let mut input = File::open(from)?;
    let mut output = File::create(to)?;
    io::copy(&mut input, &mut output)?;
    Ok(())
}

/// What a cell is to the Python tool's `bytes(value or b"")`: nothing to count, bytes, or `n` zero bytes (an
/// integer, which counts and never decrypts). What Python could not turn into bytes is an error in its words.
enum Found {
    Nothing,
    Bytes(Vec<u8>),
    Zeros,
}

fn found(cell: Cell) -> Result<Found, AdoptError> {
    Ok(match cell {
        Cell::Null | Cell::Integer(0) => Found::Nothing,
        // -0.0 is zero too
        Cell::Real(0.0) => Found::Nothing,
        Cell::Blob(bytes) if bytes.is_empty() => Found::Nothing,
        Cell::Text(text) if text.is_empty() => Found::Nothing,
        Cell::Blob(bytes) => Found::Bytes(bytes),
        Cell::Integer(n) if n > 0 => Found::Zeros,
        Cell::Integer(_) => return Err(AdoptError::Failed("negative count".into())),
        Cell::Real(_) => return Err(AdoptError::Failed("cannot convert 'float' object to bytes".into())),
        Cell::Text(_) => return Err(AdoptError::Failed("string argument without an encoding".into())),
    })
}

/// The first column of every row `sql` gives from the database at `path`, opened read only by its path (never as
/// a `file:` address, so a `#` or `?` in it is a name). An error is in SQLite's own words, as Python's sqlite3
/// gave them.
fn first_column(path: &Path, sql: &str) -> Result<Vec<Cell>, AdoptError> {
    let db = sqlite::Connection::open(path, true).map_err(|e| AdoptError::Failed(sqlite::error_text(e)))?;
    let rows = db.rows(sql, &[]).map_err(|e| match e {
        // text that is not UTF-8 is never empty: a text value Python could not make bytes of
        sqlite::Error::Decode => AdoptError::Failed("string argument without an encoding".into()),
        other => AdoptError::Failed(db.error_text(other)),
    })?;
    Ok(rows
        .into_iter()
        .map(|row| row.into_iter().next().unwrap_or(Cell::Null))
        .collect())
}

/// For every profile of `user_data`, how many saved passwords and cookies there are and how many decrypt with
/// `key`. Empty values are not secrets and are not counted. Copies of the databases are read, inside
/// `user_data` (THREAT_MODEL I8), and removed.
pub fn check_secrets(user_data: &Path, key: &Key) -> Result<Secrets, AdoptError> {
    let mut counts: Secrets = SECRETS.iter().map(|(what, ..)| (*what, Counts::default())).collect();
    let scratch = make_scratch(user_data)?;
    let result = (|| -> Result<(), AdoptError> {
        for profile in profiles(user_data)? {
            let profile_name = profile.file_name().unwrap_or_default().to_string_lossy().into_owned();
            for (n, (_, name, table, column)) in SECRETS.iter().enumerate() {
                check_stopped()?;
                let database = name.split('/').fold(profile.clone(), |path, part| path.join(part));
                if !database.is_file() {
                    continue;
                }
                let file_name = database.file_name().unwrap_or_default().to_string_lossy().into_owned();
                let copy = scratch.join(format!("{profile_name}-{file_name}"));
                copy_file(&database, &copy)?;
                let cells = first_column(&copy, &format!("SELECT {column} FROM {table}"))?;
                for cell in cells {
                    let readable = match found(cell)? {
                        Found::Nothing => continue,
                        Found::Bytes(value) => decrypts(&value, key),
                        Found::Zeros => false,
                    };
                    counts[n].1.found += 1;
                    counts[n].1.readable += u64::from(readable);
                }
            }
        }
        Ok(())
    })();
    let _ = fs::remove_dir_all(&scratch);
    result.map(|()| counts)
}

/// `given` itself when it is a User Data folder, else its USER_DATA (upstream's portable layout).
pub fn source_user_data(given: &Path) -> Result<PathBuf, AdoptError> {
    for candidate in [given.to_path_buf(), given.join("USER_DATA")] {
        if candidate.join("Local State").is_file() {
            return Ok(candidate);
        }
    }
    Err(refused(format!(
        "{} is not an upstream portable folder: no USER_DATA\\Local State",
        given.display()
    )))
}

/// A JSON file as the Python tool read it (`json.loads(path.read_text(encoding="utf-8"))`); the file's bytes and
/// text are zeroed once read (a `Local State` holds the key).
fn read_json(path: &Path) -> Result<Value, AdoptError> {
    let bytes = os::Secret(fs::read(path)?);
    let mut text = text::decode_text(&bytes.0).map_err(AdoptError::Failed)?;
    let value = pyjson::loads(&text).map_err(|error| AdoptError::Failed(error.to_string()));
    os::wipe_string(&mut text);
    value
}

/// `state.setdefault(outer, {})[key] = value`, with Python's words where it cannot be done.
fn set_in(state: &mut Value, outer: &str, key: &str, value: Value) -> Result<(), AdoptError> {
    if !matches!(state, Value::Map(_)) {
        return Err(AdoptError::Failed(format!(
            "'{}' object has no attribute 'setdefault'",
            state.type_name()
        )));
    }
    if state.get(outer).is_none() {
        state.set(outer, Value::Map(Vec::new()));
    }
    let Some(inner) = state.get_mut(outer) else {
        unreachable!("set above")
    };
    match inner {
        Value::Map(_) => {
            inner.set(key, value);
            Ok(())
        }
        Value::List(_) => Err(AdoptError::Failed(
            "list indices must be integers or slices, not str".into(),
        )),
        other => Err(AdoptError::Failed(format!(
            "'{}' object does not support item assignment",
            other.type_name()
        ))),
    }
}

/// What a takeover did.
#[derive(Debug)]
pub struct Adopted {
    pub files: usize,
    pub bytes: u64,
    pub source_unchanged: bool,
    pub key_was: &'static str,
    pub secrets: Secrets,
}

/// The copy being made: removed when the takeover ends without giving it its name (an error, Ctrl+C, a panic).
struct Unfinished<'a> {
    work: &'a Path,
    named: bool,
}

impl Drop for Unfinished<'_> {
    fn drop(&mut self) {
        if !self.named {
            let _ = fs::remove_dir_all(self.work);
        }
    }
}

/// The copy's `Local State`, made from the source's bytes as the import reads them: the key protected for this
/// account in place of the clear one and the copy marked as not locked, written as the Python tool wrote it
/// (`json.dumps(state, separators=(",", ":"))`). The clear key's copies this makes are zeroed.
fn protected_state(bytes: &[u8], key: &Key) -> Result<Vec<u8>, AdoptError> {
    let mut text = text::decode_text(bytes).map_err(AdoptError::Failed)?;
    let read = pyjson::loads(&text).map_err(|error| AdoptError::Failed(error.to_string()));
    os::wipe_string(&mut text);
    let mut state = read?;
    // Python evaluates the new key before it looks into the state
    let protected = protected_key(key)?;
    if let Some(Value::Str(old)) = state
        .get_mut("os_crypt")
        .and_then(|crypt| crypt.get_mut("encrypted_key"))
    {
        drop(os::Secret(std::mem::take(old).into_bytes()));
    }
    set_in(&mut state, "os_crypt", "encrypted_key", Value::str(&protected))?;
    set_in(&mut state, "thoron_portable", "locked", Value::Bool(false))?;
    Ok(text::encode_text(&pyjson::dumps(
        &state,
        Style::default().separators(",", ":"),
    )))
}

/// Takes the upstream portable folder `source` (or its USER_DATA) over into the Thoron portable copy `into`.
pub fn adopt(source: &Path, into: &Path) -> Result<Adopted, AdoptError> {
    let mut hash = |path: &Path| thoron_common::sha256::file(path);
    let stopped = || STOPPED.load(Ordering::SeqCst);
    let mut hooks = Hooks {
        quiet_seconds: thoron_import_profile::QUIET_SECONDS,
        hash: &mut hash,
        copying: &mut |_| {},
        reading: &mut |_| Ok(()),
        stopped: &stopped,
        replace: None,
    };
    adopt_with(source, into, &mut hooks)
}

/// [`adopt`] with the import's hooks (the tests'); their `replace` is the takeover's own and is not used.
pub fn adopt_with(source: &Path, into: &Path, hooks: &mut Hooks) -> Result<Adopted, AdoptError> {
    let source = source_user_data(&resolve(source))?;
    let into = resolve(into);
    if !into.join("Thoron.exe").is_file() || !into.join("Application").is_dir() {
        return Err(refused(format!(
            "{} is not a Thoron portable copy (no Thoron.exe and Application folder)",
            into.display()
        )));
    }
    let last = into.join("User Data");
    if last.exists() && fs::read_dir(&last)?.next().transpose()?.is_some() {
        return Err(refused(format!(
            "the Thoron copy already has a profile in {}; nothing was changed",
            last.display()
        )));
    }
    let mut local_state = read_json(&source.join("Local State"))?;
    let read = read_key(&local_state);
    scrub_key(&mut local_state);
    let (key, kept) = read?;
    let work = into.join(ADOPTING);
    // the copy's folder is removed first: never when it is the source or holds it (the Python tool removed it)
    if overlap(&source, &work) {
        return Err(AdoptError::Import(ImportError::Refused(
            "the source and destination folders overlap".into(),
        )));
    }
    if work.exists() {
        fs::remove_dir_all(&work)?;
    }
    let mut unfinished = Unfinished {
        work: &work,
        named: false,
    };
    let (copied, secrets) = take_over(&source, &work, &key, hooks)?;
    if (hooks.stopped)() {
        return Err(AdoptError::Stopped);
    }
    if last.exists() {
        fs::remove_dir(&last)?; // empty, checked before
    }
    fs::rename(&work, &last)?;
    unfinished.named = true;
    Ok(Adopted {
        files: copied.files,
        bytes: copied.bytes,
        source_unchanged: copied.source_unchanged,
        key_was: kept,
        secrets,
    })
}

/// The clear key's text in a `Local State` read here, zeroed and removed once the key is read from it.
fn scrub_key(state: &mut Value) {
    if let Some(Value::Str(text)) = state
        .get_mut("os_crypt")
        .and_then(|crypt| crypt.get_mut("encrypted_key"))
    {
        drop(os::Secret(std::mem::take(text).into_bytes()));
    }
}

fn take_over(
    source: &Path,
    work: &Path,
    key: &Key,
    hooks: &mut Hooks,
) -> Result<(thoron_import_profile::Copied, Secrets), AdoptError> {
    // Local State is written with the key already protected: the clear key never reaches the copy
    let mut failed = None;
    let mut with = |bytes: &[u8]| match protected_state(bytes, key) {
        Ok(state) => state,
        Err(error) => {
            // the import goes on with an empty file, so its own refusals come first, as they did in Python
            failed = Some(error);
            Vec::new()
        }
    };
    let copied = import_profile_with(
        source,
        work,
        &mut Hooks {
            quiet_seconds: hooks.quiet_seconds,
            hash: &mut *hooks.hash,
            copying: &mut *hooks.copying,
            reading: &mut *hooks.reading,
            stopped: hooks.stopped,
            replace: Some(Replace {
                file: Path::new("Local State"),
                with: &mut with,
            }),
        },
    )
    .map_err(|error| match (hooks.stopped)() {
        true => AdoptError::Stopped,
        false => AdoptError::Import(error),
    })?;
    if let Some(error) = failed {
        return Err(error);
    }
    // the copy opens with what it now holds, on this PC and account
    let (again, how) = read_key(&read_json(&work.join("Local State"))?)?;
    if again != *key || how != THIS_ACCOUNT {
        return Err(verification_failed("the copy's protected key does not open again"));
    }
    if (hooks.stopped)() {
        return Err(AdoptError::Stopped);
    }
    let secrets = check_secrets(work, &again)?;
    let unreadable: Vec<String> = secrets
        .iter()
        .filter(|(_, counts)| counts.found != counts.readable)
        .map(|(what, counts)| format!("{}: {}", repr(what), counts.found - counts.readable))
        .collect();
    if !unreadable.is_empty() {
        return Err(verification_failed(format!(
            "some values do not decrypt in the copy: {{{}}}",
            unreadable.join(", ")
        )));
    }
    Ok((copied, secrets))
}

/// The report as the program prints it (`json.dumps(report, indent=2)`).
pub fn report_json(adopted: &Adopted) -> String {
    let secrets = adopted
        .secrets
        .iter()
        .map(|(what, counts)| {
            (
                what.to_string(),
                Out::Map(vec![
                    ("found".into(), Out::Int(counts.found)),
                    ("readable".into(), Out::Int(counts.readable)),
                ]),
            )
        })
        .collect();
    report::dumps(&Out::Map(vec![
        ("files".into(), Out::Int(adopted.files as u64)),
        ("bytes".into(), Out::Int(adopted.bytes)),
        ("source_unchanged".into(), Out::Bool(adopted.source_unchanged)),
        ("key_was".into(), Out::Text(adopted.key_was.into())),
        ("secrets".into(), Out::Map(secrets)),
    ]))
}

/// What the program does with its two folders, its words said through `say`. The exit status: 0 taken over, 1
/// refused or failed (nothing of the original was changed).
pub fn run(source: &Path, into: &Path, say: &mut dyn FnMut(&str)) -> u8 {
    let adopted = match adopt(source, into) {
        Ok(adopted) => adopted,
        Err(error) => {
            say(&format!("not taken over: {error}"));
            return 1;
        }
    };
    say(&report_json(&adopted));
    say("Taken over. Start the Thoron copy and lock it with a passphrase on chrome://thoron-portable.");
    if adopted.key_was == UNPROTECTED {
        say(
            "The original folder still keeps its passwords and cookies unprotected: delete it yourself once you \
             are sure, and remember that deleted files on a USB drive can often be recovered.",
        );
    }
    0
}

#[cfg(test)]
mod tests;
