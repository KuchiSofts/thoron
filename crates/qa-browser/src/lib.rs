// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! Thoron's checks of browser features and performance (tools/qa, group 8 of the Rust port), 1:1 with the Python
//! checks they replace: the same arguments, output, files and exit codes.
//!
//! - [`online_bench`]: Speedometer, JetStream and MotionMark from browserbench.org (ROADMAP Q.1);
//! - [`update_perf`]: before-and-after release speed comparison, SVG charts and report (ROADMAP Q.9);
//! - [`soak`]: hours of opening and closing tabs, and a limit on memory growth (Q.4);
//! - [`sandbox_check`]: the sandbox of the running browser, three witnesses and a negative control (S.5);
//! - [`codec_check`] and [`video_check`]: video plays, with a picture and smoothly (P5.7, Q.8);
//! - [`rust_readers_check`]: the Rust JPEG, ICO and Brotli readers show what the C++ readers show;
//! - [`safe_browsing_check`]: phishing and malware test pages are blocked, and by what (S.14);
//! - [`credits_check`], [`glic_check`], [`language_detect_check`]: chrome://credits, no Gemini plumbing, the
//!   built-in language detector (P2.5, S.16, S.15);
//! - [`cookie_persistence_check`], [`site_crash_check`], [`password_check`]: sign-ins survive restarts and updates,
//!   a site does not crash the page, passwords are saved and filled in again (P5.9, P5.6, P5.8);
//! - [`restored_tab_check`]: a discarded tab comes back with the same scroll position and form input (Q.13);
//! - [`internal_scheme_check`]: `thoron://` gives no more access to internal pages than `chrome://` (P5.89, P5.91).
//!
//! What they share beyond thoron-qa: [`static_files`] (Python's `SimpleHTTPRequestHandler`) and [`util`]; the
//! profile's first preferences are thoron-qa's (`netlog_hosts::seed_prefs`).

pub mod codec_check;
pub mod cookie_persistence_check;
pub mod credits_check;
pub mod glic_check;
pub mod internal_scheme_check;
pub mod language_detect_check;
pub mod online_bench;
pub mod page_load;
pub mod password_check;
pub mod restored_tab_check;
pub mod rust_readers_check;
pub mod safe_browsing_check;
pub mod sandbox_check;
pub mod site_crash_check;
pub mod soak;
pub use thoron_qa::static_files;
pub mod update_perf;
pub mod util;
pub mod video_check;

#[cfg(test)]
mod tests;
