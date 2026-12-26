// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The tests of the mail checks' shared parts: those of `thoron-qa-mail mail-check` (the feed made up, a label's
//! feed), of `thoron-qa-mail mail-imap-check` (the date, the server) and the server behind TLS (here with a
//! stand-in TLS side, so that the server's own part is checked on every system), under the same names; and the
//! scripts the pages send, as the Python pages send them. The tests of `thoron-qa-mail mail-bridge-check` with
//! Windows' TLS and the certificate's fingerprint (TLS by `mail_imap_check::Tls`) are thoron-qa-mail's
//! (tests::mail_bridge).

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::sync::Arc;
use std::time::Duration;

use base64::Engine;
use thoron_common::pyjson::json;

use crate::error::Error;
use crate::http;
use crate::mail_check::*;
use crate::mail_imap_check::*;
use crate::mail_manage_check::*;

#[test]
fn test_the_feed_made_up() {
    let text = feed("a@example.com", 2, &[entry(1, "Hi", "", "")]);
    assert!(text.contains("Inbox for a@example.com"));
    assert!(text.contains("<fullcount>2</fullcount>"));
    assert!(entry(1, "Hi", "", "").contains("message_id=1"));
    assert!(entry(1, "Hi", "https://elsewhere", "").contains("href=\"https://elsewhere\""));
    assert!(entry(1, "Hi", "", "2026-01-02T03:04:05Z").contains("<issued>2026-01-02T03:04:05Z</issued>"));
    // time.strptime(now_utc(), "%Y-%m-%dT%H:%M:%SZ")
    let now = now_utc();
    let shape = regex::Regex::new(r"^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}Z$").unwrap();
    assert!(shape.is_match(&now), "{now}");
}

#[test]
fn test_a_label_s_feed() {
    let gmail = Gmail::start().unwrap();
    gmail.state().answers.insert(0, (200, "inbox".into()));
    gmail
        .state()
        .labels
        .insert((0, PRIMARY.into()), (200, "primary".into()));
    let base = format!("http://127.0.0.1:{}/mail/u/0/feed/atom", gmail.port);
    let read = |url: &str| String::from_utf8(http::get(url, 5.0).unwrap()).unwrap();
    assert_eq!(read(&base), "inbox");
    assert_eq!(read(&format!("{base}/%5Esq_ig_i_personal")), "primary");
    assert!(matches!(http::get(&format!("{base}/spam"), 5.0), Err(Error::Os(_))));
}

#[test]
fn test_an_account_that_is_not_signed_in_and_other_addresses() {
    let gmail = Gmail::start().unwrap();
    let fetch = |path: &str| http::fetch("GET", &format!("http://127.0.0.1:{}{path}", gmail.port), None, &[], 5.0);
    let reply = fetch("/mail/u/3/feed/atom").unwrap();
    assert_eq!((reply.status, reply.body.as_slice()), (401, b"sign in".as_slice()));
    assert_eq!(reply.header("Content-Type"), Some("text/plain"));
    let reply = fetch("/mail/u/x/feed/atom/%5Esq_ig_i_personal").unwrap();
    assert_eq!(
        (reply.status, reply.body.as_slice()),
        (404, b"no such label".as_slice())
    );
    let reply = fetch("/other").unwrap();
    assert_eq!((reply.status, reply.body.as_slice()), (404, b"no".as_slice()));
    gmail.state().answers.insert(0, (200, "<feed/>".into()));
    let reply = fetch("/mail/u/0/feed/atom").unwrap();
    assert_eq!(reply.header("Content-Type"), Some("application/atom+xml"));
}

#[test]
fn test_the_date_is_english_whatever_the_language() {
    assert_eq!(imap_date(0.0), "01-Jan-1970 00:00:00 +0000");
    assert_eq!(imap_date(1794823200.0), "16-Nov-2026 10:00:00 +0000");
}

/// A conversation with the server: its greeting, then each line's answer, up to its tagged line or a "+".
fn talk(port: u16, lines: &[&str]) -> String {
    let stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
    stream.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    let mut writer = stream.try_clone().unwrap();
    let mut reader = BufReader::new(stream);
    let mut out = String::new();
    reader.read_line(&mut out).unwrap();
    for line in lines {
        writer.write_all(format!("{line}\r\n").as_bytes()).unwrap();
        loop {
            let mut got = String::new();
            reader.read_line(&mut got).unwrap();
            out.push_str(&got);
            // an answer ends with its tagged line, or asks for more ("+")
            let tagged = got.starts_with('a') && got[1..].starts_with(|c: char| c.is_ascii_digit());
            if got.is_empty() || got.starts_with('+') || tagged {
                break;
            }
        }
    }
    out
}

fn b64(text: &[u8]) -> String {
    base64::engine::general_purpose::STANDARD.encode(text)
}

#[test]
fn test_a_look() {
    let server = ImapServer::start("u@example.com", "pw", "", None).unwrap();
    let auth = b64(b"\0u@example.com\0pw");
    let said = talk(server.port, &["a1 CAPABILITY", "a2 AUTHENTICATE PLAIN", &auth]);
    assert!(said.contains("AUTH=PLAIN"));
    let said = talk(
        server.port,
        &[
            &format!("a1 AUTHENTICATE PLAIN {auth}"),
            "a3 EXAMINE INBOX",
            "a4 UID SEARCH UNSEEN",
            "a5 UID FETCH 11,15 (UID)",
            "a6 LOGOUT",
        ],
    );
    assert!(said.contains("a1 OK"));
    assert!(said.contains("* SEARCH 11 12 15"));
    assert!(said.contains("UID 11 INTERNALDATE"));
    assert!(!said.contains("UID 12 INTERNALDATE"));
    assert!(said.contains("a6 OK"));
    assert_eq!(
        server.state().logins.last().cloned(),
        Some(("u@example.com".to_string(), true))
    );
    assert_eq!(server.state().connections, 2);
}

#[test]
fn test_a_wrong_password_and_no_sign_in() {
    let server = ImapServer::start("u@example.com", "pw", "", None).unwrap();
    let wrong = b64(b"\0u@example.com\0nope");
    let said = talk(
        server.port,
        &[&format!("a1 AUTHENTICATE PLAIN {wrong}"), "a2 EXAMINE INBOX"],
    );
    assert!(said.contains("a1 NO"));
    assert!(said.contains("a2 BAD"));
}

#[test]
fn test_more_mailboxes_and_a_changed_password() {
    let server = ImapServer::start("u@example.com", "pw", "", None).unwrap();
    server.state().users.insert("v@example.org".into(), "pw2".into());
    let other = b64(b"\0v@example.org\0pw2");
    assert!(talk(server.port, &[&format!("a1 AUTHENTICATE PLAIN {other}"), "a2 LOGOUT"]).contains("a1 OK"));
    server.state().users.insert("u@example.com".into(), "new".into());
    let old = b64(b"\0u@example.com\0pw");
    assert!(talk(server.port, &[&format!("a1 AUTHENTICATE PLAIN {old}"), "a2 LOGOUT"]).contains("a1 NO"));
    let empty = b64(b"\0\0");
    assert!(talk(server.port, &[&format!("a1 AUTHENTICATE PLAIN {empty}"), "a2 LOGOUT"]).contains("a1 NO"));
}

#[test]
fn test_a_fetched_mail_is_its_headers_with_their_length() {
    let server = ImapServer::start("u@example.com", "pw", "", None).unwrap();
    let auth = b64(b"\0u@example.com\0pw");
    let said = talk(
        server.port,
        &[
            &format!("a1 AUTHENTICATE PLAIN {auth}"),
            "a2 EXAMINE INBOX",
            "a3 UID FETCH 15 (UID)",
        ],
    );
    let date = server.state().messages[2].1.clone();
    let mail = "From: frank@example.net\r\nSubject: Plain subject\r\n\r\n";
    assert!(said.contains("* 3 EXISTS\r\n* OK [UIDVALIDITY 7] ok\r\na2 OK [READ-ONLY] done\r\n"));
    assert!(said.contains(&format!(
        "* 3 FETCH (UID 15 INTERNALDATE \"{date}\" BODY[HEADER.FIELDS (FROM SUBJECT)] {{{}}}\r\n",
        mail.len()
    )));
}

#[test]
fn test_base64_is_read_as_python_reads_it() {
    assert_eq!(b64decode("AHVAZXhhbXBsZS5jb20AcHc=").unwrap(), b"\0u@example.com\0pw");
    // letters outside the alphabet are skipped; the data ends at its padding
    assert_eq!(b64decode("YW*Jj").unwrap(), b"abc");
    assert_eq!(b64decode("YWI=Yw==").unwrap(), b"ab");
    // incorrect padding, and text that is not ASCII
    assert_eq!(b64decode("YWJjZ"), None);
    assert_eq!(b64decode("YWI"), None);
    assert_eq!(b64decode("YWJj\u{e9}"), None);
}

/// A stand-in for a TLS side: the connection as it is, or a refusal.
struct StandIn {
    refuse: bool,
}

impl TlsContext for StandIn {
    fn wrap(&self, stream: TcpStream) -> std::io::Result<Box<dyn Stream>> {
        if self.refuse {
            return Err(std::io::Error::other("handshake failed"));
        }
        Ok(Box::new(stream))
    }
}

#[test]
fn test_starttls_then_a_sign_in() {
    let context: Arc<dyn TlsContext> = Arc::new(StandIn { refuse: false });
    let server = ImapServer::start("a@example.com", "pw", "starttls", Some(context)).unwrap();
    let raw = TcpStream::connect(("127.0.0.1", server.port)).unwrap();
    raw.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    let mut writer = raw.try_clone().unwrap();
    let mut plain = BufReader::new(raw);
    let mut line = String::new();
    plain.read_line(&mut line).unwrap();
    assert!(line.contains("STARTTLS"));
    writer.write_all(b"a LOGIN a@example.com pw\r\n").unwrap();
    line.clear();
    plain.read_line(&mut line).unwrap();
    assert!(line.starts_with("a BAD"));
    writer.write_all(b"s0 STARTTLS\r\n").unwrap();
    line.clear();
    plain.read_line(&mut line).unwrap();
    assert!(line.starts_with("s0 OK"));
    // the session goes on behind the (stand-in) TLS side
    writer.write_all(b"a1 CAPABILITY\r\n").unwrap();
    line.clear();
    plain.read_line(&mut line).unwrap();
    assert!(line.contains("AUTH=PLAIN"));
    writer.write_all(b"a2 LOGOUT\r\n").unwrap();
    let mut rest = String::new();
    while plain.read_line(&mut rest).unwrap_or(0) > 0 {}
    assert_eq!(server.state().secured, 1);
    // a connection counts without a sign-in too
    assert_eq!(server.state().connections, 1);
    assert!(server.state().logins.is_empty());
}

#[test]
fn test_tls_from_the_start() {
    let context: Arc<dyn TlsContext> = Arc::new(StandIn { refuse: false });
    let server = ImapServer::start("a@example.com", "pw", "ssl", Some(context)).unwrap();
    let said = talk(server.port, &["a1 LOGOUT"]);
    assert!(said.starts_with("* OK"));
    assert_eq!(server.state().secured, 1);
    // a handshake that fails ends the session before the greeting
    server.state().context = Some(Arc::new(StandIn { refuse: true }));
    let mut raw = TcpStream::connect(("127.0.0.1", server.port)).unwrap();
    raw.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    let mut got = Vec::new();
    std::io::Read::read_to_end(&mut raw, &mut got).unwrap();
    assert!(got.is_empty());
    assert_eq!(server.state().secured, 1);
}

#[test]
fn test_the_profile_s_settings_files_are_its_text() {
    let tmp = super::Temp::new("mail-profile");
    let root = tmp.path();
    std::fs::create_dir_all(root.join("Default").join("Cache")).unwrap();
    std::fs::write(root.join("Local State"), "{\"a\": 1}\r\n").unwrap();
    std::fs::write(root.join("Default").join("Preferences"), "prefs \u{e9}").unwrap();
    std::fs::write(root.join("Default").join("Secure Preferences"), b"bad \xff").unwrap();
    std::fs::write(root.join("Default").join("Cache").join("data_0"), "not a settings file").unwrap();
    let text = profile_text(root);
    assert!(text.contains("{\"a\": 1}\n"));
    assert!(text.contains("prefs \u{e9}"));
    assert!(text.contains("bad \u{fffd}"));
    assert!(!text.contains("not a settings file"));
    // the profile's own files first, then each folder's
    assert!(text.starts_with("{\"a\": 1}\n\n"));
}

const DRAG_JSON: &str = r#""(() => {\n            const rows = [...document.querySelectorAll('#list .item')];\n            const from = rows.find((r) => r.dataset.email === \"carol@example.com\");\n            const to = rows.find((r) => r.dataset.email === \"dave@example.org\");\n            const data = new DataTransfer();\n            const y = to.getBoundingClientRect().top + 2;\n            from.dispatchEvent(new DragEvent('dragstart', {bubbles: true, dataTransfer: data}));\n            to.dispatchEvent(new DragEvent('dragover', {bubbles: true, cancelable: true, dataTransfer: data,\n                                                        clientY: y}));\n            to.dispatchEvent(new DragEvent('drop', {bubbles: true, cancelable: true, dataTransfer: data,\n                                                    clientY: y}));\n            from.dispatchEvent(new DragEvent('dragend', {bubbles: true, dataTransfer: data}));\n            return 1; })()""#;

#[test]
fn test_the_pages_send_what_the_python_pages_send() {
    // the scripts and messages of mail_manage_check.Page and mail_imap_check.Page, as the Python pages wrote them
    let [open, press] = arrow_scripts(A, -1);
    assert_eq!(
        open,
        "(() => { const open = document.querySelector('#list .item[data-email=\"carol@example.com\"] button.open'); \
         if (open.getAttribute('aria-expanded') !== 'true') { open.click(); } return 1; })()"
    );
    assert_eq!(
        press,
        "document.querySelector('#list .item[data-email=\"carol@example.com\"] .details button[data-move=\"-1\"]')\
         .click(); 1"
    );
    // json.dumps of the Python page's script
    let drag = crate::py::loads(DRAG_JSON).unwrap().as_str().unwrap().to_string();
    assert_eq!(drag_script(A, B), drag);
    assert_eq!(
        save_script("pass \"phrase\" \u{fc}"),
        "document.getElementById('backup-pass').value = \"pass \\\"phrase\\\" \\u00fc\"; \
         document.getElementById('backup-state').textContent = ''; document.getElementById('export').click(); 1"
    );
    assert_eq!(
        ask_expression("addMailbox", &[json!({"email": "a@example.com", "n": 1}), json!("x")]),
        "import('chrome://resources/js/cr.js').then((cr) => cr.sendWithPromise(\"addMailbox\", \
         {\"email\": \"a@example.com\", \"n\": 1}, \"x\")).then((v) => JSON.stringify(v))"
    );
    assert_eq!(send_expression("checkNow", &[]), "chrome.send(\"checkNow\", []); 1");
    assert_eq!(
        send_expression("setChoice", &[json!("sound"), json!("off")]),
        "chrome.send(\"setChoice\", [\"sound\", \"off\"]); 1"
    );
    assert_eq!(
        GET_STATE,
        "import('chrome://resources/js/cr.js').then((cr) => cr.sendWithPromise('getMailState'))\
         .then((s) => JSON.stringify(s))"
    );
    assert_eq!(
        crate::py::dumps(&mailbox_edit(
            "a@example.com",
            "b@example.com",
            "pw",
            "https://mail.example.com"
        )),
        r#"{"before": "a@example.com", "email": "b@example.com", "password": "pw", "host": "imap.example.com", "port": 993, "user": "", "webmail": "https://mail.example.com"}"#
    );
    assert_eq!(
        (A, PASSWORD_A, B, PASSWORD_B),
        (
            "carol@example.com",
            "made-up-pass-a1",
            "dave@example.org",
            "made-up-pass-b2"
        )
    );
}

#[test]
fn test_an_answer_that_is_missing_is_read_as_its_default() {
    assert_eq!(loads_or(&json!(null), "null").unwrap(), json!(null));
    assert_eq!(loads_or(&json!(""), "{}").unwrap(), json!({}));
    assert_eq!(
        loads_or(&json!("{\"canAddMailbox\": true}"), "{}").unwrap(),
        json!({"canAddMailbox": true})
    );
    assert_eq!(
        reply_value(&json!({"result": {"type": "string", "value": "x"}})).unwrap(),
        json!("x")
    );
    assert_eq!(reply_value(&json!({})).unwrap(), json!(null));
    // what a real browser never sends ends as it ended Python's check
    assert_eq!(
        loads_or(&json!({"a": 1}), "{}").unwrap_err().line(),
        "TypeError: the JSON object must be str, bytes or bytearray, not dict"
    );
}

#[test]
fn test_the_browser_is_sent_to_the_stand_ins() {
    let args =
        crate::mail_imap_check::launch_command(std::path::Path::new("thoron.exe"), std::path::Path::new("p"), 81, 82);
    assert!(args.contains(&"--thoron-mail-feeds-for-testing=http://127.0.0.1:81/".to_string()));
    assert!(args.contains(&"--thoron-mail-imap-for-testing=127.0.0.1:82".to_string()));
    let manage = crate::mail_manage_check::launch_command(
        std::path::Path::new("thoron.exe"),
        std::path::Path::new("p"),
        81,
        82,
        std::path::Path::new("b.json"),
        &["--x"],
    );
    let at = |a: &str| manage.iter().position(|b| b == a).unwrap();
    assert!(at("--thoron-mail-backup-file-for-testing=b.json") < at("--x"));
    assert!(at("--x") < at("--remote-debugging-address=127.0.0.1"));
    assert_eq!(manage.last().unwrap(), "about:blank");
}

/// What ends the Python handler with an error ends the session here too: an answer that is not ASCII (a tag of
/// other characters), and a UID set with a digit int() refuses (a superscript); a digit of another script counts
/// as its number, as int() reads it.
#[test]
fn test_what_ends_the_python_handler_ends_the_session() {
    let server = ImapServer::start("u@example.com", "pw", "", None).unwrap();
    let auth = b64(b"\0u@example.com\0pw");
    let said = talk_or_end(server.port, &["\u{e9}1 CAPABILITY", "a2 CAPABILITY"]);
    assert!(
        !said.contains("* CAPABILITY IMAP4rev1") && !said.contains("a2 OK"),
        "{said}"
    );
    let said = talk_or_end(
        server.port,
        &[
            &format!("a1 AUTHENTICATE PLAIN {auth}"),
            "a2 UID FETCH \u{b2},12 x",
            "a3 LOGOUT",
        ],
    );
    assert!(
        said.contains("a1 OK") && !said.contains("UID 12") && !said.contains("a3 OK"),
        "{said}"
    );
    let said = talk_or_end(
        server.port,
        &[
            &format!("a1 AUTHENTICATE PLAIN {auth}"),
            "a2 UID FETCH \u{661}\u{662} x",
            "a3 LOGOUT",
        ],
    );
    assert!(said.contains("* 2 FETCH (UID 12 ") && said.contains("a3 OK"), "{said}");
    assert!(thoron_common::python::isdigit("\u{b2}") && thoron_common::python::int("\u{b2}").is_none());
    assert!(!thoron_common::python::isdigit("") && !thoron_common::python::isdigit("1a"));
}

/// [`talk`], for a session the server may end: what was said until it ended.
fn talk_or_end(port: u16, lines: &[&str]) -> String {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
    stream.set_read_timeout(Some(Duration::from_millis(500))).unwrap();
    let mut out = Vec::new();
    for line in [""].iter().chain(lines) {
        if !line.is_empty() && stream.write_all(format!("{line}\r\n").as_bytes()).is_err() {
            break;
        }
        // everything the answer sends, until the server is quiet for a moment (or has ended the session)
        let mut ended = false;
        let mut buffer = [0u8; 4096];
        loop {
            match stream.read(&mut buffer) {
                Ok(0) => {
                    ended = true;
                    break;
                }
                Ok(n) => out.extend_from_slice(&buffer[..n]),
                Err(e) if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) => break,
                Err(_) => {
                    ended = true;
                    break;
                }
            }
        }
        if ended {
            break;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// As the Python handler: only GET (any other method gets the 501 page), and an account number of a digit int()
/// refuses (a superscript) ends the handler without an answer.
#[test]
fn test_the_feeds_take_what_python_s_handler_took() {
    let gmail = Gmail::start().unwrap();
    let base = format!("http://127.0.0.1:{}", gmail.port);
    let posted = http::fetch("POST", &format!("{base}/mail/u/0/feed/atom"), Some(b"x"), &[], 5.0).unwrap();
    assert_eq!(posted.status, 501);
    assert!(http::fetch("GET", &format!("{base}/mail/u/%C2%B2/feed/atom"), None, &[], 5.0).is_ok());
    // the byte 0xB2 of the request line is "²" (read as Latin-1); the connection would stay open after an answer
    let mut s = std::net::TcpStream::connect(("127.0.0.1", gmail.port)).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    s.write_all(b"GET /mail/u/\xb2/feed/atom HTTP/1.1\r\nHost: x\r\n\r\n")
        .unwrap();
    let mut said = Vec::new();
    let _ = std::io::Read::read_to_end(&mut s, &mut said);
    assert!(said.is_empty(), "{}", String::from_utf8_lossy(&said));
}
