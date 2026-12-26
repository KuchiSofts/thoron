// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! Thoron wordmark (logo + "thoron") for the places Chromium shows a product wordmark, such as the header of
//! chrome://version (ROADMAP B.3), as the Python tool made it. Built from the logo SVG, so it never
//! drifts from it, and rendered with the same headless browser as the icons. `thoron_wordmark.png` (dark text) and
//! `thoron_wordmark_white.png` (white text), 342 x 64 like Chromium's product_logo.png; the same two at 97 x 22 and
//! 194 x 44 for the footer of the payment dialog, like product_logo_name_22.png (ROADMAP P2.45), the first with the
//! logo's small drawing.

use std::path::Path;

use thoron_common::paths::display;
use thoron_common::python::{is_space, is_word, open_error, repr, write_text};

use crate::browser::{png_file_size, scratch, screenshot};

pub const WIDTH: i64 = 342;
pub const HEIGHT: i64 = 64;
/// Up to this height the logo is its small drawing, whose white band stays wide enough (branding/thoron/README.md).
pub const SMALL_HEIGHT: i64 = 32;
/// The wordmarks: file name, text colour, and width and height.
pub const VARIANTS: [(&str, &str, (i64, i64)); 6] = [
    ("thoron_wordmark.png", "#202124", (WIDTH, HEIGHT)),
    ("thoron_wordmark_white.png", "#ffffff", (WIDTH, HEIGHT)),
    ("thoron_wordmark_22.png", "#202124", (97, 22)),
    ("thoron_wordmark_22_white.png", "#ffffff", (97, 22)),
    ("thoron_wordmark_44.png", "#202124", (194, 44)),
    ("thoron_wordmark_44_white.png", "#ffffff", (194, 44)),
];

/// What stands inside the logo's outer `<svg ...>` element, as `<svg\b[^>]*>(.*)</svg>\s*$` finds it: from the
/// first `<svg` tag to the last `</svg>`, which only white space may follow.
pub fn svg_inner(logo_svg: &str) -> Option<&str> {
    let trimmed = logo_svg.trim_end_matches(is_space);
    let end = trimmed.strip_suffix("</svg>")?.len();
    let mut from = 0;
    while let Some(found) = logo_svg[from..].find("<svg") {
        let at = from + found + 4;
        from = at;
        if logo_svg[at..].chars().next().is_some_and(is_word) {
            continue;
        }
        let close = logo_svg[at..].find('>')? + at;
        return (close < end).then(|| &logo_svg[close + 1..end]);
    }
    None
}

/// The logo's drawing, from a logo SVG with the viewBox `0 0 512 512`.
pub fn logo_inner(logo_svg: &str) -> Result<&str, String> {
    if !logo_svg.contains("viewBox=\"0 0 512 512\"") {
        return Err("ValueError: the logo SVG must have viewBox 0 0 512 512".to_string());
    }
    svg_inner(logo_svg).ok_or_else(|| "ValueError: not an SVG document".to_string())
}

/// Whether `colour` is `#rrggbb` (as Python's `$` matches, a last "\n" may follow).
fn is_colour(colour: &str) -> bool {
    let bare = colour.strip_suffix('\n').unwrap_or(colour);
    bare.len() == 7 && bare.starts_with('#') && bare[1..].bytes().all(|b| b.is_ascii_hexdigit())
}

/// The wordmark at `width` x `height`: the logo and "thoron" beside it in `colour`, drawn 64 units high from the
/// left edge, so another shape only has more or less free room on the right.
pub fn wordmark_svg(logo_svg: &str, colour: &str, (width, height): (i64, i64)) -> Result<String, String> {
    if !is_colour(colour) {
        return Err(format!("ValueError: colour must be #rrggbb, got {}", repr(colour)));
    }
    let inner = logo_inner(logo_svg)?;
    let units = (width * HEIGHT) as f64 / height as f64;
    Ok(format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{width}\" height=\"{height}\" viewBox=\"0 0 {units} \
         {HEIGHT}\">\n  <svg x=\"2\" y=\"2\" width=\"60\" height=\"60\" viewBox=\"0 0 512 512\">{inner}</svg>\n  <text \
         x=\"76\" y=\"47\" font-family=\"Segoe UI, Roboto, Arial, sans-serif\" font-size=\"44\" \
         fill=\"{colour}\">thoron</text>\n</svg>\n"
    ))
}

/// `svg_text` rendered at `width` x `height` into `out_png`.
pub fn render(svg_text: &str, out_png: &Path, browser: &Path, width: i64, height: i64) -> Result<(), String> {
    let tmp = scratch("thoron-wordmark-")?;
    let svg = tmp.path().join("w.svg");
    write_text(&svg, svg_text).map_err(|e| open_error(&e, &display(&svg)).to_string())?;
    screenshot(&tmp, &svg, (width, height), out_png, browser, "page.html")?;
    drop(tmp);
    let (w, h) = png_file_size(out_png)?;
    if (i64::from(w), i64::from(h)) != (width, height) {
        let name = out_png
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        return Err(format!("RuntimeError: {name} is not {width}x{height}"));
    }
    Ok(())
}
