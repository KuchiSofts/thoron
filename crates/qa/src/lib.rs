// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! What Thoron's checks (tools/qa) share, ported from the Python modules they import, 1:1 in behavior:
//!
//! - [`cdp`]: the DevTools client the checks drive the browser with (HTTP to /json, a WebSocket of its own on
//!   std::net, JSON messages, events) and `inspect()` of a WebUI page;
//! - [`bench`]: the benchmark harness, and the browser launcher, its stop and the local page server most
//!   checks use;
//! - [`sandbox_install_check`]: the installer check in Windows Sandbox and what every Sandbox check shares;
//! - [`wsl_test_vm`] and [`linux_package_check`]: the Ubuntu test machines and what the Linux checks share;
//! - [`adblock_site_switch_check`], [`adblock_syntax_check`], [`adblock_cosmetic_check`]: the parts of three
//!   ad blocking checks that the others import;
//! - `win`: the test browser's own windows on Windows (finding them, PrintWindow pictures of them only, posted
//!   clicks, dialogs, UI Automation through PowerShell);
//! - [`http`], [`process`], [`files`], [`py`], [`args`]: local HTTP (client and server), programs, files, and
//!   values written and command lines read the way Python writes and reads them.

pub mod adblock_cosmetic_check;
pub mod adblock_site_switch_check;
pub mod adblock_syntax_check;
pub mod args;
pub mod bench;
pub mod cdp;
pub mod error;
pub mod files;
pub mod http;
pub mod linux_package_check;
pub mod package_audit;
pub mod process;
pub mod py;
pub mod sandbox_install_check;
pub mod texts;
#[cfg(windows)]
pub mod win;
pub mod wsl_test_vm;

pub use error::{Error, Result};

#[cfg(test)]
mod tests;
