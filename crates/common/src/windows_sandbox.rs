// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! Whether a Windows Sandbox is open. Only one can run at a time, so nothing of ours starts beside one.

/// The processes of an open Windows Sandbox: the window of the one Windows came with, the window of the app that
/// replaced it (Windows 11 24H2), and the Sandbox's own virtual machine, with or without a window.
pub const SANDBOX_PROCESSES: [&str; 3] = [
    "WindowsSandboxClient.exe",
    "WindowsSandboxRemoteSession.exe",
    "vmmemWindowsSandbox",
];

/// Whether a list of processes (`tasklist /FO CSV /NH`, which cuts no name short) has one of an open Sandbox.
pub fn lists_a_sandbox(csv: &str) -> bool {
    csv.lines().any(|line| {
        let name = line.trim_start_matches('"').split('"').next().unwrap_or_default();
        SANDBOX_PROCESSES.iter().any(|image| name.eq_ignore_ascii_case(image))
    })
}
