// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! `thoron-qa sandbox-install-check`: Thoron's installer on a clean Windows, in Windows Sandbox (ROADMAP P2.8,
//! Q.6): install, first start, uninstall. Its whole description is [`SANDBOX_INSTALL_DOC`], the help of
//! `thoron-qa sandbox-install-check`.
//!
//! The Sandbox runs no PowerShell script: the check copies in `thoron-qa-sandbox-inside` from `--tools`, and the
//! Sandbox starts its [`LOGON`] command at logon (thoron-qa-sandbox's install_logon, which does what run.ps1 did).
//!
//! The Sandbox checks share [`wsb`] (the Sandbox's configuration), [`read_results`], [`close_sandbox`],
//! [`SANDBOX`], [`INSIDE`] and the program inside ([`INSIDE_PROGRAM`], [`TOOLS_INSIDE`]); the findings of a run are
//! a JSON object, read here as Python reads it.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;

use thoron_common::pyjson::{json, Map, Value};

use crate::error::Result;
use crate::files;
use crate::py;

pub use crate::texts::SANDBOX_INSTALL_DOC;

/// Where the shared folders are inside the Sandbox.
pub const INSIDE: &str = r"C:\ThoronTest";
pub const SANDBOX: &str = r"C:\Windows\System32\WindowsSandbox.exe";
/// The program that runs inside the Sandbox in place of PowerShell and Python (built by thoron-qa-sandbox).
pub const INSIDE_PROGRAM: &str = "thoron-qa-sandbox-inside";
/// Its cargo package.
pub const INSIDE_PACKAGE: &str = "thoron-qa-sandbox";
/// Where the programs copied in are, inside the Sandbox (`<work>\in\tools` on the PC).
pub const TOOLS_INSIDE: &str = r"C:\ThoronTest\in\tools";
/// The help of `--tools`.
pub const TOOLS_HELP: &str =
    "the folder of Thoron's Rust programs as built (cargo build --release: target\\release); default: the folder \
     of this program";
/// The command of the program inside that does this check's steps (run.ps1 was).
pub const LOGON: &str = "install-logon";
/// Setup turns every successful install (first, repair, update, in-use update) into exit 0
/// (InstallUtil::GetInstallReturnCode) and keeps the status itself in the registry as InstallerError
/// (chrome/installer/util/util_constants.h); the uninstaller ends with the status.
pub const INSTALL_OK: [i64; 1] = [0];
pub const UNINSTALL_SUCCESSFUL: i64 = 19;
pub const IN_USE_UPDATED: i64 = 30;
pub const NEW_VERSION_UPDATED: i64 = 2;
/// ThoronSetup --scheduled ends with 4 when it cannot reach the releases (the Sandbox has no network): it took
/// the user's update setting as automatic and the copy as a per-user one, and went for the manifest.
pub const SCHEDULED_NO_NETWORK: &str = "4";

/// The file types the installer gives a ProgID and an icon of their own (ROADMAP B.5, ks-file-type-icons.patch):
/// extension, ProgID, and the index of the type's icon in thoron.exe.
pub const FILE_TYPES: [(&str, &str, i64); 6] = [
    (".shtml", "ThoronSHT", 7),
    (".xht", "ThoronXHT", 8),
    (".xhtml", "ThoronXHT", 8),
    (".mhtml", "ThoronMHT", 9),
    (".svg", "ThoronSVG", 10),
    (".webp", "ThoronWEBP", 11),
];

/// The findings of a run, as the script saved them.
pub type Results = Map;
/// What each step found wrong, by step, in the order the steps run.
pub type Problems = Vec<(String, Vec<String>)>;

/// `xml.sax.saxutils.escape`: &, < and >.
pub fn escape(text: &str) -> String {
    text.replace('&', "&amp;").replace('>', "&gt;").replace('<', "&lt;")
}

/// This check's configuration: [`wsb`] with the program inside started at logon ([`LOGON`]).
pub fn install_wsb(work: &Path) -> String {
    wsb(work, &format!("{TOOLS_INSIDE}\\{INSIDE_PROGRAM}.exe {LOGON}"))
}

/// The Sandbox's configuration: no network, no GPU, the two shared folders, `command` at logon (a command of the
/// program inside, each check its own).
pub fn wsb(work: &Path, command: &str) -> String {
    let folders: String = ["in", "out"]
        .iter()
        .map(|name| {
            format!(
                "<MappedFolder><HostFolder>{}</HostFolder><SandboxFolder>{INSIDE}\\{name}</SandboxFolder>\
                 <ReadOnly>{}</ReadOnly></MappedFolder>",
                escape(&files::py_path(&work.join(name))),
                if *name == "in" { "true" } else { "false" }
            )
        })
        .collect();
    format!(
        "<Configuration><VGpu>Disable</VGpu><Networking>Disable</Networking><MemoryInMB>4096</MemoryInMB>\
         <ClipboardRedirection>Disable</ClipboardRedirection><PrinterRedirection>Disable</PrinterRedirection>\
         <MappedFolders>{folders}</MappedFolders><LogonCommand><Command>{}</Command></LogonCommand></Configuration>",
        escape(command)
    )
}

/// `_folders()`: a list of folder names as the script saved it (PowerShell can turn a list of one into a string).
pub fn folders(value: Option<&Value>) -> Vec<Value> {
    match value {
        Some(Value::Str(s)) => vec![Value::Str(s.clone())],
        Some(Value::List(items)) => items.clone(),
        Some(Value::Map(map)) => map.keys().map(|k| Value::Str(k.clone())).collect(),
        _ => Vec::new(),
    }
}

fn get<'a>(r: &'a Results, key: &str) -> Option<&'a Value> {
    r.get(key)
}

fn ok_install(value: Option<&Value>) -> bool {
    INSTALL_OK.iter().any(|ok| py::eq_of(value, &json!(ok)))
}

/// What each step found wrong, by step.
pub fn problems(r: &Results) -> Problems {
    let mut install = Vec::new();
    let mut start = Vec::new();
    let task = if r.contains_key("task") {
        Some(task_problems(r))
    } else {
        None
    };
    if py::truthy_of(get(r, "error")) {
        install.push(format!("the script stopped: {}", py::str_of(get(r, "error"))));
    }
    if !ok_install(get(r, "install_exit")) {
        install.push(format!(
            "the installer ended with {}",
            py::str_of(get(r, "install_exit"))
        ));
    }
    if !py::truthy_of(get(r, "program")) {
        install.push("no thoron.exe was installed".into());
    }
    if folders(get(r, "version_folders")).len() != 1 {
        install.push(format!("version folders: {}", py::str_of(get(r, "version_folders"))));
    }
    if !py::truthy_of(get(r, "entry")) {
        install.push("no entry among the installed programs".into());
    }
    if !py::truthy_of(get(r, "started")) {
        start.push("Thoron did not start".into());
    } else if !py::truthy_of(get(r, "window")) {
        start.push("Thoron started without a window".into());
    } else if !py::truthy_of(get(r, "closed_by_itself")) {
        start.push("Thoron did not close within 30 s of closing its window".into());
    }
    if !py::truthy_of(get(r, "profile")) {
        start.push("no profile was made".into());
    }
    // in the order the steps run; the task step runs between install and start (P3.10)
    let mut out: Problems = vec![("install".into(), install)];
    if r.contains_key("file_types") {
        out.push(("file types".into(), file_type_problems(r)));
    }
    if let Some(task) = task {
        out.push(("task".into(), task));
    }
    out.push(("start".into(), start));
    if r.keys().any(|k| k.starts_with("delta_")) {
        out.push(("delta".into(), delta_problems(r)));
    }
    if r.keys().any(|k| k.starts_with("update_")) {
        out.push(("update".into(), update_problems(r)));
    }
    let mut uninstall = Vec::new();
    if !py::truthy_of(get(r, "setup_found")) {
        uninstall.push("no uninstaller (setup.exe) next to the program".into());
    } else if !py::eq_of(get(r, "uninstall_exit"), &json!(UNINSTALL_SUCCESSFUL)) {
        uninstall.push(format!(
            "the uninstaller ended with {}",
            py::str_of(get(r, "uninstall_exit"))
        ));
    }
    if py::truthy_of(get(r, "program_after")) {
        uninstall.push("thoron.exe is still there".into());
    }
    if py::truthy_of(get(r, "entry_after")) {
        uninstall.push("the entry among the installed programs is still there".into());
    }
    if !py::truthy_of(get(r, "profile_after")) || !py::truthy_of(get(r, "local_state_after")) {
        uninstall.push("the profile was not kept".into());
    }
    if !py::truthy_of(get(r, "snapshots_after")) {
        uninstall.push("the profile snapshots were not kept".into());
    }
    out.push(("uninstall".into(), uninstall));
    out
}

/// What the file types' registration showed wrong (B.5): after install, each type's ProgID shows the type's icon
/// of thoron.exe and is offered for the type; after uninstall, neither is left.
pub fn file_type_problems(r: &Results) -> Vec<String> {
    let mut out = Vec::new();
    for (extension, prog_id, index) in FILE_TYPES {
        let installed = field(get(r, "file_types"), extension);
        let icon = field_text(installed, "icon", "");
        if !icon.to_lowercase().ends_with(&format!("\\thoron.exe,{index}")) {
            out.push(format!("{prog_id}'s icon is {icon:?}, not thoron.exe's icon {index}"));
        }
        if !py::truthy_of(field(installed, "listed")) {
            out.push(format!("{extension} does not offer {prog_id}"));
        }
        if r.contains_key("file_types_after") {
            let after = field(get(r, "file_types_after"), extension);
            if !field_text(after, "icon", "").is_empty() {
                out.push(format!("{prog_id} is still there after uninstall"));
            }
            if py::truthy_of(field(after, "listed")) {
                out.push(format!("{extension} still offers {prog_id} after uninstall"));
            }
        }
    }
    out
}

/// `d.get(key, default)` of a value that may not be an object (then the default, as `(x or {})` gives).
fn field<'a>(object: Option<&'a Value>, key: &str) -> Option<&'a Value> {
    object.and_then(|o| o.as_object()).and_then(|o| o.get(key))
}

fn field_text(object: Option<&Value>, key: &str, default: &str) -> String {
    field(object, key).map(py::str).unwrap_or_else(|| default.to_string())
}

/// What is wrong with how a task is defined: ThoronSetup's daily look, with the user's own rights and no more.
fn definition_problems(task: Option<&Value>, name: &str) -> Vec<String> {
    let mut out = Vec::new();
    if !field_text(task, "Arguments", "").starts_with("--scheduled --variant=win-") {
        out.push(format!(
            "{name}'s arguments are {}",
            py::repr_of(field(task, "Arguments"))
        ));
    }
    let run_level_ok = match field(task, "RunLevel") {
        None => true,
        Some(level) => level == "LeastPrivilege",
    };
    if !field(task, "LogonType").is_some_and(|t| t == "InteractiveToken") || !run_level_ok {
        out.push(format!(
            "{name} does not run with the user's own rights ({}, {})",
            py::str_of(field(task, "LogonType")),
            py::str_of(field(task, "RunLevel"))
        ));
    }
    if !field(task, "StartWhenAvailable").is_some_and(|v| v == "true") {
        out.push(format!(
            "a day the PC was off at the time is skipped by {name} (StartWhenAvailable is not on)"
        ));
    }
    out
}

/// The daily update task (ROADMAP P3.10): a per-user install has one, an install for every user none.
pub fn task_problems(r: &Results) -> Vec<String> {
    let task = get(r, "task").filter(|t| py::truthy(t));
    if py::truthy_of(get(r, "system_level")) {
        return if py::truthy_of(field(task, "found")) {
            vec!["an install for every user registered the per-user update task".into()]
        } else {
            Vec::new()
        };
    }
    if !py::truthy_of(field(task, "found")) {
        return vec!["the install registered no update task".into()];
    }
    let mut out = Vec::new();
    let installed = folders(get(r, "version_folders"));
    let command = field_text(task, "Command", "");
    if installed.is_empty() || !command.ends_with(&format!("\\{}\\ThoronSetup.exe", py::str(&installed[0]))) {
        out.push(format!(
            "the task runs {}, not the installed version's ThoronSetup.exe",
            py::str_of(field(task, "Command"))
        ));
    }
    out.extend(definition_problems(task, "the task"));
    if r.contains_key("task_switched_off") {
        let again = get(r, "task_again").filter(|t| py::truthy(t));
        if !py::eq_of(get(r, "task_switched_off"), &json!(0)) {
            out.push(format!(
                "the check could not switch the task off (schtasks ended with {})",
                py::str_of(get(r, "task_switched_off"))
            ));
        } else if !ok_install(get(r, "task_install_again")) {
            out.push(format!(
                "installing again ended with {}",
                py::str_of(get(r, "task_install_again"))
            ));
        } else if !field_text(again, "Command", "").ends_with("\\ThoronSetup.exe") {
            out.push(format!(
                "installing again did not register Thoron's task again (it runs {})",
                py::str_of(field(again, "Command"))
            ));
        } else if !field(again, "Enabled").is_some_and(|v| v == "false") {
            out.push("installing again switched the task back on".into());
        }
    }
    let run = get(r, "task_run").filter(|t| py::truthy(t));
    // the Sandbox has no network, and the task runs only with one: Task Scheduler keeps the run queued
    if !field(run, "status").is_some_and(|s| s == "Queued") {
        out.push(format!(
            "the task's run was not held for the network ({}, last result {})",
            py::repr_of(field(run, "status")),
            py::repr_of(field(run, "last_result"))
        ));
    }
    if r.contains_key("task_direct") && py::str_of(get(r, "task_direct")) != SCHEDULED_NO_NETWORK {
        out.push(format!(
            "ThoronSetup --scheduled ended with {} ({SCHEDULED_NO_NETWORK} expected: it found no network)",
            py::str_of(get(r, "task_direct"))
        ));
    }
    for (step, version) in [("update_task", get(r, "update_to")), ("delta_task", get(r, "delta_to"))] {
        if r.contains_key(step) && py::truthy_of(version) {
            let command = field_text(get(r, step).filter(|t| py::truthy(t)), "Command", "");
            if !command.contains(&format!("\\{}\\", py::str_of(version))) {
                out.push(format!(
                    "after the {} the task does not run the newer version's ThoronSetup",
                    step.split('_').next().unwrap_or(step)
                ));
            }
        }
    }
    if r.contains_key("update_first_task") {
        out.extend(own_task_problems(r));
    }
    if py::truthy_of(get(r, "task_after")) {
        out.push("the uninstall left the update task".into());
    }
    out
}

/// What the update without administrator rights got wrong (ROADMAP P3.54): Windows refused it the first task, and it
/// made one of its own, switched off as the first was, which runs once it is on, and wrote so into update.log.
/// Switched off by the person, that one stays off at the next update. An install with administrator rights takes the
/// first task again, still off, removes the other, and lets the person change it: the install after it takes it too.
fn own_task_problems(r: &Results) -> Vec<String> {
    let mut out = Vec::new();
    let command = |step: &str| field_text(get(r, step).filter(|t| py::truthy(t)), "Command", "");
    let from = py::str_of(get(r, "update_from"));
    if !command("update_first_task").contains(&format!("\\{from}\\")) {
        out.push(format!(
            "Windows did not refuse the update the first task (it runs {}), so this run shows nothing about a refusal",
            py::str_of(field(get(r, "update_first_task"), "Command"))
        ));
    }
    if !field(get(r, "update_task"), "Enabled").is_some_and(|v| v == "false") {
        out.push("the update made its own task switched on, where the first was switched off".into());
    }
    let run = get(r, "update_task_run").filter(|t| py::truthy(t));
    if !py::eq_of(get(r, "update_task_on"), &json!(0)) || !field(run, "status").is_some_and(|s| s == "Queued") {
        out.push(format!(
            "the update's own task does not run once it is on (switched on: {}, {}, last result {})",
            py::str_of(get(r, "update_task_on")),
            py::repr_of(field(run, "status")),
            py::repr_of(field(run, "last_result"))
        ));
    }
    out.extend(definition_problems(
        get(r, "update_task").filter(|t| py::truthy(t)),
        "the update's own task",
    ));
    if py::str_of(get(r, "update_task_direct")) != SCHEDULED_NO_NETWORK {
        out.push(format!(
            "what the update's own task runs ended with {} ({SCHEDULED_NO_NETWORK} expected: it found no network)",
            py::str_of(get(r, "update_task_direct"))
        ));
    }
    let to = py::str_of(get(r, "update_to"));
    for (install, task, own, says) in [
        ("update_again", "update_task_again", "", "the next update without them"),
        (
            "update_admin",
            "update_admin_task",
            "update_admin_own",
            "the install with administrator rights",
        ),
        (
            "update_last",
            "update_last_task",
            "update_last_own",
            "the install without them after it",
        ),
    ] {
        let kept = field(get(r, task), "Enabled").is_some_and(|v| v == "false");
        if !ok_install(get(r, install)) || !command(task).contains(&format!("\\{to}\\")) || !kept {
            out.push(format!(
                "{says} (exit {}) did not leave the task in use on the newer version and switched off ({})",
                py::str_of(get(r, install)),
                py::str_of(get(r, task))
            ));
        }
        if !own.is_empty() && !field(get(r, own), "found").is_some_and(|v| *v == json!(false)) {
            out.push(format!("{says} left the update's own task beside the first"));
        }
    }
    // the two updates that were refused the first task, and no install after them
    let lines = folders(get(r, "update_log_task"));
    let refused = |line: &Value| py::str(line).ends_with(" daily_task state=second_name code=80070005");
    if lines.len() != 2 || !lines.iter().all(refused) {
        out.push(format!(
            "update.log does not say twice that Windows refused the first task: {}",
            py::str_of(get(r, "update_log_task"))
        ));
    }
    out
}

/// `_version()`: a version folder's numbers, compared as numbers (empty for no folder).
pub fn version(folder: &str) -> Vec<i64> {
    if folder.is_empty() {
        return Vec::new();
    }
    folder.split('.').map(|n| py::int(n).unwrap_or(0)).collect()
}

fn version_of(value: &Value) -> Vec<i64> {
    version(&py::str(value))
}

/// The newer build installed over the running older one (ROADMAP P3.6).
///
/// For one user, Chromium's in-use update: the running browser is left alone, new_thoron.exe waits beside
/// thoron.exe (status 30) and is swapped in when the browser closes. For every user of the PC
/// (--system-level), the inherited installer patch (other/mini_installer.patch) ends the running browser and
/// updates in place (status 2): such an install has no Google Update to finish the swap later. Either way
/// Thoron must start again on the newer version with the profile kept.
pub fn update_problems(r: &Results) -> Vec<String> {
    let system = py::truthy_of(get(r, "system_level"));
    let mut found = Vec::new();
    if !py::truthy_of(get(r, "update_started")) || !py::truthy_of(get(r, "update_from")) {
        found.push("the older version did not start before the update".into());
    }
    if !ok_install(get(r, "update_exit")) {
        found.push(format!("the update ended with {}", py::str_of(get(r, "update_exit"))));
    }
    let status = if system { NEW_VERSION_UPDATED } else { IN_USE_UPDATED };
    let kept = get(r, "update_status").filter(|v| !v.is_null());
    if let Some(kept) = kept {
        if !py::eq(kept, &json!(status)) {
            found.push(format!("the installer kept status {}, not {status}", py::str(kept)));
        }
    }
    if system {
        if py::truthy_of(get(r, "update_browser_before")) && py::truthy_of(get(r, "update_browser_after")) {
            found.push("the update of an install for every user left the older browser running".into());
        } else if r.contains_key("update_exit_type") && !get(r, "update_exit_type").is_some_and(|t| t == "SessionEnded")
        {
            let kind = get(r, "update_exit_type")
                .filter(|t| py::truthy(t))
                .map(py::str)
                .unwrap_or("unknown".into());
            found.push(format!(
                "the browser was ended without saving its session first (exit type {kind}, not SessionEnded)"
            ));
        }
        if py::truthy_of(get(r, "update_new_exe_while_running")) {
            found.push("new_thoron.exe after the update of an install for every user".into());
        }
    } else {
        if py::truthy_of(get(r, "update_browser_before")) && py::eq_of(get(r, "update_browser_after"), &json!(0)) {
            found.push(
                "the update ended the running browser instead of leaving it to be swapped on its next start".into(),
            );
        }
        if !py::truthy_of(get(r, "update_new_exe_while_running")) {
            found.push("no new_thoron.exe while the older version ran".into());
        }
    }
    // max() keeps the first of equal ones
    let mut newest: Option<Value> = None;
    for folder in folders(get(r, "update_folders_while_running")) {
        if newest
            .as_ref()
            .is_none_or(|best| version_of(&folder) > version_of(best))
        {
            newest = Some(folder);
        }
    }
    let newest = newest.unwrap_or(Value::Str(thoron_common::pyjson::Text::new()));
    let from = get(r, "update_from")
        .filter(|v| py::truthy(v))
        .map(py::str)
        .unwrap_or_default();
    if !py::truthy(&newest) || version_of(&newest) <= version(&from) {
        found.push(format!(
            "the update brought no newer version folder: {}",
            py::str_of(get(r, "update_folders_while_running"))
        ));
    }
    if !py::truthy_of(get(r, "update_closed_by_itself")) {
        found.push("the older version did not close within 30 s of closing its window".into());
    }
    if !py::truthy_of(get(r, "update_restarted")) {
        found.push("Thoron did not start again after the update".into());
    } else if !py::eq_of(get(r, "update_to"), &newest) {
        let runs = get(r, "update_to")
            .filter(|v| py::truthy(v))
            .map(py::str)
            .unwrap_or("no version".into());
        found.push(format!(
            "after the restart Thoron runs {runs}, not {}",
            py::str(&newest)
        ));
    }
    if py::truthy_of(get(r, "update_new_exe_after")) {
        found.push("new_thoron.exe is still there after the restart".into());
    }
    if !py::truthy_of(get(r, "update_marker_kept")) || !py::truthy_of(get(r, "update_local_state")) {
        found.push("the profile was not kept through the update".into());
    }
    found
}

/// An installed copy updated from a delta (ROADMAP P4.1).
pub fn delta_problems(r: &Results) -> Vec<String> {
    let mut found = Vec::new();
    if !py::eq_of(get(r, "delta_exit"), &json!(0)) {
        found.push(format!(
            "the updater ended with {} (see delta.txt in the output folder)",
            py::str_of(get(r, "delta_exit"))
        ));
    }
    let to = get(r, "delta_to").cloned().unwrap_or(Value::Null);
    if !py::contains(&folders(get(r, "delta_folders")), &to) {
        found.push(format!(
            "no folder of {} after the delta: {}",
            py::str(&to),
            py::str_of(get(r, "delta_folders"))
        ));
    }
    if py::truthy_of(get(r, "delta_staging_left")) {
        found.push("the staged files were left in Update".into());
    }
    if !py::truthy_of(get(r, "delta_started")) {
        found.push("Thoron did not start after the delta".into());
    } else if !py::eq_of(get(r, "delta_runs"), &to) {
        let runs = get(r, "delta_runs")
            .filter(|v| py::truthy(v))
            .map(py::str)
            .unwrap_or("no version".into());
        found.push(format!("after the delta Thoron runs {runs}, not {}", py::str(&to)));
    }
    if !py::truthy_of(get(r, "delta_marker_kept")) {
        found.push("the profile was not kept through the delta".into());
    }
    found
}

/// An installed delta, the updater that applies it, and the version it makes.
pub struct Delta {
    pub delta: PathBuf,
    pub updater: PathBuf,
    pub to: String,
}

/// The program inside in `tools`; else what to build (the text of the check's refusal).
pub fn check_tools(tools: &Path) -> std::result::Result<PathBuf, String> {
    let program = tools.join(format!("{INSIDE_PROGRAM}.exe"));
    if program.is_file() {
        Ok(program)
    } else {
        Err(format!(
            "--tools {} has no {INSIDE_PROGRAM}.exe (cargo build --release -p {INSIDE_PACKAGE} builds it)",
            tools.display()
        ))
    }
}

/// What the Sandbox is given in `work` (emptied first): the installers, the delta, `system-level`, the program
/// inside from `tools` and the configuration, whose path is returned.
pub fn prepare(
    installer: &Path,
    work: &Path,
    update: Option<&Path>,
    system_level: bool,
    delta: Option<&Delta>,
    tools: &Path,
    update_without_admin: bool,
) -> Result<PathBuf> {
    if work.exists() {
        fs::remove_dir_all(work)?;
    }
    fs::create_dir_all(work.join("out"))?;
    for (folder, file) in [("install", Some(installer)), ("update", update)] {
        if let Some(file) = file {
            let place = work.join("in").join(folder);
            fs::create_dir_all(&place)?;
            files::copy2(file, &place.join(file.file_name().unwrap_or_default()))?;
        }
    }
    if let Some(delta) = delta {
        let place = work.join("in").join("delta");
        fs::create_dir_all(&place)?;
        files::copy2(&delta.delta, &place.join(delta.delta.file_name().unwrap_or_default()))?;
        files::copy2(&delta.updater, &place.join("thoron_update.exe"))?;
        files::write_text(&place.join("to.txt"), &delta.to)?;
    }
    if system_level {
        files::write_text(&work.join("in").join("system-level"), "")?;
    }
    if update_without_admin {
        files::write_text(&work.join("in").join("update-without-admin"), "")?;
    }
    let place = work.join("in").join("tools");
    fs::create_dir_all(&place)?;
    let program = format!("{INSIDE_PROGRAM}.exe");
    files::copy2(&tools.join(&program), &place.join(&program))?;
    let config = work.join("thoron-test.wsb");
    files::write_text(&config, &install_wsb(work))?;
    Ok(config)
}

/// The Sandbox run: [`prepare`], the Sandbox started, its findings read until it is done or `timeout` seconds have
/// passed, then the Sandbox closed.
#[allow(clippy::too_many_arguments)]
pub fn run(
    installer: &Path,
    work: &Path,
    timeout: f64,
    update: Option<&Path>,
    system_level: bool,
    delta: Option<&Delta>,
    tools: &Path,
    update_without_admin: bool,
) -> Result<Results> {
    let config = prepare(
        installer,
        work,
        update,
        system_level,
        delta,
        tools,
        update_without_admin,
    )?;
    Command::new(SANDBOX).arg(&config).spawn()?;
    let results = work.join("out").join("results.json");
    let end = py::monotonic() + timeout;
    let mut found = read_results(&results);
    while py::monotonic() < end && !py::truthy_of(found.get("done")) {
        py::sleep(5.0);
        found = read_results(&results);
    }
    if !py::truthy_of(found.get("done")) {
        let reached = found.get("reached").map(py::str).unwrap_or_else(|| "nothing".into());
        found.insert(
            "error".into(),
            json!(format!(
                "no end within {} s; it got as far as: {reached}",
                py::format_g(timeout)
            )),
        );
    }
    close_sandbox(60.0);
    Ok(found)
}

/// The findings the script saved so far ({} before the first save or while it is being written).
pub fn read_results(path: &Path) -> Results {
    let Ok(bytes) = fs::read(path) else {
        return Map::new();
    };
    let bytes = bytes.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(&bytes);
    let Ok(text) = std::str::from_utf8(bytes) else {
        return Map::new();
    };
    py::loads(&files::universal_newlines(text))
        .ok()
        .and_then(Value::into_object)
        .unwrap_or_default()
}

/// The script shuts its Sandbox down; one that is still there after `grace` seconds is closed (only one Sandbox
/// can run at a time, so it is this one).
pub fn close_sandbox(grace: f64) {
    let end = py::monotonic() + grace;
    while py::monotonic() < end && sandbox_running() {
        py::sleep(3.0);
    }
    if sandbox_running() {
        for image in ["WindowsSandboxClient.exe", "WindowsSandbox.exe"] {
            let _ = crate::process::run(Command::new("taskkill").args(["/IM", image, "/F"]), None);
        }
    }
}

/// The processes of an open Windows Sandbox: the window of the one Windows came with, the window of the app that
/// replaced it (Windows 11 24H2), and the Sandbox's own virtual machine, with or without a window.
pub const SANDBOX_PROCESSES: [&str; 3] = [
    "WindowsSandboxClient.exe",
    "WindowsSandboxRemoteSession.exe",
    "vmmemWindowsSandbox",
];

/// Whether a list of processes (`tasklist /FO CSV /NH`, which cuts no name short) has one of an open Sandbox.
pub fn lists_a_sandbox(csv: &str) -> bool {
    csv.lines().any(|line| {
        let name = line.trim_start_matches('"').split('"').next().unwrap_or_default();
        SANDBOX_PROCESSES.iter().any(|image| name.eq_ignore_ascii_case(image))
    })
}

/// `_sandbox_running()`: whether a Windows Sandbox is open.
pub fn sandbox_running() -> bool {
    crate::process::run(Command::new("tasklist").args(["/FO", "CSV", "/NH"]), None)
        .map(|out| lists_a_sandbox(&out.text()))
        .unwrap_or(false)
}

/// The command line of `thoron-qa sandbox-install-check`.
pub struct Options {
    pub installer: PathBuf,
    pub work: PathBuf,
    pub update: Option<PathBuf>,
    pub installed_delta: Option<PathBuf>,
    pub delta_updater: Option<PathBuf>,
    pub delta_to: Option<String>,
    pub system_level: bool,
    /// `--update-without-admin`: the update is installed without administrator rights (ROADMAP P3.54).
    pub update_without_admin: bool,
    pub timeout: f64,
    /// `--tools`: None for the folder of this program.
    pub tools: Option<PathBuf>,
}

/// The findings printed (`json.dumps(found, indent=1)`), then each step's verdict and problems and the total.
pub fn report(found: &Results, out: &mut dyn Write) -> u8 {
    let _ = writeln!(out, "{}", py::dumps_indent(&Value::Map(found.clone()), 1));
    let by_step = problems(found);
    for (step, step_problems) in &by_step {
        let _ = writeln!(
            out,
            "{}  {step}",
            if step_problems.is_empty() { "PASS" } else { "FAIL" }
        );
        for f in step_problems {
            let _ = writeln!(out, "      {f}");
        }
    }
    let bad: usize = by_step.iter().map(|(_, v)| v.len()).sum();
    let verdict = if bad == 0 {
        "PASSED".to_string()
    } else {
        format!("FAILED ({bad} problem(s))")
    };
    let _ = writeln!(out, "SANDBOX INSTALL CHECK: {verdict}");
    if bad == 0 {
        0
    } else {
        1
    }
}

/// `main()`: the run in Windows Sandbox and its report. The exit code.
pub fn main(a: &Options, out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    if !Path::new(SANDBOX).is_file() {
        let _ = writeln!(out, "SANDBOX INSTALL CHECK: FAILED (Windows Sandbox is not on)");
        return 1;
    }
    if a.update_without_admin && (a.update.is_none() || a.system_level) {
        let _ = writeln!(
            err,
            "--update-without-admin needs --update, and an install for one user (no --system-level)"
        );
        return 2;
    }
    let resolve = |p: &Path| thoron_common::paths::resolve(p);
    let tools = match &a.tools {
        Some(folder) => resolve(folder),
        None => std::env::current_exe()
            .ok()
            .and_then(|exe| exe.parent().map(Path::to_path_buf))
            .unwrap_or_default(),
    };
    if let Err(text) = check_tools(&tools) {
        let _ = writeln!(err, "{text}");
        return 1;
    }
    let delta = match (&a.installed_delta, &a.delta_updater, &a.delta_to) {
        (Some(delta), Some(updater), Some(to)) if !to.is_empty() => Some(Delta {
            delta: resolve(delta),
            updater: resolve(updater),
            to: to.clone(),
        }),
        _ => None,
    };
    let update = a.update.as_deref().map(resolve);
    match run(
        &resolve(&a.installer),
        &resolve(&a.work),
        a.timeout,
        update.as_deref(),
        a.system_level,
        delta.as_ref(),
        &tools,
        a.update_without_admin,
    ) {
        Ok(found) => report(&found, out),
        Err(e) => {
            let _ = writeln!(err, "{}", e.line());
            1
        }
    }
}
