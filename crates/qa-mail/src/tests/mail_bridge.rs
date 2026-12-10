// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The tests of `thoron-qa-mail mail-bridge-check` (ROADMAP P5.77): its verdicts, and its stand-in for Proton Mail
//! Bridge spoken to over STARTTLS and over TLS from the start, as the browser speaks to it, with the certificate's
//! fingerprint checked (Windows' TLS: Windows only).

use thoron_common::pyjson::{json, Value};

use crate::mail_bridge_check::*;

const PIN: &str = "ABABABABABABABABABABABABABABABABABABABABABABABABABABABABABABABAB";

fn state(found: &[(&str, Value)]) -> Value {
    let accounts: Vec<Value> = found
        .iter()
        .map(|(email, values)| {
            let mut a = values.clone();
            a["email"] = json!(email);
            a
        })
        .collect();
    json!({"accounts": accounts})
}

#[test]
fn test_the_form() {
    let good = json!({"host": "127.0.0.1", "port": "1143", "hint": "use the password Bridge shows", "blocked": false});
    assert!(form_problems(&good).unwrap().is_empty());
    assert!(!form_problems(&super::with(&good, &[("port", json!("993"))]))
        .unwrap()
        .is_empty());
    assert!(!form_problems(&super::with(&good, &[("blocked", json!(true))]))
        .unwrap()
        .is_empty());
    assert_eq!(
        form_problems(&json!({"host": "", "port": "993", "hint": "", "blocked": true})).unwrap(),
        [
            "form: a Proton address filled in '':'993'",
            "form: the hint is '', the Add button blocked: True"
        ]
    );
}

#[test]
fn test_counted() {
    let carol = carol();
    let counted = state(&[(&carol, json!({"unread": 3, "problem": ""}))]);
    assert!(counted_problems("x", &json!(""), &counted, &carol, 1)
        .unwrap()
        .is_empty());
    assert!(!counted_problems("x", &json!(""), &counted, &carol, 0)
        .unwrap()
        .is_empty());
    assert_eq!(
        counted_problems("x", &json!("sign-in"), &state(&[]), &carol, 1).unwrap(),
        [
            "x: adding was answered 'sign-in'",
            "x: the mailbox is (None, None), not (3, '')"
        ]
    );
}

#[test]
fn test_pins() {
    let carol = carol();
    let backup = thoron_qa::py::compact(&json!({"accounts": [{"email": carol, "pin": PIN}]}));
    assert_eq!(pin_of(&backup, &carol).unwrap(), json!(PIN));
    assert_eq!(pin_of("not json", &carol).unwrap(), json!(""));
    assert!(pinned_problems("x", &json!(PIN), PIN).unwrap().is_empty());
    assert_eq!(
        pinned_problems("x", &json!(""), PIN).unwrap(),
        ["x: the pin is ''..., not the server's certificate 'ABABABABABAB'..."]
    );
}

#[test]
fn test_changed() {
    let carol = carol();
    let told = state(&[(&carol, json!({"problem": "certificate"}))]);
    assert!(changed_problems(&told, 2, 2).unwrap().is_empty());
    assert!(!changed_problems(&state(&[(&carol, json!({"problem": ""}))]), 2, 2)
        .unwrap()
        .is_empty());
    assert!(!changed_problems(&told, 2, 3).unwrap().is_empty());
}

#[test]
fn test_the_form_is_filled_in_as_the_python_check_fills_it_in() {
    // the made-up Proton addresses are written as parts, as the Python check wrote them
    let carol = carol();
    assert_eq!(
        form_script(&carol),
        "(() => {\n                const email = document.getElementById('imap-email');\n                email.value = \
         \"CAROL\";\n                email.dispatchEvent(new Event('input'));\n                return \
         JSON.stringify({host: document.getElementById('imap-host').value,\n                                       \
         port: document.getElementById('imap-port').value,\n                                       hint: \
         document.getElementById('imap-hint').textContent,\n                                       blocked: \
         document.getElementById('imap-add').disabled}); })()"
            .replace("CAROL", &carol)
    );
    assert_eq!(
        thoron_qa::py::compact(&bridge_box(&carol, 1143, BRIDGE_PASSWORD, "", WEBMAIL)),
        format!(
            "{{\"before\":\"\",\"email\":\"{carol}\",\"password\":\"made-up-bridge-pass-1\",\"host\":\"127.0.0.1\",\
             \"port\":1143,\"user\":\"\",\"webmail\":\"https://mail.proton.me/\"}}"
        )
    );
}

#[cfg(windows)]
mod stand_in {
    //! The stand-in speaks as Bridge does: TLS before any password, with its own certificate.

    use std::io::{BufRead, BufReader, Read, Write};
    use std::net::TcpStream;
    use std::time::Duration;

    use thoron_common::{sha256, tls};
    use thoron_qa::mail_imap_check::ImapServer;

    use super::super::Temp;
    use crate::mail_bridge_check::make_context;

    /// The SHA-256 a pin is the hex of.
    fn fingerprint(pin: &str) -> [u8; 32] {
        let mut out = [0u8; 32];
        for (i, byte) in out.iter_mut().enumerate() {
            *byte = u8::from_str_radix(&pin[2 * i..2 * i + 2], 16).unwrap();
        }
        out
    }

    /// The certificate written as `<name>.pem`, its SHA-256 as hex in upper case (the pin it must have).
    fn pem_sha256(path: &std::path::Path) -> String {
        let text = std::fs::read_to_string(path).unwrap();
        let body: String = text.lines().filter(|l| !l.starts_with("-----")).collect();
        let der = thoron_common::base64::decode_text(&body, true).unwrap();
        sha256::hex(&sha256::digest(&der)).to_uppercase()
    }

    fn read_until(stream: &mut impl Read, end: &[u8]) -> Vec<u8> {
        let mut got = Vec::new();
        let mut block = [0u8; 4096];
        while !got.windows(end.len()).any(|w| w == end) {
            let n = stream.read(&mut block).unwrap();
            if n == 0 {
                break;
            }
            got.extend_from_slice(&block[..n]);
        }
        got
    }

    #[test]
    fn test_starttls_then_a_sign_in() {
        let folder = Temp::new("bridge-starttls");
        let (context, pin) = make_context(folder.path(), "test").unwrap();
        assert!(folder.path().join("test.key").is_file());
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
        // the client trusts only the certificate whose SHA-256 is the pin: the one the server has
        let mut secure = tls::connect(plain.into_inner(), "127.0.0.1", &fingerprint(&pin)).unwrap();
        secure.write_all(b"a1 CAPABILITY\r\n").unwrap();
        let said = read_until(&mut secure, b"a1 OK");
        assert!(String::from_utf8_lossy(&said).contains("AUTH=PLAIN"));
        drop(secure);
        assert_eq!(server.state().secured, 1);
        assert!(server.state().logins.is_empty());
        assert_eq!(pem_sha256(&folder.path().join("test.pem")), pin);
    }

    #[test]
    fn test_tls_from_the_start() {
        let folder = Temp::new("bridge-ssl");
        let (context, pin) = make_context(folder.path(), "test").unwrap();
        let server = ImapServer::start("a@example.com", "pw", "ssl", Some(context)).unwrap();
        let raw = TcpStream::connect(("127.0.0.1", server.port)).unwrap();
        raw.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        let mut secure = tls::connect(raw, "127.0.0.1", &fingerprint(&pin)).unwrap();
        assert!(read_until(&mut secure, b"\r\n").starts_with(b"* OK"));
        drop(secure);
        assert_eq!(server.state().secured, 1);
    }

    #[test]
    fn test_a_server_with_another_certificate_is_not_trusted() {
        let folder = Temp::new("bridge-other");
        let (context, _) = make_context(folder.path(), "first").unwrap();
        let (_, other_pin) = make_context(folder.path(), "second").unwrap();
        let server = ImapServer::start("a@example.com", "pw", "ssl", Some(context)).unwrap();
        let raw = TcpStream::connect(("127.0.0.1", server.port)).unwrap();
        raw.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        assert!(tls::connect(raw, "127.0.0.1", &fingerprint(&other_pin)).is_err());
    }
}

/// A state or backup of another shape, judged as Python 3.12 judged it (its words recorded).
#[test]
fn test_a_state_or_backup_of_another_shape_ends_as_python_ended() {
    fn no_get<T>(t: &str) -> Result<T, String> {
        Err(format!("AttributeError: '{t}' object has no attribute 'get'"))
    }
    assert_eq!(
        counted_problems("x", &json!(""), &json!([]), "c@example.com", 1).map_err(|e| e.line()),
        no_get("list")
    );
    // json.loads(backup).get(...): an AttributeError, as Python raised it
    assert_eq!(pin_of("[]", "c@example.com").map_err(|e| e.line()), no_get("list"));
    assert_eq!(pin_of("\"x\"", "c@example.com").map_err(|e| e.line()), no_get("str"));
    assert_eq!(
        pin_of(
            r#"{"accounts": [{"email": "c@example.com", "pin": "p"}]}"#,
            "c@example.com"
        )
        .unwrap(),
        json!("p")
    );
}

/// A filled-in form of another shape is judged as Python 3.12 judged it (its words recorded).
#[test]
fn test_a_form_of_another_shape_is_judged_as_python_judged() {
    let judged = |filled: Value| form_problems(&filled).map_err(|e| e.line());
    assert_eq!(
        judged(json!([1])),
        Err("AttributeError: 'list' object has no attribute 'get'".into())
    );
    let form = |hint: Value| json!({"host": "127.0.0.1", "port": "1143", "hint": hint});
    assert_eq!(judged(form(json!(["Bridge"]))), Ok(vec![]));
    assert_eq!(
        judged(form(json!(5))),
        Err("TypeError: argument of type 'int' is not iterable".into())
    );
    assert_eq!(
        judged(form(json!(null))),
        Err("TypeError: argument of type 'NoneType' is not iterable".into())
    );
}
