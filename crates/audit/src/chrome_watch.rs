// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! `thoron-audit chrome-watch`: compares Chrome's current Stable Desktop version against `source/UPSTREAM.json`
//! and classifies any update using the triage table of `docs/security/SECURITY_RELEASES.md` (ROADMAP S.9).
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
  --blog-xml   optional Atom/RSS feed from chromereleases.googleblog.com for CVE and Class A detection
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

/// Searches Atom `<entry>` or RSS `<item>` blocks for the Desktop post announcing `version`.
pub fn parse_blog_match(xml_text: &str, version: ChromeVersion) -> Option<BlogMatch> {
    static ENTRY_RE: OnceLock<Regex> = OnceLock::new();
    static CVE_RE: OnceLock<Regex> = OnceLock::new();
    static WILD_RE: OnceLock<Regex> = OnceLock::new();

    let needle = version.format();
    let entry_re = regex(&ENTRY_RE, r"(?s)<(entry|item)\b[^>]*>.*?</(?:entry|item)>");
    let cve_re = regex(&CVE_RE, r"CVE-\d{4}-\d{4,7}");
    let wild_re = regex(&WILD_RE, r"(?i)exploit[^.<]{0,80}in\s+the\s+wild");

    let mut fallback = None;
    for m in entry_re.find_iter(xml_text) {
        let block = m.as_str();
        if !block.contains(&needle) {
            continue;
        }
        let title = xml_tag_text(block, "title");
        let published = {
            let p = xml_tag_text(block, "published");
            if p.is_empty() {
                xml_tag_text(block, "pubDate")
            } else {
                p
            }
        };
        let link = extract_alternate_link(block);
        let cves: Vec<String> = cve_re
            .find_iter(block)
            .map(|c| c.as_str().to_string())
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect();
        let exploited_in_wild = wild_re.is_match(block);
        let found = BlogMatch {
            title: title.clone(),
            published,
            link,
            cves,
            exploited_in_wild,
        };
        if title.to_ascii_lowercase().contains("desktop") {
            return Some(found);
        }
        if fallback.is_none() {
            fallback = Some(found);
        }
    }
    fallback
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

    WatchReport {
        current,
        latest,
        latest_same_major,
        update_available,
        triage_class,
        target_days,
        issue_title,
        blog,
    }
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
    if report.update_available && a.flag("--fail-on-update") {
        1
    } else {
        0
    }
}
