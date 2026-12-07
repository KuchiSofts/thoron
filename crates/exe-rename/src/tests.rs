// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The tests of `thoron-exe-rename`: the Python tool's tests, under the same names, with an in-memory registry and
//! shortcuts; and the ones for what the Rust program does itself (Python's paths, IGNORECASE and undo record).

use super::*;
use std::collections::BTreeMap;

const APP_PATHS_KEY: &str = LEGACY_APP_PATHS_KEY;

/// This crate's checkout, when [`repositories`] finds it (a git work tree); None for a copy without one (a source
/// archive), where the repository case cannot be met and `apply` would make the folder in the source tree.
fn checkout() -> Option<PathBuf> {
    let here = absolute(&Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join(".."));
    let found = repositories()
        .into_iter()
        .find(|repo| inside(&text(&here), &text(repo)));
    if found.is_none() {
        eprintln!("note: no git checkout of this crate was found, so the repository case is skipped");
    }
    found
}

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
    let mut bad_ones = vec![t.tmp.join("Google Drive").join("b"), t.tmp.join("OneDrive").join("b")];
    bad_ones.extend(checkout().map(|repo| repo.join("backup-here")));
    for bad in bad_ones {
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
    if checkout().is_some() {
        let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("src").join("backup-here");
        assert_eq!(
            apply(&p, &mut t.b, &repo).unwrap_err().to_string(),
            "the backup folder must not be inside the repository"
        );
    }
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

// --- shortcuts, the running programs and the desktop without PowerShell ------------------------------------

#[test]
fn test_shortcut_names_and_icons_read_as_wscript_shell_read_them() {
    use links::{c_atoi, icon_location, is_link_name, parse_icon_location, truncated};
    // `-Filter *.lnk` by the long name: `.lnk` at the end, in any case; never a short 8.3 name's match
    for (name, link) in [
        ("a.lnk", true),
        ("B.LNK", true),
        (".lnk", true),
        ("a.b.Lnk", true),
        ("x.lnk.txt", false),
        ("c.lnk2", false),
        ("lnk", false),
        ("a.ln\u{212a}", false),
    ] {
        assert_eq!(is_link_name(name), link, "{name}");
    }
    // IconLocation as it was set: the file before the last comma, the index read as C's atoi; as read back
    let pairs = [
        (r"C:\a.exe,0", r"C:\a.exe,0"),
        (r"C:\a.exe, 3", r"C:\a.exe,3"),
        (r"C:\a.exe", r"C:\a.exe,0"),
        (r"C:\a,b.exe,2", r"C:\a,b.exe,2"),
        (r"C:\a,b.exe", r"C:\a,0"),
        (r"C:\a.exe,-5", r"C:\a.exe,-5"),
        (r"C:\a.exe,+5", r"C:\a.exe,5"),
        (r"C:\a.exe,x", r"C:\a.exe,0"),
        (r"C:\a.exe,0x10", r"C:\a.exe,0"),
        (r"C:\a.exe,- 3", r"C:\a.exe,0"),
        (r"C:\a.exe,--4", r"C:\a.exe,0"),
        ("C:\\a.exe,\t4", r"C:\a.exe,4"),
        ("C:\\a.exe,\n5", r"C:\a.exe,5"),
        (r"C:\a.exe,1e3", r"C:\a.exe,1"),
        (r"C:\a.exe,7z", r"C:\a.exe,7"),
        (r"C:\a.exe,  12  ", r"C:\a.exe,12"),
        (r"C:\a.exe,", r"C:\a.exe,0"),
        (",0", ",0"),
        ("7", "7,0"),
        (r" C:\a.exe ,1", r" C:\a.exe ,1"),
        (r"%windir%\x.ico,1", r"%windir%\x.ico,1"),
        (r"C:\a.exe,2147483648", r"C:\a.exe,-2147483648"),
        (r"C:\a.exe,-2147483649", r"C:\a.exe,2147483647"),
        (r"C:\a.exe,4294967297", r"C:\a.exe,1"),
        (r"C:\a.exe,99999999999", r"C:\a.exe,1215752191"),
    ];
    for (set, read) in pairs {
        let (path, index) = parse_icon_location(set).unwrap();
        assert_eq!(icon_location(&path, index), read, "{set:?}");
    }
    // an empty one was refused
    assert_eq!(parse_icon_location(""), None);
    assert_eq!((c_atoi(""), c_atoi("-"), c_atoi(" +0012x")), (0, 0, 12));
    // cut to WScript.Shell's buffers, never inside a pair
    assert_eq!(truncated("abc", 2), "ab");
    assert_eq!(truncated("abc", 3), "abc");
    assert_eq!(truncated("a\u{1F600}b", 2), "a");
    assert_eq!(truncated("a\u{1F600}b", 3), "a\u{1F600}");
    assert_eq!(truncated("\u{e9}\u{e9}", 1), "\u{e9}");
}

/// A temporary folder of this test's own, removed with what it holds when the test ends.
#[cfg(windows)]
struct TempFolder(PathBuf);

#[cfg(windows)]
impl TempFolder {
    fn new(name: &str) -> TempFolder {
        let folder = std::env::temp_dir().join(format!("thoron-test-er-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(&folder).unwrap();
        TempFolder(folder)
    }
}

#[cfg(windows)]
impl Drop for TempFolder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Gives a file or folder the hidden attribute.
#[cfg(windows)]
fn hide(path: &Path) {
    use std::os::windows::ffi::OsStrExt;
    let name: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
    #[link(name = "kernel32")]
    extern "system" {
        fn SetFileAttributesW(name: *const u16, attributes: u32) -> i32;
    }
    // SAFETY: a NUL-terminated path; FILE_ATTRIBUTE_HIDDEN.
    assert_ne!(unsafe { SetFileAttributesW(name.as_ptr(), 0x2) }, 0);
}

#[cfg(windows)]
#[test]
fn test_shortcut_files_listed_as_get_childitem_listed_them() {
    let tmp = TempFolder::new("lnk-list");
    let other = TempFolder::new("lnk-other");
    let root = &tmp.0;
    for name in ["a.lnk", "B.LNK", "c.lnk2", "hidden.lnk", "x.lnk.txt"] {
        fs::write(root.join(name), b"").unwrap();
    }
    hide(&root.join("hidden.lnk"));
    for (folder, name) in [("sub", "d.lnk"), ("Hid", "e.lnk"), ("dir.lnk", "g.lnk")] {
        fs::create_dir(root.join(folder)).unwrap();
        fs::write(root.join(folder).join(name), b"").unwrap();
    }
    hide(&root.join("Hid"));
    fs::write(other.0.join("f.lnk"), b"").unwrap();
    // a junction (no rights needed) to a folder with a shortcut: never entered
    let made = std::process::Command::new("cmd")
        .args(["/d", "/c", "mklink", "/J"])
        .arg(root.join("junc"))
        .arg(&other.0)
        .output()
        .unwrap();
    assert!(made.status.success(), "{made:?}");
    let mut found = Vec::new();
    let folder = text(root);
    windows::link_files(&folder, &mut found);
    // a folder's own shortcuts in Windows' order, then its folders'; hidden ones, links and x.lnk2 left out
    let want: Vec<String> = [r"a.lnk", r"B.LNK", r"dir.lnk\g.lnk", r"sub\d.lnk"]
        .iter()
        .map(|name| format!("{folder}\\{name}"))
        .collect();
    assert_eq!(found, want);
    // a folder given with its `\` gets no second one
    let mut again = Vec::new();
    windows::link_files(&format!("{folder}\\"), &mut again);
    assert_eq!(again, want);
    // the backend reads each (these are empty files: empty shortcuts) and passes over a folder that is not there
    let mut backend = windows::WindowsBackend::new();
    let links = backend
        .shortcuts(&[folder.clone(), String::new(), format!("{folder}\\missing")])
        .unwrap();
    assert_eq!(links.iter().map(|link| link.path.clone()).collect::<Vec<_>>(), want);
    assert!(links.iter().all(|link| link.target.is_empty() && link.icon == ",0"));
}

#[cfg(windows)]
#[test]
fn test_a_shortcut_keeps_every_field_as_wscript_shell_kept_it() {
    use shell_link::{read, write, Changes, Shortcut};
    let tmp = TempFolder::new("lnk-fields");
    let path = tmp.0.join("Every field \u{5d0}\u{e9}.lnk");
    let all = Changes {
        target: Some("C:\\Old\\\u{5d0}\\thorium.exe".into()),
        arguments: Some("--profile-directory=\"Profile 1\" \u{e9}".into()),
        working_dir: Some(r"%TEMP%\x".into()),
        icon: Some(r"C:\Old\thorium.exe, 2".into()),
        description: Some("A description \u{fc}".into()),
        hotkey: Some(0x654),
        show_command: Some(7),
    };
    let want = Shortcut {
        target: "C:\\Old\\\u{5d0}\\thorium.exe".into(),
        arguments: "--profile-directory=\"Profile 1\" \u{e9}".into(),
        working_dir: r"%TEMP%\x".into(),
        icon: r"C:\Old\thorium.exe,2".into(),
        description: "A description \u{fc}".into(),
        hotkey: 0x654,
        show_command: 7,
    };
    assert_eq!(write(&path, &all).unwrap(), want);
    assert_eq!(read(&path).unwrap(), want);
    let first = fs::read(&path).unwrap();
    // the same calls write the same bytes
    let copy = tmp.0.join("copy.lnk");
    let mut renamed = want.clone();
    write(&copy, &all).unwrap();
    assert_eq!(fs::read(&copy).unwrap(), first);
    // retargeted as the program does it: target, working folder and icon; the rest kept
    let mut backend = windows::WindowsBackend::new();
    backend
        .set_shortcut(&text(&path), r"C:\Old\thoron.exe", r"C:\Old", r"C:\Old\thoron.exe,0")
        .unwrap();
    renamed.target = r"C:\Old\thoron.exe".into();
    renamed.working_dir = r"C:\Old".into();
    renamed.icon = r"C:\Old\thoron.exe,0".into();
    assert_eq!(read(&path).unwrap(), renamed);
    // no icon given: the icon is kept
    backend
        .set_shortcut(&text(&path), r"C:\Old\thorium.exe", "", "")
        .unwrap();
    let kept = read(&path).unwrap();
    assert_eq!(
        (kept.working_dir.as_str(), kept.icon.as_str()),
        ("", r"C:\Old\thoron.exe,0")
    );
    // what WScript.Shell passed on: a target and an icon's file of 259 units, arguments of 1023; a working folder
    // of 260 (a longer one no longer runs over the arguments); the shell gives back 260 of a description
    let long = tmp.0.join("long.lnk");
    let cut = write(
        &long,
        &Changes {
            target: Some(format!(r"C:\{}\thorium.exe", "t".repeat(300))),
            arguments: Some("y".repeat(3000)),
            working_dir: Some(format!(r"C:\{}", "w".repeat(300))),
            icon: Some(format!(r"C:\{}.ico,2", "i".repeat(300))),
            description: Some("d".repeat(300)),
            ..Changes::default()
        },
    )
    .unwrap();
    assert_eq!(cut.target, format!(r"C:\{}", "t".repeat(256)));
    assert_eq!(cut.arguments, "y".repeat(1023));
    assert_eq!(cut.working_dir.len(), 260);
    assert_eq!(cut.icon, format!(r"C:\{},2", "i".repeat(256)));
    assert_eq!(cut.description.len(), 260);
    let args = tmp.0.join("args.lnk");
    let only = Changes {
        arguments: Some("y".repeat(3000)),
        ..Changes::default()
    };
    assert_eq!(write(&args, &only).unwrap().arguments, "y".repeat(1023));
    // an empty icon was refused, and nothing saved
    let refused = Changes {
        icon: Some(String::new()),
        ..Changes::default()
    };
    assert!(write(&tmp.0.join("refused.lnk"), &refused).is_err());
    assert!(!tmp.0.join("refused.lnk").exists());
    // a missing, empty or broken file reads as an empty shortcut
    fs::write(tmp.0.join("broken.lnk"), (1..=100u8).collect::<Vec<_>>()).unwrap();
    fs::write(tmp.0.join("empty.lnk"), b"").unwrap();
    for name in ["missing.lnk", "empty.lnk", "broken.lnk"] {
        assert_eq!(
            read(&tmp.0.join(name)).unwrap(),
            Shortcut {
                target: String::new(),
                arguments: String::new(),
                working_dir: String::new(),
                icon: ",0".into(),
                description: String::new(),
                hotkey: 0,
                show_command: 1,
            },
            "{name}"
        );
    }
}

#[cfg(windows)]
#[test]
fn test_the_running_programs_and_the_desktop_as_powershell_read_them() {
    let mut backend = windows::WindowsBackend::new();
    let running = backend.processes().unwrap();
    let me = std::env::current_exe().unwrap();
    assert!(running.iter().any(|path| paths::norm(path) == paths::norm(&text(&me))));
    assert!(running.iter().all(|path| !path.is_empty()));
    let dirs = backend.default_shortcut_dirs().unwrap();
    assert_eq!(dirs.len(), 4);
    // the desktop's path as Windows knows it: a full path, or nothing
    assert!(dirs[0].is_empty() || Path::new(&dirs[0]).is_absolute(), "{}", dirs[0]);
    assert!(dirs[1].ends_with(r"\Microsoft\Windows\Start Menu\Programs"));
    assert!(dirs[2].ends_with(r"\Microsoft\Internet Explorer\Quick Launch"));
    // the taskbar pins: hidden, so the walk of Quick Launch does not enter it
    assert!(dirs[3].ends_with(r"\Microsoft\Internet Explorer\Quick Launch\User Pinned"));
}
