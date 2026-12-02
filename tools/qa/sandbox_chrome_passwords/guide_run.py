# Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the LICENSE file.
"""Inside Windows Sandbox (tools/qa/sandbox_chrome_passwords_check.py): docs/user/IMPORT.md section 4 followed as a person would, with the guide's own tool.
Chrome has one made-up saved password (put into a profile of its own through DevTools, which Chrome refuses on its
default profile, then that profile copied to Chrome's default place). Then the tool runs, and this script does what
the person does: presses Export passwords, answers Windows' password question, saves the file in Downloads, gives
the tool its path, presses Import passwords in Thoron, picks the file, and presses Enter. Writes guide.json."""
import ctypes
import ctypes.wintypes as w
import json
import os
import shutil
import sqlite3
import subprocess
import sys
import time
import urllib.request

IN, OUT = r"C:\ThoronTest\in", r"C:\ThoronTest\out"
# it copies a profile over Chrome's own and drives the screen, so it stops at once anywhere but in Windows Sandbox
if os.environ.get("USERNAME", "").casefold() != "wdagutilityaccount":
    print("only inside Windows Sandbox", file=sys.stderr)
    sys.exit(1)
sys.path.insert(0, os.path.join(IN, "thoron-main"))
from tools.qa import cdp  # noqa: E402

PASSWORD = open(os.path.join(IN, "known.txt"), encoding="ascii").read().strip()
CHROME = r"C:\Program Files\Google\Chrome\Application\chrome.exe"
LOCAL = os.environ["LOCALAPPDATA"]
THORON = os.path.join(LOCAL, r"Thoron\Application\thoron.exe")
TARGET = os.path.join(os.environ["USERPROFILE"], "Downloads", "chrome-passwords-guide-check.csv")
SITE, USER = "https://example.org/login", "guide-check"
u32 = ctypes.windll.user32
out = {"timeline": []}
t0 = time.monotonic()


def save():
    with open(os.path.join(OUT, "guide.json"), "w", encoding="utf-8") as f:
        f.write(json.dumps(out, indent=1, ensure_ascii=True))


def note(what):
    out["timeline"].append([round(time.monotonic() - t0, 1), what])
    save()


def ps(script, *args, timeout=120):
    r = subprocess.run(["powershell.exe", "-NoProfile", "-ExecutionPolicy", "Bypass", "-File",
                        os.path.join(IN, script), *args], capture_output=True, text=True, timeout=timeout)
    return r.returncode, (r.stdout.strip() + " " + r.stderr.strip()).strip()[-600:]


def windows():
    """Visible top-level windows: (class, hwnd, pid)."""
    found = []

    @ctypes.WINFUNCTYPE(w.BOOL, w.HWND, w.LPARAM)
    def each(h, _):
        if u32.IsWindowVisible(h):
            c = ctypes.create_unicode_buffer(256)
            u32.GetClassNameW(h, c, 256)
            pid = w.DWORD()
            u32.GetWindowThreadProcessId(h, ctypes.byref(pid))
            found.append((c.value, h, pid.value))
        return True
    u32.EnumWindows(each, 0)
    return found


def pids_of(name):
    r = subprocess.run(["tasklist", "/fo", "csv", "/nh", "/fi", f"IMAGENAME eq {name}"], capture_output=True, text=True)
    return {int(line.split('","')[1]) for line in r.stdout.splitlines() if line.count('","') >= 2}


def wait_window(cls, name=None, seconds=60):
    end = time.monotonic() + seconds
    while time.monotonic() < end:
        pids = pids_of(name) if name else None
        for c, h, pid in windows():
            if c == cls and (pids is None or pid in pids):
                return h
        time.sleep(1)
    return None


class KI(ctypes.Structure):
    _fields_ = [("wVk", w.WORD), ("wScan", w.WORD), ("dwFlags", w.DWORD), ("time", w.DWORD),
                ("dwExtraInfo", ctypes.c_size_t)]


class INPUT(ctypes.Structure):
    _fields_ = [("type", w.DWORD), ("ki", KI), ("pad", ctypes.c_ubyte * 8)]


def key(vk, up=False):
    i = INPUT(1, KI(vk, 0, 2 if up else 0, 0, 0))
    u32.SendInput(1, ctypes.byref(i), ctypes.sizeof(i))


def type_into(h, text):
    """Brings the dialog to the front and types `text` where its focus is (the file name), then Enter."""
    key(0x12); u32.SetForegroundWindow(h); key(0x12, up=True)
    time.sleep(1)
    key(0x11); key(0x41); key(0x41, up=True); key(0x11, up=True)      # Ctrl+A: the proposed name is replaced
    for ch in text:
        for flags in (4, 6):                                          # KEYEVENTF_UNICODE, and its key up
            i = INPUT(1, KI(0, ord(ch), flags, 0, 0))
            u32.SendInput(1, ctypes.byref(i), ctypes.sizeof(i))
        time.sleep(0.03)
    time.sleep(0.5)
    key(0x0D); key(0x0D, up=True)


def address_bar(name, url, only=None):
    """In the browser window the tool brought up (the topmost of `name`), or in one of `only`: Ctrl+L, the address,
    Enter."""
    pids = pids_of(name)
    for c, h, pid in windows():                                       # topmost first
        if c == "Chrome_WidgetWin_1" and pid in pids and u32.GetWindowTextLengthW(h) > 0 and (only is None or h in only):
            key(0x12); u32.SetForegroundWindow(h); key(0x12, up=True)
            time.sleep(1)
            key(0x11); key(0x4C); key(0x4C, up=True); key(0x11, up=True)
            time.sleep(0.5)
            for ch in url:
                for flags in (4, 6):
                    i = INPUT(1, KI(0, ord(ch), flags, 0, 0))
                    u32.SendInput(1, ctypes.byref(i), ctypes.sizeof(i))
                time.sleep(0.03)
            time.sleep(0.5)
            key(0x0D); key(0x0D, up=True)
            time.sleep(5)
            return True
    return False


def seed_chrome():
    """One made-up password in Chrome's default profile."""
    seed = r"C:\ChromeSeed"
    p = subprocess.Popen([CHROME, f"--user-data-dir={seed}", "--no-first-run", "--no-default-browser-check",
                          "--remote-debugging-port=9337", "about:blank"])
    version = None
    for _ in range(60):
        try:
            version = json.loads(urllib.request.urlopen("http://127.0.0.1:9337/json/version", timeout=3).read())
            break
        except OSError:
            time.sleep(1)
    req = urllib.request.Request("http://127.0.0.1:9337/json/new?chrome://password-manager/passwords", method="PUT")
    page = json.loads(urllib.request.urlopen(req, timeout=10).read())
    time.sleep(4)
    ws = cdp.WebSocket(page["webSocketDebuggerUrl"])
    got = ws.call("Runtime.evaluate", expression=(
        f"chrome.passwordsPrivate.addPassword({{url: '{SITE}', username: '{USER}', password: 'made-up-guide-check', "
        "note: '', useAccountStore: false}).then(() => 'added', e => 'failed: ' + e)"), returnByValue=True,
        awaitPromise=True)
    out["seed"] = got.get("result", {}).get("value")
    note(["seed", out["seed"]])
    ws.close()
    browser = cdp.WebSocket(version["webSocketDebuggerUrl"])
    try:
        browser.call("Browser.close")
    except Exception:
        pass
    p.wait(60)
    time.sleep(3)
    dest = os.path.join(LOCAL, r"Google\Chrome\User Data")
    shutil.copytree(seed, dest, dirs_exist_ok=True)
    open(os.path.join(dest, "First Run"), "w").close()
    note("seed copied to Chrome's default place")


def thoron_logins():
    src = os.path.join(LOCAL, r"Thoron\User Data\Default\Login Data")
    if not os.path.exists(src):
        return "no Login Data"
    copy = os.path.join(OUT, "login-data-copy")
    shutil.copy2(src, copy)
    db = sqlite3.connect(copy)
    try:
        rows = db.execute("SELECT origin_url, username_value FROM logins").fetchall()
    finally:
        db.close()
    os.remove(copy)
    return rows


def main():
    try:
        seed_chrome()
        # Chrome and Thoron already open, as a person often has them; their pages are open to UI Automation
        # (--force-renderer-accessibility: a browser builds that tree only for a screen reader otherwise). The
        # tool's own launches then only open a new window in each, with no page given.
        flags = ["--force-renderer-accessibility", "--no-first-run", "--no-default-browser-check"]
        subprocess.Popen([CHROME, *flags, "about:blank"])
        subprocess.Popen([THORON, *flags, "about:blank"])
        time.sleep(15)
        note("chrome and thoron open")
        # Thoron's window as this script opened it: the one whose page UI Automation reads (a window the browser
        # opens later when the guide starts Thoron again showed its page but not to UI Automation, 2026-12-02)
        first_thoron = {h for c, h, pid in windows() if c == "Chrome_WidgetWin_1" and pid in pids_of("thoron.exe")}
        log = open(os.path.join(OUT, "tool.txt"), "w", encoding="utf-8")
        # the guide's step 1: its program, as the guide runs it
        tool = subprocess.Popen([os.path.join(IN, "thoron-chrome-passwords.exe"), "--chrome", CHROME, "--thoron",
                                 THORON], stdin=subprocess.PIPE, stdout=log, stderr=subprocess.STDOUT, text=True,
                                encoding="utf-8")
        time.sleep(8)
        # step 2: the address typed into Chrome, Export passwords, Windows' password question, the Save dialog
        note(["chrome address typed", address_bar("chrome.exe", "chrome://password-manager/settings")])
        got = ps("click.ps1", "-Process", "chrome", "-Id", "exportPasswordsButton", "-Seconds", "90")
        out["export_pressed"] = got[0] == 0
        note(["export", *got])
        cred = wait_window("Credential Dialog Xaml Host", seconds=40)
        out["password_question"] = bool(cred)
        note(["password question", bool(cred)])
        if cred:
            time.sleep(3)
            got = ps("setpw.ps1", "-Password", PASSWORD)
            out["password_answered"] = got[0] == 0
            note(["password", *got])
        dialog = wait_window("#32770", "chrome.exe", seconds=40)
        note(["save dialog", bool(dialog)])
        if dialog:
            time.sleep(3)
            type_into(dialog, TARGET)
            time.sleep(5)
            note(["save dialog after typing", bool(u32.IsWindowVisible(dialog))])
            if u32.IsWindowVisible(dialog):
                u32.SendMessageW(dialog, 0x0111, 1, 0)                # WM_COMMAND IDOK: Save with what it shows
                note("save dialog: IDOK")
        for _ in range(30):
            if os.path.exists(TARGET):
                break
            time.sleep(1)
        out["saved"] = os.path.exists(TARGET)
        note(["saved in Downloads", out["saved"]])
        path = TARGET
        if not out["saved"]:
            made = []
            for folder in ("Downloads", "Documents"):
                base = os.path.join(os.environ["USERPROFILE"], folder)
                made += [os.path.join(base, f) for f in os.listdir(base) if f.lower().endswith(".csv")]
            if made:
                path = max(made, key=os.path.getmtime)
            out["saved_elsewhere"] = path != TARGET
            note(["saved elsewhere", path != TARGET])
        # step 3: the file's path to the tool
        tool.stdin.write(path + "\n")
        tool.stdin.flush()
        time.sleep(8)
        # step 5: the address typed into Thoron, Import passwords and the same file
        note(["thoron address typed", address_bar("thoron.exe", "chrome://password-manager/settings", first_thoron)])
        got = ps("click.ps1", "-Process", "thoron", "-Id", "selectFileButtonLinkRow", "-Seconds", "90")
        out["import_pressed"] = got[0] == 0
        note(["import", *got])
        dialog = wait_window("#32770", "thoron.exe", seconds=40)
        out["open_dialog"] = bool(dialog)
        note(["open dialog", bool(dialog)])
        if dialog:
            time.sleep(3)
            type_into(dialog, path)
            time.sleep(8)
        # step 6: Enter, and the tool wipes the file
        tool.stdin.write("\n")
        tool.stdin.flush()
        out["tool_exit"] = tool.wait(120)
        out["file_left"] = os.path.exists(path)
        log.close()
        out["tool_said"] = open(os.path.join(OUT, "tool.txt"), encoding="utf-8").read()[-1500:]
        for c, h, pid in windows():
            if pid in pids_of("thoron.exe") and c == "Chrome_WidgetWin_1":
                u32.PostMessageW(h, 0x0010, 0, 0)                     # WM_CLOSE, as a person closes it
        for _ in range(40):
            if not pids_of("thoron.exe"):
                break
            time.sleep(1)
        out["thoron_logins"] = thoron_logins()
    except Exception as e:
        out["error"] = f"{type(e).__name__}: {e}"
    out["finished"] = True
    save()


main()
