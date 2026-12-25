// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! `thoron-qa-mail thoron-setup-check`: ThoronSetup.exe, the one installer for good, with real programs and offline
//! (ROADMAP P3.19, P3.10). The releases are made and signed with the published test key by
//! thoron-update-manifest. The whole text is [`crate::texts::THORON_SETUP_DOC`].
//!
//! `setup_problems` (why a ThoronSetup.exe may not ship) is the release program's (`thoron-release`), which `--shipped`
//! uses; a copy is here, as thoron-release keeps its own to itself.

use std::io::Write;
use std::path::Path;
use std::process::Command;

use thoron_common::pyjson::json;
use thoron_common::sha256;
use thoron_qa::about_updater_states_check::{manifest_error, seed_take_up_share};
use thoron_qa::error::{Error, Result};
use thoron_qa::process::Process;
use thoron_qa::{files, py};
use thoron_update_manifest as mf;

use crate::common::ended;

/// The phrase whose SHA-256 is the published test key.
pub const TEST_KEY_PHRASE: &[u8] = b"thoron-update test vectors: a key for tests only, never a release key";
pub const URL: &str = "https://github.com/KuchiSofts/thoron/releases/download/v0.1.2/";
/// Above the build of ThoronSetup under test (its major version included), so "too old" can ask for an updater
/// newer than it.
pub const VERSION: &str = "199.0.8127.9000";

/// The release's installer.
pub fn installer() -> String {
    format!("thoron-{VERSION}-win-x64-avx2-installer.exe")
}

/// How a case's release is made (`how`).
#[derive(Clone, Debug, Default)]
pub struct How {
    pub change: bool,
    pub forge: bool,
    pub min_updater: Option<&'static str>,
    /// The installed copy's version folders: the case runs `--scheduled` against a program folder made for it.
    pub program: Option<&'static [&'static str]>,
    pub mode: Option<&'static str>,
    /// The copy's share of the staged take-up (ROADMAP P3.29), written as the take-up record of the update folder
    /// beside the program folder before the case; a case without one gets 0, so the daily look installs at once.
    pub share: Option<f64>,
    /// The release is published without its installer, so a download Setup tries ends in exit 4 (the case shows
    /// that nothing was downloaded).
    pub no_installer: bool,
    /// The release's installer is thoron-installer-stand-in, which ends with this code (0 installs, ROADMAP P3.45;
    /// 3, 4 and 125 say why nothing was, P3.47); without one, the stand-in that ends with 1.
    pub ends_with: Option<u8>,
    /// The release is kept as refused before (ROADMAP P3.47) with this reason, in the update folder's
    /// refused-release beside the program folder: the daily look downloads nothing.
    pub refused_before: Option<&'static str>,
    /// Before the run, the update folder's `update-serial` is one above the release's (ROADMAP P3.49), as a browser of
    /// the copy leaves it that accepted a newer manifest; it is removed after the run, as the cases share the folder.
    pub seen_by_a_browser: bool,
    /// After the run, the update folder's refused-release must name the release with this reason (ROADMAP P3.47),
    /// which proves the write of the Setup built.
    pub kept_after: Option<&'static str>,
}

/// One case: its name, how the release is made, its switches, the exit code wanted and words of the message.
pub struct Case {
    pub name: &'static str,
    pub how: How,
    pub extra: Vec<String>,
    pub want: i64,
    pub words: &'static str,
}

/// `CASES` (the "expired" case's clock is 200 days on from now).
pub fn cases() -> Vec<Case> {
    let none = How::default;
    let program = |versions: &'static [&'static str]| How {
        program: Some(versions),
        ..How::default()
    };
    let case = |name, how, extra: &[&str], want, words| Case {
        name,
        how,
        extra: extra.iter().map(|s| s.to_string()).collect(),
        want,
        words,
    };
    let expired = format!("--now={}", py::time().floor() as i64 + 200 * 86400);
    vec![
        // the stand-in ends with 1, the mini installer's GENERIC_ERROR: run, and no install (ROADMAP P3.45)
        case("good", none(), &[], 6, "stopped with code 1"),
        case(
            "changed",
            How {
                change: true,
                ..How::default()
            },
            &[],
            5,
            "is not the installer",
        ),
        case(
            "forged",
            How {
                forge: true,
                ..How::default()
            },
            &[],
            2,
            "cannot verify the release (bad_signature)",
        ),
        case("expired", none(), &[&expired], 2, "expired"),
        case(
            "processor sse4",
            none(),
            &["--assume-cpu=sse4"],
            3,
            "no installer for this computer yet",
        ),
        case("processor old", none(), &["--assume-cpu=old"], 3, "too old for Thoron"),
        case(
            "too old",
            How {
                min_updater: Some(VERSION),
                ..How::default()
            },
            &[],
            7,
            "Download Thoron Setup again",
        ),
        // the daily look (P3.10): `program` is the installed copy's folder, its version folders and its update mode
        case(
            "scheduled newer",
            program(&["158.0.8127.3010"]),
            &["--scheduled", "--variant=win-x64-avx2"],
            6,
            "stopped with code 1",
        ),
        case(
            "scheduled same",
            program(&["158.0.8127.3010", VERSION]),
            &["--scheduled"],
            8,
            "is the newest",
        ),
        case(
            "scheduled installed is newer",
            program(&["199.0.8127.9500"]),
            &["--scheduled"],
            8,
            "is the newest",
        ),
        case(
            "scheduled notify",
            How {
                mode: Some("notify"),
                ..program(&["158.0.8127.3010"])
            },
            &["--scheduled"],
            9,
            "not automatic",
        ),
        case(
            "scheduled off",
            How {
                mode: Some("off"),
                ..program(&["158.0.8127.3010"])
            },
            &["--scheduled"],
            9,
            "not automatic",
        ),
        case(
            "scheduled keeps its build",
            program(&["158.0.8127.3010"]),
            &["--scheduled", "--variant=win-x64-sse4"],
            3,
            "no installer for this computer yet",
        ),
        case(
            "scheduled metered",
            program(&["158.0.8127.3010"]),
            &["--scheduled", "--assume-metered"],
            10,
            "not downloaded on a metered connection",
        ),
        // P3.29: a copy whose share is the whole limit waits its turn, and nothing is downloaded (the release has no
        // installer to download)
        case(
            "scheduled waits its turn",
            How {
                share: Some(1.0),
                no_installer: true,
                ..program(&["158.0.8127.3010"])
            },
            &["--scheduled", "--variant=win-x64-avx2"],
            11,
            "installs it in its turn",
        ),
        // P3.47: a release its installer refused before (a copy for every user is there) is not downloaded by the
        // daily look (the release has no installer to download), and Setup says so and why; the runs by hand after
        // it try it again, and the last one, which installs, ends the record
        case(
            "scheduled refused before",
            How {
                refused_before: Some("every_user_copy"),
                no_installer: true,
                ..program(&["158.0.8127.3010"])
            },
            &["--scheduled", "--variant=win-x64-avx2"],
            16,
            "was not downloaded again: its installer refused it before, because Thoron is installed for every user",
        ),
        // P3.49: a browser of the copy accepted a newer manifest, so this one is a replay for Setup too, and nothing is
        // downloaded (the release has no installer to download)
        case(
            "scheduled replayed",
            How {
                seen_by_a_browser: true,
                no_installer: true,
                ..program(&["158.0.8127.3010"])
            },
            &["--scheduled", "--variant=win-x64-avx2"],
            2,
            "cannot verify the release (replayed)",
        ),
        // P3.47: a run by hand whose installer says why it installed nothing: Thoron is installed for every user
        // and it started that copy (3), a newer version is installed (4), the person pressed Cancel (125)
        case(
            "by hand every user",
            How {
                ends_with: Some(3),
                ..program(&["158.0.8127.3010"])
            },
            &[],
            16,
            "installed for every user of this computer",
        ),
        case(
            "by hand newer installed",
            How {
                ends_with: Some(4),
                // the record said every_user_copy (the seed, then the run before): newer_installed is this run's write
                kept_after: Some("newer_installed"),
                ..program(&["158.0.8127.3010"])
            },
            &[],
            17,
            "A newer version of Thoron is already installed",
        ),
        case(
            "by hand cancelled",
            How {
                ends_with: Some(125),
                ..program(&["158.0.8127.3010"])
            },
            &[],
            18,
            "was cancelled",
        ),
        // P3.45, P3.46: a run by hand of a copy installed for this user takes the update lock, and a stand-in that
        // ends with 0 is an install (last: it records the release in the update folder the cases share)
        case(
            "by hand installs",
            How {
                ends_with: Some(0),
                ..program(&["158.0.8127.3010"])
            },
            &[],
            0,
            "is installed",
        ),
    ]
}

/// What the runs wrote to update.log in the update folder beside the program folders (ROADMAP P3.32): a line for
/// each daily look and for the run by hand, with its reason, and no path, name or address; the problems found.
pub fn log_problems(update: &Path) -> Vec<String> {
    let log = std::fs::read_to_string(update.join("update.log")).unwrap_or_default();
    let mut problems: Vec<String> = crate::about_updater_states_check::log_problems(&log, update)
        .into_iter()
        .map(|p| format!("update.log: {p}"))
        .collect();
    // P3.45: a run that ran a stand-in names its exit code
    for (reason, scheduled, also) in [
        ("installer_failed", true, Some("installer=1")),
        ("up_to_date", true, None),
        ("mode_notify", true, None),
        ("mode_off", true, None),
        ("metered", true, None),
        ("take_up", true, None),
        ("refused_before", true, None),
        ("replayed", true, None),
        ("every_user_copy", false, Some("installer=3")),
        ("newer_installed", false, Some("installer=4")),
        ("cancelled", false, Some("installer=125")),
        ("installed", false, Some("installer=0")),
    ] {
        let wanted = format!("reason={reason}");
        let run = if scheduled { "scheduled=yes" } else { "scheduled=no" };
        let found = log.lines().any(|line| {
            let words: Vec<&str> = line.split(' ').collect();
            words.get(1) == Some(&"setup_ended")
                && words.contains(&run)
                && words.contains(&wanted.as_str())
                && also.is_none_or(|word| words.contains(&word))
        });
        if !found {
            let who = if scheduled { "daily look" } else { "run by hand" };
            problems.push(format!("update.log: no {who} ended with {reason}"));
        }
    }
    if !std::fs::read_to_string(update.join("last-verified"))
        .unwrap_or_default()
        .starts_with("verified ")
    {
        problems.push("last-verified: the daily look's verified manifest is not kept".into());
    }
    problems
}

/// `release(folder, installer, min_updater, forge, published)`: a release in `folder` as Thoron's releases on
/// GitHub serve it, signed with the test key.
pub fn release(folder: &Path, installer: &[u8], min_updater: &str, forge: bool, published: Option<i64>) -> Result<()> {
    std::fs::create_dir_all(folder)?;
    std::fs::write(folder.join(self::installer()), installer)?;
    let private = sha256::digest(TEST_KEY_PHRASE);
    let public = mf::public_key_of(&private);
    let entry = json!({"url": format!("{URL}{}", self::installer()), "size": installer.len(),
                       "sha256": sha256::hex(&sha256::digest(installer))});
    let hosts = mf::Hosts::new(&["github.com"]).map_err(manifest_error)?;
    let now = py::time().floor() as i64;
    let new = mf::NewManifest {
        channel: "stable".into(),
        version: VERSION.into(),
        thoron_version: "0.1.2".into(),
        critical: false.into(),
        min_updater_version: min_updater.into(),
        packages: json!({"win-x64-avx2": {"installed": {"full": entry}}}),
        published: published.unwrap_or(now - 600),
        valid_days: mf::DEFAULT_VALID_DAYS,
        previous: None,
    };
    let data = mf::build(&new, &hosts).map_err(manifest_error)?;
    let mut signature = mf::sign(&data, &private, &public, &hosts, published.unwrap_or(now)).map_err(manifest_error)?;
    if forge {
        signature[0] ^= 1;
    }
    std::fs::write(folder.join("update.json"), &data)?;
    std::fs::write(folder.join("update.json.sig"), &signature)?;
    Ok(())
}

/// `run_setup(setup, folder, message, *extra, ends_with)`: ThoronSetup run on the release in `folder` (up to 300 s),
/// with the code thoron-installer-stand-in is to end with in its environment; its exit code and its message.
pub fn run_setup(
    setup: &Path,
    folder: &Path,
    message: &Path,
    extra: &[String],
    ends_with: Option<u8>,
) -> Result<(i64, String)> {
    let _ = std::fs::remove_file(message);
    let mut command = Command::new(setup);
    command
        .arg(format!("--from-folder={}", folder.display()))
        .arg(format!("--message-file={}", message.display()))
        .args(extra);
    match ends_with {
        Some(code) => command.env("THORON_STAND_IN_EXIT", code.to_string()),
        None => command.env_remove("THORON_STAND_IN_EXIT"),
    };
    let mut proc = Process::spawn(&mut command)?;
    let code = match proc.wait_timeout(300.0) {
        Ok(code) => code,
        Err(e) => {
            proc.kill();
            let _ = proc.wait();
            return Err(e);
        }
    };
    let said = if message.exists() {
        files::read_text(message)?
    } else {
        String::new()
    };
    Ok((code, said))
}

/// `judge(code, said, want, words)`.
pub fn judge(code: i64, said: &str, want: i64, words: &str) -> bool {
    code == want && said.contains(words)
}

/// `run(setup, stand_in, installs, work)`: every case; the problems found. `stand_in` ends with 1, `installs` with the
/// code a case gives it.
pub fn run(setup: &Path, stand_in: &Path, installs: &Path, work: &Path, out: &mut dyn Write) -> Result<Vec<String>> {
    if work.exists() {
        std::fs::remove_dir_all(work)?;
    }
    let program = std::fs::read(stand_in)?;
    let installing = std::fs::read(installs)?;
    let mut problems = Vec::new();
    for case in cases() {
        let folder = work.join(case.name.replace(' ', "-"));
        release(
            &folder,
            if case.how.ends_with.is_some() {
                &installing
            } else {
                &program
            },
            case.how.min_updater.unwrap_or("158.0.8127.3000"),
            case.how.forge,
            None,
        )?;
        // the release without its installer: a download Setup tries cannot succeed
        if case.how.no_installer {
            std::fs::remove_file(folder.join(installer()))?;
        }
        if case.how.change {
            let path = folder.join(installer());
            let mut data = std::fs::read(&path)?;
            if data.is_empty() {
                return Err(Error::Index("bytearray index out of range".into()));
            }
            let middle = data.len() / 2;
            data[middle] ^= 0xff;
            std::fs::write(&path, data)?;
        }
        let mut extra = case.extra.clone();
        if let Some(versions) = case.how.program {
            let program_folder = work.join(format!("{}-program", case.name.replace(' ', "-")));
            // a whole version folder, as the installer leaves it: Setup reads only those (ROADMAP P3.43)
            for version in versions {
                std::fs::create_dir_all(program_folder.join(version))?;
                std::fs::write(program_folder.join(version).join("chrome.dll"), b"x")?;
            }
            if let Some(mode) = case.how.mode {
                files::write_text(&program_folder.join("update-mode"), &format!("{mode}\n"))?;
            }
            // P3.29: the take-up record the daily looks share, in the update folder beside the program folders
            seed_take_up_share(&work.join("Update"), case.how.share.unwrap_or(0.0))?;
            if let Some(reason) = case.how.refused_before {
                // the record as Setup and the browser write it, with \n line ends (it is read strictly)
                std::fs::write(
                    work.join("Update").join("refused-release"),
                    format!("{VERSION}\n{reason}\n"),
                )?;
            }
            extra.push(format!("--program-folder={}", program_folder.display()));
        }
        let copy_serial = work.join("Update").join("update-serial");
        if case.how.seen_by_a_browser {
            let manifest = thoron_common::pyjson::loads_bytes(&std::fs::read(folder.join("update.json"))?)
                .map_err(|e| Error::Value(e.to_string()))?;
            let serial = manifest["serial"]
                .as_int()
                .ok_or_else(|| Error::Value("update.json has no serial".into()))?;
            std::fs::write(&copy_serial, format!("{}\n", serial + 1))?;
        }
        let (code, said) = run_setup(setup, &folder, &work.join("message.txt"), &extra, case.how.ends_with)?;
        if case.how.seen_by_a_browser {
            std::fs::remove_file(&copy_serial)?;
        }
        let ok = judge(code, &said, case.want, case.words);
        let shown: String = said.chars().take(110).collect();
        let _ = writeln!(
            out,
            "{}  {}: exit {code}: {shown}",
            if ok { "PASS" } else { "FAIL" },
            case.name
        );
        if !ok {
            problems.push(format!(
                "{}: exit {code}, not {}: {}",
                case.name,
                case.want,
                thoron_common::python::repr(&said)
            ));
        }
        if let Some(reason) = case.how.kept_after {
            let kept = std::fs::read_to_string(work.join("Update").join("refused-release")).unwrap_or_default();
            let right = kept == format!("{VERSION}\n{reason}\n");
            let _ = writeln!(
                out,
                "{}  {}: refused-release {}",
                if right { "PASS" } else { "FAIL" },
                case.name,
                thoron_common::python::repr(&kept)
            );
            if !right {
                problems.push(format!(
                    "{}: refused-release is {}, not the release and {reason}",
                    case.name,
                    thoron_common::python::repr(&kept)
                ));
            }
        }
    }
    // P3.32: the daily looks' lines, written into the update folder beside their program folders
    let log = std::fs::read_to_string(work.join("Update").join("update.log")).unwrap_or_default();
    for line in log.lines() {
        let _ = writeln!(out, "      {line}");
    }
    let mut found = log_problems(&work.join("Update"));
    // P3.47: the last run by hand installed, which ends the refusals the runs before it kept
    if work.join("Update").join("refused-release").exists() {
        found.push("refused-release is left after an install".to_string());
    }
    let _ = writeln!(
        out,
        "{}  update.log: {}",
        if found.is_empty() { "PASS" } else { "FAIL" },
        if found.is_empty() {
            "a line for each daily look, codes and numbers only".to_string()
        } else {
            found.join("; ")
        }
    );
    problems.extend(found);
    if problems.is_empty() {
        files::rmtree(work);
    }
    Ok(problems)
}

/// The marks of ThoronSetup's build for tests: its switches, and the published test key. The release's own
/// list, so the two checks never differ.
pub use thoron_release::release::SETUP_TEST_MARKS;

/// `setup_problems(path)` of `thoron-release`: why a ThoronSetup.exe may not ship: not a program, or the
/// build for tests (its switches or the test key in it).
pub fn setup_problems(path: &Path) -> Vec<String> {
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let Ok(data) = std::fs::read(path) else {
        return vec![format!("{name} cannot be read")];
    };
    let mut out = Vec::new();
    if !data.starts_with(b"MZ") {
        out.push(format!("{name} is not a Windows program"));
    }
    for mark in SETUP_TEST_MARKS {
        if data.windows(mark.len()).any(|w| w == mark) {
            out.push(format!(
                "{name} holds {}: it is the build for tests",
                thoron_common::python::repr(&String::from_utf8_lossy(mark))
            ));
        }
    }
    out
}

/// `main()` after the command line.
pub fn main(
    setup: &Path,
    stand_in: &Path,
    installs: &Path,
    work: &Path,
    shipped: Option<&Path>,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> u8 {
    if !installs.is_file() {
        let _ = writeln!(
            err,
            "{} is missing: cargo build -p thoron-qa-mail builds it beside thoron-qa-mail",
            installs.display()
        );
        return 1;
    }
    let mut problems = match run(setup, stand_in, installs, &work.join("thoron-setup"), out) {
        Ok(problems) => problems,
        Err(e) => return ended(err, &e),
    };
    if let Some(shipped) = shipped {
        let found = setup_problems(shipped);
        let said = if found.is_empty() {
            "no test switch, no test key".to_string()
        } else {
            found.join("; ")
        };
        let _ = writeln!(
            out,
            "{}  shipped: {said}",
            if found.is_empty() { "PASS" } else { "FAIL" }
        );
        problems.extend(found);
    }
    if problems.is_empty() {
        let _ = writeln!(out, "THORON SETUP CHECK: PASSED");
        0
    } else {
        let _ = writeln!(out, "THORON SETUP CHECK: FAILED ({} problem(s))", problems.len());
        1
    }
}
