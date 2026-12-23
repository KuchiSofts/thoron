// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! Three cases of `thoron-qa-linux linux-browser-update-check`: `--badge`, the app menu's badge of a `.deb` copy,
//! which only tells (ROADMAP P3.33), `--two-at-once`, two browsers of one portable copy updating it at once (P3.36)
//! with one download (P3.42), and `--crashed-starts`, a portable copy whose new version crashes at its first starts
//! and goes back by itself (P3.30).
//! What runs inside the machine is the scripts of [`crate::texts`] and the `drive` of [`crate::browser_update`];
//! the badge is read here: the button through UI DevTools (its label, and a click as a person gives it), the open
//! menu from the browser window's accessibility tree on chrome://accessibility, since UI DevTools does not give a
//! menu item's title.

use std::fs;
use std::io;
use std::path::Path;

use thoron_common::pyjson::{json, Value};
use thoron_qa::about_updater_states_check::{
    asks_relaunch, checking, downloads_problem, js_note, says, says_update, BLOCKED, MENU_LABEL, NOTE_OVERDUE,
    OVERDUE_MENU_ITEM, OVERDUE_MENU_LABEL,
};
use thoron_qa::cdp::{self, WebSocket};
use thoron_qa::error::{Error, Result};
use thoron_qa::py;
use thoron_qa::way_back_page::{self, Act, Expected, Left};

use crate::browser_update::{drive_results, first_page, push, socket, wait_line, NEWER_THORON, UI_DEVTOOLS};
use crate::dark_mode::named;
use crate::machine::{head, list_repr, repr, tail, Read as ReadFn};
use crate::texts::{BROWSER_UPDATE_AX_NATIVE_JS as AX_NATIVE_JS, BROWSER_UPDATE_AX_TREE_JS as AX_TREE_JS};

/// The class of the app menu button in the browser window.
pub const APP_MENU_BUTTON: &str = "BrowserAppMenuButton";
/// How often the app menu is pressed and read before the check says it found none.
pub const MENU_TRIES: u32 = 4;
/// What a look that only tells asks the stand-in for: the manifest, its signature and the key statements (P4.7).
pub const ASKED_BY_A_LOOK: [&str; 3] = ["/update.json", "/update.json.sig", "/update.key"];

/// The app menu's item of the release the manifest names (`UpdateClient::BadgeLabel`).
pub fn menu_item() -> String {
    format!("Thoron {NEWER_THORON} is available")
}

// ----- the badge, read inside the machine ------------------------------------------------------------------------

/// Where the next attribute of a line of the accessibility tree starts: ` <word>=`, the dump joining its
/// `key=value` attributes with spaces while a name may hold spaces.
fn next_attribute(text: &str) -> Option<usize> {
    text.match_indices(' ').map(|(i, _)| i).find(|&i| {
        let rest = &text[i + 1..];
        let word = rest
            .bytes()
            .take_while(|b| b.is_ascii_lowercase() || *b == b'_')
            .count();
        word > 0 && rest.as_bytes().get(word) == Some(&b'=')
    })
}

/// The accessible name of one line of the tree (`... name=New tab Ctrl+T name_from=attribute ...`).
pub fn ax_name(line: &str) -> Option<&str> {
    let start = line.find(" name=")? + " name=".len();
    let rest = &line[start..];
    Some(rest[..next_attribute(rest).unwrap_or(rest.len())].trim_end())
}

/// The names of the open menu's items, in their order.
pub fn menu_items(tree: &str) -> Vec<String> {
    tree.lines()
        .filter(|l| l.contains(" menuItem ") && l.contains("class_name=MenuItemView"))
        .filter_map(ax_name)
        .map(str::to_string)
        .collect()
}

/// The accessible name of the app menu button, "" when the tree has none.
pub fn button_name(tree: &str) -> String {
    let class = format!("class_name={APP_MENU_BUTTON} ");
    tree.lines()
        .find(|l| l.contains(&class))
        .and_then(ax_name)
        .unwrap_or("")
        .to_string()
}

/// Whether the tree has an open menu (its window, `MenuHostRootView`): a read with no items in an open menu is
/// read again, while a press would close it.
pub fn menu_open(tree: &str) -> bool {
    tree.contains("class_name=MenuHostRootView")
}

/// The node of the first view of `class` in UI DevTools' tree (`DOM.getDocument`'s root).
pub fn find_class(node: &Value, class: &str) -> Option<i64> {
    let attributes = node["attributes"].as_array().map(Vec::as_slice).unwrap_or(&[]);
    let named = attributes
        .chunks(2)
        .any(|pair| pair.len() == 2 && pair[0].as_str() == Some("class") && pair[1].as_str() == Some(class));
    if named {
        return node["nodeId"].as_i64();
    }
    node["children"]
        .as_array()?
        .iter()
        .find_map(|child| find_class(child, class))
}

/// A view's property as UI DevTools gives it (`CSS.getMatchedStylesForNode`): its metadata, one rule a class.
pub fn property(styles: &Value, name: &str) -> Option<String> {
    styles["matchedCSSRules"].as_array()?.iter().find_map(|rule| {
        rule["rule"]["style"]["cssProperties"]
            .as_array()?
            .iter()
            .find(|p| p["name"].as_str() == Some(name))
            .and_then(|p| p["value"].as_str())
            .map(str::to_string)
    })
}

/// The app menu button's label, read through UI DevTools; then the button pressed as a click.
fn press_button() -> Result<String> {
    let mut ui = WebSocket::with_timeout(&format!("ws://127.0.0.1:{UI_DEVTOOLS}/0"), 20.0)?;
    let pressed = (|| -> Result<String> {
        ui.call("DOM.enable", json!({}))?;
        ui.call("CSS.enable", json!({}))?;
        let document = ui.call("DOM.getDocument", json!({}))?;
        let button = find_class(&document["root"], APP_MENU_BUTTON)
            .ok_or_else(|| Error::Value(format!("UI DevTools shows no {APP_MENU_BUTTON}")))?;
        let styles = ui.call("CSS.getMatchedStylesForNode", json!({"nodeId": button}))?;
        let label = property(&styles, "Text").unwrap_or_default();
        for kind in ["mousePressed", "mouseReleased"] {
            ui.call(
                "DOM.dispatchMouseEvent",
                json!({"nodeId": button,
                       "event": {"type": kind, "x": 5, "y": 5, "button": "left", "wheelDirection": "none"}}),
            )?;
        }
        Ok(label)
    })();
    ui.close();
    pressed
}

/// The browser window's accessibility tree, read on the chrome://accessibility tab `page`.
fn read_tree(page: &Value) -> Result<String> {
    let mut ws = socket(page)?;
    let reply = ws.call(
        "Runtime.evaluate",
        json!({"expression": AX_TREE_JS, "awaitPromise": true, "returnByValue": true}),
    );
    ws.close();
    let tree = cdp::evaluate_reply(reply?)?;
    Ok(tree.as_str().unwrap_or_default().to_string())
}

/// `drive badge`: the About page makes the copy look now and says the release is out (or that it could not check),
/// with the note under the status kept as `note`; then the app menu is read on chrome://accessibility, up to
/// [`MENU_TRIES`] times (pressed again only when it reads as closed): `button` (its label), `button_name`, `menu`
/// (its items' names) and `tries` go into `found`, the last tree read into `tree_file`.
pub fn drive_badge(
    port: u16,
    read: &str,
    app: &Path,
    found: &mut Value,
    save: &dyn Fn(&Value) -> io::Result<()>,
    tree_file: &Path,
) -> Result<()> {
    let page = first_page(port)?;
    let mut ws = socket(&page)?;
    let navigated = ws.call("Page.navigate", json!({"url": "chrome://settings/help"}));
    ws.close();
    navigated?;
    // the look's answer: any line but "checking"
    wait_line(
        port,
        read,
        app,
        found,
        save,
        &|t| !t.is_empty() && !checking().is_match(t),
        120.0,
    )?;
    let note = (|| -> Result<String> {
        let mut ws = socket(&page)?;
        let reply = ws.call(
            "Runtime.evaluate",
            json!({"expression": js_note(), "returnByValue": true}),
        );
        ws.close();
        let reply = reply?;
        let result = py::index_of(&reply, "result")?;
        Ok(py::get_of(result, "value")?.map(py::str).unwrap_or_default())
    })();
    match note {
        Ok(note) => {
            if let Value::Map(map) = found {
                map.insert("note".into(), json!(note));
            }
        }
        Err(e) => push(found, "errors", json!(format!("note: {}", named(&e)))),
    }
    save(found)?;
    // the menu is read with the About page gone
    let mut ws = socket(&page)?;
    let navigated = ws.call("Page.navigate", json!({"url": "chrome://accessibility"}));
    ws.close();
    navigated?;
    py::sleep(3.0);
    let mut ws = socket(&page)?;
    let native = ws.evaluate(AX_NATIVE_JS);
    ws.close();
    native?;
    py::sleep(1.0);
    let mut press = true;
    for attempt in 1..=MENU_TRIES {
        let read = (|| -> Result<(Option<String>, String)> {
            let label = if press { Some(press_button()?) } else { None };
            py::sleep(1.5);
            Ok((label, read_tree(&page)?))
        })();
        match read {
            Ok((label, tree)) => {
                let items = menu_items(&tree);
                fs::write(tree_file, &tree)?;
                if let Value::Map(map) = found {
                    if let Some(label) = label {
                        map.insert("button".into(), json!(label));
                    }
                    map.insert("button_name".into(), json!(button_name(&tree)));
                    map.insert("menu".into(), json!(items.clone()));
                    map.insert("tries".into(), json!(attempt));
                }
                save(found)?;
                if !items.is_empty() {
                    break;
                }
                // an open menu read before its items were in the tree is read again: a press would close it
                press = !menu_open(&tree);
            }
            Err(e) => {
                push(found, "errors", json!(format!("menu, try {attempt}: {}", named(&e))));
                press = true;
            }
        }
        py::sleep(2.0);
    }
    Ok(())
}

// ----- what the results say is wrong ---------------------------------------------------------------------------

/// The lines a drive saw (`texts` of its results), the ones that are text.
pub fn texts(read: ReadFn, name: &str) -> Vec<String> {
    drive_results(&read(name))["texts"]
        .as_array()
        .map(|t| t.iter().filter_map(|v| v.as_str().map(str::to_string)).collect())
        .unwrap_or_default()
}

/// `--badge` (P3.33): what the results of the `.deb` copy say is wrong.
pub fn badge_problems(read: ReadFn) -> Vec<String> {
    let mut out = Vec::new();
    if read("install_exit") != "0" {
        out.push(format!(
            "install: apt did not install the .deb: {}",
            tail(&read("apt-install.txt"), 200)
        ));
    }
    if read("started") != "yes" {
        out.push(format!(
            "badge: Thoron did not start on the virtual display: {}",
            tail(&read("badge-run.txt"), 200)
        ));
    }
    let drive = drive_results(&read("drive-badge.json"));
    let errors = py::str_of(drive.get("errors"));
    let lines = texts(read, "drive-badge.json");
    // the release the manifest names, told as a copy the package manager updates
    let release = format!("Thoron {NEWER_THORON} (");
    if !lines
        .iter()
        .any(|t| t.contains(&release) && t.contains("package manager"))
    {
        out.push(format!(
            "badge: the About page's look never said the release is out ({}; {errors})",
            list_repr(&lines)
        ));
    }
    let label = drive["button"].as_str().unwrap_or_default();
    if label != MENU_LABEL {
        out.push(format!(
            "badge: the app menu button says {}, not {} ({errors})",
            repr(label),
            repr(MENU_LABEL)
        ));
    }
    let name = drive["button_name"].as_str().unwrap_or_default();
    if !says_update(name) {
        out.push(format!(
            "badge: the app menu button's accessible name is {}, without {} ({errors})",
            repr(name),
            repr(MENU_LABEL)
        ));
    }
    let menu: Vec<String> = drive["menu"]
        .as_array()
        .map(|m| m.iter().filter_map(|v| v.as_str().map(str::to_string)).collect())
        .unwrap_or_default();
    if !menu.contains(&menu_item()) {
        out.push(format!(
            "badge: the app menu has no {} ({}; {errors})",
            repr(&menu_item()),
            list_repr(&menu)
        ));
    }
    if let Some(item) = menu.iter().find(|item| item.starts_with(OVERDUE_MENU_ITEM)) {
        out.push(format!(
            "overdue: the first part's app menu shows {} before the record is aged",
            repr(item)
        ));
    }
    // `<status> <path>` per request: the manifest, its signature and the key statements, nothing else
    for line in read("served.txt").lines() {
        let path = line.split_whitespace().nth(1).unwrap_or(line);
        if !ASKED_BY_A_LOOK.iter().any(|end| path.ends_with(end)) {
            out.push(format!(
                "nothing installed: the stand-in was asked for {path}, not only the manifest, its signature and \
                 the key statements ({line})"
            ));
        }
    }
    let (before, after) = (read("version-before.txt"), read("version-after.txt"));
    if before.is_empty() || before != after {
        out.push(format!(
            "nothing installed: apt's version of thoron-browser was {}, then {}",
            repr(&before),
            repr(&after)
        ));
    }
    if read("verify_exit") != "0" || !read("verify.txt").is_empty() {
        out.push(format!(
            "nothing installed: dpkg --verify thoron-browser found {}",
            repr(tail(&read("verify.txt"), 200))
        ));
    }
    if read("closed") != "yes" {
        out.push("Thoron did not close".into());
    }
    if !read("root-asked.txt").is_empty() {
        out.push(format!(
            "a process asked for root: {}",
            tail(&read("root-asked.txt"), 200)
        ));
    }
    out.extend(overdue_problems(read));
    out
}

/// The second part of `--badge` (ROADMAP P3.44): the record of the last verified look is aged 20 days and the
/// stand-in is gone, so the `.deb` copy says on its About page and in its app menu that its update information is not
/// verified.
pub fn overdue_problems(read: ReadFn) -> Vec<String> {
    let mut out = Vec::new();
    if read("age_exit") != "0" {
        out.push(format!(
            "overdue: the record of the last verified look was not aged: {}",
            tail(&read("age.txt"), 200)
        ));
    }
    if read("overdue-started") != "yes" {
        out.push(format!(
            "overdue: Thoron did not start again after the record was aged: {}",
            tail(&read("overdue-run.txt"), 200)
        ));
    }
    let drive = drive_results(&read("drive-overdue.json"));
    let errors = py::str_of(drive.get("errors"));
    let lines = texts(read, "drive-overdue.json");
    let last = lines.last().map(String::as_str).unwrap_or_default();
    if !says(last, BLOCKED) {
        out.push(format!(
            "overdue: the About page's last line did not say {} ({}; {errors})",
            repr(BLOCKED),
            list_repr(&lines)
        ));
    }
    let note = drive["note"].as_str().unwrap_or_default();
    if !says(note, NOTE_OVERDUE) {
        out.push(format!(
            "overdue: the note under the status says {}, not one with {} ({errors})",
            repr(note),
            repr(NOTE_OVERDUE)
        ));
    }
    let label = drive["button"].as_str().unwrap_or_default();
    if label != OVERDUE_MENU_LABEL {
        out.push(format!(
            "overdue: the app menu button says {}, not {} ({errors})",
            repr(label),
            repr(OVERDUE_MENU_LABEL)
        ));
    }
    let name = drive["button_name"].as_str().unwrap_or_default();
    if !name.contains(OVERDUE_MENU_LABEL) {
        out.push(format!(
            "overdue: the app menu button's accessible name is {}, without {} ({errors})",
            repr(name),
            repr(OVERDUE_MENU_LABEL)
        ));
    }
    let menu: Vec<String> = drive["menu"]
        .as_array()
        .map(|m| m.iter().filter_map(|v| v.as_str().map(str::to_string)).collect())
        .unwrap_or_default();
    let has_overdue = menu.iter().any(|item| item.starts_with(OVERDUE_MENU_ITEM));
    if !has_overdue || menu.contains(&menu_item()) {
        out.push(format!(
            "overdue: the app menu shows {}, not an item starting with {} and no {} ({errors})",
            list_repr(&menu),
            repr(OVERDUE_MENU_ITEM),
            repr(&menu_item())
        ));
    }
    if read("overdue-closed") != "yes" {
        out.push("overdue: Thoron did not close after the second look".into());
    }
    out
}

/// The DevTools ports of the two browsers of `--two-at-once`.
pub fn two_ports() -> [u16; 2] {
    [crate::browser_update::DEVTOOLS, crate::browser_update::SECOND_DEVTOOLS]
}

/// The event of each line of update.log, and the `code` of each `apply_package` (`thoron_update`'s exit code).
fn log_events(log: &str) -> (Vec<&str>, Vec<(&str, &str)>) {
    let events: Vec<&str> = log.lines().filter_map(|l| l.split_whitespace().nth(1)).collect();
    let applies = log
        .lines()
        .filter(|l| l.split_whitespace().nth(1) == Some("apply_package"))
        .map(|l| {
            let code = l.split_whitespace().find_map(|w| w.strip_prefix("code=")).unwrap_or("");
            (l, code)
        })
        .collect();
    (events, applies)
}

/// `--two-at-once` (P3.36): what the results of the two browsers of one portable copy say is wrong.
pub fn two_problems(read: ReadFn, older: &str, newer: &str) -> Vec<String> {
    let mut out = Vec::new();
    if read("deps_exit") != "0" {
        out.push(format!(
            "what the browser depends on did not install: {}",
            tail(&read("apt-deps.txt"), 200)
        ));
    }
    if read("unpack_exit") != "0" {
        out.push("the package did not unpack".into());
    }
    if read("current-before.txt") != older {
        out.push(format!(
            "before: current names {}, not {older}",
            repr(&read("current-before.txt"))
        ));
    }
    if read("first-started") != "yes" || read("second-started") != "yes" {
        out.push("two at once: the two browsers did not both start".into());
    }
    let log = read("update.log");
    let (events, applies) = log_events(&log);
    let installs = applies.iter().filter(|(_, code)| *code == "0").count();
    if installs != 1 {
        out.push(format!(
            "two at once: update.log has {installs} installs (apply_package code=0), not one ({})",
            list_repr(&events)
        ));
    }
    for (line, code) in &applies {
        if !["0", "11"].contains(code) {
            out.push(format!("update.log: {line}"));
        }
    }
    for line in log.lines().filter(|l| l.contains("install_failed")) {
        out.push(format!("update.log: {line}"));
    }
    // the lock must have been met, as in the Windows check (sandbox-browser-update-check --portable): an install
    // that found its version current comes as well from a browser that waited for the lock instead of trying once
    if !events.contains(&"busy") {
        out.push(format!(
            "two at once: update.log has no look that found the update busy, so the two did not meet ({})",
            list_repr(&events)
        ));
    }
    out.extend(downloads_problem(&log, older));
    let again = read("again-on");
    for port in two_ports() {
        let first = texts(read, &format!("drive-update-{port}.json"));
        // the browser whose look found the update busy: its About page opened again
        let reopened = (again == port.to_string()).then(|| texts(read, &format!("drive-again-{port}.json")));
        let last = reopened.as_ref().unwrap_or(&first).last();
        if last.is_none_or(|last| !asks_relaunch(last)) {
            let then = reopened
                .as_ref()
                .map(|r| format!(", then {}", list_repr(r)))
                .unwrap_or_default();
            out.push(format!(
                "two at once: the browser on {port} never asked for a relaunch ({}{then})",
                list_repr(&first)
            ));
        }
        for line in first.iter().chain(reopened.iter().flatten()) {
            if line.contains("couldn't be installed") || line.contains("Chromium") {
                out.push(format!("two at once: a line says {}", repr(line)));
            }
        }
    }
    let current = read("current-after.txt");
    if current.lines().map(str::trim).collect::<Vec<_>>() != [newer, older] {
        out.push(format!(
            "relaunch: current names {}, not {newer} then {older}",
            repr(&current)
        ));
    }
    let folders = read("folders-after.txt");
    let folders: Vec<&str> = py::split(&folders);
    if !folders.contains(&newer) || folders.iter().any(|f| f.ends_with(".staging")) {
        out.push(format!(
            "relaunch: the Application folder holds {}",
            list_repr(&folders)
        ));
    }
    // `<folder> <files> <sha256 of every file's path and sha256>`: the next version is this build's folder renamed,
    // so a whole update holds the very same files
    let files = read("files-per-folder.txt");
    let folder = |version: &str| -> Option<(String, String)> {
        files
            .lines()
            .find_map(|l| match l.split_whitespace().collect::<Vec<_>>()[..] {
                [name, count, hash] if name == version => Some((count.to_string(), hash.to_string())),
                _ => None,
            })
    };
    match (folder(newer), folder(older)) {
        (Some((n, a)), Some((o, b))) if n == o && n != "0" && a == b => {}
        (n, o) => out.push(format!(
            "relaunch: the {newer} folder holds {} files, the {older} folder {}, and their contents differ, so the \
             update is not whole",
            n.map_or("no".into(), |n| n.0),
            o.map_or("none".into(), |o| o.0)
        )),
    }
    if read("both-closed") != "yes" || read("third-started") != "yes" {
        out.push("relaunch: the two browsers did not close and the copy did not start again".into());
    }
    if !read("running-exe.txt").contains(&format!("/Application/{newer}/")) {
        out.push(format!(
            "relaunch: the browser ran from {}, not the {newer} folder",
            repr(&read("running-exe.txt"))
        ));
    }
    if !read("root-asked.txt").is_empty() {
        out.push(format!(
            "a process asked for root: {}",
            tail(&read("root-asked.txt"), 200)
        ));
    }
    out
}

/// Whether an About page line says the copy went back from the release on offer and waits for the next one.
pub fn says_passed_over(line: &str) -> bool {
    line.to_lowercase()
        .contains("this copy went back from it to the version before, so it waits for the next release")
}

/// `--crashed-starts` (P3.30): what the results of a portable copy whose new version crashed at its first starts
/// say is wrong. `older` is A, `newer` is B, the version that crashed, and `after` is C, the release after it.
pub fn crashed_problems(read: ReadFn, older: &str, newer: &str, after: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut names = |step: &str, what: &str, file: &str, want: &str| {
        let got = read(file);
        if got.trim() != want {
            out.push(format!("{step}: {what} {}, not {want}", repr(got.trim())));
        }
    };
    names("update", "current names", "current-after-update.txt", newer);
    names("way back", "current names", "current-back.txt", older);
    names("way back", "passed-over names", "passed-over.txt", newer);
    names(
        "way back",
        "the running processes are of",
        "versions-running.txt",
        older,
    );
    names("passed over", "current names", "current-passed.txt", older);
    names("next release", "current names", "current-after.txt", after);
    names(
        "next release",
        "the running processes are of",
        "versions-running-after.txt",
        after,
    );
    for (step, file, version) in [
        ("way back", "running-exe.txt", older),
        ("next release", "running-exe-after.txt", after),
    ] {
        let exe = read(file);
        if !exe.contains(&format!("/Application/{version}/")) {
            out.push(format!(
                "{step}: the browser ran from {}, not the {version} folder",
                repr(&exe)
            ));
        }
    }
    out.extend(crashes_problem(read));
    // the guard's own record: each crash counted by the start after it, the last of which went back
    let back_log = read("update-back.log");
    let running = format!("running={newer}");
    let starts: Vec<String> = back_log
        .lines()
        .map(|line| line.split_whitespace().skip(1).collect::<Vec<_>>())
        .filter(|words| words.first().is_some_and(|e| e.starts_with("start_")) && words.contains(&running.as_str()))
        .map(|words| words.join(" "))
        .collect();
    let want = [
        format!("start_crashed {running} crashed=1"),
        format!("start_crashed {running} crashed=2"),
        format!("start_crashed {running} crashed=3"),
        format!("start_fell_back {running} crashed=3 back={older}"),
    ];
    if starts != want {
        out.push(format!(
            "way back: update.log has the starts {}, not {}",
            list_repr(&starts),
            list_repr(&want)
        ));
    }
    // the older version sees the release it went back from, and takes nothing of it
    let again = texts(read, "drive-again.json");
    if !again.last().is_some_and(|line| says_passed_over(line)) {
        out.push(format!(
            "passed over: the About page does not say the copy waits for the next release ({})",
            list_repr(&again)
        ));
    }
    let served = read("served-passed.txt");
    match read("served-before.txt").trim().parse::<usize>() {
        Ok(before) if before > 0 && served.lines().count() > before => {
            for line in served.lines().skip(before) {
                if line.contains(".zip") || line.contains(".delta") {
                    out.push(format!(
                        "passed over: a package was asked for after the way back ({line})"
                    ));
                }
            }
        }
        _ => out.push(format!(
            "passed over: the older version did not look ({} requests before it, {} after)",
            repr(read("served-before.txt").trim()),
            served.lines().count()
        )),
    }
    let downloads = |log: &str| log.lines().filter(|line| line.contains(" download_done ")).count();
    let passed_log = read("update-passed.log");
    if downloads(&passed_log) != 1 {
        out.push(format!(
            "passed over: update.log has {} downloads, not only the crashed version's ({})",
            downloads(&passed_log),
            tail(&passed_log, 300)
        ));
    }
    // the release after it installs, and the page's own button starts it
    let next = texts(read, "drive-update-after.json");
    if !next.last().is_some_and(|line| asks_relaunch(line)) {
        out.push(format!(
            "next release: the About page never asked for a relaunch ({})",
            list_repr(&next)
        ));
    }
    let relaunch = drive_results(&read("drive-relaunch.json"));
    if relaunch.get("pressed") != Some(&json!("pressed")) || relaunch.get("again") != Some(&json!(true)) {
        out.push(format!(
            "next release: the Relaunch button was {} and another browser answered: {} ({})",
            py::repr_of(relaunch.get("pressed")),
            py::str_of(relaunch.get("again")),
            py::str_of(relaunch.get("errors"))
        ));
    }
    if read("compare_exit").trim() != "0" {
        out.push(format!(
            "profile: thoron-profile-check found a difference: {}",
            tail(&read("compare.txt"), 300)
        ));
    }
    if !read("root-asked.txt").is_empty() {
        out.push(format!(
            "a process asked for root: {}",
            tail(&read("root-asked.txt"), 200)
        ));
    }
    out
}

/// Three crashed starts, each of which ended by itself and left one more crash report; else what crashes.txt says.
fn crashes_problem(read: ReadFn) -> Option<String> {
    let crashes = read("crashes.txt");
    let crashed = |(line, start): (&str, u32)| {
        let words: Vec<&str> = line.split_whitespace().collect();
        let number = |at: usize| words.get(at).and_then(|w| w.parse::<u32>().ok());
        number(0) == Some(start)
            && number(1).is_some_and(|before| number(2) == Some(before + 1))
            && words.get(3) == Some(&"yes")
    };
    (crashes.lines().count() != 3 || !crashes.lines().zip(1..).all(crashed)).then(|| {
        format!(
            "crashes: not three starts that each ended with one more crash report ({})",
            repr(&crashes)
        )
    })
}

/// What the `--crashed-starts` run showed, for the check's first line.
pub fn crashed_said(read: ReadFn) -> String {
    let last = |name: &str| texts(read, name).last().cloned().unwrap_or_default();
    format!(
        "update: {}; way back: {}; next release: {}",
        last("drive-update.json"),
        last("drive-again.json"),
        last("drive-update-after.json")
    )
}

/// The cases of `--profile-question`, each with the answers its update.log must show, in order.
const QUESTION_CASES: [(&str, &[&str]); 5] = [
    ("put-back", &["put_back"]),
    ("keep", &["keep"]),
    ("try-again", &["try_again"]),
    ("closed", &["closed", "keep"]),
    ("damaged", &["keep"]),
];

/// The `reason=` of each `start_asked` line of an update.log, in order.
fn asked(log: &str) -> Vec<&str> {
    log.lines()
        .filter(|line| line.split_whitespace().nth(1) == Some("start_asked"))
        .map(|line| {
            line.split_whitespace()
                .find_map(|word| word.strip_prefix("reason="))
                .unwrap_or_default()
        })
        .collect()
}

/// `--profile-question` (ROADMAP P3.52): what the results say is wrong. `newer`, one Chromium major version above
/// `older`, crashed at three starts, and each case is another answer to its question.
pub fn question_problems(read: ReadFn, older: &str, newer: &str) -> Vec<String> {
    let mut out: Vec<String> = crashes_problem(read).into_iter().collect();
    let mut says = |file: String, want: &str| {
        let got = read(&file);
        if got.trim() != want {
            out.push(format!("{file}: {}, not {}", repr(tail(got.trim(), 200)), repr(want)));
        }
    };
    says("current-after-update.txt".into(), newer);
    // the snapshot that the newer version's first start took
    says("snapshot.txt".into(), "yes");
    for (case, _) in QUESTION_CASES {
        let (runs, passed) = if case == "try-again" {
            (newer, "")
        } else {
            (older, newer)
        };
        says(format!("{case}-current.txt"), runs);
        says(format!("{case}-running.txt"), runs);
        says(format!("{case}-passed-over.txt"), passed);
        // the key the newer version's Local State got after the first crash
        says(
            format!("{case}-local-state.txt"),
            if case == "put-back" { "no" } else { "yes" },
        );
    }
    for file in ["closed-ended.txt", "real-dialog-window.txt", "real-dialog-ended.txt"] {
        says(file.into(), "yes");
    }
    says("root-asked.txt".into(), "");
    for (case, answers) in QUESTION_CASES {
        let log = read(&format!("{case}-update.log"));
        if asked(&log) != answers {
            out.push(format!(
                "{case}: update.log has the answers {}, not {}",
                list_repr(&asked(&log)),
                list_repr(answers)
            ));
        }
        let questions: Vec<String> = (1..=answers.len() + 1)
            .map(|n| read(&format!("{case}-dialog-{n}.txt")))
            .filter(|arguments| !arguments.is_empty())
            .collect();
        if questions.len() != answers.len() {
            out.push(format!(
                "{case}: zenity was started {} time(s), not {}",
                questions.len(),
                answers.len()
            ));
        }
        // a snapshot that no longer verifies is not offered
        let offered = |arguments: &String| arguments.lines().any(|line| line == "Go back and put my profile back");
        if questions
            .iter()
            .any(|arguments| offered(arguments) == (case == "damaged"))
        {
            out.push(format!(
                "{case}: the question {} to put the profile back",
                if case == "damaged" { "offers" } else { "does not offer" }
            ));
        }
        let put_back = log.contains(" local_state_put_back ");
        if put_back != (case == "put-back") {
            out.push(format!(
                "{case}: update.log {} local_state_put_back",
                if put_back { "has" } else { "has no" }
            ));
        }
        let bookmarks = read(&format!("{case}-Bookmarks.txt"));
        let (has, lacks) = if case == "put-back" {
            ("before", "after")
        } else {
            ("after", "before")
        };
        let holds = |which: &str| bookmarks.contains(&format!("https://example.com/{which}"));
        if !holds(has) || holds(lacks) {
            out.push(format!(
                "{case}: the profile's bookmarks are not those of {has} the update ({})",
                repr(tail(&bookmarks, 200))
            ));
        }
    }
    // closed: nothing was written, so the next start counts the same crash and asks again
    let guard = read("closed-start-guard.txt");
    if !guard.starts_with(&format!("{newer} 2 starting ")) {
        out.push(format!(
            "closed: start-guard is {}, not the one of the third crashed start",
            repr(&guard)
        ));
    }
    let real = read("real-dialog-update.log");
    if asked(&real) != ["closed"] {
        out.push(format!(
            "real dialog: update.log has the answers {}, not closed alone",
            list_repr(&asked(&real))
        ));
    }
    out
}

/// What the `--profile-question` run showed, for the check's first line.
pub fn question_said(read: ReadFn) -> String {
    let answers = |case: &str| asked(&read(&format!("{case}-update.log"))).join(" then ");
    let cases = QUESTION_CASES.map(|(case, _)| case);
    cases
        .iter()
        .chain(&["real-dialog"])
        .map(|case| format!("{case}: {}", answers(case)))
        .collect::<Vec<_>>()
        .join("; ")
}

/// The cases of `--go-back`, in the order they run: what is done on the page, whether the update crossed a Chromium
/// major version, and whether the profile's snapshot from before it is gone.
pub const GO_BACK_CASES: [(&str, Act, bool, bool); 6] = [
    ("go-back", Act::GoBack, false, false),
    ("called-off", Act::CalledOff, false, false),
    ("put-back", Act::GoBack, true, false),
    ("damaged", Act::GoBackAnyway, true, false),
    ("no-copy", Act::GoBackAnyway, true, true),
    ("per-user", Act::GoBack, false, false),
];

/// `--go-back` (ROADMAP P3.27): what the results say is wrong. `minor` is the later release of the same Chromium
/// major version, `major` the one of a higher one.
pub fn go_back_problems(read: ReadFn, older: &str, minor: &str, major: &str) -> Vec<String> {
    let mut out = Vec::new();
    for (file, of, what) in [
        (
            "deps_exit",
            "apt-deps.txt",
            "what the browser depends on did not install",
        ),
        ("unpack_exit", "", "a package did not unpack"),
        (
            "per-user_exit",
            "per-user-install.txt",
            "the install for one user failed",
        ),
    ] {
        if read(file).trim() != "0" {
            out.push(format!("{what}: {}", tail(&read(of), 200)));
        }
    }
    if !read("root-asked.txt").trim().is_empty() {
        out.push(format!(
            "a process asked for root: {}",
            head(&read("root-asked.txt"), 200)
        ));
    }
    if read("snapshot.txt").trim() != "yes" {
        out.push("the first start across a major version took no snapshot of the profile".into());
    }
    for (case, act, crossed, no_copy) in GO_BACK_CASES {
        let want = Expected {
            act,
            new: if crossed { major } else { minor },
            old: older,
            major: crossed,
            no_copy,
        };
        let of = |what: &str| read(&format!("{case}-{what}"));
        let lines = |what: &str| of(what).lines().map(str::to_string).collect::<Vec<_>>();
        // what could not be read is empty here
        let there = |what: &str| Some(of(what)).filter(|text| !text.trim().is_empty());
        let mut found = match py::loads(&of("drive.json")) {
            Ok(seen) if seen.is_map() => way_back_page::problems(&seen, &want),
            _ => vec![format!(
                "the page's run wrote nothing: {}",
                tail(&of("drive-err.txt"), 200)
            )],
        };
        let left = Left {
            current: lines("current.txt"),
            running: lines("running.txt"),
            passed_over: Some(of("passed-over.txt")),
            log: there("update.log"),
            bookmarks: there("Bookmarks.txt"),
            local_state: there("Local-State.txt"),
        };
        found.extend(way_back_page::copy_problems(&left, &want));
        out.extend(found.iter().map(|what| format!("{case}: {what}")));
    }
    out
}

/// What the `--go-back` run showed, for the check's first line.
pub fn go_back_said(read: ReadFn) -> String {
    let runs = |case: &str| read(&format!("{case}-running.txt")).trim().replace('\n', " and ");
    GO_BACK_CASES
        .iter()
        .map(|(case, ..)| format!("{case}: {}", repr(&runs(case))))
        .collect::<Vec<_>>()
        .join("; ")
}

/// What the run showed, for the check's first line.
pub fn badge_said(read: ReadFn) -> String {
    let drive = drive_results(&read("drive-badge.json"));
    let overdue = drive_results(&read("drive-overdue.json"));
    format!(
        "overdue: {}; note {}; {}; the app menu button {} and {} items",
        texts(read, "drive-overdue.json").join(" | "),
        repr(overdue["note"].as_str().unwrap_or_default()),
        texts(read, "drive-badge.json").join(" | "),
        repr(drive["button"].as_str().unwrap_or_default()),
        drive["menu"].as_array().map_or(0, Vec::len)
    )
}

/// What the run showed, for the check's first line: each browser's lines, and its lines when its About page was
/// opened again.
pub fn two_said(read: ReadFn) -> String {
    let again = read("again-on");
    let mut said: Vec<String> = two_ports()
        .iter()
        .map(|port| {
            format!(
                "{port}: {}",
                texts(read, &format!("drive-update-{port}.json")).join(" | ")
            )
        })
        .collect();
    if !again.is_empty() {
        said.push(format!(
            "{again} again: {}",
            texts(read, &format!("drive-again-{again}.json")).join(" | ")
        ));
    }
    said.join("; ")
}
