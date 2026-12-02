// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! `audit()` of tools/release/package_audit.py (ROADMAP P2.6, P2.20, P2.21), which the Linux package check reads
//! a package's file list with. A package must contain the Thoron program and must not contain Google's Widevine
//! module, any file or folder named after Thorium (licence and credit texts excepted), or upstream-only extras
//! (the thor_ver marker of Thorium's updater, the prebuilt pak tool, the developer test shell).

use std::sync::OnceLock;

use regex::Regex;

use crate::error::{Error, Result};
use crate::py;

pub const PLATFORMS: [&str; 2] = ["win", "linux"];

struct Rules {
    widevine: Regex,
    thorium: Regex,
    text_ok: Regex,
    upstream_only: Regex,
    program_win: Regex,
    program_linux: Regex,
}

fn rules() -> &'static Rules {
    static RULES: OnceLock<Rules> = OnceLock::new();
    RULES.get_or_init(|| {
        let re = |pattern: &str| Regex::new(pattern).expect("a fixed pattern");
        Rules {
            widevine: re(r"(?i)widevine"),
            thorium: re(r"(?i)thorium"),
            text_ok: re(r"(?i)(credits|licen[cs]e|notice|copying)[^/]*$"),
            upstream_only: re(r"(?i)(^|/)(thor_ver|pak|pak\.exe|content_shell\.pak|shell_resources\.pak)$"),
            program_win: re(r"(?i)(^|/)thoron\.exe$"),
            program_linux: re(r"(^|/)opt/kuchisofts/thoron/thoron$"),
        }
    })
}

fn norm(path: &str) -> String {
    let path = path.replace('\\', "/");
    py::strip(&path).trim_start_matches(['.', '/']).to_string()
}

/// Problems with a package's file list (empty when it is fine); [`Error::Value`] for a platform that is not one.
pub fn audit(names: &[&str], platform: &str) -> Result<Vec<String>> {
    if !PLATFORMS.contains(&platform) {
        return Err(Error::Value(format!(
            "unknown platform {}",
            thoron_common::python::repr(platform)
        )));
    }
    let r = rules();
    let mut problems = Vec::new();
    let paths: Vec<String> = names
        .iter()
        .filter(|n| !py::strip(n).is_empty())
        .map(|n| norm(n))
        .collect();
    for p in &paths {
        if r.widevine.is_match(p) {
            problems.push(format!("Widevine must not be bundled: {p}"));
        } else if r.upstream_only.is_match(p) {
            problems.push(format!("upstream-only file: {p}"));
        } else if r.thorium.is_match(p) && !r.text_ok.is_match(p) {
            problems.push(format!("named after Thorium: {p}"));
        }
    }
    let program = if platform == "win" {
        &r.program_win
    } else {
        &r.program_linux
    };
    if !paths.iter().any(|p| program.is_match(p)) {
        let want = if platform == "win" {
            "thoron.exe"
        } else {
            "opt/kuchisofts/thoron/thoron"
        };
        problems.push(format!("the program {want} is missing"));
    }
    Ok(problems)
}
