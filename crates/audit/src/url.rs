// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! `urllib.parse.urlparse(url)` of Python 3.12.8 for an `http://` URL: its `.hostname` and `.path`, or None where
//! Python raises ValueError (which the audit takes as "not a URL"). Ported from Lib/urllib/parse.py and
//! Lib/ipaddress.py of that version.

use crate::py::lower;

/// Characters whose NFKC form holds one of "/?#@:" (made from Python 3.12's unicodedata): `_checknetloc` refuses
/// a netloc with any of them.
const NFKC_SEPARATORS: [char; 19] = [
    '\u{2047}', '\u{2048}', '\u{2049}', '\u{2100}', '\u{2101}', '\u{2105}', '\u{2106}', '\u{2A74}', '\u{FE13}',
    '\u{FE16}', '\u{FE55}', '\u{FE56}', '\u{FE5F}', '\u{FE6B}', '\u{FF03}', '\u{FF0F}', '\u{FF1A}', '\u{FF1F}',
    '\u{FF20}',
];

/// What `urlparse` gives: the hostname (lowercased, None when empty) and the path.
#[derive(Debug, PartialEq, Eq)]
pub struct Parsed {
    pub hostname: Option<String>,
    pub path: String,
}

/// `urlparse("http://" + rest)`.
pub fn parse_http(rest: &str) -> Option<Parsed> {
    // urlsplit drops tabs and line ends; "http:" is the scheme, so the rest is "//" + netloc + path...
    let url: String = format!("http://{rest}")
        .chars()
        .filter(|c| !matches!(c, '\t' | '\r' | '\n'))
        .collect();
    let url = &url["http:".len()..];
    let after = &url[2..];
    let delim = after.find(['/', '?', '#']).unwrap_or(after.len());
    let (netloc, mut path) = (&after[..delim], &after[delim..]);
    let open = netloc.contains('[');
    let close = netloc.contains(']');
    if open != close {
        return None; // Invalid IPv6 URL
    }
    if open && close {
        let bracketed = netloc.split_once('[').map_or("", |(_, rest)| rest);
        let host = bracketed.split_once(']').map_or(bracketed, |(host, _)| host);
        if !bracketed_host_ok(host) {
            return None;
        }
    }
    if let Some((before, _)) = path.split_once('#') {
        path = before;
    }
    if let Some((before, _)) = path.split_once('?') {
        path = before;
    }
    if !netloc_ok(netloc) {
        return None;
    }
    if path.contains(';') {
        // _splitparams
        let cut = match path.rfind('/') {
            Some(slash) => path[slash..].find(';').map(|i| slash + i),
            None => path.find(';'),
        };
        if let Some(cut) = cut {
            path = &path[..cut];
        }
    }
    Some(Parsed {
        hostname: hostname(netloc),
        path: path.to_string(),
    })
}

/// `_hostinfo` and `.hostname`.
fn hostname(netloc: &str) -> Option<String> {
    let info = netloc.rsplit_once('@').map_or(netloc, |(_, info)| info);
    let host = match info.split_once('[') {
        Some((_, bracketed)) => bracketed.split_once(']').map_or(bracketed, |(host, _)| host),
        None => info.split_once(':').map_or(info, |(host, _)| host),
    };
    if host.is_empty() {
        return None;
    }
    Some(match host.split_once('%') {
        Some((name, zone)) => format!("{}%{zone}", lower(name)),
        None => lower(host),
    })
}

/// `_checknetloc`.
fn netloc_ok(netloc: &str) -> bool {
    netloc.is_ascii() || !netloc.chars().any(|c| NFKC_SEPARATORS.contains(&c))
}

/// `_check_bracketed_host`: an IPv6 address or an IPvFuture (`v<hex>.<anything>`).
fn bracketed_host_ok(host: &str) -> bool {
    if let Some(rest) = host.strip_prefix('v') {
        let hex = rest.len() - rest.trim_start_matches(|c: char| c.is_ascii_hexdigit()).len();
        let tail = &rest[hex..];
        return hex > 0 && tail.starts_with('.') && tail.len() > 1 && !tail.contains('\n');
    }
    !ipv4_ok(host) && ipv6_ok(host)
}

/// `ipaddress.IPv4Address(text)` succeeds.
pub fn ipv4_ok(text: &str) -> bool {
    if text.is_empty() || text.contains('/') {
        return false;
    }
    let octets: Vec<&str> = text.split('.').collect();
    octets.len() == 4 && octets.iter().all(|o| octet(o).is_some())
}

fn octet(text: &str) -> Option<u32> {
    if text.is_empty() || !text.bytes().all(|b| b.is_ascii_digit()) || text.len() > 3 {
        return None;
    }
    if text != "0" && text.starts_with('0') {
        return None;
    }
    let value: u32 = text.parse().ok()?;
    (value <= 255).then_some(value)
}

/// `ipaddress.IPv6Address(text)` succeeds.
pub fn ipv6_ok(text: &str) -> bool {
    if text.contains('/') {
        return false;
    }
    let addr = match text.split_once('%') {
        Some((addr, scope)) => {
            if scope.is_empty() || scope.contains('%') {
                return false;
            }
            addr
        }
        None => text,
    };
    if addr.is_empty() {
        return false;
    }
    let mut parts: Vec<String> = addr.split(':').map(String::from).collect();
    if parts.len() < 3 {
        return false;
    }
    if parts.last().is_some_and(|p| p.contains('.')) {
        let last = parts.pop().expect("a part");
        if !ipv4_ok(&last) {
            return false;
        }
        let value = last.split('.').fold(0u32, |v, o| (v << 8) | octet(o).unwrap_or(0));
        parts.push(format!("{:x}", value >> 16));
        parts.push(format!("{:x}", value & 0xFFFF));
    }
    if parts.len() > 9 {
        return false;
    }
    let mut skip = None;
    for (i, part) in parts.iter().enumerate().take(parts.len() - 1).skip(1) {
        if part.is_empty() {
            if skip.is_some() {
                return false;
            }
            skip = Some(i);
        }
    }
    let (mut hi, mut lo);
    if let Some(skip) = skip {
        hi = skip;
        lo = parts.len() - skip - 1;
        if parts[0].is_empty() {
            hi -= 1;
            if hi > 0 {
                return false;
            }
        }
        if parts[parts.len() - 1].is_empty() {
            lo -= 1;
            if lo > 0 {
                return false;
            }
        }
        if hi + lo >= 8 {
            return false;
        }
    } else {
        if parts.len() != 8 || parts[0].is_empty() || parts[7].is_empty() {
            return false;
        }
        hi = parts.len();
        lo = 0;
    }
    let hextet = |p: &String| !p.is_empty() && p.len() <= 4 && p.bytes().all(|b| b.is_ascii_hexdigit());
    parts[..hi].iter().all(hextet) && parts[parts.len() - lo..].iter().all(hextet)
}
