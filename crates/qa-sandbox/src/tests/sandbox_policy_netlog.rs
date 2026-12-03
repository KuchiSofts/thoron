// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! tools/qa/tests/test_sandbox_policy_netlog.py: the parts of the check that do not need Windows Sandbox.

use std::path::Path;

use crate::sandbox_policy_netlog::*;

fn hosts(pairs: &[(&str, i64)]) -> Hosts {
    pairs.iter().map(|(h, n)| (h.to_string(), *n)).collect()
}

fn without() -> Hosts {
    hosts(&[
        ("www.google.com", 2),
        ("update.googleapis.com", 20),
        ("edgedl.me.gvt1.com", 19),
        ("safebrowsing.googleapis.com", 1),
        ("clients2.google.com", 1),
    ])
}

fn none() -> Vec<String> {
    Vec::new()
}

#[test]
fn test_policies_that_switch_their_hosts_off() {
    assert_eq!(
        compare(&without(), &hosts(&[("clients2.google.com", 1)])),
        (none(), none())
    );
    // fewer is what it does
    assert_eq!(
        compare(&without(), &hosts(&[("update.googleapis.com", 3)])),
        (none(), none())
    );
}

#[test]
fn test_a_host_still_asked_or_never_asked() {
    let (problems, _) = compare(
        &without(),
        &hosts(&[("update.googleapis.com", 20), ("safebrowsing.googleapis.com", 1)]),
    );
    assert_eq!(
        problems,
        vec![
            "ComponentUpdatesEnabled: update.googleapis.com was asked as often with the policy (20 against 20)",
            "SafeBrowsingProtectionLevel: safebrowsing.googleapis.com was still asked with the policy (1 request(s))",
        ]
    );
    let mut quiet = without();
    quiet.remove("safebrowsing.googleapis.com");
    let (problems, notes) = compare(&quiet, &Hosts::new());
    assert_eq!(problems, none());
    assert_eq!(
        notes,
        vec![
            "SafeBrowsingProtectionLevel: safebrowsing.googleapis.com was not asked even without the policy; \
             nothing to switch off here"
        ]
    );
}

#[test]
fn test_the_report_lists_every_host_of_both_runs() {
    let text = report(&hosts(&[("a.example", 2)]), &hosts(&[("b.example", 1)]), 240.0);
    assert!(text.contains("| `a.example` | 2 | 0 |"));
    assert!(text.contains("| `b.example` | 0 | 1 |"));
    assert!(text.contains("`ComponentUpdatesEnabled` = 0"));
}

#[test]
fn test_the_sandbox_is_online_and_the_policies_go_where_thoron_reads_them() {
    let config = wsb(Path::new(r"C:\work")); // privacy-check: allow
    assert!(config.contains("<Networking>Default</Networking>"));
    assert_eq!(config.matches("<Networking>").count(), 1);
    assert!(RUN.contains(r"HKLM:\SOFTWARE\Policies\Chromium"));
    assert!(RUN.contains("--log-net-log=$log"));
    assert!(RUN.trim_end().ends_with("Stop-Computer -Force"));
}
