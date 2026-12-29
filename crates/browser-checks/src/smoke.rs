// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! Smoke-test a freshly built browser: fresh throwaway profile, sandbox always on, local page only.
//!
//! Fails on a non-zero exit, any crash dump, a missing or empty smoke result (the page script did not
//! run), any required capability (JS, WebGL, H.264, HEVC, AV1, JPEG XL) not reported true, or (on
//! Windows) a sandbox that is not in force: every renderer of the browser must run below Medium
//! integrity and no child process may carry --no-sandbox. The sandbox is checked by reading each
//! process's security token, not by trusting switches.
//!
//! WebGL on a machine without a usable GPU (a virtual machine, WSL without its GPU): Chromium 159 no longer falls
//! back to software rendering by itself (SwiftShader compiles code at run time, which is attack surface), and
//! Thoron keeps that. When WebGL is the only capability missing, the page is opened once more with
//! --enable-unsafe-swiftshader: if WebGL works then, it is built in and works, and the result says that this
//! machine has no GPU for it (`webgl_software_only`); if it still fails, the smoke test fails.
//!
//! On Windows, run it from a normal window. With User Account Control on, a browser started from an administrator
//! window starts itself again without administrator rights (Chromium's `MaybeAutoDeElevate`) and the process
//! started here ends at once with exit code 0: its output and its processes are out of reach, and the failure
//! says so (the smoke test asks its own token what Chromium asks: is it an administrator's full one). The check does not stop that restart, because a browser running as administrator is not the one
//! that ships.
//! ```text
//!     thoron-browser-checks smoke --browser out\thoron\chrome.exe --work C:\thoron-build\smoke\win
//!         --jxl-sample <chromium src>\third_party\libjxl\src\testdata\...\<small>.jxl
//! ```

use crate::html;
use crate::system::{self, Ran};
use crate::value::{self, Int, LoadError, Text, Value, MOST_DEPTH};
use crate::Uncaught;
use base64::Engine;
use regex::Regex;
use std::collections::HashMap;
use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use thoron_common::pyint;

/// The module's text, which `--help` shows.
pub const DOC: &str = "\
Smoke-test a freshly built browser: fresh throwaway profile, sandbox always on, local page only.

Fails on a non-zero exit, any crash dump, a missing or empty smoke result (the page script did not
run), any required capability (JS, WebGL, H.264, HEVC, AV1, JPEG XL) not reported true, or (on
Windows) a sandbox that is not in force: every renderer of the browser must run below Medium
integrity and no child process may carry --no-sandbox. The sandbox is checked by reading each
process's security token, not by trusting switches.

WebGL on a machine without a usable GPU (a virtual machine, WSL without its GPU): Chromium 159 no longer falls
back to software rendering by itself (SwiftShader compiles code at run time, which is attack surface), and
Thoron keeps that. When WebGL is the only capability missing, the page is opened once more with
--enable-unsafe-swiftshader: if WebGL works then, it is built in and works, and the result says that this
machine has no GPU for it (`webgl_software_only`); if it still fails, the smoke test fails.
    thoron-browser-checks smoke --browser out\\thoron\\chrome.exe --work C:\\thoron-build\\smoke\\win
        --jxl-sample <chromium src>\\third_party\\libjxl\\src\\testdata\\...\\<small>.jxl
";

/// What the page must report, each one true.
pub const REQUIRED: [&str; 6] = ["js", "webgl", "h264", "hevc", "av1", "jxl"];
/// The page (tools/build/smoke_page.html, where a person can open it too); the sample goes in its place.
const PAGE_TEMPLATE: &str = include_str!("../../../tools/build/smoke_page.html");
/// Where Chromium writes crash dumps in a profile: Windows, Linux.
const CRASH_DIRS: [&[&str]; 2] = [&["Crashpad", "reports"], &["Crash Reports"]];
/// The switch for WebGL in software, tried when it is all that is missing.
pub const SOFTWARE_WEBGL: &str = "--enable-unsafe-swiftshader";
pub const MEDIUM_INTEGRITY: u32 = 0x2000;

fn result_re() -> &'static Regex {
    static RESULT_RE: OnceLock<Regex> = OnceLock::new();
    RESULT_RE.get_or_init(|| Regex::new(r#"(?s)<pre id="result">(.*?)</pre>"#).expect("the pattern is valid"))
}

/// One process: its id, its parent's id and its command line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Proc {
    pub pid: i64,
    pub ppid: i64,
    pub cmd: String,
}

/// What Linux says of a process's sandbox: its Seccomp mode and its PID namespace.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProcInfo {
    pub seccomp: Int,
    pub pidns: OsString,
}

/// The page with the JPEG XL sample in it, written into `work_dir` as Python wrote a text file.
fn render_page(work_dir: &Path, jxl_sample: Option<&Path>) -> Result<PathBuf, Uncaught> {
    let sample = match jxl_sample {
        Some(path) => {
            let bytes = fs::read(path).map_err(|error| system::open_error(&error, path.as_os_str()))?;
            base64::engine::general_purpose::STANDARD.encode(bytes)
        }
        None => String::new(),
    };
    let page = work_dir.join("smoke_page.html");
    let mut text = PAGE_TEMPLATE
        .replace("\r\n", "\n")
        .replace('\r', "\n")
        .replace("__JXL_BASE64__", &sample);
    if cfg!(windows) {
        text = text.replace('\n', "\r\n");
    }
    fs::write(&page, text).map_err(|error| system::open_error(&error, page.as_os_str()))?;
    Ok(page)
}

/// The name of an integrity level (`_LEVELS.get(rid, hex(rid))`): Untrusted, Low, Medium, High, System.
pub fn level_name(level: u32) -> String {
    match level {
        0x0000 => "Untrusted".into(),
        0x1000 => "Low".into(),
        0x2000 => "Medium".into(),
        0x3000 => "High".into(),
        0x4000 => "System".into(),
        other => format!("{other:#x}"),
    }
}

/// Mandatory integrity level of a Windows process (0x0000 Untrusted ... 0x4000 System), or None.
#[cfg(windows)]
pub fn integrity_rid(pid: i64) -> Option<u32> {
    use std::ffi::c_void;
    type Handle = *mut c_void;
    extern "system" {
        fn OpenProcess(access: u32, inherit: i32, pid: u32) -> Handle;
        fn CloseHandle(handle: Handle) -> i32;
    }
    #[link(name = "advapi32")]
    extern "system" {
        fn OpenProcessToken(process: Handle, access: u32, token: *mut Handle) -> i32;
        fn GetTokenInformation(token: Handle, class: u32, info: *mut c_void, length: u32, returned: *mut u32) -> i32;
        fn GetSidSubAuthorityCount(sid: *mut c_void) -> *mut u8;
        fn GetSidSubAuthority(sid: *mut c_void, index: u32) -> *mut u32;
    }
    const PROCESS_QUERY_LIMITED_INFORMATION: u32 = 0x1000;
    const TOKEN_QUERY: u32 = 0x0008;
    const TOKEN_INTEGRITY_LEVEL: u32 = 25;

    let pid = u32::try_from(pid).ok()?;
    // SAFETY: OpenProcess takes no pointers; a null handle is checked before use.
    let process = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
    if process.is_null() {
        return None;
    }
    let mut token: Handle = std::ptr::null_mut();
    // SAFETY: `process` is the handle opened above; `token` lives through the call.
    let opened = unsafe { OpenProcessToken(process, TOKEN_QUERY, &mut token) };
    let level = if opened == 0 {
        None
    } else {
        let mut size: u32 = 0;
        // SAFETY: with no buffer and a length of 0 the call only writes the size it needs into `size`.
        unsafe { GetTokenInformation(token, TOKEN_INTEGRITY_LEVEL, std::ptr::null_mut(), 0, &mut size) };
        // u64s: the label holds a pointer, which needs their alignment
        let mut buffer = vec![0u64; (size as usize).div_ceil(8).max(1)];
        // SAFETY: `buffer` holds at least `size` bytes and lives through the call.
        let read = unsafe {
            GetTokenInformation(
                token,
                TOKEN_INTEGRITY_LEVEL,
                buffer.as_mut_ptr().cast(),
                size,
                &mut size,
            )
        };
        let level = if read == 0 {
            None
        } else {
            // TOKEN_MANDATORY_LABEL: its first field is the label's SID, which points into `buffer`
            // SAFETY: `buffer` starts with that pointer, written by the call above and suitably aligned.
            let sid = unsafe { buffer.as_ptr().cast::<*mut c_void>().read() };
            // SAFETY: `sid` is the valid SID inside `buffer`, which lives on; both calls return pointers into
            // it, checked for null before they are read.
            unsafe {
                let count = GetSidSubAuthorityCount(sid);
                if count.is_null() || *count == 0 {
                    None
                } else {
                    let rid = GetSidSubAuthority(sid, u32::from(*count) - 1);
                    (!rid.is_null()).then(|| *rid)
                }
            }
        };
        // SAFETY: `token` was opened above and is closed once.
        unsafe { CloseHandle(token) };
        level
    };
    // SAFETY: `process` was opened above and is closed once.
    unsafe { CloseHandle(process) };
    level
}

/// Elsewhere no Windows token can be read.
#[cfg(not(windows))]
pub fn integrity_rid(_pid: i64) -> Option<u32> {
    None
}

/// All processes with pid, parent pid and command line (Windows, via CIM: WMI's Win32_Process, given 60 s to
/// answer). When WMI cannot list them there are none, as the PowerShell that read them printed none then.
pub fn list_processes() -> Result<Vec<Proc>, Uncaught> {
    use thoron_win32_process::{list, Error};
    match list(Some(std::time::Duration::from_secs(60))) {
        Ok(found) => Ok(found
            .into_iter()
            .map(|p| Proc {
                pid: i64::from(p.process_id),
                ppid: i64::from(p.parent_process_id),
                cmd: p.command_line.unwrap_or_default(),
            })
            .collect()),
        Err(Error::Failed(_)) => Ok(Vec::new()),
        Err(e @ Error::TimedOut(_)) => Err(Uncaught(format!("subprocess.TimeoutExpired: {e}"))),
        // elsewhere it ends as it did when no PowerShell could be started for it
        Err(Error::NotWindows) => Err(system::os_error(
            &std::io::Error::from_raw_os_error(2),
            Some("powershell".as_ref()),
        )),
    }
}

/// The processes the browser started, and theirs, in the order Python found them.
fn process_tree(browser_pid: i64, procs: &[Proc]) -> Vec<Proc> {
    let mut children: HashMap<i64, Vec<&Proc>> = HashMap::new();
    for p in procs {
        children.entry(p.ppid).or_default().push(p);
    }
    let mut tree: Vec<Proc> = Vec::new();
    let mut todo = vec![browser_pid];
    while let Some(pid) = todo.pop() {
        for child in children.get(&pid).map(Vec::as_slice).unwrap_or_default() {
            if child.pid != browser_pid && !tree.contains(child) {
                tree.push((*child).clone());
                todo.push(child.pid);
            }
        }
    }
    tree
}

/// Problems with the sandbox of the browser's process tree (empty list: sandbox in force).
pub fn sandbox_report(
    browser_pid: i64,
    list_processes: &dyn Fn() -> Result<Vec<Proc>, Uncaught>,
    integrity: &dyn Fn(i64) -> Option<u32>,
) -> Result<Vec<String>, Uncaught> {
    let tree = process_tree(browser_pid, &list_processes()?);
    let mut problems: Vec<String> = tree
        .iter()
        .filter(|p| p.cmd.contains("--no-sandbox"))
        .map(|p| format!("process {} runs with --no-sandbox", p.pid))
        .collect();
    let renderers: Vec<&Proc> = tree.iter().filter(|p| p.cmd.contains("--type=renderer")).collect();
    if renderers.is_empty() {
        problems.push("no renderer process found, so the sandbox could not be checked".into());
    }
    for r in renderers {
        match integrity(r.pid) {
            None => problems.push(format!("renderer {}: integrity level could not be read", r.pid)),
            Some(level) if level >= MEDIUM_INTEGRITY => problems.push(format!(
                "renderer {} runs at {} integrity (not sandboxed)",
                r.pid,
                level_name(level)
            )),
            Some(_) => {}
        }
    }
    Ok(problems)
}

/// A file read as Python's read_text() reads it on Linux (UTF-8, every line end "\n"), or None.
fn read_text(path: &Path) -> Option<String> {
    let bytes = fs::read(path).ok()?;
    let text = String::from_utf8(bytes).ok()?;
    Some(text.replace("\r\n", "\n").replace('\r', "\n"))
}

/// Linux: every process with its parent and command line, from /proc.
pub fn linux_processes() -> Result<Vec<Proc>, Uncaught> {
    let root = Path::new("/proc");
    let entries = fs::read_dir(root).map_err(|error| system::os_error(&error, Some(root.as_os_str())))?;
    let mut procs = Vec::new();
    for entry in entries.flatten() {
        let name = Text::from_os(&entry.file_name());
        let Some(name) = name
            .as_str()
            .filter(|n| !n.is_empty() && n.chars().all(|c| thoron_common::python::digit(c).is_some()))
        else {
            continue;
        };
        let dir = entry.path();
        let found = (|| {
            let stat = read_text(&dir.join("stat"))?;
            let after = stat.rsplit_once(')')?.1;
            let ppid = pyint::int_str(after.split_whitespace().collect::<Vec<_>>().get(1)?).ok()?;
            let cmdline = fs::read(dir.join("cmdline")).ok()?;
            let cmd = String::from_utf8_lossy(
                &cmdline
                    .iter()
                    .map(|b| if *b == 0 { b' ' } else { *b })
                    .collect::<Vec<_>>(),
            )
            .into_owned();
            let pid = pyint::int_str(name).ok()?;
            Some(Proc {
                pid: pid.to_i64()?,
                ppid: ppid.to_i64()?,
                cmd,
            })
        })();
        procs.extend(found);
    }
    Ok(procs)
}

/// Linux: a process's Seccomp mode and PID namespace, or None.
pub fn linux_proc_info(pid: i64) -> Option<ProcInfo> {
    static SECCOMP: OnceLock<Regex> = OnceLock::new();
    let seccomp = SECCOMP.get_or_init(|| Regex::new(r"(?m)^Seccomp:\s*(\d+)").expect("the pattern is valid"));
    let status = read_text(Path::new(&format!("/proc/{pid}/status")))?;
    let found = seccomp.captures(&status)?;
    let seccomp = pyint::int_str(&found[1]).ok()?;
    let pidns = fs::read_link(format!("/proc/{pid}/ns/pid")).ok()?.into_os_string();
    Some(ProcInfo { seccomp, pidns })
}

/// Linux: every renderer must run under a seccomp-BPF filter (Seccomp: 2) and in its own PID
/// namespace (not the browser's), and no child may carry --no-sandbox.
pub fn linux_sandbox_report(
    browser_pid: i64,
    list_processes: &dyn Fn() -> Result<Vec<Proc>, Uncaught>,
    proc_info: &dyn Fn(i64) -> Option<ProcInfo>,
) -> Result<Vec<String>, Uncaught> {
    let tree = process_tree(browser_pid, &list_processes()?);
    let mut problems: Vec<String> = tree
        .iter()
        .filter(|p| p.cmd.contains("--no-sandbox"))
        .map(|p| format!("process {} runs with --no-sandbox", p.pid))
        .collect();
    let renderers: Vec<&Proc> = tree.iter().filter(|p| p.cmd.contains("--type=renderer")).collect();
    if renderers.is_empty() {
        problems.push("no renderer process found, so the sandbox could not be checked".into());
    }
    let browser = proc_info(browser_pid);
    for r in renderers {
        let (Some(info), Some(browser)) = (proc_info(r.pid), browser.as_ref()) else {
            problems.push(format!("renderer {}: sandbox state could not be read", r.pid));
            continue;
        };
        if info.seccomp != Int::from(2i64) {
            problems.push(format!(
                "renderer {} has no seccomp-BPF filter (Seccomp: {})",
                r.pid, info.seccomp
            ));
        }
        if info.pidns == browser.pidns {
            problems.push(format!(
                "renderer {} shares the browser's PID namespace (no namespace sandbox)",
                r.pid
            ));
        }
    }
    Ok(problems)
}

fn arg(text: &str, path: &Path) -> OsString {
    let mut arg = OsString::from(text);
    arg.push(path.as_os_str());
    arg
}

/// Start the browser (headless, fresh profile, about:blank) and inspect its live process tree.
pub fn check_sandbox(browser: &Path, work_dir: &Path, settle_s: f64) -> Result<Vec<String>, Uncaught> {
    let windows = cfg!(windows);
    let profile = system::mkdtemp("sandbox-", work_dir)?;
    let args: Vec<OsString> = vec![
        browser.as_os_str().to_owned(),
        "--headless=new".into(),
        arg("--user-data-dir=", &profile),
        "--no-first-run".into(),
        "--no-default-browser-check".into(),
        "about:blank".into(),
    ];
    let mut child = system::start_quiet(&args, &[], !windows)?;
    let pid = i64::from(child.id());
    let report = system::pause(settle_s).and_then(|()| {
        if windows {
            sandbox_report(pid, &list_processes, &integrity_rid)
        } else {
            linux_sandbox_report(pid, &linux_processes, &linux_proc_info)
        }
    });
    // closing must never hide the result; try a few times, then move on
    for _ in 0..3 {
        if windows {
            system::kill_tree(child.id())?;
        } else {
            #[cfg(unix)]
            system::kill_group(child.id());
        }
        if system::wait_for(&mut child, 20)? {
            break;
        }
    }
    system::pause(2.0)?;
    system::rmtree(&profile);
    report
}

/// The crash dumps in a profile, by name.
pub fn crash_dumps(profile: &Path) -> Vec<Text> {
    fn walk(dir: &Path, names: &mut Vec<Text>) {
        let Ok(entries) = fs::read_dir(dir) else {
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_file() {
                names.push(Text::from_os(&entry.file_name()));
            }
            if entry.file_type().is_ok_and(|kind| kind.is_dir() && !kind.is_symlink()) {
                walk(&path, names);
            }
        }
    }
    let mut dumps = Vec::new();
    for parts in CRASH_DIRS {
        let folder = parts.iter().fold(profile.to_path_buf(), |path, part| path.join(part));
        if folder.is_dir() {
            let mut names = Vec::new();
            walk(&folder, &mut names);
            names.sort();
            dumps.extend(names);
        }
    }
    dumps
}

fn joined(head: &str, names: &[Text]) -> Text {
    let mut text = Text::from(head);
    for (n, name) in names.iter().enumerate() {
        if n > 0 {
            text.push_str(", ");
        }
        text.push_text(name);
    }
    text
}

/// The page in a fresh profile: (exit code or None on a timeout, the DOM it printed, the profile).
fn open_page(
    browser: &Path,
    work_dir: &Path,
    page: &Path,
    timeout: &Int,
    extra: &[&str],
    env: &[(OsString, OsString)],
) -> Result<(Option<i64>, String, PathBuf), Uncaught> {
    let profile = system::mkdtemp("profile-", work_dir)?;
    let mut args: Vec<OsString> = vec![
        browser.as_os_str().to_owned(),
        "--headless=new".into(),
        arg("--user-data-dir=", &profile),
        "--no-first-run".into(),
        "--no-default-browser-check".into(),
    ];
    args.extend(extra.iter().map(OsString::from));
    args.push("--dump-dom".into());
    args.push(system::as_uri(&thoron_common::paths::resolve(page)).into());
    Ok(match system::run_captured(&args, env, timeout)? {
        Ran::Done { code, stdout } => (Some(code), stdout, profile),
        Ran::TimedOut => (None, String::new(), profile),
    })
}

/// The page's result, when it printed one that is a JSON object.
fn page_results(output: &str) -> Result<Option<Value>, Uncaught> {
    let Some(found) = result_re().captures(output) else {
        return Ok(None);
    };
    let Some(text) = html::unescape(&found[1]) else {
        return Ok(None);
    };
    match value::loads(&text, MOST_DEPTH) {
        Ok(value) if value.is_map() => Ok(Some(value)),
        Ok(_) | Err(LoadError::Invalid) => Ok(None),
        Err(LoadError::TooDeep(text)) => Err(Uncaught(text)),
    }
}

/// What a smoke test found.
#[derive(Clone, Debug, PartialEq)]
pub struct SmokeResult {
    pub exit_code: Option<i64>,
    /// The page's results: a dict.
    pub results: Value,
    pub crash_dumps: Vec<Text>,
    pub passed: bool,
    pub failures: Vec<Text>,
}

impl SmokeResult {
    /// The dict Python printed.
    pub fn to_value(&self) -> Value {
        value::dict([
            ("exit_code", Value::from(self.exit_code)),
            ("results", self.results.clone()),
            (
                "crash_dumps",
                Value::List(self.crash_dumps.iter().cloned().map(Value::Str).collect()),
            ),
            ("passed", Value::Bool(self.passed)),
            (
                "failures",
                Value::List(self.failures.iter().cloned().map(Value::Str).collect()),
            ),
        ])
    }
}

/// A sandbox check: the browser and the work folder in, its problems out.
pub type SandboxCheck<'a> = &'a dyn Fn(&Path, &Path) -> Result<Vec<String>, Uncaught>;

/// What the tests change about a smoke test.
pub struct Hooks<'a> {
    /// The sandbox check (Python's `sandbox_check` argument): [`check_sandbox`] when the program runs.
    pub sandbox_check: SandboxCheck<'a>,
    /// More environment for the browser (the stand-in browser of the tests reads its part there).
    pub env: &'a [(OsString, OsString)],
    /// Whether this program runs in an administrator window: [`runs_elevated`] when the program runs.
    pub elevated: bool,
}

/// Whether this program runs with the full token of an administrator under User Account Control, as in a window
/// started with "Run as administrator". That is the case in which Chromium starts itself again without
/// administrator rights (`UserAccountIsUnnecessarilyElevated`, the same question about the same kind of token).
/// False with User Account Control off and for the built-in Administrator, whose tokens are not split ones, and
/// when the token cannot be read.
#[cfg(windows)]
pub fn runs_elevated() -> bool {
    use std::ffi::c_void;
    type Handle = *mut c_void;
    extern "system" {
        fn GetCurrentProcess() -> Handle;
        fn CloseHandle(handle: Handle) -> i32;
    }
    #[link(name = "advapi32")]
    extern "system" {
        fn OpenProcessToken(process: Handle, access: u32, token: *mut Handle) -> i32;
        fn GetTokenInformation(token: Handle, class: u32, info: *mut c_void, length: u32, returned: *mut u32) -> i32;
    }
    const TOKEN_QUERY: u32 = 0x0008;
    const TOKEN_ELEVATION_TYPE: u32 = 18;
    const FULL: u32 = 2;

    let mut token: Handle = std::ptr::null_mut();
    // SAFETY: the handle of the current process is a constant that needs no closing; `token` lives through the call.
    if unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) } == 0 {
        return false;
    }
    let mut kind: u32 = 0;
    let mut size: u32 = 0;
    // SAFETY: this class is one 32-bit number, which `kind` has room for; both live through the call.
    let read = unsafe {
        GetTokenInformation(
            token,
            TOKEN_ELEVATION_TYPE,
            std::ptr::addr_of_mut!(kind).cast(),
            4,
            &mut size,
        )
    };
    // SAFETY: `token` was opened above and is closed once.
    unsafe { CloseHandle(token) };
    read != 0 && kind == FULL
}

/// Elsewhere there is no such window.
#[cfg(not(windows))]
pub fn runs_elevated() -> bool {
    false
}

/// What to add when a browser that ended well printed no result and this program runs in an administrator window.
/// Chromium then starts itself again without administrator rights and the process started here ends at once with
/// exit code 0, so its output and its processes are lost. Only this failure is explained: any other one is the
/// browser's own.
fn administrator_window(exit_code: Option<i64>, elevated: bool) -> Option<Text> {
    (exit_code == Some(0) && elevated).then(|| {
        "this window runs as administrator: with User Account Control on, the browser starts itself again without \
         administrator rights and the smoke test loses it. Run the smoke test from a normal window"
            .into()
    })
}

pub fn run_smoke(
    browser: &Path,
    work_dir: &Path,
    timeout_s: &Int,
    jxl_sample: Option<&Path>,
) -> Result<SmokeResult, Uncaught> {
    let hooks = Hooks {
        sandbox_check: &|browser, work_dir| check_sandbox(browser, work_dir, 5.0),
        env: &[],
        elevated: runs_elevated(),
    };
    run_smoke_with(browser, work_dir, timeout_s, jxl_sample, &hooks)
}

pub fn run_smoke_with(
    browser: &Path,
    work_dir: &Path,
    timeout_s: &Int,
    jxl_sample: Option<&Path>,
    hooks: &Hooks,
) -> Result<SmokeResult, Uncaught> {
    system::make_dirs(work_dir)?;
    let page = render_page(work_dir, jxl_sample)?;
    let (exit_code, output, profile) = open_page(browser, work_dir, &page, timeout_s, &[], hooks.env)?;
    let mut failures: Vec<Text> = Vec::new();
    let mut results = Value::Map(Default::default());
    if exit_code.is_none() {
        failures.push(format!("timed out after {timeout_s} s").into());
    }
    if let Some(code) = exit_code.filter(|code| *code != 0) {
        failures.push(format!("exit code {code}").into());
    }
    let found = result_re().captures(&output).map(|found| found[1].to_string());
    match &found {
        Some(text) => match html::unescape(text).map(|text| value::loads(&text, MOST_DEPTH)) {
            Some(Ok(value)) => results = value,
            Some(Err(LoadError::TooDeep(text))) => return Err(Uncaught(text)),
            Some(Err(LoadError::Invalid)) | None => failures.push("smoke result is not valid JSON".into()),
        },
        None => {
            failures.push("no smoke result in browser output".into());
            failures.extend(administrator_window(exit_code, hooks.elevated));
        }
    }
    if found.is_some() && !results.is_map() {
        failures.push(format!("smoke result is not an object: {}", results.repr()).into());
        results = Value::Map(Default::default());
    }
    let empty = |results: &Value| results.as_map().is_none_or(<[_]>::is_empty);
    if found.is_some() && empty(&results) {
        failures.push("smoke result is empty: the page script did not run".into());
    }
    let mut missing: Vec<&str> = REQUIRED
        .iter()
        .copied()
        // `results.get(k) is not True`: True itself, not 1
        .filter(|key| found.is_some() && !empty(&results) && !matches!(results.get(key), Some(Value::Bool(true))))
        .collect();
    if missing == ["webgl"] && exit_code == Some(0) {
        // no GPU for WebGL here: is it built in and working when software rendering is allowed?
        let (again_exit, again_output, again_profile) =
            open_page(browser, work_dir, &page, timeout_s, &[SOFTWARE_WEBGL], hooks.env)?;
        let again = page_results(&again_output)?.unwrap_or_default();
        if again_exit == Some(0) && matches!(again.get("webgl"), Some(Value::Bool(true))) {
            results.set("webgl_software_only", Value::Bool(true));
            missing.clear();
        }
        let dumps_again = crash_dumps(&again_profile);
        if !dumps_again.is_empty() {
            failures.push(joined(
                &format!("crash dump(s) written with {SOFTWARE_WEBGL}: "),
                &dumps_again,
            ));
        }
    }
    for key in missing {
        let got = results.get(key).map_or_else(|| "None".to_string(), Value::repr);
        failures.push(format!("capability {key} is {got}, expected True").into());
    }
    let dumps = crash_dumps(&profile);
    if !dumps.is_empty() {
        failures.push(joined("crash dump(s) written: ", &dumps));
    }
    failures.extend((hooks.sandbox_check)(browser, work_dir)?.into_iter().map(Text::from));
    Ok(SmokeResult {
        exit_code,
        results,
        crash_dumps: dumps,
        passed: failures.is_empty(),
        failures,
    })
}

/// The program: the report as JSON, then "SMOKE: PASSED" (exit status 0) or "SMOKE: FAILED" (1).
pub fn main(
    browser: &Path,
    work: &Path,
    timeout: &Int,
    jxl_sample: Option<&Path>,
    say: &mut dyn FnMut(&str),
) -> Result<u8, Uncaught> {
    let result = run_smoke(browser, work, timeout, jxl_sample)?;
    say(&format!("{}\n", value::dumps(&result.to_value())?));
    say(if result.passed {
        "SMOKE: PASSED\n"
    } else {
        "SMOKE: FAILED\n"
    });
    Ok(if result.passed { 0 } else { 1 })
}
