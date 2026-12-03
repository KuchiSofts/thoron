// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! Command lines read as Python's argparse read the tools' ones: `--name value` or `--name=value`, a long name
//! shortened as long as it stays unique, options and positionals in any order, `--` before positionals that start
//! with `-`, and a negative number taken as a value.

use std::collections::HashMap;

/// What an option takes.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Takes {
    /// One value; given twice, the last counts.
    Value,
    /// One value each time it is given; every one counts.
    Every,
    /// Nothing: it is there or not.
    Flag,
}

/// An option of a command line.
#[derive(Clone, Copy)]
pub struct Opt {
    pub name: &'static str,
    pub takes: Takes,
}

pub const fn value(name: &'static str) -> Opt {
    Opt {
        name,
        takes: Takes::Value,
    }
}

pub const fn every(name: &'static str) -> Opt {
    Opt {
        name,
        takes: Takes::Every,
    }
}

pub const fn flag(name: &'static str) -> Opt {
    Opt {
        name,
        takes: Takes::Flag,
    }
}

/// Why a command line was not read.
#[derive(Debug, PartialEq, Eq)]
pub enum ArgError {
    /// `-h` or `--help`.
    Help,
    /// argparse's message (it exits with 2).
    Usage(String),
}

/// A command line as read.
#[derive(Default, Debug)]
pub struct Parsed {
    values: HashMap<&'static str, Vec<String>>,
    pub positionals: Vec<String>,
}

impl Parsed {
    /// The last value of an option.
    pub fn get(&self, name: &str) -> Option<&str> {
        self.values.get(name).and_then(|v| v.last()).map(String::as_str)
    }

    /// Every value of an option, in order.
    pub fn every(&self, name: &str) -> Vec<String> {
        self.values.get(name).cloned().unwrap_or_default()
    }

    /// Whether the option was given.
    pub fn has(&self, name: &str) -> bool {
        self.values.contains_key(name)
    }
}

fn negative_number(arg: &str) -> bool {
    let rest = arg.strip_prefix('-').unwrap_or("");
    !rest.is_empty()
        && rest.bytes().all(|c| c.is_ascii_digit() || c == b'.')
        && rest.bytes().filter(|c| *c == b'.').count() <= 1
        && rest.bytes().any(|c| c.is_ascii_digit())
}

/// Reads `args` against `options`; `positionals` names the positionals wanted, in order.
pub fn parse(args: &[String], options: &[Opt], positionals: &[&str]) -> Result<Parsed, ArgError> {
    let mut out = Parsed::default();
    let mut unknown: Vec<(usize, String)> = Vec::new();
    let mut places: Vec<usize> = Vec::new();
    let mut i = 0;
    let mut only_positionals = false;
    while i < args.len() {
        let arg = &args[i];
        i += 1;
        if only_positionals || !arg.starts_with('-') || arg == "-" || negative_number(arg) {
            out.positionals.push(arg.clone());
            places.push(i - 1);
            continue;
        }
        if arg == "--" {
            only_positionals = true;
            continue;
        }
        if arg == "-h" || arg == "--help" {
            return Err(ArgError::Help);
        }
        if !arg.starts_with("--") {
            unknown.push((i - 1, arg.clone()));
            continue;
        }
        let (name, inline) = match arg.split_once('=') {
            Some((name, value)) => (name, Some(value.to_string())),
            None => (arg.as_str(), None),
        };
        let found: Vec<&Opt> = match options.iter().find(|o| o.name == name) {
            Some(exact) => vec![exact],
            None => options.iter().filter(|o| o.name.starts_with(name)).collect(),
        };
        let option = match found.as_slice() {
            [one] => *one,
            [] => {
                unknown.push((i - 1, arg.clone()));
                continue;
            }
            many => {
                let names: Vec<&str> = many.iter().map(|o| o.name).collect();
                return Err(ArgError::Usage(format!(
                    "ambiguous option: {name} could match {}",
                    names.join(", ")
                )));
            }
        };
        if option.takes == Takes::Flag {
            if let Some(value) = inline {
                return Err(ArgError::Usage(format!(
                    "argument {}: ignored explicit argument '{value}'",
                    option.name
                )));
            }
            out.values.entry(option.name).or_default().push(String::new());
            continue;
        }
        let value = match inline {
            Some(value) => value,
            None => match args.get(i) {
                Some(next) if !next.starts_with('-') || next == "-" || negative_number(next) => {
                    i += 1;
                    next.clone()
                }
                _ => {
                    return Err(ArgError::Usage(format!(
                        "argument {}: expected one argument",
                        option.name
                    )));
                }
            },
        };
        out.values.entry(option.name).or_default().push(value);
    }
    if out.positionals.len() < positionals.len() {
        let missing = &positionals[out.positionals.len()..];
        return Err(ArgError::Usage(format!(
            "the following arguments are required: {}",
            missing.join(", ")
        )));
    }
    let extra = out.positionals.drain(positionals.len()..);
    unknown.extend(places[positionals.len()..].iter().copied().zip(extra));
    unknown.sort();
    if !unknown.is_empty() {
        let listed: Vec<String> = unknown.into_iter().map(|(_, arg)| arg).collect();
        return Err(ArgError::Usage(format!("unrecognized arguments: {}", listed.join(" "))));
    }
    Ok(out)
}

/// The options that must be there: argparse's message for those that are not.
pub fn require(parsed: &Parsed, names: &[&str]) -> Result<(), ArgError> {
    let missing: Vec<&str> = names.iter().copied().filter(|n| !parsed.has(n)).collect();
    if missing.is_empty() {
        Ok(())
    } else {
        Err(ArgError::Usage(format!(
            "the following arguments are required: {}",
            missing.join(", ")
        )))
    }
}

/// One of `names` and only one (a required mutually exclusive group).
pub fn one_of(parsed: &Parsed, names: &[&str]) -> Result<(), ArgError> {
    let given: Vec<&str> = names.iter().copied().filter(|n| parsed.has(n)).collect();
    match given.as_slice() {
        [_] => Ok(()),
        [] => Err(ArgError::Usage(format!(
            "one of the arguments {} is required",
            names.join(" ")
        ))),
        [first, second, ..] => Err(ArgError::Usage(format!(
            "argument {second}: not allowed with argument {first}"
        ))),
    }
}

/// A value that must be one of `choices`.
pub fn choice(parsed: &Parsed, name: &str, choices: &[&str]) -> Result<(), ArgError> {
    match parsed.get(name) {
        Some(value) if !choices.contains(&value) => {
            let listed: Vec<String> = choices.iter().map(|c| format!("'{c}'")).collect();
            Err(ArgError::Usage(format!(
                "argument {name}: invalid choice: '{value}' (choose from {})",
                listed.join(", ")
            )))
        }
        _ => Ok(()),
    }
}

/// A whole number, as argparse's `type=int` reads it.
pub fn int(parsed: &Parsed, name: &str, default: i64) -> Result<i64, ArgError> {
    match parsed.get(name) {
        None => Ok(default),
        Some(text) => {
            let plain: String = text.trim().replace('_', "");
            plain
                .parse::<i64>()
                .map_err(|_| ArgError::Usage(format!("argument {name}: invalid int value: '{text}'")))
        }
    }
}

/// A number with a fraction, as argparse's `type=float` reads it.
pub fn float(parsed: &Parsed, name: &str, default: f64) -> Result<f64, ArgError> {
    match parsed.get(name) {
        None => Ok(default),
        Some(text) => text
            .trim()
            .parse::<f64>()
            .map_err(|_| ArgError::Usage(format!("argument {name}: invalid float value: '{text}'"))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn strings(args: &[&str]) -> Vec<String> {
        args.iter().map(|a| a.to_string()).collect()
    }

    #[test]
    fn as_argparse_reads_them() {
        let options = [
            value("--public-key"),
            value("--previous"),
            flag("--first"),
            every("--host"),
        ];
        let parsed = parse(
            &strings(&["update.json", "--pub=abc", "--host", "a.b", "--host", "c.d", "--first"]),
            &options,
            &["manifest"],
        )
        .unwrap();
        assert_eq!(parsed.get("--public-key"), Some("abc"));
        assert_eq!(parsed.every("--host"), ["a.b", "c.d"]);
        assert!(parsed.has("--first"));
        assert_eq!(parsed.positionals, ["update.json"]);
        assert_eq!(
            parse(&strings(&["x", "--p", "v"]), &options, &["manifest"]).unwrap_err(),
            ArgError::Usage("ambiguous option: --p could match --public-key, --previous".into())
        );
        assert_eq!(
            parse(&strings(&["--public-key"]), &options, &[]).unwrap_err(),
            ArgError::Usage("argument --public-key: expected one argument".into())
        );
        assert_eq!(
            parse(&strings(&[]), &options, &["manifest"]).unwrap_err(),
            ArgError::Usage("the following arguments are required: manifest".into())
        );
        assert_eq!(
            parse(&strings(&["a", "b", "--x"]), &options, &["manifest"]).unwrap_err(),
            ArgError::Usage("unrecognized arguments: b --x".into())
        );
        let negative = parse(&strings(&["--previous", "-5", "m"]), &options, &["manifest"]).unwrap();
        assert_eq!(negative.get("--previous"), Some("-5"));
        assert_eq!(parse(&strings(&["-h"]), &options, &[]).unwrap_err(), ArgError::Help);
    }
}
