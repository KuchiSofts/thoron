// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! Signed updates of Thoron adblock's scriptlets and stand-ins between releases (ROADMAP P5.23).
//!
//! The browser ships uBlock Origin's scriptlets and stand-ins (thoron_adblock_resources.json). A newer copy can
//! reach it between releases as one text file, signed with Thoron's Ed25519 key:
//!
//! ```text
//! thoron-adblock-resources 1
//! serial: <YYYYMMDDNN, higher than the copy in use>
//! signature: <base64 of the Ed25519 signature>
//! <an empty line>
//! <the resources, as the shipped file>
//! ```
//!
//! The signature is over the file without its signature line. The browser takes a copy in only when the
//! signature holds and the serial is higher than the one in use, and checks it again each time it reads it
//! (components/thoron_adblock/list_store.cc). The browser holds only the public key; the private key never enters
//! the repository, the build machine's tree or any log. The signatures are byte for byte the ones
//! tools/release/adblock_resources.py makes.

use std::io::Write;
use std::path::Path;
use thoron_common::{ed25519, random};
use thoron_update_manifest::json::{self, Value};
use thoron_update_manifest::{base64, python};

pub const HEADER: &str = "thoron-adblock-resources 1";

/// Why something was refused: the Python exception the tool raised, by its name.
#[derive(Clone, Debug, PartialEq)]
pub struct Error {
    /// `ValueError`, `TypeError`, `json.decoder.JSONDecodeError`, `binascii.Error`, `FileNotFoundError`...
    pub kind: &'static str,
    pub text: String,
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.kind, self.text)
    }
}

impl std::error::Error for Error {}

fn value_error(text: impl Into<String>) -> Error {
    Error {
        kind: "ValueError",
        text: text.into(),
    }
}

fn os_error(error: &std::io::Error, path: &Path) -> Error {
    let kind = match error.kind() {
        std::io::ErrorKind::NotFound => "FileNotFoundError",
        std::io::ErrorKind::PermissionDenied => "PermissionError",
        std::io::ErrorKind::AlreadyExists => "FileExistsError",
        std::io::ErrorKind::IsADirectory => "IsADirectoryError",
        _ => "OSError",
    };
    Error {
        kind,
        text: python::os_error(error, path),
    }
}

/// A serial: ten digits, YYYYMMDDNN (`SERIAL.match(serial)`: a line end after them is allowed, as `$` allows one).
pub fn serial_ok(serial: &str) -> bool {
    let digits = serial.strip_suffix('\n').unwrap_or(serial);
    digits.len() == 10 && digits.bytes().all(|c| c.is_ascii_digit())
}

/// What the signature is over: the file without its signature line.
pub fn message(serial: &str, resources: &str) -> Vec<u8> {
    format!("{HEADER}\nserial: {serial}\n\n{resources}").into_bytes()
}

/// The name Python gives the type of a value as JSON reads it.
fn type_name(value: &Value) -> &'static str {
    match value {
        Value::Null => "NoneType",
        Value::Bool(_) => "bool",
        Value::Int(_) => "int",
        Value::Float(_) => "float",
        Value::Str(_) => "str",
        Value::List(_) => "list",
        Value::Map(_) => "dict",
    }
}

/// Refuses what is not a resource list as the build writes it (the browser refuses it too).
pub fn check_resources(text: &str) -> Result<(), Error> {
    let items = match json::loads(text, json::Strict::default()) {
        Ok(items) => items,
        Err(json::ReadError::NotJson(message)) => {
            let kind = if message.starts_with("maximum recursion") {
                "RecursionError"
            } else if message.starts_with("Exceeds the limit") {
                "ValueError"
            } else {
                "json.decoder.JSONDecodeError"
            };
            return Err(Error { kind, text: message });
        }
        Err(other) => return Err(value_error(format!("{other:?}"))),
    };
    let list = match &items {
        Value::List(list) if !list.is_empty() => list,
        _ => return Err(value_error("not a list of resources")),
    };
    for item in list {
        let resource = item.is_map()
            && item.get("name").is_some_and(Value::truthy)
            && item.get("content").is_some()
            && item.get("kind").is_some();
        if !resource {
            let shown: String = json::repr(item).chars().take(80).collect();
            return Err(value_error(format!("not a resource: {shown}")));
        }
        match item.get("content") {
            Some(Value::Str(content)) => {
                let text = content.as_str().unwrap_or("\u{fffd}");
                base64::decode_text(text, true).map_err(|text| Error {
                    kind: if text.starts_with("string argument") {
                        "ValueError"
                    } else {
                        "binascii.Error"
                    },
                    text,
                })?;
            }
            Some(other) => {
                return Err(Error {
                    kind: "TypeError",
                    text: format!(
                        "argument should be a bytes-like object or ASCII string, not '{}'",
                        type_name(other)
                    ),
                })
            }
            None => {}
        }
    }
    Ok(())
}

/// The signed file of `resources` under `serial`.
pub fn sign(resources: &str, serial: &str, private_key: &[u8]) -> Result<String, Error> {
    if !serial_ok(serial) {
        return Err(value_error("the serial is ten digits: YYYYMMDDNN"));
    }
    check_resources(resources)?;
    let Ok(seed) = <&[u8; 32]>::try_from(private_key) else {
        return Err(value_error("An Ed25519 private key is 32 bytes long"));
    };
    let signature = base64::encode(&ed25519::sign(seed, &message(serial, resources)));
    Ok(format!(
        "{HEADER}\nserial: {serial}\nsignature: {signature}\n\n{resources}"
    ))
}

/// The serial of a signed file whose signature holds, else None (as the browser decides).
pub fn verify(text: &str, public_key: &[u8]) -> Option<String> {
    let lines: Vec<&str> = text.splitn(5, '\n').collect();
    if lines.len() != 5 || lines[0] != HEADER || !lines[3].is_empty() {
        return None;
    }
    let serial = lines[1].strip_prefix("serial: ")?;
    let signature = lines[2].strip_prefix("signature: ")?;
    if !serial_ok(serial) {
        return None;
    }
    let raw = base64::decode_text(signature, true).ok()?;
    ed25519::verify(public_key, &message(serial, lines[4]), &raw).then(|| serial.to_string())
}

/// A new key: (private 32 bytes, public 32 bytes).
pub fn keygen() -> std::io::Result<([u8; 32], [u8; 32])> {
    let mut seed = [0u8; 32];
    random::fill(&mut seed)?;
    let public = ed25519::public_key(&seed);
    Ok((seed, public))
}

/// The public key as a C++ array: `{0x00, 0xff}`.
pub fn cpp_array(public: &[u8]) -> String {
    let bytes: Vec<String> = public.iter().map(|b| format!("0x{b:02x}")).collect();
    format!("{{{}}}", bytes.join(", "))
}

/// A text file as Python's `read_text(encoding="utf-8")` reads it: its line ends made LF.
pub fn read_text(path: &Path) -> Result<String, Error> {
    let raw = std::fs::read(path).map_err(|error| os_error(&error, path))?;
    let text = String::from_utf8(raw).map_err(|error| {
        let at = error.utf8_error().valid_up_to();
        let byte = error.as_bytes()[at];
        Error {
            kind: "UnicodeDecodeError",
            text: format!("'utf-8' codec can't decode byte 0x{byte:02x} in position {at}: invalid start byte"),
        }
    })?;
    Ok(text.replace("\r\n", "\n").replace('\r', "\n"))
}

pub const USAGE: &str = "\
Signed updates of Thoron adblock's scriptlets and stand-ins between releases (ROADMAP P5.23).

The browser ships uBlock Origin's scriptlets and stand-ins (thoron_adblock_resources.json). A newer copy can
reach it between releases as one text file, signed with Thoron's Ed25519 key:

    thoron-adblock-resources 1
    serial: <YYYYMMDDNN, higher than the copy in use>
    signature: <base64 of the Ed25519 signature>
    <an empty line>
    <the resources, as the shipped file>

The signature is over the file without its signature line. The browser takes a copy in only when the
signature holds and the serial is higher than the one in use, and checks it again each time it reads it
(components/thoron_adblock/list_store.cc). The browser holds only the public key; the private key never
enters the repository, the build machine's tree or any log.

    keygen  --out <private key file>       a new key (the key ceremony, ROADMAP P2.11): the private key is
                                           written to the file (offline, kept as the release key is), the
                                           public key is printed in base64, for GN's
                                           thoron_adblock_resources_public_key (release builds)
    sign    --resources <json> --serial N --key <private key file> --out <file>
    verify  <file> --public-key <base64>   prints the serial when the signature holds

With a release, thoron-release release prepare --adblock-key signs the resources of the build it packages.

    thoron-adblock-resources sign --resources thoron_adblock_resources.json
        --serial 2026120100 --key <private key file> --out thoron_adblock_resources.signed";

/// Runs the program; the exit code. An error the Python tool did not catch ends it as Python ended: its type and
/// message on stderr, and 1.
pub fn main_with(argv: &[String], out: &mut dyn Write, err: &mut dyn Write) -> i32 {
    use thoron_update_manifest::args::{self, value, ArgError};
    let commands = ["keygen", "sign", "verify"];
    let read = thoron_update_manifest::cli::command(argv, &commands).and_then(|(name, rest)| {
        let parsed = match name.as_str() {
            "keygen" => {
                let parsed = args::parse(rest, &[value("--out")], &[])?;
                args::require(&parsed, &["--out"])?;
                parsed
            }
            "sign" => {
                let options = [value("--resources"), value("--serial"), value("--key"), value("--out")];
                let parsed = args::parse(rest, &options, &[])?;
                args::require(&parsed, &["--resources", "--serial", "--key", "--out"])?;
                parsed
            }
            _ => {
                let parsed = args::parse(rest, &[value("--public-key")], &["file"])?;
                args::require(&parsed, &["--public-key"])?;
                parsed
            }
        };
        Ok((name, parsed))
    });
    let (name, a) = match read {
        Ok(found) => found,
        Err(ArgError::Help) => {
            let _ = writeln!(out, "{USAGE}");
            return 0;
        }
        Err(ArgError::Usage(message)) => {
            let _ = writeln!(
                err,
                "usage: thoron-adblock-resources {{keygen,sign,verify}} ...\nthoron-adblock-resources: error: {message}"
            );
            return 2;
        }
    };
    match run(&name, &a, out) {
        Ok(code) => code,
        Err(error) => {
            let _ = writeln!(err, "{error}");
            1
        }
    }
}

fn run(name: &str, a: &thoron_update_manifest::args::Parsed, out: &mut dyn Write) -> Result<i32, Error> {
    let path = |option: &str| std::path::PathBuf::from(a.get(option).unwrap_or(""));
    let shown = |p: &Path| python::path_text(p);
    let b64 = |text: &[u8]| {
        base64::decode(text, true).map_err(|text| Error {
            kind: "binascii.Error",
            text,
        })
    };
    if name == "keygen" {
        let file = path("--out");
        if file.exists() {
            let _ = writeln!(out, "{} exists: a key is never overwritten", shown(&file));
            return Ok(1);
        }
        let (private, public) = keygen().map_err(|error| os_error(&error, &file))?;
        let mut written = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&file)
            .map_err(|error| os_error(&error, &file))?;
        written
            .write_all(format!("{}\n", base64::encode(&private)).as_bytes())
            .map_err(|error| os_error(&error, &file))?;
        let _ = writeln!(out, "public key (base64): {}", base64::encode(&public));
        return Ok(0);
    }
    if name == "sign" {
        let key_file = path("--key");
        let raw = std::fs::read(&key_file).map_err(|error| os_error(&error, &key_file))?;
        let private = b64(python::strip_bytes(&raw))?;
        let resources = read_text(&path("--resources"))?;
        let serial = a.get("--serial").unwrap_or("");
        let signed = sign(&resources, serial, &private)?;
        let file = path("--out");
        std::fs::write(&file, signed.as_bytes()).map_err(|error| os_error(&error, &file))?;
        let _ = writeln!(out, "signed {} (serial {serial})", shown(&file));
        return Ok(0);
    }
    let text = read_text(Path::new(&a.positionals[0]))?;
    let key_text = a.get("--public-key").unwrap_or("");
    let key = base64::decode_text(key_text, true).map_err(|text| Error {
        kind: if text.starts_with("string argument") {
            "ValueError"
        } else {
            "binascii.Error"
        },
        text,
    })?;
    Ok(match verify(&text, &key) {
        Some(serial) => {
            let _ = writeln!(out, "the signature holds, serial {serial}");
            0
        }
        None => {
            let _ = writeln!(out, "REFUSED: the signature does not hold");
            1
        }
    })
}

#[cfg(test)]
mod tests;
