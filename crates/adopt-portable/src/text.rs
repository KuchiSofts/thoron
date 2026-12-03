// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! Text files as the Python tool read and wrote them: `Path.read_text(encoding="utf-8")` and `write_text`.

use thoron_common::pyjson::utf8_error_text;

/// The text of a file's bytes as `Path.read_text(encoding="utf-8")` gives it: strict UTF-8, an error in Python's
/// words, and every "\r\n" and "\r" made "\n".
pub fn decode_text(bytes: &[u8]) -> Result<String, String> {
    let text = std::str::from_utf8(bytes).map_err(|error| utf8_error_text(bytes, &error))?;
    if !text.contains('\r') {
        return Ok(text.to_string());
    }
    Ok(text.replace("\r\n", "\n").replace('\r', "\n"))
}

/// The bytes `Path.write_text(text, encoding="utf-8")` writes: on Windows every "\n" is "\r\n".
pub fn encode_text(text: &str) -> Vec<u8> {
    if cfg!(windows) {
        text.replace('\n', "\r\n").into_bytes()
    } else {
        text.as_bytes().to_vec()
    }
}
