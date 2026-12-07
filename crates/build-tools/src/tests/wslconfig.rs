// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The tests of `thoron-build wslconfig`.

use std::fs;
use std::path::PathBuf;

use super::Temp;
use crate::wslconfig::{self, Limits};

/// A short comment outside ASCII.
fn not_ascii() -> String {
    [0x3B1, 0x3B2, 0x3B3, 0x20, 0x3B4, 0x3B5]
        .iter()
        .map(|c| char::from_u32(*c).unwrap())
        .collect()
}

fn original() -> Vec<u8> {
    format!(
        "[wsl2]\r\n# {}\r\nvmIdleTimeout=2000000000\r\nmemory=24GB\r\nswap=8GB\r\n\r\n[experimental]\r\nautoMemoryReclaim=dropCache\r\n",
        not_ascii()
    )
    .into_bytes()
}

const SWAP_FILE_LINE: &[u8] = b"swapFile=C:\\\\thoron-build\\\\wsl\\\\swap.vhdx";

fn contains(haystack: &[u8], needle: &[u8]) -> bool {
    haystack.windows(needle.len()).any(|w| w == needle)
}

struct Cfg {
    tmp: Temp,
    cfg: PathBuf,
}

impl Cfg {
    fn new() -> Cfg {
        let tmp = Temp::new("thoron-test-");
        let cfg = tmp.path().join(".wslconfig");
        Cfg { tmp, cfg }
    }
}

fn limits() -> Limits<'static> {
    Limits {
        swap_file: Some(wslconfig::default_swap_file(None)),
        ..Limits::default()
    }
}

fn limit(cfg: &std::path::Path, key: &str) -> Option<String> {
    wslconfig::current_limits(cfg)
        .unwrap()
        .into_iter()
        .find(|(k, _)| k == key)
        .map(|(_, v)| v)
}

#[test]
fn test_raise_then_restore_is_byte_exact() {
    let c = Cfg::new();
    fs::write(&c.cfg, original()).unwrap();
    let backup = wslconfig::raise_limits(&c.cfg, &limits()).unwrap();
    let raised = fs::read(&c.cfg).unwrap();
    assert!(contains(&raised, b"memory=48GB\r\n"));
    assert!(contains(&raised, b"swap=32GB\r\n"));
    assert!(!contains(&raised, b"memory=24GB"));
    let comment = [b"# ".as_slice(), not_ascii().as_bytes(), b"\r\n"].concat();
    for kept in [
        comment.as_slice(),
        b"vmIdleTimeout=2000000000\r\n",
        b"[experimental]\r\nautoMemoryReclaim=dropCache\r\n",
    ] {
        assert!(contains(&raised, kept));
    }
    wslconfig::restore(&c.cfg, &backup).unwrap();
    assert_eq!(fs::read(&c.cfg).unwrap(), original());
    assert!(!backup.exists());
}

#[test]
fn test_restore_refuses_anything_but_a_thoron_backup_of_this_file() {
    let c = Cfg::new();
    fs::write(&c.cfg, original()).unwrap();
    let other = c.tmp.path().join("sub");
    fs::create_dir(&other).unwrap();
    fs::write(other.join(".wslconfig.thoron-backup-20261108T010203"), b"x").unwrap();
    fs::write(c.tmp.path().join("notes.txt"), b"x").unwrap();
    for bad in [
        c.cfg.clone(),
        c.tmp.path().join("notes.txt"),
        other.join(".wslconfig.thoron-backup-20261108T010203"),
    ] {
        assert!(
            wslconfig::restore(&c.cfg, &bad).is_err_and(|f| f.is("ValueError")),
            "{}",
            bad.display()
        );
    }
    assert_eq!(fs::read(&c.cfg).unwrap(), original()); // nothing changed, nothing deleted
}

#[test]
fn test_second_raise_is_refused_and_the_first_backup_kept() {
    let c = Cfg::new();
    fs::write(&c.cfg, original()).unwrap();
    let backup = wslconfig::raise_limits(&c.cfg, &limits()).unwrap();
    assert!(wslconfig::raise_limits(&c.cfg, &limits()).is_err_and(|f| f.is("FileExistsError")));
    assert_eq!(fs::read(&backup).unwrap(), original());
    wslconfig::restore(&c.cfg, &backup).unwrap();
    assert_eq!(fs::read(&c.cfg).unwrap(), original());
}

#[test]
fn test_extra_keys_are_set_and_restore_stays_byte_exact() {
    let c = Cfg::new();
    fs::write(&c.cfg, original()).unwrap();
    let extra = vec![("autoMemoryReclaim".to_string(), "dropCache".to_string())];
    let backup = wslconfig::raise_limits(
        &c.cfg,
        &Limits {
            memory: "36GB",
            extra,
            ..limits()
        },
    )
    .unwrap();
    assert_eq!(
        (limit(&c.cfg, "memory"), limit(&c.cfg, "autoMemoryReclaim")),
        (Some("36GB".to_string()), Some("dropCache".to_string()))
    );
    wslconfig::restore(&c.cfg, &backup).unwrap();
    assert_eq!(fs::read(&c.cfg).unwrap(), original());
}

#[test]
fn test_raise_adds_missing_keys_and_section() {
    let c = Cfg::new();
    fs::write(&c.cfg, b"[experimental]\nautoMemoryReclaim=dropCache\n").unwrap();
    wslconfig::raise_limits(&c.cfg, &limits()).unwrap();
    assert_eq!(
        (limit(&c.cfg, "memory"), limit(&c.cfg, "swap")),
        (Some("48GB".to_string()), Some("32GB".to_string()))
    );
    assert!(contains(
        &fs::read(&c.cfg).unwrap(),
        b"[experimental]\nautoMemoryReclaim=dropCache\n"
    ));
}

#[test]
fn test_raise_without_file_then_restore_removes_it() {
    let c = Cfg::new();
    let backup = wslconfig::raise_limits(&c.cfg, &limits()).unwrap();
    assert!(c.cfg.exists());
    wslconfig::restore(&c.cfg, &backup).unwrap();
    assert!(!c.cfg.exists());
    assert!(!backup.exists());
}

#[test]
fn test_swap_file_follows_the_build_root() {
    assert_eq!(
        wslconfig::default_swap_file(None),
        "C:\\\\thoron-build\\\\wsl\\\\swap.vhdx"
    );
    let root = "X:\\work\\"; // privacy-check: allow
    let swap = "X:\\\\work\\\\wsl\\\\swap.vhdx"; // privacy-check: allow
    assert_eq!(wslconfig::default_swap_file(Some(root)), swap);
}

#[test]
fn test_swap_file_set_on_build_drive_and_restored() {
    let c = Cfg::new();
    fs::write(&c.cfg, original()).unwrap();
    let backup = wslconfig::raise_limits(&c.cfg, &limits()).unwrap();
    assert!(contains(&fs::read(&c.cfg).unwrap(), SWAP_FILE_LINE));
    wslconfig::restore(&c.cfg, &backup).unwrap();
    assert!(!contains(&fs::read(&c.cfg).unwrap(), b"swapFile"));
}

#[test]
fn test_main_never_shuts_down_wsl() {
    // the program has no way to start a process for WSL at all: raise only prints the command for the owner
    let c = Cfg::new();
    fs::write(&c.cfg, original()).unwrap();
    let source = include_str!("../wslconfig.rs");
    assert!(!source.contains("Command::new"), "the tool must never run a process");
    let args = vec![
        "raise".to_string(),
        "--path".to_string(),
        c.cfg.to_string_lossy().into_owned(),
    ];
    assert_eq!(wslconfig::main("thoron-build wslconfig", &args), 0);
    assert!(wslconfig::SHUTDOWN_NOTE.contains("wsl --shutdown")); // tells the owner, never runs it
}
