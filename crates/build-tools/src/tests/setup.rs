// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! `thoron-build setup` against what upstream's setup.py did: its words, its files, the commands it starts and its
//! exit statuses. The expected texts of Python's own helpers were taken from Python 3.12.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use super::{git_in, read, write, Temp};
use crate::pipeline;
use crate::py;
use crate::setup::{self, Abort, Console, Python};

/// A console that keeps what is written and the commands asked for, and runs none of them.
#[derive(Default)]
struct Fake {
    out: String,
    err: String,
    runs: Vec<(Vec<String>, PathBuf)>,
    captures: Vec<Vec<String>>,
    /// The exit status of a command whose text holds the key.
    fail: Option<(&'static str, i64)>,
    /// What `git ls-files -z` answers.
    tracked: Vec<u8>,
    no_git: bool,
    /// Ctrl+C comes after this many commands.
    stop_after: Option<usize>,
    /// Ctrl+C comes while git lists the stale files.
    stop_at_capture: bool,
}

impl Console for Fake {
    fn out(&mut self, text: &str) {
        self.out.push_str(text);
    }

    fn flush(&mut self) {}

    fn err(&mut self, text: &str) {
        self.err.push_str(text);
    }

    fn run(&mut self, command: &[String], cwd: &Path) -> io::Result<i64> {
        self.runs.push((command.to_vec(), cwd.to_path_buf()));
        match self.fail {
            Some((key, code)) if command.iter().any(|part| part.contains(key)) => Ok(code),
            _ => Ok(0),
        }
    }

    fn capture(&mut self, command: &[String]) -> io::Result<(i64, Vec<u8>)> {
        self.captures.push(command.to_vec());
        Ok((0, self.tracked.clone()))
    }

    fn which(&self, program: &str) -> Option<String> {
        (!self.no_git).then(|| format!("found-{program}"))
    }

    fn stopped(&self) -> bool {
        self.stop_after.is_some_and(|count| self.runs.len() >= count)
            || (self.stop_at_capture && !self.captures.is_empty())
    }
}

const SIMD: [(&str, &str, &str); 5] = [
    ("avx512", "AVX512", "wrapper-avx512"),
    ("avx2", "AVX2", "wrapper-avx2"),
    ("sse4", "SSE4.1", "wrapper-sse4"),
    ("sse3", "SSE3", "wrapper-sse3"),
    ("sse2", "SSE2", "wrapper-sse2"),
];

/// An upstream tree and a Chromium tree with what setup reads, as small as they can be.
struct Trees {
    _tmp: Temp,
    root: PathBuf,
    src: PathBuf,
}

impl Trees {
    fn new() -> Trees {
        let tmp = Temp::new("thoron-test-");
        let base = py::resolve(tmp.path());
        let (root, src) = (base.join("upstream"), base.join("chromium"));
        for (path, text) in [
            ("src/chrome/a.txt", "chrome a"),
            ("src/chrome/deep/b.txt", "chrome b"),
            ("src/components/c.txt", "components"),
            ("src/content/d.txt", "content"),
            ("src/third_party/e.txt", "third party"),
            ("src/ui/f.txt", "ui"),
            ("thorium_shell/shell.txt", "shell"),
            ("pak_src/binaries/pak", "pak"),
            ("pak_src/binaries/pak_arm64", "pak arm64"),
            ("pak_src/binaries/pak-win/pak.exe", "pak win"),
            ("pak_src/README.chromium", "readme"),
            ("pak_src/LICENSE", "license"),
            ("pak_src/OWNERS", "owners"),
            ("infra/thor_ver", "ver default"),
            ("arm/thor_ver", "ver arm"),
            ("arm/thorium_version.txt", "version arm"),
            ("arm/third_party/widevine/w.txt", "widevine"),
            ("other/Mac/thorium_version.txt", "version mac"),
            ("other/CrOS/thorium_version.txt", "version cros"),
            ("other/thor_ver_linux/wrapper-raspi", "wrapper raspi"),
            ("logos/thorium_ascii_art.txt", "ART\n"),
            ("logos/raspi_ascii_art.txt", "RASPI\n"),
            ("patch_scripts/series/apply_series.py", ""),
            ("patch_scripts/grd_rebase/sync_grd_strings.py", ""),
            ("patch_scripts/grd_rebase/merge_thorium_xtb.py", ""),
            ("patch_scripts/grd_rebase/config/file_allowlist.csv", ""),
            ("patch_scripts/grd_rebase/config/message_allowlist.csv", ""),
            (
                "patch_scripts/grd_rebase/config/feature_patch_message_ownership.csv",
                "",
            ),
        ] {
            write(&root.join(path), text);
        }
        for (_, folder, wrapper) in SIMD {
            write(
                &root.join("other").join(folder).join("thor_ver"),
                format!("ver {folder}"),
            );
            write(
                &root.join("other").join(folder).join("thorium_version.txt"),
                format!("version {folder}"),
            );
            write(&root.join("other").join("thor_ver_linux").join(wrapper), wrapper);
        }
        write(&src.join("BUILD.gn"), "");
        fs::create_dir(src.join(".git")).unwrap();
        Trees { _tmp: tmp, root, src }
    }

    fn setup(&self, console: &mut Fake, profile: &str) -> Result<(), Abort> {
        setup::setup(console, "PY", &self.root, &self.src, profile)
    }

    fn manifest(&self) -> PathBuf {
        self.src.join("out").join("thorium").join(".thorium-setup-files.json")
    }
}

fn show(path: &Path) -> String {
    py::show(path)
}

fn strings(parts: &[&str]) -> Vec<String> {
    parts.iter().map(|part| part.to_string()).collect()
}

fn setup_error(result: Result<(), Abort>) -> String {
    match result {
        Err(Abort::Setup(message)) => message,
        other => panic!("not a setup error: {other:?}"),
    }
}

/// The commands a setup without a profile starts, in order.
fn usual_commands(trees: &Trees) -> Vec<Vec<String>> {
    let scripts = trees.root.join("patch_scripts");
    let config = scripts.join("grd_rebase").join("config");
    vec![
        vec![
            "PY".to_string(),
            show(&scripts.join("series").join("apply_series.py")),
            "--thorium-root".to_string(),
            show(&trees.root),
            "--source-tree".to_string(),
            show(&trees.src),
            "--apply".to_string(),
        ],
        vec![
            "PY".to_string(),
            show(&scripts.join("grd_rebase").join("sync_grd_strings.py")),
            show(&trees.src),
            "--file-allowlist".to_string(),
            show(&config.join("file_allowlist.csv")),
            "--message-allowlist".to_string(),
            show(&config.join("message_allowlist.csv")),
            "--feature-message-ownership".to_string(),
            show(&config.join("feature_patch_message_ownership.csv")),
        ],
        vec![
            "PY".to_string(),
            show(&scripts.join("grd_rebase").join("merge_thorium_xtb.py")),
            show(&trees.src),
        ],
    ]
}

#[test]
fn test_a_first_setup_copies_runs_and_says_what_setup_py_did() {
    let trees = Trees::new();
    let mut console = Fake::default();
    trees.setup(&mut console, "default").unwrap();

    let (root, src) = (&trees.root, &trees.src);
    let output = src.join("out").join("thorium");
    let mut expected = String::from("\nCopying upstream source overlays over the Chromium tree\n");
    for component in ["chrome", "components", "content", "third_party", "ui"] {
        expected += &format!(
            "Copying directory {} -> {}\n",
            show(&root.join("src").join(component)),
            show(&src.join(component))
        );
    }
    expected += &format!(
        "Copying directory {} -> {}\n",
        show(&root.join("thorium_shell")),
        show(&output)
    );
    expected += &format!(
        "Copying directory {} -> {}\n",
        show(&root.join("pak_src").join("binaries").join("pak-win")),
        show(&output)
    );
    for (from, to) in [
        (root.join("pak_src").join("binaries").join("pak"), output.join("pak")),
        (root.join("infra").join("thor_ver"), output.join("thor_ver")),
        (
            root.join("pak_src").join("README.chromium"),
            src.join("third_party").join("pak").join("README.chromium"),
        ),
        (
            root.join("pak_src").join("LICENSE"),
            src.join("third_party").join("pak").join("LICENSE"),
        ),
        (
            root.join("pak_src").join("OWNERS"),
            src.join("third_party").join("pak").join("OWNERS"),
        ),
    ] {
        expected += &format!("Copying {} -> {}\n", show(&from), show(&to));
    }
    let commands = usual_commands(&trees);
    expected += "\nApplying upstream patch series\n";
    expected += &format!("\n[{}] {}\n", show(root), setup::printable(&commands[0]));
    expected += "\nApplying upstream GRD/XTB rebase\n";
    expected += &format!("\n[{}] {}\n", show(root), setup::printable(&commands[1]));
    expected += &format!("\n[{}] {}\n", show(root), setup::printable(&commands[2]));
    expected += "\nART\n\n\nDone!\n\nEnjoy Thoron!\n\n";
    assert_eq!(console.out, expected);
    assert_eq!(console.err, "");

    let ran: Vec<Vec<String>> = console.runs.iter().map(|(command, _)| command.clone()).collect();
    assert_eq!(ran, commands);
    assert!(
        console.runs.iter().all(|(_, cwd)| cwd == root),
        "upstream's scripts run from its tree"
    );
    assert!(console.captures.is_empty(), "nothing is stale on a first setup");

    assert_eq!(read(&src.join("chrome").join("deep").join("b.txt")), "chrome b");
    assert_eq!(read(&output.join("shell.txt")), "shell");
    assert_eq!(read(&output.join("pak.exe")), "pak win");
    assert_eq!(read(&output.join("pak")), "pak");
    assert_eq!(read(&output.join("thor_ver")), "ver default");
    assert_eq!(
        read(&trees.manifest()),
        "{\n  \"version\": 1,\n  \"files\": [\n    \"chrome/a.txt\",\n    \"chrome/deep/b.txt\",\n    \
         \"components/c.txt\",\n    \"content/d.txt\",\n    \"out/thorium/pak\",\n    \"out/thorium/pak.exe\",\n    \
         \"out/thorium/shell.txt\",\n    \"out/thorium/thor_ver\",\n    \"third_party/e.txt\",\n    \
         \"third_party/pak/LICENSE\",\n    \"third_party/pak/OWNERS\",\n    \"third_party/pak/README.chromium\",\n    \
         \"ui/f.txt\"\n  ]\n}\n"
    );
    let left: Vec<String> = fs::read_dir(&output)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|name| name.ends_with(".tmp"))
        .collect();
    assert!(left.is_empty(), "no half-written list is left: {left:?}");
}

#[test]
fn test_thorons_own_translations_are_merged_after_upstreams() {
    let trees = Trees::new();
    let inventory = trees
        .root
        .join("patch_scripts")
        .join("grd_rebase")
        .join("config")
        .join("thoron_xtb_additions.tsv");
    write(&inventory, "");
    let mut console = Fake::default();
    trees.setup(&mut console, "default").unwrap();
    let mut commands = usual_commands(&trees);
    let mut own = commands[2].clone();
    own.extend(["--inventory".to_string(), show(&inventory)]);
    commands.push(own);
    let ran: Vec<Vec<String>> = console.runs.iter().map(|(command, _)| command.clone()).collect();
    assert_eq!(ran, commands);
}

#[test]
fn test_each_profile_copies_its_own_files() {
    let version = |trees: &Trees| {
        read(
            &trees
                .src
                .join("ui")
                .join("webui")
                .join("resources")
                .join("text")
                .join("thorium_version.txt"),
        )
    };
    let wrapper = |trees: &Trees| {
        trees
            .src
            .join("chrome")
            .join("installer")
            .join("linux")
            .join("common")
            .join("wrapper")
    };
    for (profile, message, text, ver) in [
        ("mac", "Copying files for macOS", "version mac", "ver default"),
        ("woa", "Copying Windows on ARM64 files", "version arm", "ver arm"),
        ("cros", "Copying ChromiumOS build files", "version cros", "ver default"),
        ("avx512", "Copying AVX512 build files", "version AVX512", "ver AVX512"),
        ("avx2", "Copying AVX2 build files", "version AVX2", "ver AVX2"),
        ("sse4", "Copying SSE4.1 build files", "version SSE4.1", "ver SSE4.1"),
        ("sse3", "Copying SSE3 build files", "version SSE3", "ver SSE3"),
        ("sse2", "Copying SSE2 build files", "version SSE2", "ver SSE2"),
    ] {
        let trees = Trees::new();
        let mut console = Fake::default();
        trees.setup(&mut console, profile).unwrap();
        assert!(console.out.contains(&format!("\n{message}\nCopying ")), "{profile}");
        assert_eq!(version(&trees), text, "{profile}");
        assert_eq!(
            read(&trees.src.join("out").join("thorium").join("thor_ver")),
            ver,
            "{profile}"
        );
        // the wrapper of a SIMD build is for Linux alone
        let simd = SIMD.iter().find(|(name, _, _)| *name == profile);
        assert_eq!(
            wrapper(&trees).is_file(),
            simd.is_some() && cfg!(target_os = "linux"),
            "{profile}"
        );
        let condition = console.runs[0].0.iter().position(|part| part == "--condition");
        match profile {
            "woa" | "sse2" => assert_eq!(console.runs[0].0[condition.unwrap() + 1], profile),
            _ => assert_eq!(condition, None, "{profile}"),
        }
    }

    let trees = Trees::new();
    let mut console = Fake::default();
    trees.setup(&mut console, "raspi").unwrap();
    assert!(console
        .out
        .contains("\nCopying Raspberry Pi ARM64 files\nCopying directory "));
    assert!(console
        .out
        .ends_with("\nRASPI\n\n\nART\n\n\nDone!\n\nEnjoy Thoron!\n\n"));
    assert_eq!(version(&trees), "version arm");
    assert_eq!(read(&wrapper(&trees)), "wrapper raspi");
    assert_eq!(
        read(&trees.src.join("third_party").join("widevine").join("w.txt")),
        "widevine"
    );
    assert_eq!(read(&trees.src.join("out").join("thorium").join("pak")), "pak arm64");
    assert_eq!(console.runs[0].0[7..], strings(&["--condition", "raspi"]));

    for profile in ["default", "android"] {
        let trees = Trees::new();
        let mut console = Fake::default();
        trees.setup(&mut console, profile).unwrap();
        assert!(!console.out.contains("thorium_version.txt"), "{profile}");
    }
    let trees = Trees::new();
    let message = setup_error(trees.setup(&mut Fake::default(), "riscv"));
    assert_eq!(message, "unsupported setup profile: riscv");
}

/// ROADMAP P2.35: each Linux wrapper setup copies (`other/thor_ver_linux/<wrapper>` of the series tree, which the
/// overlay of this repository makes) is Thoron's copy, with upstream's header and Chromium 160's two launcher fixes.
#[test]
fn test_each_linux_wrapper_setup_copies_is_the_overlay_copy_with_chromium_160s_fixes() {
    let overlay = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../source/overlay");
    let profiles = SIMD
        .iter()
        .map(|(profile, _, wrapper)| (*profile, *wrapper))
        .chain([("raspi", "wrapper-raspi")]);
    let mut seen = 0;
    for (profile, wrapper) in profiles {
        let file = overlay.join("other").join("thor_ver_linux").join(wrapper);
        // with the series tree at the overlay's place, setup's plan copies this very file (a SIMD profile on Linux only)
        let plan = setup::profile_copy_plan(profile, &overlay, Path::new("src")).unwrap();
        let copied: Vec<&PathBuf> = plan
            .copies
            .files
            .iter()
            .filter(|(_, to)| to.ends_with("chrome/installer/linux/common/wrapper"))
            .map(|(from, _)| from)
            .collect();
        let expected = if profile == "raspi" || cfg!(target_os = "linux") {
            vec![&file]
        } else {
            vec![]
        };
        assert_eq!(copied, expected, "{profile}");
        let text = fs::read_to_string(&file).unwrap();
        assert!(!text.contains('\r'), "{wrapper}");
        assert!(
            text.starts_with(
                "#!/bin/bash\n#\n# Copyright 2026 The Chromium Authors, the AUR, and Alex313031\n# Use of this source \
                 code is governed by a BSD-style license that can be\n# found in the LICENSE file.\n\n"
            ),
            "{wrapper}"
        );
        // the POSIX mode the shell may inherit is off before the process substitutions
        let posix_off = text.find("\nset +o posix\n").unwrap();
        assert!(posix_off < text.find("exec > >(exec cat)").unwrap(), "{wrapper}");
        assert!(
            text.contains("\n  export POSIXLY_CORRECT=\"$chrome_posixly_correct\"\n"),
            "{wrapper}"
        );
        // the browser is started under its own name, so a restart from inside it does not run the wrapper again
        assert!(
            text.ends_with("\nexec \"$HERE/@@PROGNAME@@\" $CHROME_USER_FLAGS \"$@\"\n"),
            "{wrapper}"
        );
        assert!(!text.lines().any(|line| line.starts_with("exec -a")), "{wrapper}");
        seen += 1;
    }
    assert_eq!(seen, 6);
}

#[test]
fn test_what_the_setup_before_wrote_and_this_one_does_not_is_taken_out() {
    let trees = Trees::new();
    trees.setup(&mut Fake::default(), "avx2").unwrap();
    let version = trees
        .src
        .join("ui")
        .join("webui")
        .join("resources")
        .join("text")
        .join("thorium_version.txt");
    assert!(version.is_file());
    // the next setup has no profile, one overlay file less and one output file less
    fs::remove_file(trees.root.join("src").join("chrome").join("deep").join("b.txt")).unwrap();
    fs::remove_file(trees.root.join("thorium_shell").join("shell.txt")).unwrap();
    let mut console = Fake {
        // git knows one of the two files of the Chromium checkout
        tracked: b"chrome/deep/b.txt\0".to_vec(),
        ..Fake::default()
    };
    trees.setup(&mut console, "default").unwrap();

    let stale_shell = trees.src.join("out").join("thorium").join("shell.txt");
    let restore = strings(&[
        "found-git",
        "restore",
        "--source=HEAD",
        "--worktree",
        "--",
        ":(literal)chrome/deep/b.txt",
    ]);
    // on Linux the avx2 profile also published the Linux installer's wrapper, which this one does not
    let wrapper = if cfg!(windows) {
        String::new()
    } else {
        let path = trees
            .src
            .join("chrome")
            .join("installer")
            .join("linux")
            .join("common")
            .join("wrapper");
        format!("Removing {}\n", show(&path))
    };
    let start = format!(
        "\nCleaning files no longer published by thoron-build setup\nRemoving {}\n\n[{}] {}\n{wrapper}Removing \
         {}\n\nCopying upstream source overlays over the Chromium tree\n",
        show(&stale_shell),
        show(&trees.src),
        setup::printable(&restore),
        show(&version),
    );
    assert!(console.out.starts_with(&start), "{}", console.out);
    let mut asked = vec![
        "found-git",
        "-C",
        &show(&trees.src),
        "ls-files",
        "-z",
        "--",
        ":(literal)chrome/deep/b.txt",
    ]
    .into_iter()
    .map(String::from)
    .collect::<Vec<_>>();
    if !cfg!(windows) {
        asked.push(":(literal)chrome/installer/linux/common/wrapper".into());
    }
    asked.push(":(literal)ui/webui/resources/text/thorium_version.txt".into());
    assert_eq!(console.captures, vec![asked]);
    assert_eq!(console.runs[0], (restore, trees.src.clone()));
    assert!(!stale_shell.exists());
    assert!(!version.exists(), "a file git does not know is removed");
    assert!(
        trees.src.join("chrome").join("deep").join("b.txt").is_file(),
        "a file git knows is left to git restore"
    );
    let manifest = read(&trees.manifest());
    assert!(!manifest.contains("thorium_version.txt") && !manifest.contains("shell.txt"));
    assert!(!manifest.contains("deep/b.txt") && manifest.contains("\"chrome/a.txt\""));

    // without git nothing is cleaned, and the list still names all that may be in the tree
    let trees = Trees::new();
    trees.setup(&mut Fake::default(), "avx2").unwrap();
    let mut console = Fake {
        no_git: true,
        ..Fake::default()
    };
    let message = setup_error(trees.setup(&mut console, "default"));
    assert_eq!(message, "required command 'git' was not found in PATH");
    assert!(read(&trees.manifest()).contains("thorium_version.txt"));
}

#[test]
fn test_a_setup_that_fails_leaves_a_list_of_all_it_may_have_copied() {
    let trees = Trees::new();
    let mut console = Fake {
        fail: Some(("apply_series.py", 3)),
        ..Fake::default()
    };
    let message = setup_error(trees.setup(&mut console, "avx2"));
    assert_eq!(
        message,
        format!(
            "command failed with exit code 3: {}",
            setup::printable(&usual_commands(&trees)[0])
        )
    );
    assert_eq!(console.runs.len(), 1, "nothing runs after the series failed");
    let manifest = read(&trees.manifest());
    assert!(manifest.contains("\"chrome/a.txt\"") && manifest.contains("thorium_version.txt"));
    assert!(!console.out.contains("Done!"));
}

#[test]
fn test_what_setup_needs_is_checked_before_anything_is_written() {
    let check = |spoil: &dyn Fn(&Trees), expected: &dyn Fn(&Trees) -> String, profile: &str| {
        let trees = Trees::new();
        spoil(&trees);
        let mut console = Fake::default();
        assert_eq!(setup_error(trees.setup(&mut console, profile)), expected(&trees));
        assert_eq!(console.out, "");
        assert!(!trees.src.join("chrome").exists() && !trees.manifest().exists());
    };
    check(
        &|t| fs::remove_dir_all(&t.root).unwrap(),
        &|t| format!("upstream directory does not exist: {}", show(&t.root)),
        "default",
    );
    check(
        &|t| fs::remove_dir_all(&t.src).unwrap(),
        &|t| format!("Chromium directory does not exist: {}", show(&t.src)),
        "default",
    );
    check(
        &|t| fs::remove_dir(t.src.join(".git")).unwrap(),
        &|t| format!("Chromium is not a Git checkout: {}", show(&t.src)),
        "default",
    );
    check(
        &|t| fs::remove_file(t.src.join("BUILD.gn")).unwrap(),
        &|t| {
            format!(
                "Chromium root BUILD.gn does not exist: {}",
                show(&t.src.join("BUILD.gn"))
            )
        },
        "default",
    );
    check(
        &|t| fs::remove_file(t.root.join("pak_src").join("OWNERS")).unwrap(),
        &|t| {
            format!(
                "upstream setup source file does not exist: {}",
                show(&t.root.join("pak_src").join("OWNERS"))
            )
        },
        "default",
    );
    // "directory directory" is upstream's own wording, kept
    check(
        &|t| fs::remove_dir_all(t.root.join("src").join("ui")).unwrap(),
        &|t| {
            format!(
                "upstream setup source directory directory does not exist: {}",
                show(&t.root.join("src").join("ui"))
            )
        },
        "default",
    );
    check(
        &|t| fs::remove_file(t.root.join("other").join("Mac").join("thorium_version.txt")).unwrap(),
        &|t| {
            format!(
                "profile source file does not exist: {}",
                show(&t.root.join("other").join("Mac").join("thorium_version.txt"))
            )
        },
        "mac",
    );
    check(
        &|t| fs::remove_dir_all(t.root.join("arm").join("third_party").join("widevine")).unwrap(),
        &|t| {
            format!(
                "profile source directory directory does not exist: {}",
                show(&t.root.join("arm").join("third_party").join("widevine"))
            )
        },
        "raspi",
    );
    check(
        &|t| fs::remove_file(t.root.join("logos").join("raspi_ascii_art.txt")).unwrap(),
        &|t| {
            format!(
                "profile ASCII art does not exist: {}",
                show(&t.root.join("logos").join("raspi_ascii_art.txt"))
            )
        },
        "raspi",
    );
    check(
        &|t| fs::remove_file(t.root.join("logos").join("thorium_ascii_art.txt")).unwrap(),
        &|t| {
            format!(
                "upstream setup input does not exist: {}",
                show(&t.root.join("logos").join("thorium_ascii_art.txt"))
            )
        },
        "default",
    );
    let allowlist = |t: &Trees| {
        t.root
            .join("patch_scripts")
            .join("grd_rebase")
            .join("config")
            .join("message_allowlist.csv")
    };
    check(
        &|t| fs::remove_file(allowlist(t)).unwrap(),
        &|t| format!("GRD rebase configuration does not exist: {}", show(&allowlist(t))),
        "default",
    );
}

#[test]
fn test_a_list_that_cannot_be_trusted_stops_the_setup() {
    let with = |text: &str| -> String {
        let trees = Trees::new();
        write(&trees.manifest(), text);
        let message = setup_error(trees.setup(&mut Fake::default(), "default"));
        message.replace(&show(&trees.manifest()), "<list>")
    };
    assert_eq!(
        with("{"),
        "failed to read setup manifest <list>: Expecting property name enclosed in double quotes: line 1 column 2 \
         (char 1)"
    );
    assert_eq!(with("[]"), "unsupported setup manifest format: <list>");
    assert_eq!(
        with("{\"version\": 2, \"files\": []}"),
        "unsupported setup manifest format: <list>"
    );
    assert_eq!(with("{\"version\": 1}"), "invalid setup manifest file list: <list>");
    assert_eq!(
        with("{\"version\": 1, \"files\": {}}"),
        "invalid setup manifest file list: <list>"
    );
    assert_eq!(
        with("{\"version\": 1, \"files\": [\"chrome/a.txt\", \"chrome//a.txt\"]}"),
        "duplicate paths in setup manifest: <list>"
    );
    for (entry, shown) in [
        ("7", "7"),
        ("\"\"", "''"),
        ("\"chrome\\\\a.txt\"", "'chrome\\\\a.txt'"),
        ("\"/chrome/a.txt\"", "'/chrome/a.txt'"),
        ("\"chrome/../../a.txt\"", "'chrome/../../a.txt'"),
        ("null", "None"),
    ] {
        assert_eq!(
            with(&format!("{{\"version\": 1, \"files\": [{entry}]}}")),
            format!("invalid setup manifest path: {shown}")
        );
    }
    for entry in ["base/a.txt", "out/other/a.txt", "out", "."] {
        assert_eq!(
            with(&format!("{{\"version\": 1, \"files\": [\"{entry}\"]}}")),
            format!("setup manifest path is outside managed roots: {entry}")
        );
    }
    // 1.0 and true are 1 to Python
    for version in ["1.0", "true"] {
        let trees = Trees::new();
        write(&trees.manifest(), format!("{{\"version\": {version}, \"files\": []}}"));
        trees.setup(&mut Fake::default(), "default").unwrap();
    }
}

#[test]
fn test_a_copy_has_the_bytes_and_the_mode_and_a_time_of_its_own() {
    let trees = Trees::new();
    let source = trees.root.join("src").join("chrome").join("a.txt");
    let long_ago = SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000_000);
    let file = fs::OpenOptions::new().write(true).open(&source).unwrap();
    file.set_modified(long_ago).unwrap();
    drop(file);
    let locked = trees.root.join("src").join("ui").join("f.txt");
    let mut permissions = fs::metadata(&locked).unwrap().permissions();
    permissions.set_readonly(true);
    fs::set_permissions(&locked, permissions).unwrap();

    trees.setup(&mut Fake::default(), "default").unwrap();
    let copied = fs::metadata(trees.src.join("chrome").join("a.txt")).unwrap();
    assert!(
        copied.modified().unwrap() > long_ago + Duration::from_secs(1_000_000),
        "an overlaid file is new to Ninja"
    );
    let copy = trees.src.join("ui").join("f.txt");
    assert!(fs::metadata(&copy).unwrap().permissions().readonly());

    // a copy that cannot be written again ends the setup in setup.py's words, with the other files copied
    let mut console = Fake::default();
    let message = setup_error(trees.setup(&mut console, "default"));
    let from = trees.root.join("src").join("ui");
    assert!(
        message.starts_with(&format!(
            "failed to copy {} to {}: [({}, {}, ",
            show(&from),
            show(&trees.src.join("ui")),
            py::repr(&show(&locked)),
            py::repr(&show(&copy)),
        )),
        "{message}"
    );
    assert!(message.contains("Permission denied"), "{message}");
    for path in [&locked, &copy] {
        let mut permissions = fs::metadata(path).unwrap().permissions();
        #[allow(clippy::permissions_set_readonly_false)]
        permissions.set_readonly(false);
        fs::set_permissions(path, permissions).unwrap();
    }
}

#[test]
fn test_ctrl_c_ends_the_setup_before_its_next_step() {
    let trees = Trees::new();
    let mut console = Fake {
        stop_after: Some(1),
        ..Fake::default()
    };
    assert_eq!(trees.setup(&mut console, "default"), Err(Abort::Interrupted));
    assert_eq!(console.runs.len(), 1);

    let argv = strings(&[
        "--chromium-src",
        &show(&trees.src),
        "--thorium-root",
        &show(&trees.root),
    ]);
    let mut console = Fake {
        stop_after: Some(2),
        ..Fake::default()
    };
    let code = setup::run_program("thoron-build setup", &argv, &mut console, None, &python, &no_env);
    assert_eq!(code, 130);
    assert_eq!(console.err, "\nthoron-build setup: interrupted\n");
}

fn python() -> py::Result<Python> {
    Ok(Python {
        executable: "PY".to_string(),
        recent: true,
    })
}

fn no_env(name: &str) -> Option<String> {
    // a home that is nobody's: the defaults are worked out from it
    matches!(name, "USERPROFILE" | "HOME").then(|| show(&std::env::temp_dir().join("thoron-test-no-home")))
}

#[test]
fn test_the_program_ends_with_setup_pys_words_and_exit_statuses() {
    let trees = Trees::new();
    let run = |argv: &[&str], python: &dyn Fn() -> py::Result<Python>| {
        let mut console = Fake::default();
        let code = setup::run_program(
            "thoron-build setup",
            &strings(argv),
            &mut console,
            Some(&trees.root),
            python,
            &no_env,
        );
        (code, console)
    };
    let (src, root) = (show(&trees.src), show(&trees.root));

    let (code, console) = run(&["--chromium-src", &src, "--thorium-root", &root, "--avx2"], &python);
    assert_eq!((code, console.err.as_str()), (0, ""));
    assert!(console.out.contains("\nCopying AVX2 build files\n"));

    // a path that is not whole counts from the folder the pipeline names, as setup.py's did from where it ran
    let (code, console) = run(&["--chromium-src", "../chromium", "--thorium-root", "."], &python);
    assert_eq!((code, console.err.as_str()), (0, ""));
    assert_eq!(console.runs[0].1, trees.root);

    let (code, console) = run(&["--chromium-src", &root, "--thorium-root", &root], &python);
    assert_eq!(code, 111);
    assert_eq!(
        console.err,
        format!("thoron-build setup: Chromium is not a Git checkout: {root}\n")
    );

    // the folder of the output is a file: an error of the file system nobody caught
    let blocked = Trees::new();
    write(&blocked.src.join("out"), "a file");
    let mut console = Fake::default();
    let argv = strings(&[
        "--chromium-src",
        &show(&blocked.src),
        "--thorium-root",
        &show(&blocked.root),
    ]);
    let code = setup::run_program("thoron-build setup", &argv, &mut console, None, &python, &no_env);
    assert_eq!(code, 111);
    assert!(
        console.err.starts_with("thoron-build setup: failed to create ")
            || console
                .err
                .starts_with("thoron-build setup: filesystem operation failed: "),
        "{}",
        console.err
    );

    let (code, console) = run(&["--mac", "--woa"], &python);
    assert_eq!(code, 2);
    assert!(
        console
            .err
            .ends_with("thoron-build setup: error: argument --woa: not allowed with argument --mac/--macos\n"),
        "{}",
        console.err
    );
    let (code, console) = run(&["--macos", "--arm64"], &python);
    assert_eq!(code, 2);
    assert!(
        console
            .err
            .ends_with("error: argument --raspi/--arm64: not allowed with argument --mac/--macos\n"),
        "{}",
        console.err
    );

    let (code, console) = run(&["--help"], &python);
    assert_eq!((code, console.err.as_str()), (0, ""));
    assert!(console
        .out
        .starts_with("usage: thoron-build setup [-h] [--chromium-src PATH]"));
    assert!(console
        .out
        .contains("\nCopy upstream files and patches over the Chromium tree.\n"));
    assert!(console.out.contains("  --mac, --macos       prepare a macOS build\n"));
    assert!(console
        .out
        .contains("  --raspi, --arm64     prepare a Raspberry Pi ARM64 build\n"));
    assert!(console
        .out
        .contains("\nFor optimized LLVM builds, run infra/build_llvm.py"));

    // the Python that runs upstream's scripts comes first, as setup.py's own did
    let old = || {
        Ok(Python {
            executable: "PY".to_string(),
            recent: false,
        })
    };
    let (code, console) = run(&["--help"], &old);
    assert_eq!(
        (code, console.err.as_str(), console.out.as_str()),
        (2, "error: Python 3.11 or newer is required\n", "")
    );
    let none = || Err(py::Failure::new("FileNotFoundError", "[WinError 2] no py"));
    let (code, console) = run(&["--help"], &none);
    assert_eq!(
        (code, console.err.as_str()),
        (1, "FileNotFoundError: [WinError 2] no py\n")
    );
}

#[test]
fn test_the_folders_named_by_the_environment() {
    let env = |name: &str| match name {
        "CR_DIR" => Some(if cfg!(windows) { "%BASE%\\cr" } else { "$BASE/cr" }.to_string()),
        "THOR_DIR" => Some("~/th".to_string()),
        "BASE" => Some(if cfg!(windows) { "C:\\work" } else { "/work" }.to_string()),
        "USERPROFILE" | "HOME" => Some(if cfg!(windows) { "C:\\profile" } else { "/srv/me" }.to_string()),
        _ => None,
    };
    let (src, root) = if cfg!(windows) {
        ("C:\\work\\cr", "C:\\profile\\th")
    } else {
        ("/work/cr", "/srv/me/th")
    };
    assert_eq!(setup::default_chromium_src(&env), Ok(PathBuf::from(src)));
    assert_eq!(setup::default_upstream_root(&env), Ok(PathBuf::from(root)));

    let plain = |name: &str| match name {
        "USERPROFILE" | "HOME" => Some(if cfg!(windows) { "C:\\profile" } else { "/srv/me" }.to_string()),
        "CR_DIR" | "THOR_DIR" => Some(String::new()), // set and empty counts as not set
        _ => None,
    };
    let (src, root) = if cfg!(windows) {
        ("C:\\src\\chromium\\src", "C:\\profile\\thorium")
    } else {
        ("/srv/me/chromium/src", "/srv/me/thorium")
    };
    assert_eq!(setup::default_chromium_src(&plain), Ok(PathBuf::from(src)));
    assert_eq!(setup::default_upstream_root(&plain), Ok(PathBuf::from(root)));

    let nothing = |_: &str| None;
    // with no variable to say, Windows has no home; Linux finds this user's in /etc/passwd, as Python does
    if cfg!(windows) {
        assert_eq!(
            setup::default_upstream_root(&nothing),
            Err(Abort::Crash(py::Failure::new(
                "RuntimeError",
                "Could not determine home directory."
            )))
        );
    }
    assert_eq!(
        setup::environment_path("no~change", &nothing),
        Ok(PathBuf::from("no~change"))
    );
}

#[test]
fn test_variables_in_a_path_as_python_expands_them() {
    let env = |name: &str| match name {
        "A" => Some("one".to_string()),
        "B_2" => Some("two".to_string()),
        "EMPTY" => Some(String::new()),
        "x-y" => Some("dash".to_string()),
        _ => None,
    };
    // (the text, ntpath.expandvars, posixpath.expandvars)
    for (text, nt, posix) in [
        ("plain", "plain", "plain"),
        ("%A%", "one", "%A%"),
        ("%A", "%A", "%A"),
        ("%%A%%", "%A%", "%%A%%"),
        ("%NOPE%", "%NOPE%", "%NOPE%"),
        ("$A", "one", "one"),
        ("$A/x", "one/x", "one/x"),
        ("${A}", "one", "one"),
        ("${A", "${A", "${A"),
        ("${NOPE}", "${NOPE}", "${NOPE}"),
        ("$NOPE.x", "$NOPE.x", "$NOPE.x"),
        ("$$A", "$A", "$one"),
        ("'$A'%A%", "'$A'one", "'one'%A%"),
        ("'%A%", "'%A%", "'%A%"),
        ("a%A%b$B_2-c", "aoneb$B_2-c", "a%A%btwo-c"),
        ("$x-y", "dash", "$x-y"),
        ("${x-y}", "dash", "dash"),
        ("%EMPTY%|$EMPTY|", "||", "%EMPTY%||"),
        ("$", "$", "$"),
        ("x$", "x$", "x$"),
        ("%", "%", "%"),
        ("$A$B_2", "onetwo", "onetwo"),
        ("~/$A", "~/one", "~/one"),
        ("${}", "${}", "${}"),
        ("$A}", "one}", "one}"),
        ("\u{e9}$A", "\u{e9}one", "\u{e9}one"),
    ] {
        assert_eq!(setup::nt_expandvars(text, &env), nt, "ntpath {text}");
        assert_eq!(setup::posix_expandvars(text, &env), posix, "posixpath {text}");
    }
}

#[test]
fn test_a_command_line_as_the_shell_would_take_it() {
    for (text, quoted) in [
        ("", "''"),
        ("abc", "abc"),
        ("a b", "'a b'"),
        ("it's", "'it'\"'\"'s'"),
        ("a/b.c-d_e@f%g+h=i:j,k", "a/b.c-d_e@f%g+h=i:j,k"),
        ("a$b", "'a$b'"),
        ("\u{e9}", "'\u{e9}'"),
        ("a\"b", "'a\"b'"),
    ] {
        assert_eq!(setup::shlex_quote(text), quoted);
    }
    let command = strings(&["py", "a b.py", "--x"]);
    let expected = if cfg!(windows) {
        "py \"a b.py\" --x"
    } else {
        "py 'a b.py' --x"
    };
    assert_eq!(setup::printable(&command), expected);
}

#[test]
fn test_git_is_found_on_path_as_shutil_which_finds_it() {
    let tmp = Temp::new("thoron-test-");
    let (empty, first, second) = (
        tmp.path().join("empty"),
        tmp.path().join("first"),
        tmp.path().join("second"),
    );
    fs::create_dir(&empty).unwrap();
    let name = if cfg!(windows) { "git.exe" } else { "git" };
    for folder in [&first, &second] {
        write(&folder.join(name), "");
        write(&folder.join("git.txt"), "");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(folder.join(name), fs::Permissions::from_mode(0o755)).unwrap();
        }
    }
    fs::create_dir(empty.join("git")).unwrap(); // a folder of the name is not the program
    let separator = if cfg!(windows) { ";" } else { ":" };
    let path = [&empty, &first, &second].map(|folder| show(folder)).join(separator);
    let env = |name: &str| match name {
        "PATH" => Some(path.clone()),
        "PATHEXT" => Some(".COM;.EXE;.BAT".to_string()),
        _ => None,
    };
    // the name is the one that was asked for with the extension as PATHEXT writes it
    let found = if cfg!(windows) { "git.EXE" } else { "git" };
    assert_eq!(
        setup::which("git", &env),
        Some(format!("{}{}{found}", show(&first), std::path::MAIN_SEPARATOR))
    );
    assert_eq!(setup::which("hg", &env), None);
    let nowhere = |name: &str| (name == "PATH").then(String::new);
    assert_eq!(setup::which("git", &nowhere), None);
}

#[test]
fn test_paths_go_to_git_in_groups_that_fit_a_command_line() {
    let paths = strings(&["aaaa", "bbbb", "cc", "dddddddd", "e"]);
    assert_eq!(
        setup::path_batches(&paths, 10),
        vec![
            strings(&["aaaa", "bbbb"]),
            strings(&["cc"]),
            strings(&["dddddddd"]),
            strings(&["e"])
        ]
    );
    assert_eq!(setup::path_batches(&[], 10), Vec::<Vec<String>>::new());
    // a path longer than the limit still goes, alone
    assert_eq!(
        setup::path_batches(&strings(&["a", "bbbbbbbbbbbbbbbb", "c"]), 4),
        vec![strings(&["a"]), strings(&["bbbbbbbbbbbbbbbb"]), strings(&["c"])]
    );
}

#[test]
fn test_another_setup_py_upstream_stops_the_source_tree() {
    assert_eq!(setup::upstream_script_problem(Some(setup::UPSTREAM_SETUP_BLOB)), None);
    let changed = setup::upstream_script_problem(Some("1234")).unwrap();
    assert!(changed.contains("blob 1234") && changed.contains(setup::UPSTREAM_SETUP_BLOB));
    assert!(changed.contains("crates/build-tools/src/setup.rs"));
    let gone = setup::upstream_script_problem(None).unwrap();
    assert!(gone.starts_with("upstream has no setup.py at the pinned commit"));
}

/// A stand-in for one of upstream's scripts: it says its name and its arguments, and does what `body` says.
fn script(body: &str) -> String {
    format!(
        "import os, sys\nprint(os.path.basename(sys.argv[0]), ' '.join(sys.argv[1:]))\nsys.stdout.flush()\n{body}\n"
    )
}

#[test]
fn test_the_pipeline_runs_the_setup_with_real_git_and_python() {
    // needs the Python and the git a build needs anyway
    let trees = Trees::new();
    let scripts = trees.root.join("patch_scripts");
    write(
        &scripts.join("series").join("apply_series.py"),
        script(
            "print('to stderr', file=sys.stderr)\nn = int(os.environ['GIT_CONFIG_COUNT']) - 1\n\
             print(os.environ['GIT_CONFIG_VALUE_%d' % n], os.getcwd())",
        ),
    );
    write(&scripts.join("grd_rebase").join("sync_grd_strings.py"), script(""));
    write(&scripts.join("grd_rebase").join("merge_thorium_xtb.py"), script(""));
    fs::remove_dir(trees.src.join(".git")).unwrap();
    write(&trees.src.join("chrome").join("deep").join("b.txt"), "chromium's own b");
    git_in(&trees.src, &["init", "-q"]);
    git_in(&trees.src, &["add", "-A"]);
    git_in(
        &trees.src,
        &[
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@example.com",
            "commit",
            "-q",
            "-m",
            "tree",
        ],
    );

    let log = trees.root.join("apply.log");
    pipeline::apply_upstream(&trees.root, &trees.src, "avx2", Some(&log)).unwrap();
    let text = read(&log);
    assert!(text.starts_with("$ thoron-build setup --chromium-src "), "{text}");
    assert!(text.ends_with("\nEnjoy Thoron!\n\n\nexit: 0\n"), "{text}");
    let at = |needle: &str| text.find(needle).unwrap_or_else(|| panic!("{needle} is not in {text}"));
    // the words of setup and of the scripts it starts come in the order they were written
    assert!(at("Copying directory ") < at("\nApplying upstream patch series\n"));
    assert!(at("\nApplying upstream patch series\n") < at("apply_series.py --thorium-root "));
    assert!(at("to stderr") < at("\nApplying upstream GRD/XTB rebase\n"));
    assert!(at("sync_grd_strings.py ") < at("merge_thorium_xtb.py "));
    assert!(at("merge_thorium_xtb.py ") < at("\nCopying AVX2 build files\n"));
    assert!(
        text.contains(&format!("false {}", show(&trees.root))),
        "autocrlf off, run from the tree: {text}"
    );
    assert_eq!(read(&trees.src.join("chrome").join("deep").join("b.txt")), "chrome b");

    // the next setup drops the profile and one overlay file: git gives Chromium's own file back
    fs::remove_file(trees.root.join("src").join("chrome").join("deep").join("b.txt")).unwrap();
    pipeline::apply_upstream(&trees.root, &trees.src, "android", Some(&log)).unwrap();
    let text = read(&log);
    assert!(
        text.contains("\nCleaning files no longer published by thoron-build setup\n"),
        "{text}"
    );
    assert!(text.contains("restore --source=HEAD --worktree -- "), "{text}");
    assert_eq!(
        read(&trees.src.join("chrome").join("deep").join("b.txt")),
        "chromium's own b"
    );
    assert!(!trees
        .src
        .join("ui")
        .join("webui")
        .join("resources")
        .join("text")
        .join("thorium_version.txt")
        .exists());

    // a script that fails ends the pipeline's step with setup's last words
    write(
        &scripts.join("grd_rebase").join("sync_grd_strings.py"),
        script("sys.exit(4)"),
    );
    let failure = pipeline::apply_upstream(&trees.root, &trees.src, "android", Some(&log)).expect_err("exit 4");
    assert!(
        failure
            .message
            .starts_with("upstream setup failed (exit 111); rejected: none\n"),
        "{}",
        failure.message
    );
    assert!(
        failure
            .message
            .contains("\nthoron-build setup: command failed with exit code 4: "),
        "{}",
        failure.message
    );
}

#[test]
fn test_resume_runs_the_last_two_steps_as_setup_pys_functions_did() {
    let trees = Trees::new();
    let mut console = Fake::default();
    setup::resume(&mut console, "PY", &trees.root, &trees.src, "raspi").unwrap();
    let ran: Vec<Vec<String>> = console.runs.iter().map(|(command, _)| command.clone()).collect();
    assert_eq!(
        ran,
        usual_commands(&trees)[1..].to_vec(),
        "the string step alone, no series"
    );
    assert!(console.out.starts_with("\nApplying upstream GRD/XTB rebase\n"));
    assert!(console
        .out
        .contains("\nCopying Raspberry Pi ARM64 files\nCopying directory "));
    assert!(
        console.out.ends_with("\nRASPI\n\n"),
        "no art of upstream's own and no Done!: {}",
        console.out
    );
    assert!(
        !trees.manifest().exists(),
        "the list of the setup's files is not touched"
    );
    assert!(
        !trees.src.join("chrome").join("a.txt").exists(),
        "the overlay is not copied again"
    );

    let argv = strings(&[
        "--chromium-src",
        &show(&trees.src),
        "--thorium-root",
        &show(&trees.root),
        "--avx2",
    ]);
    let mut console = Fake::default();
    let code = setup::run_work(
        setup::Work::Resume,
        "thoron-build setup-resume",
        &argv,
        &mut console,
        None,
        &python,
        &no_env,
    );
    assert_eq!((code, console.err.as_str()), (0, ""));
    assert!(console.out.ends_with("\nCopying AVX2 build files\n") || console.out.contains("Copying AVX2 build files"));

    let mut console = Fake {
        fail: Some(("merge_thorium_xtb.py", 2)),
        ..Fake::default()
    };
    let code = setup::run_work(
        setup::Work::Resume,
        "thoron-build setup-resume",
        &argv,
        &mut console,
        None,
        &python,
        &no_env,
    );
    assert_eq!(code, 111);
    assert!(console
        .err
        .starts_with("thoron-build setup-resume: command failed with exit code 2: "));

    let mut console = Fake::default();
    let help = strings(&["--help"]);
    let code = setup::run_work(
        setup::Work::Resume,
        "thoron-build setup-resume",
        &help,
        &mut console,
        None,
        &python,
        &no_env,
    );
    assert_eq!(code, 0);
    assert!(console.out.contains("Run the last two steps of thoron-build setup"));
    assert!(!console.out.contains("For optimized LLVM builds"));
}

#[test]
fn test_ctrl_c_while_git_lists_the_stale_files_is_an_interruption() {
    let trees = Trees::new();
    trees.setup(&mut Fake::default(), "avx2").unwrap();
    let mut console = Fake {
        tracked: b"ui/webui/resources/text/thorium_version.txt\0".to_vec(),
        stop_at_capture: true,
        ..Fake::default()
    };
    // git died of the Ctrl+C: setup says it was interrupted, not that git failed, and restores nothing
    assert_eq!(trees.setup(&mut console, "default"), Err(Abort::Interrupted));
    assert_eq!(console.captures.len(), 1);
    assert!(console.runs.is_empty(), "{:?}", console.runs);
}

#[test]
fn test_a_child_that_died_of_a_signal_is_named_as_python_names_it() {
    let trees = Trees::new();
    trees.setup(&mut Fake::default(), "avx2").unwrap();
    for (code, said) in [
        (-15, "died with <Signals.SIGTERM: 15>."),
        (-24, "died with <Signals.SIGXCPU: 24>."),
        (-34, "died with <Signals.SIGRTMIN: 34>."),
        (-35, "died with unknown signal 35."),
        (-64, "died with <Signals.SIGRTMAX: 64>."),
        (128, "returned non-zero exit status 128."),
    ] {
        struct Dies(Fake, i64);
        impl Console for Dies {
            fn out(&mut self, text: &str) {
                self.0.out(text)
            }
            fn flush(&mut self) {}
            fn err(&mut self, text: &str) {
                self.0.err(text)
            }
            fn run(&mut self, command: &[String], cwd: &Path) -> io::Result<i64> {
                self.0.run(command, cwd)
            }
            fn capture(&mut self, command: &[String]) -> io::Result<(i64, Vec<u8>)> {
                self.0.captures.push(command.to_vec());
                Ok((self.1, Vec::new()))
            }
            fn which(&self, program: &str) -> Option<String> {
                self.0.which(program)
            }
        }
        let mut console = Dies(Fake::default(), code);
        let message = setup_error(setup::setup(&mut console, "PY", &trees.root, &trees.src, "default"));
        assert!(
            message.starts_with(&format!(
                "could not inspect stale files in {}: Command '[",
                show(&trees.src)
            )),
            "{message}"
        );
        assert!(message.ends_with(said), "{message}");
    }
}

#[test]
fn test_a_manifest_path_with_a_drive_in_it_is_refused_on_windows() {
    let trees = Trees::new();
    write(
        &trees.manifest(),
        "{\"version\": 1, \"files\": [\"out/thorium/C:/x/y\"]}",
    );
    let result = trees.setup(&mut Fake::default(), "default");
    if cfg!(windows) {
        assert_eq!(setup_error(result), "invalid setup manifest path: 'out/thorium/C:/x/y'");
    } else {
        // a colon is a plain character of a Linux file name
        result.unwrap();
    }
}

#[test]
fn test_moved_string_files_are_written_where_a_path_starts() {
    let moves = setup::MOVED_STRING_FILES[0].2;
    let list = "\"chromeos/chromeos_strings.grd\",\"True\"\n\
                x\tchromium-upstream:chromeos/strings/chromeos_strings_af.xtb:ID\tchromeos/strings/chromeos_strings_af.xtb\n\
                \"ash/chromeos/chromeos_strings.grd\"\n\
                \"ui/chromeos/ui_chromeos_strings.grd\"\n";
    assert_eq!(
        setup::move_paths(list, moves),
        "\"chromeos/resources/chromeos_strings.grd\",\"True\"\n\
         x\tchromium-upstream:chromeos/resources/chromeos_strings_af.xtb:ID\tchromeos/resources/chromeos_strings_af.xtb\n\
         \"ash/chromeos/chromeos_strings.grd\"\n\
         \"ui/chromeos/ui_chromeos_strings.grd\"\n"
    );
    // nothing to move: the text as it was
    assert_eq!(setup::move_paths("a,b\n", moves), "a,b\n");
}
