// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The process list as Win32_Process gives it: the values read as the tools read them, the comparison of paths,
//! and (on Windows) this test's own process in the real list.

use super::*;

#[test]
fn test_the_query_selects_what_the_tools_read() {
    assert_eq!(
        query(),
        "SELECT ProcessId,ParentProcessId,Name,CommandLine,ExecutablePath,WorkingSetSize,PrivatePageCount,\
         KernelModeTime,UserModeTime FROM Win32_Process"
    );
}

#[test]
fn test_values_as_the_tools_read_them() {
    // a uint64 comes from WMI as its digits, a uint32 as a number; nothing is 0 or None
    let fields = [
        Field::Number(4),
        Field::Number(0),
        Field::Text("System".into()),
        Field::Null,
        Field::Null,
        Field::Text("8192".into()),
        Field::Text("18446744073709551615".into()),
        Field::Text("not a number".into()),
    ];
    assert_eq!(
        process_of(&fields),
        Process {
            process_id: 4,
            parent_process_id: 0,
            name: Some("System".into()),
            command_line: None,
            executable_path: None,
            working_set_size: 8192,
            private_page_count: u64::MAX,
            kernel_mode_time: 0,
            user_mode_time: 0,
        }
    );
    assert_eq!(process_of(&[]), Process::default());
    // an empty text is a text, as PowerShell's "" was
    assert_eq!(Field::Text(String::new()).text(), Some(String::new()));
    assert_eq!(Field::Number(5).text(), None);
}

#[test]
fn test_paths_compared_as_ordinal_ignore_case() {
    let path = r"C:\Apps\Thoron\Application\thoron.exe";
    assert!(starts_with_ignore_case(path, r"c:\APPS\thoron\"));
    assert!(!starts_with_ignore_case(
        path,
        r"C:\Apps\Thoron\Application\thoron.exe2"
    ));
    assert!(!starts_with_ignore_case(r"C:\ThoronX\a.exe", r"C:\Thoron\"));
    assert!(starts_with_ignore_case("anything", ""));
    assert!(starts_with_ignore_case("", ""));
    assert!(!starts_with_ignore_case("", "a"));
    // letters beyond ASCII, one unit each way; not "ss" for the sharp s, whose upper case is two letters
    assert!(starts_with_ignore_case(
        "\u{c9}T\u{c9}\\\u{3a3}x",
        "\u{e9}t\u{e9}\\\u{3c3}"
    ));
    assert!(!starts_with_ignore_case("STRASSE", "stra\u{df}e"));
    // a pair of surrogates compares unit by unit
    assert!(starts_with_ignore_case("\u{1F600}x", "\u{1F600}"));
}

#[cfg(windows)]
#[test]
fn test_this_process_is_in_the_real_list() {
    let me = std::process::id();
    let found = list(Some(Duration::from_secs(120))).unwrap();
    assert!(found.len() > 1);
    let mine = found.iter().find(|p| p.process_id == me).expect("this process");
    let exe = std::env::current_exe().unwrap();
    let exe = exe.to_string_lossy();
    assert!(starts_with_ignore_case(mine.executable_path.as_deref().unwrap(), &exe));
    let name = exe.rsplit('\\').next().unwrap();
    assert!(mine.name.as_deref().unwrap().eq_ignore_ascii_case(name));
    assert!(mine
        .command_line
        .as_deref()
        .unwrap()
        .contains(name.trim_end_matches(".exe")));
    assert!(mine.working_set_size > 0 && mine.private_page_count > 0);
    // its parent (the test runner) is there too, unless it ended meanwhile; the System process always is
    assert_ne!(mine.parent_process_id, 0);
    assert!(found.iter().any(|p| p.process_id == 4 && p.parent_process_id == 0));
    // twice in a row, from another thread's apartment: the same answer, the processor time only grows
    let again = list(None).unwrap();
    let later = again.iter().find(|p| p.process_id == me).unwrap();
    assert!(later.kernel_mode_time + later.user_mode_time >= mine.kernel_mode_time + mine.user_mode_time);
}

#[cfg(windows)]
#[test]
fn test_a_time_limit_that_passes_says_so() {
    // nothing answers within no time at all
    let limit = Duration::from_nanos(1);
    match list(Some(limit)) {
        Err(Error::TimedOut(said)) => {
            assert_eq!(said, limit);
            assert_eq!(
                Error::TimedOut(Duration::from_secs(60)).to_string(),
                "WMI's Win32_Process did not answer within 60 seconds"
            );
        }
        other => panic!("{other:?}"),
    }
}

#[cfg(not(windows))]
#[test]
fn test_elsewhere_there_is_no_list() {
    assert_eq!(list(None), Err(Error::NotWindows));
}
