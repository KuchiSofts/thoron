# Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the LICENSE file.
"""Offline benchmark harness (ROADMAP Q.1)."""
import json
import tempfile
import time
import unittest
from unittest import mock
import urllib.request
from pathlib import Path

from tools.qa import bench

PROCS = [
    {"pid": 1, "ppid": 0, "ws": 100, "cpu": 5.0},
    {"pid": 10, "ppid": 1, "ws": 1000, "cpu": 1.0},     # browser
    {"pid": 11, "ppid": 10, "ws": 200, "cpu": 0.5},     # renderer
    {"pid": 12, "ppid": 10, "ws": 300, "cpu": 0.25},    # gpu
    {"pid": 13, "ppid": 11, "ws": 50, "cpu": 0.25},     # grandchild
    {"pid": 20, "ppid": 1, "ws": 9999, "cpu": 9.0},     # unrelated
]


class TreeTests(unittest.TestCase):
    def test_tree_includes_every_descendant_and_nothing_else(self):
        self.assertEqual(sorted(p["pid"] for p in bench.tree(PROCS, 10)), [10, 11, 12, 13])

    def test_totals(self):
        self.assertEqual(bench.total(PROCS, 10, "ws"), 1550)
        self.assertEqual(bench.total(PROCS, 10, "cpu"), 2.0)

    def test_missing_root_is_an_error(self):
        with self.assertRaises(bench.BenchError):
            bench.tree(PROCS, 99)

    def test_a_cycle_of_reused_ids_ends(self):
        # Windows reuses ids: 30 names 31 as its parent and 31 names 30 (a stuck benchmark run, 2026-11-20)
        procs = PROCS + [{"pid": 30, "ppid": 31, "ws": 1, "cpu": 0.0}, {"pid": 31, "ppid": 30, "ws": 2, "cpu": 0.0},
                         {"pid": 32, "ppid": 32, "ws": 4, "cpu": 0.0}]
        self.assertEqual(sorted(p["pid"] for p in bench.tree(procs, 30)), [30, 31])
        self.assertEqual(bench.total(procs, 31, "ws"), 3)
        self.assertEqual([p["pid"] for p in bench.tree(procs, 32)], [32])


class StatsTests(unittest.TestCase):
    def test_median_and_spread(self):
        s = bench.summarise([100.0, 102.0, 98.0, 101.0, 99.0])
        self.assertEqual(s["median"], 100.0)
        self.assertAlmostEqual(s["spread_pct"], 4.0)
        self.assertEqual(s["runs"], 5)
        self.assertFalse(s["repeatable"])           # 4 % > 3 %

    def test_repeatable_within_three_percent(self):
        self.assertTrue(bench.summarise([100.0, 101.0, 99.5])["repeatable"])

    def test_near_zero_measure_uses_its_floor(self):
        values = [0.10, 0.14, 0.12, 0.11, 0.13]          # 33 % spread, 0.04 points apart
        self.assertFalse(bench.summarise(values)["repeatable"])
        s = bench.summarise(values, bench.REPEATABLE_FLOOR["idle_cpu_pct"])
        self.assertTrue(s["repeatable"])
        self.assertAlmostEqual(s["range"], 0.04)
        self.assertFalse(bench.summarise([0.1, 0.5, 0.3], 0.1)["repeatable"])   # 0.4 points apart

    def test_markdown_names_the_floor(self):
        md = bench.to_markdown({"browser": "thoron", "version": "158",
                                "idle_cpu_pct": bench.summarise([0.10, 0.14, 0.12], 0.1)})
        self.assertIn("within 0.1 of each other (they were within 0.04)", md)

    def test_needs_three_runs(self):
        with self.assertRaises(bench.BenchError):
            bench.summarise([1.0, 2.0])


class SeriesTests(unittest.TestCase):
    def test_series_agree_although_a_single_run_was_thrown_off(self):
        # one slow run in the second series (another program's work) makes the per-run spread large; the
        # medians of the three series still agree within 3 %
        s = bench.summarise_series([[250, 252, 255, 251, 253], [251, 297, 254, 250, 252], [249, 253, 252, 251, 254]])
        self.assertEqual(s["series_medians"], [252.0, 252.0, 252.0])
        self.assertTrue(s["series_repeatable"])
        self.assertFalse(s["repeatable"])               # the per-run spread is still reported, and above 3 %
        self.assertEqual(s["runs"], 15)

    def test_series_that_disagree_are_not_repeatable(self):
        s = bench.summarise_series([[100, 101, 102], [110, 111, 112]])
        self.assertEqual(s["series_spread_pct"], round(10 / 106 * 100, 1))
        self.assertFalse(s["series_repeatable"])

    def test_a_measure_near_zero_uses_its_floor_across_series(self):
        s = bench.summarise_series([[0.0, 0.1, 0.0], [0.1, 0.1, 0.0]], floor=0.1)
        self.assertTrue(s["series_repeatable"])

    def test_the_report_shows_both_spreads(self):
        results = {"browser": "thoron.exe", "version": "",
                   "startup_ms": bench.summarise_series([[250, 252, 255], [251, 297, 254], [249, 253, 252]])}
        md = bench.to_markdown(results)
        self.assertIn("Medians of the series", md)
        self.assertIn("252.0, 254.0, 252.0", md)


class PingServerTests(unittest.TestCase):
    def test_records_the_first_ping_and_serves_the_page(self):
        with bench.PingServer() as server:
            page = urllib.request.urlopen(server.url("page"), timeout=5).read().decode("utf-8")
            self.assertIn("/ping", page)
            self.assertNotIn("http://", page.replace(server.base, ""))   # nothing outside the local server
            t0 = time.perf_counter()
            urllib.request.urlopen(server.url("ping"), timeout=5).read()
            self.assertTrue(server.wait(5))
            self.assertGreaterEqual(server.first_ping, t0)


    def test_the_first_ping_is_timed_with_the_fine_clock(self):
        # monotonic() ticks only every 15.6 ms on Windows, 5 % of a start; perf_counter() does not
        with bench.PingServer() as server, mock.patch.object(bench.time, "perf_counter", return_value=1234.5):
            urllib.request.urlopen(server.url("ping"), timeout=5).read()
            self.assertTrue(server.wait(5))
        self.assertEqual(server.first_ping, 1234.5)

    def test_each_start_opens_a_copy_of_the_one_prepared_profile(self):
        import tempfile
        from pathlib import Path
        seen = []

        def launch(browser, profile, urls, devtools=False):
            seen.append(((profile / "made-by-a-start").read_text(), profile))
            urllib.request.urlopen(urls[0].replace("/page", "/ping"), timeout=5).read()
            return mock.Mock()

        with tempfile.TemporaryDirectory() as tmp:
            work = Path(tmp)
            template = work / "template"
            template.mkdir()
            (template / "made-by-a-start").write_text("yes")
            with mock.patch.object(bench, "startup_template", return_value=template), \
                    mock.patch.object(bench, "_launch", side_effect=launch), \
                    mock.patch.object(bench, "_stop", side_effect=lambda proc, profile: bench.shutil.rmtree(profile)):
                values = bench.run_startup(Path("thoron.exe"), work, 3)
            self.assertEqual(len(values), 3)
            self.assertEqual([made for made, _ in seen], ["yes"] * 3)
            self.assertEqual(len({profile for _, profile in seen}), 3)          # a copy of its own each time
            self.assertNotIn(template, [profile for _, profile in seen])         # never the prepared one itself
            self.assertFalse(template.exists())                                 # removed at the end

    def test_a_template_that_fails_is_stopped_and_removed(self):
        # a page that never loads, DevTools that do not answer, a launch that fails: a clear error, the browser's
        # tree stopped and no half-made profile left in the work folder
        def no_answer(path, timeout):
            raise OSError("DevTools did not answer")

        for name, patches, want in (
                ("never loads", {"_launch": lambda *a, **k: mock.Mock(), "PingServer": None}, "did not load"),
                ("devtools", {"_launch": lambda *a, **k: mock.Mock(), "_port_file": no_answer}, "DevTools did not"),
                ("launch", {"_launch": mock.Mock(side_effect=OSError("no such program"))}, "no such program")):
            with self.subTest(name), tempfile.TemporaryDirectory() as tmp:
                work = Path(tmp)
                stopped = []
                server = mock.MagicMock()
                server.__enter__.return_value.wait.return_value = name != "never loads"
                server.__enter__.return_value.url.return_value = "http://127.0.0.1:1/page"
                with mock.patch.object(bench, "PingServer", return_value=server), \
                        mock.patch.object(bench, "_launch", patches["_launch"]), \
                        mock.patch.object(bench, "_port_file", patches.get("_port_file", no_answer)), \
                        mock.patch.object(bench.time, "sleep"), \
                        mock.patch.object(bench, "_stop", side_effect=lambda proc, profile: (
                            stopped.append(proc), bench.shutil.rmtree(profile))):
                    with self.assertRaises(bench.BenchError) as raised:
                        bench.startup_template(Path("thoron.exe"), work, timeout=1)
                self.assertIn(want, str(raised.exception))
                self.assertEqual(list(work.iterdir()), [])
                self.assertEqual(len(stopped), 0 if name == "launch" else 1)

    def test_the_browsers_look_for_no_proxy(self):
        # Windows' proxy detection (WPAD) held some starts 400 ms; the harness's pages are all on 127.0.0.1
        with mock.patch.object(bench.subprocess, "Popen") as popen:
            bench._launch(bench.Path("thoron.exe"), bench.Path("p"), ["http://127.0.0.1:1/page"])
        self.assertIn("--no-proxy-server", popen.call_args.args[0])
        self.assertEqual(bench.Path(bench.__file__).read_text(encoding="utf-8").count("NO_PROXY,"), 5)

    def test_listens_on_loopback_only(self):
        with bench.PingServer() as server:
            self.assertTrue(server.base.startswith("http://127.0.0.1:"))


class ReportTests(unittest.TestCase):
    def test_markdown_and_json(self):
        results = {"browser": "thoron.exe", "version": "158.0.8127.30",
                   "startup_ms": bench.summarise([500.0, 505.0, 495.0])}
        md = bench.to_markdown(results)
        self.assertIn("| startup_ms | 500.0 | 2.0 % | 3 | yes |", md)
        json.loads(json.dumps(results))


class WarmupTests(unittest.TestCase):
    def test_start_up_takes_its_own_number_of_runs(self):
        import tempfile
        from pathlib import Path
        asked = {}

        def fake(name):
            def measure(browser, work, runs, *rest):
                asked[name] = runs
                return [100.0] * runs
            return measure

        with tempfile.TemporaryDirectory() as tmp, \
                mock.patch.object(bench, "run_startup", fake("startup")), \
                mock.patch.object(bench, "run_memory", fake("memory")), \
                mock.patch.object(bench, "run_idle_cpu", fake("idle")), \
                mock.patch("builtins.print"):
            out = Path(tmp) / "r.json"
            self.assertEqual(bench.main(["--browser", "b.exe", "--work", tmp, "--runs", "5", "--warmup", "2",
                                         "--out", str(out)]), 0)
            self.assertEqual(asked, {"startup": bench.STARTUP_RUNS + 2, "memory": 7, "idle": 7})
            self.assertEqual(json.loads(out.read_text(encoding="utf-8"))["startup_ms"]["runs"], bench.STARTUP_RUNS)
            bench.main(["--browser", "b.exe", "--work", tmp, "--startup-runs", "9", "--warmup", "1", "--out", str(out)])
            self.assertEqual(asked["startup"], 10)

    def test_the_warmup_runs_are_dropped(self):
        self.assertEqual(bench.without_warmup([1469.0, 515.0, 563.0, 719.0, 672.0, 600.0], 1),
                         [515.0, 563.0, 719.0, 672.0, 600.0])
        self.assertEqual(bench.without_warmup([1.0, 2.0, 3.0], 0), [1.0, 2.0, 3.0])



class ProfilesTests(unittest.TestCase):
    def test_the_picker_is_told_by_its_address(self):
        self.assertTrue(bench.picker_ready([{"type": "browser_ui", "url": "chrome://profile-picker/"}]))
        self.assertFalse(bench.picker_ready([{"type": "page", "url": "chrome://newtab/"}]))
        self.assertFalse(bench.picker_ready([]))
        self.assertEqual(len(bench.PROFILES), 4)

    def test_four_windows_are_four_pages(self):
        pages = [{"type": "page", "url": "chrome://newtab/"}] * 3
        self.assertFalse(bench.profile_windows_ready(pages))
        self.assertFalse(bench.profile_windows_ready(pages + [{"type": "service_worker", "url": "x"}]))
        self.assertTrue(bench.profile_windows_ready(pages + [{"type": "page", "url": "about:blank"}]))

    def test_the_four_profiles_open_together(self):
        import tempfile
        from pathlib import Path
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            (root / "Local State").write_text(json.dumps({"profile": {"info_cache": {}}}), encoding="utf-8")
            bench.windows_template(root)
            state = json.loads((root / "Local State").read_text(encoding="utf-8"))
            self.assertIs(state["profile"]["show_picker_on_startup"], False)
            self.assertEqual(state["profile"]["last_active_profiles"], list(bench.PROFILES))
            self.assertIn("info_cache", state["profile"])


class DevToolsPortTests(unittest.TestCase):
    """The port file is read only once the browser has written it (an empty file is still being written)."""

    def test_an_empty_file_is_waited_for(self):
        import tempfile
        import threading
        from pathlib import Path
        with tempfile.TemporaryDirectory() as folder:
            profile = Path(folder).resolve()
            port_file = profile / "DevToolsActivePort"
            port_file.write_text("", encoding="utf-8")
            later = threading.Timer(0.5, lambda: port_file.write_text("9\n/devtools/browser/x\n", encoding="utf-8"))
            later.start()
            started = time.monotonic()
            bench._open_tabs(profile, [], timeout=10)
            later.join()
            self.assertGreaterEqual(time.monotonic() - started, 0.4)

    def test_no_file_in_time(self):
        import tempfile
        from pathlib import Path
        with tempfile.TemporaryDirectory() as folder:
            with self.assertRaises(bench.BenchError):
                bench._open_tabs(Path(folder), [], timeout=0.5)


if __name__ == "__main__":
    unittest.main()
