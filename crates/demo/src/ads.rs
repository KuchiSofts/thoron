// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The ads of the demo news page: what the ad hosts answer when Thoron adblock lets them through.
//!
//! Every product, offer and name is made up. The pictures are drawn here at twice their size, so they stay sharp
//! in a recording made at a device scale of 2.
//!
//! Not byte for byte the Python's: Pillow drew them with FreeType, which this program does not have. The
//! pictures have the same size, colours, text and layout and differ only at the edges of letters and shapes
//! (about 2% of the pixels, compared side by side on 2026-12-03), so their PNG files differ.

use std::io;

use crate::raster::{Coverage, Image, Path};
use crate::text::{self, Font};

/// Every ad and its size in CSS pixels.
pub const SIZES: [(&str, (u32, u32)); 5] = [
    ("728x90", (728, 90)),
    ("300x250", (300, 250)),
    ("640x120", (640, 120)),
    ("sticky", (1000, 64)),
    ("overlay", (420, 300)),
];

/// A 1x1 GIF, what tracking pixels answer.
pub const PIXEL: &[u8] = b"GIF89a\x01\x00\x01\x00\x80\x00\x00\x00\x00\x00\xff\xff\xff!\xf9\x04\x01\x00\x00\x00\x00,\
    \x00\x00\x00\x00\x01\x00\x01\x00\x00\x02\x02D\x01\x00;";

/// The size of an ad, when `kind` is one (`kind in SIZES`).
pub fn size(kind: &str) -> Option<(u32, u32)> {
    SIZES.iter().find(|(name, _)| *name == kind).map(|(_, size)| *size)
}

const WHITE: [u8; 4] = [255, 255, 255, 255];

fn rgb(r: u8, g: u8, b: u8) -> [u8; 4] {
    [r, g, b, 255]
}

fn font(size: u32, bold: bool) -> Option<Font> {
    Font::new(size, bold)
}

/// `_gradient(size, left, right)`: from one colour on the left to the other on the right.
fn gradient(w: usize, h: usize, left: [u8; 3], right: [u8; 3]) -> Image {
    let span = w.saturating_sub(1).max(1) as f64;
    let row: Vec<u8> = (0..w)
        .flat_map(|x| {
            (0..3).map(move |b| (left[b] as f64 + (right[b] as f64 - left[b] as f64) * x as f64 / span) as i64 as u8)
        })
        .collect();
    let mut data = Vec::with_capacity(w * h * 3);
    for _ in 0..h {
        data.extend_from_slice(&row);
    }
    Image { w, h, bands: 3, data }
}

/// A box as Pillow's ImageDraw takes one: its last row and column are filled too.
fn shape_box(b: (f64, f64, f64, f64)) -> (f64, f64, f64, f64) {
    (b.0, b.1, b.2 + 1.0, b.3 + 1.0)
}

fn rounded(img: &mut Image, b: (f64, f64, f64, f64), radius: f64, fill: [u8; 4]) {
    let (x0, y0, x1, y1) = shape_box(b);
    let coverage = Coverage::of(&Path::rounded_rect(x0, y0, x1, y1, radius), img.w, img.h);
    img.blend(&coverage, fill);
}

fn ellipse(img: &mut Image, b: (f64, f64, f64, f64), fill: [u8; 4]) {
    let (x0, y0, x1, y1) = shape_box(b);
    let path = Path::ellipse(
        (x0 + x1) / 2.0,
        (y0 + y1) / 2.0,
        (x1 - x0) / 2.0,
        (y1 - y0) / 2.0,
        false,
    );
    img.blend(&Coverage::of(&path, img.w, img.h), fill);
}

fn rectangle(img: &mut Image, b: (f64, f64, f64, f64), fill: [u8; 4]) {
    let (x0, y0, x1, y1) = shape_box(b);
    img.blend(&Coverage::of(&Path::rect(x0, y0, x1, y1), img.w, img.h), fill);
}

/// `_button(draw, box, text, fill, ink, scale)`: a rounded button with its text in the middle.
fn button(img: &mut Image, b: (f64, f64, f64, f64), label: &str, fill: [u8; 4], ink: [u8; 4], scale: f64) {
    rounded(img, b, (8.0 * scale).trunc(), fill);
    let font = font((15.0 * scale) as u32, true);
    let (l, t, r, bottom) = text::bbox(label, font);
    let x = (b.0 + b.2 - (r - l) as f64) / 2.0 - l as f64;
    let y = (b.1 + b.3 - (bottom - t) as f64) / 2.0 - t as f64;
    text::draw(img, (x, y), label, font, ink);
}

/// `_tag(draw, scale)`: the small "Ad" mark in the top left corner.
fn tag(img: &mut Image, scale: f64) {
    rounded(
        img,
        (6.0 * scale, 6.0 * scale, 30.0 * scale, 22.0 * scale),
        (3.0 * scale).trunc(),
        [0, 0, 0, 140],
    );
    text::draw(
        img,
        (10.0 * scale, 6.5 * scale),
        "Ad",
        font((11.0 * scale) as u32, true),
        WHITE,
    );
}

/// `creative(kind, scale)`: one ad picture as PNG bytes; an error for a kind that is not an ad.
pub fn creative(kind: &str, scale: u32) -> io::Result<Vec<u8>> {
    let (w, h) = size(kind).ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, kind.to_string()))?;
    let (w, h) = ((w * scale) as usize, (h * scale) as usize);
    let s = scale as f64;
    let at = |x: f64, y: f64| (x * s, y * s);
    let bx = |x0: f64, y0: f64, x1: f64, y1: f64| (x0 * s, y0 * s, x1 * s, y1 * s);
    let size_of = |v: f64| (v * s) as u32;
    let mut img;
    match kind {
        "728x90" => {
            img = gradient(w, h, [255, 94, 58], [255, 42, 104]);
            text::draw(
                &mut img,
                at(48.0, 14.0),
                "SUMMER MEGA SALE",
                font(size_of(30.0), true),
                WHITE,
            );
            text::draw(
                &mut img,
                at(48.0, 52.0),
                "Up to 70% off everything. Today only.",
                font(size_of(16.0), false),
                WHITE,
            );
            button(
                &mut img,
                bx(560.0, 24.0, 690.0, 66.0),
                "Shop now",
                WHITE,
                rgb(220, 38, 38),
                s,
            );
        }
        "300x250" => {
            img = gradient(w, h, [79, 70, 229], [147, 51, 234]);
            ellipse(&mut img, bx(182.0, 26.0, 282.0, 126.0), [255, 255, 255, 60]);
            ellipse(&mut img, bx(204.0, 48.0, 260.0, 104.0), [255, 255, 255, 120]);
            text::draw(&mut img, at(22.0, 40.0), "Nova X1", font(size_of(30.0), true), WHITE);
            text::draw(
                &mut img,
                at(22.0, 82.0),
                "Wireless sound.",
                font(size_of(16.0), false),
                WHITE,
            );
            text::draw(
                &mut img,
                at(22.0, 142.0),
                "$19.99",
                font(size_of(34.0), true),
                rgb(253, 224, 71),
            );
            button(
                &mut img,
                bx(22.0, 196.0, 172.0, 232.0),
                "Buy now",
                WHITE,
                rgb(79, 70, 229),
                s,
            );
        }
        "640x120" => {
            img = gradient(w, h, [250, 204, 21], [251, 146, 60]);
            let ink = rgb(28, 25, 23);
            text::draw(
                &mut img,
                at(28.0, 22.0),
                "Is your PC running slow?",
                font(size_of(26.0), true),
                ink,
            );
            text::draw(
                &mut img,
                at(28.0, 66.0),
                "Speed it up in one click. Free scan!",
                font(size_of(16.0), false),
                ink,
            );
            button(
                &mut img,
                bx(470.0, 38.0, 612.0, 82.0),
                "Scan now",
                rgb(220, 38, 38),
                WHITE,
                s,
            );
        }
        "sticky" => {
            img = gradient(w, h, [17, 24, 39], [55, 65, 81]);
            text::draw(
                &mut img,
                at(70.0, 18.0),
                "Flash deal: smart watch for $9. Ends in 09:58",
                font(size_of(20.0), true),
                WHITE,
            );
            button(
                &mut img,
                bx(760.0, 13.0, 900.0, 51.0),
                "Get it now",
                rgb(34, 197, 94),
                WHITE,
                s,
            );
        }
        _ => {
            // overlay
            img = Image::new(w, h, &[255, 255, 255]);
            rectangle(&mut img, (0.0, 0.0, w as f64, 96.0 * s), rgb(236, 72, 153));
            text::draw(
                &mut img,
                at(32.0, 26.0),
                "Congratulations!",
                font(size_of(30.0), true),
                WHITE,
            );
            let ink = rgb(31, 41, 55);
            text::draw(
                &mut img,
                at(32.0, 120.0),
                "You have been selected",
                font(size_of(20.0), true),
                ink,
            );
            text::draw(
                &mut img,
                at(32.0, 150.0),
                "for a free gift card.",
                font(size_of(20.0), true),
                ink,
            );
            button(
                &mut img,
                bx(32.0, 214.0, 388.0, 262.0),
                "Claim my gift",
                rgb(236, 72, 153),
                WHITE,
                s,
            );
        }
    }
    if kind != "overlay" {
        tag(&mut img, s);
    }
    img.png(true)
}

/// `frame_page(kind)`: the page an ad frame shows: its picture, filling the frame.
pub fn frame_page(kind: &str) -> String {
    format!(
        "<!doctype html><html><body style='margin:0'><img src='/creative/{kind}.png' \
         style='width:100%;height:100%;display:block;object-fit:cover'></body></html>"
    )
}

/// The script of the sticky ad at the bottom of the page.
pub const STICKY_JS: &str = "
(() => {
  const bar = document.createElement('div');
  bar.style.cssText = 'position:fixed;left:0;right:0;bottom:0;height:64px;z-index:9;box-shadow:0 -4px 16px #0004;' +
      'background:#111827 url(https://static.criteo.com/creative/sticky.png) center/auto 64px no-repeat';
  document.body.append(bar);
})();
";

/// The script of the ad that covers the page a moment after it loads.
pub const OVERLAY_JS: &str = "
setTimeout(() => {
  const dim = document.createElement('div');
  dim.style.cssText = 'position:fixed;inset:0;background:#0009;z-index:10;display:grid;place-items:center';
  const box = document.createElement('img');
  box.src = 'https://acdn.adnxs.com/creative/overlay.png';
  box.style.cssText = 'width:420px;height:300px;border-radius:14px;box-shadow:0 20px 60px #0007';
  dim.append(box);
  document.body.append(dim);
}, 600);
";
