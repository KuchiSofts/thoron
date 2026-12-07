// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! .NET Framework 4.x's own number code, as Windows PowerShell 5.1 runs it: a number's text read into a `[decimal]`
//! or a `[double]` (`Number.ParseNumber`, `NumberBufferToDecimal`, `NumberToDouble`), and a `[double]` written as
//! "R" and as "G15" (over the C runtime's `_ecvt`). Its double reading is not always the nearest double, and "R"
//! picks 15 or 17 digits by that reading, so neither is Rust's own.
//!
//! The steps follow .NET's number.cpp (MIT License, Copyright (c) .NET Foundation and Contributors); the powers
//! of ten are the tables in .NET Framework 4.x's clr.dll, bit for bit. Measured against Windows PowerShell 5.1:
//! 79,925 texts read as the same double, their "R" and "G15" the same text, and 4,851 read as the same decimal.

/// .NET's NUMBER: the digits (at most 50, no leading zero), where the point goes (`scale` digits before it) and
/// the sign.
struct Number {
    negative: bool,
    scale: i32,
    digits: Vec<u8>,
}

/// The most digits a NUMBER keeps; the rest are dropped.
const MOST_DIGITS: usize = 50;

/// `Number.ParseNumber` of a JSON number's text (`-`, digits, a point, an exponent): None when it is not one. For
/// a decimal every digit after the point is kept (1.50 keeps its 0), for a double the trailing zeros are not.
fn parse_number(text: &str, decimal: bool) -> Option<Number> {
    let bytes = text.as_bytes();
    let mut at = 0;
    let negative = bytes.first() == Some(&b'-');
    if negative {
        at = 1;
    }
    let (mut digits, mut scale, mut end) = (Vec::new(), 0i32, 0);
    let (mut nonzero, mut point, mut seen) = (false, false, false);
    while let Some(&c) = bytes.get(at) {
        match c {
            b'0'..=b'9' => {
                seen = true;
                if c != b'0' || nonzero {
                    if digits.len() < MOST_DIGITS {
                        digits.push(c);
                        if c != b'0' || decimal {
                            end = digits.len();
                        }
                    }
                    if !point {
                        scale += 1;
                    }
                    nonzero = true;
                } else if point {
                    scale -= 1;
                }
            }
            b'.' if !point => point = true,
            _ => break,
        }
        at += 1;
    }
    if !seen {
        return None;
    }
    digits.truncate(end);
    if matches!(bytes.get(at), Some(b'e' | b'E')) {
        let mut next = at + 1;
        let minus = bytes.get(next) == Some(&b'-');
        if matches!(bytes.get(next), Some(b'+' | b'-')) {
            next += 1;
        }
        if bytes.get(next).is_some_and(u8::is_ascii_digit) {
            let mut exponent = 0i32;
            while let Some(&c) = bytes.get(next).filter(|c| c.is_ascii_digit()) {
                exponent = exponent * 10 + i32::from(c - b'0');
                next += 1;
                if exponent > 1000 {
                    exponent = 9999;
                    while bytes.get(next).is_some_and(u8::is_ascii_digit) {
                        next += 1;
                    }
                }
            }
            scale += if minus { -exponent } else { exponent };
            at = next;
        }
    }
    (at == bytes.len()).then_some(Number {
        negative,
        scale,
        digits,
    })
}

/// A `[decimal]`: `mantissa` (96 bits) over ten to the `scale` (0 to 28), and a sign that a zero keeps too.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Decimal {
    pub negative: bool,
    pub mantissa: u128,
    pub scale: u8,
}

impl Decimal {
    /// `ToString()` (the invariant culture): every digit of the scale, `-` only before a number that is not zero.
    pub fn text(&self) -> String {
        let scale = usize::from(self.scale);
        let digits = format!("{:0>width$}", self.mantissa, width = scale + 1);
        let (whole, fraction) = digits.split_at(digits.len() - scale);
        let sign = if self.negative && self.mantissa != 0 { "-" } else { "" };
        if fraction.is_empty() {
            format!("{sign}{whole}")
        } else {
            format!("{sign}{whole}.{fraction}")
        }
    }

    pub fn is_zero(&self) -> bool {
        self.mantissa == 0
    }
}

/// `Decimal.TryParse(text, NumberStyles.Number, CultureInfo.InvariantCulture)` of a JSON number's text without an
/// exponent: None past 79228162514264337593543950335. Past 28 digits after the point it rounds as .NET does (a
/// half up, a half after an even digit followed by at most 20 zeros down).
pub fn parse_decimal(text: &str) -> Option<Decimal> {
    // NumberStyles.Number takes no exponent
    if text.contains(['e', 'E']) {
        return None;
    }
    let number = parse_number(text, true)?;
    let digits = &number.digits;
    let digit = |i: usize| digits.get(i).copied().unwrap_or(0);
    // (2^96 - 1) / 10: one more digit would not fit
    const MOST: u128 = 0x1999_9999_9999_9999_9999_9999;
    let (mut value, mut e, mut i) = (0u128, number.scale, 0usize);
    if !digits.is_empty() {
        if e > 29 {
            return None;
        }
        while (e > 0 || (i < digits.len() && e > -28)) && (value < MOST || (value == MOST && digit(i) <= b'5')) {
            value *= 10;
            if i < digits.len() {
                value += u128::from(digits[i] - b'0');
                i += 1;
            }
            e -= 1;
        }
        let next = digit(i);
        if next >= b'5' {
            i += 1;
            // the digit before; before the first one .NET reads the high half of NUMBER.sign, a 0
            let before = if i >= 2 { digits[i - 2] } else { 0 };
            let mut round = true;
            if next == b'5' && before % 2 == 0 {
                let mut count = 20;
                while i < digits.len() && digits[i] == b'0' && count != 0 {
                    i += 1;
                    count -= 1;
                }
                if i >= digits.len() || count == 0 {
                    round = false;
                }
            }
            if round {
                value += 1;
                if value >> 96 != 0 {
                    value = 0x1999_9999_9999_9999_9999_999A;
                    e += 1;
                }
            }
        }
    }
    if e > 0 {
        return None;
    }
    let (mantissa, scale) = if e <= -29 { (0, 28) } else { (value, (-e) as u8) };
    Some(Decimal {
        negative: number.negative,
        mantissa,
        scale,
    })
}

// clr.dll's tables: 10^1 to 10^15 and 10^-1 to 10^-15, 10^16 to 10^336 and 10^-16 to 10^-336 by 16, each a 64-bit
// mantissa whose top bit is set, and the binary exponents both directions share
const POWER_10: [u64; 15] = [
    0xa000000000000000,
    0xc800000000000000,
    0xfa00000000000000,
    0x9c40000000000000,
    0xc350000000000000,
    0xf424000000000000,
    0x9896800000000000,
    0xbebc200000000000,
    0xee6b280000000000,
    0x9502f90000000000,
    0xba43b74000000000,
    0xe8d4a51000000000,
    0x9184e72a00000000,
    0xb5e620f480000000,
    0xe35fa931a0000000,
];
const POWER_01: [u64; 15] = [
    0xcccccccccccccccd,
    0xa3d70a3d70a3d70b,
    0x83126e978d4fdf3c,
    0xd1b71758e219652e,
    0xa7c5ac471b478425,
    0x8637bd05af6c69b7,
    0xd6bf94d5e57a42be,
    0xabcc77118461ceff,
    0x89705f4136b4a599,
    0xdbe6fecebdedd5c2,
    0xafebff0bcb24ab02,
    0x8cbccc096f5088cf,
    0xe12e13424bb40e18,
    0xb424dc35095cd813,
    0x901d7cf73ab0acdc,
];
const POWER_10_EXP: [i32; 15] = [4, 7, 10, 14, 17, 20, 24, 27, 30, 34, 37, 40, 44, 47, 50];
const POWER_10_16: [u64; 21] = [
    0x8e1bc9bf04000000,
    0x9dc5ada82b70b59e,
    0xaf298d050e4395d6,
    0xc2781f49ffcfa6d4,
    0xd7e77a8f87daf7fa,
    0xefb3ab16c59b14a0,
    0x850fadc09923329c,
    0x93ba47c980e98cde,
    0xa402b9c5a8d3a6e6,
    0xb616a12b7fe617a8,
    0xca28a291859bbf90,
    0xe070f78d39275566,
    0xf92e0c3537826140,
    0x8a5296ffe33cc92c,
    0x9991a6f3d6bf1762,
    0xaa7eebfb9df9de8a,
    0xbd49d14aa79dbc7e,
    0xd226fc195c6a2f88,
    0xe950df20247c83f8,
    0x81842f29f2cce373,
    0x8fcac257558ee4e2,
];
const POWER_01_16: [u64; 21] = [
    0xe69594bec44de160,
    0xcfb11ead453994c3,
    0xbb127c53b17ec165,
    0xa87fea27a539e9b3,
    0x97c560ba6b0919b5,
    0x88b402f7fd7553ab,
    0xf64335bcf065d3a0,
    0xddd0467c64bce4c4,
    0xc7caba6e7c5382ed,
    0xb3f4e093db73a0b7,
    0xa21727db38cb0053,
    0x91ff83775423cc29,
    0x8380dea93da4bc82,
    0xece53cec4a314f00,
    0xd5605fcdcf32e217,
    0xc0314325637a1978,
    0xad1c8eab5ee43ba2,
    0x9becce62836ac5b0,
    0x8c71dcd9ba0b495c,
    0xfd00b89747823938,
    0xe3e27a444d8d991a,
];
const POWER_10_16_EXP: [i32; 21] = [
    54, 107, 160, 213, 266, 319, 373, 426, 479, 532, 585, 638, 691, 745, 798, 851, 904, 957, 1010, 1064, 1117,
];

/// The low 32 bits of each, multiplied.
fn mul32(a: u64, b: u64) -> u64 {
    (a & 0xFFFF_FFFF) * (b & 0xFFFF_FFFF)
}

/// `Mul64Lossy`: the top 64 bits of the product, the lowest partial product left out, put back to a set top bit.
fn mul64_lossy(a: u64, b: u64, exp: &mut i32) -> u64 {
    let mut value = mul32(a >> 32, b >> 32)
        .wrapping_add(mul32(a >> 32, b) >> 32)
        .wrapping_add(mul32(a, b >> 32) >> 32);
    if value >> 63 == 0 {
        value <<= 1;
        *exp -= 1;
    }
    value
}

/// `NumberToDouble`: at most the first 18 digits, scaled by at most two table entries with 64-bit products.
fn number_to_double(number: &Number) -> f64 {
    let total = number.digits.len() as i32;
    let src: &[u8] = &number.digits[number.digits.iter().take_while(|&&d| d == b'0').count()..];
    let mut remaining = src.len() as i32;
    let to_int = |part: &[u8]| part.iter().fold(0u64, |n, d| n * 10 + u64::from(d - b'0'));
    let mut bits: u64 = 0;
    if remaining > 0 {
        let count = remaining.min(9);
        remaining -= count;
        let mut value = to_int(&src[..count as usize]);
        if remaining > 0 {
            let count = remaining.min(9);
            remaining -= count;
            let multiplier = POWER_10[count as usize - 1] >> (64 - POWER_10_EXP[count as usize - 1]);
            value = mul32(value, multiplier) + to_int(&src[9..9 + count as usize]);
        }
        let scale = number.scale - (total - remaining);
        let size = scale.abs();
        if size >= 22 * 16 {
            bits = if scale > 0 { 0x7FF0_0000_0000_0000 } else { 0 };
        } else {
            let mut exp = 64;
            for shift in [32, 16, 8, 4, 2, 1] {
                if value >> (64 - shift) == 0 {
                    value <<= shift;
                    exp -= shift;
                }
            }
            let index = (size & 15) as usize;
            if index > 0 {
                let multexp = POWER_10_EXP[index - 1];
                exp += if scale < 0 { -multexp + 1 } else { multexp };
                let table = if scale < 0 { &POWER_01 } else { &POWER_10 };
                value = mul64_lossy(value, table[index - 1], &mut exp);
            }
            let index = (size >> 4) as usize;
            if index > 0 {
                let multexp = POWER_10_16_EXP[index - 1];
                exp += if scale < 0 { -multexp + 1 } else { multexp };
                let table = if scale < 0 { &POWER_01_16 } else { &POWER_10_16 };
                value = mul64_lossy(value, table[index - 1], &mut exp);
            }
            // round to even at bit 11
            if value & (1 << 10) != 0 {
                let rounded = value.wrapping_add((1 << 10) - 1 + ((value >> 11) & 1));
                value = if rounded < value {
                    exp += 1;
                    (rounded >> 1) | (1 << 63)
                } else {
                    rounded
                };
            }
            exp += 0x3FE;
            bits = if exp <= 0 {
                if exp == -52 && value >= 0x8000_0000_0000_0058 {
                    1
                } else if exp <= -52 {
                    0
                } else {
                    value >> (-exp + 12)
                }
            } else if exp >= 0x7FF {
                0x7FF0_0000_0000_0000
            } else {
                ((exp as u64) << 52) + ((value >> 11) & 0x000F_FFFF_FFFF_FFFF)
            };
        }
    }
    if number.negative {
        bits |= 1 << 63;
    }
    f64::from_bits(bits)
}

/// `Double.TryParse(text, NumberStyles.Float, CultureInfo.InvariantCulture)` of a JSON number's text (or NaN,
/// Infinity, -Infinity): None past the largest double. A zero is +0, whatever its sign.
pub fn parse_double(text: &str) -> Option<f64> {
    match text {
        "NaN" => return Some(f64::NAN),
        "Infinity" => return Some(f64::INFINITY),
        "-Infinity" => return Some(f64::NEG_INFINITY),
        _ => {}
    }
    let x = number_to_double(&parse_number(text, false)?);
    if x.is_infinite() {
        None
    } else if x == 0.0 {
        Some(0.0)
    } else {
        Some(x)
    }
}

/// `_ecvt(x, count)`: the first `count` digits of the exact value of a finite x, rounded with a half going up,
/// every one kept (trailing zeros too), and where the point goes. A zero has no digits.
fn ecvt(x: f64, count: usize) -> (i32, Vec<u8>) {
    if x == 0.0 {
        return (0, Vec::new());
    }
    // 800 digits hold the exact value of any double (at most 767 significant digits)
    let exact = format!("{:.800e}", x.abs());
    let (mantissa, exponent) = exact.split_once('e').unwrap_or((&exact, "0"));
    let mut scale = exponent.parse::<i32>().unwrap_or(0) + 1;
    let all: Vec<u8> = mantissa.bytes().filter(u8::is_ascii_digit).collect();
    let mut digits = all[..count].to_vec();
    if all[count] >= b'5' {
        let mut i = count;
        loop {
            if i == 0 {
                digits.insert(0, b'1');
                digits.truncate(count);
                scale += 1;
                break;
            }
            i -= 1;
            if digits[i] == b'9' {
                digits[i] = b'0';
            } else {
                digits[i] += 1;
                break;
            }
        }
    }
    (scale, digits)
}

/// .NET's "G<precision>" layout of digits whose point goes `scale` digits in: no trailing zeros, scientific
/// (`1.5E-07`, `1E+20`) when the exponent is below -4 or not below the precision; no digits is "0".
fn general(negative: bool, scale: i32, digits: &[u8], precision: i32) -> String {
    let end = digits.iter().rposition(|&d| d != b'0').map_or(0, |i| i + 1);
    let digits = std::str::from_utf8(&digits[..end]).unwrap_or("0");
    if digits.is_empty() {
        return "0".into();
    }
    let sign = if negative { "-" } else { "" };
    let exponent = scale - 1;
    if exponent > -5 && exponent < precision {
        let text = if scale <= 0 {
            format!("0.{}{digits}", "0".repeat((-scale) as usize))
        } else if scale as usize >= digits.len() {
            format!("{digits}{}", "0".repeat(scale as usize - digits.len()))
        } else {
            format!("{}.{}", &digits[..scale as usize], &digits[scale as usize..])
        };
        format!("{sign}{text}")
    } else {
        let (first, rest) = digits.split_at(1);
        let fraction = if rest.is_empty() {
            String::new()
        } else {
            format!(".{rest}")
        };
        let exp_sign = if exponent < 0 { '-' } else { '+' };
        format!("{sign}{first}{fraction}E{exp_sign}{:02}", exponent.abs())
    }
}

/// A finite `[double]` as `ToString("R", CultureInfo.InvariantCulture)` writes it: its 15 digits when .NET reads
/// them back (all 15, trailing zeros too) as the same double, else 17. A zero is "0" whatever its sign.
pub fn double_r(x: f64) -> String {
    let (scale, digits) = ecvt(x, 15);
    let back = number_to_double(&Number {
        negative: x.is_sign_negative(),
        scale,
        digits: digits.clone(),
    });
    if back == x {
        return general(x.is_sign_negative(), scale, &digits, 15);
    }
    let (scale, digits) = ecvt(x, 17);
    general(x.is_sign_negative(), scale, &digits, 17)
}

/// A finite `[double]` as `ToString()` writes it ("G15"). A zero is "0" whatever its sign.
pub fn double_g15(x: f64) -> String {
    let (scale, digits) = ecvt(x, 15);
    general(x.is_sign_negative(), scale, &digits, 15)
}
