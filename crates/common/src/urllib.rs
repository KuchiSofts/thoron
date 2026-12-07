// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! `urllib.parse.urlsplit` as Python 3.12 splits an address (its ValueErrors too: a bracketed host that is no
//! IPv6 address, a network location NFKC turns into another one), the `hostname`, `port`, `username` and
//! `password` of what it gives, and `parse_qsl` / `parse_qs` of a query.

use crate::python::{lower, repr, unquote_plus};

/// What `urlsplit` gives: the address's five parts, as they were written.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SplitResult {
    pub scheme: String,
    pub netloc: String,
    pub path: String,
    pub query: String,
    pub fragment: String,
}

/// The letters a scheme may have (`urllib.parse.scheme_chars`).
fn scheme_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || "+-.".contains(c)
}

/// `urllib.parse.urlsplit(url)`: Err with the ValueError's words.
pub fn urlsplit(url: &str) -> Result<SplitResult, String> {
    // lstrip of the C0 controls and the space, then tabs and line ends taken out anywhere
    let url: String = url
        .trim_start_matches(|c: char| c <= ' ')
        .chars()
        .filter(|c| !matches!(c, '\t' | '\r' | '\n'))
        .collect();
    let mut out = SplitResult::default();
    let mut rest = url.as_str();
    if let Some(colon) = rest.find(':') {
        let scheme = &rest[..colon];
        if scheme.starts_with(|c: char| c.is_ascii_alphabetic()) && scheme.chars().all(scheme_char) {
            out.scheme = scheme.to_ascii_lowercase();
            rest = &rest[colon + 1..];
        }
    }
    if let Some(after) = rest.strip_prefix("//") {
        let end = after.find(['/', '?', '#']).unwrap_or(after.len());
        out.netloc = after[..end].to_string();
        rest = &after[end..];
        let (open, close) = (out.netloc.contains('['), out.netloc.contains(']'));
        if open != close {
            return Err("Invalid IPv6 URL".into());
        }
        if open {
            let bracketed = out.netloc.split_once('[').map_or("", |(_, h)| h);
            check_bracketed_host(bracketed.split_once(']').map_or(bracketed, |(h, _)| h))?;
        }
    }
    if let Some((before, fragment)) = rest.split_once('#') {
        out.fragment = fragment.to_string();
        rest = before;
    }
    match rest.split_once('?') {
        Some((path, query)) => {
            out.path = path.to_string();
            out.query = query.to_string();
        }
        None => out.path = rest.to_string(),
    }
    check_netloc(&out.netloc)?;
    Ok(out)
}

/// The characters (Unicode 15, Python 3.12's) whose NFKC form has one of `/?#@:` in it: what `_checknetloc` finds
/// in a network location (it can find nothing else, as the location has none of those itself).
const NFKC_DELIMITERS: [char; 19] = [
    '\u{2047}', '\u{2048}', '\u{2049}', '\u{2100}', '\u{2101}', '\u{2105}', '\u{2106}', '\u{2A74}', '\u{FE13}',
    '\u{FE16}', '\u{FE55}', '\u{FE56}', '\u{FE5F}', '\u{FE6B}', '\u{FF03}', '\u{FF0F}', '\u{FF1A}', '\u{FF1F}',
    '\u{FF20}',
];

/// `_checknetloc`: a network location that NFKC (as IDNA reads it) turns into one with a delimiter is refused.
fn check_netloc(netloc: &str) -> Result<(), String> {
    if netloc.is_ascii() || !netloc.contains(NFKC_DELIMITERS) {
        return Ok(());
    }
    Err(format!(
        "netloc '{netloc}' contains invalid characters under NFKC normalization"
    ))
}

/// `_check_bracketed_host`: an IPvFuture address (`v1.x`) or an IPv6 address.
fn check_bracketed_host(host: &str) -> Result<(), String> {
    if let Some(future) = host.strip_prefix('v') {
        // re.match(r"\Av[a-fA-F0-9]+\..+\Z", host): line ends are gone from the address already
        let fine = future.split_once('.').is_some_and(|(hex, rest)| {
            !hex.is_empty() && hex.chars().all(|c| c.is_ascii_hexdigit()) && !rest.is_empty()
        });
        return if fine {
            Ok(())
        } else {
            Err("IPvFuture address is invalid".into())
        };
    }
    // ipaddress.ip_address: an IPv4 address first, then an IPv6 one
    if !host.contains('/') && is_ipv4(host) {
        return Err("An IPv4 address cannot be in brackets".into());
    }
    if !host.contains('/') && is_ipv6(host) {
        return Ok(());
    }
    Err(format!("{} does not appear to be an IPv4 or IPv6 address", repr(host)))
}

/// Whether `ipaddress.IPv4Address(text)` takes it: four decimal numbers to 255, no leading zeros.
fn is_ipv4(text: &str) -> bool {
    let octets: Vec<&str> = text.split('.').collect();
    octets.len() == 4
        && octets.iter().all(|octet| {
            !octet.is_empty()
                && octet.len() <= 3
                && octet.bytes().all(|b| b.is_ascii_digit())
                && (*octet == "0" || !octet.starts_with('0'))
                && octet.parse::<u16>().is_ok_and(|n| n <= 255)
        })
}

/// Whether `ipaddress.IPv6Address(text)` takes it (a zone after `%` included).
fn is_ipv6(text: &str) -> bool {
    let address = match text.split_once('%') {
        Some((_, zone)) if zone.is_empty() || zone.contains('%') => return false,
        Some((address, _)) => address,
        None => text,
    };
    if address.is_empty() {
        return false;
    }
    let mut parts: Vec<&str> = address.split(':').collect();
    if parts.len() < 3 {
        return false;
    }
    if parts.last().is_some_and(|last| last.contains('.')) {
        if !parts.pop().is_some_and(is_ipv4) {
            return false;
        }
        // two hextets in its place, both written out
        parts.extend(["0", "0"]);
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
    let (high, low) = match skip {
        Some(at) => {
            let (mut high, mut low) = (at, parts.len() - at - 1);
            if parts[0].is_empty() {
                high -= 1;
                if high > 0 {
                    return false;
                }
            }
            if parts[parts.len() - 1].is_empty() {
                low -= 1;
                if low > 0 {
                    return false;
                }
            }
            if high + low > 7 {
                return false;
            }
            (high, low)
        }
        None => {
            if parts.len() != 8 || parts[0].is_empty() || parts[7].is_empty() {
                return false;
            }
            (8, 0)
        }
    };
    let hextet = |part: &&str| !part.is_empty() && part.len() <= 4 && part.chars().all(|c| c.is_ascii_hexdigit());
    parts[..high].iter().all(hextet) && parts[parts.len() - low..].iter().all(hextet)
}

impl SplitResult {
    /// `netloc.rpartition('@')[2]`, split into the host and the port (None for none or an empty one).
    fn hostinfo(&self) -> (&str, Option<&str>) {
        let hostinfo = self.netloc.rsplit_once('@').map_or(self.netloc.as_str(), |(_, h)| h);
        let (host, port) = match hostinfo.split_once('[') {
            Some((_, bracketed)) => {
                let (host, after) = bracketed.split_once(']').unwrap_or((bracketed, ""));
                (host, after.split_once(':').map_or("", |(_, p)| p))
            }
            None => hostinfo.split_once(':').unwrap_or((hostinfo, "")),
        };
        (host, (!port.is_empty()).then_some(port))
    }

    /// `.username`: what comes before `:` in the part before the last `@`.
    pub fn username(&self) -> Option<&str> {
        let (userinfo, _) = self.netloc.rsplit_once('@')?;
        Some(userinfo.split_once(':').map_or(userinfo, |(user, _)| user))
    }

    /// `.password`: what comes after the first `:` in the part before the last `@`.
    pub fn password(&self) -> Option<&str> {
        let (userinfo, _) = self.netloc.rsplit_once('@')?;
        userinfo.split_once(':').map(|(_, password)| password)
    }

    /// `.hostname`: the host in lower case (a zone after `%` as it is); None for none.
    pub fn hostname(&self) -> Option<String> {
        let (host, _) = self.hostinfo();
        if host.is_empty() {
            return None;
        }
        Some(match host.split_once('%') {
            Some((address, zone)) => format!("{}%{zone}", lower(address)),
            None => lower(host),
        })
    }

    /// `.port`: the port as a number, None for none; Err with the ValueError's words for one that is no port.
    pub fn port(&self) -> Result<Option<u16>, String> {
        let Some(port) = self.hostinfo().1 else {
            return Ok(None);
        };
        if !port.bytes().all(|b| b.is_ascii_digit()) {
            return Err(format!("Port could not be cast to integer value as {}", repr(port)));
        }
        match port.trim_start_matches('0').len() {
            0 => Ok(Some(0)),
            n if n > 5 => Err("Port out of range 0-65535".into()),
            _ => port
                .parse::<u32>()
                .ok()
                .and_then(|n| u16::try_from(n).ok())
                .map(Some)
                .ok_or_else(|| "Port out of range 0-65535".into()),
        }
    }
}

/// `urllib.parse.parse_qsl(query)`: the `name=value` pairs between `&`, `+` and `%XX` read; a pair without a value
/// (or without `=`) left out.
pub fn parse_qsl(query: &str) -> Vec<(String, String)> {
    query
        .split('&')
        .filter_map(|pair| {
            let (name, value) = pair.split_once('=').unwrap_or((pair, ""));
            (!value.is_empty()).then(|| (unquote_plus(name), unquote_plus(value)))
        })
        .collect()
}

/// `urllib.parse.parse_qs(query).get(name, [])`: every value given for `name`, in order.
pub fn query_values(query: &str, name: &str) -> Vec<String> {
    parse_qsl(query)
        .into_iter()
        .filter(|(key, _)| key == name)
        .map(|(_, value)| value)
        .collect()
}
