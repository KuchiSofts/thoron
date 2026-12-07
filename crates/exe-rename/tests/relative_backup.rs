// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! A backup folder given as a relative path: `apply` run from one folder, `restore` from another with the full path
//! (the review of 2026-12-03). A test process of its own, as it changes the current folder; nothing here touches the
//! registry or a shortcut (an in-memory backend stands for them).

use std::fs;
use std::path::{Path, PathBuf};

use thoron_common::pyjson;
use thoron_exe_rename::{
    apply, restore, Action, AppPaths, Backend, Failure, Link, Plan, RegValue, Row, Values, PLAN_FILE,
};

/// A backend that holds nothing and changes nothing: the plan here moves files only.
struct Nothing;

impl Backend for Nothing {
    fn processes(&mut self) -> Result<Vec<String>, Failure> {
        Ok(Vec::new())
    }
    fn read_values(&mut self, _: &[&str]) -> Result<Vec<Row>, Failure> {
        Ok(Vec::new())
    }
    fn read_key(&mut self, _: &str) -> Result<Option<Values>, Failure> {
        Ok(None)
    }
    fn set_value(&mut self, _: &str, _: &str, _: &RegValue, _: u32) -> Result<(), Failure> {
        unreachable!("the plan changes no value")
    }
    fn write_key(&mut self, _: &str, _: &Values) -> Result<(), Failure> {
        unreachable!("the plan keeps App Paths")
    }
    fn delete_key(&mut self, _: &str) -> Result<(), Failure> {
        unreachable!("the plan keeps App Paths")
    }
    fn shortcuts(&mut self, _: &[String]) -> Result<Vec<Link>, Failure> {
        Ok(Vec::new())
    }
    fn set_shortcut(&mut self, _: &str, _: &str, _: &str, _: &str) -> Result<(), Failure> {
        unreachable!("the plan retargets no shortcut")
    }
}

struct Temp(PathBuf);

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::env::set_current_dir(std::env::temp_dir());
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn moved_to(backup: &Path) -> Vec<String> {
    let record = pyjson::loads(&fs::read_to_string(backup.join(PLAN_FILE)).unwrap()).unwrap();
    record
        .get("moved")
        .and_then(|moved| moved.as_list())
        .unwrap()
        .iter()
        .map(|m| m.get("to").unwrap().as_text().unwrap().to_string_lossy())
        .collect()
}

#[test]
fn a_relative_backup_folder_is_restored_from_anywhere() {
    let root = std::env::temp_dir().join(format!("thoron-er-relative-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    let tmp = Temp(thoron_common::paths::resolve(&{
        fs::create_dir_all(&root).unwrap();
        root
    }));
    let (a, b) = (tmp.0.join("A"), tmp.0.join("B"));
    let app = tmp.0.join("Thoron").join("Application");
    fs::create_dir_all(app.join("1.0")).unwrap();
    fs::create_dir_all(&a).unwrap();
    fs::create_dir_all(&b).unwrap();
    for file in ["thorium.exe", "thor_ver", "1.0/thorium.ico"] {
        fs::write(app.join(file), file).unwrap();
    }
    let files: Vec<String> = ["thorium.exe", "thor_ver", "1.0/thorium.ico"]
        .iter()
        .map(|file| app.join(file).display().to_string())
        .collect();
    let plan = Plan {
        app_dir: app.display().to_string(),
        shortcuts: Vec::new(),
        values: Vec::new(),
        app_paths: AppPaths {
            action: Action::Keep,
            old: None,
            new: None,
        },
        files: files.clone(),
    };
    // apply from A, the backup folder given relative to it
    std::env::set_current_dir(&a).unwrap();
    apply(&plan, &mut Nothing, Path::new("bk")).unwrap();
    let backup = a.join("bk");
    for (to, i) in moved_to(&backup).iter().zip(0..) {
        // written in full: the record names where the file is from any folder
        assert!(Path::new(to).is_absolute(), "{to}");
        assert!(Path::new(to).starts_with(&backup), "{to}");
        assert!(Path::new(to).is_file(), "{to} ({i})");
    }
    assert!(files.iter().all(|file| !Path::new(file).exists()));
    // restore from B with the backup folder's full path: every file is back
    std::env::set_current_dir(&b).unwrap();
    restore(&backup, &mut Nothing).unwrap();
    for file in &files {
        assert!(Path::new(file).is_file(), "{file}");
    }

    // a record an earlier apply wrote with the relative path, as the Python tool wrote it: found all the same
    std::env::set_current_dir(&a).unwrap();
    fs::remove_dir_all(&backup).unwrap();
    apply(&plan, &mut Nothing, Path::new("bk")).unwrap();
    let record = fs::read_to_string(backup.join(PLAN_FILE)).unwrap();
    let full = backup.join("files").display().to_string();
    let relative = Path::new("bk").join("files").display().to_string();
    let escaped = |text: &str| text.replace('\\', "\\\\");
    fs::write(
        backup.join(PLAN_FILE),
        record.replace(&escaped(&full), &escaped(&relative)),
    )
    .unwrap();
    assert!(moved_to(&backup).iter().all(|to| Path::new(to).is_relative()));
    std::env::set_current_dir(&b).unwrap();
    restore(&backup, &mut Nothing).unwrap();
    for file in &files {
        assert!(Path::new(file).is_file(), "{file}");
    }
}
