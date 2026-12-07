// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! X-notifier's file of accounts ("chrome.xn"), written and read, for the checks (ROADMAP P5.80).
//!
//! Thoron M-Notifier reads the file X-notifier exports. The checks need such a file with made-up accounts, so
//! this writes one in the same form, and reads one back:
//!
//! ```text
//! [---<info>---]              a line: the file's token (digits), encrypted
//! [---<preferences>---]       lines of name, kind (0 text, 1 number, 2 yes or no) and value, tab-separated;
//!                             "accounts.[<kind>#<user>].<name>" is a setting of one account
//! [---<accounts>---]          a line for each account: kind, user, password and the token, tab-separated,
//!                             encrypted
//! [------]
//! ```
//!
//! An encrypted line is base64 of 8 bytes (where the counter starts) and the text in AES counter mode. The key is
//! the passphrase's first 32 bytes (UTF-8, filled up with zeros) encrypted once with themselves as the key, and
//! those 16 bytes twice. AES itself is written out here (FIPS 197) so the tool needs nothing installed; it is for
//! test files, not for speed. The Rust port of the Python tool for these files: thoron-qa-mail's mail-xn-check writes
//! its file with it.

use regex::Regex;
use std::sync::LazyLock;

static SBOX: LazyLock<[u8; 256]> = LazyLock::new(make_sbox);

fn make_sbox() -> [u8; 256] {
    let mut sbox = [0u8; 256];
    let (mut p, mut q): (u32, u32) = (1, 1);
    loop {
        p = p ^ ((p << 1) & 0xFF) ^ if p & 0x80 != 0 { 0x1B } else { 0 };
        q ^= q << 1;
        q ^= q << 2;
        q ^= q << 4;
        q &= 0xFF;
        if q & 0x80 != 0 {
            q ^= 0x09;
        }
        let mut x = q;
        for turn in 1..=4 {
            x ^= ((q << turn) | (q >> (8 - turn))) & 0xFF;
        }
        sbox[p as usize] = (x ^ 0x63) as u8;
        if p == 1 {
            break;
        }
    }
    sbox[0] = 0x63;
    sbox
}

fn double(a: u8) -> u8 {
    if a & 0x80 != 0 {
        (a << 1) ^ 0x1B
    } else {
        a << 1
    }
}

fn expand(key: &[u8]) -> Vec<[u8; 4]> {
    let words = key.len() / 4;
    let rounds = words + 6;
    let mut w: Vec<[u8; 4]> = key.chunks_exact(4).map(|c| [c[0], c[1], c[2], c[3]]).collect();
    let mut constant = 1u8;
    for i in words..4 * (rounds + 1) {
        let mut t = w[i - 1];
        if i % words == 0 {
            t = [
                SBOX[t[1] as usize],
                SBOX[t[2] as usize],
                SBOX[t[3] as usize],
                SBOX[t[0] as usize],
            ];
            t[0] ^= constant;
            constant = double(constant);
        } else if words > 6 && i % words == 4 {
            t = t.map(|b| SBOX[b as usize]);
        }
        let before = w[i - words];
        w.push([before[0] ^ t[0], before[1] ^ t[1], before[2] ^ t[2], before[3] ^ t[3]]);
    }
    w
}

/// One 16-byte block encrypted with AES (a key of 16, 24 or 32 bytes).
pub fn aes_block(block: &[u8; 16], key: &[u8]) -> [u8; 16] {
    let w = expand(key);
    let rounds = w.len() / 4 - 1;
    let mut s: [u8; 16] = std::array::from_fn(|i| block[i] ^ w[i / 4][i % 4]);
    for r in 1..=rounds {
        s = s.map(|b| SBOX[b as usize]);
        // the rows shifted (the state is column by column)
        s = std::array::from_fn(|i| s[(i + 4 * (i % 4)) % 16]);
        if r != rounds {
            let mut mixed = [0u8; 16];
            for c in 0..4 {
                let a = &s[4 * c..4 * c + 4];
                let t = a[0] ^ a[1] ^ a[2] ^ a[3];
                for i in 0..4 {
                    mixed[4 * c + i] = a[i] ^ t ^ double(a[i] ^ a[(i + 1) % 4]);
                }
            }
            s = mixed;
        }
        s = std::array::from_fn(|i| s[i] ^ w[4 * r + i / 4][i % 4]);
    }
    s
}

/// The key of a passphrase: its first 32 bytes (UTF-8, filled up with zeros) encrypted with themselves, twice.
pub fn key_of(passphrase: &str) -> [u8; 32] {
    let mut typed = [0u8; 32];
    let bytes = passphrase.as_bytes();
    let n = bytes.len().min(32);
    typed[..n].copy_from_slice(&bytes[..n]);
    let first: [u8; 16] = typed[..16].try_into().unwrap_or([0; 16]);
    let half = aes_block(&first, &typed);
    let mut key = [0u8; 32];
    key[..16].copy_from_slice(&half);
    key[16..].copy_from_slice(&half);
    key
}

fn counter_mode(data: &[u8], start: &[u8], key: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len());
    for (n, chunk) in data.chunks(16).enumerate() {
        let mut block = [0u8; 16];
        block[..start.len().min(8)].copy_from_slice(&start[..start.len().min(8)]);
        block[8..].copy_from_slice(&(n as u64).to_be_bytes());
        let stream = aes_block(&block, key);
        out.extend(chunk.iter().zip(stream).map(|(x, y)| x ^ y));
    }
    out
}

/// `text` as a line of the file. `start`: the 8 bytes the counter starts with (X-notifier takes the time).
pub fn encrypt(text: &str, passphrase: &str, start: [u8; 8]) -> String {
    let mut raw = start.to_vec();
    raw.extend(counter_mode(text.as_bytes(), &start, &key_of(passphrase)));
    base64_encode(&raw)
}

/// A line of the file decrypted. Err: the text of Python's binascii.Error for base64 it does not take.
pub fn decrypt(line: &str, passphrase: &str) -> Result<String, String> {
    let raw = base64_decode(crate::py::strip(line))?;
    let (start, data) = raw.split_at(raw.len().min(8));
    Ok(String::from_utf8_lossy(&counter_mode(data, start, &key_of(passphrase))).into_owned())
}

/// The file's text for `accounts` (kind, user, password) and `preferences` (name, kind, value): lines ended by
/// CRLF. At most 255 accounts (each takes its number as the start of its counter).
pub fn write(
    accounts: &[(&str, &str, &str)],
    passphrase: &str,
    token: &str,
    preferences: &[(&str, i64, &str)],
) -> String {
    let mut lines = vec![
        "[---<info>---]".to_string(),
        encrypt(token, passphrase, [0; 8]),
        "[---<preferences>---]".to_string(),
    ];
    if preferences.is_empty() {
        lines.push("soundUrl\t0\t".to_string());
    }
    lines.extend(
        preferences
            .iter()
            .map(|(name, kind, value)| format!("{name}\t{kind}\t{value}")),
    );
    lines.push("[---<accounts>---]".to_string());
    for (i, (kind, user, password)) in accounts.iter().enumerate() {
        let number = u8::try_from(i + 1).expect("at most 255 accounts: bytes([n] * 8) takes no more");
        lines.push(encrypt(
            &[*kind, *user, *password, token].join("\t"),
            passphrase,
            [number; 8],
        ));
    }
    lines.push("[------]".to_string());
    lines.join("\r\n")
}

/// The default token of `write`.
pub const TOKEN: &str = "20261116";

/// What a file holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct XnFile {
    pub token: String,
    /// kind, user, password
    pub accounts: Vec<(String, String, String)>,
    /// each line's tab-separated parts
    pub preferences: Vec<Vec<String>>,
}

static DIGITS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\d+$").expect("digits"));

/// `re.findall(r"\[---(.+?)---\]\n([\s\S]+?)\n(?=\[--)", text)`: each section's name and its lines.
fn sections(text: &str) -> Vec<(String, String)> {
    let mut found = Vec::new();
    let b = text.as_bytes();
    let mut p = 0;
    'search: while p < b.len() {
        if text[p..].starts_with("[---") {
            let name_start = p + 4;
            // the shortest name (no line end in it) that is followed by "---]\n" and a body
            let mut k = name_start + 1;
            while k <= b.len() && !text[name_start..k].contains('\n') {
                if text.is_char_boundary(k) && text[k..].starts_with("---]\n") {
                    let body_start = k + 5;
                    let mut m = body_start + 1;
                    while m < b.len() {
                        if b[m] == b'\n' && text[m + 1..].starts_with("[--") && text.is_char_boundary(m) {
                            found.push((text[name_start..k].to_string(), text[body_start..m].to_string()));
                            p = m + 1;
                            continue 'search;
                        }
                        m += 1;
                    }
                }
                k += 1;
                while k < b.len() && !text.is_char_boundary(k) {
                    k += 1;
                }
            }
        }
        p += text[p..].chars().next().map_or(1, char::len_utf8);
    }
    found
}

/// What a file holds, or None when the passphrase does not open it (or it is not such a file). Err: base64 that
/// Python's decoder refuses (an exception there).
pub fn read(text: &str, passphrase: &str) -> Result<Option<XnFile>, String> {
    let mut by_name: Vec<(String, String)> = Vec::new();
    for (name, body) in sections(&text.replace("\r\n", "\n")) {
        match by_name.iter_mut().find(|(n, _)| *n == name) {
            Some(slot) => slot.1 = body,
            None => by_name.push((name, body)),
        }
    }
    let section = |name: &str| by_name.iter().find(|(n, _)| n == name).map(|(_, body)| body.as_str());
    let (Some(info), Some(lines)) = (section("<info>"), section("<accounts>")) else {
        return Ok(None);
    };
    let token = decrypt(info, passphrase)?;
    if !DIGITS.is_match(&token) {
        return Ok(None);
    }
    let mut accounts = Vec::new();
    for line in lines.split('\n') {
        let text = decrypt(line, passphrase)?;
        let parts: Vec<&str> = text.split('\t').collect();
        if parts.len() >= 4 && parts[3] == token {
            accounts.push((parts[0].to_string(), parts[1].to_string(), parts[2].to_string()));
        }
    }
    let preferences = section("<preferences>")
        .unwrap_or("")
        .split('\n')
        .filter(|line| !line.is_empty())
        .map(|line| line.split('\t').map(str::to_string).collect())
        .collect();
    Ok(Some(XnFile {
        token,
        accounts,
        preferences,
    }))
}

const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// `base64.b64encode`.
pub fn base64_encode(data: &[u8]) -> String {
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for chunk in data.chunks(3) {
        let n = (u32::from(chunk[0]) << 16)
            | (u32::from(*chunk.get(1).unwrap_or(&0)) << 8)
            | u32::from(*chunk.get(2).unwrap_or(&0));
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

/// `base64.b64decode(text)`: characters outside the alphabet are skipped, the data ends at its padding.
pub fn base64_decode(text: &str) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    let (mut quad, mut left, mut pads) = (0u8, 0u32, 0u8);
    for c in text.bytes() {
        if c == b'=' {
            if quad >= 2 {
                pads += 1;
                if quad + pads >= 4 {
                    return Ok(out);
                }
            }
            continue;
        }
        let Some(value) = ALPHABET.iter().position(|a| *a == c) else {
            continue;
        };
        let value = value as u32;
        match quad {
            0 => {
                quad = 1;
                left = value;
            }
            1 => {
                quad = 2;
                out.push(((left << 2) | (value >> 4)) as u8);
                left = value & 0x0F;
            }
            2 => {
                quad = 3;
                out.push(((left << 4) | (value >> 2)) as u8);
                left = value & 0x03;
            }
            _ => {
                quad = 0;
                out.push(((left << 6) | value) as u8);
                left = 0;
            }
        }
    }
    match quad {
        0 => Ok(out),
        1 => {
            let data = out.len() / 3 * 4 + 1;
            Err(format!(
                "Invalid base64-encoded string: number of data characters ({data}) cannot be 1 more than a multiple \
                 of 4"
            ))
        }
        _ => Err("Incorrect padding".to_string()),
    }
}
