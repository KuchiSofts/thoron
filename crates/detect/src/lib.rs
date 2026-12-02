// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! Which browsers of the Chromium family this Windows user has, and their profiles (ROADMAP P3.13, I9).
//!
//! What an import offers is found here: Thorium, Chrome, Edge, Brave, Vivaldi, Opera, Opera GX and Chromium,
//! each in the folders of the current user only (never another user's, never a system-wide one), with the
//! profiles its `Local State` lists. A browser counts as running while its `lockfile` exists, so an import can
//! ask for it to be closed first (it never closes it). Nothing is read beyond `Local State` and the profile
//! folders' names.

use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};

use serde_json::Value;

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

/// One profile: its folder's name and the name the person gave it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Profile {
    pub folder: String,
    pub name: String,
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
    // another browser's file: any part of it may have another shape than the browser writes, or none
    let Ok(state) = fs::read(&state_file)
        .map_err(|_| ())
        .and_then(|b| serde_json::from_slice::<Value>(&b).map_err(|_| ()))
    else {
        return Vec::new();
    };
    let Some(cache) = state
        .get("profile")
        .and_then(|p| p.get("info_cache"))
        .and_then(Value::as_object)
    else {
        return Vec::new();
    };
    let mut folders: Vec<&String> = cache.keys().collect();
    folders.sort();
    let mut out = Vec::new();
    for folder in folders {
        let info = &cache[folder];
        if !info.is_object() || folder.contains('/') || folder.contains('\\') || folder == "." || folder == ".." {
            continue;
        }
        if user_data.join(folder).join("Preferences").is_file() {
            out.push(Profile {
                folder: folder.clone(),
                name: shown_name(info.get("name"), folder),
            });
        }
    }
    out
}

/// The name a profile shows: its own, at most 100 characters, or its folder's when it has none.
fn shown_name(name: Option<&Value>, folder: &str) -> String {
    let text = match name {
        Some(Value::String(s)) if !s.is_empty() => s.clone(),
        Some(Value::Number(n)) if n.as_f64() != Some(0.0) => n.to_string(),
        Some(Value::Bool(true)) => "True".into(),
        _ => folder.to_string(),
    };
    text.chars().take(100).collect()
}

/// The browsers found for the current user, `env` giving the environment's variables.
pub fn detect(env: &dyn Fn(&str) -> Option<OsString>) -> Vec<Browser> {
    let mut found = Vec::new();
    for (name, base, rel, single) in BROWSERS {
        let Some(root) = env(base).filter(|r| !r.is_empty()) else {
            continue;
        };
        let mut folder = PathBuf::from(root);
        folder.extend(rel.split('/'));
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

/// What `detect --json` prints: the browsers as a JSON list, indented by two spaces, keys in this order.
pub fn to_json(found: &[Browser]) -> String {
    let text = |s: &str| serde_json::to_string(s).unwrap_or_default();
    if found.is_empty() {
        return "[]".into();
    }
    let mut out = String::from("[\n");
    for (i, b) in found.iter().enumerate() {
        out += &format!(
            "  {{\n    \"browser\": {},\n    \"folder\": {},\n    \"running\": {},\n    \"profiles\": ",
            text(&b.browser),
            text(&b.folder.to_string_lossy()),
            b.running
        );
        if b.profiles.is_empty() {
            out += "[]";
        } else {
            out += "[\n";
            for (j, p) in b.profiles.iter().enumerate() {
                out += &format!(
                    "      {{\n        \"folder\": {},\n        \"name\": {}\n      }}{}\n",
                    text(&p.folder),
                    text(&p.name),
                    if j + 1 < b.profiles.len() { "," } else { "" }
                );
            }
            out += "    ]";
        }
        out += &format!("\n  }}{}\n", if i + 1 < found.len() { "," } else { "" });
    }
    out + "]"
}

/// What `detect` prints for a person.
pub fn to_text(found: &[Browser]) -> String {
    let mut out = String::new();
    for b in found {
        let state = if b.running {
            " (running: close it before an import)"
        } else {
            ""
        };
        out += &format!("{}{state}: {} profile(s)\n", b.browser, b.profiles.len());
        for p in &b.profiles {
            out += &format!("  {}: {}\n", p.folder, p.name);
        }
    }
    if found.is_empty() {
        out += "no browser of the Chromium family was found for this user\n";
    }
    out
}

#[cfg(test)]
mod tests;
