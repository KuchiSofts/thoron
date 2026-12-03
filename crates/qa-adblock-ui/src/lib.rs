// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! Thoron adblock's own pages and settings, checked end to end and offline: the ad blocking UI and settings checks
//! of tools/qa (QA group 2), 1:1 with the Python ones, each a module of its own with the check's docstring as its
//! docs, and a command of `thoron-qa-adblock-ui`:
//!
//! - [`adblock_menu_check`]: the toolbar menu, its switches, the element picker and the zapper (P5.31);
//! - [`adblock_options_check`]: the Settings section of chrome://adblock (P5.38);
//! - [`adblock_advanced_check`]: auto-update, "I am an advanced user" and the size of large media (P5.46);
//! - [`adblock_settings_check`]: chrome://adblock worked as a person works it, in 14 steps (P5.30);
//! - [`adblock_settings_link_check`]: Thoron adblock in the side menu of chrome://settings (P5.30);
//! - [`adblock_popup_check`]: pop-ups, the lists' `$popup` rules and the menu's "no pop-ups" (P5.36);
//! - [`adblock_theme_check`]: uBlock Origin's theme choice for the pages (P5.59);
//! - [`adblock_viewer_check`]: the list viewer (P5.55);
//! - [`adblock_logger_check`]: the logger, its filters, "Why?", party and words (P5.42);
//! - [`adblock_grid_check`]: the menu's grid of rules (P5.45);
//! - [`adblock_tools_check`]: the tools of chrome://adblock that uBlock Origin has too (P5.54);
//! - [`adblock_shortcuts_check`]: uBlock Origin's keyboard shortcuts (P5.50);
//! - [`adblock_strings_check`]: Thoron adblock's words in Settings, translated (P5.16);
//! - [`adblock_switchlines_check`]: uBlock Origin's switch lines in My rules (P5.58);
//! - [`adblock_subscribe_check`]: "subscribe" links of filter list sites (P5.53);
//! - [`adblock_catalog_check`]: the lists for regions and languages, and finding things (P5.73);
//! - [`adblock_power_check`]: the blocker off and on for every site (P5.70).
//!
//! They stand on thoron-qa (the DevTools client, the launcher and the ad blocking checks' shared parts);
//! [`server`] is their local page server (HTTP/1.1 connections that stay open, as most of their handlers have
//! them), [`shared`] what they share among themselves.

pub mod adblock_advanced_check;
pub mod adblock_catalog_check;
pub mod adblock_grid_check;
pub mod adblock_logger_check;
pub mod adblock_menu_check;
pub mod adblock_options_check;
pub mod adblock_popup_check;
pub mod adblock_power_check;
pub mod adblock_settings_check;
pub mod adblock_settings_link_check;
pub mod adblock_shortcuts_check;
pub mod adblock_strings_check;
pub mod adblock_subscribe_check;
pub mod adblock_switchlines_check;
pub mod adblock_theme_check;
pub mod adblock_tools_check;
pub mod adblock_viewer_check;
pub mod server;
pub mod shared;

#[cfg(test)]
mod tests;
