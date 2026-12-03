// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! thoron-sandbox-sse4-sde-inside: what Windows Sandbox runs at logon for thoron-sandbox-sse4-sde-check; see
//! [`thoron_qa_checks::sandbox_sse4_sde_check::inside`].

fn main() -> std::process::ExitCode {
    thoron_qa_checks::main_with(thoron_qa_checks::sandbox_sse4_sde_check::inside_cli)
}
