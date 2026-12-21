// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The update manifest, schema 1: build, check, sign and verify (ROADMAP P3.1, P3.2).
//!
//! A release publishes two files: update.json, which names the newest release of a channel and where its
//! packages are, and update.json.sig, the Ed25519 signature of exactly those bytes. The updater in the browser
//! and the small installer hold only the public key. The format, the order of the checks and the reason for each
//! are in docs/update/MANIFEST.md; this program is the reference the C++ updater follows, and it makes the bytes
//! the Python tool made.
//!
//! The private key is the release key (ROADMAP P2.11): 32 bytes in base64, in a file that never enters the
//! repository, the build tree or a log. This program makes no keys and never overwrites a file.

pub mod cases;
pub mod cli;
pub mod client_data;
pub mod python;
pub mod vectors;

use std::fmt;
use std::io::Read;
use std::path::Path;
use thoron_common::pyjson::{self, Text, Value};
use thoron_common::{base64, ed25519, sha256};

pub const SCHEMA: i64 = 1;
pub const MANIFEST_NAME: &str = "update.json";
pub const SIGNATURE_NAME: &str = "update.json.sig";
/// What is signed is this prefix followed by the manifest's bytes. It names the purpose, so a signature the same
/// key made for anything else (the ad blocker's resources, a checksum list, a later schema) is never the
/// signature of a manifest.
pub const SIGNATURE_PREFIX: &[u8] = b"thoron-update-manifest-v1\n";
/// A key statement (ROADMAP P4.7): the new public key (32 bytes), then the signature (64 bytes) of a key the copy
/// already trusts over this prefix and the new key. update.key of a release holds one.
pub const KEY_STATEMENT_PREFIX: &[u8] = b"thoron-update-key-v1\n";
pub const KEY_STATEMENT_BYTES: usize = 96;
pub const MOST_KEY_STATEMENTS: usize = 8;
pub const SIGNATURE_BYTES: usize = 64;
pub const KEY_BYTES: usize = 32;

pub const MAX_MANIFEST_BYTES: usize = 256 * 1024;
pub const MAX_URL_CHARS: usize = 1024;
/// Sizes and the serial: every JSON library reads these exactly.
pub const MAX_INT: i64 = 2_147_483_647;
pub const MAX_DELTAS: usize = 8;
/// No manifest is good for longer than this.
pub const MAX_VALID_SECONDS: i64 = 90 * 86400;
pub const DEFAULT_VALID_DAYS: i64 = 30;
/// How far a copy's clock may be off, either way.
pub const CLOCK_SKEW_SECONDS: i64 = 86400;
/// How far `published` may be ahead of the clock of whoever signs.
pub const SIGNING_SLACK_SECONDS: i64 = 600;
pub const DEFAULT_HOSTS: &[&str] = &["github.com"];
/// 0.0.0.0: the installed version of the installer; no release has it.
const NOTHING_INSTALLED: [u32; 4] = [0; 4];

/// Public keys under which a signature proves nothing: all zero (a key that was never filled in) and the other
/// points of small order, under which a made-up signature fits one message in eight or more. A key is compared
/// with these after the top bit of its last byte is cleared.
pub const WEAK_KEYS: [&str; 7] = [
    "0000000000000000000000000000000000000000000000000000000000000000",
    "0100000000000000000000000000000000000000000000000000000000000000",
    "26e8958fc2b227b045c3f489f2ef98f0d5dfac05d3c63339b13802886d53fc05",
    "c7176a703d4dd84fba3c0b760d10670f2a2053fa2c39ccc64ec7fd7792ac037a",
    "ecffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff7f",
    "edffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff7f",
    "eeffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff7f",
];

pub const OSES: [&str; 2] = ["win", "linux"];
/// avx512 is opt-in (ROADMAP P5.11): in the schema from the start, because a reader refuses a variant it does
/// not know, so one added after the first release would make every older updater refuse the manifest.
pub const VARIANTS: [&str; 8] = [
    "win-x64-avx2",
    "win-x64-sse4",
    "win-x64-avx512",
    "win-arm64-armv8",
    "linux-x64-avx2",
    "linux-x64-sse4",
    "linux-x64-avx512",
    "linux-arm64-armv8",
];
pub const KINDS: [&str; 2] = ["installed", "portable"];
pub const TOP_KEYS: [&str; 11] = [
    "channel",
    "chromium_version",
    "critical",
    "expires",
    "min_updater_version",
    "packages",
    "published",
    "schema",
    "serial",
    "thoron_version",
    "version",
];
pub const FILE_KEYS: [&str; 3] = ["sha256", "size", "url"];

// What a copy of Thoron makes of a manifest (decide, check_update).
/// A newer version, with a package for this copy.
pub const UPDATE: &str = "update";
/// The current manifest names the installed version.
pub const UP_TO_DATE: &str = "up_to_date";
/// The signature does not hold: nothing was read.
pub const BAD_SIGNATURE: &str = "bad_signature";
/// Empty, too long, or signed and still not a manifest of this schema.
pub const MALFORMED: &str = "malformed";
/// A manifest of another channel.
pub const WRONG_CHANNEL: &str = "wrong_channel";
/// Older than a manifest this copy has already accepted.
pub const REPLAYED: &str = "replayed";
/// Dated after this computer's clock.
pub const NOT_YET_VALID: &str = "not_yet_valid";
/// Too old to say what the newest release is.
pub const EXPIRED: &str = "expired";
/// Names a version below the installed one.
pub const DOWNGRADE: &str = "downgrade";
/// This updater may not apply the release.
pub const UPDATER_TOO_OLD: &str = "updater_too_old";
/// A newer version, but nothing for this variant and kind.
pub const NO_PACKAGE: &str = "no_package";
pub const OUTCOMES: [&str; 11] = [
    UPDATE,
    UP_TO_DATE,
    BAD_SIGNATURE,
    MALFORMED,
    WRONG_CHANNEL,
    REPLAYED,
    NOT_YET_VALID,
    EXPIRED,
    DOWNGRADE,
    UPDATER_TOO_OLD,
    NO_PACKAGE,
];
/// Outcomes after which the updater does not know whether this copy is current. None of them is "up to date".
pub const CANNOT_VERIFY: [&str; 7] = [
    BAD_SIGNATURE,
    MALFORMED,
    WRONG_CHANNEL,
    REPLAYED,
    NOT_YET_VALID,
    EXPIRED,
    DOWNGRADE,
];

/// Why something was refused, as the Python tool's exceptions say it.
#[derive(Clone, Debug, PartialEq)]
pub enum Error {
    /// ManifestError: the bytes or the data are not a manifest of this schema; every reason.
    Manifest(Vec<String>),
    /// SignatureError: the signature is not this key's signature of these bytes.
    Signature(String),
    /// ValueError: what the caller gave makes no sense.
    Value(String),
    /// VersionError: not a version.
    Version(String),
    /// OSError: a file could not be read or written (the text as Python words it).
    Os(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Manifest(problems) => f.write_str(&problems.join("; ")),
            Error::Signature(text) | Error::Value(text) | Error::Version(text) | Error::Os(text) => f.write_str(text),
        }
    }
}

impl std::error::Error for Error {}

fn refused(problem: impl Into<String>) -> Error {
    Error::Manifest(vec![problem.into()])
}

// --- times and versions --------------------------------------------------------------------------------------------

fn days_in_month(year: i64, month: i64) -> i64 {
    match month {
        2 if year % 4 == 0 && (year % 100 != 0 || year % 400 == 0) => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

/// Seconds since 1970 of a time written as 2026-12-01T12:00:00Z: UTC, to the second, nothing else. The error is
/// the ValueError's text.
pub fn parse_time(text: &str) -> Result<i64, String> {
    let b = text.as_bytes();
    let digits = |range: std::ops::Range<usize>| b[range].iter().all(u8::is_ascii_digit);
    let shape = b.len() == 20
        && digits(0..4)
        && b[4] == b'-'
        && digits(5..7)
        && b[7] == b'-'
        && digits(8..10)
        && b[10] == b'T'
        && digits(11..13)
        && b[13] == b':'
        && digits(14..16)
        && b[16] == b':'
        && digits(17..19)
        && b[19] == b'Z';
    if !shape {
        return Err("must be a UTC time written like 2026-12-01T12:00:00Z".into());
    }
    let n = |range: std::ops::Range<usize>| text[range].parse::<i64>().unwrap_or(0);
    let (year, month, day) = (n(0..4), n(5..7), n(8..10));
    let (hour, minute, second) = (n(11..13), n(14..16), n(17..19));
    let real = (1..=9999).contains(&year)
        && (1..=12).contains(&month)
        && day >= 1
        && day <= days_in_month(year, month)
        && hour <= 23
        && minute <= 59
        && second <= 59;
    if !real {
        return Err("is not a real date and time".into());
    }
    if year < 1970 {
        return Err("must not be before 1970".into());
    }
    Ok(thoron_common::python::days_from_civil(year, month, day) * 86400 + hour * 3600 + minute * 60 + second)
}

fn parse_time_value(value: &Value) -> Result<i64, String> {
    match value {
        Value::Str(text) => match text.as_str() {
            Some(text) => parse_time(text),
            None => Err("must be a UTC time written like 2026-12-01T12:00:00Z".into()),
        },
        _ => Err("must be a UTC time written like 2026-12-01T12:00:00Z".into()),
    }
}

/// The time as a manifest writes it; the error is the ValueError's text (outside years 1 to 9999).
pub fn format_time(seconds: i64) -> Result<String, String> {
    format_wide(seconds as i128)
}

fn format_wide(seconds: i128) -> Result<String, String> {
    let first = thoron_common::python::days_from_civil(1, 1, 1) as i128 * 86400;
    let last = thoron_common::python::days_from_civil(9999, 12, 31) as i128 * 86400 + 86399;
    if seconds < first || seconds > last {
        return Err(format!("{seconds} seconds since 1970 is not a date"));
    }
    let seconds = seconds as i64;
    let (days, rest) = (seconds.div_euclid(86400), seconds.rem_euclid(86400));
    let (year, month, day, _, _, _) = thoron_common::python::gmtime(days * 86400);
    Ok(format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z",
        rest / 3600,
        rest % 3600 / 60,
        rest % 60
    ))
}

/// A clock reading for a message; a reading outside the calendar must not stop a check.
fn clock(seconds: i128) -> String {
    format_wide(seconds).unwrap_or_else(|text| text)
}

fn is_number(part: &str, longest: usize) -> bool {
    !part.is_empty()
        && part.len() <= longest
        && part.bytes().all(|c| c.is_ascii_digit())
        && (part == "0" || !part.starts_with('0'))
}

/// A build version as `thoron-release version` reads it, accepted only in its one written form (no leading
/// zeros), so that two equal versions are always equal strings. The error is the VersionError's text.
pub fn build_key(text: &str) -> Result<[u32; 4], String> {
    let parts: Vec<&str> = text.split('.').collect();
    if parts.len() != 4 || !parts.iter().all(|part| is_number(part, 5)) {
        return Err("must be a build version of four numbers without leading zeros, like 158.0.8127.3000".into());
    }
    let numbers: Vec<u32> = parts.iter().map(|part| part.parse().unwrap_or(u32::MAX)).collect();
    if numbers.iter().any(|n| *n > 65535) {
        return Err(format!("{text}: each part must be at most 65535"));
    }
    Ok([numbers[0], numbers[1], numbers[2], numbers[3]])
}

fn build_key_value(value: &Value) -> Result<[u32; 4], String> {
    match value.as_str() {
        Some(text) => build_key(text),
        None => build_key(""),
    }
}

pub fn thoron_key(text: &str) -> Result<[u32; 3], String> {
    let parts: Vec<&str> = text.split('.').collect();
    if parts.len() != 3 || !parts.iter().all(|part| is_number(part, 4)) {
        return Err("must be a Thoron version of three numbers without leading zeros, like 0.1.2".into());
    }
    let numbers: Vec<u32> = parts.iter().map(|part| part.parse().unwrap_or(0)).collect();
    Ok([numbers[0], numbers[1], numbers[2]])
}

fn thoron_key_value(value: &Value) -> Result<[u32; 3], String> {
    thoron_key(value.as_str().unwrap_or(""))
}

/// The Chromium version of a build version (the first half of `split` in `thoron-release version`): the last part
/// without its two digits of rebuilds.
pub fn chromium_of(version: &str) -> Result<String, String> {
    let [major, minor, build, wide] = build_key(version)?;
    Ok(format!("{major}.{minor}.{build}.{}", wide / 100))
}

// --- the schema ----------------------------------------------------------------------------------------------------

fn is_label(label: &str) -> bool {
    let b = label.as_bytes();
    let plain = |c: &u8| c.is_ascii_lowercase() || c.is_ascii_digit();
    !b.is_empty() && b.len() <= 63 && plain(&b[0]) && plain(&b[b.len() - 1]) && b.iter().all(|c| plain(c) || *c == b'-')
}

fn is_host(host: &str) -> bool {
    let labels: Vec<&str> = host.split('.').collect();
    labels.len() >= 2 && labels.iter().all(|label| is_label(label))
}

/// The hosts packages may be downloaded from, checked once: a list of at least one host name in lower case.
#[derive(Clone, Debug)]
pub struct Hosts(Vec<String>);

impl Hosts {
    pub fn new<S: AsRef<str>>(allowed: &[S]) -> Result<Hosts, Error> {
        let mut hosts: Vec<String> = allowed.iter().map(|h| h.as_ref().to_string()).collect();
        if hosts.is_empty() || !hosts.iter().all(|h| is_host(h)) {
            return Err(Error::Value(
                "allowed_hosts is a list of at least one host name, each in lower case like github.com".into(),
            ));
        }
        hosts.sort();
        hosts.dedup();
        Ok(Hosts(hosts))
    }

    fn has(&self, host: &str) -> bool {
        self.0.iter().any(|h| h == host)
    }
}

/// A key of the manifest for a message: escaped, in ASCII, and cut short.
fn quoted(name: &Text) -> String {
    let text = pyjson::quote_text(name, pyjson::Style::default());
    if text.len() <= 60 {
        text
    } else {
        format!("{}...", &text[..57])
    }
}

fn plain_name(name: &str) -> bool {
    (1..=40).contains(&name.len())
        && name
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'.' | b'_' | b'-'))
}

/// A key as a step of a path in a message: as it is when it is a plain name, else quoted.
fn shown(name: &Text) -> String {
    match name.as_str() {
        Some(text) if plain_name(text) => text.to_string(),
        _ => quoted(name),
    }
}

fn keys(out: &mut Vec<String>, place: &str, pairs: &[(Text, Value)], required: &[&str], allowed: &[&str]) {
    let at = if place.is_empty() {
        String::new()
    } else {
        format!("{place}: ")
    };
    let mut names: Vec<&Text> = pairs.iter().map(|(k, _)| k).collect();
    names.sort();
    for name in names {
        if !allowed.iter().any(|a| name.as_str() == Some(a)) {
            out.push(format!("{at}unknown key {}", quoted(name)));
        }
    }
    for name in required {
        if !pairs.iter().any(|(k, _)| k.as_str() == Some(name)) {
            out.push(format!("{at}missing key {}", quoted(&Text::from(*name))));
        }
    }
}

/// Why a package may not be downloaded from `url`; None when it may.
pub fn url_problem(url: &Value, hosts: &Hosts) -> Option<String> {
    let Value::Str(text) = url else {
        return Some("must be a string".into());
    };
    if text.len() > MAX_URL_CHARS {
        return Some(format!("must be at most {MAX_URL_CHARS} characters"));
    }
    let plain = "must be https://<host>/<path>, with no user name, port, query, fragment, escape or empty segment";
    let Some(rest) = text.as_str().and_then(|t| t.strip_prefix("https://")) else {
        return Some(plain.into());
    };
    let (host, path) = rest.split_at(rest.find('/').unwrap_or(rest.len()));
    let host_ok = !host.is_empty()
        && host
            .bytes()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'.' || c == b'-');
    let segments: Vec<&str> = path.split('/').skip(1).collect();
    let path_ok = !path.is_empty()
        && segments.iter().all(|segment| {
            !segment.is_empty()
                && segment
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'.' | b'_' | b'~' | b'+' | b'-'))
        });
    if !host_ok || !path_ok {
        return Some(plain.into());
    }
    if segments.iter().any(|segment| *segment == "." || *segment == "..") {
        return Some("must not have \".\" or \"..\" as a path segment".into());
    }
    if !hosts.has(host) {
        return Some(format!(
            "host {} is not on the allow-list ({})",
            shown(&Text::from(host)),
            hosts.0.join(", ")
        ));
    }
    None
}

fn file(out: &mut Vec<String>, place: &str, entry: &Value, hosts: &Hosts) {
    let Value::Map(pairs) = entry else {
        out.push(format!("{place}: must be an object with url, size and sha256"));
        return;
    };
    keys(out, place, pairs, &FILE_KEYS, &FILE_KEYS);
    if let Some(url) = entry.get("url") {
        if let Some(problem) = url_problem(url, hosts) {
            out.push(format!("{place}/url: {problem}"));
        }
    }
    if let Some(size) = entry.get("size") {
        if !size.as_int().is_some_and(|n| 0 < n && n <= MAX_INT) {
            out.push(format!(
                "{place}/size: must be a whole number of bytes from 1 to {MAX_INT}"
            ));
        }
    }
    if let Some(digest) = entry.get("sha256") {
        let ok = digest
            .as_str()
            .is_some_and(|d| d.len() == 64 && d.bytes().all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c)));
        if !ok {
            out.push(format!("{place}/sha256: must be 64 lower-case hex digits"));
        }
    }
}

fn deltas(out: &mut Vec<String>, place: &str, deltas: &Value, version: Option<[u32; 4]>, hosts: &Hosts) {
    let pairs = match deltas {
        Value::Map(pairs) if (1..=MAX_DELTAS).contains(&pairs.len()) => pairs,
        _ => {
            out.push(format!(
                "{place}: must hold 1 to {MAX_DELTAS} deltas, each under the version it applies from (leave the \
                 key out when there are none)"
            ));
            return;
        }
    };
    for (base, entry) in pairs {
        let at = format!("{place}/{}", shown(base));
        let base_key = match build_key(base.as_str().unwrap_or("")) {
            Ok(key) => key,
            Err(error) => {
                out.push(format!("{at}: {error}"));
                continue;
            }
        };
        if base_key == NOTHING_INSTALLED {
            out.push(format!(
                "{at}: a delta applies from a release; 0.0.0.0 stands for nothing installed"
            ));
        } else if version.is_some_and(|v| base_key >= v) {
            out.push(format!(
                "{at}: a delta applies from a version lower than the manifest's version"
            ));
        }
        file(out, &at, entry, hosts);
    }
}

fn packages(out: &mut Vec<String>, packages: &Value, version: Option<[u32; 4]>, hosts: &Hosts) {
    let pairs = match packages {
        Value::Map(pairs) if !pairs.is_empty() => pairs,
        _ => {
            out.push("packages: must be an object with at least one variant".into());
            return;
        }
    };
    for (variant, kinds) in pairs {
        let place = format!("packages/{}", shown(variant));
        if !VARIANTS.iter().any(|v| variant.as_str() == Some(v)) {
            out.push(format!(
                "{place}: unknown variant (the names are in MANIFEST.md, section 4)"
            ));
            continue;
        }
        let kinds = match kinds {
            Value::Map(kinds) if !kinds.is_empty() => kinds,
            _ => {
                out.push(format!("{place}: must be an object with installed, portable or both"));
                continue;
            }
        };
        for (kind, package) in kinds {
            let at = format!("{place}/{}", shown(kind));
            if !KINDS.iter().any(|k| kind.as_str() == Some(k)) {
                out.push(format!("{at}: unknown package kind (known: {})", KINDS.join(", ")));
            } else if let Value::Map(fields) = package {
                keys(out, &at, fields, &["full"], &["deltas", "full"]);
                if let Some(full) = package.get("full") {
                    file(out, &format!("{at}/full"), full, hosts);
                }
                if let Some(found) = package.get("deltas") {
                    deltas(out, &format!("{at}/deltas"), found, version, hosts);
                }
            } else {
                out.push(format!(
                    "{at}: must be an object with full and, when there are any, deltas"
                ));
            }
        }
    }
}

/// UTC day of a valid time text, as a number: 20261201.
fn day(time_text: &str) -> i64 {
    format!("{}{}{}", &time_text[0..4], &time_text[5..7], &time_text[8..10])
        .parse()
        .unwrap_or(0)
}

/// Every reason `data` (a manifest as parsed JSON) is not a schema 1 manifest; empty when it is one.
pub fn problems(data: &Value, hosts: &Hosts) -> Vec<String> {
    let Value::Map(pairs) = data else {
        return vec!["a manifest is one JSON object".into()];
    };
    let mut out = Vec::new();
    keys(&mut out, "", pairs, &TOP_KEYS, &TOP_KEYS);
    if let Some(schema) = data.get("schema") {
        if schema.as_int() != Some(SCHEMA) {
            out.push(format!("schema: must be {SCHEMA}"));
        }
    }
    if let Some(channel) = data.get("channel") {
        if !channel.as_str().is_some_and(is_channel) {
            out.push("channel: must be a lower-case name like \"stable\" (letters, digits, \"-\"; at most 32)".into());
        }
    }
    if let Some(critical) = data.get("critical") {
        if !matches!(critical, Value::Bool(_)) {
            out.push("critical: must be true or false".into());
        }
    }
    let mut version_of = |name: &str, thoron: bool| -> Option<Vec<u32>> {
        let value = data.get(name)?;
        let read = if thoron {
            thoron_key_value(value).map(|k| k.to_vec())
        } else {
            build_key_value(value).map(|k| k.to_vec())
        };
        match read {
            Ok(key) => Some(key),
            Err(error) => {
                out.push(format!("{name}: {error}"));
                None
            }
        }
    };
    let version = version_of("version", false);
    let chromium = version_of("chromium_version", false);
    let minimum = version_of("min_updater_version", false);
    version_of("thoron_version", true);
    if version.as_deref() == Some(&NOTHING_INSTALLED[..]) {
        out.push("version: 0.0.0.0 stands for nothing installed and is no release".into());
    }
    if version.is_some() && chromium.is_some() {
        let written = data.get("version").and_then(Value::as_str).unwrap_or("");
        let named = data.get("chromium_version").and_then(Value::as_str).unwrap_or("");
        let of = chromium_of(written).unwrap_or_default();
        if of != named {
            out.push(format!(
                "chromium_version: build {written} is Chromium {of}, not {named}"
            ));
        }
    }
    if let (Some(version), Some(minimum)) = (&version, &minimum) {
        if minimum > version {
            out.push("min_updater_version: must not be higher than version".into());
        }
    }
    let mut time_of = |name: &str| -> Option<i64> {
        match parse_time_value(data.get(name)?) {
            Ok(seconds) => Some(seconds),
            Err(error) => {
                out.push(format!("{name}: {error}"));
                None
            }
        }
    };
    let published = time_of("published");
    let expires = time_of("expires");
    if let (Some(published), Some(expires)) = (published, expires) {
        if expires <= published {
            out.push("expires: must be later than published".into());
        } else if expires - published > MAX_VALID_SECONDS {
            out.push(format!(
                "expires: must be at most {} days after published",
                MAX_VALID_SECONDS / 86400
            ));
        }
    }
    if let Some(serial) = data.get("serial") {
        match serial.as_int() {
            Some(n) if 0 < n && n <= MAX_INT => {
                if published.is_some() {
                    let written = data.get("published").and_then(Value::as_str).unwrap_or("");
                    if n.div_euclid(100) != day(written) {
                        out.push("serial: must be the UTC day of published and two more digits (YYYYMMDDNN)".into());
                    }
                }
            }
            _ => out.push(format!("serial: must be a whole number from 1 to {MAX_INT}")),
        }
    }
    if let Some(found) = data.get("packages") {
        let version = version.map(|v| [v[0], v[1], v[2], v[3]]);
        packages(&mut out, found, version, hosts);
    }
    out
}

fn is_channel(text: &str) -> bool {
    let b = text.as_bytes();
    !b.is_empty()
        && b.len() <= 32
        && b[0].is_ascii_lowercase()
        && b[1..]
            .iter()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || *c == b'-')
}

// --- bytes ---------------------------------------------------------------------------------------------------------

/// The one way a manifest is written: keys sorted, two spaces a level, LF, ASCII, one LF at the end.
pub fn canonical(data: &Value) -> Result<Vec<u8>, Error> {
    match pyjson::dumps_finite(data, pyjson::Style::default().indent(2).sort_keys(true)) {
        Ok(text) => Ok(format!("{text}\n").into_bytes()),
        Err(x) => Err(Error::Value(pyjson::not_compliant(x))),
    }
}

/// The bytes of a manifest; a refusal when `data` is not one.
pub fn serialize(data: &Value, hosts: &Hosts) -> Result<Vec<u8>, Error> {
    let found = problems(data, hosts);
    if !found.is_empty() {
        return Err(Error::Manifest(found));
    }
    let raw = canonical(data)?;
    check_length(&raw)?;
    Ok(raw)
}

fn check_length(manifest: &[u8]) -> Result<(), Error> {
    if manifest.is_empty() || manifest.len() > MAX_MANIFEST_BYTES {
        return Err(refused(format!(
            "a manifest is 1 to {MAX_MANIFEST_BYTES} bytes, not {}",
            manifest.len()
        )));
    }
    Ok(())
}

/// The content of manifest bytes, or a refusal. This reads the bytes as data, so an updater reaches it only
/// through verify(); alone it serves the release tooling, before there is a signature.
pub fn parse(manifest: &[u8], hosts: &Hosts) -> Result<Value, Error> {
    check_length(manifest)?;
    if let Some(at) = manifest.iter().position(|b| *b != b'\n' && !(0x20..=0x7e).contains(b)) {
        // the byte is named only when it is a usual slip; the file may be another one, given by mistake
        let what = match manifest[at] {
            0x0D => "a CR (line ends are LF alone)",
            0x09 => "a tab",
            _ => "a byte that is no text",
        };
        return Err(refused(format!(
            "offset {at}: {what}; only printable ASCII and LF are allowed"
        )));
    }
    let text = std::str::from_utf8(manifest).unwrap_or("");
    let strict = pyjson::Read {
        whole_numbers: true,
        single_keys: true,
        ..pyjson::Read::default()
    };
    let data = match pyjson::loads_with(text, strict) {
        Ok(data) => data,
        // the number itself is not repeated: the file may be something else, given by mistake
        Err(pyjson::Error::NotWhole) => return Err(refused("a number that is not a whole number written in digits")),
        Err(pyjson::Error::Duplicate(key)) => return Err(refused(format!("duplicate key {}", quoted(&key)))),
        Err(error) => return Err(refused(format!("not JSON: {error}"))),
    };
    let found = problems(&data, hosts);
    if !found.is_empty() {
        return Err(Error::Manifest(found));
    }
    if canonical(&data)? != manifest {
        return Err(refused(
            "not in canonical form: keys sorted, two spaces a level, LF, one LF at the end",
        ));
    }
    Ok(data)
}

// --- the signature -------------------------------------------------------------------------------------------------

/// What the signature is over: the purpose prefix, then the manifest exactly as published.
pub fn signed_message(manifest: &[u8]) -> Vec<u8> {
    [SIGNATURE_PREFIX, manifest].concat()
}

pub fn public_key_of(private_key: &[u8; 32]) -> [u8; 32] {
    ed25519::public_key(private_key)
}

/// The weak keys as bytes.
pub fn weak_keys() -> Vec<[u8; 32]> {
    WEAK_KEYS
        .iter()
        .map(|text| {
            let mut key = [0u8; 32];
            for (i, byte) in key.iter_mut().enumerate() {
                *byte = u8::from_str_radix(&text[2 * i..2 * i + 2], 16).unwrap_or(0);
            }
            key
        })
        .collect()
}

/// False for what is no key: not 32 bytes, all zero (never filled in), or a point of small order. Under such a
/// key made-up signatures verify, so with it nothing does.
pub fn usable_key(public_key: &[u8]) -> bool {
    let Ok(key) = <[u8; 32]>::try_from(public_key) else {
        return false;
    };
    let mut masked = key;
    masked[31] &= 0x7F;
    !weak_keys().contains(&masked)
}

/// True only when `signature` is this key's signature of exactly these manifest bytes.
pub fn signature_holds(manifest: &[u8], signature: &[u8], public_key: &[u8]) -> bool {
    if signature.len() != SIGNATURE_BYTES || !usable_key(public_key) {
        return false;
    }
    ed25519::verify(public_key, &signed_message(manifest), signature)
}

/// The content of a manifest whose signature holds. The signature is checked over the exact bytes before any of
/// them is read as data: a signature error when it does not hold, a manifest error when it holds and the bytes
/// are still not a manifest (or when there are none, or too many to check).
pub fn verify(manifest: &[u8], signature: &[u8], public_key: &[u8], hosts: &Hosts) -> Result<Value, Error> {
    check_length(manifest)?;
    if !signature_holds(manifest, signature, public_key) {
        return Err(Error::Signature("the signature does not hold for these bytes".into()));
    }
    parse(manifest, hosts)
}

fn raw_signature(private_key: &[u8; 32], message: &[u8]) -> Vec<u8> {
    ed25519::sign(private_key, message).to_vec()
}

/// The detached signature of a manifest: 64 bytes. `public_key` is the key that copies of Thoron hold and `now`
/// the clock in seconds since 1970. Nothing is signed that a copy would refuse today: bytes that are not a valid
/// manifest in its written form, a manifest dated ahead of the clock or already expired, or a private key that is
/// not the one copies trust. A signature that does not verify is not handed out.
pub fn sign(manifest: &[u8], private_key: &[u8], public_key: &[u8], hosts: &Hosts, now: i64) -> Result<Vec<u8>, Error> {
    sign_using(manifest, private_key, public_key, hosts, now, &raw_signature)
}

type Signer<'a> = &'a dyn Fn(&[u8; 32], &[u8]) -> Vec<u8>;

fn sign_using(
    manifest: &[u8],
    private_key: &[u8],
    public_key: &[u8],
    hosts: &Hosts,
    now: i64,
    signer: Signer,
) -> Result<Vec<u8>, Error> {
    let data = parse(manifest, hosts)?;
    let published = data.get("published").and_then(Value::as_str).unwrap_or("");
    let expires = data.get("expires").and_then(Value::as_str).unwrap_or("");
    if parse_time(published).unwrap_or(0) as i128 > now as i128 + SIGNING_SLACK_SECONDS as i128 {
        return Err(refused(format!(
            "published: {published} is ahead of the clock ({}); a manifest is dated when it is made, not later",
            clock(now as i128)
        )));
    }
    if now >= parse_time(expires).unwrap_or(0) {
        return Err(refused(format!(
            "expires: {expires} has passed (the clock says {})",
            clock(now as i128)
        )));
    }
    let Ok(private_key) = <&[u8; 32]>::try_from(private_key) else {
        return Err(Error::Value(format!("the private key is {KEY_BYTES} bytes")));
    };
    if !usable_key(public_key) {
        return Err(Error::Value(format!(
            "the public key is no usable key: it is {KEY_BYTES} bytes, not all zero and not of small order"
        )));
    }
    if public_key_of(private_key)[..] != *public_key {
        return Err(Error::Value(
            "the private key does not belong to the public key that copies of Thoron hold".into(),
        ));
    }
    let signature = signer(private_key, &signed_message(manifest));
    if !signature_holds(manifest, &signature, public_key) {
        return Err(Error::Signature(
            "the signature just made does not verify; it is not handed out".into(),
        ));
    }
    Ok(signature)
}

// --- what a copy of Thoron does with a manifest --------------------------------------------------------------------

/// What a copy of Thoron makes of a manifest.
#[derive(Clone, Debug, PartialEq)]
pub struct Decision {
    /// One of OUTCOMES.
    pub outcome: &'static str,
    /// The reason, in words, for the log.
    pub detail: String,
    /// The content, only when the manifest is the channel's current one.
    pub manifest: Option<Value>,
    /// To store as the highest serial accepted, when there is one.
    pub remember_serial: Option<i64>,
    /// With UPDATE: the full package (url, size, sha256); with UPDATER_TOO_OLD too, when the release has a package
    /// for this copy: the old updater fetches it and hands the apply to the updater in it.
    pub full: Option<Value>,
    /// With UPDATE only: the delta from the installed version, if there is one; an updater that is too old never
    /// applies a delta.
    pub delta: Option<Value>,
}

impl Decision {
    fn bare(outcome: &'static str, detail: String) -> Decision {
        Decision {
            outcome,
            detail,
            manifest: None,
            remember_serial: None,
            full: None,
            delta: None,
        }
    }

    pub fn cannot_verify(&self) -> bool {
        CANNOT_VERIFY.contains(&self.outcome)
    }
}

/// What a copy says about itself, with the clock: `installed` is the installed build version ("0.0.0.0" for the
/// installer, which has nothing installed yet) and `updater` the build version of the updater itself;
/// `last_serial` is the highest serial this copy has accepted on the channel (0 for none) and `now` the clock in
/// seconds since 1970.
#[derive(Clone, Copy, Debug)]
pub struct CopyState<'a> {
    pub channel: &'a str,
    pub installed: &'a str,
    pub updater: &'a str,
    pub variant: &'a str,
    pub kind: &'a str,
    pub now: i64,
    pub last_serial: i64,
    pub skew: i64,
}

impl<'a> CopyState<'a> {
    /// A copy with no serial accepted yet and the usual allowance for its clock.
    pub fn new(
        channel: &'a str,
        installed: &'a str,
        updater: &'a str,
        variant: &'a str,
        kind: &'a str,
        now: i64,
    ) -> Self {
        CopyState {
            channel,
            installed,
            updater,
            variant,
            kind,
            now,
            last_serial: 0,
            skew: CLOCK_SKEW_SECONDS,
        }
    }
}

fn check_clock(skew: i64, last_serial: i64) -> Result<(), Error> {
    if skew < 0 || last_serial < 0 {
        return Err(Error::Value("skew and last_serial are not below zero".into()));
    }
    Ok(())
}

/// Why a verified manifest is not its channel's current word (outcome, detail); None when it is.
pub fn freshness(
    data: &Value,
    channel: &str,
    last_serial: i64,
    now: i64,
    skew: i64,
) -> Result<Option<(&'static str, String)>, Error> {
    check_clock(skew, last_serial)?;
    let text = |name: &str| data.get(name).and_then(Value::as_str).unwrap_or("").to_string();
    let serial = data.get("serial").and_then(Value::as_int).unwrap_or(0);
    let (now, skew) = (now as i128, skew as i128);
    if text("channel") != channel {
        return Ok(Some((
            WRONG_CHANNEL,
            format!(
                "the manifest is for channel {}; this copy follows {}",
                text("channel"),
                shown(&Text::from(channel))
            ),
        )));
    }
    if serial < last_serial {
        return Ok(Some((
            REPLAYED,
            format!("serial {serial} is below {last_serial}, which this copy has accepted before"),
        )));
    }
    let (published, expires) = (text("published"), text("expires"));
    if parse_time(&published).unwrap_or(0) as i128 > now + skew {
        return Ok(Some((
            NOT_YET_VALID,
            format!(
                "published {published} is after this computer's clock ({}): the clock is behind, or the manifest is \
                 wrong",
                clock(now)
            ),
        )));
    }
    if now > parse_time(&expires).unwrap_or(0) as i128 + skew {
        return Ok(Some((
            EXPIRED,
            format!(
                "expired {expires} (the clock says {}): it no longer shows what the newest release is",
                clock(now)
            ),
        )));
    }
    Ok(None)
}

/// What a copy says about itself has to make sense whatever the manifest is: an error, not an outcome.
fn check_copy(copy: &CopyState) -> Result<(), Error> {
    if !is_channel(copy.channel) {
        return Err(Error::Value(format!(
            "not a channel: {}",
            thoron_common::python::repr(copy.channel)
        )));
    }
    build_key(copy.installed).map_err(Error::Version)?;
    build_key(copy.updater).map_err(Error::Version)?;
    if !VARIANTS.contains(&copy.variant) || !KINDS.contains(&copy.kind) {
        return Err(Error::Value(format!(
            "not a variant and kind: {}, {}",
            thoron_common::python::repr(copy.variant),
            thoron_common::python::repr(copy.kind)
        )));
    }
    Ok(())
}

/// What a copy of Thoron does with a manifest that verify() returned.
pub fn decide(data: &Value, copy: &CopyState) -> Result<Decision, Error> {
    check_copy(copy)?;
    if let Some((outcome, detail)) = freshness(data, copy.channel, copy.last_serial, copy.now, copy.skew)? {
        return Ok(Decision::bare(outcome, detail));
    }
    let text = |name: &str| data.get(name).and_then(Value::as_str).unwrap_or("").to_string();
    let installed_key = build_key(copy.installed).map_err(Error::Version)?;
    let updater_key = build_key(copy.updater).map_err(Error::Version)?;
    let serial = data.get("serial").and_then(Value::as_int);
    let version = text("version");
    let version_key = build_key(&version).map_err(Error::Version)?;
    let with = |outcome: &'static str, detail: String, full: Option<Value>, delta: Option<Value>| Decision {
        outcome,
        detail,
        manifest: Some(data.clone()),
        remember_serial: serial,
        full,
        delta,
    };
    if version_key < installed_key {
        let detail = format!(
            "the manifest names {version}, below the installed {}: nothing older is ever installed",
            copy.installed
        );
        return Ok(with(DOWNGRADE, detail, None, None));
    }
    if version_key == installed_key {
        return Ok(with(
            UP_TO_DATE,
            format!("{version} is installed and is the newest release"),
            None,
            None,
        ));
    }
    let package = data
        .get("packages")
        .and_then(|p| p.get(copy.variant))
        .and_then(|kinds| kinds.get(copy.kind));
    let minimum = text("min_updater_version");
    if updater_key < build_key(&minimum).map_err(Error::Version)? {
        // P4.6: this updater may not apply the release, so it fetches the whole package and the updater in it
        // applies it (the old one never runs a delta or the swap)
        let detail = format!(
            "{version} needs an updater of {minimum} or later; this one is {}",
            copy.updater
        );
        let full = package.and_then(|p| p.get("full")).cloned();
        return Ok(with(UPDATER_TOO_OLD, detail, full, None));
    }
    let Some(package) = package else {
        let detail = format!("{version} has no {} package for {}", copy.kind, copy.variant);
        return Ok(with(NO_PACKAGE, detail, None, None));
    };
    let detail = format!(
        "{version} (Thoron {}) replaces {}",
        text("thoron_version"),
        copy.installed
    );
    let delta = package.get("deltas").and_then(|d| d.get(copy.installed)).cloned();
    Ok(with(UPDATE, detail, package.get("full").cloned(), delta))
}

/// The whole check, from the two files as fetched to a decision: verify(), then decide(). Whatever the two files
/// hold is an outcome. What the caller says about its own copy is checked first, before the files are looked at,
/// and is an error when it makes no sense.
pub fn check_update(
    manifest: &[u8],
    signature: &[u8],
    public_key: &[u8],
    hosts: &Hosts,
    copy: &CopyState,
) -> Result<Decision, Error> {
    check_copy(copy)?;
    check_clock(copy.skew, copy.last_serial)?;
    let data = match verify(manifest, signature, public_key, hosts) {
        Ok(data) => data,
        Err(Error::Signature(text)) => return Ok(Decision::bare(BAD_SIGNATURE, text)),
        Err(error @ Error::Manifest(_)) => return Ok(Decision::bare(MALFORMED, error.to_string())),
        Err(error) => return Err(error),
    };
    decide(&data, copy)
}

// --- making a manifest (the release tooling) -----------------------------------------------------------------------

/// The entry of a package on disk: its size, its SHA-256, and where it will be downloaded from.
pub fn file_entry(path: &Path, url: &str) -> std::io::Result<Value> {
    let mut input = std::fs::File::open(path)?;
    let mut hasher = sha256::Sha256::new();
    let mut size: i64 = 0;
    let mut buffer = vec![0u8; 1 << 20];
    loop {
        match input.read(&mut buffer) {
            Ok(0) => break,
            Ok(read) => {
                hasher.update(&buffer[..read]);
                size += read as i64;
            }
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => {}
            Err(error) => return Err(error),
        }
    }
    Ok(Value::map([
        ("url", Value::from(url)),
        ("size", Value::from(size)),
        ("sha256", Value::from(sha256::hex(&hasher.finish()))),
    ]))
}

/// The serial of a manifest published at `published`: its UTC day, then a two-digit count that puts it above the
/// manifest before it.
pub fn next_serial(published: i64, previous_serial: i64) -> Result<i64, Error> {
    let written = format_time(published).map_err(Error::Value)?;
    let first = day(&written) * 100;
    if previous_serial < first {
        return Ok(first);
    }
    if previous_serial >= first + 99 {
        return Err(refused(format!(
            "serial: the manifest before this one has {previous_serial}; no serial of {} is above it",
            &written[..10]
        )));
    }
    Ok(previous_serial + 1)
}

/// Why manifest `new` may not be published after `previous` (both valid); empty when it may.
pub fn succession_problems(new: &Value, previous: &Value) -> Vec<String> {
    let text = |data: &Value, name: &str| data.get(name).and_then(Value::as_str).unwrap_or("").to_string();
    let serial = |data: &Value| data.get("serial").and_then(Value::as_int).unwrap_or(0);
    let mut out = Vec::new();
    if text(new, "channel") != text(previous, "channel") {
        out.push(format!(
            "channel: {} cannot follow a manifest of channel {}",
            text(new, "channel"),
            text(previous, "channel")
        ));
    }
    if serial(new) <= serial(previous) {
        out.push(format!(
            "serial: {} is not higher than the previous manifest's {}",
            serial(new),
            serial(previous)
        ));
    }
    if parse_time(&text(new, "published")).unwrap_or(0) < parse_time(&text(previous, "published")).unwrap_or(0) {
        out.push(format!(
            "published: {} is before the previous manifest's {}",
            text(new, "published"),
            text(previous, "published")
        ));
    }
    let build = build_key(&text(new, "version")).unwrap_or_default();
    let old_build = build_key(&text(previous, "version")).unwrap_or_default();
    let thoron = thoron_key(&text(new, "thoron_version")).unwrap_or_default();
    let old_thoron = thoron_key(&text(previous, "thoron_version")).unwrap_or_default();
    if build < old_build {
        out.push(format!(
            "version: {} is lower than the previous manifest's {}",
            text(new, "version"),
            text(previous, "version")
        ));
    } else if build == old_build && thoron != old_thoron {
        out.push(format!(
            "thoron_version: build {} is Thoron {} in the previous manifest, not {}",
            text(new, "version"),
            text(previous, "thoron_version"),
            text(new, "thoron_version")
        ));
    } else if build > old_build && thoron <= old_thoron {
        out.push(format!(
            "thoron_version: {} is not higher than the previous release {}",
            text(new, "thoron_version"),
            text(previous, "thoron_version")
        ));
    }
    out
}

/// What a new manifest says. The release's fields are values as a manifest holds them (a caller's mistake in
/// one is a refusal that names it); `published` is the clock in seconds since 1970 and `previous` the content of
/// the manifest it replaces on the channel, when there is one.
#[derive(Clone, Debug)]
pub struct NewManifest<'a> {
    pub channel: Value,
    pub version: Value,
    pub thoron_version: Value,
    pub critical: Value,
    pub min_updater_version: Value,
    pub packages: Value,
    pub published: i64,
    pub valid_days: i64,
    pub previous: Option<&'a Value>,
}

/// The bytes of a new manifest, ready to sign.
pub fn build(new: &NewManifest, hosts: &Hosts) -> Result<Vec<u8>, Error> {
    if let Some(previous) = new.previous {
        let found = problems(previous, hosts);
        if !found.is_empty() {
            return Err(Error::Manifest(
                found
                    .into_iter()
                    .map(|problem| format!("the manifest before this one: {problem}"))
                    .collect(),
            ));
        }
    }
    let version = new.version.as_str().unwrap_or("");
    build_key_value(&new.version).map_err(|error| refused(format!("version: {error}")))?;
    let chromium = chromium_of(version).map_err(|error| refused(format!("version: {error}")))?;
    let published_text = format_time(new.published).map_err(|error| refused(format!("published: {error}")))?;
    let expires_text = format_wide(new.published as i128 + new.valid_days as i128 * 86400)
        .map_err(|error| refused(format!("published: {error}")))?;
    let previous_serial = new
        .previous
        .and_then(|p| p.get("serial"))
        .and_then(Value::as_int)
        .unwrap_or(0);
    let data = Value::map([
        ("schema", Value::from(SCHEMA)),
        ("channel", new.channel.clone()),
        ("serial", Value::from(next_serial(new.published, previous_serial)?)),
        ("published", Value::from(published_text)),
        ("expires", Value::from(expires_text)),
        ("version", new.version.clone()),
        ("thoron_version", new.thoron_version.clone()),
        ("chromium_version", Value::from(chromium)),
        ("critical", new.critical.clone()),
        ("min_updater_version", new.min_updater_version.clone()),
        ("packages", new.packages.clone()),
    ]);
    let raw = serialize(&data, hosts)?;
    if let Some(previous) = new.previous {
        let found = succession_problems(&data, previous);
        if !found.is_empty() {
            return Err(Error::Manifest(found));
        }
    }
    Ok(raw)
}

/// The same release in a new manifest, ready to sign: published at `published`, a higher serial, expiring
/// `valid_days` later; channel, versions, critical, minimum updater and packages as the manifest before it has
/// them. Copies take it as the channel's current manifest (it may follow the one before it); without it a channel
/// that has no new release before the old manifest expires leaves its copies unable to check.
pub fn renew(previous_raw: &[u8], published: i64, hosts: &Hosts, valid_days: i64) -> Result<Vec<u8>, Error> {
    let previous = parse(previous_raw, hosts)?;
    let field = |name: &str| previous.get(name).cloned().unwrap_or(Value::Null);
    build(
        &NewManifest {
            channel: field("channel"),
            version: field("version"),
            thoron_version: field("thoron_version"),
            critical: field("critical"),
            min_updater_version: field("min_updater_version"),
            packages: field("packages"),
            published,
            valid_days,
            previous: Some(&previous),
        },
        hosts,
    )
}

/// Why manifest `new` may not halt the channel whose current manifest is `current` (both valid); empty when it
/// may (ROADMAP P3.29). A halt goes back: it names an earlier release than the current one, on the same channel,
/// with a higher serial and a date not before the current one's, so a copy on the earlier release finds itself
/// current and a copy on the halted release is never sent back (nothing older is ever installed).
pub fn halt_problems(new: &Value, current: &Value) -> Vec<String> {
    let text = |data: &Value, name: &str| data.get(name).and_then(Value::as_str).unwrap_or("").to_string();
    let mut out: Vec<String> = succession_problems(new, current)
        .into_iter()
        .filter(|problem| !problem.starts_with("version:") && !problem.starts_with("thoron_version:"))
        .collect();
    let build = build_key(&text(new, "version")).unwrap_or_default();
    let old_build = build_key(&text(current, "version")).unwrap_or_default();
    let thoron = thoron_key(&text(new, "thoron_version")).unwrap_or_default();
    let old_thoron = thoron_key(&text(current, "thoron_version")).unwrap_or_default();
    if build >= old_build || thoron >= old_thoron {
        out.push(format!(
            "version: a halt names an earlier release than the current {} (Thoron {}), not {} (Thoron {})",
            text(current, "version"),
            text(current, "thoron_version"),
            text(new, "version"),
            text(new, "thoron_version")
        ));
    }
    out
}

/// Why manifest `new` does not name the release of `good` as it is (channel, versions, critical, minimum updater
/// and packages); empty when it does. `sign --halt --to` holds a halt to the manifest the good release was
/// published with, so a halt cannot carry other packages or other hashes.
pub fn same_release_problems(new: &Value, good: &Value) -> Vec<String> {
    [
        "channel",
        "version",
        "thoron_version",
        "chromium_version",
        "critical",
        "min_updater_version",
        "packages",
    ]
    .into_iter()
    .filter(|name| new.get(name) != good.get(name))
    .map(|name| format!("{name}: not as the good release's manifest has it; a halt names that release as it is"))
    .collect()
}

/// Why manifest `new` may not be the first release after a halt of the release `halted` names; empty when it
/// may. Copies that took the halted release read anything lower as `downgrade`, so the fix must be above it.
pub fn after_halt_problems(new: &Value, halted: &Value) -> Vec<String> {
    let text = |data: &Value, name: &str| data.get(name).and_then(Value::as_str).unwrap_or("").to_string();
    let build = build_key(&text(new, "version")).unwrap_or_default();
    let halted_build = build_key(&text(halted, "version")).unwrap_or_default();
    let thoron = thoron_key(&text(new, "thoron_version")).unwrap_or_default();
    let halted_thoron = thoron_key(&text(halted, "thoron_version")).unwrap_or_default();
    let mut out = Vec::new();
    if text(new, "channel") != text(halted, "channel") {
        out.push(format!(
            "channel: {} is not the halted release's channel {}",
            text(new, "channel"),
            text(halted, "channel")
        ));
    }
    if build <= halted_build || thoron <= halted_thoron {
        out.push(format!(
            "version: {} (Thoron {}) is not above the halted {} (Thoron {}): copies on the halted release would never take it",
            text(new, "version"),
            text(new, "thoron_version"),
            text(halted, "version"),
            text(halted, "thoron_version")
        ));
    }
    out
}

/// The halt of a release (ROADMAP P3.29), ready to sign with `sign --halt`: the last good release, as `good_raw`
/// (a manifest it was published with) has it, in a new manifest that follows the channel's current one
/// (`current_raw`): published at `published`, the serial after the current one's, expiring `valid_days` later.
pub fn halt(
    current_raw: &[u8],
    good_raw: &[u8],
    published: i64,
    hosts: &Hosts,
    valid_days: i64,
) -> Result<Vec<u8>, Error> {
    let current = parse(current_raw, hosts)?;
    let good = parse(good_raw, hosts)?;
    let field = |name: &str| good.get(name).cloned().unwrap_or(Value::Null);
    let made = build(
        &NewManifest {
            channel: field("channel"),
            version: field("version"),
            thoron_version: field("thoron_version"),
            critical: field("critical"),
            min_updater_version: field("min_updater_version"),
            packages: field("packages"),
            published,
            valid_days,
            previous: None,
        },
        hosts,
    )?;
    let mut data = parse(&made, hosts)?;
    let current_serial = current.get("serial").and_then(Value::as_int).unwrap_or(0);
    data.set("serial", Value::from(next_serial(published, current_serial)?));
    let found = halt_problems(&data, &current);
    if !found.is_empty() {
        return Err(Error::Manifest(found));
    }
    serialize(&data, hosts)
}

/// A valid manifest with made-up packages: the example of docs/update/MANIFEST.md.
pub fn example() -> Vec<u8> {
    let (new, old) = ("158.0.8127.4500", "158.0.8127.3000");
    let entry = |name: String, size: i64| {
        Value::map([
            (
                "url",
                Value::from(format!(
                    "https://github.com/KuchiSofts/thoron/releases/download/v0.1.2/{name}"
                )),
            ),
            ("size", Value::from(size)),
            ("sha256", Value::from(sha256::hex(&sha256::digest(name.as_bytes())))),
        ])
    };
    let packages = Value::map([
        (
            "win-x64-avx2",
            Value::map([
                (
                    "installed",
                    Value::map([
                        (
                            "full",
                            entry(format!("thoron-{new}-win-x64-avx2-installer.exe"), 104857600),
                        ),
                        (
                            "deltas",
                            Value::map([(
                                old,
                                entry(format!("thoron-{old}-to-{new}-win-x64-avx2-installed.delta"), 9437184),
                            )]),
                        ),
                    ]),
                ),
                (
                    "portable",
                    Value::map([(
                        "full",
                        entry(format!("thoron-{new}-win-x64-avx2-portable.zip"), 157286400),
                    )]),
                ),
            ]),
        ),
        (
            "win-x64-sse4",
            Value::map([(
                "installed",
                Value::map([(
                    "full",
                    entry(format!("thoron-{new}-win-x64-sse4-installer.exe"), 103809024),
                )]),
            )]),
        ),
    ]);
    let hosts = Hosts::new(DEFAULT_HOSTS).expect("the default hosts are hosts");
    build(
        &NewManifest {
            channel: Value::from("stable"),
            version: Value::from(new),
            thoron_version: Value::from("0.1.2"),
            critical: Value::Bool(true),
            min_updater_version: Value::from(old),
            packages,
            published: parse_time("2026-12-01T12:00:00Z").expect("a time"),
            valid_days: DEFAULT_VALID_DAYS,
            previous: None,
        },
        &hosts,
    )
    .expect("the example is a manifest")
}

/// The release key from its file: 32 bytes in base64, as the key ceremony writes it.
pub fn read_private_key(path: &Path) -> Result<[u8; 32], Error> {
    let raw = std::fs::read(path).map_err(|error| Error::Os(python::os_error(&error, path)))?;
    let text = python::strip_bytes(&raw);
    let Ok(key) = base64::decode(text, true) else {
        return Err(Error::Value("the key file does not hold base64".into()));
    };
    <[u8; 32]>::try_from(key.as_slice())
        .map_err(|_| Error::Value(format!("the key file does not hold a {KEY_BYTES}-byte key")))
}

// --- key rotation (ROADMAP P4.7) -----------------------------------------------------------------------------------
//
// A copy trusts the key it was built with. A release that moves to a new key publishes, beside the manifest, a key
// statement: the new public key and the signature of the old key over the purpose prefix and the new key. A copy
// that trusts the old key then trusts the new one too, and keeps it; a chain of statements is followed from key to
// key. A manifest is checked under each trusted key in turn (MANIFEST.md, section 11: an updater that trusts two
// keys tries both). A statement no trusted key signed is ignored.

/// The key statement that introduces `new_public_key` under the old key: 96 bytes.
pub fn sign_key_statement(old_private_key: &[u8], new_public_key: &[u8]) -> Result<Vec<u8>, Error> {
    if !usable_key(new_public_key) {
        return Err(refused("the new key is no key: all zero or a point of small order"));
    }
    let Ok(old) = <&[u8; 32]>::try_from(old_private_key) else {
        return Err(refused("the old private key is 32 bytes"));
    };
    let message = [KEY_STATEMENT_PREFIX, new_public_key].concat();
    let statement = [new_public_key, &raw_signature(old, &message)].concat();
    // as with a manifest's signature: a statement that does not check out is not handed out
    if key_from_statement(&statement, &[public_key_of(old).to_vec()]).is_none() {
        return Err(Error::Signature(
            "the key statement just made does not verify; it is not handed out".into(),
        ));
    }
    Ok(statement)
}

/// The key `statement` introduces, when it is a statement and one of `trusted` signed it.
pub fn key_from_statement(statement: &[u8], trusted: &[Vec<u8>]) -> Option<Vec<u8>> {
    if statement.len() != KEY_STATEMENT_BYTES {
        return None;
    }
    let (new_key, signature) = statement.split_at(KEY_BYTES);
    if !usable_key(new_key) {
        return None;
    }
    let message = [KEY_STATEMENT_PREFIX, new_key].concat();
    trusted
        .iter()
        .filter(|key| usable_key(key))
        .any(|key| ed25519::verify(key, &message, signature))
        .then(|| new_key.to_vec())
}

/// The keys a copy trusts: its own, and every key a chain of `statements` leads to from it, in the order they were
/// reached. At most MOST_KEY_STATEMENTS statements are read.
pub fn trusted_keys(built_in: &[u8], statements: &[Vec<u8>]) -> Vec<Vec<u8>> {
    let mut keys = vec![built_in.to_vec()];
    let mut pending: Vec<&Vec<u8>> = statements.iter().take(MOST_KEY_STATEMENTS).collect();
    let mut found = true;
    while found {
        found = false;
        for statement in pending.clone() {
            if let Some(key) = key_from_statement(statement, &keys) {
                if let Some(at) = pending.iter().position(|s| *s == statement) {
                    pending.remove(at);
                }
                if !keys.contains(&key) {
                    keys.push(key);
                }
                found = true;
            }
        }
    }
    keys
}

/// check_update() under each key in turn: the first answer that is not bad_signature, else that one.
pub fn check_update_with_keys(
    manifest: &[u8],
    signature: &[u8],
    keys: &[Vec<u8>],
    hosts: &Hosts,
    copy: &CopyState,
) -> Result<Decision, Error> {
    let mut answer = None;
    for key in keys {
        let decision = check_update(manifest, signature, key, hosts, copy)?;
        if decision.outcome != BAD_SIGNATURE {
            return Ok(decision);
        }
        answer = Some(decision);
    }
    match answer {
        Some(decision) => Ok(decision),
        None => check_update(manifest, signature, &[0u8; KEY_BYTES], hosts, copy),
    }
}

#[cfg(test)]
mod tests;
