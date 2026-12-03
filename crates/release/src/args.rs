// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! Command lines read as Python's argparse read them for the tools these programs replace: `--name value` and
//! `--name=value`, a long name shortened to any unique beginning, the same refusals (exit status 2, a usage line
//! and `<program>: error: ...` on stderr) and `-h`/`--help`.

use std::collections::HashMap;
use std::io::Write;

/// What an option takes.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// One value; given twice, the last one counts.
    Value,
    /// No value: present or not.
    Flag,
    /// One value each time it is given, all kept.
    Append,
}

/// One option of a command line.
pub struct Opt {
    pub name: &'static str,
    pub kind: Kind,
    pub required: bool,
    pub choices: &'static [&'static str],
    /// The value must be a whole number (argparse's `type=int`).
    pub int: bool,
    pub help: &'static str,
}

impl Opt {
    pub const fn value(name: &'static str) -> Opt {
        Opt {
            name,
            kind: Kind::Value,
            required: false,
            choices: &[],
            int: false,
            help: "",
        }
    }

    pub const fn flag(name: &'static str) -> Opt {
        Opt {
            name,
            kind: Kind::Flag,
            required: false,
            choices: &[],
            int: false,
            help: "",
        }
    }

    pub const fn append(name: &'static str) -> Opt {
        Opt {
            name,
            kind: Kind::Append,
            required: false,
            choices: &[],
            int: false,
            help: "",
        }
    }

    pub const fn required(mut self) -> Opt {
        self.required = true;
        self
    }

    pub const fn int(mut self) -> Opt {
        self.int = true;
        self
    }

    pub const fn choices(mut self, choices: &'static [&'static str]) -> Opt {
        self.choices = choices;
        self
    }

    pub const fn help(mut self, help: &'static str) -> Opt {
        self.help = help;
        self
    }

    fn metavar(&self) -> String {
        if self.choices.is_empty() {
            self.name.trim_start_matches('-').replace('-', "_").to_uppercase()
        } else {
            format!("{{{}}}", self.choices.join(","))
        }
    }

    fn usage(&self) -> String {
        match self.kind {
            Kind::Flag => self.name.to_string(),
            _ => format!("{} {}", self.name, self.metavar()),
        }
    }
}

/// A command line's grammar: its options, the groups of options that exclude each other, and a list of
/// positional arguments (one or more) when it takes them.
pub struct Parser {
    pub prog: String,
    pub description: &'static str,
    pub opts: Vec<Opt>,
    /// Options of which at most one may be given, and whether one of them must be.
    pub exclusive: Vec<(Vec<&'static str>, bool)>,
    /// The name of positional arguments, one or more of which are needed.
    pub positional: Option<&'static str>,
}

/// A command line as read.
pub struct Parsed {
    values: HashMap<&'static str, Vec<String>>,
    pub positional: Vec<String>,
}

impl Parsed {
    /// The value of an option (the last one given), or None.
    pub fn get(&self, name: &str) -> Option<&str> {
        self.values.get(name).and_then(|v| v.last()).map(String::as_str)
    }

    /// Every value of an option given several times.
    pub fn all(&self, name: &str) -> Vec<String> {
        self.values.get(name).cloned().unwrap_or_default()
    }

    pub fn flag(&self, name: &str) -> bool {
        self.values.contains_key(name)
    }

    /// The value of an option that takes a whole number; the parser checked it.
    pub fn int(&self, name: &str) -> Option<i64> {
        self.get(name).map(|v| parse_int(v).unwrap_or(0))
    }
}

/// Python's `int()` of a string: spaces around, a sign, digits with single underscores between them.
pub fn parse_int(text: &str) -> Option<i64> {
    let text = text.trim_matches(|c: char| c.is_whitespace());
    let (negative, digits) = match text.as_bytes().first() {
        Some(b'-') => (true, &text[1..]),
        Some(b'+') => (false, &text[1..]),
        _ => (false, text),
    };
    if digits.is_empty() || digits.starts_with('_') || digits.ends_with('_') || digits.contains("__") {
        return None;
    }
    let mut value: i64 = 0;
    for c in digits.chars() {
        if c == '_' {
            continue;
        }
        let digit = c.to_digit(10)? as i64;
        value = value.checked_mul(10)?.checked_add(digit)?;
    }
    Some(if negative { -value } else { value })
}

fn negative_number(text: &str) -> bool {
    let rest = &text[1..];
    !rest.is_empty()
        && (rest.bytes().all(|b| b.is_ascii_digit())
            || rest.split_once('.').is_some_and(|(a, b)| {
                a.bytes().all(|c| c.is_ascii_digit()) && !b.is_empty() && b.bytes().all(|c| c.is_ascii_digit())
            }))
}

/// Whether argparse would take `text` for an option rather than a value.
fn looks_like_option(text: &str) -> bool {
    text.starts_with('-') && text != "-" && !negative_number(text)
}

/// The end of a refused command line: what was wrong, or the help that was asked for.
pub enum Stop {
    Help,
    Error(String),
}

impl Parser {
    pub fn new(prog: impl Into<String>, description: &'static str, opts: Vec<Opt>) -> Parser {
        Parser {
            prog: prog.into(),
            description,
            opts,
            exclusive: Vec::new(),
            positional: None,
        }
    }

    pub fn usage(&self) -> String {
        let mut parts = vec![format!("usage: {} [-h]", self.prog)];
        let grouped: Vec<&str> = self
            .exclusive
            .iter()
            .flat_map(|(names, _)| names.iter().copied())
            .collect();
        let mut groups_done = vec![false; self.exclusive.len()];
        for opt in &self.opts {
            if let Some(at) = self.exclusive.iter().position(|(names, _)| names.contains(&opt.name)) {
                if !groups_done[at] {
                    groups_done[at] = true;
                    let (names, required) = &self.exclusive[at];
                    let inner: Vec<String> = names
                        .iter()
                        .filter_map(|n| self.opts.iter().find(|o| o.name == *n))
                        .map(Opt::usage)
                        .collect();
                    let joined = inner.join(" | ");
                    parts.push(if *required {
                        format!("({joined})")
                    } else {
                        format!("[{joined}]")
                    });
                }
                continue;
            }
            debug_assert!(!grouped.contains(&opt.name));
            parts.push(if opt.required {
                opt.usage()
            } else {
                format!("[{}]", opt.usage())
            });
        }
        if let Some(name) = self.positional {
            parts.push(format!("{name} [{name} ...]"));
        }
        parts.join(" ")
    }

    pub fn help(&self) -> String {
        // the texts may come with Windows line ends from a checkout; argparse leaves out a description it has not
        let mut out = if self.description.trim().is_empty() {
            format!("{}\n", self.usage())
        } else {
            format!(
                "{}\n\n{}\n",
                self.usage(),
                self.description.trim_end().replace("\r\n", "\n")
            )
        };
        if let Some(name) = self.positional {
            out.push_str(&format!("\npositional arguments:\n  {name}\n"));
        }
        out.push_str("\noptions:\n  -h, --help            show this help message and exit\n");
        for opt in &self.opts {
            let head = format!("  {}", opt.usage());
            if opt.help.is_empty() {
                out.push_str(&format!("{head}\n"));
            } else if head.len() < 24 {
                out.push_str(&format!("{head:<24}{}\n", opt.help));
            } else {
                out.push_str(&format!("{head}\n{:<24}{}\n", "", opt.help));
            }
        }
        out
    }

    /// The command line read; on a refusal the usage and the error are written to `err` (status 2), and on
    /// `--help` the help to `out` (status 0).
    pub fn parse(&self, argv: &[String], out: &mut dyn Write, err: &mut dyn Write) -> Result<Parsed, i32> {
        match self.read(argv) {
            Ok(parsed) => Ok(parsed),
            Err(Stop::Help) => {
                let _ = write!(out, "{}", self.help());
                Err(0)
            }
            Err(Stop::Error(message)) => {
                let _ = writeln!(err, "{}\n{}: error: {message}", self.usage(), self.prog);
                Err(2)
            }
        }
    }

    fn find(&self, name: &str) -> Result<Option<&Opt>, Stop> {
        if let Some(opt) = self.opts.iter().find(|o| o.name == name) {
            return Ok(Some(opt));
        }
        if !name.starts_with("--") {
            return Ok(None);
        }
        let matches: Vec<&Opt> = self.opts.iter().filter(|o| o.name.starts_with(name)).collect();
        let help = "--help".starts_with(name);
        match (matches.len(), help) {
            (0, _) => Ok(None),
            (1, false) => Ok(Some(matches[0])),
            _ => {
                let mut names: Vec<&str> = matches.iter().map(|o| o.name).collect();
                if help {
                    names.insert(0, "--help");
                }
                Err(Stop::Error(format!(
                    "ambiguous option: {name} could match {}",
                    names.join(", ")
                )))
            }
        }
    }

    pub fn read(&self, argv: &[String]) -> Result<Parsed, Stop> {
        let mut values: HashMap<&'static str, Vec<String>> = HashMap::new();
        let mut positional = Vec::new();
        let mut extras = Vec::new();
        let mut seen: Vec<&'static str> = Vec::new();
        let mut at = 0;
        let mut only_positional = false;
        while at < argv.len() {
            let arg = &argv[at];
            at += 1;
            if only_positional || !looks_like_option(arg) {
                if arg == "--" && !only_positional {
                    only_positional = true;
                    continue;
                }
                if self.positional.is_some() {
                    positional.push(arg.clone());
                } else {
                    extras.push(arg.clone());
                }
                continue;
            }
            if arg == "--" {
                only_positional = true;
                continue;
            }
            let (name, inline) = match arg.split_once('=') {
                Some((name, value)) if name.starts_with("--") => (name, Some(value.to_string())),
                _ => (arg.as_str(), None),
            };
            if name == "-h"
                || name == "--help"
                || (name.len() > 2 && "--help".starts_with(name) && {
                    self.opts.iter().all(|o| !o.name.starts_with(name))
                })
            {
                return Err(Stop::Help);
            }
            let Some(opt) = self.find(name)? else {
                extras.push(arg.clone());
                continue;
            };
            for (names, _) in &self.exclusive {
                if names.contains(&opt.name) {
                    if let Some(other) = seen.iter().find(|s| names.contains(s) && **s != opt.name) {
                        return Err(Stop::Error(format!(
                            "argument {}: not allowed with argument {other}",
                            opt.name
                        )));
                    }
                }
            }
            let value = match opt.kind {
                Kind::Flag => {
                    if inline.is_some() {
                        return Err(Stop::Error(format!(
                            "argument {}: ignored explicit argument {}",
                            opt.name,
                            thoron_common::python::repr(inline.as_deref().unwrap_or(""))
                        )));
                    }
                    String::new()
                }
                Kind::Value | Kind::Append => match inline {
                    Some(value) => value,
                    None => match argv.get(at) {
                        Some(next) if !looks_like_option(next) => {
                            at += 1;
                            next.clone()
                        }
                        _ => return Err(Stop::Error(format!("argument {}: expected one argument", opt.name))),
                    },
                },
            };
            if opt.int && parse_int(&value).is_none() {
                return Err(Stop::Error(format!(
                    "argument {}: invalid int value: {}",
                    opt.name,
                    thoron_common::python::repr(&value)
                )));
            }
            if !opt.choices.is_empty() && !opt.choices.contains(&value.as_str()) {
                let choices: Vec<String> = opt.choices.iter().map(|c| thoron_common::python::repr(c)).collect();
                return Err(Stop::Error(format!(
                    "argument {}: invalid choice: {} (choose from {})",
                    opt.name,
                    thoron_common::python::repr(&value),
                    choices.join(", ")
                )));
            }
            if !seen.contains(&opt.name) {
                seen.push(opt.name);
            }
            let slot = values.entry(opt.name).or_default();
            match opt.kind {
                Kind::Append => slot.push(value),
                _ => *slot = vec![value],
            }
        }
        let mut missing: Vec<&str> = self
            .opts
            .iter()
            .filter(|o| o.required && !values.contains_key(o.name))
            .map(|o| o.name)
            .collect();
        if let Some(name) = self.positional {
            if positional.is_empty() {
                missing.push(name);
            }
        }
        if !missing.is_empty() {
            return Err(Stop::Error(format!(
                "the following arguments are required: {}",
                missing.join(", ")
            )));
        }
        for (names, required) in &self.exclusive {
            if *required && !names.iter().any(|n| values.contains_key(n)) {
                return Err(Stop::Error(format!(
                    "one of the arguments {} is required",
                    names.join(" ")
                )));
            }
        }
        if !extras.is_empty() {
            return Err(Stop::Error(format!("unrecognized arguments: {}", extras.join(" "))));
        }
        Ok(Parsed { values, positional })
    }
}

/// The sub-command of a tool that has them (argparse's required sub-parsers): its name and the rest of the line,
/// or the exit status after a refusal or the help.
pub fn subcommand<'a>(
    prog: &str,
    description: &str,
    dest: &str,
    names: &[(&str, &str)],
    argv: &'a [String],
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> Result<(String, &'a [String]), i32> {
    let list: Vec<&str> = names.iter().map(|(n, _)| *n).collect();
    let usage = format!("usage: {prog} [-h] {{{}}} ...", list.join(","));
    let refuse = |err: &mut dyn Write, message: String| {
        let _ = writeln!(err, "{usage}\n{prog}: error: {message}");
        2
    };
    let Some(arg) = argv.first() else {
        return Err(refuse(err, format!("the following arguments are required: {dest}")));
    };
    if arg == "-h" || arg == "--help" {
        let mut text = format!(
            "{usage}\n\n{}\n\npositional arguments:\n  {{{}}}\n",
            description.trim_end().replace("\r\n", "\n"),
            list.join(",")
        );
        for (name, help) in names {
            let line = if help.is_empty() {
                format!("    {name}\n")
            } else {
                format!("    {name:<20}{help}\n")
            };
            text.push_str(&line);
        }
        text.push_str("\noptions:\n  -h, --help            show this help message and exit\n");
        let _ = write!(out, "{text}");
        return Err(0);
    }
    if looks_like_option(arg) {
        return Err(refuse(err, format!("unrecognized arguments: {}", argv.join(" "))));
    }
    if !list.contains(&arg.as_str()) {
        let choices: Vec<String> = list.iter().map(|c| thoron_common::python::repr(c)).collect();
        return Err(refuse(
            err,
            format!(
                "argument {dest}: invalid choice: {} (choose from {})",
                thoron_common::python::repr(arg),
                choices.join(", ")
            ),
        ));
    }
    Ok((arg.clone(), &argv[1..]))
}
