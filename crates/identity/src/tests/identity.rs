// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The tests of `thoron-identity`.

use super::fixtures::*;
use super::*;
use crate::*;

fn renamed(text: &str) -> String {
    rename_product(text, false).0
}

mod based_on_tests {
    use super::*;

    fn message(name: &str) -> String {
        BASED_ON_MESSAGE.replace("{}", name)
    }

    #[test]
    fn test_the_line_names_chromium_whatever_the_renaming_made_of_it() {
        for name in ["Thoron", "Thorium", "Chromium"] {
            assert_eq!(edit_based_on(&message(name)).unwrap(), message("Chromium"), "{name}");
        }
    }

    #[test]
    fn test_after_the_renaming_of_a_string_file_it_still_names_chromium() {
        let renamed = renamed(&(message("Thorium") + "<message>About Thorium</message>\n"));
        let fixed = edit_based_on(&renamed).unwrap();
        assert!(fixed.contains("Based on Chromium"));
        assert!(fixed.contains("About Thoron"));
    }

    #[test]
    fn test_a_file_without_the_message_is_left_alone_and_a_changed_one_stops() {
        assert_eq!(
            edit_based_on("<message>About Thoron</message>").unwrap(),
            "<message>About Thoron</message>"
        );
        assert!(edit_based_on(&message("Thoron").replace("Based on", "Built on")).is_err());
    }
}

mod disclaimer_tests {
    use super::*;

    fn message(body: &str) -> String {
        format!(
            "    <message name=\"IDS_SETTINGS_ABOUT_THORON_DISCLAIMER\" desc=\"About page: the product disclaimer, shown verbatim.\" translateable=\"false\">\n      {body}\n    </message>\n"
        )
    }

    #[test]
    fn test_the_renamed_disclaimer_names_chromium_again() {
        // upstream's string step renames every "Chromium", then this step renames
        let renamed = renamed(&message(&DISCLAIMER.replace("Chromium", "Thorium")));
        assert!(!renamed.contains("The Chromium Authors"), "{renamed}");
        let fixed = edit_disclaimer(&renamed).unwrap();
        assert_eq!(fixed, message(DISCLAIMER));
        assert!(fixed.contains("Chromium by The Chromium Authors"));
    }

    #[test]
    fn test_a_file_without_it_is_left_alone_and_a_moved_one_stops() {
        assert_eq!(
            edit_disclaimer("<message>About Thoron</message>").unwrap(),
            "<message>About Thoron</message>"
        );
        assert!(edit_disclaimer(&message("Some other text.")).is_err());
    }
}

mod os_message_tests {
    use super::*;

    const FILES: [&str; 2] = [GENERATED_PATH, PAGE_INFO_PATH];

    /// The file as upstream's string step leaves it.
    fn upstream(rel: &str) -> String {
        os_strings(rel, UPSTREAM_OS, UPSTREAM_OS)
    }

    /// The file as Thoron has it: the halves for ChromeOS Flex are still upstream's.
    fn thorons(rel: &str) -> String {
        os_strings(rel, UPSTREAM_OS, "ChromeOS")
    }

    #[test]
    fn test_the_messages_of_a_windows_or_linux_build_say_chromeos() {
        for (rel, messages) in FILES.into_iter().zip([8, 1]) {
            // the texts only, and only theirs: the Flex halves and the notes for translators are as they were
            assert_eq!(
                edit_os_messages(rel, &upstream(rel)).unwrap(),
                (thorons(rel), messages),
                "{rel}"
            );
        }
        // the sample is laid out as the file is: both halves of a message, the one for ChromeOS Flex first
        let sample = thorons(GENERATED_PATH);
        let at = |text: &str| sample.find(text).unwrap_or_else(|| panic!("no {text}"));
        let flex = at(&format!("    {UPSTREAM_OS} System Image Writer\n"));
        assert!(at("<if expr=\"reven\">") < flex && flex < at("<if expr=\"not reven\">"));
        assert!(at("<if expr=\"not reven\">") < at("    ChromeOS System Image Writer\n"));
        assert_eq!(sample.matches(&format!("desc=\"About {UPSTREAM_OS}.\"")).count(), 15);
    }

    #[test]
    fn test_idempotent() {
        for rel in FILES {
            assert_eq!(
                edit_os_messages(rel, &thorons(rel)).unwrap(),
                (thorons(rel), 0),
                "{rel}"
            );
        }
    }

    #[test]
    fn test_a_missing_or_reworded_message_stops_and_is_named() {
        let name = "IDS_PAGE_INFO_COOKIE_SYNC_DESCRIPTION";
        assert_refused(
            edit_os_messages(
                PAGE_INFO_PATH,
                &upstream(PAGE_INFO_PATH).replace(name, "IDS_PAGE_INFO_OTHER"),
            ),
            &format!(r"^components/page_info_strings\.grdp: messages not found exactly once: {name} \(0 matches\)$"),
        );
        assert_refused(
            edit_os_messages(
                GENERATED_PATH,
                &upstream(GENERATED_PATH).replace(" diagnostic tests", " checks"),
            ),
            r"once: IDS_EXTENSION_PROMPT_WARNING_CHROMEOS_DIAGNOSTICS \(0 matches\)$",
        );
    }

    #[test]
    fn test_the_half_for_chromeos_flex_is_never_taken_for_the_other() {
        // the message is left in its Flex half only, after a block for Windows and Linux that holds another one
        let name = "IDS_EXTENSION_PROMPT_WARNING_CHROMEOS_EVENTS";
        let text = upstream(GENERATED_PATH);
        let last = text.rfind(&format!("name=\"{name}\"")).unwrap();
        let flex_only = format!(
            "{}name=\"IDS_OTHER_EVENTS\"{}",
            &text[..last],
            &text[last + name.len() + 7..]
        );
        assert_eq!(flex_only.matches(name).count(), 1);
        assert_refused(
            edit_os_messages(GENERATED_PATH, &flex_only),
            &format!(r"once: {name} \(0 matches\)$"),
        );
        // no half for Windows and Linux at all: the seven messages the file holds twice are not found
        let no_half = text.replace("<if expr=\"not reven\">", "<if expr=\"is_chromeos\">");
        let refused = edit_os_messages(GENERATED_PATH, &no_half).unwrap_err().0;
        assert_eq!(refused.matches("(0 matches)").count(), 7, "{refused}");
        assert!(!refused.contains("ENTERPRISE_REMOTE_APPS"), "{refused}");
    }

    #[test]
    fn test_a_file_that_holds_none_of_the_messages_is_left_alone() {
        assert_eq!(
            edit_os_messages(CHROMIUM_STRINGS_PATH, ABOUT).unwrap(),
            (ABOUT.to_string(), 0)
        );
    }
}

mod persian_prompt_tests {
    use super::*;

    /// Two translations of the file; the second is the prompt, under `id`, which starts with `start`.
    fn translations_under(id: &str, start: &str) -> String {
        format!(
            "<translation id=\"1\">\u{200f}Thoron</translation>\n<translation \
             id=\"{id}\"{start}\u{645}\u{6cc}</translation>\n"
        )
    }

    /// The same, under the id a tree fresh from upstream's string step has.
    fn translations(start: &str) -> String {
        translations_under(PERSIAN_PROMPT_IDS[0], start)
    }

    #[test]
    fn test_the_prompt_starts_with_the_browser_s_name() {
        let (old, new) = PERSIAN_PROMPT;
        assert_eq!(edit_persian_prompt(&translations(old)).unwrap(), (translations(new), 1));
        // the mark that sets the line right to left is still first, and "device" went with the name
        assert!(translations(new).contains(&format!("id=\"{}\">\u{200f}Thoron \u{645}", PERSIAN_PROMPT_IDS[0])));
        // the same under the id the translation has once this tool has moved it: a second run changes nothing
        for id in PERSIAN_PROMPT_IDS {
            let (was, is) = (translations_under(id, old), translations_under(id, new));
            assert_eq!(edit_persian_prompt(&was).unwrap(), (is.clone(), 1), "{id}");
            assert_eq!(edit_persian_prompt(&is).unwrap(), (is.clone(), 0), "{id}");
        }
        assert_eq!(old.replace(&format!("{UPSTREAM_OS} device"), "Thoron"), new);
    }

    #[test]
    fn test_a_file_that_is_right_already_is_left_alone() {
        let right = translations(PERSIAN_PROMPT.1);
        assert_eq!(edit_persian_prompt(&right).unwrap(), (right.clone(), 0));
        // another translation that starts with upstream's words is another text: the edit is tied to the id
        let other = format!(
            "<translation id=\"3\"{}\u{645}</translation>\n{right}",
            PERSIAN_PROMPT.0
        );
        assert_eq!(edit_persian_prompt(&other).unwrap(), (other.clone(), 0));
    }

    #[test]
    fn test_a_prompt_that_is_gone_or_reworded_stops_the_run() {
        let gone = r"_fa\.xtb: translation \d+ or \d+ is there 0 time\(s\), 0 of them starting with .*; expected one, starting so$";
        let refused = r"_fa\.xtb: translation \d+ or \d+ is there 1 time\(s\), 0 of them starting with .*; expected one, starting so$";
        // the translation is not in the file
        assert_refused(
            edit_persian_prompt("<translation id=\"1\">\u{200f}Thoron</translation>\n"),
            gone,
        );
        // it is there and starts with other words: upstream changed it, and a person must look
        assert_refused(edit_persian_prompt(&translations(">\u{200f}Chromium ")), refused);
        // the same words inside the sentence are not its start
        let inside =
            translations(PERSIAN_PROMPT.1).replace("Thoron \u{645}", &format!("\u{645} {UPSTREAM_OS} device "));
        assert_refused(edit_persian_prompt(&inside), refused);
    }

    #[test]
    fn test_two_translations_that_start_so_stop_the_run() {
        assert_refused(
            edit_persian_prompt(&translations(PERSIAN_PROMPT.0).repeat(2)),
            r"_fa\.xtb: translation \d+ or \d+ is there 2 time\(s\), 2 of them starting with .*; expected one, starting so$",
        );
    }

    #[test]
    fn test_the_prompt_under_both_ids_stops_the_run_whatever_the_second_says() {
        let (old, new) = PERSIAN_PROMPT;
        let [first, second] = PERSIAN_PROMPT_IDS;
        // each with a known start
        assert_refused(
            edit_persian_prompt(&[translations_under(first, old), translations_under(second, new)].concat()),
            r"is there 2 time\(s\), 2 of them starting with .*; expected one, starting so$",
        );
        // one with a known start, the other with other words: the one a build would show is not the one edited
        for other in [">\u{200f}Chromium ", ">"] {
            assert_refused(
                edit_persian_prompt(&[translations_under(first, old), translations_under(second, other)].concat()),
                r"is there 2 time\(s\), 1 of them starting with .*; expected one, starting so$",
            );
        }
    }

    #[test]
    fn test_the_two_ids_are_those_of_the_english_message_under_each_name() {
        // GRIT makes a translation's id from its English message: a wrong digit in either id, or a message
        // upstream words anew, would refuse every tree, and nothing else would say why
        let id = |name: &str| {
            tclib::generate_message_id(
                &format!("{name} is trying to modify settings for filling payment methods."),
                "",
            )
        };
        assert_eq!([id(NAME), id("Thoron")], PERSIAN_PROMPT_IDS.map(String::from));
    }
}

mod rename_product_tests {
    use super::*;

    #[test]
    fn test_changes_the_product_name() {
        let cases = [
            ("About Thorium", "About Thoron"),
            (
                "<ph name=\"PRODUCT_NAME\">$1<ex>Thorium</ex></ph>",
                "<ph name=\"PRODUCT_NAME\">$1<ex>Thoron</ex></ph>",
            ),
            ("Thorium's settings", "Thoron's settings"),
            ("Relaunch Thorium.", "Relaunch Thoron."),
            ("(Thorium)", "(Thoron)"),
        ];
        for (before, after) in cases {
            assert_eq!(renamed(before), after, "{before}");
        }
    }

    #[test]
    fn test_leaves_urls_paths_identifiers_and_lowercase_alone() {
        for text in [
            "https://github.com/Alex313031/Thorium-Win",
            "github.com/Alex313031/thorium",
            "Thorium_Public_Bundle",
            "THORIUM_DEBUG",
            "thorium_flag_entries.h",
            "org.chromium.Thorium",
            "Thorium.app",
            "ThoriumHTM",
            "Thorium/User Data",
            "%LOCALAPPDATA%\\Thorium\\",
        ] {
            assert_eq!(rename_product(text, false), (text.to_string(), 0), "{text}");
        }
    }

    #[test]
    fn test_idempotent() {
        let (once, n1) = rename_product("Thorium and Thorium", false);
        let (twice, n2) = rename_product(&once, false);
        assert_eq!(
            (once.as_str(), n1, twice.as_str(), n2),
            ("Thoron and Thoron", 2, "Thoron and Thoron", 0)
        );
    }
}

/// Translations inflect the name, join it with a hyphen or set it next to another script.
mod rename_translation_tests {
    use super::*;

    #[test]
    fn test_every_form_of_the_name_is_renamed() {
        let cases = [
            ("Kirjaudu Thoriumiin", "Kirjaudu Thoroniin"), // an ending
            ("Thoriumból", "Thoronból"),
            ("Thorium-Profil", "Thoron-Profil"), // a hyphen after
            ("ku-Thorium.", "ku-Thoron."),       // a hyphen before
            ("kweThorium?", "kweThoron?"),       // a prefix
            ("=1{Thorium-en}other{Thoriumin}", "=1{Thoron-en}other{Thoronin}"),
            ("Thoriumของ", "Thoronของ"),           // another script right after
            ("从Thorium中移除", "从Thoron中移除"), // and on both sides
            ("Thorium\\u2019s", "Thoron\\u2019s"), // an escaped apostrophe
            ("About Thorium", "About Thoron"),
        ];
        for (before, after) in cases {
            assert_eq!(rename_product(before, true).0, after, "{before}");
            assert_eq!(rename_product(after, true), (after.to_string(), 0), "{after}");
        }
    }

    #[test]
    fn test_the_plain_rule_leaves_those_forms_alone() {
        for text in ["Thoriumiin", "Thorium-Profil", "ku-Thorium."] {
            // source strings: the exact name only
            assert_eq!(rename_product(text, false), (text.to_string(), 0), "{text}");
        }
    }

    #[test]
    fn test_paths_addresses_identifiers_and_other_products_stay() {
        for text in [
            "https://github.com/Alex313031/Thorium-Win",
            "Thorium/User Data",
            "%LOCALAPPDATA%\\Thorium\\",
            "org.chromium.Thorium",
            "Thorium_Public_Bundle",
            "THORIUM_DEBUG",
            "ThoriumHTM",
            "Thorium.app",
            "ThoriumOS-Einstellungen",
            "ThoriumVox",
            "Alex313031 recommends Thorium-Profil",
        ] {
            assert_eq!(rename_product(text, true), (text.to_string(), 0), "{text}");
        }
    }
}

fn app_guid_removed() -> String {
    Regex::new(r".*\.app_guid = .*\n")
        .unwrap()
        .replace_all(INSTALL_MODES, "")
        .into_owned()
}

mod install_modes_tests {
    use super::*;

    #[test]
    fn test_every_identity_value_changes() {
        let out = edit_install_modes(INSTALL_MODES).unwrap();
        for old in THORIUM_IDS {
            assert!(!out.contains(old), "{old}");
        }
        assert!(out.contains("kProductPathName[] = L\"Thoron\""));
        assert!(out.contains("kSafeBrowsingName[] = \"thoron\""));
        assert!(out.contains(&format!(".app_guid = L\"{}\"", thoron_id("app_guid"))));
        assert!(out.contains(".browser_prog_id_prefix = L\"ThoronHTM\""));
        assert!(out.contains("L\"Thoron PDF Document\""));
        assert!(out.contains(".direct_launch_url_scheme = \"thoron\""));
        assert!(out.contains(&guid_struct(thoron_id("toast_activator_clsid"))));
        assert!(out.contains(thoron_id("sandbox_sid_prefix")));
    }

    #[test]
    fn test_interface_iids_are_thorons_own() {
        // P2.19: MIDL's dynamic GUIDs put Thoron's IDs into the build (the com_ids tests), so the install
        // mode registers those, not upstream's that the checked-in MIDL output holds
        let out = edit_install_modes(INSTALL_MODES).unwrap();
        assert!(!out.contains("{0xbb19a0e5"));
        assert!(!out.contains("{0xe0b03e2d"));
    }

    #[test]
    fn test_new_ids_differ_from_each_other_and_from_thorium() {
        let values: Vec<String> = THORON_IDS
            .iter()
            .filter(|(key, _)| *key != "sandbox_sid_prefix")
            .map(|(_, value)| value.to_uppercase())
            .collect();
        let unique: std::collections::HashSet<&String> = values.iter().collect();
        assert_eq!(values.len(), unique.len());
        let shape = Regex::new(r"^\{?[0-9A-F]{8}-[0-9A-F]{4}-[0-9A-F]{4}-[0-9A-F]{4}-[0-9A-F]{12}\}?$").unwrap();
        for value in &values {
            assert!(shape.is_match(value), "{value}");
        }
    }

    #[test]
    fn test_missing_anchor_raises_and_names_it() {
        let err = edit_install_modes(&app_guid_removed()).unwrap_err();
        assert!(err.0.contains("app_guid"), "{}", err.0);
    }

    #[test]
    fn test_idempotent() {
        let once = edit_install_modes(INSTALL_MODES).unwrap();
        assert_eq!(edit_install_modes(&once).unwrap(), once);
    }
}

mod branding_tests {
    use super::*;

    #[test]
    fn test_names_and_credits() {
        let out = edit_branding(BRANDING).unwrap();
        assert!(out.contains("PRODUCT_FULLNAME=Thoron\n"));
        assert!(out.contains("PRODUCT_INSTALLER_SHORTNAME=Thoron Installer\n"));
        let copyright_line = splitlines(&out, false)
            .into_iter()
            .find(|l| l.starts_with("COPYRIGHT="))
            .unwrap();
        for credit in ["The Chromium Authors", "Alex313031", "KuchiSofts"] {
            assert!(copyright_line.contains(credit), "{credit}");
        }
        assert!(out.contains("MAC_CREATOR_CODE=Cr24\n")); // untouched keys stay
        assert_eq!(edit_branding(&out).unwrap(), out);
    }

    #[test]
    fn test_missing_key_raises() {
        assert!(edit_branding(&BRANDING.replace("PRODUCT_FULLNAME=Thorium\n", "")).is_err());
    }
}

/// The installed-file list's entries: what stands before the colon of each line that is not a comment.
fn release_entries(release: &str) -> Vec<&str> {
    splitlines(release, false)
        .into_iter()
        .filter(|l| l.contains(':') && !l.starts_with('#'))
        .map(|l| l.split(':').next().unwrap())
        .collect()
}

pub fn write_exe_fixtures(src: &Path) {
    for (rel, text) in EXE_FIXTURES {
        write_bytes(&src.join(rel), text.as_bytes());
    }
}

mod exe_name_tests {
    use super::*;

    const RELEASE: &str = "chrome/installer/mini_installer/chrome.release";

    #[test]
    fn test_every_windows_reference_is_renamed() {
        let out: Vec<(&str, String)> = EXE_FIXTURES
            .iter()
            .map(|(rel, text)| (*rel, edit_exe_names(rel, text).unwrap()))
            .collect();
        let get = |rel: &str| out.iter().find(|(name, _)| *name == rel).unwrap().1.clone();
        let joined: String = out.iter().map(|(_, text)| text.as_str()).collect();
        assert!(!joined.contains("thorium.exe"));
        assert!(!joined.contains("thor_ver"));
        assert!(!joined.contains("kThorVer"));
        assert!(get("build/win/reorder-imports.py").contains("'thoron.exe.*'"));
        assert!(get("chrome/BUILD.gn").contains("_chrome_output_name = \"initialexe/thoron\""));
        assert!(get("chrome/installer/util/util_constants.h").contains("L\"new_thoron.exe\""));
        assert!(get("chrome/app/chrome_exe.ver").contains("ORIGINAL_FILENAME=thoron.exe"));
        assert!(get("chrome/installer/mini_installer/BUILD.gn")
            .contains("\"thoron_${thorium_windows_installer_label}_mini_installer\""));
        assert!(get("chrome/installer/setup/install_worker.cc").contains("// Move chrome.exe to new_chrome.exe"));
    }

    #[test]
    fn test_the_installed_file_list_names_nothing_after_thorium() {
        let release = edit_exe_names(RELEASE, fixture(&EXE_FIXTURES, RELEASE)).unwrap();
        let entries = release_entries(&release);
        assert!(entries.contains(&"thoron.exe"));
        let thorium: Vec<&&str> = entries
            .iter()
            .filter(|e| e.to_lowercase().contains("thor") && **e != "thoron.exe")
            .collect();
        assert!(thorium.is_empty(), "{entries:?}");
        assert!(release.contains("pack.bat: %(VersionDir)s\\")); // other entries are kept
        assert!(release.contains("Alex313031, ltguillaume, and gz83")); // credits are kept
    }

    #[test]
    fn test_the_content_shell_resources_are_not_packed() {
        // only test builds make them; one left in the out folder would be packed (ROADMAP P2.33)
        let text = format!(
            "{}content_resources.pak: %(VersionDir)s\\\ncontent_shell.pak: %(VersionDir)s\\\nui_resources_100_percent.pak: %(VersionDir)s\\\nresources.pak: %(VersionDir)s\\\n",
            fixture(&EXE_FIXTURES, RELEASE)
        );
        let entries: Vec<String> = release_entries(&edit_exe_names(RELEASE, &text).unwrap())
            .into_iter()
            .map(String::from)
            .collect();
        for name in [
            "content_resources.pak",
            "content_shell.pak",
            "shell_resources.pak",
            "ui_resources_100_percent.pak",
        ] {
            assert!(!entries.iter().any(|e| e == name), "{name}: {entries:?}");
        }
        assert!(entries.iter().any(|e| e == "resources.pak"), "{entries:?}");
        // an entry of another shape is not left behind quietly
        let text = format!(
            "{}ui_resources_100_percent.pak: %(VersionDir)s\\Other\\\n",
            fixture(&EXE_FIXTURES, RELEASE)
        );
        assert_refused(edit_exe_names(RELEASE, &text), "chrome.release");
    }

    #[test]
    fn test_thoron_named_installed_files_are_allowed() {
        // Thoron's own files (the native ad-blocking engine and lists) are not Thorium names
        let text = format!(
            "{}thoron_adblock_engine.dat: %(VersionDir)s\\\nthoron_adblock_lists.txt: %(VersionDir)s\\\n",
            fixture(&EXE_FIXTURES, RELEASE)
        );
        let out = edit_exe_names(RELEASE, &text).unwrap();
        assert!(out.contains("thoron_adblock_engine.dat:"));
        assert!(out.contains("thoron_adblock_lists.txt:"));
        assert_refused(
            edit_exe_names(
                RELEASE,
                &format!(
                    "{}thorium_extra.dll: %(VersionDir)s\\\n",
                    fixture(&EXE_FIXTURES, RELEASE)
                ),
            ),
            "chrome.release",
        );
    }

    #[test]
    fn test_other_platforms_keep_their_names() {
        let build = edit_exe_names("chrome/BUILD.gn", fixture(&EXE_FIXTURES, "chrome/BUILD.gn")).unwrap();
        assert!(build.contains("    _chrome_output_name = \"thorium\"\n")); // Linux binary: a separate task
        let rel = "chrome/common/chrome_constants.cc";
        let consts = edit_exe_names(rel, fixture(&EXE_FIXTURES, rel)).unwrap();
        assert_eq!(consts.matches("FPL(\"thorium\")").count(), 6);
        assert_eq!(consts.matches("FPL(\"thoron.exe\")").count(), 4);
    }

    #[test]
    fn test_windows_flags_file_is_thorons_own() {
        // Thorium's flags file can turn on unsafe switches; Thoron must never read it.
        let rel = "chrome/app/chrome_main_delegate.cc";
        let out = edit_exe_names(rel, fixture(&EXE_FIXTURES, rel)).unwrap();
        assert!(out.contains("FILE_PATH_LITERAL(\"Thoron\");"));
        assert_eq!(out.matches("thoron-flags.conf").count(), 2);
        assert!(!out.contains("thorium-flags.conf"));
        assert!(!out.contains("FILE_PATH_LITERAL(\"Thorium\")"));
    }

    #[test]
    fn test_idempotent() {
        for (rel, text) in EXE_FIXTURES {
            let once = edit_exe_names(rel, text).unwrap();
            assert_eq!(edit_exe_names(rel, &once).unwrap(), once, "{rel}");
        }
    }

    #[test]
    fn test_missing_anchor_raises_and_names_the_file() {
        let rel = "chrome/common/chrome_constants.cc";
        let text = fixture(&EXE_FIXTURES, rel).replacen("FPL(\"thorium.exe\")", "FPL(\"x.exe\")", 1);
        assert_refused(edit_exe_names(rel, &text), "chrome_constants.cc");
    }

    #[test]
    fn test_unexpected_leftover_raises() {
        let text = format!("{}thor_ver2: %(ChromeDir)s\\\n", fixture(&EXE_FIXTURES, RELEASE));
        assert_refused(edit_exe_names(RELEASE, &text), "chrome.release");
    }

    #[test]
    fn test_crlf_files_keep_their_line_endings() {
        let rel = "chrome/installer/setup/install_worker.cc";
        let out = edit_exe_names(rel, &fixture(&EXE_FIXTURES, rel).replace('\n', "\r\n")).unwrap();
        assert!(!out.contains("kThorVer"));
        assert!(!out.replace("\r\n", "").contains('\n'));
    }

    #[test]
    fn test_every_file_is_covered() {
        assert_eq!(edited_names(&EXE_EDITS), names(&EXE_FIXTURES));
    }
}

mod apply_tests {
    use super::*;
    use std::collections::BTreeMap;

    struct Tree {
        _tmp: Temp,
        src: PathBuf,
        strings: PathBuf,
    }

    fn set_up(name: &str) -> Tree {
        let tmp = Temp::new(&format!("apply-{name}"));
        let src = tmp.0.join("src");
        fs::create_dir_all(src.join(INSTALL_MODES_PATH).parent().unwrap()).unwrap();
        write_text(&src.join(INSTALL_MODES_PATH), INSTALL_MODES);
        fs::create_dir_all(src.join(BRANDING_PATH).parent().unwrap()).unwrap();
        write_text(&src.join(BRANDING_PATH), BRANDING);
        fs::create_dir_all(src.join("chrome/app")).unwrap();
        let strings = src.join("chrome/app/chromium_strings.grd");
        write_text(
            &strings,
            &format!("<message name=\"IDS_PRODUCT_NAME\">Thorium</message>\n{ABOUT}"),
        );
        for (_, dest) in ICON_MAP.iter() {
            write_bytes(&src.join(dest), b"old icon");
        }
        write_exe_fixtures(&src);
        let overlay = [
            ("chrome/browser/thorium_flag_entries.h", FLAG_ENTRIES),
            ("components/webui/version/resources/about_version.html", VERSION_PAGE),
        ];
        for (rel, text) in LINUX_FIXTURES
            .iter()
            .chain(&overlay)
            .chain(&SURFACE_FIXTURES)
            .chain(&COM_FIXTURES)
        {
            write_bytes(&src.join(rel), text.as_bytes());
        }
        Tree {
            _tmp: tmp,
            src,
            strings,
        }
    }

    fn options(files: &[&str]) -> Options {
        Options {
            string_files: Some(files.iter().map(|f| f.to_string()).collect()),
            translations: false,
            ..Options::default()
        }
    }

    fn strings_only() -> Options {
        options(&["chrome/app/chromium_strings.grd"])
    }

    fn every_file(root: &Path, out: &mut BTreeMap<PathBuf, Vec<u8>>) {
        for entry in fs::read_dir(root).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                every_file(&path, out);
            } else {
                out.insert(path.clone(), fs::read(&path).unwrap());
            }
        }
    }

    #[test]
    fn test_icon_sources_exist_in_the_repo() {
        for (source, _) in ICON_MAP.iter().chain(NEW_ICON_MAP.iter()) {
            assert!(repo().join(source).is_file(), "{source}");
        }
    }

    /// Each scale gets the picture of its own size (P2.45): Chromium reads the size from the file.
    #[test]
    fn test_the_tab_icon_and_the_payment_wordmark_fit_their_scale() {
        for (scale, tab, wordmark) in [(100, (16, 16), (97, 22)), (200, (32, 32), (194, 44))] {
            let theme = format!("chrome/app/theme/default_{scale}_percent");
            for (dest, wanted) in [
                (format!("{theme}/common/favicon_ntp.png"), tab),
                (format!("{theme}/chromium/product_logo_name_22.png"), wordmark),
                (format!("{theme}/chromium/product_logo_name_22_white.png"), wordmark),
            ] {
                let (source, _) = ICON_MAP.iter().find(|(_, to)| *to == dest).expect(&dest);
                assert_eq!(source.contains("_white"), dest.contains("_white"), "{dest}");
                let png = fs::read(repo().join(source)).unwrap();
                let number = |at: usize| u32::from_be_bytes(png[at..at + 4].try_into().unwrap());
                assert_eq!((number(16), number(20)), wanted, "{source}");
            }
        }
    }

    #[test]
    fn test_the_new_file_icons_are_made_and_then_left_alone() {
        let tree = set_up("new-icons");
        let (source, dest) = &NEW_ICON_MAP[0];
        assert!(!tree.src.join(dest).exists());
        apply(&tree.src, &repo(), &strings_only()).unwrap();
        assert_eq!(
            fs::read(tree.src.join(dest)).unwrap(),
            fs::read(repo().join(source)).unwrap()
        );
        let again = apply(&tree.src, &repo(), &strings_only()).unwrap();
        assert_eq!(again.icons, 0);
    }

    #[test]
    fn test_apply_changes_everything_then_is_a_no_op() {
        let tree = set_up("no-op");
        let summary = apply(&tree.src, &repo(), &strings_only()).unwrap();
        assert_eq!(summary.replacements, 3);
        assert!(read_text(&tree.strings).contains("Thoron"));
        assert!(read_text(&tree.src.join(INSTALL_MODES_PATH)).contains("L\"Thoron\""));
        let (source, dest) = &ICON_MAP[0];
        assert_eq!(
            fs::read(tree.src.join(dest)).unwrap(),
            fs::read(repo().join(source)).unwrap()
        );
        let util = read_text(&tree.src.join("chrome/installer/util/util_constants.h"));
        assert!(util.contains("L\"thoron.exe\""));
        let again = apply(&tree.src, &repo(), &strings_only()).unwrap();
        assert_eq!(again.replacements, 0);
        assert_eq!(again.files_changed, 0);
    }

    #[test]
    fn test_apply_uses_the_wider_rule_for_translation_files_only() {
        let tree = set_up("wider");
        let xtb = tree.src.join("chrome/app/resources/chromium_strings_fi.xtb");
        fs::create_dir_all(xtb.parent().unwrap()).unwrap();
        write_text(&xtb, "<translation id=\"1\">Thoriumin asetukset</translation>\n");
        write_text(
            &tree.strings,
            &format!("<message name=\"IDS_A\" desc=\"Thoriumin\">Thorium</message>\n{ABOUT}"),
        );
        let files = [
            "chrome/app/chromium_strings.grd",
            "chrome/app/resources/chromium_strings_fi.xtb",
        ];
        apply(&tree.src, &repo(), &options(&files)).unwrap();
        assert!(read_text(&xtb).contains("Thoronin asetukset"));
        assert!(read_text(&tree.strings).contains("desc=\"Thoriumin\">Thoron<"));
        assert_eq!(apply(&tree.src, &repo(), &options(&files)).unwrap().files_changed, 0);
    }

    #[test]
    fn test_a_string_file_gets_the_browser_s_name_and_chromeos_in_one_run() {
        // a tree as upstream's string step leaves it: the string files have never been renamed
        let tree = set_up("os-messages");
        let product = "<message name=\"IDS_ABOUT\" desc=\"The About item.\">\n  About Thorium\n</message>\n";
        for rel in [GENERATED_PATH, PAGE_INFO_PATH] {
            let text = product.to_string() + &os_strings(rel, UPSTREAM_OS, UPSTREAM_OS);
            write_bytes(&tree.src.join(rel), text.as_bytes());
        }
        let prompt = |start: &str| {
            format!(
                "<translation id=\"{}\"{start}\u{645}\u{6cc}</translation>\n",
                PERSIAN_PROMPT_IDS[0]
            )
        };
        write_bytes(&tree.src.join(PERSIAN_PATH), prompt(PERSIAN_PROMPT.0).as_bytes());
        let files = [CHROMIUM_STRINGS_PATH, GENERATED_PATH, PAGE_INFO_PATH, PERSIAN_PATH];
        let summary = apply(&tree.src, &repo(), &options(&files)).unwrap();
        // 3 names in the product's own file; a name and the messages in each of the two files; the prompt
        assert_eq!(summary.replacements, 3 + (1 + 8) + (1 + 1) + 1);
        for rel in [GENERATED_PATH, PAGE_INFO_PATH] {
            assert_eq!(
                fs::read_to_string(tree.src.join(rel)).unwrap(),
                product.replace("Thorium", "Thoron") + &os_strings(rel, UPSTREAM_OS, "ChromeOS"),
                "{rel}"
            );
        }
        assert_eq!(
            fs::read_to_string(tree.src.join(PERSIAN_PATH)).unwrap(),
            prompt(PERSIAN_PROMPT.1)
        );
        let again = apply(&tree.src, &repo(), &options(&files)).unwrap();
        assert_eq!((again.replacements, again.files_changed), (0, 0));
    }

    #[test]
    fn test_a_changed_message_of_a_string_file_stops_the_run() {
        let tree = set_up("os-messages-changed");
        let text = os_strings(PAGE_INFO_PATH, UPSTREAM_OS, UPSTREAM_OS).replace(" devices. ", " computers. ");
        write_bytes(&tree.src.join(PAGE_INFO_PATH), text.as_bytes());
        let files = [CHROMIUM_STRINGS_PATH, PAGE_INFO_PATH];
        let mut before = BTreeMap::new();
        every_file(&tree.src, &mut before);
        match apply(&tree.src, &repo(), &options(&files)) {
            Err(Failure::Identity(e)) => assert!(e.0.contains("IDS_PAGE_INFO_COOKIE_SYNC_DESCRIPTION (0 matches)")),
            other => panic!("not refused: {other:?}"),
        }
        // nothing was written, the product's own string file neither
        let mut after = BTreeMap::new();
        every_file(&tree.src, &mut after);
        assert_eq!(before, after);
    }

    #[test]
    fn test_the_dark_page_mark_is_thorons() {
        let tree = set_up("mark");
        apply(&tree.src, &repo(), &strings_only()).unwrap();
        let mark = read_text(&tree.src.join("ui/webui/resources/images/chrome_logo_dark.svg"));
        assert!(mark.contains("fill=\"#FFFFFF\""));
        assert!(mark.contains("Thoron logo"));
        let shape = Regex::new(r"<(?:path|circle)[^>]*>").unwrap();
        let shapes: Vec<&str> = shape.find_iter(&mark).map(|m| m.as_str()).collect();
        let colour = read_text(&repo().join("branding/thoron/thoron-logo-mono.svg"));
        // the same mark, in white
        assert_eq!(shapes, shape.find_iter(&colour).map(|m| m.as_str()).collect::<Vec<_>>());
    }

    #[test]
    fn test_a_tree_without_the_linux_installer_patch_needs_the_option() {
        // ROADMAP P2.28: Chromium's own Linux installer files, as when that patch is deferred
        let tree = set_up("linux-installer");
        let installer: Vec<&str> = keys(&LINUX_EDITS)
            .into_iter()
            .filter(|r| r.starts_with(LINUX_INSTALLER))
            .collect();
        for rel in &installer {
            write_text(&tree.src.join(rel), "chromium's own file\n");
        }
        assert!(matches!(
            apply(&tree.src, &repo(), &strings_only()),
            Err(Failure::Identity(_))
        ));
        let opts = Options {
            without_linux_installer: true,
            ..strings_only()
        };
        apply(&tree.src, &repo(), &opts).unwrap();
        for rel in &installer {
            assert_eq!(read_text(&tree.src.join(rel)), "chromium's own file\n");
        }
        assert!(read_text(&tree.strings).contains("Thoron"));
    }

    #[test]
    fn test_apply_is_all_or_nothing() {
        let tree = set_up("all-or-nothing");
        write_text(&tree.src.join(INSTALL_MODES_PATH), &app_guid_removed());
        let mut before = BTreeMap::new();
        every_file(&tree.src, &mut before);
        assert!(matches!(
            apply(&tree.src, &repo(), &strings_only()),
            Err(Failure::Identity(_))
        ));
        let mut after = BTreeMap::new();
        every_file(&tree.src, &mut after);
        assert_eq!(before, after);
    }
}

mod credits_tests {
    use super::*;

    #[test]
    fn test_about_page_keeps_every_credit() {
        let out = edit_chromium_strings(&renamed(ABOUT)).unwrap();
        assert!(out.contains("The Chromium Authors, Alex313031 and KuchiSofts"));
        assert_eq!(out.matches("Alex313031").count(), 2);
        assert!(!out.contains("Thoron Authors"));
        assert_eq!(edit_chromium_strings(&out).unwrap(), out);
    }

    #[test]
    fn test_the_credit_line_renamed_by_upstream_s_string_step_is_taken_back() {
        // upstream's string step, run after this one, renames "Chromium" in the credit line to "Thorium"
        let renamed = ABOUT.replace("The Thorium Authors", "The Thorium Authors, Alex313031 and KuchiSofts");
        let out = edit_chromium_strings(&renamed).unwrap();
        assert_eq!(
            out.matches("The Chromium Authors, Alex313031 and KuchiSofts").count(),
            2
        );
        assert!(!out.contains("Thorium Authors"));
        let chromium = ABOUT.replace("The Thorium Authors", "The Chromium Authors");
        assert_eq!(edit_chromium_strings(&chromium).unwrap(), out);
    }

    #[test]
    fn test_a_tree_without_upstream_s_string_step_is_refused() {
        assert!(
            product_name_problems(&"About Thorium. Thorium is up to date. Chromium project\n".repeat(30)).is_empty()
        );
        let found = product_name_problems(&"About Chromium. Chromium is up to date. Thorium flags\n".repeat(30));
        assert_eq!(found.len(), 1);
        assert!(found[0].contains("has not run on this tree"));
        let credits = "The Chromium Authors, Alex313031 and KuchiSofts: Chromium, Chromium\n".repeat(30);
        // credits do not count
        assert!(product_name_problems(&(credits + "About Thoron\n")).is_empty());
        // too few to judge
        assert!(product_name_problems(&"About Chromium\n".repeat(5)).is_empty());
    }

    #[test]
    fn test_about_page_anchor_missing_raises() {
        assert!(edit_chromium_strings("<message name=\"OTHER\">x</message>").is_err());
    }

    #[test]
    fn test_lines_crediting_upstream_are_never_renamed() {
        let text = "Alex313031 recommends Thorium\nAbout Thorium\n";
        assert_eq!(
            rename_product(text, false),
            ("Alex313031 recommends Thorium\nAbout Thoron\n".to_string(), 1)
        );
    }
}

mod translation_id_tests {
    use super::*;
    use std::collections::hash_map::DefaultHasher;
    use std::hash::{Hash, Hasher};

    /// An ID function that is not GRIT's (Python's `abs(hash((text, meaning))) % 10**12`).
    fn fake_id(text: &str, meaning: &str) -> String {
        let mut hasher = DefaultHasher::new();
        (text, meaning).hash(&mut hasher);
        (hasher.finish() % 1_000_000_000_000).to_string()
    }

    fn id(text: &str) -> String {
        fake_id(text, "")
    }

    /// A message whose content is one text, as Python's `(id, "text", meaning)`.
    fn msg(id: String, text: &str, meaning: &str) -> Message {
        Message {
            id,
            parts: vec![Part::Text(text.to_string())],
            meaning: meaning.to_string(),
        }
    }

    fn pair(old: String, new: String) -> Remap {
        vec![(old, new)]
    }

    #[test]
    fn test_remap_old_to_new_ids() {
        let msgs = [
            msg(id("About Thorium"), "About Thorium", ""),
            // name only in a placeholder
            msg(id("Hello PRODUCT_NAME"), "Hello PRODUCT_NAME", ""),
            msg(id("Alex313031 recommends Thorium"), "Alex313031 recommends Thorium", ""),
        ];
        let remap = compute_remap(&msgs, &fake_id).unwrap();
        assert_eq!(remap, pair(id("About Thorium"), id("About Thoron")));
    }

    #[test]
    fn test_name_right_after_a_placeholder_is_renamed_like_in_the_file() {
        let parts = vec![
            Part::Ph("BEGIN_LINK".into()),
            Part::Text("Thorium warns you".into()),
            Part::Ph("END_LINK".into()),
        ];
        let old = id("BEGIN_LINKThorium warns youEND_LINK");
        let message = Message {
            id: old.clone(),
            parts,
            meaning: String::new(),
        };
        let remap = compute_remap(&[message], &fake_id).unwrap();
        assert_eq!(remap, pair(old, id("BEGIN_LINKThoron warns youEND_LINK")));
    }

    #[test]
    fn test_renamed_meaning_counts_in_the_new_id() {
        let old = fake_id("Saved from Thorium", "Folder for files saved from Thorium");
        let message = msg(old.clone(), "Saved from Thorium", "Folder for files saved from Thorium");
        let remap = compute_remap(&[message], &fake_id).unwrap();
        assert_eq!(
            remap,
            pair(old, fake_id("Saved from Thoron", "Folder for files saved from Thoron"))
        );
    }

    #[test]
    fn test_meaning_alone_changes_the_id() {
        let old = fake_id("Open folder", "Folder made by Thorium");
        let remap = compute_remap(&[msg(old.clone(), "Open folder", "Folder made by Thorium")], &fake_id).unwrap();
        assert_eq!(remap, pair(old, fake_id("Open folder", "Folder made by Thoron")));
    }

    #[test]
    fn test_remap_rejects_an_id_function_that_does_not_match_grit() {
        assert!(compute_remap(&[msg("123".into(), "About Thorium", "")], &fake_id).is_err());
    }

    #[test]
    fn test_xtb_ids_rewritten_without_clobbering_existing() {
        let xtb = "<translation id=\"111\">A</translation>\n<translation id=\"222\">B</translation>\n\
                   <translation id=\"333\">C</translation>\n";
        // 333 already exists: keep both
        let remap = vec![
            ("111".to_string(), "999".to_string()),
            ("222".to_string(), "333".to_string()),
        ];
        let (out, n) = remap_xtb(xtb, &remap);
        assert_eq!(n, 1);
        assert!(out.contains("id=\"999\">A"));
        assert!(out.contains("id=\"222\">B"));
        assert_eq!(remap_xtb(&out, &pair("111".into(), "999".into())).1, 0);
    }
}
