// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! `thoron-qa-sandbox sandbox-chrome-passwords-check`: the import guide, section 4 (Chrome's saved passwords), followed
//! on a clean Windows (ROADMAP D.2). Its whole description is [`DOC`], its help.
//!
//! The Sandbox gets, where Python's check copied Python, its guide script and its PowerShell scripts, the program
//! `thoron-qa-sandbox-inside` from `--tools`. Its configuration
//! starts that program's `guide-logon` command at logon ([`crate::guide_logon`], run.ps1 was), which runs
//! `guide-run` ([`crate::guide_run`]), which presses the buttons with `guide-click` and `guide-setpw`
//! ([`crate::guide_click`], [`crate::guide_setpw`]: click.ps1 and setpw.ps1 were).

use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use thoron_common::pyargs::{Kind, Opt};
use thoron_common::pyjson::{json, Value};
use thoron_qa::sandbox_install_check::{self as sb, Results};
use thoron_qa::sandbox_vivaldi_opera_check::wsb as networking_wsb;
use thoron_qa::{files, py};

use crate::shared::{self, SystemExit, INSIDE_PROGRAM, TOOLS_INSIDE};

/// The docstring: the help of the command.
pub const DOC: &str = r#"The import guide, section 4 (Chrome's saved passwords), followed on a clean Windows (ROADMAP D.2). Windows only.

docs/user/IMPORT.md section 4 has a person run thoron-chrome-passwords.exe, export Chrome's passwords
(Windows asks for the account's password first), give the tool the file, import it in Thoron and let the tool
wipe it. In Windows Sandbox (a clean Windows, gone when it closes) the program thoron-qa-sandbox-inside:

    installs     Thoron for this user (the installer given) and Chrome from Google's own address (so the
                 Sandbox's networking is on), and gives the Sandbox's own account a password made for this run
    seeds        one made-up saved password in Chrome's default profile (made in a profile of its own through
                 DevTools, which Chrome refuses on its default profile, and copied to the default place)
    follows      the guide with its own tool: Chrome and Thoron are open (with their pages open to UI
                 Automation), the address the guide names is typed into Chrome, Export passwords is pressed
                 by its HTML id, Windows' password question is answered by UI Automation (the password set into
                 its field, OK invoked; typed keys reached it in 1 run of 12), the file is saved in Downloads by
                 typing its path, the path is given to the tool, the address is typed into Thoron, Import
                 passwords is pressed, the file is picked, and Enter is given to the tool
    checks       the tool counted 1 password and ended with 0, the file is gone, and Thoron's own password
                 store holds the made-up login

No button is found by its words: the Sandbox shows this PC's Windows language.

    thoron-qa-sandbox sandbox-chrome-passwords-check --installer <thoron_..._mini_installer.exe>
        --tool <target>\release\thoron-chrome-passwords.exe --work <scratch> [--tools <target>\release]
Exit status 0 only when every step passes.
"#;

/// The guide's program, as the guide names it.
pub const TOOL: &str = "thoron-chrome-passwords.exe";
pub const SITE: &str = "https://example.org/login";
pub const USER: &str = "guide-check";
/// The Sandbox's configuration; it also marks a work folder as this check's own, which prepare() may empty.
pub const WSB: &str = "chrome-passwords.wsb";

/// The Sandbox's logon command: the program inside, its `guide-logon` command.
pub fn logon_command() -> String {
    format!("{TOOLS_INSIDE}\\{INSIDE_PROGRAM}.exe guide-logon")
}

/// `wsb()`: thoron-qa's Sandbox with networking on (Chrome comes from Google's own address), 6 GB of memory and
/// the two shared folders, with [`logon_command`] at logon.
pub fn wsb(work: &Path) -> String {
    networking_wsb(work, &logon_command())
}

/// Why prepare() did not fill the work folder.
#[derive(Debug)]
pub enum Refused {
    /// NotAWorkFolder: the folder is someone else's; it was left as it is.
    NotAWorkFolder(String),
    /// The check cannot go on (a program missing from `--tools`, a file that could not be written).
    Exit(SystemExit),
}

impl From<SystemExit> for Refused {
    fn from(e: SystemExit) -> Refused {
        Refused::Exit(e)
    }
}

impl From<io::Error> for Refused {
    fn from(e: io::Error) -> Refused {
        Refused::Exit(SystemExit(format!("OSError: {}", thoron_qa::error::os_text(&e))))
    }
}

/// `shutil.rmtree(path, onexc=_writable)`: a read-only file (Python's own files are) is made writable and
/// removed; anything else that cannot be removed is an error.
fn rmtree_writable(path: &Path) -> io::Result<()> {
    for entry in fs::read_dir(path)? {
        let entry = entry?;
        let meta = fs::symlink_metadata(entry.path())?;
        if meta.is_dir() && !meta.file_type().is_symlink() {
            rmtree_writable(&entry.path())?;
        } else if fs::remove_file(entry.path()).is_err() {
            let mut permissions = meta.permissions();
            #[allow(clippy::permissions_set_readonly_false)]
            permissions.set_readonly(false);
            fs::set_permissions(entry.path(), permissions)?;
            fs::remove_file(entry.path())?;
        }
    }
    fs::remove_dir(path)
}

/// The Sandbox account's password for this run only: "thoron" and 12 random hex digits.
fn password() -> io::Result<String> {
    let mut bytes = [0u8; 6];
    files::urandom(&mut bytes)?;
    Ok(format!(
        "thoron{}",
        bytes.iter().map(|b| format!("{b:02x}")).collect::<String>()
    ))
}

/// Fills `work` with what the Sandbox gets. A folder that is there already is emptied first only when it is empty
/// or this check's own (it holds WSB); anything else is refused (NotAWorkFolder) and left as it is. The program
/// inside comes from `tools`.
pub fn prepare(installer: &Path, work: &Path, tool: &Path, tools: &Path) -> Result<(), Refused> {
    if work.exists() {
        let empty = fs::read_dir(work).map(|mut e| e.next().is_none()).unwrap_or(false);
        if !work.is_dir() || (!empty && !work.join(WSB).is_file()) {
            return Err(Refused::NotAWorkFolder(format!(
                "{} is not empty and is not a work folder of this check (it has no {WSB}): give a new or empty \
                 folder with --work",
                work.display()
            )));
        }
        rmtree_writable(work)?;
    }
    let inside = work.join("in");
    for name in [inside.join("install"), work.join("out")] {
        fs::create_dir_all(name)?;
    }
    // first, so that a run that stops halfway still leaves a folder the next run may empty
    files::write_text(&work.join(WSB), &wsb(work))?;
    files::copy2(
        installer,
        &inside.join("install").join(installer.file_name().unwrap_or_default()),
    )?;
    files::copy2(tool, &inside.join(TOOL))?;
    shared::copy_tools(tools, &[(INSIDE_PROGRAM, "thoron-qa-sandbox")], &inside.join("tools"))?;
    // the Sandbox account's password for this run only; the Sandbox and it are gone when it closes
    fs::write(inside.join("known.txt"), password()?)?;
    Ok(())
}

/// What the run found wrong.
pub fn problems(r: &Results) -> Vec<String> {
    let mut out = Vec::new();
    if py::truthy_of(r.get("error")) {
        out.push(format!("the script stopped: {}", py::str_of(r.get("error"))));
    }
    let truthy = |key: &str| py::truthy_of(r.get(key));
    let tool_exit = format!("the tool ended with {}", py::repr_of(r.get("tool_exit")));
    let steps: [(&str, bool, &str); 9] = [
        (
            "seed",
            py::eq_of(r.get("seed"), &json!("added")),
            "Chrome did not get its made-up password",
        ),
        (
            "export",
            truthy("export_pressed"),
            "Export passwords was not pressed in Chrome",
        ),
        (
            "question",
            truthy("password_question"),
            "Windows did not ask for the account's password",
        ),
        (
            "password",
            truthy("password_answered"),
            "Windows' password question was not answered",
        ),
        ("saved", truthy("saved"), "the file was not saved in Downloads"),
        (
            "import",
            truthy("import_pressed"),
            "Import passwords was not pressed in Thoron",
        ),
        ("open", truthy("open_dialog"), "Thoron did not show its Open dialog"),
        ("tool", py::eq_of(r.get("tool_exit"), &json!(0)), &tool_exit),
        (
            "wiped",
            matches!(r.get("file_left"), Some(Value::Bool(false))),
            "the password file was left",
        ),
    ];
    out.extend(
        steps
            .iter()
            .filter(|(_, ok, _)| !ok)
            .map(|(name, _, words)| format!("{name}: {words}")),
    );
    // P5.84: the window the guide's start of Thoron opened shows its page to UI Automation once it is uncovered and
    // in front; null when it opened no window. A run without the key is from before the measure, and passes it.
    if let Some(page) = r.get("new_window_page") {
        if page.as_i64().is_none_or(|elements| elements <= 0) {
            out.push(format!(
                "page: Thoron's window the guide opened showed no page to UI Automation, uncovered and in front ({})",
                py::repr_of(Some(page))
            ));
        }
    }
    let said = r.get("tool_said").map(py::str).unwrap_or_default();
    if !said.contains("The file holds 1 saved password(s)") {
        out.push("tool: it did not count the 1 password".into());
    }
    if !said.contains("overwritten and deleted (1 file(s))") {
        out.push("tool: it did not say the file was overwritten and deleted".into());
    }
    let logins: Vec<&Vec<Value>> = match r.get("thoron_logins") {
        Some(Value::List(items)) => items.iter().filter_map(Value::as_array).collect(),
        _ => Vec::new(),
    };
    let wanted = [json!(SITE), json!(USER)];
    let found = logins
        .iter()
        .any(|x| x.len() == 2 && py::eq(&x[0], &wanted[0]) && py::eq(&x[1], &wanted[1]));
    if !found {
        out.push(format!(
            "thoron: the made-up login is not in its password store ({} login(s))",
            logins.len()
        ));
    }
    out
}

/// Starts the Sandbox of the work folder prepare() made and waits for its results.
pub fn run(work: &Path, timeout: f64) -> Results {
    let started = shared::start(&work.join(WSB));
    let result = work.join("out").join("guide.json");
    let reached = work.join("out").join("reached.txt");
    if started.is_ok() {
        let end = py::monotonic() + timeout;
        while py::monotonic() < end {
            let text = |path: &Path| files::read_text_lossy(path).unwrap_or_default();
            if result.exists() && text(&result).contains("\"finished\"") {
                break;
            }
            if reached.exists() && text(&reached).contains(" done") {
                break;
            }
            py::sleep(5.0);
        }
        py::sleep(5.0);
        sb::close_sandbox(60.0);
    }
    let mut found = sb::read_results(&result);
    let reached_text = if reached.exists() {
        files::read_text_lossy(&reached).unwrap_or_default()
    } else {
        String::new()
    };
    found.insert("reached".into(), json!(reached_text));
    found
}

/// prepare(installer, work, tool, tools).
pub type Prepare<'a> = &'a dyn Fn(&Path, &Path, &Path, &Path) -> Result<(), Refused>;

/// What the tests change: Windows Sandbox's program and whether one runs, the preparation and the run.
pub struct Hooks<'a> {
    pub sandbox: PathBuf,
    pub sandbox_running: &'a dyn Fn() -> bool,
    pub prepare: Prepare<'a>,
    pub run: &'a dyn Fn(&Path, f64) -> Results,
}

impl Hooks<'static> {
    /// The real ones.
    pub fn real() -> Hooks<'static> {
        Hooks {
            sandbox: PathBuf::from(sb::SANDBOX),
            sandbox_running: &sb::sandbox_running,
            prepare: &prepare,
            run: &run,
        }
    }
}

/// The command line of the check; the exit status.
pub fn main(argv: &[String], out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    main_with(&Hooks::real(), argv, out, err)
}

/// `main()` with the hooks given.
pub fn main_with(hooks: &Hooks, argv: &[String], out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    let command = "sandbox-chrome-passwords-check";
    let opts = [
        Opt::new("--installer", Kind::Text)
            .required()
            .help("Thoron's installer (thoron_..._mini_installer.exe)"),
        Opt::new("--tool", Kind::Text)
            .required()
            .help("the guide's program (cargo build --release -p thoron-chrome-passwords)"),
        Opt::new("--work", Kind::Text).required(),
        Opt::new("--timeout", Kind::Float),
        shared::tools_option(),
    ];
    let description = DOC;
    let a = match shared::parse(command, description, &opts, argv, out, err) {
        Ok(a) => a,
        Err(code) => return code,
    };
    let resolve = |name: &str| thoron_common::paths::resolve(Path::new(a.get(name).unwrap_or_default()));
    let timeout = a.float("--timeout").unwrap_or(2700.0);
    // only one Sandbox can run at a time, and the end of the check closes the one that runs
    if !hooks.sandbox.is_file() {
        let _ = writeln!(
            out,
            "CHROME PASSWORDS GUIDE CHECK: NOT STARTED (Windows Sandbox is not on)"
        );
        return 1;
    }
    if (hooks.sandbox_running)() {
        let _ = writeln!(
            out,
            "CHROME PASSWORDS GUIDE CHECK: NOT STARTED (a Windows Sandbox is open already: close it first)"
        );
        return 1;
    }
    let work = resolve("--work");
    match (hooks.prepare)(
        &resolve("--installer"),
        &work,
        &resolve("--tool"),
        &shared::tools_folder(&a),
    ) {
        Ok(()) => {}
        Err(Refused::NotAWorkFolder(why)) => {
            let _ = writeln!(out, "CHROME PASSWORDS GUIDE CHECK: NOT STARTED ({why})");
            return 1;
        }
        Err(Refused::Exit(stop)) => return stop.exit(err),
    }
    let found = (hooks.run)(&work, timeout);
    report(&found, out)
}

/// What the run reached, its timeline, then the problems and the verdict; the exit status.
pub fn report(found: &Results, out: &mut dyn Write) -> u8 {
    let reached = found.get("reached").map(py::str).unwrap_or_default();
    let _ = writeln!(out, "{}", py::strip(&reached));
    if let Some(Value::List(timeline)) = found.get("timeline") {
        for item in timeline {
            let (when, what) = match item.as_array().map(Vec::as_slice) {
                Some([when, what]) => (when.as_f64().unwrap_or(0.0), what),
                _ => continue,
            };
            let text: String = py::dumps(what).chars().take(200).collect();
            let _ = writeln!(out, "{when:7.1}  {text}");
        }
    }
    if !py::truthy_of(found.get("finished")) {
        let _ = writeln!(out, "CHROME PASSWORDS GUIDE CHECK: NOT FINISHED");
        return 1;
    }
    let issues = problems(found);
    for issue in &issues {
        let _ = writeln!(out, "FAIL  {issue}");
    }
    let verdict = if issues.is_empty() {
        "PASSED".to_string()
    } else {
        format!("FAILED ({} problem(s))", issues.len())
    };
    let _ = writeln!(out, "CHROME PASSWORDS GUIDE CHECK: {verdict}");
    if issues.is_empty() {
        0
    } else {
        1
    }
}
