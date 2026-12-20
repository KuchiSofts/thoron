// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The anchored renames of whole files: the Windows program file (P2.20), the Linux names (P2.4, P2.21), the
//! upstream overlay files (S.4, B.3), the texts a person reads outside the string files (B.3) and the COM
//! interface IDs (P2.19). Each replacement gives the number of times the old or new text must appear, so a
//! changed upstream file stops the run instead of being half renamed.

use std::sync::LazyLock;

use regex::Regex;
use thoron_common::python::repr;

use crate::pytext::{boundary, ignore_case, py_re};
use crate::{IdentityError, ELEVATOR_OLD, TRACING_OLD};

/// A pattern of `forbid`: a regex, or, where the Python pattern has a lookaround or a `\b` (which Rust's regex
/// has not, or reads otherwise), a search written out by hand.
pub enum Pattern {
    Re(Regex),
    Find(fn(&str) -> Option<(usize, usize)>),
}

impl Pattern {
    /// `re.search(pattern, text).group(0)`.
    pub fn search<'t>(&self, text: &'t str) -> Option<&'t str> {
        match self {
            Pattern::Re(re) => re.find(text).map(|m| m.as_str()),
            Pattern::Find(find) => find(text).map(|(start, end)| &text[start..end]),
        }
    }
}

/// One file's edit: (old, new, how many times old or new must be found; None: any), what is removed, what may
/// not be left.
#[derive(Default)]
pub struct Spec {
    pub replace: Vec<(String, String, Option<usize>)>,
    pub remove: Vec<Regex>,
    pub forbid: Vec<Pattern>,
}

/// The files of a table and their edits, in the order of the Python tool's dict.
pub type Specs = Vec<(String, Spec)>;

/// The edit of `rel` in `specs` (as Python's `specs[rel]`).
pub fn spec<'a>(specs: &'a Specs, rel: &str) -> &'a Spec {
    specs
        .iter()
        .find(|(name, _)| name == rel)
        .map(|(_, spec)| spec)
        .unwrap_or_else(|| panic!("KeyError: {}", repr(rel)))
}

/// The files of a table.
pub fn keys(specs: &Specs) -> Vec<&str> {
    specs.iter().map(|(name, _)| name.as_str()).collect()
}

fn r(old: impl Into<String>, new: impl Into<String>, count: usize) -> (String, String, Option<usize>) {
    (old.into(), new.into(), Some(count))
}

fn re(pattern: &str) -> Regex {
    py_re(pattern)
}

fn plain(pattern: &str) -> Pattern {
    Pattern::Re(py_re(pattern))
}

/// `(?i)` and an ASCII literal, as Python's IGNORECASE reads it.
fn any_case(literals: &[&str]) -> Pattern {
    let alternatives: Vec<String> = literals.iter().map(|l| ignore_case(l)).collect();
    Pattern::Re(Regex::new(&alternatives.join("|")).unwrap())
}

fn rep(replace: Vec<(String, String, Option<usize>)>) -> Spec {
    Spec {
        replace,
        ..Spec::default()
    }
}

/// The first of `literals` in `text`, each (text, `\b` before it, `\b` after it), leftmost first and at the same
/// place the first listed, as Python searches an alternation of them.
fn literals(text: &str, literals: &[(&str, bool, bool)]) -> Option<(usize, usize)> {
    let mut best: Option<(usize, usize)> = None;
    for &(literal, before, after) in literals {
        let mut from = 0;
        while let Some(at) = text[from..].find(literal).map(|i| i + from) {
            let end = at + literal.len();
            let prev = text[..at].chars().next_back();
            let next = text[end..].chars().next();
            let first = literal.chars().next();
            let last = literal.chars().next_back();
            if (!before || boundary(prev, first)) && (!after || boundary(last, next)) {
                if best.is_none_or(|(start, _)| at < start) {
                    best = Some((at, end));
                }
                break;
            }
            from = at + text[at..].chars().next().map_or(1, char::len_utf8);
        }
    }
    best
}

/// `(?im)^(?!#)[^:\r\n]*thor(?!on)[^:\r\n]*:`: an installed file (a line that is not a comment, before its
/// colon) named after Thorium; Thoron's own names (thoron...) are fine.
fn thorium_named_entry(text: &str) -> Option<(usize, usize)> {
    let b = text.as_bytes();
    let mut start = 0;
    loop {
        if b.get(start) != Some(&b'#') {
            let run = b[start..].iter().position(|&c| matches!(c, b':' | b'\r' | b'\n'));
            if let Some(len) = run.filter(|&len| b[start + len] == b':') {
                let named = (0..len.saturating_sub(3)).any(|q| {
                    let at = start + q;
                    b[at..at + 4].eq_ignore_ascii_case(b"thor")
                        && !b
                            .get(at + 4..at + 6)
                            .is_some_and(|next| next.eq_ignore_ascii_case(b"on"))
                });
                if named {
                    return Some((start, start + len + 1));
                }
            }
        }
        start += b[start..].iter().position(|&c| c == b'\n')? + 1;
    }
}

/// `Thorium(?![A-Z0-9_])`: the name, except as part of an identifier.
fn thorium_in_flag_text(text: &str) -> Option<(usize, usize)> {
    text.match_indices("Thorium")
        .find(|&(at, _)| {
            !text[at + 7..]
                .chars()
                .next()
                .is_some_and(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_')
        })
        .map(|(at, _)| (at, at + 7))
}

/// `thorium_shell|thorium-shell|content_shell|shell_resources|\bpak_link\b|/pak\b|"pak"`
fn test_shell_or_pak(text: &str) -> Option<(usize, usize)> {
    literals(
        text,
        &[
            ("thorium_shell", false, false),
            ("thorium-shell", false, false),
            ("content_shell", false, false),
            ("shell_resources", false, false),
            ("pak_link", true, true),
            ("/pak", false, true),
            ("\"pak\"", false, false),
        ],
    )
}

/// `thorium-browser|/thorium\b|org\.chromium\.Thorium|alex313031@|thorium\.rocks`
fn upstream_package(text: &str) -> Option<(usize, usize)> {
    literals(
        text,
        &[
            ("thorium-browser", false, false),
            ("/thorium", false, true),
            ("org.chromium.Thorium", false, false),
            ("alex313031@", false, false),
            ("thorium.rocks", false, false),
        ],
    )
}

const NL: &str = r"\r?\n";
pub const RELEASE: &str = "chrome/installer/mini_installer/chrome.release";

/// Windows program file and installer names (ROADMAP P2.20). Removals drop Thorium-only installed files:
/// thor_ver (read by the Thorium updater), the Thorium icons and content shell, and the content shell's
/// resources, which only test builds make (ROADMAP P2.33).
pub static EXE_EDITS: LazyLock<Specs> = LazyLock::new(|| {
    vec![
        (
            "build/win/reorder-imports.py".into(),
            rep(vec![r("thorium.exe", "thoron.exe", 6)]),
        ),
        (
            "chrome/BUILD.gn".into(),
            rep(vec![
                r("/thorium.exe", "/thoron.exe", 4),
                r(
                    "_chrome_output_name = \"initialexe/thorium\"",
                    "_chrome_output_name = \"initialexe/thoron\"",
                    1,
                ),
            ]),
        ),
        (
            "chrome/app/chrome_exe.ver".into(),
            rep(vec![
                r("INTERNAL_NAME=thorium_exe", "INTERNAL_NAME=thoron_exe", 1),
                r("ORIGINAL_FILENAME=thorium.exe", "ORIGINAL_FILENAME=thoron.exe", 1),
            ]),
        ),
        (
            "chrome/app/chrome_exe.vsprops".into(),
            rep(vec![r("\\thorium.exe", "\\thoron.exe", 1)]),
        ),
        // Extra command-line flags from a file: Thoron reads only its own (%APPDATA%\Thoron\thoron-flags.conf, or
        // next to thoron.exe), never Thorium's, which could turn on unsafe switches.
        (
            "chrome/app/chrome_main_delegate.cc".into(),
            Spec {
                replace: vec![
                    r(
                        "kThoriumFlagsConfigDirName[] =\n    FILE_PATH_LITERAL(\"Thorium\");",
                        "kThoriumFlagsConfigDirName[] =\n    FILE_PATH_LITERAL(\"Thoron\");",
                        1,
                    ),
                    r("\"thorium-flags.conf", "\"thoron-flags.conf", 2),
                ],
                forbid: vec![
                    plain(r"thorium-flags\.conf"),
                    plain(r#"FILE_PATH_LITERAL\("Thorium"\)"#),
                ],
                ..Spec::default()
            },
        ),
        (
            "chrome/chrome_proxy/chrome_proxy_main_win.cc".into(),
            rep(vec![r(
                "FILE_PATH_LITERAL(\"thorium.exe\")",
                "FILE_PATH_LITERAL(\"thoron.exe\")",
                1,
            )]),
        ),
        (
            "chrome/common/chrome_constants.cc".into(),
            rep(vec![r("FPL(\"thorium.exe\")", "FPL(\"thoron.exe\")", 4)]),
        ),
        (
            "chrome/installer/launcher_support/chrome_launcher_support.cc".into(),
            rep(vec![r(
                "kChromeExe[] = L\"thorium.exe\"",
                "kChromeExe[] = L\"thoron.exe\"",
                1,
            )]),
        ),
        (
            "chrome/installer/mini_installer/BUILD.gn".into(),
            rep(vec![
                r("\"$root_out_dir/thorium.exe\"", "\"$root_out_dir/thoron.exe\"", 1),
                r("\"thorium_mini_installer\"", "\"thoron_mini_installer\"", 1),
                r("\"thorium_ARM64_installer\"", "\"thoron_ARM64_installer\"", 1),
                r(
                    "\"thorium_${thorium_windows_installer_label}_mini_installer\"",
                    "\"thoron_${thorium_windows_installer_label}_mini_installer\"",
                    1,
                ),
            ]),
        ),
        (
            RELEASE.into(),
            Spec {
                replace: vec![r("thorium.exe: %(ChromeDir)s\\", "thoron.exe: %(ChromeDir)s\\", 1)],
                remove: vec![
                    re(&format!(r"(?m)^# thor_ver for Thorium-WinUpdater{NL}")),
                    re(&format!(r"(?m)^thor_ver: %\(ChromeDir\)s\\{NL}")),
                    re(&format!(r"(?m)^thorium_shell\.(?:exe|ico): %\(VersionDir\)s\\{NL}")),
                    re(&format!(r"(?m)^thorium\.(?:ico|svg): %\(VersionDir\)s\\{NL}")),
                    // a test build that leaves them in the out folder would get them packed
                    re(&format!(
                        r"(?m)^(?:content_resources|content_shell|shell_resources|ui_resources_100_percent)\.pak: %\(VersionDir\)s\\{NL}"
                    )),
                ],
                // no installed file may be named after Thorium (Thoron's own names, "thoron...", are fine)
                // and none of the test shell's resources, whatever folder an entry gives them
                forbid: vec![
                    Pattern::Find(thorium_named_entry),
                    Pattern::Re(re(
                        r"(?m)^(?:content_resources|content_shell|shell_resources|ui_resources_100_percent)\.pak:",
                    )),
                ],
            },
        ),
        (
            "chrome/installer/mini_installer/mini_installer_constants.cc".into(),
            rep(vec![
                r("kBrowserExe[] = L\"thorium.exe\"", "kBrowserExe[] = L\"thoron.exe\"", 1),
                // the keys the setup program writes (ROADMAP P3.28): an installed copy is found again,
                // so a run with the window tells an update from a first install
                // (`Software\\...` three times, `...\\Uninstall\\...` once)
                r(r#"\\Thorium""#, r#"\\Thoron""#, 4),
                r("written by Thorium's setup.exe", "written by Thoron's setup.exe", 1),
            ]),
        ),
        (
            "chrome/installer/util/util_constants.h".into(),
            rep(vec![
                r("L\"thorium.exe\"", "L\"thoron.exe\"", 1),
                r("L\"new_thorium.exe\"", "L\"new_thoron.exe\"", 1),
                r("L\"old_thorium.exe\"", "L\"old_thoron.exe\"", 1),
            ]),
        ),
        (
            "chrome/installer/setup/install_worker.cc".into(),
            Spec {
                remove: vec![
                    re(&format!(
                        r#"// Version marker consumed by Thorium-WinUpdater\.{NL}constexpr wchar_t kThorVer\[\] = L"thor_ver";{NL}{NL}"#
                    )),
                    re(&format!(
                        r"  // Add Thorium-specific files\.{NL}  install_list->AddCopyTreeWorkItem\(src_path\.Append\(kThorVer\),{NL}\s*target_path\.Append\(kThorVer\), temp_path\);{NL}{NL}"
                    )),
                ],
                forbid: vec![plain(r"kThorVer|thor_ver")],
                ..Spec::default()
            },
        ),
    ]
});

/// Where the Linux installer's files are (ROADMAP P2.28 defers its patch on some trees).
pub const LINUX_INSTALLER: &str = "chrome/installer/linux/";
const OUT: &str = "\"$root_out_dir/";
const LINE: &str = r"(?m)^[ \t]*";
const EOL: &str = r"\r?\n";
pub const GH: &str = "https://github.com/KuchiSofts/thoron";

fn l(rel: &str) -> String {
    format!("{LINUX_INSTALLER}{rel}")
}

/// Linux program, package, desktop and profile names (ROADMAP P2.4, P2.21). Thoron gets its own package
/// (thoron-browser), program (thoron), install folder (/opt/kuchisofts/thoron), desktop file and profile folder
/// (~/.config/thoron), so it installs next to upstream thorium-browser and never reads or changes Thorium's
/// profile. Upstream's developer test shell and its prebuilt `pak` tool are not packaged (smaller attack surface;
/// /usr/bin/pak would also clash with upstream's package). The keyring entry is left as it is ("Chromium Safe
/// Storage", as in upstream Thorium), so passwords in a profile copied from Thorium stay readable.
pub static LINUX_EDITS: LazyLock<Specs> = LazyLock::new(|| {
    vec![
        (
            "base/version_info/nix/version_extra_utils.cc".into(),
            rep(vec![
                r("kAppName = \"org.chromium.Thorium\"", "kAppName = \"org.kuchisofts.Thoron\"", 1),
                r("kSessionNamePrefix = \"thorium\"", "kSessionNamePrefix = \"thoron\"", 1),
            ]),
        ),
        (
            "chrome/BUILD.gn".into(),
            rep(vec![
                r("_chrome_output_name = \"thorium\"", "_chrome_output_name = \"thoron\"", 1),
                r("binary = \"$root_out_dir/thorium\"", "binary = \"$root_out_dir/thoron\"", 1),
            ]),
        ),
        (
            "chrome/browser/memory_details_linux.cc".into(),
            rep(vec![r("process_name = u\"thorium\"", "process_name = u\"thoron\"", 1)]),
        ),
        (
            "chrome/browser/shell_integration_linux.cc".into(),
            rep(vec![r("return \"thorium-browser\";", "return \"thoron-browser\";", 1)]),
        ),
        (
            "chrome/common/channel_info_posix.cc".into(),
            rep(vec![r(
                "return \"thorium-browser.desktop\";",
                "return \"thoron-browser.desktop\";",
                1,
            )]),
        ),
        (
            "chrome/common/chrome_constants.cc".into(),
            rep(vec![r("FPL(\"thorium\")", "FPL(\"thoron\")", 6)]),
        ),
        (
            "chrome/common/chrome_paths_linux.cc".into(),
            rep(vec![r("data_dir_basename = \"thorium\"", "data_dir_basename = \"thoron\"", 1)]),
        ),
        (
            "chrome/app/resources/manpage.1.in".into(),
            Spec {
                replace: vec![
                    r(
                        "the web browser from Alex313031",
                        "the web browser from KuchiSofts, based on Thorium by Alex313031",
                        1,
                    ),
                    r("See the Thorium Repository for help", "See the Thoron repository for help", 1),
                    r("<https://github.com/Alex313031/thorium/>", format!("<{GH}/>"), 1),
                    r("https://github.com/Alex313031/thorium/issues", format!("{GH}/issues"), 1),
                    r(".I $HOME/.config/@@PACKAGE@@", ".I $HOME/.config/thoron", 2),
                    r(".I $HOME/.cache/@@PACKAGE@@", ".I $HOME/.cache/thoron", 1),
                    r(
                        "The Chromium team and Alex313031 \\-",
                        "The Chromium team, Alex313031 and KuchiSofts \\-",
                        1,
                    ),
                ],
                forbid: vec![plain(r"github\.com/Alex313031"), plain(r"Thorium Repository")],
                ..Spec::default()
            },
        ),
        (
            l("BUILD.gn"),
            Spec {
                replace: vec![
                    r("Thorium packaging does not support", "Thoron packaging does not support", 1),
                    r(format!("{OUT}thorium\","), format!("{OUT}thoron\","), 1),
                    r(
                        "binary_input = \"$root_out_dir/thorium\"\n",
                        "binary_input = \"$root_out_dir/thoron\"\n",
                        1,
                    ),
                    r(format!("{OUT}thorium.svg\""), format!("{OUT}thoron.svg\""), 2),
                    r("copy(\"thorium_svg\")", "copy(\"thoron_svg\")", 1),
                    r("\":thorium_svg\",", "\":thoron_svg\",", 1),
                    r("package = \"thorium-browser\"", "package = \"thoron-browser\"", 1),
                ],
                remove: vec![
                    re(&format!(
                        r#"{LINE}"\$root_out_dir/(?:content_shell\.pak|shell_resources\.pak|thorium_shell\.stripped|thorium_shell)",{EOL}"#
                    )),
                    re(&format!(
                        r#"(?m)^strip_binary\("strip_thorium_shell"\) \{{{EOL}(?:  [^\r\n]*{EOL})*\}}{EOL}{EOL}?"#
                    )),
                    re(&format!(r#"{LINE}"(?::strip_thorium_shell|//content/shell:[a-z_]+)",{EOL}"#)),
                ],
                forbid: vec![plain(
                    r"thorium_shell|content_shell|shell_resources|//content/shell|thorium-browser|thorium\.svg",
                )],
            },
        ),
        (
            l("common/installer.py"),
            Spec {
                replace: vec![
                    r(
                        "\"https://github.com/Alex313031/Thorium/releases\"",
                        format!("\"{GH}/releases\""),
                        1,
                    ),
                    r("\"thorium.svg\",", "\"thoron.svg\",", 2),
                    r(
                        "Missing declared Thorium package inputs",
                        "Missing declared Thoron package inputs",
                        1,
                    ),
                ],
                remove: vec![
                    re(&format!(
                        r#"{LINE}"(?:content_shell\.pak|shell_resources\.pak|thorium_shell\.stripped|thorium_shell\.png|thorium-shell|thorium-shell\.desktop|pak)",{EOL}"#
                    )),
                    re(&format!(
                        r#"(?m)^        self\._install\({EOL}            self\.output_dir / "(?:thorium_shell\.stripped|pak|thorium-shell|thorium-shell\.desktop)",{EOL}[^\r\n]*{EOL}[^\r\n]*{EOL}        \){EOL}"#
                    )),
                    re(&format!(r"{EOL}        pak_link = [^\r\n]*{EOL}(?:        [^\r\n]*{EOL}){{3}}")),
                ],
                forbid: vec![Pattern::Find(test_shell_or_pak)],
            },
        ),
        (
            l("common/chromium-browser.info"),
            Spec {
                replace: vec![
                    r("PACKAGE=\"thorium-browser\"", "PACKAGE=\"thoron-browser\"", 1),
                    r("PROGNAME=thorium\n", "PROGNAME=thoron\n", 1),
                    r("INSTALLDIR=/opt/chromium.org/thorium", "INSTALLDIR=/opt/kuchisofts/thoron", 1),
                    r("MENUNAME=\"Thorium Browser\"", "MENUNAME=\"Thoron\"", 1),
                    r(
                        "SHORTDESC=\"The web browser from Alex313031\"",
                        "SHORTDESC=\"The web browser from KuchiSofts, based on Thorium by Alex313031\"",
                        1,
                    ),
                    r(
                        "FULLDESC=\"Thorium is a browser that combines a minimal design with sophisticated technology to \
                         make the web faster, safer, and easier.\"",
                        "FULLDESC=\"Thoron is a fast, private and secure web browser, built on Chromium and on Thorium by \
                         Alex313031.\"",
                        1,
                    ),
                    r("MAINTNAME=\"Thorium Linux Maintainers\"", "MAINTNAME=\"KuchiSofts\"", 1),
                    r(
                        "MAINTMAIL=\"alex313031@gmail.com\"",
                        "MAINTMAIL=\"KuchiSofts@users.noreply.github.com\"",
                        1,
                    ),
                    r("PRODUCTURL=\"https://thorium.rocks/\"", format!("PRODUCTURL=\"{GH}\""), 1),
                    r(
                        "DEVELOPER_NAME=\"The Chromium Authors and Alex313031\"",
                        "DEVELOPER_NAME=\"The Chromium Authors, Alex313031 and KuchiSofts\"",
                        1,
                    ),
                    r(
                        "BUGTRACKERURL=\"https://github.com/Alex313031/thorium/issues\"",
                        format!("BUGTRACKERURL=\"{GH}/issues\""),
                        1,
                    ),
                    r("RDN=\"org.chromium.Thorium\"", "RDN=\"org.kuchisofts.Thoron\"", 1),
                ],
                forbid: vec![Pattern::Find(upstream_package)],
                ..Spec::default()
            },
        ),
        (
            l("common/wrapper"),
            Spec {
                // the packaging patch's comment (Windows' tree); a Linux tree has the processor profile's wrapper
                // instead (other/thor_ver_linux/wrapper-<profile>), with Chromium's older comment, so it may be absent
                replace: vec![
                    (
                        "# Prefer Thorium's bundled libraries.".into(),
                        "# Prefer Thoron's bundled libraries.".into(),
                        None,
                    ),
                    r("$HOME/.config/thorium/Crash Reports", "$HOME/.config/thoron/Crash Reports", 1),
                    r("APPNAME=thorium\n", "APPNAME=thoron\n", 1),
                    r("# DESKTOP=\"thorium-browser\"", "# DESKTOP=\"thoron-browser\"", 1),
                    r("TITLE=\"Thorium Browser\"", "TITLE=\"Thoron\"", 1),
                    r(
                        "CHROME_DESKTOP=\"thorium-browser.desktop\"",
                        "CHROME_DESKTOP=\"thoron-browser.desktop\"",
                        1,
                    ),
                    r("SET_BY_THORIUM", "SET_BY_THORON", 1),
                    r("echo \"thorium-browser [-h", "echo \"thoron-browser [-h", 1),
                    r("man thorium-browser", "man thoron-browser", 2),
                    r(
                        "$XDG_CONFIG_HOME/thorium/thorium-flags.conf",
                        "$XDG_CONFIG_HOME/thoron/thoron-flags.conf",
                        2,
                    ),
                    r("\"$XDG_CONFIG_HOME/thorium\"", "\"$XDG_CONFIG_HOME/thoron\"", 2),
                    r("# Launch Thorium\n", "# Launch Thoron\n", 1),
                ],
                forbid: vec![any_case(&["thorium"])],
                ..Spec::default()
            },
        ),
        (
            l("common/desktop.template"),
            Spec {
                replace: vec![
                    r("Name=Thorium Browser\n", "Name=Thoron\n", 1),
                    r("StartupWMClass=thorium-browser", "StartupWMClass=thoron-browser", 1),
                    r("temp-profile;content-shell;safe-mode;", "temp-profile;safe-mode;", 1),
                ],
                remove: vec![re(&format!(
                    r"(?m)^\[Desktop Action content-shell\]{EOL}(?:[^\r\n\[][^\r\n]*{EOL})*{EOL}"
                ))],
                forbid: vec![any_case(&["thorium", "content-shell"])],
            },
        ),
        (
            l("common/appdata.xml.template"),
            Spec {
                replace: vec![
                    r(
                        "    Thorium is an open-source browser project that aims to build a safer, faster,\n",
                        "    Thoron is a fast, private and secure web browser by KuchiSofts, built on\n",
                        1,
                    ),
                    r(
                        "    and more stable way to experience the web.\n",
                        "    Chromium and on Thorium by Alex313031.\n",
                        1,
                    ),
                    r("    Thorium supports Vorbis", "    Thoron supports Vorbis", 1),
                ],
                remove: vec![re(&format!(
                    r"(?m)^  <screenshots>{EOL}(?:[^\r\n]*{EOL})*?  </screenshots>{EOL}"
                ))],
                forbid: vec![plain(r"Thorium is|Thorium supports|Thorium_Screenshot")],
            },
        ),
        (
            l("debian/control.template"),
            Spec {
                replace: vec![
                    r(
                        "Conflicts: thorium-browser-unstable",
                        "Conflicts: thoron-browser-unstable",
                        1,
                    ),
                    r("Replaces: thorium-browser-unstable", "Replaces: thoron-browser-unstable", 1),
                ],
                forbid: vec![any_case(&["thorium"])],
                ..Spec::default()
            },
        ),
        (
            l("rpm/thorium.spec.template"),
            Spec {
                replace: vec![
                    r("#   Thorium RPM spec", "#   Thoron RPM spec", 1),
                    r(
                        "ln -sf /opt/chromium.org/thorium/thorium-browser /usr/bin/",
                        "ln -sf @@INSTALLDIR@@/@@PACKAGE@@ /usr/bin/",
                        1,
                    ),
                ],
                remove: vec![
                    re(&format!(r"(?m)^# Extra Thorium stuff{EOL}")),
                    re(&format!(
                        r"(?m)^/usr/(?:bin/pak|bin/thorium-shell|share/applications/thorium-shell\.desktop){EOL}"
                    )),
                ],
                forbid: vec![any_case(&["thorium", "/usr/bin/pak"])],
            },
        ),
    ]
});

const W: &str = "\"Warning: ";

/// Upstream overlay files are copied into the tree before the patch series runs, so a patch in the series cannot
/// change them reliably (some are stored with Windows line endings). Thoron's edits to them live here (ROADMAP
/// S.4): the flags that weaken security start with a plain warning. Also Thorium-named labels in pages the series
/// adds (ROADMAP B.3).
pub static OVERLAY_EDITS: LazyLock<Specs> = LazyLock::new(|| {
    vec![
        (
            "chrome/browser/thorium_flag_entries.h".into(),
            Spec {
                replace: vec![
                    r(
                        "\"Don't enforce the same-origin policy;",
                        format!(
                            "{W}every website can read data from every other website, including sites you are \
                             signed in to. Use only for testing, in a separate profile. Don't enforce the same-origin \
                             policy;"
                        ),
                        1,
                    ),
                    // the internal pages' own address is thoron:// (P5.89; the scheme itself is in the alias patch)
                    r("\"Use thorium:// for internal URLs\"", "\"Use thoron:// for internal URLs\"", 1),
                    r(
                        "internal browser URLs using the thorium:// alias. \"",
                        "internal browser URLs using the thoron:// alias. \"",
                        1,
                    ),
                    r(
                        "\"The canonical internal scheme remains chrome://, and both schemes are \"",
                        "\"The canonical internal scheme remains chrome://; it and the older alias are also \"",
                        1,
                    ),
                    r(
                        "\"By default, file:// URIs cannot read other file:// URIs.",
                        format!(
                            "{W}any local HTML file you open can read your other local files. By default, file:// \
                             URIs cannot read other file:// URIs."
                        ),
                        1,
                    ),
                    r(
                        "\"Disable encryption of cookies, passwords, and settings",
                        format!(
                            "{W}saved passwords and cookies are stored unencrypted, readable by anyone who can copy \
                             the profile folder. Disable encryption of cookies, passwords, and settings"
                        ),
                        1,
                    ),
                    r(
                        "\"Allows downloading files from mixed origin/cross origin schemes.\"",
                        format!(
                            "{W}downloads over plain HTTP can be replaced by an attacker on the network. Allows \
                             downloading files from mixed origin/cross origin schemes.\""
                        ),
                        1,
                    ),
                    r(
                        "\"Choose the password store backend, instead of using",
                        format!(
                            "{W}the Basic backend stores passwords without the system keyring's protection. Choose \
                             the password store backend, instead of using"
                        ),
                        1,
                    ),
                    // extensions from any website (docs/security/UPSTREAM_AUDIT_M158.md, section 5): the Android
                    // sentence and "signatures, prompts and policies still apply" go, the warning says what is left
                    r(
                        "\"Allows downloaded CRX files to be installed when developer mode is enabled on the extensions \
                         page. CRX signatures, permission prompts, and extension policies still apply. Android also \
                         requires experimental extension support. Only enable this for sources you trust.\"",
                        format!(
                            "{W}with this on and developer mode enabled, any website can offer you an extension that \
                             the Chrome Web Store has not checked. Only the permission prompt stands before the \
                             install, and the file's signature does not show who made it. Allows downloaded CRX \
                             files to be installed when developer mode is enabled on the extensions page. Only \
                             enable this for sources you trust.\""
                        ),
                        1,
                    ),
                    r("Enabled for Thorium Portable.", "Used by portable installs.", 2),
                    // the browser's name in the flag texts (ROADMAP B.3)
                    r("\"Enables Thorium to automatically", "\"Enables Thoron to automatically", 1),
                    r("\"Allows Thorium to use the detected", "\"Allows Thoron to use the detected", 1),
                    r(
                        "strokes. Thorium enables them by default",
                        "strokes. Thoron enables them by default",
                        1,
                    ),
                    r("\"Thorium Rectangular Tabs UI\"", "\"Rectangular Tabs UI\"", 1),
                    r(
                        "\"Disable Thorium Secure DNS Fallback\"",
                        "\"Disable Thoron Secure DNS Fallback\"",
                        1,
                    ),
                    r("\"Disables Thorium's fallback", "\"Disables Thoron's fallback", 1),
                    r("\"Controls whether Thorium allows", "\"Controls whether Thoron allows", 1),
                    r("for all Thorium instances.", "for all Thoron instances.", 1),
                    r(". Thorium flag", ". Thoron flag", 4),
                    r("\"Inform Thorium's GPU process", "\"Inform Thoron's GPU process", 1),
                    r("for pairing Thorium to devices", "for pairing Thoron to devices", 1),
                    r(
                        "\"When moving a Thorium user profile",
                        "\"When moving a Thoron user profile",
                        1,
                    ),
                    // the 2024 interface and the icon set are upstream's designs; in Thoron's flags they carry the
                    // browser's name like every other text (owner, 2026-12-17)
                    r("Thorium 2024", "Thoron 2024", 2),
                    r("\"Disable Thorium Custom Icons\"", "\"Disable Thoron Custom Icons\"", 1),
                    r("\"Thorium's custom icons", "\"Thoron's custom icons", 1),
                ],
                // a text that still names Thorium stops the run, so it is looked at (a name in code is no text)
                forbid: vec![plain(r"Thorium Portable"), Pattern::Find(thorium_in_flag_text)],
                ..Spec::default()
            },
        ),
        // chrome://version: Thoron's own design of the page (ks-version-page-design.patch) names Thoron itself and
        // links to Thoron's repository; Thorium's labels, tooltips and company link of the inherited page are gone
        // with it, so this only makes sure none comes back (the build variant file keeps its path)
        (
            "components/webui/version/resources/about_version.html".into(),
            Spec {
                forbid: vec![plain(r"THORIUM_VERSION"), plain(r"Thorium")],
                ..Spec::default()
            },
        ),
    ]
});

const MI: &str = "chrome/installer/mini_installer/";

/// Thorium's name where a person still reads it outside the string files (ROADMAP B.3). Texts and pictures only:
/// no registry key, folder or ID is renamed here. What is left of those, and why, is in
/// docs/build/IDENTITY_LEFT.md.
pub static SURFACE_EDITS: LazyLock<Specs> = LazyLock::new(|| {
    vec![
        // the installer asked "Do you want to install Thorium?" under the title "Thorium <version>"; the name is
        // only shown (dialog title, question, the message for an unsupported processor)
        (
            format!("{MI}mini_installer_version.h.template"),
            Spec {
                replace: vec![r("kProductName[] = L\"Thorium\";", "kProductName[] = L\"Thoron\";", 1)],
                forbid: vec![plain(r#"L"Thorium""#)],
                ..Spec::default()
            },
        ),
        // the installer's file properties named upstream's repository
        (
            format!("{MI}mini_installer_exe_version.rc.version"),
            Spec {
                replace: vec![r(
                    "VALUE \"Comments\", \"https://github.com/Alex313031/Thorium\"",
                    format!("VALUE \"Comments\", \"{GH}\""),
                    1,
                )],
                forbid: vec![any_case(&["thorium"])],
                ..Spec::default()
            },
        ),
        // chrome://flags: upstream's mark next to the title, and the tooltip of the version
        (
            "components/webui/flags/resources/app.html.ts".into(),
            Spec {
                replace: vec![
                    r(
                        "<img width=\"48\" height=\"48\" title=\"Hazard Icon\" alt=\"hazard.svg\" \
                         src=\"chrome://resources/images/hazard.svg\">",
                        "<img width=\"48\" height=\"48\" alt=\"\" src=\"chrome://theme/current-channel-logo@2x\">",
                        1,
                    ),
                    r("title=\"Thorium Version\"", "title=\"Thoron version\"", 1),
                ],
                forbid: vec![plain(r"Thorium"), plain(r"hazard")],
                ..Spec::default()
            },
        ),
        (
            "chrome/browser/flag_descriptions.h".into(),
            Spec {
                replace: vec![r(
                    "\"Thorium flag is enabled by default.\";",
                    "\"Thoron flag is enabled by default.\";",
                    1,
                )],
                forbid: vec![plain(r"Thorium")],
                ..Spec::default()
            },
        ),
        (
            "components/webui/chrome_urls/resources/app.html.ts".into(),
            Spec {
                replace: vec![
                    r("<h1>Thorium URLs</h1>", "<h1>Thoron URLs</h1>", 1),
                    r(
                        "<h2>List of Thorium chrome:// URLs</h2>",
                        "<h2>List of Thoron chrome:// URLs</h2>",
                        1,
                    ),
                ],
                forbid: vec![plain(r"Thorium")],
                ..Spec::default()
            },
        ),
        // the title of chrome://dino (the same constant sets it and recognises it)
        (
            "components/neterror/resources/dino_game/offline.ts".into(),
            Spec {
                replace: vec![r(
                    "ARCADE_MODE2_URL: string = 'Thorium Dino Game';",
                    "ARCADE_MODE2_URL: string = 'Thoron Dino Game';",
                    1,
                )],
                forbid: vec![plain(r"Thorium")],
                ..Spec::default()
            },
        ),
        // the first start opened upstream's website in a tab: Thoron opens no page of another project by itself
        (
            "chrome/browser/chrome_browser_main.cc".into(),
            Spec {
                remove: vec![re(&format!(
                    r#"(?m)^ *// Open Welcome page on first run\.{EOL} *browser_creator_->AddFirstRunTabs\(\{{GURL\("https://thorium\.rocks/welcome/"\)\}}\);{EOL}"#
                ))],
                forbid: vec![plain(r"thorium\.rocks"), plain(r"AddFirstRunTabs\(\{")],
                ..Spec::default()
            },
        ),
        // the address bar, tab search and copied addresses showed internal pages with the inherited alias. Off by
        // default now: they read chrome:// as in Chromium; an address typed with that alias still opens, and the
        // flag turns the display back on (as thoron://)
        (
            "chrome/common/chrome_features.cc".into(),
            rep(vec![r(
                "BASE_FEATURE(kThoriumInternalUrlSchemeBranding,\n             base::FEATURE_ENABLED_BY_DEFAULT);",
                "BASE_FEATURE(kThoriumInternalUrlSchemeBranding,\n             base::FEATURE_DISABLED_BY_DEFAULT);",
                1,
            )]),
        ),
        // chrome://credits began "Thorium is based on Chromium and is made available as source code here", linked
        // to upstream's repository. The browser is Thoron and its source is Thoron's; Thorium stays named and
        // linked
        (
            "tools/licenses/licenses.py".into(),
            rep(vec![
                r("'thorium_project': 'Thorium',", "'thorium_project': 'Thoron',", 1),
                r(
                    "'thorium_link': 'https://github.com/Alex313031/thorium',",
                    format!("'thorium_link': '{GH}',"),
                    1,
                ),
            ]),
        ),
        (
            "components/webui/about/resources/about_credits_reciprocal.tmpl".into(),
            rep(vec![
                r(
                    "{{thorium_project}} is based on {{opensource_project}} and",
                    "{{thorium_project}} is based on Thorium and {{opensource_project}} and",
                    1,
                ),
                r(
                    "<a href=\"{{thorium_link}}\">here</a>. Chromium source code",
                    "<a href=\"{{thorium_link}}\">here</a>. Thorium source code is available \
                     <a href=\"https://github.com/Alex313031/thorium\">here</a>. Chromium source code",
                    1,
                ),
            ]),
        ),
        // the policy templates (what an administrator reads in Windows' policy editor and in the list of policies):
        // the product's name and the name of its group. The registry key, the namespace and the paths in the same
        // file are names settings are found by: not renamed here (docs/build/IDENTITY_LEFT.md)
        (
            "components/policy/tools/template_writers/writer_configuration.py".into(),
            rep(vec![
                r("'app_name': 'Thorium',", "'app_name': 'Thoron',", 1),
                r("'frame_name': 'Thorium Frame',", "'frame_name': 'Thoron Frame',", 1),
                // the other products the templates name: Google's operating system and Thoron's WebView (P5.89)
                r("'os_name': 'ThoriumOS',", "'os_name': 'ChromeOS',", 1),
                r(
                    "'webview_name': 'Thorium WebView',",
                    "'webview_name': 'Thoron WebView',",
                    1,
                ),
                r("'chromium_os': 'ThoriumOS',", "'chromium_os': 'ChromeOS',", 1),
                r(
                    "'chromium_os_recommended': 'ThoriumOS - {doc_recommended}',",
                    "'chromium_os_recommended': 'ChromeOS - {doc_recommended}',",
                    1,
                ),
                r("'chromium': 'Thorium',", "'chromium': 'Thoron',", 1),
                r(
                    "'chromium_recommended': 'Thorium - {doc_recommended}',",
                    "'chromium_recommended': 'Thoron - {doc_recommended}',",
                    1,
                ),
            ]),
        ),
        // log files: next to the profile (with --enable-logging) and the installer's, in the temporary folder
        (
            "chrome/common/logging_chrome.cc".into(),
            rep(vec![r(
                "FILE_PATH_LITERAL(\"thorium_debug.log\")",
                "FILE_PATH_LITERAL(\"thoron_debug.log\")",
                1,
            )]),
        ),
        (
            "chrome/installer/util/logging_installer.cc".into(),
            rep(vec![r(
                "FILE_PATH_LITERAL(\"thorium_installer.log\")",
                "FILE_PATH_LITERAL(\"thoron_installer.log\")",
                1,
            )]),
        ),
    ]
});

fn dynamic_guid(old: &str, new: &str) -> String {
    format!(
        "\n  # Thoron (P2.19): its own interface ID, so a system-level Thoron and Thorium share no COM\n\
         \x20 # registration; the checked-in MIDL output keeps upstream's, which MIDL replaces at build time.\n\
         \x20 # The installer registers the Ole Automation marshaler and the type library for it, never the\n\
         \x20 # custom proxy/stub, which MIDL does not regenerate for a dynamic interface ID: so that is left\n\
         \x20 # out of the comparison (midl.py, ignore_proxy_stub).\n\
         \x20 dynamic_guids = \"ignore_proxy_stub,PLACEHOLDER-GUID-{old}={new}\"\n}}"
    )
}

/// P2.19: Thoron's own COM interface IDs through MIDL's dynamic GUIDs (build/toolchain/win/midl.gni). With
/// dynamic GUIDs MIDL compiles the IDL made in gen/, and the files it writes name that path in their first
/// comment; the checked-in output must say the same for MIDL's comparison to hold. Only that comment changes (the
/// type library is byte for byte the same).
pub static COM_EDITS: LazyLock<Specs> = LazyLock::new(|| {
    let ids = crate::thoron_id;
    let mut specs: Specs = vec![
        (
            "chrome/elevation_service/elevation_service_idl.idl".into(),
            rep(vec![r(
                format!("uuid({ELEVATOR_OLD})"),
                format!("uuid(PLACEHOLDER-GUID-{ELEVATOR_OLD})"),
                1,
            )]),
        ),
        (
            "chrome/elevation_service/BUILD.gn".into(),
            rep(vec![r(
                "  writes_tlb = true\n}",
                format!(
                    "  writes_tlb = true\n{}",
                    dynamic_guid(ELEVATOR_OLD, ids("elevator_iid"))
                ),
                1,
            )]),
        ),
        (
            "chrome/windows_services/elevated_tracing_service/tracing_service_idl.idl".into(),
            rep(vec![r(
                format!("uuid({TRACING_OLD})"),
                format!("uuid(PLACEHOLDER-GUID-{TRACING_OLD})"),
                1,
            )]),
        ),
        (
            "chrome/windows_services/elevated_tracing_service/BUILD.gn".into(),
            rep(vec![r(
                "  writes_tlb = true\n}",
                format!(
                    "  writes_tlb = true\n{}",
                    dynamic_guid(TRACING_OLD, ids("tracing_service_iid"))
                ),
                1,
            )]),
        ),
    ];
    for idl in [
        "chrome/elevation_service/elevation_service_idl",
        "chrome/windows_services/elevated_tracing_service/tracing_service_idl",
    ] {
        let (dir, name) = idl.rsplit_once('/').unwrap();
        for arch in ["x64", "x86", "arm64"] {
            for suffix in [".h", "_i.c", "_p.c"] {
                specs.push((
                    format!("third_party/win_build_output/midl/{dir}/{arch}/{name}{suffix}"),
                    rep(vec![r(
                        format!("Compiler settings for ../../{idl}.idl:"),
                        format!("Compiler settings for gen/{idl}.idl:"),
                        1,
                    )]),
                ));
            }
        }
    }
    specs
});

/// The EXE edit's own check: no `thorium.exe` may be left.
static EXE_LEFT: LazyLock<Vec<Pattern>> = LazyLock::new(|| vec![plain(r"thorium\.exe")]);

/// Apply one anchored rename spec to one file; idempotent; refuses, naming the file, on any surprise.
pub fn edit_names(rel: &str, text: &str, spec: &Spec, always_forbid: &[Pattern]) -> Result<String, IdentityError> {
    let mut problems = Vec::new();
    let mut text = text.to_string();
    for (old, new, count) in &spec.replace {
        let found = text.matches(old.as_str()).count() + text.matches(new.as_str()).count();
        // None: where the text is there, it is renamed
        if count.is_some_and(|count| found != count) {
            problems.push(format!(
                "{} found {found} times, expected {}",
                repr(old),
                count.unwrap()
            ));
        }
        text = text.replace(old.as_str(), new);
    }
    for pattern in &spec.remove {
        text = pattern.replace_all(&text, regex::NoExpand("")).into_owned();
    }
    for pattern in spec.forbid.iter().chain(always_forbid) {
        if let Some(hit) = pattern.search(&text) {
            problems.push(format!("left over after the edit: {}", repr(hit)));
        }
    }
    if !problems.is_empty() {
        return Err(IdentityError(format!("{rel}: {}", problems.join("; "))));
    }
    Ok(text)
}

/// Thoron's own COM interface IDs in one IDL or build file (ROADMAP P2.19).
pub fn edit_com_ids(rel: &str, text: &str) -> Result<String, IdentityError> {
    edit_names(rel, text, spec(&COM_EDITS, rel), &[])
}

/// Rename the Windows program file in one build file (ROADMAP P2.20).
pub fn edit_exe_names(rel: &str, text: &str) -> Result<String, IdentityError> {
    edit_names(rel, text, spec(&EXE_EDITS, rel), &EXE_LEFT)
}

/// Thoron's edits to one upstream overlay file (ROADMAP S.4).
pub fn edit_overlay(rel: &str, text: &str) -> Result<String, IdentityError> {
    edit_names(rel, text, spec(&OVERLAY_EDITS, rel), &[])
}

/// Thorium's name out of one file a person reads the result of (ROADMAP B.3).
pub fn edit_surface(rel: &str, text: &str) -> Result<String, IdentityError> {
    edit_names(rel, text, spec(&SURFACE_EDITS, rel), &[])
}

/// Rename the Linux program, package, desktop and profile names in one file (ROADMAP P2.4, P2.21).
pub fn edit_linux_names(rel: &str, text: &str) -> Result<String, IdentityError> {
    edit_names(rel, text, spec(&LINUX_EDITS, rel), &[])
}
