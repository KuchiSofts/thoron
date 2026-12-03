// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! `thoron-build win-env` against what tools/build/win_env.ps1 did: the folders, the bytes of the build-only git
//! config, and the variables of the window, here as the PowerShell lines that set them.

use std::fs;
use std::path::Path;

use super::{write, Temp};
use crate::win_env::{self, Hooks};

fn show(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

fn join(parent: &str, child: &str) -> String {
    win_env::join_path(parent, child)
}

#[test]
fn test_the_window_gets_the_variables_the_script_set() {
    let tmp = Temp::new("thoron-test-");
    let (root, home) = (show(&tmp.path().join("build")), show(&tmp.path().join("home")));
    write(Path::new(&join(&home, ".gitconfig")), "");
    let env = |name: &str| match name {
        "USERPROFILE" | "HOME" => Some(home.clone()),
        _ => None,
    };
    let hooks = Hooks {
        env: &env,
        vswhere: &|_| panic!("no vswhere is looked for without ProgramFiles(x86)"),
    };
    let lines = win_env::prepare(Some(&root), &hooks).unwrap();
    let depot = join(&root, "depot_tools");
    assert_eq!(
        lines,
        vec![
            format!("$env:THORON_BUILD_ROOT = '{root}'"),
            format!("$env:TEMP = '{}'", join(&root, "tmp")),
            "$env:TMP = $env:TEMP".to_string(),
            format!("$env:VPYTHON_VIRTUALENV_ROOT = '{}'", join(&root, "vpython")),
            "$env:DEPOT_TOOLS_WIN_TOOLCHAIN = '0'".to_string(),
            "$env:DEPOT_TOOLS_UPDATE = '0'".to_string(),
            format!("if (-not (($env:PATH -split ';') -contains '{depot}')) {{ $env:PATH = '{depot};' + $env:PATH }}"),
            format!("$env:GIT_CONFIG_GLOBAL = '{}'", join(&root, "gitconfig")),
            format!(
                "Write-Host 'Thoron build environment: root={root}  vs2026=(not found yet)  depot_tools first on \
                 PATH'"
            ),
        ]
    );
    assert!(Path::new(&join(&root, "tmp")).is_dir() && Path::new(&join(&root, "vpython")).is_dir());
    // LF line ends, no BOM, none after the last line, the user's own config with "/"
    assert_eq!(
        fs::read(join(&root, "gitconfig")).unwrap(),
        format!(
            "[include]\n\tpath = \"{}\"\n[core]\n\tautocrlf = false\n\tfilemode = false\n\tlongpaths = \
             true\n\tpreloadindex = true\n\tfscache = true",
            join(&home, ".gitconfig").replace('\\', "/")
        )
        .into_bytes()
    );
}

#[test]
fn test_the_build_root_and_visual_studio_come_from_where_the_script_took_them() {
    let tmp = Temp::new("thoron-test-");
    let (root, programs) = (show(&tmp.path().join("named root")), show(&tmp.path().join("pf")));
    let vswhere = format!("{programs}\\Microsoft Visual Studio\\Installer\\vswhere.exe");
    if cfg!(windows) {
        write(Path::new(&vswhere), "");
    }
    let env = |name: &str| match name {
        "THORON_BUILD_ROOT" => Some(root.clone()),
        "ProgramFiles(x86)" => Some(programs.clone()),
        "vs2026_install" => Some("an older answer".to_string()),
        _ => None,
    };
    let found = |asked: &Path| {
        assert_eq!(show(asked), vswhere);
        Some("C:\\VS 18".to_string())
    };
    let hooks = Hooks {
        env: &env,
        vswhere: &found,
    };
    let lines = win_env::prepare(None, &hooks).unwrap();
    assert_eq!(lines[0], format!("$env:THORON_BUILD_ROOT = '{root}'"));
    if cfg!(windows) {
        assert_eq!(lines[7], "$env:vs2026_install = 'C:\\VS 18'");
        assert!(lines[9].contains("  vs2026=C:\\VS 18  "));
    } else {
        // no vswhere there: what the window already has is shown, and nothing is set
        assert!(lines.iter().all(|line| !line.starts_with("$env:vs2026_install")));
        assert!(lines.last().unwrap().contains("  vs2026=an older answer  "));
    }

    // vswhere that finds nothing sets nothing: what the window already has is shown
    let hooks = Hooks {
        env: &env,
        vswhere: &|_| None,
    };
    let lines = win_env::prepare(None, &hooks).unwrap();
    assert!(lines.iter().all(|line| !line.starts_with("$env:vs2026_install")));
    assert!(lines.last().unwrap().contains("  vs2026=an older answer  "));
    // the default root is the script's (no test makes it)
    assert_eq!(win_env::DEFAULT_ROOT, "C:\\thoron-build");
}

#[test]
fn test_the_users_own_git_config_is_found_as_git_finds_it() {
    let tmp = Temp::new("thoron-test-");
    let (root, home) = (show(&tmp.path().join("build")), show(&tmp.path().join("home")));
    let included = |env: &dyn Fn(&str) -> Option<String>| -> String {
        let hooks = Hooks {
            env,
            vswhere: &|_| None,
        };
        win_env::prepare(Some(&root), &hooks).unwrap();
        let text = fs::read_to_string(join(&root, "gitconfig")).unwrap();
        text.lines().nth(1).unwrap().to_string()
    };
    let path = |file: &str| format!("\tpath = \"{}\"", file.replace('\\', "/"));
    let home_only = |name: &str| matches!(name, "USERPROFILE" | "HOME").then(|| home.clone());

    // neither file is there: the one in the home folder is named
    assert_eq!(included(&home_only), path(&join(&home, ".gitconfig")));
    // the shared one, when it alone is there
    let shared = join(&join(&join(&home, ".config"), "git"), "config");
    write(Path::new(&shared), "");
    assert_eq!(included(&home_only), path(&shared));
    // XDG_CONFIG_HOME moves it
    let xdg = show(&tmp.path().join("xdg"));
    let moved = join(&join(&xdg, "git"), "config");
    write(Path::new(&moved), "");
    let with_xdg = |name: &str| match name {
        "XDG_CONFIG_HOME" => Some(xdg.clone()),
        other => home_only(other),
    };
    assert_eq!(included(&with_xdg), path(&moved));
    // the one in the home folder wins
    write(Path::new(&join(&home, ".gitconfig")), "");
    assert_eq!(included(&with_xdg), path(&join(&home, ".gitconfig")));
    // GIT_CONFIG_GLOBAL wins over all, unless it is the build's own (a second run in one window)
    let named = |name: &str| match name {
        "GIT_CONFIG_GLOBAL" => Some("C:\\mine\\config".to_string()),
        other => home_only(other),
    };
    assert_eq!(included(&named), "\tpath = \"C:/mine/config\"");
    let own = join(&root, "gitconfig").to_uppercase();
    let again = |name: &str| match name {
        "GIT_CONFIG_GLOBAL" => Some(own.clone()),
        other => home_only(other),
    };
    assert_eq!(included(&again), path(&join(&home, ".gitconfig")));
}

#[test]
fn test_a_value_cannot_end_its_string_or_its_line() {
    assert_eq!(win_env::quoted("C:\\a b"), "'C:\\a b'");
    assert_eq!(win_env::quoted("it's"), "'it''s'");
    assert_eq!(win_env::quoted("$(x) `n \"y\""), "'$(x) `n \"y\"'");
    // what is not ASCII goes by its number: the window's code page cannot spoil it, and the other quote
    // characters that end a string for PowerShell never stand inside one
    assert_eq!(win_env::quoted("a\u{2018}b"), "('a' + [char]0x2018 + 'b')");
    assert_eq!(
        win_env::quoted("\u{5d0}\u{5d1}\\x"),
        "('' + [char]0x05D0 + [char]0x05D1 + '\\x')"
    );
    assert_eq!(
        win_env::quoted("C:\\\u{e9}'\u{1f600}"),
        "('C:\\' + [char]0x00E9 + '''' + [char]0xD83D + [char]0xDE00)"
    );
    assert_eq!(win_env::quoted(""), "''");
    assert!(win_env::quoted("\u{201b}\u{2019} \u{5d0}").is_ascii());

    let tmp = Temp::new("thoron-test-");
    let home = show(&tmp.path().join("home"));
    let env = |name: &str| matches!(name, "USERPROFILE" | "HOME").then(|| home.clone());
    let hooks = Hooks {
        env: &env,
        vswhere: &|_| None,
    };
    let root = show(&tmp.path().join("build\n$env:X = 1"));
    assert_eq!(
        win_env::prepare(Some(&root), &hooks),
        Err("the build root holds a line end or another control character; nothing was changed".to_string())
    );
    assert_eq!(
        win_env::prepare(Some(""), &hooks),
        Err("--build-root is empty".to_string())
    );
    assert!(fs::read_dir(tmp.path()).unwrap().next().is_none(), "nothing was made");

    // a root that is a file: nothing is printed for PowerShell to run
    let file = tmp.path().join("a file");
    write(&file, "");
    let problem = win_env::prepare(Some(&show(&file)), &hooks).unwrap_err();
    assert!(problem.starts_with("cannot make the folder "), "{problem}");

    let quote = show(&tmp.path().join("o'brien"));
    let lines = win_env::prepare(Some(&quote), &hooks).unwrap();
    assert_eq!(
        lines[0],
        format!("$env:THORON_BUILD_ROOT = '{}'", quote.replace('\'', "''"))
    );
}

#[test]
fn test_a_line_end_never_reaches_powershell_as_a_line_end() {
    assert_eq!(win_env::quoted("a\nb"), "('a' + [char]0x000A + 'b')");
    assert_eq!(win_env::quoted("\r"), "('' + [char]0x000D)");
    // the Visual Studio folder the window already has is only shown, so it is written safely and not refused
    let tmp = Temp::new("thoron-test-");
    let home = show(&tmp.path().join("home"));
    let env = |name: &str| match name {
        "USERPROFILE" | "HOME" => Some(home.clone()),
        "vs2026_install" => Some("C:\\VS\nRemove-Item x".to_string()),
        _ => None,
    };
    let hooks = Hooks {
        env: &env,
        vswhere: &|_| None,
    };
    let lines = win_env::prepare(Some(&show(&tmp.path().join("build"))), &hooks).unwrap();
    assert!(
        lines.iter().all(|line| !line.contains('\n') && line.is_ascii()),
        "{lines:?}"
    );
    assert!(lines.last().unwrap().contains("[char]0x000A + 'Remove-Item x"));
}
