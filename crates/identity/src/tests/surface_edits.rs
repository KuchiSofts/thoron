// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The tests of `thoron-identity`: Thorium's name where a person still reads it outside the string files
//! (ROADMAP B.3).

use super::fixtures::*;
use super::*;
use crate::*;

const MI: &str = "chrome/installer/mini_installer/";
const VERSION_H: &str = "chrome/installer/mini_installer/mini_installer_version.h.template";
const VERSION_RC: &str = "chrome/installer/mini_installer/mini_installer_exe_version.rc.version";
const FLAGS_PAGE: &str = "components/webui/flags/resources/app.html.ts";
const FLAG_TEXTS: &str = "chrome/browser/flag_descriptions.h";
const URLS_PAGE: &str = "components/webui/chrome_urls/resources/app.html.ts";
const DINO: &str = "components/neterror/resources/dino_game/offline.ts";
const MAIN: &str = "chrome/browser/chrome_browser_main.cc";
const FEATURES: &str = "chrome/common/chrome_features.cc";
const LICENSES: &str = "tools/licenses/licenses.py";
const CREDITS: &str = "components/webui/about/resources/about_credits_reciprocal.tmpl";
const BROWSER_LOG: &str = "chrome/common/logging_chrome.cc";
const INSTALLER_LOG: &str = "chrome/installer/util/logging_installer.cc";
const POLICY: &str = "components/policy/tools/template_writers/writer_configuration.py";

fn edited(rel: &str) -> String {
    edit_surface(rel, fixture(&SURFACE_FIXTURES, rel)).unwrap()
}

mod installer_tests {
    use super::*;

    #[test]
    fn test_the_dialogs_name_thoron() {
        let out = edited(VERSION_H);
        assert!(out.contains("kProductName[] = L\"Thoron\";"));
        // the version text is not touched
        assert!(out.contains("@MAJOR@.@MINOR@.@BUILD@.@PATCH@"));
    }

    #[test]
    fn test_file_properties_link_to_thorons_repository() {
        let out = edited(VERSION_RC);
        assert!(out.contains("VALUE \"Comments\", \"https://github.com/KuchiSofts/thoron\""));
        assert!(!out.contains("Alex313031"));
    }

    #[test]
    fn test_no_registry_key_is_renamed() {
        // what an installed copy is found by stays as it is until a migration exists (docs/build/IDENTITY_LEFT.md)
        for table in [&*SURFACE_EDITS, &*OVERLAY_EDITS] {
            for (rel, spec) in table {
                for (old, new, _) in &spec.replace {
                    assert!(!format!("{old}{new}").contains("Software\\"), "{rel}");
                    assert!(!format!("{old}{new}").contains("Uninstall"), "{rel}");
                }
            }
        }
        let rel = "chrome/installer/launcher_support/chrome_launcher_support.cc";
        for (old, _, _) in &spec(&EXE_EDITS, rel).replace {
            // only the program file name
            assert!(old.contains(".exe"), "{rel}");
        }
        // the mini installer: the program file name, and the keys Thoron's setup program writes (ROADMAP
        // P3.28); nothing else is a key
        let rel = format!("{MI}mini_installer_constants.cc");
        for (old, new, _) in &spec(&EXE_EDITS, &rel).replace {
            // the key names: only the last part of the path changes, to Thoron's
            let key = old.starts_with('\\') && new == r#"\\Thoron""#;
            assert!(old.contains(".exe") || key, "{old}");
        }
    }

    #[test]
    fn test_the_mini_installer_reads_thorons_own_keys() {
        let rel = format!("{MI}mini_installer_constants.cc");
        let out = edit_exe_names(&rel, fixture(&EXE_FIXTURES, &rel)).unwrap();
        assert!(out.contains(r#"kClientsKeyBase[] = L"Software\\Thoron";"#));
        assert!(out.contains(r#"kClientStateKeyBase[] = L"Software\\Thoron";"#));
        assert!(out.contains(r#"kCleanupRegistryKey[] = L"Software\\Thoron";"#));
        assert!(out.contains(r#"CurrentVersion\\Uninstall\\Thoron";"#));
        assert!(out.contains("written by Thoron's setup.exe"));
        // Google's keys, used only in a Google Chrome build, are left as they are
        assert!(out.contains(r#"L"Software\\Google\\Update\\Clients\\";"#));
        // every name the fixture had of upstream's is now Thoron's: 4 keys and the comment (the program is
        // `thoron.exe`)
        assert_eq!(out.matches("Thoron").count(), 5);
        assert!(out.contains("L\"thoron.exe\""));
    }
}

mod page_tests {
    use super::*;

    #[test]
    fn test_flags_page_shows_thorons_logo_and_name() {
        let out = edited(FLAGS_PAGE);
        assert!(
            out.contains("<img width=\"48\" height=\"48\" alt=\"\" src=\"chrome://theme/current-channel-logo@2x\">")
        );
        assert!(out.contains("title=\"Thoron version\""));
        assert!(!out.contains("hazard"));
        assert!(!out.contains("Thorium"));
    }

    #[test]
    fn test_flag_text() {
        assert!(edited(FLAG_TEXTS).contains("\"Thoron flag is enabled by default.\";"));
    }

    #[test]
    fn test_urls_page() {
        let out = edited(URLS_PAGE);
        assert!(out.contains("<h1>Thoron URLs</h1>"));
        assert!(out.contains("<h2>List of Thoron chrome:// URLs</h2>"));
    }

    #[test]
    fn test_dino_page_title() {
        let out = edited(DINO);
        assert!(out.contains("ARCADE_MODE2_URL: string = 'Thoron Dino Game';"));
        // a name in code stays
        assert!(out.contains("THORIUM_DINO_FAVICON_16"));
    }

    #[test]
    fn test_credits_page_names_thoron_and_keeps_thorium() {
        let out = edited(CREDITS);
        assert!(
            out.contains("{{thorium_project}} is based on Thorium and {{opensource_project}} and is made available")
        );
        assert!(out.contains(
            "<a href=\"{{thorium_link}}\">here</a>. Thorium source code is available \
             <a href=\"https://github.com/Alex313031/thorium\">here</a>. Chromium source code is available"
        ));
        let values = edited(LICENSES);
        assert!(values.contains("'thorium_project': 'Thoron',"));
        assert!(values.contains("'thorium_link': 'https://github.com/KuchiSofts/thoron',"));
    }
}

mod policy_template_tests {
    use super::*;

    #[test]
    fn test_the_product_and_its_group_are_thoron() {
        let out = edited(POLICY);
        assert!(out.contains("        'app_name': 'Thoron',\n"));
        assert!(out.contains("        'frame_name': 'Thoron Frame',\n"));
        assert!(out.contains("                    'chromium': 'Thoron',\n"));
        assert!(out.contains("                    'chromium_recommended': 'Thoron - {doc_recommended}',\n"));
        // the rest of the file is as it was
        assert_eq!(
            out.replace("ChromeOS", "ThoriumOS").replace("Thoron", "Thorium"),
            fixture(&SURFACE_FIXTURES, POLICY)
        );
    }
}

mod behaviour_tests {
    use super::*;

    #[test]
    fn test_first_start_opens_no_page_of_another_project() {
        let out = edited(MAIN);
        assert!(!out.contains("thorium.rocks"));
        assert!(!out.contains("Welcome"));
        // Chromium's own line
        assert!(out.contains("      browser_creator_->AddFirstRunTabs(master_prefs_->new_tabs);\n"));
        assert_eq!(
            out.matches('\n').count(),
            fixture(&SURFACE_FIXTURES, MAIN).matches('\n').count() - 2
        );
    }

    #[test]
    fn test_first_start_with_windows_line_endings() {
        let out = edit_surface(MAIN, &fixture(&SURFACE_FIXTURES, MAIN).replace('\n', "\r\n")).unwrap();
        assert!(!out.contains("thorium.rocks"));
        assert!(!out.replace("\r\n", "").contains('\n'));
    }

    #[test]
    fn test_another_hard_coded_first_start_page_raises() {
        let moved =
            fixture(&SURFACE_FIXTURES, MAIN).replace("https://thorium.rocks/welcome/", "https://example.org/hello/");
        assert_refused(edit_surface(MAIN, &moved), "chrome_browser_main.cc");
    }

    #[test]
    fn test_internal_pages_are_not_shown_as_thorium_addresses() {
        let out = edited(FEATURES);
        assert!(out.contains(
            "BASE_FEATURE(kThoriumInternalUrlSchemeBranding,\n             base::FEATURE_DISABLED_BY_DEFAULT);"
        ));
        assert!(out.contains("BASE_FEATURE(kTreatUnsafeDownloadsAsActive, base::FEATURE_ENABLED_BY_DEFAULT);"));
    }

    #[test]
    fn test_log_files() {
        assert!(edited(BROWSER_LOG).contains("FILE_PATH_LITERAL(\"thoron_debug.log\")"));
        let out = edited(INSTALLER_LOG);
        assert!(out.contains("FILE_PATH_LITERAL(\"thoron_installer.log\")"));
        // the other branding's line stays
        assert!(out.contains("FILE_PATH_LITERAL(\"chrome_installer.log\")"));
    }
}

mod every_file_tests {
    use super::*;

    #[test]
    fn test_every_file_has_a_fixture() {
        assert_eq!(edited_names(&SURFACE_EDITS), names(&SURFACE_FIXTURES));
    }

    #[test]
    fn test_idempotent() {
        for (rel, text) in SURFACE_FIXTURES {
            let once = edited(rel);
            assert_ne!(once, text, "{rel}");
            assert_eq!(edit_surface(rel, &once).unwrap(), once, "{rel}");
        }
    }

    #[test]
    fn test_changed_upstream_text_raises_and_names_the_file() {
        for (rel, text) in SURFACE_FIXTURES {
            if rel == MAIN {
                // a removal: see behaviour_tests
                continue;
            }
            let changed = text
                .replace("Thorium", "Thorium Browser")
                .replace("thorium", "thorium2")
                .replace("FEATURE_ENABLED_BY_DEFAULT);\n", "FEATURE_ENABLED_BY_DEFAULT\n);\n");
            let name = rel.rsplit('/').next().unwrap();
            assert_refused(edit_surface(rel, &changed), name);
        }
    }
}

mod policy_product_tests {
    use super::*;

    #[test]
    fn test_the_templates_name_chromeos_and_thorons_webview() {
        let out = edited(POLICY);
        assert!(out.contains("'os_name': 'ChromeOS',"));
        assert!(out.contains("'webview_name': 'Thoron WebView',"));
        assert!(out.contains("'chromium_os': 'ChromeOS',"));
        assert!(out.contains("'chromium_os_recommended': 'ChromeOS - {doc_recommended}',"));
        assert_eq!(out.matches("ChromeOS").count(), 3);
    }
}
