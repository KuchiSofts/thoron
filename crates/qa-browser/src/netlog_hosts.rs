// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! `seed_prefs()` of tools/qa/netlog_hosts.py (a check of group 5, which safe_browsing_check.py imports): the
//! preferences a new profile starts with, written before the browser first runs.

use std::fs;
use std::path::Path;

use serde_json::{Map, Value};
use thoron_qa::error::Result;
use thoron_qa::{files, py};

/// Preferences a profile starts with ("a.b.c" names a value inside dictionaries), as a changed default would give
/// them: written before the browser first runs.
pub fn seed_prefs(profile: &Path, prefs: &[(&str, Value)]) -> Result<()> {
    let mut tree = Map::new();
    for (name, value) in prefs {
        let parts: Vec<&str> = name.split('.').collect();
        let (last, parents) = parts.split_last().expect("split gives at least one part");
        let mut node = &mut tree;
        for part in parents {
            let entry = node
                .entry(part.to_string())
                .or_insert_with(|| Value::Object(Map::new()));
            if !entry.is_object() {
                *entry = Value::Object(Map::new());
            }
            node = entry.as_object_mut().expect("made an object above");
        }
        node.insert(last.to_string(), value.clone());
    }
    let default = profile.join("Default");
    fs::create_dir_all(&default)?;
    files::write_text(&default.join("Preferences"), &py::dumps(&Value::Object(tree)))?;
    Ok(())
}
