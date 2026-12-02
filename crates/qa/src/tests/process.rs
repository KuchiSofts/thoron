// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! Programs run to their end with a time limit, and a started one waited for.

use std::process::Command;

use crate::error::Error;
use crate::process::*;

fn exits_with(code: i32) -> Command {
    if cfg!(windows) {
        let mut c = Command::new("cmd");
        c.args(["/C", &format!("echo out& echo err 1>&2& exit {code}")]);
        c
    } else {
        let mut c = Command::new("sh");
        c.args(["-c", &format!("echo out; echo err 1>&2; exit {code}")]);
        c
    }
}

fn waits() -> Command {
    if cfg!(windows) {
        let mut c = Command::new("ping");
        c.args(["-n", "30", "127.0.0.1"]);
        c
    } else {
        let mut c = Command::new("sleep");
        c.arg("30");
        c
    }
}

#[test]
fn test_run_keeps_the_exit_code_and_both_outputs() {
    let out = run(&mut exits_with(3), Some(30.0)).unwrap();
    assert_eq!(out.code, 3);
    assert!(out.text().starts_with("out"));
    assert!(String::from_utf8_lossy(&out.stderr).starts_with("err"));
}

#[test]
fn test_a_program_still_running_at_its_time_limit_is_ended() {
    let started = std::time::Instant::now();
    match run(&mut waits(), Some(0.5)) {
        Err(Error::Expired(text)) => assert!(text.contains("timed out after 0.5 seconds"), "{text}"),
        other => panic!("{:?}", other.map(|o| o.code)),
    }
    assert!(started.elapsed().as_secs() < 20);
}

#[test]
fn test_wait_timeout_says_when_it_still_runs() {
    let mut proc = Process::spawn(waits().stdout(std::process::Stdio::null())).unwrap();
    assert!(matches!(proc.wait_timeout(0.2), Err(Error::Expired(_))));
    assert_eq!(proc.poll(), None);
    proc.kill();
    assert!(proc.wait_timeout(20.0).is_ok());
    assert!(proc.poll().is_some());
}

#[test]
fn test_a_stand_in_has_ended_already() {
    let mut proc = Process::fake(4242);
    assert_eq!(proc.pid(), 4242);
    assert_eq!(proc.wait_timeout(0.0).unwrap(), 0);
}
