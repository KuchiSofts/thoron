// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The parts of tools/qa/adblock_icon_check.py (Thoron adblock, its shield in the address bar and in the toolbar,
//! ROADMAP P5.52, P5.71, P5.72) that other checks use: the browser's visible windows, whether its menu shows, the
//! toolbar's buttons by UI Automation and the buttons on one line. Windows only; the windows and UI Automation
//! themselves are in [`crate::win`].

use crate::error::Result;
use crate::py;
use crate::win::{self, Button, Hwnd};

/// How the shield's name starts ("Thoron adblock: 0 blocked on this page").
pub const ICON: &str = "Thoron adblock:";

/// `UIA_ALL`: every small button of the browser's windows, by UI Automation.
pub use crate::texts::UIA_BUTTONS as UIA_ALL;

/// `_windows()`: the visible top-level windows of the browser: its window, and the menu while it shows.
pub fn windows(pid: u32) -> Vec<Hwnd> {
    win::browser_windows(pid)
}

/// `_menu_window()`: the menu's own window is shown: one of the browser's top-level windows about 330 px wide and
/// tall enough (a tooltip is a window too, a small one).
pub fn menu_window(pid: u32) -> bool {
    windows(pid).into_iter().any(|hwnd| {
        let r = win::window_rect(hwnd);
        250 < r.width() && r.width() < 450 && r.height() > 300
    })
}

/// `toolbar_buttons()`: the browser's small buttons, top to bottom, then left to right. UI Automation now and then
/// answers with nothing while the window lays itself out: it is asked up to three times until the shield is
/// among them.
pub fn toolbar_buttons(pid: u32) -> Result<Vec<Button>> {
    let mut found = Vec::new();
    for _ in 0..3 {
        found = win::buttons(pid)?;
        if found.iter().any(|b| b.name.starts_with(ICON)) {
            break;
        }
        py::sleep(1.0);
    }
    Ok(found)
}

/// `_row()`: the buttons on the same line as `reference` (their middles at most 6 px apart), left to right.
pub fn row(buttons: &[Button], reference: &Button) -> Vec<Button> {
    let middle = reference.y as f64 + reference.h as f64 / 2.0;
    let mut out: Vec<Button> = buttons
        .iter()
        .filter(|b| (b.y as f64 + b.h as f64 / 2.0 - middle).abs() <= 6.0)
        .cloned()
        .collect();
    out.sort_by_key(|b| b.x);
    out
}
