// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The tests of `thoron-import-profile`: the Python tool's tests of the import and of its report, under the same
//! names, and the ones for what the Rust program does itself (SHA-256, JSON, SQLite, the report's format).

use super::*;
use std::cell::Cell;
use std::collections::BTreeMap;
use std::time::Duration;

/// A folder for one test, removed afterwards; resolved, as the tool resolves the folders it is given.
struct Temp(PathBuf);

impl Temp {
    fn new(name: &str) -> Temp {
        let root = std::env::temp_dir().join(format!("thoron-ip-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        Temp(resolve(&root))
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn write(path: &Path, bytes: impl AsRef<[u8]>) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, bytes).unwrap();
}

fn snapshot(root: &Path) -> BTreeMap<String, Vec<u8>> {
    let mut found = BTreeMap::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(folder) = stack.pop() {
        for entry in fs::read_dir(&folder).unwrap().flatten() {
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
            } else {
                found.insert(posix(&path, root), fs::read(&path).unwrap());
            }
        }
    }
    found
}

/// The import with the given digest of a checked file and action before each copy, the source taken as quiet.
fn import_with(
    source: &Path,
    dest: &Path,
    hash: &mut dyn FnMut(&Path) -> io::Result<Digest>,
    copying: &mut dyn FnMut(&Path),
    reading: &mut dyn FnMut(&Path) -> io::Result<()>,
) -> Result<Copied, ImportError> {
    import_profile_with(
        source,
        dest,
        &mut Hooks {
            quiet_seconds: 0.0,
            hash,
            copying,
            reading,
            stopped: &|| false,
            replace: None,
        },
    )
}

/// The import, the files written just before it taken as quiet (the wait for a closing browser has its own tests).
fn import_now(source: &Path, dest: &Path) -> Result<Copied, ImportError> {
    import_with(source, dest, &mut |path| sha256::file(path), &mut |_| {}, &mut |_| {
        Ok(())
    })
}

/// The program's run on two folders, as `run` does it with the files taken as quiet: its exit status and output.
fn run_now(source: &Path, dest: &Path) -> (u8, String) {
    let mut printed = String::new();
    let mut hash = |path: &Path| sha256::file(path);
    let mut copying = |_: &Path| {};
    let mut reading = |_: &Path| Ok(());
    let mut hooks = Hooks {
        quiet_seconds: 0.0,
        hash: &mut hash,
        copying: &mut copying,
        reading: &mut reading,
        stopped: &|| false,
        replace: None,
    };
    let code = run_with(source, dest, &mut hooks, &mut |text| {
        printed.push_str(text);
        printed.push('\n');
    });
    (code, printed)
}

fn age(root: &Path, seconds: u64) {
    let when = SystemTime::now() - Duration::from_secs(seconds);
    for path in snapshot(root).keys() {
        let file = File::options().write(true).open(root.join(path)).unwrap();
        file.set_modified(when).unwrap();
    }
}

// --- the import: ImportTests ---------------------------------------------------------------------------------

struct Profiles {
    tmp: Temp,
    src: PathBuf,
    dst: PathBuf,
}

fn profiles(name: &str) -> Profiles {
    let tmp = Temp::new(name);
    let src = tmp.0.join("Thorium").join("User Data");
    write(&src.join("Local State"), r#"{"os_crypt": {"encrypted_key": "k"}}"#);
    write(&src.join("Default").join("Login Data"), b"\x00sqlite-ish".repeat(100));
    write(
        &src.join("Default").join("Sessions").join("Session_1"),
        b"SNSS\x03\x00\x00\x00",
    );
    let dst = tmp.0.join("Thoron").join("User Data");
    Profiles { tmp, src, dst }
}

#[test]
fn test_copies_every_file_and_verifies() {
    let p = profiles("copies");
    let before = snapshot(&p.src);
    let report = import_now(&p.src, &p.dst).unwrap();
    assert_eq!(snapshot(&p.dst), before);
    assert_eq!(snapshot(&p.src), before); // the source is never changed
    assert_eq!(report.files, before.len());
    assert!(report.verified);
}

#[test]
fn test_accepts_a_fresh_install_folder_with_only_crashpad() {
    let p = profiles("crashpad");
    fs::create_dir_all(p.dst.join("Crashpad")).unwrap();
    import_now(&p.src, &p.dst).unwrap();
    assert!(p.dst.join("Local State").is_file());
}

#[test]
fn test_refuses_a_destination_that_already_has_a_profile() {
    let p = profiles("has-profile");
    write(&p.dst.join("Local State"), "{}");
    assert!(matches!(import_now(&p.src, &p.dst), Err(ImportError::Refused(_))));
    assert_eq!(fs::read_to_string(p.dst.join("Local State")).unwrap(), "{}");
}

#[test]
fn test_refuses_while_either_browser_runs() {
    let p = profiles("running");
    write(&p.src.join("lockfile"), "");
    assert!(matches!(import_now(&p.src, &p.dst), Err(ImportError::Refused(_))));
    fs::remove_file(p.src.join("lockfile")).unwrap();
    write(&p.dst.join("lockfile"), "");
    assert!(matches!(import_now(&p.src, &p.dst), Err(ImportError::Refused(_))));
}

#[test]
fn test_refuses_a_source_that_is_not_user_data() {
    let p = profiles("not-user-data");
    let error = import_now(p.src.parent().unwrap(), &p.dst).unwrap_err();
    assert!(
        error
            .to_string()
            .ends_with("is not a browser 'User Data' folder (no 'Local State')"),
        "{error}"
    );
}

#[test]
fn test_refuses_copying_into_the_source() {
    let p = profiles("into-source");
    let error = import_now(&p.src, &p.src.join("Default")).unwrap_err();
    assert_eq!(
        error,
        ImportError::Refused("the source and destination folders overlap".into())
    );
    // and the other way round, and one folder written in another case (the same folder on Windows)
    assert!(import_now(&p.src, p.src.parent().unwrap()).is_err());
    if cfg!(windows) {
        let other_case = PathBuf::from(p.src.to_string_lossy().to_uppercase()).join("Default");
        assert!(import_now(&p.src, &other_case).is_err());
    }
}

#[test]
fn test_verification_failure_is_reported() {
    let p = profiles("verification");
    let calls = Cell::new(0);
    let mut flaky = |path: &Path| {
        calls.set(calls.get() + 1);
        // the second check of a copy finds it different
        if calls.get() == 2 {
            Ok([0u8; 32])
        } else {
            sha256::file(path)
        }
    };
    let error = import_with(&p.src, &p.dst, &mut flaky, &mut |_| {}, &mut |_| Ok(())).unwrap_err();
    assert!(
        matches!(&error, ImportError::VerificationFailed(text) if text.starts_with("1 file(s) differ after copying (for example ['")),
        "{error}"
    );
    assert!(error.to_string().contains("for inspection"));
}

#[test]
fn test_unreadable_folder_stops_the_import() {
    let p = profiles("unreadable");
    let mut denied = |folder: &Path| {
        if folder.ends_with("Sessions") {
            Err(io::Error::new(io::ErrorKind::PermissionDenied, "listing denied"))
        } else {
            Ok(())
        }
    };
    let error = import_with(&p.src, &p.dst, &mut |path| sha256::file(path), &mut |_| {}, &mut denied).unwrap_err();
    assert!(error.to_string().starts_with("cannot read part of "), "{error}");
    assert!(
        error.to_string().ends_with("(listing denied); nothing was imported"),
        "{error}"
    );
    assert!(!p.dst.exists());
}

/// A link (or, where Windows allows no link, a junction) from `link` to the folder `target`.
fn folder_link(link: &Path, target: &Path) -> bool {
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(target, link).is_ok()
    }
    #[cfg(windows)]
    {
        std::os::windows::fs::symlink_dir(target, link).is_ok()
            || std::process::Command::new("cmd")
                .args(["/c", "mklink", "/J"])
                .arg(link)
                .arg(target)
                .output()
                .is_ok_and(|out| out.status.success())
    }
}

#[test]
fn test_refuses_junctions_and_links() {
    let p = profiles("links");
    let target = p.tmp.0.join("elsewhere");
    write(&target.join("x.txt"), "outside");
    let link = p.src.join("Default").join("link");
    if !folder_link(&link, &target) {
        eprintln!("SKIPPED test_refuses_junctions_and_links: cannot create a link here");
        return;
    }
    let error = import_now(&p.src, &p.dst).unwrap_err();
    assert!(
        error
            .to_string()
            .ends_with("is a link or junction; refusing to follow it"),
        "{error}"
    );
    assert!(error.to_string().contains("link"));
}

#[test]
fn a_link_in_the_destination_is_refused_and_the_source_is_left_alone() {
    // a Thoron folder whose Default is a link or junction to Thorium's own Default
    let p = profiles("dest-link");
    let before = snapshot(&p.src);
    fs::create_dir_all(&p.dst).unwrap();
    if !folder_link(&p.dst.join("Default"), &p.src.join("Default")) {
        eprintln!("SKIPPED a_link_in_the_destination_is_refused_and_the_source_is_left_alone: no link here");
        return;
    }
    let error = import_now(&p.src, &p.dst).unwrap_err();
    assert!(
        error
            .to_string()
            .ends_with("is a link or junction; refusing to follow it"),
        "{error}"
    );
    assert_eq!(snapshot(&p.src), before);
}

#[test]
fn a_copy_onto_the_file_itself_leaves_it_as_it_is() {
    let p = profiles("same-file");
    let file = p.src.join("Default").join("Login Data");
    let before = fs::read(&file).unwrap();
    assert!(copy_and_hash(&file, &file).is_err());
    assert_eq!(fs::read(&file).unwrap(), before);
}

#[test]
fn test_browser_started_during_copy_fails() {
    let p = profiles("started");
    let lockfile = p.src.join("lockfile");
    let mut start_browser = |_: &Path| fs::write(&lockfile, "").unwrap();
    let error = import_with(
        &p.src,
        &p.dst,
        &mut |path| sha256::file(path),
        &mut start_browser,
        &mut |_| Ok(()),
    )
    .unwrap_err();
    assert!(
        error.to_string().starts_with("a browser was started during the import"),
        "{error}"
    );
}

#[test]
fn test_cli() {
    let p = profiles("cli");
    let (code, printed) = run_now(&p.src, &p.dst);
    assert_eq!(code, 0, "{printed}");
    assert!(printed.contains("verified"));
    let (code, printed) = run_now(&p.src, &p.dst); // now refused
    assert_eq!(code, 1, "{printed}");
    assert!(printed.starts_with("import: ") && printed.contains("already holds a profile; nothing was changed"));
}

#[test]
fn a_stopped_import_says_so_and_leaves_the_source_alone() {
    let p = profiles("stopped");
    let before = snapshot(&p.src);
    // Ctrl+C while the first file is copied: the import stops before the next one
    let pressed = Cell::new(false);
    let mut stop_now = |_: &Path| pressed.set(true);
    let mut hash = |path: &Path| sha256::file(path);
    let mut reading = |_: &Path| Ok(());
    let mut hooks = Hooks {
        quiet_seconds: 0.0,
        hash: &mut hash,
        copying: &mut stop_now,
        reading: &mut reading,
        stopped: &|| pressed.get(),
        replace: None,
    };
    let result = import_profile_with(&p.src, &p.dst, &mut hooks);
    let error = result.unwrap_err();
    assert!(
        error
            .to_string()
            .starts_with("stopped; the source is unchanged, and the partial copy in "),
        "{error}"
    );
    assert_eq!(snapshot(&p.src), before);
}

#[test]
fn a_copy_keeps_the_original_s_times_and_read_only_mark() {
    let p = profiles("times");
    let file = p.src.join("Default").join("Login Data");
    let when = SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000);
    File::options()
        .write(true)
        .open(&file)
        .unwrap()
        .set_modified(when)
        .unwrap();
    let mut permissions = fs::metadata(&file).unwrap().permissions();
    permissions.set_readonly(true);
    fs::set_permissions(&file, permissions).unwrap();
    import_now(&p.src, &p.dst).unwrap();
    let copy = fs::metadata(p.dst.join("Default").join("Login Data")).unwrap();
    assert_eq!(copy.modified().unwrap(), when);
    assert!(copy.permissions().readonly());
    for folder in [&p.src, &p.dst] {
        let path = folder.join("Default").join("Login Data");
        let mut permissions = fs::metadata(&path).unwrap().permissions();
        #[allow(clippy::permissions_set_readonly_false)]
        permissions.set_readonly(false);
        fs::set_permissions(&path, permissions).unwrap();
    }
}

// --- the import: LinuxSingletonTests ---------------------------------------------------------------------------

#[cfg(unix)]
mod linux_singletons {
    use super::*;

    fn closed_profile(name: &str) -> (Temp, PathBuf) {
        let tmp = Temp::new(name);
        let src = tmp.0.join("thorium");
        write(&src.join("Local State"), "{}");
        write(&src.join("Default").join("Preferences"), "{}");
        age(&src, 3600);
        (tmp, src)
    }

    fn link(src: &Path, name: &str, target: &str) {
        std::os::unix::fs::symlink(target, src.join(name)).unwrap();
    }

    fn host() -> String {
        String::from_utf8(std::process::Command::new("hostname").output().unwrap().stdout)
            .unwrap()
            .trim()
            .into()
    }

    #[test]
    fn test_the_links_of_a_closed_browser_are_left_out() {
        let (tmp, src) = closed_profile("singletons");
        link(&src, "SingletonLock", &format!("{}-999999999", host())); // no such process
        link(&src, "SingletonCookie", "1234567890");
        link(&src, "SingletonSocket", "/tmp/.org.chromium.Chromium.x/SingletonSocket");
        import_profile(&src, &tmp.0.join("thoron")).unwrap();
        assert!(tmp.0.join("thoron").join("Default").join("Preferences").is_file());
        for name in SINGLETONS {
            assert!(fs::symlink_metadata(tmp.0.join("thoron").join(name)).is_err());
        }
    }

    #[test]
    fn test_a_running_browser_or_another_computer_s_lock_refuses() {
        let (tmp, src) = closed_profile("singleton-live");
        link(&src, "SingletonLock", &format!("{}-{}", host(), std::process::id())); // this process: alive
        assert!(import_profile(&src, &tmp.0.join("thoron")).is_err());
        fs::remove_file(src.join("SingletonLock")).unwrap();
        link(&src, "SingletonLock", "another-computer-123");
        assert!(import_profile(&src, &tmp.0.join("thoron")).is_err());
    }

    #[test]
    fn test_another_link_is_still_refused() {
        let (tmp, src) = closed_profile("singleton-other");
        link(&src, "Bookmarks", "/etc/passwd");
        assert!(import_profile(&src, &tmp.0.join("thoron")).is_err());
    }
}

// --- the import: JustWrittenTests ------------------------------------------------------------------------------

fn just_written(name: &str) -> (Temp, PathBuf, PathBuf) {
    let tmp = Temp::new(name);
    let src = tmp.0.join("Thorium").join("User Data");
    write(&src.join("Local State"), "{}");
    write(&src.join("Default").join("Preferences"), "{}");
    let dst = tmp.0.join("Thoron").join("User Data");
    (tmp, src, dst)
}

fn files_of(root: &Path) -> Vec<PathBuf> {
    snapshot(root).keys().map(|rel| root.join(rel)).collect()
}

#[test]
fn test_a_source_written_a_moment_ago_is_refused_and_nothing_is_written() {
    let (_tmp, src, dst) = just_written("moment");
    let error = import_profile(&src, &dst).unwrap_err();
    assert!(error.to_string().contains("a moment ago"), "{error}");
    assert!(!dst.exists());
}

#[test]
fn test_a_quiet_source_is_imported() {
    let (_tmp, src, dst) = just_written("quiet");
    age(&src, 60);
    assert!(import_profile(&src, &dst).unwrap().verified);
}

#[test]
fn test_a_date_far_in_the_future_is_a_wrong_clock_not_a_write() {
    let (_tmp, src, _dst) = just_written("clock");
    age(&src, 60);
    let set = |when: SystemTime| {
        File::options()
            .write(true)
            .open(src.join("Local State"))
            .unwrap()
            .set_modified(when)
    };
    set(SystemTime::now() + Duration::from_secs(3600)).unwrap();
    assert_eq!(recently_written(&files_of(&src), now(), QUIET_SECONDS), None);
    set(SystemTime::now() + Duration::from_secs(2)).unwrap(); // within the slack: as good as now
    assert_eq!(
        recently_written(&files_of(&src), now(), QUIET_SECONDS),
        Some("Local State".into())
    );
}

// --- the import report -----------------------------------------------------------------------------------------

/// Made-up values that must never be in a report.
const SECRETS: [&str; 6] = [
    "s3cret-pass-value",
    "someone@example.com",
    "https://bank.example/login",
    "cookie-value-9f2",
    "Street 7, Town",
    "Saved bookmark title",
];

fn database(path: &Path, sql: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    sqlite::Connection::open(path, false).unwrap().execute(sql).unwrap();
}

fn make_profile(folder: &Path) {
    fs::create_dir_all(folder).unwrap();
    write(&folder.join("Preferences"), "{}");
    write(
        &folder.join("Bookmarks"),
        format!(
            r#"{{"roots": {{"bookmark_bar": {{"type": "folder", "children": [{{"type": "url", "name": "{}", "url": "{}"}}, {{"type": "folder", "children": [{{"type": "url", "name": "b", "url": "https://example.org/"}}]}}]}}, "other": {{"type": "folder", "children": [{{"type": "url", "name": "c", "url": "https://example.net/"}}]}}}}}}"#,
            SECRETS[5], SECRETS[2]
        ),
    );
    database(
        &folder.join("History"),
        &format!(
            "CREATE TABLE urls(url TEXT); INSERT INTO urls VALUES('{}'),('https://example.org/');",
            SECRETS[2]
        ),
    );
    database(
        &folder.join("Login Data"),
        &format!(
            "CREATE TABLE logins(origin_url TEXT, username_value TEXT, password_value BLOB); INSERT INTO logins \
             VALUES('{}', '{}', '{}');",
            SECRETS[2], SECRETS[1], SECRETS[0]
        ),
    );
    database(
        &folder.join("Network").join("Cookies"),
        &format!(
            "CREATE TABLE cookies(host_key TEXT, value TEXT); INSERT INTO cookies VALUES('bank.example', '{}'), \
             ('example.org', 'x'),('example.net', 'y');",
            SECRETS[3]
        ),
    );
    database(
        &folder.join("Web Data"),
        &format!(
            "CREATE TABLE autofill(name TEXT, value TEXT); INSERT INTO autofill VALUES('address', '{}');",
            SECRETS[4]
        ),
    );
    write(
        &folder
            .join("Extensions")
            .join("abcdefghijklmnopabcdefghijklmnop")
            .join("1.0")
            .join("manifest.json"),
        "{}",
    );
}

struct Reported {
    tmp: Temp,
    source: PathBuf,
    dest: PathBuf,
}

fn reported(name: &str) -> Reported {
    let tmp = Temp::new(name);
    let (source, dest) = (
        tmp.0.join("Thorium").join("User Data"),
        tmp.0.join("Thoron").join("User Data"),
    );
    write(&source.join("Local State"), "{}");
    make_profile(&source.join("Default"));
    make_profile(&source.join("Profile 1"));
    write(&source.join("Profile 1").join("Web Data"), "not a database at all");
    Reported { tmp, source, dest }
}

impl Reported {
    fn written(&self) -> String {
        fs::read_to_string(self.dest.parent().unwrap().join(REPORT_NAME)).unwrap()
    }

    fn report(&self) -> Report {
        let copied = import_now(&self.source, &self.dest).unwrap();
        import_report(&self.dest, &copied).unwrap()
    }
}

fn profile<'a>(report: &'a Report, name: &str) -> &'a ProfileReport {
    &report.profiles.iter().find(|(n, _)| n == name).unwrap().1
}

#[test]
fn test_every_import_writes_the_report_with_the_counts() {
    let r = reported("report");
    let (code, printed) = run_now(&r.source, &r.dest);
    assert_eq!(code, 0, "{printed}");
    let written = r.written().replace("\r\n", "\n");
    assert!(written.contains("\"verified\": true,"), "{written}");
    assert!(
        written.contains(
            "  \"profiles\": {\n    \"Default\": {\n      \"counts\": {\n        \"bookmarks\": 3,\n        \
             \"history entries\": 2,\n        \"saved passwords\": 1,\n        \"cookies\": 3,\n        \
             \"autofill entries\": 1,\n        \"extensions\": 1\n      },"
        ),
        "{written}"
    );
    assert!(printed.contains("Default: 3 bookmarks"));
    assert!(printed.contains("not brought over: nothing"));
    if cfg!(windows) {
        assert!(r.written().contains("\r\n") && !r.written().replace("\r\n", "").contains('\n'));
    }
}

#[test]
fn test_what_could_not_be_counted_is_said() {
    let r = reported("not-counted");
    let report = r.report();
    assert_eq!(
        profile(&report, "Profile 1").not_counted,
        vec!["autofill entries: the database could not be read"]
    );
}

#[test]
fn test_the_source_is_unchanged_and_the_databases_are_checked() {
    let r = reported("databases");
    let report = r.report();
    assert!(report.source_unchanged);
    assert_eq!(profile(&report, "Default").databases, vec!["all ok"]);
    // Profile 1's Web Data is not a database at all
    assert_eq!(
        profile(&report, "Profile 1").databases,
        vec!["Web Data: cannot be opened (DatabaseError)"]
    );
}

#[test]
fn test_a_source_that_changes_during_the_import_is_refused() {
    let r = reported("changes");
    let source = r.source.clone();
    // the second look at the source's Bookmarks finds it changed
    let mut changing = |path: &Path| {
        if path.file_name() == Some("Bookmarks".as_ref()) && path.starts_with(&source) {
            Ok([0u8; 32])
        } else {
            sha256::file(path)
        }
    };
    let error = import_with(&r.source, &r.dest, &mut changing, &mut |_| {}, &mut |_| Ok(())).unwrap_err();
    assert!(error.to_string().contains("changed during the import"), "{error}");
    assert!(error
        .to_string()
        .starts_with("2 file(s) of the source changed during the import (for example ['"));
}

#[test]
fn test_the_report_holds_no_secret_value() {
    let r = reported("secrets");
    let (_, printed) = run_now(&r.source, &r.dest);
    let written = r.written();
    for secret in SECRETS
        .iter()
        .copied()
        .chain(["bank.example", "example.org", "abcdefghijklmnop"])
    {
        assert!(!written.contains(secret), "{secret}");
        assert!(!printed.contains(secret), "{secret}");
    }
}

#[test]
fn test_counting_reads_a_copy_and_leaves_the_profile_alone() {
    let r = reported("leaves-alone");
    run_now(&r.source, &r.dest);
    let login = r.dest.join("Default").join("Login Data");
    let before = fs::read(&login).unwrap();
    profile_report(&r.dest.join("Default")).unwrap();
    assert_eq!(fs::read(&login).unwrap(), before);
    assert!(!r.dest.join("Default").join("Login Data-journal").exists());
}

#[test]
fn test_no_report_without_an_import() {
    let r = reported("no-report");
    write(&r.dest.join("Default").join("Preferences"), "{}");
    let (code, _) = run_now(&r.source, &r.dest);
    assert_eq!(code, 1);
    assert!(!r.dest.parent().unwrap().join(REPORT_NAME).exists());
}

#[test]
fn test_data_chrome_locks_to_itself_is_named_not_counted_as_brought_over() {
    // threat model I6: an app-bound key in Local State; Thoron never tries to get around it
    let r = reported("locked");
    write(
        &r.source.join("Local State"),
        r#"{"os_crypt": {"encrypted_key": "made-up", "app_bound_encrypted_key": "made-up too"}}"#,
    );
    let (code, printed) = run_now(&r.source, &r.dest);
    assert_eq!(code, 0, "{printed}");
    let written = r.written().replace("\r\n", "\n");
    assert!(
        written.contains(&format!("  \"not_brought_over\": [\n    \"{LOCKED_NOTE}\"\n  ]\n}}\n")),
        "{written}"
    );
    assert!(
        written.contains("\"locked\": [\n        \"saved passwords\",\n        \"cookies\"\n      ]"),
        "{written}"
    );
    assert!(printed.contains("saved passwords: copied, but locked"));
    assert!(printed.contains("app-bound"));
}

#[test]
fn test_a_thorium_profile_has_nothing_locked() {
    let r = reported("not-locked");
    write(
        &r.source.join("Local State"),
        r#"{"os_crypt": {"encrypted_key": "made-up"}}"#,
    );
    let (code, printed) = run_now(&r.source, &r.dest);
    assert_eq!(code, 0, "{printed}");
    let written = r.written().replace("\r\n", "\n");
    assert!(written.ends_with("  \"not_brought_over\": []\n}\n"), "{written}");
    assert!(!written.contains("\"locked\""));
    assert!(printed.contains("not brought over: nothing"));
    for broken in ["not json", "[]", r#"{"os_crypt": "x"}"#] {
        write(&r.source.join("Local State"), broken);
        assert!(!locked_to_its_browser(&r.source));
    }
}

#[test]
fn test_the_report_s_temporary_copies_are_deleted_on_success_and_on_failure() {
    // threat model I8: the copies of the databases the report reads hold secrets; they are made inside the
    // destination, never in the system's temporary folder, and none may stay behind
    let r = reported("scratch");
    run_now(&r.source, &r.dest);
    let scratch = r.dest.join(SCRATCH_NAME);
    let mut made_in = Vec::new();
    profile_report_with(&r.dest.join("Default"), &mut |folder| {
        made_in.push(folder.parent().unwrap().to_path_buf())
    })
    .unwrap();
    assert!(!made_in.is_empty());
    assert!(made_in.iter().all(|folder| *folder == scratch), "{made_in:?}");
    assert!(!scratch.exists());
    // a failure while a copy is there: it goes all the same
    let failed = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        profile_report_with(&r.dest.join("Default"), &mut |folder| {
            fs::write(folder.join("left"), "a copy").unwrap();
            panic!("stopped");
        })
    }));
    assert!(failed.is_err());
    assert!(!scratch.exists());
}

#[test]
fn test_what_a_stopped_report_left_goes_before_the_next_one() {
    let r = reported("left");
    let (code, printed) = run_now(&r.source, &r.dest);
    assert_eq!(code, 0, "{printed}");
    let left = r.dest.join(SCRATCH_NAME).join("tmp-left").join("db");
    write(&left, "a copy a stopped run left");
    profile_report(&r.dest.join("Default")).unwrap();
    assert!(!r.dest.join(SCRATCH_NAME).exists());
    drop(r.tmp);
}

/// A Bookmarks file with one bookmark at the bottom of `levels` folders, each inside the one before.
fn nested_bookmarks(levels: usize) -> String {
    format!(
        "{{\"roots\": {{\"bookmark_bar\": {}{{\"type\": \"url\"}}{}}}}}",
        "{\"type\": \"folder\", \"children\": [".repeat(levels),
        "]}".repeat(levels)
    )
}

/// The Bookmarks file comes from another browser's profile (threat model I3, F1): whatever it holds, the report
/// gives a count or says it could not be read, and never fails.
fn crafted() -> (Temp, PathBuf) {
    let tmp = Temp::new(&format!("crafted-{:?}", std::thread::current().id()).replace(['(', ')'], ""));
    let profile = tmp.0.join("Default");
    make_profile(&profile);
    (tmp, profile)
}

#[test]
fn test_a_file_that_is_not_what_a_browser_writes_is_not_counted() {
    let (_tmp, profile) = crafted();
    let path = profile.join("Bookmarks");
    let contents: Vec<Vec<u8>> = vec![
        "[".repeat(200_000).into_bytes(),
        nested_bookmarks(5_000).into_bytes(),
        br#"{"roots": [1, 2]}"#.to_vec(),
        b"[1]".to_vec(),
        br#""text""#.to_vec(),
        Vec::new(),
        b"\xff\xfe not text".to_vec(),
    ];
    for content in contents {
        fs::write(&path, &content).unwrap();
        let shown = String::from_utf8_lossy(&content[..content.len().min(40)]).into_owned();
        assert_eq!(count_bookmarks(&path), None, "{shown}");
        let report = profile_report(&profile).unwrap();
        assert_eq!(
            report.not_counted,
            vec!["bookmarks: the file could not be read"],
            "{shown}"
        );
        assert_eq!(report.count("bookmarks"), 0);
        assert_eq!(report.count("saved passwords"), 1); // the rest is counted as before
    }
}

#[test]
fn test_odd_shapes_and_deep_trees_are_counted_without_an_error() {
    let (_tmp, profile) = crafted();
    let path = profile.join("Bookmarks");
    let count = |content: &str| {
        fs::write(&path, content).unwrap();
        count_bookmarks(&path)
    };
    assert_eq!(
        count(r#"{"roots": {"a": {"children": 5}, "b": {"children": {"x": 1}}, "c": 7}}"#),
        Some(0)
    );
    assert_eq!(count(r#"{"roots": null}"#), Some(0));
    // deeper than a recursive walk could go, and still within what the JSON reader takes
    assert_eq!(count(&nested_bookmarks(600)), Some(1));
}

#[test]
fn test_a_file_larger_than_a_bookmarks_file_can_be_is_not_read() {
    let (_tmp, profile) = crafted();
    let path = profile.join("Bookmarks");
    fs::write(&path, nested_bookmarks(1)).unwrap();
    assert_eq!(count_bookmarks_up_to(&path, 10), None);
    assert_eq!(count_bookmarks(&path), Some(1));
}

// --- what the Rust program does itself -----------------------------------------------------------------------

#[test]
fn the_report_is_written_as_python_wrote_it() {
    let report = Report {
        files: 3,
        bytes: 1_610_612_736,
        verified: true,
        source_unchanged: true,
        profiles: vec![(
            "Profil é".into(),
            ProfileReport {
                counts: vec![("bookmarks", 3), ("extensions", 0)],
                not_counted: vec![],
                databases: vec!["all ok".into()],
                locked: Some(vec!["cookies"]),
            },
        )],
        not_brought_over: vec!["a \"quoted\" note\twith a tab \u{1F600}".into()],
    };
    // what json.dumps(..., indent=2) wrote for the same report
    let want = "{\n  \"format\": \"thoron-import-report\",\n  \"version\": 1,\n  \"files\": 3,\n  \"bytes\": \
                1610612736,\n  \"verified\": true,\n  \"source_unchanged\": true,\n  \"profiles\": {\n    \
                \"Profil \\u00e9\": {\n      \"counts\": {\n        \"bookmarks\": 3,\n        \"extensions\": 0\n      \
                },\n      \"not_counted\": [],\n      \"databases\": [\n        \"all ok\"\n      ],\n      \
                \"locked\": [\n        \"cookies\"\n      ]\n    }\n  },\n  \"not_brought_over\": [\n    \"a \
                \\\"quoted\\\" note\\twith a tab \\ud83d\\ude00\"\n  ]\n}";
    assert_eq!(report_json(&report), want);
    assert_eq!(
        report_text(&report),
        "import: copied 3 files (1.50 GB), every file verified\n  Profil é: 3 bookmarks, 0 extensions\n    \
         cookies: copied, but locked to the browser they come from (see below)\n  not brought over: a \"quoted\" \
         note\twith a tab \u{1F600}"
    );
}

#[test]
fn sizes_are_rounded_as_python_rounds_them() {
    // f"{x:.2f}" on the exact value, half to even
    assert_eq!(gigabytes(0), "0.00");
    assert_eq!(gigabytes(134_217_728), "0.12"); // 0.125 exactly: to the even 0.12
    assert_eq!(gigabytes(402_653_184), "0.38"); // 0.375 exactly: to the even 0.38
    assert_eq!(gigabytes(134_217_729), "0.13");
    assert_eq!(gigabytes(1 << 30), "1.00");
    assert_eq!(gigabytes(u64::MAX), "17179869184.00");
}

// --- the replacement the portable takeover uses ---------------------------------------------------------------

/// The import with `file` written as `with` makes it, the files taken as quiet.
fn import_replacing(
    source: &Path,
    dest: &Path,
    file: &Path,
    with: &mut dyn FnMut(&[u8]) -> Vec<u8>,
    hash: &mut dyn FnMut(&Path) -> io::Result<Digest>,
) -> Result<Copied, ImportError> {
    import_profile_with(
        source,
        dest,
        &mut Hooks {
            quiet_seconds: 0.0,
            hash,
            copying: &mut |_| {},
            reading: &mut |_| Ok(()),
            stopped: &|| false,
            replace: Some(Replace { file, with }),
        },
    )
}

#[test]
fn a_replaced_file_never_holds_the_source_s_bytes() {
    let p = profiles("replaced");
    let before = snapshot(&p.src);
    let mut seen = Vec::new();
    let mut with = |bytes: &[u8]| {
        seen.push(bytes.to_vec());
        b"{\"os_crypt\": {\"encrypted_key\": \"protected\"}}".to_vec()
    };
    let copied = import_replacing(&p.src, &p.dst, Path::new("Local State"), &mut with, &mut |path| {
        sha256::file(path)
    })
    .unwrap();
    // the hook saw the source's bytes, the copy holds the replacement only, every other file is as it was
    assert_eq!(seen, vec![before["Local State"].clone()]);
    let mut want = before.clone();
    want.insert(
        "Local State".into(),
        b"{\"os_crypt\": {\"encrypted_key\": \"protected\"}}".to_vec(),
    );
    assert_eq!(snapshot(&p.dst), want);
    assert_eq!(snapshot(&p.src), before);
    // the size counted is the source's, as the import counts it
    assert_eq!(copied.bytes, before.values().map(|b| b.len() as u64).sum::<u64>());
    assert!(copied.verified && copied.source_unchanged);
}

#[test]
fn a_replaced_file_that_changes_in_the_copy_is_caught() {
    let p = profiles("replaced-changed");
    let dst = p.dst.clone();
    // the copy of Local State reads back as something else: the copy's check names it
    let mut hash = |path: &Path| {
        if path == dst.join("Local State") {
            return Ok(sha256::digest(b"something else"));
        }
        sha256::file(path)
    };
    let error = import_replacing(
        &p.src,
        &p.dst,
        Path::new("Local State"),
        &mut |_| b"x".to_vec(),
        &mut hash,
    )
    .unwrap_err();
    assert!(matches!(error, ImportError::VerificationFailed(_)), "{error}");
    assert!(error.to_string().contains("['Local State']"), "{error}");
}

#[test]
fn a_replaced_file_whose_source_changes_is_caught() {
    let p = profiles("replaced-source");
    let src = p.src.clone();
    // the source's Local State reads back as something else afterwards: it changed during the import
    let mut hash = |path: &Path| {
        if path == src.join("Local State") {
            return Ok(sha256::digest(b"changed"));
        }
        sha256::file(path)
    };
    let error = import_replacing(
        &p.src,
        &p.dst,
        Path::new("Local State"),
        &mut |_| b"x".to_vec(),
        &mut hash,
    )
    .unwrap_err();
    assert!(
        error
            .to_string()
            .starts_with("1 file(s) of the source changed during the import (for example ['Local State'])"),
        "{error}"
    );
}

#[cfg(windows)]
#[test]
fn a_replaced_file_is_found_in_any_case_on_windows() {
    let p = profiles("replaced-case");
    fs::rename(p.src.join("Local State"), p.src.join("local state")).unwrap();
    let mut with = |_: &[u8]| b"replaced".to_vec();
    import_replacing(&p.src, &p.dst, Path::new("Local State"), &mut with, &mut |path| {
        sha256::file(path)
    })
    .unwrap();
    assert_eq!(fs::read(p.dst.join("local state")).unwrap(), b"replaced");
}

#[test]
fn a_report_that_cannot_be_written_is_named_in_python_s_words() {
    let p = profiles("report-blocked");
    age(&p.src, 3600);
    let place = p.dst.parent().unwrap().join(REPORT_NAME);
    fs::create_dir_all(&place).unwrap();
    let (code, printed) = run_now(&p.src, &p.dst);
    assert_eq!(code, 0, "{printed}");
    // what Python's write_text raised: open() on a folder
    let words = if cfg!(windows) {
        "[Errno 13] Permission denied"
    } else {
        "[Errno 21] Is a directory"
    };
    let name = thoron_common::python::repr(&place.to_string_lossy());
    assert!(
        printed.starts_with(&format!(
            "import: the report could not be written beside the destination ({words}: {name})\n"
        )),
        "{printed}"
    );
}
