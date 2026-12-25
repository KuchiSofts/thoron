// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The Linux portable package (ROADMAP P2.9, P3.12): made from the .deb, its layout, its launcher, its audit.

use std::fs;
use std::path::{Path, PathBuf};

use thoron_common::tar::{self, Header};
use thoron_common::xz;

use super::elf_check::{ar_member, elf64};
use super::support::Temp;
use crate::portable_linux as pl;
use crate::zip::{self, ZipInfo};

pub const VERSION: &str = "158.0.8127.6504";

/// A tar (Python's default format, pax) of files named `./<name>` with their modes, and links.
fn tar_of(entries: &[(String, Vec<u8>)], links: &[(String, String)], modes: &[(String, u32)]) -> Vec<u8> {
    let mut writer = tar::Writer::new(Vec::new(), tar::Format::Pax);
    for (name, data) in entries {
        let mut info = Header::new(&format!("./{name}"));
        info.mode = modes
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, m)| *m)
            .unwrap_or(if name.ends_with("thoron") { 0o755 } else { 0o644 });
        writer.add_data(&info, data).unwrap();
    }
    for (name, target) in links {
        let mut info = Header::new(&format!("./{name}"));
        info.kind = tar::SYMLINK;
        info.linkname = target.clone();
        writer.add(&info).unwrap();
    }
    writer.finish().unwrap()
}

/// A .deb (an `ar` archive) of `files` under its data.tar.xz, with a control file naming `version`.
pub fn deb_with(
    files: &[(String, Vec<u8>)],
    version: &str,
    links: &[(String, String)],
    modes: &[(String, u32)],
) -> Vec<u8> {
    let control_text = format!("Package: thoron-browser\nVersion: {version}-1\nArchitecture: amd64\n");
    let control = tar_of(&[("control".to_string(), control_text.into_bytes())], &[], &[]);
    let data = tar_of(files, links, modes);
    let mut out = b"!<arch>\n".to_vec();
    out.extend(ar_member("debian-binary", b"2.0\n"));
    out.extend(ar_member("control.tar.xz", &xz::compress(&control, 6).unwrap()));
    out.extend(ar_member("data.tar.xz", &xz::compress(&data, 6).unwrap()));
    out
}

pub fn deb(files: &[(String, Vec<u8>)]) -> Vec<u8> {
    deb_with(files, VERSION, &[], &[])
}

pub fn the_deb() -> Vec<(String, Vec<u8>)> {
    vec![
        (
            "opt/kuchisofts/thoron/thoron".into(),
            elf64(62, Some("/lib64/ld-linux-x86-64.so.2")),
        ),
        ("opt/kuchisofts/thoron/libEGL.so".into(), elf64(62, None)),
        ("opt/kuchisofts/thoron/resources.pak".into(), b"PAK".to_vec()),
        ("opt/kuchisofts/thoron/locales/en-US.pak".into(), b"PAK".to_vec()),
        ("usr/bin/thoron".into(), b"#!/bin/sh\n".to_vec()),
        (
            "usr/share/applications/thoron.desktop".into(),
            b"[Desktop Entry]\n".to_vec(),
        ),
    ]
}

/// The tar bytes of a .tar.xz (`items` reads its members).
fn members(archive: &Path) -> Vec<u8> {
    pl::read_tar_xz(archive).unwrap()
}

/// The members of tar bytes, each with its data.
fn items(raw: &[u8]) -> Vec<(Header, &[u8])> {
    pl::tar_members(raw).unwrap()
}

fn get<'a, 'b>(items: &'a [(Header, &'b [u8])], name: &str) -> &'a (Header, &'b [u8]) {
    items
        .iter()
        .find(|m| m.0.name == name)
        .unwrap_or_else(|| panic!("{name} is not in the archive"))
}

struct Build {
    dir: Temp,
}

impl Build {
    fn new() -> Build {
        Build {
            dir: Temp::new("plinux"),
        }
    }

    fn make(
        &self,
        files: Option<Vec<(String, Vec<u8>)>>,
        variant: &str,
        version: &str,
        links: &[(String, String)],
        modes: &[(String, u32)],
    ) -> Result<PathBuf, pl::PackageError> {
        let path = self.dir.join("thoron.deb");
        fs::write(&path, deb_with(&files.unwrap_or_else(the_deb), version, links, modes)).unwrap();
        pl::build(&path, &self.dir.join("dist"), variant, pl::EPOCH, None)
    }

    fn plain(&self) -> PathBuf {
        self.make(None, "linux-x64-avx2", VERSION, &[], &[]).unwrap()
    }
}

#[test]
fn test_the_layout_comes_from_the_deb() {
    let b = Build::new();
    let archive = b.plain();
    assert_eq!(
        archive.file_name().unwrap().to_string_lossy(),
        format!("thoron-{VERSION}-linux-x64-avx2-portable.tar.xz")
    );
    let raw = members(&archive);
    let items = items(&raw);
    let names: Vec<&str> = items.iter().map(|m| m.0.name.as_str()).collect();
    assert!(names.contains(&"ThoronPortable/thoron"));
    assert!(names.contains(&format!("ThoronPortable/Application/{VERSION}/thoron").as_str()));
    assert!(names.contains(&format!("ThoronPortable/Application/{VERSION}/locales/en-US.pak").as_str()));
    // only /opt/kuchisofts/thoron
    assert!(!names
        .join(" ")
        .contains(&format!("ThoronPortable/Application/{VERSION}/usr")));
    let current = get(&items, "ThoronPortable/Application/current");
    assert_eq!(current.1, format!("{VERSION}\n").as_bytes());
    assert_eq!(get(&items, "ThoronPortable/variant").1, b"linux-x64-avx2\n");
    assert!(get(&items, "ThoronPortable/thoron").0.mode & 0o100 != 0);
    assert!(items.iter().all(|m| m.0.mtime == pl::EPOCH));
    assert_eq!(
        pl::audit(&archive, Some("linux-x64-avx2")).unwrap(),
        Vec::<String>::new()
    );
}

#[test]
fn test_the_updater_goes_beside_the_program() {
    let b = Build::new();
    let updater = b.dir.join("thoron_update");
    fs::write(&updater, elf64(62, Some("/lib64/ld-linux-x86-64.so.2"))).unwrap();
    let path = b.dir.join("thoron.deb");
    fs::write(&path, deb(&the_deb())).unwrap();
    let archive = pl::build(&path, &b.dir.join("dist"), "linux-x64-avx2", pl::EPOCH, Some(&updater)).unwrap();
    let raw = members(&archive);
    let items = items(&raw);
    assert!(
        get(&items, &format!("ThoronPortable/Application/{VERSION}/thoron_update"))
            .0
            .mode
            & 0o100
            != 0
    );
    assert!(pl::build(
        &path,
        &b.dir.join("dist"),
        "linux-x64-avx2",
        pl::EPOCH,
        Some(&b.dir.join("missing"))
    )
    .is_err());
}

#[test]
fn test_the_same_deb_gives_the_same_bytes() {
    let b = Build::new();
    let first = fs::read(b.plain()).unwrap();
    assert!(fs::read(b.plain()).unwrap() == first);
}

#[test]
fn test_a_set_user_id_helper_loses_its_bit() {
    let b = Build::new();
    let mut files = the_deb();
    files.push(("opt/kuchisofts/thoron/chrome-sandbox".into(), elf64(62, None)));
    let modes = [("opt/kuchisofts/thoron/chrome-sandbox".to_string(), 0o4755)];
    let archive = b.make(Some(files), "linux-x64-avx2", VERSION, &[], &modes).unwrap();
    let raw = members(&archive);
    let items = items(&raw);
    assert_eq!(
        get(&items, &format!("ThoronPortable/Application/{VERSION}/chrome-sandbox"))
            .0
            .mode
            & 0o6000,
        0
    );
}

#[test]
fn test_what_cannot_be_a_portable_package_is_refused() {
    let b = Build::new();
    assert!(b
        .make(
            Some(vec![("usr/bin/thoron".into(), b"x".to_vec())]),
            "linux-x64-avx2",
            VERSION,
            &[],
            &[]
        )
        .is_err());
    // an x64 build in the ARM64 package
    assert!(b.make(None, "linux-arm64-armv8", VERSION, &[], &[]).is_err());
    let escape = [(
        "opt/kuchisofts/thoron/escape".to_string(),
        "../../../etc/passwd".to_string(),
    )];
    assert!(b.make(None, "linux-x64-avx2", VERSION, &escape, &[]).is_err());
    assert!(b.make(None, "linux-x64-avx2", "158.0", &[], &[]).is_err());
}

/// A .tar.xz written again from `archive`'s members (Python's default format), with `more` added.
fn rewritten(archive: &Path, target: &Path, more: &[(Header, Option<Vec<u8>>)]) {
    let raw = members(archive);
    let file = xz::Writer::create(target, 6).unwrap();
    let mut writer = tar::Writer::new(file, tar::Format::Pax);
    for (m, data) in items(&raw) {
        if m.is_file() {
            writer.add_data(&m, data).unwrap();
        } else {
            writer.add(&m).unwrap();
        }
    }
    for (m, data) in more {
        match data {
            Some(data) => writer.add_data(m, data).unwrap(),
            None => writer.add(m).unwrap(),
        }
    }
    writer.finish().unwrap().finish().unwrap();
}

#[test]
fn test_the_audit_finds_a_profile_in_the_package() {
    let b = Build::new();
    let archive = b.plain();
    let bad = b.dir.join("bad.tar.xz");
    rewritten(
        &archive,
        &bad,
        &[(
            Header::new("ThoronPortable/User Data/Default/Login Data"),
            Some(Vec::new()),
        )],
    );
    let problems = pl::audit(&bad, None).unwrap();
    assert!(problems.iter().any(|p| p.contains("profile")), "{problems:?}");
}

/// The .zip the browser's updater takes (ROADMAP P3.23): the .tar.xz's version folder, byte for byte.
struct Update {
    dir: Temp,
    archive: PathBuf,
}

impl Update {
    fn new() -> Update {
        let dir = Temp::new("plinux-zip");
        let path = dir.join("thoron.deb");
        fs::write(&path, deb(&the_deb())).unwrap();
        let updater = dir.join("thoron_update");
        fs::write(&updater, elf64(62, None)).unwrap();
        let archive = pl::build(&path, &dir.join("dist"), "linux-x64-avx2", pl::EPOCH, Some(&updater)).unwrap();
        Update { dir, archive }
    }

    fn changed_zip_problems(&self, edit: impl FnOnce(&mut Vec<(ZipInfo, Vec<u8>)>)) -> Vec<String> {
        let made = pl::update_zip(&self.archive, &self.dir.join("out")).unwrap();
        let bad = self.dir.join("bad").join(made.file_name().unwrap());
        fs::create_dir_all(bad.parent().unwrap()).unwrap();
        let mut z = zip::open(&made).unwrap();
        let mut entries = z
            .infos
            .clone()
            .into_iter()
            .map(|info| {
                let data = z.read(&info, None).unwrap();
                (info, data)
            })
            .collect();
        edit(&mut entries);
        let mut out = zip::Writer::create(&bad, false).unwrap();
        for (info, data) in entries {
            out.writestr(info, &data).unwrap();
        }
        out.close().unwrap();
        pl::update_zip_problems(&bad, &self.archive).unwrap()
    }
}

#[test]
fn test_it_holds_the_version_folder_with_its_modes() {
    let u = Update::new();
    let made = pl::update_zip(&u.archive, &u.dir.join("out")).unwrap();
    assert_eq!(
        made.file_name().unwrap().to_string_lossy(),
        format!("thoron-{VERSION}-linux-x64-avx2-update.zip")
    );
    let prefix = format!("ThoronPortable/Application/{VERSION}/");
    let z = zip::open(&made).unwrap();
    let names: Vec<&str> = z
        .infos
        .iter()
        .filter(|i| !i.is_dir())
        .map(|i| i.filename.as_str())
        .collect();
    assert!(
        !names.is_empty() && names.iter().all(|n| n.starts_with(&prefix)),
        "{names:?}"
    );
    assert!(names.contains(&format!("{prefix}thoron").as_str()));
    assert!(names.contains(&format!("{prefix}thoron_update").as_str()));
    assert_eq!(
        (z.getinfo(&format!("{prefix}thoron")).unwrap().external_attr >> 16) & 0o777,
        0o755
    );
    assert_eq!(
        (z.getinfo(&format!("{prefix}resources.pak")).unwrap().external_attr >> 16) & 0o777,
        0o644
    );
    assert!(z.infos.iter().all(|i| i.date_time == [1980, 1, 1, 0, 0, 0]));
    assert_eq!(
        pl::update_zip_problems(&made, &u.archive).unwrap(),
        Vec::<String>::new()
    );
    let again = pl::update_zip(&u.archive, &u.dir.join("again")).unwrap();
    assert!(fs::read(&again).unwrap() == fs::read(&made).unwrap());
}

#[test]
fn test_a_zip_with_other_bytes_or_files_is_found() {
    let u = Update::new();
    let prefix = format!("ThoronPortable/Application/{VERSION}/");
    let problems = u.changed_zip_problems(|entries| {
        for (info, data) in entries.iter_mut() {
            if info.filename == format!("{prefix}resources.pak") {
                *data = b"changed".to_vec();
            }
        }
        let extra = ZipInfo::new(&format!("{prefix}extra.so"), zip::date_time(1_767_225_600)).unwrap();
        entries.push((extra, b"x".to_vec()));
    });
    assert!(
        problems
            .iter()
            .any(|p| p.contains("not the same bytes") && p.contains("resources.pak")),
        "{problems:?}"
    );
    assert!(
        problems
            .iter()
            .any(|p| p.contains("not in the .tar.xz") && p.contains("extra.so")),
        "{problems:?}"
    );
}

#[test]
fn update_zip_checks_unix_modes_even_when_every_byte_matches() {
    let u = Update::new();
    for (suffix, mode) in [
        ("/thoron", 0o100644),
        ("/thoron_update", 0o100644),
        ("/resources.pak", 0o100755),
        ("/libEGL.so", 0o104644),
        ("/", 0o040644),
    ] {
        let problems = u.changed_zip_problems(|entries| {
            let (info, _) = entries
                .iter_mut()
                .find(|(info, _)| info.filename.ends_with(suffix))
                .unwrap();
            info.external_attr = (mode << 16) | (info.external_attr & 0xffff);
        });
        assert!(
            problems.iter().any(|p| p.contains("mode") && p.contains(suffix)),
            "{suffix}: {problems:?}"
        );
    }
}

#[test]
fn update_zip_checks_types_and_directories() {
    let u = Update::new();
    for kind in [0o040000, 0o010000, 0o120000] {
        let problems = u.changed_zip_problems(|entries| {
            let (info, _) = entries
                .iter_mut()
                .find(|(info, _)| info.filename.ends_with("/thoron"))
                .unwrap();
            info.external_attr = (kind | 0o755) << 16;
        });
        assert!(problems.iter().any(|p| p.contains("/thoron")), "{kind:o}: {problems:?}");
    }
    for change in ["not Unix", "wrong type", "data", "extra", "missing"] {
        let problems = u.changed_zip_problems(|entries| {
            let at = entries.iter().position(|(info, _)| info.is_dir()).unwrap();
            match change {
                "not Unix" => entries[at].0.create_system = 0,
                "wrong type" => entries[at].0.external_attr = (0o100755 << 16) | 0x10,
                "data" => entries[at].1.push(1),
                "extra" => {
                    let mut extra = entries[at].clone();
                    extra.0.filename.push_str("extra/");
                    entries.push(extra);
                }
                "missing" => {
                    entries.remove(at);
                }
                _ => unreachable!(),
            }
        });
        assert!(!problems.is_empty(), "{change}");
    }
}

#[test]
fn update_zip_rejects_duplicate_files_and_directories() {
    let u = Update::new();
    for dir in [true, false] {
        let problems = u.changed_zip_problems(|entries| {
            let pair = entries.iter().find(|(info, _)| info.is_dir() == dir).unwrap().clone();
            entries.push(pair);
        });
        assert!(problems.iter().any(|p| p.contains("duplicate")), "{problems:?}");
    }
}

#[test]
fn duplicate_tar_entries_fail_the_audit_and_get_no_update_zip() {
    let u = Update::new();
    let bad = u.dir.join("bad").join(u.archive.file_name().unwrap());
    fs::create_dir_all(bad.parent().unwrap()).unwrap();
    let duplicate = Header::new(&format!("ThoronPortable/Application/{VERSION}/resources.pak"));
    rewritten(&u.archive, &bad, &[(duplicate, Some(b"PAK".to_vec()))]);
    let problems = pl::audit(&bad, None).unwrap();
    assert!(
        problems
            .iter()
            .any(|p| p.contains("duplicate") && p.contains("resources.pak")),
        "{problems:?}"
    );
    let error = pl::update_zip(&bad, &u.dir.join("duplicate")).unwrap_err();
    assert!(
        error.0.contains("duplicate") && error.0.contains("resources.pak"),
        "{error}"
    );
    assert!(!u.dir.join("duplicate").exists());
}

#[test]
fn test_a_package_with_a_link_gets_no_update_zip() {
    let u = Update::new();
    let linked = u.dir.join("linked");
    fs::create_dir_all(&linked).unwrap();
    let target = linked.join(u.archive.file_name().unwrap());
    let mut link = Header::new(&format!("ThoronPortable/Application/{VERSION}/libalias.so"));
    link.kind = tar::SYMLINK;
    link.linkname = "libEGL.so".into();
    rewritten(&u.archive, &target, &[(link, None)]);
    let refused = pl::update_zip(&target, &u.dir.join("out")).unwrap_err();
    assert!(refused.0.contains("no links"), "{}", refused.0);
    assert!(pl::update_zip(&u.dir.join("wrong-name.tar.xz"), &u.dir.join("out")).is_err());
}

#[test]
fn test_it_never_turns_the_sandbox_off_and_passes_arguments_as_they_are() {
    assert!(!pl::LAUNCHER_TEXT.contains("--no-sandbox"));
    assert!(pl::LAUNCHER_TEXT.contains(r#"data="$here/User Data""#));
    assert!(pl::LAUNCHER_TEXT.contains(r#""$program" --user-data-dir="$data" "$@""#));
    assert!(!pl::LAUNCHER_TEXT.contains("eval"));
}

#[test]
fn test_the_exit_codes_are_the_browsers() {
    // chrome/browser/thoron_portable/unlock_linux.h: 81 ask again, 82 cannot unlock, 83 the passphrase is needed
    // (Chromium's own end at 43)
    assert!(pl::LAUNCHER_TEXT.contains(r#"while [ "$rc" = 83 ] || [ "$rc" = 81 ]; do"#));
    assert!(pl::LAUNCHER_TEXT.contains(r#"if [ "$rc" = 82 ]; then"#));
    assert!(!pl::LAUNCHER_TEXT.contains(r#"--thoron-portable-secret-fd=0 "$secret""#));
}

/// The launcher and the installer run for real (Linux only, as in the Python tests).
#[cfg(unix)]
mod on_linux {
    use std::collections::HashMap;
    use std::fs;
    use std::path::{Path, PathBuf};
    use std::process::{Command, Output, Stdio};

    use super::super::support::{executable, Temp};
    use super::VERSION;
    use crate::portable_linux as pl;

    fn run_with(program: &Path, args: &[&str], env: &HashMap<String, String>, clear: bool) -> Output {
        let mut command = Command::new(program);
        command.args(args).stdin(Stdio::null());
        if clear {
            command.env_clear();
        }
        command.envs(env).output().unwrap()
    }

    fn text(data: &[u8]) -> String {
        String::from_utf8_lossy(data).into_owned()
    }

    #[test]
    fn test_it_starts_the_current_version_with_the_profile_in_the_folder() {
        let d = Temp::new("Thoron portable \u{e9} ");
        let root = d.join("ThoronPortable");
        let program = root.join("Application").join(VERSION).join("thoron");
        fs::create_dir_all(program.parent().unwrap()).unwrap();
        executable(&program, "#!/bin/sh\nfor a in \"$@\"; do echo \"[$a]\"; done\n");
        fs::write(root.join("Application").join("current"), format!("{VERSION}\n")).unwrap();
        fs::write(root.join("variant"), "linux-x64-sse4\n").unwrap();
        executable(&root.join("thoron"), pl::LAUNCHER_TEXT);
        let out = run_with(&root.join("thoron"), &["a b", "c'd"], &HashMap::new(), false);
        assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
        let said = text(&out.stdout);
        assert!(
            said.contains(&format!("[--user-data-dir={}/User Data]", root.display())),
            "{said}"
        );
        assert!(said.contains("[a b]"));
        assert!(said.contains("[c'd]"));
        assert!(root.join("User Data").is_dir());
        fs::write(root.join("Application").join("current"), "../evil\n").unwrap();
        assert_eq!(
            run_with(&root.join("thoron"), &[], &HashMap::new(), false)
                .status
                .code(),
            Some(4)
        );
    }

    /// install-for-this-user (P3.10): the program into ~/.local/share/thoron, a menu entry and a systemd user
    /// timer, no administrator rights; --remove takes them away and keeps the profile.
    struct PerUser {
        _dir: Temp,
        home: PathBuf,
        root: PathBuf,
        bin: PathBuf,
        log: PathBuf,
    }

    impl PerUser {
        fn new() -> PerUser {
            let dir = Temp::new("per user \u{e9} ");
            let home = dir.join("home");
            let root = dir.join("ThoronPortable");
            let program = root.join("Application").join(VERSION).join("thoron");
            fs::create_dir_all(program.parent().unwrap()).unwrap();
            executable(&program, "#!/bin/sh\nfor a in \"$@\"; do echo \"[$a]\"; done\n");
            fs::write(root.join("Application").join("current"), format!("{VERSION}\n")).unwrap();
            fs::write(root.join("variant"), "linux-x64-sse4\n").unwrap();
            fs::write(root.join("README.txt"), "readme\n").unwrap();
            fs::create_dir_all(root.join("User Data")).unwrap();
            fs::write(root.join("User Data").join("Local State"), "{}").unwrap();
            executable(&root.join("thoron"), pl::LAUNCHER_TEXT);
            executable(&root.join(pl::INSTALLER), pl::INSTALLER_TEXT);
            // a systemctl that writes down what it is asked
            let bin = dir.join("bin");
            fs::create_dir_all(&bin).unwrap();
            executable(&bin.join("systemctl"), "#!/bin/sh\necho \"$@\" >> \"$SYSTEMCTL_LOG\"\n");
            let log = dir.join("systemctl.log");
            PerUser {
                _dir: dir,
                home,
                root,
                bin,
                log,
            }
        }

        fn run_it(&self, script: &Path, args: &[&str]) -> Output {
            let env: HashMap<String, String> = [
                ("HOME".to_string(), self.home.display().to_string()),
                ("PATH".to_string(), format!("{}:/usr/bin:/bin", self.bin.display())),
                ("SYSTEMCTL_LOG".to_string(), self.log.display().to_string()),
            ]
            .into_iter()
            .collect();
            run_with(script, args, &env, true)
        }
    }

    #[test]
    fn test_it_installs_for_this_user_and_removes_again() {
        let p = PerUser::new();
        let out = p.run_it(&p.root.join(pl::INSTALLER), &[]);
        assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
        let dest = p.home.join(".local/share/thoron");
        assert!(dest.join("Application").join(VERSION).join("thoron").is_file());
        assert!(dest.join(pl::PER_USER).is_file());
        assert!(!dest.join("User Data").exists()); // never a profile
        let units = p.home.join(".config/systemd/user");
        let service = fs::read_to_string(units.join("thoron-update.service")).unwrap();
        assert!(service.contains(&format!("ExecStart=\"{}/thoron\" --headless=new", dest.display())));
        assert!(service.contains("--thoron-scheduled-update"));
        assert!(fs::read_to_string(units.join("thoron-update.timer"))
            .unwrap()
            .contains("OnCalendar=daily"));
        let desktop = fs::read_to_string(p.home.join(".local/share/applications/thoron-user.desktop")).unwrap();
        assert!(desktop.contains(&format!("Exec=\"{}/thoron\" %U", dest.display())));
        assert!(fs::read_to_string(&p.log)
            .unwrap()
            .contains("--user enable --now thoron-update.timer"));
        // the installed copy's launcher: the usual profile, no profile folder of its own
        let started = p.run_it(&dest.join("thoron"), &["x"]);
        assert_eq!(started.status.code(), Some(0), "{}", text(&started.stderr));
        assert!(!text(&started.stdout).contains("--user-data-dir"));
        assert!(text(&started.stdout).contains("[x]"));
        assert!(!dest.join("User Data").exists());
        // the profile stays when Thoron goes
        let profile = p.home.join(".config/thoron");
        fs::create_dir_all(&profile).unwrap();
        let removed = p.run_it(&dest.join(pl::INSTALLER), &["--remove"]);
        assert_eq!(removed.status.code(), Some(0), "{}", text(&removed.stderr));
        assert!(!dest.exists());
        assert!(!units.join("thoron-update.timer").exists());
        assert!(profile.is_dir());
        assert!(fs::read_to_string(&p.log)
            .unwrap()
            .contains("--user disable --now thoron-update.timer"));
    }

    #[test]
    fn test_the_installed_copy_does_not_install_itself() {
        let p = PerUser::new();
        assert_eq!(p.run_it(&p.root.join(pl::INSTALLER), &[]).status.code(), Some(0));
        let again = p.run_it(&p.home.join(".local/share/thoron").join(pl::INSTALLER), &[]);
        assert_eq!(again.status.code(), Some(2));
    }

    /// A copy locked with a passphrase (P4.9 on Linux): the launcher first starts the browser without a question
    /// (a PC remembered in the keyring opens it), asks when it says 83, hands what was typed to the browser on its
    /// input (never its command line), asks again for 81, shows the browser's reason for 82.
    struct Locked {
        dir: Temp,
        root: PathBuf,
        data: PathBuf,
        bin: PathBuf,
        log: PathBuf,
    }

    impl Locked {
        fn new() -> Locked {
            let dir = Temp::new("locked \u{e9} ");
            let root = dir.join("ThoronPortable");
            let data = root.join("User Data");
            let program = root.join("Application").join(VERSION).join("thoron");
            fs::create_dir_all(program.parent().unwrap()).unwrap();
            // a browser that writes down its arguments and its input, then stops with the next code of CODES
            executable(
                &program,
                concat!(
                    "#!/bin/sh\n",
                    "printf \"ARGS\" >> \"$LOG\"; for a in \"$@\"; do printf \" [%s]\" \"$a\" >> \"$LOG\"; done; echo >> \"$LOG\"\n",
                    "case \"$*\" in *--thoron-portable-secret-fd=0*) printf \"INPUT %s\\n\" \"$(cat | tr \"\\n\" \"|\")\" >> \"$LOG\" ;; esac\n",
                    "printf \"DUMPS %s\\n\" \"$BREAKPAD_DUMP_LOCATION\" >> \"$LOG\"\n",
                    "code=$(head -n 1 \"$CODES\"); sed -i 1d \"$CODES\"\n",
                    "[ \"$code\" != 21 ] || rm -f \"$(dirname \"$PROBLEM\")/SingletonLock\"\n",
                    "case \"$code\" in 82|84) printf \"the key file is damaged.\" > \"$PROBLEM\" ;; esac\n",
                    "exit \"${code:-0}\"\n",
                ),
            );
            fs::write(root.join("Application").join("current"), format!("{VERSION}\n")).unwrap();
            fs::write(root.join("variant"), "linux-x64-sse4\n").unwrap();
            fs::create_dir_all(&data).unwrap();
            fs::write(data.join("Thoron Portable Key"), b"key file").unwrap();
            executable(&root.join("thoron"), pl::LAUNCHER_TEXT);
            // a zenity that types the next line of TYPED, or says no when it is "CANCEL"
            let bin = dir.join("bin");
            fs::create_dir_all(&bin).unwrap();
            executable(
                &bin.join("zenity"),
                concat!(
                    "#!/bin/sh\n",
                    "printf \"ZENITY\" >> \"$LOG\"; for a in \"$@\"; do printf \" [%s]\" \"$a\" >> \"$LOG\"; done; echo >> \"$LOG\"\n",
                    "case \"$*\" in *--entry*) ;; *) exit 0 ;; esac\n",
                    "line=$(head -n 1 \"$TYPED\"); sed -i 1d \"$TYPED\"\n",
                    "[ \"$line\" != CANCEL ] || exit 1\n",
                    "printf \"%s\\n\" \"$line\"\n",
                ),
            );
            let log = dir.join("log");
            fs::write(&log, "").unwrap();
            Locked {
                dir,
                root,
                data,
                bin,
                log,
            }
        }

        fn run_it(&self, typed: &[&str], codes: &[i32]) -> Output {
            let typed_file = self.dir.join("typed");
            let codes_file = self.dir.join("codes");
            fs::write(&typed_file, typed.iter().map(|t| format!("{t}\n")).collect::<String>()).unwrap();
            fs::write(&codes_file, codes.iter().map(|c| format!("{c}\n")).collect::<String>()).unwrap();
            let env: HashMap<String, String> = [
                ("PATH".to_string(), format!("{}:/usr/bin:/bin", self.bin.display())),
                ("DISPLAY".to_string(), ":99".to_string()),
                ("LOG".to_string(), self.log.display().to_string()),
                ("TYPED".to_string(), typed_file.display().to_string()),
                ("CODES".to_string(), codes_file.display().to_string()),
                (
                    "PROBLEM".to_string(),
                    self.data.join("Thoron Unlock Problem").display().to_string(),
                ),
            ]
            .into_iter()
            .collect();
            run_with(&self.root.join("thoron"), &["--flag", "two words"], &env, true)
        }

        fn lines(&self, start: &str) -> Vec<String> {
            fs::read_to_string(&self.log)
                .unwrap()
                .lines()
                .filter(|l| l.starts_with(start))
                .map(String::from)
                .collect()
        }
    }

    #[test]
    fn test_what_was_typed_goes_on_the_input_and_a_wrong_one_is_asked_again() {
        let l = Locked::new();
        let out = l.run_it(&["wrong passphrase", "the right passphrase"], &[83, 81, 0]);
        assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
        assert_eq!(
            l.lines("INPUT"),
            vec![
                "INPUT passphrase|wrong passphrase",
                "INPUT passphrase|the right passphrase"
            ]
        );
        let args = l.lines("ARGS");
        assert_eq!(args.len(), 3);
        assert!(!args[0].contains("secret-fd")); // the first try, without a question
        for line in &args[1..] {
            assert!(line.contains("[--thoron-portable-secret-fd=0] [--flag] [two words]"));
            assert!(!line.contains("passphrase]"));
        }
        assert_eq!(l.lines("ZENITY").len(), 2);
    }

    #[test]
    fn test_a_remembered_pc_opens_the_copy_without_a_question() {
        let l = Locked::new();
        let out = l.run_it(&[], &[0]);
        assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
        assert_eq!(l.lines("ZENITY"), Vec::<String>::new());
        assert_eq!(l.lines("ARGS").len(), 1);
        assert_eq!(l.lines("INPUT"), Vec::<String>::new());
    }

    #[test]
    fn test_a_start_while_the_browser_closes_still_asks() {
        // the lock names a process that lives (this one), as while the copy's browser is closing
        let l = Locked::new();
        let name = Command::new("uname").arg("-n").output().unwrap();
        let lock = format!("{}-{}", text(&name.stdout).trim(), std::process::id());
        std::os::unix::fs::symlink(&lock, l.data.join("SingletonLock")).unwrap();
        let out = l.run_it(&["the right passphrase"], &[83, 83, 0]);
        assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
        assert_eq!(l.lines("INPUT"), vec!["INPUT passphrase|the right passphrase"]);
        let inside = l.dir.path().display().to_string();
        assert!(l.lines("DUMPS").iter().all(|line| !line.contains(&inside)));
        // the lock went while the closing browser still held the profile (21)
        let out = l.run_it(&["the right passphrase"], &[21, 83, 0]);
        assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
        assert_eq!(l.lines("INPUT").len(), 2);
        std::os::unix::fs::symlink(&lock, l.data.join("SingletonLock")).unwrap();
        // the open browser took the start: nothing is asked
        let out = l.run_it(&[], &[0]);
        assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
        assert_eq!(l.lines("ZENITY").len(), 2);
    }

    #[test]
    fn test_quitting_the_question_starts_nothing() {
        let l = Locked::new();
        let out = l.run_it(&["CANCEL"], &[83]);
        assert_eq!(out.status.code(), Some(0));
        assert_eq!(l.lines("ARGS").len(), 1); // only the first try
        assert_eq!(l.lines("INPUT"), Vec::<String>::new());
    }

    #[test]
    fn test_what_was_typed_is_only_in_a_process_that_ends() {
        // the script itself waits while the browser runs, so no variable of its own may hold it
        let holders: Vec<&str> = pl::LAUNCHER_TEXT.lines().filter(|l| l.contains("$(ask)")).collect();
        assert_eq!(holders.len(), 1);
        assert!(
            holders[0].trim_start().starts_with("( typed=$(ask) && printf "),
            "{}",
            holders[0]
        );
    }

    #[test]
    fn test_a_passphrase_change_cut_short_is_left_to_the_browser() {
        for left in ["Thoron Portable Key.new", "Thoron Portable Key.old"] {
            let l = Locked::new();
            fs::rename(l.data.join("Thoron Portable Key"), l.data.join(left)).unwrap();
            fs::write(l.data.join("Local State"), r#"{"thoron_portable":{"locked":true}}"#).unwrap();
            let out = l.run_it(&["the passphrase"], &[83, 0]);
            assert_eq!(out.status.code(), Some(0), "{left}: {}", text(&out.stderr));
            assert!(
                !l.lines("ZENITY").iter().any(|line| line.contains("[--question]")),
                "{left}"
            );
            assert!(
                !l.lines("ARGS").iter().any(|line| line.contains("start-without-key")),
                "{left}"
            );
            assert_eq!(l.lines("INPUT"), vec!["INPUT passphrase|the passphrase"], "{left}");
        }
    }

    #[test]
    fn test_five_wrong_ones_stop_with_81() {
        let l = Locked::new();
        let typed: Vec<String> = (0..5).map(|n| format!("wrong {n}")).collect();
        let typed: Vec<&str> = typed.iter().map(String::as_str).collect();
        let out = l.run_it(&typed, &[83, 81, 81, 81, 81, 81]);
        assert_eq!(out.status.code(), Some(81));
        assert_eq!(l.lines("ARGS").len(), 6);
        assert_eq!(l.lines("INPUT").len(), 5);
    }

    #[test]
    fn test_the_browsers_reason_is_shown_when_the_copy_cannot_be_unlocked() {
        let l = Locked::new();
        let out = l.run_it(&[], &[82]); // a damaged key file: said at the first try
        assert_eq!(out.status.code(), Some(82));
        assert!(l
            .lines("ZENITY")
            .iter()
            .any(|line| line.contains("[--error]") && line.contains("[--text=the key file is damaged.]")));
        assert!(!l.data.join("Thoron Unlock Problem").exists());
    }

    #[test]
    fn test_a_key_that_opens_nothing_asks_and_starts_without_them() {
        let l = Locked::new();
        let out = l.run_it(&["the passphrase", "the passphrase"], &[83, 84, 83, 0]);
        assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
        assert!(l
            .lines("ZENITY")
            .iter()
            .any(|line| line.contains("[--question]") && line.contains("[--text=the key file is damaged.]")));
        let args = l.lines("ARGS");
        assert_eq!(args.len(), 4);
        assert!(!args[0].contains("start-without-key") && !args[1].contains("start-without-key"));
        assert!(args[2].contains("[--thoron-portable-start-without-key] [--flag] [two words]"));
        assert!(args[3]
            .contains("[--thoron-portable-secret-fd=0] [--thoron-portable-start-without-key] [--flag] [two words]"));
        assert_eq!(l.lines("INPUT").len(), 2);
        assert!(!l.data.join("Thoron Unlock Problem").exists());
    }

    #[test]
    fn test_a_missing_key_file_of_a_locked_copy_asks_before_starting_without_it() {
        let l = Locked::new();
        fs::remove_file(l.data.join("Thoron Portable Key")).unwrap();
        fs::write(l.data.join("Local State"), r#"{"thoron_portable":{"locked":true}}"#).unwrap();
        let out = l.run_it(&[], &[0]);
        assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
        assert!(l.lines("ZENITY").iter().any(|line| line.contains("[--question]")));
        assert!(l.lines("ARGS")[0].contains("[--thoron-portable-start-without-key]"));
        assert_eq!(l.lines("INPUT"), Vec::<String>::new());
    }

    #[test]
    fn test_a_start_without_the_key_file_that_fails_says_why() {
        let l = Locked::new();
        fs::remove_file(l.data.join("Thoron Portable Key")).unwrap();
        fs::write(l.data.join("Local State"), r#"{"thoron_portable":{"locked":true}}"#).unwrap();
        let out = l.run_it(&[], &[82]);
        assert_eq!(out.status.code(), Some(82));
        assert!(l
            .lines("ZENITY")
            .iter()
            .any(|line| line.contains("[--error]") && line.contains("[--text=the key file is damaged.]")));
        assert!(!l.data.join("Thoron Unlock Problem").exists());
    }

    #[test]
    fn test_a_copy_that_was_never_locked_starts_without_a_question() {
        let l = Locked::new();
        fs::remove_file(l.data.join("Thoron Portable Key")).unwrap();
        fs::write(l.data.join("Local State"), r#"{"thoron_portable":{"locked":false}}"#).unwrap();
        let out = l.run_it(&[], &[0]);
        assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
        assert_eq!(l.lines("ZENITY"), Vec::<String>::new());
        assert!(!l.lines("ARGS")[0].contains("start-without-key"));
        // an unlocked copy keeps its crash reports in its own folder
        assert_eq!(
            l.lines("DUMPS"),
            vec![format!("DUMPS {}", l.data.join("Crash Reports").display())]
        );
    }

    #[test]
    fn test_a_lock_taken_without_the_passphrase_asks_at_once() {
        // no key file and Local State says unlocked, but the browser finds a lock's values: it stops with 82, and
        // the launcher asks at once, with the browser's reason, whether to start without them
        let l = Locked::new();
        fs::remove_file(l.data.join("Thoron Portable Key")).unwrap();
        fs::write(l.data.join("Local State"), r#"{"thoron_portable":{"locked":false}}"#).unwrap();
        let out = l.run_it(&[], &[82, 0]);
        assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
        assert!(l
            .lines("ZENITY")
            .iter()
            .any(|line| line.contains("[--question]") && line.contains("[--text=the key file is damaged.]")));
        let args = l.lines("ARGS");
        assert_eq!(args.len(), 2);
        assert!(args[1].contains("[--thoron-portable-start-without-key] [--flag] [two words]"));
        assert!(!l.data.join("Thoron Unlock Problem").exists());
    }

    #[test]
    fn test_a_locked_copys_crash_reports_stay_off_the_drive() {
        let l = Locked::new();
        let out = l.run_it(&[], &[0]);
        assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
        let dumps = l.lines("DUMPS");
        assert_eq!(dumps.len(), 1);
        let place = dumps[0]["DUMPS ".len()..].to_string();
        assert!(!dumps[0].contains(&l.dir.path().display().to_string()));
        assert!(dumps[0].starts_with("DUMPS /"), "{}", dumps[0]);
        let _ = fs::remove_dir_all(place);
    }
}

#[test]
fn test_a_name_that_leads_out_is_refused() {
    // safer than the Python on purpose: it carried `..` from a crafted .deb into the package and the update .zip
    assert!(pl::leads_out("ThoronPortable/Application/1.2.3.4/../../../x"));
    assert!(pl::leads_out("ThoronPortable//x"));
    assert!(pl::leads_out("/x"));
    assert!(!pl::leads_out("ThoronPortable/Application/1.2.3.4/..x/x.."));
    let b = Build::new();
    let mut files = the_deb();
    files.push(("opt/kuchisofts/thoron/../../../x".into(), b"x".to_vec()));
    let refused = b.make(Some(files), "linux-x64-avx2", VERSION, &[], &[]).unwrap_err();
    assert!(
        refused.0.contains("a name that leads out of its folder"),
        "{}",
        refused.0
    );
    let archive = b.plain();
    let bad = b.dir.join("dist").join("bad").join(archive.file_name().unwrap());
    fs::create_dir_all(bad.parent().unwrap()).unwrap();
    let mut out = Header::new(&format!("ThoronPortable/Application/{VERSION}/../../../evil"));
    out.mode = 0o644;
    let mut hard = Header::new("ThoronPortable/hard");
    hard.kind = tar::HARD_LINK;
    hard.linkname = "ThoronPortable/thoron-portable".into();
    rewritten(&archive, &bad, &[(out, Some(b"x".to_vec())), (hard, None)]);
    let problems = pl::audit(&bad, None).unwrap();
    assert!(
        problems
            .iter()
            .any(|p| p.starts_with("a name that leads out of its folder: ")),
        "{problems:?}"
    );
    assert!(
        problems
            .iter()
            .any(|p| p.starts_with("a hard link: ThoronPortable/hard")),
        "{problems:?}"
    );
    let refused = pl::update_zip(&bad, &b.dir.join("out")).unwrap_err();
    assert!(
        refused.0.contains("a name that leads out of its folder"),
        "{}",
        refused.0
    );
}
