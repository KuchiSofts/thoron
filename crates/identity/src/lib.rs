// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! Apply Thoron's identity (Windows and Linux) to a Chromium tree that already has the upstream Thorium overlay
//! and patch series (ROADMAP P2.3).
//!
//! It changes what makes the browser a separate product, so it installs and runs side by side with
//! Thorium and keeps its own profile:
//!   - the product name in the UI strings and their translations (only the name: URLs, paths,
//!     identifiers and lowercase `thorium` stay untouched), and where a person reads it outside the string
//!     files: the installer's dialogs, internal pages, the first start, the address bar (ROADMAP B.3);
//!   - ChromeOS by Chromium's own name in the nine messages about it that a Windows or Linux build packs, and
//!     the browser's name in one Persian translation ([`OS_MESSAGES`], [`PERSIAN_PROMPT`]; ROADMAP B.8);
//!   - `chromium_install_modes.h`: install and profile folder name (`%LOCALAPPDATA%\Thoron`), app GUID,
//!     app ID, ProgIDs, URL scheme, Active Setup GUID, COM class IDs (notifications, elevation,
//!     tracing), the sandbox AppContainer SID prefix, and the list of old IDs the installer cleans up;
//!   - `BRANDING` (name, company, copyright with the original credits kept);
//!   - the icons, from `branding/thoron/`;
//!   - the Windows program file `thoron.exe` (P2.20) and, on Linux, the `thoron` program, the
//!     `thoron-browser` package, desktop file and the profile folder `~/.config/thoron` (P2.4, P2.21).
//!   - the COM interface IDs a system-level install registers (`IElevator2Chromium` and
//!     `ISystemTraceSessionChromium`, ROADMAP P2.19): a placeholder in the IDL and MIDL's `dynamic_guids` in
//!     the `midl()` target put Thoron's own IDs into the build, so the checked-in MIDL output stays as it is.
//!
//! Every edit is anchored: a missing anchor stops the tool before any file is written. Running it again
//! is a no-op.
//!
//! ```text
//! thoron-identity --src <Chromium src> [--dry-run]
//! ```
//!
//! This is the Rust program that replaced the Python tool: the same edits, words, files and exit
//! codes. The messages of the GRD files are still read by the tree's own GRIT (a Python library, which
//! Chromium's build runs on these files anyway), in a Python child process (`py -3 -I` on Windows, or depot_tools'
//! own Python where there is no launcher; `python3 -I` elsewhere); their translation IDs are computed here, with GRIT's own formula, and checked against GRIT's.
//! Without `--repo` the icons come from the repository of the current directory.

mod edits;
mod grit;
mod pytext;
mod tclib;

pub use edits::{
    edit_com_ids, edit_exe_names, edit_linux_names, edit_names, edit_overlay, edit_surface, keys, spec, Pattern, Spec,
    Specs, COM_EDITS, EXE_EDITS, GH, LINUX_EDITS, LINUX_INSTALLER, OVERLAY_EDITS, RELEASE, SURFACE_EDITS,
};
pub use grit::python_command;
pub use pytext::{boundary, decode, is_space, is_word, path_key, py_join, py_path, splitlines, universal_newlines};
pub use tclib::{fingerprint, generate_message_id, md5};

use std::collections::{BTreeSet, HashMap, HashSet};
use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::LazyLock;

use regex::{Captures, Regex};
use thoron_common::json::{dumps, Out};
use thoron_common::paths::resolve;

pub const INSTALL_MODES_PATH: &str = "chrome/install_static/chromium_install_modes.h";
/// Upstream's IDs of the two COM interfaces a system-level install registers (ROADMAP P2.19).
pub const ELEVATOR_OLD: &str = "BB19A0E5-00C6-4966-94B2-5AFEC6FED93A";
pub const TRACING_OLD: &str = "E0B03E2D-7682-4D83-B9FF-4574AF720500";
pub const BRANDING_PATH: &str = "chrome/app/theme/chromium/BRANDING";

/// Generated once for Thoron (2026-11-08) and fixed here so every build is identical.
pub const THORON_IDS: [(&str, &str); 9] = [
    ("app_guid", "{9EAA393A-6525-4F1A-86B5-B14908403A85}"),
    ("active_setup_guid", "{C11EF3BA-7841-46B8-8709-A6A46AD4A917}"),
    ("toast_activator_clsid", "5F7AE246-B5EB-4BE2-8E25-762A896E0A5D"),
    ("elevator_clsid", "262D272B-85DD-42A9-9DB0-479774CF1ADC"),
    // P2.19, 2026-11-17: the interfaces a system-level install registers (Chromium's are
    // {BB19A0E5-00C6-4966-94B2-5AFEC6FED93A} and {E0B03E2D-7682-4D83-B9FF-4574AF720500}).
    ("elevator_iid", "FF416EBA-F45C-49B0-92BF-0B2DAD51A4C5"),
    ("tracing_service_iid", "C9B1E9B2-B984-441A-A3E9-A70D9AAB855C"),
    ("tracing_service_clsid", "AE5771C0-8CDA-4982-BABC-4080F3C0D2E5"),
    ("old_tracing_iid", "054AF894-044A-42BE-BE37-C8414D146382"),
    (
        "sandbox_sid_prefix",
        "S-1-15-2-410603446-659394758-2458910261-1759236400-866594459-1279508806-",
    ),
];

/// One of [`THORON_IDS`] by its name.
pub fn thoron_id(name: &str) -> &'static str {
    THORON_IDS
        .iter()
        .find(|(key, _)| *key == name)
        .map(|(_, value)| *value)
        .unwrap_or_else(|| panic!("no Thoron ID {name}"))
}

pub const BRANDING_VALUES: [(&str, &str); 8] = [
    ("COMPANY_FULLNAME", "KuchiSofts"),
    ("COMPANY_SHORTNAME", "KuchiSofts"),
    ("PRODUCT_FULLNAME", "Thoron"),
    ("PRODUCT_SHORTNAME", "Thoron"),
    ("PRODUCT_INSTALLER_FULLNAME", "Thoron Installer"),
    ("PRODUCT_INSTALLER_SHORTNAME", "Thoron Installer"),
    (
        "COPYRIGHT",
        "Copyright @LASTCHANGE_YEAR@ The Chromium Authors, Alex313031 and KuchiSofts.",
    ),
    ("MAC_BUNDLE_ID", "org.kuchisofts.Thoron"),
];

/// A file icon of `branding/thoron/file-icons/` (ROADMAP B.5).
fn file_icon(name: &str) -> String {
    format!("branding/thoron/file-icons/{name}.ico")
}

/// (the icon in this repository, the file of the tree it makes): the file icons of the types Chromium shows with
/// its HTML icon, which ks-file-type-icons.patch gives icons of their own. The folder must be there; the file is
/// made when it is not.
pub static NEW_ICON_MAP: LazyLock<Vec<(String, String)>> = LazyLock::new(|| {
    ["shtml", "xhtml", "mhtml", "svg", "webp"]
        .iter()
        .map(|t| (file_icon(t), format!("chrome/app/theme/chromium/win/chromium_{t}.ico")))
        .collect()
});

/// (the icon in this repository, the file of the tree it replaces)
pub static ICON_MAP: LazyLock<Vec<(String, String)>> = LazyLock::new(|| {
    const THEME: &str = "chrome/app/theme";
    let png = |size: u32| format!("branding/thoron/png/thoron_{size}.png");
    let ico = "branding/thoron/thoron.ico".to_string();
    let svg = "branding/thoron/thoron-logo.svg".to_string();
    let mut map = vec![
        (ico.clone(), format!("{THEME}/chromium/win/chromium.ico")),
        // the icons of the files Thoron opens (B.5): HTML and PDF where Chromium has them
        (file_icon("html"), format!("{THEME}/chromium/win/chromium_doc.ico")),
        (file_icon("pdf"), format!("{THEME}/chromium/win/chromium_pdf.ico")),
        (png(150), format!("{THEME}/chromium/win/tiles/Logo.png")),
        (png(70), format!("{THEME}/chromium/win/tiles/SmallLogo.png")),
        (svg.clone(), format!("{THEME}/chromium/product_logo.svg")),
        (svg, format!("{THEME}/chromium/product_logo_animation.svg")),
    ];
    for s in [16, 24, 48, 64, 128, 256] {
        map.push((png(s), format!("{THEME}/chromium/product_logo_{s}.png")));
    }
    for s in [24, 48, 64, 128, 256] {
        map.push((png(s), format!("{THEME}/chromium/linux/product_logo_{s}.png")));
    }
    for s in [16, 32] {
        map.push((
            png(s),
            format!("{THEME}/default_100_percent/chromium/product_logo_{s}.png"),
        ));
    }
    for s in [16, 32] {
        map.push((
            png(s),
            format!("{THEME}/default_100_percent/chromium/linux/product_logo_{s}.png"),
        ));
    }
    for s in [16, 32] {
        map.push((
            png(2 * s),
            format!("{THEME}/default_200_percent/chromium/product_logo_{s}.png"),
        ));
    }
    for dest in [
        "chrome/installer/mini_installer/mini_installer.ico".to_string(),
        "chrome/installer/setup/setup.ico".to_string(),
        "chrome/browser/web_applications/chrome_pwa_launcher/chrome_pwa_launcher.ico".to_string(),
        format!("{THEME}/chromium/win/app_list.ico"),
    ] {
        map.push((ico.clone(), dest));
    }
    for s in [100, 200] {
        map.push((
            "branding/thoron/png/thoron_wordmark.png".to_string(),
            format!("components/resources/default_{s}_percent/chromium/product_logo.png"),
        ));
    }
    for s in [100, 200] {
        map.push((
            "branding/thoron/png/thoron_wordmark_white.png".to_string(),
            format!("components/resources/default_{s}_percent/chromium/product_logo_white.png"),
        ));
    }
    // the footer of the payment dialog (P2.45)
    for (s, high) in [(100, 22), (200, 44)] {
        for white in ["", "_white"] {
            map.push((
                format!("branding/thoron/png/thoron_wordmark_{high}{white}.png"),
                format!("{THEME}/default_{s}_percent/chromium/product_logo_name_22{white}.png"),
            ));
        }
    }
    // the tab of a new tab page; the tab strip draws it light on a dark tab (P2.45)
    for s in [100, 200] {
        map.push((
            format!("branding/thoron/tab-icon/png/thoron_{}.png", 16 * s / 100),
            format!("{THEME}/default_{s}_percent/common/favicon_ntp.png"),
        ));
    }
    // chrome://version, dark
    map.push((
        png(252),
        format!("{THEME}/default_100_percent/chromium/thorium_mascot.png"),
    ));
    map.push((
        png(504),
        format!("{THEME}/default_200_percent/chromium/thorium_mascot.png"),
    ));
    // the icon of the tab of chrome://version
    for s in [100, 200] {
        map.push((
            png(16 * s / 100),
            format!("components/resources/default_{s}_percent/chromium/favicon_product.png"),
        ));
    }
    // the mark at the top of chrome://components
    map.push((png(256), "ui/webui/resources/images/infra.png".to_string()));
    // the small mark next to the title of the settings, history, downloads and extensions pages, dark mode
    map.push((
        "branding/thoron/thoron-logo-mono-white.svg".to_string(),
        "ui/webui/resources/images/chrome_logo_dark.svg".to_string(),
    ));
    map
});

/// A refusal: the Python tool's IdentityError, printed as it is and exit code 1.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IdentityError(pub String);

impl fmt::Display for IdentityError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// Why a run stopped.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Failure {
    /// A refusal (printed on stdout).
    Identity(IdentityError),
    /// Where the Python tool stopped with a traceback: its last line (printed on stderr).
    Crash(String),
}

impl From<IdentityError> for Failure {
    fn from(e: IdentityError) -> Failure {
        Failure::Identity(e)
    }
}

/// One part of a message's text: text, or a placeholder (by its presentation, as GRIT computes IDs from it).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Part {
    Text(String),
    Ph(String),
}

/// A message of a GRD file: its translation ID, its text in parts, its meaning.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Message {
    pub id: String,
    pub parts: Vec<Part>,
    pub meaning: String,
}

/// `{old: new}` in the order the IDs were found.
pub type Remap = Vec<(String, String)>;

/// `5F7AE246-B5EB-...` as a C GUID initialiser: {0x5F7AE246, 0xB5EB, 0x4BE2, {0x8E, ...}}.
pub fn guid_struct(guid: &str) -> String {
    let h = guid.trim_matches(|c| c == '{' || c == '}').replace('-', "");
    let tail: Vec<String> = (16..32).step_by(2).map(|i| format!("0x{}", &h[i..i + 2])).collect();
    format!(
        "{{0x{}, 0x{}, 0x{}, {{{}}}}}",
        &h[0..8],
        &h[8..12],
        &h[12..16],
        tail.join(", ")
    )
}

/// A line that names the upstream author is credit text: never renamed.
pub const CREDIT_MARK: &str = "Alex313031";
const NAME: &str = "Thorium";

/// The product name only: not inside URLs, paths or identifiers, not part of a longer word.
/// `(?<![\w/\\.\-@%])Thorium(?![\w\-/\\])(?!\.\w)`
fn plain_name_at(line: &str, at: usize) -> bool {
    let before = line[..at].chars().next_back();
    let mut after = line[at + NAME.len()..].chars();
    let next = after.next();
    !(before.is_some_and(|c| is_word(c) || "/\\.-@%".contains(c))
        || next.is_some_and(|c| is_word(c) || "-/\\".contains(c))
        || (next == Some('.') && after.next().is_some_and(is_word)))
}

/// In a translation the name is also inflected ("Thoriumin"), joined with a hyphen ("Thorium-Profil",
/// "ku-Thorium") or set next to another script without a space. Still not renamed: paths, addresses, identifiers
/// and the names of other products (ThoriumOS).
/// `(?<![/\\.@%_])Thorium(?![A-Z0-9_/]|\\(?!u[0-9A-Fa-f]{4})|\.[a-z0-9])`
fn translated_name_at(line: &str, at: usize) -> bool {
    let before = line[..at].chars().next_back();
    if before.is_some_and(|c| "/\\.@%_".contains(c)) {
        return false;
    }
    let rest = &line[at + NAME.len()..];
    let mut after = rest.chars();
    match after.next() {
        Some(c) if c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_' || c == '/' => false,
        // a backslash only as the start of an escape like ’
        Some('\\') => {
            let b = rest.as_bytes();
            b.len() >= 6 && b[1] == b'u' && b[2..6].iter().all(u8::is_ascii_hexdigit)
        }
        Some('.') => !after
            .next()
            .is_some_and(|c| c.is_ascii_lowercase() || c.is_ascii_digit()),
        _ => true,
    }
}

/// Rename the product in UI strings; `translated` for a translation file (.xtb), where the name has more forms.
pub fn rename_product(text: &str, translated: bool) -> (String, usize) {
    let mut out = String::with_capacity(text.len());
    let mut total = 0;
    for line in splitlines(text, true) {
        if line.contains(CREDIT_MARK) {
            out.push_str(line);
            continue;
        }
        let mut last = 0;
        for (at, _) in line.match_indices(NAME) {
            let renamed = if translated {
                translated_name_at(line, at)
            } else {
                plain_name_at(line, at)
            };
            if renamed {
                out.push_str(&line[last..at]);
                out.push_str("Thoron");
                last = at + NAME.len();
                total += 1;
            }
        }
        out.push_str(&line[last..]);
    }
    (out, total)
}

/// `re.subn(pattern, repl, text)`: every match replaced, left to right, and how many. `followed` is a lookahead
/// at the pattern's end, which Rust's regex has not: a match it refuses is searched again one character further
/// on, as Python does.
fn subn(
    re: &Regex,
    text: &str,
    followed: Option<fn(&str) -> bool>,
    repl: &dyn Fn(&Captures) -> String,
) -> (String, usize) {
    let mut out = String::with_capacity(text.len());
    let (mut last, mut at, mut n) = (0, 0, 0);
    while at <= text.len() {
        let Some(caps) = re.captures_at(text, at) else { break };
        let found = caps.get(0).unwrap();
        let step = text[found.start()..].chars().next().map_or(1, char::len_utf8);
        if followed.is_some_and(|ok| !ok(&text[found.end()..])) {
            at = found.start() + step;
            continue;
        }
        out.push_str(&text[last..found.start()]);
        out.push_str(&repl(&caps));
        last = found.end();
        n += 1;
        at = if found.is_empty() {
            found.end() + step
        } else {
            found.end()
        };
    }
    out.push_str(&text[last..]);
    (out, n)
}

pub const CHROMIUM_STRINGS_PATH: &str = "chrome/app/chromium_strings.grd";
pub const CREDIT_LINE: &str = "The Chromium Authors, Alex313031 and KuchiSofts";
/// The credit as it may stand before this step: upstream's "The Thorium Authors", Chromium's own "The Chromium
/// Authors" (on 158.0.8127.65 no upstream patch sets Thorium's first), or the credit line itself, also with
/// "Thorium" for "Chromium" (upstream's string step renames the product in it when it runs after this one).
const CREDIT_BEFORE: &str = r"The (?:Thorium|Thoron|Chromium) Authors(?:, Alex313031 and KuchiSofts)?";

static ABOUT_EDITS: LazyLock<Vec<(&str, Regex)>> = LazyLock::new(|| {
    vec![
        (
            "About company name",
            pytext::py_re(&format!(
                r#"(<message name="IDS_ABOUT_VERSION_COMPANY_NAME"[^>]*>\s*){CREDIT_BEFORE}(\s*</message>)"#
            )),
        ),
        (
            "About copyright",
            pytext::py_re(&format!(
                r#"(<message name="IDS_ABOUT_VERSION_COPYRIGHT"[^>]*>\s*Copyright <ph name="YEAR">[^<]*<ex>[^<]*</ex></ph> ){CREDIT_BEFORE}(\. All rights reserved\.)"#
            )),
        ),
    ]
});

/// The About page credits Chromium, Thorium's author and Thoron (instead of "The Thoron Authors").
pub fn edit_chromium_strings(text: &str) -> Result<String, IdentityError> {
    let mut missing = Vec::new();
    let mut text = text.to_string();
    for (name, pattern) in ABOUT_EDITS.iter() {
        let (new, n) = subn(pattern, &text, None, &|m| format!("{}{CREDIT_LINE}{}", &m[1], &m[2]));
        text = new;
        if n != 1 {
            missing.push(format!("{name} ({n} matches)"));
        }
    }
    if !missing.is_empty() {
        return Err(IdentityError(format!(
            "{CHROMIUM_STRINGS_PATH}: anchors not found exactly once: {}",
            missing.join(", ")
        )));
    }
    Ok(text)
}

/// How many times one of `words` stands in `line` as a word of its own (Python's `\b` on both sides).
fn count_words(line: &str, words: &[&str]) -> usize {
    words
        .iter()
        .map(|word| {
            line.match_indices(word)
                .filter(|&(at, _)| {
                    let before = line[..at].chars().next_back();
                    let after = line[at + word.len()..].chars().next();
                    !before.is_some_and(is_word) && !after.is_some_and(is_word)
                })
                .count()
        })
        .sum()
}

/// A tree where upstream's string step (the GRD/XTB rebase of thoron-build setup) has not run still names the
/// product Chromium in most of its strings, and this step, which renames Thorium, would leave the browser calling
/// itself Chromium (it happened once, in the drill of 2026-11-17).
pub fn product_name_problems(text: &str) -> Vec<String> {
    // credits name Chromium on purpose
    let lines: Vec<&str> = splitlines(text, false)
        .into_iter()
        .filter(|l| !l.contains(CREDIT_MARK))
        .collect();
    let chromium: usize = lines.iter().map(|l| count_words(l, &["Chromium"])).sum();
    let ours: usize = lines.iter().map(|l| count_words(l, &["Thoron", "Thorium"])).sum();
    // a real string file, not a sample
    if chromium > ours && chromium >= 20 {
        return vec![format!(
            "{CHROMIUM_STRINGS_PATH}: the product is named Chromium {chromium} times and Thorium or Thoron {ours} \
             times: upstream's string step (the GRD/XTB rebase of thoron-build setup; thoron-build setup-resume \
             runs it) has not run on this tree"
        )];
    }
    Vec::new()
}

/// Translation IDs to rewrite: GRIT derives a message's ID from its text, so renaming the product
/// in a message changes its ID. `messages` holds (id, content, meaning) of the tree before renaming,
/// where content is a list of text segments and placeholders; each text segment is renamed on its own, exactly
/// as in the file. `id_fn` is GRIT's GenerateMessageId. Refuses if `id_fn` does not reproduce an ID.
pub fn compute_remap(messages: &[Message], id_fn: &dyn Fn(&str, &str) -> String) -> Result<Remap, IdentityError> {
    let mut remap: Remap = Vec::new();
    let mut index: HashMap<String, usize> = HashMap::new();
    for message in messages {
        let content: String = message
            .parts
            .iter()
            .map(|p| match p {
                Part::Text(text) | Part::Ph(text) => text.as_str(),
            })
            .collect();
        if content.contains(CREDIT_MARK) {
            continue;
        }
        let mut n = 0;
        let mut renamed = String::new();
        for part in &message.parts {
            match part {
                Part::Text(text) => {
                    let (text, k) = rename_product(text, false);
                    n += k;
                    renamed.push_str(&text);
                }
                Part::Ph(presentation) => renamed.push_str(presentation),
            }
        }
        let (new_meaning, m) = rename_product(&message.meaning, false);
        if n == 0 && m == 0 {
            continue;
        }
        if id_fn(&content, &message.meaning) != message.id {
            return Err(IdentityError(format!(
                "translation ID {} cannot be reproduced; refusing to guess new IDs",
                message.id
            )));
        }
        // the file rename changes the meaning too
        let new_id = id_fn(&renamed, &new_meaning);
        match index.get(&message.id) {
            Some(&i) => remap[i].1 = new_id,
            None => {
                index.insert(message.id.clone(), remap.len());
                remap.push((message.id.clone(), new_id));
            }
        }
    }
    Ok(remap)
}

static TRANSLATION_ID: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"<translation id="(\d+)""#).unwrap());

/// Point translations at the renamed messages' new IDs; never overwrite an ID that already exists.
pub fn remap_xtb(text: &str, remap: &[(String, String)]) -> (String, usize) {
    let mut existing: HashSet<String> = TRANSLATION_ID.captures_iter(text).map(|c| c[1].to_string()).collect();
    let mut text = text.to_string();
    let mut n = 0;
    for (old, new) in remap {
        if existing.contains(new) || !existing.contains(old) {
            continue;
        }
        text = text.replacen(
            &format!("<translation id=\"{old}\""),
            &format!("<translation id=\"{new}\""),
            1,
        );
        existing.insert(new.clone());
        n += 1;
    }
    (text, n)
}

static XTB_FILE: LazyLock<Regex> = LazyLock::new(|| pytext::py_re(r#"<file\s+path="([^"]+\.xtb)""#));

/// The translation files a GRD file names (as `grd.parent / path`).
pub fn translation_files(grd: &Path) -> Result<Vec<PathBuf>, Failure> {
    let bytes = fs::read(grd).map_err(|e| Failure::Crash(pytext::os_error(&e, grd)))?;
    let text = universal_newlines(&String::from_utf8_lossy(&bytes));
    let parent = grd.parent().unwrap_or(Path::new(""));
    Ok(XTB_FILE.captures_iter(&text).map(|c| py_join(parent, &c[1])).collect())
}

type Repl = Box<dyn Fn(&Captures) -> String + Send + Sync>;

/// `\g<1>new\g<2>`
fn around(new: String) -> Repl {
    Box::new(move |m| format!("{}{new}{}", &m[1], &m[2]))
}

/// `\g<1>new`
fn after(new: String) -> Repl {
    Box::new(move |m| format!("{}{new}", &m[1]))
}

const STRUCT: &str =
    r"\{0x[0-9A-Fa-f]+,\s*0x[0-9A-Fa-f]+,\s*0x[0-9A-Fa-f]+,\s*\{(?:0x[0-9A-Fa-f]+,\s*){7}0x[0-9A-Fa-f]+\}\}";
const GUID: &str = r"\{[0-9A-Fa-f]{8}-[0-9A-Fa-f]{4}-[0-9A-Fa-f]{4}-[0-9A-Fa-f]{4}-[0-9A-Fa-f]{12}\}";

fn comma_follows(rest: &str) -> bool {
    rest.starts_with(',')
}

/// (name, pattern, a lookahead at its end, replacement)
type ModeEdit = (&'static str, Regex, Option<fn(&str) -> bool>, Repl);

static INSTALL_MODE_EDITS: LazyLock<Vec<ModeEdit>> = LazyLock::new(|| {
    let ids = thoron_id;
    let re = pytext::py_re;
    let old_iid = format!(
        "\n    // Thoron: a placeholder no product ever registered, so the installer cleans up nothing of\n    // \
         Thorium's. {{{}}}\n    {},",
        ids("old_tracing_iid"),
        guid_struct(ids("old_tracing_iid"))
    );
    let thoron = || around("Thoron".to_string());
    let edit = |name, pattern: &str, repl| (name, re(pattern), None, repl);
    vec![
        edit(
            "product path name",
            r#"(kProductPathName\[\] = L")(?:Thorium|Thoron)(")"#,
            thoron(),
        ),
        edit(
            "safe browsing name",
            r#"(kSafeBrowsingName\[\] = ")(?:thorium|thoron)(")"#,
            around("thoron".to_string()),
        ),
        edit(
            "app_guid",
            &format!(r#"(\.app_guid = L"){GUID}(")"#),
            around(ids("app_guid").to_string()),
        ),
        edit(
            "base_app_name",
            r#"(\.base_app_name = L")(?:Thorium|Thoron)(")"#,
            thoron(),
        ),
        edit("base_app_id", r#"(\.base_app_id = L")(?:Thorium|Thoron)(")"#, thoron()),
        edit(
            "browser ProgID prefix",
            r#"(\.browser_prog_id_prefix = L")(?:Thorium|Thoron)(HTM")"#,
            thoron(),
        ),
        edit(
            "browser ProgID description",
            r#"(L")(?:Thorium|Thoron)( HTML Document")"#,
            thoron(),
        ),
        edit(
            "URL scheme",
            r#"(\.direct_launch_url_scheme = ")(?:chromium|thoron)(")"#,
            around("thoron".to_string()),
        ),
        edit(
            "PDF ProgID prefix",
            r#"(\.pdf_prog_id_prefix = L")(?:Thorium|Thoron)(PDF")"#,
            thoron(),
        ),
        edit(
            "PDF ProgID description",
            r#"(L")(?:Thorium|Thoron)( PDF Document")"#,
            thoron(),
        ),
        edit(
            "active_setup_guid",
            &format!(r#"(\.active_setup_guid =\s*L"){GUID}(")"#),
            around(ids("active_setup_guid").to_string()),
        ),
        edit(
            "toast_activator_clsid",
            &format!(r"(\.toast_activator_clsid = ){STRUCT}"),
            after(guid_struct(ids("toast_activator_clsid"))),
        ),
        edit(
            "elevator_clsid",
            &format!(r"(\.elevator_clsid = ){STRUCT}"),
            after(guid_struct(ids("elevator_clsid"))),
        ),
        edit(
            "tracing_service_clsid",
            &format!(r"(\.tracing_service_clsid = ){STRUCT}"),
            after(guid_struct(ids("tracing_service_clsid"))),
        ),
        edit(
            "elevator_iid",
            &format!(r"(\.elevator_iid = ){STRUCT}"),
            after(guid_struct(ids("elevator_iid"))),
        ),
        edit(
            "tracing_service_iid",
            &format!(r"(\.tracing_service_iid = ){STRUCT}"),
            after(guid_struct(ids("tracing_service_iid"))),
        ),
        edit(
            "old tracing IIDs",
            &format!(r"(kOldTracingServiceIids = std::to_array<IID>\(\{{)(?:\s*//[^\n]*)*\s*{STRUCT}\s*,?"),
            after(old_iid),
        ),
        // `(?=,)`: what follows the strings is a comma
        (
            "sandbox_sid_prefix",
            re(r#"(\.sandbox_sid_prefix =\s*)(?:L"[^"]*"\s*)+"#),
            Some(comma_follows),
            after(format!("L\"{}\"", ids("sandbox_sid_prefix"))),
        ),
    ]
});

/// Thoron's install mode: folder, IDs, ProgIDs, URL scheme, COM IDs and sandbox SID prefix.
pub fn edit_install_modes(text: &str) -> Result<String, IdentityError> {
    let mut missing = Vec::new();
    let mut text = text.to_string();
    for (name, pattern, followed, repl) in INSTALL_MODE_EDITS.iter() {
        let (new, n) = subn(pattern, &text, *followed, repl.as_ref());
        text = new;
        if n != 1 {
            missing.push(format!("{name} ({n} matches)"));
        }
    }
    if !missing.is_empty() {
        return Err(IdentityError(format!(
            "{INSTALL_MODES_PATH}: anchors not found exactly once: {}",
            missing.join(", ")
        )));
    }
    // the comment that names the elevator's interface ID, where there is one
    Ok(text.replace(
        &format!("// {{{ELEVATOR_OLD}}}."),
        &format!("// {{{}}}.", thoron_id("elevator_iid")),
    ))
}

pub fn edit_branding(text: &str) -> Result<String, IdentityError> {
    let mut lines: Vec<String> = text.split('\n').map(str::to_string).collect();
    let mut seen = BTreeSet::new();
    for line in lines.iter_mut() {
        let key = line.split('=').next().unwrap_or("").to_string();
        if !line.contains('=') {
            continue;
        }
        if let Some((key, value)) = BRANDING_VALUES.iter().find(|(k, _)| *k == key) {
            *line = format!("{key}={value}");
            seen.insert(*key);
        }
    }
    let missing: Vec<&str> = BRANDING_VALUES
        .iter()
        .map(|(key, _)| *key)
        .collect::<BTreeSet<_>>()
        .difference(&seen)
        .copied()
        .collect();
    if !missing.is_empty() {
        return Err(IdentityError(format!(
            "{BRANDING_PATH}: keys not found: {}",
            missing.join(", ")
        )));
    }
    Ok(lines.join("\n"))
}

/// The About page names the Chromium a build is based on (ks-about-page.patch: "Based on Chromium <version>").
/// Upstream's string step renames every "Chromium" of the string files, and this step's renaming then turns its
/// "Thorium" into "Thoron", so the line came out "Based on Thoron 159.0.8154.34": it is put back here, anchored.
pub const BASED_ON_PATH: &str = "chrome/app/settings_strings.grdp";
static BASED_ON: LazyLock<Regex> = LazyLock::new(|| {
    pytext::py_re(
        r#"(<message name="IDS_SETTINGS_ABOUT_THORON_BASED_ON"[^>]*>\s*Based on )(?:Thoron|Thorium|Chromium)( <ph name="VERSION">)"#,
    )
});

/// The About page's "Based on Chromium <version>" line, whatever the renaming made of its "Chromium".
pub fn edit_based_on(text: &str) -> Result<String, IdentityError> {
    if !text.contains("IDS_SETTINGS_ABOUT_THORON_BASED_ON") {
        return Ok(text.to_string());
    }
    let (new, n) = subn(&BASED_ON, text, None, &|m| format!("{}Chromium{}", &m[1], &m[2]));
    if n != 1 {
        return Err(IdentityError(format!(
            "{BASED_ON_PATH}: the About page's 'Based on' line is not where it was expected"
        )));
    }
    Ok(new)
}

/// The About page's disclaimer (ks-about-page.patch), word for word. The renaming turns its "Chromium by The
/// Chromium Authors" into "Thorium by The Thorium Authors", so the text is put back here, anchored.
pub const DISCLAIMER: &str = "Thoron is an independent browser by KuchiSofts, based on Thorium by Alex313031 and \
                              Chromium by The Chromium Authors. It is not affiliated with or endorsed by the \
                              Thorium project or Google.";
static DISCLAIMER_MESSAGE: LazyLock<Regex> = LazyLock::new(|| {
    pytext::py_re(
        r#"(<message name="IDS_SETTINGS_ABOUT_THORON_DISCLAIMER"[^>]*>\s*)Thoron is an independent browser[^<]*?(\s*</message>)"#,
    )
});

/// The About page's disclaimer, whatever the renaming made of it.
pub fn edit_disclaimer(text: &str) -> Result<String, IdentityError> {
    if !text.contains("IDS_SETTINGS_ABOUT_THORON_DISCLAIMER") {
        return Ok(text.to_string());
    }
    let (new, n) = subn(&DISCLAIMER_MESSAGE, text, None, &|m| {
        format!("{}{DISCLAIMER}{}", &m[1], &m[2])
    });
    if n != 1 {
        return Err(IdentityError(format!(
            "{BASED_ON_PATH}: the About page's disclaimer is not where it was expected"
        )));
    }
    Ok(new)
}

pub const GENERATED_PATH: &str = "chrome/app/generated_resources.grd";
pub const PAGE_INFO_PATH: &str = "components/page_info_strings.grdp";

/// A message that names ChromeOS and is packed into a Windows or Linux build: (its file, its name, whether the
/// file holds it twice, its text before the system's name, its text after it).
pub type OsMessage = (&'static str, &'static str, bool, &'static str, &'static str);

/// Upstream's string step names ChromeOS after upstream's own ChromeOS build ("ThoriumOS") in every message.
/// Thoron has no ChromeOS build, and these nine messages are packed into a Windows or Linux build: the name of a
/// helper process in the task manager, the permission texts of extensions made for ChromeOS and a line of the page
/// info. They say ChromeOS again. That is Chromium's own text, so its translations are still in the translation
/// files under its ID, and no translation has to move. A message the file holds twice has a half for ChromeOS Flex
/// (`<if expr="reven">`), which no Windows or Linux build packs: that half stays as it is, like every message of
/// ChromeOS alone, and the half edited is the other one (`<if expr="not reven">`).
pub const OS_MESSAGES: [OsMessage; 9] = [
    (
        GENERATED_PATH,
        "IDS_UTILITY_PROCESS_IMAGE_WRITER_NAME",
        true,
        "",
        " System Image Writer",
    ),
    (
        GENERATED_PATH,
        "IDS_EXTENSION_PROMPT_WARNING_ENTERPRISE_REMOTE_APPS",
        false,
        "Add remote apps to the ",
        " launcher",
    ),
    (
        GENERATED_PATH,
        "IDS_EXTENSION_PROMPT_WARNING_CHROMEOS_DIAGNOSTICS",
        true,
        "Run ",
        " diagnostic tests",
    ),
    (
        GENERATED_PATH,
        "IDS_EXTENSION_PROMPT_WARNING_CHROMEOS_EVENTS",
        true,
        "Subscribe to ",
        " system events",
    ),
    (
        GENERATED_PATH,
        "IDS_EXTENSION_PROMPT_WARNING_CHROMEOS_MANAGEMENT_AUDIO",
        true,
        "Manage ",
        " audio settings",
    ),
    (
        GENERATED_PATH,
        "IDS_EXTENSION_PROMPT_WARNING_CHROMEOS_TELEMETRY",
        true,
        "Read ",
        " device information and data",
    ),
    (
        GENERATED_PATH,
        "IDS_EXTENSION_PROMPT_WARNING_CHROMEOS_TELEMETRY_SERIAL_NUMBER",
        true,
        "Read ",
        " device and component serial numbers",
    ),
    (
        GENERATED_PATH,
        "IDS_EXTENSION_PROMPT_WARNING_CHROMEOS_TELEMETRY_NETWORK_INFORMATION",
        true,
        "Read ",
        " network information",
    ),
    (
        PAGE_INFO_PATH,
        "IDS_PAGE_INFO_COOKIE_SYNC_DESCRIPTION",
        false,
        "Cookies for this site are synced across your ",
        " devices. To manage what you sync, go to ",
    ),
];

/// Each message's text with the system's name as upstream's step or this one left it, in three groups: up to the
/// name, the name, the text after it. The half for Windows and Linux of a message the file holds twice is the one
/// with `<if expr="not reven">` before it and no `</if>` in between.
static OS_MESSAGE_EDITS: LazyLock<Vec<Regex>> = LazyLock::new(|| {
    OS_MESSAGES
        .iter()
        .map(|(_, name, twice, before, after)| {
            let half = if *twice {
                r#"<if expr="not reven">(?:[^<]|<[^/]|</[^i])*?"#
            } else {
                ""
            };
            pytext::py_re(&format!(
                r#"({half}<message name="{name}"[^>]*>\s*{})(ThoriumOS|ChromeOS)({})"#,
                regex::escape(before),
                regex::escape(after)
            ))
        })
        .collect()
});

/// ChromeOS by its own name in the messages of one string file that a Windows or Linux build packs
/// ([`OS_MESSAGES`]), and how many were changed. A message that is not found exactly once stops the run.
pub fn edit_os_messages(rel: &str, text: &str) -> Result<(String, usize), IdentityError> {
    let mut missing = Vec::new();
    let mut text = text.to_string();
    let changed = std::cell::Cell::new(0);
    for ((file, name, ..), pattern) in OS_MESSAGES.iter().zip(OS_MESSAGE_EDITS.iter()) {
        if *file != rel {
            continue;
        }
        let (new, n) = subn(pattern, &text, None, &|m| {
            changed.set(changed.get() + usize::from(&m[2] != "ChromeOS"));
            format!("{}ChromeOS{}", &m[1], &m[3])
        });
        text = new;
        if n != 1 {
            missing.push(format!("{name} ({n} matches)"));
        }
    }
    if !missing.is_empty() {
        return Err(IdentityError(format!(
            "{rel}: messages not found exactly once: {}",
            missing.join(", ")
        )));
    }
    Ok((text, changed.get()))
}

pub const PERSIAN_PATH: &str = "components/strings/components_chromium_strings_fa.xtb";
/// How the Persian translation of "Thoron is trying to modify settings for filling payment methods." (Windows'
/// sign-in prompt before the payment settings change) starts after upstream's string step, and how it starts in
/// Thoron: the English message names the browser, and so does every other translation of it. The first character
/// is the translation's right-to-left mark.
pub const PERSIAN_PROMPT: (&str, &str) = (">\u{200f}ThoriumOS device ", ">\u{200f}Thoron ");
/// The ids of that translation: the edit is tied to them, so the same words at the start of another translation
/// are not taken for it, and a file where this translation starts with neither text stops the run. A translation's
/// id is made from its English message, so there are two: the one upstream's string step leaves it under (the
/// message names upstream there), and the one it has once the message names Thoron. This tool moves the
/// translation to the second later in the same run, so a tree fresh from upstream has the first and a tree
/// this tool has seen has the second.
pub const PERSIAN_PROMPT_IDS: [&str; 2] = ["8866634540642535514", "6926500736784410073"];

/// The browser's name at the start of the Persian payment prompt ([`PERSIAN_PROMPT`]), and whether it was
/// changed. The translation (under one of [`PERSIAN_PROMPT_IDS`]) must be there once and start with one of the
/// two texts: a file where it starts with Thoron's is right already and is left as it is; a file where it is
/// gone, starts with other words or is there twice is not the file this edit was written for, and stops the run.
pub fn edit_persian_prompt(text: &str) -> Result<(String, usize), IdentityError> {
    let (old, new) = PERSIAN_PROMPT;
    let mut edited = text.to_string();
    let (mut there, mut was, mut is) = (0, 0, 0);
    for id in PERSIAN_PROMPT_IDS {
        let at = format!("<translation id=\"{id}\"");
        let (from, to) = (format!("{at}{old}"), format!("{at}{new}"));
        there += text.matches(&at).count();
        was += text.matches(&from).count();
        is += text.matches(&to).count();
        edited = edited.replace(&from, &to);
    }
    // one translation under one of the two ids, and that one starts with a known text: a second one under the
    // other id, whatever it says, is a file this edit was not written for
    if there != 1 || was + is != 1 {
        return Err(IdentityError(format!(
            "{PERSIAN_PATH}: translation {} is there {there} time(s), {} of them starting with {} or with {}; \
             expected one, starting so",
            PERSIAN_PROMPT_IDS.join(" or "),
            was + is,
            thoron_common::python::repr(&old[1..]),
            thoron_common::python::repr(&new[1..]),
        )));
    }
    Ok((edited, was))
}

/// `git -C <src> grep <args>`: its exit code and its output as Python's text mode reads it.
fn git_grep(src: &Path, args: &[&str]) -> Result<(Option<i32>, String, String), Failure> {
    let output = Command::new("git")
        .arg("-C")
        .arg(src)
        .arg("grep")
        .args(args)
        .output()
        .map_err(|e| Failure::Crash(pytext::spawn_error(&e, "git")))?;
    let text = |bytes: &[u8]| universal_newlines(&String::from_utf8_lossy(bytes));
    Ok((output.status.code(), text(&output.stdout), text(&output.stderr)))
}

fn lines(text: &str) -> Vec<String> {
    splitlines(text, false)
        .into_iter()
        .filter(|l| !l.is_empty())
        .map(str::to_string)
        .collect()
}

/// The GRD files that name translation files.
pub fn find_translated_grds(src: &Path) -> Result<Vec<String>, Failure> {
    let (_, out, _) = git_grep(src, &["-l", "-I", "-e", ".xtb", "--", "*.grd"])?;
    Ok(lines(&out))
}

/// The string files (GRD, GRDP, XTB) that name Thorium.
pub fn find_string_files(src: &Path) -> Result<Vec<String>, Failure> {
    let (code, out, err) = git_grep(src, &["-l", "-I", "-e", "Thorium", "--", "*.grd", "*.grdp", "*.xtb"])?;
    if !matches!(code, Some(0 | 1)) {
        return Err(IdentityError(format!("git grep failed in {}: {}", src.display(), pytext::strip(&err))).into());
    }
    Ok(lines(&out))
}

/// How a run goes; the default is the command line's (every string file git finds, translations remapped).
pub struct Options {
    /// The string files to rename (relative to src); None: those git finds.
    pub string_files: Option<Vec<String>>,
    pub dry_run: bool,
    pub translations: bool,
    pub without_linux_installer: bool,
    /// Python, for the tree's GRIT.
    pub python: Vec<String>,
}

impl Default for Options {
    fn default() -> Options {
        Options {
            string_files: None,
            dry_run: false,
            translations: true,
            without_linux_installer: false,
            python: python_command(),
        }
    }
}

/// What a run changed (or would change, with dry_run).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Summary {
    pub string_files: usize,
    pub replacements: usize,
    pub translation_ids_remapped: usize,
    pub icons: usize,
    pub files_changed: usize,
    pub dry_run: bool,
}

impl Summary {
    /// The summary as the Python tool printed it (`json.dumps(summary, indent=2)`).
    pub fn to_json(&self) -> String {
        let int = |n: usize| Out::Int(n as u64);
        dumps(&Out::Map(vec![
            (
                "strings".to_string(),
                Out::Map(vec![
                    ("files".to_string(), int(self.string_files)),
                    ("replacements".to_string(), int(self.replacements)),
                ]),
            ),
            (
                "translation_ids_remapped".to_string(),
                int(self.translation_ids_remapped),
            ),
            ("icons".to_string(), int(self.icons)),
            ("files_changed".to_string(), int(self.files_changed)),
            ("dry_run".to_string(), Out::Bool(self.dry_run)),
        ]))
    }
}

/// The files to write, in the order a Python dict keeps them (a path set again keeps its place). Paths are
/// equal as pathlib's are (on Windows whatever their case).
#[derive(Default)]
struct Planned {
    items: Vec<(PathBuf, Vec<u8>)>,
    index: HashMap<String, usize>,
}

impl Planned {
    fn get(&self, path: &Path) -> Option<&Vec<u8>> {
        self.index.get(&path_key(path)).map(|&i| &self.items[i].1)
    }

    fn set(&mut self, path: PathBuf, data: Vec<u8>) {
        match self.index.get(&path_key(&path)) {
            Some(&i) => self.items[i].1 = data,
            None => {
                self.index.insert(path_key(&path), self.items.len());
                self.items.push((path, data));
            }
        }
    }
}

fn read_bytes(path: &Path) -> Result<Vec<u8>, Failure> {
    fs::read(path).map_err(|e| Failure::Crash(pytext::os_error(&e, path)))
}

fn decode_or_crash(bytes: Vec<u8>) -> Result<String, Failure> {
    decode(bytes).map_err(Failure::Crash)
}

/// `path.read_bytes().decode("utf-8")`
fn read_utf8(path: &Path) -> Result<String, Failure> {
    decode_or_crash(read_bytes(path)?)
}

/// A translation file as `Path.resolve()` gives it, as a key.
fn resolved_key(path: &Path) -> String {
    path_key(&resolve(path))
}

/// The translation IDs of the messages the renaming changed, in the translation files: a problem of the run,
/// or None.
fn remap_translations(
    src: &Path,
    opts: &Options,
    files: &[String],
    planned: &mut Planned,
    remapped: &mut usize,
) -> Result<Option<String>, Failure> {
    let changed_xtb: HashSet<String> = files
        .iter()
        .filter(|r| r.ends_with(".xtb"))
        .map(|r| resolved_key(&py_join(src, r)))
        .collect();
    let mut grit = match grit::Grit::start(&opts.python, src)? {
        Ok(grit) => grit,
        Err(problem) => return Ok(Some(problem)),
    };
    for rel in find_translated_grds(src)? {
        let grd = py_join(src, &rel);
        let xtbs: Vec<PathBuf> = translation_files(&grd)?.into_iter().filter(|x| x.is_file()).collect();
        if !xtbs.iter().any(|x| changed_xtb.contains(&resolved_key(x))) {
            continue;
        }
        let messages = match grit.messages(&grd)? {
            grit::Answer::Problem(problem) => return Ok(Some(problem)),
            grit::Answer::Messages(messages) => messages,
        };
        let remap = match compute_remap(&messages, &generate_message_id) {
            Ok(remap) => remap,
            Err(e) => return Ok(Some(e.0)),
        };
        for xtb in xtbs {
            let on_disk = read_bytes(&xtb)?;
            let base = decode_or_crash(planned.get(&xtb).cloned().unwrap_or(on_disk))?;
            let (new, n) = remap_xtb(&base, &remap);
            if n > 0 {
                planned.set(xtb, new.into_bytes());
                *remapped += n;
            }
        }
    }
    Ok(None)
}

type Editor = fn(&str, &str) -> Result<String, IdentityError>;

/// Plan every change in memory, stop on any problem, then write. Returns a summary.
pub fn apply(src: &Path, repo: &Path, opts: &Options) -> Result<Summary, Failure> {
    let mut planned = Planned::default();
    let mut problems: Vec<String> = Vec::new();
    let (mut replacements, mut string_changes) = (0, 0);
    let files = match &opts.string_files {
        Some(files) => files.clone(),
        None => find_string_files(src)?,
    };
    for rel in &files {
        let path = py_join(src, rel);
        let text = read_utf8(&path)?;
        let (mut new, n) = rename_product(&text, rel.ends_with(".xtb"));
        if rel == BASED_ON_PATH {
            match edit_based_on(&new).and_then(|edited| edit_disclaimer(&edited)) {
                Ok(edited) => new = edited,
                Err(e) => problems.push(e.0),
            }
        }
        if rel == CHROMIUM_STRINGS_PATH {
            match edit_chromium_strings(&new) {
                Ok(edited) => new = edited,
                Err(e) => problems.push(e.0),
            }
        }
        // the texts that name upstream's ChromeOS build where a person reads them on Windows or Linux
        let other = if rel == PERSIAN_PATH {
            Some(edit_persian_prompt(&new))
        } else if OS_MESSAGES.iter().any(|(file, ..)| file == rel) {
            Some(edit_os_messages(rel, &new))
        } else {
            None
        };
        let mut others = 0;
        match other {
            Some(Ok((edited, changed))) => (new, others) = (edited, changed),
            Some(Err(e)) => problems.push(e.0),
            None => {}
        }
        if new != text {
            planned.set(path, new.into_bytes());
            replacements += n + others;
            string_changes += 1;
        }
    }
    let grd = py_join(src, CHROMIUM_STRINGS_PATH);
    if grd.is_file() {
        let on_disk = read_bytes(&grd)?;
        let text = decode_or_crash(planned.get(&grd).cloned().unwrap_or(on_disk))?;
        problems.extend(product_name_problems(&text));
    }
    let mut remapped = 0;
    if opts.translations {
        if let Some(problem) = remap_translations(src, opts, &files, &mut planned, &mut remapped)? {
            problems.push(format!("translation IDs: {problem}"));
        }
    }
    type FileEditor = fn(&str) -> Result<String, IdentityError>;
    let editors: [(&str, FileEditor); 2] = [
        (INSTALL_MODES_PATH, edit_install_modes as FileEditor),
        (BRANDING_PATH, edit_branding as FileEditor),
    ];
    for (rel, editor) in editors {
        let path = py_join(src, rel);
        if !path.is_file() {
            problems.push(format!("missing {rel}"));
            continue;
        }
        let text = read_utf8(&path)?;
        match editor(&text) {
            Err(e) => problems.push(e.0),
            Ok(new) if new != text => planned.set(path, new.into_bytes()),
            Ok(_) => {}
        }
    }
    let tables: [(&Specs, Editor); 5] = [
        (&*EXE_EDITS, edit_exe_names as Editor),
        (&*LINUX_EDITS, edit_linux_names as Editor),
        (&*OVERLAY_EDITS, edit_overlay as Editor),
        (&*SURFACE_EDITS, edit_surface as Editor),
        (&*COM_EDITS, edit_com_ids as Editor),
    ];
    let mut rels: Vec<&str> = Vec::new();
    for (specs, _) in tables {
        for rel in keys(specs) {
            if !rels.contains(&rel) {
                rels.push(rel);
            }
        }
    }
    for rel in rels {
        if opts.without_linux_installer && rel.starts_with(LINUX_INSTALLER) {
            // the Linux installer patch is deferred (ROADMAP P2.28): Chromium's own files stay
            continue;
        }
        let path = py_join(src, rel);
        if !path.is_file() {
            problems.push(format!("missing {rel}"));
            continue;
        }
        let text = read_utf8(&path)?;
        let edited = tables.iter().try_fold(text.clone(), |new, (specs, editor)| {
            if keys(specs).contains(&rel) {
                editor(rel, &new)
            } else {
                Ok(new)
            }
        });
        match edited {
            Err(e) => problems.push(e.0),
            Ok(new) if new != text => planned.set(path, new.into_bytes()),
            Ok(_) => {}
        }
    }
    let mut icons = 0;
    for (source, dest) in ICON_MAP.iter() {
        let (s, d) = (py_join(repo, source), py_join(src, dest));
        if !s.is_file() {
            problems.push(format!("missing icon source {source}"));
        } else if !d.is_file() {
            problems.push(format!("missing icon target {dest} (unexpected tree)"));
        } else {
            let old = read_bytes(&d)?;
            let new = read_bytes(&s)?;
            if old != new {
                planned.set(d, new);
                icons += 1;
            }
        }
    }
    for (source, dest) in NEW_ICON_MAP.iter() {
        let (s, d) = (py_join(repo, source), py_join(src, dest));
        if !s.is_file() {
            problems.push(format!("missing icon source {source}"));
        } else if !d.parent().is_some_and(Path::is_dir) {
            problems.push(format!("missing icon folder of {dest} (unexpected tree)"));
        } else {
            let new = read_bytes(&s)?;
            if !d.is_file() || read_bytes(&d)? != new {
                planned.set(d, new);
                icons += 1;
            }
        }
    }
    if !problems.is_empty() {
        return Err(IdentityError(format!("nothing was changed:\n  {}", problems.join("\n  "))).into());
    }
    if !opts.dry_run {
        for (path, data) in &planned.items {
            fs::write(path, data).map_err(|e| Failure::Crash(pytext::os_error(&e, path)))?;
        }
    }
    Ok(Summary {
        string_files: string_changes,
        replacements,
        translation_ids_remapped: remapped,
        icons,
        files_changed: planned.items.len(),
        dry_run: opts.dry_run,
    })
}

#[cfg(test)]
mod tests;
