// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! Stand-in browser for the Manifest V2 check's tests (tools/build/tests/fake_mv2_browser.py).
//!
//! It reads the same switches a real browser gets and the attempt count from the test page. Without
//! --load-extension it behaves like a browser with no blocker: every ad request reaches the server and
//! the ad element stays visible. With --load-extension it behaves like a working blocker. A file named
//! BROKEN in the extension folder makes it behave as if the extension never ran; a file named SLOW
//! lets the first half of the attempts through, like a blocker that is still starting.

#[path = "../tests/support/http.rs"]
mod http_client;

use regex::Regex;
use std::path::PathBuf;
use thoron_browser_checks::value::{dumps_compact, Value};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "--no-sandbox") {
        std::process::exit(3);
    }
    let rules = args
        .iter()
        .find(|a| a.starts_with("--host-resolver-rules="))
        .expect("host-resolver rules");
    let port: u16 = Regex::new(r"127\.0\.0\.1:(\d+)")
        .unwrap()
        .captures(rules)
        .expect("a local port")[1]
        .parse()
        .expect("a port number");
    // the test page's host name is mapped to the local server, as the host-resolver rules say
    let last = args.last().expect("the page's address");
    let page_url = Regex::new(r"^http://[^/]+")
        .unwrap()
        .replace(last, format!("http://127.0.0.1:{port}"));
    let page = String::from_utf8(http_client::get(&page_url).expect("the page loads")).expect("the page is UTF-8");
    let attempts: i64 = Regex::new(r"const ATTEMPTS = (\d+);")
        .unwrap()
        .captures(&page)
        .expect("ATTEMPTS")[1]
        .parse()
        .expect("a number");
    let ext = args
        .iter()
        .find_map(|a| a.strip_prefix("--load-extension="))
        .map(PathBuf::from);
    let blocking = ext.as_ref().is_some_and(|ext| !ext.join("BROKEN").exists());
    let slow = blocking && ext.as_ref().is_some_and(|ext| ext.join("SLOW").exists());
    let mut loaded = 0;
    for n in 0..attempts {
        if !blocking || (slow && n < attempts / 2) {
            http_client::get(&format!("http://127.0.0.1:{port}/pagead/js/adsbygoogle.js?n={n}")).expect("an ad loads");
            loaded += 1;
        }
    }
    let mut result = Value::Map(Vec::new());
    result.set("attempts", Value::from(attempts));
    result.set("loaded", Value::from(loaded));
    result.set("stand_ins", Value::from(0i64));
    result.set("errors", Value::from(attempts - loaded));
    result.set("frame", Value::from(true));
    result.set("ad_element_hidden", Value::from(blocking));
    println!(
        "<html><body><pre id=\"thoron-mv2-result\">{}</pre></body></html>",
        dumps_compact(&result)
    );
}
