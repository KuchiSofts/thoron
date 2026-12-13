// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! Tests for thoron-audit chrome-watch (ROADMAP S.9).

use std::fs;
use std::path::PathBuf;

use crate::chrome_watch::{self, ChromeVersion};

struct Temp(PathBuf);

impl Temp {
    fn new(name: &str) -> Temp {
        static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let dir = std::env::temp_dir().join(format!("thoron-chrome-watch-{}-{name}-{n}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        Temp(dir)
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn run(args: &[&str]) -> (i32, String, String) {
    let argv: Vec<String> = args.iter().map(|s| s.to_string()).collect();
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = chrome_watch::main(&argv, &mut out, &mut err);
    (code, String::from_utf8(out).unwrap(), String::from_utf8(err).unwrap())
}

#[test]
fn test_up_to_date_exits_zero_even_with_fail_on_update() {
    let tmp = Temp::new("uptodate");
    let upstream = tmp.0.join("UPSTREAM.json");
    let feed = tmp.0.join("feed.json");
    fs::write(&upstream, r#"{"chromium": "159.0.8154.59"}"#).unwrap();
    fs::write(
        &feed,
        r#"{"versions": [{"version": "159.0.8154.59"}, {"version": "159.0.8154.34"}]}"#,
    )
    .unwrap();
    let (code, out, err) = run(&[
        "--upstream",
        &upstream.display().to_string(),
        "--feed-json",
        &feed.display().to_string(),
        "--fail-on-update",
    ]);
    assert_eq!(code, 0, "{out}{err}");
    assert!(out.contains("up to date"), "{out}");
    assert!(err.is_empty(), "{err}");
}

#[test]
fn test_detects_major_class_b_and_same_major_branch_update() {
    let tmp = Temp::new("major");
    let upstream = tmp.0.join("UPSTREAM.json");
    let feed = tmp.0.join("feed.json");
    let body = tmp.0.join("issue.md");
    fs::write(&upstream, r#"{"chromium": "159.0.8154.34"}"#).unwrap();
    fs::write(
        &feed,
        r#"{"versions": [{"version": "160.0.8195.19"}, {"version": "159.0.8154.59"}]}"#,
    )
    .unwrap();
    let (code, out, err) = run(&[
        "--upstream",
        &upstream.display().to_string(),
        "--feed-json",
        &feed.display().to_string(),
        "--json",
        "--issue-body",
        &body.display().to_string(),
        "--fail-on-update",
    ]);
    assert_eq!(code, 1, "{out}{err}");
    assert!(out.contains("\"triage_class\": \"B\""), "{out}");
    assert!(out.contains("\"latest_same_major\": \"159.0.8154.59\""), "{out}");
    assert!(
        out.contains("\"issue_title\": \"Security release: Chromium 160.0.8195.19\""),
        "{out}"
    );
    let md = fs::read_to_string(&body).unwrap();
    assert!(md.contains("159.0.8154.34"), "{md}");
    assert!(md.contains("160.0.8195.19"), "{md}");
    assert!(md.contains("159.0.8154.59"), "{md}");
    assert!(md.contains("Class `B`"), "{md}");
}

#[test]
fn test_blog_xml_detects_class_a_in_the_wild_exploit_and_cves() {
    let xml = r#"<?xml version="1.0" encoding="UTF-8"?>
<feed xmlns="http://www.w3.org/2005/Atom">
  <entry>
    <title type="text">Chrome for Android Update</title>
    <published>2026-12-12T10:00:00Z</published>
    <content>159.0.8154.59 on Android</content>
  </entry>
  <entry>
    <title type="text">Stable Channel Update for Desktop</title>
    <published>2026-12-12T18:00:00Z</published>
    <link rel="alternate" type="text/html" href="https://chromereleases.googleblog.com/2026/12/stable-update.html"/>
    <content>Chrome has been updated to 159.0.8154.59 for Windows, Mac and Linux. Fixes CVE-2026-10001 and CVE-2026-10002. Google is aware that an exploit for CVE-2026-10001 exists in the wild.</content>
  </entry>
</feed>"#;
    let current = ChromeVersion::parse("159.0.8154.34").unwrap();
    let versions = vec![ChromeVersion::parse("159.0.8154.59").unwrap()];
    let report = chrome_watch::evaluate(current, &versions, Some(xml));
    assert!(report.update_available);
    assert_eq!(report.triage_class, "A");
    assert_eq!(report.target_days, Some(7));
    let blog = report.blog.as_ref().unwrap();
    assert!(blog.exploited_in_wild);
    assert_eq!(blog.cves, vec!["CVE-2026-10001", "CVE-2026-10002"]);
    assert_eq!(
        blog.link,
        "https://chromereleases.googleblog.com/2026/12/stable-update.html"
    );
    let md = chrome_watch::render_issue_body(&report);
    assert!(md.contains("Class `A` (7 days (G2 target))"), "{md}");
    assert!(md.contains("CVE-2026-10001, CVE-2026-10002"), "{md}");
    assert!(md.contains("In-the-wild exploit noted"), "{md}");
}

#[test]
fn test_point_update_without_exploit_is_class_c_or_d() {
    let current = ChromeVersion::parse("159.0.8154.34").unwrap();
    let versions = vec![ChromeVersion::parse("159.0.8154.59").unwrap()];
    let report = chrome_watch::evaluate(current, &versions, None);
    assert!(report.update_available);
    assert_eq!(report.triage_class, "C/D");
    assert_eq!(report.target_days, Some(14));
}
