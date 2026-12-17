// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! Tests of the parts of `thoron-qa-portable portable-passphrase-check` that need no browser: the Python check's tests,
//! and the texts the check types into the page, as the Python check had them.

use std::fs;
use std::path::{Path, PathBuf};

use thoron_common::pyjson::{json, Value};
use thoron_common::sqlite::Connection;
use thoron_qa::http;

use super::Temp;
use crate::portable_passphrase_check as check;

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02X}")).collect()
}

fn make_cookies(folder: &Path, rows: &[(&str, &[u8])]) -> PathBuf {
    let db = folder.join("Default").join("Network").join("Cookies");
    fs::create_dir_all(db.parent().unwrap()).unwrap();
    let con = Connection::open(&db, false).unwrap();
    con.execute("CREATE TABLE cookies (name TEXT, value TEXT, encrypted_value BLOB)")
        .unwrap();
    for (value, encrypted) in rows {
        con.execute(&format!(
            "INSERT INTO cookies VALUES ('thoronportable', '{value}', X'{}')",
            hex(encrypted)
        ))
        .unwrap();
    }
    drop(con);
    db
}

#[test]
fn test_sets_and_shows_the_cookie() {
    let server = check::CookieServer::new().unwrap();
    let reply = http::fetch("GET", &server.url("/set"), None, &[], 10.0).unwrap();
    assert!(reply
        .header("Set-Cookie")
        .unwrap()
        .contains(&format!("thoronportable={}", server.value)));
    let reply = http::fetch("GET", &server.url("/get"), None, &[("Cookie", "a=b")], 10.0).unwrap();
    assert_eq!(reply.body, b"a=b");
    server.close();
}

#[test]
fn test_only_an_encrypted_cookie_counts() {
    if !thoron_common::sqlite::available() {
        return; // no SQLite of the system to make the databases with
    }
    let encrypted = [b"v10".as_slice(), &[1u8; 40]].concat();
    for (rows, want) in [
        (vec![("", encrypted.as_slice())], true),
        (vec![("secretvalue", b"".as_slice())], false),
        (vec![("", b"v10secretvalue".as_slice())], false),
        (vec![], false),
    ] {
        let tmp = Temp::new("cookie-encrypted");
        make_cookies(tmp.path(), &rows);
        assert_eq!(
            check::cookie_encrypted(tmp.path(), "secretvalue").unwrap(),
            want,
            "{rows:?}"
        );
        assert!(!tmp
            .path()
            .join("Default")
            .join("Network")
            .join("Cookies.check")
            .exists());
    }
}

#[test]
fn test_the_cookie_saved_after_a_lock_has_its_own_name() {
    let server = check::CookieServer::new().unwrap();
    assert_ne!(server.value, server.after);
    let reply = http::fetch("GET", &server.url("/set-after"), None, &[], 10.0).unwrap();
    assert!(reply
        .header("Set-Cookie")
        .unwrap()
        .contains(&format!("thoronafter={}", server.after)));
    let reply = http::fetch("GET", &server.url("/set"), None, &[], 10.0).unwrap();
    assert!(!reply.header("Set-Cookie").unwrap().contains("thoronafter"));
    server.close();
}

#[test]
fn test_a_cookie_under_the_lock_s_key_counts_only_with_its_tag() {
    if !thoron_common::sqlite::available() {
        return; // no SQLite of the system to make the databases with
    }
    let tmp = Temp::new("cookie-t10");
    let sealed = [b"t10".as_slice(), &[2u8; 40]].concat();
    make_cookies(tmp.path(), &[("", sealed.as_slice())]);
    assert!(check::cookie_encrypted_as(tmp.path(), "thoronportable", "secretvalue", b"t10").unwrap());
    assert!(!check::cookie_encrypted_as(tmp.path(), "thoronportable", "secretvalue", b"v10").unwrap());
    assert!(!check::cookie_encrypted(tmp.path(), "secretvalue").unwrap());
    assert!(!check::cookie_encrypted_as(tmp.path(), "thoronafter", "secretvalue", b"t10").unwrap());
}

#[test]
fn test_the_texts_typed_into_the_page_are_the_python_check_s() {
    let p = "\"violet harbour lantern seven\"";
    assert_eq!(
        check::lock_script(p, true, 19),
        format!(
            "document.getElementById('pass').value = {p};\n                   document.getElementById('repeat').value = \
             {p};\n                   document.getElementById('with-recovery').checked = true;\n                   \
             document.getElementById('next').click();"
        )
    );
    assert_eq!(
        check::last_group_script("\"ABCD\"", 19),
        "document.getElementById('last-group').value = \"ABCD\";\n                   \
         document.getElementById('lock').click();"
    );
    assert_eq!(
        check::change_script(),
        "document.getElementById('current').value = \"violet harbour lantern seven\";\n                         \
         document.getElementById('fresh').value = \"quiet orchard copper ninety\";\n                         \
         document.getElementById('fresh-repeat').value = \"quiet orchard copper ninety\";\n                         \
         document.getElementById('change').click();"
    );
    assert_eq!(
        check::remove_script(),
        "document.getElementById('check-pass').value = \"quiet orchard copper ninety\";\n                         \
         document.getElementById('remove').click();"
    );
    let last4 = |v: Value| check::last4(&v).map_err(|e| e.line());
    assert_eq!(last4(json!("ABCD-EFGH-1234")), Ok(json!("1234")));
    assert_eq!(last4(json!("ab")), Ok(json!("ab")));
    // `recovery[-4:]` of what the page gave, as Python 3.12 sliced it (its words recorded)
    assert_eq!(last4(json!([1, 2, 3, 4, 5])), Ok(json!([2, 3, 4, 5])));
    assert_eq!(
        last4(json!(5)),
        Err("TypeError: 'int' object is not subscriptable".into())
    );
    assert_eq!(last4(json!({"a": 1})), Err("KeyError: slice(-4, None, None)".into()));
    assert_eq!(
        last4(json!(true)),
        Err("TypeError: 'bool' object is not subscriptable".into())
    );
    let dig = |v: Value| {
        check::dig(&v, "os_crypt", "encrypted_key")
            .map(|o| o.cloned())
            .map_err(|e| e.line())
    };
    assert_eq!(
        dig(json!({"os_crypt": null})),
        Err("AttributeError: 'NoneType' object has no attribute 'get'".into())
    );
    assert_eq!(
        dig(json!([])),
        Err("AttributeError: 'list' object has no attribute 'get'".into())
    );
    assert_eq!(dig(json!({})), Ok(None));
    assert_eq!(check::token_hex(12).len(), 24);
}

#[test]
fn test_the_pre_lock_file_s_state_is_read_only_from_one() {
    let tmp = Temp::new("pre-lock");
    assert_eq!(check::pre_lock_state(tmp.path()), None);
    let file = tmp.path().join(check::PRE_LOCK_FILE);
    fs::write(&file, "Thoron pre-lock keys 1\npending\nc2VhbGVk\n").unwrap();
    assert_eq!(check::pre_lock_state(tmp.path()).as_deref(), Some("pending"));
    fs::write(&file, "Thoron pre-lock keys 1\nmoved\nc2VhbGVk\n").unwrap();
    assert_eq!(check::pre_lock_state(tmp.path()).as_deref(), Some("moved"));
    fs::write(&file, "something else\nmoved\n").unwrap();
    assert_eq!(check::pre_lock_state(tmp.path()), None);
}
