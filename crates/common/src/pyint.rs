// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! Python's int, of any size, and what Python 3.12 does with it: `int()` of a str read exactly as Python reads it
//! (white space and decimal digits of any script, single `_` between digits, at most 4300 digits, the ValueError's
//! words), `str()` of it (with its own 4300-digit limit), its order, `+` and `-`, and across ints and floats:
//! `==` and `<` exactly (never through a float), `float(int)` correctly rounded (or its OverflowError), `int()` of
//! a float, and `/` of two ints correctly rounded as CPython's `long_true_divide` gives it, past 2^53 too.

use std::cmp::Ordering;
use std::fmt;

use crate::pyjson::Text;
use crate::python::{self, MOST_INT_DIGITS};

/// A Python int.
#[derive(Clone, Default, PartialEq, Eq, Hash)]
pub struct Int {
    negative: bool,
    /// The magnitude in 32-bit limbs, the lowest first, no zero limb at the top (zero has none, and is never
    /// negative).
    mag: Vec<u32>,
}

/// Why `/` of two ints gives no float.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DivError {
    /// ZeroDivisionError: division by zero.
    Zero,
    /// OverflowError: integer division result too large for a float.
    Overflow,
}

impl DivError {
    /// The last line of Python's traceback.
    pub fn text(self) -> &'static str {
        match self {
            DivError::Zero => "ZeroDivisionError: division by zero",
            DivError::Overflow => "OverflowError: integer division result too large for a float",
        }
    }
}

// --- magnitudes ------------------------------------------------------------------------------------------------

fn trim(mut v: Vec<u32>) -> Vec<u32> {
    while v.last() == Some(&0) {
        v.pop();
    }
    v
}

fn cmp_mag(a: &[u32], b: &[u32]) -> Ordering {
    a.len().cmp(&b.len()).then_with(|| a.iter().rev().cmp(b.iter().rev()))
}

fn add_mag(a: &[u32], b: &[u32]) -> Vec<u32> {
    let (long, short) = if a.len() >= b.len() { (a, b) } else { (b, a) };
    let mut out = Vec::with_capacity(long.len() + 1);
    let mut carry = 0u64;
    for (i, &x) in long.iter().enumerate() {
        let sum = u64::from(x) + u64::from(short.get(i).copied().unwrap_or(0)) + carry;
        out.push(sum as u32);
        carry = sum >> 32;
    }
    if carry > 0 {
        out.push(carry as u32);
    }
    out
}

/// `a - b` for `a >= b`.
fn sub_mag(a: &[u32], b: &[u32]) -> Vec<u32> {
    let mut out = a.to_vec();
    sub_in_place(&mut out, b);
    trim(out)
}

/// `a -= b` for `a >= b` (no trimming).
fn sub_in_place(a: &mut [u32], b: &[u32]) {
    let mut borrow = 0i64;
    for (i, limb) in a.iter_mut().enumerate() {
        let diff = i64::from(*limb) - i64::from(b.get(i).copied().unwrap_or(0)) - borrow;
        if diff < 0 {
            *limb = (diff + (1i64 << 32)) as u32;
            borrow = 1;
        } else {
            *limb = diff as u32;
            borrow = 0;
        }
        if borrow == 0 && i + 1 >= b.len() {
            break;
        }
    }
}

/// `v * mul + add`.
fn mul_add_small(v: &mut Vec<u32>, mul: u32, add: u32) {
    let mut carry = u64::from(add);
    for limb in v.iter_mut() {
        let x = u64::from(*limb) * u64::from(mul) + carry;
        *limb = x as u32;
        carry = x >> 32;
    }
    if carry > 0 {
        v.push(carry as u32);
    }
}

/// `v // d` in place, giving `v % d`.
fn div_small(v: &mut Vec<u32>, d: u32) -> u32 {
    let mut rem = 0u64;
    for limb in v.iter_mut().rev() {
        let x = (rem << 32) | u64::from(*limb);
        *limb = (x / u64::from(d)) as u32;
        rem = x % u64::from(d);
    }
    while v.last() == Some(&0) {
        v.pop();
    }
    rem as u32
}

/// The number of bits of a magnitude (0 for zero).
fn bit_length(v: &[u32]) -> u64 {
    match v.last() {
        None => 0,
        Some(top) => (v.len() as u64 - 1) * 32 + u64::from(32 - top.leading_zeros()),
    }
}

fn bit(v: &[u32], i: u64) -> bool {
    v.get((i / 32) as usize).is_some_and(|limb| limb >> (i % 32) & 1 == 1)
}

/// Whether any bit below `i` is set.
fn any_below(v: &[u32], i: u64) -> bool {
    let whole = (i / 32) as usize;
    if v.iter().take(whole).any(|&limb| limb != 0) {
        return true;
    }
    let part = i % 32;
    part > 0 && v.get(whole).is_some_and(|&limb| limb & ((1u32 << part) - 1) != 0)
}

fn shl(v: &[u32], bits: u64) -> Vec<u32> {
    if v.is_empty() {
        return Vec::new();
    }
    let (whole, part) = ((bits / 32) as usize, (bits % 32) as u32);
    let mut out = vec![0u32; whole];
    if part == 0 {
        out.extend_from_slice(v);
    } else {
        let mut carry = 0u32;
        for &limb in v {
            out.push((limb << part) | carry);
            carry = limb >> (32 - part);
        }
        if carry > 0 {
            out.push(carry);
        }
    }
    out
}

/// The bits of `v` from `from` on, as a u64 (at most 64 of them are asked for).
fn bits_from(v: &[u32], from: u64) -> u64 {
    let mut out = 0u64;
    for k in 0..64u64 {
        if bit(v, from + k) {
            out |= 1 << k;
        }
    }
    out
}

/// `(a // b, a % b)` of magnitudes, `b` not zero.
fn divmod_mag(a: &[u32], b: &[u32]) -> (Vec<u32>, Vec<u32>) {
    if cmp_mag(a, b) == Ordering::Less {
        return (Vec::new(), a.to_vec());
    }
    if b.len() == 1 {
        let mut q = a.to_vec();
        let r = div_small(&mut q, b[0]);
        return (q, trim(vec![r]));
    }
    // shift and subtract, a bit at a time
    let bits = bit_length(a);
    let mut q = vec![0u32; a.len()];
    let mut r: Vec<u32> = vec![0u32; b.len() + 1];
    for i in (0..bits).rev() {
        // r = r * 2 + bit i of a
        let mut carry = u32::from(bit(a, i));
        for limb in r.iter_mut() {
            let next = *limb >> 31;
            *limb = (*limb << 1) | carry;
            carry = next;
        }
        if cmp_mag(trim_view(&r), b) != Ordering::Less {
            sub_in_place(&mut r, b);
            q[(i / 32) as usize] |= 1 << (i % 32);
        }
    }
    (trim(q), trim(r))
}

fn trim_view(v: &[u32]) -> &[u32] {
    let mut end = v.len();
    while end > 0 && v[end - 1] == 0 {
        end -= 1;
    }
    &v[..end]
}

/// `2.0 ** exp` for an exponent a float holds exactly as a power of two (-1074 to 1023).
fn pow2(exp: i64) -> f64 {
    if exp >= -1022 {
        f64::from_bits(((exp + 1023) as u64) << 52)
    } else {
        f64::from_bits(1u64 << (exp + 1074))
    }
}

/// `m * 2**e`, plus a little more when `sticky` (something below the last bit of `m` was cut off), rounded to the
/// nearest float, ties to even; None when it rounds to 2**1024 or more. `m` is not zero; when `sticky`, it has at
/// least 55 bits.
fn round_to_f64(m: &[u32], e: i64, sticky: bool) -> Option<f64> {
    let length = bit_length(m) as i64;
    let top = length - 1 + e;
    if top > 1023 {
        return None;
    }
    // the last bit a float keeps here: 53 bits of a normal number, down to 2**-1074 below them
    let lsb = (top - 52).max(-1074);
    let drop = lsb - e;
    let (mut kept, mut at) = if drop <= 0 {
        (bits_from(m, 0), e)
    } else {
        let drop = drop as u64;
        let mut kept = bits_from(m, drop);
        let half = bit(m, drop - 1);
        let rest = sticky || any_below(m, drop - 1);
        if half && (rest || kept & 1 == 1) {
            kept += 1;
        }
        (kept, lsb)
    };
    if kept == 0 {
        return Some(0.0);
    }
    if kept >> 53 != 0 {
        kept >>= 1;
        at += 1;
    }
    if 63 - i64::from(kept.leading_zeros()) + at > 1023 {
        return None;
    }
    // kept (53 bits at most) is exact as a float, and so is 2**at (-1074 to 1023); their product is the rounded
    // value itself, which a float holds, so the multiplication is exact
    Some(kept as f64 * pow2(at))
}

// --- the int ---------------------------------------------------------------------------------------------------

impl Int {
    pub fn zero() -> Int {
        Int::default()
    }

    fn of(negative: bool, mag: Vec<u32>) -> Int {
        let mag = trim(mag);
        Int {
            negative: negative && !mag.is_empty(),
            mag,
        }
    }

    fn of_u128(negative: bool, value: u128) -> Int {
        let mag = (0..4).map(|k| (value >> (32 * k)) as u32).collect();
        Int::of(negative, mag)
    }

    pub fn is_zero(&self) -> bool {
        self.mag.is_empty()
    }

    pub fn is_negative(&self) -> bool {
        self.negative
    }

    /// The number written with ASCII digits, a `-` before them for a negative one (as `str()` and JSON write an
    /// int; leading zeros allowed). None for anything else.
    pub fn from_decimal(text: &str) -> Option<Int> {
        let (negative, digits) = match text.strip_prefix('-') {
            Some(rest) => (true, rest),
            None => (false, text),
        };
        if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        Some(Int::of(negative, mag_of_digits(digits.as_bytes())))
    }

    /// The value when it fits in an i64.
    pub fn to_i64(&self) -> Option<i64> {
        let value = self.to_i128()?;
        i64::try_from(value).ok()
    }

    /// The value when it fits in an i128.
    pub fn to_i128(&self) -> Option<i128> {
        if self.mag.len() > 4 {
            return None;
        }
        let mut value: u128 = 0;
        for (k, &limb) in self.mag.iter().enumerate() {
            value |= u128::from(limb) << (32 * k);
        }
        if self.negative {
            if value <= 1u128 << 127 {
                return Some((value as i128).wrapping_neg());
            }
            None
        } else {
            i128::try_from(value).ok()
        }
    }

    /// The value held to the range of an i128.
    pub fn saturating_i128(&self) -> i128 {
        self.to_i128()
            .unwrap_or(if self.negative { i128::MIN } else { i128::MAX })
    }

    /// The number of decimal digits of its magnitude (`len(str(abs(n)))`).
    pub fn digit_count(&self) -> usize {
        self.magnitude_text().len()
    }

    fn magnitude_text(&self) -> String {
        if self.mag.is_empty() {
            return "0".into();
        }
        let mut v = self.mag.clone();
        let mut chunks = Vec::new();
        while !v.is_empty() {
            chunks.push(div_small(&mut v, 1_000_000_000));
        }
        let mut out = chunks.pop().map(|c| c.to_string()).unwrap_or_default();
        for chunk in chunks.iter().rev() {
            out.push_str(&format!("{chunk:09}"));
        }
        out
    }

    /// Python's `str(n)`: the ValueError's words for more than 4300 digits.
    pub fn to_str(&self) -> Result<String, String> {
        let text = self.to_string();
        if self.digit_count() > MOST_INT_DIGITS {
            return Err(format!(
                "Exceeds the limit ({MOST_INT_DIGITS} digits) for integer string conversion; use \
                 sys.set_int_max_str_digits() to increase the limit"
            ));
        }
        Ok(text)
    }

    /// `-n`.
    pub fn neg(&self) -> Int {
        Int::of(!self.negative, self.mag.clone())
    }

    /// `abs(n)`.
    pub fn abs(&self) -> Int {
        Int::of(false, self.mag.clone())
    }

    /// `a + b`.
    pub fn add(&self, other: &Int) -> Int {
        if self.negative == other.negative {
            return Int::of(self.negative, add_mag(&self.mag, &other.mag));
        }
        match cmp_mag(&self.mag, &other.mag) {
            Ordering::Equal => Int::zero(),
            Ordering::Greater => Int::of(self.negative, sub_mag(&self.mag, &other.mag)),
            Ordering::Less => Int::of(other.negative, sub_mag(&other.mag, &self.mag)),
        }
    }

    /// `a - b`.
    pub fn sub(&self, other: &Int) -> Int {
        self.add(&other.neg())
    }

    /// Python's `float(n)`: the nearest float, ties to even; None where Python raises OverflowError ("int too large
    /// to convert to float").
    pub fn to_f64(&self) -> Option<f64> {
        if self.mag.is_empty() {
            return Some(0.0);
        }
        let x = round_to_f64(&self.mag, 0, false)?;
        Some(if self.negative { -x } else { x })
    }

    /// Python's `int(x)` of a float: its whole part, exactly. None for NaN (ValueError: cannot convert float NaN
    /// to integer) and the infinities (OverflowError: cannot convert float infinity to integer).
    pub fn from_f64(x: f64) -> Option<Int> {
        if !x.is_finite() {
            return None;
        }
        let whole = x.trunc();
        if whole.abs() < 1e38 {
            let value = whole as i128;
            return Some(Int::of_u128(value < 0, value.unsigned_abs()));
        }
        let bits = whole.abs().to_bits();
        let exponent = ((bits >> 52) & 0x7ff) - 1075;
        let mantissa = (bits & ((1 << 52) - 1)) | (1 << 52);
        let mag = shl(&[mantissa as u32, (mantissa >> 32) as u32], exponent);
        Some(Int::of(whole < 0.0, mag))
    }

    /// Python's comparison of an int with a float: exact, never through a float. None when the float is NaN (every
    /// comparison false, `!=` true).
    pub fn cmp_f64(&self, x: f64) -> Option<Ordering> {
        if x.is_nan() {
            return None;
        }
        if x == f64::INFINITY {
            return Some(Ordering::Less);
        }
        if x == f64::NEG_INFINITY {
            return Some(Ordering::Greater);
        }
        let whole = Int::from_f64(x)?;
        Some(match self.cmp(&whole) {
            Ordering::Equal => {
                let fraction = x - x.trunc();
                if fraction > 0.0 {
                    Ordering::Less
                } else if fraction < 0.0 {
                    Ordering::Greater
                } else {
                    Ordering::Equal
                }
            }
            other => other,
        })
    }

    /// Python's `a / b` of two ints: the quotient correctly rounded to a float, as `long_true_divide` gives it
    /// (`-0.0` for a zero that should be negative), or ZeroDivisionError or OverflowError.
    pub fn true_div(&self, other: &Int) -> Result<f64, DivError> {
        if other.is_zero() {
            return Err(DivError::Zero);
        }
        let negate = self.negative != other.negative;
        let signed = |x: f64| if negate { -x } else { x };
        if self.is_zero() {
            return Ok(signed(0.0));
        }
        let (la, lb) = (bit_length(&self.mag) as i64, bit_length(&other.mag) as i64);
        // the quotient lies between 2**(la-lb-1) and 2**(la-lb+1)
        if la - lb > 1024 {
            return Err(DivError::Overflow);
        }
        if la - lb < -1075 {
            return Ok(signed(0.0));
        }
        // enough bits in the quotient that what is cut off only decides the rounding
        let shift = (55 + lb - la).max(0);
        let numerator = shl(&self.mag, shift as u64);
        let (q, r) = divmod_mag(&numerator, &other.mag);
        let x = round_to_f64(&q, -shift, !r.is_empty()).ok_or(DivError::Overflow)?;
        Ok(signed(x))
    }
}

/// The magnitude written by ASCII digits.
fn mag_of_digits(digits: &[u8]) -> Vec<u32> {
    let mut mag = Vec::new();
    let first = digits.len() % 9;
    let mut chunks: Vec<&[u8]> = Vec::new();
    if first > 0 {
        chunks.push(&digits[..first]);
    }
    chunks.extend(digits[first..].chunks(9));
    for chunk in chunks {
        let value = chunk.iter().fold(0u32, |acc, d| acc * 10 + u32::from(d - b'0'));
        mul_add_small(&mut mag, 10u32.pow(chunk.len() as u32), value);
    }
    trim(mag)
}

impl From<i64> for Int {
    fn from(value: i64) -> Int {
        Int::of_u128(value < 0, u128::from(value.unsigned_abs()))
    }
}

impl From<i128> for Int {
    fn from(value: i128) -> Int {
        Int::of_u128(value < 0, value.unsigned_abs())
    }
}

impl From<u64> for Int {
    fn from(value: u64) -> Int {
        Int::of_u128(false, u128::from(value))
    }
}

impl From<bool> for Int {
    fn from(value: bool) -> Int {
        Int::from(i64::from(value))
    }
}

impl Ord for Int {
    fn cmp(&self, other: &Int) -> Ordering {
        match (self.negative, other.negative) {
            (false, true) => Ordering::Greater,
            (true, false) => Ordering::Less,
            (false, false) => cmp_mag(&self.mag, &other.mag),
            (true, true) => cmp_mag(&other.mag, &self.mag),
        }
    }
}

impl PartialOrd for Int {
    fn partial_cmp(&self, other: &Int) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl fmt::Display for Int {
    /// Every digit, whatever its length (Python's `str()` with no limit; [`Int::to_str`] has Python's limit).
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.negative {
            f.write_str("-")?;
        }
        f.write_str(&self.magnitude_text())
    }
}

impl fmt::Debug for Int {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, f)
    }
}

// --- int() of a str ----------------------------------------------------------------------------------------------

/// C's `Py_ISSPACE` of the bytes Python reads the number from.
fn c_space(c: u8) -> bool {
    matches!(c, b' ' | b'\t' | b'\n' | b'\x0b' | b'\x0c' | b'\r')
}

/// Python's `int(text)` of a str: the number, or the words of the ValueError Python raises. As CPython does it,
/// Unicode's white space and decimal digits are made ASCII first and the text is cut after the first other
/// character beyond ASCII; then the ASCII is read up to its first NUL (white space, a sign, digits with single `_`
/// between them, white space), the 4300-digit limit checked, and what is left after a NUL refused.
pub fn int(text: &Text) -> Result<Int, String> {
    let mut ascii = Vec::new();
    for cp in text.code_points() {
        if cp < 127 {
            ascii.push(cp as u8);
            continue;
        }
        let c = char::from_u32(cp);
        if c.is_some_and(python::is_space) {
            ascii.push(b' ');
        } else if let Some(d) = c.and_then(python::digit) {
            ascii.push(b'0' + d as u8);
        } else {
            ascii.push(b'?');
            break;
        }
    }
    let invalid = || {
        let repr: String = text.repr().chars().take(200).collect();
        format!("invalid literal for int() with base 10: {repr}")
    };
    let end = ascii.iter().position(|&c| c == 0).unwrap_or(ascii.len());
    let s = &ascii[..end];
    let mut i = s.iter().position(|&c| !c_space(c)).unwrap_or(s.len());
    let negative = match s.get(i) {
        Some(b'-') => {
            i += 1;
            true
        }
        Some(b'+') => {
            i += 1;
            false
        }
        _ => false,
    };
    if s.get(i) == Some(&b'_') {
        return Err(invalid());
    }
    let start = i;
    let mut digits = Vec::new();
    let mut prev = 0u8;
    while let Some(&c) = s.get(i) {
        if c == b'_' {
            if prev == b'_' {
                return Err(invalid());
            }
        } else if c.is_ascii_digit() {
            digits.push(c);
        } else {
            break;
        }
        prev = c;
        i += 1;
    }
    if prev == b'_' || i == start {
        return Err(invalid());
    }
    while s.get(i).copied().is_some_and(c_space) {
        i += 1;
    }
    if i != s.len() {
        return Err(invalid());
    }
    if digits.len() > MOST_INT_DIGITS {
        return Err(format!(
            "Exceeds the limit ({MOST_INT_DIGITS} digits) for integer string conversion: value has {} digits; use \
             sys.set_int_max_str_digits() to increase the limit",
            digits.len()
        ));
    }
    if end != ascii.len() {
        return Err(invalid());
    }
    Ok(Int::of(negative, mag_of_digits(&digits)))
}

/// [`int`] of a Rust str.
pub fn int_str(text: &str) -> Result<Int, String> {
    int(&Text::from(text))
}

// --- numbers -----------------------------------------------------------------------------------------------------

/// A number as Python holds it: an int of any size, or a float.
#[derive(Clone, Debug, PartialEq)]
pub enum Num {
    Int(Int),
    Float(f64),
}

impl Num {
    /// The number of a JSON value as Python's json module gives it (a bool is the int 0 or 1); None for the rest.
    pub fn of_json(value: &crate::pyjson::Value) -> Option<Num> {
        use crate::pyjson::Value;
        match value {
            Value::Bool(b) => Some(Num::Int(Int::from(*b))),
            Value::Int(digits) => Int::from_decimal(digits).map(Num::Int),
            Value::Float(x) => Some(Num::Float(*x)),
            _ => None,
        }
    }

    /// Python's order of two numbers; None when a NaN is in it.
    pub fn py_cmp(&self, other: &Num) -> Option<Ordering> {
        match (self, other) {
            (Num::Int(a), Num::Int(b)) => Some(a.cmp(b)),
            (Num::Float(a), Num::Float(b)) => a.partial_cmp(b),
            (Num::Int(a), Num::Float(b)) => a.cmp_f64(*b),
            (Num::Float(a), Num::Int(b)) => b.cmp_f64(*a).map(Ordering::reverse),
        }
    }

    /// Python's `a < b`.
    pub fn lt(&self, other: &Num) -> bool {
        self.py_cmp(other) == Some(Ordering::Less)
    }

    /// Python's `a == b`.
    pub fn py_eq(&self, other: &Num) -> bool {
        self.py_cmp(other) == Some(Ordering::Equal)
    }

    /// Python's `a / b`: the error is the last line of the traceback.
    pub fn true_div(&self, other: &Num) -> Result<f64, String> {
        let float = |n: &Num| match n {
            Num::Int(i) => i
                .to_f64()
                .ok_or_else(|| "OverflowError: int too large to convert to float".to_string()),
            Num::Float(x) => Ok(*x),
        };
        match (self, other) {
            (Num::Int(a), Num::Int(b)) => a.true_div(b).map_err(|e| e.text().to_string()),
            _ => {
                let (a, b) = (float(self)?, float(other)?);
                if b == 0.0 {
                    return Err("ZeroDivisionError: float division by zero".into());
                }
                Ok(a / b)
            }
        }
    }
}
