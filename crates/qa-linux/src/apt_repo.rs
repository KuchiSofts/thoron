// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! tools/qa/linux_apt_repo_check.py: Thoron's signed APT repository with apt itself (ROADMAP P2.10), run on
//! Windows. Its whole description is [`DOC`], the help of `thoron-qa-linux linux-apt-repo-check`; `probe` is the
//! part that runs inside the test machine, with the APT repository tool of thoron-release
//! ([`thoron_release::apt_repo`]).

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::{json, Map, Value};
use thoron_common::sha256;
use thoron_qa::args::{Kind, Opt};
use thoron_qa::error::Result;
use thoron_qa::files;
use thoron_qa::http::Server;
use thoron_qa::linux_package_check::{read, wsl_path};
use thoron_qa::process::{self, Output};
use thoron_qa::py;
use thoron_qa::wsl_test_vm as vm;
use thoron_release::apt_repo as ar;

use crate::cli;
use crate::dark_mode::named;
use crate::machine::{self, head, repr, tail};

pub use crate::texts::{APT_REPO_DOC as DOC, APT_REPO_SCRIPT as SCRIPT};

pub const STEPS: [&str; 7] = [
    "update",
    "install",
    "upgrade",
    "tampered",
    "other key",
    "expired",
    "packages",
];
pub const VARIANTS: [(&str, &str); 3] = [
    ("avx2", "linux-x64-avx2"),
    ("sse4", "linux-x64-sse4"),
    ("arm64", "linux-arm64-armv8"),
];
pub const PORT: u16 = 8098;
pub const BASE: &str = "http://127.0.0.1:8098/KuchiSofts/thoron/releases/download/";
pub const MACHINE: &str = "thoron-test-2604";

/// The programs of the Linux build that go into the machine.
pub const PROGRAMS: [&str; 1] = ["thoron-qa-linux"];

fn variant_name(variant: &str) -> &'static str {
    VARIANTS
        .iter()
        .find(|(v, _)| *v == variant)
        .map(|(_, name)| *name)
        .unwrap_or("")
}

/// `--deb avx2=<path>`: the variant and the path; the error text when it is not one.
pub fn deb_arg(text: &str) -> std::result::Result<(String, PathBuf), String> {
    let (variant, path) = text.split_once('=').unwrap_or((text, ""));
    if !VARIANTS.iter().any(|(v, _)| *v == variant) || path.is_empty() {
        return Err("--deb is avx2=<path>, sse4=<path> or arm64=<path>".into());
    }
    Ok((variant.to_string(), PathBuf::from(path)))
}

/// `dict(pairs)`: each variant once, where it first came, with the last path given for it.
pub fn by_variant(pairs: Vec<(String, PathBuf)>) -> Vec<(String, PathBuf)> {
    let mut out: Vec<(String, PathBuf)> = Vec::new();
    for (variant, path) in pairs {
        match out.iter_mut().find(|(v, _)| *v == variant) {
            Some(have) => have.1 = path,
            None => out.push((variant, path)),
        }
    }
    out
}

// ----- inside the test machine ------------------------------------------------------------------------------------

/// GitHub's way: /<owner>/<repo>/releases/download/apt/<file> answers 302 to /objects/<file>; a path with a "." or
/// ".." part is refused, as a strict server would.
pub fn serve(root: &Path) -> Result<Server> {
    let root = root.to_path_buf();
    Ok(Server::start_on(PORT, move |request, reply| {
        let prefix = "/KuchiSofts/thoron/releases/download/apt/";
        let path = request.path.as_str();
        if path.contains("/./") || path.contains("/../") {
            reply.send_response(400);
            let _ = reply.end_headers();
            return;
        }
        if let Some(rest) = path.strip_prefix(prefix) {
            reply.send_response(302);
            reply.send_header("Location", &format!("/objects/{rest}"));
            let _ = reply.end_headers();
            return;
        }
        let name = path.strip_prefix("/objects/");
        let file = root.join(name.unwrap_or(path.strip_prefix('/').unwrap_or(path)));
        match name {
            Some(name) if !name.contains('/') && file.is_file() => {
                let data = fs::read(&file).unwrap_or_default();
                reply.send_response(200);
                reply.send_header("Content-Length", &data.len().to_string());
                if reply.end_headers().is_ok() {
                    let _ = reply.write(&data);
                }
            }
            _ => {
                reply.send_response(404);
                let _ = reply.end_headers();
            }
        }
    })?)
}

/// A program's exit code and its two outputs as text.
pub struct Run {
    pub code: i64,
    pub stdout: String,
    pub stderr: String,
}

impl Run {
    fn both(&self) -> String {
        format!("{}{}", self.stdout, self.stderr)
    }
}

fn of(done: Output) -> Run {
    Run {
        code: done.code,
        stdout: String::from_utf8_lossy(&done.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&done.stderr).into_owned(),
    }
}

/// `subprocess.run(cmd, capture_output=True, text=True)`.
fn run(cmd: &[&str]) -> std::result::Result<Run, String> {
    process::run(Command::new(cmd[0]).args(&cmd[1..]), None)
        .map(of)
        .map_err(|e| named(&e))
}

/// `subprocess.run(cmd, ..., check=True)`: a CalledProcessError when it fails.
fn run_checked(cmd: &[&str]) -> std::result::Result<Run, String> {
    let done = run(cmd)?;
    if done.code != 0 {
        let words: Vec<String> = cmd.iter().map(|c| repr(c)).collect();
        return Err(format!(
            "CalledProcessError: Command '[{}]' returned non-zero exit status {}.",
            words.join(", "),
            done.code
        ));
    }
    Ok(done)
}

fn os(e: std::io::Error) -> String {
    named(&e.into())
}

fn make_private(folder: &Path) -> std::result::Result<(), String> {
    fs::create_dir_all(folder).map_err(os)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(folder, fs::Permissions::from_mode(0o700)).map_err(os)?;
    }
    Ok(())
}

fn key(home: &Path, uid: &str) -> std::result::Result<String, String> {
    make_private(home)?;
    let home_text = home.display().to_string();
    run(&[
        "gpg",
        "--homedir",
        &home_text,
        "--batch",
        "--passphrase",
        "",
        "--quick-gen-key",
        uid,
        "ed25519",
        "sign",
        "1d",
    ])?;
    let listed = run(&["gpg", "--homedir", &home_text, "--with-colons", "--list-keys"])?.stdout;
    py::splitlines(&listed)
        .into_iter()
        .find(|line| line.starts_with("fpr:"))
        .and_then(|line| line.split(':').nth(9))
        .map(String::from)
        .ok_or_else(|| "StopIteration: ".to_string())
}

/// The same package as a newer version (for the upgrade step).
fn bumped(deb: &Path, work: &Path) -> std::result::Result<PathBuf, String> {
    let tree = work.join("bump");
    files::rmtree(&tree);
    let (deb_text, tree_text) = (deb.display().to_string(), tree.display().to_string());
    run_checked(&["dpkg-deb", "-R", &deb_text, &tree_text])?;
    let control = tree.join("DEBIAN").join("control");
    let text = files::read_text(&control).map_err(os)?;
    let version = py::splitlines(&text)
        .into_iter()
        .find(|line| line.starts_with("Version:"))
        .and_then(|line| line.split_once(':'))
        .map(|(_, v)| py::strip(v).to_string())
        .ok_or_else(|| "StopIteration: ".to_string())?;
    files::write_text(
        &control,
        &text.replacen(&format!("Version: {version}"), &format!("Version: {version}.1"), 1),
    )
    .map_err(os)?;
    let name = deb
        .file_name()
        .map(|n| n.to_string_lossy().replace(".deb", "-bumped.deb"))
        .unwrap_or_default();
    let out = work.join(name);
    run_checked(&[
        "dpkg-deb",
        "-Zgzip",
        "-z1",
        "-b",
        &tree_text,
        &out.display().to_string(),
    ])?;
    files::rmtree(&tree);
    Ok(out)
}

fn first(done: &Run, words: &[&str]) -> String {
    for line in py::splitlines(&done.both()) {
        if words.iter().any(|w| line.contains(w)) {
            return head(py::strip(line), 200).to_string();
        }
    }
    format!("exit {}", done.code)
}

/// Whether a name is one `shutil.ignore_patterns("S.*", "*.lock", ".#lk*")` leaves out (GnuPG's sockets and
/// locks).
pub fn gnupg_ignored(name: &str) -> bool {
    let name = if cfg!(windows) {
        name.to_lowercase()
    } else {
        name.to_string()
    };
    let socket = if cfg!(windows) { "s." } else { "S." };
    name.starts_with(socket) || name.ends_with(".lock") || name.starts_with(".#lk")
}

/// `shutil.copytree(source, dest, ignore=ignore_patterns("S.*", "*.lock", ".#lk*"))`.
pub fn copy_gnupg(source: &Path, dest: &Path) -> std::io::Result<()> {
    fs::create_dir_all(dest)?;
    for entry in fs::read_dir(source)? {
        let entry = entry?;
        if gnupg_ignored(&entry.file_name().to_string_lossy()) {
            continue;
        }
        let (from, to) = (entry.path(), dest.join(entry.file_name()));
        if fs::metadata(&from)?.is_dir() {
            copy_gnupg(&from, &to)?;
        } else {
            files::copy2(&from, &to)?;
        }
    }
    Ok(())
}

#[cfg(unix)]
fn private_tree(path: &Path) {
    use std::os::unix::fs::PermissionsExt;
    let dir = path.is_dir();
    let _ = fs::set_permissions(path, fs::Permissions::from_mode(if dir { 0o700 } else { 0o600 }));
    if dir {
        for entry in fs::read_dir(path).into_iter().flatten().flatten() {
            private_tree(&entry.path());
        }
    }
}

#[cfg(not(unix))]
fn private_tree(_path: &Path) {}

fn copytree(source: &Path, dest: &Path) -> std::result::Result<(), String> {
    files::copytree(source, dest).map_err(os)
}

/// Every step of the check inside the test machine, as root; the results go to `out` as JSON.
pub fn probe(out: &Path, debs: &[(String, PathBuf)], real_home: Option<&Path>, real_key: Option<&str>) -> Result<u8> {
    // the machine's own disk: dpkg-deb refuses the Windows drive's permissions
    let work = PathBuf::from("/var/tmp/apt-work");
    files::rmtree(&work);
    fs::create_dir_all(&work)?;
    let mut found = Map::new();
    for step in STEPS {
        found.insert(step.into(), json!([]));
    }
    let mut notes = Map::new();
    let serve_root = work.join("serve");
    let mut server: Option<Server> = None;
    let add = |found: &mut Map<String, Value>, step: &str, issue: String| {
        if let Some(Value::Array(issues)) = found.get_mut(step) {
            issues.push(json!(issue));
        }
    };
    let done = (|| -> std::result::Result<(), String> {
        let (home, other) = (work.join("gnupg"), work.join("gnupg-other"));
        let key_of = match real_home {
            Some(real) => {
                copy_gnupg(real, &home).map_err(os)?;
                private_tree(&home);
                real_key.unwrap_or_default().to_string()
            }
            None => key(&home, "Thoron APT test <apt-test@example.org>")?,
        };
        let other_key = key(&other, "Someone else <other@example.org>")?;
        let entry = |v: &str| debs.iter().find(|(have, _)| have == v).map(|(_, p)| p.clone());
        let pairs: Vec<(PathBuf, String)> = ["avx2", "sse4", "arm64"]
            .iter()
            .filter_map(|v| entry(v).map(|p| (p, variant_name(v).to_string())))
            .collect();
        let make = |folder: PathBuf,
                    gnupg: &Path,
                    fpr: &str,
                    entries: &[(PathBuf, String)],
                    valid_days: i64,
                    at: Option<i64>|
         -> std::result::Result<PathBuf, String> {
            files::rmtree(&folder);
            ar::build(entries, &folder, gnupg, fpr, valid_days, at).map_err(|e| format!("AptError: {e}"))?;
            Ok(folder)
        };
        let good = make(
            work.join("repo-good"),
            &home,
            &key_of,
            &pairs,
            ar::DEFAULT_VALID_DAYS,
            None,
        )?;
        copytree(&good, &serve_root)?;
        server = Some(serve(&serve_root).map_err(|e| named(&e))?);
        fs::write(ar::KEYRING_PATH, fs::read(good.join(ar::KEYRING)).map_err(os)?).map_err(os)?;
        let sources = ar::sources_text("KuchiSofts/thoron")
            .replace("https://github.com/KuchiSofts/thoron/releases/download/", BASE);
        files::write_text(Path::new("/etc/apt/sources.list.d/thoron.sources"), &sources).map_err(os)?;
        let update = || run(&["apt-get", "update", "-o", "Acquire::Retries=0"]);
        let serve_folder = |folder: &Path| -> std::result::Result<(), String> {
            for f in fs::read_dir(&serve_root).map_err(os)? {
                fs::remove_file(f.map_err(os)?.path()).map_err(os)?;
            }
            for f in fs::read_dir(folder).map_err(os)? {
                let f = f.map_err(os)?;
                files::copy2(&f.path(), &serve_root.join(f.file_name())).map_err(os)?;
            }
            Ok(())
        };

        // update
        let done = update()?;
        let policy = run(&["apt-cache", "policy", "thoron-browser", "thoron-browser-sse4"])?.stdout;
        notes.insert(
            "update".into(),
            json!(head(&py::strip(&policy).replace('\n', " | "), 300)),
        );
        let both = done.both();
        if done.code != 0 || both.contains("W:") && both.contains("thoron") {
            add(
                &mut found,
                "update",
                format!("apt-get update: {} {}", done.code, tail(&both, 400)),
            );
        }
        if !policy.contains("thoron-browser-sse4:") || policy.contains("Candidate: (none)") {
            add(
                &mut found,
                "update",
                format!("the repository's packages are not listed: {}", tail(&policy, 300)),
            );
        }

        // install
        let done = run(&["apt-get", "install", "-y", "-q", "thoron-browser-sse4"])?;
        let status = run(&[
            "dpkg-query",
            "-W",
            "-f",
            "${Package} ${Version} ${Status}\\n",
            "thoron-browser-sse4",
            "thoron-browser",
        ])?
        .stdout;
        notes.insert("install".into(), json!(py::strip(&status).replace('\n', " | ")));
        if done.code != 0 || !status.contains("thoron-browser-sse4") || !status.contains("install ok installed") {
            add(
                &mut found,
                "install",
                format!("not installed: {} {}", done.code, tail(&done.both(), 400)),
            );
        }

        // upgrade
        let mut newer = Vec::new();
        for v in ["avx2", "sse4"] {
            if let Some(path) = entry(v) {
                newer.push((bumped(&path, &work)?, variant_name(v).to_string()));
            }
        }
        let repo_newer = make(
            work.join("repo-newer"),
            &home,
            &key_of,
            &newer,
            ar::DEFAULT_VALID_DAYS,
            None,
        )?;
        serve_folder(&repo_newer)?;
        update()?;
        let done = run(&["apt-get", "upgrade", "-y", "-q"])?;
        let status = run(&[
            "dpkg-query",
            "-W",
            "-f",
            "${Package} ${Version} ${db:Status-Abbrev}\\n",
            "thoron-browser-sse4",
            "thoron-browser",
        ])?
        .stdout;
        notes.insert("upgrade".into(), json!(py::strip(&status).replace('\n', " | ")));
        let mut lines: Vec<(String, String)> = Vec::new();
        for line in py::splitlines(&status) {
            if py::strip(line).is_empty() {
                continue;
            }
            let name = py::split(line).first().map(|s| s.to_string()).unwrap_or_default();
            match lines.iter_mut().find(|(n, _)| *n == name) {
                Some(have) => have.1 = line.to_string(),
                None => lines.push((name, line.to_string())),
            }
        }
        let line_of = |name: &str| {
            lines
                .iter()
                .find(|(n, _)| n == name)
                .map(|(_, l)| l.clone())
                .unwrap_or_default()
        };
        let sse4 = line_of("thoron-browser-sse4");
        let words = py::split(&sse4);
        if words.len() < 2 || !words[1].ends_with(".1") || !sse4.contains("ii") {
            add(
                &mut found,
                "upgrade",
                format!(
                    "the SSE4.2 build was not upgraded: {status} {}",
                    tail(&done.stdout, 300)
                ),
            );
        }
        if line_of("thoron-browser").contains("ii") {
            add(&mut found, "upgrade", "the AVX2 build came in on the upgrade".into());
        }

        // tampered: one hash in InRelease changed
        let tampered = work.join("repo-tampered");
        copytree(&repo_newer, &tampered)?;
        let text = files::read_text(&tampered.join("InRelease")).map_err(os)?;
        let h = sha256::hex(&sha256::digest(&fs::read(tampered.join("Packages")).map_err(os)?));
        let changed = format!("{}{}", &h[..h.len() - 1], if !h.ends_with('0') { "0" } else { "1" });
        files::write_text(&tampered.join("InRelease"), &text.replacen(&h, &changed, 1)).map_err(os)?;
        serve_folder(&tampered)?;
        let done = update()?;
        notes.insert(
            "tampered".into(),
            json!(first(&done, &["BADSIG", "signatures were invalid", "not signed"])),
        );
        if done.code == 0 && !done.both().contains("BADSIG") {
            add(
                &mut found,
                "tampered",
                format!("a changed InRelease was taken: {}", tail(&done.both(), 300)),
            );
        }

        // other key
        let other_repo = make(
            work.join("repo-other"),
            &other,
            &other_key,
            &newer,
            ar::DEFAULT_VALID_DAYS,
            None,
        )?;
        serve_folder(&other_repo)?;
        let done = update()?;
        notes.insert(
            "other key".into(),
            json!(first(
                &done,
                &["NO_PUBKEY", "not signed", "signatures couldn't be verified"]
            )),
        );
        if done.code == 0 && !done.both().contains("NO_PUBKEY") {
            add(
                &mut found,
                "other key",
                format!("another key's index was taken: {}", tail(&done.both(), 300)),
            );
        }

        // expired
        let three_days_ago = py::time() as i64 - 3 * 86400;
        let expired = make(
            work.join("repo-expired"),
            &home,
            &key_of,
            &newer,
            1,
            Some(three_days_ago),
        )?;
        serve_folder(&expired)?;
        let done = update()?;
        let words = ["expired", "no longer valid", "Valid-Until"];
        notes.insert("expired".into(), json!(first(&done, &words)));
        let text = done.both();
        if !words.iter().any(|w| text.contains(w)) {
            add(
                &mut found,
                "expired",
                format!("an expired index was taken: {}", tail(&text, 300)),
            );
        }

        // packages: the list changed, InRelease as it was
        let changed = work.join("repo-packages");
        copytree(&repo_newer, &changed)?;
        let packages = fs::read(changed.join("Packages")).map_err(os)?;
        let at = packages.windows(9).position(|w| w == b"Priority:");
        let mut edited = packages.clone();
        if let Some(at) = at {
            edited.splice(at..at + 9, b"Priority: ".iter().copied());
        }
        fs::write(changed.join("Packages"), edited).map_err(os)?;
        fs::remove_file(changed.join("Packages.gz")).map_err(os)?;
        serve_folder(&changed)?;
        run(&["apt-get", "clean"])?;
        files::rmtree(Path::new("/var/lib/apt/lists"));
        fs::create_dir_all("/var/lib/apt/lists/partial").map_err(os)?;
        let done = update()?;
        notes.insert(
            "packages".into(),
            json!(first(
                &done,
                &["Hash Sum mismatch", "File has unexpected size", "mismatch"]
            )),
        );
        let text = done.both();
        if !text.contains("mismatch") && !text.contains("unexpected size") {
            add(
                &mut found,
                "packages",
                format!("a changed package list was taken: {}", tail(&text, 300)),
            );
        }
        Ok(())
    })();
    if let Err(why) = done {
        // the reason goes into the results; the host reads it
        let errors = found.entry("error").or_insert_with(|| json!([]));
        if let Value::Array(errors) = errors {
            errors.push(json!(why));
        }
    }
    if let Some(mut server) = server {
        server.shutdown();
    }
    if real_home.is_some() {
        let _ = process::run(
            Command::new("gpgconf")
                .arg("--homedir")
                .arg(work.join("gnupg"))
                .args(["--kill", "all"]),
            None,
        );
        files::rmtree(&work);
    }
    files::write_text(out, &py::dumps(&json!({"problems": found, "notes": notes})))?;
    Ok(0)
}

// ----- on Windows -------------------------------------------------------------------------------------------------

/// One machine: put back to its clean state, the repository made and checked by the probe inside it.
pub fn run_machine(
    name: &str,
    root: &Path,
    work: &Path,
    debs: &[(String, PathBuf)],
    gnupg_home: Option<&Path>,
    key: Option<&str>,
    linux_tools: &Path,
) -> Result<Value> {
    vm::restore(root, name)?;
    let folder = work.join(name);
    machine::remove_writable(&folder)?;
    machine::make(&folder)?;
    fs::write(folder.join("check.sh"), SCRIPT)?;
    let tools = folder.join("tools");
    machine::linux_tools(linux_tools, &tools, &PROGRAMS)?;
    let mut args = vec![
        "bash".to_string(),
        wsl_path(&folder.join("check.sh"))?,
        wsl_path(&folder)?,
        wsl_path(&tools)?,
    ];
    for (variant, path) in debs {
        args.push(format!("--deb={variant}={}", wsl_path(path)?));
    }
    let real = folder.join("gnupg-real");
    if let Some(home) = gnupg_home {
        copy_gnupg(home, &real)?;
        args.push(format!("--real-home={}", wsl_path(&real)?));
        args.push(format!("--real-key={}", key.unwrap_or_default()));
    }
    let done = machine::as_root(name, &args, 5400.0);
    if gnupg_home.is_some() {
        thoron_key_ceremony::wipe(&real);
    }
    machine::keep(&folder.join("run-output.txt"), &done?)?;
    let out = folder.join("out");
    let text = read(&out, "probe.json");
    match py::loads(if text.is_empty() { "{}" } else { &text }) {
        Ok(found) if py::truthy(&found) => Ok(found),
        Ok(_) => Ok(json!({"problems": {"probe": [tail(&read(&out, "probe.txt"), 400)]}})),
        Err(_) => Ok(json!({"problems": {"probe": ["the probe's results are not readable"]}})),
    }
}

/// The command line.
pub struct Options {
    pub debs: Vec<(String, PathBuf)>,
    pub root: PathBuf,
    pub work: PathBuf,
    pub machine: String,
    pub gnupg_home: Option<PathBuf>,
    pub key: Option<String>,
    pub linux_tools: PathBuf,
}

pub fn main(a: &Options, out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    let debs: Vec<(String, PathBuf)> = a.debs.iter().map(|(v, p)| (v.clone(), machine::resolve(p))).collect();
    let home = a.gnupg_home.as_deref().map(machine::resolve);
    let found = run_machine(
        &a.machine,
        &a.root,
        &machine::resolve(&a.work),
        &debs,
        home.as_deref(),
        a.key.as_deref(),
        &a.linux_tools,
    );
    let found = match found {
        Ok(found) => found,
        Err(e) => return machine::stopped(err, &e),
    };
    let mut failed = 0;
    let notes = found.get("notes").cloned().unwrap_or_else(|| json!({}));
    for (step, issues) in found.get("problems").and_then(Value::as_object).into_iter().flatten() {
        let issues = issues.as_array().cloned().unwrap_or_default();
        let note = notes.get(step).map(py::str).unwrap_or_default();
        let _ = writeln!(
            out,
            "{}  {step}: {}",
            if issues.is_empty() { "PASS" } else { "FAIL" },
            head(&note, 150)
        );
        for issue in &issues {
            let _ = writeln!(out, "      {}", py::str(issue));
        }
        failed += issues.len();
    }
    machine::verdict(out, "LINUX APT REPO CHECK", failed)
}

fn debs_of(
    prog: &str,
    usage: &str,
    texts: Vec<String>,
    err: &mut dyn Write,
) -> std::result::Result<Vec<(String, PathBuf)>, u8> {
    let mut pairs = Vec::new();
    for text in texts {
        match deb_arg(&text) {
            Ok(pair) => pairs.push(pair),
            Err(why) => return Err(cli::error(usage, prog, &format!("argument --deb: {why}"), err)),
        }
    }
    Ok(pairs)
}

pub fn cli(argv: &[String], out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    let opts = [
        Opt::new("--deb", Kind::List),
        Opt::new("--root", Kind::Text),
        Opt::new("--work", Kind::Text),
        Opt::new("--machine", Kind::Text),
        Opt::new("--gnupg-home", Kind::Text).help("sign with this unlocked key instead of a throwaway one"),
        Opt::new("--key", Kind::Text).help("with --gnupg-home: the key's fingerprint"),
        Opt::new("--linux-tools", Kind::Text).help(cli::LINUX_TOOLS),
    ];
    let probe_opts = [
        Opt::new("--tools", Kind::Text).required(),
        Opt::new("--out", Kind::Text).required(),
        Opt::new("--deb", Kind::List).required(),
        Opt::new("--real-home", Kind::Text),
        Opt::new("--real-key", Kind::Text),
    ];
    let prog = format!("{} linux-apt-repo-check", cli::PROGRAM);
    let description = cli::doc(DOC, "linux_apt_repo_check", "linux-apt-repo-check");
    let (a, is_probe) = match cli::parse_with_probe(&prog, &description, &opts, &probe_opts, argv, out, err) {
        Ok(parsed) => parsed,
        Err(code) => return code,
    };
    let path = |name: &str| PathBuf::from(a.text(name).unwrap_or_default());
    if is_probe {
        let sub = format!("{prog} probe");
        let usage = thoron_qa::args::usage(&sub, &probe_opts, None);
        let debs = match debs_of(&sub, &usage, a.list("--deb"), err) {
            Ok(debs) => by_variant(debs),
            Err(code) => return code,
        };
        let real = a.text("--real-home").map(PathBuf::from);
        return probe(&path("--out"), &debs, real.as_deref(), a.text("--real-key"))
            .unwrap_or_else(|e| machine::stopped(err, &e));
    }
    let usage = cli::usage_with_probe(&prog, &opts);
    let debs = match debs_of(&prog, &usage, a.list("--deb"), err) {
        Ok(debs) => by_variant(debs),
        Err(code) => return code,
    };
    if debs.is_empty() || a.text("--root").is_none() || a.text("--work").is_none() || a.text("--linux-tools").is_none()
    {
        return cli::error(&usage, &prog, "--deb, --root, --work and --linux-tools are needed", err);
    }
    if a.text("--gnupg-home").is_none() != a.text("--key").is_none() {
        return cli::error(&usage, &prog, "--gnupg-home and --key go together", err);
    }
    let options = Options {
        debs,
        root: path("--root"),
        work: path("--work"),
        machine: a.text("--machine").unwrap_or(MACHINE).to_string(),
        gnupg_home: a.text("--gnupg-home").map(PathBuf::from),
        key: a.text("--key").map(String::from),
        linux_tools: path("--linux-tools"),
    };
    main(&options, out, err)
}
