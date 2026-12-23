// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! What the logon commands share: each check's configuration that starts its command of the program inside, the
//! refusal outside the Sandbox, the system's steps as PowerShell's cmdlets took them, and PowerShell's own
//! conversions.

use std::cmp::Ordering;
use std::fs;
#[cfg(windows)]
use std::path::Path;

use super::fake_system::FakeSystem;
use super::Temp;
use crate::logon::{self, Start, System};

/// A configuration byte for byte as the checks wrote it when PowerShell's command was swapped for theirs: no GPU,
/// the two shared folders of `work` (escaped) and `extra`, `command` of the program inside at logon.
fn configuration(work: &str, networking: &str, memory: u32, extra: &str, command: &str) -> String {
    let sep = std::path::MAIN_SEPARATOR;
    format!(
        "<Configuration><VGpu>Disable</VGpu><Networking>{networking}</Networking><MemoryInMB>{memory}</MemoryInMB>\
         <ClipboardRedirection>Disable</ClipboardRedirection><PrinterRedirection>Disable</PrinterRedirection>\
         <MappedFolders><MappedFolder><HostFolder>{work}{sep}in</HostFolder>\
         <SandboxFolder>C:\\ThoronTest\\in</SandboxFolder><ReadOnly>true</ReadOnly></MappedFolder>\
         <MappedFolder><HostFolder>{work}{sep}out</HostFolder><SandboxFolder>C:\\ThoronTest\\out</SandboxFolder>\
         <ReadOnly>false</ReadOnly></MappedFolder>{extra}</MappedFolders><LogonCommand>\
         <Command>C:\\ThoronTest\\in\\tools\\thoron-qa-sandbox-inside.exe {command}</Command></LogonCommand>\
         </Configuration>"
    )
}

#[test]
fn test_each_check_starts_its_own_command_of_the_program_inside() {
    // each check builds its configuration with its command; the bytes are those it wrote before
    let raw = r"C:\work & co";
    let work = std::path::Path::new(raw);
    let w = raw.replace('&', "&amp;");
    let install = |command: &str| configuration(&w, "Disable", 4096, "", command);
    let networking = |command: &str| configuration(&w, "Enable", 6144, "", command);
    let browser = r"<MappedFolder><HostFolder>C:\out\Release</HostFolder><SandboxFolder>C:\ThoronTest\browser</SandboxFolder><ReadOnly>true</ReadOnly></MappedFolder>";
    let cases = [
        (
            thoron_qa::sandbox_install_check::install_wsb(work),
            install("install-logon"),
        ),
        (crate::sandbox_first_run_check::wsb(work), install("first-run-logon")),
        (crate::sandbox_guides_check::wsb(work), install("guides-logon")),
        (
            crate::sandbox_import_guide_check::wsb(work),
            install("import-guide-logon"),
        ),
        (
            crate::sandbox_portable_drive_check::wsb(work),
            install("portable-drive-logon"),
        ),
        (
            crate::sandbox_portable_passphrase_check::wsb(work),
            install("portable-passphrase-logon"),
        ),
        (
            crate::sandbox_portable_traces::wsb(work),
            install("portable-traces-logon"),
        ),
        (
            crate::sandbox_settings_import_check::wsb(work),
            install("settings-import-logon"),
        ),
        (
            crate::sandbox_thoron_setup_check::wsb(work, ""),
            install("thoron-setup-logon"),
        ),
        (
            crate::sandbox_browser_update_check::wsb(work, "direct"),
            install("browser-update-logon direct"),
        ),
        (
            crate::sandbox_browser_update_check::wsb(work, "ntlm"),
            install("browser-update-logon ntlm"),
        ),
        (
            crate::sandbox_import_extensions_check::wsb(work),
            configuration(&w, "Enable", 4096, "", "import-extensions-logon"),
        ),
        (
            crate::sandbox_native_messaging_check::wsb(std::path::Path::new(r"C:\out\Release"), work),
            configuration(&w, "Disable", 4096, browser, "native-messaging-logon"),
        ),
        (
            crate::sandbox_policy_netlog::wsb(work),
            configuration(&w, "Default", 4096, "", "policy-netlog-logon"),
        ),
        (
            crate::sandbox_import_chrome_firefox_check::wsb(work),
            networking("import-chrome-firefox-logon"),
        ),
        (
            crate::sandbox_import_tabs_check::wsb(work),
            networking("import-tabs-logon"),
        ),
        (
            crate::sandbox_smartscreen_check::wsb(work),
            networking("smartscreen-logon"),
        ),
        (
            crate::sandbox_vivaldi_opera_check::wsb(work),
            networking("vivaldi-opera-logon"),
        ),
        (
            crate::sandbox_chrome_passwords_check::wsb(work),
            networking("guide-logon"),
        ),
    ];
    for (written, expected) in cases {
        assert_eq!(written, expected);
        assert!(!written.contains("powershell") && !written.contains("run.ps1"));
    }
    assert_eq!(
        logon::inside_path(&["out", "inside.txt"]),
        r"C:\ThoronTest\out\inside.txt"
    );
}

#[test]
fn test_only_the_sandbox_account_goes_on() {
    let who = |user: &str| FakeSystem {
        user: user.into(),
        ..FakeSystem::sandbox()
    };
    // PowerShell's -ne compares without case
    for user in ["WDAGUtilityAccount", "wdagutilityaccount"] {
        let mut out = Vec::new();
        assert_eq!(logon::outside_sandbox(&who(user), &mut out), None);
        assert!(out.is_empty());
    }
    for user in ["someone", ""] {
        let mut out = Vec::new();
        let system = who(user);
        assert_eq!(logon::outside_sandbox(&system, &mut out), Some(2));
        assert_eq!(out, b"only inside Windows Sandbox\n");
        assert!(system.done.borrow().is_empty());
    }
}

#[test]
fn test_a_program_run_keeps_all_it_writes_in_its_log() {
    let temp = Temp::new("logon-log");
    let log = temp.path().join("inside.txt");
    fs::write(&log, "an older run\n").unwrap();
    let log_text = log.to_string_lossy().into_owned();
    let (program, args): (&str, &[&str]) = if cfg!(windows) {
        ("cmd.exe", &["/d", "/c", "echo out& 1>&2 echo err& exit 3"])
    } else {
        ("sh", &["-c", "echo out; echo err 1>&2; exit 3"])
    };
    assert_eq!(logon::Real::default().run_logged(program, args, &log_text).unwrap(), 3);
    let text = fs::read_to_string(&log).unwrap().replace("\r\n", "\n");
    // *> replaced the file; stdout and stderr in the order they came
    assert_eq!(text, "out\nerr\n");

    // a program that cannot start: the error is in the log, as PowerShell wrote it there and went on
    let missing = temp.path().join("missing.exe").to_string_lossy().into_owned();
    assert!(logon::Real::default().run_logged(&missing, &[], &log_text).is_err());
    let text = fs::read_to_string(&log).unwrap();
    assert!(text.starts_with(&format!("{missing} : ")), "{text}");
}

#[test]
fn test_numbers_convert_as_powershell_5_converts_them() {
    // each as [int]'<text>' came out in Windows PowerShell 5.1
    for (text, value) in [
        ("", 0),
        ("240", 240),
        ("30\r\n", 30),
        (" 7 ", 7),
        ("+5", 5),
        ("-5", -5),
        ("2.5", 2),
        ("3.5", 4),
        (".5", 0),
        ("-0.5", 0),
        ("1e3", 1000),
        ("1.5e9", 1_500_000_000),
        ("1,000", 1000),
        ("0x10", 16),
        ("0x7FFFFFFF", i32::MAX),
        ("0xFFFFFFFF", -1),
    ] {
        assert_eq!(logon::to_int(text), Ok(value), "{text:?}");
    }
    let error = |text: &str, why: &str| {
        Err(format!(
            "Cannot convert value \"{text}\" to type \"System.Int32\". Error: \"{why}\""
        ))
    };
    assert_eq!(
        logon::to_int("x"),
        error("x", "Input string was not in a correct format.")
    );
    assert_eq!(
        logon::to_int("  "),
        error("  ", "Index was outside the bounds of the array.")
    );
    assert_eq!(
        logon::to_int("2147483648"),
        error("2147483648", "Value was either too large or too small for an Int32.")
    );
    assert_eq!(
        logon::to_int("NaN"),
        error("NaN", "Input string was not in a correct format.")
    );
}

#[test]
fn test_names_sort_as_get_member_sorts_them() {
    // the order Get-Member gave these registry value names in Windows PowerShell 5.1
    let mut names = [
        "zeta",
        "Alpha",
        "beta_2",
        "Beta1",
        "MetricsReportingEnabled",
        "_under",
        "a-b",
        "A_c",
    ];
    names.sort_by(|a, b| logon::ordinal_ignore_case(a, b));
    assert_eq!(
        names,
        [
            "a-b",
            "Alpha",
            "A_c",
            "Beta1",
            "beta_2",
            "MetricsReportingEnabled",
            "zeta",
            "_under"
        ]
    );
    assert_eq!(logon::ordinal_ignore_case("abc", "ABC"), Ordering::Equal);
}

#[test]
fn test_paths_lines_and_added_lines() {
    assert_eq!(logon::join(r"C:\a\", r"\b"), r"C:\a\b");
    assert_eq!(logon::join(r"C:\a", "b"), r"C:\a\b");
    let system = FakeSystem::sandbox();
    system.put(r"C:\in\a.txt", b"\xef\xbb\xbfone\r\ntwo\nthree\rfour\n");
    assert_eq!(
        logon::read_lines(&system, r"C:\in\a.txt").unwrap(),
        ["one", "two", "three", "four"]
    );
    assert_eq!(logon::read_text(&system, r"C:\in\none.txt"), None);

    // Add-Content -Encoding utf8: a BOM only when it makes the file
    let temp = Temp::new("logon-add-line");
    let file = temp.path().join("trace.txt").to_string_lossy().into_owned();
    logon::add_line(&file, "12:00:00 install").unwrap();
    logon::add_line(&file, "12:00:01 done").unwrap();
    assert_eq!(
        fs::read(&file).unwrap(),
        b"\xef\xbb\xbf12:00:00 install\r\n12:00:01 done\r\n"
    );
}

#[test]
fn test_a_folder_lists_folders_first_then_files_by_capitals() {
    let temp = Temp::new("logon-list");
    for file in ["b.exe", "A.exe", "c.txt"] {
        fs::write(temp.path().join(file), b"").unwrap();
    }
    fs::create_dir(temp.path().join("tools")).unwrap();
    let folder = temp.path().to_string_lossy().into_owned();
    let listed = logon::Real::default().list(&folder).unwrap();
    let names: Vec<(&str, bool, bool)> = listed.iter().map(|i| (i.name.as_str(), i.folder, i.hidden)).collect();
    assert_eq!(
        names,
        [
            ("tools", true, false),
            ("A.exe", false, false),
            ("b.exe", false, false),
            ("c.txt", false, false)
        ]
    );
    // a hidden item is marked so (Get-ChildItem leaves it out without -Force); a system one is not
    if cfg!(windows) {
        let hidden = temp.path().join("c.txt");
        let status = std::process::Command::new("attrib.exe")
            .arg("+h")
            .arg(&hidden)
            .status()
            .unwrap();
        assert!(status.success());
        let listed = logon::Real::default().list(&folder).unwrap();
        assert!(listed.iter().any(|i| i.name == "c.txt" && i.hidden));
        let _ = std::process::Command::new("attrib.exe").arg("-h").arg(&hidden).status();
    }
}

#[test]
fn test_lines_sorts_and_files_as_powershell_wrote_them() {
    assert_eq!(logon::lines_of("a\r\n\r\nb\r\n"), ["a", "", "b"]);
    assert_eq!(logon::lines_of(""), Vec::<String>::new());
    let system = FakeSystem::sandbox();
    logon::set_lines(&system, r"C:\out\a.txt", &["a".into(), "".into(), "b".into()]);
    assert_eq!(system.files.borrow()[r"C:\out\a.txt"], b"\xef\xbb\xbfa\r\n\r\nb\r\n");
    // an empty pipeline writes no file
    logon::set_lines(&system, r"C:\out\none.txt", &[]);
    assert!(system.text(r"C:\out\none.txt").is_none());
    // Sort-Object's culture order: a hyphen weighs less than a letter, case is ignored
    let mut names: Vec<String> = ["b", "B2", "_x", "a-c", "ab", "A", "z", "1"].map(String::from).to_vec();
    logon::culture_sort(&mut names);
    if cfg!(windows) {
        assert_eq!(names, ["_x", "1", "A", "ab", "a-c", "b", "B2", "z"]);
    }
    assert_eq!(logon::console_text(b"plain ASCII\r\n"), "plain ASCII\r\n");
}

#[test]
fn test_a_process_is_named_as_dotnet_names_it() {
    assert_eq!(logon::process_name(r"C:\Thoron\Thoron.Exe"), "Thoron");
    assert_eq!(logon::process_name("thoron.EXE"), "thoron");
    assert_eq!(logon::process_name("setup.exe.bak"), "setup.exe.bak");
    assert_eq!(logon::process_name("System"), "System");
}

#[test]
fn test_a_short_path_is_given_long_as_fullname_gives_it() {
    let system = logon::Real::default();
    let temp = Temp::new("logon-long-path");
    let long = temp.path().join("A folder with a long name");
    fs::create_dir(&long).unwrap();
    let long = long.to_string_lossy().into_owned();
    assert_eq!(system.long_path(&long), long);
    let gone = format!("{long}-gone");
    assert_eq!(system.long_path(&gone), gone);
    #[cfg(windows)]
    {
        use windows::core::HSTRING;
        use windows::Win32::Storage::FileSystem::GetShortPathNameW;
        let mut buffer = vec![0u16; 1024];
        // SAFETY: the path is a valid wide string and the buffer is passed with its length.
        let written = unsafe { GetShortPathNameW(&HSTRING::from(long.as_str()), Some(&mut buffer)) } as usize;
        let short = String::from_utf16_lossy(&buffer[..written.min(buffer.len())]);
        // a volume without short names gives the path as it is
        if short.contains('~') {
            assert_eq!(system.long_path(&short), long);
        }
    }
}

#[test]
fn test_archive_names_are_renamed_and_resolved_as_the_module_did() {
    assert_eq!(logon::rename_reserved("CON/x.txt"), (true, r"_CON\x.txt".to_string()));
    assert_eq!(logon::rename_reserved("aux. /z.txt"), (true, r"_aux\z.txt".to_string()));
    assert_eq!(
        logon::rename_reserved("a/lpt\u{b9}/b"),
        (true, "a\\_lpt\u{b9}\\b".to_string())
    );
    assert_eq!(
        logon::rename_reserved("console/nul.txt"),
        (false, "console/nul.txt".to_string())
    );
    assert_eq!(logon::resolve_dots(r"C:\f\x/../y.txt"), r"C:\f\y.txt");
    assert_eq!(logon::resolve_dots(r"C:\f\Dir/"), "C:\\f\\Dir\\");
    assert_eq!(logon::resolve_dots(r"C:\f\..\..\..\x"), r"C:\x");
    assert_eq!(logon::resolve_dots(r"C:\f\\a\.\b"), r"C:\f\a\b");
    assert_eq!(logon::resolve_dots(r"C:\f\.."), "C:\\");
}

/// The names under `root`, each as a path from it, in order.
#[cfg(windows)]
fn tree(root: &Path) -> Vec<String> {
    let mut found = Vec::new();
    let mut folders = vec![root.to_path_buf()];
    while let Some(folder) = folders.pop() {
        for entry in fs::read_dir(&folder).unwrap() {
            let path = entry.unwrap().path();
            let name = path.strip_prefix(root).unwrap().to_string_lossy().into_owned();
            if path.is_dir() {
                folders.push(path);
            }
            found.push(name);
        }
    }
    found.sort();
    found
}

/// Expand-Archive as the module Windows has did it, each case measured with Windows PowerShell 5.1. Windows'
/// paths, so only on Windows (the Sandbox runs Windows).
#[cfg(windows)]
#[test]
fn test_an_archive_unpacks_as_expand_archive_unpacked_it() {
    use thoron_common::zip::{Writer, ZipInfo};
    let temp = Temp::new("logon-archive");
    let make = |name: &str, entries: &[&str]| -> String {
        let zip = temp.path().join(name);
        let mut writer = Writer::create(&zip, false).unwrap();
        for entry in entries {
            let data: &[u8] = if entry.ends_with('/') { b"" } else { b"data" };
            writer
                .writestr(ZipInfo::new(entry, [2026, 1, 2, 3, 4, 6]).unwrap(), data)
                .unwrap();
        }
        writer.close().unwrap();
        zip.to_string_lossy().into_owned()
    };
    let folder = |name: &str| -> (std::path::PathBuf, String) {
        let path = temp.path().join(name);
        fs::create_dir(&path).unwrap();
        let text = path.to_string_lossy().into_owned();
        (path, text)
    };

    // names: `..` resolved, a leading slash joined, reserved names renamed; a colon or a way out left out
    let names = make(
        "names.zip",
        &[
            "Thoron/",
            "Thoron/a.txt",
            "Thoron/deep/b.txt",
            "x/../y.txt",
            "/lead.txt",
            "CON/x.txt",
            "aux. /z.txt",
            "Dir/",
            "a/./b.txt",
            "q:r.txt",
            "k/../../out.txt",
            "../outside.txt",
        ],
    );
    let (out, out_text) = folder("out-names");
    logon::expand_archive(&names, &out_text).unwrap();
    assert_eq!(
        tree(&out),
        [
            "Dir",
            "Thoron",
            r"Thoron\a.txt",
            r"Thoron\deep",
            r"Thoron\deep\b.txt",
            "_CON",
            r"_CON\x.txt",
            "_aux",
            r"_aux\z.txt",
            "a",
            r"a\b.txt",
            "lead.txt",
            "y.txt"
        ]
    );
    assert_eq!(fs::read(out.join("Thoron").join("a.txt")).unwrap(), b"data");
    assert!(!temp.path().join("outside.txt").exists() && !temp.path().join("out.txt").exists());
    // a file there already is left as it is (an error written, the rest goes on)
    fs::write(out.join("Thoron").join("a.txt"), b"mine").unwrap();
    logon::expand_archive(&names, &out_text).unwrap();
    assert_eq!(fs::read(out.join("Thoron").join("a.txt")).unwrap(), b"mine");

    // a file that cannot be written throws, and what was made is removed again: not the folder it did not note
    let bad = make(
        "bad.zip",
        &["first.txt", "deep/sub/second.txt", "deep/sub", "after.txt"],
    );
    let (out, out_text) = folder("out-bad");
    assert_eq!(
        logon::expand_archive(&bad, &out_text).unwrap_err(),
        format!("Exception calling \"ExtractToFile\" with \"3\" argument(s): \"Access to the path '{out_text}\\deep\\sub' is denied.\"")
    );
    assert_eq!(tree(&out), ["deep"]);

    // a name a path may not hold
    let star = make("star.zip", &["one.txt", "bad*name.txt", "two.txt"]);
    let (out, out_text) = folder("out-star");
    assert_eq!(
        logon::expand_archive(&star, &out_text).unwrap_err(),
        "Exception calling \".ctor\" with \"1\" argument(s): \"Illegal characters in path.\""
    );
    assert!(tree(&out).is_empty());

    // an archive with nothing in it
    let empty = make("empty.zip", &[]);
    let (out, out_text) = folder("out-empty");
    logon::expand_archive(&empty, &out_text).unwrap();
    assert!(tree(&out).is_empty());

    // what is not an archive, or not there
    let (_, out_text) = folder("out-text");
    for (bytes, said) in [
        (b"not a zip\r\n".to_vec(), "Central Directory corrupt."),
        (vec![b'x'; 100], "End of Central Directory record could not be found."),
    ] {
        let text = temp.path().join("text.zip");
        fs::write(&text, bytes).unwrap();
        assert_eq!(
            logon::expand_archive(&text.to_string_lossy(), &out_text).unwrap_err(),
            format!("Exception calling \".ctor\" with \"3\" argument(s): \"{said}\"")
        );
    }
    let none = temp.path().join("none.zip").to_string_lossy().into_owned();
    assert_eq!(
        logon::expand_archive(&none, &out_text).unwrap_err(),
        format!("The path '{none}' either does not exist or is not a valid file system path.")
    );
}

#[test]
fn test_a_started_program_is_waited_for_and_ended_as_stop_process_ends_it() {
    let system = logon::Real::default();
    let shell = |script: &str| -> (String, Vec<String>) {
        if cfg!(windows) {
            ("cmd.exe".into(), ["/d", "/c", script].map(String::from).to_vec())
        } else {
            ("sh".into(), ["-c", script].map(String::from).to_vec())
        }
    };
    let quick = Start {
        no_new_window: true,
        ..Start::default()
    };
    let (program, args) = shell("exit 3");
    let p = system.start(&program, &args, &quick).unwrap();
    assert!(system.wait(p, None));
    assert_eq!(system.exit_code(p), Some(3));

    let (program, args) = shell(if cfg!(windows) {
        "ping -n 30 127.0.0.1 >nul"
    } else {
        "sleep 30"
    });
    let p = system.start(&program, &args, &quick).unwrap();
    assert!(!system.wait(p, Some(100)));
    // a program still running has no exit code yet ($null)
    assert_eq!(system.exit_code(p), None);
    system.kill(p);
    // kill waits 5 s at most, and a busy PC can need longer
    assert!(system.wait(p, Some(10_000)));
    let killed = if cfg!(windows) { Some(-1) } else { None };
    assert_eq!(system.exit_code(p).filter(|_| cfg!(windows)), killed);

    // a program that is not there: Start-Process threw, with Windows' own words
    let missing = Temp::new("logon-start")
        .path()
        .join("none.exe")
        .to_string_lossy()
        .into_owned();
    let error = system.start(&missing, &[], &quick).unwrap_err();
    let message = logon::start_failed(&error);
    assert!(
        message.starts_with("This command cannot be run due to the error: "),
        "{message}"
    );
    assert!(message.ends_with('.') && !message.contains("os error"), "{message}");

    // one in a folder that is not there: the shell said "file not found" for it too (measured)
    let temp = Temp::new("logon-start-folder");
    let in_folder = temp.path().join("none.exe").to_string_lossy().into_owned();
    let no_folder = temp.path().join("none").join("x.exe").to_string_lossy().into_owned();
    let file = logon::start_failed(&system.start(&in_folder, &[], &quick).unwrap_err());
    let folder = logon::start_failed(&system.start(&no_folder, &[], &quick).unwrap_err());
    assert_eq!(folder, file);
}

/// The messages the scripts' Cdp sent, as Windows PowerShell 5.1 wrote them (`@{ id = 1; method; params } |
/// ConvertTo-Json -Compress`, UTF-8): a Hashtable's key order, JavaScriptSerializer's escapes.
#[test]
fn test_a_devtools_message_is_written_as_the_scripts_wrote_it() {
    use thoron_common::pyjson::json;
    let expression = EXPRESSION;
    let cases = [
        (
            "Runtime.evaluate",
            json!({"expression": expression, "returnByValue": true}),
            MESSAGES[0],
        ),
        (
            "Runtime.evaluate",
            json!({"expression": expression, "returnByValue": true, "awaitPromise": true}),
            MESSAGES[1],
        ),
        (
            "Page.navigate",
            json!({"url": "chrome://settings/importData"}),
            MESSAGES[2],
        ),
        ("Browser.close", json!({}), MESSAGES[3]),
        ("Network.getAllCookies", json!({}), MESSAGES[4]),
        (
            "Network.setCookie",
            json!({"name": "thoron_import", "value": "came-along", "domain": "example.org", "path": "/",
                   "secure": true, "httpOnly": true, "expires": 1767225600}),
            MESSAGES[5],
        ),
    ];
    for (method, params, want) in cases {
        assert_eq!(logon::cdp_message(method, &params), want, "{method}");
    }
}

const EXPRESSION: &str = "a'<b>&c\u{2028}\u{e9}\u{85}\"\\\n\u{1f}\u{1f600}\u{7f}";

const MESSAGES: [&str; 6] = [
    "{\"method\":\"Runtime.evaluate\",\"params\":{\"expression\":\"a\\u0027\\u003cb\\u003e\\u0026c\\u2028\u{e9}\\u0085\\\"\\\\\\n\\u001f\u{1f600}\u{7f}\",\"returnByValue\":true},\"id\":1}",
    "{\"method\":\"Runtime.evaluate\",\"params\":{\"returnByValue\":true,\"awaitPromise\":true,\"expression\":\"a\\u0027\\u003cb\\u003e\\u0026c\\u2028\u{e9}\\u0085\\\"\\\\\\n\\u001f\u{1f600}\u{7f}\"},\"id\":1}",
    "{\"method\":\"Page.navigate\",\"params\":{\"url\":\"chrome://settings/importData\"},\"id\":1}",
    "{\"method\":\"Browser.close\",\"params\":{},\"id\":1}",
    "{\"method\":\"Network.getAllCookies\",\"params\":{},\"id\":1}",
    "{\"method\":\"Network.setCookie\",\"params\":{\"value\":\"came-along\",\"name\":\"thoron_import\",\"domain\":\"example.org\",\"path\":\"/\",\"secure\":true,\"httpOnly\":true,\"expires\":1767225600},\"id\":1}",
];
