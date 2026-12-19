// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! `thoron-qa-adblock-lists adblock-icon-check`: Thoron adblock, its shield in the address bar and in the toolbar,
//! checked end to end and offline (ROADMAP P5.52, P5.71, P5.72, P5.73, P5.88, P5.90). Windows only. The browser runs
//! with a window, off the screen; the shield is found with UI Automation and clicked with the mouse messages a click
//! sends to the window (the real mouse is not moved); a picture is taken of the browser's own window only. The steps
//! and the command line: [`crate::texts::ICON_DOC`]. Its [`toolbar_buttons`], [`row`], [`windows`] and [`menu_window`]
//! are what the mail place check uses too.

use std::io::Write;
use std::path::Path;

#[cfg(windows)]
use thoron_common::pyjson::json;
use thoron_common::pyjson::Value;
use thoron_common::{pysort, python};
use thoron_qa::adblock_cosmetic_check::NO_HTTPS_FIRST;
use thoron_qa::error::{Error, Result};
use thoron_qa::py;

use crate::common::{self, get, number_of};

pub const PAGE_HOST: &str = "icon-check.test";
/// What a shield says, and so its name ("Thoron adblock: 3 blocked on this page"), the address bar's and the
/// toolbar's alike: they are told apart by where they are (the toolbar's is right of the address bar). Only
/// buttons count: chrome://adblock's tab and page are named "Thoron adblock" too.
pub const ICON: &str = "Thoron adblock:";
/// Where the shield is, in the order the check sets it, starting from the default (the toolbar alone, P5.87):
/// every step changes it, and the last one shows both shields, which the steps after it measure.
pub const PLACES: [&str; 3] = ["address", "toolbar", "both"];
/// A menu that opens later than this after a click fails.
pub const SLOW_MS: i64 = 1000;
pub const MENU_URL: &str = "chrome://adblock-menu.top-chrome/";
pub const SETTLE_S: f64 = 3.0;
pub const CLICKS: usize = 6;
/// P5.73: where in the toolbar and the address bar the shield sits, in the order the check sets it; the last of
/// each setting is its default.
pub const POSITIONS: [(&str, &str); 6] = [
    ("toolbar-position", "address"),
    ("toolbar-position", "menu"),
    ("toolbar-position", "extensions"),
    ("address-position", "end"),
    ("address-position", "start"),
    ("address-position", "icons"),
];

/// `SET_PLACE % place`: chrome://adblock's choice of where the shield is, as a person changes it.
pub fn set_place(place: &str) -> String {
    format!(
        "(() => {{ const s = document.getElementById('shield-place'); s.value = '{place}'; \
         s.dispatchEvent(new Event('change')); return s.value; }})()"
    )
}

/// `SET_CHOICE % (setting, value)`.
pub fn set_choice(setting: &str, value: &str) -> String {
    format!(
        "(() => {{ const s = document.getElementById('{setting}'); s.value = '{value}'; \
         s.dispatchEvent(new Event('change')); return s.value; }})()"
    )
}

fn n(value: &Value, key: &str) -> f64 {
    get(value, key).and_then(number_of).unwrap_or(0.0)
}

/// `b[key]` as the Python number it is (an int stays exact), 0.0 when there is none.
fn exact(value: &Value, key: &str) -> python::Number {
    get(value, key)
        .and_then(py::number)
        .unwrap_or(python::Number::Float(0.0))
}

fn name(value: &Value) -> String {
    get(value, "name").map(py::str).unwrap_or_default()
}

/// `shield` is the toolbar's: where the toolbar's was seen (`toolbar`) before the place was changed.
pub fn is_toolbar(shield: &Value, toolbar: Option<&Value>) -> bool {
    toolbar.is_some_and(|t| (n(shield, "x") - n(t, "x")).abs() <= 4.0 && (n(shield, "w") - n(t, "w")).abs() <= 4.0)
}

/// Whether the address bar and the toolbar have a shield, among the shields `found`.
pub fn where_(found: &[Value], toolbar: Option<&Value>) -> (bool, bool) {
    (
        found.iter().any(|s| !is_toolbar(s, toolbar)),
        found.iter().any(|s| is_toolbar(s, toolbar)),
    )
}

/// What the page runs: an image from the ad host, which the blocker stops.
pub fn ad_image(host: &str) -> String {
    format!(
        "(() => {{ const i = new Image(); i.src = 'http://{host}/ad.png?' + Date.now(); document.body.append(i); \
         return 1; }})()"
    )
}

/// The "icon" and "count" steps: the shield before and after the ad image was stopped.
pub fn icon_problems(before: &Value, after: &Value) -> Vec<String> {
    let mut out = Vec::new();
    if !py::truthy_of(get(before, "name")) {
        out.push("icon: there is no shield before anything is blocked".into());
    }
    let said = get(after, "name").map(py::str).unwrap_or_default();
    if !said.ends_with("blocked on this page") || said.starts_with(&format!("{ICON} 0 ")) {
        out.push(format!(
            "count: the shield says {} once the ad image was stopped",
            py::repr_of(get(after, "name"))
        ));
    }
    out
}

/// Where the shield is before chrome://adblock is touched: in the toolbar alone (P5.87). `shields` is how many
/// UI Automation found, `buttons` the window's small buttons, which tell whose a shield is by its height.
pub fn default_problems(shields: usize, buttons: &[Value]) -> Vec<String> {
    let (address, toolbar) = split_shields(buttons);
    if shields == 1 && address.is_none() && toolbar.is_some() {
        return Vec::new();
    }
    let has = |shield: Option<&Value>| if shield.is_some() { "one" } else { "none" };
    vec![format!(
        "place: by default the shield is not in the toolbar alone ({shields} found: the address bar has {}, the \
         toolbar {})",
        has(address),
        has(toolbar)
    )]
}

/// Where the shield is with chrome://adblock's choice `place`: `address`, `toolbar`, whether each has one.
pub fn place_problems(place: &str, address: bool, toolbar: bool) -> Vec<String> {
    let (want_address, want_toolbar) = (place != "toolbar", place != "address");
    let shown = thoron_common::python::repr(place);
    let mut out = Vec::new();
    if address != want_address {
        out.push(format!(
            "place: with {shown}, the address bar {} shield",
            if want_address { "has no" } else { "still has a" }
        ));
    }
    if toolbar != want_toolbar {
        out.push(format!(
            "place: with {shown}, the toolbar {} shield",
            if want_toolbar { "has no" } else { "still has a" }
        ));
    }
    out
}

/// `opened_ms`: how long each click that opened the menu took to show it.
pub fn slow_problems(opened_ms: &[i64]) -> Vec<String> {
    let slow: Vec<i64> = opened_ms.iter().copied().filter(|ms| *ms > SLOW_MS).collect();
    if slow.is_empty() {
        Vec::new()
    } else {
        vec![format!(
            "fast: the menu took {} ms to open (more than {SLOW_MS} ms)",
            common::repr_ints(&slow)
        )]
    }
}

/// P5.88: the windows without a toolbar the check opens, as the step names them: a pop-up the page opens, and the
/// window of the page installed as an app. A window started with `--app` alone is [`APP_FLAG_KIND`] (P5.90).
pub const TOOLBARLESS: [&str; 2] = ["pop-up", "app window"];
/// The name the page installed as an app has: Windows names its shortcuts after it.
pub const APP_NAME: &str = "Thoron check app";
/// P5.90: a window started with `--app`, for a page that is not an installed app: upstream gives it neither a
/// toolbar nor an address bar, and Thoron shows the shield in its title bar.
pub const APP_FLAG_KIND: &str = "--app window";
/// Its page has a path of its own, so that only that window's page asks for the ad image (the server answers
/// every path with the test page).
pub const APP_FLAG_PATH: &str = "/app-flag.html";
/// What Windows is told is at a point where a press goes to the window's own content (WM_NCHITTEST).
pub const HTCLIENT: i64 = 1;
/// What Windows is told is at a point of the title bar, which a press drags.
pub const HTCAPTION: i64 = 2;
/// The page a window without a toolbar shows, and the size it is opened at (wider than the menu's window, which
/// is how the menu is told from it).
pub const POPUP_SIZE: (i32, i32) = (560, 460);

/// Where the check's server answers with the app's manifest and icon (P5.88).
pub const MANIFEST_PATH: &str = "/app.webmanifest";
pub const APP_ICON_PATH: &str = "/app-icon.png";
/// The app's icon is this wide and high: an app is installed only with an icon of at least 144 px.
pub const APP_ICON_SIZE: u32 = 192;

/// The app's page: on 127.0.0.1, which is a secure origin as it is (an app is installed only from one), so no
/// switch has to loosen that for the rest of the check.
pub fn app_page(page_port: u16) -> String {
    format!("http://127.0.0.1:{page_port}/page.html")
}

/// The manifest of the test page as an app; its `id` is the page, so the app's ID is [`app_page`].
pub fn app_manifest() -> String {
    format!(
        r#"{{"id": "/page.html", "name": "{APP_NAME}", "start_url": "/page.html", "scope": "/", "display": "standalone", "icons": [{{"src": "{APP_ICON_PATH}", "sizes": "{APP_ICON_SIZE}x{APP_ICON_SIZE}", "type": "image/png"}}]}}"#
    )
}

/// The files the check's server adds to its page: the app's manifest and its icon (one colour).
pub fn app_files() -> Vec<(String, String, Vec<u8>)> {
    let pixels = (APP_ICON_SIZE * APP_ICON_SIZE) as usize;
    let rgb: Vec<u8> = [0x2f, 0x6f, 0xb5].repeat(pixels);
    vec![
        (
            MANIFEST_PATH.to_string(),
            "application/manifest+json".to_string(),
            app_manifest().into_bytes(),
        ),
        (
            APP_ICON_PATH.to_string(),
            "image/png".to_string(),
            crate::pngfile::encode(APP_ICON_SIZE, APP_ICON_SIZE, &rgb),
        ),
    ]
}

/// The script that links the page to the server's manifest, so that it can be installed as an app.
pub fn link_manifest() -> String {
    format!(
        "(() => {{ const l = document.createElement('link'); l.rel = 'manifest'; l.href = '{MANIFEST_PATH}'; \
         document.head.append(l); return true; }})()"
    )
}

/// The script that opens the pop-up from the page, as a click on a sign-in link does.
pub fn open_popup() -> String {
    format!(
        "(() => !!(window.thoronPopup = window.open('http://{PAGE_HOST}/page.html', 'thoron_popup', \
         'popup,width={},height={}')))()",
        POPUP_SIZE.0, POPUP_SIZE.1
    )
}

/// The script, run in the page that opened the pop-up, that makes the pop-up's own page ask for the ad image
/// ([`ad_image`]), so that the pop-up's shield counts it.
pub fn popup_ad_image(host: &str) -> String {
    format!(
        "(() => {{ const w = window.thoronPopup; const i = new w.Image(); \
         i.src = 'http://{host}/ad.png?' + Date.now(); w.document.body.append(i); return 1; }})()"
    )
}

/// `kind`'s shield once its own page asked for the ad image: it says what it blocked there (P5.88).
pub fn toolbarless_count_problems(kind: &str, said: &str) -> Vec<String> {
    if said.ends_with("blocked on this page") && !said.starts_with(&format!("{ICON} 0 ")) {
        return Vec::new();
    }
    vec![format!(
        "{kind} count: its shield says {said:?} once its page's ad image was stopped"
    )]
}

/// `kind` is a window without a toolbar (P5.88): whether it opened, how many shields it has (the address bar's,
/// or the title bar's, is expected, whatever "Where the shield is" says, here "in the toolbar only"), and how
/// long its menu took to open after a click on it (-1: it did not).
pub fn toolbarless_problems(kind: &str, opened: bool, shields: usize, menu_ms: i64) -> Vec<String> {
    if !opened {
        return vec![format!("{kind}: no {kind} opened")];
    }
    let mut out = Vec::new();
    if shields != 1 {
        out.push(format!(
            "{kind}: {shields} shield(s) in it, one expected: its address bar's or title bar's, as it has no toolbar"
        ));
    }
    if shields > 0 && menu_ms < 0 {
        out.push(format!("{kind}: a click on its shield did not open the blocker's menu"));
    }
    if menu_ms > SLOW_MS {
        out.push(format!("{kind}: the menu took {menu_ms} ms to open"));
    }
    out
}

/// The page the window started with `--app` shows (P5.90).
pub fn app_flag_page() -> String {
    format!("http://{PAGE_HOST}{APP_FLAG_PATH}")
}

/// The command line that opens [`app_flag_page`] in a window started with `--app`, as a shortcut does: the
/// browser again, on the running browser's user data folder, so it hands the window to the running browser and
/// ends.
pub fn app_flag_command(browser: &Path, profile: &Path) -> Vec<String> {
    vec![
        browser.display().to_string(),
        format!("--user-data-dir={}", profile.display()),
        format!("--app={}", app_flag_page()),
    ]
}

/// P5.90: Windows asked what is at the middle of the title bar's shield (`hit`, WM_NCHITTEST) must hear "the
/// window's content" (HTCLIENT), so that a real press opens the menu instead of dragging the window. The check's
/// own clicks are posted to the window and never ask, so they would not show it. One shield's width left of it
/// (`beside`, the title) it must hear "the title bar" (HTCAPTION): the shield is in the title bar, and the
/// question can be answered otherwise. On the shield's top row (`edge`: inside the shield, near its left side,
/// and one shield's width left of it, on the title), where the window's top resize edge also runs: where the
/// title there answers a resize edge (HTTOP), the shield must answer the same, so that edge still resizes the
/// window; where the title answers the title bar, the shield's top lies below the edge and nothing more is asked.
pub fn title_bar_problems(kind: &str, hit: i64, beside: i64, edge: (i64, i64)) -> Vec<String> {
    let mut out = Vec::new();
    if hit != HTCLIENT {
        out.push(format!(
            "{kind} title bar: Windows is told {hit} at the shield, not {HTCLIENT} (the window's content): a press \
             there would not reach it"
        ));
    }
    if beside != HTCAPTION {
        out.push(format!(
            "{kind} title bar: Windows is told {beside} left of the shield, not {HTCAPTION} (the title bar): the \
             shield is not in a title bar"
        ));
    }
    let (above, above_title) = edge;
    if above_title != HTCAPTION && above != above_title {
        out.push(format!(
            "{kind} title bar: Windows is told {above} on the shield's top row and {above_title} beside it on the \
             title: the window's top edge does not work over the shield as it does over the title"
        ));
    }
    out
}

/// Whether a file is a shortcut Windows made for the test app: its name starts with the app's name (Windows adds
/// " (2)" and so on for a second one) and it is a `.lnk`.
pub fn is_app_shortcut(file_name: &str) -> bool {
    file_name.starts_with(APP_NAME) && file_name.to_ascii_lowercase().ends_with(".lnk")
}

/// What the check itself left: the items of `now` that were not in `before` (a shortcut or entry that was already
/// there is never the check's, and is kept).
pub fn left_behind(before: &[String], now: &[String]) -> Vec<String> {
    now.iter().filter(|item| !before.contains(item)).cloned().collect()
}

/// The keys of the entries among the installed apps that `reg query <Uninstall key> /s /f <APP_NAME> /d` printed:
/// the lines that name a key directly under the Uninstall key.
pub fn uninstall_keys(reg_output: &str) -> Vec<String> {
    const UNINSTALL: &str = "HKEY_CURRENT_USER\\Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\";
    reg_output
        .lines()
        .map(str::trim)
        .filter(|line| line.len() > UNINSTALL.len() && line.starts_with(UNINSTALL))
        .filter(|line| !line[UNINSTALL.len()..].contains('\\'))
        .map(String::from)
        .collect()
}

/// The app installed for the app window step is taken off again, with the shortcuts Windows was given for it:
/// a check leaves nothing on the person's desktop or Start menu. `uninstall` is the uninstall's error, if it had
/// one; `left` the app's shortcuts still there afterwards that were not there before the check installed it.
pub fn app_cleanup_problems(kind: &str, uninstall: Option<&str>, left: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    if let Some(e) = uninstall {
        out.push(format!("{kind}: the app was not uninstalled: {e}"));
    }
    if !left.is_empty() {
        out.push(format!(
            "{kind}: the app left {} thing(s) on the desktop, in the Start menu or among the installed apps: {}",
            left.len(),
            left.join(", ")
        ));
    }
    out
}

/// P5.90: the window closed (`gone`), and the browser still answered afterwards (`answered`): the title bar's
/// shield goes with its window's browser.
pub fn closed_problems(kind: &str, gone: bool, answered: bool) -> Vec<String> {
    let mut out = Vec::new();
    if !gone {
        out.push(format!(
            "{kind} closed: the window was asked to close and is still there"
        ));
    }
    if !answered {
        out.push(format!(
            "{kind} closed: the browser did not answer after the window closed"
        ));
    }
    out
}

/// `clicks`: for each click, whether the menu's window was open before it, and whether it showed after it. A
/// click on a closed menu must open it; a click on an open one may close it.
pub fn menu_problems(clicks: &[(bool, bool)], answered: &[bool]) -> Vec<String> {
    let mut out = Vec::new();
    if clicks.first().is_none_or(|c| !c.1) {
        out.push("menu: a click on the shield did not open the blocker's menu".into());
    }
    let missed: Vec<i64> = clicks
        .iter()
        .enumerate()
        .filter(|(_, (before, shown))| !before && !shown)
        .map(|(n, _)| n as i64 + 1)
        .collect();
    if !clicks.is_empty() && !missed.is_empty() && missed != [1] {
        out.push(format!(
            "again: the menu was closed and did not open on click(s) {} of {}",
            common::repr_ints(&missed),
            clicks.len()
        ));
    }
    if !answered.iter().all(|a| *a) {
        out.push(format!(
            "again: the browser did not answer after some clicks ({})",
            common::repr_bools(answered)
        ));
    }
    out
}

/// `repr()` of the list of clicks: `[(False, True), (True, False)]`.
pub fn repr_clicks(clicks: &[(bool, bool)]) -> String {
    let b = |x: bool| if x { "True" } else { "False" };
    let parts: Vec<String> = clicks.iter().map(|(x, y)| format!("({}, {})", b(*x), b(*y))).collect();
    format!("[{}]", parts.join(", "))
}

/// The command line of the browser with a window, off the screen.
pub fn launch_command(browser: &Path, profile: &Path, port: u16, host: &str) -> Vec<String> {
    vec![
        browser.display().to_string(),
        format!("--user-data-dir={}", profile.display()),
        "--no-first-run".into(),
        "--no-default-browser-check".into(),
        "--disable-default-apps".into(),
        "--disable-background-networking".into(),
        "--disable-component-update".into(),
        format!("--disable-features={NO_HTTPS_FIRST}"),
        "--enable-features=ThoronNativeAdblock".into(),
        format!(
            "--host-resolver-rules=MAP {PAGE_HOST} 127.0.0.1:{port}, MAP {host} 127.0.0.1:{port}, MAP * ~NOTFOUND, \
             EXCLUDE 127.0.0.1"
        ),
        // off the screen: the check needs a real window, not the person's attention
        "--window-position=-4000,-4000".into(),
        "--window-size=1000,700".into(),
        "--remote-debugging-address=127.0.0.1".into(),
        "--remote-debugging-port=0".into(),
        // PWA.install and PWA.launch, for the app window step (P5.88)
        "--enable-devtools-pwa-handler".into(),
        "about:blank".into(),
    ]
}

/// The address bar's shield (as tall as the address bar's icons) and the toolbar's (as tall as its buttons).
pub fn split_shields(buttons: &[Value]) -> (Option<&Value>, Option<&Value>) {
    let shields: Vec<&Value> = buttons.iter().filter(|b| name(b).starts_with(ICON)).collect();
    (
        shields.iter().copied().find(|b| n(b, "h") < 30.0),
        shields.iter().copied().find(|b| n(b, "h") >= 30.0),
    )
}

/// `_row()`: the buttons on the same line as `reference` (their middles at most 6 px apart), left to right.
pub fn row<'a>(buttons: &'a [Value], reference: &Value) -> Vec<&'a Value> {
    let middle = n(reference, "y") + n(reference, "h") / 2.0;
    let mut out: Vec<&Value> = buttons
        .iter()
        .filter(|b| (n(b, "y") + n(b, "h") / 2.0 - middle).abs() <= 6.0)
        .collect();
    pysort::sort(&mut out, |a, b| python::num_lt(exact(a, "x"), exact(b, "x")));
    out
}

fn short_names(buttons: &[&Value]) -> String {
    let names: Vec<String> = buttons.iter().map(|b| name(b).chars().take(22).collect()).collect();
    common::repr_list(&names)
}

/// `list.index(item)`: where `item` is among `list` (by ==), or Python's ValueError.
fn index(list: &[&Value], item: &Value) -> Result<usize> {
    list.iter()
        .position(|b| py::eq(b, item))
        .ok_or_else(|| Error::Value(format!("{} is not in list", py::repr(item))))
}

/// P5.73: whether the shield is where `setting` = `value` puts it, by the order of the buttons.
pub fn position_problems(setting: &str, value: &str, buttons: &[Value]) -> Result<Vec<String>> {
    let (address, toolbar) = split_shields(buttons);
    let shown = thoron_common::python::repr(value);
    if setting == "toolbar-position" {
        let Some(toolbar) = toolbar else {
            return Ok(vec![format!(
                "position: no shield in the toolbar with {setting} {shown}"
            )]);
        };
        // the toolbar's buttons right of the address bar (the window's own buttons are on another line)
        let right: Vec<&Value> = row(buttons, toolbar)
            .into_iter()
            .filter(|b| n(b, "h") >= 30.0 && address.is_none_or(|a| n(b, "x") > n(a, "x")))
            .collect();
        let names = short_names(&right);
        let at = index(&right, toolbar)?;
        if value == "address" && at != 0 {
            return Ok(vec![format!(
                "position: 'right after the address bar', but the shield is button {} there ({names})",
                at + 1
            )]);
        }
        if value == "menu" && at as i64 != right.len() as i64 - 2 {
            return Ok(vec![format!(
                "position: 'next to the menu', but the shield is not right before it ({names})"
            )]);
        }
        if value == "extensions" && at + 1 == right.len() {
            return Ok(vec![format!(
                "position: 'after the extensions', but the shield is last ({names})"
            )]);
        }
        return Ok(Vec::new());
    }
    let Some(address) = address else {
        return Ok(vec![format!(
            "position: no shield in the address bar with {setting} {shown}"
        )]);
    };
    // the address bar's icons (its security chip, wider, is not one)
    let icons: Vec<&Value> = row(buttons, address)
        .into_iter()
        .filter(|b| n(b, "h") < 30.0 && n(b, "w") <= 40.0)
        .collect();
    let names = short_names(&icons);
    let at = index(&icons, address)?;
    if value == "end" && at + 1 != icons.len() {
        return Ok(vec![format!(
            "position: 'at the far end', but the shield is icon {} of {} ({names})",
            at + 1,
            icons.len()
        )]);
    }
    if value == "start" && at != 0 {
        return Ok(vec![format!(
            "position: 'before the other icons', but the shield is icon {} ({names})",
            at + 1
        )]);
    }
    if value == "icons" && icons.len() > 1 && at + 1 == icons.len() {
        return Ok(vec![format!(
            "position: 'with the other icons', but the shield is at the far end ({names})"
        )]);
    }
    Ok(Vec::new())
}

/// A picture of a window, as `_capture()` gives it: where it is, its size, its pixels (BGRA, the top row first).
#[derive(Clone, Debug, PartialEq)]
pub struct Picture {
    pub left: i64,
    pub top: i64,
    pub w: i64,
    pub h: i64,
    pub data: Vec<u8>,
}

/// What is drawn inside a button: (middle x, middle y on the screen, width, height).
pub type Ink = (f64, f64, i64, i64);

/// The middle (x, y, on the screen) and the size (width, height) of what is drawn inside `button`: the pixels
/// clearly unlike the button's own background.
pub fn ink(capture: &Picture, button: &Value) -> Option<Ink> {
    let (width, data) = (capture.w, &capture.data);
    let (bx, by, bw, bh) = (
        n(button, "x") as i64,
        n(button, "y") as i64,
        n(button, "w") as i64,
        n(button, "h") as i64,
    );
    let (x0, y0) = (bx - capture.left, by - capture.top);
    if x0 < 0 || y0 < 0 || x0 + bw > width || y0 + bh > capture.h {
        return None;
    }
    let pixel = |x: i64, y: i64| {
        let i = ((y * width + x) * 4) as usize;
        [data[i], data[i + 1], data[i + 2]]
    };
    let background = pixel(x0 + 1, y0 + 1);
    let (mut xs, mut ys) = (Vec::new(), Vec::new());
    for y in y0 + 1..y0 + bh - 1 {
        for x in x0 + 1..x0 + bw - 1 {
            let p = pixel(x, y);
            let distance: i64 = p
                .iter()
                .zip(background)
                .map(|(a, b)| (*a as i64 - b as i64).abs())
                .sum();
            if distance > 120 {
                xs.push(x);
                ys.push(y);
            }
        }
    }
    let (min_x, max_x) = (*xs.iter().min()?, *xs.iter().max()?);
    let (min_y, max_y) = (*ys.iter().min()?, *ys.iter().max()?);
    Some((
        (min_x + max_x) as f64 / 2.0 + capture.left as f64,
        (min_y + max_y) as f64 / 2.0 + capture.top as f64,
        max_x - min_x + 1,
        max_y - min_y + 1,
    ))
}

/// The icons next to a shield: the same height, on its line, not a shield, not a wide chip.
fn neighbours<'a>(buttons: &'a [Value], shield: &Value) -> Vec<&'a Value> {
    row(buttons, shield)
        .into_iter()
        .filter(|b| {
            !std::ptr::eq(*b, shield)
                && !name(b).starts_with(ICON)
                && (n(b, "h") - n(shield, "h")).abs() <= 2.0
                && n(b, "w") <= 40.0
        })
        .collect()
}

/// Each shield's drawing in the middle of its place as the icons next to it are (1 px), and as tall (2 px).
pub fn size_problems(buttons: &[Value], capture: &Picture) -> Vec<String> {
    let mut out = Vec::new();
    let (address, toolbar) = split_shields(buttons);
    for (shield, place) in [(address, "address bar"), (toolbar, "toolbar")] {
        let Some(shield) = shield else {
            out.push(format!("size: no shield in the {place}"));
            continue;
        };
        let Some(mine) = ink(capture, shield) else {
            out.push(format!("size: the {place}'s shield draws nothing"));
            continue;
        };
        let drawn: Vec<(&Value, Ink)> = neighbours(buttons, shield)
            .into_iter()
            .filter_map(|b| ink(capture, b).map(|d| (b, d)))
            .collect();
        if drawn.is_empty() {
            continue;
        }
        // how far each drawing is from the middle of its own place, down; the shield's against its neighbours'
        let offsets: Vec<f64> = drawn.iter().map(|(b, d)| d.1 - (n(b, "y") + n(b, "h") / 2.0)).collect();
        let offsets = python::sorted(&offsets);
        let theirs = offsets[offsets.len() / 2];
        let own = mine.1 - (n(shield, "y") + n(shield, "h") / 2.0);
        if (own - theirs).abs() > 1.0 {
            out.push(format!(
                "size: the {place}'s shield is drawn {:+.1} px off the line of the icons next to it",
                own - theirs
            ));
        }
        let sideways = mine.0 - (n(shield, "x") + n(shield, "w") / 2.0);
        if sideways.abs() > 1.0 {
            out.push(format!(
                "size: the {place}'s shield is drawn {sideways:+.1} px off the middle of its place, sideways"
            ));
        }
        let heights: Vec<i64> = drawn.iter().map(|(_, d)| d.3).collect();
        let (low, high) = (
            heights.iter().min().copied().unwrap_or(0),
            heights.iter().max().copied().unwrap_or(0),
        );
        if mine.3 < low - 2 || mine.3 > high + 2 {
            out.push(format!(
                "size: the {place}'s shield is {} px tall, the icons next to it {}",
                mine.3,
                common::repr_ints(&heights)
            ));
        }
    }
    out
}

/// What the size step prints.
pub fn size_summary(buttons: &[Value], capture: &Picture) -> String {
    let (address, toolbar) = split_shields(buttons);
    let mut parts = Vec::new();
    for (shield, place) in [(address, "address bar"), (toolbar, "toolbar")] {
        let Some(shield) = shield else { continue };
        let Some(d) = ink(capture, shield) else { continue };
        let near: Vec<String> = neighbours(buttons, shield)
            .into_iter()
            .filter_map(|b| ink(capture, b))
            .map(|n| format!("{}x{}", n.2, n.3))
            .collect();
        parts.push(format!(
            "{place} {}x{} px (next to it: {})",
            d.2,
            d.3,
            common::repr_list(&near)
        ));
    }
    if parts.is_empty() {
        "no shield drawn".into()
    } else {
        parts.join("; ")
    }
}

/// The buttons sorted top to bottom, then left to right.
pub fn sort_buttons(buttons: &mut [Value]) {
    // key=lambda b: (b["y"], b["x"]): the tuples compared as Python compares them
    let key = |b: &Value| (exact(b, "y"), exact(b, "x"));
    pysort::sort_by_key(
        buttons,
        key,
        |a, b| {
            if python::num_eq(a.0, b.0) {
                python::num_lt(a.1, b.1)
            } else {
                python::num_lt(a.0, b.0)
            }
        },
        false,
    );
}

#[cfg(windows)]
pub use windows::{menu_window, run, toolbar_buttons, windows};

#[cfg(windows)]
mod windows {
    use super::*;
    pub use thoron_qa::adblock_icon_check::{menu_window, windows};
    use thoron_qa::adblock_site_switch_check::{devtools_port, open};
    use thoron_qa::cdp::WebSocket;
    use thoron_qa::win::{self, Hwnd};

    use crate::adblock_trust_check::{finish_run, Server};
    use crate::common::Steps;

    fn need(value: &Value, key: &str) -> Result<f64> {
        get(value, key).and_then(number_of).ok_or_else(|| Error::key(key))
    }

    /// `toolbar_buttons()`: every small button of the browser's windows, top to bottom, then left to right. UI
    /// Automation now and then answers with nothing while the window lays itself out: asked up to three times.
    pub fn toolbar_buttons(pid: u32) -> Result<Vec<Value>> {
        let mut found = Vec::new();
        for _ in 0..3 {
            found = win::small_buttons(pid)?;
            let mut shield = false;
            for b in &found {
                let name = get(b, "name").ok_or_else(|| Error::key("name"))?;
                if py::str(name).starts_with(ICON) {
                    shield = true;
                    break;
                }
            }
            if shield {
                break;
            }
            py::sleep(1.0);
        }
        sort_buttons(&mut found);
        Ok(found)
    }

    /// `_capture()`: the window as it is drawn (also off the screen); black when it could not be drawn.
    fn capture(pid: u32, hwnd: Hwnd) -> Picture {
        match win::capture(pid, hwnd) {
            Ok(c) => Picture {
                left: c.left as i64,
                top: c.top as i64,
                w: c.w as i64,
                h: c.h as i64,
                data: c.data,
            },
            Err(_) => {
                let r = win::window_rect(hwnd);
                let (w, h) = (r.width().max(0) as i64, r.height().max(0) as i64);
                Picture {
                    left: r.left as i64,
                    top: r.top as i64,
                    w,
                    h,
                    data: vec![0; (w * h * 4) as usize],
                }
            }
        }
    }

    struct Browser {
        pid: u32,
    }

    impl Browser {
        fn shields(&self, tries: u32) -> Result<Vec<Value>> {
            win::shields(self.pid, tries)
        }

        /// The shield a person sees: the left one, which is the toolbar's unless the address bar has one too ({}
        /// when there is none).
        fn shield(&self) -> Result<Value> {
            Ok(self.shields(24)?.into_iter().next().unwrap_or_else(|| json!({})))
        }

        /// How long the menu took to show from the press at `start`, in ms; -1: not within 1.7 s.
        fn wait_for_menu(&self, start: f64) -> i64 {
            while py::monotonic() < start + 1.7 {
                if menu_window(self.pid) {
                    return ((py::monotonic() - start) * 1000.0) as i64;
                }
                py::sleep(0.02);
            }
            -1
        }

        /// A click on a shield: whether the menu was open before it, and how long it took to open (-1: it did
        /// not; 0 for a click that closes it).
        fn click(&self, hwnd: Hwnd, at: &Value) -> Result<(bool, i64)> {
            let open_before = menu_window(self.pid);
            let start = py::monotonic();
            win::click(hwnd, need(at, "x")? as i32, need(at, "y")? as i32);
            if open_before {
                py::sleep(0.4);
                return Ok((true, if menu_window(self.pid) { 0 } else { -1 }));
            }
            Ok((false, self.wait_for_menu(start)))
        }
    }

    fn steps(port: u16, pid: u32, host: &str, page_port: u16, relay: &[String], report: &mut Steps) -> Result<()> {
        let b = Browser { pid };
        let target = open(port, &format!("http://{PAGE_HOST}/page.html"))?;
        py::sleep(SETTLE_S);
        let before = b.shield()?;
        // the ad image: the page asks for it, the blocker stops it, the shield counts it
        let mut ws = WebSocket::new(&common::ws_url(&target)?)?;
        let result = (|| -> Result<()> {
            ws.call("Runtime.evaluate", json!({"expression": ad_image(host)}))?;
            py::sleep(SETTLE_S);
            let after = b.shield()?;
            let found = icon_problems(&before, &after);
            report.report(
                "icon and count",
                found,
                &format!(
                    "{} then {}",
                    py::repr_of(get(&before, "name")),
                    py::repr_of(get(&after, "name"))
                ),
            );

            let main = windows(pid);
            let (mut clicks, mut answered, mut opened_ms) = (Vec::new(), Vec::new(), Vec::new());
            let times = if !main.is_empty() && py::truthy_of(get(&after, "name")) {
                CLICKS
            } else {
                0
            };
            for _ in 0..times {
                let (open_before, took) = b.click(main[0], &after)?;
                let shown = took >= 0;
                if shown && !open_before {
                    opened_ms.push(took);
                }
                clicks.push((open_before, shown));
                py::sleep(1.5);
                let two = ws
                    .call("Runtime.evaluate", json!({"expression": "1+1", "returnByValue": true}))
                    // `["result"]["value"]`: Python's indexing (a TypeError is not caught)
                    .and_then(|reply| Ok(common::item(common::item(&reply, "result")?, "value")?.clone()));
                match two {
                    Ok(value) => answered.push(py::eq(&value, &json!(2))),
                    Err(e) if e.is_os() || e.is_runtime() || matches!(e, Error::Key(_)) => answered.push(false),
                    Err(e) => return Err(e),
                }
            }
            let mut found = menu_problems(&clicks, &answered);
            found.extend(slow_problems(&opened_ms));
            // `[t.get("url", "") for t in ...]`, then `any(url.startswith(MENU_URL) for url in targets)`
            let mut urls = Vec::new();
            for t in common::targets(port)? {
                urls.push(common::pget(&t, "url")?.cloned().unwrap_or_else(|| json!("")));
            }
            let mut menu_open = false;
            if clicks.first().is_some_and(|c| c.1) {
                for u in &urls {
                    if py::text_for(u, "startswith")?.starts_with(MENU_URL) {
                        menu_open = true;
                        break;
                    }
                }
            }
            if clicks.first().is_some_and(|c| c.1) && !menu_open {
                found.push("menu: what opened is not the blocker's menu".into());
            }
            report.report(
                "menu and again",
                found,
                &format!(
                    "(open before, shown after) {}, answered {}, opened in {} ms",
                    repr_clicks(&clicks),
                    common::repr_bools(&answered),
                    common::repr_ints(&opened_ms)
                ),
            );

            // where the shield is, as chrome://adblock sets it; the page's tab is in front again
            let settings = open(port, "chrome://adblock")?;
            py::sleep(SETTLE_S);
            common::activate(port, &common::target_id(&target)?)?;
            let mut sws = WebSocket::new(&common::ws_url(&settings)?)?;
            let result = settings_steps(&b, &main, &mut sws, report)
                .and_then(|()| toolbarless_steps(&b, port, page_port, host, &mut ws, &mut sws, report))
                .and_then(|()| app_flag_steps(&b, port, host, relay, report));
            sws.close();
            result
        })();
        ws.close();
        result
    }

    /// The shields of window `hwnd` itself, by its own UI Automation tree: a shield of another window of the
    /// browser, over or under it on the screen, never counts for it.
    fn shields_in(b: &Browser, hwnd: Hwnd) -> Result<Vec<Value>> {
        win::window_shields(b.pid, hwnd, 12)
    }

    /// A window of the browser that was not there before (`known`) and is not the menu's, looked for up to 8 s.
    fn new_window(pid: u32, known: &[Hwnd]) -> Option<Hwnd> {
        for _ in 0..40 {
            let found = windows(pid).into_iter().find(|h| {
                let r = win::window_rect(*h);
                !known.contains(h) && r.width() >= POPUP_SIZE.0 - 100
            });
            if found.is_some() {
                return found;
            }
            py::sleep(0.2);
        }
        None
    }

    /// One window without a toolbar: its shields, and a click on the first.
    /// `block` makes the window's own page ask for the ad image: afterwards its shield must count it.
    fn toolbarless_step(
        b: &Browser,
        kind: &str,
        hwnd: Option<Hwnd>,
        block: &mut dyn FnMut() -> Result<()>,
        report: &mut Steps,
    ) -> Result<()> {
        let Some(hwnd) = hwnd else {
            report.report(kind, toolbarless_problems(kind, false, 0, -1), "");
            return Ok(());
        };
        py::sleep(SETTLE_S);
        let inside = shields_in(b, hwnd)?;
        let menu_ms = match inside.first() {
            Some(shield) => b.click(hwnd, shield)?.1,
            None => -1,
        };
        let names: Vec<String> = inside.iter().map(|s| name(s).chars().take(30).collect()).collect();
        report.report(
            kind,
            toolbarless_problems(kind, true, inside.len(), menu_ms),
            &format!("{}, menu in {menu_ms} ms", common::repr_list(&names)),
        );
        // the menu closes before the count is looked at
        if menu_window(b.pid) {
            win::click(hwnd, need(&inside[0], "x")? as i32, need(&inside[0], "y")? as i32);
            py::sleep(0.5);
        }
        if inside.is_empty() {
            return Ok(());
        }
        block()?;
        py::sleep(SETTLE_S);
        let after = shields_in(b, hwnd)?;
        let said = after.first().map(name).unwrap_or_default();
        let step = format!("{kind} count");
        report.report(&step, toolbarless_count_problems(kind, &said), &format!("'{said}'"));
        Ok(())
    }

    /// P5.88: with the shield in the toolbar only, a pop-up and an installed app's window, which have no toolbar,
    /// keep a shield (the pop-up's in its address bar, the app's in its title bar) and its menu.
    fn toolbarless_steps(
        b: &Browser,
        port: u16,
        page_port: u16,
        host: &str,
        ws: &mut WebSocket,
        sws: &mut WebSocket,
        report: &mut Steps,
    ) -> Result<()> {
        sws.call(
            "Runtime.evaluate",
            json!({"expression": set_place("toolbar"), "returnByValue": true}),
        )?;
        py::sleep(1.0);
        let known = windows(b.pid);
        ws.call(
            "Runtime.evaluate",
            json!({"expression": open_popup(), "returnByValue": true, "userGesture": true}),
        )?;
        let popup = new_window(b.pid, &known);
        let mut block_popup = || ws.evaluate(&popup_ad_image(host)).map(|_| ());
        toolbarless_step(b, TOOLBARLESS[0], popup, &mut block_popup, report)?;

        // the page installed as an app (from its manifest, as DevTools installs one), then its window opened
        let app = app_page(page_port);
        // what the app leaves is taken away when the step ends, also by an error or a panic
        let cleanup = AppCleanup::new(port, &app);
        let tab = open(port, &app)?;
        py::sleep(SETTLE_S);
        let mut aws = WebSocket::new(&common::ws_url(&tab)?)?;
        let known = windows(b.pid);
        let installed = aws
            .evaluate(&link_manifest())
            .and_then(|_| aws.call("PWA.install", json!({"manifestId": app})));
        aws.close();
        // opened in a window of its own, as a person installing it chooses; through the browser's own session, as
        // the change can move the tab above into the app's window and end its session
        let installed = installed.and_then(|_| {
            let version = thoron_qa::http::get_json(&format!("http://127.0.0.1:{port}/json/version"), 10.0)?;
            let mut bws = WebSocket::new(&common::ws_url(&version)?)?;
            let launched = bws
                .call(
                    "PWA.changeAppUserSettings",
                    json!({"manifestId": app, "displayMode": "standalone"}),
                )
                .and_then(|_| bws.call("PWA.launch", json!({"manifestId": app})));
            bws.close();
            launched
        });
        if let Err(e) = installed {
            let kind = TOOLBARLESS[1];
            report.report(
                kind,
                vec![format!("{kind}: the page was not installed and opened as an app: {e}")],
                "",
            );
            cleanup.finish(report);
            return Ok(());
        }
        let window = new_window(b.pid, &known);
        // the app window's own page asks for the ad image: every page of the app's address does (the tab it was
        // installed from too), as the target the launch names is not listed by its id
        let mut block_app = || ask_ad_image_in(port, &app, host);
        let stepped = toolbarless_step(b, TOOLBARLESS[1], window, &mut block_app, report);
        cleanup.finish(report);
        stepped
    }

    /// The test app's shortcuts that Windows' app integration made, known by their name ([`is_app_shortcut`]): on
    /// the desktop, and in the Start menu's programs and every folder directly in it (the app folder's name is
    /// translated with Windows' language).
    fn app_shortcuts() -> Vec<String> {
        let mut folders = Vec::new();
        if let Some(desktop) = win::shell_folder(win::CSIDL_DESKTOPDIRECTORY) {
            folders.push(desktop);
        }
        if let Some(programs) = win::shell_folder(win::CSIDL_PROGRAMS) {
            if let Ok(entries) = std::fs::read_dir(&programs) {
                folders.extend(entries.flatten().map(|e| e.path()).filter(|p| p.is_dir()));
            }
            folders.push(programs);
        }
        let mut found = Vec::new();
        for folder in folders {
            let Ok(entries) = std::fs::read_dir(&folder) else {
                continue;
            };
            for entry in entries.flatten() {
                if is_app_shortcut(&entry.file_name().to_string_lossy()) {
                    found.push(entry.path().display().to_string());
                }
            }
        }
        found.sort();
        found
    }

    const UNINSTALL_KEY: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Uninstall";

    /// The test app's entries among the installed apps (the Uninstall key of the signed-in person).
    fn app_uninstall_entries() -> Vec<String> {
        std::process::Command::new("reg")
            .args(["query", UNINSTALL_KEY, "/s", "/f", APP_NAME, "/d"])
            .output()
            .map(|out| uninstall_keys(&String::from_utf8_lossy(&out.stdout)))
            .unwrap_or_default()
    }

    /// The test app's cleanup: the app is uninstalled through the browser's own DevTools session, which also takes
    /// away what Windows was given for it, and whatever new of it is still there afterwards (a shortcut, an entry
    /// among the installed apps) is removed. `finish` reports it as a step; dropped without it (an error or a
    /// panic left the step), it still runs.
    struct AppCleanup {
        port: u16,
        app: String,
        before: Vec<String>,
        done: bool,
    }

    impl AppCleanup {
        fn new(port: u16, app: &str) -> Self {
            let mut before = app_shortcuts();
            before.extend(app_uninstall_entries());
            AppCleanup {
                port,
                app: app.to_string(),
                before,
                done: false,
            }
        }

        /// The uninstall's error, if any, and what was left (and is now removed).
        fn run(&mut self) -> (Option<String>, Vec<String>) {
            self.done = true;
            let port = self.port;
            let uninstalled = thoron_qa::http::get_json(&format!("http://127.0.0.1:{port}/json/version"), 10.0)
                .and_then(|version| common::ws_url(&version))
                .and_then(|url| {
                    let mut bws = WebSocket::new(&url)?;
                    let done = bws.call("PWA.uninstall", json!({"manifestId": self.app}));
                    bws.close();
                    done.map(|_| ())
                });
            // Windows' shortcuts and entry go a moment after the uninstall answers
            let mut left = Vec::new();
            for _ in 0..20 {
                let mut now = app_shortcuts();
                now.extend(app_uninstall_entries());
                left = left_behind(&self.before, &now);
                if left.is_empty() {
                    break;
                }
                py::sleep(0.5);
            }
            for item in &left {
                if item.starts_with("HKEY_") {
                    let _ = std::process::Command::new("reg").args(["delete", item, "/f"]).output();
                } else {
                    let _ = std::fs::remove_file(item);
                }
            }
            (uninstalled.err().map(|e| e.to_string()), left)
        }

        fn finish(mut self, report: &mut Steps) {
            let kind = TOOLBARLESS[1];
            let (error, left) = self.run();
            report.report(
                &format!("{kind} uninstalled"),
                app_cleanup_problems(kind, error.as_deref(), &left),
                &format!(
                    "left on the desktop, in the Start menu or among the installed apps: {}",
                    left.len()
                ),
            );
        }
    }

    impl Drop for AppCleanup {
        fn drop(&mut self) {
            if !self.done {
                let _ = self.run();
            }
        }
    }

    /// Every page of the browser at `url` asks for the ad image ([`ad_image`]).
    fn ask_ad_image_in(port: u16, url: &str, host: &str) -> Result<()> {
        let targets = thoron_qa::http::get_json(&format!("http://127.0.0.1:{port}/json/list"), 10.0)?;
        let pages: Vec<Value> = targets
            .as_list()
            .map(|all| {
                all.iter()
                    .filter(|t| t.get("type").map(py::str).as_deref() == Some("page"))
                    .filter(|t| t.get("url").map(py::str).as_deref() == Some(url))
                    .cloned()
                    .collect()
            })
            .unwrap_or_default();
        if pages.is_empty() {
            return Err(Error::Runtime(format!("no page of {url} among the targets")));
        }
        for page in &pages {
            let mut pws = WebSocket::new(&common::ws_url(page)?)?;
            let done = pws.evaluate(&ad_image(host)).map(|_| ());
            pws.close();
            done?;
        }
        Ok(())
    }

    /// P5.90: a window started with `--app`, for a page that is not an installed app, has neither a toolbar nor
    /// an address bar: its title bar shows the shield, with its count, and a click on it opens the menu. Windows
    /// takes a press on it as one on the window's content, and the window closes with the browser running on.
    fn app_flag_steps(b: &Browser, port: u16, host: &str, relay: &[String], report: &mut Steps) -> Result<()> {
        let kind = APP_FLAG_KIND;
        let known = windows(b.pid);
        // the browser started again with --app hands the window to the running one and ends
        let mut handed = thoron_qa::bench::spawn(relay, false)?;
        if handed.wait_timeout(30.0).is_err() {
            handed.kill();
        }
        let window = new_window(b.pid, &known);
        let page = app_flag_page();
        let mut block = || ask_ad_image_in(port, &page, host);
        toolbarless_step(b, kind, window, &mut block, report)?;
        let Some(hwnd) = window else {
            return Ok(());
        };
        if let Some(shield) = shields_in(b, hwnd)?.first() {
            let (x, y) = (need(shield, "x")? as i32, need(shield, "y")? as i32);
            let w = need(shield, "w")? as i32;
            let hit = win::hit_test(hwnd, x, y);
            let beside = win::hit_test(hwnd, x - w, y);
            // the shield's top row (it is square), near its left side: inside the shield and, on this PC, inside
            // the window's top resize edge; near the left side because Windows' area of the window buttons can
            // reach over the shield's right side in a window made off every screen, as this check's are
            let (left, top) = (x - w / 2 + 2, y - w / 2 + 1);
            let edge = (win::hit_test(hwnd, left, top), win::hit_test(hwnd, left - w, top));
            report.report(
                &format!("{kind} title bar"),
                title_bar_problems(kind, hit, beside, edge),
                &format!(
                    "hit test {hit} at the shield, {beside} left of it; on the shield's top row {} on it, {} beside it \
                     on the title",
                    edge.0, edge.1
                ),
            );
        }
        win::close(hwnd);
        py::sleep(SETTLE_S);
        let gone = !windows(b.pid).contains(&hwnd);
        let answered = thoron_qa::http::get_json(&format!("http://127.0.0.1:{port}/json/version"), 10.0)
            .and_then(|version| common::ws_url(&version))
            .and_then(|url| {
                let mut bws = WebSocket::new(&url)?;
                let reply = bws.call("Target.getTargets", json!({}));
                bws.close();
                reply
            })
            .is_ok();
        let b2 = |x: bool| if x { "True" } else { "False" };
        report.report(
            &format!("{kind} closed"),
            closed_problems(kind, gone, answered),
            &format!("closed {}, browser answers {}", b2(gone), b2(answered)),
        );
        Ok(())
    }

    fn settings_steps(b: &Browser, main: &[Hwnd], sws: &mut WebSocket, report: &mut Steps) -> Result<()> {
        let pid = b.pid;
        // the default: one shield, the toolbar's; where it is tells it from the address bar's in the steps below
        py::sleep(1.0);
        let first = b.shields(8)?;
        let found = default_problems(first.len(), &toolbar_buttons(pid)?);
        let toolbar_ref = if found.is_empty() { first.last().cloned() } else { None };
        report.problems.extend(found);
        // `for place in PLACES if toolbar_ref else ()`: the button as Python tests it (an empty one is false)
        let places: &[&str] = if toolbar_ref.as_ref().is_some_and(py::truthy) {
            &PLACES
        } else {
            &[]
        };
        for place in places {
            sws.call(
                "Runtime.evaluate",
                json!({"expression": set_place(place), "returnByValue": true}),
            )?;
            py::sleep(2.0);
            let now = b.shields(4)?;
            let (address, toolbar) = where_(&now, toolbar_ref.as_ref());
            let mut found = place_problems(place, address, toolbar);
            let mut opened = None;
            // the one shield there is opens the menu: the address bar's, then the toolbar's
            let (one, bar) = match *place {
                "address" => (now.iter().find(|s| !is_toolbar(s, toolbar_ref.as_ref())), "address bar"),
                "toolbar" => (now.iter().find(|s| is_toolbar(s, toolbar_ref.as_ref())), "toolbar"),
                _ => (None, ""),
            };
            if one.is_some_and(py::truthy) && !main.is_empty() {
                let tool = one.expect("checked above");
                if menu_window(pid) {
                    py::sleep(2.5);
                }
                let (_, took) = b.click(main[0], tool)?;
                if took < 0 {
                    found.push(format!("place: a click on the {bar}'s shield did not open the menu"));
                }
                let took_list: Vec<i64> = if took >= 0 { vec![took] } else { Vec::new() };
                found.extend(slow_problems(&took_list));
                opened = Some(took);
                py::sleep(1.0);
                if menu_window(pid) {
                    b.click(main[0], tool)?;
                    py::sleep(1.0);
                }
            }
            let b2 = |x: bool| if x { "True" } else { "False" };
            let mut line = format!(
                "shield in the address bar {}, in the toolbar {}",
                b2(address),
                b2(toolbar)
            );
            if let Some(ms) = opened {
                line.push_str(&format!(", menu from the {bar} in {ms} ms"));
            }
            report.report(&format!("place {place}"), found, &line);
        }

        // P5.73: each shield drawn in the middle of its place, as tall as the icons next to it
        if !main.is_empty() {
            // the shield alone: its count's badge is switched off while it is measured
            let badge = |on: &str| {
                format!(
                    "(() => {{ const b = document.querySelector('[data-setting=badge]'); if (b.checked === {on}) \
                     b.click(); return b.checked; }})()"
                )
            };
            sws.call(
                "Runtime.evaluate",
                json!({"expression": badge("true"), "returnByValue": true}),
            )?;
            win::park_pointer(main[0]);
            py::sleep(1.5);
            let row = toolbar_buttons(pid)?;
            let picture = capture(pid, main[0]);
            let found = size_problems(&row, &picture);
            report.report("size", found, &size_summary(&row, &picture));
            sws.call(
                "Runtime.evaluate",
                json!({"expression": badge("false"), "returnByValue": true}),
            )?;
            py::sleep(1.0);
        }

        // P5.73: where in the toolbar and in the address bar, as chrome://adblock sets it
        for (setting, value) in POSITIONS {
            sws.call(
                "Runtime.evaluate",
                json!({"expression": set_choice(setting, value), "returnByValue": true}),
            )?;
            py::sleep(2.0);
            let row = toolbar_buttons(pid)?;
            let found = position_problems(setting, value, &row)?;
            // row[0] is read only for a button there is: an empty row gives an empty list, not an IndexError
            let names: Vec<String> = match row.first() {
                Some(first) => {
                    let top = n(first, "y") - 99.0;
                    row.iter()
                        .filter(|b| n(b, "y") > top)
                        .map(|b| name(b).chars().take(22).collect())
                        .collect()
                }
                None => Vec::new(),
            };
            report.report(
                &format!("position {setting} {value}"),
                found,
                &common::repr_list(&names),
            );
        }
        Ok(())
    }

    /// `run()`: every step; the problems found. An error only for what Python would not have caught.
    pub fn run(browser: &Path, work: &Path, host: &str, out: &mut dyn Write) -> Result<Vec<String>> {
        let profile = common::mkdtemp("icon-", work)?;
        let mut report = Steps::new(out);
        let server = Server::start_with(app_files())?;
        let mut proc = thoron_qa::bench::spawn(&launch_command(browser, &profile, server.port, host), false)?;
        let mut port = None;
        let pid = proc.pid();
        let result = (|| -> Result<()> {
            let p = devtools_port(&profile)?;
            port = Some(p);
            steps(
                p,
                pid,
                host,
                server.port,
                &app_flag_command(browser, &profile),
                &mut report,
            )
        })();
        let caught = |e: &Error| common::caught_key(e) || matches!(e, Error::Expired(_));
        if let Err(e) = &result {
            if caught(e) {
                report.problems.push(format!("the run failed: {e}"));
            }
        }
        finish_run(port, &mut proc, &profile)?;
        drop(server);
        match result {
            Err(e) if !caught(&e) => Err(e),
            _ => Ok(report.problems),
        }
    }
}

/// `main()` after its command line: the exit status.
pub fn main(browser: &Path, work: &Path, lists: Option<&Path>, out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    if !cfg!(windows) {
        let _ = writeln!(out, "ICON CHECK: does not apply (Windows only)");
        return 0;
    }
    let lists = match lists {
        Some(lists) => lists.to_path_buf(),
        None => browser
            .parent()
            .unwrap_or(Path::new(""))
            .join("thoron_adblock_lists.txt"),
    };
    let text = match common::read_text(&lists) {
        Ok(text) => text,
        Err(e) => return common::crashed(&e, err),
    };
    let Some(host) = thoron_qa::adblock_earlyhints_check::ad_host(&text) else {
        let _ = writeln!(out, "ICON CHECK: FAILED (EasyList holds no plain host rule)");
        return 1;
    };
    if let Err(e) = common::make_work(work) {
        return common::crashed(&e, err);
    }
    run_check(browser, work, &host, out, err)
}

#[cfg(windows)]
fn run_check(browser: &Path, work: &Path, host: &str, out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    match run(&thoron_common::paths::resolve(browser), work, host, out) {
        Ok(problems) => common::finish(out, &problems, "ICON CHECK"),
        Err(e) => common::crashed(&e, err),
    }
}

#[cfg(not(windows))]
fn run_check(_: &Path, _: &Path, _: &str, out: &mut dyn Write, _: &mut dyn Write) -> u8 {
    let _ = writeln!(out, "ICON CHECK: does not apply (Windows only)");
    0
}
