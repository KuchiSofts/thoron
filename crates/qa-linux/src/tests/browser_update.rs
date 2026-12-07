// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The tests of `thoron-qa-linux linux-browser-update-check`: the parts of the check that run on this PC (ROADMAP
//! P3.23), the Python tool's tests under the same names, and the stand-in for github.com that runs inside the machine.

use std::path::{Path, PathBuf};

use serde_json::json;
use thoron_common::{tar, xz};
use thoron_qa::about_updater_states_check::test_key;
use thoron_release::{portable_linux as pl, zip};
use thoron_update_manifest as mf;

use super::{reader, Temp};
use crate::browser_update::*;

const OLDER: &str = "159.0.8154.1300";
const NEWER: &str = "159.0.8154.1301";

/// A small stand-in for the portable package: the launcher, `current`, one version folder with a link.
fn package(path: &Path, link: bool) -> PathBuf {
    let mut raw = Vec::new();
    {
        let mut t = tar::Writer::new(&mut raw, tar::Format::Pax);
        let mut add = |name: &str, data: &[u8], mode: u32| {
            let mut info = tar::Header::new(name);
            info.mode = mode;
            t.add_data(&info, data).unwrap();
        };
        add("ThoronPortable/thoron", b"#!/bin/sh\n", 0o755);
        add(
            "ThoronPortable/Application/current",
            format!("{OLDER}\n").as_bytes(),
            0o644,
        );
        drop(add);
        let mut folder = tar::Header::new(&format!("ThoronPortable/Application/{OLDER}"));
        folder.kind = tar::DIRECTORY;
        t.add(&folder).unwrap();
        let mut program = tar::Header::new(&format!("ThoronPortable/Application/{OLDER}/thoron"));
        program.mode = 0o755;
        t.add_data(&program, b"\x7fELF").unwrap();
        if link {
            // the real package has none; the rename keeps one
            let mut hard = tar::Header::new(&format!("ThoronPortable/Application/{OLDER}/thoron-link"));
            hard.kind = tar::HARD_LINK;
            hard.linkname = format!("ThoronPortable/Application/{OLDER}/thoron");
            t.add(&hard).unwrap();
        }
        t.finish().unwrap();
    }
    std::fs::write(path, xz::compress(&raw, 6).unwrap()).unwrap();
    path.to_path_buf()
}

fn good() -> Vec<(&'static str, String)> {
    let drive = json!({"texts": ["Checking for updates", "Updating Thoron (40%)",
                                 "Nearly up to date! Relaunch Thoron to finish updating."]});
    [
        ("deps_exit", "0".to_string()),
        ("unpack_exit", "0".into()),
        ("current-before.txt", OLDER.into()),
        ("first-started", "yes".into()),
        ("first-closed", "yes".into()),
        ("snapshot-before_exit", "0".into()),
        ("drive-update.json", drive.to_string()),
        ("folders-after-update.txt", format!("{OLDER}\n{NEWER}\ncurrent")),
        ("second-closed", "yes".into()),
        ("third-started", "yes".into()),
        ("current-after.txt", NEWER.into()),
        (
            "running-exe.txt",
            format!("/home/tester/p/ThoronPortable/Application/{NEWER}/thoron"),
        ),
        ("compare_exit", "0".into()),
        ("root-asked.txt", String::new()),
    ]
    .into_iter()
    .collect()
}

fn with(changes: &[(&'static str, &str)]) -> Vec<(&'static str, String)> {
    let mut all = good();
    all.extend(changes.iter().map(|(n, t)| (*n, t.to_string())));
    all
}

#[test]
fn test_the_next_version_is_the_same_files_under_its_folder() {
    let tmp = Temp::new("rename");
    let src = package(&tmp.path().join("old.tar.xz"), true);
    assert_eq!(archive_version(&src).unwrap(), OLDER);
    let new = renamed_archive(&src, OLDER, NEWER, &tmp.path().join("new.tar.xz")).unwrap();
    let raw = pl::read_tar_xz(&new).unwrap();
    let members = pl::tar_members(&raw).unwrap();
    let names: Vec<&str> = members.iter().map(|m| m.0.name.as_str()).collect();
    assert!(names.contains(&format!("ThoronPortable/Application/{NEWER}/thoron").as_str()));
    assert!(!names.iter().any(|n| n.contains(&format!("/{OLDER}"))));
    let member = |name: &str| members.iter().find(|m| m.0.name == name).unwrap();
    let program = member(&format!("ThoronPortable/Application/{NEWER}/thoron"));
    assert_eq!(program.1, b"\x7fELF");
    assert_eq!(
        member(&format!("ThoronPortable/Application/{NEWER}/thoron-link"))
            .0
            .linkname,
        format!("ThoronPortable/Application/{NEWER}/thoron")
    );
    assert_eq!(member("ThoronPortable/thoron").0.mode & 0o777, 0o755);
}

#[test]
fn test_the_machine_folder_has_a_manifest_for_the_next_version() {
    let tmp = Temp::new("prepare");
    let src = package(&tmp.path().join("old.tar.xz"), false);
    let (older, newer, spki) = prepare(&src, &tmp.path().join("m"), &test_key()).unwrap();
    assert_eq!((older.as_str(), newer.as_str()), (OLDER, NEWER));
    let www = tmp.path().join("m/www");
    let hosts = mf::Hosts::new(mf::DEFAULT_HOSTS).unwrap();
    let data = mf::verify(
        &std::fs::read(www.join("update.json")).unwrap(),
        &std::fs::read(www.join("update.json.sig")).unwrap(),
        &mf::public_key_of(&test_key()),
        &hosts,
    )
    .unwrap();
    assert_eq!(data.get("version").and_then(|v| v.as_str()), Some(NEWER));
    let url = data
        .get("packages")
        .and_then(|p| p.get(VARIANT))
        .and_then(|v| v.get("portable"))
        .and_then(|p| p.get("full"))
        .and_then(|f| f.get("url"))
        .and_then(|u| u.as_str())
        .unwrap()
        .to_string();
    // the .zip the browser's updater takes
    assert!(url.ends_with(&format!("thoron-{NEWER}-{VARIANT}-update.zip")));
    let z = zip::open(&www.join(format!("thoron-{NEWER}-{VARIANT}-update.zip"))).unwrap();
    assert!(z
        .getinfo(&format!("ThoronPortable/Application/{NEWER}/thoron"))
        .is_some());
    let script = std::fs::read(tmp.path().join("m/check.sh")).unwrap();
    assert!(!String::from_utf8_lossy(&script).contains("@PORT@"));
    assert!(!script.windows(2).any(|w| w == b"\r\n"));
    assert!(!spki.is_empty());
    // the certificate and its key, for OpenSSL in the machine
    let crt = std::fs::read_to_string(tmp.path().join("m/tls/server.crt")).unwrap();
    assert!(crt.starts_with("-----BEGIN CERTIFICATE-----\n"));
    let key = std::fs::read_to_string(tmp.path().join("m/tls/server.key")).unwrap();
    // the PEM label of a PKCS#8 key, put together here so that no key marker stands in the source
    assert!(key.starts_with(&format!("-----BEGIN {} KEY-----\n", "PRIVATE")));
    assert!(tmp.path().join("m/read_status.js").is_file());
}

#[test]
fn test_a_good_run_passes() {
    assert_eq!(
        problems(&reader(good()), OLDER, NEWER, false, false),
        Vec::<String>::new()
    );
}

#[test]
fn test_each_failure_is_named() {
    let older_exe = format!("/home/tester/p/ThoronPortable/Application/{OLDER}/thoron");
    let cases: [(&'static str, &str, &str); 5] = [
        ("current-after.txt", OLDER, "current names"),
        ("running-exe.txt", &older_exe, "ran from"),
        ("compare_exit", "1", "thoron-profile-check"),
        ("root-asked.txt", "123 pkexec", "asked for root"),
        ("folders-after-update.txt", OLDER, "folder after the update"),
    ];
    for (field, value, words) in cases {
        let found = problems(&reader(with(&[(field, value)])), OLDER, NEWER, false, false);
        assert!(found.iter().any(|f| f.contains(words)), "{field}: {found:?}");
    }
}

#[test]
fn test_a_scheduled_run_needs_no_page_but_must_end_by_itself() {
    let good = [
        ("drive-update.json", ""),
        ("per-user_exit", "0"),
        ("scheduled_exit", "0"),
        (
            "scheduled-command.txt",
            "\"/home/tester/.local/share/thoron/thoron\" --headless=new --thoron-scheduled-update",
        ),
    ];
    assert_eq!(
        problems(&reader(with(&good)), OLDER, NEWER, true, true),
        Vec::<String>::new()
    );
    let mut hung = good.to_vec();
    hung.push(("scheduled_exit", "124"));
    let found = problems(&reader(with(&hung)), OLDER, NEWER, true, true);
    assert!(found.iter().any(|f| f.contains("did not end by itself")), "{found:?}");
    let mut failed = good.to_vec();
    failed.push(("per-user_exit", "4"));
    let found = problems(&reader(with(&failed)), OLDER, NEWER, true, true);
    assert!(found.iter().any(|f| f.contains("per-user install failed")), "{found:?}");
}

#[test]
fn test_the_script_runs_the_timers_own_command() {
    assert!(SCRIPT.contains("sed -n 's/^ExecStart=//p' /home/tester/.config/systemd/user/thoron-update.service"));
    assert!(SCRIPT.contains("install-for-this-user"));
}

#[test]
fn test_the_lines_are_shown_as_python_shows_them() {
    let found = problems(
        &reader(with(&[(
            "drive-update.json",
            "{\"texts\": [\"Checking\"], \"errors\": [\"x\"]}",
        )])),
        OLDER,
        NEWER,
        false,
        false,
    );
    assert_eq!(
        found,
        [
            "update: the line never showed the download's percentage (['Checking'])",
            "update: the line never asked for a relaunch (['Checking']; ['x'])"
        ]
    );
    // the errors as str() shows them (an f-string's {}), so a text has no quotes
    let found = problems(
        &reader(with(&[("drive-update.json", "{\"texts\": [], \"errors\": \"tls\"}")])),
        OLDER,
        NEWER,
        false,
        false,
    );
    assert!(
        found.contains(&"update: the line never asked for a relaunch ([]; tls)".to_string()),
        "{found:?}"
    );
}

/// A connection in memory: what the browser sends, and what the stand-in answers.
struct Conn {
    input: std::io::Cursor<Vec<u8>>,
    output: Vec<u8>,
}

impl std::io::Read for Conn {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        self.input.read(buf)
    }
}

impl std::io::Write for Conn {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.output.extend_from_slice(buf);
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

#[test]
fn test_the_stand_in_serves_the_release_files_by_name() {
    let tmp = Temp::new("stand-in");
    let www = tmp.path().join("www");
    std::fs::create_dir(&www).unwrap();
    std::fs::write(www.join("update.json.sig"), b"SIG").unwrap();
    let log = tmp.path().join("served.txt");
    let mut conn = Conn {
        input: std::io::Cursor::new(
            b"GET /KuchiSofts/thoron/releases/latest/download/update.json.sig HTTP/1.1\r\nHost: github.com\r\n\r\n\
              GET /other/update.json.sig HTTP/1.1\r\nHost: github.com\r\nConnection: close\r\n\r\n"
                .to_vec(),
        ),
        output: Vec::new(),
    };
    connection(&mut conn, &www, &log).unwrap();
    let answered = String::from_utf8_lossy(&conn.output).into_owned();
    assert!(answered.starts_with("HTTP/1.1 200 OK\r\n"));
    assert!(answered.contains("Content-Length: 3\r\nCache-Control: no-store\r\n\r\nSIG"));
    assert!(answered.contains("HTTP/1.1 404 Not Found\r\n"));
    assert_eq!(
        std::fs::read_to_string(&log).unwrap(),
        "200 /KuchiSofts/thoron/releases/latest/download/update.json.sig\n404 /other/update.json.sig\n"
    );
}
