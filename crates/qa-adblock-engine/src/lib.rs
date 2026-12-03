// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! Thoron adblock's engine checked end to end and offline: the checks of tools/qa that look at what the
//! blocker does to pages, ported 1:1 (the same arguments, output, exit codes, and the same pages, scripts and
//! DevTools calls they give the browser). Each starts the browser headless on throwaway profiles, with a local
//! server answering for every name it uses (host-resolver rules make every other name fail, so nothing leaves
//! the PC):
//!
//! - [`syntax`]: procedural hide rules, `$removeparam`, `$csp`, `$permissions`, `method=` (P5.22);
//! - [`cosmetic`]: scriptlets and hide rules, generic ones too (P5.20);
//! - [`redirect`]: redirects to blocked hosts and to tracking parameters (P5.25);
//! - [`worker`]: the scripts workers start from, prefetches and WebSockets (P5.27, P5.29);
//! - [`earlyhints`]: preloads announced by "103 Early Hints" (P5.28);
//! - [`header`], [`uritransform`], [`urlskip`]: `$header`, `$uritransform`, `$urlskip` (P5.26);
//! - [`htmlfilter`]: HTML filtering, `responseheader()` and `$replace` (P5.66, P5.68);
//! - [`cname`]: CNAME uncloaking (P5.18);
//! - [`fakes`]: a blocked request the page's own scriptlet would answer (P5.72);
//! - [`largemedia`]: "Temporarily allow large media" (P5.62);
//! - [`urlrules`], [`rules`]: My rules, dynamic URL filtering and dynamic filtering (P5.60, P5.44);
//! - [`strict`], [`proceed`]: strict blocking and opening a page it stopped (P5.37, P5.49);
//! - [`hosts`]: list lines that only name a host (S.14);
//! - [`handover`]: native blocking on by default, the hand-over from uBlock Origin (P5.17, P5.24);
//! - [`site_switch`]: the per-site switch (P5.16).
//!
//! The local web server is thoron_qa's (HTTP/1.0 or HTTP/1.1 as each check's Python one), the ad test page and
//! its server that the per-site switch check loads are tools/build/mv2_check.py's in thoron-browser-checks,
//! [`common`] is what the checks write alike. The hash a WebSocket handshake needs is thoron_common's SHA-1.

use std::path::PathBuf;

pub mod cname;
pub mod common;
pub mod cosmetic;
pub mod earlyhints;
pub mod fakes;
pub mod handover;
pub mod header;
pub mod hosts;
pub mod htmlfilter;
pub mod largemedia;
pub mod proceed;
pub mod redirect;
pub mod rules;
pub mod site_switch;
pub mod strict;
pub mod syntax;
pub mod texts;
pub mod uritransform;
pub mod urlrules;
pub mod urlskip;
pub mod worker;

/// A check's command line: every check takes the browser and a scratch folder; some the bundled lists, the
/// syntax check the procedural runner too.
#[derive(Clone, Debug, Default)]
pub struct Options {
    pub browser: PathBuf,
    pub work: PathBuf,
    pub lists: Option<PathBuf>,
    pub runner: Option<PathBuf>,
}

#[cfg(test)]
mod tests;
