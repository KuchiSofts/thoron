// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! JSON as Python 3.12's `json` module reads and writes it, with the values kept as Python keeps them, for the
//! programs that print or write what a Python tool printed or wrote: `json.loads` with Python's own words for what
//! is not JSON (`Expecting value: line 1 column 1 (char 0)`, the RecursionError, the 4300-digit ValueError), and
//! `json.dumps` with its options (`indent`, `separators`, `ensure_ascii`, `sort_keys`, `allow_nan`) byte for byte.
//! Values compare (`==`), print (`repr`, `str`) and count as true as Python's do.
//!
//! Objects keep their keys in the order they first came (a repeated key keeps its first place and takes its last
//! value, as a dict does), integers stay exact whatever their length, NaN and Infinity are read, and a string holds
//! any code point, a lone surrogate too ([`Text`]).
//!
//! Nothing here recurses on a value: reading, dropping, copying, comparing and writing go by lists of their own, so
//! no input can use up the stack. Like [`crate::json`], the reader stops at [`MOST_DEPTH`] levels (where Python 3.12
//! stops) and at [`MOST_NODES`] values.

use std::collections::HashMap;
use std::fmt;

pub use crate::json::{MOST_DEPTH, MOST_NODES};

mod access;
/// `json!` for these values ([`py_json!`](crate::py_json)).
pub use crate::py_json as json;
pub use access::{Entry, Locate, Map, MapKey, ToValue, NULL};

/// The longest integer Python reads (`sys.get_int_max_str_digits()`).
use crate::python::MOST_INT_DIGITS;
/// Objects with more keys than this get an index while they are read and compared.
const INDEXED: usize = 16;

// --- text: UTF-8 that may hold surrogates ----------------------------------------------------------------------

/// A Python str: any code point, a lone surrogate too (JSON's `"\ud800"` makes one), held as UTF-8 holds code
/// points, a surrogate written the way UTF-8 writes any other code point of its size (WTF-8). Texts compare and
/// sort by code point, as Python's do.
#[derive(Clone, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Text(Vec<u8>);

impl Text {
    pub fn new() -> Text {
        Text(Vec::new())
    }

    /// The text of `bytes`: UTF-8, where a surrogate may be written as UTF-8 writes its code point.
    pub fn from_wtf8(bytes: Vec<u8>) -> Text {
        Text(bytes)
    }

    pub fn from_code_points(code_points: impl IntoIterator<Item = u32>) -> Text {
        let mut text = Text::new();
        for cp in code_points {
            text.push(cp);
        }
        text
    }

    /// The text of UTF-16 code units (Windows' text): a pair is its character, a lone surrogate stays itself.
    pub fn from_utf16(units: &[u16]) -> Text {
        let mut text = Text::new();
        for unit in char::decode_utf16(units.iter().copied()) {
            text.push(unit.map_or_else(|lone| u32::from(lone.unpaired_surrogate()), u32::from));
        }
        text
    }

    /// The text in UTF-16 code units, a lone surrogate as itself.
    pub fn to_utf16(&self) -> Vec<u16> {
        let mut units = Vec::with_capacity(self.0.len());
        for cp in self.code_points() {
            if cp >= 0x10000 {
                let v = cp - 0x10000;
                units.push(0xD800 | (v >> 10) as u16);
                units.push(0xDC00 | (v & 0x3FF) as u16);
            } else {
                units.push(cp as u16);
            }
        }
        units
    }

    /// Python's str of an OS string (`os.fsdecode`, what `sys.argv` and `os.listdir` give): on Windows its UTF-16
    /// with any lone surrogate kept; elsewhere UTF-8, each byte that is not UTF-8 as U+DC80 to U+DCFF
    /// (surrogateescape).
    pub fn from_os(text: &std::ffi::OsStr) -> Text {
        #[cfg(windows)]
        {
            use std::os::windows::ffi::OsStrExt;
            let units: Vec<u16> = text.encode_wide().collect();
            Text::from_utf16(&units)
        }
        #[cfg(not(windows))]
        {
            use std::os::unix::ffi::OsStrExt;
            let mut bytes = text.as_bytes();
            let mut out = Text::new();
            loop {
                match std::str::from_utf8(bytes) {
                    Ok(valid) => {
                        out.push_str(valid);
                        return out;
                    }
                    Err(error) => {
                        let (valid, rest) = bytes.split_at(error.valid_up_to());
                        out.push_str(std::str::from_utf8(valid).unwrap_or_default());
                        let bad = error.error_len().unwrap_or(rest.len());
                        for byte in &rest[..bad] {
                            out.push(0xDC00 + u32::from(*byte));
                        }
                        bytes = &rest[bad..];
                    }
                }
            }
        }
    }

    /// The OS string Python passes on for this str (`os.fsencode`, the reverse of [`Text::from_os`]): on Windows
    /// UTF-16 with a lone surrogate as itself; elsewhere UTF-8 with U+DC80 to U+DCFF back as their bytes (another
    /// lone surrogate, which Python refuses to encode, as U+FFFD).
    pub fn to_os(&self) -> std::ffi::OsString {
        #[cfg(windows)]
        {
            use std::os::windows::ffi::OsStringExt;
            std::ffi::OsString::from_wide(&self.to_utf16())
        }
        #[cfg(not(windows))]
        {
            use std::os::unix::ffi::OsStringExt;
            let mut bytes = Vec::with_capacity(self.0.len());
            for (cp, raw) in self.code_points_with_bytes() {
                if (0xDC80..=0xDCFF).contains(&cp) {
                    bytes.push((cp - 0xDC00) as u8);
                } else if (0xD800..0xE000).contains(&cp) {
                    bytes.extend_from_slice("\u{fffd}".as_bytes());
                } else {
                    bytes.extend_from_slice(raw);
                }
            }
            std::ffi::OsString::from_vec(bytes)
        }
    }

    /// The text as Python writes it on stderr (UTF-8, errors="backslashreplace"): a lone surrogate as `\udcxx`.
    pub fn backslashreplace(&self) -> String {
        if let Some(plain) = self.as_str() {
            return plain.to_string();
        }
        self.code_points()
            .map(|cp| char::from_u32(cp).map_or_else(|| format!("\\u{cp:04x}"), String::from))
            .collect()
    }

    /// Adds one code point (a surrogate too).
    pub fn push(&mut self, cp: u32) {
        push_code_point(&mut self.0, cp);
    }

    pub fn push_str(&mut self, text: &str) {
        self.0.extend_from_slice(text.as_bytes());
    }

    pub fn push_text(&mut self, text: &Text) {
        self.0.extend_from_slice(&text.0);
    }

    /// The text in UTF-8, a surrogate as UTF-8 would write its code point (Python's "surrogatepass").
    pub fn as_bytes(&self) -> &[u8] {
        &self.0
    }

    pub fn into_bytes(self) -> Vec<u8> {
        self.0
    }

    /// The text, when it holds no surrogate.
    pub fn as_str(&self) -> Option<&str> {
        std::str::from_utf8(&self.0).ok()
    }

    /// Python's `text.encode("utf-16-le", "surrogatepass").decode("utf-16-le", "replace")`: a surrogate pair held
    /// as two code points becomes its character, a lone surrogate U+FFFD.
    pub fn to_string_lossy(&self) -> String {
        match self.as_str() {
            Some(text) => text.to_string(),
            None => String::from_utf16_lossy(&self.to_utf16()),
        }
    }

    /// Python's `text.encode("utf-8", "replace")`: each surrogate becomes `?`.
    pub fn utf8_replace(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(self.0.len());
        for (cp, bytes) in self.code_points_with_bytes() {
            if (0xD800..0xE000).contains(&cp) {
                out.push(b'?');
            } else {
                out.extend_from_slice(bytes);
            }
        }
        out
    }

    /// The code points; a byte that starts none (never in a text made here) is U+FFFD.
    pub fn code_points(&self) -> impl Iterator<Item = u32> + '_ {
        self.code_points_with_bytes().map(|(cp, _)| cp)
    }

    fn code_points_with_bytes(&self) -> impl Iterator<Item = (u32, &[u8])> + '_ {
        let text = &self.0;
        let mut i = 0;
        std::iter::from_fn(move || {
            let (cp, n) = code_point_at(text, i)?;
            let bytes = &text[i..i + n];
            i += n;
            Some((cp, bytes))
        })
    }

    /// The number of code points, as Python's `len` counts them.
    pub fn len(&self) -> usize {
        self.0.iter().filter(|b| (**b & 0xC0) != 0x80).count()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Python's `repr` of the text: a lone surrogate written `\udXXX`.
    pub fn repr(&self) -> String {
        if let Some(plain) = self.as_str() {
            return crate::python::repr(plain);
        }
        let points: Vec<u32> = self.code_points().collect();
        let has = |q: u32| points.contains(&q);
        let quote = if has(0x27) && !has(0x22) { '"' } else { '\'' };
        let mut out = String::from(quote);
        for cp in points {
            match char::from_u32(cp) {
                Some(ch) if ch == quote => {
                    out.push('\\');
                    out.push(ch);
                }
                Some(ch @ ('"' | '\'')) => out.push(ch),
                Some(ch) => {
                    let one = crate::python::repr(&ch.to_string());
                    out.push_str(&one[1..one.len() - 1]);
                }
                None => out.push_str(&format!("\\u{cp:04x}")),
            }
        }
        out.push(quote);
        out
    }
}

impl From<&str> for Text {
    fn from(text: &str) -> Text {
        Text(text.as_bytes().to_vec())
    }
}

impl From<String> for Text {
    fn from(text: String) -> Text {
        Text(text.into_bytes())
    }
}

impl From<&String> for Text {
    fn from(text: &String) -> Text {
        Text(text.as_bytes().to_vec())
    }
}

impl PartialEq<str> for Text {
    fn eq(&self, other: &str) -> bool {
        self.0 == other.as_bytes()
    }
}

impl PartialEq<&str> for Text {
    fn eq(&self, other: &&str) -> bool {
        self.0 == other.as_bytes()
    }
}

impl fmt::Debug for Text {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.repr())
    }
}

/// The code point that starts at `text[i]` and its length in bytes; a byte that starts none is U+FFFD.
fn code_point_at(text: &[u8], i: usize) -> Option<(u32, usize)> {
    let b = u32::from(*text.get(i)?);
    let cont = |k: usize| text.get(i + k).is_some_and(|c| c & 0xC0 == 0x80);
    let at = |k: usize| u32::from(text[i + k]) & 0x3F;
    Some(if b < 0x80 {
        (b, 1)
    } else if (0xC0..0xE0).contains(&b) && cont(1) {
        (((b & 0x1F) << 6) | at(1), 2)
    } else if (0xE0..0xF0).contains(&b) && cont(1) && cont(2) {
        (((b & 0x0F) << 12) | (at(1) << 6) | at(2), 3)
    } else if (0xF0..0xF8).contains(&b) && cont(1) && cont(2) && cont(3) {
        (((b & 0x07) << 18) | (at(1) << 12) | (at(2) << 6) | at(3), 4)
    } else {
        (0xFFFD, 1)
    })
}

/// UTF-8's own layout, applied to surrogates too.
fn push_code_point(out: &mut Vec<u8>, cp: u32) {
    if cp < 0x80 {
        out.push(cp as u8);
    } else if cp < 0x800 {
        out.extend([0xC0 | (cp >> 6) as u8, 0x80 | (cp & 0x3F) as u8]);
    } else if cp < 0x10000 {
        out.extend([
            0xE0 | (cp >> 12) as u8,
            0x80 | ((cp >> 6) & 0x3F) as u8,
            0x80 | (cp & 0x3F) as u8,
        ]);
    } else {
        out.extend([
            0xF0 | (cp >> 18) as u8,
            0x80 | ((cp >> 12) & 0x3F) as u8,
            0x80 | ((cp >> 6) & 0x3F) as u8,
            0x80 | (cp & 0x3F) as u8,
        ]);
    }
}

// --- values ----------------------------------------------------------------------------------------------------

/// A value as Python holds what `json.loads` gives.
#[derive(Default)]
pub enum Value {
    #[default]
    Null,
    Bool(bool),
    /// An integer of any size, as Python's `str` writes it (no `-0`, no leading zero).
    Int(String),
    Float(f64),
    Str(Text),
    List(Vec<Value>),
    /// An object: each key once, in the order it first came.
    Map(Map),
}

/// The pairs of an object, a key given twice keeping its first place and its last value.
pub fn pairs<K: Into<Text>>(list: impl IntoIterator<Item = (K, Value)>) -> Vec<(Text, Value)> {
    let mut out = Value::Map(Map::new());
    for (key, value) in list {
        out.set(key, value);
    }
    out.into_map().unwrap_or_default()
}

impl Value {
    pub fn str(text: &str) -> Value {
        Value::Str(Text::from(text))
    }

    pub fn int(value: i64) -> Value {
        Value::Int(value.to_string())
    }

    /// An object of these keys and values, in this order (a key given twice keeps its first place and its last
    /// value, as a Python dict does).
    pub fn map<K: Into<Text>>(list: impl IntoIterator<Item = (K, Value)>) -> Value {
        Value::Map(Map::from(pairs(list)))
    }

    /// The value of a key in an object (Python's `dict.get`), or of a place in a list; None for anything else.
    pub fn get<I: Locate>(&self, index: I) -> Option<&Value> {
        index.locate(self)
    }

    pub fn get_text(&self, key: &Text) -> Option<&Value> {
        let Value::Map(pairs) = self else { return None };
        pairs.iter().find(|(k, _)| k == key).map(|(_, v)| v)
    }

    pub fn get_mut<I: Locate>(&mut self, index: I) -> Option<&mut Value> {
        index.locate_mut(self)
    }

    /// `value[key] = item` on an object: a key that is there keeps its place, a new one comes last. False (and
    /// nothing done) for anything else.
    pub fn set(&mut self, key: impl Into<Text>, item: Value) -> bool {
        let Value::Map(pairs) = self else { return false };
        pairs.insert(key.into(), item);
        true
    }

    /// `del value[key]` (or `pop`) on an object: the keys after it keep their order.
    pub fn remove<K: MapKey + ?Sized>(&mut self, key: &K) -> Option<Value> {
        let Value::Map(pairs) = self else { return None };
        pairs.remove(key)
    }

    pub fn is_null(&self) -> bool {
        matches!(self, Value::Null)
    }

    pub fn is_map(&self) -> bool {
        matches!(self, Value::Map(_))
    }

    pub fn is_list(&self) -> bool {
        matches!(self, Value::List(_))
    }

    /// The text of a string, when it holds no lone surrogate.
    pub fn as_str(&self) -> Option<&str> {
        self.as_text()?.as_str()
    }

    pub fn as_text(&self) -> Option<&Text> {
        match self {
            Value::Str(text) => Some(text),
            _ => None,
        }
    }

    pub fn as_list(&self) -> Option<&[Value]> {
        match self {
            Value::List(items) => Some(items),
            _ => None,
        }
    }

    pub fn as_list_mut(&mut self) -> Option<&mut Vec<Value>> {
        match self {
            Value::List(items) => Some(items),
            _ => None,
        }
    }

    pub fn as_map(&self) -> Option<&[(Text, Value)]> {
        match self {
            Value::Map(pairs) => Some(pairs.as_slice()),
            _ => None,
        }
    }

    pub fn as_map_mut(&mut self) -> Option<&mut Vec<(Text, Value)>> {
        match self {
            Value::Map(pairs) => Some(pairs.pairs_mut()),
            _ => None,
        }
    }

    /// The items of a list, taken out of it.
    pub fn into_list(mut self) -> Option<Vec<Value>> {
        self.as_list_mut().map(std::mem::take)
    }

    /// The pairs of an object, taken out of it.
    pub fn into_map(mut self) -> Option<Vec<(Text, Value)>> {
        self.as_map_mut().map(std::mem::take)
    }

    /// An integer (never a bool) that fits in 64 bits.
    pub fn as_int(&self) -> Option<i64> {
        match self {
            Value::Int(digits) => digits.parse().ok(),
            _ => None,
        }
    }

    /// An integer (never a bool), held to the range of i64: Python's `isinstance(v, int) and not
    /// isinstance(v, bool)`, for comparisons that give the same answer past that range.
    pub fn int_value(&self) -> Option<i64> {
        let Value::Int(digits) = self else { return None };
        Some(
            digits
                .parse::<i64>()
                .unwrap_or(if digits.starts_with('-') { i64::MIN } else { i64::MAX }),
        )
    }

    /// Whether Python counts the value as true: not None, False, zero, or an empty string, list or dict.
    pub fn truthy(&self) -> bool {
        match self {
            Value::Null => false,
            Value::Bool(b) => *b,
            Value::Int(digits) => digits != "0",
            Value::Float(x) => *x != 0.0,
            Value::Str(text) => !text.is_empty(),
            Value::List(items) => !items.is_empty(),
            Value::Map(pairs) => !pairs.is_empty(),
        }
    }

    /// The name of its type in Python.
    pub fn type_name(&self) -> &'static str {
        match self {
            Value::Null => "NoneType",
            Value::Bool(_) => "bool",
            Value::Int(_) => "int",
            Value::Float(_) => "float",
            Value::Str(_) => "str",
            Value::List(_) => "list",
            Value::Map(_) => "dict",
        }
    }

    /// Python's `repr(value)`: `{'name': 'x', 'n': [1, True, None]}`.
    pub fn repr(&self) -> String {
        repr(self)
    }

    /// Python's `str(value)` (what an f-string prints): a string's own text (a lone surrogate as U+FFFD), the
    /// `repr` of anything else.
    pub fn py_str(&self) -> String {
        match self {
            Value::Str(text) => text.to_string_lossy(),
            other => repr(other),
        }
    }
}

impl From<bool> for Value {
    fn from(value: bool) -> Value {
        Value::Bool(value)
    }
}

macro_rules! from_int {
    ($($t:ty),*) => {$(
        impl From<$t> for Value {
            fn from(value: $t) -> Value {
                Value::Int(value.to_string())
            }
        }
    )*};
}

from_int!(i32, i64, i128, u32, u64, usize);

impl From<f64> for Value {
    fn from(value: f64) -> Value {
        Value::Float(value)
    }
}

impl From<&str> for Value {
    fn from(text: &str) -> Value {
        Value::Str(Text::from(text))
    }
}

impl From<String> for Value {
    fn from(text: String) -> Value {
        Value::Str(Text::from(text))
    }
}

impl From<Text> for Value {
    fn from(text: Text) -> Value {
        Value::Str(text)
    }
}

impl From<Vec<Value>> for Value {
    fn from(items: Vec<Value>) -> Value {
        Value::List(items)
    }
}

impl<T: Into<Value>> From<Option<T>> for Value {
    fn from(value: Option<T>) -> Value {
        value.map_or(Value::Null, Into::into)
    }
}

impl Drop for Value {
    fn drop(&mut self) {
        // the children go to a list of their own, so a deep value is dropped without recursion
        let mut pending: Vec<Value> = Vec::new();
        match self {
            Value::List(items) if !items.is_empty() => pending.append(items),
            Value::Map(pairs) if !pairs.is_empty() => pending.extend(pairs.drain(..).map(|(_, v)| v)),
            _ => return,
        }
        while let Some(mut value) = pending.pop() {
            match &mut value {
                Value::List(items) => pending.append(items),
                Value::Map(pairs) => pending.extend(pairs.drain(..).map(|(_, v)| v)),
                _ => {}
            }
        }
    }
}

impl Clone for Value {
    /// Python's `copy.deepcopy`.
    fn clone(&self) -> Value {
        enum Step<'a> {
            Visit(&'a Value),
            List(usize),
            Map(&'a [(Text, Value)]),
        }
        let mut steps = vec![Step::Visit(self)];
        let mut made: Vec<Value> = Vec::new();
        while let Some(step) = steps.pop() {
            match step {
                Step::Visit(Value::List(items)) => {
                    steps.push(Step::List(items.len()));
                    steps.extend(items.iter().rev().map(Step::Visit));
                }
                Step::Visit(Value::Map(pairs)) => {
                    steps.push(Step::Map(pairs));
                    steps.extend(pairs.iter().rev().map(|(_, v)| Step::Visit(v)));
                }
                Step::Visit(Value::Null) => made.push(Value::Null),
                Step::Visit(Value::Bool(b)) => made.push(Value::Bool(*b)),
                Step::Visit(Value::Int(digits)) => made.push(Value::Int(digits.clone())),
                Step::Visit(Value::Float(f)) => made.push(Value::Float(*f)),
                Step::Visit(Value::Str(text)) => made.push(Value::Str(text.clone())),
                Step::List(count) => {
                    let items = made.split_off(made.len() - count);
                    made.push(Value::List(items));
                }
                Step::Map(pairs) => {
                    let values = made.split_off(made.len() - pairs.len());
                    let pairs: Vec<(Text, Value)> = pairs.iter().map(|(k, _)| k.clone()).zip(values).collect();
                    made.push(Value::Map(Map::from(pairs)));
                }
            }
        }
        made.pop().unwrap_or(Value::Null)
    }
}

/// An integer as decimal digits, the way Python prints it, when `value` is a whole number.
fn whole(value: f64) -> Option<String> {
    if !value.is_finite() || value.fract() != 0.0 {
        return None;
    }
    let digits = format!("{value:.0}");
    Some(if digits == "-0" { "0".into() } else { digits })
}

/// Python's `==` between two numbers or other scalars (True is 1, 1.0 is 1, NaN is nothing).
fn scalar_eq(a: &Value, b: &Value) -> bool {
    fn number(v: &Value) -> Option<Result<&str, f64>> {
        match v {
            Value::Bool(b) => Some(Ok(if *b { "1" } else { "0" })),
            Value::Int(digits) => Some(Ok(digits)),
            Value::Float(f) => Some(Err(*f)),
            _ => None,
        }
    }
    match (a, b) {
        (Value::Null, Value::Null) => true,
        (Value::Str(x), Value::Str(y)) => x == y,
        _ => match (number(a), number(b)) {
            (Some(Ok(x)), Some(Ok(y))) => x == y,
            (Some(Err(x)), Some(Err(y))) => x == y,
            (Some(Ok(x)), Some(Err(y))) | (Some(Err(y)), Some(Ok(x))) => whole(y).is_some_and(|y| y == x),
            _ => false,
        },
    }
}

impl PartialEq for Value {
    /// Python's `==`: numbers by value whatever their kind, objects whatever the order of their keys, lists item
    /// by item.
    fn eq(&self, other: &Value) -> bool {
        let mut pairs = vec![(self, other)];
        while let Some((a, b)) = pairs.pop() {
            match (a, b) {
                (Value::List(x), Value::List(y)) => {
                    if x.len() != y.len() {
                        return false;
                    }
                    pairs.extend(x.iter().zip(y));
                }
                (Value::Map(x), Value::Map(y)) => {
                    if x.len() != y.len() {
                        return false;
                    }
                    if x.len() <= INDEXED {
                        for (key, value) in x {
                            match y.iter().find(|(k, _)| k == key) {
                                Some((_, other)) => pairs.push((value, other)),
                                None => return false,
                            }
                        }
                    } else {
                        let index: HashMap<&Text, &Value> = y.iter().map(|(k, v)| (k, v)).collect();
                        for (key, value) in x {
                            match index.get(key) {
                                Some(other) => pairs.push((value, other)),
                                None => return false,
                            }
                        }
                    }
                }
                (Value::List(_) | Value::Map(_), _) | (_, Value::List(_) | Value::Map(_)) => return false,
                _ => {
                    if !scalar_eq(a, b) {
                        return false;
                    }
                }
            }
        }
        true
    }
}

impl fmt::Debug for Value {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&dumps(self, Style::default()))
    }
}

// --- reading ---------------------------------------------------------------------------------------------------

/// Why a text is not read, in Python's words.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// `json.JSONDecodeError`: what was expected, and where (in characters, lines and columns from 1).
    Decode {
        message: &'static str,
        pos: usize,
        line: usize,
        column: usize,
    },
    /// `RecursionError`: nested deeper than Python reads.
    Recursion { object: bool },
    /// `ValueError`: an integer with more digits than Python reads.
    IntTooLong { digits: usize },
    /// `UnicodeDecodeError` of `json.loads(bytes)`: the bytes are not in their encoding.
    Unicode(String),
    /// `MemoryError`: more than [`MOST_NODES`] values, a limit of this reader.
    TooManyValues,
    /// With [`Read::whole_numbers`]: a fraction, an exponent, NaN or Infinity.
    NotWhole,
    /// With [`Read::single_keys`]: this key came twice in one object.
    Duplicate(Text),
}

impl Error {
    /// The name of the Python exception.
    pub fn python_name(&self) -> &'static str {
        match self {
            Error::Decode { .. } => "JSONDecodeError",
            Error::Recursion { .. } => "RecursionError",
            Error::IntTooLong { .. } | Error::NotWhole | Error::Duplicate(_) => "ValueError",
            Error::Unicode(_) => "UnicodeDecodeError",
            Error::TooManyValues => "MemoryError",
        }
    }

    /// The name a traceback gives the exception (`json.decoder.JSONDecodeError`).
    pub fn qualified_name(&self) -> &'static str {
        match self {
            Error::Decode { .. } => "json.decoder.JSONDecodeError",
            other => other.python_name(),
        }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Decode {
                message,
                pos,
                line,
                column,
            } => write!(f, "{message}: line {line} column {column} (char {pos})"),
            Error::Recursion { object } => write!(
                f,
                "maximum recursion depth exceeded while decoding a JSON {} from a unicode string",
                if *object { "object" } else { "array" }
            ),
            Error::IntTooLong { digits } => write!(
                f,
                "Exceeds the limit ({MOST_INT_DIGITS} digits) for integer string conversion: value has {digits} \
                 digits; use sys.set_int_max_str_digits() to increase the limit"
            ),
            Error::Unicode(text) => f.write_str(text),
            Error::TooManyValues => write!(f, "more than {MOST_NODES} values"),
            Error::NotWhole => f.write_str("not a whole number"),
            Error::Duplicate(key) => write!(f, "repeated key {}", key.repr()),
        }
    }
}

impl std::error::Error for Error {}

/// How `json.loads` is called.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Read {
    /// The deepest nesting read: [`MOST_DEPTH`], where Python 3.12 stops, or less where the Python code ran
    /// deeper in its own calls.
    pub most_depth: usize,
    /// A fraction, an exponent, NaN or Infinity is refused where it is met (`parse_float` and `parse_constant`
    /// that raise).
    pub whole_numbers: bool,
    /// A key given twice in one object is refused when the object ends (an `object_pairs_hook` that raises).
    pub single_keys: bool,
}

impl Default for Read {
    fn default() -> Read {
        Read {
            most_depth: MOST_DEPTH,
            whole_numbers: false,
            single_keys: false,
        }
    }
}

/// `json.loads(text)`.
pub fn loads(text: &str) -> Result<Value, Error> {
    loads_with(text, Read::default())
}

/// `json.loads(text, ...)` with the hooks of `read`.
pub fn loads_with(text: &str, read: Read) -> Result<Value, Error> {
    parse(text.as_bytes(), read)
}

/// `json.loads(text)` of a str that may hold a lone surrogate.
pub fn loads_text(text: &Text) -> Result<Value, Error> {
    parse(text.as_bytes(), Read::default())
}

/// `json.loads(data)` of bytes: their encoding found as `json.detect_encoding` finds it (UTF-8 unless a BOM or
/// zero bytes say UTF-16 or UTF-32), decoded with "surrogatepass".
pub fn loads_bytes(data: &[u8]) -> Result<Value, Error> {
    loads_bytes_with(data, Read::default())
}

/// [`loads_bytes`] with the hooks of `read`.
pub fn loads_bytes_with(data: &[u8], read: Read) -> Result<Value, Error> {
    parse(&decode(data)?, read)
}

/// The text of `data` in WTF-8, as `data.decode(json.detect_encoding(data), "surrogatepass")` gives it.
fn decode(data: &[u8]) -> Result<Vec<u8>, Error> {
    let starts = |bom: &[u8]| data.starts_with(bom);
    if starts(&[0, 0, 0xFE, 0xFF]) || starts(&[0xFF, 0xFE, 0, 0]) {
        let big = data[0] == 0;
        return decode_wide(&data[4..], 4, big, 4);
    }
    if starts(&[0xFE, 0xFF]) || starts(&[0xFF, 0xFE]) {
        let big = data[0] == 0xFE;
        return decode_wide(&data[2..], 2, big, 2);
    }
    if starts(&[0xEF, 0xBB, 0xBF]) {
        return decode_utf8(&data[3..]);
    }
    if data.len() >= 4 {
        if data[0] == 0 {
            return if data[1] != 0 {
                decode_wide(data, 2, true, 0)
            } else {
                decode_wide(data, 4, true, 0)
            };
        }
        if data[1] == 0 {
            return if data[2] != 0 || data[3] != 0 {
                decode_wide(data, 2, false, 0)
            } else {
                decode_wide(data, 4, false, 0)
            };
        }
    } else if data.len() == 2 {
        if data[0] == 0 {
            return decode_wide(data, 2, true, 0);
        }
        if data[1] == 0 {
            return decode_wide(data, 2, false, 0);
        }
    }
    decode_utf8(data)
}

/// UTF-8 with "surrogatepass": a surrogate written as UTF-8 would write it is taken.
fn decode_utf8(data: &[u8]) -> Result<Vec<u8>, Error> {
    let mut at = 0;
    loop {
        match std::str::from_utf8(&data[at..]) {
            Ok(_) => return Ok(data.to_vec()),
            Err(error) => {
                let start = at + error.valid_up_to();
                let surrogate = data
                    .get(start..start + 3)
                    .is_some_and(|b| b[0] == 0xED && (0xA0..0xC0).contains(&b[1]) && (0x80..0xC0).contains(&b[2]));
                if !surrogate {
                    return Err(Error::Unicode(crate::python::utf8_error_at(
                        data,
                        start,
                        error.error_len(),
                    )));
                }
                at = start + 3;
            }
        }
    }
}

/// UTF-16 (`width` 2) or UTF-32 (4) with "surrogatepass"; `skipped` bytes of BOM came before `data`.
fn decode_wide(data: &[u8], width: usize, big: bool, skipped: usize) -> Result<Vec<u8>, Error> {
    let name = match (width, big) {
        (2, true) => "utf-16-be",
        (2, false) => "utf-16-le",
        (_, true) => "utf-32-be",
        _ => "utf-32-le",
    };
    let unit = |i: usize| -> u32 {
        let bytes = &data[i..i + width];
        let mut value = 0u32;
        for k in 0..width {
            let byte = if big { bytes[k] } else { bytes[width - 1 - k] };
            value = (value << 8) | u32::from(byte);
        }
        value
    };
    let fail = |start: usize, end: usize, reason: &str| {
        let (start, end) = (start + skipped, end + skipped);
        Error::Unicode(if end - start <= 1 {
            format!(
                "'{name}' codec can't decode byte 0x{:02x} in position {start}: {reason}",
                data[start - skipped]
            )
        } else {
            format!(
                "'{name}' codec can't decode bytes in position {start}-{}: {reason}",
                end - 1
            )
        })
    };
    let mut out = Vec::with_capacity(data.len());
    let mut i = 0;
    while i < data.len() {
        if i + width > data.len() {
            return Err(fail(i, data.len(), "truncated data"));
        }
        let mut cp = unit(i);
        i += width;
        if width == 4 {
            if cp > 0x10FFFF {
                return Err(fail(i - 4, i, "code point not in range(0x110000)"));
            }
        } else if (0xD800..0xDC00).contains(&cp) && i + 2 <= data.len() {
            let low = unit(i);
            if (0xDC00..0xE000).contains(&low) {
                cp = 0x10000 + ((cp - 0xD800) << 10) + (low - 0xDC00);
                i += 2;
            }
        }
        push_code_point(&mut out, cp);
    }
    Ok(out)
}

fn decode_error(b: &[u8], message: &'static str, at: usize) -> Error {
    let before = &b[..at.min(b.len())];
    let chars = |bytes: &[u8]| bytes.iter().filter(|c| (**c & 0xC0) != 0x80).count();
    let pos = chars(before);
    let line = before.iter().filter(|c| **c == b'\n').count() + 1;
    let column = match before.iter().rposition(|c| *c == b'\n') {
        None => pos + 1,
        Some(nl) => pos - chars(&before[..nl]),
    };
    Error::Decode {
        message,
        pos,
        line,
        column,
    }
}

fn skip(b: &[u8], mut i: usize) -> usize {
    while matches!(b.get(i), Some(b' ' | b'\t' | b'\n' | b'\r')) {
        i += 1;
    }
    i
}

/// The document in `b` (WTF-8).
fn parse(b: &[u8], read: Read) -> Result<Value, Error> {
    if b.starts_with("\u{feff}".as_bytes()) {
        return Err(decode_error(b, "Unexpected UTF-8 BOM (decode using utf-8-sig)", 0));
    }
    let mut reader = Reader { b, read, values: 0 };
    let (value, end) = reader.scan(skip(b, 0))?;
    let end = skip(b, end);
    if end != b.len() {
        return Err(decode_error(b, "Extra data", end));
    }
    Ok(value)
}

struct Reader<'a> {
    b: &'a [u8],
    read: Read,
    /// The values met so far.
    values: usize,
}

enum Open {
    List(Vec<Value>),
    Map {
        pairs: Vec<(Text, Value)>,
        index: Option<HashMap<Text, usize>>,
        key: Text,
        /// The first key that came again.
        repeated: Option<Text>,
    },
}

/// `dict[key] = value`: a repeated key keeps its place and takes the new value, and comes back.
fn insert(
    pairs: &mut Vec<(Text, Value)>,
    index: &mut Option<HashMap<Text, usize>>,
    key: Text,
    value: Value,
) -> Option<Text> {
    let found = match index {
        Some(index) => index.get(&key).copied(),
        None => pairs.iter().position(|(k, _)| *k == key),
    };
    if let Some(at) = found {
        pairs[at].1 = value;
        return Some(key);
    }
    if let Some(index) = index {
        index.insert(key.clone(), pairs.len());
    }
    pairs.push((key, value));
    if index.is_none() && pairs.len() > INDEXED {
        *index = Some(pairs.iter().enumerate().map(|(i, (k, _))| (k.clone(), i)).collect());
    }
    None
}

impl Reader<'_> {
    fn error(&self, message: &'static str, at: usize) -> Error {
        decode_error(self.b, message, at)
    }

    /// A key at `b[i]` (after the `{` or the `,`), its `:` and the whitespace after it: the key and where its
    /// value starts.
    fn key(&self, i: usize) -> Result<(Text, usize), Error> {
        let b = self.b;
        if b.get(i) != Some(&b'"') {
            return Err(self.error("Expecting property name enclosed in double quotes", i));
        }
        let (key, after) = self.string(i + 1)?;
        let colon = skip(b, after);
        if b.get(colon) != Some(&b':') {
            return Err(self.error("Expecting ':' delimiter", colon));
        }
        Ok((key, skip(b, colon + 1)))
    }

    /// The value that starts at `b[i]`, and where it ends: the scanner of Python's `_json` module, with a list of
    /// the open containers in place of its recursion.
    fn scan(&mut self, mut i: usize) -> Result<(Value, usize), Error> {
        let b = self.b;
        let mut open: Vec<Open> = Vec::new();
        loop {
            self.values += 1;
            if self.values > MOST_NODES {
                return Err(Error::TooManyValues);
            }
            let (mut value, mut end) = match b.get(i) {
                None => return Err(self.error("Expecting value", i)),
                Some(b'"') => {
                    let (s, end) = self.string(i + 1)?;
                    (Value::Str(s), end)
                }
                Some(first @ (b'{' | b'[')) => {
                    let object = *first == b'{';
                    if open.len() >= self.read.most_depth {
                        return Err(Error::Recursion { object });
                    }
                    let j = skip(b, i + 1);
                    let close = if object { b'}' } else { b']' };
                    if b.get(j) == Some(&close) {
                        (
                            if object {
                                Value::Map(Map::new())
                            } else {
                                Value::List(Vec::new())
                            },
                            j + 1,
                        )
                    } else if object {
                        let (key, after) = self.key(j)?;
                        open.push(Open::Map {
                            pairs: Vec::new(),
                            index: None,
                            key,
                            repeated: None,
                        });
                        i = after;
                        continue;
                    } else {
                        open.push(Open::List(Vec::new()));
                        i = j;
                        continue;
                    }
                }
                Some(_) => self.scalar(i)?,
            };
            // the value is complete: it goes into its container, which may be complete in turn
            loop {
                let Some(frame) = open.last_mut() else {
                    return Ok((value, end));
                };
                let j = skip(b, end);
                let close = match frame {
                    Open::List(items) => {
                        items.push(value);
                        b']'
                    }
                    Open::Map {
                        pairs,
                        index,
                        key,
                        repeated,
                    } => {
                        if let Some(key) = insert(pairs, index, std::mem::take(key), value) {
                            repeated.get_or_insert(key);
                        }
                        b'}'
                    }
                };
                match b.get(j) {
                    Some(&c) if c == close => {
                        value = match open.pop() {
                            Some(Open::List(items)) => Value::List(items),
                            Some(Open::Map { pairs, repeated, .. }) => match repeated {
                                Some(key) if self.read.single_keys => return Err(Error::Duplicate(key)),
                                _ => Value::Map(Map::from(pairs)),
                            },
                            None => Value::Null,
                        };
                        end = j + 1;
                    }
                    Some(b',') => {
                        let next = skip(b, j + 1);
                        i = match open.last_mut() {
                            Some(Open::Map { key: pending, .. }) => {
                                let (k, after) = self.key(next)?;
                                *pending = k;
                                after
                            }
                            _ => next,
                        };
                        break;
                    }
                    _ => return Err(self.error("Expecting ',' delimiter", j)),
                }
            }
        }
    }

    /// null, true, false, NaN, Infinity, -Infinity or a number at `b[i]`.
    fn scalar(&self, i: usize) -> Result<(Value, usize), Error> {
        let rest = &self.b[i..];
        for (word, value) in [
            (&b"null"[..], None),
            (b"true", None),
            (b"false", None),
            (b"NaN", Some(f64::NAN)),
            (b"Infinity", Some(f64::INFINITY)),
            (b"-Infinity", Some(f64::NEG_INFINITY)),
        ] {
            if rest.starts_with(word) {
                let made = match (word, value) {
                    (_, Some(_)) if self.read.whole_numbers => return Err(Error::NotWhole),
                    (_, Some(x)) => Value::Float(x),
                    (b"null", _) => Value::Null,
                    (b"true", _) => Value::Bool(true),
                    _ => Value::Bool(false),
                };
                return Ok((made, i + word.len()));
            }
        }
        self.number(i)
    }

    /// A number at `b[start]`, as `_match_number_unicode` reads it.
    fn number(&self, start: usize) -> Result<(Value, usize), Error> {
        let b = self.b;
        let len = b.len();
        let digit = |i: usize| b.get(i).is_some_and(u8::is_ascii_digit);
        let expecting = || self.error("Expecting value", start);
        let mut i = start;
        if b[i] == b'-' {
            i += 1;
            if i >= len {
                return Err(expecting());
            }
        }
        match b[i] {
            b'1'..=b'9' => {
                i += 1;
                while digit(i) {
                    i += 1;
                }
            }
            b'0' => i += 1,
            _ => return Err(expecting()),
        }
        let mut float = false;
        if i + 1 < len && b[i] == b'.' && digit(i + 1) {
            float = true;
            i += 2;
            while digit(i) {
                i += 1;
            }
        }
        if i + 1 < len && matches!(b[i], b'e' | b'E') {
            let e_start = i;
            i += 1;
            if i + 1 < len && matches!(b[i], b'-' | b'+') {
                i += 1;
            }
            while digit(i) {
                i += 1;
            }
            if digit(i - 1) {
                float = true;
            } else {
                i = e_start;
            }
        }
        // the bytes of a number are ASCII
        let number = std::str::from_utf8(&b[start..i]).unwrap_or("0");
        if float {
            if self.read.whole_numbers {
                return Err(Error::NotWhole);
            }
            return Ok((Value::Float(number.parse::<f64>().unwrap_or(f64::NAN)), i));
        }
        let digits = number.trim_start_matches('-');
        if digits.len() > MOST_INT_DIGITS {
            return Err(Error::IntTooLong { digits: digits.len() });
        }
        let value = if digits == "0" {
            "0".to_string()
        } else {
            number.to_string()
        };
        Ok((Value::Int(value), i))
    }

    /// The string whose text starts at `b[start]` (after its `"`), and the index after its closing `"`: Python's
    /// `scanstring` with its errors.
    fn string(&self, start: usize) -> Result<(Text, usize), Error> {
        let b = self.b;
        let len = b.len();
        let begin = start - 1;
        let unterminated = || self.error("Unterminated string starting at", begin);
        let mut out = Text::new();
        let mut end = start;
        loop {
            let mut next = end;
            while next < len && b[next] != b'"' && b[next] != b'\\' {
                if b[next] <= 0x1F {
                    return Err(self.error("Invalid control character at", next));
                }
                next += 1;
            }
            if next >= len {
                return Err(unterminated());
            }
            out.0.extend_from_slice(&b[end..next]);
            let c = b[next];
            next += 1;
            if c == b'"' {
                return Ok((out, next));
            }
            if next == len {
                return Err(unterminated());
            }
            let escape = b[next];
            if escape != b'u' {
                end = next + 1;
                out.0.push(match escape {
                    b'"' | b'\\' | b'/' => escape,
                    b'b' => 8,
                    b'f' => 12,
                    b'n' => b'\n',
                    b'r' => b'\r',
                    b't' => b'\t',
                    _ => return Err(self.error("Invalid \\escape", end - 2)),
                });
                continue;
            }
            next += 1;
            end = next + 4;
            let bad_u = |at: usize| self.error("Invalid \\uXXXX escape", at);
            if end >= len {
                return Err(bad_u(next - 1));
            }
            let mut cp = hex4(b, next).ok_or_else(|| bad_u(end - 5))?;
            if (0xD800..0xDC00).contains(&cp) && end + 6 < len && b[end] == b'\\' && b[end + 1] == b'u' {
                let low = hex4(b, end + 2).ok_or_else(|| bad_u(end + 1))?;
                if (0xDC00..0xE000).contains(&low) {
                    cp = 0x10000 + ((cp - 0xD800) << 10) + (low - 0xDC00);
                    end += 6;
                }
            }
            out.push(cp);
        }
    }
}

fn hex4(b: &[u8], i: usize) -> Option<u32> {
    let mut value = 0;
    for digit in b.get(i..i + 4)? {
        value = value * 16 + (*digit as char).to_digit(16)?;
    }
    Some(value)
}

// --- writing ---------------------------------------------------------------------------------------------------

/// The options of `json.dumps`; [`Style::default`] is `json.dumps(value)`: one line, `", "` and `": "`, every
/// character outside printable ASCII as a \u escape, keys in their order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Style {
    /// `indent=n`: one item a line, `n` spaces a level.
    pub indent: Option<usize>,
    /// `separators=(item, key)`; None is Python's default: `(", ", ": ")`, or `(",", ": ")` with an indent.
    pub separators: Option<(&'static str, &'static str)>,
    pub ensure_ascii: bool,
    pub sort_keys: bool,
}

impl Default for Style {
    fn default() -> Style {
        Style {
            indent: None,
            separators: None,
            ensure_ascii: true,
            sort_keys: false,
        }
    }
}

impl Style {
    /// `indent=n`.
    pub fn indent(self, n: usize) -> Style {
        Style {
            indent: Some(n),
            ..self
        }
    }

    /// `separators=(item, key)`.
    pub fn separators(self, item: &'static str, key: &'static str) -> Style {
        Style {
            separators: Some((item, key)),
            ..self
        }
    }

    /// `ensure_ascii=...`.
    pub fn ensure_ascii(self, ensure_ascii: bool) -> Style {
        Style { ensure_ascii, ..self }
    }

    /// `sort_keys=...`.
    pub fn sort_keys(self, sort_keys: bool) -> Style {
        Style { sort_keys, ..self }
    }

    fn item_separator(&self) -> &'static str {
        match self.separators {
            Some((item, _)) => item,
            None if self.indent.is_some() => ",",
            None => ", ",
        }
    }

    fn key_separator(&self) -> &'static str {
        self.separators.map_or(": ", |(_, key)| key)
    }
}

/// `repr(value)` of a float: the shortest digits that read back the same (an exact tie to the even digit), in
/// Python's layout (an exponent below 1e-4 and from 1e16 on).
fn float_repr(value: f64) -> String {
    crate::python::float_repr(value)
}

fn quote(out: &mut Vec<u8>, text: &Text, ensure_ascii: bool) {
    out.push(b'"');
    for (cp, bytes) in text.code_points_with_bytes() {
        match cp {
            0x22 => out.extend_from_slice(b"\\\""),
            0x5C => out.extend_from_slice(b"\\\\"),
            0x0A => out.extend_from_slice(b"\\n"),
            0x0D => out.extend_from_slice(b"\\r"),
            0x09 => out.extend_from_slice(b"\\t"),
            0x08 => out.extend_from_slice(b"\\b"),
            0x0C => out.extend_from_slice(b"\\f"),
            0..=0x1F => out.extend_from_slice(format!("\\u{cp:04x}").as_bytes()),
            0x20..=0x7E => out.push(cp as u8),
            _ if !ensure_ascii => out.extend_from_slice(bytes),
            0x10000.. => {
                let v = cp - 0x10000;
                let (high, low) = (0xD800 | (v >> 10), 0xDC00 | (v & 0x3FF));
                out.extend_from_slice(format!("\\u{high:04x}\\u{low:04x}").as_bytes());
            }
            _ => out.extend_from_slice(format!("\\u{cp:04x}").as_bytes()),
        }
    }
    out.push(b'"');
}

/// `json.dumps(text)` of one string, in `style`.
pub fn quote_text(text: &Text, style: Style) -> String {
    let mut out = Vec::new();
    quote(&mut out, text, style.ensure_ascii);
    String::from_utf8_lossy(&out).into_owned()
}

/// `json.dumps(value, ...)` in `style`, as bytes: UTF-8, a surrogate written as UTF-8 would write its code point
/// (Python's `encode("utf-8", "surrogatepass")`).
pub fn dumps_bytes(value: &Value, style: Style) -> Vec<u8> {
    write(value, style, false).unwrap_or_default()
}

/// `json.dumps(value, ...)` in `style`, as text (a lone surrogate, which only `ensure_ascii=False` writes as it
/// is, comes out as U+FFFD).
pub fn dumps(value: &Value, style: Style) -> String {
    let bytes = dumps_bytes(value, style);
    String::from_utf8(bytes).unwrap_or_else(|e| String::from_utf8_lossy(e.as_bytes()).into_owned())
}

/// `json.dumps(value, ..., allow_nan=False)`. Err: the first NaN or infinity met, where Python raised ValueError
/// ([`not_compliant`] gives its words).
pub fn dumps_finite(value: &Value, style: Style) -> Result<String, f64> {
    write(value, style, true).map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
}

/// The words of the ValueError `json.dumps(..., allow_nan=False)` raised for `x`: "Out of range float values are
/// not JSON compliant: nan" (the float's repr: nan, inf or -inf).
pub fn not_compliant(x: f64) -> String {
    let shown = if x.is_nan() {
        "nan"
    } else if x > 0.0 {
        "inf"
    } else {
        "-inf"
    };
    format!("Out of range float values are not JSON compliant: {shown}")
}

fn write(value: &Value, style: Style, finite: bool) -> Result<Vec<u8>, f64> {
    enum Frame<'a> {
        List(std::slice::Iter<'a, Value>, bool),
        Map(std::vec::IntoIter<&'a (Text, Value)>, bool),
    }
    let (item_separator, key_separator) = (style.item_separator(), style.key_separator());
    let newline = |out: &mut Vec<u8>, level: usize| {
        if let Some(indent) = style.indent {
            out.push(b'\n');
            out.extend(std::iter::repeat_n(b' ', indent * level));
        }
    };
    let mut out = Vec::new();
    let mut stack: Vec<Frame> = Vec::new();
    let mut next = Some(value);
    loop {
        if let Some(value) = next.take() {
            match value {
                Value::List(items) if items.is_empty() => out.extend_from_slice(b"[]"),
                Value::Map(pairs) if pairs.is_empty() => out.extend_from_slice(b"{}"),
                Value::List(items) => {
                    out.push(b'[');
                    stack.push(Frame::List(items.iter(), true));
                }
                Value::Map(pairs) => {
                    out.push(b'{');
                    let mut order: Vec<&(Text, Value)> = pairs.iter().collect();
                    if style.sort_keys {
                        order.sort_by(|a, b| a.0.cmp(&b.0));
                    }
                    stack.push(Frame::Map(order.into_iter(), true));
                }
                Value::Null => out.extend_from_slice(b"null"),
                Value::Bool(b) => out.extend_from_slice(if *b { b"true" } else { b"false" }),
                Value::Int(digits) => out.extend_from_slice(digits.as_bytes()),
                Value::Float(f) if !f.is_finite() && finite => return Err(*f),
                Value::Float(f) if f.is_nan() => out.extend_from_slice(b"NaN"),
                Value::Float(f) if f.is_infinite() => {
                    out.extend_from_slice(if *f > 0.0 { b"Infinity" } else { b"-Infinity" })
                }
                Value::Float(f) => out.extend_from_slice(float_repr(*f).as_bytes()),
                Value::Str(text) => quote(&mut out, text, style.ensure_ascii),
            }
        }
        let level = stack.len();
        let Some(frame) = stack.last_mut() else { break };
        match frame {
            Frame::List(items, first) => match items.next() {
                Some(item) => {
                    if !*first {
                        out.extend_from_slice(item_separator.as_bytes());
                    }
                    *first = false;
                    newline(&mut out, level);
                    next = Some(item);
                }
                None => {
                    stack.pop();
                    newline(&mut out, level - 1);
                    out.push(b']');
                }
            },
            Frame::Map(pairs, first) => match pairs.next() {
                Some((key, item)) => {
                    if !*first {
                        out.extend_from_slice(item_separator.as_bytes());
                    }
                    *first = false;
                    newline(&mut out, level);
                    quote(&mut out, key, style.ensure_ascii);
                    out.extend_from_slice(key_separator.as_bytes());
                    next = Some(item);
                }
                None => {
                    stack.pop();
                    newline(&mut out, level - 1);
                    out.push(b'}');
                }
            },
        }
    }
    Ok(out)
}

/// Python's `repr(value)` of what `json.loads` gives: `{'name': 'x', 'n': [1, True, None, 1.5]}`.
pub fn repr(value: &Value) -> String {
    enum Frame<'a> {
        List(std::slice::Iter<'a, Value>, bool),
        Map(std::slice::Iter<'a, (Text, Value)>, bool),
    }
    let mut out = String::new();
    let mut stack: Vec<Frame> = Vec::new();
    let mut next = Some(value);
    loop {
        if let Some(value) = next.take() {
            match value {
                Value::Null => out.push_str("None"),
                Value::Bool(b) => out.push_str(if *b { "True" } else { "False" }),
                Value::Int(digits) => out.push_str(digits),
                Value::Float(x) => out.push_str(&float_repr(*x)),
                Value::Str(text) => out.push_str(&text.repr()),
                Value::List(items) => {
                    out.push('[');
                    stack.push(Frame::List(items.iter(), true));
                }
                Value::Map(pairs) => {
                    out.push('{');
                    stack.push(Frame::Map(pairs.iter(), true));
                }
            }
        }
        let Some(frame) = stack.last_mut() else { break };
        match frame {
            Frame::List(items, first) => match items.next() {
                Some(item) => {
                    if !std::mem::replace(first, false) {
                        out.push_str(", ");
                    }
                    next = Some(item);
                }
                None => {
                    stack.pop();
                    out.push(']');
                }
            },
            Frame::Map(pairs, first) => match pairs.next() {
                Some((key, item)) => {
                    if !std::mem::replace(first, false) {
                        out.push_str(", ");
                    }
                    out.push_str(&key.repr());
                    out.push_str(": ");
                    next = Some(item);
                }
                None => {
                    stack.pop();
                    out.push('}');
                }
            },
        }
    }
    out
}

#[cfg(test)]
mod tests;
