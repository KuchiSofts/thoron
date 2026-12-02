// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! Command lines read the way the Python tools' argparse reads them: `--name value` and `--name=value`, a
//! unique start of a name for the whole name, ints and floats as Python reads them, choices, required options,
//! options given more than once (the last counts, or all of them for a list), and the rest of a command line
//! after its first word or `--`. Mistakes end with a usage line, `<prog>: error: ...` and exit code 2.

use crate::py;

/// What an option takes.
#[derive(Clone, Copy, PartialEq)]
pub enum Kind {
    /// A text or a path.
    Text,
    /// An int (`type=int`).
    Int,
    /// A float (`type=float`).
    Float,
    /// No value (`action="store_true"`).
    Flag,
    /// A text, each time it is given (`action="append"`).
    List,
}

/// One option of a command line.
pub struct Opt {
    pub name: &'static str,
    pub kind: Kind,
    pub required: bool,
    pub choices: &'static [&'static str],
    pub help: &'static str,
}

impl Opt {
    pub const fn new(name: &'static str, kind: Kind) -> Opt {
        Opt {
            name,
            kind,
            required: false,
            choices: &[],
            help: "",
        }
    }

    pub const fn required(mut self) -> Opt {
        self.required = true;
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
        if !self.choices.is_empty() {
            return format!("{{{}}}", self.choices.join(","));
        }
        self.name.trim_start_matches('-').to_uppercase().replace('-', "_")
    }

    fn invocation(&self) -> String {
        if self.kind == Kind::Flag {
            self.name.to_string()
        } else {
            format!("{} {}", self.name, self.metavar())
        }
    }
}

/// A command line as read.
#[derive(Debug, Default)]
pub struct Parsed {
    values: Vec<(String, String)>,
    /// What came after the options when the command takes the rest of the line.
    pub rest: Vec<String>,
}

impl Parsed {
    /// The last value given for `name`.
    pub fn text(&self, name: &str) -> Option<&str> {
        self.values
            .iter()
            .rev()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v.as_str())
    }

    /// Every value given for `name`, in order.
    pub fn list(&self, name: &str) -> Vec<String> {
        self.values
            .iter()
            .filter(|(k, _)| k == name)
            .map(|(_, v)| v.clone())
            .collect()
    }

    pub fn flag(&self, name: &str) -> bool {
        self.text(name).is_some()
    }

    /// The int given for `name`, or `default`.
    pub fn int(&self, name: &str, default: i64) -> i64 {
        self.text(name).and_then(py::int).unwrap_or(default)
    }

    /// The float given for `name`, or `default`.
    pub fn float(&self, name: &str, default: f64) -> f64 {
        self.text(name).and_then(float).unwrap_or(default)
    }
}

/// `float(text)` as Python reads it.
pub fn float(text: &str) -> Option<f64> {
    let text = py::strip(text);
    let plain = if text.contains('_') {
        // underscores only between digits
        let b = text.as_bytes();
        let ok = b.iter().enumerate().all(|(i, c)| {
            *c != b'_' || (i > 0 && i + 1 < b.len() && b[i - 1].is_ascii_digit() && b[i + 1].is_ascii_digit())
        });
        if !ok {
            return None;
        }
        text.replace('_', "")
    } else {
        text.to_string()
    };
    let lower = plain.to_ascii_lowercase();
    let word = lower.trim_start_matches(['+', '-']);
    if matches!(word, "inf" | "infinity" | "nan") {
        return plain.parse::<f64>().ok().or(Some(if word == "nan" {
            f64::NAN
        } else if lower.starts_with('-') {
            f64::NEG_INFINITY
        } else {
            f64::INFINITY
        }));
    }
    if word.is_empty()
        || !word
            .bytes()
            .all(|c| c.is_ascii_digit() || matches!(c, b'.' | b'e' | b'+' | b'-'))
    {
        return None;
    }
    plain.parse().ok()
}

/// What reading a command line came to.
pub enum Outcome {
    Parsed(Parsed),
    /// `-h`: the help, for the standard output, exit code 0.
    Help(String),
    /// A mistake: the text for the standard error, exit code 2.
    Error(String),
}

/// The usage line.
pub fn usage(prog: &str, opts: &[Opt], rest: Option<&str>) -> String {
    let mut parts = vec![format!("usage: {prog} [-h]")];
    for opt in opts {
        let invocation = opt.invocation();
        parts.push(if opt.required {
            invocation
        } else {
            format!("[{invocation}]")
        });
    }
    if rest.is_some() {
        parts.push("...".into());
    }
    parts.join(" ")
}

fn wrap(text: &str, width: usize) -> Vec<String> {
    let mut lines = Vec::new();
    let mut line = String::new();
    for word in py::split(text) {
        if !line.is_empty() && line.len() + 1 + word.len() > width {
            lines.push(std::mem::take(&mut line));
        }
        if !line.is_empty() {
            line.push(' ');
        }
        line.push_str(word);
    }
    if !line.is_empty() {
        lines.push(line);
    }
    lines
}

/// The help: usage, the description as it is written, and the options.
pub fn help(prog: &str, description: &str, opts: &[Opt], rest: Option<&str>) -> String {
    const COLUMN: usize = 24;
    const WIDTH: usize = 78;
    let mut out = format!("{}\n\n{}\n", usage(prog, opts, rest), description.trim_end());
    if let Some(rest) = rest {
        out.push_str(&format!("\npositional arguments:\n  {rest}\n"));
    }
    out.push_str("\noptions:\n");
    let mut lines = vec![("-h, --help".to_string(), "show this help message and exit".to_string())];
    lines.extend(opts.iter().map(|o| (o.invocation(), o.help.to_string())));
    for (invocation, text) in lines {
        let wrapped = wrap(&text, WIDTH - COLUMN);
        let head = format!("  {invocation}");
        if wrapped.is_empty() {
            out.push_str(&format!("{head}\n"));
            continue;
        }
        if head.len() + 2 <= COLUMN {
            out.push_str(&format!("{head:<COLUMN$}{}\n", wrapped[0]));
        } else {
            out.push_str(&format!("{head}\n{:COLUMN$}{}\n", "", wrapped[0]));
        }
        for more in &wrapped[1..] {
            out.push_str(&format!("{:COLUMN$}{more}\n", ""));
        }
    }
    out
}

fn looks_negative(text: &str) -> bool {
    text.strip_prefix('-')
        .is_some_and(|n| !n.is_empty() && float(n).is_some())
}

/// `parser.parse_args(args)`. `rest` names the part after the options when the command takes the rest of the
/// line (`nargs=REMAINDER`).
pub fn parse(prog: &str, description: &str, opts: &[Opt], args: &[String], rest: Option<&str>) -> Outcome {
    let error = |text: String| Outcome::Error(format!("{}\n{prog}: error: {text}\n", usage(prog, opts, rest)));
    let mut parsed = Parsed::default();
    let mut unknown = Vec::new();
    let mut i = 0;
    while i < args.len() {
        let arg = &args[i];
        if rest.is_some() && (arg == "--" || !arg.starts_with('-') || looks_negative(arg)) {
            parsed.rest = args[i..].to_vec();
            break;
        }
        if arg == "--" {
            unknown.extend(args[i + 1..].iter().cloned());
            break;
        }
        if arg == "-h" || arg == "--help" {
            return Outcome::Help(help(prog, description, opts, rest));
        }
        if !arg.starts_with("--") || arg.len() < 3 {
            unknown.push(arg.clone());
            i += 1;
            continue;
        }
        let (name, inline) = match arg.split_once('=') {
            Some((name, value)) => (name, Some(value.to_string())),
            None => (arg.as_str(), None),
        };
        let opt = match opts.iter().find(|o| o.name == name) {
            Some(opt) => opt,
            None => {
                let starts: Vec<&Opt> = opts.iter().filter(|o| o.name.starts_with(name)).collect();
                match starts.as_slice() {
                    [opt] => *opt,
                    [] if "--help".starts_with(name) => return Outcome::Help(help(prog, description, opts, rest)),
                    [] => {
                        unknown.push(arg.clone());
                        i += 1;
                        continue;
                    }
                    many => {
                        let names: Vec<&str> = many.iter().map(|o| o.name).collect();
                        return error(format!("ambiguous option: {name} could match {}", names.join(", ")));
                    }
                }
            }
        };
        i += 1;
        if opt.kind == Kind::Flag {
            if let Some(value) = inline {
                return error(format!(
                    "argument {}: ignored explicit argument {}",
                    opt.name,
                    thoron_common::python::repr(&value)
                ));
            }
            parsed.values.push((opt.name.to_string(), String::new()));
            continue;
        }
        let value = match inline {
            Some(value) => value,
            None => match args.get(i) {
                Some(next) if !next.starts_with('-') || looks_negative(next) => {
                    i += 1;
                    next.clone()
                }
                _ => return error(format!("argument {}: expected one argument", opt.name)),
            },
        };
        let shown = thoron_common::python::repr(&value);
        match opt.kind {
            Kind::Int if py::int(&value).is_none() => {
                return error(format!("argument {}: invalid int value: {shown}", opt.name))
            }
            Kind::Float if float(&value).is_none() => {
                return error(format!("argument {}: invalid float value: {shown}", opt.name))
            }
            _ => {}
        }
        if !opt.choices.is_empty() && !opt.choices.contains(&value.as_str()) {
            let choices: Vec<String> = opt.choices.iter().map(|c| thoron_common::python::repr(c)).collect();
            return error(format!(
                "argument {}: invalid choice: {shown} (choose from {})",
                opt.name,
                choices.join(", ")
            ));
        }
        parsed.values.push((opt.name.to_string(), value));
    }
    let missing: Vec<&str> = opts
        .iter()
        .filter(|o| o.required && parsed.text(o.name).is_none())
        .map(|o| o.name)
        .collect();
    if !missing.is_empty() {
        return error(format!("the following arguments are required: {}", missing.join(", ")));
    }
    if !unknown.is_empty() {
        return error(format!("unrecognized arguments: {}", unknown.join(" ")));
    }
    Outcome::Parsed(parsed)
}
