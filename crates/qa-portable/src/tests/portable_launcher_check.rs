// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The portable launcher and its update: the offline check's judges (ROADMAP P3.12, P3.11, P4.4): the Python tests of
//! `thoron-qa-portable portable-launcher-check`.

use std::fs;

use thoron_common::sha256;

use super::Temp;
use crate::portable_launcher_check as pl;

// what dumpbin /disasm prints, in short
const PLAIN: &str = "wWinMain:
  0000000140001000: 48 89 5C 24 08     mov         qword ptr [rsp+8],rbx
  0000000140001005: 0F A2              cpuid
  000000014000100A: 0F 01 D0           xgetbv
  000000014000100D: 66 0F 6F 05 00 00  movdqa      xmm0,xmmword ptr [rip]
";
const RUNTIME: &str = "memcpy_avx_ermsb_Intel:
  0000000140002000: C5 FE 6F 02        vmovdqu     ymm0,ymmword ptr [rdx]
memset:
  0000000140003000: C5 F8 77           vzeroupper
";
const OWN_AVX: &str = "HasAvx2:
  0000000140001020: C5 FD 6F 05 00 00   vmovdqa     ymm0,ymmword ptr [rip]
  0000000140001028: C5 F8 77           vzeroupper
";

#[test]
fn test_plain_code_has_none() {
    assert!(pl::avx_found(PLAIN).is_empty());
}

#[test]
fn test_the_runtime_s_checked_routines_are_allowed() {
    assert!(pl::avx_found(&format!("{PLAIN}{RUNTIME}")).is_empty());
    let mut names: Vec<String> = pl::avx_by_function(RUNTIME).into_iter().map(|(n, _)| n).collect();
    names.sort();
    assert_eq!(names, ["memcpy_avx_ermsb_Intel", "memset"]);
}

#[test]
fn test_avx_in_the_launcher_s_own_code_is_found() {
    let found = pl::avx_found(&format!("{PLAIN}{RUNTIME}{OWN_AVX}"));
    assert_eq!(found.len(), 1);
    assert!(found[0].starts_with("HasAvx2: "));
    assert!(found[0].contains("ymm0"));
    assert!(found[0].contains("vzeroupper"));
}

#[test]
fn test_zmm_and_the_two_old_v_instructions() {
    assert!(pl::avx_found("fn:\n  00000001: 0F 00 E0   verr  ax\n").is_empty());
    assert!(pl::avx_found("fn:\n  00000001: 62 F1 7C 48 28 C9   vmovaps zmm1,zmm1\n")[0].contains("zmm1"));
}

// The judges compare with `<version folder>\`, as Windows names a program: these run where paths are Windows'.
#[cfg(windows)]
mod judges {
    use std::path::{Path, PathBuf};

    use crate::portable_launcher_check as pl;

    fn package() -> PathBuf {
        PathBuf::from("C:/x/a folder with spaces & more!/ThoronPortable") // privacy-check: allow
    }

    fn found(version: &str) -> pl::Started {
        pl::Started {
            executable_path: Some(
                package()
                    .join("Application")
                    .join(version)
                    .join("thoron.exe")
                    .display()
                    .to_string(),
            ),
            profile_path: Some(package().join("User Data").join("Default").display().to_string()),
            ..pl::Started::default()
        }
    }

    #[test]
    fn test_the_named_version_with_the_package_profile() {
        assert!(pl::started_problems("start", &found(pl::OLDER), &package(), pl::OLDER).is_empty());
    }

    #[test]
    fn test_the_browser_s_backslashes_match_a_folder_given_with_forward_slashes() {
        // chrome://version names the paths with backslashes; --work may be given as C:/...
        let shown = pl::Started {
            executable_path: Some(format!(
                "C:\\x\\a folder with spaces & more!\\ThoronPortable\\Application\\{}\\thoron.exe", // privacy-check: allow
                pl::OLDER
            )),
            profile_path: Some("C:\\x\\a folder with spaces & more!\\ThoronPortable\\User Data\\Default".into()), // privacy-check: allow
            ..pl::Started::default()
        };
        assert!(pl::started_problems("start", &shown, &package(), pl::OLDER).is_empty());
    }

    #[test]
    fn test_another_version_or_profile_is_named() {
        assert_eq!(
            pl::started_problems("update", &found(pl::OLDER), &package(), pl::NEWER).len(),
            1
        );
        let other = pl::Started {
            profile_path: Some("C:/somewhere/User Data/Default".into()), // privacy-check: allow
            ..found(pl::OLDER)
        };
        assert_eq!(pl::started_problems("start", &other, &package(), pl::OLDER).len(), 1);
        assert_eq!(
            pl::started_problems("start", &pl::Started::default(), &package(), pl::OLDER).len(),
            2
        );
    }

    #[test]
    fn test_a_drive_root() {
        let root = Path::new("C:\\");
        let found = pl::Started {
            executable_path: Some("C:\\Application\\158.0.8127.3010\\thoron.exe".into()), // privacy-check: allow
            profile_path: Some("C:\\User Data\\Default".into()),                          // privacy-check: allow
            ..pl::Started::default()
        };
        assert!(pl::started_problems("update", &found, root, pl::NEWER).is_empty());
    }
}

#[test]
fn test_status() {
    let text = "current: 158.0.8127.3010\nprevious: 158.0.8127.3000\nmode: auto\n";
    assert!(pl::status_problems(text, pl::NEWER, pl::OLDER).is_empty());
    assert_eq!(pl::status_problems(text, pl::OLDER, pl::NEWER).len(), 1);
}

#[test]
fn test_the_list_the_updater_checks() {
    let tmp = Temp::new("files-list");
    let root = tmp.path();
    fs::create_dir(root.join("158.0.8127.3010")).unwrap();
    fs::write(root.join("thoron.exe"), b"program").unwrap();
    fs::write(root.join("158.0.8127.3010").join("chrome.dll"), b"library").unwrap();
    let listing = pl::files_list(root).unwrap();
    let paths: Vec<&str> = listing.iter().map(|f| f.path.as_str()).collect();
    assert_eq!(paths, ["158.0.8127.3010/chrome.dll", "thoron.exe"]);
    assert_eq!(listing[1].size, 7);
    assert_eq!(listing[1].sha256, sha256::hex(&sha256::digest(b"program")));
    assert!(pl::files_json(&listing).starts_with("[{\"path\": \"158.0.8127.3010/chrome.dll\", \"size\": 7, "));
}

#[test]
fn test_links_are_the_same_files() {
    let tmp = Temp::new("link-tree");
    let (source, target) = (tmp.path().join("a"), tmp.path().join("b"));
    fs::create_dir_all(source.join("x")).unwrap();
    fs::write(source.join("x").join("f"), b"data").unwrap();
    pl::link_tree(&source, &target).unwrap();
    assert_eq!(fs::read(target.join("x").join("f")).unwrap(), b"data");
    fs::write(source.join("x").join("f"), b"more").unwrap(); // one file under two names
    assert_eq!(fs::read(target.join("x").join("f")).unwrap(), b"more");
}
