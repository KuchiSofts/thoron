// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The part of tools/qa/adblock_earlyhints_check.py (preloads announced by "103 Early Hints", ROADMAP P5.28)
//! that the icon check uses: the ad host, the first rule of EasyList that blocks a whole host and nothing more.

use std::sync::OnceLock;

use regex::Regex;
use thoron_qa::adblock_cosmetic_check::NOT_FOR_REPORTS;
use thoron_qa::py;

/// The line that starts each list in the bundled lists file.
pub const LIST_MARKER: &str = "! thoron-list: ";

/// `HOST_RULE`, matched against a whole line: `||host^` and nothing more.
pub fn host_rule() -> &'static Regex {
    static RULE: OnceLock<Regex> = OnceLock::new();
    RULE.get_or_init(|| Regex::new(r"^\|\|([a-z0-9-]+(?:\.[a-z0-9-]+)+)\^$").expect("a valid pattern"))
}

/// `ad_host()`: the first rule of EasyList that blocks a whole host and nothing more (no host with a word of
/// [`NOT_FOR_REPORTS`]); None when it has none.
pub fn ad_host(lists_text: &str) -> Option<String> {
    let mut current = String::new();
    for line in py::splitlines(lists_text).into_iter().map(py::strip) {
        if let Some(id) = line.strip_prefix(LIST_MARKER) {
            current = py::strip(id).to_string();
        } else if current == "easylist" {
            if let Some(m) = host_rule().captures(line) {
                let host = &m[1];
                if !NOT_FOR_REPORTS.iter().any(|word| host.contains(word)) {
                    return Some(host.to_string());
                }
            }
        }
    }
    None
}
