// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The zip inside a key backup, with thoron-common's zip: written byte for byte as Python's zipfile writes it
//! (stored, in a fixed order, every file dated 1980-01-01), and read as zipfile reads it, names and all.

use std::io::Cursor;

use thoron_common::zip::{Reader, Writer, ZipError, ZipInfo, STORED};

/// An entry as zipfile's `infolist()` gives it.
pub type Entry = ZipInfo;

/// Python's words for the error, or the name of an EOFError, which has none.
fn words(error: ZipError) -> String {
    match error {
        ZipError::Eof => "EOFError".into(),
        other => other.to_string(),
    }
}

/// The entries of a zip, in the order of its central directory; an error when it is not one zipfile reads.
pub fn entries(zip: &[u8]) -> Result<Vec<Entry>, String> {
    Ok(Reader::new(Cursor::new(zip)).map_err(words)?.infos)
}

/// The content of an entry, its CRC checked (zipfile's `read`).
pub fn read(zip: &[u8], entry: &Entry) -> Result<Vec<u8>, String> {
    let mut reader = Reader::new(Cursor::new(zip)).map_err(words)?;
    reader.read(entry, None).map_err(words)
}

/// A zip of `files` as Python writes `ZipFile(..., ZIP_STORED)` with `writestr(ZipInfo(name, (1980, 1, 1, 0, 0,
/// 0)), content)` for each: stored, in this order, every file dated 1980-01-01 at midnight.
pub fn pack(files: &[(String, Vec<u8>)]) -> Vec<u8> {
    let mut writer = Writer::new(Cursor::new(Vec::new()));
    for (name, content) in files {
        let mut info = ZipInfo::new(name, [1980, 1, 1, 0, 0, 0]).expect("1980 is a time a zip holds");
        info.compress_type = STORED;
        writer.writestr(info, content).expect("writing to memory does not fail");
    }
    writer.close().expect("writing to memory does not fail").into_inner()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_zip_is_python_s_byte_for_byte_and_reads_back() {
        let files = vec![
            ("update-manifest.key".to_string(), b"abc\r\n".to_vec()),
            ("apt-gnupg/x.kbx".to_string(), (0..10).collect()),
            ("public/PUBLIC-KEYS.json".to_string(), Vec::new()),
        ];
        let packed = pack(&files);
        // what Python's zipfile wrote for the same files on Windows (create_system 0; 3 elsewhere)
        let mut want = String::from(
            "504b0304140000000000000021004274b5ec0500000005000000130000007570646174652d6d616e69666573742e6b6579616263\
             0d0a504b03041400000000000000210046d76c450a0000000a0000000f0000006170742d676e7570672f782e6b62780001020304\
             0506070809504b030414000000000000002100000000000000000000000000170000007075626c69632f5055424c49432d4b4559\
             532e6a736f6e504b01021400140000000000000021004274b5ec0500000005000000130000000000000000000000800100000000\
             7570646174652d6d616e69666573742e6b6579504b010214001400000000000000210046d76c450a0000000a0000000f00000000\
             000000000000008001360000006170742d676e7570672f782e6b6278504b01021400140000000000000021000000000000000000\
             0000000017000000000000000000000080016d0000007075626c69632f5055424c49432d4b4559532e6a736f6e504b0506000000\
             0003000300c3000000a20000000000",
        );
        if !cfg!(windows) {
            want = want.replace("504b01021400", "504b01021403");
        }
        let shown: String = packed.iter().map(|b| format!("{b:02x}")).collect();
        assert_eq!(shown, want);
        let found = entries(&packed).unwrap();
        let back: Vec<(String, Vec<u8>)> = found
            .iter()
            .map(|e| (e.filename.clone(), read(&packed, e).unwrap()))
            .collect();
        assert_eq!(back, files);
        let mut damaged = packed.clone();
        damaged[30 + 19] ^= 1;
        assert!(read(&damaged, &entries(&damaged).unwrap()[0])
            .unwrap_err()
            .starts_with("Bad CRC-32"));
        assert!(entries(b"not a zip").is_err());
    }
}
