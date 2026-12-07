// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! Python's regular expressions (`re`, Python 3.12), on the regex crate, matching exactly what Python matches.
//!
//! The patterns stay written as in the Python tools. Two things differ between the engines and are made equal here:
//! - Which characters count as word characters (`\b`), white space (`\s`) and digits (`\d`): Python takes
//!   `str.isalnum()`, `str.isspace()` and `str.isdecimal()` of Unicode 15; the regex crate takes newer Unicode
//!   properties with other members (combining marks are word characters to it, superscript digits are not, U+001C
//!   to U+001F are not white space). So the text is matched in a stand-in form ([`Text`]): every non-ASCII
//!   character is replaced by one of the same UTF-8 length that both engines class alike, while ASCII, white
//!   space, digits and the four letters below stay. Match positions are the same in both forms.
//! - Ignoring case: Python's `(?i)` also matches the dotless i (U+0131) and the dotted capital I (U+0130) to `i`;
//!   the translated pattern adds them wherever an `i` is matched without case. (The long s U+017F and the Kelvin
//!   sign U+212A match `s` and `k` in both engines.)
//!
//! Lookbehind and lookahead have no equivalent and are not translated; `$` becomes "end, or before a final \n".

use std::borrow::Cow;

use regex::Regex;

use crate::py::{digit, is_space, is_word};

/// Text to match: the original and its stand-in form (same byte offsets).
pub struct Text<'a> {
    pub orig: &'a str,
    canon: Cow<'a, str>,
}

impl<'a> Text<'a> {
    pub fn new(orig: &'a str) -> Text<'a> {
        let canon = if orig.is_ascii() {
            Cow::Borrowed(orig)
        } else {
            Cow::Owned(orig.chars().map(stand_in).collect())
        };
        Text { orig, canon }
    }
}

fn stand_in(c: char) -> char {
    // dotless i, dotted I, long s and the Kelvin sign: letters that match ASCII ones without case
    if c.is_ascii() || is_space(c) || digit(c).is_some() || matches!(c, '\u{131}' | '\u{130}' | '\u{17F}' | '\u{212A}')
    {
        return c;
    }
    // word characters: feminine ordinal, hiragana a, a CJK ideograph; others: section sign, reference mark, a face
    match (is_word(c), c.len_utf8()) {
        (true, 2) => '\u{AA}',
        (true, 3) => '\u{3042}',
        (true, _) => '\u{20000}',
        (false, 2) => '\u{A7}',
        (false, 3) => '\u{203B}',
        (false, _) => '\u{1F600}',
    }
}

/// A Python pattern.
pub struct Re(Regex);

/// One match: the text it was found in and the spans of its groups (0 is the whole match).
pub struct Found<'t> {
    text: &'t str,
    spans: Vec<Option<(usize, usize)>>,
}

impl<'t> Found<'t> {
    pub fn group(&self, index: usize) -> Option<&'t str> {
        self.spans
            .get(index)
            .copied()
            .flatten()
            .map(|(start, end)| &self.text[start..end])
    }
}

impl Re {
    /// For `re.search` and `re.finditer`.
    pub fn new(pattern: &str) -> Re {
        Re(Regex::new(&translate(pattern)).expect("a translated Python pattern"))
    }

    /// For `re.match`: anchored at the start.
    pub fn anchored(pattern: &str) -> Re {
        Re(Regex::new(&format!("^(?:{})", translate(pattern))).expect("a translated Python pattern"))
    }

    pub fn search(&self, text: &Text) -> bool {
        self.0.is_match(&text.canon)
    }

    /// `search` on a string matched once.
    pub fn search_str(&self, text: &str) -> bool {
        self.search(&Text::new(text))
    }

    /// The first match, with its groups.
    pub fn captures<'t>(&self, text: &Text<'t>) -> Option<Found<'t>> {
        self.0.captures(&text.canon).map(|caps| found(text.orig, &caps))
    }

    /// `re.finditer`.
    pub fn find_iter<'t>(&self, text: &Text<'t>) -> Vec<Found<'t>> {
        self.0
            .captures_iter(&text.canon)
            .map(|caps| found(text.orig, &caps))
            .collect()
    }
}

fn found<'t>(orig: &'t str, caps: &regex::Captures) -> Found<'t> {
    Found {
        text: orig,
        spans: caps.iter().map(|m| m.map(|m| (m.start(), m.end()))).collect(),
    }
}

/// A Python pattern (the subset the tools use) in the regex crate's syntax.
pub fn translate(pattern: &str) -> String {
    let chars: Vec<char> = pattern.chars().collect();
    let mut out = String::new();
    // ignore case: one entry per open group, the last is the current one
    let mut flags = vec![false];
    let mut i = 0;
    if pattern.starts_with("(?i)") {
        flags[0] = true;
        out.push_str("(?i)");
        i = 4;
    }
    while i < chars.len() {
        let c = chars[i];
        let icase = *flags.last().expect("a group");
        match c {
            '\\' => {
                let escaped = *chars.get(i + 1).expect("an escaped character");
                i += 2;
                match escaped {
                    's' => out.push_str(r"[\s\x1C-\x1F]"),
                    'S' => out.push_str(r"[^\s\x1C-\x1F]"),
                    'd' | 'b' | 'n' => {
                        out.push('\\');
                        out.push(escaped);
                    }
                    'A' => out.push_str(r"\A"),
                    'Z' => out.push_str(r"\z"),
                    e if e.is_ascii_punctuation() => out.push_str(&format!("\\x{:02X}", e as u32)),
                    e => panic!("escape \\{e} is not translated"),
                }
                continue;
            }
            '[' => {
                i = class(&chars, i, icase, &mut out);
                continue;
            }
            '(' => {
                let rest: String = chars[i + 1..].iter().take(3).collect();
                if rest.starts_with("?i:") {
                    flags.push(true);
                    out.push_str("(?i:");
                    i += 4;
                } else if rest.starts_with("?:") {
                    flags.push(icase);
                    out.push_str("(?:");
                    i += 3;
                } else {
                    assert!(!rest.starts_with('?'), "group ({rest} is not translated");
                    flags.push(icase);
                    out.push('(');
                    i += 1;
                }
                continue;
            }
            ')' => {
                flags.pop();
                out.push(')');
            }
            '$' => out.push_str(r"(?:\n?\z)"),
            'i' | 'I' if icase => out.push_str("[iI\u{131}\u{130}]"),
            _ => out.push(c),
        }
        i += 1;
    }
    out
}

/// A class `[...]` from `chars[start]`; returns the index after it.
fn class(chars: &[char], start: usize, icase: bool, out: &mut String) -> usize {
    let mut i = start + 1;
    out.push('[');
    if chars.get(i) == Some(&'^') {
        out.push('^');
        i += 1;
    }
    let mut has_i = false;
    let mut first = true;
    loop {
        let c = *chars.get(i).expect("a closed class");
        if c == ']' && !first {
            i += 1;
            break;
        }
        first = false;
        if c == '\\' {
            let escaped = chars[i + 1];
            i += 2;
            match escaped {
                's' => out.push_str(r"\s\x1C-\x1F"),
                'd' | 'n' => {
                    out.push('\\');
                    out.push(escaped);
                }
                e if e.is_ascii_punctuation() => push_member(out, e),
                e => panic!("escape \\{e} in a class is not translated"),
            }
            continue;
        }
        if chars.get(i + 1) == Some(&'-') && chars.get(i + 2).is_some_and(|&end| end != ']') {
            let end = chars[i + 2];
            has_i |= (c..=end).contains(&'i') || (c..=end).contains(&'I');
            push_member(out, c);
            out.push('-');
            push_member(out, end);
            i += 3;
            continue;
        }
        has_i |= c == 'i' || c == 'I';
        push_member(out, c);
        i += 1;
    }
    if icase && has_i {
        out.push_str("\u{131}\u{130}");
    }
    out.push(']');
    i
}

fn push_member(out: &mut String, c: char) {
    if c.is_ascii_alphanumeric() || !c.is_ascii() {
        out.push(c);
    } else {
        out.push_str(&format!("\\x{:02X}", c as u32));
    }
}
