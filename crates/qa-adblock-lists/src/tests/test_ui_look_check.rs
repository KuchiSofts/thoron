// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The tests of `thoron-qa-adblock-lists ui-look-check`: the parts of the UI check that do not need a browser.

use crate::ui_look_check as ui;

// ConfigTests

#[test]
fn test_every_ported_option_has_a_picture() {
    let names: Vec<&str> = ui::CONFIGS.iter().map(|(name, _)| *name).collect();
    assert_eq!(
        names,
        [
            "default",
            "combo-left",
            "thorium-2024",
            "classic-omnibox",
            "rectangular-tabs",
            "tab-width-120",
            "link-menu",
            "message",
            "message-info-bar",
            "message-click",
            "message-find",
            "message-then-find",
            "message-bubble",
            "message-side-panel",
            "message-narrow",
            "message-full-screen",
            "message-full-screen-panel",
            "message-rtl",
            "message-updated"
        ]
    );
    let switches = |name: &str| ui::CONFIGS.iter().find(|(n, _)| *n == name).unwrap().1;
    assert!(switches("combo-left").contains(&"--enable-features=ThoriumLeftAlignedTabStripComboButton"));
    assert!(switches("thorium-2024").contains(&"--enable-features=Thorium2024"));
    assert!(switches("tab-width-120").contains(&"--custom-tab-width=120"));
}

#[test]
fn test_only_the_browsers_own_windows_are_captured() {
    // the screen is never grabbed: nothing else open on the PC may end up in a picture
    let source = include_str!("../ui_look_check.rs");
    assert!(!source.contains("ImageGrab"));
    assert!(!source.contains("BitBlt"));
    assert!(source.contains("PrintWindow"));
    assert!(source.contains("win::capture(pid"));
}

#[test]
fn test_the_tab_pages_and_the_picture() {
    assert_eq!(ui::tab_number("/"), 1);
    assert_eq!(ui::tab_number("/2"), 2);
    assert_eq!(ui::tab_number("/2?x"), 1);
    assert!(ui::page(3).contains("<title>Tab 3</title>"));
    // a menu over the window, where it is on the screen; white where neither is
    let window = (10, 20, 2, 1, vec![1, 1, 1, 2, 2, 2]);
    let menu = (11, 21, 1, 1, vec![9, 9, 9]);
    let (w, h, rgb) = ui::compose(&[window, menu]);
    assert_eq!((w, h), (2, 2));
    assert_eq!(rgb, [1, 1, 1, 2, 2, 2, 255, 255, 255, 9, 9, 9]);
}

#[cfg(windows)]
#[test]
fn the_browser_and_the_pictures_are_named_as_pathlib_names_them() {
    // Python starts str(Path(browser)) unresolved, and prints str(Path(out) / name): "/" becomes "\", empty and
    // "." parts go, a UNC path keeps both its leading separators
    let args = ui::launch_command(
        std::path::Path::new("C:/out//./thoron.exe"),
        std::path::Path::new("C:\\w\\p"),
        "MAP * ~NOTFOUND",
        &[],
        "about:blank",
    );
    assert_eq!(args[0], "C:\\out\\thoron.exe");
    assert_eq!(
        crate::common::pure_path("\\\\srv\\share\\x.png"),
        "\\\\srv\\share\\x.png"
    );
    assert_eq!(
        crate::common::join("//srv/share/out", "a.png"),
        "\\\\srv\\share\\out\\a.png"
    );
}
