// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The command line of `thoron-update-manifest`, with what it prints and its exit codes as the Python tool had
//! them: 0 done, 1 refused, 2 a mistake in what it was given.

use crate::python::{os_error, path_name, path_text};
use crate::{Error, Hosts, BAD_SIGNATURE, DEFAULT_HOSTS, KEY_BYTES, UPDATE, UP_TO_DATE};
use std::io::Write;
use std::path::{Path, PathBuf};
use thoron_common::base64;
use thoron_common::pyargs::{Command, Halt, Namespace, Opt, Parser};
use thoron_common::pyjson::Value;

/// The help's description: the Python tool's docstring, its command lines naming this program.
pub const DOC: &str = "\
The update manifest, schema 1: build, check, sign and verify (ROADMAP P3.1, P3.2).

A release publishes two files: update.json, which names the newest release of a channel and where its
packages are, and update.json.sig, the Ed25519 signature of exactly those bytes. The updater in the
browser and the small installer hold only the public key. The format, the order of the checks and the
reason for each are in docs/update/MANIFEST.md; this file is the reference the C++ updater follows.

    example   [--out <file>]                 a valid manifest with made-up packages
    validate  <manifest>                     every problem of a manifest; no signature involved
    sign      <manifest> --key <private key file> --public-key <base64>
              (--previous <the manifest before it> | --first) [--out <file>]
              [--halt --to <good manifest> | --halted <halted manifest>]
                                             writes <manifest>.sig; signs nothing a copy would refuse
                                             today, nothing that goes back from the manifest before it,
                                             and nothing with a key other than the one copies hold;
                                             --halt signs a halt, --halted the first release after one;
                                             both go with --previous
    renew     <manifest> --out <new manifest> [--valid-days 30]
                                             the same release in a new manifest: published now, a higher
                                             serial, a later expires; the release and its packages as they
                                             were (sign it then with --previous <manifest>), so a channel
                                             with no new release is not left with an expired manifest
    verify    <manifest> --public-key <base64> [--signature <file>] [--now <time>]
              [--installed <build version> --variant win-x64-avx2 --kind installed]
                                             the signature first, then the manifest, then its dates;
                                             with --installed, what that copy of Thoron does with it
    halt      <manifest> --to <good manifest> --out <new manifest> [--valid-days 30]
                                             stops a bad release: the release of <good manifest> in a new
                                             manifest after <manifest>, to sign with --halt (ROADMAP P3.29)
    vectors   [--repo .] [--out <file> | --check [--patch <patch>]]
                                             the test vectors of the C++ updater (manifest_test_vectors.h);
                                             --check compares them with the header the overlay patch adds
    client-test-data [--repo .] [--out <file> | --check [--patch <patch>]]
                                             the release the browser's update tests serve
                                             (update_client_test_data.h); --check compares it with the
                                             header the overlay patch adds

validate, sign, renew, halt and verify take --host (repeatable): the hosts packages may be downloaded
from (default github.com). The private key is the release key (ROADMAP P2.11): 32 bytes in base64, in a file that never
enters the repository, the build tree or a log. This tool makes no keys and never overwrites a file.

    thoron-update-manifest sign update.json --key <private key file> --public-key <base64>
        --previous <last update.json>
    thoron-update-manifest verify update.json --public-key <base64>
";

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
pub fn command<'a>(argv: &'a [String], commands: &[&str]) -> Result<(String, &'a [String]), Halt> {
    match argv.first() {
        None => Err(Halt::Error("the following arguments are required: command".into())),
        Some(first) if first == "-h" || first == "--help" => Err(Halt::Help),
        Some(first) if commands.contains(&first.as_str()) => Ok((first.clone(), &argv[1..])),
        Some(first) => {
            let listed: Vec<String> = commands.iter().map(|c| format!("'{c}'")).collect();
            Err(Halt::Error(format!(
                "argument command: invalid choice: '{first}' (choose from {})",
                listed.join(", ")
            )))
        }
    }
}

/// The commands with their help lines, in the order the Python tool added them; then vectors and
/// client-test-data, which the Python tool did not have (a script of its own made each header).
const COMMAND_HELP: [(&str, &str); 10] = [
    ("example", "print a valid manifest with made-up packages"),
    ("validate", "list every problem of a manifest"),
    ("sign", "write the detached signature of a valid manifest"),
    (
        "renew",
        "the same release in a new manifest with later dates, ready to sign",
    ),
    (
        "key-statement",
        "write a key statement: the old key signs the new public key (P4.7)",
    ),
    (
        "check-key-statement",
        "say which key a statement introduces under a trusted key",
    ),
    ("verify", "check the signature, the manifest and its dates"),
    (
        "vectors",
        "write the test vectors of the C++ updater, or check the ones in the patch",
    ),
    (
        "client-test-data",
        "write the release the browser's update tests serve, or check the one in the patch",
    ),
    (
        "halt",
        "stop a bad release: the last good one, ready to sign with sign --halt",
    ),
];

/// The arguments of a command, in the order the Python tool added them (the manifest and --host last).
fn options(command: &str) -> Vec<Opt> {
    let host = Opt::append("--host").help("a host packages may come from (default: github.com)");
    let manifest = Opt::positional("manifest");
    let required = |name: &'static str, help: &'static str| Opt::value(name).required().help(help);
    match command {
        "example" => vec![Opt::value("--out").help("write it to a new file, byte for byte")],
        "validate" => vec![manifest, host],
        "sign" => vec![
            required("--key", "the private key file (base64 of 32 bytes)"),
            required(
                "--public-key",
                "the public key copies of Thoron hold, base64 of 32 bytes: the private key must be its other half",
            ),
            Opt::value("--previous").help("the manifest this one replaces: it must not go back"),
            Opt::flag("--first").help("the channel has no manifest yet"),
            Opt::flag("--halt").help("the manifest is a halt (made by halt): it goes back from --previous"),
            Opt::value("--to").help("with --halt: the good release's manifest, which the halt must name as it is"),
            Opt::value("--halted").help(
                "the manifest of a halted release: the first release after a halt must be above it, and --previous \
                 must be its halt",
            ),
            Opt::value("--out").help("the signature file (default: <manifest>.sig)"),
            manifest,
            host,
        ],
        "renew" => vec![
            required("--out", "the new manifest (never overwritten)"),
            Opt::value("--valid-days")
                .int()
                .default("30")
                .help("days until it expires"),
            manifest,
            host,
        ],
        "halt" => vec![
            required("--to", "the manifest the last good release was published with"),
            required("--out", "the new manifest (never overwritten)"),
            Opt::value("--valid-days")
                .int()
                .default("30")
                .help("days until it expires"),
            manifest,
            host,
        ],
        "key-statement" => vec![
            required("--old-key", "the old private key file (base64 of 32 bytes)"),
            required("--new-public-key", "the new public key, base64 of 32 bytes"),
            required("--out", "the statement to write: update.key of a release"),
        ],
        "check-key-statement" => vec![
            Opt::positional("statement"),
            required("--public-key", "the trusted public key, base64 of 32 bytes"),
        ],
        "vectors" => vec![
            Opt::value("--repo")
                .default(".")
                .help("Thoron's repository: docs/update/MANIFEST.md and the patch are read from it"),
            Opt::value("--out").help("write the header to a new file (default: the output)"),
            Opt::flag("--check")
                .help("write nothing: compare with the header in the patch (or --out); exit 1 when it differs"),
            Opt::value("--patch")
                .help("the patch that adds the header (default: source/overlay/other/ks-native-adblock-hook.patch)"),
        ],
        "client-test-data" => vec![
            Opt::value("--repo")
                .default(".")
                .help("Thoron's repository: the patch is read from it"),
            Opt::value("--out").help("write the header to a new file (default: the output)"),
            Opt::flag("--check")
                .help("write nothing: compare with the header in the patch (or --out); exit 1 when it differs"),
            Opt::value("--patch")
                .help("the patch that adds the header (default: source/overlay/other/ks-native-adblock-hook.patch)"),
        ],
        _ => vec![
            required("--public-key", "the public key, base64 of 32 bytes"),
            Opt::value("--signature").help("the signature file (default: <manifest>.sig)"),
            Opt::value("--now").help("the clock to check the dates against, like 2026-12-02T00:00:00Z"),
            Opt::value("--channel").help("the channel the copy follows (default: the manifest's own)"),
            Opt::value("--last-serial")
                .int()
                .default("0")
                .help("the highest serial the copy has accepted"),
            Opt::value("--installed").help("the installed build version: show what that copy would do"),
            Opt::value("--updater").help("the updater's build version (default: the installed version)"),
            Opt::value("--variant").choices(&crate::VARIANTS),
            Opt::value("--kind").choices(&crate::KINDS),
            manifest,
            host,
        ],
    }
}

/// The program's command line, as the Python tool's argparse read it: a required command, then its arguments.
pub fn parser() -> Parser {
    let prog = "thoron-update-manifest";
    let commands = COMMAND_HELP
        .iter()
        .map(|(name, help)| {
            let mut command = Command::new(prog, name, help, options(name));
            if *name == "sign" {
                command.parser = command.parser.exclusive(&["--previous", "--first"], true);
            }
            command
        })
        .collect();
    Parser::new(prog, DOC, Vec::new()).commands(Some("command"), true, commands)
}

/// Runs the program; the exit code.
pub fn main_with(argv: &[String], env: &mut Env) -> i32 {
    let parsed = match parser().parse(argv) {
        Ok(parsed) => parsed,
        Err(stop) => return stop.write(env.out, env.err),
    };
    let name = parsed.get("command").unwrap_or_default().to_string();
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

/// `now + days * 86400` in decimal, for a number of days (an int as Python reads it, the command line already
/// checked it) that no i64 holds: Python's int has no limit.
pub fn wide_seconds(days: &str, now: i64) -> String {
    let text = thoron_common::python::strip(days);
    let (negative, digits) = match text.chars().next() {
        Some('-') => (true, &text[1..]),
        Some('+') => (false, &text[1..]),
        _ => (false, text),
    };
    // little-endian decimal digits of |days| * 86400
    let mut wide: Vec<u32> = digits
        .chars()
        .filter_map(thoron_common::python::digit)
        .collect::<Vec<u32>>()
        .into_iter()
        .rev()
        .collect();
    let mut carry = 0u64;
    for digit in wide.iter_mut() {
        let value = u64::from(*digit) * 86400 + carry;
        *digit = (value % 10) as u32;
        carry = value / 10;
    }
    while carry > 0 {
        wide.push((carry % 10) as u32);
        carry /= 10;
    }
    // then now added (days >= 0) or taken away from |days| * 86400 (days < 0: the result is below zero)
    let mut step = i128::from(now.unsigned_abs()) * if negative == (now < 0) { 1 } else { -1 };
    for digit in wide.iter_mut() {
        let value = i128::from(*digit) + step.rem_euclid(10);
        step = step.div_euclid(10) + value.div_euclid(10);
        *digit = value.rem_euclid(10) as u32;
    }
    while step > 0 {
        wide.push((step % 10) as u32);
        step /= 10;
    }
    while wide.len() > 1 && wide.last() == Some(&0) {
        wide.pop();
    }
    let number: String = wide.iter().rev().map(|d| char::from(b'0' + *d as u8)).collect();
    if negative && number != "0" {
        format!("-{number}")
    } else {
        number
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

/// The test vectors, made from the spec the repository holds.
fn vectors(a: &Namespace, env: &mut Env) -> Result<i32, Error> {
    use crate::vectors::{header, HEADER_NAME, HEADER_PATH, SPEC};
    let repo = PathBuf::from(a.get("--repo").unwrap_or("."));
    let spec = read(&repo.join(SPEC))?;
    let made = header(&String::from_utf8_lossy(&spec));
    header_command("vectors", made, HEADER_NAME, HEADER_PATH, a, env)
}

/// A header the C++ tests read (`name`, at `path` in the Chromium tree): written to the output or a new file, or
/// with --check compared with the header in the patch (or in the --out file). `label` starts each line it says.
fn header_command(
    label: &str,
    made: Result<Vec<u8>, String>,
    name: &str,
    path: &str,
    a: &Namespace,
    env: &mut Env,
) -> Result<i32, Error> {
    use crate::vectors::{first_difference, from_patch, PATCH};
    let repo = PathBuf::from(a.get("--repo").unwrap_or("."));
    let made = match made {
        Ok(made) => made,
        Err(text) => {
            let _ = writeln!(env.err, "{label}: {text}");
            return Ok(1);
        }
    };
    let out = a.get("--out").map(PathBuf::from);
    if !a.flag("--check") {
        let Some(out) = out else {
            let _ = env.out.write_all(&made);
            return Ok(0);
        };
        if out.exists() {
            let _ = writeln!(
                env.err,
                "{label}: {} exists; a file is never overwritten",
                path_text(&out)
            );
            return Ok(1);
        }
        if !write_new(&out, &made, env.err)? {
            return Ok(1);
        }
        let _ = writeln!(env.out, "{label}: wrote {} bytes to {}", made.len(), path_name(&out));
        return Ok(0);
    }
    if out.is_some() && a.get("--patch").is_some() {
        let _ = writeln!(
            env.err,
            "{label}: --check compares with --out or with --patch, not both"
        );
        return Ok(1);
    }
    let (place, found) = match out {
        Some(out) => (path_name(&out), Ok(read(&out)?)),
        None => {
            let patch = a.get("--patch").map(PathBuf::from).unwrap_or_else(|| repo.join(PATCH));
            (
                format!("{name} in {}", path_name(&patch)),
                from_patch(&read(&patch)?, path),
            )
        }
    };
    let found = match found {
        Ok(found) => found,
        Err(text) => {
            let _ = writeln!(env.err, "{label}: {text}");
            return Ok(1);
        }
    };
    match first_difference(&made, &found) {
        None => {
            let _ = writeln!(env.out, "{label}: {place} is what the reference gives");
            Ok(0)
        }
        Some((line, made, found)) => {
            let cut = |text: &str| text.trim().chars().take(120).collect::<String>();
            let _ = writeln!(
                env.out,
                "{label}: {place} is NOT what the reference gives: line {line} differs\n  made:  {}\n  found: {}",
                cut(&made),
                cut(&found)
            );
            Ok(1)
        }
    }
}

fn run(name: &str, a: &Namespace, env: &mut Env) -> Result<i32, Error> {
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
        let statement = read(Path::new(&a.get("statement").unwrap_or("")))?;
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
    if name == "vectors" {
        return vectors(a, env);
    }
    if name == "client-test-data" {
        use crate::client_data::{header, HEADER_NAME, HEADER_PATH};
        return header_command("client-test-data", header(), HEADER_NAME, HEADER_PATH, a, env);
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
    let given = a.list("--host");
    let hosts: Vec<&str> = if given.is_empty() {
        DEFAULT_HOSTS.to_vec()
    } else {
        given.iter().map(String::as_str).collect()
    };
    let truthy = |option: &str| a.get(option).filter(|v| !v.is_empty());
    let last_serial = a.int("--last-serial").unwrap_or(0);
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
    let manifest = PathBuf::from(a.get("manifest").unwrap_or(""));
    let raw = read(&manifest)?;
    if name == "renew" {
        let hosts = Hosts::new(&hosts)?;
        let days_text = a.get("--valid-days").unwrap_or("30");
        let valid_days = match thoron_common::python::int(days_text).map(i64::try_from) {
            Some(Ok(days)) => days,
            _ => {
                // more days than an i64 holds: Python's int still names the second it cannot write as a date
                crate::parse(&raw, &hosts)?;
                return Err(Error::Manifest(vec![format!(
                    "published: {} seconds since 1970 is not a date",
                    wide_seconds(days_text, env.now)
                )]));
            }
        };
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
    if name == "halt" {
        let hosts = Hosts::new(&hosts)?;
        let valid_days = thoron_common::python::int(a.get("--valid-days").unwrap_or("30"))
            .and_then(|days| i64::try_from(days).ok())
            .filter(|days| (1..=366).contains(days))
            .ok_or_else(|| Error::Value("--valid-days is a number of days from 1 to 366".into()))?;
        let good = read(&path("--to").unwrap_or_default())?;
        let made = crate::halt(&raw, &good, env.now, &hosts, valid_days)?;
        if !write_new(&path("--out").unwrap_or_default(), &made, env.out)? {
            return Ok(1);
        }
        let _ = writeln!(
            env.out,
            "manifest: a halt, {}; sign it with --halt --previous {}",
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
        if a.flag("--halt") && (path("--previous").is_none() || path("--to").is_none()) {
            return Err(Error::Value(
                "--halt goes with --previous, the manifest the halt follows, and --to, the good release's".into(),
            ));
        }
        if !a.flag("--halt") && path("--to").is_some() {
            return Err(Error::Value("--to goes with --halt".into()));
        }
        if a.flag("--halt") && path("--halted").is_some() {
            return Err(Error::Value(
                "--halted goes with a release after a halt, not with --halt".into(),
            ));
        }
        if path("--halted").is_some() && path("--previous").is_none() {
            return Err(Error::Value(
                "--halted goes with --previous, the halt this release follows: a channel's first manifest follows none"
                    .into(),
            ));
        }
        if let Some(good) = path("--to") {
            let found = crate::same_release_problems(&data, &crate::parse(&read(&good)?, &hosts)?);
            if !found.is_empty() {
                return Err(Error::Manifest(found));
            }
        }
        let halted = match path("--halted") {
            Some(halted) => Some(crate::parse(&read(&halted)?, &hosts)?),
            None => None,
        };
        if let Some(halted) = &halted {
            let found = crate::after_halt_problems(&data, halted);
            if !found.is_empty() {
                return Err(Error::Manifest(found));
            }
        }
        if let Some(previous) = path("--previous") {
            let previous = crate::parse(&read(&previous)?, &hosts)?;
            // a halt has the content of the release it went back to, so only the manifest it replaced shows it to
            // be one: without this, that release's own manifest, given by mistake, would pass for the halt
            let no_halt: Vec<String> = halted
                .iter()
                .flat_map(|halted| crate::halt_problems(&previous, halted))
                .map(|problem| format!("--previous is not a halt of the manifest --halted names: {problem}"))
                .collect();
            if !no_halt.is_empty() {
                return Err(Error::Manifest(no_halt));
            }
            let found = if a.flag("--halt") {
                crate::halt_problems(&data, &previous)
            } else {
                crate::succession_problems(&data, &previous)
            };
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
