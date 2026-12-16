// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! `thoron-qa-adblock-lists ui-look-check`: pictures of the hand-ported upstream UI options in a running build, beside
//! the same in an older one (ROADMAP P2.23). Each configuration starts the browser in a real window on the screen with
//! a throwaway profile, offline, with three local tabs; only the browser's own windows are captured, each by itself
//! (PrintWindow), never the screen. The pictures are for a person to compare; nothing is judged. Windows only.
//! The whole text and the command line: [`crate::texts::UI_LOOK_DOC`].

use std::io::Write;
use std::path::{Path, PathBuf};

use thoron_qa::error::{Error, Result};
use thoron_qa::http;

use crate::texts::UI_LOOK_PAGE as PAGE;

/// Each configuration: its name and the switches it adds.
pub const CONFIGS: [(&str, &[&str]); 7] = [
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
    use thoron_qa::{bench, files, http, py, win};

    use crate::common;

    #[link(name = "user32")]
    extern "system" {
        fn keybd_event(key: u8, scan: u8, flags: u32, extra: usize);
    }

    /// The browser's windows, each printed by itself, laid out where they are: nothing else of the screen.
    pub fn capture(pid: u32, target: &Path) -> Result<bool> {
        let found = win::windows_of(pid);
        if found.is_empty() {
            return Ok(false);
        }
        let mut pictures = Vec::new();
        // the largest (the browser's window) first, a menu over it
        for (hwnd, r) in &found {
            let Ok(picture) = win::capture(pid, *hwnd) else {
                return Ok(false);
            };
            pictures.push((r.left, r.top, picture.w as i32, picture.h as i32, picture.to_rgb()));
        }
        let (w, h, rgb) = compose(&pictures);
        std::fs::write(target, crate::pngfile::encode(w, h, &rgb))
            .map_err(|e| thoron_qa::files::open_error(&e, target))?;
        Ok(true)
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
        let profile = common::mkdtemp("ui-", work)?;
        let mut proc = bench::spawn(&launch_command(browser, &profile, host_rules, extra, url), false)?;
        let mut port = None;
        let target = out.join(format!("{label}-{name}.png"));
        let made = (|| -> Result<Option<PathBuf>> {
            let p = devtools_port(&profile)?;
            port = Some(p);
            py::sleep(4.0);
            if name == "link-menu" {
                right_click_link(p)?;
                py::sleep(1.2);
            }
            Ok(if capture(proc.pid(), &target)? {
                Some(target.clone())
            } else {
                None
            })
        })();
        let closed = match port {
            Some(p) => {
                if name == "link-menu" {
                    // Esc closes the menu
                    // SAFETY: plain values; the key is pressed and let go.
                    unsafe {
                        keybd_event(0x1B, 0, 0, 0);
                        keybd_event(0x1B, 0, 2, 0);
                    }
                    py::sleep(0.3);
                }
                close_browser(p, &mut proc)
            }
            None => {
                bench::stop(&mut proc, &profile);
                Ok(())
            }
        };
        closed?;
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
            let picture = one(browser, label, name, extra, &url, out, work, rules)?;
            let shown = match &picture {
                Some(_) => crate::common::join(out_text, &format!("{label}-{name}.png")),
                None => "no window found".into(),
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
