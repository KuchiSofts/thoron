// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The tests of tools/migrate/tests/test_exe_rename.py, under the same names, with an in-memory registry and
//! shortcuts; and the ones for what the Rust program does itself (Python's paths, IGNORECASE and undo record).

use super::*;
use std::collections::BTreeMap;

const APP_PATHS_KEY: &str = LEGACY_APP_PATHS_KEY;

/// In-memory registry and shortcuts, the same interface as the real Windows backend.
#[derive(Default)]
struct FakeBackend {
    /// key -> its values, in the order they were made (a Python dict)
    keys: Vec<(String, Values)>,
    /// path -> target, arguments, working folder, icon
    links: Vec<Link>,
    running: Vec<String>,
}

impl FakeBackend {
    fn key(&self, key: &str) -> Option<&Values> {
        self.keys.iter().find(|(k, _)| k == key).map(|(_, values)| values)
    }

    fn value(&self, key: &str, name: &str) -> Option<(RegValue, u32)> {
        self.key(key)?
            .iter()
            .find(|(n, ..)| n == name)
            .map(|(_, value, kind)| (value.clone(), *kind))
    }

    fn link(&self, path: &Path) -> &Link {
        self.links.iter().find(|link| link.path == text(path)).unwrap()
    }

    /// The registry as a Python dict compares: without regard to order.
    fn snapshot(&self) -> BTreeMap<String, BTreeMap<String, (RegValue, u32)>> {
        self.keys
            .iter()
            .map(|(key, values)| {
                let values = values.iter().map(|(n, v, k)| (n.clone(), (v.clone(), *k))).collect();
                (key.clone(), values)
            })
            .collect()
    }
}

fn put(values: &mut Values, name: &str, value: RegValue, kind: u32) {
    match values.iter_mut().find(|(n, ..)| n == name) {
        Some(slot) => *slot = (name.to_string(), value, kind),
        None => values.push((name.to_string(), value, kind)),
    }
}

impl Backend for FakeBackend {
    fn processes(&mut self) -> Result<Vec<String>, Failure> {
        Ok(self.running.clone())
    }

    fn read_values(&mut self, roots: &[&str]) -> Result<Vec<Row>, Failure> {
        let mut out = Vec::new();
        for (key, values) in &self.keys {
            let lower = key.to_lowercase();
            if roots.iter().any(|root| {
                let root = root.to_lowercase();
                lower == root || lower.starts_with(&format!("{root}\\"))
            }) {
                out.extend(values.iter().map(|(name, value, kind)| Row {
                    key: key.clone(),
                    name: name.clone(),
                    value: value.clone(),
                    kind: *kind,
                }));
            }
        }
        Ok(out)
    }

    fn read_key(&mut self, key: &str) -> Result<Option<Values>, Failure> {
        Ok(self.key(key).cloned())
    }

    fn set_value(&mut self, key: &str, name: &str, value: &RegValue, kind: u32) -> Result<(), Failure> {
        if self.key(key).is_none() {
            self.keys.push((key.to_string(), Values::new()));
        }
        let (_, values) = self.keys.iter_mut().find(|(k, _)| k == key).unwrap();
        put(values, name, value.clone(), kind);
        Ok(())
    }

    fn write_key(&mut self, key: &str, values: &Values) -> Result<(), Failure> {
        match self.keys.iter_mut().find(|(k, _)| k == key) {
            Some(slot) => slot.1 = values.clone(),
            None => self.keys.push((key.to_string(), values.clone())),
        }
        Ok(())
    }

    fn delete_key(&mut self, key: &str) -> Result<(), Failure> {
        self.keys.retain(|(k, _)| k != key);
        Ok(())
    }

    fn shortcuts(&mut self, dirs: &[String]) -> Result<Vec<Link>, Failure> {
        Ok(self
            .links
            .iter()
            .filter(|link| {
                dirs.iter().any(|dir| {
                    paths::pure_path(&link.path)
                        .to_lowercase()
                        .starts_with(&paths::pure_path(dir).to_lowercase())
                })
            })
            .cloned()
            .collect())
    }

    fn set_shortcut(&mut self, path: &str, target: &str, working_dir: &str, icon: &str) -> Result<(), Failure> {
        let link = self
            .links
            .iter_mut()
            .find(|link| link.path == path)
            .ok_or_else(|| failed("KeyError"))?;
        link.target = target.into();
        link.working_dir = working_dir.into();
        link.icon = icon.into();
        Ok(())
    }
}

struct Setup {
    tmp: PathBuf,
    thoron: PathBuf,
    thorium: PathBuf,
    old: String,
    new: String,
    links_dir: PathBuf,
    b: FakeBackend,
    backup: PathBuf,
}

impl Drop for Setup {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.tmp);
    }
}

fn s(value: &str) -> RegValue {
    RegValue::text(value)
}

fn link(path: &Path, target: &str, arguments: &str, working_dir: &str, icon: &str) -> Link {
    Link {
        path: text(path),
        target: target.into(),
        arguments: arguments.into(),
        working_dir: working_dir.into(),
        icon: icon.into(),
    }
}

impl Setup {
    fn new(name: &str) -> Setup {
        let tmp = std::env::temp_dir().join(format!("thoron-test-er-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        let thoron = tmp.join("Local").join("Thoron").join("Application");
        let thorium = tmp.join("Local").join("Thorium").join("Application");
        for dir in [thoron.join("156.0.8078.28"), thorium.clone()] {
            fs::create_dir_all(dir).unwrap();
        }
        for name in [
            "thorium.exe",
            "thoron.exe",
            "thor_ver",
            "156.0.8078.28/thorium.ico",
            "156.0.8078.28/thorium.svg",
            "156.0.8078.28/thorium_shell.ico",
            "156.0.8078.28/chrome.dll",
        ] {
            let path = name.split('/').fold(thoron.clone(), |path, part| path.join(part));
            fs::write(path, format!("x{name}")).unwrap();
        }
        fs::write(thorium.join("thorium.exe"), "thorium itself").unwrap();
        let old = text(&thoron.join("thorium.exe"));
        let new = text(&thoron.join("thoron.exe"));
        let links_dir = tmp.join("Pins");
        let thorium_exe = text(&thorium.join("thorium.exe"));
        let thoron_dir = text(&thoron);
        let b = FakeBackend {
            keys: vec![
                (
                    APP_PATHS_KEY.into(),
                    vec![(String::new(), s(&old), 1), ("Path".into(), s(&thoron_dir), 1)],
                ),
                (
                    format!("{APP_PATHS}\\thoron.exe"),
                    vec![(String::new(), s(&new), 1), ("Path".into(), s(&thoron_dir), 1)],
                ),
                (
                    r"Software\Classes\ThoronHTM.X\shell\open\command".into(),
                    vec![(String::new(), s(&format!("\"{old}\" --single-argument %1")), 1)],
                ),
                (
                    r"Software\Classes\ThoronHTM.X\DefaultIcon".into(),
                    vec![(String::new(), s(&format!("{},0", old.to_uppercase())), 1)],
                ),
                (
                    r"Software\Classes\ThoriumHTM\shell\open\command".into(),
                    vec![(String::new(), s(&format!("\"{thorium_exe}\" %1")), 1)],
                ),
                (
                    r"Software\Classes\Other".into(),
                    vec![(String::new(), s("unrelated"), 1)],
                ),
            ],
            links: vec![
                link(
                    &links_dir.join("TaskBar").join("Thoron.lnk"),
                    &old,
                    "",
                    &thoron_dir,
                    &format!("{old},0"),
                ),
                link(
                    &links_dir.join("TaskBar").join("Thorium.lnk"),
                    &thorium_exe,
                    "",
                    &text(&thorium),
                    "",
                ),
                link(
                    &links_dir.join("Work.lnk"),
                    &old,
                    "--profile-directory=\"Profile 1\"",
                    "",
                    "",
                ),
            ],
            running: Vec::new(),
        };
        let backup = tmp.join("Backups").join("exe-rename");
        Setup {
            tmp,
            thoron,
            thorium,
            old,
            new,
            links_dir,
            b,
            backup,
        }
    }

    fn plan(&mut self) -> Result<Plan, Failure> {
        let dirs = [text(&self.links_dir)];
        plan(&self.thoron, &self.thorium, &mut self.b, &dirs)
    }

    fn files(&self) -> BTreeMap<PathBuf, Vec<u8>> {
        let mut found = BTreeMap::new();
        let mut stack = vec![self.tmp.clone()];
        while let Some(folder) = stack.pop() {
            for entry in fs::read_dir(&folder).unwrap().flatten() {
                let path = entry.path();
                if path.is_dir() {
                    stack.push(path);
                } else if !path.starts_with(&self.backup) {
                    found.insert(path.clone(), fs::read(&path).unwrap());
                }
            }
        }
        found
    }
}

fn file_name(path: &str) -> String {
    name_of(Path::new(path))
}

#[test]
fn test_plan_lists_every_change_and_nothing_of_thorium() {
    let mut t = Setup::new("lists");
    let p = t.plan().unwrap();
    let mut names: Vec<String> = p.shortcuts.iter().map(|s| file_name(&s.path)).collect();
    names.sort();
    assert_eq!(names, ["Thoron.lnk", "Work.lnk"]);
    assert!(p.shortcuts.iter().all(|s| s.new.target == t.new));
    let mut keys: Vec<&str> = p.values.iter().map(|v| v.key.as_str()).collect();
    keys.sort();
    assert_eq!(
        keys,
        [
            r"Software\Classes\ThoronHTM.X\DefaultIcon",
            r"Software\Classes\ThoronHTM.X\shell\open\command"
        ]
    );
    assert_eq!(p.app_paths.action, Action::Restore);
    assert_eq!(
        p.app_paths.new.as_ref().unwrap()[0].1,
        s(&text(&t.thorium.join("thorium.exe")))
    );
    let mut names: Vec<String> = p.files.iter().map(|f| file_name(f)).collect();
    names.sort();
    assert_eq!(
        names,
        [
            "thor_ver",
            "thorium.exe",
            "thorium.ico",
            "thorium.svg",
            "thorium_shell.ico"
        ]
    );
    assert!(!p
        .files
        .iter()
        .any(|f| Path::new(f).components().any(|part| part.as_os_str() == "Thorium")));
}

#[test]
fn test_value_rewrite_keeps_arguments_and_is_case_insensitive() {
    let mut t = Setup::new("rewrite");
    let p = t.plan().unwrap();
    let by_key = |key: &str| narrow(&p.values.iter().find(|v| v.key == key).unwrap().new);
    assert_eq!(
        by_key(r"Software\Classes\ThoronHTM.X\shell\open\command"),
        format!("\"{}\" --single-argument %1", t.new)
    );
    assert_eq!(
        by_key(r"Software\Classes\ThoronHTM.X\DefaultIcon"),
        format!("{},0", t.new)
    );
}

#[test]
fn test_apply_then_restore_is_exact() {
    let mut t = Setup::new("exact");
    let keys_before = t.b.snapshot();
    let links_before = t.b.links.clone();
    let files_before = t.files();
    let p = t.plan().unwrap();
    apply(&p, &mut t.b, &t.backup).unwrap();
    let thorium_exe = text(&t.thorium.join("thorium.exe"));
    assert_eq!(t.b.value(APP_PATHS_KEY, "").unwrap().0, s(&thorium_exe));
    assert_eq!(t.b.value(APP_PATHS_KEY, "Path").unwrap().0, s(&text(&t.thorium)));
    assert_eq!(t.b.link(&t.links_dir.join("Work.lnk")).target, t.new);
    assert_eq!(
        t.b.link(&t.links_dir.join("Work.lnk")).arguments,
        "--profile-directory=\"Profile 1\""
    );
    assert!(!t.thoron.join("thorium.exe").exists());
    assert!(t.thorium.join("thorium.exe").exists()); // Thorium untouched
    assert!(t.thoron.join("thoron.exe").exists());
    assert_eq!(
        t.b.key(r"Software\Classes\ThoriumHTM\shell\open\command").unwrap(),
        &vec![(String::new(), s(&format!("\"{thorium_exe}\" %1")), 1)]
    );
    restore(&t.backup, &mut t.b).unwrap();
    assert_eq!(t.b.snapshot(), keys_before);
    assert_eq!(t.b.links, links_before);
    assert_eq!(t.files(), files_before);
}

#[test]
fn test_app_paths_removed_when_thorium_is_not_installed() {
    let mut t = Setup::new("removed");
    fs::remove_file(t.thorium.join("thorium.exe")).unwrap();
    let p = t.plan().unwrap();
    assert_eq!(p.app_paths.action, Action::Delete);
    apply(&p, &mut t.b, &t.backup).unwrap();
    assert!(t.b.key(APP_PATHS_KEY).is_none());
    restore(&t.backup, &mut t.b).unwrap();
    assert_eq!(t.b.value(APP_PATHS_KEY, "").unwrap().0, s(&t.old));
}

#[test]
fn test_app_paths_that_already_belong_to_thorium_are_kept() {
    let mut t = Setup::new("kept");
    let values = vec![
        (String::new(), s(&text(&t.thorium.join("thorium.exe"))), 1),
        ("Path".into(), s(&text(&t.thorium)), 1),
    ];
    t.b.write_key(APP_PATHS_KEY, &values).unwrap();
    assert_eq!(t.plan().unwrap().app_paths.action, Action::Keep);
}

#[cfg(windows)]
#[test]
fn test_refused_while_thoron_runs() {
    let mut t = Setup::new("runs");
    t.b.running = vec![t.old.to_uppercase()];
    assert!(matches!(t.plan(), Err(Failure::Refused(why)) if why.contains("running")));
    t.b.running = vec![text(&t.thorium.join("thorium.exe"))]; // Thorium may run
    t.plan().unwrap();
}

#[test]
fn test_refused_before_the_new_build_is_installed() {
    let mut t = Setup::new("before");
    fs::remove_file(t.thoron.join("thoron.exe")).unwrap();
    assert!(matches!(t.plan(), Err(Failure::Refused(why)) if why.contains("thoron.exe")));
}

#[test]
fn test_refused_for_a_folder_that_is_not_thorons() {
    let mut t = Setup::new("notthorons");
    let dirs = [text(&t.links_dir)];
    assert!(matches!(
        plan(&t.thorium, &t.thorium, &mut t.b, &dirs),
        Err(Failure::Refused(_))
    ));
}

#[test]
fn test_backup_must_be_new_and_not_in_a_cloud_or_repo_folder() {
    let mut t = Setup::new("backup");
    let p = t.plan().unwrap();
    fs::create_dir_all(&t.backup).unwrap();
    assert!(matches!(apply(&p, &mut t.b, &t.backup), Err(Failure::Refused(_))));
    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("..");
    for bad in [
        t.tmp.join("Google Drive").join("b"),
        t.tmp.join("OneDrive").join("b"),
        repo.join("backup-here"),
    ] {
        assert!(
            matches!(apply(&p, &mut t.b, &bad), Err(Failure::Refused(_))),
            "{}",
            bad.display()
        );
        assert!(!bad.exists());
    }
    assert!(t.thoron.join("thorium.exe").exists()); // nothing changed
}

#[test]
fn test_second_run_finds_nothing_to_do() {
    let mut t = Setup::new("second");
    let p = t.plan().unwrap();
    apply(&p, &mut t.b, &t.backup).unwrap();
    let p = t.plan().unwrap();
    assert!(p.shortcuts.is_empty() && p.values.is_empty() && p.files.is_empty());
    assert_eq!(p.app_paths.action, Action::Keep);
}

#[cfg(windows)]
#[test]
fn test_read_and_retarget_a_real_shortcut() {
    let tmp = std::env::temp_dir().join(format!("thoron-test-er-lnk-{}", std::process::id()));
    let _ = fs::remove_dir_all(&tmp);
    fs::create_dir_all(&tmp).unwrap();
    let link = text(&tmp.join("Test.lnk"));
    let mut backend = windows::WindowsBackend::new();
    let result = (|| -> Result<(), Failure> {
        backend.create_shortcut_for_test(&link, r"C:\Old\thorium.exe", "--x \"a b\"", r"C:\Old")?;
        let found = backend.shortcuts(&[text(&tmp)])?;
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].target.to_lowercase(), r"c:\old\thorium.exe");
        assert_eq!(found[0].arguments, "--x \"a b\"");
        backend.set_shortcut(&link, r"C:\Old\thoron.exe", r"C:\Old", r"C:\Old\thoron.exe,0")?;
        let again = backend.shortcuts(&[text(&tmp)])?.remove(0);
        assert_eq!(again.target.to_lowercase(), r"c:\old\thoron.exe");
        assert_eq!(again.arguments, "--x \"a b\"");
        Ok(())
    })();
    let _ = fs::remove_dir_all(&tmp);
    result.unwrap();
}

// --- what the Rust program does itself ---------------------------------------------------------------------

#[test]
fn test_the_summary_and_the_refusals_in_the_python_tools_words() {
    let mut t = Setup::new("words");
    let p = t.plan().unwrap();
    let thoron = text(&t.thoron);
    let version = t.thoron.join("156.0.8078.28");
    let mut lines = vec![
        format!("Thoron folder: {thoron}"),
        "Shortcuts to retarget: 2".to_string(),
    ];
    lines.extend(p.shortcuts.iter().map(|s| format!("  {}", s.path)));
    lines.push("Registry values to update: 2".into());
    lines.extend(p.values.iter().map(|v| format!("  HKCU\\{} [(default)]", v.key)));
    lines.push("App Paths\\thorium.exe: restore".into());
    lines.push("Leftover files to move into the backup: 5".into());
    lines.extend(
        [
            t.thoron.join("thorium.exe"),
            t.thoron.join("thor_ver"),
            version.join("thorium.ico"),
            version.join("thorium.svg"),
            version.join("thorium_shell.ico"),
        ]
        .iter()
        .map(|f| format!("  {}", f.display())),
    );
    assert_eq!(summary(&p), lines.join("\n"));
    let dirs = [text(&t.links_dir)];
    assert_eq!(
        plan(&t.thorium, &t.thorium, &mut t.b, &dirs).unwrap_err().to_string(),
        format!(
            "{} is not a Thoron program folder (...\\Thoron\\Application)",
            t.thorium.display()
        )
    );
    let inner = t.thoron.parent().unwrap().join("Thorium").join("Application");
    assert_eq!(
        plan(&t.thoron, &inner, &mut t.b, &dirs).unwrap_err().to_string(),
        "the Thoron and Thorium folders overlap"
    );
    t.b.running = vec![
        text(&t.thoron.join("thoron.exe")),
        text(&t.thoron.join("a.exe")),
        text(&t.thoron.join("a.exe")),
    ];
    assert_eq!(
        t.plan().unwrap_err().to_string(),
        format!(
            "Thoron is running; close it completely first: {}, {}",
            t.thoron.join("a.exe").display(),
            t.thoron.join("thoron.exe").display()
        )
    );
    t.b.running.clear();
    fs::remove_file(t.thoron.join("thoron.exe")).unwrap();
    assert_eq!(
        t.plan().unwrap_err().to_string(),
        format!("{} is missing: install the build with thoron.exe first", t.new)
    );
    fs::create_dir_all(&t.backup).unwrap();
    assert_eq!(
        apply(&p, &mut t.b, &t.backup).unwrap_err().to_string(),
        format!("backup folder {} already exists; use a new one", t.backup.display())
    );
    assert_eq!(
        apply(&p, &mut t.b, &t.tmp.join("Dropbox").join("b"))
            .unwrap_err()
            .to_string(),
        "the backup folder must be on a local drive that is not cloud-synced"
    );
    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("src").join("backup-here");
    assert_eq!(
        apply(&p, &mut t.b, &repo).unwrap_err().to_string(),
        "the backup folder must not be inside the repository"
    );
}

#[test]
fn test_the_undo_record_is_written_as_python_writes_it() {
    let u = |text: &str| text.replace("<u>", "\\u");
    let old = "C:\\Users\\\u{dc}ser\\Thoron\\Application\\thorium.exe"; // privacy-check: allow
    let new = "C:\\Users\\\u{dc}ser\\Thoron\\Application\\thoron.exe"; // privacy-check: allow
    let state = |target: &str| LinkState {
        target: target.into(),
        working_dir: String::new(),
        icon: ",0".into(),
    };
    let plan = Plan {
        app_dir: r"C:\T\Thoron\Application".into(),
        shortcuts: vec![Retarget {
            path: r"C:\P\W.lnk".into(),
            old: state(old),
            new: state(new),
        }],
        values: vec![ValueChange {
            key: r"Software\Classes\X".into(),
            name: String::new(),
            kind: 1,
            old: wide(&format!("\u{e9}{old}")),
            new: wide(&format!("\u{e9}{new}")),
        }],
        app_paths: AppPaths {
            action: Action::Restore,
            old: Some(vec![
                (String::new(), s(old), 1),
                ("Path".into(), s(r"C:\T"), 1),
                ("N".into(), RegValue::Int(5), 4),
                ("M".into(), RegValue::Multi(vec![wide("a"), wide("b")]), 7),
                ("Z".into(), RegValue::None, 3),
            ]),
            new: Some(vec![(String::new(), s(r"C:\Thorium\thorium.exe"), 1)]),
        },
        files: vec![r"C:\T\thor_ver".into()],
    };
    let moved = [Moved {
        from: r"C:\T\thor_ver".into(),
        to: r"B\files\0_thor_ver".into(),
    }];
    let expected = u(r#"{
 "app_dir": "C:\\T\\Thoron\\Application",
 "shortcuts": [
  {
   "path": "C:\\P\\W.lnk",
   "old": {
    "target": "C:\\Users\\<u>00dcser\\Thoron\\Application\\thorium.exe",
    "working_dir": "",
    "icon": ",0"
   },
   "new": {
    "target": "C:\\Users\\<u>00dcser\\Thoron\\Application\\thoron.exe",
    "working_dir": "",
    "icon": ",0"
   }
  }
 ],
 "values": [
  {
   "key": "Software\\Classes\\X",
   "name": "",
   "kind": 1,
   "old": "<u>00e9C:\\Users\\<u>00dcser\\Thoron\\Application\\thorium.exe",
   "new": "<u>00e9C:\\Users\\<u>00dcser\\Thoron\\Application\\thoron.exe"
  }
 ],
 "app_paths": {
  "action": "restore",
  "old": {
   "": [
    "C:\\Users\\<u>00dcser\\Thoron\\Application\\thorium.exe",
    1
   ],
   "Path": [
    "C:\\T",
    1
   ],
   "N": [
    5,
    4
   ],
   "M": [
    [
     "a",
     "b"
    ],
    7
   ],
   "Z": [
    null,
    3
   ]
  },
  "new": {
   "": [
    "C:\\Thorium\\thorium.exe",
    1
   ]
  }
 },
 "files": [
  "C:\\T\\thor_ver"
 ],
 "moved": [
  {
   "from": "C:\\T\\thor_ver",
   "to": "B\\files\\0_thor_ver"
  }
 ]
}"#);
    assert_eq!(plan_json(&plan, &moved).unwrap(), expected);
    // a binary value cannot go into the record: Python's json refused it too
    let mut binary = plan.clone();
    binary.app_paths.old = Some(vec![("B".into(), RegValue::Bytes(vec![1]), 3)]);
    assert_eq!(
        plan_json(&binary, &moved).unwrap_err().to_string(),
        "Object of type bytes is not JSON serializable"
    );
}

#[test]
fn test_values_rewritten_as_python_re_rewrites_them() {
    let old = "C:\\Users\\\u{dc}ser\\Thoron\\Application\\thorium.exe"; // privacy-check: allow
    let new = "C:\\Users\\\u{dc}ser\\Thoron\\Application\\thoron.exe"; // privacy-check: allow
    for (value, rewritten) in [
        (format!("\"{old}\" %1"), format!("\"{new}\" %1")),
        (format!("{},0", old.to_uppercase()), format!("{new},0")),
        (format!("{};{old}", old.to_lowercase()), format!("{new};{new}")),
        (format!("x{}", old.replace('s', "\u{17f}")), format!("x{new}")),
        (old.replace('i', "\u{131}"), new.to_string()),
        ("none here".into(), "none here".into()),
    ] {
        assert_eq!(narrow(&replace_path(&wide(&value), old, new)), rewritten, "{value}");
    }
    // a lone surrogate around it stays as it was
    let lone = [&[0xD800u16][..], &wide(old), &[0xDC00]].concat();
    assert_eq!(
        replace_path(&lone, old, new),
        [&[0xD800u16][..], &wide(new), &[0xDC00]].concat()
    );
}

#[cfg(windows)]
#[test]
fn test_paths_compared_as_python_compares_them() {
    for (path, normpath, norm) in [
        ("C:/Users/a/../b/./c//d/", r"C:\Users\b\c\d", r"c:\users\b\c\d"), // privacy-check: allow
        (
            "  \"C:\\X\\thorium.exe\" ",
            "  \"C:\\X\\thorium.exe\" ",
            r"c:\x\thorium.exe",
        ),
        ("", ".", "."),
        (".", ".", "."),
        ("a/b/../../..", "..", ".."),
        (r"\\server\share\x\..\y", r"\\server\share\y", r"\\server\share\y"),
        ("C:", "C:", "c:"),
        ("C:..", "C:..", "c:.."),
        (r"C:\..\a", r"C:\a", r"c:\a"),
        (r"Software\Classes\X", r"Software\Classes\X", r"software\classes\x"),
        (
            "C:\\\u{c9}T\u{c9}\\\u{130}x",
            "C:\\\u{c9}T\u{c9}\\\u{130}x",
            "c:\\\u{e9}t\u{e9}\\\u{130}x",
        ),
        (r"\\?\C:\a\..", r"\\?\C:\", r"\\?\c:\"),
        ("\u{1c}C:\\a\u{a0}", "\u{1c}C:\\a\u{a0}", r"c:\a"),
    ] {
        assert_eq!(paths::normpath(path), normpath, "{path:?}");
        assert_eq!(paths::norm(path), norm, "{path:?}");
    }
    for (path, text) in [
        ("C:/x/y/", r"C:\x\y"),
        ("C:", "C:"),
        ("C:x", "C:x"),
        ("//server/share", r"\\server\share\"),
        ("//server/share/a", r"\\server\share\a"),
        ("a/./b", r"a\b"),
        ("", "."),
        (".", "."),
        ("//?/C:/x", r"\\?\C:\x"),
        (r"c:/a\\b", r"c:\a\b"),
        ("x/c:y", r"x\c:y"),
        ("/", "\\"),
    ] {
        assert_eq!(paths::pure_path(path), text, "{path:?}");
    }
    assert!(paths::inside(r"C:\A\B\c.exe", r"c:\a\b\"));
    assert!(paths::inside(r"c:\a\b", r"C:\A\B"));
    assert!(!paths::inside(r"C:\A\BC", r"C:\A\B"));
}
