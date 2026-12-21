// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! `thoron-audit chrome-watch`: compares Chrome's current Stable Desktop version against `source/UPSTREAM.json`
//! and classifies any update using the triage table of `docs/security/SECURITY_RELEASES.md` (ROADMAP S.9).
//! It also lists the Stable security updates of an older major posted after the pinned build's date, taken as
//! 14 days before its first post (`CUT_BEFORE_POST_SECONDS`), whose fixes the pinned build may lack (ROADMAP
//! P2.39, issue #217).
//! Read-only and offline: reads local files fetched by the caller or CI workflow.

use std::collections::BTreeSet;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use regex::Regex;
use thoron_common::pyargs::{Opt, Parser};
use thoron_common::pyjson::{self, Map, Style, Value};

pub const DOC: &str = "\
Compare Chrome's latest Stable Desktop version against source/UPSTREAM.json (ROADMAP S.9).

Reads local files fetched by the caller or scheduled workflow (never touches the network itself):
  --upstream   path to source/UPSTREAM.json (default: source/UPSTREAM.json)
  --feed-json  JSON from versionhistory.googleapis.com (.../win64/channels/stable/versions)
  --blog-xml   optional Atom/RSS feed from chromereleases.googleblog.com for CVE and Class A detection, and for
               the Stable security updates of an older major posted after the pinned build (each with an issue
               title and body in the JSON, to check its fixes against the pinned build)
  --json       print structured JSON output
  --issue-body write a Markdown triage issue body to this path when an update is available
  --fail-on-update  exit with status 1 when a newer Chrome Stable version is available

Usage:
    thoron-audit chrome-watch --feed-json FILE [--upstream source/UPSTREAM.json] [--blog-xml FILE]
        [--json] [--issue-body FILE] [--fail-on-update]
";

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct ChromeVersion(pub u64, pub u64, pub u64, pub u64);

impl ChromeVersion {
    pub fn parse(text: &str) -> Option<ChromeVersion> {
        let mut parts = text.trim().split('.');
        let a = parts.next()?.parse::<u64>().ok()?;
        let b = parts.next()?.parse::<u64>().ok()?;
        let c = parts.next()?.parse::<u64>().ok()?;
        let d = parts.next()?.parse::<u64>().ok()?;
        if parts.next().is_some() {
            return None;
        }
        Some(ChromeVersion(a, b, c, d))
    }

    pub fn format(self) -> String {
        format!("{}.{}.{}.{}", self.0, self.1, self.2, self.3)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BlogMatch {
    pub title: String,
    pub published: String,
    pub link: String,
    pub cves: Vec<String>,
    pub exploited_in_wild: bool,
}

/// One row of a post's security fixes, without the reporter's credit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SecurityFix {
    pub severity: String,
    pub cve: String,
    pub bug: String,
    pub what: String,
}

/// A "Stable Channel Update for Desktop" post of a major older than the pinned one that lists CVEs, posted
/// after the pinned build's date (14 days before its first post), or with no dated post of the pinned build
/// in the feed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OlderStableUpdate {
    pub version: ChromeVersion,
    pub post: BlogMatch,
    pub fixes: Vec<SecurityFix>,
    pub issue_title: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WatchReport {
    pub current: ChromeVersion,
    pub latest: ChromeVersion,
    pub latest_same_major: Option<ChromeVersion>,
    pub update_available: bool,
    pub triage_class: String,
    pub target_days: Option<u32>,
    pub issue_title: Option<String>,
    pub blog: Option<BlogMatch>,
    /// How many posts the feed held; `None` without a feed. Zero means the feed could not be read.
    pub blog_entries: Option<usize>,
    /// How many of them have a date that can be read; zero fails the workflow's run.
    pub blog_entries_dated: Option<usize>,
    /// The date of the oldest post in the feed that names the pinned version.
    pub pin_published: Option<String>,
    pub older_stable: Vec<OlderStableUpdate>,
}

fn regex(cell: &'static OnceLock<Regex>, pattern: &str) -> &'static Regex {
    cell.get_or_init(|| Regex::new(pattern).expect("a valid regex"))
}

pub fn read_upstream_version(path: &Path) -> Result<ChromeVersion, String> {
    let text = fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let val = pyjson::loads(&text).map_err(|e| format!("{}: invalid JSON: {e}", path.display()))?;
    let version_str = val
        .get("chromium")
        .and_then(Value::as_str)
        .ok_or_else(|| format!("{}: missing string field \"chromium\"", path.display()))?;
    ChromeVersion::parse(version_str)
        .ok_or_else(|| format!("{}: invalid Chromium version {version_str:?}", path.display()))
}

pub fn read_feed_versions(path: &Path) -> Result<Vec<ChromeVersion>, String> {
    let text = fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let val = pyjson::loads(&text).map_err(|e| format!("{}: invalid JSON: {e}", path.display()))?;
    let Some(Value::List(items)) = val.get("versions") else {
        return Err(format!("{}: missing list field \"versions\"", path.display()));
    };
    let mut versions: Vec<ChromeVersion> = items
        .iter()
        .filter_map(|item| item.get("version").and_then(Value::as_str))
        .filter_map(ChromeVersion::parse)
        .collect();
    if versions.is_empty() {
        return Err(format!(
            "{}: no valid Chromium versions in \"versions\"",
            path.display()
        ));
    }
    versions.sort();
    versions.dedup();
    Ok(versions)
}

fn xml_tag_text(block: &str, tag: &str) -> String {
    let open = format!("<{tag}");
    let close = format!("</{tag}>");
    let Some(start) = block.find(&open) else {
        return String::new();
    };
    let after = &block[start + open.len()..];
    let Some(gt) = after.find('>') else {
        return String::new();
    };
    let body = &after[gt + 1..];
    let Some(end) = body.find(&close) else {
        return String::new();
    };
    body[..end].trim().to_string()
}

fn extract_alternate_link(block: &str) -> String {
    static ALT_LINK_1: OnceLock<Regex> = OnceLock::new();
    static ALT_LINK_2: OnceLock<Regex> = OnceLock::new();
    static PLAIN_LINK: OnceLock<Regex> = OnceLock::new();

    if let Some(c) = regex(
        &ALT_LINK_1,
        r#"<link[^>]*rel=["']alternate["'][^>]*href=["'](https?://[^"']+)["']"#,
    )
    .captures(block)
    {
        return c[1].to_string();
    }
    if let Some(c) = regex(
        &ALT_LINK_2,
        r#"<link[^>]*href=["'](https?://[^"']+)["'][^>]*rel=["']alternate["']"#,
    )
    .captures(block)
    {
        return c[1].to_string();
    }
    if let Some(c) = regex(&PLAIN_LINK, r#"<link>\s*(https?://[^<\s]+)\s*</link>"#).captures(block) {
        return c[1].to_string();
    }
    String::new()
}

/// The Atom `<entry>` or RSS `<item>` blocks of a feed.
fn entries(xml_text: &str) -> impl Iterator<Item = &str> {
    static ENTRY_RE: OnceLock<Regex> = OnceLock::new();
    regex(&ENTRY_RE, r"(?s)<(entry|item)\b[^>]*>.*?</(?:entry|item)>")
        .find_iter(xml_text)
        .map(|m| m.as_str())
}

fn read_entry(block: &str) -> BlogMatch {
    static CVE_RE: OnceLock<Regex> = OnceLock::new();
    static WILD_RE: OnceLock<Regex> = OnceLock::new();

    let cve_re = regex(&CVE_RE, r"CVE-\d{4}-\d{4,7}");
    let wild_re = regex(&WILD_RE, r"(?i)exploit[^.<]{0,80}in\s+the\s+wild");
    let published = {
        let p = xml_tag_text(block, "published");
        if p.is_empty() {
            xml_tag_text(block, "pubDate")
        } else {
            p
        }
    };
    BlogMatch {
        title: xml_tag_text(block, "title"),
        published,
        link: extract_alternate_link(block),
        cves: cve_re
            .find_iter(block)
            .map(|c| c.as_str().to_string())
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect(),
        exploited_in_wild: wild_re.is_match(block),
    }
}

/// Searches Atom `<entry>` or RSS `<item>` blocks for the Desktop post announcing `version`.
pub fn parse_blog_match(xml_text: &str, version: ChromeVersion) -> Option<BlogMatch> {
    let needle = version.format();
    let mut fallback = None;
    for block in entries(xml_text) {
        // Chrome's posts often name two builds as `160.0.8195.44/.45`, so the newest one is not written out.
        if !block.contains(&needle) && !named_versions(&post_text(block)).contains(&version) {
            continue;
        }
        let found = read_entry(block);
        if found.title.to_ascii_lowercase().contains("desktop") {
            return Some(found);
        }
        if fallback.is_none() {
            fallback = Some(found);
        }
    }
    fallback
}

/// The words of a post's content: the escaped HTML read once, its tags dropped (and with them the log link's
/// versions), white space collapsed.
fn post_text(block: &str) -> String {
    static TAG_RE: OnceLock<Regex> = OnceLock::new();
    let mut body = xml_tag_text(block, "content");
    if body.is_empty() {
        body = xml_tag_text(block, "description");
    }
    let html = body.replace("&lt;", "<").replace("&gt;", ">");
    regex(&TAG_RE, r"<[^>]*>")
        .replace_all(&html, " ")
        .replace("&amp;", "&")
        .replace("&nbsp;", " ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// The versions a post names, in order; Chrome's `160.0.8195.44/.45` and `160.0.8195.44/160.0.8195.45`
/// name two.
fn named_versions(text: &str) -> Vec<ChromeVersion> {
    static VERSION_RE: OnceLock<Regex> = OnceLock::new();
    let mut versions = Vec::new();
    let version_re = regex(
        &VERSION_RE,
        r"\b(\d+)\.(\d+)\.(\d+)\.(\d+)((?:/(?:\d+\.\d+\.\d+\.\d+|\.?\d+))*)",
    );
    for c in version_re.captures_iter(text) {
        let Some(first) = ChromeVersion::parse(&format!("{}.{}.{}.{}", &c[1], &c[2], &c[3], &c[4])) else {
            continue;
        };
        versions.push(first);
        for other in c[5].split('/').skip(1) {
            if let Some(full) = ChromeVersion::parse(other) {
                versions.push(full);
            } else if let Ok(last) = other.trim_start_matches('.').parse() {
                versions.push(ChromeVersion(first.0, first.1, first.2, last));
            }
        }
    }
    versions
}

/// Seconds since 1970 (UTC) of an Atom `published` (2026-12-17T11:38:19.438-08:00) or an RSS `pubDate`
/// (Thu, 17 Dec 2026 19:38:19 +0000).
pub fn published_seconds(text: &str) -> Option<i64> {
    static ATOM_RE: OnceLock<Regex> = OnceLock::new();
    static RSS_RE: OnceLock<Regex> = OnceLock::new();
    let atom = regex(
        &ATOM_RE,
        r"^(\d{4})-(\d{2})-(\d{2})T(\d{2}):(\d{2}):(\d{2})(?:\.\d+)?(?:Z|([+-])(\d{2}):(\d{2}))$",
    );
    let rss = regex(
        &RSS_RE,
        r"^(?:[A-Z][a-z]{2}, )?(\d{1,2}) (Jan|Feb|Mar|Apr|May|Jun|Jul|Aug|Sep|Oct|Nov|Dec) (\d{4}) (\d{2}):(\d{2}):(\d{2}) (?:GMT|UT|Z|([+-])(\d{2})(\d{2}))$",
    );
    let text = text.trim();
    let num = |m: Option<regex::Match>| m.map_or(0, |m| m.as_str().parse::<i64>().unwrap_or(0));
    // [year, month, day, hour, minute, second, offset hours, offset minutes] and the offset's sign.
    let (f, minus) = if let Some(c) = atom.captures(text) {
        let f = [1, 2, 3, 4, 5, 6, 8, 9].map(|i| num(c.get(i)));
        (f, c.get(7).is_some_and(|s| s.as_str() == "-"))
    } else {
        let c = rss.captures(text)?;
        let month = "JanFebMarAprMayJunJulAugSepOctNovDec".find(&c[2])? as i64 / 3 + 1;
        let f = [
            num(c.get(3)),
            month,
            num(c.get(1)),
            num(c.get(4)),
            num(c.get(5)),
            num(c.get(6)),
            num(c.get(8)),
            num(c.get(9)),
        ];
        (f, c.get(7).is_some_and(|s| s.as_str() == "-"))
    };
    let [y, m, d, hh, mm, ss, oh, om] = f;
    // Days since 1970-01-01 of a proleptic Gregorian date (Howard Hinnant's days_from_civil).
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * ((m + 9) % 12) + 2) / 5 + d - 1;
    let days = era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468;
    let offset = (oh * 60 + om) * 60;
    Some(days * 86_400 + hh * 3600 + mm * 60 + ss + if minus { offset } else { -offset })
}

/// The rows "[bug] Severity CVE-ID: what." of a post's security fixes. The credit after the row is left out,
/// and only plain characters of the description are kept, since it goes into a public issue.
fn security_fixes(text: &str) -> Vec<SecurityFix> {
    static ROW_RE: OnceLock<Regex> = OnceLock::new();
    static GH_RE: OnceLock<Regex> = OnceLock::new();
    regex(
        &ROW_RE,
        r"(?:\[\s*(\d+)\s*\]\s*)?\b(Critical|High|Medium|Low)\s+(CVE-\d{4}-\d{4,7})\s*:\s*([^.\[]{1,160})",
    )
    .captures_iter(text)
    .map(|c| SecurityFix {
        severity: c[2].to_string(),
        cve: c[3].to_string(),
        bug: c.get(1).map_or(String::new(), |m| m.as_str().to_string()),
        // GitHub would link `GH-123` to an issue of this repository.
        what: regex(&GH_RE, r"(?i)\bgh-")
            .replace_all(
                &c[4]
                    .split(" Reported by")
                    .next()
                    .unwrap_or_default()
                    .chars()
                    .filter(|ch| ch.is_ascii_alphanumeric() || " -,()/'+".contains(*ch))
                    .collect::<String>(),
                "GH ",
            )
            .trim()
            .to_string(),
    })
    .collect()
}

/// A build is cut before Chrome posts it, and the feed does not give the cut: the pinned build's date is taken
/// as this long before its first post.
const CUT_BEFORE_POST_SECONDS: i64 = 14 * 86_400;

/// The fixes table of a check issue stops here, below GitHub's limit on an issue's length.
const MAX_TABLE_ROWS: usize = 100;

/// The pinned build's first post date and the Stable security updates of an older major posted after the
/// pinned build's date (14 days before that post), the newest first; the workflow opens at most 5 a run. When no post in the feed names the pinned version, or its
/// date cannot be read, every such update in the feed counts: the feed cannot tell whether it came before the
/// pinned build (ROADMAP P2.39).
pub fn find_older_stable_updates(xml_text: &str, current: ChromeVersion) -> (Option<String>, Vec<OlderStableUpdate>) {
    let posts: Vec<(BlogMatch, String)> = entries(xml_text).map(|b| (read_entry(b), post_text(b))).collect();
    let pin_published = posts
        .iter()
        .filter(|(_, text)| named_versions(text).contains(&current))
        .map(|(post, _)| post.published.clone())
        .min_by_key(|p| published_seconds(p).unwrap_or(i64::MAX));
    let pin_seconds = pin_published.as_deref().and_then(published_seconds);
    let mut found: Vec<OlderStableUpdate> = Vec::new();
    for (post, text) in posts {
        let Some(&version) = named_versions(&text).first() else {
            continue;
        };
        let after_pin = match (pin_seconds, published_seconds(&post.published)) {
            (Some(pin), Some(at)) => at > pin - CUT_BEFORE_POST_SECONDS,
            _ => true,
        };
        if !post.title.eq_ignore_ascii_case("Stable Channel Update for Desktop")
            || version.0 >= current.0
            || post.cves.is_empty()
            || !after_pin
            || found.iter().any(|f| f.version == version)
        {
            continue;
        }
        found.push(OlderStableUpdate {
            version,
            issue_title: format!(
                "Security check: Chrome {} fixes against Chromium {}",
                version.format(),
                current.format()
            ),
            fixes: security_fixes(&text),
            post,
        });
    }
    found.sort_by_key(|f| std::cmp::Reverse(published_seconds(&f.post.published)));
    (pin_published, found)
}

pub fn evaluate(current: ChromeVersion, versions: &[ChromeVersion], blog_xml: Option<&str>) -> WatchReport {
    let latest = *versions.iter().max().expect("versions is non-empty");
    let latest_same_major = versions
        .iter()
        .copied()
        .filter(|v| v.0 == current.0 && *v > current)
        .max();
    let update_available = latest > current;
    let blog = if update_available {
        blog_xml.and_then(|xml| parse_blog_match(xml, latest))
    } else {
        None
    };

    let (triage_class, target_days) = if !update_available {
        ("none".to_string(), None)
    } else if blog.as_ref().is_some_and(|b| b.exploited_in_wild) {
        ("A".to_string(), Some(7))
    } else if latest.0 > current.0 {
        ("B".to_string(), Some(14))
    } else {
        ("C/D".to_string(), Some(14))
    };

    let issue_title = update_available.then(|| format!("Security release: Chromium {}", latest.format()));
    let (pin_published, older_stable) =
        blog_xml.map_or((None, Vec::new()), |xml| find_older_stable_updates(xml, current));

    WatchReport {
        current,
        latest,
        latest_same_major,
        update_available,
        triage_class,
        target_days,
        issue_title,
        blog,
        blog_entries: blog_xml.map(|xml| entries(xml).count()),
        blog_entries_dated: blog_xml.map(|xml| {
            entries(xml)
                .filter(|b| published_seconds(&read_entry(b).published).is_some())
                .count()
        }),
        pin_published,
        older_stable,
    }
}

/// The body of the issue that asks for the check of issue #217 on one older major's Stable update.
/// Only text of a known shape from the feed reaches this public issue: the feed comes over the network.
pub fn render_older_issue_body(report: &WatchReport, older: &OlderStableUpdate) -> String {
    let date = |d: &str| {
        if published_seconds(d).is_some() {
            d.to_string()
        } else {
            "unknown".into()
        }
    };
    let pin = report.current.format();
    let pin_dated = report
        .pin_published
        .as_deref()
        .filter(|d| published_seconds(d).is_some());
    // "After" only when both dates were read; otherwise the post was listed because the order is unknown.
    let when = if pin_dated.is_some() && published_seconds(&older.post.published).is_some() {
        format!(
            ", posted after the date taken for the Chromium build pinned in `source/UPSTREAM.json` ({} days before that build's first post, since a build is cut before Chrome posts it)",
            CUT_BEFORE_POST_SECONDS / 86_400
        )
    } else {
        ". From the feed the watch cannot tell whether this update came before or after the Chromium build pinned in `source/UPSTREAM.json`".into()
    };
    let pin_post = match (report.pin_published.as_deref(), pin_dated) {
        (_, Some(d)) => format!("posted {d}"),
        (Some(_), None) => "the date of its post cannot be read, so every such update in the feed is listed".into(),
        (None, _) => "no post in the feed names it, so every such update in the feed is listed".into(),
    };
    let link = ["https://", "http://"]
        .iter()
        .find_map(|scheme| older.post.link.strip_prefix(scheme))
        .and_then(|rest| rest.strip_prefix("chromereleases.googleblog.com/"))
        .filter(|path| path.chars().all(|c| c.is_ascii_alphanumeric() || "/._-".contains(c)));
    let mut lines = vec![
        format!(
            "Chrome Stable published a security update of an older major, Chrome {}{when}. A newer major does not always hold every fix of the older one yet. Please check each fix against the pinned build, as in issue #217.",
            older.version.0
        ),
        String::new(),
        format!("- **Pinned in `source/UPSTREAM.json`:** `{pin}` ({pin_post})"),
        format!("- **Older major's update:** `{}`", older.version.format()),
        "- **Chrome Releases post:** Stable Channel Update for Desktop".into(),
        format!("- **Post date (day 0 if a fix is missing):** {}", date(&older.post.published)),
    ];
    if let Some(path) = link {
        lines.push(format!(
            "- **Announcement link:** https://chromereleases.googleblog.com/{path}"
        ));
    }
    if older.post.exploited_in_wild {
        lines.push("- **In-the-wild exploit noted:** YES (Class A fast track - 7-day target)".into());
    }
    lines.push(format!(
        "- **CVEs listed ({}):** {}",
        older.post.cves.len(),
        older.post.cves.join(", ")
    ));
    if !older.fixes.is_empty() {
        lines.extend([
            String::new(),
            "| Severity | CVE | Bug | Fix |".into(),
            "|---|---|---|---|".into(),
        ]);
        for fix in older.fixes.iter().take(MAX_TABLE_ROWS) {
            lines.push(format!(
                "| {} | {} | {} | {} |",
                fix.severity, fix.cve, fix.bug, fix.what
            ));
        }
        if older.fixes.len() > MAX_TABLE_ROWS {
            lines.extend([
                String::new(),
                format!("and {} more in the post", older.fixes.len() - MAX_TABLE_ROWS),
            ]);
        }
    }
    lines.extend([
        String::new(),
        "## The check".into(),
        format!(
            "- For each bug, is its fix in the log of `{pin}` on Chromium's branch {}? If not, which tag of the branch is the first to hold it? The method is in `docs/security/SECURITY_RELEASES.md` section 2.",
            report.current.2
        ),
        "- A fix for a platform or part Thoron does not ship does not apply.".into(),
        "- Write the result here. A fix the pinned build lacks makes a security release (section 2 gives its class); when all are in, close this issue.".into(),
        String::new(),
    ]);
    lines.join("\n")
}

pub fn render_issue_body(report: &WatchReport) -> String {
    let mut lines = vec![
        "Chrome Stable Desktop has moved past the Chromium version pinned in `source/UPSTREAM.json`.".to_string(),
        String::new(),
        format!("- **Pinned in `source/UPSTREAM.json`:** `{}`", report.current.format()),
        format!("- **Latest Chrome Stable Desktop:** `{}`", report.latest.format()),
    ];
    if let Some(same) = report.latest_same_major {
        if same != report.latest {
            lines.push(format!(
                "- **Latest on Chromium {} branch:** `{}`",
                report.current.0,
                same.format()
            ));
        }
    }
    let target = match report.target_days {
        Some(days) => format!("{days} days (G2 target)"),
        None => "none".into(),
    };
    lines.push(format!(
        "- **Initial triage class:** Class `{}` ({target})",
        report.triage_class
    ));
    if let Some(blog) = &report.blog {
        if !blog.title.is_empty() {
            lines.push(format!("- **Chrome Releases post:** {}", blog.title));
        }
        if !blog.published.is_empty() {
            lines.push(format!("- **Post date (day 0):** {}", blog.published));
        }
        if !blog.link.is_empty() {
            lines.push(format!("- **Announcement link:** {}", blog.link));
        }
        if blog.exploited_in_wild {
            lines.push("- **In-the-wild exploit noted:** YES (Class A fast track - 7-day target)".into());
        }
        if !blog.cves.is_empty() {
            lines.push(format!(
                "- **CVEs listed ({}):** {}",
                blog.cves.len(),
                blog.cves.join(", ")
            ));
        } else {
            // An Early Stable post lists none: the issue must not read as a release without security fixes.
            lines.push("- **CVEs:** none in this post; check https://chromereleases.googleblog.com/ for CVEs and in-the-wild exploit notices".into());
        }
    } else {
        lines.push("- **Chrome Releases post:** check https://chromereleases.googleblog.com/ for CVEs and in-the-wild exploit notices".into());
    }
    lines.extend([
        String::new(),
        "## Next steps".into(),
        "- Confirm the triage class (A/B/C/D) using `docs/security/SECURITY_RELEASES.md` section 2.".into(),
        "- Check upstream (`Alex313031/thorium`, `gz83/thorium`) and test whether the patch series applies cleanly."
            .into(),
        "- Follow the fast-track checklist in `docs/security/SECURITY_RELEASES.md` section 3.".into(),
        String::new(),
    ]);
    lines.join("\n")
}

pub fn to_json(report: &WatchReport) -> Value {
    let mut map = Map::new();
    map.insert("current".into(), Value::from(report.current.format()));
    map.insert("latest".into(), Value::from(report.latest.format()));
    map.insert(
        "latest_same_major".into(),
        match report.latest_same_major {
            Some(v) => Value::from(v.format()),
            None => Value::Null,
        },
    );
    map.insert("update_available".into(), Value::Bool(report.update_available));
    map.insert("triage_class".into(), Value::from(report.triage_class.clone()));
    map.insert(
        "target_days".into(),
        match report.target_days {
            Some(d) => Value::Int(d.to_string()),
            None => Value::Null,
        },
    );
    map.insert(
        "issue_title".into(),
        match &report.issue_title {
            Some(t) => Value::from(t.clone()),
            None => Value::Null,
        },
    );
    if let Some(blog) = &report.blog {
        let mut bm = Map::new();
        bm.insert("title".into(), Value::from(blog.title.clone()));
        bm.insert("published".into(), Value::from(blog.published.clone()));
        bm.insert("link".into(), Value::from(blog.link.clone()));
        bm.insert("exploited_in_wild".into(), Value::Bool(blog.exploited_in_wild));
        bm.insert(
            "cves".into(),
            Value::List(blog.cves.iter().cloned().map(Value::from).collect()),
        );
        map.insert("blog".into(), Value::Map(bm));
    } else {
        map.insert("blog".into(), Value::Null);
    }
    map.insert(
        "blog_entries".into(),
        report.blog_entries.map_or(Value::Null, |n| Value::Int(n.to_string())),
    );
    map.insert(
        "blog_entries_dated".into(),
        report
            .blog_entries_dated
            .map_or(Value::Null, |n| Value::Int(n.to_string())),
    );
    map.insert(
        "pin_published".into(),
        report.pin_published.clone().map_or(Value::Null, Value::from),
    );
    let older = report.older_stable.iter().map(|o| {
        let mut om = Map::new();
        om.insert("version".into(), Value::from(o.version.format()));
        om.insert("published".into(), Value::from(o.post.published.clone()));
        om.insert(
            "cves".into(),
            Value::List(o.post.cves.iter().cloned().map(Value::from).collect()),
        );
        om.insert("issue_title".into(), Value::from(o.issue_title.clone()));
        om.insert("issue_body".into(), Value::from(render_older_issue_body(report, o)));
        Value::Map(om)
    });
    map.insert("older_stable_updates".into(), Value::List(older.collect()));
    Value::Map(map)
}

pub fn main(argv: &[String], out: &mut dyn Write, err: &mut dyn Write) -> i32 {
    let parser = Parser::new(
        "thoron-audit chrome-watch",
        DOC,
        vec![
            Opt::value("--upstream")
                .default("source/UPSTREAM.json")
                .help("path to source/UPSTREAM.json"),
            Opt::value("--feed-json")
                .required()
                .help("JSON file from Chrome versionhistory stable win64 endpoint"),
            Opt::value("--blog-xml").help("optional Atom/RSS feed file from Chrome Releases blog"),
            Opt::flag("--json").help("print machine-readable JSON"),
            Opt::value("--issue-body").help("write triage issue Markdown to this file when an update is available"),
            Opt::flag("--fail-on-update").help("exit with status 1 when a newer Stable version exists"),
        ],
    );
    let a = match parser.parse(argv) {
        Ok(a) => a,
        Err(stop) => return stop.write(out, err),
    };
    let upstream = PathBuf::from(a.get("--upstream").unwrap_or("source/UPSTREAM.json"));
    let feed = PathBuf::from(a.get("--feed-json").unwrap_or_default());
    let current = match read_upstream_version(&upstream) {
        Ok(v) => v,
        Err(msg) => {
            let _ = writeln!(err, "chrome-watch: {msg}");
            return 1;
        }
    };
    let versions = match read_feed_versions(&feed) {
        Ok(v) => v,
        Err(msg) => {
            let _ = writeln!(err, "chrome-watch: {msg}");
            return 1;
        }
    };
    let blog_text = match a.get("--blog-xml") {
        Some(p) => match fs::read_to_string(p) {
            Ok(text) => Some(text),
            Err(e) => {
                let _ = writeln!(err, "chrome-watch: {p}: {e}");
                return 1;
            }
        },
        None => None,
    };
    let report = evaluate(current, &versions, blog_text.as_deref());
    if let Some(body_path) = a.get("--issue-body") {
        if report.update_available {
            if let Err(e) = fs::write(body_path, render_issue_body(&report)) {
                let _ = writeln!(err, "chrome-watch: {body_path}: {e}");
                return 1;
            }
        }
    }
    if a.flag("--json") {
        let _ = writeln!(out, "{}", pyjson::dumps(&to_json(&report), Style::default().indent(1)));
    } else if !report.update_available {
        let _ = writeln!(
            out,
            "chrome-watch: up to date (pinned {}, latest stable {})",
            report.current.format(),
            report.latest.format()
        );
    } else {
        let _ = writeln!(
            out,
            "chrome-watch: UPDATE AVAILABLE - pinned {} -> latest stable {} (Class {})",
            report.current.format(),
            report.latest.format(),
            report.triage_class
        );
        if let Some(same) = report.latest_same_major {
            if same != report.latest {
                let _ = writeln!(
                    out,
                    "chrome-watch: latest on Chromium {} branch: {}",
                    report.current.0,
                    same.format()
                );
            }
        }
        if let Some(blog) = &report.blog {
            let _ = writeln!(
                out,
                "chrome-watch: {} CVE(s), exploited_in_wild={}",
                blog.cves.len(),
                blog.exploited_in_wild
            );
        }
    }
    if !a.flag("--json") {
        for older in &report.older_stable {
            let _ = writeln!(
                out,
                "chrome-watch: CHECK - Stable security update of an older major: Chrome {} ({} CVE(s)); check its fixes against {} (issue #217)",
                older.version.format(),
                older.post.cves.len(),
                report.current.format()
            );
        }
    }
    if report.update_available && a.flag("--fail-on-update") {
        1
    } else {
        0
    }
}
