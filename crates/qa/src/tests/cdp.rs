// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The DevTools client against a small DevTools stand-in on 127.0.0.1: the handshake, frames of every length,
//! fragments, events and errors. No browser is started.

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use thoron_common::pyjson::{json, Value};

use crate::cdp::*;
use crate::error::Error;
use crate::py;

/// A frame as a server sends it (not masked).
fn frame(opcode: u8, fin: bool, payload: &[u8]) -> Vec<u8> {
    let mut out = vec![if fin { 0x80 } else { 0 } | opcode];
    let n = payload.len();
    if n < 126 {
        out.push(n as u8);
    } else if n < 65536 {
        out.push(126);
        out.extend_from_slice(&(n as u16).to_be_bytes());
    } else {
        out.push(127);
        out.extend_from_slice(&(n as u64).to_be_bytes());
    }
    out.extend_from_slice(payload);
    out
}

fn text(value: &Value) -> Vec<u8> {
    frame(0x1, true, py::dumps(value).as_bytes())
}

/// The next message the client sent: masked, as a client must.
fn read_message(stream: &mut TcpStream) -> Option<Value> {
    let mut head = [0u8; 2];
    stream.read_exact(&mut head).ok()?;
    assert_eq!(head[0], 0x81, "a whole text frame");
    assert!(head[1] & 0x80 != 0, "a client masks its frames");
    let mut n = (head[1] & 0x7f) as usize;
    if n == 126 {
        let mut b = [0u8; 2];
        stream.read_exact(&mut b).ok()?;
        n = u16::from_be_bytes(b) as usize;
    } else if n == 127 {
        let mut b = [0u8; 8];
        stream.read_exact(&mut b).ok()?;
        n = u64::from_be_bytes(b) as usize;
    }
    let mut mask = [0u8; 4];
    stream.read_exact(&mut mask).ok()?;
    let mut payload = vec![0u8; n];
    stream.read_exact(&mut payload).ok()?;
    for (i, b) in payload.iter_mut().enumerate() {
        *b ^= mask[i % 4];
    }
    crate::py::loads_bytes(&payload).ok()
}

/// A DevTools stand-in for one connection: `answer` gives the bytes to send back for each message.
fn devtools(answer: impl Fn(&Value) -> Vec<u8> + Send + 'static) -> (String, std::thread::JoinHandle<String>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let thread = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut request = Vec::new();
        while !request.ends_with(b"\r\n\r\n") {
            let mut b = [0u8; 1];
            if stream.read(&mut b).unwrap_or(0) == 0 {
                break;
            }
            request.push(b[0]);
        }
        stream
            .write_all(
                b"HTTP/1.1 101 WebSocket Protocol Handshake\r\nUpgrade: WebSocket\r\nConnection: Upgrade\r\n\r\n",
            )
            .unwrap();
        while let Some(msg) = read_message(&mut stream) {
            if stream.write_all(&answer(&msg)).is_err() {
                break;
            }
        }
        String::from_utf8_lossy(&request).into_owned()
    });
    (format!("ws://127.0.0.1:{port}/devtools/page/ABC"), thread)
}

#[test]
fn test_only_local_endpoints_are_allowed() {
    for url in [
        "ws://localhost:9222/devtools/page/1",
        "ws://10.0.0.1:9222/x",
        "ws://127.0.0.2:9/x",
        "127.0.0.1:9/x",
    ] {
        assert_eq!(
            WebSocket::new(url).err(),
            Some(Error::Value("only local DevTools endpoints are allowed".into())),
            "{url}"
        );
    }
}

#[test]
fn test_the_handshake_and_a_call() {
    let (url, server) = devtools(|msg| {
        assert_eq!(msg["method"], "Runtime.evaluate");
        assert_eq!(msg["params"], json!({"expression": "1 + 1", "returnByValue": true}));
        text(&json!({"id": msg["id"], "result": {"result": {"type": "number", "value": 2}}}))
    });
    let mut ws = WebSocket::new(&url).unwrap();
    assert_eq!(ws.evaluate("1 + 1").unwrap(), json!(2));
    assert_eq!(ws.next_id, 1);
    ws.close();
    let request = server.join().unwrap();
    let port = url.split(':').nth(2).unwrap().split('/').next().unwrap();
    assert!(request.starts_with(&format!(
        "GET /devtools/page/ABC HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n\
         Sec-WebSocket-Key: "
    )));
    assert!(request.ends_with("\r\nSec-WebSocket-Version: 13\r\n\r\n"));
}

#[test]
fn test_events_are_skipped_or_kept() {
    let answer = |msg: &Value| {
        let mut out = text(&json!({"method": "Page.loadEventFired", "params": {"timestamp": 1.5}}));
        out.extend(text(&json!({"id": 99, "result": {}})));
        out.extend(text(&json!({"id": msg["id"], "result": {"frameId": "F"}})));
        out
    };
    let (url, _server) = devtools(answer);
    let mut ws = WebSocket::new(&url).unwrap();
    assert_eq!(
        ws.call("Page.navigate", json!({"url": "about:blank"})).unwrap(),
        json!({"frameId": "F"})
    );
    assert!(ws.events.is_empty());
    ws.keep_events = true;
    ws.call("Page.navigate", json!({"url": "about:blank"})).unwrap();
    assert_eq!(
        ws.events,
        vec![json!({"method": "Page.loadEventFired", "params": {"timestamp": 1.5}})]
    );
}

#[test]
fn test_a_call_goes_to_the_session_set() {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let got = seen.clone();
    let (url, server) = devtools(move |msg| {
        got.lock().unwrap().push(msg.clone());
        text(&json!({"id": msg["id"], "result": {}}))
    });
    let mut ws = WebSocket::new(&url).unwrap();
    ws.session = Some("S1".into());
    ws.call("Page.enable", Value::Null).unwrap();
    ws.session = None;
    ws.call("Page.enable", Value::Null).unwrap();
    ws.close();
    let _ = server.join().unwrap();
    let sent = seen.lock().unwrap();
    assert_eq!(sent.len(), 2);
    assert_eq!(sent[0]["sessionId"], json!("S1"));
    assert!(sent[1].get("sessionId").is_none());
}

#[test]
fn test_an_error_answer_is_a_runtime_error_in_pythons_words() {
    let (url, _server) =
        devtools(|msg| text(&json!({"id": msg["id"], "error": {"code": -32601, "message": "'Nope.x' wasn't found"}})));
    let mut ws = WebSocket::new(&url).unwrap();
    assert_eq!(
        ws.call("Nope.x", Value::Null).unwrap_err(),
        Error::Runtime(r#"Nope.x: {'code': -32601, 'message': "'Nope.x' wasn't found"}"#.into())
    );
}

#[test]
fn test_a_call_without_a_result_gives_an_empty_one() {
    let (url, _server) = devtools(|msg| text(&json!({"id": msg["id"]})));
    let mut ws = WebSocket::new(&url).unwrap();
    assert_eq!(ws.call("Page.enable", Value::Null).unwrap(), json!({}));
}

#[test]
fn test_long_messages_fragments_and_control_frames() {
    let (url, _server) = devtools(|msg| {
        let value = "x".repeat(70_000);
        let whole = py::dumps(&json!({"id": msg["id"], "result": {"data": value}})).into_bytes();
        let (a, b) = whole.split_at(200);
        let (b, c) = b.split_at(65_600);
        let mut out = frame(0x1, false, a);
        out.extend(frame(0x9, true, b"ping")); // a control frame between fragments is passed over
        out.extend(frame(0x0, false, b));
        out.extend(frame(0x0, true, c));
        out
    });
    let mut ws = WebSocket::new(&url).unwrap();
    let result = ws.call("Page.captureScreenshot", json!({"format": "png"})).unwrap();
    assert_eq!(result["data"].as_str().unwrap().len(), 70_000);
    // a long message goes out with the 8-byte length too
    let (url, _server) =
        devtools(|msg| text(&json!({"id": msg["id"], "result": {"n": msg["params"]["e"].as_str().unwrap().len()}})));
    let mut ws = WebSocket::new(&url).unwrap();
    assert_eq!(
        ws.call("Runtime.evaluate", json!({"e": "y".repeat(70_000)})).unwrap(),
        json!({"n": 70_000})
    );
    assert_eq!(
        ws.call("Runtime.evaluate", json!({"e": "y".repeat(300)})).unwrap(),
        json!({"n": 300})
    );
}

#[test]
fn test_a_closed_connection_is_a_connection_error() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut b = [0u8; 1024];
        let _ = stream.read(&mut b);
        // the handshake, then the browser goes away (Browser.close does that)
        let _ = stream.write_all(b"HTTP/1.1 101 Switching Protocols\r\n\r\n");
    });
    let mut ws = WebSocket::new(&format!("ws://127.0.0.1:{port}/devtools/browser/x")).unwrap();
    assert_eq!(
        ws.recv().unwrap_err(),
        Error::Connection("DevTools closed the connection".into())
    );
}

#[test]
fn test_a_read_that_waits_too_long_is_a_timeout() {
    let (url, _server) = devtools(|_| Vec::new());
    let mut ws = WebSocket::with_timeout(&url, 0.3).unwrap();
    ws.send("{}").unwrap();
    // the stand-in sends nothing back: the read ends at the time limit, an OSError as Python's socket timeout
    let e = ws.recv().unwrap_err();
    assert_eq!(e, Error::Timeout("timed out".into()));
    assert!(e.is_os());
}

#[test]
fn test_a_refused_handshake_names_the_status_line() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut b = [0u8; 1024];
        let _ = stream.read(&mut b);
        let _ = stream.write_all(b"HTTP/1.1 400 Bad Request\r\nContent-Length: 0\r\n\r\n");
    });
    assert_eq!(
        WebSocket::new(&format!("ws://127.0.0.1:{port}/devtools/browser/x")).err(),
        Some(Error::Connection("HTTP/1.1 400 Bad Request".into()))
    );
}

#[test]
fn test_the_pump_keeps_the_events_that_come_while_a_call_waits() {
    let (url, _server) = devtools(|msg| {
        let mut out = text(&json!({"method": "Network.requestWillBeSent", "params": {"requestId": "1"}}));
        out.extend(text(&json!({"id": msg["id"], "result": {"ok": true}})));
        out
    });
    let mut pump = WebSocket::new(&url).unwrap().into_pump().unwrap();
    assert_eq!(
        pump.call("Network.enable", Value::Null, 5.0).unwrap(),
        json!({"ok": true})
    );
    pump.pump(0.1).unwrap();
    assert_eq!(pump.events.len(), 1);
    assert_eq!(pump.events[0]["method"], "Network.requestWillBeSent");
    pump.close();
}

#[test]
fn test_the_page_text_walks_shadow_roots() {
    assert!(TEXT_JS.starts_with("(() => { const out = []; const walk = (n) => {"));
    assert!(TEXT_JS.contains("if (n.shadowRoot) walk(n.shadowRoot);"));
    assert!(TEXT_JS.ends_with("walk(document.body); return out.join('\\n'); })()"));
}

#[test]
fn test_only_chrome_and_about_pages_are_checked() {
    let a = Options {
        browser: PathBuf::from("no-such-browser.exe"),
        work: PathBuf::from("no-such-folder"),
        page: "https://example.com/".into(),
        png: PathBuf::from("x.png"),
        text: None,
        start_wait: 1.0,
        settle: 0.0,
    };
    let (mut out, mut err) = (Vec::new(), Vec::new());
    assert_eq!(main(&a, &mut out, &mut err), 2);
    assert_eq!(
        String::from_utf8(err).unwrap(),
        "cdp: only chrome:// and about: pages are checked\n"
    );
    assert!(out.is_empty());
    assert!(!a.work.exists());
}

/// An address of another type ends as Python 3.12's WebSocket(url) ended (its words recorded); nothing connects.
#[test]
fn an_address_of_another_type_ends_as_python_ended() {
    let made = |v: Value| WebSocket::of_value(&v, 1.0).map(|_| ()).map_err(|e| e.line());
    let local = || Err("ValueError: only local DevTools endpoints are allowed".to_string());
    let decode = |t: &str| Err(format!("AttributeError: '{t}' object has no attribute 'decode'"));
    assert_eq!(made(json!(5)), decode("int"));
    assert_eq!(made(json!(null)), local());
    assert_eq!(made(json!(0)), local());
    assert_eq!(made(json!([])), local());
    assert_eq!(made(json!(["x"])), decode("list"));
    assert_eq!(made(json!({"a": 1})), decode("dict"));
    assert_eq!(made(json!(true)), decode("bool"));
    assert_eq!(made(json!(1.5)), decode("float"));
    assert_eq!(made(json!("")), local());
}

/// Replies of another shape end as Python 3.12 ended them (its words recorded).
#[test]
fn replies_of_another_shape_end_as_python_ended() {
    let shown = |r: crate::error::Result<Value>| r.map(|v| crate::py::compact(&v)).map_err(|e| e.line());
    assert_eq!(shown(evaluate_reply(json!({"result": {"value": 3}}))), Ok("3".into()));
    assert_eq!(shown(evaluate_reply(json!({"result": {}}))), Ok("null".into()));
    assert_eq!(
        shown(evaluate_reply(json!({"exceptionDetails": {"text": null}}))),
        Err("RuntimeError: the page threw: None ".into())
    );
    assert_eq!(
        shown(evaluate_reply(
            json!({"exceptionDetails": {"text": "Uncaught", "exception": {"description": "Error: x"}}})
        )),
        Err("RuntimeError: the page threw: Uncaught Error: x".into())
    );
    assert_eq!(
        shown(evaluate_reply(json!({"exceptionDetails": 5}))),
        Err("AttributeError: 'int' object has no attribute 'get'".into())
    );
    assert_eq!(
        shown(evaluate_reply(json!({"exceptionDetails": {"exception": null}}))),
        Err("AttributeError: 'NoneType' object has no attribute 'get'".into())
    );
    assert_eq!(
        shown(evaluate_reply(json!({"result": 5}))),
        Err("AttributeError: 'int' object has no attribute 'get'".into())
    );
    assert_eq!(
        shown(evaluate_reply(json!(["exceptionDetails"]))),
        Err("TypeError: list indices must be integers or slices, not str".into())
    );
    assert_eq!(
        shown(evaluate_reply(json!("x"))),
        Err("AttributeError: 'str' object has no attribute 'get'".into())
    );
    assert_eq!(
        shown(evaluate_reply(json!(7))),
        Err("TypeError: argument of type 'int' is not iterable".into())
    );
    assert_eq!(
        shown(reply_of("m", &json!({"error": "boom"}))),
        Err("RuntimeError: m: boom".into())
    );
    assert_eq!(
        shown(reply_of("m", &json!({"error": {"code": -1, "message": "m"}}))),
        Err("RuntimeError: m: {'code': -1, 'message': 'm'}".into())
    );
    assert_eq!(shown(reply_of("m", &json!({"result": [1]}))), Ok("[1]".into()));
    assert_eq!(shown(reply_of("m", &json!({}))), Ok("{}".into()));
    assert_eq!(
        shown(reply_of("m", &json!(["error"]))),
        Err("TypeError: list indices must be integers or slices, not str".into())
    );
    assert_eq!(
        shown(reply_of("m", &json!(["id"]))),
        Err("AttributeError: 'list' object has no attribute 'get'".into())
    );
    assert_eq!(
        shown(reply_of("m", &json!("id error"))),
        Err("TypeError: string indices must be integers, not 'str'".into())
    );
}

/// `WebSocket(target["webSocketDebuggerUrl"])` of targets of another shape ends as Python 3.12 ended it (its words
/// recorded); no connection is tried.
#[test]
fn targets_of_another_shape_end_as_python_ended() {
    let ended = |target: Value| WebSocket::of_target(&target, 1.0).err().map(|e| e.line());
    let cases = [
        (json!({}), "KeyError: 'webSocketDebuggerUrl'"),
        (
            json!([1]),
            "TypeError: list indices must be integers or slices, not str",
        ),
        (json!("x"), "TypeError: string indices must be integers, not 'str'"),
        (Value::Null, "TypeError: 'NoneType' object is not subscriptable"),
        (
            json!({"webSocketDebuggerUrl": ""}),
            "ValueError: only local DevTools endpoints are allowed",
        ),
        (
            json!({"webSocketDebuggerUrl": 5}),
            "AttributeError: 'int' object has no attribute 'decode'",
        ),
        (
            json!({"webSocketDebuggerUrl": "ws://example.com/x"}),
            "ValueError: only local DevTools endpoints are allowed",
        ),
    ];
    for (target, want) in cases {
        assert_eq!(ended(target), Some(want.to_string()));
    }
}
