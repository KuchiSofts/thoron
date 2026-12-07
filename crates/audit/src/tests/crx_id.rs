// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The tests of `thoron-audit crx-id`, ported from the Python tool's.

use std::fs;

use num_bigint::BigUint;
use thoron_common::sha256;

use super::gitfixture::{remove_tree, temp_dir};
use crate::crx_id;

fn varint(mut n: u64) -> Vec<u8> {
    let mut out = Vec::new();
    loop {
        let b = (n & 0x7F) as u8;
        n >>= 7;
        out.push(b | if n != 0 { 0x80 } else { 0 });
        if n == 0 {
            return out;
        }
    }
}

fn field(num: u64, payload: &[u8]) -> Vec<u8> {
    let mut out = varint((num << 3) | 2);
    out.extend(varint(payload.len() as u64));
    out.extend_from_slice(payload);
    out
}

fn crx(header: &[u8], archive: &[u8]) -> Vec<u8> {
    let mut data = b"Cr24".to_vec();
    data.extend(3u32.to_le_bytes());
    data.extend((header.len() as u32).to_le_bytes());
    data.extend_from_slice(header);
    data.extend_from_slice(archive);
    data
}

fn id_of(digest: &[u8]) -> String {
    let hex: String = digest.iter().map(|b| format!("{b:02x}")).collect();
    hex.chars()
        .take(32)
        .map(|c| "abcdefghijklmnop".as_bytes()[c.to_digit(16).unwrap() as usize] as char)
        .collect()
}

#[test]
fn test_ids_from_handmade_crx3() {
    let key = [b'K'; 32];
    let digest = sha256::digest(&key);
    let mut proof = field(1, &key);
    proof.extend(field(2, b"sig"));
    let signed = field(1, &digest[..16]);
    let mut hdr = field(2, &proof);
    hdr.extend(field(10000, &signed));
    let data = crx(&hdr, b"");
    let expected = id_of(&digest);
    let (declared, derived) = crx_id::crx_ids(&data).unwrap();
    assert_eq!(declared, expected);
    assert_eq!(derived, [expected]);
}

#[test]
fn test_rejects_non_crx() {
    assert_eq!(crx_id::crx_ids(b"PK\x03\x04").unwrap_err().kind, "ValueError");
}

// --- review I7: real RSA signature verification ------------------------------------------
#[test]
fn test_valid_rsa_signature_verifies() {
    let (data, ext_id) = signed_crx(b"PK\x03\x04 archive bytes", 1);
    assert_eq!(crx_id::verify_crx(&data).unwrap(), [(ext_id, true)]);
}

#[test]
fn test_tampered_archive_fails_verification() {
    let (data, ext_id) = signed_crx(b"PK\x03\x04 archive bytes", 2);
    let mut tampered = data.clone();
    *tampered.last_mut().unwrap() ^= 1;
    assert_eq!(crx_id::verify_crx(&tampered).unwrap(), [(ext_id, false)]);
}

#[test]
fn test_forged_signature_with_real_key_fails() {
    let key = [b'K'; 32];
    let mut proof = field(1, &key);
    proof.extend(field(2, b"sig"));
    let mut hdr = field(2, &proof);
    hdr.extend(field(10000, &field(1, &sha256::digest(&key)[..16])));
    let data = crx(&hdr, b"");
    assert!(!crx_id::verify_crx(&data).unwrap().iter().any(|(_, ok)| *ok));
}

#[test]
fn test_main_requires_valid_signature_and_expected_id() {
    let (data, ext_id) = signed_crx(b"archive", 3);
    let tmp = temp_dir();
    let path = tmp.join("x.crx");
    fs::write(&path, data).unwrap();
    let path = path.to_string_lossy().into_owned();
    let run = |args: &[&str]| {
        let argv: Vec<String> = args.iter().map(|a| a.to_string()).collect();
        crx_id::main(&argv, &mut Vec::new(), &mut Vec::new())
    };
    let ok = run(&[&path, "--expect", &ext_id]);
    let other = run(&[&path, "--expect", &"a".repeat(32)]);
    remove_tree(&tmp);
    assert_eq!(ok, 0);
    assert_eq!(other, 1);
}

// --- test helpers: tiny RSA (512-bit, test-only) and DER/CRX3 builders -------------------------

/// A small deterministic random source (xorshift64*), enough for test keys.
struct Random(u64);

impl Random {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    fn bits(&mut self, bits: usize) -> BigUint {
        let bytes: Vec<u8> = (0..bits.div_ceil(8)).map(|_| self.next() as u8).collect();
        BigUint::from_bytes_be(&bytes) >> (bytes.len() * 8 - bits)
    }

    /// In [low, high).
    fn range(&mut self, low: &BigUint, high: &BigUint) -> BigUint {
        let span = high - low;
        low + self.bits(span.bits() as usize + 8) % span
    }
}

fn is_probable_prime(n: &BigUint, rng: &mut Random, rounds: usize) -> bool {
    let (one, two, three) = (BigUint::from(1u32), BigUint::from(2u32), BigUint::from(3u32));
    if *n < BigUint::from(4u32) {
        return *n == two || *n == three;
    }
    let n1 = n - &one;
    let (mut d, mut r) = (n1.clone(), 0);
    while !d.bit(0) {
        d >>= 1;
        r += 1;
    }
    'rounds: for _ in 0..rounds {
        let mut x = rng.range(&two, &(n - &two)).modpow(&d, n);
        if x == one || x == n1 {
            continue;
        }
        for _ in 0..r - 1 {
            x = x.modpow(&two, n);
            if x == n1 {
                continue 'rounds;
            }
        }
        return false;
    }
    true
}

fn prime(bits: usize, rng: &mut Random) -> BigUint {
    loop {
        let mut candidate = rng.bits(bits);
        candidate.set_bit(bits as u64 - 1, true);
        candidate.set_bit(bits as u64 - 2, true);
        candidate.set_bit(0, true);
        if is_probable_prime(&candidate, rng, 24) {
            return candidate;
        }
    }
}

fn der(tag: u8, content: &[u8]) -> Vec<u8> {
    let n = content.len();
    let mut out = vec![tag];
    if n < 128 {
        out.push(n as u8);
    } else {
        let len: Vec<u8> = n.to_be_bytes().into_iter().skip_while(|&b| b == 0).collect();
        out.push(0x80 | len.len() as u8);
        out.extend(len);
    }
    out.extend_from_slice(content);
    out
}

fn der_int(x: &BigUint) -> Vec<u8> {
    let raw = x.to_bytes_be();
    if raw[0] & 0x80 != 0 {
        let mut padded = vec![0u8];
        padded.extend(raw);
        der(0x02, &padded)
    } else {
        der(0x02, &raw)
    }
}

fn signed_crx(archive: &[u8], seed: u64) -> (Vec<u8>, String) {
    let mut rng = Random(0x9E37_79B9_7F4A_7C15 ^ seed);
    let e = BigUint::from(65537u32);
    let one = BigUint::from(1u32);
    let (n, d) = loop {
        let (p, q) = (prime(256, &mut rng), prime(256, &mut rng));
        let phi = (&p - &one) * (&q - &one);
        if p != q && &phi % &e != BigUint::from(0u32) {
            break (&p * &q, e.modinv(&phi).unwrap());
        }
    };
    let mut algorithm = vec![0x06, 0x09, 0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x01, 0x01];
    algorithm.extend([0x05, 0x00]);
    let mut rsa = der_int(&n);
    rsa.extend(der_int(&e));
    let mut bits = vec![0u8];
    bits.extend(der(0x30, &rsa));
    let mut body = der(0x30, &algorithm);
    body.extend(der(0x03, &bits));
    let spki = der(0x30, &body);
    let digest = sha256::digest(&spki);
    let signed_header = field(1, &digest[..16]);
    let mut payload = b"CRX3 SignedData\x00".to_vec();
    payload.extend((signed_header.len() as u32).to_le_bytes());
    payload.extend_from_slice(&signed_header);
    payload.extend_from_slice(archive);
    let k = n.bits().div_ceil(8) as usize;
    let mut t = vec![
        0x30, 0x31, 0x30, 0x0d, 0x06, 0x09, 0x60, 0x86, 0x48, 0x01, 0x65, 0x03, 0x04, 0x02, 0x01, 0x05, 0x00, 0x04,
        0x20,
    ];
    t.extend(sha256::digest(&payload));
    let mut em = vec![0x00, 0x01];
    em.extend(std::iter::repeat_n(0xFF, k - 3 - t.len()));
    em.push(0x00);
    em.extend(&t);
    let s = BigUint::from_bytes_be(&em).modpow(&d, &n).to_bytes_be();
    let mut sig = vec![0u8; k - s.len()];
    sig.extend(s);
    let mut proof = field(1, &spki);
    proof.extend(field(2, &sig));
    let mut hdr = field(2, &proof);
    hdr.extend(field(10000, &signed_header));
    (crx(&hdr, archive), id_of(&digest))
}
