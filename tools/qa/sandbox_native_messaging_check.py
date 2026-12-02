#!/usr/bin/env python3
# Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the LICENSE file.
"""Native messaging in Thoron on a clean Windows, checked in Windows Sandbox (ROADMAP P5.83).

A browser extension talks to a program on the PC (a download manager such as Prism Download Manager, a
password manager) through native messaging: the program registers a small "host" under a key of the
registry, and the browser finds it there and starts it when the extension asks. Programs register for the
browsers they know by name. Thoron looks under its own key first, then under the keys programs write for
Thorium and for Chromium, then under Chrome's, so a program that registered for any of those reaches Thoron.

Here a stand-in host (a few lines of Python that answer what they are sent) is registered under one key at a
time, and a test extension asks each one. Nothing of a real program is used and nothing leaves the Sandbox
(no network). The browser comes from a build's output folder, shared read-only. Steps:

    thoron     a host registered under Software\\Thoron answers
    thorium    a host registered under Software\\Thorium answers (what Prism writes for Thorium)
    chromium   a host registered under Software\\Chromium answers
    chrome     a host registered under Software\\Google\\Chrome answers
    edge       a host registered only under Software\\Microsoft\\Edge is not found: Thoron reads no other
               browser's key
    order      a host registered under both Thoron's and Chrome's key under one name: Thoron's answers

    py -3 -I tools/qa/sandbox_native_messaging_check.py --browser-dir <out folder with thoron.exe> --work <new folder>
Exit status 0 only when every step passes.
"""
import argparse
import base64
import hashlib
import json
import shutil
import subprocess
import sys
import time
from pathlib import Path

if __package__ in (None, ""):  # running as a script under `py -3 -I`: make `tools` importable
    sys.path.insert(0, str(Path(__file__).resolve().parents[2]))
from tools.qa import sandbox_install_check as sb  # noqa: E402
from tools.qa.sandbox_import_guide_check import copy_python  # noqa: E402
from tools.qa.sandbox_portable_drive_check import sandbox_refusal  # noqa: E402

QA = Path(__file__).resolve().parent
OWN = ("in", "out")
BROWSER_INSIDE = sb.INSIDE + r"\browser"
# host name -> the registry key (under HKCU) it is registered under, and what the step expects
HOSTS = {
    "dev.thoron.test.thoron": (r"Software\Thoron", "thoron"),
    "dev.thoron.test.thorium": (r"Software\Thorium", "thorium"),
    "dev.thoron.test.chromium": (r"Software\Chromium", "chromium"),
    "dev.thoron.test.chrome": (r"Software\Google\Chrome", "chrome"),
    "dev.thoron.test.edge": (r"Software\Microsoft\Edge", "edge"),
}
BOTH = "dev.thoron.test.both"                  # under Thoron's key (answers "thoron") and Chrome's ("chrome")

# Runs inside the Sandbox, with the Sandbox's own copy of Python.
INSIDE_SCRIPT = r'''
import json, os, struct, subprocess, sys, time, urllib.request, winreg
from pathlib import Path
IN = Path(__file__).resolve().parent
OUT = IN.parent / "out"
NM = Path(r"C:\nm")
results = {"done": False}

def save():
    (OUT / "results.json").write_text(json.dumps(results, indent=1), encoding="utf-8")

if os.environ.get("USERNAME", "").lower() != "wdagutilityaccount":
    print("only inside Windows Sandbox")
    sys.exit(1)
sys.path.insert(0, str(IN / "repo"))
from tools.qa.cdp import WebSocket
config = json.loads((IN / "config.json").read_text(encoding="utf-8"))
NM.mkdir(exist_ok=True)
(NM / "host.py").write_text("""import json, struct, sys
size = struct.unpack('<I', sys.stdin.buffer.read(4))[0]
message = json.loads(sys.stdin.buffer.read(size))
reply = json.dumps({'echo': message, 'host': sys.argv[1]}).encode()
sys.stdout.buffer.write(struct.pack('<I', len(reply)) + reply)
sys.stdout.buffer.flush()
""", encoding="utf-8")
python = IN / "python" / "python.exe"
origin = f"chrome-extension://{config['id']}/"

def register(name, key, answer):
    bat = NM / f"{name}-{answer}.bat"
    bat.write_text(f'@"{python}" -I "{NM / "host.py"}" {answer}\r\n', encoding="ascii")
    manifest = NM / f"{name}-{answer}.json"
    manifest.write_text(json.dumps({"name": name, "description": "Thoron test host", "path": str(bat),
                                    "type": "stdio", "allowed_origins": [origin]}), encoding="utf-8")
    with winreg.CreateKey(winreg.HKEY_CURRENT_USER, key + "\\NativeMessagingHosts\\" + name) as k:
        winreg.SetValueEx(k, "", 0, winreg.REG_SZ, str(manifest))

try:
    for name, (key, answer) in config["hosts"].items():
        register(name, key, answer)
    register(config["both"], r"Software\Thoron", "thoron")
    register(config["both"], r"Software\Google\Chrome", "chrome")
    results["registered"] = True
    save()
    profile = NM / "profile"
    browser = Path(config["browser"]) / "thoron.exe"
    proc = subprocess.Popen([str(browser), f"--user-data-dir={profile}", "--no-first-run",
                             "--no-default-browser-check", "--disable-background-networking",
                             f"--load-extension={IN / 'ext'}",
                             "--disable-features=DisableLoadExtensionCommandLineSwitch",
                             "--remote-debugging-address=127.0.0.1", "--remote-debugging-port=0",
                             "about:blank"])
    port = None
    for _ in range(240):
        try:
            port = int((profile / "DevToolsActivePort").read_text().split()[0])
            break
        except (OSError, ValueError, IndexError):
            time.sleep(0.5)
    results["devtools"] = port is not None
    page = None
    # an extension page is opened through DevTools: a browser drops such addresses from its command line
    for _ in range(60):
        try:
            urllib.request.urlopen(urllib.request.Request(f"http://127.0.0.1:{port}/json/new?{origin}test.html",
                                                          method="PUT"), timeout=10).read()
            break
        except OSError:
            time.sleep(0.5)
    for _ in range(120):
        targets = json.loads(urllib.request.urlopen(f"http://127.0.0.1:{port}/json/list", timeout=10).read())
        page = next((t for t in targets if t.get("url", "").startswith(origin)), None)
        if page:
            break
        time.sleep(0.5)
    results["extension_page"] = bool(page)
    ws = WebSocket(page["webSocketDebuggerUrl"])
    names = list(config["hosts"]) + [config["both"]]
    ask = ("Promise.all(" + json.dumps(names) + ".map((n) => new Promise((done) => "
           "chrome.runtime.sendNativeMessage(n, {ping: n}, (reply) => done([n, reply || null, "
           "chrome.runtime.lastError ? chrome.runtime.lastError.message : ''])))))")
    reply = ws.call("Runtime.evaluate", expression=ask, awaitPromise=True, returnByValue=True)
    results["answers"] = {n: {"reply": r, "error": e} for n, r, e in reply["result"]["value"]}
    ws.close()
    proc.kill()
except Exception as e:  # noqa: BLE001 - recorded for the host to report
    results["error"] = f"{type(e).__name__}: {e}"
results["done"] = True
save()
'''

RUN = (r"""if ($env:USERNAME -ne 'WDAGUtilityAccount') { 'only inside Windows Sandbox'; exit 2 }
$in = '""" + sb.INSIDE + r"""\in'
& "$in\python\python.exe" -I "$in\nm.py" *> '""" + sb.INSIDE + r"""\out\inside.txt'
Stop-Computer -Force
""")


def extension(dest: Path) -> str:
    """A test extension with a key of its own (so its id is known before it is loaded); returns the id."""
    from cryptography.hazmat.primitives import serialization
    from cryptography.hazmat.primitives.asymmetric import rsa
    public = rsa.generate_private_key(public_exponent=65537, key_size=2048).public_key().public_bytes(
        serialization.Encoding.DER, serialization.PublicFormat.SubjectPublicKeyInfo)
    ext_id = "".join(chr(ord("a") + int(c, 16)) for c in hashlib.sha256(public).hexdigest()[:32])
    dest.mkdir(parents=True)
    (dest / "manifest.json").write_text(json.dumps({
        "manifest_version": 3, "name": "Thoron native messaging test", "version": "1.0",
        "key": base64.b64encode(public).decode(), "permissions": ["nativeMessaging"]}), encoding="utf-8")
    (dest / "test.html").write_text("<!doctype html><title>native messaging test</title>", encoding="utf-8")
    return ext_id


def problems(found: dict) -> dict[str, list[str]]:
    answers = found.get("answers") or {}

    def answered(name: str) -> str | None:
        reply = (answers.get(name) or {}).get("reply") or {}
        return reply.get("host") if reply.get("echo") == {"ping": name} else None

    out = {}
    for name, (key, step) in HOSTS.items():
        got = answered(name)
        if step == "edge":
            error = (answers.get(name) or {}).get("error", "")
            out[step] = [] if got is None and "not found" in error.lower() else [
                f"a host only under {key} should not be found; it answered {got!r} ({error!r})"]
        else:
            out[step] = [] if got == step else [
                f"the host under {key} did not answer: {answers.get(name)!r}"]
    got = answered(BOTH)
    out["order"] = [] if got == "thoron" else [f"under both keys, {got!r} answered, not Thoron's key's host"]
    if found.get("error"):
        out.setdefault("thoron", []).insert(0, f"the run stopped: {found['error']}")
    return out


def prepare(browser_dir: Path, work: Path) -> None:
    if work.exists():
        shutil.rmtree(work)
    for name in OWN:
        (work / name).mkdir(parents=True)
    copy_python(work / "in/python")
    shutil.copytree(QA.parents[1] / "tools", work / "in/repo/tools",
                    ignore=shutil.ignore_patterns("__pycache__", "*.pyc", "tests"))
    ext_id = extension(work / "in/ext")
    (work / "in/config.json").write_text(json.dumps({
        "id": ext_id, "browser": BROWSER_INSIDE, "both": BOTH,
        "hosts": {name: [key, step] for name, (key, step) in HOSTS.items()}}), encoding="utf-8")
    (work / "in/nm.py").write_text(INSIDE_SCRIPT, encoding="utf-8")
    (work / "in/run.ps1").write_text(RUN, encoding="utf-8-sig", newline="\r\n")
    share = (f"<MappedFolder><HostFolder>{browser_dir}</HostFolder><SandboxFolder>{BROWSER_INSIDE}</SandboxFolder>"
             "<ReadOnly>true</ReadOnly></MappedFolder>")
    (work / "native-messaging.wsb").write_text(sb.wsb(work).replace("</MappedFolders>", share + "</MappedFolders>"),
                                               encoding="utf-8")


def main(argv: list[str]) -> int:
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("--browser-dir", type=Path, required=True, help="a folder with thoron.exe and its files")
    p.add_argument("--work", type=Path, required=True, help="a new or empty folder")
    p.add_argument("--timeout", type=float, default=900)
    a = p.parse_args(argv)
    work = a.work.resolve()
    if work.exists() and any(x.name not in OWN and x.suffix.lower() != ".wsb" for x in work.iterdir()):
        print(f"refused: --work {work} holds more than this check writes there")
        return 2
    refused = sandbox_refusal()
    if refused:
        print(f"refused: {refused}")
        return 2
    if not (a.browser_dir / "thoron.exe").is_file():
        print(f"refused: no thoron.exe in {a.browser_dir}")
        return 2
    prepare(a.browser_dir.resolve(), work)
    subprocess.Popen([sb.SANDBOX, str(work / "native-messaging.wsb")])
    results = work / "out/results.json"
    end = time.monotonic() + a.timeout
    found = sb.read_results(results)
    while time.monotonic() < end and not found.get("done"):
        time.sleep(5)
        found = sb.read_results(results)
    sb.close_sandbox()
    if not found.get("done"):
        print(f"NATIVE MESSAGING CHECK: NOT FINISHED ({found})")
        return 1
    count = 0
    for step, issues in problems(found).items():
        print(f"{'PASS' if not issues else 'FAIL'}  {step}")
        for issue in issues:
            print(f"      {issue}")
        count += len(issues)
    print(f"NATIVE MESSAGING CHECK: {'PASSED' if not count else f'FAILED ({count} problem(s))'}")
    return 1 if count else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
