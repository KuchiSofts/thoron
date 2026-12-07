// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! Minimal PNG inspection and PNG-embedded Windows .ico packing (for `thoron-branding export-icons`).

use std::collections::BTreeMap;

pub const PNG_SIGNATURE: &[u8] = b"\x89PNG\r\n\x1a\n";
pub const ICO_SIZES: [u32; 7] = [16, 24, 32, 48, 64, 128, 256];

/// The width and height a PNG's header gives.
pub fn png_size(data: &[u8]) -> Result<(u32, u32), String> {
    if data.len() < 24 || !data.starts_with(PNG_SIGNATURE) || &data[12..16] != b"IHDR" {
        return Err("ValueError: not a PNG file".to_string());
    }
    let word = |at: usize| u32::from_be_bytes([data[at], data[at + 1], data[at + 2], data[at + 3]]);
    Ok((word(16), word(20)))
}

fn allowed() -> String {
    let sizes: Vec<String> = ICO_SIZES.iter().map(u32::to_string).collect();
    format!("({})", sizes.join(", "))
}

/// Square PNG images packed into one .ico, smallest first; the sizes must be in ICO_SIZES and match the PNGs.
pub fn pack_ico(pngs: &BTreeMap<u32, Vec<u8>>) -> Result<Vec<u8>, String> {
    for (&size, data) in pngs {
        if !ICO_SIZES.contains(&size) {
            return Err(format!(
                "ValueError: unsupported icon size {size}; allowed: {}",
                allowed()
            ));
        }
        let (width, height) = png_size(data)?;
        if (width, height) != (size, size) {
            return Err(format!("ValueError: PNG for size {size} is ({width}, {height})"));
        }
    }
    let count = pngs.len() as u16;
    let mut out = Vec::new();
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&count.to_le_bytes());
    let mut offset = 6 + 16 * pngs.len() as u32;
    for (&size, data) in pngs {
        let dim = if size == 256 { 0 } else { size as u8 }; // 0 means 256 in the ICONDIRENTRY
        out.extend_from_slice(&[dim, dim, 0, 0]);
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&32u16.to_le_bytes());
        out.extend_from_slice(&(data.len() as u32).to_le_bytes());
        out.extend_from_slice(&offset.to_le_bytes());
        offset += data.len() as u32;
    }
    for data in pngs.values() {
        out.extend_from_slice(data);
    }
    Ok(out)
}

/// The sizes of the images an .ico holds, in its order.
pub fn read_ico_sizes(data: &[u8]) -> Result<Vec<u32>, String> {
    if data.len() < 6 {
        return Err("struct.error: unpack requires a buffer of 6 bytes".to_string());
    }
    let half = |at: usize| u16::from_le_bytes([data[at], data[at + 1]]);
    if half(0) != 0 || half(2) != 1 {
        return Err("ValueError: not an .ico file".to_string());
    }
    (0..usize::from(half(4)))
        .map(|i| match data.get(6 + 16 * i) {
            Some(0) => Ok(256),
            Some(&width) => Ok(u32::from(width)),
            None => Err("IndexError: index out of range".to_string()),
        })
        .collect()
}
