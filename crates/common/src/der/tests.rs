// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

use super::*;

#[test]
fn base64_is_the_one_of_rfc_4648() {
    // section 10's examples
    for (data, want) in [
        ("", ""),
        ("f", "Zg=="),
        ("fo", "Zm8="),
        ("foo", "Zm9v"),
        ("foob", "Zm9vYg=="),
        ("fooba", "Zm9vYmE="),
        ("foobar", "Zm9vYmFy"),
    ] {
        assert_eq!(crate::base64::encode(data.as_bytes()), want);
    }
    assert_eq!(crate::base64::encode(&[0xfb, 0xff, 0xbf]), "+/+/");
}

#[test]
fn pem_has_lines_of_64_characters() {
    let text = pem("CERTIFICATE", &[7u8; 100]);
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines[0], "-----BEGIN CERTIFICATE-----");
    assert_eq!(lines[1].len(), 64);
    assert_eq!(lines[2].len(), 64);
    assert_eq!(lines[3].len(), 136 - 128);
    assert_eq!(lines[4], "-----END CERTIFICATE-----");
    assert!(text.ends_with("-----\n"));
    assert_eq!(pem("X", &[]), "-----BEGIN X-----\n-----END X-----\n");
}

#[test]
fn lengths_take_as_many_bytes_as_they_need() {
    assert_eq!(tlv(OCTET_STRING, &[]), [0x04, 0x00]);
    assert_eq!(tlv(OCTET_STRING, &[1; 127])[..2], [0x04, 0x7f]);
    assert_eq!(tlv(OCTET_STRING, &[1; 128])[..3], [0x04, 0x81, 0x80]);
    assert_eq!(tlv(OCTET_STRING, &[1; 256])[..4], [0x04, 0x82, 0x01, 0x00]);
    assert_eq!(tlv(OCTET_STRING, &[1; 70_000])[..5], [0x04, 0x83, 0x01, 0x11, 0x70]);
    for size in [0, 1, 127, 128, 255, 256, 65_535, 65_536, 70_000] {
        let content = vec![9u8; size];
        let encoded = tlv(SEQUENCE, &content);
        let (tag, read_back, rest) = read(&encoded).unwrap();
        assert_eq!((tag, read_back, rest), (SEQUENCE, &content[..], &[][..]));
    }
}

#[test]
fn integers_are_the_shortest_two_s_complement() {
    assert_eq!(small(0), [0x02, 0x01, 0x00]);
    assert_eq!(small(127), [0x02, 0x01, 0x7f]);
    assert_eq!(small(128), [0x02, 0x02, 0x00, 0x80]);
    assert_eq!(small(65537), [0x02, 0x03, 0x01, 0x00, 0x01]);
    assert_eq!(unsigned(&[0, 0, 0xff, 1]), [0x02, 0x03, 0x00, 0xff, 0x01]);
    assert_eq!(unsigned(&[]), [0x02, 0x01, 0x00]);
}

#[test]
fn object_identifiers_are_written_in_base_128() {
    // id-ecPublicKey, prime256v1, rsaEncryption, sha256WithRSAEncryption (as every DER library writes them)
    assert_eq!(
        oid("1.2.840.10045.2.1"),
        [0x06, 0x07, 0x2a, 0x86, 0x48, 0xce, 0x3d, 0x02, 0x01]
    );
    assert_eq!(
        oid("1.2.840.10045.3.1.7"),
        [0x06, 0x08, 0x2a, 0x86, 0x48, 0xce, 0x3d, 0x03, 0x01, 0x07]
    );
    assert_eq!(
        oid("1.2.840.113549.1.1.1"),
        [0x06, 0x09, 0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x01, 0x01]
    );
    assert_eq!(oid("2.5.29.17"), [0x06, 0x03, 0x55, 0x1d, 0x11]);
}

#[test]
fn times_are_utc_time_until_2049_and_generalized_after() {
    let text = |seconds| {
        let encoded = time(seconds);
        (encoded[0], String::from_utf8(encoded[2..].to_vec()).unwrap())
    };
    assert_eq!(text(0), (UTC_TIME, "700101000000Z".into()));
    assert_eq!(text(951_782_400), (UTC_TIME, "000229000000Z".into()));
    assert_eq!(text(1_709_251_199), (UTC_TIME, "240229235959Z".into()));
    assert_eq!(text(1_709_251_200), (UTC_TIME, "240301000000Z".into()));
    assert_eq!(text(2_524_607_999), (UTC_TIME, "491231235959Z".into()));
    assert_eq!(text(2_524_608_000), (GENERALIZED_TIME, "20500101000000Z".into()));
    assert_eq!(text(253_402_300_799), (GENERALIZED_TIME, "99991231235959Z".into()));
    assert_eq!(text(-1), (UTC_TIME, "691231235959Z".into()));
    assert_eq!(text(-2_208_988_800), (GENERALIZED_TIME, "19000101000000Z".into()));
}

#[test]
fn values_are_read_back() {
    let encoded = sequence(&[&small(5), &octet_string(b"ab"), &null()]);
    let (tag, content, rest) = read(&encoded).unwrap();
    assert_eq!((tag, rest), (SEQUENCE, &[][..]));
    let parts = items(content).unwrap();
    assert_eq!(
        parts,
        vec![(INTEGER, &[5u8][..]), (OCTET_STRING, b"ab"), (NULL, &[][..])]
    );
    assert!(read(&[0x30, 0x05, 0x01]).is_none());
    assert!(read(&[0x30, 0x80]).is_none());
    assert!(read(&[]).is_none());
}
