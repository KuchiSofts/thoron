// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The About page's way back of a copy that keeps the version before (ROADMAP P3.27), pressed through DevTools as
//! a person presses it. The checks of such a copy run [`main`] beside its browser, in Windows Sandbox and on a
//! Linux test machine, and judge what it saw with [`problems`].

use std::path::Path;

use thoron_common::base64;
use thoron_common::pyjson::{json, Map, Value};

use crate::about_updater_states_check::FIND_ALL;
use crate::cdp::{Pump, WebSocket};
use crate::error::{Error, Result};
use crate::{files, http, py};

/// What is done with the way back the page offers. Each run cancels the warning once first.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Act {
    /// The warning is confirmed.
    GoBack,
    /// The warning is confirmed, and so is the second one: no snapshot of the profile verifies.
    GoBackAnyway,
    /// The warning is confirmed, but a page asks whether to leave it and the answer is to stay. Then the browser
    /// restarts for another reason.
    CalledOff,
}

impl Act {
    /// The act of that name on the command line.
    pub fn named(name: &str) -> Option<Act> {
        match name {
            "go-back" => Some(Act::GoBack),
            "go-back-anyway" => Some(Act::GoBackAnyway),
            "called-off" => Some(Act::CalledOff),
            _ => None,
        }
    }
}

const ABOUT: &str = "chrome://settings/help";
/// A page left open: a way back that keeps the profile opens it again.
const OPEN_PAGE: &str = "chrome://version/";

const BUTTON: &str = "el.id === 'thoronWayBackButton'";
const CONFIRM: &str = "el.id === 'thoronWayBackConfirm'";
const CANCEL: &str = "el.matches('#thoronWayBackDialog .cancel-button')";

/// The way back as the page shows it, as JSON: the row (`label`, `help`, `no_copy`, `failed`) and the warning over
/// it (`title`, `body`, `confirm`), "" for what is not on the page.
pub fn js_way_back() -> String {
    format!(
        "(() => {{ {FIND_ALL} const at = (id) => all.find(el => el.id === id); \
         const text = (el) => el && el.getBoundingClientRect().width > 0 ? \
         el.textContent.trim().replace(/\\s+/g, ' ') : ''; \
         const label = at('thoronWayBackLabel'); const dialog = at('thoronWayBackDialog'); \
         const part = (found) => dialog ? [...dialog.querySelectorAll(found)].map(text).join(' ') : ''; \
         return JSON.stringify({{label: text(label), help: text(label && label.nextElementSibling), \
         no_copy: text(at('thoronWayBackNoCopy')), failed: text(at('thoronWayBackFailed')), \
         title: part('[slot=title]'), body: part('[slot=body] p'), confirm: text(at('thoronWayBackConfirm'))}}); }})()"
    )
}

/// A button of the page pressed: "pressed", or "hidden" when it is not there to be pressed.
fn js_press(which: &str) -> String {
    format!(
        "(() => {{ {FIND_ALL} const b = all.find(el => {which}); \
         if (!b || b.disabled || b.getBoundingClientRect().width === 0) return 'hidden'; \
         b.click(); return 'pressed'; }})()"
    )
}

fn text_of<'a>(seen: &'a Value, key: &str) -> &'a str {
    seen.get(key).and_then(Value::as_str).unwrap_or_default()
}

/// The version the browser on `port` tells, and its DevTools address, another one at each start.
fn browser(port: u16) -> Result<(String, String)> {
    let told = http::get_json(&format!("http://127.0.0.1:{port}/json/version"), 5.0)?;
    let version = text_of(&told, "Browser").rsplit('/').next().unwrap_or_default();
    Ok((version.into(), text_of(&told, "webSocketDebuggerUrl").into()))
}

/// A new tab at `url`.
fn open(port: u16, url: &str) -> Result<WebSocket> {
    let target = http::put_json(&format!("http://127.0.0.1:{port}/json/new?{url}"), 10.0)?;
    WebSocket::of_target(&target, 30.0)
}

/// The way back read every half second until it is as `done` says or `seconds` have passed: what was read last.
fn wait(page: &mut WebSocket, seconds: f64, done: &dyn Fn(&Value) -> bool) -> Result<Value> {
    let end = py::monotonic() + seconds;
    loop {
        let seen = py::loads(page.evaluate(&js_way_back())?.as_str().unwrap_or("{}"))?;
        if done(&seen) || py::monotonic() > end {
            return Ok(seen);
        }
        py::sleep(0.5);
    }
}

fn press(page: &mut WebSocket, which: &str) -> Result<()> {
    if page.evaluate(&js_press(which))?.as_str() == Some("pressed") {
        return Ok(());
    }
    Err(Error::Runtime(format!("nothing to press: {which}")))
}

/// A page that asks whether to leave it.
fn asking_page(port: u16) -> Result<Pump> {
    let mut page = open(port, "about:blank")?.into_pump()?;
    page.call("Page.enable", Value::Null, 20.0)?;
    // the browser lets a page ask only once a person has used it
    let ask = json!({"expression": "window.onbeforeunload = (e) => e.preventDefault(); 1", "userGesture": true});
    page.call("Runtime.evaluate", ask, 20.0)?;
    Ok(page)
}

/// The question of [`asking_page`] waited for and answered: stay.
fn stay(page: &mut Pump) -> Result<()> {
    let end = py::monotonic() + 60.0;
    let asks = |e: &Value| text_of(e, "method") == "Page.javascriptDialogOpening";
    while !page.events.iter().any(asks) {
        if py::monotonic() > end || !page.pump_some(0.5)? {
            return Err(Error::Runtime("no page asked whether to leave it".into()));
        }
    }
    page.call("Page.handleJavaScriptDialog", json!({"accept": false}), 20.0)?;
    Ok(())
}

/// The version the browser tells once another start of it answers on `port`, up to three minutes from now.
fn next_start(port: u16, address: &str) -> Result<String> {
    let end = py::monotonic() + 180.0;
    while py::monotonic() < end {
        match browser(port) {
            Ok((version, now)) if now != address => return Ok(version),
            _ => py::sleep(0.5),
        }
    }
    Err(Error::Runtime("the browser did not start again".into()))
}

/// How long [`drive`] waits, in seconds.
pub struct Waits {
    /// For the page to show its way back.
    pub row: f64,
    /// After a restart, and after the answer to stay, before the browser is looked at.
    pub settle: f64,
}

/// What was seen so far, in `file`.
struct Seen<'a> {
    file: &'a Path,
    found: Map,
}

impl Seen<'_> {
    fn write(&self) -> Result<()> {
        files::write_text_py(self.file, &py::dumps_indent(&Value::Map(self.found.clone()), 1))
    }

    fn keep(&mut self, key: &str, value: Value) -> Result<()> {
        self.found.insert(key.into(), value);
        self.write()
    }

    /// The page as a picture for a person to look at, beside `file` as `<its name>-<name>.png`. The run goes on
    /// without one.
    fn picture(&self, page: &mut WebSocket, name: &str) {
        let png = page
            .call("Page.captureScreenshot", json!({"format": "png"}))
            .ok()
            .and_then(|shot| base64::decode_text(text_of(&shot, "data"), true).ok());
        let stem = self.file.file_stem().unwrap_or_default().to_string_lossy();
        if let Some(png) = png {
            let _ = std::fs::write(self.file.with_file_name(format!("{stem}-{name}.png")), png);
        }
    }

    fn act(&mut self, port: u16, act: Act, waits: &Waits) -> Result<()> {
        let (version, address) = browser(port)?;
        self.keep("version", json!(version))?;
        open(port, OPEN_PAGE)?.close();
        let mut about = open(port, ABOUT)?;
        let offered = |seen: &Value| !text_of(seen, "label").is_empty();
        let warned = |seen: &Value| !text_of(seen, "title").is_empty();
        self.keep("page", wait(&mut about, waits.row, &offered)?)?;
        self.picture(&mut about, "page");
        press(&mut about, BUTTON)?;
        let warning = wait(&mut about, 10.0, &warned)?;
        self.keep("warning", warning.clone())?;
        self.picture(&mut about, "warning");
        press(&mut about, CANCEL)?;
        self.keep("cancelled", wait(&mut about, 10.0, &|seen| !warned(seen))?)?;

        let mut asking = (act == Act::CalledOff).then(|| asking_page(port)).transpose()?;
        press(&mut about, BUTTON)?;
        wait(&mut about, 10.0, &warned)?;
        press(&mut about, CONFIRM)?;
        if act == Act::GoBackAnyway {
            // the OK checks the snapshot first, which may be large
            let another = |seen: &Value| warned(seen) && text_of(seen, "title") != text_of(&warning, "title");
            self.keep("second_warning", wait(&mut about, 120.0, &another)?)?;
            self.picture(&mut about, "second-warning");
            press(&mut about, CONFIRM)?;
        }
        if let Some(page) = &mut asking {
            stay(page)?;
            py::sleep(waits.settle);
            self.keep("stayed", json!(browser(port).is_ok_and(|(_, now)| now == address)))?;
            self.keep("page_stayed", wait(&mut about, 0.0, &|_| true)?)?;
            page.call(
                "Runtime.evaluate",
                json!({"expression": "window.onbeforeunload = null; 1"}),
                20.0,
            )?;
            // the restart another page of Settings asks for
            about.evaluate("chrome.send('restart'); 1")?;
        }
        self.keep("after", json!(next_start(port, &address)?))?;
        py::sleep(waits.settle);
        let targets = http::get_json(&format!("http://127.0.0.1:{port}/json/list"), 10.0)?;
        let tabs: Vec<Value> = py::iter_of(&targets)?
            .iter()
            .filter(|target| text_of(target, "type") == "page")
            .map(|target| json!(text_of(target, "url")))
            .collect();
        self.keep("tabs", json!(tabs))?;
        let mut about = open(port, ABOUT)?;
        // no row is a page that offers nothing, so it gets its time to come
        self.keep("page_after", wait(&mut about, waits.settle, &offered)?)
    }
}

/// The browser on `port` through one [`Act`]. What is seen goes to the JSON file `file` as it is seen, with what
/// stopped the run as `error`, and pictures of the page beside it. Err: `file` could not be written.
pub fn drive(port: u16, act: Act, waits: &Waits, file: &Path) -> Result<()> {
    let mut seen = Seen {
        file,
        found: Map::new(),
    };
    if let Err(e) = seen.act(port, act, waits) {
        let error = json!(format!("{}: {e}", e.kind()));
        seen.found.insert("error".into(), error);
    }
    seen.write()
}

/// `<act> <port> <file>`: [`drive`]. The exit status: 0 once the file is written, 2 for other arguments.
pub fn main(args: &[String]) -> u8 {
    let [act, port, file] = args else {
        eprintln!("usage: <go-back | go-back-anyway | called-off> <port> <file>");
        return 2;
    };
    let (Some(act), Ok(port)) = (Act::named(act), port.parse::<u16>()) else {
        eprintln!("not an act and a port: {act} {port}");
        return 2;
    };
    let waits = Waits {
        row: 60.0,
        settle: 10.0,
    };
    match drive(port, act, &waits, Path::new(file)) {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("{e}");
            1
        }
    }
}

/// What a run should have seen: the version left (`new`), the one before it (`old`), whether the update between
/// them crossed a Chromium major version and whether the copy has no snapshot of the profile from before it.
pub struct Expected<'a> {
    pub act: Act,
    pub new: &'a str,
    pub old: &'a str,
    pub major: bool,
    pub no_copy: bool,
}

/// What is wrong with what [`main`] saw (its JSON file), one sentence each; nothing when all is as `want` says.
pub fn problems(seen: &Value, want: &Expected) -> Vec<String> {
    let (new, old) = (want.new, want.old);
    let mut out = Vec::new();
    if let Some(error) = seen.get("error") {
        out.push(format!("the page's run stopped: {}", py::str(error)));
    }
    let empty = json!({});
    let mut is = |step: &str, key: &str, expected: &str| {
        let got = text_of(seen.get(step).unwrap_or(&empty), key);
        if got != expected {
            out.push(format!("{step}: {key} is {got:?}, not {expected:?}"));
        }
    };
    let label = format!("Go back to Thoron {old}");
    let help = format!(
        "The version this copy ran before Thoron {new}. It is still in this copy's folder, so nothing is downloaded."
    );
    let no_copy = if want.no_copy {
        format!(
            "There is no copy of your profile from before the update to Thoron {new}, so your profile stays as it is if \
             you go back."
        )
    } else {
        String::new()
    };
    // a warning cancelled, and a way back called off, leave the offer as it was
    let mut offers = vec!["page", "cancelled"];
    if want.act == Act::CalledOff {
        offers.extend(["page_stayed", "page_after"]);
    }
    for step in offers {
        is(step, "label", &label);
        is(step, "help", &help);
        is(step, "no_copy", &no_copy);
        is(step, "failed", "");
        is(step, "title", "");
    }
    is("warning", "title", &format!("Go back to Thoron {old}?"));
    is("warning", "confirm", "Go back");
    let profile = if want.major && !want.no_copy {
        format!(
            "Your bookmarks, settings, saved passwords, history, cookies, autofill data, address bar suggestions, most \
             visited sites and open tabs are put back as they were before the update to Thoron {new}, and what changed \
             in them since then is lost. The rest of your profile stays as it is now, and site icons may be lost. "
        )
    } else {
        String::new()
    };
    is(
        "warning",
        "body",
        &format!(
            "Thoron closes and starts again as Thoron {old}. Thoron {new} is skipped until a newer release comes out. \
             {profile}Thoron {old} lacks the fixes of Thoron {new}."
        ),
    );
    if want.act == Act::GoBackAnyway {
        is("second_warning", "title", "Go back without a snapshot?");
        is("second_warning", "confirm", "Go back anyway");
        is(
            "second_warning",
            "body",
            &format!(
                "No snapshot of your profile from before Thoron {new} can be verified, so the profile cannot be put \
                 back. If you go back anyway, Thoron {old} keeps your profile as it is, but erases what the newer \
                 version moved ahead in some of its databases: autofill data, site icons and top sites. Everything \
                 else is kept."
            ),
        );
    }
    let stays = want.act == Act::CalledOff;
    if !stays {
        // it has no version before of its own, and never offers the newer one
        is("page_after", "label", "");
    }
    for (key, expected) in [("version", new), ("after", if stays { new } else { old })] {
        let got = text_of(seen, key);
        if got != expected {
            out.push(format!("{key}: the browser tells version {got:?}, not {expected:?}"));
        }
    }
    if stays && seen.get("stayed") != Some(&json!(true)) {
        out.push("the browser did not stay open after the answer to stay".into());
    }
    // the profile put back has the tabs of its own time
    if !(want.major && want.act == Act::GoBack) {
        let tabs = seen.get("tabs").and_then(Value::as_array).cloned().unwrap_or_default();
        for page in [OPEN_PAGE, ABOUT] {
            if !tabs.contains(&json!(page)) {
                out.push(format!(
                    "{page} was open and did not come back ({})",
                    py::str(&json!(tabs))
                ));
            }
        }
    }
    out
}
