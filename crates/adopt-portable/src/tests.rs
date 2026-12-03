// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The tests of tools/migrate/tests/test_adopt_portable.py, under the same names, with made-up upstream portable
//! folders (no real profile, no browser); and the ones for what the Rust program does itself (Python's JSON and
//! base64, AES-256-GCM by Windows, the cells of a database).

use super::*;
#[cfg(windows)]
use std::collections::BTreeMap;
use std::time::{Duration, SystemTime};
#[cfg(windows)]
use thoron_common::sha256;

const KEY: [u8; 32] = {
    let mut key = [0u8; 32];
    let mut i = 0;
    while i < 32 {
        key[i] = i as u8;
        i += 1;
    }
    key
};

/// A folder for one test, removed afterwards; resolved, as the program resolves the folders it is given.
struct Temp(PathBuf);

impl Temp {
    fn new(name: &str) -> Temp {
        let root = std::env::temp_dir().join(format!("thoron-ap-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        Temp(resolve(&root))
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn key() -> Key {
    Key::new(KEY)
}

#[cfg(windows)]
fn v10(text: &[u8], key: &[u8; 32]) -> Vec<u8> {
    let nonce: [u8; 12] = os::random(12).try_into().unwrap();
    [b"v10".as_slice(), &nonce, &os::seal(key, &nonce, text).unwrap()].concat()
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

#[cfg(windows)]
fn unhex(text: &str) -> Vec<u8> {
    (0..text.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&text[i..i + 2], 16).unwrap())
        .collect()
}

/// A table with one column of values, as the test makes them in Python (blobs; an empty one too).
fn make_db(path: &Path, table: &str, column: &str, values: &[&str]) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    let db = thoron_common::sqlite::Connection::open(path, false).unwrap();
    let mut sql = format!("CREATE TABLE {table} (id INTEGER PRIMARY KEY, {column} BLOB);");
    for value in values {
        sql.push_str(&format!("INSERT INTO {table} ({column}) VALUES ({value});"));
    }
    db.execute(&sql).unwrap();
}

fn blob(bytes: &[u8]) -> String {
    format!("X'{}'", hex(bytes))
}

fn files_under(root: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(folder) = stack.pop() {
        for entry in fs::read_dir(&folder).unwrap().flatten() {
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
            } else {
                found.push(path);
            }
        }
    }
    found
}

/// An upstream portable folder: BIN, USER_DATA with Local State and one profile; files dated an hour ago.
fn make_upstream(
    root: &Path,
    encrypted_key: &str,
    logins: Option<Vec<String>>,
    cookies: Option<Vec<String>>,
) -> PathBuf {
    fs::create_dir_all(root.join("BIN")).unwrap();
    let user_data = root.join("USER_DATA");
    fs::create_dir_all(user_data.join("Default")).unwrap();
    fs::write(
        user_data.join("Local State"),
        format!(r#"{{"os_crypt": {{"encrypted_key": "{encrypted_key}", "audit_enabled": true}}}}"#),
    )
    .unwrap();
    fs::write(user_data.join("Default").join("Preferences"), "{}").unwrap();
    #[cfg(windows)]
    let default_logins = vec![blob(&v10(b"secret-1", &KEY)), blob(&v10(b"secret-2", &KEY)), blob(b"")];
    #[cfg(not(windows))]
    let default_logins = vec![blob(b"")];
    #[cfg(windows)]
    let default_cookies = vec![blob(&v10(b"cookie-1", &KEY))];
    #[cfg(not(windows))]
    let default_cookies = Vec::new();
    let logins = logins.unwrap_or(default_logins);
    let cookies = cookies.unwrap_or(default_cookies);
    fn refs(values: &[String]) -> Vec<&str> {
        values.iter().map(String::as_str).collect()
    }
    make_db(
        &user_data.join("Default").join("Login Data"),
        "logins",
        "password_value",
        &refs(&logins),
    );
    make_db(
        &user_data.join("Default").join("Network").join("Cookies"),
        "cookies",
        "encrypted_value",
        &refs(&cookies),
    );
    let old = SystemTime::now() - Duration::from_secs(3600);
    for file in files_under(root) {
        File::options()
            .write(true)
            .open(file)
            .unwrap()
            .set_modified(old)
            .unwrap();
    }
    root.to_path_buf()
}

fn make_thoron(root: &Path) -> PathBuf {
    fs::create_dir_all(root.join("Application")).unwrap();
    fs::write(root.join("Thoron.exe"), b"launcher").unwrap();
    root.to_path_buf()
}

fn unprotected(key: &[u8]) -> String {
    base64::encode(&[b"DPAPI".as_slice(), key].concat())
}

#[cfg(windows)]
fn tree_hashes(root: &Path) -> BTreeMap<PathBuf, String> {
    files_under(root)
        .into_iter()
        .map(|path| {
            let digest = sha256::hex(&sha256::file(&path).unwrap());
            (path.strip_prefix(root).unwrap().to_path_buf(), digest)
        })
        .collect()
}

fn state(text: &str) -> Value {
    pyjson::loads(text).unwrap()
}

#[cfg(windows)]
fn contains(haystack: &[u8], needle: &[u8]) -> bool {
    haystack.windows(needle.len()).any(|window| window == needle)
}

// --- ReadKeyTest -------------------------------------------------------------------------------------------

#[test]
fn test_unprotected_key() {
    let local_state = state(&format!(
        r#"{{"os_crypt": {{"encrypted_key": "{}"}}}}"#,
        unprotected(&KEY)
    ));
    let (found, how) = read_key(&local_state).unwrap();
    assert_eq!((found, how), (key(), "unprotected"));
}

#[test]
fn test_refused_keys() {
    let states = [
        "{}".to_string(),
        r#"{"os_crypt": {}}"#.to_string(),
        r#"{"os_crypt": {"encrypted_key": "not base64!"}}"#.to_string(),
        format!(
            r#"{{"os_crypt": {{"encrypted_key": "{}"}}}}"#,
            base64::encode(&[b"XPAPI".as_slice(), &KEY].concat())
        ),
        format!(
            r#"{{"os_crypt": {{"encrypted_key": "{}", "app_bound_encrypted_key": "x"}}}}"#,
            unprotected(&KEY)
        ),
        format!(
            r#"{{"os_crypt": {{"encrypted_key": "{}"}}}}"#,
            base64::encode(&[b"DPAPI".as_slice(), &[1u8; 200]].concat())
        ),
    ];
    for text in states {
        assert!(matches!(read_key(&state(&text)), Err(AdoptError::Refused(_))), "{text}");
    }
}

#[cfg(windows)]
#[test]
fn test_protected_for_this_account() {
    let stored = protected_key(&key()).unwrap();
    assert!(!contains(&base64::decode_text(&stored, true).unwrap(), &KEY));
    let local_state = state(&format!(r#"{{"os_crypt": {{"encrypted_key": "{stored}"}}}}"#));
    let (found, how) = read_key(&local_state).unwrap();
    assert_eq!((found, how), (key(), "this account"));
}

// --- DecryptsTest ------------------------------------------------------------------------------------------

#[cfg(windows)]
#[test]
fn test_v10_values() {
    assert!(decrypts(&v10(b"x", &KEY), &key()));
    assert!(!decrypts(&v10(b"x", &[0u8; 32]), &key()));
    assert!(!decrypts(&[b"v20".as_slice(), &v10(b"x", &KEY)[3..]].concat(), &key()));
    assert!(!decrypts(b"v10short", &key()));
}

// --- AdoptTest ---------------------------------------------------------------------------------------------

#[cfg(windows)]
#[test]
fn test_taken_over_with_the_original_unchanged() {
    let tmp = Temp::new("taken");
    let upstream = make_upstream(&tmp.0.join("Thorium Portable"), &unprotected(&KEY), None, None);
    let thoron = make_thoron(&tmp.0.join("ThoronPortable"));
    let before = tree_hashes(&upstream);
    let report = adopt(&upstream, &thoron).unwrap();
    assert_eq!(tree_hashes(&upstream), before);
    assert!(report.source_unchanged);
    assert_eq!(report.key_was, "unprotected");
    assert_eq!(
        report.secrets,
        vec![
            ("saved passwords", Counts { found: 2, readable: 2 }),
            ("cookies", Counts { found: 1, readable: 1 })
        ]
    );
    let written = fs::read_to_string(thoron.join("User Data").join("Local State")).unwrap();
    let local_state = state(&written);
    let stored = local_state
        .get("os_crypt")
        .unwrap()
        .get("encrypted_key")
        .unwrap()
        .as_text()
        .unwrap();
    assert!(!contains(&base64::decode_text(&stored, true).unwrap(), &KEY));
    let (found, how) = read_key(&local_state).unwrap();
    assert_eq!((found, how), (key(), "this account"));
    assert_eq!(
        local_state.get("thoron_portable").unwrap().get("locked"),
        Some(&Value::Bool(false))
    );
    assert!(!thoron.join(ADOPTING).exists());
    assert!(!fs::read_dir(thoron.join("User Data"))
        .unwrap()
        .flatten()
        .any(|entry| entry.file_name().to_string_lossy().starts_with(".thoron-adopt-")));
    // the values in the copy are the original's, byte for byte
    assert_eq!(
        fs::read(thoron.join("User Data").join("Default").join("Login Data")).unwrap(),
        fs::read(upstream.join("USER_DATA").join("Default").join("Login Data")).unwrap()
    );
    // and Local State is written as the Python tool wrote it: compact, the new key in the old one's place
    assert_eq!(
        written,
        format!(
            r#"{{"os_crypt":{{"encrypted_key":"{stored}","audit_enabled":true}},"thoron_portable":{{"locked":false}}}}"#
        )
    );
}

#[cfg(windows)]
#[test]
fn test_a_value_that_does_not_decrypt_stops_it() {
    let tmp = Temp::new("stops");
    let cookies = vec![blob(&v10(b"c", &[0u8; 32]))];
    let upstream = make_upstream(&tmp.0.join("up"), &unprotected(&KEY), None, Some(cookies));
    let thoron = make_thoron(&tmp.0.join("ThoronPortable"));
    let error = adopt(&upstream, &thoron).unwrap_err();
    assert!(
        matches!(error, AdoptError::Import(ImportError::VerificationFailed(_))),
        "{error}"
    );
    assert_eq!(
        error.to_string(),
        "some values do not decrypt in the copy: {'cookies': 1}"
    );
    assert!(!thoron.join("User Data").exists());
    assert!(!thoron.join(ADOPTING).exists());
}

#[cfg(windows)]
#[test]
fn test_refusals() {
    let tmp = Temp::new("refusals");
    let upstream = make_upstream(&tmp.0.join("up"), &unprotected(&KEY), None, None);
    let refusal = |result: Result<Adopted, AdoptError>| matches!(result, Err(AdoptError::Refused(_)));
    assert!(refusal(adopt(
        &tmp.0.join("nothing-here"),
        &make_thoron(&tmp.0.join("T1"))
    )));
    assert!(refusal(adopt(&upstream, &tmp.0.join("not-a-thoron-copy"))));
    let busy = make_thoron(&tmp.0.join("T2"));
    fs::create_dir(busy.join("User Data")).unwrap();
    fs::write(busy.join("User Data").join("Local State"), "{}").unwrap();
    assert!(refusal(adopt(&upstream, &busy)));
    assert_eq!(
        fs::read_to_string(busy.join("User Data").join("Local State")).unwrap(),
        "{}"
    );
    fs::write(upstream.join("USER_DATA").join("lockfile"), b"").unwrap();
    assert!(matches!(
        adopt(&upstream, &make_thoron(&tmp.0.join("T3"))),
        Err(AdoptError::Import(ImportError::Refused(_)))
    ));
}

// --- what the Rust program does itself ---------------------------------------------------------------------

#[test]
fn test_refusals_in_the_python_tools_words() {
    let tmp = Temp::new("words");
    let nothing = tmp.0.join("nothing-here");
    let error = adopt(&nothing, &tmp.0).unwrap_err();
    assert_eq!(
        error.to_string(),
        format!(
            "{} is not an upstream portable folder: no USER_DATA\\Local State",
            nothing.display()
        )
    );
    let upstream = make_upstream(&tmp.0.join("up"), &unprotected(&KEY), Some(vec![]), Some(vec![]));
    let error = adopt(&upstream, &tmp.0.join("T")).unwrap_err();
    assert_eq!(
        error.to_string(),
        format!(
            "{} is not a Thoron portable copy (no Thoron.exe and Application folder)",
            tmp.0.join("T").display()
        )
    );
    let thoron = make_thoron(&tmp.0.join("T"));
    fs::create_dir(thoron.join("User Data")).unwrap();
    fs::write(thoron.join("User Data").join("x"), "").unwrap();
    let error = adopt(&upstream, &thoron).unwrap_err();
    assert_eq!(
        error.to_string(),
        format!(
            "the Thoron copy already has a profile in {}; nothing was changed",
            thoron.join("User Data").display()
        )
    );
    // a Local State that is not JSON: Python's words for it, and nothing made
    fs::remove_dir_all(thoron.join("User Data")).unwrap();
    fs::write(upstream.join("USER_DATA").join("Local State"), "{\"os_crypt\": ").unwrap();
    let error = adopt(&upstream, &thoron).unwrap_err();
    assert_eq!(error.to_string(), "Expecting value: line 1 column 14 (char 13)");
    fs::write(upstream.join("USER_DATA").join("Local State"), b"{\xff}").unwrap();
    let error = adopt(&upstream, &thoron).unwrap_err();
    assert_eq!(
        error.to_string(),
        "'utf-8' codec can't decode byte 0xff in position 1: invalid start byte"
    );
    assert!(!thoron.join(ADOPTING).exists() && !thoron.join("User Data").exists());
}

#[test]
fn test_cells_count_as_the_python_tool_counted_them() {
    let tmp = Temp::new("cells");
    let profile = tmp.0.join("Profile 1");
    fs::create_dir_all(&profile).unwrap();
    fs::write(profile.join("Preferences"), "{}").unwrap();
    // NULL, 0, an empty blob and an empty text are not secrets; a positive integer is bytes that never decrypt
    make_db(
        &profile.join("Login Data"),
        "logins",
        "password_value",
        &[
            "NULL",
            "0",
            "0.0",
            "X''",
            "''",
            "5",
            &blob(b"v10 not a real value at all, no"),
        ],
    );
    let counts = check_secrets(&tmp.0, &key()).unwrap();
    assert_eq!(counts[0], ("saved passwords", Counts { found: 2, readable: 0 }));
    assert_eq!(counts[1], ("cookies", Counts::default()));
    for (cell, words) in [
        ("-1", "negative count"),
        ("'text'", "string argument without an encoding"),
        ("1.5", "cannot convert 'float' object to bytes"),
    ] {
        fs::remove_file(profile.join("Login Data")).unwrap();
        make_db(&profile.join("Login Data"), "logins", "password_value", &[cell]);
        assert_eq!(check_secrets(&tmp.0, &key()).unwrap_err().to_string(), words);
    }
    // SQLite's own words, as Python's sqlite3 gave them; the copies are gone either way
    fs::write(profile.join("Login Data"), b"not a database, just text").unwrap();
    assert_eq!(
        check_secrets(&tmp.0, &key()).unwrap_err().to_string(),
        "file is not a database"
    );
    fs::remove_file(profile.join("Login Data")).unwrap();
    make_db(&profile.join("Login Data"), "other", "password_value", &[]);
    assert_eq!(
        check_secrets(&tmp.0, &key()).unwrap_err().to_string(),
        "no such table: logins"
    );
    assert_eq!(fs::read_dir(&tmp.0).unwrap().count(), 1);
}

#[test]
fn test_a_hash_sign_in_the_path_is_a_name() {
    let tmp = Temp::new("hash");
    let profile = tmp.0.join("a#b").join("Default");
    fs::create_dir_all(&profile).unwrap();
    fs::write(profile.join("Preferences"), "{}").unwrap();
    make_db(&profile.join("Login Data"), "logins", "password_value", &["X'01'"]);
    let counts = check_secrets(profile.parent().unwrap(), &key()).unwrap();
    assert_eq!(counts[0].1, Counts { found: 1, readable: 0 });
}

#[cfg(windows)]
#[test]
fn test_aes_gcm_known_answers() {
    // AES-256-GCM test cases 13 to 15 of the GCM specification (McGrew and Viega), as NIST's validation uses them
    let cases = [
        ([0u8; 32].to_vec(), "000000000000000000000000", "", "", "530f8afbc74536b9a963b4f1c4cb738b"),
        (
            [0u8; 32].to_vec(),
            "000000000000000000000000",
            "00000000000000000000000000000000",
            "cea7403d4d606b6e074ec5d3baf39d18",
            "d0d1c8a799996bf0265b98b5d48ab919",
        ),
        (
            unhex("feffe9928665731c6d6a8f9467308308feffe9928665731c6d6a8f9467308308"),
            "cafebabefacedbaddecaf888",
            "d9313225f88406e5a55909c5aff5269a86a7a9531534f7da2e4c303d8a318a721c3c0c95956809532fcf0e2449a6b525b16aedf5aa0de657ba637b391aafd255",
            "522dc1f099567d07f47f37a32a84427d643a8cdcbfe5c0c97598a2bd2555d1aa8cb08e48590dbb3da7b08b1056828838c5f61e6393ba7a0abcc9f662898015ad",
            "b094dac5d93471bdec1a502270e3cc6c",
        ),
    ];
    for (key, nonce, text, sealed, tag) in cases {
        let key: [u8; 32] = key.try_into().unwrap();
        let nonce: [u8; 12] = unhex(nonce).try_into().unwrap();
        let expected = unhex(&format!("{sealed}{tag}"));
        assert_eq!(os::seal(&key, &nonce, &unhex(text)).unwrap(), expected);
        assert_eq!(os::open(&key, &nonce, &expected).unwrap().0, unhex(text));
        let mut broken = expected.clone();
        *broken.last_mut().unwrap() ^= 1;
        assert!(os::open(&key, &nonce, &broken).is_none());
    }
}

#[test]
fn test_base64_as_python() {
    assert_eq!(base64::encode(b""), "");
    assert_eq!(base64::encode(b"A"), "QQ==");
    assert_eq!(base64::encode(b"AB"), "QUI=");
    assert_eq!(base64::encode(b"ABC"), "QUJD");
    assert_eq!(base64::encode(&[0xfb, 0xff]), "+/8=");
    for (text, decoded) in [
        ("", Some(&b""[..])),
        ("QQ==", Some(b"A")),
        ("QUI=", Some(b"AB")),
        // Python 3.12 refuses these two with validate=True (binascii's strict mode); this crate's own copy took them
        ("QUI==", None),
        ("QUJD", Some(b"ABC")),
        ("QUJD=", None),
        ("QR==", Some(b"A")),
        ("+/8=", Some(&[0xfb, 0xff][..])),
        ("QQ=", None),
        ("QQ", None),
        ("Q", None),
        ("QUJDQ===", None),
        ("QQ==QQ==", None),
        ("QU JD", None),
        ("QUJD\n", None),
        ("QU-_", None),
        ("\u{e9}", None),
    ] {
        assert_eq!(base64::decode_text(text, true).ok().as_deref(), decoded, "{text}");
    }
}

#[test]
fn test_json_errors_in_python_words() {
    let bs = '\\';
    let cases: Vec<(String, &str)> = vec![
        ("".into(), "Expecting value: line 1 column 1 (char 0)"),
        ("   ".into(), "Expecting value: line 1 column 4 (char 3)"),
        (
            "{".into(),
            "Expecting property name enclosed in double quotes: line 1 column 2 (char 1)",
        ),
        (r#"{"a""#.into(), "Expecting ':' delimiter: line 1 column 5 (char 4)"),
        (r#"{"a":"#.into(), "Expecting value: line 1 column 6 (char 5)"),
        (r#"{"a":1"#.into(), "Expecting ',' delimiter: line 1 column 7 (char 6)"),
        (
            r#"{"a":1,"#.into(),
            "Expecting property name enclosed in double quotes: line 1 column 8 (char 7)",
        ),
        (
            r#"{"a":1,}"#.into(),
            "Expecting property name enclosed in double quotes: line 1 column 8 (char 7)",
        ),
        ("[1,]".into(), "Expecting value: line 1 column 4 (char 3)"),
        ("[1 2]".into(), "Expecting ',' delimiter: line 1 column 4 (char 3)"),
        (
            r#""abc"#.into(),
            "Unterminated string starting at: line 1 column 1 (char 0)",
        ),
        (format!("\"a{bs}x\""), "Invalid \\escape: line 1 column 3 (char 2)"),
        (
            format!("\"{bs}u12\""),
            "Invalid \\uXXXX escape: line 1 column 3 (char 2)",
        ),
        (
            format!("\"{bs}u12G4\""),
            "Invalid \\uXXXX escape: line 1 column 3 (char 2)",
        ),
        (
            format!("\"{bs}ud83d{bs}u12G4\""),
            "Invalid \\uXXXX escape: line 1 column 9 (char 8)",
        ),
        (
            format!("\"{bs}ud83d{bs}u12G4x\""),
            "Invalid \\uXXXX escape: line 1 column 9 (char 8)",
        ),
        (
            "\"a\nb\"".into(),
            "Invalid control character at: line 1 column 3 (char 2)",
        ),
        (
            "\u{feff}{}".into(),
            "Unexpected UTF-8 BOM (decode using utf-8-sig): line 1 column 1 (char 0)",
        ),
        ("{} x".into(), "Extra data: line 1 column 4 (char 3)"),
        (
            "\n\n  [1,\n 2,, 3]".into(),
            "Expecting value: line 4 column 4 (char 11)",
        ),
        ("-".into(), "Expecting value: line 1 column 1 (char 0)"),
        ("-x".into(), "Expecting value: line 1 column 1 (char 0)"),
        ("01".into(), "Extra data: line 1 column 2 (char 1)"),
        ("1.e5".into(), "Extra data: line 1 column 2 (char 1)"),
        ("1e".into(), "Extra data: line 1 column 2 (char 1)"),
        ("1e+".into(), "Extra data: line 1 column 2 (char 1)"),
        ("nul".into(), "Expecting value: line 1 column 1 (char 0)"),
        ("NaNa".into(), "Extra data: line 1 column 4 (char 3)"),
        ("tru".into(), "Expecting value: line 1 column 1 (char 0)"),
        ("[".into(), "Expecting value: line 1 column 2 (char 1)"),
        ("[1".into(), "Expecting ',' delimiter: line 1 column 3 (char 2)"),
        (r#"{"a" 1}"#.into(), "Expecting ':' delimiter: line 1 column 6 (char 5)"),
        (
            "{1:2}".into(),
            "Expecting property name enclosed in double quotes: line 1 column 2 (char 1)",
        ),
        (
            format!("\"{bs}"),
            "Unterminated string starting at: line 1 column 1 (char 0)",
        ),
        (
            format!("\"{bs}u0041"),
            "Invalid \\uXXXX escape: line 1 column 3 (char 2)",
        ),
        (
            format!("\"{bs}ud83d{bs}ude00"),
            "Invalid \\uXXXX escape: line 1 column 9 (char 8)",
        ),
        ("[-]".into(), "Expecting value: line 1 column 2 (char 1)"),
        ("[--1]".into(), "Expecting value: line 1 column 2 (char 1)"),
        ("-Infinityx".into(), "Extra data: line 1 column 10 (char 9)"),
        (
            "\"a\r\"".into(),
            "Invalid control character at: line 1 column 3 (char 2)",
        ),
        ("1.5e".into(), "Extra data: line 1 column 4 (char 3)"),
        (
            "1".repeat(4301),
            "Exceeds the limit (4300 digits) for integer string conversion: value has 4301 digits; use \
             sys.set_int_max_str_digits() to increase the limit",
        ),
    ];
    for (text, words) in cases {
        assert_eq!(pyjson::loads(&text).unwrap_err().to_string(), words, "{text:?}");
    }
    for (text, compact) in [
        (format!("\"{bs}u0041\""), "\"A\""),
        (format!("\"{bs}ud83d{bs}ude00\""), "\"\\ud83d\\ude00\""),
        ("-0".into(), "0"),
        ("[1e5,1E+2,0.5e-3]".into(), "[100000.0,100.0,0.0005]"),
    ] {
        assert_eq!(
            pyjson::dumps(&pyjson::loads(&text).unwrap(), Style::Compact),
            compact,
            "{text:?}"
        );
    }
    assert!(pyjson::loads(&format!("-{}", "1".repeat(4300))).is_ok());
}

#[test]
fn test_json_nested_as_deep_as_python_reads() {
    // what is read deep is written and dropped recursively: the program gives that room, so does this test
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            let nest = |n: usize, open: &str, close: &str| format!("{}1{}", open.repeat(n), close.repeat(n));
            let deepest = pyjson::loads(&nest(2997, "[", "]")).unwrap();
            assert_eq!(pyjson::dumps(&deepest, Style::Compact), nest(2997, "[", "]"));
            assert_eq!(
                pyjson::loads(&nest(2998, "[", "]")).unwrap_err().to_string(),
                "maximum recursion depth exceeded while decoding a JSON array from a unicode string"
            );
            assert_eq!(
                pyjson::loads(&nest(2998, "{\"a\":", "}")).unwrap_err().to_string(),
                "maximum recursion depth exceeded while decoding a JSON object from a unicode string"
            );
        })
        .unwrap()
        .join()
        .unwrap();
}

#[test]
fn test_json_written_as_python_writes_it() {
    let text = r#"{"a":1,"b":[1.5,-0.0,1e16,1e-5,0.0001,123456789012345678,1E400,-1e400,NaN,Infinity,-Infinity,-0,100.0,1.0e2,2.5e-7],"a":2}"#;
    let value = pyjson::loads(text).unwrap();
    assert_eq!(
        pyjson::dumps(&value, Style::Compact),
        r#"{"a":2,"b":[1.5,-0.0,1e+16,1e-05,0.0001,123456789012345678,Infinity,-Infinity,NaN,Infinity,-Infinity,0,100.0,100.0,2.5e-07]}"#
    );
    assert_eq!(
        pyjson::dumps(&value, Style::Spaced),
        r#"{"a": 2, "b": [1.5, -0.0, 1e+16, 1e-05, 0.0001, 123456789012345678, Infinity, -Infinity, NaN, Infinity, -Infinity, 0, 100.0, 100.0, 2.5e-07]}"#
    );
    assert_eq!(
        pyjson::dumps(&value, Style::Indent(1)),
        "{\n \"a\": 2,\n \"b\": [\n  1.5,\n  -0.0,\n  1e+16,\n  1e-05,\n  0.0001,\n  123456789012345678,\n  \
         Infinity,\n  -Infinity,\n  NaN,\n  Infinity,\n  -Infinity,\n  0,\n  100.0,\n  100.0,\n  2.5e-07\n ]\n}"
    );
    let text = "\"\\ud83d\\ude00 \\ud83d x \\ude00 \u{e9} \u{fc} \u{7f} \\u0000 \\/ \\b\\f\\n\\r\\t \u{1F600}\"";
    assert_eq!(
        pyjson::dumps(&pyjson::loads(text).unwrap(), Style::Compact),
        "\"\\ud83d\\ude00 \\ud83d x \\ude00 \\u00e9 \\u00fc \\u007f \\u0000 / \\b\\f\\n\\r\\t \\ud83d\\ude00\""
    );
    let text = r#"{"kQy": "v", "": null, "t": true, "f": false, "nested": {"x": [], "y": {}, "z": [1, {"q": [2]}]}}"#
        .replace("kQy", "k\\u00e9y");
    let value = pyjson::loads(&text).unwrap();
    assert_eq!(
        pyjson::dumps(&value, Style::Compact),
        r#"{"kQy":"v","":null,"t":true,"f":false,"nested":{"x":[],"y":{},"z":[1,{"q":[2]}]}}"#
            .replace("kQy", "k\\u00e9y")
    );
    assert_eq!(pyjson::dumps(&value, Style::Spaced), text);
    assert_eq!(
        pyjson::dumps(&value, Style::Indent(1)),
        "{\n \"k\\u00e9y\": \"v\",\n \"\": null,\n \"t\": true,\n \"f\": false,\n \"nested\": {\n  \"x\": [],\n  \
         \"y\": {},\n  \"z\": [\n   1,\n   {\n    \"q\": [\n     2\n    ]\n   }\n  ]\n }\n}"
    );
    for (value, repr) in [
        (1e16, "1e+16"),
        (1e15, "1000000000000000.0"),
        (0.0001, "0.0001"),
        (0.00001, "1e-05"),
        (1.5, "1.5"),
        (100.0, "100.0"),
        (123456789.123, "123456789.123"),
        (5e-324, "5e-324"),
        (f64::MAX, "1.7976931348623157e+308"),
        (0.1, "0.1"),
        (1.0 / 3.0, "0.3333333333333333"),
        (9007199254740992.0, "9007199254740992.0"),
        (1e22, "1e+22"),
        (1e21, "1e+21"),
        (123e-20, "1.23e-18"),
        (-2.5e-5, "-2.5e-05"),
        (9999999999999998.0, "9999999999999998.0"),
        (1234567890123456.7, "1234567890123456.8"),
    ] {
        assert_eq!(pyjson::float_repr(value), repr);
    }
}

#[test]
fn test_text_read_as_python_reads_it() {
    for (bytes, words) in [
        (
            &b"\xff"[..],
            "'utf-8' codec can't decode byte 0xff in position 0: invalid start byte",
        ),
        (
            b"ab\xe2\x82",
            "'utf-8' codec can't decode bytes in position 2-3: unexpected end of data",
        ),
        (
            b"\xe2\x41",
            "'utf-8' codec can't decode byte 0xe2 in position 0: invalid continuation byte",
        ),
        (
            b"\xc3",
            "'utf-8' codec can't decode byte 0xc3 in position 0: unexpected end of data",
        ),
        (
            b"\xe0\x80",
            "'utf-8' codec can't decode byte 0xe0 in position 0: invalid continuation byte",
        ),
        (
            b"\xf0\x90\x80",
            "'utf-8' codec can't decode bytes in position 0-2: unexpected end of data",
        ),
        (
            b"\xed\xa0\x80",
            "'utf-8' codec can't decode byte 0xed in position 0: invalid continuation byte",
        ),
        (
            b"ok\xf8x",
            "'utf-8' codec can't decode byte 0xf8 in position 2: invalid start byte",
        ),
        (
            b"\xf4\x90\x80\x80",
            "'utf-8' codec can't decode byte 0xf4 in position 0: invalid continuation byte",
        ),
    ] {
        assert_eq!(pyjson::decode_text(bytes).unwrap_err().to_string(), words);
    }
    assert_eq!(pyjson::decode_text(b"a\r\nb\rc\n").unwrap(), "a\nb\nc\n");
    assert_eq!(
        pyjson::encode_text("a\nb"),
        if cfg!(windows) { &b"a\r\nb"[..] } else { b"a\nb" }
    );
}

#[test]
fn test_local_state_keys_set_as_python_sets_them() {
    let mut value = state(r#"{"thoron_portable": [], "os_crypt": {"x": 1, "encrypted_key": "old", "y": 2}}"#);
    set_in(&mut value, "os_crypt", "encrypted_key", Value::text("new")).unwrap();
    assert_eq!(
        pyjson::dumps(&value, Style::Compact),
        r#"{"thoron_portable":[],"os_crypt":{"x":1,"encrypted_key":"new","y":2}}"#
    );
    assert_eq!(
        set_in(&mut value, "thoron_portable", "locked", Value::Bool(false))
            .unwrap_err()
            .to_string(),
        "list indices must be integers or slices, not str"
    );
    let mut value = state(r#"{"a": "text"}"#);
    set_in(&mut value, "b", "c", Value::Null).unwrap();
    assert_eq!(pyjson::dumps(&value, Style::Compact), r#"{"a":"text","b":{"c":null}}"#);
    assert_eq!(
        set_in(&mut value, "a", "c", Value::Null).unwrap_err().to_string(),
        "'str' object does not support item assignment"
    );
    assert_eq!(
        set_in(&mut state("[]"), "a", "c", Value::Null).unwrap_err().to_string(),
        "'list' object has no attribute 'setdefault'"
    );
}
