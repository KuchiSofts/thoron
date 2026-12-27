// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The About page's way back of a copy that keeps the version before (ROADMAP P3.27), pressed through DevTools as
//! a person presses it. The checks of such a copy run [`main`] beside its browser, in Windows Sandbox and on a
//! Linux test machine, and judge what it saw with [`problems`] and what became of the copy with [`copy_problems`].
//! An installed copy keeps no version before: its browser closes and ThoronSetup does the rest, so its run
//! ([`drive_installed`]) ends with the browser gone and is judged with [`installed_problems`].

use std::path::Path;

use thoron_common::base64;
use thoron_common::pyjson::{json, Map, Value};

use crate::about_updater_check::READ_STATUS;
use crate::about_updater_states_check::{checking, FIND_ALL};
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
/// it (`title`, `body`, `confirm`), "" for what is not on the page; `about` is the page's version line, always there.
pub fn js_way_back() -> String {
    format!(
        "(() => {{ {FIND_ALL} const at = (id) => all.find(el => el.id === id); \
         const text = (el) => el && el.getBoundingClientRect().width > 0 ? \
         el.textContent.trim().replace(/\\s+/g, ' ') : ''; \
         const label = at('thoronWayBackLabel'); const dialog = at('thoronWayBackDialog'); \
         const part = (found) => dialog ? [...dialog.querySelectorAll(found)].map(text).join(' ') : ''; \
         const about = all.find(el => el.classList.contains('secondary') && /\\d+\\.\\d+\\.\\d+/.test(el.textContent)); \
         return JSON.stringify({{about: text(about), label: text(label), help: text(label && label.nextElementSibling), \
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

fn offered(seen: &Value) -> bool {
    !text_of(seen, "label").is_empty()
}

fn warned(seen: &Value) -> bool {
    !text_of(seen, "title").is_empty()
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

    /// The page's way back looked at, pressed and called off once: the page, the browser's address and the warning.
    fn cancelled(&mut self, port: u16, waits: &Waits) -> Result<(WebSocket, String, Value)> {
        let (version, address) = browser(port)?;
        self.keep("version", json!(version))?;
        open(port, OPEN_PAGE)?.close();
        let mut about = open(port, ABOUT)?;
        self.keep("page", wait(&mut about, waits.row, &offered)?)?;
        self.picture(&mut about, "page");
        press(&mut about, BUTTON)?;
        let warning = wait(&mut about, 10.0, &warned)?;
        self.keep("warning", warning.clone())?;
        self.picture(&mut about, "warning");
        press(&mut about, CANCEL)?;
        self.keep("cancelled", wait(&mut about, 10.0, &|seen| !warned(seen))?)?;
        Ok((about, address, warning))
    }

    /// An installed copy's way back confirmed: whether its browser closed, and the page as it was left if it did not.
    fn installed(&mut self, port: u16, waits: &Waits) -> Result<()> {
        let (mut about, _, _) = self.cancelled(port, waits)?;
        // the page looks for an update when it opens, and the browser goes back only once that look has ended
        let end = py::monotonic() + waits.row;
        let line = loop {
            let seen = py::loads(about.evaluate(READ_STATUS)?.as_str().unwrap_or("{}"))?;
            let line = text_of(&seen, "text").to_string();
            if (!line.is_empty() && !checking().is_match(&line)) || py::monotonic() > end {
                break line;
            }
            py::sleep(0.5);
        };
        self.keep("update_line", json!(line))?;
        press(&mut about, BUTTON)?;
        wait(&mut about, 10.0, &warned)?;
        press(&mut about, CONFIRM)?;
        let end = py::monotonic() + waits.row;
        while browser(port).is_ok() && py::monotonic() < end {
            py::sleep(0.5);
        }
        let closed = browser(port).is_err();
        self.keep("closed", json!(closed))?;
        if !closed {
            self.keep("page_stayed", wait(&mut about, 0.0, &|_| true)?)?;
        }
        Ok(())
    }

    fn act(&mut self, port: u16, act: Act, waits: &Waits) -> Result<()> {
        let (mut about, address, warning) = self.cancelled(port, waits)?;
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
    drive_as(file, |seen| seen.act(port, act, waits))
}

/// [`drive`] for an installed copy: the warning cancelled once, then confirmed, until its browser is gone.
pub fn drive_installed(port: u16, waits: &Waits, file: &Path) -> Result<()> {
    drive_as(file, |seen| seen.installed(port, waits))
}

fn drive_as(file: &Path, run: impl FnOnce(&mut Seen) -> Result<()>) -> Result<()> {
    let mut seen = Seen {
        file,
        found: Map::new(),
    };
    if let Err(e) = run(&mut seen) {
        let error = json!(format!("{}: {e}", e.kind()));
        seen.found.insert("error".into(), error);
    }
    seen.write()
}

/// The name on the command line of [`drive_installed`].
pub const INSTALLED: &str = "installed";

/// `<act> <port> <file>`: [`drive`] or [`drive_installed`]. The exit status: 0 once the file is written, 2 for
/// other arguments.
pub fn main(args: &[String]) -> u8 {
    let [act, port, file] = args else {
        eprintln!("usage: <go-back | go-back-anyway | called-off | {INSTALLED}> <port> <file>");
        return 2;
    };
    let kept = Act::named(act);
    let (true, Ok(port)) = (kept.is_some() || act == INSTALLED, port.parse::<u16>()) else {
        eprintln!("not an act and a port: {act} {port}");
        return 2;
    };
    let waits = Waits {
        row: 60.0,
        settle: 10.0,
    };
    let file = Path::new(file);
    let done = match kept {
        Some(act) => drive(port, act, &waits, file),
        None => drive_installed(port, &waits, file),
    };
    match done {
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

/// Where [`shown`] has the day the snapshot was taken.
const DAY: &str = "<day>";

/// `text` with the first day in it, as ", on 2026-12-22,", named [`DAY`].
fn without_day(text: &str) -> String {
    const BEFORE: &str = ", on ";
    for (at, _) in text.match_indices(BEFORE) {
        let (head, rest) = text.split_at(at + BEFORE.len());
        let is_day = |day: &str| {
            day.bytes().enumerate().all(|(i, b)| {
                if i == 4 || i == 7 {
                    b == b'-'
                } else {
                    b.is_ascii_digit()
                }
            })
        };
        if rest.get(..10).is_some_and(is_day) {
            return format!("{head}{DAY}{}", &rest[10..]);
        }
    }
    text.into()
}

/// What the page shows at each step (step, key, text) when all is as `want` says.
fn shown(want: &Expected) -> Vec<(&'static str, &'static str, String)> {
    let (new, old) = (want.new, want.old);
    let mut out = Vec::new();
    let label = format!("Go back to Thoron {old}");
    let help = format!(
        "The version this copy ran before Thoron {new}. It is still in this copy's folder, so nothing is downloaded."
    );
    let no_copy = if want.no_copy {
        format!(
            "There is no copy of your profile from before the update to Thoron {new}, so it cannot be put back if you go \
             back."
        )
    } else {
        String::new()
    };
    // a warning cancelled, and a way back called off, leave the offer as it was
    let mut offers = vec!["page", "cancelled"];
    if want.act == Act::CalledOff {
        offers.extend(["page_stayed", "page_after"]);
    } else {
        // it has no version before of its own, and never offers the newer one
        out.push(("page_after", "label", String::new()));
    }
    for step in offers {
        out.push((step, "label", label.clone()));
        out.push((step, "help", help.clone()));
        out.push((step, "no_copy", no_copy.clone()));
        out.push((step, "failed", String::new()));
        out.push((step, "title", String::new()));
    }
    out.push(("warning", "title", format!("Go back to Thoron {old}?")));
    out.push(("warning", "confirm", "Go back".into()));
    let profile = if want.major && !want.no_copy {
        format!(
            "Your bookmarks, settings, saved passwords, history, cookies, autofill data, address bar suggestions, most \
             visited sites and open tabs are put back as they were before the update to Thoron {new}, on {DAY}, and \
             what changed in them since then is lost. The rest of your profile stays as it is now; an extension added \
             or updated since may have to be installed again, and site icons may be lost. "
        )
    } else {
        String::new()
    };
    out.push((
        "warning",
        "body",
        format!(
            "Thoron closes and starts again as Thoron {old}. Thoron {new} is skipped until a newer release comes out. \
             {profile}Thoron {old} lacks the fixes of Thoron {new}."
        ),
    ));
    if want.act == Act::GoBackAnyway {
        out.push(("second_warning", "title", "Go back without a snapshot?".into()));
        out.push(("second_warning", "confirm", "Go back anyway".into()));
        out.push((
            "second_warning",
            "body",
            format!(
                "No snapshot of your profile from before Thoron {new} can be verified, so the profile cannot be put \
                 back. If you go back anyway, Thoron {old} keeps your profile, but empties what the newer version \
                 moved ahead in some of its databases (autofill data, site icons, top sites), and may not show \
                 history, passwords or cookies it cannot read."
            ),
        ));
    }
    out
}

/// The version the browser tells before and after all is done.
fn versions<'a>(want: &Expected<'a>) -> [(&'static str, &'a str); 2] {
    let after = if want.act == Act::CalledOff { want.new } else { want.old };
    [("version", want.new), ("after", after)]
}

/// What [`main`] writes when all goes as `want` says: the tests of the checks start from it.
pub fn as_wanted(want: &Expected) -> Value {
    let mut seen = json!({"stayed": want.act == Act::CalledOff, "tabs": [OPEN_PAGE, ABOUT]});
    for (key, version) in versions(want) {
        seen.set(key, json!(version));
    }
    for (step, key, text) in shown(want) {
        let mut part = seen.get(step).cloned().unwrap_or_else(|| json!({}));
        part.set(key, json!(text.replace(DAY, "2026-12-22")));
        part.set("about", json!(format!("Version {}", want.old)));
        seen.set(step, part);
    }
    seen
}

/// What is wrong with what [`main`] saw (its JSON file), one sentence each; nothing when all is as `want` says.
pub fn problems(seen: &Value, want: &Expected) -> Vec<String> {
    let mut out = Vec::new();
    if let Some(error) = seen.get("error") {
        out.push(format!("the page's run stopped: {}", py::str(error)));
    }
    let empty = json!({});
    for (step, key, expected) in shown(want) {
        let got = without_day(text_of(seen.get(step).unwrap_or(&empty), key));
        if got != expected {
            out.push(format!("{step}: {key} is {got:?}, not {expected:?}"));
        }
    }
    // an older version's page that offers nothing must not be one that did not come up
    if text_of(seen.get("page_after").unwrap_or(&empty), "about").is_empty() {
        out.push("page_after: the About page shows no version".into());
    }
    for (key, expected) in versions(want) {
        let got = text_of(seen, key);
        if got != expected {
            out.push(format!("{key}: the browser tells version {got:?}, not {expected:?}"));
        }
    }
    if want.act == Act::CalledOff && seen.get("stayed") != Some(&json!(true)) {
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

/// What the page of an installed copy shows (step, key, text) on its way back from Thoron `new` to Thoron `old`,
/// two releases of one Chromium major version.
fn installed_shown(new: &str, old: &str) -> Vec<(&'static str, &'static str, String)> {
    let mut out = Vec::new();
    for step in ["page", "cancelled"] {
        out.push((step, "label", format!("Go back to Thoron {old}")));
        out.push((
            step,
            "help",
            format!("The version this computer ran before Thoron {new}, downloaded again from its release"),
        ));
        out.push((step, "no_copy", String::new()));
        out.push((step, "failed", String::new()));
        out.push((step, "title", String::new()));
    }
    out.push(("warning", "title", format!("Go back to Thoron {old}?")));
    out.push(("warning", "confirm", "Go back".into()));
    out.push((
        "warning",
        "body",
        format!(
            "Thoron closes, downloads Thoron {old} again, installs it in place of Thoron {new} and starts again. The \
             version left is skipped until a newer release comes out. Thoron {old} lacks the fixes of Thoron {new}."
        ),
    ));
    out
}

/// What [`drive_installed`] writes when all goes as it should: the tests of the check start from it.
pub fn installed_as_wanted(new: &str, old: &str) -> Value {
    let mut seen = json!({"closed": true});
    for (step, key, text) in installed_shown(new, old) {
        let mut part = seen.get(step).cloned().unwrap_or_else(|| json!({}));
        part.set(key, json!(text));
        seen.set(step, part);
    }
    seen
}

/// What is wrong with what [`drive_installed`] saw, one sentence each.
pub fn installed_problems(seen: &Value, new: &str, old: &str) -> Vec<String> {
    let mut out = Vec::new();
    if let Some(error) = seen.get("error") {
        out.push(format!("the page's run stopped: {}", py::str(error)));
    }
    let empty = json!({});
    for (step, key, expected) in installed_shown(new, old) {
        let got = text_of(seen.get(step).unwrap_or(&empty), key);
        if got != expected {
            out.push(format!("{step}: {key} is {got:?}, not {expected:?}"));
        }
    }
    if seen.get("closed") != Some(&json!(true)) {
        out.push("the browser did not close after the way back was confirmed".into());
    }
    out
}

/// What a run left in the copy; None is what could not be read.
#[derive(Clone, Default)]
pub struct Left {
    /// The lines of `Application/current`.
    pub current: Vec<String>,
    /// The versions whose programs run, each once.
    pub running: Vec<String>,
    /// The file `passed-over`, "" when there is none.
    pub passed_over: Option<String>,
    pub log: Option<String>,
    pub bookmarks: Option<String>,
    pub local_state: Option<String>,
}

/// What is wrong with what is left of a copy whose profile holds, since the update, `https://example.com/after` in
/// place of `https://example.com/before` in its bookmarks and `thoron_check_after_update` in its Local State.
pub fn copy_problems(left: &Left, want: &Expected) -> Vec<String> {
    let mut out = Vec::new();
    let (new, old) = (want.new, want.old);
    let stays = want.act == Act::CalledOff;
    let put_back = want.major && want.act == Act::GoBack;
    let (runs, passed_over) = if stays { (new, "") } else { (old, new) };
    if left.current.first().map(String::as_str) != Some(runs) {
        out.push(format!("current names {:?}, not {runs} first", left.current));
    }
    if left.running != [runs] {
        out.push(format!("{:?} runs, not {runs} alone", left.running));
    }
    let found = left.passed_over.as_deref().map(str::trim);
    if found != Some(passed_over) {
        out.push(format!("passed-over is {found:?}, not {passed_over:?}"));
    }

    let reason = if put_back { "put_back" } else { "keep" };
    let asked = format!("went_back_as_asked running={new} crashed=0 back={old} reason={reason}");
    let restored = format!("local_state_put_back running={new} crashed=0");
    match &left.log {
        None => out.push("update.log could not be read".into()),
        Some(log) => {
            // each line has its time first
            let events: Vec<&str> = log
                .lines()
                .filter_map(|l| l.trim().split_once(' '))
                .map(|(_, e)| e)
                .collect();
            for (event, wanted) in [
                ("went_back_as_asked", (!stays).then_some(asked.as_str())),
                ("local_state_put_back", put_back.then_some(restored.as_str())),
                ("go_back_failed", None),
                ("start_crashed", None),
                ("start_fell_back", None),
                ("start_asked", None),
            ] {
                let wanted = Vec::from_iter(wanted);
                let found = events.iter().copied().filter(|e| e.split(' ').next() == Some(event));
                let found: Vec<&str> = found.collect();
                if found != wanted {
                    out.push(format!("update.log has {found:?}, not {wanted:?}"));
                }
            }
        }
    }

    for (name, text, mark, there) in [
        ("Bookmarks", &left.bookmarks, "https://example.com/before", put_back),
        ("Bookmarks", &left.bookmarks, "https://example.com/after", !put_back),
        ("Local State", &left.local_state, "thoron_check_after_update", !put_back),
    ] {
        let has = text.as_ref().map(|text| text.contains(mark));
        if has != Some(there) {
            out.push(match has {
                None => format!("{name} could not be read"),
                Some(true) => format!("{name} holds {mark}"),
                Some(false) => format!("{name} does not hold {mark}"),
            });
        }
    }
    out.dedup();
    out
}
