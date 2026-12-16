// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

use crate::names::{hits_in, kept_line};

#[test]
fn test_a_product_name_counts() {
    let hits = hits_in("docs/x.md", "Thoron is fast.\nThe Thorium flag stays.\nthorium_shell\n");
    assert_eq!(hits.iter().map(|h| h.line).collect::<Vec<_>>(), [2, 3]);
}

#[test]
fn test_credits_and_licence_lines_are_kept() {
    assert!(kept_line("Origin: Thorium (Alex313031, gz83)"));
    assert!(kept_line("+// Copyright 2024 The Thorium Authors"));
    assert!(kept_line("see https://github.com/Alex313031/thorium for the source"));
    assert!(!kept_line("+  if (IsThorium2024()) {"));
    assert!(hits_in("CREDITS.md", "Thorium by Alex313031\n").is_empty());
}

#[test]
fn test_released_changelog_entries_are_history() {
    let log = "# Changelog\n## [Unreleased]\n- Thorium flag\n## [0.1.0]\n- based on Thorium\n";
    let hits = hits_in("CHANGELOG.md", log);
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].line, 3);
}
