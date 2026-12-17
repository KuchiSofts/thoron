// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! Thoron's version numbers (ROADMAP P2.14, P2.24).

use std::fs;

use super::support::{arg, git, run, Temp};
use crate::version as v;

const VERSION_FILE: &str = "MAJOR=158\nMINOR=0\nBUILD=8127\nPATCH=30\n";

fn says(result: Result<String, v::VersionError>, part: &str) {
    match result {
        Err(e) => assert!(e.0.contains(part), "{} does not say {part}", e.0),
        Ok(text) => panic!("not refused: {text}"),
    }
}

#[test]
fn test_first_build_and_rebuilds() {
    assert_eq!(v::thoron_version("158.0.8127.30", 0).unwrap(), "158.0.8127.3000");
    assert_eq!(v::thoron_version("158.0.8127.30", 1).unwrap(), "158.0.8127.3001");
    assert_eq!(v::thoron_version("158.0.8127.30", 99).unwrap(), "158.0.8127.3099");
}

#[test]
fn test_chromium_version_comes_back() {
    assert_eq!(v::split("158.0.8127.3001").unwrap(), ("158.0.8127.30".to_string(), 1));
    assert_eq!(v::split("158.0.8127.0").unwrap(), ("158.0.8127.0".to_string(), 0));
}

#[test]
fn test_order_newer_chromium_beats_every_rebuild() {
    let rebuild = v::thoron_version("158.0.8127.30", 99).unwrap();
    let next_chromium = v::thoron_version("158.0.8127.45", 0).unwrap();
    assert!(v::key(&rebuild).unwrap() < v::key(&next_chromium).unwrap());
    assert!(v::key(&v::thoron_version("158.0.8127.30", 1).unwrap()).unwrap() < v::key(&rebuild).unwrap());
    assert!(
        v::key(&v::thoron_version("158.0.8127.300", 5).unwrap()).unwrap()
            < v::key(&v::thoron_version("159.0.8200.1", 0).unwrap()).unwrap()
    );
}

#[test]
fn test_fits_the_windows_version_resource() {
    assert_eq!(v::thoron_version("158.0.8127.655", 35).unwrap(), "158.0.8127.65535");
    says(v::thoron_version("158.0.8127.656", 0), "65535");
}

#[test]
fn test_rebuild_range() {
    for bad in [-1, 100] {
        assert!(v::thoron_version("158.0.8127.30", bad).is_err());
    }
}

#[test]
fn test_rejects_malformed_versions() {
    for bad in ["158.0.8127", "158.0.8127.30.1", "158.a.8127.30", "158.0.8127.-1", ""] {
        assert!(v::key(bad).is_err(), "{bad}");
    }
}

#[test]
fn test_new_release_must_be_higher() {
    assert!(v::check_new("158.0.8127.3001", "158.0.8127.3000").is_empty());
    assert!(!v::check_new("158.0.8127.3000", "158.0.8127.3000").is_empty());
    assert!(!v::check_new("158.0.8127.2999", "158.0.8127.3000").is_empty());
}

#[test]
fn test_plain_chromium_numbers_of_the_old_scheme_are_older() {
    // The owner's Thoron 156 install (P2.20) carries the plain Chromium number.
    assert!(v::check_new("156.0.8078.2801", "156.0.8078.28").is_empty());
    assert!(v::check_new("158.0.8127.3000", "156.0.8078.28").is_empty());
}

#[test]
fn test_set_rewrites_only_patch_and_is_idempotent() {
    let out = v::set_version_file(VERSION_FILE, 1).unwrap();
    assert_eq!(out, "MAJOR=158\nMINOR=0\nBUILD=8127\nPATCH=3001\nTHORON_REBUILD=1\n");
    assert_eq!(
        v::set_version_file(&VERSION_FILE.replace('\n', "\r\n"), 1)
            .unwrap()
            .matches("\r\n")
            .count(),
        5
    );
    says(v::set_version_file(&out, 2), "already"); // never encode twice
}

#[test]
fn test_a_converted_file_moves_on_to_a_later_rebuild_only() {
    let first = v::set_version_file(VERSION_FILE, 0).unwrap();
    let out = v::rebuild_version_file(&first, 1).unwrap();
    assert_eq!(out, "MAJOR=158\nMINOR=0\nBUILD=8127\nPATCH=3001\nTHORON_REBUILD=1\n");
    assert_eq!(
        v::rebuild_version_file(&out.replace('\n', "\r\n"), 5)
            .unwrap()
            .matches("\r\n")
            .count(),
        5
    );
    for back in [1, 0] {
        says(v::rebuild_version_file(&out, back), "higher");
    }
    says(v::rebuild_version_file(VERSION_FILE, 1), "not converted");
    // a file whose two numbers disagree was changed by hand: nothing is guessed
    says(
        v::rebuild_version_file(&out.replace("THORON_REBUILD=1", "THORON_REBUILD=4"), 5),
        "disagree",
    );
    says(v::rebuild_version_file(&out, 100), "rebuild must be");
}

fn chrome_tree(tmp: &Temp, text: &str) -> String {
    fs::create_dir_all(tmp.join("chrome")).unwrap();
    fs::write(tmp.join("chrome").join("VERSION"), text).unwrap();
    arg(tmp.path())
}

fn version_text(tmp: &Temp) -> String {
    fs::read_to_string(tmp.join("chrome").join("VERSION")).unwrap()
}

/// A repository whose tags are these.
fn tagged_repo(tags: &[&str]) -> Temp {
    let repo = Temp::new("version-tags");
    git(repo.path(), &["init", "-q", "-b", "main"]);
    fs::write(repo.join("a.txt"), b"x\n").unwrap();
    git(repo.path(), &["add", "-A"]);
    git(repo.path(), &["commit", "-q", "-m", "init"]);
    for tag in tags {
        git(repo.path(), &["tag", tag]);
    }
    repo
}

#[test]
fn test_cli_rebuild_raises_nothing_on_its_own() {
    // the build number rose alone before, and the tags could not say whether it rose since the last release:
    // it rises with the version now, in one step
    let tmp = Temp::new("version");
    let repo = tagged_repo(&["v0.1.9"]);
    let repo = arg(repo.path());
    let converted = v::thoron_version_file(&v::set_version_file(VERSION_FILE, 0).unwrap(), "0.1.9").unwrap();
    let src = chrome_tree(&tmp, &converted);
    for args in [
        vec!["rebuild", "--src", &src, "--to", "1", "--repo", &repo],
        vec!["rebuild", "--src", &src, "--to", "1"],
        vec!["rebuild", "--to", "x"],
        vec!["rebuild"],
    ] {
        let (code, out, err) = run(v::main, &args);
        assert_eq!((code, out.as_str()), (2, ""), "{args:?}");
        assert_eq!(
            err,
            "version: `rebuild` raises nothing on its own any more: the build number rises with Thoron's version, \
             once for each release, in one step: thoron-release version thoron --src <chromium src> --to <x.y.z> \
             --rebuild <n> --repo <repository>\n",
            "{args:?}"
        );
        assert_eq!(version_text(&tmp), converted);
    }
}

#[test]
fn test_thoron_versions_are_three_numbers_and_only_go_up() {
    assert_eq!(v::thoron_key("0.1.1").unwrap(), [0, 1, 1]);
    assert!(v::thoron_key("0.1.9").unwrap() < v::thoron_key("0.1.10").unwrap());
    assert!(v::thoron_key("0.9.9").unwrap() < v::thoron_key("1.0.0").unwrap());
    for bad in ["", "0.1", "0.1.1.1", "v0.1.1", "0.1.x", "0.1.-1", "00000.1.1"] {
        assert!(v::thoron_key(bad).is_err(), "{bad}");
    }
    assert!(v::check_thoron("0.1.2", "0.1.1").is_empty());
    assert!(!v::check_thoron("0.1.1", "0.1.1").is_empty());
    assert!(!v::check_thoron("0.1.0", "0.1.1").is_empty());
}

#[test]
fn test_the_thoron_version_is_written_next_to_the_build_number() {
    let converted = v::set_version_file(VERSION_FILE, 1).unwrap();
    let out = v::thoron_version_file(&converted, "0.1.1").unwrap();
    assert_eq!(
        out,
        "MAJOR=158\nMINOR=0\nBUILD=8127\nPATCH=3001\nTHORON_REBUILD=1\nTHORON_VERSION=0.1.1\n"
    );
    let later = v::thoron_version_file(&out, "0.1.2").unwrap();
    assert!(later.contains("THORON_VERSION=0.1.2\n"));
    assert!(!later.contains("0.1.1"));
    assert_eq!(
        v::thoron_version_file(&out.replace('\n', "\r\n"), "0.2.0")
            .unwrap()
            .matches("\r\n")
            .count(),
        6
    );
    for not_higher in ["0.1.1", "0.1.0"] {
        says(v::thoron_version_file(&out, not_higher), "higher");
    }
    // a plain Chromium file is converted first: the two belong together
    says(v::thoron_version_file(VERSION_FILE, "0.1.1"), "not converted");
    // a rebuild keeps the Thoron version
    assert!(v::rebuild_version_file(&out, 2)
        .unwrap()
        .contains("THORON_VERSION=0.1.1"));
}

#[test]
fn test_cli_thoron() {
    let tmp = Temp::new("version");
    let repo = tagged_repo(&[]);
    let repo = arg(repo.path());
    let converted = v::set_version_file(VERSION_FILE, 1).unwrap();
    let src = chrome_tree(&tmp, &converted);
    let thoron = |to: &str, rebuild: &str| {
        run(
            v::main,
            &[
                "thoron",
                "--src",
                &src,
                "--to",
                to,
                "--rebuild",
                rebuild,
                "--repo",
                &repo,
            ],
        )
    };
    // a tree without a Thoron version takes the first one and no other
    for other in ["0.1.2", "0.2.0", "0.1.0", "1.0.0", "0.1.01", "next"] {
        let (code, out, err) = thoron(other, "1");
        assert_eq!((code, out.as_str()), (2, ""), "{other}");
        assert_eq!(
            err,
            format!("version: Thoron {other} is not the first version: with no release yet a tree takes 0.1.1\n")
        );
        assert_eq!(version_text(&tmp), converted);
    }
    // the build number does not go back, and nothing is changed when it would
    let (code, _, err) = thoron("0.1.1", "0");
    assert_eq!(code, 2);
    assert_eq!(err, "version: rebuild 0 is not higher than the current one (1)\n");
    assert_eq!(version_text(&tmp), converted);
    // the rebuild number a new Chromium's `set` gave the tree is kept
    assert_eq!(
        thoron("0.1.1", "1"),
        (0, "Thoron 0.1.1 (build 158.0.8127.3001)\n".to_string(), String::new())
    );
    assert!(version_text(&tmp).contains("THORON_VERSION=0.1.1"));
    assert_eq!(thoron("0.1.1", "1").0, 2);
    assert_eq!(thoron("0.1.2", "2").0, 2);
    for (args, missing) in [
        (
            vec!["thoron", "--src", &src, "--to", "0.1.2", "--rebuild", "2"],
            "--repo",
        ),
        (
            vec!["thoron", "--src", &src, "--to", "0.1.2", "--repo", &repo],
            "--rebuild",
        ),
        (vec!["thoron", "--src", &src, "--rebuild", "2", "--repo", &repo], "--to"),
    ] {
        let (code, _, err) = run(v::main, &args);
        assert_eq!(code, 2);
        assert!(
            err.contains(&format!("the following arguments are required: {missing}")),
            "{err}"
        );
    }
    assert_eq!(
        run(
            v::main,
            &["check", "--new-thoron", "0.1.2", "--previous-thoron", "0.1.1"]
        )
        .0,
        0
    );
    assert_eq!(
        run(
            v::main,
            &["check", "--new-thoron", "0.1.1", "--previous-thoron", "0.1.1"]
        )
        .0,
        1
    );
}

fn tags(names: &[&str]) -> Vec<String> {
    names.iter().map(|n| n.to_string()).collect()
}

#[test]
fn test_a_tree_is_raised_once_for_each_release() {
    // a tree without a Thoron version was not raised
    assert_eq!(v::raise_problem(None, &tags(&[])), None);
    assert_eq!(v::raise_problem(Some(""), &tags(&["v0.1.9"])), None);
    // the tree of a published release: the first raise after it
    assert_eq!(v::raise_problem(Some("0.1.9"), &tags(&["v0.1.5", "v0.1.9"])), None);
    assert_eq!(v::raise_problem(Some("0.1.5"), &tags(&["v0.1.5", "v0.1.9"])), None);
    // raised and not released
    let problem = v::raise_problem(Some("0.1.10"), &tags(&["v0.1.5", "v0.1.9"])).unwrap();
    assert!(
        problem
            .starts_with("Thoron 0.1.10 is not released yet (the repository has no tag v0.1.10; fetch the tags first)"),
        "{problem}"
    );
    assert!(problem.contains("rise once for each release"), "{problem}");
    assert!(problem.contains("this tree was raised already"), "{problem}");
    // no tags at all (not fetched), and tags that are no releases
    assert!(v::raise_problem(Some("0.1.9"), &tags(&[])).is_some());
    for other in ["0.1.10", "v0.1.10-rc1", "v0.1.10.0", "adblock-resources", "v0.1.1"] {
        assert!(v::raise_problem(Some("0.1.10"), &tags(&[other])).is_some(), "{other}");
    }
    // a version that is none is no release
    assert!(v::raise_problem(Some("next"), &tags(&["vnext", "v0.1.9"])).is_some());
}

#[test]
fn test_a_raise_goes_to_the_version_right_after_the_newest_release() {
    let released = tags(&["v0.1.5", "v0.1.9", "adblock-resources"]);
    assert_eq!(v::next_problem("0.1.10", &released), None);
    assert_eq!(v::next_problem("0.2.0", &released), None);
    for other in ["0.1.9", "0.1.11", "0.1.12", "0.2.1", "1.0.0", "0.1.010", "v0.1.10", ""] {
        assert_eq!(
            v::next_problem(other, &released).unwrap(),
            format!(
                "Thoron {other} does not follow the newest release 0.1.9: a tree is raised to 0.1.10 or 0.2.0 (the \
                 repository's tags are the releases; fetch them first)"
            )
        );
    }
    // with no release yet, the first version only
    assert_eq!(v::next_problem("0.1.1", &tags(&[])), None);
    assert_eq!(
        v::next_problem("0.1.2", &tags(&["adblock-resources"])).unwrap(),
        "Thoron 0.1.2 is not the first version: with no release yet a tree takes 0.1.1"
    );
}

#[test]
fn test_the_version_and_the_build_number_rise_in_one_step() {
    let released = v::thoron_version_file(&v::set_version_file(VERSION_FILE, 1).unwrap(), "0.1.9").unwrap();
    // the next rebuild of the same Chromium
    let raised = v::raised_version_file(&released, "0.1.10", 2).unwrap();
    assert!(
        raised.contains("PATCH=3002\n") && raised.contains("THORON_REBUILD=2\n"),
        "{raised}"
    );
    assert!(raised.contains("THORON_VERSION=0.1.10\n"), "{raised}");
    // a new Chromium raised the build number already (a tree fresh from `set`, with no Thoron version): the
    // rebuild number it has is kept, or raised
    let fresh = v::set_version_file(VERSION_FILE, 1).unwrap();
    let kept = v::raised_version_file(&fresh, "0.1.10", 1).unwrap();
    assert!(
        kept.contains("PATCH=3001\n") && kept.contains("THORON_VERSION=0.1.10\n"),
        "{kept}"
    );
    assert!(v::raised_version_file(&fresh, "0.1.10", 2)
        .unwrap()
        .contains("PATCH=3002\n"));
    // on the Chromium of the release before, the version never rises over the same build number: such a tree
    // could not be released, and could not be raised again
    says(
        v::raised_version_file(&released, "0.1.10", 1),
        "rebuild 1 is not higher than the current one (1)",
    );
    // never back, never out of range, and never a version that is not higher
    says(
        v::raised_version_file(&released, "0.1.10", 0),
        "rebuild 0 is not higher than the current one (1)",
    );
    says(
        v::raised_version_file(&fresh, "0.1.10", 0),
        "rebuild 0 is not higher than the current one (1)",
    );
    says(v::raised_version_file(&released, "0.1.10", 100), "rebuild must be 0-99");
    assert!(v::raised_version_file(&released, "0.1.8", 2).is_err());
    assert!(v::raised_version_file(&released, "0.1", 2).is_err());
    // a tree that is not converted has no rebuild number to raise
    says(
        v::raised_version_file(VERSION_FILE, "0.1.10", 1),
        "chrome/VERSION is not converted yet: use `set` first",
    );
}

#[test]
fn test_cli_thoron_refuses_a_tree_that_was_raised_and_not_released() {
    let repo = tagged_repo(&["v0.1.5", "v0.1.9"]);
    let path = arg(repo.path());
    let tmp = Temp::new("version");
    // the tree as the release 0.1.9 left it
    let released = v::thoron_version_file(&v::set_version_file(VERSION_FILE, 1).unwrap(), "0.1.9").unwrap();
    let src = chrome_tree(&tmp, &released);
    let thoron = |to: &str, rebuild: &str| {
        run(
            v::main,
            &[
                "thoron",
                "--src",
                &src,
                "--to",
                to,
                "--rebuild",
                rebuild,
                "--repo",
                &path,
            ],
        )
    };
    // not to a version that does not follow the release
    for other in ["0.1.11", "0.1.9", "0.2.1"] {
        let (code, out, err) = thoron(other, "2");
        assert_eq!((code, out.as_str()), (2, ""));
        assert!(
            err.starts_with(&format!(
                "version: Thoron {other} does not follow the newest release 0.1.9: a tree is raised to 0.1.10 or 0.2.0"
            )),
            "{err}"
        );
        assert_eq!(version_text(&tmp), released);
    }
    // nor over the build number the release had
    let (code, out, err) = thoron("0.1.10", "1");
    assert_eq!((code, out.as_str()), (2, ""));
    assert_eq!(err, "version: rebuild 1 is not higher than the current one (1)\n");
    assert_eq!(version_text(&tmp), released);
    // the first raise after the release: the version and the build number together
    let (code, out, err) = thoron("0.1.10", "2");
    assert_eq!(
        (code, out.as_str()),
        (0, "Thoron 0.1.10 (build 158.0.8127.3002)\n"),
        "{err}"
    );
    let raised = version_text(&tmp);
    // raised and not released: it does not rise again, in either number, and the file stays as it is
    for (code, out, err) in [
        thoron("0.1.11", "3"),
        thoron("0.2.0", "3"),
        thoron("0.1.10", "3"),
        thoron("0.1.10", "2"),
    ] {
        assert_eq!((code, out.as_str()), (2, ""));
        assert!(
            err.starts_with("version: Thoron 0.1.10 is not released yet (the repository has no tag v0.1.10;"),
            "{err}"
        );
        assert!(
            err.contains("Everything finished until then ships as Thoron 0.1.10"),
            "{err}"
        );
        assert!(
            err.ends_with("A raise that was withdrawn is undone by hand, in chrome/VERSION\n"),
            "{err}"
        );
        assert_eq!(version_text(&tmp), raised);
    }
    // once 0.1.10 is published, the tree is raised for the next release
    git(repo.path(), &["tag", "v0.1.10"]);
    assert_eq!(thoron("0.1.12", "3").0, 2);
    assert_eq!(thoron("0.1.11", "3").0, 0);
    let text = version_text(&tmp);
    assert!(
        text.contains("PATCH=3003") && text.contains("THORON_VERSION=0.1.11"),
        "{text}"
    );
    // a folder that is no repository has no tags to read
    let nowhere = arg(&repo.join("missing"));
    assert_eq!(
        run(
            v::main,
            &[
                "thoron",
                "--src",
                &src,
                "--to",
                "0.1.12",
                "--rebuild",
                "4",
                "--repo",
                &nowhere
            ]
        )
        .0,
        2
    );
}

#[test]
fn test_a_tree_whose_raise_was_withdrawn_by_hand_is_released_as_it_is() {
    // a raise to 0.1.11 was withdrawn in chrome/VERSION by hand, the one way back: the tree is at 0.1.10 again,
    // with the build number 0.1.10 had, and 0.1.10 is not released
    let repo = tagged_repo(&["v0.1.5", "v0.1.9"]);
    let path = arg(repo.path());
    let tmp = Temp::new("version");
    let tree = "MAJOR=160\nMINOR=0\nBUILD=8195\nPATCH=1901\nTHORON_REBUILD=1\nTHORON_VERSION=0.1.10\n";
    let src = chrome_tree(&tmp, tree);
    // no version command changes it
    for args in [
        vec![
            "thoron",
            "--src",
            &src,
            "--to",
            "0.1.11",
            "--rebuild",
            "2",
            "--repo",
            &path,
        ],
        vec![
            "thoron",
            "--src",
            &src,
            "--to",
            "0.1.10",
            "--rebuild",
            "1",
            "--repo",
            &path,
        ],
        vec![
            "thoron",
            "--src",
            &src,
            "--to",
            "0.1.10",
            "--rebuild",
            "2",
            "--repo",
            &path,
        ],
        vec!["rebuild", "--src", &src, "--to", "2", "--repo", &path],
    ] {
        let (code, out, _) = run(v::main, &args);
        assert_eq!((code, out.as_str()), (2, ""), "{args:?}");
        assert_eq!(version_text(&tmp), tree);
    }
    // and prepare takes it as the next release
    let released = tags(&["v0.1.5", "v0.1.9"]);
    assert_eq!(
        crate::release::thoron_version_problems(Some("0.1.10"), &released),
        Vec::<String>::new()
    );
    assert_eq!(run(v::main, &["next", "--repo", &path]).1, "0.1.10\n");
    // after 0.1.10 is published, the next raise is one step
    git(repo.path(), &["tag", "v0.1.10"]);
    let (code, out, err) = run(
        v::main,
        &[
            "thoron",
            "--src",
            &src,
            "--to",
            "0.1.11",
            "--rebuild",
            "2",
            "--repo",
            &path,
        ],
    );
    assert_eq!(
        (code, out.as_str()),
        (0, "Thoron 0.1.11 (build 160.0.8195.1902)\n"),
        "{err}"
    );
}

#[test]
fn test_cli_set_and_show() {
    let tmp = Temp::new("version");
    let src = chrome_tree(&tmp, VERSION_FILE);
    assert_eq!(run(v::main, &["set", "--src", &src, "--rebuild", "2"]).0, 0);
    assert!(version_text(&tmp).contains("PATCH=3002"));
    assert_eq!(
        run(
            v::main,
            &["check", "--new", "158.0.8127.3002", "--previous", "158.0.8127.3002"]
        )
        .0,
        1
    );
}

#[test]
fn test_the_first_release_and_what_follows_one() {
    assert_eq!(v::next_thoron(None).unwrap(), vec!["0.1.1"]);
    assert_eq!(v::next_thoron(Some("0.1.1")).unwrap(), vec!["0.1.2", "0.2.0"]);
    assert_eq!(v::next_thoron(Some("0.2.9")).unwrap(), vec!["0.2.10", "0.3.0"]);
}

#[test]
fn test_a_release_is_higher_than_the_last_one_and_may_skip_numbers() {
    // every finished stage raises the version, so a release may skip the numbers between two releases
    for (new, previous) in [
        ("0.1.1", None),
        ("0.1.5", None),
        ("0.1.2", Some("0.1.1")),
        ("0.1.5", Some("0.1.1")),
        ("0.2.0", Some("0.1.7")),
        ("0.2.1", Some("0.1.1")),
        ("0.1.10", Some("0.1.9")),
    ] {
        assert!(v::check_next_thoron(new, previous).is_empty(), "{new} {previous:?}");
    }
    for (new, previous, says) in [
        (
            "0.1.0",
            None,
            "Thoron 0.1.0 is below the first version: no release is tagged yet, and the first is 0.1.1",
        ),
        (
            "0.1.1",
            Some("0.1.1"),
            "Thoron 0.1.1 is not higher than the last release 0.1.1: the next is 0.1.2 or 0.2.0",
        ),
        ("0.1.0", Some("0.1.1"), "not higher than the last release 0.1.1"),
        ("0.1.9", Some("0.1.10"), "not higher than the last release 0.1.10"),
        (
            "0.1.02",
            Some("0.1.1"),
            "Thoron 0.1.02 is not written as plain numbers (0.1.2)",
        ),
        ("0.1.05", None, "not written as plain numbers"),
        ("0.1", Some("0.1.1"), "not a Thoron version of three numbers"),
        ("0.1.2", Some("v0.1.1"), "not a Thoron version of three numbers"),
    ] {
        let found = v::check_next_thoron(new, previous);
        assert_eq!(found.len(), 1, "{new} {previous:?}");
        assert!(found[0].contains(says), "{}", found[0]);
    }
}

#[test]
fn test_the_last_release_is_the_highest_release_tag() {
    let tags = |t: &[&str]| t.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    assert_eq!(v::latest_thoron(&[]), None);
    assert_eq!(
        v::latest_thoron(&tags(&[
            "adblock-resources",
            "v158.0.8127.3000",
            "vNext",
            "v0.1",
            "0.1.1"
        ])),
        None
    );
    assert_eq!(
        v::latest_thoron(&tags(&["v0.1.9", "v0.1.10", "v0.1.2", "adblock-resources"])).as_deref(),
        Some("0.1.10")
    );
}

#[test]
fn test_the_released_versions_are_the_release_tags_in_order() {
    assert_eq!(v::released(&[]), Vec::<String>::new());
    assert_eq!(
        v::released(&tags(&[
            "v0.1.9",
            "v0.1.10",
            "v0.1.2",
            "adblock-resources",
            "v0.1.9",
            "v158.0.8127.3000"
        ])),
        ["0.1.2", "0.1.9", "0.1.10"]
    );
}

#[test]
fn test_the_tags_are_read_from_the_repository() {
    let repo = Temp::new("version-git");
    git(repo.path(), &["init", "-q", "-b", "main"]);
    fs::write(repo.join("a.txt"), b"x\n").unwrap();
    git(repo.path(), &["add", "-A"]);
    git(repo.path(), &["commit", "-q", "-m", "init"]);
    let next = |folder: &str| {
        let (code, out, _) = run(v::main, &["next", "--repo", folder]);
        (code, out)
    };
    let path = arg(repo.path());
    assert_eq!(v::release_tags(repo.path()).unwrap(), Vec::<String>::new());
    assert_eq!(next(&path), (0, "0.1.1\n".to_string()));
    for tag in ["v0.1.1", "adblock-resources", "v0.1.2"] {
        git(repo.path(), &["tag", tag]);
    }
    let mut tags = v::release_tags(repo.path()).unwrap();
    tags.sort();
    assert_eq!(tags, vec!["v0.1.1", "v0.1.2"]);
    assert_eq!(next(&path), (0, "0.1.3\n".to_string()));
    assert_eq!(next(&arg(&repo.join("missing"))).0, 2);
}

#[test]
fn test_digits_of_any_script_as_python_reads_them() {
    // Python's `\d` and int() take every decimal digit (Arabic-Indic here), as the restored tool did
    assert_eq!(
        v::key("\u{661}\u{665}\u{668}.0.8127.3001").unwrap(),
        [158, 0, 8127, 3001]
    );
    assert_eq!(v::thoron_key("\u{660}.1.1").unwrap(), [0, 1, 1]);
    assert_eq!(
        v::set_version_file("MAJOR=158\nMINOR=0\nBUILD=\u{668}\u{661}\u{662}\u{667}\nPATCH=30\n", 0).unwrap(),
        "MAJOR=158\nMINOR=0\nBUILD=\u{668}\u{661}\u{662}\u{667}\nPATCH=3000\nTHORON_REBUILD=0\n"
    );
    // still at most five (four) digits, counted as characters
    assert!(v::key("\u{661}\u{661}\u{661}\u{661}\u{661}\u{661}.0.0.0").is_err());
    assert!(v::thoron_key("1.2.\u{661}\u{661}\u{661}\u{661}\u{661}").is_err());
}

#[test]
fn test_a_command_help_has_no_description() {
    // add_parser(name, help=...) lists the help under the commands; the command's own help has no description
    let (code, out, _) = run(v::main, &["set", "--help"]);
    assert_eq!(code, 0);
    assert!(out.starts_with("usage: thoron-release version set [-h] --src SRC --rebuild REBUILD\n\noptions:\n"));
}
