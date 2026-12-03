// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! Base64 as Python's `base64` module does it: `b64encode`, and `b64decode` with its refusals and its own words
//! for them, with `validate=True` (strict: only the alphabet and the padding at the end) or without (anything
//! outside the alphabet is skipped).

const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// `base64.b64encode(data)`.
pub fn encode(data: &[u8]) -> String {
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for chunk in data.chunks(3) {
        let b = [chunk[0], *chunk.get(1).unwrap_or(&0), *chunk.get(2).unwrap_or(&0)];
        let n = ((b[0] as u32) << 16) | ((b[1] as u32) << 8) | b[2] as u32;
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(ALPHABET[((n >> (18 - 6 * i)) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

fn value(c: u8) -> Option<u8> {
    match c {
        b'A'..=b'Z' => Some(c - b'A'),
        b'a'..=b'z' => Some(c - b'a' + 26),
        b'0'..=b'9' => Some(c - b'0' + 52),
        b'+' => Some(62),
        b'/' => Some(63),
        _ => None,
    }
}

/// `base64.b64decode(text, validate=strict)` of a string: the bytes, or the message of Python's ValueError.
pub fn decode_text(text: &str, strict: bool) -> Result<Vec<u8>, String> {
    if !text.is_ascii() {
        return Err("string argument should contain only ASCII characters".into());
    }
    decode(text.as_bytes(), strict)
}

/// `base64.b64decode(data, validate=strict)` of bytes (binascii's `a2b_base64`).
pub fn decode(data: &[u8], strict: bool) -> Result<Vec<u8>, String> {
    if strict && data.first() == Some(&b'=') {
        return Err("Leading padding not allowed".into());
    }
    let mut out = Vec::with_capacity(data.len() / 4 * 3);
    let (mut quad, mut left, mut pads, mut padding) = (0u8, 0u8, 0u8, false);
    for (i, &c) in data.iter().enumerate() {
        if c == b'=' {
            padding = true;
            if strict && quad == 0 {
                return Err("Excess padding not allowed".into());
            }
            if quad >= 2 {
                pads += 1;
                if quad + pads >= 4 {
                    if strict && i + 1 < data.len() {
                        return Err("Excess data after padding".into());
                    }
                    return Ok(out);
                }
            }
            continue;
        }
        let Some(v) = value(c) else {
            if strict {
                return Err("Only base64 data is allowed".into());
            }
            continue;
        };
        if strict && padding {
            return Err("Discontinuous padding not allowed".into());
        }
        pads = 0;
        match quad {
            0 => {
                quad = 1;
                left = v;
            }
            1 => {
                quad = 2;
                out.push((left << 2) | (v >> 4));
                left = v & 0x0f;
            }
            2 => {
                quad = 3;
                out.push((left << 4) | (v >> 2));
                left = v & 0x03;
            }
            _ => {
                quad = 0;
                out.push((left << 6) | v);
                left = 0;
            }
        }
    }
    match quad {
        0 => Ok(out),
        1 => Err(format!(
            "Invalid base64-encoded string: number of data characters ({}) cannot be 1 more than a multiple of 4",
            out.len() / 3 * 4 + 1
        )),
        _ => Err("Incorrect padding".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn python_s_answers_strict_and_not() {
        // (text, validate=True, validate=False) as Python 3.12 answers: the bytes in hex, or the message
        let invalid = |n: usize| {
            format!(
                "ERR Invalid base64-encoded string: number of data characters ({n}) cannot be 1 more than a \
                 multiple of 4"
            )
        };
        let cases: Vec<(&str, String, String)> = vec![
            ("", "".into(), "".into()),
            ("=", "ERR Leading padding not allowed".into(), "".into()),
            ("A", invalid(1), invalid(1)),
            ("AA", "ERR Incorrect padding".into(), "ERR Incorrect padding".into()),
            ("AAAA", "000000".into(), "000000".into()),
            ("AA==", "00".into(), "00".into()),
            ("AA=", "ERR Incorrect padding".into(), "ERR Incorrect padding".into()),
            ("AAA=", "0000".into(), "0000".into()),
            ("A===", invalid(1), invalid(1)),
            (
                "AA=A",
                "ERR Discontinuous padding not allowed".into(),
                "ERR Incorrect padding".into(),
            ),
            ("AAAA=", "ERR Excess padding not allowed".into(), "000000".into()),
            ("AA==A", "ERR Excess data after padding".into(), "00".into()),
            ("AA==\n", "ERR Excess data after padding".into(), "00".into()),
            ("AAAA====", "ERR Excess padding not allowed".into(), "000000".into()),
            (
                "A=AA",
                "ERR Discontinuous padding not allowed".into(),
                "ERR Incorrect padding".into(),
            ),
            (
                "AA =",
                "ERR Only base64 data is allowed".into(),
                "ERR Incorrect padding".into(),
            ),
            ("AA\n==", "ERR Only base64 data is allowed".into(), "00".into()),
            ("AAAAA", invalid(5), invalid(5)),
            ("Zm9v!", "ERR Only base64 data is allowed".into(), "666f6f".into()),
            ("Zm9v\n", "ERR Only base64 data is allowed".into(), "666f6f".into()),
            ("===", "ERR Leading padding not allowed".into(), "".into()),
            ("AAA==", "ERR Excess data after padding".into(), "0000".into()),
            ("AAAAA=", invalid(5), invalid(5)),
            ("AAAAAA==", "00000000".into(), "00000000".into()),
            ("AAAA=A", "ERR Excess padding not allowed".into(), invalid(5)),
        ];
        let shown = |r: Result<Vec<u8>, String>| match r {
            Ok(bytes) => bytes.iter().map(|b| format!("{b:02x}")).collect(),
            Err(message) => format!("ERR {message}"),
        };
        for (text, strict, loose) in cases {
            assert_eq!(shown(decode_text(text, true)), strict, "{text:?} strict");
            assert_eq!(shown(decode_text(text, false)), loose, "{text:?}");
        }
        assert_eq!(
            decode_text("\u{e9}AAA", true),
            Err("string argument should contain only ASCII characters".into())
        );
        for data in [&b""[..], b"f", b"fo", b"foo", b"foob", b"fooba", b"foobar"] {
            assert_eq!(decode_text(&encode(data), true).unwrap(), data);
        }
        assert_eq!(encode(b"foobar"), "Zm9vYmFy");
        assert_eq!(encode(b"fo"), "Zm8=");
    }
}
