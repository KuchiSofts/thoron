// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! Building values and reaching into them the way serde_json let the checks do it (`json!`, `value["key"]`,
//! `as_i64`, a [`Map`] with `insert` and `get`), with Python's meaning: an object keeps its keys in their order (a
//! key removed takes nothing else out of place, as `del` does), numbers compare by value (True == 1 == 1.0), and
//! strings, integers and floats stay what Python had.

use std::borrow::Cow;
use std::collections::BTreeMap;
use std::ops;

use super::{scalar_eq, Text, Value};

// --- objects ---------------------------------------------------------------------------------------------------

/// A JSON object as a Python dict holds it: each key once, in the order it first came. It reads as the list of
/// its pairs too.
#[derive(Clone, Default)]
pub struct Map(Vec<(Text, Value)>);

/// A key of an object, as `dict.get` and `in` take it.
pub trait MapKey {
    /// Whether `key` is this key.
    fn is_key(&self, key: &Text) -> bool;
    fn to_key(&self) -> Text;
}

impl MapKey for str {
    fn is_key(&self, key: &Text) -> bool {
        key == self
    }

    fn to_key(&self) -> Text {
        Text::from(self)
    }
}

impl MapKey for String {
    fn is_key(&self, key: &Text) -> bool {
        key == self.as_str()
    }

    fn to_key(&self) -> Text {
        Text::from(self)
    }
}

impl MapKey for Text {
    fn is_key(&self, key: &Text) -> bool {
        key == self
    }

    fn to_key(&self) -> Text {
        self.clone()
    }
}

impl<K: MapKey + ?Sized> MapKey for &K {
    fn is_key(&self, key: &Text) -> bool {
        (**self).is_key(key)
    }

    fn to_key(&self) -> Text {
        (**self).to_key()
    }
}

impl Map {
    pub fn new() -> Map {
        Map(Vec::new())
    }

    pub fn with_capacity(capacity: usize) -> Map {
        Map(Vec::with_capacity(capacity))
    }

    /// The pairs, taken out.
    pub fn into_pairs(self) -> Vec<(Text, Value)> {
        self.0
    }

    pub fn as_slice(&self) -> &[(Text, Value)] {
        &self.0
    }

    /// The pairs themselves (a key pushed here must not be there already).
    pub fn pairs_mut(&mut self) -> &mut Vec<(Text, Value)> {
        &mut self.0
    }

    fn position<K: MapKey + ?Sized>(&self, key: &K) -> Option<usize> {
        self.0.iter().position(|(k, _)| key.is_key(k))
    }

    /// `d.get(key)`.
    pub fn get<K: MapKey + ?Sized>(&self, key: &K) -> Option<&Value> {
        self.0.iter().find(|(k, _)| key.is_key(k)).map(|(_, v)| v)
    }

    pub fn get_mut<K: MapKey + ?Sized>(&mut self, key: &K) -> Option<&mut Value> {
        self.0.iter_mut().find(|(k, _)| key.is_key(k)).map(|(_, v)| v)
    }

    /// `key in d`.
    pub fn contains_key<K: MapKey + ?Sized>(&self, key: &K) -> bool {
        self.position(key).is_some()
    }

    /// `d[key] = value`: a key that is there keeps its place and gives back the value it had; a new one comes last.
    pub fn insert(&mut self, key: Text, value: Value) -> Option<Value> {
        match self.0.iter_mut().find(|(k, _)| *k == key) {
            Some((_, v)) => Some(std::mem::replace(v, value)),
            None => {
                self.0.push((key, value));
                None
            }
        }
    }

    /// `d.pop(key, None)`: the keys after it keep their order.
    pub fn remove<K: MapKey + ?Sized>(&mut self, key: &K) -> Option<Value> {
        let at = self.position(key)?;
        Some(self.0.remove(at).1)
    }

    /// `d.setdefault(key, ...)` and the like: the place of `key`, there or to be filled.
    pub fn entry(&mut self, key: impl Into<Text>) -> Entry<'_> {
        let key = key.into();
        match self.0.iter().position(|(k, _)| *k == key) {
            Some(at) => Entry { map: self, at: Ok(at) },
            None => Entry {
                map: self,
                at: Err(key),
            },
        }
    }

    /// `d.keys()`.
    pub fn keys(&self) -> impl Iterator<Item = &Text> {
        self.0.iter().map(|(k, _)| k)
    }

    /// `d.values()`.
    pub fn values(&self) -> impl Iterator<Item = &Value> {
        self.0.iter().map(|(_, v)| v)
    }

    pub fn values_mut(&mut self) -> impl Iterator<Item = &mut Value> {
        self.0.iter_mut().map(|(_, v)| v)
    }

    /// The pairs `keep` keeps, in their order (a dict comprehension over `d.items()`).
    pub fn retain(&mut self, mut keep: impl FnMut(&Text, &mut Value) -> bool) {
        self.0.retain_mut(|(k, v)| keep(k, v));
    }
}

/// The place of a key in a [`Map`] ([`Map::entry`]).
pub struct Entry<'a> {
    map: &'a mut Map,
    /// Where the key is, or the key that is not there yet.
    at: Result<usize, Text>,
}

impl<'a> Entry<'a> {
    /// `d.setdefault(key, value)`.
    pub fn or_insert(self, value: Value) -> &'a mut Value {
        self.or_insert_with(|| value)
    }

    pub fn or_insert_with(self, make: impl FnOnce() -> Value) -> &'a mut Value {
        let at = match self.at {
            Ok(at) => at,
            Err(key) => {
                self.map.0.push((key, make()));
                self.map.0.len() - 1
            }
        };
        &mut self.map.0[at].1
    }

    pub fn or_default(self) -> &'a mut Value {
        self.or_insert_with(Value::default)
    }
}

/// Pairs whose keys are each there once, kept as they are.
impl From<Vec<(Text, Value)>> for Map {
    fn from(pairs: Vec<(Text, Value)>) -> Map {
        Map(pairs)
    }
}

impl ops::Deref for Map {
    type Target = Vec<(Text, Value)>;

    fn deref(&self) -> &Vec<(Text, Value)> {
        &self.0
    }
}

impl ops::DerefMut for Map {
    fn deref_mut(&mut self) -> &mut Vec<(Text, Value)> {
        &mut self.0
    }
}

/// `d[key]` of a key that is there (a missing one panics, as Python's KeyError ends the program).
impl<K: MapKey + ?Sized> ops::Index<&K> for Map {
    type Output = Value;

    fn index(&self, key: &K) -> &Value {
        match self.get(key) {
            Some(value) => value,
            None => panic!("KeyError: {}", key.to_key().repr()),
        }
    }
}

/// The pair at a place in the object's order.
impl ops::Index<usize> for Map {
    type Output = (Text, Value);

    fn index(&self, at: usize) -> &(Text, Value) {
        &self.0[at]
    }
}

impl ops::IndexMut<usize> for Map {
    fn index_mut(&mut self, at: usize) -> &mut (Text, Value) {
        &mut self.0[at]
    }
}

/// `dict(pairs)`: a key given twice keeps its first place and its last value.
impl<K: Into<Text>> FromIterator<(K, Value)> for Map {
    fn from_iter<I: IntoIterator<Item = (K, Value)>>(pairs: I) -> Map {
        let mut map = Map::new();
        map.extend(pairs);
        map
    }
}

/// `d.update(pairs)`.
impl<K: Into<Text>> Extend<(K, Value)> for Map {
    fn extend<I: IntoIterator<Item = (K, Value)>>(&mut self, pairs: I) {
        for (key, value) in pairs {
            self.insert(key.into(), value);
        }
    }
}

impl IntoIterator for Map {
    type Item = (Text, Value);
    type IntoIter = std::vec::IntoIter<(Text, Value)>;

    fn into_iter(self) -> Self::IntoIter {
        self.0.into_iter()
    }
}

impl<'a> IntoIterator for &'a Map {
    type Item = &'a (Text, Value);
    type IntoIter = std::slice::Iter<'a, (Text, Value)>;

    fn into_iter(self) -> Self::IntoIter {
        self.0.iter()
    }
}

impl<'a> IntoIterator for &'a mut Map {
    type Item = &'a mut (Text, Value);
    type IntoIter = std::slice::IterMut<'a, (Text, Value)>;

    fn into_iter(self) -> Self::IntoIter {
        self.0.iter_mut()
    }
}

/// Python's `==` between dicts: the same keys with equal values, whatever their order.
impl PartialEq for Map {
    fn eq(&self, other: &Map) -> bool {
        self.0.len() == other.0.len() && self.0.iter().all(|(k, v)| other.get(k) == Some(v))
    }
}

impl std::fmt::Debug for Map {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&super::dumps(&Value::Map(self.clone()), super::Style::default()))
    }
}

// --- reaching into values --------------------------------------------------------------------------------------

/// What reaches into a value: a key of an object (`str`, `String`, [`Text`]) or a place in a list (`usize`).
pub trait Locate {
    fn locate<'a>(&self, value: &'a Value) -> Option<&'a Value>;
    fn locate_mut<'a>(&self, value: &'a mut Value) -> Option<&'a mut Value>;
    /// The place `value[self] = ...` writes to: a key an object does not have yet is added (null until then), and
    /// a null becomes an object for it. Panics for anything else, as Python raises there.
    fn locate_or_insert<'a>(&self, value: &'a mut Value) -> &'a mut Value;
}

fn key_of<'a, K: MapKey + ?Sized>(key: &K, value: &'a Value) -> Option<&'a Value> {
    value.as_object()?.get(key)
}

fn key_of_mut<'a, K: MapKey + ?Sized>(key: &K, value: &'a mut Value) -> Option<&'a mut Value> {
    value.as_object_mut()?.get_mut(key)
}

fn key_or_insert<'a, K: MapKey + ?Sized>(key: &K, value: &'a mut Value) -> &'a mut Value {
    if value.is_null() {
        *value = Value::Map(Map::new());
    }
    match value {
        Value::Map(map) => map.entry(key.to_key()).or_insert(Value::Null),
        other => panic!(
            "TypeError: '{}' object does not support item assignment",
            other.type_name()
        ),
    }
}

macro_rules! locate_key {
    ($($t:ty),*) => {$(
        impl Locate for $t {
            fn locate<'a>(&self, value: &'a Value) -> Option<&'a Value> {
                key_of(self, value)
            }

            fn locate_mut<'a>(&self, value: &'a mut Value) -> Option<&'a mut Value> {
                key_of_mut(self, value)
            }

            fn locate_or_insert<'a>(&self, value: &'a mut Value) -> &'a mut Value {
                key_or_insert(self, value)
            }
        }
    )*};
}

locate_key!(str, String, Text);

impl Locate for usize {
    fn locate<'a>(&self, value: &'a Value) -> Option<&'a Value> {
        value.as_list()?.get(*self)
    }

    fn locate_mut<'a>(&self, value: &'a mut Value) -> Option<&'a mut Value> {
        value.as_list_mut()?.get_mut(*self)
    }

    fn locate_or_insert<'a>(&self, value: &'a mut Value) -> &'a mut Value {
        let kind = value.type_name();
        match value.as_list_mut() {
            Some(items) => {
                let len = items.len();
                items
                    .get_mut(*self)
                    .unwrap_or_else(|| panic!("IndexError: list assignment index {} out of range {len}", self))
            }
            None => panic!("TypeError: '{kind}' object does not support item assignment"),
        }
    }
}

impl<T: Locate + ?Sized> Locate for &T {
    fn locate<'a>(&self, value: &'a Value) -> Option<&'a Value> {
        (**self).locate(value)
    }

    fn locate_mut<'a>(&self, value: &'a mut Value) -> Option<&'a mut Value> {
        (**self).locate_mut(value)
    }

    fn locate_or_insert<'a>(&self, value: &'a mut Value) -> &'a mut Value {
        (**self).locate_or_insert(value)
    }
}

/// The null every missing key and place reads as, and a default to lend (`d.get(key, None)`): a value that drops
/// its children by itself is never made a static where it is written.
pub static NULL: Value = Value::Null;

/// `value[key]` (or `value[i]`): what is there, null for a key or a place that is not (serde_json's way, which the
/// checks read as `d.get(key)`).
impl<I: Locate> ops::Index<I> for Value {
    type Output = Value;

    fn index(&self, index: I) -> &Value {
        index.locate(self).unwrap_or(&NULL)
    }
}

/// `value[key] = ...` ([`Locate::locate_or_insert`]).
impl<I: Locate> ops::IndexMut<I> for Value {
    fn index_mut(&mut self, index: I) -> &mut Value {
        index.locate_or_insert(self)
    }
}

// --- reading values in serde_json's words ----------------------------------------------------------------------

impl Value {
    /// An integer that fits in 64 bits.
    pub fn as_i64(&self) -> Option<i64> {
        self.as_int()
    }

    /// A non-negative integer that fits in 64 bits.
    pub fn as_u64(&self) -> Option<u64> {
        match self {
            Value::Int(digits) => digits.parse().ok(),
            _ => None,
        }
    }

    /// A number as a float: a float itself, an integer as `float(n)` makes it (None past the floats, where Python
    /// raises OverflowError). A bool is not taken.
    pub fn as_f64(&self) -> Option<f64> {
        match self {
            Value::Float(x) => Some(*x),
            Value::Int(digits) => digits.parse::<f64>().ok().filter(|x| x.is_finite()),
            _ => None,
        }
    }

    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Value::Bool(b) => Some(*b),
            _ => None,
        }
    }

    pub fn as_array(&self) -> Option<&Vec<Value>> {
        match self {
            Value::List(items) => Some(items),
            _ => None,
        }
    }

    pub fn as_array_mut(&mut self) -> Option<&mut Vec<Value>> {
        self.as_list_mut()
    }

    pub fn as_object(&self) -> Option<&Map> {
        match self {
            Value::Map(map) => Some(map),
            _ => None,
        }
    }

    pub fn as_object_mut(&mut self) -> Option<&mut Map> {
        match self {
            Value::Map(map) => Some(map),
            _ => None,
        }
    }

    /// A str (`isinstance(v, str)`), a lone surrogate in it or not.
    pub fn is_string(&self) -> bool {
        matches!(self, Value::Str(_))
    }

    /// An int or a float (never a bool).
    pub fn is_number(&self) -> bool {
        matches!(self, Value::Int(_) | Value::Float(_))
    }

    /// An integer that fits in 64 bits.
    pub fn is_i64(&self) -> bool {
        self.as_i64().is_some()
    }

    pub fn is_u64(&self) -> bool {
        self.as_u64().is_some()
    }

    /// A float (`isinstance(v, float)`).
    pub fn is_f64(&self) -> bool {
        matches!(self, Value::Float(_))
    }

    pub fn is_boolean(&self) -> bool {
        matches!(self, Value::Bool(_))
    }

    pub fn is_object(&self) -> bool {
        self.is_map()
    }

    pub fn is_array(&self) -> bool {
        self.is_list()
    }

    /// The value, taken out (null left in its place).
    pub fn take(&mut self) -> Value {
        std::mem::take(self)
    }

    /// The object, taken out of the value; None for anything else.
    pub fn into_object(mut self) -> Option<Map> {
        self.as_object_mut().map(std::mem::take)
    }

    /// The items of a list, or the value itself when it is something else (a value cannot be taken apart where
    /// it is matched: it drops its children by a list of its own).
    pub fn try_list(mut self) -> Result<Vec<Value>, Value> {
        match self.as_list_mut() {
            Some(items) => Ok(std::mem::take(items)),
            None => Err(self),
        }
    }

    /// The object, or the value itself when it is something else.
    pub fn try_object(mut self) -> Result<Map, Value> {
        match self.as_object_mut() {
            Some(map) => Ok(std::mem::take(map)),
            None => Err(self),
        }
    }
}

impl Text {
    /// `text.startswith(prefix)`.
    pub fn starts_with(&self, prefix: &str) -> bool {
        self.as_bytes().starts_with(prefix.as_bytes())
    }

    /// `text.endswith(suffix)`.
    pub fn ends_with(&self, suffix: &str) -> bool {
        self.as_bytes().ends_with(suffix.as_bytes())
    }

    /// `part in text` (a part of UTF-8 meets the text only where a code point starts, surrogates or not).
    pub fn contains(&self, part: &str) -> bool {
        part.is_empty() || self.as_bytes().windows(part.len()).any(|w| w == part.as_bytes())
    }

    /// `part in text` of two texts (WTF-8 meets WTF-8 only where a code point starts).
    pub fn contains_text(&self, part: &Text) -> bool {
        let part = part.as_bytes();
        part.is_empty() || self.as_bytes().windows(part.len()).any(|w| w == part)
    }

    /// `list(text)`: each code point as a text of its own.
    pub fn chars(&self) -> impl Iterator<Item = Text> + '_ {
        self.code_points().map(|cp| Text::from_code_points([cp]))
    }

    /// `text.split(separator)` of a separator that is not empty.
    pub fn split(&self, separator: &str) -> Vec<Text> {
        let (bytes, sep) = (self.as_bytes(), separator.as_bytes());
        if sep.is_empty() {
            return vec![self.clone()];
        }
        let (mut parts, mut start, mut i) = (Vec::new(), 0, 0);
        while i + sep.len() <= bytes.len() {
            if &bytes[i..i + sep.len()] == sep {
                parts.push(Text::from_wtf8(bytes[start..i].to_vec()));
                i += sep.len();
                start = i;
            } else {
                i += 1;
            }
        }
        parts.push(Text::from_wtf8(bytes[start..].to_vec()));
        parts
    }
}

impl From<Map> for Value {
    fn from(map: Map) -> Value {
        Value::Map(map)
    }
}

macro_rules! from_small_int {
    ($($t:ty),*) => {$(
        impl From<$t> for Value {
            fn from(value: $t) -> Value {
                Value::Int(value.to_string())
            }
        }
    )*};
}

from_small_int!(i8, i16, u8, u16, isize, u128);

impl From<&String> for Value {
    fn from(text: &String) -> Value {
        Value::Str(Text::from(text))
    }
}

impl From<&Text> for Text {
    fn from(text: &Text) -> Text {
        text.clone()
    }
}

/// The text as `print()` shows it where it can: a lone surrogate as U+FFFD ([`Text::to_string_lossy`]).
impl std::fmt::Display for Text {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.as_str() {
            Some(text) => f.write_str(text),
            None => f.write_str(&self.to_string_lossy()),
        }
    }
}

impl PartialEq<String> for Text {
    fn eq(&self, other: &String) -> bool {
        *self == *other.as_str()
    }
}

impl PartialEq<Text> for String {
    fn eq(&self, other: &Text) -> bool {
        *other == *self.as_str()
    }
}

impl PartialEq<Text> for str {
    fn eq(&self, other: &Text) -> bool {
        *other == *self
    }
}

impl PartialEq<Text> for &str {
    fn eq(&self, other: &Text) -> bool {
        *other == **self
    }
}

// --- comparing with plain values, as Python's == does ----------------------------------------------------------

impl PartialEq<str> for Value {
    fn eq(&self, other: &str) -> bool {
        matches!(self, Value::Str(text) if text == other)
    }
}

impl PartialEq<&str> for Value {
    fn eq(&self, other: &&str) -> bool {
        *self == **other
    }
}

impl PartialEq<String> for Value {
    fn eq(&self, other: &String) -> bool {
        *self == *other.as_str()
    }
}

impl PartialEq<Value> for str {
    fn eq(&self, other: &Value) -> bool {
        *other == *self
    }
}

impl PartialEq<Value> for &str {
    fn eq(&self, other: &Value) -> bool {
        *other == **self
    }
}

impl PartialEq<Value> for String {
    fn eq(&self, other: &Value) -> bool {
        *other == *self.as_str()
    }
}

macro_rules! eq_scalar {
    ($($t:ty),*) => {$(
        impl PartialEq<$t> for Value {
            fn eq(&self, other: &$t) -> bool {
                scalar_eq(self, &Value::from(*other))
            }
        }

        impl PartialEq<Value> for $t {
            fn eq(&self, other: &Value) -> bool {
                scalar_eq(other, &Value::from(*self))
            }
        }
    )*};
}

eq_scalar!(bool, i32, i64, u32, u64, usize, f64);

// --- json! ------------------------------------------------------------------------------------------------------

/// What `json!` makes of an expression (serde_json's `to_value`): taken by reference, so nothing is moved.
pub trait ToValue {
    fn to_value(&self) -> Value;
}

impl ToValue for Value {
    fn to_value(&self) -> Value {
        self.clone()
    }
}

impl ToValue for Map {
    fn to_value(&self) -> Value {
        Value::Map(self.clone())
    }
}

impl ToValue for str {
    fn to_value(&self) -> Value {
        Value::Str(Text::from(self))
    }
}

impl ToValue for String {
    fn to_value(&self) -> Value {
        Value::Str(Text::from(self))
    }
}

impl ToValue for Cow<'_, str> {
    fn to_value(&self) -> Value {
        Value::Str(Text::from(self.as_ref()))
    }
}

impl ToValue for Text {
    fn to_value(&self) -> Value {
        Value::Str(self.clone())
    }
}

impl ToValue for char {
    fn to_value(&self) -> Value {
        Value::Str(Text::from(self.to_string()))
    }
}

impl ToValue for bool {
    fn to_value(&self) -> Value {
        Value::Bool(*self)
    }
}

impl ToValue for f64 {
    fn to_value(&self) -> Value {
        Value::Float(*self)
    }
}

macro_rules! to_value_int {
    ($($t:ty),*) => {$(
        impl ToValue for $t {
            fn to_value(&self) -> Value {
                Value::Int(self.to_string())
            }
        }
    )*};
}

to_value_int!(i8, i16, i32, i64, i128, isize, u8, u16, u32, u64, u128, usize);

impl<T: ToValue> ToValue for Option<T> {
    fn to_value(&self) -> Value {
        self.as_ref().map_or(Value::Null, ToValue::to_value)
    }
}

impl<T: ToValue> ToValue for [T] {
    fn to_value(&self) -> Value {
        Value::List(self.iter().map(ToValue::to_value).collect())
    }
}

impl<T: ToValue, const N: usize> ToValue for [T; N] {
    fn to_value(&self) -> Value {
        self.as_slice().to_value()
    }
}

impl<T: ToValue> ToValue for Vec<T> {
    fn to_value(&self) -> Value {
        self.as_slice().to_value()
    }
}

/// A sorted map is an object in its key order.
impl<K: AsRef<str>, V: ToValue> ToValue for BTreeMap<K, V> {
    fn to_value(&self) -> Value {
        Value::Map(Map(self
            .iter()
            .map(|(k, v)| (Text::from(k.as_ref()), v.to_value()))
            .collect()))
    }
}

/// A pair is a list of two (a tuple, as json writes it).
impl<A: ToValue, B: ToValue> ToValue for (A, B) {
    fn to_value(&self) -> Value {
        Value::List(vec![self.0.to_value(), self.1.to_value()])
    }
}

impl<T: ToValue + ?Sized> ToValue for &T {
    fn to_value(&self) -> Value {
        (**self).to_value()
    }
}

impl<T: ToValue + ?Sized> ToValue for &mut T {
    fn to_value(&self) -> Value {
        (**self).to_value()
    }
}

impl<T: ToValue + ?Sized> ToValue for Box<T> {
    fn to_value(&self) -> Value {
        (**self).to_value()
    }
}

/// serde_json's `json!` for [`pyjson::Value`](crate::pyjson::Value) (`pyjson::json!`): `null`, `true`, `[...]`,
/// `{"key": ...}` and any expression, taken by reference ([`ToValue`](crate::pyjson::ToValue)). A key is a literal,
/// an expression in brackets or the tokens before its `:`; an object keeps its keys in their order, a key given
/// twice keeping its first place and its last value, as a dict literal does.
#[macro_export]
macro_rules! py_json {
    // a list's items, one at a time
    (@list [$($done:expr,)*]) => { ::std::vec![$($done,)*] };
    (@list [$($done:expr,)*] null $(, $($rest:tt)*)?) => {
        $crate::py_json!(@list [$($done,)* $crate::pyjson::Value::Null,] $($($rest)*)?)
    };
    (@list [$($done:expr,)*] [$($inner:tt)*] $(, $($rest:tt)*)?) => {
        $crate::py_json!(@list [$($done,)* $crate::py_json!([$($inner)*]),] $($($rest)*)?)
    };
    (@list [$($done:expr,)*] {$($inner:tt)*} $(, $($rest:tt)*)?) => {
        $crate::py_json!(@list [$($done,)* $crate::py_json!({$($inner)*}),] $($($rest)*)?)
    };
    (@list [$($done:expr,)*] $item:expr $(, $($rest:tt)*)?) => {
        $crate::py_json!(@list [$($done,)* $crate::py_json!($item),] $($($rest)*)?)
    };

    // an object's keys, each followed by its value
    (@map [$($done:tt)*] ()) => {
        $crate::pyjson::Map::from($crate::pyjson::pairs(::std::vec![$($done)*]))
    };
    (@map [$($done:tt)*] () $key:literal : $($rest:tt)*) => {
        $crate::py_json!(@value [$($done)*] ($key) $($rest)*)
    };
    (@map [$($done:tt)*] () ($key:expr) : $($rest:tt)*) => {
        $crate::py_json!(@value [$($done)*] ($key) $($rest)*)
    };
    (@map [$($done:tt)*] ($($key:tt)+) : $($rest:tt)*) => {
        $crate::py_json!(@value [$($done)*] ($($key)+) $($rest)*)
    };
    (@map [$($done:tt)*] ($($key:tt)*) $next:tt $($rest:tt)*) => {
        $crate::py_json!(@map [$($done)*] ($($key)* $next) $($rest)*)
    };
    (@value [$($done:tt)*] ($($key:tt)+) null $(, $($rest:tt)*)?) => {
        $crate::py_json!(@map [$($done)* ($crate::pyjson::Text::from($($key)+), $crate::pyjson::Value::Null),] ()
            $($($rest)*)?)
    };
    (@value [$($done:tt)*] ($($key:tt)+) [$($inner:tt)*] $(, $($rest:tt)*)?) => {
        $crate::py_json!(@map [$($done)* ($crate::pyjson::Text::from($($key)+), $crate::py_json!([$($inner)*])),]
            () $($($rest)*)?)
    };
    (@value [$($done:tt)*] ($($key:tt)+) {$($inner:tt)*} $(, $($rest:tt)*)?) => {
        $crate::py_json!(@map [$($done)* ($crate::pyjson::Text::from($($key)+), $crate::py_json!({$($inner)*})),]
            () $($($rest)*)?)
    };
    (@value [$($done:tt)*] ($($key:tt)+) $value:expr $(, $($rest:tt)*)?) => {
        $crate::py_json!(@map [$($done)* ($crate::pyjson::Text::from($($key)+), $crate::py_json!($value)),] ()
            $($($rest)*)?)
    };

    (null) => { $crate::pyjson::Value::Null };
    ([]) => { $crate::pyjson::Value::List(::std::vec::Vec::new()) };
    ([ $($items:tt)+ ]) => { $crate::pyjson::Value::List($crate::py_json!(@list [] $($items)+)) };
    ({}) => { $crate::pyjson::Value::Map($crate::pyjson::Map::new()) };
    ({ $($pairs:tt)+ }) => { $crate::pyjson::Value::Map($crate::py_json!(@map [] () $($pairs)+)) };
    ($other:expr) => { $crate::pyjson::ToValue::to_value(&$other) };
}

#[cfg(test)]
mod tests;
