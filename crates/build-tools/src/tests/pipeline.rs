// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The tests of `thoron-build pipeline`.

use std::fs;
use std::path::{Path, PathBuf};

use super::{read, write, Temp};
use crate::pipeline::{self, Hooks};
use crate::py::Result;

const GB: u64 = 1024 * 1024 * 1024;

fn env(pairs: &[(&str, &str)]) -> Vec<(String, String)> {
    pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect()
}

fn get<'a>(env: &'a [(String, String)], key: &str) -> &'a str {
    env.iter()
        .find(|(k, _)| k == key)
        .map(|(_, v)| v.as_str())
        .unwrap_or("")
}

#[test]
fn test_the_series_is_applied_with_autocrlf_off() {
    let e = pipeline::git_lf_env(&env(&[("PATH", "x")])).unwrap();
    assert_eq!(
        (
            get(&e, "GIT_CONFIG_COUNT"),
            get(&e, "GIT_CONFIG_KEY_0"),
            get(&e, "GIT_CONFIG_VALUE_0")
        ),
        ("1", "core.autocrlf", "false")
    );
    let more = pipeline::git_lf_env(&env(&[
        ("GIT_CONFIG_COUNT", "2"),
        ("GIT_CONFIG_KEY_0", "a.b"),
        ("GIT_CONFIG_VALUE_0", "1"),
    ]))
    .unwrap();
    assert_eq!(
        (get(&more, "GIT_CONFIG_COUNT"), get(&more, "GIT_CONFIG_KEY_2")),
        ("3", "core.autocrlf")
    );
    assert_eq!(get(&more, "GIT_CONFIG_KEY_0"), "a.b"); // what was set stays
}

#[test]
fn test_apply_hands_it_to_the_series_script() {
    // the series script sees core.autocrlf off: it prints what git would read
    let tmp = Temp::new("thoron-test-");
    let (tree, src) = (tmp.path().join("upstream"), tmp.path().join("src"));
    fs::create_dir(&tree).unwrap();
    fs::create_dir(&src).unwrap();
    write(
        &tree.join("setup.py"),
        "import os\nn = int(os.environ['GIT_CONFIG_COUNT']) - 1\n\
         print(os.environ['GIT_CONFIG_KEY_%d' % n], os.environ['GIT_CONFIG_VALUE_%d' % n])\n",
    );
    let log = tmp.path().join("apply.log");
    pipeline::apply_upstream(&tree, &src, "avx2", Some(&log)).unwrap();
    assert!(read(&log).contains("core.autocrlf false"));
}

struct Drive {
    tmp: Temp,
    clean_drive: PathBuf,
}

impl Drive {
    fn new() -> Drive {
        let tmp = Temp::new("thoron-test-");
        // stands in for a drive root without .bzvol
        let clean_drive = tmp.path().join("drive");
        fs::create_dir(&clean_drive).unwrap();
        Drive { tmp, clean_drive }
    }

    fn hooks(&self, free: u64, mem: Option<f64>) -> Hooks {
        let drive = self.clean_drive.clone();
        Hooks {
            drive_root: Box::new(move |_| drive.clone()),
            volume_label: Box::new(|_| Some("Build SSD".into())),
            free_bytes: Box::new(move |p: &Path| -> Result<u64> {
                if free == u64::MAX {
                    pipeline::free_bytes(p)
                } else {
                    Ok(free)
                }
            }),
            mem_total_gb: Box::new(move || mem),
            env: Box::new(|_| None),
        }
    }

    fn preflight(&self, root: &Path, need: i128, memory: Option<i128>, hooks: Hooks) -> Vec<String> {
        pipeline::preflight(root, need, memory, &hooks).unwrap()
    }
}

#[test]
fn test_preflight_flags_cloud_path_and_spaces() {
    let d = Drive::new();
    let problems = d.preflight(
        &d.tmp.path().join("Google Drive").join("my build"),
        0,
        None,
        d.hooks(u64::MAX, None),
    );
    assert!(problems.len() >= 2, "{problems:?}");
    assert_eq!(
        d.preflight(&d.tmp.path().join("thoron-build"), 0, None, d.hooks(u64::MAX, None)),
        Vec::<String>::new()
    );
}

#[test]
fn test_preflight_warns_on_backblaze_drive() {
    let d = Drive::new();
    fs::create_dir(d.clean_drive.join(".bzvol")).unwrap();
    let problems = d.preflight(&d.tmp.path().join("thoron-build"), 0, None, d.hooks(u64::MAX, None));
    assert_eq!(problems.len(), 1, "{problems:?}");
    assert!(problems[0].starts_with("warning:"));
}

#[test]
fn test_preflight_flags_low_disk() {
    let d = Drive::new();
    let problems = d.preflight(&d.tmp.path().join("thoron-build"), 250, None, d.hooks(100 * GB, None));
    assert_eq!(problems.len(), 1, "{problems:?}");
    assert!(problems[0].contains("250"));
    assert_eq!(problems[0], "only 100 GB free on the build drive; need at least 250 GB");
}

#[test]
fn test_preflight_checks_wsl_memory_when_required() {
    let d = Drive::new();
    let problems = d.preflight(
        &d.tmp.path().join("thoron-build"),
        0,
        Some(44),
        d.hooks(u64::MAX, Some(23.5)),
    );
    assert_eq!(problems.len(), 1, "{problems:?}");
    assert_eq!(
        problems[0],
        "WSL memory is 23.5 GB; raise it to at least 44 GB first (thoron-build wslconfig raise)"
    );
    let none = d.preflight(&d.tmp.path().join("thoron-build"), 0, Some(44), d.hooks(u64::MAX, None));
    assert!(none[0].starts_with("WSL memory is None GB"));
}

#[test]
fn test_find_rejects_lists_rej_files_but_skips_out_and_git() {
    let tmp = Temp::new("thoron-test-");
    let src = tmp.path().join("src");
    for rel in ["a/b.rej", "c/d/e.rej", "out/x/f.rej", ".git/g.rej", "a/ok.cc"] {
        write(&rel.split('/').fold(src.clone(), |p, part| p.join(part)), "x");
    }
    assert_eq!(
        pipeline::find_rejects(&src),
        vec!["a/b.rej".to_string(), "c/d/e.rej".to_string()]
    );
}

#[test]
fn test_apply_upstream_raises_with_rejects() {
    let tmp = Temp::new("thoron-test-");
    let (tree, src) = (tmp.path().join("upstream"), tmp.path().join("src"));
    fs::create_dir(&tree).unwrap();
    fs::create_dir(&src).unwrap();
    write(
        &tree.join("setup.py"),
        "import sys, pathlib\n\
         a = sys.argv\n\
         src = pathlib.Path(a[a.index('--chromium-src') + 1])\n\
         (src / 'a').mkdir(parents=True, exist_ok=True)\n\
         (src / 'a' / 'b.rej').write_text('rejected hunk')\n",
    );
    let log = tmp.path().join("logs").join("apply.log");
    let failure = pipeline::apply_upstream(&tree, &src, "avx2", Some(&log)).expect_err("rejects");
    assert!(failure.is("RuntimeError"));
    assert!(failure.message.contains("a/b.rej"));
    assert!(log.is_file(), "the log is kept when setup fails too");
}

#[test]
fn test_apply_upstream_writes_full_log() {
    let tmp = Temp::new("thoron-test-");
    let (tree, src) = (tmp.path().join("upstream"), tmp.path().join("src"));
    fs::create_dir(&tree).unwrap();
    fs::create_dir(&src).unwrap();
    write(
        &tree.join("setup.py"),
        "import sys\nprint('copied overlay')\nprint('patch series ok', file=sys.stderr)\n",
    );
    let log = tmp.path().join("logs").join("apply.log");
    pipeline::apply_upstream(&tree, &src, "avx2", Some(&log)).unwrap();
    let text = read(&log);
    assert!(text.contains("copied overlay"));
    assert!(text.contains("patch series ok"));
    assert!(text.contains("--avx2")); // the exact command is recorded
}

// --- the setup in Rust ---------------------------------------------------------------------------------------------

#[test]
fn test_another_setup_py_in_the_tree_is_run_itself() {
    // the three tests above give the tree a setup.py of their own: it is run, as every tree's was
    let tmp = Temp::new("thoron-test-");
    let tree = tmp.path().join("upstream");
    fs::create_dir(&tree).unwrap();
    assert_eq!(
        pipeline::other_setup_script(&tree),
        None,
        "no setup.py: thoron-build setup"
    );
    write(&tree.join("setup.py"), "print('a setup of another upstream')\n");
    assert_eq!(pipeline::other_setup_script(&tree), Some(tree.join("setup.py")));

    let src = tmp.path().join("src");
    fs::create_dir(&src).unwrap();
    let log = tmp.path().join("apply.log");
    pipeline::apply_upstream(&tree, &src, "avx2", Some(&log)).unwrap();
    let text = read(&log);
    assert!(
        text.contains("setup.py --chromium-src "),
        "the log names what was run: {text}"
    );
    assert!(text.contains("\na setup of another upstream\n"));
}

#[test]
fn test_apply_runs_thoron_build_setup_from_the_tree_with_autocrlf_off() {
    let tmp = Temp::new("thoron-test-");
    let (tree, src) = (tmp.path().join("upstream"), tmp.path().join("src"));
    fs::create_dir(&tree).unwrap();
    fs::create_dir(&src).unwrap();
    let log = tmp.path().join("logs").join("apply.log");
    pipeline::apply_upstream_with(&tree, &src, "avx2", Some(&log), &|argv, cwd, env| {
        // a path that is not whole counts from upstream's tree, as it did for setup.py
        assert_eq!(cwd, tree.as_path());
        assert_eq!(argv.len(), 5);
        let last: usize = get(env, "GIT_CONFIG_COUNT").parse::<usize>().unwrap() - 1;
        let key = get(env, &format!("GIT_CONFIG_KEY_{last}"));
        let value = get(env, &format!("GIT_CONFIG_VALUE_{last}"));
        Ok((0, format!("copied overlay\n{key} {value}\n")))
    })
    .unwrap();
    let text = read(&log);
    assert!(text.starts_with("$ thoron-build setup --chromium-src "), "{text}");
    assert!(
        text.contains(" --avx2\ncopied overlay\ncore.autocrlf false\n"),
        "{text}"
    );
    assert!(text.ends_with("\nexit: 0\n"));
}

#[test]
fn test_apply_fails_when_thoron_build_setup_does() {
    let tmp = Temp::new("thoron-test-");
    let (tree, src) = (tmp.path().join("upstream"), tmp.path().join("src"));
    fs::create_dir(&tree).unwrap();
    fs::create_dir(&src).unwrap();
    let failure = pipeline::apply_upstream_with(&tree, &src, "avx2", None, &|_, _, _| {
        Ok((
            111,
            "one\nthoron-build setup: Chromium is not a Git checkout: x\n".to_string(),
        ))
    })
    .expect_err("exit 111");
    assert!(failure.is("RuntimeError"));
    assert!(failure
        .message
        .starts_with("upstream setup failed (exit 111); rejected: none\n"));
    assert!(failure.message.ends_with("is not a Git checkout: x"));

    let failure = pipeline::apply_upstream_with(&tree, &src, "avx2", None, &|argv, _, _| {
        let at = argv
            .iter()
            .position(|arg| arg == "--chromium-src")
            .expect("--chromium-src");
        write(&Path::new(&argv[at + 1]).join("a").join("b.rej"), "rejected hunk");
        Ok((0, String::new()))
    })
    .expect_err("rejects");
    assert!(failure.message.contains("a/b.rej"));
}
