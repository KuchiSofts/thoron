// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The command line as Python 3.12's argparse read it for the two tools: `--option value` and `--option=value`,
//! an option shortened to any unique beginning, the usage line and help wrapped to the terminal's width, and the
//! same errors (printed with the usage line, exit status 2).

use crate::system::{os_to_py, py_to_os};
use crate::value::{decimal, py_int, Int, PyStr};
use std::collections::BTreeMap;
use std::ffi::OsString;
use std::path::PathBuf;

/// What an option takes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// -h/--help: the help, then exit 0.
    Help,
    /// store_true.
    Flag,
    /// One value, a path (type=Path).
    Path,
    /// One value, an int (type=int), with its default.
    Int(i64),
}

/// One option, as add_argument declared it.
pub struct Opt {
    pub strings: &'static [&'static str],
    pub dest: &'static str,
    pub kind: Kind,
    pub required: bool,
    pub help: Option<&'static str>,
}

/// A parser: its program name, its description (shown as it is written) and its options in their order.
pub struct Parser {
    pub prog: &'static str,
    pub description: &'static str,
    pub opts: &'static [Opt],
}

/// A value the command line gave, or its default.
#[derive(Clone, Debug, PartialEq)]
pub enum Got {
    None,
    Flag(bool),
    Path(OsString),
    Int(Int),
}

/// The parsed command line (argparse's Namespace).
#[derive(Clone, Debug, PartialEq)]
pub struct Parsed(pub Vec<(&'static str, Got)>);

impl Parsed {
    fn got(&self, dest: &str) -> &Got {
        self.0
            .iter()
            .find(|(name, _)| *name == dest)
            .map_or(&Got::None, |(_, got)| got)
    }

    /// A path option as `Path(value)` holds it (pathlib's spelling), or None when it was not given.
    pub fn path(&self, dest: &str) -> Option<PathBuf> {
        match self.got(dest) {
            Got::Path(value) => Some(crate::system::pathlib(value)),
            _ => None,
        }
    }

    pub fn int(&self, dest: &str) -> Option<Int> {
        match self.got(dest) {
            Got::Int(value) => Some(value.clone()),
            _ => None,
        }
    }

    pub fn flag(&self, dest: &str) -> bool {
        matches!(self.got(dest), Got::Flag(true))
    }
}

/// What a command line comes to.
#[derive(Debug)]
pub enum Outcome {
    Parsed(Parsed),
    /// The help, for stdout (exit status 0).
    Help(String),
    /// The usage line and the error, for stderr (exit status 2).
    Error(String),
}

enum Stop {
    Help,
    Error(String),
}

#[derive(Clone)]
struct Tuple {
    action: Option<usize>,
    option_string: Vec<u32>,
    sep: Option<Vec<u32>>,
    explicit: Option<Vec<u32>>,
}

fn points(text: &str) -> Vec<u32> {
    text.chars().map(u32::from).collect()
}

fn text(points: &[u32]) -> PyStr {
    PyStr::from_code_points(points.iter().copied())
}

/// Text for stderr as Python writes it there: a lone surrogate as a backslash escape (backslashreplace).
pub fn for_stderr(text: &PyStr) -> String {
    text.code_points()
        .map(|cp| char::from_u32(cp).map_or_else(|| format!("\\u{cp:04x}"), String::from))
        .collect()
}

const DASH: u32 = '-' as u32;

/// Python's `_negative_number_matcher`: `^-\d+$|^-\d*\.\d+$` (\d any Unicode digit, `$` also before a last
/// newline).
fn negative_number(arg: &[u32]) -> bool {
    let check = |s: &[u32]| {
        if s.first() != Some(&DASH) {
            return false;
        }
        let rest = &s[1..];
        let digit = |c: &u32| decimal(*c).is_some();
        if !rest.is_empty() && rest.iter().all(digit) {
            return true;
        }
        match rest.iter().position(|c| *c == '.' as u32) {
            Some(dot) => rest[..dot].iter().all(digit) && rest.len() > dot + 1 && rest[dot + 1..].iter().all(digit),
            None => false,
        }
    };
    check(arg) || (arg.last() == Some(&('\n' as u32)) && check(&arg[..arg.len() - 1]))
}

/// `text.partition('=')` with an empty separator as None.
fn partition(arg: &[u32]) -> (Vec<u32>, Option<Vec<u32>>, Option<Vec<u32>>) {
    match arg.iter().position(|c| *c == '=' as u32) {
        Some(at) => (arg[..at].to_vec(), Some(points("=")), Some(arg[at + 1..].to_vec())),
        None => (arg.to_vec(), None, None),
    }
}

impl Parser {
    /// The option strings in the order they were added, each with its option.
    fn option_strings(&self) -> Vec<(Vec<u32>, usize)> {
        let mut all = Vec::new();
        for (at, opt) in self.opts.iter().enumerate() {
            for string in opt.strings {
                all.push((points(string), at));
            }
        }
        all
    }

    fn lookup(&self, string: &[u32]) -> Option<usize> {
        self.option_strings()
            .into_iter()
            .find(|(s, _)| s == string)
            .map(|(_, at)| at)
    }

    fn name(&self, action: usize) -> String {
        self.opts[action].strings.join("/")
    }

    fn argument_error(&self, action: usize, message: &str) -> Stop {
        Stop::Error(format!("argument {}: {message}", self.name(action)))
    }

    fn parse_optional(&self, arg: &[u32]) -> Option<Vec<Tuple>> {
        if arg.first() != Some(&DASH) {
            return None;
        }
        if let Some(action) = self.lookup(arg) {
            return Some(vec![Tuple {
                action: Some(action),
                option_string: arg.to_vec(),
                sep: None,
                explicit: None,
            }]);
        }
        if arg.len() == 1 {
            return None;
        }
        if let (name, Some(sep), explicit) = partition(arg) {
            if let Some(action) = self.lookup(&name) {
                return Some(vec![Tuple {
                    action: Some(action),
                    option_string: name,
                    sep: Some(sep),
                    explicit,
                }]);
            }
        }
        let tuples = self.option_tuples(arg);
        if !tuples.is_empty() {
            return Some(tuples);
        }
        if negative_number(arg) || arg.contains(&(' ' as u32)) {
            return None;
        }
        Some(vec![Tuple {
            action: None,
            option_string: arg.to_vec(),
            sep: None,
            explicit: None,
        }])
    }

    /// The options `arg` may abbreviate.
    fn option_tuples(&self, arg: &[u32]) -> Vec<Tuple> {
        let mut result = Vec::new();
        let (prefix, sep, explicit) = partition(arg);
        if arg[1] == DASH {
            for (string, action) in self.option_strings() {
                if string.starts_with(&prefix) {
                    result.push(Tuple {
                        action: Some(action),
                        option_string: string,
                        sep: sep.clone(),
                        explicit: explicit.clone(),
                    });
                }
            }
        } else {
            let (short_prefix, short_explicit) = (&arg[..2], &arg[2..]);
            for (string, action) in self.option_strings() {
                if string == short_prefix {
                    result.push(Tuple {
                        action: Some(action),
                        option_string: string,
                        sep: Some(Vec::new()),
                        explicit: Some(short_explicit.to_vec()),
                    });
                } else if string.starts_with(&prefix) {
                    result.push(Tuple {
                        action: Some(action),
                        option_string: string,
                        sep: sep.clone(),
                        explicit: explicit.clone(),
                    });
                }
            }
        }
        result
    }

    fn take_action(&self, action: usize, args: &[Vec<u32>], values: &mut [Got]) -> Result<(), Stop> {
        let opt = &self.opts[action];
        values[action] = match opt.kind {
            Kind::Help => return Err(Stop::Help),
            Kind::Flag => Got::Flag(true),
            Kind::Path => Got::Path(py_to_os(&text(&args[0]))),
            Kind::Int(_) => match py_int(&text(&args[0])) {
                Ok(value) => Got::Int(value),
                Err(_) => {
                    let message = format!("invalid int value: {}", text(&args[0]).repr());
                    return Err(self.argument_error(action, &message));
                }
            },
        };
        Ok(())
    }

    fn takes_value(&self, action: usize) -> bool {
        matches!(self.opts[action].kind, Kind::Path | Kind::Int(_))
    }

    #[allow(clippy::too_many_arguments)]
    fn consume_optional(
        &self,
        start: usize,
        args: &[Vec<u32>],
        pattern: &[u8],
        indices: &BTreeMap<usize, Vec<Tuple>>,
        values: &mut [Got],
        seen: &mut [bool],
        extras: &mut Vec<Vec<u32>>,
    ) -> Result<usize, Stop> {
        let tuples = &indices[&start];
        if tuples.len() > 1 {
            let options: Vec<String> = tuples
                .iter()
                .map(|t| text(&t.option_string).to_string_lossy())
                .collect();
            return Err(Stop::Error(format!(
                "ambiguous option: {} could match {}",
                for_stderr(&text(&args[start])),
                options.join(", ")
            )));
        }
        let Tuple {
            mut action,
            mut option_string,
            mut sep,
            mut explicit,
        } = tuples[0].clone();
        let mut taken: Vec<(usize, Vec<Vec<u32>>)> = Vec::new();
        let stop;
        loop {
            let Some(current) = action else {
                extras.push(args[start].clone());
                return Ok(start + 1);
            };
            if let Some(arg) = explicit.clone() {
                let count = usize::from(self.takes_value(current));
                if count == 0 && option_string[1] != DASH && !arg.is_empty() {
                    if sep.as_ref().is_some_and(|s| !s.is_empty()) || arg[0] == DASH {
                        let message = format!("ignored explicit argument {}", text(&arg).repr());
                        return Err(self.argument_error(current, &message));
                    }
                    taken.push((current, Vec::new()));
                    let first = option_string[0];
                    option_string = vec![first, arg[0]];
                    if let Some(next) = self.lookup(&option_string) {
                        action = Some(next);
                        let rest = arg[1..].to_vec();
                        if rest.is_empty() {
                            sep = None;
                            explicit = None;
                        } else if rest[0] == '=' as u32 {
                            sep = Some(points("="));
                            explicit = Some(rest[1..].to_vec());
                        } else {
                            sep = Some(Vec::new());
                            explicit = Some(rest);
                        }
                    } else {
                        let mut unknown = vec![first];
                        unknown.extend(&arg);
                        extras.push(unknown);
                        stop = start + 1;
                        break;
                    }
                } else if count == 1 {
                    stop = start + 1;
                    taken.push((current, vec![arg]));
                    break;
                } else {
                    let message = format!("ignored explicit argument {}", text(&arg).repr());
                    return Err(self.argument_error(current, &message));
                }
            } else {
                let begin = start + 1;
                let count = if self.takes_value(current) {
                    if pattern.get(begin) != Some(&b'A') {
                        return Err(self.argument_error(current, "expected one argument"));
                    }
                    1
                } else {
                    0
                };
                stop = begin + count;
                taken.push((current, args[begin..stop].to_vec()));
                break;
            }
        }
        for (action, args) in taken {
            seen[action] = true;
            self.take_action(action, &args, values)?;
        }
        Ok(stop)
    }

    fn parse_known(&self, args: &[Vec<u32>]) -> Result<Vec<Got>, Stop> {
        let mut pattern = Vec::new();
        let mut indices = BTreeMap::new();
        let mut at = 0;
        while at < args.len() {
            if args[at] == points("--") {
                pattern.push(b'-');
                pattern.extend(std::iter::repeat_n(b'A', args.len() - at - 1));
                break;
            }
            match self.parse_optional(&args[at]) {
                None => pattern.push(b'A'),
                Some(tuples) => {
                    indices.insert(at, tuples);
                    pattern.push(b'O');
                }
            }
            at += 1;
        }
        let mut values: Vec<Got> = self
            .opts
            .iter()
            .map(|opt| match opt.kind {
                Kind::Flag => Got::Flag(false),
                Kind::Int(default) => Got::Int(Int::new(default)),
                Kind::Help | Kind::Path => Got::None,
            })
            .collect();
        let mut seen = vec![false; self.opts.len()];
        let mut extras: Vec<Vec<u32>> = Vec::new();
        let mut start = 0;
        while let Some((&next, _)) = indices.range(start..).next() {
            if start != next {
                extras.extend(args[start..next].iter().cloned());
                start = next;
            }
            start = self.consume_optional(start, args, &pattern, &indices, &mut values, &mut seen, &mut extras)?;
        }
        extras.extend(args[start.min(args.len())..].iter().cloned());
        let missing: Vec<String> = (0..self.opts.len())
            .filter(|&at| self.opts[at].required && !seen[at])
            .map(|at| self.name(at))
            .collect();
        if !missing.is_empty() {
            return Err(Stop::Error(format!(
                "the following arguments are required: {}",
                missing.join(", ")
            )));
        }
        if !extras.is_empty() {
            let words: Vec<String> = extras.iter().map(|e| for_stderr(&text(e))).collect();
            return Err(Stop::Error(format!("unrecognized arguments: {}", words.join(" "))));
        }
        Ok(values)
    }

    /// `parser.parse_args(args)`, formatted for a terminal `columns` wide.
    pub fn parse(&self, args: &[OsString], columns: i64) -> Outcome {
        let args: Vec<Vec<u32>> = args.iter().map(|arg| os_to_py(arg).code_points().collect()).collect();
        match self.parse_known(&args) {
            Ok(values) => Outcome::Parsed(Parsed(self.opts.iter().map(|opt| opt.dest).zip(values).collect())),
            Err(Stop::Help) => Outcome::Help(self.format_help(columns)),
            Err(Stop::Error(message)) => Outcome::Error(self.error(&message, columns)),
        }
    }

    /// `parser.error(message)`: the usage line and "prog: error: message", for stderr.
    pub fn error(&self, message: &str, columns: i64) -> String {
        format!("{}{}: error: {message}\n", self.format_usage(columns), self.prog)
    }

    fn metavar(&self, opt: &Opt) -> String {
        opt.dest.to_uppercase()
    }

    fn invocation(&self, opt: &Opt) -> String {
        if matches!(opt.kind, Kind::Help | Kind::Flag) {
            return opt.strings.join(", ");
        }
        let metavar = self.metavar(opt);
        opt.strings
            .iter()
            .map(|s| format!("{s} {metavar}"))
            .collect::<Vec<_>>()
            .join(", ")
    }

    /// The usage, wrapped as argparse wraps it for `width` (the terminal's columns less 2): "usage: ...\n\n".
    fn usage_block(&self, width: i64) -> String {
        const PREFIX: &str = "usage: ";
        let prog = self.prog;
        let mut parts = Vec::new();
        let mut wrappable = Vec::new();
        for opt in self.opts {
            let part = if matches!(opt.kind, Kind::Help | Kind::Flag) {
                opt.strings[0].to_string()
            } else {
                format!("{} {}", opt.strings[0], self.metavar(opt))
            };
            if opt.required {
                // argparse's pattern splits "--opt VALUE" at the space
                wrappable.extend(part.split(' ').map(String::from));
                parts.push(part);
            } else {
                wrappable.push(format!("[{part}]"));
                parts.push(format!("[{part}]"));
            }
        }
        let usage = format!("{prog} {}", parts.join(" "));
        let text_width = width;
        let len = |s: &str| s.chars().count() as i64;
        if len(PREFIX) + len(&usage) <= text_width {
            return format!("{PREFIX}{usage}\n\n");
        }
        let get_lines = |parts: &[String], indent: &str, prefix: Option<&str>| -> Vec<String> {
            let mut lines = Vec::new();
            let mut line: Vec<&str> = Vec::new();
            let indent_length = len(indent);
            let mut line_len = match prefix {
                Some(prefix) => len(prefix) - 1,
                None => indent_length - 1,
            };
            for part in parts {
                if line_len + 1 + len(part) > text_width && !line.is_empty() {
                    lines.push(format!("{indent}{}", line.join(" ")));
                    line.clear();
                    line_len = indent_length - 1;
                }
                line.push(part);
                line_len += len(part) + 1;
            }
            if !line.is_empty() {
                lines.push(format!("{indent}{}", line.join(" ")));
            }
            if prefix.is_some() {
                if let Some(first) = lines.first_mut() {
                    *first = first.chars().skip(indent_length as usize).collect();
                }
            }
            lines
        };
        let lines = if (len(PREFIX) + len(prog)) as f64 <= 0.75 * text_width as f64 {
            let indent = " ".repeat(PREFIX.len() + prog.len() + 1);
            if wrappable.is_empty() {
                vec![prog.to_string()]
            } else {
                let mut all = vec![prog.to_string()];
                all.extend(wrappable.iter().cloned());
                get_lines(&all, &indent, Some(PREFIX))
            }
        } else {
            let indent = " ".repeat(PREFIX.len());
            let mut lines = vec![prog.to_string()];
            lines.extend(get_lines(&wrappable, &indent, None));
            lines
        };
        format!("{PREFIX}{}\n\n", lines.join("\n"))
    }

    /// `parser.format_usage()` for a terminal `columns` wide.
    pub fn format_usage(&self, columns: i64) -> String {
        finish(&self.usage_block(columns.saturating_sub(2)))
    }

    /// `parser.format_help()` for a terminal `columns` wide.
    pub fn format_help(&self, columns: i64) -> String {
        let width = columns.saturating_sub(2);
        let max_help_position = 24.min((width - 20).max(4));
        let indent = 2i64;
        let action_max_length = self
            .opts
            .iter()
            .map(|opt| self.invocation(opt).chars().count() as i64 + indent)
            .max();
        let help_position = (action_max_length.unwrap_or(0) + 2).min(max_help_position);
        let help_width = (width - help_position).max(11) as usize;
        let action_width = help_position - indent - 2;
        let mut items = String::new();
        for opt in self.opts {
            let header = self.invocation(opt);
            let help = opt
                .help
                .unwrap_or("")
                .split_ascii_whitespace()
                .collect::<Vec<_>>()
                .join(" ");
            if help.is_empty() {
                items.push_str(&format!("  {header}\n"));
                continue;
            }
            let lines = wrap(&help, help_width);
            let pad = " ".repeat(help_position as usize);
            if header.chars().count() as i64 <= action_width {
                items.push_str(&format!("  {header:<width$}  ", width = action_width as usize));
            } else {
                items.push_str(&format!("  {header}\n{pad}"));
            }
            for (n, line) in lines.iter().enumerate() {
                if n > 0 {
                    items.push_str(&pad);
                }
                items.push_str(line);
                items.push('\n');
            }
        }
        let help = format!(
            "{}{}\n\n\noptions:\n{items}\n",
            self.usage_block(width),
            self.description
        );
        finish(&help)
    }
}

/// What argparse does last: three or more line ends made two, line ends at both ends trimmed, one put back.
fn finish(help: &str) -> String {
    let mut out = String::new();
    let mut run = 0;
    for c in help.chars() {
        if c == '\n' {
            run += 1;
            continue;
        }
        out.push_str(&"\n".repeat(if run >= 3 { 2 } else { run }));
        run = 0;
        out.push(c);
    }
    format!("{}\n", out.trim_matches('\n'))
}

fn is_ws(c: char) -> bool {
    matches!(c, '\t' | '\n' | '\x0b' | '\x0c' | '\r' | ' ')
}

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

fn is_letter(c: char) -> bool {
    is_word(c) && decimal(c as u32).is_none()
}

fn is_word_punct(c: char) -> bool {
    is_word(c) || "!\"'&.,?".contains(c)
}

/// textwrap's chunks: runs of white space, and words split after a hyphen inside a hyphenated word
/// (`TextWrapper.wordsep_re`).
pub fn chunks(text: &str) -> Vec<String> {
    let s: Vec<char> = text.chars().collect();
    let at = |i: usize| s.get(i).copied();
    let letter_at = |i: Option<usize>| i.and_then(|i| s.get(i)).is_some_and(|c| is_letter(*c));
    let dashes_then_word = |from: usize| {
        let mut q = from;
        while at(q) == Some('-') {
            q += 1;
        }
        q - from >= 2 && at(q).is_some_and(is_word)
    };
    let mut out = Vec::new();
    let mut p = 0;
    while p < s.len() {
        if is_ws(s[p]) {
            let mut q = p;
            while q < s.len() && is_ws(s[q]) {
                q += 1;
            }
            out.push(s[p..q].iter().collect());
            p = q;
            continue;
        }
        if p > 0 && is_word_punct(s[p - 1]) && dashes_then_word(p) {
            let mut q = p;
            while at(q) == Some('-') {
                q += 1;
            }
            out.push(s[p..q].iter().collect());
            p = q;
            continue;
        }
        let mut k = p + 1;
        let end = loop {
            if at(k) == Some('-') {
                let behind = (letter_at(k.checked_sub(2)) && letter_at(k.checked_sub(1)))
                    || (letter_at(k.checked_sub(3)) && k >= 2 && at(k - 2) == Some('-') && letter_at(k.checked_sub(1)));
                let ahead = letter_at(Some(k + 1))
                    && (letter_at(Some(k + 2)) || (at(k + 2) == Some('-') && letter_at(Some(k + 3))));
                if behind && ahead {
                    break k + 1;
                }
            }
            if k >= s.len() || is_ws(s[k]) {
                break k;
            }
            if is_word_punct(s[k - 1]) && dashes_then_word(k) {
                break k;
            }
            k += 1;
        };
        out.push(s[p..end].iter().collect());
        p = end;
    }
    out
}

/// `textwrap.wrap(text, width)`.
pub fn wrap(text: &str, width: usize) -> Vec<String> {
    let len = |s: &str| s.chars().count();
    let mut chunks = chunks(text);
    chunks.reverse();
    let mut lines: Vec<String> = Vec::new();
    while !chunks.is_empty() {
        let mut line: Vec<String> = Vec::new();
        let mut line_len = 0;
        if !lines.is_empty() && chunks.last().is_some_and(|c| c.trim().is_empty()) {
            chunks.pop();
        }
        while let Some(last) = chunks.last() {
            if line_len + len(last) <= width {
                line_len += len(last);
                line.extend(chunks.pop());
            } else {
                break;
            }
        }
        if chunks.last().is_some_and(|last| len(last) > width) {
            // a word longer than a line: as much as fits, after its last hyphen there if it has one
            let space_left = if width < 1 { 1 } else { width - line_len };
            let chunk: Vec<char> = chunks.pop().unwrap_or_default().chars().collect();
            let mut end = space_left;
            if chunk.len() > space_left {
                if let Some(hyphen) = chunk[..space_left.min(chunk.len())].iter().rposition(|c| *c == '-') {
                    if hyphen > 0 && chunk[..hyphen].iter().any(|c| *c != '-') {
                        end = hyphen + 1;
                    }
                }
            }
            let end = end.min(chunk.len());
            line.push(chunk[..end].iter().collect());
            chunks.push(chunk[end..].iter().collect());
        }
        if line.last().is_some_and(|c| c.trim().is_empty()) {
            line.pop();
        }
        if !line.is_empty() {
            lines.push(line.concat());
        }
    }
    lines
}
