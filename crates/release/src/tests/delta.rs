// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! Tests of the delta packages. The Zucchini tool is not needed: patches are made by a stand-in that copies the
//! newer file (as a patch it is "too big" or "small" as each test wants), and the real tool's round trip runs only
//! when THORON_TEST_ZUCCHINI names a zucchini.exe.

use std::fs;
use std::path::{Path, PathBuf};

use super::support::{put, Temp};
use crate::delta as dl;
use crate::zip;
use thoron_common::pyjson::{self, Value};

const OLD: &str = "158.0.8127.3000";
const NEW: &str = "158.0.8127.3010";

fn folder(tmp: &Temp, name: &str, version: &str, contents: &[(&str, &[u8])]) -> PathBuf {
    let root = tmp.join(name);
    for (path, data) in contents {
        put(&root.join(path.replace("<v>", version)), data);
    }
    root
}

#[test]
fn test_the_version_folder_is_matched_to_the_newer_one() {
    assert_eq!(
        dl::older_path(&format!("{NEW}/chrome.dll"), OLD, NEW),
        format!("{OLD}/chrome.dll")
    );
    assert_eq!(dl::older_path("thoron.exe", OLD, NEW), "thoron.exe");
    assert_eq!(dl::older_path(&format!("{NEW}x/a"), OLD, NEW), format!("{NEW}x/a"));
}

#[test]
fn test_each_file_is_same_patched_or_whole() {
    let tmp = Temp::new("delta");
    let old = folder(
        &tmp,
        "old",
        OLD,
        &[
            ("thoron.exe", b"launcher"),
            ("<v>/chrome.dll", &[b'a'; 1000]),
            ("<v>/gone.dat", b"gone"),
        ],
    );
    let new = folder(
        &tmp,
        "new",
        NEW,
        &[
            ("thoron.exe", b"launcher"),
            ("<v>/chrome.dll", &[b'b'; 1000]),
            ("<v>/new.dat", b"new"),
            ("<v>/big.dat", &[b'c'; 100]),
        ],
    );
    fs::write(old.join(OLD).join("big.dat"), [b'd'; 100]).unwrap();
    // a small patch for chrome.dll, a big one for the rest
    let mut gen = |_: &Path, b: &Path, patch: &Path| {
        let size = if b.file_name().unwrap() == "chrome.dll" { 10 } else { 99 };
        fs::write(patch, vec![b'p'; size]).unwrap();
        Ok(true)
    };
    let (entries, _) = dl::plan(&old, &new, &mut gen, tmp.path(), dl::MOST_PATCH_SHARE).unwrap();
    let mut how: Vec<(String, String)> = entries.iter().map(|e| (e.path.clone(), e.how.clone())).collect();
    how.sort();
    let mut want = vec![
        ("thoron.exe".to_string(), "same".to_string()),
        (format!("{NEW}/chrome.dll"), "patch".into()),
        (format!("{NEW}/new.dat"), "whole".into()),
        (format!("{NEW}/big.dat"), "whole".into()),
    ];
    want.sort();
    assert_eq!(how, want);
    let same = entries.iter().find(|e| e.how == "same").unwrap();
    assert_eq!(same.from_path.as_deref(), Some("thoron.exe"));
    let patch = entries.iter().find(|e| e.how == "patch").unwrap();
    assert_eq!(patch.from_path, Some(format!("{OLD}/chrome.dll")));
    assert_eq!(
        patch.from_sha256,
        Some(dl::sha256_of(&old.join(OLD).join("chrome.dll")).unwrap())
    );
    assert_eq!(patch.sha256, dl::sha256_of(&new.join(NEW).join("chrome.dll")).unwrap());
}

#[test]
fn test_the_delta_is_reproducible_and_holds_what_its_list_says() {
    let tmp = Temp::new("delta");
    let old = folder(
        &tmp,
        "old",
        OLD,
        &[("thoron.exe", b"launcher"), ("<v>/chrome.dll", &[b'a'; 1000])],
    );
    let new = folder(
        &tmp,
        "new",
        NEW,
        &[
            ("thoron.exe", b"launcher"),
            ("<v>/chrome.dll", &[b'b'; 1000]),
            ("<v>/new.dat", b"new"),
        ],
    );
    let mut gen = |_: &Path, _: &Path, patch: &Path| {
        fs::write(patch, [b'p'; 10]).unwrap();
        Ok(true)
    };
    let mut outs = Vec::new();
    for n in 0..2 {
        let (entries, stored) = dl::plan(&old, &new, &mut gen, tmp.path(), dl::MOST_PATCH_SHARE).unwrap();
        let out = tmp.join(&format!("d{n}.delta"));
        dl::write(&out, &entries, &stored, OLD, NEW, dl::EPOCH).unwrap();
        outs.push(fs::read(&out).unwrap());
    }
    assert_eq!(outs[0], outs[1]);
    let mut z = zip::open(&tmp.join("d0.delta")).unwrap();
    let info = z.getinfo("delta.json").unwrap().clone();
    let data = pyjson::loads(&String::from_utf8(z.read(&info, None).unwrap()).unwrap()).unwrap();
    assert_eq!(
        (data.get("format"), data.get("from"), data.get("to")),
        (Some(&Value::int(1)), Some(&Value::str(OLD)), Some(&Value::str(NEW)))
    );
    let mut names: Vec<String> = z.infos.iter().map(|i| i.filename.clone()).collect();
    names.sort();
    assert_eq!(names, vec!["delta.json", "patch/0", "whole/1"]);
}

#[test]
fn test_two_folders_of_one_version_are_refused() {
    let tmp = Temp::new("delta");
    let a = folder(&tmp, "a", NEW, &[("<v>/x", b"1")]);
    let b = folder(&tmp, "b", NEW, &[("<v>/x", b"2")]);
    let mut tool = |_: &[String]| -> Result<i64, String> { panic!("the tool is not run") };
    assert!(dl::make(&a, &b, Path::new("zucchini.exe"), &tmp.join("x.delta"), None, &mut tool).is_err());
}

#[test]
fn test_a_real_round_trip_gives_the_newer_files() {
    // only where THORON_TEST_ZUCCHINI names a zucchini.exe
    let Some(zucchini) = std::env::var_os("THORON_TEST_ZUCCHINI") else {
        return;
    };
    let tmp = Temp::new("delta");
    let counted: Vec<u8> = (0..=255u8).collect::<Vec<u8>>().repeat(64);
    let mut changed: Vec<u8> = (0..=255u8).collect::<Vec<u8>>().repeat(63);
    changed.extend([0u8; 256]);
    let old = folder(
        &tmp,
        "old",
        OLD,
        &[("thoron.exe", &counted), ("<v>/x.bin", &[0u8; 4096])],
    );
    let new = folder(
        &tmp,
        "new",
        NEW,
        &[
            ("thoron.exe", &changed),
            ("<v>/x.bin", &[0u8; 4096]),
            ("<v>/y.bin", b"new"),
        ],
    );
    let report = dl::make(
        &old,
        &new,
        Path::new(&zucchini),
        &tmp.join("r.delta"),
        Some(tmp.path()),
        &mut dl::real_tool,
    )
    .unwrap();
    assert_eq!(report.files, 3);
    assert_eq!(report.same, 1);
}

#[test]
fn test_a_version_folder_may_use_digits_of_any_script() {
    // Python's `\d` takes every decimal digit: a folder named so is a version folder there too
    assert!(crate::delta::is_version("\u{661}.0.0.1"));
    assert!(crate::delta::is_version("158.0.8127.3000"));
    assert!(!crate::delta::is_version("158.0.8127"));
    assert!(!crate::delta::is_version("158.0.8127.x"));
    assert_eq!(
        crate::delta::version_of(&["\u{661}.0.0.1/a".to_string()]).unwrap(),
        "\u{661}.0.0.1"
    );
}

/// What a delta holds is read back from its own list, for the notes of a release made of several folders.
#[test]
fn test_what_a_delta_holds_is_read_back_from_its_list() {
    let tmp = Temp::new("dl-report");
    let written = |name: &str, files: &str| {
        let path = tmp.join(name);
        let listing = format!("{{\"from\": \"{OLD}\", \"to\": \"{NEW}\", \"files\": [{files}]}}");
        let mut z = zip::Writer::create(&path, false).unwrap();
        z.writestr(
            zip::ZipInfo::new("delta.json", [1980, 1, 1, 0, 0, 0]).unwrap(),
            listing.as_bytes(),
        )
        .unwrap();
        z.close().unwrap();
        path
    };
    let entry =
        |path: &str, how: &str, size: i64| format!("{{\"path\": \"{path}\", \"how\": \"{how}\", \"size\": {size}}}");
    // one file of each kind: the same, patched, and carried whole
    let delta = written(
        "each.delta",
        &[entry("a", "same", 5), entry("b", "patch", 7), entry("c", "whole", 11)].join(", "),
    );
    let report = dl::report_of(&delta).unwrap();
    assert_eq!((report.from.as_str(), report.to.as_str()), (OLD, NEW));
    assert_eq!((report.files, report.same, report.patch, report.whole), (3, 1, 1, 1));
    assert_eq!(report.new_bytes, 23);
    assert_eq!(report.delta_bytes, fs::metadata(&delta).unwrap().len());
    // a file made in a way this tool does not know: the delta is not counted as something else
    let unknown = written(
        "unknown.delta",
        &[entry("a", "same", 5), entry("b", "copied", 7)].join(", "),
    );
    let error = dl::report_of(&unknown).unwrap_err();
    assert!(
        error
            .0
            .contains("delta.json: a file is made in a way that is not known (copied)"),
        "{}",
        error.0
    );
    // sizes that are more than a number holds stop at the largest, they do not wrap around
    let huge = written(
        "huge.delta",
        &[
            entry("a", "whole", i64::MAX),
            entry("b", "whole", i64::MAX),
            entry("c", "whole", i64::MAX),
        ]
        .join(", "),
    );
    assert_eq!(dl::report_of(&huge).unwrap().new_bytes, u64::MAX);
}

#[test]
fn test_a_delta_json_without_its_files_is_an_error() {
    // Python's data["files"] raised: a delta.json without the list is never "nothing to check"
    let tmp = Temp::new("dl-nofiles");
    for (name, listing, says) in [
        ("a.delta", "{}", "KeyError: 'files'"),
        ("b.delta", "{\"files\": 3}", "files is not a list"),
        ("c.delta", "{\"files\": [{\"how\": \"whole\"}]}", "KeyError: 'path'"),
        (
            "d.delta",
            "{\"files\": [{\"path\": 1}]}",
            "the path of a file is not text",
        ),
    ] {
        let path = tmp.join(name);
        let mut z = zip::Writer::create(&path, false).unwrap();
        z.writestr(
            zip::ZipInfo::new("delta.json", [1980, 1, 1, 0, 0, 0]).unwrap(),
            listing.as_bytes(),
        )
        .unwrap();
        z.close().unwrap();
        let mut tool = |_: &[String]| Ok(0);
        let error =
            dl::apply_with_tool(&path, &tmp.join("old"), &tmp.join("into"), Path::new("z"), &mut tool).unwrap_err();
        assert!(error.0.contains(says), "{name}: {}", error.0);
    }
}

#[test]
fn test_the_status_of_a_crashed_program_as_python_gives_it() {
    let crashed = crate::run::Done {
        code: Some(0xC000_0005_u32 as i32),
        stdout: Vec::new(),
        stderr: Vec::new(),
    };
    if cfg!(windows) {
        assert_eq!(crashed.returncode(), 3221225477);
    }
    #[cfg(unix)]
    {
        let status = std::process::Command::new("sh")
            .args(["-c", "kill -9 $$"])
            .status()
            .unwrap();
        assert_eq!(crate::run::status_code(status), Some(-9));
        let done = crate::run::Done {
            code: crate::run::status_code(status),
            stdout: Vec::new(),
            stderr: Vec::new(),
        };
        assert_eq!(done.returncode(), -9);
    }
}

#[test]
fn test_a_link_or_junction_is_refused() {
    // THREAT_MODEL U9: delta building refuses links and junctions inside a version folder.
    let tmp = Temp::new("delta-link");
    let root = folder(&tmp, "old", OLD, &[("thoron.exe", b"launcher")]);
    let outside = tmp.join("outside");
    put(&outside.join("secret.dat"), b"outside");
    let mut checked = 0;

    let file_link = root.join("link.exe");
    #[cfg(windows)]
    let made_file = std::os::windows::fs::symlink_file(outside.join("secret.dat"), &file_link).is_ok();
    #[cfg(unix)]
    let made_file = std::os::unix::fs::symlink(outside.join("secret.dat"), &file_link).is_ok();
    if made_file {
        checked += 1;
        let err = dl::files(&root).unwrap_err();
        assert!(err.0.contains("is a link"), "{}", err.0);
        let _ = fs::remove_file(&file_link);
    }

    let dir_link = root.join("sub");
    #[cfg(windows)]
    let made_dir = std::process::Command::new("cmd")
        .args(["/c", "mklink", "/J"])
        .arg(&dir_link)
        .arg(&outside)
        .output()
        .is_ok_and(|out| out.status.success());
    #[cfg(unix)]
    let made_dir = std::os::unix::fs::symlink(&outside, &dir_link).is_ok();
    if made_dir {
        checked += 1;
        let err = dl::files(&root).unwrap_err();
        let _ = fs::remove_dir(&dir_link).or_else(|_| fs::remove_file(&dir_link));
        assert!(err.0.contains("is a link"), "{}", err.0);
    }

    assert!(checked > 0, "expected at least one link or junction check to run");
}
