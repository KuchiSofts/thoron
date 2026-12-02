// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! Text, paths and command lines handled the way Python handles them, for the programs that replace a Python tool
//! and must give the same output: `str.splitlines`, `str.strip`, the `\s`, `\w` and `\b` of Python's `re`, text
//! files read with universal newlines and written as Python writes them, pathlib's names, URIs and globs,
//! `os.path`'s join, normpath and relpath, urllib's `unquote`, and options parsed as argparse parses them.

pub mod args;
pub mod path;
pub mod temp;
pub mod text;

#[cfg(test)]
mod tests;
