// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! Text on the made-up ads, as Pillow's `ImageFont.truetype` and `ImageDraw.text` put it: Windows' Segoe UI (or
//! Arial when it is missing), the text's top at the font's ascender line, `textbbox` for centring it. The glyphs'
//! outlines are read from the font file and filled with smooth edges.

use std::sync::OnceLock;

use skrifa::instance::{LocationRef, Size};
use skrifa::outline::OutlinePen;
use skrifa::{FontRef, GlyphId, MetadataProvider};

use crate::raster::{Coverage, Image, Path};

/// Where Windows keeps its fonts (`FONTS`).
pub const FONTS: &str = "C:/Windows/Fonts";

/// The font files looked for, bold or not, in order: Windows' own first, then those of a Linux system (where
/// the Python used Pillow's built-in font).
fn candidates(bold: bool) -> Vec<String> {
    let (windows, linux): (&[&str], &str) = if bold {
        (&["segoeuib.ttf", "arialbd.ttf"], "DejaVuSans-Bold.ttf")
    } else {
        (&["segoeui.ttf", "arial.ttf"], "DejaVuSans.ttf")
    };
    let mut names: Vec<String> = windows.iter().map(|name| format!("{FONTS}/{name}")).collect();
    names.push(format!("/usr/share/fonts/truetype/dejavu/{linux}"));
    names
}

fn load(bold: bool) -> Option<Vec<u8>> {
    candidates(bold)
        .into_iter()
        .filter_map(|name| std::fs::read(name).ok())
        .find(|data| FontRef::new(data).is_ok())
}

fn file(bold: bool) -> Option<&'static [u8]> {
    static BOLD: OnceLock<Option<Vec<u8>>> = OnceLock::new();
    static REGULAR: OnceLock<Option<Vec<u8>>> = OnceLock::new();
    let cell = if bold { &BOLD } else { &REGULAR };
    cell.get_or_init(|| load(bold)).as_deref()
}

/// A font at a size in pixels (`_font(size, bold)`).
#[derive(Clone, Copy)]
pub struct Font {
    data: &'static [u8],
    size: f32,
}

/// The glyphs of a text: each with where its origin is from the start (whole pixels, as hinting rounds the
/// advances), and the advance of the whole text.
struct Laid {
    glyphs: Vec<(GlyphId, f64)>,
    advance: f64,
}

/// Collects a glyph's outline into a [`Path`], at an origin, with y turned downward.
struct Pen<'a> {
    path: &'a mut Path,
    x: f64,
    y: f64,
}

impl OutlinePen for Pen<'_> {
    fn move_to(&mut self, x: f32, y: f32) {
        self.path.move_to(self.x + x as f64, self.y - y as f64);
    }

    fn line_to(&mut self, x: f32, y: f32) {
        self.path.line_to(self.x + x as f64, self.y - y as f64);
    }

    fn quad_to(&mut self, cx0: f32, cy0: f32, x: f32, y: f32) {
        self.path.quad_to(
            self.x + cx0 as f64,
            self.y - cy0 as f64,
            self.x + x as f64,
            self.y - y as f64,
        );
    }

    fn curve_to(&mut self, cx0: f32, cy0: f32, cx1: f32, cy1: f32, x: f32, y: f32) {
        self.path.cubic_to(
            (self.x + cx0 as f64, self.y - cy0 as f64),
            (self.x + cx1 as f64, self.y - cy1 as f64),
            self.x + x as f64,
            self.y - y as f64,
        );
    }

    fn close(&mut self) {}
}

impl Font {
    /// `_font(size, bold)`: Segoe UI (bold or not), else Arial; None when the system has neither (nor DejaVu).
    pub fn new(size: u32, bold: bool) -> Option<Font> {
        file(bold).map(|data| Font {
            data,
            size: size as f32,
        })
    }

    fn face(&self) -> Option<FontRef<'static>> {
        FontRef::new(self.data).ok()
    }

    /// The ascender in whole pixels, as FreeType rounds it up: where the baseline is below a text's top.
    pub fn ascent(&self) -> f64 {
        self.face()
            .map(|face| face.metrics(Size::new(self.size), LocationRef::default()).ascent as f64)
            .unwrap_or(0.0)
            .ceil()
    }

    fn lay_out(&self, text: &str) -> Laid {
        let Some(face) = self.face() else {
            return Laid {
                glyphs: Vec::new(),
                advance: 0.0,
            };
        };
        let charmap = face.charmap();
        let metrics = face.glyph_metrics(Size::new(self.size), LocationRef::default());
        let mut pen = 0.0;
        let mut glyphs = Vec::new();
        for c in text.chars() {
            let glyph = charmap.map(c).unwrap_or(GlyphId::NOTDEF);
            glyphs.push((glyph, pen));
            pen += metrics.advance_width(glyph).unwrap_or(0.0).round() as f64;
        }
        Laid { glyphs, advance: pen }
    }

    /// The outline of one glyph with its origin at (x, y).
    fn glyph(&self, face: &FontRef<'static>, glyph: GlyphId, x: f64, y: f64) -> Path {
        let mut path = Path::default();
        if let Some(outline) = face.outline_glyphs().get(glyph) {
            let mut pen = Pen { path: &mut path, x, y };
            let _ = outline.draw(Size::new(self.size), &mut pen);
        }
        path
    }

    /// `draw.textbbox((0, 0), text, font=font)`: (left, top, right, bottom) of the text drawn at (0, 0), whole
    /// pixels; the box always holds the baseline at the start and the advance at the end.
    pub fn bbox(&self, text: &str) -> (i64, i64, i64, i64) {
        let laid = self.lay_out(text);
        let (mut x_min, mut x_max, mut y_min, mut y_max) = (0i64, laid.advance.round() as i64, 0i64, 0i64);
        if let Some(face) = self.face() {
            for (glyph, pen) in &laid.glyphs {
                if let Some((left, top, right, bottom)) = self.glyph(&face, *glyph, *pen, 0.0).bounds() {
                    x_min = x_min.min(left.floor() as i64);
                    x_max = x_max.max(right.ceil() as i64);
                    // y goes down: the glyph's top is -top above the baseline
                    y_max = y_max.max((-top).ceil() as i64);
                    y_min = y_min.min((-bottom).floor() as i64);
                }
            }
        }
        let ascent = self.ascent() as i64;
        (x_min, ascent - y_max, x_max, ascent - y_min)
    }

    /// The outlines of `text` with its top left (the start of the ascender line) at (x, y).
    pub fn outline(&self, x: f64, y: f64, text: &str) -> Path {
        let mut path = Path::default();
        if let Some(face) = self.face() {
            let baseline = y + self.ascent();
            for (glyph, pen) in self.lay_out(text).glyphs {
                path.extend(self.glyph(&face, glyph, x + pen, baseline));
            }
        }
        path
    }
}

/// `draw.text((x, y), text, font=font, fill=color)` on a picture drawn in RGBA mode; nothing when there is no
/// font.
pub fn draw(image: &mut Image, at: (f64, f64), text: &str, font: Option<Font>, color: [u8; 4]) {
    if let Some(font) = font {
        let coverage = Coverage::of(&font.outline(at.0, at.1, text), image.w, image.h);
        image.blend(&coverage, color);
    }
}

/// `draw.textbbox((0, 0), text, font=font)`; all 0 when there is no font.
pub fn bbox(text: &str, font: Option<Font>) -> (i64, i64, i64, i64) {
    font.map_or((0, 0, 0, 0), |font| font.bbox(text))
}
