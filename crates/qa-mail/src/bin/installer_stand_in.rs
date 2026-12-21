// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! thoron-installer-stand-in: the installer that installs in `thoron-qa-mail thoron-setup-check`. It ends with 0 at
//! once, whatever it is given; only 0 is an install (ROADMAP P3.45).

fn main() {
    // every program of the workspace shows its usage with --help (the Rust tools' check in CI)
    if std::env::args().nth(1).as_deref() == Some("--help") {
        println!(
            "usage: thoron-installer-stand-in [anything]\n\nThe installer that installs in thoron-qa-mail \
             thoron-setup-check: it ends with 0 at once, whatever it is given (ROADMAP P3.45)."
        );
    }
}
