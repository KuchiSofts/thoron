// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! What the Sandbox runs at logon in place of a check's PowerShell script: the parts the logon commands of
//! `thoron-qa-sandbox-inside` share. A check's configuration (.wsb) had PowerShell run `in\run.ps1` at logon; it
//! now starts a command of the program inside, which does what the script did, step by step, through [`System`]:
//! the script's cmdlets, each as Windows PowerShell 5.1 did it (Start-Process's command line, Get-ChildItem's
//! order, Add-Content's and Set-Content's bytes, New-Item -Force on a registry key emptying it).
//!
//! What is not as PowerShell did it, on purpose: a log file that `*>` filled (PowerShell 5.1 wrote it as UTF-16,
//! a program's errors framed as PowerShell errors) holds the program's own bytes. No check reads such a log; it is
//! there for a person. And every logon command stops at once outside Windows Sandbox, also where its script had no
//! such guard: they end programs, change the registry and shut the PC down, and a program is a file someone could
//! start by hand.

use std::cell::RefCell;
use std::cmp::Ordering;
use std::fs::{self, File};
use std::io::{self, Write};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use thoron_common::powershell;
use thoron_qa::sandbox_install_check::{escape, INSIDE};

use crate::shared::{INSIDE_PROGRAM, TOOLS_INSIDE};

/// The logon command the Sandbox configurations had: PowerShell running the check's script.
pub fn powershell_logon() -> String {
    format!("powershell.exe -NoProfile -ExecutionPolicy Bypass -File {INSIDE}\\in\\run.ps1")
}

/// The program inside, where the checks copy it (`$in\tools` of the scripts).
pub fn inside_program() -> String {
    format!("{TOOLS_INSIDE}\\{INSIDE_PROGRAM}.exe")
}

/// The logon command that starts `command` of the program inside.
pub fn logon_command(command: &str) -> String {
    format!("{} {command}", inside_program())
}

/// `wsb`, a configuration that ran in\run.ps1 at logon, starting `command` of the program inside instead.
pub fn with_logon(wsb: &str, command: &str) -> String {
    wsb.replace(
        &format!("<Command>{}</Command>", powershell_logon()),
        &format!("<Command>{}</Command>", escape(&logon_command(command))),
    )
}

/// How `Start-Process` was asked to start a program.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Start {
    /// `-NoNewWindow`: a console program shares this one's console (else it gets a window of its own).
    pub no_new_window: bool,
    /// `-RedirectStandardOutput`: the file its output goes to.
    pub stdout: Option<String>,
    /// `-RedirectStandardError`: the file its errors go to.
    pub stderr: Option<String>,
}

/// What a logon command does to the system, each as the script's cmdlet did it; the tests give their own.
pub trait System {
    /// `$env:USERNAME`.
    fn user(&self) -> String;
    /// `$env:<name>`; empty when it is not set.
    fn env(&self, name: &str) -> String;
    /// `Get-Date -Format HH:mm:ss`: the local time.
    fn clock(&self) -> String;
    /// `[DateTimeOffset]::UtcNow.ToUnixTimeMilliseconds()`.
    fn now_ms(&self) -> i64;
    /// The bytes of a file.
    fn read(&self, path: &str) -> io::Result<Vec<u8>>;
    /// `Get-ChildItem <folder>`: the names of what is in it, folders first, each group in the file system's order.
    /// The bool: a folder.
    fn list(&self, folder: &str) -> io::Result<Vec<(String, bool)>>;
    /// `Copy-Item <from> <to>`: a file copied to a file.
    fn copy(&self, from: &str, to: &str) -> io::Result<()>;
    /// `Add-Content -Encoding utf8 -Path <path> -Value <line>`.
    fn add_line(&self, path: &str, line: &str) -> io::Result<()>;
    /// `Set-Content -Encoding utf8 <path> <text>`.
    fn set_content(&self, path: &str, text: &str) -> io::Result<()>;
    /// A file written with these bytes, replacing what it held.
    fn write_bytes(&self, path: &str, bytes: &[u8]) -> io::Result<()>;
    /// `Test-Path <path>`.
    fn exists(&self, path: &str) -> bool;
    /// `(New-Object System.IO.DriveInfo <letter>).DriveFormat`: the file system Windows reports for the drive
    /// (GetVolumeInformation). Err: the property threw (PowerShell then gave `$null`).
    fn drive_format(&self, letter: &str) -> io::Result<String>;
    /// `Start-Process <program> -ArgumentList <args> -PassThru`: a handle to the process. Err: it did not start.
    fn start(&self, program: &str, args: &[String], how: &Start) -> io::Result<usize>;
    /// `$p.WaitForExit(ms)` (None: `$p.WaitForExit()`): whether it ended in time.
    fn wait(&self, process: usize, ms: Option<u64>) -> bool;
    /// `$p.ExitCode` of a process that ended.
    fn exit_code(&self, process: usize) -> Option<i64>;
    /// `Stop-Process -Id $p.Id -Force`.
    fn kill(&self, process: usize);
    /// `Get-Process <name> -ErrorAction SilentlyContinue | Stop-Process -Force`: every process of that name ended.
    fn kill_named(&self, name: &str);
    /// `Start-Sleep -Milliseconds <ms>`.
    fn sleep(&self, ms: u64);
    /// `New-Item -Path <key> -Force`: the registry key made, or emptied of its values and subkeys.
    fn new_key(&self, key: &str) -> io::Result<()>;
    /// `New-ItemProperty -Path <key> -Name <name> -Value <value> -PropertyType DWord -Force`.
    fn set_dword(&self, key: &str, name: &str, value: i32) -> io::Result<()>;
    /// The names of a registry key's values, as the registry lists them.
    fn value_names(&self, key: &str) -> io::Result<Vec<String>>;
    /// `& program args *> log`: the program run and waited for, all it writes kept in `log`; its exit code. Err:
    /// it could not start (PowerShell wrote that into the log too, and went on).
    fn run_logged(&self, program: &str, args: &[&str], log: &str) -> io::Result<i64>;
    /// `$null = & program args 2>&1`: the program run and waited for, what it writes thrown away; its exit code
    /// (`$LASTEXITCODE`). Err: it could not start.
    fn run_quiet(&self, program: &str, args: &[&str]) -> io::Result<i64>;
    /// `Stop-Computer -Force`: the PC shut down, programs that still run closed.
    fn stop_computer(&self);
}

/// The system itself.
#[derive(Default)]
pub struct Real {
    processes: RefCell<Vec<Child>>,
}

impl System for Real {
    fn user(&self) -> String {
        self.env("USERNAME")
    }

    fn env(&self, name: &str) -> String {
        std::env::var(name).unwrap_or_default()
    }

    fn clock(&self) -> String {
        local_clock()
    }

    fn now_ms(&self) -> i64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |since| since.as_millis() as i64)
    }

    fn read(&self, path: &str) -> io::Result<Vec<u8>> {
        fs::read(path)
    }

    fn list(&self, folder: &str) -> io::Result<Vec<(String, bool)>> {
        let mut found = Vec::new();
        for entry in fs::read_dir(folder)? {
            let entry = entry?;
            found.push((
                entry.file_name().to_string_lossy().into_owned(),
                entry.file_type()?.is_dir(),
            ));
        }
        // NTFS keeps a folder's names in the order of their capitals; PowerShell 5.1 lists the folders first
        found.sort_by_key(|(name, folder)| (!*folder, name.to_uppercase()));
        Ok(found)
    }

    fn copy(&self, from: &str, to: &str) -> io::Result<()> {
        fs::copy(from, to).map(|_| ())
    }

    fn add_line(&self, path: &str, line: &str) -> io::Result<()> {
        add_line(path, line)
    }

    fn set_content(&self, path: &str, text: &str) -> io::Result<()> {
        powershell::set_content_utf8(std::path::Path::new(path), text)
    }

    fn write_bytes(&self, path: &str, bytes: &[u8]) -> io::Result<()> {
        fs::write(path, bytes)
    }

    fn exists(&self, path: &str) -> bool {
        std::path::Path::new(path).exists()
    }

    fn drive_format(&self, letter: &str) -> io::Result<String> {
        drive_format(letter)
    }

    fn start(&self, program: &str, args: &[String], how: &Start) -> io::Result<usize> {
        let mut command = Command::new(program);
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            // Start-Process joins its arguments with spaces and quotes none of them
            if !args.is_empty() {
                command.raw_arg(args.join(" "));
            }
            if !how.no_new_window {
                const CREATE_NEW_CONSOLE: u32 = 0x10;
                command.creation_flags(CREATE_NEW_CONSOLE);
            }
        }
        #[cfg(not(windows))]
        command.args(args);
        if !how.no_new_window {
            // a window of its own: what it writes goes there, not into this program's output
            command.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
        }
        if let Some(file) = &how.stdout {
            command.stdout(File::create(file)?);
        }
        if let Some(file) = &how.stderr {
            command.stderr(File::create(file)?);
        }
        let child = command.spawn()?;
        let mut processes = self.processes.borrow_mut();
        processes.push(child);
        Ok(processes.len() - 1)
    }

    fn wait(&self, process: usize, ms: Option<u64>) -> bool {
        let end = ms.map(|ms| Instant::now() + Duration::from_millis(ms));
        loop {
            let ended = self.processes.borrow_mut()[process].try_wait();
            match ended {
                Ok(Some(_)) => return true,
                Err(_) => return false,
                Ok(None) if end.is_some_and(|end| Instant::now() >= end) => return false,
                Ok(None) => std::thread::sleep(Duration::from_millis(50)),
            }
        }
    }

    fn exit_code(&self, process: usize) -> Option<i64> {
        let status = self.processes.borrow_mut()[process].try_wait().ok()??;
        Some(status.code().map_or(-1, i64::from))
    }

    fn kill(&self, process: usize) {
        terminate(&mut self.processes.borrow_mut()[process]);
        // its exit code is there at once, as it was after Stop-Process
        self.wait(process, Some(5000));
    }

    fn kill_named(&self, name: &str) {
        let _ = Command::new("taskkill.exe")
            .args(["/F", "/IM", &format!("{name}.exe")])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }

    fn sleep(&self, ms: u64) {
        std::thread::sleep(Duration::from_millis(ms));
    }

    fn new_key(&self, key: &str) -> io::Result<()> {
        registry::new_key(key)
    }

    fn set_dword(&self, key: &str, name: &str, value: i32) -> io::Result<()> {
        registry::set_dword(key, name, value)
    }

    fn value_names(&self, key: &str) -> io::Result<Vec<String>> {
        registry::value_names(key)
    }

    fn run_logged(&self, program: &str, args: &[&str], log: &str) -> io::Result<i64> {
        let mut file = File::create(log)?;
        let status = Command::new(program)
            .args(args)
            .stdout(file.try_clone()?)
            .stderr(file.try_clone()?)
            .status();
        match status {
            Ok(status) => Ok(status.code().map_or(-1, i64::from)),
            Err(error) => {
                let _ = writeln!(file, "{program} : {error}");
                Err(error)
            }
        }
    }

    fn run_quiet(&self, program: &str, args: &[&str]) -> io::Result<i64> {
        let status = Command::new(program)
            .args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()?;
        Ok(status.code().map_or(-1, i64::from))
    }

    fn stop_computer(&self) {
        let _ = Command::new("shutdown.exe").args(["/s", "/f", "/t", "0"]).status();
    }
}

/// `Add-Content -Encoding utf8 -Path <folder>\trace.txt -Value "$(Get-Date -Format HH:mm:ss) <text>"`, the
/// scripts' `Trace`.
pub fn trace(system: &dyn System, folder: &str, text: &str) {
    let line = format!("{} {text}", system.clock());
    if let Err(e) = system.add_line(&join(folder, "trace.txt"), &line) {
        eprintln!("Add-Content : {}", system_message(&e));
    }
}

/// `$r | ConvertTo-Json -Depth <depth> | Set-Content -Encoding utf8 <path>`, the scripts' `Save`.
pub fn save(system: &dyn System, path: &str, value: &powershell::Ps, depth: usize) {
    if let Err(e) = system.set_content(path, &powershell::convert_to_json(value, depth)) {
        eprintln!("Set-Content : {}", system_message(&e));
    }
}

/// `Set-Content -Encoding ascii <path> <text>`: the text and a CRLF line end, each character outside ASCII a `?`.
pub fn set_content_ascii(system: &dyn System, path: &str, text: &str) -> io::Result<()> {
    let mut bytes: Vec<u8> = text
        .encode_utf16()
        .map(|unit| if unit < 0x80 { unit as u8 } else { b'?' })
        .collect();
    bytes.extend_from_slice(b"\r\n");
    system.write_bytes(path, &bytes)
}

/// The message PowerShell threw for a program of a script's line (`& program`) that did not start.
pub fn not_run(program: &str, error: &io::Error) -> String {
    if error.kind() == io::ErrorKind::NotFound {
        format!(
            "The term '{program}' is not recognized as the name of a cmdlet, function, script file, or operable \
             program. Check the spelling of the name, or if a path was included, verify that the path is correct and \
             try again."
        )
    } else {
        format!("Program '{program}.exe' failed to run: {}", system_message(error))
    }
}

#[cfg(windows)]
fn drive_format(letter: &str) -> io::Result<String> {
    use windows::core::HSTRING;
    use windows::Win32::Storage::FileSystem::GetVolumeInformationW;
    let mut name = [0u16; 261];
    // SAFETY: the root is a valid wide string and the buffer is the call's to fill, its length given by the slice.
    unsafe {
        GetVolumeInformationW(
            &HSTRING::from(format!("{letter}:\\")),
            None,
            None,
            None,
            None,
            Some(&mut name),
        )
    }
    .map_err(|e| io::Error::from_raw_os_error(e.code().0 & 0xffff))?;
    let end = name.iter().position(|&c| c == 0).unwrap_or(name.len());
    Ok(String::from_utf16_lossy(&name[..end]))
}

#[cfg(not(windows))]
fn drive_format(_letter: &str) -> io::Result<String> {
    Err(io::Error::new(io::ErrorKind::Unsupported, "drive letters are Windows'"))
}

/// One line added as `Add-Content -Encoding utf8` adds it: a BOM first in a new (or empty) file, the line, CRLF.
pub fn add_line(path: &str, line: &str) -> io::Result<()> {
    let empty = fs::metadata(path).map(|m| m.len() == 0).unwrap_or(true);
    let mut bytes = Vec::new();
    if empty {
        bytes.extend_from_slice(b"\xef\xbb\xbf");
    }
    bytes.extend_from_slice(line.as_bytes());
    bytes.extend_from_slice(b"\r\n");
    fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)?
        .write_all(&bytes)
}

/// `Stop-Process -Force`: the process ended as .NET's Process.Kill ends it, with exit code -1.
#[cfg(windows)]
fn terminate(child: &mut Child) {
    use std::os::windows::io::AsRawHandle;
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::System::Threading::TerminateProcess;
    // SAFETY: the handle is the child's own and stays open while `child` lives.
    let _ = unsafe { TerminateProcess(HANDLE(child.as_raw_handle()), u32::MAX) };
}

#[cfg(not(windows))]
fn terminate(child: &mut Child) {
    let _ = child.kill();
}

#[cfg(windows)]
fn local_clock() -> String {
    use windows::Win32::System::SystemInformation::GetLocalTime;
    // SAFETY: a plain call that returns the local time.
    let now = unsafe { GetLocalTime() };
    format!("{:02}:{:02}:{:02}", now.wHour, now.wMinute, now.wSecond)
}

#[cfg(not(windows))]
fn local_clock() -> String {
    // only Windows Sandbox runs the logon commands; elsewhere the time of day in UTC
    let seconds = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
    format!(
        "{:02}:{:02}:{:02}",
        seconds / 3600 % 24,
        seconds / 60 % 60,
        seconds % 60
    )
}

/// The registry as PowerShell's registry drives name it (`HKLM:\...`, `HKCU:\...`).
#[cfg(windows)]
mod registry {
    use std::io;

    use windows::core::{HSTRING, PWSTR};
    use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_NO_MORE_ITEMS, ERROR_SUCCESS, WIN32_ERROR};
    use windows::Win32::System::Registry::{
        RegCloseKey, RegCreateKeyW, RegDeleteTreeW, RegEnumValueW, RegOpenKeyExW, RegSetValueExW, HKEY,
        HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ, KEY_SET_VALUE, REG_DWORD,
    };

    fn split(key: &str) -> io::Result<(HKEY, &str)> {
        let upper = key.to_uppercase();
        if upper.starts_with(r"HKLM:\") {
            Ok((HKEY_LOCAL_MACHINE, &key[6..]))
        } else if upper.starts_with(r"HKCU:\") {
            Ok((HKEY_CURRENT_USER, &key[6..]))
        } else {
            Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("not a registry key: {key}"),
            ))
        }
    }

    fn check(error: WIN32_ERROR) -> io::Result<()> {
        if error == ERROR_SUCCESS {
            Ok(())
        } else {
            Err(io::Error::from_raw_os_error(error.0 as i32))
        }
    }

    /// An open key, closed when dropped.
    struct Key(HKEY);

    impl Drop for Key {
        fn drop(&mut self) {
            // SAFETY: the handle came from RegOpenKeyExW or RegCreateKeyW and is closed once.
            unsafe {
                let _ = RegCloseKey(self.0);
            }
        }
    }

    fn open(key: &str, access: windows::Win32::System::Registry::REG_SAM_FLAGS) -> io::Result<Key> {
        let (root, path) = split(key)?;
        let mut handle = HKEY::default();
        // SAFETY: the path is a valid wide string for the call and the handle is written by it.
        check(unsafe { RegOpenKeyExW(root, &HSTRING::from(path), None, access, &mut handle) })?;
        Ok(Key(handle))
    }

    pub fn new_key(key: &str) -> io::Result<()> {
        let (root, path) = split(key)?;
        let path = HSTRING::from(path);
        // SAFETY: the path is a valid wide string for the calls; the handle written is closed by Key.
        unsafe {
            let removed = RegDeleteTreeW(root, &path);
            if removed != ERROR_FILE_NOT_FOUND {
                check(removed)?;
            }
            let mut handle = HKEY::default();
            check(RegCreateKeyW(root, &path, &mut handle))?;
            drop(Key(handle));
        }
        Ok(())
    }

    pub fn set_dword(key: &str, name: &str, value: i32) -> io::Result<()> {
        let open = open(key, KEY_SET_VALUE)?;
        let bytes = value.to_le_bytes();
        // SAFETY: the key is open for setting values, the name is a valid wide string, the data is 4 bytes.
        check(unsafe { RegSetValueExW(open.0, &HSTRING::from(name), None, REG_DWORD, Some(&bytes)) })
    }

    pub fn value_names(key: &str) -> io::Result<Vec<String>> {
        let open = open(key, KEY_READ)?;
        let mut names = Vec::new();
        let mut buffer = vec![0u16; 16384];
        for index in 0.. {
            let mut length = buffer.len() as u32;
            // SAFETY: the buffer holds `length` UTF-16 units and the call writes at most that many.
            let error = unsafe {
                RegEnumValueW(
                    open.0,
                    index,
                    Some(PWSTR(buffer.as_mut_ptr())),
                    &mut length,
                    None,
                    None,
                    None,
                    None,
                )
            };
            if error == ERROR_NO_MORE_ITEMS {
                break;
            }
            check(error)?;
            names.push(String::from_utf16_lossy(&buffer[..length as usize]));
        }
        Ok(names)
    }
}

#[cfg(not(windows))]
mod registry {
    use std::io;

    fn none() -> io::Error {
        io::Error::new(io::ErrorKind::Unsupported, "the registry is Windows'")
    }

    pub fn new_key(_key: &str) -> io::Result<()> {
        Err(none())
    }

    pub fn set_dword(_key: &str, _name: &str, _value: i32) -> io::Result<()> {
        Err(none())
    }

    pub fn value_names(_key: &str) -> io::Result<Vec<String>> {
        Err(none())
    }
}

/// `if ($env:USERNAME -ne 'WDAGUtilityAccount') { 'only inside Windows Sandbox'; exit 2 }`: the exit status when
/// the logon runs anywhere but in Windows Sandbox (whose account is WDAGUtilityAccount), after saying so.
pub fn outside_sandbox(system: &dyn System, out: &mut dyn Write) -> Option<u8> {
    if system.user().to_lowercase() == "wdagutilityaccount" {
        return None;
    }
    let _ = writeln!(out, "only inside Windows Sandbox");
    Some(2)
}

/// `& "$in\tools\thoron-qa-sandbox-inside.exe" <args> *> '<log>'`, then `Stop-Computer -Force`: a command of the
/// program inside run with its output kept, and the PC shut down whatever came of it.
pub fn run_then_stop(system: &dyn System, args: &[&str], log: &str) {
    let _ = system.run_logged(&inside_program(), args, log);
    system.stop_computer();
}

/// A path inside the Sandbox under its shared folder (`C:\ThoronTest\<parts>`), written as Windows writes it on
/// every system the tests run on.
pub fn inside_path(parts: &[&str]) -> String {
    let mut path = INSIDE.to_string();
    for part in parts {
        path.push('\\');
        path.push_str(part);
    }
    path
}

/// `Join-Path <parent> <child>`: one backslash between them.
pub fn join(parent: &str, child: &str) -> String {
    let parent = parent.trim_end_matches(['\\', '/']);
    let child = child.trim_start_matches(['\\', '/']);
    format!("{parent}\\{child}")
}

/// The message of a PowerShell error that Start-Process threw for a program that did not start.
pub fn start_failed(error: &io::Error) -> String {
    format!(
        "This command cannot be run due to the error: {}.",
        system_message(error).trim_end_matches('.')
    )
}

/// Windows' own text of an error, without Rust's " (os error N)".
pub fn system_message(error: &io::Error) -> String {
    let text = error.to_string();
    match text.rfind(" (os error ") {
        Some(at) => text[..at].to_string(),
        None => text,
    }
}

/// `Get-Content <path> -Raw` of a file PowerShell reads as text (a BOM taken off); None: the file could not be
/// read (PowerShell wrote an error and went on with `$null`).
pub fn read_text(system: &dyn System, path: &str) -> Option<String> {
    let bytes = system.read(path).ok()?;
    let bytes = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&bytes);
    Some(String::from_utf8_lossy(bytes).into_owned())
}

/// `Get-Content <path>`: its lines (CRLF, LF or CR end one; the end of the file ends the last).
pub fn read_lines(system: &dyn System, path: &str) -> Option<Vec<String>> {
    let text = read_text(system, path)?;
    let mut lines: Vec<String> = text
        .replace("\r\n", "\n")
        .replace('\r', "\n")
        .split('\n')
        .map(String::from)
        .collect();
    if lines.last().is_some_and(String::is_empty) {
        lines.pop();
    }
    Some(lines)
}

/// `[int]<text>` as Windows PowerShell 5.1 converts the numbers the checks write: an empty text is 0, spaces
/// around the number are allowed, a sign, `0x` hexadecimal (read as Int32's bits), thousands' commas, and a
/// decimal or exponent number rounded half to even. Err: the message of the error PowerShell threw. (PowerShell's
/// number suffixes, such as `kb`, are not read: no check writes them.)
pub fn to_int(text: &str) -> Result<i32, String> {
    let error = |why: &str| format!("Cannot convert value \"{text}\" to type \"System.Int32\". Error: \"{why}\"");
    let wrong = || error("Input string was not in a correct format.");
    let too_big = || error("Value was either too large or too small for an Int32.");
    if text.is_empty() {
        return Ok(0);
    }
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Err(error("Index was outside the bounds of the array."));
    }
    let (negative, body) = match trimmed.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, trimmed.strip_prefix('+').unwrap_or(trimmed)),
    };
    if let Some(hex) = body.strip_prefix("0x").or_else(|| body.strip_prefix("0X")) {
        if hex.is_empty() || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(wrong());
        }
        let bits = u64::from_str_radix(hex, 16).map_err(|_| too_big())?;
        let value = u32::try_from(bits).map_err(|_| too_big())? as i32;
        return if negative {
            value.checked_neg().ok_or_else(too_big)
        } else {
            Ok(value)
        };
    }
    let body = body.replace(',', "");
    let number_like = body.bytes().any(|b| b.is_ascii_digit())
        && body
            .bytes()
            .all(|b| b.is_ascii_digit() || matches!(b, b'.' | b'e' | b'E' | b'+' | b'-'));
    if !number_like || body.starts_with(['+', '-']) {
        return Err(wrong());
    }
    let signed = if negative { format!("-{body}") } else { body };
    if let Ok(n) = signed.parse::<i64>() {
        return i32::try_from(n).map_err(|_| too_big());
    }
    let number: f64 = signed.parse().map_err(|_| wrong())?;
    let rounded = number.round_ties_even();
    if !rounded.is_finite() || rounded < i32::MIN as f64 || rounded > i32::MAX as f64 {
        return Err(too_big());
    }
    Ok(rounded as i32)
}

/// Two names in .NET's `StringComparer.OrdinalIgnoreCase` order (Get-Member's): their UTF-16 units compared, each
/// made upper case.
pub fn ordinal_ignore_case(a: &str, b: &str) -> Ordering {
    fn upper(text: &str) -> Vec<u16> {
        text.encode_utf16()
            .map(|unit| {
                let Some(c) = char::from_u32(u32::from(unit)) else {
                    return unit;
                };
                let mut up = c.to_uppercase();
                match (up.next(), up.next()) {
                    (Some(u), None) if u32::from(u) <= 0xffff => u32::from(u) as u16,
                    _ => unit,
                }
            })
            .collect()
    }
    upper(a).cmp(&upper(b))
}
