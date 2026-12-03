// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! A PNG file of an RGB picture (8 bits a channel), as the UI check saves its pictures: the same pixels as
//! Pillow's `save()` writes, compressed with zlib at its level 6 (the bytes of the file may differ from
//! Pillow's, the picture does not).

use std::io::Write;

use flate2::write::ZlibEncoder;
use flate2::Compression;

fn chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    let start = out.len();
    out.extend_from_slice(kind);
    out.extend_from_slice(data);
    let crc = crc32fast::hash(&out[start..]);
    out.extend_from_slice(&crc.to_be_bytes());
}

/// The PNG of `rgb` (`width` x `height` pixels, 3 bytes each, the top row first).
pub fn encode(width: u32, height: u32, rgb: &[u8]) -> Vec<u8> {
    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut header = Vec::with_capacity(13);
    header.extend_from_slice(&width.to_be_bytes());
    header.extend_from_slice(&height.to_be_bytes());
    // 8 bits, RGB, deflate, no filter choice, not interlaced
    header.extend_from_slice(&[8, 2, 0, 0, 0]);
    chunk(&mut out, b"IHDR", &header);
    let row = width as usize * 3;
    let mut z = ZlibEncoder::new(Vec::new(), Compression::new(6));
    for y in 0..height as usize {
        // each row with filter type 0 (none) before it
        let _ = z.write_all(&[0]);
        let _ = z.write_all(&rgb[y * row..(y + 1) * row]);
    }
    let data = z.finish().unwrap_or_default();
    chunk(&mut out, b"IDAT", &data);
    chunk(&mut out, b"IEND", &[]);
    out
}
