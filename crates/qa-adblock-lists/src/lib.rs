// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! Thoron adblock's lists, settings files, proof and Windows shield, and two Windows UI checks: the checks of
//! tools/qa of QA group 3, ported 1:1 (the same arguments, output, files and exit codes, and the same pages,
//! scripts, PowerShell and DevTools calls they give the browser). One program, `thoron-qa-adblock-lists`, with a
//! command a check (`adblock-trust-check` is tools/qa/adblock_trust_check.py, and so on):
//!
//! - [`adblock_live_update_check`]: list updates from the real list servers, ONLINE (P5.70);
//! - [`adblock_menulists_check`]: the filter lists in the blocker's menu, offline (P5.71);
//! - [`adblock_resources_check`]: signed updates of the scriptlets and stand-ins (P5.23);
//! - [`adblock_backup_check`]: back up, reset, restore, cloud storage, uBlock Origin's backup (P5.40, P5.67, P5.1);
//! - [`adblock_proof`]: the proof measurements on local test pages (P5.17);
//! - [`adblock_breakage`]: breakage and load times on popular sites, ONLINE (P5.17);
//! - [`adblock_trust_check`]: "Allow custom filters requiring trust" (P5.48);
//! - [`adblock_i18n_check`]: the blocker's pages in the browser's language (P5.51);
//! - [`adblock_icon_check`]: the shield in the address bar and the toolbar, Windows only (P5.52, P5.71-P5.73);
//! - [`adblock_context_check`]: the context menu's items, Windows only (P5.41, P5.53, P5.64, P5.46);
//! - [`ui_look_check`]: pictures of the hand-ported Thorium UI options, Windows only (P2.23);
//! - [`windows_security_check`]: Windows Security prompts brought to the front, Windows only (P5.74).
//!
//! Beside them: [`server`], a local HTTP server as Python's `http.server` (HTTP/1.1 with kept connections, or
//! HTTP/1.0); [`adblock_earlyhints_check`], the ad host the icon check uses (a part of group 1's check);
//! [`adblock_resources`], the signing of tools/release/adblock_resources.py with [`ed25519`] and [`sha512`]
//! (copies of thoron-common's on the release signing branch, until the two meet); [`html`], Python's
//! `html.unescape`; [`https`], an HTTPS client for the breakage check's site list (WinHTTP, Windows only);
//! [`pngfile`], the pictures the UI check writes; [`common`], what the checks do alike; [`texts`], their long
//! texts. The list server and the list splitter are thoron-qa-checks' (crates/qa-checks).

pub mod adblock_backup_check;
pub mod adblock_breakage;
pub mod adblock_context_check;
pub mod adblock_earlyhints_check;
pub mod adblock_i18n_check;
pub mod adblock_icon_check;
pub mod adblock_live_update_check;
pub mod adblock_menulists_check;
pub mod adblock_proof;
pub mod adblock_resources;
pub mod adblock_resources_check;
pub mod adblock_trust_check;
pub mod common;
pub mod ed25519;
pub mod html;
pub mod html_entities;
pub mod https;
pub mod pngfile;
pub mod server;
pub mod sha512;
pub mod texts;
pub mod ui_look_check;
pub mod windows_security_check;

#[cfg(test)]
mod tests;
