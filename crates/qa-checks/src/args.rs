// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! Command lines read the way the Python checks' `argparse` read them: `--name value` and `--name=value`, a long
//! option shortened as long as it stays unique, the last of a repeated option counts, `-h`/`--help` prints the
//! usage, the check's description and its options, and a wrong command line prints the usage and argparse's
//! words (`the following arguments are required: --work`) to stderr, with exit status 2.

use crate::py::repr;
use std::collections::HashMap;

/// What a value must be.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Text,
    Float,
    Int,
}

/// An option (`--name VALUE`) or a positional argument (a name without dashes).
#[derive(Clone, Debug)]
pub struct Arg {
    pub name: &'static str,
    pub required: bool,
    pub help: &'static str,
    pub kind: Kind,
}

/// An option that must be given.
pub const fn required(name: &'static str, help: &'static str) -> Arg {
    Arg {
        name,
        required: true,
        help,
        kind: Kind::Text,
    }
}

/// An option that may be left out.
pub const fn optional(name: &'static str, help: &'static str) -> Arg {
    Arg {
        name,
        required: false,
        help,
        kind: Kind::Text,
    }
}

/// A positional argument.
pub const fn positional(name: &'static str) -> Arg {
    Arg {
        name,
        required: true,
        help: "",
        kind: Kind::Text,
    }
}

impl Arg {
    pub const fn float(mut self) -> Arg {
        self.kind = Kind::Float;
        self
    }

    pub const fn int(mut self) -> Arg {
        self.kind = Kind::Int;
        self
    }

    fn is_option(&self) -> bool {
        self.name.starts_with('-')
    }

    /// The name the value is kept under: `--browser-dir` keeps it as `browser_dir`.
    fn dest(&self) -> String {
        self.name.trim_start_matches('-').replace('-', "_")
    }

    fn metavar(&self) -> String {
        if self.is_option() {
            self.dest().to_uppercase()
        } else {
            self.dest()
        }
    }
}

/// A program's command line: its arguments, or its subcommands (each a parser of its own).
pub struct Parser {
    pub prog: String,
    pub description: &'static str,
    pub args: Vec<Arg>,
    /// (name, parser) of each subcommand; `sub_dest` names it in errors.
    pub subcommands: Vec<(&'static str, Parser)>,
    pub sub_dest: &'static str,
}

/// The values given, by the names they are kept under (`browser_dir`), and the subcommand.
#[derive(Debug, Default, Clone)]
pub struct Parsed {
    pub values: HashMap<String, String>,
    pub command: Option<String>,
}

impl Parsed {
    pub fn get(&self, dest: &str) -> Option<&str> {
        self.values.get(dest).map(String::as_str)
    }

    /// A float value as Python's `float()` read it (it was checked when the command line was read).
    pub fn float(&self, dest: &str) -> Option<f64> {
        self.get(dest).and_then(parse_float)
    }

    pub fn int(&self, dest: &str) -> Option<i64> {
        self.get(dest).and_then(parse_int)
    }
}

/// How a program stops before it runs: help asked for (status 0, on stdout) or a wrong command line (status 2, on
/// stderr).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Exit {
    pub code: u8,
    pub stdout: String,
    pub stderr: String,
}

const HELP: [&str; 2] = ["-h", "--help"];

impl Parser {
    pub fn new(prog: &str, description: &'static str, args: Vec<Arg>) -> Parser {
        Parser {
            prog: prog.to_string(),
            description,
            args,
            subcommands: Vec::new(),
            sub_dest: "",
        }
    }

    pub fn with_subcommands(prog: &str, description: &'static str, dest: &'static str) -> Parser {
        Parser {
            prog: prog.to_string(),
            description,
            args: Vec::new(),
            subcommands: Vec::new(),
            sub_dest: dest,
        }
    }

    /// Adds a subcommand, whose usage is `prog name ...`.
    pub fn subcommand(mut self, name: &'static str, args: Vec<Arg>) -> Parser {
        let prog = format!("{} {name}", self.prog);
        self.subcommands.push((name, Parser::new(&prog, "", args)));
        self
    }

    fn options(&self) -> impl Iterator<Item = &Arg> {
        self.args.iter().filter(|a| a.is_option())
    }

    fn positionals(&self) -> impl Iterator<Item = &Arg> {
        self.args.iter().filter(|a| !a.is_option())
    }

    /// Every option string: `-h`, `--help`, then the options in their order.
    fn option_strings(&self) -> Vec<&'static str> {
        let mut out = HELP.to_vec();
        out.extend(self.options().map(|a| a.name));
        out
    }

    fn error(&self, message: &str) -> Exit {
        Exit {
            code: 2,
            stdout: String::new(),
            stderr: format!("{}{}: error: {message}\n", self.usage(), self.prog),
        }
    }

    /// The option an argument names: exactly, or by a unique beginning of a long option. Err: the argparse error
    /// for an ambiguous one. Ok(None): not an option.
    fn find(&self, arg: &str) -> Result<Option<(&'static str, Option<String>)>, String> {
        let strings = self.option_strings();
        if !arg.starts_with('-') || arg.is_empty() {
            return Ok(None);
        }
        if let Some(found) = strings.iter().find(|s| **s == arg) {
            return Ok(Some((found, None)));
        }
        if arg.len() == 1 {
            return Ok(None);
        }
        if let Some((name, value)) = arg.split_once('=') {
            if let Some(found) = strings.iter().find(|s| **s == name) {
                return Ok(Some((found, Some(value.to_string()))));
            }
        }
        let (prefix, value) = match arg.split_once('=') {
            Some((name, value)) if arg.starts_with("--") => (name, Some(value.to_string())),
            _ => (arg, None),
        };
        let matches: Vec<&'static str> = if arg.starts_with("--") {
            strings.iter().copied().filter(|s| s.starts_with(prefix)).collect()
        } else {
            // a single dash: "-hx" is -h with the value x
            strings
                .iter()
                .copied()
                .filter(|s| *s == &arg[..2.min(arg.len())])
                .collect()
        };
        if matches.len() > 1 {
            return Err(format!("ambiguous option: {arg} could match {}", matches.join(", ")));
        }
        if let Some(found) = matches.first() {
            let value = if arg.starts_with("--") {
                value
            } else {
                Some(arg[2..].to_string())
            };
            return Ok(Some((found, value)));
        }
        Ok(None)
    }

    /// Whether an argument reads as an option ("O" to argparse) rather than a value.
    fn looks_like_option(&self, arg: &str) -> Result<bool, String> {
        if !arg.starts_with('-') || arg.len() < 2 {
            return Ok(false);
        }
        if self.find(arg)?.is_some() {
            return Ok(true);
        }
        if negative_number(arg) || arg.contains(' ') {
            return Ok(false);
        }
        Ok(true)
    }

    /// Reads `argv` (without the program's name).
    pub fn parse(&self, argv: &[String]) -> Result<Parsed, Exit> {
        let (parsed, extras) = self.parse_known(argv)?;
        if !extras.is_empty() {
            return Err(self.error(&format!("unrecognized arguments: {}", extras.join(" "))));
        }
        Ok(parsed)
    }

    fn parse_known(&self, argv: &[String]) -> Result<(Parsed, Vec<String>), Exit> {
        // what each argument is, decided first: an ambiguous option stops here
        let mut option_like = Vec::with_capacity(argv.len());
        let mut after_dashes = false;
        for arg in argv {
            if after_dashes {
                option_like.push(false);
                continue;
            }
            if arg == "--" {
                after_dashes = true;
                option_like.push(false);
                continue;
            }
            option_like.push(self.looks_like_option(arg).map_err(|e| self.error(&e))?);
        }
        let mut parsed = Parsed::default();
        let mut seen: Vec<&str> = Vec::new();
        let mut extras = Vec::new();
        let mut loose: Vec<String> = Vec::new();
        let mut dashes_seen = false;
        let mut i = 0;
        while i < argv.len() {
            let arg = &argv[i];
            if arg == "--" && !dashes_seen {
                dashes_seen = true;
                i += 1;
                continue;
            }
            if !option_like[i] {
                if !self.subcommands.is_empty() {
                    return self.dispatch(arg, &argv[i + 1..], parsed, extras);
                }
                // a positional while one is still to be filled; else left over, in its place
                if loose.len() < self.positionals().count() {
                    loose.push(arg.clone());
                } else {
                    extras.push(arg.clone());
                }
                i += 1;
                continue;
            }
            let Some((name, inline)) = self.find(arg).map_err(|e| self.error(&e))? else {
                extras.push(arg.clone());
                i += 1;
                continue;
            };
            if HELP.contains(&name) {
                if let Some(value) = inline {
                    return Err(self.error(&format!(
                        "argument -h/--help: ignored explicit argument {}",
                        repr(&value)
                    )));
                }
                return Err(Exit {
                    code: 0,
                    stdout: self.help(),
                    stderr: String::new(),
                });
            }
            let Some(arg_spec) = self.args.iter().find(|a| a.name == name) else {
                extras.push(arg.clone());
                i += 1;
                continue;
            };
            let value = match inline {
                Some(value) => value,
                None => {
                    if i + 1 >= argv.len() || option_like[i + 1] {
                        return Err(self.error(&format!("argument {name}: expected one argument")));
                    }
                    i += 1;
                    argv[i].clone()
                }
            };
            self.check(arg_spec, &value)?;
            parsed.values.insert(arg_spec.dest(), value);
            seen.push(name);
            i += 1;
        }
        if !self.subcommands.is_empty() {
            return Err(self.error(&format!("the following arguments are required: {}", self.sub_dest)));
        }
        // positionals in their order; what is left over is unrecognized
        let mut loose = loose.into_iter();
        let mut missing = Vec::new();
        for spec in &self.args {
            if spec.is_option() {
                if spec.required && !seen.contains(&spec.name) {
                    missing.push(spec.name.to_string());
                }
                continue;
            }
            match loose.next() {
                Some(value) => {
                    self.check(spec, &value)?;
                    parsed.values.insert(spec.dest(), value);
                }
                None => missing.push(spec.dest()),
            }
        }
        if !missing.is_empty() {
            return Err(self.error(&format!("the following arguments are required: {}", missing.join(", "))));
        }
        extras.extend(loose);
        Ok((parsed, extras))
    }

    fn dispatch(
        &self,
        name: &str,
        rest: &[String],
        mut parsed: Parsed,
        mut extras: Vec<String>,
    ) -> Result<(Parsed, Vec<String>), Exit> {
        let Some((command, sub)) = self.subcommands.iter().find(|(n, _)| *n == name) else {
            let choices: Vec<&str> = self.subcommands.iter().map(|(n, _)| *n).collect();
            return Err(self.error(&format!(
                "argument {}: invalid choice: {} (choose from {})",
                self.sub_dest,
                repr(name),
                choices.join(", ")
            )));
        };
        let (inner, more) = sub.parse_known(rest)?;
        parsed.values.extend(inner.values);
        parsed.command = Some(command.to_string());
        extras.extend(more);
        Ok((parsed, extras))
    }

    fn check(&self, spec: &Arg, value: &str) -> Result<(), Exit> {
        let ok = match spec.kind {
            Kind::Text => true,
            Kind::Float => parse_float(value).is_some(),
            Kind::Int => parse_int(value).is_some(),
        };
        if ok {
            return Ok(());
        }
        let kind = if spec.kind == Kind::Float { "float" } else { "int" };
        let name = if spec.is_option() {
            spec.name.to_string()
        } else {
            spec.dest()
        };
        Err(self.error(&format!("argument {name}: invalid {kind} value: {}", repr(value))))
    }

    /// The words the usage line is wrapped by, as argparse splits it: `[-h]`, `--work` and `WORK` (a required
    /// option is two words), `[--csv CSV]`, `user_data`, `{snapshot,compare}` and `...`.
    fn usage_parts(&self) -> (Vec<String>, Vec<String>) {
        let mut options = vec!["[-h]".to_string()];
        for a in self.options() {
            if a.required {
                options.extend([a.name.to_string(), a.metavar()]);
            } else {
                options.push(format!("[{} {}]", a.name, a.metavar()));
            }
        }
        let mut positionals: Vec<String> = self.positionals().map(Arg::metavar).collect();
        if !self.subcommands.is_empty() {
            positionals.extend([self.choices(), "...".to_string()]);
        }
        (options, positionals)
    }

    fn choices(&self) -> String {
        let names: Vec<&str> = self.subcommands.iter().map(|(n, _)| *n).collect();
        format!("{{{}}}", names.join(","))
    }

    /// "usage: ...\n", wrapped as argparse wraps it.
    pub fn usage(&self) -> String {
        let width = text_width();
        let (options, positionals) = self.usage_parts();
        let all: Vec<String> = options.iter().chain(&positionals).cloned().collect();
        let line = format!("{} {}", self.prog, all.join(" "));
        let prefix = "usage: ";
        if prefix.len() + line.len() <= width {
            return format!("{prefix}{line}\n");
        }
        let lines_of = |parts: &[String], indent: &str, first: Option<&str>| -> Vec<String> {
            let mut lines = Vec::new();
            let mut line: Vec<&str> = Vec::new();
            let mut length = first.map_or(indent.len(), str::len) as isize - 1;
            for part in parts {
                if length + 1 + part.len() as isize > width as isize && !line.is_empty() {
                    lines.push(format!("{indent}{}", line.join(" ")));
                    line.clear();
                    length = indent.len() as isize - 1;
                }
                line.push(part);
                length += part.len() as isize + 1;
            }
            if !line.is_empty() {
                lines.push(format!("{indent}{}", line.join(" ")));
            }
            if first.is_some() && !lines.is_empty() {
                lines[0] = lines[0][indent.len()..].to_string();
            }
            lines
        };
        let lines = if (prefix.len() + self.prog.len()) as f64 <= 0.75 * width as f64 {
            let indent = " ".repeat(prefix.len() + self.prog.len() + 1);
            let mut head = vec![self.prog.clone()];
            if !options.is_empty() {
                head.extend(options.iter().cloned());
                let mut lines = lines_of(&head, &indent, Some(prefix));
                lines.extend(lines_of(&positionals, &indent, None));
                lines
            } else {
                head.extend(positionals.iter().cloned());
                lines_of(&head, &indent, Some(prefix))
            }
        } else {
            let indent = " ".repeat(prefix.len());
            let mut lines = vec![self.prog.clone()];
            lines.extend(lines_of(&all, &indent, None));
            lines
        };
        format!("{prefix}{}\n", lines.join("\n"))
    }

    /// What `--help` prints: the usage, the description as it is written, then the arguments.
    pub fn help(&self) -> String {
        let width = text_width();
        let mut rows: Vec<(String, &str)> = Vec::new();
        let mut positional_rows = Vec::new();
        for a in self.positionals() {
            positional_rows.push((a.metavar(), a.help));
        }
        if !self.subcommands.is_empty() {
            positional_rows.push((self.choices(), ""));
        }
        rows.push(("-h, --help".to_string(), "show this help message and exit"));
        for a in self.options() {
            rows.push((format!("{} {}", a.name, a.metavar()), a.help));
        }
        let longest = rows
            .iter()
            .chain(&positional_rows)
            .map(|(h, _)| h.len() + 2)
            .max()
            .unwrap_or(0);
        let position = (longest + 2).min(24.min(width.saturating_sub(20).max(4)));
        let section = |title: &str, rows: &[(String, &str)]| -> String {
            let mut out = format!("\n{title}:\n");
            for (head, help) in rows {
                let room = position - 4;
                if help.is_empty() {
                    out.push_str(&format!("  {head}\n"));
                    continue;
                }
                let lines = wrap(help, width.saturating_sub(position).max(11));
                if head.len() <= room {
                    out.push_str(&format!("  {head:<room$}  {}\n", lines[0]));
                } else {
                    out.push_str(&format!("  {head}\n{}{}\n", " ".repeat(position), lines[0]));
                }
                for line in &lines[1..] {
                    out.push_str(&format!("{}{line}\n", " ".repeat(position)));
                }
            }
            out + "\n"
        };
        let mut help = format!("{}\n", self.usage());
        if !self.description.is_empty() {
            help.push_str(self.description);
            help.push_str("\n\n");
        }
        if !positional_rows.is_empty() {
            help.push_str(&section("positional arguments", &positional_rows));
        }
        help.push_str(&section("options", &rows));
        // argparse: never more than one empty line, and one line end at the end
        while help.contains("\n\n\n") {
            help = help.replace("\n\n\n", "\n\n");
        }
        format!("{}\n", help.trim_matches('\n'))
    }
}

/// The width argparse fills: the terminal's columns (COLUMNS, else 80) less two.
fn text_width() -> usize {
    let columns = std::env::var("COLUMNS")
        .ok()
        .and_then(|c| c.trim().parse::<usize>().ok())
        .filter(|c| *c > 0)
        .unwrap_or(80);
    columns.saturating_sub(2)
}

fn wrap(text: &str, width: usize) -> Vec<String> {
    let mut lines = Vec::new();
    let mut line = String::new();
    for word in text.split_whitespace() {
        if !line.is_empty() && line.len() + 1 + word.len() > width {
            lines.push(std::mem::take(&mut line));
        }
        if !line.is_empty() {
            line.push(' ');
        }
        line.push_str(word);
    }
    if !line.is_empty() || lines.is_empty() {
        lines.push(line);
    }
    lines
}

/// argparse's `^-\d+$|^-\d*\.\d+$`.
fn negative_number(arg: &str) -> bool {
    let Some(rest) = arg.strip_prefix('-') else {
        return false;
    };
    let digits = |s: &str| !s.is_empty() && s.chars().all(|c| c.is_numeric());
    match rest.split_once('.') {
        None => digits(rest),
        Some((whole, frac)) => (whole.is_empty() || whole.chars().all(|c| c.is_numeric())) && digits(frac),
    }
}

/// Python's `float(text)`: white space around it, `_` between digits, `inf` and `nan` taken.
pub fn parse_float(text: &str) -> Option<f64> {
    let text = crate::py::strip(text);
    let text = underscores(text)?;
    let lower = text.to_ascii_lowercase();
    let unsigned = lower.trim_start_matches(['+', '-']);
    if lower.len() - unsigned.len() > 1 {
        return None;
    }
    if matches!(unsigned, "inf" | "infinity" | "nan") {
        return lower.parse::<f64>().ok().or(Some(if lower.starts_with('-') {
            f64::NEG_INFINITY
        } else {
            f64::INFINITY
        }));
    }
    if !unsigned
        .chars()
        .all(|c| c.is_ascii_digit() || matches!(c, '.' | 'e' | '+' | '-'))
    {
        return None;
    }
    text.parse::<f64>().ok()
}

/// Python's `int(text)`.
pub fn parse_int(text: &str) -> Option<i64> {
    let text = crate::py::strip(text);
    let text = underscores(text)?;
    let digits = text.trim_start_matches(['+', '-']);
    if text.len() - digits.len() > 1 || digits.is_empty() || !digits.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    text.parse::<i64>().ok()
}

/// The text without underscores, when each stands between two digits.
fn underscores(text: &str) -> Option<String> {
    let chars: Vec<char> = text.chars().collect();
    for (i, c) in chars.iter().enumerate() {
        if *c == '_' {
            let digit = |j: Option<&char>| j.is_some_and(|c| c.is_ascii_digit());
            if i == 0 || !digit(chars.get(i - 1)) || !digit(chars.get(i + 1)) {
                return None;
            }
        }
    }
    Some(text.replace('_', ""))
}
