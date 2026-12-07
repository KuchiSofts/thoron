// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! Fuzzing of the Firefox session reader (ROADMAP P4.8): mutated session files must never crash or hang it.
//!
//! Each input starts from the golden Firefox session (`tools/migrate/tests/data/sessions/firefox/`, built into the
//! program) or a small made-up one, and is changed at one of three depths:
//!     file       the mozLz4 bytes themselves: flipped bits, edge bytes, cuts, a wrong size in the header, a huge
//!                literal or copy length, an offset that reaches before the start;
//!     text       the JSON text inside, packed again: flipped bits and edge bytes, cuts, splices, deep nesting,
//!                long strings, lone surrogates;
//!     values     the parsed JSON: a value replaced by one of another type or an edge value (huge numbers,
//!                negative indexes, empty and very long strings, other schemes, deep lists), an item dropped or
//!                doubled.
//! Only a `SessionError` may come out. An input that reads must give JSON, and the Thoron session file made from
//! it (`to_snss`) must read back, with Chromium's rules (`thoron_sessions::read_session`), as the same windows,
//! tabs, pages and groups. An input slower than --slow seconds counts as a hang. Input N of a run with seed S is
//! made from the seed S + N with Python's random generator, as the Python fuzzer made it (each input from fresh
//! edge values: the Python fuzzer could change its own edge values, so an input there could depend on the ones
//! before it).

use std::sync::OnceLock;

use thoron_common::pyjson::{self, Style, Text, Value};
use thoron_common::pyrandom::Random;
use thoron_sessions::fuzz::{self as runner, Fuzzer};

use crate::*;

pub const GOLDEN: &[u8] = include_bytes!("../../../tools/migrate/tests/data/sessions/firefox/sessionstore.jsonlz4");
pub const EDGE_BYTES: [u8; 9] = [0x00, 0x01, 0x0F, 0x10, 0x7F, 0x80, 0xF0, 0xFE, 0xFF];

fn list(items: Vec<Value>) -> Value {
    Value::List(items)
}

/// None, True, False, 0, -1, 1, 2**31, -2**31 - 1, 2**63, 1e308, -0.5, "", "x" * 70000, other schemes, a long
/// address, a lone surrogate, empty and deep containers, a tab without entries and two colour names.
pub fn edge_values() -> &'static [Value] {
    static EDGES: OnceLock<Vec<Value>> = OnceLock::new();
    EDGES.get_or_init(|| {
        vec![
            Value::Null,
            Value::Bool(true),
            Value::Bool(false),
            Value::int(0),
            Value::int(-1),
            Value::int(1),
            Value::int(1 << 31),
            Value::int(-(1 << 31) - 1),
            Value::Int("9223372036854775808".into()),
            Value::Float(1e308),
            Value::Float(-0.5),
            Value::str(""),
            Value::str(&"x".repeat(70000)),
            Value::str("about:newtab"),
            Value::str("javascript:alert(1)"),
            Value::str("data:text/html,x"),
            Value::str(&format!("https://example.com/{}", "a".repeat(20000))),
            Value::Str(Text::from_wtf8(vec![0xED, 0xA0, 0x80])),
            list(vec![]),
            Value::Map(Default::default()),
            list(vec![list(vec![list(vec![list(vec![list(vec![])])])])]),
            Value::map(vec![("entries", Value::Null)]),
            Value::str("gray"),
            Value::str("unknown-colour"),
        ]
    })
}

fn page(n: impl std::fmt::Display) -> Value {
    Value::map(vec![
        ("url", Value::str(&format!("https://example.com/{n}"))),
        ("title", Value::str(&format!("Page {n}"))),
    ])
}

/// Small sessions that reach the corners the golden file does not.
pub fn made_up() -> Vec<Value> {
    let tab = |pairs: Vec<(&str, Value)>| Value::map(pairs);
    vec![
        Value::map(vec![(
            "windows",
            list(vec![Value::map(vec![
                (
                    "tabs",
                    list(vec![tab(vec![
                        ("entries", list((0..120).map(page).collect())),
                        ("index", Value::int(60)),
                    ])]),
                ),
                ("selected", Value::int(1)),
            ])]),
        )]),
        Value::map(vec![
            (
                "windows",
                list(vec![Value::map(vec![
                    (
                        "tabs",
                        list(vec![
                            tab(vec![
                                ("entries", list(vec![page(1)])),
                                ("pinned", Value::Bool(true)),
                                ("groupId", Value::str("g")),
                            ]),
                            tab(vec![("entries", list(vec![page(2)])), ("groupId", Value::str("g"))]),
                            tab(vec![("entries", list(vec![page(3)]))]),
                            tab(vec![("entries", list(vec![page(4)])), ("groupId", Value::str("g"))]),
                        ]),
                    ),
                    (
                        "groups",
                        list(vec![Value::map(vec![
                            ("id", Value::str("g")),
                            ("name", Value::str("G")),
                            ("color", Value::str("purple")),
                            ("collapsed", Value::Bool(true)),
                        ])]),
                    ),
                    ("selected", Value::int(9)),
                ])]),
            ),
            ("selectedWindow", Value::int(7)),
        ]),
        Value::map(vec![(
            "windows",
            list(vec![
                Value::map(vec![(
                    "tabs",
                    list(vec![tab(vec![(
                        "entries",
                        list(vec![Value::map(vec![("url", Value::str("about:home"))])]),
                    )])]),
                )]),
                Value::map(vec![(
                    "tabs",
                    list(vec![tab(vec![
                        (
                            "entries",
                            list(vec![Value::map(vec![
                                ("url", Value::str("file:///C:/x.html")),
                                // "\ud83d\ude00" in Python's source: two surrogates, not the character they make
                                (
                                    "title",
                                    Value::Str(Text::from_wtf8(vec![0xED, 0xA0, 0xBD, 0xED, 0xB8, 0x80])),
                                ),
                            ])]),
                        ),
                        ("index", Value::int(0)),
                    ])]),
                )]),
            ]),
        )]),
    ]
}

/// The sessions a run starts from: the golden one and the made-up ones.
pub fn corpus() -> Vec<Value> {
    let golden = decode_mozlz4(GOLDEN).ok().and_then(|text| {
        let text = String::from_utf8(text).ok()?;
        pyjson::loads(&text).ok()
    });
    let mut states: Vec<Value> = golden.into_iter().collect();
    states.extend(made_up());
    states
}

#[derive(Clone)]
enum Step {
    Key(Text),
    Index(usize),
}

/// Every place in a JSON value, as a path of keys and indexes, in the order Python's generator gave them.
fn paths(value: &Value) -> Vec<Vec<Step>> {
    let mut out = Vec::new();
    let mut stack: Vec<(&Value, Vec<Step>)> = vec![(value, Vec::new())];
    while let Some((value, path)) = stack.pop() {
        match value {
            Value::Map(pairs) => {
                for (k, v) in pairs.iter().rev() {
                    let mut child = path.clone();
                    child.push(Step::Key(k.clone()));
                    stack.push((v, child));
                }
            }
            Value::List(items) => {
                for (i, v) in items.iter().enumerate().rev() {
                    let mut child = path.clone();
                    child.push(Step::Index(i));
                    stack.push((v, child));
                }
            }
            _ => {}
        }
        out.push(path);
    }
    out
}

fn at_path<'a>(mut value: &'a mut Value, path: &[Step]) -> Option<&'a mut Value> {
    for step in path {
        value = match (value, step) {
            (Value::Map(pairs), Step::Key(key)) => &mut pairs.iter_mut().find(|(k, _)| k == key)?.1,
            (Value::List(items), Step::Index(i)) => items.get_mut(*i)?,
            _ => return None,
        };
    }
    Some(value)
}

fn mutate_values(rng: &mut Random, state: &Value) -> Value {
    // Python's fuzzer could take an edge value itself as the whole state and change it in a later round, and a
    // later round could then draw that changed value: the same here, within one input
    let mut edges: Vec<Value> = edge_values().to_vec();
    let mut state_is_edge = None;
    let mut state = state.clone();
    for _ in 0..rng.randint(1, 4) {
        let places = paths(&state);
        let place = rng.choice(&places).clone();
        let Some((last, parent_path)) = place.split_last() else {
            let i = rng.below(edges.len());
            state = edges[i].clone();
            state_is_edge = Some(i);
            continue;
        };
        let Some(parent) = at_path(&mut state, parent_path) else {
            continue;
        };
        let choice = rng.random();
        match (parent, last) {
            (parent, step) if choice < 0.6 => {
                let edge = rng.choice(&edges).clone();
                if let Some(slot) = at_path(parent, std::slice::from_ref(step)) {
                    *slot = edge;
                }
            }
            (Value::List(items), Step::Index(i)) if choice < 0.8 => {
                items.remove(*i);
            }
            (Value::List(items), Step::Index(i)) => {
                let copy = items[*i].clone();
                items.insert(*i, copy);
            }
            (Value::Map(pairs), Step::Key(key)) => pairs.retain(|k, _| k != key),
            _ => {}
        }
        if let Some(i) = state_is_edge {
            edges[i] = state.clone();
        }
    }
    state
}

fn mutate_bytes(rng: &mut Random, mut data: Vec<u8>, other: &[u8]) -> Vec<u8> {
    for _ in 0..rng.randint(1, 4) {
        if data.is_empty() {
            let n = rng.randint(1, 16);
            data.extend((0..n).map(|_| rng.randrange(256) as u8));
            continue;
        }
        let kind = rng.randrange(5);
        let at = rng.randrange(data.len());
        match kind {
            0 => data[at] ^= 1 << rng.randrange(8),
            1 => data[at] = *rng.choice(&EDGE_BYTES),
            2 => {
                let end = (at + rng.randint(1, 64)).min(data.len());
                data.drain(at..end);
            }
            3 if !other.is_empty() => {
                let start = rng.randrange(other.len());
                let end = (start + rng.randint(1, 256)).min(other.len());
                data.splice(at..at, other[start..end].iter().copied());
            }
            _ => {
                let n = rng.randint(1, 16);
                let bytes: Vec<u8> = (0..n).map(|_| rng.randrange(256) as u8).collect();
                data.splice(at..at, bytes);
            }
        }
    }
    data
}

/// One input, drawn from `rng` (each draw in the order the Python fuzzer made it).
pub fn mutate(rng: &mut Random, states: &[Value]) -> Vec<u8> {
    let state = rng.choice(states);
    let depth = rng.randrange(3);
    if depth == 2 {
        let mutated = mutate_values(rng, state);
        let ascii = rng.random() < 0.5;
        return encode_mozlz4(&pyjson::dumps_bytes(&mutated, Style::default().ensure_ascii(ascii)));
    }
    let mut text = pyjson::dumps_bytes(state, Style::default().ensure_ascii(false));
    if depth == 1 {
        if rng.random() < 0.1 {
            let n = *rng.choice(&[100, 1000, 100_000]);
            let mut deep = vec![b'['; n];
            deep.extend(text);
            text = deep;
        }
        let other = pyjson::dumps_bytes(rng.choice(states), Style::default());
        return encode_mozlz4(&mutate_bytes(rng, text, &other));
    }
    let mut packed = if rng.random() < 0.7 {
        GOLDEN.to_vec()
    } else {
        encode_mozlz4(&text)
    };
    if rng.random() < 0.2 {
        // a wrong size in the header
        let n = text.len() as u32;
        let size = *rng.choice(&[0, 1, n.wrapping_sub(1), n + 1, 0xFFFF_FFFF, 1 << 28]);
        packed[8..12].copy_from_slice(&size.to_le_bytes());
    }
    mutate_bytes(rng, packed, b"")
}

/// Read `data` as the import does: an error names the broken promise (or the error that should not have come
/// out); a panic is a crash too.
pub fn check(data: &[u8]) -> Result<(), String> {
    let Ok(reading) = read_firefox_session(data) else {
        return Ok(());
    };
    pyjson::dumps_bytes(&reading.to_value(), Style::default().ensure_ascii(false));
    if reading.windows.is_empty() {
        return Ok(());
    }
    let written = to_snss(&reading.windows, reading.active_window, 0);
    let back = read_session(&written).map_err(|e| format!("SessionError: {e}"))?;
    if back.skipped.unknown != 0 || back.skipped.malformed != 0 {
        return Err("AssertionError: the Thoron file has bad commands".into());
    }
    let problems = same_session(
        (&reading.windows, reading.active_window),
        (&back.windows, back.active_window),
    );
    if !problems.is_empty() {
        return Err(format!(
            "AssertionError: the Thoron file reads differently: {}",
            thoron_common::python::list(&problems)
        ));
    }
    Ok(())
}

/// The help's description: the Python fuzzer's docstring, its command lines as this program has them.
pub const DESCRIPTION: &str = "\
Fuzzing of the Firefox session reader (ROADMAP P4.8): mutated session files must never crash or hang it.

Each input starts from the golden Firefox session (`tools/migrate/tests/data/sessions/firefox/`) or a small
made-up one, and is changed at one of three depths:
    file       the mozLz4 bytes themselves: flipped bits, edge bytes, cuts, a wrong size in the header, a huge
               literal or copy length, an offset that reaches before the start;
    text       the JSON text inside, packed again: flipped bits and edge bytes, cuts, splices, deep nesting,
               long strings, lone surrogates;
    values     the parsed JSON: a value replaced by one of another type or an edge value (huge numbers,
               negative indexes, empty and very long strings, other schemes, deep lists), an item dropped or
               doubled.
Only `FirefoxSessionError` may come out. An input that reads must give JSON, and the Thoron session file made
from it (`to_snss`) must read back, with Chromium's rules (`sessions.read_session`), as the same windows, tabs,
pages and groups. An input slower than --slow seconds counts as a hang.

Input N of a run with seed S is made from the seed S + N, so a failure repeats: the seed is printed and the input
saved to --out (`crash-<seed>.bin`); `--repeat <seed>` runs that one input again and shows the error.
    thoron-fuzz-firefox-sessions --minutes 20 [--seed 1] [--out <folder>]
    thoron-fuzz-firefox-sessions --repeat 123456
Exit status 0 when nothing crashed or hung.
";

/// The fuzzer of the Firefox session reader, with `check` as its check.
pub fn fuzzer<'a>(
    states: &'a [Value],
    mutate_one: &'a dyn Fn(&mut Random) -> Vec<u8>,
    check: &'a dyn Fn(&[u8]) -> Result<(), String>,
) -> Fuzzer<'a> {
    Fuzzer {
        program: "fuzz_firefox_sessions",
        what: "sessions",
        corpus_len: states.len(),
        mutate: mutate_one,
        check,
        slowest_note: false,
        crash_cut: Some(500),
        description: DESCRIPTION,
    }
}

/// The run of the command line (`runner::main_with`) for this fuzzer.
pub use runner::main_with;
