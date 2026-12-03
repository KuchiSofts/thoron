// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The parts of tools/build/mv2_check.py (the Manifest V2 ad blocking check, ROADMAP P1.8) that the per-site
//! switch check uses: the ad host, the local test page that asks it for an ad script again and again and reports
//! what became of each request, and the server that serves the page and writes down which ad requests arrive.
//! (tools/build/mv2_check.py itself is ported in its own crate; this copy goes when the two meet.)

use std::sync::{Arc, Mutex};

use serde_json::Value;
use thoron_qa::adblock_syntax_check::GIF;
use thoron_qa::error::Result;
use thoron_qa::http::{Protocol, Responder, Server};
use thoron_qa::py;

use crate::common;

/// EasyList: ||pagead2.googlesyndication.com^
pub const AD_HOST: &str = "pagead2.googlesyndication.com";
pub const ATTEMPTS: i64 = 10;
pub const INTERVAL_MS: i64 = 2000;
pub const FRAME_FALLBACK_MS: i64 = 14000;
pub const HOLD_MS: i64 = 26000;

/// The ad script our server returns sets window.__thoronAd; a blocker's stand-in script does not. The ad element
/// lives in a frame that is added only once blocking is seen (or after a fallback delay), so the blocker is
/// running when the frame's content scripts are injected.
const PAGE: &str = r#"<!doctype html>
<meta charset="utf-8"><title>Thoron MV2 check</title>
<pre id="thoron-mv2-result"></pre>
<script>
const ATTEMPTS = %(attempts)d;
const r = {attempts: 0, loaded: 0, stand_ins: 0, errors: 0, frame: false, ad_element_hidden: false};
let frame = null;
function publish() {
  const doc = frame && frame.contentDocument;
  const el = doc && doc.getElementById('ad_banner');
  if (el) {
    r.frame = true;
    r.ad_element_hidden = el.offsetHeight === 0 || frame.contentWindow.getComputedStyle(el).display === 'none';
  }
  document.getElementById('thoron-mv2-result').textContent = JSON.stringify(r);
  fetch('/result', {method: 'POST', body: JSON.stringify(r), keepalive: true}).catch(() => {});
}
function addFrame() {
  if (frame) return;
  frame = document.createElement('iframe');
  frame.src = '/frame.html';
  frame.onload = () => setTimeout(publish, 1000);
  document.body.appendChild(frame);
}
let n = 0;
const timer = setInterval(() => {
  window.__thoronAd = 0;
  const s = document.createElement('script');
  s.src = 'http://%(host)s/pagead/js/adsbygoogle.js?n=' + n++;
  s.onload = () => {
    if (window.__thoronAd === 1) { r.loaded++; } else { r.stand_ins++; setTimeout(addFrame, 1000); }
    publish();
  };
  s.onerror = () => { r.errors++; setTimeout(addFrame, 1000); publish(); };
  r.attempts++;
  document.head.appendChild(s);
  if (n >= ATTEMPTS) clearInterval(timer);
}, %(interval)d);
setTimeout(addFrame, %(fallback)d);
addEventListener('load', publish);
publish();
</script>
<img src="/hold?ms=%(hold)d" alt="">
"#;

pub const FRAME: &str = r#"<!doctype html>
<meta charset="utf-8"><div class="ad_banner" id="ad_banner" style="height:40px">ad</div>
"#;

/// The test page, with the ad host and the timings filled in.
pub fn page() -> String {
    PAGE.replace("%(host)s", AD_HOST)
        .replace("%(attempts)d", &ATTEMPTS.to_string())
        .replace("%(interval)d", &INTERVAL_MS.to_string())
        .replace("%(fallback)d", &FRAME_FALLBACK_MS.to_string())
        .replace("%(hold)d", &HOLD_MS.to_string())
}

#[derive(Default)]
struct Seen {
    ad_hits: Vec<i64>,
    posted: Option<Value>,
}

/// `TestServer`: the local server for the test page; records which ad requests actually arrive.
pub struct TestServer {
    server: Server,
    seen: Arc<Mutex<Seen>>,
}

fn send(reply: &mut Responder, code: u16, ctype: &str, body: &[u8]) {
    reply.send_response(code);
    reply.send_header("Content-Type", ctype);
    reply.send_header("Content-Length", &body.len().to_string());
    reply.send_header("Cache-Control", "no-store");
    if reply.end_headers().is_ok() {
        let _ = reply.write(body);
    }
}

impl TestServer {
    pub fn start() -> Result<TestServer> {
        let seen = Arc::new(Mutex::new(Seen::default()));
        let shared = seen.clone();
        let server = Server::start_methods(Protocol::Http10, &["GET", "POST"], move |request, reply| {
            let lock = || shared.lock().unwrap_or_else(|e| e.into_inner());
            if request.method == "POST" {
                let length = common::content_length(request);
                if request.path != "/result" || length > 65536 {
                    send(reply, if length > 65536 { 413 } else { 404 }, "text/plain", b"refused");
                    return;
                }
                let Some(data) = common::posted_json(request) else {
                    send(reply, 400, "text/plain", b"bad result");
                    return;
                };
                if data.is_object() {
                    lock().posted = Some(data);
                }
                send(reply, 200, "text/plain", b"ok");
                return;
            }
            let (path, query) = common::urlsplit(&request.path);
            match path.as_str() {
                "/test.html" => send(reply, 200, "text/html; charset=utf-8", page().as_bytes()),
                "/frame.html" => send(reply, 200, "text/html; charset=utf-8", FRAME.as_bytes()),
                "/pagead/js/adsbygoogle.js" => {
                    let n = common::query_value(&query, "n").unwrap_or_else(|| "-1".into());
                    // a number that is not one ends the request unanswered, as Python's error does
                    let Some(n) = py::int(&n) else { return };
                    lock().ad_hits.push(n);
                    send(reply, 200, "text/javascript", b"window.__thoronAd = 1;");
                }
                "/hold" => {
                    let ms = common::query_value(&query, "ms").unwrap_or_else(|| "0".into());
                    let Some(ms) = py::int(&ms) else { return };
                    py::sleep(ms.min(60000) as f64 / 1000.0);
                    send(reply, 200, "image/gif", GIF);
                }
                _ => send(reply, 404, "text/plain", b"not found"),
            }
        })?;
        Ok(TestServer { server, seen })
    }

    pub fn port(&self) -> u16 {
        self.server.port()
    }

    /// The page's latest result.
    pub fn posted(&self) -> Option<Value> {
        self.seen.lock().unwrap_or_else(|e| e.into_inner()).posted.clone()
    }

    /// How many ad requests arrived.
    pub fn ad_requests(&self) -> usize {
        self.seen.lock().unwrap_or_else(|e| e.into_inner()).ad_hits.len()
    }
}
