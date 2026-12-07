// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The update manifest (ROADMAP P3.1, P3.2): the schema, the exact bytes, the signature, and what a copy of
//! Thoron does with a manifest; then the key rotation drill (P4.7). The tests of tools/update/tests, under their
//! names. Keys are made for the tests from fixed phrases and never written anywhere but a test's own folder.

use super::*;
use crate::cli::{main_with, Env};
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use thoron_common::pyjson::{self, loads};

const HOSTS: &[&str] = &["github.com"];
const NEW: &str = "158.0.8127.4500";
const OLD: &str = "158.0.8127.3000";
const DAY: i64 = 86400;
const SERIAL: i64 = 2026120100;
const URL: &str = "https://github.com/KuchiSofts/thoron/releases/download/v0.1.2/thoron.exe";

// The example of the spec, signed once with a key that was made for it and thrown away: a fixed vector for the
// C++ updater's tests (and docs/update/MANIFEST.md).
const VECTOR_PUBLIC_KEY: &str = "a21d28d09d8eb9b329c984c3a47d1c885630be54588bfc6720634ef2d23cccbc";
const VECTOR_SIGNATURE: &str = "945aa027baf3df0751a4dbf005dacc89f9d100fb24d2e3d7bcfbf62e6027abed\
                                45fd2727f0d246fd41da72cdcb1a5d937290f265dfe017c5076ec50544fad70a";

fn hosts() -> Hosts {
    Hosts::new(HOSTS).unwrap()
}

fn published() -> i64 {
    parse_time("2026-12-01T12:00:00Z").unwrap()
}

fn expires() -> i64 {
    parse_time("2026-12-31T12:00:00Z").unwrap()
}

fn now() -> i64 {
    published() + 3600
}

fn entry() -> Value {
    Value::map([
        ("url", Value::from(URL)),
        ("size", Value::from(1)),
        ("sha256", Value::from("0".repeat(64))),
    ])
}

fn object(pairs: Vec<(String, Value)>) -> Value {
    Value::map(pairs)
}

fn empty() -> Value {
    Value::Map(Default::default())
}

fn unhex(text: &str) -> Vec<u8> {
    (0..text.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&text[i..i + 2], 16).unwrap())
        .collect()
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn sample() -> Value {
    loads(std::str::from_utf8(&example()).unwrap()).unwrap()
}

type Change = Box<dyn Fn(&mut Value)>;
type StateChange = Box<dyn Fn(&mut State)>;
type ManifestChange = Box<dyn for<'a> Fn(&mut NewManifest<'a>)>;

fn walk<'a>(data: &'a mut Value, path: &[&str]) -> &'a mut Value {
    let mut at = data;
    for key in path {
        at = at.get_mut(key).unwrap();
    }
    at
}

fn put(path: &[&str], value: Value) -> Change {
    let path: Vec<String> = path.iter().map(|p| p.to_string()).collect();
    Box::new(move |data| {
        let keys: Vec<&str> = path.iter().map(String::as_str).collect();
        let (last, rest) = keys.split_last().unwrap();
        walk(data, rest).set(*last, value.clone());
    })
}

fn put_text(path: &[&str], key: Text, value: Value) -> Change {
    let path: Vec<String> = path.iter().map(|p| p.to_string()).collect();
    Box::new(move |data| {
        let keys: Vec<&str> = path.iter().map(String::as_str).collect();
        walk(data, &keys).set(key.clone(), value.clone());
    })
}

fn drop(path: &[&str]) -> Change {
    let path: Vec<String> = path.iter().map(|p| p.to_string()).collect();
    Box::new(move |data| {
        let keys: Vec<&str> = path.iter().map(String::as_str).collect();
        let (last, rest) = keys.split_last().unwrap();
        walk(data, rest).remove(last);
    })
}

fn changed(changes: &[Change]) -> Value {
    let mut data = sample();
    for change in changes {
        change(&mut data);
    }
    data
}

const AVX2: [&str; 2] = ["packages", "win-x64-avx2"];
const INSTALLED: [&str; 3] = ["packages", "win-x64-avx2", "installed"];
const FULL: [&str; 4] = ["packages", "win-x64-avx2", "installed", "full"];
const DELTAS: [&str; 4] = ["packages", "win-x64-avx2", "installed", "deltas"];

fn with(path: &[&str], more: &[&str]) -> Vec<String> {
    path.iter().chain(more).map(|p| p.to_string()).collect()
}

fn refs(path: &[String]) -> Vec<&str> {
    path.iter().map(String::as_str).collect()
}

/// A manifest with one package: short enough to change every bit of it.
fn small() -> Vec<u8> {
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

/// A key pair made for the tests from a phrase: never a release key.
fn key_pair(phrase: &str) -> ([u8; 32], Vec<u8>) {
    let private = sha256::digest(format!("test key, never a release key: {phrase}").as_bytes());
    (private, public_key_of(&private).to_vec())
}

/// An Ed25519 signature of any bytes, as a careless or hostile holder of the key could make.
fn raw_sig(private: &[u8; 32], message: &[u8]) -> Vec<u8> {
    ed25519::sign(private, message).to_vec()
}

fn signed(manifest: &[u8], private: &[u8], public: &[u8], at: i64) -> Result<Vec<u8>, Error> {
    sign(manifest, private, public, &hosts(), at)
}

/// The same text with its last digit as an Arabic-Indic one: a digit to Unicode, not to this format.
fn other_digits(text: &str) -> String {
    let last = text.chars().last().unwrap().to_digit(10).unwrap();
    format!("{}{}", &text[..text.len() - 1], char::from_u32(0x660 + last).unwrap())
}

fn manifest_error(result: Result<Vec<u8>, Error>) -> String {
    match result {
        Err(error @ Error::Manifest(_)) => error.to_string(),
        other => panic!("not a manifest error: {other:?}"),
    }
}

// (what is wrong, the change to the example, what the message must say)
fn invalid() -> Vec<(&'static str, Change, &'static str)> {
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
fn bad_urls() -> Vec<(&'static str, Value, &'static str)> {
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

// --- SchemaTests ---------------------------------------------------------------------------------------------------

#[test]
fn test_the_example_is_a_valid_manifest_with_every_key() {
    let data = sample();
    assert!(problems(&data, &hosts()).is_empty());
    let mut names: Vec<&str> = data
        .as_map()
        .unwrap()
        .iter()
        .map(|(k, _)| k.as_str().unwrap())
        .collect();
    names.sort();
    let mut top = TOP_KEYS.to_vec();
    top.sort();
    assert_eq!(names, top);
    let version = data.get("version").unwrap().as_str().unwrap();
    assert_eq!(
        data.get("chromium_version").unwrap().as_str().unwrap(),
        chromium_of(version).unwrap()
    );
    let deltas = walk(&mut data.clone(), &DELTAS).clone();
    assert_eq!(deltas.as_map().unwrap().len(), 1);
    assert!(deltas.get(OLD).is_some());
}

#[test]
fn test_what_else_is_valid() {
    let full = Value::map([("full", entry())]);
    let every = object(
        VARIANTS
            .iter()
            .map(|v| {
                (
                    v.to_string(),
                    Value::map([("installed", full.clone()), ("portable", full.clone())]),
                )
            })
            .collect(),
    );
    let valid: Vec<(&str, Change)> = vec![
        ("another channel", put(&["channel"], "beta-2".into())),
        ("not critical", put(&["critical"], false.into())),
        (
            "an updater version equal to the version",
            put(&["min_updater_version"], NEW.into()),
        ),
        (
            "good for exactly 90 days",
            put(&["expires"], format_time(published() + 90 * DAY).unwrap().into()),
        ),
        ("the last serial of the day", put(&["serial"], (SERIAL + 99).into())),
        (
            "a portable package alone",
            put(&AVX2, Value::map([("portable", full.clone())])),
        ),
        ("every variant", put(&["packages"], every)),
        (
            "eight deltas",
            put(
                &DELTAS,
                object((2000..2008).map(|n| (format!("158.0.8127.{n}"), entry())).collect()),
            ),
        ),
        ("the largest size", put(&refs(&with(&FULL, &["size"])), MAX_INT.into())),
        (
            "a path of every allowed character",
            put(
                &refs(&with(&FULL, &["url"])),
                "https://github.com/A-z_0.9~+/x.tar.xz".into(),
            ),
        ),
        (
            "an address of 1024 characters",
            put(
                &refs(&with(&FULL, &["url"])),
                format!("https://github.com/{}", "a".repeat(1005)).into(),
            ),
        ),
    ];
    for (name, change) in valid {
        assert_eq!(problems(&changed(&[change]), &hosts()), Vec::<String>::new(), "{name}");
    }
}

#[test]
fn test_each_invalid_manifest_is_refused_with_a_message_that_names_the_field() {
    for (name, change, message) in invalid() {
        let data = changed(&[change]);
        let found = problems(&data, &hosts());
        assert!(found.iter().any(|p| p.contains(message)), "{name}: {found:?}");
        let refused = manifest_error(serialize(&data, &hosts()));
        assert!(refused.contains(message), "{name}: {refused}");
    }
}

#[test]
fn test_every_top_level_key_is_required() {
    for key in TOP_KEYS {
        let found = problems(&changed(&[drop(&[key])]), &hosts());
        assert!(found.contains(&format!("missing key \"{key}\"")), "{key}: {found:?}");
    }
}

#[test]
fn test_only_https_addresses_on_allowed_hosts_and_of_the_plain_form() {
    for (name, url, message) in bad_urls() {
        let problem = url_problem(&url, &hosts()).unwrap_or_else(|| "accepted".into());
        assert!(problem.contains(message), "{name}: {problem}");
        let found = problems(&changed(&[put(&refs(&with(&FULL, &["url"])), url)]), &hosts());
        assert_eq!(found.len(), 1, "{name}: {found:?}");
        assert!(
            found[0].starts_with("packages/win-x64-avx2/installed/full/url: "),
            "{found:?}"
        );
    }
    let delta = changed(&[put(
        &refs(&with(&DELTAS, &[OLD, "url"])),
        "http://github.com/a.delta".into(),
    )]);
    assert!(problems(&delta, &hosts())[0].contains("deltas/158.0.8127.3000/url: must be https"));
}

#[test]
fn test_the_allowed_hosts_are_the_callers() {
    assert!(problems(&sample(), &Hosts::new(&["example.org", "github.com"]).unwrap()).is_empty());
    let found = problems(&sample(), &Hosts::new(&["example.org"]).unwrap());
    assert_eq!(found.len(), 4); // every package of the example
    assert!(
        found
            .iter()
            .all(|p| p.contains("host github.com is not on the allow-list (example.org)")),
        "{found:?}"
    );
    // a string instead of a list, None, a number and a list in a list cannot be given: the types refuse them
    for wrong in [
        &[][..],
        &["GitHub.com"],
        &["github"],
        &["https://github.com"],
        &["github.com\n"],
        &[""],
    ] {
        assert!(matches!(Hosts::new(wrong), Err(Error::Value(_))), "{wrong:?}");
    }
}

#[test]
fn test_names_from_a_manifest_are_shown_escaped_and_short() {
    let odd = "x\u{1b}[2J\nmanifest: OK";
    let found = problems(
        &changed(&[
            put(&["packages", odd], empty()),
            put(&["packages", &"v".repeat(500)], empty()),
            put(&[odd], 1.into()),
            put(&refs(&with(&INSTALLED, &[odd])), 1.into()),
            put(&refs(&with(&DELTAS, &[odd])), entry()),
        ]),
        &hosts(),
    );
    assert_eq!(found.len(), 5, "{found:?}");
    let text = found.join("\n");
    assert!(text.is_ascii());
    assert!(!text.contains('\u{1b}'));
    assert_eq!(text.matches('\n').count(), found.len() - 1);
    assert!(
        found[0].contains("unknown key \"x\\u001b[2J\\nmanifest: OK\""),
        "{}",
        found[0]
    );
    assert!(text.contains("packages/\"x\\u001b[2J\\nmanifest: OK\": unknown variant"));
    assert!(text.contains("installed: unknown key \"x\\u001b[2J\\nmanifest: OK\""));
    assert!(text.contains("deltas/\"x\\u001b[2J\\nmanifest: OK\": must be a build version"));
    assert!(found.iter().all(|p| p.len() < 220), "{found:?}");
}

#[test]
fn test_keys_that_json_cannot_give_are_problems_not_errors() {
    // In Python a caller's dict could hold bytes, numbers or None as keys; here a key is always text, so the
    // keys that come nearest are the odd texts: empty, a lone surrogate, a very long one.
    let surrogate = match &loads("\"\\ud800\"").unwrap() {
        Value::Str(text) => text.clone(),
        _ => unreachable!(),
    };
    for key in [Text::from(""), surrogate, Text::from("k".repeat(300))] {
        assert_eq!(
            problems(&changed(&[put_text(&[], key.clone(), 1.into())]), &hosts()).len(),
            1
        );
        assert_eq!(
            problems(&changed(&[put_text(&FULL, key.clone(), 1.into())]), &hosts()).len(),
            1
        );
        assert_eq!(
            problems(&changed(&[put_text(&["packages"], key.clone(), empty())]), &hosts()).len(),
            1
        );
    }
}

#[test]
fn test_every_problem_is_reported_not_only_the_first() {
    let found = problems(
        &changed(&[
            put(&["schema"], 2.into()),
            put(&["critical"], "no".into()),
            put(&refs(&with(&FULL, &["size"])), 0.into()),
        ]),
        &hosts(),
    );
    assert_eq!(found.len(), 3, "{found:?}");
}

#[test]
fn test_what_is_not_an_object_is_not_a_manifest() {
    for data in [
        Value::List(vec![]),
        "manifest".into(),
        1.into(),
        Value::Null,
        true.into(),
    ] {
        assert_eq!(problems(&data, &hosts()), ["a manifest is one JSON object"]);
    }
}

#[test]
fn test_the_variants_are_names_the_release_script_takes() {
    assert_eq!(
        VARIANTS,
        [
            "win-x64-avx2",
            "win-x64-sse4",
            "win-x64-avx512",
            "win-arm64-armv8",
            "linux-x64-avx2",
            "linux-x64-sse4",
            "linux-x64-avx512",
            "linux-arm64-armv8"
        ]
    );
    // the variants of `thoron-release release`: (win|linux)-(x64|arm64)-[a-z0-9]+
    for variant in VARIANTS {
        let parts: Vec<&str> = variant.split('-').collect();
        assert_eq!(parts.len(), 3);
        assert!(OSES.contains(&parts[0]) && ["x64", "arm64"].contains(&parts[1]));
        assert!(parts[2].bytes().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit()));
    }
}

#[test]
fn test_times_are_utc_to_the_second_in_one_written_form() {
    assert_eq!(parse_time("1970-01-01T00:00:00Z"), Ok(0));
    assert_eq!(
        parse_time("2028-02-29T23:59:59Z").unwrap() + 1,
        parse_time("2028-03-01T00:00:00Z").unwrap()
    );
    assert_eq!(format_time(published()).unwrap(), "2026-12-01T12:00:00Z");
    assert_eq!(expires() - published(), 30 * DAY);
    for wrong in [
        "2027-02-29T00:00:00Z",
        "2026-12-01T23:59:60Z",
        "2026-12-01T12:00:00z",
        "2026-12-01T12:00:00.000Z",
        "2026-12-01T12:00Z",
        " 2026-12-01T12:00:00Z",
        "",
    ] {
        assert!(parse_time(wrong).is_err(), "{wrong}");
    }
    assert!(parse_time_value(&Value::Null).is_err());
    assert!(parse_time_value(&Value::from(0)).is_err());
}

// --- BytesTests ----------------------------------------------------------------------------------------------------

fn bytes_refused(manifest: &[u8], message: &str) -> String {
    match parse(manifest, &hosts()) {
        Err(error @ Error::Manifest(_)) => {
            let text = error.to_string();
            assert!(text.contains(message), "{text}");
            text
        }
        other => panic!("not refused: {other:?}"),
    }
}

fn replace(raw: &[u8], from: &[u8], to: &[u8], count: usize) -> Vec<u8> {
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

#[test]
fn test_only_real_bytes_are_read() {
    // In Python a bytearray, a memoryview, a str or a bytes subclass that claims other contents was refused;
    // here parse takes a byte slice and nothing else, so the compiler refuses those. What is read is the slice.
    let raw = example();
    let view: &[u8] = &raw;
    assert_eq!(parse(view, &hosts()).unwrap(), parse(&raw.clone(), &hosts()).unwrap());
}

#[test]
fn test_the_example_reads_back_byte_for_byte() {
    let raw = example();
    let data = parse(&raw, &hosts()).unwrap();
    assert_eq!(data, sample());
    assert_eq!(serialize(&data, &hosts()).unwrap(), raw);
    assert!(raw.starts_with(b"{\n  \"channel\": \"stable\",\n") && raw.ends_with(b"\"\n}\n"));
}

#[test]
fn test_one_content_has_one_written_form() {
    let (raw, data) = (example(), sample());
    let flat = |sort: bool, indent: Option<usize>| {
        let style = pyjson::Style {
            indent,
            sort_keys: sort,
            ..pyjson::Style::default()
        };
        format!("{}\n", pyjson::dumps_finite(&data, style).unwrap()).into_bytes()
    };
    let no_spaces = String::from_utf8(flat(true, None))
        .unwrap()
        .replace("\": ", "\":")
        .replace(", \"", ",\"")
        .replace(", {", ",{")
        .into_bytes();
    let reversed = {
        let Value::Map(pairs) = &data else { unreachable!() };
        let back = Value::Map(pairs.iter().rev().cloned().collect());
        format!(
            "{}\n",
            pyjson::dumps_finite(
                &back,
                pyjson::Style {
                    indent: Some(2),
                    sort_keys: false,
                    ..pyjson::Style::default()
                }
            )
            .unwrap()
        )
        .into_bytes()
    };
    let other_forms: Vec<(&str, Vec<u8>)> = vec![
        ("one line", flat(true, None)),
        ("no spaces", no_spaces),
        ("four spaces a level", flat(true, Some(4))),
        ("keys in another order", reversed),
        ("no line end at the end", raw[..raw.len() - 1].to_vec()),
        ("two line ends at the end", [&raw[..], b"\n"].concat()),
        ("a space at the start", [&b" "[..], &raw].concat()),
        ("a space at the end of a line", replace(&raw, b"{\n", b"{ \n", 1)),
        (
            "an escape for a plain letter",
            replace(&raw, b"\"stable\"", b"\"stabl\\u0065\"", usize::MAX),
        ),
        ("an escaped slash", replace(&raw, b"https://", b"https:\\/\\/", 1)),
    ];
    for (name, manifest) in other_forms {
        assert_ne!(manifest, raw, "{name}");
        bytes_refused(&manifest, "not in canonical form");
    }
}

#[test]
fn test_the_written_form_is_what_the_spec_words_and_needs_no_json_library() {
    fn written(value: &Value, level: usize) -> String {
        // section 3 of the spec, line for line
        match value {
            Value::Bool(b) => if *b { "true" } else { "false" }.into(),
            Value::Int(digits) => digits.clone(),
            Value::Str(text) => format!("\"{}\"", text.as_str().unwrap()),
            Value::Map(pairs) => {
                let mut sorted: Vec<&(Text, Value)> = pairs.iter().collect();
                sorted.sort_by(|a, b| a.0.cmp(&b.0));
                let members: Vec<String> = sorted
                    .iter()
                    .map(|(k, v)| {
                        format!(
                            "{}\"{}\": {}",
                            "  ".repeat(level + 1),
                            k.as_str().unwrap(),
                            written(v, level + 1)
                        )
                    })
                    .collect();
                format!("{{\n{}\n{}}}", members.join(",\n"), "  ".repeat(level))
            }
            _ => unreachable!(),
        }
    }
    let package = Value::map([
        ("full", entry()),
        (
            "deltas",
            object((0..8).map(|n| (format!("158.0.8127.{n}"), entry())).collect()),
        ),
    ]);
    let every = changed(&[
        put(
            &["packages"],
            object(
                VARIANTS
                    .iter()
                    .map(|v| {
                        (
                            v.to_string(),
                            Value::map([
                                ("installed", package.clone()),
                                ("portable", Value::map([("full", entry())])),
                            ]),
                        )
                    })
                    .collect(),
            ),
        ),
        put(&["critical"], false.into()),
    ]);
    for data in [sample(), every] {
        let raw = serialize(&data, &hosts()).unwrap();
        assert_eq!(format!("{}\n", written(&data, 0)).into_bytes(), raw);
        assert!(raw.len() < MAX_MANIFEST_BYTES);
    }
}

#[test]
fn test_only_printable_ascii_and_lf() {
    let raw = example();
    bytes_refused(
        &replace(&raw, b"\n", b"\r\n", usize::MAX),
        "offset 1: a CR (line ends are LF alone)",
    );
    bytes_refused(&replace(&raw, b"  ", b"\t", usize::MAX), "offset 2: a tab");
    bytes_refused(
        &[&b"\xef\xbb\xbf"[..], &raw].concat(),
        "offset 0: a byte that is no text",
    );
    bytes_refused(
        &[&raw[..], b"\x00"].concat(),
        &format!("offset {}: a byte that is no text", raw.len()),
    );
    bytes_refused(
        &replace(&raw, b"stable", b"stabl\xc3\xa9", usize::MAX),
        "offset 21: a byte that is no text",
    );
    bytes_refused(
        &replace(&raw, b"stable", b"stabl\x7f", usize::MAX),
        "offset 21: a byte that is no text",
    );
    let secret: Vec<u8> = (0x80..0xA0).collect(); // a binary file given by mistake: none of it is repeated
    let message = bytes_refused(&secret, "offset 0: a byte that is no text");
    assert!(!message.contains("80"));
}

#[test]
fn test_json_that_two_readers_could_read_differently() {
    let raw = example();
    bytes_refused(
        &replace(&raw, b"  \"schema\": 1,\n", b"  \"schema\": 1,\n  \"schema\": 1,\n", 1),
        "duplicate key \"schema\"",
    );
    bytes_refused(
        &replace(
            &raw,
            b"\"size\": 9437184,",
            b"\"size\": 9437184,\n            \"size\": 1,",
            1,
        ),
        "duplicate key \"size\"",
    );
    for number in ["9437184.0", "9437e3", "1E2", "NaN", "Infinity", "-Infinity", "0.5"] {
        bytes_refused(
            &replace(
                &raw,
                b"\"size\": 9437184",
                format!("\"size\": {number}").as_bytes(),
                usize::MAX,
            ),
            "a number that is not a whole number written in digits",
        );
    }
    bytes_refused(&replace(&raw, b"\"schema\": 1", b"\"schema\": 01", 1), "not JSON");
    bytes_refused(
        &replace(&raw, b"\"schema\": 1", b"\"schema\": -0", 1),
        "schema: must be 1",
    );
    bytes_refused(
        &replace(&raw, b"\"critical\": true", b"\"critical\": null", 1),
        "critical: must be true or false",
    );
}

#[test]
fn test_what_is_not_a_manifest_at_all() {
    let raw = example();
    bytes_refused(b"", "a manifest is 1 to 262144 bytes, not 0");
    bytes_refused(
        &vec![b' '; MAX_MANIFEST_BYTES + 1],
        "a manifest is 1 to 262144 bytes, not 262145",
    );
    bytes_refused(&vec![b' '; MAX_MANIFEST_BYTES], "not JSON");
    bytes_refused(b"update\n", "not JSON");
    bytes_refused(&raw[..200], "not JSON");
    bytes_refused(&[&raw[..], &raw].concat(), "not JSON");
    bytes_refused(&vec![b'['; 100000], "not JSON");
    for other in [&b"[]\n"[..], b"\"manifest\"\n", b"1\n", b"null\n"] {
        bytes_refused(other, "a manifest is one JSON object");
    }
    bytes_refused(b"{}\n", "missing key \"channel\"");
}

#[test]
fn test_another_file_given_by_mistake_is_not_repeated_in_the_message() {
    for other in [
        &b"3e7 is how this file starts\n"[..],
        b"12E+5 and so on\n",
        b"-0.25\n",
        b"8675309 then text\n",
        b"words only\n",
    ] {
        let message = bytes_refused(other, "");
        assert!(
            !message.contains(std::str::from_utf8(&other[..3]).unwrap()),
            "{message}"
        );
    }
}

#[test]
fn test_a_manifest_is_refused_for_an_address_outside_the_callers_hosts() {
    match parse(&example(), &Hosts::new(&["example.org"]).unwrap()) {
        Err(Error::Manifest(found)) => {
            assert!(found.join("; ").contains("host github.com is not on the allow-list"));
            assert_eq!(found.len(), 4);
        }
        other => panic!("{other:?}"),
    }
}

// --- SignatureTests ------------------------------------------------------------------------------------------------

struct Signed {
    private: [u8; 32],
    public: Vec<u8>,
    raw: Vec<u8>,
    signature: Vec<u8>,
}

fn signed_example() -> Signed {
    let (private, public) = key_pair("signature tests");
    let raw = example();
    let signature = signed(&raw, &private, &public, now()).unwrap();
    Signed {
        private,
        public,
        raw,
        signature,
    }
}

fn sig_refused(manifest: &[u8], signature: &[u8], public_key: &[u8]) {
    assert!(matches!(
        verify(manifest, signature, public_key, &hosts()),
        Err(Error::Signature(_))
    ));
}

#[test]
fn test_a_signed_manifest_verifies_and_gives_its_content() {
    let s = signed_example();
    assert_eq!(verify(&s.raw, &s.signature, &s.public, &hosts()).unwrap(), sample());
    assert!(signature_holds(&s.raw, &s.signature, &s.public));
}

#[test]
fn test_the_signature_is_64_bytes_apart_from_the_manifest_over_prefix_and_bytes() {
    let s = signed_example();
    assert_eq!(s.signature.len(), 64);
    assert_eq!(SIGNATURE_PREFIX, b"thoron-update-manifest-v1\n");
    assert_eq!(
        signed_message(&s.raw),
        [&b"thoron-update-manifest-v1\n"[..], &s.raw].concat()
    );
    assert_eq!(s.signature, raw_sig(&s.private, &signed_message(&s.raw)));
    assert_eq!(s.signature, signed(&s.raw, &s.private, &s.public, now()).unwrap());
    assert_eq!(public_key_of(&s.private).to_vec(), s.public);
}

#[test]
fn test_any_changed_bit_of_the_manifest_fails_and_nothing_is_parsed() {
    // In Python parse() and json.loads were made to fail had they been reached; here signature_holds reads
    // nothing as data by its make, and a changed byte is refused as a signature error, before parse
    let s = signed_example();
    let raw = small();
    let signature = signed(&raw, &s.private, &s.public, now()).unwrap();
    assert!(raw.len() < 700);
    let mut tried = 0;
    for offset in 0..raw.len() {
        for bit in 0..8 {
            let mut flipped = raw.clone();
            flipped[offset] ^= 1 << bit;
            assert!(!signature_holds(&flipped, &signature, &s.public), "{offset} {bit}");
            tried += 1;
        }
        let mut flipped = raw.clone();
        flipped[offset] ^= 0xFF;
        sig_refused(&flipped, &signature, &s.public);
    }
    assert_eq!(tried, raw.len() * 8);
    assert_eq!(
        verify(&raw, &signature, &s.public, &hosts())
            .unwrap()
            .get("serial")
            .unwrap()
            .as_int(),
        Some(SERIAL)
    );
}

#[test]
fn test_any_changed_bit_of_the_signature_fails() {
    let s = signed_example();
    for offset in 0..s.signature.len() {
        for change in (0..8).map(|bit| 1u8 << bit).chain([0xFF]) {
            let mut flipped = s.signature.clone();
            flipped[offset] ^= change;
            assert!(!signature_holds(&s.raw, &flipped, &s.public), "{offset} {change}");
        }
        let mut flipped = s.signature.clone();
        flipped[offset] ^= 1;
        sig_refused(&s.raw, &flipped, &s.public);
    }
}

#[test]
fn test_a_byte_more_or_less_fails() {
    let s = signed_example();
    sig_refused(&s.raw[..s.raw.len() - 1], &s.signature, &s.public);
    sig_refused(&[&s.raw[..], b"\n"].concat(), &s.signature, &s.public);
    sig_refused(&[&b"\n"[..], &s.raw].concat(), &s.signature, &s.public);
    sig_refused(&s.raw, &s.signature[..63], &s.public);
    sig_refused(&s.raw, &[&s.signature[..], b"\x00"].concat(), &s.public);
    sig_refused(&s.raw, b"", &s.public);
    sig_refused(&s.raw, base64::encode(&s.signature).as_bytes(), &s.public);
    sig_refused(&s.raw, &[0u8; 64], &s.public);
}

/// 32 little-endian bytes plus `times` the group order; None when the sum needs more than 256 bits.
fn plus_order(s: &[u8], times: u64) -> Option<Vec<u8>> {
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

#[test]
fn test_a_signature_with_s_out_of_range_fails() {
    let s = signed_example();
    let mut tried = 0;
    for times in 1..16 {
        // the same S plus the group order: equal on the curve, not as bytes
        if let Some(bigger) = plus_order(&s.signature[32..], times) {
            sig_refused(&s.raw, &[&s.signature[..32], &bigger].concat(), &s.public);
            tried += 1;
        }
    }
    assert!(tried >= 7);
}

#[test]
fn test_another_key_fails() {
    let s = signed_example();
    sig_refused(&s.raw, &s.signature, &key_pair("another").1);
    sig_refused(&s.raw, &s.signature, &s.public[..31]);
    sig_refused(&s.raw, &s.signature, &[&s.public[..], b"\x00"].concat());
    sig_refused(&s.raw, &s.signature, &[0u8; 32]);
}

/// Numbers modulo p = 2^255 - 19 for the test below, in four 64-bit words: the curve from its equation.
mod curve {
    pub type U = [u64; 4];
    const P: U = [
        0xffffffffffffffed,
        0xffffffffffffffff,
        0xffffffffffffffff,
        0x7fffffffffffffff,
    ];

    pub fn small(n: u64) -> U {
        [n, 0, 0, 0]
    }

    fn sub_p_if_needed(x: U) -> U {
        let mut out = [0u64; 4];
        let mut borrow = 0u64;
        for i in 0..4 {
            let (d1, b1) = x[i].overflowing_sub(P[i]);
            let (d2, b2) = d1.overflowing_sub(borrow);
            out[i] = d2;
            borrow = (b1 | b2) as u64;
        }
        if borrow == 0 {
            out
        } else {
            x
        }
    }

    /// x + 19 * (x >> 255), for x below 2^256 * 2.
    fn fold(lo: U, top: u64) -> U {
        // the value is lo + top * 2^256; 2^256 = 38 and 2^255 = 19 modulo p
        let mut acc = [0u128; 4];
        for i in 0..4 {
            acc[i] = lo[i] as u128;
        }
        acc[0] += top as u128 * 38;
        let mut out = [0u64; 4];
        let mut carry = 0u128;
        for i in 0..4 {
            let sum = acc[i] + carry;
            out[i] = sum as u64;
            carry = sum >> 64;
        }
        let mut again = (carry as u64) * 2 + (out[3] >> 63);
        out[3] &= 0x7fffffffffffffff;
        while again > 0 {
            let mut carry = again as u128 * 19;
            for word in out.iter_mut() {
                let sum = *word as u128 + carry;
                *word = sum as u64;
                carry = sum >> 64;
            }
            again = out[3] >> 63;
            out[3] &= 0x7fffffffffffffff;
        }
        sub_p_if_needed(out)
    }

    pub fn add(a: U, b: U) -> U {
        let mut out = [0u64; 4];
        let mut carry = 0u128;
        for i in 0..4 {
            let sum = a[i] as u128 + b[i] as u128 + carry;
            out[i] = sum as u64;
            carry = sum >> 64;
        }
        fold(out, carry as u64)
    }

    pub fn neg(a: U) -> U {
        if a == [0; 4] {
            return a;
        }
        let mut out = [0u64; 4];
        let mut borrow = 0u64;
        for i in 0..4 {
            let (d1, b1) = P[i].overflowing_sub(a[i]);
            let (d2, b2) = d1.overflowing_sub(borrow);
            out[i] = d2;
            borrow = (b1 | b2) as u64;
        }
        out
    }

    pub fn mul(a: U, b: U) -> U {
        let mut wide = [0u128; 8];
        for i in 0..4 {
            for j in 0..4 {
                let product = a[i] as u128 * b[j] as u128;
                wide[i + j] += product & 0xffffffffffffffff;
                wide[i + j + 1] += product >> 64;
            }
        }
        let mut words = [0u64; 8];
        let mut carry = 0u128;
        for i in 0..8 {
            let sum = wide[i] + carry;
            words[i] = sum as u64;
            carry = sum >> 64;
        }
        // lo + hi * 2^256 = lo + 38 hi
        let lo = [words[0], words[1], words[2], words[3]];
        let mut acc = [0u128; 5];
        for i in 0..4 {
            acc[i] += lo[i] as u128 + words[4 + i] as u128 * 38;
        }
        let mut out = [0u64; 4];
        let mut carry = 0u128;
        for i in 0..4 {
            let sum = acc[i] + carry;
            out[i] = sum as u64;
            carry = sum >> 64;
        }
        fold(out, carry as u64)
    }

    pub fn pow(a: U, e: U) -> U {
        let mut out = small(1);
        for i in (0..256).rev() {
            out = mul(out, out);
            if (e[i / 64] >> (i % 64)) & 1 == 1 {
                out = mul(out, a);
            }
        }
        out
    }

    pub fn minus(a: U, n: u64) -> U {
        add(a, neg(small(n)))
    }

    pub fn inverse(a: U) -> U {
        pow(a, [P[0] - 2, P[1], P[2], P[3]])
    }

    /// (p + 3) / 8 and (p - 1) / 4 as exponents.
    pub fn p_plus_3_over_8() -> U {
        [
            0xfffffffffffffffe,
            0xffffffffffffffff,
            0xffffffffffffffff,
            0x0fffffffffffffff,
        ]
    }

    pub fn p_minus_1_over_4() -> U {
        [
            0xfffffffffffffffb,
            0xffffffffffffffff,
            0xffffffffffffffff,
            0x1fffffffffffffff,
        ]
    }

    pub fn p() -> U {
        P
    }
}

#[test]
fn test_the_weak_keys_are_the_points_of_small_order() {
    // edwards25519 from its equation, so the list is checked against the curve and not against a copy
    use curve::*;
    let d = mul(neg(small(121665)), inverse(small(121666)));
    let order: U = [0x5812631a5cf5d3ed, 0x14def9dea2f79cd6, 0, 0x1000000000000000];
    type Point = (U, U);
    let add_points = |a: Point, b: Point| -> Point {
        let k = mul(mul(mul(mul(d, a.0), b.0), a.1), b.1);
        (
            mul(add(mul(a.0, b.1), mul(b.0, a.1)), inverse(add(small(1), k))),
            mul(add(mul(a.1, b.1), mul(a.0, b.0)), inverse(add(small(1), neg(k)))),
        )
    };
    let times = |n: U, point: Point| -> Point {
        let mut total = (small(0), small(1));
        let mut doubled = point;
        for i in 0..256 {
            if (n[i / 64] >> (i % 64)) & 1 == 1 {
                total = add_points(total, doubled);
            }
            doubled = add_points(doubled, doubled);
        }
        total
    };
    let on_curve = |y: U| -> Option<Point> {
        let yy = mul(y, y);
        let square = mul(minus(yy, 1), inverse(add(mul(d, yy), small(1))));
        let mut x = pow(square, p_plus_3_over_8());
        if minus(mul(x, x), 0) != square {
            x = mul(x, pow(small(2), p_minus_1_over_4()));
        }
        (mul(x, x) == square).then_some((x, y))
    };
    let mut small_order: Vec<Point> = Vec::new();
    let mut y = 2u64;
    while small_order.len() < 8 {
        let point = on_curve(small(y));
        y += 1;
        if let Some(point) = point {
            let torsion = times(order, point);
            for n in 0..8 {
                let found = times(small(n), torsion);
                if !small_order.contains(&found) {
                    small_order.push(found);
                }
            }
        }
    }
    assert_eq!(small_order.len(), 8);
    assert!(small_order
        .iter()
        .all(|point| times(small(8), *point) == (small(0), small(1))));
    let bytes = |u: U| -> [u8; 32] {
        let mut out = [0u8; 32];
        for i in 0..4 {
            out[8 * i..8 * i + 8].copy_from_slice(&u[i].to_le_bytes());
        }
        out
    };
    // y; the sign of x is the top bit
    let mut written: Vec<[u8; 32]> = small_order.iter().map(|point| bytes(point.1)).collect();
    // the same y written above p
    for extra in [0u64, 1] {
        let mut above = p();
        let mut carry = extra as u128;
        for word in above.iter_mut() {
            let sum = *word as u128 + carry;
            *word = sum as u64;
            carry = sum >> 64;
        }
        written.push(bytes(above));
    }
    written.sort();
    written.dedup();
    let mut weak = weak_keys();
    weak.sort();
    assert_eq!(written, weak);
    assert_eq!(WEAK_KEYS.len(), 7);
}

#[test]
fn test_what_is_no_key_verifies_nothing() {
    let s = signed_example();
    let mut made_up = [0u8; 64]; // R the neutral point and S zero: this fits a key of small order
    made_up[0] = 1;
    let mut weak = weak_keys();
    weak.sort();
    for masked in weak {
        let mut top = masked;
        top[31] |= 0x80;
        for key in [masked, top] {
            assert!(!usable_key(&key));
            assert!(!signature_holds(&s.raw, &s.signature, &key));
            for n in 0..64 {
                let message = format!("{n}\n");
                assert!(!signature_holds(message.as_bytes(), &made_up, &key));
                assert!(!signature_holds(
                    message.as_bytes(),
                    &[&key[..], &[0u8; 32]].concat(),
                    &key
                ));
                assert!(!signature_holds(message.as_bytes(), &[0u8; 64], &key));
            }
            sig_refused(&s.raw, &made_up, &key);
        }
    }
    assert!(usable_key(&s.public));
    for wrong in [&s.public[..31], &[&s.public[..], b"\x00"].concat(), b""] {
        assert!(!usable_key(wrong));
    }
}

#[test]
fn test_only_real_bytes_are_verified() {
    // Python refused anything that only acted like bytes (a bytes subclass with other contents, a bytearray, a
    // memoryview, a str, a list, None); verify and signature_holds take byte slices only, so the compiler does.
    let s = signed_example();
    let manifest: &[u8] = &s.raw;
    assert!(verify(manifest, &s.signature, &s.public, &hosts()).is_ok());
    assert!(!signature_holds(&small(), &s.signature, &s.public));
}

#[test]
fn test_a_signature_made_for_another_purpose_fails() {
    let s = signed_example();
    let cases: Vec<(&str, Vec<u8>)> = vec![
        ("the bare bytes, no purpose", s.raw.clone()),
        ("another schema", [&b"thoron-update-manifest-v2\n"[..], &s.raw].concat()),
        (
            "the prefix without its line end",
            [&b"thoron-update-manifest-v1"[..], &s.raw].concat(),
        ),
        ("the checksum of the manifest", sha256::digest(&s.raw).to_vec()),
    ];
    for (name, message) in cases {
        let made = raw_sig(&s.private, &message);
        assert!(!signature_holds(&s.raw, &made, &s.public), "{name}");
        sig_refused(&s.raw, &made, &s.public);
    }
}

#[test]
fn test_a_signature_of_the_ad_blockers_resources_is_none_of_a_manifest_and_the_reverse() {
    // the other tool's format (`thoron-adblock-resources`, crates/adblock-resources): what is signed is
    // its header, the serial, an empty line and the resources
    let s = signed_example();
    let resources = format!(
        "[{{\"name\": \"noop.js\", \"kind\": {{\"mime\": \"application/javascript\"}}, \"content\": \"{}\"}}]",
        base64::encode(b"(function() {})();")
    );
    let header = "thoron-adblock-resources 1";
    let message = format!("{header}\nserial: 2026120100\n\n{resources}");
    let theirs = raw_sig(&s.private, message.as_bytes()); // the same key, the other tool
    assert_eq!(theirs.len(), 64);
    assert!(ed25519::verify(&s.public, message.as_bytes(), &theirs));
    sig_refused(&s.raw, &theirs, &s.public);
    sig_refused(message.as_bytes(), &theirs, &s.public); // even the very bytes it was made for
    assert!(!message.as_bytes().starts_with(SIGNATURE_PREFIX));
    assert!(!signed_message(&s.raw).starts_with(header.as_bytes()));
    // and a manifest's signature is no signature of the resources
    assert!(!ed25519::verify(&s.public, message.as_bytes(), &s.signature));
}

#[test]
fn test_signed_bytes_that_are_no_manifest_are_refused_after_the_signature() {
    let s = signed_example();
    let compact = {
        let style = pyjson::Style {
            indent: None,
            sort_keys: true,
            ..pyjson::Style::default()
        };
        format!("{}\n", pyjson::dumps_finite(&sample(), style).unwrap()).into_bytes()
    };
    let extra = canonical(&changed(&[put(&["notes"], "x".into())])).unwrap();
    for (name, manifest, message) in [
        ("another written form", compact, "not in canonical form"),
        ("an unknown key", extra, "unknown key \"notes\""),
        ("an empty object", b"{}\n".to_vec(), "missing key"),
        ("no JSON", b"update\n".to_vec(), "not JSON"),
    ] {
        let signature = raw_sig(&s.private, &signed_message(&manifest));
        match verify(&manifest, &signature, &s.public, &hosts()) {
            Err(error @ Error::Manifest(_)) => assert!(error.to_string().contains(message), "{name}: {error}"),
            other => panic!("{name}: {other:?}"),
        }
        sig_refused(&manifest, &s.signature, &s.public); // and with a wrong signature it is never read
    }
}

#[test]
fn test_a_float_json_cannot_hold_is_refused_in_python_s_words() {
    let nan = changed(&[put(&["notes"], Value::Float(f64::NAN))]);
    let words = canonical(&nan).unwrap_err().to_string();
    assert!(
        words.ends_with("Out of range float values are not JSON compliant: nan"),
        "{words}"
    );
    let both = Value::Map(
        vec![
            ("z".into(), Value::Float(f64::NEG_INFINITY)),
            ("a".into(), Value::Float(f64::INFINITY)),
        ]
        .into(),
    );
    let words = canonical(&both).unwrap_err().to_string();
    assert!(
        words.ends_with("Out of range float values are not JSON compliant: inf"),
        "{words}"
    );
}

#[test]
fn test_only_a_valid_manifest_in_its_written_form_is_signed() {
    let s = signed_example();
    let one_line = pyjson::dumps_finite(
        &sample(),
        pyjson::Style {
            indent: None,
            sort_keys: false,
            ..pyjson::Style::default()
        },
    )
    .unwrap()
    .into_bytes();
    for manifest in [
        one_line,
        canonical(&changed(&[put(&["schema"], 2.into())])).unwrap(),
        [&s.raw[..], b"\n"].concat(),
        b"{}\n".to_vec(),
        Vec::new(),
    ] {
        assert!(matches!(
            signed(&manifest, &s.private, &s.public, now()),
            Err(Error::Manifest(_))
        ));
    }
    assert!(matches!(
        sign(
            &s.raw,
            &s.private,
            &s.public,
            &Hosts::new(&["example.org"]).unwrap(),
            now()
        ),
        Err(Error::Manifest(_))
    ));
}

#[test]
fn test_nothing_is_signed_that_a_copy_would_refuse_for_its_dates() {
    let s = signed_example();
    let slack = SIGNING_SLACK_SECONDS;
    assert_eq!(slack, 600);
    assert_eq!(
        signed(&s.raw, &s.private, &s.public, published() - slack).unwrap(),
        s.signature
    );
    assert_eq!(
        signed(&s.raw, &s.private, &s.public, expires() - 1).unwrap(),
        s.signature
    );
    for (name, at, message) in [
        (
            "dated ahead of the clock",
            published() - slack - 1,
            "published: 2026-12-01T12:00:00Z is ahead of the clock (2026-12-01T11:49:59Z)",
        ),
        (
            "dated a year ahead",
            published() - 365 * DAY,
            "is ahead of the clock (2025-12-01T12:00:00Z)",
        ),
        (
            "expired this second",
            expires(),
            "expires: 2026-12-31T12:00:00Z has passed",
        ),
        (
            "expired long ago",
            expires() + 365 * DAY,
            "has passed (the clock says 2027-12-31T12:00:00Z)",
        ),
    ] {
        let refused = manifest_error(signed(&s.raw, &s.private, &s.public, at));
        assert!(refused.contains(message), "{name}: {refused}");
    }
    // a clock that is no whole number of seconds cannot be given: `now` is an i64
}

#[test]
fn test_nothing_is_signed_with_a_key_other_than_the_one_copies_hold() {
    let s = signed_example();
    let (other_private, other_public) = key_pair("other");
    let mut small_order = [0u8; 32];
    small_order[0] = 1;
    let cases: Vec<(&str, Vec<u8>, Vec<u8>)> = vec![
        ("another private key", other_private.to_vec(), s.public.clone()),
        ("another public key", s.private.to_vec(), other_public),
        ("a short private key", s.private[..31].to_vec(), s.public.clone()),
        (
            "a long private key",
            [&s.private[..], b"\x00"].concat(),
            s.public.clone(),
        ),
        ("no private key", Vec::new(), s.public.clone()),
        ("a short public key", s.private.to_vec(), s.public[..31].to_vec()),
        ("a public key of zeros", s.private.to_vec(), vec![0u8; 32]),
        ("a public key of small order", s.private.to_vec(), small_order.to_vec()),
    ];
    for (name, private, public) in cases {
        match signed(&s.raw, &private, &public, now()) {
            Err(Error::Value(text)) => {
                assert!(!text.contains(&base64::encode(&s.private)), "{name}");
                assert!(!text.contains(&hex(&s.private)), "{name}");
            }
            other => panic!("{name}: {other:?}"),
        }
    }
}

#[test]
fn test_a_signature_that_does_not_verify_is_not_handed_out() {
    let s = signed_example();
    let bare = raw_sig(&s.private, &s.raw);
    for (name, wrong) in [
        ("zeros", vec![0u8; 64]),
        ("a short one", s.signature[..63].to_vec()),
        ("a signature of the bare bytes", bare),
    ] {
        let signer = move |_: &[u8; 32], _: &[u8]| wrong.clone();
        let made = sign_using(&s.raw, &s.private, &s.public, &hosts(), now(), &signer);
        assert!(matches!(made, Err(Error::Signature(_))), "{name}");
    }
}

#[test]
fn test_a_valid_signature_does_not_open_other_hosts() {
    let s = signed_example();
    assert!(matches!(
        verify(&s.raw, &s.signature, &s.public, &Hosts::new(&["example.org"]).unwrap()),
        Err(Error::Manifest(_))
    ));
    assert!(matches!(Hosts::new(&["github.com/"]), Err(Error::Value(_))));
}

#[test]
fn test_too_many_bytes_are_refused_unread() {
    // the length is checked before the signature: a signature that would hold is not even looked at
    let s = signed_example();
    let huge = vec![b' '; MAX_MANIFEST_BYTES + 1];
    let signature = raw_sig(&s.private, &signed_message(&huge));
    assert!(matches!(
        verify(&huge, &signature, &s.public, &hosts()),
        Err(Error::Manifest(_))
    ));
}

// --- DecisionTests -------------------------------------------------------------------------------------------------

// The outcomes in the order of their checks: steps 7 to 14 of the spec.
const ORDER: [&str; 8] = [
    WRONG_CHANNEL,
    REPLAYED,
    NOT_YET_VALID,
    EXPIRED,
    DOWNGRADE,
    UPDATER_TOO_OLD,
    NO_PACKAGE,
    UPDATE,
];

/// A copy's state, owned, for the tests to change one thing at a time.
#[derive(Clone)]
struct State {
    channel: String,
    installed: String,
    updater: String,
    variant: String,
    kind: String,
    now: i64,
    last_serial: i64,
    skew: i64,
}

impl State {
    fn new() -> State {
        State {
            channel: "stable".into(),
            installed: OLD.into(),
            updater: OLD.into(),
            variant: "win-x64-avx2".into(),
            kind: "installed".into(),
            now: now(),
            last_serial: 0,
            skew: CLOCK_SKEW_SECONDS,
        }
    }

    fn copy(&self) -> CopyState<'_> {
        CopyState {
            channel: &self.channel,
            installed: &self.installed,
            updater: &self.updater,
            variant: &self.variant,
            kind: &self.kind,
            now: self.now,
            last_serial: self.last_serial,
            skew: self.skew,
        }
    }

    fn with(&self, change: impl FnOnce(&mut State)) -> State {
        let mut out = self.clone();
        change(&mut out);
        out
    }
}

fn decide_with(data: &Value, state: &State) -> Result<Decision, Error> {
    let decision = decide(data, &state.copy())?;
    assert!(OUTCOMES.contains(&decision.outcome));
    assert!(!decision.detail.is_empty());
    if decision.outcome != UPDATE {
        if decision.outcome != UPDATER_TOO_OLD {
            // P4.6: that one may carry the full package
            assert!(decision.full.is_none());
        }
        assert!(decision.delta.is_none());
    }
    Ok(decision)
}

fn decided(change: impl FnOnce(&mut State)) -> Decision {
    decide_with(&sample(), &State::new().with(change)).unwrap()
}

#[test]
fn test_a_newer_version_is_an_update_with_its_packages() {
    let decision = decided(|_| {});
    let packages = sample().get("packages").unwrap().get("win-x64-avx2").unwrap().clone();
    assert_eq!(decision.outcome, UPDATE);
    assert_eq!(decision.full.as_ref(), packages.get("installed").unwrap().get("full"));
    assert_eq!(
        decision.delta.as_ref(),
        packages.get("installed").unwrap().get("deltas").unwrap().get(OLD)
    );
    assert_eq!(
        decision.manifest.as_ref().unwrap().get("critical"),
        Some(&Value::Bool(true))
    );
    assert_eq!(decision.remember_serial, Some(SERIAL));
    assert!(!decision.cannot_verify());
    let portable = decided(|s| s.kind = "portable".into());
    assert_eq!(portable.full.as_ref(), packages.get("portable").unwrap().get("full"));
    assert_eq!(portable.delta, None);
}

#[test]
fn test_a_delta_is_offered_only_from_exactly_the_installed_version() {
    for installed in ["158.0.8127.2900", "158.0.8127.3001", "0.0.0.0"] {
        let decision = decided(|s| {
            s.installed = installed.into();
            s.updater = NEW.into();
        });
        assert_eq!((decision.outcome, &decision.delta), (UPDATE, &None), "{installed}");
        assert!(decision.full.is_some());
    }
}

#[test]
fn test_the_installed_version_is_up_to_date() {
    let decision = decided(|s| s.installed = NEW.into());
    assert_eq!(decision.outcome, UP_TO_DATE);
    assert_eq!(decision.remember_serial, Some(SERIAL));
    assert!(!decision.cannot_verify());
}

#[test]
fn test_a_manifest_below_the_installed_version_is_a_downgrade_and_installs_nothing() {
    for installed in ["158.0.8127.4501", "158.0.8128.0", "159.0.0.0"] {
        let decision = decided(|s| s.installed = installed.into());
        assert_eq!(decision.outcome, DOWNGRADE);
        assert!(decision.cannot_verify());
        assert!(decision.detail.contains("nothing older is ever installed"));
        assert_eq!(decision.remember_serial, Some(SERIAL)); // still the channel's current word
    }
}

#[test]
fn test_a_serial_below_one_already_accepted_is_a_replay() {
    let decision = decided(|s| s.last_serial = SERIAL + 1);
    assert_eq!(decision.outcome, REPLAYED);
    assert!(decision.cannot_verify());
    assert!(decision.manifest.is_none());
    assert!(decision.remember_serial.is_none());
    assert_eq!(decided(|s| s.last_serial = SERIAL).outcome, UPDATE); // the same manifest again
    assert_eq!(decided(|s| s.last_serial = SERIAL - 1).outcome, UPDATE);
    assert_eq!(
        decided(|s| {
            s.last_serial = SERIAL + 1;
            s.installed = NEW.into();
        })
        .outcome,
        REPLAYED
    );
}

#[test]
fn test_an_expired_manifest_is_cannot_verify_never_up_to_date() {
    let skew = CLOCK_SKEW_SECONDS;
    assert_eq!(skew, DAY);
    assert_eq!(decided(|s| s.now = expires() + skew).outcome, UPDATE);
    for installed in [OLD, NEW] {
        let decision = decided(|s| {
            s.now = expires() + skew + 1;
            s.installed = installed.into();
        });
        assert_eq!(decision.outcome, EXPIRED);
        assert!(decision.cannot_verify());
        assert!(decision.manifest.is_none());
        assert!(decision.remember_serial.is_none());
    }
    assert_eq!(
        decided(|s| {
            s.now = expires() + 1;
            s.skew = 0;
        })
        .outcome,
        EXPIRED
    );
    assert_eq!(
        decided(|s| {
            s.now = expires();
            s.skew = 0;
        })
        .outcome,
        UPDATE
    );
    assert_eq!(
        decided(|s| {
            s.now = expires() + 365 * DAY;
            s.installed = NEW.into();
        })
        .outcome,
        EXPIRED
    );
}

#[test]
fn test_a_manifest_dated_after_the_clock_is_not_yet_valid() {
    let skew = CLOCK_SKEW_SECONDS;
    assert_eq!(decided(|s| s.now = published() - skew).outcome, UPDATE);
    let decision = decided(|s| s.now = published() - skew - 1);
    assert_eq!(decision.outcome, NOT_YET_VALID);
    assert!(decision.cannot_verify());
    assert!(decision.manifest.is_none());
    assert!(decision.remember_serial.is_none()); // a serial from the future is not kept
    assert_eq!(
        decided(|s| {
            s.now = published() - 1;
            s.skew = 0;
        })
        .outcome,
        NOT_YET_VALID
    );
    assert_eq!(
        decided(|s| {
            s.now = published();
            s.skew = 0;
        })
        .outcome,
        UPDATE
    );
    assert_eq!(
        decided(|s| {
            s.now = 0;
            s.installed = NEW.into();
        })
        .outcome,
        NOT_YET_VALID
    );
}

#[test]
fn test_a_clock_outside_the_calendar_is_still_an_outcome() {
    for (at, outcome) in [
        (10i64.pow(15), EXPIRED),
        (253402300800, EXPIRED),
        (1 << 40, EXPIRED),
        (-(10i64.pow(15)), NOT_YET_VALID),
        (-1, NOT_YET_VALID),
    ] {
        let decision = decided(|s| s.now = at);
        assert_eq!(decision.outcome, outcome, "{at}");
        assert!(decision.remember_serial.is_none());
    }
}

#[test]
fn test_a_manifest_of_another_channel_is_refused() {
    let decision = decided(|s| s.channel = "beta".into());
    assert_eq!(decision.outcome, WRONG_CHANNEL);
    assert!(decision.cannot_verify());
    assert!(decision.manifest.is_none());
    assert!(decision.remember_serial.is_none());
    let beta = changed(&[put(&["channel"], "beta".into())]);
    let state = State::new().with(|s| s.channel = "beta".into());
    assert_eq!(decide_with(&beta, &state).unwrap().outcome, UPDATE);
}

#[test]
fn test_an_updater_below_the_minimum_does_not_apply_the_release() {
    let decision = decided(|s| s.updater = "158.0.8127.2999".into());
    assert_eq!(decision.outcome, UPDATER_TOO_OLD);
    assert!(!decision.cannot_verify());
    assert_eq!(decision.remember_serial, Some(SERIAL));
    assert!(decision.detail.contains("needs an updater of 158.0.8127.3000 or later"));
    // P4.6: the full package comes with it, for the updater inside it to apply; never a delta
    assert_eq!(decision.full, decided(|_| {}).full);
    assert!(decision.full.is_some());
    assert!(decision.delta.is_none());
    let linux = decided(|s| {
        s.updater = "158.0.8127.2999".into();
        s.variant = "linux-x64-avx2".into();
    });
    assert!(linux.full.is_none());
    assert_eq!(linux.outcome, UPDATER_TOO_OLD);
    assert_eq!(decided(|s| s.updater = OLD.into()).outcome, UPDATE);
    assert_eq!(
        decided(|s| {
            s.installed = NEW.into();
            s.updater = "1.0.0.0".into();
        })
        .outcome,
        UP_TO_DATE
    ); // nothing to apply
}

#[test]
fn test_a_release_without_a_package_for_this_copy() {
    for (variant, kind) in [
        ("linux-x64-avx2", "installed"),
        ("win-arm64-armv8", "portable"),
        ("win-x64-sse4", "portable"),
    ] {
        let decision = decided(|s| {
            s.variant = variant.into();
            s.kind = kind.into();
        });
        assert_eq!(decision.outcome, NO_PACKAGE, "{variant} {kind}");
        assert!(!decision.cannot_verify());
        assert_eq!(decision.remember_serial, Some(SERIAL));
    }
    assert_eq!(decided(|s| s.variant = "win-x64-sse4".into()).outcome, UPDATE);
}

#[test]
fn test_the_checks_come_in_one_order() {
    // A copy for which every check fails; then one thing is put right at a time.
    let mut state = State::new().with(|s| {
        s.channel = "beta".into();
        s.last_serial = SERIAL + 1;
        s.now = published() - 2 * DAY;
        s.installed = "159.0.0.0".into();
        s.updater = "1.0.0.0".into();
        s.variant = "linux-x64-avx2".into();
    });
    let put_right: [StateChange; 8] = [
        Box::new(|_| {}),
        Box::new(|s| s.channel = "stable".into()),
        Box::new(|s| s.last_serial = SERIAL),
        Box::new(|s| s.now = expires() + 2 * DAY),
        Box::new(|s| s.now = now()),
        Box::new(|s| s.installed = OLD.into()),
        Box::new(|s| s.updater = OLD.into()),
        Box::new(|s| s.variant = "win-x64-avx2".into()),
    ];
    for (outcome, change) in ORDER.iter().zip(put_right.iter()) {
        change(&mut state);
        assert_eq!(decide_with(&sample(), &state).unwrap().outcome, *outcome);
    }
    let current = decided(|s| {
        s.installed = NEW.into();
        s.updater = "1.0.0.0".into();
        s.variant = "linux-x64-avx2".into();
    });
    assert_eq!(current.outcome, UP_TO_DATE); // decided with the version, before updater and package
}

#[test]
fn test_what_the_caller_gets_wrong_is_an_error_not_an_outcome() {
    let wrong_values: [StateChange; 6] = [
        Box::new(|s| s.variant = "win-x64".into()),
        Box::new(|s| s.kind = "msi".into()),
        Box::new(|s| s.channel = "Stable".into()),
        Box::new(|s| s.channel = String::new()),
        Box::new(|s| s.skew = -1),
        Box::new(|s| s.last_serial = -1),
    ];
    for change in wrong_values {
        let state = State::new().with(change);
        assert!(matches!(decide(&sample(), &state.copy()), Err(Error::Value(_))));
    }
    let wrong_versions: [StateChange; 6] = [
        Box::new(|s| s.installed = "158.0".into()),
        Box::new(|s| s.updater = "0.1.2".into()),
        Box::new(|s| s.installed = "158.0.8127.03000".into()),
        Box::new(|s| s.installed = String::new()),
        Box::new(|s| s.updater = other_digits(OLD)),
        Box::new(|s| s.installed = format!("{OLD}\n")),
    ];
    for change in wrong_versions {
        let state = State::new().with(change);
        assert!(matches!(decide(&sample(), &state.copy()), Err(Error::Version(_))));
    }
    // a clock with a fraction, NaN, None, a serial as text: the types refuse them
}

#[test]
fn test_no_outcome_that_cannot_verify_is_called_up_to_date() {
    let mut cannot = CANNOT_VERIFY.to_vec();
    cannot.sort();
    let mut want = vec![
        BAD_SIGNATURE,
        MALFORMED,
        WRONG_CHANNEL,
        REPLAYED,
        NOT_YET_VALID,
        EXPIRED,
        DOWNGRADE,
    ];
    want.sort();
    assert_eq!(cannot, want);
    assert!(CANNOT_VERIFY.iter().all(|o| OUTCOMES.contains(o)) && CANNOT_VERIFY.len() < OUTCOMES.len());
    let mut all = OUTCOMES.to_vec();
    all.sort();
    all.dedup();
    assert_eq!(all.len(), 11);
}

// --- CheckUpdateTests ----------------------------------------------------------------------------------------------

fn check(manifest: &[u8], signature: &[u8], public_key: &[u8], state: &State) -> Result<Decision, Error> {
    check_update(manifest, signature, public_key, &hosts(), &state.copy())
}

#[test]
fn test_from_the_two_files_to_an_update() {
    let s = signed_example();
    let state = State::new();
    let decision = check(&s.raw, &s.signature, &s.public, &state).unwrap();
    assert_eq!(decision.outcome, UPDATE);
    assert_eq!(decision.full.unwrap().get("size").unwrap().as_int(), Some(104857600));
    let outcome = |change: StateChange| {
        check(&s.raw, &s.signature, &s.public, &state.with(change))
            .unwrap()
            .outcome
    };
    assert_eq!(outcome(Box::new(|s| s.installed = NEW.into())), UP_TO_DATE);
    assert_eq!(outcome(Box::new(|s| s.now = expires() + 2 * DAY)), EXPIRED);
    assert_eq!(outcome(Box::new(|s| s.last_serial = SERIAL + 1)), REPLAYED);
    assert_eq!(
        outcome(Box::new(|s| {
            s.skew = 0;
            s.now = expires() + 1;
        })),
        EXPIRED
    );
}

#[test]
fn test_bad_input_is_an_outcome_and_hands_out_nothing() {
    let s = signed_example();
    let changed_byte = replace(&s.raw, b"4500", b"4600", 1);
    let junk = b"update\n".to_vec();
    let reversed: Vec<u8> = s.signature.iter().rev().copied().collect();
    let cases: Vec<(&str, Vec<u8>, Vec<u8>, &str)> = vec![
        ("a changed manifest", changed_byte, s.signature.clone(), BAD_SIGNATURE),
        ("a changed signature", s.raw.clone(), reversed, BAD_SIGNATURE),
        ("no signature", s.raw.clone(), Vec::new(), BAD_SIGNATURE),
        (
            "a signature of another manifest",
            small(),
            s.signature.clone(),
            BAD_SIGNATURE,
        ),
        (
            "signed bytes that are no manifest",
            junk.clone(),
            raw_sig(&s.private, &signed_message(&junk)),
            MALFORMED,
        ),
        ("no manifest", Vec::new(), s.signature.clone(), MALFORMED),
        (
            "too many bytes",
            vec![b' '; MAX_MANIFEST_BYTES + 1],
            s.signature.clone(),
            MALFORMED,
        ),
    ];
    for (name, manifest, signature, outcome) in cases {
        let decision = check(&manifest, &signature, &s.public, &State::new()).unwrap();
        assert_eq!(decision.outcome, outcome, "{name}");
        assert!(decision.cannot_verify());
        assert_eq!(
            (
                decision.manifest,
                decision.remember_serial,
                decision.full,
                decision.delta
            ),
            (None, None, None, None)
        );
    }
}

#[test]
fn test_a_copy_built_without_its_key_takes_nothing() {
    // Zeros are what a build holds before the real key is put in. With such a key, and with any other point of
    // small order, a signature that anybody can write down would fit some manifests.
    let mut one = [0u8; 32];
    one[0] = 1;
    for n in 0..100 {
        let manifest = serialize(&changed(&[put(&["serial"], (SERIAL + n).into())]), &hosts()).unwrap();
        for key in [[0u8; 32], one] {
            let mut neutral = [0u8; 64];
            neutral[0] = 1;
            for signature in [[0u8; 64].to_vec(), neutral.to_vec(), [&key[..], &[0u8; 32]].concat()] {
                let decision = check(&manifest, &signature, &key, &State::new()).unwrap();
                assert_eq!(decision.outcome, BAD_SIGNATURE, "{n} {} {}", hex(&key), hex(&signature));
            }
        }
    }
}

#[test]
fn test_a_host_the_updater_does_not_allow_is_malformed_even_when_signed() {
    let s = signed_example();
    let decision = check_update(
        &s.raw,
        &s.signature,
        &s.public,
        &Hosts::new(&["example.org"]).unwrap(),
        &State::new().copy(),
    )
    .unwrap();
    assert_eq!(decision.outcome, MALFORMED);
}

#[test]
fn test_what_the_caller_gets_wrong_is_an_error_whatever_the_files_hold() {
    let s = signed_example();
    let cases: Vec<(StateChange, &str)> = vec![
        (Box::new(|s| s.variant = "win-x64".into()), "value"),
        (Box::new(|s| s.kind = "msi".into()), "value"),
        (Box::new(|s| s.channel = String::new()), "value"),
        (Box::new(|s| s.installed = "158".into()), "version"),
        (Box::new(|s| s.updater = String::new()), "version"),
        (Box::new(|s| s.last_serial = -1), "value"),
    ];
    for (change, kind) in cases {
        let state = State::new().with(change);
        for (manifest, signature) in [(&s.raw, &s.signature), (&b"update\n".to_vec(), &Vec::new())] {
            let found = check(manifest, signature, &s.public, &state);
            match (kind, found) {
                ("value", Err(Error::Value(_))) | ("version", Err(Error::Version(_))) => {}
                (_, other) => panic!("{kind}: {other:?}"),
            }
        }
    }
    assert!(matches!(Hosts::new(&["GitHub.com"]), Err(Error::Value(_))));
}

/// A small fixed generator for the test below (Python's used random.Random(20261116)).
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E3779B97F4A7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58476D1CE4E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D049BB133111EB);
        z ^ (z >> 31)
    }

    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
}

#[test]
fn test_whatever_the_two_files_hold_is_an_outcome() {
    let s = signed_example();
    let mut rng = Rng(20261116);
    let mut accepted = 0;
    let alphabet = b" \n\t\"{}[],:0123456789abcdefxyz\\u.-";
    for _ in 0..1500 {
        let mut blob = s.raw.clone();
        for _ in 0..1 + rng.below(4) {
            let at = rng.below(blob.len());
            let action = rng.below(10);
            if action < 4 {
                blob[at] = rng.below(256) as u8;
            } else if action < 7 {
                blob.remove(at);
            } else {
                blob.insert(at, alphabet[rng.below(alphabet.len())]);
            }
        }
        let signature = raw_sig(&s.private, &signed_message(&blob)); // signed as it is
        let decision = check(&blob, &signature, &s.public, &State::new()).unwrap();
        assert!(OUTCOMES.contains(&decision.outcome));
        if decision.outcome != MALFORMED {
            // read as a manifest: then it is in the one written form
            accepted += 1;
            assert_eq!(canonical(&parse(&blob, &hosts()).unwrap()).unwrap(), blob);
        }
        if blob != s.raw {
            // and under the signature of the example it is nothing
            assert_eq!(
                check(&blob, &s.signature, &s.public, &State::new()).unwrap().outcome,
                BAD_SIGNATURE
            );
        }
    }
    assert!(accepted > 10, "{accepted}");
}

// --- BuildTests ----------------------------------------------------------------------------------------------------

fn new_manifest() -> NewManifest<'static> {
    NewManifest {
        channel: "stable".into(),
        version: NEW.into(),
        thoron_version: "0.1.2".into(),
        critical: false.into(),
        min_updater_version: OLD.into(),
        packages: Value::map([(
            "win-x64-avx2",
            Value::map([("installed", Value::map([("full", entry())]))]),
        )]),
        published: published(),
        valid_days: DEFAULT_VALID_DAYS,
        previous: None,
    }
}

fn built<'a>(change: impl FnOnce(&mut NewManifest<'a>)) -> Result<Vec<u8>, Error> {
    let mut new = new_manifest();
    change(&mut new);
    build(&new, &hosts())
}

#[test]
fn test_a_built_manifest_is_valid_and_fills_in_what_follows_from_the_rest() {
    let data = parse(&built(|_| {}).unwrap(), &hosts()).unwrap();
    assert_eq!(data.get("schema").unwrap().as_int(), Some(1));
    assert_eq!(data.get("chromium_version").unwrap().as_str(), Some("158.0.8127.45"));
    assert_eq!(data.get("serial").unwrap().as_int(), Some(SERIAL));
    assert_eq!(data.get("published").unwrap().as_str(), Some("2026-12-01T12:00:00Z"));
    assert_eq!(data.get("expires").unwrap().as_str(), Some("2026-12-31T12:00:00Z"));
    let week = parse(&built(|m| m.valid_days = 7).unwrap(), &hosts()).unwrap();
    assert_eq!(week.get("expires").unwrap().as_str(), Some("2026-12-08T12:00:00Z"));
}

#[test]
fn test_the_same_release_is_renewed_with_later_dates_and_a_higher_serial() {
    // ROADMAP P3.2: signed again before the manifest expires when no new release came
    let old = built(|_| {}).unwrap();
    let later = published() + 25 * 86400;
    let new = parse(&renew(&old, later, &hosts(), DEFAULT_VALID_DAYS).unwrap(), &hosts()).unwrap();
    let before = parse(&old, &hosts()).unwrap();
    assert!(new.get("serial").unwrap().as_int() > before.get("serial").unwrap().as_int());
    assert_eq!(new.get("published").unwrap().as_str(), Some("2026-12-26T12:00:00Z"));
    assert_eq!(new.get("expires").unwrap().as_str(), Some("2027-01-25T12:00:00Z"));
    for same in [
        "channel",
        "version",
        "thoron_version",
        "critical",
        "min_updater_version",
        "packages",
    ] {
        assert_eq!(new.get(same), before.get(same), "{same}");
    }
    assert!(succession_problems(&new, &before).is_empty());
    // the same day twice: still a higher serial
    let once = renew(&old, later, &hosts(), DEFAULT_VALID_DAYS).unwrap();
    let twice = parse(
        &renew(&once, later + 60, &hosts(), DEFAULT_VALID_DAYS).unwrap(),
        &hosts(),
    )
    .unwrap();
    assert_eq!(
        twice.get("serial").unwrap().as_int(),
        Some(new.get("serial").unwrap().as_int().unwrap() + 1)
    );
    // never dated before the one it replaces
    assert!(matches!(
        renew(&old, published() - 86400, &hosts(), DEFAULT_VALID_DAYS),
        Err(Error::Manifest(_))
    ));
}

#[test]
fn test_what_is_not_valid_is_not_built() {
    let none = empty();
    let serial_alone = Value::map([("serial", Value::from(1))]);
    let cases: Vec<(&str, ManifestChange, &str)> = vec![
        (
            "no version",
            Box::new(|m| m.version = "newest".into()),
            "version: must be a build version",
        ),
        (
            "a version as a number",
            Box::new(|m| m.version = 158.into()),
            "version: must be a build version",
        ),
        (
            "the version of nothing installed",
            Box::new(|m| {
                m.version = "0.0.0.0".into();
                m.min_updater_version = "0.0.0.0".into();
            }),
            "version: 0.0.0.0 stands for nothing installed",
        ),
        (
            "no Thoron version",
            Box::new(|m| m.thoron_version = "0.1".into()),
            "thoron_version: must be a Thoron version",
        ),
        (
            "good for too long",
            Box::new(|m| m.valid_days = 91),
            "expires: must be at most 90 days",
        ),
        (
            "good for no time",
            Box::new(|m| m.valid_days = 0),
            "expires: must be later than published",
        ),
        (
            "good for longer than the calendar",
            Box::new(|m| m.valid_days = 10i64.pow(9)),
            "published: ",
        ),
        (
            "no packages",
            Box::new(|m| m.packages = empty()),
            "packages: must be an object",
        ),
        (
            "critical unsaid",
            Box::new(|m| m.critical = Value::Null),
            "critical: must be true or false",
        ),
    ];
    for (name, change, message) in cases {
        let refused = manifest_error(built(|m| change(m)));
        assert!(refused.contains(message), "{name}: {refused}");
    }
    let refused = manifest_error(build(&new_manifest(), &Hosts::new(&["example.org"]).unwrap()));
    assert!(refused.contains("is not on the allow-list"), "{refused}");
    let refused = manifest_error(built(|m| m.previous = Some(&none)));
    assert!(
        refused.contains("the manifest before this one: missing key \"channel\""),
        "{refused}"
    );
    let refused = manifest_error(built(|m| m.previous = Some(&serial_alone)));
    assert!(
        refused.contains("the manifest before this one: missing key \"version\""),
        "{refused}"
    );
    // a clock or a number of days with a fraction, or none at all, cannot be given: both are i64
}

#[test]
fn test_the_serial_is_the_day_and_a_count_above_the_manifest_before() {
    assert_eq!(next_serial(published(), 0), Ok(SERIAL));
    assert_eq!(next_serial(published(), 2026113007), Ok(SERIAL));
    assert_eq!(next_serial(published(), SERIAL), Ok(SERIAL + 1));
    assert_eq!(next_serial(published(), SERIAL + 98), Ok(SERIAL + 99));
    assert_eq!(next_serial(parse_time("2026-12-01T23:59:59Z").unwrap(), 0), Ok(SERIAL));
    assert_eq!(
        next_serial(parse_time("2026-12-02T00:00:00Z").unwrap(), 0),
        Ok(2026120200)
    );
    for previous in [SERIAL + 99, 2026120200] {
        // the day is full; the one before is from a later day
        assert!(
            matches!(next_serial(published(), previous), Err(Error::Manifest(_))),
            "{previous}"
        );
    }
}

#[test]
fn test_a_manifest_follows_the_one_before_it() {
    let first = parse(
        &built(|m| {
            m.version = OLD.into();
            m.thoron_version = "0.1.1".into();
        })
        .unwrap(),
        &hosts(),
    )
    .unwrap();
    // the same release, signed again with a later expiry
    let again = parse(
        &built(|m| {
            m.version = OLD.into();
            m.thoron_version = "0.1.1".into();
            m.previous = Some(&first);
            m.published = published() + DAY;
        })
        .unwrap(),
        &hosts(),
    )
    .unwrap();
    assert_eq!(again.get("serial").unwrap().as_int(), Some(2026120200));
    assert_eq!(again.get("expires").unwrap().as_str(), Some("2027-01-01T12:00:00Z"));
    let release = parse(
        &built(|m| {
            m.previous = Some(&again);
            m.published = published() + DAY;
        })
        .unwrap(),
        &hosts(),
    )
    .unwrap();
    assert_eq!(release.get("serial").unwrap().as_int(), Some(2026120201));
    assert!(succession_problems(&release, &again).is_empty());
    let cases: Vec<(&str, ManifestChange, &str)> = vec![
        (
            "a lower version",
            Box::new(|m| {
                m.version = "158.0.8127.2900".into();
                m.thoron_version = "0.1.3".into();
                m.min_updater_version = "158.0.8127.2900".into();
            }),
            "version: 158.0.8127.2900 is lower than the previous manifest's 158.0.8127.4500",
        ),
        (
            "the same build under another Thoron version",
            Box::new(|m| m.thoron_version = "0.1.3".into()),
            "thoron_version: build 158.0.8127.4500 is Thoron 0.1.2 in the previous manifest, not 0.1.3",
        ),
        (
            "a new build under the same Thoron version",
            Box::new(|m| m.version = "158.0.8127.4501".into()),
            "thoron_version: 0.1.2 is not higher than the previous release 0.1.2",
        ),
        (
            "another channel",
            Box::new(|m| m.channel = "beta".into()),
            "channel: beta cannot follow a manifest of channel stable",
        ),
        (
            "an earlier time",
            Box::new(|m| m.published = published()),
            "serial: the manifest before this one has",
        ),
    ];
    for (name, change, message) in cases {
        let refused = manifest_error(built(|m| {
            m.previous = Some(&release);
            m.published = published() + 2 * DAY;
            change(m);
        }));
        assert!(refused.contains(message), "{name}: {refused}");
    }
    assert_eq!(
        succession_problems(&release, &release),
        ["serial: 2026120201 is not higher than the previous manifest's 2026120201"]
    );
    let mut earlier = release.clone();
    earlier.set("serial", 2026120202.into());
    earlier.set("published", "2026-12-02T00:00:00Z".into());
    assert_eq!(
        succession_problems(&earlier, &release),
        ["published: 2026-12-02T00:00:00Z is before the previous manifest's 2026-12-02T12:00:00Z"]
    );
}

/// A folder of its own for one test, removed after it.
struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Folder {
        static COUNT: AtomicUsize = AtomicUsize::new(0);
        let n = COUNT.fetch_add(1, Ordering::SeqCst);
        let path = std::env::temp_dir().join(format!("thoron-um-{name}-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).unwrap();
        Folder(path)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn test_a_package_on_disk_becomes_its_entry() {
    let content = b"thoron".repeat(300000);
    let folder = Folder::new("entry");
    let path = folder.0.join("thoron.exe");
    std::fs::write(&path, &content).unwrap();
    let found = file_entry(&path, URL).unwrap();
    let want = Value::map([
        ("url", Value::from(URL)),
        ("size", Value::from(1800000)),
        ("sha256", Value::from(sha256::hex(&sha256::digest(&content)))),
    ]);
    assert_eq!(found, want);
    let packages = Value::map([(
        "win-x64-avx2",
        Value::map([("portable", Value::map([("full", found.clone())]))]),
    )]);
    let data = parse(&built(|m| m.packages = packages).unwrap(), &hosts()).unwrap();
    let back = data
        .get("packages")
        .unwrap()
        .get("win-x64-avx2")
        .unwrap()
        .get("portable")
        .unwrap()
        .get("full");
    assert_eq!(back, Some(&found));
}

// --- CommandLineTests ----------------------------------------------------------------------------------------------

struct Tool {
    folder: Folder,
    private: [u8; 32],
    public: Vec<u8>,
    public_text: String,
}

impl Tool {
    fn new() -> Tool {
        let folder = Folder::new("cli");
        std::fs::write(folder.0.join("update.json"), example()).unwrap();
        let (private, public) = key_pair("command line tests");
        let public_text = base64::encode(&public);
        Tool {
            folder,
            private,
            public,
            public_text,
        }
    }

    fn manifest(&self) -> PathBuf {
        self.folder.0.join("update.json")
    }

    fn signature(&self) -> PathBuf {
        self.folder.0.join("update.json.sig")
    }

    fn file(&self, name: &str) -> String {
        self.folder.0.join(name).to_string_lossy().into_owned()
    }

    /// The program on `argv` at the clock `clock`; the key stays in memory.
    fn run(&self, argv: &[&str], clock: i64) -> (i32, String, String) {
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let argv: Vec<String> = argv.iter().map(|a| a.to_string()).collect();
        let code = main_with(
            &argv,
            &mut Env {
                now: clock,
                private_key: Some(self.private),
                out: &mut out,
                err: &mut err,
            },
        );
        (code, String::from_utf8(out).unwrap(), String::from_utf8(err).unwrap())
    }

    fn sign(&self, more: &[&str], clock: i64) -> (i32, String, String) {
        let manifest = self.manifest().to_string_lossy().into_owned();
        let mut argv = vec![
            "sign",
            &manifest,
            "--key",
            "release.key",
            "--public-key",
            &self.public_text,
        ];
        argv.extend_from_slice(more);
        self.run(&argv, clock)
    }
}

#[test]
fn test_renew_then_sign_after_the_one_it_replaces() {
    // ROADMAP P3.2: the same release signed again before its manifest expires
    let t = Tool::new();
    let manifest = t.manifest().to_string_lossy().into_owned();
    let renewed = t.file("update-renewed.json");
    let later = now() + 20 * 86400;
    let (code, out, _) = t.run(&["renew", &manifest, "--out", &renewed], later);
    assert_eq!(code, 0, "{out}");
    assert!(out.contains("renewed"));
    let (code, out, _) = t.run(
        &[
            "sign",
            &renewed,
            "--key",
            "release.key",
            "--public-key",
            &t.public_text,
            "--previous",
            &manifest,
        ],
        later,
    );
    assert_eq!(code, 0, "{out}");
    let (code, out, _) = t.run(&["verify", &renewed, "--public-key", &t.public_text], later);
    assert_eq!(code, 0, "{out}");
    assert_eq!(t.run(&["renew", &manifest, "--out", &renewed], now()).0, 1); // never overwritten
}

#[test]
fn test_example_prints_the_example_and_writes_it_byte_for_byte() {
    let t = Tool::new();
    let (code, out, _) = t.run(&["example"], now());
    assert_eq!((code, out.into_bytes()), (0, example()));
    let copy = t.file("example.json");
    assert_eq!(t.run(&["example", "--out", &copy], now()).0, 0);
    assert_eq!(std::fs::read(&copy).unwrap(), example());
}

#[test]
fn test_example_gives_a_byte_stream_the_bytes_as_they_are() {
    // the program writes bytes, never text that a stream could re-encode or give other line ends
    let mut out = Vec::new();
    let mut err = Vec::new();
    let code = main_with(
        &["example".to_string()],
        &mut Env {
            now: now(),
            private_key: None,
            out: &mut out,
            err: &mut err,
        },
    );
    assert_eq!(code, 0);
    assert_eq!(out, example());
}

#[test]
fn test_example_does_not_overwrite_a_file() {
    let t = Tool::new();
    std::fs::write(t.manifest(), b"the real one\n").unwrap();
    let (code, out, _) = t.run(&["example", "--out", &t.manifest().to_string_lossy()], now());
    assert_eq!(code, 1);
    assert!(out.contains("exists; a file is never overwritten"));
    assert_eq!(std::fs::read(t.manifest()).unwrap(), b"the real one\n");
}

#[test]
fn test_validate_says_ok_or_lists_every_problem() {
    let t = Tool::new();
    let manifest = t.manifest().to_string_lossy().into_owned();
    let (code, out, _) = t.run(&["validate", &manifest], now());
    assert_eq!(code, 0);
    assert!(out.contains("OK, Thoron 0.1.2 (build 158.0.8127.4500), channel stable, serial 2026120100"));
    std::fs::write(
        t.manifest(),
        canonical(&changed(&[put(&["schema"], 2.into()), put(&["notes"], "x".into())])).unwrap(),
    )
    .unwrap();
    let (code, out, err) = t.run(&["validate", &manifest], now());
    assert_eq!(code, 1);
    assert!(
        err.contains("manifest: unknown key \"notes\"\nmanifest: schema: must be 1\n"),
        "{err}"
    );
    assert!(out.contains("refused, 2 problem(s)"));
}

#[test]
fn test_validate_takes_the_allowed_hosts() {
    let t = Tool::new();
    let manifest = t.manifest().to_string_lossy().into_owned();
    let (code, _, err) = t.run(&["validate", &manifest, "--host", "example.org"], now());
    assert_eq!(code, 1);
    assert!(err.contains("host github.com is not on the allow-list (example.org)"));
    let both = ["validate", &manifest, "--host", "example.org", "--host", "github.com"];
    assert_eq!(t.run(&both, now()).0, 0);
}

#[test]
fn test_a_file_that_cannot_be_read_is_an_error() {
    let t = Tool::new();
    let (code, _, err) = t.run(&["validate", &t.file("missing.json")], now());
    assert_eq!(code, 2);
    assert!(err.contains("missing.json"), "{err}");
}

#[test]
fn test_sign_then_verify() {
    let t = Tool::new();
    let manifest = t.manifest().to_string_lossy().into_owned();
    let (code, out, _) = t.sign(&["--first"], now());
    assert_eq!(code, 0, "{out}");
    assert!(out.contains("signed, Thoron 0.1.2"));
    assert_eq!(
        std::fs::read(t.signature()).unwrap(),
        signed(&example(), &t.private, &t.public, now()).unwrap()
    );
    assert_eq!(std::fs::read(t.manifest()).unwrap(), example());
    let (code, out, _) = t.run(&["verify", &manifest, "--public-key", &t.public_text], now());
    assert_eq!(code, 0, "{out}");
    assert!(out.contains("the signature holds, Thoron 0.1.2 (build 158.0.8127.4500)"));
    let (code, out, _) = t.sign(&["--first"], now());
    assert_eq!(code, 1);
    assert!(out.contains("a file is never overwritten"));
}

#[test]
fn test_sign_is_told_the_key_copies_hold_and_what_came_before() {
    let t = Tool::new();
    let manifest = t.manifest().to_string_lossy().into_owned();
    let base = ["sign", &manifest, "--key", "release.key"];
    let public = t.public_text.as_str();
    for more in [
        vec!["--public-key", public], // neither --previous nor --first
        vec!["--public-key", public, "--first", "--previous", &manifest], // both
        vec!["--first"],              // no --public-key
    ] {
        let argv: Vec<&str> = base.iter().copied().chain(more.iter().copied()).collect();
        let (code, _, err) = t.run(&argv, now());
        assert_eq!(code, 2, "{more:?}");
        assert!(err.contains("error:"), "{err}");
    }
    let other = base64::encode(&key_pair("another").1);
    let zeros = base64::encode(&[0u8; 32]);
    let short = base64::encode(&t.public[..31]);
    for (name, public_text) in [
        ("the public key of another key", other),
        ("a public key of zeros", zeros),
        ("a short public key", short),
    ] {
        let argv: Vec<&str> = base
            .iter()
            .copied()
            .chain(["--public-key", &public_text, "--first"])
            .collect();
        let (code, _, err) = t.run(&argv, now());
        assert_eq!(code, 2, "{name}");
        assert!(err.starts_with("manifest: "), "{name}: {err}");
    }
    assert!(!t.signature().exists());
}

#[test]
fn test_sign_refuses_a_manifest_a_copy_would_refuse_for_its_dates() {
    let t = Tool::new();
    let (code, _, err) = t.sign(&["--first"], published() - DAY);
    assert_eq!(code, 1);
    assert!(
        err.contains("published: 2026-12-01T12:00:00Z is ahead of the clock (2026-11-30T12:00:00Z)"),
        "{err}"
    );
    let (code, _, err) = t.sign(&["--first"], expires() + 1);
    assert_eq!(code, 1);
    assert!(err.contains("expires: 2026-12-31T12:00:00Z has passed"));
    assert!(!t.signature().exists());
}

#[test]
fn test_verify_refuses_a_change_another_key_and_an_old_manifest() {
    let t = Tool::new();
    t.sign(&["--first"], now());
    let manifest = t.manifest().to_string_lossy().into_owned();
    let verify = |more: &[&str], clock: i64| {
        let mut argv = vec!["verify", manifest.as_str(), "--public-key"];
        argv.extend_from_slice(more);
        t.run(&argv, clock)
    };
    let key = t.public_text.as_str();
    let (code, out, _) = verify(&[key, "--now", "2027-02-01T00:00:00Z"], now());
    assert_eq!(code, 1);
    assert!(out.contains("REFUSED (expired)"));
    let (code, out, _) = verify(&[key], expires() + 2 * DAY); // the clock itself
    assert_eq!(code, 1);
    assert!(out.contains("REFUSED (expired)"));
    let (_, out, _) = verify(&[key, "--now", "2026-11-01T00:00:00Z"], now());
    assert!(out.contains("REFUSED (not_yet_valid)"));
    let (_, out, _) = verify(&[key, "--last-serial", "2026120101"], now());
    assert!(out.contains("REFUSED (replayed)"));
    let (_, out, _) = verify(&[key, "--channel", "beta"], now());
    assert!(out.contains("REFUSED (wrong_channel)"));
    let stranger = base64::encode(&key_pair("stranger").1);
    let (code, out, _) = verify(&[&stranger], now());
    assert_eq!(code, 1);
    assert!(out.contains("REFUSED (bad_signature)"));
    std::fs::write(t.manifest(), replace(&example(), b"4500", b"4600", 1)).unwrap();
    let (code, out, _) = verify(&[key], now());
    assert_eq!(code, 1);
    assert!(out.contains("REFUSED (bad_signature)"));
}

#[test]
fn test_verify_takes_no_key_that_is_none_and_no_argument_it_would_ignore() {
    let t = Tool::new();
    t.sign(&["--first"], now());
    let manifest = t.manifest().to_string_lossy().into_owned();
    let mut one = [0u8; 32];
    one[0] = 1;
    let zeros = base64::encode(&[0u8; 32]);
    let small_order = base64::encode(&one);
    let short = base64::encode(&t.public[..31]);
    let key = t.public_text.as_str();
    for (name, more) in [
        ("no base64", vec!["not base64"]),
        ("a key of zeros", vec![zeros.as_str()]),
        ("a key of small order", vec![small_order.as_str()]),
        ("a short key", vec![short.as_str()]),
        ("a variant without a copy", vec![key, "--variant", "win-x64-avx2"]),
        ("an updater without a copy", vec![key, "--updater", OLD]),
        ("a copy without its variant", vec![key, "--installed", OLD]),
        ("a serial below zero", vec![key, "--last-serial", "-5"]),
        ("an empty clock", vec![key, "--now", ""]),
    ] {
        let mut argv = vec!["verify", manifest.as_str(), "--public-key"];
        argv.extend(more);
        let (code, out, err) = t.run(&argv, now());
        assert_eq!(code, 2, "{name}: {out}{err}");
        assert!(err.starts_with("manifest: "), "{name}: {err}");
        assert!(!out.contains("the signature holds"));
    }
}

#[test]
fn test_verify_shows_what_an_installed_copy_would_do() {
    let t = Tool::new();
    t.sign(&["--first"], now());
    let manifest = t.manifest().to_string_lossy().into_owned();
    let key = t.public_text.as_str();
    let copy = [
        "verify",
        manifest.as_str(),
        "--public-key",
        key,
        "--variant",
        "win-x64-avx2",
        "--kind",
        "installed",
        "--installed",
    ];
    fn joined<'a>(first: &[&'a str], more: &[&'a str]) -> Vec<&'a str> {
        first.iter().chain(more).copied().collect()
    }
    let with = |more: &[&'static str]| joined(&copy, more);
    let (code, out, _) = t.run(&with(&[OLD]), now());
    assert_eq!(code, 0, "{out}");
    assert!(out.contains("manifest: update: 158.0.8127.4500 (Thoron 0.1.2) replaces 158.0.8127.3000"));
    assert!(out.contains(
        "full package https://github.com/KuchiSofts/thoron/releases/download/v0.1.2/\
         thoron-158.0.8127.4500-win-x64-avx2-installer.exe (104857600 bytes)"
    ));
    assert!(out.contains("-win-x64-avx2-installed.delta (9437184 bytes)"));
    let (code, out, _) = t.run(&with(&[NEW]), now());
    assert_eq!(code, 0);
    assert!(out.contains("manifest: up_to_date:"));
    let no_package = [
        "verify",
        manifest.as_str(),
        "--public-key",
        key,
        "--variant",
        "win-x64-sse4",
        "--kind",
        "portable",
        "--installed",
        OLD,
    ];
    for (name, argv, outcome) in [
        ("a newer copy", with(&["158.0.8127.4600"]), "downgrade"),
        (
            "an old updater",
            with(&[OLD, "--updater", "158.0.8127.2000"]),
            "updater_too_old",
        ),
        ("no package", no_package.to_vec(), "no_package"),
    ] {
        let (code, out, _) = t.run(&argv, now());
        assert_eq!(code, 1, "{name}");
        assert!(out.contains(&format!("manifest: {outcome}:")), "{name}: {out}");
        // P4.6: an old updater is shown the full package, for the updater in it; never a delta
        if outcome == "updater_too_old" {
            assert!(out.contains("full package https"));
            assert!(!out.split_once("updater_too_old:").unwrap().1.contains("delta"));
        } else {
            assert!(!out.contains("package https"));
        }
    }
}

#[test]
fn test_sign_refuses_what_is_not_valid_or_goes_back() {
    let t = Tool::new();
    let previous = t.file("previous.json");
    std::fs::write(&previous, example()).unwrap();
    let (code, _, err) = t.sign(&["--previous", &previous], now());
    assert_eq!(code, 1);
    assert!(
        err.contains("serial: 2026120100 is not higher than the previous manifest's 2026120100"),
        "{err}"
    );
    assert!(!t.signature().exists());
    let one_line = pyjson::dumps_finite(
        &sample(),
        pyjson::Style {
            indent: None,
            sort_keys: false,
            ..pyjson::Style::default()
        },
    )
    .unwrap();
    std::fs::write(t.manifest(), one_line).unwrap();
    let (code, _, err) = t.sign(&["--first"], now());
    assert_eq!(code, 1);
    assert!(err.contains("not in canonical form"));
    assert!(!t.signature().exists());
}

#[test]
fn test_sign_accepts_the_next_manifest() {
    let t = Tool::new();
    let previous = t.file("previous.json");
    let older = NewManifest {
        version: OLD.into(),
        thoron_version: "0.1.1".into(),
        published: published() - DAY,
        ..new_manifest()
    };
    std::fs::write(&previous, build(&older, &hosts()).unwrap()).unwrap();
    let out_file = t.file("detached.sig");
    let (code, out, _) = t.sign(&["--previous", &previous, "--out", &out_file], now());
    assert_eq!(code, 0, "{out}");
    assert!(!t.signature().exists());
    let manifest = t.manifest().to_string_lossy().into_owned();
    let argv = [
        "verify",
        &manifest,
        "--public-key",
        &t.public_text,
        "--signature",
        &out_file,
    ];
    assert_eq!(t.run(&argv, now()).0, 0);
}

#[test]
fn test_the_key_file_holds_32_bytes_in_base64() {
    // a made-up key for the test, in the test's own folder
    let t = Tool::new();
    let path = t.folder.0.join("release.key");
    std::fs::write(&path, format!("{}\n", base64::encode(&t.private))).unwrap();
    assert_eq!(read_private_key(&path).unwrap(), t.private);
    for wrong in [
        b"not base64!".to_vec(),
        base64::encode(&t.private[..31]).into_bytes(),
        Vec::new(),
    ] {
        std::fs::write(&path, &wrong).unwrap();
        match read_private_key(&path) {
            Err(Error::Value(text)) => assert!(!text.contains(&base64::encode(&t.private[..31]))),
            other => panic!("{other:?}"),
        }
    }
}

#[test]
fn test_without_the_package_that_signs_the_tool_says_so() {
    // The Python tool needed the cryptography package and said so when it was missing; Ed25519 is built into
    // this program (thoron_common::ed25519), so signing and verifying need nothing from outside.
    let t = Tool::new();
    t.sign(&["--first"], now());
    let manifest = t.manifest().to_string_lossy().into_owned();
    let (code, _, err) = t.run(&["verify", &manifest, "--public-key", &t.public_text], now());
    assert_eq!(code, 0, "{err}");
}

// --- SpecTests: docs/update/MANIFEST.md and this program say the same ----------------------------------------------

fn spec() -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/update/MANIFEST.md");
    std::fs::read_to_string(path).unwrap().replace("\r\n", "\n")
}

/// The cells of the table rows of the spec whose first cell passes `first`.
fn rows(text: &str, first: impl Fn(&str) -> bool) -> Vec<Vec<String>> {
    let mut found = Vec::new();
    for line in text.lines() {
        let inner = line.trim().trim_matches('|');
        let cells: Vec<String> = inner.split('|').map(|c| c.trim().to_string()).collect();
        if line.starts_with('|') && first(&cells[0]) {
            found.push(cells);
        }
    }
    found
}

/// The first `name` in backticks of lower-case letters and `_` in `text` (re.search(r"`([a-z_]+)`")).
fn backticked(text: &str) -> Option<String> {
    let b = text.as_bytes();
    for i in 0..b.len() {
        if b[i] != b'`' {
            continue;
        }
        let run = b[i + 1..]
            .iter()
            .take_while(|c| c.is_ascii_lowercase() || **c == b'_')
            .count();
        if run > 0 && b.get(i + 1 + run) == Some(&b'`') {
            return Some(text[i + 1..i + 1 + run].to_string());
        }
    }
    None
}

fn is_backticked(cell: &str, inner: impl Fn(&str) -> bool) -> bool {
    cell.len() >= 2 && cell.starts_with('`') && cell.ends_with('`') && inner(&cell[1..cell.len() - 1])
}

#[test]
fn test_the_spec_shows_the_example_byte_for_byte() {
    let text = spec();
    let raw = String::from_utf8(example()).unwrap();
    assert!(text.contains(&format!("```json\n{raw}```\n")));
    assert!(text.contains(&format!("{} bytes", raw.len())));
    assert!(text.contains(&sha256::hex(&sha256::digest(raw.as_bytes()))));
}

#[test]
fn test_the_vector_of_the_spec_verifies() {
    let text = spec();
    let (public, signature) = (unhex(VECTOR_PUBLIC_KEY), unhex(VECTOR_SIGNATURE));
    assert_eq!(verify(&example(), &signature, &public, &hosts()).unwrap(), sample());
    assert!(text.contains(VECTOR_PUBLIC_KEY));
    assert!(text.contains(&format!("{}\n{}", &VECTOR_SIGNATURE[..64], &VECTOR_SIGNATURE[64..])));
}

#[test]
fn test_the_steps_of_the_spec_are_the_order_of_the_checks() {
    let text = spec();
    let steps = rows(&text, |cell| {
        !cell.is_empty() && cell.bytes().all(|c| c.is_ascii_digit())
    });
    let numbers: Vec<usize> = steps.iter().map(|cells| cells[0].parse().unwrap()).collect();
    assert_eq!(numbers, (1..15).collect::<Vec<_>>());
    let outcomes: Vec<String> = steps
        .iter()
        .map(|cells| backticked(cells.last().unwrap()).unwrap())
        .collect();
    let mut want: Vec<&str> = vec![MALFORMED, BAD_SIGNATURE, MALFORMED, MALFORMED, MALFORMED, MALFORMED]; // the bytes
    want.extend(ORDER);
    assert_eq!(outcomes, want);
    assert!(steps[10]
        .last()
        .unwrap()
        .contains(&format!("`{DOWNGRADE}`; `{UP_TO_DATE}`")));
}

#[test]
fn test_the_outcomes_of_the_spec_are_the_tools() {
    let text = spec();
    let table: Vec<(String, Vec<String>)> = rows(&text, |cell| {
        is_backticked(cell, |inner| {
            !inner.is_empty() && inner.bytes().all(|c| c.is_ascii_lowercase() || c == b'_')
        })
    })
    .into_iter()
    .filter(|cells| cells.len() == 4 && OUTCOMES.contains(&cells[0].trim_matches('`')))
    .map(|cells| (cells[0].trim_matches('`').to_string(), cells))
    .collect();
    let mut names: Vec<&str> = table.iter().map(|(name, _)| name.as_str()).collect();
    names.sort();
    let mut all = OUTCOMES.to_vec();
    all.sort();
    assert_eq!(names, all);
    for (outcome, cells) in &table {
        let change: Option<StateChange> = match outcome.as_str() {
            UPDATE => Some(Box::new(|_| {})),
            UP_TO_DATE => Some(Box::new(|s| s.installed = NEW.into())),
            WRONG_CHANNEL => Some(Box::new(|s| s.channel = "beta".into())),
            REPLAYED => Some(Box::new(|s| s.last_serial = SERIAL + 1)),
            NOT_YET_VALID => Some(Box::new(|s| s.now = 0)),
            EXPIRED => Some(Box::new(|s| s.now = expires() + 2 * DAY)),
            DOWNGRADE => Some(Box::new(|s| s.installed = "159.0.0.0".into())),
            UPDATER_TOO_OLD => Some(Box::new(|s| s.updater = "1.0.0.0".into())),
            NO_PACKAGE => Some(Box::new(|s| s.variant = "linux-x64-avx2".into())),
            _ => None, // bad_signature and malformed: nothing was read
        };
        let mut stored = false;
        if let Some(change) = change {
            let decision = decide(&sample(), &State::new().with(change).copy()).unwrap();
            assert_eq!(decision.outcome, outcome);
            stored = decision.remember_serial.is_some();
        }
        assert_eq!(cells[3], if stored { "Yes" } else { "No" }, "{outcome}");
        assert_eq!(
            cells[2].starts_with("Cannot verify"),
            CANNOT_VERIFY.contains(&outcome.as_str()),
            "{outcome}"
        );
    }
    let up_to_date = &table.iter().find(|(name, _)| name == UP_TO_DATE).unwrap().1;
    assert!(up_to_date[2].starts_with("Up to date"));
}

#[test]
fn test_the_copies_of_the_spec_get_the_outcomes_it_says() {
    let text = spec();
    let version = |inner: &str| {
        let parts: Vec<&str> = inner.split('.').collect();
        parts.len() == 4
            && parts
                .iter()
                .all(|p| !p.is_empty() && p.bytes().all(|c| c.is_ascii_digit()))
    };
    let copies: Vec<Vec<String>> = rows(&text, |cell| is_backticked(cell, version))
        .into_iter()
        .filter(|cells| cells.len() == 7)
        .map(|cells| {
            let mut out: Vec<String> = cells[..6].iter().map(|c| c.trim_matches('`').to_string()).collect();
            out.push(cells[6].clone());
            out
        })
        .collect();
    assert!(copies.len() >= 12);
    let mut seen = Vec::new();
    for cells in &copies {
        let (installed, updater, variant, kind, clock, serial, says) = (
            &cells[0], &cells[1], &cells[2], &cells[3], &cells[4], &cells[5], &cells[6],
        );
        let copy = CopyState {
            channel: "stable",
            installed,
            updater,
            variant,
            kind,
            now: parse_time(clock).unwrap(),
            last_serial: serial.parse().unwrap(),
            skew: CLOCK_SKEW_SECONDS,
        };
        let decision = decide(&sample(), &copy).unwrap();
        let said = says.strip_prefix('`').and_then(|rest| rest.split_once('`')).unwrap().0;
        assert_eq!(decision.outcome, said, "{says}");
        if decision.outcome == UPDATE {
            assert_eq!(decision.delta.is_some(), says.contains("delta from"), "{says}");
            assert_eq!(decision.delta.is_none(), says.contains("full package only"), "{says}");
        }
        if !seen.contains(&decision.outcome) {
            seen.push(decision.outcome);
        }
    }
    seen.sort();
    let mut want: Vec<&str> = ORDER.iter().copied().filter(|o| *o != WRONG_CHANNEL).collect();
    want.push(UP_TO_DATE);
    want.sort();
    assert_eq!(seen, want);
}

#[test]
fn test_the_spec_lists_the_keys_that_are_none() {
    let text = spec();
    for key in WEAK_KEYS {
        assert!(text.contains(key), "{key}");
    }
}

#[test]
fn test_the_spec_names_every_key_outcome_variant_and_limit() {
    let text = spec();
    let names = TOP_KEYS
        .iter()
        .chain(&OUTCOMES)
        .chain(&VARIANTS)
        .chain(&KINDS)
        .chain(&FILE_KEYS)
        .chain(&["full", "deltas"]);
    for name in names {
        assert!(text.contains(&format!("`{name}`")), "{name}");
    }
    assert!(text.contains(&format!(
        "the {} bytes `thoron-update-manifest-v1` and LF",
        SIGNATURE_PREFIX.len()
    )));
    let spaced: Vec<String> = SIGNATURE_PREFIX.iter().map(|b| format!("{b:02x}")).collect();
    assert!(text.contains(&format!("hex `{}`", spaced.join(" "))));
    for limit in [
        "thoron-update-manifest-v1".to_string(),
        MAX_MANIFEST_BYTES.to_string(),
        (MAX_MANIFEST_BYTES + 1).to_string(),
        MAX_INT.to_string(),
        MAX_URL_CHARS.to_string(),
        format!("{} days", MAX_VALID_SECONDS / DAY),
        format!("1 to {MAX_DELTAS}"),
        format!("{} hours", CLOCK_SKEW_SECONDS / 3600),
        format!("{DEFAULT_VALID_DAYS} days"),
        format!("{} minutes", SIGNING_SLACK_SECONDS / 60),
        MANIFEST_NAME.to_string(),
        SIGNATURE_NAME.to_string(),
    ] {
        assert!(text.contains(&limit), "{limit}");
    }
}

// --- the bytes the Python tool makes ------------------------------------------------------------------------------

#[test]
fn the_bytes_and_signatures_are_the_python_tool_s() {
    // made by the Python tool (Python's cryptography) with the same made-up keys and clocks
    let raw = example();
    assert_eq!(raw.len(), 1644);
    assert_eq!(
        sha256::hex(&sha256::digest(&raw)),
        "78694825ce6c7e4f5c7549946bd23b546530599b9419461a7a42658d41cfc8de"
    );
    let (old_private, old_public) = key_pair("old");
    let (_, new_public) = key_pair("new");
    let at = parse_time("2026-12-01T13:00:00Z").unwrap();
    assert_eq!(
        hex(&sign(&raw, &old_private, &old_public, &hosts(), at).unwrap()),
        "c932f939572f2b79d0d4c6bf2a3e9833bf47ade8847173039b76b658348255307d88a814cb1d8d5eab2240a55c7d53e4\
         0bb42d6577120d8767a3f8b0d97df70c"
    );
    assert_eq!(
        hex(&sign_key_statement(&old_private, &new_public).unwrap()),
        "1675139e2a93632c0af10394a4a49fcc5c8e5ce91ffa2c5045fcc46ee68a4e3d30eaa3e154c784dfe215bc5edc384f7a\
         e45e766ca0455c8a54a7845777086dfb5aac9ee369edafc73d0e240615b7f96bb0707ae186753ef68e9532f8f0ded20a"
    );
    let renewed = renew(
        &raw,
        parse_time("2026-12-21T13:00:00Z").unwrap(),
        &hosts(),
        DEFAULT_VALID_DAYS,
    )
    .unwrap();
    assert_eq!(renewed.len(), 1644);
    assert_eq!(
        sha256::hex(&sha256::digest(&renewed)),
        "acb38bd39a344816acfbee6145fa0db344e4a8366eb525296da79722f2802e19"
    );
}

// --- signing-key rotation (ROADMAP P4.7), the drill end to end -----------------------------------------------------

fn rotation_now() -> i64 {
    parse_time("2026-12-01T13:00:00Z").unwrap()
}

/// The example manifest of the spec, signed with `private`.
fn release(pair: &([u8; 32], Vec<u8>)) -> (Vec<u8>, Vec<u8>) {
    let raw = example();
    let signature = sign(&raw, &pair.0, &pair.1, &hosts(), rotation_now()).unwrap();
    (raw, signature)
}

fn rotation_copy() -> State {
    State::new().with(|s| s.now = rotation_now())
}

fn pairs() -> [([u8; 32], Vec<u8>); 4] {
    [
        key_pair("old"),
        key_pair("new"),
        key_pair("newer"),
        key_pair("stranger"),
    ]
}

#[test]
fn test_a_statement_is_the_new_key_and_the_old_key_s_signature() {
    let [old, new, _, _] = pairs();
    let statement = sign_key_statement(&old.0, &new.1).unwrap();
    assert_eq!(statement.len(), KEY_STATEMENT_BYTES);
    assert_eq!(statement[..32], new.1[..]);
    assert_eq!(
        key_from_statement(&statement, std::slice::from_ref(&old.1)),
        Some(new.1.clone())
    );
}

#[test]
fn test_a_statement_another_key_signed_is_ignored() {
    let [old, new, _, stranger] = pairs();
    let statement = sign_key_statement(&stranger.0, &new.1).unwrap();
    assert_eq!(key_from_statement(&statement, &[old.1]), None);
}

#[test]
fn test_a_changed_statement_is_ignored() {
    let [old, new, _, _] = pairs();
    let statement = sign_key_statement(&old.0, &new.1).unwrap();
    for at in [0, 31, 32, 95] {
        let mut changed = statement.clone();
        changed[at] ^= 1;
        assert_eq!(key_from_statement(&changed, std::slice::from_ref(&old.1)), None, "{at}");
    }
    assert_eq!(key_from_statement(&statement[..95], std::slice::from_ref(&old.1)), None);
}

#[test]
fn test_no_key_is_introduced_as_a_key() {
    let [old, _, _, _] = pairs();
    assert!(matches!(
        sign_key_statement(&old.0, &[0u8; 32]),
        Err(Error::Manifest(_))
    ));
    let forged = [0u8; 96];
    assert_eq!(key_from_statement(&forged, &[old.1]), None);
}

#[test]
fn test_a_statement_is_no_manifest_signature() {
    // the purposes differ: a statement's signature does not hold for a manifest of the same bytes
    let [old, new, _, _] = pairs();
    let statement = sign_key_statement(&old.0, &new.1).unwrap();
    assert!(!signature_holds(&new.1, &statement[32..], &old.1));
}

#[test]
fn test_the_drill() {
    // The rotation drill: a copy built with the old key takes a release signed with the new one only through the
    // old key's statement, follows a chain, and ignores what it does not trust.
    let [old, new, newer, stranger] = pairs();
    let state = rotation_copy();
    let check_with = |raw: &[u8], signature: &[u8], keys: &[Vec<u8>]| {
        check_update_with_keys(raw, signature, keys, &hosts(), &state.copy())
            .unwrap()
            .outcome
    };
    let (manifest, signature) = release(&new);
    // 1. without the statement the copy cannot verify the release signed with the new key
    assert_eq!(
        check_with(&manifest, &signature, std::slice::from_ref(&old.1)),
        BAD_SIGNATURE
    );
    // 2. with the old key's statement it trusts the new key, and the release is an update
    let keys = trusted_keys(&old.1, &[sign_key_statement(&old.0, &new.1).unwrap()]);
    assert_eq!(keys, [old.1.clone(), new.1.clone()]);
    assert_eq!(check_with(&manifest, &signature, &keys), UPDATE);
    // 3. a release still signed with the old key verifies as before
    let (old_manifest, old_signature) = release(&old);
    assert_eq!(check_with(&old_manifest, &old_signature, &keys), UPDATE);
    // 4. a chain: old -> new -> newer, given in any order
    let chain = [
        sign_key_statement(&new.0, &newer.1).unwrap(),
        sign_key_statement(&old.0, &new.1).unwrap(),
    ];
    assert_eq!(
        trusted_keys(&old.1, &chain),
        [old.1.clone(), new.1.clone(), newer.1.clone()]
    );
    let (newest, newest_signature) = release(&newer);
    assert_eq!(
        check_with(&newest, &newest_signature, &trusted_keys(&old.1, &chain)),
        UPDATE
    );
    // 5. a stranger's statement for its own key changes nothing
    let sneaky = trusted_keys(&old.1, &[sign_key_statement(&stranger.0, &stranger.1).unwrap()]);
    assert_eq!(sneaky, std::slice::from_ref(&old.1));
    let (forged, forged_signature) = release(&stranger);
    assert_eq!(check_with(&forged, &forged_signature, &sneaky), BAD_SIGNATURE);
}

#[test]
fn test_the_commands() {
    let [old, new, _, stranger] = pairs();
    let folder = Folder::new("rotation");
    let old_file = folder.0.join("old.key");
    std::fs::write(&old_file, format!("{}\n", base64::encode(&old.0))).unwrap();
    let out = folder.0.join("update.key");
    let run = |argv: &[&str]| {
        let (mut stdout, mut stderr) = (Vec::new(), Vec::new());
        let argv: Vec<String> = argv.iter().map(|a| a.to_string()).collect();
        main_with(
            &argv,
            &mut Env {
                now: rotation_now(),
                private_key: None,
                out: &mut stdout,
                err: &mut stderr,
            },
        )
    };
    let (old_path, out_path) = (
        old_file.to_string_lossy().into_owned(),
        out.to_string_lossy().into_owned(),
    );
    let new_text = base64::encode(&new.1);
    assert_eq!(
        run(&[
            "key-statement",
            "--old-key",
            &old_path,
            "--new-public-key",
            &new_text,
            "--out",
            &out_path
        ]),
        0
    );
    assert_eq!(std::fs::read(&out).unwrap().len(), 96);
    assert_eq!(
        run(&[
            "check-key-statement",
            &out_path,
            "--public-key",
            &base64::encode(&old.1)
        ]),
        0
    );
    assert_eq!(
        run(&[
            "check-key-statement",
            &out_path,
            "--public-key",
            &base64::encode(&stranger.1)
        ]),
        1
    );
}

/// The help of a command of the program, as argparse formats it for a terminal `columns` wide.
fn command_help(name: &str, columns: i64) -> String {
    let parser = crate::cli::parser();
    let commands = parser.commands.expect("the commands");
    let command = commands.list.into_iter().find(|c| c.name == name).expect("the command");
    command.parser.format_help_for(columns)
}

#[test]
fn test_the_help_is_argparse_s_as_the_python_tool_printed_it() {
    // the Python tool at 100 columns: argparse's usage first, then the docstring, then the commands
    let help = crate::cli::parser().format_help_for(100);
    assert!(help.starts_with(
        "usage: thoron-update-manifest [-h]\n                              \
         {example,validate,sign,renew,key-statement,check-key-statement,verify}\n                              \
         ...\n\nThe update manifest, schema 1: build, check, sign and verify (ROADMAP P3.1, P3.2).\n\n"
    ));
    assert!(help.ends_with(
        "    thoron-update-manifest verify update.json --public-key <base64>\n\npositional arguments:\n  \
         {example,validate,sign,renew,key-statement,check-key-statement,verify}\n    \
         example             print a valid manifest with made-up packages\n    \
         validate            list every problem of a manifest\n    \
         sign                write the detached signature of a valid manifest\n    \
         renew               the same release in a new manifest with later dates, ready to sign\n    \
         key-statement       write a key statement: the old key signs the new public key (P4.7)\n    \
         check-key-statement\n                        \
         say which key a statement introduces under a trusted key\n    \
         verify              check the signature, the manifest and its dates\n\noptions:\n  \
         -h, --help            show this help message and exit\n"
    ));
    assert_eq!(
        command_help("sign", 100),
        "usage: thoron-update-manifest sign [-h] --key KEY --public-key PUBLIC_KEY\n                                   \
         (--previous PREVIOUS | --first) [--out OUT] [--host HOST]\n                                   \
         manifest\n\npositional arguments:\n  manifest\n\noptions:\n  \
         -h, --help            show this help message and exit\n  \
         --key KEY             the private key file (base64 of 32 bytes)\n  \
         --public-key PUBLIC_KEY\n                        \
         the public key copies of Thoron hold, base64 of 32 bytes: the private key\n                        \
         must be its other half\n  \
         --previous PREVIOUS   the manifest this one replaces: it must not go back\n  \
         --first               the channel has no manifest yet\n  \
         --out OUT             the signature file (default: <manifest>.sig)\n  \
         --host HOST           a host packages may come from (default: github.com)\n"
    );
    // -h and --help of the program and of each command: the help on stdout, exit status 0, the usage first
    for argv in [
        vec!["-h"],
        vec!["--help"],
        vec!["sign", "-h"],
        vec!["verify", "--help"],
        vec!["renew", "-h"],
    ] {
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let argv: Vec<String> = argv.iter().map(|a| a.to_string()).collect();
        let code = main_with(
            &argv,
            &mut Env {
                now: 0,
                private_key: None,
                out: &mut out,
                err: &mut err,
            },
        );
        let out = String::from_utf8(out).unwrap();
        assert_eq!(code, 0, "{argv:?}");
        assert!(out.starts_with("usage: thoron-update-manifest"), "{argv:?}: {out}");
        assert!(err.is_empty());
    }
}

#[test]
fn test_renew_with_more_days_than_an_i64_holds_names_the_second_as_python_does() {
    // Python's int has no limit: `published + valid_days * 86400` is named whole in the refusal
    use crate::cli::wide_seconds;
    assert_eq!(
        wide_seconds("99999999999999999999", 1796000000),
        "8640000000000001795913600"
    );
    assert_eq!(
        wide_seconds("-99999999999999999999", 1796000000),
        "-8639999999999998203913600"
    );
    assert_eq!(
        wide_seconds(" 9_223_372_036_854_775_808 ", 1796000000),
        "796899343984254425811200"
    );
    assert_eq!(wide_seconds("-9223372036854775809", -5), "-796899343984252629897605");
}
