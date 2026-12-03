// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The tests of the guide run inside the Sandbox (tools/qa/sandbox_chrome_passwords/guide_run.py, now the
//! `guide-run` command of thoron-qa-sandbox-inside): what can be checked without Windows Sandbox, Chrome or Thoron.

use crate::guide_run::*;

#[test]
fn test_guide_run_refuses_another_account() {
    let mut err = Vec::new();
    assert_eq!(main_with("someone", &mut err), 1);
    assert_eq!(String::from_utf8(err).unwrap(), "only inside Windows Sandbox\n");
    assert_eq!(refusal(""), Some("only inside Windows Sandbox"));
    assert_eq!(refusal("wdagutilityaccount"), None);
}

#[test]
fn test_the_command_is_guide_run() {
    let names: Vec<&str> = INSIDE.iter().map(|(name, _)| *name).collect();
    assert_eq!(names, ["guide-run"]);
}

#[test]
fn test_the_processes_of_a_program_are_read_from_tasklist() {
    let listing = "\"thoron.exe\",\"4242\",\"Console\",\"1\",\"120,000 K\"\r\n\
                   \"thoron.exe\",\"77\",\"Console\",\"1\",\"9,000 K\"\r\n\
                   INFO: No tasks are running which match the specified criteria.\r\n";
    let pids = pids_in(listing).unwrap();
    assert_eq!(pids.len(), 2);
    assert!(pids.contains(&4242) && pids.contains(&77));
    assert!(
        pids_in("INFO: No tasks are running which match the specified criteria.\r\n")
            .unwrap()
            .is_empty()
    );
    assert!(pids_in("\"a\",\"x\",\"y\"").is_err());
}

#[test]
fn test_the_end_of_a_text_is_its_last_characters() {
    assert_eq!(tail("abcdef", 3), "def");
    assert_eq!(tail("ab", 3), "ab");
    assert_eq!(tail("\u{e9}\u{e9}x", 2), "\u{e9}x");
}

#[cfg(windows)]
#[test]
fn test_the_input_sendinput_gets_has_windows_size() {
    let want = if cfg!(target_pointer_width = "64") { 40 } else { 28 };
    assert_eq!(input_size(), want);
}

#[cfg(windows)]
#[test]
fn test_the_tool_that_does_not_end_is_named_as_python_named_it() {
    // tool.wait(120) of the Python: TimeoutExpired names the list the program was started with
    use std::process::{Command, Stdio};
    let args: Vec<String> = ["cmd.exe", "/c", "pause"].iter().map(|a| a.to_string()).collect();
    let mut child = Command::new(&args[0])
        .args(&args[1..])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .spawn()
        .unwrap();
    let e = wait_child(&mut child, &args, 0.2).unwrap_err();
    let _ = child.kill();
    let _ = child.wait();
    assert_eq!(e.kind(), "subprocess.TimeoutExpired");
    assert_eq!(
        e.to_string(),
        "Command '['cmd.exe', '/c', 'pause']' timed out after 0.2 seconds"
    );
}
