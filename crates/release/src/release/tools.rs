// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The programs a person runs beside Thoron (ROADMAP R.2): the import guide's tools (docs/user/IMPORT.md), and on
//! Windows the portable takeover and the program rename. Given with `--tools`, they are checked before anything is
//! packaged (each one there, built for the variant's processor, and answering `--help` with 0 where this computer
//! can run them) and put into one archive per platform and processor beside the installer:
//! `thoron-<version>-win-x64-tools.zip`, `thoron-<version>-linux-x64-tools.tar.xz` and the like. The archive is
//! listed in SHA256SUMS, so its minisign signature covers it, and its Windows programs are signed with Authenticode
//! when the release signs.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use thoron_common::tar::{self, Header};
use thoron_common::xz;

use super::*;
use crate::zip::{self, ZipInfo};
use crate::{elf_check, pe_check, portable, portable_linux};

/// The programs of the archive as `cargo build --release --locked` names them (with `.exe` on Windows), what each
/// does, and whether it is for Windows only: the portable takeover needs Windows' DPAPI and the program rename
/// moves a Windows install, so on Linux both only refuse and stay out of its archive.
pub const TOOL_PROGRAMS: [(&str, &str, bool); 7] = [
    (
        "thoron-detect",
        "lists the browsers and profiles of your account",
        false,
    ),
    (
        "thoron-import-profile",
        "copies Thorium's whole profile into an empty Thoron profile",
        false,
    ),
    (
        "thoron-sessions",
        "brings the open windows, tabs and tab groups of Chrome, Thorium or Thoron",
        false,
    ),
    (
        "thoron-firefox-sessions",
        "brings Firefox's open windows, tabs and tab groups",
        false,
    ),
    (
        "thoron-chrome-passwords",
        "guides Chrome's password export into Thoron, then wipes the file",
        false,
    ),
    (
        "thoron-adopt-portable",
        "takes a Thorium portable folder over into a Thoron portable copy",
        true,
    ),
    (
        "thoron-exe-rename",
        "moves an install from before the program rename (thorium.exe) over",
        true,
    ),
];

/// The programs of `variant`'s archive and what each does.
pub fn tool_programs(variant: &str) -> Vec<(&'static str, &'static str)> {
    let windows = variant.starts_with("win-");
    TOOL_PROGRAMS
        .iter()
        .filter(|(_, _, windows_only)| windows || !windows_only)
        .map(|(name, what, _)| (*name, *what))
        .collect()
}
/// The one folder inside the archive.
pub const TOOLS_FOLDER: &str = "ThoronTools";
pub const TOOLS_README: &str = "README.txt";
/// How long a program may take to answer `--help`.
pub const HELP_SECONDS: u64 = 60;

/// What runs a program with `--help` (the tests take it instead): how it ended, or why it did not run.
pub type ToolHelp<'a> = Box<dyn Fn(&Path) -> Result<run::Done, String> + 'a>;

/// The platform and processor of a variant (`win-x64` of `win-x64-avx2`): what the tools are built for, as they
/// need no AVX2.
pub fn tools_target(variant: &str) -> String {
    variant.splitn(3, '-').take(2).collect::<Vec<_>>().join("-")
}

/// The archive's name, after the other files of a release: `thoron-<version>-win-x64-tools.zip`, and `.tar.xz`
/// on Linux.
pub fn tools_name(version: &str, variant: &str) -> String {
    let target = tools_target(variant);
    if variant.starts_with("linux-") {
        format!("thoron-{version}-{target}-tools.tar.xz")
    } else {
        format!("thoron-{version}-{target}-tools.zip")
    }
}

/// A program's file name on the variant's platform.
pub fn tool_file(name: &str, variant: &str) -> String {
    if variant.starts_with("win-") {
        format!("{name}.exe")
    } else {
        name.to_string()
    }
}

/// Whether this computer can start programs built for `variant`: the same system and processor.
pub fn can_start_tools(variant: &str) -> bool {
    let system = if cfg!(windows) {
        "win"
    } else if cfg!(target_os = "linux") {
        "linux"
    } else {
        "other"
    };
    let processor = match std::env::consts::ARCH {
        "x86_64" => "x64",
        "aarch64" => "arm64",
        other => other,
    };
    tools_target(variant) == format!("{system}-{processor}")
}

/// Why a program is not one for the variant's processor, read as the checks of the browser's own programs read
/// it: the PE machine on Windows, the ELF class, byte order, machine and loader on Linux.
fn machine_problems(file: &str, data: &[u8], variant: &str) -> Vec<String> {
    if variant.starts_with("linux-") {
        return elf_check::problems_of(file, data, &tools_target(variant));
    }
    let want = match pe_check::machine_of(variant) {
        Ok(want) => want,
        Err(e) => return vec![e.0],
    };
    let mut problems = match pe_check::file_machine(data) {
        Err(e) => vec![format!("{file}: not a PE file this check can read ({})", e.0)],
        Ok(machine) if machine != want => vec![format!(
            "{file}: built for {}, not {}",
            pe_check::machine_name(machine),
            pe_check::machine_name(want)
        )],
        Ok(_) => Vec::new(),
    };
    problems.extend(pe_check::mitigation_problems(file, data));
    problems
}

/// ROADMAP R.2: why the programs in `folder` may not go into the release's tools archive: one is missing, is built
/// for another processor than the variant's, or does not end with 0 when `help` runs it with `--help`. They are
/// run only when `start` is true: this computer can run programs of the variant (can_start_tools).
pub fn tools_problems(
    folder: &Path,
    variant: &str,
    start: bool,
    help: &dyn Fn(&Path) -> Result<run::Done, String>,
) -> Result<Vec<String>, Error> {
    if !folder.is_dir() {
        return Ok(vec![format!(
            "the folder {} is not there (--tools names it)",
            name_of(folder)
        )]);
    }
    let mut out = Vec::new();
    for (name, _) in tool_programs(variant) {
        let file = tool_file(name, variant);
        let path = folder.join(&file);
        if !path.is_file() {
            out.push(format!(
                "{file} is missing (cargo build --release --locked -p {name} builds it)"
            ));
            continue;
        }
        let wrong = machine_problems(&file, &read_bytes(&path)?, variant);
        if !wrong.is_empty() {
            out.extend(wrong);
            continue;
        }
        if !start {
            continue;
        }
        match help(&path) {
            Ok(done) if done.ok() => {}
            Ok(done) => out.push(format!("{file} --help ended with {}, not 0", done.returncode())),
            Err(why) => out.push(format!("{file} --help did not run: {why}")),
        }
    }
    Ok(out)
}

/// A program run with `--help` for real: nothing on its input, its output not kept, stopped after HELP_SECONDS.
pub fn real_tool_help(program: &Path) -> Result<run::Done, String> {
    let name = shown(program);
    let mut child = Command::new(program)
        .arg("--help")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| run::spawn_error(&e, &name))?;
    let start = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                return Ok(run::Done {
                    code: run::status_code(status),
                    stdout: Vec::new(),
                    stderr: Vec::new(),
                })
            }
            Ok(None) if start.elapsed() >= Duration::from_secs(HELP_SECONDS) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!("it did not end within {HELP_SECONDS} s"));
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(20)),
            Err(e) => return Err(run::spawn_error(&e, &name)),
        }
    }
}

/// The archive's README.txt: what each program does, and where its guide is. CRLF line ends for Windows.
pub fn tools_readme(version: &str, variant: &str) -> String {
    let windows = variant.starts_with("win-");
    let system = if windows { "Windows" } else { "Linux" };
    let processor = if tools_target(variant).ends_with("-arm64") {
        "ARM64"
    } else {
        "x64"
    };
    let title = format!("Thoron's tools {version} for {system} ({processor})");
    let mut lines: Vec<String> = vec![
        title.clone(),
        "=".repeat(title.len()),
        String::new(),
        "Small programs to run beside Thoron. They need nothing else installed.".into(),
        String::new(),
    ];
    let programs = tool_programs(variant);
    let width = programs
        .iter()
        .map(|(name, _)| tool_file(name, variant).len())
        .max()
        .unwrap_or(0)
        + 2;
    lines.extend(
        programs
            .iter()
            .map(|(name, what)| format!("  {:<width$}{what}", tool_file(name, variant))),
    );
    lines.extend(
        [
            "",
            "Each one says how it is used with --help. The guides, with every step,",
            "are in Thoron's source, https://github.com/KuchiSofts/thoron:",
            "",
            "  docs/user/IMPORT.md                the imports",
        ]
        .map(String::from),
    );
    if windows {
        lines.extend(
            [
                "  docs/user/PORTABLE_PASSPHRASE.md   the portable takeover",
                "  docs/build/WINDOWS.md              the program rename",
            ]
            .map(String::from),
        );
    }
    lines.extend(
        [
            "",
            "Source, licence and credits: https://github.com/KuchiSofts/thoron",
            "",
        ]
        .map(String::from),
    );
    lines.join(if windows { "\r\n" } else { "\n" })
}

/// A signer lent for one step, the caller keeping it.
pub fn lend<'s>(signer: &'s mut SignerRef<'_>) -> SignerRef<'s> {
    match signer {
        Some(sign) => Some(&mut **sign),
        None => None,
    }
}

fn tar_error(error: std::io::Error, target: &Path) -> Error {
    Error::Release(format!("{}: {error}", name_of(target)))
}

/// The archive of the tools in `folder` (the gates of tools_problems passed), made in `dist` and returned. With
/// `signer` (a Windows release that signs) the programs are signed copies in `signed_dir`, each checked to be
/// signed and timestamped; the build's own files are never changed. The same files give the same bytes: sorted
/// names, one fixed time, no owner.
#[allow(clippy::too_many_arguments)]
pub fn add_tools(
    folder: &Path,
    dist: &Path,
    version: &str,
    variant: &str,
    signer: SignerRef,
    signed_dir: Option<&Path>,
    hooks: &Hooks,
) -> Result<PathBuf, Error> {
    let mut programs = Vec::new();
    for (name, _) in tool_programs(variant) {
        let file = tool_file(name, variant);
        let path = folder.join(&file);
        let wrong = machine_problems(&file, &read_bytes(&path)?, variant);
        if !wrong.is_empty() {
            return refuse(format!("tools: {}", wrong.join("; ")));
        }
        programs.push(path);
    }
    if let (Some(signer), Some(signed_dir), true) = (signer, signed_dir, variant.starts_with("win-")) {
        let into = signed_dir.join("tools");
        make_dirs(&into)?;
        let mut copies = Vec::new();
        for path in &programs {
            let copy = into.join(name_of(path));
            copy2(path, &copy)?;
            copies.push(copy);
        }
        signer(&copies)?;
        let unsigned = signature_problems(&copies, &mut |f: &[PathBuf]| (hooks.check_signatures)(f))?;
        if !unsigned.is_empty() {
            return refuse(format!("authenticode: {}", unsigned.join("; ")));
        }
        programs = copies;
    }
    let mut entries: Vec<(String, Vec<u8>, u32)> =
        vec![(TOOLS_README.into(), tools_readme(version, variant).into_bytes(), 0o644)];
    for path in &programs {
        entries.push((name_of(path), read_bytes(path)?, 0o755));
    }
    entries.sort_by(|a, b| a.0.cmp(&b.0));
    let target = dist.join(tools_name(version, variant));
    if variant.starts_with("linux-") {
        let file = xz::Writer::create(&target, 9).map_err(|e| open_error(&e, &target))?;
        let mut writer = tar::Writer::new(file, tar::Format::Pax);
        let mut top = Header::new(TOOLS_FOLDER);
        top.kind = tar::DIRECTORY;
        top.mode = 0o755;
        top.mtime = portable_linux::EPOCH;
        writer.add(&top).map_err(|e| tar_error(e, &target))?;
        for (name, data, mode) in &entries {
            let mut info = Header::new(&format!("{TOOLS_FOLDER}/{name}"));
            info.mode = *mode;
            info.mtime = portable_linux::EPOCH;
            writer.add_data(&info, data).map_err(|e| tar_error(e, &target))?;
        }
        writer
            .finish()
            .and_then(xz::Writer::finish)
            .map_err(|e| tar_error(e, &target))?;
    } else {
        let fail = |e: std::io::Error| open_error(&e, &target);
        let mut z = zip::Writer::create(&target, true).map_err(fail)?;
        for (name, data, _) in &entries {
            let mut info = ZipInfo::new(&format!("{TOOLS_FOLDER}/{name}"), zip::date_time(portable::EPOCH))
                .map_err(Error::Release)?;
            info.compress_type = zip::DEFLATED;
            info.create_system = 0; // the same on every system that makes it
            info.external_attr = 0x20; // a plain Windows file
            z.writestr(info, data).map_err(fail)?;
        }
        z.close().map_err(fail)?;
    }
    Ok(target)
}
