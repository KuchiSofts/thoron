// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The release script from end to end on a fake build (P3.2), and the gates of prepare: Thoron's version (P2.24),
//! the source and the licences (L.2), the portable package (P2.8), the credits (L.3), the changelog (D.10), the
//! wiki (D.9), and the evidence of the QA checks (Q.3, Q.4, S.5, S.10, THREAT_MODEL U14).

use std::cell::RefCell;
use std::fs;
use std::path::{Path, PathBuf};

use thoron_common::pyjson::{self, Value as Json};
use thoron_update_manifest as mf;

use super::pe_check::make_pe;
use super::portable::program;
use super::portable_linux::{deb_with, the_deb};
use super::release::*;
use super::support::{put, set_written, Temp};
use crate::changelog;
use crate::release::{self as rel, Error, Hooks};
use crate::zip::{self, ZipInfo};
use thoron_common::pyjson::Value;

type Calls = RefCell<Vec<Vec<String>>>;

/// P3.2 from end to end on a fake build: prepare with a throwaway key, the manifest it wrote checked with the
/// public key, a changed byte refused, and publish's checks up to the gh command, which is taken here and never run.
mod dry_run_tests {
    use super::*;

    fn prepared(f: &ReleaseFixture, more: &[String]) -> PathBuf {
        let mut args = f.with_manifest(&[]);
        args.extend(more.iter().cloned());
        let (code, out, err) = f.prepare(&args);
        assert_eq!(code, 0, "{out}{err}");
        f.minisign_stand_in(None);
        f.dist.clone()
    }

    fn publish_refused_with(f: &ReleaseFixture, says: &str, version: &str, public: Option<&[u8]>, clock: i64) {
        let calls: Calls = RefCell::new(Vec::new());
        let (code, out, err) = f.publish_with(None, version, public, clock, &calls);
        assert_eq!(code, 1, "{out}{err}");
        assert!(err.contains(says), "{says} in {err}");
        assert!(out.contains("nothing was published"), "{out}");
        assert!(calls.borrow().is_empty()); // gh was never asked for anything
    }

    fn publish_refused(f: &ReleaseFixture, says: &str) {
        publish_refused_with(f, says, THORON, None, now());
    }

    #[test]
    fn test_prepare_writes_a_signed_manifest_of_the_files_it_packaged() {
        let f = ReleaseFixture::new();
        let (code, out, err) = f.prepare(&f.with_manifest(&[]));
        assert_eq!(code, 0, "{out}{err}");
        assert_eq!(
            names(&f.dist),
            [
                record_name(),
                "NOTES.md".into(),
                "SHA256SUMS".into(),
                licences(),
                installer(),
                portable_zip(),
                "update.json".into(),
                "update.json.sig".into()
            ]
        );
        assert!(out.contains(
            "update.json is signed: Thoron 0.1.2 (build 158.0.8127.3000), channel stable, good for 30 days; publish \
             it with --version 0.1.2"
        ));
        assert!(out.contains(&format!("release {BUILD}: 7 file(s) in ")), "{out}");
        let (raw, signature) = f.manifest(None);
        let data = mf::verify(&raw, &signature, &f.public, &hosts()).unwrap();
        let installer_bytes = fs::read(f.dist.join(installer())).unwrap();
        let portable_bytes = fs::read(f.dist.join(portable_zip())).unwrap();
        assert_eq!(installer_bytes, b"installer bytes");
        let full = |url: String, data: &[u8]| {
            Json::map([(
                "full",
                Json::map([
                    ("url", Json::from(url)),
                    ("size", Json::from(data.len() as i64)),
                    ("sha256", Json::from(sha(data))),
                ]),
            )])
        };
        let expected = Json::map([
            ("schema", Json::from(1i64)),
            ("channel", Json::from("stable")),
            ("serial", Json::from(2026120100i64)),
            ("published", Json::from("2026-12-01T12:00:00Z")),
            ("expires", Json::from("2026-12-31T12:00:00Z")),
            ("version", Json::from(BUILD)),
            ("thoron_version", Json::from(THORON)),
            ("chromium_version", Json::from("158.0.8127.30")),
            ("critical", Json::from(false)),
            ("min_updater_version", Json::from(BUILD)),
            (
                "packages",
                Json::map([(
                    VARIANT,
                    Json::map([
                        ("installed", full(installer_url(), &installer_bytes)),
                        ("portable", full(portable_url(), &portable_bytes)),
                    ]),
                )]),
            ),
        ]);
        assert_eq!(data, expected);
        let sums = read(&f.dist.join("SHA256SUMS"));
        for (kind, name) in [("installed", installer()), ("portable", portable_zip())] {
            let digest = data
                .get("packages")
                .unwrap()
                .get(VARIANT)
                .unwrap()
                .get(kind)
                .unwrap()
                .get("full")
                .unwrap();
            let digest = digest.get("sha256").unwrap().as_str().unwrap();
            assert!(sums.contains(&format!("{digest}  {name}\n")));
        }
        let listed: Vec<&str> = sums.lines().map(|l| l.split("  ").nth(1).unwrap()).collect();
        assert_eq!(listed, [record_name(), licences(), installer(), portable_zip()]);
        assert!(!sums.contains("update.json")); // it carries its own signature
    }

    #[test]
    fn test_copies_of_thoron_take_the_manifest_prepare_wrote() {
        let f = ReleaseFixture::new();
        prepared(&f, &[]);
        let (raw, signature) = f.manifest(None);
        let copy = |installed: &str, updater: &str, variant: &str, kind: &str, at: i64| {
            let state = mf::CopyState::new("stable", installed, updater, variant, kind, at);
            mf::check_update(&raw, &signature, &f.public, &hosts(), &state).unwrap()
        };
        let older = copy("158.0.8127.2900", BUILD, VARIANT, "installed", now() + DAY);
        assert_eq!(older.outcome, mf::UPDATE);
        assert_eq!(
            older.full.as_ref().unwrap().get("url").unwrap().as_str(),
            Some(installer_url().as_str())
        );
        // the small installer
        assert_eq!(
            copy("0.0.0.0", BUILD, VARIANT, "installed", now() + DAY).outcome,
            mf::UPDATE
        );
        assert_eq!(
            copy(BUILD, BUILD, VARIANT, "installed", now() + DAY).outcome,
            mf::UP_TO_DATE
        );
        assert_eq!(
            copy("158.0.8127.2900", "158.0.8127.2900", VARIANT, "installed", now() + DAY).outcome,
            mf::UPDATER_TOO_OLD
        );
        assert_eq!(
            copy("158.0.8127.2900", BUILD, "win-x64-sse4", "installed", now() + DAY).outcome,
            mf::NO_PACKAGE
        );
        assert_eq!(
            copy("158.0.8127.2900", BUILD, VARIANT, "installed", now() + 32 * DAY).outcome,
            mf::EXPIRED
        );
        // a portable copy gets the portable package
        let carried = copy("158.0.8127.2900", BUILD, VARIANT, "portable", now() + DAY);
        assert_eq!(
            (
                carried.outcome,
                carried.full.as_ref().unwrap().get("url").unwrap().as_str()
            ),
            (mf::UPDATE, Some(portable_url().as_str()))
        );
    }

    #[test]
    fn test_a_critical_release_says_so_in_its_manifest() {
        let f = ReleaseFixture::new();
        let mut args = f.with_manifest(&[]);
        args.extend(argv!["--critical", "--manifest-days", "14", "--channel", "stable"]);
        let (code, out, err) = f.prepare(&args);
        assert_eq!(code, 0, "{out}{err}");
        let (raw, signature) = f.manifest(None);
        let data = mf::verify(&raw, &signature, &f.public, &hosts()).unwrap();
        assert_eq!(
            (
                data.get("critical").cloned(),
                data.get("expires").and_then(Json::as_str)
            ),
            (Some(Json::Bool(true)), Some("2026-12-15T12:00:00Z"))
        );
    }

    #[test]
    fn test_publish_checks_the_folder_and_makes_a_draft_of_it() {
        // The dry run from a fake build to the draft command, with every step of prepare on the way.
        let f = ReleaseFixture::new();
        let dist = prepared(&f, &argv!["--security", f.security, "--highlights", f.highlights]);
        assert_eq!(*f.fetches.borrow(), ["Alex313031/thorium"]); // the contributors were made again
        let notes = read(&dist.join("NOTES.md"));
        let parts = [
            "# Thoron 0.1.2\n".to_string(),
            "Thoron 0.1.2 (build 158.0.8127.3000) is based on Chromium 158.0.8127.30".into(),
            "## Highlights".into(),
            "### Security fixes".into(),
            "## Thoron changes\n\n### Added\n\n- **Updates:** Thoron updates itself from inside.\n- **Portable:** a \
             package that runs without installing.\n\n### Fixed\n\n- **Tabs:** tab groups are kept.\n"
                .into(),
            format!("| `{}` |", portable_zip()),
            format!(
                "## Source and licences\n\nThe source of this release is the tag `v0.1.2` of this repository (commit \
                 `{COMMIT}`), applied to Chromium at its tag `158.0.8127.30`"
            ),
            format!("the other licence texts are in `{}`", licences()),
            "## Credits".into(),
        ];
        let order: Vec<usize> = parts
            .iter()
            .map(|p| notes.find(p.as_str()).unwrap_or_else(|| panic!("{p} in {notes}")))
            .collect();
        let mut sorted = order.clone();
        sorted.sort();
        assert_eq!(order, sorted);
        assert!(!notes.contains("keep tab groups")); // a commit's subject is no line of the notes
        assert_eq!(zip_read(&dist.join(licences()), "licenses/GPL-3.0.txt"), GPL.as_bytes());
        let inside = zip_names(&dist.join(portable_zip()));
        assert!(inside.contains(&format!("ThoronPortable/Application/{BUILD}/thoron.exe")));
        assert!(inside.contains(&"ThoronPortable/Thoron.exe".to_string()));
        assert_eq!(
            rel::publish_problems(&dist, THORON, GH_REPO, &f.public, &f.minisign_public, now()).unwrap(),
            Vec::<String>::new()
        );
        let calls: Calls = RefCell::new(Vec::new());
        let (code, out, err) = f.publish(&calls);
        assert_eq!(code, 0, "{out}{err}");
        assert!(out.contains("draft release v0.1.2 created"));
        let calls = calls.into_inner();
        assert_eq!(calls.len(), 1); // the draft, and nothing else
        let cmd = &calls[0];
        assert_eq!(
            cmd[..6],
            argv!["gh", "release", "create", "v0.1.2", "--draft", "--repo"]
        );
        let after = |flag: &str| cmd.iter().position(|c| c == flag).unwrap() + 1;
        assert_eq!(cmd[after("--target")], COMMIT);
        assert_eq!(cmd[after("--title")], "Thoron 0.1.2");
        assert!(!cmd.contains(&"--discussion-category".to_string())); // gh refuses it for a draft
        assert!(out.contains(
            "gh release edit v0.1.2 --repo KuchiSofts/thoron --draft=false --latest --discussion-category Announcements"
        ));
        assert_eq!(cmd[after("--notes-file")], rel::shown(&dist.join("NOTES.md")));
        let uploaded: Vec<String> = cmd[after("--notes-file") + 1..].to_vec();
        let expected: Vec<String> = [
            record_name(),
            "SHA256SUMS".into(),
            "SHA256SUMS.minisig".into(),
            licences(),
            installer(),
            portable_zip(),
            "update.json".into(),
            "update.json.sig".into(),
        ]
        .iter()
        .map(|name| rel::shown(&dist.join(name)))
        .collect();
        assert_eq!(uploaded, expected);
        assert!(out.contains("release: the wiki is not published from here."));
        assert!(out.ends_with(
            "    thoron-docs publish-wiki --repo KuchiSofts/thoron --dry-run\n    thoron-docs publish-wiki --repo \
             KuchiSofts/thoron\n"
        ));
    }

    #[test]
    fn test_any_changed_byte_of_the_manifest_or_the_signature_is_refused() {
        let f = ReleaseFixture::new();
        let dist = prepared(&f, &[]);
        let (raw, signature) = f.manifest(None);
        for (name, content) in [("update.json", &raw), ("update.json.sig", &signature)] {
            for offset in 0..content.len() {
                let mut flipped = content.clone();
                flipped[offset] ^= 0x01;
                let verified = if name == "update.json" {
                    mf::verify(&flipped, &signature, &f.public, &hosts())
                } else {
                    mf::verify(&raw, &flipped, &f.public, &hosts())
                };
                assert!(matches!(verified, Err(mf::Error::Signature(_))), "{name} {offset}");
                fs::write(dist.join(name), &flipped).unwrap();
                let found =
                    rel::publish_problems(&dist, THORON, GH_REPO, &f.public, &f.minisign_public, now()).unwrap();
                assert_eq!(found.len(), 1, "{name} {offset} {found:?}");
                assert!(found[0].contains("update manifest: the signature does not hold with the public key given"));
            }
            fs::write(dist.join(name), content).unwrap();
        }
        assert_eq!(
            rel::publish_problems(&dist, THORON, GH_REPO, &f.public, &f.minisign_public, now()).unwrap(),
            Vec::<String>::new()
        );
        assert!(raw.len() > 500);
    }

    #[test]
    fn test_publish_refuses_a_manifest_with_a_changed_byte() {
        let f = ReleaseFixture::new();
        let dist = prepared(&f, &[]);
        let (raw, _) = f.manifest(None);
        let text = String::from_utf8(raw.clone()).unwrap();
        fs::write(
            dist.join("update.json"),
            text.replace("\"critical\": false", "\"critical\": true "),
        )
        .unwrap();
        publish_refused(
            &f,
            "update manifest: the signature does not hold with the public key given",
        );
        fs::write(dist.join("update.json"), [raw.clone(), b"\n".to_vec()].concat()).unwrap();
        publish_refused(&f, "update manifest: the signature does not hold");
        fs::write(dist.join("update.json"), &raw).unwrap();
        let calls: Calls = RefCell::new(Vec::new());
        assert_eq!(f.publish(&calls).0, 0);
    }

    #[test]
    fn test_publish_refuses_a_manifest_that_is_missing_unsigned_or_signed_by_another_key() {
        let f = ReleaseFixture::new();
        let dist = prepared(&f, &[]);
        let (_, signature) = f.manifest(None);
        publish_refused_with(
            &f,
            "update manifest: the signature does not hold",
            THORON,
            Some(&keygen().1),
            now(),
        );
        fs::remove_file(dist.join("update.json.sig")).unwrap();
        publish_refused(&f, "update manifest: update.json is not signed (no update.json.sig)");
        // a signature in another form
        fs::write(dist.join("update.json.sig"), b64(&signature)).unwrap();
        publish_refused(&f, "update manifest: the signature does not hold");
        fs::write(dist.join("update.json.sig"), &signature).unwrap();
        fs::remove_file(dist.join("update.json")).unwrap();
        publish_refused(&f, "update manifest: there is none (update.json)");
        fs::write(dist.join("update.json"), b"").unwrap();
        publish_refused(&f, "update manifest: a manifest is 1 to 262144 bytes, not 0");
    }

    #[test]
    fn test_publish_takes_no_public_key_that_is_none() {
        let f = ReleaseFixture::new();
        prepared(&f, &[]);
        for (name, key) in [("zeros", vec![0u8; 32]), ("a short key", f.public[..31].to_vec())] {
            let calls: Calls = RefCell::new(Vec::new());
            let (code, _, err) = f.publish_with(None, THORON, Some(&key), now(), &calls);
            assert_eq!(code, 2, "{name}");
            assert!(err.contains("--manifest-public-key"), "{name}: {err}");
            assert!(calls.borrow().is_empty());
        }
        // and none at all
        let (code, _, err) = f.main(
            &argv!["publish", "--dist", f.dist, "--version", THORON, "--gh-repo", GH_REPO],
            now(),
            |_| {},
        );
        assert_eq!(code, 2);
        assert!(
            err.contains("error: the following arguments are required: --manifest-public-key"),
            "{err}"
        );
    }

    #[test]
    fn test_publish_refuses_a_manifest_whose_packages_are_not_the_folders() {
        let f = ReleaseFixture::new();
        let dist = prepared(&f, &[]);
        // the draft would get another tag
        publish_refused_with(
            &f,
            &format!(
                "{VARIANT}/installed/full is at {}, which is no file of release v{BUILD} of {GH_REPO}",
                installer_url()
            ),
            BUILD,
            None,
            now(),
        );
        let installer_file = dist.join(installer());
        fs::write(&installer_file, b"installer bytez").unwrap(); // the same length, another content
        publish_refused(
            &f,
            &format!(
                "update manifest: {VARIANT}/installed/full: the size and SHA-256 are not those of {} in the folder",
                installer()
            ),
        );
        publish_refused(
            &f,
            &format!("{} does not have the SHA-256 that SHA256SUMS lists", installer()),
        );
        fs::remove_file(&installer_file).unwrap();
        publish_refused(
            &f,
            &format!(
                "update manifest: {VARIANT}/installed/full names {}, which is not in the folder",
                installer()
            ),
        );
        publish_refused(&f, &format!("{} is in SHA256SUMS and not in the folder", installer()));
    }

    #[test]
    fn test_publish_refuses_a_manifest_no_copy_would_take_today() {
        let f = ReleaseFixture::new();
        prepared(&f, &[]);
        publish_refused_with(
            &f,
            "update manifest: expired 2026-12-31T12:00:00Z",
            THORON,
            None,
            now() + 32 * DAY,
        );
        publish_refused_with(
            &f,
            "update manifest: published 2026-12-01T12:00:00Z is after this computer's clock",
            THORON,
            None,
            now() - 2 * DAY,
        );
    }

    #[test]
    fn test_publish_refuses_a_folder_with_a_file_prepare_did_not_write() {
        let f = ReleaseFixture::new();
        let dist = prepared(&f, &[]);
        fs::write(dist.join("notes for myself.txt"), "x").unwrap();
        publish_refused(
            &f,
            "notes for myself.txt is not in SHA256SUMS; only what prepare wrote belongs in the folder",
        );
        fs::remove_file(dist.join("notes for myself.txt")).unwrap();
        fs::create_dir(dist.join("old")).unwrap();
        publish_refused(&f, "old is a folder; a release folder holds files only");
        fs::remove_dir(dist.join("old")).unwrap();
        fs::remove_file(dist.join("SHA256SUMS.minisig")).unwrap();
        publish_refused(&f, "no signature (SHA256SUMS.minisig)");
    }

    #[test]
    fn test_without_the_key_there_is_no_manifest_and_prepare_and_publish_say_so() {
        let f = ReleaseFixture::new();
        let (code, out, err) = f.prepare(&[]);
        assert_eq!(code, 0, "{out}{err}");
        assert!(
            out.contains("release: no update manifest was made (no --manifest-key); publish will refuse this release")
        );
        assert!(out.contains("release: SHA256SUMS is not signed (no --minisign-key); publish will refuse it"));
        assert_eq!(
            names(&f.dist),
            [
                record_name(),
                "NOTES.md".into(),
                "SHA256SUMS".into(),
                licences(),
                installer(),
                portable_zip()
            ]
        );
        assert!(f.key_reads.borrow().is_empty());
        f.minisign_stand_in(None);
        publish_refused(
            &f,
            "update manifest: there is none (update.json); prepare makes it when it is given --manifest-key",
        );
    }

    #[test]
    fn test_the_private_key_is_read_from_the_path_given_and_written_nowhere() {
        let f = ReleaseFixture::new();
        let mut args = f.with_manifest(&[]);
        args.extend(f.with_adblock(SERIAL));
        let (code, out, err) = f.prepare(&args);
        assert_eq!(code, 0, "{out}{err}");
        assert_eq!(
            *f.key_reads.borrow(),
            [f.keys.join("adblock.key"), f.keys.join("manifest.key")]
        );
        assert!(!f.keys.exists());
        let mut written = Vec::new();
        fn every(folder: &Path, into: &mut Vec<u8>) {
            for entry in fs::read_dir(folder).unwrap().flatten() {
                if entry.path().is_dir() {
                    every(&entry.path(), into);
                } else {
                    into.extend(fs::read(entry.path()).unwrap());
                }
            }
        }
        every(&f.root(), &mut written);
        let said = format!("{out}{err}").into_bytes();
        let found = |haystack: &[u8], needle: &[u8]| haystack.windows(needle.len()).any(|w| w == needle);
        for key in [f.private, f.adblock_private] {
            let hex: String = key.iter().map(|b| format!("{b:02x}")).collect();
            for form in [key.to_vec(), b64(&key).into_bytes(), hex.into_bytes()] {
                assert!(!found(&written, &form));
                assert!(!found(&said, &form));
            }
        }
    }

    #[test]
    fn test_a_key_file_in_the_repository_stops_prepare_before_anything_is_packaged() {
        let f = ReleaseFixture::new();
        for folder in [f.repo.clone(), f.dist.clone(), f.out.clone()] {
            let (code, _, err) = f.prepare(&argv![
                "--manifest-key",
                folder.join("manifest.key"),
                "--manifest-public-key",
                b64(&f.public),
                "--gh-repo",
                GH_REPO,
                "--first-manifest",
                "--min-updater-version",
                BUILD,
            ]);
            assert_eq!(code, 2, "{folder:?}");
            assert!(err.contains("--manifest-key: the key file is inside"), "{err}");
            assert!(f.key_reads.borrow().is_empty());
            f.assert_nothing_packaged(None);
        }
    }

    #[test]
    fn test_a_minisign_key_inside_the_repository_or_the_build_is_refused_unread() {
        // stricter than the Python script, which read the minisign key wherever it was
        let f = ReleaseFixture::new();
        for folder in [f.repo.clone(), f.src.clone(), f.out.clone()] {
            let key = folder.join("minisign.key");
            fs::write(&key, "never read").unwrap();
            let (code, _, err) = f.prepare(&argv!["--minisign-key", key]);
            assert_eq!(code, 2, "{folder:?}");
            assert!(err.contains("--minisign-key: the key file is inside"), "{err}");
            f.assert_nothing_packaged(None);
            fs::remove_file(&key).unwrap();
        }
    }

    #[test]
    fn test_a_key_that_is_not_the_one_copies_hold_stops_prepare_before_anything_is_packaged() {
        let f = ReleaseFixture::new();
        let (code, out, err) = f.prepare(&argv![
            "--manifest-key",
            f.keys.join("manifest.key"),
            "--manifest-public-key",
            b64(&keygen().1),
            "--gh-repo",
            GH_REPO,
            "--first-manifest",
            "--min-updater-version",
            BUILD,
        ]);
        assert_eq!(code, 1);
        assert!(err.contains("release: update manifest: --manifest-key does not belong to the public key"));
        assert!(err.contains("release: keys: --manifest-public-key is not the key this build holds"));
        assert!(out.contains("2 problem(s); nothing was packaged"), "{out}");
        f.assert_nothing_packaged(None);
    }

    #[test]
    fn test_a_build_without_thorons_version_gets_no_manifest() {
        let f = ReleaseFixture::new();
        f.set_version(BUILD, None);
        let (code, _, err) = f.prepare(&f.with_manifest(&[]));
        assert_eq!(code, 2);
        assert!(err.contains("chrome/VERSION has no THORON_VERSION"), "{err}");
        f.assert_nothing_packaged(None);
    }

    #[test]
    fn test_the_options_of_the_manifest_go_together() {
        let f = ReleaseFixture::new();
        let key = argv!["--manifest-key", f.keys.join("manifest.key")];
        let public = argv!["--manifest-public-key", b64(&f.public)];
        let join = |parts: &[&[String]]| -> Vec<String> { parts.concat() };
        for (name, args, says) in [
            (
                "no public key",
                join(&[&key, &argv!["--gh-repo", GH_REPO, "--first-manifest"]]),
                "--manifest-key needs --manifest-public-key",
            ),
            (
                "no repository",
                join(&[&key, &public, &argv!["--first-manifest"]]),
                "--manifest-key needs --gh-repo",
            ),
            (
                "nothing about the manifest before",
                join(&[&key, &public, &argv!["--gh-repo", GH_REPO]]),
                "--manifest-key needs --previous-manifest <the last update.json>, or --first-manifest",
            ),
            (
                "a first manifest without the oldest updater",
                join(&[&key, &public, &argv!["--gh-repo", GH_REPO, "--first-manifest"]]),
                "the first manifest of a channel needs --min-updater-version",
            ),
            (
                "options without the key",
                join(&[&public, &argv!["--critical", "--manifest-days", "0"]]),
                "--manifest-public-key, --critical, --manifest-days: only with --manifest-key",
            ),
            (
                "the manifest of a halted release without the key",
                argv!["--halted", "x"],
                "--halted: only with --manifest-key",
            ),
            (
                "the manifest of a halted release for a channel's first manifest",
                join(&[
                    &key,
                    &public,
                    &argv!["--gh-repo", GH_REPO, "--first-manifest", "--halted", "x"],
                ]),
                "--halted needs --previous-manifest <the halt>",
            ),
            (
                "the evidence of a halted release without its manifest",
                argv!["--halted-update-check", "x", "--halted-per-user-update-check", "y"],
                "--halted-update-check, --halted-per-user-update-check: only with --halted",
            ),
            (
                "the ad blocker's options without its key",
                argv!["--adblock-serial", SERIAL],
                "--adblock-serial: only with --adblock-key",
            ),
            (
                "the ad blocker's key alone",
                argv!["--adblock-key", f.keys.join("adblock.key")],
                "--adblock-key needs --adblock-public-key, --adblock-serial",
            ),
        ] {
            let (code, _, err) = f.prepare(&args);
            assert_eq!(code, 2, "{name}");
            assert!(err.contains(says), "{name}: {err}");
            f.assert_nothing_packaged(None);
        }
        // both said about the manifest before
        let (code, _, err) = f.prepare(&join(&[
            &key,
            &public,
            &argv!["--gh-repo", GH_REPO, "--first-manifest", "--previous-manifest", "x"],
        ]));
        assert_eq!(code, 2);
        assert!(err.contains("not allowed with argument"), "{err}");
    }

    #[test]
    fn test_a_folder_left_half_made_says_so_and_is_not_published() {
        let f = ReleaseFixture::new();
        let (code, _, err) = f.prepare_with(&f.with_manifest(&[]), Prep::default(), |h| {
            h.sign_manifest = Box::new(
                |_: &[u8], _: &[u8], _: &[u8], _: &mf::Hosts, _: i64| -> Result<Vec<u8>, mf::Error> {
                    Err(mf::Error::Signature("the signature just made does not verify".into()))
                },
            )
        });
        assert_eq!(code, 2);
        assert!(
            err.contains("is incomplete; remove it before running prepare again"),
            "{err}"
        );
        assert!(!names(&f.dist).contains(&"update.json".to_string()));
        f.minisign_stand_in(None);
        publish_refused(&f, "update manifest: there is none");
    }

    // test_without_the_package_that_signs_prepare_says_so is not here: the Python tool needed the package
    // cryptography to sign; this program signs with its own Ed25519 code and needs nothing besides.

    #[test]
    fn test_the_next_release_follows_the_manifest_of_the_one_before() {
        let f = ReleaseFixture::new();
        let first = prepared(&f, &[]);
        let second = first.with_file_name("dist-next");
        f.tags.borrow_mut().push(format!("v{THORON}")); // the first draft was published
        f.set_version(NEXT_BUILD, Some(NEXT_THORON));
        let (code, out, err) = f.prepare_with(
            &f.with_manifest(&argv!["--previous-manifest", first.join("update.json")]),
            Prep {
                dist: Some(second.clone()),
                previous: Some(BUILD.into()),
                clock: Some(now() + 3600),
                soak: Some(SOAK_REPORT.replace(BUILD, NEXT_BUILD)),
                sandbox: Some(SANDBOX_EVIDENCE.replace(BUILD, NEXT_BUILD)),
                network: Some(NETWORK_REPORT.replace(BUILD, NEXT_BUILD)),
                update: Some(UPDATE_REPORT.replace(&format!("Build: {BUILD}"), &format!("Build: {NEXT_BUILD}"))),
                ..Prep::default()
            },
            |_| {},
        );
        assert_eq!(code, 0, "{out}{err}");
        let (raw, sig) = f.manifest(Some(&second));
        let data = mf::verify(&raw, &sig, &f.public, &hosts()).unwrap();
        let text = |key: &str| data.get(key).and_then(Json::as_str).unwrap_or("").to_string();
        assert_eq!(
            (
                data.get("serial").and_then(Json::as_int),
                text("version"),
                text("thoron_version"),
                text("min_updater_version")
            ),
            (Some(2026120101), NEXT_BUILD.into(), NEXT_THORON.into(), BUILD.into())
        );
        let (raw, sig) = f.manifest(None);
        let before = mf::verify(&raw, &sig, &f.public, &hosts()).unwrap();
        assert_eq!(mf::succession_problems(&data, &before), Vec::<String>::new());
        let url = data
            .get("packages")
            .unwrap()
            .get(VARIANT)
            .unwrap()
            .get("installed")
            .unwrap();
        let url = url.get("full").unwrap().get("url").unwrap().as_str().unwrap();
        assert!(url.contains(&format!(
            "/releases/download/v{NEXT_THORON}/thoron-{NEXT_BUILD}-{VARIANT}-installer.exe"
        )));
        f.minisign_stand_in(Some(&second));
        let calls: Calls = RefCell::new(Vec::new());
        assert_eq!(
            f.publish_with(Some(&second), NEXT_THORON, None, now() + 3600, &calls).0,
            0
        );
    }

    #[test]
    fn test_a_release_that_does_not_follow_the_manifest_before_is_not_packaged() {
        let f = ReleaseFixture::new();
        let first = prepared(&f, &[]);
        let second = first.with_file_name("dist-next");
        f.set_version(NEXT_BUILD, Some(THORON)); // a new build under the old Thoron version
        let (code, out, err) = f.prepare_with(
            &f.with_manifest(&argv!["--previous-manifest", first.join("update.json")]),
            Prep {
                dist: Some(second.clone()),
                previous: Some(BUILD.into()),
                ..Prep::default()
            },
            |_| {},
        );
        assert_eq!(code, 1, "{out}{err}");
        assert!(err
            .contains("release: update manifest: thoron_version: 0.1.2 is not higher than the previous release 0.1.2"));
        assert!(out.contains("nothing was packaged"));
        f.assert_nothing_packaged(Some(&second));
    }

    /// ROADMAP P3.29: the fix after a halt follows the halt, whose content is the good release's, so by its numbers
    /// any build above the good release may follow it. `prepare` signs the fix's manifest, so it is `prepare` that
    /// is shown the manifest the halt replaced: the manifest before is then a halt and no old manifest, and the fix
    /// is above the release that was halted, whose copies read anything lower as a downgrade.
    #[test]
    fn test_the_fix_after_a_halt_is_held_to_the_manifest_the_halt_replaced() {
        let f = ReleaseFixture::new();
        let good = prepared(&f, &[]);
        f.tags.borrow_mut().push(format!("v{THORON}"));
        // prepare of the build `build` as Thoron `thoron`, at `clock`, after the release of the build `last`
        let next = |build: &str, thoron: &str, last: &str, clock: i64, dist: &Path, more: &[String]| {
            f.set_version(build, Some(thoron));
            f.prepare_with(
                &f.with_manifest(more),
                Prep {
                    dist: Some(dist.to_path_buf()),
                    previous: Some(last.into()),
                    clock: Some(clock),
                    soak: Some(SOAK_REPORT.replace(BUILD, build)),
                    sandbox: Some(SANDBOX_EVIDENCE.replace(BUILD, build)),
                    network: Some(NETWORK_REPORT.replace(BUILD, build)),
                    update: Some(UPDATE_REPORT.replace(&format!("Build: {BUILD}"), &format!("Build: {build}"))),
                    ..Prep::default()
                },
                |_| {},
            )
        };
        // the release that is halted, and the halt: the good release as it was published, above that manifest
        let bad = good.with_file_name("dist-bad");
        let (code, out, err) = next(
            NEXT_BUILD,
            NEXT_THORON,
            BUILD,
            now() + 3600,
            &bad,
            &argv!["--previous-manifest", good.join("update.json")],
        );
        assert_eq!(code, 0, "{out}{err}");
        f.tags.borrow_mut().push(format!("v{NEXT_THORON}"));
        let halt = f.root().join("update-halt.json");
        let made = mf::halt(
            &f.manifest(Some(&bad)).0,
            &f.manifest(Some(&good)).0,
            now() + 7200,
            &hosts(),
            30,
        )
        .unwrap();
        fs::write(&halt, made).unwrap();
        let (of_good, of_bad) = (good.join("update.json"), bad.join("update.json"));
        let after = |before: &Path, halted: &Path| argv!["--previous-manifest", before, "--halted", halted];
        // the fix, Thoron 0.1.4, a day later
        let fix = |build: &str, last: &str, dist: &str, more: &[String]| {
            next(build, "0.1.4", last, now() + DAY, &good.with_file_name(dist), more)
        };
        let refused = |build: &str, last: &str, more: &[String], lines: &[&str]| {
            let (code, out, err) = fix(build, last, "dist-refused", more);
            assert_eq!(code, 1, "{out}{err}");
            for line in lines {
                assert!(err.contains(&format!("release: {line}")), "{line} in {err}");
            }
            assert_eq!(
                out,
                format!("release: {} problem(s); nothing was packaged\n", lines.len()),
                "{err}"
            );
            f.assert_nothing_packaged(Some(&good.with_file_name("dist-refused")));
        };
        let fix_build = "158.0.8127.4600";
        let no_halt = "update manifest: the manifest before this one (--previous-manifest) is not a halt of the one \
                       --halted names: ";
        // the good release's own manifest is no halt of the bad one: a halt is above the manifest it replaced
        refused(
            fix_build,
            NEXT_BUILD,
            &after(&of_good, &of_bad),
            &[
                &format!("{no_halt}serial: 2026120100 is not higher than the previous manifest's 2026120101\n"),
                &format!("{no_halt}published: "),
            ],
        );
        // and the halt is no halt of the good release's own manifest
        refused(
            fix_build,
            NEXT_BUILD,
            &after(&halt, &of_good),
            &[&format!(
                "{no_halt}version: a halt names an earlier release than the current {BUILD} (Thoron {THORON}), not \
                 {BUILD} (Thoron {THORON})\n"
            )],
        );
        // a build above the good release and below the halted one follows the halt by its numbers, and would never
        // reach the copies that took the halted release
        let low = "158.0.8127.4400";
        refused(
            low,
            BUILD,
            &after(&halt, &of_bad),
            &[&format!(
                "update manifest: after the halt of the release --halted names: version: {low} (Thoron 0.1.4) is not \
                 above the halted {NEXT_BUILD} (Thoron {NEXT_THORON}): copies on the halted release would never take \
                 it\n"
            )],
        );
        // the evidence of the update from a halted release is asked of a Linux release
        let evidence = f.root().join("halted.txt");
        fs::write(&evidence, stamped("", &f.binary())).unwrap();
        let mut with_evidence = after(&halt, &of_bad);
        with_evidence.extend(argv!["--halted-update-check", evidence]);
        refused(
            fix_build,
            NEXT_BUILD,
            &with_evidence,
            &[
                "update: --halted-update-check is for a Linux release; a Windows one is asked for the update from \
               --previous only\n",
            ],
        );
        // the fix: after the halt, and above the release that was halted
        let (code, out, err) = fix(fix_build, NEXT_BUILD, "dist-fix", &after(&halt, &of_bad));
        assert_eq!(code, 0, "{out}{err}");
        let (raw, signature) = f.manifest(Some(&good.with_file_name("dist-fix")));
        let data = mf::verify(&raw, &signature, &f.public, &hosts()).unwrap();
        let (halt, bad) = (
            mf::parse(&fs::read(&halt).unwrap(), &hosts()).unwrap(),
            mf::parse(&fs::read(&of_bad).unwrap(), &hosts()).unwrap(),
        );
        assert_eq!(mf::succession_problems(&data, &halt), Vec::<String>::new());
        assert_eq!(mf::after_halt_problems(&data, &bad), Vec::<String>::new());
    }
}

/// P2.24: a release is higher than the newest release tag and may skip numbers (every finished stage raises the
/// version, the owner's rule of 2026-12-11); with no tag it is at least 0.1.1.
mod version_gate_tests {
    use super::*;

    #[test]
    fn test_the_next_version_after_the_last_release_tag_passes() {
        let f = ReleaseFixture::new();
        f.passes(&[]); // 0.1.2 after v0.1.1
        f.tags
            .borrow_mut()
            .extend(argv!["adblock-resources", "v158.0.8127.3000", "vNext"]); // no releases
        f.passes(&[]);
        // the next minor version, and numbers skipped since v0.1.1: each in a repository of its own, for a
        // release that was prepared leaves a record of what it owes, which the next one is held against
        for next in ["0.2.0", "0.1.3", "0.1.5", "0.2.1", "1.0.0"] {
            let f = ReleaseFixture::new();
            f.set_version(BUILD, Some(next));
            f.passes(&[]);
        }
    }

    #[test]
    fn test_a_version_that_is_not_higher_than_the_last_release_is_refused() {
        let f = ReleaseFixture::new();
        for (thoron, tags, says) in [
            (
                "0.1.1",
                vec!["v0.1.1"],
                "Thoron 0.1.1 is not higher than the last release 0.1.1: the next is 0.1.2 or 0.2.0",
            ),
            (
                "0.1.2",
                vec!["v0.1.1", "v0.1.2"],
                "Thoron 0.1.2 is not higher than the last release 0.1.2: the next is 0.1.3 or 0.2.0",
            ),
            (
                "0.1.2",
                vec!["v0.1.2", "v0.1.10", "v0.1.9"],
                "Thoron 0.1.2 is not higher than the last release 0.1.10: the next is 0.1.11 or 0.2.0",
            ),
            (
                "0.1.0",
                vec!["v0.1.1"],
                "Thoron 0.1.0 is not higher than the last release 0.1.1",
            ),
            (
                "0.1.02",
                vec!["v0.1.1"],
                "Thoron 0.1.02 is not written as plain numbers (0.1.2)",
            ),
        ] {
            f.set_version(BUILD, Some(thoron));
            *f.tags.borrow_mut() = tags.iter().map(|t| t.to_string()).collect();
            f.refused(&format!("Thoron version: {says}"), &[]);
        }
    }

    #[test]
    fn test_with_no_release_tag_the_first_version_is_at_least_0_1_1() {
        let f = ReleaseFixture::new();
        f.tags.borrow_mut().clear();
        f.passes(&[]); // 0.1.2
        f.set_version(BUILD, Some("0.1.0"));
        f.refused(
            "Thoron version: Thoron 0.1.0 is below the first version: no release is tagged yet, and the first is 0.1.1",
            &[],
        );
        for first in ["0.1.1", "0.1.5"] {
            f.set_version(BUILD, Some(first));
            f.passes(&[]);
        }
    }

    #[test]
    fn test_a_build_without_thorons_version_is_refused() {
        let f = ReleaseFixture::new();
        f.set_version(BUILD, None);
        f.refused(
            "Thoron version: chrome/VERSION has no THORON_VERSION: run thoron-release version thoron first",
            &[],
        );
    }

    #[test]
    fn test_the_tags_asked_for_are_those_of_the_repository_given() {
        let f = ReleaseFixture::new();
        f.passes(&[]);
        assert_eq!(f.tag_asks.borrow().as_slice(), std::slice::from_ref(&f.repo));
    }
}

/// L.2: no release without the source tag and the Chromium tag in BUILDINFO and the text of the GPL.
mod source_tests {
    use super::*;

    #[test]
    fn test_a_build_record_that_names_its_source_has_no_problem() {
        let f = ReleaseFixture::new();
        let info = rel::read_buildinfo(&f.buildinfo).unwrap();
        assert_eq!(
            rel::source_problems(&info, Some(THORON), Some("158.0.8127.30")),
            Vec::<String>::new()
        );
    }

    #[test]
    fn test_a_build_record_without_its_source_is_refused() {
        let f = ReleaseFixture::new();
        for (name, changes, says) in [
            (
                "no source tag",
                vec![("source_tag", Value::Null)],
                "BUILDINFO: no source tag (source_tag)",
            ),
            (
                "another release's tag",
                vec![("source_tag", str_value("v0.1.1"))],
                "BUILDINFO: the source tag is v0.1.1, and the build is Thoron 0.1.2 (v0.1.2)",
            ),
            (
                "no Chromium tag",
                vec![("chromium_tag", str_value(""))],
                "BUILDINFO: no Chromium tag (chromium_tag)",
            ),
            (
                "the build number for Chromium's tag",
                vec![("chromium_tag", str_value(BUILD))],
                "BUILDINFO: the Chromium tag is 158.0.8127.3000, and the build is made of Chromium 158.0.8127.30",
            ),
            (
                "no commit",
                vec![("thoron_commit", Value::Null)],
                "BUILDINFO: no commit (thoron_commit) for the source tag",
            ),
            (
                "a short commit",
                vec![("thoron_commit", str_value(&COMMIT[..12]))],
                "BUILDINFO: no commit (thoron_commit)",
            ),
            (
                "uncommitted changes",
                vec![("thoron_dirty", Value::Bool(true))],
                "BUILDINFO: the build was not made from a tree with nothing uncommitted (thoron_dirty)",
            ),
        ] {
            f.record(changes);
            let (code, out, err) = f.prepare(&[]);
            assert_eq!(code, 1, "{name}: {out}{err}");
            assert!(err.contains(&format!("release: {says}")), "{name}: {err}");
            f.assert_nothing_packaged(None);
        }
    }

    #[test]
    fn test_a_record_as_it_was_written_before_names_nothing_and_is_refused() {
        let f = ReleaseFixture::new();
        fs::write(
            &f.buildinfo,
            "{\"variant\": \"win-x64-avx2\", \"chromium_version\": \"158.0.8127.3000\"}",
        )
        .unwrap();
        let (code, _, err) = f.prepare(&[]);
        assert_eq!(code, 1);
        for says in [
            "no source tag",
            "no Chromium tag",
            "no commit",
            "the build was not made from a tree with nothing uncommitted",
        ] {
            assert!(err.contains(&format!("release: BUILDINFO: {says}")), "{says}: {err}");
        }
        fs::write(&f.buildinfo, "not a record").unwrap();
        let (code, _, err) = f.prepare(&[]);
        assert_eq!(code, 2);
        assert!(err.contains("BUILDINFO.json is not JSON"), "{err}");
        f.assert_nothing_packaged(None);
    }

    #[test]
    fn test_a_build_tree_without_the_whole_gpl_text_is_refused() {
        let f = ReleaseFixture::new();
        fs::write(&f.gpl, GPL.replace("END OF TERMS AND CONDITIONS", "")).unwrap();
        f.refused(
            "licences: third_party/thoron_notices/LICENSE.GPL-3.0 is not the whole GNU GPL version 3: it lacks 'END \
             OF TERMS AND CONDITIONS'",
            &[],
        );
        fs::write(&f.gpl, "BSD 3-Clause License\n").unwrap();
        f.refused(
            "licences: third_party/thoron_notices/LICENSE.GPL-3.0 is not the whole GNU GPL version 3",
            &[],
        );
        fs::remove_file(&f.gpl).unwrap();
        f.refused(
            "licences: the build tree has no third_party/thoron_notices/LICENSE.GPL-3.0",
            &[],
        );
    }

    #[test]
    fn test_a_licence_file_missing_from_the_repository_is_refused() {
        let f = ReleaseFixture::new();
        fs::remove_file(f.repo.join("LICENSE.md")).unwrap();
        f.refused(
            "licences: LICENSE.md is not in the repository; the licence bundle holds it",
            &[],
        );
    }

    #[test]
    fn test_the_release_carries_the_licence_bundle_with_the_gpl_text() {
        let f = ReleaseFixture::new();
        fs::write(
            f.repo.join("NOTICE"),
            b"Thoron - third-party notices\r\n\r\nBSD-3-Clause and GPL-3.0.\r\n",
        )
        .unwrap();
        assert_eq!(f.prepare(&[]).0, 0);
        let bundle = f.dist.join(licences());
        assert_eq!(
            zip_names(&bundle),
            [
                "licenses/CREDITS.md",
                "licenses/GPL-3.0.txt",
                "licenses/LICENSE.md",
                "licenses/NOTICE",
                "licenses/PATCH_LICENSES.md"
            ]
        );
        assert_eq!(zip_read(&bundle, "licenses/GPL-3.0.txt"), fs::read(&f.gpl).unwrap());
        // the repository's line ends, not the checkout's
        assert_eq!(
            zip_read(&bundle, "licenses/NOTICE"),
            b"Thoron - third-party notices\n\nBSD-3-Clause and GPL-3.0.\n"
        );
        assert_eq!(
            zip_read(&bundle, "licenses/PATCH_LICENSES.md"),
            inventory().into_bytes()
        );
        let digest = sha(&fs::read(&bundle).unwrap());
        assert!(read(&f.dist.join("SHA256SUMS")).contains(&format!("{digest}  {}\n", licences())));
        assert_eq!(rel::licence_bundle_problems(&f.dist), Vec::<String>::new());
    }

    #[test]
    fn test_the_same_texts_give_the_same_bundle() {
        let f = ReleaseFixture::new();
        let (texts, problems) = rel::licence_texts(&f.repo, &f.src).unwrap();
        assert_eq!(problems, Vec::<String>::new());
        let first = rel::write_licence_bundle(&f.root().join("a.zip"), &texts).unwrap();
        let reversed: Vec<(String, Vec<u8>)> = texts.iter().rev().cloned().collect();
        let second = rel::write_licence_bundle(&f.root().join("b.zip"), &reversed).unwrap();
        assert_eq!(fs::read(&first).unwrap(), fs::read(&second).unwrap());
        // never over another file
        let error = error_of(rel::write_licence_bundle(&first, &texts));
        assert!(
            matches!(
                error,
                Error::Os {
                    class: "FileExistsError",
                    ..
                }
            ),
            "{error:?}"
        );
    }

    #[test]
    fn test_publish_refuses_a_folder_whose_source_is_not_the_drafts_tag() {
        let f = ReleaseFixture::new();
        let dist = f.dist.clone();
        assert_eq!(f.prepare(&f.with_manifest(&[])).0, 0);
        f.minisign_stand_in(None);
        assert_eq!(rel::source_tag_problems(&dist, "v0.1.2"), Vec::<String>::new());
        assert_eq!(
            rel::source_tag_problems(&dist, "v0.1.3"),
            [format!(
                "{} names the source tag v0.1.2, and the draft would be tagged v0.1.3",
                record_name()
            )]
        );
        let calls: Calls = RefCell::new(Vec::new());
        let (code, _, err) = f.publish_with(None, "0.1.3", None, now(), &calls);
        assert_eq!((code, calls.borrow().len()), (1, 0));
        assert!(err.contains(&format!(
            "release: source: {} names the source tag v0.1.2, and the draft would be tagged v0.1.3",
            record_name()
        )));
        fs::remove_file(dist.join(record_name())).unwrap();
        assert_eq!(
            rel::source_tag_problems(&dist, "v0.1.2"),
            ["no build record (BUILDINFO-*.json) in the folder names the source of the release"]
        );
    }

    #[test]
    fn test_publish_refuses_a_folder_without_the_gpl_text() {
        let f = ReleaseFixture::new();
        let dist = f.dist.clone();
        assert_eq!(f.prepare(&f.with_manifest(&[])).0, 0);
        f.minisign_stand_in(None);
        let bundle = dist.join(licences());
        fs::remove_file(&bundle).unwrap();
        let calls: Calls = RefCell::new(Vec::new());
        let (code, _, err) = f.publish(&calls);
        assert_eq!((code, calls.borrow().len()), (1, 0));
        assert!(err.contains("release: licences: no licence bundle (thoron-<version>-licenses.zip) in the folder"));
        rel::write_licence_bundle(&bundle, &[("NOTICE".into(), b"notices\n".to_vec())]).unwrap();
        assert_eq!(
            rel::licence_bundle_problems(&dist),
            [format!("{} holds no licenses/GPL-3.0.txt", licences())]
        );
        fs::remove_file(&bundle).unwrap();
        rel::write_licence_bundle(
            &bundle,
            &[("GPL-3.0.txt".into(), b"GNU GENERAL PUBLIC LICENSE\n".to_vec())],
        )
        .unwrap();
        assert!(rel::licence_bundle_problems(&dist)[0].contains(&format!(
            "GPL-3.0.txt in {} is not the whole GNU GPL version 3",
            licences()
        )));
    }
}

/// P2.8, P3.12: prepare calls the portable tool with the build's launcher and updater, and the release holds the
/// portable .zip.
mod portable_step_tests {
    use super::*;

    fn good() -> Vec<(&'static str, Vec<u8>)> {
        vec![
            ("thoron.exe", b"program".to_vec()),
            ("158.0.8127.3000/chrome.dll", b"dll".to_vec()),
        ]
    }

    #[test]
    fn test_the_release_holds_the_portable_zip_and_no_unpacked_package() {
        let f = ReleaseFixture::new();
        assert_eq!(f.prepare(&[]).0, 0);
        assert!(names(&f.dist).contains(&portable_zip()));
        assert!(!fs::read_dir(&f.dist).unwrap().flatten().any(|e| e.path().is_dir()));
        let package = f.dist.join(portable_zip());
        assert_eq!(
            zip_names(&package),
            [
                format!("ThoronPortable/Application/{BUILD}/{BUILD}/Locales/en-US.pak"),
                format!("ThoronPortable/Application/{BUILD}/{BUILD}/chrome.dll"),
                format!("ThoronPortable/Application/{BUILD}/thoron.exe"),
                format!("ThoronPortable/Application/{BUILD}/thoron_update.exe"),
                "ThoronPortable/Application/current".into(),
                "ThoronPortable/README.txt".into(),
                "ThoronPortable/Thoron.exe".into(),
                "ThoronPortable/variant".into(),
            ]
        );
        assert!(zip_read(&package, &format!("ThoronPortable/Application/{BUILD}/thoron.exe")).ends_with(b"program"));
        assert_eq!(
            zip_read(&package, "ThoronPortable/Thoron.exe"),
            fs::read(f.out.join("thoron_launcher.exe")).unwrap()
        );
        assert_eq!(
            zip_read(
                &package,
                &format!("ThoronPortable/Application/{BUILD}/thoron_update.exe")
            ),
            fs::read(f.out.join("thoron_update.exe")).unwrap()
        );
        assert_eq!(
            zip_read(&package, "ThoronPortable/Application/current"),
            format!("{BUILD}\n").into_bytes()
        );
        assert_eq!(
            zip_read(&package, "ThoronPortable/variant"),
            format!("{VARIANT}\n").into_bytes()
        );
        assert_eq!(crate::portable::audit(&package, None).unwrap(), Vec::<String>::new());
        let digest = sha(&fs::read(&package).unwrap());
        assert!(read(&f.dist.join("SHA256SUMS")).contains(&format!("{digest}  {}\n", portable_zip())));
        assert_eq!(
            rel::package_files(&f.dist, BUILD, VARIANT),
            [("installed", f.dist.join(installer())), ("portable", package.clone())]
        );
        assert_eq!(names(&f.out.join(rel::CHROME_BIN)), [BUILD, "thoron.exe"]);
    }

    #[test]
    fn test_a_launcher_or_an_updater_that_may_not_be_packaged_is_refused() {
        let f = ReleaseFixture::new();
        let (launcher, updater) = (f.out.join("thoron_launcher.exe"), f.out.join("thoron_update.exe"));
        let good = (fs::read(&launcher).unwrap(), fs::read(&updater).unwrap());
        for (name, launcher_bytes, updater_bytes, says) in [
            (
                "a console launcher",
                good.1.clone(),
                good.1.clone(),
                "portable package: the launcher thoron_launcher.exe must be a window program",
            ),
            (
                "a 32-bit launcher",
                program(2, 0x14C, 0x20B, 0x22, b""),
                good.1.clone(),
                "portable package: the launcher thoron_launcher.exe is not a program for x64",
            ),
            (
                "a script for an updater",
                good.0.clone(),
                b"@echo off\r\n".to_vec(),
                "portable package: the updater thoron_update.exe is not a Windows program",
            ),
        ] {
            fs::write(&launcher, launcher_bytes).unwrap();
            fs::write(&updater, updater_bytes).unwrap();
            let (code, out, err) = f.prepare(&[]);
            assert_eq!(code, 1, "{name}: {out}{err}");
            assert!(err.contains(&format!("release: {says}")), "{name}: {err}");
            f.assert_nothing_packaged(None);
        }
        fs::write(&launcher, &good.0).unwrap();
        fs::remove_file(&updater).unwrap();
        f.refused(
            "portable package: the updater thoron_update.exe is missing (--launcher and --updater name them)",
            &[],
        );
    }

    #[test]
    fn test_the_launcher_and_the_updater_can_be_named() {
        let f = ReleaseFixture::new();
        let elsewhere = f.root().join("parts");
        fs::create_dir(&elsewhere).unwrap();
        for name in ["thoron_launcher.exe", "thoron_update.exe"] {
            fs::rename(f.out.join(name), elsewhere.join(format!("signed {name}"))).unwrap();
        }
        f.refused("portable package: the launcher thoron_launcher.exe is missing", &[]);
        let args = argv![
            "--launcher",
            elsewhere.join("signed thoron_launcher.exe"),
            "--updater",
            elsewhere.join("signed thoron_update.exe"),
        ];
        assert_eq!(f.prepare(&args).0, 0);
        assert_eq!(
            zip_read(&f.dist.join(portable_zip()), "ThoronPortable/Thoron.exe"),
            fs::read(elsewhere.join("signed thoron_launcher.exe")).unwrap()
        );
    }

    #[test]
    fn test_a_variant_the_launcher_does_not_know_gets_no_portable_package() {
        let f = ReleaseFixture::new();
        f.refused(
            "portable package: the variant win-x64-avx512 has no portable package: its launcher knows win-x64-avx2 \
             and win-x64-sse4",
            &argv!["--variant", "win-x64-avx512"],
        );
    }

    #[test]
    fn test_the_variant_must_be_the_one_the_build_was_made_for() {
        let f = ReleaseFixture::new();
        f.record(vec![("variant", str_value("win-x64-sse4"))]);
        f.refused(
            "portable package: the build record says the build is for win-x64-sse4, and the release is for \
             win-x64-avx2: the package would tell its launcher the wrong processors",
            &[],
        );
    }

    #[test]
    fn test_a_browser_that_is_not_named_thoron_is_refused() {
        let f = ReleaseFixture::new();
        f.browser(
            &good(),
            Some(b"About Chromium\0Chromium is up to date\0Updating Chromium"),
        );
        f.refused(
            "browser: en-US.pak holds 'Chromium is up to date': the product is still named Chromium",
            &[],
        );
        f.browser(&good(), Some(b"About Thoron"));
        f.refused(
            "browser: en-US.pak lacks 'Thoron is up to date': the product is not named Thoron",
            &[],
        );
    }

    #[test]
    fn test_the_about_page_must_name_the_chromium_it_is_based_on() {
        // upstream's string step and the identity step once made it "Based on Thoron 159.0.8154.34"
        let f = ReleaseFixture::new();
        f.browser(
            &good(),
            Some(b"About Thoron\0Thoron is up to date\0Updating Thoron\0Based on Thoron $1"),
        );
        f.refused(
            "browser: en-US.pak holds 'Based on Thoron': the About page must say 'Based on Chromium'",
            &[],
        );
    }

    #[test]
    fn test_a_program_for_another_processor_is_refused() {
        let f = ReleaseFixture::new();
        f.browser(
            &[
                ("thoron.exe", make_pe(0xAA64, &[], &[])),
                ("158.0.8127.3000/chrome.dll", b"dll".to_vec()),
            ],
            None,
        );
        f.refused("programs: thoron.exe: built for arm64, not x64", &[]);
    }

    #[test]
    fn test_a_browser_built_for_tests_is_refused() {
        let f = ReleaseFixture::new();
        f.browser(
            &[
                ("thoron.exe", b"program".to_vec()),
                (
                    "158.0.8127.3000/chrome.dll",
                    [&b"dll "[..], rel::TEST_UPDATE_KEY].concat(),
                ),
            ],
            None,
        );
        f.refused(
            "browser: chrome.dll trusts the updater's test key: it is a build for tests",
            &[],
        );
    }

    #[test]
    fn test_a_browser_folder_that_already_holds_an_updater_is_refused() {
        let f = ReleaseFixture::new();
        let mut files = good();
        files.push(("thoron_update.exe", b"x".to_vec()));
        f.browser(&files, None);
        f.refused(
            "portable package: the browser folder already holds thoron_update.exe",
            &[],
        );
    }

    #[test]
    fn test_a_browser_folder_that_may_not_be_packaged_is_refused() {
        let f = ReleaseFixture::new();
        let with = |name: &'static str, data: &[u8]| {
            let mut files = good();
            files.push((name, data.to_vec()));
            files
        };
        let next = format!("{NEXT_BUILD}/chrome.dll");
        for (name, files, says) in [
            (
                "a profile",
                with("User Data/Default/Preferences", b"{}"),
                "portable package: profile data or a leftover of a used browser: User Data/Default/Preferences"
                    .to_string(),
            ),
            (
                "Widevine",
                with("158.0.8127.3000/WidevineCdm/manifest.json", b"{}"),
                "portable package: package audit: Widevine must not be bundled".to_string(),
            ),
            (
                "no program",
                vec![("158.0.8127.3000/chrome.dll", b"dll".to_vec())],
                "portable package: package audit: the program thoron.exe is missing".to_string(),
            ),
            (
                "another build",
                vec![("thoron.exe", b"program".to_vec()), (next.as_str(), b"dll".to_vec())],
                format!(
                    "portable package: {NEXT_BUILD}/ is the folder of another version (this build is {BUILD}): delete \
                     the *.manifest of other versions from the out folder, delete chrome.7z there, and build \
                     mini_installer again"
                ),
            ),
        ] {
            f.browser(&files, None);
            let (code, out, err) = f.prepare(&[]);
            assert_eq!(code, 1, "{name}: {out}{err}");
            assert!(err.contains(&format!("release: {says}")), "{name}: {err}");
            f.assert_nothing_packaged(None);
        }
        fs::remove_dir_all(f.out.join(rel::CHROME_BIN)).unwrap();
        f.refused(
            "portable package: the browser folder Chrome-bin is not there (--chrome-bin names it)",
            &[],
        );
    }

    #[test]
    fn test_the_browser_folder_can_be_named() {
        let f = ReleaseFixture::new();
        let elsewhere = f.root().join("staging").join("Chrome-bin");
        fs::create_dir(elsewhere.parent().unwrap()).unwrap();
        fs::rename(f.out.join(rel::CHROME_BIN), &elsewhere).unwrap();
        // the evidence names the binary of the folder that is packaged (the fixture reads it from the out dir's
        // Chrome-bin: the same bytes are left there for it)
        fs::create_dir_all(f.out.join(rel::CHROME_BIN).join(BUILD)).unwrap();
        fs::copy(
            elsewhere.join(BUILD).join("chrome.dll"),
            f.out.join(rel::CHROME_BIN).join(BUILD).join("chrome.dll"),
        )
        .unwrap();
        let (code, out, err) = f.prepare(&argv!["--chrome-bin", elsewhere]);
        assert_eq!(code, 0, "{out}{err}");
        assert!(names(&f.dist).contains(&portable_zip()));
    }

    #[test]
    fn test_a_package_that_fails_while_it_is_made_stops_prepare_and_the_folder_is_called_incomplete() {
        let f = ReleaseFixture::new();
        let (code, _, err) = f.prepare_with(&[], Prep::default(), |h| {
            h.build_portable = Box::new(
                |_: &Path,
                 _: &Path,
                 _: &str,
                 _: &Path,
                 _: &Path|
                 -> Result<crate::portable::Made, crate::portable::PortableError> {
                    Err(crate::portable::PortableError(
                        "the .zip does not hold the package's files".into(),
                    ))
                },
            )
        });
        assert_eq!(code, 2);
        assert!(
            err.contains("release: portable package: the .zip does not hold the package's files"),
            "{err}"
        );
        assert!(
            err.contains("is incomplete; remove it before running prepare again"),
            "{err}"
        );
        assert!(!names(&f.dist).contains(&"SHA256SUMS".to_string()));
    }

    #[test]
    fn test_a_linux_release_folder_gets_no_windows_package() {
        let f = ReleaseFixture::new();
        fs::write(
            f.out.join(format!("thoron-browser_{BUILD}_AVX2.deb")),
            deb_with(&the_deb(), BUILD, &[], &[]),
        )
        .unwrap();
        fs::write(f.out.join("thoron_update"), super::super::elf_check::elf64(62, None)).unwrap();
        let files = rel::assemble(
            &f.out,
            &f.dist,
            BUILD,
            "linux-x64-avx2",
            &f.buildinfo,
            &mut rel::Assembly {
                chrome_bin: Some(f.out.join(rel::CHROME_BIN)),
                ..rel::Assembly::default()
            },
            None,
            &Hooks::default(),
        )
        .unwrap();
        let mut found: Vec<String> = files.iter().map(|p| rel::name_of(p)).collect();
        found.sort();
        assert_eq!(
            found,
            [
                format!("BUILDINFO-{BUILD}-linux-x64-avx2.json"),
                "SHA256SUMS".into(),
                format!("thoron-{BUILD}-linux-x64-avx2-portable.tar.xz"),
                format!("thoron-{BUILD}-linux-x64-avx2-update.zip"),
                format!("thoron-{BUILD}-linux-x64-avx2.deb"),
            ]
        );
    }
}

/// L.3: the contributors are made again, and CREDITS.md and NOTICE must be current; nothing is rewritten.
/// A release holds the files of its own build and of no other: an out folder used for one release after the
/// other keeps each build's `<version>.manifest`, and the installer's file list takes every one of them.
mod other_versions_tests {
    use super::*;

    const REMEDY: &str = "delete the *.manifest of other versions from the out folder, delete chrome.7z there, and \
                          build mini_installer again";

    fn folder(more: &[&'static str]) -> Vec<(&'static str, Vec<u8>)> {
        let mut files = vec![
            ("thoron.exe", b"program".to_vec()),
            ("158.0.8127.3000/chrome.dll", b"dll".to_vec()),
        ];
        files.extend(more.iter().map(|name| (*name, b"<assembly/>".to_vec())));
        files
    }

    #[test]
    fn test_a_browser_folder_with_the_manifest_of_another_version_is_refused_by_name() {
        let f = ReleaseFixture::new();
        f.browser(
            &folder(&[
                "158.0.8127.3000/158.0.8127.2900.manifest",
                "158.0.8127.3000/158.0.8127.3000.manifest",
                "158.0.8127.3000/158.0.8127.3001.manifest",
            ]),
            None,
        );
        let (code, out, err) = f.prepare(&[]);
        assert_eq!(code, 1, "{out}{err}");
        for other in ["158.0.8127.2900", "158.0.8127.3001"] {
            let line = format!(
                "release: portable package: 158.0.8127.3000/{other}.manifest is the manifest of another version \
                 ({other}; this build is 158.0.8127.3000): {REMEDY}\n"
            );
            assert!(err.contains(&line), "{line} in {err}");
        }
        assert_eq!(out, "release: 2 problem(s); nothing was packaged\n");
        f.assert_nothing_packaged(None);
        // the build's own manifest is no leftover
        f.browser(&folder(&["158.0.8127.3000/158.0.8127.3000.manifest"]), None);
        f.passes(&[]);
    }

    #[test]
    fn test_a_browser_folder_with_a_second_version_folder_is_refused_by_name() {
        let f = ReleaseFixture::new();
        f.browser(&folder(&["158.0.8127.2900/chrome.dll"]), None);
        let (code, out, err) = f.prepare(&[]);
        assert_eq!(code, 1, "{out}{err}");
        for line in [
            "release: portable package: one version folder is expected beside thoron.exe, found ['158.0.8127.2900', \
             '158.0.8127.3000']\n"
                .to_string(),
            format!(
                "release: portable package: 158.0.8127.2900/ is the folder of another version (this build is \
                 158.0.8127.3000): {REMEDY}\n"
            ),
        ] {
            assert!(err.contains(&line), "{line} in {err}");
        }
        f.assert_nothing_packaged(None);
    }

    #[test]
    fn test_an_installer_whose_archive_holds_another_version_is_refused_by_name() {
        let f = ReleaseFixture::new();
        let listed = |more: &[&str]| -> Vec<String> { GOOD_LIST.iter().chain(more).map(|s| s.to_string()).collect() };
        // the installer of a build whose out folder held the manifests of the builds before and after it
        let reused = listed(&[
            "Chrome-bin/158.0.8127.3000/158.0.8127.2900.manifest",
            "Chrome-bin/158.0.8127.3000/158.0.8127.3000.manifest",
            "Chrome-bin/158.0.8127.3000/158.0.8127.3001.manifest",
        ]);
        let (code, out, err) = f.prepare_with(&[], Prep::default(), |hooks| {
            hooks.list_archive = Box::new(move |_: &Path, _: &str| Ok(reused.clone()));
        });
        assert_eq!(code, 1, "{out}{err}");
        for other in ["158.0.8127.2900", "158.0.8127.3001"] {
            let line = format!(
                "release: package: Chrome-bin/158.0.8127.3000/{other}.manifest is the manifest of another version \
                 ({other}; this build is 158.0.8127.3000): {REMEDY}\n"
            );
            assert!(err.contains(&line), "{line} in {err}");
        }
        assert_eq!(out, "release: 2 problem(s); nothing was packaged\n");
        f.assert_nothing_packaged(None);
        // an archive that was not made again since the version was raised
        let old = vec![
            "Chrome-bin/thoron.exe".to_string(),
            "Chrome-bin/158.0.8127.2900/chrome.dll".to_string(),
        ];
        let (code, out, err) = f.prepare_with(&[], Prep::default(), |hooks| {
            hooks.list_archive = Box::new(move |_: &Path, _: &str| Ok(old.clone()));
        });
        assert_eq!(code, 1, "{out}{err}");
        assert!(
            err.contains(&format!(
                "release: package: Chrome-bin/158.0.8127.2900/ is the folder of another version (this build is \
                 158.0.8127.3000): {REMEDY}\n"
            )),
            "{err}"
        );
        f.assert_nothing_packaged(None);
        // with the build's own manifest only, it is packaged
        let clean = listed(&["Chrome-bin/158.0.8127.3000/158.0.8127.3000.manifest"]);
        let (code, out, err) = f.prepare_with(&[], Prep::default(), |hooks| {
            hooks.list_archive = Box::new(move |_: &Path, _: &str| Ok(clean.clone()));
        });
        assert_eq!(code, 0, "{out}{err}");
    }
}

/// One build number serves a release, so a build that is made again after a fix keeps its number: what is held
/// against the build is the SHA-256 of the browser binary each evidence ran (ROADMAP Q.16).
mod build_binary_tests {
    use super::*;

    const ONE: &str = "1111111111111111111111111111111111111111111111111111111111111111";
    const TWO: &str = "2222222222222222222222222222222222222222222222222222222222222222";

    #[test]
    fn test_a_report_names_its_binary_as_json_or_as_a_line() {
        assert_eq!(
            rel::evidence_binary(&format!("{{\"build\": \"1.2.3.4\", \"binary_sha256\": \"{ONE}\"}}")),
            Some(ONE.to_string())
        );
        assert_eq!(
            rel::evidence_binary(&format!("Build: 1.2.3.4\r\nbinary_sha256: {ONE}\r\nSOAK: PASSED\r\n")),
            Some(ONE.to_string())
        );
        // none, an empty one, an unknown one, one of another form: none that counts
        for text in [
            "Build: 1.2.3.4\nSOAK: PASSED\n".to_string(),
            "{\"build\": \"1.2.3.4\"}".to_string(),
            "{\"binary_sha256\": \"\"}".to_string(),
            "binary_sha256: unknown\n".to_string(),
            format!("binary_sha256: {}\n", "AB".repeat(32)),
            format!("binary_sha256: {}\n", &ONE[1..]),
            format!("{{\"binary_sha256\": 1, \"x\": \"binary_sha256: {ONE}\"}}"),
            // a second line (the captured browser's text above the tool's own) leaves it unsure
            format!("binary_sha256: {TWO}\nSANDBOX: on\n\nbinary_sha256: {ONE}\nSANDBOX CHECK: PASSED\n"),
        ] {
            assert_eq!(rel::evidence_binary(&text), None, "{text}");
        }
    }

    #[test]
    fn test_evidence_is_held_against_the_build_s_binary() {
        let tmp = Temp::new("build-binary");
        let file = |name: &str, text: &str| {
            let path = tmp.join(name);
            fs::write(&path, text).unwrap();
            path
        };
        let same = file(
            "network.json",
            &format!("{{\"binary_sha256\": \"{ONE}\", \"runs\": []}}"),
        );
        let other = file(
            "soak.txt",
            &format!("Soak: 8.00 h,\nbinary_sha256: {TWO}\nSOAK: PASSED\n"),
        );
        let old = file("sandbox.txt", "Sandbox on (x/1.2.3.4)\nSANDBOX CHECK: PASSED\n");
        let missing = tmp.join("update-check.txt");
        // the captured text of the browser names one, the tool's own line another: which it ran cannot be told
        let twice = file(
            "apparmor.txt",
            &format!("captured: binary_sha256: no\nbinary_sha256: {ONE}\n\nbinary_sha256: {ONE}\nAPPARMOR: PASSED\n"),
        );
        assert_eq!(
            rel::evidence_binary_problems(
                ONE,
                None,
                &[
                    ("--network-report", Some(&same)),
                    ("--soak", Some(&other)),
                    ("--sandbox-evidence", Some(&old)),
                    ("--bench", None),
                    ("--update-check", Some(&missing)), // its own gate says that it is not there
                    ("--apparmor", Some(&twice)),
                ]
            ),
            [
                "--soak soak.txt was taken on another build (its binary_sha256 is not this build's): run it again on \
                 this build (on Windows, on the Chrome-bin copy that ships, not the out dir's)",
                "--sandbox-evidence sandbox.txt names no binary_sha256 of the browser binary it ran (a tool older \
                 than ROADMAP Q.16, or one that could not read the binary): run it again on this build",
                "--apparmor apparmor.txt has more than one binary_sha256 line (one may be the text it captured), so \
                 the binary it ran cannot be told: run it again on this build",
            ]
        );
        // the out dir's unsigned copy is named as such
        assert_eq!(
            rel::evidence_binary_problems(ONE, Some(TWO), &[("--soak", Some(&other))]),
            [
                "--soak soak.txt ran the out dir's unsigned copy of the browser (its binary_sha256 is the out dir's \
              chrome.dll, not the signed one that ships): run it again on <out>\\Chrome-bin\\thoron.exe"
            ]
        );
    }

    #[test]
    fn test_the_build_s_binary_is_the_one_it_packages() {
        let tmp = Temp::new("build-binary-of");
        let out = tmp.join("out");
        let chrome_bin = out.join(rel::CHROME_BIN);
        let hex = |data: &[u8]| thoron_common::sha256::hex(&thoron_common::sha256::digest(data));
        // Windows: the packaged browser folder's chrome.dll, the copy that is signed; never the out folder's
        let none = Err(format!(
            "the build's browser binary ({BUILD}/chrome.dll of the browser folder) cannot be read, so no evidence can \
             be tied to this build"
        ));
        assert_eq!(rel::build_binary(&out, Some(&chrome_bin), BUILD, "win"), none);
        put(&out.join("chrome.dll"), b"built");
        assert_eq!(rel::build_binary(&out, Some(&chrome_bin), BUILD, "win"), none);
        assert_eq!(rel::out_dir_binary(&out), Some(hex(b"built")));
        put(&chrome_bin.join(BUILD).join("chrome.dll"), b"packaged and signed");
        assert_eq!(
            rel::build_binary(&out, Some(&chrome_bin), BUILD, "win"),
            Ok(hex(b"packaged and signed"))
        );
        // Linux: the program the built .deb installs (the stripped copy that ships), else the out folder's chrome
        assert!(rel::build_binary(&out, None, BUILD, "linux").is_err());
        put(&out.join("chrome"), b"unstripped");
        assert_eq!(rel::build_binary(&out, None, BUILD, "linux"), Ok(hex(b"unstripped")));
        let files = the_deb();
        let shipped = files
            .iter()
            .find(|(n, _)| n == "opt/kuchisofts/thoron/thoron")
            .unwrap()
            .1
            .clone();
        put(
            &out.join(format!("thoron-browser_{BUILD}-1_amd64.deb")),
            &deb_with(&files, BUILD, &[], &[]),
        );
        assert_eq!(rel::build_binary(&out, None, BUILD, "linux"), Ok(hex(&shipped)));
        let without: Vec<(String, Vec<u8>)> = files.into_iter().filter(|(n, _)| !n.ends_with("/thoron")).collect();
        put(
            &out.join(format!("thoron-browser_{BUILD}-1_amd64.deb")),
            &deb_with(&without, BUILD, &[], &[]),
        );
        assert_eq!(
            rel::build_binary(&out, None, BUILD, "linux"),
            Err(format!(
                "thoron-browser_{BUILD}-1_amd64.deb holds no /opt/kuchisofts/thoron/thoron, so no evidence can be tied \
                 to this build"
            ))
        );
    }

    #[test]
    fn test_evidence_of_another_binary_is_refused_by_name() {
        let f = ReleaseFixture::new();
        let options = [
            ("--sandbox-evidence", "sandbox.txt"),
            ("--network-report", "network.json"),
            ("--update-check", "update-check.txt"),
            ("--installed-update-check", "installed-update-check.txt"),
            ("--soak", "soak.txt"),
            ("--bench", "bench.json"),
        ];
        // the build was made again after its evidence was taken: same number, another binary
        let built = f.out.join(rel::CHROME_BIN).join(BUILD).join("chrome.dll");
        let taken = f.binary();
        let (code, out, err) = f.prepare_with(&[], Prep::default(), |_| {
            let mut data = fs::read(&built).unwrap();
            data.extend(b"made again");
            fs::write(&built, data).unwrap();
        });
        assert_ne!(f.binary(), taken);
        assert_eq!(code, 1, "{out}{err}");
        for (option, file) in options {
            let line = format!(
                "release: evidence: {option} {file} was taken on another build (its binary_sha256 is not this \
                 build's): run it again on this build (on Windows, on the Chrome-bin copy that ships, not the out \
                 dir's)\n"
            );
            assert!(err.contains(&line), "{line} in {err}");
        }
        assert_eq!(out, "release: 6 problem(s); nothing was packaged\n");
        f.assert_nothing_packaged(None);
        // taken again on this build, it passes; the time of the binary says nothing
        set_written(&built, 3600);
        f.passes(&[]);
    }

    #[test]
    fn test_evidence_of_the_out_dir_s_unsigned_copy_says_so() {
        let f = ReleaseFixture::new();
        // the evidence ran <out>\thoron.exe, whose chrome.dll is the out dir's; the packaged copy is then signed
        let built = f.out.join(rel::CHROME_BIN).join(BUILD).join("chrome.dll");
        fs::copy(&built, f.out.join("chrome.dll")).unwrap();
        let (code, out, err) = f.prepare_with(&[], Prep::default(), |_| {
            let mut data = fs::read(&built).unwrap();
            data.extend(b"signed");
            fs::write(&built, data).unwrap();
        });
        assert_eq!(code, 1, "{out}{err}");
        for (option, file) in [("--soak", "soak.txt"), ("--bench", "bench.json")] {
            let line = format!(
                "release: evidence: {option} {file} ran the out dir's unsigned copy of the browser (its \
                 binary_sha256 is the out dir's chrome.dll, not the signed one that ships): run it again on \
                 <out>\\Chrome-bin\\thoron.exe\n"
            );
            assert!(err.contains(&line), "{line} in {err}");
        }
        assert!(!err.contains("another build"), "{err}");
        assert_eq!(out, "release: 6 problem(s); nothing was packaged\n");
        f.assert_nothing_packaged(None);
    }

    #[test]
    fn test_one_report_without_a_binary_is_refused_alone() {
        let f = ReleaseFixture::new();
        let old = f.root().join("soak-of-an-older-tool.txt");
        fs::write(&old, SOAK_REPORT).unwrap();
        let (code, out, err) = f.prepare_with(
            &argv!["--soak", old],
            Prep {
                without: vec!["--soak"],
                ..Prep::default()
            },
            |_| {},
        );
        assert_eq!(code, 1, "{out}{err}");
        assert!(
            err.contains(
                "release: evidence: --soak soak-of-an-older-tool.txt names no binary_sha256 of the browser binary it \
                 ran (a tool older than ROADMAP Q.16, or one that could not read the binary): run it again on this \
                 build\n"
            ),
            "{err}"
        );
        assert_eq!(out, "release: 1 problem(s); nothing was packaged\n");
        f.assert_nothing_packaged(None);
        // with the build's binary it passes
        fs::write(&old, stamped(SOAK_REPORT, &f.binary())).unwrap();
        let (code, out, err) = f.prepare_with(
            &argv!["--soak", old],
            Prep {
                without: vec!["--soak"],
                ..Prep::default()
            },
            |_| {},
        );
        assert_eq!(code, 0, "{out}{err}");
    }

    #[test]
    fn test_a_build_whose_binary_cannot_be_read_holds_no_evidence() {
        let f = ReleaseFixture::new();
        let (code, _, err) = f.prepare_with(&[], Prep::default(), |_| {
            fs::remove_file(f.out.join(rel::CHROME_BIN).join(BUILD).join("chrome.dll")).unwrap();
        });
        assert_eq!(code, 1);
        assert!(
            err.contains(
                "release: evidence: the build's browser binary (158.0.8127.3000/chrome.dll of the browser folder) \
                 cannot be read, so no evidence can be tied to this build\n"
            ),
            "{err}"
        );
    }
}

/// A PE program whose version resource names `version` (VS_VERSIONINFO with its fixed part), as a build writes it.
pub fn with_version(version: &str) -> Vec<u8> {
    let mut data = make_pe(0x8664, &[], &[]);
    data.resize(data.len().next_multiple_of(4), 0);
    data.extend(version_block(version));
    data
}

/// The version resource of a program of `version`: VS_VERSIONINFO, its key and its fixed part.
pub fn version_block(version: &str) -> Vec<u8> {
    let numbers: Vec<u32> = version.split('.').map(|n| n.parse().unwrap()).collect();
    let mut block = Vec::new();
    for word in [0x5Cu16, 52, 0] {
        block.extend(word.to_le_bytes());
    }
    block.extend("VS_VERSION_INFO\0".encode_utf16().flat_map(u16::to_le_bytes));
    block.extend([0, 0]); // to the next 32-bit boundary
    for dword in [
        0xFEEF_04BDu32,
        0x0001_0000,
        (numbers[0] << 16) | numbers[1],
        (numbers[2] << 16) | numbers[3],
        (numbers[0] << 16) | numbers[1],
        (numbers[2] << 16) | numbers[3],
    ] {
        block.extend(dword.to_le_bytes());
    }
    block.extend([0u8; 28]);
    block
}

/// ROADMAP Q.16: ThoronSetup.exe, built beside the browser, holds the version of chrome/VERSION.
mod setup_version_tests {
    use super::*;

    #[test]
    fn test_the_file_version_is_read_from_the_version_resource() {
        assert_eq!(
            crate::pe_check::file_version(&with_version("158.0.8127.3000")),
            Some("158.0.8127.3000".to_string())
        );
        // a structure that is not on a 32-bit boundary in the file
        let mut shifted = vec![0u8; 2];
        shifted.extend(&with_version("1.2.3.4")[make_pe(0x8664, &[], &[]).len().next_multiple_of(4)..]);
        assert_eq!(crate::pe_check::file_version(&shifted), Some("1.2.3.4".to_string()));
        // a key that no fixed part follows is passed over; a program without one has none
        let mut decoy: Vec<u8> = "VS_VERSION_INFO\0".encode_utf16().flat_map(u16::to_le_bytes).collect();
        decoy.extend([0u8; 64]);
        decoy.extend(with_version("5.6.7.8"));
        assert_eq!(crate::pe_check::file_version(&decoy), Some("5.6.7.8".to_string()));
        assert_eq!(crate::pe_check::file_version(&make_pe(0x8664, &[], &[])), None);
        assert_eq!(crate::pe_check::file_version(b"VS"), None);
    }

    #[test]
    fn test_a_program_without_a_version_resource_holds_its_version_as_text() {
        // ThoronSetup.exe is built on //base/version_info and has no version resource: the version of
        // chrome/VERSION is a string in it, as in each one built so far
        let held = [make_pe(0x8664, &[], &[]), b"\0https://x\x00160.0.8195.1901\0".to_vec()].concat();
        assert_eq!(crate::pe_check::file_version(&held), None);
        assert_eq!(crate::pe_check::text_versions(&held), ["160.0.8195.1901"]);
        // each once, in their order; a part of a longer number, an address or a short version is none
        let text =
            b"x 159.0.8154.3405 127.0.0.1 1.2.3.4 9160.0.8195.1901 160.0.8195.1901.5 159.0.8154.3405 158.0.8127.6503";
        assert_eq!(
            crate::pe_check::text_versions(text),
            ["159.0.8154.3405", "158.0.8127.6503"]
        );
    }

    #[test]
    fn test_a_setup_program_of_another_version_is_refused() {
        let tmp = Temp::new("setup-version");
        let setup = tmp.join("ThoronSetup.exe");
        assert_eq!(
            rel::setup_version_problems(&setup, BUILD),
            ["ThoronSetup.exe could not be read (FileNotFoundError)"]
        );
        put(&setup, &with_version(BUILD));
        assert_eq!(rel::setup_version_problems(&setup, BUILD), Vec::<String>::new());
        put(&setup, &with_version("158.0.8127.2900"));
        assert_eq!(
            rel::setup_version_problems(&setup, BUILD),
            [format!(
                "ThoronSetup.exe is version 158.0.8127.2900, not {BUILD} of chrome/VERSION: build it again in this \
                 out dir (or give --without-setup)"
            )]
        );
        put(&setup, &make_pe(0x8664, &[], &[]));
        assert_eq!(
            rel::setup_version_problems(&setup, BUILD),
            [format!(
                "ThoronSetup.exe holds no version, so it cannot be shown to be {BUILD} of chrome/VERSION"
            )]
        );
        // without a version resource: the version it holds as text, as ThoronSetup.exe is built
        let text = |versions: &str| [make_pe(0x8664, &[], &[]), versions.as_bytes().to_vec()].concat();
        put(&setup, &text(&format!("\0{BUILD}\0")));
        assert_eq!(rel::setup_version_problems(&setup, BUILD), Vec::<String>::new());
        put(&setup, &text("\x00158.0.8127.2900\0"));
        assert_eq!(
            rel::setup_version_problems(&setup, BUILD),
            [format!(
                "ThoronSetup.exe is version 158.0.8127.2900, not {BUILD} of chrome/VERSION: build it again in this \
                 out dir (or give --without-setup)"
            )]
        );
        put(&setup, &text(&format!("\0{BUILD}\x00158.0.8127.2900\0")));
        assert_eq!(
            rel::setup_version_problems(&setup, BUILD),
            [format!(
                "ThoronSetup.exe is version {BUILD} and 158.0.8127.2900, not {BUILD} of chrome/VERSION: build it \
                 again in this out dir (or give --without-setup)"
            )]
        );
    }

    #[test]
    fn test_prepare_refuses_a_setup_program_of_the_version_before() {
        let f = ReleaseFixture::new();
        let setup = f.out.join(rel::SETUP);
        put(&setup, &with_version("158.0.8127.2900"));
        f.refused(
            &format!(
                "programs: ThoronSetup.exe is version 158.0.8127.2900, not {BUILD} of chrome/VERSION: build it again \
                 in this out dir (or give --without-setup)"
            ),
            &[],
        );
        // a variant without it does not look at it
        f.passes(&argv!["--without-setup"]);
        put(&setup, &with_version(BUILD));
        f.passes(&[]);
    }
}

/// The programs of the portable package are build targets of their own, which hold no version: their time says
/// they were built after the version was raised.
mod build_time_tests {
    use super::*;

    /// A file with that time, in seconds from now.
    fn file(folder: &Path, name: &str, seconds: i64) -> PathBuf {
        let path = folder.join(name);
        fs::write(&path, b"x").unwrap();
        set_written(&path, seconds);
        path
    }

    /// The fixture's programs, each made that many seconds from now.
    fn built(f: &ReleaseFixture, times: &[(&str, i64)]) {
        for (name, seconds) in times {
            set_written(&f.out.join(name), *seconds);
        }
    }

    #[test]
    fn test_a_launcher_or_an_updater_built_before_the_version_was_raised_is_refused() {
        let tmp = Temp::new("build-times");
        fs::create_dir_all(tmp.join("src/chrome")).unwrap();
        let src = tmp.join("src");
        file(&src.join("chrome"), "VERSION", -600);
        let (stale, fresh) = (
            file(tmp.path(), "thoron_launcher.exe", -660),
            file(tmp.path(), "thoron_update.exe", -540),
        );
        assert_eq!(
            rel::stale_program_problems(
                &src,
                &[&stale, &fresh, &tmp.join("missing.exe")],
                rel::WINDOWS_OWN_TARGETS
            ),
            [
                "thoron_launcher.exe was built before the version was raised (chrome/VERSION is newer): delete the built one \
              from the out dir, then build thoron_launcher and thoron_update_cli (a build that finds nothing \
              changed leaves the old file), and take the reports again with them"
            ]
        );
        // through prepare: the fixture's version was raised an hour before its programs were built
        let f = ReleaseFixture::new();
        for name in ["thoron_launcher.exe", "thoron_update.exe"] {
            built(&f, &[(name, -7200)]);
            f.refused(
                &format!(
                    "programs: {name} was built before the version was raised (chrome/VERSION is newer): delete the built one \
                     from the out dir, then build thoron_launcher and thoron_update_cli (a build that finds \
                     nothing changed leaves the old file), and take the reports again with them"
                ),
                &[],
            );
            built(&f, &[(name, -60)]);
        }
        // the ones that are named are the ones that are packaged
        let elsewhere = f.root().join("signed");
        fs::create_dir(&elsewhere).unwrap();
        for name in ["thoron_launcher.exe", "thoron_update.exe"] {
            fs::copy(f.out.join(name), elsewhere.join(name)).unwrap();
        }
        built(&f, &[("thoron_launcher.exe", -7200), ("thoron_update.exe", -7200)]);
        let named = argv![
            "--launcher",
            elsewhere.join("thoron_launcher.exe"),
            "--updater",
            elsewhere.join("thoron_update.exe")
        ];
        f.passes(&named);
        // and a named copy that was made after the evidence (a signed copy) is not the time of the build: only
        // the out folder's own programs are
        for name in ["thoron_launcher.exe", "thoron_update.exe"] {
            set_written(&elsewhere.join(name), 3600);
        }
        f.passes(&named);
    }
}

mod credits_tests {
    use super::*;

    #[test]
    fn test_current_files_have_no_problem() {
        let f = ReleaseFixture::new();
        assert_eq!(rel::credits_problems(&f.repo, &people()).unwrap(), Vec::<String>::new());
        let credits_file = f.repo.join("CREDITS.md");
        let windows = read(&credits_file).replace('\n', "\r\n"); // a Windows checkout
        fs::write(&credits_file, windows).unwrap();
        assert_eq!(rel::credits_problems(&f.repo, &people()).unwrap(), Vec::<String>::new());
    }

    #[test]
    fn test_a_contributor_list_that_is_out_of_date_stops_the_release_and_is_not_rewritten() {
        let f = ReleaseFixture::new();
        let before = fs::read(f.repo.join("CREDITS.md")).unwrap();
        let mut one_more = people();
        one_more[0].set("contributions", pyjson::Value::int(4906));
        let mut newcomer = people();
        newcomer.push(pyjson::loads(r#"{"type": "User", "login": "newcomer", "contributions": 2}"#).unwrap());
        let gone = people()[..2].to_vec();
        for (name, list) in [
            ("one more commit", one_more),
            ("a new contributor", newcomer),
            ("one gone", gone),
        ] {
            *f.people.borrow_mut() = Ok(list);
            let (code, out, err) = f.prepare(&[]);
            assert_eq!(code, 1, "{name}: {out}{err}");
            assert!(err.contains(
                "release: credits: CREDITS.md: the list of upstream contributors is out of date: run thoron-credits \
                 and commit the result"
            ));
            f.assert_nothing_packaged(None);
            assert_eq!(fs::read(f.repo.join("CREDITS.md")).unwrap(), before);
        }
        assert_eq!(*f.fetches.borrow(), ["Alex313031/thorium"; 3]);
    }

    #[test]
    fn test_no_email_is_read_into_the_list() {
        let made = thoron_credits::render_contributors(&people())
            .unwrap()
            .to_string_lossy();
        assert!(made.contains("- Someone Else (1 commit)"));
        assert!(!made.contains("@example.com"));
    }

    #[test]
    fn test_a_saved_list_keeps_python_s_values() {
        // json.loads' values reach render_contributors as they are: an int past 2**64 stays exact
        let f = ReleaseFixture::new();
        let saved = f.root().join("contributors.json");
        let huge = r#"[{"type": "User", "login": "a", "contributions": 123456789012345678901234567890}]"#;
        fs::write(&saved, huge).unwrap();
        let people = rel::read_contributors(&saved).unwrap();
        let made = thoron_credits::render_contributors(&people).unwrap().to_string_lossy();
        assert_eq!(
            made,
            "- [@a](https://github.com/a) (123456789012345678901234567890 commits)\n"
        );
    }

    #[test]
    fn test_a_saved_list_is_used_instead_of_asking_github() {
        let f = ReleaseFixture::new();
        let saved = f.root().join("contributors.json");
        fs::write(
            &saved,
            pyjson::dumps(&pyjson::Value::List(people()), pyjson::Style::default()),
        )
        .unwrap();
        f.passes(&argv!["--contributors", saved]);
        assert!(f.fetches.borrow().is_empty());
        fs::write(
            &saved,
            pyjson::dumps(&pyjson::Value::List(people()[..2].to_vec()), pyjson::Style::default()),
        )
        .unwrap();
        f.refused(
            "credits: CREDITS.md: the list of upstream contributors is out of date",
            &argv!["--contributors", saved],
        );
        for (content, says) in [
            ("{}", "contributors.json is not a list of contributors"),
            ("[", "contributors.json is not JSON"),
        ] {
            fs::write(&saved, content).unwrap();
            let (code, _, err) = f.prepare(&argv!["--contributors", saved]);
            assert_eq!(code, 2);
            assert!(err.contains(says), "{err}");
        }
        assert!(f.fetches.borrow().is_empty());
        f.assert_nothing_packaged(None);
    }

    #[test]
    fn test_when_github_cannot_be_asked_prepare_says_how_to_go_on() {
        let f = ReleaseFixture::new();
        *f.people.borrow_mut() = Err("FileNotFoundError".into());
        let (code, _, err) = f.prepare(&[]);
        assert_eq!(code, 2);
        assert!(err.contains(
            "the contributors of Alex313031/thorium could not be read from GitHub with gh (FileNotFoundError); \
             --contributors takes a saved list instead"
        ));
        f.assert_nothing_packaged(None);
    }

    #[test]
    fn test_credits_without_the_markers_are_a_problem() {
        let f = ReleaseFixture::new();
        f.repo_file("CREDITS.md", "# Credits\n\nThorium, ungoogled-chromium and Bromite.\n");
        assert_eq!(
            rel::credits_problems(&f.repo, &people()).unwrap(),
            ["CREDITS.md: markers <!-- contributors:start --> ... <!-- contributors:end --> not found"]
        );
    }

    #[test]
    fn test_every_origin_and_licence_of_the_patch_inventory_is_credited_and_named() {
        let f = ReleaseFixture::new();
        let mut rows = thoron_legal::licenses::read_table(&inventory());
        rows.push(row(
            "c.patch",
            "Thorium (Alex313031, gz83); idea from Iridium",
            "MIT",
            "z",
        ));
        f.repo_file("docs/legal/PATCH_LICENSES.md", &render_table(&rows));
        assert_eq!(
            rel::credits_problems(&f.repo, &people()).unwrap(),
            [
                "CREDITS.md does not credit Iridium, an origin in docs/legal/PATCH_LICENSES.md",
                "NOTICE does not name the licence MIT, which docs/legal/PATCH_LICENSES.md lists"
            ]
        );
        f.refused(
            "credits: CREDITS.md does not credit Iridium, an origin in docs/legal/PATCH_LICENSES.md",
            &[],
        );
        f.repo_file("CREDITS.md", &format!("{}\nIridium.\n", credits()));
        f.repo_file("NOTICE", "Licences: BSD-3-Clause, GPL-3.0 and MIT.\n");
        assert_eq!(rel::credits_problems(&f.repo, &people()).unwrap(), Vec::<String>::new());
    }

    #[test]
    fn test_the_audit_summary_is_read_for_the_notes() {
        let f = ReleaseFixture::new();
        let audit = changelog::audit_lines(&f.repo).unwrap();
        assert_eq!(
            audit,
            (
                Some("UPSTREAM_AUDIT_M158.md".to_string()),
                vec![
                    "Every upstream change was read.".to_string(),
                    "Nothing hidden came in.".to_string()
                ]
            )
        );
        // the commits of the repository do not matter here
        let release = changelog::Release {
            version: BUILD.into(),
            chromium_old: "156.0.8078.80".into(),
            chromium_new: "158.0.8127.30".into(),
            repo: f.repo.clone(),
            since: "v0.1.1".into(),
            audit: Some((audit.0.unwrap(), audit.1)),
            ..changelog::Release::default()
        };
        let notes = changelog::render_with(&release, &|_: &Path, _: &str| Ok(Vec::new())).unwrap();
        assert!(notes.contains("## Upstream audit"));
        assert!(notes.contains("- Nothing hidden came in."));
        fs::remove_file(f.repo.join("docs/security/UPSTREAM_AUDIT_M158.md")).unwrap();
        assert_eq!(changelog::audit_lines(&f.repo).unwrap(), (None, Vec::new()));
    }

    #[test]
    fn test_an_injected_regression_blocks_a_dry_run_release_until_it_is_explained() {
        let f = ReleaseFixture::new();
        let slower = slower_bench();
        let found = rel::performance_problems(&f.repo, None, Some(THORON), crate::perf_gate::System::Windows).unwrap();
        assert_eq!(found.len(), 1);
        assert!(found[0].contains("no benchmark"));
        let bench = f.root().join("slower.json");
        fs::write(&bench, slower).unwrap();
        let found =
            rel::performance_problems(&f.repo, Some(&bench), Some(THORON), crate::perf_gate::System::Windows).unwrap();
        assert_eq!(found.len(), 1);
        assert!(found[0].contains("startup_ms rose 20.0 %"), "{found:?}");
        f.repo_file(
            "docs/perf/EXPLAINED.md",
            &format!("# Explained\n\n- {THORON} startup_ms: the lists load at start; 80 ms, accepted.\n"),
        );
        assert_eq!(
            rel::performance_problems(&f.repo, Some(&bench), Some(THORON), crate::perf_gate::System::Windows).unwrap(),
            Vec::<String>::new()
        );
    }

    #[test]
    fn test_a_linux_build_is_compared_with_the_linux_baseline_and_explained_as_linux() {
        use crate::perf_gate::System;
        let f = ReleaseFixture::new();
        let bench = f.root().join("linux.json");
        fs::write(&bench, BENCH).unwrap();
        let problems = |system: System| rel::performance_problems(&f.repo, Some(&bench), Some(THORON), system).unwrap();
        // no Linux build was measured yet: the Windows baseline is not what a Linux build is compared with
        let found = problems(System::Linux);
        assert_eq!(found.len(), 1, "{found:?}");
        assert!(
            found[0].starts_with(
                "docs/perf/baseline-linux.json is not there: no Linux build has a baseline yet. Keep the first Linux \
                 build's benchmark (thoron-qa bench --series 3, measured on Linux) under that name"
            ),
            "{found:?}"
        );
        // the first Linux build's benchmark is kept as the baseline: it is compared with itself
        f.repo_file("docs/perf/baseline-linux.json", BENCH);
        assert_eq!(problems(System::Linux), Vec::<String>::new());
        // a slower Linux build is held under its own name, which a line written for Windows does not explain
        let slower = slower_bench();
        fs::write(&bench, slower).unwrap();
        let explained = |measure: &str| {
            f.repo_file(
                "docs/perf/EXPLAINED.md",
                &format!("# Explained\n\n- {THORON} {measure}: the lists load at start; 80 ms, accepted.\n"),
            );
        };
        explained("startup_ms");
        let found = problems(System::Linux);
        assert_eq!(found.len(), 1, "{found:?}");
        assert!(found[0].contains("linux_startup_ms rose 20.0 %"), "{found:?}");
        assert_eq!(problems(System::Windows), Vec::<String>::new());
        explained("linux_startup_ms");
        assert_eq!(problems(System::Linux), Vec::<String>::new());
        // and the line written for Linux does not explain the Windows build
        let found = problems(System::Windows);
        assert_eq!(found.len(), 1, "{found:?}");
        assert!(found[0].starts_with("startup_ms rose 20.0 %"), "{found:?}");
        // a Linux baseline that cannot be read is said by its name
        f.repo_file("docs/perf/baseline-linux.json", "{");
        assert_eq!(
            problems(System::Linux),
            ["the benchmark or docs/perf/baseline-linux.json could not be read (JSONDecodeError)"]
        );
    }

    /// The baselines the repository keeps, read as the gate reads them: a weak one fails here, not on the day of a
    /// release.
    #[test]
    fn test_the_repository_s_own_baselines_can_judge_every_measure() {
        use crate::perf_gate::{self, System};
        let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        for system in [System::Windows, System::Linux] {
            let kept = system.baseline();
            let file = repo.join(kept);
            // the one of the Linux builds is kept from the first Linux release on
            if system == System::Linux && !file.exists() {
                continue;
            }
            let text = fs::read_to_string(&file).unwrap_or_else(|e| panic!("{kept}: {e}"));
            let baseline = thoron_common::pyjson::loads(&text).unwrap_or_else(|_| panic!("{kept} is not JSON"));
            assert_eq!(perf_gate::baseline_problems(&baseline, kept), Ok(Vec::new()), "{kept}");
        }
    }

    #[test]
    fn test_a_baseline_that_cannot_judge_a_measure_stops_a_release() {
        use crate::perf_gate::System;
        let f = ReleaseFixture::new();
        let bench = f.root().join("bench.json");
        fs::write(&bench, BENCH).unwrap();
        for system in [System::Windows, System::Linux] {
            let kept = system.baseline();
            let problems = || rel::performance_problems(&f.repo, Some(&bench), Some(THORON), system).unwrap();
            f.repo_file(kept, BENCH);
            assert_eq!(problems(), Vec::<String>::new(), "{kept}");
            // a measure the baseline does not hold is never compared: every build would pass for it
            let without = BENCH.replace(
                ", \"idle_cpu_pct\": {\"median\": 0.4, \"spread_pct\": 20.0, \"series_spread_pct\": 20.0}",
                "",
            );
            assert_ne!(without, BENCH);
            f.repo_file(kept, &without);
            assert_eq!(
                problems(),
                [format!(
                    "{kept} does not hold idle_cpu_pct: a measure the baseline does not hold is never compared. Keep \
                     a whole result of thoron-qa bench --series 3 as the baseline"
                )]
            );
            // and the spread of single runs would hide a regression as noise
            let single = BENCH.replace(", \"series_spread_pct\": 1.0", "");
            assert_ne!(single, BENCH);
            f.repo_file(kept, &single);
            assert_eq!(
                problems(),
                [format!(
                    "{kept} holds startup_ms, memory_1_tab_mb, memory_20_tabs_mb in single runs: the spread of single \
                     runs hides a regression as noise. Keep a result of thoron-qa bench --series 3 as the baseline"
                )]
            );
            // both are said before what was compared with such a baseline
            f.repo_file(
                kept,
                &single.replace(
                    "\"startup_ms\": {\"median\": 400.0,",
                    "\"startup_ms\": {\"median\": 300.0,",
                ),
            );
            let found = problems();
            assert_eq!(found.len(), 2, "{found:?}");
            assert!(found[0].starts_with(&format!("{kept} holds startup_ms,")), "{found:?}");
            assert!(found[1].contains("startup_ms rose 33.3 %"), "{found:?}");
        }
    }

    #[test]
    fn test_a_patch_without_a_licence_stops_a_release() {
        let f = ReleaseFixture::new();
        assert_eq!(rel::licence_record_problems(&f.repo), Vec::<String>::new());
        let mut rows = thoron_legal::licenses::read_table(&inventory());
        rows.push(row("c.patch", "Someone", thoron_legal::licenses::NOT_STATED, "z"));
        f.repo_file("docs/legal/PATCH_LICENSES.md", &render_table(&rows));
        let found = rel::licence_record_problems(&f.repo);
        assert!(!found.is_empty());
        assert!(found.iter().any(|p| p.contains("c.patch")), "{found:?}");
    }

    #[test]
    fn test_licence_records_that_cannot_be_read_stop_a_release() {
        let f = ReleaseFixture::new();
        fs::remove_file(f.repo.join("tools/legal/patch_origins.tsv")).unwrap();
        assert_eq!(
            rel::licence_record_problems(&f.repo),
            ["tools/legal/patch_origins.tsv is not in the repository"]
        );
    }

    #[test]
    fn test_missing_files_are_problems() {
        let f = ReleaseFixture::new();
        for name in ["CREDITS.md", "NOTICE", "docs/legal/PATCH_LICENSES.md"] {
            fs::remove_file(f.repo.join(name)).unwrap();
        }
        assert_eq!(
            rel::credits_problems(&f.repo, &people()).unwrap(),
            [
                "CREDITS.md is not in the repository",
                "NOTICE is not in the repository",
                "docs/legal/PATCH_LICENSES.md is not in the repository"
            ]
        );
        f.repo_file("docs/legal/PATCH_LICENSES.md", "# Patch licence inventory\n");
        assert!(rel::credits_problems(&f.repo, &people())
            .unwrap()
            .contains(&"docs/legal/PATCH_LICENSES.md lists no patch".to_string()));
    }
}

/// D.10, D.4: the notes' changes are the lines of the short changelog, and a release has some.
mod changelog_step_tests {
    use super::*;

    fn notes(f: &ReleaseFixture) -> String {
        read(&f.dist.join("NOTES.md"))
    }

    #[test]
    fn test_what_waits_under_unreleased_becomes_the_notes() {
        let f = ReleaseFixture::new();
        let (code, out, err) = f.prepare(&[]);
        assert_eq!(code, 0, "{out}{err}");
        assert!(out.contains("release: the notes list the changes under [Unreleased] of CHANGELOG.md"));
        assert!(notes(&f).contains(
            "## Thoron changes\n\n### Added\n\n- **Updates:** Thoron updates itself from inside.\n- **Portable:** a \
             package that runs without installing.\n\n### Fixed\n\n- **Tabs:** tab groups are kept.\n\n## Upstream \
             Thorium"
        ));
        assert!(notes(&f)
            .starts_with("# Thoron 0.1.2\n\nThoron 0.1.2 (build 158.0.8127.3000) is based on Chromium 158.0.8127.30"));
    }

    #[test]
    fn test_the_section_of_the_version_is_taken_when_there_is_one() {
        let f = ReleaseFixture::new();
        f.repo_file(
            "CHANGELOG.md",
            "# Changelog\n\n## [Unreleased]\n\n### Added\n\n- **Later:** not yet.\n\n## [0.1.2] - 2026-12-01\n\n\
             Built on Chromium 158.0.8127.30.\n\n### Security\n\n- **Updates:** the manifest is signed.\n\n## [0.1.1] - \
             2026-11-20\n\n### Added\n\n- **First:** the first release.\n",
        );
        let (code, out, err) = f.prepare(&[]);
        assert_eq!(code, 0, "{out}{err}");
        assert!(out.contains("the notes list the changes under [0.1.2] of CHANGELOG.md"));
        assert!(notes(&f)
            .contains("## Thoron changes\n\n### Security\n\n- **Updates:** the manifest is signed.\n\n## Upstream"));
        for other in ["not yet", "the first release"] {
            assert!(!notes(&f).contains(other));
        }
    }

    #[test]
    fn test_a_release_without_a_line_in_the_changelog_is_refused() {
        let f = ReleaseFixture::new();
        for (name, text, says) in [
            (
                "nothing waits",
                "# Changelog\n\n## [Unreleased]\n\n## [0.1.1] - 2026-11-20\n\n### Added\n\n- x\n",
                "changelog: the changelog lists no change under [Unreleased]",
            ),
            (
                "headings only",
                "# Changelog\n\n## [Unreleased]\n\n### Added\n\n### Fixed\n",
                "changelog: the changelog lists no change under [Unreleased]",
            ),
            (
                "its own section is empty",
                "# Changelog\n\n## [Unreleased]\n\n### Added\n\n- x\n\n## [0.1.2] - 2026-12-01\n",
                "changelog: the changelog lists no change under [0.1.2]",
            ),
            (
                "no section to take",
                "# Changelog\n\n## [0.1.1] - 2026-11-20\n\n### Added\n\n- x\n",
                "changelog: the changelog has no [Unreleased] section",
            ),
        ] {
            f.repo_file("CHANGELOG.md", text);
            let (code, out, err) = f.prepare(&[]);
            assert_eq!(code, 1, "{name}: {out}{err}");
            assert!(err.contains(&format!("release: {says}")), "{name}: {err}");
            f.assert_nothing_packaged(None);
        }
        fs::remove_file(f.repo.join("CHANGELOG.md")).unwrap();
        f.refused("changelog: CHANGELOG.md is not in the repository", &[]);
    }

    #[test]
    fn test_a_changelog_that_is_not_in_its_short_form_is_refused() {
        let f = ReleaseFixture::new();
        for (name, text, says) in [
            (
                "a paragraph for a change",
                format!("{CHANGELOG}\nThis one took a while to get right.\n"),
                "line 17: not a change (`- text`, one line per change) and not a section heading",
            ),
            (
                "a section of its own",
                CHANGELOG.replace("### Fixed", "### Bug fixes"),
                "line 13: `### Bug fixes`: the sections are Added, Changed, Fixed, Removed, Security",
            ),
            (
                "a change under no section",
                CHANGELOG.replace("### Added\n\n", ""),
                "line 7: a change outside Added, Changed, Fixed, Removed, Security",
            ),
            (
                "a list inside a change",
                CHANGELOG.replace("  installing.", "  - installing."),
                "line 11: not a change (`- text`, one line per change) and not a section heading",
            ),
        ] {
            f.repo_file("CHANGELOG.md", &text);
            let (code, out, err) = f.prepare(&[]);
            assert_eq!(code, 1, "{name}: {out}{err}");
            let wanted = format!("release: changelog: the changelog is not in its short form: {says}");
            assert!(err.contains(&wanted), "{name}: {err}");
            f.assert_nothing_packaged(None);
        }
    }
}

/// D.9: the wiki pages are linted and name the version; publishing them is never done from here.
mod wiki_step_tests {
    use super::*;

    fn wiki_problems(f: &ReleaseFixture) -> Vec<String> {
        rel::wiki_problems(&f.repo, Some(THORON), &f.repo.join("no-such-list")).unwrap()
    }

    #[test]
    fn test_the_wiki_of_the_tree_has_no_problem() {
        let f = ReleaseFixture::new();
        assert_eq!(wiki_problems(&f), Vec::<String>::new());
    }

    #[test]
    fn test_pages_that_fail_the_linter_stop_the_release() {
        let f = ReleaseFixture::new();
        let dash = '\u{2014}';
        for (name, page, text, says) in [
            (
                "a link to no page",
                "Home.md",
                "# Thoron\n\n[Install](Install)\n".to_string(),
                "wiki: docs/wiki/Home.md:3: no wiki page -> Install",
            ),
            (
                "a link to no heading",
                "Home.md",
                "# Thoron\n\n[Versions](Versions#history)\n".to_string(),
                "wiki: docs/wiki/Home.md:3: broken anchor -> Versions#history",
            ),
            (
                "a long dash",
                "Home.md",
                format!("# Thoron\n\nFast {dash} and private.\n"),
                "wiki: docs/wiki/Home.md:3: long dash, use '-' (house style)",
            ),
            (
                "a path of one PC",
                "Install.md",
                "# Install\n\nUnpack it to C:\\Users\\someone\\Thoron.\n".to_string(), // privacy-check: allow
                "wiki: docs/wiki/Install.md:3: private data (user directory path)",
            ),
        ] {
            let path = f.repo.join("docs/wiki").join(page);
            let before = fs::read(&path).ok();
            f.repo_file(&format!("docs/wiki/{page}"), &text);
            let (code, out, err) = f.prepare(&[]);
            assert_eq!(code, 1, "{name}: {out}{err}");
            assert!(err.contains(&format!("release: {says}")), "{name}: {err}");
            f.assert_nothing_packaged(None);
            match before {
                None => fs::remove_file(&path).unwrap(),
                Some(data) => fs::write(&path, data).unwrap(),
            }
        }
    }

    #[test]
    fn test_a_wiki_without_its_home_page_or_its_folder_stops_the_release() {
        let f = ReleaseFixture::new();
        fs::remove_file(f.repo.join("docs/wiki/Home.md")).unwrap();
        f.refused("wiki: docs/wiki: no Home.md; a wiki needs its home page", &[]);
        fs::remove_dir_all(f.repo.join("docs/wiki")).unwrap();
        f.refused("wiki: docs/wiki is not in the repository", &[]);
    }

    #[test]
    fn test_the_wiki_names_the_version_being_released() {
        let f = ReleaseFixture::new();
        for text in [
            "# Versions\n\nThe newest version is **0.1.1**.\n",
            "# Versions\n\nNow 0.1.20 and 10.1.2.\n",
        ] {
            f.repo_file("docs/wiki/Versions.md", text);
            f.refused(
                "wiki: docs/wiki/Versions.md does not name Thoron 0.1.2: the wiki is updated with every release",
                &[],
            );
        }
        f.repo_file("docs/wiki/Versions.md", "# Versions\n\nThe newest version is 0.1.2.\n");
        assert_eq!(wiki_problems(&f), Vec::<String>::new());
        fs::remove_file(f.repo.join("docs/wiki/Versions.md")).unwrap();
        f.repo_file("docs/wiki/Home.md", "# Thoron\n");
        f.refused("wiki: docs/wiki/Versions.md does not name Thoron 0.1.2", &[]);
    }

    #[test]
    fn test_the_commands_that_publish_the_wiki_are_printed_and_never_run() {
        let f = ReleaseFixture::new();
        assert_eq!(
            rel::wiki_commands(GH_REPO),
            [
                "thoron-docs publish-wiki --repo KuchiSofts/thoron --dry-run",
                "thoron-docs publish-wiki --repo KuchiSofts/thoron"
            ]
        );
        assert_eq!(f.prepare(&f.with_manifest(&[])).0, 0);
        f.minisign_stand_in(None);
        let calls: Calls = RefCell::new(Vec::new());
        let (code, out, _) = f.publish(&calls);
        assert_eq!(code, 0);
        let firsts: Vec<Vec<String>> = calls.borrow().iter().map(|c| c[..3].to_vec()).collect();
        assert_eq!(firsts, [argv!["gh", "release", "create"]]);
        for command in rel::wiki_commands(GH_REPO) {
            assert!(out.contains(&format!("    {command}\n")));
        }
    }
}

mod checksum_tests {
    use super::*;

    #[test]
    fn test_the_folder_must_be_what_sha256sums_lists() {
        let f = ReleaseFixture::new();
        let dist = f.dist.clone();
        f.assemble(&dist, BUILD, VARIANT).unwrap();
        assert_eq!(rel::checksum_problems(&dist).unwrap(), Vec::<String>::new());
        // what a finished folder holds besides
        for name in rel::UNLISTED {
            if name != "SHA256SUMS" {
                fs::write(dist.join(name), b"x").unwrap();
            }
        }
        assert_eq!(rel::checksum_problems(&dist).unwrap(), Vec::<String>::new());
        fs::write(dist.join("release.key"), b"x").unwrap(); // and what it must never hold
        assert_eq!(
            rel::checksum_problems(&dist).unwrap(),
            ["release.key is not in SHA256SUMS; only what prepare wrote belongs in the folder"]
        );
        fs::remove_file(dist.join("release.key")).unwrap();
        let sums = dist.join("SHA256SUMS");
        let good = read(&sums);
        fs::write(&sums, format!("{good}{}  ../outside.exe\n", "0".repeat(64))).unwrap();
        assert_eq!(
            rel::checksum_problems(&dist).unwrap(),
            ["SHA256SUMS has a line that is not `<sha256>  <file name>`"]
        );
        fs::write(&sums, format!("{good}{}  gone.exe\n", "0".repeat(64))).unwrap();
        assert_eq!(
            rel::checksum_problems(&dist).unwrap(),
            ["gone.exe is in SHA256SUMS and not in the folder"]
        );
    }
}

/// ROADMAP P4.1: the release's delta packages, their place in the manifest and their sizes in the notes.
mod delta_release_tests {
    use super::*;

    fn report(
        from: &str,
        delta_bytes: u64,
        same: usize,
        patch: usize,
        whole: usize,
        installed: bool,
    ) -> rel::DeltaReport {
        rel::DeltaReport {
            from: from.into(),
            delta_bytes,
            same,
            patch,
            whole,
            installed,
        }
    }

    #[test]
    fn test_names_and_the_sizes_section() {
        assert_eq!(
            rel::delta_name("158.0.8127.3000", "158.0.8127.3010", "win-x64-avx2"),
            "thoron-158.0.8127.3000-to-158.0.8127.3010-win-x64-avx2-portable.delta"
        );
        assert_eq!(rel::update_sizes(&[], 100, 0), "");
        let text = rel::update_sizes(
            &[report("158.0.8127.3000", 8 * 1024 * 1024, 233, 29, 0, false)],
            220 * 1024 * 1024,
            0,
        );
        assert!(text.contains("## Update sizes"));
        assert!(text.contains(
            "- From 158.0.8127.3000: 8.0 MiB, 3.6 % of the whole package (233 files the same, 29 patched, 0 whole)."
        ));
        assert!(!text.contains('\u{2014}')); // no long dash in the notes
    }

    #[test]
    fn test_the_manifest_names_the_portable_deltas() {
        let tmp = Temp::new("release-delta");
        let dist = tmp.path();
        let (version, variant) = ("158.0.8127.3010", "win-x64-avx2");
        fs::write(dist.join(rel::portable_name(version, variant)), b"zip").unwrap();
        fs::write(
            dist.join(rel::delta_name("158.0.8127.3000", version, variant)),
            b"delta",
        )
        .unwrap();
        fs::write(
            dist.join(rel::delta_name("158.0.8127.2000", "158.0.8127.2500", variant)),
            b"other",
        )
        .unwrap();
        let packages = rel::manifest_packages(dist, version, variant, "KuchiSofts/thoron", "v0.1.2").unwrap();
        let deltas = packages
            .get(variant)
            .unwrap()
            .get("portable")
            .unwrap()
            .get("deltas")
            .unwrap();
        let keys: Vec<String> = deltas
            .as_map()
            .unwrap()
            .iter()
            .map(|(k, _)| k.as_str().unwrap().to_string())
            .collect();
        assert_eq!(keys, ["158.0.8127.3000"]);
        let entry = deltas.get("158.0.8127.3000").unwrap();
        assert_eq!(entry.get("size").unwrap().as_int(), Some(5));
        assert!(entry.get("url").unwrap().as_str().unwrap().ends_with(&rel::delta_name(
            "158.0.8127.3000",
            version,
            variant
        )));
    }

    #[test]
    fn test_at_most_three_deltas() {
        let tmp = Temp::new("release-delta");
        let d = tmp.path().to_path_buf();
        let four = vec![d.clone(); 4];
        let error = error_of(rel::add_deltas(
            &d,
            &d,
            "158.0.8127.3010",
            "win-x64-avx2",
            &four,
            Path::new("zucchini.exe"),
        ));
        assert!(matches!(error, Error::Release(_)));
        let mut seven_zip = seven_zip;
        let error = error_of(rel::add_installed_deltas(
            &d,
            &d,
            &d,
            "158.0.8127.3010",
            "win-x64-avx2",
            &four,
            Path::new("zucchini.exe"),
            "7z",
            &d,
            &mut seven_zip,
        ));
        assert!(matches!(error, Error::Release(_)));
    }

    /// An older release's folder as published: its portable package and its installer.
    fn older_release(folder: &Path, version: &str, variant: &str, extra: &[(&str, &[u8])]) -> PathBuf {
        fs::create_dir_all(folder).unwrap();
        let mut z = zip::Writer::create(&folder.join(rel::portable_name(version, variant)), false).unwrap();
        let mut entries: Vec<(String, Vec<u8>)> = vec![
            ("ThoronPortable/Thoron.exe".into(), b"launcher".to_vec()),
            (
                format!("ThoronPortable/Application/{version}/thoron.exe"),
                b"browser".to_vec(),
            ),
            (
                format!("ThoronPortable/Application/{version}/thoron_update.exe"),
                b"the package's updater".to_vec(),
            ),
            (
                format!("ThoronPortable/Application/{version}/{version}/chrome.dll"),
                b"engine".to_vec(),
            ),
        ];
        entries.extend(extra.iter().map(|(n, d)| (n.to_string(), d.to_vec())));
        for (name, data) in entries {
            z.writestr(
                ZipInfo::new(&name, zip::date_time(crate::portable::EPOCH)).unwrap(),
                &data,
            )
            .unwrap();
        }
        z.close().unwrap();
        fs::write(folder.join(rel::installer_name(version, variant)), b"MZ installer").unwrap();
        folder.to_path_buf()
    }

    /// 7-Zip taking setup.exe out of an installer: here it writes one.
    fn seven_zip(cmd: &[String]) -> Result<(), Error> {
        let out = cmd.iter().find(|a| a.starts_with("-o")).unwrap()[2..].to_string();
        fs::write(Path::new(&out).join("setup.exe"), b"the older setup").unwrap();
        Ok(())
    }

    fn files_below(root: &Path) -> Vec<String> {
        let mut out = Vec::new();
        fn walk(root: &Path, folder: &Path, out: &mut Vec<String>) {
            for entry in fs::read_dir(folder).unwrap().flatten() {
                if entry.path().is_dir() {
                    walk(root, &entry.path(), out);
                } else {
                    let rel = entry.path().strip_prefix(root).unwrap().to_path_buf();
                    out.push(
                        rel.components()
                            .map(|c| c.as_os_str().to_string_lossy().into_owned())
                            .collect::<Vec<_>>()
                            .join("/"),
                    );
                }
            }
        }
        walk(root, root, &mut out);
        out.sort();
        out
    }

    #[test]
    fn test_an_older_release_s_installed_files() {
        let tmp = Temp::new("release-delta");
        let release = older_release(&tmp.join("release"), "158.0.8127.3000", "win-x64-avx2", &[]);
        let mut run = seven_zip;
        let (version, chrome) =
            rel::older_installed(&release, "win-x64-avx2", "7z", &tmp.join("old"), &mut run).unwrap();
        assert_eq!(version, "158.0.8127.3000");
        assert_eq!(
            files_below(&chrome),
            [
                "158.0.8127.3000/Installer/setup.exe",
                "158.0.8127.3000/chrome.dll",
                "thoron.exe"
            ]
        );
        assert_eq!(
            fs::read(chrome.join("158.0.8127.3000/Installer/setup.exe")).unwrap(),
            b"the older setup"
        );
    }

    #[test]
    fn test_an_older_release_that_is_not_one_is_refused() {
        let tmp = Temp::new("release-delta");
        let mut run = seven_zip;
        let release = older_release(&tmp.join("mixed"), "158.0.8127.3000", "win-x64-avx2", &[]);
        fs::rename(
            release.join(rel::installer_name("158.0.8127.3000", "win-x64-avx2")),
            release.join(rel::installer_name("158.0.8127.2000", "win-x64-avx2")),
        )
        .unwrap();
        assert_raises_regex(
            rel::older_installed(&release, "win-x64-avx2", "7z", &tmp.join("a"), &mut run),
            "not of one version",
        );
        let climbing = older_release(
            &tmp.join("climbing"),
            "158.0.8127.3000",
            "win-x64-avx2",
            &[("ThoronPortable/Application/158.0.8127.3000/../../outside.txt", b"x")],
        );
        assert_raises_regex(
            rel::older_installed(&climbing, "win-x64-avx2", "7z", &tmp.join("b"), &mut run),
            "leaves its folder",
        );
        assert!(!tmp.join("outside.txt").exists());
        let empty = tmp.join("empty");
        fs::create_dir(&empty).unwrap();
        assert_raises_regex(
            rel::older_installed(&empty, "win-x64-avx2", "7z", &tmp.join("c"), &mut run),
            "one portable package and one installer",
        );
    }

    #[test]
    fn test_the_newer_installed_files_carry_this_build_s_setup() {
        let tmp = Temp::new("release-delta");
        let chrome_bin = tmp.join("Chrome-bin");
        fs::create_dir_all(chrome_bin.join("158.0.8127.3010")).unwrap();
        fs::write(chrome_bin.join("thoron.exe"), b"browser").unwrap();
        fs::write(chrome_bin.join("158.0.8127.3010/chrome.dll"), b"engine").unwrap();
        let setup = tmp.join("setup.exe");
        fs::write(&setup, b"the newer setup").unwrap();
        let new = rel::installed_folder(&chrome_bin, &setup, "158.0.8127.3010", &tmp.join("new")).unwrap();
        assert_eq!(
            fs::read(new.join("158.0.8127.3010/Installer/setup.exe")).unwrap(),
            b"the newer setup"
        );
        assert_eq!(fs::read(new.join("thoron.exe")).unwrap(), b"browser");
        // the build's folder is untouched
        assert!(!chrome_bin.join("158.0.8127.3010/Installer").exists());
    }

    #[test]
    fn test_the_manifest_names_the_installed_deltas_and_the_notes_their_sizes() {
        let tmp = Temp::new("release-delta");
        let dist = tmp.path();
        let (version, variant) = ("158.0.8127.3010", "win-x64-avx2");
        fs::write(dist.join(rel::installer_name(version, variant)), b"installer").unwrap();
        assert_eq!(
            rel::installed_delta_name("158.0.8127.3000", version, variant),
            "thoron-158.0.8127.3000-to-158.0.8127.3010-win-x64-avx2-installed.delta"
        );
        fs::write(
            dist.join(rel::installed_delta_name("158.0.8127.3000", version, variant)),
            b"delta!",
        )
        .unwrap();
        let packages = rel::manifest_packages(dist, version, variant, "KuchiSofts/thoron", "v0.1.2").unwrap();
        let deltas = packages
            .get(variant)
            .unwrap()
            .get("installed")
            .unwrap()
            .get("deltas")
            .unwrap();
        let keys: Vec<String> = deltas
            .as_map()
            .unwrap()
            .iter()
            .map(|(k, _)| k.as_str().unwrap().to_string())
            .collect();
        assert_eq!(keys, ["158.0.8127.3000"]);
        assert_eq!(
            deltas.get("158.0.8127.3000").unwrap().get("size").unwrap().as_int(),
            Some(6)
        );
        let mib = 1024 * 1024;
        let text = rel::update_sizes(&[report("158.0.8127.3000", 31 * mib, 200, 60, 3, true)], 0, 143 * mib);
        assert!(text.contains("- The installer: 143.0 MiB."));
        assert!(text.contains(
            "- An installed copy from 158.0.8127.3000: 31.0 MiB, 21.7 % of the installer (200 files the same, 60 \
             patched, 3 whole)."
        ));
        assert!(!text.contains("portable package"));
    }
}

/// ROADMAP P3.19: the ThoronSetup.exe a release ships.
mod setup_release_tests {
    use super::*;

    #[test]
    fn test_the_setup_for_tests_never_ships() {
        let tmp = Temp::new("release-setup");
        let shipped = tmp.join("ThoronSetup.exe");
        let program = |tail: &[u8]| [&b"MZ"[..], &[0u8; 100], tail].concat();
        fs::write(&shipped, program(b"a program")).unwrap();
        assert_eq!(rel::setup_problems(&shipped), Vec::<String>::new());
        // The released Setup's way back takes --program-folder (P3.27): it is no mark of the build for tests.
        fs::write(&shipped, program(b"--way-back --program-folder")).unwrap();
        assert_eq!(rel::setup_problems(&shipped), Vec::<String>::new());
        for mark in rel::SETUP_TEST_MARKS {
            fs::write(&shipped, program(mark)).unwrap();
            assert_eq!(rel::setup_problems(&shipped).len(), 1, "{mark:?}");
        }
        fs::write(&shipped, b"not a program").unwrap();
        assert!(rel::setup_problems(&shipped)[0].contains("is not a Windows program"));
    }
}

mod seven_zip_tests {
    use super::*;

    #[test]
    fn test_the_one_in_the_chromium_tree_unless_one_is_given() {
        let tmp = Temp::new("release-7z");
        let src = tmp.path();
        assert_eq!(rel::sevenzip_for(None, src), "7z");
        let tool = src.join("third_party/lzma_sdk/bin/win64/7za.exe");
        put(&tool, b"MZ");
        assert_eq!(rel::sevenzip_for(None, src), rel::shown(&tool));
        assert_eq!(rel::sevenzip_for(Some("C:/tools/7z.exe"), src), "C:/tools/7z.exe");
    }
}

/// A report of a QA check in a file, for a gate to read.
fn with_report<T>(name: &str, text: &str, read: impl FnOnce(&Path) -> T) -> T {
    let tmp = Temp::new("release-report");
    let path = tmp.join(name);
    fs::write(&path, text).unwrap();
    read(&path)
}

/// THREAT_MODEL U14: a release after the first needs the last release's own updater to have installed it.
mod update_check_gate_tests {
    use super::*;

    fn problems(text: &str) -> Vec<String> {
        with_report("update-check.txt", text, |report| {
            rel::update_check_problems(Some(report), BUILD, LAST_RELEASE, false).unwrap()
        })
    }

    #[test]
    fn test_a_passing_check_from_the_last_release() {
        assert_eq!(problems(UPDATE_REPORT), Vec::<String>::new());
    }

    #[test]
    fn test_the_first_release_needs_none() {
        assert_eq!(
            rel::update_check_problems(None, BUILD, LAST_RELEASE, true).unwrap(),
            Vec::<String>::new()
        );
    }

    #[test]
    fn test_what_is_refused() {
        assert!(rel::update_check_problems(None, BUILD, LAST_RELEASE, false).unwrap()[0].contains("--update-check"));
        assert!(
            problems(&UPDATE_REPORT.replace(&format!("Build: {BUILD}"), "Build: 1.2.3.4"))[0]
                .contains(&format!("not {BUILD}"))
        );
        assert!(
            problems(&UPDATE_REPORT.replace(&format!("From: {LAST_RELEASE}"), "From: 158.0.8127.3000"))[0]
                .contains("not the last release")
        );
        let same = UPDATE_REPORT.replace(
            &format!("thoron-{LAST_RELEASE}-win-x64-avx2-portable.zip"),
            "none (the same package, one version older)",
        );
        assert!(problems(&same)[0].contains("own package"));
        assert!(problems(&UPDATE_REPORT.replace("PASSED", "FAILED"))[0].contains("did not pass"));
        assert_eq!(problems("nothing").len(), 4);
    }

    #[test]
    fn test_prepare_refuses_a_release_without_it() {
        let failed = with_report(
            "update-check.txt",
            &UPDATE_REPORT.replace("PASSED", "FAILED"),
            |report| rel::update_check_problems(Some(report), BUILD, LAST_RELEASE, false).unwrap(),
        );
        assert!(!failed.is_empty());
    }
}

/// THREAT_MODEL U14 for installed copies: the last release, installed, updated itself to this build.
mod installed_update_check_gate_tests {
    use super::*;

    fn problems(text: &str) -> Vec<String> {
        with_report("installed-update-check.txt", text, |report| {
            rel::installed_update_check_problems(Some(report), BUILD, LAST_RELEASE, false, "win").unwrap()
        })
    }

    #[test]
    fn test_a_passing_check_from_the_last_release() {
        assert_eq!(problems(INSTALLED_REPORT), Vec::<String>::new());
    }

    #[test]
    fn test_the_first_release_and_linux_need_none() {
        assert_eq!(
            rel::installed_update_check_problems(None, BUILD, LAST_RELEASE, true, "win").unwrap(),
            Vec::<String>::new()
        );
        assert_eq!(
            rel::installed_update_check_problems(None, BUILD, LAST_RELEASE, false, "linux").unwrap(),
            Vec::<String>::new()
        );
    }

    #[test]
    fn test_what_is_refused() {
        assert!(
            rel::installed_update_check_problems(None, BUILD, LAST_RELEASE, false, "win").unwrap()[0]
                .contains("--installed-update-check")
        );
        assert!(
            problems(&INSTALLED_REPORT.replace(&format!("Build: {BUILD}"), "Build: 1.2.3.4"))[0]
                .contains(&format!("not {BUILD}"))
        );
        assert!(
            problems(&INSTALLED_REPORT.replace(&format!("From: {LAST_RELEASE}"), "From: 158.0.8127.3000"))[0]
                .contains("not the last release")
        );
        assert!(problems(&INSTALLED_REPORT.replace(".exe\n", "\n"))[0].contains("own installer"));
        assert!(problems(&INSTALLED_REPORT.replace("CHECK: PASSED", "CHECK: FAILED"))[0].contains("did not pass"));
        assert_eq!(problems("nothing").len(), 4);
    }

    #[test]
    fn test_the_report_of_the_sandbox_browser_update_check_passes() {
        // the report as thoron-qa-sandbox sandbox-browser-update-check writes it (its report_text), for
        // --installed-update-check
        let report = format!(
            "Installed update check (thoron-qa-sandbox sandbox-browser-update-check)\nBuild: {BUILD}\nFrom: {LAST_RELEASE}\n\
             Previous installer: thoron_{LAST_RELEASE}_AVX2_mini_installer.exe\nRoute: direct\n\
             SANDBOX BROWSER UPDATE CHECK: PASSED\n"
        );
        assert_eq!(problems(&report), Vec::<String>::new());
        let failed = format!(
            "Installed update check (thoron-qa-sandbox sandbox-browser-update-check)\nBuild: {BUILD}\nFrom: {LAST_RELEASE}\n\
             Previous installer: x.exe\nRoute: a proxy that asks for a Windows (NTLM) sign-in\nProblem: update: no \
             relaunch\nSANDBOX BROWSER UPDATE CHECK: FAILED\n"
        );
        assert!(!problems(&failed).is_empty());
    }
}

/// ROADMAP S.5: a release needs passing sandbox evidence of its own build.
mod sandbox_gate_tests {
    use super::*;

    fn problems(text: &str) -> Vec<String> {
        with_report("sandbox.txt", text, |evidence| {
            rel::sandbox_evidence_problems(Some(evidence), BUILD, "win").unwrap()
        })
    }

    #[test]
    fn test_passing_evidence_of_this_build() {
        assert_eq!(problems(SANDBOX_EVIDENCE), Vec::<String>::new());
    }

    #[test]
    fn test_what_is_refused() {
        assert!(rel::sandbox_evidence_problems(None, BUILD, "win").unwrap()[0].contains("no sandbox evidence"));
        assert_eq!(
            problems(&SANDBOX_EVIDENCE.replace(BUILD, "158.0.8127.2000")),
            [format!("the sandbox evidence is of build 158.0.8127.2000, not {BUILD}")]
        );
        assert_eq!(
            problems(&SANDBOX_EVIDENCE.replace("SANDBOX CHECK: PASSED", "SANDBOX CHECK: FAILED (2 problem(s))")),
            ["the sandbox check did not pass"]
        );
        assert_eq!(problems("Started with --no-sandbox (Chrome/1.2.3.4)").len(), 4);
    }

    /// ROADMAP S.20: the evidence must show the running browser's full site isolation and V8 sandbox.
    #[test]
    fn test_site_isolation_and_the_v8_sandbox_are_required() {
        let older = |what: &str| {
            format!(
                "the sandbox evidence does not show {what} checked: it comes from a sandbox-check older than ROADMAP \
                 S.20, run it again on this build"
            )
        };
        // evidence of a sandbox-check from before S.20: it passed, but says nothing of either
        let old = SANDBOX_EVIDENCE.replace("SITE ISOLATION: PASSED\nV8 SANDBOX: PASSED\n\n", "");
        assert!(old.contains("SANDBOX CHECK: PASSED") && !old.contains("SITE ISOLATION"));
        assert_eq!(problems(&old), [older("site isolation"), older("the V8 sandbox")]);
        assert_eq!(
            problems(&SANDBOX_EVIDENCE.replace("V8 SANDBOX: PASSED\n", "")),
            [older("the V8 sandbox")]
        );
        assert_eq!(
            problems(&SANDBOX_EVIDENCE.replace("SITE ISOLATION: PASSED", "SITE ISOLATION: FAILED")),
            ["the sandbox evidence shows site isolation failing"]
        );
        assert_eq!(
            problems(&SANDBOX_EVIDENCE.replace("V8 SANDBOX: PASSED", "V8 SANDBOX: FAILED")),
            ["the sandbox evidence shows the V8 sandbox failing"]
        );
        // a line within another line is not the verdict; Windows line ends are
        assert_eq!(
            problems(&SANDBOX_EVIDENCE.replace("SITE ISOLATION: PASSED", "  not SITE ISOLATION: PASSED")),
            [older("site isolation")]
        );
        assert_eq!(problems(&SANDBOX_EVIDENCE.replace('\n', "\r\n")), Vec::<String>::new());
    }

    #[test]
    fn test_linux_needs_the_apparmor_checks_evidence() {
        let linux = format!(
            "Sandbox on (linux/{BUILD}) under AppArmor\nrestrict=1\n== the .deb's chrome://sandbox\nYou are adequately \
             sandboxed.\nLINUX SANDBOX CHECK: PASSED\n"
        );
        let tmp = Temp::new("release-sandbox");
        let evidence = tmp.join("sandbox.txt");
        fs::write(&evidence, &linux).unwrap();
        assert_eq!(
            rel::sandbox_evidence_problems(Some(&evidence), BUILD, "linux").unwrap(),
            Vec::<String>::new()
        );
        // Windows evidence is no Linux evidence, and the other way round
        assert_eq!(
            rel::sandbox_evidence_problems(Some(&evidence), BUILD, "win")
                .unwrap()
                .len(),
            4
        );
        fs::write(&evidence, SANDBOX_EVIDENCE).unwrap();
        assert_eq!(
            rel::sandbox_evidence_problems(Some(&evidence), BUILD, "linux")
                .unwrap()
                .len(),
            2
        );
        fs::write(&evidence, linux.replace("PASSED", "FAILED (1 problem(s))")).unwrap();
        assert_eq!(
            rel::sandbox_evidence_problems(Some(&evidence), BUILD, "linux").unwrap(),
            ["the sandbox check did not pass"]
        );
        assert!(rel::sandbox_evidence_problems(None, BUILD, "linux").unwrap()[0].contains("linux-apparmor-vm-check"));
    }
}

/// ROADMAP S.10: every host a fresh profile of the release's build contacts is in NETWORK.md.
mod network_gate_tests {
    use super::*;

    fn problems(report: Option<&str>, doc: &str) -> Vec<String> {
        problems_on("win", report, doc)
    }

    fn problems_on(platform: &str, report: Option<&str>, doc: &str) -> Vec<String> {
        let tmp = Temp::new("release-network");
        let repo = tmp.path();
        put(&repo.join("docs/security/NETWORK.md"), doc.as_bytes());
        let Some(report) = report else {
            return rel::network_report_problems(None, BUILD, platform, repo).unwrap();
        };
        let path = repo.join("network.json");
        fs::write(&path, report).unwrap();
        rel::network_report_problems(Some(&path), BUILD, platform, repo).unwrap()
    }

    fn report(changes: Vec<(&str, Value)>) -> String {
        updated(NETWORK_REPORT, changes)
    }

    fn runs(hosts: &[(&str, i128)]) -> Value {
        Value::List(vec![Value::Map(
            vec![(
                "hosts".into(),
                Value::map(hosts.iter().map(|(h, n)| (h.to_string(), Value::from(*n)))),
            )]
            .into(),
        )])
    }

    #[test]
    fn test_a_measurement_of_this_build_within_the_page_passes() {
        assert_eq!(problems(Some(NETWORK_REPORT), NETWORK_DOC), Vec::<String>::new());
        // a host the page lists that this build no longer contacts is fine
        let fewer = report(vec![("runs", runs(&[("update.googleapis.com", 1)]))]);
        assert_eq!(problems(Some(&fewer), NETWORK_DOC), Vec::<String>::new());
    }

    #[test]
    fn test_what_is_refused() {
        assert!(problems(None, NETWORK_DOC)[0].contains("no network measurement"));
        assert_eq!(
            problems(
                Some(&report(vec![("build", str_value("158.0.8127.2000"))])),
                NETWORK_DOC
            ),
            [format!("the network report is of build 158.0.8127.2000, not {BUILD}")]
        );
        let unknown = report(vec![(
            "runs",
            runs(&[("update.googleapis.com", 1), ("tracker.example.net", 2)]),
        )]);
        assert_eq!(
            problems(Some(&unknown), NETWORK_DOC),
            ["contacted, but not in docs/security/NETWORK.md: tracker.example.net"]
        );
        let switched = report(vec![(
            "switches",
            Value::List(vec![str_value("--disable-component-update")]),
        )]);
        assert!(problems(Some(&switched), NETWORK_DOC)[0].contains("switches"));
        assert!(problems(Some(&report(vec![("runs", Value::List(Vec::new()))])), NETWORK_DOC)[0].contains("no run"));
        assert!(problems(Some("not json"), NETWORK_DOC)[0].contains("could not be read"));
    }

    #[test]
    fn test_hosts_are_read_from_backquotes_only() {
        // a host named in prose without backquotes is not taken as listed
        let doc = "Thoron asks tracker.example.net nothing.\n| `update.googleapis.com` | x |\n";
        let unknown = report(vec![("runs", runs(&[("tracker.example.net", 1)]))]);
        assert_eq!(problems(Some(&unknown), doc).len(), 1);
    }

    fn of(platform: &str, host: &str, doc: &str) -> Vec<String> {
        problems_on(platform, Some(&report(vec![("runs", runs(&[(host, 1)]))])), doc)
    }

    fn unknown(host: &str) -> [String; 1] {
        [format!("contacted, but not in docs/security/NETWORK.md: {host}")]
    }

    #[test]
    fn test_a_star_stands_for_one_label_on_linux() {
        let doc = "| a `*.cache.example.com` server | x |\n";
        let server = "rr4---sn-abc.cache.example.com";
        assert_eq!(of("linux", server, doc), Vec::<String>::new());
        assert_eq!(of("win", server, doc), unknown(server));
        for host in [
            "cache.example.com",
            ".cache.example.com",
            "a.b.cache.example.com",
            "*.cache.example.com",
            "xcache.example.com",
            "a.cache.example.com.example.net",
            "a.example.com",
            "intranet/x.cache.example.com",
            "intranet:80.cache.example.com",
            "a b.cache.example.com",
        ] {
            assert_eq!(of("linux", host, doc), unknown(host));
        }
        // a star is read from backquotes only, before a whole domain, and a named host is still that host alone
        for doc in [
            "*.cache.example.com\n",
            "`*`\n",
            "`a*.cache.example.com`\n",
            "`cache.example.com`\n",
        ] {
            assert_eq!(
                of("linux", "a.cache.example.com", doc),
                unknown("a.cache.example.com"),
                "{doc}"
            );
        }
        assert_eq!(of("linux", "a.com", "`*.com`\n"), unknown("a.com"));
    }

    #[test]
    fn test_the_spelling_dictionary_is_documented_for_linux_only() {
        let doc = include_str!("../../../../docs/security/NETWORK.md");
        for host in ["redirector.gvt1.com", "rr1---sn-example.gvt1.com"] {
            assert_eq!(of("linux", host, doc), Vec::<String>::new());
            assert_eq!(of("win", host, doc), unknown(host));
        }
    }
}

/// ROADMAP Q.4: a release needs a passing 8-hour soak test of its own build.
mod soak_gate_tests {
    use super::*;

    fn problems(text: &str) -> Vec<String> {
        with_report("soak.txt", text, |report| {
            rel::soak_problems(Some(report), BUILD).unwrap()
        })
    }

    #[test]
    fn test_a_passing_run_of_this_build() {
        assert_eq!(problems(SOAK_REPORT), Vec::<String>::new());
    }

    #[test]
    fn test_what_is_refused() {
        assert_eq!(rel::soak_problems(None, BUILD).unwrap().len(), 1);
        assert!(problems(&SOAK_REPORT.replace("8.00 h", "0.17 h"))[0].contains("not 8"));
        assert!(problems(&SOAK_REPORT.replace(BUILD, "158.0.8127.2000"))[0].contains(&format!("not {BUILD}")));
        assert!(
            problems(&SOAK_REPORT.replace("SOAK: PASSED", "SOAK: FAILED (1 problem(s))"))[0].contains("did not pass")
        );
        assert_eq!(problems("nothing").len(), 3);
    }

    #[test]
    fn test_short_soak_accepts_paired_report_and_refuses_bad_ones() {
        let new_hash = "aa".repeat(32);
        let unsigned_hash = "cc".repeat(32);
        let prev_avx2_hash = "bb".repeat(32);
        let prev_sse4_hash = "dd".repeat(32);
        let older_avx2_hash = "ee".repeat(32);
        let prev_build = "160.0.8195.4500";
        let older_build = "160.0.8195.2000";
        let repo = Temp::new("short-soak-paired");
        let tags = vec!["v0.1.10".to_string(), "v0.1.11".to_string()];
        let write_record = |thoron: &str, build: &str, binaries: &[(&str, &str)]| {
            let mut rec = rel::follow_up::Record::new(thoron, build);
            for (variant, hash) in binaries {
                rec.binaries.insert((*variant).into(), (*hash).into());
                for kind in rel::follow_up::kinds_for(thoron) {
                    if kind.per_variant {
                        rec.set(kind, Some(variant), rel::follow_up::State::Owed);
                    }
                }
            }
            for kind in rel::follow_up::kinds_for(thoron) {
                if !kind.per_variant {
                    rec.set(kind, None, rel::follow_up::State::Owed);
                }
            }
            rec.sort();
            rel::follow_up::write(repo.path(), &rec).unwrap();
        };
        write_record("0.1.10", older_build, &[("win-x64-avx2", &older_avx2_hash)]);
        write_record(
            "0.1.11",
            prev_build,
            &[("win-x64-avx2", &prev_avx2_hash), ("win-x64-sse4", &prev_sse4_hash)],
        );
        let make_paired = |cand_build: &str, cand_hash: &str, base_build: &str, base_hash: &str| {
            format!(
                "Soak: 1.00 h, 40 rounds of 6 tabs, 240 pages opened, 240 finished their work, 31 settled samples (paired)\n\
                 Build: {cand_build}\n\
                 binary_sha256: {cand_hash}\n\
                 Baseline soak: 1.00 h, 40 rounds of 6 tabs, 240 pages opened, 240 finished their work, 31 settled samples\n\
                 Baseline build: {base_build}\n\
                 baseline_binary_sha256: {base_hash}\n\
                 SOAK: PASSED\n"
            )
        };
        let paired = make_paired(BUILD, &new_hash, prev_build, &prev_avx2_hash);
        let short = |text: &str| {
            with_report("soak.txt", text, |report| {
                rel::short_soak_problems(Some(report), BUILD, repo.path(), &tags, Some("0.1.12"), "win-x64-avx2")
                    .unwrap()
            })
        };
        assert_eq!(short(&paired), Vec::<String>::new());
        assert_eq!(rel::evidence_binary(&paired), Some(new_hash.clone()));

        // Same build's unsigned out-dir copy given as baseline (different hash, Baseline build == version): refused.
        let unsigned_base = make_paired(BUILD, &new_hash, BUILD, &unsigned_hash);
        let found = short(&unsigned_base);
        assert!(
            found
                .iter()
                .any(|p| p.contains(&format!("names this build ({BUILD}) as its baseline"))),
            "{found:?}"
        );
        assert!(
            found
                .iter()
                .any(|p| p.contains("baseline_binary_sha256 is not Thoron 0.1.11's win-x64-avx2")),
            "{found:?}"
        );

        // Other variant of the previous release given as baseline (win-x64-sse4 instead of win-x64-avx2): refused.
        let wrong_variant = make_paired(BUILD, &new_hash, prev_build, &prev_sse4_hash);
        assert!(
            short(&wrong_variant)[0].contains("baseline_binary_sha256 is not Thoron 0.1.11's win-x64-avx2"),
            "{:?}",
            short(&wrong_variant)
        );

        // Older release (0.1.10) given as baseline instead of the newest earlier release (0.1.11): refused.
        let older_base = make_paired(BUILD, &new_hash, older_build, &older_avx2_hash);
        let found = short(&older_base);
        assert!(
            found
                .iter()
                .any(|p| p.contains(&format!("baseline build is {older_build}, not {prev_build}"))),
            "{found:?}"
        );
        assert!(
            found
                .iter()
                .any(|p| p.contains("baseline_binary_sha256 is not Thoron 0.1.11's win-x64-avx2")),
            "{found:?}"
        );

        // Roles swapped (new build given as --baseline, previous release as --browser): refused by both gates.
        let swapped = make_paired(prev_build, &prev_avx2_hash, BUILD, &new_hash);
        let found = short(&swapped);
        assert!(
            found
                .iter()
                .any(|p| p.contains(&format!("of build {prev_build}, not {BUILD}"))),
            "{found:?}"
        );
        assert!(
            found
                .iter()
                .any(|p| p.contains(&format!("names this build ({BUILD}) as its baseline"))),
            "{found:?}"
        );
        assert!(
            found
                .iter()
                .any(|p| p.contains("baseline_binary_sha256 is not Thoron 0.1.11's win-x64-avx2")),
            "{found:?}"
        );
        with_report("swapped.txt", &swapped, |report| {
            let bin = rel::evidence_binary_problems(&new_hash, None, &[("--soak", Some(report))]);
            assert!(bin[0].contains("taken on another build"), "{bin:?}");
        });

        // Baseline too short, missing baseline build, invalid or duplicate or identical baseline hash: refused.
        assert!(
            short(&paired.replace("Baseline soak: 1.00 h", "Baseline soak: 0.50 h"))[0]
                .contains("baseline soak ran 0.50 h, not 1")
        );
        assert!(
            short(&paired.replace(&format!("Baseline build: {prev_build}"), "Baseline build: unknown"))[0]
                .contains("no baseline build")
        );
        assert!(short(&paired.replace(&prev_avx2_hash, "unknown"))[0].contains("no valid baseline_binary_sha256"));
        assert!(short(&paired.replace(&prev_avx2_hash, &new_hash))[0].contains("same binary as both"));

        // No earlier follow-up record: paired report refused, solo report still accepted.
        let empty_repo = Temp::new("short-soak-no-prev");
        with_report("paired.txt", &paired, |report| {
            let found = rel::short_soak_problems(
                Some(report),
                BUILD,
                empty_repo.path(),
                &[],
                Some("0.1.12"),
                "win-x64-avx2",
            )
            .unwrap();
            assert!(found[0].contains("previous release's follow-up record"), "{found:?}");
        });
        let solo = format!(
            "Soak: 1.00 h, 40 rounds of 6 tabs, 240 pages opened, 240 finished their work, 31 settled samples\n\
             Build: {BUILD}\n\
             binary_sha256: {new_hash}\n\
             SOAK: PASSED\n"
        );
        with_report("solo.txt", &solo, |report| {
            assert_eq!(
                rel::short_soak_problems(
                    Some(report),
                    BUILD,
                    empty_repo.path(),
                    &[],
                    Some("0.1.12"),
                    "win-x64-avx2",
                )
                .unwrap(),
                Vec::<String>::new()
            );
        });

        // The 8 h follow-up soak gate keeps requiring a solo run without --baseline.
        let paired_8h = paired
            .replace("Soak: 1.00 h", "Soak: 8.00 h")
            .replace("Baseline soak: 1.00 h", "Baseline soak: 8.00 h");
        assert!(problems(&paired_8h)[0].contains("solo run without --baseline"));
    }
}

/// THREAT_MODEL U14 for Linux copies (ROADMAP P3.23): from a variant's second Linux release on, the last release's
/// portable copy and its per-user install each updated themselves to this build. The last release is what the
/// repository's records say it was.
mod linux_update_check_gate_tests {
    use super::linux_manifest_tests::{
        linux, linux_build, package_files, released_with, set, write_deb, LINUX, PROGRAM,
    };
    use super::*;
    use crate::release::follow_up as fu;

    const SSE4: &str = "linux-x64-sse4";
    /// The release before, its build and its program.
    const BEFORE: &str = "0.1.13";
    const FROM: &str = "160.0.8195.8001";
    const FROM_BINARY: &str = "2c4dcee3d03e8d39a770772ab2f5f880c1bbc537eed01625f71d8ad9d7743108";
    /// The release that is prepared.
    const NEW: &str = "0.1.14";
    const TO: &str = "160.0.8195.8002";
    const PASSED: &str = "LINUX BROWSER UPDATE CHECK: PASSED";

    /// The updater of the package the evidence below ran on, as the check names it. The two runs were made before
    /// the check wrote that line: it is put in by hand, and its value is of no file.
    const UPDATER: &str = "41c0a6e2f87b39d5140c6a9be2d3570f8a16c4e97b05d2f3681a4c7e90b5d2f6";

    /// The two options, each with its evidence as `thoron-qa-linux linux-browser-update-check --evidence` wrote it
    /// in a run of two test builds, with the line of the updater (`UPDATER`) where the check writes it now.
    const EVIDENCE: [(&str, &str); 2] = [
        (
            "--update-check",
            "Linux update check (thoron-qa-linux linux-browser-update-check)\n\
             Copy: portable\n\
             Variant: linux-x64-avx2\n\
             Build: 160.0.8195.8002\n\
             From: 160.0.8195.8001\n\
             binary_sha256: 7b8668195fb99b40cf3da9064f0f82c28b42a548b165d27c6ce75d31ce2c1dd2\n\
             updater_sha256: 41c0a6e2f87b39d5140c6a9be2d3570f8a16c4e97b05d2f3681a4c7e90b5d2f6\n\
             previous_binary_sha256: 2c4dcee3d03e8d39a770772ab2f5f880c1bbc537eed01625f71d8ad9d7743108\n\
             Previous package: thoron-160.0.8195.8001-linux-x64-avx2-portable.tar.xz\n\
             LINUX BROWSER UPDATE CHECK: PASSED\n",
        ),
        (
            "--per-user-update-check",
            "Linux update check (thoron-qa-linux linux-browser-update-check)\n\
             Copy: per-user\n\
             Variant: linux-x64-avx2\n\
             Build: 160.0.8195.8002\n\
             From: 160.0.8195.8001\n\
             binary_sha256: 7b8668195fb99b40cf3da9064f0f82c28b42a548b165d27c6ce75d31ce2c1dd2\n\
             updater_sha256: 41c0a6e2f87b39d5140c6a9be2d3570f8a16c4e97b05d2f3681a4c7e90b5d2f6\n\
             previous_binary_sha256: 2c4dcee3d03e8d39a770772ab2f5f880c1bbc537eed01625f71d8ad9d7743108\n\
             Previous package: thoron-160.0.8195.8001-linux-x64-avx2-portable.tar.xz\n\
             LINUX BROWSER UPDATE CHECK: PASSED\n",
        ),
    ];

    /// What the gate says when neither evidence is given and Thoron `before` of build `build` had the variant.
    pub fn no_evidence(before: &str, build: &str, variant: &str) -> [String; 2] {
        [("--update-check", ""), ("--per-user-update-check", " --per-user")].map(|(option, flag)| {
            format!(
                "no {option}: docs/perf/follow-up/{before}.json names {variant}, so copies of Thoron {before} would \
                 be offered this release. Run thoron-qa-linux linux-browser-update-check --archive <this build's \
                 portable .tar.xz> --previous <thoron-{build}-{variant}-portable.tar.xz> --deb <the .deb of Thoron \
                 {before}> --manifest-key <key file>{flag} --evidence <file> and give the file with {option}"
            )
        })
    }

    /// A repository whose newest release before is Thoron 0.1.13, made for Windows and for the Linux variant.
    fn books() -> Temp {
        let repo = Temp::new("linux-update-books");
        let win = "ab".repeat(32);
        released_with(
            repo.path(),
            BEFORE,
            FROM,
            &[VARIANT, LINUX],
            &[(VARIANT, &win), (LINUX, FROM_BINARY)],
        );
        repo
    }

    /// What the gate says of the two evidence files with these bytes.
    fn read_as(repo: &Path, variant: &str, portable: &[u8], per_user: &[u8]) -> Vec<String> {
        let tmp = Temp::new("linux-update-evidence");
        let (one, two) = (tmp.join("portable.txt"), tmp.join("per-user.txt"));
        fs::write(&one, portable).unwrap();
        fs::write(&two, per_user).unwrap();
        rel::linux_update_check_problems(repo, Some(NEW), variant, TO, Some(&one), Some(&two), None)
    }

    /// What the gate says when one of the two evidences, each in its turn, is `change` of the good one, without
    /// the name of the option and the file in front, which every line has.
    fn changed(repo: &Path, change: impl Fn(&str) -> String) -> [Vec<String>; 2] {
        [0, 1].map(|at| {
            let mut texts = EVIDENCE.map(|(_, text)| text.to_string());
            texts[at] = change(&texts[at]);
            let front = format!("{} {} ", EVIDENCE[at].0, ["portable.txt", "per-user.txt"][at]);
            read_as(repo, LINUX, texts[0].as_bytes(), texts[1].as_bytes())
                .into_iter()
                .map(|line| {
                    line.strip_prefix(&front)
                        .unwrap_or_else(|| panic!("{line}"))
                        .to_string()
                })
                .collect()
        })
    }

    /// The line `old` of either evidence written as `new` gives one problem, which says so.
    fn one_line(old: &str, new: &str, says: &str) {
        let repo = books();
        for found in changed(repo.path(), |text| {
            let other = text.replacen(&format!("{old}\n"), &format!("{new}\n"), 1);
            assert_ne!(other, text, "{old}");
            other
        }) {
            assert_eq!(found, [format!("says \"{new}\", not \"{old}\" ({says})")]);
        }
    }

    #[test]
    fn test_the_evidence_of_two_real_runs_passes() {
        let repo = books();
        assert_eq!(changed(repo.path(), str::to_string), [Vec::<String>::new(), Vec::new()]);
        // each names the program it ran on a line the Q.16 code reads
        for (_, text) in EVIDENCE {
            assert_eq!(
                rel::evidence_binary(text).as_deref(),
                Some("7b8668195fb99b40cf3da9064f0f82c28b42a548b165d27c6ce75d31ce2c1dd2")
            );
        }
    }

    /// The report is read as text: a copy with Windows line ends has the same lines, and says the same. A line end
    /// of any kind inside a line makes two of it, so no head can hide behind one.
    #[test]
    fn test_a_report_with_windows_line_ends_is_read_as_the_same_lines() {
        let repo = books();
        assert_eq!(
            changed(repo.path(), |text| text.replace('\n', "\r\n")),
            [Vec::<String>::new(), Vec::new()]
        );
        for found in changed(repo.path(), |text| {
            text.replace('\n', "\r\n").replace("PASSED", "FAILED (1 problem(s))")
        }) {
            assert_eq!(
                found,
                ["is of a check that failed (\"LINUX BROWSER UPDATE CHECK: FAILED (1 problem(s))\")"]
            );
        }
        for found in changed(repo.path(), |text| {
            text.replace("Previous package:", "Problem: a\rBuild: 1.2.3.4\nPrevious package:")
        }) {
            assert_eq!(
                found,
                ["has more than one line \"Build:\", so it is not the evidence of one run"]
            );
        }
    }

    #[test]
    fn test_a_missing_evidence_is_asked_for_by_its_command_and_option() {
        let repo = books();
        let tmp = Temp::new("linux-update-one");
        let [no_portable, no_per_user] = no_evidence(BEFORE, FROM, LINUX);
        let files = EVIDENCE.map(|(option, text)| {
            let file = tmp.join(&format!("{}.txt", &option[2..]));
            fs::write(&file, text).unwrap();
            file
        });
        let asked = |portable: Option<&Path>, per_user: Option<&Path>| {
            rel::linux_update_check_problems(repo.path(), Some(NEW), LINUX, TO, portable, per_user, None)
        };
        assert_eq!(asked(Some(&files[0]), Some(&files[1])), Vec::<String>::new());
        assert_eq!(asked(None, Some(&files[1])), std::slice::from_ref(&no_portable));
        assert_eq!(asked(Some(&files[0]), None), std::slice::from_ref(&no_per_user));
        assert_eq!(asked(None, None), [no_portable, no_per_user]);
    }

    #[test]
    fn test_a_first_release_of_a_variant_is_asked_for_none() {
        let asked = |repo: &Path, variant: &str| {
            rel::linux_update_check_problems(repo, Some(NEW), variant, TO, None, None, None)
        };
        // the release before was made for another variant; and there was no release at all
        assert_eq!(asked(books().path(), SSE4), Vec::<String>::new());
        assert_eq!(asked(Temp::new("no-books").path(), LINUX), Vec::<String>::new());
    }

    /// `--update-check` and `--per-user-update-check` are of an update from a release before. Evidence for a variant
    /// no record names says that the record is missing here, so it is not passed over as a first release's.
    #[test]
    fn test_evidence_for_a_variant_no_record_names_is_refused() {
        let tmp = Temp::new("linux-update-unasked");
        let file = tmp.join("evidence.txt");
        fs::write(&file, EVIDENCE[0].1).unwrap();
        let repo = books();
        let asked = |portable: Option<&Path>, per_user: Option<&Path>| {
            rel::linux_update_check_problems(repo.path(), Some(NEW), SSE4, TO, portable, per_user, None)
        };
        let refused = [format!(
            "evidence of an update is given with --update-check or --per-user-update-check, but no record names \
             {SSE4}: these two are of an update from a release before (--previous), and the records of this checkout \
             know none. Update the checkout and fetch the tags, or leave the two out of the variant's first release; \
             the evidence of the build's own update goes with --own-update-check and --own-per-user-update-check"
        )];
        assert_eq!(asked(Some(&file), None), refused);
        assert_eq!(asked(None, Some(&file)), refused);
        assert_eq!(asked(Some(&file), Some(&file)), refused);
        assert_eq!(asked(None, None), Vec::<String>::new());
    }

    /// Good evidence does not make up for books that cannot be read: a later release may be in what is not read.
    #[test]
    fn test_books_that_cannot_be_read_stop_a_release_with_good_evidence() {
        let repo = books();
        let good = |repo: &Path| read_as(repo, LINUX, EVIDENCE[0].1.as_bytes(), EVIDENCE[1].1.as_bytes());
        assert_eq!(good(repo.path()), Vec::<String>::new());
        fs::write(fu::record_path(repo.path(), "0.1.12"), "no record").unwrap();
        assert_eq!(
            good(repo.path()),
            [format!(
                "docs/perf/follow-up/0.1.12.json is not JSON: Expecting value: line 1 column 1 (char 0), so whether \
                 {LINUX} had a release before this one is not known"
            )]
        );
        let folder = fu::records_folder(repo.path());
        fs::remove_dir_all(&folder).unwrap();
        fs::write(&folder, "no folder").unwrap();
        assert_eq!(
            good(repo.path()),
            [format!(
                "docs/perf/follow-up cannot be listed, so whether {LINUX} had a release before this one is not known"
            )]
        );
    }

    #[test]
    fn test_an_evidence_that_cannot_be_read_is_refused() {
        let repo = books();
        let tmp = Temp::new("linux-update-missing");
        let good = EVIDENCE.map(|(option, text)| {
            let file = tmp.join(&format!("{}.txt", &option[2..]));
            fs::write(&file, text).unwrap();
            file
        });
        let missing = tmp.join("missing.txt");
        let asked = |portable: &Path, per_user: &Path| {
            rel::linux_update_check_problems(repo.path(), Some(NEW), LINUX, TO, Some(portable), Some(per_user), None)
        };
        assert_eq!(
            asked(&missing, &good[1]),
            ["--update-check missing.txt could not be read (FileNotFoundError)"]
        );
        assert_eq!(
            asked(&good[0], &missing),
            ["--per-user-update-check missing.txt could not be read (FileNotFoundError)"]
        );
        // bytes that are no text
        let mut bytes = EVIDENCE[0].1.as_bytes().to_vec();
        bytes.push(0xff);
        assert_eq!(
            read_as(repo.path(), LINUX, &bytes, EVIDENCE[1].1.as_bytes()),
            ["--update-check portable.txt could not be read (UnicodeDecodeError)"]
        );
    }

    #[test]
    fn test_each_head_is_there_once() {
        let repo = books();
        for head in [
            "Linux update check (",
            "Copy:",
            "Variant:",
            "Build:",
            "From:",
            "binary_sha256:",
            "updater_sha256:",
            "previous_binary_sha256:",
            "Previous package:",
        ] {
            let line_of = |text: &str| {
                let line = text.lines().find(|line| line.starts_with(head)).unwrap();
                format!("{line}\n")
            };
            for found in changed(repo.path(), |text| text.replacen(&line_of(text), "", 1)) {
                // a head taken out is not found in the middle of another line: binary_sha256 in the previous one's
                assert_eq!(
                    found,
                    [format!("has no line \"{head}\", so it is not the evidence of one run")]
                );
            }
            for found in changed(repo.path(), |text| {
                let line = line_of(text);
                text.replacen(&line, &format!("{line}{line}"), 1)
            }) {
                assert_eq!(
                    found,
                    [format!(
                        "has more than one line \"{head}\", so it is not the evidence of one run"
                    )]
                );
            }
        }
        // two verdicts: the last one alone does not count
        for found in changed(repo.path(), |text| {
            text.replace(
                PASSED,
                &format!("LINUX BROWSER UPDATE CHECK: FAILED (1 problem(s))\n{PASSED}"),
            )
        }) {
            assert_eq!(
                found,
                ["has more than one line \"LINUX BROWSER UPDATE CHECK:\", so it is not the evidence of one run"]
            );
        }
        // a head in the middle of a line is that line's text: it neither counts as the head nor makes it two
        for found in changed(repo.path(), |text| {
            text.replace("Build: ", "Problem: the machine said Build: ")
        }) {
            assert_eq!(found, ["has no line \"Build:\", so it is not the evidence of one run"]);
        }
        // and a run that passed has no line of a problem
        let problem = format!("Problem: Copy: x | From: y | Build: 1.2.3.4 | {PASSED}");
        for found in changed(repo.path(), |text| {
            text.replace(PASSED, &format!("{problem}\n{PASSED}"))
        }) {
            assert_eq!(
                found,
                [format!(
                    "has a line the check does not write when it passes (\"{problem}\")"
                )]
            );
        }
    }

    /// The gate takes what the check writes for a run that passed and nothing else: no other line, wherever it is,
    /// no other order, no other first line, and not a file that is cut short.
    #[test]
    fn test_only_what_the_check_writes_for_a_pass_is_taken() {
        let repo = books();
        let other = |line: &str| {
            [format!(
                "has a line the check does not write when it passes (\"{line}\")"
            )]
        };
        for found in changed(repo.path(), |text| format!("a note\n{text}")) {
            assert_eq!(found, other("a note"));
        }
        for found in changed(repo.path(), |text| text.replace("From:", "\nFrom:")) {
            assert_eq!(found, other(""));
        }
        for found in changed(repo.path(), |text| text.replace("Build:", " Build: 1.2.3.4\nBuild:")) {
            assert_eq!(found, other(" Build: 1.2.3.4"));
        }
        let (build, from) = (format!("Build: {TO}\n"), format!("From: {FROM}\n"));
        for found in changed(repo.path(), |text| {
            text.replace(&format!("{build}{from}"), &format!("{from}{build}"))
        }) {
            assert_eq!(found, ["has its lines in another order than the check writes them"]);
        }
        for found in changed(repo.path(), |text| text.trim_end().to_string()) {
            assert_eq!(
                found,
                ["ends in the middle of a line: it is not the whole file the check wrote"]
            );
        }
        one_line(
            "Linux update check (thoron-qa-linux linux-browser-update-check)",
            "Linux update check (thoron-qa-linux linux-browser-update-check) of old",
            "the check that writes it",
        );
    }

    /// The evidence of a run that failed, whole: the refusal says that the check failed, not that a line is unknown.
    #[test]
    fn test_the_evidence_of_a_failed_run_is_said_to_be_one() {
        let repo = books();
        let failed = "LINUX BROWSER UPDATE CHECK: FAILED (2 problem(s))";
        for found in changed(repo.path(), |text| {
            text.replace(PASSED, &format!("Problem: one\nProblem: two\n{failed}"))
        }) {
            assert_eq!(found, [format!("is of a check that failed (\"{failed}\")")]);
        }
    }

    #[test]
    fn test_the_copy_is_the_one_the_option_is_for() {
        let repo = books();
        let said = |option: &str, file: &str, says: &str, not: &str| {
            format!("{option} {file} says \"Copy: {says}\", not \"Copy: {not}\" (the copy {option} is for)")
        };
        let (portable, per_user) = (EVIDENCE[0].1.as_bytes(), EVIDENCE[1].1.as_bytes());
        let one = said("--update-check", "portable.txt", "per-user", "portable");
        let two = said("--per-user-update-check", "per-user.txt", "portable", "per-user");
        // the two evidences swapped, and one of them given twice
        assert_eq!(
            read_as(repo.path(), LINUX, per_user, portable),
            [one.clone(), two.clone()]
        );
        assert_eq!(read_as(repo.path(), LINUX, per_user, per_user), [one]);
        assert_eq!(read_as(repo.path(), LINUX, portable, portable), [two]);
    }

    #[test]
    fn test_the_variant_is_the_one_that_is_prepared() {
        one_line("Variant: linux-x64-avx2", "Variant: linux-x64-sse4", "--variant");
        one_line("Variant: linux-x64-avx2", "Variant: linux-x64-avx2 ", "--variant");
    }

    #[test]
    fn test_the_build_is_this_build() {
        one_line("Build: 160.0.8195.8002", "Build: 160.0.8195.8003", "this build");
        one_line("Build: 160.0.8195.8002", "Build: 160.0.8195.80020", "this build");
    }

    #[test]
    fn test_the_update_started_from_the_build_on_record() {
        one_line(
            "From: 160.0.8195.8001",
            "From: 160.0.8195.8000",
            "the build of Thoron 0.1.13, docs/perf/follow-up/0.1.13.json",
        );
    }

    #[test]
    fn test_the_program_before_is_the_one_on_record() {
        let says = "the program of Thoron 0.1.13, docs/perf/follow-up/0.1.13.json";
        let old = format!("previous_binary_sha256: {FROM_BINARY}");
        one_line(&old, &format!("previous_binary_sha256: {}", "cd".repeat(32)), says);
        one_line(&old, "previous_binary_sha256: unknown", says);
        // a record made before Q.16 names no program: nothing shows which one the update started from
        let repo = books();
        released_with(repo.path(), BEFORE, FROM, &[VARIANT, LINUX], &[]);
        assert_eq!(
            read_as(repo.path(), LINUX, EVIDENCE[0].1.as_bytes(), EVIDENCE[1].1.as_bytes()),
            ["--update-check portable.txt", "--per-user-update-check per-user.txt"].map(|front| {
                format!(
                    "{front} cannot be held against Thoron {BEFORE}: docs/perf/follow-up/{BEFORE}.json names no \
                     program of {LINUX} (binaries)"
                )
            })
        );
    }

    #[test]
    fn test_the_package_before_is_the_release_s_portable_one() {
        let old = "Previous package: thoron-160.0.8195.8001-linux-x64-avx2-portable.tar.xz";
        let says = "the portable package of Thoron 0.1.13";
        for new in [
            "Previous package: thoron-160.0.8195.8001-linux-x64-sse4-portable.tar.xz",
            "Previous package: thoron-160.0.8195.8001-linux-x64-avx2-update.zip",
            "Previous package: thoron-160.0.8195.8001-linux-x64-avx2-portable.tar.xz.txt",
        ] {
            one_line(old, new, says);
        }
    }

    #[test]
    fn test_the_last_line_says_that_the_check_passed() {
        let repo = books();
        let refused = [format!("does not end with \"{PASSED}\": the check did not pass")];
        for verdict in [
            "LINUX BROWSER UPDATE CHECK: PASSED (with a note)\n",
            "LINUX BROWSER UPDATE CHECK: PASSED\nmore\n",
            "LINUX BROWSER UPDATE CHECK: PASSED\n\n",
            "LINUX BROWSER UPDATE CHECK: PASS",
        ] {
            for found in changed(repo.path(), |text| text.replace(&format!("{PASSED}\n"), verdict)) {
                assert_eq!(found, refused, "{verdict:?}");
            }
        }
        // the verdict in the text of a problem is not the verdict
        for found in changed(repo.path(), |text| text.replace(PASSED, &format!("Problem: {PASSED}"))) {
            assert_eq!(
                found,
                [
                    "has no line \"LINUX BROWSER UPDATE CHECK:\", so it is not the evidence of one run".to_string(),
                    refused[0].clone()
                ]
            );
        }
    }

    /// The release before is the newest one of the variant: a release in between that was made for Windows only is
    /// passed over, and versions are numbers, so that 0.1.99 is before 0.1.100 and after 0.1.13.
    #[test]
    fn test_the_release_before_is_the_newest_that_had_the_variant() {
        let repo = books();
        let win = "ab".repeat(32);
        let texts = EVIDENCE.map(|(_, text)| text.as_bytes());
        released_with(repo.path(), "0.1.15", "160.0.8195.9000", &[VARIANT], &[(VARIANT, &win)]);
        let asked = |preparing: &str| {
            let tmp = Temp::new("linux-update-newest");
            let files = [tmp.join("portable.txt"), tmp.join("per-user.txt")];
            for (file, text) in files.iter().zip(texts) {
                fs::write(file, text).unwrap();
            }
            rel::linux_update_check_problems(
                repo.path(),
                Some(preparing),
                LINUX,
                TO,
                Some(&files[0]),
                Some(&files[1]),
                None,
            )
        };
        assert_eq!(asked("0.1.16"), Vec::<String>::new());
        // 0.1.99 had the variant too, as another build: the evidence from 0.1.13 is not of the update people get
        let late = "160.0.8195.8000";
        released_with(repo.path(), "0.1.99", late, &[LINUX], &[(LINUX, FROM_BINARY)]);
        let found = asked("0.1.100");
        assert_eq!(found.len(), 4, "{found:?}");
        assert!(
            found[0].ends_with(&format!(
                "says \"From: {FROM}\", not \"From: {late}\" (the build of Thoron 0.1.99, \
                 docs/perf/follow-up/0.1.99.json)"
            )),
            "{found:?}"
        );
        // and for a version before it, its record does not count
        assert_eq!(asked("0.1.16"), Vec::<String>::new());
        // 0.1.100 is newer than 0.1.99, though its name comes before it
        released_with(repo.path(), "0.1.100", FROM, &[LINUX], &[(LINUX, FROM_BINARY)]);
        assert_eq!(asked("0.1.101"), Vec::<String>::new());
    }

    /// A variant's second Linux release through `prepare`: both evidences let it out, one alone does not, and
    /// evidence of a build that was made again since is of another program.
    #[test]
    fn test_a_second_linux_release_goes_out_with_both_evidences() {
        let (before, thoron) = ("0.1.10", "0.1.11");
        let f = ReleaseFixture::new();
        *f.tags.borrow_mut() = vec!["v0.1.5".into(), "v0.1.9".into()];
        // the first Linux release, with its manifest
        linux_build(&f, BUILD, before);
        let first = f.dist.with_file_name("dist-first");
        let (code, out, err) = f.prepare_with(&f.with_manifest(&[]), linux(&first, BUILD), |_| {});
        assert_eq!(code, 0, "{out}{err}");
        // its record, with nothing owed any more and the program prepare wrote into it
        let program = fu::read(&f.repo, before).unwrap().unwrap().binaries[LINUX].clone();
        assert_eq!(program, f.binary_on("linux"));
        released_with(&f.repo, before, BUILD, &[LINUX], &[(LINUX, &program)]);
        f.tags.borrow_mut().push(format!("v{before}"));
        // the second one: another build, whose program is another one
        linux_build(&f, NEXT_BUILD, thoron);
        let mut files = package_files();
        let other = files.iter().find(|(name, _)| name == PROGRAM).unwrap().1.clone();
        set(&mut files, PROGRAM, Some([other, b"the next build".to_vec()].concat()));
        write_deb(&f, NEXT_BUILD, &files);
        assert_ne!(f.binary_on("linux"), program);
        let written = |option: &str, copy: &str| {
            let file = f.root().join(format!("{copy}.txt"));
            let text = format!(
                "Linux update check (thoron-qa-linux linux-browser-update-check)\nCopy: {copy}\nVariant: {LINUX}\n\
                 Build: {NEXT_BUILD}\nFrom: {BUILD}\nbinary_sha256: {}\nupdater_sha256: {}\n\
                 previous_binary_sha256: {program}\nPrevious package: thoron-{BUILD}-{LINUX}-portable.tar.xz\n\
                 {PASSED}\n",
                f.binary_on("linux"),
                f.updater()
            );
            fs::write(&file, text).unwrap();
            argv![option, file]
        };
        let portable = written("--update-check", "portable");
        let per_user = written("--per-user-update-check", "per-user");
        let prepare = |more: &[&[String]], dist: &Path| {
            let mut args = f.with_manifest(&argv!["--previous-manifest", first.join("update.json")]);
            args.extend(more.concat());
            let given = Prep {
                previous: Some(BUILD.into()),
                clock: Some(now() + DAY),
                ..linux(dist, NEXT_BUILD)
            };
            f.prepare_with(&args, given, |_| {})
        };
        let refused = |more: &[&[String]], lines: &[String]| {
            let (code, out, err) = prepare(more, &f.dist);
            assert_eq!(code, 1, "{out}{err}");
            for line in lines {
                assert!(err.contains(&format!("release: {line}\n")), "{line} in {err}");
            }
            assert_eq!(
                out,
                format!("release: {} problem(s); nothing was packaged\n", lines.len()),
                "{err}"
            );
            f.assert_nothing_packaged(None);
        };
        let [no_portable, no_per_user] = no_evidence(before, BUILD, LINUX).map(|line| format!("update: {line}"));
        refused(&[&portable], std::slice::from_ref(&no_per_user));
        refused(&[&per_user], std::slice::from_ref(&no_portable));
        refused(&[], &[no_portable, no_per_user]);
        // the installed check is a Windows release's: given here it is refused, not passed over
        let installed = argv!["--installed-update-check", f.root().join("portable.txt")];
        refused(
            &[&portable, &per_user, &installed],
            &[
                "update: --installed-update-check is for a Windows release; a Linux one takes \
               --per-user-update-check"
                    .into(),
            ],
        );
        let passed = f.dist.with_file_name("dist-second");
        let (code, out, err) = prepare(&[&portable, &per_user], &passed);
        assert_eq!(code, 0, "{out}{err}");
        assert!(passed.join("update.json").is_file());
        // the .deb is made again under its number: neither evidence is of the program that would ship
        set(
            &mut files,
            PROGRAM,
            Some(super::super::elf_check::elf64(62, Some("/lib64/ld-linux-x86-64.so.2"))),
        );
        let mut again = files.iter().find(|(name, _)| name == PROGRAM).unwrap().1.clone();
        again.extend(b"made again");
        set(&mut files, PROGRAM, Some(again));
        write_deb(&f, NEXT_BUILD, &files);
        let another = |option: &str, file: &str| {
            format!(
                "evidence: {option} {file} was taken on another build (its binary_sha256 is not this build's): run \
                 it again on this build (on Windows, on the Chrome-bin copy that ships, not the out dir's)"
            )
        };
        refused(
            &[&portable, &per_user],
            &[
                another("--update-check", "portable.txt"),
                another("--per-user-update-check", "per-user.txt"),
            ],
        );
    }

    /// The evidence of the own update of the Linux variant's build `build`, whose program is `binary`, for `copy`,
    /// on a package with the updater of the fixture's Linux build.
    fn own(copy: &str, build: &str, binary: &str) -> String {
        crate::tests::release::own_update_evidence(copy, LINUX, build, binary, &sha(&linux_updater()))
    }

    /// What the gate says when neither evidence of the build's own update is given.
    pub fn no_own_evidence() -> [String; 2] {
        [
            ("--own-update-check", ""),
            ("--own-per-user-update-check", " --per-user"),
        ]
        .map(|(option, flag)| {
            format!(
                "no {option}: no other check shows that this build finds a release, downloads it and installs it by \
                 itself, and no update repairs a release that cannot. Run thoron-qa-linux linux-browser-update-check \
                 --archive <this build's portable .tar.xz> --deb <this build's .deb> --manifest-key <key file>{flag} \
                 --evidence <file>, without --previous, and give the file with {option}"
            )
        })
    }

    /// Every Linux release is asked for the evidence of its own update, a variant's first one and an ARM64 one
    /// too: no record is read for it, and each file is of the copy its option is for.
    #[test]
    fn test_a_linux_release_is_asked_for_the_evidence_of_its_own_update() {
        let tmp = Temp::new("linux-own-update");
        let binary = "7b".repeat(32);
        let (one, two) = (tmp.join("own.txt"), tmp.join("own-per-user.txt"));
        fs::write(&one, own("portable", TO, &binary)).unwrap();
        fs::write(&two, own("per-user", TO, &binary)).unwrap();
        let asked = |variant: &str, portable: Option<&Path>, per_user: Option<&Path>| {
            rel::linux_own_update_check_problems(variant, TO, Some(&binary), portable, per_user)
        };
        assert_eq!(asked(LINUX, Some(&one), Some(&two)), Vec::<String>::new());
        let [no_portable, no_per_user] = no_own_evidence();
        assert_eq!(asked(LINUX, None, None), [no_portable.clone(), no_per_user.clone()]);
        assert_eq!(asked(LINUX, Some(&one), None), std::slice::from_ref(&no_per_user));
        assert_eq!(asked(LINUX, None, Some(&two)), std::slice::from_ref(&no_portable));
        // every variant: the check does not run on an ARM64 package yet, and that lets none out
        assert_eq!(asked("linux-arm64-armv8", None, None), [no_portable, no_per_user]);
        // a file is of the copy its option is for, and of the variant that is prepared
        assert_eq!(
            asked(LINUX, Some(&two), Some(&one)),
            [
                "--own-update-check own-per-user.txt says \"Copy: per-user\", not \"Copy: portable\" (the copy \
                 --own-update-check is for)",
                "--own-per-user-update-check own.txt says \"Copy: portable\", not \"Copy: per-user\" (the copy \
                 --own-per-user-update-check is for)",
            ]
        );
        let found = asked(SSE4, Some(&one), Some(&two));
        assert_eq!(found.len(), 4, "{found:?}");
        assert_eq!(
            found[0],
            format!("--own-update-check own.txt says \"Variant: {LINUX}\", not \"Variant: {SSE4}\" (--variant)")
        );
        assert!(
            found[1].starts_with("--own-update-check own.txt says \"Previous package: "),
            "{found:?}"
        );
        // a file that is not there, and the evidence of a run that failed
        let found = asked(LINUX, Some(&tmp.join("none.txt")), Some(&two));
        assert_eq!(found.len(), 1, "{found:?}");
        assert!(
            found[0].starts_with("--own-update-check none.txt could not be read ("),
            "{found:?}"
        );
        let failed = own("portable", TO, &binary).replace(
            PASSED,
            "Problem: update: the About page said nothing\nLINUX BROWSER UPDATE CHECK: FAILED (1 problem(s))",
        );
        fs::write(&one, failed).unwrap();
        assert_eq!(
            asked(LINUX, Some(&one), Some(&two)),
            [
                "--own-update-check own.txt is of a check that failed (\"LINUX BROWSER UPDATE CHECK: FAILED (1 \
              problem(s))\")"
            ]
        );
        // a build whose program could not be read: the files are held by their other lines, and prepare refuses
        // the release for the program
        fs::write(&one, own("portable", TO, &"cd".repeat(32))).unwrap();
        assert_eq!(
            rel::linux_own_update_check_problems(LINUX, TO, None, Some(&one), Some(&two)),
            Vec::<String>::new()
        );
    }

    /// The evidence of an own update names the build on `From:` too, with its own package and program as the ones
    /// before. Evidence of an update from the release before is none of it: each of the three lines stops it alone.
    #[test]
    fn test_the_evidence_of_an_update_from_a_release_before_is_no_evidence_of_the_builds_own() {
        let tmp = Temp::new("linux-own-other");
        let binary = "7b8668195fb99b40cf3da9064f0f82c28b42a548b165d27c6ce75d31ce2c1dd2";
        let file = tmp.join("portable.txt");
        let asked = |text: &str| {
            fs::write(&file, text).unwrap();
            let mut found = rel::linux_own_update_check_problems(LINUX, TO, Some(binary), Some(&file), None);
            // the file of the run with --per-user is not given here: the gate says so last
            assert_eq!(found.pop(), Some(no_own_evidence()[1].clone()));
            found
        };
        let good = own("portable", TO, binary);
        assert_eq!(asked(&good), Vec::<String>::new());
        let says = |line: &str, wanted: &str, what: &str| {
            vec![format!(
                "--own-update-check portable.txt says \"{line}\", not \"{wanted}\" ({what})"
            )]
        };
        let from = says(
            &format!("From: {FROM}"),
            &format!("From: {TO}"),
            "this build: in a build's own update the copy is the build itself, run without --previous",
        );
        let package = says(
            &format!("Previous package: thoron-{FROM}-{LINUX}-portable.tar.xz"),
            &format!("Previous package: thoron-{TO}-{LINUX}-portable.tar.xz"),
            "this build's own portable package",
        );
        let program = says(
            &format!("previous_binary_sha256: {FROM_BINARY}"),
            &format!("previous_binary_sha256: {binary}"),
            "this build's own program",
        );
        // the evidence of the update from Thoron 0.1.13, which passes as --update-check: all three
        assert_eq!(
            asked(EVIDENCE[0].1),
            [from.clone(), package.clone(), program.clone()].concat()
        );
        // and each alone
        assert_eq!(
            asked(&good.replace(&format!("From: {TO}"), &format!("From: {FROM}"))),
            from
        );
        assert_eq!(
            asked(&good.replace(
                &format!("thoron-{TO}-{LINUX}-portable"),
                &format!("thoron-{FROM}-{LINUX}-portable")
            )),
            package
        );
        assert_eq!(
            asked(&good.replace(
                &format!("previous_binary_sha256: {binary}"),
                &format!("previous_binary_sha256: {FROM_BINARY}")
            )),
            program
        );
    }

    /// The other way round: a build's own update offers the build under the next build number, which the next
    /// release may well have. The evidence of Thoron 0.1.14's own update is no evidence of the update to the
    /// release after it: its `Build:` line says so alone, and the program it ran says so alone.
    #[test]
    fn test_the_evidence_of_a_builds_own_update_is_no_evidence_of_the_update_to_the_next_release() {
        let (next, next_build) = ("0.1.15", "160.0.8195.8003");
        assert_eq!(
            crate::version::key(next_build).unwrap()[3],
            crate::version::key(TO).unwrap()[3] + 1
        );
        let binary = "7b8668195fb99b40cf3da9064f0f82c28b42a548b165d27c6ce75d31ce2c1dd2";
        let repo = books();
        released_with(repo.path(), NEW, TO, &[LINUX], &[(LINUX, binary)]);
        let tmp = Temp::new("linux-own-next");
        let (one, two) = (tmp.join("portable.txt"), tmp.join("per-user.txt"));
        fs::write(&one, own("portable", TO, binary)).unwrap();
        fs::write(&two, own("per-user", TO, binary)).unwrap();
        // the version: the copy and its package are those of Thoron 0.1.14, as the update from it would have them
        let build = |option: &str, file: &str| {
            format!("{option} {file} says \"Build: {TO}\", not \"Build: {next_build}\" (this build)")
        };
        assert_eq!(
            rel::linux_update_check_problems(repo.path(), Some(next), LINUX, next_build, Some(&one), Some(&two), None),
            [
                build("--update-check", "portable.txt"),
                build("--per-user-update-check", "per-user.txt")
            ]
        );
        // after a halt of Thoron 0.1.14, as the evidence of the update from the halted release
        let halt = rel::AfterHalt {
            back_to: BEFORE,
            portable: std::slice::from_ref(&one),
            per_user: std::slice::from_ref(&two),
        };
        let found =
            rel::linux_update_check_problems(repo.path(), Some(next), LINUX, next_build, None, None, Some(&halt));
        let [no_portable, no_per_user] = no_evidence(BEFORE, FROM, LINUX);
        assert_eq!(
            found,
            [
                no_portable,
                no_per_user,
                build("--halted-update-check", "portable.txt"),
                build("--halted-per-user-update-check", "per-user.txt")
            ]
        );
        // the program: whatever the lines say, the next release's binary is another one
        let next_binary = "9e".repeat(32);
        let named = own("portable", TO, binary).replace(&format!("Build: {TO}"), &format!("Build: {next_build}"));
        fs::write(&one, named).unwrap();
        assert_eq!(
            rel::evidence_binary_problems(&next_binary, None, &[("--update-check", Some(one.as_path()))]),
            [
                "--update-check portable.txt was taken on another build (its binary_sha256 is not this build's): run \
                 it again on this build (on Windows, on the Chrome-bin copy that ships, not the out dir's)"
            ]
        );
    }

    /// The portable package's updater is a build target of its own, and the `.deb` does not hold it: each evidence
    /// of a Linux update names the updater of the package it ran on, and that is the one `prepare` packages.
    #[test]
    fn test_the_evidence_of_a_linux_update_is_of_the_updater_that_is_packaged() {
        let tmp = Temp::new("linux-updater");
        let updater = tmp.join("thoron_update");
        fs::write(&updater, linux_updater()).unwrap();
        let packaged = sha(&linux_updater());
        let file = tmp.join("own.txt");
        let asked = |text: &str| {
            fs::write(&file, text).unwrap();
            rel::evidence_updater_problems(
                &updater,
                &[
                    ("--own-update-check", Some(file.as_path())),
                    ("--own-per-user-update-check", None),
                ],
            )
        };
        let good = own("portable", TO, &"7b".repeat(32));
        assert_eq!(asked(&good), Vec::<String>::new());
        // a copy with Windows line ends has the same lines
        assert_eq!(asked(&good.replace('\n', "\r\n")), Vec::<String>::new());
        // the evidence of the update from a release before names it on the same line
        assert_eq!(asked(&EVIDENCE[0].1.replace(UPDATER, &packaged)), Vec::<String>::new());
        // a package with another updater: it was built again in between, or the two commands were given two files
        let another = "--own-update-check own.txt was taken on a package with another thoron_update (its \
                       updater_sha256 is not that of the one packaged here): make the portable package with this \
                       updater (thoron-release portable-linux build --updater) and run the check again on it";
        assert_eq!(asked(EVIDENCE[0].1), [another]);
        // the value is the whole line: the packaged one with more behind it is another
        assert_eq!(asked(&good.replace(&packaged, &format!("{packaged}0"))), [another]);
        // the evidence of a check from before the line
        let line = format!("updater_sha256: {packaged}\n");
        assert_eq!(
            asked(&good.replace(&line, "")),
            [
                "--own-update-check own.txt names no updater_sha256 of the package it ran on (a thoron-qa-linux from \
                 before that line): run the check again with this repository's thoron-qa-linux"
            ]
        );
        // named twice, the packaged one among them: which of the two the package had is not known
        assert_eq!(
            asked(&good.replace(&line, &format!("{line}updater_sha256: {UPDATER}\n"))),
            [
                "--own-update-check own.txt has more than one updater_sha256 line, so the updater of its package \
                 cannot be told: run the check again"
            ]
        );
        // the head counts at the start of a line: the text of a problem may hold it
        let told = good.replace(
            &line,
            &format!("{line}Problem: the log said updater_sha256: {UPDATER}\n"),
        );
        assert_eq!(asked(&told), Vec::<String>::new());
        // an updater that cannot be read says nothing here, for the build's own gate refuses the release; an evidence
        // file that is not there is its own gate's to say
        assert_eq!(
            rel::evidence_updater_problems(&tmp.join("none"), &[("--own-update-check", Some(file.as_path()))]),
            Vec::<String>::new()
        );
        let none = tmp.join("none.txt");
        assert_eq!(
            rel::evidence_updater_problems(&updater, &[("--own-update-check", Some(none.as_path()))]),
            Vec::<String>::new()
        );
    }

    /// A variant's first Linux release through `prepare`: it goes out with the evidence of its own two runs and
    /// not without, evidence of a build that was made again is of another program, and a Windows release takes
    /// neither option.
    #[test]
    fn test_a_first_linux_release_goes_out_with_the_evidence_of_its_own_update() {
        let f = ReleaseFixture::new();
        *f.tags.borrow_mut() = vec!["v0.1.5".into(), "v0.1.9".into()];
        linux_build(&f, BUILD, "0.1.10");
        let prepare = |more: &[String], without: &[&'static str], dist: &Path| {
            let mut given = linux(dist, BUILD);
            given.without.extend(without);
            // the channel's first manifest: the release has nothing before it
            let mut args = f.with_manifest(&[]);
            args.extend(more.iter().cloned());
            f.prepare_with(&args, given, |_| {})
        };
        let refused = |more: &[String], without: &[&'static str], lines: &[String]| {
            let (code, out, err) = prepare(more, without, &f.dist);
            assert_eq!(code, 1, "{out}{err}");
            for line in lines {
                assert!(err.contains(&format!("release: {line}\n")), "{line} in {err}");
            }
            assert_eq!(
                out,
                format!("release: {} problem(s); nothing was packaged\n", lines.len()),
                "{err}"
            );
            f.assert_nothing_packaged(None);
        };
        let [no_portable, no_per_user] = no_own_evidence().map(|line| format!("update: {line}"));
        refused(&[], &["--own-update-check"], std::slice::from_ref(&no_portable));
        refused(
            &[],
            &["--own-per-user-update-check"],
            std::slice::from_ref(&no_per_user),
        );
        refused(
            &[],
            &["--own-update-check", "--own-per-user-update-check"],
            &[no_portable, no_per_user],
        );
        // the evidence of another build's run: the version, and the program of the .deb that ships
        let written = |name: &str, copy: &str, build: &str, binary: &str| {
            let file = f.root().join(name);
            fs::write(&file, own(copy, build, binary)).unwrap();
            file
        };
        let other = written("other.txt", "portable", NEXT_BUILD, &f.binary_on("linux"));
        refused(
            &argv!["--own-update-check", other],
            &["--own-update-check"],
            &[
                format!(
                    "update: --own-update-check other.txt says \"Build: {NEXT_BUILD}\", not \"Build: {BUILD}\" (this \
                     build)"
                ),
                format!(
                    "update: --own-update-check other.txt says \"From: {NEXT_BUILD}\", not \"From: {BUILD}\" (this \
                     build: in a build's own update the copy is the build itself, run without --previous)"
                ),
                format!(
                    "update: --own-update-check other.txt says \"Previous package: \
                     thoron-{NEXT_BUILD}-{LINUX}-portable.tar.xz\", not \"Previous package: \
                     thoron-{BUILD}-{LINUX}-portable.tar.xz\" (this build's own portable package)"
                ),
            ],
        );
        let made_before = written("before.txt", "portable", BUILD, &"5a".repeat(32));
        refused(
            &argv!["--own-update-check", made_before],
            &["--own-update-check"],
            &[
                format!(
                    "update: --own-update-check before.txt says \"previous_binary_sha256: {}\", not \
                     \"previous_binary_sha256: {}\" (this build's own program)",
                    "5a".repeat(32),
                    f.binary_on("linux")
                ),
                "evidence: --own-update-check before.txt was taken on another build (its binary_sha256 is not this \
                 build's): run it again on this build (on Windows, on the Chrome-bin copy that ships, not the out \
                 dir's)"
                    .into(),
            ],
        );
        // the evidence of a package with another updater: the .deb and the program are this build's all the same
        let other_updater = f.root().join("updater.txt");
        let text = own("portable", BUILD, &f.binary_on("linux")).replace(&sha(&linux_updater()), &"6c".repeat(32));
        fs::write(&other_updater, text).unwrap();
        refused(
            &argv!["--own-update-check", other_updater],
            &["--own-update-check"],
            &[
                "evidence: --own-update-check updater.txt was taken on a package with another thoron_update (its \
                 updater_sha256 is not that of the one packaged here): make the portable package with this updater \
                 (thoron-release portable-linux build --updater) and run the check again on it"
                    .into(),
            ],
        );
        // an updater that cannot be read is the build's own gate's to refuse: nothing is said of the evidence
        fs::remove_file(f.out.join("thoron_update")).unwrap();
        refused(&[], &[], &["browser: thoron_update cannot be read".into()]);
        fs::write(f.out.join("thoron_update"), linux_updater()).unwrap();
        // with both, the release is packaged and its manifest signed
        let passed = f.dist.with_file_name("dist-first");
        let (code, out, err) = prepare(&[], &[], &passed);
        assert_eq!(code, 0, "{out}{err}");
        assert!(passed.join("update.json").is_file());
        // a Windows release takes neither option
        let g = ReleaseFixture::new();
        let file = g.root().join("own.txt");
        fs::write(&file, own("portable", BUILD, &g.binary())).unwrap();
        let (code, out, err) = g.prepare(&argv!["--own-update-check", file, "--own-per-user-update-check", file]);
        assert_eq!(code, 1, "{out}{err}");
        for option in ["--own-update-check", "--own-per-user-update-check"] {
            let line = format!(
                "release: update: {option} is for a Linux release: the check that writes it runs on a Linux package\n"
            );
            assert!(err.contains(&line), "{line} in {err}");
        }
        assert_eq!(out, "release: 2 problem(s); nothing was packaged\n", "{err}");
    }

    /// The fix after a halt: Thoron 0.1.14 of the evidence above was published and halted, the channel is back on
    /// Thoron 0.1.13, and Thoron 0.1.15 is prepared.
    const FIX: &str = "0.1.15";
    const FIX_BUILD: &str = "160.0.8195.8003";
    /// The program of Thoron 0.1.14, the one the evidence above ran after its update.
    const HALTED_BINARY: &str = "7b8668195fb99b40cf3da9064f0f82c28b42a548b165d27c6ce75d31ce2c1dd2";

    /// The evidence of a run that passed, as the check writes it: of the copy `copy`, from the build `from`, whose
    /// program is `program`, to the build `to`, on a package with the updater of the evidence above.
    fn evidence(copy: &str, from: &str, program: &str, to: &str) -> String {
        format!(
            "Linux update check (thoron-qa-linux linux-browser-update-check)\nCopy: {copy}\nVariant: {LINUX}\n\
             Build: {to}\nFrom: {from}\nbinary_sha256: {}\nupdater_sha256: {UPDATER}\n\
             previous_binary_sha256: {program}\nPrevious package: thoron-{from}-{LINUX}-portable.tar.xz\n{PASSED}\n",
            "3f".repeat(32)
        )
    }

    /// The evidence of the fix, each for a portable copy and for a per-user install: of the update from Thoron
    /// 0.1.13, the release the halt went back to, and of the update from Thoron 0.1.14, the one that was halted.
    fn fix_evidence() -> ([String; 2], [String; 2]) {
        let from =
            |build: &str, program: &str| ["portable", "per-user"].map(|copy| evidence(copy, build, program, FIX_BUILD));
        (from(FROM, FROM_BINARY), from(TO, HALTED_BINARY))
    }

    /// The books after a halt: Thoron 0.1.13 as `books` has it, and Thoron 0.1.14, the release that was halted,
    /// made for `variants`.
    fn books_after_halt(variants: &[&str]) -> Temp {
        let repo = books();
        let win = "cd".repeat(32);
        let programs: Vec<(&str, &str)> = [(VARIANT, win.as_str()), (LINUX, HALTED_BINARY)]
            .into_iter()
            .filter(|(variant, _)| variants.contains(variant))
            .collect();
        released_with(repo.path(), NEW, TO, variants, &programs);
        repo
    }

    /// What the gate says of the release `to` (its Thoron version and its build) after a halt that went back to
    /// Thoron 0.1.13. `good` are the texts of the two files of the update from that release (None: not given),
    /// `portable` and `per_user` those of the updates from the releases that were halted.
    fn after_halt(
        repo: &Path,
        to: (&str, &str),
        good: [Option<&str>; 2],
        portable: &[&str],
        per_user: &[&str],
    ) -> Vec<String> {
        let tmp = Temp::new("linux-update-after-halt");
        let write = |name: String, text: &str| {
            let file = tmp.join(&name);
            fs::write(&file, text).unwrap();
            file
        };
        let [one, two] = [("portable.txt", good[0]), ("per-user.txt", good[1])]
            .map(|(name, text)| text.map(|text| write(name.to_string(), text)));
        let files = |kind: &str, texts: &[&str]| -> Vec<PathBuf> {
            texts
                .iter()
                .enumerate()
                .map(|(at, text)| write(format!("halted-{kind}-{at}.txt"), text))
                .collect()
        };
        let (portable, per_user) = (files("portable", portable), files("per-user", per_user));
        let halt = rel::AfterHalt {
            back_to: BEFORE,
            portable: &portable,
            per_user: &per_user,
        };
        rel::linux_update_check_problems(
            repo,
            Some(to.0),
            LINUX,
            to.1,
            one.as_deref(),
            two.as_deref(),
            Some(&halt),
        )
    }

    /// After a halt two releases have copies out: the one the halt went back to, which the channel offers, and the
    /// one that was halted. The fix is asked for the update from each, for both kinds of copy.
    #[test]
    fn test_the_fix_after_a_halt_is_asked_for_the_update_from_both_releases() {
        // the texts here are those of a real run, but for the builds and the program
        assert_eq!(
            evidence("portable", FROM, FROM_BINARY, TO).replace(&"3f".repeat(32), HALTED_BINARY),
            EVIDENCE[0].1
        );
        let repo = books_after_halt(&[VARIANT, LINUX]);
        let (good, halted) = fix_evidence();
        let both = [Some(good[0].as_str()), Some(good[1].as_str())];
        let (portable, per_user) = (halted[0].as_str(), halted[1].as_str());
        let asked = |good: [Option<&str>; 2], portable: &[&str], per_user: &[&str]| {
            after_halt(repo.path(), (FIX, FIX_BUILD), good, portable, per_user)
        };
        assert_eq!(asked(both, &[portable], &[per_user]), Vec::<String>::new());
        // the copies that never took the halted release
        assert_eq!(
            asked([None, None], &[portable], &[per_user]),
            no_evidence(BEFORE, FROM, LINUX)
        );
        // the copies that took it before it was halted
        let no_halted = [
            ("--halted-update-check", ""),
            ("--halted-per-user-update-check", " --per-user"),
        ]
        .map(|(option, flag)| {
            format!(
                "no {option} for Thoron {NEW}: docs/perf/follow-up/{NEW}.json names {LINUX}, so the copies that \
                     took Thoron {NEW} before it was halted would be offered this release. Run thoron-qa-linux \
                     linux-browser-update-check --archive <this build's portable .tar.xz> --previous \
                     <thoron-{TO}-{LINUX}-portable.tar.xz> --deb <the .deb of Thoron {NEW}> --manifest-key <key \
                     file>{flag} --evidence <file> and give the file with {option}"
            )
        });
        assert_eq!(asked(both, &[], &[]), no_halted);
        assert_eq!(asked(both, &[portable], &[]), std::slice::from_ref(&no_halted[1]));
        assert_eq!(asked(both, &[], &[per_user]), std::slice::from_ref(&no_halted[0]));
    }

    /// Without the manifest of the release that was halted nothing says that there was a halt: the release before is
    /// the newest record, as for any release.
    #[test]
    fn test_without_a_halt_the_release_before_is_the_newest_record() {
        let repo = books_after_halt(&[VARIANT, LINUX]);
        let (good, halted) = fix_evidence();
        let asked = |texts: &[String; 2]| {
            let tmp = Temp::new("linux-update-no-halt");
            let files = ["portable.txt", "per-user.txt"].map(|name| tmp.join(name));
            for (file, text) in files.iter().zip(texts) {
                fs::write(file, text).unwrap();
            }
            rel::linux_update_check_problems(
                repo.path(),
                Some(FIX),
                LINUX,
                FIX_BUILD,
                Some(&files[0]),
                Some(&files[1]),
                None,
            )
        };
        assert_eq!(asked(&halted), Vec::<String>::new());
        // the build, the package and the program of each file are another release's
        let another = |option: &str, file: &str| {
            [
                format!(
                    "says \"From: {FROM}\", not \"From: {TO}\" (the build of Thoron {NEW}, \
                     docs/perf/follow-up/{NEW}.json)"
                ),
                format!(
                    "says \"Previous package: thoron-{FROM}-{LINUX}-portable.tar.xz\", not \"Previous package: \
                     thoron-{TO}-{LINUX}-portable.tar.xz\" (the portable package of Thoron {NEW})"
                ),
                format!(
                    "says \"previous_binary_sha256: {FROM_BINARY}\", not \"previous_binary_sha256: \
                     {HALTED_BINARY}\" (the program of Thoron {NEW}, docs/perf/follow-up/{NEW}.json)"
                ),
            ]
            .map(|said| format!("{option} {file} {said}"))
        };
        assert_eq!(
            asked(&good),
            [
                another("--update-check", "portable.txt"),
                another("--per-user-update-check", "per-user.txt")
            ]
            .concat()
        );
    }

    /// Which release an evidence is of is read from the evidence, not from the option it is given with: the run
    /// from the halted release does not stand for the release the channel offers, nor the other way round.
    #[test]
    fn test_the_evidence_of_one_release_does_not_stand_for_the_other() {
        let repo = books_after_halt(&[VARIANT, LINUX]);
        let (good, halted) = fix_evidence();
        let (good, halted) = (
            good.each_ref().map(String::as_str),
            halted.each_ref().map(String::as_str),
        );
        let asked = |good: [Option<&str>; 2], portable: &[&str]| {
            after_halt(repo.path(), (FIX, FIX_BUILD), good, portable, &[halted[1]])
        };
        // the halted release's evidence in the place of the good release's
        assert_eq!(
            asked([Some(halted[0]), Some(good[1])], &[halted[0]]),
            [
                format!(
                    "--update-check portable.txt says \"From: {TO}\", not \"From: {FROM}\" (the build of Thoron \
                     {BEFORE}, docs/perf/follow-up/{BEFORE}.json)"
                ),
                format!(
                    "--update-check portable.txt says \"Previous package: thoron-{TO}-{LINUX}-portable.tar.xz\", not \
                     \"Previous package: thoron-{FROM}-{LINUX}-portable.tar.xz\" (the portable package of Thoron \
                     {BEFORE})"
                ),
                format!(
                    "--update-check portable.txt says \"previous_binary_sha256: {HALTED_BINARY}\", not \
                     \"previous_binary_sha256: {FROM_BINARY}\" (the program of Thoron {BEFORE}, \
                     docs/perf/follow-up/{BEFORE}.json)"
                ),
            ]
        );
        // the good release's evidence in the place of the halted release's: it is of no release that was halted,
        // and the one that was is still asked for
        let found = asked([Some(good[0]), Some(good[1])], &[good[0]]);
        assert_eq!(found.len(), 2, "{found:?}");
        assert_eq!(
            found[0],
            format!(
                "--halted-update-check halted-portable-0.txt started from build {FROM}, which is of no release that \
                 was halted (Thoron {NEW} is build {TO})"
            )
        );
        assert!(
            found[1].starts_with(&format!("no --halted-update-check for Thoron {NEW}: ")),
            "{found:?}"
        );
    }

    /// One run is the evidence of one release and one kind of copy: a second file for the same release is not a
    /// second proof, a file that does not say where it started from is of no release, and each file is read as the
    /// evidence of any release is.
    #[test]
    fn test_each_halted_release_has_one_evidence_of_each_kind() {
        let repo = books_after_halt(&[VARIANT, LINUX]);
        let (good, halted) = fix_evidence();
        let both = [Some(good[0].as_str()), Some(good[1].as_str())];
        let (portable, per_user) = (halted[0].as_str(), halted[1].as_str());
        let asked = |portable: &[&str]| after_halt(repo.path(), (FIX, FIX_BUILD), both, portable, &[per_user]);
        assert_eq!(
            asked(&[portable, portable]),
            [format!(
                "--halted-update-check is given 2 times for Thoron {NEW} (halted-portable-0.txt, \
                 halted-portable-1.txt): one run is its evidence"
            )]
        );
        // no line that says where it started from, and two of them
        let started = format!("From: {TO}\n");
        for text in [
            portable.replace(&started, ""),
            portable.replace(&started, &format!("{started}From: {FROM}\n")),
        ] {
            let found = asked(&[text.as_str()]);
            assert_eq!(found.len(), 2, "{found:?}");
            assert_eq!(
                found[0],
                "--halted-update-check halted-portable-0.txt has not one line \"From: \", so the release it started \
                 from is not known"
            );
            assert!(
                found[1].starts_with(&format!("no --halted-update-check for Thoron {NEW}: ")),
                "{found:?}"
            );
        }
        // a run that failed, and the run of the other kind of copy
        let failed = portable.replace(PASSED, "LINUX BROWSER UPDATE CHECK: FAILED (1 problem(s))");
        assert_eq!(
            asked(&[failed.as_str()]),
            [
                "--halted-update-check halted-portable-0.txt is of a check that failed (\"LINUX BROWSER UPDATE CHECK: \
              FAILED (1 problem(s))\")"
            ]
        );
        assert_eq!(
            asked(&[per_user]),
            ["--halted-update-check halted-portable-0.txt says \"Copy: per-user\", not \"Copy: portable\" (the copy \
              --halted-update-check is for)"]
        );
        // a file that is not there
        let missing = [repo.path().join("missing.txt")];
        let halt = rel::AfterHalt {
            back_to: BEFORE,
            portable: &missing,
            per_user: &[],
        };
        let found = rel::linux_update_check_problems(repo.path(), Some(FIX), LINUX, FIX_BUILD, None, None, Some(&halt));
        assert!(
            found.contains(&"--halted-update-check missing.txt could not be read (FileNotFoundError)".to_string()),
            "{found:?}"
        );
    }

    /// A fix that was halted too leaves two halted releases, and copies of each: every one of them is asked for,
    /// and each file is of the release whose build it started from, in whatever order the files are given.
    #[test]
    fn test_every_release_that_was_halted_is_asked_for() {
        let repo = books_after_halt(&[VARIANT, LINUX]);
        // Thoron 0.1.15, the first fix, was halted as well: the channel is still back on Thoron 0.1.13
        let first_fix = "ef".repeat(32);
        released_with(repo.path(), FIX, FIX_BUILD, &[LINUX], &[(LINUX, &first_fix)]);
        let to = ("0.1.16", "160.0.8195.8004");
        let from =
            |build: &str, program: &str| ["portable", "per-user"].map(|copy| evidence(copy, build, program, to.1));
        let (good, one, two) = (
            from(FROM, FROM_BINARY),
            from(TO, HALTED_BINARY),
            from(FIX_BUILD, &first_fix),
        );
        let asked = |portable: &[&str]| {
            after_halt(
                repo.path(),
                to,
                [Some(good[0].as_str()), Some(good[1].as_str())],
                portable,
                &[one[1].as_str(), two[1].as_str()],
            )
        };
        assert_eq!(asked(&[two[0].as_str(), one[0].as_str()]), Vec::<String>::new());
        let found = asked(&[one[0].as_str()]);
        assert_eq!(found.len(), 1, "{found:?}");
        assert!(
            found[0].starts_with(&format!(
                "no --halted-update-check for Thoron {FIX}: docs/perf/follow-up/{FIX}.json names {LINUX}"
            )),
            "{found:?}"
        );
        // a file of neither says which releases were halted
        let other = evidence("portable", "160.0.8195.7000", FROM_BINARY, to.1);
        assert_eq!(
            asked(&[one[0].as_str(), two[0].as_str(), other.as_str()]),
            [format!(
                "--halted-update-check halted-portable-2.txt started from build 160.0.8195.7000, which is of no \
                 release that was halted (Thoron {NEW} is build {TO}, Thoron {FIX} is build {FIX_BUILD})"
            )]
        );
    }

    /// A halted release that was not made for the variant left no copy of it: the fix is asked for the update from
    /// the release the halt went back to alone. And a variant whose first release was the halted one has copies of
    /// that release only.
    #[test]
    fn test_a_halt_asks_for_the_releases_that_had_the_variant() {
        let (good, halted) = fix_evidence();
        let both = [Some(good[0].as_str()), Some(good[1].as_str())];
        let (portable, per_user) = (halted[0].as_str(), halted[1].as_str());
        let to = (FIX, FIX_BUILD);
        // the halted release was a Windows release
        let repo = books_after_halt(&[VARIANT]);
        assert_eq!(after_halt(repo.path(), to, both, &[], &[]), Vec::<String>::new());
        assert_eq!(
            after_halt(repo.path(), to, both, &[portable], &[]),
            [format!(
                "--halted-update-check halted-portable-0.txt started from build {TO}, which is of no release that was \
                 halted (none of them names {LINUX})"
            )]
        );
        // the variant's first release was the one that was halted
        let repo = Temp::new("linux-update-first-halted");
        let win = "ab".repeat(32);
        released_with(repo.path(), BEFORE, FROM, &[VARIANT], &[(VARIANT, &win)]);
        released_with(
            repo.path(),
            NEW,
            TO,
            &[VARIANT, LINUX],
            &[(VARIANT, &win), (LINUX, HALTED_BINARY)],
        );
        assert_eq!(
            after_halt(repo.path(), to, [None, None], &[portable], &[per_user]),
            Vec::<String>::new()
        );
        assert_eq!(
            after_halt(repo.path(), to, [Some(portable), None], &[portable], &[per_user]),
            [format!(
                "evidence of an update is given with --update-check or --per-user-update-check, but no record up to \
                 Thoron {BEFORE} names {LINUX}: after a halt these two are of the update from the release the halt \
                 went back to, which had no copy of this variant. Give the evidence of the update from a release \
                 that was halted with --halted-update-check and --halted-per-user-update-check"
            )]
        );
    }

    /// The fix after a halt through `prepare` (ROADMAP P3.23, P3.29). A halt has the content of the release it went
    /// back to, so what shows it to be one is the manifest it replaced: without that, a manifest older than the
    /// newest record is refused, and the good release's own manifest does not pass for a halt.
    #[test]
    fn test_the_fix_after_a_halt_goes_out_with_the_proof_of_the_halt() {
        let (good, halted, fix) = ("0.1.10", "0.1.11", "0.1.12");
        let fix_build = "158.0.8127.4600";
        let f = ReleaseFixture::new();
        *f.tags.borrow_mut() = vec!["v0.1.5".into(), "v0.1.9".into()];
        // the Linux build `build` of Thoron `thoron`, whose program is its own: that program's SHA-256
        let built = |build: &str, thoron: &str| {
            linux_build(&f, build, thoron);
            let mut files = package_files();
            let program = files.iter().find(|(name, _)| name == PROGRAM).unwrap().1.clone();
            set(
                &mut files,
                PROGRAM,
                Some([program, format!("Thoron {thoron}").into_bytes()].concat()),
            );
            write_deb(&f, build, &files);
            f.binary_on("linux")
        };
        // the evidence of a run that passed, from the build `from`, whose program is `program`, to the build `to`,
        // which is the one in the out folder, on a package with that folder's updater: the option with its file
        let written = |option: &str, from: &str, program: &str, to: &str| {
            let copy = if option.contains("per-user") {
                "per-user"
            } else {
                "portable"
            };
            let file = f.root().join(format!("{}-from-{from}.txt", &option[2..]));
            let text = format!(
                "Linux update check (thoron-qa-linux linux-browser-update-check)\nCopy: {copy}\nVariant: {LINUX}\n\
                 Build: {to}\nFrom: {from}\nbinary_sha256: {}\nupdater_sha256: {}\n\
                 previous_binary_sha256: {program}\nPrevious package: thoron-{from}-{LINUX}-portable.tar.xz\n\
                 {PASSED}\n",
                f.binary_on("linux"),
                f.updater()
            );
            fs::write(&file, text).unwrap();
            argv![option, file]
        };
        // prepare of the build `build`, `days` after the first release, whose --previous is `last`
        let prepare =
            |manifest: &[&[String]], evidence: &[&[String]], dist: &Path, build: &str, last: &str, days: i64| {
                let mut args = f.with_manifest(&manifest.concat());
                args.extend(evidence.concat());
                let given = Prep {
                    previous: Some(last.into()),
                    clock: Some(now() + days * DAY),
                    ..linux(dist, build)
                };
                f.prepare_with(&args, given, |_| {})
            };
        // the good release: the variant's first
        let good_program = built(BUILD, good);
        let of_good = f.dist.with_file_name("dist-good");
        let (code, out, err) = f.prepare_with(&f.with_manifest(&[]), linux(&of_good, BUILD), |_| {});
        assert_eq!(code, 0, "{out}{err}");
        released_with(&f.repo, good, BUILD, &[LINUX], &[(LINUX, &good_program)]);
        f.tags.borrow_mut().push(format!("v{good}"));
        let follows_good = argv!["--previous-manifest", of_good.join("update.json")];
        // the release that is halted, a day later
        let halted_program = built(NEXT_BUILD, halted);
        let from_good = ["--update-check", "--per-user-update-check"]
            .map(|option| written(option, BUILD, &good_program, NEXT_BUILD));
        let of_halted = f.dist.with_file_name("dist-halted");
        let (code, out, err) = prepare(
            &[&follows_good],
            &[&from_good[0], &from_good[1]],
            &of_halted,
            NEXT_BUILD,
            BUILD,
            1,
        );
        assert_eq!(code, 0, "{out}{err}");
        released_with(&f.repo, halted, NEXT_BUILD, &[LINUX], &[(LINUX, &halted_program)]);
        f.tags.borrow_mut().push(format!("v{halted}"));
        let was_halted = argv!["--halted", of_halted.join("update.json")];
        // the halt, the day after: the good release as it was published, in a manifest above the halted release's
        let halt = f.root().join("update-halt.json");
        let made = mf::halt(
            &f.manifest(Some(&of_halted)).0,
            &f.manifest(Some(&of_good)).0,
            now() + 2 * DAY,
            &hosts(),
            30,
        )
        .unwrap();
        fs::write(&halt, made).unwrap();
        let follows_halt = argv!["--previous-manifest", halt];
        // the fix, and its evidence: the update from the good release, the update from the halted one with the
        // options of a halt, and that one as a release gives it that follows a release that was not halted
        let fix_program = built(fix_build, fix);
        assert!(fix_program != halted_program && halted_program != good_program);
        let from_the_good = ["--update-check", "--per-user-update-check"]
            .map(|option| written(option, BUILD, &good_program, fix_build));
        let from_the_halted = ["--halted-update-check", "--halted-per-user-update-check"]
            .map(|option| written(option, NEXT_BUILD, &halted_program, fix_build));
        let as_any_release = ["--update-check", "--per-user-update-check"]
            .map(|option| written(option, NEXT_BUILD, &halted_program, fix_build));
        let all: [&[String]; 4] = [
            &from_the_good[0],
            &from_the_good[1],
            &from_the_halted[0],
            &from_the_halted[1],
        ];
        let plain: [&[String]; 2] = [&as_any_release[0], &as_any_release[1]];
        // what prepare says of the fix, which is refused: each of `lines` is in it, and it counts `count` problems
        let refused = |manifest: &[&[String]], evidence: &[&[String]], lines: &[String], count: usize| {
            let (code, out, err) = prepare(manifest, evidence, &f.dist, fix_build, NEXT_BUILD, 3);
            assert_eq!(code, 1, "{out}{err}");
            for line in lines {
                assert!(err.contains(&format!("release: {line}")), "{line} in {err}");
            }
            assert_eq!(
                out,
                format!("release: {count} problem(s); nothing was packaged\n"),
                "{err}"
            );
            f.assert_nothing_packaged(None);
        };
        let older = format!(
            "update: the manifest before this one (--previous-manifest) is of Thoron {good}, and the newest record of \
             an earlier version is of Thoron {halted}. After a halt of Thoron {halted}, give the manifest the halt \
             replaced with --halted; otherwise this is not the channel's current manifest\n"
        );
        // Thoron 0.1.11 was not halted, and the manifest of the release before it is given by mistake: it reads as
        // a halt would, and nothing is packaged
        refused(&[&follows_good], &plain, std::slice::from_ref(&older), 1);
        // it does not pass for a halt of Thoron 0.1.11 either: a halt is above the manifest it replaced
        let no_halt = "update manifest: the manifest before this one (--previous-manifest) is not a halt of the one \
                       --halted names: ";
        refused(
            &[&follows_good, &was_halted],
            &all,
            &[format!("{no_halt}serial: "), format!("{no_halt}published: ")],
            2,
        );
        // the halt, given as the manifest of any release
        refused(&[&follows_halt], &plain, std::slice::from_ref(&older), 1);
        // the halt with its proof, and the evidence of a release that follows one that was not halted: that is the
        // update of the halted release's copies, given where the good release's is asked
        let of_the_halted = |option: &str| {
            [
                format!(
                    "says \"From: {NEXT_BUILD}\", not \"From: {BUILD}\" (the build of Thoron {good}, \
                     docs/perf/follow-up/{good}.json)"
                ),
                format!(
                    "says \"Previous package: thoron-{NEXT_BUILD}-{LINUX}-portable.tar.xz\", not \"Previous \
                     package: thoron-{BUILD}-{LINUX}-portable.tar.xz\" (the portable package of Thoron {good})"
                ),
                format!(
                    "says \"previous_binary_sha256: {halted_program}\", not \"previous_binary_sha256: \
                     {good_program}\" (the program of Thoron {good}, docs/perf/follow-up/{good}.json)"
                ),
            ]
            .map(|said| format!("update: {option} {}-from-{NEXT_BUILD}.txt {said}\n", &option[2..]))
        };
        refused(
            &[&follows_halt, &was_halted],
            &plain,
            &[
                of_the_halted("--update-check").as_slice(),
                of_the_halted("--per-user-update-check").as_slice(),
                &[
                    format!("update: no --halted-update-check for Thoron {halted}: "),
                    format!("update: no --halted-per-user-update-check for Thoron {halted}: "),
                ],
            ]
            .concat(),
            8,
        );
        // the update from the good release alone: the copies that took the halted release are asked for too
        refused(
            &[&follows_halt, &was_halted],
            &[&from_the_good[0], &from_the_good[1]],
            &[
                format!(
                    "update: no --halted-update-check for Thoron {halted}: docs/perf/follow-up/{halted}.json names \
                     {LINUX}, so the copies that took Thoron {halted} before it was halted would be offered this \
                     release. "
                ),
                format!("update: no --halted-per-user-update-check for Thoron {halted}: "),
            ],
            2,
        );
        // the good release's own manifest as the one the halt replaced: the halt is no halt of it, and the release
        // it names is not the newest
        refused(
            &[&follows_halt, &argv!["--halted", of_good.join("update.json")]],
            &all,
            &[
                format!("{no_halt}version: a halt names an earlier release than the current {BUILD} (Thoron {good})"),
                format!(
                    "update: the release that was halted (--halted) is Thoron {good}, and the newest record of an \
                     earlier version is of Thoron {halted}: "
                ),
            ],
            2,
        );
        // the updater is built again after every one of these runs: the .deb and its program stay as they were, and
        // each of the six files is of a package that does not ship. The two of the fix's own update are written
        // here, of the updater as it was: the fixture writes its own of the out folder as it is then
        let own_before = [
            ("--own-update-check", "portable"),
            ("--own-per-user-update-check", "per-user"),
        ]
        .map(|(option, copy)| {
            let file = f.root().join(format!("{}-before.txt", &option[2..]));
            fs::write(&file, own(copy, fix_build, &fix_program)).unwrap();
            argv![option, file]
        });
        fs::write(
            f.out.join("thoron_update"),
            [linux_updater(), b"built again".to_vec()].concat(),
        )
        .unwrap();
        let mut args = f.with_manifest(&[follows_halt.clone(), was_halted.clone()].concat());
        args.extend(all.concat());
        args.extend(own_before.concat());
        let mut given = Prep {
            previous: Some(NEXT_BUILD.into()),
            clock: Some(now() + 3 * DAY),
            ..linux(&f.dist, fix_build)
        };
        given
            .without
            .extend(["--own-update-check", "--own-per-user-update-check"]);
        let (code, out, err) = f.prepare_with(&args, given, |_| {});
        assert_eq!(code, 1, "{out}{err}");
        for (option, name) in [
            ("--update-check", format!("update-check-from-{BUILD}.txt")),
            (
                "--per-user-update-check",
                format!("per-user-update-check-from-{BUILD}.txt"),
            ),
            (
                "--halted-update-check",
                format!("halted-update-check-from-{NEXT_BUILD}.txt"),
            ),
            (
                "--halted-per-user-update-check",
                format!("halted-per-user-update-check-from-{NEXT_BUILD}.txt"),
            ),
            ("--own-update-check", "own-update-check-before.txt".to_string()),
            (
                "--own-per-user-update-check",
                "own-per-user-update-check-before.txt".to_string(),
            ),
        ] {
            let line = format!(
                "release: evidence: {option} {name} was taken on a package with another thoron_update (its \
                 updater_sha256 is not that of the one packaged here): make the portable package with this updater \
                 (thoron-release portable-linux build --updater) and run the check again on it\n"
            );
            assert!(err.contains(&line), "{line} in {err}");
        }
        assert_eq!(out, "release: 6 problem(s); nothing was packaged\n", "{err}");
        f.assert_nothing_packaged(None);
        fs::write(f.out.join("thoron_update"), linux_updater()).unwrap();
        // with all of it the fix goes out: its manifest follows the halt, and is above the release that was halted
        let of_fix = f.dist.with_file_name("dist-fix");
        let (code, out, err) = prepare(&[&follows_halt, &was_halted], &all, &of_fix, fix_build, NEXT_BUILD, 3);
        assert_eq!(code, 0, "{out}{err}");
        let verified = |dist: &Path| {
            let (raw, signature) = f.manifest(Some(dist));
            mf::verify(&raw, &signature, &f.public, &hosts()).unwrap()
        };
        let (data, bad) = (verified(&of_fix), verified(&of_halted));
        let halt = mf::parse(&fs::read(&halt).unwrap(), &hosts()).unwrap();
        assert_eq!(mf::succession_problems(&data, &halt), Vec::<String>::new());
        assert_eq!(mf::after_halt_problems(&data, &bad), Vec::<String>::new());
        assert_eq!(
            (
                data.get("version").and_then(Json::as_str),
                data.get("thoron_version").and_then(Json::as_str)
            ),
            (Some(fix_build), Some(fix))
        );
        // the .deb of the fix is made again under its number: none of the four files is of the program that would
        // ship, those of the halted release no more than the other two (ROADMAP Q.16)
        let mut files = package_files();
        let mut again = files.iter().find(|(name, _)| name == PROGRAM).unwrap().1.clone();
        again.extend(b"made again");
        set(&mut files, PROGRAM, Some(again));
        write_deb(&f, fix_build, &files);
        assert_ne!(f.binary_on("linux"), fix_program);
        let another = |option: &str, from: &str| {
            format!(
                "evidence: {option} {}-from-{from}.txt was taken on another build (its binary_sha256 is not this \
                 build's): run it again on this build (on Windows, on the Chrome-bin copy that ships, not the out \
                 dir's)\n",
                &option[2..]
            )
        };
        refused(
            &[&follows_halt, &was_halted],
            &all,
            &[
                another("--update-check", BUILD),
                another("--per-user-update-check", BUILD),
                another("--halted-update-check", NEXT_BUILD),
                another("--halted-per-user-update-check", NEXT_BUILD),
            ],
            4,
        );
    }

    /// The per-user install is a Linux copy: its option on a Windows release is refused, not passed over.
    #[test]
    fn test_the_per_user_evidence_is_refused_for_a_windows_release() {
        let f = ReleaseFixture::new();
        let file = f.root().join("per-user.txt");
        fs::write(&file, stamped("", &f.binary())).unwrap();
        let (code, out, err) = f.prepare(&argv!["--per-user-update-check", file]);
        assert_eq!(code, 1, "{out}{err}");
        assert!(
            err.contains(
                "release: update: --per-user-update-check is for a Linux release; a Windows one takes \
                 --installed-update-check\n"
            ),
            "{err}"
        );
        assert_eq!(out, "release: 1 problem(s); nothing was packaged\n");
        f.assert_nothing_packaged(None);
    }
}

/// ROADMAP P3.23: a Linux release has an update manifest, as a Windows release has. A portable copy and a per-user
/// install take the variant's `portable` package, the .zip of the version folder; the .deb is its `installed`
/// package, which APT updates.
mod linux_manifest_tests {
    use super::super::elf_check::elf64;
    use super::linux_update_check_gate_tests::no_evidence;
    use super::*;
    use crate::release::follow_up as fu;

    pub const LINUX: &str = "linux-x64-avx2";

    fn deb(build: &str) -> String {
        format!("thoron-{build}-{LINUX}.deb")
    }

    fn update_zip(build: &str) -> String {
        format!("thoron-{build}-{LINUX}-update.zip")
    }

    fn url(thoron: &str, name: &str) -> String {
        format!("https://github.com/{GH_REPO}/releases/download/v{thoron}/{name}")
    }

    /// The fixture's tree as the Linux build `build` of Thoron `thoron`: its .deb and its updater are in the out
    /// folder, and the build record names the Linux variant.
    pub fn linux_build(f: &ReleaseFixture, build: &str, thoron: &str) {
        f.set_version(build, Some(thoron));
        f.record(vec![
            ("variant", str_value(LINUX)),
            ("source_tag", str_value(&format!("v{thoron}"))),
            ("chromium_tag", str_value(&crate::version::split(build).unwrap().0)),
        ]);
        write_deb(f, build, &package_files());
        fs::write(f.out.join("thoron_update"), linux_updater()).unwrap();
    }

    pub const PROGRAM: &str = "opt/kuchisofts/thoron/thoron";
    const LIBRARY: &str = "opt/kuchisofts/thoron/libEGL.so";
    const STRINGS: &str = "opt/kuchisofts/thoron/locales/en-US.pak";
    const LOADER: &str = "/lib64/ld-linux-x86-64.so.2";

    /// What the fixture's Linux package installs: the files of the portable tool's tests, with English strings
    /// that name Thoron, as a real build's.
    pub fn package_files() -> Vec<(String, Vec<u8>)> {
        let mut files = the_deb();
        set(&mut files, STRINGS, Some(branded_pak()));
        files
    }

    /// The package's file `name` with other bytes, added when it is not there, or taken out (None).
    pub fn set(files: &mut Vec<(String, Vec<u8>)>, name: &str, data: Option<Vec<u8>>) {
        files.retain(|(n, _)| n != name);
        files.extend(data.map(|data| (name.to_string(), data)));
    }

    /// The .deb of `build` in the out folder, which holds the .deb of one build.
    pub fn write_deb(f: &ReleaseFixture, build: &str, files: &[(String, Vec<u8>)]) {
        for old in rel::glob(&f.out, "thoron-browser_*.deb") {
            fs::remove_file(old).unwrap();
        }
        fs::write(
            f.out.join(format!("thoron-browser_{build}_AVX2.deb")),
            deb_with(files, build, &[], &[]),
        )
        .unwrap();
    }

    /// A Linux build whose package holds `name` with other bytes (None: without it), or whose updater, the file
    /// `thoron_update` of the out folder, is other bytes.
    fn linux_build_with(name: &str, data: Option<Vec<u8>>) -> ReleaseFixture {
        let f = ReleaseFixture::new();
        linux_build(&f, BUILD, THORON);
        if name == "thoron_update" {
            fs::write(f.out.join(name), data.expect("an updater")).unwrap();
        } else {
            let mut files = package_files();
            set(&mut files, name, data);
            write_deb(&f, BUILD, &files);
        }
        f
    }

    /// `prepare` of the fixture's Linux build with a manifest key says each of `lines` and packages nothing; what
    /// it said.
    fn not_packaged(f: &ReleaseFixture, lines: &[&str]) -> (String, String) {
        let (code, out, err) = f.prepare_with(&f.with_manifest(&[]), linux(&f.dist, BUILD), |_| {});
        assert_eq!(code, 1, "{out}{err}");
        for line in lines {
            assert!(err.contains(&format!("release: {line}\n")), "{line} in {err}");
        }
        assert!(out.contains("nothing was packaged"), "{out}");
        f.assert_nothing_packaged(None);
        (out, err)
    }

    /// The same, and `lines` are all it says: nothing else stops this build.
    fn only(f: &ReleaseFixture, lines: &[&str]) {
        let (out, err) = not_packaged(f, lines);
        assert!(
            out.contains(&format!("release: {} problem(s); nothing was packaged", lines.len())),
            "{out}{err}"
        );
    }

    /// A build that trusts the updater's published test key takes an update anyone signs with it. The key is
    /// looked for in every file the package installs and in the updater the portable package adds.
    #[test]
    fn test_a_linux_build_that_trusts_the_updater_s_test_key_is_not_packaged() {
        let with_key = |data: Vec<u8>| Some([data, rel::TEST_UPDATE_KEY.to_vec()].concat());
        for (name, data) in [
            (PROGRAM, elf64(62, Some(LOADER))),
            (LIBRARY, elf64(62, None)),
            ("opt/kuchisofts/thoron/resources.pak", b"PAK".to_vec()),
            ("thoron_update", elf64(62, None)),
        ] {
            let f = linux_build_with(name, with_key(data));
            only(
                &f,
                &[&format!(
                    "browser: {name} trusts the updater's test key: it is a build for tests"
                )],
            );
        }
        // the gate reads what it is given: a package and an updater without the key have no problem
        let good = ReleaseFixture::new();
        linux_build(&good, BUILD, THORON);
        assert_eq!(
            rel::linux_browser_problems(&package_files(), &good.out.join("thoron_update")),
            Vec::<String>::new()
        );
        // an updater that is not there cannot be judged
        assert_eq!(
            rel::linux_browser_problems(&package_files(), &good.out.join("no-such-updater")),
            ["no-such-updater cannot be read"]
        );
    }

    #[test]
    fn test_a_linux_build_whose_strings_do_not_name_thoron_is_not_packaged() {
        let named = "the product is not named Thoron (run upstream's string step and thoron-identity)";
        // upstream's string step did not run: the package of the portable tool's tests, as it is
        let f = linux_build_with(STRINGS, Some(b"PAK".to_vec()));
        only(
            &f,
            &[
                &format!("browser: en-US.pak lacks 'About Thoron': {named}"),
                &format!("browser: en-US.pak lacks 'Thoron is up to date': {named}"),
                &format!("browser: en-US.pak lacks 'Relaunch Thoron to finish updating': {named}"),
            ],
        );
        let chromium = [branded_pak(), b"\0About Chromium\0Based on Thoron".to_vec()].concat();
        let f = linux_build_with(STRINGS, Some(chromium));
        only(
            &f,
            &[
                "browser: en-US.pak holds 'Based on Thoron': the About page must say 'Based on Chromium'",
                "browser: en-US.pak holds 'About Chromium': the product is still named Chromium",
            ],
        );
        // no strings to read is a problem, never a pass
        let f = linux_build_with(STRINGS, None);
        only(
            &f,
            &[&format!(
                "browser: {STRINGS} is not in the package, so its product name cannot be checked"
            )],
        );
    }

    /// ROADMAP P2b.1 on Linux: what `thoron-release elf-check --deb` says of the package, and of the updater.
    #[test]
    fn test_a_linux_package_with_a_program_of_another_processor_is_not_packaged() {
        let f = linux_build_with(LIBRARY, Some(elf64(183, None)));
        only(&f, &[&format!("programs: {LIBRARY}: built for AArch64, not x86-64")]);
        let f = linux_build_with(PROGRAM, Some(elf64(62, Some("/lib/ld-linux-aarch64.so.1"))));
        only(
            &f,
            &[&format!(
                "programs: {PROGRAM}: names the loader /lib/ld-linux-aarch64.so.1, not {LOADER}"
            )],
        );
        let f = linux_build_with("thoron_update", Some(elf64(183, None)));
        only(&f, &["programs: thoron_update: built for AArch64, not x86-64"]);
        let f = linux_build_with("thoron_update", Some(b"#!/bin/sh\n".to_vec()));
        only(&f, &["programs: thoron_update: not an ELF file"]);
        // an ARM64 release asks for ARM64 programs
        let x64 = package_files();
        let updater = f.out.join("no-such-updater");
        assert_eq!(
            rel::linux_programs_problems(&x64, LINUX, &updater),
            Vec::<String>::new()
        );
        let found = rel::linux_programs_problems(&x64, "linux-arm64-armv8", &updater);
        assert!(
            found.contains(&format!("{PROGRAM}: built for x86-64, not AArch64")),
            "{found:?}"
        );
    }

    /// The updater is a build target of its own and holds no version: built before the version was raised, it is
    /// the release before's.
    #[test]
    fn test_a_linux_updater_built_before_the_version_was_raised_is_not_packaged() {
        let f = ReleaseFixture::new();
        linux_build(&f, BUILD, THORON);
        // the fixture raised the version an hour ago
        set_written(&f.out.join("thoron_update"), -7200);
        // a Linux build has no launcher to build: the line names the updater's target, as the Linux build does
        only(
            &f,
            &[
                "programs: thoron_update was built before the version was raised (chrome/VERSION is newer): delete \
               the built one from the out dir, then build components/thoron_update:thoron_update_cli (a build \
               that finds nothing changed leaves the old file), and take the reports again with them",
            ],
        );
    }

    /// The record of the earlier release Thoron `thoron`, made for `variants`, which owes nothing more: what the
    /// repository holds once a release's follow-up is on record. It names no binaries, as one made before Q.16.
    fn released_before(f: &ReleaseFixture, thoron: &str, variants: &[&str]) {
        released_with(&f.repo, thoron, BUILD, variants, &[]);
    }

    /// The same for the release's build `build`, with the SHA-256 of its `binaries` by variant.
    pub fn released_with(repo: &Path, thoron: &str, build: &str, variants: &[&str], binaries: &[(&str, &str)]) {
        let mut record = fu::Record::new(thoron, build);
        for variant in variants {
            record.take(repo, variant, &|_| None).unwrap();
        }
        for (variant, hash) in binaries {
            record.binaries.insert(variant.to_string(), hash.to_string());
        }
        let owed: Vec<_> = record
            .items
            .iter()
            .map(|item| (item.kind, item.variant.clone()))
            .collect();
        for (n, (kind, variant)) in owed.iter().enumerate() {
            let passed = fu::State::Passed {
                summary: "passed".into(),
                sha256: format!("{:064x}", n + 1),
            };
            record.set(fu::kind(kind).unwrap(), variant.as_deref(), passed);
        }
        fu::write(repo, &record).unwrap();
    }

    /// Whether copies of a variant have a release to update from is the repository's to say, not an argument's:
    /// the record of what a release owes names the variants it was made for. The manifest a person gives may be
    /// the Windows folder's of a release that had Linux too, or none at all (--first-manifest): a record of an
    /// earlier version that names the variant asks for the evidence of the update either way. The record of the version that is
    /// prepared does not count: the other platform's prepare may have written it, and a prepare is repeated.
    #[test]
    fn test_a_linux_release_is_held_to_the_records_of_the_releases_before_it() {
        let (before, thoron) = ("0.1.10", "0.1.11");
        let f = ReleaseFixture::new();
        *f.tags.borrow_mut() = vec!["v0.1.5".into(), "v0.1.9".into()];
        // the Windows folder of the release before: its manifest names no Linux variant
        f.set_version(BUILD, Some(before));
        let of_windows = f.dist.with_file_name("dist-before-windows");
        let (code, out, err) = f.prepare_with(
            &f.with_manifest(&[]),
            Prep {
                dist: Some(of_windows.clone()),
                ..Prep::default()
            },
            |_| {},
        );
        assert_eq!(code, 0, "{out}{err}");
        f.tags.borrow_mut().push(format!("v{before}"));
        linux_build(&f, NEXT_BUILD, thoron);
        let prepare = |args: &[String], dist: &Path| {
            f.prepare_with(
                args,
                Prep {
                    previous: Some(BUILD.into()),
                    clock: Some(now() + DAY),
                    ..linux(dist, NEXT_BUILD)
                },
                |_| {},
            )
        };
        let after_windows = f.with_manifest(&argv!["--previous-manifest", of_windows.join("update.json")]);
        let refused = |args: &[String]| {
            let (code, out, err) = prepare(args, &f.dist);
            assert_eq!(code, 1, "{out}{err}");
            for line in no_evidence(before, BUILD, LINUX) {
                assert!(err.contains(&format!("release: update: {line}\n")), "{line} in {err}");
            }
            assert!(
                out.contains("release: 2 problem(s); nothing was packaged"),
                "{out}{err}"
            );
            f.assert_nothing_packaged(None);
        };
        let passes = |dist: &str| {
            let (code, out, err) = prepare(&after_windows, &f.dist.with_file_name(dist));
            assert_eq!(code, 0, "{out}{err}");
        };
        // the release before was made for this variant too: the manifest of its Windows folder does not say so,
        // and neither does a release that is called the channel's first. Without a manifest key it is asked as
        // well, as the update checks of a Windows release are
        released_before(&f, before, &[VARIANT, LINUX]);
        refused(&after_windows);
        refused(&f.with_manifest(&[]));
        refused(&[]);
        // it was made for another Linux variant: no copy of this one has a release to update from
        released_before(&f, before, &[VARIANT, "linux-x64-sse4"]);
        passes("dist-after-sse4");
        // it was made for Windows only. The record of this version names the variant by now, from the prepare
        // above: it is this release's own, and the prepare that is repeated passes
        released_before(&f, before, &[VARIANT]);
        let own = fu::read(&f.repo, thoron).unwrap().expect("this release's record");
        assert_eq!(own.variants(), [LINUX]);
        passes("dist-first-linux");
        // the gate by itself: only a record below the version counts, and one that is no record is not passed
        let asked = |preparing: &str, variant: &str| {
            rel::linux_update_check_problems(&f.repo, Some(preparing), variant, NEXT_BUILD, None, None, None)
        };
        assert_eq!(asked(thoron, LINUX), Vec::<String>::new());
        assert_eq!(asked("0.1.12", LINUX), no_evidence(thoron, NEXT_BUILD, LINUX));
        assert_eq!(asked("0.1.12", "linux-x64-sse4"), Vec::<String>::new());
        assert_eq!(asked(before, VARIANT), Vec::<String>::new());
        // a release in between that had no Linux does not make the next one a first: every record below the
        // version is asked, not the newest alone
        let sse4 = "linux-x64-sse4";
        released_before(&f, before, &[VARIANT, sse4]);
        released_before(&f, "0.1.12", &[VARIANT]);
        assert_eq!(asked("0.1.13", sse4), no_evidence(before, BUILD, sse4));
        assert_eq!(asked("0.1.13", "linux-arm64-armv8"), Vec::<String>::new());
        fs::write(fu::record_path(&f.repo, before), "no record").unwrap();
        assert_eq!(
            asked(thoron, LINUX),
            [format!(
                "docs/perf/follow-up/{before}.json is not JSON: Expecting value: line 1 column 1 (char 0), so \
                 whether {LINUX} had a release before this one is not known"
            )]
        );
        // versions are numbers, not text: 0.1.99 is below 0.1.100. Its own record does not count, and with no
        // version to prepare every record does
        released_before(&f, before, &[VARIANT]);
        let (late, later) = ("0.1.99", "0.1.100");
        released_before(&f, late, &[VARIANT, sse4]);
        assert_eq!(asked(later, sse4), no_evidence(late, BUILD, sse4));
        assert_eq!(asked(late, sse4), Vec::<String>::new());
        assert_eq!(
            rel::linux_update_check_problems(&f.repo, None, sse4, NEXT_BUILD, None, None, None),
            no_evidence(late, BUILD, sse4)
        );
        // a folder of records that cannot be listed is not an empty one: with a file in its place nothing says
        // whether the variant had a release, or what the releases before owe
        let folder = fu::records_folder(&f.repo);
        fs::remove_dir_all(&folder).unwrap();
        fs::write(&folder, "no folder").unwrap();
        assert_eq!(
            asked(thoron, LINUX),
            [format!(
                "docs/perf/follow-up cannot be listed, so whether {LINUX} had a release before this one is not known"
            )]
        );
        let owed = fu::gate_problems(&f.repo, &[], Some(thoron));
        assert_eq!(
            owed,
            ["docs/perf/follow-up cannot be listed, so what the releases before owe is not known"]
        );
        // no folder at all is a first release
        fs::remove_file(&folder).unwrap();
        assert_eq!(asked(thoron, LINUX), Vec::<String>::new());
        assert_eq!(fu::gate_problems(&f.repo, &[], Some(thoron)), Vec::<String>::new());
    }

    /// The manifest this release follows is held against the records: when it names the variant and no record says
    /// which build that release was, there is nothing to hold the evidence of the update against.
    #[test]
    fn test_a_manifest_that_names_a_variant_no_record_names_stops_a_linux_release() {
        let (before_thoron, thoron) = ("0.1.9", "0.1.10");
        let f = ReleaseFixture::new();
        *f.tags.borrow_mut() = vec!["v0.1.5".into()];
        // the release before, twice: as a Windows release, and as the first Linux release (--first-manifest)
        f.set_version(BUILD, Some(before_thoron));
        let of_windows = f.dist.with_file_name("dist-before-windows");
        let (code, out, err) = f.prepare_with(
            &f.with_manifest(&[]),
            Prep {
                dist: Some(of_windows.clone()),
                ..Prep::default()
            },
            |_| {},
        );
        assert_eq!(code, 0, "{out}{err}");
        linux_build(&f, BUILD, before_thoron);
        let of_linux = f.dist.with_file_name("dist-before-linux");
        let (code, out, err) = f.prepare_with(&f.with_manifest(&[]), linux(&of_linux, BUILD), |_| {});
        assert_eq!(code, 0, "{out}{err}");
        f.tags.borrow_mut().push(format!("v{before_thoron}"));
        // this release, after each of them
        linux_build(&f, NEXT_BUILD, thoron);
        let after = |before: &Path, dist: &Path| {
            f.prepare_with(
                &f.with_manifest(&argv!["--previous-manifest", before.join("update.json")]),
                Prep {
                    previous: Some(BUILD.into()),
                    clock: Some(now() + DAY),
                    ..linux(dist, NEXT_BUILD)
                },
                |_| {},
            )
        };
        // the manifest before names no Linux variant: no copy of this variant has a release to update from
        let first_with_linux = f.dist.with_file_name("dist-first-with-linux");
        let (code, out, err) = after(&of_windows, &first_with_linux);
        assert_eq!(code, 0, "{out}{err}");
        assert!(first_with_linux.join("update.json").is_file());
        // it names this variant, and 0.1.9 has no record: copies of it would be offered an update nobody is shown
        // to have tried
        let (code, out, err) = after(&of_linux, &f.dist);
        assert_eq!(code, 1, "{out}{err}");
        assert!(
            err.contains(&format!(
                "release: update: the manifest before this one (--previous-manifest) names {LINUX}, and no record of \
                 an earlier version does: copies of Thoron {before_thoron} would be offered this release, and which \
                 build they run is not known. Put the record of that release back from the repository's history \
                 (docs/perf/follow-up/{before_thoron}.json)\n"
            )),
            "{err}"
        );
        assert!(
            out.contains("release: 1 problem(s); nothing was packaged"),
            "{out}{err}"
        );
        f.assert_nothing_packaged(None);
        // the gate reads the manifest it is given. The release that passed above is Thoron 0.1.10: its prepare wrote
        // the record, and its manifest names the variant. Another Linux variant's first release has none before it
        let (raw, signature) = f.manifest(Some(&first_with_linux));
        let current = mf::verify(&raw, &signature, &f.public, &hosts()).unwrap();
        let asked = |variant: &str, before: Option<&Json>| {
            rel::linux_update_problems(&f.repo, Some("0.1.13"), variant, before, None)
        };
        assert_eq!(asked(LINUX, None), Vec::<String>::new());
        assert_eq!(asked("linux-x64-sse4", Some(&current)), Vec::<String>::new());
        // a record names the variant, and it is the record of the manifest's release: the evidence is held against
        // that release, and the manifest gives no second reason
        assert_eq!(asked(LINUX, Some(&current)), Vec::<String>::new());
        // the manifest of the release before that one is not the channel's current manifest, unless Thoron 0.1.10
        // was halted: nothing in it says which, whatever variant is prepared
        let (raw, signature) = f.manifest(Some(&of_linux));
        let before = mf::verify(&raw, &signature, &f.public, &hosts()).unwrap();
        let older = [format!(
            "the manifest before this one (--previous-manifest) is of Thoron {before_thoron}, and the newest record \
             of an earlier version is of Thoron {thoron}. After a halt of Thoron {thoron}, give the manifest the \
             halt replaced with --halted; otherwise this is not the channel's current manifest"
        )];
        assert_eq!(asked(LINUX, Some(&before)), older);
        assert_eq!(asked("linux-x64-sse4", Some(&before)), older);
        fs::remove_dir_all(fu::records_folder(&f.repo)).unwrap();
        assert_eq!(asked(LINUX, Some(&before)).len(), 1);
        // the manifest is of a later release than any record that names the variant: the records are not the whole
        // books, and evidence from the older release is not of the update people get
        released_before(&f, thoron, &[LINUX]);
        assert_eq!(
            asked(LINUX, Some(&with(&before, "thoron_version", thoron))),
            Vec::<String>::new()
        );
        let later = with(&before, "thoron_version", "0.1.11");
        // this one has a record, which does not name the variant
        released_before(&f, "0.1.11", &[VARIANT]);
        assert_eq!(
            asked(LINUX, Some(&later)),
            [format!(
                "the manifest before this one (--previous-manifest) names {LINUX}, and the newest record that does \
                 is of Thoron {thoron}: copies of Thoron 0.1.11 would be offered this release, and which build they \
                 run is not known. Put the record of that release back from the repository's history \
                 (docs/perf/follow-up/0.1.11.json)"
            )]
        );
        // after a halt the same holds up to the release the halt went back to: a record above it is a halted
        // release's, whose copies the manifest does not speak for
        released_before(&f, "0.1.12", &[VARIANT, LINUX]);
        let halted = with(&later, "thoron_version", "0.1.12");
        assert_eq!(
            rel::linux_update_problems(&f.repo, Some("0.1.13"), LINUX, Some(&later), Some(&halted)),
            [format!(
                "the manifest before this one (--previous-manifest) names {LINUX}, and the newest record up to that \
                 release that does is of Thoron {thoron}: copies of Thoron 0.1.11 would be offered this release, and \
                 which build they run is not known. Put the record of that release back from the repository's \
                 history (docs/perf/follow-up/0.1.11.json)"
            )]
        );
    }

    /// The manifest `data` with its text `name` changed.
    fn with(data: &Json, name: &str, text: &str) -> Json {
        let mut other = data.clone();
        let Json::Map(pairs) = &mut other else {
            panic!("a manifest")
        };
        let (_, value) = pairs
            .iter_mut()
            .find(|(key, _)| key.as_str() == Some(name))
            .expect("a text of the manifest");
        *value = text.into();
        other
    }

    /// The manifest of the release before tells whether this checkout's records are behind, whatever variants it
    /// names, and whether its record is of the build that was published.
    #[test]
    fn test_a_manifest_the_records_do_not_match_stops_a_linux_release() {
        let f = ReleaseFixture::new();
        f.set_version(BUILD, Some("0.1.10"));
        let (code, out, err) = f.prepare(&f.with_manifest(&[]));
        assert_eq!(code, 0, "{out}{err}");
        let (raw, signature) = f.manifest(None);
        // of Windows only: it names no Linux variant
        let of = |thoron: &str| {
            let manifest = mf::verify(&raw, &signature, &f.public, &hosts()).unwrap();
            with(&manifest, "thoron_version", thoron)
        };
        let asked = |manifest: &Json| rel::linux_update_problems(&f.repo, Some("0.1.13"), LINUX, Some(manifest), None);
        let after_halt = |manifest: &Json, halted: &Json| {
            rel::linux_update_problems(&f.repo, Some("0.1.13"), LINUX, Some(manifest), Some(halted))
        };
        let behind = |thoron: &str, newest: &str| {
            [format!(
                "the manifest before this one (--previous-manifest) is of Thoron {thoron}, and {newest}: the records of \
                 this checkout are behind. Update the checkout and fetch the tags"
            )]
        };
        let newest = "the newest record of an earlier version is of Thoron 0.1.10";
        // the record of a Windows release is a record too; the version's own, and a later one's, are not earlier
        released_before(&f, "0.1.10", &[VARIANT]);
        released_before(&f, "0.1.13", &[VARIANT, LINUX]);
        released_before(&f, "0.1.14", &[LINUX]);
        assert_eq!(asked(&of("0.1.10")), Vec::<String>::new());
        assert_eq!(asked(&of("0.1.12")), behind("0.1.12", newest));
        // an older manifest than the newest record: a halt of that release, or a manifest that is not the channel's
        // current one. A halt has the content of the release it went back to, so nothing in it says which
        released_before(&f, "0.1.11", &[VARIANT, LINUX]);
        assert_eq!(
            asked(&of("0.1.10")),
            [
                "the manifest before this one (--previous-manifest) is of Thoron 0.1.10, and the newest record of an \
              earlier version is of Thoron 0.1.11. After a halt of Thoron 0.1.11, give the manifest the halt \
              replaced with --halted; otherwise this is not the channel's current manifest"
            ]
        );
        // the manifest the halt replaced says it: it is of the newest record, and of that record's build
        assert_eq!(after_halt(&of("0.1.10"), &of("0.1.11")), Vec::<String>::new());
        let not_the_newest = |was: &str| {
            [format!(
                "the release that was halted (--halted) is Thoron {was}, and the newest record of an earlier version \
                 is of Thoron 0.1.11: a halt replaces the manifest of the newest release, so either the records of \
                 this checkout are behind (update it and fetch the tags) or --halted is not the manifest the halt \
                 replaced"
            )]
        };
        assert_eq!(after_halt(&of("0.1.10"), &of("0.1.12")), not_the_newest("0.1.12"));
        assert_eq!(after_halt(&of("0.1.9"), &of("0.1.10")), not_the_newest("0.1.10"));
        // of a manifest of the newest record too: --halted says that a release above it was published
        assert_eq!(after_halt(&of("0.1.11"), &of("0.1.12")), not_the_newest("0.1.12"));
        assert_eq!(
            after_halt(&of("0.1.10"), &with(&of("0.1.11"), "version", NEXT_BUILD)),
            [format!(
                "the release that was halted (--halted) is build {NEXT_BUILD} of Thoron 0.1.11, and \
                 docs/perf/follow-up/0.1.11.json is the record of build {BUILD}: one of the two is not of the \
                 release that was published"
            )]
        );
        // the record of the manifest's release is of another build
        assert_eq!(
            asked(&with(&of("0.1.11"), "version", NEXT_BUILD)),
            [format!(
                "the manifest before this one (--previous-manifest) is of build {NEXT_BUILD} of Thoron 0.1.11, and \
                 docs/perf/follow-up/0.1.11.json is the record of build {BUILD}: one of the two is not of the release \
                 that was published"
            )]
        );
        // no record at all: a release before 0.1.10 never had one, a later one has
        fs::remove_dir_all(fu::records_folder(&f.repo)).unwrap();
        assert_eq!(asked(&of("0.1.9")), Vec::<String>::new());
        assert_eq!(
            asked(&of("0.1.10")),
            behind("0.1.10", "there is no record of an earlier version")
        );
    }

    /// ROADMAP P2.31 on Linux: the package is read for the paths of the build PC before it ships, as the browser
    /// folder of a Windows build is (what is looked for, and where: tests/build_paths.rs).
    #[test]
    fn test_a_linux_package_that_holds_a_path_of_the_build_pc_is_not_packaged() {
        let f = ReleaseFixture::new();
        linux_build(&f, BUILD, THORON);
        // a library's message as a compiler leaves it: a file of the source folder
        let planted = f.src.join("vendor/lib.rs").to_string_lossy().replace('\\', "/");
        let mut files = package_files();
        set(
            &mut files,
            LIBRARY,
            Some([elf64(62, None), planted.into_bytes()].concat()),
        );
        write_deb(&f, BUILD, &files);
        only(
            &f,
            &[&format!(
                "build paths: thoron-browser_{BUILD}_AVX2.deb: {LIBRARY} holds a path of the build PC in 1 place(s); \
                 build it with its paths remapped (docs/release/TOOLS.md)"
            )],
        );
    }

    /// The package is what the checks read. Without one package that can be read, nothing is judged by what is
    /// left in the out folder.
    #[test]
    fn test_a_linux_build_without_one_package_that_can_be_read_is_not_packaged() {
        let f = ReleaseFixture::new();
        linux_build(&f, BUILD, THORON);
        let deb = f.out.join(format!("thoron-browser_{BUILD}_AVX2.deb"));
        fs::remove_file(&deb).unwrap();
        let (_, err) = not_packaged(&f, &[]);
        assert!(
            err.contains("holds no installer (thoron-browser_*.deb); build chrome/installer/linux:stable_deb first"),
            "{err}"
        );
        assert!(err.contains("release: package: "), "{err}");
        fs::write(&deb, b"not a package").unwrap();
        let (_, err) = not_packaged(&f, &[]);
        assert!(
            err.contains(&format!(
                "release: package: thoron-browser_{BUILD}_AVX2.deb cannot be read"
            )),
            "{err}"
        );
        // and its list of files is audited, as the installer's archive of a Windows build is
        let f = linux_build_with("opt/kuchisofts/thoron/WidevineCdm/manifest.json", Some(b"{}".to_vec()));
        only(
            &f,
            &["package: Widevine must not be bundled: opt/kuchisofts/thoron/WidevineCdm/manifest.json"],
        );
    }

    /// dpkg installs the last member of a path, a file or a link, and the checks read the first file: a package
    /// that holds a path twice is judged by neither.
    #[test]
    fn test_a_linux_package_that_holds_a_path_twice_is_not_packaged() {
        let f = ReleaseFixture::new();
        linux_build(&f, BUILD, THORON);
        let deb = format!("thoron-browser_{BUILD}_AVX2.deb");
        let said = |paths: usize, first: &str| {
            format!(
                "package: {deb} holds {paths} path(s) more than once (the first: {first}): dpkg installs the last \
                 member of a path, and the checks read the first"
            )
        };
        // English strings that name Thoron, and after them the ones dpkg would install
        let mut files = package_files();
        files.push((STRINGS.to_string(), b"PAK".to_vec()));
        write_deb(&f, BUILD, &files);
        only(&f, &[&said(1, STRINGS)]);
        // a link in the place of the program the checks read, and a second library
        files.push((LIBRARY.to_string(), elf64(183, None)));
        let link = (PROGRAM.to_string(), "/bin/sh".to_string());
        fs::write(f.out.join(&deb), deb_with(&files, BUILD, &[link], &[])).unwrap();
        only(&f, &[&said(3, LIBRARY)]);
        // one path written in two ways is one path
        let mut files = package_files();
        files.push((LIBRARY.replacen("thoron/", "thoron/./", 1), elf64(183, None)));
        write_deb(&f, BUILD, &files);
        only(&f, &[&said(1, LIBRARY)]);
        let mut files = package_files();
        files.push((LIBRARY.replacen("thoron/", "thoron//", 1), elf64(183, None)));
        write_deb(&f, BUILD, &files);
        only(&f, &[&said(1, LIBRARY)]);
    }

    /// What a Linux release of `build` gives prepare for the folder `dist`: a soak of one hour, the AppArmor check's
    /// evidence and the network report; no benchmark and no update check.
    pub fn linux(dist: &Path, build: &str) -> Prep {
        Prep {
            platform: Some("linux"),
            variant: Some(LINUX.into()),
            dist: Some(dist.to_path_buf()),
            soak: Some(SOAK_REPORT.replace(BUILD, build).replace("8.00 h", "1.00 h")),
            sandbox: Some(format!(
                "Sandbox on (linux/{build}) under AppArmor\nrestrict=1\n== the .deb's chrome://sandbox\nYou are \
                 adequately sandboxed.\nLINUX SANDBOX CHECK: PASSED\n"
            )),
            network: Some(NETWORK_REPORT.replace(BUILD, build)),
            without: vec!["--bench", "--update-check", "--installed-update-check"],
            ..Prep::default()
        }
    }

    /// The package of `kind` a verified manifest names for `variant`.
    fn package<'m>(data: &'m Json, variant: &str, kind: &str) -> Option<&'m Json> {
        data.get("packages")?.get(variant)?.get(kind)
    }

    /// The `full` entry a manifest holds for the file `name` of `dist`, an asset of the release `thoron`.
    fn full(dist: &Path, thoron: &str, name: &str) -> Json {
        let bytes = fs::read(dist.join(name)).unwrap();
        Json::map([(
            "full",
            Json::map([
                ("url", Json::from(url(thoron, name))),
                ("size", Json::from(bytes.len() as i64)),
                ("sha256", Json::from(sha(&bytes))),
            ]),
        )])
    }

    /// What a copy of an older build is told by the manifest: the outcome and the address of the whole package.
    fn told(f: &ReleaseFixture, dist: &Path, variant: &str, kind: &str, clock: i64) -> (&'static str, Option<String>) {
        let (raw, signature) = f.manifest(Some(dist));
        let state = mf::CopyState::new("stable", "158.0.8127.2900", BUILD, variant, kind, clock);
        let found = mf::check_update(&raw, &signature, &f.public, &hosts(), &state).unwrap();
        let address = found
            .full
            .as_ref()
            .and_then(|full| full.get("url"))
            .and_then(Json::as_str)
            .map(String::from);
        (found.outcome, address)
    }

    #[test]
    fn test_a_linux_release_s_benchmark_is_compared_with_the_linux_baseline() {
        let f = ReleaseFixture::new();
        linux_build(&f, BUILD, THORON);
        let with_bench = || Prep {
            without: vec!["--update-check", "--installed-update-check"],
            ..linux(&f.dist, BUILD)
        };
        // the repository holds the baseline of the Windows builds only: a Linux build is not compared with it
        let (code, out, err) = f.prepare_with(&f.with_manifest(&[]), with_bench(), |_| {});
        assert_eq!(code, 1, "{out}{err}");
        assert!(
            err.contains("release: performance: docs/perf/baseline-linux.json is not there"),
            "{err}"
        );
        assert!(out.contains("nothing was packaged"), "{out}");
        f.assert_nothing_packaged(None);
        // with the first Linux build's benchmark kept as the baseline, it is compared with that
        f.repo_file("docs/perf/baseline-linux.json", BENCH);
        let (code, out, err) = f.prepare_with(&f.with_manifest(&[]), with_bench(), |_| {});
        assert_eq!(code, 0, "{out}{err}");
    }

    #[test]
    fn test_a_linux_release_gets_a_signed_manifest_of_its_packages() {
        let f = ReleaseFixture::new();
        linux_build(&f, BUILD, THORON);
        let (code, out, err) = f.prepare_with(&f.with_manifest(&[]), linux(&f.dist, BUILD), |_| {});
        assert_eq!(code, 0, "{out}{err}");
        assert_eq!(
            names(&f.dist),
            [
                format!("BUILDINFO-{BUILD}-{LINUX}.json"),
                "NOTES.md".into(),
                "SHA256SUMS".into(),
                licences(),
                format!("thoron-{BUILD}-{LINUX}-portable.tar.xz"),
                update_zip(BUILD),
                deb(BUILD),
                "update.json".into(),
                "update.json.sig".into(),
            ]
        );
        assert!(
            out.contains("update.json is signed: Thoron 0.1.2 (build 158.0.8127.3000), channel stable"),
            "{out}"
        );
        let (raw, signature) = f.manifest(None);
        let data = mf::verify(&raw, &signature, &f.public, &hosts()).unwrap();
        // the one variant, with the .zip the updater opens as its portable package and the .deb as its installed one
        let expected = Json::map([(
            LINUX,
            Json::map([
                ("installed", full(&f.dist, THORON, &deb(BUILD))),
                ("portable", full(&f.dist, THORON, &update_zip(BUILD))),
            ]),
        )]);
        assert_eq!(data.get("packages"), Some(&expected));
        assert_eq!(
            (
                data.get("version").and_then(Json::as_str),
                data.get("thoron_version").and_then(Json::as_str),
                data.get("min_updater_version").and_then(Json::as_str)
            ),
            (Some(BUILD), Some(THORON), Some(BUILD))
        );
        // both are files of the folder's list of checksums
        let sums = read(&f.dist.join("SHA256SUMS"));
        for name in [deb(BUILD), update_zip(BUILD)] {
            let digest = sha(&fs::read(f.dist.join(&name)).unwrap());
            assert!(sums.contains(&format!("{digest}  {name}\n")), "{name} in {sums}");
        }
        assert!(!sums.contains("update.json")); // it carries its own signature
        let later = now() + DAY;
        // a copy that updates itself is given the .zip; a copy of another variant or of Windows nothing
        assert_eq!(
            told(&f, &f.dist, LINUX, "portable", later),
            (mf::UPDATE, Some(url(THORON, &update_zip(BUILD))))
        );
        assert_eq!(
            told(&f, &f.dist, LINUX, "installed", later),
            (mf::UPDATE, Some(url(THORON, &deb(BUILD))))
        );
        assert_eq!(told(&f, &f.dist, "linux-x64-sse4", "portable", later).0, mf::NO_PACKAGE);
        assert_eq!(told(&f, &f.dist, VARIANT, "portable", later).0, mf::NO_PACKAGE);
        f.minisign_stand_in(None);
        assert_eq!(
            rel::publish_problems(&f.dist, THORON, GH_REPO, &f.public, &f.minisign_public, now()).unwrap(),
            Vec::<String>::new()
        );
    }

    #[test]
    fn test_the_first_release_with_linux_follows_a_manifest_that_names_only_windows() {
        // without a record of the release before, as the releases before 0.1.10 are, and with one
        windows_then_both("0.1.9", "0.1.10");
        windows_then_both("0.1.10", "0.1.11");
    }

    fn windows_then_both(before_thoron: &str, thoron: &str) {
        let f = ReleaseFixture::new();
        // the release before: Windows only, and published
        f.set_version(BUILD, Some(before_thoron));
        *f.tags.borrow_mut() = vec!["v0.1.5".into()];
        let (code, out, err) = f.prepare(&f.with_manifest(&[]));
        assert_eq!(code, 0, "{out}{err}");
        let (raw, signature) = f.manifest(None);
        let before = mf::verify(&raw, &signature, &f.public, &hosts()).unwrap();
        assert!(package(&before, VARIANT, "portable").is_some());
        assert!(before.get("packages").unwrap().get(LINUX).is_none());
        f.tags.borrow_mut().push(format!("v{before_thoron}"));
        if fu::read(&f.repo, before_thoron).unwrap().is_some() {
            released_before(&f, before_thoron, &[VARIANT]);
        }
        // this release: the Windows variant and the Linux variant of one build, each after that manifest
        let clock = now() + DAY;
        let follows = f.with_manifest(&argv!["--previous-manifest", f.dist.join("update.json")]);
        f.set_version(NEXT_BUILD, Some(thoron));
        let windows = f.dist.with_file_name("dist-windows");
        let (code, out, err) = f.prepare_with(
            &follows,
            Prep {
                dist: Some(windows.clone()),
                previous: Some(BUILD.into()),
                clock: Some(clock),
                soak: Some(SOAK_REPORT.replace(BUILD, NEXT_BUILD)),
                sandbox: Some(SANDBOX_EVIDENCE.replace(BUILD, NEXT_BUILD)),
                network: Some(NETWORK_REPORT.replace(BUILD, NEXT_BUILD)),
                update: Some(UPDATE_REPORT.replace(&format!("Build: {BUILD}"), &format!("Build: {NEXT_BUILD}"))),
                ..Prep::default()
            },
            |_| {},
        );
        assert_eq!(code, 0, "{out}{err}");
        f.minisign_stand_in(Some(&windows));
        linux_build(&f, NEXT_BUILD, thoron);
        let linux_dist = f.dist.with_file_name("dist-linux");
        let (code, out, err) = f.prepare_with(
            &follows,
            Prep {
                previous: Some(BUILD.into()),
                clock: Some(clock),
                ..linux(&linux_dist, NEXT_BUILD)
            },
            |_| {},
        );
        assert_eq!(code, 0, "{out}{err}");
        f.minisign_stand_in(Some(&linux_dist));
        let (raw, signature) = f.manifest(Some(&linux_dist));
        let of_linux = mf::verify(&raw, &signature, &f.public, &hosts()).unwrap();
        assert_eq!(mf::succession_problems(&of_linux, &before), Vec::<String>::new());
        // the oldest updater that may apply the release is kept from the manifest before, for both platforms
        assert_eq!(of_linux.get("min_updater_version"), before.get("min_updater_version"));
        // the Linux variant owes what every variant owes once the release is out
        let record = fu::read(&f.repo, thoron)
            .unwrap()
            .expect("the record of what the release owes");
        assert_eq!(record.variants(), [LINUX, VARIANT]);
        let owed: Vec<String> = record
            .items
            .iter()
            .filter(|item| item.open() && item.variant.as_deref() == Some(LINUX))
            .map(fu::Item::named)
            .collect();
        assert_eq!(
            owed,
            [format!("the 8 h soak of {LINUX}"), format!("the benchmark of {LINUX}")]
        );
        // one release of both
        let all = f.dist.with_file_name("dist-all");
        let args = argv![
            "combine",
            "--from",
            windows,
            "--from",
            linux_dist,
            "--dist",
            all,
            "--repo",
            f.repo,
            "--manifest-key",
            f.keys.join("manifest.key"),
            "--manifest-public-key",
            b64(&f.public),
        ];
        let (code, out, err) = f.main(&args, clock, |_| {});
        assert_eq!(code, 0, "{out}{err}");
        assert!(out.contains(&format!("variants {LINUX}, {VARIANT}")), "{out}");
        let (raw, signature) = f.manifest(Some(&all));
        let data = mf::verify(&raw, &signature, &f.public, &hosts()).unwrap();
        assert_eq!(mf::succession_problems(&data, &before), Vec::<String>::new());
        let installer = format!("thoron-{NEXT_BUILD}-{VARIANT}-installer.exe");
        let portable = format!("thoron-{NEXT_BUILD}-{VARIANT}-portable.zip");
        let expected = Json::map([
            (
                LINUX,
                Json::map([
                    ("installed", full(&all, thoron, &deb(NEXT_BUILD))),
                    ("portable", full(&all, thoron, &update_zip(NEXT_BUILD))),
                ]),
            ),
            (
                VARIANT,
                Json::map([
                    ("installed", full(&all, thoron, &installer)),
                    ("portable", full(&all, thoron, &portable)),
                ]),
            ),
        ]);
        assert_eq!(data.get("packages"), Some(&expected));
        // each copy is given the package of its own platform
        let later = clock + DAY;
        for (variant, kind, name) in [
            (LINUX, "portable", update_zip(NEXT_BUILD)),
            (VARIANT, "portable", portable),
            (VARIANT, "installed", installer),
        ] {
            assert_eq!(
                told(&f, &all, variant, kind, later),
                (mf::UPDATE, Some(url(thoron, &name)))
            );
        }
        f.minisign_stand_in(Some(&all));
        let calls: Calls = RefCell::new(Vec::new());
        let (code, out, err) = f.publish_with(Some(&all), thoron, None, clock, &calls);
        assert_eq!(code, 0, "{out}{err}");
        let uploaded = calls.into_inner().remove(0);
        for name in [
            deb(NEXT_BUILD),
            update_zip(NEXT_BUILD),
            format!("thoron-{NEXT_BUILD}-{LINUX}-portable.tar.xz"),
        ] {
            assert!(
                uploaded.contains(&rel::shown(&all.join(&name))),
                "{name} in {uploaded:?}"
            );
        }
    }

    #[test]
    fn test_a_linux_release_of_a_variant_that_is_not_the_builds_is_not_packaged() {
        let f = ReleaseFixture::new();
        linux_build(&f, BUILD, THORON);
        let refused = |variant: &str, says: &str| {
            let (code, out, err) = f.prepare_with(
                &f.with_manifest(&[]),
                Prep {
                    variant: Some(variant.into()),
                    ..linux(&f.dist, BUILD)
                },
                |_| {},
            );
            assert_eq!(code, 1, "{out}{err}");
            assert!(
                err.contains(&format!("release: portable package: {says}")),
                "{says} in {err}"
            );
            assert!(out.contains("nothing was packaged"), "{out}");
            f.assert_nothing_packaged(None);
        };
        // an AVX2 build under the SSE4 name would be installed by every copy on a processor without AVX2
        refused(
            "linux-x64-sse4",
            "the build record says the build is for linux-x64-avx2, and the release is for linux-x64-sse4: the \
             package would tell its launcher the wrong processors\n",
        );
        let known = "its launcher knows linux-x64-avx2 and linux-x64-sse4 and linux-arm64-armv8\n";
        // a Windows variant, which is not held by one gate of a Windows release on this platform
        refused(
            VARIANT,
            &format!("the variant {VARIANT} has no Linux portable package: {known}"),
        );
        refused(
            "linux-x64-avx512",
            &format!("the variant linux-x64-avx512 has no Linux portable package: {known}"),
        );
        // a build record that names no variant: every Linux build's record names one, so this build is not known
        // to be the variant's. (A Windows build's record that names none is held to nothing.)
        let unnamed = format!(
            "the build record names no variant, so the build is not known to be for {LINUX}: thoron-build buildinfo \
             writes the variant of every Linux build"
        );
        assert_eq!(
            rel::linux_variant_problems(LINUX, Some(&Value::Null)),
            [unnamed.as_str()]
        );
        assert_eq!(rel::linux_variant_problems(LINUX, None), [unnamed.as_str()]);
        assert_eq!(
            rel::linux_variant_problems(LINUX, Some(&str_value(LINUX))),
            Vec::<String>::new()
        );
        f.record(vec![
            ("variant", Value::Null),
            ("source_tag", str_value(&format!("v{THORON}"))),
            ("chromium_tag", str_value(&crate::version::split(BUILD).unwrap().0)),
        ]);
        refused(LINUX, &format!("{unnamed}\n"));
    }

    #[test]
    fn test_a_linux_folder_without_a_manifest_is_not_combined_or_published() {
        let f = ReleaseFixture::new();
        let windows = f.dist.with_file_name("dist-windows");
        let (code, out, err) = f.prepare_with(
            &f.with_manifest(&[]),
            Prep {
                dist: Some(windows.clone()),
                ..Prep::default()
            },
            |_| {},
        );
        assert_eq!(code, 0, "{out}{err}");
        f.minisign_stand_in(Some(&windows));
        linux_build(&f, BUILD, THORON);
        let (code, out, err) = f.prepare_with(&[], linux(&f.dist, BUILD), |_| {});
        assert_eq!(code, 0, "{out}{err}");
        assert!(
            out.contains("no update manifest was made (no --manifest-key); publish will refuse this release"),
            "{out}"
        );
        assert!(!f.dist.join("update.json").exists());
        f.minisign_stand_in(None);
        let found = rel::publish_problems(&f.dist, THORON, GH_REPO, &f.public, &f.minisign_public, now()).unwrap();
        assert_eq!(
            found,
            ["update manifest: there is none (update.json); prepare makes it when it is given --manifest-key"]
        );
        let all = f.dist.with_file_name("dist-all");
        let args = argv![
            "combine",
            "--from",
            windows,
            "--from",
            f.dist,
            "--dist",
            all,
            "--repo",
            f.repo,
            "--manifest-key",
            f.keys.join("manifest.key"),
            "--manifest-public-key",
            b64(&f.public),
        ];
        let (code, out, err) = f.main(&args, now(), |_| {});
        assert_eq!(code, 1, "{out}{err}");
        assert!(
            err.contains("release: dist: its update manifest does not verify with the public key"),
            "{err}"
        );
        assert!(out.contains("nothing was combined"), "{out}");
        assert!(!all.exists());
    }

    /// The real release: Windows folders made with deltas, and Linux folders, which have none. The sizes of a
    /// folder's deltas are its own, as its list of files is; everything else the folders' notes say is the same.
    #[test]
    fn test_a_windows_folder_made_with_deltas_and_a_linux_folder_are_one_release() {
        let f = ReleaseFixture::new();
        let old = "158.0.8127.2900";
        let windows = f.dist.with_file_name("dist-windows");
        let delta_from = older_browser(&f, "older", old, &["thoron.exe", "{build}/Locales/en-US.pak"]);
        let (code, out, err) = f.prepare_with(
            &[f.with_manifest(&[]), argv!["--delta-from", delta_from]].concat(),
            Prep {
                dist: Some(windows.clone()),
                ..Prep::default()
            },
            |_| {},
        );
        assert_eq!(code, 0, "{out}{err}");
        f.minisign_stand_in(Some(&windows));
        linux_build(&f, BUILD, THORON);
        let linux_dist = f.dist.with_file_name("dist-linux");
        let (code, out, err) = f.prepare_with(&f.with_manifest(&[]), linux(&linux_dist, BUILD), |_| {});
        assert_eq!(code, 0, "{out}{err}");
        f.minisign_stand_in(Some(&linux_dist));
        let of_windows = read(&windows.join("NOTES.md"));
        let at = of_windows
            .find("\n## Update sizes\n\n")
            .expect("the sizes of the Windows deltas");
        let sizes = &of_windows[at + "\n## Update sizes\n\n".len()..];
        assert!(sizes.contains("(2 files the same, 0 patched, 1 whole)"), "{sizes}");
        assert!(!read(&linux_dist.join("NOTES.md")).contains("## Update sizes"));
        let all = f.dist.with_file_name("dist-all");
        let combine = |first: &Path, second: &Path| {
            let args = argv![
                "combine",
                "--from",
                first,
                "--from",
                second,
                "--dist",
                all,
                "--repo",
                f.repo,
                "--manifest-key",
                f.keys.join("manifest.key"),
                "--manifest-public-key",
                b64(&f.public),
            ];
            f.main(&args, now(), |_| {})
        };
        // the Linux folder first: the release's notes are not those of the first folder alone
        let (code, out, err) = combine(&linux_dist, &windows);
        assert_eq!(code, 0, "{out}{err}");
        let notes = read(&all.join("NOTES.md"));
        assert!(
            notes.ends_with(&format!("\n## Update sizes\n\n{VARIANT}:\n\n{sizes}")),
            "{notes}"
        );
        assert_eq!(notes.matches("## Update sizes").count(), 1, "{notes}");
        assert_eq!(notes.matches("## Downloads").count(), 1, "{notes}");
        // the delta is a file of the release and a package of the Windows variant; Linux has its two packages
        let delta = rel::delta_name(old, BUILD, VARIANT);
        let (raw, signature) = f.manifest(Some(&all));
        let data = mf::verify(&raw, &signature, &f.public, &hosts()).unwrap();
        let named = package(&data, VARIANT, "portable")
            .and_then(|p| p.get("deltas"))
            .and_then(|d| d.get(old))
            .expect("the delta of the Windows variant");
        assert_eq!(
            named.get("url").and_then(Json::as_str),
            Some(url(THORON, &delta).as_str())
        );
        assert_eq!(
            named.get("sha256").and_then(Json::as_str),
            Some(sha(&fs::read(all.join(&delta)).unwrap()).as_str())
        );
        assert_eq!(
            data.get("packages").and_then(|p| p.get(LINUX)),
            Some(&Json::map([
                ("installed", full(&all, THORON, &deb(BUILD))),
                ("portable", full(&all, THORON, &update_zip(BUILD))),
            ]))
        );
        for name in [delta, deb(BUILD), update_zip(BUILD)] {
            assert!(notes.contains(&format!("| `{name}` |")), "{name} in {notes}");
            assert!(read(&all.join("SHA256SUMS")).contains(&format!("  {name}\n")));
        }
        f.minisign_stand_in(Some(&all));
        assert_eq!(
            rel::publish_problems(&all, THORON, GH_REPO, &f.public, &f.minisign_public, now()).unwrap(),
            Vec::<String>::new()
        );
        // what the folders' notes share is still held: other notes on one side stop the release
        fs::remove_dir_all(&all).unwrap();
        let of_linux = read(&linux_dist.join("NOTES.md"));
        fs::write(linux_dist.join("NOTES.md"), format!("{of_linux}\nOne more line.\n")).unwrap();
        let (code, out, err) = combine(&windows, &linux_dist);
        assert_eq!(code, 1, "{out}{err}");
        assert!(err.contains("the notes differ beyond their lists of files"), "{err}");
        // and a folder without deltas has no sizes to give
        fs::write(
            linux_dist.join("NOTES.md"),
            format!("{of_linux}\n## Update sizes\n\n- The whole portable package: 1.0 MiB.\n"),
        )
        .unwrap();
        let (code, out, err) = combine(&windows, &linux_dist);
        assert_eq!(code, 1, "{out}{err}");
        assert!(
            err.contains("dist-linux: the update sizes in its notes are not those of its packages and deltas"),
            "{err}"
        );
        assert!(!all.exists());
    }

    /// The first Thoron version whose release owes its long measurements once it is out.
    const OWING: &str = "0.1.10";

    /// One checkout with a build of Thoron 0.1.10: a repository of its own, with the releases before it tagged.
    fn checkout() -> ReleaseFixture {
        let f = ReleaseFixture::new();
        f.set_version(BUILD, Some(OWING));
        *f.tags.borrow_mut() = vec!["v0.1.5".into(), "v0.1.9".into()];
        f
    }

    fn prepared(f: &ReleaseFixture, p: Prep) {
        let (code, out, err) = f.prepare_with(&[], p, |_| {});
        assert_eq!(code, 0, "{out}{err}");
    }

    /// The Windows variant of the build, prepared with its full soak and its benchmark; its folder.
    fn windows_prepared(f: &ReleaseFixture) -> PathBuf {
        f.set_version(BUILD, Some(OWING));
        let dist = f.dist.with_file_name("dist-windows");
        prepared(
            f,
            Prep {
                dist: Some(dist.clone()),
                ..Prep::default()
            },
        );
        dist
    }

    /// The Linux variant of the build, prepared with its full soak and no benchmark; its folder.
    fn linux_prepared(f: &ReleaseFixture) -> PathBuf {
        linux_build(f, BUILD, OWING);
        let dist = f.dist.with_file_name("dist-linux");
        prepared(
            f,
            Prep {
                soak: Some(SOAK_REPORT.into()),
                ..linux(&dist, BUILD)
            },
        );
        dist
    }

    fn owed(f: &ReleaseFixture) -> fu::Record {
        fu::read(&f.repo, OWING)
            .unwrap()
            .expect("the record of what the release owes")
    }

    fn passed(record: &fu::Record, kind: &str, variant: &str) -> bool {
        let item = record.item(fu::kind(kind).unwrap(), Some(variant));
        matches!(item.map(|item| &item.state), Some(fu::State::Passed { .. }))
    }

    /// `publish` takes one record that names every variant, and nothing but `prepare` makes one. The second
    /// `prepare` goes on from the record the first one wrote into the repository: it adds its variant and keeps
    /// what the record holds, whichever platform is prepared first.
    #[test]
    fn test_windows_and_linux_are_one_follow_up_record_whichever_is_prepared_first() {
        let f = checkout();
        windows_prepared(&f);
        let of_windows = owed(&f);
        assert_eq!(of_windows.variants(), [VARIANT]);
        assert!(passed(&of_windows, "soak", VARIANT) && passed(&of_windows, "bench", VARIANT));
        linux_prepared(&f);
        let both = owed(&f);
        assert_eq!(both.variants(), [LINUX, VARIANT]);
        // what the record held of Windows is as it was: each item with its result, and the variant's binary
        for item in &of_windows.items {
            assert!(both.items.contains(item), "{item:?} in {both:?}");
        }
        assert_eq!(both.binaries.get(VARIANT), of_windows.binaries.get(VARIANT));
        assert_eq!(both.binaries.get(LINUX), Some(&f.binary_on("linux")));
        assert!(passed(&both, "soak", LINUX));
        assert_eq!(
            both.item(fu::kind("bench").unwrap(), Some(LINUX))
                .map(|item| &item.state),
            Some(&fu::State::Owed)
        );
        // Linux first, then Windows: the same record, byte for byte
        let g = checkout();
        linux_prepared(&g);
        let of_linux = owed(&g);
        assert_eq!(of_linux.variants(), [LINUX]);
        assert!(passed(&of_linux, "soak", LINUX));
        windows_prepared(&g);
        let other = owed(&g);
        for item in &of_linux.items {
            assert!(other.items.contains(item), "{item:?} in {other:?}");
        }
        assert_eq!(other.binaries.get(LINUX), of_linux.binaries.get(LINUX));
        assert_eq!(other, both);
        assert_eq!(
            read(&fu::record_path(&g.repo, OWING)),
            read(&fu::record_path(&f.repo, OWING))
        );
    }

    /// Windows and Linux are prepared in a checkout each. Nothing joins two records: the record of the first
    /// checkout is carried into the second before its `prepare`, or no draft is made.
    #[test]
    fn test_the_follow_up_record_is_carried_from_one_checkout_to_the_other() {
        let on_linux = checkout();
        let linux_dist = linux_prepared(&on_linux);
        // not carried: the Windows checkout's record names Windows only, and no draft is made of the Linux folder
        let alone = checkout();
        let windows_dist = windows_prepared(&alone);
        assert_eq!(owed(&alone).variants(), [VARIANT]);
        assert_eq!(
            fu::publish_problems(&alone.repo, &windows_dist, OWING),
            Vec::<String>::new()
        );
        let found = fu::publish_problems(&alone.repo, &linux_dist, OWING);
        assert_eq!(found.len(), 2, "{found:?}");
        assert_eq!(
            found[0],
            format!(
                "docs/perf/follow-up/{OWING}.json does not name {LINUX}, which the folder holds: prepare each \
                 variant with this repository"
            )
        );
        // and the variant that record does name is not in this folder
        assert!(
            found[1].starts_with(&format!(
                "docs/perf/follow-up/{OWING}.json names {VARIANT}, and the folder holds no build of it: "
            )),
            "{found:?}"
        );
        // carried before the second prepare: one record of both, with what the first checkout recorded
        let on_windows = checkout();
        let carried = fu::record_path(&on_windows.repo, OWING);
        fs::create_dir_all(carried.parent().unwrap()).unwrap();
        fs::copy(fu::record_path(&on_linux.repo, OWING), &carried).unwrap();
        let windows_dist = windows_prepared(&on_windows);
        let record = owed(&on_windows);
        assert_eq!(record.variants(), [LINUX, VARIANT]);
        for item in &owed(&on_linux).items {
            assert!(record.items.contains(item), "{item:?} in {record:?}");
        }
        assert_eq!(record.binaries.get(LINUX), owed(&on_linux).binaries.get(LINUX));
        // the record names both, so the release goes out as one folder of both, and neither folder alone
        let name = fu::record_name(OWING);
        for (dist, other) in [(&windows_dist, LINUX), (&linux_dist, VARIANT)] {
            let found = fu::publish_problems(&on_windows.repo, dist, OWING);
            assert_eq!(found.len(), 1, "{found:?}");
            assert!(
                found[0].starts_with(&format!("{name} names {other}, and the folder holds no build of it: ")),
                "{found:?}"
            );
        }
        let both = on_windows.dist.with_file_name("dist-both");
        fs::create_dir_all(&both).unwrap();
        for dist in [&windows_dist, &linux_dist] {
            for entry in fs::read_dir(dist).unwrap() {
                let file = entry.unwrap().file_name();
                if file.to_string_lossy().starts_with("BUILDINFO-") {
                    fs::copy(dist.join(&file), both.join(&file)).unwrap();
                }
            }
        }
        assert_eq!(
            fu::publish_problems(&on_windows.repo, &both, OWING),
            Vec::<String>::new()
        );
    }
}

/// ROADMAP P3.23: no variant is left without a release by an oversight. `publish` holds the folder against the
/// repository's records: the variants the releases before were made for, and the ones this release was prepared
/// for.
mod left_out_variant_tests {
    use super::linux_manifest_tests::{released_with, LINUX};
    use super::*;
    use crate::release::follow_up as fu;

    const WIN_SSE4: &str = "win-x64-sse4";
    const LINUX_SSE4: &str = "linux-x64-sse4";
    const OLDER: &str = "0.1.12";
    const BEFORE: &str = "0.1.13";
    const NEW: &str = "0.1.14";
    const AFTER: &str = "0.1.15";
    /// The build of the releases before the one that is published, which is `BUILD`.
    const FROM: &str = "160.0.8195.8001";

    /// The record of Thoron `thoron` in `repo`, made for `variants` and owing nothing.
    fn released(repo: &Path, thoron: &str, variants: &[&str]) {
        let hash = "ab".repeat(32);
        let binaries: Vec<(&str, &str)> = variants.iter().map(|v| (*v, hash.as_str())).collect();
        let build = if thoron == NEW { BUILD } else { FROM };
        released_with(repo, thoron, build, variants, &binaries);
    }

    /// A repository with the record of each of `releases`: its version and the variants it was made for.
    fn books(releases: &[(&str, &[&str])]) -> Temp {
        let repo = Temp::new("left-out-books");
        for (thoron, variants) in releases {
            released(repo.path(), thoron, variants);
        }
        repo
    }

    /// A folder with the build record of each of `variants`, which is what these gates read of a release folder.
    fn folder(variants: &[&str]) -> Temp {
        let dist = Temp::new("left-out-dist");
        for variant in variants {
            fs::write(dist.join(&format!("BUILDINFO-{BUILD}-{variant}.json")), "{}").unwrap();
        }
        dist
    }

    /// What the gate says of Thoron `thoron` in a folder of `held`, with `--without` given for each of `without`.
    fn left_out_of(repo: &Temp, thoron: &str, held: &[&str], without: &[&str]) -> Vec<String> {
        let without: Vec<String> = without.iter().map(|v| v.to_string()).collect();
        fu::left_out_problems(repo.path(), folder(held).path(), thoron, &without)
    }

    /// The same of Thoron 0.1.14.
    fn left_out(repo: &Temp, held: &[&str], without: &[&str]) -> Vec<String> {
        left_out_of(repo, NEW, held, without)
    }

    fn says(newest: &str, variant: &str) -> String {
        format!(
            "Thoron {newest} is the newest release made for {variant}, and the folder holds no build of it: \
             copies of {variant} would be offered nothing by this release. Prepare it and combine it in, or \
             give --without {variant} when it is left out on purpose"
        )
    }

    /// The first Linux release: Thoron 0.1.13 was made for the two Windows variants, so 0.1.14 goes out with
    /// Linux beside them or without it. A first release has none before it.
    #[test]
    fn test_a_release_with_every_variant_of_the_ones_before_is_published_whatever_it_adds() {
        let repo = books(&[(BEFORE, &[VARIANT, WIN_SSE4])]);
        for held in [&[VARIANT, WIN_SSE4][..], &[VARIANT, WIN_SSE4, LINUX, LINUX_SSE4]] {
            assert_eq!(left_out(&repo, held, &[]), Vec::<String>::new(), "{held:?}");
        }
        assert_eq!(left_out(&books(&[]), &[VARIANT], &[]), Vec::<String>::new());
    }

    /// A halted release counts as any other: copies of it are out. A folder of one variant that was never
    /// combined is held to the same, and the record of the release that is published, or of a later one, is not
    /// one before it.
    #[test]
    fn test_a_release_without_a_variant_of_the_one_before_is_refused() {
        let repo = books(&[
            (OLDER, &[VARIANT, WIN_SSE4]),
            (BEFORE, &[VARIANT, WIN_SSE4, LINUX, LINUX_SSE4]),
        ]);
        assert_eq!(
            left_out(&repo, &[VARIANT, WIN_SSE4], &[]),
            [says(BEFORE, LINUX), says(BEFORE, LINUX_SSE4)]
        );
        assert_eq!(
            left_out(&repo, &[LINUX], &[]),
            [says(BEFORE, LINUX_SSE4), says(BEFORE, VARIANT), says(BEFORE, WIN_SSE4)]
        );
        let own = books(&[(BEFORE, &[VARIANT]), (NEW, &[VARIANT, LINUX])]);
        assert_eq!(left_out(&own, &[VARIANT], &[]), Vec::<String>::new());
        let later = books(&[(BEFORE, &[VARIANT]), (AFTER, &[VARIANT, LINUX])]);
        assert_eq!(left_out(&later, &[VARIANT], &[]), Vec::<String>::new());
    }

    /// Every release before counts, not the newest alone: a variant that one release left out is asked for by the
    /// next, named with the newest release that was made for it. Held to the newest release alone, the release
    /// after an urgent one of a single variant would drop the others for good and say nothing.
    #[test]
    fn test_a_variant_an_older_release_had_is_asked_for_until_it_is_back() {
        let repo = books(&[(OLDER, &[VARIANT, WIN_SSE4, LINUX]), (BEFORE, &[VARIANT])]);
        assert_eq!(
            left_out(&repo, &[VARIANT], &[]),
            [says(OLDER, LINUX), says(OLDER, WIN_SSE4)]
        );
        assert_eq!(left_out(&repo, &[VARIANT, LINUX], &[]), [says(OLDER, WIN_SSE4)]);
        assert_eq!(left_out(&repo, &[VARIANT, LINUX], &[WIN_SSE4]), Vec::<String>::new());
        assert_eq!(left_out(&repo, &[VARIANT, WIN_SSE4, LINUX], &[]), Vec::<String>::new());
        // once it is back, the release after is held to it as to any other
        let back = books(&[
            (OLDER, &[VARIANT, LINUX]),
            (BEFORE, &[VARIANT]),
            (NEW, &[VARIANT, LINUX]),
        ]);
        assert_eq!(left_out_of(&back, AFTER, &[VARIANT], &[]), [says(NEW, LINUX)]);
        // the newest is the highest version as a number: 0.1.100 is above 0.1.99
        let many = books(&[("0.1.99", &[VARIANT, LINUX]), ("0.1.100", &[VARIANT, LINUX])]);
        assert_eq!(left_out_of(&many, "0.1.101", &[VARIANT], &[]), [says("0.1.100", LINUX)]);
        let hundred = books(&[("0.1.99", &[VARIANT, LINUX])]);
        assert_eq!(
            left_out_of(&hundred, "0.1.100", &[VARIANT], &[]),
            [says("0.1.99", LINUX)]
        );
    }

    /// `--without` says that a variant is left out on purpose. A name no release before was made for, or one the
    /// folder holds, is a mistake and is not passed over. Nothing remembers it: the release after is asked for
    /// the variant again, and says `--without` again when it leaves it out too.
    #[test]
    fn test_without_names_what_is_left_out_on_purpose_and_is_said_again_by_the_next_release() {
        let repo = books(&[(BEFORE, &[VARIANT, WIN_SSE4, LINUX, LINUX_SSE4])]);
        assert_eq!(
            left_out(&repo, &[VARIANT, WIN_SSE4], &[LINUX, LINUX_SSE4]),
            Vec::<String>::new()
        );
        assert_eq!(
            left_out(&repo, &[VARIANT, WIN_SSE4], &[LINUX]),
            [says(BEFORE, LINUX_SSE4)]
        );
        assert_eq!(
            left_out(&repo, &[VARIANT, WIN_SSE4, LINUX], &[LINUX, "linux-x64-sse"]),
            [
                says(BEFORE, LINUX_SSE4),
                format!("--without {LINUX}: the folder holds a build of it"),
                format!("--without linux-x64-sse: no release before Thoron {NEW} was made for it"),
            ]
        );
        assert_eq!(
            left_out(&books(&[]), &[VARIANT], &[LINUX]),
            [format!(
                "--without {LINUX}: no release before Thoron {NEW} was made for it"
            )]
        );
        // Thoron 0.1.14 went out without Linux; 0.1.15 is asked for it, and may leave it out again
        let skipped = books(&[(BEFORE, &[VARIANT, LINUX]), (NEW, &[VARIANT])]);
        assert_eq!(left_out_of(&skipped, AFTER, &[VARIANT], &[]), [says(BEFORE, LINUX)]);
        assert_eq!(left_out_of(&skipped, AFTER, &[VARIANT], &[LINUX]), Vec::<String>::new());
        assert_eq!(
            left_out_of(&skipped, AFTER, &[VARIANT, LINUX], &[]),
            Vec::<String>::new()
        );
    }

    /// What the releases before were made for must be known: a record of one that cannot be read stops the
    /// release, the newest and an older one alike and whatever --without says, and so do a record under a name
    /// that is no version and a folder of records that cannot be listed.
    #[test]
    fn test_a_release_before_that_cannot_be_read_stops_the_release() {
        let unknown = ", so what the releases before were made for is not known";
        for unread in [&[BEFORE][..], &[OLDER], &[OLDER, BEFORE]] {
            let repo = books(&[(OLDER, &[VARIANT]), (BEFORE, &[VARIANT])]);
            for thoron in unread {
                fs::write(fu::record_path(repo.path(), thoron), "{}").unwrap();
            }
            let found = left_out(&repo, &[VARIANT], &[]);
            assert_eq!(found.len(), unread.len(), "{found:?}");
            for (line, thoron) in found.iter().zip(unread) {
                assert!(
                    line.starts_with(&format!("docs/perf/follow-up/{thoron}.json ")),
                    "{found:?}"
                );
                assert!(
                    line.ends_with(&format!("{unknown}: put it right from the repository's history")),
                    "{found:?}"
                );
            }
            assert_eq!(left_out(&repo, &[VARIANT], &[LINUX]), found);
        }
        // a record copied under a name that is no version is not read as one, and is not passed over either
        let misnamed = books(&[(OLDER, &[VARIANT]), (BEFORE, &[VARIANT, LINUX])]);
        fs::rename(
            fu::record_path(misnamed.path(), BEFORE),
            misnamed.join(fu::FOLDER).join("v0.1.13.json"),
        )
        .unwrap();
        assert_eq!(
            left_out(&misnamed, &[VARIANT], &[]),
            [format!(
                "docs/perf/follow-up/v0.1.13.json is named for no Thoron version{unknown}: the folder holds the \
                 records of releases only"
            )]
        );
        // a file where the folder of the records should be is not a repository without records
        let none = Temp::new("left-out-no-books");
        put(&none.join(fu::FOLDER), b"");
        assert_eq!(
            fu::left_out_problems(none.path(), folder(&[VARIANT]).path(), NEW, &[]),
            [format!("docs/perf/follow-up cannot be listed{unknown}")]
        );
    }

    /// A release goes out with every variant it was prepared for: its record names them, and each owes its own
    /// measurements. A folder without one of them is refused while the record can still be made again, and
    /// --without does not get it past: the record would owe the measurements of a build nobody has.
    #[test]
    fn test_a_folder_without_a_variant_its_own_record_names_is_not_published() {
        let repo = books(&[(BEFORE, &[VARIANT, LINUX]), (NEW, &[VARIANT, LINUX])]);
        let name = fu::record_name(NEW);
        assert_eq!(
            fu::publish_problems(repo.path(), folder(&[VARIANT, LINUX]).path(), NEW),
            Vec::<String>::new()
        );
        let owed = [format!(
            "{name} names {LINUX}, and the folder holds no build of it: combine the folder of every variant \
             that was prepared. For a release without {LINUX}, delete {name} by hand in every checkout (the \
             release is not published yet), prepare the other variants again, and give publish --without \
             {LINUX} when an earlier release was made for it"
        )];
        assert_eq!(fu::publish_problems(repo.path(), folder(&[VARIANT]).path(), NEW), owed);
        // the two gates are apart: --without answers for the releases before, never for the release's own record
        assert_eq!(left_out(&repo, &[VARIANT], &[LINUX]), Vec::<String>::new());
        assert_eq!(left_out(&repo, &[VARIANT], &[]), [says(BEFORE, LINUX)]);
        // a folder with no build record says that, and not once more for each variant
        let empty = Temp::new("left-out-empty");
        let found = fu::publish_problems(repo.path(), empty.path(), NEW);
        assert_eq!(found.len(), 1, "{found:?}");
        assert!(found[0].starts_with("the folder holds no build record"), "{found:?}");
        assert_eq!(
            fu::left_out_problems(repo.path(), empty.path(), NEW, &[LINUX.to_string()]),
            Vec::<String>::new()
        );
    }

    /// The whole command: the folder of one variant is refused when a release before was made for another,
    /// `--without` lets it through, and the person who makes the draft is told what those copies will read.
    #[test]
    fn test_publish_takes_without_and_says_what_those_copies_read() {
        let f = ReleaseFixture::new();
        f.set_version(BUILD, Some(NEW));
        *f.tags.borrow_mut() = vec!["v0.1.5".into(), "v0.1.9".into(), format!("v{BEFORE}")];
        released(&f.repo, BEFORE, &[VARIANT, LINUX]);
        let (code, out, err) = f.prepare_with(&f.with_manifest(&[]), Prep::default(), |_| {});
        assert_eq!(code, 0, "{out}{err}");
        f.minisign_stand_in(None);
        let publish = |more: &[String]| {
            let calls = RefCell::new(Vec::new());
            let mut args = f.publish_args(None, NEW, None);
            args.extend_from_slice(more);
            let (code, out, err) = f.publish_told(&args, now(), &calls);
            let asked = calls.borrow().len();
            (code, out, err, asked)
        };
        let (code, out, err, asked) = publish(&[]);
        assert_eq!((code, asked), (1, 0), "{out}{err}");
        assert!(
            err.contains(&format!("release: variants: {}", says(BEFORE, LINUX))),
            "{err}"
        );
        assert!(out.contains("nothing was published"), "{out}");
        // given twice, it is said once
        let (code, out, err, asked) = publish(&argv!["--without", LINUX, "--without", LINUX]);
        assert_eq!((code, asked), (0, 1), "{out}{err}");
        assert!(out.contains(&format!("draft release v{NEW} created")), "{out}");
        let told = format!(
            "release: the draft has no package of {LINUX}: its copies read that Thoron {NEW} is available, but not \
             yet for this type of computer. Say in the draft's notes that it is left out. The next release is \
             asked for {LINUX} again"
        );
        assert_eq!(out.matches(&told).count(), 1, "{out}");
        // a name written wrongly is refused, and nothing is asked of GitHub
        let (code, out, err, asked) = publish(&argv!["--without", LINUX, "--without", "linux-x64-avx"]);
        assert_eq!((code, asked), (1, 0), "{out}{err}");
        assert!(
            err.contains(&format!(
                "release: variants: --without linux-x64-avx: no release before Thoron {NEW} was made for it"
            )),
            "{err}"
        );
    }

    fn tags(list: &[&str]) -> Vec<String> {
        list.iter().map(|tag| tag.to_string()).collect()
    }

    fn behind(thoron: &str) -> String {
        format!(
            "Thoron {thoron} is published, and docs/perf/follow-up/{thoron}.json is not in the repository: this \
             checkout is behind the releases, so what the releases before this one were made for and owe is not \
             known. Bring main up to date. A folder that was prepared with this checkout is prepared again, \
             since the gates of prepare read the same records. Then run publish again"
        )
    }

    /// What GitHub lists as published is held against the repository's records: a release from Thoron 0.1.10 on,
    /// below the one that is published, without a record here means that the checkout is behind the releases, and
    /// the gates that read the earlier records would pass over it. A tag that is no release tag, a release from
    /// before the records, the release itself and a later one name no record that must be here.
    #[test]
    fn test_a_checkout_whose_records_are_behind_the_published_releases_is_refused() {
        let win: &[&str] = &[VARIANT, WIN_SSE4];
        // GitHub's list of the day this check was written, with the records main held then
        let listed = tags(&[
            "v0.1.13",
            "v0.1.12",
            "v0.1.11",
            "v0.1.10",
            "adblock-resources",
            "v0.1.9",
            "v0.1.5",
        ]);
        let repo = books(&[("0.1.10", win), ("0.1.11", win), (OLDER, win), (BEFORE, win)]);
        assert_eq!(fu::behind_problems(repo.path(), &listed, NEW), Vec::<String>::new());
        // the record of the newest release is not here; then two are not, and each is named, the lowest first
        let repo = books(&[("0.1.10", win), ("0.1.11", win), (OLDER, win)]);
        assert_eq!(fu::behind_problems(repo.path(), &listed, NEW), [behind(BEFORE)]);
        let repo = books(&[("0.1.10", win), (OLDER, win)]);
        assert_eq!(
            fu::behind_problems(repo.path(), &listed, NEW),
            [behind("0.1.11"), behind(BEFORE)]
        );
        // a tag that is listed twice is one release
        let twice = tags(&["v0.1.13", "v0.1.13", "v0.1.12"]);
        assert_eq!(
            fu::behind_problems(books(&[(OLDER, win)]).path(), &twice, NEW),
            [behind(BEFORE)]
        );
        // the release that is published and a later one are not before it
        let repo = books(&[("0.1.10", win), ("0.1.11", win), (OLDER, win), (BEFORE, win)]);
        let later = tags(&["v0.1.15", "v0.1.14", "v0.1.13", "v0.1.12", "v0.1.11", "v0.1.10"]);
        assert_eq!(fu::behind_problems(repo.path(), &later, NEW), Vec::<String>::new());
        // what is no release tag names no record, and nothing of such a name is looked for
        let odd = tags(&[
            "v0.1.13/../../x",
            "0.1.13",
            "V0.1.13",
            "v0.1",
            "v0.1.13.1",
            "v0.1.13-rc1",
            "v00.1.13",
            "v0.01.13",
            "",
        ]);
        assert_eq!(fu::behind_problems(books(&[]).path(), &odd, NEW), Vec::<String>::new());
        // nothing is published yet, and a version that is none is left to the gates that say so
        assert_eq!(fu::behind_problems(books(&[]).path(), &[], NEW), Vec::<String>::new());
        assert_eq!(
            fu::behind_problems(books(&[]).path(), &listed, "next"),
            Vec::<String>::new()
        );
    }

    /// The question that is put to GitHub and the reading of its answer. Drafts are left out and the limit is
    /// given, since gh lists 30 releases unless it is told. An answer of as many tags as were asked for may have
    /// been cut short. A gh that fails is quoted, so that the person reads why: not logged in, no network.
    #[test]
    fn test_the_question_to_github_and_the_reading_of_its_answer() {
        use crate::version as v;
        assert_eq!(
            v::published_command("KuchiSofts/thoron"),
            tags(&[
                "gh",
                "release",
                "list",
                "--repo",
                "KuchiSofts/thoron",
                "--exclude-drafts",
                "--limit",
                "1000",
                "--json",
                "tagName",
                "--jq",
                ".[].tagName",
            ])
        );
        assert_eq!(
            v::published_answer("v0.1.13\nv0.1.12\nadblock-resources\n"),
            Ok(tags(&["v0.1.13", "v0.1.12", "adblock-resources"]))
        );
        assert_eq!(v::published_answer(""), Ok(Vec::new()));
        assert_eq!(
            v::published_answer(&"v0.1.1\n".repeat(999)).map(|tags| tags.len()),
            Ok(999)
        );
        assert_eq!(
            v::published_answer(&"v0.1.1\n".repeat(1000)),
            Err("gh listed 1000 releases, as many as it was asked for: the list may have been cut short".to_string())
        );
        assert_eq!(
            v::published_failure(4, "\nTo get started with GitHub CLI, please run:  gh auth login\n\n"),
            "gh ended with status 4: To get started with GitHub CLI, please run:  gh auth login"
        );
        assert_eq!(v::published_failure(1, " \n"), "gh ended with status 1");
        // another program's line on its way to the terminal: cut, and without its control characters
        let said = v::published_failure(1, &format!("first line\n\u{1b}[31merror: {}\u{7}", "x".repeat(400)));
        assert_eq!(
            said,
            format!(
                "gh ended with status 1: [31merror: {}",
                "x".repeat(200 - "[31merror: ".len())
            )
        );
    }

    /// The whole command: GitHub is asked for its releases once everything read here passed, and before the draft
    /// is made. A published release without a record here stops the draft, and so does a list that cannot be
    /// read. A folder that is refused for another reason is never taken to GitHub.
    #[test]
    fn test_publish_asks_github_for_its_releases_before_the_draft() {
        let f = ReleaseFixture::new();
        f.set_version(BUILD, Some(NEW));
        *f.tags.borrow_mut() = vec!["v0.1.5".into(), "v0.1.9".into(), format!("v{BEFORE}")];
        released(&f.repo, BEFORE, &[VARIANT]);
        let (code, out, err) = f.prepare_with(&f.with_manifest(&[]), Prep::default(), |_| {});
        assert_eq!(code, 0, "{out}{err}");
        f.minisign_stand_in(None);
        let publish = |more: &[String]| {
            let calls = RefCell::new(Vec::new());
            f.published_asks.borrow_mut().clear();
            let mut args = f.publish_args(None, NEW, None);
            args.extend_from_slice(more);
            let (code, out, err) = f.publish_told(&args, now(), &calls);
            let drafts = calls.borrow().len();
            (code, out, err, drafts, f.published_asks.borrow().clone())
        };
        let asked_once = vec!["KuchiSofts/thoron".to_string()];
        // the records hold every release GitHub lists: the draft is made, after one question
        *f.published.borrow_mut() = Ok(tags(&[&format!("v{BEFORE}"), "adblock-resources", "v0.1.9", "v0.1.5"]));
        let (code, out, err, drafts, asked) = publish(&[]);
        assert_eq!((code, drafts), (0, 1), "{out}{err}");
        assert_eq!(asked, asked_once);
        // a release is published that this checkout holds no record of
        *f.published.borrow_mut() = Ok(tags(&[&format!("v{BEFORE}"), &format!("v{OLDER}")]));
        let (code, out, err, drafts, asked) = publish(&[]);
        assert_eq!((code, drafts), (1, 0), "{out}{err}");
        assert_eq!(asked, asked_once);
        let problems: Vec<&str> = err.lines().filter(|line| line.starts_with("release: ")).collect();
        assert_eq!(problems, [format!("release: follow-up: {}", behind(OLDER))], "{err}");
        assert!(out.contains("nothing was published"), "{out}");
        // the list cannot be read
        *f.published.borrow_mut() = Err("gh: no answer".into());
        let (code, out, err, drafts, asked) = publish(&[]);
        assert_eq!((code, drafts), (1, 0), "{out}{err}");
        assert_eq!(asked, asked_once);
        assert!(
            err.contains(
                "release: follow-up: the published releases of KuchiSofts/thoron cannot be listed (gh: no answer), \
                 so whether the records of --repo are behind them is not known"
            ),
            "{err}"
        );
        // a folder that is refused here is not taken to GitHub at all
        *f.published.borrow_mut() = Ok(Vec::new());
        let (code, out, err, drafts, asked) = publish(&argv!["--without", LINUX]);
        assert_eq!((code, drafts), (1, 0), "{out}{err}");
        assert_eq!(asked, Vec::<String>::new());
    }
}

#[test]
fn test_the_command_line_names_the_tool_and_its_commands() {
    let (mut out, mut err) = (Vec::new(), Vec::new());
    assert_eq!(rel::main(&argv!["--help"], &mut out, &mut err), 0);
    let help = String::from_utf8_lossy(&out);
    assert!(
        help.starts_with("usage: thoron-release release [-h] {prepare,combine,publish} ..."),
        "{help}"
    );
    assert!(help.contains("thoron-release release prepare --src <chromium src>"));
    let (mut out, mut err) = (Vec::new(), Vec::new());
    assert_eq!(rel::main(&argv!["ship"], &mut out, &mut err), 2);
    assert!(String::from_utf8_lossy(&err).contains("invalid choice: 'ship'"));
}

/// What the side-by-side runs with the restored Python script showed (FINAL-CHECK-PLAN, section 2), pinned: where the
/// script stopped with a traceback, the program stops too, with its last line and exit status 1.
mod parity_tests {
    use super::*;
    use thoron_common::pyjson;

    fn tree(files: &[(&str, &[u8])]) -> Temp {
        let tmp = Temp::new("release-parity");
        for (name, data) in files {
            put(&tmp.join(name), data);
        }
        tmp
    }

    fn arg(tmp: &Temp, name: &str) -> String {
        tmp.join(name).to_string_lossy().into_owned()
    }

    #[test]
    fn test_a_version_file_without_its_numbers_stops_with_a_key_error() {
        let tmp = tree(&[("chrome/VERSION", b"MAJOR=158\nMINOR=0\nBUILD=8127\n")]);
        assert_eq!(
            rel::read_version(tmp.path()).unwrap_err(),
            Error::Crash("KeyError: 'PATCH'".into())
        );
    }

    #[test]
    fn test_an_unknown_platform_stops_with_the_release_args_traceback() {
        let tmp = tree(&[
            ("out/args.gn", b""),
            ("BUILDINFO.json", b"{}"),
            ("src/chrome/VERSION", b"MAJOR=1\n"),
        ]);
        let argv = argv![
            "prepare",
            "--src",
            arg(&tmp, "src"),
            "--out",
            arg(&tmp, "out"),
            "--buildinfo",
            arg(&tmp, "BUILDINFO.json"),
            "--dist",
            arg(&tmp, "dist"),
            "--repo",
            arg(&tmp, "repo"),
            "--platform",
            "mac",
            "--variant",
            "win-x64-avx2",
            "--previous",
            "1.2.3.4",
            "--since",
            "v0",
            "--chromium-old",
            "1.2.3.4"
        ];
        let (mut out, mut err) = (Vec::new(), Vec::new());
        assert_eq!(rel::main(&argv, &mut out, &mut err), 1);
        assert_eq!(
            String::from_utf8_lossy(&err),
            "tools.build.release_args.ArgsError: unknown platform 'mac' (expected one of win, linux)\n"
        );
        assert!(out.is_empty());
    }

    #[test]
    fn test_combine_shows_its_folders_as_sources() {
        // argparse's metavar is the dest, and --from keeps its folders as `sources`
        let (mut out, mut err) = (Vec::new(), Vec::new());
        assert_eq!(rel::main(&argv!["combine"], &mut out, &mut err), 2);
        let err = String::from_utf8_lossy(&err);
        assert!(err.contains("--from SOURCES --dist DIST"), "{err}");
    }

    #[test]
    fn test_only_false_itself_is_a_clean_tree() {
        let record = |dirty: &str| {
            pyjson::loads(&format!(
                r#"{{"source_tag": "v0.1.2", "chromium_tag": "158.0.8127.30", "thoron_commit": "{}",
                    "thoron_dirty": {dirty}}}"#,
                "0".repeat(40)
            ))
            .unwrap()
        };
        let problems = |dirty: &str| rel::source_problems(&record(dirty), Some("0.1.2"), Some("158.0.8127.30"));
        assert!(problems("false").is_empty());
        for dirty in ["0", "0.0", "null", "\"\"", "[]"] {
            assert_eq!(
                problems(dirty),
                vec![
                    "the build was not made from a tree with nothing uncommitted (thoron_dirty): the source tag \
                     would not hold what was built"
                        .to_string()
                ],
                "{dirty}"
            );
        }
    }

    fn network(runs: &str) -> Result<Vec<String>, Error> {
        let report = format!(r#"{{"build": "{BUILD}", "runs": {runs}}}"#);
        let tmp = tree(&[
            ("docs/security/NETWORK.md", b"`a.example.com`\n"),
            ("net.json", report.as_bytes()),
        ]);
        rel::network_report_problems(Some(&tmp.join("net.json")), BUILD, "win", tmp.path())
    }

    #[test]
    fn test_the_network_report_is_iterated_as_python_iterates_it() {
        let crash = |text: &str| Err(Error::Crash(text.into()));
        assert_eq!(
            network(r#"{"a": 1}"#),
            crash("AttributeError: 'str' object has no attribute 'get'")
        );
        assert_eq!(network("5"), crash("TypeError: 'int' object is not iterable"));
        assert_eq!(network("null"), crash("TypeError: 'NoneType' object is not iterable"));
        let unknown = |hosts: &str| Ok(vec![format!("contacted, but not in docs/security/NETWORK.md: {hosts}")]);
        assert_eq!(
            network(r#"[{"hosts": ["b.example.com", "a.example.com"]}]"#),
            unknown("b.example.com")
        );
        assert_eq!(network(r#"[{"hosts": "ab"}]"#), unknown("a, b"));
        assert_eq!(
            network(r#"[{"hosts": [1]}]"#),
            crash("TypeError: sequence item 0: expected str instance, int found")
        );
        assert_eq!(
            network(r#"[{"hosts": [2, 1.5]}]"#),
            crash("TypeError: sequence item 0: expected str instance, float found")
        );
        // ints past 2**127 compare exactly (Python: sorted({2**130 + 1, 2.0**130}) puts the float first)
        assert_eq!(
            network(r#"[{"hosts": [1361129467683753853853498429727072845825, 1.361129467683754e+39]}]"#),
            crash("TypeError: sequence item 0: expected str instance, float found")
        );
        let huge = format!("1{}", "0".repeat(400));
        assert_eq!(
            network(&format!(r#"[{{"hosts": [{huge}, -{huge}, 1e308]}}]"#)),
            crash("TypeError: sequence item 0: expected str instance, int found")
        );
    }

    #[test]
    fn test_a_report_that_is_not_utf8_stops_prepare() {
        let tmp = tree(&[("soak.txt", b"\xff"), ("update.txt", b"Build: \xff\n")]);
        let decode = |at: usize| {
            Error::Release(format!(
                "'utf-8' codec can't decode byte 0xff in position {at}: invalid start byte"
            ))
        };
        assert_eq!(
            rel::soak_problems(Some(&tmp.join("soak.txt")), BUILD).unwrap_err(),
            decode(0)
        );
        assert_eq!(
            rel::sandbox_evidence_problems(Some(&tmp.join("soak.txt")), BUILD, "win").unwrap_err(),
            decode(0)
        );
        assert_eq!(
            rel::update_check_problems(Some(&tmp.join("update.txt")), BUILD, "1.2.3.4", false).unwrap_err(),
            decode(7)
        );
        assert_eq!(
            rel::installed_update_check_problems(Some(&tmp.join("update.txt")), BUILD, "1.2.3.4", false, "win")
                .unwrap_err(),
            decode(7)
        );
    }

    #[test]
    fn test_the_soak_s_hours_are_read_as_python_s_float_reads_them() {
        let eight: String = [0x668, 0x2e, 0x660, 0x660]
            .iter()
            .filter_map(|c| char::from_u32(*c))
            .collect();
        let text = format!("Soak: {eight} h, x\nBuild: {BUILD}\nSOAK: PASSED\n");
        let tmp = tree(&[("soak.txt", text.as_bytes())]);
        assert_eq!(
            rel::soak_problems(Some(&tmp.join("soak.txt")), BUILD).unwrap(),
            Vec::<String>::new()
        );
    }

    #[test]
    fn test_a_soak_with_a_setting_under_test_is_not_the_release_s() {
        let text = format!(
            "Soak: 8.00 h, x\r\nBuild: {BUILD}\r\nSetting under test: renderer-process-limit-20: --renderer-process-limit=20\r\nSOAK: PASSED\r\n"
        );
        let tmp = tree(&[("soak.txt", text.as_bytes())]);
        assert_eq!(
            rel::soak_problems(Some(&tmp.join("soak.txt")), BUILD).unwrap(),
            vec![
                "the soak test ran with a setting under test (renderer-process-limit-20: --renderer-process-limit=20): \
                 soak the build as it ships, without --setting"
                    .to_string()
            ]
        );
    }

    #[test]
    fn test_a_benchmark_that_is_not_an_object_stops_with_a_traceback() {
        let tmp = tree(&[("docs/perf/baseline.json", b"{}"), ("bench.json", b"[]")]);
        assert_eq!(
            rel::performance_problems(
                tmp.path(),
                Some(&tmp.join("bench.json")),
                Some("0.1.2"),
                crate::perf_gate::System::Windows
            )
            .unwrap_err(),
            Error::Crash("AttributeError: 'list' object has no attribute 'get'".into())
        );
    }

    #[test]
    fn test_an_older_release_whose_package_is_no_zip_stops_with_a_traceback() {
        let tmp = tree(&[
            ("old/thoron-158.0.8127.2900-win-x64-avx2-portable.zip", b"not a zip"),
            ("old/thoron-158.0.8127.2900-win-x64-avx2-installer.exe", b"old"),
        ]);
        let mut run = |_: &[String]| -> Result<(), Error> { Ok(()) };
        assert_eq!(
            rel::older_installed(&tmp.join("old"), "win-x64-avx2", "7z", &tmp.join("into"), &mut run).unwrap_err(),
            Error::Crash("zipfile.BadZipFile: File is not a zip file".into())
        );
    }

    #[test]
    fn test_the_review_s_two_wrong_shapes_are_refused_as_python_did() {
        // A: runs as an object: Python iterated its keys and stopped with a traceback (exit 1, nothing packaged)
        assert_eq!(
            network(r#"{"1": {"hosts": {"tracker.example.net": 2}}}"#),
            Err(Error::Crash(
                "AttributeError: 'str' object has no attribute 'get'".into()
            ))
        );
        // B: hosts as a string: Python iterated its characters, none of which the page lists
        assert_eq!(
            network(r#"[{"hosts": "tracker.example.net"}]"#),
            Ok(vec![
                "contacted, but not in docs/security/NETWORK.md: ., a, c, e, k, l, m, n, p, r, t, x".to_string()
            ])
        );
        assert_eq!(
            network(r#"[{"hosts": 3}]"#),
            Err(Error::Crash("TypeError: 'int' object is not iterable".into()))
        );
    }

    fn prepare_on(platform: &str, f: &ReleaseFixture, more: &[String]) -> (i32, String, String) {
        let mut args = argv![
            "prepare",
            "--src",
            f.src,
            "--out",
            f.out,
            "--platform",
            platform,
            "--variant",
            VARIANT,
            "--previous",
            "156.0.8078.28",
            "--buildinfo",
            f.buildinfo,
            "--dist",
            f.dist,
            "--repo",
            f.repo,
            "--since",
            "v0.1.1",
            "--chromium-old",
            "156.0.8078.80"
        ];
        args.extend(more.iter().cloned());
        f.main(&args, now(), |_| {})
    }

    #[test]
    fn test_a_build_without_chrome_7z_and_signing_on_linux_are_problems() {
        let f = ReleaseFixture::new();
        fs::remove_file(f.out.join("chrome.7z")).unwrap();
        let (code, out, err) = f.prepare(&[]);
        assert_eq!(code, 1, "{out}{err}");
        assert!(err.contains("release: missing chrome.7z\n"), "{err}");
        let command = f.root().join("sign.json");
        fs::write(&command, r#"["signer"]"#).unwrap();
        let (code, _, err) = prepare_on("linux", &f, &argv!["--authenticode-command", command]);
        assert_eq!(code, 1);
        assert!(
            err.contains("release: authenticode: Authenticode signing is for a Windows release\n"),
            "{err}"
        );
    }

    #[test]
    fn test_authenticode_through_prepare() {
        let f = ReleaseFixture::new();
        let command = f.root().join("sign.json");
        fs::write(&command, r#"["signer", "sign"]"#).unwrap();
        let more = argv!["--authenticode-command", command];
        let signed = RefCell::new(Vec::<String>::new());
        let checks = std::cell::Cell::new(0);
        let unsigned = |files: &[PathBuf]| -> Result<Vec<(PathBuf, String)>, String> {
            Ok(files.iter().map(|p| (p.clone(), "NotSigned".to_string())).collect())
        };
        // the browser folder's programs are not signed: a problem, nothing packaged (row 29)
        let (code, _, err) = f.prepare_with(&more, Prep::default(), |h| h.check_signatures = Box::new(unsigned));
        assert_eq!(code, 1);
        assert!(
            err.contains(
                "release: authenticode: thoron.exe: NotSigned (build the installer with \
                 thoron_authenticode_command_file)"
            ),
            "{err}"
        );
        assert!(!f.dist.exists());
        // the browser folder is signed, a program of the release is not after signing: stopped (row 52)
        let (code, _, err) = f.prepare_with(&more, Prep::default(), |h| {
            h.signing_run = Box::new(|command: &[String]| {
                signed.borrow_mut().extend(command[2..].iter().cloned());
                Ok(crate::run::Done {
                    code: Some(0),
                    stdout: Vec::new(),
                    stderr: Vec::new(),
                })
            });
            h.check_signatures = Box::new(|files: &[PathBuf]| {
                checks.set(checks.get() + 1);
                if checks.get() == 1 {
                    Ok(Vec::new())
                } else {
                    unsigned(files)
                }
            });
        });
        assert_eq!(code, 2);
        assert!(
            err.contains("is incomplete; remove it before running prepare again"),
            "{err}"
        );
        assert!(
            err.contains(&format!(
                "release: authenticode: thoron-{BUILD}-{VARIANT}-installer.exe: NotSigned"
            )),
            "{err}"
        );
        assert!(
            signed.borrow().iter().any(|f| f.ends_with("-installer.exe")),
            "{:?}",
            signed.borrow()
        );
        // everything signed: the release says so
        fs::remove_dir_all(&f.dist).unwrap();
        let (code, out, err) = f.prepare_with(&more, Prep::default(), |h| {
            h.signing_run = Box::new(|_: &[String]| {
                Ok(crate::run::Done {
                    code: Some(0),
                    stdout: Vec::new(),
                    stderr: Vec::new(),
                })
            });
            h.check_signatures = Box::new(|_: &[PathBuf]| Ok(Vec::new()));
        });
        assert_eq!(code, 0, "{out}{err}");
        assert!(out.contains("release: every program of the release is signed with Authenticode and timestamped"));
    }

    #[test]
    fn test_publish_checks_the_minisign_signature_with_the_published_key() {
        // stricter than the Python release script on purpose: it only looked for the file
        let f = ReleaseFixture::new();
        let (code, out, err) = f.prepare(&f.with_manifest(&[]));
        assert_eq!(code, 0, "{out}{err}");
        fs::write(f.dist.join("SHA256SUMS.minisig"), "stand-in\n").unwrap();
        let calls = RefCell::new(Vec::new());
        let (code, _, err) = f.publish(&calls);
        assert_eq!(code, 1);
        assert!(
            err.contains("release: SHA256SUMS.minisig does not hold with docs/release/keys/minisign.pub of --repo"),
            "{err}"
        );
        assert!(calls.borrow().is_empty());
        f.minisign_stand_in(None);
        let mut args = f.publish_args(None, THORON, None);
        let at = args.len() - 1;
        args[at] = rel::shown(&f.root().join("elsewhere")); // a --repo without the key
        let (code, _, err) = f.main(&args, now(), |_| {});
        assert_eq!(code, 2);
        assert!(err.contains("docs/release/keys/minisign.pub cannot be read"), "{err}");
        let (code, out, err) = f.publish(&calls);
        assert_eq!(code, 0, "{out}{err}");
    }

    #[test]
    fn test_perf_report_gate_and_notes_link() {
        let f = ReleaseFixture::new();
        let outside = f.root().join("outside.md");
        fs::write(&outside, "# Outside\n").unwrap();
        let mut bad_args = f.with_manifest(&[]);
        bad_args.extend(argv!["--perf-report", outside]);
        let (code, _, err) = f.prepare(&bad_args);
        assert_eq!(code, 2);
        assert!(err.contains("must live inside docs/perf/"), "{err}");
        f.assert_nothing_packaged(None);

        let report = f.repo.join("docs").join("perf").join("2026-12-11-0.1.1-to-0.1.2.md");
        fs::create_dir_all(report.parent().unwrap()).unwrap();
        fs::write(
            &report,
            "# Thoron 0.1.2 against Thoron 0.1.1 (ROADMAP Q.9), 2026-12-11\n\n\
             ## Summary\n\n\
             - Faster or lower: Start-up (1 profile) (-8.2%, -25.0 ms).\n\
             - Release performance gate (Q.3): no regression.\n",
        )
        .unwrap();
        let comparison = report.with_extension("").join("comparison.json");
        fs::create_dir_all(comparison.parent().unwrap()).unwrap();
        fs::write(
            &comparison,
            "{\"online\": [{\"key\": \"speedometer3\"}, {\"key\": \"jetstream2\"}, {\"key\": \"motionmark\"}]}\n",
        )
        .unwrap();
        let mut ok_args = f.with_manifest(&[]);
        ok_args.extend(argv!["--perf-report", "docs/perf/2026-12-11-0.1.1-to-0.1.2.md"]);
        let (code, out, err) = f.prepare(&ok_args);
        assert_eq!(code, 0, "{out}{err}");
        let notes = fs::read_to_string(f.dist.join("NOTES.md")).unwrap();
        assert!(notes.contains("## Performance\n"), "{notes}");
        assert!(
            notes.contains(&format!(
                "https://github.com/{GH_REPO}/blob/{COMMIT}/docs/perf/2026-12-11-0.1.1-to-0.1.2.md"
            )),
            "{notes}"
        );
        assert!(
            notes.contains("- Faster or lower: Start-up (1 profile) (-8.2%, -25.0 ms)."),
            "{notes}"
        );
    }
}
