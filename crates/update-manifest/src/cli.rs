// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The command line of `thoron-update-manifest`, with what it prints and its exit codes as the Python tool had
//! them: 0 done, 1 refused, 2 a mistake in what it was given.

use crate::args::{self, flag, value, ArgError, Opt, Parsed};
use crate::python::{os_error, path_name, path_text};
use crate::{Error, Hosts, BAD_SIGNATURE, DEFAULT_HOSTS, KEY_BYTES, UPDATE, UP_TO_DATE};
use std::io::Write;
use std::path::{Path, PathBuf};
use thoron_common::base64;
use thoron_common::pyjson::Value;

pub const USAGE: &str = "\
The update manifest, schema 1: build, check, sign and verify (ROADMAP P3.1, P3.2).

A release publishes two files: update.json, which names the newest release of a channel and where its
packages are, and update.json.sig, the Ed25519 signature of exactly those bytes. The updater in the
browser and the small installer hold only the public key. The format, the order of the checks and the
reason for each are in docs/update/MANIFEST.md; this program is the reference the C++ updater follows.

    example   [--out <file>]                 a valid manifest with made-up packages
    validate  <manifest>                     every problem of a manifest; no signature involved
    sign      <manifest> --key <private key file> --public-key <base64>
              (--previous <the manifest before it> | --first) [--out <file>]
                                             writes <manifest>.sig; signs nothing a copy would refuse
                                             today, nothing that goes back from the manifest before it,
                                             and nothing with a key other than the one copies hold
    renew     <manifest> --out <new manifest> [--valid-days 30]
                                             the same release in a new manifest: published now, a higher
                                             serial, a later expires; the release and its packages as they
                                             were (sign it then with --previous <manifest>), so a channel
                                             with no new release is not left with an expired manifest
    verify    <manifest> --public-key <base64> [--signature <file>] [--now <time>]
              [--installed <build version> --variant win-x64-avx2 --kind installed]
                                             the signature first, then the manifest, then its dates;
                                             with --installed, what that copy of Thoron does with it
    key-statement --old-key <private key file> --new-public-key <base64> --out <file>
                                             the old key signs the new public key (P4.7): update.key
    check-key-statement <statement> --public-key <base64>
                                             which key a statement introduces under a trusted key

Every command but example takes --host (repeatable): the hosts packages may be downloaded from (default
github.com). The private key is the release key (ROADMAP P2.11): 32 bytes in base64, in a file that never
enters the repository, the build tree or a log. This program makes no keys and never overwrites a file.

    thoron-update-manifest sign update.json --key <private key file> --public-key <base64>
        --previous <last update.json>
    thoron-update-manifest verify update.json --public-key <base64>";

const COMMANDS: [&str; 7] = [
    "example",
    "validate",
    "sign",
    "renew",
    "key-statement",
    "check-key-statement",
    "verify",
];

/// What the program reads from outside besides its arguments, so that tests can give it.
pub struct Env<'a> {
    /// The clock, in whole seconds since 1970.
    pub now: i64,
    /// Instead of the key file: a key that stays in memory (tests).
    pub private_key: Option<[u8; 32]>,
    pub out: &'a mut dyn Write,
    pub err: &'a mut dyn Write,
}

/// The program's first argument as a command and the rest as its arguments: argparse's subcommands.
pub fn command<'a>(argv: &'a [String], commands: &[&str]) -> Result<(String, &'a [String]), ArgError> {
    match argv.first() {
        None => Err(ArgError::Usage("the following arguments are required: command".into())),
        Some(first) if first == "-h" || first == "--help" => Err(ArgError::Help),
        Some(first) if commands.contains(&first.as_str()) => Ok((first.clone(), &argv[1..])),
        Some(first) => {
            let listed: Vec<String> = commands.iter().map(|c| format!("'{c}'")).collect();
            Err(ArgError::Usage(format!(
                "argument command: invalid choice: '{first}' (choose from {})",
                listed.join(", ")
            )))
        }
    }
}

fn options(command: &str) -> (Vec<Opt>, Vec<&'static str>) {
    let host = args::every("--host");
    match command {
        "example" => (vec![value("--out")], vec![]),
        "validate" => (vec![host], vec!["manifest"]),
        "sign" => (
            vec![
                value("--key"),
                value("--public-key"),
                value("--previous"),
                flag("--first"),
                value("--out"),
                host,
            ],
            vec!["manifest"],
        ),
        "renew" => (vec![value("--out"), value("--valid-days"), host], vec!["manifest"]),
        "key-statement" => (
            vec![value("--old-key"), value("--new-public-key"), value("--out")],
            vec![],
        ),
        "check-key-statement" => (vec![value("--public-key")], vec!["statement"]),
        _ => (
            vec![
                value("--public-key"),
                value("--signature"),
                value("--now"),
                value("--channel"),
                value("--last-serial"),
                value("--installed"),
                value("--updater"),
                value("--variant"),
                value("--kind"),
                host,
            ],
            vec!["manifest"],
        ),
    }
}

fn read_arguments(command: &str, rest: &[String]) -> Result<Parsed, ArgError> {
    let (opts, positionals) = options(command);
    let parsed = args::parse(rest, &opts, &positionals)?;
    match command {
        "sign" => {
            args::require(&parsed, &["--key", "--public-key"])?;
            args::one_of(&parsed, &["--previous", "--first"])?;
        }
        "renew" => {
            args::require(&parsed, &["--out"])?;
            args::int(&parsed, "--valid-days", 0)?;
        }
        "key-statement" => args::require(&parsed, &["--old-key", "--new-public-key", "--out"])?,
        "check-key-statement" => args::require(&parsed, &["--public-key"])?,
        "verify" => {
            args::require(&parsed, &["--public-key"])?;
            args::int(&parsed, "--last-serial", 0)?;
            args::choice(&parsed, "--variant", &crate::VARIANTS)?;
            args::choice(&parsed, "--kind", &crate::KINDS)?;
        }
        _ => {}
    }
    Ok(parsed)
}

/// Runs the program; the exit code.
pub fn main_with(argv: &[String], env: &mut Env) -> i32 {
    let parsed = command(argv, &COMMANDS).and_then(|(name, rest)| Ok((read_arguments(&name, rest)?, name)));
    let (parsed, name) = match parsed {
        Ok(found) => found,
        Err(ArgError::Help) => {
            let _ = writeln!(env.out, "{USAGE}");
            return 0;
        }
        Err(ArgError::Usage(message)) => {
            let _ = writeln!(
                env.err,
                "usage: thoron-update-manifest {{{}}} ...\nthoron-update-manifest: error: {message}",
                COMMANDS.join(",")
            );
            return 2;
        }
    };
    match run(&name, &parsed, env) {
        Ok(code) => code,
        Err(Error::Manifest(problems)) => refused(&problems, env),
        // a signature just made that does not verify: the Python tool stopped there with its traceback
        Err(Error::Signature(text)) => {
            let _ = writeln!(env.err, "manifest: {text}");
            1
        }
        Err(Error::Value(text) | Error::Version(text) | Error::Os(text)) => {
            let _ = writeln!(env.err, "manifest: {text}");
            2
        }
    }
}

fn refused(problems: &[String], env: &mut Env) -> i32 {
    for problem in problems {
        let _ = writeln!(env.err, "manifest: {problem}");
    }
    let _ = writeln!(env.out, "manifest: refused, {} problem(s)", problems.len());
    1
}

fn summary(data: &Value) -> String {
    let text = |name: &str| data.get(name).and_then(Value::as_str).unwrap_or("").to_string();
    format!(
        "Thoron {} (build {}), channel {}, serial {}, good until {}",
        text("thoron_version"),
        text("version"),
        text("channel"),
        data.get("serial").and_then(Value::as_int).unwrap_or(0),
        text("expires")
    )
}

fn public_key(text: &str) -> Result<Vec<u8>, Error> {
    let key = base64::decode_text(text, true).map_err(Error::Value)?;
    if !crate::usable_key(&key) {
        return Err(Error::Value(format!(
            "--public-key is {KEY_BYTES} bytes in base64, not all zero and not of small order"
        )));
    }
    Ok(key)
}

/// Writes a new file; false (and says so) when one is there: a file is never overwritten.
pub fn write_new(path: &Path, content: &[u8], out: &mut dyn Write) -> Result<bool, Error> {
    match std::fs::OpenOptions::new().write(true).create_new(true).open(path) {
        Ok(mut file) => {
            file.write_all(content)
                .map_err(|error| Error::Os(os_error(&error, path)))?;
            Ok(true)
        }
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
            let _ = writeln!(out, "manifest: {} exists; a file is never overwritten", path_text(path));
            Ok(false)
        }
        Err(error) => Err(Error::Os(os_error(&error, path))),
    }
}

fn read(path: &Path) -> Result<Vec<u8>, Error> {
    std::fs::read(path).map_err(|error| Error::Os(os_error(&error, path)))
}

fn private_key(path: &Path, env: &Env) -> Result<[u8; 32], Error> {
    match env.private_key {
        Some(key) => Ok(key),
        None => crate::read_private_key(path),
    }
}

/// `<manifest>.sig` beside the manifest.
fn beside(manifest: &Path) -> PathBuf {
    manifest.with_file_name(format!("{}.sig", path_name(manifest)))
}

fn run(name: &str, a: &Parsed, env: &mut Env) -> Result<i32, Error> {
    let path = |option: &str| a.get(option).map(PathBuf::from);
    if name == "key-statement" {
        let old = private_key(&path("--old-key").unwrap_or_default(), env)?;
        let new = public_key(a.get("--new-public-key").unwrap_or(""))?;
        let statement = crate::sign_key_statement(&old, &new)?;
        let out = path("--out").unwrap_or_default();
        if !write_new(&out, &statement, env.out)? {
            return Ok(1);
        }
        let _ = writeln!(
            env.out,
            "key statement: {} introduces {}",
            path_name(&out),
            base64::encode(&statement[..KEY_BYTES])
        );
        return Ok(0);
    }
    if name == "check-key-statement" {
        let statement = read(Path::new(&a.positionals[0]))?;
        let trusted = vec![public_key(a.get("--public-key").unwrap_or(""))?];
        return Ok(match crate::key_from_statement(&statement, &trusted) {
            None => {
                let _ = writeln!(env.out, "key statement: not signed by that key, or no statement");
                1
            }
            Some(key) => {
                let _ = writeln!(env.out, "key statement: introduces {}", base64::encode(&key));
                0
            }
        });
    }
    if name == "example" {
        let raw = crate::example();
        if let Some(out) = path("--out") {
            return Ok(if write_new(&out, &raw, env.out)? { 0 } else { 1 });
        }
        // the bytes as they are; a shell that re-encodes what it redirects (PowerShell's ">") still changes
        // them: --out is the way to get the file
        let _ = env.out.write_all(&raw);
        return Ok(0);
    }
    let given = a.every("--host");
    let hosts: Vec<&str> = if given.is_empty() {
        DEFAULT_HOSTS.to_vec()
    } else {
        given.iter().map(String::as_str).collect()
    };
    let truthy = |option: &str| a.get(option).filter(|v| !v.is_empty());
    let last_serial = args::int(a, "--last-serial", 0).unwrap_or(0);
    if name == "verify" {
        if last_serial < 0 {
            return Err(Error::Value("--last-serial is not below zero".into()));
        }
        let installed = truthy("--installed").is_some();
        if !installed && (truthy("--variant").is_some() || truthy("--kind").is_some() || truthy("--updater").is_some())
        {
            return Err(Error::Value(
                "--variant, --kind and --updater go with --installed".into(),
            ));
        }
        if installed && !(truthy("--variant").is_some() && truthy("--kind").is_some()) {
            return Err(Error::Value("--installed goes with --variant and --kind".into()));
        }
    }
    let manifest = PathBuf::from(&a.positionals[0]);
    let raw = read(&manifest)?;
    if name == "renew" {
        let valid_days = args::int(a, "--valid-days", crate::DEFAULT_VALID_DAYS).unwrap_or(0);
        let hosts = Hosts::new(&hosts)?;
        let made = crate::renew(&raw, env.now, &hosts, valid_days)?;
        if !write_new(&path("--out").unwrap_or_default(), &made, env.out)? {
            return Ok(1);
        }
        let _ = writeln!(
            env.out,
            "manifest: renewed, {}; sign it with --previous {}",
            summary(&crate::parse(&made, &hosts)?),
            path_name(&manifest)
        );
        return Ok(0);
    }
    if name == "validate" {
        let hosts = Hosts::new(&hosts)?;
        let _ = writeln!(env.out, "manifest: OK, {}", summary(&crate::parse(&raw, &hosts)?));
        return Ok(0);
    }
    if name == "sign" {
        let key = public_key(a.get("--public-key").unwrap_or(""))?;
        let hosts = Hosts::new(&hosts)?;
        let data = crate::parse(&raw, &hosts)?;
        if let Some(previous) = path("--previous") {
            let found = crate::succession_problems(&data, &crate::parse(&read(&previous)?, &hosts)?);
            if !found.is_empty() {
                return Err(Error::Manifest(found));
            }
        }
        let out = path("--out").unwrap_or_else(|| beside(&manifest));
        if out.exists() {
            let _ = writeln!(
                env.out,
                "manifest: {} exists; a file is never overwritten",
                path_text(&out)
            );
            return Ok(1);
        }
        let private = private_key(&path("--key").unwrap_or_default(), env)?;
        let signature = crate::sign(&raw, &private, &key, &hosts, env.now)?;
        if !write_new(&out, &signature, env.out)? {
            return Ok(1);
        }
        let _ = writeln!(env.out, "manifest: signed, {}", summary(&data));
        return Ok(0);
    }
    // verify
    let signature = read(&path("--signature").unwrap_or_else(|| beside(&manifest)))?;
    let key = public_key(a.get("--public-key").unwrap_or(""))?;
    let hosts = Hosts::new(&hosts)?;
    let data = match crate::verify(&raw, &signature, &key, &hosts) {
        Ok(data) => data,
        Err(Error::Signature(text)) => {
            let _ = writeln!(env.out, "manifest: REFUSED ({BAD_SIGNATURE}): {text}");
            return Ok(1);
        }
        Err(error) => return Err(error),
    };
    let now = match a.get("--now") {
        Some(text) => crate::parse_time(text).map_err(Error::Value)?,
        None => env.now,
    };
    let own_channel = data.get("channel").and_then(Value::as_str).unwrap_or("").to_string();
    let channel = truthy("--channel").map(str::to_string).unwrap_or(own_channel);
    if let Some(installed) = truthy("--installed") {
        let mut copy = crate::CopyState::new(
            &channel,
            installed,
            truthy("--updater").unwrap_or(installed),
            a.get("--variant").unwrap_or(""),
            a.get("--kind").unwrap_or(""),
            now,
        );
        copy.last_serial = last_serial;
        let decision = crate::decide(&data, &copy)?;
        let _ = writeln!(env.out, "manifest: {}: {}", decision.outcome, decision.detail);
        for (which, package) in [("full", &decision.full), ("delta", &decision.delta)] {
            if let Some(package) = package.as_ref().filter(|p| p.truthy()) {
                let url = package.get("url").and_then(Value::as_str).unwrap_or("");
                let size = package.get("size").and_then(Value::as_int).unwrap_or(0);
                let _ = writeln!(env.out, "manifest: {which} package {url} ({size} bytes)");
            }
        }
        return Ok(if [UPDATE, UP_TO_DATE].contains(&decision.outcome) {
            0
        } else {
            1
        });
    }
    if let Some((outcome, detail)) = crate::freshness(&data, &channel, last_serial, now, crate::CLOCK_SKEW_SECONDS)? {
        let _ = writeln!(env.out, "manifest: REFUSED ({outcome}): {detail}");
        return Ok(1);
    }
    let _ = writeln!(env.out, "manifest: the signature holds, {}", summary(&data));
    Ok(0)
}
