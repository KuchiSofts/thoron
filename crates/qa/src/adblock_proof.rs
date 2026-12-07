// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The part of `thoron-qa-adblock-lists adblock-proof` (native ad blocking, proof measurements, ROADMAP P5.17) that
//! other checks use: waiting until a browser has finished its start-up work.

use crate::bench;
use crate::error::{Error, Result};
use crate::process::Process;
use crate::py;

/// `quiet(samples, window, limit_s)`: true when the last `window` steps of total CPU time each grew by less than
/// `limit_s` (the check's defaults are 3 and 0.15).
pub fn quiet(samples: &[f64], window: usize, limit_s: f64) -> bool {
    let steps: Vec<f64> = samples.windows(2).map(|pair| pair[1] - pair[0]).collect();
    // steps[-window:], where steps[-0:] is every step
    let last = if window == 0 {
        &steps[..]
    } else {
        &steps[steps.len().saturating_sub(window)..]
    };
    steps.len() >= window && last.iter().all(|d| *d < limit_s)
}

/// `_settle(proc, timeout_s)`: waits until the browser has finished its start-up work (a new profile, an
/// extension building its filters), so that work is not counted as page load; [`Error::Bench`] when it is still
/// busy after `timeout_s` seconds (the check's default is 90).
pub fn settle(proc: &Process, timeout_s: f64) -> Result<()> {
    let mut samples = Vec::new();
    let deadline = py::monotonic() + timeout_s;
    while py::monotonic() < deadline {
        samples.push(bench::total(&bench::processes()?, u64::from(proc.pid()), "cpu")?);
        if quiet(&samples, 3, 0.15) {
            return Ok(());
        }
        py::sleep(2.0);
    }
    Err(Error::Bench(format!(
        "the browser was still busy {} s after its start",
        py::num(timeout_s)
    )))
}
