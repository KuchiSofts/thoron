// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The tests of `thoron-qa-adblock-lists adblock-icon-check`: Thoron adblock, its shield in the address bar and the
//! toolbar: the offline check (ROADMAP P5.52, P5.71, P5.72, P5.88, P5.90).

use thoron_common::pyjson::{json, Value};

use super::{golden, repr};
use crate::adblock_icon_check::{self as ic, Picture};

// StepTests

#[test]
fn test_icon_and_count() {
    let before = json!({"name": "Thoron adblock: 0 blocked on this page"});
    let after = json!({"name": "Thoron adblock: 1 blocked on this page"});
    assert!(ic::icon_problems(&before, &after).is_empty());
    assert!(ic::icon_problems(&json!({}), &after)[0].contains("icon:"));
    assert!(ic::icon_problems(&before, &before)[0].contains("count:"));
    assert!(ic::icon_problems(&before, &json!({"name": "Thoron adblock: off on this site"}))[0].contains("count:"));
}

#[test]
fn test_a_closed_menu_opens_on_every_click() {
    // in turn: open, closed by the next click, open again
    assert!(ic::menu_problems(&[(false, true), (true, false), (false, true)], &[true; 3]).is_empty());
    // it closes by itself (lost focus off the screen): every click opens it again
    assert!(ic::menu_problems(&[(false, true); 6], &[true; 6]).is_empty());
    assert!(ic::menu_problems(&[(false, false); 6], &[true; 6])[0].contains("did not open"));
    // what the browser did: opened once, then the kept page never showed again
    let mut clicks = vec![(false, true)];
    clicks.extend([(false, false); 5]);
    let stuck = ic::menu_problems(&clicks, &[true; 6]);
    assert_eq!(stuck.len(), 1);
    assert!(stuck[0].contains("click(s) [2, 3, 4, 5, 6]"));
    assert!(ic::menu_problems(&[(false, true), (true, false)], &[true, false])[0].contains("did not answer"));
}

#[test]
fn test_the_ad_image() {
    assert!(ic::ad_image("ads.example").contains("http://ads.example/ad.png"));
}

#[test]
fn test_the_two_shields_are_told_apart_by_where_they_are() {
    // as seen in a test browser: the address bar's (24 px wide), then the toolbar's (34 px)
    let address = json!({"name": "Thoron adblock: 0 blocked on this page", "x": -3383, "w": 24});
    let toolbar = json!({"name": "Thoron adblock: 0 blocked on this page", "x": -3269, "w": 34});
    assert!(ic::is_toolbar(&toolbar, Some(&toolbar)));
    assert!(!ic::is_toolbar(&address, Some(&toolbar)));
    assert!(!ic::is_toolbar(&toolbar, None));
    assert_eq!(
        ic::where_(&[address.clone(), toolbar.clone()], Some(&toolbar)),
        (true, true)
    );
    assert_eq!(
        ic::where_(std::slice::from_ref(&toolbar), Some(&toolbar)),
        (false, true)
    );
    // without the toolbar's, the address bar's moves right, still not where the toolbar's was
    let mut moved = address.clone();
    moved["x"] = json!(-3347);
    assert_eq!(ic::where_(&[moved], Some(&toolbar)), (true, false));
    assert_eq!(ic::where_(&[], Some(&toolbar)), (false, false));
    assert!(toolbar["name"].as_str().unwrap().starts_with(ic::ICON));
}

#[test]
fn test_where_the_shield_is() {
    assert!(ic::place_problems("both", true, true).is_empty());
    assert!(ic::place_problems("address", true, false).is_empty());
    assert!(ic::place_problems("toolbar", false, true).is_empty());
    assert!(ic::place_problems("toolbar", true, true)[0].contains("still has a"));
    assert!(ic::place_problems("address", false, false)[0].contains("has no"));
    assert_eq!(ic::place_problems("both", false, false).len(), 2);
    // the first place set is not the default, so the step changes something; the last shows both shields
    assert_eq!(ic::PLACES, ["address", "toolbar", "both"]);
    assert!(ic::set_place("toolbar").contains("'toolbar'"));
}

#[test]
fn test_by_default_the_shield_is_in_the_toolbar_alone() {
    // the row below is a window with both shields; a new user data folder shows it without the address bar's
    let default: Vec<Value> = row()
        .into_iter()
        .enumerate()
        .filter(|(i, _)| *i != 1)
        .map(|(_, b)| b)
        .collect();
    assert!(ic::default_problems(1, &default).is_empty());
    assert_eq!(
        ic::default_problems(2, &row()),
        ["place: by default the shield is not in the toolbar alone (2 found: the address bar has one, the toolbar one)"]
    );
    // one shield, but the address bar's
    let address: Vec<Value> = row()
        .into_iter()
        .enumerate()
        .filter(|(i, _)| *i != 4)
        .map(|(_, b)| b)
        .collect();
    assert!(ic::default_problems(1, &address)[0].ends_with("(1 found: the address bar has one, the toolbar none)"));
    assert!(ic::default_problems(0, &[])[0].ends_with("(0 found: the address bar has none, the toolbar none)"));
}

/// The buttons of a test browser's window with a shield in the address bar and in the toolbar (P5.73).
fn row() -> Vec<Value> {
    vec![
        json!({"name": "Not secure", "x": -3838, "y": -3949, "w": 91, "h": 24}),
        json!({"name": "Thoron adblock: 0 blocked on this page", "x": -3395, "y": -3949, "w": 24, "h": 24}),
        json!({"name": "Share", "x": -3363, "y": -3949, "w": 24, "h": 24}),
        json!({"name": "Bookmark this tab", "x": -3331, "y": -3949, "w": 24, "h": 24}),
        json!({"name": "Thoron adblock: 0 blocked on this page", "x": -3286, "y": -3954, "w": 34, "h": 34}),
        json!({"name": "Thoron Labs - pinned", "x": -3250, "y": -3954, "w": 34, "h": 34}),
        json!({"name": "Sign in to Thoron?", "x": -3193, "y": -3954, "w": 146, "h": 34}),
        json!({"name": "Thoron", "x": -3042, "y": -3955, "w": 36, "h": 36}),
        json!({"name": "Minimize", "x": -3137, "y": -3999, "w": 45, "h": 39}),
    ]
}

fn moved(index: usize, x: i64) -> Vec<Value> {
    let mut row = row();
    row[index]["x"] = json!(x);
    row
}

fn position(setting: &str, value: &str, buttons: &[Value]) -> Vec<String> {
    ic::position_problems(setting, value, buttons).unwrap()
}

#[test]
fn test_where_in_the_toolbar() {
    assert!(position("toolbar-position", "address", &row()).is_empty());
    assert!(position("toolbar-position", "extensions", &row()).is_empty());
    assert!(position("toolbar-position", "menu", &row())[0].contains("next to the menu"));
    // moved next to the menu: last but one
    assert!(position("toolbar-position", "menu", &moved(4, -3080)).is_empty());
    assert!(position("toolbar-position", "address", &moved(4, -3220))[0].contains("button 2"));
}

#[test]
fn test_where_in_the_address_bar() {
    assert!(position("address-position", "start", &row()).is_empty());
    assert!(position("address-position", "icons", &row()).is_empty());
    assert!(position("address-position", "end", &row())[0].contains("far end"));
    let at_end = moved(1, -3300);
    assert!(position("address-position", "end", &at_end).is_empty());
    assert!(position("address-position", "icons", &at_end)[0].contains("far end"));
    assert!(position("address-position", "end", &row()[2..4])[0].contains("no shield"));
}

/// A picture of `width` x `height` px, grey, with white boxes (x, y, w, h) drawn on it.
fn capture(boxes: &[(i64, i64, i64, i64)], width: i64, height: i64) -> Picture {
    let mut data: Vec<u8> = [60u8, 60, 60, 255].repeat((width * height) as usize);
    for (x0, y0, w, h) in boxes {
        for y in *y0..y0 + h {
            for x in *x0..x0 + w {
                let i = ((y * width + x) * 4) as usize;
                data[i..i + 3].copy_from_slice(b"\xff\xff\xff");
            }
        }
    }
    Picture {
        left: 0,
        top: 0,
        w: width,
        h: height,
        data,
    }
}

#[test]
fn test_the_size_and_the_line() {
    let shield = json!({"name": "Thoron adblock: 2 blocked on this page", "x": 4, "y": 8, "w": 24, "h": 24});
    let star = json!({"name": "Bookmark this tab", "x": 36, "y": 8, "w": 24, "h": 24});
    let tool = json!({"name": "Thoron adblock: 2 blocked on this page", "x": 66, "y": 3, "w": 34, "h": 34});
    let pin = json!({"name": "Thoron Labs - pinned", "x": 104, "y": 3, "w": 34, "h": 34});
    let row = vec![shield.clone(), star.clone(), tool, pin];
    let toolbar_ink = [(76, 12, 14, 16), (113, 12, 16, 16)];
    let with = |boxes: &[(i64, i64, i64, i64)]| {
        let mut all = boxes.to_vec();
        all.extend(toolbar_ink);
        capture(&all, 150, 40)
    };
    // all of them about 16 px tall, in the middle of their place
    let good = with(&[(9, 12, 14, 16), (42, 12, 12, 16)]);
    assert!(ic::size_problems(&row, &good).is_empty());
    // what Thoron did before P5.73: 2 px right of and below its place
    let low = with(&[(11, 14, 14, 16), (42, 12, 12, 16)]);
    let found = ic::size_problems(&row, &low);
    assert!(
        found
            .iter()
            .any(|f| f.contains("address bar's shield is drawn +2.0 px off the line")),
        "{found:?}"
    );
    assert!(found.iter().any(|f| f.contains("sideways")), "{found:?}");
    assert!(!found.iter().any(|f| f.contains("toolbar")), "{found:?}");
    // smaller than the icon next to it
    let small = with(&[(11, 15, 10, 10), (42, 12, 12, 16)]);
    assert!(ic::size_problems(&row, &small).iter().any(|f| f.contains("10 px tall")));
    let ink = ic::ink(&good, &shield).unwrap();
    assert_eq!((ink.2, ink.3), (14, 16));
    assert!(ic::size_summary(&row, &good).contains("address bar 14x16 px"));
    assert!(ic::size_problems(&[shield, star], &good)[0].contains("no shield in the toolbar"));
}

#[test]
fn test_a_slow_menu() {
    assert!(ic::slow_problems(&[40, 120, 900]).is_empty());
    assert!(ic::slow_problems(&[40, 1400])[0].contains("[1400]"));
    assert!(ic::slow_problems(&[]).is_empty());
}

// what the Python check gave

#[test]
fn test_the_texts_are_the_python_checks() {
    let all: Vec<String> = ic::POSITIONS
        .iter()
        .map(|(setting, value)| repr(&position(setting, value, &row())))
        .collect();
    assert_eq!(format!("[{}]", all.join(", ")), golden::ICON_POSITIONS);
    let mut clicks = vec![(false, true)];
    clicks.extend([(false, false); 5]);
    assert_eq!(repr(&ic::menu_problems(&clicks, &[true, false])), golden::ICON_MENU);
    assert_eq!(repr(&ic::slow_problems(&[1400, 20, 1001])), golden::ICON_SLOW);
    assert_eq!(repr(&ic::place_problems("toolbar", true, false)), golden::ICON_PLACE);
    assert_eq!(ic::set_place("toolbar"), golden::ICON_SET_PLACE);
    assert_eq!(ic::set_choice("toolbar-position", "menu"), golden::ICON_SET_CHOICE);
    assert_eq!(ic::ad_image("ads.example"), golden::ICON_AD_IMAGE);
    // a shield that is not among the buttons of its own line is Python's ValueError
    let mut odd = row();
    odd[4]["x"] = json!(-4000);
    assert!(ic::position_problems("toolbar-position", "menu", &odd).is_err());
}

#[test]
fn test_buttons_are_read_and_sorted_as_ui_automation_gives_them() {
    use thoron_qa::uia::fake::{Node, World};
    use thoron_qa::uia::small_buttons;
    let button = |name: &str, x: f64, y: f64| Node::new(name).named(name).pid(7).at(x, y, 3.0, 4.0);
    let one = small_buttons(&World::new(vec![button("a", 1.0, 2.0)]), 7);
    assert_eq!(one, [json!({"name": "a", "x": 1, "y": 2, "w": 3, "h": 4})]);
    assert!(small_buttons(&World::new(Vec::new()), 7).is_empty());
    let world = World::new(vec![
        button("b", 9.0, 1.0),
        button("c", 1.0, 5.0),
        button("a", 2.0, 1.0),
    ]);
    let mut buttons = small_buttons(&world, 7);
    ic::sort_buttons(&mut buttons);
    let names: Vec<&str> = buttons.iter().map(|b| b["name"].as_str().unwrap()).collect();
    assert_eq!(names, ["a", "b", "c"]);
}

// P5.88: windows without a toolbar

#[test]
fn test_a_toolbarless_window_keeps_the_address_bars_shield() {
    assert!(ic::toolbarless_problems("pop-up", true, 1, 120).is_empty());
    assert_eq!(
        ic::toolbarless_problems("pop-up", false, 0, -1),
        ["pop-up: no pop-up opened"]
    );
    let none = ic::toolbarless_problems("app window", true, 0, -1);
    assert_eq!(none.len(), 1);
    assert!(none[0].contains("0 shield(s)"));
    let two = ic::toolbarless_problems("pop-up", true, 2, 90);
    assert!(two[0].contains("2 shield(s)"));
}

#[test]
fn test_a_toolbarless_windows_menu_must_open_in_time() {
    assert!(ic::toolbarless_problems("pop-up", true, 1, -1)[0].contains("did not open"));
    assert!(ic::toolbarless_problems("app window", true, 1, ic::SLOW_MS + 1)[0].contains("ms to open"));
    assert!(ic::toolbarless_problems("app window", true, 1, ic::SLOW_MS).is_empty());
}

#[test]
fn test_the_popup_is_opened_wider_than_the_menu() {
    let script = ic::open_popup();
    assert!(script.contains(&format!("http://{}/page.html", ic::PAGE_HOST)));
    assert!(script.contains("popup,width=560,height=460"));
    // the menu's window is under 450 px wide (`menu_window`), so the pop-up is never taken for it
    assert!(ic::POPUP_SIZE.0 > 450);
}

#[test]
fn test_the_app_is_installable_from_its_own_files_on_a_secure_origin() {
    // 127.0.0.1 is a secure origin as it is: no switch loosens that for the rest of the check
    assert_eq!(ic::app_page(4321), "http://127.0.0.1:4321/page.html");
    let manifest = thoron_common::pyjson::loads(&ic::app_manifest()).unwrap();
    assert_eq!(manifest.get("id"), Some(&json!("/page.html")));
    assert_eq!(manifest.get("display"), Some(&json!("standalone")));
    let files = ic::app_files();
    let paths: Vec<&str> = files.iter().map(|(path, _, _)| path.as_str()).collect();
    assert_eq!(paths, [ic::MANIFEST_PATH, ic::APP_ICON_PATH]);
    // an app is installed only with an icon of at least 144 px, and the one served is a PNG
    const { assert!(ic::APP_ICON_SIZE >= 144) };
    assert!(files[1].2.starts_with(b"\x89PNG\r\n\x1a\n"));
    assert!(ic::app_manifest().contains(&format!("{0}x{0}", ic::APP_ICON_SIZE)));
    assert!(ic::link_manifest().contains(ic::MANIFEST_PATH));
}

#[test]
fn test_a_window_without_a_toolbar_counts_what_its_own_page_blocked() {
    let kind = ic::TOOLBARLESS[0];
    assert!(ic::toolbarless_count_problems(kind, "Thoron adblock: 1 blocked on this page").is_empty());
    assert!(ic::toolbarless_count_problems(kind, "Thoron adblock: 0 blocked on this page")[0].contains("count"));
    assert!(!ic::toolbarless_count_problems(kind, "").is_empty());
    // the pop-up's own page asks for the image, through the handle its opener keeps
    assert!(ic::open_popup().contains("window.thoronPopup = window.open("));
    let script = ic::popup_ad_image(ic::PAGE_HOST);
    assert!(script.contains("window.thoronPopup") && script.contains("new w.Image()"));
    assert!(script.contains(&format!("http://{}/ad.png", ic::PAGE_HOST)));
}

// P5.90: a window started with --app

#[test]
fn test_the_app_flag_window_is_handed_to_the_running_browser_on_a_page_of_its_own() {
    let command = ic::app_flag_command(
        std::path::Path::new("out/thoron.exe"),
        std::path::Path::new("work/icon-1"),
    );
    assert_eq!(command[0], "out/thoron.exe");
    // the running browser's user data folder: the second start hands the window over and ends
    assert_eq!(command[1], "--user-data-dir=work/icon-1");
    assert_eq!(
        command[2],
        format!("--app=http://{}{}", ic::PAGE_HOST, ic::APP_FLAG_PATH)
    );
    assert_eq!(command.len(), 3);
    // not the pop-up's or the installed app's page: only this window's page asks for the ad image
    assert_ne!(ic::app_flag_page(), format!("http://{}/page.html", ic::PAGE_HOST));
    assert!(!ic::TOOLBARLESS.contains(&ic::APP_FLAG_KIND));
}

#[test]
fn test_the_title_bars_shield_takes_a_real_press() {
    let kind = ic::APP_FLAG_KIND;
    // HTTOP: the top edge, which resizes a restored window
    const HTTOP: i64 = 12;
    let edge = (HTTOP, HTTOP);
    assert!(ic::title_bar_problems(kind, ic::HTCLIENT, ic::HTCAPTION, edge).is_empty());
    // the shield's top lies below the resize edge (or the window is maximized): only the title bar beside it
    assert!(ic::title_bar_problems(kind, ic::HTCLIENT, ic::HTCAPTION, (ic::HTCLIENT, ic::HTCAPTION)).is_empty());
    // the title bar (HTCAPTION) at the shield: a press would drag the window instead
    assert!(ic::title_bar_problems(kind, ic::HTCAPTION, ic::HTCAPTION, edge)[0].contains("at the shield"));
    // the window's content beside it too: the shield would not be in a title bar (a toolbar's would pass alone)
    assert!(ic::title_bar_problems(kind, ic::HTCLIENT, ic::HTCLIENT, edge)[0].contains("not in a title bar"));
    // the shield's press area over the top edge: that part of the edge no longer resizes the window
    let found = ic::title_bar_problems(kind, ic::HTCLIENT, ic::HTCAPTION, (ic::HTCLIENT, HTTOP));
    assert_eq!(found.len(), 1);
    assert!(found[0].contains("top edge does not work over the shield"));
    // no answer from the window
    assert_eq!(ic::title_bar_problems(kind, -1, -1, (-1, -1)).len(), 2);
}

#[test]
fn test_the_app_flag_window_closes_with_the_browser_running_on() {
    assert!(ic::closed_problems(ic::APP_FLAG_KIND, true, true).is_empty());
    assert!(ic::closed_problems(ic::APP_FLAG_KIND, false, true)[0].contains("still there"));
    assert!(ic::closed_problems(ic::APP_FLAG_KIND, true, false)[0].contains("did not answer"));
    assert_eq!(ic::closed_problems(ic::APP_FLAG_KIND, false, false).len(), 2);
    // its shield is the title bar's, and the step's messages say so
    assert!(ic::toolbarless_problems(ic::APP_FLAG_KIND, true, 0, -1)[0].contains("title bar's"));
}

#[test]
fn test_the_test_app_leaves_nothing_on_the_desktop() {
    let kind = ic::TOOLBARLESS[1];
    assert!(ic::app_cleanup_problems(kind, None, &[]).is_empty());
    // a shortcut left behind fails the step, by its name
    let left = vec![format!("{}.lnk", ic::APP_NAME)];
    let found = ic::app_cleanup_problems(kind, None, &left);
    assert_eq!(found.len(), 1);
    assert!(found[0].contains("1 thing(s)") && found[0].contains(ic::APP_NAME));
    // an uninstall that failed fails it too
    assert!(ic::app_cleanup_problems(kind, Some("no such app"), &[])[0].contains("not uninstalled"));
    // the manifest gives the app the name its shortcuts are known by
    assert!(ic::app_manifest().contains(&format!("\"name\": \"{}\"", ic::APP_NAME)));
}

#[test]
fn test_only_the_checks_own_app_shortcuts_and_entries_are_taken_away() {
    // Windows numbers a second shortcut of the same name
    assert!(ic::is_app_shortcut(&format!("{}.lnk", ic::APP_NAME)));
    assert!(ic::is_app_shortcut(&format!("{} (21).lnk", ic::APP_NAME)));
    assert!(ic::is_app_shortcut(&format!("{} (2).LNK", ic::APP_NAME)));
    // not a shortcut, or another name
    assert!(!ic::is_app_shortcut(&format!("{}.url", ic::APP_NAME)));
    assert!(!ic::is_app_shortcut(&format!("My {}.lnk", ic::APP_NAME)));
    assert!(!ic::is_app_shortcut("Thoron.lnk"));
    // what was there before the check is never its own
    let before = vec!["a.lnk".to_string()];
    let now = vec!["a.lnk".to_string(), "b.lnk".to_string()];
    assert_eq!(ic::left_behind(&before, &now), vec!["b.lnk".to_string()]);
    assert!(ic::left_behind(&now, &before).is_empty());
    // the entries among the installed apps that reg query printed, keys directly under Uninstall only
    let printed = "\r\nHKEY_CURRENT_USER\\Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\abc123\r\n    \
                   DisplayName    REG_SZ    Thoron check app\r\n\r\nHKEY_CURRENT_USER\\Software\\Microsoft\\Windows\\\
                   CurrentVersion\\Uninstall\\abc123\\Sub\r\nEnd of search: 1 match(es) found.\r\n";
    assert_eq!(
        ic::uninstall_keys(printed),
        vec!["HKEY_CURRENT_USER\\Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\abc123".to_string()]
    );
}
