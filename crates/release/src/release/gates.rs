// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! What `prepare` checks before anything is packaged: the build, its source, its licences, its programs, the
//! credits, the evidence of the QA checks, the wiki and the keys.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use regex::Regex;
use thoron_update_manifest as mf;

use super::*;
use crate::{pe_check, portable, portable_linux, version};
use thoron_common::pyint::Num;
use thoron_common::pyjson::{self, Value};

// --- the build tree ----------------------------------------------------------------------------------------------

/// The build version of chrome/VERSION, and whether it is a Thoron version (THORON_REBUILD is set).
pub fn read_version(src: &Path) -> Result<(String, bool), Error> {
    let text = read_text(&src.join("chrome").join("VERSION"), false)?;
    let mut values: Vec<(String, String)> = Vec::new();
    for line in py::splitlines(&text) {
        if let Some((key, value)) = line.split_once('=') {
            match values.iter_mut().find(|(k, _)| k == key) {
                Some(pair) => pair.1 = value.to_string(),
                None => values.push((key.to_string(), value.to_string())),
            }
        }
    }
    let mut parts = Vec::new();
    for key in ["MAJOR", "MINOR", "BUILD", "PATCH"] {
        match values.iter().find(|(k, _)| k == key) {
            Some((_, value)) => parts.push(py::strip(value).to_string()),
            None => return Err(Error::Crash(format!("KeyError: {}", py::repr(key)))), // the script did not catch it
        }
    }
    let converted = values.iter().any(|(k, _)| k == "THORON_REBUILD");
    Ok((parts.join("."), converted))
}

/// Thoron's own version (three numbers) from chrome/VERSION; None while it is not set.
pub fn read_thoron_version(src: &Path) -> Result<Option<String>, Error> {
    let text = read_text(&src.join("chrome").join("VERSION"), false)?;
    Ok(py::splitlines(&text)
        .into_iter()
        .find_map(|line| line.strip_prefix("THORON_VERSION="))
        .map(|v| py::strip(v).to_string()))
}

/// What lists an archive's files (7-Zip).
pub type Lister<'a> = &'a dyn Fn(&Path) -> Result<Vec<String>, String>;

/// The release args, the version and the installer's contents; the version and the problems.
pub fn preflight(
    src: &Path,
    out: &Path,
    platform: &str,
    previous: &str,
    lister: Lister,
) -> Result<(String, Vec<String>), Error> {
    preflight_with(&Hooks::default(), src, out, platform, previous, lister)
}

/// `preflight` with the release args checked by `hooks`.
pub fn preflight_with(
    hooks: &Hooks,
    src: &Path,
    out: &Path,
    platform: &str,
    previous: &str,
    lister: Lister,
) -> Result<(String, Vec<String>), Error> {
    let args = read_text(&out.join("args.gn"), false)?;
    let mut problems: Vec<String> = (hooks.check_args)(&args, platform)
        .map_err(|text| Error::Crash(format!("tools.build.release_args.ArgsError: {text}")))? // not caught there
        .into_iter()
        .map(|p| format!("release args: {p}"))
        .collect();
    let (version, converted) = read_version(src)?;
    if !converted {
        problems.push("chrome/VERSION is not a Thoron version: run thoron-release version set first".into());
    }
    problems.extend(
        version::check_new(&version, previous)
            .into_iter()
            .map(|p| format!("version: {p}")),
    );
    if platform == "win" {
        let archive = out.join("chrome.7z");
        if !archive.is_file() {
            problems.push(format!("missing {}", name_of(&archive)));
        } else {
            let names = lister(&archive).map_err(Error::Release)?;
            problems.extend(
                package_audit::audit(&names, platform)
                    .into_iter()
                    .chain(package_audit::other_versions(&names, &version))
                    .map(|p| format!("package: {p}")),
            );
        }
    }
    Ok((version, problems))
}

/// The 7-Zip program to list an archive with: the one given, else the one Chromium keeps in its tree.
pub fn sevenzip_for(given: Option<&str>, src: &Path) -> String {
    if let Some(given) = given.filter(|g| !g.is_empty()) {
        return given.to_string();
    }
    for relative in [
        "third_party/lzma_sdk/bin/win64/7za.exe",
        "third_party/lzma_sdk/bin/host_platform/7za",
    ] {
        if src.join(relative).is_file() {
            return shown(&src.join(relative));
        }
    }
    "7z".into()
}

// --- Thoron's own version (ROADMAP P2.24) ------------------------------------------------------------------------

/// Why the build may not be released under its Thoron version: it has none, or it is not higher than the newest
/// release among `tags` (the tags of the repository; with none, it is at least 0.1.1). It may skip numbers.
pub fn thoron_version_problems(thoron: Option<&str>, tags: &[String]) -> Vec<String> {
    match thoron.filter(|t| !t.is_empty()) {
        None => vec!["chrome/VERSION has no THORON_VERSION: run thoron-release version thoron first".into()],
        Some(thoron) => version::check_next_thoron(thoron, version::latest_thoron(tags).as_deref()),
    }
}

// --- the source and the licences (ROADMAP L.2) -------------------------------------------------------------------

/// The build record, as thoron-build buildinfo writes it.
pub fn read_buildinfo(path: &Path) -> Result<Value, Error> {
    let name = name_of(path);
    let text = match py::read_text(path, true) {
        Ok(text) => text,
        Err(py::ReadError::Os(text)) => return Err(os_text(text, Some(path))),
        Err(py::ReadError::Decode(text)) => return refuse(format!("{name} is not JSON: {text}")),
    };
    match pyjson::loads(&text) {
        Ok(info @ Value::Map(_)) => Ok(info),
        Ok(_) => refuse(format!("{name} is not a build record")),
        Err(text) => refuse(format!("{name} is not JSON: {text}")),
    }
}

/// The tag a release of this Thoron version is made under.
pub fn release_tag(version: &str) -> String {
    format!("v{version}")
}

/// Why a build record does not name the source of the build. The GPL asks for the exact source of what is handed
/// out: the tag of this repository the build is released under, on a commit that holds all it was built from,
/// and Chromium's tag. `thoron` and `chromium` are what the build tree says, when known.
pub fn source_problems(info: &Value, thoron: Option<&str>, chromium: Option<&str>) -> Vec<String> {
    let mut out = Vec::new();
    let text = |key: &str| info.get(key).and_then(Value::as_str).filter(|t| !t.is_empty());
    match text("source_tag") {
        None => out.push(
            "no source tag (source_tag): set Thoron's version and write the record again with thoron-build \
             buildinfo"
                .to_string(),
        ),
        Some(tag) => {
            if let Some(thoron) = thoron.filter(|t| !t.is_empty()) {
                if tag != release_tag(thoron) {
                    out.push(format!(
                        "the source tag is {tag}, and the build is Thoron {thoron} ({})",
                        release_tag(thoron)
                    ));
                }
            }
        }
    }
    match text("chromium_tag") {
        None => out.push("no Chromium tag (chromium_tag)".into()),
        Some(tag) => {
            if let Some(chromium) = chromium.filter(|c| !c.is_empty()) {
                if tag != chromium {
                    out.push(format!(
                        "the Chromium tag is {tag}, and the build is made of Chromium {chromium}"
                    ));
                }
            }
        }
    }
    if !info.get("thoron_commit").and_then(Value::as_str).is_some_and(is_commit) {
        out.push("no commit (thoron_commit) for the source tag to stand on".into());
    }
    // `is not False`: only false itself is clean (0, which == False in Python, is not)
    if !matches!(info.get("thoron_dirty"), Some(Value::Bool(false))) {
        out.push(
            "the build was not made from a tree with nothing uncommitted (thoron_dirty): the source tag would not \
             hold what was built"
                .into(),
        );
    }
    out
}

/// Why a text is not the whole GNU General Public License version 3.
pub fn gpl_problems(text: &str) -> Vec<String> {
    let missing: Vec<String> = GPL_MARKS
        .iter()
        .filter(|mark| !text.contains(*mark))
        .map(|mark| py::repr(mark))
        .collect();
    if missing.is_empty() {
        Vec::new()
    } else {
        vec![format!(
            "not the whole GNU GPL version 3: it lacks {}",
            missing.join(", ")
        )]
    }
}

/// The texts of a licence bundle, by their names inside it, in the order they were read.
pub type Texts = Vec<(String, Vec<u8>)>;

/// What the licence bundle of a release holds, by the names inside it, and why it cannot be made. The GPL text is
/// the build tree's own, the one the browser shows at chrome://credits, so the bundle and the packages carry the
/// same text. Line ends are those of the repository, not of the checkout.
pub fn licence_texts(repo: &Path, src: &Path) -> Result<(Texts, Vec<String>), Error> {
    let mut texts: Texts = Vec::new();
    let mut problems = Vec::new();
    let gpl = src.join(GPL_TEXT);
    if gpl.is_file() {
        let data = read_bytes(&gpl)?;
        problems.extend(
            gpl_problems(&String::from_utf8_lossy(&data))
                .into_iter()
                .map(|p| format!("{GPL_TEXT} is {p}")),
        );
        texts.push((GPL_NAME.into(), data));
    } else {
        problems.push(format!(
            "the build tree has no {GPL_TEXT}: the browser and the release would go out without the text of the GPL"
        ));
    }
    for (name, rel) in LICENCE_FILES {
        let path = repo.join(rel);
        if path.is_file() {
            texts.push((name.into(), read_bytes(&path)?));
        } else {
            problems.push(format!("{rel} is not in the repository; the licence bundle holds it"));
        }
    }
    let texts = texts
        .into_iter()
        .map(|(name, data)| (name, replace_crlf(&data)))
        .collect();
    Ok((texts, problems))
}

fn replace_crlf(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len());
    let mut i = 0;
    while i < data.len() {
        if data[i] == b'\r' && data.get(i + 1) == Some(&b'\n') {
            i += 1;
            continue;
        }
        out.push(data[i]);
        i += 1;
    }
    out
}

// --- the portable package (ROADMAP P2.8) -------------------------------------------------------------------------

/// Why the build's browser folder, launcher and updater cannot become the portable package of this release, as
/// the portable tool judges them; empty when they can. Found before anything is packaged. `built_for`: the variant
/// the build record names; the package's `variant` file tells the launcher which processors the build runs on, so
/// it must be the build's own.
pub fn portable_problems(
    chrome_bin: &Path,
    version: &str,
    variant: &str,
    launcher: &Path,
    updater: &Path,
    built_for: Option<&Value>,
) -> Result<Vec<String>, Error> {
    let mut out = Vec::new();
    if !portable::VARIANTS.contains(&variant) {
        out.push(format!(
            "the variant {variant} has no portable package: its launcher knows {}",
            portable::VARIANTS.join(" and ")
        ));
    }
    out.extend(built_for_problem(variant, built_for));
    let parts = portable::parts_problems(launcher, updater, Some(variant)).map_err(|e| Error::Release(e.0))?;
    out.extend(
        parts
            .into_iter()
            .map(|p| format!("{p} (--launcher and --updater name them)")),
    );
    if !chrome_bin.is_dir() {
        out.push(format!(
            "the browser folder {} is not there (--chrome-bin names it)",
            name_of(chrome_bin)
        ));
        return Ok(out);
    }
    let found = (|| -> Result<Vec<String>, portable::PortableError> {
        let names = portable::files(chrome_bin)?;
        let mut found = portable::source_problems(&names, false);
        // said whatever else is wrong with the folder: the files of another version than the build's, each by
        // name and with what is done about it (a second version folder, the one folder when it is another
        // build's, a manifest that an out folder kept)
        found.extend(package_audit::other_versions(&names, version));
        Ok(found)
    })();
    match found {
        Ok(found) => out.extend(found),
        Err(e) => out.push(e.0),
    }
    Ok(out)
}

/// Why a build whose record names the variant `built_for` is not released as `variant`. A record that names none
/// is held to nothing.
fn built_for_problem(variant: &str, built_for: Option<&Value>) -> Option<String> {
    let built_for = built_for.filter(|v| **v != Value::Null)?;
    (built_for.as_str() != Some(variant)).then(|| {
        format!(
            "the build record says the build is for {}, and the release is for {variant}: the package would tell \
             its launcher the wrong processors",
            py_str(Some(built_for))
        )
    })
}

/// Why a Linux build is not released as `variant`, as `portable_problems` says it of a Windows build; empty when
/// it is. Found before anything is packaged. The variant must be one the Linux portable tool makes a package for,
/// and the build's own (`built_for`: the variant the build record names): the package's `variant` file tells the
/// launcher which processors the build needs, and the update manifest gives the variant's package to every copy
/// of that variant (ROADMAP P3.23). A Linux build's record always names its variant (thoron-build buildinfo), so
/// one that names none is a problem here: the build is not known to be the variant's. A Windows build's record
/// that names none is held to nothing, as before (`portable_problems`).
pub fn linux_variant_problems(variant: &str, built_for: Option<&Value>) -> Vec<String> {
    let mut out = Vec::new();
    if !portable_linux::VARIANTS.iter().any(|(known, _)| *known == variant) {
        let known: Vec<&str> = portable_linux::VARIANTS.iter().map(|(known, _)| *known).collect();
        out.push(format!(
            "the variant {variant} has no Linux portable package: its launcher knows {}",
            known.join(" and ")
        ));
    }
    if built_for.is_none_or(|named| *named == Value::Null) {
        out.push(format!(
            "the build record names no variant, so the build is not known to be for {variant}: thoron-build \
             buildinfo writes the variant of every Linux build"
        ));
    }
    out.extend(built_for_problem(variant, built_for));
    out
}

/// What a build's English strings (its en-US.pak) say against the product's name: they do not name Thoron where
/// Chromium names itself, or the About page names the wrong base. The same for a Windows and a Linux build.
fn strings_problems(strings: &[u8]) -> Vec<String> {
    let text = |s: &[u8]| py::repr(&String::from_utf8_lossy(s));
    let mut out: Vec<String> = BRANDED_STRINGS
        .iter()
        .filter(|s| !contains(strings, s))
        .map(|s| {
            format!(
                "en-US.pak lacks {}: the product is not named Thoron (run upstream's string step and \
                 thoron-identity)",
                text(s)
            )
        })
        .collect();
    out.extend(MISNAMED_BASE.iter().filter(|s| contains(strings, s)).map(|s| {
        format!(
            "en-US.pak holds {}: the About page must say 'Based on Chromium'",
            text(s)
        )
    }));
    out.extend(
        UNBRANDED_STRINGS
            .iter()
            .filter(|s| contains(strings, s))
            .map(|s| format!("en-US.pak holds {}: the product is still named Chromium", text(s))),
    );
    out
}

/// Why the file `name` of a build may not ship: it holds the public half of the updater's published test key,
/// which only a build for tests trusts. Anyone can sign an update for such a build.
fn test_key_problem(name: &str, data: &[u8]) -> Option<String> {
    contains(data, TEST_UPDATE_KEY).then(|| format!("{name} trusts the updater's test key: it is a build for tests"))
}

/// Why the build's browser may not ship: its English strings do not name Thoron, or it trusts the updater's test
/// key (a browser built for tests).
pub fn browser_problems(chrome_bin: &Path, version: &str) -> Vec<String> {
    let folder = chrome_bin.join(version);
    let mut pak = folder.join("Locales").join("en-US.pak");
    if !pak.is_file() {
        pak = folder.join("locales").join("en-US.pak");
    }
    let mut out = Vec::new();
    match fs::read(&pak) {
        Err(_) => out.push(format!(
            "{version}/Locales/en-US.pak cannot be read, so its product name cannot be checked"
        )),
        Ok(strings) => out.extend(strings_problems(&strings)),
    }
    for name in ["chrome.dll", "thoron.exe"] {
        let path = if name == "chrome.dll" {
            folder.join(name)
        } else {
            chrome_bin.join(name)
        };
        match fs::read(&path) {
            Ok(data) => out.extend(test_key_problem(name, &data)),
            Err(_) => out.push(format!("{name} cannot be read")),
        }
    }
    out
}

// --- the package of a Linux build ----------------------------------------------------------------------------------
//
// A Linux release ships the .deb the build wrote, and the portable .tar.xz and the update .zip that `prepare` makes
// from it (package.rs, add_linux_portable): the files the .deb installs under /opt/kuchisofts/thoron, the updater
// given to `prepare`, and texts this tool writes. So the checks below read the .deb and that updater, and what is
// made from them is not judged a second time.

/// Where a Linux package keeps the browser's English strings.
pub const LINUX_STRINGS: &str = "opt/kuchisofts/thoron/locales/en-US.pak";

/// Every file the .deb in the Linux build's out folder installs, with its bytes, for the checks of a Linux
/// release. The error is a line of the release's problems: a build with no package, with several, or with one
/// that cannot be read is never judged by what is left in the out folder. Neither is a package whose data archive
/// holds a path twice (directories aside): dpkg installs the last member of a path, a file or a link, and the
/// checks would read the first file.
pub fn linux_package_files(out: &Path) -> Result<Vec<(String, Vec<u8>)>, String> {
    let deb = match built_installer(out, "linux") {
        Ok(Some(deb)) => deb,
        Ok(None) => return Err("a Linux build has a .deb, and none is known for it".into()),
        Err(error) => return Err(error.text()),
    };
    let members = crate::elf_check::deb_members(&deb).map_err(|e| format!("{} cannot be read ({e})", name_of(&deb)))?;
    let path_of = |item: &thoron_common::tar::Header| crate::elf_check::lstrip_dot_slash(&item.name).to_string();
    // one path however the archive writes it: "./a//b" and "a/./b" are the file a/b
    let place_of = |item: &thoron_common::tar::Header| {
        let parts: Vec<&str> = item
            .name
            .split('/')
            .filter(|part| !part.is_empty() && *part != ".")
            .collect();
        parts.join("/")
    };
    let mut seen = BTreeSet::new();
    let twice: BTreeSet<String> = members
        .iter()
        .filter(|(item, _)| !item.is_dir())
        .map(|(item, _)| place_of(item))
        .filter(|path| !seen.insert(path.clone()))
        .collect();
    if let Some(first) = twice.first() {
        return Err(format!(
            "{} holds {} path(s) more than once (the first: {first}): dpkg installs the last member of a path, and \
             the checks read the first",
            name_of(&deb),
            twice.len()
        ));
    }
    Ok(members
        .into_iter()
        .filter(|(item, _)| item.is_file())
        .map(|(item, bytes)| (path_of(&item), bytes))
        .collect())
}

/// Why a Linux build's browser may not ship, as `browser_problems` says it of a Windows build: the package's
/// English strings do not name Thoron, or a file the package installs, or the updater the portable package adds
/// beside the program, trusts the updater's test key. Every file is looked at, not a list of programs.
pub fn linux_browser_problems(files: &[(String, Vec<u8>)], updater: &Path) -> Vec<String> {
    let mut out = Vec::new();
    match files.iter().find(|(name, _)| name == LINUX_STRINGS) {
        Some((_, strings)) => out.extend(strings_problems(strings)),
        None => out.push(format!(
            "{LINUX_STRINGS} is not in the package, so its product name cannot be checked"
        )),
    }
    out.extend(files.iter().filter_map(|(name, data)| test_key_problem(name, data)));
    match fs::read(updater) {
        Ok(data) => out.extend(test_key_problem(&name_of(updater), &data)),
        Err(_) => out.push(format!("{} cannot be read", name_of(updater))),
    }
    out
}

/// ROADMAP P2b.1 for a Linux build, as `programs_problems` is for a Windows build: every program and library the
/// package installs, and the updater the portable package adds, is built for the variant's processor and names
/// its loader (thoron-release elf-check). An updater that cannot be read is `linux_browser_problems`' to say.
pub fn linux_programs_problems(files: &[(String, Vec<u8>)], variant: &str, updater: &Path) -> Vec<String> {
    // the two x64 variants are one kind of program: they differ in the instructions, not in the file
    let kind = crate::elf_check::VARIANTS
        .iter()
        .map(|known| known.0)
        .find(|kind| variant.strip_prefix(kind).is_some_and(|rest| rest.starts_with('-')));
    let Some(kind) = kind else {
        return vec![format!("{variant} is no variant whose Linux programs can be checked")];
    };
    let (mut found, _) =
        crate::elf_check::check(files.iter().map(|(name, data)| (name.as_str(), data.as_slice())), kind);
    if let Ok(data) = fs::read(updater) {
        found.extend(crate::elf_check::problems_of(&name_of(updater), &data, kind));
    }
    found
}

/// Why a Linux release of `variant` may not follow the manifest `previous` (None: the channel's first manifest): the
/// repository's records do not know the release the manifest is of, and the evidence of the update is held against
/// them (`linux_update_check_problems`). `halted` is the manifest of a release that was halted, the one a halt
/// replaced on the channel (`--halted`), when this release is the fix.
///
/// Whatever variants it names, the manifest is of the newest release the records know below `preparing`. Of a later
/// one, the records of this checkout are behind, and what they say of the variant is too. Of an earlier one, it is
/// a halt, which has the content of the release it went back to, or a manifest that is not the channel's current
/// one. Only the manifest the halt replaced tells the two apart (`publish::manifest_problems` holds the halt to
/// it), so it is asked for, and it must be of the newest record and of its build. A release before the first that
/// has a record is none of them. The record of the manifest's own release must be of the same build. For a manifest
/// that names the variant, copies of its release would be offered this one, so the newest record up to that release
/// that names the variant must be that release's.
pub fn linux_update_problems(
    repo: &Path,
    preparing: Option<&str>,
    variant: &str,
    previous: Option<&Value>,
    halted: Option<&Value>,
) -> Vec<String> {
    let Some(previous) = previous else {
        return Vec::new();
    };
    let text = |data: &Value, name: &str| data.get(name).and_then(Value::as_str).unwrap_or("unknown").to_string();
    let (offered, build) = (text(previous, "thoron_version"), text(previous, "version"));
    let (offered, build) = (offered.as_str(), build.as_str());
    let key = |thoron: &str| version::thoron_key(thoron).ok();
    let of = key(offered);
    let newest = follow_up::newest_before(repo, preparing);
    let on_record = match &newest {
        Some(newest) => format!("the newest record of an earlier version is of Thoron {newest}"),
        None => "there is no record of an earlier version".to_string(),
    };
    // a version that cannot be read is above every record
    let has_record = of.is_none() || !follow_up::kinds_for(offered).is_empty();
    if has_record && (of.is_none() || newest.as_deref().and_then(key) < of) {
        return vec![format!(
            "the manifest before this one (--previous-manifest) is of Thoron {offered}, and {on_record}: the records \
             of this checkout are behind. Update the checkout and fetch the tags"
        )];
    }
    match (halted, &newest) {
        (None, Some(newest)) if of < key(newest) => {
            return vec![format!(
                "the manifest before this one (--previous-manifest) is of Thoron {offered}, and {on_record}. After a \
                 halt of Thoron {newest}, give the manifest the halt replaced with --halted; otherwise this is not \
                 the channel's current manifest"
            )];
        }
        (Some(halted), _) => {
            let (was, was_build) = (text(halted, "thoron_version"), text(halted, "version"));
            let Some(newest) = newest
                .as_deref()
                .filter(|newest| key(newest).is_some() && key(newest) == key(&was))
            else {
                return vec![format!(
                    "the release that was halted (--halted) is Thoron {was}, and {on_record}: a halt replaces the \
                     manifest of the newest release, so either the records of this checkout are behind (update it \
                     and fetch the tags) or --halted is not the manifest the halt replaced"
                )];
            };
            if let Some(record) = follow_up::read(repo, newest)
                .ok()
                .flatten()
                .filter(|record| record.build != was_build)
            {
                return vec![format!(
                    "the release that was halted (--halted) is build {was_build} of Thoron {was}, and {} is the \
                     record of build {}: one of the two is not of the release that was published",
                    follow_up::record_name(newest),
                    record.build
                )];
            }
        }
        _ => {}
    }
    if let Some(record) = follow_up::read(repo, offered)
        .ok()
        .flatten()
        .filter(|record| record.build != build)
    {
        return vec![format!(
            "the manifest before this one (--previous-manifest) is of build {build} of Thoron {offered}, and {} is \
             the record of build {}: one of the two is not of the release that was published",
            follow_up::record_name(offered),
            record.build
        )];
    }
    if previous.get("packages").and_then(|p| p.get(variant)).is_none() {
        return Vec::new();
    }
    let (named, _) = follow_up::releases_before_with(repo, preparing, variant);
    // a release above the manifest's was halted: its copies are not the ones this manifest speaks for
    let books = match named.iter().rev().find(|record| key(&record.thoron) <= of) {
        Some(newest) if of <= key(&newest.thoron) => return Vec::new(),
        None if halted.is_some() => "no record up to that release does".to_string(),
        None => "no record of an earlier version does".to_string(),
        Some(newest) if halted.is_some() => {
            format!(
                "the newest record up to that release that does is of Thoron {}",
                newest.thoron
            )
        }
        Some(newest) => format!("the newest record that does is of Thoron {}", newest.thoron),
    };
    vec![format!(
        "the manifest before this one (--previous-manifest) names {variant}, and {books}: copies of Thoron {offered} \
         would be offered this release, and which build they run is not known. Put the record of that release back \
         from the repository's history ({})",
        follow_up::record_name(offered)
    )]
}

/// The lines of a Linux update check's evidence, by what each starts with: `thoron-qa-linux
/// linux-browser-update-check --evidence` writes each once and in this order, and no other for a run that passed.
/// The evidence of an update from a release before and that of a build's own update have the same lines: the second
/// names this build on `From:` too, and its own package and program as the ones before (`Before`). The value of
/// `updater_sha256:` is `evidence_updater_problems`' to hold, as that of `binary_sha256:` is
/// `evidence_binary_problems`'.
const LINUX_UPDATE_HEADS: [&str; 10] = [
    "Linux update check (",
    "Copy:",
    "Variant:",
    "Build:",
    "From:",
    "binary_sha256:",
    "updater_sha256:",
    "previous_binary_sha256:",
    "Previous package:",
    "LINUX BROWSER UPDATE CHECK:",
];

/// What a halt changes of the evidence a Linux release is asked for (`linux_update_check_problems`), when this
/// release is the fix: the channel offers the release the halt went back to, and each release that was halted has
/// copies out too. Their evidence is that of the same check, for a portable copy (`--halted-update-check`) and for a
/// per-user install (`--halted-per-user-update-check`), one file of each for every release that was halted.
#[derive(Clone, Copy, Debug)]
pub struct AfterHalt<'a> {
    /// The Thoron version of the manifest before this one, which is the halt: the release it went back to.
    pub back_to: &'a str,
    pub portable: &'a [PathBuf],
    pub per_user: &'a [PathBuf],
}

/// Why it is not shown that copies of the release before update themselves to this build, `version`, on Linux
/// (THREAT_MODEL U14, ROADMAP P3.23): the evidence of `thoron-qa-linux linux-browser-update-check`, run from the last
/// release's package, for a portable copy (`portable`) and for a per-user install (`per_user`). An installed .deb
/// updates through apt.
///
/// What the release before was is read from the records of what the releases before owe
/// (`follow_up::releases_before_with`), which name the variants each was made for, its build and its programs:
/// never from an argument, which a person may give wrongly (the manifest of the Windows folder of a release that had
/// Linux too, an older manifest, or none). It is the newest of them that names the variant. A variant's first
/// release has nothing to update from, so evidence given for one says that a record is missing. The record of
/// `preparing` itself does not count. A record that cannot be read may be that release's, so it stops this one
/// whatever the evidence says.
///
/// After a halt (`halt`) there is more than one release before: the one the halt went back to, which is the newest
/// record up to it that names the variant and whose evidence `portable` and `per_user` then are, and every record
/// above it that names the variant, a release that was halted. A file of `halt` is of the release whose build it
/// started from (its line `From:`), and each of those releases needs one of each kind.
///
/// That the evidence ran this build's program is `evidence_binary_problems`' to say (ROADMAP Q.16).
pub fn linux_update_check_problems(
    repo: &Path,
    preparing: Option<&str>,
    variant: &str,
    version: &str,
    portable: Option<&Path>,
    per_user: Option<&Path>,
    halt: Option<&AfterHalt>,
) -> Vec<String> {
    let (named, unread) = follow_up::releases_before_with(repo, preparing, variant);
    let mut out: Vec<String> = unread
        .iter()
        .map(|record| format!("{record}, so whether {variant} had a release before this one is not known"))
        .collect();
    // the records are lowest first: those up to the release a halt went back to, then the ones that were halted
    let key = |thoron: &str| version::thoron_key(thoron).ok();
    let offered = match halt {
        Some(halt) => named.partition_point(|record| key(&record.thoron) <= key(halt.back_to)),
        None => named.len(),
    };
    let (offered, halted) = named.split_at(offered);
    match offered.last() {
        Some(before) => {
            for (option, copy, flag, evidence) in [
                ("--update-check", "portable", "", portable),
                ("--per-user-update-check", "per-user", " --per-user", per_user),
            ] {
                let Some(evidence) = evidence else {
                    out.push(format!(
                        "no {option}: {} names {variant}, so copies of Thoron {} would be offered this release. Run \
                         thoron-qa-linux linux-browser-update-check --archive <this build's portable .tar.xz> \
                         --previous <{}> --deb <the .deb of Thoron {}> --manifest-key <key file>{flag} --evidence \
                         <file> and give the file with {option}",
                        follow_up::record_name(&before.thoron),
                        before.thoron,
                        portable_linux::tar_name(&before.build, variant),
                        before.thoron
                    ));
                    continue;
                };
                let found = match report_text(evidence) {
                    Ok(text) => {
                        let before = Before::release(before, variant);
                        linux_update_evidence_problems(&text, option, copy, variant, version, &before)
                    }
                    Err(class) => vec![format!("could not be read ({class})")],
                };
                let name = name_of(evidence);
                out.extend(found.into_iter().map(|problem| format!("{option} {name} {problem}")));
            }
        }
        None if out.is_empty() && (portable.is_some() || per_user.is_some()) => out.push(match halt {
            None => format!(
                "evidence of an update is given with --update-check or --per-user-update-check, but no record names \
                 {variant}: these two are of an update from a release before (--previous), and the records of this \
                 checkout know none. Update the checkout and fetch the tags, or leave the two out of the variant's \
                 first release; the evidence of the build's own update goes with --own-update-check and \
                 --own-per-user-update-check"
            ),
            Some(halt) => format!(
                "evidence of an update is given with --update-check or --per-user-update-check, but no record up to \
                 Thoron {} names {variant}: after a halt these two are of the update from the release the halt went \
                 back to, which had no copy of this variant. Give the evidence of the update from a release that was \
                 halted with --halted-update-check and --halted-per-user-update-check",
                halt.back_to
            ),
        }),
        None => {}
    }
    let Some(halt) = halt else {
        return out;
    };
    let known = match halted {
        [] => format!("none of them names {variant}"),
        halted => halted
            .iter()
            .map(|record| format!("Thoron {} is build {}", record.thoron, record.build))
            .collect::<Vec<_>>()
            .join(", "),
    };
    for (option, copy, flag, files) in [
        ("--halted-update-check", "portable", "", halt.portable),
        (
            "--halted-per-user-update-check",
            "per-user",
            " --per-user",
            halt.per_user,
        ),
    ] {
        // the files of each release that was halted, each with its text
        let mut given: Vec<Vec<(String, String)>> = vec![Vec::new(); halted.len()];
        for file in files {
            let name = name_of(file);
            let text = match report_text(file) {
                Ok(text) => text,
                Err(class) => {
                    out.push(format!("{option} {name} could not be read ({class})"));
                    continue;
                }
            };
            let mut from = text.lines().filter_map(|line| line.strip_prefix("From: "));
            let (Some(build), None) = (from.next(), from.next()) else {
                out.push(format!(
                    "{option} {name} has not one line \"From: \", so the release it started from is not known"
                ));
                continue;
            };
            match halted.iter().position(|record| record.build == build) {
                Some(at) => given[at].push((name, text.clone())),
                None => out.push(format!(
                    "{option} {name} started from build {build}, which is of no release that was halted ({known})"
                )),
            }
        }
        for (record, given) in halted.iter().zip(given) {
            match given.as_slice() {
                [] => out.push(format!(
                    "no {option} for Thoron {}: {} names {variant}, so the copies that took Thoron {} before it was \
                     halted would be offered this release. Run thoron-qa-linux linux-browser-update-check --archive \
                     <this build's portable .tar.xz> --previous <{}> --deb <the .deb of Thoron {}> --manifest-key \
                     <key file>{flag} --evidence <file> and give the file with {option}",
                    record.thoron,
                    follow_up::record_name(&record.thoron),
                    record.thoron,
                    portable_linux::tar_name(&record.build, variant),
                    record.thoron
                )),
                [(name, text)] => out.extend(
                    linux_update_evidence_problems(
                        text,
                        option,
                        copy,
                        variant,
                        version,
                        &Before::release(record, variant),
                    )
                    .into_iter()
                    .map(|problem| format!("{option} {name} {problem}")),
                ),
                files => out.push(format!(
                    "{option} is given {} times for Thoron {} ({}): one run is its evidence",
                    files.len(),
                    record.thoron,
                    files
                        .iter()
                        .map(|(name, _)| name.as_str())
                        .collect::<Vec<_>>()
                        .join(", ")
                )),
            }
        }
    }
    out
}

/// Why it is not shown that this build, `version`, updates itself on Linux (THREAT_MODEL U14, ROADMAP P3.23): the
/// evidence of `thoron-qa-linux linux-browser-update-check`, run on the build's own package without `--previous`,
/// for a portable copy (`portable`) and for a per-user install (`per_user`).
///
/// In an update from the release before, the copy that looks for a release and downloads it is that release's.
/// That this build can do so itself is shown in its own update alone, and no update repairs a release that cannot
/// take one. So every Linux release is asked, a variant's first one too, and every variant: the check does not run
/// on an ARM64 package yet, and a Linux ARM64 release waits for that.
///
/// `binary` is the build's program (`build_binary`), None when it could not be read: `prepare` then refuses the
/// release with `build_binary`'s own line, and the files are held by their other lines.
pub fn linux_own_update_check_problems(
    variant: &str,
    version: &str,
    binary: Option<&str>,
    portable: Option<&Path>,
    per_user: Option<&Path>,
) -> Vec<String> {
    let before = Before::itself(version, variant, binary);
    let mut out = Vec::new();
    for (option, copy, flag, evidence) in [
        ("--own-update-check", "portable", "", portable),
        ("--own-per-user-update-check", "per-user", " --per-user", per_user),
    ] {
        let Some(evidence) = evidence else {
            out.push(format!(
                "no {option}: no other check shows that this build finds a release, downloads it and installs it by \
                 itself, and no update repairs a release that cannot. Run thoron-qa-linux linux-browser-update-check \
                 --archive <this build's portable .tar.xz> --deb <this build's .deb> --manifest-key <key file>{flag} \
                 --evidence <file>, without --previous, and give the file with {option}"
            ));
            continue;
        };
        let found = match report_text(evidence) {
            Ok(text) => linux_update_evidence_problems(&text, option, copy, variant, version, &before),
            Err(class) => vec![format!("could not be read ({class})")],
        };
        let name = name_of(evidence);
        out.extend(found.into_iter().map(|problem| format!("{option} {name} {problem}")));
    }
    out
}

/// What an update check's evidence must say of the copy before it was updated: its lines by their heads, each with
/// its value and what that is, for a problem's text; and why a line cannot be held at all.
struct Before {
    lines: Vec<(&'static str, String, String)>,
    unheld: Option<String>,
}

impl Before {
    /// A copy of a release before, which the record `release` names, of `variant`.
    fn release(release: &follow_up::Record, variant: &str) -> Before {
        let record = follow_up::record_name(&release.thoron);
        let mut lines = vec![
            (
                "From: ",
                release.build.clone(),
                format!("the build of Thoron {}, {record}", release.thoron),
            ),
            (
                "Previous package: ",
                portable_linux::tar_name(&release.build, variant),
                format!("the portable package of Thoron {}", release.thoron),
            ),
        ];
        let unheld = match release.binaries.get(variant) {
            Some(program) => {
                lines.push((
                    "previous_binary_sha256: ",
                    program.clone(),
                    format!("the program of Thoron {}, {record}", release.thoron),
                ));
                None
            }
            None => Some(format!(
                "cannot be held against Thoron {}: {record} names no program of {variant} (binaries)",
                release.thoron
            )),
        };
        Before { lines, unheld }
    }

    /// The copy of a build's own update, which is the build itself: `version`, of `variant`, with the program
    /// `binary` (None: it could not be read).
    fn itself(version: &str, variant: &str, binary: Option<&str>) -> Before {
        let mut lines = vec![
            (
                "From: ",
                version.to_string(),
                "this build: in a build's own update the copy is the build itself, run without --previous".to_string(),
            ),
            (
                "Previous package: ",
                portable_linux::tar_name(version, variant),
                "this build's own portable package".to_string(),
            ),
        ];
        if let Some(binary) = binary {
            lines.push((
                "previous_binary_sha256: ",
                binary.to_string(),
                "this build's own program".to_string(),
            ));
        }
        Before { lines, unheld: None }
    }
}

/// Why the text of one evidence is not that of a run that passed, for the `copy` its `option` is for, from the copy
/// `before` to `version`: it is what the check writes for that run and nothing else. A head counts at the start of
/// a line only: the text of a problem may hold one. `report_text` gives a report with Windows line ends the same
/// lines.
fn linux_update_evidence_problems(
    text: &str,
    option: &str,
    copy: &str,
    variant: &str,
    version: &str,
    before: &Before,
) -> Vec<String> {
    const PASSED: &str = "LINUX BROWSER UPDATE CHECK: PASSED";
    const FAILED: &str = "LINUX BROWSER UPDATE CHECK: FAILED";
    let mut out = Vec::new();
    for head in LINUX_UPDATE_HEADS {
        let what = match text.lines().filter(|line| line.starts_with(head)).count() {
            0 => "no line",
            1 => continue,
            _ => "more than one line",
        };
        out.push(format!("has {what} \"{head}\", so it is not the evidence of one run"));
    }
    let mut lines = vec![
        (
            "Linux update check (",
            "thoron-qa-linux linux-browser-update-check)".to_string(),
            "the check that writes it".to_string(),
        ),
        ("Copy: ", copy.to_string(), format!("the copy {option} is for")),
        ("Variant: ", variant.to_string(), "--variant".to_string()),
        ("Build: ", version.to_string(), "this build".to_string()),
    ];
    lines.extend(before.lines.iter().cloned());
    out.extend(before.unheld.clone());
    for (head, value, what) in lines {
        let wanted = format!("{head}{value}");
        // one that is missing or there twice is said above
        let mut there = text.lines().filter(|line| line.starts_with(head.trim_end()));
        if let (Some(line), None) = (there.next(), there.next()) {
            if line != wanted {
                out.push(format!("says \"{line}\", not \"{wanted}\" ({what})"));
            }
        }
    }
    if text.lines().last() != Some(PASSED) {
        out.push(match text.lines().find(|line| line.starts_with(FAILED)) {
            Some(line) => format!("is of a check that failed (\"{line}\")"),
            None => format!("does not end with \"{PASSED}\": the check did not pass"),
        });
    }
    // each head is there once with its value, and the verdict is the last line: what is left is what else is there
    if out.is_empty() {
        let head_of = |line: &str| LINUX_UPDATE_HEADS.iter().position(|head| line.starts_with(head));
        if let Some(line) = text.lines().find(|line| head_of(line).is_none()) {
            out.push(format!(
                "has a line the check does not write when it passes (\"{line}\")"
            ));
        } else if !text.lines().map(head_of).is_sorted() {
            out.push("has its lines in another order than the check writes them".into());
        } else if !text.ends_with('\n') {
            out.push("ends in the middle of a line: it is not the whole file the check wrote".into());
        }
    }
    out
}

/// The checks of a Linux build's package before anything is made from it, each problem with the gate it is of,
/// as a Windows build's are named: the list of files (`package`, the audit `preflight` runs on a Windows
/// installer's archive), the product's name and the test key (`browser`), the processor (`programs`).
pub fn linux_build_problems(out: &Path, variant: &str, updater: &Path) -> Vec<(&'static str, String)> {
    let files = match linux_package_files(out) {
        Ok(files) => files,
        Err(line) => return vec![("package", line)],
    };
    let names: Vec<&str> = files.iter().map(|(name, _)| name.as_str()).collect();
    let of = |gate: &'static str, found: Vec<String>| found.into_iter().map(move |problem| (gate, problem));
    of("package", package_audit::audit(&names, "linux"))
        .chain(of("browser", linux_browser_problems(&files, updater)))
        .chain(of("programs", linux_programs_problems(&files, variant, updater)))
        .collect()
}

/// ROADMAP P2b.1: every program and library of the browser folder, and the launcher and updater the portable
/// package adds, are built for the variant's processor and load nothing a clean Windows lacks (thoron-release
/// pe-check).
pub fn programs_problems(chrome_bin: &Path, variant: &str, extras: &[PathBuf]) -> Result<Vec<String>, Error> {
    let system32 = std::env::var_os("SystemRoot")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\Windows"))
        .join("System32");
    let checked = pe_check::check_folder(chrome_bin, variant, &pe_check::system_names(Some(&system32)))
        .and_then(|(found, _)| pe_check::machine_of(variant).map(|want| (found, want)));
    let (mut found, want) = match checked {
        Ok(checked) => checked,
        Err(e) => return Ok(vec![e.0]),
    };
    for path in extras {
        if !path.is_file() {
            continue;
        }
        let data = read_bytes(path)?;
        found.extend(pe_check::mitigation_problems(&name_of(path), &data));
        let machine = match pe_check::file_machine(&data) {
            Ok(machine) => machine,
            Err(e) => {
                found.push(format!(
                    "{}: not a PE file this check can read ({})",
                    name_of(path),
                    e.0
                ));
                continue;
            }
        };
        if machine != want {
            found.push(format!(
                "{}: built for {}, not {}",
                name_of(path),
                pe_check::machine_name(machine),
                pe_check::machine_name(want)
            ));
        }
    }
    Ok(found)
}

/// Why a ThoronSetup.exe may not ship: not a program, or the build for tests (its switches or the test key in it).
pub fn setup_problems(path: &Path) -> Vec<String> {
    let name = name_of(path);
    let Ok(data) = fs::read(path) else {
        return vec![format!("{name} cannot be read")];
    };
    let mut out = Vec::new();
    if !data.starts_with(b"MZ") {
        out.push(format!("{name} is not a Windows program"));
    }
    out.extend(
        SETUP_TEST_MARKS
            .iter()
            .filter(|mark| contains(&data, mark))
            .map(|mark| {
                format!(
                    "{name} holds {}: it is the build for tests",
                    py::repr(&String::from_utf8_lossy(mark))
                )
            }),
    );
    out
}

// --- credits (ROADMAP L.3) ---------------------------------------------------------------------------------------

/// A saved list of upstream's contributors, as GitHub gives it (thoron-credits --from-json).
pub fn read_contributors(path: &Path) -> Result<Vec<Value>, Error> {
    let name = name_of(path);
    let text = match py::read_text(path, true) {
        Ok(text) => text,
        Err(py::ReadError::Os(text)) => return Err(os_text(text, Some(path))),
        Err(py::ReadError::Decode(text)) => return refuse(format!("{name} is not JSON: {text}")),
    };
    let people = pyjson::loads(&text).map_err(|text| Error::Release(format!("{name} is not JSON: {text}")))?;
    match &people {
        Value::List(items) if !items.is_empty() && items.iter().all(|p| matches!(p, Value::Map(_))) => {
            Ok(items.clone())
        }
        _ => refuse(format!("{name} is not a list of contributors")),
    }
}

/// The upstream contributors as GitHub lists them: from a saved list, or asked now with gh. Asking only
/// reads; nothing is written there.
pub fn upstream_contributors(saved: Option<&Path>, hooks: &Hooks) -> Result<Vec<Value>, Error> {
    if let Some(saved) = saved {
        return read_contributors(saved);
    }
    (hooks.fetch_contributors)(UPSTREAM_REPO).map_err(|class| {
        Error::Release(format!(
            "the contributors of {UPSTREAM_REPO} could not be read from GitHub with gh ({class}); --contributors \
             takes a saved list instead"
        ))
    })
}

fn repo_text(path: &Path) -> Result<Option<String>, Error> {
    if !path.is_file() {
        return Ok(None);
    }
    Ok(Some(read_text(path, false)?.replace("\r\n", "\n")))
}

/// Why CREDITS.md and NOTICE of the tree are not current; nothing is rewritten here. The list of upstream's
/// contributors is made again from `people` and must be the one in CREDITS.md. Every origin the patch licence
/// inventory names must be credited in CREDITS.md, and every licence it lists named in NOTICE.
pub fn credits_problems(repo: &Path, people: &[Value]) -> Result<Vec<String>, Error> {
    let credits_md = repo_text(&repo.join("CREDITS.md"))?;
    let notice = repo_text(&repo.join("NOTICE"))?;
    let inventory = repo_text(&repo.join(PATCH_INVENTORY))?;
    let mut out: Vec<String> = [
        ("CREDITS.md", &credits_md),
        ("NOTICE", &notice),
        (PATCH_INVENTORY, &inventory),
    ]
    .iter()
    .filter(|(_, text)| text.is_none())
    .map(|(name, _)| format!("{name} is not in the repository"))
    .collect();
    let rows = thoron_legal::licenses::read_table(inventory.as_deref().unwrap_or(""));
    if inventory.is_some() && rows.is_empty() {
        out.push(format!("{PATCH_INVENTORY} lists no patch"));
    }
    if let Some(credits_md) = &credits_md {
        let made = thoron_credits::render_contributors(people)
            .and_then(|body| {
                let text = pyjson::Text::from(credits_md.as_str());
                thoron_credits::replace_section(&text, &body, thoron_credits::START, thoron_credits::END)
            })
            .map(|made| made.to_string_lossy());
        match made {
            Ok(made) => {
                if &made != credits_md {
                    out.push(
                        "CREDITS.md: the list of upstream contributors is out of date: run thoron-credits and \
                         commit the result"
                            .into(),
                    );
                }
            }
            Err(e) => out.push(format!("CREDITS.md: {}", e.message)),
        }
        let origins: BTreeSet<String> = rows
            .iter()
            .flat_map(|row| thoron_legal::licenses::origin_names(&row.origin))
            .collect();
        let lower = credits_md.to_lowercase();
        out.extend(
            origins
                .into_iter()
                .filter(|name| !lower.contains(&name.to_lowercase()))
                .map(|name| format!("CREDITS.md does not credit {name}, an origin in {PATCH_INVENTORY}")),
        );
    }
    if let Some(notice) = &notice {
        let licences: BTreeSet<String> = rows
            .iter()
            .flat_map(|row| {
                row.license
                    .split(" AND ")
                    .map(|p| py::strip(p).to_string())
                    .collect::<Vec<_>>()
            })
            .collect();
        out.extend(
            licences
                .into_iter()
                .filter(|licence| !notice.contains(licence.as_str()))
                .map(|licence| format!("NOTICE does not name the licence {licence}, which {PATCH_INVENTORY} lists")),
        );
    }
    Ok(out)
}

/// Why the patch licence records forbid a release (ROADMAP L.1): they disagree, or a patch whose author publishes
/// no licence is still in the series.
pub fn licence_record_problems(repo: &Path) -> Vec<String> {
    match thoron_legal::unlicensed::check(repo, None, true) {
        Ok((_, found)) => found,
        Err(text) => {
            let class = if text.contains("codec can't decode") {
                "UnicodeDecodeError"
            } else {
                "OSError"
            };
            vec![format!("the licence records could not be read ({class})")]
        }
    }
}

// --- the QA checks' evidence (ROADMAP Q.3, Q.4, S.5, S.10, THREAT_MODEL U14) --------------------------------------

/// Why the release's benchmark forbids it (ROADMAP Q.3): it is missing, or a measure regressed against the
/// baseline of the build's system and docs/perf/EXPLAINED.md does not explain it for this version. A Linux build
/// is compared with a baseline measured on Linux; until the first Linux build's benchmark is kept as that
/// baseline there is nothing to compare with, and the problem says how it is made. A baseline that cannot judge
/// every measure (`perf_gate::baseline_problems`) forbids it too.
pub fn performance_problems(
    repo: &Path,
    bench: Option<&Path>,
    thoron: Option<&str>,
    system: crate::perf_gate::System,
) -> Result<Vec<String>, Error> {
    use crate::perf_gate;
    let Some(bench) = bench else {
        return Ok(vec![
            "no benchmark of this build: run thoron-qa bench --series 3 on it and give --bench".into(),
        ]);
    };
    let kept = system.baseline();
    if system == perf_gate::System::Linux && !repo.join(kept).exists() {
        return Ok(vec![format!(
            "{kept} is not there: no Linux build has a baseline yet. Keep the first Linux build's benchmark \
             (thoron-qa bench --series 3, measured on Linux) under that name; this one and the ones after it \
             are then compared with it"
        )]);
    }
    let load = |path: &Path| -> Result<Value, &'static str> {
        let text = crate::py::read_text(path, false).map_err(|e| match e {
            crate::py::ReadError::Os(text) => class_of(&text),
            crate::py::ReadError::Decode(_) => "UnicodeDecodeError",
        })?;
        pyjson::loads(&text).map_err(|_| "JSONDecodeError")
    };
    let loaded = load(&repo.join(kept)).and_then(|baseline| load(bench).map(|results| (baseline, results)));
    let (baseline, results) = match loaded {
        Ok(loaded) => loaded,
        Err(class) => return Ok(vec![format!("the benchmark or {kept} could not be read ({class})")]),
    };
    let explained = repo_text(&repo.join(perf_gate::EXPLAINED))?.unwrap_or_default();
    // a traceback in Python
    let found =
        perf_gate::problems(&baseline, &results, thoron.unwrap_or("None"), &explained, system).map_err(Error::Crash)?;
    // what the baseline cannot judge is said first: the rest was compared with it
    let mut out = perf_gate::baseline_problems(&baseline, kept).map_err(Error::Crash)?;
    out.extend(found);
    Ok(out)
}

/// The benchmark gate of one build (ROADMAP Q.3): `performance_problems`, and the result must be of this build.
/// `thoron-qa bench` writes the build it measured into `version`, read from the browser's own folder or from its
/// program's file version. A result of another build, or one that names none (its `browser` is a label a person
/// gives, not a build), is not evidence of this one. A result that names no build (a benchmark made on Linux of an
/// installed `.deb` or an out folder) is this build's when it names `binary`, the build's own binary (ROADMAP Q.16);
/// a result whose binary is another one is refused by `evidence_binary_problems`, not here.
pub fn benchmark_problems(
    repo: &Path,
    bench: &Path,
    thoron: Option<&str>,
    build: &str,
    binary: Option<&str>,
    system: crate::perf_gate::System,
) -> Result<Vec<String>, Error> {
    let mut out = performance_problems(repo, Some(bench), thoron, system)?;
    // a result that cannot be read is said above
    let results = crate::py::read_text(bench, false)
        .ok()
        .and_then(|text| pyjson::loads(&text).ok())
        .filter(Value::is_map);
    if let Some(results) = results {
        let named = results
            .get("version")
            .and_then(Value::as_str)
            .map(py::strip)
            .filter(|v| !v.is_empty());
        match named {
            Some(found) if found == build => {}
            Some(found) => out.push(format!("the benchmark is of build {found}, not {build}")),
            None if binary.is_some_and(follow_up::is_sha256)
                && results.get(BINARY_FIELD).and_then(Value::as_str) == binary => {}
            None => out.push(format!(
                "the benchmark names no build (its \"version\" is empty): measure build {build} with this release's \
                 thoron-qa bench, which writes the build it measured"
            )),
        }
    }
    Ok(out)
}

/// The page-load gate of one build (ROADMAP Q.11), which follows a release: why its run is refused, or the line
/// its record keeps. The run (`thoron-qa-browser page-load run --json`) must name this build, be replayed from the
/// recording, have measured every page of the run of the release before (`docs/perf/page-load-baseline.json`), and
/// its pages must not load more than 5 % slower, unless docs/perf/EXPLAINED.md explains that for this version.
///
/// `before` is the release the kept run has to be of, its version and its build
/// (`follow_up::page_load_before`): a run kept of any other build, of this release itself or of none is refused,
/// so a release is never compared with itself or with a run that was left behind.
pub fn page_load_evidence(
    repo: &Path,
    run: &Path,
    thoron: &str,
    build: &str,
    before: Option<(&str, &str)>,
) -> Result<Result<String, Vec<String>>, Error> {
    use crate::{page_load_gate, perf_gate};
    let load = |path: &Path| -> Result<Value, &'static str> {
        let text = crate::py::read_text(path, false).map_err(|e| match e {
            crate::py::ReadError::Os(text) => class_of(&text),
            crate::py::ReadError::Decode(_) => "UnicodeDecodeError",
        })?;
        pyjson::loads(&text).map_err(|_| "JSONDecodeError")
    };
    let kept = page_load_gate::BASELINE;
    let baseline = match load(&repo.join(kept)) {
        Ok(baseline) => baseline,
        Err("FileNotFoundError") => {
            return Ok(Err(vec![format!(
                "{kept} is not there: the run of the release before, which this one is compared with"
            )]))
        }
        Err(class) => return Ok(Err(vec![format!("{kept} could not be read ({class})")])),
    };
    let results = match load(run) {
        Ok(results) => results,
        Err(class) => return Ok(Err(vec![format!("the page-load run could not be read ({class})")])),
    };
    let mut problems = match page_load_gate::build(&results) {
        Some(found) if found == build => Vec::new(),
        Some(found) => vec![format!(
            "the page-load run is of build {found}, not {build} (the first browser of the run is the one that is \
             read: the release's own goes first)"
        )],
        None => vec![format!(
            "the page-load run names no build (its first browser has no \"version\"): measure build {build} with this \
             release's thoron-qa-browser page-load run, which writes the build it measured"
        )],
    };
    match (before, page_load_gate::build(&baseline)) {
        (None, _) => problems.push(format!(
            "no release before Thoron {thoron} has a follow-up record whose page loads stand: there is no run to \
             compare this one with"
        )),
        (Some((_, wanted)), Some(found)) if found == wanted => {}
        // a run of this release in the kept file would be compared with itself, and pass
        (Some((earlier, wanted)), Some(found)) if found == build => problems.push(format!(
            "{kept} is a run of build {build} itself: it has to be the run of Thoron {earlier}, build {wanted}"
        )),
        (Some((earlier, wanted)), Some(found)) => problems.push(format!(
            "{kept} is a run of build {found}: it has to be the run of Thoron {earlier}, build {wanted}, the \
             newest release before this one whose page loads did not fail"
        )),
        (Some((earlier, wanted)), None) => problems.push(format!(
            "{kept} names no build (its first browser has no \"version\"): it has to be the run of Thoron \
             {earlier}, build {wanted}, made with thoron-qa-browser page-load run"
        )),
    }
    let explained = repo_text(&repo.join(perf_gate::EXPLAINED))?.unwrap_or_default();
    problems.extend(page_load_gate::problems(&baseline, &results, thoron, &explained));
    Ok(if problems.is_empty() {
        Ok(page_load_gate::summary(&baseline, &results))
    } else {
        Err(problems)
    })
}

/// The file an evidence option names: as given, or inside the repository when it is no file as given.
pub fn evidence_file(repo: &Path, path: &Path) -> PathBuf {
    if path.is_absolute() || path.is_file() {
        path.to_path_buf()
    } else {
        repo.join(path)
    }
}

/// Why a before-and-after speed report is not this release's (ROADMAP Q.9). `thoron-qa-browser update-perf` begins
/// its report with `# <after> against <before> (ROADMAP Q.9), <date>`: the report must begin so, and `<after>` must
/// name the release's Thoron version (`--after-label "Thoron 0.1.10"`). It must also hold the three online suites:
/// the `comparison.json` update-perf writes beside it lists each of them (`online_suites_problem`).
/// A report that cannot be read is `read_perf_report`'s to say.
pub fn perf_report_problems(repo: &Path, path: &Path, thoron: &str) -> Vec<String> {
    static TITLE: OnceLock<Regex> = OnceLock::new();
    let file = evidence_file(repo, path);
    let Ok(text) = crate::py::read_text(&file, true) else {
        return Vec::new();
    };
    let first = py::splitlines(&text)
        .into_iter()
        .map(py::strip)
        .find(|line| !line.is_empty())
        .unwrap_or_default();
    let name = name_of(&file);
    let mut problems = Vec::new();
    match search(&TITLE, r"^# (.+?) against .+$", first) {
        None => problems.push(format!(
            "{name} does not begin as thoron-qa-browser update-perf begins a report (# <after> against <before> \
             ...), so the release it measures is not known"
        )),
        Some(found) if !names_version(&found[1], thoron) => problems.push(format!(
            "{name} measures {}, not Thoron {thoron}: its title must name the release (thoron-qa-browser update-perf \
             --after-label \"Thoron {thoron}\")",
            py::repr(&found[1])
        )),
        Some(_) => {}
    }
    if let Some(problem) = online_suites_problem(&file) {
        problems.push(problem);
    }
    problems
}

/// The online suites a release's speed report must hold: the key `thoron-qa-browser update-perf` gives each in
/// `comparison.json`, and its name there (`ONLINE_METRICS` in `crates/qa-browser/src/update_perf.rs`). A suite
/// that gave no score is left out of that list, so each is asked for by name.
const ONLINE_SUITES: [(&str, &str); 3] = [
    ("speedometer3", "Speedometer 3.0"),
    ("jetstream2", "JetStream 2.1"),
    ("motionmark", "MotionMark 1.3.1"),
];

/// Why a speed report does not show all of its online suites: the `comparison.json` update-perf writes beside it is
/// not there or cannot be read, or its `online` list lacks one of `ONLINE_SUITES`. None when all three are there.
fn online_suites_problem(file: &Path) -> Option<String> {
    let name = name_of(file);
    let stem = file
        .file_stem()
        .map(|stem| stem.to_string_lossy().into_owned())
        .unwrap_or_default();
    let shown = format!("{stem}/comparison.json");
    let json = file
        .parent()
        .unwrap_or_else(|| Path::new("."))
        .join(&stem)
        .join("comparison.json");
    if !json.is_file() {
        return Some(format!(
            "{name}: {shown} is not beside the report, so its online suites are not known; keep the report's folder \
             with it, as thoron-qa-browser update-perf writes them"
        ));
    }
    let Some(value) = crate::py::read_text(&json, true)
        .ok()
        .and_then(|text| pyjson::loads(&text).ok())
    else {
        return Some(format!(
            "{name}: {shown} cannot be read, so whether the online suites were measured is not known"
        ));
    };
    let listed: Vec<&str> = value
        .get("online")
        .and_then(Value::as_list)
        .unwrap_or_default()
        .iter()
        .filter_map(|suite| suite.get("key").and_then(Value::as_str))
        .collect();
    let missing: Vec<&str> = ONLINE_SUITES
        .iter()
        .filter(|(key, _)| !listed.contains(key))
        .map(|(_, suite)| *suite)
        .collect();
    let what = match missing.len() {
        0 => return None,
        n if n == ONLINE_SUITES.len() => "lists no online suites".to_string(),
        _ => format!("lacks {}", missing.join(" and ")),
    };
    Some(format!(
        "{name}: {shown} {what}; a release's speed report needs Speedometer 3.0, JetStream 2.1 and MotionMark 1.3.1: \
         run thoron-qa-browser update-perf again, without --offline-only"
    ))
}

// --- the binary each evidence ran (ROADMAP Q.16) -----------------------------------------------------------------

/// The name of the field a JSON report names its binary in, and the head of the line a text report names it on
/// (`thoron-qa`'s `binary::FIELD`, which every evidence tool writes).
pub const BINARY_FIELD: &str = "binary_sha256";

/// The SHA-256 of the browser binary a report says it ran: its top-level `binary_sha256` when it is a JSON object,
/// else its line `binary_sha256: <hex>`. None when it names none, or names something that is no SHA-256 (64
/// digits of lower-case hex): a report of a tool older than Q.16, or one whose tool could not read the binary. A
/// text report with more than one such line names none either (`binary_lines`).
pub fn evidence_binary(text: &str) -> Option<String> {
    static LINE: OnceLock<Regex> = OnceLock::new();
    let named = match pyjson::loads(text) {
        Ok(data @ Value::Map(_)) => data.get(BINARY_FIELD).and_then(Value::as_str).map(str::to_string),
        _ if binary_lines(text) > 1 => None,
        _ => search(&LINE, r"(?m)^binary_sha256: (\S*)\r?$", text).map(|c| c[1].to_string()),
    };
    named.filter(|hash| follow_up::is_sha256(hash))
}

/// How many lines of a text report start with `binary_sha256:`. The sandbox-check and AppArmor evidence put the
/// text they captured from the browser or the machine above their own line, so a second one may be that text's
/// and not the tool's: such a report says nothing sure of its binary.
fn binary_lines(text: &str) -> usize {
    text.lines().filter(|line| line.starts_with("binary_sha256:")).count()
}

/// Why evidence is not of this build's binary. One build number serves a release, so a build that is made again
/// after a fix keeps its number, and a report that names the number may be of the build before: each evidence file
/// must name the SHA-256 of the binary it ran, and that must be `binary`, the build's own (`build_binary`). On
/// Windows the one that ships is the signed copy in Chrome-bin, which signing makes another file than the out
/// dir's: `unsigned` is the SHA-256 of the out dir's chrome.dll (`out_dir_binary`), to say so when the evidence
/// ran that copy. A file that is not there or cannot be read is its own gate's to say.
pub fn evidence_binary_problems(
    binary: &str,
    unsigned: Option<&str>,
    evidence: &[(&str, Option<&Path>)],
) -> Vec<String> {
    evidence
        .iter()
        .filter_map(|(option, path)| {
            let path = (*path)?;
            let text = py::read_text(path, false).ok()?;
            let name = name_of(path);
            if !text.trim_start().starts_with('{') && binary_lines(&text) > 1 {
                return Some(format!(
                    "{option} {name} has more than one {BINARY_FIELD} line (one may be the text it captured), so the \
                     binary it ran cannot be told: run it again on this build"
                ));
            }
            match evidence_binary(&text) {
                Some(found) if found == binary => None,
                Some(found) if Some(found.as_str()) == unsigned => Some(format!(
                    "{option} {name} ran the out dir's unsigned copy of the browser (its {BINARY_FIELD} is the out \
                     dir's chrome.dll, not the signed one that ships): run it again on <out>\\Chrome-bin\\thoron.exe"
                )),
                Some(_) => Some(format!(
                    "{option} {name} was taken on another build (its {BINARY_FIELD} is not this build's): run it \
                     again on this build (on Windows, on the Chrome-bin copy that ships, not the out dir's)"
                )),
                None => Some(format!(
                    "{option} {name} names no {BINARY_FIELD} of the browser binary it ran (a tool older than ROADMAP \
                     Q.16, or one that could not read the binary): run it again on this build"
                )),
            }
        })
        .collect()
}

/// The head of the line on which the evidence of a Linux update names the updater of the package it ran on.
const UPDATER_FIELD: &str = "updater_sha256";

/// Why the evidence of a Linux update is not of the package this release ships, by its updater. The portable
/// package's `thoron_update` is a build target of its own and no part of the `.deb`: the check runs on a package
/// made before `prepare` (`portable-linux build --updater`), and `prepare` makes the one that ships from `updater`.
/// An updater built again in between, or another file given to one of the two, leaves the `.deb` and the browser's
/// program as they were, so each evidence names the SHA-256 of its package's updater (`updater_sha256`), and that
/// must be `updater`'s. It is the updater that installs the release: an older copy hands the apply to it
/// (docs/update/MANIFEST.md, P4.6).
///
/// An `updater` that cannot be read says nothing here: `linux_build_problems` refuses the release for it, under
/// the browser gate, or under the package gate when the `.deb` cannot be read either. An evidence file that is not
/// there or cannot be read is its own gate's to say.
pub fn evidence_updater_problems(updater: &Path, evidence: &[(&str, Option<&Path>)]) -> Vec<String> {
    let Ok(data) = fs::read(updater) else {
        return Vec::new();
    };
    let packaged = thoron_common::sha256::hex(&thoron_common::sha256::digest(&data));
    let head = format!("{UPDATER_FIELD}: ");
    evidence
        .iter()
        .filter_map(|(option, path)| {
            let path = (*path)?;
            let text = report_text(path).ok()?;
            let name = name_of(path);
            let named: Vec<&str> = text
                .lines()
                .filter_map(|line| line.strip_prefix(head.as_str()))
                .collect();
            match named.as_slice() {
                [found] if *found == packaged => None,
                [_] => Some(format!(
                    "{option} {name} was taken on a package with another {} (its {UPDATER_FIELD} is not that of the \
                     one packaged here): make the portable package with this updater (thoron-release \
                     portable-linux build --updater) and run the check again on it",
                    name_of(updater)
                )),
                [] => Some(format!(
                    "{option} {name} names no {UPDATER_FIELD} of the package it ran on (a thoron-qa-linux from \
                     before that line): run the check again with this repository's thoron-qa-linux"
                )),
                _ => Some(format!(
                    "{option} {name} has more than one {UPDATER_FIELD} line, so the updater of its package cannot \
                     be told: run the check again"
                )),
            }
        })
        .collect()
}

/// The build's own browser binary, the one its evidence must have run: on Windows `chrome.dll` of the browser
/// folder that is packaged (`<Chrome-bin>/<version>/chrome.dll`, the copy that is signed and ships; never the out
/// folder's, which signing leaves another file); on Linux the program the built .deb installs (the stripped copy
/// that ships, `/opt/kuchisofts/thoron/thoron`), else the out folder's `chrome`. Its SHA-256, or why it cannot be
/// had (a whole line).
pub fn build_binary(out: &Path, chrome_bin: Option<&Path>, version: &str, platform: &str) -> Result<String, String> {
    if platform == "linux" {
        if let Ok(Some(deb)) = built_installer(out, platform) {
            // the reason is left out: a reason of the reader names the whole path
            let files = crate::elf_check::deb_files(&deb).map_err(|_| {
                format!(
                    "the browser binary of {} cannot be read, so no evidence can be tied to this build",
                    name_of(&deb)
                )
            })?;
            return files
                .into_iter()
                .find(|(name, _)| name == crate::elf_check::PROGRAM)
                .map(|(_, data)| thoron_common::sha256::hex(&thoron_common::sha256::digest(&data)))
                .ok_or_else(|| {
                    format!(
                        "{} holds no /{}, so no evidence can be tied to this build",
                        name_of(&deb),
                        crate::elf_check::PROGRAM
                    )
                });
        }
        return binary_of(&out.join("chrome"), "chrome");
    }
    match chrome_bin {
        Some(folder) => binary_of(
            &folder.join(version).join("chrome.dll"),
            &format!("{version}/chrome.dll of the browser folder"),
        ),
        None => binary_of(&out.join("chrome.dll"), "chrome.dll"),
    }
}

/// The SHA-256 of the out dir's own chrome.dll on Windows, the unsigned copy the packaged one is made from: None
/// when it cannot be read. Evidence that names it ran the out dir's browser, not the one that ships.
pub fn out_dir_binary(out: &Path) -> Option<String> {
    thoron_common::sha256::file(&out.join("chrome.dll"))
        .ok()
        .map(|digest| thoron_common::sha256::hex(&digest))
}

fn binary_of(path: &Path, shown: &str) -> Result<String, String> {
    thoron_common::sha256::file(path)
        .map(|digest| thoron_common::sha256::hex(&digest))
        .map_err(|_| {
            format!("the build's browser binary ({shown}) cannot be read, so no evidence can be tied to this build")
        })
}

/// Why the ThoronSetup.exe built beside the browser is not this version's (ROADMAP Q.16): the file version of its
/// version resource, or without one (as it is built) the version it holds as text, is not `version`, the build of
/// chrome/VERSION; a program that holds several versions as text is not shown to be one. Of the three programs
/// built beside the browser it is the one that holds the version; a build that finds nothing to do after a raise
/// leaves the old one.
pub fn setup_version_problems(setup: &Path, version: &str) -> Vec<String> {
    let name = name_of(setup);
    let data = match fs::read(setup) {
        Ok(data) => data,
        Err(e) => {
            return vec![format!(
                "{name} could not be read ({})",
                class_of(&py::os_error(&e, setup))
            )]
        }
    };
    // its version resource when it has one; ThoronSetup.exe as it is built has none, and holds the version of
    // //base/version_info as text
    let found = match pe_check::file_version(&data) {
        Some(found) => vec![found],
        None => pe_check::text_versions(&data),
    };
    match found.as_slice() {
        [found] if found == version => Vec::new(),
        [] => vec![format!(
            "{name} holds no version, so it cannot be shown to be {version} of chrome/VERSION"
        )],
        _ => vec![format!(
            "{name} is version {}, not {version} of chrome/VERSION: build it again in this out dir (or give \
             --without-setup)",
            found.join(" and ")
        )],
    }
}

// --- the times of the build's programs (a check of times, not of the binary) -------------------------------------

/// The build targets of the programs a release adds to the browser's own, as a line tells a person to build them:
/// the launcher and the updater of a Windows release.
pub const WINDOWS_OWN_TARGETS: &str = "thoron_launcher and thoron_update_cli";
/// The same for a Linux release, which has the updater only: its launcher is a text this tool writes.
pub const LINUX_OWN_TARGETS: &str = "components/thoron_update:thoron_update_cli";

fn written(path: &Path) -> Option<std::time::SystemTime> {
    fs::metadata(path).and_then(|m| m.modified()).ok()
}

/// Why programs of the portable package are not this version's by their time: the launcher or the updater was
/// built before chrome/VERSION last changed. They are build targets of their own, nothing builds them again when
/// the browser is built, and they hold no version, so a build after a raise finds nothing to do and leaves the old
/// file: at every raise they are deleted and built, and their time says they are of this tree. `targets` names
/// what to build, as the platform's build does (`WINDOWS_OWN_TARGETS`, `LINUX_OWN_TARGETS`).
pub fn stale_program_problems(src: &Path, programs: &[&Path], targets: &str) -> Vec<String> {
    let Some(raised) = written(&src.join("chrome").join("VERSION")) else {
        return Vec::new();
    };
    programs
        .iter()
        .filter(|program| written(program).is_some_and(|built| built < raised))
        .map(|program| {
            format!(
                "{} was built before the version was raised (chrome/VERSION is newer): delete the built one from the out dir, \
                 then build {targets} (a build that finds nothing changed leaves the old \
                 file), and take the reports again with them",
                name_of(program)
            )
        })
        .collect()
}

fn search<'t>(pattern: &'static OnceLock<Regex>, text: &str, haystack: &'t str) -> Option<regex::Captures<'t>> {
    pattern
        .get_or_init(|| Regex::new(text).expect("a valid pattern"))
        .captures(haystack)
}

fn found(pattern: &'static OnceLock<Regex>, text: &str, haystack: &str) -> bool {
    search(pattern, text, haystack).is_some()
}

/// A report's text, or why it could not be read (its class).
fn report_text(path: &Path) -> Result<String, &'static str> {
    py::read_text(path, false).map_err(|e| match e {
        py::ReadError::Os(text) => class_of(&text),
        py::ReadError::Decode(_) => "UnicodeDecodeError",
    })
}

/// A report's text, or why it could not be read when that is an OSError (its class), which the gate says. A report
/// that is not UTF-8 stops prepare: Python's gates caught only OSError, and the UnicodeDecodeError went up to main.
fn report_text_os(path: &Path) -> Result<Result<String, &'static str>, Error> {
    match py::read_text(path, false) {
        Ok(text) => Ok(Ok(text)),
        Err(py::ReadError::Os(text)) => Ok(Err(class_of(&text))),
        Err(py::ReadError::Decode(text)) => Err(Error::Release(text)),
    }
}

/// Context needed to verify a paired 1 h soak's baseline against the newest earlier follow-up record (ROADMAP Q.17).
struct PairedContext<'a> {
    repo: &'a Path,
    tags: &'a [String],
    preparing: Option<&'a str>,
    variant: &'a str,
}

/// Why the full soak test of a build is not one (ROADMAP Q.4): there is none, it is of another build, shorter than
/// 8 hours, paired (the 8 h soak is a solo run, ROADMAP Q.17), ran with a setting under test (ROADMAP Q.13), or it
/// did not pass (`thoron-qa-browser soak`: memory growing by more than its limit, a crash, an exit).
/// A release owes it after it is published (`follow_up`), and the next release waits for it.
pub fn soak_problems(soak: Option<&Path>, version: &str) -> Result<Vec<String>, Error> {
    soak_problems_of(soak, version, SOAK_HOURS, None)
}

/// Why the release's soak test forbids publishing it: the same checks as the full soak's, for a run of at least
/// `SHORT_SOAK_HOURS`. Accepts either a solo soak report (including when no previous release exists) or a paired
/// soak report (`--baseline`, ROADMAP Q.17) whose baseline also ran for at least `SHORT_SOAK_HOURS`, does not name
/// this build, and matches `build` and `binaries[variant]` of the newest earlier follow-up record. No option leaves
/// it out.
pub fn short_soak_problems(
    soak: Option<&Path>,
    version: &str,
    repo: &Path,
    tags: &[String],
    preparing: Option<&str>,
    variant: &str,
) -> Result<Vec<String>, Error> {
    soak_problems_of(
        soak,
        version,
        SHORT_SOAK_HOURS,
        Some(PairedContext {
            repo,
            tags,
            preparing,
            variant,
        }),
    )
}

fn hours_long_enough(ran: Option<&str>, least: f64) -> bool {
    // the report gives its hours to two places: a run may end 0.01 h (36 seconds) short of its length, no more
    ran.and_then(thoron_common::python::float)
        .is_some_and(|h| (h * 100.0).round() >= (least * 100.0).round() - 1.0)
}

/// The soak gate for a run of at least `least` hours.
fn soak_problems_of(
    soak: Option<&Path>,
    version: &str,
    least: f64,
    paired_ctx: Option<PairedContext<'_>>,
) -> Result<Vec<String>, Error> {
    static HOURS: OnceLock<Regex> = OnceLock::new();
    static BUILD: OnceLock<Regex> = OnceLock::new();
    static PASSED: OnceLock<Regex> = OnceLock::new();
    static SETTING: OnceLock<Regex> = OnceLock::new();
    static PAIRED_SOAK: OnceLock<Regex> = OnceLock::new();
    static BASE_HOURS: OnceLock<Regex> = OnceLock::new();
    static BASE_BUILD: OnceLock<Regex> = OnceLock::new();
    static BASE_BINARY: OnceLock<Regex> = OnceLock::new();
    let Some(soak) = soak else {
        return Ok(vec![format!(
            "no soak test of this build: run thoron-qa-browser soak on it for {} h and give --soak",
            hours_text(least)
        )]);
    };
    let text = match report_text_os(soak)? {
        Ok(text) => text,
        Err(class) => return Ok(vec![format!("the soak report could not be read ({class})")]),
    };
    let mut out = Vec::new();
    let hours = search(&HOURS, r"(?m)^Soak: (\d+(?:\.\d+)?) h,", &text);
    let ran = hours.as_ref().map(|c| c[1].to_string());
    if !hours_long_enough(ran.as_deref(), least) {
        out.push(format!(
            "the soak test ran {} h, not {}",
            ran.as_deref().unwrap_or("an unknown time"),
            hours_text(least)
        ));
    }
    let build = search(&BUILD, r"(?m)^Build: (\S+)", &text).map(|c| c[1].to_string());
    if build.as_deref() != Some(version) {
        out.push(format!(
            "the soak test is of build {}, not {version}",
            build.as_deref().unwrap_or("unknown")
        ));
    }
    if !found(&PASSED, r"(?m)^SOAK: PASSED$", &text) {
        out.push("the soak test did not pass".into());
    }
    if let Some(said) = search(&SETTING, r"(?m)^Setting under test: (.*)$", &text) {
        out.push(format!(
            "the soak test ran with a setting under test ({}): soak the build as it ships, without --setting",
            said[1].trim_end()
        ));
    }
    let base_binary_lines = text
        .lines()
        .filter(|line| line.starts_with("baseline_binary_sha256:"))
        .count();
    let is_paired = found(&PAIRED_SOAK, r"(?m)^Soak: .*\(paired\)\r?$", &text)
        || text.lines().any(|line| {
            line.starts_with("Baseline soak:")
                || line.starts_with("Baseline build:")
                || line.starts_with("baseline_binary_sha256:")
        });
    if is_paired {
        let Some(ctx) = paired_ctx else {
            out.push("the 8 h soak must be a solo run without --baseline".into());
            return Ok(out);
        };
        let base_ran = search(&BASE_HOURS, r"(?m)^Baseline soak: (\d+(?:\.\d+)?) h,", &text).map(|c| c[1].to_string());
        if !hours_long_enough(base_ran.as_deref(), least) {
            out.push(format!(
                "the baseline soak ran {} h, not {}",
                base_ran.as_deref().unwrap_or("an unknown time"),
                hours_text(least)
            ));
        }
        let base_build = search(&BASE_BUILD, r"(?m)^Baseline build: (\S+)", &text).map(|c| c[1].to_string());
        let same_build = base_build.as_deref() == Some(version);
        if base_build.as_deref().is_none_or(|b| b == "unknown") {
            out.push("the paired soak names no baseline build".into());
        } else if same_build {
            out.push(format!("the paired soak names this build ({version}) as its baseline"));
        }
        let base_hash = if base_binary_lines == 1 {
            search(&BASE_BINARY, r"(?m)^baseline_binary_sha256: (\S*)\r?$", &text)
                .map(|c| c[1].to_string())
                .filter(|h| follow_up::is_sha256(h))
        } else {
            None
        };
        let same_binary = base_hash
            .as_deref()
            .is_some_and(|hash| evidence_binary(&text).as_deref() == Some(hash));
        if base_hash.is_none() {
            out.push("the paired soak names no valid baseline_binary_sha256".into());
        } else if same_binary {
            out.push("the paired soak ran the same binary as both new build and baseline".into());
        }
        match follow_up::previous_baseline(ctx.repo, ctx.tags, ctx.preparing, ctx.variant) {
            Err(why) => out.push(why),
            Ok(expected) => {
                let record = follow_up::record_name(&expected.thoron);
                if let Some(ref b) = base_build {
                    if b != "unknown" && !same_build && b != &expected.build {
                        out.push(format!(
                            "the paired soak's baseline build is {b}, not {} (Thoron {} in {record})",
                            expected.build, expected.thoron
                        ));
                    }
                }
                if let Some(ref hash) = base_hash {
                    if !same_binary && hash != &expected.binary {
                        out.push(format!(
                            "the paired soak's baseline_binary_sha256 is not Thoron {}'s {} binary ({} in \
                             {record}): run --baseline against that release's Chrome-bin\\thoron.exe of the same \
                             variant",
                            expected.thoron, ctx.variant, expected.build
                        ));
                    }
                }
            }
        }
    }
    Ok(out)
}

/// `f"{hours:g}"` of a whole or a plain number of hours: `8`, `1`, `0.5`.
pub fn hours_text(hours: f64) -> String {
    let text = format!("{hours}");
    text.strip_suffix(".0").map(String::from).unwrap_or(text)
}

/// What the Windows sandbox evidence must also show (ROADMAP S.20): the running browser's full site isolation and
/// its V8 sandbox, each a line of sandbox-check's evidence. Evidence of a sandbox-check older than S.20 has neither
/// line and is refused.
fn runtime_state_problems(text: &str) -> Vec<String> {
    static RESULT: OnceLock<Regex> = OnceLock::new();
    let result = RESULT
        .get_or_init(|| Regex::new(r"(?m)^(SITE ISOLATION|V8 SANDBOX): (PASSED|FAILED)\r?$").expect("a valid pattern"));
    let mut out = Vec::new();
    for (line, name) in [("SITE ISOLATION", "site isolation"), ("V8 SANDBOX", "the V8 sandbox")] {
        let said: Vec<String> = result
            .captures_iter(text)
            .filter(|c| &c[1] == line)
            .map(|c| c[2].to_string())
            .collect();
        if said.is_empty() {
            out.push(format!(
                "the sandbox evidence does not show {name} checked: it comes from a sandbox-check older than ROADMAP \
                 S.20, run it again on this build"
            ));
        } else if said.iter().any(|s| s != "PASSED") {
            out.push(format!("the sandbox evidence shows {name} failing"));
        }
    }
    out
}

/// Why the release's sandbox evidence forbids it (ROADMAP S.5, S.20): there is none, it is of another build, the
/// check did not pass, or (Windows) it does not show full site isolation and the V8 sandbox passing. Windows:
/// thoron-qa-browser sandbox-check (what Windows says about each process, what chrome://sandbox and chrome://gpu
/// say, and the negative control with --no-sandbox; site isolation with its negative control with
/// --disable-site-isolation-trials; the V8 sandbox's reservation in every renderer). Linux: thoron-qa-linux
/// linux-apparmor-vm-check (on Ubuntu's own kernel with AppArmor: the .deb's chrome://sandbox, the portable copy
/// refused without a profile and sandboxed with the README's). The evidence stays with the build's records; it is
/// not published (it holds the process numbers and how the browser was started there).
pub fn sandbox_evidence_problems(evidence: Option<&Path>, version: &str, platform: &str) -> Result<Vec<String>, Error> {
    static LINUX_SEEN: OnceLock<Regex> = OnceLock::new();
    static WIN_SEEN: OnceLock<Regex> = OnceLock::new();
    static LINUX_PASSED: OnceLock<Regex> = OnceLock::new();
    static WIN_PASSED: OnceLock<Regex> = OnceLock::new();
    let linux = platform == "linux";
    let tool = if linux {
        "thoron-qa-linux linux-apparmor-vm-check"
    } else {
        "thoron-qa-browser sandbox-check"
    };
    let Some(evidence) = evidence else {
        return Ok(vec![format!(
            "no sandbox evidence of this build: run {tool} --evidence <file> on it and give --sandbox-evidence"
        )]);
    };
    let text = match report_text_os(evidence)? {
        Ok(text) => text,
        Err(class) => return Ok(vec![format!("the sandbox evidence could not be read ({class})")]),
    };
    let mut out = Vec::new();
    let seen = if linux {
        search(&LINUX_SEEN, r"\ASandbox on \(linux/(\d+(?:\.\d+){3})\)", &text).map(|c| c[1].to_string())
    } else {
        // Python's (?!linux/): the part before the slash is not "linux"
        search(&WIN_SEEN, r"\ASandbox on \(([^/()]*)/(\d+(?:\.\d+){3})\)", &text)
            .filter(|c| &c[1] != "linux")
            .map(|c| c[2].to_string())
    };
    if seen.as_deref() != Some(version) {
        out.push(format!(
            "the sandbox evidence is of build {}, not {version}",
            seen.as_deref().unwrap_or("unknown")
        ));
    }
    let passed = if linux {
        found(&LINUX_PASSED, r"(?m)^LINUX SANDBOX CHECK: PASSED$", &text)
    } else {
        found(&WIN_PASSED, r"(?m)^SANDBOX CHECK: PASSED$", &text)
    };
    if !passed {
        out.push("the sandbox check did not pass".into());
    }
    if !linux {
        out.extend(runtime_state_problems(&text));
    }
    Ok(out)
}

/// A host as NETWORK.md writes one in backquotes, or the one name Windows' proxy detection looks up. `*.gvt1.com`
/// stands for the servers whose first label depends on the network (Google's download caches).
fn doc_hosts(text: &str) -> BTreeSet<String> {
    static HOST: OnceLock<Regex> = OnceLock::new();
    HOST.get_or_init(|| Regex::new(r"`((?:\*\.)?(?:[a-z0-9-]+\.)+[a-z]{2,}|wpad)`").expect("a valid pattern"))
        .captures_iter(text)
        .map(|c| c[1].to_string())
        .collect()
}

/// Whether NETWORK.md lists `host`: by its name or, for a Linux build, by `*.` and all of it after its first label.
/// The star is one label and never more, and no name in a report. It does not count for Windows, which has a
/// spelling checker of its own: a Windows build that fetches the dictionary is refused.
fn is_documented(host: &str, documented: &BTreeSet<String>, platform: &str) -> bool {
    let is_label = |label: &str| {
        !label.is_empty()
            && label
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
    };
    !host.contains('*') && documented.contains(host)
        || platform == "linux"
            && host
                .split_once('.')
                .is_some_and(|(label, rest)| is_label(label) && documented.contains(&format!("*.{rest}")))
}

/// Why the release's network measurement forbids it (ROADMAP S.10): there is none, it is of another build, or a
/// fresh profile of this build contacted a host that docs/security/NETWORK.md does not list (the page must say what
/// reaches out, and why, before a release ships). The report is `thoron-qa-linux netlog-hosts --json` of this
/// build, with its defaults (no switch, no preference, the local page).
pub fn network_report_problems(
    report: Option<&Path>,
    version: &str,
    platform: &str,
    repo: &Path,
) -> Result<Vec<String>, Error> {
    let Some(report) = report else {
        return Ok(vec![
            "no network measurement of this build: run thoron-qa-linux netlog-hosts --seconds 240 --json <file> on \
             it and give --network-report"
                .into(),
        ]);
    };
    let loaded = report_text(report).and_then(|text| pyjson::loads(&text).map_err(|_| "JSONDecodeError"));
    let data = match loaded {
        Ok(data @ Value::Map(_)) if data.get("runs").is_some() => data,
        Ok(Value::Map(_)) => return Ok(vec!["the network report could not be read (KeyError)".into()]),
        Ok(_) => return Ok(vec!["the network report could not be read (TypeError)".into()]),
        Err(class) => return Ok(vec![format!("the network report could not be read ({class})")]),
    };
    let runs = data.get("runs").cloned().unwrap_or(Value::Null);
    let mut out = Vec::new();
    if data.get("build").and_then(Value::as_str) != Some(version) {
        out.push(format!(
            "the network report is of build {}, not {version}",
            py_str(data.get("build"))
        ));
    }
    let truthy = |key: &str| data.get(key).is_some_and(Value::truthy);
    if truthy("switches") || truthy("prefs") || truthy("page") {
        out.push(
            "the network report was measured with switches, preferences or another page: measure the build as it \
             starts for a person"
                .into(),
        );
    }
    if !runs.truthy() {
        out.push("the network report holds no run".into());
    }
    let documented = doc_hosts(&read_text(&repo.join("docs/security/NETWORK.md"), false)?);
    // `{host for run in runs for host in (run.get("hosts") or {})} - documented`, sorted and joined
    let mut seen: Vec<Value> = Vec::new();
    for run in iterate(&runs)? {
        if !matches!(run, Value::Map(_)) {
            return Err(Error::Crash(format!(
                "AttributeError: '{}' object has no attribute 'get'",
                run.type_name()
            )));
        }
        let hosts = run
            .get("hosts")
            .filter(|h| h.truthy())
            .cloned()
            .unwrap_or(Value::Map(Default::default()));
        for host in iterate(&hosts)? {
            if matches!(host, Value::List(_) | Value::Map(_)) {
                return Err(Error::Crash(format!(
                    "TypeError: unhashable type: '{}'",
                    host.type_name()
                )));
            }
            if !seen.contains(&host) {
                seen.push(host);
            }
        }
    }
    seen.retain(|h| !h.as_str().is_some_and(|h| is_documented(h, &documented, platform)));
    if !seen.is_empty() {
        out.push(format!(
            "contacted, but not in docs/security/NETWORK.md: {}",
            sorted_names(seen)?.join(", ")
        ));
    }
    Ok(out)
}

/// `for item in value` of a JSON value, as Python iterates it: a list's items, an object's keys, a string's
/// characters; anything else is not iterable (a TypeError the script did not catch).
fn iterate(value: &Value) -> Result<Vec<Value>, Error> {
    match value {
        Value::List(items) => Ok(items.clone()),
        Value::Map(pairs) => Ok(pairs.iter().map(|(k, _)| Value::Str(k.clone())).collect()),
        Value::Str(text) => Ok(text
            .to_string_lossy()
            .chars()
            .map(|c| Value::str(&c.to_string()))
            .collect()),
        other => Err(Error::Crash(format!(
            "TypeError: '{}' object is not iterable",
            other.type_name()
        ))),
    }
}

/// `", ".join(sorted(hosts))` of hosts that are mostly names: names sort by code point; numbers sort but are no
/// names to join, and names and other values do not sort together (a TypeError the script did not catch, as
/// Python's; which two values it compares first depends on its set's order).
fn sorted_names(hosts: Vec<Value>) -> Result<Vec<String>, Error> {
    if hosts.iter().all(|h| matches!(h, Value::Str(_))) {
        let mut names: Vec<pyjson::Text> = hosts
            .iter()
            .filter_map(|h| match h {
                Value::Str(text) => Some(text.clone()),
                _ => None,
            })
            .collect();
        names.sort();
        return Ok(names.iter().map(pyjson::Text::to_string_lossy).collect());
    }
    // ints of any size compare exactly, with each other and with floats
    let number = Num::of_json;
    if hosts.len() > 1 && !hosts.iter().all(|h| number(h).is_some()) {
        let first = hosts[0].type_name();
        let other = hosts
            .iter()
            .map(Value::type_name)
            .find(|t| *t != first)
            .unwrap_or(first);
        return Err(Error::Crash(format!(
            "TypeError: '<' not supported between instances of '{other}' and '{first}'"
        )));
    }
    let mut sorted: Vec<&Value> = hosts.iter().collect();
    thoron_common::pysort::sort(&mut sorted, |a, b| match (number(a), number(b)) {
        (Some(x), Some(y)) => x.lt(&y),
        _ => false,
    });
    Err(Error::Crash(format!(
        "TypeError: sequence item 0: expected str instance, {} found",
        sorted[0].type_name()
    )))
}

/// Why it is not shown that the last release's own updater installs this build (THREAT_MODEL U14):
/// `thoron-qa-portable portable-update-check --previous <the last release's portable package> --report`, run on this
/// build. The first release has no last release, so it needs none.
pub fn update_check_problems(
    report: Option<&Path>,
    version: &str,
    previous: &str,
    first: bool,
) -> Result<Vec<String>, Error> {
    static BUILD: OnceLock<Regex> = OnceLock::new();
    static FROM: OnceLock<Regex> = OnceLock::new();
    static PACKAGE: OnceLock<Regex> = OnceLock::new();
    static PASSED: OnceLock<Regex> = OnceLock::new();
    if first {
        return Ok(Vec::new());
    }
    let Some(report) = report else {
        return Ok(vec![
            "no check that the last release's updater installs this build: run thoron-qa-portable \
             portable-update-check --previous <its portable package> --report on it and give --update-check"
                .into(),
        ]);
    };
    let text = match report_text_os(report)? {
        Ok(text) => text,
        Err(class) => return Ok(vec![format!("the update check could not be read ({class})")]),
    };
    let mut out = Vec::new();
    let build = search(&BUILD, r"(?m)^Build: (\S+)$", &text).map(|c| c[1].to_string());
    if build.as_deref() != Some(version) {
        out.push(format!(
            "the update check installed build {}, not {version}",
            build.as_deref().unwrap_or("unknown")
        ));
    }
    let source = search(&FROM, r"(?m)^From: (\S+)$", &text).map(|c| c[1].to_string());
    if source.as_deref() != Some(previous) {
        out.push(format!(
            "the update check started from {}, not the last release {previous}",
            source.as_deref().unwrap_or("an unknown build")
        ));
    }
    if !found(&PACKAGE, r"(?m)^Previous package: \S+\.zip$", &text) {
        out.push("the update check did not start from the last release's own package (--previous)".into());
    }
    if !found(&PASSED, r"(?m)^PORTABLE UPDATE CHECK: PASSED$", &text) {
        out.push("the update check did not pass".into());
    }
    Ok(out)
}

/// THREAT_MODEL U14 for installed copies: the last release, installed in a clean Windows, updated itself from its
/// About page to this build (Chromium's installer, run by the last release's browser), relaunched into it and kept
/// its profile (`thoron-qa-sandbox sandbox-browser-update-check --report`, run on this build). The first release
/// has no last release; a Linux installed copy updates through apt.
pub fn installed_update_check_problems(
    report: Option<&Path>,
    version: &str,
    previous: &str,
    first: bool,
    platform: &str,
) -> Result<Vec<String>, Error> {
    static BUILD: OnceLock<Regex> = OnceLock::new();
    static FROM: OnceLock<Regex> = OnceLock::new();
    static INSTALLER: OnceLock<Regex> = OnceLock::new();
    static PASSED: OnceLock<Regex> = OnceLock::new();
    if first || platform != "win" {
        return Ok(Vec::new());
    }
    let Some(report) = report else {
        return Ok(vec![
            "no check that the last release, installed, updates itself to this build: run \
             thoron-qa-sandbox sandbox-browser-update-check --installer <its installer> --newer <this build's> \
             --report on it and give --installed-update-check"
                .into(),
        ]);
    };
    let text = match report_text_os(report)? {
        Ok(text) => text,
        Err(class) => return Ok(vec![format!("the installed update check could not be read ({class})")]),
    };
    let mut out = Vec::new();
    let build = search(&BUILD, r"(?m)^Build: (\S+)$", &text).map(|c| c[1].to_string());
    if build.as_deref() != Some(version) {
        out.push(format!(
            "the installed update check updated to {}, not {version}",
            build.as_deref().unwrap_or("an unknown build")
        ));
    }
    let source = search(&FROM, r"(?m)^From: (\S+)$", &text).map(|c| c[1].to_string());
    if source.as_deref() != Some(previous) {
        out.push(format!(
            "the installed update check started from {}, not the last release {previous}",
            source.as_deref().unwrap_or("an unknown build")
        ));
    }
    if !found(&INSTALLER, r"(?m)^Previous installer: \S+\.exe$", &text) {
        out.push("the installed update check did not start from the last release's own installer".into());
    }
    if !found(&PASSED, r"(?m)^SANDBOX BROWSER UPDATE CHECK: PASSED$", &text) {
        out.push("the installed update check did not pass".into());
    }
    Ok(out)
}

// --- the wiki (ROADMAP D.9) --------------------------------------------------------------------------------------

/// Whether `text` names the version `thoron` as a whole (no digit or dot before it, no digit or dot and digit after
/// it): Python's `(?<![\d.])0\.1\.2(?!\.?\d)`.
pub fn names_version(text: &str, thoron: &str) -> bool {
    if thoron.is_empty() {
        return true;
    }
    static DIGIT: OnceLock<Regex> = OnceLock::new();
    let decimal = DIGIT.get_or_init(|| Regex::new(r"^\d$").expect("a valid pattern"));
    // Python's \d: a decimal digit of any script
    let digit = |c: Option<char>| c.is_some_and(|c| decimal.is_match(c.encode_utf8(&mut [0u8; 4])));
    for (at, _) in text.match_indices(thoron) {
        let before = text[..at].chars().next_back();
        if digit(before) || before == Some('.') {
            continue;
        }
        let mut after = text[at + thoron.len()..].chars();
        let (first, second) = (after.next(), after.next());
        if digit(first) || (first == Some('.') && digit(second)) {
            continue;
        }
        return true;
    }
    false
}

/// Why the wiki pages of the tree may not go out with this release: they fail the docs linter (links between pages,
/// long dashes, private data), or the page about versions does not name the version being released. Publishing
/// them stays a step a person takes; `publish` prints its command.
pub fn wiki_problems(repo: &Path, thoron: Option<&str>, private_list: &Path) -> Result<Vec<String>, Error> {
    use thoron_docs::check;
    let folder = repo.join(check::WIKI_DIR);
    if !folder.is_dir() {
        return Ok(vec![format!("{} is not in the repository", check::WIKI_DIR)]);
    }
    let pages: Vec<PathBuf> = glob(&folder, "*.md").into_iter().filter(|p| p.is_file()).collect();
    let io = |e: std::io::Error| os_text(e.to_string(), None);
    let mut out = check::check_wiki(repo).map_err(io)?;
    out.extend(check::check_dashes(repo, &pages).map_err(io)?);
    out.extend(check::check_private(repo, &pages, Some(private_list)).map_err(io)?);
    if let Some(thoron) = thoron.filter(|t| !t.is_empty()) {
        let versions = folder.join(WIKI_VERSIONS);
        let named = versions.is_file() && names_version(&read_text(&versions, false)?, thoron);
        if !named {
            out.push(format!(
                "{}/{WIKI_VERSIONS} does not name Thoron {thoron}: the wiki is updated with every release",
                check::WIKI_DIR
            ));
        }
    }
    Ok(out)
}

/// The commands that publish the wiki, the one that only looks first. They are printed, never run.
pub fn wiki_commands(gh_repo: &str) -> [String; 2] {
    let tool = format!("thoron-docs publish-wiki --repo {gh_repo}");
    [format!("{tool} --dry-run"), tool]
}

// --- the notes and the keys --------------------------------------------------------------------------------------

/// The hand-written opening of the notes; a file with nothing in it is a mistake, not an opening.
pub fn read_highlights(path: &Path) -> Result<String, Error> {
    let text = read_text(path, true)?; // a byte order mark is not content
    let text = py::strip(&text);
    if text.is_empty() {
        return refuse(format!(
            "{} is empty: leave --highlights out when there is nothing to say",
            name_of(path)
        ));
    }
    Ok(text.to_string())
}

/// The before-and-after speed report in `docs/perf/` (ROADMAP Q.9), validated before packaging.
pub fn read_perf_report(repo: &Path, path: &Path) -> Result<changelog::PerfReport, Error> {
    changelog::read_perf_report(repo, path, None).map_err(|e| Error::Release(e.0))
}

fn inside(path: &Path, folder: &Path) -> bool {
    let (path, folder) = (path_key(path), path_key(folder));
    path.starts_with(&folder)
}

/// Refuses, unread, a key file inside one of the folders of `keep_out_of` (the repository, the build tree, the
/// release folder): from there a key is one command away from being committed, packaged or uploaded.
pub fn check_key_place(path: &Path, option: &str, keep_out_of: &[&Path]) -> Result<(), Error> {
    let at = thoron_common::paths::resolve(path);
    for folder in keep_out_of {
        if inside(&at, &thoron_common::paths::resolve(folder)) {
            return refuse(format!(
                "{option}: the key file is inside {}; a key is kept outside the repository, the build tree and the \
                 release folder",
                shown(folder)
            ));
        }
    }
    Ok(())
}

/// A private key from the file named on the command line: 32 bytes in base64, as the key ceremony writes it. A file
/// inside one of the folders of `keep_out_of` (the repository, the build tree, the release folder) is refused
/// unread: from there a key is one command away from being committed, packaged or uploaded.
pub fn read_signing_key(path: &Path, option: &str, keep_out_of: &[&Path], hooks: &Hooks) -> Result<[u8; 32], Error> {
    check_key_place(path, option, keep_out_of)?;
    (hooks.read_private_key)(path).map_err(|e| match e {
        mf::Error::Value(text) => Error::Release(format!("{option}: {text}")),
        mf::Error::Os(text) => os_text(text, Some(path)),
        other => Error::Manifest(other),
    })
}

/// A public key given for signing that is not the one the build holds inside (args.gn): its copies would refuse
/// what is signed (docs/release/KEYS.md).
pub fn built_in_key_problems(
    out: &Path,
    manifest_public_key: Option<&str>,
    adblock_public_key: Option<&str>,
) -> Vec<String> {
    let Ok(text) = py::read_text(&out.join("args.gn"), false) else {
        return Vec::new(); // preflight says what is wrong with args.gn
    };
    let Ok(args) = thoron_build::release_args::parse(&text) else {
        return Vec::new();
    };
    let mut found = Vec::new();
    for (given, name, option) in [
        (manifest_public_key, "thoron_update_public_key", "--manifest-public-key"),
        (
            adblock_public_key,
            "thoron_adblock_resources_public_key",
            "--adblock-public-key",
        ),
    ] {
        let Some(given) = given else { continue };
        let held = args
            .iter()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v.as_str())
            .unwrap_or("\"\"");
        if held.trim_matches('"') != given {
            found.push(format!("{option} is not the key this build holds ({name} in args.gn)"));
        }
    }
    found
}

/// A public key as given on the command line: 32 bytes in base64 that are a usable key.
pub fn public_key_from(text: &str, option: &str) -> Result<[u8; 32], Error> {
    let Ok(key) = thoron_common::base64::decode_text(text, true) else {
        return refuse(format!("{option} is not base64"));
    };
    if !mf::usable_key(&key) {
        return refuse(format!(
            "{option} is {} bytes in base64, not all zero and not of small order",
            mf::KEY_BYTES
        ));
    }
    let mut out = [0u8; 32];
    out.copy_from_slice(&key);
    Ok(out)
}
