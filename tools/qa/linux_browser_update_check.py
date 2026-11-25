#!/usr/bin/env python3
# Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the LICENSE file.
"""A Linux copy that updates itself, updated by its own updater (ROADMAP P3.23). Run on Windows.

On a clean Ubuntu test machine of tools/qa/wsl_test_vm.py, as the plain user `tester` (who has no sudo), the
portable package is unpacked (with --per-user, installed from it with `install-for-this-user` into
~/.local/share/thoron, its profile in ~/.config/thoron, and the unpacked folder removed) and started headless.
github.com, where the updater looks, is a server on the machine's own 127.0.0.1 (`--host-resolver-rules`, every
other name unresolvable) with a certificate made for this run and trusted by this browser only; it serves an
update manifest signed on this PC (the private key never enters the machine) whose `portable` entry names the next
version's update .zip, made as a release makes it (tools/release/portable_linux.py update-zip). As on Windows
(tools/qa/about_updater_states_check.py) the next version is this build's package with its version folder named
as the next version, so the version a start runs is told by the folder. Then:

    first start  Thoron starts, makes its profile and is closed; tools/qa/profile_check.py takes its snapshot
    update       Thoron starts again and its About page asks the updater to look: the line says it is updating,
                 with its percentage, then asks for a relaunch; the next version's folder is beside the old one.
                 With --scheduled (a per-user install), the command of the systemd user timer's unit runs instead,
                 word for word, while Thoron is closed, and ends by itself
    relaunch     Thoron is closed and started again: `Application/current` names the next version and the
                 browser runs from its folder
    profile      profile_check.py finds the profile 1:1; no sudo or pkexec ran at any time

    py -3 -I tools/qa/linux_browser_update_check.py --archive <thoron-*-linux-x64-avx2-portable.tar.xz>
        --deb <the same build's thoron-browser_*.deb> --root <test machines folder> --work <scratch dir>
        [--machine thoron-test-2604] [--manifest-key <file>] [--per-user [--scheduled]]
Exit status 0 only when every step passes.
"""
from __future__ import annotations

import argparse
import json
import re
import shutil
import subprocess
import sys
import tarfile
from pathlib import Path

if __package__ in (None, ""):  # running as a script under `py -3 -I`: make `tools` importable
    sys.path.insert(0, str(Path(__file__).resolve().parents[2]))
from tools.qa import about_updater_states_check as st  # noqa: E402
from tools.qa.about_updater_check import READ_STATUS  # noqa: E402
from tools.release import portable_linux as pl  # noqa: E402
from tools.update import manifest as mf  # noqa: E402

REPO = Path(__file__).resolve().parents[2]
VARIANT = "linux-x64-avx2"
PORT = 4443
DEVTOOLS = 9335
NEWER_THORON = "0.1.2"

# the stand-in for github.com, inside the machine: the files of a folder by their names, under the release paths
SERVE = r'''import http.server, ssl, sys, time
from pathlib import Path
WWW, TLS, PORT, LOG = Path(sys.argv[1]), Path(sys.argv[2]), int(sys.argv[3]), Path(sys.argv[4])


class Handler(http.server.BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"

    def log_message(self, *args):
        pass

    def do_GET(self):
        name = self.path.rsplit("/", 1)[-1]
        f = WWW / name
        found = self.path.startswith("/KuchiSofts/thoron/releases/") and f.is_file() and f.parent == WWW
        with LOG.open("a", encoding="utf-8") as log:
            log.write(f"{200 if found else 404} {self.path}\n")
        if not found:
            self.send_response(404)
            self.send_header("Content-Length", "0")
            self.end_headers()
            return
        data = f.read_bytes()
        if name == "update.json":
            time.sleep(4)                      # "checking" gets time to be seen
        self.send_response(200)
        self.send_header("Content-Type", "application/octet-stream")
        self.send_header("Content-Length", str(len(data)))
        self.send_header("Cache-Control", "no-store")
        self.end_headers()
        try:
            for i in range(0, len(data), 1 << 20):
                self.wfile.write(data[i:i + (1 << 20)])
                if name.endswith(".xz"):
                    time.sleep(1 / 30)         # about 30 MB a second: the percentages get time to be seen
        except OSError:
            pass


httpd = http.server.ThreadingHTTPServer(("127.0.0.1", PORT), Handler)
context = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
context.load_cert_chain(str(TLS / "server.crt"), str(TLS / "server.key"))
httpd.socket = context.wrap_socket(httpd.socket, server_side=True)
httpd.serve_forever()
'''

# the browser's About page through DevTools, with real socket time limits: `update` waits for the relaunch
# request, `close` ends the browser as from its menu; what it saw goes to the JSON file it is given
DRIVE = r'''import json, sys, time, urllib.request
from pathlib import Path
what, port, out, tools, read_file, app = sys.argv[1], int(sys.argv[2]), Path(sys.argv[3]), sys.argv[4], sys.argv[5], Path(sys.argv[6])
sys.path.insert(0, str(Path(tools).parent))
from tools.qa.cdp import WebSocket
READ = Path(read_file).read_text(encoding="utf-8")
found = {"texts": [], "beats": [], "errors": []}


def save():
    out.write_text(json.dumps(found, indent=1), encoding="utf-8")


def pages():
    with urllib.request.urlopen(f"http://127.0.0.1:{port}/json/list", timeout=10) as r:
        return [t for t in json.load(r) if t.get("type") == "page"]


def line():
    tab = next((t for t in pages() if t.get("url", "").startswith("chrome://settings")), None)
    if not tab:
        return ""
    ws = WebSocket(tab["webSocketDebuggerUrl"], timeout=20)
    try:
        value = ws.call("Runtime.evaluate", expression=READ, returnByValue=True)["result"].get("value") or "{}"
    finally:
        ws.close()
    status = json.loads(value)
    return status.get("text", "") if status.get("shown") else ""


try:
    if what == "update":
        ws = WebSocket(pages()[0]["webSocketDebuggerUrl"], timeout=20)
        try:
            ws.call("Page.navigate", url="chrome://settings/help")
        finally:
            ws.close()
        end, beat = time.time() + 900, 0
        while time.time() < end:
            try:
                text = line()
            except Exception as e:
                text = ""
                if len(found["errors"]) < 10:
                    found["errors"].append(f"{type(e).__name__}: {e}")
            if text and (not found["texts"] or found["texts"][-1] != text):
                found["texts"].append(text)
                save()
            if time.time() >= beat:
                found["beats"].append({"line": text, "folders": sorted(p.name for p in app.iterdir() if p.is_dir())})
                save()
                beat = time.time() + 30
            if "relaunch" in text.lower():
                break
            time.sleep(0.7)
    elif what == "close":
        with urllib.request.urlopen(f"http://127.0.0.1:{port}/json/version", timeout=10) as r:
            ws = WebSocket(json.load(r)["webSocketDebuggerUrl"], timeout=20)
        try:
            ws.call("Browser.close")
        except Exception as e:
            found["errors"].append(f"close: {type(e).__name__}: {e}")
except Exception as e:
    found["errors"].append(f"{what}: {type(e).__name__}: {e}")
save()
'''

# inside the test machine, as root; the browser and the tools run as `tester`
SCRIPT = r"""#!/bin/bash
echo 1000 > /proc/self/oom_score_adj 2>/dev/null
set -u
W="$1"; TOOLS="$2"; SPKI="$3"; DEB="$4"; COPY="${5:-portable}"; HOW="${6:-about}"
out="$W/out"; rm -rf "$out"; mkdir -p "$out"; chmod 777 "$out"
export DEBIAN_FRONTEND=noninteractive
# what the browser needs to run, as apt resolves the .deb's dependencies; then the package itself goes again
apt-get update -qq > "$out/apt-update.txt" 2>&1
cp "$DEB" /tmp/thoron.deb && chmod 644 /tmp/thoron.deb
apt-get install -y -qq /tmp/thoron.deb > "$out/apt-deps.txt" 2>&1; echo $? > "$out/deps_exit"
dpkg -r thoron-browser >> "$out/apt-deps.txt" 2>&1
apt-get install -y -qq curl >> "$out/apt-deps.txt" 2>&1
step() { echo "$1" > "$out/reached"; }
as_tester() { runuser -u tester -- env HOME=/home/tester "$@"; }
PKG=/home/tester/p/ThoronPortable
PROFILE="$PKG/User Data"
PROFILE_ARG=""
APP="$PKG/Application"
start_thoron() {  # $1 a name for the files; waits until DevTools answers
  as_tester bash -c "cd '$PKG' && exec ./thoron --headless=new --no-first-run --no-default-browser-check --remote-debugging-port=@DEVTOOLS@ '--host-resolver-rules=MAP github.com 127.0.0.1:@PORT@, MAP * ~NOTFOUND, EXCLUDE 127.0.0.1' --ignore-certificate-errors-spki-list=$SPKI $PROFILE_ARG about:blank" > "$out/$1-run.txt" 2>&1 &
  for i in $(seq 60); do curl -s -m 2 http://127.0.0.1:@DEVTOOLS@/json/version > /dev/null && return 0; sleep 1; done
  return 1
}
drive() {  # $1 update or close; $2 seconds
  timeout $(( $2 + 60 )) runuser -u tester -- env HOME=/home/tester python3 -I "$W/drive.py" "$1" @DEVTOOLS@ "$out/drive-$1.json" "$TOOLS" "$W/read_status.js" "$APP" > "$out/drive-$1-err.txt" 2>&1
}
stop_thoron() {
  drive close 30
  for i in $(seq 60); do pgrep -u tester -f "$APP/" > /dev/null || return 0; sleep 1; done
  pkill -KILL -u tester -f "$APP/"; return 1
}
watch_sudo() {  # every process that asks for root during the run
  while true; do pgrep -a '^(sudo|pkexec|su)$' >> "$out/root-asked.txt"; sleep 1; done
}

step unpack
as_tester mkdir -p /home/tester/p
as_tester tar -xf "$W/older.tar.xz" -C /home/tester/p; echo $? > "$out/unpack_exit"
if [ "$COPY" = per-user ]; then
  # installed for this user from the folder, which then goes: the installed copy is the one that runs
  as_tester /home/tester/p/ThoronPortable/install-for-this-user > "$out/per-user-install.txt" 2>&1
  echo $? > "$out/per-user_exit"
  as_tester rm -rf /home/tester/p
  PKG=/home/tester/.local/share/thoron; PROFILE=/home/tester/.config/thoron; APP="$PKG/Application"
  # the per-user copy's profile is Chromium's own default; a headless start keeps a folder of its own unless told
  PROFILE_ARG="--user-data-dir=$PROFILE"
fi
head -n 1 "$APP/current" > "$out/current-before.txt"
watch_sudo & watcher=$!
python3 -I "$W/serve.py" "$W/www" "$W/tls" @PORT@ "$out/served.txt" > "$out/serve.txt" 2>&1 &
server=$!
sleep 2

step "first start"
start_thoron first && echo yes > "$out/first-started"
sleep 5
stop_thoron && echo yes > "$out/first-closed"
as_tester python3 -I "$TOOLS/qa/profile_check.py" snapshot "$PROFILE" --out "$out/profile-before.json" > "$out/snapshot-before.txt" 2>&1
echo $? > "$out/snapshot-before_exit"

step update
if [ "$HOW" = scheduled ]; then
  # what the systemd user timer runs, word for word, with the stand-in's address and certificate added
  cmd=$(sed -n 's/^ExecStart=//p' /home/tester/.config/systemd/user/thoron-update.service)
  echo "$cmd" > "$out/scheduled-command.txt"
  timeout 900 runuser -u tester -- env HOME=/home/tester bash -c "$cmd '--host-resolver-rules=MAP github.com 127.0.0.1:@PORT@, MAP * ~NOTFOUND, EXCLUDE 127.0.0.1' --ignore-certificate-errors-spki-list=$SPKI" > "$out/scheduled-run.txt" 2>&1
  echo $? > "$out/scheduled_exit"
else
  start_thoron second && echo yes > "$out/second-started"
  drive update 900
fi
ls "$APP" > "$out/folders-after-update.txt"
head -n 1 "$APP/current" > "$out/current-after-update.txt"

step relaunch
stop_thoron && echo yes > "$out/second-closed"
start_thoron third && echo yes > "$out/third-started"
sleep 5
pid=$(pgrep -u tester -o -f "$APP/.*/thoron ")
readlink "/proc/$pid/exe" > "$out/running-exe.txt" 2>&1
stop_thoron && echo yes > "$out/third-closed"
head -n 1 "$APP/current" > "$out/current-after.txt"

step profile
as_tester python3 -I "$TOOLS/qa/profile_check.py" snapshot "$PROFILE" --out "$out/profile-after.json" > "$out/snapshot-after.txt" 2>&1
as_tester python3 -I "$TOOLS/qa/profile_check.py" compare "$out/profile-before.json" "$out/profile-after.json" > "$out/compare.txt" 2>&1
echo $? > "$out/compare_exit"
kill $watcher $server 2>/dev/null
step done
"""


def renamed_archive(source: Path, version: str, newer: str, target: Path) -> Path:
    """The portable package with its version folder named `newer` (tools/qa/about_updater_states_check.py does
    the same for the Windows .zip)."""
    old, new = f"ThoronPortable/Application/{version}", f"ThoronPortable/Application/{newer}"
    with tarfile.open(source, "r:xz") as tin, tarfile.open(target, "w:xz", preset=1) as tout:
        for member in tin.getmembers():
            data = tin.extractfile(member) if member.isfile() else None
            if member.name == old or member.name.startswith(old + "/"):
                member.name = new + member.name[len(old):]
            if member.islnk() and (member.linkname == old or member.linkname.startswith(old + "/")):
                member.linkname = new + member.linkname[len(old):]
            tout.addfile(member, data)
    return target


def archive_version(archive: Path) -> str:
    """The version folder the package holds (the one `current` names)."""
    with tarfile.open(archive, "r:xz") as t:
        current = t.extractfile("ThoronPortable/Application/current")
        if current is None:
            raise ValueError("the package has no Application/current")
        return current.read().decode("utf-8").strip()


def prepare(archive: Path, folder: Path, key: bytes) -> tuple[str, str, str]:
    """The machine's folder: the older package, the stand-in's files (the next version's package, the signed
    manifest, the certificate), the scripts. Returns (older, newer, SPKI)."""
    older = archive_version(archive)
    newer = st.bump(older, 1)
    if folder.exists():
        shutil.rmtree(folder)
    for name in ("www", "tls"):
        (folder / name).mkdir(parents=True)
    shutil.copy2(archive, folder / "older.tar.xz")
    # the next version as a release has it: its .tar.xz, and from that the .zip the updater takes (P3.23)
    (folder / "next").mkdir()
    renamed = renamed_archive(archive, older, newer, folder / "next" / pl.tar_name(newer, VARIANT))
    package = pl.update_zip(renamed, folder / "www")
    renamed.unlink()
    entry = {VARIANT: {"portable": {"full": st.entry(package, f"v{NEWER_THORON}")}}}
    raw, sig = st.signed(newer, entry, min_updater=older, thoron_version=NEWER_THORON, key=key)
    (folder / "www/update.json").write_bytes(raw)
    (folder / "www/update.json.sig").write_bytes(sig)
    _, _, spki = st.certificate(folder / "tls")
    (folder / "serve.py").write_text(SERVE, encoding="utf-8", newline="\n")
    (folder / "drive.py").write_text(DRIVE, encoding="utf-8", newline="\n")
    (folder / "read_status.js").write_text(READ_STATUS, encoding="utf-8", newline="\n")
    (folder / "check.sh").write_bytes(SCRIPT.replace("@DEVTOOLS@", str(DEVTOOLS)).replace("@PORT@", str(PORT))
                                      .encode("utf-8"))
    return older, newer, spki


def problems(read, older: str, newer: str, per_user: bool = False, scheduled: bool = False) -> list[str]:
    out = []
    if per_user and read("per-user_exit") != "0":
        out.append(f"the per-user install failed: {read('per-user-install.txt')[-200:]}")
    if read("deps_exit") != "0":
        out.append(f"what the browser depends on did not install: {read('apt-deps.txt')[-200:]}")
    if read("unpack_exit") != "0":
        out.append("the package did not unpack")
    if read("current-before.txt") != older:
        out.append(f"before: current names {read('current-before.txt')!r}, not {older}")
    if read("first-started") != "yes" or read("first-closed") != "yes":
        out.append("first start: Thoron did not start and close")
    if read("snapshot-before_exit") != "0":
        out.append(f"first start: the profile snapshot failed: {read('snapshot-before.txt')[-200:]}")
    try:
        drive = json.loads(read("drive-update.json") or "{}")
    except ValueError:
        drive = {}
    texts = drive.get("texts", [])
    if scheduled:
        if "--thoron-scheduled-update" not in read("scheduled-command.txt"):
            out.append(f"update: the timer's unit runs no scheduled look: {read('scheduled-command.txt')!r}")
        if read("scheduled_exit") in ("", "124"):
            out.append("update: the scheduled run did not end by itself")
    else:
        if not any(st.UPDATING.search(t) for t in texts):
            out.append(f"update: the line never showed the download's percentage ({texts})")
        if not texts or not st.RELAUNCH.search(texts[-1]):
            out.append(f"update: the line never asked for a relaunch ({texts}; {drive.get('errors')})")
        if any("Chromium" in t for t in texts):
            out.append("update: a line names Chromium")
    if newer not in read("folders-after-update.txt").split():
        out.append(f"update: no {newer} folder after the update ({read('folders-after-update.txt').split()})")
    if read("second-closed") != "yes" or read("third-started") != "yes":
        out.append("relaunch: Thoron did not close and start again")
    if read("current-after.txt") != newer:
        out.append(f"relaunch: current names {read('current-after.txt')!r}, not {newer}")
    if f"/Application/{newer}/" not in read("running-exe.txt"):
        out.append(f"relaunch: the browser ran from {read('running-exe.txt')!r}, not the {newer} folder")
    if read("compare_exit") != "0":
        out.append(f"profile: profile_check.py found a difference: {read('compare.txt')[-300:]}")
    if read("root-asked.txt"):
        out.append(f"a process asked for root: {read('root-asked.txt')[:200]}")
    return out


def run_machine(name: str, root: Path, work: Path, archive: Path, deb: Path, key: bytes, per_user: bool = False,
                scheduled: bool = False) -> tuple[list[str], str, str, str]:
    from tools.qa import linux_package_check as lp
    from tools.qa import wsl_test_vm as vm
    vm.restore(root, name)
    folder = work / name
    older, newer, spki = prepare(archive, folder, key)
    tools = folder / "tools"
    shutil.copytree(REPO / "tools", tools, ignore=shutil.ignore_patterns("__pycache__", "*.pyc"))
    done = subprocess.run(["wsl.exe", "-d", vm.checked_name(name), "-u", "root", "--", "bash",
                           lp.wsl_path(folder / "check.sh"), lp.wsl_path(folder), lp.wsl_path(tools), spki,
                           lp.wsl_path(deb), "per-user" if per_user else "portable",
                           "scheduled" if scheduled else "about"],
                          capture_output=True, timeout=3600)
    (folder / "run-output.txt").write_bytes(done.stdout + done.stderr)
    found = problems(lambda n: lp.read(folder / "out", n), older, newer, per_user, scheduled)
    try:
        texts = json.loads(lp.read(folder / "out", "drive-update.json") or "{}").get("texts", [])
    except ValueError:
        texts = []
    return found, older, newer, " | ".join(texts)


def main(argv: list[str]) -> int:
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("--archive", type=Path, required=True)
    p.add_argument("--deb", type=Path, required=True, help="the same build's .deb, for what the browser depends on")
    p.add_argument("--root", type=Path, required=True, help="the test machines' folder (wsl_test_vm.py --root)")
    p.add_argument("--work", type=Path, required=True)
    p.add_argument("--machine", default="thoron-test-2604")
    p.add_argument("--manifest-key", type=Path, help="sign with this private key (a release build trusts Thoron's)")
    p.add_argument("--per-user", action="store_true", help="install for the user first and update that copy")
    p.add_argument("--scheduled", action="store_true", help="the timer's scheduled run updates (with --per-user)")
    a = p.parse_args(argv)
    if a.scheduled and not a.per_user:
        p.error("--scheduled needs --per-user: only the per-user install has the timer")
    key = st.TEST_KEY
    if a.manifest_key is not None:
        try:
            key = mf.read_private_key(a.manifest_key)
        except (OSError, ValueError) as exc:
            print(f"LINUX BROWSER UPDATE CHECK: the key could not be read ({type(exc).__name__})")
            return 1
    found, older, newer, texts = run_machine(a.machine, a.root.resolve(), a.work.resolve(), a.archive.resolve(),
                                              a.deb.resolve(), key, a.per_user, a.scheduled)
    copy = ("per-user install" if a.per_user else "portable copy") + (", scheduled run" if a.scheduled else "")
    print(f"== {a.machine}, {copy}: {older} to {newer}; the line said: {texts or '(no page)'}")
    for problem in found:
        print(f"FAIL  {problem}")
    print(f"LINUX BROWSER UPDATE CHECK: {'PASSED' if not found else f'FAILED ({len(found)} problem(s))'}")
    return 1 if found else 0


if __name__ == "__main__":
    sys.stdout.reconfigure(encoding="utf-8", errors="replace")
    sys.exit(main(sys.argv[1:]))
