// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The checks read their command lines with thoron-common's argparse (`thoron_common::pyargs`); this is what
//! [`crate::stop`] prints when argparse stops a check: the help (status 0, on stdout) or a wrong command line
//! (status 2, on stderr).

use thoron_common::pyargs::Stop;

/// How a program stops before it runs: help asked for (status 0, on stdout) or a wrong command line (status 2, on
/// stderr).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Exit {
    pub code: u8,
    pub stdout: String,
    pub stderr: String,
}

impl From<Stop> for Exit {
    fn from(stop: Stop) -> Exit {
        let code = stop.code() as u8;
        match stop {
            Stop::Help(text) => Exit {
                code,
                stdout: text,
                stderr: String::new(),
            },
            Stop::Error(text) => Exit {
                code,
                stdout: String::new(),
                stderr: text,
            },
        }
    }
}
