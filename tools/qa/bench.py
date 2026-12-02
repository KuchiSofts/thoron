#!/usr/bin/env python3
# Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the LICENSE file.
"""Offline benchmark harness (ROADMAP Q.1): start-up time, memory (private bytes) with 1 and 20 tabs, idle CPU.

Every run uses a throwaway profile of its own in --work (for start-up, a copy of a profile that one earlier start
made, as a returning person's is), the sandbox stays on, and every page comes from a
local server on 127.0.0.1, so nothing leaves the machine and no real profile is touched. Each value is
measured --runs times (start-up --startup-runs times, 30 unless given), after --warmup runs that are measured and dropped (the first start of a series
reads the program from disk and is much slower than the rest; on a PC in use it doubled the start-up time
and the memory of 20 tabs); the report gives the median and the spread ((max - min) / median), and marks a
value repeatable when the spread is within 3 %. Idle CPU is a value near 0, and 3 % of 0.1 % of the
processor is less than one timer of the browser adds, so it counts as repeatable when its runs are within
0.1 points of the whole processor (REPEATABLE_FLOOR). The online suites (Speedometer 3, JetStream 2,
MotionMark) are `tools/qa/online_bench.py`.

With --series N the whole measurement is made N times, one series after the other, and each measure also gets
the median of each series and their spread ((max - min) / median of the medians): the suite is repeatable when
the medians of its series agree within 3 % (or within the floor), whatever single runs did. The release gate
(tools/qa/perf_gate.py) compares medians, so that is the repeatability it needs; a single run on a PC in use can
still be thrown off by other work, and the per-run spread stays in the report beside it. The overall median and
per-run spread are then those of every run of every series. The baseline is measured in series, so a release
benchmark for the gate is too (--series 3); the gate refuses one in single runs.
    py -3 -I tools/qa/bench.py --browser <out>\\thoron.exe --work C:\\thoron-build\\bench --runs 5 --warmup 1
        --series 3 --out docs/perf/<name>.json --md docs/perf/<name>.md
"""
import argparse
import http.server
import json
import os
import shutil
import statistics
import subprocess
import sys
import tempfile
import threading
import time
from pathlib import Path

if __package__ in (None, ""):  # running as a script under `py -3 -I`: make `tools` importable
    sys.path.insert(0, str(Path(__file__).resolve().parents[2]))

REPEATABLE_PCT = 3.0
# Measures near 0 that are also repeatable when their runs are this close, in the measure's own unit.
REPEATABLE_FLOOR = {"idle_cpu_pct": 0.1}
PAGE = ("<!doctype html><html><head><meta charset='utf-8'><title>bench</title></head><body>"
        "<h1>Thoron bench</h1><p>" + "Lorem ipsum dolor sit amet. " * 200 + "</p>"
        "<script>addEventListener('load', () => fetch('/ping').catch(() => {}));</script></body></html>")


# Start-up varies most from one run to the next: on this PC, quiet, single starts spread with a standard deviation
# of 14.5 ms (5 % of a start). Three series of 5 starts had medians within 3 % in 43 % of 2000 trials drawn from 96
# real starts, of 30 starts in 98 % (2026-11-27), so start-up takes 30 runs; the others keep --runs.
STARTUP_RUNS = 30

# Every page of the harness is on 127.0.0.1. With Windows' "Automatically detect settings" on (its default), a
# browser first looks for a proxy (WPAD), and every first page waits for that: on this PC Windows asked DHCP for it
# again in 2 minutes of every 7, and each start in them took about 400 ms more (2026-11-27, the browser's start-up
# trace). That measures the network's proxy detection, not the browser, so the harness's browsers use no proxy.
NO_PROXY = "--no-proxy-server"


class BenchError(Exception):
    pass


def tree(procs: list[dict], root: int) -> list[dict]:
    by_pid = {p["pid"]: p for p in procs}
    if root not in by_pid:
        raise BenchError(f"process {root} is not running")
    # Windows reuses process ids, so a parent id may name a newer process: two processes can then name each
    # other as parent. Each process is taken once, or the walk would never end.
    out, todo, seen = [], [root], {root}
    while todo:
        pid = todo.pop()
        out.append(by_pid[pid])
        for p in procs:
            if p["ppid"] == pid and p["pid"] not in seen:
                seen.add(p["pid"])
                todo.append(p["pid"])
    return out


def total(procs: list[dict], root: int, key: str):
    return sum(p[key] for p in tree(procs, root))


def without_warmup(values: list[float], warmup: int) -> list[float]:
    """`values` without the first `warmup` of them."""
    return values[warmup:]


def summarise(values: list[float], floor: float = 0.0) -> dict:
    """Median and spread of `values`; repeatable when the spread is within 3 %, or when the runs are
    within `floor` of each other (for a measure near 0)."""
    if len(values) < 3:
        raise BenchError("at least 3 runs are needed")
    med = statistics.median(values)
    rng = max(values) - min(values)
    spread = rng / med * 100 if med else 0.0
    return {"median": round(med, 1), "spread_pct": round(spread, 1), "range": round(rng, 2), "runs": len(values),
            "repeatable": spread <= REPEATABLE_PCT or rng <= floor, "values": [round(v, 1) for v in values]}


class PingServer:
    """Serves PAGE at /page and records the first /ping, on 127.0.0.1 only."""

    def __init__(self):
        outer = self
        self.first_ping = None
        self._event = threading.Event()

        class Handler(http.server.BaseHTTPRequestHandler):
            def do_GET(self):
                if self.path.startswith("/ping"):
                    if outer.first_ping is None:
                        outer.first_ping = time.perf_counter()   # monotonic() ticks only every 15.6 ms on Windows
                        outer._event.set()
                    body, kind = b"ok", "text/plain"
                else:
                    body, kind = PAGE.encode("utf-8"), "text/html; charset=utf-8"
                self.send_response(200)
                self.send_header("Content-Type", kind)
                self.send_header("Content-Length", str(len(body)))
                self.end_headers()
                self.wfile.write(body)

            def log_message(self, *args):
                pass

        self._server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Handler)
        self.base = f"http://127.0.0.1:{self._server.server_address[1]}"

    def url(self, name: str) -> str:
        return f"{self.base}/{name}"

    def wait(self, timeout: float) -> bool:
        return self._event.wait(timeout)

    def __enter__(self):
        threading.Thread(target=self._server.serve_forever, daemon=True).start()
        return self

    def __exit__(self, *exc):
        self._server.shutdown()
        self._server.server_close()


def _processes() -> list[dict]:
    """pid, parent, private memory (bytes; working set on Linux) and CPU time (s) of every process."""
    if os.name == "nt":
        script = ("Get-CimInstance Win32_Process | Select-Object ProcessId,ParentProcessId,PrivatePageCount,"
                  "KernelModeTime,UserModeTime | ConvertTo-Json -Compress")
        out = subprocess.run(["powershell", "-NoProfile", "-NonInteractive", "-Command", script],
                             capture_output=True, text=True, encoding="utf-8", errors="replace", timeout=60).stdout
        return [{"pid": p["ProcessId"], "ppid": p["ParentProcessId"], "ws": int(p.get("PrivatePageCount") or 0),
                 "cpu": (int(p.get("KernelModeTime") or 0) + int(p.get("UserModeTime") or 0)) / 1e7}
                for p in json.loads(out or "[]")]
    procs, tick, page = [], os.sysconf("SC_CLK_TCK"), os.sysconf("SC_PAGE_SIZE")
    for d in Path("/proc").iterdir():
        if d.name.isdigit():
            try:
                f = (d / "stat").read_text().rsplit(")", 1)[1].split()
                procs.append({"pid": int(d.name), "ppid": int(f[1]), "cpu": (int(f[11]) + int(f[12])) / tick,
                              "ws": int((d / "statm").read_text().split()[1]) * page})
            except (OSError, IndexError, ValueError):
                continue
    return procs


def _launch(browser: Path, profile: Path, urls: list[str], devtools: bool = False) -> subprocess.Popen:
    extra = ["--remote-debugging-address=127.0.0.1", "--remote-debugging-port=0"] if devtools else []
    return subprocess.Popen([str(browser), "--headless=new", f"--user-data-dir={profile}", "--no-first-run",
                             "--no-default-browser-check", NO_PROXY, *extra, *urls],
                            stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, start_new_session=os.name != "nt")


def _stop(proc: subprocess.Popen, profile: Path) -> None:
    if os.name == "nt":
        subprocess.run(["taskkill", "/T", "/F", "/PID", str(proc.pid)], capture_output=True)
    else:
        import signal
        try:
            os.killpg(proc.pid, signal.SIGKILL)
        except OSError:
            pass
    try:
        proc.wait(timeout=20)
    except subprocess.TimeoutExpired:
        pass
    time.sleep(2)
    shutil.rmtree(profile, ignore_errors=True)


def startup_template(browser: Path, work: Path, timeout: float = 60) -> Path:
    """A returning person's profile: made by one start with the local page and closed through DevTools, as a
    person closes the browser. Start-up is measured on copies of it: a new empty profile makes the browser build
    the whole profile on the disk first, which added about 280 ms and most of the spread (2026-11-27, A/B on
    this PC: copies 305 to 355 ms in 8 starts of 12, new profiles 444 to 1034 ms)."""
    path = Path(tempfile.mkdtemp(prefix="bench-template-", dir=work))
    proc = None
    try:
        with PingServer() as server:
            proc = _launch(browser, path, [server.url("page")], devtools=True)
            if not server.wait(timeout):
                raise BenchError(f"the page did not load within {timeout} s")
            time.sleep(5)
            _close_by_devtools(_port_file(path, timeout))
            proc.wait(timeout=30)
    except Exception as exc:
        # the browser's whole tree is stopped and the half-made template removed, whatever failed
        if proc is not None:
            _stop(proc, path)
        else:
            shutil.rmtree(path, ignore_errors=True)
        if isinstance(exc, subprocess.TimeoutExpired):
            raise BenchError("the browser did not close") from None
        if isinstance(exc, BenchError):
            raise
        raise BenchError(f"could not prepare the start-up profile: {exc}") from exc
    time.sleep(2)
    # what a running browser leaves: Windows' lockfile; Linux's Singleton links, which point nowhere once it is
    # closed and would stop copytree
    for name in ("DevToolsActivePort", "lockfile", "SingletonLock", "SingletonSocket", "SingletonCookie"):
        (path / name).unlink(missing_ok=True)
    return path


def run_startup(browser: Path, work: Path, runs: int, timeout: float = 60) -> list[float]:
    """The time until the local page answers, each start on its own copy of startup_template()."""
    template = startup_template(browser, work, timeout)
    values = []
    try:
        for _ in range(runs):
            profile = Path(tempfile.mkdtemp(prefix="bench-", dir=work))
            shutil.rmtree(profile)
            shutil.copytree(template, profile)
            with PingServer() as server:
                start = time.perf_counter()
                proc = _launch(browser, profile, [server.url("page")])
                try:
                    if not server.wait(timeout):
                        raise BenchError(f"the page did not load within {timeout} s")
                    values.append((server.first_ping - start) * 1000)
                finally:
                    _stop(proc, profile)
    finally:
        shutil.rmtree(template, ignore_errors=True)
    return values


PROFILES = ("Default", "Profile 1", "Profile 2", "Profile 3")


def _close_by_devtools(port: int) -> None:
    import urllib.request
    from tools.qa.cdp import WebSocket
    version = json.loads(urllib.request.urlopen(f"http://127.0.0.1:{port}/json/version", timeout=10).read())
    ws = WebSocket(version["webSocketDebuggerUrl"])
    try:
        ws.call("Browser.close")
    except (ConnectionError, OSError):
        pass
    finally:
        ws.close()


def _port_file(user_data: Path, limit: float = 60) -> int:
    end = time.perf_counter() + limit
    path = user_data / "DevToolsActivePort"
    while time.perf_counter() < end:
        try:
            return int(path.read_text().splitlines()[0])
        except (OSError, ValueError, IndexError):
            time.sleep(0.01)
    raise BenchError("DevTools did not start")


def profiles_template(browser: Path, work: Path) -> Path:
    """A folder of profiles with the four of PROFILES, each made by a start of its own."""
    root = Path(tempfile.mkdtemp(prefix="profiles-", dir=work))
    for name in PROFILES:
        (root / "DevToolsActivePort").unlink(missing_ok=True)
        proc = subprocess.Popen([str(browser), "--headless=new", f"--user-data-dir={root}", "--no-first-run",
                                 "--no-default-browser-check", NO_PROXY, f"--profile-directory={name}",
                                 "--remote-debugging-address=127.0.0.1", "--remote-debugging-port=0",
                                 "about:blank"], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        try:
            port = _port_file(root)
            time.sleep(2)
            _close_by_devtools(port)
            proc.wait(timeout=30)
        except (BenchError, OSError, subprocess.TimeoutExpired):
            _stop(proc, Path(tempfile.mkdtemp(prefix="stopped-", dir=work)))
            raise
    (root / "DevToolsActivePort").unlink(missing_ok=True)
    return root


def picker_ready(listing: list[dict]) -> bool:
    """Whether the targets DevTools lists hold the loaded profile picker."""
    return any(str(t.get("url", "")).startswith("chrome://profile-picker") for t in listing)


def run_startup_profiles(browser: Path, work: Path, runs: int, timeout: float = 60) -> list[float]:
    """Start-up with 4 profiles: the time until the profile picker, which such a start shows, has loaded."""
    import urllib.request
    template = profiles_template(browser, work)
    values = []
    try:
        for _ in range(runs):
            profile = Path(tempfile.mkdtemp(prefix="bench-", dir=work))
            shutil.rmtree(profile)
            shutil.copytree(template, profile)
            start = time.perf_counter()
            proc = subprocess.Popen([str(browser), "--headless=new", f"--user-data-dir={profile}",
                                     "--no-first-run", "--no-default-browser-check", NO_PROXY,
                                     "--remote-debugging-address=127.0.0.1", "--remote-debugging-port=0"],
                                    stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
            try:
                port = _port_file(profile, timeout)
                end = start + timeout
                while True:
                    try:
                        with urllib.request.urlopen(f"http://127.0.0.1:{port}/json/list", timeout=2) as reply:
                            if picker_ready(json.loads(reply.read())):
                                values.append((time.perf_counter() - start) * 1000)
                                break
                    except OSError:
                        pass
                    if time.perf_counter() > end:
                        raise BenchError(f"the profile picker did not load within {timeout} s")
                    time.sleep(0.01)
            finally:
                _stop(proc, profile)
    finally:
        shutil.rmtree(template, ignore_errors=True)
    return values


def open_page_at_start(browser: Path, template: Path) -> None:
    """Each profile of `template` set, through its own Settings page, to open a page at start (Chromium does not
    open a further profile's window that would only show a New Tab page, and it protects this setting against a
    changed file)."""
    import urllib.request
    from tools.qa.cdp import WebSocket
    for name in PROFILES:
        (template / "DevToolsActivePort").unlink(missing_ok=True)
        proc = subprocess.Popen([str(browser), "--headless=new", f"--user-data-dir={template}", "--no-first-run",
                                 "--no-default-browser-check", NO_PROXY, f"--profile-directory={name}",
                                 "--remote-debugging-address=127.0.0.1", "--remote-debugging-port=0",
                                 "about:blank"], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        try:
            port = _port_file(template)
            time.sleep(2)
            opened = urllib.request.Request(f"http://127.0.0.1:{port}/json/new?chrome://settings/", method="PUT")
            page = json.loads(urllib.request.urlopen(opened, timeout=10).read())
            time.sleep(3)
            ws = WebSocket(page["webSocketDebuggerUrl"])
            try:
                for pref, value in (("session.restore_on_startup", 4), ("session.startup_urls", ["about:blank"])):
                    ws.call("Runtime.evaluate", awaitPromise=True, expression=(
                        f"new Promise((ok) => chrome.settingsPrivate.setPref({json.dumps(pref)}, "
                        f"{json.dumps(value)}, '', () => ok(1)))"))
            finally:
                ws.close()
            time.sleep(1)
            _close_by_devtools(port)
            proc.wait(timeout=30)
        except (BenchError, OSError, KeyError, ValueError, subprocess.TimeoutExpired) as exc:
            _stop(proc, Path(tempfile.mkdtemp(prefix="stopped-", dir=template.parent)))
            raise BenchError(f"could not set {name} to open a page at start: {exc}") from exc
    (template / "DevToolsActivePort").unlink(missing_ok=True)


def windows_template(template: Path) -> None:
    """The four profiles of `template` set to open together, as after an exit with four windows open: no profile
    picker at start, and the four named as the last ones open (Local State)."""
    path = template / "Local State"
    state = json.loads(path.read_text(encoding="utf-8"))
    profile = state.setdefault("profile", {})
    profile["show_picker_on_startup"] = False
    profile["last_active_profiles"] = list(PROFILES)
    path.write_text(json.dumps(state), encoding="utf-8")


def profile_windows_ready(listing: list[dict]) -> bool:
    """Whether the targets DevTools lists hold a page of each of the four profiles' windows (the browser has one
    DevTools endpoint for all its profiles)."""
    return sum(1 for t in listing if t.get("type") == "page") >= len(PROFILES)


def run_startup_profile_windows(browser: Path, work: Path, runs: int, timeout: float = 60) -> list[float]:
    """Start-up with 4 profiles that open their windows at once (no picker): the time until the four windows'
    pages are there. A headless browser opens one profile only, so this start has real windows; they open
    minimized, out of a person's way."""
    import urllib.request
    template = profiles_template(browser, work)
    open_page_at_start(browser, template)
    windows_template(template)
    values = []
    try:
        for _ in range(runs):
            profile = Path(tempfile.mkdtemp(prefix="bench-", dir=work))
            shutil.rmtree(profile)
            shutil.copytree(template, profile)
            start = time.perf_counter()
            proc = subprocess.Popen([str(browser), f"--user-data-dir={profile}", "--no-first-run",
                                     "--no-default-browser-check", NO_PROXY, "--start-minimized",
                                     "--disable-background-networking", "--disable-component-update",
                                     "--remote-debugging-address=127.0.0.1", "--remote-debugging-port=0"],
                                    stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
            try:
                port = _port_file(profile, timeout)
                end = start + timeout
                while True:
                    try:
                        with urllib.request.urlopen(f"http://127.0.0.1:{port}/json/list", timeout=2) as reply:
                            if profile_windows_ready(json.loads(reply.read())):
                                values.append((time.perf_counter() - start) * 1000)
                                break
                    except OSError:
                        pass
                    if time.perf_counter() > end:
                        raise BenchError(f"the four profiles' windows did not open within {timeout} s")
                    time.sleep(0.01)
            finally:
                _stop(proc, profile)
    finally:
        shutil.rmtree(template, ignore_errors=True)
    return values


def _open_tabs(profile: Path, urls: list[str], timeout: float = 30) -> None:
    """Open more tabs through the test profile's DevTools endpoint (127.0.0.1, random port): the headless
    browser does not open several command-line URLs."""
    import urllib.request
    port_file = profile / "DevToolsActivePort"
    deadline = time.monotonic() + timeout
    port = 0
    while not port:
        # the browser may still be writing the file: on Windows it cannot be read until then, or it is empty
        try:
            first = port_file.read_text(encoding="utf-8").splitlines()[:1]
            port = int(first[0]) if first and first[0].strip().isdigit() else 0
        except OSError:
            port = 0
        if not port:
            if time.monotonic() > deadline:
                raise BenchError("the browser did not open its DevTools port")
            time.sleep(0.2)
    for url in urls:
        req = urllib.request.Request(f"http://127.0.0.1:{port}/json/new?{url}", method="PUT")
        urllib.request.urlopen(req, timeout=10).read()


def run_memory(browser: Path, work: Path, runs: int, tabs: int, settle: float = 20) -> list[float]:
    values = []
    for _ in range(runs):
        profile = Path(tempfile.mkdtemp(prefix="bench-", dir=work))
        with PingServer() as server:
            proc = _launch(browser, profile, [server.url("page?0")], devtools=tabs > 1)
            try:
                if tabs > 1:
                    _open_tabs(profile, [server.url(f"page?{i}") for i in range(1, tabs)])
                time.sleep(settle)
                values.append(total(_processes(), proc.pid, "ws") / 2**20)
            finally:
                _stop(proc, profile)
    return values


def run_idle_cpu(browser: Path, work: Path, runs: int, seconds: float = 30, settle: float = 15) -> list[float]:
    values, cpus = [], os.cpu_count() or 1
    for _ in range(runs):
        profile = Path(tempfile.mkdtemp(prefix="bench-", dir=work))
        with PingServer() as server:
            proc = _launch(browser, profile, [server.url("page")])
            try:
                time.sleep(settle)
                before = total(_processes(), proc.pid, "cpu")
                time.sleep(seconds)
                after = total(_processes(), proc.pid, "cpu")
                values.append((after - before) / seconds / cpus * 100)
            finally:
                _stop(proc, profile)
    return values


def summarise_series(series: list[list[float]], floor: float = 0.0) -> dict:
    """The summary of every run of every series, with each series' median and how far those medians spread;
    the series agree when that spread is within 3 %, or when the medians are within `floor` of each other."""
    out = summarise([v for values in series for v in values], floor)
    medians = [statistics.median(values) for values in series]
    mid = statistics.median(medians)
    rng = max(medians) - min(medians)
    spread = rng / mid * 100 if mid else 0.0
    out.update({"series": len(series), "series_medians": [round(float(m), 1) for m in medians],
                "series_spread_pct": round(spread, 1),
                "series_repeatable": spread <= REPEATABLE_PCT or rng <= floor})
    return out


def to_markdown(results: dict) -> str:
    series = any(isinstance(s, dict) and "series_medians" in s for s in results.values())
    out = [f"# Benchmark: {results.get('browser', '')} {results.get('version', '')}".rstrip(), ""]
    if series:
        out += ["| Measure | Median | Per-run spread | Runs | Medians of the series | Their spread | "
                "Series agree |", "|---|---|---|---|---|---|---|"]
    else:
        out += ["| Measure | Median | Spread | Runs | Repeatable |", "|---|---|---|---|---|"]
    for key, s in results.items():
        if isinstance(s, dict) and "median" in s and series:
            out.append(f"| {key} | {s['median']} | {s['spread_pct']} % | {s['runs']} | "
                       f"{', '.join(str(m) for m in s['series_medians'])} | {s['series_spread_pct']} % | "
                       f"{'yes' if s['series_repeatable'] else 'no'} |")
        elif isinstance(s, dict) and "median" in s:
            out.append(f"| {key} | {s['median']} | {s['spread_pct']} % | {s['runs']} | "
                       f"{'yes' if s['repeatable'] else 'no'} |")
    for key, floor in REPEATABLE_FLOOR.items():
        if isinstance(results.get(key), dict):
            out += ["", f"{key} is near 0, so it also counts as repeatable when its runs are within {floor} "
                        f"of each other (they were within {results[key].get('range', '?')})."]
    return "\n".join(out) + "\n"


def main(argv: list[str]) -> int:
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("--browser", type=Path, required=True)
    p.add_argument("--work", type=Path, required=True)
    p.add_argument("--runs", type=int, default=5)
    p.add_argument("--startup-runs", type=int, default=STARTUP_RUNS,
                   help=f"runs of the start-up (default {STARTUP_RUNS}: it varies most from one run to the next)")
    p.add_argument("--warmup", type=int, default=1, help="runs measured first and dropped (default 1)")
    p.add_argument("--profiles", action="store_true", help="also start-up with 4 profiles: until the profile "
                   "picker such a start shows has loaded")
    p.add_argument("--profile-windows", action="store_true", help="only start-up with 4 profiles that open their "
                   "windows at once: until the four windows' pages are there (real, minimized windows)")
    p.add_argument("--series", type=int, default=1, help="make the whole measurement this many times and "
                   "report how far the medians of the series spread (default 1)")
    p.add_argument("--label", default="")
    p.add_argument("--out", type=Path, required=True)
    p.add_argument("--md", type=Path)
    a = p.parse_args(argv)
    a.work.mkdir(parents=True, exist_ok=True)
    if a.profile_windows:
        try:
            results = {"browser": a.label or a.browser.name, "version": "", "warmup": a.warmup,
                       "startup_4_profile_windows_ms": summarise(without_warmup(
                           run_startup_profile_windows(a.browser, a.work, a.runs + a.warmup), a.warmup))}
        except BenchError as exc:
            print(f"bench: {exc}", file=sys.stderr)
            return 1
        a.out.parent.mkdir(parents=True, exist_ok=True)
        a.out.write_text(json.dumps(results, indent=2) + "\n", encoding="utf-8")
        print(json.dumps(results["startup_4_profile_windows_ms"]))
        return 0
    try:
        measures = {"startup_ms": lambda: run_startup(a.browser, a.work, a.startup_runs + a.warmup),
                    "memory_1_tab_mb": lambda: run_memory(a.browser, a.work, a.runs + a.warmup, 1),
                    "memory_20_tabs_mb": lambda: run_memory(a.browser, a.work, a.runs + a.warmup, 20),
                    "idle_cpu_pct": lambda: run_idle_cpu(a.browser, a.work, a.runs + a.warmup)}
        if a.profiles:
            measures["startup_4_profiles_ms"] = lambda: run_startup_profiles(a.browser, a.work, a.runs + a.warmup)
        runs: dict[str, list[list[float]]] = {key: [] for key in measures}
        for _ in range(max(a.series, 1)):              # one whole series after the other
            for key, measure in measures.items():
                runs[key].append(without_warmup(measure(), a.warmup))
        results = {"browser": a.label or a.browser.name, "version": "", "warmup": a.warmup}
        for key, series in runs.items():
            floor = REPEATABLE_FLOOR.get(key, 0.0)
            results[key] = summarise_series(series, floor) if a.series > 1 else summarise(series[0], floor)
    except BenchError as exc:
        print(f"bench: {exc}", file=sys.stderr)
        return 1
    a.out.parent.mkdir(parents=True, exist_ok=True)
    a.out.write_text(json.dumps(results, indent=2) + "\n", encoding="utf-8")
    if a.md:
        a.md.write_text(to_markdown(results), encoding="utf-8", newline="\n")
    print(to_markdown(results))
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
