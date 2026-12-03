// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The browser and its windows (Windows only), and the scenes recorded with them: the test browser started on
//! its own profile and closed through DevTools, its windows printed by themselves (never the screen), its
//! buttons found by UI Automation and clicked with posted messages, its pages and menus worked through DevTools.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use serde_json::{json, Value};
use thoron_qa::cdp::WebSocket;
use thoron_qa::mail_imap_check::{headers, imap_date, ImapServer};
use thoron_qa::process::{self, Process};
use thoron_qa::win::{self, Hwnd, Rect};
use thoron_qa::{files, http, py, Error, Result};

use crate::raster::Image;
use crate::record::{self, compose, encode, menu_point, put_together, Masks, Recorder};
use crate::{launch_args, pure_path, site, MAIL, MAIL_PASSWORD, MAIL_USER, NEWS, NEW_MAIL, SCALE, SEEN, WINDOW};

#[link(name = "user32")]
extern "system" {
    fn PostMessageW(hwnd: Hwnd, message: u32, wparam: usize, lparam: isize) -> i32;
    fn SetProcessDpiAwarenessContext(value: isize) -> i32;
}

#[link(name = "dwmapi")]
extern "system" {
    fn DwmGetWindowAttribute(hwnd: Hwnd, attribute: u32, value: *mut Rect, size: u32) -> i32;
}

const DWMWA_EXTENDED_FRAME_BOUNDS: u32 = 9;

/// Per monitor v2: real pixels everywhere (as record.py set it when loaded).
pub fn dpi_aware() {
    // SAFETY: a plain call with a constant (DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2); it fails harmlessly
    // when the process has its awareness already.
    unsafe {
        SetProcessDpiAwarenessContext(-4);
    }
}

// ---------------------------------------------------------------- the browser

/// `launch(...)`: the browser started (its output thrown away).
pub fn launch(browser: &Path, profile: &Path, port: u16, spki: &str, url: &str, extra: &[String]) -> Result<Process> {
    let args = launch_args(&pure_path(browser), &pure_path(profile), port, spki, url, extra);
    let mut command = Command::new(&args[0]);
    command.args(&args[1..]).stdout(Stdio::null()).stderr(Stdio::null());
    Process::spawn(&mut command)
}

/// `taskkill /T /F /PID pid`: the browser and its child processes ended.
fn taskkill(pid: u32) {
    let pid = pid.to_string();
    let _ = process::run(Command::new("taskkill").args(["/T", "/F", "/PID", &pid]), None);
}

/// `close(port)`: a normal exit through DevTools, as when a person closes the browser.
/// What urlopen raises when it cannot connect: URLError, `<urlopen error [WinError 10061] ...>` (an OSError).
fn urlopen_error(error: Error) -> Error {
    match error {
        Error::Connection(text) if crate::connection_class(&text) == "ConnectionRefusedError" => {
            Error::Os(format!("<urlopen error {text}>"))
        }
        other => other,
    }
}

pub fn close(port: u16) -> Result<()> {
    let version = http::get_json(&format!("http://127.0.0.1:{port}/json/version"), 10.0).map_err(urlopen_error)?;
    let mut ws = WebSocket::new(&py::str_of(version.get("webSocketDebuggerUrl")))?;
    let result = match ws.call("Browser.close", json!({})) {
        Err(e) if !e.is_os() => Err(e),
        _ => Ok(()),
    };
    ws.close();
    result
}

/// `warm_up(...)`: one start and a normal close first: a profile's first start shows what a returning person
/// never sees (the offer to sign in in the toolbar, and such).
pub fn warm_up(browser: &Path, profile: &Path, port: u16, spki: &str, extra: &[String]) -> Result<()> {
    let mut proc = launch(browser, profile, port, spki, "about:blank", extra)?;
    let result = (|| -> Result<()> {
        let devtools = devtools_port(profile, 60.0)?;
        py::sleep(8.0);
        close(devtools)?;
        proc.wait_timeout(30.0)?;
        Ok(())
    })();
    if proc.poll().is_none() {
        taskkill(proc.pid());
    }
    result?;
    match std::fs::remove_file(profile.join("DevToolsActivePort")) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.into()),
        _ => Ok(()),
    }
}

/// `devtools_port(profile, timeout)`: the DevTools port the browser wrote into its profile.
pub fn devtools_port(profile: &Path, timeout: f64) -> Result<u16> {
    let deadline = py::monotonic() + timeout;
    while py::monotonic() < deadline {
        if let Ok(text) = std::fs::read_to_string(profile.join("DevToolsActivePort")) {
            if let Some(port) = py::split(&text).first().and_then(|p| py::int(p)) {
                if let Ok(port) = u16::try_from(port) {
                    return Ok(port);
                }
            }
        }
        py::sleep(0.2);
    }
    Err(Error::Runtime("the browser did not open DevTools".into()))
}

/// `targets(port)`: what DevTools lists.
pub fn targets(port: u16) -> Result<Vec<Value>> {
    match http::get_json(&format!("http://127.0.0.1:{port}/json/list"), 10.0).map_err(urlopen_error)? {
        Value::Array(items) => Ok(items),
        _ => Ok(Vec::new()),
    }
}

fn ws_url(target: &Value, prefix: &str) -> Option<String> {
    let url = target.get("url").and_then(Value::as_str).unwrap_or("");
    let ws = target.get("webSocketDebuggerUrl").map(py::str).unwrap_or_default();
    (url.starts_with(prefix) && py::truthy_of(target.get("webSocketDebuggerUrl"))).then_some(ws)
}

/// `page(port, prefix, timeout)`: DevTools of the first target whose address starts with `prefix`.
pub fn page(port: u16, prefix: &str, timeout: f64) -> Result<WebSocket> {
    let deadline = py::monotonic() + timeout;
    while py::monotonic() < deadline {
        for t in targets(port)? {
            if let Some(url) = ws_url(&t, prefix) {
                return WebSocket::new(&url);
            }
        }
        py::sleep(0.25);
    }
    Err(Error::Runtime(format!("no page {prefix} in the browser")))
}

/// `evaluate(ws, expression)`: what the expression comes to (promises waited for); None when it has no value.
pub fn evaluate(ws: &mut WebSocket, expression: &str) -> Result<Value> {
    let reply = ws.call(
        "Runtime.evaluate",
        json!({"expression": expression, "returnByValue": true, "awaitPromise": true}),
    )?;
    Ok(reply
        .get("result")
        .and_then(|r| r.get("value"))
        .cloned()
        .unwrap_or(Value::Null))
}

// ---------------------------------------------------------------- windows and UI Automation

fn extended_rect(hwnd: Hwnd) -> Rect {
    let mut rect = Rect::default();
    // SAFETY: `rect` is a valid RECT of the size passed; the call only writes it.
    let found = unsafe {
        DwmGetWindowAttribute(
            hwnd,
            DWMWA_EXTENDED_FRAME_BOUNDS,
            &mut rect,
            std::mem::size_of::<Rect>() as u32,
        )
    };
    if found != 0 {
        rect = win::window_rect(hwnd);
    }
    rect
}

/// `windows(pid)`: the visible top-level windows of the browser with their rectangles (without the invisible
/// resize border), the largest (its window) first.
pub fn windows(pid: u32) -> Vec<(Hwnd, Rect)> {
    let mut found: Vec<(i64, Hwnd, Rect)> = win::top_level_windows()
        .into_iter()
        .filter(|&hwnd| win::window_pid(hwnd) == pid && win::is_visible(hwnd))
        .map(|hwnd| (hwnd, extended_rect(hwnd)))
        .filter(|(_, r)| r.width() > 2 && r.height() > 2)
        .map(|(hwnd, r)| (r.width() as i64 * r.height() as i64, hwnd, r))
        .collect();
    found.sort_by_key(|a| std::cmp::Reverse((a.0, a.1, (a.2.left, a.2.top, a.2.right, a.2.bottom))));
    found.into_iter().map(|(_, hwnd, r)| (hwnd, r)).collect()
}

fn corners(r: &Rect) -> (i64, i64, i64, i64) {
    (r.left as i64, r.top as i64, r.right as i64, r.bottom as i64)
}

/// `print_window(hwnd, rect)`: the window's own picture, cut to the part Windows shows (no invisible resize
/// border); only a window of process `pid` is ever printed.
pub fn print_window(pid: u32, hwnd: Hwnd, rect: &Rect) -> Option<Image> {
    let capture = win::capture(pid, hwnd).ok()?;
    let full = Image {
        w: capture.w as usize,
        h: capture.h as usize,
        bands: 3,
        data: capture.to_rgb(),
    };
    let (l, t) = ((rect.left - capture.left) as i64, (rect.top - capture.top) as i64);
    Some(full.crop(l, t, l + rect.width() as i64, t + rect.height() as i64))
}

/// `Recorder.grab()`: the browser's windows printed and put together, FRAME_W wide.
pub fn grab(pid: u32, anchor: Option<(i64, i64)>, masks: &mut Masks) -> Option<Image> {
    let found = windows(pid);
    let (main_hwnd, main) = found.first()?;
    let mut parts = vec![(print_window(pid, *main_hwnd, main)?, corners(main))];
    for (hwnd, rect) in &found[1..] {
        if rect.height() < 100 * SCALE as i32 {
            continue; // a tooltip: it follows a mouse that is not there
        }
        let Some(part) = print_window(pid, *hwnd, rect) else {
            continue;
        };
        if record::closing(&part) {
            continue; // a menu that is closing is printed black for a moment
        }
        parts.push((part, corners(rect)));
    }
    put_together(parts, anchor, masks)
}

/// The UI Automation script that lists the browser's named elements (`UIA`), word for word.
pub const UIA: &str = r#"
[Console]::OutputEncoding = [Text.Encoding]::UTF8
Add-Type -AssemblyName UIAutomationClient, UIAutomationTypes
$root = [System.Windows.Automation.AutomationElement]::RootElement
$mine = New-Object System.Windows.Automation.PropertyCondition(
    [System.Windows.Automation.AutomationElement]::ProcessIdProperty, [int]$env:DEMO_PID)
ConvertTo-Json -Compress -InputObject @($root.FindAll([System.Windows.Automation.TreeScope]::Descendants, $mine) |
  Where-Object { $_.Current.BoundingRectangle.Width -gt 0 -and $_.Current.Name } |
  ForEach-Object { $r = $_.Current.BoundingRectangle
    @{ name = $_.Current.Name; kind = $_.Current.ControlType.ProgrammaticName; x = [int]$r.X; y = [int]$r.Y;
       w = [int]$r.Width; h = [int]$r.Height } })
"#;

/// `elements(pid)`: the named elements of the browser's windows (buttons, fields, the window), as UI
/// Automation sees them.
pub fn elements(pid: u32) -> Result<Vec<Value>> {
    let out = win::uia(pid, UIA, &[("DEMO_PID", &pid.to_string())], 120.0)?;
    Ok(match py::loads(if out.is_empty() { "[]" } else { &out })? {
        Value::Array(items) => items,
        other => vec![other],
    })
}

/// `post_click(hwnd, x, y)`: what a click sends to the window, at a point of its client area in real pixels;
/// the mouse is not moved.
pub fn post_click(hwnd: Hwnd, x: i64, y: i64) {
    let at = ((y << 16) | (x & 0xFFFF)) as isize;
    for (message, keys) in [(0x0200, 0), (0x0201, 0x0001), (0x0202, 0)] {
        // SAFETY: PostMessageW copies its arguments; the window is the test browser's.
        unsafe {
            PostMessageW(hwnd, message, keys, at);
        }
        py::sleep(0.05);
    }
}

// ---------------------------------------------------------------- scenes

/// A button the window shows, in the window, in real pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Element {
    pub x: i64,
    pub y: i64,
    pub w: i64,
    pub h: i64,
}

fn number(e: &Value, key: &str) -> i64 {
    e.get(key)
        .and_then(|v| v.as_i64().or_else(|| v.as_f64().map(|f| f as i64)))
        .unwrap_or(0)
}

/// `Scene`: a browser on the demo page, with helpers to work it as a person does while a Recorder runs.
pub struct Scene {
    server: site::Server,
    pub proc: Process,
    pub port: u16,
    pub tab: Option<WebSocket>,
    pub hwnd: Hwnd,
    pub rect: Rect,
}

impl Scene {
    /// `__enter__`: the local site, a warm-up start, then the browser on the page at `path`.
    pub fn open(browser: &Path, work: &Path, path: &str, extra: &[String]) -> Result<Scene> {
        let profile = work.join("profile");
        let certificate = site::certificate(work)?;
        let spki = certificate.spki_pin();
        let server = site::Server::start(&certificate)?;
        warm_up(browser, &profile, server.port, &spki, extra)?;
        let mut proc = launch(
            browser,
            &profile,
            server.port,
            &spki,
            &format!("https://{NEWS}{path}"),
            extra,
        )?;
        let opened = (|| -> Result<(u16, WebSocket, Hwnd, Rect)> {
            let port = devtools_port(&profile, 60.0)?;
            let tab = page(port, &format!("https://{NEWS}/"), 30.0)?;
            py::sleep(3.0);
            let Some(&(hwnd, rect)) = windows(proc.pid()).first() else {
                return Err(Error::Index("list index out of range".into()));
            };
            Ok((port, tab, hwnd, rect))
        })();
        match opened {
            Ok((port, tab, hwnd, rect)) => Ok(Scene {
                server,
                proc,
                port,
                tab: Some(tab),
                hwnd,
                rect,
            }),
            Err(e) => {
                taskkill(proc.pid());
                let _ = proc.poll();
                Err(e)
            }
        }
    }

    /// `element(name_start, small)`: a button of the window by the start of its name; `small`: the address
    /// bar's, not the toolbar's.
    pub fn element(&self, name_start: &str, small: bool) -> Result<Element> {
        let mut found: Vec<Value> = elements(self.proc.pid())?
            .into_iter()
            .filter(|e| {
                e.get("name")
                    .and_then(Value::as_str)
                    .is_some_and(|n| n.starts_with(name_start))
                    && e.get("kind").and_then(Value::as_str) == Some("ControlType.Button")
            })
            .collect();
        found.sort_by_key(|e| number(e, "h"));
        let e = if small { found.first() } else { found.last() };
        let Some(e) = e else {
            return Err(Error::Runtime(format!(
                "no button {}",
                thoron_common::python::repr(name_start)
            )));
        };
        Ok(Element {
            x: number(e, "x") - self.rect.left as i64,
            y: number(e, "y") - self.rect.top as i64,
            w: number(e, "w"),
            h: number(e, "h"),
        })
    }

    pub fn to_dip(&self, x: f64, y: f64) -> (f64, f64) {
        (x / SCALE as f64, y / SCALE as f64)
    }

    /// `click_button(rec, e, seconds)`: the pointer goes to the button, and it is clicked.
    pub fn click_button(&self, rec: &mut Recorder, e: &Element, seconds: f64) {
        let (cx, cy) = (e.x as f64 + e.w as f64 / 2.0, e.y as f64 + e.h as f64 / 2.0);
        let (x, y) = self.to_dip(cx, cy);
        rec.move_to(x, y, seconds);
        py::sleep(0.15);
        rec.click();
        post_click(self.hwnd, cx as i64, cy as i64);
    }

    /// `menu(timeout, prefix)`: the open menu's page (a menu keeps a hidden page ready for the next opening:
    /// that one is skipped).
    pub fn menu(&self, timeout: f64, prefix: &str) -> Result<WebSocket> {
        let deadline = py::monotonic() + timeout;
        while py::monotonic() < deadline {
            for t in targets(self.port)? {
                if let Some(url) = ws_url(&t, prefix) {
                    let mut ws = WebSocket::new(&url)?;
                    if evaluate(&mut ws, "document.visibilityState")? == json!("visible") {
                        return Ok(ws);
                    }
                    ws.close();
                }
            }
            py::sleep(0.2);
        }
        Err(Error::Runtime("the menu did not open".into()))
    }

    /// `close_menu(menu)`: Escape, as a person closes a menu.
    pub fn close_menu(&self, mut menu: WebSocket) -> Result<()> {
        for kind in ["keyDown", "keyUp"] {
            menu.call(
                "Input.dispatchKeyEvent",
                json!({"type": kind, "key": "Escape", "code": "Escape", "windowsVirtualKeyCode": 27,
                       "nativeVirtualKeyCode": 27}),
            )?;
        }
        menu.close();
        Ok(())
    }

    /// `point_in_menu(rec, menu, element, seconds)`: points at an element of the open menu (`element`: an
    /// expression for it); its box in the menu.
    pub fn point_in_menu(
        &self,
        rec: &mut Recorder,
        menu: &mut WebSocket,
        element: &str,
        seconds: f64,
    ) -> Result<Vec<f64>> {
        let mut found = Value::Null;
        for _ in 0..50 {
            // laid out once the menu shows
            found = evaluate(
                menu,
                &format!(
                    "(() => {{ const b = ({element}).getBoundingClientRect(); \
                     return [b.x, b.y, b.width, b.height, innerWidth]; }})()"
                ),
            )?;
            if found
                .as_array()
                .is_some_and(|b| b.len() > 2 && b[2].as_f64().unwrap_or(0.0) > 0.0)
            {
                break;
            }
            py::sleep(0.1);
        }
        let b: Vec<f64> = found
            .as_array()
            .map(|items| items.iter().map(|v| v.as_f64().unwrap_or(0.0)).collect())
            .unwrap_or_default();
        let Some(anchor) = rec.anchor() else {
            return Err(Error::Runtime("no button the menu opened from".into()));
        };
        if b.len() < 5 {
            return Err(Error::Runtime("the menu's element was not found".into()));
        }
        let (x, y) = menu_point(anchor, &b);
        rec.move_to(x, y, seconds);
        menu.call(
            "Input.dispatchMouseEvent",
            json!({"type": "mouseMoved", "x": b[0] + b[2] / 2.0, "y": b[1] + b[3] / 2.0}),
        )?;
        Ok(b)
    }

    /// `click_in_menu(rec, menu, element_id, seconds)`: points at an element of the open menu and clicks it.
    pub fn click_in_menu(
        &self,
        rec: &mut Recorder,
        menu: &mut WebSocket,
        element_id: &str,
        seconds: f64,
    ) -> Result<()> {
        self.point_in_menu(rec, menu, &format!("document.getElementById('{element_id}')"), seconds)?;
        py::sleep(0.15);
        rec.click();
        evaluate(menu, &format!("document.getElementById('{element_id}').click()"))?;
        Ok(())
    }
}

impl Drop for Scene {
    /// `__exit__`: the tab let go, the browser ended, the server stopped.
    fn drop(&mut self) {
        if let Some(tab) = self.tab.take() {
            tab.close();
        }
        taskkill(self.proc.pid());
        let _ = self.proc.poll();
        self.server.shutdown();
    }
}

/// A recorder for the scene's browser, taking pictures from now on.
fn recording(pid: u32) -> Recorder {
    let mut rec = Recorder::new(pid);
    rec.start(move |anchor, masks| grab(pid, anchor, masks));
    rec
}

/// The frames of a recording made into the GIF `target`.
fn finish(rec: &Recorder, work: &Path, target: &Path, keep: bool, out: &mut dyn Write) -> Result<()> {
    let frames = work.join("frames");
    match std::fs::create_dir(&frames) {
        Err(e) if e.kind() != std::io::ErrorKind::AlreadyExists => return Err(e.into()),
        _ => {}
    }
    compose(rec, &frames)?;
    encode(&frames, target)?;
    if keep {
        let _ = writeln!(out, "frames kept in {}", pure_path(&frames));
    }
    Ok(())
}

/// `probe(browser, work, out)`: a trial: the page, one picture, the elements UI Automation sees.
pub fn probe(browser: &Path, work: &Path, out: &Path) -> Result<()> {
    let profile = work.join("profile");
    let certificate = site::certificate(work)?;
    let spki = certificate.spki_pin();
    let mut server = site::Server::start(&certificate)?;
    warm_up(browser, &profile, server.port, &spki, &[])?;
    let mut proc = launch(
        browser,
        &profile,
        server.port,
        &spki,
        &format!("https://{NEWS}/cities/bicycle-commute"),
        &[],
    )?;
    let result = (|| -> Result<()> {
        let port = devtools_port(&profile, 60.0)?;
        let mut ws = page(port, &format!("https://{NEWS}/"), 30.0)?;
        py::sleep(4.0);
        let pid = proc.pid();
        let frame =
            grab(pid, None, &mut Masks::default()).ok_or_else(|| Error::Runtime("no picture was taken".into()))?;
        frame.save(&out.join("probe.png"), false)?;
        let found: Vec<Value> = windows(pid)
            .iter()
            .map(|(hwnd, r)| json!([hwnd, [r.left, r.top, r.right, r.bottom]]))
            .collect();
        let report = json!({
            "windows": found,
            "elements": elements(pid)?,
            "size": evaluate(&mut ws, "[outerWidth, innerWidth, outerHeight, innerHeight, devicePixelRatio]")?,
        });
        files::write_text(&out.join("probe.json"), &py::dumps_indent(&report, 1))?;
        ws.close();
        Ok(())
    })();
    taskkill(proc.pid());
    let _ = proc.poll();
    server.shutdown();
    result
}

/// `adblock(browser, work, target, keep)`: the shield counts what it blocked; its menu turns blocking off for
/// the site and on again.
pub fn adblock(browser: &Path, work: &Path, target: &Path, keep: bool, out: &mut dyn Write) -> Result<()> {
    let s = Scene::open(browser, work, "/cities/bicycle-commute", &[])?;
    let shield = s.element("Thoron adblock:", true)?;
    let mut rec = recording(s.proc.pid());
    let anchor = (shield.x + shield.w, shield.y + shield.h);
    let steps = (|| -> Result<()> {
        py::sleep(1.6);
        rec.set_anchor(anchor);
        s.click_button(&mut rec, &shield, 0.8);
        py::sleep(0.9);
        let mut menu = s.menu(15.0, "chrome://adblock-menu")?;
        py::sleep(1.2);
        s.click_in_menu(&mut rec, &mut menu, "power", 0.7)?; // off for this site: the page loads again, ads too
        py::sleep(1.3);
        s.close_menu(menu)?;
        rec.move_to(WINDOW.0 as f64 * 0.74, 112.0, 0.8); // the page's header: nothing to click there
        py::sleep(3.0);
        rec.set_anchor(anchor);
        let again = s.element("Thoron adblock", true)?;
        s.click_button(&mut rec, &again, 0.8);
        py::sleep(0.9);
        let mut menu = s.menu(15.0, "chrome://adblock-menu")?;
        py::sleep(0.9);
        s.click_in_menu(&mut rec, &mut menu, "power", 0.7)?; // on again
        py::sleep(1.3);
        s.close_menu(menu)?;
        rec.move_to(WINDOW.0 as f64 * 0.5, WINDOW.1 as f64 * 0.7, 0.9);
        py::sleep(2.4);
        Ok(())
    })();
    rec.stop();
    steps?;
    finish(&rec, work, target, keep, out)
}

/// `mail(browser, work, target, keep)`: Thoron M-Notifier: the unread count by the address bar, the menu with
/// the newest messages, new mail.
pub fn mail(browser: &Path, work: &Path, target: &Path, keep: bool, out: &mut dyn Write) -> Result<()> {
    let imap = ImapServer::start(MAIL_USER, MAIL_PASSWORD, "", None)?;
    let now = py::time();
    // one message read already; the three that count come once the mailbox is watched
    imap.state().messages = vec![(1, imap_date(now - 86400.0 * 2.0), headers(SEEN.0, SEEN.1))];
    let extra = vec![
        "--enable-features=ThoronMailNotifier".to_string(),
        format!("--thoron-mail-imap-for-testing=127.0.0.1:{}", imap.port),
    ];
    let s = Scene::open(browser, work, "/cities/bicycle-commute", &extra)?;
    // the mailbox is added on the M-Notifier's own page, in a tab of its own, closed again before recording
    let created = http::put_json(
        &format!(
            "http://127.0.0.1:{}/json/new?chrome://mail-notifier.top-chrome/",
            s.port
        ),
        10.0,
    )
    .map_err(urlopen_error)?;
    let mut settings = WebSocket::new(&py::str_of(created.get("webSocketDebuggerUrl")))?;
    py::sleep(2.0);
    let ask = |what: &str| {
        format!("import('chrome://resources/js/cr.js').then((cr) => cr.sendWithPromise({what})).then(JSON.stringify)")
    };
    for _ in 0..40 {
        let answer = evaluate(&mut settings, &ask("\"getMailState\""))?;
        let text = match &answer {
            Value::Null => "{}".to_string(),
            Value::String(text) if text.is_empty() => "{}".to_string(),
            other => py::str(other),
        };
        let state = py::loads(&text)?;
        if py::truthy_of(state.get("canAddMailbox")) {
            break;
        }
        py::sleep(0.25);
    }
    let account = json!({"email": MAIL_USER, "password": MAIL_PASSWORD, "host": "imap.example.com", "port": 993,
                         "user": "", "webmail": ""});
    evaluate(
        &mut settings,
        &ask(&format!("\"addImapAccount\", {}", py::dumps(&account))),
    )?;
    evaluate(
        &mut settings,
        "chrome.send('setChoice', ['messages', 'on']); chrome.send('checkNow', []); 1",
    )?;
    py::sleep(4.0);
    imap.state().messages.extend(MAIL.iter().enumerate().map(|(n, m)| {
        (
            n as i64 + 2,
            imap_date(now - 3600.0 * (3 - n) as f64),
            headers(m.0, m.1),
        )
    }));
    evaluate(&mut settings, "chrome.send('checkNow', []); 1")?;
    py::sleep(4.0);
    settings.close();
    http::get(
        &format!(
            "http://127.0.0.1:{}/json/close/{}",
            s.port,
            py::str_of(created.get("id"))
        ),
        10.0,
    )
    .map_err(urlopen_error)?;
    py::sleep(2.0);
    let envelope = s.element("Thoron M-Notifier", false)?;
    // the menu opened and closed once: its page stays, hidden, and is told to look for mail
    post_click(
        s.hwnd,
        envelope.x + envelope.w.div_euclid(2),
        envelope.y + envelope.h.div_euclid(2),
    );
    py::sleep(1.5);
    s.close_menu(s.menu(15.0, "chrome://mail-notifier")?)?;
    py::sleep(1.5);
    let warm_url = targets(s.port)?
        .iter()
        .find_map(|t| ws_url(t, "chrome://mail-notifier"))
        .ok_or_else(|| Error::Runtime("StopIteration".into()))?;
    let mut warm = WebSocket::new(&warm_url)?;
    let mut rec = recording(s.proc.pid());
    let steps = (|| -> Result<()> {
        py::sleep(0.8);
        // a new message comes in: the envelope counts it
        {
            let mut state = imap.state();
            let uid = state.messages.len() as i64 + 1;
            state
                .messages
                .push((uid, imap_date(py::time()), headers(NEW_MAIL.0, NEW_MAIL.1)));
        }
        evaluate(&mut warm, "chrome.send('checkNow', []); 1")?;
        py::sleep(1.7);
        rec.set_anchor((envelope.x + envelope.w, envelope.y + envelope.h));
        s.click_button(&mut rec, &envelope, 0.8);
        py::sleep(0.8);
        let mut menu = s.menu(15.0, "chrome://mail-notifier")?;
        py::sleep(1.2);
        // the row of the new message: the parent of the line that holds its subject
        let newest = format!(
            "[...document.querySelectorAll('*')].find((e) => !e.children.length && e.textContent.trim() === {})\
             .parentElement",
            py::dumps(&json!(NEW_MAIL.1))
        );
        s.point_in_menu(&mut rec, &mut menu, &newest, 0.8)?;
        py::sleep(1.8);
        s.close_menu(menu)?;
        Ok(())
    })();
    warm.close();
    let steps = steps.map(|()| {
        rec.move_to(WINDOW.0 as f64 * 0.7, 190.0, 0.8);
        py::sleep(1.8);
    });
    rec.stop();
    steps?;
    finish(&rec, work, target, keep, out)
}

/// `shots(browser, work, out)`: still pictures: Thoron adblock's dashboard and its filter lists. (The About page
/// is left out: with no network the test browser says it could not look for an update.)
pub fn shots(browser: &Path, work: &Path, out: &Path) -> Result<Vec<PathBuf>> {
    let mut made = Vec::new();
    let mut s = Scene::open(browser, work, "/cities/bicycle-commute", &[])?;
    let pid = s.proc.pid();
    for (url, name) in [
        ("chrome://adblock/", "thoron-adblock-dashboard.png"),
        ("chrome://adblock/#lists", "thoron-adblock-lists.png"),
    ] {
        let wait = 2.5;
        if let Some(tab) = s.tab.as_mut() {
            tab.call("Page.navigate", json!({"url": url}))?;
        }
        py::sleep(wait);
        let target = out.join(name);
        let picture =
            grab(pid, None, &mut Masks::default()).ok_or_else(|| Error::Runtime("no picture was taken".into()))?;
        record::still_image(&picture).save(&target, true)?;
        made.push(target);
    }
    Ok(made)
}
