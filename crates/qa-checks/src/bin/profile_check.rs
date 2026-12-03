// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! thoron-profile-check: see [`thoron_qa_checks::profile_check`].

fn main() -> std::process::ExitCode {
    thoron_qa_checks::main_with(thoron_qa_checks::profile_check::cli)
}
