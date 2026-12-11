// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The parts of `thoron-qa-mail mail-manage-check` (Thoron M-Notifier's accounts in the person's order, its mailboxes
//! and its backup saved by the browser into a file, ROADMAP P5.81) that the other mail checks use: the two
//! made-up mailboxes, the edit of a mailbox, and the notifier's own page (#manage) in one start of the browser.

use std::path::Path;

use thoron_common::pyjson::{json, Value};

use crate::adblock_site_switch_check::close_browser;
use crate::bench;
use crate::cdp::WebSocket;
use crate::error::Result;
use crate::mail_check::{GET_STATE, MENU_URL};
use crate::mail_imap_check::{ask_expression, loads_or, open_page, reply_value, send_expression};
use crate::process::Process;
use crate::py;

/// The first made-up mailbox and its password.
pub const A: &str = "carol@example.com";
pub const PASSWORD_A: &str = "made-up-pass-a1";

/// The second made-up mailbox and its password.
pub const B: &str = "dave@example.org";
pub const PASSWORD_B: &str = "made-up-pass-b2";

/// How long a look at the mailboxes is given (s).
pub const LOOK_S: f64 = 4.0;

/// `mailbox_edit(before, email, password, webmail)`: the page's edit of the mailbox `before` (the check's defaults
/// for `password` and `webmail` are empty).
pub fn mailbox_edit(before: &str, email: &str, password: &str, webmail: &str) -> Value {
    json!({"before": before, "email": email, "password": password, "host": "imap.example.com", "port": 993,
           "user": "", "webmail": webmail})
}

/// The command line [`Page::new`] starts.
pub fn launch_command(
    browser: &Path,
    profile: &Path,
    gmail_port: u16,
    imap_port: u16,
    backup_file: &Path,
    extra_args: &[&str],
) -> Vec<String> {
    let mut args = vec![
        browser.display().to_string(),
        "--headless=new".into(),
        format!("--user-data-dir={}", profile.display()),
        "--no-first-run".into(),
        "--no-default-browser-check".into(),
        "--disable-background-networking".into(),
        "--disable-component-update".into(),
        "--enable-features=ThoronMailNotifier".into(),
        "--host-resolver-rules=MAP * ~NOTFOUND, EXCLUDE 127.0.0.1".into(),
        format!("--thoron-mail-feeds-for-testing=http://127.0.0.1:{gmail_port}/"),
        format!("--thoron-mail-imap-for-testing=127.0.0.1:{imap_port}"),
        format!("--thoron-mail-backup-file-for-testing={}", backup_file.display()),
    ];
    args.extend(extra_args.iter().map(|a| a.to_string()));
    args.extend([
        "--remote-debugging-address=127.0.0.1".into(),
        "--remote-debugging-port=0".into(),
        "about:blank".into(),
    ]);
    args
}

/// The two scripts of [`Page::arrow`]: the account opened in the page's list, then its "Move up" (-1) or "Move
/// down" (1) pressed.
pub fn arrow_scripts(email: &str, by: i64) -> [String; 2] {
    let item = format!("#list .item[data-email={}]", py::dumps(&json!(email)));
    [
        format!(
            "(() => {{ const open = document.querySelector('{item} button.open'); \
             if (open.getAttribute('aria-expanded') !== 'true') {{ open.click(); }} return 1; }})()"
        ),
        format!("document.querySelector('{item} .details button[data-move=\"{by}\"]').click(); 1"),
    ]
}

/// The script of [`Page::drag`]: account `moved` dragged onto the upper half of account `onto`.
pub fn drag_script(moved: &str, onto: &str) -> String {
    let moved = py::dumps(&json!(moved));
    let onto = py::dumps(&json!(onto));
    let pad = " ".repeat(12);
    let lines = [
        "(() => {".to_string(),
        format!("{pad}const rows = [...document.querySelectorAll('#list .item')];"),
        format!("{pad}const from = rows.find((r) => r.dataset.email === {moved});"),
        format!("{pad}const to = rows.find((r) => r.dataset.email === {onto});"),
        format!("{pad}const data = new DataTransfer();"),
        format!("{pad}const y = to.getBoundingClientRect().top + 2;"),
        format!("{pad}from.dispatchEvent(new DragEvent('dragstart', {{bubbles: true, dataTransfer: data}}));"),
        format!(
            "{pad}to.dispatchEvent(new DragEvent('dragover', {{bubbles: true, cancelable: true, dataTransfer: data,"
        ),
        format!("{}clientY: y}}));", " ".repeat(56)),
        format!("{pad}to.dispatchEvent(new DragEvent('drop', {{bubbles: true, cancelable: true, dataTransfer: data,"),
        format!("{}clientY: y}}));", " ".repeat(52)),
        format!("{pad}from.dispatchEvent(new DragEvent('dragend', {{bubbles: true, dataTransfer: data}}));"),
        format!("{pad}return 1; }})()"),
    ];
    lines.join("\n")
}

/// The script of [`Page::save_with_button`] that types the passphrase and presses "Save a backup...".
pub fn save_script(passphrase: &str) -> String {
    format!(
        "document.getElementById('backup-pass').value = {}; \
         document.getElementById('backup-state').textContent = ''; \
         document.getElementById('export').click(); 1",
        py::dumps(&json!(passphrase))
    )
}

/// The M-Notifier's own page (#manage) in one start of the browser.
pub struct Page {
    pub proc: Process,
    pub port: u16,
    pub ws: WebSocket,
}

impl Page {
    /// The browser started on `profile` with the stand-ins on `gmail_port` and `imap_port`, its backups saved to
    /// `backup_file`, and `extra_args`; the page open.
    pub fn new(
        browser: &Path,
        profile: &Path,
        gmail_port: u16,
        imap_port: u16,
        backup_file: &Path,
        extra_args: &[&str],
    ) -> Result<Page> {
        let _ = std::fs::remove_file(profile.join("DevToolsActivePort"));
        let args = launch_command(browser, profile, gmail_port, imap_port, backup_file, extra_args);
        let mut proc = bench::spawn(&args, false)?;
        let (port, ws) = open_page(&mut proc, profile, &format!("{MENU_URL}#manage"))?;
        py::sleep(3.0);
        Ok(Page { proc, port, ws })
    }

    /// `run(expression)`: `expression` evaluated in the page, promises awaited; its value (None when it has none).
    pub fn run(&mut self, expression: &str) -> Result<Value> {
        let reply = self.ws.call(
            "Runtime.evaluate",
            json!({"expression": expression, "awaitPromise": true, "returnByValue": true}),
        )?;
        reply_value(&reply)
    }

    /// `ask(name, *args)`: a message that is answered (sendWithPromise); its answer.
    pub fn ask(&mut self, name: &str, args: &[Value]) -> Result<Value> {
        let value = self.run(&ask_expression(name, args))?;
        loads_or(&value, "null")
    }

    /// `send(name, *args)`: a message that is not answered.
    pub fn send(&mut self, name: &str, args: &[Value]) -> Result<()> {
        self.run(&send_expression(name, args))?;
        py::sleep(0.6);
        Ok(())
    }

    /// `state()`: the page's whole state.
    pub fn state(&mut self) -> Result<Value> {
        let value = self.run(GET_STATE)?;
        loads_or(&value, "{}")
    }

    /// `look()`: a look at every mailbox now, and the state after it.
    pub fn look(&mut self) -> Result<Value> {
        self.send("checkNow", &[])?;
        py::sleep(LOOK_S);
        self.state()
    }

    /// `wait_for_passwords()`: up to 10 s for the page to take mailboxes (the browser's password store is ready).
    pub fn wait_for_passwords(&mut self) -> Result<()> {
        for _ in 0..40 {
            if py::truthy_of(py::get_of(&self.state()?, "canAddMailbox")?) {
                return Ok(());
            }
            py::sleep(0.25);
        }
        Ok(())
    }

    /// `arrow(email, by)`: the account opened in the page's list, and its own "Move up" (-1) or "Move down" (1)
    /// pressed.
    pub fn arrow(&mut self, email: &str, by: i64) -> Result<()> {
        let [open, press] = arrow_scripts(email, by);
        self.run(&open)?;
        py::sleep(0.5);
        self.run(&press)?;
        py::sleep(0.8);
        Ok(())
    }

    /// `drag(moved, onto)`: an account dragged onto the upper half of another, as with the mouse.
    pub fn drag(&mut self, moved: &str, onto: &str) -> Result<()> {
        self.run(&drag_script(moved, onto))?;
        py::sleep(0.8);
        Ok(())
    }

    /// `save_with_button(passphrase)`: the page's own "Save a backup..." pressed with a passphrase typed; what the
    /// page says then (waited for up to 15 s).
    pub fn save_with_button(&mut self, passphrase: &str) -> Result<String> {
        self.run(&save_script(passphrase))?;
        let mut said = String::new();
        for _ in 0..60 {
            let value = self.run("document.getElementById('backup-state').textContent")?;
            said = if py::truthy(&value) {
                py::str(&value)
            } else {
                String::new()
            };
            if !said.is_empty() {
                break;
            }
            py::sleep(0.25);
        }
        self.run("document.getElementById('backup-pass').value = ''; 1")?;
        Ok(said)
    }

    /// `close()`: the page's connection closed and the browser closed normally.
    pub fn close(self) -> Result<()> {
        let Page { mut proc, port, ws } = self;
        ws.close();
        close_browser(port, &mut proc)
    }
}
