// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The tests of what `thoron-qa-linux linux-browser-update-check` does on this PC for an update whose program is
//! held (ROADMAP P3.23): from the last release, with `--previous`, its two packages and its `.deb`, and the build's
//! own, with `--evidence` alone; the options that go together, the program that ran after the update, and the
//! evidence file. None starts a machine or a browser.

use std::path::{Path, PathBuf};

use thoron_common::tar;
use thoron_qa::about_updater_states_check::{bump, test_key};
use thoron_qa::binary::bytes_sha256;
use thoron_release::release::{
    evidence_updater_problems, follow_up as fu, linux_own_update_check_problems, linux_update_check_problems,
};
use thoron_release::{portable_linux as pl, zip};

use super::browser_update::{
    good, packed, program_of, updater_of, without_updater, NEWER as RAN_NEWER, OLDER as RAN_OLDER, VARIANT,
};
use super::update_variant::{manifest, names_in, variants_of, SSE4};
use super::{reader, Temp};
use crate::browser_update::*;

const LAST: &str = "160.0.8195.8001";
const THIS: &str = "160.0.8195.8100";

/// A stand-in for a `.deb`: an `ar` archive whose control file names `version`.
fn deb(path: &Path, version: &str) -> PathBuf {
    let mut control = Vec::new();
    {
        let mut t = tar::Writer::new(&mut control, tar::Format::Pax);
        let text = format!("Package: thoron-browser\nVersion: {version}\nArchitecture: amd64\n");
        let mut info = tar::Header::new("./control");
        info.mode = 0o644;
        t.add_data(&info, text.as_bytes()).unwrap();
        t.finish().unwrap();
    }
    let mut ar = b"!<arch>\n".to_vec();
    for (name, data) in [("debian-binary", b"2.0\n".to_vec()), ("control.tar", control)] {
        let head = format!(
            "{name:<16}{:<12}{:<6}{:<6}{:<8}{:<10}`\n",
            0,
            0,
            0,
            "100644",
            data.len()
        );
        assert_eq!(head.len(), 60);
        ar.extend(head.as_bytes());
        ar.extend(&data);
        if data.len() % 2 == 1 {
            ar.push(b'\n');
        }
    }
    std::fs::write(path, ar).unwrap();
    path.to_path_buf()
}

/// A package of `version` that holds no browser: the launcher, its variant and `current` alone.
fn without_program(path: &Path, version: &str) -> PathBuf {
    let mut raw = Vec::new();
    {
        let mut t = tar::Writer::new(&mut raw, tar::Format::Pax);
        for (name, data) in [
            ("ThoronPortable/thoron", "#!/bin/sh\n".to_string()),
            ("ThoronPortable/variant", format!("{VARIANT}\n")),
            ("ThoronPortable/Application/current", format!("{version}\n")),
        ] {
            t.add_data(&tar::Header::new(name), data.as_bytes()).unwrap();
        }
        t.finish().unwrap();
    }
    std::fs::write(path, thoron_common::xz::compress(&raw, 6).unwrap()).unwrap();
    path.to_path_buf()
}

/// The last release's package and this build's, of one variant, under names no release gives them.
fn pair(tmp: &Temp, variant: &str) -> (PathBuf, PathBuf) {
    (
        packed(&tmp.path().join("last.tar.xz"), LAST, Some(variant), false),
        packed(&tmp.path().join("this.tar.xz"), THIS, Some(variant), false),
    )
}

fn options(previous: Option<&Path>, archive: &Path, deb: &Path, evidence: Option<&Path>) -> Options {
    Options {
        archive: archive.to_path_buf(),
        deb: deb.to_path_buf(),
        root: PathBuf::from("no-machines"),
        work: PathBuf::from("no-work"),
        machine: MACHINE.to_string(),
        manifest_key: None,
        per_user: false,
        scheduled: false,
        case: None,
        linux_tools: PathBuf::from("no-tools"),
        previous: previous.map(Path::to_path_buf),
        evidence: evidence.map(Path::to_path_buf),
    }
}

/// [`settled`] for options given as the command line gives them: what is set is on it.
fn settle(a: &Options) -> thoron_qa::error::Result<Option<Update>> {
    settled(
        &|name| match name {
            "--previous" => a.previous.is_some(),
            "--evidence" => a.evidence.is_some(),
            "--per-user" => a.per_user,
            "--scheduled" => a.scheduled,
            _ => false,
        },
        a,
    )
}

// ----- --previous: the last release's package and this build's ---------------------------------------------------

#[test]
fn a_package_says_its_program() {
    let tmp = Temp::new("package-of");
    let found = package_of(&packed(&tmp.path().join("p.tar.xz"), THIS, Some(SSE4), false)).unwrap();
    assert_eq!(
        found,
        Package {
            version: THIS.into(),
            variant: SSE4.into(),
            program_sha256: Some(bytes_sha256(&program_of(THIS))),
            updater_sha256: Some(bytes_sha256(&updater_of(THIS))),
        }
    );
    // one made without --updater holds none
    let bare = without_updater(&tmp.path().join("bare.tar.xz"), THIS, SSE4);
    assert_eq!(
        package_of(&bare).unwrap(),
        Package {
            updater_sha256: None,
            ..found
        }
    );
}

#[test]
fn the_copy_is_the_last_release_and_the_offer_is_this_builds_package_itself() {
    let tmp = Temp::new("from-previous");
    let (last, this) = pair(&tmp, SSE4);
    let folder = tmp.path().join("m");
    let update = update_of(&last, &this).unwrap();
    let spki = prepare_from(&update, &last, &this, &folder, &test_key()).unwrap();
    // the two are not one build apart, so a check that raised the version itself would name another
    assert_ne!(THIS, bump(LAST, 1).unwrap());
    assert_eq!(
        update,
        Update {
            older: LAST.into(),
            newer: THIS.into(),
            variant: SSE4.into(),
            program_sha256: bytes_sha256(&program_of(THIS)),
            // the updater of the package that is offered, not of the copy in the machine
            updater_sha256: bytes_sha256(&updater_of(THIS)),
            previous_sha256: bytes_sha256(&program_of(LAST)),
            // the name a release gives it, not what the file here is called
            previous_name: format!("thoron-{LAST}-{SSE4}-portable.tar.xz"),
        }
    );
    // the copy the machine unpacks is the last release's package, byte for byte
    assert_eq!(
        std::fs::read(folder.join("older.tar.xz")).unwrap(),
        std::fs::read(&last).unwrap()
    );
    // the offer: the update .zip a release makes of this build's package, under the name a release gives it
    let www = folder.join("www");
    let zip_name = format!("thoron-{THIS}-{SSE4}-update.zip");
    assert_eq!(names_in(&www), [zip_name.as_str(), "update.json", "update.json.sig"]);
    let named = tmp.path().join(pl::tar_name(THIS, SSE4));
    std::fs::copy(&this, &named).unwrap();
    let own = pl::update_zip(&named, &tmp.path().join("own")).unwrap();
    assert_eq!(std::fs::read(www.join(&zip_name)).unwrap(), std::fs::read(own).unwrap());
    // nothing renamed and no version raised: the package's own folder and program, and nothing of the last release
    let mut z = zip::open(&www.join(&zip_name)).unwrap();
    let names: Vec<String> = z.infos.iter().map(|info| info.filename.clone()).collect();
    assert!(
        names
            .iter()
            .all(|n| n.starts_with(&format!("ThoronPortable/Application/{THIS}"))),
        "{names:?}"
    );
    let program = z
        .getinfo(&format!("ThoronPortable/Application/{THIS}/thoron"))
        .unwrap()
        .clone();
    assert_eq!(z.read(&program, None).unwrap(), program_of(THIS));
    // the manifest offers that package to the last release's copies of this variant
    let data = manifest(&www);
    assert_eq!(data.get("version").and_then(|v| v.as_str()), Some(THIS));
    assert_eq!(data.get("min_updater_version").and_then(|v| v.as_str()), Some(LAST));
    assert_eq!(variants_of(&data), [SSE4]);
    let full = data
        .get("packages")
        .and_then(|p| p.get(SSE4))
        .and_then(|v| v.get("portable"))
        .and_then(|p| p.get("full"))
        .unwrap();
    assert!(full
        .get("url")
        .and_then(|u| u.as_str())
        .unwrap()
        .ends_with(&format!("/{zip_name}")));
    assert_eq!(
        full.get("sha256").and_then(|h| h.as_str()),
        Some(bytes_sha256(&std::fs::read(www.join(&zip_name)).unwrap()).as_str())
    );
    // the rest of the machine's folder is the plain run's
    let script = std::fs::read_to_string(folder.join("check.sh")).unwrap();
    assert!(script.contains("step relaunch") && !script.contains("@PORT@"));
    assert!(!script.contains('\r'));
    assert!(!spki.is_empty());
    assert!(folder.join("tls/server.crt").is_file() && folder.join("read_status.js").is_file());
    assert_eq!(std::fs::read(folder.join("take-up-wait")).unwrap(), b"share 1\n");
    // the package made for the .zip is not left beside it
    assert_eq!(names_in(&folder.join("next")), Vec::<String>::new());
}

#[test]
fn a_package_of_the_same_or_a_lower_version_is_refused_before_the_machine_is_touched() {
    let tmp = Temp::new("versions");
    let last = packed(&tmp.path().join("last.tar.xz"), LAST, Some(VARIANT), false);
    let old_deb = deb(&tmp.path().join("last.deb"), &format!("{LAST}-1"));
    let refused = |archive: &Path| {
        let error = update_of(&last, archive).unwrap_err().to_string();
        // the command line's own stop, which comes before any machine
        let stopped = settle(&options(Some(&last), archive, &old_deb, None)).unwrap_err();
        assert_eq!(stopped.to_string(), error);
        error
    };
    let same = packed(&tmp.path().join("same.tar.xz"), LAST, Some(VARIANT), false);
    assert_eq!(
        refused(&same),
        format!(
            "--previous and --archive are both of {LAST}: --previous is the last release's package, --archive \
             this build's"
        )
    );
    // numbers, not text: 8001 is above 999
    for lower in ["160.0.8195.8000", "160.0.8195.999", "159.9.9999.9999"] {
        let archive = packed(&tmp.path().join("lower.tar.xz"), lower, Some(VARIANT), false);
        assert_eq!(
            refused(&archive),
            format!(
                "--archive is of {lower}, which is lower than {LAST} of --previous: a copy of the last release is \
                 not offered it"
            )
        );
    }
    // a version that is no build number is not compared
    let odd = packed(&tmp.path().join("odd.tar.xz"), "160.0.8195", Some(VARIANT), false);
    assert!(refused(&odd).contains("not a four-part version"));
    let higher = packed(
        &tmp.path().join("higher.tar.xz"),
        "160.0.8195.10000",
        Some(VARIANT),
        false,
    );
    assert_eq!(update_of(&last, &higher).unwrap().newer, "160.0.8195.10000");
}

/// The versions go into the evidence and into the package's name: digits of another script, which the release
/// tool's own reader counts as numbers, are no version here.
#[test]
fn a_version_in_digits_of_another_script_is_refused() {
    let tmp = Temp::new("digits");
    let last = packed(&tmp.path().join("last.tar.xz"), LAST, Some(VARIANT), false);
    // 160.0.8195.9000, its last three digits Arabic-Indic zeros: a higher version to a reader of any digits
    let odd = "160.0.8195.9\u{660}\u{660}\u{660}";
    assert_eq!(thoron_release::version::key(odd).unwrap(), [160, 0, 8195, 9000]);
    let archive = packed(&tmp.path().join("odd.tar.xz"), odd, Some(VARIANT), false);
    let error = update_of(&last, &archive).unwrap_err().to_string();
    assert!(error.starts_with("not a four-part version: "), "{error}");
    assert!(update_of(&archive, &last)
        .unwrap_err()
        .to_string()
        .starts_with("not a four-part version: "));
}

#[test]
fn a_package_that_holds_no_browser_is_no_update() {
    let tmp = Temp::new("no-program");
    let (last, this) = pair(&tmp, VARIANT);
    let empty = without_program(&tmp.path().join("empty.tar.xz"), THIS);
    assert_eq!(package_of(&empty).unwrap().program_sha256, None);
    assert_eq!(
        update_of(&last, &empty).unwrap_err().to_string(),
        format!("empty.tar.xz has no Application/{THIS}/thoron")
    );
    let empty = without_program(&tmp.path().join("empty.tar.xz"), LAST);
    assert_eq!(
        update_of(&empty, &this).unwrap_err().to_string(),
        format!("empty.tar.xz has no Application/{LAST}/thoron")
    );
}

/// The evidence names the updater of the package that is offered, and `prepare` holds it against the one it
/// packages: a package made without `--updater` has none to name. The last release's package is not asked.
#[test]
fn a_package_that_holds_no_updater_is_no_update() {
    let tmp = Temp::new("no-updater");
    let (last, this) = pair(&tmp, VARIANT);
    let bare = without_updater(&tmp.path().join("bare.tar.xz"), THIS, VARIANT);
    let said = format!(
        "bare.tar.xz has no Application/{THIS}/thoron_update: make the package with thoron-release portable-linux \
         build --updater <the build's thoron_update>"
    );
    assert_eq!(update_of(&last, &bare).unwrap_err().to_string(), said);
    assert_eq!(own_update(&bare).unwrap_err().to_string(), said);
    // the command line's own stop, before any machine: with --previous, and with --evidence alone
    let old_deb = deb(&tmp.path().join("last.deb"), &format!("{LAST}-1"));
    let this_deb = deb(&tmp.path().join("this.deb"), &format!("{THIS}-1"));
    let evidence = tmp.path().join("evidence.txt");
    for a in [
        options(Some(&last), &bare, &old_deb, None),
        options(Some(&last), &bare, &old_deb, Some(&evidence)),
        options(None, &bare, &this_deb, Some(&evidence)),
    ] {
        assert_eq!(settle(&a).unwrap_err().to_string(), said);
    }
    // a run whose program is not held asks for none
    assert!(settle(&options(None, &bare, &this_deb, None)).unwrap().is_none());
    let bare_last = without_updater(&tmp.path().join("bare-last.tar.xz"), LAST, VARIANT);
    assert_eq!(
        update_of(&bare_last, &this).unwrap().updater_sha256,
        bytes_sha256(&updater_of(THIS))
    );
}

#[test]
fn two_packages_of_different_variants_are_refused() {
    let tmp = Temp::new("variants");
    let last = packed(&tmp.path().join("last.tar.xz"), LAST, Some(VARIANT), false);
    let this = packed(&tmp.path().join("this.tar.xz"), THIS, Some(SSE4), false);
    let old_deb = deb(&tmp.path().join("last.deb"), &format!("{LAST}-1"));
    let error = update_of(&last, &this).unwrap_err().to_string();
    assert_eq!(
        error,
        format!(
            "--previous is a {VARIANT} package and --archive a {SSE4} one: a copy takes the package of its own \
             variant"
        )
    );
    let stopped = settle(&options(Some(&last), &this, &old_deb, None)).unwrap_err();
    assert_eq!(stopped.to_string(), error);
    // either package without its variant file
    let bare = packed(&tmp.path().join("bare.tar.xz"), LAST, None, false);
    let error = update_of(&bare, &this).unwrap_err().to_string();
    assert!(
        error.starts_with("bare.tar.xz has no ThoronPortable/variant"),
        "{error}"
    );
    let bare = packed(&tmp.path().join("bare.tar.xz"), THIS, None, false);
    let error = update_of(&last, &bare).unwrap_err().to_string();
    assert!(
        error.starts_with("bare.tar.xz has no ThoronPortable/variant"),
        "{error}"
    );
    assert!(settle(&options(Some(&last), &bare, &old_deb, None)).is_err());
}

#[test]
fn the_deb_given_with_the_last_release_is_that_releases() {
    let tmp = Temp::new("deb");
    held_deb(&deb(&tmp.path().join("last.deb"), &format!("{LAST}-1")), LAST).unwrap();
    held_deb(&deb(&tmp.path().join("plain.deb"), LAST), LAST).unwrap();
    let error = held_deb(&deb(&tmp.path().join("this.deb"), &format!("{THIS}-1")), LAST).unwrap_err();
    assert_eq!(
        error.to_string(),
        format!(
            "--deb is of {THIS}, not of {LAST} as --previous is: with --previous it is the last release's .deb, \
             so that the machine has what that release needed and no more"
        )
    );
    assert!(held_deb(&tmp.path().join("none.deb"), LAST).is_err());
    // the command line's own stop
    let (last, this) = pair(&tmp, VARIANT);
    let this_deb = tmp.path().join("this.deb");
    let stopped = settle(&options(Some(&last), &this, &this_deb, None)).unwrap_err();
    assert_eq!(stopped.to_string(), error.to_string());
    assert!(settle(&options(Some(&last), &this, &tmp.path().join("last.deb"), None)).is_ok());
}

// ----- the options that go together --------------------------------------------------------------------------------

const CASES: [&str; 5] = [
    "--badge",
    "--two-at-once",
    "--crashed-starts",
    "--profile-question",
    "--go-back",
];

fn asked(given: &[&str]) -> Option<String> {
    refusal(&|name| given.contains(&name))
}

#[test]
fn the_runs_that_go_with_the_last_releases_package_and_with_evidence() {
    let good: [&[&str]; 12] = [
        &[],
        &["--per-user"],
        &["--per-user", "--scheduled"],
        &["--previous"],
        &["--previous", "--per-user"],
        &["--previous", "--per-user", "--scheduled"],
        &["--previous", "--evidence"],
        &["--previous", "--evidence", "--per-user"],
        &["--manifest-key", "--previous", "--evidence"],
        // the build's own update
        &["--evidence"],
        &["--evidence", "--per-user"],
        &["--manifest-key", "--evidence"],
    ];
    for good in good {
        assert_eq!(asked(good), None, "{good:?}");
    }
    for case in CASES {
        assert_eq!(asked(&[case]), None, "{case}");
        assert_eq!(asked(&[case, "--manifest-key"]), None, "{case}");
    }
}

#[test]
fn what_was_refused_before_is_said_first() {
    let needs = "--scheduled needs --per-user: only the per-user install has the timer";
    assert_eq!(
        asked(&["--scheduled", "--previous", "--evidence"]).as_deref(),
        Some(needs)
    );
    for case in CASES {
        let said = asked(&["--per-user", case, "--previous"]).unwrap();
        assert!(said.ends_with("are runs of their own: give one of them"), "{said}");
    }
}

#[test]
fn the_five_cases_take_no_previous_package() {
    for case in CASES {
        let said = format!(
            "{case} takes no --previous: it makes its later releases of the archive itself; --previous goes with \
             the plain run and with --per-user"
        );
        assert_eq!(asked(&[case, "--previous"]), Some(said.clone()), "{case}");
        assert_eq!(asked(&[case, "--previous", "--evidence"]), Some(said), "{case}");
    }
}

#[test]
fn evidence_is_written_of_an_update_through_the_about_page_only() {
    assert_eq!(
        asked(&["--evidence", "--previous", "--per-user", "--scheduled"]).as_deref(),
        Some("--scheduled takes no --evidence: the evidence is of an update from the About page, with one relaunch")
    );
    assert_eq!(
        asked(&["--evidence", "--per-user", "--scheduled"]).as_deref(),
        Some("--scheduled takes no --evidence: the evidence is of an update from the About page, with one relaunch")
    );
    for case in CASES {
        assert_eq!(
            asked(&[case, "--evidence"]),
            Some(format!(
                "{case} takes no --evidence: the evidence is of the plain run or of --per-user"
            )),
            "{case}"
        );
    }
}

// ----- --evidence without --previous: the build's own update -------------------------------------------------------

/// The update `--evidence` writes down without `--previous`: the copy is the archive itself, so both versions, both
/// programs and the package before are the build's own, and the `.deb` must be the build's too.
#[test]
fn a_builds_own_update_has_the_build_as_its_copy() {
    let tmp = Temp::new("own-update");
    let this = packed(&tmp.path().join("this.tar.xz"), THIS, Some(SSE4), false);
    let program = bytes_sha256(&program_of(THIS));
    let own = Update {
        older: THIS.into(),
        newer: THIS.into(),
        variant: SSE4.into(),
        program_sha256: program.clone(),
        updater_sha256: bytes_sha256(&updater_of(THIS)),
        previous_sha256: program.clone(),
        // the name a release gives the package, not what the file here is called
        previous_name: format!("thoron-{THIS}-{SSE4}-portable.tar.xz"),
    };
    assert_eq!(own_update(&this).unwrap(), own);
    // the command line: for the plain run and for --per-user
    let this_deb = deb(&tmp.path().join("this.deb"), &format!("{THIS}-1"));
    let evidence = tmp.path().join("evidence.txt");
    assert_eq!(
        settle(&options(None, &this, &this_deb, Some(&evidence))).unwrap(),
        Some(own.clone())
    );
    let per_user = Options {
        per_user: true,
        ..options(None, &this, &this_deb, Some(&evidence))
    };
    assert_eq!(settle(&per_user).unwrap(), Some(own.clone()));
    // the .deb is the build's own: the last release's brings what that release needed, not what this one does
    let old_deb = deb(&tmp.path().join("last.deb"), &format!("{LAST}-1"));
    let error = settle(&options(None, &this, &old_deb, Some(&evidence)))
        .unwrap_err()
        .to_string();
    assert_eq!(
        error,
        format!(
            "--deb is of {LAST}, not of {THIS} as --archive is: the evidence of a build's own update is taken with \
             that build's .deb, so that the machine has what the build needs and no more"
        )
    );
    assert_eq!(own_deb(&old_deb, THIS).unwrap_err().to_string(), error);
    own_deb(&this_deb, THIS).unwrap();
    assert!(settle(&options(None, &this, &tmp.path().join("none.deb"), Some(&evidence))).is_err());
    // a package without a browser, without its variant, or of a version that is no build number is no update
    let empty = without_program(&tmp.path().join("empty.tar.xz"), THIS);
    assert_eq!(
        own_update(&empty).unwrap_err().to_string(),
        format!("empty.tar.xz has no Application/{THIS}/thoron")
    );
    let bare = packed(&tmp.path().join("bare.tar.xz"), THIS, None, false);
    let said = own_update(&bare).unwrap_err().to_string();
    assert!(said.starts_with("bare.tar.xz has no ThoronPortable/variant"), "{said}");
    let odd = packed(&tmp.path().join("odd.tar.xz"), "160.0.8195", Some(SSE4), false);
    let said = own_update(&odd).unwrap_err().to_string();
    assert!(said.starts_with("not a four-part version: "), "{said}");
    assert!(settle(&options(None, &odd, &this_deb, Some(&evidence))).is_err());
    // the evidence of that update: the build on both lines, its own program twice, its own package
    let text = evidence_text(true, &own, &program, &[], &[]);
    assert_eq!(
        text,
        format!(
            "Linux update check (thoron-qa-linux linux-browser-update-check)\n\
             Copy: per-user\n\
             Variant: {SSE4}\n\
             Build: {THIS}\n\
             From: {THIS}\n\
             binary_sha256: {program}\n\
             updater_sha256: {}\n\
             previous_binary_sha256: {program}\n\
             Previous package: thoron-{THIS}-{SSE4}-portable.tar.xz\n\
             LINUX BROWSER UPDATE CHECK: PASSED\n",
            bytes_sha256(&updater_of(THIS))
        )
    );
    // an update from the last release never reads so: two packages of one version are refused
    let same = packed(&tmp.path().join("same.tar.xz"), THIS, Some(SSE4), false);
    assert!(update_of(&this, &same).is_err());
}

/// What the key signed for a run is not kept when the run is over: with the release key, the manifest of a build's
/// own update says that the version after the build's is the build's own package.
#[test]
fn what_the_key_signed_for_a_run_is_removed_after_it() {
    let tmp = Temp::new("forget");
    let this = packed(&tmp.path().join("this.tar.xz"), THIS, Some(SSE4), false);
    let folder = tmp.path().join("m");
    prepare(&this, &folder, &test_key()).unwrap();
    let www = folder.join("www");
    let offered = bump(THIS, 1).unwrap();
    let zip_name = format!("thoron-{offered}-{SSE4}-update.zip");
    assert_eq!(names_in(&www), [zip_name.as_str(), "update.json", "update.json.sig"]);
    assert_eq!(
        manifest(&www).get("version").and_then(|v| v.as_str()),
        Some(offered.as_str())
    );
    // the run with two later releases keeps its second one beside the first
    let after = folder.join("www-after");
    std::fs::create_dir_all(&after).unwrap();
    for name in ["update.json", "update.json.sig", "kept.zip"] {
        std::fs::write(after.join(name), "x").unwrap();
    }
    assert!(forget_signed(&folder).is_empty());
    assert_eq!(names_in(&www), [zip_name.as_str()]);
    assert_eq!(names_in(&after), ["kept.zip"]);
    // nothing there is no problem: a run that stopped before it signed, and a folder that was never made
    assert!(forget_signed(&folder).is_empty());
    assert!(forget_signed(&tmp.path().join("no such folder")).is_empty());
    // a file that cannot be removed is said by its name, and the others go all the same: the manifest is held here,
    // and its signature and the second release's two files are removed
    std::fs::create_dir_all(www.join("update.json")).unwrap();
    std::fs::write(www.join("update.json").join("held"), "x").unwrap();
    std::fs::write(www.join("update.json.sig"), "x").unwrap();
    for name in ["update.json", "update.json.sig"] {
        std::fs::write(after.join(name), "x").unwrap();
    }
    let left = forget_signed(&folder);
    let said = "www/update.json, which the key signed for this run, could not be removed from the run's folder (";
    assert_eq!(left.len(), 1, "{left:?}");
    assert!(
        left[0].starts_with(said) && left[0].ends_with("): delete it by hand"),
        "{left:?}"
    );
    assert_eq!(names_in(&www), [zip_name.as_str(), "update.json"]);
    assert_eq!(names_in(&after), ["kept.zip"]);
}

/// A name that is no test machine's is refused with the command line: it is part of the folder a run deletes, and
/// of the files a run removes when it is over.
#[test]
fn a_machine_that_is_no_test_machine_is_refused_with_the_command_line() {
    let tmp = Temp::new("machine");
    let this = packed(&tmp.path().join("this.tar.xz"), THIS, Some(SSE4), false);
    let mut a = options(None, &this, Path::new("no.deb"), None);
    assert!(settle(&a).unwrap().is_none());
    for name in ["..", "Ubuntu", "thoron-test-", "thoron-test-2404/.."] {
        a.machine = name.to_string();
        let error = settle(&a).unwrap_err().to_string();
        assert!(
            error.ends_with("is not a test machine (its name must start with 'thoron-test-')"),
            "{name}: {error}"
        );
    }
}

/// In a build's own update the copy goes from the build to the version the check offered it under, which is a name
/// and no build: the results are judged by that offer, and the program that ran by the archive's own.
#[test]
fn a_builds_own_update_is_judged_by_the_version_it_was_offered_under() {
    let ran = "ab".repeat(32);
    let own = Update {
        older: RAN_OLDER.into(),
        newer: RAN_OLDER.into(),
        program_sha256: ran.clone(),
        previous_sha256: ran.clone(),
        previous_name: format!("thoron-{RAN_OLDER}-{SSE4}-portable.tar.xz"),
        ..update()
    };
    let results = |program: &str| {
        let mut all = good();
        all.push(("running-sha256.txt", program.to_string()));
        reader(all)
    };
    let (found, brought) = problems_from(&results(&ran), &own, RAN_NEWER, false, false, &[], &[]).unwrap();
    assert_eq!(found, Vec::<String>::new());
    assert_eq!(brought, ran);
    // judged by the evidence's own version, a copy that did update would be one that should not have
    let found = problems_from(&results(&ran), &own, RAN_OLDER, false, false, &[], &[])
        .unwrap()
        .0;
    assert!(!found.is_empty());
    // the program that ran is held to the archive's, in the folder it has there
    let other = "cd".repeat(32);
    let found = problems_from(&results(&other), &own, RAN_NEWER, false, false, &[], &[])
        .unwrap()
        .0;
    assert_eq!(
        found,
        [format!(
            "relaunch: the program that ran is not Application/{RAN_OLDER}/thoron of --archive: its SHA-256 is \
             {other}, the package's {ran}"
        )]
    );
}

// ----- the program that ran after the update -----------------------------------------------------------------------

#[test]
fn the_program_that_ran_after_the_relaunch_is_the_packages() {
    let (package, other) = ("ab".repeat(32), "cd".repeat(32));
    assert_eq!(ran_problems(&package, &package, THIS), Vec::<String>::new());
    assert_eq!(
        ran_problems(&other, &package, THIS),
        [format!(
            "relaunch: the program that ran is not Application/{THIS}/thoron of --archive: its SHA-256 is {other}, \
             the package's {package}"
        )]
    );
    // what the machine brought back is a SHA-256 or it is nothing
    let upper = package.to_uppercase();
    for unread in [
        "",
        "sha256sum: /proc//exe: No such file or directory",
        upper.as_str(),
        &package[1..],
    ] {
        assert_eq!(
            ran_problems(unread, &package, THIS),
            ["relaunch: the SHA-256 of the program that ran could not be read"],
            "{unread:?}"
        );
    }
}

#[test]
fn the_script_takes_the_sha256_of_the_running_program_before_it_is_closed() {
    let pid = SCRIPT.find("pid=$(pgrep -u tester -o -f \"$APP/.*/thoron \")").unwrap();
    let hashed = SCRIPT
        .find("sha256sum \"/proc/$pid/exe\" 2> /dev/null | cut -d ' ' -f 1 > \"$out/running-sha256.txt\"")
        .unwrap();
    let closed = SCRIPT.find("stop_thoron && echo yes > \"$out/third-closed\"").unwrap();
    assert!(SCRIPT.find("step relaunch").unwrap() < pid && pid < hashed && hashed < closed);
}

// ----- the evidence ------------------------------------------------------------------------------------------------

fn update() -> Update {
    Update {
        older: LAST.into(),
        newer: THIS.into(),
        variant: SSE4.into(),
        program_sha256: "ab".repeat(32),
        updater_sha256: "ef".repeat(32),
        previous_sha256: "cd".repeat(32),
        previous_name: format!("thoron-{LAST}-{SSE4}-portable.tar.xz"),
    }
}

/// The heads of the evidence's lines, in their order.
const HEADS: [&str; 10] = [
    "Linux update check (",
    "Copy: ",
    "Variant: ",
    "Build: ",
    "From: ",
    "binary_sha256: ",
    "updater_sha256: ",
    "previous_binary_sha256: ",
    "Previous package: ",
    "LINUX BROWSER UPDATE CHECK: ",
];

fn lines_with<'t>(text: &'t str, head: &str) -> Vec<&'t str> {
    text.split('\n').filter(|line| line.starts_with(head)).collect()
}

#[test]
fn the_evidence_of_a_run_that_passed() {
    let text = evidence_text(false, &update(), &"ab".repeat(32), &[], &[]);
    assert_eq!(
        text,
        format!(
            "Linux update check (thoron-qa-linux linux-browser-update-check)\n\
             Copy: portable\n\
             Variant: {SSE4}\n\
             Build: {THIS}\n\
             From: {LAST}\n\
             binary_sha256: {}\n\
             updater_sha256: {}\n\
             previous_binary_sha256: {}\n\
             Previous package: thoron-{LAST}-{SSE4}-portable.tar.xz\n\
             LINUX BROWSER UPDATE CHECK: PASSED\n",
            "ab".repeat(32),
            "ef".repeat(32),
            "cd".repeat(32)
        )
    );
    let per_user = evidence_text(true, &update(), &"ab".repeat(32), &[], &[]);
    assert_eq!(per_user, text.replace("Copy: portable\n", "Copy: per-user\n"));
    // the line the release tool reads the binary from (ROADMAP Q.16)
    assert_eq!(thoron_release::release::evidence_binary(&text), Some("ab".repeat(32)));
}

/// What this check writes is what `thoron-release release prepare` reads: the evidence of the two runs passes its
/// gate as it is, against the record of the last release, and the evidence of a run that failed does not.
#[test]
fn the_release_tool_s_gate_takes_the_evidence_of_the_two_runs() {
    let tmp = Temp::new("gate");
    let (last, next) = ("0.1.13", "0.1.14");
    let mut record = fu::Record::new(last, LAST);
    record.take(tmp.path(), SSE4, &|_| None).unwrap();
    record.binaries.insert(SSE4.into(), "cd".repeat(32));
    fu::write(tmp.path(), &record).unwrap();
    let files = [tmp.path().join("portable.txt"), tmp.path().join("per-user.txt")];
    let gate = |problems: &[String]| {
        for (file, per_user) in files.iter().zip([false, true]) {
            let _ = std::fs::remove_file(file);
            write_evidence(
                file,
                &evidence_text(per_user, &update(), &"ab".repeat(32), problems, &[]),
            )
            .unwrap();
        }
        linux_update_check_problems(
            tmp.path(),
            Some(next),
            SSE4,
            THIS,
            Some(&files[0]),
            Some(&files[1]),
            None,
        )
    };
    assert_eq!(gate(&[]), Vec::<String>::new());
    // a problem whose text holds the verdict and heads, on lines of their own before they are joined
    let found = gate(&["the log:\nBuild: 1.2.3.4\nLINUX BROWSER UPDATE CHECK: PASSED".to_string()]);
    assert_eq!(
        found,
        ["--update-check portable.txt", "--per-user-update-check per-user.txt"].map(|front| format!(
            "{front} is of a check that failed (\"LINUX BROWSER UPDATE CHECK: FAILED (1 problem(s))\")"
        ))
    );
    // the gate of a build's own update takes neither of these files: three of their lines are of the last release
    let program = "ab".repeat(32);
    assert_eq!(gate(&[]), Vec::<String>::new());
    let own_gate = || linux_own_update_check_problems(SSE4, THIS, Some(&program), Some(&files[0]), Some(&files[1]));
    let found = own_gate();
    assert_eq!(found.len(), 6, "{found:?}");
    assert!(
        found[0].starts_with(&format!(
            "--own-update-check portable.txt says \"From: {LAST}\", not \"From: {THIS}\""
        )),
        "{found:?}"
    );
    // what the check writes of the build's own two runs passes it as it is, and is no evidence of the update from
    // the last release
    let own = Update {
        older: THIS.into(),
        previous_sha256: program.clone(),
        previous_name: format!("thoron-{THIS}-{SSE4}-portable.tar.xz"),
        ..update()
    };
    for (file, per_user) in files.iter().zip([false, true]) {
        std::fs::remove_file(file).unwrap();
        write_evidence(file, &evidence_text(per_user, &own, &program, &[], &[])).unwrap();
    }
    assert_eq!(own_gate(), Vec::<String>::new());
    let found = linux_update_check_problems(
        tmp.path(),
        Some(next),
        SSE4,
        THIS,
        Some(&files[0]),
        Some(&files[1]),
        None,
    );
    assert_eq!(found.len(), 6, "{found:?}");
    assert!(
        found[0].starts_with(&format!(
            "--update-check portable.txt says \"From: {THIS}\", not \"From: {LAST}\""
        )),
        "{found:?}"
    );
    // the updater: what this check reads from a package is what the release tool reads from the updater it
    // packages. The evidence of a build's own two runs on a package, and the file that went into that package
    let archive = packed(&tmp.path().join("this.tar.xz"), THIS, Some(SSE4), false);
    let named = own_update(&archive).unwrap();
    for (file, per_user) in files.iter().zip([false, true]) {
        std::fs::remove_file(file).unwrap();
        write_evidence(file, &evidence_text(per_user, &named, &named.program_sha256, &[], &[])).unwrap();
    }
    let given = [
        ("--own-update-check", Some(files[0].as_path())),
        ("--own-per-user-update-check", Some(files[1].as_path())),
    ];
    let updater = tmp.path().join("thoron_update");
    std::fs::write(&updater, updater_of(THIS)).unwrap();
    assert_eq!(evidence_updater_problems(&updater, &given), Vec::<String>::new());
    assert_eq!(
        linux_own_update_check_problems(
            SSE4,
            THIS,
            Some(&named.program_sha256),
            Some(&files[0]),
            Some(&files[1])
        ),
        Vec::<String>::new()
    );
    // the evidence of the update from the last release names the updater of the package it offers, the same one
    let last = packed(&tmp.path().join("last.tar.xz"), LAST, Some(SSE4), false);
    let from_last = update_of(&last, &archive).unwrap();
    let file = tmp.path().join("from-last.txt");
    write_evidence(
        &file,
        &evidence_text(false, &from_last, &from_last.program_sha256, &[], &[]),
    )
    .unwrap();
    assert_eq!(
        evidence_updater_problems(&updater, &[("--update-check", Some(file.as_path()))]),
        Vec::<String>::new()
    );
    // an updater that was built again after the runs: each file is of a package that held another one
    std::fs::write(&updater, updater_of(LAST)).unwrap();
    let found = evidence_updater_problems(&updater, &given);
    assert_eq!(found.len(), 2, "{found:?}");
    for (line, front) in found.iter().zip([
        "--own-update-check portable.txt was taken on a package with another thoron_update (",
        "--own-per-user-update-check per-user.txt was taken on a package with another thoron_update (",
    ]) {
        assert!(line.starts_with(front), "{found:?}");
    }
}

#[test]
fn the_evidence_of_a_run_that_failed_keeps_each_problem_on_one_line() {
    let hash = "ab".repeat(32);
    let problems = [
        "the per-user install failed: line one\nline two\r\nline three".to_string(),
        format!(
            "profile: a difference:\nbinary_sha256: {}\nLINUX BROWSER UPDATE CHECK: PASSED",
            "ef".repeat(32)
        ),
        "a tail\u{2028}Copy: portable\u{85}Build: 1.2.3.4\u{b}From: 1.2.3.3\u{c}Variant: x\u{2029}end\n".to_string(),
        "\rbinary_sha256: unknown".to_string(),
    ];
    let text = evidence_text(false, &update(), &hash, &problems, &[]);
    assert!(
        text.ends_with("LINUX BROWSER UPDATE CHECK: FAILED (4 problem(s))\n"),
        "{text}"
    );
    assert!(!text.contains('\r'));
    // each head once, in the order of a passing run, with the problems before the verdict
    let lines: Vec<&str> = text.strip_suffix('\n').unwrap().split('\n').collect();
    assert_eq!(lines.len(), HEADS.len() + problems.len(), "{text}");
    for head in HEADS {
        assert_eq!(lines_with(&text, head).len(), 1, "{head}: {text}");
    }
    let heads: Vec<&str> = lines
        .iter()
        .map(|line| {
            HEADS
                .iter()
                .copied()
                .find(|head| line.starts_with(head))
                .unwrap_or("Problem: ")
        })
        .collect();
    let mut want: Vec<&str> = HEADS[..9].to_vec();
    want.extend(["Problem: "; 4]);
    want.push(HEADS[9]);
    assert_eq!(heads, want);
    assert_eq!(
        lines_with(&text, "Problem: "),
        [
            "Problem: the per-user install failed: line one | line two | line three",
            &format!(
                "Problem: profile: a difference: | binary_sha256: {} | LINUX BROWSER UPDATE CHECK: PASSED",
                "ef".repeat(32)
            ),
            "Problem: a tail | Copy: portable | Build: 1.2.3.4 | From: 1.2.3.3 | Variant: x | end",
            "Problem: binary_sha256: unknown",
        ]
    );
    // the release tool still reads one binary, the run's own
    assert_eq!(thoron_release::release::evidence_binary(&text), Some(hash));
    // and no other character in the file ends or moves a line
    let breaks = |c: char| c != '\n' && (c.is_control() || c == '\u{2028}' || c == '\u{2029}');
    assert!(!text.chars().any(breaks), "{text:?}");
}

#[test]
fn a_hash_the_machine_did_not_bring_back_is_written_as_unknown() {
    for unread in ["", "no such file", "AB", &"ab".repeat(33), "ab\nbinary_sha256: x"] {
        let problems = ran_problems(unread, &"ab".repeat(32), THIS);
        let text = evidence_text(false, &update(), unread, &problems, &[]);
        assert_eq!(
            lines_with(&text, "binary_sha256: "),
            ["binary_sha256: unknown"],
            "{unread:?}"
        );
        assert!(
            text.ends_with("LINUX BROWSER UPDATE CHECK: FAILED (1 problem(s))\n"),
            "{text}"
        );
        assert_eq!(thoron_release::release::evidence_binary(&text), None);
    }
}

#[test]
fn one_line_is_one_line() {
    assert_eq!(one_line("plain text, as it is"), "plain text, as it is");
    assert_eq!(one_line("  a\n\n\nb\r\n c\t\td  \n"), "a | b | c | d");
    assert_eq!(one_line("\n"), "");
    for end in [
        '\n', '\r', '\u{b}', '\u{c}', '\u{1c}', '\u{1d}', '\u{1e}', '\u{85}', '\u{2028}', '\u{2029}', '\0',
    ] {
        let made = one_line(&format!("a{end}binary_sha256: b"));
        assert_eq!(made, "a | binary_sha256: b", "{end:?}");
    }
}

#[test]
fn nothing_of_this_pc_goes_into_the_evidence() {
    let work = Path::new(r"C:\some where\work\thoron-test-2604");
    let private = private_of(
        &[work, Path::new(r"C:\packages")],
        &["BUILD-PC".into(), "somebody".into()],
    );
    let problems = [
        "profile: thoron-profile-check found a difference: /mnt/c/some where/work/thoron-test-2604/out/profile-after.json"
            .to_string(),
        r"c:\SOME WHERE\work\thoron-test-2604\out and C:/packages/thoron.deb on build-pc for Somebody".to_string(),
    ];
    let text = evidence_text(true, &update(), &"ab".repeat(32), &problems, &private);
    assert_eq!(
        lines_with(&text, "Problem: "),
        [
            "Problem: profile: thoron-profile-check found a difference: <hidden>/out/profile-after.json",
            "Problem: <hidden>\\out and <hidden>/thoron.deb on <hidden> for <hidden>",
        ]
    );
    for word in [
        "some where",
        "SOME WHERE",
        "packages",
        "build-pc",
        "omebody",
        "C:",
        "c:",
        "/mnt/c",
    ] {
        assert!(!text.contains(word), "{word}: {text}");
    }
    // a name too short to be told from a word is left, and so is the machine's own user
    assert_eq!(
        private_of(&[], &["ab".into(), "tester".into(), "root".into(), String::new()]),
        Vec::<String>::new()
    );
    // (its folder is put together here, so that no home folder stands in the source)
    let said = format!("as tester in {}", ["", "home", "tester"].join("/"));
    let text = evidence_text(false, &update(), "", std::slice::from_ref(&said), &private);
    assert_eq!(lines_with(&text, "Problem: "), [format!("Problem: {said}")]);
}

/// A text of the machine's is cut to its last characters before it goes into a problem. The cut can go through a
/// folder's name, and what is left of it matches nothing: so the folders are hidden in the results, before the cut.
#[test]
fn a_folder_of_this_pc_is_hidden_before_a_text_is_cut_into_a_problem() {
    let work = Path::new(r"C:\some where\work");
    let hide = private_of(&[work], &[]);
    let ran = "ab".repeat(32);
    let update = Update {
        older: RAN_OLDER.into(),
        newer: RAN_NEWER.into(),
        program_sha256: ran.clone(),
        ..update()
    };
    // the last 300 characters of the profile check's lines begin twelve characters into the folder's name
    let path = "/mnt/c/some where/work/thoron-test-2604/out/profile-after.json";
    let said = format!("differs: {path} {}", "x".repeat(300 - path.len() + 11));
    let results = |changes: Vec<(&'static str, String)>| {
        let mut all = good();
        all.push(("running-sha256.txt", ran.clone()));
        all.extend(changes);
        reader(all)
    };
    let differs = results(vec![("compare_exit", "1".into()), ("compare.txt", said)]);
    // cut first and hidden afterwards, the rest of the name stays
    let late = problems(&differs, RAN_OLDER, RAN_NEWER, false, false).unwrap();
    let late = evidence_text(false, &update, &ran, &late, &hide);
    assert!(
        late.contains(": where/work/thoron-test-2604/out/profile-after.json x"),
        "{late}"
    );
    // hidden first, nothing of it does
    let (found, brought) = problems_from(&differs, &update, RAN_NEWER, false, false, &hide, &[]).unwrap();
    assert_eq!(brought, ran);
    assert_eq!(found.len(), 1, "{found:?}");
    let head = "profile: thoron-profile-check found a difference: ";
    assert!(found[0].starts_with(head), "{found:?}");
    assert!(
        found[0].contains("<hidden>/thoron-test-2604/out/profile-after.json x"),
        "{found:?}"
    );
    let text = evidence_text(false, &update, &brought, &found, &hide);
    assert!(
        !text.contains("work") && !text.contains("some where") && !text.contains("/mnt/"),
        "{text}"
    );
    // hiding changes nothing of what the results are judged by: a good run is good, a wrong program is found
    assert_eq!(
        problems_from(&results(vec![]), &update, RAN_NEWER, false, false, &hide, &[])
            .unwrap()
            .0,
        Vec::<String>::new()
    );
    let other = results(vec![("running-sha256.txt", "cd".repeat(32))]);
    let (found, brought) = problems_from(&other, &update, RAN_NEWER, false, false, &hide, &[]).unwrap();
    assert_eq!(brought, "cd".repeat(32));
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(
        found[0].starts_with("relaunch: the program that ran is not Application/"),
        "{found:?}"
    );
    // and with nothing to hide the problems are the plain run's own, with the program's after them
    let plain = problems(&differs, RAN_OLDER, RAN_NEWER, false, false).unwrap();
    assert_eq!(
        problems_from(&differs, &update, RAN_NEWER, false, false, &[], &[])
            .unwrap()
            .0,
        plain
    );
}

#[test]
fn the_evidence_file_has_unix_line_ends_and_is_never_written_over_another() {
    let tmp = Temp::new("evidence-file");
    let file = tmp.path().join("evidence.txt");
    let text = evidence_text(false, &update(), &"ab".repeat(32), &["a\r\nb".into()], &[]);
    write_evidence(&file, &text).unwrap();
    let written = std::fs::read(&file).unwrap();
    assert_eq!(written, text.as_bytes());
    assert!(!written.contains(&b'\r') && written.ends_with(b"\n"));
    // what is there when the run ends is another run's or somebody's: it stays, and the run says so
    std::fs::write(&file, "somebody's").unwrap();
    let error = write_evidence(&file, &text).unwrap_err().to_string();
    assert!(
        error.starts_with("--evidence evidence.txt: the evidence of this run could not be written ("),
        "{error}"
    );
    assert_eq!(std::fs::read(&file).unwrap(), b"somebody's");
    // a folder that is not there is made: a run of an hour is not lost to it
    let deeper = tmp.path().join("no folder").join("yet").join("evidence.txt");
    write_evidence(&deeper, &text).unwrap();
    assert_eq!(std::fs::read(&deeper).unwrap(), text.as_bytes());
}

#[test]
fn an_evidence_file_of_an_earlier_run_is_removed_before_anything_else() {
    let tmp = Temp::new("stale");
    let (last, this) = pair(&tmp, SSE4);
    let old_deb = deb(&tmp.path().join("last.deb"), &format!("{LAST}-1"));
    let evidence = tmp.path().join("evidence.txt");
    let earlier = evidence_text(false, &update(), &"ab".repeat(32), &[], &[]);
    let stale = || std::fs::write(&evidence, &earlier).unwrap();
    // a run that goes on: the file is gone until the run writes its own
    stale();
    let update = settle(&options(Some(&last), &this, &old_deb, Some(&evidence))).unwrap();
    assert_eq!(update, Some(update_of(&last, &this).unwrap()));
    assert!(!evidence.exists());
    // a run that stops over its packages, or over its .deb, leaves none either
    let same = packed(&tmp.path().join("same.tar.xz"), LAST, Some(SSE4), false);
    stale();
    let error = settle(&options(Some(&last), &same, &old_deb, Some(&evidence))).unwrap_err();
    assert!(error.to_string().contains("are both of"), "{error}");
    assert!(!evidence.exists());
    stale();
    let new_deb = deb(&tmp.path().join("this.deb"), &format!("{THIS}-1"));
    let error = settle(&options(Some(&last), &this, &new_deb, Some(&evidence))).unwrap_err();
    assert!(error.to_string().starts_with("--deb is of"), "{error}");
    assert!(!evidence.exists());
    // the same for the build's own update: one that goes on, and one that stops over its .deb
    stale();
    let own = settle(&options(None, &this, &new_deb, Some(&evidence))).unwrap();
    assert_eq!(own, Some(own_update(&this).unwrap()));
    assert!(!evidence.exists());
    stale();
    let error = settle(&options(None, &this, &old_deb, Some(&evidence))).unwrap_err();
    assert!(error.to_string().starts_with("--deb is of"), "{error}");
    assert!(!evidence.exists());
    // and so does a command line whose options do not go together: what it named is not left as a result
    for previous in [Some(last.as_path()), None] {
        stale();
        let refused = Options {
            per_user: true,
            scheduled: true,
            ..options(previous, &this, &old_deb, Some(&evidence))
        };
        let error = settle(&refused).unwrap_err().to_string();
        assert!(error.starts_with("--scheduled takes no --evidence"), "{error}");
        assert!(!evidence.exists());
    }
    // an empty file, which a run that ended while it wrote may leave, holds nothing to lose
    std::fs::write(&evidence, "").unwrap();
    remove_stale(&evidence).unwrap();
    assert!(!evidence.exists());
    // no file there is no error; a folder of that name is one, and nothing else is looked at
    remove_stale(&evidence).unwrap();
    std::fs::create_dir(&evidence).unwrap();
    let error = settle(&options(Some(&last), &this, &old_deb, Some(&evidence))).unwrap_err();
    assert!(error.to_string().starts_with("--evidence evidence.txt: "), "{error}");
    assert!(evidence.is_dir());
}

/// A path given by mistake names a file nobody can bring back: a package of the release, the key it is signed
/// with. Only an evidence file is removed, by its first line; any other is refused and stays byte for byte.
#[test]
fn a_file_that_is_no_evidence_is_never_removed_for_it() {
    let tmp = Temp::new("not-evidence");
    let (last, this) = pair(&tmp, SSE4);
    let old_deb = deb(&tmp.path().join("last.deb"), &format!("{LAST}-1"));
    let key = tmp.path().join("release.key");
    std::fs::write(&key, "a key").unwrap();
    // a text that names the check further down, and one that begins as its evidence does and is cut there
    let report = tmp.path().join("report.txt");
    let head = evidence_text(false, &update(), "", &[], &[])
        .lines()
        .next()
        .unwrap()
        .to_string();
    std::fs::write(&report, format!("notes of a run\n{head}\n")).unwrap();
    let cut = tmp.path().join("cut.txt");
    std::fs::write(&cut, &head[..head.len() - 4]).unwrap();
    for file in [&this, &last, &old_deb, &key, &report, &cut] {
        let before = std::fs::read(file).unwrap();
        let error = settle(&options(Some(&last), &this, &old_deb, Some(file)))
            .unwrap_err()
            .to_string();
        let name = file.file_name().unwrap().to_string_lossy();
        assert_eq!(
            error,
            format!(
                "--evidence {name}: the file that is there is not the evidence of an earlier run, so it is left as \
                 it is: give the evidence a name of its own"
            )
        );
        assert_eq!(std::fs::read(file).unwrap(), before, "{name}");
    }
}

/// Every run deletes `<work>/<machine>` and begins it anew: a package, the key or the evidence of the run before
/// (the plain one, then `--per-user`) kept there would go with it, and nothing would say so.
#[test]
fn a_file_in_the_folder_the_run_deletes_is_refused_and_kept() {
    let tmp = Temp::new("wiped");
    let (last, this) = pair(&tmp, SSE4);
    let old_deb = deb(&tmp.path().join("last.deb"), &format!("{LAST}-1"));
    let good = || options(Some(&last), &this, &old_deb, Some(&tmp.path().join("evidence.txt")));
    let (work, machine) = (good().work, good().machine);
    let inside = work.join(&machine).join("out").join("a file");
    let at = || inside.clone();
    let cases = [
        (
            "--archive",
            Options {
                archive: at(),
                ..good()
            },
        ),
        ("--deb", Options { deb: at(), ..good() }),
        (
            "--linux-tools",
            Options {
                linux_tools: at(),
                ..good()
            },
        ),
        (
            "--previous",
            Options {
                previous: Some(at()),
                ..good()
            },
        ),
        (
            "--manifest-key",
            Options {
                manifest_key: Some(at()),
                ..good()
            },
        ),
        (
            "--evidence",
            Options {
                evidence: Some(at()),
                ..good()
            },
        ),
        // spelled another way, and the folder itself
        (
            "--deb",
            Options {
                deb: work.join("x").join("..").join(&machine).join("a"),
                ..good()
            },
        ),
        (
            "--linux-tools",
            Options {
                linux_tools: work.join(&machine),
                ..good()
            },
        ),
    ];
    for (name, a) in cases {
        let said = settle(&a).unwrap_err().to_string();
        assert_eq!(
            said,
            format!(
                "{name} is in the folder {machine} of --work, which every run deletes before it begins: give it \
                 another place"
            )
        );
    }
    // Windows takes a path in any case
    if cfg!(windows) {
        let shouted = PathBuf::from(inside.to_string_lossy().to_uppercase());
        assert!(wiped(&Options { deb: shouted, ..good() }).is_some());
    }
    // beside it, and in a folder whose name only begins the same, is another place
    for beside in [work.join("a file"), work.join(format!("{machine}-kept")).join("a file")] {
        assert_eq!(wiped(&Options { deb: beside, ..good() }), None);
    }
}

/// A place the evidence cannot be written to is found before the machine is started, not after the run.
#[test]
fn the_evidence_has_its_folder_before_the_run() {
    let tmp = Temp::new("evidence-folder");
    let (last, this) = pair(&tmp, SSE4);
    let old_deb = deb(&tmp.path().join("last.deb"), &format!("{LAST}-1"));
    let deep = tmp.path().join("not").join("yet").join("evidence.txt");
    settle(&options(Some(&last), &this, &old_deb, Some(&deep))).unwrap();
    assert!(deep.parent().unwrap().is_dir() && !deep.exists());
    // a file where the folder should be
    let under = old_deb.join("evidence.txt");
    let error = settle(&options(Some(&last), &this, &old_deb, Some(&under)))
        .unwrap_err()
        .to_string();
    assert!(error.starts_with("--evidence evidence.txt: "), "{error}");
}

/// The verdict is the hash's too: whatever a caller says of the problems, a program that is not known to be the
/// package's is never written down as passed.
#[test]
fn no_evidence_is_passed_without_the_programs_hash() {
    let update = update();
    for ran in ["", "unread", &"cd".repeat(32)] {
        assert_ne!(ran, update.program_sha256);
        let text = evidence_text(false, &update, ran, &[], &[]);
        assert_eq!(lines_with(&text, "Problem: relaunch: ").len(), 1, "{text}");
        assert!(
            text.ends_with("LINUX BROWSER UPDATE CHECK: FAILED (1 problem(s))\n"),
            "{text}"
        );
    }
}

/// The computer's name and the user's are hidden in what a problem quotes before it is cut, and the rest of a
/// longer name goes with the part that is known (Windows tells the first 15 characters of the computer's).
#[test]
fn a_name_is_hidden_before_a_text_is_cut_and_to_its_end() {
    let names = private_of(&[], &["LONGCOMPUTERNAM".to_string(), "somebody".to_string()]);
    let ran = "ab".repeat(32);
    let update = Update {
        older: RAN_OLDER.into(),
        newer: RAN_NEWER.into(),
        program_sha256: ran.clone(),
        ..update()
    };
    // the last 300 characters begin four characters into the name
    let said = format!("on longcomputername-2 {}", "x".repeat(300 - "computername-2 ".len()));
    let mut all = good();
    all.push(("running-sha256.txt", ran.clone()));
    all.push(("compare_exit", "1".into()));
    all.push(("compare.txt", said));
    let differs = reader(all);
    let late = problems(&differs, RAN_OLDER, RAN_NEWER, false, false).unwrap();
    assert!(evidence_text(false, &update, &ran, &late, &names).contains("computername-2"));
    let (found, brought) = problems_from(&differs, &update, RAN_NEWER, false, false, &[], &names).unwrap();
    let text = evidence_text(false, &update, &brought, &found, &names);
    assert!(
        !text.to_lowercase().contains("computernam") && !text.contains("-2 x"),
        "{text}"
    );
    // a result that is judged is not touched by a name that is a word of it
    let word = private_of(&[], &["take_up".to_string()]);
    let mut all = good();
    all.push(("running-sha256.txt", ran));
    assert_eq!(
        problems_from(&reader(all), &update, RAN_NEWER, false, false, &[], &word)
            .unwrap()
            .0,
        Vec::<String>::new()
    );
}

#[test]
fn a_run_without_the_last_release_is_no_update_from_it() {
    let tmp = Temp::new("settled-plain");
    let archive = packed(&tmp.path().join("this.tar.xz"), THIS, Some(SSE4), false);
    // the .deb is the same build's there, as before: without --evidence it is not read
    let none = tmp.path().join("none.deb");
    assert_eq!(settle(&options(None, &archive, &none, None)).unwrap(), None);
    // the options are settled before a package is read: a refused mix never gets as far as a machine
    let refused = settled(
        &|name| ["--badge", "--previous"].contains(&name),
        &options(None, &tmp.path().join("none.tar.xz"), &none, None),
    );
    assert!(refused
        .unwrap_err()
        .to_string()
        .starts_with("--badge takes no --previous"));
}

#[test]
fn the_folders_the_command_line_names_are_the_ones_hidden() {
    let tmp = Temp::new("host-folders");
    let at = |name: &str| tmp.path().join(name);
    let a = Options {
        archive: at("packages").join("this.tar.xz"),
        deb: at("debs").join("last.deb"),
        root: at("machines"),
        work: at("work"),
        linux_tools: at("tools"),
        manifest_key: Some(at("keys").join("key")),
        previous: Some(at("released").join("last.tar.xz")),
        evidence: Some(at("evidence").join("update.txt")),
        ..options(None, Path::new("a"), Path::new("d"), None)
    };
    let mut folders = host_folders(&a);
    folders.sort();
    let mut want: Vec<PathBuf> = [
        "debs", "evidence", "keys", "machines", "packages", "released", "tools", "work",
    ]
    .iter()
    .map(|name| crate::machine::resolve(&at(name)))
    .collect();
    want.sort();
    assert_eq!(folders, want);
    // a problem that names a file of any of them tells the file's name and no more
    let folders: Vec<&Path> = folders.iter().map(PathBuf::as_path).collect();
    let private = private_of(&folders, &[]);
    let under = crate::machine::resolve(&a.work).join("thoron-test-2604");
    let text = evidence_text(
        false,
        &update(),
        "",
        &[format!("wrote under {}", under.display())],
        &private,
    );
    let line = lines_with(&text, "Problem: ")[0];
    assert!(
        line.starts_with("Problem: wrote under <hidden>") && line.ends_with("thoron-test-2604"),
        "{line}"
    );
    // the machine sees a folder of a drive under /mnt: only Windows, where the check runs, has such a folder
    if cfg!(windows) {
        let seen = thoron_qa::linux_package_check::wsl_path(&crate::machine::resolve(&a.deb)).unwrap();
        let text = evidence_text(false, &update(), "", &[format!("apt could not read {seen}")], &private);
        assert_eq!(
            lines_with(&text, "Problem: "),
            ["Problem: apt could not read <hidden>/last.deb"]
        );
    }
}
