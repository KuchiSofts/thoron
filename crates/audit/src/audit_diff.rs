// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! Security audit of everything a revision ADDS relative to a base revision.
//!
//! Run before every upstream merge and before every release:
//! ```text
//!     thoron-audit audit-diff REPO BASE TARGET [--section files|hosts|patterns|security|all]
//!                             [--json] [--strict]
//! ```
//! --strict exits 1 when non-image binaries, submodule changes, .gitmodules changes, CI workflow changes
//! or high-risk patterns are added; every such finding needs a human review.
//!
//! Robustness (hostile input is expected here): the file list comes from `git diff --raw -z`, file
//! contents are read by blob id (never by path, never through the user's diff/textconv settings),
//! added lines of modified files come from a blob-to-blob diff parsed by hunk line counts, and text is
//! split on "\n" only.

use std::collections::{BTreeSet, HashMap};
use std::io::{Read, Write};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{LazyLock, Mutex};

use crate::py::{list, repr};

use crate::help::AUDIT_DIFF_DESCRIPTION;
use crate::py::{decode_replace, head, lower, split, strip, thousands, PyError};
use crate::pyre::{Re, Text};
use crate::url::parse_http;
use thoron_common::pyargs::{Namespace, Opt, Parser};
use thoron_common::pyjson::{self, Style, Value};

/// Huge, non-executable translation data; skipped to keep reports readable.
static SKIP_TEXT_RE: LazyLock<Re> = LazyLock::new(|| Re::new(r"\.xtb$|/translations/"));
const IMAGE_MAGIC: [(&str, &[&[u8]]); 9] = [
    (".png", &[b"\x89PNG\r\n\x1a\n"]),
    (".ico", &[b"\x00\x00\x01\x00"]),
    (".icns", &[b"icns"]),
    (".jpg", &[b"\xff\xd8\xff"]),
    (".jpeg", &[b"\xff\xd8\xff"]),
    (".gif", &[b"GIF87a", b"GIF89a"]),
    (".bmp", &[b"BM"]),
    (".webp", &[b"RIFF"]),
    (".xcf", &[b"gimp xcf"]),
];
pub const SUBMODULE_MODE: &str = "160000";
pub const REGULAR_OR_LINK: [&str; 3] = ["100644", "100755", "120000"];

static BENIGN_HOSTS_RE: LazyLock<Re> = LazyLock::new(|| {
    Re::new(concat!(
        r"^example\.(com|org|net)$|(^|\.)(chromium\.org|googlesource\.com|google\.com|googleapis\.com|",
        r"gstatic\.com|docs\.github\.com|thorium\.rocks|w3\.org|mozilla\.org|apache\.org|",
        r"gnu\.org|freedesktop\.org|microsoft\.com|apple\.com|chrome\.com|youtube\.com|wikipedia\.org|",
        r"llvm\.org|creativecommons\.org|opensource\.org|python\.org|kernel\.org|debian\.org|ubuntu\.com|",
        r"fedoraproject\.org|archlinux\.org|android\.com|crbug\.com|chromestatus\.com|webkit\.org|",
        r"whatwg\.org|ietf\.org|unicode\.org)$|^(localhost|127\.0\.0\.1)$",
    ))
});
/// Hosts where anyone can publish content: reported with the owner/bucket unless the owner is trusted.
const GITHUB_CONTENT_HOSTS: [&str; 7] = [
    "github.com",
    "raw.githubusercontent.com",
    "objects.githubusercontent.com",
    "gist.github.com",
    "gist.githubusercontent.com",
    "codeload.github.com",
    "user-images.githubusercontent.com",
];
const TRUSTED_GITHUB_OWNERS: [&str; 13] = [
    "alex313031",
    "gz83",
    "hocheung-chromium",
    "kuchisofts",
    "gorhill",
    "chromium",
    "google",
    "ungoogled-software",
    "bromite",
    "uazo",
    "iridium-browser",
    "grapheneos",
    "libjxl",
];
static GOOGLE_STORAGE_RE: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"(^|\.)(storage|commondatastorage)\.googleapis\.com$"));
const GOOGLE_FILE_HOSTS: [&str; 3] = ["docs.google.com", "drive.google.com", "sites.google.com"];

static URL_RE: LazyLock<Re> = LazyLock::new(|| Re::new(r#"(?i)\b(?:https?|ftp|wss?)://([^\s\"'<>()\\`]+)"#));
static IP_RE: LazyLock<Re> = LazyLock::new(|| Re::new(r"\b(?:\d{1,3}\.){3}\d{1,3}\b"));
static NON_PUBLIC_IP_RE: LazyLock<Re> = LazyLock::new(|| {
    Re::anchored(r"^(127\.|0\.|10\.|192\.168\.|255\.|1\.0\.0\.|2\.0\.0\.|8\.8\.|1\.1\.1\.1|9\.9\.9\.9)")
});
static VERSION_CONTEXT_RE: LazyLock<Re> = LazyLock::new(|| Re::new(r"version|VERSION|\.\d+\.\d+\.\d+\.\d"));

/// The categories of suspicious added lines, in report order; `adult_content` comes last.
pub const PATTERNS: [(&str, &str); 9] = [
    (
        "remote_exec",
        concat!(
            r"(?i)\b(curl|wget)\b[^|\n]*\|\s*(sudo\s+(-\S+\s+)*)?(ba|z|da|k)?sh\b|\b(ba|z)?sh\s+<\(\s*(curl|wget)\b|",
            r"\b(iex|invoke-expression)\b|\b(irm|iwr|invoke-restmethod|invoke-webrequest)\b|",
            r"\.download(string|file|data)\s*\(|start-bitstransfer|certutil(\.exe)?\s+-urlcache|",
            r"\bbitsadmin\b|\bmshta(\.exe)?\b|regsvr32[^\n]*/i:https?",
        ),
    ),
    (
        "encoded_payload",
        r"(?i)frombase64string|base64\s+(-d|--decode)\b|\batob\(|[A-Za-z0-9+/]{200,}={0,2}",
    ),
    (
        "dynamic_code",
        concat!(
            r"\beval\s*\(|\bnew Function\(|\bexec\s*\(\s*(compile|base64)|__import__\(|",
            r"shell\s*=\s*True|\bos\.system\(|",
            r"(?i:powershell(\.exe)?[^\n]*\s-(e|ec|enc|encodedcommand)\s+[A-Za-z0-9+/=]{20,})",
        ),
    ),
    (
        "persistence",
        concat!(
            r"(?i)currentversion\\+run(once)?\b|\bschtasks(\.exe)?\b|register-scheduledtask|",
            r"new-scheduledtask|\bcrontab\b|/etc/cron|systemctl\s+(--user\s+)?enable|launchagents|",
            r"launchdaemons|(~|\$home|\$\{home\})/\.(bashrc|profile|bash_profile|zshrc)|",
            r"/etc/profile\.d/|\.config/autostart|/etc/sudoers|sudoers\.d|shell:startup",
        ),
    ),
    (
        "security_disabled",
        concat!(
            r"--no-sandbox|disable-web-security|--disable-site-isolation|ignore-certificate-errors|",
            r#"allow-running-insecure-content|disable-features=[^\"']*(SafeBrowsing|SitePerProcess|IsolateOrigins)|"#,
            r"--remote-debugging-(port|address)|unsafely-treat-insecure",
        ),
    ),
    (
        "credentials",
        concat!(
            r"AIza[0-9A-Za-z_-]{35}|-----BEGIN [A-Z ]*PRIVATE KEY|client_secret|",
            r#"password\s*=\s*['\"][^'\"]+|token\s*=\s*['\"][A-Za-z0-9]{16,}"#,
        ),
    ),
    (
        "mining_telemetry",
        concat!(
            r"(?i)coinhive|cryptonight|xmrig|stratum\+tcp|\bmonero\b|mixpanel|segment\.io|",
            r"api\.amplitude|sentry\.io|posthog|telemetry\.[a-z]",
        ),
    ),
    (
        "self_update",
        r"(?i)(update|download)(er)?_?(url|server|endpoint)|\bomaha\b|kUpdateURL",
    ),
    // Every chrome://flags entry and every switch named by a string: each is a behaviour someone can turn on.
    (
        "flags_switches",
        concat!(
            r"\b(SINGLE|MULTI|FEATURE|FEATURE_WITH_PARAMS)_VALUE_TYPE\(|",
            r#"\b(HasSwitch|AppendSwitch(ASCII|Native|Path)?)\(\s*\"[^\"]+\""#,
        ),
    ),
];
/// Content standards: adult/NSFW terms and sites. Stored ROT13-encoded so the repository never contains these
/// words in plain text; decoded when first used.
const ADULT_TERMS_ROT13: [&str; 19] = [
    "lvss",
    "r621",
    "r926",
    "shenssvavgl",
    "vaxohaal",
    "fbshel",
    "ehyr ?34",
    "uragnv",
    "cbea",
    "afsj",
    "yrjq",
    "ahqr",
    "ahqvgl",
    "baylsnaf",
    "kivqrbf",
    "kunzfgre",
    "pngtvey",
    "sheel",
    "shefban",
];
pub const STRICT_CATEGORIES: [&str; 6] = [
    "remote_exec",
    "dynamic_code",
    "persistence",
    "security_disabled",
    "mining_telemetry",
    "adult_content",
];

/// `codecs.decode(text, "rot13")`.
pub fn rot13(text: &str) -> String {
    text.chars()
        .map(|c| match c {
            'a'..='z' => (((c as u8 - b'a') + 13) % 26 + b'a') as char,
            'A'..='Z' => (((c as u8 - b'A') + 13) % 26 + b'A') as char,
            _ => c,
        })
        .collect()
}

/// Python's `(?i)(?<![a-z])(terms)(?![a-z])`, only ever searched for: so the letters around a term can be matched
/// instead of looked at.
fn adult_pattern() -> String {
    let terms: Vec<String> = ADULT_TERMS_ROT13.iter().map(|t| rot13(t)).collect();
    format!("(?i)(?:^|[^a-z])({})(?:[^a-z]|$)", terms.join("|"))
}

pub static ADULT_RE: LazyLock<Re> = LazyLock::new(|| Re::new(&adult_pattern()));
static PATTERN_RES: LazyLock<Vec<(&'static str, Re)>> = LazyLock::new(|| {
    let mut res: Vec<(&str, Re)> = PATTERNS.iter().map(|(name, rx)| (*name, Re::new(rx))).collect();
    res.push(("adult_content", Re::new(&adult_pattern())));
    res
});

const SECURITY_TOPICS: [&str; 5] = [
    // the browser's own security features
    concat!(
        r"SafeBrowsing|SitePerProcess|SiteIsolation|IsolateOrigins|StrictOrigin|HttpsUpgrade|HttpsFirst|",
        r"MixedContent|CertificateTransparency|CertVerifier|kNoSandbox|sandbox_type|SandboxType|V8Sandbox|jitless|",
        r"kWebSecurity|ContentSecurityPolicy|CORS|SameSite|ThirdPartyCookie|PrivateNetworkAccess|Spectre|",
        r"ControlFlowGuard|cfg_guards|is_cfi|enable_cdm_host_verification|DeviceBoundSession|PasswordProtection|",
        r"DownloadProtection|kAllowInsecure|EnableDangerousDownload",
    ),
    // extension installs and their proof: off-store installs, CRX verification, default and external extensions
    concat!(
        r"off[-_]?store|CrxInstaller|InstallCrx|sandboxed_?unpacker|VerifierFormat|publisher_?proof|",
        r"ExtensionInstall(Forcelist|Sources|Allowlist|Blocklist)|ExternalProvider|external_(crx|update_url|extensions)|",
        r"preinstalled_extensions|is_from_webstore",
    ),
    // sandbox policy and hardening build flags
    concat!(
        r"sandbox/(linux|win|mac|policy)/|seccomp|__NR_[a-z0-9_]+|control_flow_integrity|branch-protection|",
        r"stack[-_]protector|guard:cf|fsanitize=cfi|_FORTIFY_SOURCE",
    ),
    // data at rest and the mark on downloaded files
    r"os_?crypt|disable-encryption|dpapi|mock-keychain|password-store|quarantine|MarkOfTheWeb|Zone\.Identifier",
    // installer and registry
    r"chrome/installer/|mini_installer|HKEY_(LOCAL_MACHINE|CURRENT_USER|CLASSES_ROOT)|\bRegKey\b",
];
static SECURITY_RE: LazyLock<Re> = LazyLock::new(|| Re::new(&format!("(?i)({})", SECURITY_TOPICS.join("|"))));
/// CI definitions GitHub runs from the repository root: a merged workflow runs with this repository's token.
static CI_PATH_RE: LazyLock<Re> = LazyLock::new(|| Re::new(r"^\.github/(workflows|actions)/"));
/// `rb"^@@ -\d+(?:,(\d+))? \+\d+(?:,(\d+))? @@"`: bytes, so ASCII digits only.
static HUNK_RE: LazyLock<regex::bytes::Regex> = LazyLock::new(|| {
    regex::bytes::Regex::new(r"(?-u)^@@ -[0-9]+(?:,([0-9]+))? \+[0-9]+(?:,([0-9]+))? @@").expect("a pattern")
});

/// A Python dict with string keys: insertion order, a key set again keeps its place.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Dict<V> {
    pub items: Vec<(String, V)>,
    index: HashMap<String, usize>,
}

impl<V> Default for Dict<V> {
    fn default() -> Self {
        Dict {
            items: Vec::new(),
            index: HashMap::new(),
        }
    }
}

impl<V> Dict<V> {
    pub fn insert(&mut self, key: &str, value: V) {
        match self.index.get(key) {
            Some(&i) => self.items[i].1 = value,
            None => {
                self.index.insert(key.to_string(), self.items.len());
                self.items.push((key.to_string(), value));
            }
        }
    }

    /// `setdefault(key, default)`.
    pub fn entry(&mut self, key: &str, default: impl FnOnce() -> V) -> &mut V {
        let i = match self.index.get(key) {
            Some(&i) => i,
            None => {
                self.insert(key, default());
                self.items.len() - 1
            }
        };
        &mut self.items[i].1
    }

    pub fn get(&self, key: &str) -> Option<&V> {
        self.index.get(key).map(|&i| &self.items[i].1)
    }

    pub fn contains(&self, key: &str) -> bool {
        self.index.contains_key(key)
    }

    pub fn len(&self) -> usize {
        self.items.len()
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }
}

/// Added lines by file, in the order Python's dict holds them.
pub type Added = Dict<Vec<String>>;

/// Added lines from (path, lines) pairs, as a dict literal builds them.
pub fn added_of(pairs: &[(&str, &[&str])]) -> Added {
    let mut added = Added::default();
    for (path, lines) in pairs {
        added.insert(path, lines.iter().map(|l| l.to_string()).collect());
    }
    added
}

/// The FileNotFoundError Python raises when git cannot be started.
fn no_git() -> PyError {
    if cfg!(windows) {
        PyError::new(
            "FileNotFoundError",
            "[WinError 2] The system cannot find the file specified",
        )
    } else {
        PyError::new("FileNotFoundError", "[Errno 2] No such file or directory: 'git'")
    }
}

/// `git -C repo args...`, with `data` on its input; a failure is the RuntimeError the Python tool raised.
pub fn git(repo: &str, args: &[&str], data: Option<&[u8]>) -> Result<Vec<u8>, PyError> {
    let mut command = Command::new("git");
    command
        .arg("-C")
        .arg(repo)
        .args(args)
        .stdin(if data.is_some() { Stdio::piped() } else { Stdio::null() })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = command.spawn().map_err(|_| no_git())?;
    let output = std::thread::scope(|scope| {
        if let (Some(data), Some(mut stdin)) = (data, child.stdin.take()) {
            scope.spawn(move || {
                let _ = stdin.write_all(data);
            });
        }
        let mut stderr = child.stderr.take().expect("stderr");
        let errors = scope.spawn(move || {
            let mut text = Vec::new();
            let _ = stderr.read_to_end(&mut text);
            text
        });
        let mut stdout = Vec::new();
        let _ = child.stdout.take().expect("stdout").read_to_end(&mut stdout);
        let errors = errors.join().unwrap_or_default();
        (stdout, errors, child.wait())
    });
    let (stdout, stderr, status) = output;
    let ok = status.map(|s| s.success()).unwrap_or(false);
    if !ok {
        let shown: Vec<&str> = args.iter().take(3).copied().collect();
        return Err(PyError::runtime(format!(
            "git {} failed: {}",
            shown.join(" "),
            strip(&decode_replace(&stderr))
        )));
    }
    Ok(stdout)
}

/// One line of `git diff --raw`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Change {
    pub path: String,
    pub status: String,
    pub old_mode: String,
    pub new_mode: String,
    pub old_sha: String,
    pub new_sha: String,
}

/// `bytes.decode("ascii", "replace")`.
fn decode_ascii(data: &[u8]) -> String {
    data.iter()
        .map(|&b| if b < 0x80 { b as char } else { '\u{FFFD}' })
        .collect()
}

/// (path, status, old_mode, new_mode, old_sha, new_sha) from `git diff --raw -z`.
pub fn changes(repo: &str, base: &str, target: &str) -> Result<Vec<Change>, PyError> {
    let out = git(
        repo,
        &[
            "diff",
            "--raw",
            "-z",
            "--no-renames",
            "--no-abbrev",
            "--no-ext-diff",
            base,
            target,
        ],
        None,
    )?;
    let parts: Vec<&[u8]> = out.split(|&b| b == 0).collect();
    let mut found = Vec::new();
    let mut i = 0;
    while i + 1 < parts.len() {
        let meta = decode_ascii(parts[i]);
        if let Some(rest) = meta.strip_prefix(':') {
            let fields = split(rest);
            if fields.len() < 5 {
                return Err(PyError::value(format!(
                    "not enough values to unpack (expected 5, got {})",
                    fields.len()
                )));
            }
            found.push(Change {
                path: decode_replace(parts[i + 1]),
                status: fields[4].chars().next().map(String::from).unwrap_or_default(),
                old_mode: fields[0].to_string(),
                new_mode: fields[1].to_string(),
                old_sha: fields[2].to_string(),
                new_sha: fields[3].to_string(),
            });
            i += 2;
        } else {
            i += 1;
        }
    }
    Ok(found)
}

/// The contents of blobs by id, from `git cat-file --batch`.
pub fn read_blobs(repo: &str, shas: &[String]) -> Result<HashMap<String, Vec<u8>>, PyError> {
    let mut blobs = HashMap::new();
    if shas.is_empty() {
        return Ok(blobs);
    }
    let input = format!("{}\n", shas.join("\n"));
    if !input.is_ascii() {
        let at = input.bytes().position(|b| b >= 0x80).unwrap_or(0);
        return Err(PyError::new(
            "UnicodeEncodeError",
            format!("'ascii' codec can't encode character in position {at}: ordinal not in range(128)"),
        ));
    }
    let out = git(repo, &["cat-file", "--batch"], Some(input.as_bytes()))?;
    let mut pos = 0;
    for sha in shas {
        let newline = out
            .get(pos..)
            .and_then(|rest| rest.iter().position(|&b| b == b'\n'))
            .map(|n| pos + n)
            .ok_or_else(|| PyError::value("subsection not found"))?;
        let header: Vec<&[u8]> = out[pos..newline]
            .split(|b| b" \t\n\r\x0b\x0c".contains(b))
            .filter(|p| !p.is_empty())
            .collect();
        if header.len() < 3 || header[1] == b"missing" {
            return Err(PyError::runtime(format!("blob {sha} missing")));
        }
        let size: usize = std::str::from_utf8(header[2])
            .ok()
            .and_then(|s| s.parse().ok())
            .ok_or_else(|| {
                PyError::value(format!(
                    "invalid literal for int() with base 10: {}",
                    crate::py::bytes_repr(header[2])
                ))
            })?;
        let start = (newline + 1).min(out.len());
        let end = (newline + 1).saturating_add(size).min(out.len());
        blobs.insert(sha.clone(), out[start..end].to_vec());
        pos = newline + 1 + size + 1;
    }
    Ok(blobs)
}

/// `bytes.decode("utf-8", "replace").rstrip("\r")`.
fn decode_line(raw: &[u8]) -> String {
    let text = decode_replace(raw);
    text.trim_end_matches('\r').to_string()
}

fn count(group: Option<regex::bytes::Match>) -> i128 {
    match group {
        None => 1,
        Some(m) => m
            .as_bytes()
            .iter()
            .fold(0i128, |v, &d| v.saturating_mul(10).saturating_add(i128::from(d - b'0'))),
    }
}

/// Added lines of a unified diff, consuming exactly the line counts each hunk header declares.
pub fn added_from_patch(patch: &[u8]) -> Vec<String> {
    let lines: Vec<&[u8]> = patch.split(|&b| b == b'\n').collect();
    let mut added = Vec::new();
    let mut i = 0;
    while i < lines.len() {
        let caps = HUNK_RE.captures(lines[i]);
        i += 1;
        let Some(caps) = caps else { continue };
        let mut old_left = count(caps.get(1));
        let mut new_left = count(caps.get(2));
        while (old_left > 0 || new_left > 0) && i < lines.len() {
            let line = lines[i];
            i += 1;
            if line.starts_with(b"\\") {
                continue;
            }
            if line.starts_with(b"+") {
                new_left -= 1;
                added.push(decode_line(&line[1..]));
            } else if line.starts_with(b"-") {
                old_left -= 1;
            } else {
                old_left -= 1;
                new_left -= 1;
            }
        }
    }
    added
}

fn blob_diff(repo: &str, old_sha: &str, new_sha: &str) -> Result<Vec<String>, PyError> {
    let patch = git(
        repo,
        &[
            "diff",
            "-U0",
            "--no-color",
            "--no-ext-diff",
            "--no-textconv",
            old_sha,
            new_sha,
        ],
        None,
    )?;
    Ok(added_from_patch(&patch))
}

fn is_binary(data: &[u8]) -> bool {
    data[..data.len().min(8000)].contains(&0)
}

fn is_genuine_image(path: &str, data: &[u8]) -> bool {
    let ext = path.rfind('.').map_or(String::new(), |i| lower(&path[i..]));
    let Some((_, magics)) = IMAGE_MAGIC.iter().find(|(e, _)| *e == ext) else {
        return false;
    };
    if !magics.iter().any(|m| data.starts_with(m)) {
        return false;
    }
    ext != ".webp" || data.get(8..12) == Some(b"WEBP".as_slice())
}

/// `rev-parse --verify <ref>^{commit}`.
fn commit_of(repo: &str, rev: &str) -> Result<String, PyError> {
    let out = git(repo, &["rev-parse", "--verify", &format!("{rev}^{{commit}}")], None)?;
    Ok(strip(&decode_ascii(&out)).to_string())
}

/// What a revision adds: lines by file, non-image binaries, submodule changes, and whether .gitmodules changed.
#[derive(Debug, Default)]
pub struct Analysis {
    pub added: Added,
    pub binaries: Vec<(String, String, u64)>,
    pub submodules: Vec<(String, String, String)>,
    pub gitmodules_changed: bool,
}

/// Runs `work` on every item with up to `workers` threads; the results in the items' order.
fn parallel<T: Sync, R: Send>(items: &[T], workers: usize, work: impl Fn(&T) -> R + Sync) -> Vec<R> {
    let next = AtomicUsize::new(0);
    let slots: Vec<Mutex<Option<R>>> = items.iter().map(|_| Mutex::new(None)).collect();
    std::thread::scope(|scope| {
        for _ in 0..workers.min(items.len()) {
            scope.spawn(|| loop {
                let i = next.fetch_add(1, Ordering::SeqCst);
                if i >= items.len() {
                    break;
                }
                let result = work(&items[i]);
                *slots[i].lock().expect("a slot") = Some(result);
            });
        }
    });
    slots
        .into_iter()
        .map(|slot| slot.into_inner().expect("a slot").expect("a result"))
        .collect()
}

pub fn analyze(repo: &str, base: &str, target: &str) -> Result<Analysis, PyError> {
    // Resolve refs first so the analysis can never be of a ref that has since moved.
    let mut resolved = Vec::new();
    for rev in [base, target] {
        if rev.starts_with('-') {
            return Err(PyError::value(format!("refusing option-like revision {}", repr(rev))));
        }
        resolved.push(commit_of(repo, rev)?);
    }
    analyze_commits(repo, &resolved[0], &resolved[1])
}

fn analyze_commits(repo: &str, base: &str, target: &str) -> Result<Analysis, PyError> {
    let changes = changes(repo, base, target)?;
    let mut analysis = Analysis::default();
    for c in &changes {
        if c.old_mode == SUBMODULE_MODE || c.new_mode == SUBMODULE_MODE {
            analysis
                .submodules
                .push((c.path.clone(), c.old_sha.clone(), c.new_sha.clone()));
        }
    }
    let content: Vec<&Change> = changes
        .iter()
        .filter(|c| matches!(c.status.as_str(), "A" | "M" | "T") && REGULAR_OR_LINK.contains(&c.new_mode.as_str()))
        .collect();
    let shas: BTreeSet<String> = content.iter().map(|c| c.new_sha.clone()).collect();
    let blobs = read_blobs(repo, &shas.into_iter().collect::<Vec<_>>())?;
    let mut pending: Vec<(String, String, String)> = Vec::new();
    for c in content {
        let data = &blobs[&c.new_sha];
        if is_binary(data) {
            if !is_genuine_image(&c.path, data) {
                analysis
                    .binaries
                    .push((c.path.clone(), c.status.clone(), data.len() as u64));
            }
            continue;
        }
        if SKIP_TEXT_RE.search_str(&c.path) {
            continue;
        }
        if c.status == "M" && REGULAR_OR_LINK.contains(&c.old_mode.as_str()) {
            pending.push((c.path.clone(), c.old_sha.clone(), c.new_sha.clone()));
        } else {
            // added, or type change: every line is new
            let lines = data.split(|&b| b == b'\n').map(decode_line).collect();
            analysis.added.insert(&c.path, lines);
        }
    }
    let diffs = parallel(&pending, 8, |(_, old, new)| blob_diff(repo, old, new));
    for ((path, _, _), lines) in pending.iter().zip(diffs) {
        let lines = lines?;
        if !lines.is_empty() {
            analysis.added.insert(path, lines);
        }
    }
    analysis.gitmodules_changed = changes
        .iter()
        .any(|c| c.path == ".gitmodules" && matches!(c.status.as_str(), "A" | "M" | "T"));
    Ok(analysis)
}

pub fn collect_added_lines(repo: &str, base: &str, target: &str) -> Result<Added, PyError> {
    Ok(analyze(repo, base, target)?.added)
}

pub fn find_binaries(repo: &str, base: &str, target: &str) -> Result<Vec<(String, String, u64)>, PyError> {
    Ok(analyze(repo, base, target)?.binaries)
}

pub fn find_submodules(repo: &str, base: &str, target: &str) -> Result<Vec<(String, String, String)>, PyError> {
    Ok(analyze(repo, base, target)?.submodules)
}

fn resolved_changes(repo: &str, base: &str, target: &str) -> Result<Vec<Change>, PyError> {
    let (base, target) = (commit_of(repo, base)?, commit_of(repo, target)?);
    Ok(changes(repo, &base, &target)?
        .into_iter()
        .filter(|c| matches!(c.status.as_str(), "A" | "M" | "T"))
        .collect())
}

/// Added/modified paths whose name matches the content-standards terms (any file type).
pub fn find_adult_names(repo: &str, base: &str, target: &str) -> Result<Vec<String>, PyError> {
    Ok(resolved_changes(repo, base, target)?
        .into_iter()
        .filter(|c| ADULT_RE.search_str(&c.path))
        .map(|c| c.path)
        .collect())
}

/// (path, status) of every added or changed CI workflow or action definition.
pub fn find_ci_changes(repo: &str, base: &str, target: &str) -> Result<Vec<(String, String)>, PyError> {
    Ok(resolved_changes(repo, base, target)?
        .into_iter()
        .filter(|c| CI_PATH_RE.search_str(&c.path))
        .map(|c| (c.path, c.status))
        .collect())
}

fn endpoint_key(host: &str, url_path: &str) -> Option<String> {
    let first = url_path.trim_matches('/').split('/').next().unwrap_or("");
    if GITHUB_CONTENT_HOSTS.contains(&host) {
        if TRUSTED_GITHUB_OWNERS.contains(&lower(first).as_str()) {
            return None;
        }
        return Some(if first.is_empty() {
            host.to_string()
        } else {
            format!("{host}/{first}")
        });
    }
    if GOOGLE_STORAGE_RE.search_str(host) {
        return Some(if first.is_empty() {
            host.to_string()
        } else {
            format!("{host}/{first}")
        });
    }
    if GOOGLE_FILE_HOSTS.contains(&host) {
        return Some(host.to_string());
    }
    if !host.contains('.') || BENIGN_HOSTS_RE.search_str(host) {
        return None;
    }
    Some(host.to_string())
}

/// Network endpoints (hosts, owners of upload hosts, public IP addresses) and the files that name them.
pub fn find_endpoints(added: &Added) -> Dict<BTreeSet<String>> {
    let mut hosts: Dict<BTreeSet<String>> = Dict::default();
    for (path, lines) in &added.items {
        for line in lines {
            let text = Text::new(line);
            for found in URL_RE.find_iter(&text) {
                let Some(parsed) = parse_http(found.group(1).unwrap_or("")) else {
                    continue;
                };
                let host = lower(parsed.hostname.as_deref().unwrap_or(""));
                if let Some(key) = endpoint_key(&host, &parsed.path) {
                    hosts.entry(&key, BTreeSet::new).insert(path.clone());
                }
            }
            if VERSION_CONTEXT_RE.search(&text) {
                continue;
            }
            for found in IP_RE.find_iter(&text) {
                let ip = found.group(0).unwrap_or("");
                if ip
                    .split('.')
                    .all(|part| crate::py::int(part).is_some_and(|value| value < 256))
                    && !NON_PUBLIC_IP_RE.search_str(ip)
                {
                    hosts.entry(&format!("IP {ip}"), BTreeSet::new).insert(path.clone());
                }
            }
        }
    }
    hosts
}

/// The added lines each category matches, by category in report order.
pub fn find_patterns(added: &Added) -> Dict<Vec<(String, String)>> {
    let mut hits: Dict<Vec<(String, String)>> = Dict::default();
    for (name, _) in PATTERN_RES.iter() {
        hits.insert(name, Vec::new());
    }
    for (path, lines) in &added.items {
        for line in lines {
            let text = Text::new(line);
            for (name, rx) in PATTERN_RES.iter() {
                if rx.search(&text) {
                    hits.entry(name, Vec::new).push((path.clone(), strip(line).to_string()));
                }
            }
        }
    }
    hits
}

/// The added lines that touch a security feature, by file.
pub fn find_security_changes(added: &Added) -> Dict<Vec<String>> {
    let mut changes: Dict<Vec<String>> = Dict::default();
    for (path, lines) in &added.items {
        for line in lines {
            if SECURITY_RE.search_str(line) {
                changes.entry(path, Vec::new).push(strip(line).to_string());
            }
        }
    }
    changes
}

/// Everything the report shows.
struct Report {
    binaries: Vec<(String, String, u64)>,
    submodules: Vec<(String, String, String)>,
    gitmodules_changed: bool,
    ci_changes: Vec<(String, String)>,
    endpoints: Dict<BTreeSet<String>>,
    patterns: Dict<Vec<(String, String)>>,
    security: Dict<Vec<String>>,
}

fn print_report(section: &str, r: &Report, out: &mut dyn Write) -> std::io::Result<()> {
    if matches!(section, "files" | "all") {
        writeln!(out, "=== ADDED/MODIFIED NON-IMAGE BINARIES ({})", r.binaries.len())?;
        for (path, st, size) in &r.binaries {
            writeln!(out, "  [{st}] {path}  ({} bytes)", thousands(*size))?;
        }
        let changed = if r.gitmodules_changed {
            "  + .gitmodules CHANGED"
        } else {
            ""
        };
        writeln!(out, "\n=== SUBMODULE CHANGES ({}){changed}", r.submodules.len())?;
        for (path, old, new) in &r.submodules {
            writeln!(out, "  {path}: {} -> {}", head(old, 12), head(new, 12))?;
        }
        writeln!(out, "\n=== CI WORKFLOW CHANGES ({})", r.ci_changes.len())?;
        for (path, st) in &r.ci_changes {
            writeln!(out, "  [{st}] {path}")?;
        }
    }
    if matches!(section, "hosts" | "all") {
        writeln!(out, "\n=== NETWORK ENDPOINTS IN ADDED LINES ({})", r.endpoints.len())?;
        let mut hosts: Vec<&(String, BTreeSet<String>)> = r.endpoints.items.iter().collect();
        hosts.sort_by(|a, b| b.1.len().cmp(&a.1.len()).then_with(|| a.0.cmp(&b.0)));
        for (host, files) in hosts {
            let first: Vec<String> = files.iter().take(3).cloned().collect();
            writeln!(out, "  {host:<45} in {} file(s): {}", files.len(), list(&first))?;
        }
    }
    if matches!(section, "patterns" | "all") {
        writeln!(out, "\n=== SUSPICIOUS PATTERNS IN ADDED LINES")?;
        for (name, hits) in &r.patterns.items {
            writeln!(out, "  [{name}] {} hit(s)", hits.len())?;
            for (path, text) in hits.iter().take(12) {
                writeln!(out, "    {path}: {}", head(text, 160))?;
            }
        }
    }
    if matches!(section, "security" | "all") {
        writeln!(out, "\n=== SECURITY-FEATURE CHANGES ({} file(s))", r.security.len())?;
        let mut files: Vec<&(String, Vec<String>)> = r.security.items.iter().collect();
        files.sort_by_key(|f| std::cmp::Reverse(f.1.len()));
        for (path, lines) in files {
            writeln!(out, "  {path}  ({} lines)", lines.len())?;
            for text in lines.iter().take(6) {
                writeln!(out, "      {}", head(text, 150))?;
            }
        }
    }
    Ok(())
}

fn to_json(r: &Report) -> String {
    let pair = |k: &str, v: &str| (pyjson::Text::from(k), Value::str(v));
    let value = Value::Map(
        vec![
            (
                "binaries".into(),
                Value::List(
                    r.binaries
                        .iter()
                        .map(|(p, s, n)| {
                            Value::Map(
                                vec![pair("path", p), pair("status", s), ("size".into(), Value::from(*n))].into(),
                            )
                        })
                        .collect(),
                ),
            ),
            (
                "submodules".into(),
                Value::List(
                    r.submodules
                        .iter()
                        .map(|(p, o, n)| Value::Map(vec![pair("path", p), pair("old", o), pair("new", n)].into()))
                        .collect(),
                ),
            ),
            ("gitmodules_changed".into(), Value::Bool(r.gitmodules_changed)),
            (
                "ci_workflows".into(),
                Value::List(
                    r.ci_changes
                        .iter()
                        .map(|(p, s)| Value::Map(vec![pair("path", p), pair("status", s)].into()))
                        .collect(),
                ),
            ),
            (
                "endpoints".into(),
                Value::Map(
                    r.endpoints
                        .items
                        .iter()
                        .map(|(h, f)| {
                            (
                                pyjson::Text::from(h),
                                Value::List(f.iter().map(|x| Value::str(x)).collect()),
                            )
                        })
                        .collect(),
                ),
            ),
            (
                "patterns".into(),
                Value::Map(
                    r.patterns
                        .items
                        .iter()
                        .map(|(k, v)| {
                            let hits = v
                                .iter()
                                .map(|(p, t)| Value::Map(vec![pair("path", p), pair("line", t)].into()))
                                .collect();
                            (pyjson::Text::from(k), Value::List(hits))
                        })
                        .collect(),
                ),
            ),
            (
                "security".into(),
                Value::Map(
                    r.security
                        .items
                        .iter()
                        .map(|(p, lines)| {
                            (
                                pyjson::Text::from(p),
                                Value::List(lines.iter().map(|x| Value::str(x)).collect()),
                            )
                        })
                        .collect(),
                ),
            ),
        ]
        .into(),
    );
    pyjson::dumps(&value, Style::default().indent(1))
}

pub(crate) fn parser() -> Parser {
    Parser::new(
        "thoron-audit audit-diff",
        AUDIT_DIFF_DESCRIPTION,
        vec![
            Opt::positional("repo"),
            Opt::positional("base"),
            Opt::positional("target"),
            Opt::value("--section")
                .choices(&["files", "hosts", "patterns", "security", "all"])
                .default("all"),
            Opt::flag("--json").help("machine-readable output"),
            Opt::flag("--strict")
                .help("exit 1 on binaries, submodule/.gitmodules changes, CI workflow changes or high-risk patterns"),
        ],
    )
}

fn run(args: &Namespace, out: &mut dyn Write) -> Result<i32, PyError> {
    let repo = args.get("repo").unwrap_or("");
    let (base, target) = (args.get("base").unwrap_or(""), args.get("target").unwrap_or(""));
    let analysis = analyze(repo, base, target)?;
    let endpoints = find_endpoints(&analysis.added);
    let mut patterns = find_patterns(&analysis.added);
    let security = find_security_changes(&analysis.added);
    let adult_names = find_adult_names(repo, base, target)?;
    patterns
        .entry("adult_content", Vec::new)
        .extend(adult_names.into_iter().map(|p| (p, "(file name)".to_string())));
    let ci_changes = find_ci_changes(repo, base, target)?;
    let report = Report {
        binaries: analysis.binaries,
        submodules: analysis.submodules,
        gitmodules_changed: analysis.gitmodules_changed,
        ci_changes,
        endpoints,
        patterns,
        security,
    };
    let _ = if args.flag("json") {
        writeln!(out, "{}", to_json(&report))
    } else {
        print_report(args.get("section").unwrap_or("all"), &report, out)
    };
    let strict_hit = STRICT_CATEGORIES
        .iter()
        .any(|c| report.patterns.get(c).is_some_and(|hits| !hits.is_empty()));
    if args.flag("strict")
        && (!report.binaries.is_empty()
            || !report.submodules.is_empty()
            || report.gitmodules_changed
            || !report.ci_changes.is_empty()
            || strict_hit)
    {
        return Ok(1);
    }
    Ok(0)
}

/// The tool: its arguments (`argv` without the program), output on `out`, errors on `err`; the exit status.
pub fn main(argv: &[String], out: &mut dyn Write, err: &mut dyn Write) -> i32 {
    let args = match parser().parse(argv) {
        Ok(args) => args,
        Err(stop) => return stop.write(out, err),
    };
    match run(&args, out) {
        Ok(code) => code,
        Err(error) => {
            let _ = writeln!(err, "{error}");
            1
        }
    }
}
