// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The cases of the manifest's tests (tools/update/tests, under their names): the copy and the clock they use,
//! the changes to the example, and the invalid manifests and addresses. The tests and the test vectors share them.

use crate::{example, format_time, parse_time, serialize, Hosts};
use thoron_common::pyjson::{loads, Text, Value};

pub const HOSTS: &[&str] = &["github.com"];
pub const NEW: &str = "158.0.8127.4500";
pub const OLD: &str = "158.0.8127.3000";
pub const DAY: i64 = 86400;
pub const SERIAL: i64 = 2026120100;
pub const URL: &str = "https://github.com/KuchiSofts/thoron/releases/download/v0.1.2/thoron.exe";

/// The outcomes in the order of their checks: steps 7 to 14 of the spec.
pub const ORDER: [&str; 8] = [
    crate::WRONG_CHANNEL,
    crate::REPLAYED,
    crate::NOT_YET_VALID,
    crate::EXPIRED,
    crate::DOWNGRADE,
    crate::UPDATER_TOO_OLD,
    crate::NO_PACKAGE,
    crate::UPDATE,
];

pub fn hosts() -> Hosts {
    Hosts::new(HOSTS).unwrap()
}

pub fn published() -> i64 {
    parse_time("2026-12-01T12:00:00Z").unwrap()
}

pub fn expires() -> i64 {
    parse_time("2026-12-31T12:00:00Z").unwrap()
}

pub fn now() -> i64 {
    published() + 3600
}

pub fn entry() -> Value {
    Value::map([
        ("url", Value::from(URL)),
        ("size", Value::from(1)),
        ("sha256", Value::from("0".repeat(64))),
    ])
}

pub fn object(pairs: Vec<(String, Value)>) -> Value {
    Value::map(pairs)
}

pub fn empty() -> Value {
    Value::Map(Default::default())
}

pub fn sample() -> Value {
    loads(std::str::from_utf8(&example()).unwrap()).unwrap()
}

pub type Change = Box<dyn Fn(&mut Value)>;

pub fn walk<'a>(data: &'a mut Value, path: &[&str]) -> &'a mut Value {
    let mut at = data;
    for key in path {
        at = at.get_mut(key).unwrap();
    }
    at
}

pub fn put(path: &[&str], value: Value) -> Change {
    let path: Vec<String> = path.iter().map(|p| p.to_string()).collect();
    Box::new(move |data| {
        let keys: Vec<&str> = path.iter().map(String::as_str).collect();
        let (last, rest) = keys.split_last().unwrap();
        walk(data, rest).set(*last, value.clone());
    })
}

pub fn put_text(path: &[&str], key: Text, value: Value) -> Change {
    let path: Vec<String> = path.iter().map(|p| p.to_string()).collect();
    Box::new(move |data| {
        let keys: Vec<&str> = path.iter().map(String::as_str).collect();
        walk(data, &keys).set(key.clone(), value.clone());
    })
}

pub fn drop(path: &[&str]) -> Change {
    let path: Vec<String> = path.iter().map(|p| p.to_string()).collect();
    Box::new(move |data| {
        let keys: Vec<&str> = path.iter().map(String::as_str).collect();
        let (last, rest) = keys.split_last().unwrap();
        walk(data, rest).remove(last);
    })
}

pub fn changed(changes: &[Change]) -> Value {
    let mut data = sample();
    for change in changes {
        change(&mut data);
    }
    data
}

pub const AVX2: [&str; 2] = ["packages", "win-x64-avx2"];
pub const INSTALLED: [&str; 3] = ["packages", "win-x64-avx2", "installed"];
pub const FULL: [&str; 4] = ["packages", "win-x64-avx2", "installed", "full"];
pub const DELTAS: [&str; 4] = ["packages", "win-x64-avx2", "installed", "deltas"];

pub fn with(path: &[&str], more: &[&str]) -> Vec<String> {
    path.iter().chain(more).map(|p| p.to_string()).collect()
}

pub fn refs(path: &[String]) -> Vec<&str> {
    path.iter().map(String::as_str).collect()
}

/// A manifest with one package: short enough to change every bit of it.
pub fn small() -> Vec<u8> {
    let full = sample()
        .get("packages")
        .unwrap()
        .get("win-x64-avx2")
        .unwrap()
        .get("installed")
        .unwrap()
        .get("full")
        .unwrap()
        .clone();
    let one = Value::map([(
        "win-x64-avx2",
        Value::map([("installed", Value::map([("full", full)]))]),
    )]);
    serialize(&changed(&[put(&["packages"], one)]), &hosts()).unwrap()
}

/// The same text with its last digit as an Arabic-Indic one: a digit to Unicode, not to this format.
pub fn other_digits(text: &str) -> String {
    let last = text.chars().last().unwrap().to_digit(10).unwrap();
    format!("{}{}", &text[..text.len() - 1], char::from_u32(0x660 + last).unwrap())
}

// (what is wrong, the change to the example, what the message must say)
pub fn invalid() -> Vec<(&'static str, Change, &'static str)> {
    let deltas_of = |range: std::ops::Range<i64>| object(range.map(|n| (format!("158.0.8127.{n}"), entry())).collect());
    vec![
        (
            "an unknown top-level key",
            put(&["notes"], "x".into()),
            "unknown key \"notes\"",
        ),
        ("schema 2", put(&["schema"], 2.into()), "schema: must be 1"),
        ("schema as text", put(&["schema"], "1".into()), "schema: must be 1"),
        ("schema as true", put(&["schema"], true.into()), "schema: must be 1"),
        (
            "a channel in upper case",
            put(&["channel"], "Stable".into()),
            "channel: must be a lower-case name",
        ),
        (
            "an empty channel",
            put(&["channel"], "".into()),
            "channel: must be a lower-case name",
        ),
        (
            "a channel with a space",
            put(&["channel"], "stable channel".into()),
            "channel: must be a lower-case name",
        ),
        (
            "a channel of 33 letters",
            put(&["channel"], "s".repeat(33).into()),
            "channel: must be a lower-case name",
        ),
        (
            "a channel as a number",
            put(&["channel"], 5.into()),
            "channel: must be a lower-case name",
        ),
        (
            "critical as text",
            put(&["critical"], "true".into()),
            "critical: must be true or false",
        ),
        (
            "critical as 1",
            put(&["critical"], 1.into()),
            "critical: must be true or false",
        ),
        (
            "a version of three numbers",
            put(&["version"], "158.0.8127".into()),
            "version: must be a build version",
        ),
        (
            "a version with a leading zero",
            put(&["version"], "158.0.8127.04500".into()),
            "version: must be a build version",
        ),
        (
            "a version part above 65535",
            put(&["version"], "158.0.8127.70000".into()),
            "version: 158.0.8127.70000: each part",
        ),
        (
            "a version as a number",
            put(&["version"], 158.into()),
            "version: must be a build version",
        ),
        (
            "a version with a line end",
            put(&["version"], format!("{NEW}\n").into()),
            "version: must be a build version",
        ),
        (
            "a Thoron version of four numbers",
            put(&["thoron_version"], "0.1.2.0".into()),
            "thoron_version: must be a Thoron",
        ),
        (
            "a Thoron version with a leading zero",
            put(&["thoron_version"], "0.01.2".into()),
            "thoron_version: must be a",
        ),
        (
            "the Chromium version of another build",
            put(&["chromium_version"], "158.0.8127.30".into()),
            "chromium_version: build 158.0.8127.4500 is Chromium 158.0.8127.45, not 158.0.8127.30",
        ),
        (
            "a Chromium version that is none",
            put(&["chromium_version"], "158".into()),
            "chromium_version: must be a build",
        ),
        (
            "an updater version above the version",
            put(&["min_updater_version"], "158.0.8127.4501".into()),
            "min_updater_version: must not be higher than version",
        ),
        (
            "an updater version that is none",
            put(&["min_updater_version"], "latest".into()),
            "min_updater_version: must be a",
        ),
        (
            "published without Z",
            put(&["published"], "2026-12-01T12:00:00".into()),
            "published: must be a UTC time",
        ),
        (
            "published with an offset",
            put(&["published"], "2026-12-01T12:00:00+00:00".into()),
            "published: must be a UTC",
        ),
        (
            "published with a space",
            put(&["published"], "2026-12-01 12:00:00Z".into()),
            "published: must be a UTC time",
        ),
        (
            "published as seconds",
            put(&["published"], published().into()),
            "published: must be a UTC time",
        ),
        (
            "published in month 13",
            put(&["published"], "2026-13-01T12:00:00Z".into()),
            "published: is not a real date",
        ),
        (
            "published on 30 February",
            put(&["published"], "2026-02-30T12:00:00Z".into()),
            "published: is not a real date",
        ),
        (
            "published at 24 o'clock",
            put(&["published"], "2026-12-01T24:00:00Z".into()),
            "published: is not a real date",
        ),
        (
            "published before 1970",
            put(&["published"], "1969-12-31T23:59:59Z".into()),
            "published: must not be before 1970",
        ),
        (
            "expires before published",
            put(&["expires"], "2026-11-30T12:00:00Z".into()),
            "expires: must be later than",
        ),
        (
            "expires at published",
            put(&["expires"], "2026-12-01T12:00:00Z".into()),
            "expires: must be later than published",
        ),
        (
            "expires more than 90 days on",
            put(&["expires"], format_time(published() + 90 * DAY + 1).unwrap().into()),
            "expires: must be at most 90 days after published",
        ),
        (
            "expires as a date only",
            put(&["expires"], "2026-12-31".into()),
            "expires: must be a UTC time",
        ),
        (
            "a serial as text",
            put(&["serial"], "2026120100".into()),
            "serial: must be a whole number",
        ),
        (
            "a serial as true",
            put(&["serial"], true.into()),
            "serial: must be a whole number",
        ),
        (
            "a serial of zero",
            put(&["serial"], 0.into()),
            "serial: must be a whole number",
        ),
        (
            "a serial above 31 bits",
            put(&["serial"], Value::Int("2147483648".into())),
            "serial: must be a whole number from 1 to 2147483647",
        ),
        (
            "a serial of another day",
            put(&["serial"], 2026120200.into()),
            "serial: must be the UTC day of published",
        ),
        (
            "packages as a list",
            put(&["packages"], Value::List(vec![])),
            "packages: must be an object with at least one variant",
        ),
        (
            "no packages",
            put(&["packages"], empty()),
            "packages: must be an object with at least one variant",
        ),
        (
            "an unknown operating system",
            put(
                &["packages", "mac-x64-avx2"],
                Value::map([("installed", Value::map([("full", entry())]))]),
            ),
            "packages/mac-x64-avx2: unknown variant",
        ),
        (
            "AVX2 on ARM64",
            put(
                &["packages", "win-arm64-avx2"],
                Value::map([("installed", Value::map([("full", entry())]))]),
            ),
            "packages/win-arm64-avx2: unknown variant",
        ),
        (
            "a variant without its processor",
            put(
                &["packages", "win-x64"],
                Value::map([("installed", Value::map([("full", entry())]))]),
            ),
            "packages/win-x64: unknown variant",
        ),
        (
            "a variant with nothing in it",
            put(&AVX2, empty()),
            "packages/win-x64-avx2: must be an object with installed",
        ),
        (
            "a variant as a list",
            put(&AVX2, Value::List(vec![entry()])),
            "packages/win-x64-avx2: must be an object with installed",
        ),
        (
            "an unknown package kind",
            put(&refs(&with(&AVX2, &["msi"])), Value::map([("full", entry())])),
            "packages/win-x64-avx2/msi: unknown package kind",
        ),
        (
            "a package as a list",
            put(&INSTALLED, Value::List(vec![])),
            "packages/win-x64-avx2/installed: must be an object with full",
        ),
        (
            "a package without its full package",
            drop(&FULL),
            "packages/win-x64-avx2/installed: missing key \"full\"",
        ),
        (
            "an unknown key in a package",
            put(&refs(&with(&INSTALLED, &["patch"])), entry()),
            "packages/win-x64-avx2/installed: unknown key \"patch\"",
        ),
        (
            "deltas with none in it",
            put(&DELTAS, empty()),
            "installed/deltas: must hold 1 to 8 deltas",
        ),
        (
            "nine deltas",
            put(&DELTAS, deltas_of(2000..2009)),
            "installed/deltas: must hold 1 to 8 deltas",
        ),
        (
            "deltas as a list",
            put(&DELTAS, Value::List(vec![entry()])),
            "installed/deltas: must hold 1 to 8 deltas",
        ),
        (
            "a delta from the manifest's own version",
            put(&refs(&with(&DELTAS, &[NEW])), entry()),
            "deltas/158.0.8127.4500: a delta applies from a version lower than the manifest's",
        ),
        (
            "a delta from a higher version",
            put(&refs(&with(&DELTAS, &["158.0.8127.4600"])), entry()),
            "deltas/158.0.8127.4600: a delta applies from a version lower than the manifest's",
        ),
        (
            "a delta from no version",
            put(&refs(&with(&DELTAS, &["previous"])), entry()),
            "deltas/previous: must be a build version",
        ),
        (
            "a delta from a version with a leading zero",
            put(&refs(&with(&DELTAS, &["158.0.8127.03000"])), entry()),
            "deltas/158.0.8127.03000: must be a build version",
        ),
        (
            "a delta that is no file",
            put(&refs(&with(&DELTAS, &[OLD])), URL.into()),
            "deltas/158.0.8127.3000: must be an object with url",
        ),
        (
            "a file as text",
            put(&FULL, URL.into()),
            "installed/full: must be an object with url, size and sha256",
        ),
        (
            "a file without a url",
            drop(&refs(&with(&FULL, &["url"]))),
            "installed/full: missing key \"url\"",
        ),
        (
            "a file without a size",
            drop(&refs(&with(&FULL, &["size"]))),
            "installed/full: missing key \"size\"",
        ),
        (
            "a file without a hash",
            drop(&refs(&with(&FULL, &["sha256"]))),
            "installed/full: missing key \"sha256\"",
        ),
        (
            "an unknown key in a file",
            put(&refs(&with(&FULL, &["md5"])), "0".repeat(32).into()),
            "installed/full: unknown key \"md5\"",
        ),
        (
            "a size of zero",
            put(&refs(&with(&FULL, &["size"])), 0.into()),
            "full/size: must be a whole number of bytes from 1 to",
        ),
        (
            "a size below zero",
            put(&refs(&with(&FULL, &["size"])), (-1).into()),
            "full/size: must be a whole number of bytes",
        ),
        (
            "a size as text",
            put(&refs(&with(&FULL, &["size"])), "104857600".into()),
            "full/size: must be a whole number of bytes",
        ),
        (
            "a size as true",
            put(&refs(&with(&FULL, &["size"])), true.into()),
            "full/size: must be a whole number of bytes",
        ),
        (
            "a size with a fraction",
            put(&refs(&with(&FULL, &["size"])), Value::Float(1.5)),
            "full/size: must be a whole number of bytes",
        ),
        (
            "a size above 31 bits",
            put(&refs(&with(&FULL, &["size"])), Value::Int("2147483648".into())),
            "full/size: must be a whole number of bytes",
        ),
        (
            "a hash in upper case",
            put(&refs(&with(&FULL, &["sha256"])), "A".repeat(64).into()),
            "full/sha256: must be 64 lower-case hex digits",
        ),
        (
            "a hash of 63 digits",
            put(&refs(&with(&FULL, &["sha256"])), "a".repeat(63).into()),
            "full/sha256: must be 64 lower-case hex digits",
        ),
        (
            "a hash of 65 digits",
            put(&refs(&with(&FULL, &["sha256"])), "a".repeat(65).into()),
            "full/sha256: must be 64 lower-case hex digits",
        ),
        (
            "a hash that is not hex",
            put(&refs(&with(&FULL, &["sha256"])), "g".repeat(64).into()),
            "full/sha256: must be 64 lower-case hex",
        ),
        (
            "a hash as a number",
            put(&refs(&with(&FULL, &["sha256"])), 0.into()),
            "full/sha256: must be 64 lower-case hex digits",
        ),
        (
            "a hash with a line end",
            put(&refs(&with(&FULL, &["sha256"])), format!("{}\n", "a".repeat(64)).into()),
            "full/sha256: must be 64 lower-case",
        ),
        (
            "a hash in other digits",
            put(&refs(&with(&FULL, &["sha256"])), other_digits(&"1".repeat(64)).into()),
            "full/sha256: must be 64",
        ),
        (
            "a version in other digits",
            put(&["version"], other_digits(NEW).into()),
            "version: must be a build version",
        ),
        (
            "a Thoron version in other digits",
            put(&["thoron_version"], other_digits("0.1.12").into()),
            "thoron_version: must be a Thoron version",
        ),
        (
            "a Thoron version with a line end",
            put(&["thoron_version"], "0.1.2\n".into()),
            "thoron_version: must be a Thoron",
        ),
        (
            "an updater version in other digits",
            put(&["min_updater_version"], other_digits(OLD).into()),
            "min_updater_version: must be a build version",
        ),
        (
            "a channel with a line end",
            put(&["channel"], "stable\n".into()),
            "channel: must be a lower-case name",
        ),
        (
            "published in other digits",
            put(&["published"], format!("2026-12-0{}T12:00:00Z", '\u{661}').into()),
            "published: must be a UTC time",
        ),
        (
            "published with a line end",
            put(&["published"], "2026-12-01T12:00:00Z\n".into()),
            "published: must be a UTC time",
        ),
        (
            "expires with a line end",
            put(&["expires"], "2026-12-31T12:00:00Z\n".into()),
            "expires: must be a UTC time",
        ),
        (
            "the version of nothing installed",
            put(&["version"], "0.0.0.0".into()),
            "version: 0.0.0.0 stands for nothing installed and is no release",
        ),
        (
            "a delta from nothing installed",
            put(&refs(&with(&DELTAS, &["0.0.0.0"])), entry()),
            "deltas/0.0.0.0: a delta applies from a release; 0.0.0.0 stands for nothing installed",
        ),
        (
            "a delta from a version in other digits",
            put(&refs(&with(&DELTAS, &[&other_digits(OLD)])), entry()),
            "deltas/\"158.0.8127.300\\u0660\": must be a build version",
        ),
        (
            "an unknown key in a delta's file",
            put(&refs(&with(&DELTAS, &[OLD, "md5"])), "0".repeat(32).into()),
            "installed/deltas/158.0.8127.3000: unknown key \"md5\"",
        ),
        (
            "a delta's file without a size",
            drop(&refs(&with(&DELTAS, &[OLD, "size"]))),
            "installed/deltas/158.0.8127.3000: missing key \"size\"",
        ),
        (
            "a delta's size as text",
            put(&refs(&with(&DELTAS, &[OLD, "size"])), "1".into()),
            "deltas/158.0.8127.3000/size: must be a whole",
        ),
        (
            "a delta's hash in upper case",
            put(&refs(&with(&DELTAS, &[OLD, "sha256"])), "A".repeat(64).into()),
            "deltas/158.0.8127.3000/sha256: must be 64 lower-case hex digits",
        ),
    ]
}

// (what is wrong with the address, the address, what the message must say)
pub fn bad_urls() -> Vec<(&'static str, Value, &'static str)> {
    let text = |t: String| Value::from(t);
    vec![
        (
            "plain http",
            "http://github.com/a.exe".into(),
            "must be https://<host>/<path>",
        ),
        (
            "another scheme",
            "ftp://github.com/a.exe".into(),
            "must be https://<host>/<path>",
        ),
        ("no scheme", "github.com/a.exe".into(), "must be https://<host>/<path>"),
        (
            "HTTPS in upper case",
            "HTTPS://github.com/a.exe".into(),
            "must be https://<host>/<path>",
        ),
        (
            "a host that is not allowed",
            "https://downloads.example.net/a.exe".into(),
            "host downloads.example.net is not on the allow-list (github.com)",
        ),
        (
            "an allowed host as the start of another",
            "https://github.com.example.net/a.exe".into(),
            "is not on the allow-list",
        ),
        (
            "a host under an allowed one",
            "https://files.github.com/a.exe".into(),
            "is not on the allow-list",
        ),
        (
            "a host with a dot at the end",
            "https://github.com./a.exe".into(),
            "is not on the allow-list",
        ),
        (
            "a host in upper case",
            "https://GitHub.com/a.exe".into(),
            "must be https://<host>/<path>",
        ),
        (
            "a user name",
            "https://github.com@example.com/a.exe".into(),
            "must be https://<host>/<path>",
        ),
        (
            "a port",
            "https://github.com:8443/a.exe".into(),
            "must be https://<host>/<path>",
        ),
        (
            "an address in brackets",
            "https://[::1]/a.exe".into(),
            "must be https://<host>/<path>",
        ),
        (
            "a query",
            "https://github.com/a.exe?x=1".into(),
            "must be https://<host>/<path>",
        ),
        (
            "a fragment",
            "https://github.com/a.exe#x".into(),
            "must be https://<host>/<path>",
        ),
        (
            "an escape",
            "https://github.com/a%2Fb.exe".into(),
            "must be https://<host>/<path>",
        ),
        (
            "a backslash",
            "https://github.com\\a.exe".into(),
            "must be https://<host>/<path>",
        ),
        (
            "an empty segment",
            "https://github.com//a.exe".into(),
            "must be https://<host>/<path>",
        ),
        (
            "a slash at the end",
            "https://github.com/a/".into(),
            "must be https://<host>/<path>",
        ),
        ("no path", "https://github.com".into(), "must be https://<host>/<path>"),
        (
            "a space",
            "https://github.com/a b.exe".into(),
            "must be https://<host>/<path>",
        ),
        ("a line end", text(format!("{URL}\n")), "must be https://<host>/<path>"),
        (
            "a letter outside ASCII",
            "https://github.com/\u{e9}.exe".into(),
            "must be https://<host>/<path>",
        ),
        (
            "a step up",
            "https://github.com/a/../b.exe".into(),
            "must not have \".\" or \"..\" as a path segment",
        ),
        (
            "a step in place",
            "https://github.com/./a.exe".into(),
            "must not have \".\" or \"..\" as a path segment",
        ),
        (
            "1025 characters",
            text(format!("https://github.com/{}", "a".repeat(1006))),
            "must be at most 1024 characters",
        ),
        ("a list", Value::List(vec![URL.into()]), "must be a string"),
    ]
}

pub fn replace(raw: &[u8], from: &[u8], to: &[u8], count: usize) -> Vec<u8> {
    let mut out = Vec::new();
    let mut i = 0;
    let mut done = 0;
    while i < raw.len() {
        if done < count && raw[i..].starts_with(from) {
            out.extend_from_slice(to);
            i += from.len();
            done += 1;
        } else {
            out.push(raw[i]);
            i += 1;
        }
    }
    out
}

/// 32 little-endian bytes plus `times` the group order; None when the sum needs more than 256 bits.
pub fn plus_order(s: &[u8], times: u64) -> Option<Vec<u8>> {
    let order: [u64; 4] = [0x5812631a5cf5d3ed, 0x14def9dea2f79cd6, 0, 0x1000000000000000];
    let mut out = Vec::with_capacity(32);
    let mut carry = 0u128;
    for i in 0..4 {
        let word = u64::from_le_bytes(s[8 * i..8 * i + 8].try_into().unwrap());
        let sum = word as u128 + order[i] as u128 * times as u128 + carry;
        out.extend_from_slice(&(sum as u64).to_le_bytes());
        carry = sum >> 64;
    }
    (carry == 0).then_some(out)
}
