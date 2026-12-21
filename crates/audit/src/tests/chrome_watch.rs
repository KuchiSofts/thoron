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

/// Chrome Releases' Atom feed (as the watch downloads it) cut down to two real posts: the early stable build
/// Thoron 0.1.11 pinned (2026-12-16) and the older major's Stable update of the next day (2026-12-17), which
/// fixed bugs the pinned build lacked (issue #217). The credits of the reporters are removed.
const FEED_2026_12_16_17: &str = r#"<?xml version="1.0" encoding="UTF-8"?><feed xmlns="http://www.w3.org/2005/Atom">
<entry><id>tag:blogger.com,1999:blog-8982037438137564684.post-1799192272816335091</id><published>2026-12-17T11:38:19.438-08:00</published><updated>2026-12-17T11:56:24.067-08:00</updated><category scheme="http://www.blogger.com/atom/ns#" term="Desktop Update"/><category scheme="http://www.blogger.com/atom/ns#" term="Stable updates"/><title type="text">Stable Channel Update for Desktop</title><content type="html">&lt;p&gt;&amp;nbsp;&lt;span&gt;&lt;span&gt;The Stable channel has been updated to 159.0.8154.112/.113 for Windows and&lt;/span&gt;&lt;span&gt; &lt;/span&gt;&lt;span&gt;Mac and &lt;/span&gt;&lt;/span&gt;&lt;span&gt;159.0.8154.112 to &lt;/span&gt;&lt;span&gt;&lt;span&gt;Linux which will roll out over the coming days/weeks. A full list of changes in this build is available in the &lt;a href="https://chromium.googlesource.com/chromium/src/+log/159.0.8154.108..159.0.8154.113?pretty=fuller&amp;amp;n=10000"&gt;Log&lt;/a&gt;&lt;/span&gt;&lt;/span&gt;&lt;/p&gt;&lt;h1&gt;&lt;span&gt;&lt;span&gt;Security Fixes and Rewards&lt;/span&gt;&lt;/span&gt;&lt;/h1&gt;&lt;p&gt;&lt;span&gt;&lt;span&gt;This update includes &lt;/span&gt;&lt;a href="https://chromereleases.googleblog.com/search/label/Stable%20updates"&gt;&lt;span&gt;16&lt;/span&gt;&lt;/a&gt;&lt;span&gt; security fixes. Please see the &lt;/span&gt;&lt;span&gt;Chrome Security Page&lt;/span&gt;&lt;span&gt; for more information.&lt;/span&gt;&lt;/span&gt;&lt;/p&gt;&lt;p&gt;&lt;span&gt;
&lt;span&gt;[N/A][&lt;/span&gt;&lt;a href="https://issues.chromium.org/issues/589815779"&gt;&lt;span&gt;589815779&lt;/span&gt;&lt;/a&gt;&lt;span&gt;] &lt;/span&gt;&lt;span&gt;Critical&lt;/span&gt;&lt;span&gt; &lt;/span&gt;&lt;span&gt;CVE-2026-155242&lt;/span&gt;&lt;span&gt;: Use after free in FileAPI. &lt;/span&gt;&lt;span&gt;Reported by [credit removed] on 2026-11-23&lt;/span&gt;&lt;span&gt;&lt;br /&gt;&lt;/span&gt;
&lt;span&gt;[N/A][&lt;/span&gt;&lt;a href="https://issues.chromium.org/issues/573566109"&gt;&lt;span&gt;573566109&lt;/span&gt;&lt;/a&gt;&lt;span&gt;] &lt;/span&gt;&lt;span&gt;High&lt;/span&gt;&lt;span&gt; &lt;/span&gt;&lt;span&gt;CVE-2026-155243&lt;/span&gt;&lt;span&gt;: Use after free in XML. &lt;/span&gt;&lt;span&gt;Reported by [credit removed] on 2026-10-14&lt;/span&gt;&lt;span&gt;&lt;br /&gt;&lt;/span&gt;
&lt;span&gt;[N/A][&lt;/span&gt;&lt;a href="https://issues.chromium.org/issues/576203568"&gt;&lt;span&gt;576203568&lt;/span&gt;&lt;/a&gt;&lt;span&gt;] &lt;/span&gt;&lt;span&gt;High&lt;/span&gt;&lt;span&gt; &lt;/span&gt;&lt;span&gt;CVE-2026-155244&lt;/span&gt;&lt;span&gt;: Incorrect authorization in Downloads. &lt;/span&gt;&lt;span&gt;Reported by [credit removed] on 2026-10-21&lt;/span&gt;&lt;span&gt;&lt;br /&gt;&lt;/span&gt;
&lt;span&gt;[N/A][&lt;/span&gt;&lt;a href="https://issues.chromium.org/issues/581362637"&gt;&lt;span&gt;581362637&lt;/span&gt;&lt;/a&gt;&lt;span&gt;] &lt;/span&gt;&lt;span&gt;High&lt;/span&gt;&lt;span&gt; &lt;/span&gt;&lt;span&gt;CVE-2026-155245&lt;/span&gt;&lt;span&gt;: Use after free in Paint. &lt;/span&gt;&lt;span&gt;Reported by [credit removed] on 2026-11-03&lt;/span&gt;&lt;span&gt;&lt;br /&gt;&lt;/span&gt;
&lt;span&gt;[TBD][&lt;/span&gt;&lt;a href="https://issues.chromium.org/issues/583365959"&gt;&lt;span&gt;583365959&lt;/span&gt;&lt;/a&gt;&lt;span&gt;] &lt;/span&gt;&lt;span&gt;High&lt;/span&gt;&lt;span&gt; &lt;/span&gt;&lt;span&gt;CVE-2026-155246&lt;/span&gt;&lt;span&gt;: Missing authorization in WebUI. &lt;/span&gt;&lt;span&gt;Reported by [credit removed] on 2026-11-08&lt;/span&gt;&lt;span&gt;&lt;br /&gt;&lt;/span&gt;
&lt;span&gt;[N/A][&lt;/span&gt;&lt;a href="https://issues.chromium.org/issues/588924711"&gt;&lt;span&gt;588924711&lt;/span&gt;&lt;/a&gt;&lt;span&gt;] &lt;/span&gt;&lt;span&gt;High&lt;/span&gt;&lt;span&gt; &lt;/span&gt;&lt;span&gt;CVE-2026-155247&lt;/span&gt;&lt;span&gt;: Use after free in Prerender. &lt;/span&gt;&lt;span&gt;Reported by [credit removed] on 2026-11-22&lt;/span&gt;&lt;span&gt;&lt;br /&gt;&lt;/span&gt;
&lt;span&gt;[TBD][&lt;/span&gt;&lt;a href="https://issues.chromium.org/issues/589455408"&gt;&lt;span&gt;589455408&lt;/span&gt;&lt;/a&gt;&lt;span&gt;] &lt;/span&gt;&lt;span&gt;High&lt;/span&gt;&lt;span&gt; &lt;/span&gt;&lt;span&gt;CVE-2026-155248&lt;/span&gt;&lt;span&gt;: Use after free in FileSystem. &lt;/span&gt;&lt;span&gt;Reported by [credit removed] on 2026-11-23&lt;/span&gt;&lt;span&gt;&lt;br /&gt;&lt;/span&gt;
&lt;span&gt;[N/A][&lt;/span&gt;&lt;a href="https://issues.chromium.org/issues/589800522"&gt;&lt;span&gt;589800522&lt;/span&gt;&lt;/a&gt;&lt;span&gt;] &lt;/span&gt;&lt;span&gt;High&lt;/span&gt;&lt;span&gt; &lt;/span&gt;&lt;span&gt;CVE-2026-155249&lt;/span&gt;&lt;span&gt;: Buffer overflow in Media. &lt;/span&gt;&lt;span&gt;Reported by [credit removed] on 2026-11-24&lt;/span&gt;&lt;span&gt;&lt;br /&gt;&lt;/span&gt;
&lt;span&gt;[N/A][&lt;/span&gt;&lt;a href="https://issues.chromium.org/issues/590196187"&gt;&lt;span&gt;590196187&lt;/span&gt;&lt;/a&gt;&lt;span&gt;] &lt;/span&gt;&lt;span&gt;High&lt;/span&gt;&lt;span&gt; &lt;/span&gt;&lt;span&gt;CVE-2026-155250&lt;/span&gt;&lt;span&gt;: Improper state validation in Storage. &lt;/span&gt;&lt;span&gt;Reported by [credit removed] on 2026-11-24&lt;/span&gt;&lt;span&gt;&lt;br /&gt;&lt;/span&gt;
&lt;span&gt;[N/A][&lt;/span&gt;&lt;a href="https://issues.chromium.org/issues/590196556"&gt;&lt;span&gt;590196556&lt;/span&gt;&lt;/a&gt;&lt;span&gt;] &lt;/span&gt;&lt;span&gt;High&lt;/span&gt;&lt;span&gt; &lt;/span&gt;&lt;span&gt;CVE-2026-155251&lt;/span&gt;&lt;span&gt;: Concurrent execution using shared resource with improper synchronization in Interstitials. &lt;/span&gt;&lt;span&gt;Reported by [credit removed] on 2026-11-24&lt;/span&gt;&lt;span&gt;&lt;br /&gt;&lt;/span&gt;
&lt;span&gt;[N/A][&lt;/span&gt;&lt;a href="https://issues.chromium.org/issues/590435429"&gt;&lt;span&gt;590435429&lt;/span&gt;&lt;/a&gt;&lt;span&gt;] &lt;/span&gt;&lt;span&gt;High&lt;/span&gt;&lt;span&gt; &lt;/span&gt;&lt;span&gt;CVE-2026-155252&lt;/span&gt;&lt;span&gt;: Integer overflow in Scroll. &lt;/span&gt;&lt;span&gt;Reported by [credit removed] on 2026-11-25&lt;/span&gt;&lt;span&gt;&lt;br /&gt;&lt;/span&gt;
&lt;span&gt;[TBD][&lt;/span&gt;&lt;a href="https://issues.chromium.org/issues/591440936"&gt;&lt;span&gt;591440936&lt;/span&gt;&lt;/a&gt;&lt;span&gt;] &lt;/span&gt;&lt;span&gt;High&lt;/span&gt;&lt;span&gt; &lt;/span&gt;&lt;span&gt;CVE-2026-155253&lt;/span&gt;&lt;span&gt;: Use after free in Browser. &lt;/span&gt;&lt;span&gt;Reported by [credit removed] on 2026-11-29&lt;/span&gt;&lt;span&gt;&lt;br /&gt;&lt;/span&gt;
&lt;span&gt;[N/A][&lt;/span&gt;&lt;a href="https://issues.chromium.org/issues/591885428"&gt;&lt;span&gt;591885428&lt;/span&gt;&lt;/a&gt;&lt;span&gt;] &lt;/span&gt;&lt;span&gt;High&lt;/span&gt;&lt;span&gt; &lt;/span&gt;&lt;span&gt;CVE-2026-155254&lt;/span&gt;&lt;span&gt;: Use after free in Layout. &lt;/span&gt;&lt;span&gt;Reported by [credit removed] on 2026-11-30&lt;/span&gt;&lt;span&gt;&lt;br /&gt;&lt;/span&gt;
&lt;span&gt;[N/A][&lt;/span&gt;&lt;a href="https://issues.chromium.org/issues/595879738"&gt;&lt;span&gt;595879738&lt;/span&gt;&lt;/a&gt;&lt;span&gt;] &lt;/span&gt;&lt;span&gt;High&lt;/span&gt;&lt;span&gt; &lt;/span&gt;&lt;span&gt;CVE-2026-155255&lt;/span&gt;&lt;span&gt;: Non-equivalent data transformation in TrustedWebActivities. &lt;/span&gt;&lt;span&gt;Reported by [credit removed] on 2026-12-11&lt;/span&gt;&lt;span&gt;&lt;br /&gt;&lt;/span&gt;
&lt;span&gt;[N/A][&lt;/span&gt;&lt;a href="https://issues.chromium.org/issues/593904839"&gt;&lt;span&gt;593904839&lt;/span&gt;&lt;/a&gt;&lt;span&gt;] &lt;/span&gt;&lt;span&gt;Medium&lt;/span&gt;&lt;span&gt; &lt;/span&gt;&lt;span&gt;CVE-2026-155256&lt;/span&gt;&lt;span&gt;: UI misrepresentation in Animation. &lt;/span&gt;&lt;span&gt;Reported by [credit removed] on 2026-12-06&lt;/span&gt;&lt;span&gt;&lt;br /&gt;&lt;/span&gt;
&lt;span&gt;[TBD][&lt;/span&gt;&lt;a href="https://issues.chromium.org/issues/553349383"&gt;&lt;span&gt;553349383&lt;/span&gt;&lt;/a&gt;&lt;span&gt;] &lt;/span&gt;&lt;span&gt;Low&lt;/span&gt;&lt;span&gt; &lt;/span&gt;&lt;span&gt;CVE-2026-155257&lt;/span&gt;&lt;span&gt;: Incorrect authorization in Scroll. &lt;/span&gt;&lt;span&gt;Reported by [credit removed] on 2026-08-27&lt;/span&gt;&lt;span&gt;&lt;br /&gt;&lt;/span&gt;
&lt;/span&gt;&lt;/p&gt;</content><link href="http://chromereleases.googleblog.com/2026/12/stable-channel-update-for-desktop_01147941507.html" rel="alternate" title="Stable Channel Update for Desktop" type="text/html"/></entry>
<entry><id>tag:blogger.com,1999:blog-8982037438137564684.post-4185942069378111590</id><published>2026-12-16T10:51:41.946-08:00</published><updated>2026-12-16T10:51:41.946-08:00</updated><category scheme="http://www.blogger.com/atom/ns#" term="Desktop Update"/><category scheme="http://www.blogger.com/atom/ns#" term="Early Stable Updates"/><title type="text">Early Stable Update for Desktop</title><content type="html">&lt;p&gt;&lt;span&gt;The Stable channel has been updated to &lt;/span&gt;&lt;span&gt;160.0.8195.44/.45&lt;/span&gt;&lt;span&gt; for Windows , Mac as &lt;/span&gt;&lt;span&gt;part of our early stable release to a &lt;span&gt;small percentage of users. &lt;/span&gt;A full list of changes in this build is available in the &lt;/span&gt;&lt;a href="https://chromium.googlesource.com/chromium/src/+log/159.0.8154.108..160.0.8195.44?pretty=fuller&amp;amp;n=10000"&gt;&lt;span&gt;log&lt;/span&gt;&lt;/a&gt;&lt;span&gt;.&lt;/span&gt;&lt;/p&gt;</content><link href="http://chromereleases.googleblog.com/2026/12/early-stable-update-for-desktop_0238121502.html" rel="alternate" title="Early Stable Update for Desktop" type="text/html"/></entry>
</feed>"#;

/// Chrome Stable's newest Windows version on 2026-12-17 to 2026-12-20 was the pinned one.
const VERSIONS_2026_12_17: &str =
    r#"{"versions": [{"version": "160.0.8195.45"}, {"version": "159.0.8154.112"}, {"version": "159.0.8154.108"}]}"#;

#[test]
fn test_older_major_stable_update_after_the_pinned_build_opens_a_check_issue() {
    let tmp = Temp::new("older-major");
    let upstream = tmp.0.join("UPSTREAM.json");
    let feed = tmp.0.join("feed.json");
    let blog = tmp.0.join("blog.xml");
    fs::write(&upstream, r#"{"chromium": "160.0.8195.45"}"#).unwrap();
    fs::write(&feed, VERSIONS_2026_12_17).unwrap();
    fs::write(&blog, FEED_2026_12_16_17).unwrap();
    let (code, out, err) = run(&[
        "--upstream",
        &upstream.display().to_string(),
        "--feed-json",
        &feed.display().to_string(),
        "--blog-xml",
        &blog.display().to_string(),
        "--json",
        "--fail-on-update",
    ]);
    assert_eq!(code, 0, "{out}{err}");
    assert!(out.contains("\"update_available\": false"), "{out}");
    assert!(
        out.contains("\"issue_title\": \"Security check: Chrome 159.0.8154.112 fixes against Chromium 160.0.8195.45\""),
        "{out}"
    );
    assert!(out.contains("issue #217"), "{out}");
}

fn older_of(xml: &str, pin: &str) -> chrome_watch::WatchReport {
    let versions = vec![ChromeVersion::parse("160.0.8195.45").unwrap()];
    chrome_watch::evaluate(ChromeVersion::parse(pin).unwrap(), &versions, Some(xml))
}

#[test]
fn test_check_issue_names_the_post_its_fixes_and_the_check_without_credits() {
    let report = older_of(FEED_2026_12_16_17, "160.0.8195.45");
    assert_eq!(report.pin_published.as_deref(), Some("2026-12-16T10:51:41.946-08:00"));
    assert_eq!(report.older_stable.len(), 1);
    let older = &report.older_stable[0];
    assert_eq!(older.version, ChromeVersion::parse("159.0.8154.112").unwrap());
    assert_eq!(older.post.cves.len(), 16);
    assert_eq!(older.fixes.len(), 16);
    let severities: Vec<&str> = older.fixes.iter().map(|f| f.severity.as_str()).collect();
    assert_eq!(severities.iter().filter(|s| **s == "High").count(), 13);
    assert_eq!(
        (severities[0], severities[14], severities[15]),
        ("Critical", "Medium", "Low")
    );
    let md = chrome_watch::render_older_issue_body(&report, older);
    for want in [
        "Chrome 159, posted after the date taken for the Chromium build pinned",
        "issue #217",
        "`160.0.8195.45` (posted 2026-12-16T10:51:41.946-08:00)",
        "`159.0.8154.112`",
        "2026-12-17T11:38:19.438-08:00",
        "https://chromereleases.googleblog.com/2026/12/stable-channel-update-for-desktop_01147941507.html",
        "| High | CVE-2026-155244 | 576203568 | Incorrect authorization in Downloads |",
        "| High | CVE-2026-155251 | 590196556 | Concurrent execution using shared resource with improper synchronization in Interstitials |",
        "| Low | CVE-2026-155257 | 553349383 | Incorrect authorization in Scroll |",
        "Chromium's branch 8195",
        "`docs/security/SECURITY_RELEASES.md` section 2",
    ] {
        assert!(md.contains(want), "{want}\n{md}");
    }
    assert!(!md.contains("Reported") && !md.contains("credit"), "{md}");
}

#[test]
fn test_newer_or_same_major_or_other_stable_posts_open_no_check_issue() {
    // The 2026-12-17 post is of the same major as a 159 pin, and of a newer major than a 158 pin.
    assert!(older_of(FEED_2026_12_16_17, "159.0.8154.59").older_stable.is_empty());
    assert!(older_of(FEED_2026_12_16_17, "158.0.8127.138").older_stable.is_empty());
    // Extended Stable is not the post of Chrome Stable.
    let extended = FEED_2026_12_16_17.replace(
        "<title type=\"text\">Stable Channel Update for Desktop",
        "<title type=\"text\">Extended Stable Update for Desktop",
    );
    assert!(older_of(&extended, "160.0.8195.45").older_stable.is_empty());
}

#[test]
fn test_older_major_post_before_the_pinned_builds_date_opens_no_check_issue() {
    // The pinned build's date is taken as 14 days before its first post (the post of 2026-12-16), since
    // a build is cut before it is posted: 159.0.8154.107 came out the day before 160.0.8195.45's post.
    let at = |published: &str| {
        let feed = FEED_2026_12_16_17.replace("2026-12-17T11:38:19.438-08:00", published);
        older_of(&feed, "160.0.8195.45").older_stable.len()
    };
    assert_eq!(at("2026-12-01T10:51:41.946-08:00"), 0, "15 days before the pin's post");
    assert_eq!(at("2026-12-15T10:51:41.946-08:00"), 1, "1 day before the pin's post");
    // Compared in UTC: as text the first sorts after the second, but it is before the gate and the second after.
    assert_eq!(at("2026-12-02T18:00:00Z"), 0);
    assert_eq!(at("2026-12-02T11:00:00-08:00"), 1);
}

#[test]
fn test_json_counts_the_feed_entries_so_an_empty_feed_is_seen() {
    let tmp = Temp::new("entries");
    let upstream = tmp.0.join("UPSTREAM.json");
    let feed = tmp.0.join("feed.json");
    let blog = tmp.0.join("blog.xml");
    let empty = tmp.0.join("empty.xml");
    fs::write(&upstream, r#"{"chromium": "160.0.8195.45"}"#).unwrap();
    fs::write(&feed, VERSIONS_2026_12_17).unwrap();
    fs::write(&blog, FEED_2026_12_16_17).unwrap();
    fs::write(&empty, "<html>not a feed</html>").unwrap();
    let undated = tmp.0.join("undated.xml");
    fs::write(
        &undated,
        FEED_2026_12_16_17.replace("<published>2026-12-1", "<published>someday 2026-12-1"),
    )
    .unwrap();
    let json = |extra: &[&str]| {
        let (up, fe) = (upstream.display().to_string(), feed.display().to_string());
        let mut args = vec!["--upstream", &up, "--feed-json", &fe, "--json"];
        args.extend_from_slice(extra);
        run(&args).1
    };
    let (b, e, u) = (
        blog.display().to_string(),
        empty.display().to_string(),
        undated.display().to_string(),
    );
    let read = json(&["--blog-xml", &b]);
    assert!(
        read.contains("\"blog_entries\": 2") && read.contains("\"blog_entries_dated\": 2"),
        "{read}"
    );
    assert!(json(&["--blog-xml", &e]).contains("\"blog_entries_dated\": 0"));
    let no_dates = json(&["--blog-xml", &u]);
    assert!(
        no_dates.contains("\"blog_entries\": 2") && no_dates.contains("\"blog_entries_dated\": 0"),
        "{no_dates}"
    );
    assert!(json(&[]).contains("\"blog_entries_dated\": null"));
}

fn entry(published: &str, title: &str, link: &str, content: &str) -> String {
    format!(
        "<entry><published>{published}</published><title type=\"text\">{title}</title><content type=\"html\">{content}</content><link href=\"{link}\" rel=\"alternate\" type=\"text/html\"/></entry>"
    )
}

const PIN_POST: &str = "The Stable channel has been updated to 160.0.8195.44/.45 for Windows";
const BLOG: &str = "https://chromereleases.googleblog.com/2026/12/post.html";

#[test]
fn test_every_older_major_update_is_listed_newest_first() {
    let mut feed = String::from("<feed>");
    feed += &entry(
        "2026-12-16T10:51:41.946-08:00",
        "Early Stable Update for Desktop",
        BLOG,
        PIN_POST,
    );
    for day in 17..24 {
        let text = format!("The Stable channel has been updated to 159.0.8154.1{day} for Windows. [ 1{day} ] High CVE-2026-100{day}: Use after free in Media.");
        feed += &entry(
            &format!("2026-12-{day}T10:00:00-08:00"),
            "Stable Channel Update for Desktop",
            BLOG,
            &text,
        );
    }
    feed += "</feed>";
    let report = older_of(&feed, "160.0.8195.45");
    let versions: Vec<String> = report.older_stable.iter().map(|o| o.version.format()).collect();
    // The workflow opens at most 5 issues a run; the JSON lists them all.
    assert_eq!(
        versions,
        [
            "159.0.8154.123",
            "159.0.8154.122",
            "159.0.8154.121",
            "159.0.8154.120",
            "159.0.8154.119",
            "159.0.8154.118",
            "159.0.8154.117"
        ]
    );
}

#[test]
fn test_fixes_table_stops_at_100_rows() {
    let rows: String = (0..105)
        .map(|n| format!(" [ {n} ] High CVE-2026-{:05}: Use after free in Media.", 20000 + n))
        .collect();
    let mut feed = String::from("<feed>");
    feed += &entry(
        "2026-12-16T10:51:41.946-08:00",
        "Early Stable Update for Desktop",
        BLOG,
        PIN_POST,
    );
    feed += &entry(
        "2026-12-17T10:00:00-08:00",
        "Stable Channel Update for Desktop",
        BLOG,
        &format!("The Stable channel has been updated to 159.0.8154.112 for Windows.{rows}"),
    );
    feed += "</feed>";
    let report = older_of(&feed, "160.0.8195.45");
    assert_eq!(report.older_stable[0].fixes.len(), 105);
    let md = chrome_watch::render_older_issue_body(&report, &report.older_stable[0]);
    assert_eq!(md.lines().filter(|l| l.starts_with("| High |")).count(), 100, "{md}");
    assert!(md.contains("and 5 more in the post"), "{md}");
}

#[test]
fn test_security_release_issue_points_to_the_post_when_it_lists_no_cve() {
    // An Early Stable post lists no CVE: the issue must not read as a release without security fixes.
    let current = ChromeVersion::parse("160.0.8195.19").unwrap();
    let versions = vec![ChromeVersion::parse("160.0.8195.45").unwrap()];
    let report = chrome_watch::evaluate(current, &versions, Some(FEED_2026_12_16_17));
    let md = chrome_watch::render_issue_body(&report);
    assert!(md.contains("Early Stable Update for Desktop"), "{md}");
    assert!(
        md.contains("check https://chromereleases.googleblog.com/ for CVEs"),
        "{md}"
    );
}

#[test]
fn test_hostile_feed_text_reaches_no_issue_and_a_post_without_cve_opens_nothing() {
    let mut feed = String::from("<feed>");
    feed += &entry(
        "2026-12-16T10:51:41.946-08:00",
        "Early Stable Update for Desktop",
        BLOG,
        PIN_POST,
    );
    feed += &entry(
        "2026-12-18T10:00:00-08:00",
        "Stable Channel Update for Desktop",
        "https://evil.example/2026/12/post.html",
        "The Stable channel has been updated to 159.0.8154.120 for Windows. [ 123456789 ] High CVE-2026-0001: Use after free in @user | GH-123 &lt;img src=x&gt; Media. [ 223456789 ] Medium CVE-2026-0002: Heap overflow in [x](http://evil.example) Media.",
    );
    // The same version again: one issue.
    feed += &entry(
        "2026-12-18T09:00:00-08:00",
        "Stable Channel Update for Desktop",
        BLOG,
        "The Stable channel has been updated to 159.0.8154.120 for Windows. [ 1 ] Low CVE-2026-0003: Bad in Media.",
    );
    feed += &entry(
        "yesterday",
        "Stable Channel Update for Desktop",
        "javascript:alert(1)",
        "The Stable channel has been updated to 159.0.8154.121 for Windows. [ 2 ] High CVE-2026-0004: Bad in Paint.",
    );
    feed += &entry(
        "2026-12-19T10:00:00-08:00",
        "Stable Channel Update for Desktop",
        BLOG,
        "The Stable channel has been updated to 159.0.8154.122 for Windows. No security fixes.",
    );
    feed += "</feed>";
    let report = older_of(&feed, "160.0.8195.45");
    let versions: Vec<String> = report.older_stable.iter().map(|o| o.version.format()).collect();
    assert_eq!(versions, ["159.0.8154.120", "159.0.8154.121"]);
    for older in &report.older_stable {
        let md = chrome_watch::render_older_issue_body(&report, older);
        assert!(
            !md.contains('@') && !md.contains("<img") && !md.contains("evil"),
            "{md}"
        );
        assert!(!md.to_ascii_uppercase().contains("GH-"), "{md}");
        assert!(!md.contains("javascript"), "{md}");
        for row in md.lines().filter(|l| l.starts_with("| ")) {
            assert_eq!(row.matches('|').count(), 5, "{row}");
        }
        for (i, _) in md.match_indices("http") {
            assert!(md[i..].starts_with("https://chromereleases.googleblog.com/"), "{md}");
        }
    }
    let unknown = chrome_watch::render_older_issue_body(&report, &report.older_stable[1]);
    assert!(unknown.contains("(day 0 if a fix is missing):** unknown"), "{unknown}");
    assert!(!unknown.contains(", posted after"), "{unknown}");
}

#[test]
fn test_a_pin_post_date_that_does_not_parse_does_not_say_after() {
    let feed = FEED_2026_12_16_17.replace(
        "<published>2026-12-16T10:51:41.946-08:00</published>",
        "<published>yesterday</published>",
    );
    let report = older_of(&feed, "160.0.8195.45");
    assert_eq!(report.pin_published.as_deref(), Some("yesterday"));
    let md = chrome_watch::render_older_issue_body(&report, &report.older_stable[0]);
    assert!(
        md.contains("cannot tell whether this update came before or after the Chromium build pinned"),
        "{md}"
    );
    assert!(!md.contains(", posted after"), "{md}");
}

#[test]
fn test_long_form_version_pair_names_both_builds_and_no_other() {
    let long = FEED_2026_12_16_17.replace("160.0.8195.44/.45", "160.0.8195.44/160.0.8195.45");
    assert_eq!(
        older_of(&long, "160.0.8195.45").pin_published.as_deref(),
        Some("2026-12-16T10:51:41.946-08:00")
    );
    assert_eq!(older_of(&long, "160.0.8195.160").pin_published, None);
}

#[test]
fn test_security_release_finds_a_post_that_names_the_version_only_in_short_form() {
    // Chrome Stable moved to 160.0.8195.45, which its post names only as 160.0.8195.44/.45 (issue #160).
    let current = ChromeVersion::parse("160.0.8195.19").unwrap();
    let versions = vec![ChromeVersion::parse("160.0.8195.45").unwrap()];
    let report = chrome_watch::evaluate(current, &versions, Some(FEED_2026_12_16_17));
    assert_eq!(
        report.blog.as_ref().map(|b| b.title.as_str()),
        Some("Early Stable Update for Desktop")
    );
    // Had that post noted an exploit in the wild, the watch must see it: class A.
    let wild = FEED_2026_12_16_17.replace(
        "small percentage of users. &lt;/span&gt;",
        "small percentage of users. Google is aware that an exploit for CVE-2026-0005 exists in the wild. &lt;/span&gt;",
    );
    let report = chrome_watch::evaluate(current, &versions, Some(&wild));
    assert_eq!(report.triage_class, "A");
    assert_eq!(report.blog.unwrap().cves, ["CVE-2026-0005"]);
}

#[test]
fn test_pin_no_post_names_counts_every_older_major_update_in_the_feed() {
    let report = older_of(FEED_2026_12_16_17, "160.0.8195.80");
    assert_eq!(report.pin_published, None);
    assert_eq!(report.older_stable.len(), 1);
    assert_eq!(
        report.older_stable[0].issue_title,
        "Security check: Chrome 159.0.8154.112 fixes against Chromium 160.0.8195.80"
    );
    let md = chrome_watch::render_older_issue_body(&report, &report.older_stable[0]);
    assert!(md.contains("no post in the feed names it"), "{md}");
    assert!(
        md.contains("cannot tell whether this update came before or after the Chromium build pinned"),
        "{md}"
    );
    assert!(!md.contains(", posted after"), "{md}");
}

#[test]
fn test_rss_feed_gives_the_same_check() {
    let rss = FEED_2026_12_16_17
        .replace("<entry>", "<item>")
        .replace("</entry>", "</item>")
        .replace("<content type=\"html\">", "<description>")
        .replace("</content>", "</description>")
        .replace(
            "<published>2026-12-17T11:38:19.438-08:00</published>",
            "<pubDate>Thu, 17 Dec 2026 19:38:19 +0000</pubDate>",
        )
        .replace(
            "<published>2026-12-16T10:51:41.946-08:00</published>",
            "<pubDate>Wed, 16 Dec 2026 18:51:41 +0000</pubDate>",
        );
    let report = older_of(&rss, "160.0.8195.45");
    assert_eq!(report.pin_published.as_deref(), Some("Wed, 16 Dec 2026 18:51:41 +0000"));
    assert_eq!(report.older_stable.len(), 1);
    assert_eq!(report.older_stable[0].fixes.len(), 16);
}

#[test]
fn test_rss_plain_link_reaches_both_issues() {
    let item = |date: &str, title: &str, url: &str, text: &str| {
        format!("<item><pubDate>{date}</pubDate><title>{title}</title><description>{text}</description><link>{url}</link></item>")
    };
    let pin_url = "https://chromereleases.googleblog.com/2026/12/early-stable-update-for-desktop_0238121502.html";
    let old_url = "https://chromereleases.googleblog.com/2026/12/stable-channel-update-for-desktop_01147941507.html";
    let rss = format!(
        "<rss><channel>{}{}</channel></rss>",
        item("Thu, 17 Dec 2026 19:38:19 +0000", "Stable Channel Update for Desktop", old_url,
            "The Stable channel has been updated to 159.0.8154.112/.113 for Windows. [ 576203568 ] High CVE-2026-155244: Incorrect authorization in Downloads."),
        item("Wed, 16 Dec 2026 18:51:41 +0000", "Early Stable Update for Desktop", pin_url, PIN_POST),
    );
    let current = ChromeVersion::parse("160.0.8195.19").unwrap();
    let versions = vec![ChromeVersion::parse("160.0.8195.45").unwrap()];
    let main = chrome_watch::render_issue_body(&chrome_watch::evaluate(current, &versions, Some(&rss)));
    assert!(main.contains(&format!("- **Announcement link:** {pin_url}")), "{main}");
    let report = older_of(&rss, "160.0.8195.45");
    let md = chrome_watch::render_older_issue_body(&report, &report.older_stable[0]);
    assert!(md.contains(&format!("- **Announcement link:** {old_url}")), "{md}");
}

#[test]
fn test_published_seconds_reads_atom_and_rss_dates_in_utc() {
    let atom = chrome_watch::published_seconds("2026-12-17T11:38:19.438-08:00");
    assert_eq!(atom, chrome_watch::published_seconds("Thu, 17 Dec 2026 19:38:19 +0000"));
    assert_eq!(atom, chrome_watch::published_seconds("2026-12-17T19:38:19Z"));
    assert_eq!(chrome_watch::published_seconds("1970-01-01T00:00:00Z"), Some(0));
    assert_eq!(
        chrome_watch::published_seconds("2000-03-01T00:00:00Z"),
        Some(951_868_800)
    );
    assert_eq!(
        chrome_watch::published_seconds("Thu, 17 Dec 2026 19:38:19 +0000 evil"),
        None
    );
    assert_eq!(chrome_watch::published_seconds("yesterday"), None);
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
