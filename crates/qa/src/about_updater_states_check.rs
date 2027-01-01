// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The fixtures of `thoron-qa-mail about-updater-states-check` (every state of the About page's update line, ROADMAP
//! P3.9) that other checks use: the test key and where the updater looks, the lines the About page shows while it
//! updates, versions counted up, a package's entry in a manifest, a manifest signed (`signed`, with
//! thoron-update-manifest) and a certificate for github.com made for the run (`certificate`, with thoron-common's
//! TLS). The check itself is in thoron-qa-mail.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use regex::Regex;
use thoron_common::pyjson::{json, Value};
use thoron_common::sha256;
use thoron_common::tls::{self, Certificate, Name};
use thoron_update_manifest as mf;

use crate::error::{Error, Result};
use crate::py;
use crate::sandbox_install_check::version;

/// The private half of the update test key (32 bytes), published in the repository: only a test build trusts it.
pub fn test_key() -> [u8; 32] {
    sha256::digest(b"thoron-update test vectors: a key for tests only, never a release key")
}

/// Where the updater looks: github.com/<GH_REPO>/releases.
pub const GH_REPO: &str = "KuchiSofts/thoron";

/// The variant of the test build.
pub const VARIANT: &str = "win-x64-avx2";

/// The Thoron version the manifests name.
pub const THORON_VERSION: &str = "0.1.1";

/// `CHECKING`: the update line while the updater looks ("checking", any case).
pub fn checking() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    // Python's re.I also takes the two Turkish i's for "i"
    RE.get_or_init(|| Regex::new("(?i)check[i\u{130}\u{131}]ng").expect("a valid pattern"))
}

/// `UPDATING`: the update line while the package comes, with its percentage.
pub fn updating() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    // Python's \s also takes the separators \x1c to \x1f
    RE.get_or_init(|| Regex::new(r"(\d{1,3})[\s\x1c-\x1f]*%").expect("a valid pattern"))
}

/// `RELAUNCH`: the update line once the update waits for a relaunch.
pub fn relaunch() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new("(?i)relaunch").expect("a valid pattern"))
}

/// The take-up record (ROADMAP P3.29) in a copy's update folder, which every browser of the copy and its daily
/// task share: from Thoron 0.1.11 a copy that installs by itself waits its share (0 to 1) of up to 48 hours.
pub const TAKE_UP_FILE: &str = "take-up";

/// The words of the About page for a release the copy installs by itself once its turn comes (P3.29).
pub const TAKE_UP: &str = "it installs by itself within 48 hours";

/// A take-up record that holds only the copy's share, written before the copy looks: it names no release yet,
/// so the first release seen keeps the share. 0 installs at once, 1 waits the whole limit. A build without the
/// take-up ignores it.
pub fn take_up_record(share: f64) -> String {
    format!("share {share}\n")
}

/// [`take_up_record`] written as the record of `update_folder` (made when missing).
pub fn seed_take_up_share(update_folder: &Path, share: f64) -> Result<()> {
    std::fs::create_dir_all(update_folder)?;
    std::fs::write(update_folder.join(TAKE_UP_FILE), take_up_record(share))?;
    Ok(())
}

/// Whether an About page line says the copy waits its turn in the staged take-up.
pub fn waits_its_turn(line: &str) -> bool {
    // a share of its own leaves any number of hours, or "an hour"; TAKE_UP is the longest wait
    line.to_lowercase().contains("it installs by itself within ")
}

/// Whether an About page line asks for a relaunch (`"relaunch" in text.lower()`).
pub fn asks_relaunch(line: &str) -> bool {
    line.to_lowercase().contains("relaunch")
}

/// Whether an About page line says Thoron is up to date. "Nearly up to date! Relaunch Thoron to finish updating."
/// does not: a release is installed there and not run yet.
pub fn up_to_date(line: &str) -> bool {
    line.to_lowercase().contains("is up to date")
}

/// The build of the last release (0.1.11) whose browser downloads a release again that another browser of the copy
/// has put in place already (ROADMAP P3.42).
const LAST_THAT_DOWNLOADS_AGAIN: &str = "160.0.8195.4500";

/// What a run from `older` says when [`downloads_problem`] does not count its downloads; None when it does.
pub fn downloads_note(older: &str) -> Option<String> {
    (version(older) <= version(LAST_THAT_DOWNLOADS_AGAIN)).then(|| {
        format!(
            "the downloads were not counted: {older} may download a release again that another browser of the copy \
             has put in place (ROADMAP P3.42)"
        )
    })
}

/// What is wrong with the downloads in `log` (update.log) of a copy that two browsers of `older` updated at once:
/// a browser newer than [`LAST_THAT_DOWNLOADS_AGAIN`] leaves one `download_done`, however many looked.
pub fn downloads_problem(log: &str, older: &str) -> Option<String> {
    if downloads_note(older).is_some() {
        return None;
    }
    let done = log
        .lines()
        .filter(|l| l.split_whitespace().nth(1) == Some("download_done"))
        .count();
    (done != 1).then(|| format!("two at once: update.log has {done} downloads (download_done), not one"))
}

/// The About page's elements, in its shadow roots too, as `all` (the start of a script of the page).
pub const FIND_ALL: &str = "const all = []; const walk = (root) => { for (const el of root.querySelectorAll('*')) \
                            { all.push(el); if (el.shadowRoot) walk(el.shadowRoot); } }; walk(document);";

/// The About page's Check again button pressed as a person presses it (the person asking: no wait for the
/// take-up): "pressed", or "hidden" when it is not shown.
pub fn js_press_check_again() -> String {
    format!(
        "(() => {{ {FIND_ALL} const b = all.find(el => el.id === 'checkAgain'); \
         if (!b || b.hidden || b.getBoundingClientRect().width === 0) return 'hidden'; \
         b.click(); return 'pressed'; }})()"
    )
}

/// The About page's Relaunch button pressed as a person presses it: "pressed", or "hidden" when it is not shown.
pub fn js_press_relaunch() -> String {
    format!(
        "(() => {{ {FIND_ALL} const b = all.find(el => el.id === 'relaunch'); \
         if (!b || b.hidden || b.getBoundingClientRect().width === 0) return 'hidden'; \
         b.click(); return 'pressed'; }})()"
    )
}

// --- the update modes and the lines of the About page (ROADMAP P3.26, P3.29, P3.32, P3.33) --------------------------

/// The About page's update mode switch set to `mode` as a person does (its change event): "set", or "no switch".
pub fn js_set_mode(mode: &str) -> String {
    format!(
        "(() => {{ {FIND_ALL} const s = all.find(el => el.id === 'thoronUpdateModeSelect'); \
         if (!s) return 'no switch'; s.value = {mode:?}; \
         s.dispatchEvent(new Event('change', {{bubbles: true}})); return 'set'; }})()"
    )
}

/// The switch's value, or "" when the page has none.
pub fn js_switch() -> String {
    format!(
        "(() => {{ {FIND_ALL} const s = all.find(el => el.id === 'thoronUpdateModeSelect'); \
         return s ? s.value : ''; }})()"
    )
}

/// The line under the update status (ROADMAP P3.32): its text when it is shown, else "".
pub fn js_note() -> String {
    format!(
        "(() => {{ {FIND_ALL} const n = all.find(el => el.id === 'thoronUpdateNote'); \
         return n && !n.hidden ? n.textContent.trim() : ''; }})()"
    )
}

/// The words each mode's line says.
pub const TELL_ONLY: &str = "updates are set to tell you only, so it isn't installed";
pub const OFF_NOT_LOOKED: &str = "updates are off, so thoron didn't look";
pub const OFF_TOLD: &str = "updates are off, so it isn't installed";
pub const CRITICAL: &str = "important security update. thoron 0.1.2";
/// The words of a look on a metered connection, which does not download (P3.33, P4.3).
pub const METERED: &str = "it downloads once this computer is on a network that isn't metered";
/// The words of a look of a copy installed for every user, which an administrator updates (P3.10, P3.33).
pub const EVERY_USER: &str = "someone with administrator rights installs the update";
/// The app menu's item of a release not installed (P3.33), and of a critical one.
pub const MENU_ITEM: &str = "Thoron 0.1.2 is available";
pub const CRITICAL_MENU_ITEM: &str = "Important security update: Thoron 0.1.2";
/// The app menu button's short label for that release (P3.33).
pub const MENU_LABEL: &str = "Update";

/// Whether the app menu button's name has [`MENU_LABEL`] as a word: "Update", or "Thoron (Update is available)" from
/// 0.1.13 on, but not "Updates not verified", the notice of a copy that has not verified its updates (P3.44).
pub fn says_update(name: &str) -> bool {
    name.split(|c: char| !c.is_alphanumeric())
        .any(|word| word == MENU_LABEL)
}

/// The app menu's item of a copy that has not verified its update information for 14 days, before its date, and the
/// button's short label for it (P3.44).
pub const OVERDUE_MENU_ITEM: &str = "Updates not verified since ";
pub const OVERDUE_MENU_LABEL: &str = "Updates not verified";
/// How often a check reads the app menu before it says it found none.
pub const MENU_TRIES: u32 = 4;
/// The words of a copy newer than the release on offer, as a copy on a halted release is (P3.29).
pub const HALTED: &str = "this version of thoron is newer than the release thoron offers now";
/// The words of a look whose update address is blocked.
pub const BLOCKED: &str = "couldn't check for updates";
/// The line under the status (P3.32): the date of the last verified look, and the notice once that is overdue.
pub const NOTE_VERIFIED: &str = "update information last verified on ";
pub const NOTE_OVERDUE: &str = "hasn't been able to verify its update information since ";

/// Whether a line says `words` (both read without regard to case).
pub fn says(line: &str, words: &str) -> bool {
    line.to_lowercase().contains(&words.to_lowercase())
}

/// What a read of update.log finds that it must not hold (ROADMAP P3.32): a line that is not a UTC time, a code
/// and `name=value` pairs of codes and numbers, or a path, a name or an address. `copy` is the copy's folder,
/// `user` and `computer` the names of the account and the computer it ran on. What it found is named, never
/// quoted, so the user's or the computer's name is not printed either.
pub fn log_problems_of(log: &str, copy: &str, user: &str, computer: &str) -> Vec<String> {
    let line = Regex::new(r"^[0-9]{8}T[0-9]{6}Z [a-z0-9_]+( [a-z0-9_]+=[a-z0-9_.]+)*$").expect("a valid pattern");
    let mut problems = Vec::new();
    if log.trim().is_empty() {
        problems.push("the log is empty".to_string());
    }
    let bad = log.lines().filter(|l| !line.is_match(l)).count();
    if bad > 0 {
        problems.push(format!("{bad} line(s) of the log are not codes and numbers"));
    }
    let lower = log.to_lowercase();
    let words: [(String, &str); 6] = [
        ("http".into(), "an address"),
        ("github".into(), "an address"),
        ("127.0.0".into(), "an address"),
        ("\\".into(), "a path"),
        ("/".into(), "a path"),
        (copy.to_lowercase(), "the copy's path"),
    ];
    for (word, what) in words {
        if !word.is_empty() && lower.contains(&word) {
            problems.push(format!("the log holds {what}"));
        }
    }
    // A name is looked for as a whole word of the log.
    let tokens: Vec<&str> = lower.split(|c: char| !c.is_ascii_alphanumeric()).collect();
    for (value, what) in [(user, "the user's name"), (computer, "the computer's name")] {
        let value = value.to_lowercase();
        if !value.is_empty() && tokens.contains(&value.as_str()) {
            problems.push(format!("the log holds {what}"));
        }
    }
    problems
}

/// Opens the app menu of one browser process with a click on its button, and reads its items; `None` when this
/// process has no window, or its menu was not read. The button's name goes to `pressed_on` ("Thoron", or the short
/// label of a badge on it), what stopped a read to `notes`.
#[cfg(windows)]
pub fn app_menu(pid32: u32, pressed_on: &mut Vec<String>, notes: &mut Vec<String>) -> Option<Vec<String>> {
    let &window = crate::win::browser_windows(pid32).first()?;
    let button = match crate::win::app_menu_button(pid32) {
        Ok(Some(button)) => button,
        Ok(None) => {
            notes.push(format!("process {pid32}: its window shows no app menu button"));
            return None;
        }
        Err(e) => {
            notes.push(format!("process {pid32}: its buttons were not read ({e})"));
            return None;
        }
    };
    pressed_on.push(button.name.clone());
    // a click on the button's middle, as a person gives it: UI Automation's Invoke opens no menu that can be read
    let (x, y) = ((button.x + button.w / 2) as i32, (button.y + button.h / 2) as i32);
    crate::win::click(window, x, y);
    match crate::win::menu_items(pid32) {
        Ok(menu) if !menu.is_empty() => {
            crate::win::click(window, x, y);
            return Some(menu);
        }
        Ok(_) => notes.push(format!("process {pid32}: a click on {:?} showed no menu", button.name)),
        Err(e) => notes.push(format!("process {pid32}: the menu was not read after a click ({e})")),
    }
    None
}

/// The app menu is read by UI Automation, which only Windows has.
#[cfg(not(windows))]
pub fn app_menu(_pid32: u32, _pressed_on: &mut Vec<String>, _notes: &mut Vec<String>) -> Option<Vec<String>> {
    None
}

/// `bump(version, by)`: the version with its last (fourth) part counted up by `by`.
pub fn bump(version: &str, by: i64) -> Result<String> {
    let parts: Vec<&str> = version.split('.').collect();
    let last = parts
        .get(3)
        .ok_or_else(|| Error::Index("list index out of range".into()))?;
    let n = py::int(last).ok_or_else(|| {
        Error::Value(format!(
            "invalid literal for int() with base 10: {}",
            thoron_common::python::repr(last)
        ))
    })?;
    Ok(format!("{}.{}", parts[..3].join("."), n + by))
}

/// `mf.file_entry(path, url)`: the entry of a package on disk: where it will be downloaded from, its size and its
/// SHA-256.
pub fn file_entry(path: &Path, url: &str) -> Result<Value> {
    let size = std::fs::metadata(path)?.len();
    let digest = sha256::file(path)?;
    Ok(json!({"url": url, "size": size, "sha256": sha256::hex(&digest)}))
}

/// `entry(path, tag)`: the package's entry, downloaded from the release `tag` on github.com.
pub fn entry(path: &Path, tag: &str) -> Result<Value> {
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    file_entry(
        path,
        &format!("https://github.com/{GH_REPO}/releases/download/{tag}/{name}"),
    )
}

/// An error of the manifest library as the checks catch it (its ManifestError and SignatureError are no
/// OSError, RuntimeError or KeyError: nothing a check catches stops them).
pub fn manifest_error(e: mf::Error) -> Error {
    match e {
        mf::Error::Os(text) => Error::Os(text),
        other => Error::Value(other.to_string()),
    }
}

/// `signed(version, packages, min_updater=None, key=TEST_KEY, thoron_version=THORON_VERSION)`: a manifest
/// published a minute ago and its signature with `key`. `min_updater` is the oldest updater that may apply it
/// (the version itself when not given: then an older copy needs its own installer).
pub fn signed(
    version: &str,
    packages: &Value,
    min_updater: Option<&str>,
    key: &[u8; 32],
    thoron_version: &str,
) -> Result<(Vec<u8>, Vec<u8>)> {
    signed_packages(version, packages.clone(), min_updater, key, thoron_version)
}

/// As [`signed`], with the packages already in the manifest library's JSON (as its `file_entry` gives them).
pub fn signed_packages(
    version: &str,
    packages: thoron_common::pyjson::Value,
    min_updater: Option<&str>,
    key: &[u8; 32],
    thoron_version: &str,
) -> Result<(Vec<u8>, Vec<u8>)> {
    signed_release(version, packages, min_updater, key, thoron_version, false)
}

/// As [`signed_packages`], for a release that is `critical` or not (ROADMAP P3.33: a critical release stands out).
pub fn signed_release(
    version: &str,
    packages: thoron_common::pyjson::Value,
    min_updater: Option<&str>,
    key: &[u8; 32],
    thoron_version: &str,
    critical: bool,
) -> Result<(Vec<u8>, Vec<u8>)> {
    let now = py::time().floor() as i64;
    let hosts = mf::Hosts::new(mf::DEFAULT_HOSTS).map_err(manifest_error)?;
    let min_updater = min_updater.filter(|m| !m.is_empty()).unwrap_or(version);
    let new = mf::NewManifest {
        channel: "stable".into(),
        version: version.into(),
        thoron_version: thoron_version.into(),
        critical: critical.into(),
        min_updater_version: min_updater.into(),
        packages,
        published: now - 60,
        valid_days: mf::DEFAULT_VALID_DAYS,
        previous: None,
    };
    let raw = mf::build(&new, &hosts).map_err(manifest_error)?;
    let signature = mf::sign(&raw, key, &mf::public_key_of(key), &hosts, now).map_err(manifest_error)?;
    Ok((raw, signature))
}

/// The two files a check writes of each manifest its key signed: the manifest and its signature.
pub const SIGNED_FILES: [&str; 2] = ["update.json", "update.json.sig"];

/// The manifests a check's key signed for a run and their signatures, removed from the run's folder `run` once the
/// run is over, however it ended: the two files ([`SIGNED_FILES`]) in each of `folders`, which are named from `run`
/// with `/`. With a check's `--manifest-key` the key is the release key, and a copy of the release would take what
/// it signed from the channel's address for as long as the manifest is good, so nothing of it is kept on this PC
/// (THREAT_MODEL U7). Returns a line for each file that is still there. Every file is tried: a manifest whose own
/// file is held is of no use once its signature is gone. A file or a folder that is not there is no problem: the
/// run stopped before it signed.
pub fn forget_signed(run: &Path, folders: &[&str]) -> Vec<String> {
    let mut left = Vec::new();
    for folder in folders {
        for name in SIGNED_FILES {
            match std::fs::remove_file(run.join(folder).join(name)) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => left.push(format!(
                    "{folder}/{name}, which the key signed for this run, could not be removed from the run's folder \
                     ({e}): delete it by hand"
                )),
                _ => {}
            }
        }
    }
    left
}

/// What [`certificate`] made: the key and certificate files, the SPKI hash the browser is told to trust, and the
/// certificate itself (for a TLS server of this process).
pub struct ServerCertificate {
    pub key_file: PathBuf,
    pub cert_file: PathBuf,
    /// base64 of the SHA-256 of the public key (`--ignore-certificate-errors-spki-list`).
    pub spki: String,
    pub certificate: Certificate,
}

/// `certificate(folder)`: a key and a self-signed certificate for github.com, made now (valid from a day ago to
/// two days on), written as `server.key` and `server.crt` in `folder`; and its SPKI hash.
pub fn certificate(folder: &Path) -> Result<ServerCertificate> {
    let now = tls::now();
    let certificate = Certificate::self_signed(
        "github.com",
        &[Name::Dns("github.com".into())],
        now - 86400,
        now + 2 * 86400,
    )?;
    let (key_file, cert_file) = (folder.join("server.key"), folder.join("server.crt"));
    std::fs::write(&key_file, certificate.private_key_pem())?;
    std::fs::write(&cert_file, certificate.pem())?;
    let spki = certificate.spki_pin();
    Ok(ServerCertificate {
        key_file,
        cert_file,
        spki,
        certificate,
    })
}
