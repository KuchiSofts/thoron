// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The tests of `thoron-identity`: edits to upstream overlay files, which the patch series cannot change
//! (ROADMAP S.4, B.3).

use super::fixtures::*;
use super::*;
use crate::*;

const FLAGS: &str = "chrome/browser/thorium_flag_entries.h";
const VERSION_HTML: &str = "components/webui/version/resources/about_version.html";

mod overlay_edit_tests {
    use super::*;

    #[test]
    fn test_risky_flags_start_with_a_warning() {
        let out = edit_overlay(FLAGS, FLAG_ENTRIES).unwrap();
        assert_eq!(out.matches("\"Warning: ").count(), 6);
        assert!(out.contains("every website can read data from every other website"));
        assert!(out.contains("stored unencrypted"));
        assert!(!out.contains("Thorium Portable"));
        // the original text stays
        assert!(out.contains("Don't enforce the same-origin policy"));
    }

    #[test]
    fn test_the_internal_address_flag_names_thoron_and_keeps_its_saved_name() {
        let out = edit_overlay(FLAGS, FLAG_ENTRIES).unwrap();
        assert!(out.contains("\"Use thoron:// for internal URLs\""));
        assert!(out.contains("internal browser URLs using the thoron:// alias. \""));
        assert!(out.contains("\"The canonical internal scheme remains chrome://; it and the older alias are also \""));
        assert_eq!(out.matches("thoron://").count(), 2);
    }

    #[test]
    fn test_extensions_from_other_sites_carry_a_warning() {
        let out = edit_overlay(FLAGS, FLAG_ENTRIES).unwrap();
        let line = out
            .split("\r\n")
            .find(|l| l.contains("Allows downloaded CRX files"))
            .unwrap();
        assert!(line.starts_with("     \"Warning: with this on and developer mode enabled, any website can offer"));
        assert!(line.contains("Only the permission prompt stands before the install"));
        assert!(line.contains("signature does not show who made it"));
        assert!(line.ends_with("Only enable this for sources you trust.\","));
        // does not apply to Thoron
        assert!(!line.contains("Android"));
        // read as more than it is
        assert!(!line.contains("still apply"));
        // the flag itself stays, off by default
        assert!(out.contains("\"Allow Third-Party Extension Downloads\","));
    }

    #[test]
    fn test_a_reworded_extension_flag_raises() {
        assert_refused(
            edit_overlay(
                FLAGS,
                &FLAG_ENTRIES.replace("Only enable this for sources you trust", "Be careful"),
            ),
            "Allows downloaded CRX files",
        );
    }

    #[test]
    fn test_flag_texts_name_thoron() {
        let out = edit_overlay(FLAGS, FLAG_ENTRIES).unwrap();
        assert_eq!(out.matches(". Thoron flag").count(), 4);
        assert!(out.contains("\"Rectangular Tabs UI\","));
        assert!(out.contains("Disables Thoron's fallback"));
        assert!(out.contains("for pairing Thoron to devices"));
        // upstream's interface design and its icon set carry the browser's name too
        assert!(out.contains(" instead of the default Thoron 2024 UI theme behavior.\",\r\n"));
        assert!(out.contains("     \"Enable Experimental Thoron 2024 (Th24) UI\",\r\n"));
        assert!(out.contains("     \"Disable Thoron Custom Icons\",\r\n"));
        assert!(out.contains("     \"Thoron's custom icons throughout the browser UI.\",\r\n"));
        // what is left is a name in code
        let left: std::collections::BTreeSet<&str> = Regex::new(r#"Thorium[^"]{0,20}"#)
            .unwrap()
            .find_iter(&out)
            .map(|m| m.as_str())
            .collect();
        assert_eq!(left.into_iter().collect::<Vec<_>>(), ["Thorium2024)},\r\n     "]);
    }

    #[test]
    fn test_the_names_saved_choices_are_kept_under_stay() {
        let out = edit_overlay(FLAGS, FLAG_ENTRIES).unwrap();
        for name in ["thorium-2024", "disable-thorium-icons", "disable-thorium-dns-config"] {
            assert!(out.contains(&format!("    {{\"{name}\",\r\n")), "{name}");
        }
    }

    #[test]
    fn test_a_new_flag_text_that_names_thorium_raises() {
        // also one that names upstream's designs: no text is let through any more
        for text in ["Thorium Turbo Mode", "Use Thorium's custom icons"] {
            assert_refused(
                edit_overlay(FLAGS, &format!("{FLAG_ENTRIES}     \"{text}\",\r\n")),
                "left over after the edit: 'Thorium'",
            );
        }
    }

    #[test]
    fn test_idempotent_and_keeps_windows_line_endings() {
        let once = edit_overlay(FLAGS, FLAG_ENTRIES).unwrap();
        assert_eq!(edit_overlay(FLAGS, &once).unwrap(), once);
        assert!(!once.replace("\r\n", "").contains('\n'));
    }

    #[test]
    fn test_changed_upstream_text_raises() {
        assert_refused(
            edit_overlay(
                FLAGS,
                &FLAG_ENTRIES.replace("Allows downloading files", "Allows downloads"),
            ),
            "thorium_flag_entries.h",
        );
    }

    #[test]
    fn test_apply_covers_the_overlay_file() {
        assert!(keys(&OVERLAY_EDITS).contains(&FLAGS));
    }
}

mod version_page_tests {
    use super::*;

    #[test]
    fn test_thorons_page_is_left_as_it_is() {
        assert_eq!(edit_overlay(VERSION_HTML, VERSION_PAGE).unwrap(), VERSION_PAGE);
        // the build variant file keeps its path
        assert!(VERSION_PAGE.contains("chrome://resources/text/thorium_version.txt"));
    }

    #[test]
    fn test_thoriums_name_coming_back_raises() {
        for back in ["title=\"Thorium Banner\"", ">THORIUM_VERSION.txt</a>"] {
            assert_refused(
                edit_overlay(VERSION_HTML, &VERSION_PAGE.replace("title=\"Thoron\"", back)),
                "about_version.html",
            );
        }
    }
}

mod coverage_tests {
    use super::*;

    #[test]
    fn test_every_file_has_a_fixture() {
        let fixtures = [(FLAGS, FLAG_ENTRIES), (VERSION_HTML, VERSION_PAGE)];
        assert_eq!(edited_names(&OVERLAY_EDITS), names(&fixtures));
    }
}
