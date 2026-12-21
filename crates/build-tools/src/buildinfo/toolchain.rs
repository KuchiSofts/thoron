// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! Tool versions from the build itself. Neither the environment nor a compiler banner is safe to publish.

use std::fs;
use std::path::Path;
use std::process::Command;

use regex::Regex;

use super::{Inputs, Value};
use crate::py::{Failure, Result};

fn error(message: impl Into<String>) -> Failure {
    Failure::new("BuildInfoError", message)
}

fn windows_versions(block: &str, file: &str) -> Result<(String, String, String)> {
    let invalid = || {
        error(format!(
            "{file}: expected one Visual Studio (2022, 2026, 17 or 18), MSVC and Windows SDK in INCLUDE and LIB"
        ))
    };
    // Chromium saves a UTF-8 environment block. PATH may also contain tools inherited from the shell.
    let entries = block.strip_suffix("\0\0").ok_or_else(invalid)?;
    let tools = Regex::new(concat!(
        r"(?i-u)(?:^|/)(?:(?:visual ?studio|vs)[ _-]?)?(2022|2026|17|18)",
        r"(?:/(Community|Professional|Enterprise|BuildTools|Preview|Insiders))?",
        r"/VC/Tools/MSVC/([0-9]+\.[0-9]+\.[0-9]+)(?:/|$)"
    ))
    .expect("Visual Studio tools");
    let kits =
        Regex::new(r"(?i)(?:^|/)(?:Include|Lib)/(10\.0\.[0-9]+\.[0-9]+)/(?:um|ucrt|shared|winrt|cppwinrt)(?:/|$)")
            .expect("Windows SDK");
    let mut compiler = None;
    let mut sdk = None;
    for entry in entries.split('\0') {
        let (name, paths) = entry.split_once('=').ok_or_else(invalid)?;
        if !name.eq_ignore_ascii_case("INCLUDE") && !name.eq_ignore_ascii_case("LIB") {
            continue;
        }
        for path in paths.split(';') {
            let path = path.trim().trim_matches('"').replace('\\', "/");
            if let Some(m) = tools.captures(&path) {
                let year = match &m[1] {
                    "17" | "2022" => "2022",
                    _ => "2026",
                };
                let mut vs = year.to_owned();
                if let Some(edition) = m.get(2) {
                    vs.push(' ');
                    vs.push_str(edition.as_str());
                }
                let version = (vs, m[3].to_owned());
                if compiler
                    .as_ref()
                    .is_some_and(|old: &(String, String)| !old.0.eq_ignore_ascii_case(&version.0) || old.1 != version.1)
                {
                    return Err(invalid());
                }
                compiler = Some(version);
            } else if path.to_ascii_lowercase().contains("/vc/tools/msvc/") {
                // A custom install can hide the VS year. Never let another entry supply it instead.
                return Err(invalid());
            }
            if let Some(m) = kits.captures(&path) {
                if sdk.as_ref().is_some_and(|old| old != &m[1]) {
                    return Err(invalid());
                }
                sdk = Some(m[1].to_owned());
            }
        }
    }
    let (vs, msvc) = compiler.ok_or_else(invalid)?;
    Ok((vs, msvc, sdk.ok_or_else(invalid)?))
}

fn lastchange(text: &str) -> Result<&str> {
    let valid = Regex::new(r"^[0-9a-f]{40}(?:-refs/(?:branch-heads/[0-9]+(?:_[0-9]+)?|heads/main)@\{#[0-9]+\})?$")
        .expect("Chromium revision");
    let mut revisions = text.lines().filter_map(|line| line.strip_prefix("LASTCHANGE="));
    match (revisions.next(), revisions.next()) {
        (Some(revision), None) if valid.is_match(revision) => Ok(revision),
        _ => Err(error("expected one Chromium revision in build/util/LASTCHANGE")),
    }
}

pub(super) fn probe(exe: &Path) -> Result<String> {
    let failed = || error("could not run the Chromium compiler with --version");
    let output = Command::new(exe).arg("--version").output().map_err(|_| failed())?;
    if !output.status.success() {
        return Err(failed());
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

fn version(tool: &str, output: &str) -> Result<String> {
    // Keep the version and, when present, the revision. Drop repository URLs, paths and all other text.
    let pattern = if tool == "rustc" {
        r"^rustc ([0-9]+\.[0-9]+\.[0-9]+(?:-nightly|-dev|-beta(?:\.[0-9]+)?)?)(?: \(([0-9a-f]{7,40}(?: [0-9]{4}-[0-9]{2}-[0-9]{2})?)\))?"
    } else {
        r"^clang version ([0-9]+\.[0-9]+\.[0-9]+(?:git)?)(?: \((?:[^()]* )?([0-9a-f]{7,40})\))?"
    };
    let re = Regex::new(&format!(r"{pattern}(?: |$)")).expect("compiler version");
    let m = re
        .captures(output.lines().next().unwrap_or_default())
        .ok_or_else(|| error(format!("unrecognised {tool} --version output")))?;
    Ok(match m.get(2) {
        Some(hash) => format!("{} ({})", &m[1], hash.as_str()),
        None => m[1].to_owned(),
    })
}

pub(super) fn read(i: &Inputs, args: &str, run: impl Fn(&Path) -> Result<String>) -> Result<Value> {
    let mut parts = i.variant.split('-');
    let (Some(os @ ("win" | "linux")), Some(cpu @ ("x64" | "arm64"))) = (parts.next(), parts.next()) else {
        return Err(error("expected a Windows or Linux x64 or arm64 variant"));
    };
    for (key, val) in crate::release_args::parse(args).map_err(|_| error("cannot read build targets from args.gn"))? {
        let target = match key.as_str() {
            "target_cpu" => cpu,
            "target_os" => os,
            // The record names the tree's compilers, so a build that used others is refused.
            "clang_base_path" | "rust_sysroot_absolute" => {
                return Err(error(format!("args.gn uses a compiler outside the tree ({key})")))
            }
            _ => continue,
        };
        if val != format!("\"{target}\"") {
            return Err(error(format!("args.gn {key} disagrees with --variant")));
        }
    }

    let mut fields = Vec::new();
    let clang = if os == "win" {
        let file = format!("environment.{cpu}");
        let block = fs::read_to_string(i.args.with_file_name(&file))
            .map_err(|_| error(format!("cannot read {file} beside args.gn")))?;
        let (vs, msvc, sdk) = windows_versions(&block, &file)?;
        fields.push(("visual_studio".into(), Value::from(vs)));
        fields.push(("msvc".into(), Value::from(msvc)));
        fields.push(("windows_sdk".into(), Value::from(sdk)));
        "clang-cl"
    } else {
        "clang"
    };
    let src = i
        .src
        .canonicalize()
        .map_err(|_| error("cannot find the Chromium tree"))?;
    let text = fs::read_to_string(src.join("build/util/LASTCHANGE"))
        .map_err(|_| error("cannot read build/util/LASTCHANGE"))?;
    fields.push(("chromium_lastchange".into(), Value::str(lastchange(&text)?)));
    for (name, dir, tool) in [
        ("clang", "third_party/llvm-build/Release+Asserts/bin", clang),
        ("rustc", "third_party/rust-toolchain/bin", "rustc"),
    ] {
        let missing = || error(format!("cannot find {tool} in the Chromium tree"));
        let exe = src.join(dir).join(format!("{tool}{}", std::env::consts::EXE_SUFFIX));
        let exe = exe.canonicalize().map_err(|_| missing())?;
        if !exe.starts_with(&src) || !exe.is_file() {
            return Err(missing());
        }
        let banner = run(&exe).map_err(|_| error(format!("{tool} --version failed")))?;
        fields.push((name.into(), Value::from(version(tool, &banner)?)));
    }
    Ok(Value::Map(fields.into()))
}
