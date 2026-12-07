// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! `ConvertFrom-Json` of Windows PowerShell 5.1: .NET's JavaScriptSerializer reads the text (PowerShell gives it a
//! RecursionLimit of 102 and a type resolver), then PowerShell turns each dictionary into a `[pscustomobject]`.
//! Measured on Windows 11:
//!
//! - a number is an [int] or a [long] while it fits, else (no exponent) a [decimal] that keeps every digit it was
//!   written with, else a [double] read by .NET's own code ([`netfx`]); past a double it throws
//!   "Invalid JSON primitive: 1e400.";
//! - NaN, Infinity and -Infinity are doubles; a lone surrogate in a string is U+FFFD, a pair stays a pair;
//! - a value deeper than 102 throws "RecursionLimit exceeded. (index): text", the index where it was met;
//! - a key written twice keeps its first place and its last value; two keys that differ only in case throw (the
//!   first met, in document order, depth first), and so does an empty key;
//! - `"__type"` (JavaScriptSerializer's type field): a text, a number or true/false is taken away, null stays, an
//!   object or a list throws.
//!
//! Not modeled: what Python's json cannot read either (single quotes, keys without quotes, comments; such a text
//! gets Python's words), and `"\/Date(n)\/"` (a [DateTime] there), which neither Python's json nor Chrome writes.

use crate::netfx;
use crate::pyjson;

use super::Ps;

/// The deepest a value may be in what ConvertFrom-Json reads (PowerShell's `-Depth` default 100, plus 2): the
/// outermost value is 1, and a value deeper than this throws.
pub const JSON_RECURSION_LIMIT: usize = 102;

const NO_STRING_CONSTRUCTOR: &str = "No parameterless constructor defined for type of 'System.String'.";
const NO_STRING_ARRAY: &str = "Type 'System.String' is not supported for deserialization of an array.";
const EMPTY_NAME: &str = "Cannot process argument because the value of argument \"name\" is not valid. Change the \
                          value of the \"name\" argument and run the operation again.";

/// `$text | ConvertFrom-Json`: the value (an empty text or only spaces gives $null, without throwing). Err: the
/// words of what it threw (Python's json's for a text it cannot read either).
pub fn convert_from_json(text: &str) -> Result<Ps, String> {
    let mut reader = Reader { text, at: 0 };
    reader.skip_space();
    if reader.at == text.len() {
        return Ok(Ps::Null);
    }
    let value = match reader.value(0) {
        Ok(value) => {
            reader.skip_space();
            if reader.at != text.len() {
                return Err(python_words(text));
            }
            value
        }
        Err(Fault::Threw(words)) => return Err(words),
        Err(Fault::Grammar) => return Err(python_words(text)),
    };
    check_keys(&value)?;
    Ok(value)
}

/// Python's json words for a text it cannot read.
fn python_words(text: &str) -> String {
    match pyjson::loads(text) {
        Err(e) => e.to_string(),
        Ok(_) => "Invalid JSON primitive.".into(),
    }
}

enum Fault {
    /// What JavaScriptSerializer threw, in its words.
    Threw(String),
    /// Not JSON Python's json reads.
    Grammar,
}

struct Reader<'a> {
    text: &'a str,
    at: usize,
}

impl Reader<'_> {
    fn peek(&self) -> Option<u8> {
        self.text.as_bytes().get(self.at).copied()
    }

    fn skip_space(&mut self) {
        while matches!(self.peek(), Some(b' ' | b'\t' | b'\n' | b'\r')) {
            self.at += 1;
        }
    }

    fn expect(&mut self, byte: u8) -> Result<(), Fault> {
        self.skip_space();
        if self.peek() != Some(byte) {
            return Err(Fault::Grammar);
        }
        self.at += 1;
        Ok(())
    }

    /// JavaScriptSerializer's DeserializeInternal: the depth is counted where the value is entered (before the
    /// spaces in front of it), and that place is what the RecursionLimit message names, in UTF-16 units.
    fn value(&mut self, depth: usize) -> Result<Ps, Fault> {
        let depth = depth + 1;
        if depth > JSON_RECURSION_LIMIT {
            let index = self.text[..self.at].encode_utf16().count();
            return Err(Fault::Threw(format!(
                "RecursionLimit exceeded. ({index}): {}",
                self.text
            )));
        }
        self.skip_space();
        match self.peek() {
            Some(b'{') => self.object(depth),
            Some(b'[') => self.list(depth),
            Some(b'"') => Ok(Ps::Str(self.string()?)),
            Some(_) => self.primitive(),
            None => Err(Fault::Grammar),
        }
    }

    fn object(&mut self, depth: usize) -> Result<Ps, Fault> {
        self.at += 1;
        let mut pairs: Vec<(String, Ps)> = Vec::new();
        self.skip_space();
        if self.peek() == Some(b'}') {
            self.at += 1;
            return Ok(Ps::Object(pairs));
        }
        loop {
            self.skip_space();
            if self.peek() != Some(b'"') {
                return Err(Fault::Grammar);
            }
            let key = self.string()?;
            self.expect(b':')?;
            let value = self.value(depth)?;
            // a Dictionary<string, object>: the same key again keeps its place and takes the new value
            match pairs.iter_mut().find(|(k, _)| *k == key) {
                Some((_, old)) => *old = value,
                None => pairs.push((key, value)),
            }
            self.skip_space();
            match self.peek() {
                Some(b',') => self.at += 1,
                Some(b'}') => {
                    self.at += 1;
                    break;
                }
                _ => return Err(Fault::Grammar),
            }
        }
        // the type field, read with PowerShell's type resolver
        if let Some(i) = pairs.iter().position(|(k, _)| k == "__type") {
            match pairs[i].1 {
                Ps::Null => {}
                Ps::Object(_) | Ps::Ordered(_) => return Err(Fault::Threw(NO_STRING_CONSTRUCTOR.into())),
                Ps::List(_) => return Err(Fault::Threw(NO_STRING_ARRAY.into())),
                _ => {
                    pairs.remove(i);
                }
            }
        }
        Ok(Ps::Object(pairs))
    }

    fn list(&mut self, depth: usize) -> Result<Ps, Fault> {
        self.at += 1;
        let mut items = Vec::new();
        self.skip_space();
        if self.peek() == Some(b']') {
            self.at += 1;
            return Ok(Ps::List(items));
        }
        loop {
            // an item is entered where it starts, past the spaces before it
            self.skip_space();
            items.push(self.value(depth)?);
            self.skip_space();
            match self.peek() {
                Some(b',') => self.at += 1,
                Some(b']') => {
                    self.at += 1;
                    return Ok(Ps::List(items));
                }
                _ => return Err(Fault::Grammar),
            }
        }
    }

    /// A string as Python's json reads it (no raw control character), each lone surrogate as U+FFFD.
    fn string(&mut self) -> Result<String, Fault> {
        let bytes = self.text.as_bytes();
        self.at += 1;
        let mut units: Vec<u16> = Vec::new();
        loop {
            let start = self.at;
            while self.at < bytes.len() && bytes[self.at] != b'"' && bytes[self.at] != b'\\' && bytes[self.at] >= 0x20 {
                self.at += 1;
            }
            units.extend(self.text[start..self.at].encode_utf16());
            match bytes.get(self.at) {
                Some(b'"') => {
                    self.at += 1;
                    return Ok(String::from_utf16_lossy(&units));
                }
                Some(b'\\') => {
                    let unit = match bytes.get(self.at + 1) {
                        Some(b'"') => 0x22,
                        Some(b'\\') => 0x5c,
                        Some(b'/') => 0x2f,
                        Some(b'b') => 0x08,
                        Some(b'f') => 0x0c,
                        Some(b'n') => 0x0a,
                        Some(b'r') => 0x0d,
                        Some(b't') => 0x09,
                        Some(b'u') => {
                            let hex = self.text.get(self.at + 2..self.at + 6).ok_or(Fault::Grammar)?;
                            if !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
                                return Err(Fault::Grammar);
                            }
                            self.at += 4;
                            u16::from_str_radix(hex, 16).map_err(|_| Fault::Grammar)?
                        }
                        _ => return Err(Fault::Grammar),
                    };
                    self.at += 2;
                    units.push(unit);
                }
                _ => return Err(Fault::Grammar),
            }
        }
    }

    /// JavaScriptSerializer's DeserializePrimitiveObject on a token Python's json reads too.
    fn primitive(&mut self) -> Result<Ps, Fault> {
        let rest = &self.text[self.at..];
        for (word, value) in [("null", Ps::Null), ("true", Ps::Bool(true)), ("false", Ps::Bool(false))] {
            if rest.starts_with(word) {
                self.at += word.len();
                return Ok(value);
            }
        }
        let token = if let Some(word) = ["NaN", "Infinity", "-Infinity"]
            .into_iter()
            .find(|w| rest.starts_with(w))
        {
            word
        } else {
            &rest[..number_length(rest).ok_or(Fault::Grammar)?]
        };
        self.at += token.len();
        let invalid = || Fault::Threw(format!("Invalid JSON primitive: {token}."));
        // an exponent anywhere makes it a double
        if !token.contains(['e', 'E']) {
            if !token.contains('.') {
                if let Ok(n) = token.parse::<i64>() {
                    return Ok(Ps::Int(n));
                }
            }
            if let Some(d) = netfx::parse_decimal(token) {
                return Ok(Ps::Decimal(d));
            }
        }
        netfx::parse_double(token).map(Ps::Double).ok_or_else(invalid)
    }
}

/// The length of the JSON number at the start of `text` (`-?(0|[1-9]\d*)(\.\d+)?([eE][-+]?\d+)?`), None if none.
fn number_length(text: &str) -> Option<usize> {
    let b = text.as_bytes();
    let digits = |from: usize| b[from..].iter().take_while(|c| c.is_ascii_digit()).count();
    let mut at = usize::from(b.first() == Some(&b'-'));
    match b.get(at) {
        Some(b'0') => at += 1,
        Some(b'1'..=b'9') => at += digits(at),
        _ => return None,
    }
    if b.get(at) == Some(&b'.') && digits(at + 1) > 0 {
        at += 1 + digits(at + 1);
    }
    if matches!(b.get(at), Some(b'e' | b'E')) {
        let sign = usize::from(matches!(b.get(at + 1), Some(b'+' | b'-')));
        if digits(at + 1 + sign) > 0 {
            at += 1 + sign + digits(at + 1 + sign);
        }
    }
    Some(at)
}

/// PowerShell's PopulateFromDictionary: in document order, depth first, a key is checked (an empty one throws, one
/// that matches an earlier key whatever its case throws) before its value is gone into.
fn check_keys(value: &Ps) -> Result<(), String> {
    match value {
        Ps::Object(pairs) => {
            for (i, (key, item)) in pairs.iter().enumerate() {
                if key.is_empty() {
                    return Err(EMPTY_NAME.into());
                }
                if let Some((first, _)) = pairs[..i].iter().find(|(k, _)| netfx::equals_ignore_case(k, key)) {
                    return Err(format!(
                        "Cannot convert the JSON string because a dictionary that was converted from the string \
                         contains the duplicated keys '{first}' and '{key}'."
                    ));
                }
                check_keys(item)?;
            }
            Ok(())
        }
        Ps::List(items) => items.iter().try_for_each(check_keys),
        _ => Ok(()),
    }
}
