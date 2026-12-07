// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The tests of `thoron-qa-browser online-bench`: the parts of the benchmark that do not need a browser or the network.

use super::assert_almost;
use crate::online_bench as ob;

#[test]
fn test_the_first_number_is_the_score() {
    assert_eq!(ob::score_of("23.4"), Some(23.4));
    assert_eq!(ob::score_of("1,234.5 ± 2.1"), Some(1234.5)); // a comma groups thousands
    assert_eq!(ob::score_of("312.07 ± 1.3"), Some(312.07));
    assert_eq!(ob::score_of("Score: 1612"), Some(1612.0));
    assert_eq!(ob::score_of(""), None);
    assert_eq!(ob::score_of("Running..."), None);
}

#[test]
fn test_the_three_suites() {
    let mut names: Vec<&str> = ob::SUITES.iter().map(|(name, _)| *name).collect();
    names.sort();
    assert_eq!(names, ["jetstream2", "motionmark", "speedometer3"]);
    assert_eq!(names, ob::SUITE_NAMES);
    for (_, suite) in &ob::SUITES {
        assert!(suite.url.starts_with("https://browserbench.org/"));
    }
}

#[test]
fn test_a_covered_window_is_not_slowed_down() {
    assert!(ob::KEEP_RENDERING.contains(&"--disable-backgrounding-occluded-windows"));
    assert!(ob::KEEP_RENDERING.contains(&"--disable-renderer-backgrounding"));
}

#[test]
fn test_summary() {
    let s = ob::summarise(&[10.0, 11.0, 12.0]);
    assert_eq!((s["median"].as_f64(), s["runs"].as_i64()), (Some(11.0), Some(3)));
    assert_almost(s["spread_pct"].as_f64().unwrap(), 18.2, 1);
}
