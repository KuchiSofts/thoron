// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! `thoron-qa-browser rust-readers-check`: the Rust JPEG, ICO and Brotli readers match the C++ ones; see [`DOC`].

use std::io::Write;
use std::path::{Path, PathBuf};

use thoron_common::pyjson::{json, Map, Value};
use thoron_qa::adblock_site_switch_check::devtools_port;
use thoron_qa::cdp::WebSocket;
use thoron_qa::error::{Error, Result};
use thoron_qa::http::Server;
use thoron_qa::{files, py};

use crate::online_bench::KEEP_RENDERING;
use crate::{static_files, util};

/// The module's docstring: the help of `thoron-qa-browser rust-readers-check`.
pub const DOC: &str = r#"Checks that the Rust JPEG, ICO and Brotli readers show what the C++ readers show, on one build.
Runs the browser twice, once with --enable-features=RustyJpegFeature,RustyIcoFeature,RustBrotliInNet and once
with --disable-features=RustyJpegFeature,RustyIcoFeature,RustBrotliInNet, each on a throwaway profile inside
--work, from a local server on 127.0.0.1.

The --samples folder holds pictures (*.jpg, *.jpeg and *.ico) and the pair sample.br and sample.txt (the text
compressed with Brotli). Every picture must decode in both runs with the same size and almost the same pixels:
at the picture's own size (at most 4096 by 4096), no channel of any pixel differs by more than 2 of 255. Each run
must give every sample, and its switch must reach the browser. A picture neither run decodes, or only the Rust
run decodes, is not a failure. Brotli must decode to the bytes of sample.txt in both runs.

    thoron-qa-browser rust-readers-check --browser <out>\thoron.exe --work <scratch dir> --samples <folder>
        [--json <file>]

Exit status 0 when the check passes, 1 when it fails, and 2 for a wrong call or an incomplete --samples folder.
"#;

/// The number of cells along a side of the pixel grid.
pub const GRID: usize = 16;
/// The largest difference of one channel of one pixel that still passes (rounding in colour conversion).
pub const MAX_PIXEL_DIFFERENCE: u8 = 2;
/// The largest width or height of a sample picture the check reads pixel by pixel.
pub const MAX_SIDE: u32 = 4096;

const RUST_FEATURES: [&str; 3] = ["RustyJpegFeature", "RustyIcoFeature", "RustBrotliInNet"];
const ENABLE_SWITCH: &str = "--enable-features";
const DISABLE_SWITCH: &str = "--disable-features";

const PAGE: &str = r#"<!doctype html><meta charset="utf-8"><title>rust readers check</title>
<body>
<script>
const PICTURES = %PICTURES%;
const GRID = %GRID%;
const MAX_SIDE = %MAX_SIDE%;

async function measurePicture(name) {
  const img = new Image();
  img.src = '/img/' + encodeURIComponent(name);
  const t0 = performance.now();
  let decoded = true;
  try {
    await img.decode();
  } catch (e) {
    decoded = false;
  }
  const ms = performance.now() - t0;
  if (!decoded) {
    return {name: name, decoded: false, width: 0, height: 0, ms: ms, cells: []};
  }
  const width = img.naturalWidth;
  const height = img.naturalHeight;
  if (width > MAX_SIDE || height > MAX_SIDE) {
    return {name: name, decoded: true, width: width, height: height, ms: ms, cells: [], rgba: ''};
  }
  const w = width;
  const h = height;
  const canvas = document.createElement('canvas');
  canvas.width = w;
  canvas.height = h;
  const ctx = canvas.getContext('2d', {willReadFrequently: true});
  ctx.drawImage(img, 0, 0);
  const data = ctx.getImageData(0, 0, w, h).data;
  const cols = Math.min(GRID, w);
  const rows = Math.min(GRID, h);
  const cells = [];
  for (let ry = 0; ry < rows; ry++) {
    const y0 = Math.floor(ry * h / rows);
    const y1 = Math.floor((ry + 1) * h / rows);
    for (let cx = 0; cx < cols; cx++) {
      const x0 = Math.floor(cx * w / cols);
      const x1 = Math.floor((cx + 1) * w / cols);
      const sums = [0, 0, 0, 0];
      let count = 0;
      for (let y = y0; y < y1; y++) {
        for (let x = x0; x < x1; x++) {
          const i = (y * w + x) * 4;
          sums[0] += data[i];
          sums[1] += data[i + 1];
          sums[2] += data[i + 2];
          sums[3] += data[i + 3];
          count++;
        }
      }
      cells.push(count ? [sums[0] / count, sums[1] / count, sums[2] / count, sums[3] / count] : [0, 0, 0, 0]);
    }
  }
  let binary = '';
  for (let i = 0; i < data.length; i += 8192) {
    binary += String.fromCharCode.apply(null, data.subarray(i, i + 8192));
  }
  return {name: name, decoded: true, width: width, height: height, ms: ms, cells: cells, rgba: btoa(binary)};
}

async function measureBrotli() {
  const t0 = performance.now();
  let ok = false;
  let length = 0;
  let hash = 0;
  try {
    const r = await fetch('/brotli');
    ok = r.ok;
    const b = new Uint8Array(await r.arrayBuffer());
    length = b.length;
    let h = 2166136261;
    for (let i = 0; i < b.length; i++) {
      h ^= b[i];
      h = Math.imul(h, 16777619);
    }
    hash = h >>> 0;
  } catch (e) {
    ok = false;
  }
  return {ok: ok, length: length, hash: hash, ms: performance.now() - t0};
}

window.result = async () => {
  const pictures = [];
  for (let i = 0; i < PICTURES.length; i++) {
    pictures.push(await measurePicture(PICTURES[i]));
  }
  const brotli = await measureBrotli();
  return JSON.stringify({pictures: pictures, brotli: brotli});
};
</script>"#;

/// One picture measured in one run.
#[derive(Clone, Debug, PartialEq)]
pub struct Picture {
    pub name: String,
    pub decoded: bool,
    pub width: u32,
    pub height: u32,
    pub ms: f64,
    pub cells: Vec<[f64; 4]>,
    /// Every pixel, RGBA, row by row, at the picture's own size; empty when it did not decode.
    pub rgba: Vec<u8>,
}

/// The Brotli response measured in one run.
#[derive(Clone, Debug, PartialEq)]
pub struct Brotli {
    pub ok: bool,
    pub length: u64,
    pub hash: u32,
    pub ms: f64,
}

/// What comparing one picture of the two runs found.
#[derive(Clone, Debug, PartialEq)]
pub struct Comparison {
    pub problems: Vec<String>,
    /// The largest difference of one channel of one pixel, when both runs decoded the picture at the same size.
    pub largest: Option<u8>,
    /// The pixels where a channel differs by more than MAX_PIXEL_DIFFERENCE.
    pub over: usize,
    pub differs: bool,
}

/// The files the check reads from --samples: each picture with its content type, and the Brotli pair.
#[derive(Clone, Debug, PartialEq)]
pub struct Samples {
    pub pictures: Vec<(String, String)>,
    pub brotli: PathBuf,
    pub text: PathBuf,
}

struct Run {
    pictures: Vec<Picture>,
    brotli: Brotli,
    command_line: Option<Vec<String>>,
}

/// The 32-bit FNV-1a hash of `bytes`, as the page computes it.
pub fn fnv1a(bytes: &[u8]) -> u32 {
    let mut hash: u32 = 2_166_136_261;
    for &byte in bytes {
        hash ^= u32::from(byte);
        hash = hash.wrapping_mul(16_777_619);
    }
    hash
}

/// The content type of a sample picture from its name, or None for a file that is not a picture.
fn content_type(name: &str) -> Option<&'static str> {
    let lower = name.to_ascii_lowercase();
    if lower.ends_with(".jpg") || lower.ends_with(".jpeg") {
        Some("image/jpeg")
    } else if lower.ends_with(".ico") {
        Some("image/x-icon")
    } else {
        None
    }
}

/// What an --samples folder lacks: a JPEG picture, an ICO picture, sample.br or sample.txt.
pub fn missing_samples(names: &[String]) -> Vec<String> {
    let mut missing = Vec::new();
    if !names.iter().any(|name| content_type(name) == Some("image/jpeg")) {
        missing.push("no JPEG picture (*.jpg or *.jpeg)".to_string());
    }
    if !names.iter().any(|name| content_type(name) == Some("image/x-icon")) {
        missing.push("no ICO picture (*.ico)".to_string());
    }
    if !names.iter().any(|name| name.eq_ignore_ascii_case("sample.br")) {
        missing.push("no sample.br".to_string());
    }
    if !names.iter().any(|name| name.eq_ignore_ascii_case("sample.txt")) {
        missing.push("no sample.txt".to_string());
    }
    missing
}

/// Reads the flat --samples folder: every JPEG and ICO picture, sample.br and sample.txt; an error line naming
/// each missing kind.
pub fn check_samples(folder: &Path) -> std::result::Result<Samples, String> {
    let entries = std::fs::read_dir(folder).map_err(|e| format!("--samples {}: {e}", folder.display()))?;
    let mut names = Vec::new();
    for entry in entries {
        let entry = entry.map_err(|e| format!("--samples {}: {e}", folder.display()))?;
        if entry.metadata().is_ok_and(|meta| meta.is_file()) {
            names.push(entry.file_name().to_string_lossy().into_owned());
        }
    }
    names.sort();
    let missing = missing_samples(&names);
    if !missing.is_empty() {
        return Err(format!("--samples {}: {}", folder.display(), missing.join(", ")));
    }
    let pictures: Vec<(String, String)> = names
        .iter()
        .filter_map(|name| content_type(name).map(|kind| (name.clone(), kind.to_string())))
        .collect();
    let find = |wanted: &str| -> Option<PathBuf> {
        names
            .iter()
            .find(|name| name.eq_ignore_ascii_case(wanted))
            .map(|name| folder.join(name))
    };
    let brotli = find("sample.br").ok_or_else(|| "no sample.br".to_string())?;
    let text = find("sample.txt").ok_or_else(|| "no sample.txt".to_string())?;
    Ok(Samples { pictures, brotli, text })
}

/// The problems of one run's Brotli result against the bytes of sample.txt (length and hash).
pub fn brotli_problems(label: &str, got: &Brotli, length: u64, hash: u32) -> Vec<String> {
    let mut problems = Vec::new();
    if !got.ok {
        problems.push(format!("brotli: the {label} run got no response"));
    }
    if got.length != length {
        problems.push(format!(
            "brotli: the {label} run decoded {} bytes, expected {length}",
            got.length
        ));
    }
    if got.hash != hash {
        problems.push(format!(
            "brotli: the {label} run's bytes have hash 0x{:08x}, expected 0x{hash:08x}",
            got.hash
        ));
    }
    problems
}

/// Compares one picture of the two runs: the Rust run against the C++ run.
pub fn compare_picture(rust: &Picture, cpp: &Picture) -> Comparison {
    let name = if rust.name.is_empty() { &cpp.name } else { &rust.name };
    if !rust.decoded && !cpp.decoded {
        return Comparison {
            problems: Vec::new(),
            largest: None,
            over: 0,
            differs: false,
        };
    }
    if rust.decoded && !cpp.decoded {
        return Comparison {
            problems: Vec::new(),
            largest: None,
            over: 0,
            differs: true,
        };
    }
    if !rust.decoded && cpp.decoded {
        return Comparison {
            problems: vec![format!("{name}: the C++ run decoded it and the Rust run did not")],
            largest: None,
            over: 0,
            differs: true,
        };
    }
    let mut problems = Vec::new();
    if rust.width != cpp.width || rust.height != cpp.height {
        problems.push(format!(
            "{name}: the sizes differ (Rust {}x{}, C++ {}x{})",
            rust.width, rust.height, cpp.width, cpp.height
        ));
        return Comparison {
            problems,
            largest: None,
            over: 0,
            differs: true,
        };
    }
    if rust.width > MAX_SIDE || rust.height > MAX_SIDE {
        problems.push(format!(
            "{name}: larger than {MAX_SIDE} by {MAX_SIDE}, use a smaller sample"
        ));
        return Comparison {
            problems,
            largest: None,
            over: 0,
            differs: true,
        };
    }
    let wanted = rust.width as usize * rust.height as usize * 4;
    for (label, picture) in [("Rust", rust), ("C++", cpp)] {
        if picture.rgba.len() != wanted {
            problems.push(format!(
                "{name}: the {label} run gave {} bytes of pixels, {wanted} expected",
                picture.rgba.len()
            ));
        }
    }
    if !problems.is_empty() {
        return Comparison {
            problems,
            largest: None,
            over: 0,
            differs: true,
        };
    }
    let mut largest = 0u8;
    let mut over = 0usize;
    for (left, right) in rust.rgba.chunks_exact(4).zip(cpp.rgba.chunks_exact(4)) {
        let pixel = left.iter().zip(right).map(|(a, b)| a.abs_diff(*b)).max().unwrap_or(0);
        largest = largest.max(pixel);
        if pixel > MAX_PIXEL_DIFFERENCE {
            over += 1;
        }
    }
    if over > 0 {
        problems.push(format!(
            "{name}: the pictures differ (largest pixel difference {largest}, {over} pixel(s) over {MAX_PIXEL_DIFFERENCE})"
        ));
    }
    Comparison {
        problems,
        largest: Some(largest),
        over,
        differs: largest > 0,
    }
}

/// Compares the two runs picture by picture, in the order of the samples: the comparison of each sample both runs
/// gave, and the problems, among them a sample missing from a run, a name that is no sample, and a C++ run that
/// decoded no picture at all.
pub fn compare_runs(rust: &[Picture], cpp: &[Picture], names: &[String]) -> (Vec<(String, Comparison)>, Vec<String>) {
    let mut comparisons = Vec::new();
    let mut problems = Vec::new();
    for (label, run) in [("rust", rust), ("cpp", cpp)] {
        for picture in run {
            if !names.contains(&picture.name) {
                problems.push(format!("{}: in the {label} run but not a sample", picture.name));
            }
        }
    }
    for name in names {
        let left = rust.iter().find(|picture| &picture.name == name);
        let right = cpp.iter().find(|picture| &picture.name == name);
        match (left, right) {
            (Some(left), Some(right)) => {
                let comparison = compare_picture(left, right);
                problems.extend(comparison.problems.iter().cloned());
                comparisons.push((name.clone(), comparison));
            }
            (None, _) => problems.push(format!("{name}: missing from the rust run")),
            (_, None) => problems.push(format!("{name}: missing from the cpp run")),
        }
    }
    if !names.is_empty() && !cpp.iter().any(|picture| picture.decoded) {
        problems.push("the C++ run decoded no picture: the page or the server failed".to_string());
    }
    (comparisons, problems)
}

/// The line after the picture lines: how many pictures differ, or a NOTE when all the cells are the same.
pub fn differing_line(differing: &[bool]) -> String {
    let count = differing.iter().filter(|&&yes| yes).count();
    if count == 0 {
        "NOTE: the two runs gave the same pixels for every picture: check that the switches reach the browser"
            .to_string()
    } else {
        format!(
            "{count} of {} picture(s) differ between the two runs (a pixel differs at all)",
            differing.len()
        )
    }
}

fn run_side(picture: &Picture) -> String {
    if picture.decoded {
        format!("{}x{} ok {:.1} ms", picture.width, picture.height, picture.ms)
    } else {
        format!("failed {:.1} ms", picture.ms)
    }
}

/// The line of one picture: both runs' sizes and times, then the largest pixel difference or the shared refusal.
fn picture_line(rust: &Picture, cpp: &Picture, comparison: &Comparison) -> String {
    let name = if rust.name.is_empty() { &cpp.name } else { &rust.name };
    let suffix = if !rust.decoded && !cpp.decoded {
        "both refuse it".to_string()
    } else if rust.decoded && !cpp.decoded {
        "only the Rust reader shows it".to_string()
    } else {
        match comparison.largest {
            Some(largest) => format!(
                "largest pixel difference {largest}, {} pixel(s) over {MAX_PIXEL_DIFFERENCE}",
                comparison.over
            ),
            None => "largest pixel difference -".to_string(),
        }
    };
    format!("{name}  rust: {}  cpp: {}  {suffix}", run_side(rust), run_side(cpp))
}

fn brotli_side(brotli: &Brotli) -> String {
    format!(
        "{} {} bytes hash 0x{:08x} {:.1} ms",
        if brotli.ok { "ok" } else { "failed" },
        brotli.length,
        brotli.hash,
        brotli.ms
    )
}

fn brotli_line(rust: &Brotli, cpp: &Brotli, length: u64, hash: u32) -> String {
    format!(
        "brotli  rust: {}  cpp: {}  expected {length} bytes hash 0x{hash:08x}",
        brotli_side(rust),
        brotli_side(cpp)
    )
}

fn required_number(value: &Value, key: &str) -> Result<f64> {
    value
        .get(key)
        .and_then(py::number)
        .map(|number| number.as_f64())
        .ok_or_else(|| Error::Runtime(format!("the page gave no {key}")))
}

fn cell_from_value(value: &Value) -> Option<[f64; 4]> {
    let items = value.as_list()?;
    if items.len() != 4 {
        return None;
    }
    let mut cell = [0.0; 4];
    for (slot, item) in cell.iter_mut().zip(items.iter()) {
        *slot = py::number(item)?.as_f64();
    }
    Some(cell)
}

fn picture_from_value(value: &Value) -> Result<Picture> {
    let cell_values = value
        .get("cells")
        .and_then(Value::as_list)
        .ok_or_else(|| Error::Runtime("the page gave no cell grid".into()))?;
    let mut cells = Vec::with_capacity(cell_values.len());
    for item in cell_values {
        let cell = cell_from_value(item)
            .ok_or_else(|| Error::Runtime("the page gave a cell that is not four numbers".into()))?;
        cells.push(cell);
    }
    Ok(Picture {
        name: value.get("name").and_then(Value::as_str).unwrap_or("").to_string(),
        decoded: py::truthy_of(value.get("decoded")),
        width: required_number(value, "width")? as u32,
        height: required_number(value, "height")? as u32,
        ms: required_number(value, "ms")?,
        cells,
        rgba: base64_decode(value.get("rgba").and_then(Value::as_str).unwrap_or(""))
            .ok_or_else(|| Error::Runtime("the page gave pixels that are not base64".into()))?,
    })
}

/// Decodes standard base64 (with = padding, as `btoa` writes it); None for any other character or length.
pub fn base64_decode(text: &str) -> Option<Vec<u8>> {
    fn digit(byte: u8) -> Option<u32> {
        match byte {
            b'A'..=b'Z' => Some(u32::from(byte - b'A')),
            b'a'..=b'z' => Some(u32::from(byte - b'a') + 26),
            b'0'..=b'9' => Some(u32::from(byte - b'0') + 52),
            b'+' => Some(62),
            b'/' => Some(63),
            _ => None,
        }
    }
    let bytes = text.as_bytes();
    if bytes.len() % 4 != 0 {
        return None;
    }
    let mut out = Vec::with_capacity(bytes.len() / 4 * 3);
    for (index, chunk) in bytes.chunks_exact(4).enumerate() {
        let last = index + 1 == bytes.len() / 4;
        let padding = chunk.iter().rev().take_while(|&&byte| byte == b'=').count();
        if padding > 2 || (padding > 0 && !last) {
            return None;
        }
        let mut value = 0u32;
        for &byte in &chunk[..4 - padding] {
            value = (value << 6) | digit(byte)?;
        }
        value <<= 6 * padding as u32;
        let three = [(value >> 16) as u8, (value >> 8) as u8, value as u8];
        out.extend_from_slice(&three[..3 - padding]);
    }
    Some(out)
}

fn brotli_from_value(value: &Value) -> Result<Brotli> {
    Ok(Brotli {
        ok: py::truthy_of(value.get("ok")),
        length: required_number(value, "length")? as u64,
        hash: required_number(value, "hash")? as u32,
        ms: required_number(value, "ms")?,
    })
}

fn run_from_value(value: &Value) -> Result<Run> {
    let picture_values = value
        .get("pictures")
        .and_then(Value::as_list)
        .ok_or_else(|| Error::Runtime("the page gave no pictures".into()))?;
    let mut pictures = Vec::with_capacity(picture_values.len());
    for item in picture_values {
        pictures.push(picture_from_value(item)?);
    }
    let brotli_value = value
        .get("brotli")
        .ok_or_else(|| Error::Runtime("the page gave no Brotli result".into()))?;
    Ok(Run {
        pictures,
        brotli: brotli_from_value(brotli_value)?,
        command_line: None,
    })
}

fn command_line_of(result: &Value) -> Option<Vec<String>> {
    if let Some(arguments) = result.get("arguments").and_then(Value::as_list) {
        let mut out = Vec::with_capacity(arguments.len());
        for item in arguments {
            out.push(item.as_str()?.to_string());
        }
        return Some(out);
    }
    let line = result.get("commandLine")?.as_str()?;
    Some(line.split_whitespace().map(str::to_string).collect())
}

fn read_command_line(ws: &mut WebSocket) -> Option<Vec<String>> {
    let reply = ws.call("Browser.getBrowserCommandLine", Value::Null).ok()?;
    command_line_of(&reply)
}

fn feature_switch<'a>(command_line: &'a [String], switch: &str) -> Option<&'a str> {
    let prefix = format!("{switch}=");
    command_line
        .iter()
        .rev()
        .find(|argument| argument.starts_with(&prefix))
        .map(String::as_str)
}

fn feature_line(label: &str, run: &Run, switch: &str) -> String {
    match &run.command_line {
        Some(command_line) => match feature_switch(command_line, switch) {
            Some(argument) => format!("{label}: {argument}"),
            None => format!("{label}: the browser gave its command line without {switch}"),
        },
        None => format!("{label}: the browser did not give its command line"),
    }
}

/// Why a run proves nothing about the readers: the browser gave no command line, or its feature switch does not
/// name every feature. None when the switch named them all.
pub fn switch_problem(
    label: &str,
    command_line: Option<&[String]>,
    switch: &str,
    other: &str,
    features: &[&str],
) -> Option<String> {
    let Some(command_line) = command_line else {
        return Some(format!(
            "{label}: the browser did not give its command line, so the run proves nothing"
        ));
    };
    let Some(argument) = feature_switch(command_line, switch) else {
        return Some(format!(
            "{label}: the browser ran without {switch}, so the run proves nothing"
        ));
    };
    if let Some(opposite) = feature_switch(command_line, other) {
        let listed: Vec<&str> = opposite[other.len() + 1..].split(',').collect();
        let crossed: Vec<&str> = features
            .iter()
            .copied()
            .filter(|feature| listed.contains(feature))
            .collect();
        if !crossed.is_empty() {
            return Some(format!(
                "{label}: {other} of the browser names {}, so the run proves nothing",
                crossed.join(", ")
            ));
        }
    }
    let named: Vec<&str> = argument[switch.len() + 1..].split(',').collect();
    let lacking: Vec<&str> = features
        .iter()
        .copied()
        .filter(|feature| !named.contains(feature))
        .collect();
    if lacking.is_empty() {
        None
    } else {
        Some(format!("{label}: {switch} of the browser lacks {}", lacking.join(", ")))
    }
}

fn value(ws: &mut WebSocket, expression: &str) -> Result<Value> {
    util::result_value(&util::evaluate_awaited(ws, expression)?)
}

fn wait_for_result(ws: &mut WebSocket) -> Result<Value> {
    let end = py::monotonic() + 120.0;
    loop {
        let raw = value(ws, "window.result ? window.result() : ''")?;
        if py::truthy(&raw) {
            return util::loads_or(&raw, "null");
        }
        if py::monotonic() >= end {
            return Err(Error::Runtime("the check page gave no result".into()));
        }
        py::sleep(0.2);
    }
}

/// Adds features to the browser's feature switch, or makes that switch when there is none.
pub fn add_feature_switch(args: &mut Vec<String>, switch: &str, features: &[&str]) {
    let prefix = format!("{switch}=");
    let names = features.join(",");
    if let Some(existing) = args.iter_mut().rev().find(|argument| argument.starts_with(&prefix)) {
        if existing.len() > prefix.len() {
            existing.push(',');
        }
        existing.push_str(&names);
    } else {
        args.push(format!("{prefix}{names}"));
    }
}

fn launch_args(browser: &Path, profile: &Path, switch: &str, features: &[&str]) -> Vec<String> {
    let mut args = vec![
        util::text(browser),
        format!("--user-data-dir={}", util::text(profile)),
        "--no-first-run".into(),
        "--no-default-browser-check".into(),
        "--disable-extensions".into(),
        "--autoplay-policy=no-user-gesture-required".into(),
        "--mute-audio".into(),
        // Browser.getBrowserCommandLine answers only in a browser under automation: it is the proof of the switch.
        "--enable-automation".into(),
    ];
    args.extend(KEEP_RENDERING.iter().map(|argument| argument.to_string()));
    add_feature_switch(&mut args, switch, features);
    args.extend([
        "--window-position=40,40".into(),
        "--window-size=1100,700".into(),
        "--remote-debugging-port=0".into(),
        "about:blank".into(),
    ]);
    args
}

fn page_for(pictures: &[String]) -> String {
    let list = py::dumps(&json!(pictures));
    PAGE.replacen("%GRID%", &GRID.to_string(), 1)
        .replacen("%PICTURES%", &list, 1)
        .replacen("%MAX_SIDE%", &MAX_SIDE.to_string(), 1)
}

/// The local site: the check page at /, each picture at /img/<name>, and sample.br at /brotli.
pub struct Site {
    server: Server,
    pub port: u16,
}

impl Site {
    pub fn new(folder: &Path, samples: &Samples, page: &str) -> Result<Site> {
        let mut pictures = Vec::new();
        for (name, content_type) in &samples.pictures {
            let bytes = std::fs::read(folder.join(name))?;
            pictures.push((name.clone(), content_type.clone(), bytes));
        }
        let brotli = std::fs::read(&samples.brotli)?;
        let html = page.as_bytes().to_vec();
        let server = Server::start_handling(0, static_files::SIMPLE, move |request, reply| {
            let head_only = request.method == "HEAD";
            let path = request.path.split(['?', '#']).next().unwrap_or("");
            if path == "/" || path == "/index.html" {
                reply.send_response(200);
                reply.send_header("Content-Type", "text/html; charset=utf-8");
                reply.send_header("Content-Length", &html.len().to_string());
                if reply.end_headers().is_ok() && !head_only {
                    let _ = reply.write(&html);
                }
                return;
            }
            if path == "/brotli" {
                reply.send_response(200);
                reply.send_header("Content-Type", "text/plain; charset=utf-8");
                reply.send_header("Content-Encoding", "br");
                reply.send_header("Content-Length", &brotli.len().to_string());
                if reply.end_headers().is_ok() && !head_only {
                    let _ = reply.write(&brotli);
                }
                return;
            }
            if let Some(rest) = path.strip_prefix("/img/") {
                let wanted = py::unquote(rest);
                let found = pictures.iter().find(|picture| picture.0.as_str() == wanted.as_str());
                if let Some((_, kind, bytes)) = found {
                    reply.send_response(200);
                    reply.send_header("Content-Type", kind);
                    reply.send_header("Content-Length", &bytes.len().to_string());
                    if reply.end_headers().is_ok() && !head_only {
                        let _ = reply.write(bytes);
                    }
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

fn run_once(browser: &Path, work: &Path, site_port: u16, switch: &str, features: &[&str]) -> Result<Run> {
    let profile = files::mkdtemp("rust-readers-", work)?;
    let args = launch_args(browser, &profile, switch, features);
    let mut proc = match util::start(&args) {
        Ok(proc) => proc,
        Err(e) => {
            files::rmtree(&profile);
            return Err(e);
        }
    };
    let mut port = None;
    let ran = (|| -> Result<Run> {
        let found = devtools_port(&profile)?;
        port = Some(found);
        let mut ws = util::open_tab(found, &format!("http://127.0.0.1:{site_port}/"))?;
        ws.set_timeout(Some(120.0))?;
        py::sleep(1.0);
        let got = (|| -> Result<Run> {
            let data = wait_for_result(&mut ws)?;
            let command_line = read_command_line(&mut ws);
            let mut run = run_from_value(&data)?;
            run.command_line = command_line;
            Ok(run)
        })();
        ws.close();
        got
    })();
    let closed = util::close_or_stop(port, &mut proc, &profile);
    files::rmtree(&profile);
    let run = ran?;
    closed?;
    Ok(run)
}

fn picture_value(picture: &Picture) -> Value {
    json!({
        "name": picture.name,
        "decoded": picture.decoded,
        "width": picture.width,
        "height": picture.height,
        "ms": picture.ms,
        "cells": picture.cells,
    })
}

fn brotli_value(brotli: &Brotli) -> Value {
    json!({
        "ok": brotli.ok,
        "length": brotli.length,
        "hash": brotli.hash,
        "ms": brotli.ms,
    })
}

fn run_value(run: &Run) -> Value {
    let pictures: Vec<Value> = run.pictures.iter().map(picture_value).collect();
    let command_line = run
        .command_line
        .as_ref()
        .map_or(Value::Null, |arguments| json!(arguments));
    json!({
        "command_line": command_line,
        "pictures": pictures,
        "brotli": brotli_value(&run.brotli),
    })
}

/// The command line.
pub struct Options {
    pub browser: PathBuf,
    pub work: PathBuf,
    pub samples: PathBuf,
    pub json: Option<PathBuf>,
}

/// `main()` once the command line is read; the exit code.
pub fn main(a: &Options, out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    let samples = match check_samples(&a.samples) {
        Ok(samples) => samples,
        Err(message) => {
            let _ = writeln!(err, "rust-readers-check: {message}");
            return 2;
        }
    };
    match run_main(a, &samples, out) {
        Ok(code) => code,
        Err(e) => util::complain(err, &e),
    }
}

fn run_main(a: &Options, samples: &Samples, out: &mut dyn Write) -> Result<u8> {
    std::fs::create_dir_all(&a.work)?;
    let expected = std::fs::read(&samples.text)?;
    let expected_length = expected.len() as u64;
    let expected_hash = fnv1a(&expected);
    let names: Vec<String> = samples.pictures.iter().map(|(name, _)| name.clone()).collect();
    let page = page_for(&names);
    let mut site = Site::new(&a.samples, samples, &page)?;
    let browser = thoron_common::paths::resolve(&a.browser);
    let mut problems = Vec::new();
    let mut rust_run = None;
    let mut cpp_run = None;
    let ran = (|| -> Result<()> {
        rust_run = Some(run_once(&browser, &a.work, site.port, ENABLE_SWITCH, &RUST_FEATURES)?);
        cpp_run = Some(run_once(&browser, &a.work, site.port, DISABLE_SWITCH, &RUST_FEATURES)?);
        Ok(())
    })();
    site.shutdown();
    if let Err(e) = ran {
        if util::caught(&e) {
            problems.push(format!("the run failed: {e}"));
        } else {
            return Err(e);
        }
    }
    if let Some(run) = &rust_run {
        writeln!(out, "{}", feature_line("rust", run, ENABLE_SWITCH))?;
        problems.extend(switch_problem(
            "rust",
            run.command_line.as_deref(),
            ENABLE_SWITCH,
            DISABLE_SWITCH,
            &RUST_FEATURES,
        ));
    }
    if let Some(run) = &cpp_run {
        writeln!(out, "{}", feature_line("cpp", run, DISABLE_SWITCH))?;
        problems.extend(switch_problem(
            "cpp",
            run.command_line.as_deref(),
            DISABLE_SWITCH,
            ENABLE_SWITCH,
            &RUST_FEATURES,
        ));
    }
    if let (Some(rust), Some(cpp)) = (&rust_run, &cpp_run) {
        let (comparisons, found) = compare_runs(&rust.pictures, &cpp.pictures, &names);
        let mut differing = Vec::new();
        for (name, comparison) in &comparisons {
            let left = rust.pictures.iter().find(|picture| &picture.name == name);
            let right = cpp.pictures.iter().find(|picture| &picture.name == name);
            if let (Some(left), Some(right)) = (left, right) {
                writeln!(out, "{}", picture_line(left, right, comparison))?;
            }
            differing.push(comparison.differs);
        }
        problems.extend(found);
        writeln!(
            out,
            "{}",
            brotli_line(&rust.brotli, &cpp.brotli, expected_length, expected_hash)
        )?;
        problems.extend(brotli_problems("rust", &rust.brotli, expected_length, expected_hash));
        problems.extend(brotli_problems("cpp", &cpp.brotli, expected_length, expected_hash));
        writeln!(out, "{}", differing_line(&differing))?;
    }
    if let Some(path) = &a.json {
        let mut root = Map::new();
        root.insert(
            "samples".into(),
            json!({
                "pictures": names,
                "brotli": {"length": expected_length, "hash": expected_hash},
            }),
        );
        root.insert("rust".into(), rust_run.as_ref().map_or(Value::Null, run_value));
        root.insert("cpp".into(), cpp_run.as_ref().map_or(Value::Null, run_value));
        root.insert("problems".into(), json!(problems));
        files::write_text(path, &py::dumps_indent(&Value::Map(root), 1))?;
    }
    for problem in &problems {
        writeln!(out, "{problem}")?;
    }
    if problems.is_empty() {
        writeln!(out, "RUST READERS CHECK: PASSED")?;
        Ok(0)
    } else {
        writeln!(out, "RUST READERS CHECK: FAILED ({} problem(s))", problems.len())?;
        Ok(1)
    }
}
