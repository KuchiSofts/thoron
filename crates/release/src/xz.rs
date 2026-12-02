// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! xz, through the `xz` program of XZ Utils. The Python tools used Python's lzma module, which is liblzma, the
//! library of that program; `xz --format=xz --check=crc64 -9 --threads=1` is the same single-threaded encoder
//! with the same filters as `lzma.open(..., preset=9)`, so it gives the same bytes. (A multi-threaded run, the
//! default of newer xz, splits the stream into blocks and gives other bytes.) No crate for xz is at hand, and an
//! encoder of our own would not match liblzma's output, so the program is used both ways.
//!
//! The program is found on the search path, and on Windows also where Git for Windows keeps its copy
//! (`mingw64\bin` or `usr\bin` beside Git's `cmd` folder).

use std::fs::File;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};

use crate::run;

fn on_path(name: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    for folder in std::env::split_paths(&path) {
        for candidate in [folder.join(name), folder.join(format!("{name}.exe"))] {
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    None
}

/// The `xz` program, or None when there is none.
pub fn program() -> Option<PathBuf> {
    if let Some(found) = on_path("xz") {
        return Some(found);
    }
    if cfg!(windows) {
        let git = on_path("git")?;
        let root = git.parent()?.parent()?;
        for sub in ["mingw64/bin/xz.exe", "usr/bin/xz.exe"] {
            let candidate = root.join(sub);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    None
}

const MISSING: &str = "the xz program (XZ Utils) is not on the search path: install it (Git for Windows brings one)";

fn command() -> io::Result<Command> {
    program()
        .map(Command::new)
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, MISSING))
}

/// `lzma.compress(data, preset=preset)`: an .xz stream with a CRC64 check.
pub fn compress(data: &[u8], preset: u32) -> io::Result<Vec<u8>> {
    let program = program().ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, MISSING))?;
    let line = vec![
        program.to_string_lossy().into_owned(),
        "--format=xz".into(),
        "--check=crc64".into(),
        format!("-{preset}"),
        "--threads=1".into(),
        "--stdout".into(),
    ];
    let done = run::output(&line, Some(data)).map_err(io::Error::other)?;
    if !done.ok() {
        return Err(io::Error::other(format!(
            "xz stopped: {}",
            run::text(&done.stderr).trim()
        )));
    }
    Ok(done.stdout)
}

/// Why xz data could not be read, in the words of Python's LZMAError.
fn lzma_error(stderr: &str) -> String {
    if stderr.contains("File format not recognized") {
        "Input format not supported by decoder".into()
    } else if stderr.contains("Unexpected end of input") {
        "Compressed data ended before the end-of-stream marker was reached".into()
    } else if stderr.contains("Unsupported options") || stderr.contains("Unsupported filter") {
        "Invalid or unsupported options".into()
    } else if stderr.contains("Memory usage limit") {
        "Memory usage limit exceeded".into()
    } else {
        "Corrupt input data".into()
    }
}

/// Data that could not be decompressed: the `xz` program is missing, or Python's LZMAError text.
#[derive(Debug)]
pub enum XzError {
    Os(io::Error),
    Data(String),
}

impl std::fmt::Display for XzError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            XzError::Os(e) => write!(f, "{e}"),
            XzError::Data(text) => f.write_str(text),
        }
    }
}

/// `lzma.decompress(data)`: .xz or the older .lzma, every stream of it.
pub fn decompress(data: &[u8]) -> Result<Vec<u8>, XzError> {
    if data.is_empty() {
        return Err(XzError::Data(
            "Compressed data ended before the end-of-stream marker was reached".into(),
        ));
    }
    let program = program().ok_or_else(|| XzError::Os(io::Error::new(io::ErrorKind::NotFound, MISSING)))?;
    let line = vec![
        program.to_string_lossy().into_owned(),
        "--decompress".into(),
        "--format=auto".into(),
        "--stdout".into(),
        "--quiet".into(),
    ];
    let done = run::output(&line, Some(data)).map_err(|e| XzError::Os(io::Error::other(e)))?;
    if !done.ok() {
        let mut line = line;
        line.retain(|a| a != "--quiet");
        let said = run::output(&line, Some(data))
            .map(|d| run::text(&d.stderr))
            .unwrap_or_default();
        return Err(XzError::Data(lzma_error(&said)));
    }
    Ok(done.stdout)
}

/// An .xz file being written at the preset's level: what is written to it goes through the `xz` program into the
/// file (Python's `lzma.open(path, "wb", preset=preset)`).
pub struct XzFile {
    child: Child,
    input: Option<std::process::ChildStdin>,
}

impl XzFile {
    pub fn create(path: &Path, preset: u32) -> io::Result<XzFile> {
        let file = File::create(path)?;
        let mut child = command()?
            .args([
                "--format=xz",
                "--check=crc64",
                &format!("-{preset}"),
                "--threads=1",
                "--stdout",
            ])
            .stdin(Stdio::piped())
            .stdout(Stdio::from(file))
            .stderr(Stdio::null())
            .spawn()?;
        let input = child.stdin.take();
        Ok(XzFile { child, input })
    }

    /// The stream ended and the program waited for; an error when it did not end well.
    pub fn finish(mut self) -> io::Result<()> {
        drop(self.input.take());
        let status = self.child.wait()?;
        if !status.success() {
            return Err(io::Error::other(format!("xz stopped with {status}")));
        }
        Ok(())
    }
}

impl Write for XzFile {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        match self.input.as_mut() {
            Some(input) => input.write(data),
            None => Err(io::Error::other("the xz stream is closed")),
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        match self.input.as_mut() {
            Some(input) => input.flush(),
            None => Ok(()),
        }
    }
}

impl Drop for XzFile {
    fn drop(&mut self) {
        drop(self.input.take());
        let _ = self.child.wait();
    }
}
