// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! ROADMAP P2.31: no path of the build PC in a shipped file. A program built on this PC can hold the folders it
//! was built from (its source, the package cache of its libraries, the home folder) in the messages it carries.
//! `prepare` looks for them in every file of the release it reads before packaging: the browser's programs, every
//! file of the Windows browser folder, every file the Linux package installs and every file of its control
//! archive, the launcher, the updater and the tools of the tools archive. A path is looked for with either slash
//! (also doubled, as an escaped path has it), in any case, as bytes and as UTF-16, and the user and computer names
//! only as parts of a path. The Linux package is also read beside its files' bytes: the names, link targets and
//! pax records of its archives for the same paths, and the owner of each member, which must be root by name and
//! by number: the one place a package holds the bare name of the user who built it. A file the package installs
//! packed (`*.gz`) is
//! read unpacked as well. Its changelog is read for the dates it gives: one in another time zone than UTC tells
//! where the package was built. What was found is never printed: only how many places. The check fails closed: a
//! file it cannot read or unpack is a problem.

use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use regex::bytes::{Regex, RegexBuilder};

use crate::elf_check;

/// The folders and names of this PC that a shipped file must not hold, as they are looked for: absolute, forward
/// slashes, no slash at the end. Empty or very short values are left out (they would match by chance).
pub fn build_paths(folders: &[&Path], user: Option<&str>, computer: Option<&str>) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut push = |text: String| {
        if text.trim_matches('/').len() >= 3 && !out.contains(&text) {
            out.push(text);
        }
    };
    for folder in folders {
        // a relative folder (`--repo .`) is the folder it names, not the dot; both as it is written and with its
        // links followed (on Windows that also turns a short 8.3 name into the long one): a build may hold either
        let written = std::path::absolute(folder).unwrap_or_else(|_| folder.to_path_buf());
        for absolute in [written, thoron_common::paths::resolve(folder)] {
            let text = absolute.to_string_lossy().replace('\\', "/");
            push(text.trim_start_matches("//?/").trim_end_matches('/').to_string());
        }
    }
    if let Some(user) = user.filter(|u| !u.is_empty()) {
        push(format!("/Users/{user}/"));
        push(format!("/home/{user}/")); // privacy-check: allow
    }
    if let Some(computer) = computer.filter(|c| !c.is_empty()) {
        push(format!("//{computer}/"));
    }
    out
}

/// One alternation that finds any of `paths`, one or more of either slash between parts, any case, as UTF-8 and
/// as UTF-16 (little end first).
pub fn path_pattern(paths: &[String]) -> Result<Regex, String> {
    if paths.is_empty() {
        return Err("no folder of the build PC to look for".into());
    }
    let mut parts = Vec::new();
    for path in paths {
        let (mut narrow, mut wide) = (String::new(), String::new());
        for c in path.chars() {
            if c == '/' {
                narrow.push_str(r"[\\/]+");
                wide.push_str(r"(?:[\\/]\x00)+");
                continue;
            }
            let mut buf = [0u8; 4];
            for b in c.encode_utf8(&mut buf).bytes() {
                narrow.push_str(&byte(b));
            }
            let mut units = [0u16; 2];
            for unit in c.encode_utf16(&mut units) {
                for b in unit.to_le_bytes() {
                    wide.push_str(&byte(b));
                }
            }
        }
        parts.push(narrow);
        parts.push(wide);
    }
    RegexBuilder::new(&parts.join("|"))
        .case_insensitive(true)
        .unicode(false)
        .size_limit(64 << 20)
        .build()
        .map_err(|e| format!("the paths of the build PC could not be looked for: {e}"))
}

/// A byte as the pattern matches it: an ASCII letter or digit as itself (so the case is ignored), any other byte
/// by its value.
fn byte(b: u8) -> String {
    if b.is_ascii_alphanumeric() {
        (b as char).to_string()
    } else {
        format!(r"\x{b:02x}")
    }
}

/// Why the file `file` may not ship: it holds a path of the build PC, in so many places.
pub fn path_problems(file: &str, data: &[u8], pattern: &Regex) -> Vec<String> {
    match pattern.find_iter(data).count() {
        0 => Vec::new(),
        n => vec![format!(
            "{file} holds a path of the build PC in {n} place(s); build it with its paths remapped \
             (docs/release/TOOLS.md)"
        )],
    }
}

/// Every file under `folder`, named by its path from `root` with forward slashes, in a stable order.
pub fn files_under(root: &Path, folder: &Path) -> Vec<(String, PathBuf)> {
    let mut out = Vec::new();
    let Ok(entries) = std::fs::read_dir(folder) else {
        return out;
    };
    let mut paths: Vec<PathBuf> = entries.filter_map(|e| e.ok().map(|e| e.path())).collect();
    paths.sort();
    for path in paths {
        if path.is_dir() {
            out.extend(files_under(root, &path));
        } else if let Ok(relative) = path.strip_prefix(root) {
            out.push((relative.to_string_lossy().replace('\\', "/"), path.clone()));
        }
    }
    out
}

/// Why the file `path` of a Linux package may not ship for the dates it gives (`file`: its name in a problem;
/// `text`: what it holds, unpacked when it is installed packed with gzip). Only a changelog under usr/share/doc is
/// asked: it is where a package says when it was made. The packaging step writes that date in UTC, and debchange,
/// which it runs on the entry afterwards, writes the time of the build machine's own zone when it sets the date.
/// So every date there is in UTC (+0000), or the package tells where it was built. A changelog in which no date
/// with its offset is found is a problem too: packed in another way, with a zone given by name or a date written
/// in another form, its dates cannot be seen to be in UTC. So is an entry whose closing line (` -- who  when`)
/// gives no such date, beside entries that do. The offset is counted, never shown.
fn changelog_zone_problems(file: &str, path: &str, text: &[u8]) -> Vec<String> {
    let base = path.rsplit('/').next().unwrap_or(path).to_ascii_lowercase();
    if !path.starts_with("usr/share/doc/") || !base.starts_with("changelog") {
        return Vec::new();
    }
    static OFFSET: OnceLock<Regex> = OnceLock::new();
    let offset = OFFSET.get_or_init(|| Regex::new(r"\d{2}:\d{2}:\d{2} ([+-]\d{4})\b").expect("offset"));
    let in_utc: Vec<bool> = offset.captures_iter(text).map(|date| &date[1] == b"+0000").collect();
    if in_utc.is_empty() {
        return vec![format!(
            "{file} gives no date with its offset from UTC, as debchange writes it, so its dates cannot be seen to \
             be in UTC"
        )];
    }
    let mut out = Vec::new();
    // an entry closes with the line of who made it and when: one that gives its date in another form is not
    // passed for the dates of the entries beside it
    let unread = text
        .split(|byte| *byte == b'\n')
        .filter(|line| line.starts_with(b" -- ") && !offset.is_match(line))
        .count();
    if unread > 0 {
        out.push(format!(
            "{file} closes {unread} of its entries with a date that has no offset from UTC, as debchange writes \
             it, so that date cannot be seen to be in UTC"
        ));
    }
    let elsewhere = in_utc.iter().filter(|utc| !**utc).count();
    if elsewhere > 0 {
        out.push(format!(
            "{file} gives {elsewhere} date(s) in a time zone other than UTC, which tells where the package was \
             built; build the package with TZ=UTC"
        ));
    }
    out
}

/// The problems of the Linux package `deb` (named `name`), whose two archives are read in memory: the data archive
/// with every file the package installs, and the control archive with the scripts and lists dpkg keeps. Each file
/// is looked at for the build PC's paths, and so is what an archive says beside the bytes: the names of its
/// members, the targets of its links and its pax records. A member's owner and group are names too: a package made
/// outside fakeroot names the user who built it in every member, the one place a package holds the bare name, and
/// gives that user's number. So every member is root's: user 0 and group 0, named root or not named. This asks no
/// one for the user's name, and so it cannot be skipped. Only how many members is said, never a name or a number
/// of the user. A pax record of the owner is refused whatever it gives: a reader takes it in the place of the
/// header's field, which still holds what it replaced, and dpkg-deb writes none. A file named `*.gz` is installed
/// packed, and what it holds is not
/// found in its bytes: it is read unpacked as well, and one that cannot be unpacked is a problem, whatever it is.
/// The package's changelog is read for its dates too (`changelog_zone_problems`).
pub fn deb_path_problems(name: &str, deb: &[u8], pattern: &Regex) -> Result<Vec<String>, String> {
    let mut out = Vec::new();
    for (member, data) in elf_check::ar_members(deb).map_err(|e| e.to_string())? {
        let control = member.starts_with("control.tar");
        if !control && !member.starts_with("data.tar") {
            continue;
        }
        let raw = elf_check::untar(&member, &data).map_err(|e| e.to_string())?;
        let (mut named, mut owned) = (0, 0);
        for (item, bytes) in elf_check::tar_members(&raw).map_err(|e| e.to_string())? {
            if item.is_file() {
                let path = elf_check::lstrip_dot_slash(&item.name);
                let file = if control {
                    format!("{name}: control archive: {path}")
                } else {
                    format!("{name}: {path}")
                };
                out.extend(path_problems(&file, bytes, pattern));
                let packed = path
                    .to_ascii_lowercase()
                    .ends_with(".gz")
                    .then(|| thoron_common::py_gzip::decompress(bytes));
                let text = match &packed {
                    None => Some(bytes),
                    Some(read) if read.stop.is_none() => {
                        out.extend(path_problems(&format!("{file} (unpacked)"), &read.data, pattern));
                        Some(read.data.as_slice())
                    }
                    Some(_) => {
                        out.push(format!(
                            "{file} could not be unpacked, so what it holds was not looked at"
                        ));
                        None
                    }
                };
                if let Some(text) = text.filter(|_| !control) {
                    out.extend(changelog_zone_problems(&file, path, text));
                }
            }
            let mut said = [&item.name, &item.linkname]
                .into_iter()
                .chain(item.pax.iter().map(|(_, value)| value));
            if said.any(|text| pattern.is_match(text.as_bytes())) {
                named += 1;
            }
            let by_name = [&item.uname, &item.gname]
                .iter()
                .any(|owner| !owner.is_empty() && *owner != "root");
            let by_record = item
                .pax
                .iter()
                .any(|(key, _)| matches!(key.as_str(), "uid" | "gid" | "uname" | "gname"));
            if by_name || by_record || item.uid != 0 || item.gid != 0 {
                owned += 1;
            }
        }
        if named > 0 {
            out.push(format!(
                "{name}: {member} names a path of the build PC in {named} member(s): a file's name, a link's target \
                 or a pax record"
            ));
        }
        if owned > 0 {
            out.push(format!(
                "{name}: {owned} member(s) of {member} are not owned by root: a package made outside fakeroot is \
                 owned by the user who built it, by name or by number"
            ));
        }
    }
    Ok(out)
}

/// P2.31 for a release: the problems of every file in `files` (a name, and where it is; one that is not there is
/// left to the checks that ask for it) and of the Linux package `deb`, looked for every one of `paths`.
pub fn shipped_path_problems(files: &[(String, PathBuf)], deb: Option<&Path>, paths: &[String]) -> Vec<String> {
    let pattern = match path_pattern(paths) {
        Ok(pattern) => pattern,
        Err(why) => return vec![why],
    };
    let mut out = Vec::new();
    for (file, path) in files {
        match std::fs::read(path) {
            Ok(data) => out.extend(path_problems(file, &data, &pattern)),
            Err(e) if e.kind() == ErrorKind::NotFound => {}
            Err(e) => out.push(format!(
                "{file} could not be read to look for paths of the build PC: {e}"
            )),
        }
    }
    if let Some(deb) = deb {
        let name = deb
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        match std::fs::read(deb)
            .map_err(|e| e.to_string())
            .and_then(|d| deb_path_problems(&name, &d, &pattern))
        {
            Ok(found) => out.extend(found),
            Err(why) => out.push(format!(
                "{name} could not be read to look for paths of the build PC: {why}"
            )),
        }
    }
    out
}
