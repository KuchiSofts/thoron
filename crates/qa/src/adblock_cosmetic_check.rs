// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The parts of `thoron-qa-adblock-engine adblock-cosmetic-check` (native ad blocking, scriptlets and hide rules,
//! ROADMAP P5.20) that other checks use: the warm-up page, the words that keep a host out of a report, and the two
//! features that would send a plain http test page to https first.

pub use crate::texts::WARM_HTML;

/// Hosts with one of these words in their name are not used in a report.
pub const NOT_FOR_REPORTS: [&str; 18] = [
    "porn", "sex", "xxx", "hentai", "adult", "tube", "cam", "nude", "fap", "milf", "erotic", "xnxx", "gay", "feet",
    "lewd", "rule34", "hamster", "pirate",
];

/// The features that try https first for a top-level visit, switched off for the plain http test pages.
pub const NO_HTTPS_FIRST: &str = "HttpsUpgrades,HttpsFirstBalancedModeAutoEnable";
