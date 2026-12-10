// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! `thoron-qa-mail mail-place-check`: Thoron M-Notifier's envelope, where it is and what it says, checked end to end
//! and offline (ROADMAP P5.76). Windows only: the browser runs with a window placed off the screen and the
//! envelopes are found with Windows UI Automation (thoron-qa's `adblock_icon_check` and `win`); on other systems
//! the check says it does not apply. The whole text is [`crate::texts::MAIL_PLACE_DOC`].

use std::io::Write;
use std::path::Path;

#[cfg(windows)]
pub use imp::*;

/// What an envelope says, and so its name ("Thoron M-Notifier: 1 new, 4 unread").
pub const NAME: &str = "Thoron M-Notifier";
pub const PLACES: [&str; 3] = ["address", "both", "toolbar"];
/// Where in the toolbar and in the address bar, in the order the check sets them; the last of each is its
/// default.
pub const POSITIONS: [(&str, &str); 6] = [
    ("toolbar-position", "address"),
    ("toolbar-position", "menu"),
    ("toolbar-position", "extensions"),
    ("address-position", "end"),
    ("address-position", "start"),
    ("address-position", "icons"),
];
pub const SETTLE_S: f64 = 1.5;
pub const LOOK_S: f64 = 4.0;
pub const SHIELD: &str = "Thoron adblock";

/// `main()` after the command line: Windows only.
pub fn main(browser: &Path, work: &Path, out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    #[cfg(windows)]
    {
        if let Err(e) = std::fs::create_dir_all(work) {
            return crate::common::ended(err, &e.into());
        }
        match imp::run(&thoron_common::paths::resolve(browser), work, out) {
            Ok(problems) => crate::common::verdict(out, &problems, "MAIL PLACE CHECK"),
            Err(e) => crate::common::ended(err, &e),
        }
    }
    #[cfg(not(windows))]
    {
        let _ = (browser, work, err);
        let _ = writeln!(out, "MAIL PLACE CHECK: does not apply here (Windows only)");
        0
    }
}

#[cfg(windows)]
mod imp {
    use std::io::Write;
    use std::path::Path;

    use thoron_common::pyjson::{json, Value};
    use thoron_qa::adblock_icon_check::{menu_window, row, toolbar_buttons, windows};
    use thoron_qa::adblock_site_switch_check::{close_browser, devtools_port, open};
    use thoron_qa::cdp::WebSocket;
    use thoron_qa::error::{Error, Result};
    use thoron_qa::mail_check::{entry, feed, now_utc, Gmail, GET_STATE, MENU_URL};
    use thoron_qa::mail_imap_check::{loads_or, reply_value, send_expression};
    use thoron_qa::win::{self, Button, Hwnd};
    use thoron_qa::{bench, files, py};

    use super::{LOOK_S, NAME, PLACES, POSITIONS, SETTLE_S, SHIELD};
    use crate::common::{at, attr_get, caught, texts};

    /// A button as Python prints the dict UI Automation gave.
    pub fn button_repr(b: &Button) -> String {
        format!(
            "{{'name': {}, 'x': {}, 'y': {}, 'w': {}, 'h': {}}}",
            thoron_common::python::repr(&b.name),
            b.x,
            b.y,
            b.w,
            b.h
        )
    }

    /// `shield_of(buttons)`: Thoron adblock's shield in the toolbar (as tall as its buttons).
    pub fn shield_of(buttons: &[Button]) -> Option<&Button> {
        buttons.iter().find(|b| b.name.starts_with(SHIELD) && b.h >= 30)
    }

    /// `right_of_bar(buttons, ref)`: the toolbar's buttons right of the address bar, left to right: those after
    /// the widest gap of the row (the address bar).
    pub fn right_of_bar(buttons: &[Button], reference: &Button) -> Vec<Button> {
        let line: Vec<Button> = row(buttons, reference).into_iter().filter(|b| b.h >= 30).collect();
        if line.len() < 2 {
            return line;
        }
        // max((gap, n)): the widest gap, the last of the widest
        let mut widest = (i64::MIN, 0usize);
        for n in 0..line.len() - 1 {
            let gap = (line[n + 1].x - (line[n].x + line[n].w), n);
            if gap >= widest {
                widest = gap;
            }
        }
        line[widest.1 + 1..].to_vec()
    }

    /// `middle(button)`.
    pub fn middle(button: &Button) -> (i64, i64) {
        (button.x + button.w.div_euclid(2), button.y + button.h.div_euclid(2))
    }

    /// `envelopes(buttons)`: the address bar's envelope (as tall as the address bar's icons) and the toolbar's
    /// (as tall as its buttons).
    pub fn envelopes(buttons: &[Button]) -> (Option<Button>, Option<Button>) {
        let found: Vec<&Button> = buttons.iter().filter(|b| b.name.starts_with(NAME)).collect();
        (
            found.iter().find(|b| b.h < 30).map(|b| (*b).clone()),
            found.iter().find(|b| b.h >= 30).map(|b| (*b).clone()),
        )
    }

    fn py_bool(b: bool) -> &'static str {
        if b {
            "True"
        } else {
            "False"
        }
    }

    /// `drag_problems(step, want_first, buttons, menu_open)`: after a drag, `want_first` ("mail" or "adblock")
    /// is the left one of the two in the toolbar.
    pub fn drag_problems(step: &str, want_first: &str, buttons: &[Button], menu_open: bool) -> Vec<String> {
        let (_, envelope) = envelopes(buttons);
        let shield = shield_of(buttons);
        let (Some(envelope), Some(shield)) = (envelope.as_ref(), shield) else {
            return vec![format!(
                "drag: {step}: the toolbar has an envelope: {}, a shield: {}",
                py_bool(envelope.is_some()),
                py_bool(shield.is_some())
            )];
        };
        let mut out = Vec::new();
        let first = if envelope.x < shield.x { "mail" } else { "adblock" };
        if first != want_first {
            out.push(format!("drag: {step}: {first} is left, not {want_first}"));
        }
        if menu_open {
            out.push(format!(
                "drag: {step}: the press that moved the envelope opened its menu"
            ));
        }
        out
    }

    /// `place_problems(place, address, toolbar)`.
    pub fn place_problems(place: &str, address: Option<&Button>, toolbar: Option<&Button>) -> Vec<String> {
        let want = match place {
            "toolbar" => (false, true),
            "address" => (true, false),
            _ => (true, true),
        };
        if (address.is_some(), toolbar.is_some()) != want {
            return vec![format!(
                "place: {}, but there is an envelope in the address bar: {}, in the toolbar: {}",
                thoron_common::python::repr(place),
                py_bool(address.is_some()),
                py_bool(toolbar.is_some())
            )];
        }
        Vec::new()
    }

    /// `says_problems(step, name, want)`.
    pub fn says_problems(step: &str, name: &str, want: &str) -> Vec<String> {
        if name == want {
            return Vec::new();
        }
        vec![format!(
            "says: {step}: the envelope says {}, not {}",
            thoron_common::python::repr(name),
            thoron_common::python::repr(want)
        )]
    }

    /// The first 22 characters of each button's name.
    fn names(buttons: &[Button]) -> String {
        texts(
            &buttons
                .iter()
                .map(|b| b.name.chars().take(22).collect::<String>())
                .collect::<Vec<_>>(),
        )
    }

    /// `list.index(button)`: a ValueError when it is not there.
    fn index_of(buttons: &[Button], button: &Button) -> Result<usize> {
        buttons
            .iter()
            .position(|b| b == button)
            .ok_or_else(|| Error::Value(format!("{} is not in list", button_repr(button))))
    }

    /// `position_problems(setting, value, buttons)`: where the envelope is among the toolbar's buttons or the
    /// address bar's icons.
    pub fn position_problems(setting: &str, value: &str, buttons: &[Button]) -> Result<Vec<String>> {
        let (address, toolbar) = envelopes(buttons);
        let shown = thoron_common::python::repr(value);
        if setting == "toolbar-position" {
            let Some(toolbar) = toolbar else {
                return Ok(vec![format!(
                    "position: no envelope in the toolbar with {setting} {shown}"
                )]);
            };
            // the toolbar's buttons right of the address bar (the window's own buttons are on another line)
            let right: Vec<Button> = row(buttons, &toolbar)
                .into_iter()
                .filter(|b| b.h >= 30 && address.as_ref().is_none_or(|a| b.x > a.x))
                .collect();
            let names = names(&right);
            let at = index_of(&right, &toolbar)?;
            if value == "address" && at != 0 {
                return Ok(vec![format!(
                    "position: 'right after the address bar', but the envelope is button {} ({names})",
                    at + 1
                )]);
            }
            if value == "menu" && at as i64 != right.len() as i64 - 2 {
                return Ok(vec![format!(
                    "position: 'next to the menu', but the envelope is not right before it ({names})"
                )]);
            }
            if value == "extensions" && at as i64 == right.len() as i64 - 1 {
                return Ok(vec![format!(
                    "position: 'after the extensions', but the envelope is last ({names})"
                )]);
            }
            return Ok(Vec::new());
        }
        let Some(address) = address else {
            return Ok(vec![format!(
                "position: no envelope in the address bar with {setting} {shown}"
            )]);
        };
        // the address bar's icons at its end, with the envelope: its security chip (at the other end, past the
        // address) is not one of them
        let small: Vec<Button> = row(buttons, &address)
            .into_iter()
            .filter(|b| b.h < 30 && b.w <= 40)
            .collect();
        let icons = trailing_icons(&small, &address);
        let names = names(&icons);
        let at = index_of(&icons, &address)?;
        if value == "end" && at + 1 != icons.len() {
            return Ok(vec![format!(
                "position: 'at the far end', but the envelope is icon {} of {} ({names})",
                at + 1,
                icons.len()
            )]);
        }
        if value == "start" && at != 0 {
            return Ok(vec![format!(
                "position: 'before the other icons', but the envelope is icon {} ({names})",
                at + 1
            )]);
        }
        if value == "icons" && icons.len() > 1 && at + 1 == icons.len() {
            return Ok(vec![format!(
                "position: 'with the other icons', but the envelope is at the far end ({names})"
            )]);
        }
        Ok(Vec::new())
    }

    /// `trailing_icons(icons, envelope)`: the icons next to each other (at most 40 px apart) with the envelope
    /// among them, left to right.
    pub fn trailing_icons(icons: &[Button], envelope: &Button) -> Vec<Button> {
        let mut sorted = icons.to_vec();
        sorted.sort_by_key(|b| b.x);
        let mut groups: Vec<Vec<Button>> = vec![Vec::new()];
        for icon in sorted {
            let group = groups.last_mut().expect("a group");
            if let Some(last) = group.last() {
                if icon.x - (last.x + last.w) > 40 {
                    groups.push(Vec::new());
                }
            }
            groups.last_mut().expect("a group").push(icon);
        }
        groups
            .into_iter()
            .find(|g| g.contains(envelope))
            .unwrap_or_else(|| vec![envelope.clone()])
    }

    #[link(name = "user32")]
    extern "system" {
        fn GetKeyboardState(keys: *mut u8) -> i32;
        fn SetKeyboardState(keys: *const u8) -> i32;
        fn AttachThreadInput(attach: u32, to: u32, on: i32) -> i32;
        fn GetWindowThreadProcessId(hwnd: Hwnd, pid: *mut u32) -> u32;
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn GetCurrentThreadId() -> u32;
    }

    /// Whether this thread says the left button is down (VK_LBUTTON in its keyboard state).
    fn held(down: bool) {
        let mut keys = [0u8; 256];
        // SAFETY: the buffer is the 256 bytes both calls read and write.
        unsafe {
            GetKeyboardState(keys.as_mut_ptr());
            keys[0x01] = if down { 0x80 } else { 0 };
            SetKeyboardState(keys.as_ptr());
        }
    }

    fn post(hwnd: Hwnd, message: u32, keys: usize, x: i64, y: i64) {
        win::post_mouse(hwnd, message, keys, x as i32, y as i32);
        py::sleep(0.05);
    }

    /// `_drag(hwnd, start, end)`: what a drag sends to the window, between two points on the screen; the real
    /// mouse is not moved. The browser only follows a drag while it sees the left button held, which it asks
    /// Windows about: for the time of the drag this thread shares its input state with the window's thread and
    /// says the button is down there (no other program sees that).
    pub fn drag(hwnd: Hwnd, start: (i64, i64), end: (i64, i64)) {
        // SAFETY: plain calls with thread ids and a window handle; a window that is gone gives 0.
        let (me, theirs) = unsafe {
            (
                GetCurrentThreadId(),
                GetWindowThreadProcessId(hwnd, std::ptr::null_mut()),
            )
        };
        // SAFETY: as above; the threads are detached again below.
        let attached = unsafe { AttachThreadInput(me, theirs, 1) } != 0;
        post(hwnd, win::WM_MOUSEMOVE, 0, start.0, start.1);
        held(true);
        post(hwnd, win::WM_LBUTTONDOWN, win::MK_LBUTTON, start.0, start.1);
        let steps = 12;
        for n in 1..=steps {
            post(
                hwnd,
                win::WM_MOUSEMOVE,
                win::MK_LBUTTON,
                start.0 + ((end.0 - start.0) * n).div_euclid(steps),
                start.1 + ((end.1 - start.1) * n).div_euclid(steps),
            );
        }
        py::sleep(0.3);
        held(false);
        post(hwnd, win::WM_LBUTTONUP, 0, end.0, end.1);
        py::sleep(0.6);
        held(false);
        if attached {
            // SAFETY: the same two threads, detached.
            unsafe { AttachThreadInput(me, theirs, 0) };
        }
    }

    /// The command line the check starts the browser with: a real window, off the screen.
    pub fn launch_command(browser: &Path, profile: &Path, gmail_port: u16) -> Vec<String> {
        vec![
            browser.display().to_string(),
            format!("--user-data-dir={}", profile.display()),
            "--no-first-run".into(),
            "--no-default-browser-check".into(),
            "--disable-default-apps".into(),
            "--disable-background-networking".into(),
            "--disable-component-update".into(),
            "--enable-features=ThoronMailNotifier,ThoronNativeAdblock".into(),
            "--host-resolver-rules=MAP * ~NOTFOUND, EXCLUDE 127.0.0.1".into(),
            format!("--thoron-mail-feeds-for-testing=http://127.0.0.1:{gmail_port}/"),
            // off the screen: the check needs a real window, not the person's attention
            "--window-position=-4000,-4000".into(),
            "--window-size=1000,700".into(),
            "--remote-debugging-address=127.0.0.1".into(),
            "--remote-debugging-port=0".into(),
            "about:blank".into(),
        ]
    }

    struct Menu<'a> {
        ws: WebSocket,
        pid: u32,
        out: &'a mut dyn Write,
        problems: Vec<String>,
    }

    impl Menu<'_> {
        fn send(&mut self, name: &str, args: &[Value]) -> Result<()> {
            self.ws
                .call("Runtime.evaluate", json!({"expression": send_expression(name, args)}))?;
            py::sleep(SETTLE_S);
            Ok(())
        }

        fn state(&mut self) -> Result<Value> {
            let reply = self.ws.call(
                "Runtime.evaluate",
                json!({"expression": GET_STATE, "awaitPromise": true, "returnByValue": true}),
            )?;
            loads_or(&reply_value(&reply)?, "{}")
        }

        fn report(&mut self, name: &str, found: Vec<String>, detail: &str) {
            let verdict = if found.is_empty() { "PASS" } else { "FAIL" };
            let _ = writeln!(self.out, "{verdict}  {name}: {detail}");
            self.problems.extend(found);
        }

        fn name(&self) -> Result<String> {
            Ok(envelopes(&toolbar_buttons(self.pid)?)
                .1
                .map(|b| b.name)
                .unwrap_or_default())
        }

        fn choice(&mut self, key: &str) -> Result<Value> {
            // `state().get("choices", {}).get(key)`: Python's get, with its AttributeError
            let state = self.state()?;
            let choices = attr_get(&state, "choices")?.cloned().unwrap_or_else(|| json!({}));
            Ok(attr_get(&choices, key)?.cloned().unwrap_or(Value::Null))
        }
    }

    fn choice(k: &str, v: &str) -> [Value; 2] {
        [json!(k), json!(v)]
    }

    fn steps(m: &mut Menu, gmail: &Gmail, old: &[String]) -> Result<()> {
        let pid = m.pid;
        for place in PLACES {
            m.send("setChoice", &choice("place", place))?;
            let (address, toolbar) = envelopes(&toolbar_buttons(pid)?);
            let detail = format!(
                "{place}: address bar {}, toolbar {}",
                py_bool(address.is_some()),
                py_bool(toolbar.is_some())
            );
            m.report(
                "place",
                place_problems(place, address.as_ref(), toolbar.as_ref()),
                &detail,
            );
        }

        m.send("checkNow", &[])?;
        py::sleep(LOOK_S);
        let found = says_problems("first look", &m.name()?, &format!("{NAME}: 3 unread"));
        let detail = m.name()?;
        m.report("says", found, &detail);
        let mut newer = vec![entry(3, "New one", "", &now_utc())];
        newer.extend(old.iter().cloned());
        gmail
            .state()
            .answers
            .insert(0, (200, feed("alice@example.com", 4, &newer)));
        py::sleep(2.5); // the new message came after the first look
        m.send("checkNow", &[])?;
        py::sleep(LOOK_S);
        let found = says_problems("a new message", &m.name()?, &format!("{NAME}: 1 new, 4 unread"));
        let detail = m.name()?;
        m.report("says", found, &detail);
        m.send("openInbox", &[json!(0)])?;
        let found = says_problems("the inbox opened", &m.name()?, &format!("{NAME}: 4 unread"));
        let detail = m.name()?;
        m.report("says", found, &detail);

        m.send("setChoice", &choice("place", "both"))?;
        for (setting, value) in POSITIONS {
            m.send("setChoice", &choice(setting, value))?;
            let buttons = toolbar_buttons(pid)?;
            let found = position_problems(setting, value, &buttons)?;
            m.report("position", found, &format!("{setting} {value}"));
        }
        m.send("setChoice", &choice("place", "toolbar"))?;
        if !py::eq(&m.choice("place")?, &json!("toolbar")) {
            m.problems
                .push("position: the envelope's place was not put back".into());
        }

        // P5.78: moved with the mouse. Both after the extensions, the envelope left of the shield.
        let mut window: Option<(Hwnd, i32)> = None;
        for hwnd in windows(pid) {
            let width = win::window_rect(hwnd).width();
            if window.is_none_or(|(_, w)| width > w) {
                window = Some((hwnd, width));
            }
        }
        let Some((window, _)) = window else {
            return Err(Error::Value("max() iterable argument is empty".into()));
        };
        let buttons = toolbar_buttons(pid)?;
        m.report(
            "drag",
            drag_problems("as it comes", "mail", &buttons, false),
            "the envelope is left of the shield",
        );
        for (step, want) in [("past the shield", "adblock"), ("back", "mail")] {
            let buttons = toolbar_buttons(pid)?;
            let (_, envelope) = envelopes(&buttons);
            let (Some(envelope), Some(shield)) = (envelope, shield_of(&buttons).cloned()) else {
                m.report(
                    "drag",
                    vec![format!("drag: {step}: no envelope or no shield in the toolbar")],
                    step,
                );
                break;
            };
            // past the shield's middle, to its far side
            let far = if want == "adblock" {
                shield.x + shield.w - 4
            } else {
                shield.x + 4
            };
            drag(window, middle(&envelope), (far, middle(&shield).1));
            let buttons = toolbar_buttons(pid)?;
            let found = drag_problems(step, want, &buttons, menu_window(pid));
            m.report("drag", found, &format!("{step}: {want} is left"));
        }
        // from next to the menu to the address bar's end: it leaves the menu and is the first button there
        m.send("setChoice", &choice("toolbar-position", "menu"))?;
        let buttons = toolbar_buttons(pid)?;
        let (_, envelope) = envelopes(&buttons);
        let line = envelope.as_ref().map(|e| right_of_bar(&buttons, e)).unwrap_or_default();
        match (envelope, line.first()) {
            (Some(envelope), Some(first)) => {
                drag(window, middle(&envelope), (first.x + 6, middle(&envelope).1));
                let place = m.choice("toolbar-position")?;
                let buttons = toolbar_buttons(pid)?;
                let (_, envelope) = envelopes(&buttons);
                let line = envelope.as_ref().map(|e| right_of_bar(&buttons, e)).unwrap_or_default();
                let first = !line.is_empty() && envelope.as_ref() == line.first();
                let found = if !py::eq(&place, &json!("menu")) && first {
                    Vec::new()
                } else {
                    vec![format!(
                        "drag: moved from the menu to the address bar's end, its place is {} and it is {}",
                        py::repr(&place),
                        if first {
                            "the first button there"
                        } else {
                            "not the first button there"
                        }
                    )]
                };
                let detail = format!("from the menu to the address bar's end: {}", py::str(&place));
                m.report("drag", found, &detail);
            }
            _ => m.report(
                "drag",
                vec!["drag: no envelope next to the menu".into()],
                "from the menu",
            ),
        }
        m.send("setChoice", &choice("toolbar-position", "extensions"))?;
        Ok(())
    }

    /// `run(browser, work)`: every step; the problems found.
    pub fn run(browser: &Path, work: &Path, out: &mut dyn Write) -> Result<Vec<String>> {
        let profile = files::mkdtemp("mail-place-", work)?;
        let mut gmail = Gmail::start()?;
        let old = vec![entry(1, "Hello", "", ""), entry(2, "Lunch", "", "")];
        gmail
            .state()
            .answers
            .insert(0, (200, feed("alice@example.com", 3, &old)));
        let mut proc = bench::spawn(&launch_command(browser, &profile, gmail.port), false)?;
        let pid = proc.pid();
        let mut port = None;
        let mut problems = Vec::new();
        let mut socket: Option<WebSocket> = None;
        let result = (|| -> Result<()> {
            let devtools = devtools_port(&profile)?;
            port = Some(devtools);
            let target = open(devtools, MENU_URL)?;
            let ws = WebSocket::new(&py::str(at(&target, "webSocketDebuggerUrl")?))?;
            py::sleep(3.0);
            let mut menu = Menu {
                ws,
                pid,
                out: &mut *out,
                problems: Vec::new(),
            };
            let done = steps(&mut menu, &gmail, &old);
            problems.append(&mut menu.problems);
            socket = Some(menu.ws);
            done
        })();
        let failed = match result {
            Ok(()) => None,
            Err(e)
                if caught(
                    &e,
                    &[
                        "OSError",
                        "RuntimeError",
                        "ValueError",
                        "KeyError",
                        "TypeError",
                        "IndexError",
                    ],
                ) =>
            {
                problems.push(format!("the run failed: {e}"));
                None
            }
            Err(e) => Some(e),
        };
        if let Some(ws) = socket {
            ws.close();
        }
        match port {
            Some(port) => close_browser(port, &mut proc)?,
            None => bench::stop(&mut proc, &profile),
        }
        files::rmtree(&profile);
        gmail.shutdown();
        match failed {
            Some(e) => Err(e),
            None => Ok(problems),
        }
    }
}
