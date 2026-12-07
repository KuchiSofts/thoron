// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! Guided import of Chrome's saved passwords into Thoron (ROADMAP P3.17).
//!
//! Chrome locks its saved passwords to itself (app-bound encryption): another program cannot read them, and
//! Thoron does not try. Chrome itself can write them to a CSV file, and Thoron's password manager can read such a
//! file. This tool guides those two steps and makes sure the file, which holds every password in plain text, does
//! not stay:
//!
//! 1. it opens Chrome and names its password settings, where "Export passwords" writes the CSV (a browser opens
//!    no chrome:// page given on its command line, on Windows, Linux and macOS alike, so the person types the
//!    address);
//! 2. it checks the file: Chrome's columns, at least one entry, not in a folder that a cloud service copies
//!    (OneDrive, Google Drive, Dropbox, iCloud, Box, Proton Drive, Nextcloud), and private to this user's own
//!    folders;
//! 3. it opens Thoron and names its password settings, where "Import passwords" reads it;
//! 4. when the person says the import is done (or gives up, or the guide stops on an error), it overwrites the
//!    file with random bytes, flushes it to the disk, and deletes it; it does the same with the other copies of
//!    Chrome's file beside it ("passwords.csv", "passwords (1).csv"). A file it cannot delete (one that is open in
//!    another program) is named, with the command that wipes it.
//!
//! It reads the file's first line (the column names) and counts the lines; it never prints, logs or keeps a
//! value. Overwriting does not reach copies that a disk keeps by itself (flash wear levelling, a snapshot, a
//! backup); the guide says so, and that is why step 2 refuses a synced folder before anything is imported.
//!
//! `thoron-chrome-passwords` is the Python tool as a Rust program: the same command line (argparse's usage, help
//! and errors), checks, words and exit codes. Where it differs, it is safer on purpose: the file is also wiped
//! when the console is closed, the session ends or the program panics; a file another program holds open gets one
//! more try once the person has closed it; the wipe command it prints runs in PowerShell; and `--wipe` with a
//! file that is not there says so (exit status 1), where the Python tool said it was wiped, so a mistyped path
//! is not taken for a wiped file.

use std::fmt;
use std::fs::{self, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};

use thoron_common::random;

/// Set once a file has been accepted: from then on it must be wiped however the guide ends. A console that is
/// closed (or a session that ends) gives the program a few seconds; its handler waits for [`WIPED`] meanwhile.
pub static ARMED: AtomicBool = AtomicBool::new(false);
/// Set when the wipe of an accepted file is over.
pub static WIPED: AtomicBool = AtomicBool::new(false);

/// The first columns of the file Chrome's "Export passwords" writes.
pub const CHROME_COLUMNS: [&str; 4] = ["name", "url", "username", "password"];
/// Folders that a cloud service copies, by their names (a folder named so, or "<name> - <account>").
pub const SYNCED: [&str; 14] = [
    "onedrive",
    "google drive",
    "googledrive",
    "my drive",
    "dropbox",
    "icloud",
    "icloud drive",
    "iclouddrive",
    "box",
    "box sync",
    "mega",
    "pcloud",
    "proton drive",
    "nextcloud",
];
/// Typed into the address bar by the person: a browser drops it from its command line.
pub const EXPORT_PAGE: &str = "chrome://password-manager/settings";
const BLOCK: usize = 1 << 20;

/// Why a file is not taken as Chrome's password file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PasswordFileError(pub String);

impl fmt::Display for PasswordFileError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for PasswordFileError {}

/// The path with every link and `..` resolved when it exists, else made absolute.
fn resolve(path: &Path) -> PathBuf {
    fs::canonicalize(path)
        .or_else(|_| std::path::absolute(path))
        .unwrap_or_else(|_| path.to_path_buf())
}

/// The name of the cloud service's folder that holds `path`, or None.
pub fn synced_folder(path: &Path) -> Option<String> {
    let resolved = resolve(path);
    let parts: Vec<Component> = resolved.components().collect();
    for part in &parts[..parts.len().saturating_sub(1)] {
        let Component::Normal(name) = part else { continue };
        let original = name.to_string_lossy();
        let folded = original.to_lowercase();
        let folded = folded.trim();
        for service in SYNCED {
            if folded == service
                || folded.starts_with(&format!("{service} - "))
                || folded.starts_with(&format!("{service}-"))
            {
                return Some(original.into_owned());
            }
        }
    }
    None
}

/// The person's own folders: the profile folder on Windows (C:\Users\<name>), the home folder elsewhere. Other
/// accounts of the PC cannot read what is inside them; a second drive's root or the Public folder they often can.
pub fn own_folders() -> PathBuf {
    let home = if cfg!(windows) {
        std::env::var_os("USERPROFILE")
    } else {
        std::env::var_os("HOME")
    };
    home.map(PathBuf::from).unwrap_or_default()
}

fn outside(path: &Path, home: &Path) -> bool {
    // no own folder known (an empty or broken environment): nothing counts as inside it
    if home.as_os_str().is_empty() || !home.is_absolute() {
        return true;
    }
    let (path, home) = (resolve(path), resolve(home));
    !(path.starts_with(&home) && path != home)
}

/// True when `first_line`, the first line of a CSV file, names the columns of Chrome's password file.
pub fn chrome_columns(first_line: &str) -> bool {
    let lower = first_line.trim().to_lowercase();
    let columns: Vec<&str> = lower.split(',').map(str::trim).collect();
    columns.len() >= CHROME_COLUMNS.len() && columns[..CHROME_COLUMNS.len()] == CHROME_COLUMNS
}

/// The first line of `bytes`, as text (a UTF-8 byte order mark left out); None when it is not UTF-8.
fn first_line(bytes: &[u8]) -> Option<(&str, &[u8])> {
    let bytes = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes);
    let end = bytes
        .iter()
        .position(|b| *b == b'\n' || *b == b'\r')
        .unwrap_or(bytes.len());
    let mut rest = &bytes[end..];
    if rest.starts_with(b"\r\n") {
        rest = &rest[2..];
    } else if !rest.is_empty() {
        rest = &rest[1..];
    }
    std::str::from_utf8(&bytes[..end]).ok().map(|line| (line, rest))
}

/// True when the file at `path` starts with the columns of Chrome's password file. Only that line is read.
pub fn is_chrome_file(path: &Path) -> bool {
    let mut head = Vec::new();
    match fs::File::open(path).and_then(|f| f.take(16 * 1024).read_to_end(&mut head)) {
        Ok(_) => first_line(&head).is_some_and(|(line, _)| chrome_columns(line)),
        Err(_) => false,
    }
}

/// How many entries Chrome's CSV at `path` holds. An error when it is not one, or is somewhere it should not be
/// (`home`: the person's own folders). Only the first line and the number of lines are read.
pub fn check_file(path: &Path, home: &Path) -> Result<usize, PasswordFileError> {
    let error = |text: String| Err(PasswordFileError(text));
    if !path.is_file() {
        return error("there is no such file".into());
    }
    if let Some(service) = synced_folder(path) {
        return error(format!(
            "the file is in {service}, a folder a cloud service copies: move it to a folder of this PC that is not \
             synced (such as Downloads) first, and delete it there"
        ));
    }
    if outside(path, home) {
        return error(format!(
            "the file is not in your own folders, so other accounts of this PC may be able to read it: move it into \
             a folder under {} that no cloud service copies, such as Documents, first",
            home.display()
        ));
    }
    let bytes = fs::read(path).map_err(|e| PasswordFileError(format!("the file cannot be read ({e})")))?;
    let not_chrome =
        || PasswordFileError("this is not Chrome's password file (its first line names other columns)".into());
    let (header, rest) = first_line(&bytes).ok_or_else(not_chrome)?;
    if !chrome_columns(header) {
        return Err(not_chrome());
    }
    let entries = rest
        .split(|b| *b == b'\n' || *b == b'\r')
        .filter(|line| line.iter().any(|b| !b.is_ascii_whitespace()))
        .count();
    if entries == 0 {
        return error("the file holds no password".into());
    }
    Ok(entries)
}

/// Where a wipe is, for a test to look at the file in between.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WipeStage {
    /// Every byte was overwritten with random ones and flushed to the disk.
    Overwritten,
    /// The file was cut to nothing and flushed, and is about to be deleted.
    Emptied,
}

/// Overwrites the file at `path` with random bytes, flushes it to the disk, and deletes it. True when it is gone. A
/// file that is not there is gone already.
pub fn wipe(path: &Path) -> io::Result<bool> {
    wipe_with(path, 1, &mut |_, _| {})
}

/// [`wipe`] with `passes` overwrites, telling `seen` each stage.
pub fn wipe_with(path: &Path, passes: usize, seen: &mut dyn FnMut(WipeStage, &Path)) -> io::Result<bool> {
    if !path.exists() {
        return Ok(true);
    }
    let size = fs::metadata(path)?.len();
    {
        let mut file = OpenOptions::new().read(true).write(true).open(path)?;
        let mut block = vec![0u8; usize::try_from(size).unwrap_or(BLOCK).min(BLOCK)];
        for _ in 0..passes {
            file.seek(SeekFrom::Start(0))?;
            let mut left = size;
            while left > 0 {
                let n = usize::try_from(left).unwrap_or(BLOCK).min(BLOCK);
                random::fill(&mut block[..n])?;
                file.write_all(&block[..n])?;
                left -= n as u64;
            }
            file.flush()?;
            file.sync_all()?;
            seen(WipeStage::Overwritten, path);
        }
        file.set_len(0)?;
        file.flush()?;
        file.sync_all()?;
    }
    seen(WipeStage::Emptied, path);
    fs::remove_file(path)?;
    Ok(!path.exists())
}

/// The base name of Chrome's file: "passwords (1)" is "passwords".
fn base_stem(stem: &str) -> &str {
    if let Some(open) = stem.rfind(" (") {
        let inside = &stem[open + 2..];
        if let Some(digits) = inside.strip_suffix(')') {
            if !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit()) {
                return &stem[..open];
            }
        }
    }
    stem
}

/// Whether `name` is "<base>.csv" or "<base> (<digits>).csv", upper and lower case alike.
fn is_copy_name(name: &str, base: &str) -> bool {
    let (name, base) = (name.to_lowercase(), base.to_lowercase());
    let Some(rest) = name.strip_prefix(&base) else {
        return false;
    };
    if rest == ".csv" {
        return true;
    }
    rest.strip_prefix(" (")
        .and_then(|r| r.strip_suffix(").csv"))
        .is_some_and(|digits| !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit()))
}

fn same_name(a: &std::ffi::OsStr, b: &std::ffi::OsStr) -> bool {
    if cfg!(windows) {
        a.to_string_lossy().to_lowercase() == b.to_string_lossy().to_lowercase()
    } else {
        a == b
    }
}

/// The other copies of Chrome's file beside `path`: given "passwords.csv" or "passwords (1).csv", every one of
/// "passwords.csv", "passwords (1).csv", "passwords (2).csv" and so on that starts with Chrome's columns. A link, a
/// folder or a file of other columns is left alone.
pub fn leftovers(path: &Path) -> io::Result<Vec<PathBuf>> {
    let stem = path
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    let base = base_stem(&stem).to_string();
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let own = path.file_name().unwrap_or_default();
    let mut found = Vec::new();
    for entry in fs::read_dir(parent)? {
        let entry = entry?;
        let name = entry.file_name();
        if !is_copy_name(&name.to_string_lossy(), &base) || same_name(&name, own) {
            continue;
        }
        let kind = entry.file_type()?;
        if kind.is_symlink() || !kind.is_file() {
            continue;
        }
        let candidate = parent.join(&name);
        if is_chrome_file(&candidate) {
            found.push(candidate);
        }
    }
    found.sort();
    Ok(found)
}

/// Wipes `path` and its [`leftovers`] with `wipe_one`. How many files are gone, and the ones that could not be
/// wiped (open in another program, for example). One file that fails does not stop the others.
pub fn wipe_found(path: &Path, wipe_one: &mut dyn FnMut(&Path) -> io::Result<bool>) -> (usize, Vec<PathBuf>) {
    let mut files = vec![path.to_path_buf()];
    files.extend(leftovers(path).unwrap_or_default());
    let (mut gone, mut left) = (0, Vec::new());
    for file in files {
        if wipe_one(&file).unwrap_or(false) {
            gone += 1;
        } else {
            left.push(file);
        }
    }
    (gone, left)
}

/// `text` quoted for the shell a person pastes the command into: PowerShell on Windows (single quotes, which also
/// keep a `$` in a name as it is), a POSIX shell elsewhere.
fn quoted(text: &str) -> String {
    if cfg!(windows) {
        format!("'{}'", text.replace('\'', "''"))
    } else {
        format!("'{}'", text.replace('\'', "'\\''"))
    }
}

/// The command that wipes `path` with this tool, from any folder, as it runs when pasted into PowerShell on
/// Windows or into a shell elsewhere.
pub fn wipe_command(path: &Path) -> String {
    let program = std::env::current_exe().unwrap_or_else(|_| PathBuf::from("thoron-chrome-passwords"));
    let (program, file) = (quoted(&program.to_string_lossy()), quoted(&path.to_string_lossy()));
    if cfg!(windows) {
        format!("& {program} --wipe {file}")
    } else {
        format!("{program} --wipe {file}")
    }
}

/// How a browser is started: its program alone, no page (it would drop a chrome:// one), not reading the guide's
/// input, and on Linux in a process group of its own, so that Ctrl+C in the guide does not end it.
pub fn browser_command(program: &Path) -> Command {
    let mut command = Command::new(program);
    command.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        command.process_group(0);
    }
    command
}

/// What the person answered at a prompt.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Answer {
    Line(String),
    /// Ctrl+C, or the end of the input.
    Stop,
}

/// Why the guide ended before its end.
#[derive(Debug)]
pub enum Ended {
    /// The person stopped it.
    Stopped,
    /// A browser could not be started.
    Failed(io::Error),
}

/// What the guide talks to: the person, the browsers and the disk. A test gives it stand-ins.
pub struct Guide<'a> {
    pub home: PathBuf,
    pub ask: &'a mut dyn FnMut(&str) -> Answer,
    pub say: &'a mut dyn FnMut(&str),
    pub open: &'a mut dyn FnMut(&Path) -> io::Result<()>,
    pub wipe_one: &'a mut dyn FnMut(&Path) -> io::Result<bool>,
}

impl Guide<'_> {
    /// The four steps. Returns the exit status: 0 when the passwords were handed over and the file is gone.
    pub fn run(&mut self, chrome: &Path, thoron: &Path) -> Result<i32, Ended> {
        for (name, flag, program) in [("Chrome", "--chrome", chrome), ("Thoron", "--thoron", thoron)] {
            if !program.is_file() {
                (self.say)(&format!(
                    "{name}'s program is not at {}: give its right path with {flag}. Nothing was imported.",
                    program.display()
                ));
                return Ok(1);
            }
        }
        (self.say)(&format!(
            "1. Chrome opens. Type {EXPORT_PAGE} into its address bar and press Enter, choose \"Export passwords\" \
             and save the file in Downloads."
        ));
        (self.open)(chrome).map_err(Ended::Failed)?;
        let answer = match (self.ask)("   The file it saved (drag it here, or type its path; empty to stop): ") {
            Answer::Line(line) => line.trim().trim_matches('"').to_string(),
            Answer::Stop => return Err(Ended::Stopped),
        };
        if answer.is_empty() {
            (self.say)("Nothing was imported.");
            return Ok(1);
        }
        let path = PathBuf::from(answer);
        let entries = match check_file(&path, &self.home) {
            Ok(entries) => entries,
            Err(error) => {
                (self.say)(&format!("   {error}."));
                return Ok(1);
            }
        };
        // from here on the file is wiped however the guide ends: an error, Ctrl+C, the end of its input, a closed
        // console, or a panic (which is carried on once the file is gone)
        ARMED.store(true, Ordering::SeqCst);
        let handed_over = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| self.hand_over(entries, thoron)));
        let (gone, mut left) = wipe_found(&path, self.wipe_one);
        if left.is_empty() {
            WIPED.store(true, Ordering::SeqCst);
        }
        (self.say)(&format!(
            "4. The file was overwritten and deleted ({gone} file(s)). A copy a backup or a synced folder made on its \
             own is not reached by this; check those if the file was ever there."
        ));
        let handed_over = match handed_over {
            Ok(result) => result,
            Err(panic) => {
                WIPED.store(true, Ordering::SeqCst);
                std::panic::resume_unwind(panic)
            }
        };
        // a file another program holds open: one more try once the person has closed it, unless they stopped
        if !left.is_empty() && handed_over.is_ok() {
            for file in &left {
                (self.say)(&format!(
                    "   This file is still there: {}. Close the program that has it open (such as Excel).",
                    file.display()
                ));
            }
            if let Answer::Line(_) = (self.ask)("   Then press Enter to try again (Ctrl+C to leave it): ") {
                let mut still = Vec::new();
                for file in left {
                    if !(self.wipe_one)(&file).unwrap_or(false) {
                        still.push(file);
                    }
                }
                left = still;
            }
        }
        for file in &left {
            (self.say)(&format!(
                "   This file is still there: {}. Close the program that has it open (such as Excel), then run: {}",
                file.display(),
                wipe_command(file)
            ));
        }
        WIPED.store(true, Ordering::SeqCst);
        handed_over?;
        Ok(if left.is_empty() { 0 } else { 1 })
    }

    fn hand_over(&mut self, entries: usize, thoron: &Path) -> Result<(), Ended> {
        (self.say)(&format!("2. The file holds {entries} saved password(s)."));
        (self.say)(&format!(
            "3. Thoron opens. Type {EXPORT_PAGE} into its address bar and press Enter, choose \"Import passwords\" \
             and pick that file."
        ));
        (self.open)(thoron).map_err(Ended::Failed)?;
        match (self.ask)("   Press Enter when Thoron has imported them (or when you want to stop): ") {
            Answer::Line(_) => Ok(()),
            Answer::Stop => Err(Ended::Stopped),
        }
    }
}

#[cfg(test)]
mod tests;
