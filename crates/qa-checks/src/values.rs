// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! Python's arithmetic on the numbers of JSON values (`thoron_common::pyjson`), and [`dict!`](crate::dict) to build
//! an object the way the Python checks wrote their dict literals.

use thoron_common::pyjson::Value;
use thoron_common::python::{self, Number};

use crate::py::float_repr;

/// A number as Python does arithmetic with it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Num {
    Int(i128),
    Float(f64),
}

impl Num {
    pub fn f64(self) -> f64 {
        match self {
            Num::Int(n) => n as f64,
            Num::Float(x) => x,
        }
    }

    pub fn plus(self, other: Num) -> Num {
        match (self, other) {
            (Num::Int(a), Num::Int(b)) => a
                .checked_add(b)
                .map(Num::Int)
                .unwrap_or(Num::Float(a as f64 + b as f64)),
            _ => Num::Float(self.f64() + other.f64()),
        }
    }

    pub fn minus(self, other: Num) -> Num {
        match (self, other) {
            (Num::Int(a), Num::Int(b)) => a
                .checked_sub(b)
                .map(Num::Int)
                .unwrap_or(Num::Float(a as f64 - b as f64)),
            _ => Num::Float(self.f64() - other.f64()),
        }
    }

    pub fn abs(self) -> Num {
        match self {
            Num::Int(n) => Num::Int(n.abs()),
            Num::Float(x) => Num::Float(x.abs()),
        }
    }

    /// Python's `<`: an int and a float compared exactly.
    pub fn lt(self, other: Num) -> bool {
        python::num_lt(self.number(), other.number())
    }

    /// Python's `==`: an int and a float compared exactly.
    pub fn same(self, other: Num) -> bool {
        python::num_eq(self.number(), other.number())
    }

    fn number(self) -> Number {
        match self {
            Num::Int(n) => Number::Int(n),
            Num::Float(x) => Number::Float(x),
        }
    }

    /// `str(n)`.
    pub fn text(self) -> String {
        match self {
            Num::Int(n) => n.to_string(),
            Num::Float(x) => float_repr(x),
        }
    }

    pub fn value(self) -> Value {
        match self {
            Num::Int(n) => Value::from(n),
            Num::Float(x) => Value::Float(x),
        }
    }
}

/// The number, when the value is one (a bool counts as 0 or 1, as in Python).
pub fn num(value: &Value) -> Option<Num> {
    match value {
        Value::Bool(b) => Some(Num::Int(i128::from(*b))),
        Value::Int(digits) => Some(
            digits
                .parse::<i128>()
                .map(Num::Int)
                .unwrap_or_else(|_| Num::Float(digits.parse::<f64>().unwrap_or(f64::NAN))),
        ),
        Value::Float(x) => Some(Num::Float(*x)),
        _ => None,
    }
}

/// Builds an object from `key => value` pairs, a key given twice keeping its first place and its last value.
#[macro_export]
macro_rules! dict {
    ($($key:expr => $value:expr),* $(,)?) => {{
        #[allow(unused_mut)]
        let mut d = thoron_common::pyjson::Value::Map(Default::default());
        $(d.set($key, thoron_common::pyjson::Value::from($value));)*
        d
    }};
}
