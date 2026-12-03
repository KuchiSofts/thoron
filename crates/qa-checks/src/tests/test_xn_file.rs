// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! X-notifier's file of accounts, written and read for the checks (ROADMAP P5.80):
//! tools/qa/tests/test_xn_file.py.

use super::hex;
use crate::xn_file as xn;

const PASSPHRASE: &str = "made-up passphrase";
const BLOCK: [u8; 16] = [
    0x00, 0x11, 0x22, 0x33, 0x44, 0x55, 0x66, 0x77, 0x88, 0x99, 0xaa, 0xbb, 0xcc, 0xdd, 0xee, 0xff,
];
const TEXT: &str = "gmail\talice@example.com\tmade-up-password-1\t20261116";
const ACCOUNTS: [(&str, &str, &str); 2] = [("gmail", "alice@example.com", "pw one"), ("app_forums", "bob", "pw2")];

fn counting(n: u8) -> Vec<u8> {
    (0..n).collect()
}

fn accounts() -> Vec<(String, String, String)> {
    ACCOUNTS
        .iter()
        .map(|(a, b, c)| (a.to_string(), b.to_string(), c.to_string()))
        .collect()
}

#[test]
fn test_the_standard_s_examples() {
    // FIPS 197, appendix C.1 and C.3
    assert_eq!(
        hex(&xn::aes_block(&BLOCK, &counting(16))),
        "69c4e0d86a7b0430d8cdb78070b4c55a"
    );
    assert_eq!(
        hex(&xn::aes_block(&BLOCK, &counting(32))),
        "8ea2b7ca516745bfeafc49904b496089"
    );
}

#[test]
fn test_the_key_is_one_block_twice() {
    let key = xn::key_of(PASSPHRASE);
    assert_eq!(hex(&key), "cca67f531936ab2692ef5c3afed58447".repeat(2));
    let mut typed = PASSPHRASE.as_bytes().to_vec();
    typed.resize(32, 0);
    let first: [u8; 16] = typed[..16].try_into().unwrap();
    assert_eq!(key[..16], xn::aes_block(&first, &typed));
}

#[test]
fn test_a_long_passphrase_counts_by_its_first_32_bytes() {
    assert_eq!(xn::key_of(&"x".repeat(32)), xn::key_of(&"x".repeat(40)));
    assert_ne!(xn::key_of(&"x".repeat(31)), xn::key_of(&"x".repeat(32)));
}

#[test]
fn test_a_known_line() {
    let line = xn::encrypt(TEXT, PASSPHRASE, [0, 1, 2, 3, 4, 5, 6, 7]);
    assert_eq!(
        line,
        "AAECAwQFBgcSzWH+aVkUnPm8ZrgffLDX4mgi/NUPZLf7t9hn0pTVX2MAb39Lxpqs9YP5bj3xGICJJF8="
    );
    assert_eq!(xn::decrypt(&line, PASSPHRASE).unwrap(), TEXT);
}

#[test]
fn test_the_line_is_the_start_and_the_text_s_length() {
    let raw = xn::base64_decode(&xn::encrypt(TEXT, PASSPHRASE, [0, 1, 2, 3, 4, 5, 6, 7])).unwrap();
    assert_eq!(raw[..8], counting(8));
    assert_eq!(raw.len(), 8 + TEXT.len());
}

#[test]
fn test_other_letters_and_another_passphrase() {
    let text = "gmail\tzoë@example.org\tпароль\t7";
    assert_eq!(
        xn::decrypt(&xn::encrypt(text, "pässphrase", [0; 8]), "pässphrase").unwrap(),
        text
    );
    assert_ne!(
        xn::decrypt(&xn::encrypt(text, PASSPHRASE, [0; 8]), "another").unwrap(),
        text
    );
}

#[test]
fn test_the_form() {
    let text = xn::write(
        &ACCOUNTS,
        PASSPHRASE,
        xn::TOKEN,
        &[("accounts.[gmail#alice@example.com].alias", 0, "Work")],
    );
    let lines: Vec<&str> = text.split("\r\n").collect();
    assert_eq!(lines[0], "[---<info>---]");
    assert_eq!(lines[2], "[---<preferences>---]");
    assert_eq!(lines[3], "accounts.[gmail#alice@example.com].alias\t0\tWork");
    assert_eq!(lines[4], "[---<accounts>---]");
    assert_eq!(lines[lines.len() - 1], "[------]");
    assert_eq!(lines.len(), 8);
    assert!(!text.contains("pw one"));
}

#[test]
fn test_read_back() {
    let got = xn::read(&xn::write(&ACCOUNTS, PASSPHRASE, "42", &[]), PASSPHRASE)
        .unwrap()
        .unwrap();
    assert_eq!(got.token, "42");
    assert_eq!(got.accounts, accounts());
    assert_eq!(got.preferences, [["soundUrl", "0", ""]]);
}

#[test]
fn test_what_does_not_open() {
    let text = xn::write(&ACCOUNTS, PASSPHRASE, xn::TOKEN, &[]);
    assert_eq!(xn::read(&text, "another").unwrap(), None);
    assert_eq!(xn::read("not such a file", PASSPHRASE).unwrap(), None);
    assert_eq!(
        xn::read("[---<info>---]\r\nAAAA\r\n[------]", PASSPHRASE).unwrap(),
        None
    );
}

#[test]
fn test_a_line_of_another_file_is_left_out() {
    let text = xn::write(&ACCOUNTS, PASSPHRASE, "42", &[]);
    let stray = xn::encrypt("gmail\teve@example.com\tpw\t43", PASSPHRASE, [0; 8]);
    let text = text.replace("[------]", &format!("{stray}\r\n[------]"));
    assert_eq!(xn::read(&text, PASSPHRASE).unwrap().unwrap().accounts, accounts());
}

#[test]
fn the_whole_file_is_the_one_python_wrote() {
    let text = xn::write(
        &ACCOUNTS,
        PASSPHRASE,
        "42",
        &[
            ("accounts.[gmail#alice@example.com].alias", 0, "Work"),
            ("soundUrl", 0, ""),
        ],
    );
    assert_eq!(
        text,
        "[---<info>---]\r\nAAAAAAAAAABl1w==\r\n[---<preferences>---]\r\naccounts.[gmail#alice@example.com].alias\t0\t\
         Work\r\nsoundUrl\t0\t\r\n[---<accounts>---]\r\nAQEBAQEBAQFfa+CjRR2ItuCnBcS3y4nwZBxZPJROVcKZNdMks308c1w=\r\n\
         AgICAgICAgL6W7Rkko7Qesu82Ki37/4J6TmOmL0=\r\n[------]"
    );
}

#[test]
fn base64_is_read_as_python_reads_it() {
    assert_eq!(xn::base64_encode(b"ab"), "YWI=");
    assert_eq!(xn::base64_decode("YW\nI=").unwrap(), b"ab");
    assert_eq!(xn::base64_decode("YWI=junk").unwrap(), b"ab");
    assert_eq!(xn::base64_decode("YWJ").unwrap_err(), "Incorrect padding");
    assert_eq!(
        xn::base64_decode("YWJjZ").unwrap_err(),
        "Invalid base64-encoded string: number of data characters (5) cannot be 1 more than a multiple of 4"
    );
}
