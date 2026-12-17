// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! What the tests share: scratch folders, throwaway git repositories, and a tool's `main` run with its output
//! kept.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

static COUNT: AtomicUsize = AtomicUsize::new(0);

/// A scratch folder, removed with everything in it at the end.
pub struct Temp(pub PathBuf);

impl Temp {
    pub fn new(name: &str) -> Temp {
        let n = COUNT.fetch_add(1, Ordering::SeqCst);
        let root = std::env::temp_dir().join(format!("thoron-rel-{name}-{}-{n}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        Temp(root)
    }

    pub fn path(&self) -> &Path {
        &self.0
    }

    pub fn join(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
}

fn writable(path: &Path) {
    if let Ok(entries) = fs::read_dir(path) {
        for entry in entries.flatten() {
            let p = entry.path();
            if let Ok(meta) = fs::symlink_metadata(&p) {
                let mut perms = meta.permissions();
                #[allow(clippy::permissions_set_readonly_false)]
                perms.set_readonly(false);
                let _ = fs::set_permissions(&p, perms);
                if meta.is_dir() {
                    writable(&p);
                }
            }
        }
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        if fs::remove_dir_all(&self.0).is_err() {
            writable(&self.0);
            let _ = fs::remove_dir_all(&self.0);
        }
    }
}

/// `data` written at `path`, its folders made.
pub fn put(path: &Path, data: &[u8]) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, data).unwrap();
}

/// A stand-in program (mode 755), written by a shell this test program starts, so that this program never holds it
/// open for writing. Written here, a fork another test thread made meanwhile would hold the write handle until its
/// child runs its own program, and running the stand-in then fails with "Text file busy" (ETXTBSY); a temporary
/// name renamed into place or O_CLOEXEC do not help, as that handle is to the same file.
#[cfg(unix)]
pub fn executable(path: &Path, text: &str) {
    use std::io::Write;
    let mut shell = Command::new("/bin/sh")
        .args(["-c", "cat > \"$1\" && chmod 755 \"$1\"", "sh"])
        .arg(path)
        .stdin(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    shell.stdin.take().unwrap().write_all(text.as_bytes()).unwrap();
    assert!(shell.wait().unwrap().success(), "{}", path.display());
}

/// git in `repo`, as the person `name`; what it printed, trimmed.
pub fn git_as(repo: &Path, name: &str, args: &[&str]) -> String {
    let out = Command::new("git")
        .arg("-C")
        .arg(repo)
        .args([
            "-c",
            &format!("user.name={name}"),
            "-c",
            &format!("user.email={name}@example.org"),
        ])
        .args([
            "-c",
            "commit.gpgsign=false",
            "-c",
            "core.autocrlf=false",
            "-c",
            "tag.gpgsign=false",
        ])
        // the test repositories run no hooks of this computer's git
        .args(["-c", "core.hooksPath=no-hooks"])
        .args(args)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

pub fn git(repo: &Path, args: &[&str]) -> String {
    git_as(repo, "t", args)
}

/// A tool's `main` run on `argv`: its exit status, stdout and stderr.
pub fn run(
    main: fn(&[String], &mut dyn std::io::Write, &mut dyn std::io::Write) -> i32,
    argv: &[&str],
) -> (i32, String, String) {
    let argv: Vec<String> = argv.iter().map(|a| a.to_string()).collect();
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = main(&argv, &mut out, &mut err);
    (
        code,
        String::from_utf8_lossy(&out).into_owned(),
        String::from_utf8_lossy(&err).into_owned(),
    )
}

/// A file's time of last writing, set to `seconds` after now (before now when negative): what a build or a
/// report that was made then has.
pub fn set_written(path: &Path, seconds: i64) {
    let span = std::time::Duration::from_secs(seconds.unsigned_abs());
    let now = std::time::SystemTime::now();
    let at = if seconds < 0 { now - span } else { now + span };
    fs::File::options()
        .write(true)
        .open(path)
        .unwrap()
        .set_modified(at)
        .unwrap();
}

/// A path as text, for a command line.
pub fn arg(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

/// `shutil.copytree(src, dst)`: the folder and everything in it.
pub fn copytree(src: &Path, dst: &Path) {
    fs::create_dir_all(dst).unwrap();
    for entry in fs::read_dir(src).unwrap().flatten() {
        let target = dst.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copytree(&entry.path(), &target);
        } else {
            fs::copy(entry.path(), &target).unwrap();
        }
    }
}
