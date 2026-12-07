// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! Throwaway git repositories for tests (git's read-only object files are made writable before removal).

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};

static NEXT: AtomicUsize = AtomicUsize::new(0);

/// A new empty folder of its own in the temp folder.
pub fn temp_dir() -> PathBuf {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.subsec_nanos());
    let path = std::env::temp_dir().join(format!(
        "thoron-test-{}-{}-{nanos}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::SeqCst)
    ));
    fs::create_dir_all(&path).unwrap();
    path
}

/// Removes a folder even when it holds read-only files.
pub fn remove_tree(path: &Path) {
    if fs::remove_dir_all(path).is_ok() || !path.exists() {
        return;
    }
    fn writable(path: &Path) {
        if let Ok(meta) = fs::symlink_metadata(path) {
            if meta.is_dir() {
                for entry in fs::read_dir(path).into_iter().flatten().flatten() {
                    writable(&entry.path());
                }
            }
            let mut perms = meta.permissions();
            #[allow(clippy::permissions_set_readonly_false)]
            perms.set_readonly(false);
            let _ = fs::set_permissions(path, perms);
        }
    }
    writable(path);
    let _ = fs::remove_dir_all(path);
}

pub struct GitRepo {
    pub path: PathBuf,
    /// the folder as the tools are given it
    pub dir: String,
}

impl GitRepo {
    pub fn new() -> GitRepo {
        let path = temp_dir();
        let dir = path.to_string_lossy().into_owned();
        let repo = GitRepo { path, dir };
        repo.git(&["init", "-q", "-b", "main"]);
        repo
    }

    /// git in the repository; panics when it fails; its output without surrounding white space.
    pub fn git(&self, args: &[&str]) -> String {
        let out = Command::new("git")
            .arg("-C")
            .arg(&self.path)
            .args([
                "-c",
                "user.name=t",
                "-c",
                "user.email=t@example.com",
                "-c",
                "core.autocrlf=false",
            ])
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

    pub fn write(&self, rel: &str, data: &[u8]) {
        let mut full = self.path.clone();
        full.extend(rel.split('/'));
        fs::create_dir_all(full.parent().unwrap()).unwrap();
        fs::write(full, data).unwrap();
    }

    pub fn remove(&self, rel: &str) {
        let mut full = self.path.clone();
        full.extend(rel.split('/'));
        fs::remove_file(full).unwrap();
    }

    pub fn commit(&self, message: &str) -> String {
        self.git(&["add", "-A"]);
        self.git(&["commit", "-q", "-m", message]);
        self.git(&["rev-parse", "HEAD"])
    }

    /// Stages a blob directly in the index (allows names/modes the filesystem cannot hold).
    pub fn add_entry(&self, path: &str, data: &[u8], mode: &str) {
        let mut child = Command::new("git")
            .arg("-C")
            .arg(&self.path)
            .args(["hash-object", "-w", "--stdin"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        child.stdin.take().unwrap().write_all(data).unwrap();
        let out = child.wait_with_output().unwrap();
        assert!(out.status.success());
        let sha = String::from_utf8_lossy(&out.stdout).trim().to_string();
        self.git(&["update-index", "--add", "--cacheinfo", &format!("{mode},{sha},{path}")]);
    }

    pub fn add_gitlink(&self, path: &str, commit_sha: &str) {
        self.git(&[
            "update-index",
            "--add",
            "--cacheinfo",
            &format!("160000,{commit_sha},{path}"),
        ]);
    }

    /// Commits exactly what is staged (no `add -A`, which would drop index-only entries).
    pub fn commit_index(&self, message: &str) -> String {
        self.git(&["commit", "-q", "-m", message]);
        self.git(&["rev-parse", "HEAD"])
    }
}

impl Drop for GitRepo {
    fn drop(&mut self) {
        remove_tree(&self.path);
    }
}
