// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

use crate::windows_sandbox::*;

#[test]
fn test_an_open_sandbox_is_seen_whichever_windows_opened_it() {
    let list = |name: &str| {
        format!("\"System\",\"4\",\"Services\",\"0\",\"1 K\"\r\n\"{name}\",\"9\",\"Console\",\"1\",\"2 K\"\r\n")
    };
    for name in SANDBOX_PROCESSES {
        assert!(lists_a_sandbox(&list(name)), "{name}");
    }
    // another program's own sandbox service, and an empty list
    for other in ["another-windows-sandbox-service.exe", "WindowsSandboxHelper.exe"] {
        assert!(!lists_a_sandbox(&list(other)), "{other}");
    }
    assert!(!lists_a_sandbox(""));
}
