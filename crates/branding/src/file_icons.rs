// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! `thoron-branding file-icons`: Thoron's icons for the files it opens (ROADMAP B.5). Each is a page with a folded
//! corner, the logo on it and a band in the type's own colour with the type's name, so a type is told apart by its
//! colour at 16 px and by its name from 48 px. Up to 32 px the drawing has no name, which would only blur, and a
//! larger logo from the small drawing. Built from the logo SVGs, so they never drift from them, and rendered with
//! the same headless browser as the other images; each type gets its SVGs, its PNG sizes and a Windows .ico.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use thoron_common::paths::display;
use thoron_common::python::{open_error, write_text_newline};

use crate::browser::mkdir_parents;
use crate::ico::{pack_ico, ICO_SIZES};
use crate::icons::{Render, SMALL_SIZES};
use crate::wordmark::logo_inner;

/// The file types Thoron registers, as the Windows installer groups them: the name of the files made for it, the
/// name on its icon, the band's colour, and its extensions.
pub const TYPES: [(&str, &str, &str, &[&str]); 7] = [
    ("html", "HTML", "#E8590C", &[".htm", ".html"]),
    ("shtml", "SHTML", "#A16207", &[".shtml"]),
    ("xhtml", "XHTML", "#7E22CE", &[".xht", ".xhtml"]),
    ("mhtml", "MHTML", "#0E7490", &[".mhtml"]),
    ("svg", "SVG", "#15803D", &[".svg"]),
    ("webp", "WEBP", "#BE185D", &[".webp"]),
    ("pdf", "PDF", "#DC2626", &[".pdf"]),
];

/// The page: from x 72 to 440 and y 16 to 496 of 512, its top right corner folded 112 down and in.
const PAGE: &str = "M 100 16 H 328 L 440 128 V 468 A 28 28 0 0 1 412 496 H 100 A 28 28 0 0 1 72 468 V 44 \
                    A 28 28 0 0 1 100 16 Z";
const FOLD: &str = "M 328 16 V 108 A 20 20 0 0 0 348 128 H 440 Z";

/// One file icon: `logo_svg` on a page with a band of `colour`; with `label`, the band carries it (the large
/// drawing), without, the band is taller and the logo larger (the small one).
pub fn file_icon_svg(logo_svg: &str, label: Option<&str>, colour: &str) -> Result<String, String> {
    let bare = colour.strip_suffix('\n').unwrap_or(colour);
    if !(bare.len() == 7 && bare.starts_with('#') && bare[1..].bytes().all(|b| b.is_ascii_hexdigit())) {
        return Err(format!("ValueError: colour must be #rrggbb, got {colour:?}"));
    }
    if let Some(text) = label {
        if text.is_empty() || !text.bytes().all(|b| b.is_ascii_uppercase()) {
            return Err(format!("ValueError: a label is A to Z only, got {text:?}"));
        }
    }
    let inner = logo_inner(logo_svg)?;
    // the outline is thicker in the small drawing, so it stays near a pixel wide at 16 px
    let (stroke, logo, band) = match label {
        Some(_) => (10, (156, 92, 200), (322, 132)),
        None => (22, (116, 72, 280), (360, 136)),
    };
    let (x, y, size) = logo;
    let (band_y, band_height) = band;
    let text = label.map_or(String::new(), |t| {
        format!(
            "\n  <text x=\"256\" y=\"{}\" text-anchor=\"middle\" font-family=\"Segoe UI, Roboto, Arial, sans-serif\" \
             font-size=\"{}\" font-weight=\"700\" fill=\"#FFFFFF\">{t}</text>",
            band_y + 96,
            if t.len() > 4 { 84 } else { 100 }
        )
    });
    Ok(format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 512 512\" width=\"512\" height=\"512\">\n  \
         <!-- Thoron file icon, made by thoron-branding file-icons from the logo. (c) 2026 KuchiSofts, CC BY 4.0 -->\n  \
         <defs>\n    <clipPath id=\"page\"><path d=\"{PAGE}\"/></clipPath>\n  </defs>\n  \
         <path d=\"{PAGE}\" fill=\"#FFFFFF\"/>\n  \
         <rect x=\"72\" y=\"{band_y}\" width=\"368\" height=\"{band_height}\" fill=\"{bare}\" clip-path=\"url(#page)\"/>\n  \
         <path d=\"{PAGE}\" fill=\"none\" stroke=\"#8A90A6\" stroke-width=\"{stroke}\" stroke-linejoin=\"round\"/>\n  \
         <path d=\"{FOLD}\" fill=\"#DDE1EC\" stroke=\"#8A90A6\" stroke-width=\"{stroke}\" stroke-linejoin=\"round\"/>\n  \
         <svg x=\"{x}\" y=\"{y}\" width=\"{size}\" height=\"{size}\" viewBox=\"0 0 512 512\">{inner}</svg>{text}\n</svg>\n"
    ))
}

/// Every type's SVGs (`<name>.svg`, `<name>-small.svg`), PNG sizes (`png/<name>_<size>.png`) and .ico
/// (`<name>.ico`) in `out`, from `logo_svg` and `small_svg`, rendered with `render`. Returns the files written.
pub fn export_with(
    logo_svg: &str,
    small_svg: &str,
    out: &Path,
    browser: &Path,
    render: Render,
) -> Result<Vec<PathBuf>, String> {
    let png_dir = out.join("png");
    mkdir_parents(&png_dir)?;
    let mut written = Vec::new();
    let write = |path: &Path, text: &str| {
        write_text_newline(path, text, "\n").map_err(|e| open_error(&e, &display(path)).to_string())
    };
    for (name, label, colour, _) in TYPES {
        let large = out.join(format!("{name}.svg"));
        let small = out.join(format!("{name}-small.svg"));
        write(&large, &file_icon_svg(logo_svg, Some(label), colour)?)?;
        write(&small, &file_icon_svg(small_svg, None, colour)?)?;
        written.extend([large.clone(), small.clone()]);
        let mut pngs = BTreeMap::new();
        for size in ICO_SIZES {
            let target = png_dir.join(format!("{name}_{size}.png"));
            let drawing = if SMALL_SIZES.contains(&i64::from(size)) {
                &small
            } else {
                &large
            };
            render(drawing, i64::from(size), &target, browser)?;
            pngs.insert(
                size,
                fs::read(&target).map_err(|e| open_error(&e, &display(&target)).to_string())?,
            );
            written.push(target);
        }
        let ico = out.join(format!("{name}.ico"));
        fs::write(&ico, pack_ico(&pngs)?).map_err(|e| open_error(&e, &display(&ico)).to_string())?;
        written.push(ico);
    }
    Ok(written)
}
