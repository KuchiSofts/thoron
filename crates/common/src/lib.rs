// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! What Thoron's Rust programs share: JSON read and written as Python's `json` module does, SHA-256, the system's
//! own SQLite, paths resolved as Python's pathlib resolves them, and text printed as Python prints it.

pub mod json;
pub mod paths;
pub mod python;
pub mod sha256;
pub mod sqlite;

#[cfg(test)]
mod tests;
