// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The About page's way back pressed through DevTools, against a stand-in browser on 127.0.0.1 whose page does what
//! the About page does. No browser is started.

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use thoron_common::pyjson::{json, Value};

use super::Temp;
use crate::py;
use crate::way_back_page::{
    as_wanted, copy_problems, drive, drive_installed, installed_as_wanted, installed_problems, js_way_back, problems,
    Act, Expected, Left, Waits,
};

const NEW: &str = "161.0.8300.4501";
const OLD: &str = "160.0.8195.4505";

/// What the stand-in is told to do, and where it is.
#[derive(Default)]
struct Browser {
    /// The update crossed a major version; no snapshot from before it; one that does not verify.
    major: bool,
    no_copy: bool,
    damaged: bool,
    /// The browser never starts again; it starts as the version it was.
    ends: bool,
    stays_new: bool,
    /// An installed copy: its words, and its browser closes for ThoronSetup.
    installed: bool,
    closed: bool,
    /// How often the page still says that it looks for an update.
    looks: usize,
    // where it is
    starts: usize,
    old: bool,
    dialog: &'static str,
    asks: bool,
    asked: bool,
    tabs: Vec<String>,
    pressed: Vec<&'static str>,
}

impl Browser {
    fn offer(&self) -> Value {
        if self.old {
            return json!({"about": "Version 1.2.3", "label": "", "help": "", "no_copy": "", "failed": "", "title": "", "body": "", "confirm": ""});
        }
        let mut body = format!(
            "Thoron closes and starts again as Thoron {OLD}. Thoron {NEW} is skipped until a newer release comes out. "
        );
        if self.major && !self.no_copy {
            body += &format!(
                "Your bookmarks, settings, saved passwords, history, cookies, autofill data, address bar suggestions, \
                 most visited sites and open tabs are put back as they were before the update to Thoron {NEW}, on \
                 2026-12-20, and what changed in them since then is lost. The rest of your profile stays as it is now; \
                 an extension added or updated since may have to be installed again, and site icons may be lost. "
            );
        }
        body += &format!("Thoron {OLD} lacks the fixes of Thoron {NEW}.");
        let mut help = format!(
            "The version this copy ran before Thoron {NEW}. It is still in this copy's folder, so nothing is downloaded."
        );
        if self.installed {
            help = format!("The version this computer ran before Thoron {NEW}, downloaded again from its release");
            body = format!(
                "Thoron closes, downloads Thoron {OLD} again, installs it in place of Thoron {NEW} and starts again. \
                 The version left is skipped until a newer release comes out. Thoron {OLD} lacks the fixes of Thoron \
                 {NEW}."
            );
        }
        let (title, body, confirm) = match self.dialog {
            "confirm" => (format!("Go back to Thoron {OLD}?"), body, "Go back"),
            "no-snapshot" => (
                "Go back without a snapshot?".into(),
                format!(
                    "No snapshot of your profile from before Thoron {NEW} can be verified, so the profile cannot be \
                     put back. If you go back anyway, Thoron {OLD} keeps your profile, but empties what the newer \
                     version moved ahead in some of its databases (autofill data, site icons, top sites), and may not \
                     show history, passwords or cookies it cannot read."
                ),
                "Go back anyway",
            ),
            _ => (String::new(), String::new(), ""),
        };
        let no_copy = if self.no_copy {
            format!(
                "There is no copy of your profile from before the update to Thoron {NEW}, so it cannot be put back if \
                 you go back."
            )
        } else {
            String::new()
        };
        json!({
            "about": "Version 1.2.3",
            "label": format!("Go back to Thoron {OLD}"),
            "help": help,
            "no_copy": no_copy, "failed": "", "title": title, "body": body, "confirm": confirm
        })
    }

    fn restart(&mut self, back: bool) {
        self.old = back && !self.stays_new;
        self.starts += 1;
    }

    /// A script of the page, by what is in it.
    fn run(&mut self, script: &str) -> Value {
        if script.contains("updateStatusMessage") {
            let line = if self.looks > 0 {
                "Checking for updates"
            } else {
                "Thoron is up to date"
            };
            self.looks = self.looks.saturating_sub(1);
            return json!(py::dumps(&json!({"found": true, "shown": true, "text": line})));
        }
        if script.contains("JSON.stringify") {
            return json!(py::dumps(&self.offer()));
        }
        if script.contains("onbeforeunload") {
            self.asks = !script.contains("= null");
            return json!(1);
        }
        if script.contains("chrome.send('restart')") {
            self.restart(false);
            return json!(1);
        }
        let shown = !self.dialog.is_empty();
        let (button, there) = if script.contains("'thoronWayBackButton'") {
            ("button", !self.old && !shown)
        } else if script.contains(".cancel-button") {
            ("cancel", shown)
        } else {
            ("confirm", shown)
        };
        if !there {
            return json!("hidden");
        }
        self.pressed.push(button);
        let second = self.major && (self.no_copy || self.damaged) && self.dialog == "confirm";
        self.dialog = match button {
            "button" => "confirm",
            "confirm" if second => "no-snapshot",
            _ => "",
        };
        if button == "confirm" && !second {
            if self.installed {
                self.closed = !self.ends;
            } else if self.asks {
                self.asked = true;
            } else if !self.ends {
                self.restart(true);
            }
        }
        json!("pressed")
    }
}

fn frame(value: &Value) -> Vec<u8> {
    let payload = py::dumps(value).into_bytes();
    let mut out = vec![0x81, 126];
    out.extend_from_slice(&(payload.len() as u16).to_be_bytes());
    if payload.len() < 126 {
        out = vec![0x81, payload.len() as u8];
    }
    out.extend(payload);
    out
}

/// The next message of the client, or None: it is gone. An event for the page is sent while none comes.
fn message(stream: &mut TcpStream, browser: &Mutex<Browser>, mut page: Option<&mut bool>) -> Option<Value> {
    let mut head = [0u8; 2];
    loop {
        match stream.read(&mut head[..1]) {
            Ok(0) => return None,
            Ok(_) => break,
            Err(_) => {
                if let Some(told) = page.as_deref_mut() {
                    if browser.lock().unwrap().asked && !*told {
                        *told = true;
                        let event =
                            json!({"method": "Page.javascriptDialogOpening", "params": {"type": "beforeunload"}});
                        stream.write_all(&frame(&event)).ok()?;
                    }
                }
            }
        }
    }
    stream.set_read_timeout(None).ok()?;
    stream.read_exact(&mut head[1..]).ok()?;
    let mut n = (head[1] & 0x7f) as usize;
    if n == 126 {
        let mut b = [0u8; 2];
        stream.read_exact(&mut b).ok()?;
        n = u16::from_be_bytes(b) as usize;
    }
    let mut mask = [0u8; 4];
    stream.read_exact(&mut mask).ok()?;
    let mut payload = vec![0u8; n];
    stream.read_exact(&mut payload).ok()?;
    stream.set_read_timeout(Some(Duration::from_millis(20))).ok()?;
    for (i, b) in payload.iter_mut().enumerate() {
        *b ^= mask[i % 4];
    }
    py::loads_bytes(&payload).ok()
}

fn serve(mut stream: TcpStream, port: u16, browser: &Mutex<Browser>) -> Option<()> {
    let mut request = Vec::new();
    while !request.ends_with(b"\r\n\r\n") {
        let mut b = [0u8; 1];
        if stream.read(&mut b).ok()? == 0 {
            return None;
        }
        request.push(b[0]);
    }
    let request = String::from_utf8_lossy(&request).into_owned();
    let path = request.split(' ').nth(1)?.to_string();
    if !path.starts_with("/devtools/") {
        let mut b = browser.lock().unwrap();
        if b.closed {
            return None;
        }
        let answer = if path == "/json/version" {
            let version = if b.old { OLD } else { NEW };
            json!({"Browser": format!("Chrome/{version}"),
                   "webSocketDebuggerUrl": format!("ws://127.0.0.1:{port}/devtools/browser/{}", b.starts)})
        } else if path == "/json/list" {
            let mut all: Vec<Value> = b.tabs.iter().map(|url| json!({"type": "page", "url": url})).collect();
            all.push(json!({"type": "service_worker", "url": "https://example.com/worker"}));
            json!(all)
        } else {
            let url = path.strip_prefix("/json/new?")?.to_string();
            b.tabs.push(url);
            json!({"type": "page", "webSocketDebuggerUrl": format!("ws://127.0.0.1:{port}/devtools/page/{}", b.tabs.len())})
        };
        drop(b);
        let body = py::dumps(&answer);
        let head = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            body.len()
        );
        return stream.write_all((head + &body).as_bytes()).ok();
    }
    stream
        .write_all(b"HTTP/1.1 101 Switching Protocols\r\nUpgrade: WebSocket\r\nConnection: Upgrade\r\n\r\n")
        .ok()?;
    stream.set_read_timeout(Some(Duration::from_millis(20))).ok()?;
    let mut events = None;
    let mut told = false;
    while let Some(msg) = message(&mut stream, browser, events.is_some().then_some(&mut told)) {
        let method = msg["method"].as_str().unwrap_or_default().to_string();
        let result = match method.as_str() {
            "Page.enable" => {
                events = Some(());
                json!({})
            }
            // the base64 of "a picture"
            "Page.captureScreenshot" => json!({"data": "YSBwaWN0dXJl"}),
            "Page.handleJavaScriptDialog" => {
                assert_eq!(msg["params"], json!({"accept": false}));
                browser.lock().unwrap().asked = false;
                json!({})
            }
            _ => {
                let script = msg["params"]["expression"].as_str().unwrap_or_default().to_string();
                json!({"result": {"value": browser.lock().unwrap().run(&script)}})
            }
        };
        stream
            .write_all(&frame(&json!({"id": msg["id"], "result": result})))
            .ok()?;
    }
    Some(())
}

/// [`drive`] with the stand-in ([`drive_installed`] for an installed copy): what it wrote, and the stand-in as it
/// was at the end.
fn run(act: Act, browser: Browser) -> (Value, Browser) {
    let installed = browser.installed;
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let browser = Arc::new(Mutex::new(browser));
    let served = browser.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let browser = served.clone();
            std::thread::spawn(move || serve(stream, port, &browser));
        }
    });
    let work = Temp::new("way-back");
    let file = work.path().join("seen.json");
    let waits = Waits { row: 1.0, settle: 0.1 };
    if installed {
        drive_installed(port, &waits, &file).unwrap();
    } else {
        drive(port, act, &waits, &file).unwrap();
    }
    let seen = py::loads(&std::fs::read_to_string(&file).unwrap()).unwrap();
    let picture = |name: &str| std::fs::read(work.path().join(format!("seen-{name}.png"))).ok();
    let pictures = ["page", "warning", "second-warning"].map(|name| picture(name).as_deref() == Some(b"a picture"));
    let warned = seen.get("warning").is_some();
    assert_eq!(pictures, [true, warned, warned && act == Act::GoBackAnyway]);
    let browser = std::mem::take(&mut *browser.lock().unwrap());
    (seen, browser)
}

fn expected(act: Act, major: bool, no_copy: bool) -> Expected<'static> {
    Expected {
        act,
        new: NEW,
        old: OLD,
        major,
        no_copy,
    }
}

#[test]
fn a_cancelled_warning_goes_nowhere_and_a_confirmed_one_goes_back() {
    for major in [false, true] {
        let (seen, browser) = run(
            Act::GoBack,
            Browser {
                major,
                ..Browser::default()
            },
        );
        assert_eq!(
            problems(&seen, &expected(Act::GoBack, major, false)),
            Vec::<String>::new()
        );
        assert_eq!(browser.pressed, ["button", "cancel", "button", "confirm"]);
        assert_eq!(browser.starts, 1);
        // the words of the other kind of update are wrong
        assert_eq!(problems(&seen, &expected(Act::GoBack, !major, false)).len(), 1);
    }
}

#[test]
fn without_a_snapshot_the_second_warning_is_confirmed_too() {
    for (no_copy, damaged) in [(true, false), (false, true)] {
        let (seen, browser) = run(
            Act::GoBackAnyway,
            Browser {
                major: true,
                no_copy,
                damaged,
                ..Browser::default()
            },
        );
        assert_eq!(
            problems(&seen, &expected(Act::GoBackAnyway, true, no_copy)),
            Vec::<String>::new()
        );
        assert_eq!(browser.pressed, ["button", "cancel", "button", "confirm", "confirm"]);
    }
}

#[test]
fn a_way_back_called_off_leaves_the_offer_and_the_next_restart_goes_nowhere() {
    let (seen, browser) = run(Act::CalledOff, Browser::default());
    assert_eq!(
        problems(&seen, &expected(Act::CalledOff, false, false)),
        Vec::<String>::new()
    );
    assert_eq!(browser.starts, 1);
    assert!(!browser.old);
}

#[test]
fn an_installed_copy_s_way_back_ends_with_its_browser_gone() {
    let copy = |ends: bool| Browser {
        installed: true,
        ends,
        ..Browser::default()
    };
    let (seen, browser) = run(Act::GoBack, copy(false));
    assert_eq!(installed_problems(&seen, NEW, OLD), Vec::<String>::new(), "{seen:?}");
    assert_eq!(browser.pressed, ["button", "cancel", "button", "confirm"]);
    assert_eq!(seen.get("page_stayed"), None);
    // the look for an update that the page starts is waited for before the way back is confirmed
    let looking = Browser {
        looks: 2,
        ..copy(false)
    };
    let (seen, browser) = run(Act::GoBack, looking);
    assert_eq!((browser.looks, browser.closed), (0, true));
    assert_eq!(seen.get("update_line"), Some(&json!("Thoron is up to date")));
    // the browser stays: Setup would wait for it, and the page says why
    let (seen, _) = run(Act::GoBack, copy(true));
    let said = installed_problems(&seen, NEW, OLD);
    assert_eq!(said, ["the browser did not close after the way back was confirmed"]);
    assert!(seen.get("page_stayed").is_some());
    // the words of a copy that keeps its version before are not an installed copy's
    let (kept, _) = run(Act::GoBack, Browser::default());
    assert!(installed_problems(&kept, NEW, OLD).len() >= 4);
    assert_eq!(
        installed_problems(&installed_as_wanted(NEW, OLD), NEW, OLD),
        Vec::<String>::new()
    );
}

#[test]
fn what_went_wrong_is_said() {
    let (seen, _) = run(
        Act::GoBack,
        Browser {
            stays_new: true,
            ..Browser::default()
        },
    );
    let said = problems(&seen, &expected(Act::GoBack, false, false));
    assert_eq!(said.len(), 2, "{said:?}");
    assert!(
        said[0].starts_with("page_after: label is \"Go back to Thoron"),
        "{said:?}"
    );
    assert_eq!(
        said[1],
        format!("after: the browser tells version {NEW:?}, not {OLD:?}")
    );

    // no row at all: nothing can be pressed, and every step after it is missing
    let (seen, browser) = run(
        Act::GoBack,
        Browser {
            old: true,
            ..Browser::default()
        },
    );
    assert!(browser.pressed.is_empty());
    let said = problems(&seen, &expected(Act::GoBack, false, false));
    assert!(
        said[0].starts_with("the page's run stopped: RuntimeError: nothing to press"),
        "{said:?}"
    );
    assert!(
        said.contains(&format!("version: the browser tells version {OLD:?}, not {NEW:?}")),
        "{said:?}"
    );
}

#[test]
fn each_part_of_what_was_seen_is_judged() {
    let (seen, _) = run(Act::CalledOff, Browser::default());
    let change = |step: &str, key: Option<&str>, value: Value| {
        let mut seen = seen.clone();
        match key {
            Some(key) => {
                let mut part = seen[step].clone();
                part.set(key, value);
                seen.set(step, part);
            }
            None => {
                seen.set(step, value);
            }
        }
        problems(&seen, &expected(Act::CalledOff, false, false))
    };
    for (step, key, value) in [
        ("page", Some("help"), json!("")),
        ("page", Some("no_copy"), json!("There is no copy")),
        ("cancelled", Some("title"), json!("Go back?")),
        ("warning", Some("title"), json!("")),
        ("warning", Some("body"), json!("Thoron closes.")),
        ("warning", Some("confirm"), json!("OK")),
        (
            "page_stayed",
            Some("failed"),
            json!("Thoron could not start going back."),
        ),
        ("page_after", Some("help"), json!("Going back did not work.")),
        ("version", None, json!(OLD)),
        ("after", None, json!(OLD)),
        ("stayed", None, json!(false)),
        ("tabs", None, json!(["chrome://settings/help"])),
        ("tabs", None, json!(["chrome://version/"])),
        ("error", None, json!("no page asked")),
    ] {
        let said = change(step, key, value);
        assert_eq!(said.len(), 1, "{step} {key:?}: {said:?}");
    }
}

#[test]
fn the_page_s_script_reads_through_the_shadow_roots() {
    let script = js_way_back();
    for part in [
        "el.shadowRoot",
        "thoronWayBackLabel",
        "thoronWayBackNoCopy",
        "thoronWayBackConfirm",
    ] {
        assert!(script.contains(part), "{part}");
    }
}

/// A copy as a run that went well leaves it.
fn left(want: &Expected) -> Left {
    let put_back = want.major && want.act == Act::GoBack;
    let stays = want.act == Act::CalledOff;
    let mut log = format!("20261222T100000Z start_good running={NEW} crashed=0\n");
    if !stays {
        let reason = if put_back { "put_back" } else { "keep" };
        log += &format!("20261222T100001Z went_back_as_asked running={NEW} crashed=0 back={OLD} reason={reason}\n");
    }
    if put_back {
        log += &format!("20261222T100002Z local_state_put_back running={NEW} crashed=0\n");
    }
    let (first, second) = if stays { (NEW, OLD) } else { (OLD, NEW) };
    let of = if put_back { "before" } else { "after" };
    Left {
        current: vec![first.into(), second.into()],
        running: vec![first.into()],
        passed_over: Some(if stays { "" } else { NEW }.into()),
        log: Some(log),
        bookmarks: Some(format!(r#"{{"url": "https://example.com/{of}"}}"#)),
        local_state: Some(
            if put_back {
                "{}"
            } else {
                r#"{"thoron_check_after_update": true}"#
            }
            .into(),
        ),
    }
}

/// One thing wrong in what is left of the copy is one sentence.
#[test]
fn each_part_of_what_is_left_is_judged() {
    let kept = expected(Act::GoBack, false, false);
    let restored = expected(Act::GoBack, true, false);
    let anyway = expected(Act::GoBackAnyway, true, true);
    let stayed = expected(Act::CalledOff, true, false);
    for want in [&kept, &restored, &anyway, &stayed] {
        assert_eq!(problems(&as_wanted(want), want), Vec::<String>::new());
        assert_eq!(copy_problems(&left(want), want), Vec::<String>::new(), "{:?}", want.act);
    }
    let asked = |reason: &str| format!("went_back_as_asked running={NEW} crashed=0 back={OLD} reason={reason}");
    let (keep, put_back) = (asked("keep"), asked("put_back"));
    let state = format!("local_state_put_back running={NEW} crashed=0");
    let log = |events: &[&str]| {
        Some(
            events
                .iter()
                .map(|e| format!("20261222T100000Z {e}\n"))
                .collect::<String>(),
        )
    };
    let list = |versions: &[&str]| versions.iter().map(|v| v.to_string()).collect::<Vec<_>>();
    type Change<'a> = &'a dyn Fn(&mut Left);
    let cases: &[(&Expected, Change, String)] = &[
        (
            &kept,
            &|l| l.current = list(&[NEW, OLD]),
            format!("current names [{NEW:?}, {OLD:?}], not {OLD} first"),
        ),
        (
            &anyway,
            &|l| l.current.clear(),
            format!("current names [], not {OLD} first"),
        ),
        (
            &stayed,
            &|l| l.current = list(&[OLD]),
            format!("current names [{OLD:?}], not {NEW} first"),
        ),
        (
            &kept,
            &|l| l.running = list(&[NEW, OLD]),
            format!("[{NEW:?}, {OLD:?}] runs, not {OLD} alone"),
        ),
        (&restored, &|l| l.running.clear(), format!("[] runs, not {OLD} alone")),
        (
            &stayed,
            &|l| l.running = list(&[OLD]),
            format!("[{OLD:?}] runs, not {NEW} alone"),
        ),
        (
            &kept,
            &|l| l.passed_over = Some("".into()),
            format!("passed-over is Some(\"\"), not {NEW:?}"),
        ),
        (
            &kept,
            &|l| l.passed_over = None,
            format!("passed-over is None, not {NEW:?}"),
        ),
        (
            &stayed,
            &|l| l.passed_over = Some(NEW.into()),
            format!("passed-over is Some({NEW:?}), not \"\""),
        ),
        (&stayed, &|l| l.log = None, "update.log could not be read".into()),
        (
            &kept,
            &|l| l.log = log(&[]),
            format!("update.log has [], not [{keep:?}]"),
        ),
        (
            &kept,
            &|l| l.log = log(&[&keep, &keep]),
            format!("update.log has [{keep:?}, {keep:?}], not [{keep:?}]"),
        ),
        (
            &anyway,
            &|l| l.log = log(&[&put_back]),
            format!("update.log has [{put_back:?}], not [{keep:?}]"),
        ),
        (
            &restored,
            &|l| l.log = log(&[&put_back]),
            format!("update.log has [], not [{state:?}]"),
        ),
        (
            &kept,
            &|l| l.log = log(&[&keep, &state]),
            format!("update.log has [{state:?}], not []"),
        ),
        (
            &stayed,
            &|l| l.log = log(&[&keep]),
            format!("update.log has [{keep:?}], not []"),
        ),
        (
            &stayed,
            &|l| l.log = log(&["go_back_failed a"]),
            "update.log has [\"go_back_failed a\"], not []".into(),
        ),
        (
            &stayed,
            &|l| l.log = log(&["start_crashed a"]),
            "update.log has [\"start_crashed a\"], not []".into(),
        ),
        (
            &stayed,
            &|l| l.log = log(&["start_fell_back a"]),
            "update.log has [\"start_fell_back a\"], not []".into(),
        ),
        (
            &stayed,
            &|l| l.log = log(&["start_asked a"]),
            "update.log has [\"start_asked a\"], not []".into(),
        ),
        (&kept, &|l| l.bookmarks = None, "Bookmarks could not be read".into()),
        (
            &kept,
            &|l| l.bookmarks = Some("".into()),
            "Bookmarks does not hold https://example.com/after".into(),
        ),
        (
            &restored,
            &|l| l.bookmarks = Some("".into()),
            "Bookmarks does not hold https://example.com/before".into(),
        ),
        (
            &restored,
            &|l| l.bookmarks = Some("https://example.com/before https://example.com/after".into()),
            "Bookmarks holds https://example.com/after".into(),
        ),
        (&kept, &|l| l.local_state = None, "Local State could not be read".into()),
        (
            &kept,
            &|l| l.local_state = Some("{}".into()),
            "Local State does not hold thoron_check_after_update".into(),
        ),
        (
            &restored,
            &|l| l.local_state = Some("thoron_check_after_update".into()),
            "Local State holds thoron_check_after_update".into(),
        ),
    ];
    for (want, change, said) in cases {
        let mut left = left(want);
        change(&mut left);
        assert_eq!(copy_problems(&left, want), std::slice::from_ref(said));
    }
}

#[test]
fn an_older_page_that_did_not_come_up_is_no_page_that_offers_nothing() {
    let want = Expected {
        act: Act::GoBack,
        new: NEW,
        old: OLD,
        major: true,
        no_copy: false,
    };
    let mut seen = as_wanted(&want);
    assert_eq!(problems(&seen, &want), Vec::<String>::new());
    seen["page_after"]["about"] = json!("");
    assert_eq!(problems(&seen, &want), ["page_after: the About page shows no version"]);
}
