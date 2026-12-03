// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! thoron-delta-apply-check: see [`thoron_qa_checks::delta_apply_check`].

fn main() -> std::process::ExitCode {
    thoron_qa_checks::main_with(thoron_qa_checks::delta_apply_check::cli)
}
