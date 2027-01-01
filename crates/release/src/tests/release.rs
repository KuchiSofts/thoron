// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! Release script (ROADMAP P2.12, P3.2, S.9, P5.23, and its gates P2.24, L.2, P2.8, L.3, D.10, D.9). Keys are made
//! in memory for one test run and never written anywhere but the folders of a test; nothing here runs minisign,
//! 7-Zip, git or gh, and nothing contacts the network: the repository's tags and upstream's contributors are
//! answered from the fixture.

use std::cell::RefCell;
use std::fs;
use std::ops::Deref;
use std::path::{Path, PathBuf};

use regex::Regex;
use thoron_common::pyjson::Value as Json;
use thoron_update_manifest as mf;

use super::elf_check::elf64;
use super::pe_check::make_pe;
use super::portable::program;
use super::portable_linux::{deb_with, the_deb};
use super::support::{put, set_written, Temp};
use crate::changelog;
use crate::release::{self as rel, Assembly, Error, Hooks};
use crate::version as ver;
use thoron_common::pyjson::{self, Value};

pub const UPSTREAM_ARGS: &str = "target_os = \"win\"\nbundle_widevine_cdm = true\nenable_rlz = true\n";
pub const GOOD_LIST: [&str; 2] = ["Chrome-bin/thoron.exe", "Chrome-bin/158.0.8127.3000/chrome.dll"];

pub const BUILD: &str = "158.0.8127.3000";
pub const THORON: &str = "0.1.2";
pub const VARIANT: &str = "win-x64-avx2";
pub const NEXT_BUILD: &str = "158.0.8127.4500";
pub const NEXT_THORON: &str = "0.1.3";
pub const GH_REPO: &str = "KuchiSofts/thoron";
pub const COMMIT: &str = "0123456789abcdef0123456789abcdef01234567";
/// A stand-in with the marks of the real text: its title, its version and its last line.
pub const GPL: &str =
    "                    GNU GENERAL PUBLIC LICENSE\n                       Version 3, 29 June 2007\n\n  \
                       (the terms, left out of a test)\n\n                     END OF TERMS AND CONDITIONS\n";
pub const CHANGELOG: &str = "# Changelog\n\nOne line per change.\n\n## [Unreleased]\n\n### Added\n\n- **Updates:** Thoron \
                             updates itself from inside.\n- **Portable:** a package that runs without\n  installing.\n\n\
                             ### Fixed\n\n- **Tabs:** tab groups are kept.\n";
pub const SOAK_REPORT: &str = "Soak: 8.00 h, 4168 rounds of 6 tabs\nBuild: 158.0.8127.3000\nSOAK: PASSED\n";
pub const SANDBOX_EVIDENCE: &str =
    "Sandbox on (Chrome/158.0.8127.3000)\n  Windows reports:\n    renderer 1: Untrusted \
                                    integrity\n\nSITE ISOLATION: PASSED\nV8 SANDBOX: PASSED\n\nSANDBOX CHECK: PASSED\n";
pub const NETWORK_DOC: &str =
    "| Host | Asked by |\n|---|---|\n| `update.googleapis.com`, `edgedl.me.gvt1.com` | update_client |\n";
pub const NETWORK_REPORT: &str = "{\"label\": \"Thoron\", \"build\": \"158.0.8127.3000\", \"seconds\": 240, \"switches\": \
                                  [], \"prefs\": {}, \"page\": null, \"runs\": [{\"hosts\": {\"update.googleapis.com\": \
                                  3, \"edgedl.me.gvt1.com\": 2}, \"build\": \"158.0.8127.3000\"}]}";
pub const LAST_RELEASE: &str = "156.0.8078.28";
pub const UPDATE_REPORT: &str = "Portable update check (thoron-qa-portable portable-update-check)\nBuild: 158.0.8127.3000\n\
                                 From: 156.0.8078.28\nPrevious package: thoron-156.0.8078.28-win-x64-avx2-portable.zip\n\
                                 PORTABLE UPDATE CHECK: PASSED\n";
pub const INSTALLED_REPORT: &str = "Installed update check (thoron-qa-sandbox sandbox-browser-update-check)\nBuild: \
                                    158.0.8127.3000\nFrom: 156.0.8078.28\nPrevious installer: \
                                    thoron_156.0.8078.28_AVX2_mini_installer.exe\nRoute: direct\n\
                                    SANDBOX BROWSER UPDATE CHECK: PASSED\n";
/// A whole result of `thoron-qa bench --series`: every measure of the gate, each with the spread of its series,
/// as a baseline must hold them.
pub const BENCH: &str = "{\"browser\": \"Thoron\", \"version\": \"158.0.8127.3000\", \
                         \"startup_ms\": {\"median\": 400.0, \"spread_pct\": 1.0, \"series_spread_pct\": 1.0}, \
                         \"memory_1_tab_mb\": {\"median\": 180.0, \"spread_pct\": 1.0, \"series_spread_pct\": 1.0}, \
                         \"memory_20_tabs_mb\": {\"median\": 900.0, \"spread_pct\": 1.0, \"series_spread_pct\": 1.0}, \
                         \"idle_cpu_pct\": {\"median\": 0.4, \"spread_pct\": 20.0, \"series_spread_pct\": 20.0}}";

/// [`BENCH`] of a build that starts 20 % slower.
pub fn slower_bench() -> String {
    let slower = BENCH.replace(
        "\"startup_ms\": {\"median\": 400.0,",
        "\"startup_ms\": {\"median\": 480.0,",
    );
    assert_ne!(slower, BENCH);
    slower
}
pub const DAY: i64 = 86400;
pub const SECURITY: &str = "[{\"cve\": \"CVE-2026-0002\", \"severity\": \"Medium\", \"title\": \"Out of bounds read in \
                            Skia\"}, {\"cve\": \"CVE-2026-0001\", \"severity\": \"High\", \"title\": \"Use after free in \
                            V8\"}]";
pub const HIGHLIGHTS: &str = "Security release. Chromium 158.0.8127.30 fixes CVE-2026-0001.";
pub const SERIAL: &str = "2026120100";

pub fn installer() -> String {
    format!("thoron-{BUILD}-{VARIANT}-installer.exe")
}

pub fn installer_url() -> String {
    format!(
        "https://github.com/{GH_REPO}/releases/download/v{THORON}/{}",
        installer()
    )
}

pub fn portable_zip() -> String {
    format!("thoron-{BUILD}-{VARIANT}-portable.zip")
}

pub fn portable_url() -> String {
    format!(
        "https://github.com/{GH_REPO}/releases/download/v{THORON}/{}",
        portable_zip()
    )
}

pub fn licences() -> String {
    format!("thoron-{BUILD}-licenses.zip")
}

pub fn record_name() -> String {
    format!("BUILDINFO-{BUILD}-{VARIANT}.json")
}

/// One resource of Thoron adblock, as JSON.
pub fn resource() -> String {
    format!(
        "{{\"name\": \"noop.js\", \"aliases\": [], \"kind\": {{\"mime\": \"application/javascript\"}}, \"content\": \
         \"{}\"}}",
        thoron_common::base64::encode(b"(function() {})();")
    )
}

pub fn resources() -> String {
    format!("[{}]", resource())
}

pub fn now() -> i64 {
    mf::parse_time("2026-12-01T12:00:00Z").unwrap()
}

pub fn people() -> Vec<pyjson::Value> {
    pyjson::loads(
        "[{\"type\": \"User\", \"login\": \"Alex313031\", \"contributions\": 4905}, {\"type\": \"User\", \"login\": \
         \"gz83\", \"contributions\": 18}, {\"type\": \"Anonymous\", \"name\": \"Someone Else\", \"email\": \
         \"someone@example.com\", \"contributions\": 1}]",
    )
    .unwrap()
    .into_list()
    .unwrap()
}

pub fn row(patch: &str, origin: &str, license: &str, evidence: &str) -> thoron_legal::licenses::Row {
    thoron_legal::licenses::Row::new(patch, origin, license, evidence)
}

pub fn inventory_rows() -> Vec<thoron_legal::licenses::Row> {
    vec![
        row("a.patch", "Thorium (Alex313031, gz83)", "BSD-3-Clause", "x"),
        row(
            "b.patch",
            "ungoogled-chromium, Bromite",
            "BSD-3-Clause AND GPL-3.0",
            "y",
        ),
    ]
}

pub fn render_table(rows: &[thoron_legal::licenses::Row]) -> String {
    thoron_legal::licenses::render_table(rows, "the upstream patch series")
}

pub fn inventory() -> String {
    render_table(&inventory_rows())
}

pub fn credits() -> String {
    format!(
        "# Credits\n\nThorium, ungoogled-chromium and Bromite.\n\n{}\n{}{}\n",
        thoron_credits::START,
        thoron_credits::render_contributors(&people())
            .unwrap()
            .to_string_lossy(),
        thoron_credits::END
    )
}

pub fn repo_files() -> Vec<(&'static str, String)> {
    vec![
        ("CHANGELOG.md", CHANGELOG.into()),
        ("CREDITS.md", credits()),
        ("LICENSE.md", "BSD 3-Clause License\n".into()),
        (
            "NOTICE",
            "Thoron - third-party notices\n\nLicences: BSD-3-Clause and GPL-3.0.\n".into(),
        ),
        ("docs/legal/PATCH_LICENSES.md", inventory()),
        // the other licence records (L.1): they agree, and no patch is without a licence
        (
            "tools/legal/patch_origins.tsv",
            "patch\torigin\tlicense\tevidence\n".into(),
        ),
        ("source/UPSTREAM.json", "{\"withheld\": {}}".into()),
        (
            "docs/legal/UNLICENSED_PATCHES.md",
            "# Patches without a licence\n\nNone is left.\n".into(),
        ),
        // the upstream audit's lines for the notes (P2.2)
        (
            "docs/security/UPSTREAM_AUDIT_M158.md",
            "# Audit\n\n## 9. For the release notes\n\n- Every upstream change was read.\n- Nothing hidden\n  came \
             in.\n\n## 10. Review\n"
                .into(),
        ),
        // the performance baseline (Q.3)
        ("docs/perf/baseline.json", BENCH.into()),
        ("docs/wiki/Home.md", "# Thoron\n\nSee [Versions](Versions).\n".into()),
    ]
}

pub fn log() -> Vec<changelog::Commit> {
    vec![changelog::Commit {
        author: "Dev".into(),
        subject: "fix: keep tab groups".into(),
        body: String::new(),
    }]
}

/// An older build's browser folder that a delta is made from without Chromium's zucchini. Each of `files` (with
/// `{build}` for the version folder) is the newer build's file byte for byte, so the delta takes it as it is; a
/// file of the newer build that is not named is stored whole. No file differs, the one case the tool is run for.
pub fn older_browser(f: &ReleaseFixture, folder: &str, old_build: &str, files: &[&str]) -> PathBuf {
    let built = f.built.borrow().clone();
    let (new, old) = (f.out.join(rel::CHROME_BIN), f.root().join(folder));
    for name in files {
        let data = fs::read(new.join(name.replace("{build}", &built))).unwrap();
        put(&old.join(name.replace("{build}", old_build)), &data);
    }
    old
}

/// A stand-in for a build's English strings: the lines that show the product is named Thoron.
pub fn branded_pak() -> Vec<u8> {
    rel::BRANDED_STRINGS.join(&b"\0"[..])
}

pub fn b64(key: &[u8]) -> String {
    thoron_common::base64::encode(key)
}

pub fn sha(data: &[u8]) -> String {
    thoron_common::sha256::hex(&thoron_common::sha256::digest(data))
}

pub fn keygen() -> ([u8; 32], [u8; 32]) {
    thoron_adblock_resources::keygen().unwrap()
}

pub fn hosts() -> mf::Hosts {
    rel::manifest_hosts()
}

/// A command line's arguments as text.
pub trait ToArg {
    fn to_arg(&self) -> String;
}

impl<T: AsRef<std::ffi::OsStr> + ?Sized> ToArg for T {
    fn to_arg(&self) -> String {
        self.as_ref().to_string_lossy().into_owned()
    }
}

macro_rules! argv {
    ($($x:expr),* $(,)?) => {{
        let args: Vec<String> = Vec::from([$($crate::tests::release::ToArg::to_arg(&$x)),*]);
        args
    }};
}
pub(crate) use argv;

/// The error's text, or a failure when there is none.
pub fn error_of<T: std::fmt::Debug>(result: Result<T, Error>) -> Error {
    result.expect_err("an error")
}

pub fn assert_raises_regex<T: std::fmt::Debug>(result: Result<T, Error>, pattern: &str) {
    let text = error_of(result).to_string();
    assert!(Regex::new(pattern).unwrap().is_match(&text), "{pattern} in {text}");
}

pub fn names(folder: &Path) -> Vec<String> {
    let mut found: Vec<String> = fs::read_dir(folder)
        .unwrap()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    found.sort();
    found
}

pub fn read(path: &Path) -> String {
    fs::read_to_string(path).unwrap()
}

pub fn zip_names(path: &Path) -> Vec<String> {
    crate::zip::open(path)
        .unwrap()
        .infos
        .iter()
        .map(|i| i.filename.clone())
        .collect()
}

pub fn zip_read(path: &Path, name: &str) -> Vec<u8> {
    let mut z = crate::zip::open(path).unwrap();
    let info = z.getinfo(name).unwrap().clone();
    z.read(&info, None).unwrap()
}

pub fn json_text(value: &Value) -> String {
    pyjson::dumps(value, pyjson::Style::default())
}

/// A JSON map with these keys changed or added (`dict.update`).
pub fn updated(text: &str, changes: Vec<(&str, Value)>) -> String {
    let mut map = pyjson::loads(text).unwrap();
    assert!(map.is_map(), "not a map");
    for (key, value) in changes {
        map.set(key, value);
    }
    json_text(&map)
}

pub fn str_value(text: &str) -> Value {
    Value::str(text)
}

/// A fake build: the tree, its out dir and the release folder it goes to.
pub struct Fixture {
    pub tmp: Temp,
    pub src: PathBuf,
    pub out: PathBuf,
    pub dist: PathBuf,
    pub buildinfo: PathBuf,
}

impl Fixture {
    pub fn new() -> Fixture {
        let tmp = Temp::new("release");
        let root = tmp.path().to_path_buf();
        let (src, out, dist) = (root.join("src"), root.join("src/out/rel"), root.join("dist"));
        fs::create_dir_all(src.join("chrome")).unwrap();
        fs::create_dir_all(&out).unwrap();
        fs::write(
            src.join("chrome/VERSION"),
            "MAJOR=158\nMINOR=0\nBUILD=8127\nPATCH=3000\nTHORON_REBUILD=0\n",
        )
        .unwrap();
        fs::write(
            out.join("args.gn"),
            thoron_build::release_args::compose(UPSTREAM_ARGS, "win", "test").unwrap(),
        )
        .unwrap();
        fs::write(out.join("mini_installer.exe"), b"installer bytes").unwrap();
        fs::write(out.join("chrome.7z"), b"7z").unwrap();
        // the portable package's launcher (a window program) and updater (a console program), as built
        fs::write(
            out.join("thoron_launcher.exe"),
            program(2, 0x8664, 0x20B, 0x22, b"launcher"),
        )
        .unwrap();
        fs::write(
            out.join("thoron_update.exe"),
            program(3, 0x8664, 0x20B, 0x22, b"updater"),
        )
        .unwrap();
        let buildinfo = root.join("BUILDINFO.json");
        fs::write(&buildinfo, "{\"variant\": \"win-x64-avx2\"}").unwrap();
        Fixture {
            tmp,
            src,
            out,
            dist,
            buildinfo,
        }
    }

    pub fn root(&self) -> PathBuf {
        self.tmp.path().to_path_buf()
    }

    /// `assemble` with nothing but the installer and the build record.
    pub fn assemble(&self, dist: &Path, version: &str, variant: &str) -> Result<Vec<PathBuf>, Error> {
        rel::assemble(
            &self.out,
            dist,
            version,
            variant,
            &self.buildinfo,
            &mut Assembly::default(),
            None,
            &Hooks::default(),
        )
    }
}

/// A report that names the binary `binary` as the one it ran (ROADMAP Q.16), as each evidence tool writes it: a
/// JSON object gets the field `binary_sha256` first, a text report the line `binary_sha256: <hex>` at its end. A
/// report that names one already is left as it is.
pub fn stamped(text: &str, binary: &str) -> String {
    if text.contains("binary_sha256") {
        return text.to_string();
    }
    match text.trim_start().strip_prefix('{') {
        Some(rest) if rest.trim_start().starts_with('}') => format!("{{\"binary_sha256\": \"{binary}\"{rest}"),
        Some(rest) => format!("{{\"binary_sha256\": \"{binary}\", {rest}"),
        None if text.is_empty() || text.ends_with('\n') => format!("{text}binary_sha256: {binary}\n"),
        None => format!("{text}\nbinary_sha256: {binary}\n"),
    }
}

/// What prepare is given besides its usual command line.
#[derive(Default)]
pub struct Prep {
    pub dist: Option<PathBuf>,
    pub previous: Option<String>,
    pub bench: Option<String>,
    pub soak: Option<String>,
    pub update: Option<String>,
    pub variant: Option<String>,
    pub sandbox: Option<String>,
    pub network: Option<String>,
    pub clock: Option<i64>,
    /// `--platform`: a Windows release when none is given.
    pub platform: Option<&'static str>,
    /// Options of the usual command line that are left out, each with its value (`--bench`, `--soak`).
    pub without: Vec<&'static str>,
}

/// The updater a fake Linux build has in its out folder (`thoron_update`): an x64 program.
pub fn linux_updater() -> Vec<u8> {
    elf64(62, None)
}

/// The evidence `thoron-qa-linux linux-browser-update-check` writes of a build's own update that passed (run without
/// `--previous`): of the copy `copy` ("portable" or "per-user") of `variant`, for `build` with the program `binary`,
/// on a package whose updater has the SHA-256 `updater`.
pub fn own_update_evidence(copy: &str, variant: &str, build: &str, binary: &str, updater: &str) -> String {
    format!(
        "Linux update check (thoron-qa-linux linux-browser-update-check)\nCopy: {copy}\nVariant: {variant}\n\
         Build: {build}\nFrom: {build}\nbinary_sha256: {binary}\nupdater_sha256: {updater}\n\
         previous_binary_sha256: {binary}\nPrevious package: thoron-{build}-{variant}-portable.tar.xz\n\
         LINUX BROWSER UPDATE CHECK: PASSED\n"
    )
}

/// A fake build ready for a whole release, and the repository it is released from. Thoron's own version is set,
/// the build wrote its record, its browser folder, the GPL text and Thoron adblock's resources; the repository
/// holds the changelog, the credits and the wiki, and one release is tagged. The key files are names only: the
/// keys are made here and stay in memory.
pub struct ReleaseFixture {
    pub f: Fixture,
    pub repo: PathBuf,
    /// The keys folder is never made.
    pub keys: PathBuf,
    pub gpl: PathBuf,
    pub security: PathBuf,
    pub highlights: PathBuf,
    /// What git lists as the repository's tags.
    pub tags: RefCell<Vec<String>>,
    /// The build number the tree and the out folder are of (`set_version` sets it): the installer's archive and
    /// the benchmark of a prepare are this build's, as a real build's are.
    pub built: RefCell<String>,
    /// What GitHub lists as upstream's contributors, or the class of what asking raised.
    pub people: RefCell<Result<Vec<pyjson::Value>, String>>,
    pub fetches: RefCell<Vec<String>>,
    pub tag_asks: RefCell<Vec<PathBuf>>,
    /// What GitHub lists as the published releases' tags, and each repository it was asked of.
    pub published: RefCell<Result<Vec<String>, String>>,
    pub published_asks: RefCell<Vec<String>>,
    pub key_reads: RefCell<Vec<PathBuf>>,
    pub private: [u8; 32],
    pub public: [u8; 32],
    pub adblock_private: [u8; 32],
    pub adblock_public: [u8; 32],
    /// A made-up minisign key: its secret half signs SHA256SUMS here, its public half is the repository's
    /// docs/release/keys/minisign.pub.
    pub minisign_secret: String,
    pub minisign_public: String,
}

impl Deref for ReleaseFixture {
    type Target = Fixture;

    fn deref(&self) -> &Fixture {
        &self.f
    }
}

/// The key a decision of the release args holds, without its quotes.
fn decided_key(name: &str) -> String {
    thoron_build::release_args::DECISIONS
        .iter()
        .find(|d| d.name == name)
        .map(|d| d.value.trim_matches('"').to_string())
        .unwrap()
}

impl ReleaseFixture {
    pub fn new() -> ReleaseFixture {
        let f = Fixture::new();
        let root = f.root();
        let (private, public) = keygen();
        let (adblock_private, adblock_public) = keygen();
        let (minisign_secret, minisign_public) = thoron_key_ceremony::minisign_new().unwrap();
        let fixture = ReleaseFixture {
            repo: root.join("repo"),
            keys: root.join("keys"),
            gpl: f.src.join(rel::GPL_TEXT),
            security: root.join("security.json"),
            highlights: root.join("highlights.md"),
            tags: RefCell::new(vec!["v0.1.1".into()]),
            built: RefCell::new(BUILD.into()),
            people: RefCell::new(Ok(people())),
            fetches: RefCell::new(Vec::new()),
            tag_asks: RefCell::new(Vec::new()),
            published: RefCell::new(Ok(Vec::new())),
            published_asks: RefCell::new(Vec::new()),
            key_reads: RefCell::new(Vec::new()),
            private,
            public,
            adblock_private,
            adblock_public,
            minisign_secret,
            minisign_public,
            f,
        };
        fs::create_dir_all(&fixture.repo).unwrap();
        for (name, content) in repo_files() {
            fixture.repo_file(name, &content);
        }
        put(&fixture.gpl, GPL.as_bytes());
        put(
            &fixture.repo.join(rel::MINISIGN_PUBLIC),
            fixture.minisign_public.as_bytes(),
        );
        fixture.set_version(BUILD, Some(THORON));
        fs::write(fixture.out.join(rel::ADBLOCK_RESOURCES), resources()).unwrap();
        fs::write(&fixture.security, SECURITY).unwrap();
        fs::write(&fixture.highlights, format!("{HIGHLIGHTS}\n")).unwrap();
        // a release build holds Thoron's public keys (the release args' decisions); this one holds the throwaway ones
        fs::write(
            fixture.out.join("args.gn"),
            fixture.throwaway_keys(&thoron_build::release_args::compose(UPSTREAM_ARGS, "win", "test").unwrap()),
        )
        .unwrap();
        fixture
    }

    /// An args.gn text with the throwaway keys where the decisions hold Thoron's.
    fn throwaway_keys(&self, text: &str) -> String {
        text.replace(&decided_key("thoron_update_public_key"), &b64(&self.public))
            .replace(
                &decided_key("thoron_adblock_resources_public_key"),
                &b64(&self.adblock_public),
            )
    }

    /// The other way: what the release args check would see had the decisions held the throwaway keys.
    fn decided_keys(&self, text: &str) -> String {
        text.replace(&b64(&self.public), &decided_key("thoron_update_public_key"))
            .replace(
                &b64(&self.adblock_public),
                &decided_key("thoron_adblock_resources_public_key"),
            )
    }

    pub fn repo_file(&self, name: &str, content: &str) -> PathBuf {
        let path = self.repo.join(name);
        put(&path, content.as_bytes());
        path
    }

    /// The build tree of that version, with what a build of it writes and the wiki page that names it.
    pub fn set_version(&self, build: &str, thoron: Option<&str>) {
        *self.built.borrow_mut() = build.to_string();
        let parts: Vec<&str> = build.split('.').collect();
        let mut lines = vec![
            format!("MAJOR={}", parts[0]),
            format!("MINOR={}", parts[1]),
            format!("BUILD={}", parts[2]),
            format!("PATCH={}", parts[3]),
            "THORON_REBUILD=0".into(),
        ];
        if let Some(thoron) = thoron {
            lines.push(format!("THORON_VERSION={thoron}"));
        }
        fs::write(self.src.join("chrome/VERSION"), lines.join("\n") + "\n").unwrap();
        // the version was raised before the programs of the out folder were built
        set_written(&self.src.join("chrome/VERSION"), -3600);
        self.record(vec![
            (
                "source_tag",
                thoron.map(|t| str_value(&format!("v{t}"))).unwrap_or(Value::Null),
            ),
            ("chromium_tag", str_value(&ver::split(build).unwrap().0)),
        ]);
        self.browser(
            &[
                ("thoron.exe", b"program".to_vec()),
                (&format!("{build}/chrome.dll"), b"dll".to_vec()),
            ],
            None,
        );
        if let Some(thoron) = thoron {
            self.repo_file(
                "docs/wiki/Versions.md",
                &format!("# Versions\n\nThe newest version is **{thoron}**.\n"),
            );
        }
    }

    /// BUILDINFO as thoron-build buildinfo writes it for a release build, with `changes`.
    pub fn record(&self, changes: Vec<(&str, Value)>) {
        let base = format!(
            "{{\"variant\": \"{VARIANT}\", \"source_tag\": \"v{THORON}\", \"chromium_tag\": \"158.0.8127.30\", \
             \"thoron_commit\": \"{COMMIT}\", \"thoron_dirty\": false}}"
        );
        fs::write(&self.buildinfo, updated(&base, changes)).unwrap();
    }

    /// The build's browser folder, which becomes the portable package. Each version folder gets English strings
    /// that name Thoron, as a real build's (`strings` gives other ones).
    pub fn browser(&self, files: &[(&str, Vec<u8>)], strings: Option<&[u8]>) {
        let folder = self.out.join(rel::CHROME_BIN);
        let _ = fs::remove_dir_all(&folder);
        let mut all: Vec<(String, Vec<u8>)> = files.iter().map(|(n, d)| (n.to_string(), d.clone())).collect();
        for (name, _) in files {
            if let Some(head) = name
                .strip_suffix("chrome.dll")
                .filter(|_| name.ends_with("/chrome.dll"))
            {
                let pak = format!("{head}Locales/en-US.pak");
                if !all.iter().any(|(n, _)| *n == pak) {
                    all.push((pak, strings.map(<[u8]>::to_vec).unwrap_or_else(branded_pak)));
                }
            }
        }
        for (name, data) in all {
            let lower = name.to_lowercase();
            let data = if (lower.ends_with(".exe") || lower.ends_with(".dll")) && !data.starts_with(b"MZ") {
                // a program for x64 that loads nothing (P2b.1's check)
                [make_pe(0x8664, &[], &[]), data].concat()
            } else {
                data
            };
            put(&folder.join(&name), &data);
        }
    }

    /// The command line, with the clock set and the outside tools (git, 7-Zip, gh) answered from here. A key file is
    /// never opened: whoever asks for one gets the key of that name from memory.
    pub fn main<'h>(
        &'h self,
        argv: &[String],
        clock: i64,
        tweak: impl FnOnce(&mut Hooks<'h>),
    ) -> (i32, String, String) {
        let keys = [("manifest.key", self.private), ("adblock.key", self.adblock_private)];
        let mut hooks = Hooks {
            now: Box::new(move || clock),
            read_private_key: Box::new(move |path: &Path| {
                self.key_reads.borrow_mut().push(path.to_path_buf());
                let name = rel::name_of(path);
                keys.iter()
                    .find(|(n, _)| *n == name)
                    .map(|(_, k)| *k)
                    .ok_or_else(|| mf::Error::Value(format!("no key {name}")))
            }),
            log: Box::new(|_: &Path, _: &str| Ok(log())),
            patches: Box::new(|_: &Path, since: &str| {
                assert_eq!(since, "v0.1.1");
                Ok([
                    ("added".into(), vec!["ks-new.patch".into()]),
                    ("removed".into(), Vec::new()),
                    ("refreshed".into(), Vec::new()),
                ])
            }),
            release_tags: Box::new(|repo: &Path| {
                self.tag_asks.borrow_mut().push(repo.to_path_buf());
                Ok(self.tags.borrow().clone())
            }),
            fetch_contributors: Box::new(|repo: &str| {
                self.fetches.borrow_mut().push(repo.to_string());
                self.people.borrow().clone()
            }),
            published_tags: Box::new(|repo: &str| {
                self.published_asks.borrow_mut().push(repo.to_string());
                self.published.borrow().clone()
            }),
            private_strings_file: Box::new(|| self.repo.join("no-such-list")),
            list_archive: Box::new(|_: &Path, _: &str| {
                let built = self.built.borrow();
                Ok(GOOD_LIST.iter().map(|s| s.replace(BUILD, &built)).collect())
            }),
            check_args: Box::new(|text: &str, platform: &str| {
                thoron_build::release_args::check(&self.decided_keys(text), platform).map_err(|f| f.message)
            }),
            gh: Box::new(|_: &[String]| -> Result<(), Error> { panic!("gh was run") }),
            ..Hooks::default()
        };
        tweak(&mut hooks);
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let code = rel::main_with(&hooks, argv, &mut out, &mut err);
        (
            code,
            String::from_utf8_lossy(&out).into_owned(),
            String::from_utf8_lossy(&err).into_owned(),
        )
    }

    /// The SHA-256 of the build's browser binary, as prepare reads it (ROADMAP Q.16): the packaged chrome.dll.
    pub fn binary(&self) -> String {
        self.binary_on("win")
    }

    /// The same for a release of `platform`: on Linux the browser inside the built .deb.
    pub fn binary_on(&self, platform: &str) -> String {
        let built = self.built.borrow().clone();
        let chrome_bin = (platform == "win").then(|| self.out.join(rel::CHROME_BIN));
        rel::build_binary(&self.out, chrome_bin.as_deref(), &built, platform).unwrap_or_default()
    }

    /// The SHA-256 of the updater a Linux build has in its out folder, the one prepare packages; empty when it
    /// cannot be read.
    pub fn updater(&self) -> String {
        fs::read(self.out.join("thoron_update"))
            .map(|data| sha(&data))
            .unwrap_or_default()
    }

    pub fn prepare(&self, more: &[String]) -> (i32, String, String) {
        self.prepare_with(more, Prep::default(), |_| {})
    }

    pub fn prepare_with<'h>(
        &'h self,
        more: &[String],
        p: Prep,
        tweak: impl FnOnce(&mut Hooks<'h>),
    ) -> (i32, String, String) {
        let root = self.root();
        let previous = p.previous.unwrap_or_else(|| "156.0.8078.28".into());
        let platform = p.platform.unwrap_or("win");
        // every report names the binary it ran: the build's own, as a report of a real run of it does
        let binary = self.binary_on(platform);
        let stamp = |text: String| stamped(&text, &binary);
        let bench_file = root.join("bench.json");
        fs::write(
            &bench_file,
            stamp(p.bench.unwrap_or_else(|| BENCH.replace(BUILD, &self.built.borrow()))),
        )
        .unwrap();
        let soak_file = root.join("soak.txt");
        fs::write(&soak_file, stamp(p.soak.unwrap_or_else(|| SOAK_REPORT.into()))).unwrap();
        let sandbox_file = root.join("sandbox.txt");
        fs::write(
            &sandbox_file,
            stamp(p.sandbox.unwrap_or_else(|| SANDBOX_EVIDENCE.into())),
        )
        .unwrap();
        let network_doc = self.repo.join("docs/security/NETWORK.md");
        if !network_doc.exists() {
            put(&network_doc, NETWORK_DOC.as_bytes());
        }
        let network_file = root.join("network.json");
        fs::write(&network_file, stamp(p.network.unwrap_or_else(|| NETWORK_REPORT.into()))).unwrap();
        let update = p.update.unwrap_or_else(|| UPDATE_REPORT.into());
        let update_file = root.join("update-check.txt");
        fs::write(
            &update_file,
            stamp(update.replace(&format!("From: {LAST_RELEASE}"), &format!("From: {previous}"))),
        )
        .unwrap();
        let installed_file = root.join("installed-update-check.txt");
        let build = Regex::new(r"(?m)^Build: (\S+)$").unwrap().captures(&update).unwrap()[1].to_string();
        fs::write(
            &installed_file,
            stamp(
                INSTALLED_REPORT
                    .replace(&format!("From: {LAST_RELEASE}"), &format!("From: {previous}"))
                    .replace(&format!("Build: {BUILD}"), &format!("Build: {build}")),
            ),
        )
        .unwrap();
        let dist = p.dist.unwrap_or_else(|| self.dist.clone());
        let variant = p.variant.unwrap_or_else(|| VARIANT.into());
        let mut args = argv![
            "prepare",
            "--src",
            self.src,
            "--out",
            self.out,
            "--platform",
            platform,
            "--variant",
            variant,
            "--previous",
            previous,
            "--buildinfo",
            self.buildinfo,
            "--dist",
            dist,
            "--repo",
            self.repo,
            "--since",
            "v0.1.1",
            "--chromium-old",
            "156.0.8078.80",
            "--bench",
            bench_file,
            "--soak",
            soak_file,
            "--update-check",
            update_file,
            "--installed-update-check",
            installed_file,
            "--sandbox-evidence",
            sandbox_file,
            "--network-report",
            network_file,
        ];
        if platform == "linux" {
            // a Linux release shows its own update too: the evidence of the two runs on its own package, which holds
            // the updater of the out folder as it is now
            let updater = self.updater();
            for (option, copy) in [
                ("--own-update-check", "portable"),
                ("--own-per-user-update-check", "per-user"),
            ] {
                let file = root.join(format!("own-{copy}-update-check.txt"));
                let text = own_update_evidence(copy, &variant, &self.built.borrow(), &binary, &updater);
                fs::write(&file, text).unwrap();
                args.extend(argv![option, file]);
            }
        }
        for option in &p.without {
            let at = args
                .iter()
                .position(|a| a == option)
                .expect("an option of the usual command line");
            args.drain(at..at + 2);
        }
        args.extend(more.iter().cloned());
        self.main(&args, p.clock.unwrap_or_else(now), tweak)
    }

    pub fn with_manifest(&self, more: &[String]) -> Vec<String> {
        let mut args = argv![
            "--manifest-key",
            self.keys.join("manifest.key"),
            "--manifest-public-key",
            b64(&self.public),
            "--gh-repo",
            GH_REPO,
        ];
        if more.is_empty() {
            args.extend(argv!["--first-manifest", "--min-updater-version", BUILD]);
        } else {
            args.extend(more.iter().cloned());
        }
        args
    }

    pub fn with_adblock(&self, serial: &str) -> Vec<String> {
        argv![
            "--adblock-key",
            self.keys.join("adblock.key"),
            "--adblock-public-key",
            b64(&self.adblock_public),
            "--adblock-serial",
            serial,
        ]
    }

    pub fn publish_args(&self, dist: Option<&Path>, version: &str, public: Option<&[u8]>) -> Vec<String> {
        argv![
            "publish",
            "--dist",
            dist.unwrap_or(&self.dist),
            "--version",
            version,
            "--gh-repo",
            GH_REPO,
            "--manifest-public-key",
            b64(public.unwrap_or(&self.public)),
            "--repo",
            self.repo,
        ]
    }

    /// publish, the gh command taken by `calls` and never run.
    pub fn publish(&self, calls: &RefCell<Vec<Vec<String>>>) -> (i32, String, String) {
        self.publish_with(None, THORON, None, now(), calls)
    }

    pub fn publish_with(
        &self,
        dist: Option<&Path>,
        version: &str,
        public: Option<&[u8]>,
        clock: i64,
        calls: &RefCell<Vec<Vec<String>>>,
    ) -> (i32, String, String) {
        self.publish_told(&self.publish_args(dist, version, public), clock, calls)
    }

    /// publish with the arguments `args` (`publish_args` and what a test adds to them), the gh command taken by
    /// `calls` and never run.
    pub fn publish_told(
        &self,
        args: &[String],
        clock: i64,
        calls: &RefCell<Vec<Vec<String>>>,
    ) -> (i32, String, String) {
        self.main(args, clock, |h| {
            h.gh = Box::new(move |cmd: &[String]| {
                calls.borrow_mut().push(cmd.to_vec());
                Ok(())
            })
        })
    }

    /// SHA256SUMS signed with the fixture's made-up minisign key, as prepare signs it with --minisign-key; combine
    /// and publish check the signature with the repository's docs/release/keys/minisign.pub.
    pub fn minisign_stand_in(&self, dist: Option<&Path>) {
        let dist = dist.unwrap_or(&self.dist);
        let sums = fs::read(dist.join("SHA256SUMS")).unwrap();
        let comment = format!("timestamp:{}\tfile:SHA256SUMS\thashed", now());
        let signature = thoron_key_ceremony::minisign_sign(&self.minisign_secret, &sums, &comment).unwrap();
        fs::write(dist.join("SHA256SUMS.minisig"), signature).unwrap();
    }

    pub fn plan_with<'p>(&self, change: impl FnOnce(&mut rel::PlanOptions<'p>)) -> Result<rel::ManifestPlan, Error> {
        let mut options = rel::PlanOptions {
            channel: "stable",
            critical: false,
            min_updater_version: Some(BUILD),
            previous_manifest: None,
            halted_manifest: None,
            gh_repo: GH_REPO,
            published: now(),
            valid_days: 30,
        };
        change(&mut options);
        rel::manifest_plan(&self.src, &options)
    }

    pub fn plan(&self) -> rel::ManifestPlan {
        self.plan_with(|_| {}).unwrap()
    }

    pub fn manifest(&self, dist: Option<&Path>) -> (Vec<u8>, Vec<u8>) {
        let dist = dist.unwrap_or(&self.dist);
        (
            fs::read(dist.join("update.json")).unwrap(),
            fs::read(dist.join("update.json.sig")).unwrap(),
        )
    }

    pub fn assert_nothing_packaged(&self, dist: Option<&Path>) {
        assert!(!dist.unwrap_or(&self.dist).exists());
    }

    /// A gate of prepare: what it refuses is said, and nothing is packaged.
    pub fn refused(&self, says: &str, more: &[String]) {
        let (code, out, err) = self.prepare(more);
        assert_eq!(code, 1, "{out}{err}");
        assert!(err.contains(&format!("release: {says}")), "{says} in {err}");
        assert!(out.contains("nothing was packaged"), "{out}");
        self.assert_nothing_packaged(None);
    }

    pub fn passes(&self, more: &[String]) {
        let (code, out, err) = self.prepare(more);
        assert_eq!(code, 0, "{out}{err}");
        fs::remove_dir_all(&self.dist).unwrap();
    }
}

fn verify(raw: &[u8], signature: &[u8], public: &[u8]) -> Json {
    mf::verify(raw, signature, public, &hosts()).unwrap()
}

mod preflight_tests {
    use super::*;

    fn run_preflight(f: &Fixture, previous: &str, list: &[&str]) -> (String, Vec<String>) {
        let names: Vec<String> = list.iter().map(|s| s.to_string()).collect();
        let lister = move |_: &Path| -> Result<Vec<String>, String> { Ok(names.clone()) };
        rel::preflight(&f.src, &f.out, "win", previous, &lister).unwrap()
    }

    #[test]
    fn test_clean_build_passes() {
        let f = Fixture::new();
        let (version, problems) = run_preflight(&f, "156.0.8078.28", &GOOD_LIST);
        assert_eq!(version, "158.0.8127.3000");
        assert_eq!(problems, Vec::<String>::new());
    }

    #[test]
    fn test_version_not_set_is_refused() {
        let f = Fixture::new();
        fs::write(
            f.src.join("chrome/VERSION"),
            "MAJOR=158\nMINOR=0\nBUILD=8127\nPATCH=30\n",
        )
        .unwrap();
        let (_, problems) = run_preflight(&f, "156.0.8078.28", &GOOD_LIST);
        assert!(problems.iter().any(|p| p.contains("version set")), "{problems:?}");
    }

    #[test]
    fn test_version_must_be_higher_than_the_last_release() {
        let f = Fixture::new();
        let (_, problems) = run_preflight(&f, "158.0.8127.3000", &GOOD_LIST);
        assert!(problems.iter().any(|p| p.contains("not higher")), "{problems:?}");
    }

    #[test]
    fn test_privacy_args_are_checked() {
        let f = Fixture::new();
        fs::write(f.out.join("args.gn"), UPSTREAM_ARGS).unwrap();
        let (_, problems) = run_preflight(&f, "156.0.8078.28", &GOOD_LIST);
        assert!(problems.iter().any(|p| p.contains("enable_rlz")), "{problems:?}");
    }

    #[test]
    fn test_package_audit_runs_on_the_installer_archive() {
        let f = Fixture::new();
        let (_, problems) = run_preflight(
            &f,
            "156.0.8078.28",
            &[GOOD_LIST[0], GOOD_LIST[1], "Chrome-bin/thor_ver"],
        );
        assert!(problems.iter().any(|p| p.contains("thor_ver")), "{problems:?}");
    }
}

mod assemble_tests {
    use super::*;

    fn linux_out(f: &Fixture, version: &str) {
        fs::write(
            f.out.join("thoron-browser_158.0.8127.3000_AVX2.deb"),
            deb_with(&the_deb(), version, &[], &[]),
        )
        .unwrap();
        fs::write(f.out.join("thoron_update"), linux_updater()).unwrap();
    }

    fn sorted_names(files: &[PathBuf]) -> Vec<String> {
        let mut names: Vec<String> = files.iter().map(|p| rel::name_of(p)).collect();
        names.sort();
        names
    }

    #[test]
    fn test_a_linux_release_holds_the_deb_and_the_portable_package_made_from_it() {
        let f = Fixture::new();
        linux_out(&f, "158.0.8127.3000");
        let files = f.assemble(&f.dist, "158.0.8127.3000", "linux-x64-avx2").unwrap();
        assert_eq!(
            sorted_names(&files),
            [
                "BUILDINFO-158.0.8127.3000-linux-x64-avx2.json",
                "SHA256SUMS",
                "thoron-158.0.8127.3000-linux-x64-avx2-portable.tar.xz",
                "thoron-158.0.8127.3000-linux-x64-avx2-update.zip",
                "thoron-158.0.8127.3000-linux-x64-avx2.deb"
            ]
        );
        let sums = read(&f.dist.join("SHA256SUMS"));
        assert!(sums.contains("thoron-158.0.8127.3000-linux-x64-avx2-portable.tar.xz"));
        assert!(sums.contains("thoron-158.0.8127.3000-linux-x64-avx2-update.zip"));
        // a Linux copy that updates itself takes the .zip: the browser's updater opens no .tar.xz (P3.23)
        let packages = rel::package_files(&f.dist, "158.0.8127.3000", "linux-x64-avx2");
        let portable = packages.iter().find(|(k, _)| *k == "portable").unwrap();
        assert_eq!(
            rel::name_of(&portable.1),
            "thoron-158.0.8127.3000-linux-x64-avx2-update.zip"
        );
        assert!(!names(&f.root()).iter().any(|n| n.starts_with("linux-portable-")));
    }

    #[test]
    fn test_the_sse4_release_deb_is_a_package_of_its_own() {
        // ROADMAP P2.10: as in the APT repository, so a .deb installed by hand never upgrades into the AVX2 build
        let f = Fixture::new();
        linux_out(&f, "158.0.8127.3000");
        let files = f.assemble(&f.dist, "158.0.8127.3000", "linux-x64-sse4").unwrap();
        let made = files.iter().find(|p| rel::name_of(p).ends_with(".deb")).unwrap();
        let fields = crate::apt_repo::control_of(&fs::read(made).unwrap()).unwrap();
        let field = |name: &str| fields.iter().find(|(k, _)| k == name).unwrap().1.clone();
        assert_eq!(field("Package"), "thoron-browser-sse4");
        assert!(field("Conflicts").contains("thoron-browser"));
        assert!(read(&f.dist.join("SHA256SUMS")).contains(&rel::name_of(made)));
    }

    #[test]
    fn test_a_deb_of_another_version_or_no_updater_is_refused() {
        let f = Fixture::new();
        linux_out(&f, "158.0.8127.2900");
        let error = error_of(f.assemble(&f.dist, "158.0.8127.3000", "linux-x64-avx2"));
        assert!(matches!(error, Error::Release(_)), "{error:?}");
    }

    #[test]
    fn test_files_names_and_checksums() {
        let f = Fixture::new();
        let files = f.assemble(&f.dist, "158.0.8127.3000", "win-x64-avx2").unwrap();
        assert_eq!(
            sorted_names(&files),
            [
                "BUILDINFO-158.0.8127.3000-win-x64-avx2.json",
                "SHA256SUMS",
                "thoron-158.0.8127.3000-win-x64-avx2-installer.exe"
            ]
        );
        let sums = read(&f.dist.join("SHA256SUMS"));
        let lines: Vec<&str> = sums.lines().collect();
        let digest = sha(b"installer bytes");
        assert!(lines.contains(&format!("{digest}  thoron-158.0.8127.3000-win-x64-avx2-installer.exe").as_str()));
        assert_eq!(lines.len(), 2); // every file except SHA256SUMS itself
    }

    #[test]
    fn test_the_installer_is_found_by_the_name_the_build_gives_it() {
        let f = Fixture::new();
        fs::remove_file(f.out.join("mini_installer.exe")).unwrap();
        fs::write(f.out.join("thoron_AVX2_mini_installer.exe"), b"avx2 installer").unwrap();
        fs::write(f.out.join("thoron_AVX2_mini_installer.exe.pdb"), b"not an installer").unwrap();
        fs::write(f.out.join("ThoronSetup.exe"), b"not the installer either").unwrap();
        assert_eq!(
            rel::name_of(&rel::built_installer(&f.out, "win").unwrap().unwrap()),
            "thoron_AVX2_mini_installer.exe"
        );
        f.assemble(&f.dist, "158.0.8127.3000", "win-x64-avx2").unwrap();
        assert_eq!(
            fs::read(f.dist.join("thoron-158.0.8127.3000-win-x64-avx2-installer.exe")).unwrap(),
            b"avx2 installer"
        );
    }

    #[test]
    fn test_no_installer_or_two_installers_are_refused_before_anything_is_written() {
        let f = Fixture::new();
        fs::write(
            f.out.join("thoron_ARM64_installer.exe"),
            b"left by another configuration",
        )
        .unwrap();
        assert_raises_regex(
            f.assemble(&f.dist, "158.0.8127.3000", "win-x64-avx2"),
            "more than one installer",
        );
        assert!(!f.dist.exists());
        for name in ["mini_installer.exe", "thoron_ARM64_installer.exe"] {
            fs::remove_file(f.out.join(name)).unwrap();
        }
        assert_raises_regex(
            rel::built_installer(&f.out, "win"),
            "no installer.*build mini_installer",
        );
        assert_raises_regex(rel::built_installer(&f.out, "linux"), "no installer.*stable_deb");
    }

    #[test]
    fn test_symbols_are_kept_beside_the_release_folder_never_in_it() {
        let f = Fixture::new();
        let chrome_bin = f.out.join("Chrome-bin");
        fs::create_dir_all(chrome_bin.join("158.0.8127.3000")).unwrap();
        fs::write(chrome_bin.join("thoron.exe"), b"exe").unwrap();
        fs::write(chrome_bin.join("158.0.8127.3000/chrome.dll"), b"dll").unwrap();
        for name in [
            "chrome.dll.pdb",
            "thoron.exe.pdb",
            "mini_installer.exe.pdb",
            "unit_tests.exe.pdb",
        ] {
            fs::write(f.out.join(name), name).unwrap();
        }
        f.assemble(&f.dist, "158.0.8127.3000", "win-x64-avx2").unwrap();
        let programs = argv!["mini_installer.exe", "ThoronSetup.exe"];
        let kept = rel::keep_symbols(
            &f.out,
            &f.dist,
            "158.0.8127.3000",
            "win-x64-avx2",
            Some(&chrome_bin),
            &programs,
        )
        .unwrap()
        .unwrap();
        assert_eq!(kept, f.root().join("dist-symbols").join("win-x64-avx2"));
        // a test program's symbols are not kept
        assert_eq!(
            names(&kept),
            [
                "BUILDINFO-158.0.8127.3000-win-x64-avx2.json",
                "SHA256SUMS",
                "chrome.dll.pdb",
                "mini_installer.exe.pdb",
                "thoron.exe.pdb"
            ]
        );
        assert!(!fs::read_dir(&f.dist)
            .unwrap()
            .flatten()
            .any(|e| rel::name_of(&e.path()).ends_with(".pdb") || e.path().is_dir()));
        assert_eq!(rel::checksum_problems(&f.dist).unwrap(), Vec::<String>::new());
        assert_eq!(read(&kept.join("SHA256SUMS")).lines().count(), 4);
        assert_raises_regex(
            rel::keep_symbols(
                &f.out,
                &f.dist,
                "158.0.8127.3000",
                "win-x64-avx2",
                Some(&chrome_bin),
                &[],
            ),
            "never overwritten",
        );
    }

    #[test]
    fn test_no_symbols_kept_when_the_build_wrote_none() {
        let f = Fixture::new();
        f.assemble(&f.dist, "158.0.8127.3000", "win-x64-avx2").unwrap();
        let kept = rel::keep_symbols(
            &f.out,
            &f.dist,
            "158.0.8127.3000",
            "win-x64-avx2",
            None,
            &argv!["mini_installer.exe"],
        )
        .unwrap();
        assert_eq!(kept, None);
        assert!(!f.root().join("dist-symbols").exists());
    }

    #[test]
    fn test_a_signer_signs_the_release_copies_before_the_checksums() {
        // S.8: a stand-in for thoron-release authenticode sign that marks the files it is given
        let f = Fixture::new();
        let mut signed: Vec<PathBuf> = Vec::new();
        let mut signer = |files: &[PathBuf]| -> Result<(), Error> {
            for file in files {
                signed.push(file.clone());
                let mut data = fs::read(file).unwrap();
                data.extend(b"+signed");
                fs::write(file, data).unwrap();
            }
            Ok(())
        };
        rel::assemble(
            &f.out,
            &f.dist,
            "158.0.8127.3000",
            "win-x64-avx2",
            &f.buildinfo,
            &mut Assembly::default(),
            Some(&mut signer),
            &Hooks::default(),
        )
        .unwrap();
        let installer = f.dist.join("thoron-158.0.8127.3000-win-x64-avx2-installer.exe");
        assert_eq!(signed, std::slice::from_ref(&installer));
        assert_eq!(fs::read(&installer).unwrap(), b"installer bytes+signed");
        assert_eq!(fs::read(f.out.join("mini_installer.exe")).unwrap(), b"installer bytes"); // the build's own
        assert_eq!(rel::checksum_problems(&f.dist).unwrap(), Vec::<String>::new());
        // the sums are of the signed bytes
    }

    #[test]
    fn test_the_signing_command_is_the_one_written_in_its_file() {
        let f = Fixture::new();
        let command_file = f.root().join("sign.json");
        fs::write(
            &command_file,
            "[\"py\", \"-3\", \"-I\", \"authenticode.py\", \"sign\", \"--thumbprint\", \"AB\"]",
        )
        .unwrap();
        let done = |code: i32| crate::run::Done {
            code: Some(code),
            stdout: Vec::new(),
            stderr: b"SignTool Error: no certificate".to_vec(),
        };
        let calls: RefCell<Vec<Vec<String>>> = RefCell::new(Vec::new());
        {
            let mut signer = rel::authenticode_signer(
                &command_file,
                Box::new(|c: &[String]| -> Result<crate::run::Done, String> {
                    calls.borrow_mut().push(c.to_vec());
                    Ok(done(0))
                }),
            )
            .unwrap();
            signer(&[PathBuf::from("a.exe"), PathBuf::from("b.dll")]).unwrap();
        }
        assert_eq!(
            calls.into_inner(),
            [argv![
                "py",
                "-3",
                "-I",
                "authenticode.py",
                "sign",
                "--thumbprint",
                "AB",
                "a.exe",
                "b.dll"
            ]]
        );
        let mut failing = rel::authenticode_signer(
            &command_file,
            Box::new(move |_: &[String]| -> Result<crate::run::Done, String> { Ok(done(1)) }),
        )
        .unwrap();
        assert_raises_regex(failing(&[PathBuf::from("a.exe")]), "signing stopped with 1");
        fs::write(&command_file, "{\"not\": \"a list\"}").unwrap();
        assert_raises_regex(
            rel::authenticode_signer(&command_file, Box::new(rel::real_signing_run)).map(|_| ()),
            "JSON list",
        );
    }

    #[test]
    fn test_a_signed_copy_leaves_the_build_file_as_it_was() {
        let f = Fixture::new();
        let mut signer = |files: &[PathBuf]| -> Result<(), Error> {
            for file in files {
                fs::write(file, b"signed").unwrap();
            }
            Ok(())
        };
        let copy = rel::signed_copy(&f.out.join("thoron_update.exe"), &f.root().join("signed"), &mut signer).unwrap();
        assert_eq!(fs::read(&copy).unwrap(), b"signed");
        assert_ne!(fs::read(f.out.join("thoron_update.exe")).unwrap(), b"signed");
    }

    #[test]
    fn test_unsigned_programs_are_named() {
        let f = Fixture::new();
        fs::create_dir(f.out.join("Chrome-bin")).unwrap();
        fs::write(f.out.join("Chrome-bin").join("thoron.exe"), b"MZ").unwrap();
        let mut check = |files: &[PathBuf]| -> Result<Vec<(PathBuf, String)>, String> {
            Ok(files
                .iter()
                .map(|f| (f.clone(), "not signed as Windows trusts it (NotSigned)".to_string()))
                .collect())
        };
        let found = rel::signature_problems(&[f.out.join("Chrome-bin")], &mut check).unwrap();
        assert_eq!(found, ["thoron.exe: not signed as Windows trusts it (NotSigned)"]);
    }

    #[test]
    fn test_the_public_keys_given_must_be_the_ones_the_build_holds() {
        // the fixture's args.gn is composed with Thoron's decisions: the keys of docs/release/KEYS.md
        let f = Fixture::new();
        let update = "VfnqnfZ76GAmWa6V6UHYOoXcHLAKluq0TeqN+RvwvqI=";
        let adblock = "lGdvmUJtZE+Lej3xAjNMkl3xiurR/94S9QTJ9YSGaw0=";
        assert_eq!(
            rel::built_in_key_problems(&f.out, Some(update), Some(adblock)),
            Vec::<String>::new()
        );
        assert_eq!(rel::built_in_key_problems(&f.out, None, None), Vec::<String>::new());
        let other = "9i/S9Os0cVBrrPIeJJEiTNqJucILUa97MBNquyuERHM=";
        let found = rel::built_in_key_problems(&f.out, Some(other), Some(other));
        let firsts: Vec<&str> = found.iter().map(|p| p.split(' ').next().unwrap()).collect();
        assert_eq!(firsts, ["--manifest-public-key", "--adblock-public-key"]);
    }

    #[test]
    fn test_refuses_to_overwrite_an_existing_release_folder() {
        let f = Fixture::new();
        f.assemble(&f.dist, "158.0.8127.3000", "win-x64-avx2").unwrap();
        let error = error_of(f.assemble(&f.dist, "158.0.8127.3000", "win-x64-avx2"));
        assert!(matches!(error, Error::Release(_)));
    }

    #[test]
    fn test_variant_names_are_checked() {
        let f = Fixture::new();
        let error = error_of(f.assemble(&f.dist, "158.0.8127.3000", "win x64; rm -rf"));
        assert!(matches!(error, Error::Release(_)));
    }
}

/// SHA256SUMS signed with the repository's own minisign code, checked with the published key first.
mod sign_tests {
    use super::*;

    struct Signing {
        tmp: Temp,
        secret: String,
        dist: PathBuf,
        key: PathBuf,
    }

    fn set_up() -> Signing {
        let tmp = Temp::new("release-sign");
        let (secret, public) = thoron_key_ceremony::minisign_new().unwrap();
        put(&tmp.join("repo").join(rel::MINISIGN_PUBLIC), public.as_bytes());
        let dist = tmp.join("dist");
        fs::create_dir(&dist).unwrap();
        fs::write(dist.join("SHA256SUMS"), "00  thoron.zip\n").unwrap();
        let key = tmp.join("minisign.key");
        fs::write(&key, &secret).unwrap();
        Signing { tmp, secret, dist, key }
    }

    #[test]
    fn test_the_signature_verifies_with_the_published_key() {
        let s = set_up();
        let sig = rel::sign(&s.dist, &s.key, Some(&s.tmp.join("repo")), Some(1800000000)).unwrap();
        let text = read(&sig);
        let public = read(&s.tmp.join("repo").join(rel::MINISIGN_PUBLIC));
        assert!(!s.secret.is_empty());
        assert!(
            thoron_key_ceremony::minisign_verifies(&public, &fs::read(s.dist.join("SHA256SUMS")).unwrap(), &text)
                .unwrap()
        );
        assert!(text.contains("trusted comment: timestamp:1800000000\tfile:SHA256SUMS\thashed"));
    }

    #[test]
    fn test_another_key_signs_nothing() {
        let s = set_up();
        let (other, _) = thoron_key_ceremony::minisign_new().unwrap();
        fs::write(&s.key, other).unwrap();
        assert_raises_regex(
            rel::sign(&s.dist, &s.key, Some(&s.tmp.join("repo")), None),
            "is not the key",
        );
        assert!(!s.dist.join("SHA256SUMS.minisig").exists());
    }

    #[test]
    fn test_a_key_that_cannot_sign_says_why() {
        // the Python script stopped here with the key tool's own words; nothing is signed
        let s = set_up();
        fs::write(&s.key, "untrusted comment: not a key\nAAAA\n").unwrap();
        let error = error_of(rel::sign(&s.dist, &s.key, Some(&s.tmp.join("repo")), None));
        assert!(matches!(error, Error::Release(_)), "{error:?}");
        assert!(!error.to_string().contains("ValueError"), "{error}");
        assert!(!s.dist.join("SHA256SUMS.minisig").exists());
    }
}

mod publish_tests {
    use super::*;

    #[test]
    fn test_always_a_draft_and_never_unsigned() {
        let tmp = Temp::new("release-publish");
        let dist = tmp.path().to_path_buf();
        let calls: RefCell<Vec<Vec<String>>> = RefCell::new(Vec::new());
        let gh = |cmd: &[String]| -> Result<(), Error> {
            calls.borrow_mut().push(cmd.to_vec());
            Ok(())
        };
        fs::write(dist.join("SHA256SUMS"), "x  a\n").unwrap();
        fs::write(dist.join("NOTES.md"), "# Thoron\n").unwrap();
        assert_raises_regex(
            rel::publish(&dist, "158.0.8127.3000", "KuchiSofts/thoron", &gh),
            "signature",
        );
        fs::write(dist.join("SHA256SUMS.minisig"), "sig").unwrap();
        assert_raises_regex(
            rel::publish(&dist, "158.0.8127.3000", "KuchiSofts/thoron", &gh),
            "no one commit for the tag to stand on",
        );
        assert!(calls.borrow().is_empty());
        fs::write(dist.join(record_name()), format!("{{\"thoron_commit\": \"{COMMIT}\"}}")).unwrap();
        rel::publish(&dist, "158.0.8127.3000", "KuchiSofts/thoron", &gh).unwrap();
        let cmd = calls.borrow().last().unwrap().clone();
        assert_eq!(cmd[..3], argv!["gh", "release", "create"]);
        assert!(cmd.contains(&"--draft".to_string()));
        assert!(cmd.contains(&"v158.0.8127.3000".to_string()));
        let after = |flag: &str| cmd[cmd.iter().position(|c| c == flag).unwrap() + 1].clone();
        assert_eq!(after("--repo"), "KuchiSofts/thoron");
        assert_eq!(after("--target"), COMMIT); // the tag stands on the commit that was built
        assert!(!cmd.contains(&"--discussion-category".to_string())); // gh refuses it for a draft
    }
}

/// S.9: prepare itself writes the security fixes and the hand-written opening into the notes.
mod notes_tests {
    use super::*;

    fn notes(f: &ReleaseFixture) -> String {
        read(&f.dist.join("NOTES.md"))
    }

    #[test]
    fn test_the_banner_is_linked_at_the_built_commit_which_a_draft_already_has() {
        let f = ReleaseFixture::new();
        let (code, out, err) = f.prepare(&f.with_manifest(&[]));
        assert_eq!(code, 0, "{out}{err}");
        let first = notes(&f).lines().next().unwrap_or("").to_string();
        assert!(
            first.starts_with("![Thoron](https://raw.githubusercontent.com/"),
            "{first}"
        );
        assert!(first.contains(&format!("/{COMMIT}/branding/")), "{first}");
    }

    #[test]
    fn test_without_the_comparison_of_the_patches_no_notes_are_written() {
        let f = ReleaseFixture::new();
        let (code, _, err) = f.prepare_with(&f.with_manifest(&[]), Prep::default(), |h| {
            h.patches = Box::new(|_: &Path, _: &str| Err("git show ended with 128".into()));
        });
        assert_ne!(code, 0);
        assert!(err.contains("git show ended with 128"), "{err}");
        assert!(!f.dist.join("NOTES.md").exists());
    }

    #[test]
    fn test_prepare_names_the_security_fixes_and_opens_with_the_highlights() {
        let f = ReleaseFixture::new();
        let (code, _, err) = f.prepare(&argv!["--security", f.security, "--highlights", f.highlights]);
        assert_eq!(code, 0, "{err}");
        let notes = notes(&f);
        assert!(notes.contains("- Added: `ks-new.patch`"), "{notes}");
        assert!(notes.contains(&format!("## Highlights\n\n{HIGHLIGHTS}\n")));
        assert!(notes.contains(
            "### Security fixes\n\n- CVE-2026-0001 (High): Use after free in V8\n- CVE-2026-0002 (Medium): Out of \
             bounds read in Skia\n"
        ));
        let order: Vec<usize> = [
            "## Highlights",
            "## Chromium",
            "### Security fixes",
            "## Thoron changes",
            "## Downloads",
        ]
        .iter()
        .map(|h| notes.find(h).unwrap())
        .collect();
        let mut sorted = order.clone();
        sorted.sort();
        assert_eq!(order, sorted);
        assert!(notes.contains(&format!("| `{}` | `{}` |", installer(), sha(b"installer bytes"))));
    }

    #[test]
    fn test_without_them_the_notes_are_as_before() {
        let f = ReleaseFixture::new();
        assert_eq!(f.prepare(&[]).0, 0);
        let notes = notes(&f);
        assert!(!notes.contains("Security fixes"));
        assert!(!notes.contains("Highlights"));
        assert!(notes.contains("Chromium 156.0.8078.80 to 158.0.8127.30"));
        assert!(notes.contains("- **Tabs:** tab groups are kept."));
    }

    #[test]
    fn test_a_security_list_written_with_a_byte_order_mark_is_read() {
        let f = ReleaseFixture::new();
        fs::write(&f.security, format!("\u{feff}{SECURITY}")).unwrap();
        assert_eq!(f.prepare(&argv!["--security", f.security]).0, 0);
        assert!(notes(&f).contains("- CVE-2026-0001 (High): Use after free in V8"));
    }

    #[test]
    fn test_a_security_list_that_is_none_stops_before_anything_is_packaged() {
        let f = ReleaseFixture::new();
        let without_title = "[{\"cve\": \"CVE-2026-0001\", \"severity\": \"High\"}]";
        let spicy =
            "[{\"cve\": \"CVE-2026-0002\", \"severity\": \"Spicy\", \"title\": \"Out of bounds read in Skia\"}]";
        for (name, content, says) in [
            ("not JSON", "CVE-2026-0001 High", "security.json is not JSON"),
            ("no list", "{}", "a JSON list of at least one fix"),
            ("an empty list", "[]", "a JSON list of at least one fix"),
            (
                "a fix without a title",
                without_title,
                "fix 1: title must be one line of text",
            ),
            (
                "a severity of our own",
                spicy,
                "fix 1: severity must be one of Critical, High, Medium, Low",
            ),
        ] {
            fs::write(&f.security, content).unwrap();
            let (code, _, err) = f.prepare(&argv!["--security", f.security]);
            assert_eq!(code, 2, "{name}");
            assert!(err.contains(says), "{name}: {err}");
            f.assert_nothing_packaged(None);
        }
    }

    #[test]
    fn test_empty_highlights_and_a_missing_file_stop_before_anything_is_packaged() {
        let f = ReleaseFixture::new();
        fs::write(&f.highlights, " \n").unwrap();
        let (code, _, err) = f.prepare(&argv!["--highlights", f.highlights]);
        assert_eq!(code, 2);
        assert!(err.contains("highlights.md is empty"), "{err}");
        let (code, _, err) = f.prepare(&argv!["--security", f.security.with_file_name("missing.json")]);
        assert_eq!(code, 2);
        assert!(err.contains("missing.json"), "{err}");
        f.assert_nothing_packaged(None);
    }
}

mod key_tests {
    use super::*;

    #[test]
    fn test_a_key_file_inside_the_repository_the_build_or_the_release_folder_is_not_even_read() {
        let f = ReleaseFixture::new();
        let folders: Vec<&Path> = vec![&f.repo, &f.src, &f.out, &f.dist];
        let reads = RefCell::new(0);
        let hooks = Hooks {
            read_private_key: Box::new(|_: &Path| -> Result<[u8; 32], mf::Error> {
                *reads.borrow_mut() += 1;
                panic!("read")
            }),
            ..Hooks::default()
        };
        for folder in &folders {
            let up = folder.join("..").join(rel::name_of(folder)).join("release.key");
            for path in [folder.join("release.key"), folder.join("keys/deep/release.key"), up] {
                let error = error_of(rel::read_signing_key(&path, "--manifest-key", &folders, &hooks));
                assert!(
                    error.to_string().contains("--manifest-key: the key file is inside"),
                    "{path:?}: {error}"
                );
            }
        }
        assert_eq!(*reads.borrow(), 0);
    }

    #[test]
    fn test_a_key_file_elsewhere_is_read_by_the_manifest_tool() {
        let f = ReleaseFixture::new();
        let path = f.keys.join("manifest.key");
        let asked: RefCell<Vec<PathBuf>> = RefCell::new(Vec::new());
        let hooks = Hooks {
            read_private_key: Box::new(|p: &Path| {
                asked.borrow_mut().push(p.to_path_buf());
                Ok(f.private)
            }),
            ..Hooks::default()
        };
        let folders: Vec<&Path> = vec![&f.repo, &f.dist];
        assert_eq!(
            rel::read_signing_key(&path, "--manifest-key", &folders, &hooks).unwrap(),
            f.private
        );
        drop(hooks);
        assert_eq!(asked.into_inner(), [path]);
    }

    #[test]
    fn test_a_file_that_holds_no_key_is_refused_without_showing_what_it_holds() {
        let f = ReleaseFixture::new();
        let secret = b64(&f.private[..31]); // a key cut short: 31 bytes
        put(&f.keys.join("manifest.key"), secret.as_bytes());
        let folders: Vec<&Path> = vec![&f.repo];
        let error = error_of(rel::read_signing_key(
            &f.keys.join("manifest.key"),
            "--manifest-key",
            &folders,
            &Hooks::default(),
        ));
        let text = error.to_string();
        assert!(
            text.contains("--manifest-key: the key file does not hold a 32-byte key"),
            "{text}"
        );
        assert!(!text.contains(&secret));
        fs::remove_dir_all(&f.keys).unwrap();
    }

    #[test]
    fn test_a_public_key_is_32_usable_bytes_in_base64() {
        let f = ReleaseFixture::new();
        assert_eq!(
            rel::public_key_from(&b64(&f.public), "--manifest-public-key").unwrap(),
            f.public
        );
        let mut small = [0u8; 32];
        small[0] = 1;
        for (name, given) in [
            ("no base64", "not base64!".to_string()),
            ("a short key", b64(&f.public[..31])),
            ("a key of zeros", b64(&[0u8; 32])),
            ("a key of small order", b64(&small)),
        ] {
            let error = error_of(rel::public_key_from(&given, "--manifest-public-key"));
            assert!(error.to_string().contains("--manifest-public-key"), "{name}");
        }
    }
}

/// P3.2, piece by piece: the plan, the packages from the files on disk, the checks before packaging, and the two
/// files written.
mod manifest_parts_tests {
    use super::*;

    fn assembled(f: &ReleaseFixture) -> PathBuf {
        f.assemble(&f.dist, BUILD, VARIANT).unwrap();
        f.dist.clone()
    }

    fn entry(url: &str, data: &[u8]) -> Json {
        Json::map([
            ("url", Json::from(url)),
            ("size", Json::from(data.len() as i64)),
            ("sha256", Json::from(sha(data))),
        ])
    }

    fn write_manifest(
        f: &ReleaseFixture,
        dist: &Path,
        plan: &rel::ManifestPlan,
        variant: &str,
        public: &[u8; 32],
        now: i64,
        hooks: &Hooks,
    ) -> Result<Vec<PathBuf>, Error> {
        rel::write_manifest(dist, plan, BUILD, variant, &f.private, public, now, hooks)
    }

    #[test]
    fn test_thorons_own_version_is_read_from_the_build_tree() {
        let f = ReleaseFixture::new();
        assert_eq!(rel::read_thoron_version(&f.src).unwrap().as_deref(), Some(THORON));
        f.set_version(BUILD, None);
        assert_eq!(rel::read_thoron_version(&f.src).unwrap(), None);
        assert_raises_regex(f.plan_with(|_| {}), "version thoron");
    }

    #[test]
    fn test_a_package_is_served_from_the_release_tagged_with_thorons_version() {
        let f = ReleaseFixture::new();
        assert_eq!(rel::release_tag(THORON), "v0.1.2");
        assert_eq!(f.plan().tag(), "v0.1.2");
        assert_eq!(rel::download_url(GH_REPO, "v0.1.2", &installer()), installer_url());
        assert_eq!(mf::url_problem(&Json::from(installer_url()), &hosts()), None);
        assert_raises_regex(
            f.plan_with(|o| o.gh_repo = "github.com/KuchiSofts/thoron"),
            "--gh-repo must look like",
        );
    }

    #[test]
    fn test_the_packages_are_the_files_in_the_release_folder() {
        let f = ReleaseFixture::new();
        let dist = assembled(&f);
        let full = entry(&installer_url(), b"installer bytes");
        assert_eq!(
            rel::package_files(&dist, BUILD, VARIANT),
            [("installed", dist.join(installer()))]
        );
        assert_eq!(
            rel::manifest_packages(&dist, BUILD, VARIANT, GH_REPO, "v0.1.2").unwrap(),
            Json::map([(VARIANT, Json::map([("installed", Json::map([("full", full)]))]))])
        );
        fs::write(dist.join(installer()), b"another installer").unwrap(); // what is on disk is what is named
        let changed = rel::manifest_packages(&dist, BUILD, VARIANT, GH_REPO, "v0.1.2").unwrap();
        let full = changed
            .get(VARIANT)
            .unwrap()
            .get("installed")
            .unwrap()
            .get("full")
            .unwrap();
        assert_eq!(
            (full.get("size").unwrap().as_int(), full.get("sha256").unwrap().as_str()),
            (Some(17), Some(sha(b"another installer").as_str()))
        );
        fs::remove_file(dist.join(installer())).unwrap();
        assert_eq!(
            rel::manifest_packages(&dist, BUILD, VARIANT, GH_REPO, "v0.1.2").unwrap(),
            Json::map(Vec::<(&str, Json)>::new())
        );
    }

    #[test]
    fn test_the_first_manifest_is_told_the_oldest_updater_and_later_ones_keep_it() {
        let f = ReleaseFixture::new();
        assert_raises_regex(
            f.plan_with(|o| o.min_updater_version = None),
            "the first manifest of a channel needs --min-updater-version",
        );
        let first = f
            .plan_with(|o| o.min_updater_version = Some("158.0.8127.2900"))
            .unwrap();
        assert_eq!(
            (first.min_updater_version.as_str(), first.previous.is_none()),
            ("158.0.8127.2900", true)
        );
        let dist = assembled(&f);
        write_manifest(&f, &dist, &first, VARIANT, &f.public, now(), &Hooks::default()).unwrap();
        f.set_version(NEXT_BUILD, Some(NEXT_THORON));
        let previous = dist.join("update.json");
        let kept = f
            .plan_with(|o| {
                o.min_updater_version = None;
                o.previous_manifest = Some(&previous);
            })
            .unwrap();
        assert_eq!(kept.min_updater_version, "158.0.8127.2900");
        assert_eq!(
            kept.previous.as_ref().unwrap().get("serial").unwrap().as_int(),
            Some(2026120100)
        );
        let raised = f.plan_with(|o| o.previous_manifest = Some(&previous)).unwrap();
        assert_eq!(raised.min_updater_version, BUILD);
    }

    #[test]
    fn test_what_is_given_as_the_manifest_before_must_be_one() {
        let f = ReleaseFixture::new();
        let other = f.buildinfo.clone(); // a file given by mistake
        assert_raises_regex(
            f.plan_with(|o| o.previous_manifest = Some(&other)),
            "--previous-manifest is not a manifest",
        );
        assert_raises_regex(
            f.plan_with(|o| o.halted_manifest = Some(&other)),
            "--halted is not a manifest",
        );
        let missing = other.with_file_name("missing.json");
        let error = error_of(f.plan_with(|o| o.previous_manifest = Some(&missing)));
        assert!(matches!(error, Error::Os { .. }), "{error:?}");
    }

    #[test]
    fn test_a_release_that_can_have_a_manifest_has_no_problem() {
        let f = ReleaseFixture::new();
        assert_eq!(
            rel::manifest_problems(&f.plan(), BUILD, VARIANT, &f.private, &f.public).unwrap(),
            Vec::<String>::new()
        );
    }

    #[test]
    fn test_what_stops_a_manifest_is_found_before_anything_is_packaged() {
        let f = ReleaseFixture::new();
        let problems = |plan: &rel::ManifestPlan, build: &str, variant: &str, public: &[u8; 32]| {
            rel::manifest_problems(plan, build, variant, &f.private, public).unwrap()
        };
        let plan = f.plan();
        assert!(problems(&plan, BUILD, VARIANT, &keygen().1)[0]
            .contains("--manifest-key does not belong to the public key"));
        assert!(problems(&plan, BUILD, "win-x64-avx10", &f.public)[0]
            .contains("win-x64-avx10 is not a variant a manifest can name"));
        // P3.23: Linux copies update themselves
        assert_eq!(
            problems(&plan, BUILD, "linux-x64-avx2", &f.public),
            Vec::<String>::new()
        );
        let higher = f.plan_with(|o| o.min_updater_version = Some(NEXT_BUILD)).unwrap();
        assert!(problems(&higher, BUILD, VARIANT, &f.public)
            .contains(&"min_updater_version: must not be higher than version".to_string()));
        let long = f.plan_with(|o| o.valid_days = 91).unwrap();
        assert!(problems(&long, BUILD, VARIANT, &f.public)
            .contains(&"expires: must be at most 90 days after published".to_string()));
        let upper = f.plan_with(|o| o.channel = "Stable").unwrap();
        assert!(problems(&upper, BUILD, VARIANT, &f.public)[0].starts_with("channel: must be a lower-case name"));
        f.assert_nothing_packaged(None);
    }

    #[test]
    fn test_a_manifest_must_follow_the_one_before_it() {
        let f = ReleaseFixture::new();
        let dist = assembled(&f);
        write_manifest(&f, &dist, &f.plan(), VARIANT, &f.public, now(), &Hooks::default()).unwrap();
        let previous = dist.join("update.json");
        let problems = |build: &str, thoron: &str, change: &dyn Fn(&mut rel::PlanOptions)| {
            f.set_version(build, Some(thoron));
            let plan = f
                .plan_with(|o| {
                    o.min_updater_version = None;
                    o.previous_manifest = Some(&previous);
                    change(o);
                })
                .unwrap();
            rel::manifest_problems(&plan, build, VARIANT, &f.private, &f.public).unwrap()
        };
        let same = |_: &mut rel::PlanOptions| {};
        assert_eq!(problems(NEXT_BUILD, NEXT_THORON, &same), Vec::<String>::new());
        assert_eq!(problems(BUILD, THORON, &same), Vec::<String>::new()); // the same release, signed again
        assert_eq!(
            problems("158.0.8127.2900", NEXT_THORON, &same),
            ["min_updater_version: must not be higher than version"]
        );
        assert_eq!(
            problems("158.0.8127.2900", NEXT_THORON, &|o| o.min_updater_version =
                Some("158.0.8127.2900")),
            ["version: 158.0.8127.2900 is lower than the previous manifest's 158.0.8127.3000"]
        );
        assert_eq!(
            problems(NEXT_BUILD, THORON, &same),
            ["thoron_version: 0.1.2 is not higher than the previous release 0.1.2"]
        );
        assert_eq!(
            problems(NEXT_BUILD, NEXT_THORON, &|o| o.channel = "beta"),
            ["channel: beta cannot follow a manifest of channel stable"]
        );
        assert!(problems(NEXT_BUILD, NEXT_THORON, &|o| o.published = now() - DAY)[0]
            .contains("serial: the manifest before this one has 2026120100"));
    }

    #[test]
    fn test_the_manifest_written_is_signed_and_verifies_with_the_public_key() {
        let f = ReleaseFixture::new();
        let dist = assembled(&f);
        let plan = f.plan_with(|o| o.critical = true).unwrap();
        let written = write_manifest(&f, &dist, &plan, VARIANT, &f.public, now(), &Hooks::default()).unwrap();
        assert_eq!(written, [dist.join("update.json"), dist.join("update.json.sig")]);
        let (raw, signature) = f.manifest(None);
        assert_eq!(signature.len(), 64);
        let data = verify(&raw, &signature, &f.public);
        assert_eq!(raw, mf::canonical(&data).unwrap());
        assert_eq!(data.get("critical"), Some(&Json::Bool(true)));
        assert_eq!(
            data.get("packages").unwrap(),
            &rel::manifest_packages(&dist, BUILD, VARIANT, GH_REPO, "v0.1.2").unwrap()
        );
        assert_eq!(
            signature,
            mf::sign(&raw, &f.private, &f.public, &hosts(), now()).unwrap()
        );
        assert!(matches!(
            mf::verify(&raw, &signature, &keygen().1, &hosts()),
            Err(mf::Error::Signature(_))
        ));
    }

    #[test]
    fn test_nothing_is_written_when_the_manifest_cannot_be_signed() {
        let f = ReleaseFixture::new();
        let dist = assembled(&f);
        let before = [record_name(), "SHA256SUMS".into(), installer()];
        let hooks = Hooks::default();
        // another key's other half
        let error = error_of(write_manifest(
            &f,
            &dist,
            &f.plan(),
            VARIANT,
            &keygen().1,
            now(),
            &hooks,
        ));
        assert!(matches!(error, Error::Manifest(mf::Error::Value(_))), "{error:?}");
        assert_eq!(names(&dist), before);
        // a clock behind the manifest
        let error = error_of(write_manifest(
            &f,
            &dist,
            &f.plan(),
            VARIANT,
            &f.public,
            now() - DAY,
            &hooks,
        ));
        assert!(matches!(error, Error::Manifest(mf::Error::Manifest(_))), "{error:?}");
        assert_eq!(names(&dist), before);
        // a variant without a package
        let error = error_of(write_manifest(
            &f,
            &dist,
            &f.plan(),
            "win-x64-sse4",
            &f.public,
            now(),
            &hooks,
        ));
        assert!(matches!(error, Error::Release(_)), "{error:?}");
        assert_eq!(names(&dist), before);
    }

    #[test]
    fn test_a_manifest_in_the_folder_is_never_overwritten() {
        let f = ReleaseFixture::new();
        let dist = assembled(&f);
        fs::write(dist.join("update.json"), b"the one before\n").unwrap();
        let error = error_of(write_manifest(
            &f,
            &dist,
            &f.plan(),
            VARIANT,
            &f.public,
            now(),
            &Hooks::default(),
        ));
        assert!(
            matches!(
                error,
                Error::Os {
                    class: "FileExistsError",
                    ..
                }
            ),
            "{error:?}"
        );
        assert_eq!(fs::read(dist.join("update.json")).unwrap(), b"the one before\n");
        assert!(!dist.join("update.json.sig").exists());
    }

    #[test]
    fn test_a_manifest_never_stays_in_the_folder_without_its_signature() {
        let f = ReleaseFixture::new();
        let dist = assembled(&f);
        fs::write(dist.join("update.json.sig"), b"left from before").unwrap(); // the second file cannot be written
        let error = error_of(write_manifest(
            &f,
            &dist,
            &f.plan(),
            VARIANT,
            &f.public,
            now(),
            &Hooks::default(),
        ));
        assert!(
            matches!(
                error,
                Error::Os {
                    class: "FileExistsError",
                    ..
                }
            ),
            "{error:?}"
        );
        assert!(!dist.join("update.json").exists());
        assert_eq!(fs::read(dist.join("update.json.sig")).unwrap(), b"left from before");
        fs::remove_file(dist.join("update.json.sig")).unwrap();
        // what was written does not read back
        let hooks = Hooks {
            verify_manifest: Box::new(
                |_: &[u8], _: &[u8], _: &[u8], _: &mf::Hosts| -> Result<Json, mf::Error> {
                    Err(mf::Error::Signature("changed on the way to the disk".into()))
                },
            ),
            ..Hooks::default()
        };
        let error = error_of(write_manifest(&f, &dist, &f.plan(), VARIANT, &f.public, now(), &hooks));
        assert!(matches!(error, Error::Manifest(mf::Error::Signature(_))), "{error:?}");
        assert_eq!(names(&dist), [record_name(), "SHA256SUMS".into(), installer()]);
    }
}

/// ROADMAP P2.12: several variants in one release, from the single-variant folders prepare made.
mod combine_tests {
    use super::*;

    fn two(f: &ReleaseFixture) -> (PathBuf, PathBuf) {
        let avx2 = f.dist.clone();
        let (code, out, err) = f.prepare(&f.with_manifest(&[]));
        assert_eq!(code, 0, "{out}{err}");
        f.minisign_stand_in(Some(&avx2));
        let sse4 = avx2.with_file_name("dist-sse4");
        f.record(vec![("variant", str_value("win-x64-sse4"))]);
        let (code, out, err) = f.prepare_with(
            &f.with_manifest(&[]),
            Prep {
                dist: Some(sse4.clone()),
                variant: Some("win-x64-sse4".into()),
                ..Prep::default()
            },
            |_| {},
        );
        assert_eq!(code, 0, "{out}{err}");
        f.minisign_stand_in(Some(&sse4));
        (avx2, sse4)
    }

    fn combine(f: &ReleaseFixture, sources: &[&Path]) -> (i32, String, String, PathBuf) {
        let dist = f.dist.with_file_name("dist-all");
        let mut args = argv!["combine"];
        for source in sources {
            args.extend(argv!["--from", source]);
        }
        args.extend(argv![
            "--dist",
            dist,
            "--repo",
            f.repo,
            "--manifest-key",
            f.keys.join("manifest.key"),
            "--manifest-public-key",
            b64(&f.public),
        ]);
        let (code, out, err) = f.main(&args, now(), |_| {});
        (code, out, err, dist)
    }

    #[test]
    fn test_one_release_with_every_variant() {
        let f = ReleaseFixture::new();
        let (avx2, sse4) = two(&f);
        let (code, out, err, dist) = combine(&f, &[&avx2, &sse4]);
        assert_eq!(code, 0, "{out}{err}");
        assert!(out.contains("variants win-x64-avx2, win-x64-sse4"), "{out}");
        let found = names(&dist);
        for variant in ["win-x64-avx2", "win-x64-sse4"] {
            assert!(found.contains(&format!("thoron-{BUILD}-{variant}-installer.exe")));
            assert!(found.contains(&format!("BUILDINFO-{BUILD}-{variant}.json")));
        }
        let (raw, sig) = f.manifest(Some(&dist));
        let data = verify(&raw, &sig, &f.public);
        let mut variants: Vec<String> = data
            .get("packages")
            .and_then(Json::as_map)
            .unwrap()
            .iter()
            .map(|(k, _)| k.as_str().unwrap().to_string())
            .collect();
        variants.sort();
        assert_eq!(variants, ["win-x64-avx2", "win-x64-sse4"]);
        let (raw, sig) = f.manifest(Some(&avx2));
        let first = verify(&raw, &sig, &f.public);
        let without = |m: &Json| {
            let mut m = m.clone();
            m.remove("packages");
            m
        };
        assert_eq!(without(&data), without(&first));
        assert_eq!(rel::checksum_problems(&dist).unwrap(), Vec::<String>::new());
        let notes = read(&dist.join("NOTES.md"));
        assert!(notes.contains(&format!("thoron-{BUILD}-win-x64-sse4-installer.exe")));
        assert!(notes.contains(&format!("thoron-{BUILD}-win-x64-avx2-installer.exe")));
        assert_eq!(notes.matches("## Downloads").count(), 1);
        f.minisign_stand_in(Some(&dist));
        assert_eq!(
            rel::publish_problems(&dist, THORON, GH_REPO, &f.public, &f.minisign_public, now()).unwrap(),
            Vec::<String>::new()
        );
    }

    /// ROADMAP P4.1 with P2.12: each variant has deltas of its own, and their sizes are in its notes. The sizes
    /// of two variants are never the same, so they are no part of what the folders' notes must share: each
    /// folder's are held against its own packages and deltas, and the release's notes say each variant's.
    #[test]
    fn test_folders_made_with_deltas_are_one_release_with_the_update_sizes_of_each() {
        let f = ReleaseFixture::new();
        let old = "158.0.8127.2900";
        let with_delta = |folder: &str, files: &[&str]| {
            [
                f.with_manifest(&[]),
                argv!["--delta-from", older_browser(&f, folder, old, files)],
            ]
            .concat()
        };
        let avx2 = f.dist.clone();
        let (code, out, err) = f.prepare(&with_delta("older-avx2", &["thoron.exe", "{build}/Locales/en-US.pak"]));
        assert_eq!(code, 0, "{out}{err}");
        f.minisign_stand_in(Some(&avx2));
        let sse4 = avx2.with_file_name("dist-sse4");
        f.record(vec![("variant", str_value("win-x64-sse4"))]);
        let (code, out, err) = f.prepare_with(
            &with_delta("older-sse4", &["{build}/Locales/en-US.pak"]),
            Prep {
                dist: Some(sse4.clone()),
                variant: Some("win-x64-sse4".into()),
                ..Prep::default()
            },
            |_| {},
        );
        assert_eq!(code, 0, "{out}{err}");
        f.minisign_stand_in(Some(&sse4));
        // each folder's notes end with the sizes of its own delta, and the two are not the same
        let sizes = |folder: &Path| {
            let notes = read(&folder.join("NOTES.md"));
            let at = notes.find("\n## Update sizes\n").expect("the update sizes");
            notes[at..].to_string()
        };
        assert!(
            sizes(&avx2).contains("(2 files the same, 0 patched, 1 whole)"),
            "{}",
            sizes(&avx2)
        );
        assert!(
            sizes(&sse4).contains("(1 files the same, 0 patched, 2 whole)"),
            "{}",
            sizes(&sse4)
        );
        let (code, out, err, dist) = combine(&f, &[&sse4, &avx2]);
        assert_eq!(code, 0, "{out}{err}");
        // the release's notes: what the folders share, then each variant's sizes under its name
        let notes = read(&dist.join("NOTES.md"));
        assert_eq!(notes.matches("## Update sizes").count(), 1, "{notes}");
        let lines = |folder: &Path| sizes(folder).replace("\n## Update sizes\n\n", "");
        assert!(
            notes.ends_with(&format!(
                "\n## Update sizes\n\nwin-x64-avx2:\n\n{}\nwin-x64-sse4:\n\n{}",
                lines(&avx2),
                lines(&sse4)
            )),
            "{notes}"
        );
        // each variant's delta is a file of the release and a package of its manifest
        let (raw, sig) = f.manifest(Some(&dist));
        let data = verify(&raw, &sig, &f.public);
        let sums = read(&dist.join("SHA256SUMS"));
        for variant in ["win-x64-avx2", "win-x64-sse4"] {
            let name = rel::delta_name(old, BUILD, variant);
            let digest = sha(&fs::read(dist.join(&name)).unwrap());
            assert!(sums.contains(&format!("{digest}  {name}\n")), "{name} in {sums}");
            let delta = data
                .get("packages")
                .and_then(|p| p.get(variant))
                .and_then(|p| p.get("portable"))
                .and_then(|p| p.get("deltas"))
                .and_then(|d| d.get(old))
                .unwrap_or_else(|| panic!("the delta of {variant}"));
            assert_eq!(delta.get("sha256").and_then(Json::as_str), Some(digest.as_str()));
        }
        f.minisign_stand_in(Some(&dist));
        assert_eq!(
            rel::publish_problems(&dist, THORON, GH_REPO, &f.public, &f.minisign_public, now()).unwrap(),
            Vec::<String>::new()
        );
        // a folder whose notes give other sizes than its files do is refused: the section is held to the files
        let honest = read(&sse4.join("NOTES.md"));
        fs::write(
            sse4.join("NOTES.md"),
            honest.replace(
                "(1 files the same, 0 patched, 2 whole)",
                "(3 files the same, 0 patched, 0 whole)",
            ),
        )
        .unwrap();
        fs::remove_dir_all(&dist).unwrap();
        let (code, _, err, dist) = combine(&f, &[&avx2, &sse4]);
        assert_eq!(code, 1, "{err}");
        assert!(
            err.contains("dist-sse4: the update sizes in its notes are not those of its packages and deltas"),
            "{err}"
        );
        assert!(!dist.exists());
        // and so is one with more text in that section: it is not what its files give. One with other notes
        // before the section has other notes than the folder beside it
        let (sizes, notes) = (
            "dist-sse4: the update sizes in its notes are not those of its packages and deltas",
            "the notes differ beyond their lists of files",
        );
        for (changed, says, not) in [
            (format!("{honest}- Something else.\n"), sizes, notes),
            (
                honest.replace("## Update sizes", "One more line.\n\n## Update sizes"),
                notes,
                sizes,
            ),
        ] {
            assert_ne!(changed, honest);
            fs::write(sse4.join("NOTES.md"), changed).unwrap();
            let (code, _, err, dist) = combine(&f, &[&avx2, &sse4]);
            assert_eq!(code, 1, "{err}");
            assert!(err.contains(says) && !err.contains(not), "{says} in {err}");
            assert!(!dist.exists());
        }
    }

    /// The section is cut out wherever the notes hold it, with the empty line before its head, up to the next
    /// section. Only a head that starts a line is one.
    #[test]
    fn test_the_update_sizes_are_cut_out_of_the_notes_wherever_they_are() {
        let sizes = "## Update sizes\n\n- From 1 to 2: 3 bytes\n\n### A part of it\n\n- more\n";
        let after = "## Downloads\n\n- a file\n";
        let before = "# Thoron\n\nWhat changed.\n";
        for (place, notes, rest, section) in [
            (
                "first",
                format!("{sizes}\n{after}"),
                after.to_string(),
                format!("{sizes}\n"),
            ),
            (
                "in the middle",
                format!("{before}\n{sizes}\n{after}"),
                format!("{before}{after}"),
                format!("\n{sizes}\n"),
            ),
            (
                "last",
                format!("{before}\n{sizes}"),
                before.to_string(),
                format!("\n{sizes}"),
            ),
            (
                "absent",
                format!("{before}\n{after}"),
                format!("{before}\n{after}"),
                String::new(),
            ),
            (
                "inside a line",
                format!("{before}\nSee ## Update sizes\nbelow.\n\n{after}"),
                format!("{before}\nSee ## Update sizes\nbelow.\n\n{after}"),
                String::new(),
            ),
            (
                "inside a line, and then as a section",
                format!("See ## Update sizes\n\n{sizes}"),
                "See ## Update sizes\n".to_string(),
                format!("\n{sizes}"),
            ),
        ] {
            assert_eq!(rel::split_update_sizes(&notes), (rest, section), "{place}");
        }
    }

    #[test]
    fn test_what_is_refused() {
        let f = ReleaseFixture::new();
        let (avx2, sse4) = two(&f);
        let (code, _, err, _) = combine(&f, &[&avx2]);
        assert_eq!(code, 1);
        assert!(err.contains("two release folders or more"), "{err}");
        let (_, _, err, _) = combine(&f, &[&avx2, &avx2]);
        assert!(err.contains("same variant"), "{err}");
        fs::write(sse4.join("NOTES.md"), "other notes").unwrap();
        let (_, _, err, dist) = combine(&f, &[&avx2, &sse4]);
        assert!(err.contains("the notes differ"), "{err}");
        assert!(!dist.exists());
        let installer = rel::glob(&sse4, "*-installer.exe").remove(0);
        let mut data = fs::read(&installer).unwrap();
        data.push(b'x');
        fs::write(&installer, data).unwrap();
        let (code, _, err, _) = combine(&f, &[&avx2, &sse4]);
        assert!(err.contains("does not have the SHA-256 that SHA256SUMS lists"), "{err}");
        assert_eq!(code, 1);
    }

    #[test]
    fn test_a_key_inside_a_source_folder_is_refused_unread() {
        let f = ReleaseFixture::new();
        let (avx2, sse4) = two(&f);
        let key = avx2.join("manifest.key");
        fs::write(&key, "never read").unwrap();
        let args = argv![
            "combine",
            "--from",
            avx2,
            "--from",
            sse4,
            "--dist",
            f.dist.with_file_name("dist-all"),
            "--repo",
            f.repo,
            "--manifest-key",
            key,
            "--manifest-public-key",
            b64(&f.public),
        ];
        let (code, _, err) = f.main(&args, now(), |_| {});
        assert_eq!(code, 2);
        assert!(err.contains("the key file is inside"), "{err}");
    }

    /// A part's SHA256SUMS with one more line, signed again so that only the gate under test refuses it.
    fn resign(f: &ReleaseFixture, folder: &Path) {
        let names: Vec<String> = names(folder)
            .into_iter()
            .filter(|n| !rel::UNLISTED.contains(&n.as_str()))
            .collect();
        let sums: String = names
            .iter()
            .map(|n| format!("{}  {n}\n", sha(&fs::read(folder.join(n)).unwrap())))
            .collect();
        fs::write(folder.join("SHA256SUMS"), sums).unwrap();
        f.minisign_stand_in(Some(folder));
    }

    fn combine_with(f: &ReleaseFixture, sources: &[&Path], more: &[String], clock: i64) -> (i32, String, String) {
        let mut args = argv!["combine"];
        for source in sources {
            args.extend(argv!["--from", source]);
        }
        args.extend(argv![
            "--dist",
            f.dist.with_file_name("dist-all"),
            "--manifest-key",
            f.keys.join("manifest.key"),
            "--manifest-public-key",
            b64(&f.public),
        ]);
        args.extend(more.iter().cloned());
        f.main(&args, clock, |_| {})
    }

    #[test]
    fn test_one_release_signed_with_the_published_minisign_key() {
        let f = ReleaseFixture::new();
        let (avx2, sse4) = two(&f);
        let key = f.root().join("minisign.key");
        fs::write(&key, &f.minisign_secret).unwrap();
        let (code, out, err) = combine_with(
            &f,
            &[&avx2, &sse4],
            &argv!["--repo", f.repo, "--minisign-key", key],
            now(),
        );
        assert_eq!(code, 0, "{out}{err}");
        let dist = f.dist.with_file_name("dist-all");
        assert!(rel::minisig_holds(&dist, &f.minisign_public).unwrap());
        let calls = RefCell::new(Vec::new());
        let (code, out, err) = f.publish_with(Some(&dist), THORON, None, now(), &calls);
        assert_eq!(code, 0, "{out}{err}");
    }

    /// Copies are offered what the signed manifest names, and the gates of publish read the folder's build
    /// records. A combined folder with the manifest of one of its parts holds a build its copies would not be
    /// offered: every file the manifest names is there and its signature holds, so nothing else refuses it. The
    /// other way round, a manifest that names a variant the folder holds no build record of is refused too.
    #[test]
    fn test_a_folder_whose_manifest_names_other_variants_than_its_builds_is_not_published() {
        let f = ReleaseFixture::new();
        let (avx2, sse4) = two(&f);
        let key = f.root().join("minisign.key");
        fs::write(&key, &f.minisign_secret).unwrap();
        let (code, out, err) = combine_with(
            &f,
            &[&avx2, &sse4],
            &argv!["--repo", f.repo, "--minisign-key", key],
            now(),
        );
        assert_eq!(code, 0, "{out}{err}");
        let dist = f.dist.with_file_name("dist-all");
        let publish = |folder: &Path| {
            let calls = RefCell::new(Vec::new());
            let (code, out, err) = f.publish_with(Some(folder), THORON, None, now(), &calls);
            let asked = calls.borrow().len();
            (code, out, err, asked)
        };
        // the manifest of both variants, in the folder of one
        let both = [mf::MANIFEST_NAME, mf::SIGNATURE_NAME].map(|name| fs::read(dist.join(name)).unwrap());
        // the manifest of one part, in the folder of both
        for name in [mf::MANIFEST_NAME, mf::SIGNATURE_NAME] {
            fs::copy(avx2.join(name), dist.join(name)).unwrap();
        }
        let (code, out, err, asked) = publish(&dist);
        assert_eq!((code, asked), (1, 0), "{out}{err}");
        let problems: Vec<&str> = err.lines().filter(|line| line.starts_with("release: ")).collect();
        assert_eq!(
            problems,
            [
                "release: update manifest: update.json names no package of win-x64-sse4, which the folder holds a \
              build of: copies of win-x64-sse4 would be offered nothing by this release. A release folder keeps the \
              manifest that prepare or combine wrote for it"
            ],
            "{err}"
        );
        for (name, bytes) in [mf::MANIFEST_NAME, mf::SIGNATURE_NAME].iter().zip(&both) {
            fs::write(avx2.join(name), bytes).unwrap();
        }
        let (code, out, err, asked) = publish(&avx2);
        assert_eq!((code, asked), (1, 0), "{out}{err}");
        assert!(
            err.contains(
                "release: update manifest: update.json names packages of win-x64-sse4, and the folder holds no \
                 build record of it"
            ),
            "{err}"
        );
    }

    /// A part that holds the manifest of another part is refused: that manifest verifies too, and combine would
    /// join its packages in for this part, so the release's manifest would leave this part's variant out.
    #[test]
    fn test_a_part_with_the_manifest_of_another_part_is_not_combined() {
        let f = ReleaseFixture::new();
        let (avx2, sse4) = two(&f);
        for name in [mf::MANIFEST_NAME, mf::SIGNATURE_NAME] {
            fs::copy(avx2.join(name), sse4.join(name)).unwrap();
        }
        let (code, out, err) = combine_with(&f, &[&avx2, &sse4], &argv!["--repo", f.repo], now());
        assert_eq!(code, 1, "{out}{err}");
        let problems: Vec<&str> = err.lines().filter(|line| line.starts_with("release: ")).collect();
        assert_eq!(
            problems,
            [
                "release: dist-sse4: its update manifest names win-x64-avx2, and the folder is of win-x64-sse4: it is \
              not the manifest prepare wrote for this folder"
            ],
            "{err}"
        );
        assert!(!f.dist.with_file_name("dist-all").exists());
    }

    /// The manifest offers each variant of the folder its own packages: each kind the folder holds a package of,
    /// at the address of that variant's own file, and no variant the folder holds no build record of. A manifest
    /// changed by hand and signed again passes the signature and has every file it names in the folder.
    #[test]
    fn test_the_manifest_offers_each_variant_of_the_folder_its_own_packages() {
        fn own(variant: &str) -> Vec<(&str, &'static str, String)> {
            rel::package_names(BUILD, variant)
                .into_iter()
                .map(|(kind, name)| (variant, kind, name))
                .collect()
        }
        let (repo, tag) = ("KuchiSofts/thoron", "v0.1.2");
        let (avx2, sse4, linux) = ("win-x64-avx2", "win-x64-sse4", "linux-x64-avx2");
        let dist = Temp::new("manifest-variants");
        for variant in [avx2, sse4, linux] {
            put(&dist.join(&format!("BUILDINFO-{BUILD}-{variant}.json")), b"{}");
            for (_, _, name) in own(variant) {
                put(&dist.join(&name), b"package");
            }
        }
        // a manifest with the packages given: the variant, the kind and the file of each
        let manifest = |entries: &[(&str, &str, String)]| {
            let mut packages: Vec<(&str, Vec<String>)> = Vec::new();
            for (variant, kind, name) in entries {
                let entry = format!(
                    r#""{kind}": {{"full": {{"url": "{}"}}}}"#,
                    rel::download_url(repo, tag, name)
                );
                match packages.iter_mut().find(|(named, _)| named == variant) {
                    Some((_, kinds)) => kinds.push(entry),
                    None => packages.push((variant, vec![entry])),
                }
            }
            let packages: Vec<String> = packages
                .iter()
                .map(|(variant, kinds)| format!(r#""{variant}": {{{}}}"#, kinds.join(", ")))
                .collect();
            pyjson::loads(&format!(r#"{{"packages": {{{}}}}}"#, packages.join(", "))).unwrap()
        };
        let problems = |entries: &[(&str, &str, String)]| {
            rel::manifest_variant_problems(&manifest(entries), dist.path(), repo, tag)
        };
        let all: Vec<(&str, &str, String)> = [avx2, sse4, linux].into_iter().flat_map(own).collect();
        assert_eq!(problems(&all), Vec::<String>::new());
        let name_of = |variant: &str, kind: &str| {
            own(variant)
                .into_iter()
                .find(|(_, k, _)| *k == kind)
                .map(|(_, _, name)| name)
                .unwrap()
        };
        // one kind of one variant is left out, and its package is in the folder
        let no_portable: Vec<(&str, &str, String)> = all
            .iter()
            .filter(|(variant, kind, _)| !(*variant == sse4 && *kind == "portable"))
            .cloned()
            .collect();
        let portable = name_of(sse4, "portable");
        assert_eq!(
            problems(&no_portable),
            [format!(
                "update.json names no portable package of {sse4}, and the folder holds {portable}: those copies \
                 would be offered nothing by this release"
            )]
        );
        // a release made without that kind of package names none
        fs::remove_file(dist.join(&portable)).unwrap();
        assert_eq!(problems(&no_portable), Vec::<String>::new());
        put(&dist.join(&portable), b"package");
        // one kind of one variant is given the package of another variant
        let theirs = name_of(avx2, "installed");
        let crossed: Vec<(&str, &str, String)> = all
            .iter()
            .map(|(variant, kind, name)| {
                let name = if *variant == sse4 && *kind == "installed" {
                    theirs.clone()
                } else {
                    name.clone()
                };
                (*variant, *kind, name)
            })
            .collect();
        assert_eq!(
            problems(&crossed),
            [format!(
                "update.json gives the installed copies of {sse4} {theirs}, and their package is {}",
                name_of(sse4, "installed")
            )]
        );
        // a variant the folder holds no build record of
        fs::remove_file(dist.join(&format!("BUILDINFO-{BUILD}-{linux}.json"))).unwrap();
        assert_eq!(
            problems(&all),
            [format!(
                "update.json names packages of {linux}, and the folder holds no build record of it"
            )]
        );
        // with no build record at all there is nothing to hold the manifest against; other gates refuse that
        let bare = Temp::new("manifest-variants-bare");
        assert_eq!(
            rel::manifest_variant_problems(&manifest(&all), bare.path(), repo, tag),
            Vec::<String>::new()
        );
    }

    #[test]
    fn test_a_repository_without_the_published_key_is_refused_before_anything_is_written() {
        let f = ReleaseFixture::new();
        let (avx2, sse4) = two(&f);
        let elsewhere = f.root().join("elsewhere");
        fs::create_dir_all(&elsewhere).unwrap();
        let (code, out, err) = combine_with(&f, &[&avx2, &sse4], &argv!["--repo", elsewhere], now());
        assert_eq!(code, 2, "{out}{err}");
        assert!(
            err.contains("--repo ") && err.contains("docs/release/keys/minisign.pub cannot be read"),
            "{err}"
        );
        assert!(!f.dist.with_file_name("dist-all").exists());
        put(
            &elsewhere.join(rel::MINISIGN_PUBLIC),
            b"untrusted comment: x\nnot a key\n",
        );
        let (code, _, err) = combine_with(&f, &[&avx2, &sse4], &argv!["--repo", elsewhere], now());
        assert_eq!(code, 2);
        assert!(err.contains("minisign.pub is not a minisign public key"), "{err}");
        assert!(!f.dist.with_file_name("dist-all").exists());
    }

    #[test]
    fn test_a_part_whose_signature_does_not_hold_is_refused() {
        // stricter than the Python release script on purpose: a file and its line in SHA256SUMS swapped after prepare
        let f = ReleaseFixture::new();
        let (avx2, sse4) = two(&f);
        let licences = sse4.join(format!("thoron-{BUILD}-licenses.zip"));
        let sums = read(&sse4.join("SHA256SUMS"));
        fs::write(&licences, b"swapped").unwrap();
        fs::write(
            sse4.join("SHA256SUMS"),
            sums.replace(
                &sha(&fs::read(avx2.join(rel::name_of(&licences))).unwrap()),
                &sha(b"swapped"),
            ),
        )
        .unwrap();
        let (code, _, err) = combine_with(&f, &[&avx2, &sse4], &argv!["--repo", f.repo], now());
        assert_eq!(code, 1);
        assert!(
            err.contains("dist-sse4: SHA256SUMS.minisig does not hold with docs/release/keys/minisign.pub"),
            "{err}"
        );
        fs::remove_file(sse4.join("SHA256SUMS.minisig")).unwrap();
        let (_, _, err) = combine_with(&f, &[&avx2, &sse4], &argv!["--repo", f.repo], now());
        assert!(err.contains("dist-sse4: no SHA256SUMS.minisig"), "{err}");
    }

    #[test]
    fn test_parts_of_different_builds_commits_keys_or_files_are_refused() {
        let f = ReleaseFixture::new();
        let (avx2, sse4) = two(&f);
        let repo = argv!["--repo", f.repo];
        let refused = |says: &str| {
            let (code, out, err) = combine_with(&f, &[&avx2, &sse4], &repo, now());
            assert_eq!(code, 1, "{out}{err}");
            assert!(err.contains(says), "{says} in {err}");
            assert!(out.contains("nothing was combined"), "{out}");
            assert!(!f.dist.with_file_name("dist-all").exists());
        };
        // a folder that is no release folder of one variant, and one that is not there
        let (_, _, err) = combine_with(&f, &[&avx2, &f.repo], &repo, now());
        assert!(err.contains("repo: not a release folder of one variant"), "{err}");
        let (_, _, err) = combine_with(&f, &[&avx2, &f.root().join("nothere")], &repo, now());
        assert!(err.contains("nothere: not a folder"), "{err}");
        // a part whose manifest another key signed
        let (other_private, other_public) = keygen();
        let (raw, good) = f.manifest(Some(&sse4));
        let forged = mf::sign(&raw, &other_private, &other_public, &hosts(), now()).unwrap();
        fs::write(sse4.join("update.json.sig"), &forged).unwrap();
        refused("dist-sse4: its update manifest does not verify with the public key (SignatureError)");
        fs::write(sse4.join("update.json.sig"), &good).unwrap();
        // another build: its record names another version
        let record = sse4.join(format!("BUILDINFO-{BUILD}-win-x64-sse4.json"));
        let renamed = sse4.join("BUILDINFO-158.0.8127.3001-win-x64-sse4.json");
        fs::rename(&record, &renamed).unwrap();
        resign(&f, &sse4);
        refused(&format!(
            "the folders are of different builds: {BUILD}, 158.0.8127.3001"
        ));
        fs::rename(&renamed, &record).unwrap();
        // another commit
        let text = read(&record);
        fs::write(&record, text.replace(COMMIT, &"1".repeat(40))).unwrap();
        resign(&f, &sse4);
        refused("the folders were built from different commits");
        fs::write(&record, &text).unwrap();
        // a file both hold that is not the same
        let licences = format!("thoron-{BUILD}-licenses.zip");
        let bundle = fs::read(sse4.join(&licences)).unwrap();
        fs::write(sse4.join(&licences), b"other").unwrap();
        resign(&f, &sse4);
        refused(&format!("{licences} differs between dist and dist-sse4"));
        fs::write(sse4.join(&licences), &bundle).unwrap();
        resign(&f, &sse4);
        // a part without notes, a manifest that is stale
        fs::remove_file(sse4.join("NOTES.md")).unwrap();
        refused("dist-sse4: no NOTES.md");
        fs::copy(avx2.join("NOTES.md"), sse4.join("NOTES.md")).unwrap();
        let (code, _, err) = combine_with(&f, &[&avx2, &sse4], &repo, now() + 40 * DAY);
        assert_eq!(code, 1);
        assert!(err.contains("release: update manifest: "), "{err}");
        // a target folder that is not empty
        let dist = f.dist.with_file_name("dist-all");
        put(&dist.join("x"), b"x");
        let (code, _, err) = combine_with(&f, &[&avx2, &sse4], &repo, now());
        assert_eq!(code, 2);
        assert!(
            err.contains("is not empty; a release folder is never overwritten"),
            "{err}"
        );
    }

    #[test]
    fn test_parts_prepared_at_different_times_combine_with_the_newest_signing_time() {
        let f = ReleaseFixture::new();
        let (avx2, _) = two(&f);
        let later = f.dist.with_file_name("dist-later");
        f.record(vec![("variant", str_value("win-x64-sse4"))]);
        let (code, out, err) = f.prepare_with(
            &f.with_manifest(&[]),
            Prep {
                dist: Some(later.clone()),
                variant: Some("win-x64-sse4".into()),
                clock: Some(now() + 120),
                ..Prep::default()
            },
            |_| {},
        );
        assert_eq!(code, 0, "{out}{err}");
        f.minisign_stand_in(Some(&later));
        let field = |folder: &Path, name: &str| {
            let (raw, sig) = f.manifest(Some(folder));
            verify(&raw, &sig, &f.public).get(name).unwrap().clone()
        };
        assert_ne!(field(&avx2, "published"), field(&later, "published"));
        let (code, out, err, dist) = combine(&f, &[&later, &avx2]);
        assert_eq!(code, 0, "{out}{err}");
        for name in ["published", "expires", "serial"] {
            assert_eq!(field(&dist, name), field(&later, name), "{name}");
        }
    }

    #[test]
    fn test_parts_whose_manifests_differ_beyond_their_packages_are_refused() {
        let f = ReleaseFixture::new();
        let (avx2, _) = two(&f);
        let critical = f.dist.with_file_name("dist-critical");
        let mut args = f.with_manifest(&[]);
        args.push("--critical".into());
        f.record(vec![("variant", str_value("win-x64-sse4"))]);
        let (code, out, err) = f.prepare_with(
            &args,
            Prep {
                dist: Some(critical.clone()),
                variant: Some("win-x64-sse4".into()),
                ..Prep::default()
            },
            |_| {},
        );
        assert_eq!(code, 0, "{out}{err}");
        f.minisign_stand_in(Some(&critical));
        let (code, _, err) = combine_with(&f, &[&avx2, &critical], &argv!["--repo", f.repo], now());
        assert_eq!(code, 1);
        assert!(
            err.contains("the update manifests differ beyond their packages"),
            "{err}"
        );
    }
}

/// P5.23: with its key, prepare also signs the build's scriptlets and stand-ins of Thoron adblock.
mod adblock_bundle_tests {
    use super::*;

    #[test]
    fn test_prepare_signs_the_resources_of_the_build() {
        let f = ReleaseFixture::new();
        let (code, out, err) = f.prepare(&f.with_adblock(SERIAL));
        assert_eq!(code, 0, "{out}{err}");
        assert!(out.contains(
            "thoron_adblock_resources.signed is signed (serial 2026120100); it is no part of the draft: the owner \
             uploads it to the release tagged adblock-resources"
        ));
        let bundle = fs::read(f.dist.join("thoron_adblock_resources.signed")).unwrap();
        let text = String::from_utf8(bundle.clone()).unwrap();
        assert_eq!(
            thoron_adblock_resources::verify(&text, &f.adblock_public).as_deref(),
            Some(SERIAL)
        );
        assert!(text.ends_with(&format!("\n\n{}", resources())));
        assert!(!bundle.contains(&b'\r')); // byte for byte, on every system
        assert_eq!(
            text,
            thoron_adblock_resources::sign(&resources(), SERIAL, &f.adblock_private).unwrap()
        );
        assert_eq!(
            thoron_adblock_resources::verify(&text.replace("noop.js", "nooq.js"), &f.adblock_public),
            None
        );
        // the manifest's key is another one
        assert_eq!(thoron_adblock_resources::verify(&text, &f.public), None);
        assert_eq!(*f.key_reads.borrow(), [f.keys.join("adblock.key")]);
        assert!(!read(&f.dist.join("SHA256SUMS")).contains("thoron_adblock_resources"));
    }

    #[test]
    fn test_without_its_key_the_step_is_left_out() {
        let f = ReleaseFixture::new();
        let (code, out, _) = f.prepare(&f.with_manifest(&[]));
        assert_eq!(code, 0);
        assert!(!names(&f.dist).contains(&"thoron_adblock_resources.signed".to_string()));
        assert!(!out.contains("adblock"), "{out}");
    }

    #[test]
    fn test_other_resources_can_be_named() {
        let f = ReleaseFixture::new();
        let other = format!("[{}, {}]", resource(), resource());
        let path = f.root().join("resources.json");
        fs::write(&path, &other).unwrap();
        let mut args = f.with_adblock("2026120101");
        args.extend(argv!["--adblock-resources", path]);
        assert_eq!(f.prepare(&args).0, 0);
        let bundle = read(&f.dist.join("thoron_adblock_resources.signed"));
        assert_eq!(
            thoron_adblock_resources::verify(&bundle, &f.adblock_public).as_deref(),
            Some("2026120101")
        );
        assert!(bundle.ends_with(&format!("\n\n{other}")));
    }

    #[test]
    fn test_what_cannot_be_signed_stops_prepare_before_anything_is_packaged() {
        let f = ReleaseFixture::new();
        let resources_file = f.out.join(rel::ADBLOCK_RESOURCES);
        let other_half = argv![
            "--adblock-key",
            f.keys.join("adblock.key"),
            "--adblock-public-key",
            b64(&keygen().1),
            "--adblock-serial",
            SERIAL,
        ];
        for (name, args, content, says) in [
            (
                "a serial of eight digits",
                f.with_adblock("20261201"),
                resources(),
                "the serial is ten digits",
            ),
            (
                "another key's public half",
                other_half,
                resources(),
                "--adblock-key does not belong to the public key",
            ),
            (
                "resources that are no list",
                f.with_adblock(SERIAL),
                "{}".to_string(),
                "not a list of resources",
            ),
            (
                "resources that are no JSON",
                f.with_adblock(SERIAL),
                "noop.js".to_string(),
                "Thoron adblock's resources: ",
            ),
        ] {
            fs::write(&resources_file, content).unwrap();
            let (code, _, err) = f.prepare(&args);
            assert_eq!(code, 2, "{name}");
            assert!(err.contains(says), "{name}: {err}");
            f.assert_nothing_packaged(None);
        }
        fs::remove_file(&resources_file).unwrap();
        let (code, _, err) = f.prepare(&f.with_adblock(SERIAL));
        assert_eq!(code, 2);
        assert!(err.contains("thoron_adblock_resources.json"), "{err}");
        f.assert_nothing_packaged(None);
    }

    #[test]
    fn test_a_signed_copy_that_does_not_verify_is_not_handed_out() {
        let f = ReleaseFixture::new();
        let hooks = Hooks {
            verify_adblock: Box::new(|_: &str, _: &[u8]| -> Option<String> { None }),
            ..Hooks::default()
        };
        assert_raises_regex(
            rel::sign_adblock_bundle(&resources(), SERIAL, &f.adblock_private, &f.adblock_public, &hooks),
            "do not verify",
        );
    }

    #[test]
    fn test_the_bundle_is_prepared_with_the_release_and_left_out_of_the_draft() {
        let f = ReleaseFixture::new();
        let mut args = f.with_manifest(&[]);
        args.extend(f.with_adblock(SERIAL));
        let (code, out, err) = f.prepare(&args);
        assert_eq!(code, 0, "{out}{err}");
        f.minisign_stand_in(None);
        assert!(names(&f.dist).contains(&"thoron_adblock_resources.signed".to_string()));
        let calls = RefCell::new(Vec::new());
        let (code, out, err) = f.publish(&calls);
        assert_eq!(code, 0, "{out}{err}");
        assert!(out.contains(
            "thoron_adblock_resources.signed is not in the draft; the owner uploads it to the release tagged \
             adblock-resources"
        ));
        let calls = calls.into_inner();
        assert!(!calls[0].iter().any(|a| a.contains("thoron_adblock_resources")));
        assert!(calls[0].contains(&rel::shown(&f.dist.join("update.json.sig"))));
    }
}
