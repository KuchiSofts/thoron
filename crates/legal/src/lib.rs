// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! Thoron's licence tools, as tools/legal made them: the licence inventory of the upstream patch series, the
//! Origin, Author and License lines of every patch, and the check that the patches without a licence stay out of
//! what is published. The audited research they read stays in tools/legal/patch_origins.tsv.

pub mod headers;
pub mod licenses;
pub mod series;
pub mod unlicensed;

#[cfg(test)]
mod tests;
