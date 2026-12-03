// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! tools/build/tests/test_thoron_com_ids.py: Thoron's own COM interface IDs (ROADMAP P2.19), the IDL
//! placeholders and MIDL's dynamic GUIDs.

use super::fixtures::*;
use super::*;
use crate::*;

mod com_id_tests {
    use super::*;

    #[test]
    fn test_the_fixtures_are_every_file_edited() {
        assert_eq!(edited_names(&COM_EDITS), names(&COM_FIXTURES));
    }

    #[test]
    fn test_placeholders_and_dynamic_guids_with_thorons_ids() {
        let idl_rel = "chrome/elevation_service/elevation_service_idl.idl";
        let idl = edit_com_ids(idl_rel, fixture(&COM_FIXTURES, idl_rel)).unwrap();
        assert!(idl.contains("uuid(PLACEHOLDER-GUID-BB19A0E5-00C6-4966-94B2-5AFEC6FED93A)"));
        let gn_rel = "chrome/elevation_service/BUILD.gn";
        let gn = edit_com_ids(gn_rel, fixture(&COM_FIXTURES, gn_rel)).unwrap();
        assert!(gn.contains(&format!(
            "dynamic_guids = \"ignore_proxy_stub,PLACEHOLDER-GUID-BB19A0E5-00C6-4966-94B2-5AFEC6FED93A={}\"",
            thoron_id("elevator_iid")
        )));
        let rel = "chrome/windows_services/elevated_tracing_service/BUILD.gn";
        let tracing = edit_com_ids(rel, fixture(&COM_FIXTURES, rel)).unwrap();
        assert!(tracing.contains(&format!(
            "PLACEHOLDER-GUID-E0B03E2D-7682-4D83-B9FF-4574AF720500={}",
            thoron_id("tracing_service_iid")
        )));
        // a second run changes nothing
        assert_eq!(edit_com_ids(rel, &tracing).unwrap(), tracing);
        assert_eq!(edit_com_ids(idl_rel, &idl).unwrap(), idl);
    }

    #[test]
    fn test_the_install_mode_registers_thorons_ids() {
        let out = edit_install_modes(INSTALL_MODES).unwrap();
        assert!(out.contains(&guid_struct(thoron_id("elevator_iid"))));
        assert!(out.contains(&guid_struct(thoron_id("tracing_service_iid"))));
        assert!(!out.to_lowercase().contains("0xbb19a0e5"));
        assert!(!out.to_lowercase().contains("0xe0b03e2d"));
    }

    #[test]
    fn test_the_checked_in_midl_output_names_the_generated_idl() {
        let rel = "third_party/win_build_output/midl/chrome/elevation_service/arm64/elevation_service_idl_p.c";
        let out = edit_com_ids(rel, fixture(&COM_FIXTURES, rel)).unwrap();
        assert!(out.contains("Compiler settings for gen/chrome/elevation_service/elevation_service_idl.idl:"));
        assert_eq!(edit_com_ids(rel, &out).unwrap(), out);
        assert_eq!(
            keys(&COM_EDITS)
                .iter()
                .filter(|r| r.starts_with("third_party/win_build_output/"))
                .count(),
            18
        );
    }

    #[test]
    fn test_the_ids_are_new_and_distinct() {
        let ids: std::collections::HashSet<&str> = [
            thoron_id("elevator_iid"),
            thoron_id("tracing_service_iid"),
            ELEVATOR_OLD,
            TRACING_OLD,
            thoron_id("elevator_clsid"),
            thoron_id("tracing_service_clsid"),
        ]
        .into_iter()
        .collect();
        assert_eq!(ids.len(), 6);
    }
}
