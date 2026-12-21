// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! What the Sandbox runs at logon in place of a check's PowerShell script: the parts the logon commands of
//! `thoron-qa-sandbox-inside` share. A check's configuration (.wsb) starts a command of the program inside at
//! logon ([`logon_command`]), which does what the script did, step by step, through [`System`]:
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
use thoron_qa::sandbox_install_check::INSIDE;

use crate::shared::{INSIDE_PROGRAM, TOOLS_INSIDE};

/// The program inside, where the checks copy it (`$in\tools` of the scripts).
pub fn inside_program() -> String {
    format!("{TOOLS_INSIDE}\\{INSIDE_PROGRAM}.exe")
}

/// The logon command that starts `command` of the program inside: what each check's configuration (.wsb) runs at
/// logon.
pub fn logon_command(command: &str) -> String {
    format!("{} {command}", inside_program())
}

/// What `Copy-Item`, `Expand-Archive` and others threw for a `-Path` that was `$null` (a file not found by
/// `Get-ChildItem ... | Select-Object -First 1`).
pub const NULL_PATH: &str = "Cannot bind argument to parameter 'Path' because it is null.";
/// What they threw for a `-Path` that was an empty text (`Join-Path $env:X ...` with X not set).
pub const EMPTY_PATH: &str = "Cannot bind argument to parameter 'Path' because it is an empty string.";
/// What PowerShell threw for a method called on $null (such as the shell's NameSpace of a folder it cannot open).
pub const NULL_METHOD: &str = "You cannot call a method on a null-valued expression.";

/// An item of a folder as `Get-ChildItem` sees it.
#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    pub name: String,
    /// A folder (`PSIsContainer`), a junction to one included.
    pub folder: bool,
    /// Hidden: `Get-ChildItem` without `-Force` leaves it out (a system item it lists).
    pub hidden: bool,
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
    /// The folder it starts in: Start-Process starts a program in PowerShell's location (`Set-Location`); None:
    /// where this program started, the location a script had before it set one.
    pub cwd: Option<String>,
    /// `-WindowStyle Hidden`: a console program gets no window that shows.
    pub hidden: bool,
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
    /// `Get-ChildItem <folder> -Force`: what is in it, folders first, each group in the file system's order.
    fn list(&self, folder: &str) -> io::Result<Vec<Item>>;
    /// `[Environment]::GetFolderPath(<name>)` of `MyDocuments` or `Desktop`: the folder, "" when it is not there.
    fn special_folder(&self, name: &str) -> String;
    /// A path as .NET's FullName writes it: each short (8.3) name in it, `WDAGUT~1` for one, in its long form; as
    /// it is when Windows cannot say (not there).
    fn long_path(&self, path: &str) -> String;
    /// `New-Item -ItemType Directory -Force <path>`: the folder and those above it made.
    fn make_dirs(&self, path: &str) -> io::Result<()>;
    /// `Move-Item <from> <to>`: moved into `to` when that is a folder, else renamed to it.
    fn move_item(&self, from: &str, to: &str) -> io::Result<()>;
    /// `Expand-Archive -Path <zip> -DestinationPath <folder>`. Err: the message of what it threw.
    fn expand_archive(&self, zip: &str, folder: &str) -> Result<(), String>;
    /// `Copy-Item <from> <to>`: a file copied to a file.
    fn copy(&self, from: &str, to: &str) -> io::Result<()>;
    /// `Copy-Item <from> <to> -Recurse`: a folder copied as `to` when nothing is there, else into it (as
    /// `to\<from's name>`), measured.
    fn copy_tree(&self, from: &str, to: &str) -> io::Result<()>;
    /// `Get-Location` before a script set one: the folder this program started in.
    fn location(&self) -> String;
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
    /// `$p.Id`: the process id of a process started here.
    fn process_id(&self, process: usize) -> u32;
    /// `Stop-Process -Id $p.Id -Force`.
    fn kill(&self, process: usize);
    /// `Get-Process <name> -ErrorAction SilentlyContinue | Stop-Process -Force`: every process of that name ended.
    fn kill_named(&self, name: &str);
    /// `[bool](Get-Process <name> -ErrorAction SilentlyContinue)`: a process of that name runs.
    fn running(&self, name: &str) -> bool;
    /// The `MainWindowHandle` of each process of that name that has one (its first visible top-level window
    /// with no owner, as .NET finds it).
    fn main_windows(&self, name: &str) -> Vec<isize>;
    /// `(Get-Process -Id <pid> -ErrorAction SilentlyContinue).MainWindowHandle` of each of these processes that
    /// has one.
    fn main_windows_of(&self, pids: &[u32]) -> Vec<isize>;
    /// `(Get-Item <path>).VersionInfo.FileVersion`: the FileVersion text of a program's version resource ("" for a
    /// resource without one). None ($null): the file is not there (Get-Item wrote its error and gave nothing) or
    /// has no version resource.
    fn file_version(&self, path: &str) -> Option<String>;
    /// `$process.CloseMainWindow()`: WM_CLOSE posted to the window, unless it is disabled.
    fn close_window(&self, window: isize);
    /// `Get-Process`: each process's id with the path of its program (`$_.Path`; "" when it cannot be read).
    fn processes(&self) -> Vec<(u32, String)>;
    /// The first visible dialog (window class #32770) of a process, in Windows' order of top-level windows.
    fn find_dialog(&self, pid: u32) -> Option<isize>;
    /// A task dialog's button pressed by its ID: TDM_CLICK_BUTTON sent to it.
    fn click(&self, dialog: isize, button: i32);
    /// `Get-Process <name> -ErrorAction SilentlyContinue | ForEach-Object { $_.Id }`: the ids of the processes of
    /// that name.
    fn pids(&self, name: &str) -> Vec<u32>;
    /// `Get-Process`: each process's Id and Name (its program's file name without .exe; Idle for process 0).
    fn process_names(&self) -> Vec<(u32, String)>;
    /// `[System.Net.Dns]::GetHostAddresses(<host>)` gave addresses (it threw when there were none).
    fn resolves(&self, host: &str) -> bool;
    /// Whether Windows' display language reads right to left (its locale's LOCALE_IREADINGLAYOUT is 1): Windows
    /// then mirrors dialogs, and a dialog's first button is on the right.
    fn right_to_left(&self) -> bool;
    /// The first visible dialog (window class #32770) of one of these processes that has a control with this ID
    /// (GetDlgItem), in Windows' order of top-level windows.
    fn find_dialog_with(&self, pids: &[u32], item: i32) -> Option<isize>;
    /// WM_SETTEXT sent to a dialog's control: its text set.
    fn set_item_text(&self, dialog: isize, item: i32, text: &str);
    /// A dialog's button pressed: WM_COMMAND with the button's ID (and its window) posted to the dialog.
    fn press(&self, dialog: isize, item: i32);
    /// `Remove-Item <path> -Force -ErrorAction SilentlyContinue`: a file deleted when it is there.
    fn remove_file(&self, path: &str);
    /// A page at http://127.0.0.1:<port>/ that writes the Cookie header of each request it gets into `file` as
    /// `Set-Content -Encoding utf8` writes it, then answers "seen", until [`System::stop_pages`]. One that cannot
    /// listen gives up without a word, as the hidden PowerShell that served it did.
    fn record_cookies(&self, port: u16, file: &str);
    /// The pages of [`System::record_cookies`] stopped.
    fn stop_pages(&self);
    /// `Invoke-WebRequest -UseBasicParsing -Method Put <url> | Out-Null`. Err: the message of what it threw.
    fn http_put(&self, url: &str, seconds: f64) -> Result<(), String>;
    /// `Invoke-WebRequest -UseBasicParsing <url> -OutFile <file>`. Err: the words of what threw (Windows' own
    /// words for the download's error, not those of Invoke-WebRequest).
    fn download(&self, url: &str, file: &str) -> Result<(), String>;
    /// `"$((Get-ItemProperty <key> -ErrorAction SilentlyContinue).<name>)"`: a registry value as PowerShell writes
    /// it in a text ([`registry_value_text`]); "" when the key or the value is not there.
    fn registry_text(&self, key: &str, name: &str) -> String;
    /// `Invoke-RestMethod <url> -TimeoutSec <seconds>`: the JSON it got. Err: the words of what it threw.
    fn rest_json(&self, url: &str, seconds: f64) -> Result<thoron_common::pyjson::Value, String>;
    /// The scripts' DevTools exchange: a ClientWebSocket connected to a DevTools socket and one text message sent
    /// (10 s each), and the first message it answers read into a buffer of `buffer` bytes, waited for up to
    /// `seconds`. Err: the words of what threw ([`SOCKET_FAILED`]).
    fn devtools_message(&self, socket: &str, message: &str, buffer: usize, seconds: f64) -> Result<String, String>;
    /// `Get-CimInstance Win32_Process`: the id and command line of each process of that program (`Name`, such as
    /// thoron.exe, case ignored); "" for a command line that cannot be read.
    fn command_lines(&self, name: &str) -> Vec<(u32, String)>;
    /// `Get-CimInstance Win32_Process`: each process's id, `Name` (its program's file name; System Idle Process for
    /// process 0) and command line ("" when it cannot be read), in Windows' order.
    fn cim_processes(&self) -> Vec<(u32, String, String)>;
    /// `@((Get-Process -Id <pid>).Modules) | ForEach-Object { $_.FileName }`: the files of the modules a process has
    /// loaded; none when they cannot be read (PowerShell then gave $null without a word, measured).
    fn modules(&self, pid: u32) -> Vec<String>;
    /// `Get-ScheduledTaskInfo -TaskName <name> -ErrorAction SilentlyContinue`: its `LastTaskResult` (a UInt32) and
    /// `"$($info.LastRunTime)"` (local time, MM/dd/yyyy HH:mm:ss; measured the same as Task Scheduler's own). None:
    /// no task of that name in Task Scheduler's root folder.
    fn task_info(&self, name: &str) -> Option<(i64, String)>;
    /// `Set-ScheduledTask -TaskName <name> -Action (New-ScheduledTaskAction -Execute <program>) -ErrorAction Stop`,
    /// then `Disable-ScheduledTask -TaskName <name> -ErrorAction Stop`: the task runs another program and is off.
    /// Err: the words of what threw.
    fn switch_task_off(&self, name: &str, program: &str) -> Result<(), String>;
    /// `$item.Length` of a file `Get-ChildItem` listed: its size. None for a folder, which has no Length.
    fn file_size(&self, path: &str) -> Option<u64>;
    /// `& program args 2>&1`: the program run and waited for; what it wrote to its output and its errors, in the
    /// order written. Err: it could not start.
    fn run_merged(&self, program: &str, args: &[&str]) -> io::Result<Vec<u8>>;
    /// `[System.Windows.Forms.SendKeys]::SendWait(<keys>)`: the keys typed into the window in front
    /// ([`key_strokes`]). Err: keys it cannot type.
    fn send_keys(&self, keys: &str) -> Result<(), String>;
    /// `(Invoke-WebRequest <url> -UseBasicParsing -TimeoutSec <seconds>).StatusCode` over HTTPS, redirects
    /// followed: the status, whatever it is. Err: the words of what threw when no answer came.
    fn https_status(&self, url: &str, seconds: f64) -> Result<u16, String>;
    /// `(Invoke-WebRequest -UseBasicParsing <url> -TimeoutSec <seconds>).Content` over HTTPS: the answer's text
    /// (read as UTF-8). Err: the words of what threw ([`web_error`], [`web_failure`]).
    fn web_text(&self, url: &str, seconds: f64) -> Result<String, String>;
    /// `Start-Sleep -Milliseconds <ms>`.
    fn sleep(&self, ms: u64);
    /// `New-Item -Path <key> -Force`: the registry key made, or emptied of its values and subkeys.
    fn new_key(&self, key: &str) -> io::Result<()>;
    /// `New-ItemProperty -Path <key> -Name <name> -Value <value> -PropertyType DWord -Force`.
    fn set_dword(&self, key: &str, name: &str, value: i32) -> io::Result<()>;
    /// The names of a registry key's values, as the registry lists them.
    fn value_names(&self, key: &str) -> io::Result<Vec<String>>;
    /// `Get-ChildItem <key>`: the names of a registry key's subkeys, as the registry lists them.
    fn subkeys(&self, key: &str) -> io::Result<Vec<String>>;
    /// `[System.Security.Principal.WindowsIdentity]::GetCurrent().User.Value`: the account's SID ("" when Windows
    /// cannot say).
    fn user_sid(&self) -> String;
    /// `$shell = New-Object -ComObject Shell.Application; $shell.NameSpace(<folder>).CopyHere($shell.NameSpace(<zip>)
    /// .Items(), 16 + 4)`: what is in a zip copied into a folder by the shell's own zip folder (Extract All), no
    /// question asked and no progress shown; the shell may go on copying after it returned. Err: the words of what
    /// threw ([`NULL_METHOD`] for a folder or zip the shell cannot open).
    fn shell_copy_here(&self, zip: &str, folder: &str) -> Result<(), String>;
    /// `Remove-Item <path> -Recurse -Force -ErrorAction SilentlyContinue`: a folder and all in it deleted, read-only
    /// files too, as far as they can be.
    fn remove_tree(&self, path: &str);
    /// `& program args *> log`: the program run and waited for, all it writes kept in `log`; its exit code. Err:
    /// it could not start (PowerShell wrote that into the log too, and went on).
    fn run_logged(&self, program: &str, args: &[&str], log: &str) -> io::Result<i64>;
    /// `$null = & program args 2>&1`: the program run and waited for, what it writes thrown away; its exit code
    /// (`$LASTEXITCODE`). Err: it could not start.
    fn run_quiet(&self, program: &str, args: &[&str]) -> io::Result<i64>;
    /// `& program args 2>$null`: the program run and waited for; the bytes of its output (its errors thrown away).
    /// Err: it could not start.
    fn run_output(&self, program: &str, args: &[&str]) -> io::Result<Vec<u8>>;
    /// `Set-Date -Adjust`: Windows' clock moved by `seconds` (SetSystemTime; ROADMAP P3.32). Only in the Sandbox.
    fn move_clock(&self, seconds: i64) -> io::Result<()>;
    /// The cost of the computer's connection as Windows' network list gives it to Chromium and ThoronSetup
    /// (`INetworkCostManager::GetCost` with no address, NLM_CONNECTION_COST_* flags); None when it cannot be asked.
    fn network_cost(&self) -> Option<u32>;
    /// The app menu of the processes named `name` read by UI Automation, up to MENU_TRIES times, as a person
    /// opens it (ROADMAP P3.33): the names of the buttons pressed to open it, its items, and what stopped a read.
    fn app_menu(&self, name: &str) -> (Vec<String>, Vec<String>, Vec<String>);
    /// The file at `path` opened and kept open until [`System::let_go`], shared for reading only, so that nothing
    /// can write, rename or delete it, nor the folder that holds it (ROADMAP P3.27).
    fn hold(&self, path: &str) -> io::Result<()>;
    /// Every file [`System::hold`] keeps open closed.
    fn let_go(&self);
    /// `Stop-Computer -Force`: the PC shut down, programs that still run closed.
    fn stop_computer(&self);
}

/// The system itself.
#[derive(Default)]
pub struct Real {
    processes: RefCell<Vec<Child>>,
    /// Set to stop the pages of `record_cookies`.
    pages_stop: std::sync::Arc<std::sync::atomic::AtomicBool>,
    /// The files [`System::hold`] keeps open.
    held: RefCell<Vec<fs::File>>,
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

    fn list(&self, folder: &str) -> io::Result<Vec<Item>> {
        let mut found = Vec::new();
        for entry in fs::read_dir(folder)? {
            let entry = entry?;
            let (folder, hidden) = kind(&entry.metadata()?);
            found.push(Item {
                name: entry.file_name().to_string_lossy().into_owned(),
                folder,
                hidden,
            });
        }
        // NTFS keeps a folder's names in the order of their capitals; PowerShell 5.1 lists the folders first
        found.sort_by_key(|item| (!item.folder, item.name.to_uppercase()));
        Ok(found)
    }

    fn special_folder(&self, name: &str) -> String {
        special_folder(name)
    }

    fn long_path(&self, path: &str) -> String {
        native::long_path(path).unwrap_or_else(|| path.to_string())
    }

    fn make_dirs(&self, path: &str) -> io::Result<()> {
        fs::create_dir_all(path)
    }

    fn move_item(&self, from: &str, to: &str) -> io::Result<()> {
        let into = std::path::Path::new(to);
        if into.is_dir() {
            let name = std::path::Path::new(from).file_name().unwrap_or_default();
            return fs::rename(from, into.join(name));
        }
        fs::rename(from, to)
    }

    fn expand_archive(&self, zip: &str, folder: &str) -> Result<(), String> {
        expand_archive(zip, folder)
    }

    fn copy(&self, from: &str, to: &str) -> io::Result<()> {
        fs::copy(from, to).map(|_| ())
    }

    fn copy_tree(&self, from: &str, to: &str) -> io::Result<()> {
        let source = std::path::Path::new(from);
        fs::metadata(source)?;
        let target = if std::path::Path::new(to).is_dir() {
            std::path::Path::new(to).join(source.file_name().unwrap_or_default())
        } else {
            std::path::PathBuf::from(to)
        };
        copy_folder(source, &target)
    }

    fn location(&self) -> String {
        std::env::current_dir()
            .map(|dir| dir.to_string_lossy().into_owned())
            .unwrap_or_default()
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
            if how.hidden {
                const CREATE_NO_WINDOW: u32 = 0x0800_0000;
                command.creation_flags(CREATE_NO_WINDOW);
            } else if !how.no_new_window {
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
        if let Some(dir) = &how.cwd {
            command.current_dir(dir);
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

    fn running(&self, name: &str) -> bool {
        !native::processes_named(name).is_empty()
    }

    fn main_windows(&self, name: &str) -> Vec<isize> {
        native::main_windows(&native::processes_named(name))
    }

    fn main_windows_of(&self, pids: &[u32]) -> Vec<isize> {
        native::main_windows(pids)
    }

    fn file_version(&self, path: &str) -> Option<String> {
        let path = std::path::Path::new(path);
        if !path.exists() {
            return None;
        }
        crate::sandbox_browser_update_check::version_resource(path, "FileVersion")
    }

    fn close_window(&self, window: isize) {
        native::close_window(window);
    }

    fn processes(&self) -> Vec<(u32, String)> {
        native::processes()
    }

    fn find_dialog(&self, pid: u32) -> Option<isize> {
        native::find_dialog(pid)
    }

    fn click(&self, dialog: isize, button: i32) {
        native::click(dialog, button);
    }

    fn pids(&self, name: &str) -> Vec<u32> {
        native::processes_named(name)
    }

    fn process_names(&self) -> Vec<(u32, String)> {
        native::process_names()
    }

    fn resolves(&self, host: &str) -> bool {
        use std::net::ToSocketAddrs;
        (host, 0)
            .to_socket_addrs()
            .is_ok_and(|mut found| found.next().is_some())
    }

    fn right_to_left(&self) -> bool {
        native::right_to_left()
    }

    fn find_dialog_with(&self, pids: &[u32], item: i32) -> Option<isize> {
        native::find_dialog_with(pids, item)
    }

    fn set_item_text(&self, dialog: isize, item: i32, text: &str) {
        native::set_item_text(dialog, item, text);
    }

    fn press(&self, dialog: isize, item: i32) {
        native::press(dialog, item);
    }

    fn remove_file(&self, path: &str) {
        let _ = fs::remove_file(path);
    }

    fn process_id(&self, process: usize) -> u32 {
        self.processes.borrow()[process].id()
    }

    fn record_cookies(&self, port: u16, file: &str) {
        let stop = self.pages_stop.clone();
        let file = file.to_string();
        std::thread::spawn(move || {
            if let Err(e) = cookie_page(port, &file, &stop) {
                eprintln!("the page on port {port} did not start: {}", system_message(&e));
            }
        });
    }

    fn stop_pages(&self) {
        self.pages_stop.store(true, std::sync::atomic::Ordering::SeqCst);
    }

    fn http_put(&self, url: &str, seconds: f64) -> Result<(), String> {
        match thoron_qa::http::fetch("PUT", url, None, &[], seconds) {
            Ok(reply) if reply.status < 400 => Ok(()),
            Ok(reply) => Err(web_error(reply.status, &reply.reason, &reply.body)),
            Err(e) => Err(web_failure(&e.to_string())),
        }
    }

    fn download(&self, url: &str, file: &str) -> Result<(), String> {
        native::download(url, file)
    }

    fn registry_text(&self, key: &str, name: &str) -> String {
        registry::text(key, name).unwrap_or_default()
    }

    fn rest_json(&self, url: &str, seconds: f64) -> Result<thoron_common::pyjson::Value, String> {
        thoron_qa::http::get_json(url, seconds).map_err(|e| web_failure(&e.to_string()))
    }

    fn devtools_message(&self, socket: &str, message: &str, buffer: usize, seconds: f64) -> Result<String, String> {
        let failed = |_| SOCKET_FAILED.to_string();
        let mut ws = thoron_qa::cdp::WebSocket::with_timeout(socket, 10.0).map_err(failed)?;
        ws.send(message).map_err(failed)?;
        ws.set_timeout(Some(seconds)).map_err(failed)?;
        let text = ws.recv().map_err(failed)?;
        ws.close();
        Ok(first_bytes(&text, buffer))
    }

    fn command_lines(&self, name: &str) -> Vec<(u32, String)> {
        native::command_lines(name)
    }

    fn cim_processes(&self) -> Vec<(u32, String, String)> {
        native::cim_processes()
    }

    fn modules(&self, pid: u32) -> Vec<String> {
        native::modules(pid)
    }

    fn task_info(&self, name: &str) -> Option<(i64, String)> {
        native::task_info(name)
    }

    fn switch_task_off(&self, name: &str, program: &str) -> Result<(), String> {
        native::switch_task_off(name, program)
    }

    fn file_size(&self, path: &str) -> Option<u64> {
        // the item itself, as FileInfo reads it (a link is not followed)
        fs::symlink_metadata(path)
            .ok()
            .filter(|meta| !meta.is_dir())
            .map(|meta| meta.len())
    }

    fn run_merged(&self, program: &str, args: &[&str]) -> io::Result<Vec<u8>> {
        // both streams into one file, through two handles of it: what is written lands in the order written
        let file = std::env::temp_dir().join(format!("thoron-inside-{}-{}.txt", std::process::id(), self.now_ms()));
        let out = fs::OpenOptions::new().write(true).create_new(true).open(&file)?;
        let mut command = Command::new(program);
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            // PowerShell passes each argument as it is when it holds no space or is quoted already
            if !args.is_empty() {
                command.raw_arg(args.join(" "));
            }
        }
        #[cfg(not(windows))]
        command.args(args);
        let ran = command
            .stdin(Stdio::null())
            .stderr(out.try_clone()?)
            .stdout(out)
            .status();
        let bytes = fs::read(&file);
        let _ = fs::remove_file(&file);
        ran?;
        bytes
    }

    fn send_keys(&self, keys: &str) -> Result<(), String> {
        native::send_input(&key_strokes(keys)?)
    }

    fn web_text(&self, url: &str, seconds: f64) -> Result<String, String> {
        match thoron_qa_adblock_lists::https::get(url, "Mozilla/5.0", &[], seconds, WEB_TEXT_LIMIT) {
            Ok(answer) if answer.status < 400 => {
                let body = answer.body.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&answer.body);
                Ok(String::from_utf8_lossy(body).into_owned())
            }
            Ok(answer) => Err(web_error(
                answer.status,
                thoron_qa::http::reason(answer.status),
                &answer.body,
            )),
            Err(e) => Err(web_failure(&e.to_string())),
        }
    }

    fn https_status(&self, url: &str, seconds: f64) -> Result<u16, String> {
        // WinHTTP, Windows' own client, as the workspace's HTTPS GET makes it (no body is read)
        thoron_qa_adblock_lists::https::get(url, "Mozilla/5.0", &[], seconds, 0)
            .map(|answer| answer.status)
            .map_err(|e| web_failure(&e.to_string()))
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

    fn subkeys(&self, key: &str) -> io::Result<Vec<String>> {
        registry::subkeys(key)
    }

    fn user_sid(&self) -> String {
        native::user_sid()
    }

    fn shell_copy_here(&self, zip: &str, folder: &str) -> Result<(), String> {
        // the script's next steps wait up to 125 s for the copy: the shell's thread is served that long
        native::shell_copy_here(zip, folder, std::time::Duration::from_secs(130))
    }

    fn remove_tree(&self, path: &str) {
        remove_tree(std::path::Path::new(path));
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

    fn run_output(&self, program: &str, args: &[&str]) -> io::Result<Vec<u8>> {
        let done = Command::new(program)
            .args(args)
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .output()?;
        Ok(done.stdout)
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

    fn move_clock(&self, seconds: i64) -> io::Result<()> {
        native::move_clock(seconds)
    }

    fn hold(&self, path: &str) -> io::Result<()> {
        let mut open = fs::OpenOptions::new();
        open.read(true);
        // FILE_SHARE_READ only: no write, rename or delete while it is held
        #[cfg(windows)]
        std::os::windows::fs::OpenOptionsExt::share_mode(&mut open, 1);
        self.held.borrow_mut().push(open.open(path)?);
        Ok(())
    }

    fn let_go(&self) {
        self.held.borrow_mut().clear();
    }

    fn network_cost(&self) -> Option<u32> {
        native::network_cost()
    }

    fn app_menu(&self, name: &str) -> (Vec<String>, Vec<String>, Vec<String>) {
        use thoron_qa::about_updater_states_check::{app_menu, MENU_TRIES};
        let (mut pressed_on, mut items, mut notes) = (Vec::new(), Vec::new(), Vec::new());
        for attempt in 1..=MENU_TRIES {
            let pids = self.pids(name);
            for &pid in &pids {
                if let Some(found) = app_menu(pid, &mut pressed_on, &mut notes) {
                    items = found;
                    break;
                }
            }
            if !items.is_empty() {
                break;
            }
            notes.push(format!("try {attempt}: {} process(es), no app menu read", pids.len()));
            if attempt < MENU_TRIES {
                self.sleep(5000);
            }
        }
        // a button pressed on several tries is named once
        pressed_on.dedup();
        (pressed_on, items, notes)
    }

    fn stop_computer(&self) {
        let _ = Command::new("shutdown.exe").args(["/s", "/f", "/t", "0"]).status();
    }
}

/// What PowerShell gave when a task of the scripts' ClientWebSocket failed: `.Wait()` threw .NET's
/// AggregateException (its known words, not measured).
pub const SOCKET_FAILED: &str = "Exception calling \"Wait\" with \"1\" argument(s): \"One or more errors occurred.\"";
/// What it gave for a page with no DevTools socket: `[Uri]$null` handed to ConnectAsync (.NET's known words).
pub const NO_SOCKET: &str =
    "Exception calling \"ConnectAsync\" with \"2\" argument(s): \"Value cannot be null.\r\nParameter name: uri\"";
/// The bytes of a message the scripts' ClientWebSocket read at most: its buffer.
pub const SOCKET_BUFFER: usize = 65536;

/// The logon's desktop: UI Automation's, or, when it could not be had, one whose root is that failure (the
/// script's `[AutomationElement]::RootElement` threw where it was first used).
#[cfg(windows)]
pub enum Screen {
    Com(thoron_qa::uia::com::ComDesktop),
    Broken(thoron_qa::uia::Failure),
}

#[cfg(windows)]
impl thoron_qa::uia::Desktop for Screen {
    type Element = thoron_qa::uia::com::ComElement;

    fn root(&self) -> Result<Self::Element, thoron_qa::uia::Failure> {
        match self {
            Screen::Com(desktop) => desktop.root(),
            Screen::Broken(failure) => Err(failure.clone()),
        }
    }

    fn window_element(&self, window: isize) -> Result<Self::Element, thoron_qa::uia::Failure> {
        match self {
            Screen::Com(desktop) => desktop.window_element(window),
            Screen::Broken(failure) => Err(failure.clone()),
        }
    }

    fn pids(&self, name: &str) -> std::collections::HashSet<u32> {
        match self {
            Screen::Com(desktop) => desktop.pids(name),
            Screen::Broken(_) => Real::default().pids(name).into_iter().collect(),
        }
    }

    fn enter(&self) -> Result<(), thoron_qa::uia::Failure> {
        match self {
            Screen::Com(desktop) => desktop.enter(),
            Screen::Broken(failure) => Err(failure.clone()),
        }
    }

    fn sleep(&self, seconds: f64) {
        thoron_qa::py::sleep(seconds);
    }

    fn now(&self) -> f64 {
        thoron_qa::py::monotonic()
    }
}

/// The logon's desktop: UI Automation's, or a broken one when UI Automation could not be had.
#[cfg(windows)]
pub fn screen() -> Screen {
    match thoron_qa::uia::com::ComDesktop::new() {
        Ok(desktop) => Screen::Com(desktop),
        Err(failure) => Screen::Broken(failure),
    }
}

/// The most of a page's text [`System::web_text`] reads.
pub const WEB_TEXT_LIMIT: usize = 16 << 20;

/// `Get-ChildItem -Recurse <folder>` (without -Force) as Windows PowerShell 5.1 walks it (measured): the items of a
/// folder (its folders first), then those of each of its folders in turn; hidden ones are left out and not gone
/// into. Each item with its full path; none from a folder that cannot be read.
pub fn walk(system: &dyn System, folder: &str) -> Vec<(String, Item)> {
    let mut found = Vec::new();
    walk_into(system, folder, &mut found);
    found
}

fn walk_into(system: &dyn System, folder: &str, found: &mut Vec<(String, Item)>) {
    let Ok(items) = system.list(folder) else {
        return;
    };
    let shown: Vec<Item> = items.into_iter().filter(|item| !item.hidden).collect();
    for item in &shown {
        found.push((join(folder, &item.name), item.clone()));
    }
    for item in shown.iter().filter(|item| item.folder) {
        walk_into(system, &join(folder, &item.name), found);
    }
}

/// The scripts' `Tabs`: DevTools' targets of type page on that port (case ignored, as -eq compares), none when
/// the list could not be read (`Invoke-RestMethod ... -TimeoutSec 10` threw).
pub fn page_tabs(system: &dyn System, port: u16) -> Vec<thoron_common::pyjson::Value> {
    targets(system, port).map(pages_of).unwrap_or_default()
}

/// `@(Invoke-RestMethod http://127.0.0.1:<port>/json/list -TimeoutSec 10)`: every DevTools target on that port.
/// Err: the words of what it threw.
pub fn targets(system: &dyn System, port: u16) -> Result<Vec<thoron_common::pyjson::Value>, String> {
    Ok(
        match system
            .rest_json(&format!("http://127.0.0.1:{port}/json/list"), 10.0)?
            .try_list()
        {
            Ok(targets) => targets,
            Err(thoron_common::pyjson::Value::Null) => Vec::new(),
            Err(one) => vec![one],
        },
    )
}

/// `Where-Object { $_.type -eq 'page' }` (case ignored).
pub fn pages_of(targets: Vec<thoron_common::pyjson::Value>) -> Vec<thoron_common::pyjson::Value> {
    targets
        .into_iter()
        .filter(|t| {
            t.get("type")
                .and_then(thoron_common::pyjson::Value::as_str)
                .is_some_and(|kind| kind.eq_ignore_ascii_case("page"))
        })
        .collect()
}

/// `Get-CimInstance Win32_Process | Where-Object { $_.Name -eq <name> -and $_.CommandLine -like '*<part>*' }`:
/// the ids of the processes of that program whose command line holds `part` (case ignored).
pub fn command_pids(system: &dyn System, name: &str, part: &str) -> Vec<u32> {
    let part = part.to_lowercase();
    system
        .command_lines(name)
        .into_iter()
        .filter(|(_, line)| line.to_lowercase().contains(&part))
        .map(|(pid, _)| pid)
        .collect()
}

/// The scripts' `Inside`: `(& thoron-qa-sandbox-inside.exe <args> 2>&1 | Out-String).Trim()`, what it wrote
/// (output and errors) as one text, trimmed. On purpose unlike the scripts: a line it wrote to its errors is kept
/// as written, where PowerShell wrapped it in its own error text. Err: it could not start.
pub fn run_inside(system: &dyn System, args: &[&str]) -> Result<powershell::Ps, String> {
    let program = inside_program();
    let bytes = system.run_merged(&program, args).map_err(|e| not_run(&program, &e))?;
    let lines = lines_of(&console_text(&bytes));
    Ok(powershell::Ps::Str(lines.join("\r\n").trim().to_string()))
}

/// `"$($tab.url)"`.
pub fn url_text(tab: &thoron_common::pyjson::Value) -> String {
    ps_of_json(tab.get("url").unwrap_or(&thoron_common::pyjson::Value::Null)).text()
}

/// `$tabs | Where-Object { $_.url -like '<start>*' } | Select-Object -First 1` (case ignored).
pub fn tab_like<'a>(tabs: &'a [thoron_common::pyjson::Value], start: &str) -> Option<&'a thoron_common::pyjson::Value> {
    let start = start.to_lowercase();
    tabs.iter().find(|t| url_text(t).to_lowercase().starts_with(&start))
}

/// `@($tabs | ForEach-Object { $_.url })`: each tab's address as ConvertFrom-Json gave it (measured: a missing
/// one is kept as $null).
pub fn tab_urls(tabs: &[thoron_common::pyjson::Value]) -> powershell::Ps {
    powershell::Ps::List(
        tabs.iter()
            .map(|t| ps_of_json(t.get("url").unwrap_or(&thoron_common::pyjson::Value::Null)))
            .collect(),
    )
}

/// The scripts' `Cdp`: one DevTools call in a tab through its socket, its message written as `ConvertTo-Json
/// -Compress` writes it; the answer as DevTools sent it (its JSON text), at most `buffer` bytes of it, waited
/// for up to `seconds`. Err: what threw ([`NO_SOCKET`] for a tab without a socket).
pub fn cdp(
    system: &dyn System,
    tab: &thoron_common::pyjson::Value,
    method: &str,
    params: thoron_common::pyjson::Value,
    buffer: usize,
    seconds: f64,
) -> Result<String, String> {
    let socket = match tab.get("webSocketDebuggerUrl") {
        None | Some(thoron_common::pyjson::Value::Null) => return Err(NO_SOCKET.into()),
        Some(url) => ps_of_json(url).text(),
    };
    system.devtools_message(&socket, &cdp_message(method, &params), buffer, seconds)
}

/// The order Windows PowerShell 5.1 gave the keys of each `@{}` the scripts' Cdp wrote (a Hashtable keeps its
/// hash order, measured): `@{ id = 1; method; params }` and each set of parameters the checks send.
const HASH_ORDERS: &[&[&str]] = &[
    &["method", "params", "id"],
    &["expression", "returnByValue"],
    &["returnByValue", "awaitPromise", "expression"],
    &["url"],
    &["value", "name", "domain", "path", "secure", "httpOnly", "expires"],
];

/// `@{ id = 1; method = $method; params = $params } | ConvertTo-Json -Compress -Depth 6`, the message the scripts'
/// Cdp sent (as UTF-8, so a lone surrogate went as U+FFFD).
pub fn cdp_message(method: &str, params: &thoron_common::pyjson::Value) -> String {
    let message = powershell::Ps::Object(vec![
        ("id".into(), powershell::Ps::Int(1)),
        ("method".into(), powershell::Ps::Str(method.into())),
        ("params".into(), in_hash_order(ps_of_json(params))),
    ]);
    powershell::convert_to_json_compressed(&in_hash_order(message), 6)
}

/// A map's keys in the order [`HASH_ORDERS`] holds for its set of keys (kept as they are for another set).
fn in_hash_order(value: powershell::Ps) -> powershell::Ps {
    let powershell::Ps::Object(mut pairs) = value else {
        return value;
    };
    let order = HASH_ORDERS
        .iter()
        .find(|order| order.len() == pairs.len() && pairs.iter().all(|(k, _)| order.contains(&k.as_str())));
    if let Some(order) = order {
        pairs.sort_by_key(|(k, _)| order.iter().position(|o| o == k));
    }
    powershell::Ps::Object(pairs)
}

/// The scripts' `Evaluate`: Runtime.evaluate in a tab (a promise waited for), through [`cdp`] with that buffer and
/// wait, and the value of the answer as ConvertFrom-Json gives it ([`answer_value`]). Err: what threw.
pub fn evaluate(
    system: &dyn System,
    tab: &thoron_common::pyjson::Value,
    expression: &str,
    buffer: usize,
    seconds: f64,
) -> Result<powershell::Ps, String> {
    let params = thoron_common::py_json!({"expression": expression, "returnByValue": true, "awaitPromise": true});
    let text = cdp(system, tab, "Runtime.evaluate", params, buffer, seconds)?;
    Ok(answer_value(&text))
}

/// `(($text | ConvertFrom-Json).result.result.value)`, or the text itself when ConvertFrom-Json threw (an empty
/// text gives $null).
pub fn answer_value(text: &str) -> powershell::Ps {
    match powershell::convert_from_json(text) {
        Ok(reply) => reply
            .get("result")
            .and_then(|r| r.get("result"))
            .and_then(|r| r.get("value"))
            .cloned()
            .unwrap_or(powershell::Ps::Null),
        Err(_) => powershell::Ps::Str(text.to_string()),
    }
}

/// The keys SendKeys types for these: `%`, `^` and `+` hold Alt, Ctrl and Shift for the next key; `{ENTER}` (or
/// `~`), `{ESC}` and `{TAB}`; a letter (a capital one with Shift) or a digit. Each is a virtual key pressed
/// (false) or let go (true). Err: keys SendKeys would read otherwise, which no script sends.
pub fn key_strokes(keys: &str) -> Result<Vec<(u16, bool)>, String> {
    const SHIFT: u16 = 0x10;
    let mut out = Vec::new();
    let mut held: Vec<u16> = Vec::new();
    let mut chars = keys.chars().peekable();
    while let Some(c) = chars.next() {
        let mut shift = false;
        let key = match c {
            '%' => {
                held.push(0x12);
                continue;
            }
            '^' => {
                held.push(0x11);
                continue;
            }
            '+' => {
                held.push(SHIFT);
                continue;
            }
            '~' => 0x0D,
            '{' => {
                let mut name = String::new();
                for c in chars.by_ref() {
                    if c == '}' {
                        break;
                    }
                    name.push(c);
                }
                match name.to_uppercase().as_str() {
                    "ENTER" => 0x0D,
                    "ESC" | "ESCAPE" => 0x1B,
                    "TAB" => 0x09,
                    _ => return Err(format!("Keyword \"{name}\" is not valid.")),
                }
            }
            'a'..='z' | '0'..='9' => c.to_ascii_uppercase() as u16,
            'A'..='Z' => {
                shift = true;
                c as u16
            }
            _ => return Err(format!("keys this program does not type: {keys}")),
        };
        if shift && !held.contains(&SHIFT) {
            held.push(SHIFT);
        }
        out.extend(held.iter().map(|vk| (*vk, false)));
        out.push((key, false));
        out.push((key, true));
        out.extend(held.iter().rev().map(|vk| (*vk, true)));
        held.clear();
    }
    Ok(out)
}

/// `[Text.Encoding]::UTF8.GetString($buffer, 0, $count)` of a text cut to its first `most` bytes.
pub fn first_bytes(text: &str, most: usize) -> String {
    let bytes = text.as_bytes();
    String::from_utf8_lossy(&bytes[..bytes.len().min(most)]).into_owned()
}

/// A registry value of this type (REG_SZ is 1) as `"$(...)"` writes what .NET's RegistryKey gave for it: a text as
/// it is, REG_EXPAND_SZ with its `%variables%` filled in, REG_DWORD and REG_QWORD as signed numbers, the texts of
/// REG_MULTI_SZ and the bytes of any other type joined by spaces.
pub fn registry_value_text(kind: u32, data: &[u8]) -> String {
    let units = || -> Vec<u16> { data.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect() };
    let up_to_nul = |units: &[u16]| {
        let end = units.iter().position(|u| *u == 0).unwrap_or(units.len());
        String::from_utf16_lossy(&units[..end])
    };
    match kind {
        1 => up_to_nul(&units()),
        2 => expand_variables(&up_to_nul(&units()), &|name| std::env::var(name).ok()),
        4 if data.len() >= 4 => i32::from_le_bytes([data[0], data[1], data[2], data[3]]).to_string(),
        11 if data.len() >= 8 => {
            let mut b = [0u8; 8];
            b.copy_from_slice(&data[..8]);
            i64::from_le_bytes(b).to_string()
        }
        7 => {
            let units = units();
            let mut texts: Vec<String> = units.split(|u| *u == 0).map(String::from_utf16_lossy).collect();
            // the list ends with two NULs: the empty texts after the last one are not items
            while texts.last().is_some_and(String::is_empty) {
                texts.pop();
            }
            texts.join(" ")
        }
        _ => data.iter().map(u8::to_string).collect::<Vec<_>>().join(" "),
    }
}

/// ExpandEnvironmentStrings: each `%name%` of a variable that is set replaced by its value; one that is not set
/// kept as it is, its closing `%` able to open the next name.
pub fn expand_variables(text: &str, value: &dyn Fn(&str) -> Option<String>) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(start) = rest.find('%') {
        out.push_str(&rest[..start]);
        let after = &rest[start + 1..];
        match after.find('%') {
            Some(end) => match value(&after[..end]).filter(|_| end > 0) {
                Some(found) => {
                    out.push_str(&found);
                    rest = &after[end + 1..];
                }
                None => {
                    out.push('%');
                    out.push_str(&after[..end]);
                    rest = &after[end..];
                }
            },
            None => {
                out.push_str(&rest[start..]);
                rest = "";
            }
        }
    }
    out.push_str(rest);
    out
}

/// A value of DevTools' lists (Invoke-RestMethod's reading, through [`System::rest_json`]) as PowerShell holds
/// it: an object a `[pscustomobject]`, a whole number an integer. Only their texts are used (Chrome writes them).
pub fn ps_of_json(value: &thoron_common::pyjson::Value) -> powershell::Ps {
    use powershell::Ps;
    use thoron_common::pyjson::Value;
    match value {
        Value::Null => Ps::Null,
        Value::Bool(b) => Ps::Bool(*b),
        n @ Value::Int(_) => match n.as_i64() {
            Some(i) => Ps::Int(i),
            None => Ps::Double(n.as_f64().unwrap_or_default()),
        },
        Value::Float(x) => Ps::Double(*x),
        Value::Str(s) => Ps::Str(s.to_string_lossy()),
        Value::List(items) => Ps::List(items.iter().map(ps_of_json).collect()),
        Value::Map(map) => Ps::Object(map.iter().map(|(k, v)| (k.to_string_lossy(), ps_of_json(v))).collect()),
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
        let file = if program.to_lowercase().ends_with(".exe") {
            program.to_string()
        } else {
            format!("{program}.exe")
        };
        format!("Program '{file}' failed to run: {}", system_message(error))
    }
}

/// A dialog's first button, where Windows places its OK (Run anyway on SmartScreen's open warning, Uninstall on
/// Thoron's question): the leftmost of the buttons that have a size, the rightmost when the display language reads
/// right to left (Windows mirrors dialogs then); found by rectangles, never by words.
pub fn leading_button<E: thoron_qa::uia::Element>(buttons: Vec<E>, right_to_left: bool) -> Option<E> {
    let mut best: Option<(f64, E)> = None;
    for button in buttons {
        let Ok(rect) = button.bounding_rectangle() else {
            continue;
        };
        if rect.width <= 0.0 || rect.height <= 0.0 {
            continue;
        }
        // the distance from the side a dialog's first button is on
        let from_start = if right_to_left { -(rect.x + rect.width) } else { rect.x };
        if best.as_ref().is_none_or(|(start, _)| from_start < *start) {
            best = Some((from_start, button));
        }
    }
    best.map(|(_, button)| button)
}

/// `(Get-ChildItem <folder> -Filter '*<ending>' | Select-Object -First 1)`: the full name of the first item
/// whose name ends so (case ignored), hidden ones left out as Get-ChildItem leaves them out; None when there is
/// none (or no folder).
pub fn first_named(system: &dyn System, folder: &str, ending: &str) -> Option<String> {
    let ending = ending.to_lowercase();
    system
        .list(folder)
        .unwrap_or_default()
        .into_iter()
        .find(|item| !item.hidden && item.name.to_lowercase().ends_with(&ending))
        .map(|item| join(folder, &item.name))
}

/// Lines as PowerShell reads them from a program or a file: CRLF, LF or CR end one, and the end of the text ends
/// the last (an empty last line is none).
pub fn lines_of(text: &str) -> Vec<String> {
    let mut lines: Vec<String> = text
        .replace("\r\n", "\n")
        .replace('\r', "\n")
        .split('\n')
        .map(String::from)
        .collect();
    if lines.last().is_some_and(String::is_empty) {
        lines.pop();
    }
    lines
}

/// `<lines> | Set-Content -Encoding utf8 <path>`: a BOM, then each line with CRLF; no lines, no file.
pub fn set_lines(system: &dyn System, path: &str, lines: &[String]) {
    if lines.is_empty() {
        return;
    }
    let mut bytes = b"\xef\xbb\xbf".to_vec();
    for line in lines {
        bytes.extend_from_slice(line.as_bytes());
        bytes.extend_from_slice(b"\r\n");
    }
    if let Err(e) = system.write_bytes(path, &bytes) {
        eprintln!("Set-Content : {}", system_message(&e));
    }
}

/// A program's output as PowerShell decodes it: in the console's output code page.
pub fn console_text(bytes: &[u8]) -> String {
    native::console_text(bytes)
}

/// The page of `record_cookies`: each request on its own thread, as the listener took one after another
/// without waiting on a browser's idle connections.
fn cookie_page(port: u16, file: &str, stop: &std::sync::atomic::AtomicBool) -> io::Result<()> {
    let listener = std::net::TcpListener::bind(("127.0.0.1", port))?;
    listener.set_nonblocking(true)?;
    while !stop.load(std::sync::atomic::Ordering::SeqCst) {
        match listener.accept() {
            Ok((stream, _)) => {
                let file = file.to_string();
                std::thread::spawn(move || {
                    let _ = answer_with_cookies(stream, &file);
                });
            }
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => std::thread::sleep(Duration::from_millis(50)),
            Err(e) => return Err(e),
        }
    }
    Ok(())
}

/// One request: its Cookie header (several joined with ", "; none is "") written down as
/// `Set-Content -Encoding utf8 <file> ([string]$c.Request.Headers['Cookie'])` wrote it, then "seen" answered.
fn answer_with_cookies(mut stream: std::net::TcpStream, file: &str) -> io::Result<()> {
    use std::io::Read;
    stream.set_nonblocking(false)?;
    stream.set_read_timeout(Some(Duration::from_secs(30)))?;
    let mut head = Vec::new();
    let mut chunk = [0u8; 4096];
    while !head.windows(4).any(|w| w == b"\r\n\r\n") {
        let n = stream.read(&mut chunk)?;
        if n == 0 || head.len() > 65536 {
            return Ok(());
        }
        head.extend_from_slice(&chunk[..n]);
    }
    let text = String::from_utf8_lossy(&head);
    let cookies: Vec<&str> = text
        .split("\r\n")
        .skip(1)
        .take_while(|line| !line.is_empty())
        .filter_map(|line| line.split_once(':'))
        .filter(|(name, _)| name.trim().eq_ignore_ascii_case("cookie"))
        .map(|(_, value)| value.trim())
        .collect();
    let mut bytes = b"\xef\xbb\xbf".to_vec();
    bytes.extend_from_slice(cookies.join(", ").as_bytes());
    bytes.extend_from_slice(b"\r\n");
    if let Err(e) = fs::write(file, bytes) {
        eprintln!("Set-Content : {}", system_message(&e));
    }
    stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 4\r\nConnection: close\r\n\r\nseen")
}

/// What Invoke-WebRequest (Windows PowerShell 5.1) threw for an answer with an error status (measured): the
/// answer's text with its HTML tags (`<...>`) taken out, or, when nothing is left, .NET's words for the status.
pub fn web_error(status: u16, reason: &str, body: &[u8]) -> String {
    let body = body.strip_prefix(b"\xef\xbb\xbf").unwrap_or(body);
    let text = String::from_utf8_lossy(body);
    let mut left = String::new();
    let mut rest: &str = &text;
    while let Some(open) = rest.find('<') {
        left.push_str(&rest[..open]);
        match rest[open..].find('>') {
            Some(close) => rest = &rest[open + close + 1..],
            None => {
                left.push_str(&rest[open..]);
                rest = "";
            }
        }
    }
    left.push_str(rest);
    if left.is_empty() {
        format!("The remote server returned an error: ({status}) {reason}.")
    } else {
        left
    }
}

/// What Invoke-WebRequest threw when there was no answer, from the words of the HTTP client's error: no
/// connection (measured), its time limit, or a connection that broke.
pub fn web_failure(error: &str) -> String {
    if error.contains("nonnumeric port") {
        "Invalid URI: Invalid port specified.".into()
    } else if error.contains("timed out") {
        "The operation has timed out.".into()
    } else if error.contains("<urlopen error") {
        "Unable to connect to the remote server".into()
    } else {
        "The underlying connection was closed: An unexpected error occurred on a receive.".into()
    }
}

/// A folder and all it holds copied (a file copied as it is).
fn copy_folder(from: &std::path::Path, to: &std::path::Path) -> io::Result<()> {
    if from.is_file() {
        return fs::copy(from, to).map(|_| ());
    }
    fs::create_dir_all(to)?;
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        copy_folder(&entry.path(), &to.join(entry.file_name()))?;
    }
    Ok(())
}

/// `Get-Content <path> -Raw` with no `-Encoding` (Windows PowerShell 5.1, a StreamReader on Encoding.Default): a
/// byte order mark says UTF-8, UTF-16 or UTF-32 (and is taken off); any other text is read in the system's ANSI
/// code page (measured). Bytes that make no character are each a U+FFFD. None: the file could not be read.
pub fn read_text_default(system: &dyn System, path: &str) -> Option<String> {
    let bytes = system.read(path).ok()?;
    let wide = |rest: &[u8], big: bool| -> String {
        let units: Vec<u16> = rest
            .chunks_exact(2)
            .map(|two| {
                if big {
                    u16::from_be_bytes([two[0], two[1]])
                } else {
                    u16::from_le_bytes([two[0], two[1]])
                }
            })
            .collect();
        let mut text = String::from_utf16_lossy(&units);
        if rest.len() % 2 == 1 {
            text.push('\u{fffd}');
        }
        text
    };
    let wider = |rest: &[u8], big: bool| -> String {
        let mut text: String = rest
            .chunks_exact(4)
            .map(|four| {
                let four = [four[0], four[1], four[2], four[3]];
                let code = if big {
                    u32::from_be_bytes(four)
                } else {
                    u32::from_le_bytes(four)
                };
                char::from_u32(code).unwrap_or('\u{fffd}')
            })
            .collect();
        if rest.len() % 4 != 0 {
            text.push('\u{fffd}');
        }
        text
    };
    Some(if let Some(rest) = bytes.strip_prefix(b"\xef\xbb\xbf") {
        String::from_utf8_lossy(rest).into_owned()
    } else if let Some(rest) = bytes.strip_prefix(b"\xff\xfe\0\0") {
        wider(rest, false)
    } else if let Some(rest) = bytes.strip_prefix(b"\0\0\xfe\xff") {
        wider(rest, true)
    } else if let Some(rest) = bytes.strip_prefix(b"\xff\xfe") {
        wide(rest, false)
    } else if let Some(rest) = bytes.strip_prefix(b"\xfe\xff") {
        wide(rest, true)
    } else {
        native::ansi_text(&bytes)
    })
}

/// `<names> | Sort-Object`: the user's culture's order, case ignored (Windows' CompareStringEx, as .NET asks it).
pub fn culture_sort(names: &mut [String]) {
    names.sort_by(|a, b| native::culture_compare(a, b));
}

/// `Get-Process`'s order of processes (id, program's path): by the process's name (the program's file name
/// without .exe) in the culture's order, case ignored, then by id.
pub fn process_order(a: &(u32, String), b: &(u32, String)) -> Ordering {
    native::culture_compare(process_name(&a.1), process_name(&b.1)).then(a.0.cmp(&b.0))
}

/// A process's name as .NET gives it: its program's file name, without `.exe` (case ignored) when that ends it.
pub fn process_name(path: &str) -> &str {
    let file = path.rsplit('\\').next().unwrap_or(path);
    match file.len().checked_sub(4) {
        Some(end) if file.is_char_boundary(end) && file[end..].eq_ignore_ascii_case(".exe") => &file[..end],
        _ => file,
    }
}

/// What `kind` an item is: a folder (its attributes say so, a junction to one included), and hidden.
fn kind(metadata: &fs::Metadata) -> (bool, bool) {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const HIDDEN: u32 = 0x2;
        const DIRECTORY: u32 = 0x10;
        let attributes = metadata.file_attributes();
        (attributes & DIRECTORY != 0, attributes & HIDDEN != 0)
    }
    #[cfg(not(windows))]
    (metadata.is_dir(), false)
}

/// `[Environment]::GetFolderPath(<name>)` with no option: the folder's path when it is there, else "".
fn special_folder(name: &str) -> String {
    let path = native::known_folder(name).unwrap_or_default();
    if !path.is_empty() && std::path::Path::new(&path).is_dir() {
        path
    } else {
        String::new()
    }
}

/// The names Windows keeps for its devices, which Expand-Archive does not write: a part of an entry's name that is
/// one of them (trailing spaces and dots left out, case ignored) becomes `_<name>`.
pub const RESERVED_NAMES: [&str; 28] = [
    "CON",
    "PRN",
    "AUX",
    "NUL",
    "COM1",
    "COM2",
    "COM3",
    "COM4",
    "COM5",
    "COM6",
    "COM7",
    "COM8",
    "COM9",
    "COM\u{b9}",
    "COM\u{b2}",
    "COM\u{b3}",
    "LPT1",
    "LPT2",
    "LPT3",
    "LPT4",
    "LPT5",
    "LPT6",
    "LPT7",
    "LPT8",
    "LPT9",
    "LPT\u{b9}",
    "LPT\u{b2}",
    "LPT\u{b3}",
];

/// `Expand-Archive -Path <zip> -DestinationPath <folder>`, as the module Windows has (Microsoft.PowerShell.Archive
/// 1.0.1.0, read from its source and measured): the folder made, then each entry in the archive's order:
///
/// - a name with a colon or a device prefix (`\\.\`, `\\?\`) is an error it writes and goes on; a reserved device
///   name in it is renamed (a warning); the name joined to the folder with `.` and `..` resolved, and one that
///   then lands outside the folder is an error it writes and goes on;
/// - a name ending in a slash is a folder, made when nothing is there;
/// - any other is a file: its folder made when it is not there, an error written when a file is there already,
///   else written as .NET's ExtractToFile writes it, with the entry's time read as local time.
///
/// What throws (.NET's own text) first removes what this call made, as the module's `finally` did: the archive
/// not there or not an archive, a name a path may not hold (FileInfo), a file that could not be written.
pub fn expand_archive(zip: &str, folder: &str) -> Result<(), String> {
    if !std::path::Path::new(zip).is_file() {
        return Err(format!(
            "The path '{zip}' either does not exist or is not a valid file system path."
        ));
    }
    let constructor = |why: String| format!("Exception calling \".ctor\" with \"3\" argument(s): \"{why}\"");
    let mut file = File::open(zip).map_err(|e| constructor(dotnet_io_message(&e, zip)))?;
    if let Some(why) = not_an_archive(&mut file) {
        return Err(constructor(why.into()));
    }
    let mut archive = thoron_common::zip::Reader::new(file).map_err(|e| constructor(e.to_string()))?;
    fs::create_dir_all(folder).map_err(|e| system_message(&e))?;
    let mut base = resolve_dots(folder);
    if !base.ends_with('\\') {
        base.push('\\');
    }
    let mut expanded: Vec<String> = Vec::new();
    for info in archive.infos.clone() {
        let entry = info.filename.clone();
        let safe: String = entry.chars().map(|c| if c.is_control() { '?' } else { c }).collect();
        let invalid = || eprintln!("Expand-Archive : Can not process invalid archive entry '{safe}'.");
        let device = [
            "\\\\.\\", "\\\\?\\", "\\\\./", "\\\\?/", "//.\\", "//?\\", "//./", "//?/",
        ];
        if entry.contains(':') || device.iter().any(|prefix| entry.starts_with(prefix)) {
            invalid();
            continue;
        }
        let (renamed, entry_path) = rename_reserved(&entry);
        if renamed {
            eprintln!(
                "WARNING: The archive entry '{safe}' contains a Windows reserved device name as one of its segments \
                 which is not supported. The entry was renamed to '{entry_path}'."
            );
        }
        let path = resolve_dots(&join(folder, &entry_path));
        if !path.starts_with(&base) {
            invalid();
            continue;
        }
        if path.ends_with('\\') {
            if !std::path::Path::new(&path).exists() {
                match fs::create_dir_all(&path) {
                    Ok(()) => expanded.push(path),
                    Err(e) => eprintln!("New-Item : {}", system_message(&e)),
                }
            }
            continue;
        }
        // New-Object System.IO.FileInfo: .NET refuses wildcards and what a path may not hold
        if path.chars().any(|c| "*?\"<>|".contains(c) || (c as u32) < 32) {
            remove_expanded(&expanded);
            return Err("Exception calling \".ctor\" with \"1\" argument(s): \"Illegal characters in path.\"".into());
        }
        let parent = &path[..path.rfind('\\').unwrap_or(0)];
        if !std::path::Path::new(parent).is_dir() {
            if let Err(e) = fs::create_dir_all(parent) {
                eprintln!("New-Item : {}", system_message(&e));
            }
            if !std::path::Path::new(parent).is_dir() {
                continue;
            }
            expanded.push(parent.to_string());
        }
        if std::path::Path::new(&path).is_file() {
            eprintln!(
                "Expand-Archive : Failed to create file '{path}' while expanding the archive file '{zip}' contents as \
                 the file '{path}' already exists. Use the -Force parameter if you want to overwrite the existing \
                 directory '{path}' contents when expanding the archive file."
            );
            continue;
        }
        if let Err(why) = extract_to_file(&mut archive, &info, &path) {
            remove_expanded(&expanded);
            return Err(format!(
                "Exception calling \"ExtractToFile\" with \"3\" argument(s): \"{why}\""
            ));
        }
        expanded.push(path);
    }
    Ok(())
}

/// What .NET's ZipArchive said of a file that is not an archive (too short to be one, or with no end record);
/// None when it may be one.
fn not_an_archive(file: &mut File) -> Option<&'static str> {
    use std::io::{Read, Seek, SeekFrom};
    let length = file.metadata().ok()?.len();
    if length < 18 {
        return Some("Central Directory corrupt.");
    }
    // the end record is in the last 64 KiB and 22 bytes
    let tail = length.min(65_557);
    let mut bytes = vec![0u8; tail as usize];
    file.seek(SeekFrom::Start(length - tail)).ok()?;
    file.read_exact(&mut bytes).ok()?;
    file.seek(SeekFrom::Start(0)).ok()?;
    if bytes.windows(4).any(|w| w == b"PK\x05\x06") {
        None
    } else {
        Some("End of Central Directory record could not be found.")
    }
}

/// The module's renaming of reserved device names: (whether one was renamed, the name with its parts joined by
/// `\` when one was, else as it was).
pub fn rename_reserved(entry: &str) -> (bool, String) {
    let mut renamed = false;
    let parts: Vec<String> = entry
        .split(['/', '\\'])
        .map(|part| {
            let trimmed = part.trim_end_matches([' ', '.']);
            if !trimmed.is_empty()
                && RESERVED_NAMES
                    .iter()
                    .any(|name| name.to_uppercase() == trimmed.to_uppercase())
            {
                renamed = true;
                format!("_{trimmed}")
            } else {
                part.to_string()
            }
        })
        .collect();
    if renamed {
        (true, parts.join("\\"))
    } else {
        (false, entry.to_string())
    }
}

/// A path as PowerShell resolves one that need not exist: `/` read as `\`, `.` parts dropped, `..` taking the
/// part before it (never the drive), a trailing `\` kept.
pub fn resolve_dots(path: &str) -> String {
    let path = path.replace('/', "\\");
    let trailing = path.ends_with('\\');
    let mut parts: Vec<&str> = Vec::new();
    for (n, part) in path.split('\\').enumerate() {
        match part {
            "" | "." if n > 0 => {}
            ".." => {
                if parts.len() > 1 {
                    parts.pop();
                }
            }
            _ => parts.push(part),
        }
    }
    let mut out = parts.join("\\");
    if trailing || parts.len() == 1 {
        out.push('\\');
    }
    out
}

/// ExtractToFile(entry, path, overwrite: $false): the file made new, the entry's data written, its time set.
/// Err: .NET's text of what threw.
fn extract_to_file(
    archive: &mut thoron_common::zip::Reader<File>,
    info: &thoron_common::zip::ZipInfo,
    path: &str,
) -> Result<(), String> {
    let mut out = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .map_err(|e| dotnet_io_message(&e, path))?;
    let data = archive.read(info, None).map_err(|e| e.to_string())?;
    out.write_all(&data).map_err(|e| dotnet_io_message(&e, path))?;
    if let Some(time) = native::local_time(info.date_time) {
        out.set_modified(time).map_err(|e| dotnet_io_message(&e, path))?;
    }
    Ok(())
}

/// The module's clean-up after what threw: each item this call made removed, in the order made (`Remove-Item
/// -Force -Recurse`); one already gone is an error it wrote.
fn remove_expanded(expanded: &[String]) {
    for item in expanded {
        let path = std::path::Path::new(item.trim_end_matches('\\'));
        let removed = if path.is_dir() {
            fs::remove_dir_all(path)
        } else if path.exists() {
            fs::remove_file(path)
        } else {
            eprintln!("Remove-Item : Cannot find path '{item}' because it does not exist.");
            continue;
        };
        if let Err(e) = removed {
            eprintln!("Remove-Item : {}", system_message(&e));
        }
    }
}

/// .NET Framework's text of a file error (its __Error.WinIOError): the path named for the errors it names it in,
/// Windows' own text (with its line end) for the others.
pub fn dotnet_io_message(error: &io::Error, path: &str) -> String {
    if !cfg!(windows) {
        return system_message(error);
    }
    match error.raw_os_error() {
        Some(2) => format!("Could not find file '{path}'."),
        Some(3) => format!("Could not find a part of the path '{path}'."),
        Some(5) => format!("Access to the path '{path}' is denied."),
        Some(32) => format!("The process cannot access the file '{path}' because it is being used by another process."),
        Some(80) => format!("The file '{path}' already exists."),
        Some(183) => format!("Cannot create \"{path}\" because a file or directory with the same name already exists."),
        Some(206) => "The specified path, file name, or both are too long. The fully qualified file name must be less \
                      than 260 characters, and the directory name must be less than 248 characters."
            .into(),
        Some(_) => format!("{}\r\n", system_message(error)),
        None => error.to_string(),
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

/// The calls into Windows the steps above make, and what stands in for them elsewhere (where no logon runs).
#[cfg(windows)]
mod native {
    use std::cmp::Ordering;
    use std::time::{Duration, SystemTime, UNIX_EPOCH};

    use windows::core::PWSTR;
    use windows::core::{GUID, PCWSTR};
    use windows::Win32::Foundation::{CloseHandle, FILETIME, HWND, LPARAM, SYSTEMTIME, WPARAM};
    use windows::Win32::Globalization::{
        CompareStringEx, MultiByteToWideChar, CP_ACP, CP_OEMCP, MULTI_BYTE_TO_WIDE_CHAR_FLAGS, NORM_IGNORECASE,
        NORM_LINGUISTIC_CASING,
    };
    use windows::Win32::System::Com::CoTaskMemFree;
    use windows::Win32::System::Console::GetConsoleOutputCP;
    use windows::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
    };
    use windows::Win32::System::Threading::{
        OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
    };
    use windows::Win32::System::Time::{SystemTimeToFileTime, TzSpecificLocalTimeToSystemTime};
    use windows::Win32::UI::Shell::{FOLDERID_Desktop, FOLDERID_Documents, SHGetKnownFolderPath, KF_FLAG_DEFAULT};
    use windows::Win32::UI::WindowsAndMessaging::{
        GetWindow, GetWindowLongW, PostMessageW, SendMessageW, GWL_STYLE, GW_OWNER, WM_CLOSE, WS_DISABLED,
    };

    /// The SID of the account this process runs as, from its token, as text ("" when Windows cannot say).
    pub fn user_sid() -> String {
        use windows::Win32::Foundation::{LocalFree, HANDLE, HLOCAL};
        use windows::Win32::Security::Authorization::ConvertSidToStringSidW;
        use windows::Win32::Security::{GetTokenInformation, TokenUser, TOKEN_QUERY, TOKEN_USER};
        use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
        // SAFETY: the token is this process's own, closed once; its TOKEN_USER is read into a block as large as
        // Windows asked for (u64s, aligned for the structure) and read only after Windows filled it; the SID's
        // text Windows made is read once and freed with LocalFree.
        unsafe {
            let mut token = HANDLE::default();
            if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token).is_err() {
                return String::new();
            }
            let mut size = 0u32;
            let _ = GetTokenInformation(token, TokenUser, None, 0, &mut size);
            let mut block = vec![0u64; (size as usize).div_ceil(8).max(1)];
            let read = GetTokenInformation(token, TokenUser, Some(block.as_mut_ptr().cast()), size, &mut size);
            let _ = CloseHandle(token);
            if read.is_err() || (size as usize) < std::mem::size_of::<TOKEN_USER>() {
                return String::new();
            }
            let user = &*(block.as_ptr() as *const TOKEN_USER);
            let mut text = PWSTR::null();
            if ConvertSidToStringSidW(user.User.Sid, &mut text).is_err() {
                return String::new();
            }
            let sid = text.to_string().unwrap_or_default();
            let _ = LocalFree(Some(HLOCAL(text.0.cast())));
            sid
        }
    }

    /// Windows' clock moved by `seconds`: the time now (UTC) as a FILETIME, moved, set back as the system time.
    /// SetSystemTime enables the right to set the clock itself (the Sandbox's account holds it).
    pub fn move_clock(seconds: i64) -> std::io::Result<()> {
        use windows::Win32::System::SystemInformation::{GetSystemTime, SetSystemTime};
        use windows::Win32::System::Time::FileTimeToSystemTime;
        // SAFETY: every structure is a local of this function, filled by Windows before it is read.
        unsafe {
            let now = GetSystemTime();
            let mut file = FILETIME::default();
            SystemTimeToFileTime(&now, &mut file).map_err(std::io::Error::other)?;
            let ticks = ((u64::from(file.dwHighDateTime) << 32) | u64::from(file.dwLowDateTime)) as i64;
            // FILETIME counts 100 ns steps
            let moved = ticks.saturating_add(seconds.saturating_mul(10_000_000)) as u64;
            let file = FILETIME {
                dwLowDateTime: moved as u32,
                dwHighDateTime: (moved >> 32) as u32,
            };
            let mut then = SYSTEMTIME::default();
            FileTimeToSystemTime(&file, &mut then).map_err(std::io::Error::other)?;
            SetSystemTime(&then).map_err(std::io::Error::other)
        }
    }

    /// `INetworkCostManager::GetCost` with no address, as Chromium's NetworkCostChangeNotifierWin and ThoronSetup's
    /// `Metered()` ask it; None when the network list cannot be asked.
    pub fn network_cost() -> Option<u32> {
        use windows::Win32::Networking::NetworkListManager::{INetworkCostManager, NetworkListManager};
        use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CLSCTX_ALL, COINIT_MULTITHREADED};
        // its own thread: the logon's thread may be in another apartment already
        std::thread::spawn(|| {
            // SAFETY: COM is started on this new thread before the network list is made; the cost is a local
            // written by GetCost; the interface is released when it goes out of scope, on this thread.
            unsafe {
                let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
                let costs: INetworkCostManager = CoCreateInstance(&NetworkListManager, None, CLSCTX_ALL).ok()?;
                let mut cost = 0u32;
                costs.GetCost(&mut cost, std::ptr::null()).ok()?;
                Some(cost)
            }
        })
        .join()
        .ok()
        .flatten()
    }

    /// The shell's CopyHere of a zip's items into a folder, on a thread of its own in a single-threaded apartment
    /// (as PowerShell's), which then serves the shell's messages for `serve`: the shell may copy on after the call
    /// returned. Err: the words of what threw.
    pub fn shell_copy_here(zip: &str, folder: &str, serve: Duration) -> Result<(), String> {
        let (zip, folder) = (zip.to_string(), folder.to_string());
        let (sent, got) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            use windows::Win32::System::Com::{CoInitializeEx, COINIT_APARTMENTTHREADED};
            use windows::Win32::UI::WindowsAndMessaging::{
                DispatchMessageW, PeekMessageW, TranslateMessage, MSG, PM_REMOVE,
            };
            // SAFETY: COM is started for this new thread before its first COM call; the messages are read into a
            // MSG on this stack and handed back to Windows as they came.
            unsafe {
                let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
                let _ = sent.send(copy_here(&zip, &folder));
                let end = std::time::Instant::now() + serve;
                while std::time::Instant::now() < end {
                    let mut message = MSG::default();
                    while PeekMessageW(&mut message, None, 0, 0, PM_REMOVE).as_bool() {
                        let _ = TranslateMessage(&message);
                        DispatchMessageW(&message);
                    }
                    std::thread::sleep(Duration::from_millis(50));
                }
            }
        });
        got.recv().unwrap_or_else(|_| Err("the shell's thread ended".into()))
    }

    /// `$shell.NameSpace(<folder>).CopyHere($shell.NameSpace(<zip>).Items(), 20)`.
    ///
    /// # Safety
    /// COM is started for the calling thread.
    unsafe fn copy_here(zip: &str, folder: &str) -> Result<(), String> {
        use windows::core::Interface;
        use windows::Win32::System::Com::{CoCreateInstance, IDispatch, CLSCTX_INPROC_SERVER};
        use windows::Win32::System::Variant::{VARIANT, VT_I4};
        use windows::Win32::UI::Shell::{IShellDispatch, Shell};
        let called = |method: &str, count: usize, e: windows::core::Error| {
            format!(
                "Exception calling \"{method}\" with \"{count}\" argument(s): \"{}\"",
                e.message().trim()
            )
        };
        // SAFETY (the caller's): COM is started; Shell is Windows' own class and IShellDispatch its interface; every
        // VARIANT given lives for its call and frees itself.
        unsafe {
            let shell: IShellDispatch = CoCreateInstance(&Shell, None, CLSCTX_INPROC_SERVER).map_err(|e| {
                format!(
                    "Creating an instance of the COM component failed: {}",
                    e.message().trim()
                )
            })?;
            // a folder the shell cannot open is $null, and a method of $null throws
            let target = shell
                .NameSpace(&VARIANT::from(folder))
                .map_err(|_| super::NULL_METHOD.to_string())?;
            let source = shell
                .NameSpace(&VARIANT::from(zip))
                .map_err(|_| super::NULL_METHOD.to_string())?;
            let items = source.Items().map_err(|e| called("Items", 0, e))?;
            let items: IDispatch = items.cast().map_err(|e| called("Items", 0, e))?;
            // 16 + 4, an Int32 as PowerShell passes it: yes to every question, no progress shown
            let mut options = VARIANT::default();
            (*options.Anonymous.Anonymous).vt = VT_I4;
            (*options.Anonymous.Anonymous).Anonymous.lVal = 20;
            target
                .CopyHere(&VARIANT::from(items), &options)
                .map_err(|e| called("CopyHere", 2, e))
        }
    }

    pub fn known_folder(name: &str) -> Option<String> {
        let id: GUID = match name {
            "MyDocuments" => FOLDERID_Documents,
            "Desktop" => FOLDERID_Desktop,
            _ => return None,
        };
        // SAFETY: the id is a valid GUID; the path Windows returns is read once and then freed with CoTaskMemFree.
        unsafe {
            let path = SHGetKnownFolderPath(&id, KF_FLAG_DEFAULT, None).ok()?;
            let text = path.to_string().ok();
            CoTaskMemFree(Some(path.0 as *const _));
            text
        }
    }

    /// Every process: its id and the full path of its program ("" when this process may not read it).
    pub fn processes() -> Vec<(u32, String)> {
        snapshot()
            .into_iter()
            .map(|(pid, _)| {
                let mut path = String::new();
                // SAFETY: the handle is closed right after use; the buffer's length is passed in and the call writes
                // at most that many units, then says how many it wrote.
                unsafe {
                    if let Ok(process) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) {
                        let mut buffer = vec![0u16; 32768];
                        let mut length = buffer.len() as u32;
                        let name = PWSTR(buffer.as_mut_ptr());
                        if QueryFullProcessImageNameW(process, PROCESS_NAME_WIN32, name, &mut length).is_ok() {
                            path = String::from_utf16_lossy(&buffer[..length as usize]);
                        }
                        let _ = CloseHandle(process);
                    }
                }
                (pid, path)
            })
            .collect()
    }

    pub fn find_dialog(pid: u32) -> Option<isize> {
        thoron_qa::win::dialogs(pid).first().copied()
    }

    /// GetLongPathNameW: the path with its short names in their long form; None when Windows cannot say.
    pub fn long_path(path: &str) -> Option<String> {
        use windows::core::HSTRING;
        use windows::Win32::Storage::FileSystem::GetLongPathNameW;
        let short = HSTRING::from(path);
        // SAFETY: the path is a valid wide string; the first call asks the length, the second writes into a
        // buffer of that length, passed as a slice, and says how much it wrote.
        unsafe {
            let needed = GetLongPathNameW(&short, None);
            if needed == 0 {
                return None;
            }
            let mut buffer = vec![0u16; needed as usize];
            let written = GetLongPathNameW(&short, Some(&mut buffer)) as usize;
            if written == 0 || written >= buffer.len() {
                return None;
            }
            Some(String::from_utf16_lossy(&buffer[..written]))
        }
    }

    /// Whether the display language of this account reads right to left (LOCALE_IREADINGLAYOUT 1).
    pub fn right_to_left() -> bool {
        use windows::Win32::Globalization::{
            GetLocaleInfoEx, GetUserDefaultUILanguage, LCIDToLocaleName, LOCALE_IREADINGLAYOUT, LOCALE_RETURN_NUMBER,
        };
        let mut name = [0u16; 85];
        // SAFETY: plain calls with buffers of the sizes passed; the name is terminated by Windows (its length
        // includes the terminator) and read only when Windows wrote it.
        unsafe {
            if LCIDToLocaleName(u32::from(GetUserDefaultUILanguage()), Some(&mut name), 0) == 0 {
                return false;
            }
            let mut layout = [0u16; 2];
            let read = GetLocaleInfoEx(
                PCWSTR(name.as_ptr()),
                LOCALE_IREADINGLAYOUT | LOCALE_RETURN_NUMBER,
                Some(&mut layout),
            );
            read == 2 && layout[0] == 1
        }
    }

    /// The script's `[Win]::Unlock`: the first top-level window, in Windows' order, of one of the processes that
    /// is visible, of class #32770, and has a control with this ID.
    pub fn find_dialog_with(pids: &[u32], item: i32) -> Option<isize> {
        use thoron_qa::win;
        win::top_level_windows().into_iter().find(|window| {
            pids.contains(&win::window_pid(*window))
                && win::is_visible(*window)
                && win::class_name(*window) == "#32770"
                && has_item(*window, item)
        })
    }

    /// GetDlgItem found the control.
    fn has_item(dialog: isize, item: i32) -> bool {
        use windows::Win32::UI::WindowsAndMessaging::GetDlgItem;
        // SAFETY: a plain call on a window handle; one that is gone has no controls.
        unsafe { GetDlgItem(Some(hwnd(dialog)), item).is_ok_and(|control| !control.is_invalid()) }
    }

    pub fn set_item_text(dialog: isize, item: i32, text: &str) {
        thoron_qa::win::set_dialog_text(dialog, item, text);
    }

    pub fn press(dialog: isize, item: i32) {
        thoron_qa::win::press_dialog_button(dialog, item);
    }

    /// TDM_CLICK_BUTTON (WM_USER + 102) sent to a task dialog.
    pub fn click(dialog: isize, button: i32) {
        // SAFETY: a plain message to a window handle; one that is gone ignores it.
        unsafe {
            SendMessageW(
                hwnd(dialog),
                0x0400 + 102,
                Some(WPARAM(button as usize)),
                Some(LPARAM(0)),
            );
        }
    }

    /// URLDownloadToFileW: the file downloaded (COM started for this thread first). Err: Windows' words.
    pub fn download(url: &str, file: &str) -> Result<(), String> {
        use windows::core::HSTRING;
        use windows::Win32::System::Com::Urlmon::URLDownloadToFileW;
        use windows::Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED};
        // SAFETY: COM started for this thread (again is harmless); two strings alive for the download, no caller
        // object and no progress callback.
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            URLDownloadToFileW(None, &HSTRING::from(url), &HSTRING::from(file), 0, None)
        }
        .map_err(|e| e.to_string())
    }

    /// Each process of that program (its file name, case ignored) with its command line, read as Win32_Process
    /// reads it (NtQueryInformationProcess); "" when it cannot be read.
    pub fn command_lines(name: &str) -> Vec<(u32, String)> {
        snapshot()
            .into_iter()
            .filter(|(_, exe)| exe.eq_ignore_ascii_case(name))
            .map(|(pid, _)| (pid, command_line(pid).unwrap_or_default()))
            .collect()
    }

    fn command_line(pid: u32) -> Option<String> {
        use windows::Wdk::System::Threading::{NtQueryInformationProcess, ProcessCommandLineInformation};
        // SAFETY: plain numbers in; the handle is closed below.
        let process = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }.ok()?;
        let mut need = 0u32;
        // SAFETY: with no buffer and a length of 0 the call only writes the size it needs.
        let _ = unsafe {
            NtQueryInformationProcess(
                process,
                ProcessCommandLineInformation,
                std::ptr::null_mut(),
                0,
                &mut need,
            )
        };
        let mut text = None;
        // the UNICODE_STRING at the start: its length and room (two u16) and the address of its text
        let head = 2 * std::mem::size_of::<usize>();
        if need as usize >= head {
            // u64s: the address in the UNICODE_STRING needs their alignment
            let mut room = vec![0u64; (need as usize).div_ceil(8)];
            // SAFETY: `room` holds at least `need` bytes and lives through the call.
            let status = unsafe {
                NtQueryInformationProcess(
                    process,
                    ProcessCommandLineInformation,
                    room.as_mut_ptr().cast(),
                    need,
                    &mut need,
                )
            };
            if status.is_ok() {
                // SAFETY: the call wrote a UNICODE_STRING at the start of `room` whose text lies inside `room`,
                // which is checked against its end before the text is read.
                unsafe {
                    let base = room.as_ptr().cast::<u8>();
                    let length = base.cast::<u16>().read() as usize;
                    let at = base.add(std::mem::size_of::<usize>()).cast::<*const u16>().read();
                    let end = base as usize + room.len() * 8;
                    if !at.is_null() && at as usize >= base as usize && at as usize + length <= end {
                        text = Some(String::from_utf16_lossy(std::slice::from_raw_parts(at, length / 2)));
                    }
                }
            }
        }
        // SAFETY: the handle opened above, closed once.
        let _ = unsafe { CloseHandle(process) };
        text
    }

    /// Every process as Win32_Process lists it: its id, Name and command line ("" when it cannot be read).
    pub fn cim_processes() -> Vec<(u32, String, String)> {
        snapshot()
            .into_iter()
            .map(|(pid, exe)| {
                let name = if pid == 0 {
                    "System Idle Process".to_string()
                } else {
                    exe
                };
                (pid, name, command_line(pid).unwrap_or_default())
            })
            .collect()
    }

    /// The files of the modules a process has loaded, as .NET's Process.Modules lists them (EnumProcessModules);
    /// none when they cannot be read.
    pub fn modules(pid: u32) -> Vec<String> {
        use windows::Win32::Foundation::HMODULE;
        use windows::Win32::System::ProcessStatus::{EnumProcessModulesEx, GetModuleFileNameExW, LIST_MODULES_DEFAULT};
        use windows::Win32::System::Threading::{PROCESS_QUERY_INFORMATION, PROCESS_VM_READ};
        let mut files = Vec::new();
        let unit = std::mem::size_of::<HMODULE>();
        // SAFETY: the handle is closed below; the list is read into a buffer whose size in bytes is passed, and only
        // the entries Windows says it wrote are used; each name is written into a buffer passed as a slice.
        unsafe {
            let Ok(process) = OpenProcess(PROCESS_QUERY_INFORMATION | PROCESS_VM_READ, false, pid) else {
                return files;
            };
            let mut list = vec![HMODULE::default(); 512];
            loop {
                let room = (list.len() * unit) as u32;
                let mut needed = 0u32;
                if EnumProcessModulesEx(process, list.as_mut_ptr(), room, &mut needed, LIST_MODULES_DEFAULT).is_err() {
                    list.clear();
                    break;
                }
                if needed <= room {
                    list.truncate(needed as usize / unit);
                    break;
                }
                list = vec![HMODULE::default(); needed as usize / unit + 16];
            }
            let mut name = vec![0u16; 32768];
            for module in list {
                let length = GetModuleFileNameExW(Some(process), Some(module), &mut name) as usize;
                if length > 0 {
                    files.push(String::from_utf16_lossy(&name[..length]));
                }
            }
            let _ = CloseHandle(process);
        }
        files
    }

    /// Task Scheduler's root folder, connected as this account.
    ///
    /// # Safety
    /// None beyond the COM calls'; COM is started for this thread here (again is harmless).
    unsafe fn task_root() -> windows::core::Result<windows::Win32::System::TaskScheduler::ITaskFolder> {
        use windows::core::BSTR;
        use windows::Win32::System::Com::{
            CoCreateInstance, CoInitializeEx, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED,
        };
        use windows::Win32::System::TaskScheduler::{ITaskService, TaskScheduler};
        use windows::Win32::System::Variant::VARIANT;
        // SAFETY (the caller's): COM is started first; every VARIANT and BSTR lives for its call.
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            let service: ITaskService = CoCreateInstance(&TaskScheduler, None, CLSCTX_INPROC_SERVER)?;
            let empty = VARIANT::default();
            service.Connect(&empty, &empty, &empty, &empty)?;
            service.GetFolder(&BSTR::from("\\"))
        }
    }

    /// A task's last result (its Int32 read as the UInt32 PowerShell shows) and last run time as local time.
    pub fn task_info(name: &str) -> Option<(i64, String)> {
        use windows::core::BSTR;
        use windows::Win32::System::Variant::VariantTimeToSystemTime;
        // SAFETY: COM calls on objects this function holds; the time is converted into a SYSTEMTIME on this stack.
        unsafe {
            let task = task_root().ok()?.GetTask(&BSTR::from(name)).ok()?;
            let result = task.LastTaskResult().ok()?;
            let time = task.LastRunTime().ok()?;
            let mut at = SYSTEMTIME::default();
            let text = if VariantTimeToSystemTime(time, &mut at) != 0 {
                format!(
                    "{:02}/{:02}/{:04} {:02}:{:02}:{:02}",
                    at.wMonth, at.wDay, at.wYear, at.wHour, at.wMinute, at.wSecond
                )
            } else {
                String::new()
            };
            Some((i64::from(result as u32), text))
        }
    }

    /// The task's actions replaced by one that runs `program`, the task registered again as it was (TASK_UPDATE,
    /// its own logon type), then switched off. Err: Windows' words.
    pub fn switch_task_off(name: &str, program: &str) -> Result<(), String> {
        use windows::core::{Interface, BSTR};
        use windows::Win32::Foundation::VARIANT_FALSE;
        use windows::Win32::System::TaskScheduler::{IExecAction, TASK_ACTION_EXEC, TASK_LOGON_TYPE, TASK_UPDATE};
        use windows::Win32::System::Variant::VARIANT;
        let words = |e: windows::core::Error| e.message().trim().to_string();
        // SAFETY: COM calls on objects this function holds; every VARIANT and BSTR lives for its call, and the logon
        // type is read into a value on this stack.
        unsafe {
            let root = task_root().map_err(words)?;
            let task = root.GetTask(&BSTR::from(name)).map_err(words)?;
            let definition = task.Definition().map_err(words)?;
            let actions = definition.Actions().map_err(words)?;
            actions.Clear().map_err(words)?;
            let action: IExecAction = actions
                .Create(TASK_ACTION_EXEC)
                .and_then(|action| action.cast())
                .map_err(words)?;
            action.SetPath(&BSTR::from(program)).map_err(words)?;
            let mut logon = TASK_LOGON_TYPE(0);
            definition
                .Principal()
                .and_then(|principal| principal.LogonType(&mut logon))
                .map_err(words)?;
            let empty = VARIANT::default();
            let task = root
                .RegisterTaskDefinition(
                    &BSTR::from(name),
                    &definition,
                    TASK_UPDATE.0,
                    &empty,
                    &empty,
                    logon,
                    &empty,
                )
                .map_err(words)?;
            task.SetEnabled(VARIANT_FALSE).map_err(words)
        }
    }

    /// The keys pressed and let go, through SendInput. Err: Windows took fewer than all of them.
    pub fn send_input(keys: &[(u16, bool)]) -> Result<(), String> {
        use windows::Win32::UI::Input::KeyboardAndMouse::{
            SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYBD_EVENT_FLAGS, KEYEVENTF_KEYUP, VIRTUAL_KEY,
        };
        let inputs: Vec<INPUT> = keys
            .iter()
            .map(|(vk, up)| INPUT {
                r#type: INPUT_KEYBOARD,
                Anonymous: INPUT_0 {
                    ki: KEYBDINPUT {
                        wVk: VIRTUAL_KEY(*vk),
                        wScan: 0,
                        dwFlags: if *up { KEYEVENTF_KEYUP } else { KEYBD_EVENT_FLAGS(0) },
                        time: 0,
                        dwExtraInfo: 0,
                    },
                },
            })
            .collect();
        if inputs.is_empty() {
            return Ok(());
        }
        // SAFETY: keyboard INPUTs of the size given, alive for the call.
        let sent = unsafe { SendInput(&inputs, std::mem::size_of::<INPUT>() as i32) };
        if sent as usize == inputs.len() {
            Ok(())
        } else {
            Err("Access is denied".into())
        }
    }

    /// Each process's id and its name as .NET's Process.ProcessName gives it (measured: Idle for process 0).
    pub fn process_names() -> Vec<(u32, String)> {
        snapshot()
            .into_iter()
            .map(|(pid, exe)| {
                let name = if pid == 0 { "Idle" } else { super::process_name(&exe) };
                (pid, name.to_string())
            })
            .collect()
    }

    /// The ids of the processes whose program is `<name>.exe` (Get-Process's ProcessName), case ignored.
    pub fn processes_named(name: &str) -> Vec<u32> {
        snapshot()
            .into_iter()
            .filter(|(_, exe)| super::process_name(exe).to_lowercase() == name.to_lowercase())
            .map(|(pid, _)| pid)
            .collect()
    }

    /// Every process now: its id and the file name of its program.
    fn snapshot() -> Vec<(u32, String)> {
        let mut found = Vec::new();
        // SAFETY: the snapshot handle is used only here and closed at the end; each entry is a valid
        // PROCESSENTRY32W with its size set, as the calls require.
        unsafe {
            let Ok(snapshot) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
                return found;
            };
            let mut entry = PROCESSENTRY32W {
                dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
                ..Default::default()
            };
            let mut more = Process32FirstW(snapshot, &mut entry).is_ok();
            while more {
                let end = entry
                    .szExeFile
                    .iter()
                    .position(|&c| c == 0)
                    .unwrap_or(entry.szExeFile.len());
                found.push((entry.th32ProcessID, String::from_utf16_lossy(&entry.szExeFile[..end])));
                more = Process32NextW(snapshot, &mut entry).is_ok();
            }
            let _ = CloseHandle(snapshot);
        }
        found
    }

    fn hwnd(window: isize) -> HWND {
        HWND(window as *mut _)
    }

    /// .NET's MainWindowHandle of each process: the first top-level window, in Windows' order, that belongs to
    /// it, is visible and has no owner.
    pub fn main_windows(processes: &[u32]) -> Vec<isize> {
        let windows = thoron_qa::win::top_level_windows();
        processes
            .iter()
            .filter_map(|&pid| {
                windows.iter().copied().find(|&window| {
                    // SAFETY: a plain query on a window handle; one that is gone gives an error.
                    let owned = unsafe { GetWindow(hwnd(window), GW_OWNER) }.is_ok_and(|owner| !owner.is_invalid());
                    thoron_qa::win::window_pid(window) == pid && thoron_qa::win::is_visible(window) && !owned
                })
            })
            .collect()
    }

    /// .NET's CloseMainWindow: nothing for a disabled window, else WM_CLOSE posted to it.
    pub fn close_window(window: isize) {
        // SAFETY: plain calls on a window handle; PostMessageW copies its arguments.
        unsafe {
            let style = GetWindowLongW(hwnd(window), GWL_STYLE) as u32;
            if style & WS_DISABLED.0 != 0 {
                return;
            }
            let _ = PostMessageW(Some(hwnd(window)), WM_CLOSE, WPARAM(0), LPARAM(0));
        }
    }

    pub fn console_text(bytes: &[u8]) -> String {
        if bytes.is_empty() {
            return String::new();
        }
        // SAFETY: plain calls; the second writes at most the length of the buffer the first asked for.
        unsafe {
            let page = match GetConsoleOutputCP() {
                0 => CP_OEMCP,
                page => page,
            };
            let flags = MULTI_BYTE_TO_WIDE_CHAR_FLAGS(0);
            let length = MultiByteToWideChar(page, flags, bytes, None);
            let mut wide = vec![0u16; length.max(0) as usize];
            let written = MultiByteToWideChar(page, flags, bytes, Some(&mut wide));
            String::from_utf16_lossy(&wide[..written.max(0) as usize])
        }
    }

    /// Bytes in the system's ANSI code page (CP_ACP), as .NET's Encoding.Default reads them.
    pub fn ansi_text(bytes: &[u8]) -> String {
        if bytes.is_empty() {
            return String::new();
        }
        // SAFETY: plain calls; the second writes at most the length of the buffer the first asked for.
        unsafe {
            let flags = MULTI_BYTE_TO_WIDE_CHAR_FLAGS(0);
            let length = MultiByteToWideChar(CP_ACP, flags, bytes, None);
            let mut wide = vec![0u16; length.max(0) as usize];
            let written = MultiByteToWideChar(CP_ACP, flags, bytes, Some(&mut wide));
            String::from_utf16_lossy(&wide[..written.max(0) as usize])
        }
    }

    pub fn culture_compare(a: &str, b: &str) -> Ordering {
        let a16: Vec<u16> = a.encode_utf16().collect();
        let b16: Vec<u16> = b.encode_utf16().collect();
        // SAFETY: both strings are valid UTF-16 slices for the call; the null locale is the user's.
        let result = unsafe {
            CompareStringEx(
                PCWSTR::null(),
                NORM_IGNORECASE | NORM_LINGUISTIC_CASING,
                &a16,
                &b16,
                None,
                None,
                None,
            )
        };
        match result.0 {
            1 => Ordering::Less,
            3 => Ordering::Greater,
            2 => Ordering::Equal,
            _ => a.to_lowercase().cmp(&b.to_lowercase()),
        }
    }

    /// A zip entry's time (local time, as written) as the moment it is, by the local time zone's rules.
    pub fn local_time(date_time: [u16; 6]) -> Option<SystemTime> {
        let [year, month, day, hour, minute, second] = date_time;
        let local = SYSTEMTIME {
            wYear: year,
            wMonth: month,
            wDayOfWeek: 0,
            wDay: day,
            wHour: hour,
            wMinute: minute,
            wSecond: second,
            wMilliseconds: 0,
        };
        let mut utc = SYSTEMTIME::default();
        let mut file = FILETIME::default();
        // SAFETY: the structures are valid for the calls, which only read the first and write the second.
        unsafe {
            TzSpecificLocalTimeToSystemTime(None, &local, &mut utc).ok()?;
            SystemTimeToFileTime(&utc, &mut file).ok()?;
        }
        let ticks = (u64::from(file.dwHighDateTime) << 32) | u64::from(file.dwLowDateTime);
        // 100 ns ticks since 1601; the Unix epoch is 11644473600 s later
        let since_1970 = ticks.checked_sub(116_444_736_000_000_000)?;
        Some(UNIX_EPOCH + Duration::from_nanos(since_1970 * 100))
    }
}

#[cfg(not(windows))]
mod native {
    use std::cmp::Ordering;
    use std::time::SystemTime;

    pub fn known_folder(_name: &str) -> Option<String> {
        None
    }

    pub fn user_sid() -> String {
        String::new()
    }

    pub fn move_clock(_seconds: i64) -> std::io::Result<()> {
        Err(std::io::Error::other("only on Windows"))
    }

    pub fn network_cost() -> Option<u32> {
        None
    }

    pub fn shell_copy_here(_zip: &str, _folder: &str, _serve: std::time::Duration) -> Result<(), String> {
        Err(super::NULL_METHOD.into())
    }

    pub fn download(_url: &str, _file: &str) -> Result<(), String> {
        Err("only on Windows".into())
    }

    pub fn command_lines(_name: &str) -> Vec<(u32, String)> {
        Vec::new()
    }

    pub fn cim_processes() -> Vec<(u32, String, String)> {
        Vec::new()
    }

    pub fn modules(_pid: u32) -> Vec<String> {
        Vec::new()
    }

    pub fn task_info(_name: &str) -> Option<(i64, String)> {
        None
    }

    pub fn switch_task_off(_name: &str, _program: &str) -> Result<(), String> {
        Err("only on Windows".into())
    }

    pub fn send_input(_keys: &[(u16, bool)]) -> Result<(), String> {
        Err("only on Windows".into())
    }

    pub fn process_names() -> Vec<(u32, String)> {
        Vec::new()
    }

    pub fn processes_named(_name: &str) -> Vec<u32> {
        Vec::new()
    }

    pub fn processes() -> Vec<(u32, String)> {
        Vec::new()
    }

    pub fn find_dialog(_pid: u32) -> Option<isize> {
        None
    }

    pub fn long_path(_path: &str) -> Option<String> {
        None
    }

    pub fn click(_dialog: isize, _button: i32) {}

    pub fn find_dialog_with(_pids: &[u32], _item: i32) -> Option<isize> {
        None
    }

    pub fn right_to_left() -> bool {
        false
    }

    pub fn set_item_text(_dialog: isize, _item: i32, _text: &str) {}

    pub fn press(_dialog: isize, _item: i32) {}

    pub fn main_windows(_processes: &[u32]) -> Vec<isize> {
        Vec::new()
    }

    pub fn close_window(_window: isize) {}

    pub fn console_text(bytes: &[u8]) -> String {
        String::from_utf8_lossy(bytes).into_owned()
    }

    pub fn ansi_text(bytes: &[u8]) -> String {
        String::from_utf8_lossy(bytes).into_owned()
    }

    pub fn culture_compare(a: &str, b: &str) -> Ordering {
        a.to_lowercase().cmp(&b.to_lowercase())
    }

    pub fn local_time(_date_time: [u16; 6]) -> Option<SystemTime> {
        None
    }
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
        RegCloseKey, RegCreateKeyW, RegDeleteTreeW, RegEnumKeyExW, RegEnumValueW, RegOpenKeyExW, RegQueryValueExW,
        RegSetValueExW, HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ, KEY_SET_VALUE, REG_DWORD,
        REG_VALUE_TYPE,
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

    pub fn subkeys(key: &str) -> io::Result<Vec<String>> {
        let open = open(key, KEY_READ)?;
        let mut names = Vec::new();
        // a key's name is at most 255 characters
        let mut buffer = vec![0u16; 256];
        for index in 0.. {
            let mut length = buffer.len() as u32;
            // SAFETY: the buffer holds `length` UTF-16 units and the call writes at most that many.
            let error = unsafe {
                RegEnumKeyExW(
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

    /// A value read and written in a text as PowerShell writes it ([`super::registry_value_text`]).
    pub fn text(key: &str, name: &str) -> io::Result<String> {
        let open = open(key, KEY_READ)?;
        let name = HSTRING::from(name);
        let mut kind = REG_VALUE_TYPE::default();
        let mut size = 0u32;
        // SAFETY: a query of the type and size only: no buffer is given, both are written by the call.
        check(unsafe { RegQueryValueExW(open.0, &name, None, Some(&mut kind), None, Some(&mut size)) })?;
        let mut data = vec![0u8; size as usize];
        // SAFETY: the buffer holds `size` bytes and the call writes at most that many, then the size it wrote.
        check(unsafe {
            RegQueryValueExW(
                open.0,
                &name,
                None,
                Some(&mut kind),
                Some(data.as_mut_ptr()),
                Some(&mut size),
            )
        })?;
        data.truncate(size as usize);
        Ok(super::registry_value_text(kind.0, &data))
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

    pub fn subkeys(_key: &str) -> io::Result<Vec<String>> {
        Err(none())
    }

    pub fn text(_key: &str, _name: &str) -> io::Result<String> {
        Err(none())
    }
}

/// `Remove-Item -Recurse -Force -ErrorAction SilentlyContinue`: what is in a folder deleted first, then the folder;
/// read-only files made writable first (-Force); a link deleted, not what it points to; what cannot be deleted
/// left, the rest still deleted.
pub fn remove_tree(path: &std::path::Path) {
    let Ok(meta) = fs::symlink_metadata(path) else {
        return;
    };
    if meta.is_dir() {
        if let Ok(entries) = fs::read_dir(path) {
            for entry in entries.flatten() {
                remove_tree(&entry.path());
            }
        }
        let _ = fs::remove_dir(path);
        return;
    }
    if meta.permissions().readonly() {
        let mut writable = meta.permissions();
        // only the read-only flag of a file about to be deleted (-Force)
        #[allow(clippy::permissions_set_readonly_false)]
        writable.set_readonly(false);
        let _ = fs::set_permissions(path, writable);
    }
    // a link to a folder is deleted as a folder
    if fs::remove_file(path).is_err() {
        let _ = fs::remove_dir(path);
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

/// The message of a PowerShell error that Start-Process threw for a program that did not start. Start-Process
/// asked the shell, which says a program in a folder that is not there is a file not found (measured): Windows'
/// own "path not found" (3) is said as "file not found" (2).
pub fn start_failed(error: &io::Error) -> String {
    let not_found;
    let error = match error.raw_os_error() {
        Some(3) if cfg!(windows) => {
            not_found = io::Error::from_raw_os_error(2);
            &not_found
        }
        _ => error,
    };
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
    Some(lines_of(&read_text(system, path)?))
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
