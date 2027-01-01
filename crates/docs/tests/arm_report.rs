// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! Keep the ARM64 report usable when the installer or the first start fails (P2b.4).

const FORM: &str = include_str!("../../../.github/ISSUE_TEMPLATE/arm-beta-report.yml");
const GUIDE: &str = include_str!("../../../docs/qa/ARM_BETA_CHECKLIST.md");

fn field(id: &str) -> &'static str {
    let expected = format!("id: {id}");
    FORM.split("  - type:")
        .find(|part| part.lines().any(|line| line.trim() == expected))
        .unwrap_or_else(|| panic!("missing ARM64 field {id}"))
}

#[test]
fn only_verified_downloads_reach_the_device_test() {
    let verified = field("verified");
    assert!(verified.starts_with(" checkboxes"));
    assert!(verified.contains("required: true"));
    assert!(verified.contains("SHA256SUMS"));
    assert!(verified.contains("checksum"));
    assert!(!verified.contains("Not checked"));
    assert!(FORM.find("id: verified").unwrap() < FORM.find("id: native").unwrap());
    let check = GUIDE.lines().find(|line| line.starts_with("| A1 |")).unwrap();
    assert!(check.to_lowercase().contains("stop"));
    assert!(check.contains("ARM64"));
}

#[test]
fn a_failed_first_start_can_be_reported_without_an_about_page_or_a_dump_count() {
    assert!(field("version").contains("release tag"));
    assert!(field("native").contains("Did not start"));
    assert!(field("dumps").to_lowercase().contains("not run"));
    assert!(field("confirm").contains("If Thoron started"));
    assert!(field("confirm").contains("fresh profile"));
    assert!(field("confirm").contains("--no-sandbox"));
}
