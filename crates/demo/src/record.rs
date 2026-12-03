// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The recording: the pictures taken while a scene runs, where the pointer goes, the frames of the GIF made from
//! them (the window framed, the pointer and the clicks drawn) and ffmpeg's two runs that make the GIF.

use std::collections::HashMap;
use std::path::Path;
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;

use thoron_qa::{py, Error, Result};

use crate::raster::{gaussian_blur, Coverage, Filter, Image, Path as Outline};
use crate::{pure_path, BACKDROP, FPS, FRAME_W, PAD, SCALE, WINDOW};

/// A move of the pointer: when it starts and ends (s since the recording started), and where it goes (window
/// pixels, DIP).
pub type Move = (f64, f64, f64, f64);

/// A picture taken and when (s since the recording started).
pub type Frame = (f64, Image);

type Running = (Arc<AtomicBool>, JoinHandle<Vec<Frame>>);

/// Prints the browser's windows FPS times a second while a scene runs, and keeps where the pointer goes.
pub struct Recorder {
    pub pid: u32,
    pub frames: Vec<Frame>,
    pub moves: Vec<Move>,
    pub clicks: Vec<f64>,
    pub pointer: (f64, f64),
    /// Right and bottom of the button a menu opens from (window pixels), read by the pictures as they are taken.
    anchor: Arc<Mutex<Option<(i64, i64)>>>,
    pub t0: f64,
    running: Option<Running>,
}

impl Recorder {
    pub fn new(pid: u32) -> Recorder {
        Recorder {
            pid,
            frames: Vec::new(),
            moves: Vec::new(),
            clicks: Vec::new(),
            pointer: (WINDOW.0 as f64 * 0.55, WINDOW.1 as f64 * 0.75),
            anchor: Arc::new(Mutex::new(None)),
            t0: 0.0,
            running: None,
        }
    }

    pub fn now(&self) -> f64 {
        py::perf_counter() - self.t0
    }

    pub fn anchor(&self) -> Option<(i64, i64)> {
        *self.anchor.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn set_anchor(&self, anchor: (i64, i64)) {
        *self.anchor.lock().unwrap_or_else(|e| e.into_inner()) = Some(anchor);
    }

    /// `move(x, y, seconds)`: the pointer goes to (x, y) in `seconds`, which pass.
    pub fn move_to(&mut self, x: f64, y: f64, seconds: f64) {
        let start = self.now();
        self.moves.push((start, start + seconds, x, y));
        py::sleep(seconds);
    }

    pub fn click(&mut self) {
        let now = self.now();
        self.clicks.push(now);
    }

    /// `__enter__`: from now on `grab` takes a picture FPS times a second, on a thread of its own.
    pub fn start(&mut self, grab: impl Fn(Option<(i64, i64)>, &mut Masks) -> Option<Image> + Send + 'static) {
        self.t0 = py::perf_counter();
        let stop = Arc::new(AtomicBool::new(false));
        let (stopping, anchor, t0) = (stop.clone(), self.anchor.clone(), self.t0);
        let thread = std::thread::spawn(move || {
            let step = 1.0 / FPS as f64;
            let mut frames = Vec::new();
            let mut masks = Masks::default();
            while !stopping.load(Ordering::SeqCst) {
                let started = py::perf_counter();
                let at = *anchor.lock().unwrap_or_else(|e| e.into_inner());
                if let Some(frame) = grab(at, &mut masks) {
                    frames.push((started - t0, frame));
                }
                py::sleep((step - (py::perf_counter() - started)).max(0.0));
            }
            frames
        });
        self.running = Some((stop, thread));
    }

    /// `__exit__`: the pictures stop; those taken are kept.
    pub fn stop(&mut self) {
        if let Some((stop, thread)) = self.running.take() {
            stop.store(true, Ordering::SeqCst);
            if let Ok(frames) = thread.join() {
                self.frames.extend(frames);
            }
        }
    }
}

impl Drop for Recorder {
    fn drop(&mut self) {
        self.stop();
    }
}

/// The menus' masks and shadows by size, made once each (`_MASKS`, `_SHADOWS`).
#[derive(Default)]
pub struct Masks {
    masks: HashMap<(usize, usize), Image>,
    shadows: HashMap<(usize, usize), Image>,
}

impl Masks {
    /// `popup_mask(size)`: a menu's own window is its panel inside a transparent shadow, which PrintWindow
    /// paints black: only the panel is kept (its rounded corners drawn smooth).
    pub fn mask(&mut self, size: (usize, usize)) -> &Image {
        self.masks.entry(size).or_insert_with(|| popup_mask(size))
    }

    /// `popup_shadow(size)`: the soft shadow a menu casts on the window under it (the one Windows draws is
    /// transparent and is lost).
    pub fn shadow(&mut self, size: (usize, usize)) -> &Image {
        if !self.shadows.contains_key(&size) {
            let shadow = popup_shadow(self.mask(size));
            self.shadows.insert(size, shadow);
        }
        &self.shadows[&size]
    }
}

/// The panel of a menu's window of `size`: inside 7 DIP at the sides, 5 at the top and 9 at the bottom, its
/// corners rounded by 12.
pub fn popup_mask(size: (usize, usize)) -> Image {
    let s = SCALE as f64;
    let (inset_x, top, bottom, radius) = (7.0 * s, 5.0 * s, 9.0 * s, 12.0 * s);
    let path = Outline::rounded_rect(inset_x, top, size.0 as f64 - inset_x, size.1 as f64 - bottom, radius);
    Coverage::of(&path, size.0, size.1).to_gray(size.0, size.1, 255)
}

/// The mask at 90/255 of its strength, 3 DIP lower, blurred by 5 DIP.
pub fn popup_shadow(mask: &Image) -> Image {
    let mut shadow = Image::new(mask.w, mask.h, &[0]);
    let mut faint = mask.clone();
    for v in &mut faint.data {
        *v = (*v as u32 * 90 / 255) as u8;
    }
    shadow.paste(&faint, (0, 3 * SCALE as i64), None);
    gaussian_blur(&shadow, 5.0 * SCALE as f64)
}

/// Where a menu's window of `width` goes in the picture of the browser's window `main` (screen rectangles as
/// left, top, right, bottom): where it is when it is over the window; moved onto the screen (as the recording
/// moves the menus), where Chrome puts a menu under its button (measured), when a button is the anchor.
pub fn popup_at(main: (i64, i64, i64, i64), rect: (i64, i64, i64, i64), anchor: Option<(i64, i64)>) -> (i64, i64) {
    let width = rect.2 - rect.0;
    match anchor {
        Some((ax, ay)) if !(main.0 <= rect.0 && rect.2 <= main.2 && main.1 <= rect.1) => {
            (ax + 6 * SCALE as i64 - width, ay - 4 * SCALE as i64)
        }
        _ => (rect.0 - main.0, rect.1 - main.1),
    }
}

/// Where `point_in_menu` points for an element whose box in the menu's page is `b` (x, y, width, height and the
/// page's innerWidth), the menu opened from the button whose right and bottom are `anchor`: window pixels, DIP.
pub fn menu_point(anchor: (i64, i64), b: &[f64]) -> (f64, f64) {
    let s = SCALE as f64;
    let width = (b[4] + 14.0) * s; // the page and the panel's shadow on both sides
    let left = anchor.0 as f64 + 6.0 * s - width; // the menu's window, as the pictures place it
    let top = anchor.1 as f64 - 4.0 * s;
    (left / s + 7.0 + b[0] + b[2] / 2.0, top / s + 5.0 + b[1] + b[3] / 2.0)
}

/// Whether a menu's picture is one to leave out: a menu that is closing is printed black for a moment (the
/// middle of it, made 8 x 8, has nothing brighter than 24).
pub fn closing(part: &Image) -> bool {
    let (w, h) = (part.w as i64, part.h as i64);
    let middle = part.crop(w / 4, h / 4, w * 3 / 4, h * 3 / 4).to_gray();
    middle.resize(8, 8, Filter::Bicubic).extrema().1 < 24
}

/// The browser's windows put together as a person sees them (`Recorder.grab` once the windows are printed):
/// the largest is the window, each other one large enough a menu over it, with its shadow; then made FRAME_W
/// wide. `windows`: each picture with its screen rectangle, the window first.
pub fn put_together(
    windows: Vec<(Image, (i64, i64, i64, i64))>,
    anchor: Option<(i64, i64)>,
    masks: &mut Masks,
) -> Option<Image> {
    let mut found = windows.into_iter();
    let (mut picture, main) = found.next()?;
    for (part, rect) in found {
        let at = popup_at(main, rect, anchor);
        let size = (part.w, part.h);
        picture.paste_color(&[24, 16, 48], at, masks.shadow(size));
        picture.paste(&part, at, Some(masks.mask(size)));
    }
    let w = FRAME_W;
    let h = (picture.h as f64 * w as f64 / picture.w as f64).round_ties_even() as usize;
    Some(picture.resize(w, h, Filter::Lanczos))
}

/// `_ease(u)`: slow at the start and at the end.
pub fn ease(u: f64) -> f64 {
    0.5 - 0.5 * (std::f64::consts::PI * u.clamp(0.0, 1.0)).cos()
}

/// `pointer_at(rec, t)`: where the pointer is at `t`.
pub fn pointer_at(rec: &Recorder, t: f64) -> (f64, f64) {
    let (mut x, mut y) = rec.pointer;
    for &(start, end, tx, ty) in &rec.moves {
        if t >= end {
            (x, y) = (tx, ty);
        } else if t > start {
            let u = ease((t - start) / (end - start));
            (x, y) = (x + (tx - x) * u, y + (ty - y) * u);
            break;
        }
    }
    (x, y)
}

/// `pointer_sprite(height)`: an arrow pointer with a soft shadow, as drawn at 4 times the size and made smaller
/// (smooth edges).
pub fn pointer_sprite(height: u32) -> Image {
    let k = 4.0;
    let s = height as f64 * k / 20.0;
    let (big_w, big_h) = ((14.0 * s) as usize + 32, (21.0 * s) as usize + 32);
    let (w, h) = (big_w / 4, big_h / 4);
    // a point of the large drawing, in the small one
    let (fx, fy) = (w as f64 / big_w as f64, h as f64 / big_h as f64);
    let at = |x: f64, y: f64, dx: f64, dy: f64| ((2.0 * k + x * s + dx) * fx, (2.0 * k + y * s + dy) * fy);
    let shape = [
        (0.0, 0.0),
        (0.0, 17.0),
        (4.2, 13.2),
        (7.0, 19.5),
        (9.6, 18.4),
        (6.9, 12.2),
        (12.4, 12.2),
    ];
    let inner = [
        (1.6, 3.6),
        (1.6, 13.4),
        (4.6, 10.4),
        (7.6, 17.2),
        (8.2, 16.9),
        (5.3, 10.5),
        (9.2, 10.5),
    ];
    let mut img = Image::new(w, h, &[0, 0, 0, 0]);
    let fill = |img: &mut Image, points: &[(f64, f64)], dx: f64, dy: f64, color: [u8; 4]| {
        let points: Vec<(f64, f64)> = points.iter().map(|&(x, y)| at(x, y, dx, dy)).collect();
        let coverage = Coverage::of(&Outline::polygon(&points), w, h);
        img.paint(&coverage, color);
    };
    fill(&mut img, &shape, 1.5 * k, 2.0 * k, [0, 0, 0, 70]);
    fill(&mut img, &shape, 0.0, 0.0, [255, 255, 255, 255]);
    fill(&mut img, &inner, 0.0, 0.0, [20, 20, 24, 255]);
    img
}

/// `framing(size)`: the plain border, the window's rounded corners and its shadow for a picture of `size`:
/// (base, mask).
pub fn framing(size: (usize, usize)) -> (Image, Image) {
    let (w, h) = size;
    let (cw, ch) = (w + 2 * PAD, h + 2 * PAD);
    let mask = Coverage::of(&Outline::rounded_rect(0.0, 0.0, w as f64, h as f64, 8.0), w, h).to_gray(w, h, 255);
    let pad = PAD as f64;
    let shadow = Outline::rounded_rect(pad, pad + 4.0, pad + w as f64 + 1.0, pad + h as f64 + 5.0, 10.0);
    let shadow = gaussian_blur(&Coverage::of(&shadow, cw, ch).to_gray(cw, ch, 70), 9.0);
    let mut base = Image::new(cw, ch, &[BACKDROP.0, BACKDROP.1, BACKDROP.2, 255]);
    base.paste_color(&[40, 20, 80, 255], (0, 0), &shadow);
    (base, mask)
}

/// `still(rec, target)` once the picture is taken: framed as the GIFs are, without a pointer.
pub fn still_image(picture: &Image) -> Image {
    let (mut base, mask) = framing((picture.w, picture.h));
    base.paste(picture, (PAD as i64, PAD as i64), Some(&mask));
    base.to_rgb()
}

/// The picture that shows at `t`: the newest one taken by then, looked for from `index` on.
pub fn frame_index(frames: &[Frame], mut index: usize, t: f64) -> usize {
    while index + 1 < frames.len() && frames[index + 1].0 <= t {
        index += 1;
    }
    index
}

/// How many frames the GIF has: FPS a second, from 0 to the last picture, both ends.
pub fn frame_count(end: f64) -> usize {
    (end * FPS as f64) as usize + 1
}

/// `compose(rec, out_dir)`: the frames of the GIF (f00000.png and on), FPS a second, each the newest picture
/// with the pointer and the clicks drawn; how many.
pub fn compose(rec: &Recorder, out_dir: &Path) -> Result<usize> {
    let Some((_, first)) = rec.frames.first() else {
        return Err(Error::Runtime("no picture was taken".into()));
    };
    let (w, h) = (first.w, first.h);
    let (cw, ch) = (w + 2 * PAD, h + 2 * PAD);
    let (base, mask) = framing((w, h));
    let sprite = pointer_sprite(22);
    let factor = w as f64 / WINDOW.0 as f64;
    let end = rec.frames[rec.frames.len() - 1].0;
    let (mut count, mut index) = (0, 0);
    for i in 0..frame_count(end) {
        let t = i as f64 / FPS as f64;
        index = frame_index(&rec.frames, index, t);
        let mut frame = base.clone();
        frame.paste(&rec.frames[index].1, (PAD as i64, PAD as i64), Some(&mask));
        let (x, y) = pointer_at(rec, t);
        let (px, py) = (PAD as f64 + x * factor, PAD as f64 + y * factor);
        for c in &rec.clicks {
            let age = t - c;
            if (0.0..0.45).contains(&age) {
                let r = 6.0 + 22.0 * ease(age / 0.45);
                let alpha = (200.0 * (1.0 - age / 0.45)) as u8;
                frame.blend(&Coverage::of(&ring(px, py, r, 3.0), cw, ch), [124, 58, 237, alpha]);
            }
        }
        frame.alpha_composite(&sprite, ((px - 2.0) as i64, (py - 2.0) as i64));
        frame.to_rgb().save(&out_dir.join(format!("f{i:05}.png")), false)?;
        count += 1;
    }
    Ok(count)
}

/// The outline Pillow's `ellipse((x - r, y - r, x + r, y + r), width=width)` draws: a ring `width` wide inside
/// the box (whose last row and column count).
pub fn ring(x: f64, y: f64, r: f64, width: f64) -> Outline {
    let (cx, cy, outer) = (x + 0.5, y + 0.5, r + 0.5);
    let mut path = Outline::ellipse(cx, cy, outer, outer, false);
    path.extend(Outline::ellipse(
        cx,
        cy,
        (outer - width).max(0.0),
        (outer - width).max(0.0),
        true,
    ));
    path
}

/// The first ffmpeg run: a palette made for the frames, from what changes between them.
pub fn palette_command(frames_dir: &Path) -> Vec<String> {
    let pattern = pure_path(&frames_dir.join("f%05d.png"));
    let palette = pure_path(&frames_dir.join("palette.png"));
    [
        "ffmpeg",
        "-v",
        "error",
        "-y",
        "-framerate",
        &FPS.to_string(),
        "-i",
        &pattern,
        "-vf",
        "palettegen=max_colors=256:stats_mode=diff",
        &palette,
    ]
    .iter()
    .map(|a| a.to_string())
    .collect()
}

/// The second ffmpeg run: the GIF with that palette, changes only where pictures change, and looped.
pub fn gif_command(frames_dir: &Path, target: &Path) -> Vec<String> {
    let pattern = pure_path(&frames_dir.join("f%05d.png"));
    let palette = pure_path(&frames_dir.join("palette.png"));
    [
        "ffmpeg",
        "-v",
        "error",
        "-y",
        "-framerate",
        &FPS.to_string(),
        "-i",
        &pattern,
        "-i",
        &palette,
        "-lavfi",
        "paletteuse=dither=sierra2_4a:diff_mode=rectangle",
        "-loop",
        "0",
        &pure_path(target),
    ]
    .iter()
    .map(|a| a.to_string())
    .collect()
}

/// `subprocess.run(command, check=True)`: the program's output is the console's; an OSError (as Python's
/// CalledProcessError reads) when it fails.
fn checked(command: &[String]) -> Result<()> {
    let status = Command::new(&command[0]).args(&command[1..]).status()?;
    if status.success() {
        return Ok(());
    }
    let code = status
        .code()
        .map_or(1, |c| if cfg!(windows) { c as u32 as i64 } else { c as i64 });
    Err(Error::Os(format!(
        "Command '{}' returned non-zero exit status {code}.",
        thoron_common::python::list(command)
    )))
}

/// `encode(frames_dir, target)`: a GIF with a palette made for it, changes only where pictures change, and
/// looped.
pub fn encode(frames_dir: &Path, target: &Path) -> Result<()> {
    checked(&palette_command(frames_dir))?;
    checked(&gif_command(frames_dir, target))
}
