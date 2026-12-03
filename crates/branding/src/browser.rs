// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The headless browser that rasterises the drawings: Edge on Windows 11, or Chromium or Thoron on Linux, with a
//! throwaway profile, so no real browser profile is touched.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use thoron_common::paths::resolve;
use thoron_common::paths::{as_uri, display};
use thoron_common::python::write_text;
use thoron_common::python::TempDir;

use crate::ico::png_size;

pub const BROWSER_CANDIDATES: [&str; 6] = [
    r"C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe",
    r"C:\Program Files\Microsoft\Edge\Application\msedge.exe",
    "/usr/bin/chromium",
    "/usr/bin/chromium-browser",
    "/usr/bin/google-chrome",
    "/usr/bin/thoron",
];
/// How long one screenshot may take.
pub const TIMEOUT: Duration = Duration::from_secs(120);

/// The first browser of BROWSER_CANDIDATES this PC has.
pub fn find_browser() -> Result<PathBuf, String> {
    BROWSER_CANDIDATES
        .iter()
        .map(PathBuf::from)
        .find(|candidate| candidate.is_file())
        .ok_or_else(|| "no headless-capable Chromium-family browser found; pass --browser".to_string())
}

/// The browser run with `args`; an error when it fails or takes longer than TIMEOUT (it is stopped then).
pub fn run(browser: &Path, args: &[String]) -> Result<(), String> {
    let mut child = Command::new(browser)
        .args(args)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("{}: {e}", display(browser)))?;
    let started = Instant::now();
    loop {
        if let Some(status) = child.try_wait().map_err(|e| e.to_string())? {
            if status.success() {
                return Ok(());
            }
            let code = status.code().map_or("a signal".to_string(), |c| c.to_string());
            return Err(format!("{} returned non-zero exit status {code}", display(browser)));
        }
        if started.elapsed() > TIMEOUT {
            let _ = child.kill();
            let _ = child.wait();
            return Err(format!(
                "{} timed out after {} seconds",
                display(browser),
                TIMEOUT.as_secs()
            ));
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// A temporary folder for one screenshot: its page and the browser's throwaway profile.
pub fn scratch(prefix: &str) -> Result<TempDir, String> {
    TempDir::new(prefix).map_err(|e| e.to_string())
}

/// `image` (a file) shown at `width` x `height` on an otherwise empty, transparent page `page_name` in `tmp`, saved
/// as `out_png`; the browser's profile is `tmp`'s too.
pub fn screenshot(
    tmp: &TempDir,
    image: &Path,
    (width, height): (i64, i64),
    out_png: &Path,
    browser: &Path,
    page_name: &str,
) -> Result<(), String> {
    let page = tmp.path().join(page_name);
    let html = format!(
        "<!doctype html><html><body style='margin:0;background:transparent;overflow:hidden'><img src='{}' \
         width='{width}' height='{height}' style='display:block'></body></html>",
        as_uri(image)
    );
    write_text(&page, &html).map_err(|e| e.to_string())?;
    let args = vec![
        "--headless".to_string(),
        "--disable-gpu".to_string(),
        "--hide-scrollbars".to_string(),
        "--no-first-run".to_string(),
        "--force-device-scale-factor=1".to_string(),
        "--default-background-color=00000000".to_string(),
        format!("--user-data-dir={}", display(&tmp.path().join("profile"))),
        format!("--window-size={width},{height}"),
        format!("--screenshot={}", display(&resolve(out_png))),
        as_uri(&page),
    ];
    run(browser, &args)
}

/// The size of the PNG at `path`.
pub fn png_file_size(path: &Path) -> Result<(u32, u32), String> {
    png_size(&fs::read(path).map_err(|e| format!("{}: {e}", display(path)))?)
}
