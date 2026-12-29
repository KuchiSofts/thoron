// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! Stand-in browser for the tests of `thoron-browser-checks smoke`. Behaviour is chosen with
//! FAKE_MODE: ok | crash | exit1 | gone | missing | nosandbox | nogpu | nowebgl | empty | null | list. Writes its argv and
//! the profile's initial contents to FAKE_ARGV_LOG (JSON lines) when set.

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::Path;
use thoron_browser_checks::value::{dumps_compact, Value};

fn main() {
    let argv: Vec<String> = std::env::args().skip(1).collect();
    let profile = argv
        .iter()
        .find_map(|a| a.strip_prefix("--user-data-dir="))
        .map(String::from);
    if let Some(log) = std::env::var_os("FAKE_ARGV_LOG").filter(|log| !log.is_empty()) {
        let initial = profile.as_deref().filter(|p| Path::new(p).is_dir()).map(|p| {
            let mut names: Vec<String> = fs::read_dir(p)
                .into_iter()
                .flatten()
                .flatten()
                .map(|entry| entry.file_name().to_string_lossy().into_owned())
                .collect();
            names.sort();
            Value::List(names.into_iter().map(Value::from).collect())
        });
        let mut entry = Value::Map(Default::default());
        entry.set(
            "argv",
            Value::List(argv.iter().map(|a| Value::from(a.as_str())).collect()),
        );
        entry.set("profile", Value::from(profile.clone()));
        entry.set("profile_initial", Value::from(initial));
        let mut file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(log)
            .expect("the log opens");
        writeln!(file, "{}", dumps_compact(&entry)).expect("the log is written");
    }
    let mode = std::env::var("FAKE_MODE").unwrap_or_else(|_| "ok".into());
    if mode == "nosandbox" && argv.iter().any(|a| a == "--no-sandbox") {
        std::process::exit(2);
    }
    if mode == "exit1" {
        std::process::exit(1);
    }
    // gone: the first process of a browser that started itself again; it ends well and prints nothing
    if mode == "gone" {
        return;
    }
    let mut results = Value::Map(Default::default());
    for key in ["js", "webgl", "h264", "hevc", "av1", "jxl"] {
        // missing: no jxl at all
        if !(mode == "missing" && key == "jxl") {
            results.set(key, Value::from(true));
        }
    }
    results.set("ua", Value::from("Fake/1.0"));
    // nogpu: Chromium 159 on a machine without a GPU; nowebgl: WebGL broken, not even with software rendering
    if (mode == "nogpu" && !argv.iter().any(|a| a == "--enable-unsafe-swiftshader")) || mode == "nowebgl" {
        results.set("webgl", Value::from(false));
    }
    let results = match mode.as_str() {
        // the page script never ran: the DOM keeps its initial {}
        "empty" => Value::Map(Default::default()),
        "null" => Value::Null,
        "list" => Value::List(Vec::new()),
        _ => results,
    };
    if let (true, Some(profile)) = (mode == "crash", profile.as_deref()) {
        let reports = Path::new(profile).join("Crashpad").join("reports");
        fs::create_dir_all(&reports).expect("the reports folder is made");
        fs::write(reports.join("x.dmp"), b"").expect("the dump is written");
    }
    let json = dumps_compact(&results).replace('&', "&amp;").replace('<', "&lt;");
    println!("<html><body><pre id=\"result\">{json}</pre></body></html>");
}
