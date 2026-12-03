// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The program itself, as a person runs it: its arguments, its input closed half way, `--wipe`.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

const CSV: &str = "name,url,username,password\r\nsite.example,https://site.example/,a@example.com,made-up-1\r\n";
const PROGRAM: &str = env!("CARGO_BIN_EXE_thoron-chrome-passwords");

/// A folder that stands for the person's home folder, removed afterwards.
struct Home(PathBuf);

impl Home {
    fn new(name: &str) -> Self {
        let root = std::env::temp_dir().join(format!("thoron-cp-cli-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("Downloads")).unwrap();
        Home(root)
    }

    fn csv(&self, name: &str) -> PathBuf {
        let path = self.0.join("Downloads").join(name);
        fs::write(&path, CSV).unwrap();
        path
    }

    fn command(&self) -> Command {
        let mut command = Command::new(PROGRAM);
        command.env(if cfg!(windows) { "USERPROFILE" } else { "HOME" }, &self.0);
        command
    }
}

impl Drop for Home {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// A program that starts and ends at once, harmless, standing in for the two browsers.
fn harmless() -> PathBuf {
    if cfg!(windows) {
        let root = std::env::var_os("SystemRoot")
            .map(PathBuf::from)
            .unwrap_or_else(|| "C:\\Windows".into());
        root.join("System32").join("whoami.exe")
    } else {
        PathBuf::from("/bin/true")
    }
}

#[test]
fn input_that_ends_half_way_still_wipes_the_file() {
    let home = Home::new("eof");
    let file = home.csv("Chrome Passwords.csv");
    let copy = home.csv("Chrome Passwords (1).csv");
    let mut child = home
        .command()
        .args([
            "--chrome".as_ref(),
            harmless().as_os_str(),
            "--thoron".as_ref(),
            harmless().as_os_str(),
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    // the file's path, then the input ends: the guide stops at its second question
    writeln!(child.stdin.take().unwrap(), "{}", file.display()).unwrap();
    let out = child.wait_with_output().unwrap();
    let said = String::from_utf8_lossy(&out.stdout);
    assert_eq!(out.status.code(), Some(1), "{said}");
    assert!(said.contains("2. The file holds 1 saved password(s)."), "{said}");
    assert!(said.contains("overwritten and deleted (2 file(s))"), "{said}");
    assert!(said.contains("Stopped."), "{said}");
    assert!(!file.exists() && !copy.exists());
    assert!(!said.contains("made-up-1") && !said.contains("a@example.com"));
}

#[test]
fn wipe_from_the_command_line() {
    let home = Home::new("wipe");
    let file = home.csv("p.csv");
    let out = home
        .command()
        .args(["--wipe".as_ref(), file.as_os_str()])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0));
    assert!(String::from_utf8_lossy(&out.stdout).contains("overwritten and deleted"));
    assert!(!file.exists());
    // a file that is not there is said to be not there, not wiped
    let out = home
        .command()
        .args(["--wipe".as_ref(), file.as_os_str()])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&out.stdout).contains("there is no such file"));
}

/// argparse's usage line for a terminal 80 wide.
const USAGE: &str = "usage: thoron-chrome-passwords [-h] [--chrome CHROME] [--thoron THORON]
                               [--wipe WIPE]
";

#[test]
fn wrong_arguments_are_refused_with_the_usage() {
    // the Python tool's argparse: its usage and words on stderr, exit status 2
    for (args, error) in [
        (&["--chrome"][..], "argument --chrome: expected one argument"),
        (&["--thoron", "x"], "--chrome and --thoron, or --wipe"),
        (&["--bogus"], "unrecognized arguments: --bogus"),
    ] {
        let out = Command::new(PROGRAM).args(args).env("COLUMNS", "80").output().unwrap();
        assert_eq!(out.status.code(), Some(2));
        assert_eq!(String::from_utf8_lossy(&out.stdout), "");
        assert_eq!(
            String::from_utf8_lossy(&out.stderr),
            format!("{USAGE}thoron-chrome-passwords: error: {error}\n")
        );
    }
    let out = Command::new(PROGRAM)
        .arg("--help")
        .env("COLUMNS", "80")
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0));
    let help = String::from_utf8_lossy(&out.stdout);
    assert!(
        help.starts_with(&format!(
            "{USAGE}\nGuided import of Chrome's saved passwords into Thoron (ROADMAP P3.17).\n"
        )),
        "{help}"
    );
    assert!(
        help.ends_with(
            "    thoron-chrome-passwords --wipe <file.csv>       only step 4\n\noptions:\n  -h, --help       show \
             this help message and exit\n  --chrome CHROME  Chrome's program, chrome.exe\n  --thoron THORON  \
             Thoron's program, thoron.exe\n  --wipe WIPE      only overwrite and delete this password file\n"
        ),
        "{help}"
    );
    assert!(Path::new(PROGRAM).is_file());
}
