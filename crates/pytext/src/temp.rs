// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! A temporary folder, as `tempfile.mkdtemp(prefix=...)` makes one, removed with everything in it when dropped.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

/// A new folder in the system's temporary folder; it is removed when this is dropped.
#[derive(Debug)]
pub struct TempDir(PathBuf);

const LETTERS: &[u8] = b"abcdefghijklmnopqrstuvwxyz0123456789_";

fn random_name(prefix: &str) -> String {
    static COUNT: AtomicU64 = AtomicU64::new(0);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos() as u64);
    let mut state = nanos ^ (u64::from(std::process::id()) << 32) ^ COUNT.fetch_add(1, Ordering::Relaxed);
    let mut name = prefix.to_string();
    for _ in 0..8 {
        // xorshift: enough for a name nobody guesses by accident; create_dir refuses one that exists
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        name.push(LETTERS[(state % LETTERS.len() as u64) as usize] as char);
    }
    name
}

impl TempDir {
    /// A new folder named `prefix` and eight random characters.
    pub fn new(prefix: &str) -> io::Result<TempDir> {
        let base = std::env::temp_dir();
        let mut last = None;
        for _ in 0..100 {
            let path = base.join(random_name(prefix));
            match fs::create_dir(&path) {
                Ok(()) => return Ok(TempDir(std::path::absolute(&path).unwrap_or(path))),
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => last = Some(e),
                Err(e) => return Err(e),
            }
        }
        Err(last.unwrap_or_else(|| io::Error::other("no free temporary name")))
    }

    pub fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
