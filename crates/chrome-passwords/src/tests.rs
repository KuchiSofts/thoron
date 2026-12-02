// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! Guided import of Chrome's passwords (ROADMAP P3.17): the file is checked, then overwritten and deleted.

use super::*;
use std::cell::RefCell;
use std::sync::atomic::{AtomicUsize, Ordering};

const CSV: &str = "name,url,username,password,note\r\n\
                   bank.example,https://bank.example/login,someone@example.com,s3cret-pass-value,\r\n\
                   mail.example,https://mail.example/,me@example.org,another-secret,\r\n";
const OTHER: &str = "date,payee,amount\r\n2026-01-01,shop,12.00\r\n";

/// A folder of its own in the system's temporary folder, removed afterwards; it stands for the person's own folders.
struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Self {
        static COUNT: AtomicUsize = AtomicUsize::new(0);
        let name = format!(
            "thoron-cp-{}-{}",
            std::process::id(),
            COUNT.fetch_add(1, Ordering::SeqCst)
        );
        let root = std::env::temp_dir().join(name);
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        Scratch(resolve(&root))
    }

    fn write(&self, rel: &str, text: &str) -> PathBuf {
        let path = self.0.join(rel);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, text).unwrap();
        path
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// The guide with stand-ins: `answers` in turn, what it says, the browsers it starts.
struct Run {
    said: Vec<String>,
    opened: Vec<PathBuf>,
    code: Result<i32, Ended>,
}

fn guide(
    s: &Scratch,
    chrome: &Path,
    thoron: &Path,
    answers: Vec<Answer>,
    open_fails: Option<usize>,
    wipe_one: &mut dyn FnMut(&Path) -> io::Result<bool>,
) -> Run {
    let answers = RefCell::new(answers.into_iter());
    let said = RefCell::new(Vec::new());
    let opened = RefCell::new(Vec::new());
    let mut ask = |_: &str| answers.borrow_mut().next().expect("asked more than the test answers");
    let mut say = |text: &str| said.borrow_mut().push(text.to_string());
    let mut open = |program: &Path| {
        opened.borrow_mut().push(program.to_path_buf());
        if Some(opened.borrow().len()) == open_fails {
            Err(io::Error::new(io::ErrorKind::NotFound, "thoron.exe"))
        } else {
            Ok(())
        }
    };
    let code = Guide {
        home: s.0.clone(),
        ask: &mut ask,
        say: &mut say,
        open: &mut open,
        wipe_one,
    }
    .run(chrome, thoron);
    Run {
        said: said.into_inner(),
        opened: opened.into_inner(),
        code,
    }
}

fn programs(s: &Scratch) -> (PathBuf, PathBuf) {
    (
        s.write("Programs/chrome.exe", "MZ"),
        s.write("Programs/thoron.exe", "MZ"),
    )
}

fn line(path: &Path) -> Answer {
    Answer::Line(format!("{}\n", path.display()))
}

fn enter() -> Answer {
    Answer::Line("\n".into())
}

#[test]
fn chrome_s_file_is_counted_without_reading_values() {
    let s = Scratch::new();
    assert_eq!(check_file(&s.write("Downloads/Chrome Passwords.csv", CSV), &s.0), Ok(2));
}

#[test]
fn another_file_is_refused() {
    let s = Scratch::new();
    for text in ["a,b,c\r\n1,2,3\r\n", "name,url,username,password\r\n", ""] {
        assert!(check_file(&s.write("Downloads/x.csv", text), &s.0).is_err(), "{text:?}");
    }
    assert!(check_file(&s.0.join("none.csv"), &s.0).is_err());
}

#[test]
fn a_synced_folder_is_refused() {
    let s = Scratch::new();
    for folder in [
        "OneDrive",
        "OneDrive - Company",
        "Google Drive/My Drive",
        "Dropbox",
        "iCloud Drive",
    ] {
        let error = check_file(&s.write(&format!("{folder}/Chrome Passwords.csv"), CSV), &s.0).unwrap_err();
        assert!(error.0.contains("cloud"), "{folder}: {error}");
    }
    assert_eq!(synced_folder(&s.0.join("Downloads").join("x.csv")), None);
}

#[test]
fn more_synced_folders_are_refused() {
    let s = Scratch::new();
    for folder in ["iCloudDrive", "Proton Drive", "Proton Drive/someone", "Nextcloud"] {
        let error = check_file(&s.write(&format!("{folder}/Chrome Passwords.csv"), CSV), &s.0).unwrap_err();
        assert!(error.0.contains("cloud"), "{folder}: {error}");
    }
}

#[test]
fn a_file_outside_the_person_s_own_folders_is_refused() {
    let s = Scratch::new();
    let path = s.write("Public/Chrome Passwords.csv", CSV);
    let home = s.0.join("Users").join("someone");
    fs::create_dir_all(&home).unwrap();
    let error = check_file(&path, &home).unwrap_err();
    assert!(error.0.contains("own folders"));
    // it names where to move it: the person's own folders, not Downloads (which may be on another drive)
    assert!(
        error.0.contains(&format!("into a folder under {}", home.display())),
        "{error}"
    );
    assert!(error.0.contains("such as Documents"));
    assert!(!error.0.contains("Downloads"));
    let inside = s.write("Users/someone/Downloads/Chrome Passwords.csv", CSV);
    assert_eq!(check_file(&inside, &home), Ok(2));
    assert!(path.is_file()); // a refused file is left as it is
}

#[test]
fn the_file_is_overwritten_before_it_is_deleted() {
    let s = Scratch::new();
    let path = s.write("Downloads/Chrome Passwords.csv", CSV);
    let mut size_at_delete = None;
    let gone = wipe_with(&path, 1, &mut |stage, p| {
        if stage == WipeStage::Emptied {
            size_at_delete = Some(fs::read(p).unwrap().len());
        }
    })
    .unwrap();
    assert!(gone);
    assert!(!path.exists());
    // what was on the disk just before the delete: nothing left of the content
    assert_eq!(size_at_delete, Some(0));
}

#[test]
fn the_overwrite_replaces_every_byte() {
    let s = Scratch::new();
    let path = s.write("Downloads/Chrome Passwords.csv", CSV);
    let before = fs::read(&path).unwrap();
    let mut overwritten = Vec::new();
    wipe_with(&path, 1, &mut |stage, p| {
        if stage == WipeStage::Overwritten {
            overwritten = fs::read(p).unwrap();
        }
    })
    .unwrap();
    assert_eq!(overwritten.len(), before.len());
    let text = String::from_utf8_lossy(&overwritten);
    assert!(!text.contains("s3cret-pass-value") && !text.contains("someone@example.com"));
    assert_ne!(overwritten, before);
}

#[test]
fn copies_beside_it_go_too() {
    let s = Scratch::new();
    let (chrome, thoron) = programs(&s);
    let path = s.write("Downloads/Chrome Passwords.csv", CSV);
    let copy = s.write("Downloads/Chrome Passwords (1).csv", CSV);
    let other = s.write("Downloads/Other.csv", "x");
    assert_eq!(leftovers(&path).unwrap(), vec![copy.clone()]);
    let run = guide(&s, &chrome, &thoron, vec![line(&path), enter()], None, &mut |p| wipe(p));
    assert_eq!(run.code.unwrap(), 0);
    assert!(!path.exists() && !copy.exists());
    assert!(other.exists());
    assert!(run.said.iter().any(|t| t.contains("2 saved password(s)")));
    assert!(run
        .said
        .iter()
        .any(|t| t.contains("overwritten and deleted (2 file(s))")));
    // a browser drops a chrome:// page from its command line, so the person is told the address to type
    assert!(run
        .said
        .iter()
        .any(|t| t.starts_with("1. Chrome opens. Type chrome://password-manager/settings")));
    assert!(run
        .said
        .iter()
        .any(|t| t.starts_with("3. Thoron opens. Type chrome://password-manager/settings")));
    assert!(!run.said.iter().any(|t| t.contains("s3cret") || t.contains("@example")));
    assert_eq!(run.opened, vec![chrome, thoron]);
}

#[test]
fn given_a_numbered_copy_the_original_goes_too() {
    let s = Scratch::new();
    let (chrome, thoron) = programs(&s);
    let original = s.write("Downloads/Chrome Passwords.csv", CSV);
    let given = s.write("Downloads/Chrome Passwords (1).csv", CSV);
    let second = s.write("Downloads/Chrome Passwords (2).csv", CSV);
    let mut found = leftovers(&given).unwrap();
    let mut want = vec![original.clone(), second.clone()];
    found.sort();
    want.sort();
    assert_eq!(found, want);
    let run = guide(&s, &chrome, &thoron, vec![line(&given), enter()], None, &mut |p| {
        wipe(p)
    });
    assert_eq!(run.code.unwrap(), 0);
    for path in [original, given, second] {
        assert!(!path.exists(), "{}", path.display());
    }
}

#[test]
fn only_chrome_s_copies_are_wiped() {
    let s = Scratch::new();
    let (chrome, thoron) = programs(&s);
    let path = s.write("Downloads/export.csv", CSV);
    let statement = s.write("Downloads/export (bank statement).csv", CSV);
    let numbered = s.write("Downloads/export (2).csv", OTHER); // the right name, other columns
    let longer = s.write("Downloads/export old.csv", CSV);
    let folder = s.0.join("Downloads").join("export (3).csv");
    fs::create_dir(&folder).unwrap();
    assert_eq!(leftovers(&path).unwrap(), Vec::<PathBuf>::new());
    let run = guide(&s, &chrome, &thoron, vec![line(&path), enter()], None, &mut |p| wipe(p));
    assert_eq!(run.code.unwrap(), 0);
    assert!(!path.exists());
    assert_eq!(fs::read_to_string(&statement).unwrap(), CSV);
    assert_eq!(fs::read_to_string(&numbered).unwrap(), OTHER);
    assert!(longer.exists());
    assert!(folder.is_dir());
}

#[test]
fn a_name_with_brackets_is_matched_as_it_is() {
    let s = Scratch::new();
    let path = s.write("Downloads/pw [old].csv", CSV);
    let copy = s.write("Downloads/pw [old] (1).csv", CSV);
    let lookalike = s.write("Downloads/pw o (1).csv", CSV); // what [old] would match as a pattern
    assert_eq!(leftovers(&path).unwrap(), vec![copy]);
    assert!(lookalike.exists());
}

#[test]
fn a_link_beside_it_is_not_followed() {
    let s = Scratch::new();
    let (chrome, thoron) = programs(&s);
    let path = s.write("Downloads/Chrome Passwords.csv", CSV);
    let target = s.write("Elsewhere/kept.csv", CSV);
    let link = s.0.join("Downloads").join("Chrome Passwords (1).csv");
    #[cfg(windows)]
    let made = std::os::windows::fs::symlink_file(&target, &link);
    #[cfg(unix)]
    let made = std::os::unix::fs::symlink(&target, &link);
    if made.is_err() {
        eprintln!("SKIPPED a_link_beside_it_is_not_followed: no symbolic link can be made here");
        return;
    }
    assert_eq!(leftovers(&path).unwrap(), Vec::<PathBuf>::new());
    let run = guide(&s, &chrome, &thoron, vec![line(&path), enter()], None, &mut |p| wipe(p));
    assert_eq!(run.code.unwrap(), 0);
    assert!(!path.exists());
    assert_eq!(fs::read_to_string(&target).unwrap(), CSV);
    assert!(fs::symlink_metadata(&link).unwrap().file_type().is_symlink());
}

#[test]
fn a_refused_file_is_left_for_the_person() {
    let s = Scratch::new();
    let (chrome, thoron) = programs(&s);
    let path = s.write("OneDrive/Chrome Passwords.csv", CSV);
    let run = guide(&s, &chrome, &thoron, vec![line(&path)], None, &mut |p| wipe(p));
    assert_eq!(run.code.unwrap(), 1);
    assert!(path.exists());
}

#[test]
fn a_program_that_is_not_there_is_named_before_anything_starts() {
    let s = Scratch::new();
    let (chrome, thoron) = programs(&s);
    let missing =
        s.0.join("Program Files")
            .join("Thoron")
            .join("Application")
            .join("thoron.exe");
    let run = guide(&s, &chrome, &missing, vec![], None, &mut |p| wipe(p));
    assert_eq!(run.code.unwrap(), 1);
    assert!(run.opened.is_empty());
    assert!(run.said[0].contains(&missing.display().to_string()));
    assert!(run.said[0].contains("--thoron"));
    let run = guide(&s, &s.0.join("chrome.exe"), &thoron, vec![], None, &mut |p| wipe(p));
    assert_eq!(run.code.unwrap(), 1);
    assert!(run.said[0].contains("--chrome"));
}

#[test]
fn the_file_is_wiped_when_thoron_cannot_start() {
    let s = Scratch::new();
    let (chrome, thoron) = programs(&s);
    let path = s.write("Downloads/Chrome Passwords.csv", CSV);
    let run = guide(&s, &chrome, &thoron, vec![line(&path)], Some(2), &mut |p| wipe(p));
    assert!(matches!(run.code, Err(Ended::Failed(_))));
    assert_eq!(run.opened.len(), 2);
    assert!(!path.exists());
}

#[test]
fn the_file_is_wiped_when_the_guide_is_stopped() {
    let s = Scratch::new();
    let (chrome, thoron) = programs(&s);
    let path = s.write("Downloads/Chrome Passwords.csv", CSV);
    let run = guide(&s, &chrome, &thoron, vec![line(&path), Answer::Stop], None, &mut |p| {
        wipe(p)
    });
    assert!(matches!(run.code, Err(Ended::Stopped)));
    assert!(!path.exists());
}

#[test]
fn a_file_that_cannot_be_wiped_is_named_with_the_command() {
    let s = Scratch::new();
    let (chrome, thoron) = programs(&s);
    let path = s.write("Downloads/Chrome Passwords.csv", CSV);
    let copy = s.write("Downloads/Chrome Passwords (1).csv", CSV);
    let locked = path.clone();
    let mut wipe_one = |p: &Path| {
        if p == locked {
            Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "open in another program",
            ))
        } else {
            wipe(p)
        }
    };
    // asked to try again once the program is closed, the person leaves it: the command that wipes it is named
    let run = guide(
        &s,
        &chrome,
        &thoron,
        vec![line(&path), enter(), Answer::Stop],
        None,
        &mut wipe_one,
    );
    assert_eq!(run.code.unwrap(), 1);
    assert!(path.exists());
    assert!(!copy.exists()); // one failure does not stop the others
    let left: Vec<&String> = run.said.iter().filter(|t| t.contains("then run:")).collect();
    assert_eq!(left.len(), 1);
    assert!(left[0].contains(&path.display().to_string()));
    assert!(left[0].contains("thoron"));
    // pasted into PowerShell (or a shell), the command runs: `& '<program>' --wipe '<file>'`
    let quoted = format!("--wipe '{}'", path.display());
    assert!(left[0].contains(&quoted), "{}", left[0]);
    if cfg!(windows) {
        assert!(left[0].contains("then run: & '"), "{}", left[0]);
    }
}

#[test]
fn a_file_that_was_held_open_is_wiped_when_the_person_tries_again() {
    let s = Scratch::new();
    let (chrome, thoron) = programs(&s);
    let path = s.write("Downloads/Chrome Passwords.csv", CSV);
    let locked = std::cell::Cell::new(true);
    let target = path.clone();
    let mut wipe_one = |p: &Path| {
        if p == target && locked.replace(false) {
            Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "open in another program",
            ))
        } else {
            wipe(p)
        }
    };
    let run = guide(
        &s,
        &chrome,
        &thoron,
        vec![line(&path), enter(), enter()],
        None,
        &mut wipe_one,
    );
    assert_eq!(run.code.unwrap(), 0);
    assert!(!path.exists());
    assert!(!run.said.iter().any(|t| t.contains("then run:")));
}

#[test]
fn a_quote_in_a_name_is_kept_inside_the_command() {
    let command = wipe_command(Path::new("C:\\x\\it's $here.csv"));
    assert!(
        command.contains("'C:\\x\\it''s $here.csv'") || command.contains("'C:\\x\\it'\\''s $here.csv'"),
        "{command}"
    );
}

#[test]
fn without_a_home_folder_nothing_counts_as_inside_it() {
    let s = Scratch::new();
    let path = s.write("Downloads/Chrome Passwords.csv", CSV);
    assert!(check_file(&path, Path::new("")).unwrap_err().0.contains("own folders"));
    assert!(check_file(&path, Path::new("relative"))
        .unwrap_err()
        .0
        .contains("own folders"));
}

#[test]
fn a_home_folder_as_written_works_as_well_as_a_resolved_one() {
    // a person types or drags a plain path; the home folder comes from the environment as it is written there
    let root = std::env::temp_dir().join(format!("thoron-cp-plain-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(root.join("Downloads")).unwrap();
    let path = root.join("Downloads").join("Chrome Passwords.csv");
    fs::write(&path, CSV).unwrap();
    assert_eq!(check_file(&path, &std::env::temp_dir()), Ok(2));
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn the_browsers_are_started_without_a_page_they_would_drop() {
    let command = browser_command(Path::new("chrome.exe"));
    assert_eq!(command.get_program(), "chrome.exe");
    assert_eq!(command.get_args().count(), 0);
}

#[test]
fn wipe_twice_is_fine() {
    let s = Scratch::new();
    let path = s.write("Downloads/p.csv", CSV);
    assert!(wipe(&path).unwrap());
    assert!(!path.exists());
    assert!(wipe(&path).unwrap()); // a file that is not there is gone already
}

#[test]
fn a_name_with_a_byte_order_mark_and_upper_case_columns_is_chrome_s() {
    assert!(chrome_columns(" NAME, url ,Username,password,note "));
    assert!(!chrome_columns("name,url,username"));
    let s = Scratch::new();
    let path = s.write("Downloads/bom.csv", &format!("\u{feff}{CSV}"));
    assert_eq!(check_file(&path, &s.0), Ok(2));
}
