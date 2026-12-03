// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! What Python gives for the same input (each expected value was taken from Python 3.12).

use super::args::{parse, ArgError, Spec};

#[test]
fn options_read_as_argparse_reads_them() {
    let specs = [
        Spec::value("--root"),
        Spec::flag("--private"),
        Spec::values("--sizes"),
        Spec::value("--repo"),
    ];
    let args = |list: &[&str]| list.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    let got = parse(
        &args(&["--ro", "x", "--priv", "--sizes", "70", "-5", "--root=y"]),
        &specs,
    )
    .unwrap();
    assert_eq!(got.value("--root"), Some("y"));
    assert!(got.flag("--private"));
    assert_eq!(got.values("--sizes").unwrap(), ["70", "-5"]);
    assert_eq!(got.value("--repo"), None);
    assert!(matches!(parse(&args(&["--r", "x"]), &specs), Err(ArgError::Usage(m)) if m.contains("ambiguous")));
    assert!(matches!(parse(&args(&["--nope"]), &specs), Err(ArgError::Usage(_))));
    assert!(matches!(parse(&args(&["stray"]), &specs), Err(ArgError::Usage(_))));
    assert!(matches!(parse(&args(&["--root"]), &specs), Err(ArgError::Usage(_))));
    assert!(matches!(
        parse(&args(&["--sizes", "--private"]), &specs),
        Err(ArgError::Usage(_))
    ));
    assert_eq!(
        parse(&args(&["--root", "x", "-h"]), &specs).unwrap_err(),
        ArgError::Help
    );
    assert_eq!(parse(&args(&["--he"]), &specs).unwrap_err(), ArgError::Help);
}
