// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! Command lines read as the checks' argparse reads them, with this program's name in their help.

use std::io::Write;

use thoron_common::pyargs::{self as args, Command, Namespace, Opt, Parser, Stop};

/// The program.
pub const PROGRAM: &str = "thoron-qa-linux";

/// The help of `--linux-tools`.
pub const LINUX_TOOLS: &str = "the Linux build of Thoron's tools (the target folder cargo-linux.sh built them in, \
                               release or debug): its programs run inside the test machine";

/// A docstring as a command's help: its command lines name this program and the command.
pub fn doc(text: &str, script: &str, command: &str) -> String {
    text.replace(
        &format!("py -3 -I tools/qa/{script}.py"),
        &format!("{PROGRAM} {command}"),
    )
    .replace(
        &format!("python3 -I tools/qa/{script}.py"),
        &format!("{PROGRAM} {command}"),
    )
}

/// `parser.parse_args(argv)`: the options, or the exit code when the help was printed (0) or the command line was
/// refused (2).
pub fn parse(
    prog: &str,
    description: &str,
    opts: &[Opt],
    argv: &[String],
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> Result<Namespace, u8> {
    match args::parse(prog, description, opts, argv, None) {
        Ok(parsed) => Ok(parsed),
        Err(Stop::Help(text)) => {
            let _ = out.write_all(text.as_bytes());
            Err(0)
        }
        Err(Stop::Error(text)) => {
            let _ = err.write_all(text.as_bytes());
            Err(2)
        }
    }
}

/// The help of the `probe` command.
const PROBE: &str = "inside a test machine (used by the check itself)";

/// The parser of a check that also has `probe` (run inside a test machine): argparse's subparsers
/// (`dest="command"`, not required) after the check's own options.
pub fn probe_parser(prog: &str, description: &str, opts: &[Opt], probe_opts: &[Opt]) -> Parser {
    Parser::new(prog, description, opts.to_vec()).commands(
        Some("command"),
        false,
        vec![Command::new(prog, "probe", PROBE, probe_opts.to_vec())],
    )
}

/// The usage line of a check with a `probe` command, without its line end.
pub fn usage_with_probe(prog: &str, opts: &[Opt]) -> String {
    probe_parser(prog, "", opts, &[])
        .format_usage()
        .trim_end_matches('\n')
        .to_string()
}

/// `parser.parse_args(argv)` of a check that also has `probe` (run inside a test machine): the options, and
/// whether they are the probe's.
pub fn parse_with_probe(
    prog: &str,
    description: &str,
    opts: &[Opt],
    probe_opts: &[Opt],
    argv: &[String],
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> Result<(Namespace, bool), u8> {
    match probe_parser(prog, description, opts, probe_opts).parse(argv) {
        Ok(parsed) => {
            let probe = parsed.get("command") == Some("probe");
            Ok((parsed, probe))
        }
        Err(stop) => Err(u8::try_from(stop.write(out, err)).unwrap_or(2)),
    }
}

/// `parser.error(text)`: the usage and the error on the error stream; exit code 2.
pub fn error(usage: &str, prog: &str, text: &str, err: &mut dyn Write) -> u8 {
    let _ = write!(err, "{usage}\n{prog}: error: {text}\n");
    2
}
