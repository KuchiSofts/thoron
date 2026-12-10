// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

#![doc = include_str!("doc/portable_launcher_check.txt")]

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::OnceLock;

use regex::Regex;
use thoron_common::pyjson::{json, Value};
use thoron_common::sha256;
use thoron_qa::cdp::WebSocket;
use thoron_qa::error::{Error, Result};
use thoron_qa::{files, http, py};

use crate::portable_check as pc;
use crate::util;

pub const OLDER: &str = "158.0.8127.3000";
pub const NEWER: &str = "158.0.8127.3010";
pub const PLACES: [(&str, &str); 2] = [
    ("spaces", "a folder with spaces & more!"),
    (
        "letters",
        "\u{dc}n\u{ef}c\u{f8}d\u{e9} \u{41f}\u{440}\u{438}\u{43c}\u{435}\u{440} \u{4f8b}",
    ),
];
pub const START_ARGS: [&str; 8] = [
    "--headless=new",
    "--no-first-run",
    "--no-default-browser-check",
    "--disable-background-networking",
    "--disable-component-update",
    "--host-resolver-rules=MAP * ~NOTFOUND, EXCLUDE 127.0.0.1",
    "--remote-debugging-port=0",
    "about:blank",
];

struct Patterns {
    avx: Regex,
    runtime_dispatched: Regex,
    label: Regex,
}

fn patterns() -> &'static Patterns {
    static PATTERNS: OnceLock<Patterns> = OnceLock::new();
    PATTERNS.get_or_init(|| Patterns {
        // Python's has `v(?!err\b|erw\b)`: the two old instructions verr and verw are left out after the match
        avx: Regex::new(r"(?m)\b((?:ymm|zmm)\d+)\b|^\s*[0-9A-F]+:\s+(?:[0-9A-F]{2} )+\s*(v[a-z0-9]+)\b")
            .expect("a fixed pattern"),
        // The C runtime's string and memory routines hold AVX paths that they take only after checking the
        // processor at run time (the runtime reads its features at start); they run on every x64 processor.
        runtime_dispatched: Regex::new(
            r"^(memcpy|memmove|memset|memchr|memcmp|strlen|strnlen|wcslen|wcsnlen|strchr|wcschr)(_[A-Za-z0-9_]+)?$",
        )
        .expect("a fixed pattern"),
        label: Regex::new(r"^([A-Za-z_?@$][^\s]*):\s*$").expect("a fixed pattern"),
    })
}

/// One entry of the version's files as the updater checks them.
#[derive(Clone, Debug, PartialEq)]
pub struct Listed {
    pub path: String,
    pub size: u64,
    pub sha256: String,
}

/// The version's files as the updater checks them: path with '/', size, SHA-256.
pub fn files_list(folder: &Path) -> Result<Vec<Listed>> {
    let mut out = Vec::new();
    for path in util::rglob_files(folder)? {
        let data = fs::read(&path)?;
        out.push(Listed {
            path: util::posix(&path, folder),
            size: data.len() as u64,
            sha256: sha256::hex(&sha256::digest(&data)),
        });
    }
    Ok(out)
}

/// `json.dumps(files_list(folder))`.
pub fn files_json(listing: &[Listed]) -> String {
    let items: Vec<Value> = listing
        .iter()
        .map(|f| json!({"path": f.path, "size": f.size, "sha256": f.sha256}))
        .collect();
    py::dumps(&Value::List(items))
}

/// `target` as a copy of `source` made of hard links (same drive).
pub fn link_tree(source: &Path, target: &Path) -> Result<()> {
    for entry in fs::read_dir(source)? {
        let path = entry?.path();
        let to = target.join(path.strip_prefix(source).unwrap_or(&path));
        if path.is_dir() {
            fs::create_dir_all(&to)?;
            link_tree(&path, &to)?;
        } else {
            fs::create_dir_all(to.parent().unwrap_or(target))?;
            fs::hard_link(&path, &to)?;
        }
    }
    Ok(())
}

/// The AVX instructions of a disassembly (dumpbin /disasm), by the function they are in, in the order the
/// functions come.
pub fn avx_by_function(disassembly: &str) -> Vec<(String, Vec<String>)> {
    let p = patterns();
    let mut out: Vec<(String, Vec<String>)> = Vec::new();
    let mut function = "?".to_string();
    for line in py::splitlines(disassembly) {
        if let Some(label) = p.label.captures(line) {
            function = label[1].to_string();
            continue;
        }
        for m in p.avx.captures_iter(line) {
            let found = match (m.get(1), m.get(2)) {
                (Some(register), _) => register.as_str(),
                (None, Some(op)) if op.as_str() != "verr" && op.as_str() != "verw" => op.as_str(),
                _ => continue,
            };
            let index = match out.iter().position(|(name, _)| *name == function) {
                Some(i) => i,
                None => {
                    out.push((function.clone(), Vec::new()));
                    out.len() - 1
                }
            };
            if !out[index].1.iter().any(|f| f == found) {
                out[index].1.push(found.to_string());
            }
        }
    }
    for (_, found) in &mut out {
        found.sort();
    }
    out
}

/// The AVX instructions outside the runtime's routines that check the processor first, as "function: name".
pub fn avx_found(disassembly: &str) -> Vec<String> {
    let mut out: Vec<String> = avx_by_function(disassembly)
        .into_iter()
        .filter(|(name, _)| !patterns().runtime_dispatched.is_match(name))
        .map(|(name, found)| format!("{name}: {}", found.join(", ")))
        .collect();
    out.sort();
    out
}

/// What one start through the launcher showed (`found` of the Python check).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Started {
    pub exit: Option<i64>,
    pub executable_path: Option<String>,
    pub profile_path: Option<String>,
    pub command_line: Option<String>,
    pub setting: Option<Value>,
}

fn repr_opt(text: &Option<String>) -> String {
    text.as_deref().map_or("None".into(), thoron_common::python::repr)
}

pub fn started_problems(step: &str, found: &Started, package: &Path, version: &str) -> Vec<String> {
    let program = found.executable_path.as_deref().unwrap_or("").to_lowercase();
    let profile = found.profile_path.as_deref().unwrap_or("").to_lowercase();
    let want = package
        .join("Application")
        .join(version)
        .display()
        .to_string()
        .to_lowercase();
    let mut out = Vec::new();
    if !program.starts_with(&format!("{want}\\")) {
        out.push(format!(
            "{step}: the browser started from {}, not version {version}",
            repr_opt(&found.executable_path)
        ));
    }
    if !profile.starts_with(&package.join("User Data").display().to_string().to_lowercase()) {
        out.push(format!(
            "{step}: the profile is {}, not the package's User Data",
            repr_opt(&found.profile_path)
        ));
    }
    out
}

pub fn status_problems(text: &str, current: &str, previous: &str) -> Vec<String> {
    let want = format!("current: {current}\nprevious: {previous}\n");
    if text.starts_with(&want) {
        Vec::new()
    } else {
        vec![format!(
            "status: {} does not start with {}",
            thoron_common::python::repr(text),
            thoron_common::python::repr(&want)
        )]
    }
}

/// `subprocess.run(args, capture_output=True, timeout=timeout)` with Python's words for a program that did not
/// end in time.
pub fn run_program(args: &[String], env: &[(&str, &str)], timeout: f64) -> Result<thoron_qa::process::Output> {
    let mut command = Command::new(&args[0]);
    command.args(&args[1..]).stdin(Stdio::null());
    for (k, v) in env {
        command.env(k, v);
    }
    thoron_qa::process::run(&mut command, Some(timeout)).map_err(|e| match e {
        Error::Expired(_) => Error::Expired(format!(
            "Command '{}' timed out after {} seconds",
            util::list(args),
            py::num(timeout)
        )),
        other => other,
    })
}

fn start(package: &Path, env: &[(&str, &str)]) -> Result<(thoron_qa::process::Output, PathBuf)> {
    // the port file of the start before names a port that is closed now
    let _ = fs::remove_file(package.join("User Data").join("DevToolsActivePort"));
    let mut args = vec![package.join("Thoron.exe").display().to_string()];
    args.extend(START_ARGS.iter().map(|s| s.to_string()));
    let done = run_program(&args, env, 60.0)?;
    Ok((done, package.join("User Data")))
}

fn belongs_to(package: &Path) -> impl Fn(&str) -> bool {
    let prefix = package.display().to_string().to_lowercase();
    move |path: &str| path.to_lowercase().starts_with(&prefix)
}

/// Starts the package, reads chrome://version and the setting, changes it when asked, and closes it.
pub fn one_start(package: &Path, change: Option<i64>) -> Result<Started> {
    let (done, profile) = start(package, &[])?;
    if done.code != 0 {
        return Ok(Started {
            exit: Some(done.code),
            ..Started::default()
        });
    }
    let port = pc::devtools_port(&profile, 3)?;
    let mut ws = pc::open_socket(port, "chrome://version/")?;
    let seen = (|| -> Result<Started> {
        // `all(json.loads(v or "{}").get(k) for k in pc.NEEDED)`
        let ready = |v: &Value| -> Result<bool> {
            let told = py::loads_of(&py::or_else(v.clone(), json!("{}")))?;
            for k in pc::NEEDED {
                if !py::truthy_of(py::get_of(&told, k)?) {
                    return Ok(false);
                }
            }
            Ok(true)
        };
        let found = pc::wait_for(&mut ws, pc::VERSION_JS, &ready, 40.0)?;
        let told = py::loads_of(&py::or_else(found, json!("{}")))?;
        let field = |key: &str| told.get(key).map(py::str);
        let mut found = Started {
            executable_path: field("executable_path"),
            profile_path: field("profile_path"),
            command_line: field("command_line"),
            ..Started::default()
        };
        ws.call("Page.navigate", json!({"url": "chrome://settings/"}))?;
        pc::wait_for(&mut ws, pc::READY_JS, &|v| Ok(py::truthy(v)), 40.0)?;
        found.setting = Some(pc::evaluate(&mut ws, pc::GET_JS)?);
        if let Some(change) = change {
            pc::evaluate(&mut ws, &pc::set_js(change))?;
            py::sleep(1.5);
        }
        Ok(found)
    })();
    ws.close();
    let mut found = seen?;
    close(port)?;
    // the browser was started by the launcher, not by this program: wait until no program of the package runs
    let belongs = belongs_to(package);
    for _ in 0..60 {
        if pc::own_processes(&belongs, thoron_release::portable::PROGRAM)?.is_empty() {
            break;
        }
        py::sleep(0.5);
    }
    found.exit = Some(0);
    Ok(found)
}

/// A normal exit through DevTools, so the profile is saved as when a person closes the browser.
pub fn close(port: u16) -> Result<()> {
    let version = http::get_json(&format!("http://127.0.0.1:{port}/json/version"), 10.0)?;
    let url = version
        .get("webSocketDebuggerUrl")
        .ok_or_else(|| Error::key("webSocketDebuggerUrl"))?;
    let mut ws = WebSocket::new(&py::str(url))?;
    let called = ws.call("Browser.close", Value::Null);
    ws.close();
    match called {
        Err(e) if !e.is_os() => Err(e),
        _ => Ok(()),
    }
}

/// The updater run with `args`: its exit status and what it printed.
pub fn cli(cli: &Path, args: &[String]) -> Result<(i64, String)> {
    let mut all = vec![cli.display().to_string()];
    all.extend(args.iter().cloned());
    let done = run_program(&all, &[], 600.0)?;
    Ok((done.code, files::universal_newlines(&done.text())))
}

/// A step's verdict, printed with the first 150 characters of its detail, and its problems kept as they are.
pub struct Report<'a> {
    pub out: &'a mut dyn Write,
    pub problems: Vec<String>,
}

impl Report<'_> {
    pub fn report(&mut self, step: &str, found: Vec<String>, detail: &str) {
        let verdict = if found.is_empty() { "PASS" } else { "FAIL" };
        let short: String = detail.chars().take(150).collect();
        let _ = writeln!(self.out, "{verdict}  {step}: {short}");
        self.problems.extend(found);
    }

    pub fn say(&mut self, text: &str) {
        let _ = writeln!(self.out, "{text}");
    }
}

/// `str(found.get('executable_path'))`.
pub fn shown(text: &Option<String>) -> String {
    text.clone().unwrap_or_else(|| "None".into())
}

fn setting_is(found: &Started, want: i64) -> bool {
    py::eq_of(found.setting.as_ref(), &json!(want))
}

pub fn check_place(package: &Path, build: &Path, launcher: &Path, cli_path: &Path, r: &mut Report) -> Result<()> {
    let app = package.join("Application");
    fs::create_dir_all(&app)?;
    files::copy2(launcher, &package.join("Thoron.exe"))?;
    link_tree(build, &app.join(OLDER))?;
    files::write_text(&app.join("current"), &format!("{OLDER}\n"))?;

    let found = one_start(package, Some(21))?;
    let mut problems = started_problems("start", &found, package, OLDER);
    if problems.is_empty() && !setting_is(&found, pc::DEFAULT) {
        problems.push(format!("start: the setting is {}", py::str_of(found.setting.as_ref())));
    }
    r.report("start", problems, &shown(&found.executable_path));

    let staged = app.join(format!("{NEWER}.staging"));
    link_tree(build, &staged)?;
    let listing = package.parent().unwrap_or(package).join(format!(
        "{}.files.json",
        package
            .file_name()
            .map_or(String::new(), |n| n.to_string_lossy().into_owned())
    ));
    files::write_text(&listing, &files_json(&files_list(&staged)?))?;
    let (code, text) = cli(
        cli_path,
        &[
            format!("--root={}", app.display()),
            format!("--apply={}", staged.display()),
            format!("--version={NEWER}"),
            format!("--files={}", listing.display()),
        ],
    )?;
    let found = one_start(package, None)?;
    let mut problems = if code == 0 {
        Vec::new()
    } else {
        vec![format!(
            "update: thoron_update --apply gave {code}: {}",
            py::strip(&text)
        )]
    };
    problems.extend(started_problems("update", &found, package, NEWER));
    if !setting_is(&found, 21) {
        problems.push(format!(
            "update: the setting is {}, not 21",
            py::str_of(found.setting.as_ref())
        ));
    }
    r.report("update", problems, &shown(&found.executable_path));

    let (code, text) = cli(cli_path, &[format!("--root={}", app.display()), "--status".into()])?;
    let problems = if code == 0 {
        status_problems(&text, NEWER, OLDER)
    } else {
        vec![format!("status gave {code}")]
    };
    r.report("status", problems, py::strip(&text));

    let (code, text) = cli(
        cli_path,
        &[
            format!("--root={}", app.display()),
            "--rollback".into(),
            "--confirm".into(),
        ],
    )?;
    let found = one_start(package, None)?;
    let mut problems = if code == 0 {
        Vec::new()
    } else {
        vec![format!(
            "rollback: thoron_update --rollback gave {code}: {}",
            py::strip(&text)
        )]
    };
    problems.extend(started_problems("rollback", &found, package, OLDER));
    if !setting_is(&found, 21) {
        problems.push(format!(
            "rollback: the setting is {}, not 21",
            py::str_of(found.setting.as_ref())
        ));
    }
    r.report("rollback", problems, &shown(&found.executable_path));
    Ok(())
}

/// The launcher's message in its file, as UTF-16; "" when there is none.
fn message_of(path: &Path) -> Result<String> {
    if !path.exists() {
        return Ok(String::new());
    }
    let bytes = fs::read(path)?;
    let units: Vec<u16> = bytes
        .chunks_exact(2)
        .map(|p| u16::from_le_bytes([p[0], p[1]]))
        .collect();
    if bytes.len() % 2 == 1 {
        return Err(Error::Value(format!(
            "'utf-16-le' codec can't decode byte {:#04x} in position {}: truncated data",
            bytes[bytes.len() - 1],
            bytes.len() - 1
        )));
    }
    String::from_utf16(&units).map_err(|_| Error::Value("'utf-16-le' codec can't decode the message".into()))
}

pub fn check_processor(package: &Path, r: &mut Report) -> Result<()> {
    let message = package.parent().unwrap_or(package).join("launcher-message.txt");
    let message_text = message.display().to_string();
    let env = [
        ("THORON_LAUNCHER_ASSUME_CPU", "sse4"),
        ("THORON_LAUNCHER_MESSAGE_FILE", message_text.as_str()),
    ];
    let (done, _) = start(package, &env)?;
    let said = message_of(&message)?;
    let mut problems = Vec::new();
    if done.code != 3 || !said.contains("AVX2") {
        problems.push(format!(
            "processor: an AVX2 package on a processor without AVX2 gave {}, {}",
            done.code,
            thoron_common::python::repr(&said)
        ));
    }
    files::write_text(&package.join("variant"), "win-x64-sse4\n")?;
    let _ = fs::remove_file(&message);
    let found = if problems.is_empty() {
        Some(one_start(package, None)?)
    } else {
        None
    };
    if let Some(found) = &found {
        if found.exit != Some(0) {
            problems.push(format!(
                "processor: the SSE4 package did not start on that processor ({})",
                found.exit.map_or("None".into(), |c| c.to_string())
            ));
        }
    }
    let _ = fs::remove_file(package.join("variant"));
    r.report("processor", problems, &format!("exit {}", done.code));
    Ok(())
}

pub fn check_together(package: &Path, r: &mut Report, count: usize) -> Result<()> {
    let profile = package.join("User Data");
    let _ = fs::remove_file(profile.join("DevToolsActivePort"));
    let mut started = Vec::new();
    for _ in 0..count {
        let mut command = Command::new(package.join("Thoron.exe"));
        command.args(START_ARGS).stdout(Stdio::null()).stderr(Stdio::null());
        started.push(thoron_qa::process::Process::spawn(&mut command)?);
    }
    let mut codes = Vec::new();
    for proc in &mut started {
        codes.push(proc.wait_timeout(60.0)?);
    }
    let codes_shown = format!("[{}]", codes.iter().map(i64::to_string).collect::<Vec<_>>().join(", "));
    let mut problems = Vec::new();
    if codes.iter().any(|c| *c != 0) {
        problems.push(format!(
            "together: launchers started at once gave {codes_shown}, not all 0"
        ));
    }
    if let Err(e) = pc::devtools_port(&profile, 3).and_then(close) {
        if e.is_os() || e.is_runtime() || matches!(e, Error::Key(_) | Error::Value(_)) {
            problems.push(format!("together: the browser they started could not be closed: {e}"));
        } else {
            return Err(e);
        }
    }
    // headless browsers do not hand a second start over to the first, as a browser with a window does: the
    // others run on beside it and are stopped here
    let stopped = pc::stop_own(&belongs_to(package), package, 15.0)?;
    let mut left: Vec<String> = util::iterdir(&profile)
        .unwrap_or_default()
        .into_iter()
        .filter(|n| n.starts_with(".thoron-write-check"))
        .collect();
    left.sort();
    if !left.is_empty() {
        problems.push(format!(
            "together: the launchers left {} in User Data",
            util::list(&left)
        ));
    }
    r.report(
        "together",
        problems,
        &format!("{count} launchers, exits {codes_shown}, {stopped} headless copies stopped"),
    );
    Ok(())
}

/// What `run` is given.
pub struct Options {
    pub chrome_bin: PathBuf,
    pub launcher: PathBuf,
    pub cli: PathBuf,
    pub work: PathBuf,
    pub dumpbin: Option<PathBuf>,
}

pub fn run(a: &Options, out: &mut dyn Write) -> Result<Vec<String>> {
    let mut r = Report {
        out,
        problems: Vec::new(),
    };
    if let Some(dumpbin) = &a.dumpbin {
        let done = Command::new(dumpbin)
            .arg("/disasm")
            .arg(&a.launcher)
            .stdin(Stdio::null())
            .output()?;
        let text = files::universal_newlines(&String::from_utf8_lossy(&done.stdout));
        let found = avx_found(&text);
        let problems = if found.is_empty() {
            Vec::new()
        } else {
            vec![format!("no-avx: the launcher holds {}", util::list(&found))]
        };
        r.report("no-avx", problems, &format!("{} characters read", text.chars().count()));
    }
    let base = a.work.join("launcher-check");
    files::rmtree(&base);
    fs::create_dir_all(&base)?;
    let mut letter = None;
    let ran = (|| -> Result<()> {
        for (key, name) in PLACES {
            r.say(&format!("== {key}"));
            check_place(
                &base.join(name).join("ThoronPortable"),
                &a.chrome_bin,
                &a.launcher,
                &a.cli,
                &mut r,
            )?;
        }
        let spaces = base.join(PLACES[0].1).join("ThoronPortable");
        check_processor(&spaces, &mut r)?;
        check_together(&spaces, &mut r, 6)?;
        letter = pc::free_letter();
        if let Some(letter) = letter {
            let drive_folder = base.join("drive");
            fs::create_dir(&drive_folder)?;
            let args = vec![
                "subst".to_string(),
                format!("{letter}:"),
                drive_folder.display().to_string(),
            ];
            let done = run_program(&args, &[], 3600.0)?;
            if done.code != 0 {
                return Err(Error::Os(format!(
                    "Command '{}' returned non-zero exit status {}.",
                    util::list(&args),
                    done.code
                )));
            }
            r.say(&format!("== drive root ({letter}:)"));
            check_place(
                Path::new(&format!("{letter}:\\")),
                &a.chrome_bin,
                &a.launcher,
                &a.cli,
                &mut r,
            )?;
        }
        Ok(())
    })();
    if let Err(e) = ran {
        if matches!(e, Error::Index(_) | Error::Bench(_)) {
            return Err(e);
        }
        r.problems.push(format!("the run failed: {e}"));
    }
    if let Some(letter) = letter {
        let _ = thoron_qa::process::run(Command::new("subst").args([format!("{letter}:"), "/d".into()]), None);
    }
    let stopped = pc::stop_own(&belongs_to(&base), &base, 15.0);
    files::rmtree(&base);
    stopped?;
    Ok(r.problems)
}

pub const PROG: &str = "thoron-qa-portable portable-launcher-check";

pub fn main(argv: &[String], out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    use thoron_common::pyargs::{Kind, Opt};
    let opts = [
        Opt::new("--chrome-bin", Kind::Text).required(),
        Opt::new("--launcher", Kind::Text).required(),
        Opt::new("--cli", Kind::Text).required(),
        Opt::new("--work", Kind::Text).required(),
        Opt::new("--dumpbin", Kind::Text),
    ];
    let a = match crate::parse(PROG, crate::texts::PORTABLE_LAUNCHER_CHECK, &opts, argv, out, err) {
        Ok(a) => a,
        Err(code) => return code,
    };
    if !cfg!(windows) {
        let _ = writeln!(out, "PORTABLE LAUNCHER CHECK: Windows only");
        return 1;
    }
    let work = PathBuf::from(a.get("--work").unwrap_or_default());
    if let Err(e) = fs::create_dir_all(&work) {
        return crate::crashed(&e.into(), err);
    }
    let options = Options {
        chrome_bin: crate::resolve(a.get("--chrome-bin").unwrap_or_default()),
        launcher: crate::resolve(a.get("--launcher").unwrap_or_default()),
        cli: crate::resolve(a.get("--cli").unwrap_or_default()),
        work: crate::resolve(&work.to_string_lossy()),
        dumpbin: a.get("--dumpbin").map(PathBuf::from),
    };
    let problems = match run(&options, out) {
        Ok(problems) => problems,
        Err(e) => return crate::crashed(&e, err),
    };
    for problem in &problems {
        let _ = writeln!(out, "{problem}");
    }
    if problems.is_empty() {
        let _ = writeln!(out, "PORTABLE LAUNCHER CHECK: PASSED");
        0
    } else {
        let _ = writeln!(out, "PORTABLE LAUNCHER CHECK: FAILED ({} problem(s))", problems.len());
        1
    }
}
