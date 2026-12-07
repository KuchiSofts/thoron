// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The parts of `thoron-qa-adblock-engine adblock-syntax-check` (native ad blocking, the rest of the filter syntax,
//! ROADMAP P5.22) that other checks use: the headless browser with the test hosts mapped to the local server and the
//! native engine on or off, a page opened exactly as written, a value read from the page, and a 1x1 GIF.
//! Its rule cases (`cases()`) belong to the check itself and move with it.

use std::path::Path;

use thoron_common::pyjson::{json, Value};

use crate::adblock_cosmetic_check::NO_HTTPS_FIRST;
use crate::adblock_site_switch_check::open;
use crate::bench;
use crate::cdp::WebSocket;
use crate::error::{Error, Result};
use crate::process::Process;
use crate::py;

/// A transparent 1x1 GIF.
pub const GIF: &[u8] = &[
    0x47, 0x49, 0x46, 0x38, 0x39, 0x61, 0x01, 0x00, 0x01, 0x00, 0x80, 0x00, 0x00, 0x00, 0x00, 0x00, 0xff, 0xff, 0xff,
    0x21, 0xf9, 0x04, 0x01, 0x00, 0x00, 0x00, 0x00, 0x2c, 0x00, 0x00, 0x00, 0x00, 0x01, 0x00, 0x01, 0x00, 0x00, 0x02,
    0x02, 0x44, 0x01, 0x00, 0x3b,
];

/// `_evaluate()`: `expression` evaluated in the page, its value (None when it has none); an
/// [`Error::Runtime`] when the page throws.
pub fn evaluate(ws: &mut WebSocket, expression: &str) -> Result<Value> {
    ws.evaluate(expression)
}

/// The command line [`launch`] starts.
pub fn launch_command(
    browser: &Path,
    profile: &Path,
    port: u16,
    names: &[&str],
    native: bool,
    enable: &[&str],
) -> Vec<String> {
    // The test pages are plain http, and the browser would first try https for a top-level visit: both features
    // that do that are switched off.
    let mapping: Vec<String> = names
        .iter()
        .map(|name| format!("MAP {name} 127.0.0.1:{port}"))
        .collect();
    let mut args = vec![
        browser.display().to_string(),
        "--headless=new".into(),
        format!("--user-data-dir={}", profile.display()),
        "--no-first-run".into(),
        "--no-default-browser-check".into(),
        "--disable-default-apps".into(),
        "--disable-background-networking".into(),
        "--disable-component-update".into(),
        // the native engine is on by default (P5.24): a run without it turns it off
        format!(
            "--disable-features={NO_HTTPS_FIRST}{}",
            if native { "" } else { ",ThoronNativeAdblock" }
        ),
        format!(
            "--host-resolver-rules={}, MAP * ~NOTFOUND, EXCLUDE 127.0.0.1",
            mapping.join(", ")
        ),
        "--remote-debugging-address=127.0.0.1".into(),
        "--remote-debugging-port=0".into(),
    ];
    let mut features: Vec<&str> = enable.to_vec();
    if native {
        features.push("ThoronNativeAdblock");
    }
    if !features.is_empty() {
        // one switch: of several, the browser reads only the last
        args.push(format!("--enable-features={}", features.join(",")));
    }
    args.push("about:blank".into());
    args
}

/// `_launch()`: the browser headless on `profile`, the hosts `names` sent to the local server on `port` and
/// every other name unresolved, the native engine on when `native`, the features `enable` on.
pub fn launch(
    browser: &Path,
    profile: &Path,
    port: u16,
    names: &[&str],
    native: bool,
    enable: &[&str],
) -> Result<Process> {
    bench::spawn(
        &launch_command(browser, profile, port, names, native, enable),
        !cfg!(windows),
    )
}

/// `_navigate()`: `url` opened exactly as written (its query included) in a new tab.
pub fn navigate(port: u16, url: &str) -> Result<()> {
    let target = open(port, "about:blank")?;
    let ws_url = target
        .get("webSocketDebuggerUrl")
        .map(py::str)
        .ok_or_else(|| Error::key("webSocketDebuggerUrl"))?;
    let mut ws = WebSocket::new(&ws_url)?;
    let result = ws.call("Page.navigate", json!({"url": url}));
    ws.close();
    result.map(|_| ())
}
