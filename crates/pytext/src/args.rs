// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! Options read as argparse reads them: `--name value` and `--name=value`, a name shortened as long as it stays
//! unique, the last of a repeated option counts, a value may be a negative number, and `-h` or `--help` asks for
//! the help text.

/// What an option takes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// Nothing (`action="store_true"`).
    Flag,
    /// One value.
    Value,
    /// One value or more (`nargs="+"`).
    Values,
}

/// One option of a program: its name with the dashes, and what it takes.
#[derive(Debug, Clone, Copy)]
pub struct Spec {
    pub name: &'static str,
    pub kind: Kind,
}

impl Spec {
    pub const fn flag(name: &'static str) -> Spec {
        Spec { name, kind: Kind::Flag }
    }

    pub const fn value(name: &'static str) -> Spec {
        Spec {
            name,
            kind: Kind::Value,
        }
    }

    pub const fn values(name: &'static str) -> Spec {
        Spec {
            name,
            kind: Kind::Values,
        }
    }
}

/// Why the options were not read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ArgError {
    /// `-h` or `--help` was given.
    Help,
    /// What was wrong, in argparse's words.
    Usage(String),
}

/// The options given.
#[derive(Debug, Default, Clone)]
pub struct Options {
    given: Vec<(&'static str, Vec<String>)>,
}

impl Options {
    fn last(&self, name: &str) -> Option<&Vec<String>> {
        self.given.iter().rev().find(|(n, _)| *n == name).map(|(_, v)| v)
    }

    /// Whether the flag was given.
    pub fn flag(&self, name: &str) -> bool {
        self.last(name).is_some()
    }

    /// The value of the option, the last one when it was given more than once.
    pub fn value(&self, name: &str) -> Option<&str> {
        self.last(name).and_then(|v| v.first()).map(String::as_str)
    }

    /// The values of an option that takes several.
    pub fn values(&self, name: &str) -> Option<&[String]> {
        self.last(name).map(Vec::as_slice)
    }

    /// The value of an option that must be given, or argparse's refusal.
    pub fn required(&self, name: &str) -> Result<&str, ArgError> {
        self.value(name)
            .ok_or_else(|| ArgError::Usage(format!("the following arguments are required: {name}")))
    }
}

/// Whether argparse takes `arg` as a value rather than an option: it does not start with `-`, is `-` alone, is a
/// negative number, or holds a space.
fn is_value(arg: &str) -> bool {
    if !arg.starts_with('-') || arg.len() == 1 || arg.contains(' ') {
        return true;
    }
    let rest = &arg[1..];
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    match rest.split_once('.') {
        None => digits(rest),
        Some((whole, part)) => (whole.is_empty() || digits(whole)) && digits(part),
    }
}

fn find<'s>(name: &str, specs: &'s [Spec]) -> Result<Option<&'s Spec>, ArgError> {
    if name == "--help" || name == "-h" {
        return Err(ArgError::Help);
    }
    if let Some(spec) = specs.iter().find(|s| s.name == name) {
        return Ok(Some(spec));
    }
    if !name.starts_with("--") {
        return Ok(None);
    }
    let mut matches: Vec<&str> = specs.iter().map(|s| s.name).filter(|n| n.starts_with(name)).collect();
    if "--help".starts_with(name) {
        matches.push("--help");
    }
    match matches.as_slice() {
        [] => Ok(None),
        ["--help"] => Err(ArgError::Help),
        [one] => Ok(specs.iter().find(|s| s.name == *one)),
        many => Err(ArgError::Usage(format!(
            "ambiguous option: {name} could match {}",
            many.join(", ")
        ))),
    }
}

/// The options in `args` (the program's arguments without its name), as argparse reads them.
pub fn parse(args: &[String], specs: &[Spec]) -> Result<Options, ArgError> {
    if args.iter().any(|a| a == "-h" || a == "--help") {
        return Err(ArgError::Help);
    }
    let mut options = Options::default();
    let mut i = 0;
    while i < args.len() {
        let arg = &args[i];
        i += 1;
        if is_value(arg) || arg == "--" {
            return Err(ArgError::Usage(format!(
                "unrecognized arguments: {}",
                args[i - 1..].join(" ")
            )));
        }
        let (name, inline) = match arg.split_once('=') {
            Some((name, value)) if arg.starts_with("--") => (name, Some(value.to_string())),
            _ => (arg.as_str(), None),
        };
        let Some(spec) = find(name, specs)? else {
            return Err(ArgError::Usage(format!("unrecognized arguments: {arg}")));
        };
        let values = match (spec.kind, inline) {
            (Kind::Flag, Some(value)) => {
                return Err(ArgError::Usage(format!(
                    "argument {}: ignored explicit argument '{value}'",
                    spec.name
                )))
            }
            (Kind::Flag, None) => Vec::new(),
            (_, Some(value)) => vec![value],
            (Kind::Value, None) => match args.get(i) {
                Some(next) if is_value(next) => {
                    i += 1;
                    vec![next.clone()]
                }
                _ => {
                    return Err(ArgError::Usage(format!(
                        "argument {}: expected one argument",
                        spec.name
                    )))
                }
            },
            (Kind::Values, None) => {
                let start = i;
                while i < args.len() && is_value(&args[i]) {
                    i += 1;
                }
                if i == start {
                    return Err(ArgError::Usage(format!(
                        "argument {}: expected at least one argument",
                        spec.name
                    )));
                }
                args[start..i].to_vec()
            }
        };
        options.given.push((spec.name, values));
    }
    Ok(options)
}
