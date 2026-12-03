// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! Signed updates of Thoron adblock's scriptlets (ROADMAP P5.23): the tests of
//! tools/release/tests/test_adblock_resources.py under their names, and the bytes the Python tool makes.

use super::*;

const RESOURCES: &str = "[{\"name\": \"noop.js\", \"aliases\": [], \"kind\": {\"mime\": \"application/javascript\"}, \
                         \"content\": \"KGZ1bmN0aW9uKCkge30pKCk7\"}]";

/// A key pair made for the tests from a phrase: never a release key.
fn key_pair(phrase: &str) -> ([u8; 32], [u8; 32]) {
    let private = thoron_common::sha256::digest(format!("test key, never a release key: {phrase}").as_bytes());
    (private, ed25519::public_key(&private))
}

#[test]
fn test_a_signed_file_verifies_with_its_key() {
    let (private, public) = keygen().unwrap();
    let text = sign(RESOURCES, "2026120100", &private).unwrap();
    assert!(text.starts_with("thoron-adblock-resources 1\nserial: 2026120100\nsignature: "));
    assert!(text.ends_with(&format!("\n\n{RESOURCES}")));
    assert_eq!(verify(&text, &public), Some("2026120100".into()));
}

#[test]
fn test_a_change_anywhere_or_another_key_is_refused() {
    let (private, public) = keygen().unwrap();
    let text = sign(RESOURCES, "2026120100", &private).unwrap();
    assert_eq!(verify(&text.replace("2026120100", "2026120199"), &public), None);
    assert_eq!(verify(&text.replace("noop.js", "nooq.js"), &public), None);
    assert_eq!(verify(&text, &keygen().unwrap().1), None);
    assert_eq!(verify("thoron-adblock-resources 1\nserial: 1\n\n[]", &public), None);
}

#[test]
fn test_only_resource_lists_and_ten_digit_serials_are_signed() {
    let (private, _) = keygen().unwrap();
    for (resources, serial) in [
        (RESOURCES, "20261201"),
        ("{}", "2026120100"),
        ("[{\"name\": \"x\"}]", "2026120100"),
    ] {
        let refused = sign(resources, serial, &private).unwrap_err();
        assert_eq!(refused.kind, "ValueError", "{refused}");
    }
}

#[test]
fn test_the_public_key_as_cpp() {
    assert_eq!(cpp_array(&[0, 255]), "{0x00, 0xff}");
    assert_eq!(keygen().unwrap().1.len(), 32);
}

#[test]
fn the_signed_file_is_the_python_tool_s() {
    // made by tools/release/adblock_resources.py (Python's cryptography) with the same made-up key
    let (private, public) = key_pair("old");
    let text = sign(RESOURCES, "2026120100", &private).unwrap();
    assert_eq!(
        text.split('\n').nth(2).unwrap(),
        "signature: uX3YS1uU0BeBBlNMNsXuXG4iPa79w4FgsI+uNR5+KS56kl45+nr67WPrT4R1dwfwzX1lExYGiqctVifWmPxCCQ=="
    );
    assert_eq!(
        thoron_common::sha256::hex(&thoron_common::sha256::digest(text.as_bytes())),
        "51af226725c3355ce42b936184bca93f38141d486b5b943759bc14afe660d55d"
    );
    assert_eq!(verify(&text, &public), Some("2026120100".into()));
}

#[test]
fn what_is_no_resource_list_is_named_as_python_named_it() {
    let (private, _) = key_pair("old");
    let refused = |resources: &str| sign(resources, "2026120100", &private).unwrap_err().to_string();
    assert_eq!(refused("{}"), "ValueError: not a list of resources");
    assert_eq!(refused("[]"), "ValueError: not a list of resources");
    assert_eq!(
        refused("[{\"name\": \"x\"}]"),
        "ValueError: not a resource: {'name': 'x'}"
    );
    assert_eq!(
        refused("[{\"name\": \"x\", \"kind\": 1, \"content\": 5}]"),
        "TypeError: argument should be a bytes-like object or ASCII string, not 'int'"
    );
    assert_eq!(
        refused("[{\"name\": \"x\", \"kind\": 1, \"content\": \"abc\"}]"),
        "binascii.Error: Incorrect padding"
    );
    assert_eq!(
        refused("[1,]"),
        "json.decoder.JSONDecodeError: Expecting value: line 1 column 4 (char 3)"
    );
    let long = format!("[{{\"name\": \"{}\"}}]", "n".repeat(100));
    assert_eq!(refused(&long).len(), "ValueError: not a resource: ".len() + 80);
    assert!(sign(RESOURCES, "2026120100", &private[..31]).is_err());
}

#[test]
fn the_command_line_signs_and_verifies() {
    let folder = std::env::temp_dir().join(format!("thoron-ar-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    let (private, public) = key_pair("command line");
    let key = folder.join("adblock.key");
    std::fs::write(&key, format!("{}\n", base64::encode(&private))).unwrap();
    let resources = folder.join("thoron_adblock_resources.json");
    std::fs::write(&resources, format!("{RESOURCES}\r\n")).unwrap();
    let signed = folder.join("thoron_adblock_resources.signed");
    let text = |path: &Path| path.to_string_lossy().into_owned();
    let run = |argv: &[&str]| {
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let argv: Vec<String> = argv.iter().map(|a| a.to_string()).collect();
        let code = main_with(&argv, &mut out, &mut err);
        (code, String::from_utf8(out).unwrap(), String::from_utf8(err).unwrap())
    };
    let (code, out, err) = run(&[
        "sign",
        "--resources",
        &text(&resources),
        "--serial",
        "2026120100",
        "--key",
        &text(&key),
        "--out",
        &text(&signed),
    ]);
    assert_eq!(code, 0, "{err}");
    assert!(
        out.starts_with("signed ") && out.ends_with(" (serial 2026120100)\n"),
        "{out}"
    );
    // the resources were read as Python reads text: the line end at their end is LF in what is signed
    assert!(std::fs::read_to_string(&signed).unwrap().ends_with("}]\n"));
    let (code, out, _) = run(&["verify", &text(&signed), "--public-key", &base64::encode(&public)]);
    assert_eq!((code, out.as_str()), (0, "the signature holds, serial 2026120100\n"));
    let stranger = base64::encode(&key_pair("x").1);
    let (code, out, _) = run(&["verify", &text(&signed), "--public-key", &stranger]);
    assert_eq!((code, out.as_str()), (1, "REFUSED: the signature does not hold\n"));
    let (code, _, err) = run(&["verify", &text(&signed), "--public-key", "not base64"]);
    assert_eq!(
        (code, err.as_str()),
        (1, "binascii.Error: Only base64 data is allowed\n")
    );
    let (code, out, _) = run(&["keygen", "--out", &text(&key)]);
    assert_eq!((code, out.ends_with("exists: a key is never overwritten\n")), (1, true));
    let fresh = folder.join("new.key");
    let (code, out, _) = run(&["keygen", "--out", &text(&fresh)]);
    assert_eq!(code, 0);
    let written = std::fs::read_to_string(&fresh).unwrap();
    let seed: [u8; 32] = base64::decode_text(written.trim_end(), true)
        .unwrap()
        .try_into()
        .unwrap();
    assert_eq!(
        out,
        format!("public key (base64): {}\n", base64::encode(&ed25519::public_key(&seed)))
    );
    let (code, _, err) = run(&["sign", "--serial", "1"]);
    assert_eq!(code, 2);
    assert!(
        err.contains("the following arguments are required: --resources, --key, --out"),
        "{err}"
    );
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn test_a_signed_file_holds_only_as_signed() {
    // from the copy in thoron-qa-adblock-lists (the resources check signs its test lists with it)
    let (private, public) = keygen().unwrap();
    let resources = r#"[{"name": "a.js", "kind": {}, "content": "YQ=="}]"#;
    let signed = sign(resources, "2026120100", &private).unwrap();
    assert!(signed.starts_with("thoron-adblock-resources 1\nserial: 2026120100\nsignature: "));
    assert_eq!(verify(&signed, &public).as_deref(), Some("2026120100"));
    assert_eq!(verify(&signed.replace("a.js", "b.js"), &public), None);
    assert_eq!(verify(&signed.replace("2026120100", "2026120101"), &public), None);
    let (_, other) = keygen().unwrap();
    assert_eq!(verify(&signed, &other), None);
}

#[test]
fn a_serial_may_end_with_a_line_end_as_python_s_dollar_allows() {
    // the two copies differed: the check's took "2026120100\n" as Python's `^\d{10}$` with match() does
    assert!(serial_ok("2026120100"));
    assert!(serial_ok("2026120100\n"));
    assert!(!serial_ok("2026120100\n\n"));
    assert!(!serial_ok("202612010"));
    assert!(!serial_ok("20261201000"));
}
