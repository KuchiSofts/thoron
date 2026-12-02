#!/usr/bin/env python3
# Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the LICENSE file.
"""Video and audio in Thoron: every common format played for real, and how smoothly (ROADMAP Q.8).

The smoke test asks the browser which formats it claims to play. This check plays them. ffmpeg makes short
test clips on the PC (a moving test pattern with a tone, so no file comes from anywhere else), a local server
serves them, and a test browser with a window (off the screen, on a new profile, with its GPU) plays each one
to the end. For every clip it records:

    plays      the clip played to its end without an error
    frames     frames shown and frames dropped (HTMLVideoElement.getVideoPlaybackQuality)
    smooth     what the browser says about decoding it (MediaCapabilities.decodingInfo: supported, smooth,
               power efficient, which means decoded by the GPU)

A clip passes when it plays to the end and drops under 1 % of its frames; "power efficient" is reported, not
required (it depends on the PC's GPU). Streaming sites feed video through Media Source Extensions, so the
H.264 and AV1 clips are played that way too.

    py -3 -I tools/qa/video_check.py --browser <out>\\thoron.exe --work <scratch dir> [--out <report.json>]
Exit status 0 when every clip passes.
"""
import argparse
import http.server
import json
import shutil
import subprocess
import sys
import tempfile
import threading
import time
import urllib.request
from pathlib import Path

if __package__ in (None, ""):  # running as a script under `py -3 -I`: make `tools` importable
    sys.path.insert(0, str(Path(__file__).resolve().parents[2]))
from tools.qa.cdp import WebSocket  # noqa: E402

SECONDS = 4
SOURCE = ["-f", "lavfi", "-i", f"testsrc2=size=1920x1080:rate=60:duration={SECONDS}",
          "-f", "lavfi", "-i", f"sine=frequency=440:duration={SECONDS}"]
# name: (file, ffmpeg video and audio options, MIME type with codecs, played through MSE too)
CLIPS = {
    "h264-aac.mp4": (["-c:v", "libx264", "-preset", "veryfast", "-pix_fmt", "yuv420p", "-c:a", "aac"],
                     'video/mp4; codecs="avc1.640028, mp4a.40.2"'),
    "hevc-aac.mp4": (["-c:v", "libx265", "-preset", "veryfast", "-tag:v", "hvc1", "-pix_fmt", "yuv420p",
                      "-x265-params", "log-level=error", "-c:a", "aac"],
                     'video/mp4; codecs="hvc1.1.6.L120.90, mp4a.40.2"'),
    "hevc10-aac.mp4": (["-c:v", "libx265", "-preset", "veryfast", "-tag:v", "hvc1", "-pix_fmt", "yuv420p10le",
                        "-x265-params", "log-level=error", "-c:a", "aac"],
                       'video/mp4; codecs="hvc1.2.4.L120.90, mp4a.40.2"'),
    "av1-aac.mp4": (["-c:v", "libaom-av1", "-cpu-used", "8", "-row-mt", "1", "-b:v", "4M", "-pix_fmt", "yuv420p",
                     "-c:a", "aac"], 'video/mp4; codecs="av01.0.09M.08, mp4a.40.2"'),
    "av1-opus.webm": (["-c:v", "libaom-av1", "-cpu-used", "8", "-row-mt", "1", "-b:v", "4M", "-pix_fmt", "yuv420p",
                       "-c:a", "libopus"], 'video/webm; codecs="av01.0.09M.08, opus"'),
    "vp9-opus.webm": (["-c:v", "libvpx-vp9", "-deadline", "realtime", "-cpu-used", "8", "-row-mt", "1",
                       "-b:v", "4M", "-c:a", "libopus"], 'video/webm; codecs="vp09.00.40.08, opus"'),
    "vp9-10bit.webm": (["-c:v", "libvpx-vp9", "-deadline", "realtime", "-cpu-used", "8", "-row-mt", "1",
                        "-b:v", "4M", "-pix_fmt", "yuv420p10le", "-profile:v", "2", "-c:a", "libopus"],
                       'video/webm; codecs="vp09.02.40.10, opus"'),
    "vp8-vorbis.webm": (["-c:v", "libvpx", "-deadline", "realtime", "-cpu-used", "8", "-b:v", "4M",
                         "-c:a", "libvorbis"], 'video/webm; codecs="vp8, vorbis"'),
}
AUDIO = {
    "tone.mp3": (["-c:a", "libmp3lame"], "audio/mpeg"),
    "tone.flac": (["-c:a", "flac"], "audio/flac"),
    "tone.opus.ogg": (["-c:a", "libopus"], 'audio/ogg; codecs="opus"'),
    "tone.vorbis.ogg": (["-c:a", "libvorbis"], 'audio/ogg; codecs="vorbis"'),
    "tone.m4a": (["-c:a", "aac"], 'audio/mp4; codecs="mp4a.40.2"'),
    "tone.wav": (["-c:a", "pcm_s16le"], "audio/wav"),
}
MSE = ("h264-aac.mp4", "av1-aac.mp4")           # also played as a stream, fragmented as streaming sites do
# 4K at 60 frames a second, the hard case for smoothness: made with the GPU's encoder when ffmpeg has one (a 4K
# AV1 clip takes minutes on the processor), else with the processor's, else left out
FOUR_K = {
    "h264-4k60.mp4": ((["-c:v", "h264_nvenc", "-preset", "p4", "-b:v", "20M"],
                       ["-c:v", "libx264", "-preset", "ultrafast", "-b:v", "20M"]), 'video/mp4; codecs="avc1.640033"'),
    "hevc-4k60.mp4": ((["-c:v", "hevc_nvenc", "-preset", "p4", "-tag:v", "hvc1", "-b:v", "20M"],
                       ["-c:v", "libx265", "-preset", "ultrafast", "-tag:v", "hvc1", "-x265-params", "log-level=error",
                        "-b:v", "20M"]), 'video/mp4; codecs="hvc1.1.6.L153.90"'),
    "av1-4k60.mp4": ((["-c:v", "av1_nvenc", "-preset", "p4", "-b:v", "20M"],), 'video/mp4; codecs="av01.0.13M.08"'),
    "vp9-4k60.webm": ((["-c:v", "libvpx-vp9", "-deadline", "realtime", "-cpu-used", "8", "-row-mt", "1",
                        "-b:v", "20M"],), 'video/webm; codecs="vp09.00.51.08"'),
}
DROPPED_LIMIT = 1.0                             # percent of the frames

PAGE = """<!doctype html><meta charset="utf-8"><title>video check</title><body style="margin:0;background:#000">
<script>
async function playFile(url, type, video) {
  const v = document.createElement(video ? 'video' : 'audio');
  v.muted = true; v.autoplay = true; v.playsInline = true;
  if (video) { v.width = 960; v.height = 540; }
  document.body.replaceChildren(v);
  const info = video && navigator.mediaCapabilities ? await navigator.mediaCapabilities.decodingInfo({
    type: 'file', video: {contentType: type.split(';')[0] + '; codecs="' +
    type.split('codecs="')[1].split('"')[0].split(',')[0].trim() + '"',
    width: url.includes('4k') ? 3840 : 1920, height: url.includes('4k') ? 2160 : 1080,
    bitrate: url.includes('4k') ? 20000000 : 4000000, framerate: 60}}).catch(() => null) : null;
  const ended = new Promise((done) => { v.onended = () => done('ended'); v.onerror = () => done('error');
    setTimeout(() => done('timeout'), 20000); });
  v.src = url;
  const how = await ended;
  const q = video && v.getVideoPlaybackQuality ? v.getVideoPlaybackQuality() : null;
  return {how, error: v.error ? v.error.message || String(v.error.code) : '', canPlay: v.canPlayType(type),
          frames: q ? q.totalVideoFrames : null, dropped: q ? q.droppedVideoFrames : null,
          supported: info ? info.supported : null, smooth: info ? info.smooth : null,
          powerEfficient: info ? info.powerEfficient : null};
}
async function playStream(url, type) {
  const v = document.createElement('video');
  v.muted = true; v.autoplay = true; v.width = 960; v.height = 540;
  document.body.replaceChildren(v);
  if (!window.MediaSource || !MediaSource.isTypeSupported(type)) return {how: 'unsupported'};
  const ms = new MediaSource();
  v.src = URL.createObjectURL(ms);
  await new Promise((r) => ms.addEventListener('sourceopen', r, {once: true}));
  const sb = ms.addSourceBuffer(type);
  const data = await (await fetch(url)).arrayBuffer();
  await new Promise((r) => { sb.addEventListener('updateend', r, {once: true}); sb.appendBuffer(data); });
  ms.endOfStream();
  const how = await new Promise((done) => { v.onended = () => done('ended'); v.onerror = () => done('error');
    setTimeout(() => done('timeout'), 20000); });
  const q = v.getVideoPlaybackQuality();
  return {how, error: v.error ? v.error.message || String(v.error.code) : '',
          frames: q.totalVideoFrames, dropped: q.droppedVideoFrames};
}
</script></body>"""


def make_clips(folder: Path) -> None:
    folder.mkdir(parents=True, exist_ok=True)
    for name, (options, _) in CLIPS.items():
        subprocess.run(["ffmpeg", "-v", "error", "-y", *SOURCE, *options, "-shortest", str(folder / name)],
                       check=True)
    for name, (options, _) in AUDIO.items():
        subprocess.run(["ffmpeg", "-v", "error", "-y", "-f", "lavfi", "-i", f"sine=frequency=440:duration={SECONDS}",
                        *options, str(folder / name)], check=True)
    encoders = subprocess.run(["ffmpeg", "-hide_banner", "-encoders"], capture_output=True, text=True).stdout
    made = []
    for name, (choices, _) in FOUR_K.items():
        for options in choices:
            if f" {options[1]} " not in encoders:
                continue
            done = subprocess.run(["ffmpeg", "-v", "error", "-y", "-f", "lavfi", "-i",
                                   f"testsrc2=size=3840x2160:rate=60:duration={SECONDS}", *options, "-pix_fmt",
                                   "yuv420p", str(folder / name)], capture_output=True)
            if done.returncode == 0:
                made.append(name)
                break
    (folder / "four-k.json").write_text(json.dumps(made), encoding="utf-8")
    for name in MSE:                            # fragmented, as a stream is sent
        subprocess.run(["ffmpeg", "-v", "error", "-y", "-i", str(folder / name), "-c", "copy", "-movflags",
                        "frag_keyframe+empty_moov+default_base_moof", str(folder / f"frag-{name}")], check=True)


class Server:
    def __init__(self, folder: Path):
        class Handler(http.server.SimpleHTTPRequestHandler):
            def __init__(self, *a, **k):
                super().__init__(*a, directory=str(folder), **k)

            def log_message(self, *a):
                pass

            def do_GET(self):
                if self.path == "/":
                    body = PAGE.encode()
                    self.send_response(200)
                    self.send_header("Content-Type", "text/html; charset=utf-8")
                    self.send_header("Content-Length", str(len(body)))
                    self.end_headers()
                    self.wfile.write(body)
                    return
                super().do_GET()

        Handler.extensions_map = dict(http.server.SimpleHTTPRequestHandler.extensions_map,
                                      **{".webm": "video/webm", ".mp4": "video/mp4", ".ogg": "audio/ogg",
                                         ".flac": "audio/flac", ".m4a": "audio/mp4", ".mp3": "audio/mpeg"})
        self._httpd = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Handler)
        self._httpd.daemon_threads = True
        self.port = self._httpd.server_address[1]

    def __enter__(self):
        threading.Thread(target=self._httpd.serve_forever, daemon=True).start()
        return self

    def __exit__(self, *exc):
        self._httpd.shutdown()
        self._httpd.server_close()


def problems(results: dict) -> list[str]:
    out = []
    for name, r in results.items():
        if r.get("how") != "ended":
            out.append(f"{name}: did not play to the end ({r.get('how')}; {r.get('error') or 'no error'})")
        elif r.get("frames"):
            share = 100 * (r.get("dropped") or 0) / r["frames"]
            if share >= DROPPED_LIMIT:
                out.append(f"{name}: dropped {r['dropped']} of {r['frames']} frames ({share:.1f} %)")
    return out


def run(browser: Path, work: Path) -> dict:
    clips = work / "clips"
    make_clips(clips)
    profile = Path(tempfile.mkdtemp(prefix="video-", dir=work))
    results = {}
    with Server(clips) as server:
        proc = subprocess.Popen([str(browser), f"--user-data-dir={profile}", "--no-first-run",
                                 "--no-default-browser-check", "--disable-background-networking",
                                 "--autoplay-policy=no-user-gesture-required", "--window-position=-4000,-4000",
                                 "--window-size=1280,800", "--disable-features=CalculateNativeWinOcclusion",
                                 "--disable-backgrounding-occluded-windows", "--remote-debugging-address=127.0.0.1",
                                 "--remote-debugging-port=0", f"http://127.0.0.1:{server.port}/"],
                                stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        try:
            port = None
            for _ in range(120):
                try:
                    port = int((profile / "DevToolsActivePort").read_text().split()[0])
                    break
                except (OSError, ValueError, IndexError):
                    time.sleep(0.5)
            page = None
            for _ in range(60):
                targets = json.loads(urllib.request.urlopen(f"http://127.0.0.1:{port}/json/list", timeout=10).read())
                page = next((t for t in targets if t.get("url", "").startswith(f"http://127.0.0.1:{server.port}")),
                            None)
                if page:
                    break
                time.sleep(0.5)
            ws = WebSocket(page["webSocketDebuggerUrl"])
            time.sleep(2)

            def call(expression: str) -> dict:
                reply = ws.call("Runtime.evaluate", expression=expression, awaitPromise=True, returnByValue=True)
                return reply.get("result", {}).get("value") or {"how": "no answer", "error": json.dumps(reply)[:200]}

            for name, (_, kind) in CLIPS.items():
                results[name] = call(f"playFile({json.dumps('/' + name)}, {json.dumps(kind)}, true)")
            for name, (_, kind) in AUDIO.items():
                results[name] = call(f"playFile({json.dumps('/' + name)}, {json.dumps(kind)}, false)")
            for name in json.loads((clips / "four-k.json").read_text(encoding="utf-8")):
                kind = FOUR_K[name][1]
                results[name] = call(f"playFile({json.dumps('/' + name)}, {json.dumps(kind)}, true)")
            for name in MSE:
                kind = CLIPS[name][1]
                results[f"stream {name}"] = call(f"playStream({json.dumps('/frag-' + name)}, {json.dumps(kind)})")
            ws.close()
        finally:
            subprocess.run(["taskkill", "/T", "/F", "/PID", str(proc.pid)], capture_output=True)
            shutil.rmtree(profile, ignore_errors=True)
    return results


def main(argv: list[str]) -> int:
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("--browser", type=Path, required=True)
    p.add_argument("--work", type=Path, required=True)
    p.add_argument("--out", type=Path)
    a = p.parse_args(argv)
    if not shutil.which("ffmpeg"):
        print("video check: ffmpeg is needed to make the test clips")
        return 1
    a.work.mkdir(parents=True, exist_ok=True)
    results = run(a.browser, a.work)
    for name, r in results.items():
        frames = f"{r.get('dropped')}/{r.get('frames')} dropped" if r.get("frames") is not None else ""
        gpu = {True: "GPU", False: "CPU", None: ""}[r.get("powerEfficient")]
        print(f"{name:22} {r.get('how', ''):9} {frames:16} {gpu:4} {r.get('error') or ''}")
    if a.out:
        a.out.write_text(json.dumps(results, indent=1), encoding="utf-8")
    found = problems(results)
    for problem in found:
        print(f"FAIL  {problem}")
    print(f"VIDEO CHECK: {'PASSED' if not found else f'FAILED ({len(found)} problem(s))'} ({len(results)} clips)")
    return 1 if found else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
