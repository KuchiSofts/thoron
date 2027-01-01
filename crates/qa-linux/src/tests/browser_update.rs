// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The tests of `thoron-qa-linux linux-browser-update-check`: the parts of the check that run on this PC (ROADMAP
//! P3.23), the Python tool's tests under the same names, and the stand-in for github.com that runs inside the machine.

use std::path::{Path, PathBuf};

use thoron_common::pyjson::json;
use thoron_common::{tar, xz};
use thoron_qa::about_updater_states_check::test_key;
use thoron_release::{portable_linux as pl, zip};
use thoron_update_manifest as mf;

use super::{reader, Temp};
use crate::browser_update::*;

pub(super) const OLDER: &str = "159.0.8154.1300";
pub(super) const NEWER: &str = "159.0.8154.1301";
/// The variant of the stand-in package where a test asks for no other. The check itself has no default: it reads
/// the package's.
pub(super) const VARIANT: &str = "linux-x64-avx2";

/// A small stand-in for the portable package: the launcher, `current`, its variant, and one version folder with the
/// program, the updater and a link.
pub(super) fn package(path: &Path, link: bool) -> PathBuf {
    packed(path, OLDER, Some(VARIANT), link)
}

/// The browser program of the stand-in package of `version`.
pub(super) fn program_of(version: &str) -> Vec<u8> {
    format!("\x7fELF name={version}\0").into_bytes()
}

/// The updater of the stand-in package of `version`.
pub(super) fn updater_of(version: &str) -> Vec<u8> {
    format!("\x7fELF updater of {version}\0").into_bytes()
}

/// [`package`] of `version`, with the file `variant` when one is given.
pub(super) fn packed(path: &Path, version: &str, variant: Option<&str>, link: bool) -> PathBuf {
    packed_with(path, version, variant, link, true)
}

/// [`packed`] as `thoron-release portable-linux build` makes it without `--updater`: no updater beside the program.
pub(super) fn without_updater(path: &Path, version: &str, variant: &str) -> PathBuf {
    packed_with(path, version, Some(variant), false, false)
}

fn packed_with(path: &Path, version: &str, variant: Option<&str>, link: bool, updater: bool) -> PathBuf {
    let mut raw = Vec::new();
    {
        let mut t = tar::Writer::new(&mut raw, tar::Format::Pax);
        let mut add = |name: &str, data: &[u8], mode: u32| {
            let mut info = tar::Header::new(name);
            info.mode = mode;
            t.add_data(&info, data).unwrap();
        };
        add("ThoronPortable/thoron", b"#!/bin/sh\n", 0o755);
        if let Some(variant) = variant {
            add("ThoronPortable/variant", format!("{variant}\n").as_bytes(), 0o644);
        }
        add(
            "ThoronPortable/Application/current",
            format!("{version}\n").as_bytes(),
            0o644,
        );
        drop(add);
        let mut folder = tar::Header::new(&format!("ThoronPortable/Application/{version}"));
        folder.kind = tar::DIRECTORY;
        t.add(&folder).unwrap();
        let mut program = tar::Header::new(&format!("ThoronPortable/Application/{version}/thoron"));
        program.mode = 0o755;
        t.add_data(&program, &program_of(version)).unwrap();
        if updater {
            let mut beside = tar::Header::new(&format!("ThoronPortable/Application/{version}/thoron_update"));
            beside.mode = 0o755;
            t.add_data(&beside, &updater_of(version)).unwrap();
        }
        if link {
            // the real package has none; the rename keeps one
            let mut hard = tar::Header::new(&format!("ThoronPortable/Application/{version}/thoron-link"));
            hard.kind = tar::HARD_LINK;
            hard.linkname = format!("ThoronPortable/Application/{version}/thoron");
            t.add(&hard).unwrap();
        }
        t.finish().unwrap();
    }
    std::fs::write(path, xz::compress(&raw, 6).unwrap()).unwrap();
    path.to_path_buf()
}

/// The line of a copy that waits its turn in the staged take-up (ROADMAP P3.29).
const TAKE_UP_LINE: &str = "Thoron 0.1.2 (159.0.8154.1301) is available: it installs by itself within 48 hours, as \
                            copies take a new version in turns; press Check again to install it now.";

/// What the drive kept while the copy waited its turn.
fn waiting() -> thoron_common::pyjson::Value {
    json!({"line": TAKE_UP_LINE, "served": [], "folders": [OLDER, "Update", "current"], "pressed": "pressed"})
}

/// The results of a run in which nothing is wrong.
pub(super) fn good() -> Vec<(&'static str, String)> {
    let drive = json!({"texts": ["Checking for updates", TAKE_UP_LINE, "Checking for updates",
                                 "Updating Thoron (40%)", "Nearly up to date! Relaunch Thoron to finish updating."],
                       "take_up": waiting()});
    [
        ("deps_exit", "0".to_string()),
        ("unpack_exit", "0".into()),
        ("current-before.txt", OLDER.into()),
        ("first-started", "yes".into()),
        ("first-closed", "yes".into()),
        ("snapshot-before_exit", "0".into()),
        ("drive-update.json", thoron_qa::py::compact(&drive)),
        ("folders-after-update.txt", format!("{OLDER}\n{NEWER}\ncurrent")),
        (
            "update.log",
            format!("2026-12-19T10:00:00Z available version={NEWER} reason=take_up installed={OLDER}\n"),
        ),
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
    let new = renamed_archive(&src, OLDER, NEWER, &tmp.path().join("new.tar.xz"), false).unwrap();
    let raw = pl::read_tar_xz(&new).unwrap();
    let members = pl::tar_members(&raw).unwrap();
    let names: Vec<&str> = members.iter().map(|m| m.0.name.as_str()).collect();
    assert!(names.contains(&format!("ThoronPortable/Application/{NEWER}/thoron").as_str()));
    assert!(!names.iter().any(|n| n.contains(&format!("/{OLDER}"))));
    let member = |name: &str| members.iter().find(|m| m.0.name == name).unwrap();
    let program = member(&format!("ThoronPortable/Application/{NEWER}/thoron"));
    assert_eq!(program.1, format!("\x7fELF name={OLDER}\0").as_bytes());
    assert_eq!(
        member(&format!("ThoronPortable/Application/{NEWER}/thoron-link"))
            .0
            .linkname,
        format!("ThoronPortable/Application/{NEWER}/thoron")
    );
    assert_eq!(member("ThoronPortable/thoron").0.mode & 0o777, 0o755);
}

#[test]
fn test_the_program_tells_the_version_it_is_relabelled_to() {
    let data = format!("\x7fELF {OLDER}\0 160.0.0.0 {OLDER}");
    let got = relabelled(data.as_bytes(), OLDER, NEWER).unwrap();
    assert_eq!(got, format!("\x7fELF {NEWER}\0 160.0.0.0 {NEWER}").as_bytes());
    let error = relabelled(b"nothing here", OLDER, NEWER).unwrap_err();
    assert!(error.to_string().contains("does not name"), "{error}");
    let error = relabelled(data.as_bytes(), OLDER, "160.0.8195.45011").unwrap_err();
    assert!(error.to_string().contains("length"), "{error}");
}

#[test]
fn test_the_later_release_in_the_crash_case_program_names_its_version() {
    let tmp = Temp::new("relabel-archive");
    let src = package(&tmp.path().join("old.tar.xz"), false);
    let new = renamed_archive(&src, OLDER, NEWER, &tmp.path().join("new.tar.xz"), true).unwrap();
    let raw = pl::read_tar_xz(&new).unwrap();
    let members = pl::tar_members(&raw).unwrap();
    let program = members
        .iter()
        .find(|m| m.0.name == format!("ThoronPortable/Application/{NEWER}/thoron"))
        .unwrap();
    assert_eq!(program.1, format!("\x7fELF name={NEWER}\0").as_bytes());
}

#[test]
fn test_the_usual_run_does_not_change_the_version_the_program_tells() {
    let tmp = Temp::new("usual-version");
    let src = package(&tmp.path().join("old.tar.xz"), false);
    let folder = tmp.path().join("m");
    prepare(&src, &folder, &test_key()).unwrap();
    let package = folder.join("www").join(format!("thoron-{NEWER}-{VARIANT}-update.zip"));
    let mut z = zip::open(&package).unwrap();
    let program = z
        .getinfo(&format!("ThoronPortable/Application/{NEWER}/thoron"))
        .unwrap()
        .clone();
    let bytes = z.read(&program, None).unwrap();
    assert_eq!(bytes, format!("\x7fELF name={OLDER}\0").as_bytes());
    assert!(!String::from_utf8_lossy(&bytes).contains(NEWER));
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
    // the take-up records the script gives the copy (ROADMAP P3.29)
    assert_eq!(std::fs::read(tmp.path().join("m/take-up-wait")).unwrap(), b"share 1\n");
    assert_eq!(std::fs::read(tmp.path().join("m/take-up-now")).unwrap(), b"share 0\n");
}

#[test]
fn test_a_good_run_passes() {
    assert_eq!(
        problems(&reader(good()), OLDER, NEWER, false, false).unwrap(),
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
        let found = problems(&reader(with(&[(field, value)])), OLDER, NEWER, false, false).unwrap();
        assert!(found.iter().any(|f| f.contains(words)), "{field}: {found:?}");
    }
}

#[test]
fn test_the_copy_waits_its_turn_before_check_again_installs() {
    let turn = |field: &str, value: thoron_common::pyjson::Value| {
        let mut taken = waiting();
        taken[field] = value;
        let drive = json!({"texts": ["Checking for updates", TAKE_UP_LINE,
                                     "Updating Thoron (40%)", "Nearly up to date! Relaunch Thoron to finish updating."],
                           "take_up": taken});
        let text = thoron_qa::py::compact(&drive);
        problems(
            &reader(with(&[("drive-update.json", text.as_str())])),
            OLDER,
            NEWER,
            false,
            false,
        )
        .unwrap()
    };
    let served = json!([format!(
        "200 /KuchiSofts/thoron/releases/download/v0.1.2/thoron-{NEWER}-{VARIANT}-update.zip"
    )]);
    for (found, words) in [
        (turn("served", served), "asked for while the copy waited its turn"),
        (
            turn("folders", json!([OLDER, NEWER])),
            "installed while it waited its turn",
        ),
        (
            turn("pressed", json!("hidden")),
            "Check again could not be pressed (hidden)",
        ),
    ] {
        assert_eq!(found.len(), 1, "{words}: {found:?}");
        assert!(found[0].contains(words), "{words}: {found:?}");
    }
    // a copy that installed at once, and a log without the look that waited
    let drive = json!({"texts": ["Updating Thoron (40%)", "Nearly up to date! Relaunch Thoron to finish updating."]});
    let text = thoron_qa::py::compact(&drive);
    let found = problems(
        &reader(with(&[("drive-update.json", text.as_str())])),
        OLDER,
        NEWER,
        false,
        false,
    )
    .unwrap();
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(
        found[0].starts_with("update: the line never said the copy waits its turn"),
        "{found:?}"
    );
    let found = problems(&reader(with(&[("update.log", "")])), OLDER, NEWER, false, false).unwrap();
    assert_eq!(
        found,
        ["update: update.log has no look that waited its turn (reason=take_up)"]
    );
}

#[test]
fn test_a_scheduled_run_needs_no_page_but_must_end_by_itself() {
    let good = [
        ("drive-update.json", ""),
        ("per-user_exit", "0"),
        ("scheduled-wait_exit", "0"),
        ("folders-while-waiting.txt", "159.0.8154.1300\nUpdate\ncurrent"),
        ("scheduled_exit", "0"),
        (
            "scheduled-command.txt",
            "\"/home/tester/.local/share/thoron/thoron\" --headless=new --thoron-scheduled-update",
        ),
    ];
    assert_eq!(
        problems(&reader(with(&good)), OLDER, NEWER, true, true).unwrap(),
        Vec::<String>::new()
    );
    let mut hung = good.to_vec();
    hung.push(("scheduled_exit", "124"));
    let found = problems(&reader(with(&hung)), OLDER, NEWER, true, true).unwrap();
    assert!(found.iter().any(|f| f.contains("did not end by itself")), "{found:?}");
    let mut failed = good.to_vec();
    failed.push(("per-user_exit", "4"));
    let found = problems(&reader(with(&failed)), OLDER, NEWER, true, true).unwrap();
    assert!(found.iter().any(|f| f.contains("per-user install failed")), "{found:?}");
    // P3.29: the run while the copy waits its turn ends by itself and installs nothing
    let mut waited = good.to_vec();
    waited.push(("scheduled-wait_exit", "124"));
    let found = problems(&reader(with(&waited)), OLDER, NEWER, true, true).unwrap();
    assert_eq!(
        found,
        ["update: the scheduled run while the copy waited its turn did not end by itself"]
    );
    let mut installed = good.to_vec();
    installed.push(("folders-while-waiting.txt", "159.0.8154.1300\n159.0.8154.1301\ncurrent"));
    let found = problems(&reader(with(&installed)), OLDER, NEWER, true, true).unwrap();
    assert_eq!(
        found,
        ["update: the scheduled run installed while the copy waited its turn"]
    );
}

#[test]
fn test_the_script_runs_the_timers_own_command() {
    assert!(SCRIPT.contains("sed -n 's/^ExecStart=//p' /home/tester/.config/systemd/user/thoron-update.service"));
    assert!(SCRIPT.contains("install-for-this-user"));
    // P3.29: the take-up record before the update, the scheduled run once while it waits and once after
    let wait = SCRIPT.find("seed_take_up take-up-wait").unwrap();
    let waiting_run = SCRIPT.find("run_scheduled scheduled-wait").unwrap();
    let now = SCRIPT.find("seed_take_up take-up-now").unwrap();
    let run = SCRIPT.find("run_scheduled scheduled\n").unwrap();
    assert!(wait < waiting_run && waiting_run < now && now < run);
    assert!(SCRIPT.contains("as_tester cp \"$W/$1\" \"$APP/Update/take-up\""));
    assert!(SCRIPT.contains("cp \"$APP/Update/update.log\" \"$out/update.log\""));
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
    )
    .unwrap();
    assert_eq!(
        found,
        [
            "update: the line never said the copy waits its turn (['Checking'])",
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
    )
    .unwrap();
    assert!(
        found.contains(&"update: the line never asked for a relaunch ([]; tls)".to_string()),
        "{found:?}"
    );
}

#[test]
fn test_the_stand_in_serves_the_release_files_by_name() {
    use std::io::{Read, Write};
    let tmp = Temp::new("stand-in");
    let www = tmp.path().join("www");
    std::fs::create_dir(&www).unwrap();
    std::fs::write(www.join("update.json.sig"), b"SIG").unwrap();
    let log = tmp.path().join("served.txt");
    // the SERVE script's handler on the shared server (over TLS inside the machine, plain here)
    let (served, written) = (www.clone(), log.clone());
    let server = thoron_qa::http::Server::start_handling(0, handling(), move |request, reply| {
        answer(request, reply, &served, &written, &|_| {})
    })
    .unwrap();
    let mut conn = std::net::TcpStream::connect(("127.0.0.1", server.port())).unwrap();
    conn.write_all(
        b"GET /KuchiSofts/thoron/releases/latest/download/update.json.sig HTTP/1.1\r\nHost: github.com\r\n\r\n\
          GET /other/update.json.sig HTTP/1.1\r\nHost: github.com\r\n\r\n\
          GET /KuchiSofts/thoron/releases/latest/download/ HTTP/1.1\r\nHost: github.com\r\n\r\n\
          POST /KuchiSofts/thoron/releases/latest/download/update.json.sig HTTP/1.1\r\nHost: github.com\r\n\r\n",
    )
    .unwrap();
    let mut answered = String::new();
    conn.read_to_string(&mut answered).unwrap();
    let heads: Vec<&str> = answered.split("\r\n\r\n").collect();
    assert!(heads[0].starts_with("HTTP/1.1 200 OK\r\nServer: BaseHTTP/0.6 thoron-qa\r\nDate: "));
    assert!(heads[0]
        .ends_with("\r\nContent-Type: application/octet-stream\r\nContent-Length: 3\r\nCache-Control: no-store"));
    assert!(heads[1].starts_with("SIGHTTP/1.1 404 Not Found\r\n") && heads[1].ends_with("\r\nContent-Length: 0"));
    assert!(heads[2].starts_with("HTTP/1.1 404 Not Found\r\n"));
    // do_GET alone: another method is answered 501, and the connection ends
    assert!(
        heads[3].starts_with("HTTP/1.1 501 Unsupported method ('POST')\r\n"),
        "{answered}"
    );
    assert_eq!(
        std::fs::read_to_string(&log).unwrap(),
        "200 /KuchiSofts/thoron/releases/latest/download/update.json.sig\n404 /other/update.json.sig\n\
         404 /KuchiSofts/thoron/releases/latest/download/\n"
    );
}

#[test]
fn test_the_beats_name_a_folder_as_pythons_str_of_it() {
    let tmp = Temp::new("beat-folders");
    let app = tmp.path().join("app");
    std::fs::create_dir_all(app.join("2.0")).unwrap();
    std::fs::write(app.join("thoron"), b"").unwrap();
    #[cfg(unix)]
    {
        // a byte that is not UTF-8: Python's str has U+DC80 to U+DCFF for it, json.dumps writes \udcXX
        use std::os::unix::ffi::OsStrExt;
        std::fs::create_dir_all(app.join(std::ffi::OsStr::from_bytes(b"1\xff"))).unwrap();
        let folders = app_folders(&app).unwrap();
        assert_eq!(thoron_qa::py::dumps(&json!(folders)), r#"["1\udcff", "2.0"]"#);
    }
    #[cfg(windows)]
    assert_eq!(thoron_qa::py::dumps(&json!(app_folders(&app).unwrap())), r#"["2.0"]"#);
}

/// The update's results of another shape end the check as Python 3.12 ended it (its words recorded).
#[test]
fn test_results_of_another_shape_end_as_python_ended() {
    let ended = |drive: &str| {
        problems(
            &reader(with(&[("drive-update.json", drive)])),
            OLDER,
            NEWER,
            false,
            false,
        )
        .map_err(|e| e.line())
    };
    assert_eq!(
        ended("{\"texts\": 5}"),
        Err("TypeError: 'int' object is not iterable".into())
    );
    assert_eq!(
        ended("{\"texts\": [1]}"),
        Err("TypeError: expected string or bytes-like object, got 'int'".into())
    );
    assert_eq!(
        ended("[1]"),
        Err("AttributeError: 'list' object has no attribute 'get'".into())
    );
}
