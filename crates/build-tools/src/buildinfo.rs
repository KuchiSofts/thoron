// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! Write BUILDINFO.json: exactly what a Thoron build was made from, with no personal data. Every path is written
//! relative to the build root (`<build_root>/...`); any path inside a user directory is replaced by `<redacted>`.

use std::path::{Path, PathBuf};
use std::process::Command;

use regex::Regex;

use crate::py::{self, Failure, Result};
use thoron_common::pyargs::{Opt, Parser};
use thoron_common::pyjson::{self, Style, Value};

pub const DESCRIPTION: &str = "\
Write BUILDINFO.json: exactly what a Thoron build was made from, with no personal data.

Every path is written relative to the build root (`<build_root>/...`); any path inside a user
directory is replaced by `<redacted>`.

It names the source a release is built from (ROADMAP L.2): `source_tag` is the tag of this repository the
build is released under (`v` and Thoron's own version; null while that version is not set), `thoron_commit`
the commit the tag is put on, and `chromium_tag` Chromium's own version, which is its tag. The release
script refuses a build whose record does not name them.
    thoron-build buildinfo --root C:\\thoron-build --src C:\\thoron-build\\chromium\\src
        --repo . --upstream-ref \"gz83 M156.0.8078.28 de9a1bc6\" --variant win-x64-avx2
        --args out\\thoron\\args.gn --toolchain toolchain.json --started EPOCH --finished EPOCH --out BUILDINFO.json";

/// A user folder at the start of a path.
const USER_DIR: &str = r"(?i)^(?:[a-z]:/+users/|/home/|/users/|/mnt/[a-z]/users/)"; // privacy-check: allow
/// A user-folder path anywhere in a string, with either slash style (also JSON-escaped backslashes). Python's
/// `(?<![\w.])` before `/users/` is checked by hand (the group marks that branch). // privacy-check: allow
const USER_PATH: &str = concat!(
    r#"(?i)(?:[a-z]:[\\/]+users[\\/]+|/home/|(/users/)"#, // privacy-check: allow
    r#"|/mnt/[a-z]/users/)[^\s\x1c-\x1f"'<>|,;]*"#,       // privacy-check: allow
);

fn user_path_re() -> Regex {
    Regex::new(USER_PATH).expect("user path")
}

/// Python's `\w`: a letter, a digit or "_".
fn is_word(c: char) -> bool {
    c == '_'
        || Regex::new(r"^[\p{L}\p{N}]$")
            .expect("word")
            .is_match(c.encode_utf8(&mut [0; 4]))
}

/// The user-folder paths in `text`, as Python's search finds them: (start, end) in bytes.
fn user_paths(text: &str) -> Vec<(usize, usize)> {
    let re = user_path_re();
    let mut found = Vec::new();
    let mut pos = 0;
    while pos <= text.len() {
        let Some(caps) = re.captures_at(text, pos) else { break };
        let m = caps.get(0).expect("match");
        let rejected = caps.get(1).is_some()
            && text[..m.start()]
                .chars()
                .next_back()
                .is_some_and(|c| is_word(c) || c == '.');
        if rejected {
            pos = m.start() + text[m.start()..].chars().next().map_or(1, char::len_utf8);
            continue;
        }
        found.push((m.start(), m.end()));
        pos = if m.end() > m.start() { m.end() } else { m.end() + 1 };
    }
    found
}

fn replace_spans(text: &str, spans: &[(usize, usize)], with: &str) -> String {
    let mut out = String::new();
    let mut last = 0;
    for (start, end) in spans {
        out.push_str(&text[last..*start]);
        out.push_str(with);
        last = *end;
    }
    out.push_str(&text[last..]);
    out
}

/// Makes every build-root path relative (`<build_root>`) and hides every user-folder path, anywhere.
pub fn scrub(text: &str, build_root: &str) -> String {
    let parts: Vec<&str> = Regex::new(r"[\\/]+")
        .expect("sep")
        .split(build_root)
        .filter(|p| !p.is_empty())
        .collect();
    let mut text = text.to_string();
    if !parts.is_empty() {
        let pattern = format!(
            "(?i){}",
            parts
                .iter()
                .map(|p| regex::escape(p))
                .collect::<Vec<_>>()
                .join(r"[\\/]+")
        );
        let root = Regex::new(&pattern).expect("root");
        // Python's (?![^\\/\s"']): the root ends where the text does, or at a separator, a space or a quote
        let ends_well =
            |c: Option<char>| c.is_none_or(|c| c == '\\' || c == '/' || py::is_space(c) || c == '"' || c == '\'');
        let mut spans = Vec::new();
        let mut pos = 0;
        while pos <= text.len() {
            let Some(m) = root.find_at(&text, pos) else { break };
            if ends_well(text[m.end()..].chars().next()) {
                spans.push((m.start(), m.end()));
                pos = m.end().max(m.start() + 1);
            } else {
                pos = m.start() + text[m.start()..].chars().next().map_or(1, char::len_utf8);
            }
        }
        text = replace_spans(&text, &spans, "<build_root>");
    }
    let spans = user_paths(&text);
    replace_spans(&text, &spans, "<redacted>")
}

fn scrub_all(value: &Value, build_root: &str) -> Value {
    match value {
        Value::Str(s) => Value::from(scrub(&s.to_string_lossy(), build_root)),
        Value::List(items) => Value::List(items.iter().map(|v| scrub_all(v, build_root)).collect()),
        Value::Map(pairs) => Value::Map(
            pairs
                .iter()
                .map(|(k, v)| (k.clone(), scrub_all(v, build_root)))
                .collect(),
        ),
        other => other.clone(),
    }
}

fn version_fields(src: &Path) -> Result<Vec<(String, String)>> {
    let text = py::read_text(&src.join("chrome").join("VERSION"))?;
    let mut fields: Vec<(String, String)> = Vec::new();
    for word in py::split(&text) {
        if let Some((k, v)) = word.split_once('=') {
            match fields.iter_mut().find(|(key, _)| key == k) {
                Some(pair) => pair.1 = v.to_string(),
                None => fields.push((k.to_string(), v.to_string())),
            }
        }
    }
    Ok(fields)
}

fn field<'a>(fields: &'a [(String, String)], key: &str) -> Option<&'a str> {
    fields.iter().find(|(k, _)| k == key).map(|(_, v)| v.as_str())
}

pub fn chromium_version(src: &Path) -> Result<String> {
    let fields = version_fields(src)?;
    let mut parts = Vec::new();
    for key in ["MAJOR", "MINOR", "BUILD", "PATCH"] {
        parts.push(
            field(&fields, key)
                .ok_or_else(|| Failure::new("KeyError", py::repr(key)))?
                .to_string(),
        );
    }
    Ok(parts.join("."))
}

/// (Chromium version, rebuild) of a Thoron version (`split` of `thoron-release version`).
pub fn split_version(thoron: &str) -> Result<(String, i128)> {
    let error = |m: String| Failure::new("tools.release.version.VersionError", m);
    let re = Regex::new(r"^(\d{1,5})\.(\d{1,5})\.(\d{1,5})\.(\d{1,5})\n?$").expect("version");
    let caps = re
        .captures(thoron)
        .ok_or_else(|| error(format!("not a four-part version: {}", py::repr(thoron))))?;
    let parts: Vec<i128> = (1..=4).map(|i| py::int(&caps[i]).unwrap_or(0)).collect();
    if parts.iter().any(|p| *p > 65535) {
        return Err(error(format!("{thoron}: each part must be at most 65535")));
    }
    Ok((
        format!("{}.{}.{}.{}", parts[0], parts[1], parts[2], parts[3] / 100),
        parts[3] % 100,
    ))
}

/// Chromium's own version, which is the tag its source is fetched by. A tree converted to a Thoron version carries
/// the rebuild in the last number (`thoron-release version`); this takes it out again.
pub fn chromium_tag(src: &Path) -> Result<String> {
    let version = chromium_version(src)?;
    if field(&version_fields(src)?, "THORON_REBUILD").is_some() {
        return Ok(split_version(&version)?.0);
    }
    Ok(version)
}

/// The tag of this repository the build is released under; None while Thoron's own version is not set.
pub fn source_tag(src: &Path) -> Result<Option<String>> {
    let fields = version_fields(src)?;
    Ok(field(&fields, "THORON_VERSION")
        .filter(|v| !v.is_empty())
        .map(|v| format!("v{v}")))
}

fn strip_comment(line: &str) -> &str {
    let mut in_string = false;
    for (i, c) in line.char_indices() {
        if c == '"' {
            in_string = !in_string;
        } else if c == '#' && !in_string {
            return &line[..i];
        }
    }
    line
}

fn arg_lines(args_text: &str) -> Vec<String> {
    py::splitlines(args_text)
        .into_iter()
        .map(|l| py::split(strip_comment(l)).join(" "))
        .filter(|l| !l.is_empty())
        .collect()
}

pub fn gn_args_digest(args_text: &str) -> String {
    let mut lines = arg_lines(args_text);
    lines.sort();
    thoron_common::sha256::hex(&thoron_common::sha256::digest(lines.join("\n").as_bytes()))
}

pub fn redact(path: &str, build_root: &str) -> String {
    let norm = path.replace('\\', "/");
    let root = build_root.replace('\\', "/").trim_end_matches('/').to_string();
    let (low, root_low) = (norm.to_lowercase(), root.to_lowercase());
    if low == root_low || low.starts_with(&format!("{root_low}/")) {
        return format!("<build_root>{}", py::tail_from(&norm, root.chars().count()));
    }
    if Regex::new(USER_DIR).expect("user dir").is_match(&norm) {
        return "<redacted>".into();
    }
    path.to_string()
}

fn git(repo: &Path, args: &[&str]) -> Result<Option<String>> {
    let mut cmd = Command::new("git");
    cmd.arg("-C").arg(py::show(repo)).args(args);
    let out = py::run(cmd, None)?;
    if !out.status.success() {
        return Ok(None);
    }
    Ok(Some(
        py::strip(&py::universal_newlines(&String::from_utf8_lossy(&out.stdout))).to_string(),
    ))
}

fn utc(epoch: f64) -> Result<String> {
    let seconds = py::utc_seconds(epoch).ok_or_else(|| {
        if epoch.is_nan() {
            Failure::new("ValueError", "Invalid value NaN (not a number)")
        } else {
            Failure::new("OverflowError", "timestamp out of range for platform time_t")
        }
    })?;
    if let Some(failure) = py::utc_range_error(seconds) {
        return Err(failure);
    }
    let (y, mo, d, h, mi, s) = py::civil(seconds);
    Ok(format!("{y:04}-{mo:02}-{d:02}T{h:02}:{mi:02}:{s:02}Z"))
}

/// `int(finished - started)`, exact like Python's int of a float.
fn whole_seconds(duration: f64) -> Result<Value> {
    if duration.is_nan() {
        return Err(Failure::new("ValueError", "cannot convert float NaN to integer"));
    }
    if duration.is_infinite() {
        return Err(Failure::new(
            "OverflowError",
            "cannot convert float infinity to integer",
        ));
    }
    let whole = duration.trunc();
    Ok(Value::Int(if whole == 0.0 {
        "0".into()
    } else {
        format!("{whole:.0}")
    }))
}

/// What Python's `platform` and `os` say about this computer: (system, release, logical processors).
pub fn host() -> (String, String, Option<u32>) {
    #[cfg(windows)]
    {
        windows_host()
    }
    #[cfg(not(windows))]
    {
        let release = std::fs::read_to_string("/proc/sys/kernel/osrelease").unwrap_or_default();
        extern "C" {
            fn sysconf(name: i32) -> i64;
        }
        const SC_NPROCESSORS_ONLN: i32 = 84;
        // SAFETY: sysconf only reads a system value.
        let cpus = unsafe { sysconf(SC_NPROCESSORS_ONLN) };
        let system = if cfg!(target_os = "linux") {
            "Linux"
        } else {
            std::env::consts::OS
        };
        (
            system.to_string(),
            release.trim_end().to_string(),
            u32::try_from(cpus).ok().filter(|n| *n > 0),
        )
    }
}

#[cfg(windows)]
fn windows_host() -> (String, String, Option<u32>) {
    #[repr(C)]
    struct OsVersionInfoExW {
        size: u32,
        major: u32,
        minor: u32,
        build: u32,
        platform: u32,
        csd: [u16; 128],
        sp_major: u16,
        sp_minor: u16,
        suite: u16,
        product_type: u8,
        reserved: u8,
    }
    #[link(name = "ntdll", kind = "raw-dylib")]
    extern "system" {
        fn RtlGetVersion(info: *mut OsVersionInfoExW) -> i32;
    }
    extern "system" {
        fn GetActiveProcessorCount(group: u16) -> u32;
    }
    let mut info = OsVersionInfoExW {
        size: std::mem::size_of::<OsVersionInfoExW>() as u32,
        major: 0,
        minor: 0,
        build: 0,
        platform: 0,
        csd: [0; 128],
        sp_major: 0,
        sp_minor: 0,
        suite: 0,
        product_type: 0,
        reserved: 0,
    };
    // SAFETY: the structure is sized and owned here; RtlGetVersion only fills it.
    let ok = unsafe { RtlGetVersion(&mut info) } == 0;
    // SAFETY: a plain query; ALL_PROCESSOR_GROUPS counts every logical processor, as os.cpu_count() does.
    let cpus = unsafe { GetActiveProcessorCount(0xffff) };
    let release = if ok {
        windows_release((info.major, info.minor, info.build), info.product_type == 1)
    } else {
        String::new()
    };
    ("Windows".into(), release, (cpus > 0).then_some(cpus))
}

/// platform.release() of a Windows version, from Python 3.12's tables.
pub fn windows_release(version: (u32, u32, u32), client: bool) -> String {
    const CLIENT: [((u32, u32, u32), &str); 11] = [
        ((10, 1, 0), "post11"),
        ((10, 0, 22000), "11"),
        ((6, 4, 0), "10"),
        ((6, 3, 0), "8.1"),
        ((6, 2, 0), "8"),
        ((6, 1, 0), "7"),
        ((6, 0, 0), "Vista"),
        ((5, 2, 3790), "XP64"),
        ((5, 2, 0), "XPMedia"),
        ((5, 1, 0), "XP"),
        ((5, 0, 0), "2000"),
    ];
    const SERVER: [((u32, u32, u32), &str); 10] = [
        ((10, 1, 0), "post2022Server"),
        ((10, 0, 20348), "2022Server"),
        ((10, 0, 17763), "2019Server"),
        ((6, 4, 0), "2016Server"),
        ((6, 3, 0), "2012ServerR2"),
        ((6, 2, 0), "2012Server"),
        ((6, 1, 0), "2008ServerR2"),
        ((6, 0, 0), "2008Server"),
        ((5, 2, 0), "2003Server"),
        ((5, 0, 0), "2000Server"),
    ];
    let table: &[((u32, u32, u32), &str)] = if client { &CLIENT } else { &SERVER };
    table
        .iter()
        .find(|(v, _)| *v <= version)
        .map(|(_, r)| r.to_string())
        .unwrap_or_default()
}

/// The inputs of `collect`.
pub struct Inputs<'a> {
    pub build_root: &'a Path,
    pub src: &'a Path,
    pub thoron_repo: &'a Path,
    pub upstream_ref: &'a str,
    pub variant: &'a str,
    pub args_text: &'a str,
    pub toolchain: &'a Value,
    pub started: f64,
    pub finished: f64,
}

fn optional(value: Option<String>) -> Value {
    value.map_or(Value::Null, Value::from)
}

pub fn collect(i: &Inputs) -> Result<Value> {
    let root = py::show(i.build_root);
    let depot = i.build_root.join("depot_tools");
    let Value::Map(tool_pairs) = i.toolchain else {
        return Err(Failure::new(
            "AttributeError",
            format!("'{}' object has no attribute 'items'", i.toolchain.type_name()),
        ));
    };
    let toolchain = Value::Map(
        tool_pairs
            .iter()
            .map(|(k, v)| {
                (
                    k.clone(),
                    if let Value::Str(s) = v {
                        Value::from(redact(&s.to_string_lossy(), &root))
                    } else {
                        v.clone()
                    },
                )
            })
            .collect(),
    );
    let (system, release, cpus) = host();
    let info = Value::Map(
        vec![
            ("schema".into(), Value::int(1)),
            ("product".into(), Value::str("Thoron")),
            ("variant".into(), Value::str(i.variant)),
            ("chromium_version".into(), Value::from(chromium_version(i.src)?)),
            ("chromium_tag".into(), Value::from(chromium_tag(i.src)?)),
            ("source_tag".into(), optional(source_tag(i.src)?)),
            (
                "thoron_commit".into(),
                optional(git(i.thoron_repo, &["rev-parse", "HEAD"])?),
            ),
            (
                "thoron_dirty".into(),
                Value::Bool(git(i.thoron_repo, &["status", "--porcelain"])?.is_some_and(|s| !s.is_empty())),
            ),
            ("upstream_ref".into(), Value::str(i.upstream_ref)),
            (
                "depot_tools_commit".into(),
                if depot.is_dir() {
                    optional(git(&depot, &["rev-parse", "HEAD"])?)
                } else {
                    Value::Null
                },
            ),
            ("gn_args_sha256".into(), Value::from(gn_args_digest(i.args_text))),
            (
                "gn_args".into(),
                Value::List(arg_lines(i.args_text).into_iter().map(Value::from).collect()),
            ),
            ("toolchain".into(), toolchain),
            (
                "host".into(),
                Value::Map(
                    vec![
                        ("os".into(), Value::from(system)),
                        ("release".into(), Value::from(release)),
                        ("cpus".into(), cpus.map_or(Value::Null, |n| Value::int(n.into()))),
                    ]
                    .into(),
                ),
            ),
            ("started_utc".into(), Value::from(utc(i.started)?)),
            ("finished_utc".into(), Value::from(utc(i.finished)?)),
            ("duration_s".into(), whole_seconds(i.finished - i.started)?),
        ]
        .into(),
    );
    // every string, at any depth, GN args included
    Ok(scrub_all(&info, &root))
}

/// Writes BUILDINFO.json; refuses if a user-folder path survived anywhere.
pub fn write(path: &Path, info: &Value) -> Result<()> {
    let text = pyjson::dumps(info, Style::default().indent(2).sort_keys(true)) + "\n";
    if let Some((start, end)) = user_paths(&text).first() {
        return Err(Failure::new(
            "ValueError",
            format!(
                "refusing to write {}: it contains a user-folder path ({}...)",
                py::show(path),
                py::head(&text[*start..*end], 12)
            ),
        ));
    }
    py::write_bytes(path, text.as_bytes())
}

pub fn parser(prog: &str) -> Parser {
    let mut args: Vec<Opt> = [
        "--root",
        "--src",
        "--repo",
        "--upstream-ref",
        "--variant",
        "--args",
        "--toolchain",
        "--out",
    ]
    .into_iter()
    .map(|name| Opt::value(name).required())
    .collect();
    args.push(Opt::value("--started").required().float());
    args.push(Opt::value("--finished").required().float());
    Parser::new(prog, DESCRIPTION, args)
}

pub fn main(prog: &str, argv: &[String]) -> u8 {
    let p = parser(prog);
    let a = match p.parse(argv) {
        Ok(a) => a,
        Err(stop) => return stop.print() as u8,
    };
    let times: Vec<f64> = ["--started", "--finished"]
        .iter()
        .map(|name| a.float(name).unwrap_or(0.0))
        .collect();
    let path = |name: &str| PathBuf::from(py::path_str(a.get(name).unwrap_or("")));
    let run = || -> Result<String> {
        let toolchain = pyjson::loads(&py::read_text(&path("--toolchain"))?)?;
        let args_text = py::read_text(&path("--args"))?;
        let info = collect(&Inputs {
            build_root: &path("--root"),
            src: &path("--src"),
            thoron_repo: &path("--repo"),
            upstream_ref: a.get("--upstream-ref").unwrap_or(""),
            variant: a.get("--variant").unwrap_or(""),
            args_text: &args_text,
            toolchain: &toolchain,
            started: times[0],
            finished: times[1],
        })?;
        write(&path("--out"), &info)?;
        let shown = |key: &str| info.get(key).map(Value::py_str).unwrap_or_default();
        Ok(format!(
            "wrote {}: {} {} {}, {} s",
            a.get("--out").unwrap_or(""),
            shown("product"),
            shown("chromium_version"),
            shown("variant"),
            shown("duration_s")
        ))
    };
    match run() {
        Ok(line) => {
            println!("{line}");
            0
        }
        Err(failure) => crate::crash(&failure),
    }
}
