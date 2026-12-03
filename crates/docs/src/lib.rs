// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! Thoron's docs tools, as tools/docs/check_docs.py, roadmap_progress.py and publish_wiki.py were: the docs and
//! privacy linter, the README's roadmap section generated from ROADMAP.md, and the wiki published from docs/wiki.

pub mod changelog;
pub mod check;
pub mod roadmap;
pub mod wiki;

#[cfg(test)]
mod tests;
