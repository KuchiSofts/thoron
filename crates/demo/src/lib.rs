// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! Thoron's demo recordings: the animated pictures in the README and the wiki, made again from a build.
//!
//! A test browser runs with a window of its own, off the screen and on a new, empty profile; it is never the
//! person's browser or profile. Its pages come from a local server: a made-up news site (news.example) and the ad
//! hosts it calls, answered here with made-up ads, so nothing leaves the PC and every name on the pages is
//! invented. The browser is worked as a person works it: its buttons are found with Windows UI Automation and get
//! the messages a click sends (the real mouse is never moved), and its pages get mouse events through DevTools.
//! Each frame is the browser's own windows printed by themselves (PrintWindow): nothing else on the screen can be
//! in a picture. A pointer is drawn where the clicks go, and ffmpeg makes the GIF with a palette of its own.
//!
//! ```text
//! thoron-demo --browser <out>\thoron.exe --scene adblock --out docs/media
//!     [--work <scratch dir>] [--keep-frames]
//! ```
//!
//! Scenes: adblock (the shield, its menu, blocking off and on for a site); shots (still pictures: Thoron
//! adblock's dashboard and its filter lists); mail (Thoron M-Notifier: a mailbox's unread mail in the toolbar and
//! its menu, and a new message coming in; the mail server is a local stand-in with a made-up mailbox).
//!
//! The port of the Python demo recorder and its ads; the made-up page itself stays in
//! tools/docs/demo/site/article.html (built into the program).

use std::io::Write;
use std::path::{Path, PathBuf};

use thoron_qa::{files, Error, Result};

pub mod ads;
pub mod raster;
pub mod record;
#[cfg(windows)]
pub mod scenes;
pub mod site;
pub mod text;

#[cfg(test)]
mod tests;

/// The program's help: the module's docstring.
pub const DOC: &str = "\
Thoron's demo recordings: the animated pictures in the README and the wiki, made again from a build.

A test browser runs with a window of its own, off the screen and on a new, empty profile; it is never the
person's browser or profile. Its pages come from a local server: a made-up news site (news.example) and the ad
hosts it calls, answered here with made-up ads, so nothing leaves the PC and every name on the pages is
invented. The browser is worked as a person works it: its buttons are found with Windows UI Automation and get
the messages a click sends (the real mouse is never moved), and its pages get mouse events through DevTools.
Each frame is the browser's own windows printed by themselves (PrintWindow): nothing else on the screen can be
in a picture. A pointer is drawn where the clicks go, and ffmpeg makes the GIF with a palette of its own.

    thoron-demo --browser <out>\\thoron.exe --scene adblock --out docs/media
        [--work <scratch dir>] [--keep-frames]

Scenes: adblock (the shield, its menu, blocking off and on for a site); shots (still pictures: Thoron
adblock's dashboard and its filter lists); mail (Thoron M-Notifier: a mailbox's
unread mail in the toolbar and its menu, and a new message coming in; the mail server is a local stand-in with
a made-up mailbox).
";

/// The scenes `--scene` takes.
pub const SCENES: [&str; 4] = ["probe", "adblock", "mail", "shots"];

/// The made-up news site.
pub const NEWS: &str = "news.example";
/// The real ad hosts the page calls (the browser is told they are the local server).
pub const AD_HOSTS: [&str; 7] = [
    "ib.adnxs.com",
    "acdn.adnxs.com",
    "ads.pubmatic.com",
    "track.adform.net",
    "static.criteo.com",
    "px.moatads.com",
    "s.amazon-adsystem.com",
];
/// The browser's window, in device-independent pixels: tall enough for its menus.
pub const WINDOW: (u32, u32) = (1100, 800);
/// Drawn at twice that, then made smaller: sharp text.
pub const SCALE: u32 = 2;
/// The window's width in the GIF.
pub const FRAME_W: usize = 1000;
/// The plain border around the window in the GIF.
pub const PAD: usize = 24;
/// Light violet, the colour around the window.
pub const BACKDROP: (u8, u8, u8) = (238, 234, 246);
pub const FPS: u32 = 15;

/// The made-up news page (`SITE / "article.html"`).
pub const ARTICLE: &[u8] = include_bytes!("../../../tools/docs/demo/site/article.html");

/// The demo mailbox: every name and address is made up (example.com and its kind are reserved for this).
pub const MAIL_USER: &str = "alex@example.com";
pub const MAIL_PASSWORD: &str = "demo-only-app-password";
pub const SEEN: (&str, &str) = ("Example News <letters@example.org>", "This week in cities");
pub const MAIL: [(&str, &str); 3] = [
    ("Maya Chen <maya@example.com>", "Lunch on Friday?"),
    ("Lakeside Rail <tickets@example.net>", "Your tickets for Saturday"),
    ("Build server <ci@example.org>", "Nightly build passed"),
];
pub const NEW_MAIL: (&str, &str) = ("Jordan Lee <jordan@example.com>", "Photos from the weekend");

/// `str(pathlib.Path(path))`: the separators made this system's, empty and `.` parts left out.
pub fn pure_path(path: &Path) -> String {
    let text = path.to_string_lossy();
    let sep = if cfg!(windows) { '\\' } else { '/' };
    let text = if cfg!(windows) {
        text.replace('/', "\\")
    } else {
        text.into_owned()
    };
    // a drive (C:) and a root stay as they are; \\server\share too
    let (drive, rest) = if cfg!(windows) && text.len() >= 2 && text.as_bytes()[1] == b':' {
        text.split_at(2)
    } else {
        ("", text.as_str())
    };
    let root = if rest.starts_with("\\\\") && cfg!(windows) {
        "\\\\"
    } else if rest.starts_with(sep) {
        if sep == '\\' {
            "\\"
        } else {
            "/"
        }
    } else {
        ""
    };
    let parts: Vec<&str> = rest.split(sep).filter(|p| !p.is_empty() && *p != ".").collect();
    let out = format!("{drive}{root}{}", parts.join(&sep.to_string()));
    if out.is_empty() {
        ".".into()
    } else {
        out
    }
}

/// `launch(...)`'s command line: the browser on `profile`, its window off the screen at a device scale of 2,
/// every demo name sent to the local server on `port` whose certificate's key hash is `spki`, DevTools on a free
/// port, then `extra` and the page.
pub fn launch_args(browser: &str, profile: &str, port: u16, spki: &str, url: &str, extra: &[String]) -> Vec<String> {
    let hosts: Vec<String> = std::iter::once(NEWS)
        .chain(AD_HOSTS)
        .map(|h| format!("MAP {h} 127.0.0.1:{port}"))
        .collect();
    let hosts = hosts.join(", ");
    // --test-type: no bar about the switches below, which only a test uses
    let mut args = vec![
        browser.to_string(),
        format!("--user-data-dir={profile}"),
        "--no-first-run".into(),
        "--no-default-browser-check".into(),
        "--test-type".into(),
        format!("--ignore-certificate-errors-spki-list={spki}"),
        "--disable-default-apps".into(),
        "--disable-background-networking".into(),
        "--disable-component-update".into(),
        "--disable-features=CalculateNativeWinOcclusion".into(),
        "--enable-features=ThoronNativeAdblock".into(),
        "--disable-backgrounding-occluded-windows".into(),
        format!("--host-resolver-rules={hosts}, MAP * ~NOTFOUND, EXCLUDE 127.0.0.1"),
        "--lang=en-US".into(),
        "--accept-lang=en-US,en".into(),
        format!("--force-device-scale-factor={SCALE}"),
        // off the screen: a recording needs a real window, not the person's screen
        "--window-position=-4000,-4000".into(),
        format!("--window-size={},{}", WINDOW.0, WINDOW.1),
        "--hide-crash-restore-bubble".into(),
        "--disable-session-crashed-bubble".into(),
        "--remote-debugging-address=127.0.0.1".into(),
        "--remote-debugging-port=0".into(),
    ];
    args.extend(extra.iter().cloned());
    args.push(url.to_string());
    args
}

/// The command line, as read.
#[derive(Clone, Debug, PartialEq)]
pub struct Options {
    pub browser: PathBuf,
    pub scene: String,
    pub out: PathBuf,
    pub work: Option<PathBuf>,
    pub keep_frames: bool,
}

/// `main(argv)` once the command line is read: the scene recorded into `--out` from a scratch folder of its own
/// (removed at the end unless `--keep-frames`); what it says goes to `out`.
pub fn run(a: &Options, out: &mut dyn Write) -> Result<()> {
    if !cfg!(windows) {
        return Err(Error::Os("the demo recorder runs on Windows only".into()));
    }
    mkdir_parents(&a.out).map_err(|(e, path)| os_failure(&e, &path))?;
    let dir = a.work.clone().unwrap_or_else(std::env::temp_dir);
    let work = thoron_common::python::try_mkdtemp("demo-", Some(&dir)).map_err(|(e, path)| os_failure(&e, &path))?;
    let result = record_scene(a, &work, out);
    if !a.keep_frames {
        files::rmtree(&work);
    }
    result
}

/// `Path.mkdir(parents=True, exist_ok=True)`: the folder and the ones it is in; on a failure, the folder Python's
/// error names.
pub fn mkdir_parents(path: &Path) -> std::result::Result<(), (std::io::Error, PathBuf)> {
    match std::fs::create_dir(path) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            let parent = path.parent().filter(|p| !p.as_os_str().is_empty() && *p != path);
            let Some(parent) = parent else {
                return Err((e, path.to_path_buf()));
            };
            mkdir_parents(parent)?;
            match std::fs::create_dir(path) {
                Err(e) if !path.is_dir() => Err((e, path.to_path_buf())),
                _ => Ok(()),
            }
        }
        Err(_) if path.is_dir() => Ok(()),
        Err(e) => Err((e, path.to_path_buf())),
    }
}

/// The OSError Python's `os` functions raise for `error` on `path` (`[WinError 3] ...: 'path'`).
fn os_failure(error: &std::io::Error, path: &Path) -> Error {
    Error::Os(thoron_common::python::os_error(error, &pure_path(path)).message)
}

/// The class Python gives an error, as the last line of its traceback starts: an OSError with a code of the
/// system becomes its subclass (FileNotFoundError for `[WinError 2]` or `[Errno 2]`, FileExistsError, ...).
pub fn class_of(error: &Error) -> &'static str {
    if let Error::Connection(text) = error {
        return connection_class(text);
    }
    if let Error::Os(text) = error {
        if text.starts_with("<urlopen error ") {
            return "urllib.error.URLError";
        }
        let code = |prefix: &str| {
            text.strip_prefix(prefix)
                .and_then(|rest| rest.split(']').next())
                .and_then(|n| n.parse::<i32>().ok())
        };
        if let Some(code) = code("[WinError ") {
            return thoron_common::python::os_error(&std::io::Error::from_raw_os_error(code), "").class;
        }
        if let Some(errno) = code("[Errno ") {
            return thoron_common::python::os_error_class(errno);
        }
    }
    error.kind()
}

/// The ConnectionError subclass Python makes from the code of the system in `text` (`[WinError 10061] ...`).
pub fn connection_class(text: &str) -> &'static str {
    let code = text
        .strip_prefix("[WinError ")
        .or_else(|| text.strip_prefix("[Errno "))
        .and_then(|rest| rest.split(']').next())
        .and_then(|n| n.parse::<i32>().ok());
    match code {
        Some(10061 | 111) => "ConnectionRefusedError",
        Some(10054 | 104) => "ConnectionResetError",
        Some(10053 | 103) => "ConnectionAbortedError",
        Some(32) => "BrokenPipeError",
        _ => "ConnectionError",
    }
}

#[cfg(windows)]
fn record_scene(a: &Options, work: &Path, out: &mut dyn Write) -> Result<()> {
    thoron_qa::win::dpi_aware();
    match a.scene.as_str() {
        "probe" => scenes::probe(&a.browser, work, &a.out),
        "adblock" => scenes::adblock(&a.browser, work, &a.out.join("thoron-adblock.gif"), a.keep_frames, out),
        "shots" => {
            for made in scenes::shots(&a.browser, work, &a.out)? {
                let _ = writeln!(out, "wrote {}", pure_path(&made));
            }
            Ok(())
        }
        "mail" => scenes::mail(
            &a.browser,
            work,
            &a.out.join("thoron-m-notifier.gif"),
            a.keep_frames,
            out,
        ),
        _ => Ok(()),
    }
}

#[cfg(not(windows))]
fn record_scene(_a: &Options, _work: &Path, _out: &mut dyn Write) -> Result<()> {
    Err(Error::Os("the demo recorder runs on Windows only".into()))
}
