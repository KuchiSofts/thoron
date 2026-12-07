// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! Tests of the memory search of `thoron-qa-portable passphrase-memory-check`, on this test's own process (Windows
//! only): the Python check's tests, and the texts it types into the page.

use crate::passphrase_memory_check as pm;
use crate::portable_passphrase_check as pp;

#[cfg(windows)]
#[test]
fn test_a_string_in_this_process_is_found_and_only_its_place_is_told() {
    let planted = format!("planted {}", pp::token_hex(8));
    // UTF-16, as a window's text is; black_box keeps the compiler from dropping it before the search
    let keep: Vec<u16> = std::hint::black_box(planted.encode_utf16().collect());
    let found = pm::find_in_process(std::process::id(), &[("UTF-16".into(), pm::utf16le(&planted))]).unwrap();
    assert!(!found.is_empty(), "the planted text was not found");
    assert!(found.iter().all(|line| line.contains("UTF-16 in ")), "{found:?}");
    assert!(
        !found.iter().any(|line| line.contains(&planted)),
        "a found line holds the text itself"
    );
    drop(std::hint::black_box(keep));
}

#[cfg(windows)]
#[test]
fn test_a_string_another_process_never_had_is_not_found_there() {
    // this process holds the needle itself, so the search looks into an idle child that never saw it: ping of
    // the PC's own address, which waits by itself
    let mut child = std::process::Command::new("ping")
        .args(["-n", "30", "127.0.0.1"])
        .stdout(std::process::Stdio::null())
        .spawn()
        .unwrap();
    std::thread::sleep(std::time::Duration::from_secs(1));
    let needle = format!("absent {}", pp::token_hex(8));
    let found = pm::find_in_process(
        child.id(),
        &[
            ("UTF-16".into(), pm::utf16le(&needle)),
            ("UTF-8".into(), needle.as_bytes().to_vec()),
        ],
    );
    let _ = child.kill();
    let _ = child.wait();
    assert_eq!(found.unwrap(), Vec::<String>::new());
}

#[test]
fn test_each_form_is_searched_for_once_in_both_encodings() {
    let forms = ["abcd".to_string(), "AB-CD".to_string(), "abcd".to_string()];
    let needles = pm::needles(&forms);
    let names: Vec<&str> = needles.iter().map(|(n, _)| n.as_str()).collect();
    assert_eq!(
        names,
        ["form 1 UTF-16", "form 1 UTF-8", "form 2 UTF-16", "form 2 UTF-8"]
    );
    assert_eq!(needles[0].1, b"a\0b\0c\0d\0");
    assert_eq!(needles[1].1, b"abcd");
}

#[test]
fn test_the_lock_is_typed_with_python_s_repr() {
    let script = pp::lock_script(&thoron_common::python::repr("scan 0a ember 1b"), true, 25);
    assert!(script
        .starts_with("document.getElementById('pass').value = 'scan 0a ember 1b';\n                         document"));
}
