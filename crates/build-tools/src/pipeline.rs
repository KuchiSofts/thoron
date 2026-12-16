// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! Build pipeline helpers: preflight checks, upstream setup with reject detection, BUILDINFO.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Command;

use regex::Regex;

use crate::py::{self, Failure, Result};
use crate::setup;
use thoron_common::pyargs::{self, Opt, Parser};

/// What the setup is called in its own messages and in the log.
const SETUP_PROG: &str = "thoron-build setup";

pub const DESCRIPTION: &str = "\
Build pipeline helpers: preflight checks, upstream setup with reject detection, BUILDINFO.

    thoron-build pipeline preflight --root C:\\thoron-build --need-gb 250 [--require-wsl-memory-gb 44]
    thoron-build pipeline apply --tree C:\\thoron-build\\upstream-M156 --src C:\\thoron-build\\chromium\\src --profile avx2 [--log FILE]
    thoron-build pipeline buildinfo <thoron-build buildinfo arguments>";

const GB: f64 = 1024.0 * 1024.0 * 1024.0;
const CLOUD_PATH: &str = r"(?i)google ?drive|my ?drive|dropbox|onedrive|icloud|[\\/]box[\\/]|[\\/]mega[\\/]";
const CLOUD_LABEL: &str = r"(?i)google|dropbox|onedrive|icloud|cloud";
const SKIP_DIRS: [&str; 2] = ["out", ".git"];

type PathAnswer<T> = Box<dyn Fn(&Path) -> T>;
type EnvAnswer = Box<dyn Fn(&str) -> Option<String>>;

/// What preflight asks of the computer; tests give their own answers.
pub struct Hooks {
    pub drive_root: PathAnswer<PathBuf>,
    pub volume_label: PathAnswer<Option<String>>,
    /// Free bytes on the drive of an existing folder.
    pub free_bytes: PathAnswer<Result<u64>>,
    pub mem_total_gb: Box<dyn Fn() -> Option<f64>>,
    pub env: EnvAnswer,
}

impl Default for Hooks {
    fn default() -> Hooks {
        Hooks {
            drive_root: Box::new(drive_root),
            volume_label: Box::new(volume_label),
            free_bytes: Box::new(free_bytes),
            mem_total_gb: Box::new(mem_total_gb),
            env: Box::new(|name| std::env::var(name).ok()),
        }
    }
}

/// The root of the drive the path is on (its anchor once resolved).
pub fn drive_root(path: &Path) -> PathBuf {
    let resolved = py::resolve(path);
    let anchor: PathBuf = resolved
        .components()
        .take_while(|c| matches!(c, std::path::Component::Prefix(_) | std::path::Component::RootDir))
        .collect();
    if anchor.as_os_str().is_empty() {
        PathBuf::from("/")
    } else {
        anchor
    }
}

#[cfg(windows)]
fn wide(path: &Path) -> Vec<u16> {
    use std::os::windows::ffi::OsStrExt;
    path.as_os_str().encode_wide().chain([0]).collect()
}

/// The label of the drive (Windows); None elsewhere or when it cannot be read.
pub fn volume_label(path: &Path) -> Option<String> {
    #[cfg(windows)]
    {
        extern "system" {
            fn GetVolumeInformationW(
                root: *const u16,
                name: *mut u16,
                name_size: u32,
                serial: *mut u32,
                max_component: *mut u32,
                flags: *mut u32,
                fs_name: *mut u16,
                fs_name_size: u32,
            ) -> i32;
        }
        let root = wide(&PathBuf::from(py::show(&drive_root(path))));
        let mut name = [0u16; 261];
        // SAFETY: the root is NUL-terminated, the buffer holds 261 characters as told, the rest is null.
        let ok = unsafe {
            GetVolumeInformationW(
                root.as_ptr(),
                name.as_mut_ptr(),
                261,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                0,
            )
        };
        if ok == 0 {
            return None;
        }
        let end = name.iter().position(|c| *c == 0).unwrap_or(name.len());
        Some(String::from_utf16_lossy(&name[..end]))
    }
    #[cfg(not(windows))]
    {
        let _ = path;
        None
    }
}

/// `shutil.disk_usage(path).free`.
pub fn free_bytes(path: &Path) -> Result<u64> {
    #[cfg(windows)]
    {
        extern "system" {
            fn GetDiskFreeSpaceExW(dir: *const u16, caller: *mut u64, total: *mut u64, free: *mut u64) -> i32;
        }
        let dir = wide(path);
        let (mut caller, mut total, mut free) = (0u64, 0u64, 0u64);
        // SAFETY: the path is NUL-terminated and the three outputs are owned here.
        let ok = unsafe { GetDiskFreeSpaceExW(dir.as_ptr(), &mut caller, &mut total, &mut free) };
        if ok == 0 {
            return Err(py::os_error(&std::io::Error::last_os_error(), path));
        }
        Ok(free)
    }
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt;
        #[repr(C)]
        struct StatVfs {
            bsize: u64,
            frsize: u64,
            blocks: u64,
            bfree: u64,
            bavail: u64,
            files: u64,
            ffree: u64,
            favail: u64,
            fsid: u64,
            flag: u64,
            namemax: u64,
            spare: [i32; 6],
        }
        extern "C" {
            fn statvfs(path: *const std::ffi::c_char, buf: *mut StatVfs) -> i32;
        }
        let mut bytes = path.as_os_str().as_bytes().to_vec();
        bytes.push(0);
        // SAFETY: an all-zero StatVfs is a valid value of plain integers.
        let mut buf: StatVfs = unsafe { std::mem::zeroed() };
        // SAFETY: the path is NUL-terminated and the buffer is the 64-bit Linux struct statvfs, owned here.
        let rc = unsafe { statvfs(bytes.as_ptr().cast(), &mut buf) };
        if rc != 0 {
            return Err(py::os_error(&std::io::Error::last_os_error(), path));
        }
        Ok(buf.bavail * buf.frsize)
    }
}

/// The memory WSL gives this Linux, in GB; None where there is no /proc/meminfo.
pub fn mem_total_gb() -> Option<f64> {
    let text = std::fs::read_to_string("/proc/meminfo").ok()?;
    for line in py::splitlines(&text) {
        if line.starts_with("MemTotal:") {
            let kb = py::int(py::split(line).get(1)?)?;
            return Some(kb as f64 / (1024.0 * 1024.0));
        }
    }
    None
}

fn existing_ancestor(path: &Path) -> PathBuf {
    let mut path = py::resolve(path);
    while !path.exists() {
        match path.parent() {
            Some(parent) if parent != path => path = parent.to_path_buf(),
            _ => break,
        }
    }
    path
}

pub fn preflight(
    build_root: &Path,
    need_free_gb: i128,
    require_memory_gb: Option<i128>,
    hooks: &Hooks,
) -> Result<Vec<String>> {
    let text = py::show(build_root);
    let mut problems = Vec::new();
    let cloud_roots: Vec<Option<String>> = ["OneDrive", "OneDriveConsumer", "OneDriveCommercial"]
        .iter()
        .map(|v| (hooks.env)(v))
        .collect();
    let in_cloud = Regex::new(CLOUD_PATH).expect("cloud").is_match(&text)
        || cloud_roots
            .iter()
            .flatten()
            .any(|c| !c.is_empty() && text.to_lowercase().starts_with(&c.to_lowercase()));
    if in_cloud {
        problems.push(format!("build root is in a cloud-synced location: {text}"));
    }
    if let Some(label) = (hooks.volume_label)(build_root) {
        if !label.is_empty() && Regex::new(CLOUD_LABEL).expect("label").is_match(&label) {
            problems.push(format!("build drive is labelled '{label}' (a cloud sync drive)"));
        }
    }
    if text.contains(' ') {
        problems.push("build root contains spaces; Chromium tooling needs a path without spaces".into());
    }
    let free_gb = (hooks.free_bytes)(&existing_ancestor(build_root))? as f64 / GB;
    if free_gb < need_free_gb as f64 {
        problems.push(format!(
            "only {} GB free on the build drive; need at least {need_free_gb} GB",
            py::fixed(free_gb, 0)
        ));
    }
    if let Some(memory_gb) = require_memory_gb {
        let mem = (hooks.mem_total_gb)();
        if mem.is_none_or(|m| m < memory_gb as f64) {
            let shown = mem.map_or("None".to_string(), |m| py::float_repr(py::round(m, 1)));
            problems.push(format!(
                "WSL memory is {shown} GB; raise it to at least {memory_gb} GB first (thoron-build wslconfig raise)"
            ));
        }
    }
    if (hooks.drive_root)(build_root).join(".bzvol").exists() {
        problems.push(
            "warning: this drive is backed up by Backblaze (.bzvol); add a Backblaze exclusion for the build root so \
             build files are not uploaded"
                .into(),
        );
    }
    Ok(problems)
}

/// The `.rej` files below `src` (not in its top-level `out` and `.git` folders), as "/" paths, sorted.
pub fn find_rejects(src: &Path) -> Vec<String> {
    let mut found = Vec::new();
    let mut stack = vec![src.to_path_buf()];
    while let Some(folder) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&folder) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let top = folder == src;
            let name = entry.file_name().to_string_lossy().into_owned();
            if top && SKIP_DIRS.contains(&name.as_str()) {
                continue;
            }
            if entry.file_type().is_ok_and(|t| t.is_dir()) {
                stack.push(path.clone());
            }
            if py::name_matches(&name, "", ".rej") {
                if let Some(rel) = py::relative_to(&path, src) {
                    found.push(py::as_posix(&rel));
                }
            }
        }
    }
    found.sort();
    found
}

/// The environment for the git commands that apply the series: `core.autocrlf` off whatever the PC's git says, so a
/// patched file keeps the LF ends of Chromium's own files. With Git for Windows' default (true), `git apply` writes
/// every file it changes with CRLF ends, and a binary file it adds can be damaged (found by the security-release
/// drill of 2026-11-17).
pub fn git_lf_env(base: &[(String, String)]) -> Result<Vec<(String, String)>> {
    let mut env = base.to_vec();
    let given = env
        .iter()
        .find(|(k, _)| k == "GIT_CONFIG_COUNT")
        .map(|(_, v)| v.clone())
        .unwrap_or("0".into());
    let count = if given.is_empty() {
        0
    } else {
        py::int(&given).ok_or_else(|| {
            Failure::new(
                "ValueError",
                format!("invalid literal for int() with base 10: {}", py::repr(&given)),
            )
        })?
    };
    let mut set = |key: String, value: String| match env.iter_mut().find(|(k, _)| *k == key) {
        Some(pair) => pair.1 = value,
        None => env.push((key, value)),
    };
    set(format!("GIT_CONFIG_KEY_{count}"), "core.autocrlf".into());
    set(format!("GIT_CONFIG_VALUE_{count}"), "false".into());
    set("GIT_CONFIG_COUNT".into(), (count + 1).to_string());
    Ok(env)
}

/// The setup as [`apply_upstream`] runs it: its arguments, the tree it is run from, and the environment of the
/// programs it starts; its exit status and all it wrote, stdout and stderr as one text.
pub type SetupRun<'a> = &'a dyn Fn(&[String], &Path, &[(String, String)]) -> Result<(i64, String)>;

/// The setup.py of an upstream tree when it is another one than `thoron-build setup` was written from (an older or
/// a newer upstream). None: the tree has none, or has one that ours does the work of.
pub fn other_setup_script(upstream_tree: &Path) -> Option<PathBuf> {
    let script = upstream_tree.join(setup::UPSTREAM_SCRIPT);
    if !script.is_file() {
        return None;
    }
    let mut cmd = Command::new("git");
    cmd.args(["hash-object", "--no-filters", "--"]).arg(&script);
    // when git cannot say, the script counts as another one and is run itself, as it always was
    let known = py::run(cmd, None).is_ok_and(|out| {
        let blob = String::from_utf8_lossy(&out.stdout);
        out.status.success() && setup::SETUP_BLOBS.contains(&py::strip(&blob))
    });
    (!known).then_some(script)
}

/// Runs the setup; fails on a non-zero exit or any rejected hunk. `log` keeps the full output. The setup is
/// `thoron-build setup`, the work of upstream's setup.py. A tree that carries another setup.py than that one was
/// written from has its own run instead, as every tree had before: an older upstream still applies as it did, and
/// a newer one applies while its change is carried into `thoron-build setup`.
pub fn apply_upstream(upstream_tree: &Path, src: &Path, profile: &str, log: Option<&Path>) -> Result<()> {
    if let Some(script) = other_setup_script(upstream_tree) {
        let (python, first) = py::python();
        let mut shown = vec![python];
        shown.extend(first);
        shown.extend(["-I".to_string(), py::show(&script)]);
        return apply_with(upstream_tree, src, profile, log, &shown, &|argv, tree, env| {
            let mut cmd = Command::new(&shown[0]);
            cmd.args(&shown[1..]).args(argv).current_dir(tree);
            for (key, value) in env {
                cmd.env(key, OsString::from(value));
            }
            run_merged(cmd)
        });
    }
    // found first, so that a PC without Python ends as it did when setup was a Python program that could not start
    let python = setup::find_python()?;
    apply_upstream_with(upstream_tree, src, profile, log, &|argv, tree, env| {
        let mut console = setup::Merged::new(env.to_vec());
        let code = setup::run_program(
            SETUP_PROG,
            argv,
            &mut console,
            Some(tree),
            &|| Ok(python.clone()),
            &|name| std::env::var(name).ok(),
        );
        Ok((i64::from(code), console.finish()))
    })
}

/// Runs a command with stderr joined to stdout (`stderr=subprocess.STDOUT`), its output read as UTF-8 text with
/// universal newlines.
fn run_merged(mut cmd: Command) -> Result<(i64, String)> {
    let (mut reader, writer, writer2) = py::merged_pipe()?;
    cmd.stdout(writer).stderr(writer2);
    let program = cmd.get_program().to_string_lossy().into_owned();
    let mut child = cmd.spawn().map_err(|e| py::spawn_error(&e, &program))?;
    drop(cmd); // our ends of the pipe's writing side: the reader sees its end when the child is done
    let mut bytes = Vec::new();
    std::io::Read::read_to_end(&mut reader, &mut bytes).map_err(|e| Failure::new("OSError", e.to_string()))?;
    let status = child.wait().map_err(|e| Failure::new("OSError", e.to_string()))?;
    Ok((
        py::returncode(status),
        py::universal_newlines(&String::from_utf8_lossy(&bytes)),
    ))
}

/// [`apply_upstream`] with the setup given (tests give a stand-in for `thoron-build setup`).
pub fn apply_upstream_with(
    upstream_tree: &Path,
    src: &Path,
    profile: &str,
    log: Option<&Path>,
    run_setup: SetupRun,
) -> Result<()> {
    let shown: Vec<String> = SETUP_PROG.split(' ').map(str::to_string).collect();
    apply_with(upstream_tree, src, profile, log, &shown, run_setup)
}

/// The setup run, logged and judged; `shown` is the start of its command line, as the log records it.
fn apply_with(
    upstream_tree: &Path,
    src: &Path,
    profile: &str,
    log: Option<&Path>,
    shown: &[String],
    run_setup: SetupRun,
) -> Result<()> {
    let argv = [
        "--chromium-src".to_string(),
        py::show(src),
        "--thorium-root".into(),
        py::show(upstream_tree),
        format!("--{profile}"),
    ];
    let mut cmd_line = shown.to_vec();
    cmd_line.extend(argv.iter().cloned());
    let base: Vec<(String, String)> = std::env::vars().collect();
    let env = git_lf_env(&base)?;
    // the setup starts in the tree: Python's subprocess failed there before anything ran (Windows: CreateProcess's
    // own error, unnamed; elsewhere the folder it could not change to)
    let errno = match std::fs::metadata(upstream_tree) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Some(if cfg!(windows) { 267 } else { 2 }),
        Ok(m) if !m.is_dir() => Some(if cfg!(windows) { 267 } else { 20 }),
        _ => None,
    };
    if let Some(errno) = errno {
        let error = std::io::Error::from_raw_os_error(errno);
        let named = if cfg!(windows) {
            cmd_line[0].clone()
        } else {
            py::show(upstream_tree)
        };
        return Err(py::spawn_error(&error, &named));
    }
    let (code, output) = run_setup(&argv, upstream_tree, &env)?;
    if let Some(log) = log {
        if let Some(parent) = log.parent().filter(|p| !p.as_os_str().is_empty()) {
            py::mkdirs(parent)?;
        }
        let text = format!("$ {}\n{output}\nexit: {code}\n", py::list2cmdline(&cmd_line));
        py::write_bytes(log, text.as_bytes())?;
    }
    let rejects = find_rejects(src);
    if code != 0 || !rejects.is_empty() {
        let lines = py::splitlines(py::strip(&output));
        let tail = lines[lines.len().saturating_sub(15)..].join("\n");
        let rejected = if rejects.is_empty() {
            "none".to_string()
        } else {
            py::py_list(&rejects)
        };
        return Err(Failure::new(
            "RuntimeError",
            format!("upstream setup failed (exit {code}); rejected: {rejected}\n{tail}"),
        ));
    }
    Ok(())
}

pub fn main(prog: &str, argv: &[String]) -> u8 {
    if argv.first().map(String::as_str) == Some("buildinfo") {
        return crate::buildinfo::main(&format!("{prog} buildinfo"), &argv[1..]);
    }
    let command = |name: &'static str, opts: Vec<Opt>| pyargs::Command {
        name,
        help: None,
        parser: Parser::new(format!("{prog} {name}"), "", opts),
    };
    let preflight_opts = vec![
        Opt::value("--root").required(),
        Opt::value("--need-gb").int(),
        Opt::value("--require-wsl-memory-gb").int(),
    ];
    let apply_opts = vec![
        Opt::value("--tree").required(),
        Opt::value("--src").required(),
        Opt::value("--profile").required(),
        Opt::value("--log").help("write the full setup output to this file"),
    ];
    let parser = Parser::new(prog, DESCRIPTION, Vec::new()).commands(
        Some("cmd"),
        true,
        vec![command("preflight", preflight_opts), command("apply", apply_opts)],
    );
    let a = match parser.parse(argv) {
        Ok(a) => a,
        Err(stop) => return stop.print() as u8,
    };
    if a.get("cmd") == Some("preflight") {
        let numbers = [
            a.get("--need-gb").map_or(Some(250), py::int),
            a.get("--require-wsl-memory-gb").and_then(py::int),
        ];
        let limits = numbers[1].filter(|n| *n != 0);
        let root = PathBuf::from(py::path_str(a.get("--root").unwrap_or("")));
        let problems = match preflight(&root, numbers[0].unwrap_or(250), limits, &Hooks::default()) {
            Ok(problems) => problems,
            Err(failure) => return crate::crash(&failure),
        };
        for problem in &problems {
            println!("{problem}");
        }
        let blocking = problems.iter().filter(|p| !p.starts_with("warning:")).count();
        if blocking == 0 {
            println!("preflight: OK");
            return 0;
        }
        println!("preflight: {blocking} blocking problem(s)");
        return 1;
    }
    let path = |name: &str| PathBuf::from(py::path_str(a.get(name).unwrap_or("")));
    let log = a.get("--log").filter(|l| !l.is_empty()).map(|_| path("--log"));
    match apply_upstream(
        &path("--tree"),
        &path("--src"),
        a.get("--profile").unwrap_or(""),
        log.as_deref(),
    ) {
        Ok(()) => {
            println!("upstream overlay and patch series applied: 0 rejects");
            0
        }
        Err(failure) if failure.is("RuntimeError") => {
            println!("{failure}");
            1
        }
        Err(failure) => crate::crash(&failure),
    }
}
