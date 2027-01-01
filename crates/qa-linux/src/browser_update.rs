// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! `thoron-qa-linux linux-browser-update-check`: a Linux copy that updates itself, updated by its own updater (ROADMAP
//! P3.23), run on Windows. Its whole description, its help, is [`DOC`]. Inside the test machine, `serve` is the
//! stand-in for github.com (TLS through the machine's OpenSSL) and `drive` the browser's About page through DevTools
//! (the Python check wrote them there as two Python scripts); the profile is checked with `thoron-profile-check`.

use std::fs;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

use thoron_common::pyargs::{Kind, Opt};
use thoron_common::pyjson::{json, Text, Value};
use thoron_common::{tar, xz};
use thoron_qa::about_updater_check::READ_STATUS;
use thoron_qa::about_updater_states_check::{
    asks_relaunch, bump, downloads_note, js_press_check_again, js_press_relaunch, relaunch, signed_packages,
    take_up_record, test_key, updating, waits_its_turn, GH_REPO,
};
use thoron_qa::cdp::WebSocket;
use thoron_qa::error::{Error, Result};
use thoron_qa::files;
use thoron_qa::http;
use thoron_qa::linux_package_check::{read, wsl_path};
use thoron_qa::py;
use thoron_qa::wsl_test_vm as vm;
use thoron_release::portable_linux as pl;
use thoron_release::release::follow_up::is_sha256;
use thoron_update_manifest as mf;

use crate::cert;
use crate::cli;
use crate::dark_mode::named;
use crate::machine::{self, head, list_repr, repr, tail, Read as ReadFn};
use crate::settings_import;

pub use crate::texts::{
    BROWSER_UPDATE_BADGE_SCRIPT as BADGE_SCRIPT, BROWSER_UPDATE_CRASHED_SCRIPT as CRASHED_SCRIPT,
    BROWSER_UPDATE_DOC as DOC, BROWSER_UPDATE_GO_BACK_SCRIPT as GO_BACK_SCRIPT,
    BROWSER_UPDATE_QUESTION_SCRIPT as QUESTION_SCRIPT, BROWSER_UPDATE_SCRIPT as SCRIPT,
    BROWSER_UPDATE_TWO_SCRIPT as TWO_SCRIPT,
};

pub const PORT: u16 = 4443;
pub const DEVTOOLS: u16 = 9335;
/// `--two-at-once` (ROADMAP P3.36): the DevTools port of the copy's second browser.
pub const SECOND_DEVTOOLS: u16 = 9336;
/// `--badge` (ROADMAP P3.33): the port of UI DevTools, the browser's own toolbar and menus.
pub const UI_DEVTOOLS: u16 = 9337;
pub const NEWER_THORON: &str = "0.1.2";
/// The Thoron version of the release after `NEWER_THORON` in `--crashed-starts`.
pub const AFTER_THORON: &str = "0.1.3";
pub const MACHINE: &str = "thoron-test-2604";

/// The programs of the Linux build that go into the machine.
pub const PROGRAMS: [&str; 2] = ["thoron-qa-linux", "thoron-profile-check"];

fn value_error(text: impl Into<String>) -> Error {
    Error::Value(text.into())
}

/// `data` with every `old` in it as `new`, a version text of the same length: the program then tells that version.
pub fn relabelled(data: &[u8], old: &str, new: &str) -> Result<Vec<u8>> {
    if old.is_empty() || old.len() != new.len() {
        return Err(value_error(format!("{old:?} and {new:?} are not of one length")));
    }
    let mut out = data.to_vec();
    let mut found = false;
    for (at, text) in data.windows(old.len()).enumerate() {
        if text == old.as_bytes() {
            out[at..at + new.len()].copy_from_slice(new.as_bytes());
            found = true;
        }
    }
    if !found {
        return Err(value_error(format!("the program does not name the version {old}")));
    }
    Ok(out)
}

/// The file of a package that names its version.
const CURRENT: &str = "ThoronPortable/Application/current";

/// The portable package with its version folder named `newer` (`thoron-qa-mail about-updater-states-check` does the
/// same for the Windows .zip); when `relabel`, the program `<newer>/thoron` tells the version `newer` too.
pub fn renamed_archive(source: &Path, version: &str, newer: &str, target: &Path, relabel: bool) -> Result<PathBuf> {
    let raw = pl::read_tar_xz(source).map_err(|e| value_error(e.0))?;
    let members = pl::tar_members(&raw).map_err(|e| value_error(e.0))?;
    let (old, new) = (
        format!("ThoronPortable/Application/{version}"),
        format!("ThoronPortable/Application/{newer}"),
    );
    let under = |name: &str| name == old || name.starts_with(&format!("{old}/"));
    let program = format!("{new}/thoron");
    let mut packed = xz::Writer::create(target, 1)?;
    {
        let mut out = tar::Writer::new(&mut packed, tar::Format::Pax);
        for (mut member, data) in members {
            if under(&member.name) {
                member.name = format!("{new}{}", &member.name[old.len()..]);
            }
            if member.kind == tar::HARD_LINK && under(&member.linkname) {
                member.linkname = format!("{new}{}", &member.linkname[old.len()..]);
            }
            // the names written are the new ones (the pax records read would keep the old: Python's tarfile
            // wrote those, the Rust check never did)
            member.pax.clear();
            if member.is_file() {
                if member.name == CURRENT {
                    // the package's own version, which its launcher starts
                    let text = String::from_utf8_lossy(data).replace(version, newer);
                    out.add_data(&member, text.as_bytes())?;
                } else if relabel && member.name == program {
                    out.add_data(&member, &relabelled(data, version, newer)?)?;
                } else {
                    out.add_data(&member, data)?;
                }
            } else {
                out.add(&member)?;
            }
        }
        out.finish()?;
    }
    packed.finish()?;
    Ok(target.to_path_buf())
}

/// The file of a package that names its variant, the one its copies ask the manifest for: where the release tool
/// writes it.
fn variant_file() -> String {
    format!("{}/{}", pl::FOLDER, pl::VARIANT_FILE)
}

/// The members of a package, each with its data.
type Members<'a> = [(tar::Header, &'a [u8])];

/// The member called `name` as unpacking leaves it: the last of that name.
fn member_of<'a, 'b>(members: &'a Members<'b>, name: &str) -> Option<&'a (tar::Header, &'b [u8])> {
    members.iter().rev().find(|m| m.0.name == name)
}

fn version_of(members: &Members) -> Result<String> {
    let (member, data) =
        member_of(members, CURRENT).ok_or_else(|| Error::Key(format!("\"filename '{CURRENT}' not found\"")))?;
    if !member.is_file() {
        return Err(value_error("the package has no Application/current"));
    }
    let text = String::from_utf8(data.to_vec()).map_err(|e| value_error(e.to_string()))?;
    Ok(py::strip(&text).to_string())
}

/// The version folder the package holds (the one `current` names).
pub fn archive_version(archive: &Path) -> Result<String> {
    let raw = pl::read_tar_xz(archive).map_err(|e| value_error(e.0))?;
    version_of(&pl::tar_members(&raw).map_err(|e| value_error(e.0))?)
}

/// The name of a file without its folder: what is said of a file the command line names.
fn file_name(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// What a portable package says of itself.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Package {
    /// The version folder `current` names.
    pub version: String,
    /// The variant its copies ask the manifest for (`ThoronPortable/variant`).
    pub variant: String,
    /// The SHA-256 of its browser, `Application/<version>/thoron`; None when it holds no such file.
    pub program_sha256: Option<String>,
    /// The SHA-256 of its updater, `Application/<version>/thoron_update`: the one program of the package that the
    /// `.deb` does not bring. None when it holds no such file.
    pub updater_sha256: Option<String>,
}

/// [`Package`] of a portable .tar.xz. One without the file `variant`, or of a variant no Linux package is made
/// for, is refused: the manifest of a check must name the variant the copy asks for, and a guess would offer an
/// SSE4 copy nothing (or, worse, pass a check that proved nothing of it).
pub fn package_of(archive: &Path) -> Result<Package> {
    let raw = pl::read_tar_xz(archive).map_err(|e| value_error(e.0))?;
    let members = pl::tar_members(&raw).map_err(|e| value_error(e.0))?;
    let version = version_of(&members)?;
    let (name, variant_file) = (file_name(archive), variant_file());
    let variant = match member_of(&members, &variant_file) {
        Some((member, data)) if member.is_file() => py::strip(&String::from_utf8_lossy(data)).to_string(),
        _ => {
            return Err(value_error(format!(
                "{name} has no {variant_file}, so the variant its copies ask the manifest for is not known"
            )))
        }
    };
    if !pl::VARIANT_NAMES.contains(&variant.as_str()) {
        return Err(value_error(format!(
            "{name}: {variant_file} says {variant:?}, which is none of the variants a Linux package is made for ({})",
            pl::VARIANT_NAMES.join(", ")
        )));
    }
    let sha256_of = |program: &str| {
        member_of(
            &members,
            &format!("{}/{}/{version}/{program}", pl::FOLDER, pl::BROWSER_DIR),
        )
        .filter(|(member, _)| member.is_file())
        .map(|(_, data)| thoron_qa::binary::bytes_sha256(data))
    };
    let (program_sha256, updater_sha256) = (sha256_of(pl::PROGRAM), sha256_of(pl::UPDATER));
    Ok(Package {
        version,
        variant,
        program_sha256,
        updater_sha256,
    })
}

/// An update whose program is held to the package's and whose evidence can be written: from the last release's
/// package to this build's (`--previous`, [`update_of`]), or this build's own (`--evidence` without it,
/// [`own_update`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Update {
    /// The version of the copy in the machine: that of `--previous`, or of `--archive` in a build's own update.
    pub older: String,
    /// The version of `--archive`, the build whose program the copy is offered. A build's own update offers it
    /// under the version after this one ([`prepare`]), which is a name and no build: the evidence does not say it.
    pub newer: String,
    pub variant: String,
    /// The SHA-256 of `Application/<newer>/thoron` of `--archive`: the program an updated copy runs.
    pub program_sha256: String,
    /// The SHA-256 of `Application/<newer>/thoron_update` of `--archive`: the updater of the package the copy is
    /// offered. A release's own updater installs it, an older copy hands the apply to it (docs/update/MANIFEST.md,
    /// P4.6), so it runs in every update and the evidence names it beside the program.
    pub updater_sha256: String,
    /// The SHA-256 of the program of the copy in the machine: `Application/<older>/thoron` of `--previous`, or the
    /// archive's own.
    pub previous_sha256: String,
    /// The name a release gives the package the copy is made of, by its version and variant: what a person named
    /// the file is theirs and stays out of the evidence.
    pub previous_name: String,
}

/// The four numbers of a package's version, to compare. Plain digits only: the version goes into the evidence.
fn version_key(version: &str) -> Result<[u32; 4]> {
    if !version.bytes().all(|b| b.is_ascii_digit() || b == b'.') {
        return Err(value_error(format!("not a four-part version: {}", repr(version))));
    }
    thoron_release::version::key(version).map_err(|e| value_error(e.0))
}

/// The SHA-256 of the browser the package `file` holds, or that it holds none.
fn program_sha256(file: &Path, package: &Package) -> Result<String> {
    package.program_sha256.clone().ok_or_else(|| {
        value_error(format!(
            "{} has no Application/{}/thoron",
            file_name(file),
            package.version
        ))
    })
}

/// The SHA-256 of the updater the package `file` holds, or that it holds none: `thoron-release portable-linux build`
/// puts one in only with `--updater`. The package `release prepare` makes always has one, and the evidence of a run
/// on a package without one could not be held against it.
fn updater_sha256(file: &Path, package: &Package) -> Result<String> {
    package.updater_sha256.clone().ok_or_else(|| {
        value_error(format!(
            "{} has no Application/{}/{}: make the package with thoron-release portable-linux build --updater <the \
             build's {}>",
            file_name(file),
            package.version,
            pl::UPDATER,
            pl::UPDATER
        ))
    })
}

/// [`Update`] of the two packages of `--previous` and `--archive`, or why the one is no update of the other: two
/// variants (a copy takes the package of its own), or a version that is not higher (a copy is not offered it, and
/// the check would wait for an update that never comes).
pub fn update_of(previous: &Path, archive: &Path) -> Result<Update> {
    let (last, this) = (package_of(previous)?, package_of(archive)?);
    if last.variant != this.variant {
        return Err(value_error(format!(
            "--previous is a {} package and --archive a {} one: a copy takes the package of its own variant",
            last.variant, this.variant
        )));
    }
    let (from, to) = (version_key(&last.version)?, version_key(&this.version)?);
    if to == from {
        return Err(value_error(format!(
            "--previous and --archive are both of {}: --previous is the last release's package, --archive this \
             build's",
            last.version
        )));
    }
    if to < from {
        return Err(value_error(format!(
            "--archive is of {}, which is lower than {} of --previous: a copy of the last release is not offered it",
            this.version, last.version
        )));
    }
    Ok(Update {
        program_sha256: program_sha256(archive, &this)?,
        updater_sha256: updater_sha256(archive, &this)?,
        previous_sha256: program_sha256(previous, &last)?,
        previous_name: pl::tar_name(&last.version, &last.variant),
        older: last.version,
        newer: this.version,
        variant: this.variant,
    })
}

/// With `--previous`, `--deb` is the last release's too: the machine then has what that release's packages
/// brought, so a library the new build newly needs shows as a browser that does not start after the update (unless
/// apt brought it with them). Its version is held against the package's, as `linux-apparmor-vm-check` holds its
/// `.deb`.
pub fn held_deb(deb: &Path, older: &str) -> Result<()> {
    let version = crate::apparmor::deb_version(deb)?;
    if version != older {
        return Err(value_error(format!(
            "--deb is of {version}, not of {older} as --previous is: with --previous it is the last release's \
             .deb, so that the machine has what that release needed and no more"
        )));
    }
    Ok(())
}

/// [`Update`] of a build's own update, which `--evidence` without `--previous` writes down: the copy in the machine
/// is `--archive` itself, and the offer is the same package under the version after it, its program as it is
/// ([`prepare`]). Both versions are then the archive's, and the program and the package before are its own. An
/// update from a release before never is so ([`update_of`] refuses two packages of one version), so the evidence of
/// the one cannot be taken for the other's.
pub fn own_update(archive: &Path) -> Result<Update> {
    let this = package_of(archive)?;
    version_key(&this.version)?;
    let program = program_sha256(archive, &this)?;
    Ok(Update {
        previous_name: pl::tar_name(&this.version, &this.variant),
        updater_sha256: updater_sha256(archive, &this)?,
        program_sha256: program.clone(),
        previous_sha256: program,
        older: this.version.clone(),
        newer: this.version,
        variant: this.variant,
    })
}

/// With `--evidence` and no `--previous`, `--deb` is the build's own: the machine then has what this build's
/// packages bring and no more, as the machine of a copy of this release has.
pub fn own_deb(deb: &Path, version: &str) -> Result<()> {
    let found = crate::apparmor::deb_version(deb)?;
    if found != version {
        return Err(value_error(format!(
            "--deb is of {found}, not of {version} as --archive is: the evidence of a build's own update is taken \
             with that build's .deb, so that the machine has what the build needs and no more"
        )));
    }
    Ok(())
}

/// The machine's folder: the older package, the stand-in's files (the next version's package, the signed
/// manifest, the certificate), the scripts. Returns (older, newer, SPKI).
pub fn prepare(archive: &Path, folder: &Path, key: &[u8; 32]) -> Result<(String, String, String)> {
    prepare_with(archive, folder, key, SCRIPT)
}

/// `version` one Chromium major version higher.
fn next_major(version: &str) -> Result<String> {
    version
        .split_once('.')
        .and_then(|(major, rest)| Some(format!("{}.{rest}", major.parse::<u32>().ok()? + 1)))
        .ok_or_else(|| value_error(format!("{version:?} is not a version")))
}

/// What the package of a release after the copy's own is made of.
#[derive(Clone, Copy)]
enum Made {
    /// The archive with its version folder renamed to the release's version; with `relabel` its program tells
    /// that version too, not only its folder's name.
    Renamed { relabel: bool },
    /// The archive as it is, which is of the release's version (`--previous`): nothing in it is changed.
    Itself,
}

/// A release after the copy's own.
struct Next<'a> {
    /// The folder of the machine's folder it goes to.
    into: &'a str,
    version: &'a str,
    thoron: &'a str,
    /// The variant its package is of: the one the manifest names it under.
    variant: &'a str,
    made: Made,
}

/// `next` made of the archive: its package under the name a release gives it, from that the `.zip` the updater
/// takes, and its manifest (applied by `older` and later) signed by `key`.
fn release(archive: &Path, folder: &Path, older: &str, next: &Next, key: &[u8; 32]) -> Result<()> {
    let Next {
        version,
        thoron,
        variant,
        ..
    } = *next;
    let made = folder.join("next");
    let into = &folder.join(next.into);
    fs::create_dir_all(&made)?;
    fs::create_dir_all(into)?;
    // the name tells `update_zip` the version and the variant
    let named = made.join(pl::tar_name(version, variant));
    match next.made {
        Made::Renamed { relabel } => {
            renamed_archive(archive, older, version, &named, relabel)?;
        }
        Made::Itself => {
            fs::copy(archive, &named)?;
        }
    }
    let package = pl::update_zip(&named, into).map_err(|e| value_error(e.0))?;
    fs::remove_file(&named)?;
    let name = file_name(&package);
    let url = format!("https://github.com/{GH_REPO}/releases/download/v{thoron}/{name}");
    let full = mf::file_entry(&package, &url)?;
    let entry = thoron_common::pyjson::Value::map([(
        variant,
        thoron_common::pyjson::Value::map([("portable", thoron_common::pyjson::Value::map([("full", full)]))]),
    )]);
    let (raw, sig) = signed_packages(version, entry, Some(older), key, thoron)?;
    fs::write(into.join("update.json"), raw)?;
    fs::write(into.join("update.json.sig"), sig)?;
    Ok(())
}

/// [`prepare`] with the machine's script `script` (that of `--badge`, `--two-at-once`, `--crashed-starts`,
/// `--profile-question` or `--go-back`).
pub fn prepare_with(archive: &Path, folder: &Path, key: &[u8; 32], script: &str) -> Result<(String, String, String)> {
    let Package {
        version: older,
        variant,
        ..
    } = package_of(archive)?;
    let newer = if script == QUESTION_SCRIPT || script == GO_BACK_SCRIPT {
        next_major(&older)?
    } else {
        bump(&older, 1)?
    };
    started(folder, archive)?;
    if script == GO_BACK_SCRIPT {
        // two later releases, whose version folders the script puts in place itself
        let minor = bump(&older, 1)?;
        renamed_archive(archive, &older, &minor, &folder.join("minor.tar.xz"), true)?;
        renamed_archive(archive, &older, &newer, &folder.join("major.tar.xz"), true)?;
    } else {
        // the next version as a release has it: its .tar.xz, and from that the .zip the updater takes (P3.23)
        let mut next = Next {
            into: "www",
            version: &newer,
            thoron: NEWER_THORON,
            variant: &variant,
            made: Made::Renamed {
                relabel: script == CRASHED_SCRIPT || script == QUESTION_SCRIPT,
            },
        };
        release(archive, folder, &older, &next, key)?;
        if script == CRASHED_SCRIPT {
            let after = bump(&newer, 1)?;
            next = Next {
                into: "www-after",
                version: &after,
                thoron: AFTER_THORON,
                ..next
            };
            release(archive, folder, &older, &next, key)?;
        }
    }
    if script == QUESTION_SCRIPT || script == GO_BACK_SCRIPT {
        // the profile's bookmarks of before the update, and those the newer version leaves
        let bookmarks = settings_import::bookmarks_text(settings_import::chromium_now());
        for which in ["before", "after"] {
            let url = format!("https://example.com/{which}");
            fs::write(
                folder.join(format!("bookmarks-{which}")),
                bookmarks.replace(settings_import::BOOKMARK, &url),
            )?;
        }
    }
    Ok((older, newer, finished(folder, script)?))
}

/// The machine's folder begun anew: the stand-in's two folders, and `copy`, the package the machine unpacks.
fn started(folder: &Path, copy: &Path) -> Result<()> {
    if folder.exists() {
        fs::remove_dir_all(folder)?;
    }
    for name in ["www", "tls"] {
        fs::create_dir_all(folder.join(name))?;
    }
    files::copy2(copy, &folder.join("older.tar.xz"))?;
    Ok(())
}

/// What every run's folder ends with: the certificate, the page's reader, the take-up records and `script`.
/// Returns the SPKI.
fn finished(folder: &Path, script: &str) -> Result<String> {
    let (_, _, spki) = cert::certificate(&folder.join("tls"))?;
    files::write_text_newline(&folder.join("read_status.js"), READ_STATUS, "\n")?;
    // the copy's take-up records (ROADMAP P3.29), which the script puts in its update folder: its whole turn, then
    // its turn come
    fs::write(folder.join("take-up-wait"), take_up_record(1.0))?;
    fs::write(folder.join("take-up-now"), take_up_record(0.0))?;
    let script = script
        .replace("@DEVTOOLS@", &DEVTOOLS.to_string())
        .replace("@SECOND_DEVTOOLS@", &SECOND_DEVTOOLS.to_string())
        .replace("@UI_DEVTOOLS@", &UI_DEVTOOLS.to_string())
        .replace("@PORT@", &PORT.to_string());
    fs::write(folder.join("check.sh"), vm::waiting_for_dpkg_lock(&script))?;
    Ok(spki)
}

/// The manifests the key signed for a run and their signatures, removed from the machine's folder once the run is
/// over, however it ended. With `--manifest-key` the key is the release key, and a build's own update has it sign
/// that the version after this build's is this build's own package: a copy of the release would take that from the
/// channel's address for as long as the manifest is good, so nothing of it is kept on this PC (THREAT_MODEL U7).
/// Returns a line for each file that is still there. Every file is tried: a manifest whose own file is held is of
/// no use once its signature is gone.
pub fn forget_signed(folder: &Path) -> Vec<String> {
    let mut left = Vec::new();
    for www in ["www", "www-after"] {
        for name in ["update.json", "update.json.sig"] {
            match fs::remove_file(folder.join(www).join(name)) {
                Err(e) if e.kind() != io::ErrorKind::NotFound => left.push(format!(
                    "{www}/{name}, which the key signed for this run, could not be removed from the run's folder \
                     ({e}): delete it by hand"
                )),
                _ => {}
            }
        }
    }
    left
}

/// [`prepare`] for an update from the last release (`--previous`): the copy the machine unpacks is `previous`, and
/// the stand-in offers it the update `.zip` a release makes of `archive`, which is not renamed and whose version
/// is its own. `update` is what [`update_of`] said of the two. Returns the SPKI.
pub fn prepare_from(update: &Update, previous: &Path, archive: &Path, folder: &Path, key: &[u8; 32]) -> Result<String> {
    started(folder, previous)?;
    let next = Next {
        into: "www",
        version: &update.newer,
        thoron: NEWER_THORON,
        variant: &update.variant,
        made: Made::Itself,
    };
    release(archive, folder, &update.older, &next, key)?;
    finished(folder, SCRIPT)
}

/// What the results say is wrong.
pub fn problems(read: ReadFn, older: &str, newer: &str, per_user: bool, scheduled: bool) -> Result<Vec<String>> {
    let mut out = Vec::new();
    if per_user && read("per-user_exit") != "0" {
        out.push(format!(
            "the per-user install failed: {}",
            tail(&read("per-user-install.txt"), 200)
        ));
    }
    if read("deps_exit") != "0" {
        out.push(format!(
            "what the browser depends on did not install: {}",
            tail(&read("apt-deps.txt"), 200)
        ));
    }
    if read("unpack_exit") != "0" {
        out.push("the package did not unpack".into());
    }
    if read("current-before.txt") != older {
        out.push(format!(
            "before: current names {}, not {older}",
            repr(&read("current-before.txt"))
        ));
    }
    if read("first-started") != "yes" || read("first-closed") != "yes" {
        out.push("first start: Thoron did not start and close".into());
    }
    if read("snapshot-before_exit") != "0" {
        out.push(format!(
            "first start: the profile snapshot failed: {}",
            tail(&read("snapshot-before.txt"), 200)
        ));
    }
    let drive = drive_results(&read("drive-update.json"));
    // `texts = drive.get("texts", [])`, read below as Python reads it (`{texts}` is its str())
    let texts = py::get_of(&drive, "texts")?.cloned().unwrap_or_else(|| json!([]));
    let shown = py::str(&texts);
    // P3.29: the copy waited its turn (a share of 1) before it installed, and update.log has that look
    if !read("update.log").contains("reason=take_up") {
        out.push("update: update.log has no look that waited its turn (reason=take_up)".into());
    }
    if scheduled {
        if ["", "124"].contains(&read("scheduled-wait_exit").as_str()) {
            out.push("update: the scheduled run while the copy waited its turn did not end by itself".into());
        }
        if py::split(&read("folders-while-waiting.txt")).contains(&newer) {
            out.push("update: the scheduled run installed while the copy waited its turn".into());
        }
    } else {
        match drive.get("take_up") {
            Some(Value::Map(turn)) => {
                if turn.get("served").is_some_and(py::truthy) {
                    out.push(format!(
                        "update: the package was asked for while the copy waited its turn ({})",
                        py::str_of(turn.get("served"))
                    ));
                }
                if matches!(turn.get("folders"), Some(Value::List(names)) if names.iter().any(|n| py::str(n) == newer))
                {
                    out.push("update: the copy installed while it waited its turn".into());
                }
                if !turn.get("pressed").is_some_and(|p| py::eq(p, &json!("pressed"))) {
                    out.push(format!(
                        "update: Check again could not be pressed ({})",
                        py::str_of(turn.get("pressed"))
                    ));
                }
            }
            _ => out.push(format!("update: the line never said the copy waits its turn ({shown})")),
        }
    }
    if scheduled {
        if !read("scheduled-command.txt").contains("--thoron-scheduled-update") {
            out.push(format!(
                "update: the timer's unit runs no scheduled look: {}",
                repr(&read("scheduled-command.txt"))
            ));
        }
        if ["", "124"].contains(&read("scheduled_exit").as_str()) {
            out.push("update: the scheduled run did not end by itself".into());
        }
    } else {
        // `any(st.UPDATING.search(t) for t in texts)`: it stops at the first that matches
        let mut showed = false;
        for t in py::iter_of(&texts)? {
            if updating().is_match(&py::text_for_re(&t)?) {
                showed = true;
                break;
            }
        }
        if !showed {
            out.push(format!(
                "update: the line never showed the download's percentage ({shown})"
            ));
        }
        // `not texts or not st.RELAUNCH.search(texts[-1])`
        if !py::truthy(&texts) || !relaunch().is_match(&py::text_for_re(&py::subscript(&texts, &json!(-1))?)?) {
            out.push(format!(
                "update: the line never asked for a relaunch ({shown}; {})",
                py::str_of(py::get_of(&drive, "errors")?)
            ));
        }
        // `any("Chromium" in t for t in texts)`
        let mut named = false;
        for t in py::iter_of(&texts)? {
            if py::in_of("Chromium", &t)? {
                named = true;
                break;
            }
        }
        if named {
            out.push("update: a line names Chromium".into());
        }
    }
    let folders = read("folders-after-update.txt");
    let folders: Vec<&str> = py::split(&folders);
    if !folders.contains(&newer) {
        out.push(format!(
            "update: no {newer} folder after the update ({})",
            list_repr(&folders)
        ));
    }
    if read("second-closed") != "yes" || read("third-started") != "yes" {
        out.push("relaunch: Thoron did not close and start again".into());
    }
    if read("current-after.txt") != newer {
        out.push(format!(
            "relaunch: current names {}, not {newer}",
            repr(&read("current-after.txt"))
        ));
    }
    if !read("running-exe.txt").contains(&format!("/Application/{newer}/")) {
        out.push(format!(
            "relaunch: the browser ran from {}, not the {newer} folder",
            repr(&read("running-exe.txt"))
        ));
    }
    if read("compare_exit") != "0" {
        out.push(format!(
            "profile: thoron-profile-check found a difference: {}",
            tail(&read("compare.txt"), 300)
        ));
    }
    if !read("root-asked.txt").is_empty() {
        out.push(format!(
            "a process asked for root: {}",
            head(&read("root-asked.txt"), 200)
        ));
    }
    Ok(out)
}

/// `json.loads(text or "{}")`, {} when it is not JSON.
pub fn drive_results(text: &str) -> Value {
    py::loads(if text.is_empty() { "{}" } else { text }).unwrap_or_else(|_| json!({}))
}

/// What is wrong with the program that ran after the relaunch: `ran` is its SHA-256 as the machine brought it
/// back (of `/proc/<pid>/exe`, so of the file the process runs and not of a name), `package` that of
/// `Application/<newer>/thoron` in `--archive`. A folder of the right name proves a name; this proves the update
/// left the build that was checked.
pub fn ran_problems(ran: &str, package: &str, newer: &str) -> Vec<String> {
    if !is_sha256(ran) {
        return vec!["relaunch: the SHA-256 of the program that ran could not be read".into()];
    }
    if ran != package {
        return vec![format!(
            "relaunch: the program that ran is not Application/{newer}/thoron of --archive: its SHA-256 is {ran}, the \
             package's {package}"
        )];
    }
    Vec::new()
}

/// The results a problem quotes and nothing is judged by, but for whether there is any text: what programs of the
/// machine printed.
const QUOTED: [&str; 5] = [
    "per-user-install.txt",
    "apt-deps.txt",
    "snapshot-before.txt",
    "compare.txt",
    "root-asked.txt",
];

/// What the results of a run whose program is held say is wrong, and the SHA-256 of the program that ran after the
/// relaunch as the machine brought it back: [`problems`], then [`ran_problems`]. `offered` is the version the copy
/// was offered the archive under: the archive's own from the last release, the one after it in a build's own
/// update. `hide` are the folders of this PC ([`private_of`]), hidden in every text the machine wrote before
/// [`problems`] cuts any of it into a problem: hidden afterwards, a folder's name the cut went through would leave
/// its rest in the evidence. `names` (the computer's and the user's) are hidden the same way in the texts a problem
/// only quotes ([`QUOTED`]): a name could be a word the other results are judged by.
pub fn problems_from(
    read: ReadFn,
    update: &Update,
    offered: &str,
    per_user: bool,
    scheduled: bool,
    hide: &[String],
    names: &[String],
) -> Result<(Vec<String>, String)> {
    let told = |name: &str| {
        let quoted = if QUOTED.contains(&name) { names } else { &[] };
        hide.iter()
            .chain(quoted)
            .fold(read(name), |text, word| hidden(&text, word))
    };
    let mut found = problems(&told, &update.older, offered, per_user, scheduled)?;
    let ran = read("running-sha256.txt");
    found.extend(ran_problems(&ran, &update.program_sha256, &update.newer));
    Ok((found, ran))
}

/// A run whose program is held to the archive's, as it is given one: an update from the last release
/// (`--previous`), or the build's own for its evidence.
pub struct Held<'a> {
    /// The last release's package, which the copy is then made of; None in a build's own update, whose copy is the
    /// archive itself.
    pub previous: Option<&'a Path>,
    /// What [`update_of`] said of that package and the archive, or [`own_update`] of the archive.
    pub update: &'a Update,
    /// The folders of this PC to hide in what the machine wrote ([`problems_from`]); none without `--evidence`.
    pub hide: &'a [String],
    /// The computer's and the user's names, hidden in what a problem quotes; none without `--evidence`.
    pub names: &'a [String],
}

/// One machine: put back to its clean state, the copy updated through the stand-in; (what failed, older, newer,
/// the lines the About page showed, the SHA-256 of the program that ran after the relaunch as the machine brought
/// it back, "" without `held`). With `held` the program that ran is held to the archive's; with its `previous` the
/// copy is the last release's and the offer the archive itself.
#[allow(clippy::too_many_arguments)]
pub fn run_machine(
    name: &str,
    root: &Path,
    work: &Path,
    archive: &Path,
    deb: &Path,
    key: &[u8; 32],
    per_user: bool,
    scheduled: bool,
    linux_tools: &Path,
    held: Option<&Held>,
) -> Result<(Vec<String>, String, String, String, String)> {
    vm::restore(root, name)?;
    let folder = work.join(name);
    let from_last = held.and_then(|held| Some((held.update, held.previous?)));
    let (older, newer, spki) = match from_last {
        Some((update, previous)) => (
            update.older.clone(),
            update.newer.clone(),
            prepare_from(update, previous, archive, &folder, key)?,
        ),
        None => prepare(archive, &folder, key)?,
    };
    let tools = folder.join("tools");
    machine::linux_tools(linux_tools, &tools, &PROGRAMS)?;
    let args = vec![
        "bash".to_string(),
        wsl_path(&folder.join("check.sh"))?,
        wsl_path(&folder)?,
        wsl_path(&tools)?,
        spki,
        wsl_path(deb)?,
        if per_user { "per-user" } else { "portable" }.into(),
        if scheduled { "scheduled" } else { "about" }.into(),
    ];
    let done = machine::as_root(name, &args, 3600.0)?;
    machine::keep(&folder.join("run-output.txt"), &done)?;
    let out = folder.join("out");
    let results = |n: &str| read(&out, n);
    let (found, ran) = match held {
        Some(held) => problems_from(
            &results,
            held.update,
            &newer,
            per_user,
            scheduled,
            held.hide,
            held.names,
        )?,
        None => (problems(&results, &older, &newer, per_user, scheduled)?, String::new()),
    };
    // `" | ".join(json.loads(...).get("texts", []))`: texts only, as Python's join takes them
    let drive = drive_results(&read(&out, "drive-update.json"));
    let texts = py::get_of(&drive, "texts")?.cloned().unwrap_or_else(|| json!([]));
    let mut joined = Vec::new();
    for (i, t) in py::iter_of(&texts)?.iter().enumerate() {
        match t {
            Value::Str(text) => joined.push(text.to_string_lossy()),
            other => {
                return Err(Error::Type(format!(
                    "sequence item {i}: expected str instance, {} found",
                    other.type_name()
                )))
            }
        }
    }
    Ok((found, older, newer, joined.join(" | "), ran))
}

/// What a run of `--badge`, `--two-at-once`, `--crashed-starts`, `--profile-question` or `--go-back` proves.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Case {
    /// The `.deb` copy's badge on the app menu, nothing installed (ROADMAP P3.33).
    Badge,
    /// Two browsers of one portable copy update it at once (ROADMAP P3.36).
    TwoAtOnce,
    /// A new version that crashes at its first three starts goes back by itself (ROADMAP P3.30).
    CrashedStarts,
    /// A crashed new major version asks what happens to the profile before it goes back (ROADMAP P3.52).
    ProfileQuestion,
    /// The About page's way back on portable and per-user copies (ROADMAP P3.27).
    GoBack,
}

/// One machine for `case`, put back to its clean state first; (what failed, older, newer, what the run showed).
#[allow(clippy::too_many_arguments)]
pub fn run_case(
    name: &str,
    root: &Path,
    work: &Path,
    archive: &Path,
    deb: &Path,
    key: &[u8; 32],
    case: Case,
    linux_tools: &Path,
) -> Result<(Vec<String>, String, String, String)> {
    use crate::update_cases as uc;
    vm::restore(root, name)?;
    let folder = work.join(name);
    let script = match case {
        Case::Badge => BADGE_SCRIPT,
        Case::TwoAtOnce => TWO_SCRIPT,
        Case::CrashedStarts => CRASHED_SCRIPT,
        Case::ProfileQuestion => QUESTION_SCRIPT,
        Case::GoBack => GO_BACK_SCRIPT,
    };
    let (older, newer, spki) = prepare_with(archive, &folder, key, script)?;
    let tools = folder.join("tools");
    machine::linux_tools(linux_tools, &tools, &PROGRAMS)?;
    let args = vec![
        "bash".to_string(),
        wsl_path(&folder.join("check.sh"))?,
        wsl_path(&folder)?,
        wsl_path(&tools)?,
        spki,
        wsl_path(deb)?,
    ];
    let done = machine::as_root(name, &args, 3600.0)?;
    machine::keep(&folder.join("run-output.txt"), &done)?;
    let out = folder.join("out");
    let got = |n: &str| read(&out, n);
    Ok(match case {
        Case::Badge => (uc::badge_problems(&got), older, newer, uc::badge_said(&got)),
        Case::TwoAtOnce => {
            let found = uc::two_problems(&got, &older, &newer);
            let note = downloads_note(&older).map(|note| format!("; NOTE {note}"));
            (found, older, newer, uc::two_said(&got) + &note.unwrap_or_default())
        }
        Case::CrashedStarts => {
            let after = bump(&newer, 1)?;
            let found = uc::crashed_problems(&got, &older, &newer, &after);
            (found, older, after, uc::crashed_said(&got))
        }
        Case::ProfileQuestion => {
            let found = uc::question_problems(&got, &older, &newer);
            (found, older, newer, uc::question_said(&got))
        }
        Case::GoBack => {
            let minor = bump(&older, 1)?;
            let found = uc::go_back_problems(&got, &older, &minor, &newer);
            (found, older, newer, uc::go_back_said(&got))
        }
    })
}

// ----- inside the test machine ------------------------------------------------------------------------------------

/// The SERVE script's handler class as the shared server takes it: `protocol_version` "HTTP/1.1", `do_GET` alone
/// (it reads no body), `log_message()` silenced.
pub fn handling() -> http::Handling {
    http::Handling {
        protocol: http::Protocol::Http11,
        methods: Some(&["GET"]),
        read_body: false,
        ..http::Handling::default()
    }
}

/// `Path.is_file()`: false for a name that is not there (ENOENT, ENOTDIR, EBADF, ELOOP, and on Windows the
/// errors Python lets go there) or that holds a NUL; any other error is raised.
fn is_file(f: &Path) -> io::Result<bool> {
    match fs::metadata(f) {
        Ok(meta) => Ok(meta.is_file()),
        Err(e) => {
            let ignored = match e.raw_os_error() {
                None => true,
                Some(code) if cfg!(windows) => {
                    [21, 123, 1921].contains(&code)
                        || [2, 9, 20, 114].contains(&thoron_common::python::winerror_to_errno(code))
                }
                Some(errno) => [2, 9, 20, 40].contains(&errno),
            };
            if ignored {
                Ok(false)
            } else {
                Err(e)
            }
        }
    }
}

/// The OSError Python raises for `error` on the file `path`, as its traceback ends.
fn raised(error: &io::Error, path: &Path) -> String {
    thoron_common::python::open_error(error, &files::py_path(path)).to_string()
}

/// The SERVE script's `do_GET`, the stand-in for github.com: the files of `www` by their names, under the release
/// paths; each request written down in `log`. What Python raised ends the connection and is reported; a failed
/// write of a file is let go (`except OSError: pass`).
pub fn answer(request: &http::Request, reply: &mut http::Responder, www: &Path, log: &Path, sleep: &dyn Fn(f64)) {
    let path = &request.path;
    let name = path.rsplit('/').next().unwrap_or("");
    let f = www.join(name);
    // self.path.startswith(...) and f.is_file() and f.parent == WWW
    let mut found = path.starts_with("/KuchiSofts/thoron/releases/");
    if found {
        match is_file(&f) {
            Ok(file) => found = file && !name.is_empty() && name != ".",
            Err(e) => return reply.fail(raised(&e, &f)),
        }
    }
    let mut written = match fs::OpenOptions::new().create(true).append(true).open(log) {
        Ok(written) => written,
        Err(e) => return reply.fail(raised(&e, log)),
    };
    if let Err(e) = written.write_all(format!("{} {path}\n", if found { 200 } else { 404 }).as_bytes()) {
        return reply.fail(http::raised_by(&e));
    }
    if !found {
        reply.send_response(404);
        reply.send_header("Content-Length", "0");
        let _ = reply.end_headers();
        return;
    }
    let data = match fs::read(&f) {
        Ok(data) => data,
        Err(e) => return reply.fail(raised(&e, &f)),
    };
    if name == "update.json" {
        sleep(4.0); // "checking" gets time to be seen
    }
    reply.send_response(200);
    reply.send_header("Content-Type", "application/octet-stream");
    reply.send_header("Content-Length", &data.len().to_string());
    reply.send_header("Cache-Control", "no-store");
    if reply.end_headers().is_err() {
        return;
    }
    for block in data.chunks(1 << 20) {
        if reply.write(block).is_err() {
            reply.caught();
            return;
        }
        if name.ends_with(".xz") || name.ends_with(".zip") {
            // about 30 MB a second: the percentages get time to be seen, and two looks of one copy meet (P3.36)
            sleep(1.0 / 30.0);
        }
    }
}

/// `serve`: the stand-in for github.com on 127.0.0.1:`port`, over TLS with tls/server.crt and server.key.
#[cfg(target_os = "linux")]
pub fn serve(www: &Path, tls_dir: &Path, port: u16, log: &Path) -> Result<()> {
    use std::sync::Arc;
    // ThreadingHTTPServer(("127.0.0.1", PORT), Handler) first (SO_REUSEADDR, listen(5)), then the certificate
    let listener = thoron_common::net::tcp_server(std::net::SocketAddr::from(([127, 0, 0, 1], port)), true)?;
    let context = crate::tls::Context::new(&tls_dir.join("server.crt"), &tls_dir.join("server.key"))?;
    let (www, log) = (www.to_path_buf(), log.to_path_buf());
    let handler: Arc<http::Handler> = Arc::new(move |request: &http::Request, reply: &mut http::Responder| {
        answer(request, reply, &www, &log, &py::sleep)
    });
    for stream in listener.incoming() {
        // the wrapped socket's accept() makes the handshake before the connection gets its thread; serve_forever
        // lets a failed one go without a word
        let Ok(tls) = stream.and_then(|stream| context.accept(stream)) else {
            continue;
        };
        let handler = handler.clone();
        std::thread::spawn(move || http::serve_connection(Box::new(tls), handling(), &*handler));
    }
    Ok(())
}

/// `age <Local State> <days>`: ages the record of the last verified look in a `.deb` copy's `Local State` to
/// `verified <now minus days, unix seconds>\n`, writes every other value back as it was, and returns the old and
/// the new value. A file without `thoron_update.last_verified` is refused, since the first look must have written one.
pub fn age(path: &Path, days: i64) -> Result<(String, String)> {
    let data = fs::read(path).map_err(|e| files::open_error(&e, path))?;
    let mut value = thoron_common::pyjson::loads_bytes(&data).map_err(|e| Error::Value(e.to_string()))?;
    let none = || Error::Value("the file has no thoron_update.last_verified yet".into());
    let update = value.get_mut("thoron_update").ok_or_else(none)?;
    let old = update
        .get("last_verified")
        .and_then(Value::as_str)
        .ok_or_else(none)?
        .to_string();
    let now = py::time().floor() as i64;
    let new = format!("verified {}\n", now.saturating_sub(days.saturating_mul(86400)));
    update.set("last_verified", json!(new));
    fs::write(path, py::dumps(&value)).map_err(|e| files::open_error(&e, path))?;
    Ok((old, new))
}

/// The accessibility tree of a `drive badge` result: beside the result file, named after it so that two results keep
/// both trees.
pub(crate) fn tree_file(out: &Path) -> PathBuf {
    out.with_extension("tree.txt")
}

/// The stand-in serves inside a Linux test machine only.
#[cfg(not(target_os = "linux"))]
pub fn serve(_www: &Path, _tls_dir: &Path, _port: u16, _log: &Path) -> Result<()> {
    Err(Error::Os(
        "the stand-in for github.com runs inside a Linux test machine".into(),
    ))
}

pub(crate) fn pages(port: u16) -> Result<Vec<Value>> {
    let listed = http::get_json(&format!("http://127.0.0.1:{port}/json/list"), 10.0)?;
    // `[t for t in json.load(r) if t.get("type") == "page"]`, as Python reads each
    let mut out = Vec::new();
    for t in py::iter_of(&listed)? {
        if py::eq_of(py::get_of(&t, "type")?, &json!("page")) {
            out.push(t);
        }
    }
    Ok(out)
}

pub(crate) fn socket(target: &Value) -> Result<WebSocket> {
    WebSocket::of_target(target, 20.0)
}

/// The browser's first tab (`pages()[0]`).
pub(crate) fn first_page(port: u16) -> Result<Value> {
    pages(port)?
        .into_iter()
        .next()
        .ok_or_else(|| Error::Index("list index out of range".into()))
}

/// What the About page's line says: `status.get("text", "")`, as the page gave it ("" when it shows none).
fn line(port: u16, read: &str) -> Result<Value> {
    // `next((t for t in pages() if t.get("url", "").startswith("chrome://settings")), None)`
    let mut found = None;
    for t in pages(port)? {
        let url = py::get_of(&t, "url")?.cloned().unwrap_or_else(|| json!(""));
        if py::text_for(&url, "startswith")?.starts_with("chrome://settings") {
            found = Some(t);
            break;
        }
    }
    let Some(tab) = found else {
        return Ok(json!(""));
    };
    let mut ws = socket(&tab)?;
    let reply = ws.call("Runtime.evaluate", json!({"expression": read, "returnByValue": true}));
    ws.close();
    let reply = reply?;
    // `value = ...["result"].get("value") or "{}"`, `status = json.loads(value)`, then
    // `status.get("text", "") if status.get("shown") else ""`
    let result = py::index_of(&reply, "result")?;
    let value = py::or_else(
        py::get_of(result, "value")?.cloned().unwrap_or(Value::Null),
        json!("{}"),
    );
    let status = py::loads_of(&value)?;
    Ok(if py::truthy_of(py::get_of(&status, "shown")?) {
        py::get_of(&status, "text")?.cloned().unwrap_or_else(|| json!(""))
    } else {
        json!("")
    })
}

/// `sorted(p.name for p in APP.iterdir() if p.is_dir())`: each name as Python's str of it (a byte that is not
/// UTF-8 as U+DC80 to U+DCFF, which json.dumps writes `\udcXX`), in code point order.
pub fn app_folders(app: &Path) -> io::Result<Vec<Text>> {
    let mut folders: Vec<Text> = fs::read_dir(app)?
        .flatten()
        .filter(|e| e.path().is_dir())
        .map(|e| Text::from_os(&e.file_name()))
        .collect();
    folders.sort();
    Ok(folders)
}

pub(crate) fn push(found: &mut Value, key: &str, item: Value) {
    if let Some(Value::List(list)) = found.get_mut(key) {
        list.push(item);
    }
}

/// The About page's line read until `done` says so or `seconds` have passed: the last line read. What reading it
/// raised is noted (ten at most); each new line and a beat every 30 s are saved with `save`.
pub(crate) fn wait_line(
    port: u16,
    read: &str,
    app: &Path,
    found: &mut Value,
    save: &dyn Fn(&Value) -> io::Result<()>,
    done: &dyn Fn(&str) -> bool,
    seconds: f64,
) -> Result<String> {
    let end = py::time() + seconds;
    let mut beat = 0.0;
    let mut said = String::new();
    while py::time() < end {
        let text = match line(port, read) {
            Ok(text) => text,
            Err(e) => {
                if found["errors"].as_array().map(Vec::len).unwrap_or(0) < 10 {
                    push(found, "errors", json!(named(&e)));
                }
                json!("")
            }
        };
        // `if text and (not found["texts"] or found["texts"][-1] != text)`
        let last = found["texts"].as_array().and_then(|t| t.last()).cloned();
        if py::truthy(&text) && last.is_none_or(|l| !py::eq(&l, &text)) {
            push(found, "texts", text.clone());
            save(found)?;
        }
        if py::time() >= beat {
            let folders = app_folders(app)?;
            push(found, "beats", json!({"line": text.clone(), "folders": folders}));
            save(found)?;
            beat = py::time() + 30.0;
        }
        // `"relaunch" in text.lower()`: a line that is no text has no lower()
        let Value::Str(text) = &text else {
            return Err(Error::Attribute(format!(
                "'{}' object has no attribute 'lower'",
                text.type_name()
            )));
        };
        said = text.to_string_lossy();
        if done(&said) {
            break;
        }
        py::sleep(0.7);
    }
    Ok(said)
}

/// While the copy waits its turn in the staged take-up (ROADMAP P3.29): the line, the packages (.zip) the
/// stand-in was asked for so far (its log `served`), the Application folder's versions; then Check again pressed
/// on the page ("pressed", "hidden", or what reading the page raised).
fn turn(port: u16, said: &str, app: &Path, served: &Path) -> Result<Value> {
    let asked: Vec<Value> = match fs::read_to_string(served) {
        Ok(text) => text
            .lines()
            .filter(|l| l.trim_end().ends_with(".zip"))
            .map(|l| json!(l.trim_end()))
            .collect(),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Vec::new(),
        Err(e) => return Err(Error::Os(raised(&e, served))),
    };
    let folders = app_folders(app)?;
    let pressed = match press_check_again(port) {
        Ok(pressed) => pressed,
        Err(e) => named(&e),
    };
    Ok(json!({"line": said, "served": asked, "folders": folders, "pressed": pressed}))
}

/// The About page's Check again button pressed, as a person asks: "pressed", "hidden", or "no About page".
fn press_check_again(port: u16) -> Result<String> {
    let mut found = None;
    for t in pages(port)? {
        let url = py::get_of(&t, "url")?.cloned().unwrap_or_else(|| json!(""));
        if py::text_for(&url, "startswith")?.starts_with("chrome://settings") {
            found = Some(t);
            break;
        }
    }
    let Some(tab) = found else {
        return Ok("no About page".into());
    };
    let mut ws = socket(&tab)?;
    let reply = ws.call(
        "Runtime.evaluate",
        json!({"expression": js_press_check_again(), "returnByValue": true}),
    );
    ws.close();
    let reply = reply?;
    let result = py::index_of(&reply, "result")?;
    Ok(py::get_of(result, "value")?.map(py::str).unwrap_or_default())
}

/// The About page's Relaunch button pressed as a person presses it: "pressed", or "hidden" when it is not shown or
/// there is no About page.
fn press_relaunch(port: u16) -> Result<String> {
    let mut found = None;
    for t in pages(port)? {
        let url = py::get_of(&t, "url")?.cloned().unwrap_or_else(|| json!(""));
        if py::text_for(&url, "startswith")?.starts_with("chrome://settings") {
            found = Some(t);
            break;
        }
    }
    let Some(tab) = found else {
        return Ok("hidden".into());
    };
    let mut ws = socket(&tab)?;
    let reply = ws.call(
        "Runtime.evaluate",
        json!({"expression": js_press_relaunch(), "returnByValue": true}),
    );
    ws.close();
    let reply = reply?;
    let result = py::index_of(&reply, "result")?;
    Ok(py::get_of(result, "value")?
        .map(py::str)
        .unwrap_or_else(|| "hidden".into()))
}

/// The browser id `/json/version` names: the last part of its `webSocketDebuggerUrl`.
fn browser_id(version: &Value) -> Option<String> {
    let url = version.get("webSocketDebuggerUrl")?.as_str()?;
    if url.is_empty() {
        return None;
    }
    Some(url.trim_end_matches('/').rsplit('/').next()?.to_string())
}

/// `drive`: `update` asks the About page to look and waits for the relaunch request (once the line says the copy
/// waits its turn in the staged take-up, ROADMAP P3.29, it presses Check again first and keeps what the copy held
/// then as `take_up`); `again` leaves the page first, so that opening it again is a look of its own (P3.36);
/// `badge` reads the app menu's badge ([`crate::update_cases::drive_badge`], P3.33, its tree beside `out`);
/// `relaunch` presses the About page's Relaunch button and waits for another browser to answer on the port
/// (P3.30); `close` ends the browser as from its menu; what it saw goes to `out`.
pub fn drive(what: &str, port: u16, out: &Path, read_file: &Path, app: &Path) -> Result<()> {
    let mut found = if what == "relaunch" {
        json!({"pressed": "hidden", "again": false, "errors": []})
    } else {
        json!({"texts": [], "beats": [], "errors": []})
    };
    let save = |found: &Value| files::write_text(out, &py::dumps_indent(found, 1));
    let done = (|| -> Result<()> {
        let read = files::read_text(read_file)?;
        if what == "badge" {
            let tree = tree_file(out);
            crate::update_cases::drive_badge(port, &read, app, &mut found, &save, &tree)?;
        } else if what == "update" || what == "again" {
            let first = first_page(port)?;
            let mut ws = socket(&first)?;
            if what == "again" {
                if let Err(e) = ws.call("Page.navigate", json!({"url": "about:blank"})) {
                    ws.close();
                    return Err(e);
                }
                py::sleep(1.0);
            }
            let navigated = ws.call("Page.navigate", json!({"url": "chrome://settings/help"}));
            ws.close();
            navigated?;
            let said = wait_line(
                port,
                &read,
                app,
                &mut found,
                &save,
                &|t| asks_relaunch(t) || waits_its_turn(t) || crate::update_cases::says_passed_over(t),
                900.0,
            )?;
            if waits_its_turn(&said) {
                let turn = turn(port, &said, app, &out.with_file_name("served.txt"))?;
                let pressed = py::eq(&turn["pressed"], &json!("pressed"));
                if let Value::Map(map) = &mut found {
                    map.insert("take_up".into(), turn);
                }
                save(&found)?;
                if pressed {
                    wait_line(port, &read, app, &mut found, &save, &asks_relaunch, 900.0)?;
                }
            }
        } else if what == "relaunch" {
            let before = http::get_json(&format!("http://127.0.0.1:{port}/json/version"), 10.0)?;
            let before = browser_id(&before);
            let pressed = press_relaunch(port)?;
            let mut again = false;
            if pressed == "pressed" {
                let end = py::time() + 120.0;
                while py::time() < end {
                    if let Ok(version) = http::get_json(&format!("http://127.0.0.1:{port}/json/version"), 2.0) {
                        if browser_id(&version).is_some_and(|id| before.as_deref() != Some(id.as_str())) {
                            again = true;
                            break;
                        }
                    }
                    py::sleep(1.0);
                }
            }
            if let Value::Map(map) = &mut found {
                map.insert("pressed".into(), json!(pressed));
                map.insert("again".into(), json!(again));
            }
        } else if what == "close" {
            let version = http::get_json(&format!("http://127.0.0.1:{port}/json/version"), 10.0)?;
            let mut ws = socket(&version)?;
            if let Err(e) = ws.call("Browser.close", json!({})) {
                push(&mut found, "errors", json!(format!("close: {}", named(&e))));
            }
        }
        Ok(())
    })();
    if let Err(e) = done {
        push(&mut found, "errors", json!(format!("{what}: {}", named(&e))));
    }
    save(&found)?;
    Ok(())
}

// ----- the evidence -----------------------------------------------------------------------------------------------

/// The check's name, the head of its verdict line.
const TITLE: &str = "LINUX BROWSER UPDATE CHECK";

/// What stands for a text of this PC in the evidence.
const HIDDEN: &str = "<hidden>";

/// Ends a line, or moves to a new one, for some reader: every control character (line feed, carriage return, tab,
/// vertical tab, form feed, the separators, NEL) and the two Unicode line and paragraph separators.
fn breaks(c: char) -> bool {
    c.is_control() || c == '\u{2028}' || c == '\u{2029}'
}

/// `text` as one line: what would break it becomes ` | `. A problem holds what the machine printed (apt's last
/// lines, the profile check's), and the evidence is read by its lines' heads: no text of the machine's may start a
/// line of its own there, least of all a second `binary_sha256:` or a verdict.
pub fn one_line(text: &str) -> String {
    let parts: Vec<&str> = text.split(breaks).map(str::trim).filter(|p| !p.is_empty()).collect();
    parts.join(" | ")
}

/// The texts of this PC that no problem's line of the evidence may carry: each of `folders` as Windows writes it,
/// with forward slashes, and as the machine sees it under /mnt; and `names` (the computer's, which is the
/// machine's host name too, and the user's). The longest first, so that a folder goes before a folder it is in. A
/// text of under four characters is left (it would hide parts of words), and so is a name the machine's own users
/// have: that one tells nothing of this PC.
pub fn private_of(folders: &[&Path], names: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for folder in folders {
        let text = folder.display().to_string();
        let text = text.trim_end_matches(['\\', '/']);
        out.push(text.replace('/', "\\"));
        out.push(text.replace('\\', "/"));
        if text.as_bytes().get(1) == Some(&b':') {
            if let Ok(path) = wsl_path(Path::new(text)) {
                out.push(path.trim_end_matches('/').to_string());
            }
        }
    }
    out.extend(
        names
            .iter()
            .map(|name| name.trim().to_string())
            .filter(|name| !["tester", "root"].contains(&name.to_lowercase().as_str())),
    );
    out.retain(|text| text.chars().count() >= 4);
    out.sort_by(|a, b| b.len().cmp(&a.len()).then_with(|| a.cmp(b)));
    out.dedup();
    out
}

/// `text` with every `word` in it (whatever its ASCII letters' case) as [`HIDDEN`], and what a word goes on with:
/// Windows cuts the computer's name it tells to 15 characters, and the rest of a longer one is a name too.
fn hidden(text: &str, word: &str) -> String {
    let (bytes, find) = (text.as_bytes(), word.as_bytes());
    if find.is_empty() || bytes.len() < find.len() {
        return text.to_string();
    }
    let mut out = String::new();
    let (mut at, mut kept) = (0, 0);
    while at + find.len() <= bytes.len() {
        // a match starts and ends between characters: the bytes of `word` that are not ASCII match themselves only
        if bytes[at..at + find.len()].eq_ignore_ascii_case(find) {
            out.push_str(&text[kept..at]);
            out.push_str(HIDDEN);
            at += find.len();
            while bytes
                .get(at)
                .is_some_and(|b| b.is_ascii_alphanumeric() || b"-_".contains(b))
            {
                at += 1;
            }
            kept = at;
        } else {
            at += 1;
        }
    }
    out.push_str(&text[kept..]);
    out
}

/// The folders of this PC the command line names: with their names in a problem's text, the evidence would tell
/// where the owner keeps things. The work folder and the `.deb` are named to the machine itself.
pub fn host_folders(a: &Options) -> Vec<PathBuf> {
    let parent = |file: &Path| machine::resolve(file).parent().map(Path::to_path_buf);
    let mut out = vec![
        machine::resolve(&a.work),
        machine::resolve(&a.root),
        machine::resolve(&a.linux_tools),
    ];
    out.extend(parent(&a.archive));
    out.extend(parent(&a.deb));
    for file in [&a.previous, &a.evidence, &a.manifest_key].into_iter().flatten() {
        out.extend(parent(file));
    }
    out
}

/// The folders of this PC that a run with `--evidence` hides: those the command line names and the user's own.
fn own_folders(a: &Options) -> Vec<PathBuf> {
    let mut folders = host_folders(a);
    folders.extend(std::env::var_os("USERPROFILE").map(PathBuf::from));
    folders
}

/// The first line of an evidence file: what tells one from any other file.
fn evidence_head() -> String {
    format!("Linux update check ({} linux-browser-update-check)", cli::PROGRAM)
}

/// The evidence of an update (ROADMAP P3.23), which `thoron-release release prepare` reads and takes only as it is
/// written here for a pass: each head once and in this order, unix line ends. It is of an update from the last
/// release (`--update-check`, `--per-user-update-check`, and after a halt the two `--halted-` ones), or of the
/// build's own (`--own-update-check`, `--own-per-user-update-check`), which names this build on `Build:` and on
/// `From:`, and its own package as the one before. `ran` is the SHA-256 of the program that ran after the relaunch
/// as the machine brought it back; anything else there is written as unknown. `updater_sha256` is that of the updater
/// in `--archive`, as this PC reads it from the package: a build target of its own that the `.deb` does not hold, so
/// `prepare` holds it against the updater it packages as it holds `binary_sha256` against the build's program. Every
/// problem is one line, without the texts of `private` ([`private_of`]). The verdict is passed only for a program
/// that is known to be the package's: with another, or with none known, that is a problem here too
/// ([`ran_problems`]).
pub fn evidence_text(per_user: bool, update: &Update, ran: &str, problems: &[String], private: &[String]) -> String {
    let unproven = if problems.is_empty() {
        ran_problems(ran, &update.program_sha256, &update.newer)
    } else {
        Vec::new()
    };
    let problems = if problems.is_empty() { &unproven } else { problems };
    let mut lines = vec![
        evidence_head(),
        format!("Copy: {}", if per_user { "per-user" } else { "portable" }),
        format!("Variant: {}", one_line(&update.variant)),
        format!("Build: {}", one_line(&update.newer)),
        format!("From: {}", one_line(&update.older)),
        thoron_qa::binary::line(if is_sha256(ran) { ran } else { "" }),
        format!("updater_sha256: {}", one_line(&update.updater_sha256)),
        format!("previous_binary_sha256: {}", one_line(&update.previous_sha256)),
        format!("Previous package: {}", one_line(&update.previous_name)),
    ];
    for problem in problems {
        let text = private.iter().fold(one_line(problem), |text, word| hidden(&text, word));
        lines.push(format!("Problem: {text}"));
    }
    lines.push(if problems.is_empty() {
        format!("{TITLE}: PASSED")
    } else {
        format!("{TITLE}: FAILED ({} problem(s))", problems.len())
    });
    lines.join("\n") + "\n"
}

/// The folder of the evidence file, made when it is not there.
fn evidence_folder(file: &Path) -> Result<()> {
    if let Some(folder) = file.parent().filter(|f| !f.as_os_str().is_empty()) {
        fs::create_dir_all(folder).map_err(|e| {
            Error::Os(format!(
                "--evidence {}: its folder is not there and could not be made ({e})",
                file_name(file)
            ))
        })?;
    }
    Ok(())
}

/// The evidence written as it is (unix line ends on any host), its folder made when it is not there. Never over a
/// file: what was there before the run is gone ([`remove_stale`]), so one that is there now is another run's or
/// somebody's.
pub fn write_evidence(file: &Path, text: &str) -> Result<()> {
    evidence_folder(file)?;
    let made = fs::OpenOptions::new().write(true).create_new(true).open(file);
    made.and_then(|mut there| there.write_all(text.as_bytes()))
        .map_err(|e| {
            Error::Os(format!(
                "--evidence {}: the evidence of this run could not be written ({e})",
                file_name(file)
            ))
        })
}

/// The evidence file of an earlier run removed: a run that stops early then leaves none to be read as its own.
/// Only such a file is: a path given by mistake (the release's package, the key) names a file nobody can bring
/// back, so one that does not begin as an evidence file does is refused and left as it is. An empty file, which a
/// run that ended while it wrote may leave, holds nothing to lose.
pub fn remove_stale(file: &Path) -> Result<()> {
    let failed = |e: io::Error| {
        Error::Os(format!(
            "--evidence {}: what is there from an earlier run could not be removed ({e})",
            file_name(file)
        ))
    };
    let mut start = Vec::new();
    let first = evidence_head() + "\n";
    match fs::File::open(file) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(failed(e)),
        Ok(there) => there.take(first.len() as u64).read_to_end(&mut start).map_err(failed)?,
    };
    if !start.is_empty() && start != first.as_bytes() {
        return Err(value_error(format!(
            "--evidence {}: the file that is there is not the evidence of an earlier run, so it is left as it is: \
             give the evidence a name of its own",
            file_name(file)
        )));
    }
    fs::remove_file(file).map_err(failed)
}

// ----- the command line -------------------------------------------------------------------------------------------

/// The command line.
pub struct Options {
    pub archive: PathBuf,
    pub deb: PathBuf,
    pub root: PathBuf,
    pub work: PathBuf,
    pub machine: String,
    pub manifest_key: Option<PathBuf>,
    pub per_user: bool,
    pub scheduled: bool,
    /// `--badge`, `--two-at-once`, `--crashed-starts`, `--profile-question` or `--go-back` instead of an update.
    pub case: Option<Case>,
    pub linux_tools: PathBuf,
    /// `--previous`: the last release's portable package, which the copy is then made of.
    pub previous: Option<PathBuf>,
    /// `--evidence`: where the evidence of the update is written: from the last release with `--previous`, the
    /// build's own without.
    pub evidence: Option<PathBuf>,
}

/// The five runs that are no plain update.
const CASES: [&str; 5] = [
    "--badge",
    "--two-at-once",
    "--crashed-starts",
    "--profile-question",
    "--go-back",
];

/// Why the options given do not go together (`given(name)`: the option is on the command line), None when they do.
pub fn refusal(given: &dyn Fn(&str) -> bool) -> Option<String> {
    if given("--scheduled") && !given("--per-user") {
        return Some("--scheduled needs --per-user: only the per-user install has the timer".into());
    }
    let case = CASES.iter().copied().find(|name| given(name));
    let runs = usize::from(given("--per-user")) + CASES.iter().filter(|name| given(name)).count();
    if runs > 1 {
        return Some(
            "--per-user, --badge, --two-at-once, --crashed-starts, --profile-question and --go-back are runs of \
             their own: give one of them"
                .into(),
        );
    }
    if let Some(case) = case {
        if given("--previous") {
            return Some(format!(
                "{case} takes no --previous: it makes its later releases of the archive itself; --previous goes \
                 with the plain run and with --per-user"
            ));
        }
        if given("--evidence") {
            return Some(format!(
                "{case} takes no --evidence: the evidence is of the plain run or of --per-user"
            ));
        }
    }
    if given("--evidence") && given("--scheduled") {
        return Some(
            "--scheduled takes no --evidence: the evidence is of an update from the About page, with one relaunch"
                .into(),
        );
    }
    None
}

/// Whether `path` is `folder` or lies in it, however either is spelled.
fn lies_in(path: &Path, folder: &Path) -> bool {
    let parts = |p: &Path| -> Vec<String> {
        let whole = machine::resolve(p);
        let parts = whole.components().map(|c| c.as_os_str().to_string_lossy().into_owned());
        parts
            .map(|part| if cfg!(windows) { part.to_lowercase() } else { part })
            .collect()
    };
    parts(path).starts_with(&parts(folder))
}

/// Why a file or folder of the command line would be lost to the run, None when none would: every run deletes
/// `<work>/<machine>` and all that is in it before it begins ([`started`]).
pub fn wiped(a: &Options) -> Option<String> {
    let folder = a.work.join(&a.machine);
    let named = [
        ("--archive", Some(&a.archive)),
        ("--deb", Some(&a.deb)),
        ("--linux-tools", Some(&a.linux_tools)),
        ("--previous", a.previous.as_ref()),
        ("--manifest-key", a.manifest_key.as_ref()),
        ("--evidence", a.evidence.as_ref()),
    ];
    let (name, _) = named
        .iter()
        .find(|(_, path)| path.is_some_and(|path| lies_in(path, &folder)))?;
    Some(format!(
        "{name} is in the folder {} of --work, which every run deletes before it begins: give it another place",
        a.machine
    ))
}

/// What is settled on this PC before the machine is touched, in this order: an evidence file of an earlier run is
/// removed (whatever is refused next, it is not left to be read as this run's; any other file of that name is
/// refused, [`remove_stale`]); the options go together
/// ([`refusal`]); the machine is a test machine ([`vm::checked_name`]), for its name is part of the folder a run
/// deletes and removes files from; no file they name is in the folder the run begins anew ([`wiped`]); the evidence
/// has a folder to
/// go to; the package names a variant ([`package_of`]); with `--previous` the two packages are an update
/// ([`update_of`]) and the `.deb` is the last release's ([`held_deb`]); with `--evidence` and no `--previous` the
/// update is the build's own ([`own_update`]) and the `.deb` the build's ([`own_deb`]). Returns that update, None
/// for a run whose program is not held.
pub fn settled(given: &dyn Fn(&str) -> bool, a: &Options) -> Result<Option<Update>> {
    if let Some(file) = &a.evidence {
        remove_stale(file)?;
    }
    if let Some(text) = refusal(given) {
        return Err(value_error(text));
    }
    vm::checked_name(&a.machine)?;
    if let Some(text) = wiped(a) {
        return Err(value_error(text));
    }
    if let Some(file) = &a.evidence {
        evidence_folder(file)?;
    }
    let Some(previous) = &a.previous else {
        if a.evidence.is_none() {
            package_of(&a.archive)?;
            return Ok(None);
        }
        let update = own_update(&a.archive)?;
        own_deb(&a.deb, &update.newer)?;
        return Ok(Some(update));
    };
    let update = update_of(previous, &a.archive)?;
    held_deb(&a.deb, &update.older)?;
    Ok(Some(update))
}

/// The check run; `update` is what [`settled`] returned for these options.
pub fn main(a: &Options, update: Option<&Update>, out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    let mut key = test_key();
    if let Some(path) = &a.manifest_key {
        match mf::read_private_key(path) {
            Ok(read) => key = read,
            Err(e) => {
                let kind = match e {
                    mf::Error::Value(_) => "ValueError",
                    _ if !path.exists() => "FileNotFoundError",
                    _ => "OSError",
                };
                let _ = writeln!(out, "LINUX BROWSER UPDATE CHECK: the key could not be read ({kind})");
                return 1;
            }
        }
    }
    let (root, work, archive, deb) = (
        machine::resolve(&a.root),
        machine::resolve(&a.work),
        machine::resolve(&a.archive),
        machine::resolve(&a.deb),
    );
    let previous = a.previous.as_deref().map(machine::resolve);
    // with --evidence, the folders of this PC are hidden in what the machine wrote before any of it is cut into a
    // problem; the run's own lines then say `<hidden>` for them too
    let folders = if a.evidence.is_some() {
        own_folders(a)
    } else {
        Vec::new()
    };
    let folders: Vec<&Path> = folders.iter().map(PathBuf::as_path).collect();
    let hide = private_of(&folders, &[]);
    // the computer's name (the machine's host name too) and the user's
    let names: Vec<String> = ["COMPUTERNAME", "USERNAME"]
        .iter()
        .filter(|_| a.evidence.is_some())
        .filter_map(|name| std::env::var(name).ok())
        .collect();
    let hide_names = private_of(&[], &names);
    // the program that runs is held to the archive's: from the last release, and in the build's own for evidence
    let held = update.map(|update| Held {
        previous: previous.as_deref(),
        update,
        hide: &hide,
        names: &hide_names,
    });
    let found = match a.case {
        Some(case) => run_case(&a.machine, &root, &work, &archive, &deb, &key, case, &a.linux_tools)
            .map(|(found, older, newer, texts)| (found, older, newer, texts, String::new())),
        None => run_machine(
            &a.machine,
            &root,
            &work,
            &archive,
            &deb,
            &key,
            a.per_user,
            a.scheduled,
            &a.linux_tools,
            held.as_ref(),
        ),
    };
    // what the key signed for the run does not outlast it, however the run ended; a file that is still there is a
    // problem of the run, said with its other lines
    let left = forget_signed(&work.join(&a.machine));
    let (mut found, older, newer, texts, ran) = match found {
        Ok(found) => found,
        Err(e) => {
            for line in &left {
                let _ = writeln!(err, "{line}");
            }
            return machine::stopped(err, &e);
        }
    };
    found.extend(left);
    let copy = match a.case {
        Some(Case::Badge) => ".deb copy, the badge".to_string(),
        Some(Case::TwoAtOnce) => "portable copy, two browsers at once".to_string(),
        Some(Case::CrashedStarts) => "portable copy, crashed starts".to_string(),
        Some(Case::ProfileQuestion) => "portable copy, the question about the profile".to_string(),
        Some(Case::GoBack) => "portable and per-user copies, the About page's way back".to_string(),
        None => format!(
            "{}{}{}",
            if a.per_user {
                "per-user install"
            } else {
                "portable copy"
            },
            if a.scheduled { ", scheduled run" } else { "" },
            if a.previous.is_some() {
                ", from the last release's package"
            } else {
                ""
            }
        ),
    };
    let said = if texts.is_empty() { "(no page)" } else { &texts };
    let _ = writeln!(
        out,
        "== {}, {copy}: {older} to {newer}; the line said: {said}",
        a.machine
    );
    for problem in &found {
        let _ = writeln!(out, "FAIL  {problem}");
    }
    let code = machine::verdict(out, TITLE, found.len());
    if let (Some(evidence), Some(update)) = (&a.evidence, update) {
        // a failed run is written too, with its verdict: a file that is there is this run's, whatever it says.
        // The names are hidden here once more, in the finished lines: what is not quoted from a text holds them too
        let text = evidence_text(a.per_user, update, &ran, &found, &private_of(&folders, &names));
        if let Err(e) = write_evidence(evidence, &text) {
            return machine::stopped(err, &e);
        }
        let _ = writeln!(out, "evidence: {}", evidence.display());
    }
    code
}

fn helper(argv: &[String], out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    let usage = |what: &str| format!("usage: {} linux-browser-update-check {what}", cli::PROGRAM);
    if argv.first().map(String::as_str) == Some("drive") && argv.get(1).map(String::as_str) == Some("go-back") {
        return thoron_qa::way_back_page::main(&argv[2..]);
    }
    match argv.first().map(String::as_str) {
        Some("serve") => {
            let [_, www, tls, port, log] = argv else {
                let _ = writeln!(err, "{}", usage("serve <www> <tls> <port> <log>"));
                return 2;
            };
            let Some(port) = py::int(port).and_then(|p| u16::try_from(p).ok()) else {
                let _ = writeln!(err, "{}", usage("serve <www> <tls> <port> <log>"));
                return 2;
            };
            match serve(Path::new(www), Path::new(tls), port, Path::new(log)) {
                Ok(()) => 0,
                Err(e) => machine::stopped(err, &e),
            }
        }
        Some("age") => {
            let [_, file, days] = argv else {
                let _ = writeln!(err, "{}", usage("age <Local State> <days>"));
                return 2;
            };
            let Some(days) = py::int(days) else {
                let _ = writeln!(err, "{}", usage("age <Local State> <days>"));
                return 2;
            };
            match age(Path::new(file), days) {
                Ok((old, new)) => {
                    let _ = writeln!(out, "old: {old:?}");
                    let _ = writeln!(out, "new: {new:?}");
                    0
                }
                Err(e) => machine::stopped(err, &e),
            }
        }
        _ => {
            // drive <update|again|badge|close|relaunch> <port> <out> <tools> <read_status.js> <Application folder>
            let [_, what, port, file, _tools, read_file, app] = argv else {
                let _ = writeln!(
                    err,
                    "{}",
                    usage("drive <update|again|badge|close|relaunch> <port> <out> <tools> <read file> <app>")
                );
                return 2;
            };
            let Some(port) = py::int(port).and_then(|p| u16::try_from(p).ok()) else {
                let _ = writeln!(
                    err,
                    "{}",
                    usage("drive <update|again|badge|close|relaunch> <port> <out> <tools> <read file> <app>")
                );
                return 2;
            };
            let _ = out;
            match drive(what, port, Path::new(file), Path::new(read_file), Path::new(app)) {
                Ok(()) => 0,
                Err(e) => machine::stopped(err, &e),
            }
        }
    }
}

pub fn cli(argv: &[String], out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    if matches!(argv.first().map(String::as_str), Some("serve" | "drive" | "age")) {
        return helper(argv, out, err);
    }
    let opts = [
        Opt::new("--archive", Kind::Text).required(),
        Opt::new("--deb", Kind::Text)
            .required()
            .help("the same build's .deb, for what the browser depends on (with --previous: the last release's)"),
        Opt::new("--root", Kind::Text)
            .required()
            .help("the test machines' folder (wsl-test-vm --root)"),
        Opt::new("--work", Kind::Text).required(),
        Opt::new("--machine", Kind::Text),
        Opt::new("--manifest-key", Kind::Text).help("sign with this private key (a release build trusts Thoron's)"),
        Opt::new("--per-user", Kind::Flag).help("install for the user first and update that copy"),
        Opt::new("--scheduled", Kind::Flag).help("the timer's scheduled run updates (with --per-user)"),
        Opt::new("--badge", Kind::Flag)
            .help("the .deb copy shows the app menu's badge and installs nothing (ROADMAP P3.33)"),
        Opt::new("--two-at-once", Kind::Flag)
            .help("two browsers of one portable copy update it at once (ROADMAP P3.36)"),
        Opt::new("--crashed-starts", Kind::Flag)
            .help("a new version that crashes at its first starts goes back by itself (ROADMAP P3.30)"),
        Opt::new("--profile-question", Kind::Flag)
            .help("a crashed new major version asks what happens to the profile (ROADMAP P3.52)"),
        Opt::new("--go-back", Kind::Flag)
            .help("the About page's way back on portable and per-user copies (ROADMAP P3.27)"),
        Opt::new("--linux-tools", Kind::Text).required().help(cli::LINUX_TOOLS),
        Opt::new("--previous", Kind::Text)
            .help("the last release's portable .tar.xz: the copy is that release's, and updates to --archive itself"),
        Opt::new("--evidence", Kind::Text).help(
            "write the evidence of the update to this file (the plain run or --per-user): of the update from \
             the last release with --previous, of this build's own without",
        ),
    ];
    let prog = format!("{} linux-browser-update-check", cli::PROGRAM);
    let a = match cli::parse(&prog, DOC, &opts, argv, out, err) {
        Ok(a) => a,
        Err(code) => return code,
    };
    let path = |name: &str| PathBuf::from(a.get(name).unwrap_or_default());
    let options = Options {
        archive: path("--archive"),
        deb: path("--deb"),
        root: path("--root"),
        work: path("--work"),
        machine: a.get("--machine").unwrap_or(MACHINE).to_string(),
        manifest_key: a.get("--manifest-key").map(PathBuf::from),
        per_user: a.flag("--per-user"),
        scheduled: a.flag("--scheduled"),
        case: if a.flag("--badge") {
            Some(Case::Badge)
        } else if a.flag("--two-at-once") {
            Some(Case::TwoAtOnce)
        } else if a.flag("--crashed-starts") {
            Some(Case::CrashedStarts)
        } else if a.flag("--profile-question") {
            Some(Case::ProfileQuestion)
        } else if a.flag("--go-back") {
            Some(Case::GoBack)
        } else {
            None
        },
        linux_tools: path("--linux-tools"),
        previous: a.get("--previous").map(PathBuf::from),
        evidence: a.get("--evidence").map(PathBuf::from),
    };
    // nothing of the machine is touched before the command line and its packages are settled
    match settled(&|name| a.flag(name), &options) {
        Ok(update) => main(&options, update.as_ref(), out, err),
        Err(e) => {
            let usage = thoron_common::pyargs::usage(&prog, &opts, None);
            cli::error(&usage, &prog, &e.to_string(), err)
        }
    }
}
