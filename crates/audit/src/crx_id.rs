// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! Verify a CRX3 extension package: its declared ID, the IDs of its signing keys, and the RSA
//! signatures themselves (RSASSA-PKCS1-v1_5 / SHA-256, as Chromium's CRX3 format specifies).
//!
//! A CRX passes only if a signature by the key whose ID equals the declared ID verifies over the
//! package contents, and (with --expect) that ID is the one you expected, e.g. gorhill's uBlock Origin
//! GitHub key `fkgkibajhfbepljeaefdnfnegdcjomkh`. ECDSA proofs are reported but not verified here.
//! Bundled extensions are additionally pinned by SHA-256 in the build, and Chromium re-verifies the
//! signature at install time.
//! ```text
//!     thoron-audit crx-id FILE.crx [--expect EXTENSION_ID]
//! ```

use std::io::{Read, Write};
use std::path::Path;

use num_bigint::BigUint;
use thoron_common::sha256;

use crate::py::{open, os_error, PyError};

pub const USAGE: &str = "usage: thoron-audit crx-id FILE.crx [--expect EXTENSION_ID]";
pub const HELP: &str = "\
Verify a CRX3 extension package: its declared ID, the IDs of its signing keys, and the RSA
signatures themselves (RSASSA-PKCS1-v1_5 / SHA-256, as Chromium's CRX3 format specifies).

A CRX passes only if a signature by the key whose ID equals the declared ID verifies over the
package contents, and (with --expect) that ID is the one you expected, e.g. gorhill's uBlock Origin
GitHub key `fkgkibajhfbepljeaefdnfnegdcjomkh`. ECDSA proofs are reported but not verified here.
Bundled extensions are additionally pinned by SHA-256 in the build, and Chromium re-verifies the
signature at install time.
    thoron-audit crx-id FILE.crx [--expect EXTENSION_ID]
";

const ALPHABET: &[u8; 16] = b"abcdefghijklmnop";
const SIGNED_DATA_PREFIX: &[u8] = b"CRX3 SignedData\x00";
const SHA256_DIGEST_INFO: [u8; 19] = [
    0x30, 0x31, 0x30, 0x0d, 0x06, 0x09, 0x60, 0x86, 0x48, 0x01, 0x65, 0x03, 0x04, 0x02, 0x01, 0x05, 0x00, 0x04, 0x20,
];
const RSA_OID: [u8; 9] = [0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x01, 0x01];

/// Reading past the end of the data: Python's IndexError.
#[derive(Debug)]
struct OutOfRange;

fn index_error() -> PyError {
    PyError::new("IndexError", "index out of range")
}

/// A varint: its value (None past 64 bits, as no field number or length is that large) and its low 3 bits.
fn varint(buf: &[u8], mut i: usize) -> Result<(Option<u64>, u8, usize), OutOfRange> {
    let (mut value, mut shift, mut big) = (0u64, 0u32, false);
    let low = *buf.get(i).ok_or(OutOfRange)? & 7;
    loop {
        let byte = *buf.get(i).ok_or(OutOfRange)?;
        i += 1;
        let bits = u64::from(byte & 0x7F);
        if bits != 0 {
            if shift >= 64 || (bits << shift) >> shift != bits {
                big = true;
            } else {
                value |= bits << shift;
            }
        }
        shift = shift.saturating_add(7);
        if byte & 0x80 == 0 {
            return Ok(((!big).then_some(value), low, i));
        }
    }
}

/// A protobuf field: its number (None when past u64) and, for a length-delimited one, its bytes.
type Field<'a> = (Option<u64>, &'a [u8]);

enum FieldsError {
    Index,
    Wire(u8),
}

/// `_fields`: the length-delimited fields of a message (other wire types are skipped).
fn fields(buf: &[u8]) -> Result<Vec<Field<'_>>, FieldsError> {
    let mut found = Vec::new();
    let mut i = 0;
    while i < buf.len() {
        let (key, wire, next) = varint(buf, i).map_err(|_| FieldsError::Index)?;
        i = next;
        let number = key.map(|k| k >> 3);
        match wire {
            2 => {
                let (length, _, next) = varint(buf, i).map_err(|_| FieldsError::Index)?;
                let length = length.map_or(usize::MAX, |l| usize::try_from(l).unwrap_or(usize::MAX));
                let end = next.saturating_add(length);
                found.push((number, &buf[next.min(buf.len())..end.min(buf.len())]));
                i = end;
            }
            0 => {
                let (_, _, next) = varint(buf, i).map_err(|_| FieldsError::Index)?;
                i = next;
            }
            1 => i = i.saturating_add(8),
            5 => i = i.saturating_add(4),
            other => return Err(FieldsError::Wire(other)),
        }
    }
    Ok(found)
}

/// `_fields` where Python does not catch its errors.
fn fields_or_raise(buf: &[u8]) -> Result<Vec<Field<'_>>, PyError> {
    fields(buf).map_err(|e| match e {
        FieldsError::Index => index_error(),
        FieldsError::Wire(wire) => PyError::value(format!("unsupported protobuf wire type {wire}")),
    })
}

/// `dict(_fields(buf)).get(number)`: the last field with that number.
fn field(fields: &[Field<'_>], number: u64) -> Option<Vec<u8>> {
    fields
        .iter()
        .rev()
        .find(|(n, _)| *n == Some(number))
        .map(|(_, p)| p.to_vec())
}

fn to_id(digest: &[u8]) -> String {
    let mut id = String::new();
    for byte in digest.iter().take(16) {
        id.push(ALPHABET[usize::from(byte >> 4)] as char);
        id.push(ALPHABET[usize::from(byte & 15)] as char);
    }
    id
}

fn key_id(key: &[u8]) -> String {
    to_id(&sha256::digest(key))
}

/// The header's fields, the signed header data, and the archive.
struct Parsed<'a> {
    fields: Vec<Field<'a>>,
    signed: &'a [u8],
    archive: &'a [u8],
}

fn parse(data: &[u8]) -> Result<Parsed<'_>, PyError> {
    if data.len() < 12 || &data[..4] != b"Cr24" || u32::from_le_bytes(data[4..8].try_into().expect("4")) != 3 {
        return Err(PyError::value("not a CRX3 file"));
    }
    let header_len = u32::from_le_bytes(data[8..12].try_into().expect("4")) as usize;
    let end = 12usize.saturating_add(header_len).min(data.len());
    let header = &data[12..end];
    let fields = fields(header).map_err(|e| match e {
        FieldsError::Index => PyError::value("malformed CRX3 header: index out of range"),
        FieldsError::Wire(wire) => PyError::value(format!("unsupported protobuf wire type {wire}")),
    })?;
    let signed = fields
        .iter()
        .find(|(n, _)| *n == Some(10000))
        .map_or(&[][..], |(_, p)| p);
    Ok(Parsed {
        fields,
        signed,
        archive: &data[end..],
    })
}

/// The declared ID and the IDs of the proofs' keys.
pub fn crx_ids(data: &[u8]) -> Result<(String, Vec<String>), PyError> {
    let parsed = parse(data)?;
    let crx_id = if parsed.signed.is_empty() {
        None
    } else {
        field(&fields_or_raise(parsed.signed)?, 1)
    };
    let Some(crx_id) = crx_id.filter(|id| !id.is_empty()) else {
        return Err(PyError::value("CRX3 header has no declared crx_id"));
    };
    let mut derived = Vec::new();
    for (number, payload) in &parsed.fields {
        if matches!(number, Some(2 | 3)) {
            if let Some(key) = field(&fields_or_raise(payload)?, 1).filter(|k| !k.is_empty()) {
                derived.push(key_id(&key));
            }
        }
    }
    Ok((to_id(&crx_id), derived))
}

/// `_der`: (tag, contents, index after it).
fn der(buf: &[u8], mut i: usize) -> Result<(u8, &[u8], usize), OutOfRange> {
    let tag = *buf.get(i).ok_or(OutOfRange)?;
    let mut length = usize::from(*buf.get(i + 1).ok_or(OutOfRange)?);
    i += 2;
    if length & 0x80 != 0 {
        let count = length & 0x7F;
        let bytes = &buf[i.min(buf.len())..i.saturating_add(count).min(buf.len())];
        length = bytes
            .iter()
            .try_fold(0usize, |v, &b| {
                v.checked_mul(256).and_then(|v| v.checked_add(usize::from(b)))
            })
            .unwrap_or(usize::MAX);
        i = i.saturating_add(count);
    }
    let end = i.saturating_add(length);
    Ok((tag, &buf[i.min(buf.len())..end.min(buf.len())], end))
}

/// (modulus, exponent) of an RSA SubjectPublicKeyInfo; None where Python raises ValueError or IndexError.
fn rsa_public_key(spki: &[u8]) -> Option<(BigUint, BigUint)> {
    let (tag, body, _) = der(spki, 0).ok()?;
    if tag != 0x30 {
        return None;
    }
    let (_, algorithm, pos) = der(body, 0).ok()?;
    if !algorithm.windows(RSA_OID.len()).any(|w| w == RSA_OID) {
        return None;
    }
    let (tag, bitstring, _) = der(body, pos).ok()?;
    if tag != 0x03 || bitstring.first() != Some(&0) {
        return None;
    }
    let (_, rsa, _) = der(&bitstring[1..], 0).ok()?;
    let (_, modulus, pos) = der(rsa, 0).ok()?;
    let (_, exponent, _) = der(rsa, pos).ok()?;
    Some((BigUint::from_bytes_be(modulus), BigUint::from_bytes_be(exponent)))
}

fn rsa_pkcs1_sha256_ok(spki: &[u8], signature: &[u8], message: &[u8]) -> bool {
    let Some((n, e)) = rsa_public_key(spki) else {
        return false;
    };
    let k = n.bits().div_ceil(8) as usize;
    let s = BigUint::from_bytes_be(signature);
    if signature.len() != k || s >= n {
        return false;
    }
    let mut t = SHA256_DIGEST_INFO.to_vec();
    t.extend_from_slice(&sha256::digest(message));
    if k < t.len() + 11 {
        return false;
    }
    let mut expected = vec![0x00, 0x01];
    expected.extend(std::iter::repeat_n(0xFF, k - 3 - t.len()));
    expected.push(0x00);
    expected.extend_from_slice(&t);
    let m = s.modpow(&e, &n).to_bytes_be();
    let mut padded = vec![0u8; k - m.len().min(k)];
    padded.extend_from_slice(&m);
    padded == expected
}

/// (key-derived ID, signature valid) for every proof; ECDSA proofs report False (unverified).
pub fn verify_crx(data: &[u8]) -> Result<Vec<(String, bool)>, PyError> {
    let parsed = parse(data)?;
    let mut message = SIGNED_DATA_PREFIX.to_vec();
    message.extend_from_slice(&(parsed.signed.len() as u32).to_le_bytes());
    message.extend_from_slice(parsed.signed);
    message.extend_from_slice(parsed.archive);
    let mut results = Vec::new();
    for (number, payload) in &parsed.fields {
        if !matches!(number, Some(2 | 3)) {
            continue;
        }
        let proof = fields_or_raise(payload)?;
        let key = field(&proof, 1).unwrap_or_default();
        let signature = field(&proof, 2).unwrap_or_default();
        if key.is_empty() {
            continue;
        }
        let ok = *number == Some(2) && rsa_pkcs1_sha256_ok(&key, &signature, &message);
        results.push((key_id(&key), ok));
    }
    Ok(results)
}

fn run(path: &str, expect: Option<&str>, out: &mut dyn Write) -> Result<i32, PyError> {
    let mut data = Vec::new();
    open(Path::new(path), path)?
        .read_to_end(&mut data)
        .map_err(|e| os_error(&e, path))?;
    let (declared, _) = crx_ids(&data)?;
    let proofs = verify_crx(&data)?;
    let _ = writeln!(out, "declared ID: {declared}");
    for (key_id, ok) in &proofs {
        let _ = writeln!(
            out,
            "key {key_id}: signature {}{}",
            if *ok { "VALID" } else { "NOT VERIFIED" },
            if *key_id == declared { "  (declared key)" } else { "" }
        );
    }
    let genuine = proofs.iter().any(|(key_id, ok)| *key_id == declared && *ok);
    if let Some(expect) = expect {
        if declared != expect {
            let _ = writeln!(out, "RESULT: ID mismatch - expected {expect}");
            return Ok(1);
        }
    }
    let _ = writeln!(
        out,
        "{}",
        if genuine {
            "RESULT: signature by the declared key is valid"
        } else {
            "RESULT: NOT VERIFIED - do not trust"
        }
    );
    Ok(if genuine { 0 } else { 1 })
}

/// The tool: its arguments (`argv` without the program), output on `out`, errors on `err`; the exit status.
pub fn main(argv: &[String], out: &mut dyn Write, err: &mut dyn Write) -> i32 {
    if argv.len() == 1 && (argv[0] == "-h" || argv[0] == "--help") {
        // not in the Python (it took --help for a file name): the usage line, then its docstring
        let _ = write!(out, "{USAGE}\n\n{HELP}");
        return 0;
    }
    let mut argv = argv.to_vec();
    let mut expect = None;
    if let Some(i) = argv.iter().position(|a| a == "--expect") {
        if i + 1 >= argv.len() {
            let _ = writeln!(err, "{USAGE}");
            return 2;
        }
        expect = Some(argv[i + 1].clone());
        argv.drain(i..i + 2);
    }
    if argv.len() != 1 {
        let _ = writeln!(err, "{USAGE}");
        return 2;
    }
    match run(&argv[0], expect.as_deref(), out) {
        Ok(code) => code,
        Err(error) => {
            let _ = writeln!(err, "{error}");
            1
        }
    }
}
