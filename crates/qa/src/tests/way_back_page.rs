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
use crate::way_back_page::{drive, js_way_back, problems, Act, Expected, Waits};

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
            return json!({"label": "", "help": "", "no_copy": "", "failed": "", "title": "", "body": "", "confirm": ""});
        }
        let mut body = format!(
            "Thoron closes and starts again as Thoron {OLD}. Thoron {NEW} is skipped until a newer release comes out. "
        );
        if self.major && !self.no_copy {
            body += &format!(
                "Your bookmarks, settings, saved passwords, history, cookies, autofill data, address bar suggestions, \
                 most visited sites and open tabs are put back as they were before the update to Thoron {NEW}, and \
                 what changed in them since then is lost. The rest of your profile stays as it is now, and site icons \
                 may be lost. "
            );
        }
        body += &format!("Thoron {OLD} lacks the fixes of Thoron {NEW}.");
        let (title, body, confirm) = match self.dialog {
            "confirm" => (format!("Go back to Thoron {OLD}?"), body, "Go back"),
            "no-snapshot" => (
                "Go back without a snapshot?".into(),
                format!(
                    "No snapshot of your profile from before Thoron {NEW} can be verified, so the profile cannot be \
                     put back. If you go back anyway, Thoron {OLD} keeps your profile as it is, but erases what the \
                     newer version moved ahead in some of its databases: autofill data, site icons and top sites. \
                     Everything else is kept."
                ),
                "Go back anyway",
            ),
            _ => (String::new(), String::new(), ""),
        };
        let no_copy = if self.no_copy {
            format!(
                "There is no copy of your profile from before the update to Thoron {NEW}, so your profile stays as it \
                 is if you go back."
            )
        } else {
            String::new()
        };
        json!({
            "label": format!("Go back to Thoron {OLD}"),
            "help": format!("The version this copy ran before Thoron {NEW}. It is still in this copy's folder, so nothing is downloaded."),
            "no_copy": no_copy, "failed": "", "title": title, "body": body, "confirm": confirm
        })
    }

    fn restart(&mut self, back: bool) {
        self.old = back && !self.stays_new;
        self.starts += 1;
    }

    /// A script of the page, by what is in it.
    fn run(&mut self, script: &str) -> Value {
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
            if self.asks {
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

/// [`drive`] with the stand-in: what it wrote, and the stand-in as it was at the end.
fn run(act: Act, browser: Browser) -> (Value, Browser) {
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
    drive(port, act, &waits, &file).unwrap();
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
