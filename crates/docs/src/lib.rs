// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! Thoron's docs tools, as the Python ones were: the docs and privacy linter (`thoron-docs check`), the README's
//! roadmap section generated from ROADMAP.md (`thoron-docs roadmap`), and the wiki published from docs/wiki
//! (`thoron-docs publish-wiki`), the count of places that still say Thorium
//! (`thoron-docs names`), and the check of a list of files for invisible characters (`thoron-docs hidden`).

pub mod changelog;
pub mod check;
pub mod hidden;
pub mod names;
pub mod roadmap;
pub mod wiki;

#[cfg(test)]
mod tests;
