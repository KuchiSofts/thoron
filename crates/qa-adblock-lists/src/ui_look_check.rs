// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! `thoron-qa-adblock-lists ui-look-check`: pictures of the hand-ported upstream UI options in a running build, beside
//! the same in an older one (ROADMAP P2.23). Each configuration starts the browser in a real window on the screen with
//! a throwaway profile, offline, with three local tabs; only the browser's own windows are captured, each by itself
//! (PrintWindow), never the screen. The pictures are for a person to compare; judged is only that a menu or a short
//! message came, and that the message gave way. Windows only.
//! The whole text and the command line: [`crate::texts::UI_LOOK_DOC`].

use std::io::Write;
use std::path::{Path, PathBuf};

use thoron_qa::error::{Error, Result};
use thoron_qa::http;

use crate::texts::UI_LOOK_PAGE as PAGE;

/// Each configuration: its name and the switches it adds.
pub const CONFIGS: [(&str, &[&str]); 19] = [
    ("default", &[]),
    (
        "combo-left",
        &["--enable-features=ThoriumLeftAlignedTabStripComboButton"],
    ),
    ("thorium-2024", &["--enable-features=Thorium2024"]),
    ("classic-omnibox", &["--classic-omnibox"]),
    ("rectangular-tabs", &["--rectangular-tabs"]),
    ("tab-width-120", &["--custom-tab-width=120"]),
    ("link-menu", &[]),
    // --test-type: without the warning bar about --host-resolver-rules, which stands between toolbar and page
    ("message", &["--test-type"]),
    ("message-info-bar", &[]),
    ("message-click", &["--test-type"]),
    ("message-find", &["--test-type"]),
    ("message-then-find", &["--test-type"]),
    ("message-bubble", &["--test-type"]),
    ("message-side-panel", &["--test-type"]),
    ("message-narrow", &["--test-type", "--window-size=500,640"]),
    ("message-full-screen", &["--test-type", "--start-fullscreen"]),
    ("message-full-screen-panel", &["--test-type", "--start-fullscreen"]),
    ("message-rtl", &["--test-type", "--force-ui-direction=rtl"]),
    ("message-updated", &["--test-type"]),
];
pub const WIDTH: i32 = 1000;
pub const HEIGHT: i32 = 640;
pub const LEFT: i32 = 40;
pub const TOP: i32 = 40;

/// The tab page `n` (`PAGE % n`).
pub fn page(n: i64) -> String {
    PAGE.replace("%d", &n.to_string())
}

/// The tab's number in a request's path: "/2" is 2, anything else 1.
pub fn tab_number(path: &str) -> i64 {
    let digits = path.trim_matches('/');
    if !digits.is_empty() && digits.chars().all(|c| c.is_ascii_digit()) {
        digits.parse().unwrap_or(1)
    } else {
        1
    }
}

/// The local pages, as `_Pages` serves them (HTTP/1.0, no length: the connection's end ends the page).
pub fn start_pages() -> Result<http::Server> {
    Ok(crate::common::start_server(
        http::Protocol::Http10,
        &["GET"],
        |request, reply| {
            let body = page(tab_number(&request.path));
            reply.send_response(200);
            reply.send_header("Content-Type", "text/html; charset=utf-8");
            if reply.end_headers().is_ok() {
                let _ = reply.write(body.as_bytes());
            }
        },
    )?)
}

/// The command line of one configuration, with the three tabs of `url`.
pub fn launch_command(browser: &Path, profile: &Path, host_rules: &str, extra: &[&str], url: &str) -> Vec<String> {
    // str(Path(browser)), not resolved; Windows starts a bare name from the current folder, Rust's Command does
    // not look there, so such a name is given as .\name
    let mut program = thoron_qa::files::py_path(browser);
    if cfg!(windows) && !program.contains(['\\', '/', ':']) && Path::new(&program).is_file() {
        program = format!(".\\{program}");
    }
    let mut args = vec![
        program,
        format!("--user-data-dir={}", profile.display()),
        "--no-first-run".into(),
        "--no-default-browser-check".into(),
        // not the PC's language, so the pictures of two PCs compare
        "--lang=en-US".into(),
        "--disable-background-networking".into(),
        "--disable-component-update".into(),
        format!("--host-resolver-rules={host_rules}"),
        format!("--window-position={LEFT},{TOP}"),
        format!("--window-size={WIDTH},{HEIGHT}"),
        "--remote-debugging-port=0".into(),
    ];
    args.extend(extra.iter().map(|e| e.to_string()));
    args.extend([format!("{url}1"), format!("{url}2"), format!("{url}3")]);
    args
}

/// The windows laid out where they are, each picture (RGB, the top row first) pasted over a white canvas, the
/// first one first: (width, height, pixels).
pub fn compose(pictures: &[(i32, i32, i32, i32, Vec<u8>)]) -> (u32, u32, Vec<u8>) {
    let left = pictures.iter().map(|p| p.0).min().unwrap_or(0);
    let top = pictures.iter().map(|p| p.1).min().unwrap_or(0);
    let right = pictures.iter().map(|p| p.0 + p.2).max().unwrap_or(0);
    let bottom = pictures.iter().map(|p| p.1 + p.3).max().unwrap_or(0);
    let (w, h) = ((right - left).max(0) as usize, (bottom - top).max(0) as usize);
    let mut canvas = vec![255u8; w * h * 3];
    for (l, t, pw, ph, rgb) in pictures {
        let (ox, oy) = ((l - left) as usize, (t - top) as usize);
        for y in 0..*ph as usize {
            if oy + y >= h {
                break;
            }
            for x in 0..*pw as usize {
                if ox + x >= w {
                    break;
                }
                let (from, to) = ((y * *pw as usize + x) * 3, ((oy + y) * w + ox + x) * 3);
                canvas[to..to + 3].copy_from_slice(&rgb[from..from + 3]);
            }
        }
    }
    (w as u32, h as u32, canvas)
}

#[cfg(windows)]
mod windows {
    use super::*;
    use thoron_common::pyjson::{json, Value};
    use thoron_qa::adblock_site_switch_check::{close_browser, devtools_port};
    use thoron_qa::cdp::WebSocket;
    use thoron_qa::win::Hwnd;
    use thoron_qa::{bench, files, http, py, win};

    use crate::common;

    /// Commands of the browser's own menus (chrome/app/chrome_command_ids.h).
    const IDC_BOOKMARK_THIS_TAB: u16 = 35000;
    const IDC_FIND: u16 = 37000;
    const IDC_CLOSE_FIND_OR_STOP: u16 = 37003;
    const IDC_READING_LIST_MENU_ADD_TAB: u16 = 40271;
    const IDC_SHOW_BOOKMARK_SIDE_PANEL: u16 = 40274;

    /// The browser's windows, each printed by itself, laid out where they are: nothing else of the screen.
    pub fn capture(pid: u32, target: &Path) -> Result<bool> {
        let found = win::windows_of_class(pid, None);
        if found.is_empty() {
            return Ok(false);
        }
        let mut pictures = Vec::new();
        // Windows lists the window on top first: the browser's own window comes last and is pasted first
        for hwnd in found.into_iter().rev() {
            let r = win::window_rect(hwnd);
            let Ok(picture) = win::capture(pid, hwnd) else {
                return Ok(false);
            };
            pictures.push((r.left, r.top, picture.w as i32, picture.h as i32, picture.to_rgb()));
        }
        let (w, h, rgb) = compose(&pictures);
        std::fs::write(target, crate::pngfile::encode(w, h, &rgb))
            .map_err(|e| thoron_qa::files::open_error(&e, target))?;
        Ok(true)
    }

    /// The process's visible windows, the largest (the browser's own) first, without those that never take the
    /// mouse: the status bubble of a page that loads and a tooltip are neither a menu nor a message.
    fn windows(pid: u32) -> Vec<Hwnd> {
        win::windows_of(pid)
            .into_iter()
            .map(|(hwnd, _)| hwnd)
            .filter(|hwnd| !win::ignores_mouse(*hwnd))
            .collect()
    }

    /// Where the message is, while it is there: one that closed has no place, and must not count as one that moved.
    fn place(message: Hwnd) -> Result<win::Rect> {
        let place = win::window_rect(message);
        if win::is_visible(message) {
            Ok(place)
        } else {
            Err(Error::Value("the message closed before it was looked at".into()))
        }
    }

    /// The largest window that was not there `before`, waited for up to 6 s: the menu or the message a step opened.
    fn opened(pid: u32, before: &[Hwnd], what: &str) -> Result<Hwnd> {
        for _ in 0..30 {
            if let Some(hwnd) = windows(pid).into_iter().find(|hwnd| !before.contains(hwnd)) {
                return Ok(hwnd);
            }
            py::sleep(0.2);
        }
        Err(Error::Value(format!("{what} did not open")))
    }

    /// What a configuration does before its picture: the link's menu opened, or the tab added to the reading list,
    /// which shows a short message (ROADMAP P2.43), with the find bar, a bubble or the side panel open first. Gives the
    /// message, which the picture must still show.
    fn prepare(port: u16, pid: u32, name: &str) -> Result<Option<Hwnd>> {
        let before = windows(pid);
        let browser = *before.first().ok_or_else(no_window)?;
        if name == "link-menu" {
            right_click_link(port)?;
            opened(pid, &before, "the link's menu")?;
            py::sleep(0.8);
        }
        if !name.starts_with("message") {
            return Ok(None);
        }
        // what is open before the message comes, and the view that shows it is; a bubble has a window of its own
        let first = match name {
            "message-find" => Some((IDC_FIND, Some("FindBarView"))),
            // a bubble of the address bar, which opens at the same side
            "message-bubble" => Some((IDC_BOOKMARK_THIS_TAB, None)),
            "message-side-panel" | "message-full-screen-panel" => {
                Some((IDC_SHOW_BOOKMARK_SIDE_PANEL, Some("SidePanel")))
            }
            _ => None,
        };
        if let Some((command, view)) = first {
            win::command(browser, command);
            match view {
                None => {
                    opened(pid, &before, "the bubble")?;
                }
                Some(view) if !win::shows_view(pid, view)? => {
                    return Err(Error::Value(format!("{view} did not open")));
                }
                Some(_) => {}
            }
        }
        if first.is_some() || name == "message-full-screen" {
            // what was asked for opens; the text on how to leave the full screen goes
            py::sleep(3.0);
        }
        // where the app menu's button is, asked before the message, which stays for 8 s
        let button = match name {
            "message-click" => Some(menu_button(pid)?),
            _ => None,
        };
        let before = windows(pid);
        win::command(browser, IDC_READING_LIST_MENU_ADD_TAB);
        let message = opened(pid, &before, "the message")?;
        // it slides into its place
        py::sleep(0.8);
        match name {
            "message-then-find" => gives_way(browser, message)?,
            _ => {
                if let Some(button) = button {
                    click_beside(pid, browser, message, &button)?;
                }
            }
        }
        Ok(Some(message))
    }

    /// The app menu's button, asked for up to 6 s: the browser builds its accessibility tree at the first question
    /// and has no answer to that one.
    fn menu_button(pid: u32) -> Result<win::Button> {
        for _ in 0..12 {
            if let Some(button) = win::app_menu_button(pid)? {
                return Ok(button);
            }
            py::sleep(0.5);
        }
        Err(Error::Value("no app menu button".into()))
    }

    /// Waits up to 30 s for the first tab's page: on a busy PC it comes late, and a page that is not there yet can't
    /// be added to the reading list.
    fn page_loaded(port: u16) -> Result<()> {
        let end = py::monotonic() + 30.0;
        while py::monotonic() < end {
            if let Ok(listing) = http::get_json(&format!("http://127.0.0.1:{port}/json/list"), 5.0) {
                for t in py::iter_of(&listing)? {
                    if py::eq_of(common::pget(&t, "title")?, &json!("Tab 1")) {
                        return Ok(());
                    }
                }
            }
            py::sleep(0.2);
        }
        Err(Error::Value("the first tab's page did not load".into()))
    }

    fn no_window() -> Error {
        Error::Value("the browser has no window".into())
    }

    /// The message of a start after an update, waited for until it is in its place.
    fn shown_at_start(pid: u32) -> Result<Hwnd> {
        for _ in 0..50 {
            if let Some(browser) = windows(pid).first() {
                let message = opened(pid, &[*browser], "the message")?;
                // the window is still being drawn for the first time
                py::sleep(2.0);
                return Ok(message);
            }
            py::sleep(0.2);
        }
        Err(no_window())
    }

    /// The app menu opened by a click on the lowest row of its button, where the message's shadow lies over it: the
    /// message must let a click through in the whole of that row.
    fn click_beside(pid: u32, browser: Hwnd, message: Hwnd, button: &win::Button) -> Result<()> {
        let (r, y) = (place(message)?, (button.y + button.h) as i32 - 1);
        let (left, right) = (r.left.max(button.x as i32), r.right.min((button.x + button.w) as i32));
        if left >= right || !(r.top..r.bottom).contains(&y) {
            return Err(Error::Value(
                "the message is not over the app menu's button: no click tried".into(),
            ));
        }
        let taken = (left..right)
            .map(|x| win::hit_test(message, x, y))
            .find(|hit| *hit != win::HTTRANSPARENT);
        if let Some(hit) = taken {
            // one that closed meanwhile takes nothing
            place(message)?;
            return Err(Error::Value(format!(
                "the message takes a click on the app menu's button (hit test {hit})"
            )));
        }
        let before = windows(pid);
        win::click(browser, (left + right) / 2, y);
        opened(pid, &before, "the app menu")?;
        py::sleep(0.8);
        Ok(())
    }

    /// The find bar opened under the message: the message must move to the left, out of its way, and go back once it
    /// is closed. It is open again for the picture.
    fn gives_way(browser: Hwnd, message: Hwnd) -> Result<()> {
        let alone = place(message)?;
        win::command(browser, IDC_FIND);
        py::sleep(0.8);
        let beside = place(message)?;
        if beside.right >= alone.right {
            return Err(Error::Value(format!(
                "the message stayed at {}..{} when the find bar opened",
                beside.left, beside.right
            )));
        }
        win::command(browser, IDC_CLOSE_FIND_OR_STOP);
        py::sleep(0.8);
        let after = place(message)?;
        // the first move makes it 2 px smaller, by the border Chromium takes off a message once it is made
        if after.right != alone.right || (after.left - alone.left).abs() > 2 || (after.top - alone.top).abs() > 2 {
            return Err(Error::Value(format!(
                "the message is at {}..{} after the find bar closed, not at {}..{}",
                after.left, after.right, alone.left, alone.right
            )));
        }
        win::command(browser, IDC_FIND);
        py::sleep(0.8);
        Ok(())
    }

    fn right_click_link(port: u16) -> Result<()> {
        let listing = http::get_json(&format!("http://127.0.0.1:{port}/json/list"), 5.0)?;
        // `next(t for t in listing if t.get("type") == "page")`: Python's iteration and get
        let mut page = None;
        for t in py::iter_of(&listing)? {
            if py::eq_of(common::pget(&t, "type")?, &json!("page")) {
                page = Some(t);
                break;
            }
        }
        let page = page.ok_or(Error::Iteration)?;
        let mut ws = WebSocket::new(&common::ws_url(&page)?)?;
        let clicked = (|| -> Result<()> {
            let reply = ws.call(
                "Runtime.evaluate",
                json!({"returnByValue": true, "expression": "JSON.stringify((r => ({x: r.left + r.width / 2, y: \
                       r.top + r.height / 2}))(document.getElementById('link').getBoundingClientRect()))"}),
            )?;
            // ["result"]["value"]: a KeyError names the key that is missing
            let value = common::item(common::item(&reply, "result")?, "value")?.clone();
            let at = match &value {
                Value::Str(text) => py::loads_text(text)?,
                other => {
                    return Err(Error::Type(format!(
                        "the JSON object must be str, bytes or bytearray, not {}",
                        common::type_name(other)
                    )))
                }
            };
            let x = common::item(&at, "x")?.clone();
            let y = common::item(&at, "y")?.clone();
            for kind in ["mousePressed", "mouseReleased"] {
                ws.call(
                    "Input.dispatchMouseEvent",
                    json!({"type": kind, "x": x, "y": y, "button": "right", "clickCount": 1}),
                )?;
            }
            Ok(())
        })();
        ws.close();
        clicked
    }

    #[allow(clippy::too_many_arguments)]
    pub fn one(
        browser: &Path,
        label: &str,
        name: &str,
        extra: &[&str],
        url: &str,
        out: &Path,
        work: &Path,
        host_rules: &str,
    ) -> Result<Option<PathBuf>> {
        let target = out.join(format!("{label}-{name}.png"));
        let failed = out.join(format!("{label}-{name}-failed.png"));
        // no picture of an earlier run stays beside this one's
        for old in [&target, &failed] {
            let _ = std::fs::remove_file(old);
        }
        let profile = common::mkdtemp("ui-", work)?;
        if name == "message-updated" {
            // the first start of a build newer than the profile's last one, with the same major version
            let version = bench::file_version(browser);
            let major = version.split('.').next().unwrap_or_default();
            let state = profile.join("Local State");
            std::fs::write(
                &state,
                format!(r#"{{"toast": {{"non_milestone_update_toast_version": "{major}.0.0.1"}}}}"#),
            )
            .map_err(|e| {
                files::rmtree(&profile);
                files::open_error(&e, &state)
            })?;
        }
        let command = launch_command(browser, &profile, host_rules, extra, url);
        let mut proc = bench::spawn(&command, false).inspect_err(|_| files::rmtree(&profile))?;
        let mut port = None;
        let made = (|| -> Result<Option<PathBuf>> {
            let p = devtools_port(&profile)?;
            port = Some(p);
            let ready = if name == "message-updated" {
                // it comes with the window and stays for 4 s
                shown_at_start(proc.pid()).map(Some)
            } else {
                page_loaded(p).and_then(|()| {
                    py::sleep(4.0);
                    prepare(p, proc.pid(), name)
                })
            };
            let message = ready.inspect_err(|_| {
                // what was on the screen instead
                let _ = capture(proc.pid(), &failed);
            })?;
            if !capture(proc.pid(), &target)? {
                return Ok(None);
            }
            if let Some(gone) = message.and_then(|message| place(message).err()) {
                let _ = std::fs::rename(&target, &failed);
                return Err(gone);
            }
            Ok(Some(target.clone()))
        })();
        let closed = port.is_some_and(|p| {
            if ["link-menu", "message-click"].contains(&name) {
                if let Some(browser) = windows(proc.pid()).first() {
                    win::escape(*browser);
                    py::sleep(0.3);
                }
            }
            close_browser(p, &mut proc).is_ok()
        });
        if !closed {
            bench::stop(&mut proc, &profile);
        }
        files::rmtree(&profile);
        made
    }
}

/// `run()`: every configuration of every browser; the pictures made.
pub fn run(
    browsers: &[(PathBuf, String)],
    out: &Path,
    out_text: &str,
    work: &Path,
    say: &mut dyn Write,
) -> Result<Vec<PathBuf>> {
    std::fs::create_dir_all(out).map_err(|e| crate::common::file_error(&e, out))?;
    std::fs::create_dir_all(work).map_err(|e| crate::common::file_error(&e, work))?;
    let pages = start_pages()?;
    let rules = "MAP * ~NOTFOUND, EXCLUDE 127.0.0.1";
    let url = format!("http://127.0.0.1:{}/", pages.port());
    let mut made = Vec::new();
    for (browser, label) in browsers {
        for (name, extra) in CONFIGS {
            let mut done = one(browser, label, name, extra, &url, out, work, rules);
            // a message shows for a few seconds only: a busy computer gets a second try, and says so
            if name.starts_with("message") && !matches!(&done, Ok(Some(_))) {
                let why = done.err().map_or("no window found".into(), |e| e.line());
                let _ = writeln!(say, "once more  {label} {name}: {why}");
                done = one(browser, label, name, extra, &url, out, work, rules);
            }
            let (picture, shown) = match done {
                Ok(Some(picture)) => (
                    Some(picture),
                    crate::common::join(out_text, &format!("{label}-{name}.png")),
                ),
                Ok(None) => (None, "no window found".into()),
                // the next one starts a browser of its own
                Err(e) => (None, e.line()),
            };
            let word = if picture.is_some() { "made" } else { "FAILED" };
            let _ = writeln!(say, "{word}  {label} {name}: {shown}");
            if let Some(picture) = picture {
                made.push(picture);
            }
        }
    }
    drop(pages);
    Ok(made)
}

#[cfg(windows)]
#[allow(clippy::too_many_arguments)]
fn one(
    browser: &Path,
    label: &str,
    name: &str,
    extra: &[&str],
    url: &str,
    out: &Path,
    work: &Path,
    host_rules: &str,
) -> Result<Option<PathBuf>> {
    windows::one(browser, label, name, extra, url, out, work, host_rules)
}

#[cfg(not(windows))]
#[allow(clippy::too_many_arguments)]
fn one(_: &Path, _: &str, _: &str, _: &[&str], _: &str, _: &Path, _: &Path, _: &str) -> Result<Option<PathBuf>> {
    Err(Error::Os("the browser's windows are pictured on Windows only".into()))
}

/// `main()` after its command line (one label for each browser, checked before): the exit status.
pub fn main(browsers: &[(PathBuf, String)], out: &str, work: &Path, say: &mut dyn Write, err: &mut dyn Write) -> u8 {
    #[cfg(windows)]
    thoron_qa::win::dpi_aware();
    match run(browsers, Path::new(out), out, &work.join("ui-look"), say) {
        Ok(made) => {
            let want = browsers.len() * CONFIGS.len();
            let _ = writeln!(say, "UI LOOK: {} of {want} pictures", made.len());
            if made.len() == want {
                0
            } else {
                1
            }
        }
        Err(e) => crate::common::crashed(&e, err),
    }
}
