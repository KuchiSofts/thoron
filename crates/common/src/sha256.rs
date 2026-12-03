// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! SHA-256 (FIPS 180-4), to check that every copied file is the same as its original. The processor's own SHA
//! instructions do the rounds where it has them (x86-64 since Intel Ice Lake and AMD Zen), the portable rounds
//! everywhere else; both give the same digest, and the tests hold them to the standard's examples and to each
//! other.

use std::fs::File;
use std::io::{self, Read};
use std::path::Path;

pub type Digest = [u8; 32];

const K: [u32; 64] = [
    0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5, 0xd807aa98,
    0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786,
    0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8,
    0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13,
    0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819,
    0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a,
    0x5b9cca4f, 0x682e6ff3, 0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
    0xc67178f2,
];

const START: [u32; 8] = [
    0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19,
];

/// A digest being made, fed in pieces.
pub struct Sha256 {
    state: [u32; 8],
    block: [u8; 64],
    filled: usize,
    length: u64,
    // only x86-64 has a second way so far
    #[cfg_attr(not(target_arch = "x86_64"), allow(dead_code))]
    instructions: bool,
}

impl Default for Sha256 {
    fn default() -> Self {
        Self::new()
    }
}

impl Sha256 {
    /// The processor's SHA instructions when it has them.
    pub fn new() -> Self {
        Self::with(cpu_has_sha())
    }

    /// The portable rounds alone (the tests compare the two).
    pub fn portable() -> Self {
        Self::with(false)
    }

    fn with(instructions: bool) -> Self {
        Sha256 {
            state: START,
            block: [0; 64],
            filled: 0,
            length: 0,
            instructions,
        }
    }

    pub fn update(&mut self, mut data: &[u8]) {
        self.length = self.length.wrapping_add(data.len() as u64);
        if self.filled > 0 {
            let take = (64 - self.filled).min(data.len());
            self.block[self.filled..self.filled + take].copy_from_slice(&data[..take]);
            self.filled += take;
            data = &data[take..];
            if self.filled < 64 {
                return;
            }
            let block = self.block;
            self.compress(&block);
            self.filled = 0;
        }
        let whole = data.len() / 64 * 64;
        self.compress(&data[..whole]);
        let rest = &data[whole..];
        self.block[..rest.len()].copy_from_slice(rest);
        self.filled = rest.len();
    }

    pub fn finish(mut self) -> Digest {
        let bits = self.length.wrapping_mul(8);
        // 0x80, zeros up to 56 bytes into a block, then the length in bits
        let mut tail = [0u8; 128];
        tail[..self.filled].copy_from_slice(&self.block[..self.filled]);
        tail[self.filled] = 0x80;
        let end = if self.filled < 56 { 64 } else { 128 };
        tail[end - 8..end].copy_from_slice(&bits.to_be_bytes());
        self.compress(&tail[..end]);
        let mut out = [0u8; 32];
        for (chunk, word) in out.chunks_exact_mut(4).zip(self.state) {
            chunk.copy_from_slice(&word.to_be_bytes());
        }
        out
    }

    /// `data` is whole 64-byte blocks.
    fn compress(&mut self, data: &[u8]) {
        if data.is_empty() {
            return;
        }
        #[cfg(target_arch = "x86_64")]
        if self.instructions {
            // SAFETY: `instructions` is true only when cpu_has_sha() found every feature the function needs.
            unsafe { x86::compress(&mut self.state, data) };
            return;
        }
        compress_portable(&mut self.state, data);
    }
}

/// The digest of `data`.
pub fn digest(data: &[u8]) -> Digest {
    let mut hasher = Sha256::new();
    hasher.update(data);
    hasher.finish()
}

/// The digest of the file at `path`, read 1 MiB at a time.
pub fn file(path: &Path) -> io::Result<Digest> {
    let mut input = File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0u8; 1 << 20];
    loop {
        match input.read(&mut buffer) {
            Ok(0) => return Ok(hasher.finish()),
            Ok(read) => hasher.update(&buffer[..read]),
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(error) => return Err(error),
        }
    }
}

/// `digest` as lowercase hex, as Python's hexdigest() writes it.
pub fn hex(digest: &Digest) -> String {
    digest.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn cpu_has_sha() -> bool {
    #[cfg(target_arch = "x86_64")]
    {
        std::arch::is_x86_feature_detected!("sha")
            && std::arch::is_x86_feature_detected!("sse2")
            && std::arch::is_x86_feature_detected!("ssse3")
            && std::arch::is_x86_feature_detected!("sse4.1")
    }
    #[cfg(not(target_arch = "x86_64"))]
    {
        false
    }
}

fn compress_portable(state: &mut [u32; 8], data: &[u8]) {
    for block in data.chunks_exact(64) {
        let mut w = [0u32; 64];
        for (word, bytes) in w.iter_mut().zip(block.chunks_exact(4)) {
            *word = u32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16].wrapping_add(s0).wrapping_add(w[i - 7]).wrapping_add(s1);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut h] = *state;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let choice = (e & f) ^ (!e & g);
            let t1 = h
                .wrapping_add(s1)
                .wrapping_add(choice)
                .wrapping_add(K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let majority = (a & b) ^ (a & c) ^ (b & c);
            let t2 = s0.wrapping_add(majority);
            h = g;
            g = f;
            f = e;
            e = d.wrapping_add(t1);
            d = c;
            c = b;
            b = a;
            a = t1.wrapping_add(t2);
        }
        for (word, add) in state.iter_mut().zip([a, b, c, d, e, f, g, h]) {
            *word = word.wrapping_add(add);
        }
    }
}

#[cfg(target_arch = "x86_64")]
mod x86 {
    use super::K;
    use std::arch::x86_64::*;

    /// Four rounds: the message words of `w` plus their constants.
    macro_rules! rounds4 {
        ($abef:ident, $cdgh:ident, $w:expr, $i:expr) => {{
            let k = _mm_loadu_si128(K.as_ptr().add(4 * $i) as *const __m128i);
            let t1 = _mm_add_epi32($w, k);
            $cdgh = _mm_sha256rnds2_epu32($cdgh, $abef, t1);
            let t2 = _mm_shuffle_epi32(t1, 0x0E);
            $abef = _mm_sha256rnds2_epu32($abef, $cdgh, t2);
        }};
    }

    /// The next four message words from the sixteen before them, then their four rounds.
    macro_rules! schedule_rounds4 {
        ($abef:ident, $cdgh:ident, $w0:expr, $w1:expr, $w2:expr, $w3:expr, $w4:expr, $i:expr) => {{
            let t1 = _mm_sha256msg1_epu32($w0, $w1);
            let t2 = _mm_alignr_epi8($w3, $w2, 4);
            $w4 = _mm_sha256msg2_epu32(_mm_add_epi32(t1, t2), $w3);
            rounds4!($abef, $cdgh, $w4, $i);
        }};
    }

    /// # Safety
    /// The processor must have SHA, SSE2, SSSE3 and SSE4.1, and `data` must be whole 64-byte blocks.
    #[target_feature(enable = "sha,sse2,ssse3,sse4.1")]
    pub unsafe fn compress(state: &mut [u32; 8], data: &[u8]) {
        unsafe {
            // each 32-bit word of the message is big-endian
            let swap = _mm_set_epi64x(0x0c0d_0e0f_0809_0a0b, 0x0405_0607_0001_0203);
            let dcba = _mm_loadu_si128(state.as_ptr() as *const __m128i);
            let hgfe = _mm_loadu_si128(state.as_ptr().add(4) as *const __m128i);
            let cdab = _mm_shuffle_epi32(dcba, 0xB1);
            let efgh = _mm_shuffle_epi32(hgfe, 0x1B);
            let mut abef = _mm_alignr_epi8(cdab, efgh, 8);
            let mut cdgh = _mm_blend_epi16(efgh, cdab, 0xF0);
            for block in data.chunks_exact(64) {
                let (abef_before, cdgh_before) = (abef, cdgh);
                let at = block.as_ptr() as *const __m128i;
                let mut w0 = _mm_shuffle_epi8(_mm_loadu_si128(at), swap);
                let mut w1 = _mm_shuffle_epi8(_mm_loadu_si128(at.add(1)), swap);
                let mut w2 = _mm_shuffle_epi8(_mm_loadu_si128(at.add(2)), swap);
                let mut w3 = _mm_shuffle_epi8(_mm_loadu_si128(at.add(3)), swap);
                let mut w4;
                rounds4!(abef, cdgh, w0, 0);
                rounds4!(abef, cdgh, w1, 1);
                rounds4!(abef, cdgh, w2, 2);
                rounds4!(abef, cdgh, w3, 3);
                schedule_rounds4!(abef, cdgh, w0, w1, w2, w3, w4, 4);
                schedule_rounds4!(abef, cdgh, w1, w2, w3, w4, w0, 5);
                schedule_rounds4!(abef, cdgh, w2, w3, w4, w0, w1, 6);
                schedule_rounds4!(abef, cdgh, w3, w4, w0, w1, w2, 7);
                schedule_rounds4!(abef, cdgh, w4, w0, w1, w2, w3, 8);
                schedule_rounds4!(abef, cdgh, w0, w1, w2, w3, w4, 9);
                schedule_rounds4!(abef, cdgh, w1, w2, w3, w4, w0, 10);
                schedule_rounds4!(abef, cdgh, w2, w3, w4, w0, w1, 11);
                schedule_rounds4!(abef, cdgh, w3, w4, w0, w1, w2, 12);
                schedule_rounds4!(abef, cdgh, w4, w0, w1, w2, w3, 13);
                schedule_rounds4!(abef, cdgh, w0, w1, w2, w3, w4, 14);
                schedule_rounds4!(abef, cdgh, w1, w2, w3, w4, w0, 15);
                abef = _mm_add_epi32(abef, abef_before);
                cdgh = _mm_add_epi32(cdgh, cdgh_before);
            }
            let feba = _mm_shuffle_epi32(abef, 0x1B);
            let dchg = _mm_shuffle_epi32(cdgh, 0xB1);
            let dcba = _mm_blend_epi16(feba, dchg, 0xF0);
            let hgef = _mm_alignr_epi8(dchg, feba, 8);
            _mm_storeu_si128(state.as_mut_ptr() as *mut __m128i, dcba);
            _mm_storeu_si128(state.as_mut_ptr().add(4) as *mut __m128i, hgef);
        }
    }
}
