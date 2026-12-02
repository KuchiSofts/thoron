#!/usr/bin/env python3
# Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the LICENSE file.
"""Thoron's demo recordings: the animated pictures in the README and the wiki, made again from a build.

A test browser runs with a window of its own, off the screen and on a new, empty profile; it is never the
person's browser or profile. Its pages come from a local server: a made-up news site (news.example) and the ad
hosts it calls, answered here with made-up ads, so nothing leaves the PC and every name on the pages is
invented. The browser is worked as a person works it: its buttons are found with Windows UI Automation and get
the messages a click sends (the real mouse is never moved), and its pages get mouse events through DevTools.
Each frame is the browser's own windows printed by themselves (PrintWindow): nothing else on the screen can be
in a picture. A pointer is drawn where the clicks go, and ffmpeg makes the GIF with a palette of its own.

    py -3 -I tools/docs/demo/record.py --browser <out>\\thoron.exe --scene adblock --out docs/media
        [--work <scratch dir>] [--keep-frames]

Scenes: adblock (the shield, its menu, blocking off and on for a site); shots (still pictures: Thoron
adblock's dashboard and its filter lists); mail (Thoron M-Notifier: a mailbox's
unread mail in the toolbar and its menu, and a new message coming in; the mail server is a local stand-in with
a made-up mailbox).
"""
import argparse
import ctypes
import ctypes.wintypes as wt
import http.server
import json
import math
import os
import shutil
import ssl
import subprocess
import sys
import tempfile
import threading
import time
import urllib.parse
import urllib.request
from pathlib import Path

if __package__ in (None, ""):  # running as a script under `py -3 -I`: make `tools` importable
    sys.path.insert(0, str(Path(__file__).resolve().parents[3]))
from tools.docs.demo import ads  # noqa: E402
from tools.qa.cdp import WebSocket  # noqa: E402

SITE = Path(__file__).resolve().parent / "site"
NEWS = "news.example"
AD_HOSTS = ("ib.adnxs.com", "acdn.adnxs.com", "ads.pubmatic.com", "track.adform.net", "static.criteo.com",
            "px.moatads.com", "s.amazon-adsystem.com")
WINDOW = (1100, 800)          # the browser's window, in device-independent pixels: tall enough for its menus
SCALE = 2                     # drawn at twice that, then made smaller: sharp text
FRAME_W = 1000                # the window's width in the GIF
PAD = 24                      # the plain border around the window in the GIF
BACKDROP = (238, 234, 246)    # light violet, the colour around the window
FPS = 15


# ---------------------------------------------------------------- the local web server

def certificate(work: Path) -> tuple[Path, Path, str]:
    """A throwaway certificate for the demo's names, made for this run: its files, and the hash of its key that
    the browser is told to accept (so the pages show as secure, as real news sites are)."""
    import base64
    import datetime
    from cryptography import x509
    from cryptography.hazmat.primitives import hashes, serialization
    from cryptography.hazmat.primitives.asymmetric import ec
    from cryptography.x509.oid import NameOID
    key = ec.generate_private_key(ec.SECP256R1())
    name = x509.Name([x509.NameAttribute(NameOID.COMMON_NAME, NEWS)])
    now = datetime.datetime.now(datetime.timezone.utc)
    cert = (x509.CertificateBuilder().subject_name(name).issuer_name(name).public_key(key.public_key())
            .serial_number(x509.random_serial_number()).not_valid_before(now - datetime.timedelta(days=1))
            .not_valid_after(now + datetime.timedelta(days=2))
            .add_extension(x509.SubjectAlternativeName([x509.DNSName(h) for h in (NEWS, *AD_HOSTS)]), False)
            .sign(key, hashes.SHA256()))
    cert_file, key_file = work / "demo-cert.pem", work / "demo-key.pem"
    cert_file.write_bytes(cert.public_bytes(serialization.Encoding.PEM))
    key_file.write_bytes(key.private_bytes(serialization.Encoding.PEM, serialization.PrivateFormat.PKCS8,
                                           serialization.NoEncryption()))
    spki = cert.public_key().public_bytes(serialization.Encoding.DER,
                                          serialization.PublicFormat.SubjectPublicKeyInfo)
    digest = hashes.Hash(hashes.SHA256())
    digest.update(spki)
    return cert_file, key_file, base64.b64encode(digest.finalize()).decode()


class Server:
    """news.example and the ad hosts, on one loopback port over HTTPS; the browser is told every one of them is
    here."""

    def __init__(self, cert: Path, key: Path):
        cache: dict[str, bytes] = {}

        class Handler(http.server.BaseHTTPRequestHandler):
            protocol_version = "HTTP/1.1"

            def log_message(self, *args):
                pass

            def send(self, body: bytes, kind: str, status: int = 200):
                self.send_response(status)
                self.send_header("Content-Type", kind)
                self.send_header("Content-Length", str(len(body)))
                self.send_header("Cache-Control", "no-store")
                self.end_headers()
                self.wfile.write(body)

            def do_GET(self):
                host = (self.headers.get("Host") or "").split(":")[0]
                path = urllib.parse.urlsplit(self.path).path
                if host == NEWS:
                    if path in ("/", "/cities/bicycle-commute"):
                        return self.send((SITE / "article.html").read_bytes(), "text/html; charset=utf-8")
                    return self.send(b"", "text/plain", 404)
                if path.startswith("/creative/") and path.endswith(".png"):
                    kind = path[len("/creative/"):-4]
                    if kind in ads.SIZES:
                        if kind not in cache:
                            cache[kind] = ads.creative(kind, SCALE)
                        return self.send(cache[kind], "image/png")
                if path == "/ad":
                    size = urllib.parse.parse_qs(urllib.parse.urlsplit(self.path).query).get("size", ["300x250"])[0]
                    return self.send(ads.frame_page(size if size in ads.SIZES else "300x250").encode(),
                                     "text/html; charset=utf-8")
                if path == "/js/sticky.js":
                    return self.send(ads.STICKY_JS.encode(), "text/javascript")
                if path == "/js/overlay.js":
                    return self.send(ads.OVERLAY_JS.encode(), "text/javascript")
                if path in ("/pixel.gif", "/iu3"):
                    return self.send(ads.PIXEL, "image/gif")
                return self.send(b"", "text/plain", 404)

        class Quiet(http.server.ThreadingHTTPServer):
            def handle_error(self, request, client_address):
                pass                                    # a frame the browser stops half way is no news

        self._httpd = Quiet(("127.0.0.1", 0), Handler)
        self._httpd.daemon_threads = True
        context = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
        context.load_cert_chain(cert, key)
        self._httpd.socket = context.wrap_socket(self._httpd.socket, server_side=True)
        self.port = self._httpd.server_address[1]

    def __enter__(self):
        threading.Thread(target=self._httpd.serve_forever, daemon=True).start()
        return self

    def __exit__(self, *exc):
        self._httpd.shutdown()
        self._httpd.server_close()


# ---------------------------------------------------------------- the browser

def launch(browser: Path, profile: Path, port: int, spki: str, url: str, extra: tuple = ()) -> subprocess.Popen:
    hosts = ", ".join(f"MAP {h} 127.0.0.1:{port}" for h in (NEWS, *AD_HOSTS))
    # --test-type: no bar about the switches below, which only a test uses
    args = [str(browser), f"--user-data-dir={profile}", "--no-first-run", "--no-default-browser-check",
            "--test-type", f"--ignore-certificate-errors-spki-list={spki}",
            "--disable-default-apps", "--disable-background-networking", "--disable-component-update",
            "--disable-features=CalculateNativeWinOcclusion",
            "--enable-features=ThoronNativeAdblock", "--disable-backgrounding-occluded-windows",
            f"--host-resolver-rules={hosts}, MAP * ~NOTFOUND, EXCLUDE 127.0.0.1",
            "--lang=en-US", "--accept-lang=en-US,en", f"--force-device-scale-factor={SCALE}",
            # off the screen: a recording needs a real window, not the person's screen
            "--window-position=-4000,-4000", f"--window-size={WINDOW[0]},{WINDOW[1]}",
            "--hide-crash-restore-bubble", "--disable-session-crashed-bubble",
            "--remote-debugging-address=127.0.0.1", "--remote-debugging-port=0", *extra, url]
    return subprocess.Popen(args, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)


def close(port: int) -> None:
    """A normal exit through DevTools, as when a person closes the browser."""
    version = json.loads(urllib.request.urlopen(f"http://127.0.0.1:{port}/json/version", timeout=10).read())
    ws = WebSocket(version["webSocketDebuggerUrl"])
    try:
        ws.call("Browser.close")
    except (ConnectionError, OSError):
        pass
    finally:
        ws.close()


def warm_up(browser: Path, profile: Path, port: int, spki: str, extra: tuple = ()) -> None:
    """One start and a normal close first: a profile's first start shows what a returning person never sees
    (the offer to sign in in the toolbar, and such)."""
    proc = launch(browser, profile, port, spki, "about:blank", extra)
    try:
        devtools = devtools_port(profile)
        time.sleep(8)
        close(devtools)
        proc.wait(timeout=30)
    finally:
        if proc.poll() is None:
            subprocess.run(["taskkill", "/T", "/F", "/PID", str(proc.pid)], capture_output=True)
    (profile / "DevToolsActivePort").unlink(missing_ok=True)


def devtools_port(profile: Path, timeout: float = 60) -> int:
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        try:
            return int((profile / "DevToolsActivePort").read_text().split()[0])
        except (OSError, ValueError, IndexError):
            time.sleep(0.2)
    raise RuntimeError("the browser did not open DevTools")


def targets(port: int) -> list[dict]:
    return json.loads(urllib.request.urlopen(f"http://127.0.0.1:{port}/json/list", timeout=10).read())


def page(port: int, prefix: str, timeout: float = 30) -> WebSocket:
    """DevTools of the first target whose address starts with `prefix`."""
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        for t in targets(port):
            if t.get("url", "").startswith(prefix) and t.get("webSocketDebuggerUrl"):
                return WebSocket(t["webSocketDebuggerUrl"])
        time.sleep(0.25)
    raise RuntimeError(f"no page {prefix} in the browser")


def evaluate(ws: WebSocket, expression: str):
    reply = ws.call("Runtime.evaluate", expression=expression, returnByValue=True, awaitPromise=True)
    return reply.get("result", {}).get("value")


# ---------------------------------------------------------------- windows and UI Automation

user32 = ctypes.WinDLL("user32", use_last_error=True)
gdi32 = ctypes.WinDLL("gdi32")
dwmapi = ctypes.WinDLL("dwmapi")
try:
    user32.SetProcessDpiAwarenessContext(ctypes.c_void_p(-4))   # per monitor v2: real pixels everywhere
except (AttributeError, OSError):
    pass


def windows(pid: int) -> list[tuple[int, tuple[int, int, int, int]]]:
    """The visible top-level windows of the browser with their rectangles, the largest (its window) first."""
    found = []

    @ctypes.WINFUNCTYPE(wt.BOOL, wt.HWND, wt.LPARAM)
    def each(hwnd, _):
        owner = wt.DWORD()
        user32.GetWindowThreadProcessId(hwnd, ctypes.byref(owner))
        if owner.value == pid and user32.IsWindowVisible(hwnd):
            r = wt.RECT()
            if dwmapi.DwmGetWindowAttribute(hwnd, 9, ctypes.byref(r), ctypes.sizeof(r)) != 0:  # extended frame
                user32.GetWindowRect(hwnd, ctypes.byref(r))
            if r.right - r.left > 2 and r.bottom - r.top > 2:
                found.append(((r.right - r.left) * (r.bottom - r.top), hwnd, (r.left, r.top, r.right, r.bottom)))
        return True

    user32.EnumWindows(each, 0)
    return [(hwnd, rect) for _, hwnd, rect in sorted(found, reverse=True)]


def print_window(hwnd: int, rect: tuple[int, int, int, int]):
    """The window's own picture, cut to the part Windows shows (no invisible resize border)."""
    from PIL import Image
    full = wt.RECT()
    user32.GetWindowRect(hwnd, ctypes.byref(full))
    width, height = full.right - full.left, full.bottom - full.top
    window_dc = user32.GetWindowDC(hwnd)
    memory_dc = gdi32.CreateCompatibleDC(window_dc)
    bitmap = gdi32.CreateCompatibleBitmap(window_dc, width, height)
    old = gdi32.SelectObject(memory_dc, bitmap)
    try:
        if not user32.PrintWindow(hwnd, memory_dc, 2):          # PW_RENDERFULLCONTENT
            return None

        class BITMAPINFOHEADER(ctypes.Structure):
            _fields_ = [("biSize", wt.DWORD), ("biWidth", wt.LONG), ("biHeight", wt.LONG), ("biPlanes", wt.WORD),
                        ("biBitCount", wt.WORD), ("biCompression", wt.DWORD), ("biSizeImage", wt.DWORD),
                        ("biXPelsPerMeter", wt.LONG), ("biYPelsPerMeter", wt.LONG), ("biClrUsed", wt.DWORD),
                        ("biClrImportant", wt.DWORD)]
        info = BITMAPINFOHEADER(ctypes.sizeof(BITMAPINFOHEADER), width, -height, 1, 32, 0, 0, 0, 0, 0, 0)
        data = ctypes.create_string_buffer(width * height * 4)
        gdi32.GetDIBits(memory_dc, bitmap, 0, height, data, ctypes.byref(info), 0)
        image = Image.frombuffer("RGBA", (width, height), data, "raw", "BGRA", 0, 1).convert("RGB")
        l, t = rect[0] - full.left, rect[1] - full.top
        return image.crop((l, t, l + rect[2] - rect[0], t + rect[3] - rect[1]))
    finally:
        gdi32.SelectObject(memory_dc, old)
        gdi32.DeleteObject(bitmap)
        gdi32.DeleteDC(memory_dc)
        user32.ReleaseDC(hwnd, window_dc)


UIA = """
[Console]::OutputEncoding = [Text.Encoding]::UTF8
Add-Type -AssemblyName UIAutomationClient, UIAutomationTypes
$root = [System.Windows.Automation.AutomationElement]::RootElement
$mine = New-Object System.Windows.Automation.PropertyCondition(
    [System.Windows.Automation.AutomationElement]::ProcessIdProperty, [int]$env:DEMO_PID)
ConvertTo-Json -Compress -InputObject @($root.FindAll([System.Windows.Automation.TreeScope]::Descendants, $mine) |
  Where-Object { $_.Current.BoundingRectangle.Width -gt 0 -and $_.Current.Name } |
  ForEach-Object { $r = $_.Current.BoundingRectangle
    @{ name = $_.Current.Name; kind = $_.Current.ControlType.ProgrammaticName; x = [int]$r.X; y = [int]$r.Y;
       w = [int]$r.Width; h = [int]$r.Height } })
"""


def elements(pid: int) -> list[dict]:
    """The named elements of the browser's windows (buttons, fields, the window), as UI Automation sees them."""
    out = subprocess.run(["powershell.exe", "-NoProfile", "-Command", UIA], capture_output=True, text=True,
                         encoding="utf-8", errors="replace", timeout=120,
                         env=dict(os.environ, DEMO_PID=str(pid))).stdout.strip()
    found = json.loads(out or "[]")
    return found if isinstance(found, list) else [found]


def post_click(hwnd: int, x: int, y: int) -> None:
    """What a click sends to the window, at a point of its client area in real pixels; the mouse is not moved."""
    where = (y << 16) | (x & 0xFFFF)
    for message, keys in ((0x0200, 0), (0x0201, 0x0001), (0x0202, 0)):  # move, left down, left up
        user32.PostMessageW(hwnd, message, keys, where)
        time.sleep(0.05)


# ---------------------------------------------------------------- the recording

class Recorder:
    """Prints the browser's windows FPS times a second while a scene runs, and keeps where the pointer goes."""

    def __init__(self, pid: int):
        self.pid = pid
        self.frames: list[tuple[float, object]] = []
        self.moves: list[tuple[float, float, float, float]] = []    # start, end, x, y (window pixels, DIP)
        self.clicks: list[float] = []
        self.pointer = (WINDOW[0] * 0.55, WINDOW[1] * 0.75)
        self.anchor: tuple[int, int] | None = None     # right and bottom of the button a menu opens from
        self._run = False
        self.t0 = 0.0

    def now(self) -> float:
        return time.perf_counter() - self.t0

    def grab(self):
        from PIL import Image
        found = windows(self.pid)
        if not found:
            return None
        main_hwnd, main = found[0]
        picture = print_window(main_hwnd, main)
        if picture is None:
            return None
        for hwnd, rect in found[1:]:
            width, height = rect[2] - rect[0], rect[3] - rect[1]
            if height < 100 * SCALE:            # a tooltip: it follows a mouse that is not there
                continue
            part = print_window(hwnd, rect)
            if part is None:
                continue
            middle = part.crop((width // 4, height // 4, width * 3 // 4, height * 3 // 4)).convert("L")
            if middle.resize((8, 8)).getextrema()[1] < 24:
                continue                        # a menu that is closing is printed black for a moment
            if self.anchor and not (main[0] <= rect[0] and rect[2] <= main[2] and main[1] <= rect[1]):
                # moved onto the screen: put it where Chrome puts a menu under its button (measured)
                at = (self.anchor[0] + 6 * SCALE - width, self.anchor[1] - 4 * SCALE)
            else:
                at = (rect[0] - main[0], rect[1] - main[1])
            picture.paste((24, 16, 48), at, popup_shadow(part.size))
            picture.paste(part, at, popup_mask(part.size))
        w = FRAME_W
        return picture.resize((w, round(picture.height * w / picture.width)), Image.LANCZOS)

    def _loop(self):
        step = 1 / FPS
        while self._run:
            started = time.perf_counter()
            frame = self.grab()
            if frame is not None:
                self.frames.append((started - self.t0, frame))
            time.sleep(max(0.0, step - (time.perf_counter() - started)))

    def __enter__(self):
        self.t0 = time.perf_counter()
        self._run = True
        self._thread = threading.Thread(target=self._loop, daemon=True)
        self._thread.start()
        return self

    def __exit__(self, *exc):
        self._run = False
        self._thread.join()

    def move(self, x: float, y: float, seconds: float = 0.7) -> None:
        start = self.now()
        self.moves.append((start, start + seconds, x, y))
        time.sleep(seconds)

    def click(self) -> None:
        self.clicks.append(self.now())


_MASKS: dict = {}


def popup_mask(size: tuple[int, int]):
    """A menu's own window is its panel inside a transparent shadow, which PrintWindow paints black: only the
    panel is kept (its rounded corners drawn smooth)."""
    from PIL import Image, ImageDraw
    if size not in _MASKS:
        k = 4
        inset_x, top, bottom, radius = 7 * SCALE, 5 * SCALE, 9 * SCALE, 12 * SCALE
        big = Image.new("L", (size[0] * k, size[1] * k), 0)
        ImageDraw.Draw(big).rounded_rectangle((inset_x * k, top * k, (size[0] - inset_x) * k - 1,
                                               (size[1] - bottom) * k - 1), radius=radius * k, fill=255)
        _MASKS[size] = big.resize(size, Image.LANCZOS)
    return _MASKS[size]


_SHADOWS: dict = {}


def popup_shadow(size: tuple[int, int]):
    """The soft shadow a menu casts on the window under it (the one Windows draws is transparent and is lost)."""
    from PIL import Image, ImageFilter
    if size not in _SHADOWS:
        mask = popup_mask(size)
        shadow = Image.new("L", size, 0)
        shadow.paste(mask.point(lambda v: v * 90 // 255), (0, 3 * SCALE))
        _SHADOWS[size] = shadow.filter(ImageFilter.GaussianBlur(5 * SCALE))
    return _SHADOWS[size]


def _ease(u: float) -> float:
    return 0.5 - 0.5 * math.cos(math.pi * max(0.0, min(1.0, u)))


def pointer_at(rec: Recorder, t: float) -> tuple[float, float]:
    x, y = rec.pointer
    for start, end, tx, ty in rec.moves:
        if t >= end:
            x, y = tx, ty
        elif t > start:
            u = _ease((t - start) / (end - start))
            x, y = x + (tx - x) * u, y + (ty - y) * u
            break
    return x, y


def pointer_sprite(height: int):
    """A pointer drawn at 4 times the size and made smaller: smooth edges."""
    from PIL import Image, ImageDraw
    k = 4
    shape = [(0, 0), (0, 17), (4.2, 13.2), (7, 19.5), (9.6, 18.4), (6.9, 12.2), (12.4, 12.2)]
    s = height * k / 20
    img = Image.new("RGBA", (int(14 * s) + 8 * k, int(21 * s) + 8 * k), (0, 0, 0, 0))
    d = ImageDraw.Draw(img)
    pts = [(2 * k + x * s, 2 * k + y * s) for x, y in shape]
    shadow = Image.new("RGBA", img.size, (0, 0, 0, 0))
    ImageDraw.Draw(shadow).polygon([(x + 1.5 * k, y + 2 * k) for x, y in pts], fill=(0, 0, 0, 70))
    img = Image.alpha_composite(img, shadow)
    d = ImageDraw.Draw(img)
    d.polygon(pts, fill="white")
    inner = [(2 * k + x * s, 2 * k + y * s) for x, y in
             [(1.6, 3.6), (1.6, 13.4), (4.6, 10.4), (7.6, 17.2), (8.2, 16.9), (5.3, 10.5), (9.2, 10.5)]]
    d.polygon(inner, fill=(20, 20, 24))
    return img.resize((img.width // k, img.height // k), Image.LANCZOS)


def framing(size: tuple[int, int]):
    """The plain border, the window's rounded corners and its shadow for a picture of `size`: (base, mask)."""
    from PIL import Image, ImageDraw, ImageFilter
    w, h = size
    canvas_size = (w + 2 * PAD, h + 2 * PAD)
    mask = Image.new("L", (w * 4, h * 4), 0)
    ImageDraw.Draw(mask).rounded_rectangle((0, 0, w * 4 - 1, h * 4 - 1), radius=8 * 4, fill=255)
    mask = mask.resize((w, h), Image.LANCZOS)
    shadow = Image.new("RGBA", canvas_size, (0, 0, 0, 0))
    ImageDraw.Draw(shadow).rounded_rectangle((PAD, PAD + 4, PAD + w, PAD + h + 4), radius=10, fill=(40, 20, 80, 70))
    shadow = shadow.filter(ImageFilter.GaussianBlur(9))
    return Image.alpha_composite(Image.new("RGBA", canvas_size, BACKDROP + (255,)), shadow), mask


def still(rec: Recorder, target: Path) -> None:
    """One picture of the browser's windows as they are, framed as the GIFs are, without a pointer."""
    picture = rec.grab()
    if picture is None:
        raise RuntimeError("no picture was taken")
    base, mask = framing(picture.size)
    base.paste(picture, (PAD, PAD), mask)
    base.convert("RGB").save(target, optimize=True)


def compose(rec: Recorder, out_dir: Path) -> int:
    """The frames of the GIF, FPS a second, each the newest picture with the pointer and the clicks drawn."""
    from PIL import Image, ImageDraw, ImageFilter
    if not rec.frames:
        raise RuntimeError("no picture was taken")
    first = rec.frames[0][1]
    w, h = first.size
    canvas_size = (w + 2 * PAD, h + 2 * PAD)
    base, mask = framing(first.size)
    sprite = pointer_sprite(22)
    factor = w / WINDOW[0]
    end = rec.frames[-1][0]
    count, n, index = 0, int(end * FPS) + 1, 0
    for i in range(n):
        t = i / FPS
        while index + 1 < len(rec.frames) and rec.frames[index + 1][0] <= t:
            index += 1
        frame = base.copy()
        frame.paste(rec.frames[index][1], (PAD, PAD), mask)
        x, y = pointer_at(rec, t)
        px, py = PAD + x * factor, PAD + y * factor
        for c in rec.clicks:
            age = t - c
            if 0 <= age < 0.45:
                r = 6 + 22 * _ease(age / 0.45)
                ring = Image.new("RGBA", canvas_size, (0, 0, 0, 0))
                ImageDraw.Draw(ring).ellipse((px - r, py - r, px + r, py + r), outline=(124, 58, 237,
                                             int(200 * (1 - age / 0.45))), width=3)
                frame = Image.alpha_composite(frame, ring)
        frame.alpha_composite(sprite, (int(px - 2), int(py - 2)))
        frame.convert("RGB").save(out_dir / f"f{i:05d}.png")
        count += 1
    return count


def encode(frames_dir: Path, target: Path) -> None:
    """A GIF with a palette made for it, changes only where pictures change, and looped."""
    palette = frames_dir / "palette.png"
    pattern = str(frames_dir / "f%05d.png")
    subprocess.run(["ffmpeg", "-v", "error", "-y", "-framerate", str(FPS), "-i", pattern, "-vf",
                    "palettegen=max_colors=256:stats_mode=diff", str(palette)], check=True)
    subprocess.run(["ffmpeg", "-v", "error", "-y", "-framerate", str(FPS), "-i", pattern, "-i", str(palette),
                    "-lavfi", "paletteuse=dither=sierra2_4a:diff_mode=rectangle", "-loop", "0", str(target)],
                   check=True)


# ---------------------------------------------------------------- scenes

def probe(browser: Path, work: Path, out: Path) -> None:
    """A trial: the page, one picture, the elements UI Automation sees."""
    profile = work / "profile"
    cert, key, spki = certificate(work)
    with Server(cert, key) as server:
        warm_up(browser, profile, server.port, spki)
        proc = launch(browser, profile, server.port, spki, f"https://{NEWS}/cities/bicycle-commute")
        try:
            port = devtools_port(profile)
            ws = page(port, f"https://{NEWS}/")
            time.sleep(4)
            rec = Recorder(proc.pid)
            rec.t0 = time.perf_counter()
            frame = rec.grab()
            frame.save(out / "probe.png")
            (out / "probe.json").write_text(json.dumps({"windows": windows(proc.pid), "elements": elements(proc.pid),
                                                        "size": evaluate(ws, "[outerWidth, innerWidth, outerHeight, "
                                                                             "innerHeight, devicePixelRatio]")},
                                                       indent=1), encoding="utf-8")
            ws.close()
        finally:
            subprocess.run(["taskkill", "/T", "/F", "/PID", str(proc.pid)], capture_output=True)


class Scene:
    """A browser on the demo page, with helpers to work it as a person does while a Recorder runs."""

    def __init__(self, browser: Path, work: Path, path: str = "/cities/bicycle-commute", extra: tuple = ()):
        self.browser, self.work, self.path, self.extra = browser, work, path, extra

    def __enter__(self):
        profile = self.work / "profile"
        cert, key, spki = certificate(self.work)
        self.server = Server(cert, key).__enter__()
        warm_up(self.browser, profile, self.server.port, spki, self.extra)
        self.proc = launch(self.browser, profile, self.server.port, spki, f"https://{NEWS}{self.path}", self.extra)
        self.port = devtools_port(profile)
        self.tab = page(self.port, f"https://{NEWS}/")
        time.sleep(3)
        self.hwnd, self.rect = windows(self.proc.pid)[0]
        return self

    def __exit__(self, *exc):
        try:
            self.tab.close()
        except OSError:
            pass
        subprocess.run(["taskkill", "/T", "/F", "/PID", str(self.proc.pid)], capture_output=True)
        self.server.__exit__(*exc)

    def element(self, name_start: str, small: bool = True) -> dict:
        """A button of the window by the start of its name; `small`: the address bar's, not the toolbar's."""
        found = [e for e in elements(self.proc.pid) if e["name"].startswith(name_start)
                 and e["kind"] == "ControlType.Button"]
        found.sort(key=lambda e: e["h"])
        if not found:
            raise RuntimeError(f"no button {name_start!r}")
        e = found[0] if small else found[-1]
        # in the window, in real pixels
        return dict(e, x=e["x"] - self.rect[0], y=e["y"] - self.rect[1])

    def to_dip(self, x: float, y: float) -> tuple[float, float]:
        return x / SCALE, y / SCALE

    def click_button(self, rec: Recorder, e: dict, seconds: float = 0.8) -> None:
        cx, cy = e["x"] + e["w"] / 2, e["y"] + e["h"] / 2
        rec.move(*self.to_dip(cx, cy), seconds)
        time.sleep(0.15)
        rec.click()
        post_click(self.hwnd, int(cx), int(cy))

    def menu(self, timeout: float = 15, prefix: str = "chrome://adblock-menu") -> WebSocket:
        """The open menu's page (a menu keeps a hidden page ready for the next opening: that one is skipped)."""
        deadline = time.monotonic() + timeout
        while time.monotonic() < deadline:
            for t in targets(self.port):
                if t.get("url", "").startswith(prefix) and t.get("webSocketDebuggerUrl"):
                    ws = WebSocket(t["webSocketDebuggerUrl"])
                    if evaluate(ws, "document.visibilityState") == "visible":
                        return ws
                    ws.close()
            time.sleep(0.2)
        raise RuntimeError("the menu did not open")

    def close_menu(self, menu: WebSocket) -> None:
        """Escape, as a person closes a menu."""
        for kind in ("keyDown", "keyUp"):
            menu.call("Input.dispatchKeyEvent", type=kind, key="Escape", code="Escape",
                      windowsVirtualKeyCode=27, nativeVirtualKeyCode=27)
        menu.close()

    def point_in_menu(self, rec: Recorder, menu: WebSocket, element: str, seconds: float = 0.7) -> list:
        """Points at an element of the open menu (`element`: an expression for it); its box in the menu."""
        box = [0, 0, 0, 0]
        for _ in range(50):                 # laid out once the menu shows
            box = evaluate(menu, f"(() => {{ const b = ({element}).getBoundingClientRect(); "
                                 "return [b.x, b.y, b.width, b.height, innerWidth]; })()")
            if box and box[2] > 0:
                break
            time.sleep(0.1)
        ax, ay = rec.anchor
        width = (box[4] + 14) * SCALE                # the page and the panel's shadow on both sides
        left = ax + 6 * SCALE - width               # the menu's window, as grab() places it
        top = ay - 4 * SCALE
        x = left / SCALE + 7 + box[0] + box[2] / 2
        y = top / SCALE + 5 + box[1] + box[3] / 2
        rec.move(x, y, seconds)
        menu.call("Input.dispatchMouseEvent", type="mouseMoved", x=box[0] + box[2] / 2, y=box[1] + box[3] / 2)
        return box

    def click_in_menu(self, rec: Recorder, menu: WebSocket, element_id: str, seconds: float = 0.7) -> None:
        """Points at an element of the open menu and clicks it."""
        self.point_in_menu(rec, menu, f"document.getElementById('{element_id}')", seconds)
        time.sleep(0.15)
        rec.click()
        evaluate(menu, f"document.getElementById('{element_id}').click()")


def adblock(browser: Path, work: Path, target: Path, keep: bool) -> None:
    """The shield counts what it blocked; its menu turns blocking off for the site and on again."""
    with Scene(browser, work) as s:
        shield = s.element("Thoron adblock:")
        with Recorder(s.proc.pid) as rec:
            time.sleep(1.6)
            rec.anchor = (shield["x"] + shield["w"], shield["y"] + shield["h"])
            s.click_button(rec, shield)
            time.sleep(0.9)
            menu = s.menu()
            time.sleep(1.2)
            s.click_in_menu(rec, menu, "power")              # off for this site: the page loads again, ads too
            time.sleep(1.3)
            s.close_menu(menu)
            rec.move(WINDOW[0] * 0.74, 112, 0.8)           # the page's header: nothing to click there
            time.sleep(3.0)
            rec.anchor = (shield["x"] + shield["w"], shield["y"] + shield["h"])
            s.click_button(rec, s.element("Thoron adblock"))
            time.sleep(0.9)
            menu = s.menu()
            time.sleep(0.9)
            s.click_in_menu(rec, menu, "power")              # on again
            time.sleep(1.3)
            s.close_menu(menu)
            rec.move(WINDOW[0] * 0.5, WINDOW[1] * 0.7, 0.9)
            time.sleep(2.4)
        frames = work / "frames"
        frames.mkdir(exist_ok=True)
        compose(rec, frames)
        encode(frames, target)
        if keep:
            print(f"frames kept in {frames}")


# The demo mailbox: every name and address is made up (example.com and its kind are reserved for this).
MAIL_USER, MAIL_PASSWORD = "alex@example.com", "demo-only-app-password"
SEEN = ("Example News <letters@example.org>", "This week in cities")
MAIL = [("Maya Chen <maya@example.com>", "Lunch on Friday?"),
        ("Lakeside Rail <tickets@example.net>", "Your tickets for Saturday"),
        ("Build server <ci@example.org>", "Nightly build passed")]
NEW_MAIL = ("Jordan Lee <jordan@example.com>", "Photos from the weekend")


def _message(sender: str, subject: str) -> bytes:
    return f"From: {sender}\r\nSubject: {subject}\r\n\r\n".encode("ascii")


def mail(browser: Path, work: Path, target: Path, keep: bool) -> None:
    """Thoron M-Notifier: the unread count by the address bar, the menu with the newest messages, new mail."""
    from tools.qa.mail_imap_check import ImapServer, imap_date
    with ImapServer(MAIL_USER, MAIL_PASSWORD) as imap:
        now = time.time()
        # one message read already; the three that count come once the mailbox is watched
        imap.messages = [(1, imap_date(now - 86400 * 2), _message(*SEEN))]
        extra = ("--enable-features=ThoronMailNotifier", f"--thoron-mail-imap-for-testing=127.0.0.1:{imap.port}")
        with Scene(browser, work, extra=extra) as s:
            # the mailbox is added on the M-Notifier's own page, in a tab of its own, closed again before recording
            created = json.loads(urllib.request.urlopen(urllib.request.Request(
                f"http://127.0.0.1:{s.port}/json/new?chrome://mail-notifier.top-chrome/", method="PUT"),
                timeout=10).read())
            settings = WebSocket(created["webSocketDebuggerUrl"])
            time.sleep(2)
            ask = ("import('chrome://resources/js/cr.js').then((cr) => cr.sendWithPromise({})).then(JSON.stringify)")
            for _ in range(40):
                state = json.loads(evaluate(settings, ask.format('"getMailState"')) or "{}")
                if state.get("canAddMailbox"):
                    break
                time.sleep(0.25)
            account = {"email": MAIL_USER, "password": MAIL_PASSWORD, "host": "imap.example.com", "port": 993,
                       "user": "", "webmail": ""}
            evaluate(settings, ask.format(f'"addImapAccount", {json.dumps(account)}'))
            evaluate(settings, "chrome.send('setChoice', ['messages', 'on']); chrome.send('checkNow', []); 1")
            time.sleep(4)
            imap.messages += [(n + 2, imap_date(now - 3600 * (3 - n)), _message(*m)) for n, m in enumerate(MAIL)]
            evaluate(settings, "chrome.send('checkNow', []); 1")
            time.sleep(4)
            settings.close()
            urllib.request.urlopen(f"http://127.0.0.1:{s.port}/json/close/{created['id']}", timeout=10).read()
            time.sleep(2)
            envelope = s.element("Thoron M-Notifier", small=False)
            # the menu opened and closed once: its page stays, hidden, and is told to look for mail
            post_click(s.hwnd, envelope["x"] + envelope["w"] // 2, envelope["y"] + envelope["h"] // 2)
            time.sleep(1.5)
            s.close_menu(s.menu(prefix="chrome://mail-notifier"))
            time.sleep(1.5)
            warm = next(WebSocket(x["webSocketDebuggerUrl"]) for x in targets(s.port)
                        if x.get("url", "").startswith("chrome://mail-notifier") and x.get("webSocketDebuggerUrl"))
            with Recorder(s.proc.pid) as rec:
                time.sleep(0.8)
                # a new message comes in: the envelope counts it
                imap.messages.append((len(imap.messages) + 1, imap_date(time.time()), _message(*NEW_MAIL)))
                evaluate(warm, "chrome.send('checkNow', []); 1")
                time.sleep(1.7)
                rec.anchor = (envelope["x"] + envelope["w"], envelope["y"] + envelope["h"])
                s.click_button(rec, envelope)
                time.sleep(0.8)
                menu = s.menu(prefix="chrome://mail-notifier")
                time.sleep(1.2)
                # the row of the new message: the parent of the line that holds its subject
                newest = ("[...document.querySelectorAll('*')].find((e) => !e.children.length && "
                          f"e.textContent.trim() === {json.dumps(NEW_MAIL[1])}).parentElement")
                s.point_in_menu(rec, menu, newest, 0.8)
                time.sleep(1.8)
                s.close_menu(menu)
                warm.close()
                rec.move(WINDOW[0] * 0.7, 190, 0.8)
                time.sleep(1.8)
            frames = work / "frames"
            frames.mkdir(exist_ok=True)
            compose(rec, frames)
            encode(frames, target)
            if keep:
                print(f"frames kept in {frames}")


def shots(browser: Path, work: Path, out: Path) -> list[Path]:
    """Still pictures: Thoron adblock's dashboard and its filter lists. (The About page is left out: with no
    network the test browser says it could not look for an update.)"""
    made = []
    with Scene(browser, work) as s:
        rec = Recorder(s.proc.pid)
        rec.t0 = time.perf_counter()

        def show(url: str, name: str, after: str = "", wait: float = 2.5) -> None:
            s.tab.call("Page.navigate", url=url)
            time.sleep(wait)
            if after:
                evaluate(s.tab, after)
                time.sleep(1.2)
            target = out / name
            still(rec, target)
            made.append(target)

        show("chrome://adblock/", "thoron-adblock-dashboard.png")
        show("chrome://adblock/#lists", "thoron-adblock-lists.png")
    return made


def main(argv: list[str]) -> int:
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("--browser", type=Path, required=True)
    p.add_argument("--scene", choices=("probe", "adblock", "mail", "shots"), required=True,
                   help="probe: one picture and the elements UI Automation sees, for a new scene")
    p.add_argument("--out", type=Path, required=True)
    p.add_argument("--work", type=Path)
    p.add_argument("--keep-frames", action="store_true")
    a = p.parse_args(argv)
    a.out.mkdir(parents=True, exist_ok=True)
    work = Path(tempfile.mkdtemp(prefix="demo-", dir=a.work)) if a.work else Path(tempfile.mkdtemp(prefix="demo-"))
    try:
        if a.scene == "probe":
            probe(a.browser, work, a.out)
        elif a.scene == "adblock":
            adblock(a.browser, work, a.out / "thoron-adblock.gif", a.keep_frames)
        elif a.scene == "shots":
            for made in shots(a.browser, work, a.out):
                print(f"wrote {made}")
        elif a.scene == "mail":
            mail(a.browser, work, a.out / "thoron-m-notifier.gif", a.keep_frames)
        return 0
    finally:
        if not a.keep_frames:
            shutil.rmtree(work, ignore_errors=True)


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
