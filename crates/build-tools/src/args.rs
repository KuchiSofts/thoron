// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! Command-line arguments read as Python's argparse read them for the tools these commands replace: options in
//! any order, `--name value` and `--name=value`, a unique beginning of an option's name for the whole name, and
//! argparse's own words and exit status 2 for a mistake.

use std::collections::HashMap;

/// One option or positional argument.
#[derive(Clone)]
pub struct Arg {
    pub name: &'static str,
    /// Takes a value (else it is a flag).
    pub value: bool,
    pub required: bool,
    /// May be given more than once (`action="append"`).
    pub append: bool,
    pub choices: &'static [&'static str],
    /// A positional argument that may be left out (`nargs="?"`).
    pub optional: bool,
    pub metavar: Option<&'static str>,
    pub help: &'static str,
}

impl Arg {
    pub const fn opt(name: &'static str) -> Arg {
        Arg {
            name,
            value: true,
            required: false,
            append: false,
            choices: &[],
            optional: false,
            metavar: None,
            help: "",
        }
    }

    pub const fn required(name: &'static str) -> Arg {
        Arg {
            required: true,
            ..Arg::opt(name)
        }
    }

    pub const fn flag(name: &'static str) -> Arg {
        Arg {
            value: false,
            ..Arg::opt(name)
        }
    }

    pub const fn append(name: &'static str) -> Arg {
        Arg {
            append: true,
            ..Arg::opt(name)
        }
    }

    pub const fn positional(name: &'static str) -> Arg {
        Arg {
            required: true,
            ..Arg::opt(name)
        }
    }

    pub const fn choices(self, choices: &'static [&'static str]) -> Arg {
        Arg { choices, ..self }
    }

    pub const fn maybe(self) -> Arg {
        Arg {
            optional: true,
            required: false,
            ..self
        }
    }

    pub const fn metavar(self, metavar: &'static str) -> Arg {
        Arg {
            metavar: Some(metavar),
            ..self
        }
    }

    pub const fn help(self, help: &'static str) -> Arg {
        Arg { help, ..self }
    }

    fn is_option(&self) -> bool {
        self.name.starts_with('-')
    }

    fn dest(&self) -> String {
        self.name.trim_start_matches('-').replace('-', "_")
    }

    fn shown_value(&self) -> String {
        if !self.choices.is_empty() {
            return format!("{{{}}}", self.choices.join(","));
        }
        match self.metavar {
            Some(m) => m.to_string(),
            None if self.is_option() => self.dest().to_uppercase(),
            None => self.dest(),
        }
    }

    fn usage(&self) -> String {
        let body = if !self.is_option() {
            self.shown_value()
        } else if self.value {
            format!("{} {}", self.name, self.shown_value())
        } else {
            self.name.to_string()
        };
        if self.required || (!self.is_option() && !self.optional) {
            body
        } else {
            format!("[{body}]")
        }
    }
}

/// What was given.
#[derive(Default, Debug)]
pub struct Given {
    values: HashMap<&'static str, Vec<String>>,
    flags: Vec<&'static str>,
}

impl Given {
    pub fn get(&self, name: &str) -> Option<&str> {
        self.values.get(name).and_then(|v| v.last()).map(String::as_str)
    }

    pub fn all(&self, name: &str) -> Vec<String> {
        self.values.get(name).cloned().unwrap_or_default()
    }

    pub fn flag(&self, name: &str) -> bool {
        self.flags.contains(&name)
    }
}

/// The end of reading the arguments without a result: help printed (exit 0) or a mistake (exit 2).
#[derive(Debug, PartialEq)]
pub enum Stop {
    Help(String),
    Error(String),
}

impl Stop {
    /// Prints what argparse prints and gives its exit status.
    pub fn finish(self) -> u8 {
        match self {
            Stop::Help(text) => {
                println!("{text}");
                0
            }
            Stop::Error(text) => {
                eprintln!("{text}");
                2
            }
        }
    }
}

/// A parser for one command: its name as shown (`thoron-build patch-edit push`) and its arguments.
pub struct Parser {
    pub prog: String,
    pub args: Vec<Arg>,
    pub description: &'static str,
    /// The names of the subcommands, when the command has them (shown in the usage line).
    pub commands: &'static [&'static str],
}

impl Parser {
    pub fn new(prog: &str, description: &'static str, args: Vec<Arg>) -> Parser {
        Parser {
            prog: prog.to_string(),
            args,
            description,
            commands: &[],
        }
    }

    pub fn usage(&self) -> String {
        let mut parts = vec![format!("usage: {} [-h]", self.prog)];
        for arg in self.args.iter().filter(|a| a.is_option()) {
            parts.push(arg.usage());
        }
        for arg in self.args.iter().filter(|a| !a.is_option()) {
            parts.push(arg.usage());
        }
        if !self.commands.is_empty() {
            parts.push(format!("{{{}}} ...", self.commands.join(",")));
        }
        parts.join(" ")
    }

    pub fn help(&self) -> String {
        let mut text = format!("{}\n\n{}\n", self.usage(), self.description.trim_end());
        let positionals: Vec<&Arg> = self.args.iter().filter(|a| !a.is_option()).collect();
        if !positionals.is_empty() || !self.commands.is_empty() {
            text.push_str("\npositional arguments:\n");
            if !self.commands.is_empty() {
                text.push_str(&format!("  {{{}}}\n", self.commands.join(",")));
            }
            for arg in positionals {
                text.push_str(&format!("  {}{}\n", arg.shown_value(), spaced(arg.help)));
            }
        }
        text.push_str("\noptions:\n  -h, --help            show this help message and exit\n");
        for arg in self.args.iter().filter(|a| a.is_option()) {
            let shown = if arg.value {
                format!("{} {}", arg.name, arg.shown_value())
            } else {
                arg.name.to_string()
            };
            text.push_str(&format!("  {shown}{}\n", spaced(arg.help)));
        }
        text.trim_end().to_string()
    }

    pub fn error(&self, message: &str) -> Stop {
        Stop::Error(format!("{}\n{}: error: {message}", self.usage(), self.prog))
    }

    fn find_option(&self, name: &str) -> Result<&Arg, Stop> {
        if let Some(arg) = self.args.iter().find(|a| a.is_option() && a.name == name) {
            return Ok(arg);
        }
        let candidates: Vec<&Arg> = self
            .args
            .iter()
            .filter(|a| a.is_option() && name.starts_with("--") && a.name.starts_with(name))
            .collect();
        match candidates.len() {
            1 => Ok(candidates[0]),
            0 => Err(self.error(&format!("unrecognized arguments: {name}"))),
            _ => {
                let names: Vec<&str> = candidates.iter().map(|a| a.name).collect();
                Err(self.error(&format!("ambiguous option: {name} could match {}", names.join(", "))))
            }
        }
    }

    fn check_choice(&self, arg: &Arg, value: &str) -> Result<(), Stop> {
        if arg.choices.is_empty() || arg.choices.contains(&value) {
            return Ok(());
        }
        let shown: Vec<String> = arg.choices.iter().map(|c| format!("'{c}'")).collect();
        let what = if arg.is_option() {
            arg.name.to_string()
        } else {
            arg.dest()
        };
        Err(self.error(&format!(
            "argument {what}: invalid choice: '{value}' (choose from {})",
            shown.join(", ")
        )))
    }

    /// Reads `argv` (the arguments after the command's name).
    pub fn parse(&self, argv: &[String]) -> Result<Given, Stop> {
        let mut given = Given::default();
        let mut positionals: Vec<String> = Vec::new();
        let mut unknown: Vec<String> = Vec::new();
        let mut i = 0;
        let mut only_positional = false;
        while i < argv.len() {
            let text = &argv[i];
            i += 1;
            if only_positional || !looks_like_option(text) {
                positionals.push(text.clone());
                continue;
            }
            if text == "--" {
                only_positional = true;
                continue;
            }
            if text == "-h" || text == "--help" {
                return Err(Stop::Help(self.help()));
            }
            let (name, inline) = match text.split_once('=') {
                Some((n, v)) if n.starts_with("--") => (n.to_string(), Some(v.to_string())),
                _ => (text.clone(), None),
            };
            let arg = match self.find_option(&name) {
                Ok(arg) => arg,
                Err(Stop::Error(e)) if e.contains("ambiguous option") => return Err(Stop::Error(e)),
                Err(_) => {
                    unknown.push(text.clone());
                    continue;
                }
            };
            if !arg.value {
                if let Some(extra) = inline {
                    return Err(self.error(&format!("argument {}: ignored explicit argument '{extra}'", arg.name)));
                }
                if !given.flags.contains(&arg.name) {
                    given.flags.push(arg.name);
                }
                continue;
            }
            let value = match inline {
                Some(v) => v,
                None => match argv.get(i) {
                    Some(v) if !looks_like_option(v) => {
                        i += 1;
                        v.clone()
                    }
                    _ => return Err(self.error(&format!("argument {}: expected one argument", arg.name))),
                },
            };
            self.check_choice(arg, &value)?;
            let slot = given.values.entry(arg.name).or_default();
            if !arg.append {
                slot.clear();
            }
            slot.push(value);
        }
        let mut rest = positionals.into_iter();
        let mut missing = Vec::new();
        for arg in self.args.iter().filter(|a| !a.is_option()) {
            match rest.next() {
                Some(value) => {
                    self.check_choice(arg, &value)?;
                    given.values.entry(arg.name).or_default().push(value);
                }
                None if !arg.optional => missing.push(arg.dest()),
                None => {}
            }
        }
        unknown.extend(rest);
        for arg in self.args.iter().filter(|a| a.is_option() && a.required) {
            if !given.values.contains_key(arg.name) {
                missing.push(arg.name.to_string());
            }
        }
        if !missing.is_empty() {
            return Err(self.error(&format!("the following arguments are required: {}", missing.join(", "))));
        }
        if !unknown.is_empty() {
            return Err(self.error(&format!("unrecognized arguments: {}", unknown.join(" "))));
        }
        Ok(given)
    }
}

fn spaced(help: &str) -> String {
    if help.is_empty() {
        String::new()
    } else {
        format!("  {help}")
    }
}

/// Whether argparse takes an argument for an option: it starts with "-" and is not a negative number.
fn looks_like_option(text: &str) -> bool {
    if !text.starts_with('-') || text == "-" {
        return false;
    }
    let number = &text[1..];
    !(number.parse::<f64>().is_ok() && number.chars().next().is_some_and(|c| c.is_ascii_digit() || c == '.'))
}

/// Reads the first argument as a subcommand of the parser's commands (argparse's `dest` names it in errors).
pub fn subcommand<'a>(parser: &Parser, dest: &str, argv: &'a [String]) -> Result<(&'static str, &'a [String]), Stop> {
    let first = argv.iter().position(|a| !looks_like_option(a));
    let before = &argv[..first.unwrap_or(argv.len())];
    if before.iter().any(|a| a == "-h" || a == "--help") {
        return Err(Stop::Help(parser.help()));
    }
    let Some(first) = first else {
        return Err(parser.error(&format!("the following arguments are required: {dest}")));
    };
    if first > 0 {
        return Err(parser.error(&format!("unrecognized arguments: {}", before.join(" "))));
    }
    let name = argv[first].as_str();
    match parser.commands.iter().find(|c| **c == name) {
        Some(found) => Ok((found, &argv[first + 1..])),
        None => {
            let shown: Vec<String> = parser.commands.iter().map(|c| format!("'{c}'")).collect();
            Err(parser.error(&format!(
                "argument {dest}: invalid choice: '{name}' (choose from {})",
                shown.join(", ")
            )))
        }
    }
}
