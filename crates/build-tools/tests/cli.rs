// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The program as the lead runs it: its commands, their words on stdout and stderr, and their exit statuses.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

const PROGRAM: &str = env!("CARGO_BIN_EXE_thoron-build");

struct Temp(PathBuf);

impl Temp {
    fn new(name: &str) -> Temp {
        let root = std::env::temp_dir().join(format!("thoron-build-cli-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        Temp(root)
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn run(args: &[&str]) -> (Option<i32>, String, String) {
    let out = Command::new(PROGRAM).args(args).output().unwrap();
    (
        out.status.code(),
        String::from_utf8_lossy(&out.stdout).into(),
        String::from_utf8_lossy(&out.stderr).into(),
    )
}

fn git(cwd: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .args([
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@example.org",
            "-c",
            "core.autocrlf=false",
        ])
        .args(args)
        .current_dir(cwd)
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

#[test]
fn test_help_and_unknown_commands() {
    let (code, out, _) = run(&["--help"]);
    assert_eq!(code, Some(0));
    assert!(out.starts_with("usage: thoron-build [-h]"), "{out}");
    assert!(out.contains("thoron-build source-tree"));
    let (code, short, _) = run(&["-h"]);
    assert_eq!((code, short), (Some(0), out));
    let (code, _, err) = run(&["nothing"]);
    assert_eq!(code, Some(2));
    assert!(err.contains("unknown command nothing"));
    let (code, out, _) = run(&["patch-edit", "--help"]);
    assert_eq!(code, Some(0));
    assert!(out.contains("refs/thoron/<name>"));
    let (code, _, err) = run(&["patch-edit", "push", "--src", "x"]);
    assert_eq!(code, Some(2));
    assert!(
        err.ends_with("thoron-build patch-edit push: error: the following arguments are required: --tree, --patch\n")
    );
    let (code, _, err) = run(&["source-tree"]);
    assert_eq!(code, Some(2));
    assert!(err.contains("error: the following arguments are required: cmd"));
}

#[test]
fn test_source_tree_round_trip_prints_the_tree() {
    let t = Temp::new("source");
    let repo = t.0.join("repo");
    fs::create_dir(&repo).unwrap();
    git(&repo, &["init", "-q", "-b", "main"]);
    fs::write(repo.join("a.patch"), b"upstream\n").unwrap();
    git(&repo, &["add", "-A"]);
    git(&repo, &["commit", "-q", "-m", "upstream"]);
    let base = git(&repo, &["rev-parse", "HEAD"]);
    fs::write(repo.join("a.patch"), b"ours\n").unwrap();
    git(&repo, &["commit", "-q", "-a", "-m", "ours"]);
    let tree = git(&repo, &["rev-parse", "HEAD^{tree}"]);
    let source = t.0.join("source");
    let (repo_s, source_s) = (
        repo.to_string_lossy().into_owned(),
        source.to_string_lossy().into_owned(),
    );
    let (code, out, _) = run(&[
        "source-tree",
        "export",
        "--tree",
        &repo_s,
        "--base",
        &base,
        "--out",
        &source_s,
        "--chromium",
        "1.2.3.4",
        "--repository",
        "https://example.org/upstream.git",
    ]);
    assert_eq!(code, Some(0));
    assert_eq!(
        out,
        format!(
            "source tree: 1 files of ours (0 withheld), 0 removed, on upstream {}; tree {tree}\n",
            &base[..12]
        )
    );
    let record = fs::read_to_string(source.join("UPSTREAM.json")).unwrap();
    assert!(record.starts_with("{\n  \"repository\": \"https://example.org/upstream.git\",\n  \"commit\": "));
    assert!(record.ends_with("  \"changed\": 1,\n  \"removed\": 0\n}\n"));
    let (code, out, _) = run(&["source-tree", "verify", "--upstream", &repo_s, "--source", &source_s]);
    assert_eq!((code, out), (Some(0), format!("source tree: verified, tree {tree}\n")));
    fs::write(source.join("overlay").join("a.patch"), b"tampered\n").unwrap();
    let (code, out, _) = run(&["source-tree", "verify", "--upstream", &repo_s, "--source", &source_s]);
    assert_eq!(code, Some(1));
    assert!(out.starts_with("source tree: the source does not match its record: it makes tree "));
    assert!(out.ends_with(&format!("UPSTREAM.json says {tree}\n")));
}

#[test]
fn test_release_args_words() {
    let t = Temp::new("args");
    let args = t.0.join("args.gn");
    fs::write(&args, "enable_rlz = true\n").unwrap();
    let args_s = args.to_string_lossy().into_owned();
    let (code, out, err) = run(&["release-args", "check", "--args", &args_s, "--platform", "win"]);
    assert_eq!(code, Some(1));
    assert_eq!(out, "release args: 11 problem(s)\n");
    assert!(err.starts_with("release_args: enable_rlz must be false (Google's RLZ"));
    let (code, _, err) = run(&["release-args", "check", "--args", &args_s, "--platform", "mac"]);
    assert_eq!(code, Some(2));
    assert!(err.ends_with("error: argument --platform: invalid choice: 'mac' (choose from win, linux)\n"));
}

#[test]
fn test_wslconfig_show_prints_a_python_dict() {
    let t = Temp::new("wsl");
    let cfg = t.0.join(".wslconfig");
    fs::write(&cfg, b"[wsl2]\r\nmemory = 24GB \r\nswap=8GB\r\n[other]\r\nx=1\r\n").unwrap();
    let (code, out, _) = run(&["wslconfig", "show", "--path", &cfg.to_string_lossy()]);
    assert_eq!((code, out.as_str()), (Some(0), "{'memory': '24GB', 'swap': '8GB'}\n"));
    let (code, _, err) = run(&["wslconfig", "restore", "--path", &cfg.to_string_lossy()]);
    assert_eq!(
        (code, err.as_str()),
        (Some(2), "restore needs the backup path printed by 'raise'\n")
    );
}

#[test]
fn test_a_python_exception_ends_as_its_last_traceback_line() {
    let t = Temp::new("crash");
    let missing = t.0.join("missing");
    let (code, out, err) = run(&[
        "rebase-report",
        "--tree",
        &missing.to_string_lossy(),
        "--src",
        ".",
        "--out",
        "x.md",
        "--chromium",
        "1",
    ]);
    assert_eq!(code, Some(1));
    assert_eq!(out, "");
    assert!(
        err.starts_with("FileNotFoundError: [Errno 2] No such file or directory: '"),
        "{err}"
    );
}

/// The help of a command of pipeline has no description, as argparse's subparsers have none (Python's words).
#[test]
fn test_pipeline_command_help_as_python() {
    let (code, out, _) = run(&["pipeline", "preflight", "--help"]);
    assert_eq!(code, Some(0));
    assert_eq!(
        out.replace("\r\n", "\n"),
        "usage: thoron-build pipeline preflight [-h] --root ROOT [--need-gb NEED_GB]\n                                       \
         [--require-wsl-memory-gb REQUIRE_WSL_MEMORY_GB]\n\noptions:\n  -h, --help            show this help message \
         and exit\n  --root ROOT\n  --need-gb NEED_GB\n  --require-wsl-memory-gb REQUIRE_WSL_MEMORY_GB\n"
    );
}

/// A tree that is not there: the error subprocess raises (Windows: CreateProcess's own, Python's class for it).
#[test]
fn test_pipeline_apply_without_tree_as_python() {
    let t = Temp::new("notree");
    let tree = t.0.join("tree");
    let src = t.0.join("src");
    let (tree_text, src_text) = (tree.to_string_lossy(), src.to_string_lossy());
    let (code, out, err) = run(&[
        "pipeline",
        "apply",
        "--tree",
        &tree_text,
        "--src",
        &src_text,
        "--profile",
        "avx2",
    ]);
    assert_eq!((code, out.as_str()), (Some(1), ""));
    let expected = if cfg!(windows) {
        "NotADirectoryError: [WinError 267] The directory name is invalid\n".to_string()
    } else {
        format!("FileNotFoundError: [Errno 2] No such file or directory: '{tree_text}'\n")
    };
    assert_eq!(err.replace("\r\n", "\n"), expected);
}

#[test]
fn buildinfo_requires_the_environment_beside_the_build_args() {
    let t = Temp::new("toolchain");
    let src = t.0.join("src");
    let out = src.join("out/release");
    fs::create_dir_all(&out).unwrap();
    fs::create_dir_all(src.join("chrome")).unwrap();
    fs::write(src.join("chrome/VERSION"), "MAJOR=160\nMINOR=0\nBUILD=8195\nPATCH=80\n").unwrap();
    fs::write(out.join("args.gn"), "target_cpu = \"x64\"\n").unwrap();
    fs::write(out.join("environment.x64"), "TEMP=private-folder\0\0").unwrap();
    let record = t.0.join("BUILDINFO.json");
    let (code, stdout, stderr) = run(&[
        "pipeline",
        "buildinfo",
        "--root",
        t.0.to_str().unwrap(),
        "--src",
        src.to_str().unwrap(),
        "--repo",
        t.0.to_str().unwrap(),
        "--upstream-ref",
        "u",
        "--variant",
        "win-x64-avx2",
        "--args",
        out.join("args.gn").to_str().unwrap(),
        "--out",
        record.to_str().unwrap(),
        "--started",
        "1",
        "--finished",
        "2",
    ]);
    assert!(stderr.contains("environment.x64"), "{stderr}");
    assert_eq!((code, stdout.as_str()), (Some(1), ""));
    assert!(!stderr.contains("private-folder"));
    assert!(!record.exists());
}

/// BUILDINFO's times as Python's datetime gives them on this system (Windows: 1970 to 3000 only).
#[test]
fn test_buildinfo_time_out_of_range_as_python() {
    let t = Temp::new("epoch");
    let src = t.0.join("src");
    fs::create_dir_all(src.join("chrome")).unwrap();
    fs::write(
        src.join("chrome").join("VERSION"),
        "MAJOR=1\nMINOR=2\nBUILD=3\nPATCH=4\n",
    )
    .unwrap();
    fs::write(t.0.join("args.gn"), "").unwrap();
    let p = |name: &str| t.0.join(name).to_string_lossy().into_owned();
    let (code, out, err) = run(&[
        "buildinfo",
        "--root",
        &p("."),
        "--src",
        &p("src"),
        "--repo",
        &p("."),
        "--upstream-ref",
        "u",
        "--variant",
        "win-x64-avx2",
        "--args",
        &p("args.gn"),
        "--out",
        &p("o.json"),
        "--started",
        "-86400.5",
        "--finished",
        "253402300800",
    ]);
    assert_eq!((code, out.as_str()), (Some(1), ""));
    let expected = if cfg!(windows) {
        "OSError: [Errno 22] Invalid argument\n"
    } else {
        "ValueError: year 10000 is out of range\n"
    };
    assert_eq!(err.replace("\r\n", "\n"), expected);
}

/// The other commands' help has no description either (Python's words, byte for byte).
#[test]
fn test_command_help_has_no_description_as_python() {
    let lines = |lines: &[&str]| lines.iter().map(|l| format!("{l}\n")).collect::<String>();
    let source = format!("{}SOURCE", " ".repeat(39));
    let cases: [(&[&str], String); 3] = [
        (
            &["release-args", "check", "--help"],
            lines(&[
                "usage: thoron-build release-args check [-h] --args ARGS --platform {win,linux}",
                "",
                "options:",
                "  -h, --help            show this help message and exit",
                "  --args ARGS",
                "  --platform {win,linux}",
            ]),
        ),
        (
            &["source-tree", "verify", "--help"],
            lines(&[
                "usage: thoron-build source-tree verify [-h] --upstream UPSTREAM --source",
                &source,
                "",
                "options:",
                "  -h, --help           show this help message and exit",
                "  --upstream UPSTREAM  a clone that has the pinned commit",
                "  --source SOURCE",
            ]),
        ),
        (
            &["patch-edit", "snapshot", "--help"],
            lines(&[
                "usage: thoron-build patch-edit snapshot [-h] --src SRC [--name NAME]",
                "",
                "options:",
                "  -h, --help   show this help message and exit",
                "  --src SRC",
                "  --name NAME",
            ]),
        ),
    ];
    for (args, expected) in cases {
        let (code, out, _) = run(args);
        assert_eq!((code, out.replace("\r\n", "\n")), (Some(0), expected), "{args:?}");
    }
}

// Without a home folder Python's wslconfig stopped before reading its command line (its --path default).
#[test]
fn test_wslconfig_without_home_as_python() {
    let mut cmd = Command::new(PROGRAM);
    cmd.args(["wslconfig", "--help"]);
    for name in ["USERPROFILE", "HOMEPATH", "HOMEDRIVE"] {
        cmd.env_remove(name);
    }
    if cfg!(windows) {
        let out = cmd.output().unwrap();
        assert_eq!(out.status.code(), Some(1));
        assert_eq!(
            String::from_utf8_lossy(&out.stderr).replace("\r\n", "\n"),
            "RuntimeError: Could not determine home directory.\n"
        );
    } else {
        let out = cmd.env("HOME", "~nobody").output().unwrap();
        assert_eq!(out.status.code(), Some(1));
    }
}

/// A file where a folder must be made: Path.mkdir's error names that file, os.mkdir's way (Windows: WinError 183).
#[test]
fn test_release_args_out_under_a_file_as_python() {
    let t = Temp::new("underfile");
    fs::write(t.0.join("up.gn"), "a = 1\n").unwrap();
    fs::write(t.0.join("f"), "x").unwrap();
    let p = |name: &str| t.0.join(name).to_string_lossy().into_owned();
    let out = t.0.join("f").join("x").join("args.gn");
    let (code, stdout, err) = run(&[
        "release-args",
        "compose",
        "--upstream",
        &p("up.gn"),
        "--platform",
        "win",
        "--source",
        "s",
        "--out",
        &out.to_string_lossy(),
    ]);
    assert_eq!((code, stdout.as_str()), (Some(2), ""));
    let file = p("f");
    let expected = if cfg!(windows) {
        format!(
            "release_args: [WinError 183] Cannot create a file when that file already exists: '{}'\n",
            file.replace('\\', "\\\\")
        )
    } else {
        // Python on Linux: mkdir of f/x under the file f is NotADirectoryError, naming f/x
        format!(
            "release_args: [Errno 20] Not a directory: '{}'\n",
            t.0.join("f").join("x").to_string_lossy()
        )
    };
    assert_eq!(err.replace("\r\n", "\n"), expected);
}

#[test]
fn test_setup_reads_its_command_line_as_setup_py_did() {
    let (code, _, err) = run(&["setup", "--mac", "--woa"]);
    assert_eq!(code, Some(2));
    assert!(
        err.ends_with("thoron-build setup: error: argument --woa: not allowed with argument --mac/--macos\n"),
        "{err}"
    );
    let (code, out, _) = run(&["setup-resume", "--help"]);
    assert_eq!(code, Some(0));
    assert!(out.starts_with("usage: thoron-build setup-resume [-h]"), "{out}");
}

#[test]
fn test_win_env_prints_lines_for_powershell_and_writes_its_git_config() {
    let tmp = Temp::new("win-env");
    let root = tmp.0.join("build");
    let (code, out, err) = run(&["win-env", "--build-root", &root.to_string_lossy()]);
    if !cfg!(windows) {
        // elsewhere it refuses, and makes nothing
        assert_eq!((code, out.as_str()), (Some(1), ""));
        assert_eq!(
            err,
            "thoron-build win-env: the Windows build environment is for Windows only\n"
        );
        assert!(!root.exists());
        return;
    }
    assert_eq!((code, err.as_str()), (Some(0), ""));
    assert!(out.starts_with("$env:THORON_BUILD_ROOT = "), "{out}");
    let last = out.lines().last().unwrap_or_default();
    assert!(last.starts_with("Write-Host "), "{out}");
    assert!(out.is_ascii(), "the window reads it in its own code page");
    let config = fs::read_to_string(root.join("gitconfig")).unwrap();
    assert!(config.starts_with("[include]\n\tpath = \"") && config.ends_with("\n\tfscache = true"));

    // a build root that is a file: nothing for PowerShell to run
    let file = tmp.0.join("a file");
    fs::write(&file, "").unwrap();
    let (code, out, err) = run(&["win-env", "--build-root", &file.to_string_lossy()]);
    assert_eq!((code, out.as_str()), (Some(1), ""));
    assert!(
        err.starts_with("thoron-build win-env: cannot make the folder "),
        "{err}"
    );
}
