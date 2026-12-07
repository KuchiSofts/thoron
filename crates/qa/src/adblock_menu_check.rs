// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The parts of `thoron-qa-adblock-ui adblock-menu-check` (native ad blocking, the toolbar menu, ROADMAP P5.31) that
//! other checks use: the class of the first plain generic hide rule of EasyList, and a real WAV file larger than the
//! large-media limit.

use std::sync::OnceLock;

use regex::Regex;

use crate::adblock_cosmetic_check::NOT_FOR_REPORTS;
use crate::adblock_earlyhints_check::lines_by_list;

pub use crate::adblock_earlyhints_check::ad_host;

/// The large-media limit the check sets (bytes): media larger than it is blocked.
pub const MEDIA_LIMIT: usize = 50 * 1024;

/// `GENERIC_RE`: a plain generic hide rule, `##.name`.
pub fn generic_re() -> &'static Regex {
    static RULE: OnceLock<Regex> = OnceLock::new();
    RULE.get_or_init(|| Regex::new(r"^##\.([A-Za-z][A-Za-z0-9_-]{2,40})$").expect("a valid pattern"))
}

/// `generic_class()`: the class of the first plain generic hide rule of EasyList (`##.name`); None when it has none.
pub fn generic_class(lists_text: &str) -> Option<String> {
    for (list, line) in lines_by_list(lists_text) {
        if list != "easylist" {
            continue;
        }
        if let Some(m) = generic_re().captures(line) {
            let name = &m[1];
            let lower = name.to_ascii_lowercase();
            if !NOT_FOR_REPORTS.iter().any(|word| lower.contains(word)) {
                return Some(name.to_string());
            }
        }
    }
    None
}

/// `wav_bytes(seconds, rate)`: a real, silent, mono 16-bit WAV file, larger than the large-media limit (the
/// check's default is `wav_bytes(2.0, 22050)`).
pub fn wav_bytes(seconds: f64, rate: u32) -> Vec<u8> {
    let frames = (seconds * f64::from(rate)) as usize;
    let data = vec![0u8; 2 * frames];
    let mut out = Vec::with_capacity(44 + data.len());
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data.len() as u32).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    // <IHHIIHH: the size of the format block, PCM, one channel, the rate, bytes a second, a frame's size, bits
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&rate.to_le_bytes());
    out.extend_from_slice(&(rate * 2).to_le_bytes());
    out.extend_from_slice(&2u16.to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&(data.len() as u32).to_le_bytes());
    out.extend_from_slice(&data);
    out
}
