// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! Thoron's GitHub social preview and release banner (ROADMAP B.4), as tools/branding/social.py made them: built
//! from the logo SVG so they never drift from it, and rendered with the same headless browser as the icons and the
//! wordmark. `thoron-social-preview.png` (1280 x 640, what GitHub shows when the repository is linked; its own text
//! keeps 80 px from every edge, as GitHub asks) and `thoron-release-banner.png` (1280 x 320, the top of the release
//! notes), each with the SVG it was made from.

use crate::wordmark::logo_inner;

pub const SOCIAL: (i64, i64) = (1280, 640);
pub const BANNER: (i64, i64) = (1280, 320);
pub const MARGIN: i64 = 80;
pub const NAME: &str = "Thoron";
/// The README's own line, in two.
pub const TAGLINE: [&str; 2] = [
    "A fast, secure and private browser",
    "for Windows, based on Thorium and Chromium",
];
pub const FONT: &str = "Segoe UI, Roboto, Arial, sans-serif";

/// Deep violet, from the logo's darkest blade to near black, with the logo's light violet as a soft glow.
fn background(width: i64, height: i64) -> String {
    format!(
        "  <defs>\n    <linearGradient id=\"bg\" x1=\"0\" y1=\"0\" x2=\"1\" y2=\"1\">\n      <stop offset=\"0\" \
         stop-color=\"#2B1258\"/>\n      <stop offset=\"1\" stop-color=\"#120726\"/>\n    </linearGradient>\n    \
         <radialGradient id=\"glow\" cx=\"0.26\" cy=\"0.5\" r=\"0.45\">\n      <stop offset=\"0\" \
         stop-color=\"#894EEF\" stop-opacity=\"0.35\"/>\n      <stop offset=\"1\" stop-color=\"#894EEF\" \
         stop-opacity=\"0\"/>\n    </radialGradient>\n  </defs>\n  <rect width=\"{width}\" height=\"{height}\" \
         fill=\"url(#bg)\"/>\n  <rect width=\"{width}\" height=\"{height}\" fill=\"url(#glow)\"/>\n"
    )
}

/// One image: the logo at `logo` px, the name and the tagline beside it.
fn layout(
    logo_svg: &str,
    (width, height): (i64, i64),
    logo: i64,
    gap: i64,
    text: [(i64, i64, i64); 3],
) -> Result<String, String> {
    let inner = logo_inner(logo_svg)?;
    let x0 = MARGIN + logo + gap;
    let [(name_y, name_size, _), (line_y, line_size, indent), (second_y, _, _)] = text;
    Ok(format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{width}\" height=\"{height}\" viewBox=\"0 0 {width} \
         {height}\">\n{}  <svg x=\"{MARGIN}\" y=\"{}\" width=\"{logo}\" height=\"{logo}\" viewBox=\"0 0 512 \
         512\">{inner}</svg>\n  <text x=\"{x0}\" y=\"{name_y}\" font-family=\"{FONT}\" font-size=\"{name_size}\" \
         font-weight=\"600\" fill=\"#FFFFFF\">{NAME}</text>\n  <text x=\"{}\" y=\"{line_y}\" font-family=\"{FONT}\" \
         font-size=\"{line_size}\" fill=\"#D9CCFF\">{}</text>\n  <text x=\"{}\" y=\"{second_y}\" \
         font-family=\"{FONT}\" font-size=\"{line_size}\" fill=\"#D9CCFF\">{}</text>\n</svg>\n",
        background(width, height),
        (height - logo).div_euclid(2),
        x0 + indent,
        TAGLINE[0],
        x0 + indent,
        TAGLINE[1],
    ))
}

/// The social preview, 1280 x 640.
pub fn social_svg(logo_svg: &str) -> Result<String, String> {
    layout(logo_svg, SOCIAL, 320, 72, [(300, 132, 0), (372, 34, 4), (418, 34, 4)])
}

/// The release banner, 1280 x 320.
pub fn banner_svg(logo_svg: &str) -> Result<String, String> {
    layout(logo_svg, BANNER, 192, 56, [(150, 96, 0), (202, 28, 3), (240, 28, 3)])
}
