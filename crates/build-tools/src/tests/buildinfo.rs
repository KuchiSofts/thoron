// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The tests of `thoron-build buildinfo`.

use std::path::{Path, PathBuf};

use super::{write, GitRepo, Temp};
use crate::buildinfo as bi;
use crate::py;
use thoron_common::pyjson::{self, Style, Value};

const KEYS: [&str; 17] = [
    "schema",
    "product",
    "variant",
    "chromium_version",
    "chromium_tag",
    "source_tag",
    "thoron_commit",
    "thoron_dirty",
    "upstream_ref",
    "depot_tools_commit",
    "gn_args_sha256",
    "gn_args",
    "toolchain",
    "host",
    "started_utc",
    "finished_utc",
    "duration_s",
];

fn make_src(tmp: &Path) -> PathBuf {
    let src = tmp.join("chromium").join("src");
    write(
        &src.join("chrome").join("VERSION"),
        py::platform_newlines("MAJOR=156\nMINOR=0\nBUILD=8078\nPATCH=28\n"),
    );
    src
}

#[allow(clippy::too_many_arguments)]
fn collect(
    tmp: &Path,
    src: &Path,
    repo: &Path,
    upstream_ref: &str,
    variant: &str,
    args_text: &str,
    toolchain: &Value,
    times: (f64, f64),
) -> Value {
    bi::collect(&bi::Inputs {
        build_root: tmp,
        src,
        thoron_repo: repo,
        upstream_ref,
        variant,
        args_text,
        toolchain,
        started: times.0,
        finished: times.1,
    })
    .expect("collect")
}

/// What `source_problems` of `thoron-release release` asks of a record (ROADMAP L.2).
fn source_problems(info: &Value, thoron: &str, chromium: &str) -> Vec<String> {
    let mut out = Vec::new();
    match info.get("source_tag") {
        Some(Value::Str(tag)) if !tag.is_empty() => {
            let tag = tag.to_string_lossy();
            if tag != format!("v{thoron}") {
                out.push(format!(
                    "the source tag is {tag}, and the build is Thoron {thoron} (v{thoron})"
                ));
            }
        }
        _ => out.push("no source tag (source_tag)".into()),
    }
    match info.get("chromium_tag") {
        Some(Value::Str(tag)) if !tag.is_empty() => {
            let tag = tag.to_string_lossy();
            if tag != chromium {
                out.push(format!(
                    "the Chromium tag is {tag}, and the build is made of Chromium {chromium}"
                ));
            }
        }
        _ => out.push("no Chromium tag (chromium_tag)".into()),
    }
    let commit_ok = matches!(info.get("thoron_commit"), Some(Value::Str(c)) if c.as_str().is_some_and(|c| c.len() == 40 && c.chars().all(|x| x.is_ascii_hexdigit() && !x.is_ascii_uppercase())));
    if !commit_ok {
        out.push("no commit (thoron_commit) for the source tag to stand on".into());
    }
    if info.get("thoron_dirty") != Some(&Value::Bool(false)) {
        out.push(
            "the build was not made from a tree with nothing uncommitted (thoron_dirty): the source tag would not hold \
             what was built"
                .into(),
        );
    }
    out
}

fn text_of(info: &Value, key: &str) -> Value {
    info.get(key).cloned().unwrap_or(Value::Null)
}

#[test]
#[allow(non_snake_case)]
fn test_chromium_version_reads_VERSION_file() {
    let tmp = Temp::new("thoron-test-");
    assert_eq!(bi::chromium_version(&make_src(tmp.path())).unwrap(), "156.0.8078.28");
}

#[test]
fn test_the_source_of_a_release_build_is_named_by_its_two_tags() {
    let tmp = Temp::new("thoron-test-");
    let src = make_src(tmp.path());
    assert_eq!(
        (bi::chromium_tag(&src).unwrap(), bi::source_tag(&src).unwrap()),
        ("156.0.8078.28".to_string(), None)
    );
    write(
        &src.join("chrome").join("VERSION"),
        py::platform_newlines("MAJOR=158\nMINOR=0\nBUILD=8127\nPATCH=3001\nTHORON_REBUILD=1\nTHORON_VERSION=0.1.2\n"),
    );
    assert_eq!(bi::chromium_version(&src).unwrap(), "158.0.8127.3001"); // the build number
    assert_eq!(bi::chromium_tag(&src).unwrap(), "158.0.8127.30"); // Chromium's own, without the rebuild
    assert_eq!(bi::source_tag(&src).unwrap().as_deref(), Some("v0.1.2"));
    let repo = GitRepo::new();
    repo.write("a.txt", b"x\n");
    let commit = repo.commit("init");
    let record = || {
        collect(
            tmp.path(),
            &src,
            &repo.path,
            "x",
            "v",
            "",
            &Value::Map(Default::default()),
            (1.0, 2.0),
        )
    };
    let info = record();
    assert_eq!(
        (
            text_of(&info, "chromium_tag"),
            text_of(&info, "source_tag"),
            text_of(&info, "thoron_commit"),
            text_of(&info, "thoron_dirty")
        ),
        (
            Value::str("158.0.8127.30"),
            Value::str("v0.1.2"),
            Value::from(commit),
            Value::Bool(false)
        )
    );
    // what the release script asks of a record (ROADMAP L.2) is what this one says
    assert_eq!(source_problems(&info, "0.1.2", "158.0.8127.30"), Vec::<String>::new());
    repo.write("b.txt", b"not committed\n");
    assert!(source_problems(&record(), "0.1.2", "158.0.8127.30")[0].contains("nothing uncommitted"));
}

#[test]
fn test_gn_args_digest_ignores_comments_and_order() {
    let a = "# comment\nis_official_build = true\n\nuse_avx2 = true  # inline\n";
    let b = "use_avx2 = true\n# other comment\nis_official_build = true\n";
    let c = "use_avx2 = false\nis_official_build = true\n";
    assert_eq!(bi::gn_args_digest(a), bi::gn_args_digest(b));
    assert_ne!(bi::gn_args_digest(a), bi::gn_args_digest(c));
}

#[test]
fn test_redact_relativizes_and_hides_user_paths() {
    assert_eq!(
        bi::redact("C:\\thoron-build\\chromium\\src", "C:\\thoron-build"),
        "<build_root>/chromium/src"
    );
    assert_eq!(bi::redact("C:\\Users\\Someone\\x", "C:\\thoron-build"), "<redacted>"); // privacy-check: allow
    assert_eq!(bi::redact("/home/someone/x", "/opt/b"), "<redacted>"); // privacy-check: allow
    assert_eq!(
        bi::redact("C:\\Program Files\\VS\\18", "C:\\thoron-build"),
        "C:\\Program Files\\VS\\18"
    );
}

#[test]
fn test_collect_has_schema_and_no_personal_paths() {
    let tmp = Temp::new("thoron-test-");
    let repo = GitRepo::new();
    repo.write("a.txt", b"x\n");
    repo.commit("init");
    let toolchain = Value::Map(
        vec![
            ("vs".into(), Value::str("C:\\Users\\Someone\\VS")), // privacy-check: allow
            ("sdk".into(), Value::str("10.0.28000.0")),
        ]
        .into(),
    );
    let info = collect(
        tmp.path(),
        &make_src(tmp.path()),
        &repo.path,
        "gz83 M156.0.8078.28 de9a1bc6",
        "win-x64-avx2",
        "is_official_build = true\n",
        &toolchain,
        (1_700_000_000.0, 1_700_003_600.5),
    );
    let keys: Vec<&str> = info
        .as_map()
        .unwrap()
        .iter()
        .map(|(k, _)| k.as_str().unwrap())
        .collect();
    let mut sorted_keys = keys.clone();
    sorted_keys.sort();
    let mut expected = KEYS.to_vec();
    expected.sort();
    assert_eq!(sorted_keys, expected);
    assert_eq!(text_of(&info, "schema"), Value::int(1));
    assert_eq!(text_of(&info, "product"), Value::str("Thoron"));
    assert_eq!(text_of(&info, "chromium_version"), Value::str("156.0.8078.28"));
    assert_eq!(text_of(&info, "duration_s"), Value::int(3600));
    assert!(text_of(&info, "started_utc").as_str().unwrap().ends_with('Z'));
    assert_eq!(text_of(&info, "started_utc"), Value::str("2023-11-14T22:13:20Z"));
    let dumped = pyjson::dumps(&info, Style::default().indent(0));
    assert!(!dumped.contains("Someone"));
    assert!(!dumped.contains(&py::show(tmp.path()).replace('\\', "\\\\")));
}

#[test]
fn test_paths_anywhere_in_any_string_are_scrubbed() {
    let tmp = Temp::new("thoron-test-");
    let posix = py::show(tmp.path()).replace('\\', "/");
    let args = format!(
        "pgo_data_path = \"C:/Users/Someone/pgo/chrome.profdata\"\nextra_dir = \"{posix}/chromium/extra\"\n" // privacy-check: allow
    );
    let note = "InstalledDir: C:\\Users\\Someone\\VS"; // privacy-check: allow
    let home = "/home/someone/sdk"; // privacy-check: allow
    let toolchain = Value::Map(
        vec![
            ("vs".into(), Value::Map(vec![("note".into(), Value::str(note))].into())),
            ("paths".into(), Value::List(vec![Value::str(home), Value::str("ok")])),
        ]
        .into(),
    );
    let src = make_src(tmp.path());
    let info = collect(tmp.path(), &src, tmp.path(), "x", "v", &args, &toolchain, (1.0, 2.0));
    let dumped = pyjson::dumps(&info, Style::default().indent(0));
    assert!(!dumped.contains("omeone"));
    assert!(!dumped.contains(&posix));
    assert!(dumped.contains("<build_root>/chromium/extra"));
    assert_eq!(text_of(&info, "gn_args_sha256"), Value::from(bi::gn_args_digest(&args)));
    // digest of the real args
}

#[test]
fn test_write_refuses_a_personal_path() {
    let tmp = Temp::new("thoron-test-");
    let out = tmp.path().join("BUILDINFO.json");
    let info = Value::Map(vec![("note".into(), Value::str("copied from C:\\Users\\Someone\\x"))].into()); // privacy-check: allow
    assert!(bi::write(&out, &info).is_err_and(|f| f.is("ValueError")));
    assert!(!out.exists());
}

#[test]
fn test_written_record_is_sorted_and_ends_with_a_newline() {
    let tmp = Temp::new("thoron-test-");
    let out = tmp.path().join("BUILDINFO.json");
    let info = Value::Map(vec![("b".into(), Value::int(1)), ("a".into(), Value::Float(0.5))].into());
    bi::write(&out, &info).unwrap();
    assert_eq!(
        std::fs::read_to_string(&out).unwrap(),
        "{\n  \"a\": 0.5,\n  \"b\": 1\n}\n"
    );
}

#[test]
fn test_scrub_follows_python_lookarounds() {
    // the root only where it ends (a separator, a space, a quote or the end), and /users/ only after a non-word
    assert_eq!(
        bi::scrub("C:\\b\\x C:\\bx C:/B", "C:\\b"),
        "<build_root>\\x C:\\bx <build_root>"
    );
    assert_eq!(bi::scrub("a/users/x /users/y", "Q:"), "a/users/x <redacted>"); // privacy-check: allow
    assert_eq!(bi::scrub(".users/x", "Q:"), ".users/x");
    assert_eq!(bi::scrub("x /home/me, y", "Q:"), "x <redacted>, y"); // privacy-check: allow
}

#[test]
fn test_windows_release_names() {
    assert_eq!(bi::windows_release((10, 0, 26100), true), "11");
    assert_eq!(bi::windows_release((10, 0, 19045), true), "10");
    assert_eq!(bi::windows_release((10, 0, 20348), false), "2022Server");
}
