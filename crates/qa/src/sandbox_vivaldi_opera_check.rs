// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The parts of `thoron-qa-sandbox sandbox-vivaldi-opera-check` (Vivaldi and Opera installed on a clean Windows and
//! read by Thoron's import tools, ROADMAP P3.13, P3.15) that other Sandbox checks use: a Sandbox with networking on,
//! and the addresses of the open tabs in a reading of the session reader.

use std::path::Path;

use thoron_common::pyjson::Value;

use crate::py;
use crate::sandbox_install_check::{escape, INSIDE};

/// `wsb()`: the Sandbox with networking on (the installers come from the makers' own addresses), 6 GB of memory,
/// the two shared folders and `command` at logon (a command of the program inside, each check its own).
pub fn wsb(work: &Path, command: &str) -> String {
    let folders: String = ["in", "out"]
        .iter()
        .map(|name| {
            format!(
                "<MappedFolder><HostFolder>{}</HostFolder><SandboxFolder>{INSIDE}\\{name}</SandboxFolder>\
                 <ReadOnly>{}</ReadOnly></MappedFolder>",
                escape(&work.join(name).display().to_string()),
                if *name == "in" { "true" } else { "false" }
            )
        })
        .collect();
    format!(
        "<Configuration><VGpu>Disable</VGpu><Networking>Enable</Networking><MemoryInMB>6144</MemoryInMB>\
         <ClipboardRedirection>Disable</ClipboardRedirection><PrinterRedirection>Disable</PrinterRedirection>\
         <MappedFolders>{folders}</MappedFolders><LogonCommand><Command>{}</Command></LogonCommand></Configuration>",
        escape(command)
    )
}

fn list(value: Option<&Value>) -> &[Value] {
    match value {
        Some(Value::List(items)) => items,
        _ => &[],
    }
}

/// `tab_urls()`: every navigation address of every open tab in a reading of the session reader (JSON), in order;
/// none when the reading is not JSON.
pub fn tab_urls(reading: &str) -> Vec<String> {
    let Ok(data) = py::loads(reading) else {
        return Vec::new();
    };
    let session = data.get("session");
    let mut urls = Vec::new();
    for window in list(session.and_then(|s| s.get("windows"))) {
        for tab in list(window.get("tabs")) {
            for nav in list(tab.get("navigations")) {
                urls.push(nav.get("url").map(py::str).unwrap_or_default());
            }
        }
    }
    urls
}
