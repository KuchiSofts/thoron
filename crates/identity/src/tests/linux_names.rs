// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! tools/build/tests/test_thoron_linux_names.py: Linux program, package and profile names (ROADMAP P2.4, P2.21).

use super::fixtures::*;
use super::*;
use crate::pytext::ignore_case;
use crate::*;

const L: &str = "chrome/installer/linux/";
/// Also renamed for Windows (EXE_EDITS).
const SHARED: [&str; 2] = ["chrome/BUILD.gn", "chrome/common/chrome_constants.cc"];

fn file(rel: &str) -> String {
    if SHARED.contains(&rel) {
        return edit_exe_names(rel, fixture(&EXE_FIXTURES, rel)).unwrap();
    }
    fixture(&LINUX_FIXTURES, rel).to_string()
}

fn edited() -> Vec<(String, String)> {
    keys(&LINUX_EDITS)
        .into_iter()
        .map(|rel| (rel.to_string(), edit_linux_names(rel, &file(rel)).unwrap()))
        .collect()
}

fn get(out: &[(String, String)], rel: &str) -> String {
    out.iter()
        .find(|(name, _)| name == rel)
        .map(|(_, text)| text.clone())
        .unwrap()
}

fn l(rel: &str) -> String {
    format!("{L}{rel}")
}

/// `re.search(r"(?i)thorium(?!_releases|_package|_extras)", text)`
fn names_thorium(text: &str) -> bool {
    let name = Regex::new(&ignore_case("thorium")).unwrap();
    let allowed = Regex::new(&format!(
        "^(?:{}|{}|{})",
        ignore_case("_releases"),
        ignore_case("_package"),
        ignore_case("_extras")
    ))
    .unwrap();
    let found = name.find_iter(text).any(|m| !allowed.is_match(&text[m.end()..]));
    found
}

/// `re.search(r'"pak"|/pak"|\bpak_link\b', text)`, `\b` as Python reads it.
fn names_pak(text: &str) -> bool {
    text.contains("\"pak\"")
        || text.contains("/pak\"")
        || text.match_indices("pak_link").any(|(at, _)| {
            boundary(text[..at].chars().next_back(), Some('p'))
                && boundary(Some('k'), text[at + "pak_link".len()..].chars().next())
        })
}

mod linux_name_tests {
    use super::*;

    #[test]
    fn test_every_file_is_covered() {
        let mut expected = names(&LINUX_FIXTURES);
        expected.extend(SHARED.iter().map(|s| s.to_string()));
        expected.sort();
        assert_eq!(edited_names(&LINUX_EDITS), expected);
    }

    #[test]
    fn test_program_package_and_desktop_names() {
        let out = edited();
        assert!(get(&out, "chrome/BUILD.gn").contains("_chrome_output_name = \"thoron\""));
        assert!(get(&out, "chrome/BUILD.gn").contains("binary = \"$root_out_dir/thoron\""));
        assert_eq!(
            get(&out, "chrome/common/chrome_constants.cc")
                .matches("FPL(\"thoron\")")
                .count(),
            6
        );
        let info = get(&out, &l("common/chromium-browser.info"));
        for line in [
            "PACKAGE=\"thoron-browser\"",
            "PROGNAME=thoron",
            "INSTALLDIR=/opt/kuchisofts/thoron",
            "MENUNAME=\"Thoron\"",
            "RDN=\"org.kuchisofts.Thoron\"",
            "BUGTRACKERURL=\"https://github.com/KuchiSofts/thoron/issues\"",
        ] {
            assert!(info.contains(&format!("{line}\n")), "{line}");
        }
        assert!(get(&out, &l("BUILD.gn")).contains("package = \"thoron-browser\""));
        assert!(get(&out, "chrome/browser/shell_integration_linux.cc").contains("return \"thoron-browser\";"));
        assert!(get(&out, "chrome/common/channel_info_posix.cc").contains("return \"thoron-browser.desktop\";"));
        assert!(
            get(&out, "base/version_info/nix/version_extra_utils.cc").contains("kAppName = \"org.kuchisofts.Thoron\"")
        );
        assert!(get(&out, &l("common/desktop.template")).contains("StartupWMClass=thoron-browser\n"));
        assert!(get(&out, &l("common/wrapper")).contains("CHROME_DESKTOP=\"thoron-browser.desktop\""));
        assert!(get(&out, &l("rpm/thorium.spec.template")).contains("ln -sf @@INSTALLDIR@@/@@PACKAGE@@ /usr/bin/"));
    }

    #[test]
    fn test_own_profile_folder_and_upstream_profile_untouched() {
        let out = edited();
        assert!(get(&out, "chrome/common/chrome_paths_linux.cc").contains("data_dir_basename = \"thoron\""));
        let wrapper = get(&out, &l("common/wrapper"));
        assert_eq!(wrapper.matches("\"$XDG_CONFIG_HOME/thoron\"").count(), 2);
        assert!(wrapper.contains("$XDG_CONFIG_HOME/thoron/thoron-flags.conf"));
        // never cleans Thorium's crash reports
        assert!(wrapper.contains("$HOME/.config/thoron/Crash Reports"));
        let man = get(&out, "chrome/app/resources/manpage.1.in");
        assert!(man.contains(".I $HOME/.config/thoron\n"));
        assert!(man.contains(".I $HOME/.cache/thoron\n"));
    }

    #[test]
    fn test_coexists_with_upstream_thorium() {
        let out = edited();
        let control = get(&out, &l("debian/control.template"));
        // never conflicts with or replaces a Thorium package
        assert!(!control.contains("thorium"));
        assert!(control.contains("Replaces: thoron-browser-unstable\n"));
        let installed = get(&out, &l("rpm/thorium.spec.template")) + &get(&out, &l("common/installer.py"));
        // upstream installs the same path
        assert!(!installed.contains("/usr/bin/pak"));
    }

    #[test]
    fn test_test_shell_and_prebuilt_pak_are_not_packaged() {
        let out = edited();
        for rel in [
            l("BUILD.gn"),
            l("common/installer.py"),
            l("common/desktop.template"),
            l("rpm/thorium.spec.template"),
        ] {
            assert!(
                !search(
                    r"thorium_shell|thorium-shell|content[_-]shell|shell_resources",
                    &get(&out, &rel)
                ),
                "{rel}"
            );
        }
        assert!(!names_pak(&get(&out, &l("common/installer.py"))));
        assert!(!get(&out, &l("BUILD.gn")).contains("//content/shell"));
        assert!(get(&out, &l("common/desktop.template"))
            .contains("Actions=new-window;new-private-window;temp-profile;safe-mode;dark-mode;\n"));
        assert!(get(&out, &l("BUILD.gn")).contains("\"//chrome/test/chromedriver:chromedriver_server\""));
        assert!(get(&out, &l("common/installer.py")).contains("install_dir / \"chromedriver\""));
        assert!(get(&out, &l("common/installer.py")).contains("\"thoron.svg\""));
    }

    #[test]
    fn test_keyring_entry_is_not_renamed() {
        // Thorium stores the Linux password key as "Chromium Safe Storage"; keeping it keeps copied passwords
        // readable. No edit may touch os_crypt.
        assert!(keys(&LINUX_EDITS).iter().all(|rel| !rel.contains("os_crypt")));
    }

    #[test]
    fn test_credits_kept_and_owner_details_not_added() {
        let out = edited();
        let info = get(&out, &l("common/chromium-browser.info"));
        assert!(info.contains("Copyright 2026 The Chromium Authors and Alex313031"));
        assert!(info.contains("DEVELOPER_NAME=\"The Chromium Authors, Alex313031 and KuchiSofts\""));
        let shortdesc = Regex::new(r#"SHORTDESC="[^"]*""#).unwrap().find(&info).unwrap();
        assert!(shortdesc.as_str().contains("Alex313031"));
        assert!(info.contains("MAINTMAIL=\"KuchiSofts@users.noreply.github.com\""));
        assert!(!info.contains("alex313031@gmail.com"));
        let man = get(&out, "chrome/app/resources/manpage.1.in");
        assert!(man.split(".SH AUTHOR").nth(1).unwrap().contains("Alex313031"));
        assert!(
            get(&out, &l("common/appdata.xml.template")).contains("Copyright 2026 The Chromium Authors and Alex313031")
        );
    }

    #[test]
    fn test_nothing_installed_is_named_after_thorium() {
        for (rel, text) in edited() {
            if rel.starts_with("chrome/installer/linux/common/")
                || rel.ends_with("control.template")
                || rel.ends_with(".info")
            {
                let lines: Vec<&str> = splitlines(&text, false)
                    .into_iter()
                    .filter(|l| !l.contains("Alex313031") && !l.contains("on Thorium"))
                    .collect();
                assert!(!names_thorium(&lines.join("\n")), "{rel}");
            }
        }
    }

    #[test]
    fn test_idempotent() {
        for rel in keys(&LINUX_EDITS) {
            let once = edit_linux_names(rel, &file(rel)).unwrap();
            assert_eq!(edit_linux_names(rel, &once).unwrap(), once, "{rel}");
        }
    }

    #[test]
    fn test_crlf_files_keep_their_line_endings() {
        let rel = l("common/installer.py");
        let out = edit_linux_names(&rel, &fixture(&LINUX_FIXTURES, &rel).replace('\n', "\r\n")).unwrap();
        assert!(!out.contains("thorium_shell"));
        assert!(!out.replace("\r\n", "").contains('\n'));
    }

    #[test]
    fn test_the_profile_wrapper_of_a_linux_tree_is_renamed_too() {
        // a Linux tree has other/thor_ver_linux/wrapper-<profile>, with Chromium's older comment, not the
        // packaging patch's "Prefer Thorium's bundled libraries."
        let rel = l("common/wrapper");
        let profile = fixture(&LINUX_FIXTURES, &rel).replace(
            "# Prefer Thorium's bundled libraries.\n",
            "# Always use our versions of ffmpeg libs.\n",
        );
        let out = edit_linux_names(&rel, &profile).unwrap();
        assert!(!out.to_lowercase().contains("thorium"));
        assert!(out.contains("# Always use our versions of ffmpeg libs."));
        assert!(edit_linux_names(&rel, fixture(&LINUX_FIXTURES, &rel))
            .unwrap()
            .contains("# Prefer Thoron's bundled libraries."));
    }

    #[test]
    fn test_missing_anchor_raises_and_names_the_file() {
        let rel = "chrome/common/chrome_paths_linux.cc";
        let text = fixture(&LINUX_FIXTURES, rel).replace("\"thorium\"", "\"other\"");
        assert_refused(edit_linux_names(rel, &text), "chrome_paths_linux.cc");
    }

    #[test]
    fn test_unexpected_leftover_raises() {
        let rel = l("common/installer.py");
        let text = format!("{}            \"thorium-shell2\",\n", fixture(&LINUX_FIXTURES, &rel));
        assert_refused(edit_linux_names(&rel, &text), "installer.py");
    }
}
