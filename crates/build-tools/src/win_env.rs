// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The build environment of a PowerShell window on Windows: the work of tools/build/win_env.ps1, which was
//! dot-sourced. A program cannot change the environment of the window that started it, so this one does what needs
//! no window (the folders, the build-only git config) and prints the PowerShell lines that set the variables;
//! `thoron-build win-env | Invoke-Expression` runs them. The variables, their values and the bytes of the git
//! config are the script's.
//!
//! What is not as the script did it, on purpose: a folder or a file that cannot be written ends the program with
//! nothing printed (the script went on and left the window half set); a build root, a Visual Studio folder or a git
//! config path with a line end or another control character in it is refused; and it runs on Windows only (the
//! script, a Windows PowerShell file, did not run elsewhere).

use std::fs;
use std::path::Path;
use std::process::{Command, Stdio};

use thoron_common::pyargs::{Opt, Parser};

pub const DESCRIPTION: &str = "\
Thoron's Windows build environment, for the PowerShell window it is run from:

    thoron-build win-env | Invoke-Expression          (build root: THORON_BUILD_ROOT, else C:\\thoron-build)
    thoron-build win-env --build-root C:\\build | Invoke-Expression

A program cannot change the environment of the window that started it. This one makes the build root's tmp and
vpython folders, writes the build-only git config, and prints the lines that set the variables for PowerShell to
run. It changes only that window's environment. Nothing machine-wide, and the user's global git config is never
modified: the build-only git config includes it (so hooks still apply) and overrides only the settings a Chromium
checkout needs.
Exit status: 0 done, 1 a folder or the git config could not be written, or not on Windows (nothing is printed then).";

pub const DEFAULT_ROOT: &str = r"C:\thoron-build";
/// The Visual Studio that vswhere is asked for: the 2026 release.
const VS_VERSION: &str = "[18.0,19.0)";

/// What the program asks of the computer; tests give their own answers.
pub struct Hooks<'a> {
    /// An environment variable (none when it is not set).
    pub env: &'a dyn Fn(&str) -> Option<String>,
    /// vswhere run for the folder Visual Studio is installed in: the first line it prints.
    pub vswhere: &'a dyn Fn(&Path) -> Option<String>,
}

/// `& $vswhere -version '[18.0,19.0)' -products * -property installationPath | Select-Object -First 1`, with
/// vswhere asked for UTF-8 (PowerShell read its answer in the window's code page).
pub fn run_vswhere(vswhere: &Path) -> Option<String> {
    let out = Command::new(vswhere)
        .args([
            "-utf8",
            "-version",
            VS_VERSION,
            "-products",
            "*",
            "-property",
            "installationPath",
        ])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    String::from_utf8_lossy(&out.stdout).lines().next().map(str::to_string)
}

/// `Join-Path parent child`.
pub fn join_path(parent: &str, child: &str) -> String {
    format!(
        "{}{}{child}",
        parent.trim_end_matches(['\\', '/']),
        std::path::MAIN_SEPARATOR
    )
}

/// A text as a PowerShell expression that is ASCII whatever the text holds: its ASCII parts in single quotes
/// (nothing in them is expanded, a quote is doubled), every other character by its number. The window reads this
/// program's output in its own code page, which a character outside ASCII would not survive, and runs it one line
/// at a time, so a line end is written by its number too.
pub fn quoted(text: &str) -> String {
    let mut parts: Vec<String> = Vec::new();
    let mut plain = String::new();
    let mut units = [0u16; 2];
    for c in text.chars() {
        if c.is_ascii() && !c.is_ascii_control() {
            if c == '\'' {
                plain.push('\'');
            }
            plain.push(c);
            continue;
        }
        // a text comes first, so that PowerShell joins texts and does not add numbers
        if !plain.is_empty() || parts.is_empty() {
            parts.push(format!("'{plain}'"));
            plain.clear();
        }
        for unit in c.encode_utf16(&mut units) {
            parts.push(format!("[char]0x{unit:04X}"));
        }
    }
    if !plain.is_empty() || parts.is_empty() {
        parts.push(format!("'{plain}'"));
    }
    if parts.len() == 1 {
        return parts.remove(0);
    }
    format!("({})", parts.join(" + "))
}

/// The build-only git config: the user's own included, and the settings a Chromium checkout needs. LF line ends,
/// none after the last line.
pub fn git_config_text(user_config: &str) -> String {
    format!(
        "[include]\n\tpath = \"{}\"\n[core]\n\tautocrlf = false\n\tfilemode = false\n\tlongpaths = true\n\tpreloadindex \
         = true\n\tfscache = true",
        user_config.replace('\\', "/")
    )
}

/// Makes the folders and the git config of the build root, and gives the PowerShell lines that set the window's
/// variables. Err: what could not be done; nothing is to be printed then.
pub fn prepare(build_root: Option<&str>, hooks: &Hooks) -> Result<Vec<String>, String> {
    // PowerShell counts a variable that is empty as not set
    let env = |name: &str| (hooks.env)(name).filter(|value| !value.is_empty());
    let root = match build_root {
        Some("") => return Err("--build-root is empty".to_string()),
        Some(given) => given.to_string(),
        None => env("THORON_BUILD_ROOT").unwrap_or_else(|| DEFAULT_ROOT.to_string()),
    };
    let plain = |what: &str, value: &str| -> Result<(), String> {
        if value.chars().any(char::is_control) {
            return Err(format!(
                "{what} holds a line end or another control character; nothing was changed"
            ));
        }
        Ok(())
    };
    plain("the build root", &root)?;
    let (tmp, vpython) = (join_path(&root, "tmp"), join_path(&root, "vpython"));
    let depot = join_path(&root, "depot_tools");
    let git_config = join_path(&root, "gitconfig");

    let mut vs = None;
    if let Some(programs) = env("ProgramFiles(x86)") {
        let vswhere = format!("{programs}\\Microsoft Visual Studio\\Installer\\vswhere.exe");
        if Path::new(&vswhere).exists() {
            vs = (hooks.vswhere)(Path::new(&vswhere)).filter(|folder| !folder.is_empty());
        }
    }
    if let Some(folder) = &vs {
        plain("the Visual Studio folder", folder)?;
    }

    // The user's own global config, found the way git finds it (so their hooks always apply).
    let home = env(if cfg!(windows) { "USERPROFILE" } else { "HOME" })
        .or_else(|| Some(format!("{}{}", env("HOMEDRIVE")?, env("HOMEPATH")?)))
        .unwrap_or_default();
    let xdg = env("XDG_CONFIG_HOME").unwrap_or_else(|| join_path(&home, ".config"));
    let own = join_path(&home, ".gitconfig");
    let shared = join_path(&join_path(&xdg, "git"), "config");
    let user_config = match env("GIT_CONFIG_GLOBAL") {
        // PowerShell compares texts without regard to case
        Some(given) if given.to_lowercase() != git_config.to_lowercase() => given,
        _ if Path::new(&own).exists() => own,
        _ if Path::new(&shared).exists() => shared,
        _ => own,
    };
    plain("the path of your git config", &user_config)?;

    for folder in [&tmp, &vpython] {
        fs::create_dir_all(folder).map_err(|error| format!("cannot make the folder {folder}: {error}"))?;
    }
    // UTF-8 without a BOM: a non-ASCII home path must not turn into '?', or git would skip the include.
    fs::write(&git_config, git_config_text(&user_config))
        .map_err(|error| format!("cannot write {git_config}: {error}"))?;

    let mut lines = vec![
        format!("$env:THORON_BUILD_ROOT = {}", quoted(&root)),
        // keep temporary build files off C:
        format!("$env:TEMP = {}", quoted(&tmp)),
        "$env:TMP = $env:TEMP".to_string(),
        format!("$env:VPYTHON_VIRTUALENV_ROOT = {}", quoted(&vpython)),
        // use the locally installed Visual Studio
        "$env:DEPOT_TOOLS_WIN_TOOLCHAIN = '0'".to_string(),
        // pinned: depot_tools updates only on a gclient run that sets this to 1 (its first run), never silently
        "$env:DEPOT_TOOLS_UPDATE = '0'".to_string(),
        // the window's own PATH is read there, not here: this program's PATH may have more on it
        format!(
            "if (-not (($env:PATH -split ';') -contains {depot})) {{ $env:PATH = {start} + $env:PATH }}",
            depot = quoted(&depot),
            start = quoted(&format!("{depot};"))
        ),
    ];
    if let Some(folder) = &vs {
        lines.push(format!("$env:vs2026_install = {}", quoted(folder)));
    }
    lines.push(format!("$env:GIT_CONFIG_GLOBAL = {}", quoted(&git_config)));
    let shown = vs
        .or_else(|| env("vs2026_install"))
        .unwrap_or_else(|| "(not found yet)".to_string());
    lines.push(format!(
        "Write-Host {}",
        quoted(&format!(
            "Thoron build environment: root={root}  vs2026={shown}  depot_tools first on PATH"
        ))
    ));
    Ok(lines)
}

pub fn main(prog: &str, argv: &[String]) -> u8 {
    let options = vec![Opt::value("--build-root")
        .metavar("FOLDER")
        .help("the build root (default: THORON_BUILD_ROOT, else C:\\thoron-build)")];
    let args = match Parser::new(prog, DESCRIPTION, options).parse(argv) {
        Ok(args) => args,
        Err(stop) => return stop.print() as u8,
    };
    if !cfg!(windows) {
        // elsewhere it would make a folder named C:\thoron-build where it runs
        eprintln!("{prog}: the Windows build environment is for Windows only");
        return 1;
    }
    let hooks = Hooks {
        env: &|name| std::env::var(name).ok(),
        vswhere: &run_vswhere,
    };
    match prepare(args.get("--build-root"), &hooks) {
        Ok(lines) => {
            for line in lines {
                println!("{line}");
            }
            0
        }
        Err(problem) => {
            // on stderr: stdout is what PowerShell runs
            eprintln!("{prog}: {problem}");
            1
        }
    }
}
