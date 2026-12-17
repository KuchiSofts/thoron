// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The Windows portable package (ROADMAP P2.8, P3.12), tried with stand-ins for the programs: the first bytes of a
//! Windows program are all the audit reads. (The launcher's own tests, which start a built thoron_launcher.exe,
//! are in launcher_run.rs.)

use std::fs::{self, File, FileTimes};
use std::path::{Path, PathBuf};
use std::time::{Duration, UNIX_EPOCH};

use super::support::{arg, copytree, put, run, Temp};
use crate::portable as po;
use crate::zip::{self, ZipInfo};
use crate::{package_audit, py};

const VERSION: &str = "158.0.8127.3010";
const OLDER: &str = "158.0.8127.3000";

fn browser_files() -> Vec<(String, Vec<u8>)> {
    vec![
        ("thoron.exe".into(), b"program".to_vec()),
        ("chrome_proxy.exe".into(), b"proxy".to_vec()),
        (format!("{VERSION}/chrome.dll"), b"dll".repeat(5000)),
        (format!("{VERSION}/{VERSION}.manifest"), b"<assembly/>".to_vec()),
        (format!("{VERSION}/resources.pak"), b"pak".to_vec()),
        (format!("{VERSION}/Locales/en-US.pak"), b"en".to_vec()),
        (format!("{VERSION}/Locales/de.pak"), b"de".to_vec()),
    ]
}

fn with(more: &[(&str, &[u8])]) -> Vec<(String, Vec<u8>)> {
    let mut files = browser_files();
    for (name, data) in more {
        files.retain(|(n, _)| n != name);
        files.push((name.to_string(), data.to_vec()));
    }
    files
}

/// The headers of a Windows program, as much as the audit reads, and nothing that runs.
pub fn program(subsystem: u16, machine: u16, magic: u16, flags: u16, tail: &[u8]) -> Vec<u8> {
    let at = 0x80usize;
    let mut head = vec![0u8; at + 24 + 240];
    head[..2].copy_from_slice(b"MZ");
    head[0x3C..0x40].copy_from_slice(&(at as u32).to_le_bytes());
    head[at..at + 4].copy_from_slice(b"PE\0\0");
    head[at + 4..at + 6].copy_from_slice(&machine.to_le_bytes());
    head[at + 22..at + 24].copy_from_slice(&flags.to_le_bytes());
    head[at + 24..at + 26].copy_from_slice(&magic.to_le_bytes());
    head[at + 24 + 68..at + 24 + 70].copy_from_slice(&subsystem.to_le_bytes());
    head.extend(tail);
    head
}

fn launcher() -> Vec<u8> {
    program(2, 0x8664, 0x20B, 0x22, b"launcher") // a window program
}

fn updater() -> Vec<u8> {
    program(3, 0x8664, 0x20B, 0x22, b"updater") // a console program
}

fn browser(root: &Path, files: &[(String, Vec<u8>)], reverse: bool) -> PathBuf {
    let mut order: Vec<&(String, Vec<u8>)> = files.iter().collect();
    order.sort_by(|a, b| a.0.cmp(&b.0));
    if reverse {
        order.reverse();
    }
    for (name, data) in order {
        put(&root.join(name), data);
    }
    root.to_path_buf()
}

/// The launcher and the updater as the build writes them into its out dir.
fn parts(root: &Path, launcher: &[u8], updater: &[u8]) -> (PathBuf, PathBuf) {
    fs::create_dir_all(root).unwrap();
    fs::write(root.join(po::BUILT_LAUNCHER), launcher).unwrap();
    fs::write(root.join(po::UPDATER), updater).unwrap();
    (root.join(po::BUILT_LAUNCHER), root.join(po::UPDATER))
}

#[test]
fn test_a_window_program_and_a_console_program() {
    assert_eq!(
        po::program_problems(Some(&launcher()), "Thoron.exe", true, po::MACHINE_X64),
        Vec::<String>::new()
    );
    assert_eq!(
        po::program_problems(Some(&updater()), "thoron_update.exe", false, po::MACHINE_X64),
        Vec::<String>::new()
    );
    assert_eq!(
        po::program_problems(Some(&updater()), "Thoron.exe", true, po::MACHINE_X64),
        vec!["Thoron.exe must be a window program (subsystem 2, no console window), not subsystem 3"]
    );
}

#[test]
fn test_what_is_not_an_x64_program() {
    let mut moved = launcher();
    let len = moved.len() as u32 + 10;
    moved[0x3C..0x40].copy_from_slice(&len.to_le_bytes());
    let mut no_signature = launcher();
    no_signature[0x80..0x84].copy_from_slice(b"NE\0\0");
    let mut short = b"MZ".to_vec();
    short.extend([0u8; 10]);
    let cases: Vec<(&str, Option<Vec<u8>>)> = vec![
        ("x is missing", None),
        ("no MZ header", Some(b"#!/bin/sh\n".repeat(10))),
        ("no MZ header", Some(short)), // cut short
        ("no PE header", Some(moved)),
        ("no PE header", Some(no_signature)),
        (
            "not a program for x64 (machine 0x014c)",
            Some(program(2, 0x14C, 0x20B, 0x22, b"")),
        ), // 32-bit x86
        (
            "not a program for x64 (machine 0xaa64)",
            Some(program(2, 0xAA64, 0x20B, 0x22, b"")),
        ), // ARM64
        (
            "not a program for x64 (machine 0x8664)",
            Some(program(2, 0x8664, 0x10B, 0x22, b"")),
        ), // a PE32 header
        ("a library", Some(program(2, 0x8664, 0x20B, 0x2022, b""))),
        ("cannot be run", Some(program(2, 0x8664, 0x20B, 0x0020, b""))),
    ];
    for (want, head) in cases {
        let found = po::program_problems(head.as_deref(), "x", false, po::MACHINE_X64);
        assert!(found.iter().any(|p| p.contains(want)), "{want}: {found:?}");
    }
}

#[test]
fn test_the_parts() {
    let tmp = Temp::new("portable");
    let (l, u) = parts(tmp.path(), &launcher(), &updater());
    assert_eq!(po::parts_problems(&l, &u, None).unwrap(), Vec::<String>::new());
    assert_eq!(
        po::parts_problems(&u, &l, None).unwrap(),
        vec![
            "the launcher thoron_update.exe must be a window program (subsystem 2, no console window), not subsystem 3"
        ]
    );
    assert_eq!(
        po::parts_problems(&tmp.join("nowhere.exe"), &u, None).unwrap(),
        vec!["the launcher nowhere.exe is missing"]
    );
}

#[test]
fn test_the_readme() {
    for variant in po::VARIANTS {
        let text = po::readme_text(VERSION, variant);
        assert!(text.is_ascii());
        assert_eq!(text.matches('\n').count(), text.matches("\r\n").count());
        let flat_all = text.replace("\r\n  ", " ").replace("\r\n", " ");
        for part in [
            "Start Thoron.exe.",
            "Application",
            "User Data",
            VERSION,
            variant,
            "no console window",
            "passwords",
            "updates itself from its About page",
            "except User Data",
            "delete",
            "write-protected",
        ] {
            assert!(flat_all.contains(part), "{variant}: {part}");
        }
        // the advice for a processor that cannot run it fits the package's own kind of computer
        let flat = text.replace("\r\n  ", " ");
        if variant.starts_with("win-arm64-") {
            assert!(flat.contains("On an x64 PC, use an x64 package."));
            assert!(!flat.contains("win-x64-sse4"));
        } else {
            assert!(flat.contains("The win-x64-sse4 package runs on older processors."));
        }
        assert!(!text.contains(".cmd"));
        assert!(text.split("\r\n").map(str::len).max().unwrap() < 79);
    }
    assert!(po::readme_text(VERSION, "win-x64-avx2").contains("AVX2"));
    assert!(po::readme_text(VERSION, "win-x64-sse4").contains("older processors"));
}

/// A build's folders: its Chrome-bin, its launcher and updater, and where the package goes.
struct Setup {
    tmp: Temp,
    src: PathBuf,
    launcher: PathBuf,
    updater: PathBuf,
    dist: PathBuf,
}

impl Setup {
    fn new() -> Setup {
        let tmp = Temp::new("portable");
        let src = browser(&tmp.join("Chrome-bin"), &browser_files(), false);
        let (launcher, updater) = parts(&tmp.join("out"), &launcher(), &updater());
        let dist = tmp.join("dist");
        Setup {
            tmp,
            src,
            launcher,
            updater,
            dist,
        }
    }

    fn build(&self, variant: &str) -> Result<po::Made, po::PortableError> {
        po::build(
            &self.src,
            &self.dist,
            variant,
            &self.launcher,
            &self.updater,
            po::EPOCH,
            true,
        )
    }

    fn build_from(&self, src: &Path, dist: &Path, launcher: &Path, updater: &Path) -> po::Made {
        po::build(src, dist, "win-x64-avx2", launcher, updater, po::EPOCH, true).unwrap()
    }

    fn refused(
        &self,
        want: &str,
        files: Option<Vec<(String, Vec<u8>)>>,
        variant: &str,
        launcher: &[u8],
        updater: &[u8],
    ) {
        let bad = self.tmp.join("bad");
        let _ = fs::remove_dir_all(&bad);
        let src = match files {
            Some(files) => browser(&bad.join("Chrome-bin"), &files, false),
            None => self.src.clone(),
        };
        let (l, u) = parts(&bad.join("out"), launcher, updater);
        let raised = po::build(&src, &self.dist, variant, &l, &u, po::EPOCH, true).unwrap_err();
        assert!(raised.0.contains(want), "{want}: {}", raised.0);
        assert!(
            !(self.dist.exists() && fs::read_dir(&self.dist).unwrap().next().is_some()),
            "nothing may be written"
        );
    }

    fn refused_files(&self, want: &str, files: Vec<(String, Vec<u8>)>) {
        self.refused(want, Some(files), "win-x64-avx2", &launcher(), &updater());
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

fn mtimes(folder: &Path) -> Vec<u64> {
    let mut out = Vec::new();
    for name in po::files(folder).unwrap() {
        let modified = fs::metadata(folder.join(name)).unwrap().modified().unwrap();
        out.push(modified.duration_since(UNIX_EPOCH).unwrap().as_secs());
    }
    out.sort();
    out.dedup();
    out
}

#[test]
fn test_the_package() {
    let s = Setup::new();
    let made = s.build("win-x64-avx2").unwrap();
    let package = s.dist.join("ThoronPortable");
    assert_eq!(made.package, package);
    assert_eq!(made.version, VERSION);
    assert_eq!(
        names_in(&package),
        vec!["Application", "README.txt", "Thoron.exe", "variant"]
    );
    assert_eq!(names_in(&package.join("Application")), vec![VERSION, "current"]);
    assert_eq!(fs::read(package.join("Thoron.exe")).unwrap(), launcher());
    assert_eq!(
        fs::read(package.join("Application").join(VERSION).join("thoron_update.exe")).unwrap(),
        updater()
    );
    assert_eq!(
        fs::read(package.join("Application").join("current")).unwrap(),
        format!("{VERSION}\n").into_bytes()
    );
    assert_eq!(fs::read(package.join("variant")).unwrap(), b"win-x64-avx2\n");
    assert_eq!(
        fs::read(package.join("README.txt")).unwrap(),
        po::readme_text(VERSION, "win-x64-avx2").into_bytes()
    );
    for (name, data) in browser_files() {
        assert_eq!(
            fs::read(package.join("Application").join(VERSION).join(name)).unwrap(),
            data
        );
    }
    assert_eq!(made.files, browser_files().len() + 5);
    assert_eq!(made.files, po::files(&package).unwrap().len());
    assert_eq!(
        made.zip,
        Some(s.dist.join(format!("thoron-{VERSION}-win-x64-avx2-portable.zip")))
    );
    assert_eq!(mtimes(&package), vec![po::EPOCH as u64]);
    assert!(!package.join("User Data").exists());
    assert_eq!(names_in(&s.src), vec![VERSION, "chrome_proxy.exe", "thoron.exe"]);
}

#[test]
fn test_the_sse4_package() {
    let s = Setup::new();
    let made = s.build("win-x64-sse4").unwrap();
    assert_eq!(fs::read(made.package.join("variant")).unwrap(), b"win-x64-sse4\n");
    let archive = made.zip.unwrap();
    assert_eq!(
        archive.file_name().unwrap().to_string_lossy(),
        format!("thoron-{VERSION}-win-x64-sse4-portable.zip")
    );
    assert_eq!(po::audit(&archive, None).unwrap(), Vec::<String>::new());
}

#[test]
fn test_the_package_passes_the_audits() {
    let s = Setup::new();
    let made = s.build("win-x64-avx2").unwrap();
    let package = made.package.clone();
    let archive = made.zip.unwrap();
    assert_eq!(po::audit(&package, None).unwrap(), Vec::<String>::new());
    assert_eq!(po::audit(&package, Some("win-x64-avx2")).unwrap(), Vec::<String>::new());
    assert_eq!(po::audit(&archive, None).unwrap(), Vec::<String>::new());
    let version_folder = arg(&package.join("Application").join(VERSION));
    let (code, said, _) = run(package_audit::main, &["--dir", &version_folder, "--platform", "win"]);
    assert_eq!(code, 0);
    assert!(said.contains("package audit: OK"));
    let mut both = String::new();
    for target in [&package, &archive] {
        let (code, said, _) = run(po::main, &["audit", "--package", &arg(target)]);
        assert_eq!(code, 0);
        both.push_str(&said);
    }
    assert_eq!(both.matches("portable audit: OK").count(), 2);
}

#[test]
fn test_the_zip_holds_the_package_in_one_folder_in_a_stable_order() {
    let s = Setup::new();
    let made = s.build("win-x64-avx2").unwrap();
    let mut z = zip::open(made.zip.as_ref().unwrap()).unwrap();
    let infos = z.infos.clone();
    assert_eq!(z.testzip().unwrap(), None);
    let dll = z
        .getinfo(&format!("ThoronPortable/Application/{VERSION}/{VERSION}/chrome.dll"))
        .unwrap()
        .clone();
    assert_eq!(z.read(&dll, None).unwrap(), b"dll".repeat(5000));
    let exe = z.getinfo("ThoronPortable/Thoron.exe").unwrap().clone();
    assert_eq!(z.read(&exe, None).unwrap(), launcher());
    let names: Vec<String> = infos.iter().map(|i| i.filename.clone()).collect();
    let mut sorted = names.clone();
    sorted.sort();
    assert_eq!(names, sorted);
    let want: Vec<String> = po::files(&made.package)
        .unwrap()
        .iter()
        .map(|n| format!("ThoronPortable/{n}"))
        .collect();
    assert_eq!(names, want);
    assert_eq!(
        names[names.len() - 4..].to_vec(),
        vec![
            "ThoronPortable/Application/current",
            "ThoronPortable/README.txt",
            "ThoronPortable/Thoron.exe",
            "ThoronPortable/variant"
        ]
    );
    assert!(infos.iter().all(|i| i.date_time == [1980, 1, 1, 0, 0, 0]));
    assert!(infos.iter().all(|i| (
        i.create_system,
        i.external_attr,
        i.comment.is_empty(),
        i.extra.is_empty()
    ) == (0, 0x20, true, true)));
    assert!(!names.iter().any(|n| n.ends_with('/') || n.contains("User Data")));
}

fn set_time(path: &Path, seconds: u64) {
    let at = UNIX_EPOCH + Duration::from_secs(seconds);
    if let Ok(file) = File::options().write(true).open(path) {
        let _ = file.set_times(FileTimes::new().set_accessed(at).set_modified(at));
    }
}

#[test]
fn test_the_same_files_give_the_same_zip() {
    let s = Setup::new();
    let first = s.build("win-x64-avx2").unwrap().zip.unwrap();
    let again = browser(&s.tmp.join("later").join("Chrome-bin"), &browser_files(), true);
    let (l, u) = parts(&s.tmp.join("later").join("out"), &launcher(), &updater());
    for name in po::files(&again).unwrap() {
        set_time(&again.join(name), 1_900_000_000); // built at another time, written in another order
    }
    set_time(&l, 1_900_000_000);
    set_time(&u, 1_900_000_000);
    let second = s.build_from(&again, &s.tmp.join("dist2"), &l, &u).zip.unwrap();
    assert!(fs::read(&first).unwrap() == fs::read(&second).unwrap());
    let first_sha = po::sha256_of(&first).unwrap();
    let other_browser = browser(
        &s.tmp.join("b").join("Chrome-bin"),
        &with(&[("thoron.exe", b"x")]),
        false,
    );
    let made = s.build_from(&other_browser, &s.tmp.join("dist-browser"), &s.launcher, &s.updater);
    assert_ne!(first_sha, po::sha256_of(&made.zip.unwrap()).unwrap());
    let (l, u) = parts(&s.tmp.join("l"), &program(2, 0x8664, 0x20B, 0x22, b"other"), &updater());
    let made = s.build_from(&s.src, &s.tmp.join("dist-launcher"), &l, &u);
    assert_ne!(first_sha, po::sha256_of(&made.zip.unwrap()).unwrap());
    let (l, u) = parts(
        &s.tmp.join("u"),
        &launcher(),
        &program(3, 0x8664, 0x20B, 0x22, b"other"),
    );
    let made = s.build_from(&s.src, &s.tmp.join("dist-updater"), &l, &u);
    assert_ne!(first_sha, po::sha256_of(&made.zip.unwrap()).unwrap());
}

#[test]
fn test_the_time_can_be_set_and_not_before_1980() {
    let s = Setup::new();
    // 2026-01-01 00:00:00 UTC
    let made = po::build(
        &s.src,
        &s.dist,
        "win-x64-avx2",
        &s.launcher,
        &s.updater,
        1_767_225_600,
        true,
    )
    .unwrap();
    let z = zip::open(&made.zip.unwrap()).unwrap();
    assert!(z.infos.iter().all(|i| i.date_time == [2026, 1, 1, 0, 0, 0]));
    assert!(po::build(
        &s.src,
        &s.tmp.join("dist2"),
        "win-x64-avx2",
        &s.launcher,
        &s.updater,
        0,
        true
    )
    .is_err());
}

#[test]
fn test_a_folder_that_fails_the_package_audit_is_refused() {
    let s = Setup::new();
    s.refused_files(
        "Widevine",
        with(&[(&format!("{VERSION}/WidevineCdm/widevinecdm.dll"), b"x")]),
    );
}

#[test]
fn test_a_name_after_thorium_is_refused() {
    let s = Setup::new();
    s.refused_files("Thorium", with(&[(&format!("{VERSION}/thorium.ico"), b"x")]));
}

#[test]
fn test_the_program_must_be_at_the_top() {
    let s = Setup::new();
    let files = browser_files()
        .into_iter()
        .map(|(n, d)| (if n == "thoron.exe" { format!("bin/{n}") } else { n }, d))
        .collect();
    s.refused_files("not at the top", files);
}

#[test]
fn test_a_manifest_of_another_version_is_refused() {
    // what an out folder used for one release after the other leaves in the browser folder
    let s = Setup::new();
    s.refused_files(
        &format!(
            "{VERSION}/157.0.1.2.manifest is the manifest of another version (157.0.1.2; this build is {VERSION})"
        ),
        with(&[(&format!("{VERSION}/157.0.1.2.manifest"), b"x")]),
    );
}

#[test]
fn test_one_version_folder() {
    let s = Setup::new();
    s.refused_files("one version folder", with(&[("157.0.1.2/chrome.dll", b"x")]));
    s.refused_files("one version folder", vec![("thoron.exe".into(), b"x".to_vec())]);
    s.refused_files(
        "chrome.dll is missing",
        vec![
            ("thoron.exe".into(), b"x".to_vec()),
            (format!("{VERSION}/resources.pak"), b"x".to_vec()),
        ],
    );
}

#[test]
fn test_profile_data_and_leftovers_are_refused() {
    let s = Setup::new();
    for name in [
        "User Data/Default/Preferences".to_string(),
        "User Data/Local State".into(),
        format!("{VERSION}/debug.log"),
        "new_thoron.exe".into(),
        format!("{VERSION}/Crashpad/reports/a.dmp"),
        "Login Data".into(),
        "lockfile".into(),
    ] {
        s.refused_files("profile data or a leftover", with(&[(&name, b"x")]));
    }
}

#[test]
fn test_a_browser_folder_that_already_holds_an_updater_is_refused() {
    let s = Setup::new();
    s.refused_files(
        "already holds thoron_update.exe",
        with(&[("thoron_update.exe", &updater())]),
    );
}

#[test]
fn test_a_link_is_refused() {
    let s = Setup::new();
    #[cfg(windows)]
    let made = std::os::windows::fs::symlink_file(s.src.join("thoron.exe"), s.src.join("link.exe"));
    #[cfg(unix)]
    let made = std::os::unix::fs::symlink(s.src.join("thoron.exe"), s.src.join("link.exe"));
    if made.is_err() {
        return; // links cannot be made here
    }
    s.refused("is a link", None, "win-x64-avx2", &launcher(), &updater());
}

#[test]
fn test_only_the_variants_the_launcher_knows() {
    let s = Setup::new();
    for variant in [
        "win-x64-avx512",
        "win-arm64-neon",
        "linux-x64-avx2",
        "WIN-X64-AVX2",
        "win-x64-avx2 ",
    ] {
        s.refused(
            "variant must be win-x64-avx2 or win-x64-sse4 or win-arm64-armv8",
            None,
            variant,
            &launcher(),
            &updater(),
        );
    }
}

#[test]
fn test_an_arm64_package_is_made_of_arm64_programs() {
    let s = Setup::new();
    let arm_launcher = program(2, 0xAA64, 0x20B, 0x22, b"launcher");
    let arm_updater = program(3, 0xAA64, 0x20B, 0x22, b"");
    // the x64 launcher or updater in an ARM64 package is refused, and an ARM64 one in an x64 package
    s.refused(
        "the launcher thoron_launcher.exe is not a program for ARM64 (machine 0x8664)",
        None,
        "win-arm64-armv8",
        &launcher(),
        &arm_updater,
    );
    s.refused(
        "the updater thoron_update.exe is not a program for ARM64 (machine 0x8664)",
        None,
        "win-arm64-armv8",
        &arm_launcher,
        &updater(),
    );
    s.refused(
        "the launcher thoron_launcher.exe is not a program for x64 (machine 0xaa64)",
        None,
        "win-x64-avx2",
        &arm_launcher,
        &updater(),
    );
    let (l, u) = parts(&s.tmp.join("arm"), &arm_launcher, &arm_updater);
    let made = po::build(&s.src, &s.dist, "win-arm64-armv8", &l, &u, po::EPOCH, true).unwrap();
    assert_eq!(fs::read(made.package.join("variant")).unwrap(), b"win-arm64-armv8\n");
    assert!(fs::read_to_string(made.package.join("README.txt"))
        .unwrap()
        .contains("win-arm64-armv8: made for ARM64 computers"));
    assert_eq!(
        po::audit(&made.package, Some("win-arm64-armv8")).unwrap(),
        Vec::<String>::new()
    );
    assert_eq!(po::audit(&made.zip.unwrap(), None).unwrap(), Vec::<String>::new());
}

#[test]
fn test_the_launcher_and_the_updater_must_be_x64_programs() {
    let s = Setup::new();
    for (want, l, u) in [
        (
            "the launcher thoron_launcher.exe must be a window program",
            updater(),
            updater(),
        ),
        (
            "the launcher thoron_launcher.exe is not a program for x64",
            program(2, 0x14C, 0x20B, 0x22, b""),
            updater(),
        ),
        (
            "the launcher thoron_launcher.exe is not a Windows program: no MZ header",
            b"@echo off\r\n".to_vec(),
            updater(),
        ),
        (
            "the updater thoron_update.exe is not a program for x64",
            launcher(),
            program(3, 0xAA64, 0x20B, 0x22, b""),
        ),
        (
            "the updater thoron_update.exe is a library",
            launcher(),
            program(3, 0x8664, 0x20B, 0x2022, b""),
        ),
        (
            "the updater thoron_update.exe is not a Windows program",
            launcher(),
            Vec::new(),
        ),
    ] {
        s.refused(want, None, "win-x64-avx2", &l, &u);
    }
    fs::remove_file(s.tmp.join("out").join("thoron_launcher.exe")).unwrap();
    let raised = s.build("win-x64-avx2").unwrap_err();
    assert!(raised.0.contains("the launcher thoron_launcher.exe is missing"));
    assert!(!s.dist.exists());
}

#[test]
fn test_a_package_is_never_overwritten() {
    let s = Setup::new();
    s.build("win-x64-avx2").unwrap();
    let archive = s.dist.join(format!("thoron-{VERSION}-win-x64-avx2-portable.zip"));
    let before = po::sha256_of(&archive).unwrap();
    let raised = s.build("win-x64-avx2").unwrap_err();
    assert!(raised.0.contains("never overwritten"));
    assert_eq!(po::sha256_of(&archive).unwrap(), before);
    assert_eq!(
        po::audit(&s.dist.join("ThoronPortable"), None).unwrap(),
        Vec::<String>::new()
    );
    fs::remove_dir_all(s.dist.join("ThoronPortable")).unwrap(); // the .zip alone is in the way too
    assert!(s.build("win-x64-avx2").is_err());
}

fn planted_package(_: &[String], _: po::ReadHead, _: Option<&str>, _: Option<&str>) -> Result<Vec<String>, String> {
    Ok(vec!["planted".into()])
}

fn planted_zip(_: &Path) -> Vec<String> {
    vec!["planted".into()]
}

#[test]
fn test_a_package_or_a_zip_that_fails_its_audit_is_not_kept() {
    let s = Setup::new();
    for hooks in [
        po::Hooks {
            package_problems: planted_package,
            ..Default::default()
        },
        po::Hooks {
            zip_problems: planted_zip,
            ..Default::default()
        },
    ] {
        let raised = po::build_with(
            &hooks,
            &s.src,
            &s.dist,
            "win-x64-avx2",
            &s.launcher,
            &s.updater,
            po::EPOCH,
            true,
        )
        .unwrap_err();
        assert!(raised.0.contains("planted"));
        assert_eq!(fs::read_dir(&s.dist).unwrap().count(), 0);
    }
}

#[test]
fn test_the_audit_hook() {
    let s = Setup::new();
    let good = po::build(
        &s.src,
        &s.dist,
        "win-x64-avx2",
        &s.launcher,
        &s.updater,
        po::EPOCH,
        false,
    )
    .unwrap()
    .package;
    let app = format!("Application/{VERSION}");
    let mut count = 0;
    let mut problems = |change: &dyn Fn(&Path)| -> (Vec<String>, PathBuf) {
        count += 1;
        let package = s.tmp.join(&format!("case{count}")).join("ThoronPortable");
        copytree(&good, &package);
        change(&package);
        (po::audit(&package, None).unwrap(), package)
    };
    let put_at = |name: String, data: Vec<u8>| move |package: &Path| put(&package.join(&name), &data);
    let remove = |name: String| move |package: &Path| fs::remove_file(package.join(&name)).unwrap();
    let rename =
        |old: String, new: String| move |package: &Path| fs::rename(package.join(&old), package.join(&new)).unwrap();
    let utf16: Vec<u8> = [0xff, 0xfe]
        .into_iter()
        .chain("win-x64-avx2\n".encode_utf16().flat_map(|u| u.to_le_bytes()))
        .collect();
    type Change = Box<dyn Fn(&Path)>;
    let cases: Vec<(String, Change)> = vec![
        (
            "a package never carries a profile".into(),
            Box::new(put_at("User Data/Default/Preferences".into(), b"{}".to_vec())),
        ),
        (
            "Thoron.exe must be a window program".into(),
            Box::new(put_at("Thoron.exe".into(), updater())),
        ),
        (
            "Thoron.exe is not a Windows program".into(),
            Box::new(put_at("Thoron.exe".into(), b"@echo off\r\n".to_vec())),
        ),
        ("Thoron.exe is missing".into(), Box::new(remove("Thoron.exe".into()))),
        ("README.txt is missing".into(), Box::new(remove("README.txt".into()))),
        ("variant is missing".into(), Box::new(remove("variant".into()))),
        (
            "variant must be one of".into(),
            Box::new(put_at("variant".into(), b"win-x64-avx2".to_vec())),
        ),
        (
            "variant must be one of".into(),
            Box::new(put_at("variant".into(), b"win-x64-avx512\n".to_vec())),
        ),
        (
            "variant must be one of".into(),
            Box::new(put_at("variant".into(), utf16)),
        ),
        (
            "Application/current is missing".into(),
            Box::new(remove("Application/current".into())),
        ),
        (
            "Application/current must name the version folder".into(),
            Box::new(put_at("Application/current".into(), format!("{OLDER}\n").into_bytes())),
        ),
        (
            "Application/current must name the version folder".into(),
            Box::new(put_at(
                "Application/current".into(),
                format!("{VERSION}\n{OLDER}\n").into_bytes(),
            )),
        ),
        (
            "not part of a package: Application/thoron.exe".into(),
            Box::new(put_at("Application/thoron.exe".into(), b"the old layout".to_vec())),
        ),
        (
            "one version folder is expected in Application".into(),
            Box::new(put_at(format!("Application/{OLDER}/thoron.exe"), b"x".to_vec())),
        ),
        (
            "one version folder is expected in Application".into(),
            Box::new(rename(app.clone(), "Application/latest".into())),
        ),
        (
            format!("{app}: thoron_update.exe is not beside thoron.exe"),
            Box::new(remove(format!("{app}/thoron_update.exe"))),
        ),
        (
            format!("{app}/thoron_update.exe is not a Windows program"),
            Box::new(put_at(format!("{app}/thoron_update.exe"), b"x".to_vec())),
        ),
        (
            format!("{app}: thoron.exe is not at the top"),
            Box::new(remove(format!("{app}/thoron.exe"))),
        ),
        (
            format!("{app}: profile data or a leftover of a used browser: Local State"),
            Box::new(put_at(format!("{app}/Local State"), b"{}".to_vec())),
        ),
        (
            format!("{app}: package audit: Widevine"),
            Box::new(put_at(
                format!("{app}/{VERSION}/WidevineCdm/manifest.json"),
                b"{}".to_vec(),
            )),
        ),
    ];
    for (want, change) in &cases {
        let (found, _) = problems(change.as_ref());
        assert!(found.iter().any(|p| p.contains(want.as_str())), "{want}: {found:?}");
    }
    assert_eq!(
        problems(&put_at("notes.txt".into(), b"x".to_vec())).0,
        vec!["not part of a package: notes.txt"]
    );
    let (renamed, last) = problems(&|p: &Path| {
        fs::rename(p.join(&app), p.join("Application/158.0.8127.3999")).unwrap();
        put(&p.join("Application/current"), b"158.0.8127.3999\n");
    });
    assert_eq!(
        renamed,
        vec![format!(
            "the version folder 158.0.8127.3999 holds the browser {VERSION}"
        )]
    );
    assert_eq!(
        po::audit(&good, Some("win-x64-sse4")).unwrap(),
        vec!["variant says win-x64-avx2, and the package is named for win-x64-sse4"]
    );
    // two names that differ in case only cannot both be made on Windows: the names are judged as they come
    let mut names = po::files(&good).unwrap();
    names.push(format!("{app}/THORON_UPDATE.EXE"));
    let mut read = |n: &str| -> Result<Option<Vec<u8>>, String> { Ok(fs::read(good.join(n)).ok()) };
    let twice = po::package_problems(&names, &mut read, None, None).unwrap();
    assert!(twice.contains(&"two names in the package differ only in upper and lower case".to_string()));
    let (code, _, said) = run(po::main, &["audit", "--package", &arg(&last)]);
    assert_eq!(code, 1);
    assert!(said.contains("portable: the version folder 158.0.8127.3999 holds the browser"));
    let (code, _, said) = run(po::main, &["audit", "--package", &arg(&good.join("nowhere"))]);
    assert_eq!(code, 1);
    assert!(said.contains("portable: the package is not there"));
}

/// The .zip made again from the built one by Python's `ZipFile.writestr(name, data)`, with `extra` entries.
fn remade(made: &Path, target: &Path, extra: &[(&str, &[u8])], stored: bool) {
    let _ = fs::remove_dir_all(target.parent().unwrap());
    fs::create_dir_all(target.parent().unwrap()).unwrap();
    let mut z = zip::open(made).unwrap();
    let mut out = zip::Writer::create(target, false).unwrap();
    let now = zip::date_time(1_767_225_600);
    let entry = |name: &str| {
        let mut info = ZipInfo::new(name, now).unwrap();
        info.compress_type = if stored { zip::STORED } else { zip::DEFLATED };
        info.external_attr = if name.ends_with('/') {
            (0o40775 << 16) | 0x10
        } else {
            0o600 << 16
        };
        info
    };
    for info in z.infos.clone() {
        let data = z.read(&info, None).unwrap();
        out.writestr(entry(&info.filename), &data).unwrap();
    }
    for (name, data) in extra {
        out.writestr(entry(name), data).unwrap();
    }
    out.close().unwrap();
}

#[test]
fn test_the_zip_audit() {
    let s = Setup::new();
    let made = s.build("win-x64-avx2").unwrap().zip.unwrap();
    let name = made.file_name().unwrap().to_string_lossy().into_owned();
    let as_named = |new: &str| {
        let target = s.tmp.join("named").join(new);
        fs::create_dir_all(target.parent().unwrap()).unwrap();
        fs::copy(&made, &target).unwrap();
        po::audit(&target, None).unwrap()
    };
    assert_eq!(
        as_named("thoron-portable.zip"),
        vec!["thoron-portable.zip is not named thoron-<version>-<variant>-portable.zip"]
    );
    assert_eq!(
        as_named(&name.replace("avx2", "sse4")),
        vec!["variant says win-x64-avx2, and the package is named for win-x64-sse4"]
    );
    assert_eq!(
        as_named(&name.replace(VERSION, "158.0.8127.3999")),
        vec![format!(
            "the version folder is {VERSION}, and the package is named for 158.0.8127.3999"
        )]
    );
    let target = s.tmp.join("remade").join(&name);
    let audit_of = |extra: &[(&str, &[u8])], stored: bool| {
        remade(&made, &target, extra, stored);
        po::audit(&target, None).unwrap()
    };
    assert_eq!(audit_of(&[], false), Vec::<String>::new());
    assert_eq!(
        audit_of(&[("other/notes.txt", b"x")], false),
        vec!["the .zip holds other/notes.txt, outside the one folder ThoronPortable"]
    );
    assert_eq!(
        audit_of(&[("ThoronPortable/../evil.txt", b"x")], false),
        vec!["the .zip holds ThoronPortable/../evil.txt, outside the one folder ThoronPortable"]
    );
    assert_eq!(
        audit_of(&[("ThoronPortable/User Data/", b"")], false),
        vec!["the .zip holds a folder entry ThoronPortable/User Data/; a package's .zip holds files only"]
    );
    remade(&made, &target, &[], true);
    let mut raw = fs::read(&target).unwrap();
    let pattern = b"dll".repeat(100);
    let at = raw.windows(pattern.len()).position(|w| w == &pattern[..]).unwrap();
    raw[at..at + 3].copy_from_slice(b"DLL"); // one changed byte inside chrome.dll
    fs::write(&target, &raw).unwrap();
    assert_eq!(
        po::audit(&target, None).unwrap(),
        vec![format!(
            "ThoronPortable/Application/{VERSION}/{VERSION}/chrome.dll in the .zip does not match its checksum"
        )]
    );
    fs::write(&target, b"not a zip").unwrap();
    assert!(po::audit(&target, None).unwrap()[0].starts_with("the .zip cannot be read"));
}

#[test]
fn test_the_command_line() {
    let s = Setup::new();
    let common = [
        "--chrome-bin".to_string(),
        arg(&s.src),
        "--launcher".into(),
        arg(&s.launcher),
        "--updater".into(),
        arg(&s.updater),
        "--variant".into(),
        "win-x64-avx2".into(),
    ];
    let call = |extra: &[String]| {
        let mut args = vec!["build".to_string()];
        args.extend(extra.iter().cloned());
        let refs: Vec<&str> = args.iter().map(String::as_str).collect();
        run(po::main, &refs)
    };
    let with_dist = |dist: &Path, more: &[&str]| {
        let mut args = common.to_vec();
        args.extend(["--dist".to_string(), arg(dist)]);
        args.extend(more.iter().map(|m| m.to_string()));
        args
    };
    let (mut out, mut err) = (String::new(), String::new());
    for (args, code) in [
        (with_dist(&s.dist, &[]), 0),
        (with_dist(&s.dist, &[]), 2),
        (with_dist(&s.tmp.join("d2"), &["--no-zip"]), 0),
    ] {
        let (got, o, e) = call(&args);
        assert_eq!(got, code);
        out.push_str(&o);
        err.push_str(&e);
    }
    let mut bad_variant = common[..7].to_vec();
    bad_variant.extend(["win-x64-avx512".to_string(), "--dist".into(), arg(&s.tmp.join("d3"))]);
    assert_eq!(call(&bad_variant).0, 2);
    // the launcher and the updater are needed
    let missing = [
        "--chrome-bin".to_string(),
        arg(&s.src),
        "--dist".into(),
        arg(&s.tmp.join("d4")),
        "--variant".into(),
        "win-x64-avx2".into(),
    ];
    assert_eq!(call(&missing).0, 2);
    assert!(out.contains(&format!(
        "ThoronPortable ({} files, Thoron {VERSION}, win-x64-avx2)",
        browser_files().len() + 5
    )));
    assert!(out.contains(&format!("thoron-{VERSION}-win-x64-avx2-portable.zip")));
    assert!(out.contains("sha256"));
    assert!(err.contains("never overwritten"));
    assert!(!out.contains(&arg(s.tmp.path())));
    assert!(!out.contains(&py::path_str(s.tmp.path())));
    assert_eq!(names_in(&s.tmp.join("d2")), vec!["ThoronPortable"]);
    assert!(!(s.tmp.join("d3").exists() || s.tmp.join("d4").exists()));
}

#[test]
fn test_times_and_versions_python_could_not_write() {
    let s = Setup::new();
    let build = |dist: &str, epoch: i64, zipped: bool| {
        po::build(
            &s.src,
            &s.tmp.join(dist),
            "win-x64-avx2",
            &s.launcher,
            &s.updater,
            epoch,
            zipped,
        )
    };
    // 2108-01-01: no .zip header holds that year; Python's zipfile stopped with an uncaught struct.error, left the
    // .zip it had opened empty and the package folder as it was
    let refused = build("d1", 4_354_819_200, true).unwrap_err();
    assert!(refused.is_uncaught());
    assert_eq!(
        refused.to_string(),
        "struct.error: 'H' format requires 0 <= number <= 65535"
    );
    let archive = s.tmp.join("d1").join(po::zip_name(VERSION, "win-x64-avx2"));
    assert_eq!(
        fs::read(&archive).unwrap(),
        b"PK\x05\x06\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0"
    );
    assert!(s.tmp.join("d1").join(po::FOLDER).join(po::README).is_file());
    // without the .zip that year is fine; after 3001 Windows' gmtime refused (an OSError, caught: nothing stays)
    assert!(build("d2", 4_354_819_200, false).is_ok());
    let refused = build("d3", 100_000_000_000, true).unwrap_err();
    assert!(!refused.is_uncaught());
    assert_eq!(refused.to_string(), "[Errno 22] Invalid argument");
    assert!(!s.tmp.join("d3").join(po::FOLDER).exists());
    // a time no file can have: Python's uncaught OverflowError
    let refused = build("d4", i64::MAX, false).unwrap_err();
    assert_eq!(
        refused.to_string(),
        "OverflowError: timestamp out of range for platform time_t"
    );
}

#[test]
fn test_a_version_of_other_digits_cannot_be_written_as_ascii() {
    // the version folder is found (Python's \d), but current_text() could not encode it: uncaught, files stay
    let s = Setup::new();
    let other = "\u{661}\u{665}\u{668}.0.8127.3010";
    let files: Vec<(String, Vec<u8>)> = browser_files()
        .into_iter()
        .map(|(n, d)| (n.replace(VERSION, other), d))
        .collect();
    let src = browser(&s.tmp.join("Other-bin"), &files, false);
    let refused = po::build(&src, &s.dist, "win-x64-avx2", &s.launcher, &s.updater, po::EPOCH, true).unwrap_err();
    assert!(refused.is_uncaught());
    assert_eq!(
        refused.to_string(),
        "UnicodeEncodeError: 'ascii' codec can't encode characters in position 0-2: ordinal not in range(128)"
    );
    assert!(s.dist.join(po::FOLDER).join(po::LAUNCHER).is_file());
}
