// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! A Windows Sandbox for the tests of the logon commands: files, environment, clock, processes and registry held
//! in memory, and every step a command takes written down in order.

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::io;

use crate::logon::{Item, Start, System};

/// The Sandbox as a logon command sees it.
pub struct FakeSystem {
    pub user: String,
    pub env: Vec<(&'static str, String)>,
    pub clock: &'static str,
    /// Milliseconds since 1970; each sleep moves it on.
    pub now: Cell<i64>,
    /// Files by their full path.
    pub files: RefCell<BTreeMap<String, Vec<u8>>>,
    /// Programs that do not start.
    pub not_starting: Vec<String>,
    /// Programs that do not end in time.
    pub hanging: Vec<String>,
    /// Exit codes by program (0 for any other).
    pub exit_codes: Vec<(String, i64)>,
    /// Short paths and their long form (GetLongPathNameW).
    pub long_names: Vec<(String, String)>,
    /// Exit codes of single processes, by the number of their start (0 the first), before those of `exit_codes`.
    pub exit_by_start: Vec<(usize, i64)>,
    /// The file system of each drive letter there is.
    pub drives: Vec<(&'static str, &'static str)>,
    /// The exit code of each program run by a script's line (1 for any other).
    pub run_codes: Vec<(&'static str, i64)>,
    /// Paths hidden from `Get-ChildItem` without -Force.
    pub hidden: Vec<String>,
    /// Folders made (beside those that hold a file).
    pub dirs: RefCell<Vec<String>>,
    /// What each program run for its output writes.
    pub outputs: Vec<(&'static str, Vec<u8>)>,
    /// The files of the archive Expand-Archive unpacks: name (with `/`) and bytes.
    pub archive: Vec<(&'static str, &'static [u8])>,
    /// Whether a launcher started (a program named Thoron.exe) opens a browser window.
    pub launches: bool,
    /// Programs (the end of their path) that open a browser window when started.
    pub window_programs: Vec<&'static str>,
    /// What single processes print into their redirected output and errors, by the number of their start.
    pub printed_by_start: Vec<(usize, Vec<u8>, Vec<u8>)>,
    /// Files a program writes when a dialog's button is pressed (a browser unlocked writes its port file).
    pub on_press: Vec<(String, Vec<u8>)>,
    /// What `Invoke-WebRequest` throws (None: it gets its answer).
    pub put_error: Option<String>,
    /// The cookie a browser sends to the page of `record_cookies` when it is asked to open it (None: it does
    /// not go there).
    pub cookie_sent: Option<&'static str>,
    /// The pages that listen: port and file.
    pub listening: RefCell<Vec<(u16, String)>>,
    /// The processes `Get-Process` names: id and name.
    pub names: Vec<(u32, &'static str)>,
    /// How many times a name is looked up before it resolves.
    pub unresolved: Cell<usize>,
    /// Windows' display language reads right to left.
    pub right_to_left: bool,
    /// Registry values as PowerShell writes them in a text: key, name and text.
    pub texts: RefCell<Vec<(String, String, String)>>,
    /// What `Invoke-RestMethod` gets from an address (None: it throws that it could not connect).
    #[allow(clippy::type_complexity)]
    pub rest: Option<Box<dyn Fn(&FakeSystem, &str) -> Result<thoron_common::pyjson::Value, String>>>,
    /// What a DevTools socket answers to a message (None: the connection fails).
    #[allow(clippy::type_complexity)]
    pub devtools: Option<Box<dyn Fn(&FakeSystem, &str, &str) -> Result<String, String>>>,
    /// Other programs that run, by name (each is one process).
    pub others: RefCell<Vec<&'static str>>,
    /// Downloads that fail: a part of the address and the words of the error.
    pub download_errors: Vec<(&'static str, String)>,
    /// The command lines of programs that run: the program's file name, its id and its command line.
    pub command_lines: RefCell<Vec<(&'static str, u32, String)>>,
    /// What a program run by a script's line writes (output and errors as one), by a part of its arguments.
    pub merged: Vec<(&'static str, Vec<u8>)>,
    /// The status each HTTPS address answers with (none: no answer came).
    pub statuses: Vec<(&'static str, u16)>,
    /// What each address answers a GET with: its text, or the words of what threw (none: no answer came).
    pub web_texts: Vec<(&'static str, Result<String, String>)>,
    /// A start whose arguments hold this text makes a thoron.exe process with this id (its command line the
    /// program and its arguments); closing its main window (the window with its id) ends it.
    pub spawns: Vec<(&'static str, u32)>,
    /// What happens on a start, by its number: the program's own doing (files it writes, a browser it ends).
    #[allow(clippy::type_complexity)]
    pub on_start: Vec<(usize, Box<dyn Fn(&FakeSystem)>)>,
    /// What happens when a dialog's button is pressed: the dialog, the button, and the doing.
    #[allow(clippy::type_complexity)]
    pub on_click: Vec<(isize, i32, Box<dyn Fn(&FakeSystem)>)>,
    /// What happens when a window is closed: the window and the doing.
    #[allow(clippy::type_complexity)]
    pub on_close: Vec<(isize, Box<dyn Fn(&FakeSystem)>)>,
    /// Starts, by their number, that run until they are ended.
    pub running_starts: Vec<usize>,
    /// The version resource of programs, by path (the last one given for a path is its own).
    pub versions: RefCell<Vec<(String, String)>>,
    /// The scheduled tasks there are, by name: `schtasks.exe /Query /TN <name>` ends with 0 for these, 1 else.
    pub tasks: RefCell<Vec<String>>,
    /// Whether the browser ends when its window is asked to close.
    pub closes: bool,
    /// Programs (the end of their path) that each start a browser process with a main window: its id is 4000 and
    /// the number of browser processes before it, and its command line is kept.
    pub window_starts: Vec<&'static str>,
    /// The files of the modules every browser process with a command line has loaded.
    pub modules: RefCell<Vec<String>>,
    /// What a program prints into its redirected output, by a part of its command line (after `printed_by_start`).
    pub printed: Vec<(&'static str, Vec<u8>)>,
    /// What Get-ScheduledTaskInfo gives for a task that is there (`tasks`): its last result and last run time.
    pub task_info: Option<(i64, &'static str)>,
    /// What Set-ScheduledTask or Disable-ScheduledTask throws (None: they work).
    pub switch_error: Option<String>,
    /// How many times each program is waited for before it has ended (once for any other).
    pub ends_after: Vec<(&'static str, usize)>,
    /// The processes `Get-Process` lists, with their programs' paths, and the dialog each shows.
    pub listed: RefCell<Vec<(u32, String)>>,
    pub dialogs: RefCell<Vec<(u32, isize)>>,
    /// The browser's processes that run, and their main windows.
    pub browsers: Cell<usize>,
    pub windows: RefCell<Vec<isize>>,
    /// Registry keys and their DWORD values, in the order they were set.
    pub registry: RefCell<BTreeMap<String, Vec<(String, i32)>>>,
    /// The processes started: program, and whether it was ended.
    pub processes: RefCell<Vec<(String, bool)>>,
    /// How many times each process started was waited for.
    pub waited: RefCell<Vec<usize>>,
    /// Files held open by a program that lets others only read them: a write, a move or a removal is refused with
    /// a sharing violation.
    pub held: RefCell<Vec<String>>,
    /// What a read of the app menu finds: the buttons pressed, the items, the notes.
    #[allow(clippy::type_complexity)]
    pub menu: RefCell<(Vec<String>, Vec<String>, Vec<String>)>,
    /// What the next reads of the app menu find, in order; when empty, [`FakeSystem::menu`].
    #[allow(clippy::type_complexity)]
    pub menus: RefCell<Vec<(Vec<String>, Vec<String>, Vec<String>)>>,
    /// What happens when a program is started or run whose command line holds the text.
    #[allow(clippy::type_complexity)]
    pub on_args: Vec<(&'static str, Box<dyn Fn(&FakeSystem)>)>,
    /// Every step, in order.
    pub done: RefCell<Vec<String>>,
}

/// The made-up SID of the fake's account.
pub const SID: &str = "S-1-5-21-1000-2000-3000-1001";

impl FakeSystem {
    /// The Sandbox's own account, TEMP and LOCALAPPDATA where Windows Sandbox has them.
    pub fn sandbox() -> FakeSystem {
        let home = r"C:\Users\WDAGUtilityAccount"; // privacy-check: allow (Windows Sandbox's own account)
        FakeSystem {
            user: "WDAGUtilityAccount".into(),
            env: vec![
                ("TEMP", format!(r"{home}\AppData\Local\Temp")),
                ("LOCALAPPDATA", format!(r"{home}\AppData\Local")),
                ("APPDATA", format!(r"{home}\AppData\Roaming")),
                ("USERPROFILE", home.to_string()),
            ],
            clock: "12:34:56",
            now: Cell::new(1_764_763_200_250),
            files: RefCell::new(BTreeMap::new()),
            not_starting: Vec::new(),
            hanging: Vec::new(),
            exit_codes: Vec::new(),
            exit_by_start: Vec::new(),
            long_names: Vec::new(),
            drives: Vec::new(),
            run_codes: Vec::new(),
            hidden: Vec::new(),
            dirs: RefCell::new(Vec::new()),
            outputs: Vec::new(),
            archive: Vec::new(),
            ends_after: Vec::new(),
            listed: RefCell::new(Vec::new()),
            dialogs: RefCell::new(Vec::new()),
            launches: true,
            window_programs: Vec::new(),
            printed_by_start: Vec::new(),
            on_press: Vec::new(),
            put_error: None,
            cookie_sent: None,
            listening: RefCell::new(Vec::new()),
            names: Vec::new(),
            unresolved: Cell::new(0),
            right_to_left: false,
            texts: RefCell::new(Vec::new()),
            rest: None,
            devtools: None,
            others: RefCell::new(Vec::new()),
            download_errors: Vec::new(),
            command_lines: RefCell::new(Vec::new()),
            merged: Vec::new(),
            statuses: Vec::new(),
            web_texts: Vec::new(),
            spawns: Vec::new(),
            on_start: Vec::new(),
            on_click: Vec::new(),
            on_close: Vec::new(),
            running_starts: Vec::new(),
            versions: RefCell::new(Vec::new()),
            tasks: RefCell::new(Vec::new()),
            closes: true,
            window_starts: Vec::new(),
            modules: RefCell::new(Vec::new()),
            printed: Vec::new(),
            task_info: None,
            switch_error: None,
            browsers: Cell::new(0),
            windows: RefCell::new(Vec::new()),
            registry: RefCell::new(BTreeMap::new()),
            processes: RefCell::new(Vec::new()),
            waited: RefCell::new(Vec::new()),
            held: RefCell::new(Vec::new()),
            menu: RefCell::new((Vec::new(), Vec::new(), Vec::new())),
            menus: RefCell::new(Vec::new()),
            on_args: Vec::new(),
            done: RefCell::new(Vec::new()),
        }
    }

    /// Anyone else's PC.
    pub fn elsewhere() -> FakeSystem {
        FakeSystem {
            user: "someone".into(),
            ..FakeSystem::sandbox()
        }
    }

    pub fn put(&self, path: &str, bytes: &[u8]) {
        self.files.borrow_mut().insert(path.to_string(), bytes.to_vec());
    }

    pub fn text(&self, path: &str) -> Option<String> {
        self.files
            .borrow()
            .get(path)
            .map(|bytes| String::from_utf8_lossy(bytes).into_owned())
    }

    fn log(&self, line: String) {
        self.done.borrow_mut().push(line);
    }

    /// The steps of [`FakeSystem::on_args`] for a command line.
    fn act_on(&self, command: &str) {
        for (part, act) in &self.on_args {
            if command.contains(part) {
                act(self);
            }
        }
    }

    fn missing(path: &str) -> io::Error {
        io::Error::new(io::ErrorKind::NotFound, format!("no {path}"))
    }

    /// ERROR_SHARING_VIOLATION for a file another program holds.
    fn refused(&self, path: &str) -> io::Result<()> {
        // a folder that holds a held file cannot be renamed either
        if self
            .held
            .borrow()
            .iter()
            .any(|h| h == path || h.starts_with(&format!("{path}\\")))
        {
            return Err(io::Error::from_raw_os_error(32));
        }
        Ok(())
    }
}

impl System for FakeSystem {
    fn user(&self) -> String {
        self.user.clone()
    }

    fn env(&self, name: &str) -> String {
        self.env
            .iter()
            .find(|(n, _)| n.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.clone())
            .unwrap_or_default()
    }

    fn clock(&self) -> String {
        self.clock.to_string()
    }

    fn now_ms(&self) -> i64 {
        self.now.get()
    }

    fn read(&self, path: &str) -> io::Result<Vec<u8>> {
        self.files
            .borrow()
            .get(path)
            .cloned()
            .ok_or_else(|| Self::missing(path))
    }

    fn list(&self, folder: &str) -> io::Result<Vec<Item>> {
        let prefix = format!("{folder}\\");
        let mut found: Vec<Item> = Vec::new();
        let dirs = self.dirs.borrow();
        let files = self.files.borrow();
        for path in files.keys().chain(dirs.iter()).map(|p| p.as_str()) {
            if let Some(rest) = path.strip_prefix(&prefix) {
                let (name, folder) = match rest.split_once('\\') {
                    Some((name, _)) => (name.to_string(), true),
                    None => (rest.to_string(), dirs.iter().any(|d| d == path)),
                };
                if !found.iter().any(|item| item.name == name) {
                    let hidden = self.hidden.contains(&format!("{prefix}{name}"));
                    found.push(Item { name, folder, hidden });
                }
            }
        }
        if found.is_empty() && !dirs.iter().any(|d| d == folder) {
            return Err(Self::missing(folder));
        }
        found.sort_by_key(|item| (!item.folder, item.name.to_uppercase()));
        Ok(found)
    }

    fn long_path(&self, path: &str) -> String {
        match self
            .long_names
            .iter()
            .find(|(short, _)| path.starts_with(short.as_str()))
        {
            Some((short, long)) => format!("{long}{}", &path[short.len()..]),
            None => path.to_string(),
        }
    }

    fn special_folder(&self, name: &str) -> String {
        let home = r"C:\Users\WDAGUtilityAccount"; // privacy-check: allow (Windows Sandbox's own account)
        match name {
            "MyDocuments" => format!(r"{home}\Documents"),
            "Desktop" => format!(r"{home}\Desktop"),
            _ => String::new(),
        }
    }

    fn make_dirs(&self, path: &str) -> io::Result<()> {
        self.log(format!("mkdir {path}"));
        self.dirs.borrow_mut().push(path.to_string());
        Ok(())
    }

    fn move_item(&self, from: &str, to: &str) -> io::Result<()> {
        self.log(format!("move {from} {to}"));
        self.refused(from)?;
        let prefix = format!("{from}\\");
        let mut files = self.files.borrow_mut();
        if let Some(bytes) = files.remove(from) {
            files.insert(to.to_string(), bytes);
            return Ok(());
        }
        let moved: Vec<String> = files.keys().filter(|k| k.starts_with(&prefix)).cloned().collect();
        if moved.is_empty() {
            return Err(Self::missing(from));
        }
        for old in moved {
            let bytes = files.remove(&old).unwrap_or_default();
            files.insert(format!("{to}\\{}", &old[prefix.len()..]), bytes);
        }
        Ok(())
    }

    fn expand_archive(&self, zip: &str, folder: &str) -> Result<(), String> {
        self.log(format!("Expand-Archive {zip} {folder}"));
        if !self.files.borrow().contains_key(zip) {
            return Err(format!("no {zip}"));
        }
        for (name, bytes) in &self.archive {
            self.put(&format!("{folder}\\{}", name.replace('/', "\\")), bytes);
        }
        Ok(())
    }

    fn copy(&self, from: &str, to: &str) -> io::Result<()> {
        self.log(format!("copy {from} {to}"));
        let bytes = self.read(from)?;
        self.put(to, &bytes);
        Ok(())
    }

    fn copy_tree(&self, from: &str, to: &str) -> io::Result<()> {
        self.log(format!("copy {from} {to} -Recurse"));
        let held = format!("{to}\\");
        let there =
            self.dirs.borrow().iter().any(|d| d == to) || self.files.borrow().keys().any(|k| k.starts_with(&held));
        let target = if there {
            format!(r"{to}\{}", from.rsplit('\\').next().unwrap_or(from))
        } else {
            to.to_string()
        };
        let prefix = format!("{from}\\");
        let found: Vec<(String, Vec<u8>)> = self
            .files
            .borrow()
            .iter()
            .filter_map(|(path, bytes)| path.strip_prefix(&prefix).map(|rest| (rest.to_string(), bytes.clone())))
            .collect();
        if found.is_empty() {
            return Err(Self::missing(from));
        }
        self.dirs.borrow_mut().push(target.clone());
        for (rest, bytes) in found {
            self.put(&format!(r"{target}\{rest}"), &bytes);
        }
        Ok(())
    }

    fn location(&self) -> String {
        r"C:\Windows\System32".to_string()
    }

    fn add_line(&self, path: &str, line: &str) -> io::Result<()> {
        let mut files = self.files.borrow_mut();
        let bytes = files.entry(path.to_string()).or_default();
        if bytes.is_empty() {
            bytes.extend_from_slice(b"\xef\xbb\xbf");
        }
        bytes.extend_from_slice(line.as_bytes());
        bytes.extend_from_slice(b"\r\n");
        Ok(())
    }

    fn set_content(&self, path: &str, text: &str) -> io::Result<()> {
        self.log(format!("Set-Content {path}"));
        self.refused(path)?;
        self.put(path, format!("\u{feff}{text}\r\n").as_bytes());
        Ok(())
    }

    fn write_bytes(&self, path: &str, bytes: &[u8]) -> io::Result<()> {
        self.log(format!("write {path}"));
        self.refused(path)?;
        self.put(path, bytes);
        self.act_on(&format!("write {path}"));
        Ok(())
    }

    fn exists(&self, path: &str) -> bool {
        let path = path.trim_end_matches('\\');
        if let Some(letter) = path.strip_suffix(':') {
            return self.drives.iter().any(|(l, _)| l.eq_ignore_ascii_case(letter));
        }
        self.dirs.borrow().iter().any(|d| d == path)
            || self
                .files
                .borrow()
                .keys()
                .any(|file| file == path || file.starts_with(&format!("{path}\\")))
    }

    fn drive_format(&self, letter: &str) -> io::Result<String> {
        self.drives
            .iter()
            .find(|(l, _)| l.eq_ignore_ascii_case(letter))
            .map(|(_, format)| format.to_string())
            .ok_or_else(|| Self::missing(letter))
    }

    fn start(&self, program: &str, args: &[String], how: &Start) -> io::Result<usize> {
        let mut line = format!("start {program}");
        if !args.is_empty() {
            line.push(' ');
            line.push_str(&args.join(" "));
        }
        if how.no_new_window {
            line.push_str(" -NoNewWindow");
        }
        if let Some(file) = &how.stdout {
            line.push_str(&format!(" > {file}"));
        }
        if let Some(file) = &how.stderr {
            line.push_str(&format!(" 2> {file}"));
        }
        if let Some(dir) = &how.cwd {
            line.push_str(&format!(" (in {dir})"));
        }
        if how.hidden {
            line.push_str(" -WindowStyle Hidden");
        }
        self.log(line);
        if self.not_starting.iter().any(|p| p == program) {
            return Err(io::Error::from_raw_os_error(2));
        }
        if self.launches && program.to_lowercase().ends_with("\\thoron.exe") && program.contains("Thoron.exe") {
            self.browsers.set(self.browsers.get() + 2);
            let next = 100 + self.processes.borrow().len() as isize;
            self.windows.borrow_mut().push(next);
        }
        if self.window_programs.iter().any(|p| program.ends_with(p)) {
            self.browsers.set(self.browsers.get() + 2);
            let next = 100 + self.processes.borrow().len() as isize;
            self.windows.borrow_mut().push(next);
        }
        let joined = args.join(" ");
        if self.window_starts.iter().any(|p| program.ends_with(p)) {
            let pid = 4000 + self.browsers.get() as u32;
            self.browsers.set(self.browsers.get() + 1);
            self.command_lines
                .borrow_mut()
                .push(("thoron.exe", pid, format!("{program} {joined}")));
        }
        for (part, pid) in &self.spawns {
            if joined.contains(part) {
                let line = format!("{program} {joined}");
                self.command_lines.borrow_mut().push(("thoron.exe", *pid, line));
            }
        }
        let start = self.processes.borrow().len();
        for (_, act) in self.on_start.iter().filter(|(s, _)| *s == start) {
            act(self);
        }
        self.act_on(&format!("{program} {joined}"));
        let printed = self.printed_by_start.iter().find(|(s, _, _)| *s == start);
        if let Some(file) = &how.stdout {
            let command = format!("{program} {joined}");
            let by_line = self
                .printed
                .iter()
                .find(|(part, _)| command.contains(part))
                .map(|(_, out)| out.as_slice());
            self.put(
                file,
                printed.map(|(_, out, _)| out.as_slice()).or(by_line).unwrap_or(&[]),
            );
        }
        if let Some(file) = &how.stderr {
            self.put(file, printed.map_or(&[][..], |(_, _, err)| err));
        }
        let mut processes = self.processes.borrow_mut();
        processes.push((program.to_string(), false));
        self.waited.borrow_mut().push(0);
        Ok(processes.len() - 1)
    }

    fn wait(&self, process: usize, ms: Option<u64>) -> bool {
        self.log(match ms {
            Some(ms) => format!("wait {process} {ms}"),
            None => format!("wait {process}"),
        });
        let (program, killed) = self.processes.borrow()[process].clone();
        let times = {
            let mut waited = self.waited.borrow_mut();
            waited[process] += 1;
            waited[process]
        };
        if killed {
            return true;
        }
        let needed = self
            .ends_after
            .iter()
            .find(|(p, _)| program.ends_with(p))
            .map_or(1, |(_, n)| *n);
        !self.hanging.contains(&program) && !self.running_starts.contains(&process) && times >= needed
    }

    fn exit_code(&self, process: usize) -> Option<i64> {
        let (program, killed) = self.processes.borrow()[process].clone();
        if killed {
            return Some(-1);
        }
        if let Some((_, code)) = self.exit_by_start.iter().find(|(start, _)| *start == process) {
            return Some(*code);
        }
        Some(
            self.exit_codes
                .iter()
                .find(|(p, _)| *p == program)
                .map_or(0, |(_, code)| *code),
        )
    }

    fn kill(&self, process: usize) {
        self.log(format!("kill {process}"));
        self.processes.borrow_mut()[process].1 = true;
    }

    fn kill_named(&self, name: &str) {
        self.log(format!("kill {name}"));
        self.others
            .borrow_mut()
            .retain(|other| !other.eq_ignore_ascii_case(name));
        if name == "thoron" {
            self.browsers.set(0);
            self.windows.borrow_mut().clear();
        }
    }

    fn running(&self, name: &str) -> bool {
        (name == "thoron" && self.browsers.get() > 0)
            || self
                .others
                .borrow()
                .iter()
                .any(|other| other.eq_ignore_ascii_case(name))
    }

    fn main_windows(&self, name: &str) -> Vec<isize> {
        if name == "thoron" {
            self.windows.borrow().clone()
        } else {
            Vec::new()
        }
    }

    fn processes(&self) -> Vec<(u32, String)> {
        self.listed.borrow().clone()
    }

    fn find_dialog(&self, pid: u32) -> Option<isize> {
        self.dialogs.borrow().iter().find(|(p, _)| *p == pid).map(|(_, d)| *d)
    }

    fn click(&self, dialog: isize, button: i32) {
        self.log(format!("click {dialog} {button}"));
        for (d, b, act) in &self.on_click {
            if *d == dialog && *b == button {
                act(self);
            }
        }
    }

    fn picture(&self, window: isize, file: &str) -> io::Result<()> {
        self.log(format!("picture {window} {file}"));
        Ok(())
    }

    fn pids(&self, name: &str) -> Vec<u32> {
        if name == "thoron" {
            (0..self.browsers.get() as u32).map(|i| 4000 + i).collect()
        } else {
            let others = self.others.borrow();
            let count = others.iter().filter(|other| other.eq_ignore_ascii_case(name)).count();
            (0..count as u32).map(|i| 5000 + i).collect()
        }
    }

    fn process_names(&self) -> Vec<(u32, String)> {
        self.names.iter().map(|(pid, name)| (*pid, name.to_string())).collect()
    }

    fn right_to_left(&self) -> bool {
        self.right_to_left
    }

    fn resolves(&self, host: &str) -> bool {
        self.log(format!("resolve {host}"));
        match self.unresolved.get() {
            0 => true,
            left => {
                self.unresolved.set(left - 1);
                false
            }
        }
    }

    fn find_dialog_with(&self, pids: &[u32], item: i32) -> Option<isize> {
        self.log(format!("find dialog {item} of {pids:?}"));
        self.dialogs
            .borrow()
            .iter()
            .find(|(p, _)| pids.contains(p))
            .map(|(_, d)| *d)
    }

    fn set_item_text(&self, dialog: isize, item: i32, text: &str) {
        self.log(format!("set text {dialog} {item} {text}"));
    }

    fn press(&self, dialog: isize, item: i32) {
        self.log(format!("press {dialog} {item}"));
        for (path, bytes) in &self.on_press {
            self.put(path, bytes);
        }
    }

    fn remove_file(&self, path: &str) {
        self.log(format!("Remove-Item {path}"));
        if self.refused(path).is_ok() {
            self.files.borrow_mut().remove(path);
        }
    }

    fn process_id(&self, process: usize) -> u32 {
        1000 + process as u32
    }

    fn subkeys(&self, key: &str) -> io::Result<Vec<String>> {
        let prefix = format!("{}\\", key.to_lowercase());
        let registry = self.registry.borrow();
        let texts = self.texts.borrow();
        let keys = registry.keys().chain(texts.iter().map(|(k, _, _)| k));
        let mut names: Vec<String> = Vec::new();
        for full in keys {
            if let Some(rest) = full.to_lowercase().strip_prefix(&prefix) {
                let length = rest.split('\\').next().unwrap_or_default().len();
                let name = full[prefix.len()..prefix.len() + length].to_string();
                if !names.iter().any(|n| n.eq_ignore_ascii_case(&name)) {
                    names.push(name);
                }
            }
        }
        if names.is_empty() && !registry.keys().any(|k| k.eq_ignore_ascii_case(key)) {
            return Err(Self::missing(key));
        }
        // the registry keeps a key's subkeys in order, case ignored
        names.sort_by_key(|n| n.to_lowercase());
        Ok(names)
    }

    fn user_sid(&self) -> String {
        SID.into()
    }

    fn shell_copy_here(&self, zip: &str, folder: &str) -> Result<(), String> {
        self.log(format!("CopyHere {zip} {folder}"));
        if !self.files.borrow().contains_key(zip) || !self.exists(folder) {
            return Err(crate::logon::NULL_METHOD.into());
        }
        for (name, bytes) in &self.archive {
            self.put(&format!("{folder}\\{}", name.replace('/', "\\")), bytes);
        }
        Ok(())
    }

    fn remove_tree(&self, path: &str) {
        self.log(format!("Remove-Item {path} -Recurse"));
        let held = format!("{path}\\");
        self.files
            .borrow_mut()
            .retain(|file, _| file != path && !file.starts_with(&held));
        self.dirs
            .borrow_mut()
            .retain(|dir| dir != path && !dir.starts_with(&held));
    }

    fn record_cookies(&self, port: u16, file: &str) {
        self.log(format!("listen {port} {file}"));
        self.listening.borrow_mut().push((port, file.to_string()));
    }

    fn stop_pages(&self) {
        self.log("stop pages".into());
        self.listening.borrow_mut().clear();
    }

    fn command_lines(&self, name: &str) -> Vec<(u32, String)> {
        self.command_lines
            .borrow()
            .iter()
            .filter(|(program, _, _)| program.eq_ignore_ascii_case(name))
            .map(|(_, pid, line)| (*pid, line.clone()))
            .collect()
    }

    fn cim_processes(&self) -> Vec<(u32, String, String)> {
        self.command_lines
            .borrow()
            .iter()
            .map(|(program, pid, line)| (*pid, program.to_string(), line.clone()))
            .collect()
    }

    fn modules(&self, pid: u32) -> Vec<String> {
        self.log(format!("modules of {pid}"));
        if self.command_lines.borrow().iter().any(|(_, p, _)| *p == pid) {
            self.modules.borrow().clone()
        } else {
            Vec::new()
        }
    }

    fn task_info(&self, name: &str) -> Option<(i64, String)> {
        self.log(format!("Get-ScheduledTaskInfo {name}"));
        let there = self.tasks.borrow().iter().any(|task| task == name);
        self.task_info
            .filter(|_| there)
            .map(|(result, at)| (result, at.to_string()))
    }

    fn switch_task_off(&self, name: &str, program: &str) -> Result<(), String> {
        self.log(format!("switch off {name} {program}"));
        match &self.switch_error {
            Some(error) => Err(error.clone()),
            None => Ok(()),
        }
    }

    fn file_size(&self, path: &str) -> Option<u64> {
        self.files.borrow().get(path).map(|bytes| bytes.len() as u64)
    }

    fn run_merged(&self, program: &str, args: &[&str]) -> io::Result<Vec<u8>> {
        let line = args.join(" ");
        self.log(format!("{program} {line} 2>&1"));
        self.act_on(&format!("{program} {line}"));
        if self.not_starting.iter().any(|p| p == program) {
            return Err(io::Error::from_raw_os_error(2));
        }
        Ok(self
            .merged
            .iter()
            .find(|(part, _)| line.contains(part))
            .map(|(_, bytes)| bytes.clone())
            .unwrap_or_default())
    }

    fn web_text(&self, url: &str, seconds: f64) -> Result<String, String> {
        self.log(format!("web {url} -TimeoutSec {seconds}"));
        self.web_texts
            .iter()
            .find(|(u, _)| *u == url)
            .map(|(_, answer)| answer.clone())
            .unwrap_or_else(|| Err("Unable to connect to the remote server".to_string()))
    }

    fn https_status(&self, url: &str, seconds: f64) -> Result<u16, String> {
        self.log(format!("status {url} -TimeoutSec {seconds}"));
        self.statuses
            .iter()
            .find(|(u, _)| *u == url)
            .map(|(_, status)| *status)
            .ok_or_else(|| "Unable to connect to the remote server".to_string())
    }

    fn send_keys(&self, keys: &str) -> Result<(), String> {
        self.log(format!("SendWait {keys}"));
        crate::logon::key_strokes(keys).map(|_| ())
    }

    fn download(&self, url: &str, file: &str) -> Result<(), String> {
        self.log(format!("download {url} {file}"));
        if let Some((_, error)) = self.download_errors.iter().find(|(part, _)| url.contains(part)) {
            return Err(error.clone());
        }
        self.put(file, b"setup");
        Ok(())
    }

    fn registry_text(&self, key: &str, name: &str) -> String {
        self.texts
            .borrow()
            .iter()
            .find(|(k, n, _)| k.eq_ignore_ascii_case(key) && n.eq_ignore_ascii_case(name))
            .map(|(_, _, text)| text.clone())
            .unwrap_or_default()
    }

    fn rest_json(&self, url: &str, seconds: f64) -> Result<thoron_common::pyjson::Value, String> {
        self.log(format!("GET {url} -TimeoutSec {seconds}"));
        match &self.rest {
            Some(rest) => rest(self, url),
            None => Err("Unable to connect to the remote server".into()),
        }
    }

    fn devtools_message(&self, socket: &str, message: &str, _buffer: usize, _seconds: f64) -> Result<String, String> {
        self.log(format!("send {socket} {message}"));
        match &self.devtools {
            Some(answer) => answer(self, socket, message),
            None => Err(crate::logon::SOCKET_FAILED.into()),
        }
    }

    fn http_put(&self, url: &str, seconds: f64) -> Result<(), String> {
        self.log(if seconds == 100.0 {
            format!("PUT {url}")
        } else {
            format!("PUT {url} -TimeoutSec {seconds}")
        });
        if let Some(error) = &self.put_error {
            return Err(error.clone());
        }
        let page = self.listening.borrow().first().cloned();
        if let (Some(cookie), Some((port, file))) = (self.cookie_sent, page) {
            if url.ends_with(&format!("127.0.0.1%3A{port}%2Fget")) {
                self.put(&file, format!("\u{feff}{cookie}\r\n").as_bytes());
            }
        }
        Ok(())
    }

    fn file_version(&self, path: &str) -> Option<String> {
        self.log(format!("version {path}"));
        if !self.exists(path) {
            return None;
        }
        // a program given no version has no version resource
        let versions = self.versions.borrow();
        versions.iter().rev().find(|(p, _)| p == path).map(|(_, v)| v.clone())
    }

    fn main_windows_of(&self, pids: &[u32]) -> Vec<isize> {
        self.log(format!("main windows of {pids:?}"));
        let lines = self.command_lines.borrow();
        pids.iter()
            .filter(|pid| lines.iter().any(|(_, p, _)| p == *pid))
            .map(|pid| *pid as isize)
            .collect()
    }

    fn close_window(&self, window: isize) {
        self.log(format!("close {window}"));
        for (w, act) in &self.on_close {
            if *w == window {
                act(self);
            }
        }
        if self.closes {
            self.command_lines
                .borrow_mut()
                .retain(|(_, pid, _)| *pid as isize != window);
            self.windows.borrow_mut().retain(|w| *w != window);
            if self.windows.borrow().is_empty() {
                self.browsers.set(0);
            }
        }
    }

    fn sleep(&self, ms: u64) {
        self.log(format!("sleep {ms}"));
        self.now.set(self.now.get() + ms as i64);
    }

    fn new_key(&self, key: &str) -> io::Result<()> {
        self.log(format!("New-Item {key} -Force"));
        self.registry.borrow_mut().insert(key.to_string(), Vec::new());
        Ok(())
    }

    fn set_dword(&self, key: &str, name: &str, value: i32) -> io::Result<()> {
        self.log(format!("New-ItemProperty {key} {name}={value}"));
        let mut registry = self.registry.borrow_mut();
        let values = registry.get_mut(key).ok_or_else(|| Self::missing(key))?;
        match values.iter_mut().find(|(n, _)| n.eq_ignore_ascii_case(name)) {
            Some((_, old)) => *old = value,
            None => values.push((name.to_string(), value)),
        }
        Ok(())
    }

    fn value_names(&self, key: &str) -> io::Result<Vec<String>> {
        let registry = self.registry.borrow();
        let values = registry.get(key).ok_or_else(|| Self::missing(key))?;
        Ok(values.iter().map(|(name, _)| name.clone()).collect())
    }

    fn run_logged(&self, program: &str, args: &[&str], log: &str) -> io::Result<i64> {
        self.log(format!("{program} {} *> {log}", args.join(" ")));
        if self.not_starting.iter().any(|p| p == program) {
            return Err(io::Error::from_raw_os_error(2));
        }
        Ok(1)
    }

    fn run_output(&self, program: &str, args: &[&str]) -> io::Result<Vec<u8>> {
        self.log(format!("{program} {}", args.join(" ")));
        if self.not_starting.iter().any(|p| p == program) {
            return Err(io::Error::from_raw_os_error(2));
        }
        Ok(self
            .outputs
            .iter()
            .find(|(p, _)| *p == program)
            .map(|(_, out)| out.clone())
            .unwrap_or_default())
    }

    fn run_quiet(&self, program: &str, args: &[&str]) -> io::Result<i64> {
        self.log(format!("{program} {}", args.join(" ")));
        self.act_on(&format!("{program} {}", args.join(" ")));
        if self.not_starting.iter().any(|p| p == program) {
            return Err(io::Error::from_raw_os_error(2));
        }
        if let ("schtasks.exe", ["/Query", "/TN", name]) = (program, args) {
            return Ok(if self.tasks.borrow().iter().any(|task| task == name) {
                0
            } else {
                1
            });
        }
        Ok(self
            .run_codes
            .iter()
            .find(|(p, _)| *p == program)
            .map_or(1, |(_, code)| *code))
    }

    fn move_clock(&self, seconds: i64) -> io::Result<()> {
        self.log(format!("Set-Date -Adjust {seconds}s"));
        self.now.set(self.now.get() + seconds * 1000);
        Ok(())
    }

    fn app_menu(&self, name: &str) -> (Vec<String>, Vec<String>, Vec<String>) {
        self.log(format!("app menu of {name}"));
        let mut menus = self.menus.borrow_mut();
        if menus.is_empty() {
            self.menu.borrow().clone()
        } else {
            menus.remove(0)
        }
    }

    fn hold(&self, path: &str) -> io::Result<()> {
        self.log(format!("hold {path}"));
        if !self.files.borrow().contains_key(path) {
            return Err(Self::missing(path));
        }
        self.held.borrow_mut().push(path.to_string());
        Ok(())
    }

    fn let_go(&self) {
        self.log("let go".into());
        self.held.borrow_mut().clear();
    }

    fn stop_computer(&self) {
        self.log("Stop-Computer -Force".into());
    }
}
