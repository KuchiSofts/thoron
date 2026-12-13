// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The Python tools' tests (tools/audit/tests), ported under the same names, and checks of the Python behaviour
//! the tools copy, with the answers Python 3.12 gives.

mod argparse_texts;
mod audit_diff;
mod binary_policy;
mod chrome_watch;
mod compare_release;
mod compressed;
mod crx_id;
mod gitfixture;
mod patch_delta;
mod python;

use thoron_common::deflate::crc32;

/// A ZIP archive of (name, data, deflated) members, as zipfile writes one.
pub fn zip_file(members: &[(&str, &[u8], bool)]) -> Vec<u8> {
    let mut data = Vec::new();
    let mut central = Vec::new();
    for (name, content, deflated) in members {
        let packed = if *deflated {
            thoron_common::deflate::compress(content, 6)
        } else {
            content.to_vec()
        };
        let method: u16 = if *deflated { 8 } else { 0 };
        let offset = data.len() as u32;
        let crc = crc32(content, 0);
        let mut common = Vec::new();
        common.extend(0u16.to_le_bytes()); // flags
        common.extend(method.to_le_bytes());
        common.extend(0u16.to_le_bytes()); // time
        common.extend(0x21u16.to_le_bytes()); // date: 1980-01-01
        common.extend(crc.to_le_bytes());
        common.extend((packed.len() as u32).to_le_bytes());
        common.extend((content.len() as u32).to_le_bytes());
        common.extend((name.len() as u16).to_le_bytes());
        common.extend(0u16.to_le_bytes()); // extra
        data.extend(b"PK\x03\x04");
        data.extend(20u16.to_le_bytes());
        data.extend(&common);
        data.extend(name.as_bytes());
        data.extend(&packed);
        central.extend(b"PK\x01\x02");
        central.extend(20u16.to_le_bytes());
        central.extend(20u16.to_le_bytes());
        central.extend(&common);
        central.extend([0u8; 10]); // comment length, disk, internal and external attributes
        central.extend(offset.to_le_bytes());
        central.extend(name.as_bytes());
    }
    let start = data.len() as u32;
    data.extend(&central);
    data.extend(b"PK\x05\x06");
    data.extend([0u8; 4]);
    data.extend((members.len() as u16).to_le_bytes());
    data.extend((members.len() as u16).to_le_bytes());
    data.extend((central.len() as u32).to_le_bytes());
    data.extend(start.to_le_bytes());
    data.extend(0u16.to_le_bytes());
    data
}
