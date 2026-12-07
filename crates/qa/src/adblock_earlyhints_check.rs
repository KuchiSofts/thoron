// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The part of `thoron-qa-adblock-engine adblock-earlyhints-check` (native ad blocking, preloads announced by "103
//! Early Hints", ROADMAP P5.28) that other checks use: the ad host, the first rule of EasyList that blocks a whole host
//! and nothing more.

use std::sync::OnceLock;

use regex::Regex;

use crate::adblock_cosmetic_check::NOT_FOR_REPORTS;
use crate::py;

/// The marker of each list in the bundled lists file.
pub const LIST_MARKER: &str = "! thoron-list: ";

/// `HOST_RULE`: a rule for a whole host, `||host^`, and nothing more.
pub fn host_rule() -> &'static Regex {
    static RULE: OnceLock<Regex> = OnceLock::new();
    RULE.get_or_init(|| Regex::new(r"^\|\|([a-z0-9-]+(?:\.[a-z0-9-]+)+)\^$").expect("a valid pattern"))
}

/// The lines of the bundled lists file with the id of the list each is in (empty before the first marker), each
/// line stripped of its white space, as the checks walk them.
pub fn lines_by_list(lists_text: &str) -> Vec<(String, &str)> {
    let mut current = String::new();
    let mut out = Vec::new();
    for line in py::splitlines(lists_text).into_iter().map(py::strip) {
        if let Some(id) = line.strip_prefix(LIST_MARKER) {
            current = py::strip(id).to_string();
            continue;
        }
        out.push((current.clone(), line));
    }
    out
}

/// `ad_host()`: the first rule of EasyList that blocks a whole host and nothing more; None when it has none.
pub fn ad_host(lists_text: &str) -> Option<String> {
    for (list, line) in lines_by_list(lists_text) {
        if list != "easylist" {
            continue;
        }
        if let Some(m) = host_rule().captures(line) {
            let host = &m[1];
            if !NOT_FOR_REPORTS.iter().any(|word| host.contains(word)) {
                return Some(host.to_string());
            }
        }
    }
    None
}
