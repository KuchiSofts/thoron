// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The parts of `thoron-qa-sandbox sandbox-vivaldi-opera-check` (Vivaldi and Opera installed on a clean Windows and
//! read by Thoron's import tools, ROADMAP P3.13, P3.15) that other Sandbox checks use: a Sandbox with networking on,
//! and the addresses of the open tabs in a reading of the session reader.

use std::path::Path;

use thoron_common::pyjson::{json, Value};

use crate::error::{Error, Result};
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

/// `json.loads(reading)`: None for a reading that is not JSON (the ValueError the readers catch); a reading that is
/// no text is Python's TypeError.
pub fn reading_of(reading: &Value) -> Result<Option<Value>> {
    match py::loads_of(reading) {
        Ok(data) => Ok(Some(data)),
        Err(Error::Value(_)) => Ok(None),
        Err(e) => Err(e),
    }
}

/// `d.get(key, default)` of what the reader wrote, with Python's get.
fn get_or(data: &Value, key: &str, default: Value) -> Result<Value> {
    Ok(py::get_of(data, key)?.cloned().unwrap_or(default))
}

/// `tab_urls()`: every navigation address of every open tab in a reading of the session reader (JSON), in order;
/// none when the reading is not JSON. A reading of another shape ends with Python's error.
pub fn tab_urls(reading: &Value) -> Result<Vec<String>> {
    let Some(data) = reading_of(reading)? else {
        return Ok(Vec::new());
    };
    // `data.get("session") if isinstance(data, dict) else None`, then `(session or {}).get("windows", [])`
    let session = if data.is_object() {
        get_or(&data, "session", Value::Null)?
    } else {
        Value::Null
    };
    let session = py::or_else(session, json!({}));
    let mut urls = Vec::new();
    for window in py::iter_of(&get_or(&session, "windows", json!([]))?)? {
        for tab in py::iter_of(&get_or(&window, "tabs", json!([]))?)? {
            for nav in py::iter_of(&get_or(&tab, "navigations", json!([]))?)? {
                urls.push(py::str(&get_or(&nav, "url", json!(""))?));
            }
        }
    }
    Ok(urls)
}
