// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! Text as Python 3.12 has it, for programs whose output must stay the one of the Python tool they replaced:
//! `repr()` of strings and bytes, what `str.isspace()`, `str.strip()`, `str.split()` and `str.splitlines()` take,
//! the `\s`, `\w` and `\b` of `re`, `int()` and `float()` of a string, `repr()` and `format(x, "g")` of a float,
//! `round()`, `statistics.median`, text files read with universal newlines and written with this system's line
//! ends, the words of an OSError and of a UnicodeDecodeError, `urllib.parse.quote` and `unquote`, `str.casefold()`,
//! and `tempfile.mkdtemp` and `os.mkdir(path, 0o700)` (owner-only folders, on Windows too).

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use regex::{Captures, Regex};

use crate::pychars::{CASEFOLD, DIGIT, LOWERED, UNPRINTABLE, WORD as WORD_RANGES};

// -----------------------------------------------------------------------------------------------------------------
// repr

/// Python's `repr()` of a string: quoted, with the characters `str.isprintable()` refuses escaped.
pub fn repr(text: &str) -> String {
    let points: Vec<u32> = text.chars().map(u32::from).collect();
    repr_points(&points)
}

/// Python's `repr()` of a string given as its code points, which may hold lone surrogates (a Windows command line
/// or file name that is not UTF-16): those are escaped as `\udxxx`, as Python escapes them.
pub fn repr_points(points: &[u32]) -> String {
    let has = |c: char| points.contains(&u32::from(c));
    let quote = if has('\'') && !has('"') { '"' } else { '\'' };
    let mut out = String::from(quote);
    for &point in points {
        let Some(c) = char::from_u32(point) else {
            out.push_str(&format!("\\u{point:04x}"));
            continue;
        };
        match c {
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c == quote => {
                out.push('\\');
                out.push(c);
            }
            '\0'..='\u{1f}' | '\u{7f}' => out.push_str(&format!("\\x{:02x}", c as u32)),
            c if !c.is_ascii() && in_ranges(&UNPRINTABLE, c).is_some() => {
                let code = c as u32;
                out.push_str(&match code {
                    0..=0xFF => format!("\\x{code:02x}"),
                    0x100..=0xFFFF => format!("\\u{code:04x}"),
                    _ => format!("\\U{code:08x}"),
                });
            }
            c => out.push(c),
        }
    }
    out.push(quote);
    out
}

/// `items` as Python prints a list of strings: `['a', 'b']`.
pub fn list(items: &[String]) -> String {
    let quoted: Vec<String> = items.iter().map(|item| repr(item)).collect();
    format!("[{}]", quoted.join(", "))
}

/// Python's `repr()` of a bytes object: `b'...'`.
pub fn bytes_repr(data: &[u8]) -> String {
    let quote = if data.contains(&b'\'') && !data.contains(&b'"') {
        b'"'
    } else {
        b'\''
    };
    let mut out = String::from("b");
    out.push(quote as char);
    for &b in data {
        match b {
            b'\\' => out.push_str("\\\\"),
            b'\t' => out.push_str("\\t"),
            b'\n' => out.push_str("\\n"),
            b'\r' => out.push_str("\\r"),
            b if b == quote => {
                out.push('\\');
                out.push(b as char);
            }
            0x20..=0x7e => out.push(b as char),
            _ => out.push_str(&format!("\\x{b:02x}")),
        }
    }
    out.push(quote as char);
    out
}

// -----------------------------------------------------------------------------------------------------------------
// Characters

/// Python's `\s`, for use inside `[...]` in a regex: Unicode's white space and the separators U+001C to U+001F.
pub const SPACE: &str = r"\s\x1C-\x1F";
/// Python's `\w`, for use inside `[...]` in a regex: letters, numbers and `_`.
pub const WORD: &str = r"\p{L}\p{N}_";

fn in_ranges(table: &[(u32, u32)], c: char) -> Option<(u32, u32)> {
    let code = c as u32;
    let index = table.partition_point(|&(first, _)| first <= code);
    let (first, last) = *table.get(index.checked_sub(1)?)?;
    (code <= last).then_some((first, last))
}

/// `str.isspace()`, which is also what `str.strip()`, `str.split()` and `re`'s `\s` take as white space.
pub fn is_space(c: char) -> bool {
    matches!(
        c,
        '\t'..='\r'
            | '\u{1c}'..=' '
            | '\u{85}'
            | '\u{a0}'
            | '\u{1680}'
            | '\u{2000}'..='\u{200a}'
            | '\u{2028}'
            | '\u{2029}'
            | '\u{202f}'
            | '\u{205f}'
            | '\u{3000}'
    )
}

/// A word character of `re` (`\w`): `str.isalnum()` or `_`.
pub fn is_word(c: char) -> bool {
    if c.is_ascii() {
        c.is_ascii_alphanumeric() || c == '_'
    } else {
        in_ranges(&WORD_RANGES, c).is_some()
    }
}

/// The value of a decimal digit (`str.isdecimal()`, `re`'s `\d`, what `int()` reads).
pub fn digit(c: char) -> Option<u32> {
    if c.is_ascii() {
        return c.to_digit(10);
    }
    in_ranges(&DIGIT, c).map(|(zero, _)| (c as u32 - zero) % 10)
}

/// The characters Python 3.12 (Unicode 15.0) takes for digits that are not decimal digits (superscripts,
/// subscripts, circled numbers ...): `str.isdigit()` is true for them, `int()` refuses them.
const DIGIT_ONLY: [(u32, u32); 20] = [
    (0xb2, 0xb3),
    (0xb9, 0xb9),
    (0x1369, 0x1371),
    (0x19da, 0x19da),
    (0x2070, 0x2070),
    (0x2074, 0x2079),
    (0x2080, 0x2089),
    (0x2460, 0x2468),
    (0x2474, 0x247c),
    (0x2488, 0x2490),
    (0x24ea, 0x24ea),
    (0x24f5, 0x24fd),
    (0x24ff, 0x24ff),
    (0x2776, 0x277e),
    (0x2780, 0x2788),
    (0x278a, 0x2792),
    (0x10a40, 0x10a43),
    (0x10e60, 0x10e68),
    (0x11052, 0x1105a),
    (0x1f100, 0x1f10a),
];

/// Python's `str.isdigit()`: not empty, and every character a digit (decimal digits of any script, and the
/// digits of [`DIGIT_ONLY`]).
pub fn isdigit(text: &str) -> bool {
    !text.is_empty()
        && text
            .chars()
            .all(|c| digit(c).is_some() || DIGIT_ONLY.iter().any(|&(a, b)| (a..=b).contains(&(c as u32))))
}

/// Whether `str.splitlines()` ends a line at `c`.
pub fn is_line_break(c: char) -> bool {
    matches!(
        c,
        '\n' | '\r' | '\u{b}' | '\u{c}' | '\u{1c}' | '\u{1d}' | '\u{1e}' | '\u{85}' | '\u{2028}' | '\u{2029}'
    )
}

/// The character before byte `at`, if any.
pub fn char_before(text: &str, at: usize) -> Option<char> {
    text[..at].chars().next_back()
}

/// Whether Python's `\b` holds before byte `at` of `text` when the character at `at` is a word character: the
/// character before it is none, or not a word character.
pub fn boundary_before(text: &str, at: usize) -> bool {
    char_before(text, at).is_none_or(|c| !is_word(c))
}

/// Whether Python's `\b` holds at byte `at` of `text` after a word character: the next character is none, or not
/// a word character.
pub fn boundary_after(text: &str, at: usize) -> bool {
    text[at..].chars().next().is_none_or(|c| !is_word(c))
}

/// The byte just after the character that starts at `at` (or `at + 1` at the end).
fn next_char(text: &str, at: usize) -> usize {
    at + text[at..].chars().next().map_or(1, char::len_utf8)
}

/// The matches of `re` in `text` that `keep` accepts, as Python's `finditer` finds those of the same pattern with a
/// look-behind or `\b` at its start: where a match is refused the search goes on from the next character.
pub fn captures_where<'t>(re: &Regex, text: &'t str, keep: impl Fn(&Captures) -> bool) -> Vec<Captures<'t>> {
    let mut found = Vec::new();
    let mut at = 0;
    while at <= text.len() {
        let Some(caps) = re.captures_at(text, at) else { break };
        let whole = caps.get(0).expect("group 0 always matches");
        if keep(&caps) {
            at = if whole.end() > whole.start() {
                whole.end()
            } else {
                next_char(text, whole.end())
            };
            found.push(caps);
        } else {
            at = next_char(text, whole.start());
        }
    }
    found
}

/// Whether `re` matches somewhere in `text` where `keep` accepts the match (Python's `search` of the same pattern
/// with a look-around or `\b` that `keep` checks).
pub fn search_where(re: &Regex, text: &str, keep: impl Fn(&Captures) -> bool) -> bool {
    let mut at = 0;
    while at <= text.len() {
        let Some(caps) = re.captures_at(text, at) else {
            return false;
        };
        if keep(&caps) {
            return true;
        }
        at = next_char(text, caps.get(0).expect("group 0 always matches").start());
    }
    false
}

// -----------------------------------------------------------------------------------------------------------------
// str methods

/// `str.strip()`.
pub fn strip(text: &str) -> &str {
    text.trim_matches(is_space)
}

/// `str.lstrip()`.
pub fn lstrip(text: &str) -> &str {
    text.trim_start_matches(is_space)
}

/// `str.rstrip()`.
pub fn rstrip(text: &str) -> &str {
    text.trim_end_matches(is_space)
}

/// `str.split()`: the words between runs of white space.
pub fn split(text: &str) -> Vec<&str> {
    text.split(is_space).filter(|part| !part.is_empty()).collect()
}

/// `str.splitlines()`: split at every line break Python knows (also `\v`, `\f`, U+001C to U+001E, U+0085, U+2028
/// and U+2029), `\r\n` counting as one, no empty last line.
pub fn splitlines(text: &str) -> Vec<&str> {
    lines(text, false)
}

/// `str.splitlines(keepends=True)`.
pub fn splitlines_keepends(text: &str) -> Vec<&str> {
    lines(text, true)
}

fn lines(text: &str, keepends: bool) -> Vec<&str> {
    let mut out = Vec::new();
    let mut start = 0;
    let mut chars = text.char_indices().peekable();
    while let Some((i, c)) = chars.next() {
        if !is_line_break(c) {
            continue;
        }
        let mut end = i + c.len_utf8();
        if c == '\r' && chars.peek().is_some_and(|&(_, next)| next == '\n') {
            chars.next();
            end += 1;
        }
        out.push(if keepends { &text[start..end] } else { &text[start..i] });
        start = end;
    }
    if start < text.len() {
        out.push(&text[start..]);
    }
    out
}

/// `bytes.splitlines(keepends)`: on `\n`, `\r` and `\r\n` only.
pub fn bytes_splitlines(data: &[u8], keepends: bool) -> Vec<&[u8]> {
    let mut out = Vec::new();
    let mut start = 0;
    let mut i = 0;
    while i < data.len() {
        let c = data[i];
        if c == b'\n' || c == b'\r' {
            let mut end = i + 1;
            if c == b'\r' && data.get(i + 1) == Some(&b'\n') {
                end += 1;
            }
            out.push(if keepends { &data[start..end] } else { &data[start..i] });
            start = end;
            i = end;
        } else {
            i += 1;
        }
    }
    if start < data.len() {
        out.push(&data[start..]);
    }
    out
}

/// `bytes.strip()`: ASCII white space off both ends.
pub fn strip_bytes(data: &[u8]) -> &[u8] {
    let space = |b: &u8| matches!(b, b' ' | b'\t' | b'\n' | b'\r' | 0x0b | 0x0c);
    let start = data.iter().position(|b| !space(b)).unwrap_or(data.len());
    let end = data.iter().rposition(|b| !space(b)).map_or(start, |i| i + 1);
    &data[start..end]
}

/// `text[:count]`: the first `count` characters.
pub fn head(text: &str, count: usize) -> &str {
    text.char_indices().nth(count).map_or(text, |(i, _)| &text[..i])
}

/// `len(text)`: the number of characters.
pub fn char_count(text: &str) -> usize {
    text.chars().count()
}

fn python_lowers(c: char) -> bool {
    let code = c as u32;
    let index = LOWERED.partition_point(|&(first, _, _)| first <= code);
    index
        .checked_sub(1)
        .map(|i| LOWERED[i])
        .is_some_and(|(first, last, step)| code <= last && (code - first) % step == 0)
}

/// `str.lower()`: Rust's lowercase, except for characters Unicode gave a lowercase after Python 3.12's Unicode 15.
pub fn lower(text: &str) -> String {
    if text.is_ascii() {
        return text.to_ascii_lowercase();
    }
    let newer = |c: char| !python_lowers(c) && c.to_lowercase().ne(std::iter::once(c));
    if !text.chars().any(newer) {
        return text.to_lowercase();
    }
    let mut out = String::with_capacity(text.len());
    let mut start = 0;
    for (i, c) in text.char_indices() {
        if newer(c) {
            out.push_str(&text[start..i].to_lowercase());
            out.push(c);
            start = i + c.len_utf8();
        }
    }
    out.push_str(&text[start..].to_lowercase());
    out
}

/// `str.casefold()`: each character folded as Python 3.12 folds it, full case folding with no regard to the
/// characters around it (`ß` is `ss`, `Σ` is `σ` at the end of a word too, a small Cherokee letter is its capital).
pub fn casefold(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match CASEFOLD.binary_search_by_key(&c, |(k, _)| *k) {
            Ok(at) => out.push_str(CASEFOLD[at].1),
            Err(_) if python_lowers(c) => out.extend(c.to_lowercase()),
            Err(_) => out.push(c),
        }
    }
    out
}

/// `f"{number:,}"`.
pub fn thousands(number: u64) -> String {
    let digits = number.to_string();
    let mut out = String::new();
    for (i, d) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(d);
    }
    out
}

// -----------------------------------------------------------------------------------------------------------------
// Numbers

/// The most digits Python 3.12's `int()` reads from a string (`sys.get_int_max_str_digits()`).
pub const MOST_INT_DIGITS: usize = 4300;

/// Python's `int(text)` of a string, exactly as Python reads it ([`crate::pyint::int`]), held to the range of an
/// i128 (far beyond any value these tools see). None where Python raises ValueError.
pub fn int(text: &str) -> Option<i128> {
    crate::pyint::int_str(text).ok().map(|n| n.saturating_i128())
}

/// [`int`] as an i64, saturated at its ends.
pub fn int64(text: &str) -> Option<i64> {
    int(text).map(|value| value.clamp(i128::from(i64::MIN), i128::from(i64::MAX)) as i64)
}

/// Python's `float(text)` of a string: white space around it, decimal digits of any script, `_` between digits,
/// `inf`, `infinity` and `nan` in any case. None where Python raises ValueError.
pub fn float(text: &str) -> Option<f64> {
    let body = strip(text);
    let lower = body.to_ascii_lowercase();
    let unsigned = lower.trim_start_matches(['+', '-']);
    if lower.len() - unsigned.len() > 1 {
        return None;
    }
    let negative = lower.starts_with('-');
    let special = match unsigned {
        "inf" | "infinity" => Some(f64::INFINITY),
        "nan" => Some(f64::NAN),
        _ => None,
    };
    if let Some(value) = special {
        return Some(if negative { -value } else { value });
    }
    let mut plain = String::new();
    let mut previous_digit = false;
    let chars: Vec<char> = body.chars().collect();
    for (i, c) in chars.iter().enumerate() {
        if *c == '_' {
            let next_digit = chars.get(i + 1).is_some_and(|n| digit(*n).is_some());
            if !previous_digit || !next_digit {
                return None;
            }
            continue;
        }
        if let Some(d) = digit(*c) {
            plain.push(char::from(b'0' + d as u8));
            previous_digit = true;
        } else if matches!(c, '+' | '-' | '.' | 'e' | 'E') {
            plain.push(*c);
            previous_digit = false;
        } else {
            return None;
        }
    }
    static VALID: OnceLock<Regex> = OnceLock::new();
    let valid = VALID.get_or_init(|| {
        Regex::new(r"^[+-]?(?:[0-9]+\.?[0-9]*|\.[0-9]+)(?:[eE][+-]?[0-9]+)?$").expect("a valid pattern")
    });
    if !valid.is_match(&plain) {
        return None;
    }
    plain.parse().ok()
}

/// `digits` (no point) with the point after `decpt` of them; ".0" after a whole number when `dot_zero`.
fn place_point(digits: &str, decpt: i32, dot_zero: bool) -> String {
    let n = digits.len() as i32;
    if decpt <= 0 {
        format!("0.{}{digits}", "0".repeat((-decpt) as usize))
    } else if decpt >= n {
        let whole = format!("{digits}{}", "0".repeat((decpt - n) as usize));
        if dot_zero {
            whole + ".0"
        } else {
            whole
        }
    } else {
        format!("{}.{}", &digits[..decpt as usize], &digits[decpt as usize..])
    }
}

fn exponent(exp: i32) -> String {
    format!("e{}{:02}", if exp < 0 { '-' } else { '+' }, exp.abs())
}

/// The digits Python's `repr()` writes for `x` (finite, above 0) and the exponent of the first: the fewest that read
/// back as `x`, of those the nearest, and of two as near the one whose last digit is even (David Gay's dtoa, mode
/// 0). Rust's shortest digits take the upper one of such a tie: 70368744177664.125 lies halfway between ...64.12
/// and ...64.13, both read back as it, and Python writes ...64.12.
fn shortest_digits(x: f64) -> (String, i32) {
    let sci = format!("{x:e}");
    let (mantissa, exp) = sci.split_once('e').unwrap_or((&sci, "0"));
    let exp: i32 = exp.parse().unwrap_or(0);
    let mut digits: Vec<u8> = mantissa.bytes().filter(|c| *c != b'.').collect();
    let last = digits.len() - 1;
    if digits.len() > 1 && (digits[last] - b'0') % 2 == 1 {
        let mut lower = digits.clone();
        lower[last] -= 1;
        let lower_text = String::from_utf8_lossy(&lower);
        let reads_back = format!("{}.{}e{exp}", &lower_text[..1], &lower_text[1..]).parse::<f64>() == Ok(x);
        // a tie only when x is exactly the lower digits and a 5 after them: its exact digits (no f64 has more than
        // 767) end there
        if reads_back {
            let exact = format!("{x:.800e}");
            let (exact_mantissa, exact_exp) = exact.split_once('e').unwrap_or((&exact, "0"));
            let exact_digits: String = exact_mantissa.chars().filter(|c| *c != '.').collect();
            if exact_exp.parse() == Ok(exp) && exact_digits.trim_end_matches('0') == format!("{lower_text}5") {
                while lower.len() > 1 && lower.last() == Some(&b'0') {
                    lower.pop();
                }
                digits = lower;
            }
        }
    }
    (String::from_utf8_lossy(&digits).into_owned(), exp)
}

/// `repr(x)` of a float: the shortest text that reads back as `x`, fixed from 1e-4 to below 1e16, else with an
/// exponent of at least two digits.
pub fn float_repr(x: f64) -> String {
    if x.is_nan() {
        return "nan".into();
    }
    if x.is_infinite() {
        return if x > 0.0 { "inf" } else { "-inf" }.into();
    }
    if x == 0.0 {
        return if x.is_sign_negative() { "-0.0" } else { "0.0" }.into();
    }
    let (digits, exp) = shortest_digits(x.abs());
    let sign = if x < 0.0 { "-" } else { "" };
    let decpt = exp + 1;
    if decpt <= -4 || decpt > 16 {
        let mut out = String::from(sign);
        out.push_str(&digits[..1]);
        if digits.len() > 1 {
            out.push('.');
            out.push_str(&digits[1..]);
        }
        out.push_str(&exponent(exp));
        return out;
    }
    format!("{sign}{}", place_point(&digits, decpt, true))
}

/// `format(x, "g")` (`f"{x:g}"`): six significant digits, trailing zeros dropped, an exponent below 1e-4 and from
/// 1e6 on.
pub fn format_g(x: f64) -> String {
    if x.is_nan() {
        return "nan".into();
    }
    if x.is_infinite() {
        return if x > 0.0 { "inf" } else { "-inf" }.into();
    }
    let sci = format!("{:.5e}", x.abs());
    let (mantissa, exp) = sci.split_once('e').unwrap_or((&sci, "0"));
    let exp: i32 = exp.parse().unwrap_or(0);
    let digits: String = mantissa.chars().filter(|c| *c != '.').collect();
    let sign = if x.is_sign_negative() { "-" } else { "" };
    let strip = |text: String| -> String {
        if text.contains('.') {
            text.trim_end_matches('0').trim_end_matches('.').to_string()
        } else {
            text
        }
    };
    if (-4..6).contains(&exp) {
        format!("{sign}{}", strip(place_point(&digits, exp + 1, false)))
    } else {
        let mantissa = strip(format!("{}.{}", &digits[..1], &digits[1..]));
        format!("{sign}{mantissa}{}", exponent(exp))
    }
}

/// `f"{x:.{places}f}"`: correctly rounded, half to even on the exact binary value, as Python formats.
pub fn fixed(x: f64, places: usize) -> String {
    format!("{x:.places$}")
}

/// `round(x, places)` of a float: the exact value rounded to `places` decimals, ties to even.
pub fn round(x: f64, places: usize) -> f64 {
    if !x.is_finite() || x == 0.0 {
        return x;
    }
    fixed(x, places).parse().unwrap_or(x)
}

/// `round(x)` of a float: the nearest whole number, ties to even.
pub fn round_whole(x: f64) -> i64 {
    x.round_ties_even() as i64
}

/// A number as Python holds it: an int (exact) or a float.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Number {
    Int(i128),
    Float(f64),
}

impl Number {
    /// `float(n)`: an int rounded to the nearest float, ties to even, as Python converts it.
    pub fn as_f64(self) -> f64 {
        match self {
            Number::Int(n) => n as f64,
            Number::Float(x) => x,
        }
    }
}

/// How an int compares with a float in Python: exactly, never through a float (None when the float is NaN).
pub fn cmp_int_float(int: i128, x: f64) -> Option<std::cmp::Ordering> {
    use std::cmp::Ordering;
    // 2^127: every i128 is below it, every float from it on is above every i128
    const TOP: f64 = 170_141_183_460_469_231_731_687_303_715_884_105_728.0;
    if x.is_nan() {
        return None;
    }
    if x >= TOP {
        return Some(Ordering::Less);
    }
    if x < -TOP {
        return Some(Ordering::Greater);
    }
    let whole = x.floor();
    Some(match int.cmp(&(whole as i128)) {
        Ordering::Equal if x > whole => Ordering::Less,
        other => other,
    })
}

/// Python's `a < b` of two numbers.
pub fn num_lt(a: Number, b: Number) -> bool {
    use std::cmp::Ordering;
    match (a, b) {
        (Number::Int(x), Number::Int(y)) => x < y,
        (Number::Float(x), Number::Float(y)) => x < y,
        (Number::Int(n), Number::Float(x)) => cmp_int_float(n, x) == Some(Ordering::Less),
        (Number::Float(x), Number::Int(n)) => cmp_int_float(n, x) == Some(Ordering::Greater),
    }
}

/// Python's `a == b` of two numbers.
pub fn num_eq(a: Number, b: Number) -> bool {
    match (a, b) {
        (Number::Int(x), Number::Int(y)) => x == y,
        (Number::Float(x), Number::Float(y)) => x == y,
        (Number::Int(n), Number::Float(x)) | (Number::Float(x), Number::Int(n)) => {
            cmp_int_float(n, x) == Some(std::cmp::Ordering::Equal)
        }
    }
}

/// Python's `a + b` of two numbers: ints added exactly (saturated far beyond any value these tools see), else as
/// floats.
pub fn num_add(a: Number, b: Number) -> Number {
    match (a, b) {
        (Number::Int(x), Number::Int(y)) => Number::Int(x.saturating_add(y)),
        _ => Number::Float(a.as_f64() + b.as_f64()),
    }
}

/// `statistics.median` of numbers: the middle one as it is, or `(low + high) / 2` (a float). None for none.
pub fn median_of(values: &[Number]) -> Option<Number> {
    let mut sorted = values.to_vec();
    crate::pysort::sort(&mut sorted, |a, b| num_lt(*a, *b));
    let n = sorted.len();
    if n == 0 {
        return None;
    }
    if n % 2 == 1 {
        return Some(sorted[n / 2]);
    }
    // int / int is the exact quotient rounded once; halving a float is exact
    Some(Number::Float(num_add(sorted[n / 2 - 1], sorted[n / 2]).as_f64() / 2.0))
}

/// `max(values)` of floats: the first, replaced by each later one that is greater (`>`), so a NaN counts only when
/// it comes first and of 0.0 and -0.0 the first stays. None for no values (Python raises ValueError).
pub fn max(values: &[f64]) -> Option<f64> {
    let (&first, rest) = values.split_first()?;
    Some(rest.iter().fold(first, |most, &x| if x > most { x } else { most }))
}

/// `min(values)` of floats: the first, replaced by each later one that is less (`<`); None for no values.
pub fn min(values: &[f64]) -> Option<f64> {
    let (&first, rest) = values.split_first()?;
    Some(rest.iter().fold(first, |least, &x| if x < least { x } else { least }))
}

/// `sorted(values)` of floats: Python's own sort (compared with `<`), so equal values (-0.0 and 0.0) keep their
/// order and a NaN ends where Python puts it.
pub fn sorted(values: &[f64]) -> Vec<f64> {
    let mut sorted = values.to_vec();
    crate::pysort::sort(&mut sorted, |a, b| a < b);
    sorted
}

/// `statistics.median`: the middle value, or the mean of the two middle values. None for no values (Python raises
/// StatisticsError).
pub fn median(values: &[f64]) -> Option<f64> {
    let sorted = sorted(values);
    let n = sorted.len();
    if n == 0 {
        return None;
    }
    if n % 2 == 1 {
        Some(sorted[n / 2])
    } else {
        Some((sorted[n / 2 - 1] + sorted[n / 2]) / 2.0)
    }
}

// -----------------------------------------------------------------------------------------------------------------
// Time

/// `time.gmtime(seconds)[:6]`: (year, month, day, hour, minute, second) in UTC of whole seconds since 1970, in the
/// proleptic Gregorian calendar (H. Hinnant's civil_from_days).
pub fn gmtime(seconds: i64) -> (i64, u32, u32, u32, u32, u32) {
    let days = seconds.div_euclid(86_400);
    let of_day = seconds.rem_euclid(86_400);
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let day_of_era = z.rem_euclid(146_097);
    let year_of_era = (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let shifted_month = (5 * day_of_year + 2) / 153;
    let day = (day_of_year - (153 * shifted_month + 2) / 5 + 1) as u32;
    let month = if shifted_month < 10 {
        shifted_month + 3
    } else {
        shifted_month - 9
    } as u32;
    let year = year_of_era + era * 400 + i64::from(month <= 2);
    (
        year,
        month,
        day,
        (of_day / 3600) as u32,
        (of_day % 3600 / 60) as u32,
        (of_day % 60) as u32,
    )
}

/// The days from 1970-01-01 to a date of the proleptic Gregorian calendar (`calendar.timegm`'s day count; H.
/// Hinnant's days_from_civil).
pub fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let y = if month <= 2 { year - 1 } else { year };
    let era = y.div_euclid(400);
    let year_of_era = y - era * 400;
    let shifted_month = (month + 9) % 12;
    let day_of_year = (153 * shifted_month + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    era * 146_097 + day_of_era - 719_468
}

/// `email.utils.formatdate(seconds, usegmt=True)` (the `Date` header): `Wed, 03 Dec 2026 12:00:00 GMT`.
pub fn formatdate_gmt(seconds: i64) -> String {
    const DAYS: [&str; 7] = ["Thu", "Fri", "Sat", "Sun", "Mon", "Tue", "Wed"];
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    let (year, month, day, hour, minute, second) = gmtime(seconds);
    format!(
        "{}, {day:02} {} {year:04} {hour:02}:{minute:02}:{second:02} GMT",
        DAYS[seconds.div_euclid(86_400).rem_euclid(7) as usize],
        MONTHS[(month - 1) as usize]
    )
}

/// A file time as `os.stat()` gives it (`st_mtime`): whole seconds (floored, before 1970 too) plus nanoseconds
/// times 1e-9, as Python adds them.
pub fn st_time(time: std::time::SystemTime) -> f64 {
    let (seconds, nanos) = match time.duration_since(std::time::UNIX_EPOCH) {
        Ok(after) => (after.as_secs() as i64, after.subsec_nanos()),
        Err(before) => {
            let before = before.duration();
            match before.subsec_nanos() {
                0 => (-(before.as_secs() as i64), 0),
                n => (-(before.as_secs() as i64) - 1, 1_000_000_000 - n),
            }
        }
    };
    seconds as f64 + f64::from(nanos) * 1e-9
}

// -----------------------------------------------------------------------------------------------------------------
// Text files

/// The line end Python's text files get on this system.
pub const LINESEP: &str = if cfg!(windows) { "\r\n" } else { "\n" };

/// The text with universal newlines, as Python reads a text file: `\r\n` and a lone `\r` become `\n`.
pub fn universal_newlines(text: &str) -> String {
    if !text.contains('\r') {
        return text.to_string();
    }
    text.replace("\r\n", "\n").replace('\r', "\n")
}

/// The text as Python's text files write it: on Windows every `\n` becomes `\r\n`.
pub fn native_newlines(text: &str) -> String {
    if cfg!(windows) {
        text.replace('\n', "\r\n")
    } else {
        text.to_string()
    }
}

/// `data.decode("utf-8")`, or the words of the UnicodeDecodeError Python raises.
pub fn decode_utf8(data: &[u8]) -> Result<&str, String> {
    std::str::from_utf8(data).map_err(|error| utf8_error(data, error))
}

/// UTF-8 bytes as text, or Python's error.
pub fn decode(data: &[u8]) -> Result<String, String> {
    decode_utf8(data).map(str::to_string)
}

/// The words of the UnicodeDecodeError Python raises for `data`, which Rust refused with `error`.
pub fn utf8_error(data: &[u8], error: std::str::Utf8Error) -> String {
    utf8_error_at(data, error.valid_up_to(), error.error_len())
}

/// The words of the UnicodeDecodeError for `data` from `start` on, where `length` bytes (None: the rest of the
/// data, cut short) make no character.
pub fn utf8_error_at(data: &[u8], start: usize, length: Option<usize>) -> String {
    let (end, reason) = match length {
        Some(1) if !(0xC2..=0xF4).contains(&data[start]) => (start + 1, "invalid start byte"),
        Some(len) => (start + len, "invalid continuation byte"),
        None => (data.len(), "unexpected end of data"),
    };
    if end == start + 1 {
        format!(
            "'utf-8' codec can't decode byte 0x{:02x} in position {start}: {reason}",
            data[start]
        )
    } else {
        format!(
            "'utf-8' codec can't decode bytes in position {start}-{}: {reason}",
            end - 1
        )
    }
}

/// The words of the UnicodeEncodeError `text.encode("utf-8")` raises for a str of these code points: the first
/// run of lone surrogates ("character '\ud800' in position 20", or "characters in position 2-3"). None when
/// there is none.
pub fn utf8_encode_error(points: &[u32]) -> Option<String> {
    let is_surrogate = |cp: u32| (0xD800..0xE000).contains(&cp);
    let first = points.iter().position(|&cp| is_surrogate(cp))?;
    let last = first + points[first..].iter().take_while(|&&cp| is_surrogate(cp)).count() - 1;
    Some(if first == last {
        format!(
            "'utf-8' codec can't encode character '\\u{:x}' in position {first}: surrogates not allowed",
            points[first]
        )
    } else {
        format!("'utf-8' codec can't encode characters in position {first}-{last}: surrogates not allowed")
    })
}

/// `data.decode("utf-16-le", "replace")`: what is no text becomes U+FFFD.
pub fn utf16le(data: &[u8]) -> String {
    let units: Vec<u16> = data
        .chunks_exact(2)
        .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
        .collect();
    let mut text = String::from_utf16_lossy(&units);
    if data.len() % 2 == 1 {
        text.push('\u{fffd}');
    }
    text
}

/// Whether an error of [`read_text`] is the UnicodeDecodeError (its text is Python's), not an OSError.
pub fn is_decode_error(error: &io::Error) -> bool {
    error.kind() == io::ErrorKind::InvalidData && error.raw_os_error().is_none()
}

fn decoded(data: &[u8]) -> io::Result<String> {
    match decode_utf8(data) {
        Ok(text) => Ok(universal_newlines(text)),
        Err(message) => Err(io::Error::new(io::ErrorKind::InvalidData, message)),
    }
}

/// `path.read_text(encoding="utf-8")`: the file's text with universal newlines. Bytes that are not UTF-8 give an
/// InvalidData error with the words of Python's UnicodeDecodeError ([`is_decode_error`]).
pub fn read_text(path: &Path) -> io::Result<String> {
    decoded(&fs::read(path)?)
}

/// `path.read_text(encoding="utf-8-sig")`: as [`read_text`], a byte order mark at the start left out.
pub fn read_text_sig(path: &Path) -> io::Result<String> {
    let data = fs::read(path)?;
    decoded(data.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(&data))
}

/// `path.read_text(encoding="utf-8", errors="replace")`: what is not UTF-8 becomes U+FFFD, universal newlines.
pub fn read_text_lossy(path: &Path) -> io::Result<String> {
    Ok(universal_newlines(&String::from_utf8_lossy(&fs::read(path)?)))
}

/// `path.write_text(text, encoding="utf-8")`: each `\n` written as this system's line end.
pub fn write_text(path: &Path, text: &str) -> io::Result<()> {
    fs::write(path, native_newlines(text))
}

/// `path.write_text(text, encoding="utf-8", newline=newline)`: each `\n` written as `newline`.
pub fn write_text_newline(path: &Path, text: &str, newline: &str) -> io::Result<()> {
    if newline == "\n" {
        fs::write(path, text)
    } else {
        fs::write(path, text.replace('\n', newline))
    }
}

// -----------------------------------------------------------------------------------------------------------------
// OSError

/// An OSError as Python raises it: its class (`FileNotFoundError`, `PermissionError`, ...) and `str(exc)`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OsError {
    pub class: &'static str,
    pub message: String,
}

impl std::fmt::Display for OsError {
    /// The last line of Python's traceback.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.class, self.message)
    }
}

/// The class of an OSError with `errno` (Objects/exceptions.c; on Windows the socket errors are Winsock's numbers,
/// as Python defines them there).
pub fn os_error_class(errno: i32) -> &'static str {
    let common = match errno {
        1 | 13 => Some("PermissionError"),
        2 => Some("FileNotFoundError"),
        3 => Some("ProcessLookupError"),
        4 => Some("InterruptedError"),
        10 => Some("ChildProcessError"),
        11 => Some("BlockingIOError"),
        17 => Some("FileExistsError"),
        20 => Some("NotADirectoryError"),
        21 => Some("IsADirectoryError"),
        32 => Some("BrokenPipeError"),
        _ => None,
    };
    let sockets = if cfg!(windows) {
        match errno {
            10035..=10037 => Some("BlockingIOError"),
            10053 => Some("ConnectionAbortedError"),
            10054 => Some("ConnectionResetError"),
            10058 => Some("BrokenPipeError"),
            10060 => Some("TimeoutError"),
            10061 => Some("ConnectionRefusedError"),
            _ => None,
        }
    } else {
        match errno {
            114 | 115 => Some("BlockingIOError"),
            103 => Some("ConnectionAbortedError"),
            104 => Some("ConnectionResetError"),
            108 => Some("BrokenPipeError"),
            110 => Some("TimeoutError"),
            111 => Some("ConnectionRefusedError"),
            _ => None,
        }
    };
    common.or(sockets).unwrap_or("OSError")
}

/// The errno Python gives a Windows error code (`winerror_to_errno`, PC/errmap.h), which picks the class of an
/// OSError raised with a `winerror`.
pub fn winerror_to_errno(code: i32) -> i32 {
    // a Win32 error wrapped in an HRESULT (0x8007xxxx) is its own code
    let code = if code as u32 & 0xFFFF_0000 == 0x8007_0000 {
        code & 0xFFFF
    } else {
        code
    };
    match code {
        2 | 3 | 15 | 18 | 53 | 67 | 161 | 206 => 2,
        10 => 7,
        11 | 188..=202 => 8,
        6 | 114 | 130 => 9,
        128 | 129 => 10,
        89 | 164 | 215 => 11,
        7 | 8 | 9 | 1816 => 12,
        5 | 16 | 19..=36 | 65 | 82 | 83 | 108 | 132 | 158 | 167 => 13,
        80 | 183 => 17,
        17 => 18,
        267 => 20,
        4 => 24,
        112 => 28,
        109 | 232 => 32,
        145 => 41,
        1113 => 42,
        // Winsock's codes are errno values, a few of them less 10000
        10004 | 10009 | 10013 | 10014 | 10022 | 10024 => code - 10000,
        10000..=11999 => code,
        _ => 22,
    }
}

/// The text the system gives for an error, as Python takes it: without Rust's ` (os error N)`, and on Windows
/// without the trailing dots and white space.
pub fn system_text(error: &io::Error) -> String {
    let text = error.to_string();
    let text = match text.rfind(" (os error ") {
        Some(at) if text.ends_with(')') => &text[..at],
        _ => &text,
    };
    if cfg!(windows) {
        // FormatMessage's text with its trailing dots and characters up to the space taken off, as Python does
        text.trim_end_matches(|c: char| c == '.' || c <= ' ').to_string()
    } else {
        text.to_string()
    }
}

/// `_sys_errlist` of Windows' Universal C Runtime (ucrt/misc/syserr.cpp): its words for each errno, which Python's
/// `open()` puts in its OSError there (`os.strerror` gives the same).
const SYS_ERRLIST: [&str; 44] = [
    "No error",
    "Operation not permitted",
    "No such file or directory",
    "No such process",
    "Interrupted function call",
    "Input/output error",
    "No such device or address",
    "Arg list too long",
    "Exec format error",
    "Bad file descriptor",
    "No child processes",
    "Resource temporarily unavailable",
    "Not enough space",
    "Permission denied",
    "Bad address",
    "Unknown error",
    "Resource device",
    "File exists",
    "Improper link",
    "No such device",
    "Not a directory",
    "Is a directory",
    "Invalid argument",
    "Too many open files in system",
    "Too many open files",
    "Inappropriate I/O control operation",
    "Unknown error",
    "File too large",
    "No space left on device",
    "Invalid seek",
    "Read-only file system",
    "Too many links",
    "Broken pipe",
    "Domain error",
    "Result too large",
    "Unknown error",
    "Resource deadlock avoided",
    "Unknown error",
    "Filename too long",
    "No locks available",
    "Function not implemented",
    "Directory not empty",
    "Illegal byte sequence",
    "Unknown error",
];

/// The C library's words for an errno, as Windows' C runtime has them.
fn errno_text(errno: i32) -> &'static str {
    usize::try_from(errno)
        .ok()
        .and_then(|at| SYS_ERRLIST.get(at))
        .copied()
        .unwrap_or("Unknown error")
}

/// The C runtime's errno for a Windows error, as the Universal C Runtime maps it (`_dosmaperr`, its table in
/// ucrt/misc/errno.cpp): the codes it names, then 19 to 36 EACCES and 188 to 202 ENOEXEC, anything else EINVAL.
fn errno_of_windows(code: i32) -> i32 {
    match code {
        1 | 12 | 13 | 87 | 131 => 22,
        2 | 3 | 15 | 18 | 53 | 67 | 161 | 206 => 2,
        4 => 24,
        5 | 16 | 33 | 65 | 82 | 83 | 108 | 132 | 158 | 167 => 13,
        6 | 114 | 130 => 9,
        7 | 8 | 9 | 1816 => 12,
        10 => 7,
        11 => 8,
        17 => 18,
        80 | 183 => 17,
        89 | 164 | 215 => 11,
        109 => 32,
        112 => 28,
        128 | 129 => 10,
        145 => 41,
        1113 => 42,
        19..=36 => 13,
        188..=202 => 8,
        _ => 22,
    }
}

/// errno and its words for an error without a code of the system (one made by a program or a test).
fn errno_of_kind(kind: io::ErrorKind) -> Option<i32> {
    match kind {
        io::ErrorKind::NotFound => Some(2),
        io::ErrorKind::PermissionDenied => Some(13),
        io::ErrorKind::AlreadyExists => Some(17),
        io::ErrorKind::NotADirectory => Some(20),
        io::ErrorKind::IsADirectory => Some(21),
        io::ErrorKind::InvalidInput | io::ErrorKind::InvalidFilename => Some(22),
        _ => None,
    }
}

/// The OSError Python's `open()` (and `Path.read_text`, `write_text`, ...) raises for `error` on the file it was
/// given as `filename`: `[Errno 2] No such file or directory: 'x'`. On Windows the C runtime's errno and words.
pub fn open_error(error: &io::Error, filename: &str) -> OsError {
    open_error_named(error, &repr(filename), filename.contains('\0'))
}

/// [`open_error`] of a file named by Python's str: any code point, a lone surrogate too (a name that is not Unicode,
/// as Python reads it).
pub fn open_error_text(error: &io::Error, filename: &crate::pyjson::Text) -> OsError {
    open_error_named(error, &filename.repr(), filename.code_points().any(|cp| cp == 0))
}

/// [`open_error`] of the file whose repr is `name`; `nul`: its name holds a NUL.
fn open_error_named(error: &io::Error, name: &str, nul: bool) -> OsError {
    // a NUL in the name: Python refuses it before asking the system
    if error.raw_os_error().is_none() && nul {
        return OsError {
            class: "ValueError",
            message: if cfg!(windows) {
                "embedded null character"
            } else {
                "embedded null byte"
            }
            .to_string(),
        };
    }
    // a folder opened as a file: Windows answers "access denied", and Python says so
    if cfg!(windows) && error.kind() == io::ErrorKind::IsADirectory {
        return OsError {
            class: "PermissionError",
            message: format!("[Errno 13] Permission denied: {name}"),
        };
    }
    match error.raw_os_error() {
        Some(code) if cfg!(windows) => {
            let errno = errno_of_windows(code);
            OsError {
                class: os_error_class(errno),
                message: format!("[Errno {errno}] {}: {name}", errno_text(errno)),
            }
        }
        Some(errno) => OsError {
            class: os_error_class(errno),
            message: format!("[Errno {errno}] {}: {name}", system_text(error)),
        },
        None => match errno_of_kind(error.kind()) {
            Some(errno) => OsError {
                class: os_error_class(errno),
                message: format!("[Errno {errno}] {}: {name}", errno_text(errno)),
            },
            None => OsError {
                class: "OSError",
                message: format!("{}: {name}", system_text(error)),
            },
        },
    }
}

/// The OSError Python's `os` functions (`os.stat`, `os.listdir`, `os.mkdir`, ...) raise for `error` on `filename`:
/// on Windows `[WinError 3] The system cannot find the path specified: 'x'`, elsewhere as [`open_error`].
pub fn os_error(error: &io::Error, filename: &str) -> OsError {
    match error.raw_os_error() {
        Some(code) if cfg!(windows) => OsError {
            class: os_error_class(winerror_to_errno(code)),
            message: format!("[WinError {code}] {}: {}", system_text(error), repr(filename)),
        },
        _ => open_error(error, filename),
    }
}

/// [`os_error`] of a file named by Python's str (a lone surrogate too), or of none: an OSError raised without a
/// file name (a socket's, `[WinError 10048] Only one usage of each socket address ...` or `[Errno 98] Address
/// already in use`).
pub fn os_error_text(error: &io::Error, filename: Option<&crate::pyjson::Text>) -> OsError {
    match (error.raw_os_error(), filename) {
        (Some(code), Some(name)) if cfg!(windows) => OsError {
            class: os_error_class(winerror_to_errno(code)),
            message: format!("[WinError {code}] {}: {}", system_text(error), name.repr()),
        },
        (_, Some(name)) => open_error_text(error, name),
        (Some(code), None) if cfg!(windows) => OsError {
            class: os_error_class(winerror_to_errno(code)),
            message: format!("[WinError {code}] {}", system_text(error)),
        },
        (Some(errno), None) => OsError {
            class: os_error_class(errno),
            message: format!("[Errno {errno}] {}", system_text(error)),
        },
        (None, None) => match errno_of_kind(error.kind()) {
            Some(errno) => OsError {
                class: os_error_class(errno),
                message: format!("[Errno {errno}] {}", errno_text(errno)),
            },
            None => OsError {
                class: "OSError",
                message: system_text(error),
            },
        },
    }
}

/// A program's exit status as `subprocess`'s `returncode`: on Windows the unsigned 32-bit number (3221225477 for a
/// crash), elsewhere the status or minus the signal that ended it.
pub fn returncode(status: std::process::ExitStatus) -> i64 {
    #[cfg(unix)]
    {
        use std::os::unix::process::ExitStatusExt;
        if let Some(signal) = status.signal() {
            return -i64::from(signal);
        }
    }
    status.code().map_or(-1, |code| {
        if cfg!(windows) {
            i64::from(code as u32)
        } else {
            i64::from(code)
        }
    })
}

/// What `subprocess` hands a program it starts, as Python 3.7+ hands it on Windows: only the three standard
/// handles named for it (`close_fds=True` passes a handle list), never the caller's own. A program started with
/// Rust's `Command` gets every inheritable handle of this process, and this process's standard handles are
/// inheritable when its caller made them so: a pipe the caller reads this program's output from would then stay
/// open in a browser this program left running, and the caller would wait for that browser to end. Called once
/// at the start of a program, before it starts any other: its own standard handles are made non-inheritable
/// (`Stdio::inherit()` still hands them on, as a copy made for the child). Elsewhere files are opened
/// close-on-exec, as Python's are, and nothing is to be done.
pub fn keep_std_handles_from_children() {
    #[cfg(windows)]
    {
        use std::os::windows::io::AsRawHandle;

        #[link(name = "kernel32")]
        extern "system" {
            fn SetHandleInformation(handle: *mut std::ffi::c_void, mask: u32, flags: u32) -> i32;
        }
        const HANDLE_FLAG_INHERIT: u32 = 1;
        let handles = [
            io::stdin().as_raw_handle(),
            io::stdout().as_raw_handle(),
            io::stderr().as_raw_handle(),
        ];
        for handle in handles {
            if !handle.is_null() {
                // SAFETY: a standard handle of this process (or one that is not valid, which the call refuses);
                // only its inherit flag is changed. A failure leaves it as it was.
                unsafe { SetHandleInformation(handle, HANDLE_FLAG_INHERIT, 0) };
            }
        }
    }
}

/// The OSError Python's `subprocess` raises when `program` cannot be started: on Windows CreateProcess's error
/// (`[WinError 267] The directory name is invalid`, its class from the errno Python maps it to), elsewhere
/// `[Errno 2] No such file or directory: 'program'`.
pub fn spawn_error(error: &io::Error, program: &str) -> OsError {
    match error.raw_os_error() {
        Some(code) if cfg!(windows) => {
            return OsError {
                class: os_error_class(winerror_to_errno(code)),
                message: format!("[WinError {code}] {}", system_text(error)),
            };
        }
        Some(errno) => {
            return OsError {
                class: os_error_class(errno),
                message: format!("[Errno {errno}] {}: {}", system_text(error), repr(program)),
            };
        }
        None => {}
    }
    if error.kind() != io::ErrorKind::NotFound {
        return OsError {
            class: "OSError",
            message: error.to_string(),
        };
    }
    OsError {
        class: "FileNotFoundError",
        message: if cfg!(windows) {
            "[WinError 2] The system cannot find the file specified".to_string()
        } else {
            format!("[Errno 2] No such file or directory: {}", repr(program))
        },
    }
}

// -----------------------------------------------------------------------------------------------------------------
// urllib.parse

/// `urllib.parse.quote_from_bytes(data, safe)`: every byte but letters, digits, `_.-~` and the ASCII ones of
/// `safe` as `%XX`.
pub fn quote_from_bytes(data: &[u8], safe: &str) -> String {
    let mut out = String::new();
    for &b in data {
        if b.is_ascii_alphanumeric() || b"_.-~".contains(&b) || (b.is_ascii() && safe.as_bytes().contains(&b)) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// `urllib.parse.quote(text, safe=safe)`: the text's UTF-8 bytes as [`quote_from_bytes`] writes them.
pub fn quote(text: &str, safe: &str) -> String {
    quote_from_bytes(text.as_bytes(), safe)
}

/// `urllib.parse.unquote(text)`: `%XX` sequences in runs of ASCII decoded as UTF-8 (what is not UTF-8 becomes
/// U+FFFD), anything else as it is.
pub fn unquote(text: &str) -> String {
    if !text.contains('%') {
        return text.to_string();
    }
    let mut out = String::new();
    let mut rest = text;
    while !rest.is_empty() {
        let ascii = rest.find(|c: char| !c.is_ascii()).unwrap_or(rest.len());
        out.push_str(&String::from_utf8_lossy(&unquote_to_bytes(&rest[..ascii])));
        rest = &rest[ascii..];
        let other = rest.find(|c: char| c.is_ascii()).unwrap_or(rest.len());
        out.push_str(&rest[..other]);
        rest = &rest[other..];
    }
    out
}

/// `urllib.parse.unquote_plus(text)`: [`unquote`], and `+` as a space.
pub fn unquote_plus(text: &str) -> String {
    unquote(&text.replace('+', " "))
}

/// `urllib.parse.unquote_to_bytes(text)` of ASCII text: `%XX` as its byte, a `%` without two hex digits after it
/// as it is.
fn unquote_to_bytes(ascii: &str) -> Vec<u8> {
    let mut bits = ascii.as_bytes().split(|&b| b == b'%');
    let mut out = bits.next().unwrap_or_default().to_vec();
    for item in bits {
        let hex = item.get(..2).filter(|h| h.iter().all(u8::is_ascii_hexdigit));
        match hex.and_then(|h| u8::from_str_radix(std::str::from_utf8(h).ok()?, 16).ok()) {
            Some(byte) => {
                out.push(byte);
                out.extend_from_slice(&item[2..]);
            }
            None => {
                out.push(b'%');
                out.extend_from_slice(item);
            }
        }
    }
    out
}

// -----------------------------------------------------------------------------------------------------------------
// tempfile

/// `tempfile.mkdtemp(prefix=prefix, dir=dir)` as Python 3.12.4 and later make it: a new folder named `prefix` and
/// eight random characters, in `dir` or the system's folder for temporary files, that only its owner may use
/// ([`mkdir_private`]); its absolute path.
pub fn mkdtemp(prefix: &str, dir: Option<&Path>) -> io::Result<PathBuf> {
    try_mkdtemp(prefix, dir).map_err(|(error, _)| error)
}

/// [`mkdtemp`], with the folder it tried to make when it failed (the one Python's error names; the folder it was
/// given when no name was free).
pub fn try_mkdtemp(prefix: &str, dir: Option<&Path>) -> Result<PathBuf, (io::Error, PathBuf)> {
    const LETTERS: &[u8] = b"abcdefghijklmnopqrstuvwxyz0123456789_";
    let dir = dir.map_or_else(std::env::temp_dir, Path::to_path_buf);
    for _ in 0..10000 {
        let mut random = [0u8; 8];
        crate::random::fill(&mut random).map_err(|e| (e, dir.clone()))?;
        let name: String = random
            .iter()
            .map(|b| LETTERS[*b as usize % LETTERS.len()] as char)
            .collect();
        let path = dir.join(format!("{prefix}{name}"));
        match mkdir_private(&path) {
            Ok(()) => return Ok(crate::paths::abspath(&path)),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            // Windows refuses a name of a folder being removed: Python tries another while `dir` can be written
            Err(e)
                if cfg!(windows)
                    && e.kind() == io::ErrorKind::PermissionDenied
                    && fs::metadata(&dir).is_ok_and(|meta| meta.is_dir() && !meta.permissions().readonly()) =>
            {
                continue
            }
            Err(e) => return Err((e, path)),
        }
    }
    Err((
        io::Error::new(io::ErrorKind::AlreadyExists, "No usable temporary directory name found"),
        dir,
    ))
}

/// `os.mkdir(path, 0o700)` as Python 3.12.4 and later make it: elsewhere with mode 0o700, on Windows with a protected
/// ACL that gives full control to SYSTEM, the Administrators and the owner and to no one else, inherited by what is
/// made inside (CVE-2024-4030; Python's tempfile and `Path.mkdir(mode=0o700)` make their folders so).
pub fn mkdir_private(path: &Path) -> io::Result<()> {
    #[cfg(windows)]
    {
        owner_only::create_dir(path)
    }
    #[cfg(not(windows))]
    {
        use std::os::unix::fs::DirBuilderExt;
        fs::DirBuilder::new().mode(0o700).create(path)
    }
}

/// `Path(path).mkdir(mode, parents, exist_ok)`, `private` for `mode=0o700` ([`mkdir_private`]; the folders made
/// above it for `parents` get the default mode, as in Python). Err with the error and the folder `os.mkdir` failed
/// on (a parent's, when making that one failed), which Python's OSError names.
pub fn mkdir_at(path: &Path, private: bool, parents: bool, exist_ok: bool) -> Result<(), (io::Error, PathBuf)> {
    let made = if private {
        mkdir_private(path)
    } else {
        fs::create_dir(path)
    };
    match made {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            // Path.parent: "." for a single relative name, the path itself at a root
            let parent = match path.parent() {
                Some(parent) if parent.as_os_str().is_empty() => Path::new("."),
                Some(parent) => parent,
                None => path,
            };
            if !parents || parent == path {
                return Err((error, path.to_path_buf()));
            }
            mkdir_at(parent, false, true, true)?;
            mkdir_at(path, private, false, exist_ok)
        }
        Err(_) if exist_ok && path.is_dir() => Ok(()),
        Err(error) => Err((error, path.to_path_buf())),
    }
}

/// [`mkdir_at`] without the folder it failed on.
pub fn path_mkdir(path: &Path, private: bool, parents: bool, exist_ok: bool) -> io::Result<()> {
    mkdir_at(path, private, parents, exist_ok).map_err(|(error, _)| error)
}

#[cfg(windows)]
mod owner_only {
    use std::ffi::c_void;
    use std::os::windows::ffi::OsStrExt;
    use std::path::Path;

    #[repr(C)]
    struct SecurityAttributes {
        length: u32,
        descriptor: *mut c_void,
        inherit: i32,
    }

    #[link(name = "advapi32")]
    extern "system" {
        fn ConvertStringSecurityDescriptorToSecurityDescriptorW(
            sddl: *const u16,
            revision: u32,
            descriptor: *mut *mut c_void,
            size: *mut u32,
        ) -> i32;
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn CreateDirectoryW(path: *const u16, attributes: *const SecurityAttributes) -> i32;
        fn LocalFree(memory: *mut c_void) -> *mut c_void;
    }

    /// The DACL CPython gives `os.mkdir(path, 0o700)` on Windows: protected, inherited by what is made inside,
    /// full control for SYSTEM, the Administrators and the owner.
    pub const OWNER_ONLY: &str = "D:P(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)(A;OICI;FA;;;OW)";

    /// `CreateDirectoryW` with the owner-only DACL, as CPython's `os.mkdir(path, 0o700)`.
    pub fn create_dir(path: &Path) -> std::io::Result<()> {
        let sddl: Vec<u16> = OWNER_ONLY.encode_utf16().chain(Some(0)).collect();
        let wide: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
        let mut descriptor: *mut c_void = std::ptr::null_mut();
        let mut size = 0u32;
        // SAFETY: `sddl` is a NUL-terminated UTF-16 string; `descriptor` and `size` are valid out pointers. The
        // descriptor the call allocates is freed with LocalFree below.
        let converted = unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(sddl.as_ptr(), 1, &mut descriptor, &mut size)
        };
        if converted == 0 {
            return Err(std::io::Error::last_os_error());
        }
        let attributes = SecurityAttributes {
            length: std::mem::size_of::<SecurityAttributes>() as u32,
            descriptor,
            inherit: 0,
        };
        // SAFETY: `wide` is a NUL-terminated UTF-16 path and `attributes` points at a valid security descriptor
        // for the length of the call.
        let made = unsafe { CreateDirectoryW(wide.as_ptr(), &attributes) };
        let error = (made == 0).then(std::io::Error::last_os_error);
        // SAFETY: `descriptor` was allocated by ConvertStringSecurityDescriptorToSecurityDescriptorW and is not used
        // after this.
        unsafe { LocalFree(descriptor) };
        match error {
            Some(error) => Err(error),
            None => Ok(()),
        }
    }
}

/// `tempfile.TemporaryDirectory(prefix=...)`: a new folder, removed with everything in it when this is dropped.
#[derive(Debug)]
pub struct TempDir(PathBuf);

impl TempDir {
    /// A new folder named `prefix` and eight random characters in the system's folder for temporary files.
    pub fn new(prefix: &str) -> io::Result<TempDir> {
        mkdtemp(prefix, None).map(TempDir)
    }

    /// A folder made already ([`mkdtemp`]), removed when this is dropped.
    pub fn adopt(path: PathBuf) -> TempDir {
        TempDir(path)
    }

    pub fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        remove_tree(&self.0);
    }
}

/// Removes a folder and everything in it, read-only files too (as TemporaryDirectory's cleanup does); errors are
/// left alone.
pub fn remove_tree(path: &Path) {
    if fs::remove_dir_all(path).is_ok() || !path.exists() {
        return;
    }
    let mut stack = vec![path.to_path_buf()];
    while let Some(folder) = stack.pop() {
        let Ok(entries) = fs::read_dir(&folder) else { continue };
        for entry in entries.flatten() {
            let entry = entry.path();
            let Ok(meta) = fs::symlink_metadata(&entry) else {
                continue;
            };
            if meta.is_dir() {
                stack.push(entry.clone());
            }
            let mut permissions = meta.permissions();
            if permissions.readonly() {
                #[allow(clippy::permissions_set_readonly_false)]
                permissions.set_readonly(false);
                let _ = fs::set_permissions(&entry, permissions);
            }
        }
    }
    let _ = fs::remove_dir_all(path);
}
