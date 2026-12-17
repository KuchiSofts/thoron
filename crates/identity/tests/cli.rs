// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The program itself, as the build runs it: its arguments, a whole tree renamed with its translations (GRIT
//! being a stand-in), the refusals and what it prints.

#[allow(dead_code)]
#[path = "../src/tests/fake_grit.rs"]
mod fake_grit;
#[allow(dead_code)]
#[path = "../src/tests/fixtures.rs"]
mod fixtures;

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use fixtures::*;
use thoron_identity::{generate_message_id, python_command, BRANDING_PATH, ICON_MAP, INSTALL_MODES_PATH};

const PROGRAM: &str = env!("CARGO_BIN_EXE_thoron-identity");
const USAGE: &str = "usage: thoron-identity [-h] --src SRC [--repo REPO] [--dry-run]\n                       \
                     [--without-linux-installer]\n";

struct Temp(PathBuf);

impl Temp {
    fn new(name: &str) -> Temp {
        let root = std::env::temp_dir().join(format!("thoron-identity-cli-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        Temp(root)
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("..")
}

fn run_in(dir: &Path, args: &[&str]) -> (Option<i32>, String, String) {
    let out = Command::new(PROGRAM).args(args).current_dir(dir).output().unwrap();
    (
        out.status.code(),
        String::from_utf8_lossy(&out.stdout).into(),
        String::from_utf8_lossy(&out.stderr).into(),
    )
}

fn has_python() -> bool {
    let python = python_command();
    Command::new(&python[0])
        .args(&python[1..])
        .args(["-c", "pass"])
        .output()
        .is_ok_and(|out| out.status.success())
}

fn write(path: &Path, data: &[u8]) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, data).unwrap();
}

fn every_file(root: &Path, out: &mut BTreeMap<PathBuf, Vec<u8>>) {
    for entry in fs::read_dir(root).unwrap() {
        let path = entry.unwrap().path();
        if path
            .file_name()
            .is_some_and(|name| name == ".git" || name == "__pycache__")
        {
            continue;
        }
        if path.is_dir() {
            every_file(&path, out);
        } else {
            out.insert(path.clone(), fs::read(&path).unwrap());
        }
    }
}

fn files(root: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    let mut out = BTreeMap::new();
    every_file(root, &mut out);
    out
}

const XTB: &str = "chrome/app/resources/chromium_strings_fi.xtb";
const GRD: &str = "chrome/app/chromium_strings.grd";

/// A tree as upstream's series leaves it, with one translation, in git (the program asks git for the string
/// files); `name_attrs` goes into the product name's message, `grit` puts the stand-in for GRIT in.
fn tree(root: &Path, name_attrs: &str, grit: bool) -> PathBuf {
    let src = root.join("src");
    write(&src.join(INSTALL_MODES_PATH), INSTALL_MODES.as_bytes());
    write(&src.join(BRANDING_PATH), BRANDING.as_bytes());
    for (_, dest) in ICON_MAP.iter() {
        write(&src.join(dest), b"old icon");
    }
    let overlay = [
        ("chrome/browser/thorium_flag_entries.h", FLAG_ENTRIES),
        ("components/webui/version/resources/about_version.html", VERSION_PAGE),
    ];
    let tables = EXE_FIXTURES
        .iter()
        .chain(&LINUX_FIXTURES)
        .chain(&overlay)
        .chain(&SURFACE_FIXTURES);
    for (rel, text) in tables.chain(&COM_FIXTURES) {
        write(&src.join(rel), text.as_bytes());
    }
    let grd = format!(
        "<grit>\n  <translations>\n    <file path=\"resources/chromium_strings_fi.xtb\" lang=\"fi\" />\n  \
         </translations>\n<message name=\"IDS_PRODUCT_NAME\"{name_attrs}>Thorium</message>\n{ABOUT}</grit>\n"
    );
    write(&src.join(GRD), grd.as_bytes());
    let xtb = format!(
        "<translation id=\"{}\">Thorium</translation>\n",
        generate_message_id("Thorium", "")
    );
    write(&src.join(XTB), xtb.as_bytes());
    if grit {
        for (rel, text) in fake_grit::FAKE_GRIT {
            write(&src.join(rel), text.as_bytes());
        }
    }
    for args in [&["init", "-q"][..], &["-c", "core.autocrlf=false", "add", "-A"]] {
        let status = Command::new("git").args(args).current_dir(&src).status().unwrap();
        assert!(status.success());
    }
    src
}

fn summary(files: usize, replacements: usize, remapped: usize, icons: usize, changed: usize, dry_run: bool) -> String {
    format!(
        "{{\n  \"strings\": {{\n    \"files\": {files},\n    \"replacements\": {replacements}\n  }},\n  \
         \"translation_ids_remapped\": {remapped},\n  \"icons\": {icons},\n  \"files_changed\": {changed},\n  \
         \"dry_run\": {dry_run}\n}}\n"
    )
}

#[test]
fn help_and_wrong_arguments() {
    let here = repo();
    let (code, out, err) = run_in(&here, &["--help"]);
    assert_eq!(code, Some(0));
    assert!(err.is_empty());
    assert!(out.starts_with(&format!(
        "{USAGE}\nApply Thoron's identity (Windows and Linux) to a Chromium tree"
    )));
    assert!(out.contains("is a no-op.\n    thoron-identity --src <Chromium src> [--dry-run]\n\noptions:\n"));
    assert!(out.contains("  --repo REPO           Thoron's repository, for the icons in branding/thoron/\n"));
    assert!(out.ends_with("                        P2.28); such a tree builds no Linux package\n"));
    assert_eq!(run_in(&here, &["-h"]).1, out);
    let (code, out, err) = run_in(&here, &[]);
    assert_eq!((code, out.as_str()), (Some(2), ""));
    assert_eq!(
        err,
        format!("{USAGE}thoron-identity: error: the following arguments are required: --src\n")
    );
    let (code, _, err) = run_in(&here, &["--src", "a", "--dry-run=1"]);
    assert_eq!(code, Some(2));
    assert_eq!(
        err,
        format!("{USAGE}thoron-identity: error: argument --dry-run: ignored explicit argument '1'\n")
    );
}

#[test]
fn a_folder_git_cannot_read_is_refused_with_its_words() {
    let tmp = Temp::new("missing");
    for src in ["no-such-tree", "--src=./no-such-tree/"] {
        let args: Vec<&str> = if src.starts_with("--") {
            vec![src]
        } else {
            vec!["--src", src]
        };
        let (code, out, err) = run_in(&tmp.0, &args);
        assert_eq!(code, Some(1), "{err}");
        assert_eq!(
            out,
            "git grep failed in no-such-tree: fatal: cannot change to 'no-such-tree': No such file or directory\n"
        );
    }
}

#[test]
fn a_string_file_that_is_not_utf8_stops_as_python_did() {
    let tmp = Temp::new("utf8");
    let src = tree(&tmp.0, "", false);
    write(&src.join("chrome/app/other.grdp"), b"<message>Thorium \xff</message>\n");
    let status = Command::new("git")
        .args(["-c", "core.autocrlf=false", "add", "-A"])
        .current_dir(&src)
        .status()
        .unwrap();
    assert!(status.success());
    let before = files(&src);
    let (code, out, err) = run_in(&tmp.0, &["--src", "src", "--repo", &repo().to_string_lossy()]);
    assert_eq!((code, out.as_str()), (Some(1), ""));
    assert_eq!(
        err,
        "UnicodeDecodeError: 'utf-8' codec can't decode byte 0xff in position 17: invalid start byte\n"
    );
    assert_eq!(files(&src), before);
}

#[test]
fn a_tree_is_renamed_with_its_translations_then_left_alone() {
    if !has_python() {
        eprintln!("no Python on this computer: the run with GRIT is not tested");
        return;
    }
    let tmp = Temp::new("tree");
    let src = tree(&tmp.0, "", true);
    let before = files(&src);
    let repo_arg = repo().to_string_lossy().into_owned();
    // a dry run plans everything and writes nothing
    let (code, out, err) = run_in(&tmp.0, &["--src", "src", "--repo", &repo_arg, "--dry-run"]);
    assert_eq!(code, Some(0), "{out}{err}");
    assert_eq!(
        out,
        format!(
            "fake GRIT read chromium_strings.grd\n{}",
            summary(2, 4, 1, 40, 107, true)
        )
    );
    assert_eq!(files(&src), before);
    // the run, from the repository: its icons without --repo
    let src_arg = src.to_string_lossy().into_owned();
    let (code, out, err) = run_in(&repo(), &["--src", &src_arg]);
    assert_eq!(code, Some(0), "{out}{err}");
    assert_eq!(
        out,
        format!(
            "fake GRIT read chromium_strings.grd\n{}",
            summary(2, 4, 1, 40, 107, false)
        )
    );
    let xtb = fs::read_to_string(src.join(XTB)).unwrap();
    assert_eq!(
        xtb,
        format!(
            "<translation id=\"{}\">Thoron</translation>\n",
            generate_message_id("Thoron", "")
        )
    );
    let grd = fs::read_to_string(src.join(GRD)).unwrap();
    assert!(grd.contains("<message name=\"IDS_PRODUCT_NAME\">Thoron</message>"));
    assert!(grd.contains("The Chromium Authors, Alex313031 and KuchiSofts"));
    let (source, dest) = &ICON_MAP[0];
    assert_eq!(
        fs::read(src.join(dest)).unwrap(),
        fs::read(repo().join(source)).unwrap()
    );
    // again: nothing left to do
    let after = files(&src);
    let (code, out, err) = run_in(&tmp.0, &["--src", "src", "--repo", &repo_arg]);
    assert_eq!(code, Some(0), "{out}{err}");
    assert_eq!(out, summary(0, 0, 0, 0, 0, false));
    assert_eq!(files(&src), after);
}

#[test]
fn without_grit_or_with_an_id_grit_made_otherwise_nothing_changes() {
    if !has_python() {
        eprintln!("no Python on this computer: the run with GRIT is not tested");
        return;
    }
    let repo_arg = repo().to_string_lossy().into_owned();
    let tmp = Temp::new("no-grit");
    let src = tree(&tmp.0, "", false);
    let before = files(&src);
    let (code, out, err) = run_in(&tmp.0, &["--src", "src", "--repo", &repo_arg]);
    assert_eq!(code, Some(1), "{err}");
    assert_eq!(out, "nothing was changed:\n  translation IDs: No module named 'grit'\n");
    assert_eq!(files(&src), before);
    let tmp = Temp::new("other-id");
    let src = tree(&tmp.0, " fake_id=\"123\"", true);
    let before = files(&src);
    let (code, out, err) = run_in(&tmp.0, &["--src", "src", "--repo", &repo_arg]);
    assert_eq!(code, Some(1), "{err}");
    assert_eq!(
        out,
        "fake GRIT read chromium_strings.grd\nnothing was changed:\n  translation IDs: translation ID 123 cannot be \
         reproduced; refusing to guess new IDs\n"
    );
    assert_eq!(files(&src), before);
}
