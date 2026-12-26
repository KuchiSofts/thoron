// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! Thoron M-Notifier, the About page's updater, ThoronSetup and the fuzzing of the updater's readers, checked end
//! to end and offline: the checks of tools/qa in Rust, 1:1 (their arguments, output, files and exit codes), one
//! module a check:
//!
//! - the mail notifier: [`mail_check`] (Gmail's feeds), [`mail_imap_check`] (mailboxes by address and password,
//!   the backup), [`mail_bridge_check`] (Proton Mail Bridge, over TLS), [`mail_manage_check`] (the accounts'
//!   order, edits, the backup saved into a file), [`mail_auto_backup_check`] (the backup written by itself),
//!   [`mail_place_check`] (the envelope in the toolbar and the address bar, Windows only), [`mail_settings_check`]
//!   (the settings page, sounds, quiet hours), [`mail_signin_check`] (Gmail asked only with a Google sign-in),
//!   [`mail_xn_check`] (X-notifier's file of accounts) and [`mail_portable_bind_check`] (a saved password goes only
//!   to the server it was saved for, Windows only);
//! - the updater: [`about_updater_check`] (the About page and what the updater asks for),
//!   [`about_updater_states_check`] (every state of the About page's update line, Windows only),
//!   [`thoron_setup_check`] (ThoronSetup.exe with real programs) and [`update_fuzz`] (the fuzzers' seeds and a
//!   timed run).
//!
//! What other groups' checks import of these is in thoron-qa (the feeds and the mail server, the notifier's pages,
//! the updater's test key, manifests and certificate); [`common`] holds what Python does with the pages' answers.

pub mod about_updater_check;
pub mod about_updater_states_check;
pub mod common;
pub mod mail_auto_backup_check;
pub mod mail_bridge_check;
pub mod mail_check;
pub mod mail_imap_check;
pub mod mail_manage_check;
pub mod mail_place_check;
pub mod mail_portable_bind_check;
pub mod mail_settings_check;
pub mod mail_signin_check;
pub mod mail_xn_check;
pub mod texts;
pub mod thoron_setup_check;
pub mod update_fuzz;

#[cfg(test)]
mod tests;
