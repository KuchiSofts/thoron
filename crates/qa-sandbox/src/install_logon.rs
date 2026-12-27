// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The script `thoron-qa sandbox-install-check` ran inside Windows Sandbox (its run.ps1), the `install-logon`
//! command of `thoron-qa-sandbox-inside`: Thoron's installer on a clean Windows, as a person runs it. Install, the
//! daily update task, the first start, an installed delta and an update over the running browser when the check
//! brought them, then the uninstall. Each finding goes to out\results.json as it is reached (out\trace.txt says
//! when), for the check to read on the PC; then the PC is shut down.

use std::io::{self, Write};

use thoron_common::powershell::{self, Ps};

use crate::logon::{self, Start, System};
use crate::sandbox_guides_check::NO_FILE_PATH;
use crate::shared::{Inside, INSIDE_PROGRAM};
use crate::without_admin;

/// What the Sandbox starts at logon (the .wsb's LogonCommand), a command of `thoron-qa-sandbox-inside`; the
/// installer check (thoron-qa) writes it into the configuration.
pub const LOGON: &str = thoron_qa::sandbox_install_check::LOGON;
/// The name of the daily update task, without the account's SID.
pub const TASK: &str = "ThoronUpdateTaskUser";
/// Every install's arguments: `--silent`, as without it the installer waits for its Install and OK buttons.
pub const INSTALL_ARGS: [&str; 3] = ["--silent", "--do-not-launch-chrome", "--verbose-logging"];
/// Thoron's own uninstaller, no question asked.
pub const UNINSTALL_ARGS: [&str; 3] = ["--uninstall", "--force-uninstall", "--verbose-logging"];
/// The task's program run directly, as Task Scheduler runs it each day.
pub const SCHEDULED_ARGS: [&str; 2] = ["--scheduled", "--variant=win-x64-avx2"];
/// The program the task is changed to when a person switches it off.
/// Whether a registry name is this ProgID, alone or with a per-user suffix (`ThoronSVG` or `ThoronSVG.<suffix>`),
/// case ignored.
pub fn is_prog_id(name: &str, prog_id: &str) -> bool {
    match name.get(..prog_id.len()) {
        Some(head) if head.eq_ignore_ascii_case(prog_id) => {
            let rest = &name[prog_id.len()..];
            rest.is_empty() || (rest.len() > 1 && rest.starts_with('.'))
        }
        _ => false,
    }
}

pub const OTHER_PROGRAM: &str = r"C:\Windows\System32\where.exe";
/// The task's fields read from its XML.
pub const TASK_FIELDS: [&str; 6] = [
    "Command",
    "Arguments",
    "LogonType",
    "RunLevel",
    "StartWhenAvailable",
    "Enabled",
];

/// Whether a task's findings say it is there.
fn found_in(task: &Ps) -> bool {
    matches!(task.get("found"), Some(Ps::Bool(true)))
}

/// A step's outcome: Err is the message of what threw.
type Step<T> = std::result::Result<T, String>;

/// `install-logon`, what the Sandbox runs at logon (run.ps1 was): the steps in the script's order, each finding
/// saved as it is reached; a step that threw ends the steps with its message as `error`. Then the installer's logs
/// and a look at TEMP are kept, and the PC is shut down. Under any other account than the Sandbox's it stops at once.
pub fn logon(system: &dyn System, out: &mut dyn Write) -> u8 {
    if let Some(code) = logon::outside_sandbox(system, out) {
        return code;
    }
    let script = Script::new(system);
    let mut r = Ps::Ordered(Vec::new());
    r.set("system_level", Ps::Bool(script.system_level));
    if let Err(error) = script.steps(&mut r) {
        r.set("error", Ps::Str(error));
    }
    script.keep_logs();
    r.set("temp_listing", script.temp_listing());
    r.set("done", Ps::Bool(true));
    script.save(&r);
    system.stop_computer();
    0
}

fn logon_main(_args: &[String]) -> u8 {
    logon(&logon::Real::default(), &mut io::stdout())
}

/// What runs inside the Sandbox for this check.
pub const INSIDE: &[Inside] = &[(LOGON, logon_main)];

fn out_path(name: &str) -> String {
    logon::inside_path(&["out", name])
}

/// The last part of a path (`$item.Name`).
fn leaf(path: &str) -> &str {
    path.rsplit('\\').next().unwrap_or(path)
}

/// `$p.ExitCode`.
fn exit_of(system: &dyn System, p: usize) -> Ps {
    system.exit_code(p).map_or(Ps::Null, Ps::Int)
}

/// A .NET `\d`, as the script's patterns read the version folders (Chromium writes them in ASCII digits).
fn digit(c: char) -> bool {
    c.is_ascii_digit()
}

/// `\d+\.\d+\.\d+\.\d+` at the start of `chars`: how many it takes (the digits taken greedily).
fn version_at(chars: &[char]) -> Option<usize> {
    let mut at = 0;
    for part in 0..4 {
        if part > 0 {
            if chars.get(at) != Some(&'.') {
                return None;
            }
            at += 1;
        }
        let start = at;
        while chars.get(at).copied().is_some_and(digit) {
            at += 1;
        }
        if at == start {
            return None;
        }
    }
    Some(at)
}

/// `-match '^\d+\.\d+\.\d+\.\d+$'`: a version folder's name.
pub fn version_name(name: &str) -> bool {
    let chars: Vec<char> = name.chars().collect();
    let end = chars.len() - usize::from(chars.last() == Some(&'\n'));
    version_at(&chars[..end]) == Some(end)
}

/// Case ignored, as -match ignores it.
fn same_ci(a: &[char], b: &str) -> bool {
    a.len() == b.chars().count()
        && a.iter()
            .zip(b.chars())
            .all(|(x, y)| x.to_lowercase().eq(y.to_lowercase()))
}

/// `$file -match '\\Application\\(\d+\.\d+\.\d+\.\d+)\\'`: the version folder a module was loaded from.
pub fn module_version(file: &str) -> Option<String> {
    let chars: Vec<char> = file.chars().collect();
    let word = r"\Application\";
    let width = word.chars().count();
    (0..chars.len()).find_map(|start| {
        let rest = chars.get(start..)?;
        if rest.len() < width || !same_ci(&rest[..width], word) {
            return None;
        }
        let version = &rest[width..];
        let taken = version_at(version)?;
        (version.get(taken) == Some(&'\\')).then(|| version[..taken].iter().collect())
    })
}

/// `$text -match "<$field>([^<]*)</$field>"`: the text of a field of the task's XML (the first one), case ignored.
pub fn xml_field(text: &str, field: &str) -> Option<String> {
    let chars: Vec<char> = text.chars().collect();
    let open = format!("<{field}>");
    let close = format!("</{field}>");
    let (open_width, close_width) = (open.chars().count(), close.chars().count());
    (0..chars.len()).find_map(|start| {
        let rest = chars.get(start..)?;
        if rest.len() < open_width || !same_ci(&rest[..open_width], &open) {
            return None;
        }
        let inner = &rest[open_width..];
        let length = inner.iter().take_while(|c| **c != '<').count();
        let after = &inner[length..];
        (after.len() >= close_width && same_ci(&after[..close_width], &close)).then(|| inner[..length].iter().collect())
    })
}

/// `$line -match 'InstallerError\s+REG_DWORD\s+0x([0-9a-fA-F]+)'`: the hexadecimal digits of the status reg.exe
/// printed, case ignored.
pub fn status_digits(line: &str) -> Option<String> {
    let chars: Vec<char> = line.chars().collect();
    let take = |at: &mut usize, word: &str| -> bool {
        let width = word.chars().count();
        let fits = chars.get(*at..*at + width).is_some_and(|part| same_ci(part, word));
        if fits {
            *at += width;
        }
        fits
    };
    let spaces = |at: &mut usize| -> bool {
        let start = *at;
        while chars.get(*at).is_some_and(|c| c.is_whitespace()) {
            *at += 1;
        }
        *at > start
    };
    (0..chars.len()).find_map(|start| {
        let mut at = start;
        if !(take(&mut at, "InstallerError") && spaces(&mut at) && take(&mut at, "REG_DWORD") && spaces(&mut at))
            || !take(&mut at, "0x")
        {
            return None;
        }
        let digits: String = chars[at..].iter().take_while(|c| c.is_ascii_hexdigit()).collect();
        (!digits.is_empty()).then_some(digits)
    })
}

/// `[Convert]::ToInt32(<digits>, 16)`: the bits of a UInt32 as an Int32. Err: the words of what threw (measured).
pub fn convert_hex(digits: &str) -> Step<i32> {
    let mut value: u64 = 0;
    for c in digits.chars() {
        value = value * 16 + u64::from(c.to_digit(16).unwrap_or(0));
        if value > u64::from(u32::MAX) {
            return Err(
                "Exception calling \"ToInt32\" with \"2\" argument(s): \"Value was either too large or too \
                        small for a UInt32.\""
                    .into(),
            );
        }
    }
    Ok(value as u32 as i32)
}

/// `$v.text.Trim().Trim('"') -split '","'`: the fields of one line of `schtasks /FO CSV`.
pub fn csv_fields(text: &str) -> Vec<String> {
    text.trim().trim_matches('"').split("\",\"").map(String::from).collect()
}

/// The script's variables and its functions.
struct Script<'a> {
    system: &'a dyn System,
    /// For every user of the PC (`in\system-level`), else for this user.
    system_level: bool,
    level: Vec<String>,
    app: String,
    uninstall_key: &'static str,
    exe: String,
    data: String,
    marker: String,
    /// A snapshot's record next to `User Data` (ROADMAP S.27): the uninstall without "Also delete browsing data"
    /// keeps it.
    snapshot: String,
    task_name: String,
    /// The update is installed without administrator rights (`in\update-without-admin`, ROADMAP P3.54).
    without_admin: bool,
}

impl<'a> Script<'a> {
    fn new(system: &'a dyn System) -> Script<'a> {
        let system_level = system.exists(&logon::inside_path(&["in", "system-level"]));
        let app = if system_level {
            logon::join(&system.env("ProgramFiles"), r"Thoron\Application")
        } else {
            logon::join(&system.env("LOCALAPPDATA"), r"Thoron\Application")
        };
        let data = logon::join(&system.env("LOCALAPPDATA"), r"Thoron\User Data");
        Script {
            system,
            system_level,
            level: if system_level {
                vec!["--system-level".to_string()]
            } else {
                Vec::new()
            },
            exe: logon::join(&app, "thoron.exe"),
            marker: logon::join(&data, r"Default\sandbox-marker.txt"),
            snapshot: logon::join(
                &system.env("LOCALAPPDATA"),
                r"Thoron\Snapshots\sandbox-check\snapshot.json",
            ),
            app,
            uninstall_key: if system_level { "HKLM:" } else { "HKCU:" },
            data,
            task_name: format!("{TASK}{}", system.user_sid()),
            without_admin: system.exists(&logon::inside_path(&["in", "update-without-admin"])),
        }
    }

    /// The task the install makes when Windows refuses a change of the first one (ROADMAP P3.54).
    fn own_task(&self) -> String {
        format!("{}-own", self.task_name)
    }

    /// The script's `Save`: the findings so far, ConvertTo-Json -Depth 5.
    fn save(&self, r: &Ps) {
        logon::save(self.system, &out_path("results.json"), r, 5);
    }

    fn trace(&self, text: &str) {
        logon::trace(self.system, &logon::inside_path(&["out"]), text);
    }

    /// The script's `Mark`: the step reached, saved and traced.
    fn mark(&self, r: &mut Ps, step: &str) {
        r.set("reached", Ps::from(step));
        self.save(r);
        self.trace(&format!("step: {step}"));
    }

    /// The script's `Busy`: the installer's and the browser's processes that run, with their command lines.
    fn busy(&self) -> String {
        self.system
            .cim_processes()
            .into_iter()
            .filter(|(_, name, _)| {
                let name = name.to_lowercase();
                ["setup", "installer", "thoron"].iter().any(|word| name.contains(word))
            })
            .map(|(pid, name, line)| format!("{pid} {name} {line}"))
            .collect::<Vec<_>>()
            .join(" | ")
    }

    /// The script's `Timed`: a program that shows a dialog would wait for ever, so it gets `seconds`, then it is
    /// stopped. Its exit code, or "timeout". Err: Start-Process threw.
    fn timed(&self, file: &str, args: &[String], seconds: u64) -> Step<Ps> {
        let system = self.system;
        self.trace(&format!("run {file} {}", args.join(" ")));
        if file.is_empty() {
            return Err(NO_FILE_PATH.into());
        }
        let p = system
            .start(file, args, &Start::default())
            .map_err(|e| logon::start_failed(&e))?;
        let until = system.now_ms() + seconds as i64 * 1000;
        let mut next = system.now_ms() + 30_000;
        while !system.wait(p, Some(0)) && system.now_ms() < until {
            system.sleep(2000);
            if system.now_ms() >= next {
                self.trace(&format!("still running: {}", self.busy()));
                next = system.now_ms() + 30_000;
            }
        }
        if !system.wait(p, Some(0)) {
            self.trace(&format!("stopped after {seconds} s: {}", self.busy()));
            system.kill(p);
            return Ok(Ps::from("timeout"));
        }
        let code = exit_of(system, p);
        self.trace(&format!("ended with {}", code.text()));
        Ok(code)
    }

    /// The script's `Install`: the installer in `in\<folder>` copied to the Sandbox's own disk (it unpacks next to
    /// itself, and the shared folder is read-only: there it ends with 109, UNABLE_TO_GET_WORK_DIRECTORY) and run.
    fn install(&self, folder: &str) -> Step<Ps> {
        self.install_as(folder, !self.without_admin || folder != "update")
    }

    fn install_as(&self, folder: &str, admin: bool) -> Step<Ps> {
        let system = self.system;
        let shared = logon::first_named(system, &logon::inside_path(&["in", folder]), ".exe");
        let name = shared.as_deref().map(leaf).unwrap_or_default();
        let copy = logon::join(&system.env("TEMP"), &format!("{folder}-{name}"));
        self.trace(&format!("copy {name} to the Sandbox's disk"));
        let shared = shared.ok_or(logon::NULL_PATH)?;
        if let Err(e) = system.copy(&shared, &copy) {
            eprintln!("Copy-Item : {}", logon::system_message(&e));
        }
        let mut args: Vec<String> = INSTALL_ARGS.iter().map(|a| a.to_string()).collect();
        args.extend(self.level.iter().cloned());
        self.timed_as(&copy, &args, admin)
    }

    /// An installer or uninstaller run with the Sandbox's administrator rights, or without them (`without-admin`).
    fn timed_as(&self, file: &str, args: &[String], admin: bool) -> Step<Ps> {
        if admin {
            return self.timed(file, args, 300);
        }
        let mut all = vec![without_admin::COMMAND.to_string(), file.to_string()];
        all.extend(args.iter().cloned());
        let inside = logon::inside_path(&["in", "tools", &format!("{INSIDE_PROGRAM}.exe")]);
        self.timed(&inside, &all, 300)
    }

    /// The script's `Entry`: Thoron's entry among the installed programs (DisplayName and DisplayVersion).
    /// Chromium writes a system install's entry in the registry's 32-bit view (WOW6432Node).
    fn entry(&self) -> Option<(String, String)> {
        let keys = [
            format!(
                r"{}\Software\Microsoft\Windows\CurrentVersion\Uninstall",
                self.uninstall_key
            ),
            format!(
                r"{}\Software\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall",
                self.uninstall_key
            ),
        ];
        keys.iter().find_map(|key| {
            self.system
                .subkeys(key)
                .unwrap_or_default()
                .into_iter()
                .find_map(|name| {
                    let item = format!(r"{key}\{name}");
                    let display = self.system.registry_text(&item, "DisplayName");
                    display
                        .to_lowercase()
                        .contains("thoron")
                        .then(|| (display, self.system.registry_text(&item, "DisplayVersion")))
                })
        })
    }

    /// The script's `InstallerStatus`: the status the installer kept for its last run, wherever the build's key is,
    /// read with reg.exe and a time limit (PowerShell's own registry reader hung on HKLM\Software\Thoron after an
    /// update of an install for every user). $null when none was kept. Err: what threw.
    fn installer_status(&self) -> Step<Ps> {
        let system = self.system;
        let hive = if self.system_level { "HKLM" } else { "HKCU" };
        for view in ["/reg:64", "/reg:32"] {
            let word: String = view.chars().filter(|c| c.is_alphanumeric() || *c == '_').collect();
            let file = logon::join(&system.env("TEMP"), &format!("status{word}.txt"));
            self.trace(&format!(r"status: reg query {hive}\Software\Thoron {view}"));
            let args = [
                "query".to_string(),
                format!(r"{hive}\Software\Thoron"),
                "/s".to_string(),
                "/v".to_string(),
                "InstallerError".to_string(),
                view.to_string(),
            ];
            let how = Start {
                no_new_window: true,
                stdout: Some(file.clone()),
                ..Start::default()
            };
            let q = system
                .start("reg.exe", &args, &how)
                .map_err(|e| logon::start_failed(&e))?;
            if !system.wait(q, Some(30_000)) {
                system.kill(q);
                self.trace("status: reg.exe hung");
                continue;
            }
            let lines = logon::read_text_default(system, &file)
                .map(|text| logon::lines_of(&text))
                .unwrap_or_default();
            let line = lines
                .into_iter()
                .find(|line| line.to_lowercase().contains("installererror"));
            if let Some(digits) = line.as_deref().and_then(status_digits) {
                self.trace(&format!("status: {}", line.unwrap_or_default().trim()));
                return convert_hex(&digits).map(|status| Ps::Int(i64::from(status)));
            }
        }
        self.trace("status: none kept");
        Ok(Ps::Null)
    }

    /// The script's `Schtasks`: schtasks.exe with a time limit; its exit code (or "timeout") and what it printed.
    fn schtasks(&self, args: &[&str], label: &str) -> Step<(Ps, String)> {
        let system = self.system;
        let file = out_path(&format!("schtasks-{label}.txt"));
        let how = Start {
            no_new_window: true,
            stdout: Some(file.clone()),
            stderr: Some(out_path(&format!("schtasks-{label}-error.txt"))),
            ..Start::default()
        };
        let args: Vec<String> = args.iter().map(|a| a.to_string()).collect();
        let q = system
            .start("schtasks.exe", &args, &how)
            .map_err(|e| logon::start_failed(&e))?;
        if !system.wait(q, Some(30_000)) {
            system.kill(q);
            return Ok((Ps::from("timeout"), String::new()));
        }
        let text = logon::read_text_default(system, &file).unwrap_or_default();
        Ok((exit_of(system, q), text))
    }

    /// The script's `Task`: the update task as Task Scheduler keeps it (whether it is there, and its fields).
    fn task(&self, label: &str) -> Step<Ps> {
        self.task_named(&self.task_name, label)
    }

    fn task_named(&self, name: &str, label: &str) -> Step<Ps> {
        self.trace(&format!("task: query ({label})"));
        let (exit, text) = self.schtasks(&["/Query", "/TN", name, "/XML"], label)?;
        let mut t = Ps::Ordered(Vec::new());
        t.set("found", Ps::Bool(matches!(exit, Ps::Int(0))));
        for field in TASK_FIELDS {
            if let Some(value) = xml_field(&text, field) {
                t.set(field, Ps::Str(value));
            }
        }
        Ok(t)
    }

    /// The script's `RunTask`: the task started as Task Scheduler starts it, its state read every 5 s while it
    /// runs (up to 120 s), and how its program ended as Task Scheduler's own PowerShell commands see it.
    fn run_task(&self, name: &str) -> Step<Ps> {
        let system = self.system;
        self.trace("task: run");
        let (run_exit, _) = self.schtasks(&["/Run", "/TN", name], "run")?;
        let until = system.now_ms() + 120_000;
        let (status, last) = loop {
            system.sleep(5000);
            // "HostName","TaskName","Next Run Time","Status","Logon Mode","Last Run Time","Last Result",...
            let (_, text) = self.schtasks(&["/Query", "/TN", name, "/V", "/FO", "CSV", "/NH"], "state")?;
            let fields = csv_fields(&text);
            let (status, last) = if fields.len() > 6 {
                (fields[3].clone(), fields[6].clone())
            } else {
                (String::new(), String::new())
            };
            if !(status.eq_ignore_ascii_case("Running") && system.now_ms() < until) {
                break (status, last);
            }
        };
        let info = system.task_info(name);
        let result = info.as_ref().map(|(result, _)| result.to_string()).unwrap_or_default();
        self.trace(&format!("task: {status}, last result {last}, {result}"));
        let mut out = Ps::Ordered(Vec::new());
        out.set("run_exit", run_exit);
        out.set("status", Ps::Str(status));
        out.set("last_result", Ps::Str(last));
        out.set(
            "last_task_result",
            info.as_ref().map_or(Ps::Null, |(result, _)| Ps::Int(*result)),
        );
        out.set("last_run", Ps::Str(info.map(|(_, at)| at).unwrap_or_default()));
        Ok(out)
    }

    /// The script's `Versions`: the version folders of the program's folder.
    fn versions(&self) -> Vec<String> {
        self.system
            .list(&self.app)
            .unwrap_or_default()
            .into_iter()
            .filter(|item| item.folder && !item.hidden && version_name(&item.name))
            .map(|item| item.name)
            .collect()
    }

    /// The script's `Windows`: the browser's processes that have a main window, with it.
    fn windows(&self) -> Vec<(u32, isize)> {
        self.system
            .pids("thoron")
            .into_iter()
            .filter_map(|pid| self.system.main_windows_of(&[pid]).first().map(|window| (pid, *window)))
            .collect()
    }

    /// The script's `Started`: a normal start with a window (headless would use a throwaway profile in TEMP), then
    /// 25 s; whether a window is there. Err: Start-Process threw.
    fn started(&self) -> Step<bool> {
        let args = ["--no-first-run", "about:blank"].map(String::from);
        self.system
            .start(&self.exe, &args, &Start::default())
            .map_err(|e| logon::start_failed(&e))?;
        self.system.sleep(25_000);
        Ok(!self.windows().is_empty())
    }

    /// The script's `Loaded`: the version folder the browser window's process runs from ("" when none is seen).
    fn loaded(&self) -> String {
        for (pid, _) in self.windows() {
            if let Some(version) = self.system.modules(pid).iter().find_map(|file| module_version(file)) {
                return version;
            }
        }
        String::new()
    }

    /// The script's `Close`: the way a person closes it, so Thoron writes its profile as it does for them; whether it
    /// ended by itself within 30 s (what is left is ended).
    fn close(&self) -> bool {
        let system = self.system;
        for (_, window) in self.windows() {
            system.close_window(window);
        }
        let closing = system.now_ms() + 30_000;
        while system.running("thoron") && system.now_ms() < closing {
            system.sleep(1000);
        }
        let by_itself = !system.running("thoron");
        system.kill_named("thoron");
        system.sleep(3000);
        by_itself
    }

    fn browsers(&self) -> Ps {
        Ps::Int(self.system.pids("thoron").len() as i64)
    }

    /// Each file type's registration (B.5): its ProgID's icon ("" when the ProgID is not there) and whether the
    /// type offers the ProgID (a value of that name in its OpenWithProgids). A per-user install names its ProgIDs
    /// with the user's suffix (ThoronSVG.<suffix>), so a name counts with or without one.
    fn file_types(&self) -> Ps {
        let classes = format!(r"{}\Software\Classes", self.uninstall_key);
        let keys = self.system.subkeys(&classes).unwrap_or_default();
        Ps::ordered(
            thoron_qa::sandbox_install_check::FILE_TYPES
                .iter()
                .map(|(extension, prog_id, _)| {
                    let icon = keys
                        .iter()
                        .find(|name| is_prog_id(name, prog_id))
                        .map(|name| self.system.registry_text(&format!(r"{classes}\{name}\DefaultIcon"), ""))
                        .unwrap_or_default();
                    let listed = self
                        .system
                        .value_names(&format!(r"{classes}\{extension}\OpenWithProgids"))
                        .unwrap_or_default()
                        .iter()
                        .any(|name| is_prog_id(name, prog_id));
                    (
                        *extension,
                        Ps::ordered([("icon", Ps::Str(icon)), ("listed", Ps::Bool(listed))]),
                    )
                }),
        )
    }

    fn list_of(names: Vec<String>) -> Ps {
        Ps::List(names.into_iter().map(Ps::Str).collect())
    }

    /// The steps, in the script's order. Err: what threw.
    fn steps(&self, r: &mut Ps) -> Step<()> {
        let system = self.system;
        self.mark(r, "install");
        r.set("install_exit", self.install("install")?);
        r.set("program", Ps::Bool(system.exists(&self.exe)));
        r.set("version_folders", Self::list_of(self.versions()));
        let entry = self.entry();
        r.set("entry", Ps::Bool(entry.is_some()));
        if let Some((name, version)) = entry {
            r.set("entry_name", Ps::Str(name));
            r.set("entry_version", Ps::Str(version));
        }
        r.set("file_types", self.file_types());

        self.mark(r, "task");
        let task = self.task("install")?;
        let found = found_in(&task);
        let command = match task.get("Command") {
            Some(Ps::Str(command)) => command.clone(),
            _ => String::new(),
        };
        r.set("task", task);
        if found {
            r.set("task_run", self.run_task(&self.task_name)?);
            // ThoronSetup's daily look run directly, for its exit code
            let args: Vec<String> = SCHEDULED_ARGS.iter().map(|a| a.to_string()).collect();
            r.set("task_direct", self.timed(&command, &args, 120)?);
            // a person switches the task off (and something changed it); installing again keeps it off
            self.mark(r, "task: switched off, installed again");
            let switched = match system.switch_task_off(&self.task_name, OTHER_PROGRAM) {
                Ok(()) => Ps::Int(0),
                Err(error) => Ps::Str(error),
            };
            r.set("task_switched_off", switched);
            r.set("task_install_again", self.install("install")?);
            r.set("task_again", self.task("again")?);
        }

        self.mark(r, "start");
        let started = self.started()?;
        r.set("started", Ps::Bool(started));
        r.set("window", Ps::Bool(started));
        self.mark(r, "close");
        r.set("closed_by_itself", Ps::Bool(self.close()));
        r.set(
            "profile",
            Ps::Bool(system.exists(&logon::join(&self.data, "Local State"))),
        );
        if let Err(e) = system.make_dirs(&logon::join(&self.data, "Default")) {
            eprintln!("New-Item : {}", logon::system_message(&e));
        }
        if let Err(e) = logon::set_content_ascii(system, &self.marker, "kept") {
            eprintln!("Set-Content : {}", logon::system_message(&e));
        }
        let snapshot_folder = self.snapshot.rsplit_once('\\').map_or("", |(folder, _)| folder);
        if let Err(e) = system.make_dirs(snapshot_folder) {
            eprintln!("New-Item : {}", logon::system_message(&e));
        }
        if let Err(e) = logon::set_content_ascii(system, &self.snapshot, "{}") {
            eprintln!("Set-Content : {}", logon::system_message(&e));
        }
        if system.exists(&logon::inside_path(&["in", "delta"])) {
            self.delta(r)?;
        }
        if system.exists(&logon::inside_path(&["in", "update"])) {
            self.update(r)?;
        }

        let setup = logon::walk(system, &self.app)
            .into_iter()
            .find(|(_, item)| item.name.eq_ignore_ascii_case("setup.exe"))
            .map(|(path, _)| path);
        r.set("setup_found", Ps::Bool(setup.is_some()));
        self.mark(r, "uninstall");
        if let Some(setup) = setup {
            let mut args: Vec<String> = UNINSTALL_ARGS.iter().map(|a| a.to_string()).collect();
            args.extend(self.level.iter().cloned());
            r.set("uninstall_exit", self.timed_as(&setup, &args, !self.without_admin)?);
        }
        system.sleep(5000);
        r.set("program_after", Ps::Bool(system.exists(&self.exe)));
        r.set("entry_after", Ps::Bool(self.entry().is_some()));
        r.set("file_types_after", self.file_types());
        r.set("profile_after", Ps::Bool(system.exists(&self.marker)));
        r.set(
            "local_state_after",
            Ps::Bool(system.exists(&logon::join(&self.data, "Local State"))),
        );
        r.set("snapshots_after", Ps::Bool(system.exists(&self.snapshot)));
        let mut left = found_in(&self.task("uninstall")?);
        if self.without_admin {
            left |= found_in(&self.task_named(&self.own_task(), "uninstall-own")?);
        }
        r.set("task_after", Ps::Bool(left));
        Ok(())
    }

    /// An installed copy's next version from a delta (P4.1): the updater makes it from the Application folder, and
    /// the newer setup.exe the delta made installs it.
    fn delta(&self, r: &mut Ps) -> Step<()> {
        let system = self.system;
        self.mark(r, "delta: apply");
        let folder = logon::inside_path(&["in", "delta"]);
        let delta = logon::first_named(system, &folder, ".delta");
        let tool = logon::join(&system.env("TEMP"), "thoron_update.exe");
        if let Err(e) = system.copy(&logon::join(&folder, "thoron_update.exe"), &tool) {
            eprintln!("Copy-Item : {}", logon::system_message(&e));
        }
        let delta_copy = logon::join(&system.env("TEMP"), delta.as_deref().map(leaf).unwrap_or_default());
        let delta = delta.ok_or(logon::NULL_PATH)?;
        if let Err(e) = system.copy(&delta, &delta_copy) {
            eprintln!("Copy-Item : {}", logon::system_message(&e));
        }
        // (Get-Content to.txt -Raw).Trim(): $null for a file that is empty or not there
        let to = logon::read_text_default(system, &logon::join(&folder, "to.txt"))
            .filter(|text| !text.is_empty())
            .ok_or(logon::NULL_METHOD)?
            .trim()
            .to_string();
        let from = self.versions().into_iter().next();
        r.set("delta_from", from.clone().map_or(Ps::Null, Ps::Str));
        r.set("delta_to", Ps::Str(to.clone()));
        // Chromium's command line: --name=value
        let args = [
            format!("--root={}", self.app),
            format!("--apply-installed-delta={delta_copy}"),
            format!("--from={}", from.unwrap_or_default()),
            format!("--version={to}"),
        ];
        r.set("delta_exit", self.timed(&tool, &args, 600)?);
        r.set("delta_folders", Self::list_of(self.versions()));
        let parent = self.app.rsplit_once('\\').map_or("", |(parent, _)| parent);
        let staging = system
            .list(&logon::join(parent, "Update"))
            .unwrap_or_default()
            .into_iter()
            .any(|item| !item.hidden && item.name.to_lowercase().ends_with(".staging"));
        r.set("delta_staging_left", Ps::Bool(staging));
        self.mark(r, "delta: start");
        r.set("delta_started", Ps::Bool(self.started()?));
        r.set("delta_runs", Ps::Str(self.loaded()));
        self.close();
        r.set("delta_marker_kept", Ps::Bool(system.exists(&self.marker)));
        r.set("delta_task", self.task("delta")?);
        Ok(())
    }

    /// The newer build installed while the older one runs: Chromium leaves new_thoron.exe beside thoron.exe and
    /// swaps them when the browser closes (or at its next start).
    fn update(&self, r: &mut Ps) -> Step<()> {
        let system = self.system;
        let new_exe = logon::join(&self.app, "new_thoron.exe");
        self.mark(r, "update: start the older version");
        r.set("update_started", Ps::Bool(self.started()?));
        r.set("update_from", Ps::Str(self.loaded()));
        r.set("update_browser_before", self.browsers());
        self.trace(&format!("before the update: {}", self.busy()));
        self.mark(r, "update: install the newer version");
        r.set("update_exit", self.install("update")?);
        r.set("update_browser_after", self.browsers());
        self.trace(&format!("after the update: {}", self.busy()));
        // how the browser last ended, as it wrote it: "SessionEnded" when it saved its session and exited,
        // "Crashed" while it runs or when it was ended from outside
        let exit_type = logon::read_text_default(system, &logon::join(&self.data, r"Default\Preferences"))
            .and_then(|text| powershell::convert_from_json(&text).ok())
            .map(|prefs| {
                let kind = prefs.get("profile").and_then(|profile| profile.get("exit_type"));
                kind.map(Ps::text).unwrap_or_default()
            });
        r.set("update_exit_type", exit_type.clone().map_or(Ps::Null, Ps::Str));
        self.trace(&format!(
            "exit type after the update: {}",
            exit_type.unwrap_or_default()
        ));
        r.set("update_status", self.installer_status()?);
        self.trace("look for new_thoron.exe");
        r.set("update_new_exe_while_running", Ps::Bool(system.exists(&new_exe)));
        self.trace("list the version folders");
        r.set("update_folders_while_running", Self::list_of(self.versions()));
        self.mark(r, "update: close the older version");
        r.set("update_closed_by_itself", Ps::Bool(self.close()));
        r.set("update_new_exe_after_close", Ps::Bool(system.exists(&new_exe)));
        self.mark(r, "update: start again");
        r.set("update_restarted", Ps::Bool(self.started()?));
        r.set("update_to", Ps::Str(self.loaded()));
        self.mark(r, "update: close again");
        self.close();
        r.set("update_new_exe_after", Ps::Bool(system.exists(&new_exe)));
        r.set("update_folders_after", Self::list_of(self.versions()));
        r.set("update_marker_kept", Ps::Bool(system.exists(&self.marker)));
        r.set(
            "update_local_state",
            Ps::Bool(system.exists(&logon::join(&self.data, "Local State"))),
        );
        if !self.without_admin {
            r.set("update_task", self.task("update")?);
            return Ok(());
        }
        // P3.54: the first task is the administrators', so the update made one of its own. The first was switched
        // off above, so this one is off as well; on, it runs
        r.set("update_first_task", self.task("update")?);
        let own = self.own_task();
        r.set("update_task", self.task_named(&own, "update-own")?);
        r.set(
            "update_task_on",
            self.schtasks(&["/Change", "/TN", &own, "/ENABLE"], "own-on")?.0,
        );
        r.set("update_task_run", self.run_task(&own)?);
        let command = match r.get("update_task").and_then(|task| task.get("Command")) {
            Some(Ps::Str(command)) => command.clone(),
            _ => String::new(),
        };
        let args: Vec<String> = SCHEDULED_ARGS.iter().map(|a| a.to_string()).collect();
        r.set("update_task_direct", self.timed(&command, &args, 120)?);

        // switched off by the person, it stays off at the next update, which is refused the first task again
        self.mark(r, "update: own task switched off, installed again");
        r.set(
            "update_task_off",
            self.schtasks(&["/Change", "/TN", &own, "/DISABLE"], "own-off")?.0,
        );
        r.set("update_again", self.install("update")?);
        r.set("update_task_again", self.task_named(&own, "again-own")?);
        // with administrator rights the first task is taken, still off, the own one goes, and the person may change
        // the first from then on: the install after it needs no task of its own
        self.mark(r, "update: installed again with administrator rights, then without");
        r.set("update_admin", self.install_as("update", true)?);
        r.set("update_admin_task", self.task("admin")?);
        r.set("update_admin_own", self.task_named(&own, "admin-own")?);
        r.set("update_last", self.install("update")?);
        r.set("update_last_task", self.task("last")?);
        r.set("update_last_own", self.task_named(&own, "last-own")?);
        let folder = self.app.rsplit_once('\\').map_or("", |(folder, _)| folder);
        let log = logon::read_text_default(system, &logon::join(folder, r"Update\update.log")).unwrap_or_default();
        r.set(
            "update_log_task",
            Self::list_of(
                log.lines()
                    .filter(|l| l.contains(" daily_task "))
                    .map(String::from)
                    .collect(),
            ),
        );
        Ok(())
    }

    /// The installer's logs, wherever it wrote them (the first 20 of each place), copied into out as log-<name>.
    fn keep_logs(&self) {
        let system = self.system;
        let windows = system.env("WINDIR");
        let places = [
            system.env("TEMP"),
            logon::join(&windows, "Temp"),
            logon::join(&windows, "SystemTemp"),
            logon::join(&system.env("LOCALAPPDATA"), "Thoron"),
            logon::join(&system.env("ProgramFiles"), "Thoron"),
        ];
        for place in places {
            let logs = logon::walk(system, &place)
                .into_iter()
                .filter(|(_, item)| item.name.to_lowercase().ends_with(".log"))
                .take(20);
            for (path, item) in logs {
                let to = out_path(&format!("log-{}", item.name));
                // Copy-Item without -Recurse makes a folder it is given, empty
                let _ = if item.folder {
                    system.make_dirs(&to)
                } else {
                    system.copy(&path, &to)
                };
            }
        }
    }

    /// What TEMP holds (its first 40 items), each as "name length" (a folder has no length).
    fn temp_listing(&self) -> Ps {
        let temp = self.system.env("TEMP");
        let items = self.system.list(&temp).unwrap_or_default();
        Ps::List(
            items
                .into_iter()
                .filter(|item| !item.hidden)
                .take(40)
                .map(|item| {
                    let length = if item.folder {
                        None
                    } else {
                        self.system.file_size(&logon::join(&temp, &item.name))
                    };
                    let length = length.map(|n| n.to_string()).unwrap_or_default();
                    Ps::Str(format!("{} {length}", item.name))
                })
                .collect(),
        )
    }
}
