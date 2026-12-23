// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! What Thoron's checks (tools/qa) share, ported from the Python modules they import, 1:1 in behavior:
//!
//! - [`cdp`]: the DevTools client the checks drive the browser with (HTTP to /json, a WebSocket of its own on
//!   std::net, JSON messages, events) and `inspect()` of a WebUI page;
//! - [`bench`]: the benchmark harness, and the browser launcher, its stop and the local page server most
//!   checks use;
//! - [`binary`]: the SHA-256 of the browser binary a measurement ran, which every release evidence names
//!   (ROADMAP Q.16);
//! - [`setting`]: a setting under test, the same build measured with more switches or preferences (ROADMAP Q.12
//!   to Q.15);
//! - [`sandbox_install_check`]: the installer check in Windows Sandbox and what every Sandbox check shares;
//! - [`wsl_test_vm`] and [`linux_package_check`]: the Ubuntu test machines and what the Linux checks share;
//! - [`adblock_site_switch_check`], [`adblock_syntax_check`], [`adblock_cosmetic_check`]: the parts of three
//!   ad blocking checks that the others import;
//! - `win`: the test browser's own windows on Windows (finding them, PrintWindow pictures of them only, posted
//!   clicks, dialogs, UI Automation on a thread of its own with a time limit);
//! - [`uia`]: UI Automation through its COM interfaces (the searches the checks and the demo ran as PowerShell
//!   scripts, and the Chrome passwords guide's), written against small traits so the tests run over a made-up tree;
//! - [`win32_process`]: the running processes as WMI's Win32_Process gives them (what the checks read with
//!   `Get-CimInstance Win32_Process`), through WMI's COM interfaces (the crate thoron-win32-process);
//! - [`http`], [`process`], [`files`], [`py`]: local HTTP (client and server), programs, files, and values
//!   written the way Python writes them (command lines are read with thoron-common's argparse).
//!
//! And what checks import from other checks, so each check moves to Rust on its own, under the name of the Python
//! module it comes from:
//!
//! - ad blocking: [`adblock_earlyhints_check`] (the ad host), [`adblock_menu_check`] (a generic hide rule, a WAV
//!   file), [`adblock_proof`] (waiting for a quiet browser), [`adblock_strict_check`] and [`adblock_trust_check`]
//!   (their servers), [`adblock_update_check`] (the lists split, the list server), `adblock_icon_check` (the
//!   toolbar's buttons, Windows only);
//! - the updater: [`about_updater_check`] (the About page's update line), [`about_updater_states_check`] (the test
//!   key, the lines to look for, a package's entry, a manifest signed, a certificate for github.com);
//! - mail: [`mail_check`] (Gmail's feeds made up, and served), [`mail_imap_check`] (the IMAP server, plain or
//!   behind TLS, the notifier's page), [`mail_manage_check`] (its #manage page);
//! - Linux: [`linux_keyring_check`] (the KDE scripts, a browser on its password page), [`linux_settings_import_check`]
//!   (a "v10" password written in, DevTools calls), [`netlog_hosts`] (a network log read, preferences seeded);
//! - Windows Sandbox: [`sandbox_portable_drive_check`] (why the Sandbox cannot start),
//!   [`sandbox_vivaldi_opera_check`] (a Sandbox with networking, the tabs of a reading);
//! - the rest: [`online_bench`] (switches that keep a covered window rendering), [`portable_passphrase_check`]
//!   (a cookie server, one start of the browser), [`session_golden`] (the named page server).

pub mod about_updater_check;
pub mod about_updater_states_check;
pub mod adblock_cosmetic_check;
pub mod adblock_earlyhints_check;
#[cfg(windows)]
pub mod adblock_icon_check;
pub mod adblock_menu_check;
pub mod adblock_proof;
pub mod adblock_site_switch_check;
pub mod adblock_strict_check;
pub mod adblock_syntax_check;
pub mod adblock_trust_check;
pub mod adblock_update_check;
pub mod bench;
pub mod binary;
pub mod cdp;
pub mod error;
pub mod files;
pub mod fuzz_run;
pub mod http;
pub mod linux_keyring_check;
pub mod linux_package_check;
pub mod linux_settings_import_check;
pub mod mail_check;
pub mod mail_imap_check;
pub mod mail_manage_check;
pub mod netlog_hosts;
pub mod online_bench;
pub mod portable_passphrase_check;
pub mod process;
pub mod py;
pub mod sandbox_install_check;
pub mod sandbox_portable_drive_check;
pub mod sandbox_vivaldi_opera_check;
pub mod session_golden;
pub mod setting;
pub mod static_files;
pub mod texts;
pub mod uia;
pub mod way_back_page;
#[cfg(windows)]
pub mod win;
pub mod wsl_test_vm;

pub use error::{Error, Result};
pub use thoron_win32_process as win32_process;

#[cfg(test)]
mod tests;
