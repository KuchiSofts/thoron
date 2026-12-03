// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The parts of Thoron's release tools the portable checks build their packages with: `tools/release/portable.py`
//! (build and audit) with the .zip writer and reader and the deflate it needs. These files are those of the
//! release tools' own crate (crates/release, `thoron-release`), taken as they are; once that crate is in the
//! workspace, the checks use it instead and this folder goes.

pub mod deflate;
pub mod portable;
pub mod py;
pub mod zip;

use std::path::Path;

/// `delta.is_version`: four numbers with dots, as a version folder is named.
pub fn is_version(text: &str) -> bool {
    let text = text.strip_suffix('\n').unwrap_or(text);
    let parts: Vec<&str> = text.split('.').collect();
    parts.len() == 4
        && parts
            .iter()
            .all(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()))
}

/// `path.relative_to(root).as_posix()`.
pub fn relative(path: &Path, root: &Path) -> String {
    let rel = path.strip_prefix(root).unwrap_or(path);
    rel.components()
        .map(|c| c.as_os_str().to_string_lossy().into_owned())
        .collect::<Vec<_>>()
        .join("/")
}

/// `package_audit.audit(names, platform)` (tools/release/package_audit.py), as thoron-qa has it.
pub mod package_audit {
    pub fn audit(names: &[String], platform: &str) -> Vec<String> {
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        thoron_qa::package_audit::audit(&names, platform).unwrap_or_default()
    }
}
