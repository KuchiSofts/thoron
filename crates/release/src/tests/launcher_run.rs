// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The portable package's launcher, Thoron.exe, started for real, as a double click or a prompt starts it, from
//! folders with every kind of name (ROADMAP P2.8, P3.12). It runs when THORON_TEST_LAUNCHER names a built
//! thoron_launcher.exe (it is not in the repository): a small stand-in program, made with the C# compiler every
//! Windows carries, then takes the browser's place and writes down the command line, the working directory and
//! the environment it was started with. Without them each test says it was skipped and passes.

use std::cell::Cell;
use std::collections::BTreeMap;
use std::ffi::OsString;
use std::fs;
use std::io::{ErrorKind, Read};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::thread::{self, sleep};
use std::time::{Duration, Instant};

use super::portable::program;
use super::support::{put, Temp};
use crate::portable as po;
use crate::zip;

const VERSION: &str = "158.0.8127.3010";
const OLDER: &str = "158.0.8127.3000";
const ARGUMENTS: &str = r#"--flag "two words" "https://example.com/?a=1&b=2%20c""#;
const PASSED: [&str; 3] = ["--flag", "two words", "https://example.com/?a=1&b=2%20c"];
// Folder names built from code points, so this file stays ASCII.
const LATIN: &str = "Caf\u{e9} \u{dc}bung";
const CYRILLIC: &str = "\u{41f}\u{440}\u{438}\u{43c}\u{435}\u{440} \u{43f}\u{430}\u{43f}\u{43a}\u{438}";
const CJK: &str = "\u{4f8b}\u{3048} \u{30c6}\u{30b9}\u{30c8} \u{d55c}\u{ae00}";
const BEYOND: &str = "x\u{20bb7}\u{1f600}y"; // outside the 16-bit range: two code units each for Windows

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const STEP: Duration = Duration::from_millis(50);

const STAND_IN: &str = r#"
using System;
using System.Collections;
using System.Collections.Generic;
using System.IO;
using System.Text;
using System.Threading;

static class StandIn
{
    static int Main()
    {
        string record = Environment.GetEnvironmentVariable("PORTABLE_TEST_RECORD");
        if (string.IsNullOrEmpty(record)) return 2;
        string hold = Environment.GetEnvironmentVariable("PORTABLE_TEST_HOLD");
        var names = new List<string>();
        foreach (DictionaryEntry e in Environment.GetEnvironmentVariables()) names.Add((string)e.Key);
        File.WriteAllText(record + ".part", Environment.CommandLine + "\n" + Environment.CurrentDirectory + "\n"
                          + string.Join("\n", names.ToArray()) + "\n", new UTF8Encoding(false));
        File.Move(record + ".part", record);
        if (!string.IsNullOrEmpty(hold))
        {
            for (int i = 0; i < 1200 && !File.Exists(hold); i++) Thread.Sleep(50);
            File.WriteAllText(record + ".ended", "");
        }
        return 0;
    }
}
"#;

#[link(name = "shell32")]
extern "system" {
    fn CommandLineToArgvW(cmd_line: *const u16, num_args: *mut i32) -> *mut *mut u16;
}

#[link(name = "kernel32")]
extern "system" {
    fn LocalFree(memory: *mut std::ffi::c_void) -> *mut std::ffi::c_void;
}

/// The C# compiler every Windows carries: it makes the stand-in program.
fn compiler() -> Option<PathBuf> {
    let root = PathBuf::from(std::env::var_os("WINDIR").unwrap_or_default()).join("Microsoft.NET");
    let mut found = Vec::new();
    for framework in fs::read_dir(&root).into_iter().flatten().flatten() {
        if !framework.file_name().to_string_lossy().starts_with("Framework") {
            continue;
        }
        for version in fs::read_dir(framework.path()).into_iter().flatten().flatten() {
            let csc = version.path().join("csc.exe");
            if version.file_name().to_string_lossy().starts_with("v4") && csc.is_file() {
                found.push(csc);
            }
        }
    }
    found.sort();
    found.pop()
}

/// A built launcher (thoron_launcher.exe), named by THORON_TEST_LAUNCHER: it is not in the repository.
fn built_launcher() -> Option<PathBuf> {
    let named = PathBuf::from(std::env::var_os("THORON_TEST_LAUNCHER")?);
    named.is_file().then_some(named)
}

/// A command line split as Windows splits it for a program (the browser uses the same call).
fn arguments(line: &str) -> Vec<String> {
    let wide: Vec<u16> = line.encode_utf16().chain([0]).collect();
    let mut count = 0i32;
    // SAFETY: `wide` ends with a NUL; Windows returns an array of `count` strings, or null.
    let parts = unsafe { CommandLineToArgvW(wide.as_ptr(), &mut count) };
    assert!(!parts.is_null(), "CommandLineToArgvW failed");
    let mut out = Vec::new();
    for i in 0..count as usize {
        // SAFETY: each of the `count` pointers of the array is a NUL-terminated wide string Windows made.
        let text = unsafe {
            let p = *parts.add(i);
            let mut len = 0;
            while *p.add(len) != 0 {
                len += 1;
            }
            String::from_utf16_lossy(std::slice::from_raw_parts(p, len))
        };
        out.push(text);
    }
    // SAFETY: the array came from CommandLineToArgvW, which is freed with LocalFree, once.
    unsafe { LocalFree(parts.cast()) };
    out
}

/// The environment as Python's `os.environ` holds it on Windows (names in capitals), without the launcher's own
/// test switches.
fn environment() -> BTreeMap<OsString, OsString> {
    std::env::vars_os()
        .map(|(k, v)| (OsString::from(k.to_string_lossy().to_uppercase()), v))
        .filter(|(k, _)| {
            let key = k.to_string_lossy();
            !key.starts_with('=') && !key.starts_with("THORON_LAUNCHER_")
        })
        .collect()
}

/// A program and its command line: `"<program>" <raw>`, as one string starts it.
fn line(program: &Path, raw: &str) -> Command {
    let mut command = Command::new(program);
    command.raw_arg(raw);
    command
}

/// A command line run by the command interpreter (`cmd.exe <raw>`).
fn shell(raw: &str) -> Command {
    let system = PathBuf::from(std::env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into()));
    line(&system.join("System32").join("cmd.exe"), raw)
}

fn wait_for(child: &mut Child, limit: Duration) -> i32 {
    let end = Instant::now() + limit;
    loop {
        if let Some(status) = child.try_wait().unwrap() {
            return status.code().unwrap_or(-1);
        }
        if Instant::now() > end {
            let _ = child.kill();
            panic!("the command did not end within {} s", limit.as_secs());
        }
        sleep(STEP);
    }
}

fn names_in(folder: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(folder)
        .unwrap()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

fn text(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

/// What the launcher said and what the stand-in program wrote down.
struct Found {
    code: i32,
    said: String,
    record: PathBuf,
    env: BTreeMap<OsString, OsString>,
    started: bool,
    argv: Vec<String>,
    cwd: String,
    names: Vec<String>,
}

/// Writes the file the stand-in program waits for, also when a test fails.
struct Release(PathBuf);

impl Drop for Release {
    fn drop(&mut self) {
        let _ = fs::write(&self.0, "");
    }
}

/// The deny entry a test put on a folder, taken off again.
struct Rights(PathBuf);

impl Drop for Rights {
    fn drop(&mut self) {
        let _ = Command::new("icacls")
            .arg(&self.0)
            .args(["/remove:d", EVERYONE])
            .creation_flags(CREATE_NO_WINDOW)
            .output();
    }
}

const EVERYONE: &str = "*S-1-1-0";

struct Run {
    tmp: Temp,
    launcher: PathBuf,
    stand_in: PathBuf,
    count: Cell<u32>,
}

impl Run {
    /// The launcher checked and the stand-in made, or None (the test is skipped) without them.
    fn new(name: &str) -> Option<Run> {
        let (Some(compiler), Some(launcher)) = (compiler(), built_launcher()) else {
            eprintln!(
                "skipped: needs Windows, its C# compiler, and THORON_TEST_LAUNCHER naming a built thoron_launcher.exe"
            );
            return None;
        };
        let mut head = Vec::new();
        fs::File::open(&launcher)
            .unwrap()
            .take(po::HEAD as u64)
            .read_to_end(&mut head)
            .unwrap();
        assert!(
            po::program_problems(Some(&head), "the launcher", true, po::MACHINE_X64).is_empty(),
            "{} is not a window program for x64",
            launcher.display()
        );
        let tmp = Temp::new(&format!("launcher-{name}"));
        let source = tmp.join("stand_in.cs");
        fs::write(&source, STAND_IN).unwrap();
        let stand_in = tmp.join("stand_in.exe");
        let made = Command::new(&compiler)
            .args(["/nologo", "/target:winexe"])
            .arg(format!("/out:{}", stand_in.display()))
            .arg(&source)
            .creation_flags(CREATE_NO_WINDOW)
            .output()
            .unwrap();
        if !made.status.success() || !stand_in.is_file() {
            let said: String = String::from_utf8_lossy(&made.stdout).trim().chars().take(200).collect();
            eprintln!("skipped: the stand-in program could not be made: {said}");
            return None;
        }
        Some(Run {
            tmp,
            launcher,
            stand_in,
            count: Cell::new(0),
        })
    }

    fn next(&self) -> u32 {
        self.count.set(self.count.get() + 1);
        self.count.get()
    }

    /// A package in the layout `thoron-release portable` makes, with the stand-in in the browser's place.
    fn package(&self, name: &str) -> PathBuf {
        self.package_with(name, Some("win-x64-avx2"), &[VERSION])
    }

    fn package_with(&self, name: &str, variant: Option<&str>, versions: &[&str]) -> PathBuf {
        let package = self.tmp.join(&format!("case{}", self.next())).join(name);
        for version in versions {
            let folder = package.join("Application").join(version);
            fs::create_dir_all(&folder).unwrap();
            fs::copy(&self.stand_in, folder.join("thoron.exe")).unwrap();
        }
        fs::write(
            package.join("Application").join("current"),
            po::current_text(versions.last().unwrap()),
        )
        .unwrap();
        fs::copy(&self.launcher, package.join("Thoron.exe")).unwrap();
        if let Some(variant) = variant {
            fs::write(package.join("variant"), po::variant_text(variant)).unwrap();
        }
        package
    }

    fn launch(&self, command: Command) -> Found {
        self.launch_with(command, None, &[], true)
    }

    /// Run a command; what the launcher said and what the stand-in program wrote down.
    fn launch_with(&self, mut command: Command, cwd: Option<&Path>, extra: &[(&str, &str)], wait: bool) -> Found {
        let n = self.next();
        let record = self.tmp.join(&format!("record{n}.txt"));
        let message = self.tmp.join(&format!("message{n}.txt")); // the launcher writes its message here, not in a window
        let mut env = environment();
        env.insert("PORTABLE_TEST_RECORD".into(), record.clone().into_os_string());
        env.insert("THORON_LAUNCHER_MESSAGE_FILE".into(), message.clone().into_os_string());
        for (k, v) in extra {
            env.insert(OsString::from(*k), OsString::from(*v));
        }
        let mut child = command
            .current_dir(cwd.unwrap_or(self.tmp.path()))
            .env_clear()
            .envs(&env)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()
            .unwrap();
        let code = wait_for(&mut child, Duration::from_secs(60));
        // patient where a start is expected: a new program is scanned
        for _ in 0..(if wait { 400 } else { 20 }) {
            if record.is_file() {
                break;
            }
            sleep(STEP);
        }
        let said = match fs::read(&message) {
            Ok(bytes) => {
                let wide: Vec<u16> = bytes
                    .chunks_exact(2)
                    .map(|c| u16::from_le_bytes([c[0], c[1]]))
                    .collect();
                String::from_utf16_lossy(&wide)
            }
            Err(_) => String::new(),
        };
        let started = record.is_file();
        let mut found = Found {
            code,
            said,
            record: record.clone(),
            env,
            started,
            argv: Vec::new(),
            cwd: String::new(),
            names: Vec::new(),
        };
        if started {
            let written = fs::read_to_string(&record).unwrap();
            let lines: Vec<&str> = written.split('\n').collect();
            found.argv = arguments(lines[0]);
            found.cwd = lines[1].to_string();
            found.names = lines[2..]
                .iter()
                .filter(|n| !n.is_empty())
                .map(|n| n.to_string())
                .collect();
            found.names.sort();
        }
        found
    }

    fn assert_started(&self, found: &Found, package: &Path, arguments: &[&str]) {
        self.assert_started_on(found, package, arguments, VERSION);
    }

    fn assert_started_on(&self, found: &Found, package: &Path, arguments: &[&str], version: &str) {
        assert!(found.started, "{}", found.said);
        assert_eq!(found.code, 0);
        assert_eq!(found.said, "");
        let mut want = vec![
            text(&package.join("Application").join(version).join("thoron.exe")),
            format!("--user-data-dir={}", text(&package.join("User Data"))),
        ];
        want.extend(arguments.iter().map(|a| a.to_string()));
        assert_eq!(found.argv, want);
    }
}

fn exe(package: &Path) -> PathBuf {
    package.join("Thoron.exe")
}

/// Waits until the stand-in that was held has ended, so that its folder can be removed after the test.
fn gone(package: &Path) {
    let program = package.join("Application").join(VERSION).join("thoron.exe");
    for _ in 0..100 {
        if fs::remove_file(&program).is_ok() {
            return;
        }
        sleep(STEP);
    }
}

#[test]
fn test_arguments_reach_the_browser_intact() {
    let Some(r) = Run::new("intact") else { return };
    let package = r.package("plain");
    r.assert_started(&r.launch(line(&exe(&package), ARGUMENTS)), &package, &PASSED);
    assert!(package.join("User Data").is_dir());
    let mut list = Command::new(exe(&package));
    list.args(PASSED);
    r.assert_started(&r.launch(list), &package, &PASSED);
    let typed = format!(r#"/d /s /c ""{}" {ARGUMENTS}""#, text(&exe(&package))); // as typed at a prompt
    r.assert_started(&r.launch(shell(&typed)), &package, &PASSED);
}

#[test]
fn test_folder_names() {
    let Some(r) = Run::new("names") else { return };
    let all = format!("R&D 100% (new)! ^ ;,= {LATIN} {CYRILLIC} {CJK} {BEYOND}");
    let names = [
        ("spaces", "with two  spaces"),
        ("accented Latin", LATIN),
        ("Cyrillic", CYRILLIC),
        ("CJK", CJK),
        ("beyond 16 bits", BEYOND),
        ("ampersand", "R&D"),
        ("percent", "100% sure"),
        ("percent pair", "50%off%now"),
        ("exclamation", "wow! really!"),
        ("caret", "a^b^^c"),
        ("parentheses", "x (1) y)"),
        ("list signs", "a;b,c=d"),
        ("quote sign", "it's `this`"),
        ("all at once", &all),
    ];
    for (what, name) in names {
        let package = r.package(name);
        let found = r.launch(line(&exe(&package), ARGUMENTS));
        assert!(found.started, "{what}: {}", found.said);
        r.assert_started(&found, &package, &PASSED);
        assert!(package.join("User Data").is_dir(), "{what}");
    }
}

#[test]
fn test_a_folder_named_after_an_environment_variable() {
    // a .cmd could not start from here: cmd.exe put the variable's value into the path before it ran
    let Some(r) = Run::new("variable") else { return };
    for name in ["a%TEMP%b".to_string(), format!("x %TEMP% & %OS% {CJK}")] {
        let package = r.package(&name);
        r.assert_started(&r.launch(line(&exe(&package), ARGUMENTS)), &package, &PASSED);
        assert!(package.join("User Data").is_dir(), "{name}"); // under that very name
        assert_eq!(names_in(package.parent().unwrap()), vec![name.clone()]);
    }
}

#[test]
fn test_arguments_pass_as_they_are() {
    let Some(r) = Run::new("as-they-are") else { return };
    let package = r.package(&format!("R&D 100% (new)! {CJK}"));
    let beyond = format!(r#""{CYRILLIC}" {CJK} {BEYOND}"#);
    let mut beyond_want = vec![CYRILLIC];
    beyond_want.extend(CJK.split_whitespace());
    beyond_want.push(BEYOND);
    let cases: Vec<(&str, Vec<&str>)> = vec![
        ("", vec![]),
        (r#""""#, vec![""]),
        ("a b  c", vec!["a", "b", "c"]),
        (r#""100%" a%20b 5%"#, vec!["100%", "a%20b", "5%"]),
        ("%OS% %nosuch% %TEMP%", vec!["%OS%", "%nosuch%", "%TEMP%"]), // no variable is put into them
        ("wow! !x! a!b", vec!["wow!", "!x!", "a!b"]),
        (r#""a^b" "x&y" "p|q" "<r>""#, vec!["a^b", "x&y", "p|q", "<r>"]),
        ("a&b c|d ^e", vec!["a&b", "c|d", "^e"]), // not quoted: no command interpreter reads them
        (r#""C:\folder with space\\""#, vec![r"C:\folder with space\"]),
        (
            r#"--a=b --c="d e" a;b a,b (x) y)"#,
            vec!["--a=b", "--c=d e", "a;b", "a,b", "(x)", "y)"],
        ),
        (
            r#"--user-data-dir="C:\other one""#,
            vec![r"--user-data-dir=C:\other one"],
        ),
        (beyond.as_str(), beyond_want),
    ];
    for (raw, want) in cases {
        let found = r.launch(line(&exe(&package), raw));
        assert!(found.started, "{raw}: {}", found.said);
        r.assert_started(&found, &package, &want);
    }
}

#[test]
fn test_started_from_another_working_directory() {
    let Some(r) = Run::new("elsewhere") else { return };
    let package = r.package(&format!("R&D 100% (new)! {LATIN}"));
    let elsewhere = r.tmp.join(&format!("elsewhere {CYRILLIC}"));
    fs::create_dir(&elsewhere).unwrap();
    let found = r.launch_with(line(&exe(&package), ARGUMENTS), Some(&elsewhere), &[], true);
    r.assert_started(&found, &package, &PASSED);
    assert!(names_in(&elsewhere).is_empty());
    assert_eq!(
        names_in(&package),
        ["Application", "Thoron.exe", "User Data", "variant"]
    );
    assert!(names_in(&package.join("User Data")).is_empty()); // made by the launcher, and left empty
    assert_eq!(
        names_in(package.parent().unwrap()),
        [package.file_name().unwrap().to_string_lossy().into_owned()]
    );
    // the browser starts in the caller's working directory, so a relative file on the command line is theirs
    assert_eq!(PathBuf::from(&found.cwd), elsewhere);
    let found = r.launch_with(shell(r#"/d /s /c ".\Thoron.exe one""#), Some(&package), &[], true);
    r.assert_started(&found, &package, &["one"]);
    let relative = format!(
        r#"/d /s /c ""{}\Thoron.exe" one""#,
        package.file_name().unwrap().to_string_lossy()
    );
    let found = r.launch_with(shell(&relative), Some(package.parent().unwrap()), &[], true);
    r.assert_started(&found, &package, &["one"]);
}

#[test]
fn test_a_start_by_the_bare_name_through_the_search_path() {
    let Some(r) = Run::new("search-path") else { return };
    let package = r.package(&format!("on the path {CYRILLIC}"));
    let path = format!("{};{}", text(&package), std::env::var("PATH").unwrap_or_default());
    for raw in [r#"/d /s /c ""Thoron.exe" one""#, r#"/d /s /c "Thoron one""#] {
        let found = r.launch_with(shell(raw), None, &[("PATH", &path)], true);
        assert!(found.started, "{raw}: {}", found.said);
        r.assert_started(&found, &package, &["one"]);
    }
}

#[test]
fn test_the_environment_is_passed_on_unchanged() {
    let Some(r) = Run::new("environment") else { return };
    let package = r.package(&format!("environment {LATIN}"));
    let found = r.launch(Command::new(exe(&package)));
    r.assert_started(&found, &package, &[]);
    let mut got: Vec<String> = found.names.iter().map(|n| n.to_uppercase()).collect();
    let mut want: Vec<String> = found.env.keys().map(|k| k.to_string_lossy().to_uppercase()).collect();
    got.sort();
    want.sort();
    assert_eq!(got, want);
}

#[test]
fn test_the_launcher_does_not_wait_for_the_browser() {
    let Some(r) = Run::new("no-wait") else { return };
    let package = r.package(&format!("no wait {CJK}"));
    let hold = r.tmp.join("hold");
    let ended;
    {
        let _release = Release(hold.clone());
        let found = r.launch_with(
            Command::new(exe(&package)),
            None,
            &[("PORTABLE_TEST_HOLD", &text(&hold))],
            true,
        );
        r.assert_started(&found, &package, &[]); // the launcher has ended (launch waits for it)
        ended = PathBuf::from(format!("{}.ended", text(&found.record)));
        assert!(!ended.exists(), "the program was still running when the launcher ended");
    }
    for _ in 0..200 {
        if ended.exists() {
            break;
        }
        sleep(STEP);
    }
    assert!(ended.exists());
    gone(&package);
}

#[test]
fn test_a_caller_that_reads_the_output_does_not_wait_for_the_browser() {
    // the .cmd handed its pipe on to the browser, so a program reading it waited for the whole session
    let Some(r) = Run::new("pipe") else { return };
    let package = r.package(&format!("pipe {CJK}"));
    let hold = r.tmp.join("hold-pipe");
    let record = r.tmp.join("record-pipe.txt");
    let ended = PathBuf::from(format!("{}.ended", text(&record)));
    let mut env = environment();
    env.insert("PORTABLE_TEST_RECORD".into(), record.clone().into_os_string());
    env.insert("PORTABLE_TEST_HOLD".into(), hold.clone().into_os_string());
    env.insert(
        "THORON_LAUNCHER_MESSAGE_FILE".into(),
        r.tmp.join("message-pipe.txt").into_os_string(),
    );
    {
        let _release = Release(hold.clone());
        let mut child = Command::new(exe(&package))
            .arg("one")
            .env_clear()
            .envs(&env)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()
            .unwrap();
        // the output is read to its end, as a caller reads it; the pipes close only when no process holds them
        let (sender, receiver) = mpsc::channel();
        let mut out = child.stdout.take().unwrap();
        let mut err = child.stderr.take().unwrap();
        thread::spawn(move || {
            let (mut o, mut e) = (Vec::new(), Vec::new());
            let _ = out.read_to_end(&mut o);
            let _ = err.read_to_end(&mut e);
            let _ = sender.send((o, e));
        });
        let (stdout, stderr) = receiver
            .recv_timeout(Duration::from_secs(30))
            .expect("the launcher's output was still open after 30 s");
        let code = wait_for(&mut child, Duration::from_secs(30));
        assert_eq!((code, stdout, stderr), (0, Vec::new(), Vec::new()));
        for _ in 0..400 {
            if record.is_file() {
                break;
            }
            sleep(STEP);
        }
        assert!(record.is_file());
        assert!(!ended.exists(), "the browser had ended before the pipe was read");
    }
    for _ in 0..200 {
        if ended.exists() {
            break;
        }
        sleep(STEP);
    }
    gone(&package);
}

#[test]
fn test_a_moved_and_renamed_folder() {
    let Some(r) = Run::new("moved") else { return };
    let package = r.package("first place");
    r.assert_started(&r.launch(Command::new(exe(&package))), &package, &[]);
    let moved = r
        .tmp
        .join(&format!("moved {CYRILLIC}"))
        .join(format!("second place & %TEMP% {LATIN}"));
    fs::create_dir(moved.parent().unwrap()).unwrap();
    for _ in 0..100 {
        // the stand-in program may still be ending
        if fs::rename(&package, &moved).is_ok() {
            break;
        }
        sleep(STEP);
    }
    r.assert_started(&r.launch(Command::new(exe(&moved))), &moved, &[]);
}

#[test]
fn test_the_version_current_names_starts() {
    let Some(r) = Run::new("current") else { return };
    let package = r.package_with(&format!("two versions {CJK}"), Some("win-x64-avx2"), &[OLDER, VERSION]);
    r.assert_started_on(&r.launch(line(&exe(&package), "one")), &package, &["one"], VERSION);
    fs::write(
        package.join("Application").join("current"),
        format!("{OLDER}\n{VERSION}\n").as_bytes(),
    )
    .unwrap();
    r.assert_started_on(&r.launch(line(&exe(&package), "one")), &package, &["one"], OLDER);
}

#[test]
fn test_without_the_browser_it_says_so_and_starts_nothing() {
    let Some(r) = Run::new("no-browser") else { return };
    let package = r.package(&format!("R&D 100% (new)! {CJK}"));
    fs::remove_file(package.join("Application").join(VERSION).join("thoron.exe")).unwrap();
    // nothing to fall back to in this layout; written as Python's text files are on Windows
    for current in [VERSION, OLDER, "garbage"] {
        fs::write(package.join("Application").join("current"), format!("{current}\r\n")).unwrap();
        let found = r.launch_with(line(&exe(&package), "one"), None, &[], false);
        assert!(!found.started, "{current}");
        assert_eq!(found.code, 2, "{current}");
        assert!(
            found.said.contains("program files are not in this folder"),
            "{current}: {}",
            found.said
        );
        assert_eq!(names_in(&package), ["Application", "Thoron.exe", "variant"]);
    }
}

#[test]
fn test_a_profile_folder_that_cannot_be_made_starts_nothing() {
    // the browser would fall back to the profile folder of the PC: the launcher must not let it. A folder in which
    // no folder may be made stands for a write-protected drive.
    let Some(r) = Run::new("write-protected") else { return };
    let package = r.package(&format!("R&D 100% (new)! {CYRILLIC}"));
    let denied = Command::new("icacls")
        .arg(&package)
        .args(["/deny", &format!("{EVERYONE}:(AD)")])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .unwrap();
    if !denied.status.success() {
        eprintln!("skipped: the folder's rights cannot be changed here");
        return;
    }
    let _rights = Rights(package.clone());
    match fs::create_dir(package.join("probe")) {
        Ok(()) => {
            eprintln!("skipped: this process passes over the folder's rights (a backup or restore privilege is on)");
            return;
        }
        Err(e) if e.kind() == ErrorKind::PermissionDenied => {}
        Err(e) => panic!("{e}"),
    }
    let found = r.launch_with(line(&exe(&package), "one"), None, &[], false);
    assert!(!found.started);
    assert_eq!(found.code, 4);
    assert!(found.said.contains("write-protected"), "{}", found.said);
    assert!(!package.join("User Data").exists());
}

#[test]
fn test_a_file_in_the_place_of_the_profile_folder_starts_nothing() {
    // CreateDirectoryW answers ERROR_ALREADY_EXISTS for a file as well, and the browser, given a profile folder it
    // cannot use, would fall back to the PC's own: the launcher asks whether it is a folder
    let Some(r) = Run::new("file-in-place") else { return };
    let package = r.package(&format!("R&D 100% (new)! {CYRILLIC}"));
    fs::write(package.join("User Data"), b"in the way").unwrap();
    let found = r.launch(line(&exe(&package), "one")); // patient: a late start must be seen
    assert_eq!(fs::read(package.join("User Data")).unwrap(), b"in the way");
    assert!(!found.started);
    assert_eq!(found.code, 4);
    assert!(found.said.contains("a file has that name"), "{}", found.said);
}

#[test]
fn test_the_processor() {
    let Some(r) = Run::new("processor") else { return };
    let package = r.package(&format!("processor {LATIN}"));
    let sse4 = [("THORON_LAUNCHER_ASSUME_CPU", "sse4")];
    let old = [("THORON_LAUNCHER_ASSUME_CPU", "old")];
    let found = r.launch_with(line(&exe(&package), "one"), None, &sse4, false);
    assert_eq!((found.code, found.started), (3, false));
    assert!(found.said.contains("AVX2"), "{}", found.said);
    assert!(!package.join("User Data").exists());
    fs::remove_file(package.join("variant")).unwrap(); // no file: the AVX2 build, the one made first
    assert_eq!(r.launch_with(Command::new(exe(&package)), None, &sse4, false).code, 3);
    fs::write(package.join("variant"), po::variant_text("win-x64-sse4")).unwrap();
    r.assert_started(
        &r.launch_with(line(&exe(&package), "one"), None, &sse4, true),
        &package,
        &["one"],
    );
    let found = r.launch_with(line(&exe(&package), "one"), None, &old, false);
    assert_eq!((found.code, found.started), (3, false));
    assert!(found.said.contains("too old"), "{}", found.said);
}

#[test]
fn test_a_package_portable_py_built() {
    let Some(r) = Run::new("built") else { return };
    let src = r.tmp.join("built").join("Chrome-bin");
    put(&src.join(format!("{VERSION}/chrome.dll")), b"dll");
    put(&src.join("thoron.exe"), &fs::read(&r.stand_in).unwrap());
    let out = r.tmp.join("built").join("out");
    put(
        &out.join(po::BUILT_LAUNCHER),
        &program(2, 0x8664, 0x20B, 0x22, b"launcher"),
    );
    put(&out.join(po::UPDATER), &program(3, 0x8664, 0x20B, 0x22, b"updater"));
    let made = po::build(
        &src,
        &r.tmp.join("built").join("dist"),
        "win-x64-avx2",
        &r.launcher,
        &out.join(po::UPDATER),
        po::EPOCH,
        true,
    )
    .unwrap();
    let place = r.tmp.join(&format!("unpacked %TEMP% & 100%! {CJK}"));
    let mut z = zip::Reader::open(made.zip.as_ref().unwrap()).unwrap();
    for info in z.infos.clone() {
        let target = place.join(&info.filename);
        if info.is_dir() {
            fs::create_dir_all(&target).unwrap();
        } else {
            put(&target, &z.read(&info, None).unwrap());
        }
    }
    let package = place.join("ThoronPortable");
    assert_eq!(po::audit(&package, None).unwrap(), Vec::<String>::new());
    let found = r.launch_with(line(&exe(&package), ARGUMENTS), Some(&r.tmp.join("built")), &[], true);
    r.assert_started(&found, &package, &PASSED);
    assert!(package.join("User Data").is_dir());
}
