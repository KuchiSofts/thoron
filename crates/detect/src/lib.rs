// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! Which browsers of the Chromium family this Windows user has, and their profiles (ROADMAP P3.13, I9).
//!
//! What an import offers is found here: Thorium, Chrome, Edge, Brave, Vivaldi, Opera, Opera GX and Chromium,
//! each in the folders of the current user only (never another user's, never a system-wide one), with the
//! profiles its `Local State` lists. A browser counts as running while its `lockfile` exists, so an import can
//! ask for it to be closed first (it never closes it). Nothing is read beyond `Local State` and the profile
//! folders' names.
//!
//! `thoron-detect` is the Python tool as a Rust program: the same command line (argparse's usage, help and errors),
//! and the same findings and output byte for byte. `Local State` is read as Python's `json` read it (NaN, numbers
//! of any length, a key given twice, lone surrogates), a profile's name is Python's `str()` of what it holds, and
//! what Python's `print` could not write in UTF-8 (a lone surrogate) is a `?`, as it was.

use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};

use thoron_common::paths::path_str;
use thoron_common::pyjson::{self, Text, Value};

/// A browser: its name, the environment variable its folder is under, that folder (parts separated by `/`), and
/// whether the folder is one profile itself (Opera keeps its only profile in the folder that holds Local State).
pub const BROWSERS: [(&str, &str, &str, bool); 8] = [
    ("Thorium", "LOCALAPPDATA", "Thorium/User Data", false),
    ("Chrome", "LOCALAPPDATA", "Google/Chrome/User Data", false),
    ("Edge", "LOCALAPPDATA", "Microsoft/Edge/User Data", false),
    ("Brave", "LOCALAPPDATA", "BraveSoftware/Brave-Browser/User Data", false),
    ("Vivaldi", "LOCALAPPDATA", "Vivaldi/User Data", false),
    ("Opera", "APPDATA", "Opera Software/Opera Stable", true),
    ("Opera GX", "APPDATA", "Opera Software/Opera GX Stable", true),
    ("Chromium", "LOCALAPPDATA", "Chromium/User Data", false),
];
/// A `Local State` larger than this is not read: no browser writes one so large.
pub const MOST_LOCAL_STATE_BYTES: u64 = 8 * 1024 * 1024;
/// The most characters of a profile's name that are shown.
pub const MOST_NAME_CHARS: usize = 100;

/// One profile: its folder's name and the name the person gave it (Python strings: any code point).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Profile {
    pub folder: Text,
    pub name: Text,
}

/// One browser found: its name, its folder, whether it runs, and its profiles.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Browser {
    pub browser: String,
    pub folder: PathBuf,
    pub running: bool,
    pub profiles: Vec<Profile>,
}

/// The profiles `Local State` lists that have their folder.
pub fn profiles_of(user_data: &Path, single: bool) -> Vec<Profile> {
    profiles_of_limited(user_data, single, MOST_LOCAL_STATE_BYTES)
}

/// A path's part made of a Python string: on Windows any code point (a lone surrogate too, as Windows names allow
/// it); elsewhere its UTF-8, which a lone surrogate never matches.
fn os_part(text: &Text) -> OsString {
    #[cfg(windows)]
    {
        std::os::windows::ffi::OsStringExt::from_wide(&text.to_utf16())
    }
    #[cfg(not(windows))]
    {
        OsString::from(text.to_string_lossy())
    }
}

/// [`profiles_of`], reading no `Local State` larger than `most` bytes.
pub fn profiles_of_limited(user_data: &Path, single: bool, most: u64) -> Vec<Profile> {
    if single {
        return if user_data.join("Preferences").is_file() {
            vec![Profile {
                folder: ".".into(),
                name: "Default".into(),
            }]
        } else {
            Vec::new()
        };
    }
    let state_file = user_data.join("Local State");
    match fs::metadata(&state_file) {
        Ok(meta) if meta.len() <= most => {}
        _ => return Vec::new(),
    }
    // `json.loads(read_text(encoding="utf-8"))`; any error (a RecursionError too) gives no profile
    let Ok(bytes) = fs::read(&state_file) else {
        return Vec::new();
    };
    let Ok(text) = std::str::from_utf8(&bytes) else {
        return Vec::new();
    };
    let Ok(state) = pyjson::loads(text) else {
        return Vec::new();
    };
    // another browser's file: any part of it may have another shape than the browser writes
    let profile = state.get("profile").filter(|profile| profile.is_map());
    let cache = profile.and_then(|profile| profile.get("info_cache"));
    // `(... or {})`: nothing, or something that is not an object, gives no profile
    let Some(Value::Map(pairs)) = cache.filter(|cache| cache.truthy()) else {
        return Vec::new();
    };
    let mut sorted: Vec<&(Text, Value)> = pairs.iter().collect();
    sorted.sort_by(|a, b| a.0.cmp(&b.0));
    let mut out = Vec::new();
    for (folder, info) in sorted {
        let strange = folder
            .code_points()
            .any(|cp| cp == u32::from('/') || cp == u32::from('\\'));
        if !info.is_map() || strange || *folder == "." || *folder == ".." {
            continue;
        }
        if user_data.join(os_part(folder)).join("Preferences").is_file() {
            out.push(Profile {
                folder: folder.clone(),
                name: shown_name(info.get("name"), folder),
            });
        }
    }
    out
}

/// `str(name or folder)[:100]`: the profile's own name as Python's `str()` writes it, or its folder's when it has
/// none (nothing that counts as true), at most 100 characters.
pub fn shown_name(name: Option<&Value>, folder: &Text) -> Text {
    let text = match name.filter(|name| name.truthy()) {
        Some(Value::Str(text)) => text.clone(),
        Some(other) => Text::from(other.repr()),
        None => folder.clone(),
    };
    Text::from_code_points(text.code_points().take(MOST_NAME_CHARS))
}

/// `str(Path(root) / rel)`: `rel`'s parts under the folder `root`, as pathlib writes the path.
fn folder_of(root: &str, rel: &str) -> PathBuf {
    let sep = thoron_common::paths::SEP;
    let rel = rel.replace('/', &sep.to_string());
    let base = path_str(root);
    // a drive alone ("C:") is the drive's current folder: what follows joins it without a separator
    let drive_only = cfg!(windows) && base.len() == 2 && base.ends_with(':');
    let joined = if base == "." {
        rel
    } else if drive_only || base.ends_with(sep) {
        format!("{base}{rel}")
    } else {
        format!("{base}{sep}{rel}")
    };
    PathBuf::from(path_str(&joined))
}

/// The browsers found for the current user, `env` giving the environment's variables.
pub fn detect(env: &dyn Fn(&str) -> Option<OsString>) -> Vec<Browser> {
    let mut found = Vec::new();
    for (name, base, rel, single) in BROWSERS {
        let Some(root) = env(base).filter(|r| !r.is_empty()) else {
            continue;
        };
        let folder = folder_of(&root.to_string_lossy(), rel);
        if !folder.join("Local State").is_file() {
            continue;
        }
        found.push(Browser {
            browser: name.into(),
            running: folder.join("lockfile").exists(),
            profiles: profiles_of(&folder, single),
            folder,
        });
    }
    found
}

/// The browsers as Python held them (`list[dict]`), the keys in this order.
fn to_value(found: &[Browser]) -> Value {
    let profile = |p: &Profile| {
        Value::map([
            ("folder", Value::Str(p.folder.clone())),
            ("name", Value::Str(p.name.clone())),
        ])
    };
    Value::List(
        found
            .iter()
            .map(|b| {
                Value::map([
                    ("browser", Value::str(&b.browser)),
                    ("folder", Value::from(b.folder.to_string_lossy().into_owned())),
                    ("running", Value::Bool(b.running)),
                    ("profiles", Value::List(b.profiles.iter().map(profile).collect())),
                ])
            })
            .collect(),
    )
}

/// What `detect --json` prints, without the line end: `json.dumps(found, indent=2, ensure_ascii=False)` written by
/// Python's `print` in UTF-8 (a lone surrogate as `?`).
pub fn to_json(found: &[Browser]) -> Vec<u8> {
    let style = pyjson::Style::default().indent(2).ensure_ascii(false);
    Text::from_wtf8(pyjson::dumps_bytes(&to_value(found), style)).utf8_replace()
}

/// What `detect` prints for a person, in UTF-8 as Python's `print` wrote it (a lone surrogate as `?`).
pub fn to_text(found: &[Browser]) -> Vec<u8> {
    let mut out = Vec::new();
    for b in found {
        let state = if b.running {
            " (running: close it before an import)"
        } else {
            ""
        };
        out.extend(format!("{}{state}: {} profile(s)\n", b.browser, b.profiles.len()).bytes());
        for p in &b.profiles {
            out.extend_from_slice(b"  ");
            out.extend(p.folder.utf8_replace());
            out.extend_from_slice(b": ");
            out.extend(p.name.utf8_replace());
            out.push(b'\n');
        }
    }
    if found.is_empty() {
        out.extend_from_slice(b"no browser of the Chromium family was found for this user\n");
    }
    out
}

#[cfg(test)]
mod tests;
