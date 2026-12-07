// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! thoron-adblock-update-check: see [`thoron_qa_checks::adblock_update_check`].

fn main() -> std::process::ExitCode {
    thoron_qa_checks::main_with(thoron_qa_checks::adblock_update_check::cli)
}
