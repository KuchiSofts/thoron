// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! `thoron-qa-linux linux-apparmor-vm-check`: Thoron's sandbox under AppArmor on a real Ubuntu kernel (ROADMAP S.5,
//! D.2), run on Windows. Its whole description, its help, is [`DOC`]. The test machine serves the VM with
//! `thoron-qa-linux http-server`, and the VM reads chrome://sandbox with `thoron-qa cdp`, both of the Linux build of
//! the tools (Python's http.server and the Python CDP tool were used there).

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use base64::Engine;
use regex::Regex;
use thoron_common::pyargs::{Kind, Opt};
use thoron_common::pyjson::{Map, Value};
use thoron_common::tar;
use thoron_qa::error::{Error, Result};
use thoron_qa::files;
use thoron_qa::linux_package_check::{read, sandbox_on, wsl_path};
use thoron_qa::py;
use thoron_qa::wsl_test_vm as vm;
use thoron_release::apt_repo;

use crate::cli;
use crate::machine::{self, push, repr, tail, Steps};

pub use crate::texts::{
    APPARMOR_DOC as DOC, APPARMOR_HOST_SCRIPT as HOST_SCRIPT, APPARMOR_META_DATA as META_DATA,
    APPARMOR_USER_DATA as USER_DATA, APPARMOR_VM_SCRIPT as VM_SCRIPT,
};

pub const STEPS: [&str; 4] = ["system", "deb", "portable", "readme"];
pub const IMAGE_URL: &str = "https://cloud-images.ubuntu.com/noble/current";
pub const IMAGE: &str = "noble-server-cloudimg-amd64.img";
pub const BEGIN: &str = "=====THORON-RESULTS-BEGIN=====";
pub const END: &str = "=====THORON-RESULTS-END=====";
pub const MACHINE: &str = "thoron-test-2404";

/// The programs of the Linux build that go into the machine (and from there into the VM).
pub const PROGRAMS: [&str; 2] = ["thoron-qa", "thoron-qa-linux"];

/// The files the VM sent on its second serial port (a gzipped tar in base64 between the markers), by name.
pub fn results(serial: &str) -> Result<Map> {
    let mut out = Map::new();
    if !serial.contains(BEGIN) || !serial.contains(END) {
        return Ok(out);
    }
    let body = serial.split_once(BEGIN).map(|(_, b)| b).unwrap_or("");
    let body = body.split_once(END).map(|(b, _)| b).unwrap_or(body);
    static B64: OnceLock<Regex> = OnceLock::new();
    let b64 = B64.get_or_init(|| Regex::new("[A-Za-z0-9+/=]+").expect("a fixed pattern"));
    let joined: String = b64.find_iter(body).map(|m| m.as_str()).collect();
    let packed = base64::engine::general_purpose::STANDARD
        .decode(joined)
        .map_err(|e| Error::Value(e.to_string()))?;
    // gzip read with zlib's checks (thoron-common's)
    let read = thoron_common::py_gzip::decompress(&packed);
    if let Some(stop) = read.stop {
        return Err(Error::Value(format!("not a gzip file: {}", stop.text())));
    }
    let data = read.data;
    for (item, bytes) in tar::members(&data).map_err(|e| Error::Value(e.to_string()))? {
        let name = item.name.trim_start_matches(['.', '/']).to_string();
        if item.is_file() && !name.contains('/') {
            out.insert(name.into(), Value::from(String::from_utf8_lossy(bytes).into_owned()));
        }
    }
    Ok(out)
}

fn text<'a>(found: &'a Map, name: &str) -> &'a str {
    found.get(name).and_then(Value::as_str).unwrap_or("")
}

/// What failed, by step.
pub fn problems(found: &Map) -> Steps {
    let mut out = machine::steps(&STEPS);
    let system = text(found, "system.txt");
    if !system.contains("restrict=1") {
        push(
            &mut out,
            "system",
            format!(
                "the kernel does not restrict user namespaces: {}",
                repr(py::strip(system))
            ),
        );
    }
    if !system.contains("enabled=Yes") {
        push(
            &mut out,
            "system",
            format!("AppArmor is not on: {}", repr(py::strip(system))),
        );
    }
    if py::strip(text(found, "install_exit")) != "0" {
        push(
            &mut out,
            "deb",
            format!("the .deb did not install: {}", tail(text(found, "apt.txt"), 300)),
        );
    }
    if !text(found, "aa-status.txt").contains("thoron-browser") {
        push(&mut out, "deb", "the profile thoron-browser is not loaded");
    }
    machine::extend(&mut out, "deb", sandbox_on(text(found, "sandbox-deb.txt")));
    let said = text(found, "portable-stderr.txt");
    if !said.contains("AppArmor profile") {
        push(
            &mut out,
            "portable",
            format!("the launcher did not say what to do: {}", repr(tail(said, 300))),
        );
    }
    if text(found, "portable-stdout.txt").contains("<html") || py::strip(text(found, "portable_exit")) == "0" {
        push(&mut out, "portable", "the browser ran without its sandbox");
    }
    if py::strip(text(found, "parser_exit")) != "0" {
        push(
            &mut out,
            "readme",
            format!(
                "the README's profile did not load: {}",
                repr(tail(text(found, "parser.txt"), 300))
            ),
        );
    }
    machine::extend(&mut out, "readme", sandbox_on(text(found, "sandbox-readme.txt")));
    out
}

/// The release's sandbox evidence (thoron-release's `sandbox_evidence_problems`, platform linux), with the
/// SHA-256 of the browser binary the .deb installs (ROADMAP Q.16).
pub fn evidence_text(found: &Map, version: &str, binary_sha256: &str, failed: usize) -> String {
    let part = |title: &str, name: &str, lines: usize| -> String {
        let kept: Vec<&str> = py::splitlines(text(found, name)).into_iter().take(lines).collect();
        format!("== {title}\n{}\n", kept.join("\n"))
    };
    let verdict = if failed == 0 {
        "PASSED".to_string()
    } else {
        format!("FAILED ({failed} problem(s))")
    };
    format!("Sandbox on (linux/{version}) under AppArmor, Ubuntu's own kernel in a VM\n")
        + &part("the system", "system.txt", 40)
        + &part("the .deb's chrome://sandbox", "sandbox-deb.txt", 40)
        + &part(
            "the portable copy without a profile (it must refuse)",
            "portable-stderr.txt",
            4,
        )
        + &part(
            "the portable copy with the README's profile: chrome://sandbox",
            "sandbox-readme.txt",
            40,
        )
        + &format!("{}\n", thoron_qa::binary::line(binary_sha256))
        + &format!("LINUX SANDBOX CHECK: {verdict}\n")
}

/// The machine's folder: its scripts, the VM's cloud-init data and the Linux tools.
pub fn prepare(folder: &Path, linux_tools: &Path) -> Result<()> {
    machine::remove_writable(folder)?;
    machine::make(folder)?;
    let host = HOST_SCRIPT
        .replace("@@IMAGE_URL@@", IMAGE_URL)
        .replace("@@IMAGE@@", IMAGE);
    fs::write(folder.join("host.sh"), vm::waiting_for_dpkg_lock(&host))?;
    fs::write(
        folder.join("vm-check.sh"),
        vm::waiting_for_dpkg_lock(&VM_SCRIPT.replace("@@BEGIN@@", BEGIN).replace("@@END@@", END)),
    )?;
    fs::write(folder.join("user-data"), USER_DATA)?;
    fs::write(folder.join("meta-data"), META_DATA)?;
    machine::linux_tools(linux_tools, &folder.join("tools"), &PROGRAMS)
}

/// One machine: put back to its clean state, Ubuntu's cloud image booted in QEMU inside it, the VM's results.
pub fn run_machine(
    name: &str,
    root: &Path,
    work: &Path,
    deb: &Path,
    archive: &Path,
    linux_tools: &Path,
) -> Result<(Steps, Map)> {
    vm::restore(root, name)?;
    let folder = work.join(name);
    prepare(&folder, linux_tools)?;
    let tools = folder.join("tools");
    let cache = root.join("images");
    let args = vec![
        "bash".to_string(),
        wsl_path(&folder.join("host.sh"))?,
        wsl_path(&folder)?,
        wsl_path(deb)?,
        wsl_path(archive)?,
        wsl_path(&tools)?,
        wsl_path(&cache)?,
    ];
    let done = machine::as_root(name, &args, 10800.0)?;
    machine::keep(&folder.join("run-output.txt"), &done)?;
    let out = folder.join("out");
    for (step, file) in [
        ("host deps", "host_deps_exit"),
        ("image signature", "gpgv_exit"),
        ("image", "image_exit"),
    ] {
        if read(&out, file) != "0" {
            let issue = format!("{file} is {}", repr(&read(&out, file)));
            return Ok((vec![(step.into(), vec![issue])], Map::new()));
        }
    }
    let found = results(&read(&out, "results.txt"))?;
    if found.is_empty() {
        let console = read(&out, "console.txt");
        let issue = format!(
            "the VM sent no results (exit {}): {}",
            repr(&read(&out, "qemu_exit")),
            tail(&console, 500)
        );
        return Ok((vec![("vm".into(), vec![issue])], Map::new()));
    }
    files::write_text(
        &folder.join("results.json"),
        &py::dumps_indent(&Value::Map(found.clone()), 1),
    )?;
    Ok((problems(&found), found))
}

/// The version of a .deb as a release names it (no revision, no epoch).
pub fn deb_version(deb: &Path) -> Result<String> {
    let fields = apt_repo::control_of(&fs::read(deb)?).map_err(|e| Error::Value(e.to_string()))?;
    let version = fields
        .iter()
        .rev()
        .find(|(name, _)| name == "Version")
        .map(|(_, v)| v.clone())
        .ok_or_else(|| Error::key("Version"))?;
    let base = version.split('-').next().unwrap_or("");
    Ok(base.rsplit(':').next().unwrap_or("").to_string())
}

/// The command line.
pub struct Options {
    pub deb: PathBuf,
    pub archive: PathBuf,
    pub root: PathBuf,
    pub work: PathBuf,
    pub machine: String,
    pub evidence: Option<PathBuf>,
    pub linux_tools: PathBuf,
}

pub fn main(a: &Options, out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    let found = run_machine(
        &a.machine,
        &a.root,
        &machine::resolve(&a.work),
        &machine::resolve(&a.deb),
        &machine::resolve(&a.archive),
        &a.linux_tools,
    );
    let (steps, found) = match found {
        Ok(found) => found,
        Err(e) => return machine::stopped(err, &e),
    };
    let failed = machine::print_steps(out, &steps);
    let system = text(&found, "system.txt");
    if !system.is_empty() {
        let _ = writeln!(out, "VM: {}", py::split(system).join(" "));
    }
    let code = machine::verdict(out, "LINUX APPARMOR VM CHECK", failed);
    if let (Some(evidence), false) = (&a.evidence, found.is_empty()) {
        // the binary that ran in the VM is the one the .deb installs (ROADMAP Q.16)
        let binary = thoron_qa::binary::deb_binary_sha256(&machine::resolve(&a.deb));
        let written = deb_version(&a.deb).and_then(|version| {
            Ok(files::write_text(
                evidence,
                &evidence_text(&found, &version, &binary, failed),
            )?)
        });
        if let Err(e) = written {
            return machine::stopped(err, &e);
        }
        let _ = writeln!(out, "evidence: {}", evidence.display());
    }
    code
}

pub fn cli(argv: &[String], out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    let opts = [
        Opt::new("--deb", Kind::Text).required(),
        Opt::new("--archive", Kind::Text).required(),
        Opt::new("--root", Kind::Text).required(),
        Opt::new("--work", Kind::Text).required(),
        Opt::new("--machine", Kind::Text),
        Opt::new("--evidence", Kind::Text).help("write the release's sandbox evidence (ROADMAP S.5) here"),
        Opt::new("--linux-tools", Kind::Text).required().help(cli::LINUX_TOOLS),
    ];
    let prog = format!("{} linux-apparmor-vm-check", cli::PROGRAM);
    let a = match cli::parse(&prog, DOC, &opts, argv, out, err) {
        Ok(a) => a,
        Err(code) => return code,
    };
    let path = |name: &str| PathBuf::from(a.get(name).unwrap_or_default());
    let options = Options {
        deb: path("--deb"),
        archive: path("--archive"),
        root: path("--root"),
        work: path("--work"),
        machine: a.get("--machine").unwrap_or(MACHINE).to_string(),
        evidence: a.get("--evidence").map(PathBuf::from),
        linux_tools: path("--linux-tools"),
    };
    main(&options, out, err)
}
