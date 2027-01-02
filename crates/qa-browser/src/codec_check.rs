// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! `thoron-qa-browser codec-check`: video plays, with a picture and without dropped frames, on each graphics adapter
//! (ROADMAP P5.7: upstream #1271 and #1285); see [`DOC`].

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;

use regex::Regex;
use thoron_common::pyjson::{json, Map, Value};
use thoron_qa::adblock_site_switch_check::devtools_port;
use thoron_qa::cdp::WebSocket;
use thoron_qa::error::{Error, Result};
use thoron_qa::http::Server;
use thoron_qa::setting::Setting;
use thoron_qa::{files, process, py};

use crate::online_bench::KEEP_RENDERING;
use crate::{static_files, util};

/// The module's docstring: the help of `thoron-qa-browser codec-check`.
pub const DOC: &str = r#"Video plays, with a picture and without dropped frames, on each graphics adapter (ROADMAP P5.7: upstream #1271,
HEVC and AV1 that play black, and #1285, frames dropped on NVIDIA graphics with hardware acceleration).

Plays every clip of --media in a real window on a throwaway profile, hardware acceleration on as by default, from
a local server on 127.0.0.1, and counts --seconds of each from its second second on (not its start, not the jump
back of the loop). For each clip it records:

    frames    how many frames were shown and how many dropped (the page's getVideoPlaybackQuality)
    picture   the mean brightness of the frame, drawn into a small canvas: a black picture is #1271
    decoder   the decoder the browser chose, from DevTools' Media domain (kVideoDecoderName; a platform decoder
              is the graphics adapter's own, in hardware)
    cpu       percent of the whole processor that the browser's whole process tree took over the counted
              seconds, for comparing two browsers or two settings (never a reason to fail)

A clip passes when it plays without an error, about as many frames as its rate are shown, its picture is not
black, and at most --drops percent of its frames are dropped. Both readings must include valid frame counts.
With --adapter all it checks each hardware adapter listed by chrome://gpu. Each requested adapter must be
the only active GPU when playback starts.

The clips are made with ffmpeg from its moving test pattern (--make-media writes them: H.264, HEVC 8 and 10 bit,
AV1 and VP9, at 1080p and 2160p, 60 frames a second); nothing comes from the network.

--setting <file> plays them with a setting under test of tools/qa/settings (ROADMAP Q.14: another decoder, video
overlays); each run of the --json file names it under "setting".
    thoron-qa-browser codec-check --browser <out>\thoron.exe --work <scratch dir> --media <clip folder>
        [--make-media [--ffmpeg ffmpeg]] [--adapter all|default] [--seconds 5] [--drops 1] [--json <file>]
        [--setting tools/qa/settings/<name>.json]
"#;

pub const FPS: f64 = 60.0;
/// Seconds of each clip before frames are counted.
pub const WARMUP: f64 = 2.0;
pub const VENDORS: [(&str, &str); 4] = [
    ("10de", "NVIDIA"),
    ("1002", "AMD"),
    ("8086", "Intel"),
    ("1414", "Microsoft (software)"),
];
/// (file, ffmpeg's hardware encoder, its software one, what else ffmpeg is told)
pub const MEDIA: [(&str, &str, &str, &[&str]); 5] = [
    (
        "h264-{h}p60.mp4",
        "h264_nvenc",
        "libx264",
        &["-profile:v", "high", "-pix_fmt", "yuv420p"],
    ),
    (
        "hevc-{h}p60.mp4",
        "hevc_nvenc",
        "libx265",
        &["-profile:v", "main", "-pix_fmt", "yuv420p", "-tag:v", "hvc1"],
    ),
    (
        "hevc10-{h}p60.mp4",
        "hevc_nvenc",
        "libx265",
        &["-profile:v", "main10", "-pix_fmt", "p010le", "-tag:v", "hvc1"],
    ),
    ("av1-{h}p60.mp4", "av1_nvenc", "libaom-av1", &["-pix_fmt", "yuv420p"]),
    (
        "vp9-{h}p60.webm",
        "libvpx-vp9",
        "libvpx-vp9",
        &["-deadline", "realtime", "-cpu-used", "8", "-row-mt", "1"],
    ),
];
pub const SIZES: [(&str, &str); 2] = [("1920x1080", "12M"), ("3840x2160", "40M")];
pub const PAGE: &str = r#"<!doctype html><meta charset="utf-8"><title>codec check</title>
<body style="margin:0;background:#000">
<video id="v" muted loop autoplay playsinline style="width:960px" src="/media/%s"></video>
<canvas id="c" width="64" height="36" hidden></canvas>
<script>
window.result = () => {
  const v = document.getElementById('v');
  const q = v.getVideoPlaybackQuality();
  let bright = -1;
  try {
    const c = document.getElementById('c').getContext('2d', {willReadFrequently: true});
    c.drawImage(v, 0, 0, 64, 36);
    const d = c.getImageData(0, 0, 64, 36).data;
    let sum = 0;
    for (let i = 0; i < d.length; i += 4) sum += d[i] + d[i + 1] + d[i + 2];
    bright = sum / (d.length / 4) / 3;
  } catch (e) {}
  return JSON.stringify({total: q.totalVideoFrames, dropped: q.droppedVideoFrames, bright,
                         width: v.videoWidth, height: v.videoHeight,
                         error: v.error ? v.error.code + ' ' + (v.error.message || '') : ''});
};
</script>"#;

fn regex(cell: &'static std::sync::OnceLock<Regex>, pattern: &str) -> &'static Regex {
    cell.get_or_init(|| Regex::new(pattern).expect("the pattern is valid"))
}

/// The video decoder the Media domain's events name, and whether it is the platform's (hardware) one.
/// Events of another shape end it with Python's error.
pub fn decoder_of(events: &[Value]) -> Result<Map> {
    let mut found = Map::new();
    for e in events {
        if !py::eq_of(py::get_of(e, "method")?, &json!("Media.playerPropertiesChanged")) {
            continue;
        }
        // `e.get("params", {}).get("properties", [])`
        let params = py::get_of(e, "params")?.cloned().unwrap_or_else(|| json!({}));
        let properties = py::get_of(&params, "properties")?.cloned().unwrap_or_else(|| json!([]));
        for prop in py::iter_of(&properties)? {
            let name = py::get_of(&prop, "name")?;
            let value = py::str_of(py::get_of(&prop, "value")?);
            let value = value.trim_matches('"');
            if py::eq_of(name, &json!("kVideoDecoderName")) {
                found.insert("decoder".into(), json!(value));
            } else if py::eq_of(name, &json!("kIsPlatformVideoDecoder")) {
                found.insert("hardware".into(), json!(value.to_lowercase() == "true"));
            }
        }
    }
    Ok(found)
}

/// A number from the page that Python has already compared as one (an int, a float or a bool).
fn number(value: &Value) -> f64 {
    py::number(value).map_or(0.0, |n| n.as_f64())
}

/// `dropped * 100 / total` as Python computes it: `* 100` repeats a text or a list (the error is then the
/// division's) and refuses anything else that is no number.
fn dropped_share(dropped: &Value, total: &Value) -> Result<f64> {
    if !matches!(dropped, Value::Str(_) | Value::List(_)) && py::number(dropped).is_none() {
        return Err(Error::Type(format!(
            "unsupported operand type(s) for *: '{}' and 'int'",
            dropped.type_name()
        )));
    }
    py::share(dropped, total)
}

/// `f"{x:.{digits}f}"` of a number from the page.
fn fixed(value: f64, digits: usize) -> String {
    format!("{value:.digits$}")
}

fn validate_limits(seconds: f64, drops_pct: f64) -> Result<()> {
    if !seconds.is_finite() || seconds <= 0.0 || !(0.0..=100.0).contains(&drops_pct) {
        return Err(Error::Value(
            "expected positive finite seconds and a drop limit between 0 and 100 percent".into(),
        ));
    }
    Ok(())
}

/// What is wrong with one clip's playback (`got`: what the page said, None when it could not be read).
/// What the page said of another shape ends it with Python's error.
pub fn clip_problems(name: &str, got: &Value, seconds: f64, drops_pct: f64) -> Result<Vec<String>> {
    validate_limits(seconds, drops_pct)?;
    if !py::truthy(got) {
        return Ok(vec![format!("{name}: the page could not be read")]);
    }
    if py::truthy_of(py::get_of(got, "error")?) {
        return Ok(vec![format!(
            "{name}: the video failed ({})",
            py::str(&py::subscript(got, &json!("error"))?)
        )]);
    }
    let mut out = Vec::new();
    let total_value = py::get_of(got, "total")?.cloned().unwrap_or_else(|| json!(0));
    let dropped_value = py::get_of(got, "dropped")?;
    if py::less(&total_value, &json!(FPS * seconds * 0.8))? {
        out.push(format!(
            "{name}: {} frames in {} s, not about {}",
            py::str(&total_value),
            py::format_g(seconds),
            py::format_g(FPS * seconds)
        ));
    }
    if let Some(dropped_value) = dropped_value.filter(|_| py::truthy(&total_value)) {
        let share = dropped_share(dropped_value, &total_value)?;
        if !crate::video_check::valid_frame_counts(&total_value, dropped_value) {
            out.push(format!("{name}: invalid frame counts"));
        } else if share > drops_pct {
            out.push(format!(
                "{name}: {} of {} frames dropped ({} %)",
                py::str(dropped_value),
                py::str(&total_value),
                fixed(share, 1)
            ));
        }
    } else if dropped_value.is_none() {
        out.push(format!("{name}: missing dropped frame count"));
    }
    let bright = py::get_of(got, "bright")?.cloned().unwrap_or_else(|| json!(-1));
    if py::less(&bright, &json!(8))? {
        out.push(format!(
            "{name}: the picture is black (brightness {})",
            fixed(number(&bright), 1)
        ));
    }
    Ok(out)
}

fn adapter_headers() -> &'static Regex {
    static HEADER: std::sync::OnceLock<Regex> = std::sync::OnceLock::new();
    regex(&HEADER, r"(?i)GPU\d+\s*:")
}

/// The graphics adapters chrome://gpu lists: vendor, device, LUID (for --use-adapter-luid), in use or not.
///
/// chrome://gpu's text of one adapter: "GPU0 :VENDOR= 0x10de, DEVICE=0x...., ..., LUID={0,1234}, ... *ACTIVE*",
/// one after the other with nothing between them. Split first so a missing LUID cannot take the next GPU's.
pub fn adapters(gpu_text: &str) -> Vec<Map> {
    static HEAD: std::sync::OnceLock<Regex> = std::sync::OnceLock::new();
    let head = regex(
        &HEAD,
        r"(?is)GPU(\d+)\s*:\s*VENDOR\s*=\s*0x([0-9a-f]{4}),\s*DEVICE\s*=\s*0x([0-9a-f]{4}).*?LUID\s*=\s*\{(-?\d+),\s*(\d+)\}",
    );
    let mut starts = adapter_headers().find_iter(gpu_text).map(|m| m.start()).peekable();
    let mut out = Vec::new();
    while let Some(start) = starts.next() {
        let row = &gpu_text[start..starts.peek().copied().unwrap_or(gpu_text.len())];
        let Some(m) = head.captures(row) else {
            continue;
        };
        let rest = &row[m.get(0).unwrap().end()..];
        let vendor = m[2].to_lowercase();
        let name = VENDORS
            .iter()
            .find(|(id, _)| *id == vendor)
            .map_or_else(|| format!("0x{vendor}"), |(_, n)| n.to_string());
        let mut adapter = Map::new();
        adapter.insert("gpu".into(), json!(m[1].parse::<i64>().unwrap_or(0)));
        adapter.insert("vendor".into(), json!(name));
        adapter.insert("device".into(), json!(&m[3]));
        adapter.insert("luid".into(), json!(format!("{},{}", &m[4], &m[5])));
        adapter.insert("active".into(), json!(rest.to_ascii_uppercase().contains("*ACTIVE*")));
        out.push(adapter);
    }
    out
}

/// A program that ran with `check=True`: CalledProcessError when it failed.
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

/// Writes the clips with ffmpeg's test pattern; a hardware encoder when ffmpeg has it, else the software one.
pub fn make_media(folder: &Path, ffmpeg: &str) -> Result<Vec<PathBuf>> {
    std::fs::create_dir_all(folder)?;
    let listed = process::run(Command::new(ffmpeg).args(["-hide_banner", "-encoders"]), None)?.text();
    let mut made = Vec::new();
    for (size, rate) in SIZES {
        let height = size.split('x').nth(1).unwrap_or("");
        for (pattern, hardware, software, extra) in MEDIA {
            let target = folder.join(pattern.replace("{h}", height));
            let named = Regex::new(&format!(r"\s{}\s", regex::escape(hardware))).expect("an escaped name is valid");
            let encoder = if named.is_match(&listed) { hardware } else { software };
            let mut command = Command::new(ffmpeg);
            command.args(["-hide_banner", "-loglevel", "error", "-y", "-f", "lavfi", "-i"]);
            command.arg(format!("testsrc2=size={size}:rate={}:duration=8", FPS as i64));
            command.args(["-c:v", encoder, "-b:v", rate]).args(extra);
            if target.extension().is_some_and(|e| e == "mp4") {
                command.args(["-movflags", "+faststart"]);
            }
            command.arg(&target);
            checked(&mut command)?;
            made.push(target);
        }
    }
    Ok(made)
}

/// The local site: /play/<clip> is the page that plays it, /media/<clip> the clip itself.
pub struct Site {
    server: Server,
    pub port: u16,
}

impl Site {
    pub fn new(media: &Path) -> Result<Site> {
        let directory = media.to_path_buf();
        let server = Server::start_handling(0, static_files::SIMPLE, move |request, reply| {
            let head_only = match request.method.as_str() {
                "GET" => false,
                "HEAD" => true,
                other => {
                    let _ = reply.send_error(501, Some(&format!("Unsupported method ('{other}')")));
                    return;
                }
            };
            if head_only {
                // do_HEAD is the one of SimpleHTTPRequestHandler: the path as it came
                static_files::serve(
                    &request.path,
                    &directory,
                    &static_files::EXTENSIONS,
                    true,
                    &request.headers,
                    reply,
                );
                return;
            }
            if let Some(clip) = request.path.strip_prefix("/play/") {
                let body = PAGE.replacen("%s", clip, 1);
                reply.send_response(200);
                reply.send_header("Content-Type", "text/html; charset=utf-8");
                reply.send_header("Content-Length", &body.len().to_string());
                if reply.end_headers().is_ok() {
                    let _ = reply.write(body.as_bytes());
                }
                return;
            }
            if let Some(rest) = request.path.strip_prefix("/media") {
                if rest.starts_with('/') {
                    static_files::serve(
                        rest,
                        &directory,
                        &static_files::EXTENSIONS,
                        false,
                        &request.headers,
                        reply,
                    );
                    return;
                }
            }
            let _ = reply.send_error(404, None);
        })?;
        let port = server.port();
        Ok(Site { server, port })
    }

    pub fn shutdown(&mut self) {
        self.server.shutdown();
    }
}

fn launch_args(browser: &Path, profile: &Path, luid: Option<&str>) -> Vec<String> {
    let mut args = vec![
        util::text(browser),
        format!("--user-data-dir={}", util::text(profile)),
        "--no-first-run".into(),
        "--no-default-browser-check".into(),
        "--disable-extensions".into(),
        "--autoplay-policy=no-user-gesture-required".into(),
        "--mute-audio".into(),
    ];
    args.extend(KEEP_RENDERING.iter().map(|s| s.to_string()));
    if let Some(luid) = luid {
        args.push(format!("--use-adapter-luid={luid}"));
    }
    args.extend([
        "--window-position=40,40".into(),
        "--window-size=1100,700".into(),
        "--remote-debugging-port=0".into(),
        "about:blank".into(),
    ]);
    args
}

fn value(ws: &mut WebSocket, expression: &str) -> Result<Value> {
    util::result_value(&util::evaluate_awaited(ws, expression)?)
}

/// chrome://gpu's text, waited for until it names a vendor (20 s at most).
/// chrome://gpu's text, read as Python read it: `_value(...) or ""` and `"VENDOR" in text`; what is not a text
/// goes on to the adapters' pattern, which refuses it (TypeError).
pub fn gpu_page(port: u16) -> Result<String> {
    let mut ws = util::open_tab(port, "chrome://gpu")?;
    let read = (|| -> Result<Value> {
        let mut text = json!("");
        for _ in 0..20 {
            py::sleep(1.0);
            // the page's text is inside its <info-view>'s shadow tree
            let got = value(
                &mut ws,
                "(document.querySelector('info-view') || {}).shadowRoot ? \
                 document.querySelector('info-view').shadowRoot.textContent : ''",
            )?;
            text = py::or_else(got, json!(""));
            if py::in_of("VENDOR", &text)? {
                break;
            }
        }
        Ok(text)
    })();
    ws.close();
    py::text_for_re(&read?)
}

/// The CPU time of the tree as percent of the whole processor over `elapsed` seconds: None when `elapsed` or
/// `cpus` is not above 0, or when a process of the tree ended meanwhile and `after` is below `before`.
pub fn cpu_pct(before: f64, after: f64, elapsed: f64, cpus: f64) -> Option<f64> {
    if elapsed <= 0.0 || cpus <= 0.0 || after < before {
        return None;
    }
    Some((after - before) / elapsed / cpus * 100.0)
}

/// The CPU seconds of `root` and the processes below it, None when they could not be read.
fn tree_cpu(root: u64) -> Option<f64> {
    thoron_qa::bench::processes()
        .ok()
        .and_then(|procs| thoron_qa::bench::total(&procs, root, "cpu").ok())
}

/// `json.loads(raw) if raw else None` of what the page's result() gave: any value JSON holds (None for none).
fn read_result(ws: &mut WebSocket) -> Result<Value> {
    let raw = value(ws, "window.result ? window.result() : ''")?;
    if !py::truthy(&raw) {
        return Ok(Value::Null);
    }
    util::loads_or(&raw, "null")
}

/// Subtract the warmup reading only when both snapshots have consistent counters.
pub(crate) fn count_interval(first: &Value, got: &mut Value) -> Result<()> {
    let counts = |sample: &Value| -> Result<(u64, u64)> {
        let total = sample.get("total").and_then(Value::as_u64);
        let dropped = sample.get("dropped").and_then(Value::as_u64);
        match (total, dropped) {
            (Some(t), Some(d)) if d <= t => Ok((t, d)),
            _ => Err(Error::Runtime("missing or invalid playback counters".into())),
        }
    };
    let (total, dropped) = counts(first)?;
    let (end, lost) = counts(got)?;
    if end < total || lost < dropped || lost - dropped > end - total {
        return Err(Error::Runtime("inconsistent playback counters after warmup".into()));
    }
    if let Value::Map(map) = got {
        map.insert("total".into(), json!(end - total));
        map.insert("dropped".into(), json!(lost - dropped));
    }
    Ok(())
}

/// One clip in a tab of its own; what the page said, with the decoder and the tree's CPU during the count.
fn play(port: u16, site_port: u16, clip: &str, seconds: f64, root: u64) -> Result<Value> {
    let target = thoron_qa::adblock_site_switch_check::open(port, "about:blank")?;
    let mut ws = WebSocket::of_target(&target, 30.0)?;
    ws.keep_events = true;
    let played = (|| -> Result<Value> {
        ws.call("Media.enable", Value::Null)?;
        ws.call(
            "Page.navigate",
            json!({"url": format!("http://127.0.0.1:{site_port}/play/{clip}")}),
        )?;
        // counted from WARMUP s on, so that neither the start nor the jump back of the loop (the clips are 8 s)
        // is in it: what is measured is steady playback
        py::sleep(WARMUP);
        let before = tree_cpu(root);
        let t_before = py::monotonic();
        let first = read_result(&mut ws)?;
        py::sleep(seconds);
        let mut got = read_result(&mut ws)?;
        let after = tree_cpu(root);
        let t_after = py::monotonic();
        count_interval(&first, &mut got)?;
        if !got.is_null() {
            // `got.update(decoder_of(ws.events))`: the method is looked up first
            let Value::Map(map) = &mut got else {
                return Err(Error::Attribute(format!(
                    "'{}' object has no attribute 'update'",
                    got.type_name()
                )));
            };
            map.extend(decoder_of(&ws.events)?);
        }
        if let (Some(before), Some(after)) = (before, after) {
            if let Some(pct) = cpu_pct(before, after, t_after - t_before, py::cpu_count() as f64) {
                if let Value::Map(map) = &mut got {
                    map.insert("cpu_pct".into(), json!(py::round(pct, 2)));
                }
            }
        }
        Ok(got)
    })();
    ws.close();
    match played {
        Err(e) if e.is_os() || e.is_runtime() || matches!(e, Error::Value(_)) => {
            Ok(json!({"error": format!("the page failed ({e})")}))
        }
        other => other,
    }
}

/// The line printed for one clip: pass or fail, its decoder and counted frames, and its CPU when it was read.
pub fn clip_line(clip: &str, problems: &[String], shown: &Map) -> String {
    let said = |key: &str| shown.get(key).map_or_else(|| "?".to_string(), py::str);
    let mut line = format!(
        "  {}  {clip}: {}{}, {} of {} frames dropped, brightness {}",
        if problems.is_empty() { "PASS" } else { "FAIL" },
        said("decoder"),
        if py::truthy_of(shown.get("hardware")) {
            " (hardware)"
        } else {
            ""
        },
        said("dropped"),
        said("total"),
        fixed(shown.get("bright").map_or(-1.0, number), 0)
    );
    if let Some(cpu) = shown.get("cpu_pct") {
        line.push_str(&format!(", {} % CPU", fixed(number(cpu), 1)));
    }
    line
}

/// Keep the inventory in the report even if the requested GPU was not selected.
pub(crate) fn record_adapters(result: &mut Map, text: &str, luid: Option<&str>, all: bool) -> Result<()> {
    let listed = adapters(text);
    let mut active = listed.iter().filter(|a| py::truthy_of(a.get("active")));
    let selected = active.next();
    let unique = selected.is_some() && active.next().is_none();
    let mut problem = None;
    if all || luid.is_some() {
        let mut seen = std::collections::HashSet::new();
        if listed.len() != adapter_headers().find_iter(text).count()
            || listed.iter().any(|a| !seen.insert(a["luid"].as_str()))
            || !listed.iter().any(|a| !py::str(&a["vendor"]).starts_with("Microsoft"))
        {
            problem = Some("chrome://gpu did not list distinct, complete hardware adapters");
        } else if !unique || luid.is_some_and(|wanted| selected.and_then(|a| a["luid"].as_str()) != Some(wanted)) {
            problem = Some("chrome://gpu did not confirm a single active GPU matching the selection");
        }
    }
    result.insert("active".into(), selected.cloned().map_or(Value::Null, Value::Map));
    result.insert(
        "adapters".into(),
        Value::List(listed.into_iter().map(Value::Map).collect()),
    );
    match problem {
        Some(message) => Err(Error::Runtime(message.into())),
        None => Ok(()),
    }
}

/// One run of every clip on one adapter (None: the browser's own choice).
#[allow(clippy::too_many_arguments)]
pub fn run_adapter(
    browser: &Path,
    work: &Path,
    site: &Site,
    clips: &[String],
    seconds: f64,
    drops: f64,
    luid: Option<&str>,
    all: bool,
    setting: &Setting,
    out: &mut dyn Write,
) -> Result<Map> {
    let profile = files::mkdtemp("codec-", work)?;
    let args = setting
        .write_prefs(&profile, "Default")
        .and_then(|()| setting.args(&launch_args(browser, &profile, luid)));
    let args = match args {
        Ok(args) => args,
        Err(e) => {
            let _ = std::fs::remove_dir_all(&profile);
            return Err(e);
        }
    };
    let mut proc = util::start(&args)?;
    let mut port = None;
    let mut result = Map::new();
    result.insert("luid".into(), luid.map_or(Value::Null, |l| json!(l)));
    if let Some(record) = setting.record() {
        result.insert("setting".into(), record);
    }
    result.insert("clips".into(), json!({}));
    result.insert("problems".into(), json!([]));
    let ran = (|| -> Result<()> {
        let found = devtools_port(&profile)?;
        port = Some(found);
        record_adapters(&mut result, &gpu_page(found)?, luid, all)?;
        for clip in clips {
            let got = play(found, site.port, clip, seconds, u64::from(proc.pid()))?;
            let problems = clip_problems(clip, &got, seconds, drops)?;
            if let Some(Value::Map(all)) = result.get_mut("clips") {
                all.insert(clip.as_str().into(), got.clone());
            }
            if let Some(Value::List(all)) = result.get_mut("problems") {
                all.extend(problems.iter().map(|p| json!(p)));
            }
            // `(got or {})`: a dict here, or a value that is false
            let shown = if py::truthy(&got) {
                got.into_object().unwrap_or_default()
            } else {
                Map::new()
            };
            let _ = writeln!(out, "{}", clip_line(clip, &problems, &shown));
            for f in &problems {
                let _ = writeln!(out, "        {f}");
            }
            let _ = out.flush();
        }
        Ok(())
    })();
    if let Err(e) = ran {
        if !(e.is_os() || e.is_runtime() || matches!(e, Error::Value(_) | Error::Key(_))) {
            util::close_or_stop(port, &mut proc, &profile)?;
            files::rmtree(&profile);
            return Err(e);
        }
        let _ = writeln!(out, "        the run failed: {e}");
        if let Some(Value::List(all)) = result.get_mut("problems") {
            all.push(json!(format!("the run failed: {e}")));
        }
    }
    util::close_or_stop(port, &mut proc, &profile)?;
    files::rmtree(&profile);
    Ok(result)
}

/// The command line.
pub struct Options {
    pub browser: PathBuf,
    pub work: PathBuf,
    pub media: PathBuf,
    pub make_media: bool,
    pub ffmpeg: String,
    pub adapter: String,
    pub seconds: f64,
    pub drops: f64,
    pub json: Option<PathBuf>,
    pub setting: Setting,
}

fn clip_names(media: &Path) -> Result<Vec<String>> {
    let mut clips = Vec::new();
    for entry in std::fs::read_dir(media)? {
        let entry = entry?;
        let name = entry.file_name().to_string_lossy().into_owned();
        // Path.suffix: from the last dot, unless the name starts or ends there
        let suffix = match name.rfind('.') {
            Some(i) if i > 0 && i + 1 < name.len() => &name[i..],
            _ => "",
        };
        if suffix == ".mp4" || suffix == ".webm" {
            clips.push(name);
        }
    }
    clips.sort();
    Ok(clips)
}

/// `main()` once the command line is read: every clip on every adapter; the exit code.
pub fn main(a: &Options, out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    match run_main(a, out) {
        Ok(code) => code,
        Err(e) => util::complain(err, &e),
    }
}

fn run_main(a: &Options, out: &mut dyn Write) -> Result<u8> {
    validate_limits(a.seconds, a.drops)?;
    // a flags file the browser would read, or a setting that would give it a switch twice, stops it first
    thoron_qa::setting::refuse_flags_files(&a.browser)?;
    a.setting
        .args(&launch_args(&a.browser, Path::new("profile"), Some("0")))?;
    std::fs::create_dir_all(&a.work)?;
    if a.make_media {
        make_media(&a.media, &a.ffmpeg)?;
    }
    let clips = clip_names(&a.media)?;
    if clips.is_empty() {
        writeln!(
            out,
            "CODEC CHECK: FAILED (no clips in --media; --make-media writes them)"
        )?;
        return Ok(1);
    }
    let mut runs: Vec<Map> = Vec::new();
    let mut site = Site::new(&a.media)?;
    let ran = (|| -> Result<()> {
        writeln!(out, "adapter: the browser's own choice")?;
        let first = run_adapter(
            &a.browser,
            &a.work,
            &site,
            &clips,
            a.seconds,
            a.drops,
            None,
            a.adapter == "all",
            &a.setting,
            out,
        )?;
        runs.push(first.clone());
        // An invalid inventory stops the first run before any clip can be counted.
        if a.adapter == "all" && py::truthy_of(first.get("clips")) {
            let listed = first
                .get("adapters")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            let active_luid = first
                .get("active")
                .filter(|a| py::truthy(a))
                .and_then(|a| a.get("luid"))
                .cloned();
            for adapter in listed {
                let luid = adapter.get("luid").cloned().unwrap_or(Value::Null);
                if active_luid.as_ref().is_some_and(|l| py::eq(l, &luid)) {
                    continue;
                }
                let vendor = py::str_of(adapter.get("vendor"));
                if vendor.starts_with("Microsoft") {
                    continue;
                }
                let luid = py::str(&luid);
                writeln!(out, "adapter: {vendor} (LUID {luid})")?;
                runs.push(run_adapter(
                    &a.browser,
                    &a.work,
                    &site,
                    &clips,
                    a.seconds,
                    a.drops,
                    Some(&luid),
                    true,
                    &a.setting,
                    out,
                )?);
            }
        }
        Ok(())
    })();
    site.shutdown();
    ran?;
    if let Some(path) = &a.json {
        let all = Value::List(runs.iter().cloned().map(Value::Map).collect());
        files::write_text(path, &py::dumps_indent(&all, 1))?;
    }
    let mut problems = Vec::new();
    for r in &runs {
        let active = r.get("active").filter(|a| py::truthy(a));
        let who = match active.and_then(|a| a.get("vendor")) {
            Some(vendor) => py::str(vendor),
            None => py::str_of(r.get("luid")),
        };
        for p in r.get("problems").and_then(Value::as_array).into_iter().flatten() {
            problems.push(format!("{who}: {}", py::str(p)));
        }
    }
    let verdict = if problems.is_empty() {
        "PASSED".to_string()
    } else {
        format!("FAILED ({} problem(s))", problems.len())
    };
    writeln!(out, "CODEC CHECK: {verdict}")?;
    Ok(if problems.is_empty() { 0 } else { 1 })
}
