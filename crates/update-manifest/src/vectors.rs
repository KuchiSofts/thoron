// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The test vectors of the C++ updater (ROADMAP P3.3): manifest_test_vectors.h, which manifest_unittest.cc reads.
//! Every vector is made by this crate: the manifest bytes, the signature, and what check_update() makes of them.
//! The cases are those of the crate's own tests (cases.rs), so the C++ updater is held to the same answers. The
//! header was byte for byte the one the Python generator made from the Python tool; since ROADMAP R.7 its comment
//! names this tool instead of that script, which is gone.
//!
//! The header is no file of the repository: it is a new file in an overlay patch, so `--check` reads it from there.
//!
//! TEST KEY ONLY. The key these vectors are signed with is no secret and no release key: its private half is the
//! SHA-256 of TEST_KEY_PHRASE below, so anyone can make the same vectors again. No build of Thoron trusts it.

use crate::cases::{self as c, changed, drop, put, replace, with};
use crate::{
    canonical, check_update, example, format_time, parse_time, problems, public_key_of, serialize, sign,
    signed_message, weak_keys, CopyState, Decision, Hosts, BAD_SIGNATURE, CLOCK_SKEW_SECONDS, DOWNGRADE, EXPIRED,
    MALFORMED, MAX_MANIFEST_BYTES, NOT_YET_VALID, NO_PACKAGE, REPLAYED, TOP_KEYS, UPDATE, UPDATER_TOO_OLD, UP_TO_DATE,
    VARIANTS, WRONG_CHANNEL,
};
use std::collections::HashSet;
use thoron_common::pyjson::{self, loads, Map, Style, Value};
use thoron_common::pyrandom::Random;
use thoron_common::{base64, ed25519, sha256};

/// The header's name, and its path in the Chromium tree.
pub const HEADER_NAME: &str = "manifest_test_vectors.h";
pub const HEADER_PATH: &str = "components/thoron_update/manifest_test_vectors.h";
/// The overlay patch that adds the header, from the top of the repository.
pub const PATCH: &str = "source/overlay/other/ks-native-adblock-hook.patch";
/// The spec, whose copies and vector some vectors are.
pub const SPEC: &str = "docs/update/MANIFEST.md";

pub(crate) const TEST_KEY_PHRASE: &[u8] = b"thoron-update test vectors: a key for tests only, never a release key";
pub(crate) const OTHER_KEY_PHRASE: &[u8] = b"thoron-update test vectors: another key for tests only";
/// A vector that shares less with the example is written out whole.
const MIN_SHARED: usize = 16;
/// What a vector says when the copy itself is wrong: the reference raised an error.
const INVALID_COPY: &str = "invalid_copy";

type Made<T> = Result<T, String>;

/// What a copy says about itself, owned.
#[derive(Clone, PartialEq)]
struct Facts {
    channel: String,
    installed: String,
    updater: String,
    variant: String,
    kind: String,
    now: i64,
    last_serial: i64,
}

/// One vector to make: what it changes from the example, its copy and the outcome it expects. `repeat` is (bytes,
/// count) for a manifest of one stretch of bytes many times over.
#[derive(Clone, Default)]
struct Ask {
    manifest: Option<Vec<u8>>,
    signature: Option<Vec<u8>>,
    key: Option<Vec<u8>>,
    hosts: Option<Vec<String>>,
    expect: Option<String>,
    repeat: Option<(Vec<u8>, usize)>,
    channel: Option<String>,
    installed: Option<String>,
    updater: Option<String>,
    variant: Option<String>,
    kind: Option<String>,
    now: Option<i64>,
    last_serial: Option<i64>,
}

fn ask() -> Ask {
    Ask::default()
}

impl Ask {
    fn manifest(mut self, manifest: impl Into<Vec<u8>>) -> Ask {
        self.manifest = Some(manifest.into());
        self
    }
    fn signature(mut self, signature: impl Into<Vec<u8>>) -> Ask {
        self.signature = Some(signature.into());
        self
    }
    fn key(mut self, key: impl Into<Vec<u8>>) -> Ask {
        self.key = Some(key.into());
        self
    }
    fn hosts(mut self, hosts: &[&str]) -> Ask {
        self.hosts = Some(hosts.iter().map(|h| h.to_string()).collect());
        self
    }
    fn expect(mut self, outcome: &str) -> Ask {
        self.expect = Some(outcome.to_string());
        self
    }
    fn repeat(mut self, part: &[u8], count: usize) -> Ask {
        self.repeat = Some((part.to_vec(), count));
        self
    }
    fn channel(mut self, channel: &str) -> Ask {
        self.channel = Some(channel.to_string());
        self
    }
    fn installed(mut self, installed: &str) -> Ask {
        self.installed = Some(installed.to_string());
        self
    }
    fn updater(mut self, updater: &str) -> Ask {
        self.updater = Some(updater.to_string());
        self
    }
    fn variant(mut self, variant: &str) -> Ask {
        self.variant = Some(variant.to_string());
        self
    }
    fn kind(mut self, kind: &str) -> Ask {
        self.kind = Some(kind.to_string());
        self
    }
    fn now(mut self, now: i64) -> Ask {
        self.now = Some(now);
        self
    }
    fn last_serial(mut self, last_serial: i64) -> Ask {
        self.last_serial = Some(last_serial);
        self
    }
}

fn hex(data: &[u8]) -> String {
    data.iter().map(|b| format!("{b:02x}")).collect()
}

fn unhex(text: &str) -> Option<Vec<u8>> {
    if text.len() % 2 != 0 || !text.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    (0..text.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&text[i..i + 2], 16).ok())
        .collect()
}

/// Printable ASCII and LF only.
fn is_text(data: &[u8]) -> bool {
    data.iter().all(|&b| b == b'\n' || (b' '..=b'~').contains(&b))
}

/// Printable ASCII and LF as C++ string literals: one for each line of the text, cut when long.
fn text_literal(data: &[u8], column: usize, width: usize) -> String {
    let mut lines: Vec<&[u8]> = data.split_inclusive(|&b| b == b'\n').collect();
    if lines.is_empty() {
        lines.push(b"");
    }
    let mut pieces = Vec::new();
    for line in lines {
        for at in (0..line.len().max(1)).step_by(width) {
            let piece = &line[at.min(line.len())..(at + width).min(line.len())];
            let mut out = String::new();
            for &b in piece {
                match b {
                    b'\\' => out.push_str("\\\\"),
                    b'"' => out.push_str("\\\""),
                    b'\n' => out.push_str("\\n"),
                    _ => out.push(char::from(b)),
                }
            }
            pieces.push(format!("\"{out}\""));
        }
    }
    pieces.join(&format!("\n{}", " ".repeat(column)))
}

fn hex_literal(data: &[u8], column: usize) -> String {
    let text = hex(data);
    let mut pieces: Vec<String> = text
        .as_bytes()
        .chunks(64)
        .map(|piece| format!("\"{}\"", String::from_utf8_lossy(piece)))
        .collect();
    if pieces.is_empty() {
        pieces.push("\"\"".into());
    }
    pieces.join(&format!("\n{}", " ".repeat(column)))
}

fn number(value: i64) -> String {
    match value {
        i64::MAX => "INT64_MAX".into(),
        i64::MIN => "INT64_MIN".into(),
        _ => value.to_string(),
    }
}

/// A value as Python's `str` writes a size or a hash of a file entry.
fn plain(value: Option<&Value>) -> String {
    match value {
        Some(Value::Int(text)) => text.clone(),
        Some(Value::Str(text)) => text.to_string_lossy(),
        _ => String::new(),
    }
}

/// A file as the vectors name it: its size, its SHA-256 and its address.
fn written(entry: &Value) -> Vec<u8> {
    format!(
        "{} {} {}",
        plain(entry.get("size")),
        plain(entry.get("sha256")),
        plain(entry.get("url"))
    )
    .into_bytes()
}

fn at<'a>(data: &'a Value, path: &[&str]) -> Made<&'a Value> {
    let mut here = data;
    for key in path {
        here = here
            .get(*key)
            .ok_or_else(|| format!("the example has no {}", path.join("/")))?;
    }
    Ok(here)
}

fn manifest_bytes(result: Result<Vec<u8>, crate::Error>) -> Made<Vec<u8>> {
    result.map_err(|error| error.to_string())
}

/// The small manifest as `json.loads` reads it, with other dates.
fn small_dated(published: &str, expires: &str, serial: i64) -> Made<Value> {
    let mut data = loads(&String::from_utf8_lossy(&c::small())).map_err(|e| e.to_string())?;
    data.set("published", Value::from(published));
    data.set("expires", Value::from(expires));
    data.set("serial", Value::int(serial));
    Ok(data)
}

/// The vectors as they are made, and the header they are written into.
struct Vectors {
    spec: String,
    private: [u8; 32],
    public: Vec<u8>,
    other_private: [u8; 32],
    other_public: Vec<u8>,
    example: Vec<u8>,
    copy: Facts,
    signature: Vec<u8>,
    /// Files that many vectors name: written once, under a name, in the order they were added.
    known: Vec<(Vec<u8>, &'static str)>,
    out: Vec<String>,
    names: HashSet<String>,
    count: usize,
}

impl Vectors {
    fn new(spec: &str) -> Made<Vectors> {
        let private = sha256::digest(TEST_KEY_PHRASE);
        let public = public_key_of(&private).to_vec();
        let other_private = sha256::digest(OTHER_KEY_PHRASE);
        let other_public = public_key_of(&other_private).to_vec();
        let example = example();
        let copy = Facts {
            channel: "stable".into(),
            installed: c::OLD.into(),
            updater: c::OLD.into(),
            variant: "win-x64-avx2".into(),
            kind: "installed".into(),
            now: c::now(),
            last_serial: 0,
        };
        let signature = sign(&example, &private, &public, &c::hosts(), c::now()).map_err(|e| e.to_string())?;
        if signature != ed25519::sign(&private, &signed_message(&example)) {
            return Err("the signature of the example is not the bare Ed25519 one".into());
        }
        let mut vectors = Vectors {
            spec: spec.replace("\r\n", "\n").replace('\r', "\n"),
            private,
            public,
            other_private,
            other_public,
            example,
            copy,
            signature,
            known: Vec::new(),
            out: Vec::new(),
            names: HashSet::new(),
            count: 0,
        };
        let sample = c::sample();
        let avx2 = at(&sample, &["packages", "win-x64-avx2"])?;
        let known = [
            (written(at(avx2, &["installed", "full"])?), "kExampleFull"),
            (written(at(avx2, &["installed", "deltas", c::OLD])?), "kExampleDelta"),
            (written(at(avx2, &["portable", "full"])?), "kExamplePortable"),
            (
                written(at(&sample, &["packages", "win-x64-sse4", "installed", "full"])?),
                "kExampleSse4",
            ),
            (written(&c::entry()), "kPlainFile"),
        ];
        for (bytes, name) in known {
            // a dict: a file named twice keeps its first place and takes the last name
            match vectors.known.iter_mut().find(|(b, _)| *b == bytes) {
                Some(entry) => entry.1 = name,
                None => vectors.known.push((bytes, name)),
            }
        }
        Ok(vectors)
    }

    // --- signing ---------------------------------------------------------------------------------------------------

    /// The signature of these bytes as a manifest's, valid or not: prefix, then the bytes.
    fn signed(&self, manifest: &[u8]) -> Vec<u8> {
        ed25519::sign(&self.private, &signed_message(manifest)).to_vec()
    }

    // --- writing ---------------------------------------------------------------------------------------------------

    fn section(&mut self, title: &str) {
        self.out.push(format!("\n    // --- {title} ---\n"));
    }

    /// One vector: what the reference makes of these two files for this copy.
    fn add(&mut self, name: &str, a: Ask) -> Made<String> {
        let manifest = match &a.repeat {
            Some((part, count)) => part.repeat(*count),
            None => a.manifest.clone().unwrap_or_else(|| self.example.clone()),
        };
        let signature = match a.signature {
            Some(signature) => signature,
            None if manifest == self.example => self.signature.clone(),
            None => self.signed(&manifest),
        };
        let key = a.key.unwrap_or_else(|| self.public.clone());
        let default_hosts: Vec<String> = c::HOSTS.iter().map(|h| h.to_string()).collect();
        let hosts = a.hosts.unwrap_or_else(|| default_hosts.clone());
        let mut copy = self.copy.clone();
        let text = |given: Option<String>, was: &mut String| {
            if let Some(given) = given {
                *was = given;
            }
        };
        text(a.channel, &mut copy.channel);
        text(a.installed, &mut copy.installed);
        text(a.updater, &mut copy.updater);
        text(a.variant, &mut copy.variant);
        text(a.kind, &mut copy.kind);
        copy.now = a.now.unwrap_or(copy.now);
        copy.last_serial = a.last_serial.unwrap_or(copy.last_serial);
        let decision: Option<Decision> = Hosts::new(&hosts).ok().and_then(|allowed| {
            let mut state = CopyState::new(
                &copy.channel,
                &copy.installed,
                &copy.updater,
                &copy.variant,
                &copy.kind,
                copy.now,
            );
            state.last_serial = copy.last_serial;
            // what the caller got wrong: the reference raises, the updater says so
            check_update(&manifest, &signature, &key, &allowed, &state).ok()
        });
        let outcome = decision.as_ref().map_or(INVALID_COPY, |d| d.outcome).to_string();
        if let Some(expect) = &a.expect {
            if *expect != outcome {
                return Err(format!(
                    "{name}: the reference says {outcome}, the vector expected {expect}"
                ));
            }
        }
        let plain_name = !name.is_empty() && name.bytes().all(|b| (b' '..=b'~').contains(&b));
        if self.names.contains(name) || !plain_name || name.contains('"') || name.contains('\\') {
            return Err(format!("a vector needs a plain name of its own: {name:?}"));
        }
        self.names.insert(name.to_string());
        self.count += 1;

        let mut fields = vec![format!(".name = \"{name}\"")];
        if let Some((part, count)) = &a.repeat {
            fields.push(bytes_field(part));
            fields.push(format!(".repeat = {count}"));
        } else {
            let (front, back) = self.shared(&manifest);
            if front > 0 {
                fields.push(format!(".keep_front = {front}"));
            }
            let middle = &manifest[front..manifest.len() - back];
            if !middle.is_empty() {
                fields.push(bytes_field(middle));
            }
            if back > 0 {
                fields.push(format!(".keep_back = {back}"));
            }
        }
        if signature != self.signature {
            fields.push(format!(".signature = {}", hex_literal(&signature, 18)));
        }
        if key != self.public {
            fields.push(format!(".public_key = {}", hex_literal(&key, 19)));
        }
        if hosts != default_hosts {
            fields.push(format!(".hosts = {}", text_literal(hosts.join(" ").as_bytes(), 14, 96)));
        }
        for (field, value, was) in [
            ("channel", &copy.channel, &self.copy.channel),
            ("installed", &copy.installed, &self.copy.installed),
            ("updater", &copy.updater, &self.copy.updater),
            ("variant", &copy.variant, &self.copy.variant),
            ("kind", &copy.kind, &self.copy.kind),
        ] {
            if value != was {
                if !value.is_ascii() || !is_text(value.as_bytes()) {
                    return Err(format!("{name}: the {field} is no plain text"));
                }
                fields.push(format!(
                    ".{field} = {}",
                    text_literal(value.as_bytes(), 9 + field.len(), 96)
                ));
            }
        }
        for (field, value, was) in [
            ("now", copy.now, self.copy.now),
            ("last_serial", copy.last_serial, self.copy.last_serial),
        ] {
            if value != was {
                fields.push(format!(".{field} = {}", number(value)));
            }
        }
        fields.push(format!(".outcome = \"{outcome}\""));
        if let Some(serial) = decision.as_ref().and_then(|d| d.remember_serial) {
            fields.push(format!(".remember_serial = {serial}"));
        }
        if let Some(decision) = &decision {
            for (field, entry) in [("full", &decision.full), ("delta", &decision.delta)] {
                if let Some(entry) = entry.as_ref().filter(|e| e.truthy()) {
                    let bytes = written(entry);
                    let shown = match self.known.iter().find(|(b, _)| *b == bytes) {
                        Some((_, known)) => known.to_string(),
                        None => text_literal(&bytes, 9 + field.len(), 96),
                    };
                    fields.push(format!(".{field} = {shown}"));
                }
            }
        }
        self.out.push(format!("    {{{}}},\n", fields.join(",\n     ")));
        Ok(outcome)
    }

    /// How many bytes a manifest has in common with the example, at its start and at its end.
    fn shared(&self, manifest: &[u8]) -> (usize, usize) {
        let example = &self.example;
        let limit = manifest.len().min(example.len());
        let mut front = 0;
        while front < limit && manifest[front] == example[front] {
            front += 1;
        }
        let mut back = 0;
        while back < limit - front && manifest[manifest.len() - 1 - back] == example[example.len() - 1 - back] {
            back += 1;
        }
        if front + back >= MIN_SHARED {
            (front, back)
        } else {
            (0, 0)
        }
    }

    // --- the cases -------------------------------------------------------------------------------------------------

    fn decisions(&mut self) -> Made<()> {
        let (new, old, serial, day) = (c::NEW, c::OLD, c::SERIAL, c::DAY);
        let (published, expires) = (c::published(), c::expires());
        let skew = CLOCK_SKEW_SECONDS;
        self.section("the example, and what one copy after another makes of it (steps 7 to 14)");
        self.add(
            "a newer version is an update, with the delta from the installed version",
            ask().expect(UPDATE),
        )?;
        self.add(
            "a portable copy gets the portable package and no delta",
            ask().kind("portable").expect(UPDATE),
        )?;
        for installed in ["158.0.8127.2900", "158.0.8127.3001", "0.0.0.0"] {
            self.add(
                &format!("no delta from {installed}: only from exactly the installed version"),
                ask().installed(installed).updater(new).expect(UPDATE),
            )?;
        }
        self.add(
            "the installed version is up to date",
            ask().installed(new).expect(UP_TO_DATE),
        )?;
        for installed in ["158.0.8127.4501", "158.0.8128.0", "159.0.0.0"] {
            self.add(
                &format!("below the installed {installed}: a downgrade, still the channel's current word"),
                ask().installed(installed).expect(DOWNGRADE),
            )?;
        }
        self.add(
            "a serial below one already accepted is a replay",
            ask().last_serial(serial + 1).expect(REPLAYED),
        )?;
        self.add(
            "the same serial again is accepted",
            ask().last_serial(serial).expect(UPDATE),
        )?;
        self.add(
            "a serial above the one accepted is accepted",
            ask().last_serial(serial - 1).expect(UPDATE),
        )?;
        self.add(
            "a replay is a replay even when it names the installed version",
            ask().last_serial(serial + 1).installed(new).expect(REPLAYED),
        )?;
        self.add(
            "a stored serial above every serial there can be",
            ask().last_serial(1 << 31).expect(REPLAYED),
        )?;
        self.add(
            "a stored serial of 62 bits",
            ask().last_serial(1 << 62).expect(REPLAYED),
        )?;
        self.add(
            "24 hours after expires is still good",
            ask().now(expires + skew).expect(UPDATE),
        )?;
        self.add(
            "a second later it has expired",
            ask().now(expires + skew + 1).expect(EXPIRED),
        )?;
        self.add(
            "expired is never up to date",
            ask().now(expires + skew + 1).installed(new).expect(EXPIRED),
        )?;
        self.add(
            "expired a year ago, naming the installed version",
            ask().now(expires + 365 * day).installed(new).expect(EXPIRED),
        )?;
        self.add(
            "24 hours before published is already good",
            ask().now(published - skew).expect(UPDATE),
        )?;
        self.add(
            "a second earlier it is not yet valid",
            ask().now(published - skew - 1).expect(NOT_YET_VALID),
        )?;
        self.add(
            "a clock at 1970, naming the installed version",
            ask().now(0).installed(new).expect(NOT_YET_VALID),
        )?;
        for (now, outcome) in [
            (1_000_000_000_000_000, EXPIRED),
            (253_402_300_800, EXPIRED),
            (1 << 40, EXPIRED),
            (i64::MAX, EXPIRED),
            (-1_000_000_000_000_000, NOT_YET_VALID),
            (-1, NOT_YET_VALID),
            (i64::MIN, NOT_YET_VALID),
        ] {
            self.add(
                &format!("a clock outside the calendar is still an outcome: {}", number(now)),
                ask().now(now).expect(outcome),
            )?;
        }
        self.add(
            "a manifest of another channel",
            ask().channel("beta").expect(WRONG_CHANNEL),
        )?;
        self.add(
            "an updater below the minimum",
            ask().updater("158.0.8127.2999").expect(UPDATER_TOO_OLD),
        )?;
        self.add(
            "an old updater has nothing to apply when the copy is current",
            ask().installed(new).updater("1.0.0.0").expect(UP_TO_DATE),
        )?;
        for (variant, kind) in [
            ("linux-x64-avx2", "installed"),
            ("win-arm64-armv8", "portable"),
            ("win-x64-sse4", "portable"),
        ] {
            self.add(
                &format!("no package for {variant} {kind}"),
                ask().variant(variant).kind(kind).expect(NO_PACKAGE),
            )?;
        }
        self.add(
            "the other variant of the example",
            ask().variant("win-x64-sse4").expect(UPDATE),
        )?;

        self.section("the checks come in one order: every check fails, then one is put right at a time");
        let mut state = ask()
            .channel("beta")
            .last_serial(serial + 1)
            .now(published - 2 * day)
            .installed("159.0.0.0")
            .updater("1.0.0.0")
            .variant("linux-x64-avx2");
        for (step, outcome) in c::ORDER.iter().enumerate() {
            state = match step {
                0 => state,
                1 => state.channel("stable"),
                2 => state.last_serial(serial),
                3 => state.now(expires + 2 * day),
                4 => state.now(c::now()),
                5 => state.installed(old),
                6 => state.updater(old),
                _ => state.variant("win-x64-avx2"),
            };
            self.add(
                &format!("order, step {}: {outcome}", step + 7),
                state.clone().expect(outcome),
            )?;
        }
        self.add(
            "order: the version decides before the updater and the package",
            ask()
                .installed(new)
                .updater("1.0.0.0")
                .variant("linux-x64-avx2")
                .expect(UP_TO_DATE),
        )?;

        self.section("the copies of MANIFEST.md, section 8, row by row");
        let rows: Vec<Vec<String>> = self
            .spec
            .lines()
            .filter(|line| copy_row(line))
            .map(|line| {
                line.trim()
                    .trim_matches('|')
                    .split('|')
                    .map(|cell| cell.trim().to_string())
                    .collect::<Vec<String>>()
            })
            .filter(|row| row.len() == 7)
            .collect();
        if rows.len() < 12 {
            return Err(format!(
                "MANIFEST.md has {} copies in section 8, not 12 or more",
                rows.len()
            ));
        }
        for (number, row) in rows.iter().enumerate() {
            let cell = |i: usize| row[i].trim_matches('`').to_string();
            let says = outcome_of(&row[6]).ok_or_else(|| format!("MANIFEST.md, copy {}: no outcome", number + 1))?;
            let now = parse_time(&cell(4))?;
            let last: i64 = cell(5)
                .parse()
                .map_err(|_| format!("MANIFEST.md, copy {}: no serial", number + 1))?;
            self.add(
                &format!("MANIFEST.md, copy {}: {says}", number + 1),
                ask()
                    .installed(&cell(0))
                    .updater(&cell(1))
                    .variant(&cell(2))
                    .kind(&cell(3))
                    .now(now)
                    .last_serial(last)
                    .expect(&says),
            )?;
        }
        Ok(())
    }

    fn copies(&mut self) -> Made<()> {
        let junk = b"update\n";
        self.section("what a copy gets wrong about itself: the reference raises an error, whatever the files");
        let label64 = format!("{}.example.org", "a".repeat(64));
        let wrong: Vec<(&str, Ask)> = vec![
            ("a channel in upper case", ask().channel("Stable")),
            ("no channel", ask().channel("")),
            ("a channel with a line end", ask().channel("stable\n")),
            ("a channel of 33 letters", ask().channel(&"s".repeat(33))),
            ("a channel that starts with a digit", ask().channel("1stable")),
            ("a stored serial below zero", ask().last_serial(-1)),
            ("no allowed host", ask().hosts(&[])),
            ("an allowed host in upper case", ask().hosts(&["GitHub.com"])),
            ("an allowed host of one label", ask().hosts(&["github"])),
            ("an allowed host with a scheme", ask().hosts(&["https://github.com"])),
            ("an allowed host with a line end", ask().hosts(&["github.com\n"])),
            ("an allowed host with a dot at the end", ask().hosts(&["github.com."])),
            (
                "an allowed host with a label that starts with a hyphen",
                ask().hosts(&["-a.example.org"]),
            ),
            (
                "an allowed host with a label of 64 letters",
                ask().hosts(&[label64.as_str()]),
            ),
            ("one host of two that is none", ask().hosts(&["github.com", "example"])),
        ];
        for (name, state) in &wrong {
            self.add(name, state.clone().expect(INVALID_COPY))?;
        }
        for index in [0, 5, 6] {
            let (name, state) = &wrong[index];
            self.add(
                &format!("{name}, and files that are none"),
                state
                    .clone()
                    .manifest(junk.to_vec())
                    .signature(Vec::new())
                    .expect(INVALID_COPY),
            )?;
        }
        self.section("the allowed hosts are the caller's");
        self.add(
            "a second allowed host changes nothing",
            ask().hosts(&["example.org", "github.com"]).expect(UPDATE),
        )?;
        self.add(
            "a host the updater does not allow is malformed even when signed",
            ask().hosts(&["example.org"]).expect(MALFORMED),
        )?;
        let label63 = format!("{}.example.org", "a".repeat(63));
        self.add(
            "a label of 63 letters is a host",
            ask().hosts(&[label63.as_str(), "github.com"]).expect(UPDATE),
        )?;
        self.add(
            "a channel of 32 letters is a channel, and not this manifest's",
            ask().channel(&"s".repeat(32)).expect(WRONG_CHANNEL),
        )?;
        self.add(
            "a channel with digits and a hyphen",
            ask().channel("beta-2").expect(WRONG_CHANNEL),
        )?;
        Ok(())
    }

    fn signatures(&mut self) -> Made<()> {
        let (raw, signature) = (self.example.clone(), self.signature.clone());
        let small = c::small();
        let bad = BAD_SIGNATURE;
        self.section("the signature (step 2): 64 bytes, over the purpose prefix and the exact bytes");
        self.add(
            "a small manifest of one package verifies too",
            ask().manifest(small.clone()).expect(UPDATE),
        )?;
        self.add(
            "a changed manifest",
            ask()
                .manifest(replace(&raw, b"4500", b"4600", 1))
                .signature(signature.clone())
                .expect(bad),
        )?;
        let backwards: Vec<u8> = signature.iter().rev().copied().collect();
        self.add("a signature back to front", ask().signature(backwards).expect(bad))?;
        self.add("no signature", ask().signature(Vec::new()).expect(bad))?;
        self.add(
            "the signature of another manifest",
            ask().manifest(small.clone()).signature(signature.clone()).expect(bad),
        )?;
        self.add(
            "a manifest a byte short",
            ask()
                .manifest(&raw[..raw.len() - 1])
                .signature(signature.clone())
                .expect(bad),
        )?;
        self.add(
            "a manifest with one more line end",
            ask()
                .manifest([&raw[..], b"\n"].concat())
                .signature(signature.clone())
                .expect(bad),
        )?;
        self.add(
            "a manifest after a line end",
            ask()
                .manifest([&b"\n"[..], &raw[..]].concat())
                .signature(signature.clone())
                .expect(bad),
        )?;
        self.add(
            "a signature a byte short",
            ask().signature(&signature[..signature.len() - 1]).expect(bad),
        )?;
        self.add(
            "a signature a byte long",
            ask().signature([&signature[..], &[0u8][..]].concat()).expect(bad),
        )?;
        self.add(
            "a signature in base64",
            ask().signature(base64::encode(&signature).into_bytes()).expect(bad),
        )?;
        self.add(
            "a signature in hex",
            ask().signature(hex(&signature).into_bytes()).expect(bad),
        )?;
        self.add("a signature of zeros", ask().signature(vec![0u8; 64]).expect(bad))?;
        let times: Vec<u64> = (1..16)
            .filter(|&n| c::plus_order(&signature[32..], n).is_some())
            .collect();
        if times.len() < 7 {
            return Err(format!("S plus the group order fits 256 bits only {times:?} times"));
        }
        for n in [times[0], times[1], times[times.len() - 1]] {
            // the same S plus the group order: equal on the curve
            let bigger = c::plus_order(&signature[32..], n).unwrap_or_default();
            self.add(
                &format!("a signature with S out of range: S plus {n} times the group order"),
                ask().signature([&signature[..32], &bigger[..]].concat()).expect(bad),
            )?;
        }
        let other_public = self.other_public.clone();
        let theirs = ed25519::sign(&self.other_private, &signed_message(&raw)).to_vec();
        self.add("another key", ask().key(other_public.clone()).expect(bad))?;
        self.add(
            "another key, with its own signature",
            ask().key(other_public).signature(theirs.clone()).expect(UPDATE),
        )?;
        self.add("a signature by another key", ask().expect(bad).signature(theirs))?;
        let digest = sha256::digest(&raw);
        for (name, message) in [
            ("the bare bytes, no purpose", raw.clone()),
            (
                "another schema's prefix",
                [&b"thoron-update-manifest-v2\n"[..], &raw[..]].concat(),
            ),
            (
                "the prefix without its line end",
                [&b"thoron-update-manifest-v1"[..], &raw[..]].concat(),
            ),
            ("the checksum of the manifest", digest.to_vec()),
            ("the checksum of the manifest in hex", sha256::hex(&digest).into_bytes()),
        ] {
            let made = ed25519::sign(&self.private, &message).to_vec();
            self.add(
                &format!("a signature made for another purpose: {name}"),
                ask().signature(made).expect(bad),
            )?;
        }
        // the ad blocker's resources under the same key, as thoron-adblock-resources signs them
        let resources = format!(
            "[{{\"name\": \"noop.js\", \"kind\": {{\"mime\": \"application/javascript\"}}, \"content\": \"{}\"}}]",
            base64::encode(b"(function() {})();")
        );
        let message = adblock_resources_message(ADBLOCK_SERIAL, &resources);
        let theirs = ed25519::sign(&self.private, &message).to_vec();
        self.add(
            "a signature of the ad blocker's resources",
            ask().signature(theirs.clone()).expect(bad),
        )?;
        self.add(
            "the ad blocker's resources as a manifest, under their own signature",
            ask().manifest(message).signature(theirs).expect(bad),
        )?;

        self.section("the vector of MANIFEST.md, section 8: the example under the key of the spec");
        let (spec_key, spec_signature) =
            spec_vector(&self.spec).ok_or("MANIFEST.md has no vector: public key and update.json.sig in hex")?;
        self.add(
            "MANIFEST.md: a signature to test against",
            ask().key(spec_key).signature(spec_signature.clone()).expect(UPDATE),
        )?;
        self.add(
            "MANIFEST.md: its signature under the test key",
            ask().signature(spec_signature).expect(bad),
        )?;

        self.section("what is no key (section 5): under it a signature anybody can write down would fit");
        let mut made_up = vec![0u8; 64]; // R the neutral point and S zero
        made_up[0] = 1;
        let mut weak = weak_keys();
        weak.sort();
        let hosts = c::hosts();
        for masked in weak {
            let mut high = masked;
            high[31] |= 0x80;
            for key in [masked, high] {
                // A manifest that the made-up signature fits under the bare Ed25519 check, when one of these has
                // it: then only the look at the key refuses it.
                let (mut manifest, mut fits) = (raw.clone(), false);
                for n in 0..100 {
                    let candidate = manifest_bytes(serialize(
                        &changed(&[put(&["serial"], Value::int(c::SERIAL + n))]),
                        &hosts,
                    ))?;
                    if ed25519::verify(&key, &signed_message(&candidate), &made_up) {
                        (manifest, fits) = (candidate, true);
                        break;
                    }
                }
                let how = if fits {
                    "fits the bare check"
                } else {
                    "fits no serial of the day"
                };
                self.add(
                    &format!("no key: {}, a made-up signature that {how}", hex(&key)),
                    ask().manifest(manifest).signature(made_up.clone()).key(key).expect(bad),
                )?;
            }
        }
        self.add(
            "no key: all zero, under the signature of the test key",
            ask().key(vec![0u8; 32]).expect(bad),
        )?;
        self.add(
            "no key: all zero, the key itself as R",
            ask().key(vec![0u8; 32]).signature(vec![0u8; 64]).expect(bad),
        )?;
        Ok(())
    }

    fn written_bytes(&mut self) -> Made<()> {
        let (raw, small) = (self.example.clone(), c::small());
        // the small manifest, where a vector is all of another form
        let data = loads(&String::from_utf8_lossy(&small)).map_err(|e| e.to_string())?;
        let bad = MALFORMED;
        self.section("signed and still no manifest (steps 3, 4, 6): the bytes, the JSON, the one written form");
        let dumps = |value: &Value, style: Style| [pyjson::dumps(value, style).into_bytes(), b"\n".to_vec()].concat();
        let sorted = Style::default().sort_keys(true);
        let reversed = match &data {
            Value::Map(map) => {
                let mut pairs = map.as_slice().to_vec();
                pairs.reverse();
                Value::Map(Map::from(pairs))
            }
            _ => return Err("the small manifest is no object".into()),
        };
        let r = |from: &[u8], to: &[u8]| replace(&raw, from, to, usize::MAX);
        let r1 = |from: &[u8], to: &[u8]| replace(&raw, from, to, 1);
        let cat = |parts: &[&[u8]]| parts.concat();
        let forms: Vec<(&str, Vec<u8>)> = vec![
            ("one line", dumps(&data, sorted)),
            ("no spaces", dumps(&data, sorted.separators(",", ":"))),
            ("four spaces a level", dumps(&data, sorted.indent(4))),
            ("keys in another order", dumps(&reversed, Style::default().indent(2))),
            ("no line end at the end", raw[..raw.len() - 1].to_vec()),
            ("two line ends at the end", cat(&[&raw, b"\n"])),
            ("a space at the start", cat(&[b" ", &raw])),
            ("a space at the end of a line", r1(b"{\n", b"{ \n")),
            ("a space before a colon", r(b"\"schema\": 1", b"\"schema\" : 1")),
            ("an escape for a plain letter", r(b"\"stable\"", b"\"stabl\\u0065\"")),
            ("an escaped slash", r1(b"https://", b"https:\\/\\/")),
            ("a comma after the last member", r(b"4500\"\n}", b"4500\",\n}")),
            ("a comment", r1(b"{\n", b"{\n  // the newest release\n")),
            ("a CR before the first LF", r1(b"\n", b"\r\n")),
            ("a tab for the first indent", r1(b"  ", b"\t")),
            ("a byte order mark", cat(&[b"\xef\xbb\xbf", &raw])),
            ("a NUL at the end", cat(&[&raw, b"\x00"])),
            ("a letter outside ASCII", r(b"stable", b"stabl\xc3\xa9")),
            ("a DEL", r(b"stable", b"stabl\x7f")),
            (
                "a repeated top-level key",
                r(b"  \"schema\": 1,\n", b"  \"schema\": 1,\n  \"schema\": 1,\n"),
            ),
            (
                "a repeated key with another value",
                r(b"  \"schema\": 1,\n", b"  \"schema\": 2,\n  \"schema\": 1,\n"),
            ),
            (
                "a repeated key in a file",
                r(b"\"size\": 9437184,", b"\"size\": 9437184,\n            \"size\": 1,"),
            ),
            ("a number with a leading zero", r(b"\"schema\": 1", b"\"schema\": 01")),
            ("a number of minus zero", r(b"\"schema\": 1", b"\"schema\": -0")),
            ("a number with a plus sign", r(b"\"schema\": 1", b"\"schema\": +1")),
            ("critical as null", r(b"\"critical\": true", b"\"critical\": null")),
            (
                "critical in upper case",
                r(b"\"critical\": true", b"\"critical\": True"),
            ),
            ("the first 200 bytes", raw[..200].to_vec()),
            ("the example and then an empty object", cat(&[&raw, b"{}\n"])),
            ("the small manifest twice", cat(&[&small, &small])),
            ("a word", b"update\n".to_vec()),
            ("an empty list", b"[]\n".to_vec()),
            ("a string", b"\"manifest\"\n".to_vec()),
            ("a number", b"1\n".to_vec()),
            ("null", b"null\n".to_vec()),
            ("an empty object", b"{}\n".to_vec()),
            (
                "the small manifest in a list",
                cat(&[b"[", &small[..small.len() - 1], b"]\n"]),
            ),
        ];
        for (name, manifest) in forms {
            if manifest == raw {
                return Err(format!("another written form: {name} is the example"));
            }
            self.add(
                &format!("another written form: {name}"),
                ask().manifest(manifest).expect(bad),
            )?;
        }
        for number in [
            "9437184.0",
            "9437e3",
            "1E2",
            "NaN",
            "Infinity",
            "-Infinity",
            "0.5",
            "09437184",
            "0x900000",
            "9437184e0",
        ] {
            let manifest = r(b"\"size\": 9437184", format!("\"size\": {number}").as_bytes());
            self.add(
                &format!("a size written as {number}"),
                ask().manifest(manifest).expect(bad),
            )?;
        }

        self.section("the length (step 1) comes before the signature");
        let limit = MAX_MANIFEST_BYTES;
        let signature = self.signature.clone();
        self.add(
            "no manifest at all",
            ask().manifest(Vec::new()).signature(signature.clone()).expect(bad),
        )?;
        self.add(
            "no manifest and no signature",
            ask().manifest(Vec::new()).signature(Vec::new()).expect(bad),
        )?;
        self.add(
            "one byte too many, under a signature that fits",
            ask().repeat(b" ", limit + 1).expect(bad),
        )?;
        self.add(
            "one byte too many, with no signature",
            ask().repeat(b" ", limit + 1).signature(Vec::new()).expect(bad),
        )?;
        self.add(
            "the most bytes there can be, signed, and no JSON",
            ask().repeat(b" ", limit).expect(bad),
        )?;
        self.add(
            "the most bytes there can be, unsigned",
            ask().repeat(b" ", limit).signature(signature).expect(BAD_SIGNATURE),
        )?;
        self.add(
            "100000 opening brackets, signed",
            ask().repeat(b"[", 100000).expect(bad),
        )?;
        self.add(
            "20000 objects in each other, signed",
            ask().repeat(b"{\"a\":", 20000).expect(bad),
        )?;
        Ok(())
    }

    fn schema(&mut self) -> Made<()> {
        let bad = MALFORMED;
        let hosts = c::hosts();
        let canon = |data: &Value| manifest_bytes(canonical(data));
        self.section("signed and against the schema (step 5): the invalid manifests of the reference's tests");
        for (name, change, _message) in c::invalid() {
            let manifest = canon(&changed(&[change]))?;
            self.add(&format!("invalid: {name}"), ask().manifest(manifest).expect(bad))?;
        }
        for key in TOP_KEYS {
            let manifest = canon(&changed(&[drop(&[key])]))?;
            self.add(
                &format!("invalid: the key {key} left out"),
                ask().manifest(manifest).expect(bad),
            )?;
        }
        let full = || Value::map([("full", c::entry())]);
        let deltas = |more: &[&str]| with(&c::DELTAS, more);
        let more: Vec<(&str, c::Change)> = vec![
            (
                "a version part of six digits",
                put(&["version"], "158.0.8127.123456".into()),
            ),
            (
                "a version of five numbers",
                put(&["version"], "158.0.8127.4500.1".into()),
            ),
            (
                "a version with a dot at the end",
                put(&["version"], "158.0.8127.4500.".into()),
            ),
            ("a version with a sign", put(&["version"], "158.0.8127.+4500".into())),
            ("an empty version", put(&["version"], "".into())),
            (
                "a Thoron version part of five digits",
                put(&["thoron_version"], "0.1.10000".into()),
            ),
            (
                "a Thoron version of two numbers",
                put(&["thoron_version"], "0.1".into()),
            ),
            (
                "published on 29 February of a year without one",
                put(&["published"], "2027-02-29T12:00:00Z".into()),
            ),
            (
                "published on 31 April",
                put(&["published"], "2026-04-31T12:00:00Z".into()),
            ),
            ("published on day 0", put(&["published"], "2026-12-00T12:00:00Z".into())),
            (
                "published in month 0",
                put(&["published"], "2026-00-01T12:00:00Z".into()),
            ),
            (
                "published at minute 60",
                put(&["published"], "2026-12-01T12:60:00Z".into()),
            ),
            (
                "published at second 60",
                put(&["published"], "2026-12-01T12:00:60Z".into()),
            ),
            (
                "published with a lower-case t",
                put(&["published"], "2026-12-01t12:00:00Z".into()),
            ),
            (
                "published with a fraction",
                put(&["published"], "2026-12-01T12:00:00.000Z".into()),
            ),
            (
                "published in the year 0",
                put(&["published"], "0000-12-01T12:00:00Z".into()),
            ),
            ("a serial below zero", put(&["serial"], Value::int(-2026120100))),
            ("a serial with a fraction", put(&["serial"], Value::from(2026120100.5))),
            ("a serial of the day before", put(&["serial"], Value::int(2026113099))),
            ("schema 0", put(&["schema"], Value::int(0))),
            (
                "a list where the manifest's packages are",
                put(
                    &["packages"],
                    Value::List(vec![Value::map([("win-x64-avx2", c::empty())])]),
                ),
            ),
            ("null for a package", put(&c::INSTALLED, Value::Null)),
            ("null for a file", put(&c::FULL, Value::Null)),
            (
                "a variant in upper case",
                put(&["packages", "WIN-X64-AVX2"], Value::map([("installed", full())])),
            ),
            (
                "a kind in upper case",
                put(&c::refs(&with(&c::AVX2, &["Installed"])), full()),
            ),
            ("an empty key", put(&[""], Value::int(1))),
            (
                "a delta from a version of three numbers",
                put(&c::refs(&deltas(&["158.0.8127"])), c::entry()),
            ),
        ];
        for (name, change) in more {
            let manifest = canon(&changed(&[change]))?;
            self.add(&format!("invalid: {name}"), ask().manifest(manifest).expect(bad))?;
        }
        // Manifests with one thing wrong and nothing else: without the one rule each would be taken.
        let alone: Vec<(&str, Vec<c::Change>)> = vec![
            (
                "version 0.0.0.0, and all that follows from it right",
                vec![
                    put(&["version"], "0.0.0.0".into()),
                    put(&["chromium_version"], "0.0.0.0".into()),
                    put(&["min_updater_version"], "0.0.0.0".into()),
                    drop(&c::DELTAS),
                ],
            ),
            (
                "a Chromium version one above",
                vec![put(&["chromium_version"], "158.0.8127.46".into())],
            ),
            (
                "a Chromium version that is the build version",
                vec![put(&["chromium_version"], c::NEW.into())],
            ),
            (
                "the serial of the day after",
                vec![put(&["serial"], Value::int(c::SERIAL + 100))],
            ),
            (
                "the serial of the day before",
                vec![put(&["serial"], Value::int(c::SERIAL - 1))],
            ),
            (
                "a delta's hash of 63 digits",
                vec![put(&c::refs(&deltas(&[c::OLD, "sha256"])), "a".repeat(63).into())],
            ),
            (
                "a delta from a version part of 65536",
                vec![put(&c::refs(&deltas(&["157.0.65536.0"])), c::entry())],
            ),
            (
                "a delta from a version part of six digits",
                vec![put(&c::refs(&deltas(&["157.0.0.100000"])), c::entry())],
            ),
        ];
        // published, expires, serial: on the small manifest, whose dates lie closer
        let dates = [
            (
                "published on 29 February 2100, which has none",
                "2100-02-29T12:00:00Z",
                "2100-03-10T12:00:00Z",
                2100022900,
            ),
            (
                "published on 30 February, with the serial of that day",
                "2026-02-30T12:00:00Z",
                "2026-03-10T12:00:00Z",
                2026023000,
            ),
            (
                "published on 30 February of a leap year",
                "2028-02-30T12:00:00Z",
                "2028-03-10T12:00:00Z",
                2028023000,
            ),
            (
                "published on 31 April, with the serial of that day",
                "2026-04-31T12:00:00Z",
                "2026-05-10T12:00:00Z",
                2026043100,
            ),
            (
                "published on day 0, with the serial of that day",
                "2026-12-00T12:00:00Z",
                "2026-12-10T12:00:00Z",
                2026120000,
            ),
            (
                "published in month 0, with the serial of that day",
                "2026-00-01T12:00:00Z",
                "2026-01-10T12:00:00Z",
                2026000100,
            ),
            (
                "published in month 13, with the serial of that day",
                "2026-13-01T12:00:00Z",
                "2027-01-10T12:00:00Z",
                2026130100,
            ),
            (
                "published in the last second of 1969",
                "1969-12-31T23:59:59Z",
                "1970-01-01T00:00:00Z",
                1969123100,
            ),
            (
                "expires on 29 February of a year without one",
                "2027-02-20T12:00:00Z",
                "2027-02-29T12:00:00Z",
                2027022000,
            ),
        ];
        let mut cases: Vec<(&str, Value)> = alone
            .into_iter()
            .map(|(name, changes)| (name, changed(&changes)))
            .collect();
        for (name, published, expires, serial) in dates {
            cases.push((name, small_dated(published, expires, serial)?));
        }
        for (name, data) in cases {
            let found = problems(&data, &hosts);
            if found.len() != 1 {
                return Err(format!("{name}: wanted one problem, the reference finds {found:?}"));
            }
            self.add(&format!("alone: {name}"), ask().manifest(canon(&data)?).expect(bad))?;
        }

        self.section("download addresses: https, an allowed host as a whole name, one plain form");
        let url = with(&c::FULL, &["url"]);
        for (name, address, _message) in c::bad_urls() {
            let manifest = canon(&changed(&[put(&c::refs(&url), address)]))?;
            self.add(&format!("address: {name}"), ask().manifest(manifest).expect(bad))?;
        }
        let manifest = canon(&changed(&[put(
            &c::refs(&deltas(&[c::OLD, "url"])),
            "http://github.com/a.delta".into(),
        )]))?;
        self.add("address: http in a delta", ask().manifest(manifest).expect(bad))?;

        self.section("valid manifests other than the example");
        let published = c::published();
        let every = Value::map(
            VARIANTS
                .iter()
                .map(|v| (*v, Value::map([("installed", full()), ("portable", full())]))),
        );
        let eight = Value::map((2000..2008).map(|n| (format!("158.0.8127.{n}"), c::entry())));
        let valid: Vec<(&str, c::Change, Ask)> = vec![
            (
                "another channel",
                put(&["channel"], "beta-2".into()),
                ask().channel("beta-2"),
            ),
            ("not critical", put(&["critical"], Value::Bool(false)), ask()),
            (
                "an updater version equal to the version",
                put(&["min_updater_version"], c::NEW.into()),
                ask().updater(c::NEW),
            ),
            (
                "an updater version of nothing installed",
                put(&["min_updater_version"], "0.0.0.0".into()),
                ask().updater("0.0.0.0"),
            ),
            (
                "good for exactly 90 days",
                put(&["expires"], format_time(published + 90 * c::DAY)?.into()),
                ask(),
            ),
            (
                "good for one second",
                put(&["expires"], format_time(published + 1)?.into()),
                ask(),
            ),
            (
                "the last serial of the day",
                put(&["serial"], Value::int(c::SERIAL + 99)),
                ask(),
            ),
            (
                "a portable package alone",
                put(&c::AVX2, Value::map([("portable", full())])),
                ask().kind("portable"),
            ),
            (
                "every variant, installed and portable",
                put(&["packages"], every),
                ask().variant("linux-arm64-armv8").kind("portable"),
            ),
            (
                "eight deltas",
                put(&c::DELTAS, eight),
                ask().installed("158.0.8127.2007"),
            ),
            (
                "the largest size",
                put(&c::refs(&with(&c::FULL, &["size"])), Value::int((1 << 31) - 1)),
                ask(),
            ),
            (
                "a path of every allowed character",
                put(&c::refs(&url), "https://github.com/A-z_0.9~+/x.tar.xz".into()),
                ask(),
            ),
            (
                "an address of 1024 characters",
                put(
                    &c::refs(&url),
                    format!("https://github.com/{}", "a".repeat(1005)).into(),
                ),
                ask(),
            ),
        ];
        for (name, change, state) in valid {
            let manifest = manifest_bytes(serialize(&changed(&[change]), &hosts))?;
            self.add(&format!("valid: {name}"), state.manifest(manifest).expect(UPDATE))?;
        }
        let dated = [
            (
                "published on 29 February, expires a second later",
                "2028-02-29T23:59:59Z",
                "2028-03-01T00:00:00Z",
                2028022900,
            ),
            (
                "published in the first second of 1970",
                "1970-01-01T00:00:00Z",
                "1970-01-31T00:00:00Z",
                1970010100,
            ),
            (
                "the last day a serial can name",
                "2147-12-31T23:59:59Z",
                "2148-01-30T23:59:59Z",
                2147123199,
            ),
            (
                "published at the end of a year, expires in the next",
                "2027-12-31T23:59:59Z",
                "2028-01-01T00:00:00Z",
                2027123107,
            ),
            (
                "published on 29 February 2000, a leap year of a century",
                "2000-02-29T12:00:00Z",
                "2000-03-01T12:00:00Z",
                2000022900,
            ),
            (
                "published on 28 February 2100, expires on 1 March",
                "2100-02-28T12:00:00Z",
                "2100-03-01T12:00:00Z",
                2100022800,
            ),
        ];
        // the small manifest: its dates lie far apart
        for (name, published, expires, serial) in dated {
            let data = small_dated(published, expires, serial)?;
            let manifest = manifest_bytes(serialize(&data, &hosts))?;
            self.add(
                &format!("valid: {name}"),
                ask().manifest(manifest).now(parse_time(published)?).expect(UPDATE),
            )?;
        }
        Ok(())
    }

    fn changes(&mut self) -> Made<()> {
        self.section("the example with one byte changed, dropped or added, signed as it then is");
        let (mut rng, raw) = (Random::new(20261116), self.example.clone());
        let hosts = c::hosts();
        let copy = self.copy.clone();
        let mut state = CopyState::new(
            &copy.channel,
            &copy.installed,
            &copy.updater,
            &copy.variant,
            &copy.kind,
            copy.now,
        );
        state.last_serial = copy.last_serial;
        // read as a manifest, or refused
        let (mut taken_left, mut refused_left) = (8, 8);
        for _ in 0..20000 {
            let mut blob = raw.clone();
            let (at, action) = (rng.randrange(blob.len()), rng.random());
            let what = if action < 0.4 {
                blob[at] = rng.randrange(256) as u8;
                format!("byte {at} set to {:#04x}", blob[at])
            } else if action < 0.7 {
                blob.remove(at);
                format!("byte {at} dropped")
            } else {
                let added = *rng.choice(b" \n\t\"{}[],:0123456789abcdefxyz\\u.-");
                blob.insert(at, added);
                format!("{added:#04x} added at {at}")
            };
            if blob == raw {
                continue;
            }
            let decision =
                check_update(&blob, &self.signed(&blob), &self.public, &hosts, &state).map_err(|e| e.to_string())?;
            let taken = decision.outcome != MALFORMED;
            let left = if taken { &mut taken_left } else { &mut refused_left };
            let name = format!("change: {what}");
            if *left > 0 && !self.names.contains(&name) {
                *left -= 1;
                self.add(&name, ask().manifest(blob))?;
            }
            if taken_left == 0 && refused_left == 0 {
                return Ok(());
            }
        }
        Err("too few changes of the example are still a manifest".into())
    }

    // --- the file --------------------------------------------------------------------------------------------------

    fn header(mut self) -> Made<Vec<u8>> {
        self.decisions()?;
        self.copies()?;
        self.signatures()?;
        self.written_bytes()?;
        self.schema()?;
        self.changes()?;
        let count = self.count;
        let public = hex(&self.public);
        let example_bytes = self.example.len();
        let example = text_literal(&self.example, 4, 200);
        let signature = hex_literal(&self.signature, 4);
        let known: String = self
            .known
            .iter()
            .map(|(bytes, name)| {
                format!(
                    "inline constexpr std::string_view {name} =\n    {};\n",
                    text_literal(bytes, 4, 96)
                )
            })
            .collect();
        let (new, old, serial) = (c::NEW, c::OLD, c::SERIAL);
        let (published, expires, now) = (c::published(), c::expires(), c::now());
        let (published_text, expires_text, now_text) =
            (format_time(published)?, format_time(expires)?, format_time(now)?);
        let hosts = c::HOSTS.join(" ");
        let (channel, variant, kind) = (&self.copy.channel, &self.copy.variant, &self.copy.kind);
        let body = self.out.concat();
        let body = body.trim_matches('\n');
        let text = format!(
            r#"// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be
// found in the LICENSE file.

// clang-format off

// Test vectors for manifest_unittest.cc: {count} manifests and signatures, each
// with what the reference tool (thoron-update-manifest, crates/update-manifest
// of Thoron's repository) makes of it.
//
// MADE BY thoron-update-manifest vectors. Do not edit: run it again, or with
// --check to see that this file is what the reference gives.
//
// TEST KEY ONLY. The vectors are signed with a key made for these tests. Its
// private half is the SHA-256 of a phrase in the tool, so it is no secret
// and anyone can make the vectors again. It is not a release key and no build
// of Thoron trusts it.

#ifndef COMPONENTS_THORON_UPDATE_MANIFEST_TEST_VECTORS_H_
#define COMPONENTS_THORON_UPDATE_MANIFEST_TEST_VECTORS_H_

#include <stddef.h>
#include <stdint.h>

#include <string_view>

namespace thoron_update::test_vectors {{

// The public half of the test key, in hex.
inline constexpr std::string_view kTestPublicKey =
    "{public}";

// The example of MANIFEST.md, section 8: {example_bytes} bytes.
inline constexpr std::string_view kExample =
    {example};

// update.json.sig of the example under the test key, in hex.
inline constexpr std::string_view kExampleSignature =
    {signature};

// The copy most vectors are checked for, and its clock.
inline constexpr std::string_view kNewVersion = "{new}";
inline constexpr std::string_view kOldVersion = "{old}";
inline constexpr int64_t kPublished = {published};  // {published_text}
inline constexpr int64_t kExpires = {expires};  // {expires_text}
inline constexpr int64_t kNow = {now};  // {now_text}
inline constexpr int64_t kSerial = {serial};

// Files that many vectors name, each as "<size> <sha256> <url>": the four of
// the example, and the one that the other valid manifests use.
{known}
struct Vector {{
  std::string_view name;

  // update.json: the first `keep_front` bytes of kExample, then `changed` (or
  // the bytes that `changed_hex` spells) `repeat` times, then the last
  // `keep_back` bytes of kExample.
  size_t keep_front = 0;
  std::string_view changed;
  std::string_view changed_hex;
  size_t repeat = 1;
  size_t keep_back = 0;

  // update.json.sig and the public key, in hex.
  std::string_view signature = kExampleSignature;
  std::string_view public_key = kTestPublicKey;

  // What the copy knows about itself. The hosts are separated by a space.
  std::string_view hosts = "{hosts}";
  std::string_view channel = "{channel}";
  std::string_view installed = kOldVersion;
  std::string_view updater = kOldVersion;
  std::string_view variant = "{variant}";
  std::string_view kind = "{kind}";
  int64_t now = kNow;
  int64_t last_serial = 0;

  // The answer of the reference: the outcome ("invalid_copy" where it raises
  // an error), the serial to store (0 for none) and, with an update, the full
  // package and the delta as "<size> <sha256> <url>".
  std::string_view outcome;
  int64_t remember_serial = 0;
  std::string_view full;
  std::string_view delta;
}};

inline constexpr Vector kVectors[] = {{
{body}
}};

}}  // namespace thoron_update::test_vectors

// clang-format on

#endif  // COMPONENTS_THORON_UPDATE_MANIFEST_TEST_VECTORS_H_
"#
        );
        if !text.is_ascii() {
            return Err("the header is not ASCII".into());
        }
        Ok(text.into_bytes())
    }
}

fn bytes_field(data: &[u8]) -> String {
    if is_text(data) {
        format!(".changed = {}", text_literal(data, 16, 96))
    } else {
        format!(".changed_hex = {}", hex_literal(data, 20))
    }
}

/// A row of the copies of MANIFEST.md, section 8: "| `<build version>` |" at the start of the line.
fn copy_row(line: &str) -> bool {
    let Some(rest) = line.strip_prefix("| `") else {
        return false;
    };
    let Some(end) = rest.find("` |") else {
        return false;
    };
    let parts: Vec<&str> = rest[..end].split('.').collect();
    parts.len() == 4
        && parts
            .iter()
            .all(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()))
}

/// The outcome a row of the copies names: "`<outcome>`" at the start of its last cell.
fn outcome_of(cell: &str) -> Option<String> {
    let rest = cell.strip_prefix('`')?;
    let end = rest.find(|ch: char| !(ch.is_ascii_lowercase() || ch == '_'))?;
    (end > 0 && rest[end..].starts_with('`')).then(|| rest[..end].to_string())
}

/// The vector of MANIFEST.md: its public key and its signature, each in hex.
fn spec_vector(spec: &str) -> Option<(Vec<u8>, Vec<u8>)> {
    const KEY: &str = "public key (32 bytes, hex)\n";
    const SIG: &str = "\n\nupdate.json.sig (64 bytes, hex)\n";
    let hex64 = |text: &str| {
        let part = text.get(..64)?;
        (part.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))).then(|| unhex(part))?
    };
    let mut from = 0;
    while let Some(found) = spec[from..].find(KEY) {
        let start = from + found + KEY.len();
        from = from + found + 1;
        let read = || -> Option<(Vec<u8>, Vec<u8>)> {
            let text = &spec[start..];
            let key = hex64(text)?;
            let text = text[64..].strip_prefix(SIG)?;
            let first = hex64(text)?;
            let text = text[64..].strip_prefix('\n')?;
            let second = hex64(text)?;
            text[64..].strip_prefix('\n')?;
            Some((key, [first, second].concat()))
        };
        if let Some(found) = read() {
            return Some(found);
        }
    }
    None
}

/// The header, made from the spec's text (docs/update/MANIFEST.md).
pub fn header(spec: &str) -> Result<Vec<u8>, String> {
    Vectors::new(spec)?.header()
}

/// The content of a file that a patch adds (`new file`), every line of its one hunk without the `+`. A CR before
/// each LF (a patch checked out with CRLF) is not part of the file.
/// The serial the ad blocker's resources of the vectors carry.
pub const ADBLOCK_SERIAL: &str = "2026120100";

/// What thoron-adblock-resources signs: written here because that crate depends on this one; its tests hold the
/// two the same (`the_vectors_sign_the_ad_blockers_message_as_it_does`).
pub fn adblock_resources_message(serial: &str, resources: &str) -> Vec<u8> {
    format!("thoron-adblock-resources 1\nserial: {serial}\n\n{resources}").into_bytes()
}

pub fn from_patch(patch: &[u8], path: &str) -> Result<Vec<u8>, String> {
    let text = String::from_utf8_lossy(patch);
    let lines: Vec<&str> = text
        .split('\n')
        .map(|line| line.strip_suffix('\r').unwrap_or(line))
        .collect();
    let start = format!("diff --git a/{path} b/{path}");
    let at = lines
        .iter()
        .position(|line| *line == start)
        .ok_or_else(|| format!("the patch adds no {path}"))?;
    let mut i = at + 1;
    while i < lines.len() && !lines[i].starts_with("@@ ") {
        if lines[i].starts_with("diff --git ") {
            return Err(format!("the patch changes nothing in {path}"));
        }
        i += 1;
    }
    let hunk = lines
        .get(i)
        .ok_or_else(|| format!("the patch changes nothing in {path}"))?;
    let count = hunk
        .strip_prefix("@@ -0,0 +1")
        .and_then(|rest| match rest.strip_prefix(',') {
            Some(rest) => rest.strip_suffix(" @@").and_then(|n| n.parse::<usize>().ok()),
            None => rest.strip_prefix(" @@").map(|_| 1),
        })
        .ok_or_else(|| format!("{path} is no new file in the patch: {hunk}"))?;
    let mut out = Vec::new();
    for n in 0..count {
        let line = lines
            .get(i + 1 + n)
            .and_then(|line| line.strip_prefix('+'))
            .ok_or_else(|| format!("{path} ends early in the patch: {count} lines, {n} found"))?;
        out.extend_from_slice(line.as_bytes());
        out.push(b'\n');
    }
    let mut after = i + 1 + count;
    if lines
        .get(after)
        .is_some_and(|line| line.starts_with("\\ No newline at end of file"))
    {
        out.pop();
        after += 1;
    }
    // what the C++ tests read is the whole file: no more lines of this hunk, and no later section for the same
    // file that would change it
    if lines
        .get(after)
        .is_some_and(|line| line.starts_with(['+', '-', ' ']) || line.starts_with("@@ "))
    {
        return Err(format!(
            "{path} has more lines in the patch than its hunk counts ({count})"
        ));
    }
    if lines[after.min(lines.len())..].iter().any(|line| *line == start) {
        return Err(format!("the patch changes {path} in more than one section"));
    }
    Ok(out)
}

/// The first line (from 1) where two texts differ, with each one's line; None when they are the same.
pub fn first_difference(made: &[u8], found: &[u8]) -> Option<(usize, String, String)> {
    if made == found {
        return None;
    }
    let made_lines: Vec<&[u8]> = made.split_inclusive(|&b| b == b'\n').collect();
    let found_lines: Vec<&[u8]> = found.split_inclusive(|&b| b == b'\n').collect();
    let show = |line: Option<&&[u8]>| match line {
        Some(line) => String::from_utf8_lossy(line).trim_end_matches(['\r', '\n']).to_string(),
        None => "(the end of the file)".to_string(),
    };
    let at = (0..made_lines.len().max(found_lines.len()))
        .find(|&i| made_lines.get(i) != found_lines.get(i))
        .unwrap_or(0);
    Some((at + 1, show(made_lines.get(at)), show(found_lines.get(at))))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cli::{main_with, Env};
    use std::path::{Path, PathBuf};

    fn repo() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("..")
    }

    fn made() -> Vec<u8> {
        let spec = std::fs::read_to_string(repo().join(SPEC)).unwrap();
        header(&spec).unwrap()
    }

    fn run(argv: &[&str]) -> (i32, String) {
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
        let text = format!("{}{}", String::from_utf8_lossy(&out), String::from_utf8_lossy(&err));
        (code, text)
    }

    #[test]
    fn the_header_is_byte_for_byte_the_one_the_patch_adds() {
        let patch = std::fs::read(repo().join(PATCH)).unwrap();
        let found = from_patch(&patch, HEADER_PATH).unwrap();
        let made = made();
        assert_eq!(first_difference(&made, &found), None);
        assert_eq!(made, found);
        assert!(made.starts_with(b"// Copyright 2026 KuchiSofts."));
        assert!(!made.contains(&b'\r'));
    }

    #[test]
    fn one_changed_byte_of_what_the_signer_makes_is_found() {
        let found = from_patch(&std::fs::read(repo().join(PATCH)).unwrap(), HEADER_PATH).unwrap();
        let mut made = made();
        // the first byte of kExample, and then the last hex digit of the example's signature
        let marker = b"inline constexpr std::string_view kExample =\n    \"";
        let at = made.windows(marker.len()).position(|w| w == marker).unwrap() + marker.len();
        made[at] = b'[';
        assert_eq!(
            first_difference(&made, &found),
            Some((34, "    \"[\\n\"".to_string(), "    \"{\\n\"".to_string()))
        );
        made[at] = b'{';
        let marker = b"inline constexpr std::string_view kExampleSignature =\n    \"";
        let at = made.windows(marker.len()).position(|w| w == marker).unwrap() + marker.len() + 63;
        made[at] = if made[at] == b'0' { b'1' } else { b'0' };
        let (line, _, _) = first_difference(&made, &found).unwrap();
        assert_eq!(
            found.split(|&b| b == b'\n').nth(line - 2).unwrap(),
            b"inline constexpr std::string_view kExampleSignature ="
        );
    }

    #[test]
    fn one_changed_byte_of_a_manifest_fails_the_check() {
        let patch = std::fs::read_to_string(repo().join(PATCH)).unwrap();
        // the first byte of kExample, `{`, made `[` in a copy of the patch
        let at = patch
            .find("+inline constexpr std::string_view kExample =\n+    \"{")
            .unwrap();
        let byte = at + "+inline constexpr std::string_view kExample =\n+    \"".len();
        let mut changed = patch.into_bytes();
        changed[byte] = b'[';
        let folder = std::env::temp_dir().join(format!("thoron-um-vectors-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        let copy = folder.join("changed.patch");
        std::fs::write(&copy, &changed).unwrap();
        let repo = repo().to_string_lossy().into_owned();
        let (code, text) = run(&[
            "vectors",
            "--check",
            "--repo",
            &repo,
            "--patch",
            &copy.to_string_lossy(),
        ]);
        let _ = std::fs::remove_dir_all(&folder);
        assert_eq!(code, 1, "{text}");
        assert!(
            text.contains("is NOT what the reference gives: line 34 differs"),
            "{text}"
        );
        assert!(text.contains("found: \"[\\n\""), "{text}");
    }

    #[test]
    fn a_file_is_read_from_a_made_up_patch() {
        let patch = "\
diff --git a/a.txt b/a.txt
new file mode 100644
--- /dev/null
+++ b/a.txt
@@ -0,0 +1,2 @@
+one
+two
diff --git a/b/c.h b/b/c.h
new file mode 100644
index 0000000..1111111
--- /dev/null
+++ b/b/c.h
@@ -0,0 +1,3 @@
+first
+
+  \"third\"
diff --git a/d.txt b/d.txt
new file mode 100644
--- /dev/null
+++ b/d.txt
@@ -0,0 +1 @@
+no end
\\ No newline at end of file
";
        assert_eq!(from_patch(patch.as_bytes(), "a.txt").unwrap(), b"one\ntwo\n");
        assert_eq!(
            from_patch(patch.as_bytes(), "b/c.h").unwrap(),
            b"first\n\n  \"third\"\n"
        );
        assert_eq!(from_patch(patch.as_bytes(), "d.txt").unwrap(), b"no end");
        // a patch checked out with CRLF gives the same file
        let crlf = patch.replace('\n', "\r\n");
        assert_eq!(from_patch(crlf.as_bytes(), "b/c.h").unwrap(), b"first\n\n  \"third\"\n");
        assert!(from_patch(patch.as_bytes(), "c.h").unwrap_err().contains("adds no c.h"));
        // fewer lines than the hunk says
        let short = patch.replace("@@ -0,0 +1,2 @@", "@@ -0,0 +1,3 @@");
        assert!(from_patch(short.as_bytes(), "a.txt")
            .unwrap_err()
            .contains("ends early"));
        // a change to a file that was there is no new file
        let old = patch.replace("@@ -0,0 +1,2 @@", "@@ -1,2 +1,2 @@");
        assert!(from_patch(old.as_bytes(), "a.txt").unwrap_err().contains("no new file"));
        // more lines than the hunk counts: the file the C++ tests read is longer than the one compared
        let long = patch.replace("@@ -0,0 +1,2 @@", "@@ -0,0 +1,1 @@");
        assert!(from_patch(long.as_bytes(), "a.txt")
            .unwrap_err()
            .contains("more lines in the patch than its hunk counts"));
        // a later section that changes the same file
        let again = format!("{patch}diff --git a/a.txt b/a.txt\n--- a/a.txt\n+++ b/a.txt\n@@ -1 +1 @@\n-one\n+uno\n");
        assert!(from_patch(again.as_bytes(), "a.txt")
            .unwrap_err()
            .contains("more than one section"));
        // the last file of a patch, with no newline at its end, is read as before
        assert_eq!(from_patch(again.as_bytes(), "d.txt").unwrap(), b"no end");
    }

    #[test]
    fn the_first_difference_is_named_by_its_line() {
        assert_eq!(first_difference(b"a\nb\n", b"a\nb\n"), None);
        assert_eq!(
            first_difference(b"a\nb\nc\n", b"a\nx\nc\n"),
            Some((2, "b".to_string(), "x".to_string()))
        );
        assert_eq!(
            first_difference(b"a\n", b"a\nb\n"),
            Some((2, "(the end of the file)".to_string(), "b".to_string()))
        );
        assert_eq!(
            first_difference(b"a\n", b"a"),
            Some((1, "a".to_string(), "a".to_string()))
        );
    }

    #[test]
    fn literals_are_cut_and_escaped_as_the_header_writes_them() {
        assert_eq!(text_literal(b"", 4, 96), "\"\"");
        assert_eq!(text_literal(b"a\"b\\\nc", 2, 96), "\"a\\\"b\\\\\\n\"\n  \"c\"");
        assert_eq!(text_literal(b"abcde", 0, 2), "\"ab\"\n\"cd\"\n\"e\"");
        assert_eq!(hex_literal(b"", 4), "\"\"");
        assert_eq!(hex_literal(&[0xab; 33], 1), format!("\"{}\"\n \"ab\"", "ab".repeat(32)));
        assert_eq!(number(i64::MIN), "INT64_MIN");
        assert_eq!(number(-1), "-1");
    }
}
