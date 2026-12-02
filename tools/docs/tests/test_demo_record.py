# Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the LICENSE file.
"""The demo recorder's own logic: the pointer's path, the framing, the made-up site and its ads. The recording
itself needs a build and Windows, and is checked by eye."""
import importlib.util
import json
import ssl
import tempfile
import unittest
import urllib.request
from pathlib import Path

try:
    from tools.docs.demo import ads, record
except (ImportError, OSError, AttributeError):          # record.py loads user32: Windows only
    record = None
NO_PILLOW = importlib.util.find_spec("PIL") is None        # the pictures are drawn with Pillow
NO_CRYPTOGRAPHY = importlib.util.find_spec("cryptography") is None


@unittest.skipIf(record is None, "the recorder runs on Windows only")
class PointerTests(unittest.TestCase):
    def test_the_pointer_moves_smoothly_and_stays(self):
        rec = record.Recorder(0)
        rec.pointer = (0.0, 0.0)
        rec.moves = [(1.0, 2.0, 100.0, 50.0)]
        self.assertEqual(record.pointer_at(rec, 0.5), (0.0, 0.0))          # before the move
        x, y = record.pointer_at(rec, 1.5)                                   # half way, eased
        self.assertAlmostEqual(x, 50.0)
        self.assertAlmostEqual(y, 25.0)
        self.assertLess(record.pointer_at(rec, 1.1)[0], 10.0)               # slow at the start
        self.assertEqual(record.pointer_at(rec, 3.0), (100.0, 50.0))        # and stays where it went

    @unittest.skipIf(NO_PILLOW, "Pillow is not installed")
    def test_a_click_ring_and_the_frames_of_a_recording(self):
        from PIL import Image
        rec = record.Recorder(0)
        size = (record.FRAME_W, 600)
        rec.frames = [(0.0, Image.new("RGB", size, "white")), (1.0, Image.new("RGB", size, "black"))]
        rec.clicks = [0.5]
        with tempfile.TemporaryDirectory() as tmp:
            count = record.compose(rec, Path(tmp))
            self.assertEqual(count, record.FPS + 1)                          # one second, both ends
            first = Image.open(Path(tmp) / "f00000.png")
            self.assertEqual(first.size, (size[0] + 2 * record.PAD, size[1] + 2 * record.PAD))
            self.assertEqual(first.getpixel((2, 2)), record.BACKDROP)       # the plain border
            last = Image.open(Path(tmp) / f"f{count - 1:05d}.png")
            self.assertEqual(last.getpixel((record.PAD + 300, record.PAD + 300)), (0, 0, 0))  # the newest picture


@unittest.skipIf(record is None, "the recorder runs on Windows only")
class SiteTests(unittest.TestCase):
    @unittest.skipIf(NO_PILLOW or NO_CRYPTOGRAPHY, "Pillow or cryptography is not installed")
    def test_the_made_up_site_and_its_ads_over_https(self):
        with tempfile.TemporaryDirectory() as tmp:
            cert, key, spki = record.certificate(Path(tmp))
            self.assertEqual(len(spki), 44)                                  # base64 of a SHA-256
            with record.Server(cert, key) as server:
                context = ssl.create_default_context(cafile=str(cert))
                context.check_hostname = False

                def get(host: str, path: str):
                    request = urllib.request.Request(f"https://127.0.0.1:{server.port}{path}", headers={"Host": host})
                    try:
                        with urllib.request.urlopen(request, context=context, timeout=10) as reply:
                            return reply.status, reply.headers.get("Content-Type"), reply.read()
                    except urllib.error.HTTPError as e:
                        return e.code, None, b""

                status, kind, body = get(record.NEWS, "/cities/bicycle-commute")
                self.assertEqual((status, kind), (200, "text/html; charset=utf-8"))
                self.assertIn(b"Example", body)
                for host in record.AD_HOSTS:
                    self.assertIn(host.encode(), body + ads.STICKY_JS.encode() + ads.OVERLAY_JS.encode())
                self.assertEqual(get(record.NEWS, "/elsewhere")[0], 404)
                status, kind, body = get("ib.adnxs.com", "/creative/728x90.png")
                self.assertEqual((status, kind), (200, "image/png"))
                self.assertTrue(body.startswith(b"\x89PNG"))
                self.assertEqual(get("px.moatads.com", "/pixel.gif")[2][:6], b"GIF89a")

    def test_every_name_on_the_site_is_made_up(self):
        page = (record.SITE / "article.html").read_text(encoding="utf-8")
        self.assertNotIn("http://", page)                                    # all over HTTPS, as real sites are
        self.assertIn("news.example", json.dumps(record.NEWS))
        self.assertTrue(record.MAIL_USER.endswith("@example.com"))


if __name__ == "__main__":
    unittest.main()
