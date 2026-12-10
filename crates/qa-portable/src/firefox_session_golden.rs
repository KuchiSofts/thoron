// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

#![doc = include_str!("doc/firefox_session_golden.txt")]

use std::fs;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

use thoron_common::pyjson::Style;
use thoron_common::pyjson::{json, Value};
use thoron_qa::error::{Error, Result};
use thoron_qa::process::Process;
use thoron_qa::{files, py};

use crate::scripts;
use crate::session_golden as golden;
use crate::util;

pub const DEFAULT_FIREFOX: &str = "C:\\Program Files\\Mozilla Firefox\\firefox.exe";
/// The discard port: nothing answers on it.
pub const DEAD_PROXY_PORT: i64 = 9;

/// The profile's settings: every connection except to 127.0.0.1 goes to a proxy that is not there; nothing
/// reported, checked or shown at a first start; the session written at the end, with nothing left out of it.
pub fn prefs() -> Vec<(&'static str, Value)> {
    vec![
        // every connection except to 127.0.0.1 goes to a proxy that is not there
        ("network.proxy.type", json!(1)),
        ("network.proxy.http", json!("127.0.0.1")),
        ("network.proxy.http_port", json!(DEAD_PROXY_PORT)),
        ("network.proxy.ssl", json!("127.0.0.1")),
        ("network.proxy.ssl_port", json!(DEAD_PROXY_PORT)),
        ("network.proxy.socks", json!("127.0.0.1")),
        ("network.proxy.socks_port", json!(DEAD_PROXY_PORT)),
        ("network.proxy.no_proxies_on", json!("127.0.0.1")),
        ("network.proxy.allow_hijacking_localhost", json!(false)),
        ("network.dns.disableIPv6", json!(true)),
        ("network.trr.mode", json!(5)),
        // nothing reported, checked or shown at a first start
        ("datareporting.policy.dataSubmissionEnabled", json!(false)),
        ("datareporting.healthreport.uploadEnabled", json!(false)),
        ("toolkit.telemetry.enabled", json!(false)),
        ("toolkit.telemetry.reportingpolicy.firstRun", json!(false)),
        ("app.update.disabledForTesting", json!(true)),
        ("app.normandy.enabled", json!(false)),
        ("browser.safebrowsing.malware.enabled", json!(false)),
        ("browser.safebrowsing.phishing.enabled", json!(false)),
        ("browser.shell.checkDefaultBrowser", json!(false)),
        ("browser.startup.page", json!(0)),
        ("browser.startup.homepage", json!("about:blank")),
        ("browser.startup.homepage_override.mstone", json!("ignore")),
        ("browser.newtabpage.enabled", json!(false)),
        ("browser.aboutwelcome.enabled", json!(false)),
        ("browser.tabs.warnOnClose", json!(false)),
        ("browser.tabs.groups.enabled", json!(true)),
        // the session is written at the end, and nothing is left out of it
        ("browser.sessionstore.resume_from_crash", json!(true)),
        ("browser.sessionstore.privacy_level", json!(0)),
    ]
}

/// The profile's `user.js` with Marionette on `port`.
pub fn user_js(port: u16) -> String {
    let mut all = prefs();
    all.push(("marionette.port", json!(port)));
    all.iter()
        .map(|(k, v)| format!("user_pref({}, {});\n", py::dumps(&json!(k)), py::dumps(v)))
        .collect()
}

pub fn free_port() -> Result<u16> {
    // with socket.socket() as s: s.bind(("127.0.0.1", 0)); return s.getsockname()[1]
    Ok(thoron_common::net::bound_port(SocketAddr::from(([127, 0, 0, 1], 0)))?)
}

/// Firefox's remote protocol: `<length>:<json>` messages, commands `[0, id, name, parameters]`.
pub struct Marionette {
    sock: TcpStream,
    buffer: Vec<u8>,
    next_id: i64,
    pub hello: Value,
}

impl Marionette {
    pub fn new(port: u16, limit: f64) -> Result<Marionette> {
        let end = py::monotonic() + limit;
        let address = SocketAddr::from(([127, 0, 0, 1], port));
        let sock = loop {
            match TcpStream::connect_timeout(&address, Duration::from_secs(5)) {
                Ok(sock) => break sock,
                Err(_) => {
                    if py::monotonic() > end {
                        return Err(Error::Runtime("Firefox's remote protocol did not answer".into()));
                    }
                    py::sleep(0.5);
                }
            }
        };
        sock.set_read_timeout(Some(Duration::from_secs(180)))?;
        sock.set_write_timeout(Some(Duration::from_secs(180)))?;
        let mut m = Marionette {
            sock,
            buffer: Vec::new(),
            next_id: 0,
            hello: Value::Null,
        };
        m.hello = m.read()?;
        Ok(m)
    }

    fn more(&mut self) -> Result<()> {
        let mut chunk = vec![0u8; 65536];
        let n = self.sock.read(&mut chunk)?;
        if n == 0 {
            return Err(Error::Runtime("Firefox closed its remote protocol".into()));
        }
        self.buffer.extend_from_slice(&chunk[..n]);
        Ok(())
    }

    fn read(&mut self) -> Result<Value> {
        while !self.buffer.contains(&b':') {
            self.more()?;
        }
        let colon = self.buffer.iter().position(|b| *b == b':').unwrap_or(0);
        let length = String::from_utf8_lossy(&self.buffer[..colon]).into_owned();
        let size = py::int(&length).and_then(|n| usize::try_from(n).ok()).ok_or_else(|| {
            Error::Value(format!(
                "invalid literal for int() with base 10: {}",
                py::repr(&json!(length))
            ))
        })?;
        self.buffer.drain(..=colon);
        while self.buffer.len() < size {
            self.more()?;
        }
        let body: Vec<u8> = self.buffer.drain(..size).collect();
        py::loads_bytes(&body)
    }

    pub fn call(&mut self, name: &str, params: Value) -> Result<Value> {
        self.next_id += 1;
        let params = if params.is_null() { json!({}) } else { params };
        let body = py::dumps(&json!([0, self.next_id, name, params]));
        self.sock.write_all(format!("{}:{body}", body.len()).as_bytes())?;
        loop {
            let reply = self.read()?;
            let Some(items) = reply.as_array() else { continue };
            if items.len() >= 2 && py::eq(&items[0], &json!(1)) && py::eq(&items[1], &json!(self.next_id)) {
                let error = items.get(2).cloned().unwrap_or(Value::Null);
                if py::truthy(&error) {
                    // `reply[2].get('error')`, `reply[2].get('message')`: Python's get on what Firefox gave
                    return Err(Error::Runtime(format!(
                        "{name}: {}: {}",
                        py::str_of(py::get_of(&error, "error")?),
                        py::str_of(py::get_of(&error, "message")?)
                    )));
                }
                return items
                    .get(3)
                    .cloned()
                    .ok_or_else(|| Error::Index("list index out of range".into()));
            }
        }
    }

    pub fn close(self) {
        let _ = self.sock.shutdown(std::net::Shutdown::Both);
    }
}

/// What `build` made: what the script built, and the reading of the file Firefox wrote.
pub struct Built {
    pub built: Value,
    pub reading: Value,
}

pub fn build(firefox: &Path, work: &Path, out: &Path) -> Result<Built> {
    let profile = files::mkdtemp("firefox-golden-", work)?;
    let mut proc: Option<Process> = None;
    let made = (|| -> Result<Built> {
        let port = free_port()?;
        files::write_text(&profile.join("user.js"), &user_js(port))?;
        let server = golden::PageServer::start(0)?;
        let ran = (|| -> Result<Value> {
            // Firefox's chrome code (where tabs, groups and windows are made) needs system access
            let mut command = Command::new(firefox);
            command
                .args(["-headless", "-no-remote", "-profile"])
                .arg(&profile)
                .args(["-marionette", "-remote-allow-system-access"])
                .env("MOZ_REMOTE_ALLOW_SYSTEM_ACCESS", "1")
                .stdout(Stdio::null())
                .stderr(Stdio::null());
            proc = Some(Process::spawn(&mut command)?);
            let mut m = Marionette::new(port, 60.0)?;
            let built = (|| -> Result<Value> {
                m.call("WebDriver:NewSession", json!({"capabilities": {}}))?;
                m.call("WebDriver:SetTimeouts", json!({"script": 170000}))?;
                m.call("Marionette:SetContext", json!({"value": "chrome"}))?;
                let built = m.call(
                    "WebDriver:ExecuteScript",
                    json!({"script": scripts::BUILD_JS, "args": [server.base, golden::NOTES]}),
                )?;
                m.call("Marionette:Quit", json!({"flags": ["eAttemptQuit"]}))?;
                Ok(built)
            })();
            m.close();
            let built = built?;
            if let Some(proc) = proc.as_mut() {
                proc.wait_timeout(120.0)?;
            }
            Ok(built)
        })();
        drop(server);
        let built = ran?;
        let written = profile.join("sessionstore.jsonlz4");
        if !written.is_file() {
            return Err(Error::Runtime("Firefox wrote no sessionstore.jsonlz4".into()));
        }
        let data = fs::read(&written)?;
        let decoded = thoron_firefox_sessions::decode_mozlz4(&data).map_err(|e| Error::Value(e.0))?;
        let problems = thoron_firefox_sessions::private_problems(&decoded);
        if !problems.is_empty() {
            return Err(Error::Runtime(format!(
                "the session names something of this PC: {}",
                util::list(&problems)
            )));
        }
        fs::create_dir_all(out)?;
        fs::write(out.join("sessionstore.jsonlz4"), &data)?;
        let reading = thoron_firefox_sessions::read_firefox_session(&data).map_err(|e| Error::Value(e.0))?;
        let value = reading.to_value();
        let text = thoron_common::pyjson::dumps(&value, Style::default().indent(1).ensure_ascii(false));
        files::write_text_newline(&out.join("expected.json"), &format!("{text}\n"), "\n")?;
        Ok(Built {
            built,
            reading: golden::to_json(&value)?,
        })
    })();
    if let Some(proc) = proc.as_mut() {
        if proc.poll().is_none() {
            proc.kill();
        }
    }
    files::rmtree(&profile);
    made
}

/// The pages' address (`http://127.0.0.1:<port>/p/`) as the session names it.
pub fn base_of(reading: &Value) -> Result<String> {
    let url = reading["windows"][0]["tabs"][0]["navigations"][0]["url"]
        .as_str()
        .ok_or_else(|| Error::key("url"))?;
    let at = url
        .find("/p/")
        .ok_or_else(|| Error::Value("substring not found".into()))?;
    Ok(url[..at + 3].to_string())
}

/// Where Firefox's session differs from the session that was built.
pub fn plan_problems(reading: &Value) -> Result<Vec<String>> {
    let plan = golden::expected_plan(&base_of(reading)?, true);
    let entries: Vec<Value> = reading["closed_tabs"]
        .as_array()
        .cloned()
        .unwrap_or_default()
        .into_iter()
        .map(|t| {
            let mut entry = thoron_common::pyjson::Map::new();
            entry.insert("kind".into(), json!("tab"));
            if let Some(map) = t.as_object() {
                for (k, v) in map {
                    entry.insert(k.clone(), v.clone());
                }
            }
            Value::Map(entry)
        })
        .collect();
    let shaped = golden::shape(reading, Some(&json!({"entries": entries})))?;
    Ok(golden::plan_problems(&plan, &shaped))
}

pub const PROG: &str = "thoron-qa-portable firefox-session-golden";

pub fn main(argv: &[String], out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    use thoron_common::pyargs::{Kind, Opt};
    let opts = [
        Opt::new("--firefox", Kind::Text),
        Opt::new("--work", Kind::Text).required(),
        Opt::new("--out", Kind::Text).required(),
    ];
    let a = match crate::parse(PROG, crate::texts::FIREFOX_SESSION_GOLDEN, &opts, argv, out, err) {
        Ok(a) => a,
        Err(code) => return code,
    };
    let work = PathBuf::from(a.get("--work").unwrap_or_default());
    if let Err(e) = fs::create_dir_all(&work) {
        return crate::crashed(&e.into(), err);
    }
    let firefox = PathBuf::from(a.get("--firefox").unwrap_or(DEFAULT_FIREFOX));
    let out_dir = PathBuf::from(a.get("--out").unwrap_or_default());
    let result = match build(&firefox, &crate::resolve(&work.to_string_lossy()), &out_dir) {
        Ok(result) => result,
        Err(e) => return crate::crashed(&e, err),
    };
    let _ = writeln!(
        out,
        "firefox golden: {} tabs; written to {}",
        py::str(&result.built),
        out_dir.display()
    );
    let problems = match plan_problems(&result.reading) {
        Ok(problems) => problems,
        Err(e) => return crate::crashed(&e, err),
    };
    for problem in problems {
        let _ = writeln!(out, "  differs from the plan: {problem}");
    }
    0
}
