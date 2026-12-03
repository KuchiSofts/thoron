// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! A Windows Sandbox for the tests of the logon commands: files, environment, clock, processes and registry held
//! in memory, and every step a command takes written down in order.

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::io;

use crate::logon::{Start, System};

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
    /// The file system of each drive letter there is.
    pub drives: Vec<(&'static str, &'static str)>,
    /// The exit code of each program run by a script's line (1 for any other).
    pub run_codes: Vec<(&'static str, i64)>,
    /// Registry keys and their DWORD values, in the order they were set.
    pub registry: RefCell<BTreeMap<String, Vec<(String, i32)>>>,
    /// The processes started: program, and whether it was ended.
    pub processes: RefCell<Vec<(String, bool)>>,
    /// Every step, in order.
    pub done: RefCell<Vec<String>>,
}

impl FakeSystem {
    /// The Sandbox's own account, TEMP and LOCALAPPDATA where Windows Sandbox has them.
    pub fn sandbox() -> FakeSystem {
        let home = r"C:\Users\WDAGUtilityAccount"; // privacy-check: allow (Windows Sandbox's own account)
        FakeSystem {
            user: "WDAGUtilityAccount".into(),
            env: vec![
                ("TEMP", format!(r"{home}\AppData\Local\Temp")),
                ("LOCALAPPDATA", format!(r"{home}\AppData\Local")),
            ],
            clock: "12:34:56",
            now: Cell::new(1_764_763_200_250),
            files: RefCell::new(BTreeMap::new()),
            not_starting: Vec::new(),
            hanging: Vec::new(),
            exit_codes: Vec::new(),
            drives: Vec::new(),
            run_codes: Vec::new(),
            registry: RefCell::new(BTreeMap::new()),
            processes: RefCell::new(Vec::new()),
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

    fn missing(path: &str) -> io::Error {
        io::Error::new(io::ErrorKind::NotFound, format!("no {path}"))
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

    fn list(&self, folder: &str) -> io::Result<Vec<(String, bool)>> {
        let prefix = format!("{folder}\\");
        let mut found: Vec<(String, bool)> = Vec::new();
        for path in self.files.borrow().keys() {
            if let Some(rest) = path.strip_prefix(&prefix) {
                let (name, folder) = match rest.split_once('\\') {
                    Some((name, _)) => (name.to_string(), true),
                    None => (rest.to_string(), false),
                };
                if !found.contains(&(name.clone(), folder)) {
                    found.push((name, folder));
                }
            }
        }
        if found.is_empty() {
            return Err(Self::missing(folder));
        }
        found.sort_by_key(|(name, folder)| (!*folder, name.to_uppercase()));
        Ok(found)
    }

    fn copy(&self, from: &str, to: &str) -> io::Result<()> {
        self.log(format!("copy {from} {to}"));
        let bytes = self.read(from)?;
        self.put(to, &bytes);
        Ok(())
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
        self.put(path, format!("\u{feff}{text}\r\n").as_bytes());
        Ok(())
    }

    fn write_bytes(&self, path: &str, bytes: &[u8]) -> io::Result<()> {
        self.log(format!("write {path}"));
        self.put(path, bytes);
        Ok(())
    }

    fn exists(&self, path: &str) -> bool {
        let path = path.trim_end_matches('\\');
        if let Some(letter) = path.strip_suffix(':') {
            return self.drives.iter().any(|(l, _)| l.eq_ignore_ascii_case(letter));
        }
        self.files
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
        self.log(line);
        if self.not_starting.iter().any(|p| p == program) {
            return Err(io::Error::from_raw_os_error(2));
        }
        let mut processes = self.processes.borrow_mut();
        processes.push((program.to_string(), false));
        Ok(processes.len() - 1)
    }

    fn wait(&self, process: usize, ms: Option<u64>) -> bool {
        self.log(match ms {
            Some(ms) => format!("wait {process} {ms}"),
            None => format!("wait {process}"),
        });
        let program = self.processes.borrow()[process].0.clone();
        !self.hanging.contains(&program)
    }

    fn exit_code(&self, process: usize) -> Option<i64> {
        let (program, killed) = self.processes.borrow()[process].clone();
        if killed {
            return Some(-1);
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

    fn run_quiet(&self, program: &str, args: &[&str]) -> io::Result<i64> {
        self.log(format!("{program} {}", args.join(" ")));
        if self.not_starting.iter().any(|p| p == program) {
            return Err(io::Error::from_raw_os_error(2));
        }
        Ok(self
            .run_codes
            .iter()
            .find(|(p, _)| *p == program)
            .map_or(1, |(_, code)| *code))
    }

    fn stop_computer(&self) {
        self.log("Stop-Computer -Force".into());
    }
}
