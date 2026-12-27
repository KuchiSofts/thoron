// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The key ceremony (ROADMAP P2.11, docs/release/KEYS.md) in a Windows Sandbox with no network. The keys exist
//! unencrypted only inside the Sandbox, which Windows deletes when it shuts down; what comes out is the encrypted
//! backup and the public halves.
//!
//! This program copies itself into the Sandbox, in a folder the Sandbox may only read, and runs there as the
//! ceremony (`--in-sandbox`, refused anywhere but in a Windows Sandbox); Git for Windows' GnuPG is mapped read-only
//! beside it. Nothing else is needed: no Python.

use crate::{shown, CeremonyError, Result};
use std::io::{self, BufRead, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};
use thoron_common::pyargs::{Namespace, Opt, Parser};
use thoron_common::pyjson::{self, Value};
use thoron_common::windows_sandbox::lists_a_sandbox;
use thoron_common::{python, random};

pub const SANDBOX: &str = r"C:\Windows\System32\WindowsSandbox.exe";
pub const INSIDE: &str = r"C:\Ceremony";
pub const RESULT: &str = "ceremony-result.json";
/// 31 letters and digits, none that looks like another.
pub const PASSPHRASE_LETTERS: &str = "abcdefghjkmnpqrstuvwxyz23456789";
/// The name the program has in the Sandbox, and the option that makes it the ceremony there.
pub const PROGRAM: &str = "thoron-key-ceremony-sandbox.exe";
pub const IN_SANDBOX: &str = "--in-sandbox";
/// The account a Windows Sandbox runs as.
pub const SANDBOX_USER: &str = "WDAGUtilityAccount";

/// The help's text: the Python Sandbox tool's docstring, its command lines naming this program, and
/// what the Sandbox needs as it is now (this program instead of Python).
pub const DOC: &str =
    "The key ceremony (ROADMAP P2.11, docs/release/KEYS.md) in a Windows Sandbox with no network. The keys exist
unencrypted only inside the Sandbox, which Windows deletes when it shuts down; what comes out is the encrypted
backup and the public halves.

    thoron-key-ceremony-sandbox --out <new folder> [--make-passphrase <new file>]
        [--copy-to <folder>]...

A console window opens in the Sandbox. Type the backup's passphrase there: twice for the backup, once more for the
restore test. Then <out> holds thoron-keys-<date>.thoronkeys and public/, and the Sandbox shuts itself down.
With --make-passphrase nobody types: a random passphrase (39 characters, about 158 bits) is made and written only
to that new file, which only this account may read; it is refused in a git repository or a synchronised folder,
and the Sandbox reads it from a folder it may only read. Keep a copy of it apart from this computer (a password
manager, or paper). --copy-to copies the backup to more places (a cloud folder is fine: it is encrypted) and
checks each copy byte for byte.
Needs Windows Sandbox and Git for Windows (for its GnuPG); the Sandbox sees this program and Git in folders it
may only read, and can write only to <out>.

    thoron-key-ceremony-sandbox --restore-test <backup> --public <public folder>
        [--passphrase-file <file>]

runs only the restore test, in the same offline Sandbox: the backup is decrypted there, never on this computer.
";

fn os(error: &io::Error, path: &Path) -> CeremonyError {
    CeremonyError(thoron_update_manifest::python::os_error(error, path))
}

/// Git for Windows' folder: the one whose usr\bin holds gpg.exe.
pub fn git_folder() -> Result<PathBuf> {
    let found = crate::which("gpg").and_then(|gpg| {
        let real = std::fs::canonicalize(&gpg).ok()?;
        Some(
            thoron_common::paths::plain(real)
                .parent()?
                .parent()?
                .parent()?
                .to_path_buf(),
        )
    });
    let candidates = found.into_iter().chain([PathBuf::from(r"C:\Program Files\Git")]);
    for folder in candidates {
        let bin = folder.join("usr").join("bin");
        if bin.join("gpg.exe").is_file() && bin.join("msys-2.0.dll").is_file() {
            return Ok(folder);
        }
    }
    Err(CeremonyError(
        "Git for Windows is needed (its GnuPG makes the APT key): https://git-scm.com".into(),
    ))
}

/// The Sandbox's folders: what it reads (this program, and Git) and, in `work`, what it is given.
pub fn stage(
    work: &Path,
    passphrase: Option<&str>,
    restore: Option<(&Path, &Path)>,
    program: &Path,
    git: PathBuf,
) -> Result<Vec<(&'static str, PathBuf)>> {
    let inside = work.join("in");
    std::fs::create_dir_all(&inside).map_err(|error| os(&error, &inside))?;
    std::fs::copy(program, inside.join(PROGRAM)).map_err(|error| os(&error, program))?;
    if let Some(passphrase) = passphrase {
        let file = inside.join("passphrase.txt");
        std::fs::write(&file, passphrase).map_err(|error| os(&error, &file))?;
    }
    if let Some((backup, public)) = restore {
        let folder = inside.join("restore");
        std::fs::create_dir(&folder).map_err(|error| os(&error, &folder))?;
        let name = backup.file_name().unwrap_or_default();
        // shutil.copyfile and copytree; what they raised was not caught: the traceback's last line
        std::fs::copy(backup, folder.join(name))
            .map_err(|error| CeremonyError::crash(python::open_error(&error, &shown(backup)).to_string()))?;
        copy_tree(public, &folder.join("public")).map_err(|error| CeremonyError::crash(error.to_string()))?;
    }
    Ok(vec![("in", inside), ("git", git)])
}

/// `shutil.copytree(from, to)`, with the OSError it raised as Python words it.
fn copy_tree(from: &Path, to: &Path) -> std::result::Result<(), python::OsError> {
    let entries = std::fs::read_dir(from).map_err(|error| python::os_error(&error, &shown(from)))?;
    std::fs::create_dir(to).map_err(|error| python::os_error(&error, &shown(to)))?;
    for entry in entries.flatten() {
        let (source, target) = (entry.path(), to.join(entry.file_name()));
        if entry.file_type().is_ok_and(|t| t.is_dir()) {
            copy_tree(&source, &target)?;
        } else {
            std::fs::copy(&source, &target).map_err(|error| python::open_error(&error, &shown(&source)))?;
        }
    }
    Ok(())
}

/// A refusal as the Python tool printed it: `key ceremony: ...`, or the last line of a traceback.
fn say(err: &mut dyn Write, error: &CeremonyError) {
    let _ = match error.crash_line() {
        Some(line) => writeln!(err, "{line}"),
        None => writeln!(err, "key ceremony: {error}"),
    };
}

/// `xml.sax.saxutils.escape`.
fn escape(text: &str) -> String {
    text.replace('&', "&amp;").replace('>', "&gt;").replace('<', "&lt;")
}

/// The Sandbox's configuration: no network, no clipboard, every folder read-only but `out`.
pub fn wsb(read_only: &[(&str, PathBuf)], out: &Path) -> String {
    let folders: String = read_only
        .iter()
        .map(|(name, host)| (*name, host.as_path()))
        .chain([("out", out)])
        .map(|(name, host)| {
            format!(
                "<MappedFolder><HostFolder>{}</HostFolder><SandboxFolder>{INSIDE}\\{name}</SandboxFolder>\
                 <ReadOnly>{}</ReadOnly></MappedFolder>",
                escape(&shown(host)),
                if name == "out" { "false" } else { "true" }
            )
        })
        .collect();
    format!(
        "<Configuration><Networking>Disable</Networking><VGpu>Disable</VGpu><MemoryInMB>4096</MemoryInMB>\
         <ClipboardRedirection>Disable</ClipboardRedirection><PrinterRedirection>Disable</PrinterRedirection>\
         <AudioInput>Disable</AudioInput><VideoInput>Disable</VideoInput>\
         <MappedFolders>{folders}</MappedFolders><LogonCommand><Command>cmd.exe /c start \"Thoron key \
         ceremony\" {INSIDE}\\in\\{PROGRAM} {IN_SANDBOX}</Command></LogonCommand></Configuration>"
    )
}

pub fn sandbox_running() -> bool {
    Command::new("tasklist")
        .args(["/FO", "CSV", "/NH"])
        .stdin(Stdio::null())
        .output()
        .is_ok_and(|done| lists_a_sandbox(&String::from_utf8_lossy(&done.stdout)))
}

/// What the ceremony in the Sandbox has written about itself; empty while there is nothing.
pub fn read_result(out: &Path) -> Value {
    std::fs::read_to_string(out.join(RESULT))
        .ok()
        .and_then(|text| pyjson::loads(&text).ok())
        .filter(Value::is_map)
        .unwrap_or(Value::Map(Default::default()))
}

/// `getpass.getuser()`: the first of LOGNAME, USER, LNAME and USERNAME that is set.
fn user_name() -> String {
    ["LOGNAME", "USER", "LNAME", "USERNAME"]
        .iter()
        .find_map(|name| std::env::var(name).ok().filter(|v| !v.is_empty()))
        .unwrap_or_default()
}

/// A new random passphrase, written only to the new file `path`, which only this account may read.
pub fn make_passphrase(path: &Path) -> Result<String> {
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    if let Some(problem) = crate::private_place_problem(parent) {
        return Err(CeremonyError(problem.replace("private keys", "the passphrase")));
    }
    let letters: Vec<char> = PASSPHRASE_LETTERS.chars().collect();
    let mut words = Vec::new();
    for _ in 0..8 {
        let mut word = String::new();
        while word.len() < 4 {
            let mut byte = [0u8; 1];
            random::fill(&mut byte).map_err(|error| CeremonyError(error.to_string()))?;
            // 248 is 8 times 31: what is above it would favour some letters
            if (byte[0] as usize) < letters.len() * 8 {
                word.push(letters[byte[0] as usize % letters.len()]);
            }
        }
        words.push(word);
    }
    let passphrase = words.join("-");
    std::fs::create_dir_all(parent).map_err(|error| os(&error, parent))?;
    let written = std::fs::OpenOptions::new().write(true).create_new(true).open(path);
    let mut file = match written {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
            return Err(CeremonyError(format!(
                "{} exists; a passphrase file is never written over",
                shown(path)
            )))
        }
        Err(error) => return Err(os(&error, path)),
    };
    file.write_all(format!("{passphrase}\n").as_bytes())
        .map_err(|error| os(&error, path))?;
    drop(file);
    if cfg!(windows) {
        let done = Command::new("icacls")
            .arg(path)
            .args(["/inheritance:r", "/grant:r", &format!("{}:F", user_name())])
            .stdin(Stdio::null())
            .output()
            .map_err(|error| CeremonyError(format!("icacls: {error}")))?;
        if !done.status.success() {
            return Err(CeremonyError(format!(
                "icacls could not make {} this account's alone",
                shown(path)
            )));
        }
    }
    Ok(passphrase)
}

/// The backup copied into each folder (never over a file), each copy checked byte for byte.
pub fn copy_backup(backup: &Path, folders: &[PathBuf]) -> Result<Vec<PathBuf>> {
    let digest = |path: &Path| thoron_common::sha256::file(path).map_err(|error| os(&error, path));
    let want = digest(backup)?;
    let mut copies = Vec::new();
    for folder in folders {
        std::fs::create_dir_all(folder).map_err(|error| os(&error, folder))?;
        let copy = folder.join(backup.file_name().unwrap_or_default());
        if copy.exists() {
            return Err(CeremonyError(format!(
                "{} exists; a backup is never written over a file",
                shown(&copy)
            )));
        }
        std::fs::copy(backup, &copy).map_err(|error| os(&error, backup))?;
        if digest(&copy)? != want {
            return Err(CeremonyError(format!(
                "{} does not read back as the backup",
                shown(&copy)
            )));
        }
        copies.push(copy);
    }
    Ok(copies)
}

/// Every staged file overwritten and deleted; the folders too, once the closed Sandbox lets them go.
pub fn remove_staging(work: &Path) {
    crate::wipe(work);
    for _ in 0..12 {
        if !work.exists() {
            return;
        }
        std::thread::sleep(Duration::from_secs(5));
        let _ = std::fs::remove_dir_all(work);
    }
}

/// Python's `format(x, "g")`.
fn g(x: f64) -> String {
    if !x.is_finite() {
        return if x.is_nan() {
            "nan".into()
        } else if x > 0.0 {
            "inf".into()
        } else {
            "-inf".into()
        };
    }
    if x == 0.0 {
        return if x.is_sign_negative() { "-0".into() } else { "0".into() };
    }
    let scientific = format!("{x:.5e}");
    let (mantissa, exponent) = scientific.split_once('e').unwrap_or((&scientific, "0"));
    let exponent: i32 = exponent.parse().unwrap_or(0);
    let trim = |text: String| {
        if text.contains('.') {
            text.trim_end_matches('0').trim_end_matches('.').to_string()
        } else {
            text
        }
    };
    if !(-4..6).contains(&exponent) {
        let sign = if exponent < 0 { '-' } else { '+' };
        return format!("{}e{sign}{:02}", trim(mantissa.to_string()), exponent.abs());
    }
    trim(format!("{x:.*}", (5 - exponent).max(0) as usize))
}

/// What the machine is asked: where Windows Sandbox is, and whether one runs (the tests answer for it).
pub struct Machine<'a> {
    pub sandbox: PathBuf,
    pub running: &'a dyn Fn() -> bool,
}

impl Default for Machine<'_> {
    fn default() -> Self {
        Machine {
            sandbox: PathBuf::from(SANDBOX),
            running: &sandbox_running,
        }
    }
}

/// The ceremony (or with `restore`, its restore test) in a Sandbox; what it reported.
pub fn run(
    out: &Path,
    timeout: f64,
    passphrase: Option<&str>,
    restore: Option<(&Path, &Path)>,
    machine: &Machine,
) -> Result<Value> {
    if !machine.sandbox.is_file() {
        return Err(CeremonyError(
            "Windows Sandbox is not turned on (Windows features: Windows Sandbox)".into(),
        ));
    }
    if (machine.running)() {
        return Err(CeremonyError(
            "a Windows Sandbox is open; close it first (only one can run)".into(),
        ));
    }
    let busy =
        out.exists() && (!out.is_dir() || std::fs::read_dir(out).map(|mut e| e.next().is_some()).unwrap_or(true));
    if busy {
        return Err(CeremonyError(format!(
            "{} exists and is not an empty folder",
            shown(out)
        )));
    }
    std::fs::create_dir_all(out).map_err(|error| os(&error, out))?;
    let program = std::env::current_exe().map_err(|error| CeremonyError(error.to_string()))?;
    let work = crate::temp_folder("thoron-ceremony-").map_err(|error| CeremonyError(error.to_string()))?;
    let found = (|| {
        let config = work.join("ceremony.wsb");
        let folders = stage(&work, passphrase, restore, &program, git_folder()?)?;
        let resolved = thoron_common::paths::resolve(out);
        std::fs::write(&config, wsb(&folders, &resolved)).map_err(|error| os(&error, &config))?;
        Command::new(&machine.sandbox)
            .arg(&config)
            .spawn()
            .map_err(|error| CeremonyError(format!("{}: {error}", shown(&machine.sandbox))))?;
        let end = Instant::now() + Duration::from_secs_f64(timeout.max(0.0));
        let mut found = read_result(out);
        while Instant::now() < end && !found.get("done").is_some_and(Value::truthy) {
            std::thread::sleep(Duration::from_secs(3));
            found = read_result(out);
        }
        if !found.get("done").is_some_and(Value::truthy) {
            let last = match found.get("steps") {
                Some(Value::List(steps)) if !steps.is_empty() => {
                    steps.last().and_then(Value::as_str).unwrap_or("nothing").to_string()
                }
                _ => "nothing".into(),
            };
            found.set(
                "error",
                Value::from(format!("no end within {} s; it got as far as: {last}", g(timeout))),
            );
        }
        let grace = Instant::now() + Duration::from_secs(90);
        while Instant::now() < grace && (machine.running)() {
            std::thread::sleep(Duration::from_secs(3));
        }
        if (machine.running)() {
            // it shuts itself down; this is the one this run opened (only one can run)
            for name in ["WindowsSandboxClient.exe", "WindowsSandbox.exe"] {
                let _ = Command::new("taskkill")
                    .args(["/IM", name, "/F"])
                    .stdin(Stdio::null())
                    .output();
            }
        }
        Ok(found)
    })();
    remove_staging(&work); // the staged passphrase too
    let mut found = found?;
    if found.get("ok").is_some_and(Value::truthy) && restore.is_none() {
        let info = crate::read_public(&out.join(crate::PUBLIC))?;
        let backup = out.join(found.get("backup").and_then(Value::as_str).unwrap_or(""));
        let magic = std::fs::read(&backup).is_ok_and(|raw| raw.starts_with(crate::MAGIC));
        if !backup.is_file() || !magic {
            return Err(CeremonyError(format!("{} is not a key backup", shown(&backup))));
        }
        found.set("public", info);
    }
    Ok(found)
}

fn text(found: &Value, name: &str, otherwise: &str) -> String {
    found.get(name).and_then(Value::as_str).unwrap_or(otherwise).to_string()
}

/// The command line, as the Python Sandbox tool's argparse read it.
pub fn parser() -> Parser {
    let options = vec![
        Opt::value("--out").help("a new folder: the encrypted backup and public/"),
        Opt::value("--restore-test").help("only the restore test of this backup, in the Sandbox"),
        Opt::value("--public").help("with --restore-test: the public halves as published"),
        Opt::value("--passphrase-file").help("with --restore-test: the file the passphrase is in"),
        Opt::value("--make-passphrase").help("a new file: a random passphrase is made and kept there"),
        Opt::append("--copy-to").help("another folder for the backup"),
        Opt::value("--timeout")
            .float()
            .default("7200")
            .help("seconds to wait for the ceremony"),
    ];
    Parser::new("thoron-key-ceremony-sandbox", DOC, options)
}

/// Runs the program on the host; the exit code.
pub fn main_with(argv: &[String], out: &mut dyn Write, err: &mut dyn Write) -> i32 {
    main_with_machine(argv, out, err, &Machine::default())
}

/// [`main_with`] with the machine given (the tests stand in for Windows Sandbox).
pub fn main_with_machine(argv: &[String], out: &mut dyn Write, err: &mut dyn Write, machine: &Machine) -> i32 {
    let parser = parser();
    let a = match parser.parse(argv) {
        Ok(a) => a,
        Err(stop) => return stop.write(out, err),
    };
    let timeout = a.float("--timeout").unwrap_or(7200.0);
    if a.get("--restore-test").is_some() {
        return restore_main(&a, timeout, out, err, machine);
    }
    let Some(target) = a.get("--out").map(crate::py_path) else {
        let _ = err.write_all(parser.error("--out is needed (or --restore-test)").as_bytes());
        return 2;
    };
    let made = a.get("--make-passphrase").map(crate::py_path);
    let copy_to: Vec<PathBuf> = a.list("--copy-to").iter().map(|p| crate::py_path(p)).collect();
    let done = (|| -> Result<(Value, Option<Vec<PathBuf>>)> {
        let passphrase = match &made {
            Some(path) => Some(make_passphrase(path)?),
            None => None,
        };
        let found = run(&target, timeout, passphrase.as_deref(), None, machine)?;
        if !found.get("ok").is_some_and(Value::truthy) {
            return Ok((found, None));
        }
        let copies = copy_backup(&target.join(text(&found, "backup", "")), &copy_to)?;
        Ok((found, Some(copies)))
    })();
    let (found, copies) = match done {
        Ok((found, Some(copies))) => (found, copies),
        Ok((found, None)) => {
            let _ = writeln!(
                err,
                "key ceremony: it did not finish: {}",
                text(&found, "error", "no reason given")
            );
            return 1;
        }
        Err(error) => {
            say(err, &error);
            return 1;
        }
    };
    let also: String = copies.iter().map(|c| format!(", and {}", shown(c))).collect();
    let _ = writeln!(
        out,
        "key ceremony: done. The encrypted backup is {}{also}; the public halves are in {}.",
        shown(&target.join(text(&found, "backup", ""))),
        shown(&target.join(crate::PUBLIC))
    );
    if let Some(made) = &made {
        let _ = writeln!(
            out,
            "The passphrase is only in {}: keep a copy apart from this computer.",
            shown(made)
        );
    } else if copies.is_empty() {
        let _ = writeln!(out, "Copy the backup to a second place.");
    }
    let public = found.get("public").cloned().unwrap_or(Value::Map(Default::default()));
    let _ = writeln!(out, "{}", crate::where_they_go(&public).join("\n"));
    0
}

/// The restore test of a backup in the offline Sandbox; nothing but its result comes out.
fn restore_main(a: &Namespace, timeout: f64, out: &mut dyn Write, err: &mut dyn Write, machine: &Machine) -> i32 {
    let backup = crate::py_path(a.get("--restore-test").unwrap_or(""));
    let Some(public) = a.get("--public").map(crate::py_path) else {
        let _ = writeln!(err, "key ceremony: --restore-test needs --public");
        return 1;
    };
    let passphrase = match a.get("--passphrase-file").map(crate::py_path) {
        // read_text(encoding="utf-8").strip(); what it raised was not caught: the traceback's last line
        Some(file) => match thoron_common::python::read_text(&file) {
            Ok(text) => Some(thoron_common::python::strip(&text).to_string()),
            Err(error) if thoron_common::python::is_decode_error(&error) => {
                let _ = writeln!(err, "UnicodeDecodeError: {error}");
                return 1;
            }
            Err(error) => {
                let _ = writeln!(err, "{}", thoron_common::python::open_error(&error, &shown(&file)));
                return 1;
            }
        },
        None => None,
    };
    let work = match crate::temp_folder("thoron-restore-") {
        Ok(work) => work,
        Err(error) => {
            let _ = writeln!(err, "key ceremony: {error}");
            return 1;
        }
    };
    let resolved = (
        thoron_common::paths::resolve(&backup),
        thoron_common::paths::resolve(&public),
    );
    let found = run(
        &work.join("result"),
        timeout,
        passphrase.as_deref(),
        Some((&resolved.0, &resolved.1)),
        machine,
    );
    let _ = std::fs::remove_dir_all(&work);
    let found = match found {
        Ok(found) => found,
        Err(error) => {
            say(err, &error);
            return 1;
        }
    };
    if !found.get("ok").is_some_and(Value::truthy) {
        let _ = writeln!(
            err,
            "key ceremony: the restore test did not pass: {}",
            text(&found, "error", "no reason given")
        );
        return 1;
    }
    let _ = writeln!(
        out,
        "key ceremony: {} restores in the offline Sandbox, and every key signs what the published public halves \
         verify",
        thoron_update_manifest::python::path_name(&backup)
    );
    0
}

// --- in the Sandbox ------------------------------------------------------------------------------------------------

/// Where this program runs as the ceremony: C:\Ceremony\in, as the Sandbox's own account. Anywhere else the
/// ceremony is refused, and nothing is shut down.
fn in_a_sandbox(here: &Path) -> bool {
    let place = here.to_string_lossy().to_lowercase();
    cfg!(windows)
        && place == format!("{INSIDE}\\in").to_lowercase()
        && std::env::var("USERNAME").is_ok_and(|user| user.eq_ignore_ascii_case(SANDBOX_USER))
}

/// The ceremony, run in the Sandbox: it reads no network (it has none) and writes only to the out folder.
pub fn inside() -> i32 {
    let Some(here) = std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(Path::to_path_buf))
    else {
        return 1;
    };
    if !in_a_sandbox(&here) {
        eprintln!("key ceremony: {IN_SANDBOX} is for the program in a Windows Sandbox; nothing was done");
        return 1;
    }
    let root = here.parent().map(Path::to_path_buf).unwrap_or_default();
    let out_folder = root.join("out");
    let git_bin = root.join("git").join("usr").join("bin");
    let path = std::env::var_os("PATH").unwrap_or_default();
    let mut paths = vec![git_bin];
    paths.extend(std::env::split_paths(&path));
    if let Ok(joined) = std::env::join_paths(paths) {
        std::env::set_var("PATH", joined);
    }
    let given = here.join("passphrase.txt").is_file();
    let restore = here.join("restore");
    let keys = PathBuf::from(std::env::var_os("USERPROFILE").unwrap_or_default()).join("thoron-keys");
    let mut ceremony = Inside {
        out: out_folder,
        result: Value::map([("done", Value::Bool(false)), ("steps", Value::List(Vec::new()))]),
        secret: None,
    };
    let finished = ceremony.run(&here, &restore, &keys, given);
    match finished {
        Ok(backup) => {
            ceremony.result.set("done", Value::Bool(true));
            ceremony.result.set("ok", Value::Bool(true));
            ceremony.result.set("backup", Value::from(backup));
        }
        Err((kind, error)) => {
            ceremony.result.set("done", Value::Bool(true));
            ceremony.result.set("ok", Value::Bool(false));
            ceremony.result.set("error", Value::from(format!("{kind}: {error}")));
            eprintln!("{kind}: {error}");
        }
    }
    if keys.exists() {
        crate::wipe(&keys);
    }
    ceremony.save();
    if let Some(secret) = ceremony.secret.as_mut() {
        secret.clear();
    }
    if !given {
        let ok = ceremony.result.get("ok").is_some_and(Value::truthy);
        print!(
            "\nThe ceremony is over{}. Press Enter: the Sandbox shuts down and everything in it is deleted. ",
            if ok { "" } else { ", and it did NOT finish" }
        );
        let _ = io::stdout().flush();
        let mut line = String::new();
        let _ = io::stdin().lock().read_line(&mut line);
    }
    let _ = Command::new("shutdown").args(["/s", "/f", "/t", "0"]).status();
    0
}

struct Inside {
    out: PathBuf,
    result: Value,
    secret: Option<String>,
}

/// Why the ceremony stopped: the Python exception's class name and its words.
type Stop = (String, String);

fn stop(kind: &str, words: impl Into<String>) -> Stop {
    (kind.to_string(), words.into())
}

impl Inside {
    fn save(&self) {
        let text = pyjson::dumps(&self.result, pyjson::Style::default().indent(1));
        let text = if cfg!(windows) {
            text.replace('\n', "\r\n")
        } else {
            text
        };
        let _ = std::fs::write(self.out.join(RESULT), text);
    }

    /// A step: noted in the result, shown, and with arguments the key ceremony's own command run on them.
    fn step(&mut self, name: &str, arguments: &[String]) -> std::result::Result<(), Stop> {
        if let Some(Value::List(steps)) = self.result.get_mut("steps") {
            steps.push(Value::from(name));
        }
        self.save();
        println!("\n== {name}");
        if arguments.is_empty() {
            return Ok(());
        }
        let secret = self.secret.clone();
        let mut ask = move |prompt: &str| match &secret {
            Some(secret) => Ok(secret.clone()),
            None => crate::getpass::getpass(prompt),
        };
        let mut said = Vec::new();
        let mut stdout = io::stdout();
        let code = crate::cli::run_cli(
            arguments,
            &mut crate::cli::Env {
                ceremony: crate::real(),
                ask: &mut ask,
                network_route: &crate::network_route,
                out: &mut stdout,
                err: &mut said,
            },
        );
        // an exception the Python ceremony's main did not catch left the step at once, what it had said unsaid: the
        // result names the exception's class (`type(exc).__name__`) and words
        let code = match code {
            Ok(code) => code,
            Err(error) => {
                let line = error.crash_line().unwrap_or_default();
                let (kind, words) = line.split_once(": ").unwrap_or((line, ""));
                return Err(stop(kind.rsplit('.').next().unwrap_or(kind), words));
            }
        };
        let said = String::from_utf8_lossy(&said).into_owned();
        eprint!("{said}");
        if code != 0 {
            let said: Vec<char> = python::strip(&said).chars().collect();
            let tail: String = said[said.len().saturating_sub(600)..].iter().collect();
            return Err(stop("SystemExit", format!("{name} did not finish: {tail}")));
        }
        Ok(())
    }

    fn run(&mut self, here: &Path, restore: &Path, keys: &Path, given: bool) -> std::result::Result<String, Stop> {
        let text = |path: &Path| path.to_string_lossy().into_owned();
        if given {
            let file = here.join("passphrase.txt");
            let secret = python::read_text(&file).map_err(|error| {
                if python::is_decode_error(&error) {
                    stop("UnicodeDecodeError", error.to_string())
                } else {
                    let error = python::open_error(&error, &text(&file));
                    stop(error.class, error.message)
                }
            })?;
            self.secret = Some(python::strip(&secret).to_string());
            println!("The passphrase is read from the file the ceremony was given; nothing is typed.");
        }
        println!(
            "Thoron key ceremony. This Sandbox has no network; the keys are made here and only their encrypted \
             backup and their public halves leave it."
        );
        self.step("no network", &[])?;
        if crate::network_route() {
            return Err(stop("SystemExit", "this Sandbox has a network route; nothing was made"));
        }
        if restore.is_dir() {
            let backup = std::fs::read_dir(restore)
                .ok()
                .and_then(|entries| {
                    entries
                        .flatten()
                        .map(|entry| entry.path())
                        .find(|path| path.extension().is_some_and(|e| e == "thoronkeys"))
                })
                .ok_or_else(|| stop("SystemExit", "no backup to restore"))?;
            let arguments = [
                "restore-test",
                "--backup",
                &text(&backup),
                "--public",
                &text(&restore.join("public")),
            ];
            self.step("restore-test", &arguments.map(String::from))?;
            return Ok(thoron_update_manifest::python::path_name(&backup));
        }
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);
        let day = thoron_update_manifest::format_time(now).unwrap_or_default();
        let backup = self
            .out
            .join(format!("thoron-keys-{}.thoronkeys", day.get(..10).unwrap_or("")));
        self.step("make", &["make", "--out", &text(keys)].map(String::from))?;
        self.step(
            "backup",
            &["backup", "--keys", &text(keys), "--out", &text(&backup)].map(String::from),
        )?;
        self.step("public halves", &[])?;
        copy_tree(&keys.join(crate::PUBLIC), &self.out.join(crate::PUBLIC))
            .map_err(|error| stop(error.class, error.message))?;
        self.step("lock", &["lock", "--keys", &text(keys)].map(String::from))?;
        if !given {
            println!("\nThe restore test reads the backup back: type the passphrase once more.");
        }
        let public = self.out.join(crate::PUBLIC);
        self.step(
            "restore-test",
            &["restore-test", "--backup", &text(&backup), "--public", &text(&public)].map(String::from),
        )?;
        Ok(thoron_update_manifest::python::path_name(&backup))
    }
}

#[cfg(test)]
pub(crate) fn g_for_tests(x: f64) -> String {
    g(x)
}
