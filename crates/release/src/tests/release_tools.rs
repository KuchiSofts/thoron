// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! ROADMAP R.2: a release carries the tools a person runs beside Thoron, one archive per platform and processor
//! beside the installer; and P2.29: in a release of several variants, one variant carries ThoronSetup.exe and each
//! processor's tools. The programs here are made-up files with the headers of real ones; the keys are the
//! fixture's, made in memory; `--help` is answered by the test unless a test runs a real program, and Authenticode
//! by a stand-in that stamps each signature differently, as a timestamp does.

use std::cell::RefCell;
use std::fs;
use std::path::{Path, PathBuf};

use super::elf_check::elf64;
use super::pe_check::make_pe;
use super::portable_linux::{deb_with, the_deb};
use super::release::*;
use super::support::{put, Temp};
use crate::release::{self as rel, Assembly, Error, Hooks};
use crate::run::Done;

/// Every program of the Windows archive; the Linux one has the first five, as the portable takeover and the
/// program rename only refuse there.
const PROGRAMS: [&str; 7] = [
    "thoron-detect",
    "thoron-import-profile",
    "thoron-sessions",
    "thoron-firefox-sessions",
    "thoron-chrome-passwords",
    "thoron-adopt-portable",
    "thoron-exe-rename",
];

fn programs(variant: &str) -> &'static [&'static str] {
    if variant.starts_with("win-") {
        &PROGRAMS
    } else {
        &PROGRAMS[..5]
    }
}

/// A program for `variant`'s processor, as cargo builds it: a PE on Windows, an ELF on Linux.
fn program_for(variant: &str, name: &str) -> Vec<u8> {
    let head = match rel::tools_target(variant).as_str() {
        "win-x64" => make_pe(0x8664, &[], &[]),
        "win-arm64" => make_pe(0xAA64, &[], &[]),
        "linux-x64" => elf64(62, Some("/lib64/ld-linux-x86-64.so.2")),
        _ => elf64(183, Some("/lib/ld-linux-aarch64.so.1")),
    };
    [head, name.as_bytes().to_vec()].concat()
}

/// cargo's target/release for `variant`: the programs, and what else a build leaves there (on Linux the two
/// Windows programs too: cargo builds them there as well).
fn tools_folder(root: &Path, variant: &str) -> PathBuf {
    let folder = root.join(format!("target-{variant}")).join("release");
    for name in PROGRAMS {
        put(&folder.join(rel::tool_file(name, variant)), &program_for(variant, name));
    }
    put(&folder.join("thoron-fuzz-sessions.exe"), b"not packed");
    put(&folder.join("deps").join("thoron_detect-0123.d"), b"not packed");
    folder
}

fn done(code: i32) -> Result<Done, String> {
    Ok(Done {
        code: Some(code),
        stdout: Vec::new(),
        stderr: Vec::new(),
    })
}

/// The gate with every program answering `--help` with `code`; the programs it ran.
fn gate(folder: &Path, variant: &str, start: bool, code: i32) -> (Vec<String>, Vec<String>) {
    let ran: RefCell<Vec<String>> = RefCell::new(Vec::new());
    let help = |program: &Path| {
        ran.borrow_mut().push(rel::name_of(program));
        done(code)
    };
    let problems = rel::tools_problems(folder, variant, start, &help).unwrap();
    (problems, ran.into_inner())
}

fn assemble_with(
    f: &Fixture,
    variant: &str,
    tools: &Path,
    signer: rel::SignerRef,
    hooks: &Hooks,
) -> Result<Vec<PathBuf>, Error> {
    rel::assemble(
        &f.out,
        &f.dist,
        BUILD,
        variant,
        &f.buildinfo,
        &mut Assembly {
            tools: Some(tools.to_path_buf()),
            work: Some(f.root()),
            ..Assembly::default()
        },
        signer,
        hooks,
    )
}

mod naming_tests {
    use super::*;

    #[test]
    fn test_one_archive_per_platform_and_processor() {
        for (variant, name) in [
            ("win-x64-avx2", "thoron-1.2.3.4-win-x64-tools.zip"),
            ("win-x64-sse4", "thoron-1.2.3.4-win-x64-tools.zip"),
            ("win-arm64-armv8", "thoron-1.2.3.4-win-arm64-tools.zip"),
            ("linux-x64-avx2", "thoron-1.2.3.4-linux-x64-tools.tar.xz"),
            ("linux-x64-sse4", "thoron-1.2.3.4-linux-x64-tools.tar.xz"),
            ("linux-arm64-armv8", "thoron-1.2.3.4-linux-arm64-tools.tar.xz"),
        ] {
            assert_eq!(rel::tools_name("1.2.3.4", variant), name);
        }
        assert_eq!(rel::tool_file("thoron-detect", "win-x64-avx2"), "thoron-detect.exe");
        assert_eq!(rel::tool_file("thoron-detect", "linux-x64-avx2"), "thoron-detect");
        let names: Vec<&str> = rel::TOOL_PROGRAMS.iter().map(|(n, _, _)| *n).collect();
        assert_eq!(names, PROGRAMS);
        for variant in ["win-x64-avx2", "win-arm64-armv8", "linux-x64-avx2", "linux-arm64-armv8"] {
            let names: Vec<&str> = rel::tool_programs(variant).iter().map(|(n, _)| *n).collect();
            assert_eq!(names, programs(variant), "{variant}");
        }
    }

    #[test]
    fn test_only_programs_this_computer_runs_are_started() {
        let here = if cfg!(windows) { "win" } else { "linux" };
        let processor = if cfg!(target_arch = "aarch64") { "arm64" } else { "x64" };
        assert!(rel::can_start_tools(&format!("{here}-{processor}-any")));
        let other = if cfg!(windows) { "linux" } else { "win" };
        assert!(!rel::can_start_tools(&format!("{other}-{processor}-any")));
        let other_processor = if processor == "x64" { "arm64" } else { "x64" };
        assert!(!rel::can_start_tools(&format!("{here}-{other_processor}-any")));
    }

    #[test]
    fn test_the_readme_names_each_program_and_the_guide() {
        let windows = rel::tools_readme("1.2.3.4", "win-x64-avx2");
        assert!(windows.starts_with("Thoron's tools 1.2.3.4 for Windows (x64)\r\n"));
        assert!(!windows.replace("\r\n", "").contains('\n'));
        let linux = rel::tools_readme("1.2.3.4", "linux-arm64-armv8");
        assert!(linux.starts_with("Thoron's tools 1.2.3.4 for Linux (ARM64)\n"));
        assert!(!linux.contains('\r'));
        for name in PROGRAMS {
            assert!(windows.contains(&format!("  {name}.exe ")), "{name}");
            assert!(!linux.contains(&format!("{name}.exe")), "{name}");
            assert_eq!(
                linux.contains(&format!("  {name} ")),
                programs("linux-arm64-armv8").contains(&name),
                "{name}"
            );
        }
        assert!(windows.contains("docs/user/PORTABLE_PASSPHRASE.md") && windows.contains("docs/build/WINDOWS.md"));
        assert!(!linux.contains("PORTABLE_PASSPHRASE") && !linux.contains("WINDOWS.md"));
        for text in [&windows, &linux] {
            assert!(text.contains("docs/user/IMPORT.md"));
            assert!(text.is_ascii());
            assert!(!text.contains('\u{2013}') && !text.contains('\u{2014}'));
        }
    }
}

/// What stops a release before anything is packaged.
mod gate_tests {
    use super::*;

    #[test]
    fn test_the_programs_built_for_the_variant_pass() {
        let tmp = Temp::new("tools-gate");
        for variant in ["win-x64-avx2", "win-arm64-armv8", "linux-x64-sse4", "linux-arm64-armv8"] {
            let folder = tools_folder(tmp.path(), variant);
            let (problems, ran) = gate(&folder, variant, true, 0);
            assert_eq!(problems, Vec::<String>::new(), "{variant}");
            let files: Vec<String> = programs(variant).iter().map(|n| rel::tool_file(n, variant)).collect();
            assert_eq!(ran, files, "{variant}: each one asked for --help, nothing else run");
        }
    }

    #[test]
    fn test_a_missing_program_is_refused() {
        let tmp = Temp::new("tools-gate");
        let folder = tools_folder(tmp.path(), "win-x64-avx2");
        fs::remove_file(folder.join("thoron-sessions.exe")).unwrap();
        let (problems, ran) = gate(&folder, "win-x64-avx2", true, 0);
        assert_eq!(
            problems,
            ["thoron-sessions.exe is missing (cargo build --release --locked -p thoron-sessions builds it)"]
        );
        assert_eq!(ran.len(), 6);
        fs::remove_file(folder.join("thoron-exe-rename.exe")).unwrap();
        let (problems, _) = gate(&folder, "win-x64-avx2", true, 0);
        assert_eq!(
            problems[1],
            "thoron-exe-rename.exe is missing (cargo build --release --locked -p thoron-exe-rename builds it)"
        );
        // a Linux build needs no Windows program
        let linux = tools_folder(tmp.path(), "linux-x64-avx2");
        fs::remove_file(linux.join("thoron-adopt-portable")).unwrap();
        fs::remove_file(linux.join("thoron-exe-rename")).unwrap();
        assert_eq!(gate(&linux, "linux-x64-avx2", true, 0).0, Vec::<String>::new());
        let (problems, _) = gate(&tmp.join("nowhere"), "win-x64-avx2", true, 0);
        assert_eq!(problems, ["the folder nowhere is not there (--tools names it)"]);
    }

    #[test]
    fn test_a_program_for_another_processor_is_refused_and_not_started() {
        let tmp = Temp::new("tools-gate");
        let folder = tools_folder(tmp.path(), "win-x64-avx2");
        put(&folder.join("thoron-detect.exe"), &program_for("win-arm64-armv8", "x"));
        put(&folder.join("thoron-sessions.exe"), b"MZ but nothing else");
        let (problems, ran) = gate(&folder, "win-x64-avx2", true, 0);
        assert_eq!(problems.len(), 2, "{problems:?}");
        assert_eq!(problems[0], "thoron-detect.exe: built for arm64, not x64");
        assert!(
            problems[1].starts_with("thoron-sessions.exe: not a PE file this check can read"),
            "{problems:?}"
        );
        assert!(!ran.contains(&"thoron-detect.exe".to_string()));
        // the ARM64 release takes ARM64 programs only
        let (problems, _) = gate(&tools_folder(tmp.path(), "win-x64-sse4"), "win-arm64-armv8", true, 0);
        assert_eq!(problems.len(), 7);
        assert_eq!(problems[0], "thoron-detect.exe: built for x64, not arm64");
        // and Linux ELF programs of its own processor, with its loader
        let linux = tools_folder(tmp.path(), "linux-x64-avx2");
        put(&linux.join("thoron-detect"), &program_for("linux-arm64-armv8", "x"));
        put(&linux.join("thoron-sessions"), &program_for("win-x64-avx2", "x"));
        let (problems, ran) = gate(&linux, "linux-x64-avx2", true, 0);
        assert_eq!(
            problems,
            [
                "thoron-detect: built for AArch64, not x86-64",
                "thoron-detect: names the loader /lib/ld-linux-aarch64.so.1, not /lib64/ld-linux-x86-64.so.2",
                "thoron-sessions: not an ELF file",
            ]
        );
        assert_eq!(ran.len(), 3);
    }

    #[test]
    fn test_a_program_that_fails_its_help_is_refused() {
        let tmp = Temp::new("tools-gate");
        let folder = tools_folder(tmp.path(), "win-x64-avx2");
        let (problems, _) = gate(&folder, "win-x64-avx2", true, 2);
        assert_eq!(problems.len(), 7);
        assert_eq!(problems[4], "thoron-chrome-passwords.exe --help ended with 2, not 0");
        assert_eq!(problems[6], "thoron-exe-rename.exe --help ended with 2, not 0");
        let help = |program: &Path| -> Result<Done, String> {
            if rel::name_of(program) == "thoron-import-profile.exe" {
                Err("it did not end within 60 s".into())
            } else {
                done(0)
            }
        };
        assert_eq!(
            rel::tools_problems(&folder, "win-x64-avx2", true, &help).unwrap(),
            ["thoron-import-profile.exe --help did not run: it did not end within 60 s"]
        );
    }

    #[test]
    fn test_programs_this_computer_cannot_run_are_checked_but_not_started() {
        let tmp = Temp::new("tools-gate");
        let folder = tools_folder(tmp.path(), "win-arm64-armv8");
        let (problems, ran) = gate(&folder, "win-arm64-armv8", false, 1);
        assert_eq!(problems, Vec::<String>::new());
        assert_eq!(ran, Vec::<String>::new());
    }

    #[test]
    fn test_a_real_program_answers_its_help() {
        // the test program itself: it answers --help with its usage and 0
        let me = std::env::current_exe().unwrap();
        let answer = rel::real_tool_help(&me).unwrap();
        assert!(answer.ok(), "{:?}", answer.code);
        let tmp = Temp::new("tools-real");
        let not_a_program = tmp.join(if cfg!(windows) { "x.exe" } else { "x" });
        fs::write(&not_a_program, b"not a program").unwrap();
        assert!(rel::real_tool_help(&not_a_program).is_err());
        assert!(rel::real_tool_help(&tmp.join("missing")).is_err());
    }
}

/// The archive in the release folder, as prepare makes it.
mod archive_tests {
    use super::*;

    fn tools_zip() -> String {
        format!("thoron-{BUILD}-win-x64-tools.zip")
    }

    fn expected_names(variant: &str) -> Vec<String> {
        let mut names: Vec<String> = programs(variant)
            .iter()
            .map(|n| format!("ThoronTools/{}", rel::tool_file(n, variant)))
            .collect();
        names.push("ThoronTools/README.txt".into());
        names.sort();
        names
    }

    #[test]
    fn test_prepare_puts_the_programs_beside_the_installer() {
        let f = ReleaseFixture::new();
        let folder = tools_folder(&f.root(), VARIANT);
        let ran: RefCell<Vec<String>> = RefCell::new(Vec::new());
        let (code, out, err) = f.prepare_with(&argv!["--tools", folder], Prep::default(), |h| {
            h.tool_help = Box::new(|program: &Path| {
                ran.borrow_mut().push(rel::name_of(program));
                done(0)
            })
        });
        assert_eq!(code, 0, "{out}{err}");
        let started = rel::can_start_tools(VARIANT);
        assert_eq!(ran.borrow().len(), if started { 7 } else { 0 });
        let said = if started {
            "holds the tools, each of which answered --help\n"
        } else {
            "holds the tools; they were not run (--help): this computer runs no programs for win-x64\n"
        };
        assert!(out.contains(&format!("release: {} {said}", tools_zip())), "{out}");
        let archive = f.dist.join(tools_zip());
        assert_eq!(zip_names(&archive), expected_names(VARIANT));
        for name in PROGRAMS {
            assert_eq!(
                zip_read(&archive, &format!("ThoronTools/{name}.exe")),
                fs::read(folder.join(format!("{name}.exe"))).unwrap()
            );
        }
        assert_eq!(
            zip_read(&archive, "ThoronTools/README.txt"),
            rel::tools_readme(BUILD, VARIANT).into_bytes()
        );
        // listed in SHA256SUMS, which minisign signs, and named in the notes; the update manifest has no use for it
        let digest = sha(&fs::read(&archive).unwrap());
        assert!(read(&f.dist.join("SHA256SUMS")).contains(&format!("{digest}  {}\n", tools_zip())));
        assert!(read(&f.dist.join("NOTES.md")).contains(&format!("| `{}` | `{digest}` |", tools_zip())));
        assert_eq!(rel::checksum_problems(&f.dist).unwrap(), Vec::<String>::new());
        assert!(!names(&f.dist)
            .iter()
            .any(|n| n.ends_with(".exe") && n.starts_with("thoron-detect")));
    }

    #[test]
    fn test_the_draft_carries_the_archive() {
        let f = ReleaseFixture::new();
        let folder = tools_folder(&f.root(), VARIANT);
        let mut args = f.with_manifest(&[]);
        args.extend(argv!["--tools", folder]);
        let (code, out, err) = f.prepare_with(&args, Prep::default(), |h| h.tool_help = Box::new(|_: &Path| done(0)));
        assert_eq!(code, 0, "{out}{err}");
        f.minisign_stand_in(None);
        let (raw, _) = f.manifest(None);
        assert!(!String::from_utf8_lossy(&raw).contains("tools"));
        let calls: RefCell<Vec<Vec<String>>> = RefCell::new(Vec::new());
        let (code, out, err) = f.publish(&calls);
        assert_eq!(code, 0, "{out}{err}");
        let archive = rel::shown(&f.dist.join(tools_zip()));
        assert!(calls.borrow()[0].contains(&archive), "{:?}", calls.borrow());
    }

    #[test]
    fn test_real_release_tools_dry_run() {
        // Set THORON_REAL_TOOLS_DIR=target/release after `cargo build --release --locked` of the seven
        // user tools (ROADMAP R.2) to run a real release dry run with real PE checks, real --help runs,
        // byte-for-byte archive reproducibility, SHA256SUMS, NOTES.md and publish verification.
        let Ok(raw_dir) = std::env::var("THORON_REAL_TOOLS_DIR") else {
            return;
        };
        if !cfg!(all(windows, target_arch = "x86_64")) {
            return;
        }
        let tools_dir = PathBuf::from(raw_dir);
        let f = ReleaseFixture::new();
        let mut args = f.with_manifest(&[]);
        args.extend(argv!["--tools", &tools_dir]);
        let (code, out, err) = f.prepare_with(&args, Prep::default(), |h| {
            h.tool_help = Box::new(rel::real_tool_help);
        });
        assert_eq!(code, 0, "{out}{err}");
        assert!(
            out.contains(&format!(
                "release: {} holds the tools, each of which answered --help\n",
                tools_zip()
            )),
            "{out}"
        );
        let archive = f.dist.join(tools_zip());
        assert_eq!(zip_names(&archive), expected_names(VARIANT));
        let first_bytes = fs::read(&archive).unwrap();
        let digest = sha(&first_bytes);
        assert!(read(&f.dist.join("SHA256SUMS")).contains(&format!("{digest}  {}\n", tools_zip())));
        assert!(read(&f.dist.join("NOTES.md")).contains(&format!("| `{}` | `{digest}` |", tools_zip())));
        f.minisign_stand_in(None);
        assert_eq!(
            rel::publish_problems(&f.dist, THORON, GH_REPO, &f.public, &f.minisign_public, now()).unwrap(),
            Vec::<String>::new()
        );
        // Second run into a fresh dist folder must produce byte-for-byte identical archive bytes.
        let f2 = ReleaseFixture::new();
        let mut args2 = f2.with_manifest(&[]);
        args2.extend(argv!["--tools", &tools_dir]);
        let (code2, out2, err2) = f2.prepare_with(&args2, Prep::default(), |h| {
            h.tool_help = Box::new(rel::real_tool_help);
        });
        assert_eq!(code2, 0, "{out2}{err2}");
        assert_eq!(fs::read(f2.dist.join(tools_zip())).unwrap(), first_bytes);
    }

    #[test]
    fn test_without_the_folder_there_is_no_archive_and_prepare_says_so() {
        let f = ReleaseFixture::new();
        let (code, out, err) = f.prepare(&[]);
        assert_eq!(code, 0, "{out}{err}");
        assert!(out.contains("release: no tools archive was made (no --tools)"), "{out}");
        assert!(!names(&f.dist).iter().any(|n| n.contains("-tools.")));
        assert!(!read(&f.dist.join("NOTES.md")).contains("-tools."));
    }

    /// prepare with `--tools folder`, every program answering `--help` with `code`: refused for `says`.
    fn refused(f: &ReleaseFixture, says: &str, folder: &Path, code: i32) {
        let (status, out, err) = f.prepare_with(&argv!["--tools", folder], Prep::default(), |h| {
            h.tool_help = Box::new(move |_: &Path| done(code))
        });
        assert_eq!(status, 1, "{out}{err}");
        assert!(err.contains(&format!("release: {says}")), "{says} in {err}");
        assert!(out.contains("nothing was packaged"), "{out}");
        f.assert_nothing_packaged(None);
    }

    #[test]
    fn test_what_the_gate_refuses_stops_prepare_before_anything_is_packaged() {
        let f = ReleaseFixture::new();
        let folder = tools_folder(&f.root(), VARIANT);
        fs::remove_file(folder.join("thoron-firefox-sessions.exe")).unwrap();
        put(&folder.join("thoron-detect.exe"), &program_for("win-arm64-armv8", "x"));
        refused(
            &f,
            "tools: thoron-firefox-sessions.exe is missing (cargo build --release --locked -p \
             thoron-firefox-sessions builds it)",
            &folder,
            0,
        );
        refused(&f, "tools: thoron-detect.exe: built for arm64, not x64", &folder, 0);
        if rel::can_start_tools(VARIANT) {
            let tools = tools_folder(&f.root(), "win-x64-sse4");
            refused(&f, "tools: thoron-detect.exe --help ended with 3, not 0", &tools, 3);
        }
    }

    #[test]
    fn test_a_program_holding_a_path_of_the_build_pc_stops_prepare() {
        let f = ReleaseFixture::new();
        let folder = tools_folder(&f.root(), VARIANT);
        // a library's message as rustc leaves it: the source folder, here with the other slash, upper case and as
        // UTF-16, as a Windows program may hold it
        let planted: Vec<u8> = f
            .src
            .join("vendor/lib.rs")
            .to_string_lossy()
            .to_uppercase()
            .replace('\\', "/")
            .encode_utf16()
            .flat_map(u16::to_le_bytes)
            .collect();
        let mut program = program_for(VARIANT, "thoron-detect");
        program.extend(planted);
        put(&folder.join("thoron-detect.exe"), &program);
        refused(
            &f,
            "build paths: thoron-detect.exe holds a path of the build PC in 1 place(s); build it with its paths \
             remapped (docs/release/TOOLS.md)",
            &folder,
            0,
        );
    }

    #[test]
    fn test_the_same_programs_give_the_same_archive() {
        let f = Fixture::new();
        let folder = tools_folder(&f.root(), "win-x64-avx2");
        let (one, two) = (f.root().join("one"), f.root().join("two"));
        for dist in [&one, &two] {
            fs::create_dir_all(dist).unwrap();
            rel::add_tools(&folder, dist, BUILD, "win-x64-avx2", None, None, &Hooks::default()).unwrap();
        }
        let name = tools_zip();
        assert_eq!(fs::read(one.join(&name)).unwrap(), fs::read(two.join(&name)).unwrap());
    }

    #[test]
    fn test_a_release_that_signs_packs_signed_copies_and_leaves_the_build_s_files_alone() {
        let f = Fixture::new();
        let folder = tools_folder(&f.root(), "win-x64-avx2");
        let before = fs::read(folder.join("thoron-detect.exe")).unwrap();
        let batches: RefCell<Vec<Vec<String>>> = RefCell::new(Vec::new());
        let mut signer = |files: &[PathBuf]| -> Result<(), Error> {
            batches
                .borrow_mut()
                .push(files.iter().map(|p| rel::name_of(p)).collect());
            for file in files {
                let mut data = fs::read(file).unwrap();
                data.extend(b"+signed");
                fs::write(file, data).unwrap();
            }
            Ok(())
        };
        let checked: RefCell<Vec<String>> = RefCell::new(Vec::new());
        let hooks = Hooks {
            check_signatures: Box::new(|files: &[PathBuf]| {
                checked.borrow_mut().extend(files.iter().map(|p| rel::name_of(p)));
                Ok(Vec::new())
            }),
            ..Hooks::default()
        };
        let files = assemble_with(&f, "win-x64-avx2", &folder, Some(&mut signer), &hooks).unwrap();
        let archive = f.dist.join(tools_zip());
        assert!(files.contains(&archive));
        let exes: Vec<String> = PROGRAMS.iter().map(|n| format!("{n}.exe")).collect();
        // the installer, then the five programs in one batch, each checked once signed
        assert_eq!(batches.borrow().len(), 2);
        assert_eq!(batches.borrow()[1], exes);
        assert_eq!(*checked.borrow(), exes);
        assert_eq!(
            zip_read(&archive, "ThoronTools/thoron-detect.exe"),
            [before.clone(), b"+signed".to_vec()].concat()
        );
        assert_eq!(fs::read(folder.join("thoron-detect.exe")).unwrap(), before);
        assert!(!names(&f.root()).iter().any(|n| n.starts_with("signed-")));
        assert_eq!(rel::checksum_problems(&f.dist).unwrap(), Vec::<String>::new());
    }

    #[test]
    fn test_a_tool_left_unsigned_stops_the_release() {
        let f = Fixture::new();
        let folder = tools_folder(&f.root(), "win-x64-avx2");
        let mut signer = |_: &[PathBuf]| -> Result<(), Error> { Ok(()) };
        let hooks = Hooks {
            check_signatures: Box::new(|files: &[PathBuf]| {
                Ok(files
                    .iter()
                    .filter(|p| rel::name_of(p) == "thoron-sessions.exe")
                    .map(|p| (p.clone(), "not signed as Windows trusts it (NotSigned)".to_string()))
                    .collect())
            }),
            ..Hooks::default()
        };
        let error = error_of(assemble_with(&f, "win-x64-avx2", &folder, Some(&mut signer), &hooks));
        assert_eq!(
            error.to_string(),
            "authenticode: thoron-sessions.exe: not signed as Windows trusts it (NotSigned)"
        );
        assert!(!names(&f.root()).iter().any(|n| n.starts_with("signed-")));
    }

    #[test]
    fn test_arm64_windows_gets_an_archive_of_its_own() {
        let f = Fixture::new();
        let folder = tools_folder(&f.root(), "win-arm64-armv8");
        let files = assemble_with(&f, "win-arm64-armv8", &folder, None, &Hooks::default()).unwrap();
        let archive = f.dist.join(format!("thoron-{BUILD}-win-arm64-tools.zip"));
        assert!(files.contains(&archive));
        assert_eq!(zip_names(&archive), expected_names("win-arm64-armv8"));
        assert!(String::from_utf8(zip_read(&archive, "ThoronTools/README.txt"))
            .unwrap()
            .contains("for Windows (ARM64)"));
        // x64 programs never go into it
        let dist = f.root().join("dist-x64-programs");
        let error = error_of(rel::add_tools(
            &tools_folder(&f.root(), "win-x64-avx2"),
            &dist,
            BUILD,
            "win-arm64-armv8",
            None,
            None,
            &Hooks::default(),
        ));
        assert!(
            error
                .to_string()
                .starts_with("tools: thoron-detect.exe: built for x64, not arm64"),
            "{error}"
        );
    }

    #[test]
    fn test_a_linux_release_carries_its_programs_in_a_tar_xz() {
        let f = Fixture::new();
        fs::write(
            f.out.join(format!("thoron-browser_{BUILD}_AVX2.deb")),
            deb_with(&the_deb(), BUILD, &[], &[]),
        )
        .unwrap();
        fs::write(f.out.join("thoron_update"), elf64(62, None)).unwrap();
        let folder = tools_folder(&f.root(), "linux-x64-avx2");
        let files = assemble_with(&f, "linux-x64-avx2", &folder, None, &Hooks::default()).unwrap();
        let archive = f.dist.join(format!("thoron-{BUILD}-linux-x64-tools.tar.xz"));
        assert!(files.contains(&archive));
        assert!(read(&f.dist.join("SHA256SUMS")).contains(&rel::name_of(&archive)));
        let raw = crate::portable_linux::read_tar_xz(&archive).unwrap();
        let members = crate::portable_linux::tar_members(&raw).unwrap();
        let listed: Vec<(String, u32)> = members.iter().map(|(h, _)| (h.name.clone(), h.mode)).collect();
        let mut wanted = vec![("ThoronTools".to_string(), 0o755)];
        wanted.extend(expected_names("linux-x64-avx2").into_iter().map(|n| {
            let mode = if n.ends_with("README.txt") { 0o644 } else { 0o755 };
            (n, mode)
        }));
        assert_eq!(listed, wanted);
        for (header, data) in &members {
            assert_eq!(header.mtime, crate::portable_linux::EPOCH);
            assert_eq!((header.uid, header.gid), (0, 0));
            if let Some(name) = header.name.strip_prefix("ThoronTools/thoron-") {
                assert_eq!(
                    *data,
                    fs::read(folder.join(format!("thoron-{name}"))).unwrap().as_slice()
                );
            }
        }
        let readme = members
            .iter()
            .find(|(h, _)| h.name == "ThoronTools/README.txt")
            .unwrap()
            .1;
        assert_eq!(readme, rel::tools_readme(BUILD, "linux-x64-avx2").as_bytes());
    }
}

/// Several variants in one release: the x64 archive is the same for AVX2 and SSE4, and taken once; signed with
/// Authenticode, ThoronSetup.exe and the tools archive come from one variant (P2.29).
mod combine_tests {
    use super::*;
    use std::cell::Cell;

    fn prepared(f: &ReleaseFixture, variant: &str, dist: &Path, more: &[String]) {
        prepared_signing(f, variant, dist, more, None);
    }

    /// prepare of one variant; with `stamps`, signed by a stand-in for the signing command that adds a signature
    /// of its own to each file, as an RFC 3161 timestamp makes each signature differ.
    fn prepared_signing(f: &ReleaseFixture, variant: &str, dist: &Path, more: &[String], stamps: Option<&Cell<u32>>) {
        f.record(vec![("variant", str_value(variant))]);
        let mut args = f.with_manifest(&[]);
        args.extend(more.iter().cloned());
        if stamps.is_some() {
            let command = f.root().join("sign.json");
            fs::write(&command, "[\"stand-in-signer\"]").unwrap();
            args.extend(argv!["--authenticode-command", command]);
        }
        let (code, out, err) = f.prepare_with(
            &args,
            Prep {
                dist: Some(dist.to_path_buf()),
                variant: Some(variant.into()),
                ..Prep::default()
            },
            |h| {
                h.tool_help = Box::new(|_: &Path| done(0));
                if let Some(stamps) = stamps {
                    h.signing_run = Box::new(move |command: &[String]| {
                        assert_eq!(command[0], "stand-in-signer");
                        for file in &command[1..] {
                            stamps.set(stamps.get() + 1);
                            let mut data = fs::read(file).unwrap();
                            data.extend(format!("+signature {}", stamps.get()).into_bytes());
                            fs::write(file, data).unwrap();
                        }
                        done(0)
                    });
                    h.check_signatures = Box::new(|_: &[PathBuf]| Ok(Vec::new()));
                }
            },
        );
        assert_eq!(code, 0, "{out}{err}");
        f.minisign_stand_in(Some(dist));
    }

    /// The ThoronSetup.exe a build of `variant` writes: each build makes its own (the AVX2 build compiles it with
    /// its AVX2 profile; ARM64 compiles it for AArch64).
    fn build_setup(f: &ReleaseFixture, variant: &str) {
        let machine = crate::pe_check::machine_of(variant).unwrap();
        put(
            &f.out.join(rel::SETUP),
            &[
                make_pe(machine, &[], &[]),
                crate::tests::release_gates::version_block(BUILD), // it holds the version (ROADMAP Q.16)
                format!("setup of {variant}").into_bytes(),
            ]
            .concat(),
        );
    }

    fn build_browser_for(f: &ReleaseFixture, variant: &str) {
        let machine = crate::pe_check::machine_of(variant).unwrap();
        let pe = |tag: &[u8]| [make_pe(machine, &[], &[]), tag.to_vec()].concat();
        f.browser(
            &[
                ("thoron.exe", pe(b"thoron")),
                (&format!("{BUILD}/chrome.dll"), pe(b"dll")),
                (&format!("{BUILD}/chrome.pak"), b"pak".to_vec()),
            ],
            None,
        );
        put(
            &f.out.join(crate::portable::BUILT_LAUNCHER),
            &crate::tests::portable::program(2, machine, 0x20B, 0x22, b"launcher"),
        );
        put(
            &f.out.join(crate::portable::UPDATER),
            &crate::tests::portable::program(3, machine, 0x20B, 0x22, b"updater"),
        );
    }

    fn combine(f: &ReleaseFixture, sources: &[&Path], dist: &Path) -> (i32, String, String) {
        let mut args = argv!["combine"];
        for source in sources {
            args.extend(argv!["--from", source]);
        }
        args.extend(argv![
            "--dist",
            dist,
            "--repo",
            f.repo,
            "--manifest-key",
            f.keys.join("manifest.key"),
            "--manifest-public-key",
            b64(&f.public),
        ]);
        f.main(&args, now(), |_| {})
    }

    #[test]
    fn test_one_release_takes_the_archive_once() {
        let f = ReleaseFixture::new();
        let folder = tools_folder(&f.root(), "win-x64-avx2");
        let (avx2, sse4) = (f.root().join("dist-avx2"), f.root().join("dist-sse4"));
        prepared(&f, "win-x64-avx2", &avx2, &argv!["--tools", folder]);
        prepared(&f, "win-x64-sse4", &sse4, &argv!["--tools", folder]);
        let name = format!("thoron-{BUILD}-win-x64-tools.zip");
        // the same programs give the same bytes, so the two folders agree on the file they share
        assert_eq!(fs::read(avx2.join(&name)).unwrap(), fs::read(sse4.join(&name)).unwrap());
        let dist = f.root().join("dist-all");
        let (code, out, err) = combine(&f, &[&avx2, &sse4], &dist);
        assert_eq!(code, 0, "{out}{err}");
        let sums = read(&dist.join("SHA256SUMS"));
        assert_eq!(sums.matches(&format!("  {name}\n")).count(), 1);
        assert_eq!(read(&dist.join("NOTES.md")).matches(&format!("`{name}`")).count(), 1);
        // given to one variant only, it is taken from that folder
        let sse4_only = f.root().join("dist-sse4-no-tools");
        prepared(&f, "win-x64-sse4", &sse4_only, &[]);
        let dist = f.root().join("dist-all-2");
        let (code, out, err) = combine(&f, &[&avx2, &sse4_only], &dist);
        assert_eq!(code, 0, "{out}{err}");
        assert!(names(&dist).contains(&name));
        f.minisign_stand_in(Some(&dist));
        assert_eq!(
            rel::publish_problems(&dist, THORON, GH_REPO, &f.public, &f.minisign_public, now()).unwrap(),
            Vec::<String>::new()
        );
    }

    #[test]
    fn test_a_setup_and_tools_in_every_variant_stop_combine_when_they_differ() {
        // the question of P2.29: each build makes its own ThoronSetup.exe, and with Authenticode every signature
        // differs, so a file each variant carries differs between their folders and combine refuses the release
        let f = ReleaseFixture::new();
        let folder = tools_folder(&f.root(), "win-x64-avx2");
        let stamps = Cell::new(0);
        let (avx2, sse4) = (f.root().join("dist-avx2"), f.root().join("dist-sse4"));
        build_setup(&f, "win-x64-avx2");
        prepared_signing(&f, "win-x64-avx2", &avx2, &argv!["--tools", folder], Some(&stamps));
        build_setup(&f, "win-x64-sse4");
        prepared_signing(&f, "win-x64-sse4", &sse4, &argv!["--tools", folder], Some(&stamps));
        let dist = f.root().join("dist-all");
        let (code, out, err) = combine(&f, &[&avx2, &sse4], &dist);
        assert_eq!(code, 1, "{out}{err}");
        assert!(
            err.contains(
                "release: ThoronSetup.exe differs between dist-avx2 and dist-sse4; each build makes its own and a \
                 signature differs each time: prepare the other variants with --without-setup\n"
            ),
            "{err}"
        );
        assert!(
            err.contains(&format!(
                "release: thoron-{BUILD}-win-x64-tools.zip differs between dist-avx2 and dist-sse4; give --tools to \
                 one variant of each processor\n"
            )),
            "{err}"
        );
        assert!(!dist.exists());
        // unsigned, the setups of two builds differ all the same; the tools archive is then the same
        let (avx2, sse4) = (f.root().join("unsigned-avx2"), f.root().join("unsigned-sse4"));
        build_setup(&f, "win-x64-avx2");
        prepared(&f, "win-x64-avx2", &avx2, &argv!["--tools", folder]);
        build_setup(&f, "win-x64-sse4");
        prepared(&f, "win-x64-sse4", &sse4, &argv!["--tools", folder]);
        let (code, _, err) = combine(&f, &[&avx2, &sse4], &dist);
        assert_eq!(code, 1);
        assert!(
            err.contains("ThoronSetup.exe differs between unsigned-avx2 and unsigned-sse4"),
            "{err}"
        );
        assert!(!err.contains("tools.zip differs"), "{err}");
    }

    #[test]
    fn test_a_signed_release_takes_its_setup_and_tools_from_one_variant() {
        let f = ReleaseFixture::new();
        let folder = tools_folder(&f.root(), "win-x64-sse4");
        let stamps = Cell::new(0);
        let (avx2, sse4) = (f.root().join("dist-avx2"), f.root().join("dist-sse4"));
        build_setup(&f, "win-x64-avx2");
        prepared_signing(&f, "win-x64-avx2", &avx2, &argv!["--without-setup"], Some(&stamps));
        assert!(!names(&avx2).iter().any(|n| n == rel::SETUP || n.contains("-tools.")));
        build_setup(&f, "win-x64-sse4");
        prepared_signing(&f, "win-x64-sse4", &sse4, &argv!["--tools", folder], Some(&stamps));
        let dist = f.root().join("dist-all");
        let (code, out, err) = combine(&f, &[&avx2, &sse4], &dist);
        assert_eq!(code, 0, "{out}{err}");
        let tools = format!("thoron-{BUILD}-win-x64-tools.zip");
        for name in [rel::SETUP, tools.as_str()] {
            assert_eq!(
                fs::read(dist.join(name)).unwrap(),
                fs::read(sse4.join(name)).unwrap(),
                "{name}"
            );
        }
        let setup = fs::read(dist.join(rel::SETUP)).unwrap();
        assert!(String::from_utf8_lossy(&setup).contains("setup of win-x64-sse4+signature"));
        let signed = zip_read(&dist.join(&tools), "ThoronTools/thoron-exe-rename.exe");
        assert!(String::from_utf8_lossy(&signed).contains("thoron-exe-rename+signature "));
        f.minisign_stand_in(Some(&dist));
        assert_eq!(
            rel::publish_problems(&dist, THORON, GH_REPO, &f.public, &f.minisign_public, now()).unwrap(),
            Vec::<String>::new()
        );
    }

    #[test]
    fn test_signed_release_with_avx2_sse4_and_arm64_carries_both_setups() {
        // ROADMAP P2.29: in a multi-variant Windows release, win-x64-sse4 carries ThoronSetup.exe (runs on every
        // x64 CPU and installs AVX2 or SSE4.2), win-x64-avx2 uses --without-setup, and win-arm64-armv8 carries its
        // native ARM64 setup as ThoronSetup-arm64.exe; all three combine cleanly even when Authenticode-signed.
        let f = ReleaseFixture::new();
        let x64_tools = tools_folder(&f.root(), "win-x64-sse4");
        let arm64_tools = tools_folder(&f.root(), "win-arm64-armv8");
        let stamps = Cell::new(0);
        let avx2 = f.root().join("dist-avx2");
        let sse4 = f.root().join("dist-sse4");
        let arm64 = f.root().join("dist-arm64");

        build_browser_for(&f, "win-x64-avx2");
        build_setup(&f, "win-x64-avx2");
        prepared_signing(&f, "win-x64-avx2", &avx2, &argv!["--without-setup"], Some(&stamps));
        assert!(!names(&avx2).iter().any(|n| n == rel::SETUP || n == rel::SETUP_ARM64));

        build_browser_for(&f, "win-x64-sse4");
        build_setup(&f, "win-x64-sse4");
        prepared_signing(&f, "win-x64-sse4", &sse4, &argv!["--tools", x64_tools], Some(&stamps));
        assert!(names(&sse4).contains(&rel::SETUP.to_string()));

        build_browser_for(&f, "win-arm64-armv8");
        build_setup(&f, "win-arm64-armv8");
        prepared_signing(
            &f,
            "win-arm64-armv8",
            &arm64,
            &argv!["--tools", arm64_tools],
            Some(&stamps),
        );
        assert!(names(&arm64).contains(&rel::SETUP_ARM64.to_string()));
        assert!(!names(&arm64).contains(&rel::SETUP.to_string()));

        let dist = f.root().join("dist-all-windows");
        let (code, out, err) = combine(&f, &[&avx2, &sse4, &arm64], &dist);
        assert_eq!(code, 0, "{out}{err}");

        assert_eq!(
            fs::read(dist.join(rel::SETUP)).unwrap(),
            fs::read(sse4.join(rel::SETUP)).unwrap()
        );
        assert_eq!(
            fs::read(dist.join(rel::SETUP_ARM64)).unwrap(),
            fs::read(arm64.join(rel::SETUP_ARM64)).unwrap()
        );
        assert!(String::from_utf8_lossy(&fs::read(dist.join(rel::SETUP)).unwrap())
            .contains("setup of win-x64-sse4+signature"));
        assert!(String::from_utf8_lossy(&fs::read(dist.join(rel::SETUP_ARM64)).unwrap())
            .contains("setup of win-arm64-armv8+signature"));

        let notes = read(&dist.join("NOTES.md"));
        assert!(notes.contains(&format!("`{}`", rel::SETUP)));
        assert!(notes.contains(&format!("`{}`", rel::SETUP_ARM64)));
        assert!(notes.contains(&format!("`thoron-{BUILD}-win-x64-tools.zip`")));
        assert!(notes.contains(&format!("`thoron-{BUILD}-win-arm64-tools.zip`")));

        f.minisign_stand_in(Some(&dist));
        assert_eq!(
            rel::publish_problems(&dist, THORON, GH_REPO, &f.public, &f.minisign_public, now()).unwrap(),
            Vec::<String>::new()
        );
    }

    #[test]
    fn test_prepare_refuses_wrong_architecture_setup() {
        let f = ReleaseFixture::new();
        build_browser_for(&f, "win-arm64-armv8");
        // Drop an x64 ThoronSetup.exe into an ARM64 build folder: PE check must refuse it before packaging.
        build_setup(&f, "win-x64-sse4");
        f.record(vec![("variant", str_value("win-arm64-armv8"))]);
        let dist = f.root().join("dist-bad-setup");
        let args = f.with_manifest(&[]);
        let (code, _, err) = f.prepare_with(
            &args,
            Prep {
                dist: Some(dist.clone()),
                variant: Some("win-arm64-armv8".into()),
                ..Prep::default()
            },
            |_| {},
        );
        assert_eq!(code, 1);
        assert!(err.contains("ThoronSetup.exe: built for x64, not arm64"), "{err}");
        assert!(!dist.exists());
    }
}
