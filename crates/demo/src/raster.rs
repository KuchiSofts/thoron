// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! Pictures as the recorder drew them with Pillow: L, RGB and RGBA pictures, crops, pastes through a mask,
//! alpha compositing, resizing (Lanczos and bicubic, as Pillow resamples), Gaussian blur, PNG files, and shapes
//! filled with smooth edges (polygons, rectangles with round corners, ellipses, rings and glyph outlines).
//!
//! Pillow fills shapes without smoothing, so the Python drew some of them at four times the size and made them
//! smaller; here every shape is filled by the area it covers in each pixel, which comes to the same picture.

use std::f64::consts::PI;
use std::io;

/// A picture: `bands` bytes a pixel (1: L, 3: RGB, 4: RGBA with straight alpha), the top row first.
#[derive(Clone, Debug, PartialEq)]
pub struct Image {
    pub w: usize,
    pub h: usize,
    pub bands: usize,
    pub data: Vec<u8>,
}

/// How a picture is resampled.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Filter {
    /// `Image.LANCZOS`.
    Lanczos,
    /// `Image.BICUBIC` (Pillow's default for `resize`).
    Bicubic,
}

/// `(a * m + b * (255 - m)) / 255`, rounded.
fn mix(a: u8, b: u8, m: u8) -> u8 {
    ((a as u32 * m as u32 + b as u32 * (255 - m as u32) + 127) / 255) as u8
}

fn to_byte(value: f64) -> u8 {
    value.round().clamp(0.0, 255.0) as u8
}

impl Image {
    /// `Image.new(mode, (w, h), color)`: the mode is the number of bands of `color`.
    pub fn new(w: usize, h: usize, color: &[u8]) -> Image {
        let mut data = Vec::with_capacity(w * h * color.len());
        for _ in 0..w * h {
            data.extend_from_slice(color);
        }
        Image {
            w,
            h,
            bands: color.len(),
            data,
        }
    }

    /// The pixel at (x, y).
    pub fn pixel(&self, x: usize, y: usize) -> &[u8] {
        let i = (y * self.w + x) * self.bands;
        &self.data[i..i + self.bands]
    }

    /// `crop((left, top, right, bottom))`: what lies outside the picture is 0.
    pub fn crop(&self, left: i64, top: i64, right: i64, bottom: i64) -> Image {
        let (w, h) = ((right - left).max(0) as usize, (bottom - top).max(0) as usize);
        let mut out = Image::new(w, h, &vec![0; self.bands]);
        for y in 0..h {
            let sy = top + y as i64;
            if sy < 0 || sy >= self.h as i64 {
                continue;
            }
            let x0 = left.max(0);
            let x1 = right.min(self.w as i64);
            if x1 <= x0 {
                continue;
            }
            let from = (sy as usize * self.w + x0 as usize) * self.bands;
            let to = (y * w + (x0 - left) as usize) * self.bands;
            let n = (x1 - x0) as usize * self.bands;
            out.data[to..to + n].copy_from_slice(&self.data[from..from + n]);
        }
        out
    }

    /// `convert("RGB")`: L repeated in the three bands, RGBA without its alpha.
    pub fn to_rgb(&self) -> Image {
        let data = match self.bands {
            1 => self.data.iter().flat_map(|&v| [v, v, v]).collect(),
            3 => self.data.clone(),
            _ => self
                .data
                .chunks_exact(self.bands)
                .flat_map(|p| [p[0], p[1], p[2]])
                .collect(),
        };
        Image {
            w: self.w,
            h: self.h,
            bands: 3,
            data,
        }
    }

    /// `convert("L")`: ITU-R 601-2 luma, as Pillow computes it.
    pub fn to_gray(&self) -> Image {
        let data = match self.bands {
            1 => self.data.clone(),
            _ => self
                .data
                .chunks_exact(self.bands)
                .map(|p| ((p[0] as u32 * 19595 + p[1] as u32 * 38470 + p[2] as u32 * 7471 + 0x8000) >> 16) as u8)
                .collect(),
        };
        Image {
            w: self.w,
            h: self.h,
            bands: 1,
            data,
        }
    }

    /// `getextrema()` of an L picture: its smallest and largest value.
    pub fn extrema(&self) -> (u8, u8) {
        let min = self.data.iter().copied().min().unwrap_or(0);
        let max = self.data.iter().copied().max().unwrap_or(0);
        (min, max)
    }

    /// `resize((w, h), filter)`. RGBA is resampled with its colours multiplied by alpha, as Pillow does.
    pub fn resize(&self, w: usize, h: usize, filter: Filter) -> Image {
        if (w, h) == (self.w, self.h) {
            return self.clone();
        }
        let bands = self.bands;
        let premultiplied = bands == 4;
        // across first, from the bytes: f32 rows as wide as the new picture
        let across = taps(self.w, w, filter);
        let mut wide = vec![0f32; w * self.h * bands];
        let mut pixel = [0f32; 4];
        for y in 0..self.h {
            let row = &self.data[y * self.w * bands..(y + 1) * self.w * bands];
            let out = &mut wide[y * w * bands..(y + 1) * w * bands];
            for (x, (first, weights)) in across.iter().enumerate() {
                let mut sum = [0f32; 4];
                for (k, weight) in weights.iter().enumerate() {
                    let at = (first + k) * bands;
                    for b in 0..bands {
                        pixel[b] = row[at + b] as f32;
                    }
                    if premultiplied {
                        let a = pixel[3] / 255.0;
                        pixel[0] *= a;
                        pixel[1] *= a;
                        pixel[2] *= a;
                    }
                    for b in 0..bands {
                        sum[b] += pixel[b] * weight;
                    }
                }
                out[x * bands..(x + 1) * bands].copy_from_slice(&sum[..bands]);
            }
        }
        // then down, a whole row at a time
        let down = taps(self.h, h, filter);
        let mut data = vec![0u8; w * h * bands];
        let mut sum = vec![0f32; w * bands];
        for (y, (first, weights)) in down.iter().enumerate() {
            sum.iter_mut().for_each(|v| *v = 0.0);
            for (k, weight) in weights.iter().enumerate() {
                let row = &wide[(first + k) * w * bands..(first + k + 1) * w * bands];
                for (s, v) in sum.iter_mut().zip(row) {
                    *s += v * weight;
                }
            }
            let out = &mut data[y * w * bands..(y + 1) * w * bands];
            if premultiplied {
                for (o, p) in out.chunks_exact_mut(4).zip(sum.chunks_exact(4)) {
                    let a = p[3].round().clamp(0.0, 255.0);
                    let undo = if a > 0.0 { 255.0 / a } else { 0.0 };
                    for b in 0..3 {
                        o[b] = to_byte((p[b] * undo) as f64);
                    }
                    o[3] = a as u8;
                }
            } else {
                for (o, v) in out.iter_mut().zip(&sum) {
                    *o = to_byte(*v as f64);
                }
            }
        }
        Image { w, h, bands, data }
    }

    /// `paste(src, at, mask)`: `src` (L, RGB or RGBA; made this picture's mode first) put at `at`, through the
    /// L picture `mask` when there is one.
    pub fn paste(&mut self, src: &Image, at: (i64, i64), mask: Option<&Image>) {
        let bands = self.bands;
        for y in 0..src.h {
            let ty = at.1 + y as i64;
            if ty < 0 || ty >= self.h as i64 {
                continue;
            }
            for x in 0..src.w {
                let tx = at.0 + x as i64;
                if tx < 0 || tx >= self.w as i64 {
                    continue;
                }
                let m = mask.map_or(255, |m| m.data[y * m.w + x]);
                if m == 0 {
                    continue;
                }
                let s = src.pixel(x, y);
                let i = (ty as usize * self.w + tx as usize) * bands;
                for b in 0..bands {
                    let value = match (src.bands, b) {
                        (1, 3) | (3, 3) => 255,
                        (1, _) => s[0],
                        (_, 0) if bands == 1 => {
                            ((s[0] as u32 * 19595 + s[1] as u32 * 38470 + s[2] as u32 * 7471 + 0x8000) >> 16) as u8
                        }
                        _ => s[b],
                    };
                    self.data[i + b] = mix(value, self.data[i + b], m);
                }
            }
        }
    }

    /// `paste(color, at, mask)`: a plain colour of this picture's mode put through `mask` at `at`.
    pub fn paste_color(&mut self, color: &[u8], at: (i64, i64), mask: &Image) {
        let bands = self.bands;
        for y in 0..mask.h {
            let ty = at.1 + y as i64;
            if ty < 0 || ty >= self.h as i64 {
                continue;
            }
            for x in 0..mask.w {
                let tx = at.0 + x as i64;
                if tx < 0 || tx >= self.w as i64 {
                    continue;
                }
                let m = mask.data[y * mask.w + x];
                if m == 0 {
                    continue;
                }
                let i = (ty as usize * self.w + tx as usize) * bands;
                for b in 0..bands {
                    self.data[i + b] = mix(color[b.min(color.len() - 1)], self.data[i + b], m);
                }
            }
        }
    }

    /// `alpha_composite(src, at)`: the RGBA picture `src` over this RGBA one.
    pub fn alpha_composite(&mut self, src: &Image, at: (i64, i64)) {
        for y in 0..src.h {
            let ty = at.1 + y as i64;
            if ty < 0 || ty >= self.h as i64 {
                continue;
            }
            for x in 0..src.w {
                let tx = at.0 + x as i64;
                if tx < 0 || tx >= self.w as i64 {
                    continue;
                }
                let s = src.pixel(x, y);
                let i = (ty as usize * self.w + tx as usize) * 4;
                over(&mut self.data[i..i + 4], [s[0], s[1], s[2]], s[3] as f64 / 255.0);
            }
        }
    }

    /// A shape filled with `color` (RGBA) the way `ImageDraw.Draw(picture, "RGBA")` fills: the colour laid over
    /// what is there with its alpha, times how much of each pixel the shape covers.
    pub fn blend(&mut self, coverage: &Coverage, color: [u8; 4]) {
        let alpha = color[3] as f64 / 255.0;
        self.each(coverage, |pixel, m| match pixel.len() {
            1 => pixel[0] = to_byte(pixel[0] as f64 + (color[0] as f64 - pixel[0] as f64) * alpha * m),
            3 => {
                for b in 0..3 {
                    pixel[b] = to_byte(pixel[b] as f64 + (color[b] as f64 - pixel[b] as f64) * alpha * m);
                }
            }
            _ => over(pixel, [color[0], color[1], color[2]], alpha * m),
        });
    }

    /// A shape filled with `color` the way `ImageDraw.Draw(picture)` fills a picture drawn at four times the size
    /// and made smaller: the colour (its alpha too) replaces what is there, in proportion to the area covered.
    pub fn paint(&mut self, coverage: &Coverage, color: [u8; 4]) {
        self.each(coverage, |pixel, m| match pixel.len() {
            1 => pixel[0] = to_byte(pixel[0] as f64 + (color[0] as f64 - pixel[0] as f64) * m),
            3 => {
                for b in 0..3 {
                    pixel[b] = to_byte(pixel[b] as f64 + (color[b] as f64 - pixel[b] as f64) * m);
                }
            }
            _ => {
                // in premultiplied values, as Pillow resizes RGBA
                let (da, ca) = (pixel[3] as f64 / 255.0, color[3] as f64 / 255.0);
                let a = da + (ca - da) * m;
                for b in 0..3 {
                    let premultiplied = pixel[b] as f64 * da + (color[b] as f64 * ca - pixel[b] as f64 * da) * m;
                    pixel[b] = if a > 0.0 { to_byte(premultiplied / a) } else { 0 };
                }
                pixel[3] = to_byte(a * 255.0);
            }
        });
    }

    fn each(&mut self, coverage: &Coverage, mut apply: impl FnMut(&mut [u8], f64)) {
        let bands = self.bands;
        for y in 0..coverage.h {
            let ty = coverage.y0 + y as i64;
            if ty < 0 || ty >= self.h as i64 {
                continue;
            }
            for x in 0..coverage.w {
                let tx = coverage.x0 + x as i64;
                if tx < 0 || tx >= self.w as i64 {
                    continue;
                }
                let m = coverage.data[y * coverage.w + x];
                if m <= 0.0 {
                    continue;
                }
                let i = (ty as usize * self.w + tx as usize) * bands;
                apply(&mut self.data[i..i + bands], m);
            }
        }
    }

    /// The picture as a PNG file; `best`: the smallest file (`optimize=True`).
    pub fn png(&self, best: bool) -> io::Result<Vec<u8>> {
        let mut out = Vec::new();
        {
            let mut encoder = png::Encoder::new(&mut out, self.w as u32, self.h as u32);
            encoder.set_color(match self.bands {
                1 => png::ColorType::Grayscale,
                3 => png::ColorType::Rgb,
                _ => png::ColorType::Rgba,
            });
            encoder.set_depth(png::BitDepth::Eight);
            encoder.set_compression(if best {
                png::Compression::High
            } else {
                png::Compression::Fast
            });
            let mut writer = encoder.write_header().map_err(io::Error::other)?;
            writer.write_image_data(&self.data).map_err(io::Error::other)?;
            writer.finish().map_err(io::Error::other)?;
        }
        Ok(out)
    }

    /// `save(path)` of a PNG file.
    pub fn save(&self, path: &std::path::Path, best: bool) -> io::Result<()> {
        std::fs::write(path, self.png(best)?)
    }
}

/// `Image.open()` of a PNG file of 8-bit L, RGB or RGBA.
pub fn decode_png(bytes: &[u8]) -> io::Result<Image> {
    let decoder = png::Decoder::new(io::Cursor::new(bytes));
    let mut reader = decoder.read_info().map_err(io::Error::other)?;
    let size = reader
        .output_buffer_size()
        .ok_or_else(|| io::Error::other("the picture is too large"))?;
    let mut data = vec![0; size];
    let info = reader.next_frame(&mut data).map_err(io::Error::other)?;
    data.truncate(info.buffer_size());
    let bands = match info.color_type {
        png::ColorType::Grayscale => 1,
        png::ColorType::Rgb => 3,
        png::ColorType::Rgba => 4,
        other => return Err(io::Error::other(format!("a PNG file of {other:?}"))),
    };
    Ok(Image {
        w: info.width as usize,
        h: info.height as usize,
        bands,
        data,
    })
}

/// `color` with `alpha` (0 to 1) laid over the RGBA `pixel` (straight alpha), as Pillow composites.
fn over(pixel: &mut [u8], color: [u8; 3], alpha: f64) {
    if alpha <= 0.0 {
        return;
    }
    let da = pixel[3] as f64 / 255.0;
    let a = alpha + da * (1.0 - alpha);
    for b in 0..3 {
        let value = (color[b] as f64 * alpha + pixel[b] as f64 * da * (1.0 - alpha)) / a;
        pixel[b] = to_byte(value);
    }
    pixel[3] = to_byte(a * 255.0);
}

fn sinc(x: f64) -> f64 {
    if x == 0.0 {
        1.0
    } else {
        let x = x * PI;
        x.sin() / x
    }
}

fn lanczos(x: f64) -> f64 {
    if (-3.0..3.0).contains(&x) {
        sinc(x) * sinc(x / 3.0)
    } else {
        0.0
    }
}

fn bicubic(x: f64) -> f64 {
    let a = -0.5;
    let x = x.abs();
    if x < 1.0 {
        ((a + 2.0) * x - (a + 3.0)) * x * x + 1.0
    } else if x < 2.0 {
        (((x - 5.0) * x + 8.0) * x - 4.0) * a
    } else {
        0.0
    }
}

/// The weights of Pillow's resampling (ImagingResample) from `length` pixels to `size` in one direction: for
/// each new pixel, the first old one it takes and the weight of each, under the filter widened by the factor
/// when the picture is made smaller.
fn taps(length: usize, size: usize, filter: Filter) -> Vec<(usize, Vec<f32>)> {
    let (function, support): (fn(f64) -> f64, f64) = match filter {
        Filter::Lanczos => (lanczos, 3.0),
        Filter::Bicubic => (bicubic, 2.0),
    };
    let scale = length as f64 / size.max(1) as f64;
    let filterscale = scale.max(1.0);
    let reach = support * filterscale;
    (0..size)
        .map(|i| {
            let center = (i as f64 + 0.5) * scale;
            let first = ((center - reach + 0.5).floor().max(0.0)) as usize;
            let last = ((center + reach + 0.5).floor() as usize).min(length);
            let weights: Vec<f64> = (first..last)
                .map(|j| function((j as f64 - center + 0.5) / filterscale))
                .collect();
            let total: f64 = weights.iter().sum();
            let total = if total != 0.0 { total } else { 1.0 };
            (first, weights.into_iter().map(|w| (w / total) as f32).collect())
        })
        .collect()
}

/// `filter(ImageFilter.GaussianBlur(sigma))` of an L picture: the edges are taken as going on beyond it.
pub fn gaussian_blur(image: &Image, sigma: f64) -> Image {
    let radius = (sigma * 3.0).ceil() as i64;
    let mut kernel: Vec<f64> = (-radius..=radius)
        .map(|i| (-((i * i) as f64) / (2.0 * sigma * sigma)).exp())
        .collect();
    let total: f64 = kernel.iter().sum();
    for k in &mut kernel {
        *k /= total;
    }
    let (w, h) = (image.w as i64, image.h as i64);
    let source: Vec<f64> = image.data.iter().map(|&v| v as f64).collect();
    let mut across = vec![0.0; source.len()];
    for y in 0..h {
        for x in 0..w {
            let mut sum = 0.0;
            for (k, weight) in kernel.iter().enumerate() {
                let sx = (x + k as i64 - radius).clamp(0, w - 1);
                sum += source[(y * w + sx) as usize] * weight;
            }
            across[(y * w + x) as usize] = sum;
        }
    }
    let mut data = vec![0u8; source.len()];
    for y in 0..h {
        for x in 0..w {
            let mut sum = 0.0;
            for (k, weight) in kernel.iter().enumerate() {
                let sy = (y + k as i64 - radius).clamp(0, h - 1);
                sum += across[(sy * w + x) as usize] * weight;
            }
            data[(y * w + x) as usize] = to_byte(sum);
        }
    }
    Image {
        w: image.w,
        h: image.h,
        bands: 1,
        data,
    }
}

/// Outlines: closed contours of straight lines, in pixels (x to the right, y down).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Path {
    pub contours: Vec<Vec<(f64, f64)>>,
}

/// How far a curve made of straight lines may stray from the curve (px).
const TOLERANCE: f64 = 0.05;

/// How many straight lines make an arc of `angle` (radians) and radius `r` stray at most a fiftieth of a pixel.
fn arc_steps(r: f64, angle: f64) -> usize {
    let tolerance = 0.02;
    if r <= tolerance {
        return 1;
    }
    let step = 2.0 * (1.0 - tolerance / r).acos();
    ((angle / step).ceil() as usize).clamp(1, 2048)
}

impl Path {
    pub fn move_to(&mut self, x: f64, y: f64) {
        self.contours.push(vec![(x, y)]);
    }

    pub fn line_to(&mut self, x: f64, y: f64) {
        match self.contours.last_mut() {
            Some(contour) => contour.push((x, y)),
            None => self.contours.push(vec![(x, y)]),
        }
    }

    fn current(&self) -> (f64, f64) {
        self.contours
            .last()
            .and_then(|c| c.last())
            .copied()
            .unwrap_or((0.0, 0.0))
    }

    /// A quadratic curve to (x, y), made of straight lines.
    pub fn quad_to(&mut self, cx: f64, cy: f64, x: f64, y: f64) {
        let (x0, y0) = self.current();
        let dd = ((x0 - 2.0 * cx + x).powi(2) + (y0 - 2.0 * cy + y).powi(2)).sqrt();
        let n = ((dd / (8.0 * TOLERANCE)).sqrt().ceil() as usize).clamp(1, 100);
        for i in 1..=n {
            let t = i as f64 / n as f64;
            let u = 1.0 - t;
            self.line_to(
                u * u * x0 + 2.0 * u * t * cx + t * t * x,
                u * u * y0 + 2.0 * u * t * cy + t * t * y,
            );
        }
    }

    /// A cubic curve to (x, y), made of straight lines.
    pub fn cubic_to(&mut self, c1: (f64, f64), c2: (f64, f64), x: f64, y: f64) {
        let (x0, y0) = self.current();
        let d1 = ((x0 - 2.0 * c1.0 + c2.0).powi(2) + (y0 - 2.0 * c1.1 + c2.1).powi(2)).sqrt();
        let d2 = ((c1.0 - 2.0 * c2.0 + x).powi(2) + (c1.1 - 2.0 * c2.1 + y).powi(2)).sqrt();
        let n = ((0.75 * d1.max(d2) / TOLERANCE).sqrt().ceil() as usize).clamp(1, 100);
        for i in 1..=n {
            let t = i as f64 / n as f64;
            let u = 1.0 - t;
            let (a, b, c, d) = (u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t);
            self.line_to(
                a * x0 + b * c1.0 + c * c2.0 + d * x,
                a * y0 + b * c1.1 + c * c2.1 + d * y,
            );
        }
    }

    /// All the contours of `other` added.
    pub fn extend(&mut self, other: Path) {
        self.contours.extend(other.contours);
    }

    /// A polygon through `points`.
    pub fn polygon(points: &[(f64, f64)]) -> Path {
        Path {
            contours: vec![points.to_vec()],
        }
    }

    /// The rectangle from (x0, y0) to (x1, y1).
    pub fn rect(x0: f64, y0: f64, x1: f64, y1: f64) -> Path {
        Path::polygon(&[(x0, y0), (x1, y0), (x1, y1), (x0, y1)])
    }

    /// The rectangle from (x0, y0) to (x1, y1) with corners rounded by `radius`.
    pub fn rounded_rect(x0: f64, y0: f64, x1: f64, y1: f64, radius: f64) -> Path {
        let r = radius.min((x1 - x0) / 2.0).min((y1 - y0) / 2.0).max(0.0);
        if r <= 0.0 {
            return Path::rect(x0, y0, x1, y1);
        }
        let n = arc_steps(r, PI / 2.0);
        let mut points = Vec::with_capacity(4 * (n + 1));
        // clockwise on the screen, from the top right corner
        for (cx, cy, start) in [
            (x1 - r, y0 + r, -PI / 2.0),
            (x1 - r, y1 - r, 0.0),
            (x0 + r, y1 - r, PI / 2.0),
            (x0 + r, y0 + r, PI),
        ] {
            for i in 0..=n {
                let angle = start + PI / 2.0 * i as f64 / n as f64;
                points.push((cx + r * angle.cos(), cy + r * angle.sin()));
            }
        }
        Path::polygon(&points)
    }

    /// The ellipse around (cx, cy) with radii rx and ry; `reverse`: the other way round (a hole).
    pub fn ellipse(cx: f64, cy: f64, rx: f64, ry: f64, reverse: bool) -> Path {
        let n = arc_steps(rx.max(ry), 2.0 * PI).max(8);
        // the corners a little further out, so the polygon holds the area of the ellipse
        let step = 2.0 * PI / n as f64;
        let grow = (step / step.sin()).sqrt();
        let (rx, ry) = (rx * grow, ry * grow);
        let points = (0..n)
            .map(|i| {
                let angle = 2.0 * PI * i as f64 / n as f64 * if reverse { -1.0 } else { 1.0 };
                (cx + rx * angle.cos(), cy + ry * angle.sin())
            })
            .collect::<Vec<_>>();
        Path::polygon(&points)
    }

    /// The smallest and largest x and y of its points.
    pub fn bounds(&self) -> Option<(f64, f64, f64, f64)> {
        let mut points = self.contours.iter().flatten();
        let first = points.next()?;
        Some(
            points.fold((first.0, first.1, first.0, first.1), |(x0, y0, x1, y1), p| {
                (x0.min(p.0), y0.min(p.1), x1.max(p.0), y1.max(p.1))
            }),
        )
    }
}

/// How much of each pixel a shape covers (0 to 1), in the part of a picture its outline reaches.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Coverage {
    pub x0: i64,
    pub y0: i64,
    pub w: usize,
    pub h: usize,
    pub data: Vec<f64>,
}

impl Coverage {
    /// The area `path` covers in each pixel of a picture of `width` x `height` (the non-zero rule: a contour
    /// that goes the other way round cuts a hole). Lines are summed as signed areas and the sums added up along
    /// each row, which gives the exact area.
    pub fn of(path: &Path, width: usize, height: usize) -> Coverage {
        let Some((min_x, min_y, max_x, max_y)) = path.bounds() else {
            return Coverage::default();
        };
        let x0 = (min_x.floor() as i64).max(0);
        let y0 = (min_y.floor() as i64).max(0);
        let x1 = (max_x.ceil() as i64).min(width as i64);
        let y1 = (max_y.ceil() as i64).min(height as i64);
        if x1 <= x0 || y1 <= y0 {
            return Coverage::default();
        }
        let (w, h) = ((x1 - x0) as usize, (y1 - y0) as usize);
        // a column more than the area: what lies right of it is drawn there, not on the area's last pixels
        let stride = w + 1;
        let mut cells = vec![0.0f64; stride * h + stride + 4];
        for contour in &path.contours {
            for (i, &p) in contour.iter().enumerate() {
                let q = contour[(i + 1) % contour.len()];
                line(
                    &mut cells,
                    stride,
                    h,
                    (p.0 - x0 as f64, p.1 - y0 as f64),
                    (q.0 - x0 as f64, q.1 - y0 as f64),
                );
            }
        }
        let mut sum = 0.0;
        let mut data = Vec::with_capacity(w * h);
        for (i, cell) in cells[..stride * h].iter().enumerate() {
            sum += cell;
            if i % stride < w {
                data.push(sum.abs().min(1.0));
            }
        }
        Coverage { x0, y0, w, h, data }
    }

    /// As an L picture of `width` x `height`: the covered area times `value`.
    pub fn to_gray(&self, width: usize, height: usize, value: u8) -> Image {
        let mut out = Image::new(width, height, &[0]);
        out.paint(self, [value, value, value, 255]);
        out
    }
}

/// One line of an outline added to the cells of a w x h area (after font-rs): in each row it crosses, its signed
/// coverage goes to the cells it passes, and what lies to the right of it to the next cell.
fn line(cells: &mut [f64], w: usize, h: usize, p0: (f64, f64), p1: (f64, f64)) {
    if (p0.1 - p1.1).abs() <= f64::EPSILON {
        return;
    }
    let (dir, p0, p1) = if p0.1 < p1.1 { (1.0, p0, p1) } else { (-1.0, p1, p0) };
    let dxdy = (p1.0 - p0.0) / (p1.1 - p0.1);
    let mut x = p0.0;
    if p0.1 < 0.0 {
        x -= p0.1 * dxdy;
    }
    let first = p0.1.max(0.0) as usize;
    let last = (p1.1.ceil().max(0.0) as usize).min(h);
    let right = w as f64 - 1e-6;
    for y in first..last {
        let start = y * w;
        let dy = ((y + 1) as f64).min(p1.1) - (y as f64).max(p0.1);
        let x_next = x + dxdy * dy;
        let d = dy * dir;
        // what lies beyond the area is drawn on its edge: the pixels inside are covered the same
        let (xa, xb) = (x.clamp(0.0, right), x_next.clamp(0.0, right));
        let (x0, x1) = if xa < xb { (xa, xb) } else { (xb, xa) };
        let x0_floor = x0.floor();
        let x0i = x0_floor as usize;
        let x1_ceil = x1.ceil();
        let x1i = x1_ceil as usize;
        if x1i <= x0i + 1 {
            let xmf = 0.5 * (xa + xb) - x0_floor;
            cells[start + x0i] += d - d * xmf;
            cells[start + x0i + 1] += d * xmf;
        } else {
            let s = 1.0 / (x1 - x0);
            let x0f = x0 - x0_floor;
            let a0 = 0.5 * s * (1.0 - x0f) * (1.0 - x0f);
            let x1f = x1 - x1_ceil + 1.0;
            let am = 0.5 * s * x1f * x1f;
            cells[start + x0i] += d * a0;
            if x1i == x0i + 2 {
                cells[start + x0i + 1] += d * (1.0 - a0 - am);
            } else {
                let a1 = s * (1.5 - x0f);
                cells[start + x0i + 1] += d * (a1 - a0);
                for xi in x0i + 2..x1i - 1 {
                    cells[start + xi] += d * s;
                }
                let a2 = a1 + (x1i - x0i - 3) as f64 * s;
                cells[start + x1i - 1] += d * (1.0 - a2 - am);
            }
            cells[start + x1i] += d * am;
        }
        x = x_next;
    }
}
