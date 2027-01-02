# Video and audio playback (ROADMAP Q.8)

`thoron-qa-browser video-check` (crates/qa-browser) plays every common format to its end in a test browser and
counts the frames it
drops. The clips are made on the PC with ffmpeg (a moving test pattern and a tone), 4 seconds each at 60
frames a second, and a local server serves them. A clip passes when it plays to its end and drops under 1 %
of its frames. A video or stream must report a positive frame count and a valid number of dropped frames.
Only the six audio clips can pass without these counts.

For the Windows hardware matrix, `thoron-qa-browser codec-check --adapter all` reads the adapters from
`chrome://gpu`. Each hardware adapter needs a distinct ID. When the check requests one, that ID must be the
only active one. A missing GPU list or a list of software adapters alone fails the check. Use
`--adapter default` to test only the browser's choice. The codec check counts frames between two readings after warmup.
It allows up to and including `--drops` percent, which defaults to 1.

```
thoron-qa-browser video-check --browser <out>\thoron.exe --work <scratch dir> [--out report.json]
```

## Results, 2026-12-02

Thoron 0.1.1 (build 159.0.8154.3401, Chromium 159.0.8154.34, Windows x64 AVX2), a new profile, a window of
its own, on a Windows 11 x64 desktop with a current graphics card. "GPU" means the browser said the format is
decoded power-efficiently (`MediaCapabilities.decodingInfo`), which is decoding by the graphics card.

| Clip | Video | Audio | Size | Played | Dropped frames | Decoded by |
|---|---|---|---|---|---|---|
| `h264-aac.mp4` | H.264 | AAC | 1080p60 | to the end | 0 of 240 | GPU |
| `hevc-aac.mp4` | H.265 (HEVC) | AAC | 1080p60 | to the end | 0 of 240 | GPU |
| `hevc10-aac.mp4` | H.265, 10 bit | AAC | 1080p60 | to the end | 0 of 240 | GPU |
| `av1-aac.mp4` | AV1 | AAC | 1080p60 | to the end | 0 of 240 | GPU |
| `av1-opus.webm` | AV1 | Opus | 1080p60 | to the end | 0 of 240 | GPU |
| `vp9-opus.webm` | VP9 | Opus | 1080p60 | to the end | 0 of 240 | GPU |
| `vp9-10bit.webm` | VP9, 10 bit | Opus | 1080p60 | to the end | 0 of 240 | GPU |
| `vp8-vorbis.webm` | VP8 | Vorbis | 1080p60 | to the end | 0 of 240 | processor |
| `h264-4k60.mp4` | H.264 | - | 4K, 60 | to the end | 0 of 240 | GPU |
| `hevc-4k60.mp4` | H.265 | - | 4K, 60 | to the end | 0 of 240 | GPU |
| `av1-4k60.mp4` | AV1 | - | 4K, 60 | to the end | 1 of 240 | GPU |
| `vp9-4k60.webm` | VP9 | - | 4K, 60 | to the end | 1 of 240 | GPU |
| `h264-aac.mp4` as a stream (Media Source Extensions) | H.264 | AAC | 1080p60 | to the end | 0 of 240 | |
| `av1-aac.mp4` as a stream | AV1 | AAC | 1080p60 | to the end | 0 of 240 | |
| `tone.mp3`, `tone.flac`, `tone.opus.ogg`, `tone.vorbis.ogg`, `tone.m4a`, `tone.wav` | | MP3, FLAC, Opus, Vorbis, AAC, WAV | | to the end | | |

All 20 clips passed. The run on the 0.1.1 installer's own files gave the same results at 1080p.

## What it does not cover

- Protected video (Widevine): the browser downloads Widevine from Google when a site needs it, which needs
  the network; this check runs without it.
- Other PCs: which formats the GPU decodes depends on the graphics card. Without one that decodes a format,
  the processor does, and a 4K clip can drop frames on a slow processor.
- Matroska (`.mkv`) files: Chromium does not play them, and neither does Thoron.
