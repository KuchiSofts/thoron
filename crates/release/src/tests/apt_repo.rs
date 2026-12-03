// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The signed flat APT repository (ROADMAP P2.10): package names per variant, the index, Release and signing.

use thoron_common::{deflate, sha256, sha512};

use super::portable_linux::{deb, the_deb};
use crate::apt_repo as ar;
use crate::elf_check;

/// 2026-11-21 12:00:00 UTC
const NOW: i64 = 1_795_262_400;

fn members(data: &[u8]) -> Vec<(String, Vec<u8>)> {
    elf_check::ar_members(data).unwrap()
}

fn member<'a>(list: &'a [(String, Vec<u8>)], name: &str) -> &'a [u8] {
    &list.iter().find(|(n, _)| n == name).unwrap().1
}

fn fields(data: &[u8]) -> ar::Fields {
    ar::control_of(data).unwrap()
}

fn get<'a>(fields: &'a ar::Fields, name: &str) -> Option<&'a str> {
    fields.iter().rev().find(|(n, _)| n == name).map(|(_, v)| v.as_str())
}

fn original() -> Vec<u8> {
    deb(&the_deb())
}

#[test]
fn test_the_sse4_build_is_a_package_of_its_own_that_excludes_the_avx2_one() {
    let made = ar::variant_deb(&original(), "linux-x64-sse4").unwrap();
    let f = fields(&made);
    assert_eq!(get(&f, "Package"), Some("thoron-browser-sse4"));
    let parts = |name: &str| {
        get(&f, name)
            .unwrap()
            .split(',')
            .map(|p| p.trim().to_string())
            .collect::<Vec<_>>()
    };
    assert!(parts("Conflicts").contains(&"thoron-browser".to_string()));
    assert!(parts("Replaces").contains(&"thoron-browser".to_string()));
    assert_eq!(get(&f, "Version"), Some("158.0.8127.6504-1"));
}

#[test]
fn test_the_avx2_build_keeps_its_name_and_excludes_the_sse4_one() {
    let f = fields(&ar::variant_deb(&original(), "linux-x64-avx2").unwrap());
    assert_eq!(get(&f, "Package"), Some("thoron-browser"));
    assert_eq!(get(&f, "Conflicts"), Some("thoron-browser-sse4"));
}

#[test]
fn test_the_arm64_build_is_left_as_it_is_but_for_its_control_file() {
    let f = fields(&ar::variant_deb(&original(), "linux-arm64-armv8").unwrap());
    assert_eq!(get(&f, "Package"), Some("thoron-browser"));
    assert_eq!(get(&f, "Conflicts"), None);
}

#[test]
fn test_the_program_files_are_byte_for_byte_the_builds() {
    let before = members(&original());
    let made = members(&ar::variant_deb(&original(), "linux-x64-sse4").unwrap());
    assert_eq!(made[0].0, "debian-binary");
    assert_eq!(member(&made, "data.tar.xz"), member(&before, "data.tar.xz"));
    assert_eq!(member(&made, "debian-binary"), b"2.0\n");
}

#[test]
fn test_a_deb_named_for_its_variant_already_is_left_byte_for_byte() {
    let once = ar::variant_deb(&original(), "linux-x64-sse4").unwrap();
    assert!(ar::variant_deb(&once, "linux-x64-sse4").unwrap() == once);
    let arm = ar::variant_deb(&original(), "linux-arm64-armv8").unwrap();
    assert!(ar::variant_deb(&arm, "linux-arm64-armv8").unwrap() == arm);
}

#[test]
fn test_existing_relations_are_kept() {
    assert_eq!(
        ar::relations("thoron-browser-unstable", &["thoron-browser"]),
        "thoron-browser-unstable, thoron-browser"
    );
    assert_eq!(
        ar::relations("thoron-browser (<< 1)", &["thoron-browser"]),
        "thoron-browser (<< 1)"
    );
}

#[test]
fn test_an_unknown_variant_or_a_broken_deb_is_refused() {
    assert!(matches!(
        ar::variant_deb(&original(), "linux-x64-avx512"),
        Err(ar::AptError::Apt(_))
    ));
    assert!(ar::variant_deb(b"not a deb", "linux-x64-sse4").is_err());
}

#[test]
fn test_a_control_file_keeps_continuation_lines() {
    let f = ar::parse_fields("Package: a\nDescription: one\n two\n .\n three\n").unwrap();
    let want: ar::Fields = vec![
        ("Package".into(), "a".into()),
        ("Description".into(), "one\n two\n .\n three".into()),
    ];
    assert_eq!(f, want);
    assert_eq!(ar::parse_fields(&ar::format_fields(&f)).unwrap(), f);
}

#[test]
fn test_a_stanza_names_the_file_beside_the_index_and_its_hashes() {
    let data = ar::variant_deb(&original(), "linux-x64-sse4").unwrap();
    let stanza = ar::parse_fields(&ar::packages_stanza(&data, "x.deb").unwrap()).unwrap();
    assert_eq!(get(&stanza, "Filename"), Some("apt/x.deb"));
    assert_eq!(get(&stanza, "Size"), Some(data.len().to_string().as_str()));
    assert_eq!(
        get(&stanza, "SHA256"),
        Some(sha256::hex(&sha256::digest(&data)).as_str())
    );
    assert_eq!(
        get(&stanza, "SHA512"),
        Some(sha512::hex(&sha512::digest(&data)).as_str())
    );
    assert_eq!(get(&stanza, "MD5sum"), None);
}

#[test]
fn test_the_release_lists_every_index_file_and_expires() {
    let files = vec![
        ("Packages".to_string(), b"P".to_vec()),
        ("Packages.gz".to_string(), deflate::gzip(b"P")),
    ];
    let arches: Vec<String> = ["arm64", "amd64", "amd64"].iter().map(|s| s.to_string()).collect();
    let text = ar::release_text(&files, &arches, NOW, 30);
    assert!(text.contains("Architectures: amd64 arm64\n"));
    assert!(text.contains("Date: Sat, 21 Nov 2026 12:00:00 UTC\n"));
    assert!(text.contains("Valid-Until: Mon, 21 Dec 2026 12:00:00 UTC\n"));
    assert!(text.contains(&format!(
        " {}          1 Packages\n",
        sha256::hex(&sha256::digest(b"P"))
    )));
    assert!(text.contains("SHA512:\n"));
    assert!(!text.contains("MD5Sum"));
    assert!(text.contains("Suite: apt/\n")); // the folder the source names: apt warns about any other
}

#[test]
fn test_the_sources_file_trusts_only_thorons_keyring() {
    let text = ar::sources_text("KuchiSofts/thoron");
    assert!(text.contains("URIs: https://github.com/KuchiSofts/thoron/releases/download/\n"));
    assert!(text.contains("Suites: apt/\n")); // no "./" in any request
    assert!(!text.contains("./"));
    assert!(text.contains("Signed-By: /usr/share/keyrings/thoron-archive-keyring.gpg\n"));
}

/// Signed with a throwaway key made here, with gpg on Linux (as the Python tests: never on Windows).
#[cfg(unix)]
mod signed {
    use std::fs;
    use std::os::unix::fs::PermissionsExt;
    use std::path::{Path, PathBuf};
    use std::process::Command;

    use thoron_common::sha256;

    use super::super::portable_linux::{deb, the_deb};
    use super::super::support::Temp;
    use super::NOW;
    use crate::apt_repo as ar;
    use crate::run;

    struct Signed {
        dir: Temp,
        home: PathBuf,
        key: String,
    }

    impl Signed {
        fn new() -> Option<Signed> {
            run::which("gpg")?;
            run::which("gpgv")?;
            let dir = Temp::new("apt repo ");
            let home = dir.join("gnupg");
            fs::create_dir_all(&home).unwrap();
            fs::set_permissions(&home, fs::Permissions::from_mode(0o700)).unwrap();
            let made = Command::new("gpg")
                .arg("--homedir")
                .arg(&home)
                .args([
                    "--batch",
                    "--passphrase",
                    "",
                    "--quick-gen-key",
                    "Thoron test <test@example.org>",
                    "ed25519",
                    "sign",
                    "1d",
                ])
                .output()
                .unwrap();
            assert!(made.status.success());
            let listed = Command::new("gpg")
                .arg("--homedir")
                .arg(&home)
                .args(["--with-colons", "--list-keys"])
                .output()
                .unwrap();
            let listed = String::from_utf8_lossy(&listed.stdout).into_owned();
            let key = listed
                .lines()
                .find(|l| l.starts_with("fpr:"))
                .map(|l| l.split(':').nth(9).unwrap_or("").to_string())?;
            for variant in ["linux-x64-avx2", "linux-x64-sse4", "linux-arm64-armv8"] {
                fs::write(
                    dir.join(&format!("thoron-158.0.8127.6504-{variant}.deb")),
                    deb(&the_deb()),
                )
                .unwrap();
            }
            Some(Signed { dir, home, key })
        }

        fn debs(&self) -> Vec<(PathBuf, String)> {
            ["linux-x64-avx2", "linux-x64-sse4"]
                .iter()
                .map(|v| (self.dir.join(&format!("thoron-158.0.8127.6504-{v}.deb")), v.to_string()))
                .collect()
        }

        fn verify(&self, folder: &Path) -> bool {
            Command::new("gpgv")
                .arg("--keyring")
                .arg(folder.join(ar::KEYRING))
                .arg(folder.join("InRelease"))
                .output()
                .map(|o| o.status.success())
                .unwrap_or(false)
        }
    }

    #[test]
    fn test_the_repository_is_signed_and_a_changed_inrelease_is_refused() {
        let Some(s) = Signed::new() else { return };
        let out = s.dir.join("repo");
        let mut names: Vec<String> = ar::build(&s.debs(), &out, &s.home, &s.key, 30, Some(NOW))
            .unwrap()
            .iter()
            .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
            .collect();
        names.sort();
        let mut want: Vec<String> = [
            "InRelease",
            "Packages",
            "Packages.gz",
            "Release",
            "Release.gpg",
            "thoron-archive-keyring.gpg",
            "thoron-browser-sse4_158.0.8127.6504-1_amd64.deb",
            "thoron-browser_158.0.8127.6504-1_amd64.deb",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        want.sort();
        assert_eq!(names, want);
        assert!(s.verify(&out));
        let text = fs::read_to_string(out.join("InRelease")).unwrap();
        assert!(text.contains(&sha256::hex(&sha256::digest(&fs::read(out.join("Packages")).unwrap()))));
        fs::write(
            out.join("InRelease"),
            text.replacen("Valid-Until: Mon", "Valid-Until: Tue", 1),
        )
        .unwrap();
        assert!(!s.verify(&out));
    }

    #[test]
    fn test_the_same_repository_is_signed_again_with_a_later_valid_until() {
        let Some(s) = Signed::new() else { return };
        let out = s.dir.join("repo");
        ar::build(&s.debs(), &out, &s.home, &s.key, 30, Some(NOW)).unwrap();
        let packages = fs::read(out.join("Packages")).unwrap();
        ar::resign(&out, &s.home, &s.key, 30, Some(NOW + 25 * 86400)).unwrap();
        assert_eq!(fs::read(out.join("Packages")).unwrap(), packages);
        assert!(fs::read_to_string(out.join("InRelease"))
            .unwrap()
            .contains("Valid-Until: Fri, 15 Jan 2027 12:00:00 UTC"));
        assert!(s.verify(&out));
        let deb = fs::read_dir(&out)
            .unwrap()
            .flatten()
            .map(|e| e.path())
            .find(|p| {
                p.file_name()
                    .unwrap()
                    .to_string_lossy()
                    .starts_with("thoron-browser-sse4_")
            })
            .unwrap();
        let mut data = fs::read(&deb).unwrap();
        data.push(b'x');
        fs::write(&deb, data).unwrap();
        assert!(matches!(
            ar::resign(&out, &s.home, &s.key, 30, None),
            Err(ar::AptError::Apt(_))
        ));
    }

    #[test]
    fn test_an_index_that_never_expires_or_a_second_build_of_one_name_is_refused() {
        let Some(s) = Signed::new() else { return };
        assert!(matches!(
            ar::build(&s.debs(), &s.dir.join("a"), &s.home, &s.key, 0, None),
            Err(ar::AptError::Apt(_))
        ));
        let twice = [s.debs()[0].clone(), s.debs()[0].clone()];
        assert!(matches!(
            ar::build(&twice, &s.dir.join("b"), &s.home, &s.key, 30, None),
            Err(ar::AptError::Apt(_))
        ));
    }
}

#[test]
fn test_a_member_name_that_is_not_ascii_writes_nothing() {
    // Python read the name with "replace" and could not write it back with .encode("ascii"): an uncaught
    // UnicodeEncodeError, nothing written (the 60-byte header is checked in every build, not only in debug)
    let mut data = original();
    let at = data.windows(16).position(|w| w == b"data.tar.xz/    ").unwrap();
    data[at + 2] = 0xff;
    assert_eq!(
        ar::variant_deb(&data, "linux-x64-sse4").unwrap_err().traceback_line(),
        "UnicodeEncodeError: 'ascii' codec can't encode character '\\ufffd' in position 2: ordinal not in range(128)"
    );
    data[at + 3] = 0xfe;
    assert_eq!(
        ar::variant_deb(&data, "linux-x64-sse4").unwrap_err().traceback_line(),
        "UnicodeEncodeError: 'ascii' codec can't encode characters in position 2-3: ordinal not in range(128)"
    );
}

#[test]
fn test_errors_python_did_not_catch_name_their_class() {
    // build caught only AptError: the traceback's last line names the class; resign caught OSError and KeyError
    let missing = ar::build(
        &[(
            std::path::PathBuf::from("no-such-dir/thoron-1.2.3.4-linux-x64-avx2.deb"),
            "linux-x64-avx2".into(),
        )],
        &std::env::temp_dir().join(format!("thoron-apt-none-{}", std::process::id())),
        std::path::Path::new("no-home"),
        "0",
        30,
        Some(NOW),
    )
    .unwrap_err();
    assert!(missing
        .traceback_line()
        .starts_with("FileNotFoundError: [Errno 2] No such file or directory: "));
    assert!(missing.caught_by_resign());
    let _ = std::fs::remove_dir_all(std::env::temp_dir().join(format!("thoron-apt-none-{}", std::process::id())));
    let not_deb = ar::variant_deb(b"not a deb", "linux-x64-sse4").unwrap_err();
    assert_eq!(
        not_deb.traceback_line(),
        "tools.release.elf_check.ElfError: not a .deb (no ar archive)"
    );
    assert!(not_deb.is_value_error() && !not_deb.caught_by_resign());
    // gzip.decompress's own errors
    let gz = thoron_common::py_gzip::decompress(b"\x1f\x8bgarbage");
    assert_eq!(gz.stop, Some(thoron_common::py_gzip::Stop::Eof));
    let gz = thoron_common::py_gzip::decompress(b"PKxx");
    assert_eq!(gz.stop.unwrap().text(), "Not a gzipped file (b'PK')");
    assert!(thoron_common::py_gzip::decompress(b"").stop.is_none());
    let mut packed = deflate::gzip(b"hello");
    packed.extend([0, 0, 0]);
    packed.extend(deflate::gzip(b" world"));
    let read = thoron_common::py_gzip::decompress(&packed);
    assert_eq!((read.data.as_slice(), read.stop), (&b"hello world"[..], None));
    let mut bad = deflate::gzip(b"hello");
    let n = bad.len();
    bad[n - 8] ^= 1;
    assert_eq!(
        thoron_common::py_gzip::decompress(&bad).stop.unwrap().text(),
        "CRC check failed"
    );
}
