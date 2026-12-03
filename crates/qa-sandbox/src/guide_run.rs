// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! tools/qa/sandbox_chrome_passwords/guide_run.py, the `guide-run` command of `thoron-qa-sandbox-inside`. Inside
//! Windows Sandbox (`thoron-qa-sandbox sandbox-chrome-passwords-check`): docs/user/IMPORT.md section 4 followed as
//! a person would, with the guide's own tool.
//!
//! Chrome has one made-up saved password (put into a profile of its own through DevTools, which Chrome refuses on
//! its default profile, then that profile copied to Chrome's default place). Then the tool runs, and this program
//! does what the person does: presses Export passwords, answers Windows' password question, saves the file in
//! Downloads, gives the tool its path, presses Import passwords in Thoron, picks the file, and presses Enter.
//! Writes guide.json. The buttons and Windows' password question are UI Automation's work, done by this program's
//! own commands `guide-click` and `guide-setpw` (click.ps1 and setpw.ps1 were), each run as a program of its own.

use std::io::Write;

use crate::shared::{Inside, INSIDE_PROGRAM, TOOLS_INSIDE};

/// What runs inside the Sandbox for the check.
pub const INSIDE: &[Inside] = &[("guide-run", main)];

pub const IN: &str = r"C:\ThoronTest\in";
pub const OUT: &str = r"C:\ThoronTest\out";
pub const CHROME: &str = r"C:\Program Files\Google\Chrome\Application\chrome.exe";

/// Why the program refuses to run here: it copies a profile over Chrome's own and drives the screen, so it stops at
/// once anywhere but in Windows Sandbox (whose account is WDAGUtilityAccount).
pub fn refusal(username: &str) -> Option<&'static str> {
    if username.to_lowercase() != "wdagutilityaccount" {
        Some("only inside Windows Sandbox")
    } else {
        None
    }
}

/// `guide-run`: the guide followed; the exit status.
pub fn main(_args: &[String]) -> u8 {
    let user = std::env::var("USERNAME").unwrap_or_default();
    main_with(&user, &mut std::io::stderr())
}

/// `guide-run` for the account `username`: it checks the account before it reads anything.
pub fn main_with(username: &str, err: &mut dyn Write) -> u8 {
    if let Some(why) = refusal(username) {
        let _ = writeln!(err, "{why}");
        return 1;
    }
    imp::run(err)
}

/// `pids_of()`'s reading of `tasklist /fo csv /nh`: the second column of each line with three columns or more.
pub fn pids_in(listing: &str) -> thoron_qa::Result<std::collections::HashSet<u32>> {
    let mut pids = std::collections::HashSet::new();
    for line in thoron_qa::py::splitlines(listing) {
        if line.matches("\",\"").count() >= 2 {
            let field = line.split("\",\"").nth(1).unwrap_or_default();
            let pid = thoron_qa::py::int(field).ok_or_else(|| {
                thoron_qa::Error::Value(format!(
                    "invalid literal for int() with base 10: {}",
                    thoron_common::python::repr(field)
                ))
            })?;
            pids.insert(pid as u32);
        }
    }
    Ok(pids)
}

/// The last `count` characters of `text` (`text[-count:]`).
pub fn tail(text: &str, count: usize) -> String {
    let chars: Vec<char> = text.chars().collect();
    chars[chars.len().saturating_sub(count)..].iter().collect()
}

/// Export passwords in Chrome, pressed by its HTML id: `guide-click`'s command line (click.ps1's arguments).
pub const EXPORT: [&str; 7] = [
    "guide-click",
    "-Process",
    "chrome",
    "-Id",
    "exportPasswordsButton",
    "-Seconds",
    "90",
];
/// Import passwords in Thoron, pressed by its HTML id.
pub const IMPORT: [&str; 7] = [
    "guide-click",
    "-Process",
    "thoron",
    "-Id",
    "selectFileButtonLinkRow",
    "-Seconds",
    "90",
];

/// Windows' password question answered with `password`: `guide-setpw`'s command line (setpw.ps1's arguments).
pub fn setpw_args(password: &str) -> [&str; 3] {
    ["guide-setpw", "-Password", password]
}

/// The command line of a helper of the guide: the program inside, from the tools the check copied in, with the
/// command and its arguments (where the guide ran `powershell -NoProfile -ExecutionPolicy Bypass -File
/// <IN>\<script> args` with click.ps1 or setpw.ps1).
pub fn helper_command(args: &[&str]) -> Vec<String> {
    std::iter::once(format!("{TOOLS_INSIDE}\\{INSIDE_PROGRAM}.exe"))
        .chain(args.iter().map(|a| a.to_string()))
        .collect()
}

#[cfg(not(windows))]
mod imp {
    use std::io::Write;

    pub fn run(err: &mut dyn Write) -> u8 {
        let _ = writeln!(err, "the guide run is Windows only");
        1
    }
}

#[cfg(all(windows, test))]
pub(crate) use imp::wait_child;
#[cfg(windows)]
pub(crate) use imp::{key, pids_of, VK_RETURN};

#[cfg(windows)]
mod imp {
    use std::collections::HashSet;
    use std::fs;
    use std::io::Write;
    use std::path::{Path, PathBuf};
    use std::process::{Command, Stdio};

    use serde_json::{json, Map, Value};
    use thoron_qa::cdp::WebSocket;
    use thoron_qa::error::{Error, Result};
    use thoron_qa::process::{self, Process};
    use thoron_qa::win::{self, Hwnd};
    use thoron_qa::{files, http, py};

    use super::{helper_command, pids_in, setpw_args, tail, CHROME, EXPORT, IMPORT, IN, OUT};
    use crate::sandbox_chrome_passwords_check::{SITE, TOOL, USER};

    #[repr(C)]
    struct KeyboardInput {
        vk: u16,
        scan: u16,
        flags: u32,
        time: u32,
        extra: usize,
    }

    /// INPUT with its keyboard part, padded to the size of the union's largest member (MOUSEINPUT).
    #[repr(C)]
    struct Input {
        kind: u32,
        ki: KeyboardInput,
        pad: [u8; 8],
    }

    #[link(name = "user32")]
    extern "system" {
        fn SendInput(count: u32, inputs: *const Input, size: i32) -> u32;
        fn SetForegroundWindow(hwnd: Hwnd) -> i32;
        fn GetWindowTextLengthW(hwnd: Hwnd) -> i32;
        fn IsWindowVisible(hwnd: Hwnd) -> i32;
        fn SendMessageW(hwnd: Hwnd, message: u32, w: usize, l: isize) -> isize;
        fn PostMessageW(hwnd: Hwnd, message: u32, w: usize, l: isize) -> i32;
    }

    const WM_CLOSE: u32 = 0x0010;
    const WM_COMMAND: u32 = 0x0111;
    const KEYEVENTF_KEYUP: u32 = 2;
    const KEYEVENTF_UNICODE: u32 = 4;
    pub(crate) const VK_RETURN: u16 = 0x0D;
    const VK_CONTROL: u16 = 0x11;
    const VK_MENU: u16 = 0x12;

    fn send(vk: u16, scan: u16, flags: u32) {
        let input = Input {
            kind: 1,
            ki: KeyboardInput {
                vk,
                scan,
                flags,
                time: 0,
                extra: 0,
            },
            pad: [0; 8],
        };
        // SAFETY: one INPUT of the size given, alive for the call.
        unsafe { SendInput(1, &input, std::mem::size_of::<Input>() as i32) };
    }

    pub(crate) fn key(vk: u16, up: bool) {
        send(vk, 0, if up { KEYEVENTF_KEYUP } else { 0 });
    }

    /// Each character typed as a Unicode key, down and up.
    fn type_text(text: &str) {
        for unit in text.encode_utf16() {
            for flags in [KEYEVENTF_UNICODE, KEYEVENTF_UNICODE | KEYEVENTF_KEYUP] {
                send(0, unit, flags);
            }
            py::sleep(0.03);
        }
    }

    fn to_front(hwnd: Hwnd) {
        key(VK_MENU, false);
        // SAFETY: a plain call on a window handle; a window that is gone makes it fail, nothing else.
        unsafe { SetForegroundWindow(hwnd) };
        key(VK_MENU, true);
    }

    fn visible(hwnd: Hwnd) -> bool {
        // SAFETY: a plain query of a window handle.
        unsafe { IsWindowVisible(hwnd) != 0 }
    }

    fn text_length(hwnd: Hwnd) -> i32 {
        // SAFETY: a plain query of a window handle.
        unsafe { GetWindowTextLengthW(hwnd) }
    }

    /// Visible top-level windows, topmost first: (class, hwnd, pid).
    fn windows() -> Vec<(String, Hwnd, u32)> {
        win::top_level_windows()
            .into_iter()
            .filter(|&h| visible(h))
            .map(|h| (win::class_name(h), h, win::window_pid(h)))
            .collect()
    }

    pub(crate) fn pids_of(name: &str) -> Result<HashSet<u32>> {
        let listing = process::run(
            Command::new("tasklist").args(["/fo", "csv", "/nh", "/fi", &format!("IMAGENAME eq {name}")]),
            None,
        )?;
        pids_in(&listing.text())
    }

    fn wait_window(class: &str, name: Option<&str>, seconds: f64) -> Result<Option<Hwnd>> {
        let end = py::monotonic() + seconds;
        while py::monotonic() < end {
            let pids = match name {
                Some(name) => Some(pids_of(name)?),
                None => None,
            };
            for (c, h, pid) in windows() {
                if c == class && pids.as_ref().is_none_or(|p| p.contains(&pid)) {
                    return Ok(Some(h));
                }
            }
            py::sleep(1.0);
        }
        Ok(None)
    }

    /// Brings the dialog to the front and types `text` where its focus is (the file name), then Enter.
    fn type_into(hwnd: Hwnd, text: &str) {
        to_front(hwnd);
        py::sleep(1.0);
        // Ctrl+A: the proposed name is replaced
        key(VK_CONTROL, false);
        key(0x41, false);
        key(0x41, true);
        key(VK_CONTROL, true);
        type_text(text);
        py::sleep(0.5);
        key(VK_RETURN, false);
        key(VK_RETURN, true);
    }

    /// In the browser window the tool brought up (the topmost of `name`), or in one of `only`: Ctrl+L, the
    /// address, Enter.
    fn address_bar(name: &str, url: &str, only: Option<&HashSet<Hwnd>>) -> Result<bool> {
        let pids = pids_of(name)?;
        for (c, h, pid) in windows() {
            if c == "Chrome_WidgetWin_1"
                && pids.contains(&pid)
                && text_length(h) > 0
                && only.is_none_or(|o| o.contains(&h))
            {
                to_front(h);
                py::sleep(1.0);
                key(VK_CONTROL, false);
                key(0x4C, false);
                key(0x4C, true);
                key(VK_CONTROL, true);
                py::sleep(0.5);
                type_text(url);
                py::sleep(0.5);
                key(VK_RETURN, false);
                key(VK_RETURN, true);
                py::sleep(5.0);
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// A helper of the guide ([`helper_command`]: `guide-click`, `guide-setpw`) run to its end: its exit code, and
    /// the end of what it wrote.
    fn helper(args: &[&str]) -> Result<(i64, String)> {
        let line = helper_command(args);
        let mut command = Command::new(&line[0]);
        command.args(&line[1..]);
        let done = process::run(&mut command, Some(120.0))?;
        let said = format!(
            "{} {}",
            py::strip(&done.text()),
            py::strip(&String::from_utf8_lossy(&done.stderr))
        );
        Ok((done.code, tail(py::strip(&said), 600)))
    }

    /// The findings, saved to guide.json after every step.
    struct Guide {
        out: Map<String, Value>,
        t0: f64,
    }

    impl Guide {
        fn save(&self) {
            let text = py::dumps_indent(&Value::Object(self.out.clone()), 1);
            let _ = files::write_text(&Path::new(OUT).join("guide.json"), &text);
        }

        fn set(&mut self, key: &str, value: Value) {
            self.out.insert(key.into(), value);
        }

        fn note(&mut self, what: Value) {
            let when = py::round(py::monotonic() - self.t0, 1);
            if let Some(Value::Array(timeline)) = self.out.get_mut("timeline") {
                timeline.push(json!([when, what]));
            }
            self.save();
        }
    }

    /// `proc.wait(timeout=seconds)` of a program started here: its exit code (Windows' as an unsigned number,
    /// as Python gives it), or TimeoutExpired naming the program and its arguments (`args`, Python's list).
    pub(crate) fn wait_child(child: &mut std::process::Child, args: &[String], seconds: f64) -> Result<i64> {
        let end = py::monotonic() + seconds;
        loop {
            if let Some(status) = child.try_wait()? {
                return Ok(status.code().map_or(1, |c| i64::from(c as u32)));
            }
            if py::monotonic() >= end {
                return Err(Error::Expired(format!(
                    "Command '{}' timed out after {} seconds",
                    thoron_common::python::list(args),
                    py::num(seconds)
                )));
            }
            py::sleep(0.05);
        }
    }

    /// The environment variable `name`, or KeyError as `os.environ[name]` raises it.
    fn env(name: &str) -> Result<String> {
        std::env::var(name).map_err(|_| Error::key(name))
    }

    pub fn run(err: &mut dyn Write) -> u8 {
        // what the Python script read before it started (an error here ends it with a traceback, no guide.json)
        let setup = (|| -> Result<(String, String, String)> {
            let password = py::strip(&fs::read_to_string(Path::new(IN).join("known.txt"))?).to_string();
            Ok((password, env("LOCALAPPDATA")?, env("USERPROFILE")?))
        })();
        let (password, local, profile) = match setup {
            Ok(found) => found,
            Err(e) => {
                let _ = writeln!(err, "{}: {e}", e.kind());
                return 1;
            }
        };
        let mut guide = Guide {
            out: Map::new(),
            t0: py::monotonic(),
        };
        guide.set("timeline", json!([]));
        if let Err(e) = follow(&mut guide, &password, &local, Path::new(&profile)) {
            guide.set("error", json!(format!("{}: {e}", crate::shared::type_name(&e))));
        }
        guide.set("finished", json!(true));
        guide.save();
        0
    }

    /// One made-up password in Chrome's default profile.
    fn seed_chrome(guide: &mut Guide, local: &str) -> Result<()> {
        let seed = r"C:\ChromeSeed";
        let mut chrome = Process::spawn(Command::new(CHROME).args([
            format!("--user-data-dir={seed}").as_str(),
            "--no-first-run",
            "--no-default-browser-check",
            "--remote-debugging-port=9337",
            "about:blank",
        ]))?;
        let mut version = None;
        for _ in 0..60 {
            match http::get_json("http://127.0.0.1:9337/json/version", 3.0) {
                Ok(found) => {
                    version = Some(found);
                    break;
                }
                Err(e) if e.is_os() => py::sleep(1.0),
                Err(e) => return Err(e),
            }
        }
        let page = http::put_json(
            "http://127.0.0.1:9337/json/new?chrome://password-manager/passwords",
            10.0,
        )?;
        py::sleep(4.0);
        let socket = |target: &Value| -> Result<String> {
            target
                .get("webSocketDebuggerUrl")
                .map(py::str)
                .ok_or_else(|| Error::key("webSocketDebuggerUrl"))
        };
        let mut ws = WebSocket::new(&socket(&page)?)?;
        let expression = format!(
            "chrome.passwordsPrivate.addPassword({{url: '{SITE}', username: '{USER}', password: \
             'made-up-guide-check', note: '', useAccountStore: false}}).then(() => 'added', e => 'failed: ' + e)"
        );
        let got = ws.call(
            "Runtime.evaluate",
            json!({"expression": expression, "returnByValue": true, "awaitPromise": true}),
        )?;
        let seeded = got
            .get("result")
            .and_then(|r| r.get("value"))
            .cloned()
            .unwrap_or(Value::Null);
        guide.set("seed", seeded.clone());
        guide.note(json!(["seed", seeded]));
        ws.close();
        let version = version.ok_or_else(|| Error::Value("'NoneType' object is not subscriptable".into()))?;
        let mut browser = WebSocket::new(&socket(&version)?)?;
        let _ = browser.call("Browser.close", json!({}));
        chrome.wait_timeout(60.0)?;
        py::sleep(3.0);
        let dest = Path::new(local).join(r"Google\Chrome\User Data");
        files::copytree(Path::new(seed), &dest)?;
        fs::write(dest.join("First Run"), b"")?;
        guide.note(json!("seed copied to Chrome's default place"));
        Ok(())
    }

    /// The logins of Thoron's own password store (a copy of its Login Data read), or "no Login Data".
    fn thoron_logins(local: &str) -> Result<Value> {
        let source = Path::new(local).join(r"Thoron\User Data\Default\Login Data");
        if !source.exists() {
            return Ok(json!("no Login Data"));
        }
        let copy = Path::new(OUT).join("login-data-copy");
        files::copy2(&source, &copy)?;
        let sqlite_error = |e: thoron_common::sqlite::Error| Error::Os(format!("{}: {e:?}", e.python_name()));
        let rows = {
            let db = thoron_common::sqlite::Connection::open(&copy, false).map_err(sqlite_error)?;
            db.rows("SELECT origin_url, username_value FROM logins", &[])
                .map_err(sqlite_error)?
        };
        fs::remove_file(&copy)?;
        let cell = |value: &thoron_common::sqlite::Value| match value {
            thoron_common::sqlite::Value::Text(text) => json!(text),
            thoron_common::sqlite::Value::Integer(n) => json!(n),
            thoron_common::sqlite::Value::Real(x) => json!(x),
            _ => Value::Null,
        };
        Ok(Value::Array(
            rows.iter()
                .map(|row| Value::Array(row.iter().map(cell).collect()))
                .collect(),
        ))
    }

    fn follow(guide: &mut Guide, password: &str, local: &str, profile: &Path) -> Result<()> {
        let thoron = Path::new(local).join(r"Thoron\Application\thoron.exe");
        let target = profile.join("Downloads").join("chrome-passwords-guide-check.csv");
        seed_chrome(guide, local)?;
        // Chrome and Thoron already open, as a person often has them; their pages are open to UI Automation
        // (--force-renderer-accessibility: a browser builds that tree only for a screen reader otherwise). The
        // tool's own launches then only open a new window in each, with no page given.
        let flags = [
            "--force-renderer-accessibility",
            "--no-first-run",
            "--no-default-browser-check",
        ];
        Command::new(CHROME).args(flags).arg("about:blank").spawn()?;
        Command::new(&thoron).args(flags).arg("about:blank").spawn()?;
        py::sleep(15.0);
        guide.note(json!("chrome and thoron open"));
        // Thoron's window as this program opened it: the one whose page UI Automation reads (a window the browser
        // opens later when the guide starts Thoron again showed its page but not to UI Automation, 2026-12-02)
        let thoron_pids = pids_of("thoron.exe")?;
        let first_thoron: HashSet<Hwnd> = windows()
            .into_iter()
            .filter(|(c, _, pid)| c == "Chrome_WidgetWin_1" && thoron_pids.contains(pid))
            .map(|(_, h, _)| h)
            .collect();
        let log = fs::File::create(Path::new(OUT).join("tool.txt"))?;
        // the guide's step 1: its program, as the guide runs it
        let tool_args: Vec<String> = vec![
            Path::new(IN).join(TOOL).display().to_string(),
            "--chrome".into(),
            CHROME.into(),
            "--thoron".into(),
            thoron.display().to_string(),
        ];
        let mut tool = Command::new(&tool_args[0])
            .args(&tool_args[1..])
            .stdin(Stdio::piped())
            .stdout(log.try_clone()?)
            .stderr(log)
            .spawn()?;
        let mut stdin = tool.stdin.take();
        py::sleep(8.0);
        // step 2: the address typed into Chrome, Export passwords, Windows' password question, the Save dialog
        let typed = address_bar("chrome.exe", "chrome://password-manager/settings", None)?;
        guide.note(json!(["chrome address typed", typed]));
        let (code, said) = helper(&EXPORT)?;
        guide.set("export_pressed", json!(code == 0));
        guide.note(json!(["export", code, said]));
        let cred = wait_window("Credential Dialog Xaml Host", None, 40.0)?;
        guide.set("password_question", json!(cred.is_some()));
        guide.note(json!(["password question", cred.is_some()]));
        if cred.is_some() {
            py::sleep(3.0);
            let (code, said) = helper(&setpw_args(password))?;
            guide.set("password_answered", json!(code == 0));
            guide.note(json!(["password", code, said]));
        }
        let dialog = wait_window("#32770", Some("chrome.exe"), 40.0)?;
        guide.note(json!(["save dialog", dialog.is_some()]));
        if let Some(dialog) = dialog {
            py::sleep(3.0);
            type_into(dialog, &target.display().to_string());
            py::sleep(5.0);
            guide.note(json!(["save dialog after typing", visible(dialog)]));
            if visible(dialog) {
                // WM_COMMAND IDOK: Save with what it shows
                // SAFETY: a message to a dialog's window handle; one that is gone makes it fail, nothing else.
                unsafe { SendMessageW(dialog, WM_COMMAND, 1, 0) };
                guide.note(json!("save dialog: IDOK"));
            }
        }
        for _ in 0..30 {
            if target.exists() {
                break;
            }
            py::sleep(1.0);
        }
        let saved = target.exists();
        guide.set("saved", json!(saved));
        guide.note(json!(["saved in Downloads", saved]));
        let mut path = target.clone();
        if !saved {
            let mut made = Vec::new();
            for folder in ["Downloads", "Documents"] {
                let base = profile.join(folder);
                for entry in fs::read_dir(&base)? {
                    let name = entry?.file_name().to_string_lossy().into_owned();
                    if name.to_lowercase().ends_with(".csv") {
                        made.push(base.join(name));
                    }
                }
            }
            // max() keeps the first of equal ones
            let mut newest: Option<(std::time::SystemTime, PathBuf)> = None;
            for file in made {
                let time = fs::metadata(&file)?.modified()?;
                if newest.as_ref().is_none_or(|(best, _)| time > *best) {
                    newest = Some((time, file));
                }
            }
            if let Some((_, file)) = newest {
                path = file;
            }
            guide.set("saved_elsewhere", json!(path != target));
            guide.note(json!(["saved elsewhere", path != target]));
        }
        // step 3: the file's path to the tool (a text pipe writes this system's line end)
        if let Some(stdin) = stdin.as_mut() {
            stdin.write_all(format!("{}{}", path.display(), files::LINESEP).as_bytes())?;
            stdin.flush()?;
        }
        py::sleep(8.0);
        // step 5: the address typed into Thoron, Import passwords and the same file
        let typed = address_bar("thoron.exe", "chrome://password-manager/settings", Some(&first_thoron))?;
        guide.note(json!(["thoron address typed", typed]));
        let (code, said) = helper(&IMPORT)?;
        guide.set("import_pressed", json!(code == 0));
        guide.note(json!(["import", code, said]));
        let dialog = wait_window("#32770", Some("thoron.exe"), 40.0)?;
        guide.set("open_dialog", json!(dialog.is_some()));
        guide.note(json!(["open dialog", dialog.is_some()]));
        if let Some(dialog) = dialog {
            py::sleep(3.0);
            type_into(dialog, &path.display().to_string());
            py::sleep(8.0);
        }
        // step 6: Enter, and the tool wipes the file
        if let Some(stdin) = stdin.as_mut() {
            stdin.write_all(files::LINESEP.as_bytes())?;
            stdin.flush()?;
        }
        guide.set("tool_exit", json!(wait_child(&mut tool, &tool_args, 120.0)?));
        guide.set("file_left", json!(path.exists()));
        drop(stdin);
        let said = files::read_text(&Path::new(OUT).join("tool.txt"))?;
        guide.set("tool_said", json!(tail(&said, 1500)));
        let thoron_pids = pids_of("thoron.exe")?;
        for (c, h, pid) in windows() {
            if thoron_pids.contains(&pid) && c == "Chrome_WidgetWin_1" {
                // WM_CLOSE, as a person closes it
                // SAFETY: a message posted to a window handle; one that is gone makes it fail, nothing else.
                unsafe { PostMessageW(h, WM_CLOSE, 0, 0) };
            }
        }
        for _ in 0..40 {
            if pids_of("thoron.exe")?.is_empty() {
                break;
            }
            py::sleep(1.0);
        }
        guide.set("thoron_logins", thoron_logins(local)?);
        Ok(())
    }

    #[cfg(test)]
    pub fn input_size() -> usize {
        std::mem::size_of::<Input>()
    }
}

/// The size of the INPUT given to SendInput (Windows' own: 40 bytes on 64-bit Windows, 28 on 32-bit).
#[cfg(all(windows, test))]
pub fn input_size() -> usize {
    imp::input_size()
}
