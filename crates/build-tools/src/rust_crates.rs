// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! Vendor Thoron's Rust crates into a Chromium tree with Chromium's own gnrt tool (ROADMAP P5.14).

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use crate::py::{self, Failure, Result};
use thoron_common::pyargs::{Opt, Parser};

pub const DESCRIPTION: &str = "\
Vendor Thoron's Rust crates into a Chromium tree with Chromium's own gnrt tool (ROADMAP P5.14).

`other/ks-native-adblock-crates.patch` adds adblock-rust to Chromium's crate list (Cargo.toml, the pinned
and checksummed Cargo.lock, gnrt_config.toml and two crate patches). The crate sources and their
BUILD.gn files are too large for a patch, so this tool produces them:
  1. `gnrt vendor` downloads exactly the locked versions (Cargo checks every checksum);
  2. Thoron's crate patches are applied with forward slashes (gnrt passes Windows paths with
     backslashes, which git rejects as invalid);
  3. `gnrt gen` writes the BUILD.gn files;
  4. files gnrt rewrites by mistake (Chromium's hand-written README notes) are put back.
    thoron-build rust-crates --src C:\\thoron-build\\chromium158\\src";

pub const CRATES_IO: &str = "third_party/rust/chromium_crates_io";
/// Thoron's patches in <CRATES_IO>/patches.
pub const PATCHED_CRATES: [&str; 2] = ["seahash-v4", "flatbuffers-v25"];
pub const RESTORE_AFTER_GEN: [&str; 1] = ["third_party/rust/zune_jpeg/v0_5/README.chromium"];
/// LF line ends whatever the PC's git says (Git for Windows defaults core.autocrlf to true).
const GIT_LF: [&str; 2] = ["-c", "core.autocrlf=false"];

pub fn git_apply_args(crate_dir: &str) -> Vec<String> {
    let rel = crate_dir.replace('\\', "/").trim_matches('/').to_string();
    vec![
        "apply".into(),
        format!("-p{}", rel.split('/').count() + 1),
        format!("--directory={rel}"),
    ]
}

pub fn vendor_args() -> Vec<String> {
    let mut args = vec!["vendor".to_string()];
    args.extend(PATCHED_CRATES.iter().map(|c| format!("--no-patches={c}")));
    args
}

/// The environment's PATH with the tree's Rust toolchain and gn first, and DEPOT_TOOLS_WIN_TOOLCHAIN set.
pub fn env(src: &Path) -> Vec<(String, OsString)> {
    // gn must be found too: without it gnrt cannot format the BUILD.gn files it writes
    let buildtools = src
        .join("buildtools")
        .join(if cfg!(windows) { "win" } else { "linux64" });
    let toolchain = src.join("third_party").join("rust-toolchain").join("bin");
    let sep = if cfg!(windows) { ";" } else { ":" };
    let mut path = OsString::from(py::show(&toolchain));
    path.push(sep);
    path.push(py::show(&buildtools));
    path.push(sep);
    path.push(std::env::var_os("PATH").unwrap_or_default());
    let mut out = vec![("PATH".to_string(), path)];
    if std::env::var_os("DEPOT_TOOLS_WIN_TOOLCHAIN").is_none() {
        out.push(("DEPOT_TOOLS_WIN_TOOLCHAIN".into(), OsString::from("0")));
    }
    out
}

/// `shutil.which(name, path=path)`: the program's full path, with Windows' program extensions.
pub fn which(name: &str, path: &OsString) -> Option<String> {
    let path = path.to_string_lossy();
    if path.is_empty() {
        return None;
    }
    // os.pathsep, with no quoting rules (Python splits PATH as it is)
    let mut folders: Vec<String> = path
        .split(if cfg!(windows) { ';' } else { ':' })
        .map(String::from)
        .collect();
    let mut files = vec![name.to_string()];
    if cfg!(windows) {
        // the current folder first, unless NoDefaultCurrentDirectoryInExePath is set (NeedCurrentDirectoryForExePath)
        if name.contains('\\') || std::env::var_os("NoDefaultCurrentDirectoryInExePath").is_none() {
            folders.insert(0, ".".into());
        }
        let pathext = std::env::var("PATHEXT")
            .ok()
            .filter(|p| !p.is_empty())
            .unwrap_or(".COM;.EXE;.BAT;.CMD;.VBS;.JS;.WS;.MSC".into());
        let extensions: Vec<String> = pathext
            .split(';')
            .filter(|e| !e.is_empty())
            .map(|e| e.trim_end_matches('.').to_string())
            .collect();
        files = extensions.iter().map(|e| format!("{name}{e}")).collect();
        if extensions
            .iter()
            .any(|e| name.to_uppercase().ends_with(&e.to_uppercase()))
        {
            files.insert(0, name.to_string());
        }
    }
    let mut seen = Vec::new();
    for folder in folders {
        let normal = if cfg!(windows) {
            folder.replace('/', "\\").to_lowercase()
        } else {
            folder.clone()
        };
        if seen.contains(&normal) {
            continue;
        }
        seen.push(normal);
        for file in &files {
            // os.path.join, which keeps the folder as it is written (`.\gn.EXE`, not pathlib's `gn.EXE`)
            let separators: &[char] = if cfg!(windows) { &['\\', '/', ':'] } else { &['/'] };
            let joined = if folder.is_empty() || folder.ends_with(separators) {
                format!("{folder}{file}")
            } else {
                format!("{folder}{}{file}", std::path::MAIN_SEPARATOR)
            };
            let candidate = Path::new(&joined);
            if candidate.exists() && !candidate.is_dir() && is_executable(candidate) {
                return Some(joined);
            }
        }
    }
    None
}

fn is_executable(path: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::metadata(path).is_ok_and(|m| m.permissions().mode() & 0o111 != 0)
    }
    #[cfg(not(unix))]
    {
        let _ = path;
        true
    }
}

/// `str(subprocess.CalledProcessError)`.
fn called_process_error(args: &[String], code: i64) -> Failure {
    let listed = format!("[{}]", args.iter().map(|a| py::repr(a)).collect::<Vec<_>>().join(", "));
    Failure::new(
        "CalledProcessError",
        format!("Command '{listed}' {}", py::exit_words(code)),
    )
}

/// The program to start: on Windows a relative path with a folder in it (`.\gn.EXE`, which `which` gives for
/// the current folder) is taken from this process's current folder, as CreateProcess does for Python, not from
/// the child's working folder.
fn program_path(program: &str) -> PathBuf {
    let path = PathBuf::from(program);
    if cfg!(windows) && path.is_relative() && program.contains(['\\', '/']) {
        if let Ok(here) = std::env::current_dir() {
            return here.join(path);
        }
    }
    path
}

struct Step<'a> {
    args: Vec<String>,
    cwd: &'a Path,
    env: Option<&'a [(String, OsString)]>,
    input: Option<Vec<u8>>,
    capture: bool,
    check: bool,
}

/// `subprocess.run(args, cwd=..., env=..., input=..., capture_output=..., check=...)`: the exit code.
fn step(s: Step) -> Result<i64> {
    let mut cmd = Command::new(program_path(&s.args[0]));
    cmd.args(&s.args[1..]).current_dir(s.cwd);
    for (key, value) in s.env.into_iter().flatten() {
        cmd.env(key, value);
    }
    let code = if s.capture || s.input.is_some() {
        if !s.capture {
            cmd.stdout(Stdio::inherit()).stderr(Stdio::inherit());
            let mut child = cmd
                .stdin(Stdio::piped())
                .spawn()
                .map_err(|e| py::spawn_error(&e, &s.args[0]))?;
            if let (Some(mut stdin), Some(data)) = (child.stdin.take(), s.input.as_ref()) {
                use std::io::Write;
                let _ = stdin.write_all(data);
            }
            py::returncode(child.wait().map_err(|e| Failure::new("OSError", e.to_string()))?)
        } else {
            py::returncode(py::run(cmd, s.input.as_deref())?.status)
        }
    } else {
        py::returncode(cmd.status().map_err(|e| py::spawn_error(&e, &s.args[0]))?)
    };
    if s.check && code != 0 {
        return Err(called_process_error(&s.args, code));
    }
    Ok(code)
}

pub fn run(src: &Path) -> Result<()> {
    let env = env(src);
    let path = env
        .iter()
        .find(|(k, _)| k == "PATH")
        .map(|(_, v)| v.clone())
        .unwrap_or_default();
    let Some(gn) = which("gn", &path) else {
        return Err(Failure::new(
            "OSError",
            "gn not found in buildtools or PATH; gnrt needs it to format BUILD.gn files",
        ));
    };
    let gnrt_name = if cfg!(windows) { "gnrt.exe" } else { "gnrt" };
    let gnrt = src
        .join("out")
        .join("gnrt")
        .join("target")
        .join("release")
        .join(gnrt_name);
    let gnrt_text = py::show(&gnrt);
    if !gnrt.is_file() {
        // builds gnrt; "help" goes to gnrt itself (a "--" before it reaches gnrt too and is refused on Linux)
        let (python, first) = py::python();
        let mut args = vec![python];
        args.extend(first);
        args.extend(["tools/crates/run_gnrt.py".to_string(), "help".to_string()]);
        step(Step {
            args,
            cwd: src,
            env: Some(&env),
            input: None,
            capture: true,
            check: true,
        })?;
    }
    // Newer gnrt (158.0.8127.65 on) writes the README files in this same step and stops when a patched crate's
    // licence file is not there yet: the crates are downloaded by then, so it goes on with the patches.
    let mut vendor = vec![gnrt_text.clone()];
    vendor.extend(vendor_args());
    step(Step {
        args: vendor,
        cwd: src,
        env: Some(&env),
        input: None,
        capture: false,
        check: false,
    })?;
    for krate in PATCHED_CRATES {
        let folder = src.join(CRATES_IO).join("patches").join(krate);
        let mut patches: Vec<PathBuf> = std::fs::read_dir(&folder)
            .map(|entries| {
                entries
                    .flatten()
                    .filter(|e| py::name_matches(&e.file_name().to_string_lossy(), "", ".patch"))
                    .map(|e| e.path())
                    .collect()
            })
            .unwrap_or_default();
        patches.sort_by(|a, b| py::path_order(a, b));
        for patch in patches {
            let crate_dir = format!("{CRATES_IO}/vendor/{krate}");
            let mut check = vec!["git".to_string()];
            check.extend(GIT_LF.iter().map(|s| s.to_string()));
            check.extend(git_apply_args(&crate_dir));
            let apply = check.clone();
            check.extend(["--check".to_string(), "--reverse".to_string()]);
            let data = py::read_bytes(&patch)?;
            let reversed = step(Step {
                args: check,
                cwd: src,
                env: None,
                input: Some(data.clone()),
                capture: true,
                check: false,
            })?;
            if reversed == 0 {
                continue; // already applied
            }
            step(Step {
                args: apply,
                cwd: src,
                env: None,
                input: Some(data),
                capture: false,
                check: true,
            })?;
        }
    }
    // README files, now that licences exist
    let again = vec![gnrt_text.clone(), "vendor".to_string()];
    step(Step {
        args: again,
        cwd: src,
        env: Some(&env),
        input: None,
        capture: false,
        check: true,
    })?;
    let gen = vec![gnrt_text, "gen".to_string()];
    step(Step {
        args: gen,
        cwd: src,
        env: Some(&env),
        input: None,
        capture: false,
        check: true,
    })?;
    format_build_files(src, &gn)?;
    let mut restore = vec!["git".to_string()];
    restore.extend(GIT_LF.iter().map(|s| s.to_string()));
    restore.extend(["checkout".to_string(), "--".to_string()]);
    restore.extend(RESTORE_AFTER_GEN.iter().map(|s| s.to_string()));
    step(Step {
        args: restore,
        cwd: src,
        env: None,
        input: None,
        capture: false,
        check: true,
    })?;
    Ok(())
}

/// BUILD.gn files under third_party/rust that `git status --porcelain -uall` lists as changed or new.
pub fn changed_rust_build_files(porcelain: &str) -> Vec<String> {
    let mut out: Vec<String> = py::splitlines(porcelain)
        .into_iter()
        .map(|line| py::strip(py::tail_from(line, 3)).replace('\\', "/"))
        .filter(|path| path.starts_with("third_party/rust/") && path.ends_with("/BUILD.gn"))
        .collect();
    out.sort();
    out.dedup();
    out
}

/// gnrt passes gn format paths with mixed separators on Windows, which gn rejects; format here.
pub fn format_build_files(src: &Path, gn: &str) -> Result<()> {
    let args: Vec<String> = ["git", "status", "--porcelain", "-uall", "--", "third_party/rust"]
        .iter()
        .map(|s| s.to_string())
        .collect();
    let mut cmd = Command::new("git");
    cmd.args(&args[1..]).current_dir(src);
    let out = py::run(cmd, None)?;
    if !out.status.success() {
        return Err(called_process_error(&args, py::returncode(out.status)));
    }
    let porcelain = match py::decode_error(&out.stdout) {
        Some(failure) => return Err(failure),
        None => py::universal_newlines(&String::from_utf8_lossy(&out.stdout)),
    };
    let files = changed_rust_build_files(&porcelain);
    for chunk in files.chunks(50) {
        // the full path: on Windows a bare name is looked up in this process's PATH, not the child's
        let mut args = vec![gn.to_string(), "format".to_string()];
        args.extend(chunk.iter().cloned());
        step(Step {
            args,
            cwd: src,
            env: None,
            input: None,
            capture: true,
            check: true,
        })?;
    }
    Ok(())
}

pub fn main(prog: &str, argv: &[String]) -> u8 {
    let a = match Parser::new(prog, DESCRIPTION, vec![Opt::value("--src").required()]).parse(argv) {
        Ok(a) => a,
        Err(stop) => return stop.print() as u8,
    };
    match run(&PathBuf::from(py::path_str(a.get("--src").unwrap_or("")))) {
        Ok(()) => {
            println!("rust crates: vendored and generated");
            0
        }
        Err(failure) if failure.is("CalledProcessError") || failure.is_os() => {
            eprintln!("rust_crates: {failure}");
            1
        }
        Err(failure) => crate::crash(&failure),
    }
}
