// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! `thoron-qa-mail mail-bridge-check`: Thoron M-Notifier reading Proton Mail through Proton Mail Bridge, checked end
//! to end and offline (ROADMAP P5.77): local servers stand in for Bridge (the mail server of thoron-qa behind
//! TLS, with certificates made for the run). The whole text is [`crate::texts::MAIL_BRIDGE_DOC`].

use std::io::Write;
use std::path::Path;
use std::sync::Arc;

use thoron_common::pyjson::{json, Value};
use thoron_common::sha256;
use thoron_common::tls::{self, Certificate, Name};
use thoron_qa::error::Result;
use thoron_qa::mail_check::Gmail;
use thoron_qa::mail_imap_check::{profile_text, ImapServer, Tls, TlsContext};
use thoron_qa::mail_manage_check::Page;
use thoron_qa::{files, py};

use crate::common::{
    caught, close_finally, ended, get, get_none, get_or, items, json_text, loads, text_of, tuple, type_error,
    type_name, verdict, Steps, EMPTY, NO_ITEMS,
};

/// Proton's own domain: the made-up addresses are written as parts.
pub const PROTON: &str = "proton.me";
pub const BRIDGE_PASSWORD: &str = "made-up-bridge-pass-1";
pub const WEBMAIL: &str = "https://mail.proton.me/";

/// The three made-up Proton addresses.
pub fn carol() -> String {
    format!("carol@{PROTON}")
}

pub fn dave() -> String {
    format!("dave@{PROTON}")
}

pub fn erin() -> String {
    format!("erin@{PROTON}")
}

/// `make_context(folder, name)`: a certificate made for the run, as Bridge makes its own (written as
/// `<name>.pem` and `<name>.key` in `folder`): its TLS side and its SHA-256 (hex, upper case).
pub fn make_context(folder: &Path, name: &str) -> Result<(Arc<dyn TlsContext>, String)> {
    let now = tls::now();
    let certificate = Certificate::self_signed(
        "127.0.0.1",
        &[Name::Ip(std::net::IpAddr::from([127, 0, 0, 1]))],
        now - 3600,
        now + 86400,
    )?;
    std::fs::write(folder.join(format!("{name}.pem")), certificate.pem())?;
    std::fs::write(folder.join(format!("{name}.key")), certificate.private_key_pem())?;
    let context: Arc<dyn TlsContext> = Arc::new(Tls(tls::Server::new(&certificate)?));
    Ok((context, sha256::hex(&certificate.fingerprint()).to_uppercase()))
}

/// `bridge_box(email, port, password, before, webmail)`: a mailbox on Bridge, as the page's form gives it.
pub fn bridge_box(email: &str, port: u16, password: &str, before: &str, webmail: &str) -> Value {
    json!({"before": before, "email": email, "password": password, "host": "127.0.0.1", "port": port,
           "user": "", "webmail": webmail})
}

/// `box(state, email)`: the account of that address ({} when there is none).
pub fn found_box<'a>(state: &'a Value, email: &str) -> &'a Value {
    items(get_or(state, "accounts", &NO_ITEMS))
        .iter()
        .find(|a| py::eq(get_none(a, "email"), &json!(email)))
        .unwrap_or(&EMPTY)
}

/// `pin_of(backup, email)`: the pin a backup holds for that address ("" when it is not JSON or has none).
pub fn pin_of(backup: &str, email: &str) -> Result<Value> {
    let Ok(data) = loads(backup) else {
        return Ok(json!(""));
    };
    if !data.is_object() {
        return Err(type_error(format!(
            "'{}' object has no attribute 'get'",
            type_name(&data)
        )));
    }
    Ok(items(get_or(&data, "accounts", &NO_ITEMS))
        .iter()
        .find(|e| py::eq(get_none(e, "email"), &json!(email)))
        .map(|e| get(e, "pin").cloned().unwrap_or(json!("")))
        .unwrap_or(json!("")))
}

/// `form_problems(filled)`: a Proton address fills in Bridge's address and port, and says to use Bridge's
/// password.
pub fn form_problems(filled: &Value) -> Result<Vec<String>> {
    let mut out = Vec::new();
    let (host, port) = (get_none(filled, "host"), get_none(filled, "port"));
    if !(py::eq(host, &json!("127.0.0.1")) && py::eq(port, &json!("1143"))) {
        out.push(format!(
            "form: a Proton address filled in {}:{}",
            py::repr(host),
            py::repr(port)
        ));
    }
    let hint = text_of(get_or(filled, "hint", &json!("")))?.to_string();
    if !hint.contains("Bridge") || py::truthy(get_none(filled, "blocked")) {
        out.push(format!(
            "form: the hint is {}, the Add button blocked: {}",
            py::repr(get_none(filled, "hint")),
            py::str(get_none(filled, "blocked"))
        ));
    }
    Ok(out)
}

/// `counted_problems(name, answer, state, email, secured)`: added without a word, counted, and over TLS.
pub fn counted_problems(name: &str, answer: &Value, state: &Value, email: &str, secured: usize) -> Vec<String> {
    let mut out = Vec::new();
    if !py::eq(answer, &json!("")) {
        out.push(format!("{name}: adding was answered {}", py::repr(answer)));
    }
    let found = found_box(state, email);
    if !py::eq(get_none(found, "unread"), &json!(3)) || py::truthy(get_none(found, "problem")) {
        out.push(format!(
            "{name}: the mailbox is {}, not (3, '')",
            tuple(&[
                py::repr(get_none(found, "unread")),
                py::repr(get_none(found, "problem"))
            ])
        ));
    }
    if secured < 1 {
        out.push(format!("{name}: no session reached TLS"));
    }
    out
}

/// `text[:12]!r`: the first 12 characters of a text; a TypeError for anything else.
fn first12(value: &Value) -> Result<String> {
    match value {
        Value::Str(text) => Ok(thoron_common::pyjson::Text::from_code_points(text.code_points().take(12)).repr()),
        other => Err(type_error(format!(
            "'{}' object is not subscriptable",
            type_name(other)
        ))),
    }
}

/// `pinned_problems(name, pin, want)`: the pin is the server's certificate.
pub fn pinned_problems(name: &str, pin: &Value, want: &str) -> Result<Vec<String>> {
    if py::eq(pin, &json!(want)) {
        return Ok(Vec::new());
    }
    Ok(vec![format!(
        "{name}: the pin is {}..., not the server's certificate {}...",
        first12(pin)?,
        first12(&json!(want))?
    )])
}

/// `changed_problems(state, logins_before, logins_after)`: another certificate is told, and no password is sent
/// to it.
pub fn changed_problems(state: &Value, logins_before: usize, logins_after: usize) -> Vec<String> {
    let mut out = Vec::new();
    let problem = get_none(found_box(state, &carol()), "problem");
    if !py::eq(problem, &json!("certificate")) {
        out.push(format!(
            "changed: the look says {}, not 'certificate'",
            py::repr(problem)
        ));
    }
    if logins_after != logins_before {
        out.push("changed: the password was sent to a server with another certificate".into());
    }
    out
}

/// The form filled in as a person does: a Proton address typed into it; what the form shows then.
pub fn form_script(email: &str) -> String {
    let pad = " ".repeat(16);
    let wide = " ".repeat(39);
    [
        "(() => {".to_string(),
        format!("{pad}const email = document.getElementById('imap-email');"),
        format!("{pad}email.value = {};", py::dumps(&json!(email))),
        format!("{pad}email.dispatchEvent(new Event('input'));"),
        format!("{pad}return JSON.stringify({{host: document.getElementById('imap-host').value,"),
        format!("{wide}port: document.getElementById('imap-port').value,"),
        format!("{wide}hint: document.getElementById('imap-hint').textContent,"),
        format!("{wide}blocked: document.getElementById('imap-add').disabled}}); }})()"),
    ]
    .join("\n")
}

/// The servers of a run.
struct Servers {
    gmail: Gmail,
    bridge: ImapServer,
    ssl_bridge: ImapServer,
    plain: ImapServer,
    second: Arc<dyn TlsContext>,
    first_pin: String,
    second_pin: String,
}

fn backup_pin(page: &mut Page, email: &str) -> Result<Value> {
    let backup = page.ask("exportBackup", &[json!(false), json!("")])?;
    pin_of(&json_text(&backup)?, email)
}

fn steps(
    page: &mut Option<Page>,
    browser: &Path,
    profile: &Path,
    work: &Path,
    s: &Servers,
    report: &mut Steps,
) -> Result<()> {
    let (carol, dave, erin) = (carol(), dave(), erin());
    let unused = work.join("unused.json");
    *page = Some(Page::new(browser, profile, s.gmail.port, s.plain.port, &unused, &[])?);
    let Some(p) = page.as_mut() else { return Ok(()) };
    p.wait_for_passwords()?;

    // the form, as a person fills it in (the menu's form is on the page)
    let value = p.run(&form_script(&carol))?;
    let filled = thoron_qa::mail_imap_check::loads_or(&value, "{}")?;
    report.report("form", form_problems(&filled)?, &py::str(&filled));

    let answer = p.ask(
        "addImapAccount",
        &[bridge_box(&carol, s.bridge.port, BRIDGE_PASSWORD, "", WEBMAIL)],
    )?;
    let state = p.look()?;
    let mut found = counted_problems("starttls", &answer, &state, &carol, s.bridge.state().secured);
    found.extend(pinned_problems("starttls", &backup_pin(p, &carol)?, &s.first_pin)?);
    let detail = format!(
        "answer {}, TLS sessions {}",
        py::repr(&answer),
        s.bridge.state().secured
    );
    report.report("starttls", found, &detail);

    let answer = p.ask(
        "addImapAccount",
        &[bridge_box(&dave, s.ssl_bridge.port, BRIDGE_PASSWORD, "", WEBMAIL)],
    )?;
    let state = p.look()?;
    let found = counted_problems("ssl", &answer, &state, &dave, s.ssl_bridge.state().secured);
    let detail = format!(
        "answer {}, TLS sessions {}",
        py::repr(&answer),
        s.ssl_bridge.state().secured
    );
    report.report("ssl", found, &detail);

    s.bridge.state().users.insert(erin.clone(), BRIDGE_PASSWORD.into());
    let answer = p.ask(
        "addImapAccount",
        &[bridge_box(&erin, s.bridge.port, "not-the-bridge-password", "", WEBMAIL)],
    )?;
    let found = if py::eq(&answer, &json!("sign-in")) {
        Vec::new()
    } else {
        vec![format!("refused: answered {}, not 'sign-in'", py::repr(&answer))]
    };
    report.report("refused", found, &format!("answer {}", py::repr(&answer)));

    let answer = p.ask(
        "addImapAccount",
        &[bridge_box(&erin, s.plain.port, BRIDGE_PASSWORD, "", WEBMAIL)],
    )?;
    let mut found = if py::eq(&answer, &json!("protocol")) {
        Vec::new()
    } else {
        vec![format!("plain: answered {}, not 'protocol'", py::repr(&answer))]
    };
    let seen = s.plain.state().logins.len();
    if seen > 0 {
        found.push("plain: a password was sent to a server without TLS".into());
    }
    report.report(
        "plain",
        found,
        &format!("answer {}, sign-ins it saw {seen}", py::repr(&answer)),
    );

    let before = s.bridge.state().logins.len();
    s.bridge.state().context = Some(s.second.clone());
    let state = p.look()?;
    let found = changed_problems(&state, before, s.bridge.state().logins.len());
    report.report(
        "changed",
        found,
        &format!("problem {}", py::repr(get_none(found_box(&state, &carol), "problem"))),
    );

    let answer = p.ask(
        "editImapAccount",
        &[bridge_box(&carol, s.bridge.port, BRIDGE_PASSWORD, &carol, WEBMAIL)],
    )?;
    let state = p.look()?;
    let mut found = counted_problems("retrust", &answer, &state, &carol, s.bridge.state().secured);
    found.extend(pinned_problems("retrust", &backup_pin(p, &carol)?, &s.second_pin)?);
    report.report("retrust", found, &format!("answer {}", py::repr(&answer)));

    let before = s.bridge.state().logins.len();
    let answer = p.ask(
        "editImapAccount",
        &[bridge_box(
            &carol,
            s.bridge.port,
            "",
            &carol,
            "https://mail.proton.me/u/0/",
        )],
    )?;
    let pin = backup_pin(p, &carol)?;
    let mut found = if py::eq(&answer, &json!("")) {
        Vec::new()
    } else {
        vec![format!("kept: answered {}", py::repr(&answer))]
    };
    found.extend(pinned_problems("kept", &pin, &s.second_pin)?);
    if s.bridge.state().logins.len() != before {
        found.push("kept: signed in again for a new mail page".into());
    }
    report.report("kept", found, &format!("answer {}", py::repr(&answer)));
    if let Some(p) = page.take() {
        p.close()?;
    }

    *page = Some(Page::new(browser, profile, s.gmail.port, s.plain.port, &unused, &[])?);
    let Some(p) = page.as_mut() else { return Ok(()) };
    p.wait_for_passwords()?;
    let state = p.look()?;
    py::sleep(1.5); // the profile writes its settings a moment later
    let mut found = counted_problems("restart", &json!(""), &state, &carol, s.bridge.state().secured);
    found.extend(pinned_problems("restart", &backup_pin(p, &carol)?, &s.second_pin)?);
    if profile_text(profile).contains(BRIDGE_PASSWORD) {
        found.push("restart: the Bridge password is in the profile's files as it is".into());
    }
    if py::dumps(&state).contains(BRIDGE_PASSWORD) {
        found.push("restart: the page was given the password".into());
    }
    let mailbox = found_box(&state, &carol);
    let detail = format!(
        "mailbox {}",
        tuple(&[
            py::repr(get_none(mailbox, "unread")),
            py::repr(get_none(mailbox, "problem"))
        ])
    );
    report.report("restart", found, &detail);
    if let Some(p) = page.take() {
        p.close()?;
    }
    Ok(())
}

/// `run(browser, work)`: every step; the problems found.
pub fn run(browser: &Path, work: &Path, out: &mut dyn Write) -> Result<Vec<String>> {
    let profile = files::mkdtemp("mail-bridge-", work)?;
    let certs = files::mkdtemp("mail-bridge-certs-", work)?;
    let mut report = Steps::new(out);
    let (first, first_pin) = make_context(&certs, "first")?;
    let (second, second_pin) = make_context(&certs, "second")?;
    let (other, _) = make_context(&certs, "other")?;
    let servers = Servers {
        gmail: Gmail::start()?,
        bridge: ImapServer::start(&carol(), BRIDGE_PASSWORD, "starttls", Some(first))?,
        ssl_bridge: ImapServer::start(&dave(), BRIDGE_PASSWORD, "ssl", Some(other))?,
        plain: ImapServer::start(&erin(), BRIDGE_PASSWORD, "", None)?,
        second,
        first_pin,
        second_pin,
    };
    let mut page: Option<Page> = None;
    let result = steps(&mut page, browser, &profile, work, &servers, &mut report);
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
                    "AttributeError",
                ],
            ) =>
        {
            report.problems.push(format!("the run failed: {e}"));
            None
        }
        Err(e) => Some(e),
    };
    if let Some(Page { mut proc, port, ws }) = page {
        close_finally(&mut proc, port, ws, &profile)?;
    }
    files::rmtree(&profile);
    files::rmtree(&certs);
    drop(servers);
    match failed {
        Some(e) => Err(e),
        None => Ok(report.problems),
    }
}

/// `main()` after the command line.
pub fn main(browser: &Path, work: &Path, out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    if let Err(e) = std::fs::create_dir_all(work) {
        return ended(err, &e.into());
    }
    match run(&thoron_common::paths::resolve(browser), work, out) {
        Ok(problems) => verdict(out, &problems, "MAIL BRIDGE CHECK"),
        Err(e) => ended(err, &e),
    }
}
