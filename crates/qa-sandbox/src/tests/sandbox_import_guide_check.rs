// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The tests of `thoron-qa-sandbox sandbox-import-guide-check`: the parts of the check that do not need Windows
//! Sandbox. Its test of `copy_python` is not here: the check never copied Python, and the Sandbox checks that did copy
//! Thoron's Rust programs now.

use std::fs;

use thoron_common::powershell::{self, Ps};
use thoron_common::pyjson::{json, Value};

use super::fake_system::FakeSystem;
use super::{merge, object, Temp};
use crate::logon::{self, System};
use crate::sandbox_import_guide_check::*;
use thoron_qa::sandbox_install_check::{read_results, Results};

fn good() -> Results {
    object(json!({
        "installed": true, "thorium_window": true,
        "detect_running": {"exit": 0, "text": "Thorium (C:\\x\\User Data) (running: close it before an import)\n  Default"}, // privacy-check: allow
        "import_running": {"exit": 1, "text": "refused: the source browser is running; close it completely first"},
        "import_too_soon": {"exit": 1, "text": "refused: the source was written a moment ago (x), so its browser may still be closing; wait half a minute and import again"},
        "detect": {"exit": 0, "text": "Thorium (C:\\x\\User Data)\n  Default: Person 1"}, // privacy-check: allow
        "import": {"exit": 0, "text": "Imported 1 profile"}, "report": true, "marker_copied": true,
        "thoron_window": true, "marker_kept": true,
        "import_again": {"exit": 1, "text": "refused: C:\\y already holds a profile; nothing was changed"}, // privacy-check: allow
        "marker_after_again": true, "done": true}))
}

fn count(found: &Steps) -> usize {
    found.iter().map(|(_, v)| v.len()).sum()
}

fn step<'a>(found: &'a Steps, name: &str) -> &'a Vec<String> {
    &found.iter().find(|(s, _)| s == name).unwrap().1
}

#[test]
fn test_a_run_that_followed_the_guide() {
    let found = problems(&good());
    assert_eq!(count(&found), 0, "{found:?}");
}

#[test]
fn test_each_step_that_differs_from_the_guide() {
    let cases: Vec<(Value, &str)> = vec![
        (
            json!({"detect_running": {"exit": 0, "text": "Thorium\n  Default"}}),
            "detect, running",
        ),
        (json!({"import_running": {"exit": 0, "text": ""}}), "import, running"),
        (
            json!({"import_too_soon": {"exit": 0, "text": "Imported"}}),
            "import, too soon",
        ),
        (
            json!({"detect": {"exit": 0, "text": "Thorium (running: close it before an import)\n  Default"}}),
            "detect",
        ),
        (json!({"import": {"exit": 1, "text": "refused"}}), "import"),
        (json!({"report": false}), "import"),
        (json!({"marker_copied": false}), "import"),
        (json!({"marker_kept": false}), "first start"),
        (
            json!({"import_again": {"exit": 0, "text": "Imported"}}),
            "import, again",
        ),
        (json!({"marker_after_again": false}), "import, again"),
        (json!({"installed": false}), "setup"),
    ];
    for (change, name) in cases {
        let found = problems(&merge(&[&good(), &object(change.clone())]));
        assert_eq!(step(&found, name).len(), 1, "{change:?}: {found:?}");
        assert_eq!(count(&found), 1, "{change:?}: {found:?}");
    }
}

#[test]
fn test_the_sandbox_gets_the_installer_and_the_two_programs() {
    let temp = Temp::new("import-guide");
    let root = temp.path();
    let (installer, tools, work) = (
        root.join("thoron_installer.exe"),
        root.join("release"),
        root.join("work"),
    );
    fs::write(&installer, b"installer").unwrap();
    fs::create_dir(&tools).unwrap();
    fs::write(tools.join("thoron-detect.exe"), b"detect").unwrap();
    let refused = prepare(&installer, &tools, &work).unwrap_err();
    assert!(refused.0.contains("thoron-import-profile.exe"), "{}", refused.0);
    fs::write(tools.join("thoron-import-profile.exe"), b"import").unwrap();
    // the program that takes the steps is refused before the work folder is touched
    fs::create_dir_all(work.join("out")).unwrap();
    fs::write(work.join("out/results.json"), b"old").unwrap();
    let refused = prepare(&installer, &tools, &work).unwrap_err();
    assert_eq!(
        refused.0,
        format!(
            "--tools {} has no thoron-qa-sandbox-inside.exe (cargo build --release -p thoron-qa-sandbox builds it)",
            tools.display()
        )
    );
    assert!(work.join("out/results.json").is_file());
    fs::write(tools.join("thoron-qa-sandbox-inside.exe"), b"inside").unwrap();
    prepare(&installer, &tools, &work).unwrap();
    let mut names: Vec<String> = fs::read_dir(work.join("in/programs"))
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    assert_eq!(names, PROGRAMS.to_vec());
    assert!(work.join("in/install/thoron_installer.exe").is_file());
    assert_eq!(
        fs::read(work.join("in/tools/thoron-qa-sandbox-inside.exe")).unwrap(),
        b"inside"
    );
    assert!(!work.join("in/run.ps1").exists());
    assert!(!work.join("in/python").exists());
    assert!(!work.join("out/results.json").exists());
}

#[test]
fn test_the_sandbox_starts_the_steps_at_logon() {
    let wsb = crate::sandbox_import_guide_check::wsb(std::path::Path::new("work"));
    assert!(
        wsb.contains(r"<Command>C:\ThoronTest\in\tools\thoron-qa-sandbox-inside.exe import-guide-logon</Command>"),
        "{wsb}"
    );
    assert!(crate::inside_commands()
        .iter()
        .any(|(name, _)| *name == "import-guide-logon"));
}

#[test]
fn test_the_steps_are_reported_in_their_order() {
    let mut out = Vec::new();
    let found = problems(&merge(&[&good(), &object(json!({"report": false}))]));
    assert_eq!(report(&found, "IMPORT GUIDE CHECK", &mut out), 1);
    let text = String::from_utf8(out).unwrap();
    assert!(text.starts_with("PASS  setup\nPASS  detect, running\n"));
    assert!(text.contains("FAIL  import\n      no Thoron import report.json beside the destination\n"));
    assert!(text.ends_with("IMPORT GUIDE CHECK: FAILED (1 problem(s))\n"));
}

#[test]
fn test_a_missing_program_of_tools_is_named_with_its_package() {
    let temp = Temp::new("need");
    let refused = need(temp.path(), &[("thoron-qa-sandbox-inside", "thoron-qa-sandbox")]).unwrap_err();
    assert_eq!(
        refused.0,
        format!(
            "--tools {} has no thoron-qa-sandbox-inside.exe (cargo build --release -p thoron-qa-sandbox builds it)",
            temp.path().display()
        )
    );
    assert_eq!(head("abcdef", 2), "ab");
    assert_eq!(tail("abcdef", 2), "ef");
    assert_eq!(tail("ab", 5), "ab");
}

// --- inside the Sandbox --------------------------------------------------------------------------------------------

const HOME: &str = r"C:\Users\WDAGUtilityAccount"; // privacy-check: allow (the Sandbox's account)
const RESULTS: &str = r"C:\ThoronTest\out\results.json";

fn local() -> String {
    format!(r"{HOME}\AppData\Local")
}

fn programs() -> String {
    format!(r"{HOME}\Documents\Thoron tools")
}

fn browser() -> String {
    format!(r"{}\Thoron\Application\thoron.exe", local())
}

/// What the guide's commands print, by the number of their start (0 the installer, 1 Thorium's browser, 7 the
/// first start of Thoron): what a run that follows the guide prints, made in the console's own bytes.
fn printed() -> Vec<(usize, Vec<u8>, Vec<u8>)> {
    let local = local();
    vec![
        (
            2,
            format!("Thorium ({local}\\Thorium\\User Data) (running: close it before an import)\r\n  Default\r\n")
                .into_bytes(),
            Vec::new(),
        ),
        (
            3,
            Vec::new(),
            b"refused: the source browser is running; close it completely first\r\n".to_vec(),
        ),
        (
            4,
            Vec::new(),
            b"refused: the source was written a moment ago (x), so its browser may still be closing; wait half a \
              minute and import again\r\n"
                .to_vec(),
        ),
        (
            5,
            format!("\u{feff}Thorium ({local}\\Thorium\\User Data)\r\n  Default: Person 1\r\n").into_bytes(),
            Vec::new(),
        ),
        (6, b"Imported 1 profile\r\n".to_vec(), Vec::new()),
        (
            8,
            Vec::new(),
            format!("refused: {local}\\Thoron\\User Data already holds a profile; nothing was changed\r\n")
                .into_bytes(),
        ),
    ]
}

/// A Sandbox with the installer and the two programs in `in`, and what a run that follows the guide leaves:
/// Thorium's profile, the import's report and the file that came along; `change` changes it before the logon runs.
fn logged_on(make: &dyn Fn() -> FakeSystem, change: impl FnOnce(&mut FakeSystem)) -> (FakeSystem, u8, String) {
    let mut system = make();
    let local = local();
    system.put(r"C:\ThoronTest\in\install\thoron_AVX2_mini_installer.exe", b"MZ");
    system.put(r"C:\ThoronTest\in\programs\thoron-detect.exe", b"detect");
    system.put(r"C:\ThoronTest\in\programs\thoron-import-profile.exe", b"import");
    system.put(&browser(), b"MZ");
    system.put(&format!(r"{local}\Thorium\User Data\Local State"), b"{}");
    system.put(&format!(r"{local}\Thoron\Thoron import report.json"), b"{}");
    system.put(
        &format!(r"{local}\Thoron\User Data\Default\thorium-marker.txt"),
        b"came along\r\n",
    );
    system.window_programs = vec![r"\Application\thoron.exe"];
    system.printed_by_start = printed();
    system.exit_by_start = vec![(3, 1), (4, 1), (8, 1)];
    change(&mut system);
    let mut out = Vec::new();
    let code = logon(&system, &mut out);
    (system, code, String::from_utf8(out).unwrap())
}

fn ps_of(value: &Value) -> Ps {
    match value {
        Value::Bool(b) => Ps::Bool(*b),
        Value::Str(s) => Ps::Str(s.to_string_lossy()),
        n @ (Value::Int(_) | Value::Float(_)) => Ps::Int(n.as_i64().expect("an integer")),
        Value::Map(map) => Ps::Ordered(map.iter().map(|(k, v)| (k.to_string_lossy(), ps_of(v))).collect()),
        other => panic!("not written by the logon: {other:?}"),
    }
}

/// out\results.json as the logon left it, checked to be what ConvertTo-Json -Depth 5 wrote for it.
fn results(system: &FakeSystem) -> Ps {
    let text = system.text(RESULTS).expect("results.json");
    let text = text.strip_prefix('\u{feff}').expect("a BOM first");
    let text = text.strip_suffix("\r\n").expect("a CRLF last");
    let value: Value = thoron_common::pyjson::loads(text).unwrap();
    let ps = ps_of(&value);
    assert_eq!(powershell::convert_to_json(&ps, 5), text);
    ps
}

fn tool(text: &str, exit: i64) -> Ps {
    Ps::ordered([("text", Ps::from(text)), ("exit", Ps::Int(exit))])
}

#[test]
fn test_the_logon_follows_the_guide_and_records_each_command() {
    let (system, code, out) = logged_on(&FakeSystem::sandbox, |_| {});
    assert_eq!((code, out.as_str()), (0, ""));
    let local = local();
    let printed = printed();
    let text = |start: usize| -> String {
        let (_, out, err) = printed.iter().find(|(s, _, _)| *s == start).unwrap();
        // the files read as Get-Content reads them: a UTF-8 BOM taken off
        let out = String::from_utf8(out.clone()).unwrap();
        out.trim_start_matches('\u{feff}').to_string() + std::str::from_utf8(err).unwrap()
    };
    let expected = Ps::ordered([
        ("reached", Ps::from("import again")),
        ("installed", Ps::Bool(true)),
        ("thorium_window", Ps::Bool(true)),
        ("thorium_profile", Ps::Bool(true)),
        ("detect_running", tool(&text(2), 0)),
        ("import_running", tool(&text(3), 1)),
        ("import_too_soon", tool(&text(4), 1)),
        ("detect", tool(&text(5), 0)),
        ("import", tool(&text(6), 0)),
        ("report", Ps::Bool(true)),
        ("marker_copied", Ps::Bool(true)),
        ("thoron_window", Ps::Bool(true)),
        ("marker_kept", Ps::Bool(true)),
        ("import_again", tool(&text(8), 1)),
        ("marker_after_again", Ps::Bool(true)),
        ("done", Ps::Bool(true)),
    ]);
    assert_eq!(results(&system), expected);
    // the file put into Thorium's profile, written as Set-Content writes it
    assert_eq!(
        system
            .text(&format!(r"{local}\Thorium\User Data\Default\thorium-marker.txt"))
            .unwrap(),
        "came along\r\n"
    );
    // the programs copied as Copy-Item -Recurse copies a folder to a name that is not there yet
    assert_eq!(
        system.text(&format!(r"{}\thoron-detect.exe", programs())).unwrap(),
        "detect"
    );
    let steps: Vec<String> = system.done.borrow().clone();
    let at = |line: &str| {
        steps
            .iter()
            .position(|s| s == line)
            .unwrap_or_else(|| panic!("{line}\n{steps:#?}"))
    };
    let temp = format!(r"{local}\Temp");
    let thorium = format!(r"{local}\Thorium\User Data");
    let thoron = format!(r"{local}\Thoron\User Data");
    let redirected = format!(r"-NoNewWindow > {temp}\tool-out.txt 2> {temp}\tool-err.txt");
    let import = format!(
        r#"start {}\thoron-import-profile.exe --from "{thorium}" --to "{thoron}" {redirected} (in {})"#,
        programs(),
        programs()
    );
    let detect = format!(
        r"start {}\thoron-detect.exe {redirected} (in {})",
        programs(),
        programs()
    );
    let order = [
        format!(r"copy C:\ThoronTest\in\install\thoron_AVX2_mini_installer.exe {temp}\installer.exe"),
        "wait 0 300000".to_string(),
        format!(r"copy C:\ThoronTest\in\programs {} -Recurse", programs()),
        format!(
            r#"start {} --user-data-dir="{thorium}" --no-first-run about:blank (in {})"#,
            browser(),
            programs()
        ),
        "sleep 25000".to_string(),
        detect.clone(),
        "wait 2 300000".to_string(),
        import.clone(),
        "wait 3 300000".to_string(),
        "close 101".to_string(),
        "kill thoron".to_string(),
        import.clone(),
        "wait 4 300000".to_string(),
        "sleep 40000".to_string(),
        detect,
        import.clone(),
        format!(r"start {} --no-first-run about:blank (in {})", browser(), programs()),
        "sleep 25000".to_string(),
        "close 107".to_string(),
        "kill thoron".to_string(),
        "sleep 40000".to_string(),
        import,
        "wait 8 300000".to_string(),
        "Stop-Computer -Force".to_string(),
    ];
    let mut last = 0;
    for line in &order {
        let found = steps[last..]
            .iter()
            .position(|s| s == line)
            .map(|i| i + last)
            .unwrap_or_else(|| panic!("{line} after step {last}\n{steps:#?}"));
        last = found + 1;
    }
    // the installer starts where this program started, before any Set-Location
    assert!(
        at(&format!(
            r"start {temp}\installer.exe --silent --do-not-launch-chrome (in C:\Windows\System32)"
        )) < at("wait 0 300000")
    );
    let trace = system.text(r"C:\ThoronTest\out\trace.txt").unwrap();
    let marks: Vec<&str> = trace.lines().map(|l| l.split_once(' ').unwrap().1).collect();
    assert_eq!(
        marks,
        [
            "step: install Thoron (not its first start)",
            "step: section 1: the programs in a folder, a terminal in it",
            "step: a Thorium profile",
            "step: detect while Thorium runs",
            "step: import while Thorium runs",
            "step: import right after Thorium closed",
            "step: detect",
            "step: import",
            "step: first start on the imported profile",
            "step: import again",
            "done",
        ]
    );
}

#[test]
fn test_what_the_logon_wrote_is_what_the_check_reads() {
    let temp = Temp::new("guide-logon-read");
    let (system, _, _) = logged_on(&FakeSystem::sandbox, |_| {});
    let file = temp.path().join("results.json");
    fs::write(&file, system.files.borrow()[RESULTS].clone()).unwrap();
    let read = read_results(&file);
    assert_eq!(read["detect"]["exit"], json!(0));
    assert_eq!(read["import_again"]["exit"], json!(1));
    let mut out = Vec::new();
    assert_eq!(
        report(&problems(&read), "IMPORT GUIDE CHECK", &mut out),
        0,
        "{}",
        String::from_utf8_lossy(&out)
    );
}

#[test]
fn test_a_command_that_does_not_end_is_ended_and_recorded_as_a_timeout() {
    let detect = format!(r"{}\thoron-detect.exe", programs());
    let (system, _, _) = logged_on(&FakeSystem::sandbox, |s| s.hanging = vec![detect]);
    let found = results(&system);
    let timeout = Ps::ordered([("text", Ps::from("")), ("exit", Ps::from("timeout"))]);
    assert_eq!(found.get("detect_running"), Some(&timeout));
    assert_eq!(found.get("detect"), Some(&timeout));
    assert!(system.done.borrow().contains(&"kill 2".to_string()));
    assert_eq!(found.get("done"), Some(&Ps::Bool(true)));
}

#[test]
fn test_what_threw_ends_the_steps_and_the_pc_still_shuts_down() {
    // no installer in `in`: Copy-Item was given a null path
    let (system, code, _) = logged_on(&FakeSystem::sandbox, |s| {
        s.files
            .borrow_mut()
            .remove(r"C:\ThoronTest\in\install\thoron_AVX2_mini_installer.exe");
    });
    let found = results(&system);
    assert_eq!(code, 0);
    assert_eq!(
        found,
        Ps::ordered([
            ("reached", Ps::from("install Thoron (not its first start)")),
            ("error", Ps::from(logon::NULL_PATH)),
            ("done", Ps::Bool(true)),
        ])
    );
    assert_eq!(system.done.borrow().last().unwrap(), "Stop-Computer -Force");
    // one of the guide's programs that does not start: Start-Process threw
    let detect = format!(r"{}\thoron-detect.exe", programs());
    let (system, _, _) = logged_on(&FakeSystem::sandbox, |s| s.not_starting = vec![detect]);
    let found = results(&system);
    assert_eq!(found.get("reached"), Some(&Ps::from("detect while Thorium runs")));
    assert_eq!(
        found.get("error"),
        Some(&Ps::Str(logon::start_failed(&std::io::Error::from_raw_os_error(2))))
    );
    assert_eq!(found.get("detect_running"), None);
}

#[test]
fn test_the_logon_refuses_outside_the_sandbox() {
    let (system, code, out) = logged_on(&FakeSystem::elsewhere, |_| {});
    assert_eq!((code, out.as_str()), (2, "only inside Windows Sandbox\n"));
    assert!(system.text(RESULTS).is_none());
    assert!(!system
        .done
        .borrow()
        .iter()
        .any(|s| s.starts_with("start ") || s == "Stop-Computer -Force"));
}

#[test]
fn test_what_a_program_printed_is_read_as_get_content_reads_it() {
    let system = FakeSystem::sandbox();
    let read = |bytes: &[u8]| {
        system.put(r"C:\t.txt", bytes);
        logon::read_text_default(&system, r"C:\t.txt")
    };
    assert_eq!(read(b""), Some(String::new()));
    assert_eq!(read(b"\xef\xbb\xbf"), Some(String::new()));
    assert_eq!(read(b"plain\r\n"), Some("plain\r\n".into()));
    assert_eq!(read(b"\xef\xbb\xbfa\xc3\xa9"), Some("a\u{e9}".into()));
    assert_eq!(read(b"\xff\xfea\0\xe9\0"), Some("a\u{e9}".into()));
    assert_eq!(read(b"\xfe\xff\0a\0\xe9"), Some("a\u{e9}".into()));
    assert_eq!(read(b"\xff\xfe\0\0a\0\0\0"), Some("a".into()));
    assert_eq!(read(b"\0\0\xfe\xff\0\0\0a"), Some("a".into()));
    assert_eq!(read(b"\xff\xfea\0b"), Some("a\u{fffd}".into()));
    assert_eq!(logon::read_text_default(&system, r"C:\none.txt"), None);
}

#[test]
fn test_a_folder_is_copied_as_copy_item_recurse_copies_it() {
    // measured: to a name that is not there the folder becomes it; to a folder that is there it goes inside
    let temp = Temp::new("copy-tree");
    let root = temp.path();
    let (src, dest) = (root.join("src"), root.join("dest"));
    fs::create_dir_all(src.join("sub")).unwrap();
    fs::write(src.join("a.txt"), b"a").unwrap();
    fs::write(src.join("sub").join("b.txt"), b"b").unwrap();
    let real = logon::Real::default();
    real.copy_tree(src.to_str().unwrap(), dest.to_str().unwrap()).unwrap();
    assert_eq!(fs::read(dest.join("sub").join("b.txt")).unwrap(), b"b");
    assert!(!dest.join("src").exists());
    real.copy_tree(src.to_str().unwrap(), dest.to_str().unwrap()).unwrap();
    assert_eq!(fs::read(dest.join("src").join("a.txt")).unwrap(), b"a");
    assert_eq!(fs::read(dest.join("src").join("sub").join("b.txt")).unwrap(), b"b");
    // a source that is not there copies nothing
    let missing = root.join("none");
    let other = root.join("other");
    assert!(real
        .copy_tree(missing.to_str().unwrap(), other.to_str().unwrap())
        .is_err());
    assert!(!other.exists());
}
