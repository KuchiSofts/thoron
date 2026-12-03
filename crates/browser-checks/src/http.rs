// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The parts of Python's http.server and urllib.parse the check's local server used: one request per connection,
//! answered in HTTP/1.0, its request line and headers read as BaseHTTPRequestHandler reads them, its error pages,
//! and the path split and its query read as urlsplit and parse_qs read them.

use crate::value::{split_whitespace, PyStr};
use std::io::{self, BufRead, Write};
use std::time::{SystemTime, UNIX_EPOCH};

/// The `Server` header: BaseHTTPRequestHandler's version string, with the house value of thoron-qa's servers in place
/// of Python's version (`BaseHTTP/0.6 Python/3.12.8`).
pub const SERVER: &str = "BaseHTTP/0.6 thoron-qa";

/// `email.utils.formatdate(t, usegmt=True)`, the `Date` header send_response adds: `Wed, 03 Dec 2026 12:00:00 GMT`.
pub fn http_date(time: SystemTime) -> String {
    let secs = time.duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0) as i64;
    let (days, rest) = (secs.div_euclid(86400), secs.rem_euclid(86400));
    // the civil date of a day number (Howard Hinnant's algorithm)
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    const DAYS: [&str; 7] = ["Thu", "Fri", "Sat", "Sun", "Mon", "Tue", "Wed"];
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    format!(
        "{}, {day:02} {} {year:04} {:02}:{:02}:{:02} GMT",
        DAYS[days.rem_euclid(7) as usize],
        MONTHS[(month - 1) as usize],
        rest / 3600,
        rest % 3600 / 60,
        rest % 60
    )
}

/// send_response's status line and the two headers it adds (Server, Date).
fn status_line(code: u16, message: &str) -> Vec<u8> {
    let date = http_date(SystemTime::now());
    let line = format!("HTTP/1.0 {code} {message}\r\nServer: {SERVER}\r\nDate: {date}\r\n");
    line.chars().map(|c| c as u32 as u8).collect()
}

/// The longest request line or header line read (http.server's and http.client's limit).
const MOST_LINE: usize = 65536;
/// More header lines than this (the blank one at the end counted) are refused.
const MOST_HEADERS: usize = 100;

const ERROR_PAGE: &str = "<!DOCTYPE HTML>
<html lang=\"en\">
    <head>
        <meta charset=\"utf-8\">
        <title>Error response</title>
    </head>
    <body>
        <h1>Error response</h1>
        <p>Error code: %(code)d</p>
        <p>Message: %(message)s.</p>
        <p>Error code explanation: %(code)s - %(explain)s.</p>
    </body>
</html>
";

/// http.HTTPStatus's phrase and description of a code.
fn status(code: u16) -> (&'static str, &'static str) {
    match code {
        200 => ("OK", "Request fulfilled, document follows"),
        400 => ("Bad Request", "Bad request syntax or unsupported method"),
        404 => ("Not Found", "Nothing matches the given URI"),
        413 => ("Request Entity Too Large", "Entity is too large"),
        414 => ("Request-URI Too Long", "URI is too long"),
        431 => (
            "Request Header Fields Too Large",
            "The server is unwilling to process the request because its header fields are too large",
        ),
        501 => ("Not Implemented", "Server does not support this operation"),
        505 => ("HTTP Version Not Supported", "Cannot fulfill request"),
        _ => ("???", "???"),
    }
}

/// Bytes as ISO-8859-1, which is how http.server reads a request.
pub fn latin1(bytes: &[u8]) -> String {
    bytes.iter().map(|b| char::from(*b)).collect()
}

/// A request as the handler saw it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Request {
    pub command: String,
    pub path: String,
    /// "HTTP/0.9" for a request line without a version: then the answer has no status line and no headers.
    pub version: String,
    /// The header lines as they came (ISO-8859-1), the blank one at the end included.
    pub headers: Vec<String>,
}

impl Request {
    /// The first value of a header (`self.headers.get(name)`), as the email parser gives it.
    pub fn header(&self, name: &str) -> Option<String> {
        header(&self.headers.concat(), name)
    }
}

/// `readline(limit)` on the connection: up to and with the next "\n", or `limit` bytes.
fn read_line(reader: &mut impl BufRead, limit: usize) -> io::Result<Vec<u8>> {
    let mut line = Vec::new();
    while line.len() < limit {
        let buffer = reader.fill_buf()?;
        if buffer.is_empty() {
            break;
        }
        let room = limit - line.len();
        let take = buffer
            .iter()
            .take(room)
            .position(|b| *b == b'\n')
            .map_or(room.min(buffer.len()), |at| at + 1);
        line.extend_from_slice(&buffer[..take]);
        reader.consume(take);
        if line.last() == Some(&b'\n') {
            break;
        }
    }
    Ok(line)
}

/// `send_error(code, message, explain)` for a request of `version`; `command` HEAD gets no page.
pub fn send_error(
    out: &mut impl Write,
    version: &str,
    command: &str,
    code: u16,
    message: Option<&str>,
    explain: Option<&str>,
) -> io::Result<()> {
    let (short, long) = status(code);
    let message = message.unwrap_or(short);
    let explain = explain.unwrap_or(long);
    let escape = |text: &str| text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
    let body = ERROR_PAGE
        .replace("%(code)d", &code.to_string())
        .replace("%(code)s", &code.to_string())
        .replace("%(message)s", &escape(message))
        .replace("%(explain)s", &escape(explain));
    let mut head = Vec::new();
    if version != "HTTP/0.9" {
        head.extend(status_line(code, message));
        head.extend_from_slice(b"Connection: close\r\n");
        head.extend_from_slice(b"Content-Type: text/html;charset=utf-8\r\n");
        head.extend(format!("Content-Length: {}\r\n\r\n", body.len()).bytes());
    }
    out.write_all(&head)?;
    if command != "HEAD" {
        out.write_all(body.as_bytes())?;
    }
    out.flush()
}

/// The handler's `_send`: the status line, Content-Type, Content-Length and Cache-Control: no-store, the body.
pub fn send(out: &mut impl Write, version: &str, code: u16, content_type: &str, body: &[u8]) -> io::Result<()> {
    if version != "HTTP/0.9" {
        let mut head = status_line(code, status(code).0);
        head.extend(
            format!(
                "Content-Type: {content_type}\r\nContent-Length: {}\r\nCache-Control: no-store\r\n\r\n",
                body.len()
            )
            .bytes(),
        );
        out.write_all(&head)?;
    }
    out.write_all(body)?;
    out.flush()
}

/// handle_one_request up to the handler's method: the request, or None when there is nothing more to do (the
/// connection closed, or an error page went out).
pub fn read_request(reader: &mut impl BufRead, out: &mut impl Write) -> io::Result<Option<Request>> {
    let raw = read_line(reader, MOST_LINE + 1)?;
    if raw.len() > MOST_LINE {
        send_error(out, "", "", 414, None, None)?;
        return Ok(None);
    }
    if raw.is_empty() {
        return Ok(None);
    }
    let line = latin1(&raw);
    let line = line.trim_end_matches(['\r', '\n']);
    let points: Vec<u32> = line.chars().map(u32::from).collect();
    let words: Vec<String> = split_whitespace(&points)
        .into_iter()
        .map(|word| word.iter().filter_map(|c| char::from_u32(*c)).collect())
        .collect();
    if words.is_empty() {
        return Ok(None);
    }
    let mut version = "HTTP/0.9".to_string();
    if words.len() >= 3 {
        let given = &words[words.len() - 1];
        let number: Option<(u64, u64)> = given.strip_prefix("HTTP/").and_then(|base| {
            let parts: Vec<&str> = base.split('.').collect();
            let fine = |part: &str| !part.is_empty() && part.len() <= 10 && part.bytes().all(|b| b.is_ascii_digit());
            if parts.len() != 2 || !parts.iter().all(|p| fine(p)) {
                return None;
            }
            Some((parts[0].parse().ok()?, parts[1].parse().ok()?))
        });
        let Some(number) = number else {
            let message = format!("Bad request version ({})", PyStr::from(given.as_str()).repr());
            send_error(out, &version, "", 400, Some(&message), None)?;
            return Ok(None);
        };
        if number >= (2, 0) {
            let base = &given["HTTP/".len()..];
            send_error(
                out,
                &version,
                "",
                505,
                Some(&format!("Invalid HTTP version ({base})")),
                None,
            )?;
            return Ok(None);
        }
        version = given.clone();
    }
    if !(2..=3).contains(&words.len()) {
        let message = format!("Bad request syntax ({})", PyStr::from(line).repr());
        send_error(out, &version, "", 400, Some(&message), None)?;
        return Ok(None);
    }
    let command = words[0].clone();
    let mut path = words[1].clone();
    if words.len() == 2 && command != "GET" {
        let message = format!("Bad HTTP/0.9 request type ({})", PyStr::from(command.as_str()).repr());
        send_error(out, &version, "", 400, Some(&message), None)?;
        return Ok(None);
    }
    if path.starts_with("//") {
        path = format!("/{}", path.trim_start_matches('/'));
    }
    let mut headers = Vec::new();
    loop {
        let line = read_line(reader, MOST_LINE + 1)?;
        if line.len() > MOST_LINE {
            let explain = "got more than 65536 bytes when reading header line";
            send_error(out, &version, "", 431, Some("Line too long"), Some(explain))?;
            return Ok(None);
        }
        let end = line.is_empty() || line == b"\r\n" || line == b"\n";
        headers.push(latin1(&line));
        if headers.len() > MOST_HEADERS {
            let explain = "got more than 100 headers";
            send_error(out, &version, "", 431, Some("Too many headers"), Some(explain))?;
            return Ok(None);
        }
        if end {
            break;
        }
    }
    if command != "GET" && command != "POST" {
        let message = format!("Unsupported method ({})", PyStr::from(command.as_str()).repr());
        send_error(out, &version, &command, 501, Some(&message), None)?;
        return Ok(None);
    }
    Ok(Some(Request {
        command,
        path,
        version,
        headers,
    }))
}

/// Lines split as the email parser splits them: after "\r\n", "\r" or "\n".
fn email_lines(text: &str) -> Vec<&str> {
    let mut lines = Vec::new();
    let bytes = text.as_bytes();
    let mut start = 0;
    let mut i = 0;
    while i < bytes.len() {
        let end = match bytes[i] {
            b'\r' if bytes.get(i + 1) == Some(&b'\n') => i + 2,
            b'\r' | b'\n' => i + 1,
            _ => {
                i += 1;
                continue;
            }
        };
        lines.push(&text[start..end]);
        start = end;
        i = end;
    }
    if start < text.len() {
        lines.push(&text[start..]);
    }
    lines
}

/// email's `headerRE`: `^(From |[\041-\071\073-\176]*:|[\t ])`.
fn header_line(line: &str) -> bool {
    if line.starts_with("From ") || line.starts_with(['\t', ' ']) {
        return true;
    }
    let name_end = line
        .find(|c: char| !matches!(c, '\x21'..='\x39' | '\x3b'..='\x7e'))
        .unwrap_or(line.len());
    line[name_end..].starts_with(':')
}

/// The first value of the header `name` in a header block, as `email.message.Message.get` gives it.
pub fn header(text: &str, name: &str) -> Option<String> {
    let lines: Vec<&str> = email_lines(text)
        .into_iter()
        .take_while(|line| header_line(line))
        .collect();
    let mut found: Vec<(String, String)> = Vec::new();
    let mut last: Vec<&str> = Vec::new();
    let flush = |last: &mut Vec<&str>, found: &mut Vec<(String, String)>| {
        if let Some((first, rest)) = last.split_first() {
            if let Some((name, value)) = first.split_once(':') {
                let value = format!("{}{}", value.trim_start_matches([' ', '\t']), rest.concat());
                found.push((name.to_string(), value.trim_end_matches(['\r', '\n']).to_string()));
            }
        }
        last.clear();
    };
    for line in &lines {
        if line.starts_with([' ', '\t']) {
            if !last.is_empty() {
                last.push(line);
            }
            continue;
        }
        flush(&mut last, &mut found);
        if line.starts_with("From ") {
            // an envelope line (first), the body (last) or a misplaced one: never a header
            continue;
        }
        match line.find(':') {
            Some(0) | None => continue,
            Some(_) => last.push(line),
        }
    }
    flush(&mut last, &mut found);
    found
        .into_iter()
        .find(|(key, _)| key.to_lowercase() == name.to_lowercase())
        .map(|(_, value)| value)
}

/// `urlsplit(url)`'s path and query; Err with the ValueError's text for a bracketed host that is no IPv6 address.
pub fn urlsplit(url: &str) -> Result<(String, String), String> {
    let url: String = url
        .trim_start_matches(|c: char| c <= ' ')
        .chars()
        .filter(|c| !matches!(c, '\t' | '\r' | '\n'))
        .collect();
    let mut rest = url.as_str();
    if let Some(colon) = rest.find(':') {
        let scheme = &rest[..colon];
        let first = rest.chars().next().unwrap_or(' ');
        if colon > 0
            && first.is_ascii_alphabetic()
            && scheme.chars().all(|c| c.is_ascii_alphanumeric() || "+-.".contains(c))
        {
            rest = &rest[colon + 1..];
        }
    }
    if let Some(after) = rest.strip_prefix("//") {
        let end = after.find(['/', '?', '#']).unwrap_or(after.len());
        let netloc = &after[..end];
        rest = &after[end..];
        let (open, close) = (netloc.contains('['), netloc.contains(']'));
        if open != close {
            return Err("Invalid IPv6 URL".into());
        }
        if open {
            let host = netloc.split_once('[').map_or("", |(_, h)| h);
            let host = host.split_once(']').map_or(host, |(h, _)| h);
            check_bracketed_host(host)?;
        }
    }
    let rest = rest.split_once('#').map_or(rest, |(before, _)| before);
    Ok(match rest.split_once('?') {
        Some((path, query)) => (path.to_string(), query.to_string()),
        None => (rest.to_string(), String::new()),
    })
}

fn check_bracketed_host(host: &str) -> Result<(), String> {
    if let Some(future) = host.strip_prefix('v') {
        let fine = future.split_once('.').is_some_and(|(hex, rest)| {
            !hex.is_empty() && hex.chars().all(|c| c.is_ascii_hexdigit()) && !rest.is_empty()
        });
        return if fine {
            Ok(())
        } else {
            Err("IPvFuture address is invalid".into())
        };
    }
    if host.parse::<std::net::Ipv4Addr>().is_ok() {
        return Err("An IPv4 address cannot be in brackets".into());
    }
    let address = match host.split_once('%') {
        Some((address, zone)) if !zone.is_empty() && !zone.contains('%') => address,
        Some(_) => "",
        None => host,
    };
    if address.parse::<std::net::Ipv6Addr>().is_ok() {
        return Ok(());
    }
    Err(format!(
        "{} does not appear to be an IPv4 or IPv6 address",
        PyStr::from(host).repr()
    ))
}

/// urllib's unquote_plus: "+" as a space, %XX in runs of ASCII read as UTF-8 (U+FFFD where it is not).
pub fn unquote_plus(text: &str) -> String {
    let text = text.replace('+', " ");
    if !text.contains('%') {
        return text;
    }
    let mut out = String::new();
    let mut ascii: Vec<u8> = Vec::new();
    let flush = |ascii: &mut Vec<u8>, out: &mut String| {
        let parts: Vec<&[u8]> = ascii.split(|b| *b == b'%').collect();
        let mut bytes = parts[0].to_vec();
        for part in &parts[1..] {
            match part
                .get(..2)
                .and_then(|hex| u8::from_str_radix(std::str::from_utf8(hex).ok()?, 16).ok())
            {
                Some(byte) if part[..2].iter().all(u8::is_ascii_hexdigit) => {
                    bytes.push(byte);
                    bytes.extend_from_slice(&part[2..]);
                }
                _ => {
                    bytes.push(b'%');
                    bytes.extend_from_slice(part);
                }
            }
        }
        out.push_str(&String::from_utf8_lossy(&bytes));
        ascii.clear();
    };
    for c in text.chars() {
        if c.is_ascii() {
            ascii.push(c as u8);
        } else {
            flush(&mut ascii, &mut out);
            out.push(c);
        }
    }
    flush(&mut ascii, &mut out);
    out
}

/// `parse_qs(query).get(name, [default])[0]`: the first value given for `name` (blank values left out).
pub fn query_value(query: &str, name: &str) -> Option<String> {
    for field in query.split('&') {
        if field.is_empty() {
            continue;
        }
        let (key, value) = field.split_once('=').unwrap_or((field, ""));
        if value.is_empty() {
            continue;
        }
        if unquote_plus(key) == name {
            return Some(unquote_plus(value));
        }
    }
    None
}
