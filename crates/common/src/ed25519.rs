// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! Ed25519 (RFC 8032): a key from its 32-byte seed, its public key, signatures and their check. Thoron's update
//! manifests, Thoron adblock's resources and minisign's files are signed with it, and the browser checks those
//! signatures with BoringSSL, so a signature made here is byte for byte the one RFC 8032 gives (signing is
//! deterministic), and the check takes exactly what BoringSSL's `ED25519_verify` takes:
//!
//! - S, the second half of a signature, below the group order L (no other encoding of the same S);
//! - R compared as bytes with the canonical encoding of `[S]B - [k]A`, so only R's canonical encoding passes;
//! - the public key decoded as BoringSSL decodes it: a y that is no point's is refused, a y of 2^255-19 or above
//!   is taken modulo 2^255-19, and the points of small order are taken (callers that hold a key refuse those
//!   themselves, as `thoron-update-manifest` does).
//!
//! The arithmetic on secrets (the signing scalar and the nonce) runs in constant time: no branch and no memory
//! access depends on them. The field is GF(2^255-19) in five 51-bit limbs.

use crate::sha512::{self, Sha512};
use std::sync::OnceLock;

/// The bytes of a seed (the private key), a public key and a signature.
pub const SEED_BYTES: usize = 32;
pub const PUBLIC_KEY_BYTES: usize = 32;
pub const SIGNATURE_BYTES: usize = 64;

// --- the field GF(2^255 - 19) -------------------------------------------------------------------------------------

const MASK: u64 = (1 << 51) - 1;

#[derive(Clone, Copy)]
struct Fe([u64; 5]);

impl Fe {
    const ZERO: Fe = Fe([0; 5]);
    const ONE: Fe = Fe([1, 0, 0, 0, 0]);

    fn small(n: u64) -> Fe {
        Fe([n, 0, 0, 0, 0])
    }

    /// 32 bytes, little-endian; the top bit is left out and a value of 2^255-19 or above is taken modulo it.
    fn from_bytes(b: &[u8; 32]) -> Fe {
        let load = |at: usize| {
            let mut word = [0u8; 8];
            word.copy_from_slice(&b[at..at + 8]);
            u64::from_le_bytes(word)
        };
        Fe([
            load(0) & MASK,
            (load(6) >> 3) & MASK,
            (load(12) >> 6) & MASK,
            (load(19) >> 1) & MASK,
            (load(24) >> 12) & MASK,
        ])
    }

    /// The one encoding: fully reduced, little-endian.
    fn to_bytes(self) -> [u8; 32] {
        let mut l = weak(weak(self.0));
        // q is 1 when the value is p or above: p + 19 = 2^255
        let mut q = (l[0] + 19) >> 51;
        q = (l[1] + q) >> 51;
        q = (l[2] + q) >> 51;
        q = (l[3] + q) >> 51;
        q = (l[4] + q) >> 51;
        l[0] += 19 * q;
        l[1] += l[0] >> 51;
        l[0] &= MASK;
        l[2] += l[1] >> 51;
        l[1] &= MASK;
        l[3] += l[2] >> 51;
        l[2] &= MASK;
        l[4] += l[3] >> 51;
        l[3] &= MASK;
        l[4] &= MASK;
        let mut out = [0u8; 32];
        let (mut acc, mut bits, mut at) = (0u128, 0u32, 0usize);
        for limb in l {
            acc |= (limb as u128) << bits;
            bits += 51;
            while bits >= 8 && at < 32 {
                out[at] = acc as u8;
                acc >>= 8;
                bits -= 8;
                at += 1;
            }
        }
        if at < 32 {
            out[at] = acc as u8;
        }
        out
    }

    fn add(&self, other: &Fe) -> Fe {
        let (a, b) = (self.0, other.0);
        Fe(weak([a[0] + b[0], a[1] + b[1], a[2] + b[2], a[3] + b[3], a[4] + b[4]]))
    }

    fn sub(&self, other: &Fe) -> Fe {
        // 16p is added first, so that no limb goes below zero
        let (a, b) = (self.0, weak(other.0));
        Fe(weak([
            (a[0] + 0x7F_FFFF_FFFF_FED0) - b[0],
            (a[1] + 0x7F_FFFF_FFFF_FFF0) - b[1],
            (a[2] + 0x7F_FFFF_FFFF_FFF0) - b[2],
            (a[3] + 0x7F_FFFF_FFFF_FFF0) - b[3],
            (a[4] + 0x7F_FFFF_FFFF_FFF0) - b[4],
        ]))
    }

    fn neg(&self) -> Fe {
        Fe::ZERO.sub(self)
    }

    fn mul(&self, other: &Fe) -> Fe {
        let (a, b) = (self.0, other.0);
        let m = |x: u64, y: u64| (x as u128) * (y as u128);
        let (b1, b2, b3, b4) = (b[1] * 19, b[2] * 19, b[3] * 19, b[4] * 19);
        let c0 = m(a[0], b[0]) + m(a[4], b1) + m(a[3], b2) + m(a[2], b3) + m(a[1], b4);
        let c1 = m(a[1], b[0]) + m(a[0], b[1]) + m(a[4], b2) + m(a[3], b3) + m(a[2], b4);
        let c2 = m(a[2], b[0]) + m(a[1], b[1]) + m(a[0], b[2]) + m(a[4], b3) + m(a[3], b4);
        let c3 = m(a[3], b[0]) + m(a[2], b[1]) + m(a[1], b[2]) + m(a[0], b[3]) + m(a[4], b4);
        let c4 = m(a[4], b[0]) + m(a[3], b[1]) + m(a[2], b[2]) + m(a[1], b[3]) + m(a[0], b[4]);
        carry_wide([c0, c1, c2, c3, c4])
    }

    fn square(&self) -> Fe {
        self.mul(self)
    }

    /// `self` squared `k` times.
    fn pow2k(&self, k: u32) -> Fe {
        let mut out = *self;
        for _ in 0..k {
            out = out.square();
        }
        out
    }

    /// (self^(2^250 - 1), self^11), the shared start of inversion and of the square root.
    fn pow22501(&self) -> (Fe, Fe) {
        let t0 = self.square();
        let t1 = t0.pow2k(2);
        let t2 = self.mul(&t1);
        let t3 = t0.mul(&t2);
        let t4 = t3.square();
        let t5 = t2.mul(&t4);
        let t7 = t5.pow2k(5).mul(&t5);
        let t9 = t7.pow2k(10).mul(&t7);
        let t11 = t9.pow2k(20).mul(&t9);
        let t13 = t11.pow2k(10).mul(&t7);
        let t15 = t13.pow2k(50).mul(&t13);
        let t17 = t15.pow2k(100).mul(&t15);
        let t19 = t17.pow2k(50).mul(&t13);
        (t19, t3)
    }

    /// self^(p - 2) = 1 / self (0 for 0).
    fn invert(&self) -> Fe {
        let (t19, t3) = self.pow22501();
        t19.pow2k(5).mul(&t3)
    }

    /// self^((p - 5) / 8).
    fn pow22523(&self) -> Fe {
        let (t19, _) = self.pow22501();
        t19.pow2k(2).mul(self)
    }

    fn is_zero(&self) -> bool {
        self.to_bytes() == [0u8; 32]
    }

    fn is_negative(&self) -> u8 {
        self.to_bytes()[0] & 1
    }

    /// `a` when `choice` is 0, `b` when it is 1, without a branch.
    fn select(a: &Fe, b: &Fe, choice: u8) -> Fe {
        // black_box: the optimiser is not to see the mask as a condition and branch on it
        let mask = 0u64.wrapping_sub(std::hint::black_box(choice) as u64);
        let mut out = [0u64; 5];
        for (i, limb) in out.iter_mut().enumerate() {
            *limb = a.0[i] ^ (mask & (a.0[i] ^ b.0[i]));
        }
        Fe(out)
    }
}

/// Limbs carried down to about 51 bits each (the value unchanged modulo p).
fn weak(l: [u64; 5]) -> [u64; 5] {
    let c = [l[0] >> 51, l[1] >> 51, l[2] >> 51, l[3] >> 51, l[4] >> 51];
    [
        (l[0] & MASK) + c[4] * 19,
        (l[1] & MASK) + c[0],
        (l[2] & MASK) + c[1],
        (l[3] & MASK) + c[2],
        (l[4] & MASK) + c[3],
    ]
}

fn carry_wide(c: [u128; 5]) -> Fe {
    let m = MASK as u128;
    let c1 = c[1] + (c[0] >> 51);
    let c2 = c[2] + (c1 >> 51);
    let c3 = c[3] + (c2 >> 51);
    let c4 = c[4] + (c3 >> 51);
    let r0 = (c[0] & m) + (c4 >> 51) * 19;
    let r1 = (c1 & m) + (r0 >> 51);
    Fe([
        (r0 & m) as u64,
        r1 as u64,
        (c2 & m) as u64,
        (c3 & m) as u64,
        (c4 & m) as u64,
    ])
}

struct Constants {
    d: Fe,
    d2: Fe,
    sqrt_m1: Fe,
    base: Point,
}

fn constants() -> &'static Constants {
    static ONCE: OnceLock<Constants> = OnceLock::new();
    ONCE.get_or_init(|| {
        let d = Fe::small(121665).neg().mul(&Fe::small(121666).invert());
        // sqrt(-1) = 2^((p - 1) / 4) = 2^(2^253 - 5)
        let two = Fe::small(2);
        let sqrt_m1 = two.pow22523().square().mul(&two);
        let mut partial = Constants {
            d,
            d2: d.add(&d),
            sqrt_m1,
            base: Point::IDENTITY,
        };
        // B: y = 4/5 and x even
        let mut encoded = [0x66u8; 32];
        encoded[0] = 0x58;
        partial.base = decode_with(&encoded, &partial).expect("the base point decodes");
        partial
    })
}

// --- points: extended coordinates (X:Y:Z:T), x = X/Z, y = Y/Z, xy = T/Z ----------------------------------------

#[derive(Clone, Copy)]
struct Point {
    x: Fe,
    y: Fe,
    z: Fe,
    t: Fe,
}

impl Point {
    const IDENTITY: Point = Point {
        x: Fe::ZERO,
        y: Fe::ONE,
        z: Fe::ONE,
        t: Fe::ZERO,
    };

    /// RFC 8032, 5.1.4: complete for every two points of the curve.
    fn add(&self, q: &Point) -> Point {
        let k = constants();
        let a = self.y.sub(&self.x).mul(&q.y.sub(&q.x));
        let b = self.y.add(&self.x).mul(&q.y.add(&q.x));
        let c = self.t.mul(&k.d2).mul(&q.t);
        let zz = self.z.mul(&q.z);
        let d = zz.add(&zz);
        let (e, f, g, h) = (b.sub(&a), d.sub(&c), d.add(&c), b.add(&a));
        Point {
            x: e.mul(&f),
            y: g.mul(&h),
            t: e.mul(&h),
            z: f.mul(&g),
        }
    }

    fn double(&self) -> Point {
        let a = self.x.square();
        let b = self.y.square();
        let zz = self.z.square();
        let c = zz.add(&zz);
        let h = a.add(&b);
        let e = h.sub(&self.x.add(&self.y).square());
        let g = a.sub(&b);
        let f = c.add(&g);
        Point {
            x: e.mul(&f),
            y: g.mul(&h),
            t: e.mul(&h),
            z: f.mul(&g),
        }
    }

    fn neg(&self) -> Point {
        Point {
            x: self.x.neg(),
            y: self.y,
            z: self.z,
            t: self.t.neg(),
        }
    }

    fn select(a: &Point, b: &Point, choice: u8) -> Point {
        Point {
            x: Fe::select(&a.x, &b.x, choice),
            y: Fe::select(&a.y, &b.y, choice),
            z: Fe::select(&a.z, &b.z, choice),
            t: Fe::select(&a.t, &b.t, choice),
        }
    }

    /// The 16 multiples 0P to 15P, for a 4-bit window.
    fn multiples(&self) -> [Point; 16] {
        let mut table = [Point::IDENTITY; 16];
        for i in 1..16 {
            table[i] = table[i - 1].add(self);
        }
        table
    }

    /// The encoding: y, with the sign of x in the top bit.
    fn encode(&self) -> [u8; 32] {
        let zinv = self.z.invert();
        let x = self.x.mul(&zinv);
        let mut out = self.y.mul(&zinv).to_bytes();
        out[31] ^= x.is_negative() << 7;
        out
    }
}

/// The entry `index` of `table`, reading every entry, so that which one is taken does not show.
fn lookup(table: &[Point; 16], index: u8) -> Point {
    let mut out = Point::IDENTITY;
    for (i, entry) in table.iter().enumerate() {
        let equal = ((i as u8 ^ std::hint::black_box(index)) as u16).wrapping_sub(1) >> 15;
        out = Point::select(&out, entry, equal as u8);
    }
    out
}

/// The 4-bit digits of a 32-byte little-endian scalar, the lowest first.
fn nibbles(scalar: &[u8; 32]) -> [u8; 64] {
    let mut out = [0u8; 64];
    for (i, byte) in scalar.iter().enumerate() {
        out[2 * i] = byte & 15;
        out[2 * i + 1] = byte >> 4;
    }
    out
}

/// [scalar]P in constant time: the same doublings and additions whatever the scalar.
fn multiply(point: &Point, scalar: &[u8; 32]) -> Point {
    let table = point.multiples();
    let digits = nibbles(scalar);
    let mut out = Point::IDENTITY;
    for digit in digits.iter().rev() {
        out = out.double().double().double().double();
        out = out.add(&lookup(&table, *digit));
    }
    out
}

/// [a]P + [b]Q, for a check on public values: the doublings shared.
fn multiply_two(p: &Point, a: &[u8; 32], q: &Point, b: &[u8; 32]) -> Point {
    let (tp, tq) = (p.multiples(), q.multiples());
    let (da, db) = (nibbles(a), nibbles(b));
    let mut out = Point::IDENTITY;
    for i in (0..64).rev() {
        out = out.double().double().double().double();
        if da[i] != 0 {
            out = out.add(&tp[da[i] as usize]);
        }
        if db[i] != 0 {
            out = out.add(&tq[db[i] as usize]);
        }
    }
    out
}

/// A point from its encoding as BoringSSL reads it (`x25519_ge_frombytes_vartime`): None when y is no point's.
fn decode_with(encoded: &[u8; 32], k: &Constants) -> Option<Point> {
    let y = Fe::from_bytes(encoded);
    let yy = y.square();
    let u = yy.sub(&Fe::ONE); // y^2 - 1
    let v = k.d.mul(&yy).add(&Fe::ONE); // d y^2 + 1
    let mut x = u.mul(&v).pow22523().mul(&u); // u (uv)^((p-5)/8)
    let vxx = x.square().mul(&v);
    if !vxx.sub(&u).is_zero() {
        if !vxx.add(&u).is_zero() {
            return None;
        }
        x = x.mul(&k.sqrt_m1);
    }
    if x.is_negative() != encoded[31] >> 7 {
        x = x.neg();
    }
    Some(Point {
        x,
        y,
        z: Fe::ONE,
        t: x.mul(&y),
    })
}

// --- scalars modulo L = 2^252 + 27742317777372353535851937790883648493 ------------------------------------------

const L: [u64; 4] = [0x5812631a5cf5d3ed, 0x14def9dea2f79cd6, 0, 0x1000000000000000];

/// `x` (little-endian, any length) modulo L, one bit at a time and without a branch on its value.
fn reduce(x: &[u8]) -> [u8; 32] {
    let mut r = [0u64; 4];
    for i in (0..x.len() * 8).rev() {
        let bit = ((x[i / 8] >> (i % 8)) & 1) as u64;
        // r = 2r + bit: below 2L, as r is below L
        r = [
            (r[0] << 1) | bit,
            (r[1] << 1) | (r[0] >> 63),
            (r[2] << 1) | (r[1] >> 63),
            (r[3] << 1) | (r[2] >> 63),
        ];
        let mut less = [0u64; 4];
        let mut borrow = 0u64;
        for j in 0..4 {
            let (d1, b1) = r[j].overflowing_sub(L[j]);
            let (d2, b2) = d1.overflowing_sub(borrow);
            less[j] = d2;
            borrow = (b1 | b2) as u64;
        }
        // no borrow: r was L or above, and r - L is kept
        let keep = borrow.wrapping_sub(1);
        for j in 0..4 {
            r[j] = (less[j] & keep) | (r[j] & !keep);
        }
    }
    let mut out = [0u8; 32];
    for (chunk, word) in out.chunks_exact_mut(8).zip(r) {
        chunk.copy_from_slice(&word.to_le_bytes());
    }
    out
}

/// (a b + c) modulo L, for 32-byte little-endian a, b and c.
fn mul_add(a: &[u8; 32], b: &[u8; 32], c: &[u8; 32]) -> [u8; 32] {
    let words = |x: &[u8; 32]| {
        let mut out = [0u64; 4];
        for (word, chunk) in out.iter_mut().zip(x.chunks_exact(8)) {
            let mut bytes = [0u8; 8];
            bytes.copy_from_slice(chunk);
            *word = u64::from_le_bytes(bytes);
        }
        out
    };
    let (a, b, c) = (words(a), words(b), words(c));
    let mut wide = [0u64; 9];
    for i in 0..4 {
        let mut carry = 0u128;
        for j in 0..4 {
            let sum = (a[i] as u128) * (b[j] as u128) + wide[i + j] as u128 + carry;
            wide[i + j] = sum as u64;
            carry = sum >> 64;
        }
        wide[i + 4] = carry as u64;
    }
    let mut carry = 0u128;
    for (i, word) in wide.iter_mut().enumerate() {
        let sum = *word as u128 + if i < 4 { c[i] as u128 } else { 0 } + carry;
        *word = sum as u64;
        carry = sum >> 64;
    }
    let mut bytes = [0u8; 72];
    for (chunk, word) in bytes.chunks_exact_mut(8).zip(wide) {
        chunk.copy_from_slice(&word.to_le_bytes());
    }
    let out = reduce(&bytes);
    // what was multiplied is the secret scalar: no copy of it is left behind
    wide.fill(0);
    bytes.fill(0);
    std::hint::black_box((&wide, &bytes));
    out
}

/// Whether the 32 little-endian bytes are below L, as BoringSSL checks S.
fn below_order(s: &[u8; 32]) -> bool {
    for i in (0..4).rev() {
        let mut bytes = [0u8; 8];
        bytes.copy_from_slice(&s[i * 8..i * 8 + 8]);
        let word = u64::from_le_bytes(bytes);
        if word > L[i] {
            return false;
        }
        if word < L[i] {
            return true;
        }
    }
    false
}

// --- keys and signatures ------------------------------------------------------------------------------------------

/// A private key: the seed and what is derived from it. Its fields are overwritten when it is dropped (the
/// working copies the arithmetic makes on the way are wiped where that is cheap, not everywhere).
pub struct SigningKey {
    seed: [u8; 32],
    scalar: [u8; 32],
    prefix: [u8; 32],
    public: [u8; 32],
}

impl SigningKey {
    /// The key of a 32-byte seed, as RFC 8032 (5.1.5) derives it.
    pub fn from_seed(seed: &[u8; 32]) -> SigningKey {
        let mut h = sha512::digest(seed);
        let mut scalar = [0u8; 32];
        scalar.copy_from_slice(&h[..32]);
        scalar[0] &= 248;
        scalar[31] &= 127;
        scalar[31] |= 64;
        let mut prefix = [0u8; 32];
        prefix.copy_from_slice(&h[32..]);
        h.fill(0);
        std::hint::black_box(&h);
        let public = multiply(&constants().base, &scalar).encode();
        SigningKey {
            seed: *seed,
            scalar,
            prefix,
            public,
        }
    }

    pub fn seed(&self) -> &[u8; 32] {
        &self.seed
    }

    pub fn public_key(&self) -> [u8; 32] {
        self.public
    }

    /// The signature of `message` (RFC 8032, 5.1.6): R, then S.
    pub fn sign(&self, message: &[u8]) -> [u8; 64] {
        let mut nonce = reduce(&sha512::digest_of(&[&self.prefix, message]));
        let r = multiply(&constants().base, &nonce).encode();
        let mut hasher = Sha512::new();
        hasher.update(&r);
        hasher.update(&self.public);
        hasher.update(message);
        let k = reduce(&hasher.finish());
        let s = mul_add(&k, &self.scalar, &nonce);
        nonce.fill(0);
        std::hint::black_box(&nonce);
        let mut out = [0u8; 64];
        out[..32].copy_from_slice(&r);
        out[32..].copy_from_slice(&s);
        out
    }
}

impl Drop for SigningKey {
    fn drop(&mut self) {
        self.seed.fill(0);
        self.scalar.fill(0);
        self.prefix.fill(0);
        std::hint::black_box(&self.seed);
        std::hint::black_box(&self.scalar);
        std::hint::black_box(&self.prefix);
    }
}

/// The public key of a seed.
pub fn public_key(seed: &[u8; 32]) -> [u8; 32] {
    SigningKey::from_seed(seed).public_key()
}

/// The signature of `message` with the key of `seed`.
pub fn sign(seed: &[u8; 32], message: &[u8]) -> [u8; 64] {
    SigningKey::from_seed(seed).sign(message)
}

/// Whether `signature` is the signature of `message` under `public_key`, decided as BoringSSL's `ED25519_verify`
/// decides it (see the top of this file). Anything but 32 and 64 bytes is no key and no signature.
pub fn verify(public_key: &[u8], message: &[u8], signature: &[u8]) -> bool {
    let (Ok(public_key), Ok(signature)) = (<&[u8; 32]>::try_from(public_key), <&[u8; 64]>::try_from(signature)) else {
        return false;
    };
    if signature[63] & 0xE0 != 0 {
        return false;
    }
    let k = constants();
    let Some(a) = decode_with(public_key, k) else {
        return false;
    };
    let mut r = [0u8; 32];
    r.copy_from_slice(&signature[..32]);
    let mut s = [0u8; 32];
    s.copy_from_slice(&signature[32..]);
    if !below_order(&s) {
        return false;
    }
    let mut hasher = Sha512::new();
    hasher.update(&r);
    hasher.update(public_key);
    hasher.update(message);
    let h = reduce(&hasher.finish());
    multiply_two(&k.base, &s, &a.neg(), &h).encode() == r
}

#[cfg(test)]
mod tests {
    use super::*;

    fn unhex(text: &str) -> Vec<u8> {
        (0..text.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&text[i..i + 2], 16).unwrap())
            .collect()
    }

    fn hex(bytes: &[u8]) -> String {
        bytes.iter().map(|byte| format!("{byte:02x}")).collect()
    }

    /// The vectors of RFC 8032, section 7.1: (seed, public key, message, signature).
    fn rfc8032() -> Vec<[Vec<u8>; 4]> {
        let mut out = Vec::new();
        let mut entry: Vec<String> = Vec::new();
        for line in include_str!("ed25519_rfc8032.txt").lines() {
            if let Some(more) = line.strip_prefix("+ ") {
                entry.last_mut().unwrap().push_str(more.trim());
                continue;
            }
            let Some((name, value)) = line.split_once(':') else {
                continue;
            };
            if matches!(name, "SEED" | "PUBLIC" | "MESSAGE" | "SIGNATURE") {
                entry.push(value.trim().to_string());
            }
            if name == "SIGNATURE" {
                assert_eq!(entry.len(), 4);
                out.push([unhex(&entry[0]), unhex(&entry[1]), unhex(&entry[2]), unhex(&entry[3])]);
                entry.clear();
            }
        }
        out
    }

    #[test]
    fn the_constants_are_the_curve_s() {
        let k = constants();
        assert_eq!(
            hex(&k.d.to_bytes()),
            "a3785913ca4deb75abd841414d0a700098e879777940c78c73fe6f2bee6c0352"
        );
        assert!(k.sqrt_m1.square().add(&Fe::ONE).is_zero());
        assert_eq!(
            hex(&k.base.encode()),
            "5866666666666666666666666666666666666666666666666666666666666666"
        );
        let mut order = [0u8; 32];
        for (chunk, word) in order.chunks_exact_mut(8).zip(L) {
            chunk.copy_from_slice(&word.to_le_bytes());
        }
        // L B is the neutral point, and (L - 1) B is -B
        assert_eq!(multiply(&k.base, &order).encode(), Point::IDENTITY.encode());
        order[0] -= 1;
        assert_eq!(multiply(&k.base, &order).encode(), k.base.neg().encode());
    }

    #[test]
    fn every_vector_of_rfc8032_section_7_1() {
        let vectors = rfc8032();
        assert_eq!(vectors.len(), 5);
        assert_eq!(vectors[3][2].len(), 1023);
        for [seed, public, message, signature] in vectors {
            let seed: [u8; 32] = seed.try_into().unwrap();
            assert_eq!(public_key(&seed).to_vec(), public);
            assert_eq!(sign(&seed, &message).to_vec(), signature, "{}", hex(&public));
            assert!(verify(&public, &message, &signature));
            let mut other = message.clone();
            other.push(0);
            assert!(!verify(&public, &other, &signature));
        }
    }

    #[test]
    fn the_field_s_encoding_is_canonical() {
        // p itself and p + 1 are read as 0 and 1, and written in their one form
        let mut p = [0xffu8; 32];
        p[0] = 0xed;
        p[31] = 0x7f;
        assert_eq!(Fe::from_bytes(&p).to_bytes(), [0u8; 32]);
        p[0] = 0xee;
        assert_eq!(Fe::from_bytes(&p).to_bytes(), Fe::ONE.to_bytes());
        let mut x = [0u8; 32];
        for (i, byte) in x.iter_mut().enumerate() {
            *byte = (i as u8).wrapping_mul(37).wrapping_add(11);
        }
        x[31] &= 0x7f;
        let fe = Fe::from_bytes(&x);
        assert_eq!(fe.mul(&fe.invert()).to_bytes(), Fe::ONE.to_bytes());
        assert_eq!(fe.sub(&fe).to_bytes(), [0u8; 32]);
        assert_eq!(fe.add(&fe.neg()).to_bytes(), [0u8; 32]);
    }

    #[test]
    fn scalars_are_reduced_modulo_the_order() {
        let mut order = [0u8; 64];
        for (chunk, word) in order.chunks_exact_mut(8).zip(L) {
            chunk.copy_from_slice(&word.to_le_bytes());
        }
        assert_eq!(reduce(&order), [0u8; 32]);
        let mut plus_one = order;
        plus_one[0] += 1;
        assert_eq!(reduce(&plus_one)[0], 1);
        assert_eq!(reduce(&[0xff; 64]).len(), 32);
        let mut one = [0u8; 32];
        one[0] = 1;
        let mut two = [0u8; 32];
        two[0] = 2;
        assert_eq!(mul_add(&two, &two, &one)[0], 5);
        assert!(below_order(&[0u8; 32]));
        let mut l = [0u8; 32];
        l.copy_from_slice(&order[..32]);
        assert!(!below_order(&l));
        l[0] -= 1;
        assert!(below_order(&l));
    }

    #[test]
    fn the_check_is_as_strict_as_boringssl_s() {
        let seed = [7u8; 32];
        let key = SigningKey::from_seed(&seed);
        let public = key.public_key();
        let message = b"Thoron";
        let signature = key.sign(message);
        assert!(verify(&public, message, &signature));
        // S + L: the same point, another encoding of S
        let mut s = [0u8; 32];
        s.copy_from_slice(&signature[32..]);
        let mut l = [0u8; 32];
        for (chunk, word) in l.chunks_exact_mut(8).zip(L) {
            chunk.copy_from_slice(&word.to_le_bytes());
        }
        let (mut sum, mut carry) = ([0u8; 32], 0u16);
        for i in 0..32 {
            let total = s[i] as u16 + l[i] as u16 + carry;
            sum[i] = total as u8;
            carry = total >> 8;
        }
        let mut bigger = signature;
        bigger[32..].copy_from_slice(&sum);
        assert!(!verify(&public, message, &bigger));
        // a top bit of S set
        let mut top = signature;
        top[63] |= 0x80;
        assert!(!verify(&public, message, &top));
        // R with the sign bit flipped, and a y that is no point's for the key
        let mut r = signature;
        r[31] ^= 0x80;
        assert!(!verify(&public, message, &r));
        let mut none = [0u8; 32];
        none[0] = 2;
        assert!(decode_with(&none, constants()).is_none());
        assert!(!verify(&none, message, &signature));
        // the wrong lengths are no key and no signature
        assert!(!verify(&public[..31], message, &signature));
        assert!(!verify(&public, message, &signature[..63]));
        let mut longer = signature.to_vec();
        longer.push(0);
        assert!(!verify(&public, message, &longer));
        // under the neutral point as a key, R the neutral point and S zero fit any message: BoringSSL takes
        // it, so whoever holds a key refuses the points of small order first
        let mut neutral = [0u8; 32];
        neutral[0] = 1;
        let mut made_up = [0u8; 64];
        made_up[0] = 1;
        assert!(verify(&neutral, b"any message", &made_up));
        assert_eq!(key.seed(), &seed);
    }
}
