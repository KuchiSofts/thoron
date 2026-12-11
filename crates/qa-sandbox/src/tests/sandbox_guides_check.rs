// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The tests of `thoron-qa-sandbox sandbox-guides-check`: the parts of the check that do not need Windows Sandbox.

use std::cell::RefCell;
use std::path::Path;

use thoron_common::pyjson::{json, Map};
use thoron_common::sha256;
use thoron_qa::uia;
use thoron_qa::uia::fake::{Node, World};

use super::fake_system::{FakeSystem, SID};
use super::{merge, object, Temp};
use crate::logon::{self, System};
use crate::sandbox_guides_check::*;

fn good() -> Map {
    object(
        json!({"readonly_result": "Image: x | Text: Thoron could not be installed | Text: 109 | Pane: ",
        "readonly_exit": 109, "install_question_found": true, "install_done_found": true, "install_exit": 0,
        "install_folder": true, "install_entry": "Thoron 0.1.1", "install_task": true, "first_window": true,
        "first_profile": true, "mode_file": "off", "mode_scheduled_exit": 9, "remove_backup": true,
        "remove_question": true, "remove_boxes": ["box = Off"], "remove_program_gone": true,
        "remove_entry_gone": true, "remove_task_gone": true, "remove_profile_kept": true,
        "portable_hash_matches": true, "portable_extracted": true, "portable_window": true,
        "portable_profile": true, "portable_gone": true, "done": true}),
    )
}

fn step<'a>(found: &'a Problems, name: &str) -> &'a Vec<String> {
    &found.iter().find(|(s, _)| s == name).unwrap().1
}

fn count(found: &Problems) -> usize {
    found.iter().map(|(_, v)| v.len()).sum()
}

#[test]
fn test_a_run_that_followed_every_step() {
    let found = problems(&good());
    assert_eq!(count(&found), 0, "{found:?}");
}

#[test]
fn test_each_step_that_differs_from_its_guide() {
    let cases = [
        (
            json!({"readonly_result": "Text: something else"}),
            "install, step 3: read-only folder",
            "109",
        ),
        (
            json!({"readonly_exit": 0}),
            "install, step 3: read-only folder",
            "ended with 0",
        ),
        (
            json!({"install_question_found": false}),
            "install, step 4",
            "no question",
        ),
        (
            json!({"install_done_found": false}),
            "install, step 4",
            "no message at the end",
        ),
        (
            json!({"install_exit": "timeout"}),
            "install, step 4",
            "ended with timeout",
        ),
        (json!({"install_folder": false}), "install, step 5", "no thoron.exe"),
        (
            json!({"install_entry": null}),
            "install, step 6",
            "list of installed apps",
        ),
        (
            json!({"install_task": false}),
            "install, step 7",
            "no daily update task",
        ),
        (json!({"first_profile": false}), "first start", "make its profile"),
        (json!({"mode_file": ""}), "updates, section 4", "update-mode holds"),
        (json!({"mode_scheduled_exit": 4}), "updates, section 4", "ended with 4"),
        (
            json!({"remove_question": false}),
            "remove, installed, step 3",
            "no Uninstall question",
        ),
        (
            json!({"remove_boxes": ["box = On"]}),
            "remove, installed, step 4",
            "not unticked",
        ),
        (json!({"remove_boxes": []}), "remove, installed, step 4", "not unticked"),
        (
            json!({"remove_profile_kept": false}),
            "remove, installed",
            "profile was not kept",
        ),
        (json!({"remove_task_gone": false}), "remove, installed", "daily task"),
        (json!({"portable_hash_matches": false}), "portable, step 2", "SHA-256"),
        (json!({"portable_extracted": false}), "portable, step 3", "Extract All"),
        (json!({"portable_profile": false}), "portable, step 4", "User Data"),
        (
            json!({"portable_gone": false}),
            "remove, portable",
            "could not be deleted",
        ),
        (json!({"error_install": "boom"}), "script", "error_install: boom"),
    ];
    for (change, name, words) in cases {
        let found = problems(&merge(&[&good(), &object(change.clone())]));
        assert_eq!(step(&found, name).len(), 1, "{change:?}: {found:?}");
        assert!(step(&found, name)[0].contains(words), "{change:?}: {found:?}");
        assert_eq!(count(&found), 1, "{change:?}: {found:?}");
    }
}

#[test]
fn test_a_single_box_saved_as_a_string_still_counts() {
    let found = problems(&merge(&[&good(), &object(json!({"remove_boxes": "box = Off"}))]));
    assert!(step(&found, "remove, installed, step 4").is_empty());
}

const INSTALLER: &str = r"C:\ThoronTest\in\install\thoron_AVX2_mini_installer.exe";
const ZIP: &str = r"C:\ThoronTest\in\portable\thoron-0.1.1-portable.zip";
const DOCS: &str = r"C:\Users\WDAGUtilityAccount\Documents"; // privacy-check: allow (Windows Sandbox's own account)
const SETUP: &str = r"C:\Users\WDAGUtilityAccount\AppData\Local\Thoron\Application\0.1.1\Installer\setup.exe"; // privacy-check: allow (Windows Sandbox's own account)
const QUESTION: isize = 900;

fn app(s: &FakeSystem) -> String {
    format!(r"{}\Thoron\Application", s.env("LOCALAPPDATA"))
}

fn data(s: &FakeSystem) -> String {
    format!(r"{}\Thoron\User Data", s.env("LOCALAPPDATA"))
}

fn task() -> String {
    format!("{TASK}{SID}")
}

fn entry_key() -> String {
    format!(r"{UNINSTALL}\Thoron")
}

/// A Sandbox where the guides work. Its starts, by number: 0 the installer in its read-only folder, 1 the one in
/// Downloads, 2 Thoron, 3 ThoronSetup --scheduled, 4 the uninstall command, 5 the portable Thoron.exe.
fn guided() -> FakeSystem {
    let mut s = FakeSystem::sandbox();
    s.put(INSTALLER, b"MZ installer");
    let zip = b"PK portable".to_vec();
    s.put(ZIP, &zip);
    let line = format!("{}  thoron-0.1.1-portable.zip\n", sha256::hex(&sha256::digest(&zip)));
    s.put(
        r"C:\ThoronTest\in\SHA256SUMS",
        format!("0000  installer.exe\n{line}").as_bytes(),
    );
    s.archive = vec![("ThoronPortable/Thoron.exe", b"MZ")];
    s.dirs.borrow_mut().push(DOCS.into());
    s.window_programs = vec![r"Application\thoron.exe", r"ThoronPortable\Thoron.exe"];
    // each installer has its task dialog; the one from the read-only folder ends with 109, after its 3rd look
    s.dialogs = RefCell::new(vec![(1000, 700), (1001, 701)]);
    s.exit_by_start = vec![(0, 109), (3, 9)];
    s.ends_after = vec![
        (r"install\thoron_AVX2_mini_installer.exe", 3),
        (r"Downloads\thoron_AVX2_mini_installer.exe", 4),
    ];
    let (app, data) = (app(&s), data(&s));
    let installed = app.clone();
    let removed = app.clone();
    s.on_start = vec![
        (
            1,
            Box::new(move |s: &FakeSystem| {
                s.put(&format!(r"{installed}\thoron.exe"), b"MZ");
                s.put(SETUP, b"MZ");
                s.put(&format!(r"{installed}\0.1.1\Installer\ThoronSetup.exe"), b"MZ");
                let mut texts = s.texts.borrow_mut();
                texts.push((entry_key(), "DisplayName".into(), "Thoron".into()));
                texts.push((entry_key(), "DisplayVersion".into(), "0.1.1".into()));
                texts.push((
                    entry_key(),
                    "UninstallString".into(),
                    format!("\"{SETUP}\" --uninstall --channel=stable"),
                ));
                s.tasks.borrow_mut().push(task());
            }),
        ),
        (
            2,
            Box::new(move |s: &FakeSystem| s.put(&format!(r"{data}\Local State"), b"{}")),
        ),
        (
            4,
            Box::new(move |s: &FakeSystem| {
                s.files.borrow_mut().remove(&format!(r"{removed}\thoron.exe"));
                s.texts.borrow_mut().retain(|(key, _, _)| *key != entry_key());
                s.tasks.borrow_mut().clear();
            }),
        ),
        (
            5,
            Box::new(|s: &FakeSystem| s.put(&format!(r"{DOCS}\ThoronPortable\User Data\Local State"), b"{}")),
        ),
    ];
    s
}

/// The dialogs and Thoron's own uninstall question, as UI Automation shows them.
fn desktop(question: Node) -> World {
    let readonly = Node::new("readonly").handle(700).with(vec![
        Node::new("i").named("x").kind(50006),
        Node::new("t1").named("Thoron could not be installed").kind(50020),
        Node::new("t2").named("109").kind(50020),
        Node::new("p").named("").kind(50033),
    ]);
    let install = Node::new("install").handle(701).with(vec![
        Node::new("t").named("Install Thoron?").kind(50020),
        Node::new("yes").named("Install"),
    ]);
    World::new(vec![readonly, install, question]).process("thoron", &[4100])
}

fn question() -> Node {
    question_closing_after(1)
}

/// The question, closed by the `presses`-th Enter or Invoke.
fn question_closing_after(presses: usize) -> Node {
    Node::new("question")
        .pid(4100)
        .handle(QUESTION)
        .focusable()
        .gone_after_presses(presses)
        .with(vec![
            Node::new("box")
                .named("Also delete your browsing data")
                .kind(uia::CHECK_BOX)
                .toggled(0),
            Node::new("uninstall")
                .named("Uninstall")
                .at(300.0, 400.0, 90.0, 30.0)
                .invokable(),
            Node::new("cancel")
                .named("Cancel")
                .at(400.0, 400.0, 90.0, 30.0)
                .invokable(),
        ])
}

fn results_text(s: &FakeSystem) -> String {
    s.text(r"C:\ThoronTest\out\results.json")
        .unwrap()
        .trim_start_matches('\u{feff}')
        .to_string()
}

fn results(s: &FakeSystem) -> Map {
    object(thoron_common::pyjson::loads(&results_text(s)).unwrap())
}

#[test]
fn test_the_guides_followed_in_the_sandbox_pass_the_check() {
    let s = guided();
    let world = desktop(question());
    let mut out = Vec::new();
    assert_eq!(logon(&s, &world, &mut out), 0);
    let found = results(&s);
    assert_eq!(count(&problems(&found)), 0, "{found:?}");
    // the findings in the script's order
    let text = results_text(&s);
    let keys = [
        "reached",
        "readonly_question",
        "readonly_result",
        "readonly_exit",
        "install_question",
        "install_question_found",
        "install_done",
        "install_done_found",
        "install_exit",
        "install_folder",
        "install_entry",
        "install_task",
        "first_window",
        "first_profile",
        "mode_file",
        "mode_scheduled_exit",
        "remove_backup",
        "remove_command_found",
        "remove_question",
        "remove_boxes",
        "remove_buttons",
        "remove_pressed",
        "remove_exit",
        "remove_program_gone",
        "remove_entry_gone",
        "remove_task_gone",
        "remove_profile_kept",
        "portable_hash_matches",
        "portable_extracted",
        "portable_window",
        "portable_profile",
        "portable_gone",
        "done",
    ];
    let at: Vec<usize> = keys
        .iter()
        .map(|key| {
            text.find(&format!("\"{key}\":"))
                .unwrap_or_else(|| panic!("{key}: {text}"))
        })
        .collect();
    assert!(at.windows(2).all(|pair| pair[0] < pair[1]), "{text}");
    assert!(!text.contains("\"error"), "{text}");
    assert_eq!(found["reached"], json!("remove, portable"));
    assert_eq!(
        found["readonly_question"],
        json!("Image: x | Text: Thoron could not be installed | Text: 109 | Pane: ")
    );
    assert_eq!(
        found["install_question"],
        json!("Text: Install Thoron? | Button: Install")
    );
    assert_eq!(found["install_entry"], json!("Thoron 0.1.1"));
    assert_eq!(found["remove_boxes"], json!(["box = Off"]));
    assert_eq!(found["remove_buttons"], json!(2));
    assert_eq!(found["remove_exit"], json!(0));
    assert_eq!(found["remove_pressed"], json!("enter"));
    // the buttons are pressed by their IDs, the question's default button with Enter: never by their words
    let done = s.done.borrow();
    let clicks: Vec<&String> = done.iter().filter(|line| line.starts_with("click ")).collect();
    assert_eq!(
        clicks,
        [
            "click 700 6",
            "click 700 1",
            "click 700 8",
            "click 701 6",
            "click 701 1"
        ]
    );
    assert_eq!(world.log(), ["focus question", "enter"]);
    assert!(done
        .iter()
        .any(|line| *line == format!("schtasks.exe /Query /TN {}", task())));
    let starts: Vec<String> = done.iter().filter(|line| line.starts_with("start ")).cloned().collect();
    let (app, docs) = (app(&s), DOCS);
    let downloads = format!(r"{}\Downloads", s.env("USERPROFILE"));
    assert_eq!(
        starts,
        [
            format!("start {INSTALLER}"),
            format!(r"start {downloads}\thoron_AVX2_mini_installer.exe"),
            format!(r"start {app}\thoron.exe --no-first-run about:blank"),
            format!(r"start {app}\0.1.1\Installer\ThoronSetup.exe --scheduled --variant=win-x64-avx2"),
            format!("start {SETUP} --uninstall --channel=stable"),
            format!(r"start {docs}\ThoronPortable\Thoron.exe --no-first-run about:blank"),
        ]
    );
    // the guide's command, as it is written there: Set-Content's own encoding and line end
    assert_eq!(s.text(&format!(r"{app}\update-mode")).unwrap(), "off\r\n");
    assert!(done.iter().any(|line| *line == format!("CopyHere {ZIP} {DOCS}")));
    assert!(done
        .iter()
        .any(|line| *line == format!(r"Remove-Item {DOCS}\ThoronPortable -Recurse")));
    assert_eq!(done.last().unwrap(), "Stop-Computer -Force");
    let trace = s.text(r"C:\ThoronTest\out\trace.txt").unwrap();
    assert!(
        trace.starts_with("\u{feff}12:34:56 ui automation: True True\r\n"),
        "{trace}"
    );
    assert!(trace.ends_with("12:34:56 done\r\n"), "{trace}");
}

#[test]
fn test_each_section_that_throws_is_kept_and_the_next_one_still_runs() {
    // no installer: Start-Process and Copy-Item were given $null
    let s = guided();
    s.files.borrow_mut().remove(INSTALLER);
    assert_eq!(logon(&s, &desktop(question()), &mut Vec::new()), 0);
    let found = results(&s);
    assert_eq!(found["error_readonly"], json!(NO_FILE_PATH));
    assert_eq!(found["error_install"], json!(logon::NULL_PATH));
    assert_eq!(found["reached"], json!("remove, portable"));
    assert_eq!(found["portable_gone"], json!(true));

    // no dialog: Inside of [IntPtr]::Zero
    let mut s = guided();
    s.dialogs = RefCell::new(Vec::new());
    assert_eq!(logon(&s, &desktop(question()), &mut Vec::new()), 0);
    let found = results(&s);
    let none = "ui automation error: Exception calling \"FromHandle\" with \"1\" argument(s): \"hwnd cannot be \
                IntPtr.Zero or null.\"";
    assert_eq!(found["readonly_question"], json!(none));
    assert_eq!(found["install_question"], json!(none));
    assert_eq!(found["install_question_found"], json!(false));
    assert!(found.get("readonly_result").is_none());

    // a check box without a TogglePattern
    let s = guided();
    let odd = Node::new("question")
        .pid(4100)
        .with(vec![Node::new("box").kind(uia::CHECK_BOX)]);
    assert_eq!(logon(&s, &desktop(odd), &mut Vec::new()), 0);
    let found = results(&s);
    assert_eq!(
        found["error_remove"],
        json!("Exception calling \"GetCurrentPattern\" with \"1\" argument(s): \"Unsupported Pattern.\"")
    );
    assert_eq!(found["remove_question"], json!(true));
    assert_eq!(found["portable_extracted"], json!(true));

    // no zip: Get-FileHash was given $null
    let s = guided();
    s.files.borrow_mut().remove(ZIP);
    assert_eq!(logon(&s, &desktop(question()), &mut Vec::new()), 0);
    let found = results(&s);
    assert_eq!(found["error"], json!(logon::NULL_PATH));
    assert_eq!(found["reached"], json!("portable, steps 2 to 4"));
}

#[test]
fn test_an_uninstall_command_without_arguments_is_refused_as_start_process_refused_it() {
    let mut s = guided();
    s.on_start.retain(|(start, _)| *start != 1);
    s.on_start.push((
        1,
        Box::new(|s: &FakeSystem| {
            let mut texts = s.texts.borrow_mut();
            texts.push((entry_key(), "DisplayName".into(), "Thoron".into()));
            texts.push((entry_key(), "UninstallString".into(), format!("\"{SETUP}\"")));
        }),
    ));
    assert_eq!(logon(&s, &desktop(question()), &mut Vec::new()), 0);
    let found = results(&s);
    assert_eq!(found["remove_command_found"], json!(true));
    assert_eq!(found["error_remove"], json!(NO_ARGUMENTS));
    assert_eq!(found["install_entry"], json!("Thoron "));
    assert_eq!(found["install_task"], json!(false));
}

#[test]
fn test_the_uninstall_command_is_split_as_the_scripts_match_split_it() {
    let split = |s: &str| {
        let (a, b) = split_command(s);
        (a, b)
    };
    assert_eq!(
        split("\"C:\\a b\\setup.exe\"  --uninstall --x"),
        ("C:\\a b\\setup.exe".into(), "--uninstall --x".into())
    );
    assert_eq!(
        split("\"C:\\a b\\setup.exe\""),
        ("C:\\a b\\setup.exe".into(), String::new())
    );
    assert_eq!(
        split("C:\\setup.exe --uninstall"),
        ("C:\\setup.exe --uninstall".into(), String::new())
    );
    assert_eq!(split(""), (String::new(), String::new()));
    assert_eq!(split("\"\" --x"), ("\"\" --x".into(), String::new()));
    assert_eq!(split("\"a\" b\n"), ("a".into(), "b".into()));
    assert_eq!(split("\"a\" b\nc"), ("\"a\" b\nc".into(), String::new()));
}

#[test]
fn test_outside_the_sandbox_it_stops_at_once() {
    let s = FakeSystem::elsewhere();
    let mut out = Vec::new();
    assert_eq!(logon(&s, &desktop(question()), &mut out), 2);
    assert!(s.done.borrow().is_empty());
    assert_eq!(String::from_utf8(out).unwrap(), "only inside Windows Sandbox\n");
}

#[test]
fn test_the_sandbox_starts_the_steps_at_logon_with_the_program_from_tools() {
    let wsb = crate::sandbox_guides_check::wsb(Path::new("work"));
    assert!(
        wsb.contains(r"<Command>C:\ThoronTest\in\tools\thoron-qa-sandbox-inside.exe guides-logon</Command>"),
        "{wsb}"
    );
    assert!(crate::inside_commands().iter().any(|(name, _)| *name == LOGON));
    // a --tools without the program is refused before anything is made
    let temp = Temp::new("guides-tools");
    let work = temp.path().join("work");
    let argv: Vec<String> = [
        "--installer",
        "i.exe",
        "--chrome-bin",
        "c",
        "--launcher",
        "l.exe",
        "--updater",
        "u.exe",
        "--work",
        work.to_str().unwrap(),
        "--tools",
        temp.path().to_str().unwrap(),
    ]
    .map(String::from)
    .to_vec();
    let (mut out, mut err) = (Vec::new(), Vec::new());
    assert_ne!(main(&argv, &mut out, &mut err), 0);
    assert!(String::from_utf8(err)
        .unwrap()
        .contains("has no thoron-qa-sandbox-inside.exe"));
    assert!(!work.exists());
}

#[test]
fn test_the_boxes_are_printed_as_python_printed_them() {
    // `boxes = r.get("remove_boxes") or []`: a dict is gone through by its keys and printed as it is
    let mut r = good();
    r.insert("remove_boxes".into(), json!({"box = On": 1}));
    let found = problems(&r);
    assert_eq!(
        step(&found, "remove, installed, step 4"),
        &vec!["the box that deletes browsing data is not unticked: {'box = On': 1}".to_string()]
    );
    r.insert("remove_boxes".into(), json!("box = On"));
    assert_eq!(
        step(&problems(&r), "remove, installed, step 4"),
        &vec!["the box that deletes browsing data is not unticked: ['box = On']".to_string()]
    );
}

#[test]
fn test_an_enter_that_came_before_the_focus_is_pressed_again() {
    let s = guided();
    let world = desktop(question_closing_after(2));
    assert_eq!(logon(&s, &world, &mut Vec::new()), 0);
    let found = results(&s);
    assert_eq!(found["remove_pressed"], json!("enter, 2 tries"));
    assert_eq!(count(&problems(&found)), 0, "{found:?}");
    assert_eq!(world.log(), ["focus question", "enter", "focus question", "enter"]);
}

#[test]
fn test_a_question_that_enter_never_closes_gets_its_uninstall_button_pressed() {
    let s = guided();
    let world = desktop(question_closing_after(4));
    assert_eq!(logon(&s, &world, &mut Vec::new()), 0);
    let found = results(&s);
    assert_eq!(found["remove_pressed"], json!("the Uninstall button"));
    assert_eq!(count(&problems(&found)), 0, "{found:?}");
    let log = world.log();
    assert_eq!(log.iter().filter(|l| *l == "enter").count(), 3);
    assert_eq!(log.last().unwrap(), "invoke Uninstall");
}

#[test]
fn test_a_question_that_stays_open_is_said_plainly() {
    let s = guided();
    let world = desktop(question_closing_after(99));
    logon(&s, &world, &mut Vec::new());
    let found = results(&s);
    assert_eq!(found["remove_pressed"], json!("nothing: the question stayed open"));
    // nothing will uninstall: no 300 s wait for it
    assert_eq!(found["remove_exit"], json!("question left open"));
    assert!(s.done.borrow().iter().any(|line| line == "kill thoron"));
    assert!(step(&problems(&found), "remove, installed, step 4").contains(
        &"Uninstall could not be pressed: Enter (3 tries) and its Uninstall button left the question open".to_string()
    ));
}

#[test]
fn test_a_mirrored_question_gets_its_right_button_pressed_in_a_right_to_left_language() {
    let mut s = guided();
    s.right_to_left = true;
    let mirrored = Node::new("question")
        .pid(4100)
        .handle(QUESTION)
        .focusable()
        .gone_after_presses(4)
        .with(vec![
            Node::new("box").kind(uia::CHECK_BOX).toggled(0),
            Node::new("cancel")
                .named("Cancel")
                .at(300.0, 400.0, 90.0, 30.0)
                .invokable(),
            Node::new("uninstall")
                .named("Uninstall")
                .at(400.0, 400.0, 90.0, 30.0)
                .invokable(),
        ]);
    let world = desktop(mirrored);
    logon(&s, &world, &mut Vec::new());
    assert_eq!(results(&s)["remove_pressed"], json!("the Uninstall button"));
    assert_eq!(world.log().last().unwrap(), "invoke Uninstall");
}
