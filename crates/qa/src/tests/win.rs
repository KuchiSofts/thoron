// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The window helpers, without taking a picture of anything: a picture is only ever of the process's own
//! window, so asking for another program's window is refused before anything is drawn.

use crate::win::*;

#[test]
fn test_a_process_without_windows_has_none() {
    // the test program runs in a console that belongs to another process
    assert!(windows_of(std::process::id()).is_empty());
    assert!(browser_windows(std::process::id()).is_empty());
    assert!(dialogs(std::process::id()).is_empty());
}

#[test]
fn test_another_programs_window_is_never_taken() {
    let me = std::process::id();
    let other = top_level_windows()
        .into_iter()
        .find(|hwnd| window_pid(*hwnd) != me)
        .unwrap_or(0);
    let refused = capture(me, other);
    assert!(refused.err().unwrap().to_string().contains("is not one of process"));
    assert!(capture(0, 0).is_err());
}

#[test]
fn test_rectangles_and_pictures() {
    let r = Rect {
        left: 10,
        top: 20,
        right: 340,
        bottom: 420,
    };
    assert_eq!((r.width(), r.height()), (330, 400));
    let c = Capture {
        left: 0,
        top: 0,
        w: 1,
        h: 1,
        data: vec![1, 2, 3, 255],
    };
    assert_eq!(c.rgb(0, 0), (3, 2, 1));
    assert_eq!(c.to_rgb(), vec![3, 2, 1]);
}

#[test]
fn test_the_ui_automation_scripts_are_the_checks_own() {
    assert!(UIA_BUTTONS.contains("ControlType.Button"));
    assert!(UIA_BUTTONS.contains("[int]$env:THORON_PID"));
    assert!(UIA_MENU_ITEMS.contains("ControlType]::MenuItem"));
    assert!(UIA_PRESS.contains("InvokePattern"));
    assert!(UIA_PRESS.contains("$env:THORON_BUTTON"));
}
