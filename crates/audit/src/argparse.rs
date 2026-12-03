// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! Command lines read as Python 3.12's argparse reads them, for the tools that used it: `--opt value` and
//! `--opt=value`, unique prefixes of long options (`--sec files`), `--` before arguments that start with "-",
//! options and positionals in any order, and the same errors (exit status 2, the usage line and
//! `<prog>: error: ...` on stderr). `-h`/`--help` prints the help and exits 0.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::io::Write;

use crate::py::repr;
use regex::Regex;

/// What an argument is.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    /// `-h`, `--help`
    Help,
    /// `action="store_true"`
    Flag,
    /// an option with one value, with its choices if it has some
    Value(Option<&'static [&'static str]>),
    /// a positional argument
    One,
    /// a positional argument with `nargs="*"`
    Many,
}

pub struct Arg {
    /// option strings (none for a positional)
    pub names: &'static [&'static str],
    pub dest: &'static str,
    pub kind: Kind,
    pub default: Option<&'static str>,
}

impl Arg {
    pub const fn help() -> Arg {
        Arg {
            names: &["-h", "--help"],
            dest: "help",
            kind: Kind::Help,
            default: None,
        }
    }

    pub const fn flag(name: &'static [&'static str], dest: &'static str) -> Arg {
        Arg {
            names: name,
            dest,
            kind: Kind::Flag,
            default: None,
        }
    }

    pub const fn value(name: &'static [&'static str], dest: &'static str) -> Arg {
        Arg {
            names: name,
            dest,
            kind: Kind::Value(None),
            default: None,
        }
    }

    pub const fn positional(dest: &'static str) -> Arg {
        Arg {
            names: &[],
            dest,
            kind: Kind::One,
            default: None,
        }
    }

    fn name(&self) -> String {
        if self.names.is_empty() {
            self.dest.to_string()
        } else {
            self.names.join("/")
        }
    }

    fn nargs_pattern(&self) -> &'static str {
        match self.kind {
            Kind::Help | Kind::Flag => "()",
            Kind::Value(_) => "([A])",
            Kind::One => "(-*A-*)",
            Kind::Many => "(-*[A-]*)",
        }
    }
}

/// The values read, by `dest`.
#[derive(Debug, Default)]
pub struct Namespace {
    flags: HashMap<&'static str, bool>,
    texts: HashMap<&'static str, Option<String>>,
    lists: HashMap<&'static str, Vec<String>>,
}

impl Namespace {
    pub fn flag(&self, dest: &str) -> bool {
        self.flags.get(dest).copied().unwrap_or(false)
    }

    pub fn text(&self, dest: &str) -> Option<&str> {
        self.texts.get(dest).and_then(|v| v.as_deref())
    }

    pub fn list(&self, dest: &str) -> &[String] {
        self.lists.get(dest).map_or(&[], |v| v.as_slice())
    }
}

/// Why parsing stopped: the help was asked for, or an error.
#[derive(Debug, PartialEq, Eq)]
pub enum Stop {
    Help,
    Error(String),
}

pub struct Parser {
    pub prog: &'static str,
    pub usage: &'static str,
    pub help: &'static str,
    pub args: Vec<Arg>,
}

/// (argument, option string, separator, explicit value): one reading of an option string.
type Reading = (Option<usize>, String, Option<String>, Option<String>);

impl Parser {
    /// Reads `argv`; on help or an error prints what argparse prints and gives the exit status.
    pub fn read(&self, argv: &[String], out: &mut dyn Write, err: &mut dyn Write) -> Result<Namespace, i32> {
        match self.parse(argv) {
            Ok(namespace) => Ok(namespace),
            Err(Stop::Help) => {
                let _ = out.write_all(self.help.as_bytes());
                Err(0)
            }
            Err(Stop::Error(message)) => {
                let _ = writeln!(err, "{}{}: error: {message}", self.usage, self.prog);
                Err(2)
            }
        }
    }

    fn options(&self) -> Vec<(&'static str, usize)> {
        let mut options = Vec::new();
        for (index, arg) in self.args.iter().enumerate() {
            for name in arg.names {
                options.push((*name, index));
            }
        }
        options
    }

    fn option(&self, name: &str) -> Option<usize> {
        self.options().into_iter().find(|(n, _)| *n == name).map(|(_, i)| i)
    }

    /// `_parse_optional`: None for a positional.
    fn parse_optional(&self, arg: &str) -> Option<Vec<Reading>> {
        if !arg.starts_with('-') {
            return None;
        }
        if let Some(index) = self.option(arg) {
            return Some(vec![(Some(index), arg.to_string(), None, None)]);
        }
        if arg.chars().count() == 1 {
            return None;
        }
        if let Some((name, value)) = arg.split_once('=') {
            if let Some(index) = self.option(name) {
                return Some(vec![(
                    Some(index),
                    name.to_string(),
                    Some("=".into()),
                    Some(value.into()),
                )]);
            }
        }
        let readings = self.option_tuples(arg);
        if !readings.is_empty() {
            return Some(readings);
        }
        if negative_number(arg) {
            return None;
        }
        if arg.contains(' ') {
            return None;
        }
        Some(vec![(None, arg.to_string(), None, None)])
    }

    /// `_get_option_tuples`: the options `arg` may abbreviate.
    fn option_tuples(&self, arg: &str) -> Vec<Reading> {
        let mut result = Vec::new();
        let (prefix, sep, explicit) = match arg.split_once('=') {
            Some((prefix, value)) => (prefix, Some("=".to_string()), Some(value.to_string())),
            None => (arg, None, None),
        };
        let second = arg.chars().nth(1);
        if second == Some('-') {
            for (name, index) in self.options() {
                if name.starts_with(prefix) {
                    result.push((Some(index), name.to_string(), sep.clone(), explicit.clone()));
                }
            }
        } else {
            let split = arg.char_indices().nth(2).map_or(arg.len(), |(i, _)| i);
            let (short, short_explicit) = arg.split_at(split);
            for (name, index) in self.options() {
                if name == short {
                    result.push((
                        Some(index),
                        name.to_string(),
                        Some(String::new()),
                        Some(short_explicit.into()),
                    ));
                } else if name.starts_with(prefix) {
                    result.push((Some(index), name.to_string(), sep.clone(), explicit.clone()));
                }
            }
        }
        result
    }

    /// `parse_args`.
    pub fn parse(&self, args: &[String]) -> Result<Namespace, Stop> {
        let mut state = State {
            parser: self,
            args,
            pattern: String::new(),
            readings: BTreeMap::new(),
            seen: HashSet::new(),
            extras: Vec::new(),
            namespace: Namespace::default(),
            positionals: self
                .args
                .iter()
                .enumerate()
                .filter(|(_, a)| a.names.is_empty())
                .map(|(i, _)| i)
                .collect(),
        };
        for arg in &self.args {
            match arg.kind {
                Kind::Flag => {
                    state.namespace.flags.insert(arg.dest, false);
                }
                Kind::Value(_) | Kind::One => {
                    state.namespace.texts.insert(arg.dest, arg.default.map(String::from));
                }
                Kind::Many | Kind::Help => {}
            }
        }
        let mut after_dashes = false;
        for (i, arg) in args.iter().enumerate() {
            if after_dashes {
                state.pattern.push('A');
            } else if arg == "--" {
                state.pattern.push('-');
                after_dashes = true;
            } else if let Some(readings) = self.parse_optional(arg) {
                state.readings.insert(i, readings);
                state.pattern.push('O');
            } else {
                state.pattern.push('A');
            }
        }
        let max_option = state.readings.keys().next_back().copied();
        let mut start = 0;
        while max_option.is_some_and(|max| start <= max) {
            let next_option = *state.readings.range(start..).next().expect("an option ahead").0;
            if start != next_option {
                let end = state.consume_positionals(start)?;
                if end > start {
                    start = end;
                    continue;
                }
                start = end;
            }
            if !state.readings.contains_key(&start) {
                state.extras.extend(args[start..next_option].iter().cloned());
                start = next_option;
            }
            start = state.consume_optional(start)?;
        }
        let stop = state.consume_positionals(start)?;
        state.extras.extend(args[stop..].iter().cloned());
        let required: Vec<String> = self
            .args
            .iter()
            .enumerate()
            .filter(|(i, a)| a.kind == Kind::One && !state.seen.contains(i))
            .map(|(_, a)| a.name())
            .collect();
        if !required.is_empty() {
            return Err(Stop::Error(format!(
                "the following arguments are required: {}",
                required.join(", ")
            )));
        }
        if !state.extras.is_empty() {
            return Err(Stop::Error(format!(
                "unrecognized arguments: {}",
                state.extras.join(" ")
            )));
        }
        Ok(state.namespace)
    }
}

/// `^-\d+$|^-\d*\.\d+$`, with Python's digits and `$`.
fn negative_number(arg: &str) -> bool {
    let rest = arg.strip_prefix('-').unwrap_or("");
    let rest = rest.strip_suffix('\n').unwrap_or(rest);
    let digits = |s: &str| !s.is_empty() && s.chars().all(|c| crate::py::digit(c).is_some());
    match rest.split_once('.') {
        None => digits(rest),
        Some((whole, fraction)) => (whole.is_empty() || digits(whole)) && digits(fraction),
    }
}

struct State<'p> {
    parser: &'p Parser,
    args: &'p [String],
    pattern: String,
    readings: BTreeMap<usize, Vec<Reading>>,
    seen: HashSet<usize>,
    extras: Vec<String>,
    namespace: Namespace,
    positionals: Vec<usize>,
}

impl State<'_> {
    fn error(&self, index: usize, message: String) -> Stop {
        Stop::Error(format!("argument {}: {message}", self.parser.args[index].name()))
    }

    fn match_argument(&self, index: usize, pattern: &str) -> Result<usize, Stop> {
        let arg = &self.parser.args[index];
        let re = Regex::new(&format!("^{}", arg.nargs_pattern())).expect("a nargs pattern");
        match re.captures(pattern) {
            Some(caps) => Ok(caps.get(1).map_or(0, |m| m.len())),
            None => Err(self.error(index, "expected one argument".into())),
        }
    }

    fn take_action(&mut self, index: usize, values: Vec<String>) -> Result<(), Stop> {
        self.seen.insert(index);
        let arg = &self.parser.args[index];
        match arg.kind {
            Kind::Help => return Err(Stop::Help),
            Kind::Flag => {
                self.namespace.flags.insert(arg.dest, true);
            }
            Kind::Value(choices) => {
                let value = values.into_iter().next().unwrap_or_default();
                if let Some(choices) = choices {
                    if !choices.contains(&value.as_str()) {
                        return Err(self.error(
                            index,
                            format!("invalid choice: {} (choose from {})", repr(&value), choices.join(", ")),
                        ));
                    }
                }
                self.namespace.texts.insert(arg.dest, Some(value));
            }
            Kind::One => {
                self.namespace.texts.insert(arg.dest, values.into_iter().next());
            }
            Kind::Many => {
                self.namespace.lists.insert(arg.dest, values);
            }
        }
        Ok(())
    }

    /// `consume_positionals`: as many positionals as the arguments from `start` can fill.
    fn consume_positionals(&mut self, mut start: usize) -> Result<usize, Stop> {
        let selected = self.pattern[start..].to_string();
        let counts = self.match_partial(&selected);
        let taken: Vec<usize> = self.positionals[..counts.len()].to_vec();
        for (index, count) in taken.into_iter().zip(counts.iter().copied()) {
            let mut values: Vec<String> = self.args[start..start + count].to_vec();
            if self.pattern[start..start + count].contains('-') {
                if let Some(at) = values.iter().position(|v| v == "--") {
                    values.remove(at);
                }
            }
            start += count;
            self.take_action(index, values)?;
        }
        self.positionals.drain(..counts.len());
        Ok(start)
    }

    /// `_match_arguments_partial`.
    fn match_partial(&self, pattern: &str) -> Vec<usize> {
        for len in (1..=self.positionals.len()).rev() {
            let joined: String = self.positionals[..len]
                .iter()
                .map(|&i| self.parser.args[i].nargs_pattern())
                .collect();
            let re = Regex::new(&format!("^{joined}")).expect("a nargs pattern");
            if let Some(caps) = re.captures(pattern) {
                let mut result: Vec<usize> = (1..caps.len()).map(|g| caps.get(g).map_or(0, |m| m.len())).collect();
                let end = caps.get(0).map_or(0, |m| m.end());
                if end < pattern.len() && pattern.as_bytes()[end] == b'O' {
                    while result.last() == Some(&0) {
                        result.pop();
                    }
                }
                return result;
            }
        }
        Vec::new()
    }

    /// `consume_optional`.
    fn consume_optional(&mut self, start: usize) -> Result<usize, Stop> {
        let readings = self.readings[&start].clone();
        if readings.len() > 1 {
            let names: Vec<&str> = readings.iter().map(|r| r.1.as_str()).collect();
            return Err(Stop::Error(format!(
                "ambiguous option: {} could match {}",
                self.args[start],
                names.join(", ")
            )));
        }
        let (mut action, mut option, mut sep, mut explicit) = readings.into_iter().next().expect("a reading");
        let mut actions: Vec<(usize, Vec<String>)> = Vec::new();
        let stop;
        loop {
            let Some(index) = action else {
                self.extras.push(self.args[start].clone());
                return Ok(start + 1);
            };
            if let Some(value) = explicit.clone() {
                let count = self.match_argument(index, "A")?;
                let second_is_dash = option.chars().nth(1) == Some('-');
                if count == 0 && !second_is_dash && !value.is_empty() {
                    if sep.as_deref().is_some_and(|s| !s.is_empty()) || value.starts_with('-') {
                        return Err(self.error(index, format!("ignored explicit argument {}", repr(&value))));
                    }
                    actions.push((index, Vec::new()));
                    let dash = option.chars().next().expect("an option");
                    let first = value.chars().next().expect("a value");
                    option = format!("{dash}{first}");
                    if let Some(next) = self.parser.option(&option) {
                        action = Some(next);
                        let rest = &value[first.len_utf8()..];
                        if rest.is_empty() {
                            sep = None;
                            explicit = None;
                        } else if let Some(after) = rest.strip_prefix('=') {
                            sep = Some("=".into());
                            explicit = Some(after.to_string());
                        } else {
                            sep = Some(String::new());
                            explicit = Some(rest.to_string());
                        }
                    } else {
                        self.extras.push(format!("{dash}{value}"));
                        stop = start + 1;
                        break;
                    }
                } else if count == 1 {
                    stop = start + 1;
                    actions.push((index, vec![value]));
                    break;
                } else {
                    return Err(self.error(index, format!("ignored explicit argument {}", repr(&value))));
                }
            } else {
                let from = start + 1;
                let count = self.match_argument(index, &self.pattern[from..])?;
                stop = from + count;
                actions.push((index, self.args[from..stop].to_vec()));
                break;
            }
        }
        for (index, values) in actions {
            self.take_action(index, values)?;
        }
        Ok(stop)
    }
}
