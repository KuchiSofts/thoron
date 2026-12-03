// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! Command lines read as the checks' argparse reads them, with this program's name in their help.

use std::io::Write;

use thoron_common::pyargs::{self as args, Namespace, Opt, Stop};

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

/// The usage line of a check with a `probe` command (argparse's subparsers).
pub fn usage_with_probe(prog: &str, opts: &[Opt]) -> String {
    format!("{} {{probe}} ...", args::usage(prog, opts, None))
}

/// `parser.parse_args(argv)` of a check that also has `probe` (run inside a test machine): `Ok(None)` is the
/// check, `Ok(Some(...))` the probe with its own options.
pub fn parse_with_probe(
    prog: &str,
    description: &str,
    opts: &[Opt],
    probe_opts: &[Opt],
    argv: &[String],
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> Result<(Namespace, bool), u8> {
    if argv.first().map(String::as_str) == Some("probe") {
        let sub = format!("{prog} probe");
        return parse(&sub, "", probe_opts, &argv[1..], out, err).map(|p| (p, true));
    }
    match args::parse(prog, description, opts, argv, None) {
        Ok(parsed) => Ok((parsed, false)),
        Err(Stop::Help(text)) => {
            // argparse names the command too
            let usage = usage_with_probe(prog, opts);
            let text = text.replacen(&args::usage(prog, opts, None), &usage, 1).replacen(
                "\noptions:\n",
                "\npositional arguments:\n  {probe}\n    probe               inside a test machine (used by the check \
                 itself)\n\noptions:\n",
                1,
            );
            let _ = out.write_all(text.as_bytes());
            Err(0)
        }
        Err(Stop::Error(text)) => {
            let text = text.replacen(&args::usage(prog, opts, None), &usage_with_probe(prog, opts), 1);
            let _ = err.write_all(text.as_bytes());
            Err(2)
        }
    }
}

/// `parser.error(text)`: the usage and the error on the error stream; exit code 2.
pub fn error(usage: &str, prog: &str, text: &str, err: &mut dyn Write) -> u8 {
    let _ = write!(err, "{usage}\n{prog}: error: {text}\n");
    2
}
