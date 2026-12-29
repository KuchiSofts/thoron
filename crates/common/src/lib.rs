// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! What Thoron's Rust programs share: JSON read and written as Python's `json` module does, base64 as its `base64`
//! module does, SHA-1, SHA-256, SHA-512 and Ed25519, the system's own SQLite, paths as Python's pathlib and os.path
//! give them, text, numbers, files and errors as Python 3.12 has them, its argparse, tar archives as Python's
//! `tarfile` reads and writes them, xz read by its own decoder and written by the system's, DER, RSA keys made by
//! Windows' CNG, TLS servers for local stand-ins by Windows' SChannel, listening sockets as Python's socketserver
//! makes them, random bytes from the system's generator,
//! Python's `random.Random` for seeded fuzzing, its list sort, `urllib.parse.urlsplit` and `parse_qs`, and zip
//! files, gzip and deflate as Python's zipfile, gzip and zlib write and read them (deflate read with zlib's own
//! checks and words, and zlib's CRC-32), values and text as Windows PowerShell 5.1 wrote them (numbers by
//! .NET Framework's own number code), and which Python runs the scripts Chromium and upstream ship.

pub mod base64;
pub mod deflate;
pub mod der;
pub mod ed25519;
pub mod inflate;
pub mod json;
pub mod net;
pub mod netfx;
pub mod paths;
pub mod powershell;
pub mod py_gzip;
pub mod pyargs;
mod pychars;
pub mod pyint;
pub mod pyjson;
pub mod pyrandom;
pub mod pysort;
pub mod python;
pub mod python_program;
pub mod random;
pub mod rsa;
pub mod sha1;
pub mod sha256;
pub mod sha512;
pub mod sqlite;
pub mod tar;
pub mod tls;
pub mod urllib;
pub mod windows_sandbox;
pub mod xz;
pub mod zip;

#[cfg(test)]
mod tests;
