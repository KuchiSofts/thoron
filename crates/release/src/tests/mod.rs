// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The tests of the Python tools, ported with every assertion, one module per tool.

mod apt_repo;
mod authenticode;
mod build_paths;
mod changelog;
mod delta;
mod elf_check;
mod follow_up;
#[cfg(windows)]
mod launcher_run;
mod package_audit;
mod pe_check;
mod portable;
mod portable_linux;
mod python_made;
mod release;
mod release_gates;
mod release_tools;
mod support;
mod symbols_check;
mod version;
