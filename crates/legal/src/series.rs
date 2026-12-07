// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The upstream patch series file, read as `parse_series` of `thoron-build rebase-report` reads it.

use thoron_common::python::{splitlines, strip};

/// One line of the series: where it applies (`.` for src), the patch, and the conditions it needs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub root: String,
    pub patch: String,
    pub conditions: Vec<String>,
}

/// Series lines: `[condition] <apply root>: <patch>` or `<patch>` (applied in src).
pub fn parse_entries(text: &str) -> Vec<Entry> {
    let mut entries = Vec::new();
    for raw in splitlines(text) {
        let mut line = strip(raw);
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let mut conditions = Vec::new();
        while line.starts_with('[') && line.contains(']') {
            let close = line.find(']').expect("it has one");
            conditions.extend(
                line[1..close]
                    .split(',')
                    .map(|c| strip(c).to_lowercase())
                    .filter(|c| !c.is_empty()),
            );
            line = strip(&line[close + 1..]);
        }
        let (root, patch) = match line.split_once(':') {
            Some((root, patch)) => (strip(root), strip(patch)),
            None => (".", line),
        };
        let root = if root.is_empty() { "." } else { root };
        entries.push(Entry {
            root: root.to_string(),
            patch: patch.to_string(),
            conditions,
        });
    }
    entries
}

/// The patches of the series, in its order.
pub fn parse_series(text: &str) -> Vec<String> {
    parse_entries(text).into_iter().map(|e| e.patch).collect()
}
