// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! Command lines read as Python 3.12's argparse reads them, with its texts: options in any order, `--name value`
//! and `--name=value`, a long option shortened to any unique beginning, `--` before arguments that start with
//! `-`, a negative number taken as a value, positionals with their `nargs`, choices, ints and floats, required
//! options, mutually exclusive groups and subcommands; the usage line and the help wrapped as argparse's
//! HelpFormatter wraps them for the terminal's width (the description shown as it is written, as
//! RawDescriptionHelpFormatter shows it), and the same errors: the usage and `<prog>: error: ...` on stderr, exit
//! status 2. `-h`/`--help` prints the help on stdout, exit status 0.

use std::collections::{BTreeMap, HashSet};
use std::io::Write;
use std::sync::OnceLock;

use regex::Regex;

use crate::pyjson::Text;
use crate::python;

/// What an argument keeps (argparse's `action` and `type`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// A value (`type=str`, a path).
    Text,
    /// An int (`type=int`).
    Int,
    /// A float (`type=float`).
    Float,
    /// No value (`action="store_true"`).
    Flag,
    /// A value each time the option is given, all kept (`action="append"`).
    List,
}

/// How many values an argument takes (argparse's `nargs`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Nargs {
    /// One value (no `nargs`).
    One,
    /// `nargs="?"`.
    Optional,
    /// `nargs="*"`.
    ZeroOrMore,
    /// `nargs="+"`.
    OneOrMore,
    /// `nargs=argparse.REMAINDER`: whatever is left.
    Remainder,
}

/// A `type=` function of the program's own, which argparse calls on each value as it reads it: its `__name__`
/// and its check, `Err(None)` for a ValueError ("invalid <name> value: '...'"), `Err(Some(text))` for an
/// ArgumentTypeError with its own text.
#[derive(Clone, Copy)]
pub struct Typed {
    pub name: &'static str,
    pub check: fn(&str) -> Result<(), Option<String>>,
}

impl PartialEq for Typed {
    fn eq(&self, other: &Typed) -> bool {
        self.name == other.name
    }
}

impl Eq for Typed {}

impl std::fmt::Debug for Typed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Typed").field("name", &self.name).finish()
    }
}

/// One argument, as `add_argument` declares it: an option (its name starts with `-`) or a positional (its name is
/// its `dest`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Opt {
    pub name: &'static str,
    pub kind: Kind,
    pub nargs: Nargs,
    /// `required=True` (an option; a positional is required unless its `nargs` lets it be left out).
    pub required: bool,
    /// `choices=[...]` (none when empty).
    pub choices: &'static [&'static str],
    /// `help=` (none when empty).
    pub help: &'static str,
    pub metavar: Option<&'static str>,
    pub dest: Option<&'static str>,
    /// `default=` as Python reads it from the command line (none: None, or False for a flag).
    pub default: Option<&'static str>,
    /// The other names of an option (`add_argument("--mac", "--macos", ...)`), after `name`.
    pub aliases: &'static [&'static str],
    /// `type=` a function of the program's own, checked as each value is read (none: Kind's type).
    pub typed: Option<Typed>,
}

impl Opt {
    pub const fn new(name: &'static str, kind: Kind) -> Opt {
        Opt {
            name,
            kind,
            nargs: Nargs::One,
            required: false,
            choices: &[],
            help: "",
            metavar: None,
            dest: None,
            default: None,
            aliases: &[],
            typed: None,
        }
    }

    /// More names for an option, in the order `add_argument` got them after the first.
    pub const fn aliases(mut self, aliases: &'static [&'static str]) -> Opt {
        self.aliases = aliases;
        self
    }

    /// An option with one value.
    pub const fn value(name: &'static str) -> Opt {
        Opt::new(name, Kind::Text)
    }

    /// An option without a value (`action="store_true"`).
    pub const fn flag(name: &'static str) -> Opt {
        Opt::new(name, Kind::Flag)
    }

    /// An option given any number of times, each value kept (`action="append"`).
    pub const fn append(name: &'static str) -> Opt {
        Opt::new(name, Kind::List)
    }

    /// A positional argument.
    pub const fn positional(dest: &'static str) -> Opt {
        Opt::new(dest, Kind::Text)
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

    pub const fn metavar(mut self, metavar: &'static str) -> Opt {
        self.metavar = Some(metavar);
        self
    }

    pub const fn dest(mut self, dest: &'static str) -> Opt {
        self.dest = Some(dest);
        self
    }

    pub const fn default(mut self, default: &'static str) -> Opt {
        self.default = Some(default);
        self
    }

    pub const fn nargs(mut self, nargs: Nargs) -> Opt {
        self.nargs = nargs;
        self
    }

    pub const fn int(mut self) -> Opt {
        self.kind = Kind::Int;
        self
    }

    pub const fn float(mut self) -> Opt {
        self.kind = Kind::Float;
        self
    }

    /// `type=check`, a function of the program's own named `name` (see [`Typed`]).
    pub const fn typed(mut self, name: &'static str, check: fn(&str) -> Result<(), Option<String>>) -> Opt {
        self.typed = Some(Typed { name, check });
        self
    }

    fn is_option(&self) -> bool {
        self.name.starts_with('-')
    }
}

/// A subcommand (`subparsers.add_parser(name, help=...)`).
pub struct Command {
    pub name: &'static str,
    /// `help=`: the line under the subcommands in the help (none: not listed).
    pub help: Option<&'static str>,
    pub parser: Parser,
}

impl Command {
    /// The subcommand `name` of the parser `parent` (its prog is `parent name`), listed with `help` (not listed
    /// when it is empty), with the arguments `opts`.
    pub fn new(parent: &str, name: &'static str, help: &'static str, opts: Vec<Opt>) -> Command {
        Command {
            name,
            help: (!help.is_empty()).then_some(help),
            parser: Parser::new(format!("{parent} {name}"), "", opts),
        }
    }
}

/// The subcommands of a parser (`add_subparsers(dest=..., required=...)`), after its other arguments.
pub struct Commands {
    pub dest: Option<&'static str>,
    pub required: bool,
    pub metavar: Option<&'static str>,
    pub help: Option<&'static str>,
    pub list: Vec<Command>,
}

/// A command line's grammar (an `ArgumentParser`).
pub struct Parser {
    pub prog: String,
    /// Shown as it is written, after the usage (RawDescriptionHelpFormatter); none when empty.
    pub description: String,
    /// Shown as it is written at the end of the help; none when empty.
    pub epilog: String,
    /// `usage=`: the usage text itself (with `%(prog)s`), instead of the one argparse makes.
    pub usage: Option<String>,
    pub opts: Vec<Opt>,
    /// Mutually exclusive groups: the names of their arguments, and whether one of them must be given.
    pub exclusive: Vec<(Vec<&'static str>, bool)>,
    pub commands: Option<Commands>,
    /// `add_help=True`: `-h`/`--help`.
    pub add_help: bool,
}

/// How reading a command line ended without a result: the help asked for (for stdout, exit status 0) or a mistake
/// (the usage and the error, for stderr, exit status 2).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Stop {
    Help(String),
    Error(String),
}

impl Stop {
    /// The exit status argparse ends with.
    pub fn code(&self) -> i32 {
        match self {
            Stop::Help(_) => 0,
            Stop::Error(_) => 2,
        }
    }

    /// The text, written where argparse writes it; the exit status.
    pub fn write(&self, out: &mut dyn Write, err: &mut dyn Write) -> i32 {
        match self {
            Stop::Help(text) => {
                let _ = out.write_all(text.as_bytes());
                let _ = out.flush();
            }
            Stop::Error(text) => {
                let _ = err.write_all(text.as_bytes());
                let _ = err.flush();
            }
        }
        self.code()
    }

    /// [`Stop::write`] to this program's stdout and stderr.
    pub fn print(&self) -> i32 {
        self.write(&mut std::io::stdout(), &mut std::io::stderr())
    }
}

/// A value in the namespace.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Value {
    None,
    Bool(bool),
    Text(String),
    List(Vec<String>),
}

/// A value as argparse keeps it: the argument's own text, any code point of it (a lone surrogate too).
#[derive(Debug, Clone, PartialEq, Eq)]
enum Raw {
    None,
    Bool(bool),
    Text(Text),
    List(Vec<Text>),
}

impl Raw {
    /// The value with each text as Rust's String holds it (a lone surrogate as U+FFFD).
    fn shown(&self) -> Value {
        match self {
            Raw::None => Value::None,
            Raw::Bool(b) => Value::Bool(*b),
            Raw::Text(text) => Value::Text(text.to_string_lossy()),
            Raw::List(items) => Value::List(items.iter().map(Text::to_string_lossy).collect()),
        }
    }
}

/// The command line as read (argparse's Namespace): values by `dest`, also found by an option's name.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Namespace {
    values: Vec<(String, Value)>,
    raw: Vec<(String, Raw)>,
    names: Vec<(String, String)>,
}

impl Namespace {
    fn set(&mut self, dest: &str, raw: Raw) {
        let value = raw.shown();
        match self.values.iter_mut().find(|(d, _)| d == dest) {
            Some(slot) => slot.1 = value,
            None => self.values.push((dest.to_string(), value)),
        }
        match self.raw.iter_mut().find(|(d, _)| d == dest) {
            Some(slot) => slot.1 = raw,
            None => self.raw.push((dest.to_string(), raw)),
        }
    }

    fn has(&self, dest: &str) -> bool {
        self.values.iter().any(|(d, _)| d == dest)
    }

    /// Every `dest` with its value, in the order they were set (`vars(namespace)`).
    pub fn items(&self) -> impl Iterator<Item = (&str, &Value)> {
        self.values.iter().map(|(dest, value)| (dest.as_str(), value))
    }

    fn dest_of<'k>(&'k self, key: &'k str) -> &'k str {
        self.names
            .iter()
            .find(|(name, _)| name == key)
            .map_or(key, |(_, dest)| dest.as_str())
    }

    /// The value kept under `key`: a `dest`, or the name of an option (`--work`).
    pub fn value(&self, key: &str) -> Option<&Value> {
        let dest = self.dest_of(key);
        self.values.iter().find(|(d, _)| d == dest).map(|(_, v)| v)
    }

    fn raw_value(&self, key: &str) -> Option<&Raw> {
        let dest = self.dest_of(key);
        self.raw.iter().find(|(d, _)| d == dest).map(|(_, v)| v)
    }

    /// The text of `key` as Python's str held it (the last one of a list): any code point, a lone surrogate of a
    /// command line that was not Unicode too. None when it was not given and has no default.
    pub fn text(&self, key: &str) -> Option<&Text> {
        match self.raw_value(key)? {
            Raw::Text(text) => Some(text),
            Raw::List(items) => items.last(),
            Raw::None | Raw::Bool(_) => None,
        }
    }

    /// The text of `key` as the OS string Python passes on for it (`os.fsencode`, as a `Path` of it opens it).
    pub fn os(&self, key: &str) -> Option<std::ffi::OsString> {
        self.text(key).map(Text::to_os)
    }

    /// The int of `key`, of any size, as Python's `int()` reads it (`type=int`).
    pub fn big_int(&self, key: &str) -> Option<crate::pyint::Int> {
        crate::pyint::int(self.text(key)?).ok()
    }

    /// The text of `key` (the last one of a list); None when it was not given and has no default.
    pub fn get(&self, key: &str) -> Option<&str> {
        match self.value(key)? {
            Value::Text(text) => Some(text),
            Value::List(items) => items.last().map(String::as_str),
            Value::None | Value::Bool(_) => None,
        }
    }

    /// Every value of `key` (one for a single value, none when not given).
    pub fn list(&self, key: &str) -> Vec<String> {
        match self.value(key) {
            Some(Value::Text(text)) => vec![text.clone()],
            Some(Value::List(items)) => items.clone(),
            _ => Vec::new(),
        }
    }

    /// The values of an argument that takes several (`nargs="+"`, `"*"`, `append`), None when it has none.
    pub fn values(&self, key: &str) -> Option<&[String]> {
        match self.value(key)? {
            Value::List(items) => Some(items),
            _ => None,
        }
    }

    /// The value of an option a program needs, or argparse's words for its absence (for a program that checks
    /// it after reading the command line).
    pub fn required(&self, key: &str) -> Result<&str, String> {
        self.get(key)
            .ok_or_else(|| format!("the following arguments are required: {key}"))
    }

    /// Whether a flag was given (or a value is there at all).
    pub fn flag(&self, key: &str) -> bool {
        match self.value(key) {
            Some(Value::Bool(b)) => *b,
            Some(Value::None) | None => false,
            Some(_) => true,
        }
    }

    /// The int of `key` (read as Python's `int()`, saturated to i64).
    pub fn int(&self, key: &str) -> Option<i64> {
        self.get(key).and_then(python::int64)
    }

    /// The float of `key` (read as Python's `float()`).
    pub fn float(&self, key: &str) -> Option<f64> {
        self.get(key).and_then(python::float)
    }
}

// -----------------------------------------------------------------------------------------------------------------
// The actions of a parser

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Act {
    Help,
    Flag,
    Store,
    Append,
    Commands,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum N {
    Zero,
    One,
    Optional,
    ZeroOrMore,
    OneOrMore,
    Remainder,
    Parser,
}

#[derive(Clone, Debug)]
struct Action {
    strings: Vec<String>,
    dest: Option<String>,
    act: Act,
    kind: Kind,
    nargs: N,
    required: bool,
    choices: Option<Vec<String>>,
    help: Option<String>,
    metavar: Option<String>,
    default: Option<String>,
    /// The subcommands listed under a Commands action: (name, help).
    listed: Vec<(String, String)>,
    typed: Option<Typed>,
}

impl Action {
    fn from_opt(opt: &Opt) -> Action {
        let option = opt.is_option();
        let (act, nargs) = match opt.kind {
            Kind::Flag => (Act::Flag, N::Zero),
            Kind::List => (Act::Append, nargs_of(opt.nargs)),
            Kind::Text | Kind::Int | Kind::Float => (Act::Store, nargs_of(opt.nargs)),
        };
        let dest = match opt.dest {
            Some(dest) => dest.to_string(),
            None if option => opt.name.trim_start_matches('-').replace('-', "_"),
            None => opt.name.to_string(),
        };
        let required = if option {
            opt.required
        } else {
            !matches!(nargs, N::Optional | N::ZeroOrMore | N::Remainder | N::Zero)
        };
        Action {
            strings: if option {
                std::iter::once(opt.name)
                    .chain(opt.aliases.iter().copied())
                    .map(str::to_string)
                    .collect()
            } else {
                Vec::new()
            },
            dest: Some(dest),
            act,
            kind: opt.kind,
            nargs,
            required,
            choices: (!opt.choices.is_empty()).then(|| opt.choices.iter().map(|c| c.to_string()).collect()),
            help: (!opt.help.is_empty()).then(|| opt.help.to_string()),
            metavar: opt.metavar.map(str::to_string),
            default: opt.default.map(str::to_string),
            listed: Vec::new(),
            typed: opt.typed,
        }
    }

    fn help_action() -> Action {
        Action {
            strings: vec!["-h".into(), "--help".into()],
            dest: None,
            act: Act::Help,
            kind: Kind::Flag,
            nargs: N::Zero,
            required: false,
            choices: None,
            help: Some("show this help message and exit".into()),
            metavar: None,
            default: None,
            listed: Vec::new(),
            typed: None,
        }
    }

    fn commands_action(commands: &Commands) -> Action {
        Action {
            strings: Vec::new(),
            dest: commands.dest.map(str::to_string),
            act: Act::Commands,
            kind: Kind::Text,
            nargs: N::Parser,
            required: commands.required,
            choices: Some(commands.list.iter().map(|c| c.name.to_string()).collect()),
            help: commands.help.map(str::to_string),
            metavar: commands.metavar.map(str::to_string),
            default: None,
            listed: commands
                .list
                .iter()
                .filter_map(|c| c.help.map(|help| (c.name.to_string(), help.to_string())))
                .collect(),
            typed: None,
        }
    }

    fn is_option(&self) -> bool {
        !self.strings.is_empty()
    }

    /// `_get_action_name`.
    fn name(&self) -> Option<String> {
        if !self.strings.is_empty() {
            Some(self.strings.join("/"))
        } else if let Some(metavar) = &self.metavar {
            Some(metavar.clone())
        } else if let Some(dest) = &self.dest {
            Some(dest.clone())
        } else {
            self.choices.as_ref().map(|c| format!("{{{}}}", c.join(",")))
        }
    }

    /// `_get_nargs_pattern`.
    fn nargs_pattern(&self) -> &'static str {
        match (self.nargs, self.is_option()) {
            (N::One, true) => "([A])",
            (N::One, false) => "(-*A-*)",
            (N::Optional, true) => "(A?)",
            (N::Optional, false) => "(-*A?-*)",
            (N::ZeroOrMore, true) => "(A*)",
            (N::ZeroOrMore, false) => "(-*[A-]*)",
            (N::OneOrMore, true) => "(A+)",
            (N::OneOrMore, false) => "(-*A[A-]*)",
            (N::Remainder, true) => "([AO]*)",
            (N::Remainder, false) => "(.*)",
            (N::Parser, true) => "(A[AO]*)",
            (N::Parser, false) => "(-*A[-AO]*)",
            (N::Zero, true) => "()",
            (N::Zero, false) => "(-*)",
        }
    }

    /// `_metavar_formatter(action, default)(1)`.
    fn metavar_or(&self, default: &str) -> String {
        if let Some(metavar) = &self.metavar {
            metavar.clone()
        } else if let Some(choices) = &self.choices {
            format!("{{{}}}", choices.join(","))
        } else {
            default.to_string()
        }
    }

    fn default_metavar(&self) -> String {
        let dest = self.dest.clone().unwrap_or_default();
        if self.is_option() {
            dest.to_uppercase()
        } else {
            dest
        }
    }

    /// `_format_args`.
    fn format_args(&self) -> String {
        let metavar = self.metavar_or(&self.default_metavar());
        match self.nargs {
            N::One => metavar,
            N::Optional => format!("[{metavar}]"),
            N::ZeroOrMore => format!("[{metavar} ...]"),
            N::OneOrMore => format!("{metavar} [{metavar} ...]"),
            N::Remainder => "...".to_string(),
            N::Parser => format!("{metavar} ..."),
            N::Zero => String::new(),
        }
    }

    /// `_format_action_invocation`.
    fn invocation(&self) -> String {
        if !self.is_option() {
            return self.metavar_or(&self.default_metavar());
        }
        if self.nargs == N::Zero {
            return self.strings.join(", ");
        }
        let args = self.format_args();
        let parts: Vec<String> = self.strings.iter().map(|s| format!("{s} {args}")).collect();
        parts.join(", ")
    }
}

fn nargs_of(nargs: Nargs) -> N {
    match nargs {
        Nargs::One => N::One,
        Nargs::Optional => N::Optional,
        Nargs::ZeroOrMore => N::ZeroOrMore,
        Nargs::OneOrMore => N::OneOrMore,
        Nargs::Remainder => N::Remainder,
    }
}

// -----------------------------------------------------------------------------------------------------------------
// The terminal's width

/// The columns argparse formats for: `shutil.get_terminal_size().columns` (COLUMNS, else the console's width,
/// else 80).
pub fn terminal_columns() -> i64 {
    let from_env = std::env::var("COLUMNS")
        .ok()
        .and_then(|value| python::int(&value))
        .map(|value| value.clamp(-1, i128::from(i64::MAX / 4)) as i64)
        .filter(|columns| *columns > 0);
    if let Some(columns) = from_env {
        return columns;
    }
    match console_columns() {
        Some(0) | None => 80,
        Some(columns) => columns,
    }
}

#[cfg(windows)]
fn console_columns() -> Option<i64> {
    #[repr(C)]
    #[derive(Default)]
    struct Coord {
        x: i16,
        y: i16,
    }
    #[repr(C)]
    #[derive(Default)]
    struct SmallRect {
        left: i16,
        top: i16,
        right: i16,
        bottom: i16,
    }
    #[repr(C)]
    #[derive(Default)]
    struct ScreenBufferInfo {
        size: Coord,
        cursor: Coord,
        attributes: u16,
        window: SmallRect,
        maximum: Coord,
    }
    extern "system" {
        fn GetStdHandle(which: u32) -> *mut std::ffi::c_void;
        fn GetConsoleScreenBufferInfo(console: *mut std::ffi::c_void, info: *mut ScreenBufferInfo) -> i32;
    }
    const STD_OUTPUT_HANDLE: u32 = -11i32 as u32;
    let mut info = ScreenBufferInfo::default();
    // SAFETY: GetStdHandle takes no pointer; GetConsoleScreenBufferInfo writes only into `info`, which lives
    // through the call, and fails on a handle that is not a console.
    let ok = unsafe { GetConsoleScreenBufferInfo(GetStdHandle(STD_OUTPUT_HANDLE), &mut info) };
    (ok != 0).then(|| i64::from(info.window.right) - i64::from(info.window.left) + 1)
}

#[cfg(unix)]
fn console_columns() -> Option<i64> {
    #[repr(C)]
    #[derive(Default)]
    struct WinSize {
        rows: u16,
        cols: u16,
        x: u16,
        y: u16,
    }
    extern "C" {
        fn ioctl(fd: i32, request: std::ffi::c_ulong, ...) -> i32;
    }
    #[cfg(target_os = "linux")]
    const TIOCGWINSZ: std::ffi::c_ulong = 0x5413;
    #[cfg(not(target_os = "linux"))]
    const TIOCGWINSZ: std::ffi::c_ulong = 0x4008_7468;
    let mut size = WinSize::default();
    // SAFETY: TIOCGWINSZ writes one winsize into `size`, which lives through the call.
    let ok = unsafe { ioctl(1, TIOCGWINSZ, &mut size as *mut WinSize) };
    (ok == 0).then_some(i64::from(size.cols))
}

#[cfg(not(any(windows, unix)))]
fn console_columns() -> Option<i64> {
    None
}

// -----------------------------------------------------------------------------------------------------------------
// Help and usage (HelpFormatter)

fn len(text: &str) -> i64 {
    text.chars().count() as i64
}

/// `text % dict(prog=prog)` for a text with `%(prog)s` (and `%%`).
fn with_prog(text: &str, prog: &str) -> String {
    text.replace("%%", "\u{0}")
        .replace("%(prog)s", prog)
        .replace('\u{0}', "%")
}

/// The parts the usage is wrapped by: `\(.*?\)+(?=\s|$)|\[.*?\]+(?=\s|$)|\S+`, as `re.findall` finds them.
fn usage_parts(text: &str) -> Vec<String> {
    let s: Vec<char> = text.chars().collect();
    let bracketed = |at: usize, open: char, close: char| -> Option<usize> {
        if s[at] != open {
            return None;
        }
        let mut p = at + 1;
        while p < s.len() {
            if s[p] == '\n' {
                return None;
            }
            if s[p] == close {
                let mut q = p;
                while q < s.len() && s[q] == close {
                    q += 1;
                }
                if q == s.len() || python::is_space(s[q]) {
                    return Some(q);
                }
            }
            p += 1;
        }
        None
    };
    let mut parts = Vec::new();
    let mut at = 0;
    while at < s.len() {
        let end = bracketed(at, '(', ')').or_else(|| bracketed(at, '[', ']')).or_else(|| {
            let mut q = at;
            while q < s.len() && !python::is_space(s[q]) {
                q += 1;
            }
            (q > at).then_some(q)
        });
        match end {
            Some(end) => {
                parts.push(s[at..end].iter().collect());
                at = end;
            }
            None => at += 1,
        }
    }
    parts
}

struct Formatter<'a> {
    prog: &'a str,
    width: i64,
    max_help_position: i64,
}

impl Formatter<'_> {
    /// `_format_actions_usage`.
    fn actions_usage(&self, actions: &[&Action], groups: &[Vec<usize>], required: &[bool]) -> String {
        let mut in_group: HashSet<usize> = HashSet::new();
        let mut inserts: BTreeMap<usize, String> = BTreeMap::new();
        let ids: Vec<usize> = actions.iter().map(|a| *a as *const Action as usize).collect();
        for (group, &group_required) in groups.iter().zip(required) {
            let Some(first) = group.first() else { continue };
            let Some(start) = ids.iter().position(|id| id == first) else {
                continue;
            };
            let end = start + group.len();
            if end > ids.len() || ids[start..end] != group[..] {
                continue;
            }
            in_group.extend(group.iter().copied());
            let mut add = |at: usize, text: &str, space: bool| {
                inserts
                    .entry(at)
                    .and_modify(|t| {
                        if space {
                            t.push(' ');
                        }
                        t.push_str(text)
                    })
                    .or_insert_with(|| text.to_string());
            };
            if !group_required {
                add(start, "[", true);
                add(end, "]", false);
            } else if group.len() > 1 {
                add(start, "(", true);
                add(end, ")", false);
            }
            for i in start + 1..end {
                inserts.insert(i, "|".to_string());
            }
        }
        let mut parts: Vec<String> = Vec::new();
        for (action, id) in actions.iter().zip(&ids) {
            if !action.is_option() {
                let mut part = action.format_args();
                if in_group.contains(id) && part.starts_with('[') && part.ends_with(']') {
                    part = part[1..part.len() - 1].to_string();
                }
                parts.push(part);
            } else {
                let first = &action.strings[0];
                let mut part = if action.nargs == N::Zero {
                    first.clone()
                } else {
                    format!("{first} {}", action.format_args())
                };
                if !action.required && !in_group.contains(id) {
                    part = format!("[{part}]");
                }
                parts.push(part);
            }
        }
        for (at, text) in inserts.iter().rev() {
            parts.insert(*at, text.clone());
        }
        let text = parts.join(" ");
        static OPEN: OnceLock<Regex> = OnceLock::new();
        static CLOSE: OnceLock<Regex> = OnceLock::new();
        static EMPTY: OnceLock<Regex> = OnceLock::new();
        let open = OPEN.get_or_init(|| Regex::new(r"([\[(]) ").expect("a valid pattern"));
        let close = CLOSE.get_or_init(|| Regex::new(r" ([\])])").expect("a valid pattern"));
        let empty = EMPTY.get_or_init(|| Regex::new(r"[\[(] *[\])]").expect("a valid pattern"));
        let text = open.replace_all(&text, "$1");
        let text = close.replace_all(&text, "$1");
        let text = empty.replace_all(&text, "");
        python::strip(&text).to_string()
    }

    /// `_format_usage` with the prefix "usage: ": "usage: ...\n\n".
    fn usage(&self, usage: Option<&str>, actions: &[&Action], groups: &[Vec<usize>], required: &[bool]) -> String {
        self.usage_with("usage: ", usage, actions, groups, required)
    }

    /// `_format_usage`.
    fn usage_with(
        &self,
        prefix: &str,
        usage: Option<&str>,
        actions: &[&Action],
        groups: &[Vec<usize>],
        required: &[bool],
    ) -> String {
        if let Some(usage) = usage {
            return format!("{prefix}{}\n\n", with_prog(usage, self.prog));
        }
        if actions.is_empty() {
            return format!("{prefix}{}\n\n", self.prog);
        }
        let optionals: Vec<&Action> = actions.iter().copied().filter(|a| a.is_option()).collect();
        let positionals: Vec<&Action> = actions.iter().copied().filter(|a| !a.is_option()).collect();
        let all: Vec<&Action> = optionals.iter().chain(&positionals).copied().collect();
        let action_usage = self.actions_usage(&all, groups, required);
        let prog = self.prog;
        let usage = [prog, action_usage.as_str()]
            .iter()
            .filter(|s| !s.is_empty())
            .copied()
            .collect::<Vec<_>>()
            .join(" ");
        let text_width = self.width;
        if len(prefix) + len(&usage) <= text_width {
            return format!("{prefix}{usage}\n\n");
        }
        let opt_parts = usage_parts(&self.actions_usage(&optionals, groups, required));
        let pos_parts = usage_parts(&self.actions_usage(&positionals, groups, required));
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
        let lines = if (len(prefix) + len(prog)) as f64 <= 0.75 * text_width as f64 {
            let indent = " ".repeat((len(prefix) + len(prog) + 1) as usize);
            let mut head = vec![prog.to_string()];
            if !opt_parts.is_empty() {
                head.extend(opt_parts.iter().cloned());
                let mut lines = get_lines(&head, &indent, Some(prefix));
                lines.extend(get_lines(&pos_parts, &indent, None));
                lines
            } else if !pos_parts.is_empty() {
                head.extend(pos_parts.iter().cloned());
                get_lines(&head, &indent, Some(prefix))
            } else {
                head
            }
        } else {
            let indent = " ".repeat(len(prefix) as usize);
            let parts: Vec<String> = opt_parts.iter().chain(&pos_parts).cloned().collect();
            let mut lines = get_lines(&parts, &indent, None);
            if lines.len() > 1 {
                lines = get_lines(&opt_parts, &indent, None);
                lines.extend(get_lines(&pos_parts, &indent, None));
            }
            let mut all = vec![prog.to_string()];
            all.extend(lines);
            all
        };
        format!("{prefix}{}\n\n", lines.join("\n"))
    }

    /// `_format_action`, at `indent`.
    fn action(&self, action: &Action, indent: i64, max_length: i64) -> String {
        let help_position = (max_length + 2).min(self.max_help_position);
        let help_width = (self.width - help_position).max(11);
        let action_width = help_position - indent - 2;
        let header = action.invocation();
        let pad = " ".repeat(indent as usize);
        let help = action.help.as_deref().unwrap_or("");
        let mut out = String::new();
        let mut indent_first = 0;
        if help.is_empty() {
            out.push_str(&format!("{pad}{header}\n"));
        } else if len(&header) <= action_width {
            out.push_str(&format!("{pad}{header:<width$}  ", width = action_width as usize));
        } else {
            out.push_str(&format!("{pad}{header}\n"));
            indent_first = help_position;
        }
        if !help.is_empty() && !python::strip(help).is_empty() {
            let lines = split_lines(help, help_width as usize);
            if let Some(first) = lines.first() {
                out.push_str(&format!("{}{first}\n", " ".repeat(indent_first as usize)));
            }
            for line in lines.iter().skip(1) {
                out.push_str(&format!("{}{line}\n", " ".repeat(help_position as usize)));
            }
        } else if !out.ends_with('\n') {
            out.push('\n');
        }
        for (name, help) in &action.listed {
            let sub = Action {
                strings: Vec::new(),
                dest: Some(name.clone()),
                act: Act::Store,
                kind: Kind::Text,
                nargs: N::One,
                required: false,
                choices: None,
                help: Some(help.clone()),
                metavar: Some(name.clone()),
                default: None,
                listed: Vec::new(),
                typed: None,
            };
            out.push_str(&self.action(&sub, indent + 2, max_length));
        }
        out
    }
}

/// `_split_lines`: white space made single spaces, then `textwrap.wrap(text, width)`.
fn split_lines(text: &str, width: usize) -> Vec<String> {
    let single: String = {
        let mut out = String::new();
        let mut space = false;
        for c in text.chars() {
            if matches!(c, ' ' | '\t' | '\n' | '\r' | '\u{b}' | '\u{c}') {
                space = true;
            } else {
                if space {
                    out.push(' ');
                    space = false;
                }
                out.push(c);
            }
        }
        if space {
            out.push(' ');
        }
        out
    };
    wrap(python::strip(&single), width)
}

fn is_ws(c: char) -> bool {
    matches!(c, '\t' | '\n' | '\u{b}' | '\u{c}' | '\r' | ' ')
}

fn is_letter(c: char) -> bool {
    python::is_word(c) && python::digit(c).is_none()
}

fn is_word_punct(c: char) -> bool {
    python::is_word(c) || "!\"'&.,?".contains(c)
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
        q - from >= 2 && at(q).is_some_and(python::is_word)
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

/// What argparse does last to a help: three or more line ends made two, line ends at both ends taken off, one put
/// back.
fn finish(help: &str) -> String {
    static LONG: OnceLock<Regex> = OnceLock::new();
    let long = LONG.get_or_init(|| Regex::new(r"\n\n\n+").expect("a valid pattern"));
    let help = long.replace_all(help, "\n\n");
    format!("{}\n", help.trim_matches('\n'))
}

// -----------------------------------------------------------------------------------------------------------------
// Parsing
//
// The arguments are Python's str: any code point, a lone surrogate too (an OS string that is not Unicode, as
// Python reads it). Their texts appear in the errors as Python writes them on stderr (a lone surrogate as \udcxx).

/// The code points of a text.
fn points(text: &Text) -> Vec<u32> {
    text.code_points().collect()
}

/// `^-\d+$|^-\d*\.\d+$`, with Python's digits and `$`.
fn negative_number(arg: &Text) -> bool {
    let points = points(arg);
    let Some(rest) = points.strip_prefix(&[u32::from('-')]) else {
        return false;
    };
    let rest = rest.strip_suffix(&[u32::from('\n')]).unwrap_or(rest);
    let digits = |s: &[u32]| !s.is_empty() && s.iter().all(|&c| char::from_u32(c).and_then(python::digit).is_some());
    match rest.iter().position(|&c| c == u32::from('.')) {
        None => digits(rest),
        Some(at) => (at == 0 || digits(&rest[..at])) && digits(&rest[at + 1..]),
    }
}

/// `text.partition("=")`: the text before the first `=` and the text after it, None without one.
fn split_eq(text: &Text) -> Option<(Text, Text)> {
    let bytes = text.as_bytes();
    let at = bytes.iter().position(|&b| b == b'=')?;
    Some((
        Text::from_wtf8(bytes[..at].to_vec()),
        Text::from_wtf8(bytes[at + 1..].to_vec()),
    ))
}

/// The first `n` code points of a text, and the rest.
fn split_points(text: &Text, n: usize) -> (Text, Text) {
    let bytes = text.as_bytes();
    let mut starts = (0..bytes.len()).filter(|&i| bytes[i] & 0xC0 != 0x80);
    let at = starts.nth(n).unwrap_or(bytes.len());
    (
        Text::from_wtf8(bytes[..at].to_vec()),
        Text::from_wtf8(bytes[at..].to_vec()),
    )
}

/// The code point at `index`, if any.
fn point(text: &Text, index: usize) -> Option<u32> {
    text.code_points().nth(index)
}

/// (action, option string, separator, explicit value): one reading of an option string.
type Reading = (Option<usize>, Text, Option<String>, Option<Text>);

/// Why reading a command line stopped, before argparse prints anything ([`Parser::read`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Halt {
    /// `-h`: the parser's help was asked for.
    Help,
    /// An ArgumentError: its words (`argument --x: expected one argument`), without the usage and the prog.
    Error(String),
    /// A subcommand's parser ended it, with its own help or error.
    Done(Stop),
}

fn argument_error(action: &Action, message: impl AsRef<str>) -> Halt {
    match action.name() {
        Some(name) => Halt::Error(format!("argument {name}: {}", message.as_ref())),
        None => Halt::Error(message.as_ref().to_string()),
    }
}

impl Parser {
    pub fn new(prog: impl Into<String>, description: impl Into<String>, opts: Vec<Opt>) -> Parser {
        Parser {
            prog: prog.into(),
            description: description.into(),
            epilog: String::new(),
            usage: None,
            opts,
            exclusive: Vec::new(),
            commands: None,
            add_help: true,
        }
    }

    /// The parser with a mutually exclusive group of the arguments named (options by their name, positionals by
    /// their dest).
    pub fn exclusive(mut self, names: &[&'static str], required: bool) -> Parser {
        self.exclusive.push((names.to_vec(), required));
        self
    }

    /// The parser with subcommands (`add_subparsers(dest=dest, required=required)`): (name, help, parser) each.
    pub fn commands(mut self, dest: Option<&'static str>, required: bool, list: Vec<Command>) -> Parser {
        self.commands = Some(Commands {
            dest,
            required,
            metavar: None,
            help: None,
            list,
        });
        self
    }

    /// A parser whose argument is a required subcommand kept as `dest`: each (name, help) of `list`, with the
    /// arguments `opts(name)`.
    pub fn with_commands(
        prog: &str,
        description: &str,
        dest: &'static str,
        list: &[(&'static str, &'static str)],
        opts: impl Fn(&str) -> Vec<Opt>,
    ) -> Parser {
        let commands = list
            .iter()
            .map(|(name, help)| Command::new(prog, name, help, opts(name)))
            .collect();
        Parser::new(prog, description, Vec::new()).commands(Some(dest), true, commands)
    }

    pub fn epilog(mut self, epilog: impl Into<String>) -> Parser {
        self.epilog = epilog.into();
        self
    }

    /// The prog a subcommand's parser gets: this one's, its positionals before the subcommands, and `name`.
    pub fn sub_prog(&self, name: &str) -> String {
        let actions = self.actions();
        let positionals: Vec<&Action> = actions
            .iter()
            .filter(|a| !a.is_option() && a.act != Act::Commands)
            .collect();
        let formatter = self.formatter(terminal_columns());
        let usage = formatter.usage_with("", self.usage.as_deref(), &positionals, &[], &[]);
        format!("{} {name}", python::strip(&usage))
    }

    fn actions(&self) -> Vec<Action> {
        let mut actions = Vec::new();
        if self.add_help {
            actions.push(Action::help_action());
        }
        actions.extend(self.opts.iter().map(Action::from_opt));
        if let Some(commands) = &self.commands {
            actions.push(Action::commands_action(commands));
        }
        actions
    }

    /// The actions of each exclusive group, as indices into `actions`, with whether one is required.
    fn groups(&self, actions: &[Action]) -> (Vec<Vec<usize>>, Vec<bool>) {
        let mut groups = Vec::new();
        let mut required = Vec::new();
        for (names, needed) in &self.exclusive {
            let members: Vec<usize> = names
                .iter()
                .filter_map(|name| {
                    actions.iter().position(|a| {
                        a.strings.iter().any(|s| s == name) || (!a.is_option() && a.dest.as_deref() == Some(name))
                    })
                })
                .collect();
            groups.push(members);
            required.push(*needed);
        }
        (groups, required)
    }

    fn formatter(&self, columns: i64) -> Formatter<'_> {
        let width = columns - 2;
        Formatter {
            prog: &self.prog,
            width,
            max_help_position: 24.min((width - 20).max(4)),
        }
    }

    fn usage_block(&self, actions: &[Action], columns: i64) -> String {
        let (groups, required) = self.groups(actions);
        let ids: Vec<Vec<usize>> = groups
            .iter()
            .map(|g| g.iter().map(|&i| &actions[i] as *const Action as usize).collect())
            .collect();
        let refs: Vec<&Action> = actions.iter().collect();
        self.formatter(columns)
            .usage(self.usage.as_deref(), &refs, &ids, &required)
    }

    /// `parser.format_usage()` for a terminal `columns` wide: "usage: ...\n".
    pub fn format_usage_for(&self, columns: i64) -> String {
        finish(&self.usage_block(&self.actions(), columns))
    }

    /// `parser.format_usage()`.
    pub fn format_usage(&self) -> String {
        self.format_usage_for(terminal_columns())
    }

    /// `parser.format_help()` for a terminal `columns` wide.
    pub fn format_help_for(&self, columns: i64) -> String {
        let actions = self.actions();
        let formatter = self.formatter(columns);
        let mut help = self.usage_block(&actions, columns);
        if !self.description.is_empty() {
            help.push_str(&with_text(&self.description, &self.prog));
        }
        let positionals: Vec<&Action> = actions.iter().filter(|a| !a.is_option()).collect();
        let optionals: Vec<&Action> = actions.iter().filter(|a| a.is_option()).collect();
        let mut max_length = 0;
        for action in positionals.iter().chain(&optionals) {
            max_length = max_length.max(len(&action.invocation()) + 2);
            for (name, _) in &action.listed {
                max_length = max_length.max(len(name) + 4);
            }
        }
        for (title, group) in [("positional arguments", &positionals), ("options", &optionals)] {
            let items: String = group.iter().map(|a| formatter.action(a, 2, max_length)).collect();
            if !items.is_empty() {
                help.push_str(&format!("\n{title}:\n{items}\n"));
            }
        }
        if !self.epilog.is_empty() {
            help.push_str(&with_text(&self.epilog, &self.prog));
        }
        finish(&help)
    }

    /// `parser.format_help()`.
    pub fn format_help(&self) -> String {
        self.format_help_for(terminal_columns())
    }

    /// `parser.error(message)`: the usage and "prog: error: message", for stderr.
    pub fn error_for(&self, message: &str, columns: i64) -> String {
        format!("{}{}: error: {message}\n", self.format_usage_for(columns), self.prog)
    }

    /// [`Parser::error_for`] for this terminal.
    pub fn error(&self, message: &str) -> String {
        self.error_for(message, terminal_columns())
    }

    /// `parser.parse_args(args)` (the program's arguments without its name).
    pub fn parse(&self, args: &[String]) -> Result<Namespace, Stop> {
        self.parse_for(args, terminal_columns())
    }

    /// [`Parser::parse`], its texts formatted for a terminal `columns` wide.
    pub fn parse_for(&self, args: &[String], columns: i64) -> Result<Namespace, Stop> {
        self.read_for(args, columns).map_err(|halt| self.stop(halt, columns))
    }

    /// [`Parser::parse_for`] of the program's own OS strings as Python reads `sys.argv`: any of them, Unicode or not
    /// (a byte that is not UTF-8 on Linux, a lone surrogate on Windows), each kept as it came ([`Namespace::text`],
    /// [`Namespace::os`]) and shown in the errors as Python shows it.
    pub fn parse_os_for(&self, args: &[std::ffi::OsString], columns: i64) -> Result<Namespace, Stop> {
        let texts: Vec<Text> = args.iter().map(|arg| Text::from_os(arg)).collect();
        self.read_texts(&texts, columns)
            .map_err(|halt| self.stop(halt, columns))
    }

    /// [`Parser::parse_os_for`] for this terminal.
    pub fn parse_os(&self, args: &[std::ffi::OsString]) -> Result<Namespace, Stop> {
        self.parse_os_for(args, terminal_columns())
    }

    /// `parser.parse_known_args(args)`: the namespace and the arguments no argument took.
    pub fn parse_known_for(&self, args: &[String], columns: i64) -> Result<(Namespace, Vec<String>), Stop> {
        let (namespace, extras) = self.parse_known_texts(&texts_of(args), columns)?;
        Ok((namespace, extras.iter().map(Text::to_string_lossy).collect()))
    }

    fn parse_known_texts(&self, args: &[Text], columns: i64) -> Result<(Namespace, Vec<Text>), Stop> {
        self.known(&self.actions(), args, columns)
            .map_err(|halt| self.stop(halt, columns))
    }

    /// `parser.parse_args(args)` for a program that words its own help and refusals: why it stopped, before
    /// argparse would print anything.
    pub fn read(&self, args: &[String]) -> Result<Namespace, Halt> {
        self.read_for(args, terminal_columns())
    }

    /// [`Parser::read`], a subcommand's texts formatted for a terminal `columns` wide.
    pub fn read_for(&self, args: &[String], columns: i64) -> Result<Namespace, Halt> {
        self.read_texts(&texts_of(args), columns)
    }

    fn read_texts(&self, args: &[Text], columns: i64) -> Result<Namespace, Halt> {
        let (namespace, extras) = self.known(&self.actions(), args, columns)?;
        if !extras.is_empty() {
            let shown: Vec<String> = extras.iter().map(Text::backslashreplace).collect();
            return Err(Halt::Error(format!("unrecognized arguments: {}", shown.join(" "))));
        }
        Ok(namespace)
    }

    /// What argparse prints for `halt`: this parser's help, or its usage and the error.
    pub fn stop(&self, halt: Halt, columns: i64) -> Stop {
        match halt {
            Halt::Help => Stop::Help(self.format_help_for(columns)),
            Halt::Error(message) => Stop::Error(self.error_for(&message, columns)),
            Halt::Done(stop) => stop,
        }
    }

    /// The option strings, in the order they were added, each with its action.
    fn option_strings(actions: &[Action]) -> Vec<(&str, usize)> {
        let mut out = Vec::new();
        for (index, action) in actions.iter().enumerate() {
            for string in &action.strings {
                out.push((string.as_str(), index));
            }
        }
        out
    }

    fn lookup(actions: &[Action], string: &str) -> Option<usize> {
        Parser::option_strings(actions)
            .into_iter()
            .find(|(s, _)| *s == string)
            .map(|(_, i)| i)
    }

    /// `_parse_optional`: None for a positional.
    fn parse_optional(actions: &[Action], arg: &Text) -> Option<Vec<Reading>> {
        if !arg.as_bytes().starts_with(b"-") {
            return None;
        }
        if let Some(index) = arg.as_str().and_then(|arg| Parser::lookup(actions, arg)) {
            return Some(vec![(Some(index), arg.clone(), None, None)]);
        }
        if arg.len() == 1 {
            return None;
        }
        if let Some((name, value)) = split_eq(arg) {
            if let Some(index) = name.as_str().and_then(|name| Parser::lookup(actions, name)) {
                return Some(vec![(Some(index), name, Some("=".into()), Some(value))]);
            }
        }
        let readings = Parser::option_tuples(actions, arg);
        if !readings.is_empty() {
            return Some(readings);
        }
        if negative_number(arg) || arg.as_bytes().contains(&b' ') {
            return None;
        }
        Some(vec![(None, arg.clone(), None, None)])
    }

    /// `_get_option_tuples`: the options `arg` may abbreviate.
    fn option_tuples(actions: &[Action], arg: &Text) -> Vec<Reading> {
        let mut result = Vec::new();
        let (prefix, sep, explicit) = match split_eq(arg) {
            Some((prefix, value)) => (prefix, Some("=".to_string()), Some(value)),
            None => (arg.clone(), None, None),
        };
        let starts = |name: &str| name.as_bytes().starts_with(prefix.as_bytes());
        if point(arg, 1) == Some(u32::from('-')) {
            for (name, index) in Parser::option_strings(actions) {
                if starts(name) {
                    result.push((Some(index), Text::from(name), sep.clone(), explicit.clone()));
                }
            }
        } else {
            let (short, short_explicit) = split_points(arg, 2);
            for (name, index) in Parser::option_strings(actions) {
                if short == name {
                    result.push((
                        Some(index),
                        Text::from(name),
                        Some(String::new()),
                        Some(short_explicit.clone()),
                    ));
                } else if starts(name) {
                    result.push((Some(index), Text::from(name), sep.clone(), explicit.clone()));
                }
            }
        }
        result
    }

    fn known(&self, actions: &[Action], args: &[Text], columns: i64) -> Result<(Namespace, Vec<Text>), Halt> {
        let (groups, group_required) = self.groups(actions);
        let mut conflicts: Vec<Vec<usize>> = vec![Vec::new(); actions.len()];
        for group in &groups {
            for (i, &member) in group.iter().enumerate() {
                conflicts[member].extend(group[..i].iter().copied());
                conflicts[member].extend(group[i + 1..].iter().copied());
            }
        }
        let mut namespace = Namespace::default();
        for action in actions {
            if let Some(dest) = &action.dest {
                for string in &action.strings {
                    namespace.names.push((string.clone(), dest.clone()));
                }
                if action.act == Act::Help {
                    continue;
                }
                let value = match (action.act, &action.default) {
                    (Act::Flag, _) => Raw::Bool(false),
                    (_, Some(default)) => Raw::Text(Text::from(default.as_str())),
                    (_, None) => Raw::None,
                };
                if !namespace.has(dest) {
                    namespace.set(dest, value);
                }
            }
        }
        let mut pattern = String::new();
        let mut readings: BTreeMap<usize, Vec<Reading>> = BTreeMap::new();
        let mut after_dashes = false;
        for (i, arg) in args.iter().enumerate() {
            if after_dashes {
                pattern.push('A');
            } else if *arg == "--" {
                pattern.push('-');
                after_dashes = true;
            } else if let Some(found) = Parser::parse_optional(actions, arg) {
                readings.insert(i, found);
                pattern.push('O');
            } else {
                pattern.push('A');
            }
        }
        let mut state = State {
            parser: self,
            actions,
            args,
            pattern,
            readings,
            seen: HashSet::new(),
            seen_non_default: HashSet::new(),
            conflicts,
            extras: Vec::new(),
            namespace,
            positionals: (0..actions.len()).filter(|&i| !actions[i].is_option()).collect(),
            columns,
        };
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
        let mut required = Vec::new();
        for (index, action) in actions.iter().enumerate() {
            if !state.seen.contains(&index) && action.required {
                required.extend(action.name());
            }
        }
        if !required.is_empty() {
            return Err(Halt::Error(format!(
                "the following arguments are required: {}",
                required.join(", ")
            )));
        }
        for (group, needed) in groups.iter().zip(&group_required) {
            if *needed && !group.iter().any(|i| state.seen_non_default.contains(i)) {
                let names: Vec<String> = group.iter().filter_map(|&i| actions[i].name()).collect();
                return Err(Halt::Error(format!(
                    "one of the arguments {} is required",
                    names.join(" ")
                )));
            }
        }
        Ok((state.namespace, state.extras))
    }
}

/// `_format_text` of a description or an epilog, shown as it is written: "text\n\n".
fn with_text(text: &str, prog: &str) -> String {
    let text = text.replace("\r\n", "\n");
    let text = if text.contains("%(prog)") {
        with_prog(&text, prog)
    } else {
        text
    };
    format!("{text}\n\n")
}

struct State<'p> {
    parser: &'p Parser,
    actions: &'p [Action],
    args: &'p [Text],
    pattern: String,
    readings: BTreeMap<usize, Vec<Reading>>,
    seen: HashSet<usize>,
    seen_non_default: HashSet<usize>,
    conflicts: Vec<Vec<usize>>,
    extras: Vec<Text>,
    namespace: Namespace,
    positionals: Vec<usize>,
    columns: i64,
}

impl State<'_> {
    /// `_match_argument`: how many of the arguments `pattern` describes the action takes.
    fn match_argument(&self, index: usize, pattern: &str) -> Result<usize, Halt> {
        let action = &self.actions[index];
        let re = Regex::new(&format!("^{}", action.nargs_pattern())).expect("a nargs pattern");
        match re.captures(pattern) {
            Some(caps) => Ok(caps.get(1).map_or(0, |m| m.len())),
            None => {
                let message = match action.nargs {
                    N::One => "expected one argument",
                    N::Optional => "expected at most one argument",
                    N::OneOrMore => "expected at least one argument",
                    _ => "expected A... arguments",
                };
                Err(argument_error(action, message))
            }
        }
    }

    /// `_get_value`: the value checked for its type.
    fn value(&self, index: usize, text: &Text) -> Result<Text, Halt> {
        let action = &self.actions[index];
        // what the program's own type gets (a lone surrogate as U+FFFD)
        let shown = text.to_string_lossy();
        let ok = match action.kind {
            Kind::Int => crate::pyint::int(text).is_ok(),
            Kind::Float => python::float(&shown).is_some(),
            Kind::Text | Kind::Flag | Kind::List => true,
        };
        if ok {
            return match action.typed.map(|typed| (typed.name, (typed.check)(&shown))) {
                Some((name, Err(None))) => {
                    Err(argument_error(action, format!("invalid {name} value: {}", text.repr())))
                }
                Some((_, Err(Some(why)))) => Err(argument_error(action, why)),
                _ => Ok(text.clone()),
            };
        }
        let kind = if action.kind == Kind::Int { "int" } else { "float" };
        Err(argument_error(action, format!("invalid {kind} value: {}", text.repr())))
    }

    /// `_check_value`: a value must be one of the choices.
    fn check(&self, index: usize, value: &Text) -> Result<(), Halt> {
        let action = &self.actions[index];
        if let Some(choices) = &action.choices {
            if !choices.iter().any(|c| *value == c.as_str()) {
                return Err(argument_error(
                    action,
                    format!("invalid choice: {} (choose from {})", value.repr(), choices.join(", ")),
                ));
            }
        }
        Ok(())
    }

    /// `_get_values`.
    fn values(&self, index: usize, strings: &[Text]) -> Result<Raw, Halt> {
        let action = &self.actions[index];
        if strings.is_empty() && action.nargs == N::Optional {
            if action.is_option() {
                return Ok(Raw::None);
            }
            return match &action.default {
                Some(default) => {
                    let value = self.value(index, &Text::from(default.as_str()))?;
                    self.check(index, &value)?;
                    Ok(Raw::Text(value))
                }
                None => Ok(Raw::None),
            };
        }
        if strings.is_empty() && action.nargs == N::ZeroOrMore && !action.is_option() {
            return match &action.default {
                Some(default) => {
                    let default = Text::from(default.as_str());
                    self.check(index, &default)?;
                    Ok(Raw::Text(default))
                }
                None => Ok(Raw::List(Vec::new())),
            };
        }
        if strings.len() == 1 && matches!(action.nargs, N::One | N::Optional) {
            let value = self.value(index, &strings[0])?;
            self.check(index, &value)?;
            return Ok(Raw::Text(value));
        }
        match action.nargs {
            N::Remainder => Ok(Raw::List(strings.to_vec())),
            N::Parser => {
                let values: Vec<Text> = strings.iter().map(|s| self.value(index, s)).collect::<Result<_, _>>()?;
                self.check(index, &values[0])?;
                Ok(Raw::List(values))
            }
            _ => {
                let values: Vec<Text> = strings.iter().map(|s| self.value(index, s)).collect::<Result<_, _>>()?;
                for value in &values {
                    self.check(index, value)?;
                }
                Ok(Raw::List(values))
            }
        }
    }

    /// `take_action`.
    fn take_action(&mut self, index: usize, strings: Vec<Text>) -> Result<(), Halt> {
        self.seen.insert(index);
        let value = self.values(index, &strings)?;
        let action = &self.actions[index];
        if action.is_option() || !strings.is_empty() {
            self.seen_non_default.insert(index);
            for &other in &self.conflicts[index] {
                if self.seen_non_default.contains(&other) {
                    let name = self.actions[other].name().unwrap_or_default();
                    return Err(argument_error(action, format!("not allowed with argument {name}")));
                }
            }
        }
        let dest = action.dest.clone().unwrap_or_default();
        match action.act {
            Act::Help => return Err(Halt::Help),
            Act::Flag => self.namespace.set(&dest, Raw::Bool(true)),
            Act::Store => self.namespace.set(&dest, value),
            Act::Append => {
                let mut items = match self.namespace.raw_value(&dest) {
                    Some(Raw::List(items)) => items.clone(),
                    _ => Vec::new(),
                };
                match value {
                    Raw::Text(text) => items.push(text),
                    Raw::List(more) => items.extend(more),
                    Raw::None | Raw::Bool(_) => {}
                }
                self.namespace.set(&dest, Raw::List(items));
            }
            Act::Commands => {
                let Raw::List(values) = value else {
                    return Ok(());
                };
                let name = &values[0];
                if action.dest.is_some() {
                    self.namespace.set(&dest, Raw::Text(name.clone()));
                }
                let commands = self.parser.commands.as_ref().expect("a parser with subcommands");
                let command = commands
                    .list
                    .iter()
                    .find(|c| *name == c.name)
                    .expect("a checked choice");
                let (inner, more) = command
                    .parser
                    .parse_known_texts(&values[1..], self.columns)
                    .map_err(Halt::Done)?;
                for (key, raw) in inner.raw {
                    self.namespace.set(&key, raw);
                }
                self.namespace.names.extend(inner.names);
                self.extras.extend(more);
            }
        }
        Ok(())
    }

    /// `consume_positionals`: as many positionals as the arguments from `start` can fill.
    fn consume_positionals(&mut self, mut start: usize) -> Result<usize, Halt> {
        let selected = self.pattern[start..].to_string();
        let counts = self.match_partial(&selected);
        let taken: Vec<usize> = self.positionals[..counts.len()].to_vec();
        for (index, count) in taken.into_iter().zip(counts.iter().copied()) {
            let mut values: Vec<Text> = self.args[start..start + count].to_vec();
            let nargs = self.actions[index].nargs;
            if nargs == N::Parser {
                if self.pattern.as_bytes().get(start) == Some(&b'-') {
                    values.remove(0);
                }
            } else if nargs != N::Remainder && self.pattern[start..start + count].contains('-') {
                if let Some(at) = values.iter().position(|v| *v == "--") {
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
                .map(|&i| self.actions[i].nargs_pattern())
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
    fn consume_optional(&mut self, start: usize) -> Result<usize, Halt> {
        let readings = self.readings[&start].clone();
        if readings.len() > 1 {
            let names: Vec<String> = readings.iter().map(|r| r.1.backslashreplace()).collect();
            return Err(Halt::Error(format!(
                "ambiguous option: {} could match {}",
                self.args[start].backslashreplace(),
                names.join(", ")
            )));
        }
        let (mut action, mut option, mut sep, mut explicit) = readings.into_iter().next().expect("a reading");
        let mut taken: Vec<(usize, Vec<Text>)> = Vec::new();
        let stop;
        loop {
            let Some(index) = action else {
                self.extras.push(self.args[start].clone());
                return Ok(start + 1);
            };
            if let Some(value) = explicit.clone() {
                let count = self.match_argument(index, "A")?;
                let second_is_dash = point(&option, 1) == Some(u32::from('-'));
                if count == 0 && !second_is_dash && !value.is_empty() {
                    if sep.as_deref().is_some_and(|s| !s.is_empty()) || value.as_bytes().starts_with(b"-") {
                        return Err(argument_error(
                            &self.actions[index],
                            format!("ignored explicit argument {}", value.repr()),
                        ));
                    }
                    taken.push((index, Vec::new()));
                    // option_string = char + explicit_arg[0]
                    let (dash, _) = split_points(&option, 1);
                    let (first, rest) = split_points(&value, 1);
                    option = dash.clone();
                    option.push_text(&first);
                    if let Some(next) = option.as_str().and_then(|o| Parser::lookup(self.actions, o)) {
                        action = Some(next);
                        if rest.is_empty() {
                            sep = None;
                            explicit = None;
                        } else if rest.as_bytes().starts_with(b"=") {
                            sep = Some("=".into());
                            explicit = Some(split_points(&rest, 1).1);
                        } else {
                            sep = Some(String::new());
                            explicit = Some(rest);
                        }
                    } else {
                        let mut unknown = dash;
                        unknown.push_text(&value);
                        self.extras.push(unknown);
                        stop = start + 1;
                        break;
                    }
                } else if count == 1 {
                    stop = start + 1;
                    taken.push((index, vec![value]));
                    break;
                } else {
                    return Err(argument_error(
                        &self.actions[index],
                        format!("ignored explicit argument {}", value.repr()),
                    ));
                }
            } else {
                let from = start + 1;
                let count = self.match_argument(index, &self.pattern[from..])?;
                stop = from + count;
                taken.push((index, self.args[from..stop].to_vec()));
                break;
            }
        }
        for (index, values) in taken {
            self.take_action(index, values)?;
        }
        Ok(stop)
    }
}

/// Rust's strings as Python's str.
fn texts_of(args: &[String]) -> Vec<Text> {
    args.iter().map(Text::from).collect()
}

// -----------------------------------------------------------------------------------------------------------------
// One call for a program without subcommands

/// `parser.parse_args(args)` of a parser with `opts` (and a REMAINDER positional named `rest`, when given),
/// formatted for this terminal.
pub fn parse(
    prog: &str,
    description: &str,
    opts: &[Opt],
    args: &[String],
    rest: Option<&'static str>,
) -> Result<Namespace, Stop> {
    parser(prog, description, opts, rest).parse(args)
}

/// The parser [`parse`] reads with.
pub fn parser(prog: &str, description: &str, opts: &[Opt], rest: Option<&'static str>) -> Parser {
    let mut all = opts.to_vec();
    if let Some(rest) = rest {
        all.push(Opt::positional(rest).nargs(Nargs::Remainder));
    }
    Parser::new(prog, description, all)
}

/// The usage line of [`parse`]'s parser, without its line end: "usage: prog [-h] ...".
pub fn usage(prog: &str, opts: &[Opt], rest: Option<&'static str>) -> String {
    parser(prog, "", opts, rest)
        .format_usage()
        .trim_end_matches('\n')
        .to_string()
}

/// `parser.parse_args(args)` of a parser with `opts`, for a program that words its own help and refusals.
pub fn read(opts: &[Opt], args: &[String]) -> Result<Namespace, Halt> {
    Parser::new("", "", opts.to_vec()).read(args)
}
