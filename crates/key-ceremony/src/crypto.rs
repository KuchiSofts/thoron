// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! What the key ceremony needs besides Ed25519 and SHA-256, written here because no crate for it is on this
//! computer: BLAKE2b (RFC 7693, minisign's hash), scrypt (RFC 7914, with PBKDF2-HMAC-SHA256) and AES-256-GCM (FIPS
//! 197 and NIST SP 800-38D) for the encrypted backup, and CRC-32 for its zip. Each gives what Python's hashlib and
//! the cryptography package give, byte for byte (the tests hold them to the standards' examples and to values
//! Python made). AES runs without tables, so no memory access depends on the key or the data.

use thoron_common::sha256::Sha256;

// --- BLAKE2b --------------------------------------------------------------------------------------------------------

const B2_IV: [u64; 8] = [
    0x6a09e667f3bcc908,
    0xbb67ae8584caa73b,
    0x3c6ef372fe94f82b,
    0xa54ff53a5f1d36f1,
    0x510e527fade682d1,
    0x9b05688c2b3e6c1f,
    0x1f83d9abfb41bd6b,
    0x5be0cd19137e2179,
];

const SIGMA: [[usize; 16]; 10] = [
    [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15],
    [14, 10, 4, 8, 9, 15, 13, 6, 1, 12, 0, 2, 11, 7, 5, 3],
    [11, 8, 12, 0, 5, 2, 15, 13, 10, 14, 3, 6, 7, 1, 9, 4],
    [7, 9, 3, 1, 13, 12, 11, 14, 2, 6, 5, 10, 4, 0, 15, 8],
    [9, 0, 5, 7, 2, 4, 10, 15, 14, 1, 11, 12, 6, 8, 3, 13],
    [2, 12, 6, 10, 0, 11, 8, 3, 4, 13, 7, 5, 15, 14, 1, 9],
    [12, 5, 1, 15, 14, 13, 4, 10, 0, 7, 6, 3, 9, 2, 8, 11],
    [13, 11, 7, 14, 12, 1, 3, 9, 5, 0, 15, 4, 8, 6, 2, 10],
    [6, 15, 14, 9, 11, 3, 0, 8, 12, 2, 13, 7, 1, 4, 10, 5],
    [10, 2, 8, 4, 7, 6, 1, 5, 15, 11, 9, 14, 3, 12, 13, 0],
];

fn b2_compress(h: &mut [u64; 8], block: &[u8; 128], counter: u128, last: bool) {
    let mut m = [0u64; 16];
    for (word, bytes) in m.iter_mut().zip(block.chunks_exact(8)) {
        *word = u64::from_le_bytes(bytes.try_into().unwrap_or([0; 8]));
    }
    let mut v = [0u64; 16];
    v[..8].copy_from_slice(h);
    v[8..].copy_from_slice(&B2_IV);
    v[12] ^= counter as u64;
    v[13] ^= (counter >> 64) as u64;
    if last {
        v[14] = !v[14];
    }
    let g = |v: &mut [u64; 16], a: usize, b: usize, c: usize, d: usize, x: u64, y: u64| {
        v[a] = v[a].wrapping_add(v[b]).wrapping_add(x);
        v[d] = (v[d] ^ v[a]).rotate_right(32);
        v[c] = v[c].wrapping_add(v[d]);
        v[b] = (v[b] ^ v[c]).rotate_right(24);
        v[a] = v[a].wrapping_add(v[b]).wrapping_add(y);
        v[d] = (v[d] ^ v[a]).rotate_right(16);
        v[c] = v[c].wrapping_add(v[d]);
        v[b] = (v[b] ^ v[c]).rotate_right(63);
    };
    for round in 0..12 {
        let s = &SIGMA[round % 10];
        g(&mut v, 0, 4, 8, 12, m[s[0]], m[s[1]]);
        g(&mut v, 1, 5, 9, 13, m[s[2]], m[s[3]]);
        g(&mut v, 2, 6, 10, 14, m[s[4]], m[s[5]]);
        g(&mut v, 3, 7, 11, 15, m[s[6]], m[s[7]]);
        g(&mut v, 0, 5, 10, 15, m[s[8]], m[s[9]]);
        g(&mut v, 1, 6, 11, 12, m[s[10]], m[s[11]]);
        g(&mut v, 2, 7, 8, 13, m[s[12]], m[s[13]]);
        g(&mut v, 3, 4, 9, 14, m[s[14]], m[s[15]]);
    }
    for i in 0..8 {
        h[i] ^= v[i] ^ v[i + 8];
    }
}

/// `hashlib.blake2b(data, digest_size=size).digest()`, without a key; `size` is 1 to 64.
pub fn blake2b(data: &[u8], size: usize) -> Vec<u8> {
    let mut h = B2_IV;
    h[0] ^= 0x0101_0000 ^ size as u64;
    let mut counter: u128 = 0;
    let mut rest = data;
    while rest.len() > 128 {
        let block: &[u8; 128] = rest[..128].try_into().unwrap_or(&[0; 128]);
        counter += 128;
        b2_compress(&mut h, block, counter, false);
        rest = &rest[128..];
    }
    let mut last = [0u8; 128];
    last[..rest.len()].copy_from_slice(rest);
    counter += rest.len() as u128;
    b2_compress(&mut h, &last, counter, true);
    let mut out: Vec<u8> = h.iter().flat_map(|w| w.to_le_bytes()).collect();
    out.truncate(size);
    out
}

// --- HMAC-SHA256, PBKDF2 and scrypt ---------------------------------------------------------------------------------

fn hmac_sha256(key: &[u8], parts: &[&[u8]]) -> [u8; 32] {
    let mut block = [0u8; 64];
    if key.len() > 64 {
        block[..32].copy_from_slice(&thoron_common::sha256::digest(key));
    } else {
        block[..key.len()].copy_from_slice(key);
    }
    let mut inner = Sha256::new();
    inner.update(&block.map(|b| b ^ 0x36));
    for part in parts {
        inner.update(part);
    }
    let inner = inner.finish();
    let mut outer = Sha256::new();
    outer.update(&block.map(|b| b ^ 0x5c));
    outer.update(&inner);
    block.fill(0);
    std::hint::black_box(&block);
    outer.finish()
}

/// PBKDF2-HMAC-SHA256 with one iteration (what scrypt uses).
fn pbkdf2_once(password: &[u8], salt: &[u8], length: usize) -> Vec<u8> {
    let mut out = Vec::with_capacity(length);
    let mut index: u32 = 1;
    while out.len() < length {
        let block = hmac_sha256(password, &[salt, &index.to_be_bytes()]);
        let take = (length - out.len()).min(32);
        out.extend_from_slice(&block[..take]);
        index += 1;
    }
    out
}

fn salsa20_8(b: &mut [u32; 16]) {
    let mut x = *b;
    for _ in 0..4 {
        let q = |x: &mut [u32; 16], a: usize, b: usize, c: usize, d: usize| {
            x[b] ^= x[a].wrapping_add(x[d]).rotate_left(7);
            x[c] ^= x[b].wrapping_add(x[a]).rotate_left(9);
            x[d] ^= x[c].wrapping_add(x[b]).rotate_left(13);
            x[a] ^= x[d].wrapping_add(x[c]).rotate_left(18);
        };
        q(&mut x, 0, 4, 8, 12);
        q(&mut x, 5, 9, 13, 1);
        q(&mut x, 10, 14, 2, 6);
        q(&mut x, 15, 3, 7, 11);
        q(&mut x, 0, 1, 2, 3);
        q(&mut x, 5, 6, 7, 4);
        q(&mut x, 10, 11, 8, 9);
        q(&mut x, 15, 12, 13, 14);
    }
    for (word, mixed) in b.iter_mut().zip(x) {
        *word = word.wrapping_add(mixed);
    }
}

/// scrypt's BlockMix of `input` (2r blocks of 16 words) into `output`.
fn block_mix(input: &[u32], output: &mut [u32], r: usize) {
    let mut x = [0u32; 16];
    x.copy_from_slice(&input[(2 * r - 1) * 16..]);
    for i in 0..2 * r {
        for (word, other) in x.iter_mut().zip(&input[i * 16..i * 16 + 16]) {
            *word ^= other;
        }
        salsa20_8(&mut x);
        // the even blocks first, then the odd ones
        let at = if i % 2 == 0 { i / 2 } else { r + i / 2 };
        output[at * 16..at * 16 + 16].copy_from_slice(&x);
    }
}

/// The largest memory scrypt may take, as Python's `maxmem=2**30` (OpenSSL counts 128 r (n + p + 2) bytes).
const MAX_MEMORY: u128 = 1 << 30;

/// `hashlib.scrypt(password, salt=salt, n=n, r=r, p=p, dklen=length, maxmem=2**30)`; the error is the text of
/// Python's ValueError.
pub fn scrypt(password: &[u8], salt: &[u8], n: u64, r: usize, p: usize, length: usize) -> Result<Vec<u8>, String> {
    if n < 2 || !n.is_power_of_two() || r == 0 || p == 0 {
        return Err("Invalid parameter combination for n, r, p, maxmem.".into());
    }
    if 128 * r as u128 * (n as u128 + 2) + 128 * r as u128 * p as u128 > MAX_MEMORY {
        return Err("[digital envelope routines] memory limit exceeded".into());
    }
    let words = 32 * r;
    let mut b: Vec<u32> = pbkdf2_once(password, salt, 128 * r * p)
        .chunks_exact(4)
        .map(|c| u32::from_le_bytes([c[0], c[1], c[2], c[3]]))
        .collect();
    let n = n as usize;
    let mut v = vec![0u32; words * n];
    let mut x = vec![0u32; words];
    let mut y = vec![0u32; words];
    for chunk in b.chunks_exact_mut(words) {
        x.copy_from_slice(chunk);
        for i in 0..n {
            v[i * words..(i + 1) * words].copy_from_slice(&x);
            block_mix(&x, &mut y, r);
            std::mem::swap(&mut x, &mut y);
        }
        for _ in 0..n {
            let j = x[(2 * r - 1) * 16] as usize & (n - 1);
            for (word, other) in x.iter_mut().zip(&v[j * words..(j + 1) * words]) {
                *word ^= other;
            }
            block_mix(&x, &mut y, r);
            std::mem::swap(&mut x, &mut y);
        }
        chunk.copy_from_slice(&x);
    }
    v.fill(0);
    x.fill(0);
    y.fill(0);
    let mut bytes: Vec<u8> = b.iter().flat_map(|w| w.to_le_bytes()).collect();
    b.fill(0);
    let out = pbkdf2_once(password, &bytes, length);
    bytes.fill(0);
    std::hint::black_box((&v, &x, &y, &b, &bytes));
    Ok(out)
}

// --- AES-256 and GCM ------------------------------------------------------------------------------------------------

/// Multiplication by x in GF(2^8), without a branch.
fn xtime(b: u8) -> u8 {
    (b << 1) ^ (0x1b & 0u8.wrapping_sub(b >> 7))
}

fn gf_mul(mut a: u8, mut b: u8) -> u8 {
    let mut p = 0u8;
    for _ in 0..8 {
        p ^= a & 0u8.wrapping_sub(b & 1);
        a = xtime(a);
        b >>= 1;
    }
    p
}

/// The S-box computed (the inverse as x^254, then the affine map), so that no table is indexed by a secret.
fn sub_byte(x: u8) -> u8 {
    let x2 = gf_mul(x, x);
    let x3 = gf_mul(x2, x);
    let x6 = gf_mul(x3, x3);
    let x12 = gf_mul(x6, x6);
    let x15 = gf_mul(x12, x3);
    let x30 = gf_mul(x15, x15);
    let x60 = gf_mul(x30, x30);
    let x120 = gf_mul(x60, x60);
    let x126 = gf_mul(x120, x6);
    let x127 = gf_mul(x126, x);
    let inverse = gf_mul(x127, x127);
    inverse ^ inverse.rotate_left(1) ^ inverse.rotate_left(2) ^ inverse.rotate_left(3) ^ inverse.rotate_left(4) ^ 0x63
}

/// AES-256 with its 15 round keys.
pub struct Aes256 {
    round_keys: [[u8; 16]; 15],
}

impl Aes256 {
    pub fn new(key: &[u8; 32]) -> Aes256 {
        let mut w = [[0u8; 4]; 60];
        for (i, word) in w.iter_mut().take(8).enumerate() {
            word.copy_from_slice(&key[4 * i..4 * i + 4]);
        }
        let mut rcon = 1u8;
        for i in 8..60 {
            let mut t = w[i - 1];
            if i % 8 == 0 {
                t = [sub_byte(t[1]) ^ rcon, sub_byte(t[2]), sub_byte(t[3]), sub_byte(t[0])];
                rcon = xtime(rcon);
            } else if i % 8 == 4 {
                t = t.map(sub_byte);
            }
            for k in 0..4 {
                w[i][k] = w[i - 8][k] ^ t[k];
            }
        }
        let mut round_keys = [[0u8; 16]; 15];
        for (r, round) in round_keys.iter_mut().enumerate() {
            for c in 0..4 {
                round[4 * c..4 * c + 4].copy_from_slice(&w[4 * r + c]);
            }
        }
        w = [[0; 4]; 60];
        std::hint::black_box(&w);
        Aes256 { round_keys }
    }

    pub fn encrypt_block(&self, block: &mut [u8; 16]) {
        let add = |s: &mut [u8; 16], k: &[u8; 16]| {
            for (a, b) in s.iter_mut().zip(k) {
                *a ^= b;
            }
        };
        add(block, &self.round_keys[0]);
        for (round, key) in self.round_keys.iter().enumerate().skip(1) {
            for byte in block.iter_mut() {
                *byte = sub_byte(*byte);
            }
            // shift rows: row r of column c moves to column c - r
            let s = *block;
            for c in 0..4 {
                for r in 0..4 {
                    block[4 * c + r] = s[4 * ((c + r) % 4) + r];
                }
            }
            if round < 14 {
                for c in 0..4 {
                    let col = [block[4 * c], block[4 * c + 1], block[4 * c + 2], block[4 * c + 3]];
                    let all = col[0] ^ col[1] ^ col[2] ^ col[3];
                    for r in 0..4 {
                        block[4 * c + r] = col[r] ^ all ^ xtime(col[r] ^ col[(r + 1) % 4]);
                    }
                }
            }
            add(block, key);
        }
    }
}

impl Drop for Aes256 {
    fn drop(&mut self) {
        self.round_keys = [[0; 16]; 15];
        std::hint::black_box(&self.round_keys);
    }
}

/// Multiplication in GF(2^128) as GCM defines it (bits reflected), without a branch on the values.
fn gf128_mul(x: u128, y: u128) -> u128 {
    let mut z = 0u128;
    let mut v = y;
    for i in 0..128 {
        let bit = (x >> (127 - i)) & 1;
        z ^= v & 0u128.wrapping_sub(bit);
        let low = v & 1;
        v = (v >> 1) ^ ((0xe1u128 << 120) & 0u128.wrapping_sub(low));
    }
    z
}

fn ghash(h: u128, aad: &[u8], text: &[u8]) -> u128 {
    let mut y = 0u128;
    for part in [aad, text] {
        for chunk in part.chunks(16) {
            let mut block = [0u8; 16];
            block[..chunk.len()].copy_from_slice(chunk);
            y = gf128_mul(y ^ u128::from_be_bytes(block), h);
        }
    }
    let lengths = ((aad.len() as u128 * 8) << 64) | (text.len() as u128 * 8);
    gf128_mul(y ^ lengths, h)
}

fn ctr(aes: &Aes256, j0: &[u8; 16], data: &mut [u8]) {
    let mut counter = u32::from_be_bytes([j0[12], j0[13], j0[14], j0[15]]);
    for chunk in data.chunks_mut(16) {
        counter = counter.wrapping_add(1);
        let mut stream = *j0;
        stream[12..].copy_from_slice(&counter.to_be_bytes());
        aes.encrypt_block(&mut stream);
        for (byte, key) in chunk.iter_mut().zip(stream) {
            *byte ^= key;
        }
    }
}

fn tag(aes: &Aes256, j0: &[u8; 16], aad: &[u8], ciphertext: &[u8]) -> [u8; 16] {
    let mut h = [0u8; 16];
    aes.encrypt_block(&mut h);
    let s = ghash(u128::from_be_bytes(h), aad, ciphertext);
    let mut first = *j0;
    aes.encrypt_block(&mut first);
    (u128::from_be_bytes(first) ^ s).to_be_bytes()
}

fn first_counter(nonce: &[u8; 12]) -> [u8; 16] {
    let mut j0 = [0u8; 16];
    j0[..12].copy_from_slice(nonce);
    j0[15] = 1;
    j0
}

/// `AESGCM(key).encrypt(nonce, plaintext, aad)`: the ciphertext, then the 16-byte tag.
pub fn aes_gcm_encrypt(key: &[u8; 32], nonce: &[u8; 12], plaintext: &[u8], aad: &[u8]) -> Vec<u8> {
    let aes = Aes256::new(key);
    let j0 = first_counter(nonce);
    let mut out = plaintext.to_vec();
    ctr(&aes, &j0, &mut out);
    let t = tag(&aes, &j0, aad, &out);
    out.extend_from_slice(&t);
    out
}

/// `AESGCM(key).decrypt(nonce, data, aad)`: the plaintext, or None when the tag does not hold (InvalidTag).
pub fn aes_gcm_decrypt(key: &[u8; 32], nonce: &[u8; 12], data: &[u8], aad: &[u8]) -> Option<Vec<u8>> {
    if data.len() < 16 {
        return None;
    }
    let (ciphertext, given) = data.split_at(data.len() - 16);
    let aes = Aes256::new(key);
    let j0 = first_counter(nonce);
    let want = tag(&aes, &j0, aad, ciphertext);
    let differ = want.iter().zip(given).fold(0u8, |acc, (a, b)| acc | (a ^ b));
    if differ != 0 {
        return None;
    }
    let mut out = ciphertext.to_vec();
    ctr(&aes, &j0, &mut out);
    Some(out)
}

// --- CRC-32 ---------------------------------------------------------------------------------------------------------

/// CRC-32 as zip computes it (bit by bit, without a table).
pub fn crc32(data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for byte in data {
        crc ^= *byte as u32;
        for _ in 0..8 {
            crc = (crc >> 1) ^ (0xEDB8_8320 & 0u32.wrapping_sub(crc & 1));
        }
    }
    !crc
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex(bytes: &[u8]) -> String {
        bytes.iter().map(|b| format!("{b:02x}")).collect()
    }

    #[test]
    fn blake2b_as_python_s_hashlib() {
        let data: Vec<u8> = (0..768).map(|i| i as u8).collect();
        for (input, size, want) in [
            (
                &b""[..],
                64,
                "786a02f742015903c6c6fd852552d272912f4740e15847618a86e217f71f5419d25e1031afee585313896444934eb04b\
                 903a685b1448b755d56f701afe9be2ce",
            ),
            (
                b"abc",
                64,
                "ba80a53f981c4d0d6a2797b69f12f6e94c212f14685ac4b74b12bb6fdbffa2d17d87c5392aab792dc252d5de4533cc95\
                 18d38aa8dbf1925ab92386edd4009923",
            ),
            (
                &data,
                64,
                "323e97a7a859ee63c9013debb0ca995811e73117a2f574723416e596ebc184e37a59b66d2f597df4a7c1b0d1d41a1a7f\
                 28774f46a6864d56c57b9d6c5f7302fb",
            ),
            (
                b"abc",
                32,
                "bddd813c634239723171ef3fee98579b94964e3bb1cb3e427262c8c068d52319",
            ),
            (
                &data[..129],
                32,
                "f7f3c46ba2564ff4c4c162da1f5b605f9f1c4aa6a20652a9f9a337c1a2f5b9c9",
            ),
            (
                &data[..128],
                32,
                "c3582f71ebb2be66fa5dd750f80baae97554f3b015663c8be377cfcb2488c1d1",
            ),
        ] {
            assert_eq!(hex(&blake2b(input, size)), want, "{size} {}", input.len());
        }
    }

    #[test]
    fn scrypt_as_rfc_7914_and_python() {
        assert_eq!(
            hex(&scrypt(b"", b"", 16, 1, 1, 64).unwrap()),
            "77d6576238657b203b19ca42c18a0497f16b4844e3074ae8dfdffa3fede21442fcd0069ded0948f8326a753a0fc81f17e8d3\
             e0fb2e0d3628cf35e20c38d18906"
        );
        assert_eq!(
            hex(&scrypt(b"password", b"NaCl", 1024, 8, 16, 64).unwrap()),
            "fdbabe1c9d3472007856e7190d01e9fe7c6ad7cbc8237830e77376634b3731622eaf30d92e22a3886ff109279d9830dac727\
             afb94a83ee6d8360cbdfa2cc0640"
        );
        let salt: Vec<u8> = (0..16).collect();
        assert_eq!(
            hex(&scrypt(b"correct horse battery staple again", &salt, 1 << 14, 8, 1, 32).unwrap()),
            "58b6bcdac100b61c984cb47a79f2ac1f3499c3a65cc9d023d7b09ea41b5225d3"
        );
        assert_eq!(
            scrypt(b"x", &[0; 16], 1 << 20, 8, 1, 32),
            Err("[digital envelope routines] memory limit exceeded".into())
        );
        // passphrases of 64 bytes and more: HMAC hashes such a key first (values Python's hashlib made)
        for (password, want) in [
            (
                "72947609eff416bffdb21dd95ae517d238b57922b54ff358e3fe6911d31417aa9a08c215119821cca51fe85f128d68da437\
                 f6366957b6b2474ee4973e48499",
                "2a01510f6d8f66d028efeb767c73ea31442ca5b6434b8250409cfca3722ecaea",
            ),
            (
                "9017562049c8285d91497943d5a5ce0345d5bf029c871261c4e8fea7986cf459d9e7613e50c6755ef79a59239c035a223\
                 9ff0793354e727ff462f8417e4fce65",
                "3d6aab7de72e4bc8ad0a38eb19e4c0236435d1da79e665ec7b28b1f4ec5a1775",
            ),
            (
                "fc6c1a66b76e68dffef34ac5af0358cde0c68026b9a2c2827d659c38a48479d20eeeb5193662a6b641898d35df605117e\
                 ad96d9a1ec0df627de04b136223dc2605",
                "57c25881cd65f87823ca782916c73bf3619c7c9675d6a8dc9a82ed57df12abb8",
            ),
            (
                "a4acbd6595a6615835da69268cf64011f4e42d05ed85e12419be339856367d6349eb95b47e14e491c4fac0b52bf38eee9\
                 0997d03e74bdae111d0f59ff6485a50e08d210f8380b75877a3414cb75c1d2c1f21ac1ac5680641c002baf0d7a16ba3d\
                 05426e4",
                "3ca1b5dd382f5f237a2140e31254dd0150bcfe5e0428a3ceda3a6b1d74adc22d",
            ),
        ] {
            let password: Vec<u8> = (0..password.len())
                .step_by(2)
                .map(|i| u8::from_str_radix(&password[i..i + 2], 16).unwrap())
                .collect();
            assert_eq!(
                hex(&scrypt(&password, b"salt", 16, 1, 1, 32).unwrap()),
                want,
                "{}",
                password.len()
            );
        }
    }

    #[test]
    fn aes_and_gcm_as_the_standards_and_python() {
        // FIPS 197, appendix C.3
        let key: [u8; 32] = std::array::from_fn(|i| i as u8);
        let mut block: [u8; 16] = std::array::from_fn(|i| (i as u8) * 0x11);
        Aes256::new(&key).encrypt_block(&mut block);
        assert_eq!(hex(&block), "8ea2b7ca516745bfeafc49904b496089");
        // GCM's own test cases 13 and 14 (a key of zeros)
        assert_eq!(
            hex(&aes_gcm_encrypt(&[0; 32], &[0; 12], b"", b"")),
            "530f8afbc74536b9a963b4f1c4cb738b"
        );
        assert_eq!(
            hex(&aes_gcm_encrypt(&[0; 32], &[0; 12], &[0; 16], b"")),
            "cea7403d4d606b6e074ec5d3baf39d18d0d1c8a799996bf0265b98b5d48ab919"
        );
        // values Python's cryptography made
        let nonce: [u8; 12] = std::array::from_fn(|i| 100 + i as u8);
        for (n, want) in [
            (0, "9a5d020d3da525392b3b1ac4b772fa1b"),
            (1, "4b3c4bfd649be15092506537f9a371a79a"),
            (15, "4b11cf7e66cf7baa052016b88d3b0f5873ff7a345bd232f3fd27f3598739cb"),
            (17, "4b11cf7e66cf7baa052016b88d3b0f9131bbd83edc397e77d0cca9477d531fe9bf"),
            (
                100,
                "4b11cf7e66cf7baa052016b88d3b0f9131b8878204fa6ed60c6315883c6d70947703b138b3149610e6d1510fca7c8f834801\
                 f98f4f3c3cac71633576482f1036cb460ad609add6f1706de453069414ca57425e7ce893d0a2b4834f44fc9ddbcd2ddb23c6\
                 28a547ac53b8e03b7adc098c13de7846",
            ),
        ] {
            let plain: Vec<u8> = (0..n).map(|i| ((i * 7 + 3) % 256) as u8).collect();
            let aad = [&b"THORON-KEYS\n"[..], &vec![0u8; n % 5]].concat();
            let sealed = aes_gcm_encrypt(&key, &nonce, &plain, &aad);
            assert_eq!(hex(&sealed), want, "{n}");
            assert_eq!(aes_gcm_decrypt(&key, &nonce, &sealed, &aad), Some(plain.clone()));
            let mut changed = sealed.clone();
            let last = changed.len() - 1;
            changed[last] ^= 1;
            assert_eq!(aes_gcm_decrypt(&key, &nonce, &changed, &aad), None);
            assert_eq!(aes_gcm_decrypt(&key, &nonce, &sealed, b"THORON-KEYS\r"), None);
        }
        assert_eq!(aes_gcm_decrypt(&key, &nonce, &[0; 15], b""), None);
    }

    #[test]
    fn crc32_as_zip_s() {
        assert_eq!(crc32(b"123456789"), 0xCBF43926);
        assert_eq!(crc32(b""), 0);
    }
}
