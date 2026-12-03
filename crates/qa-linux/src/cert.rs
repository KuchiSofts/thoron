// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! `certificate()` of tools/qa/about_updater_states_check.py: a key and a self-signed certificate for github.com,
//! made now, and its SPKI hash (base64 of SHA-256), for a stand-in of github.com that only the test browser trusts
//! (`--ignore-certificate-errors-spki-list`). As Python's `cryptography` made it: an ECDSA key on P-256, the
//! certificate signed with ECDSA and SHA-256, valid from a day ago for three days, with github.com as its name and
//! its subject alternative name, the key as PKCS#8 and both in PEM. P-256 and DER are written here (no crate for
//! them is at hand); the key is a test key, used once, and never leaves the scratch folder.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use base64::Engine;
use num_bigint::BigUint;
use thoron_common::sha256;
use thoron_qa::files;
use thoron_qa::py;

/// The curve P-256 (SEC 2, secp256r1).
pub struct Curve {
    pub p: BigUint,
    pub a: BigUint,
    pub n: BigUint,
    pub g: (BigUint, BigUint),
}

fn hex(text: &str) -> BigUint {
    BigUint::parse_bytes(text.as_bytes(), 16).expect("a fixed number")
}

/// P-256's numbers.
pub fn p256() -> &'static Curve {
    static CURVE: OnceLock<Curve> = OnceLock::new();
    CURVE.get_or_init(|| {
        let p = hex("FFFFFFFF00000001000000000000000000000000FFFFFFFFFFFFFFFFFFFFFFFF");
        Curve {
            a: &p - 3u32,
            p,
            n: hex("FFFFFFFF00000000FFFFFFFFFFFFFFFFBCE6FAADA7179E84F3B9CAC2FC632551"),
            g: (
                hex("6B17D1F2E12C4247F8BCE6E563A440F277037D812DEB33A0F4A13945D898C296"),
                hex("4FE342E2FE1A7F9B8EE7EB4A7C0F9E162BCE33576B315ECECBB6406837BF51F5"),
            ),
        }
    })
}

/// A point in Jacobian coordinates; Z = 0 is the point at infinity.
#[derive(Clone)]
struct Jacobian {
    x: BigUint,
    y: BigUint,
    z: BigUint,
}

fn sub(a: &BigUint, b: &BigUint, m: &BigUint) -> BigUint {
    ((a % m) + m - (b % m)) % m
}

fn inverse(a: &BigUint, m: &BigUint) -> BigUint {
    a.modpow(&(m - 2u32), m)
}

impl Curve {
    fn double(&self, q: &Jacobian) -> Jacobian {
        let p = &self.p;
        if q.z == BigUint::ZERO || q.y == BigUint::ZERO {
            return infinity();
        }
        let yy = (&q.y * &q.y) % p;
        let s = (4u32 * &q.x * &yy) % p;
        let zz = (&q.z * &q.z) % p;
        let m = (3u32 * &q.x * &q.x + &self.a * &zz * &zz) % p;
        let x = sub(&(&m * &m), &(2u32 * &s), p);
        let y = sub(&(&m * sub(&s, &x, p)), &(8u32 * &yy * &yy), p);
        let z = (2u32 * &q.y * &q.z) % p;
        Jacobian { x, y, z }
    }

    fn add(&self, a: &Jacobian, b: &Jacobian) -> Jacobian {
        let p = &self.p;
        if a.z == BigUint::ZERO {
            return b.clone();
        }
        if b.z == BigUint::ZERO {
            return a.clone();
        }
        let (z1z1, z2z2) = ((&a.z * &a.z) % p, (&b.z * &b.z) % p);
        let u1 = (&a.x * &z2z2) % p;
        let u2 = (&b.x * &z1z1) % p;
        let s1 = (&a.y * &b.z * &z2z2) % p;
        let s2 = (&b.y * &a.z * &z1z1) % p;
        if u1 == u2 {
            return if s1 == s2 { self.double(a) } else { infinity() };
        }
        let h = sub(&u2, &u1, p);
        let r = sub(&s2, &s1, p);
        let hh = (&h * &h) % p;
        let hhh = (&hh * &h) % p;
        let u1hh = (&u1 * &hh) % p;
        let x = sub(&sub(&(&r * &r), &hhh, p), &(2u32 * &u1hh), p);
        let y = sub(&(&r * sub(&u1hh, &x, p)), &(&s1 * &hhh), p);
        let z = (&h * &a.z * &b.z) % p;
        Jacobian { x, y, z }
    }

    /// `k * (x, y)`, in affine coordinates; None for the point at infinity.
    pub fn multiply(&self, k: &BigUint, point: &(BigUint, BigUint)) -> Option<(BigUint, BigUint)> {
        let base = Jacobian {
            x: point.0.clone(),
            y: point.1.clone(),
            z: BigUint::from(1u32),
        };
        let mut result = infinity();
        for i in (0..k.bits()).rev() {
            result = self.double(&result);
            if k.bit(i) {
                result = self.add(&result, &base);
            }
        }
        if result.z == BigUint::ZERO {
            return None;
        }
        let zi = inverse(&result.z, &self.p);
        let zi2 = (&zi * &zi) % &self.p;
        Some(((&result.x * &zi2) % &self.p, (&result.y * &zi2 * &zi) % &self.p))
    }

    /// `k*G + m*Q`, for checking a signature.
    fn combine(&self, k: &BigUint, m: &BigUint, q: &(BigUint, BigUint)) -> Option<(BigUint, BigUint)> {
        let one = self.multiply(k, &self.g);
        let two = self.multiply(m, q);
        let to = |point: Option<(BigUint, BigUint)>| match point {
            Some((x, y)) => Jacobian {
                x,
                y,
                z: BigUint::from(1u32),
            },
            None => infinity(),
        };
        let sum = self.add(&to(one), &to(two));
        if sum.z == BigUint::ZERO {
            return None;
        }
        let zi = inverse(&sum.z, &self.p);
        let zi2 = (&zi * &zi) % &self.p;
        Some(((&sum.x * &zi2) % &self.p, (&sum.y * &zi2 * &zi) % &self.p))
    }
}

fn infinity() -> Jacobian {
    Jacobian {
        x: BigUint::from(1u32),
        y: BigUint::from(1u32),
        z: BigUint::ZERO,
    }
}

/// A number of 1 to n-1 from the system's random source.
fn random_scalar() -> std::io::Result<BigUint> {
    let n = &p256().n;
    loop {
        let mut bytes = [0u8; 32];
        files::urandom(&mut bytes)?;
        let k = BigUint::from_bytes_be(&bytes);
        if k != BigUint::ZERO && &k < n {
            return Ok(k);
        }
    }
}

/// The ECDSA signature (r, s) of a SHA-256 digest with the private key `d` and the one-time number `k`; None when
/// `k` gives no signature (another must be taken).
pub fn sign_with(d: &BigUint, digest: &[u8; 32], k: &BigUint) -> Option<(BigUint, BigUint)> {
    let curve = p256();
    let n = &curve.n;
    let z = BigUint::from_bytes_be(digest);
    let (x1, _) = curve.multiply(k, &curve.g)?;
    let r = x1 % n;
    if r == BigUint::ZERO {
        return None;
    }
    let s = (inverse(k, n) * ((z + &r * d) % n)) % n;
    if s == BigUint::ZERO {
        return None;
    }
    Some((r, s))
}

/// The ECDSA signature of a SHA-256 digest, with a random one-time number.
pub fn sign(d: &BigUint, digest: &[u8; 32]) -> std::io::Result<(BigUint, BigUint)> {
    loop {
        if let Some(signature) = sign_with(d, digest, &random_scalar()?) {
            return Ok(signature);
        }
    }
}

/// Whether (r, s) is the signature of the digest under the public key `q`.
pub fn verify(q: &(BigUint, BigUint), digest: &[u8; 32], r: &BigUint, s: &BigUint) -> bool {
    let curve = p256();
    let n = &curve.n;
    let zero = BigUint::ZERO;
    if *r == zero || *s == zero || r >= n || s >= n {
        return false;
    }
    let w = inverse(s, n);
    let u1 = (BigUint::from_bytes_be(digest) * &w) % n;
    let u2 = (r * &w) % n;
    match curve.combine(&u1, &u2, q) {
        Some((x, _)) => x % n == *r,
        None => false,
    }
}

// ----- DER ----------------------------------------------------------------------------------------------------

/// One DER element: its tag and its content.
pub fn der(tag: u8, content: &[u8]) -> Vec<u8> {
    let mut out = vec![tag];
    let len = content.len();
    if len < 0x80 {
        out.push(len as u8);
    } else {
        let bytes: Vec<u8> = len.to_be_bytes().into_iter().skip_while(|b| *b == 0).collect();
        out.push(0x80 | bytes.len() as u8);
        out.extend(bytes);
    }
    out.extend_from_slice(content);
    out
}

/// A SEQUENCE of elements.
pub fn sequence(parts: &[Vec<u8>]) -> Vec<u8> {
    der(0x30, &parts.concat())
}

/// An INTEGER: big-endian, as short as it goes, a zero byte first when the high bit is set.
pub fn integer(n: &BigUint) -> Vec<u8> {
    let mut bytes = n.to_bytes_be();
    if bytes[0] & 0x80 != 0 {
        bytes.insert(0, 0);
    }
    der(0x02, &bytes)
}

/// An OBJECT IDENTIFIER from its dotted form.
pub fn oid(dotted: &str) -> Vec<u8> {
    let arcs: Vec<u64> = dotted
        .split('.')
        .map(|a| a.parse().expect("a fixed identifier"))
        .collect();
    let mut out = Vec::new();
    for (i, arc) in std::iter::once(arcs[0] * 40 + arcs[1])
        .chain(arcs[2..].iter().copied())
        .enumerate()
    {
        let _ = i;
        let mut digits = vec![(arc & 0x7f) as u8];
        let mut rest = arc >> 7;
        while rest > 0 {
            digits.push(0x80 | (rest & 0x7f) as u8);
            rest >>= 7;
        }
        digits.reverse();
        out.extend(digits);
    }
    der(0x06, &out)
}

/// A BIT STRING of whole bytes.
pub fn bit_string(bytes: &[u8]) -> Vec<u8> {
    let mut content = vec![0u8];
    content.extend_from_slice(bytes);
    der(0x03, &content)
}

fn utc_time(seconds: f64) -> Vec<u8> {
    let t = py::gmtime(seconds);
    let text = format!(
        "{:02}{:02}{:02}{:02}{:02}{:02}Z",
        t.year % 100,
        t.month,
        t.day,
        t.hour,
        t.minute,
        t.second
    );
    der(0x17, text.as_bytes())
}

const EC_PUBLIC_KEY: &str = "1.2.840.10045.2.1";
const PRIME256V1: &str = "1.2.840.10045.3.1.7";
const ECDSA_SHA256: &str = "1.2.840.10045.4.3.2";
const COMMON_NAME: &str = "2.5.4.3";
const SUBJECT_ALT_NAME: &str = "2.5.29.17";

fn point_bytes(q: &(BigUint, BigUint)) -> Vec<u8> {
    let mut out = vec![4u8];
    for c in [&q.0, &q.1] {
        let bytes = c.to_bytes_be();
        out.extend(std::iter::repeat_n(0u8, 32 - bytes.len()));
        out.extend(bytes);
    }
    out
}

/// The SubjectPublicKeyInfo of a P-256 public key.
pub fn spki(q: &(BigUint, BigUint)) -> Vec<u8> {
    sequence(&[
        sequence(&[oid(EC_PUBLIC_KEY), oid(PRIME256V1)]),
        bit_string(&point_bytes(q)),
    ])
}

/// The private key as PKCS#8 (with its public key, as OpenSSL writes it).
pub fn pkcs8(d: &BigUint, q: &(BigUint, BigUint)) -> Vec<u8> {
    let mut secret = d.to_bytes_be();
    while secret.len() < 32 {
        secret.insert(0, 0);
    }
    let inner = sequence(&[
        integer(&BigUint::from(1u32)),
        der(0x04, &secret),
        der(0xa1, &bit_string(&point_bytes(q))),
    ]);
    sequence(&[
        integer(&BigUint::ZERO),
        sequence(&[oid(EC_PUBLIC_KEY), oid(PRIME256V1)]),
        der(0x04, &inner),
    ])
}

fn name(common: &str) -> Vec<u8> {
    sequence(&[der(0x31, &sequence(&[oid(COMMON_NAME), der(0x0c, common.as_bytes())]))])
}

/// A self-signed certificate for `host` with the key `d` (public key `q`), valid from `now` - 1 day to `now` + 2
/// days.
pub fn self_signed(
    host: &str,
    d: &BigUint,
    q: &(BigUint, BigUint),
    serial: &BigUint,
    now: f64,
) -> std::io::Result<Vec<u8>> {
    let algorithm = sequence(&[oid(ECDSA_SHA256)]);
    let alt_names = sequence(&[der(0x82, host.as_bytes())]);
    let extensions = der(
        0xa3,
        &sequence(&[sequence(&[oid(SUBJECT_ALT_NAME), der(0x04, &alt_names)])]),
    );
    let tbs = sequence(&[
        der(0xa0, &integer(&BigUint::from(2u32))),
        integer(serial),
        algorithm.clone(),
        name(host),
        sequence(&[utc_time(now - 86400.0), utc_time(now + 2.0 * 86400.0)]),
        name(host),
        spki(q),
        extensions,
    ]);
    let (r, s) = sign(d, &sha256::digest(&tbs))?;
    let signature = sequence(&[integer(&r), integer(&s)]);
    Ok(sequence(&[tbs, algorithm, bit_string(&signature)]))
}

/// PEM: the label's lines around base64 in lines of 64.
pub fn pem(label: &str, der: &[u8]) -> String {
    let text = base64::engine::general_purpose::STANDARD.encode(der);
    let mut out = format!("-----BEGIN {label}-----\n");
    for chunk in text.as_bytes().chunks(64) {
        out.push_str(&String::from_utf8_lossy(chunk));
        out.push('\n');
    }
    out.push_str(&format!("-----END {label}-----\n"));
    out
}

/// `certificate(folder)`: server.key and server.crt for github.com in `folder`, and the base64 SHA-256 of the
/// key's SPKI.
pub fn certificate(folder: &Path) -> std::io::Result<(PathBuf, PathBuf, String)> {
    let curve = p256();
    let d = random_scalar()?;
    let q = curve
        .multiply(&d, &curve.g)
        .ok_or_else(|| std::io::Error::other("the key is not a point"))?;
    let mut serial_bytes = [0u8; 20];
    files::urandom(&mut serial_bytes)?;
    let serial = BigUint::from_bytes_be(&serial_bytes) >> 1u32;
    let cert = self_signed("github.com", &d, &q, &serial, py::time())?;
    let (key_file, cert_file) = (folder.join("server.key"), folder.join("server.crt"));
    std::fs::write(&key_file, pem("PRIVATE KEY", &pkcs8(&d, &q)))?;
    std::fs::write(&cert_file, pem("CERTIFICATE", &cert))?;
    let hash = sha256::digest(&spki(&q));
    Ok((
        key_file,
        cert_file,
        base64::engine::general_purpose::STANDARD.encode(hash),
    ))
}
