// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! Thoron's Linux packages checked on throwaway Ubuntu test machines (WSL distributions of thoron-qa's
//! [`thoron_qa::wsl_test_vm`]), run on Windows, and the programs that run inside the machines: the Linux checks of
//! tools/qa ported 1:1 (the same arguments, output, files, exit codes, and the same scripts they run in the
//! machines). Inside a machine the Python checks ran Python scripts; this program does that part itself, built
//! for Linux (cargo-linux.sh), and each check copies the Linux programs it needs from `--linux-tools`.
//!
//! - [`linux_about_updater`]: the About page and the updater of a Linux copy (P3.23), with [`about_updater`]
//!   inside the machine (`thoron-qa-linux about-updater-check`);
//! - [`apparmor`]: the sandbox under AppArmor on Ubuntu's own kernel in QEMU (S.5, D.2), with [`http_server`];
//! - [`apt_repo`]: the signed APT repository with apt itself (P2.10);
//! - [`arm64`], [`sse4`]: the ARM64 package under emulation (P2b.3), the SSE4 package without AVX (P2.7);
//! - [`browser_update`]: a Linux copy updated by its own updater (P3.23), with its stand-in for github.com
//!   ([`tls`] through the machine's OpenSSL, [`cert`] a P-256 key and certificate made on Windows), and with
//!   [`update_cases`] the `.deb` copy's badge (P3.33) and two browsers of one portable copy at once (P3.36);
//! - [`dark_mode`]: the desktop's light and dark style (P2.22);
//! - [`keyring`], [`settings_import`]: saved passwords with GNOME's keyring or KWallet (P3.16, P5.8), the import
//!   from Thorium (P3.14);
//! - [`per_user`]: installed for one user, with its update timer (P3.10);
//! - [`portable`], [`portable_update`], [`portable_lock`], [`portable_lock_edges`]: the portable package (P2.9,
//!   P3.12), its update, and a copy locked with a passphrase (P4.9), also when something goes wrong with it;
//! - [`netlog`], [`widevine`], [`crash_no_upload`]: the hosts a fresh profile contacts (S.10, S.15), Widevine (P2.6),
//!   and the crash no-upload check (Q.5), which also run on Windows.
//!
//! [`machine`] is what the checks share on Windows, [`cli`] their command lines, [`texts`] their texts.

pub mod about_updater;
pub mod apparmor;
pub mod apt_repo;
pub mod arm64;
pub mod browser_update;
pub mod cert;
pub mod cli;
pub mod crash_no_upload;
pub mod dark_mode;
pub mod http_server;
pub mod keyring;
pub mod linux_about_updater;
pub mod machine;
pub mod netlog;
pub mod per_user;
pub mod portable;
pub mod portable_lock;
pub mod portable_lock_edges;
pub mod portable_update;
pub mod settings_import;
pub mod sse4;
pub mod texts;
#[cfg(target_os = "linux")]
pub mod tls;
pub mod update_cases;
pub mod widevine;

#[cfg(test)]
mod tests;
