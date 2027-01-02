// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! `thoron-qa-browser video-check`: video and audio in Thoron, every common format played for real, and how smoothly
//! (ROADMAP Q.8); see [`DOC`].

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;

use thoron_common::pyjson::{json, Map, Value};
use thoron_qa::cdp::WebSocket;
use thoron_qa::error::{Error, Result};
use thoron_qa::http::{self, Server};
use thoron_qa::{files, process, py};

use crate::{static_files, util};

/// The module's docstring: the help of `thoron-qa-browser video-check`.
pub const DOC: &str = r#"Video and audio in Thoron: every common format played for real, and how smoothly (ROADMAP Q.8).

The smoke test asks the browser which formats it claims to play. This check plays them. ffmpeg makes short
test clips on the PC (a moving test pattern with a tone, so no file comes from anywhere else), a local server
serves them, and a test browser with a window (off the screen, on a new profile, with its GPU) plays each one
to the end. For every clip it records:

    plays      the clip played to its end without an error
    frames     frames shown and frames dropped (HTMLVideoElement.getVideoPlaybackQuality)
    smooth     what the browser says about decoding it (MediaCapabilities.decodingInfo: supported, smooth,
               power efficient, which means decoded by the GPU)

Every clip must play to the end. Video must report a positive frame count and drop under 1 % of those frames.
"Power efficient" depends on the GPU and is reported for reference. Streaming sites feed video through Media Source Extensions, so the
H.264 and AV1 clips are played that way too.

    thoron-qa-browser video-check --browser <out>\thoron.exe --work <scratch dir> [--out <report.json>]
Exit status 0 when every clip passes.
"#;

pub const SECONDS: i64 = 4;

/// The test pattern and the tone every clip is made from.
pub fn source() -> Vec<String> {
    vec![
        "-f".into(),
        "lavfi".into(),
        "-i".into(),
        format!("testsrc2=size=1920x1080:rate=60:duration={SECONDS}"),
        "-f".into(),
        "lavfi".into(),
        "-i".into(),
        format!("sine=frequency=440:duration={SECONDS}"),
    ]
}

/// name: (ffmpeg video and audio options, MIME type with codecs)
pub const CLIPS: [(&str, &[&str], &str); 8] = [
    (
        "h264-aac.mp4",
        &[
            "-c:v", "libx264", "-preset", "veryfast", "-pix_fmt", "yuv420p", "-c:a", "aac",
        ],
        r#"video/mp4; codecs="avc1.640028, mp4a.40.2""#,
    ),
    (
        "hevc-aac.mp4",
        &[
            "-c:v",
            "libx265",
            "-preset",
            "veryfast",
            "-tag:v",
            "hvc1",
            "-pix_fmt",
            "yuv420p",
            "-x265-params",
            "log-level=error",
            "-c:a",
            "aac",
        ],
        r#"video/mp4; codecs="hvc1.1.6.L120.90, mp4a.40.2""#,
    ),
    (
        "hevc10-aac.mp4",
        &[
            "-c:v",
            "libx265",
            "-preset",
            "veryfast",
            "-tag:v",
            "hvc1",
            "-pix_fmt",
            "yuv420p10le",
            "-x265-params",
            "log-level=error",
            "-c:a",
            "aac",
        ],
        r#"video/mp4; codecs="hvc1.2.4.L120.90, mp4a.40.2""#,
    ),
    (
        "av1-aac.mp4",
        &[
            "-c:v",
            "libaom-av1",
            "-cpu-used",
            "8",
            "-row-mt",
            "1",
            "-b:v",
            "4M",
            "-pix_fmt",
            "yuv420p",
            "-c:a",
            "aac",
        ],
        r#"video/mp4; codecs="av01.0.09M.08, mp4a.40.2""#,
    ),
    (
        "av1-opus.webm",
        &[
            "-c:v",
            "libaom-av1",
            "-cpu-used",
            "8",
            "-row-mt",
            "1",
            "-b:v",
            "4M",
            "-pix_fmt",
            "yuv420p",
            "-c:a",
            "libopus",
        ],
        r#"video/webm; codecs="av01.0.09M.08, opus""#,
    ),
    (
        "vp9-opus.webm",
        &[
            "-c:v",
            "libvpx-vp9",
            "-deadline",
            "realtime",
            "-cpu-used",
            "8",
            "-row-mt",
            "1",
            "-b:v",
            "4M",
            "-c:a",
            "libopus",
        ],
        r#"video/webm; codecs="vp09.00.40.08, opus""#,
    ),
    (
        "vp9-10bit.webm",
        &[
            "-c:v",
            "libvpx-vp9",
            "-deadline",
            "realtime",
            "-cpu-used",
            "8",
            "-row-mt",
            "1",
            "-b:v",
            "4M",
            "-pix_fmt",
            "yuv420p10le",
            "-profile:v",
            "2",
            "-c:a",
            "libopus",
        ],
        r#"video/webm; codecs="vp09.02.40.10, opus""#,
    ),
    (
        "vp8-vorbis.webm",
        &[
            "-c:v",
            "libvpx",
            "-deadline",
            "realtime",
            "-cpu-used",
            "8",
            "-b:v",
            "4M",
            "-c:a",
            "libvorbis",
        ],
        r#"video/webm; codecs="vp8, vorbis""#,
    ),
];

pub const AUDIO: [(&str, &[&str], &str); 6] = [
    ("tone.mp3", &["-c:a", "libmp3lame"], "audio/mpeg"),
    ("tone.flac", &["-c:a", "flac"], "audio/flac"),
    ("tone.opus.ogg", &["-c:a", "libopus"], r#"audio/ogg; codecs="opus""#),
    (
        "tone.vorbis.ogg",
        &["-c:a", "libvorbis"],
        r#"audio/ogg; codecs="vorbis""#,
    ),
    ("tone.m4a", &["-c:a", "aac"], r#"audio/mp4; codecs="mp4a.40.2""#),
    ("tone.wav", &["-c:a", "pcm_s16le"], "audio/wav"),
];

/// Also played as a stream, fragmented as streaming sites do.
pub const MSE: [&str; 2] = ["h264-aac.mp4", "av1-aac.mp4"];

/// 4K at 60 frames a second, the hard case for smoothness: made with the GPU's encoder when ffmpeg has one (a 4K
/// AV1 clip takes minutes on the processor), else with the processor's, else left out.
pub const FOUR_K: [(&str, &[&[&str]], &str); 4] = [
    (
        "h264-4k60.mp4",
        &[
            &["-c:v", "h264_nvenc", "-preset", "p4", "-b:v", "20M"],
            &["-c:v", "libx264", "-preset", "ultrafast", "-b:v", "20M"],
        ],
        r#"video/mp4; codecs="avc1.640033""#,
    ),
    (
        "hevc-4k60.mp4",
        &[
            &["-c:v", "hevc_nvenc", "-preset", "p4", "-tag:v", "hvc1", "-b:v", "20M"],
            &[
                "-c:v",
                "libx265",
                "-preset",
                "ultrafast",
                "-tag:v",
                "hvc1",
                "-x265-params",
                "log-level=error",
                "-b:v",
                "20M",
            ],
        ],
        r#"video/mp4; codecs="hvc1.1.6.L153.90""#,
    ),
    (
        "av1-4k60.mp4",
        &[&["-c:v", "av1_nvenc", "-preset", "p4", "-b:v", "20M"]],
        r#"video/mp4; codecs="av01.0.13M.08""#,
    ),
    (
        "vp9-4k60.webm",
        &[&[
            "-c:v",
            "libvpx-vp9",
            "-deadline",
            "realtime",
            "-cpu-used",
            "8",
            "-row-mt",
            "1",
            "-b:v",
            "20M",
        ]],
        r#"video/webm; codecs="vp09.00.51.08""#,
    ),
];

/// Percent of the frames.
pub const DROPPED_LIMIT: f64 = 1.0;

pub const PAGE: &str = r#"<!doctype html><meta charset="utf-8"><title>video check</title><body style="margin:0;background:#000">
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
</script></body>"#;

/// The handler's `extensions_map`: Python's own, and these.
pub const EXTENSIONS: [(&str, &str); 10] = [
    (".gz", "application/gzip"),
    (".Z", "application/octet-stream"),
    (".bz2", "application/x-bzip2"),
    (".xz", "application/x-xz"),
    (".webm", "video/webm"),
    (".mp4", "video/mp4"),
    (".ogg", "audio/ogg"),
    (".flac", "audio/flac"),
    (".m4a", "audio/mp4"),
    (".mp3", "audio/mpeg"),
];

/// `subprocess.run(command, check=True)`: CalledProcessError (here an OSError) when it failed.
fn checked(command: &mut Command) -> Result<()> {
    let status = command.status()?;
    if status.success() {
        return Ok(());
    }
    let words: Vec<String> = std::iter::once(command.get_program())
        .chain(command.get_args())
        .map(|a| thoron_common::python::repr(&a.to_string_lossy()))
        .collect();
    Err(Error::Os(format!(
        "Command '[{}]' returned non-zero exit status {}.",
        words.join(", "),
        status.code().unwrap_or(1)
    )))
}

/// The test clips, made with ffmpeg into `folder`.
pub fn make_clips(folder: &Path) -> Result<()> {
    std::fs::create_dir_all(folder)?;
    for (name, options, _) in CLIPS {
        checked(
            Command::new("ffmpeg")
                .args(["-v", "error", "-y"])
                .args(source())
                .args(options)
                .arg("-shortest")
                .arg(folder.join(name)),
        )?;
    }
    for (name, options, _) in AUDIO {
        checked(
            Command::new("ffmpeg")
                .args(["-v", "error", "-y", "-f", "lavfi", "-i"])
                .arg(format!("sine=frequency=440:duration={SECONDS}"))
                .args(options)
                .arg(folder.join(name)),
        )?;
    }
    let encoders = process::run(Command::new("ffmpeg").args(["-hide_banner", "-encoders"]), None)?.text();
    let mut made = Vec::new();
    for (name, choices, _) in FOUR_K {
        for options in choices {
            if !encoders.contains(&format!(" {} ", options[1])) {
                continue;
            }
            let done = process::run(
                Command::new("ffmpeg")
                    .args(["-v", "error", "-y", "-f", "lavfi", "-i"])
                    .arg(format!("testsrc2=size=3840x2160:rate=60:duration={SECONDS}"))
                    .args(*options)
                    .args(["-pix_fmt", "yuv420p"])
                    .arg(folder.join(name)),
                None,
            )?;
            if done.code == 0 {
                made.push(json!(name));
                break;
            }
        }
    }
    files::write_text(&folder.join("four-k.json"), &py::dumps(&Value::List(made)))?;
    // fragmented, as a stream is sent
    for name in MSE {
        checked(
            Command::new("ffmpeg")
                .args(["-v", "error", "-y", "-i"])
                .arg(folder.join(name))
                .args(["-c", "copy", "-movflags", "frag_keyframe+empty_moov+default_base_moof"])
                .arg(folder.join(format!("frag-{name}"))),
        )?;
    }
    Ok(())
}

/// The local server: the page at /, the clips beside it.
pub fn server(folder: &Path) -> Result<Server> {
    let directory = folder.to_path_buf();
    Ok(Server::start_handling(
        0,
        static_files::SIMPLE,
        move |request, reply| match request.method.as_str() {
            "GET" if request.path == "/" => {
                reply.send_response(200);
                reply.send_header("Content-Type", "text/html; charset=utf-8");
                reply.send_header("Content-Length", &PAGE.len().to_string());
                if reply.end_headers().is_ok() {
                    let _ = reply.write(PAGE.as_bytes());
                }
            }
            "GET" => static_files::serve(&request.path, &directory, &EXTENSIONS, false, &request.headers, reply),
            "HEAD" => static_files::serve(&request.path, &directory, &EXTENSIONS, true, &request.headers, reply),
            other => {
                let _ = reply.send_error(501, Some(&format!("Unsupported method ('{other}')")));
            }
        },
    )?)
}

pub(crate) fn valid_frame_counts(total: &Value, dropped: &Value) -> bool {
    matches!((total.as_u64(), dropped.as_u64()), (Some(t), Some(d)) if t > 0 && d <= t)
}

/// Every video must finish and report valid frame counts below the drop limit.
pub fn problems(results: &Map) -> Result<Vec<String>> {
    let mut out = Vec::new();
    for (name, r) in results {
        let how = py::get_of(r, "how")?;
        if !py::eq_of(how, &json!("ended")) {
            let error = py::or_else(
                py::get_of(r, "error")?.cloned().unwrap_or(Value::Null),
                json!("no error"),
            );
            out.push(format!(
                "{name}: did not play to the end ({}; {})",
                py::str_of(how),
                py::str(&error)
            ));
        } else if !AUDIO.iter().any(|(clip, ..)| name.as_str() == Some(*clip)) {
            let (Some(frames), Some(dropped)) = (py::get_of(r, "frames")?, py::get_of(r, "dropped")?) else {
                out.push(format!("{name}: missing frame counts"));
                continue;
            };
            if !py::truthy(frames) || dropped.is_null() {
                out.push(format!("{name}: missing or empty frame counts"));
                continue;
            }
            let share = py::share(dropped, frames)?;
            if !valid_frame_counts(frames, dropped) {
                out.push(format!("{name}: invalid frame counts"));
            } else if share >= DROPPED_LIMIT {
                out.push(format!(
                    "{name}: dropped {} of {} frames ({share:.1} %)",
                    py::str(dropped),
                    py::str(frames)
                ));
            }
        }
    }
    Ok(out)
}

/// The DevTools port the browser wrote, tried 120 times half a second apart (None when it never came).
fn read_port(profile: &Path) -> Option<u16> {
    for _ in 0..120 {
        let read = std::fs::read(profile.join("DevToolsActivePort"))
            .ok()
            .and_then(|b| String::from_utf8(b).ok())
            .and_then(|text| py::split(&text).first().and_then(|w| py::int(w)))
            .and_then(|n| u16::try_from(n).ok());
        if read.is_some() {
            return read;
        }
        py::sleep(0.5);
    }
    None
}

/// Every clip played in a test browser.
pub fn run(browser: &Path, work: &Path) -> Result<Map> {
    let clips = work.join("clips");
    make_clips(&clips)?;
    let profile = files::mkdtemp("video-", work)?;
    let mut results = Map::new();
    let mut server = server(&clips)?;
    let args = vec![
        util::text(browser),
        format!("--user-data-dir={}", util::text(&profile)),
        "--no-first-run".into(),
        "--no-default-browser-check".into(),
        "--disable-background-networking".into(),
        "--autoplay-policy=no-user-gesture-required".into(),
        "--window-position=-4000,-4000".into(),
        "--window-size=1280,800".into(),
        "--disable-features=CalculateNativeWinOcclusion".into(),
        "--disable-backgrounding-occluded-windows".into(),
        "--remote-debugging-address=127.0.0.1".into(),
        "--remote-debugging-port=0".into(),
        format!("http://127.0.0.1:{}/", server.port()),
    ];
    let proc = match util::start(&args) {
        Ok(proc) => proc,
        Err(e) => {
            server.shutdown();
            return Err(e);
        }
    };
    let played = (|| -> Result<()> {
        let port = read_port(&profile);
        let mut page = None;
        for _ in 0..60 {
            let Some(port) = port else {
                return Err(Error::Value("nonnumeric port: 'None'".into()));
            };
            let targets = http::get_json(&format!("http://127.0.0.1:{port}/json/list"), 10.0)?;
            let prefix = format!("http://127.0.0.1:{}", server.port());
            // `next((t for t in targets if t.get("url", "").startswith(...)), None)`, as Python reads each
            page = None;
            for t in py::iter_of(&targets)? {
                let url = py::get_of(&t, "url")?.cloned().unwrap_or_else(|| json!(""));
                if py::text_for(&url, "startswith")?.starts_with(&prefix) {
                    page = Some(t);
                    break;
                }
            }
            if page.is_some() {
                break;
            }
            py::sleep(0.5);
        }
        let page = page.ok_or_else(|| Error::Type("'NoneType' object is not subscriptable".into()))?;
        let mut ws = WebSocket::of_target(&page, 30.0)?;
        py::sleep(2.0);
        let mut call = |expression: String| -> Result<Value> {
            // ws.call("Runtime.evaluate", expression=..., awaitPromise=True, returnByValue=True): in that order
            let reply = ws.call(
                "Runtime.evaluate",
                json!({"expression": expression, "awaitPromise": true, "returnByValue": true}),
            )?;
            let value = util::result_value(&reply)?;
            Ok(if py::truthy(&value) {
                value
            } else {
                json!({"how": "no answer", "error": util::head(&py::dumps(&reply), 200)})
            })
        };
        let quoted = |text: &str| py::dumps(&json!(text));
        for (name, _, kind) in CLIPS {
            let got = call(format!(
                "playFile({}, {}, true)",
                quoted(&format!("/{name}")),
                quoted(kind)
            ))?;
            results.insert(name.into(), got);
        }
        for (name, _, kind) in AUDIO {
            let got = call(format!(
                "playFile({}, {}, false)",
                quoted(&format!("/{name}")),
                quoted(kind)
            ))?;
            results.insert(name.into(), got);
        }
        let four_k = py::loads(&files::read_text(&clips.join("four-k.json"))?)?;
        // `for name in json.loads(...)`: `FOUR_K[name][1]`, Python's KeyError for a name it does not hold
        for name in py::iter_of(&four_k)? {
            py::hashable(&name)?;
            let kind = FOUR_K
                .iter()
                .find(|(n, _, _)| matches!(&name, Value::Str(s) if s.to_string_lossy() == *n))
                .map(|(_, _, kind)| *kind)
                .ok_or_else(|| Error::Key(py::repr(&name)))?;
            let name = py::str(&name);
            let got = call(format!(
                "playFile({}, {}, true)",
                quoted(&format!("/{name}")),
                quoted(kind)
            ))?;
            results.insert(name.into(), got);
        }
        for name in MSE {
            let kind = CLIPS
                .iter()
                .find(|(n, _, _)| *n == name)
                .map_or("", |(_, _, kind)| *kind);
            let got = call(format!(
                "playStream({}, {})",
                quoted(&format!("/frag-{name}")),
                quoted(kind)
            ))?;
            results.insert(format!("stream {name}").into(), got);
        }
        ws.close();
        Ok(())
    })();
    let killed = process::run(
        Command::new("taskkill").args(["/T", "/F", "/PID", &proc.pid().to_string()]),
        None,
    );
    files::rmtree(&profile);
    server.shutdown();
    killed?;
    played?;
    Ok(results)
}

/// The command line.
pub struct Options {
    pub browser: PathBuf,
    pub work: PathBuf,
    pub out: Option<PathBuf>,
}

/// One clip's line, as Python printed it: `f"{name:22} {r.get('how', ''):9} {frames:16} {gpu:4} {r.get('error') or ''}"`,
/// with its errors for what a real page never gives (a result that is not a dict, a `how` that is not a text, a
/// `powerEfficient` that is not true, false or null).
pub fn line(name: &str, r: &Value) -> Result<String> {
    let frames = match py::get_of(r, "frames")? {
        Some(f) if !f.is_null() => format!("{}/{} dropped", py::str_of(py::get_of(r, "dropped")?), py::str(f)),
        _ => String::new(),
    };
    let gpu = match py::get_of(r, "powerEfficient")? {
        None | Some(Value::Null) => "",
        Some(v @ (Value::List(_) | Value::Map(_))) => {
            return Err(Error::Type(format!("unhashable type: '{}'", v.type_name())))
        }
        Some(v) if py::eq(v, &json!(true)) => "GPU",
        Some(v) if py::eq(v, &json!(false)) => "CPU",
        Some(v) => return Err(Error::Key(py::repr(v))),
    };
    // `{r.get('how', ''):9}`: a width is a text's format; None, a list or a dict refuse it
    let how = match py::get_of(r, "how")? {
        None => String::new(),
        Some(Value::Str(t)) => t.to_string_lossy(),
        Some(v @ (Value::Int(_) | Value::Float(_) | Value::Bool(_))) => {
            // a number is right-aligned in its width; True and False format as 1 and 0
            let shown = match v {
                Value::Bool(b) => u8::from(*b).to_string(),
                other => py::str(other),
            };
            return Ok(format!(
                "{name:22} {shown:>9} {frames:16} {gpu:4} {}",
                py::str(&py::or_else(
                    py::get_of(r, "error")?.cloned().unwrap_or(Value::Null),
                    json!("")
                ))
            ));
        }
        Some(v) => {
            return Err(Error::Type(format!(
                "unsupported format string passed to {}.__format__",
                v.type_name()
            )))
        }
    };
    let error = py::or_else(py::get_of(r, "error")?.cloned().unwrap_or(Value::Null), json!(""));
    Ok(format!("{name:22} {how:9} {frames:16} {gpu:4} {}", py::str(&error)))
}

/// `main()` once the command line is read: the clips made and played, a line each; the exit code.
pub fn main(a: &Options, out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    if util::which("ffmpeg").is_none() {
        let _ = writeln!(out, "video check: ffmpeg is needed to make the test clips");
        return 1;
    }
    let results = match std::fs::create_dir_all(&a.work)
        .map_err(Error::from)
        .and_then(|()| run(&a.browser, &a.work))
    {
        Ok(results) => results,
        Err(e) => return util::complain(err, &e),
    };
    for (name, r) in &results {
        match line(&name.to_string_lossy(), r) {
            Ok(text) => {
                let _ = writeln!(out, "{text}");
            }
            Err(e) => return util::complain(err, &e),
        }
    }
    if let Some(path) = &a.out {
        if let Err(e) = files::write_text(path, &py::dumps_indent(&Value::Map(results.clone()), 1)) {
            return util::complain(err, &e.into());
        }
    }
    let found = match problems(&results) {
        Ok(found) => found,
        Err(e) => return util::complain(err, &e),
    };
    for problem in &found {
        let _ = writeln!(out, "FAIL  {problem}");
    }
    let verdict = if found.is_empty() {
        "PASSED".to_string()
    } else {
        format!("FAILED ({} problem(s))", found.len())
    };
    let _ = writeln!(out, "VIDEO CHECK: {verdict} ({} clips)", results.len());
    if found.is_empty() {
        0
    } else {
        1
    }
}
