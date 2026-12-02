// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! Base64 as the Python tool used it: `base64.b64encode` and `base64.b64decode(text, validate=True)`.

const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

fn sextet(c: u8) -> Option<u32> {
    ALPHABET.iter().position(|&a| a == c).map(|at| at as u32)
}

/// `base64.b64encode(data)`: the standard alphabet, padded with '='.
pub fn encode(data: &[u8]) -> String {
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for chunk in data.chunks(3) {
        let n = chunk
            .iter()
            .enumerate()
            .fold(0u32, |n, (i, b)| n | u32::from(*b) << (16 - 8 * i));
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(ALPHABET[(n >> (18 - 6 * i) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

/// `base64.b64decode(text, validate=True)`: only the standard alphabet and at most two '=' at the end; the data
/// characters must make whole groups, or end with the padding a short last group needs (the bits left over in it
/// are not checked, as Python does not check them). None where Python raises.
pub fn decode(text: &str) -> Option<Vec<u8>> {
    let bytes = text.as_bytes();
    let data_len = bytes.iter().position(|&b| b == b'=').unwrap_or(bytes.len());
    let (data, pads) = bytes.split_at(data_len);
    if pads.len() > 2 || pads.iter().any(|&b| b != b'=') {
        return None;
    }
    let mut out = Vec::with_capacity(data.len() / 4 * 3 + 2);
    let mut n = 0u32;
    for (i, &c) in data.iter().enumerate() {
        n = n << 6 | sextet(c)?;
        if i % 4 == 3 {
            out.extend_from_slice(&[(n >> 16) as u8, (n >> 8) as u8, n as u8]);
            n = 0;
        }
    }
    match (data.len() % 4, pads.len()) {
        (0, _) => {}
        (2, 2) => out.push((n >> 4) as u8),
        (3, 1 | 2) => out.extend_from_slice(&[(n >> 10) as u8, (n >> 2) as u8]),
        _ => return None,
    }
    Some(out)
}
