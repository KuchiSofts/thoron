// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! tools/build/tests/test_rust_crates.py: vendoring Thoron's Rust crates with Chromium's gnrt on Windows (ROADMAP
//! P5.14).

use std::path::Path;

use super::strings;
use crate::py;
use crate::rust_crates as rc;

#[test]
fn test_forward_slashes_and_strip_count() {
    let args = rc::git_apply_args("third_party/rust/chromium_crates_io/vendor/seahash-v4");
    // gnrt passes this path with backslashes on Windows, which git rejects as invalid
    assert_eq!(
        args,
        strings(&[
            "apply",
            "-p6",
            "--directory=third_party/rust/chromium_crates_io/vendor/seahash-v4"
        ])
    );
}

#[test]
fn test_backslashes_are_normalised() {
    let args = rc::git_apply_args(r"third_party\rust\chromium_crates_io\vendor\flatbuffers-v25");
    assert_eq!(
        args[2],
        "--directory=third_party/rust/chromium_crates_io/vendor/flatbuffers-v25"
    );
}

#[test]
fn test_our_crate_patches_are_listed_by_epoch_dir() {
    assert_eq!(rc::PATCHED_CRATES, ["seahash-v4", "flatbuffers-v25"]);
}

#[test]
fn test_files_gnrt_rewrites_by_mistake_are_restored() {
    assert!(rc::RESTORE_AFTER_GEN.contains(&"third_party/rust/zune_jpeg/v0_5/README.chromium"));
}

#[test]
fn test_vendor_command_skips_our_patches() {
    let cmd = rc::vendor_args();
    assert_eq!(cmd[0], "vendor");
    assert!(cmd.contains(&"--no-patches=seahash-v4".to_string()));
    assert!(cmd.contains(&"--no-patches=flatbuffers-v25".to_string()));
}

#[test]
fn test_gn_and_the_rust_toolchain_are_on_the_path() {
    // without gn, gnrt cannot format the BUILD.gn files and every crate's file changes
    let env = rc::env(Path::new("src"));
    let path = env
        .iter()
        .find(|(k, _)| k == "PATH")
        .map(|(_, v)| v.to_string_lossy().into_owned())
        .unwrap();
    let sep = if cfg!(windows) { ';' } else { ':' };
    let first: Vec<&str> = path.split(sep).take(2).collect();
    let toolchain = py::show(&Path::new("src").join("third_party").join("rust-toolchain").join("bin"));
    assert!(first.contains(&toolchain.as_str()), "{first:?}");
    let buildtools = py::show(&Path::new("src").join("buildtools"));
    assert!(first.iter().any(|p| p.starts_with(&buildtools)), "{first:?}");
}

#[test]
fn test_only_rust_build_files_with_forward_slashes() {
    let porcelain = " M third_party/rust/litemap/v0_8/BUILD.gn\n\
                     ?? third_party/rust/adblock/v0_13/BUILD.gn\n \
                     M third_party/rust/regex/v1/README.chromium\n \
                     M chrome/BUILD.gn\n";
    assert_eq!(
        rc::changed_rust_build_files(porcelain),
        strings(&[
            "third_party/rust/adblock/v0_13/BUILD.gn",
            "third_party/rust/litemap/v0_8/BUILD.gn"
        ])
    );
}
