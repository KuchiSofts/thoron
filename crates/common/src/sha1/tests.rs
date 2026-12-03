// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

use super::*;

#[test]
fn sha1_gives_the_standard_s_digests() {
    // FIPS 180-4 examples (NIST CSRC), and the empty message
    let cases: [(&[u8], &str); 4] = [
        (b"abc", "a9993e364706816aba3e25717850c26c9cd0d89d"),
        (b"", "da39a3ee5e6b4b0d3255bfef95601890afd80709"),
        (
            b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq",
            "84983e441c3bd26ebaae4aa1f95129e5e54670f1",
        ),
        (
            b"abcdefghbcdefghicdefghijdefghijkefghijklfghijklmghijklmnhijklmnoijklmnopjklmnopqklmnopqrlmnopqrsmnopqrstnopqrstu",
            "a49b2446a02c645bf419f995b67091253a04a259",
        ),
    ];
    for (data, want) in cases {
        assert_eq!(hex(&digest(data)), want);
    }
    let mut million = Sha1::new();
    for _ in 0..1000 {
        million.update(&[b'a'; 1000]);
    }
    assert_eq!(hex(&million.finish()), "34aa973cd4c4daa4f61eeb2bdbad27316534016f");
}

#[test]
fn sha1_gives_the_websocket_accept_key_of_rfc_6455() {
    // section 1.3: the key "dGhlIHNhbXBsZSBub25jZQ==" is answered with "s3pPLMBiTxaQ9kYGzzhZRbK+xOo="
    let key = b"dGhlIHNhbXBsZSBub25jZQ==258EAFA5-E914-47DA-95CA-C5AB0DC85B11";
    assert_eq!(hex(&digest(key)), "b37a4f2cc0624f1690f64606cf385945b2bec4ea");
    assert_eq!(crate::base64::encode(&digest(key)), "s3pPLMBiTxaQ9kYGzzhZRbK+xOo=");
}

#[test]
fn sha1_is_the_same_however_the_data_is_split() {
    let data: Vec<u8> = (0..1000u32)
        .map(|i| (i.wrapping_mul(2_654_435_761) >> 13) as u8)
        .collect();
    for length in (0..200).chain([511, 512, 513, 1000]) {
        let part = &data[..length];
        let whole = digest(part);
        for split in [
            0,
            1.min(length),
            length / 3,
            length / 2,
            length.saturating_sub(1),
            length,
        ] {
            let mut pieces = Sha1::new();
            pieces.update(&part[..split]);
            pieces.update(&part[split..]);
            assert_eq!(pieces.finish(), whole, "length {length}, split {split}");
        }
    }
}

#[test]
fn sha1_of_a_file_is_the_sha1_of_its_bytes() {
    let folder = std::env::temp_dir().join(format!("thoron-sha1-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let path = folder.join("data.bin");
    let data: Vec<u8> = (0..3_000_000u32).map(|i| (i % 251) as u8).collect();
    std::fs::write(&path, &data).unwrap();
    let got = file(&path);
    std::fs::remove_dir_all(&folder).unwrap();
    assert_eq!(got.unwrap(), digest(&data));
}

#[test]
fn sha1_gives_the_standard_digests() {
    // from qa-adblock-engine's copy: FIPS 180 examples, one block, two blocks, and a million letters
    let hex = |data: &[u8]| -> String { hex(&digest(data)) };
    assert_eq!(hex(b""), "da39a3ee5e6b4b0d3255bfef95601890afd80709");
    assert_eq!(hex(b"abc"), "a9993e364706816aba3e25717850c26c9cd0d89d");
    assert_eq!(
        hex(b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"),
        "84983e441c3bd26ebaae4aa1f95129e5e54670f1"
    );
    assert_eq!(hex(&vec![b'a'; 1_000_000]), "34aa973cd4c4daa4f61eeb2bdbad27316534016f");
}
