// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The parts of tools/release/adblock_resources.py (signed updates of Thoron adblock's scriptlets and stand-ins,
//! ROADMAP P5.23) that the resources check uses: a new Ed25519 key, a signed file of resources, and the check
//! of one, as the browser makes it. The file:
//!
//! ```text
//! thoron-adblock-resources 1
//! serial: <YYYYMMDDNN, higher than the copy in use>
//! signature: <base64 of the Ed25519 signature>
//! <an empty line>
//! <the resources, as the shipped file>
//! ```
//!
//! The signature is over the file without its signature line. (The release program itself is
//! thoron-adblock-resources, on the release signing branch.)

use base64::alphabet;
use base64::engine::general_purpose::{GeneralPurpose, GeneralPurposeConfig, STANDARD};
use base64::engine::DecodePaddingMode;
use base64::Engine;
use serde_json::Value;
use thoron_common::ed25519;
use thoron_qa::error::{Error, Result};
use thoron_qa::py;

pub const HEADER: &str = "thoron-adblock-resources 1";

/// `b64decode(text, validate=True)`: only the alphabet, the padding where it belongs.
const STRICT: GeneralPurpose = GeneralPurpose::new(
    &alphabet::STANDARD,
    GeneralPurposeConfig::new()
        .with_decode_allow_trailing_bits(true)
        .with_decode_padding_mode(DecodePaddingMode::RequireCanonical),
);

/// `SERIAL.match(serial)`: ten digits (a line end after them is allowed, as `$` allows one).
pub fn serial_ok(serial: &str) -> bool {
    let digits = serial.strip_suffix('\n').unwrap_or(serial);
    digits.len() == 10 && digits.bytes().all(|b| b.is_ascii_digit())
}

/// What the signature is over: the file without its signature line.
pub fn message(serial: &str, resources: &str) -> Vec<u8> {
    format!("{HEADER}\nserial: {serial}\n\n{resources}").into_bytes()
}

/// Refuses what is not a resource list as the build writes it (the browser refuses it too).
pub fn check_resources(text: &str) -> Result<()> {
    let items = py::loads(text)?;
    let list = match &items {
        Value::Array(list) if !list.is_empty() => list,
        _ => return Err(Error::Value("not a list of resources".into())),
    };
    for item in list {
        let ok = match item {
            Value::Object(map) => {
                py::truthy_of(map.get("name")) && map.contains_key("content") && map.contains_key("kind")
            }
            _ => false,
        };
        if !ok {
            let shown: String = py::str(item).chars().take(80).collect();
            return Err(Error::Value(format!("not a resource: {shown}")));
        }
        match item.get("content") {
            Some(Value::String(content)) => {
                STRICT.decode(content).map_err(|e| Error::Value(e.to_string()))?;
            }
            Some(other) => {
                return Err(Error::Value(format!(
                    "argument should be a bytes-like object or ASCII string, not '{}'",
                    crate::common::type_name(other)
                )))
            }
            None => {}
        }
    }
    Ok(())
}

/// The signed file of `resources` under `serial`.
pub fn sign(resources: &str, serial: &str, private_key: &[u8; 32]) -> Result<String> {
    if !serial_ok(serial) {
        return Err(Error::Value("the serial is ten digits: YYYYMMDDNN".into()));
    }
    check_resources(resources)?;
    let signature = STANDARD.encode(ed25519::sign(private_key, &message(serial, resources)));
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
    let raw = STRICT.decode(signature).ok()?;
    ed25519::verify(public_key, &message(serial, lines[4]), &raw).then(|| serial.to_string())
}

/// A new key: (private 32 bytes, public 32 bytes).
pub fn keygen() -> Result<([u8; 32], [u8; 32])> {
    let mut seed = [0u8; 32];
    thoron_qa::files::urandom(&mut seed)?;
    Ok((seed, ed25519::public_key(&seed)))
}
