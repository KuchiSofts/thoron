#!/usr/bin/env python3
# Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the LICENSE file.
"""The import guide, section 4 (Chrome's saved passwords), followed on a clean Windows (ROADMAP D.2). Windows only.

docs/user/IMPORT.md section 4 has a person run thoron-chrome-passwords.exe, export Chrome's passwords
(Windows asks for the account's password first), give the tool the file, import it in Thoron and let the tool
wipe it. In Windows Sandbox (a clean Windows, gone when it closes) the script in sandbox_chrome_passwords/:

    installs     Thoron for this user (the installer given) and Chrome from Google's own address (so the
                 Sandbox's networking is on), and gives the Sandbox's own account a password made for this run
    seeds        one made-up saved password in Chrome's default profile (made in a profile of its own through
                 DevTools, which Chrome refuses on its default profile, and copied to the default place)
    follows      the guide with its own tool: Chrome and Thoron are open (with their pages open to UI
                 Automation), the address the guide names is typed into Chrome, Export passwords is pressed
                 by its HTML id, Windows' password question is answered by UI Automation (the password set into
                 its field, OK invoked; typed keys reached it in 1 run of 12), the file is saved in Downloads by
                 typing its path, the path is given to the tool, the address is typed into Thoron, Import
                 passwords is pressed, the file is picked, and Enter is given to the tool
    checks       the tool counted 1 password and ended with 0, the file is gone, and Thoron's own password
                 store holds the made-up login

No button is found by its words: the Sandbox shows this PC's Windows language.

    py -3 -I tools/qa/sandbox_chrome_passwords_check.py --installer <thoron_..._mini_installer.exe>
        --tool <target>\release\thoron-chrome-passwords.exe --work <scratch>
Exit status 0 only when every step passes.
"""
from __future__ import annotations

import argparse
import json
import os
import secrets
import shutil
import stat
import subprocess
import sys
import time
from pathlib import Path

if __package__ in (None, ""):  # running as a script under `py -3 -I`: make `tools` importable
    sys.path.insert(0, str(Path(__file__).resolve().parents[2]))
from tools.qa import sandbox_install_check as sb  # noqa: E402
from tools.qa.sandbox_import_guide_check import copy_python  # noqa: E402
from tools.qa.sandbox_vivaldi_opera_check import wsb  # noqa: E402

REPO = Path(__file__).resolve().parents[2]
INSIDE = Path(__file__).resolve().parent / "sandbox_chrome_passwords"
TOOL = "thoron-chrome-passwords.exe"           # the guide's program, as the guide names it
SITE, USER = "https://example.org/login", "guide-check"
# the Sandbox's configuration; it also marks a work folder as this check's own, which prepare() may empty
WSB = "chrome-passwords.wsb"


class NotAWorkFolder(Exception):
    pass


def _writable(func, path, _exc) -> None:
    """rmtree's error handler: a read-only file (Python's own files are) is made writable and removed."""
    os.chmod(path, stat.S_IWRITE)
    func(path)


def prepare(installer: Path, work: Path, tool: Path) -> None:
    """Fills `work` with what the Sandbox gets. A folder that is there already is emptied first only when it is
    empty or this check's own (it holds WSB); anything else raises NotAWorkFolder and is left as it is."""
    if work.exists():
        if not work.is_dir() or (any(work.iterdir()) and not (work / WSB).is_file()):
            raise NotAWorkFolder(f"{work} is not empty and is not a work folder of this check (it has no {WSB}): "
                                 "give a new or empty folder with --work")
        shutil.rmtree(work, onexc=_writable)
    for name in ("in/install", "out"):
        (work / name).mkdir(parents=True)
    # first, so that a run that stops halfway still leaves a folder the next run may empty
    (work / WSB).write_text(wsb(work), encoding="utf-8")
    shutil.copy2(installer, work / "in/install" / installer.name)
    shutil.copy2(tool, work / "in" / TOOL)
    shutil.copytree(REPO / "tools", work / "in/thoron-main/tools", ignore=shutil.ignore_patterns("__pycache__", "*.pyc"))
    copy_python(work / "in/python")
    for name in ("guide_run.py", "click.ps1", "setpw.ps1"):
        shutil.copy2(INSIDE / name, work / "in" / name)
    (work / "in/run.ps1").write_text((INSIDE / "run.ps1").read_text(encoding="utf-8"), encoding="utf-8-sig",
                                     newline="\r\n")
    # the Sandbox account's password for this run only; the Sandbox and it are gone when it closes
    (work / "in/known.txt").write_text("thoron" + secrets.token_hex(6), encoding="ascii")


def problems(r: dict) -> list[str]:
    out = []
    if r.get("error"):
        out.append(f"the script stopped: {r['error']}")
    steps = (("seed", r.get("seed") == "added", "Chrome did not get its made-up password"),
             ("export", r.get("export_pressed"), "Export passwords was not pressed in Chrome"),
             ("question", r.get("password_question"), "Windows did not ask for the account's password"),
             ("password", r.get("password_answered"), "Windows' password question was not answered"),
             ("saved", r.get("saved"), "the file was not saved in Downloads"),
             ("import", r.get("import_pressed"), "Import passwords was not pressed in Thoron"),
             ("open", r.get("open_dialog"), "Thoron did not show its Open dialog"),
             ("tool", r.get("tool_exit") == 0, f"the tool ended with {r.get('tool_exit')!r}"),
             ("wiped", r.get("file_left") is False, "the password file was left"))
    out += [f"{name}: {words}" for name, ok, words in steps if not ok]
    said = str(r.get("tool_said", ""))
    if "The file holds 1 saved password(s)" not in said:
        out.append("tool: it did not count the 1 password")
    if "overwritten and deleted (1 file(s))" not in said:
        out.append("tool: it did not say the file was overwritten and deleted")
    logins = [tuple(x) for x in r.get("thoron_logins") or [] if isinstance(x, list)]
    if (SITE, USER) not in logins:
        out.append(f"thoron: the made-up login is not in its password store ({len(logins)} login(s))")
    return out


def run(work: Path, timeout: float) -> dict:
    """Starts the Sandbox of the work folder prepare() made and waits for its results."""
    subprocess.Popen([sb.SANDBOX, str(work / WSB)])
    result, reached = work / "out/guide.json", work / "out/reached.txt"
    end = time.monotonic() + timeout
    while time.monotonic() < end:
        if result.exists() and '"finished"' in result.read_text(errors="replace"):
            break
        if reached.exists() and " done" in reached.read_text(errors="replace"):
            break
        time.sleep(5)
    time.sleep(5)
    sb.close_sandbox()
    found = sb.read_results(result)
    found["reached"] = reached.read_text(errors="replace") if reached.exists() else ""
    return found


def main(argv: list[str]) -> int:
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("--installer", type=Path, required=True, help="Thoron's installer (thoron_..._mini_installer.exe)")
    p.add_argument("--tool", type=Path, required=True,
                   help="the guide's program (cargo build --release -p thoron-chrome-passwords)")
    p.add_argument("--work", type=Path, required=True)
    p.add_argument("--timeout", type=float, default=2700)
    a = p.parse_args(argv)
    # only one Sandbox can run at a time, and the end of the check closes the one that runs
    if not Path(sb.SANDBOX).is_file():
        print("CHROME PASSWORDS GUIDE CHECK: NOT STARTED (Windows Sandbox is not on)")
        return 1
    if sb._sandbox_running():
        print("CHROME PASSWORDS GUIDE CHECK: NOT STARTED (a Windows Sandbox is open already: close it first)")
        return 1
    try:
        prepare(a.installer.resolve(), a.work.resolve(), a.tool.resolve())
    except NotAWorkFolder as exc:
        print(f"CHROME PASSWORDS GUIDE CHECK: NOT STARTED ({exc})")
        return 1
    found = run(a.work.resolve(), a.timeout)
    print(found.get("reached", "").strip())
    for when, what in found.get("timeline", []):
        print(f"{when:7.1f}  {json.dumps(what, ensure_ascii=True)[:200]}")
    if not found.get("finished"):
        print("CHROME PASSWORDS GUIDE CHECK: NOT FINISHED")
        return 1
    issues = problems(found)
    for issue in issues:
        print(f"FAIL  {issue}")
    print(f"CHROME PASSWORDS GUIDE CHECK: {'PASSED' if not issues else f'FAILED ({len(issues)} problem(s))'}")
    return 1 if issues else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
