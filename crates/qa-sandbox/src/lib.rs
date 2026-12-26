// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! Thoron's checks in Windows Sandbox (a clean Windows, gone when it closes), 1:1 with the Python checks of
//! tools/qa they come from: one module a check, under the Python module's name, each with its docstring as
//! [`DOC`](sandbox_browser_update_check::DOC) and its command line as `main`. The program `thoron-qa-sandbox` runs
//! them, one command a check (`sandbox-smartscreen-check` is the Python check `sandbox_smartscreen_check`, and so
//! on).
//!
//! Where a Python check copied Python into the Sandbox to run a tool there, the check now copies Thoron's Rust
//! programs (`--tools`, the folder cargo builds them into) and the small program `thoron-qa-sandbox-inside`
//! (src/inside.rs: the page server, the Chrome passwords guide, ...), so the Sandbox needs no Python.
//! The installer check itself, and what every Sandbox check shares, are in thoron-qa (`sandbox_install_check`);
//! what it runs inside the Sandbox is [`install_logon`].

pub mod browser_update_cases;
pub mod guide_click;
pub mod guide_logon;
pub mod guide_run;
pub mod guide_setpw;
pub mod install_logon;
pub mod logon;
pub mod pages;
pub mod published_update;
pub mod sandbox_browser_update_check;
pub mod sandbox_chrome_passwords_check;
pub mod sandbox_first_run_check;
pub mod sandbox_go_back_check;
pub mod sandbox_guides_check;
pub mod sandbox_import_chrome_firefox_check;
pub mod sandbox_import_extensions_check;
pub mod sandbox_import_guide_check;
pub mod sandbox_import_tabs_check;
pub mod sandbox_mini_installer_check;
pub mod sandbox_native_messaging_check;
pub mod sandbox_policy_netlog;
pub mod sandbox_portable_drive_check;
pub mod sandbox_portable_passphrase_check;
pub mod sandbox_portable_traces;
pub mod sandbox_profile_question_check;
pub mod sandbox_settings_import_check;
pub mod sandbox_smartscreen_check;
pub mod sandbox_start_guard_check;
pub mod sandbox_start_snapshot_check;
pub mod sandbox_thoron_setup_check;
pub mod sandbox_vivaldi_opera_check;
pub mod shared;
pub mod update_checks;
pub mod without_admin;
pub mod xml;

/// A check's command line: the arguments after its command, stdout and stderr; the exit status.
pub type Main = fn(&[String], &mut dyn std::io::Write, &mut dyn std::io::Write) -> u8;

/// Every check: its command, its help and its main.
#[rustfmt::skip]
pub const CHECKS: &[(&str, &str, Main)] = &[
    ("sandbox-browser-update-check", sandbox_browser_update_check::DOC, sandbox_browser_update_check::main),
    ("sandbox-chrome-passwords-check", sandbox_chrome_passwords_check::DOC, sandbox_chrome_passwords_check::main),
    ("sandbox-first-run-check", sandbox_first_run_check::DOC, sandbox_first_run_check::main),
    ("sandbox-go-back-check", sandbox_go_back_check::DOC, sandbox_go_back_check::main),
    ("sandbox-guides-check", sandbox_guides_check::DOC, sandbox_guides_check::main),
    ("sandbox-import-chrome-firefox-check", sandbox_import_chrome_firefox_check::DOC, sandbox_import_chrome_firefox_check::main),
    ("sandbox-import-extensions-check", sandbox_import_extensions_check::DOC, sandbox_import_extensions_check::main),
    ("sandbox-import-guide-check", sandbox_import_guide_check::DOC, sandbox_import_guide_check::main),
    ("sandbox-import-tabs-check", sandbox_import_tabs_check::DOC, sandbox_import_tabs_check::main),
    ("sandbox-mini-installer-check", sandbox_mini_installer_check::DOC, sandbox_mini_installer_check::main),
    ("sandbox-native-messaging-check", sandbox_native_messaging_check::DOC, sandbox_native_messaging_check::main),
    ("sandbox-policy-netlog", sandbox_policy_netlog::DOC, sandbox_policy_netlog::main),
    ("sandbox-portable-drive-check", sandbox_portable_drive_check::DOC, sandbox_portable_drive_check::main),
    ("sandbox-portable-passphrase-check", sandbox_portable_passphrase_check::DOC, sandbox_portable_passphrase_check::main),
    ("sandbox-portable-traces", sandbox_portable_traces::DOC, sandbox_portable_traces::main),
    ("sandbox-profile-question-check", sandbox_profile_question_check::DOC, sandbox_profile_question_check::main),
    ("sandbox-settings-import-check", sandbox_settings_import_check::DOC, sandbox_settings_import_check::main),
    ("sandbox-smartscreen-check", sandbox_smartscreen_check::DOC, sandbox_smartscreen_check::main),
    ("sandbox-start-guard-check", sandbox_start_guard_check::DOC, sandbox_start_guard_check::main),
    ("sandbox-start-snapshot-check", sandbox_start_snapshot_check::DOC, sandbox_start_snapshot_check::main),
    ("sandbox-thoron-setup-check", sandbox_thoron_setup_check::DOC, sandbox_thoron_setup_check::main),
    ("sandbox-vivaldi-opera-check", sandbox_vivaldi_opera_check::DOC, sandbox_vivaldi_opera_check::main),
];

/// Every command of the program inside the Sandbox.
#[rustfmt::skip]
pub fn inside_commands() -> Vec<shared::Inside> {
    [
        pages::INSIDE,
        without_admin::INSIDE,
        guide_logon::INSIDE,
        guide_run::INSIDE,
        guide_click::INSIDE,
        guide_setpw::INSIDE,
        sandbox_browser_update_check::INSIDE,
        sandbox_first_run_check::INSIDE,
        sandbox_go_back_check::INSIDE,
        sandbox_import_chrome_firefox_check::INSIDE,
        sandbox_import_extensions_check::INSIDE,
        sandbox_import_tabs_check::INSIDE,
        sandbox_mini_installer_check::INSIDE,
        sandbox_native_messaging_check::INSIDE,
        sandbox_policy_netlog::INSIDE_COMMANDS,
        sandbox_portable_drive_check::INSIDE,
        sandbox_portable_passphrase_check::INSIDE,
        sandbox_portable_traces::INSIDE,
        sandbox_profile_question_check::INSIDE,
        sandbox_import_guide_check::INSIDE,
        sandbox_thoron_setup_check::INSIDE,
        sandbox_settings_import_check::INSIDE,
        sandbox_guides_check::INSIDE,
        sandbox_smartscreen_check::INSIDE,
        sandbox_start_guard_check::INSIDE,
        sandbox_start_snapshot_check::INSIDE,
        sandbox_vivaldi_opera_check::INSIDE,
        install_logon::INSIDE,
    ]
    .concat()
}

#[cfg(test)]
mod tests;
