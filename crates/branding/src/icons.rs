// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! Render the Thoron SVG logo to PNG sizes and a multi-size Windows .ico (tools/branding/export_icons.py).
//!
//! Rasterising uses a headless Chromium-family browser (Edge on Windows 11, or Chromium/Thoron on Linux) with a
//! throwaway profile, so no real browser profile is touched. With `--small-svg` the sizes up to 32 px come from that
//! drawing instead: the same mark with a wider white band, which stays more than a pixel wide at 16 px where the
//! full drawing's blurs.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use thoron_common::paths::display;
use thoron_common::paths::resolve;
use thoron_common::pyargs::{Nargs, Opt};
use thoron_common::python::strip;

use crate::browser::{png_file_size, scratch, screenshot};
use crate::ico::{pack_ico, ICO_SIZES};

pub const PNG_SIZES: [i64; 8] = [16, 24, 32, 48, 64, 128, 256, 512];
/// Drawn from the small drawing when there is one.
pub const SMALL_SIZES: [i64; 3] = [16, 24, 32];
/// The options of `thoron-branding export-icons`.
pub const SPECS: [Opt; 5] = [
    Opt::value("--svg"),
    Opt::value("--out"),
    Opt::value("--browser"),
    Opt::value("--small-svg"),
    Opt::value("--sizes").nargs(Nargs::OneOrMore),
];

/// Python's `int(text)`: white space around, a sign, digits with single `_` between them.
fn python_int(text: &str) -> Option<i64> {
    let bare = strip(text);
    let digits = bare.strip_prefix(['+', '-']).unwrap_or(bare);
    let good = !digits.is_empty()
        && !digits.starts_with('_')
        && !digits.ends_with('_')
        && !digits.contains("__")
        && digits.chars().all(|c| c.is_ascii_digit() || c == '_');
    good.then(|| bare.replace('_', "").parse().ok()).flatten()
}

/// The sizes given to `--sizes`, read as argparse's `type=int` reads them.
pub fn parse_sizes(given: &[String]) -> Result<Vec<i64>, String> {
    given
        .iter()
        .map(|text| python_int(text).ok_or_else(|| format!("argument --sizes: invalid int value: '{text}'")))
        .collect()
}

/// The drawing rendered at `size` x `size` into `out_png`.
pub fn render_svg(svg: &Path, size: i64, out_png: &Path, browser: &Path) -> Result<(), String> {
    let tmp = scratch("thoron-icon-")?;
    screenshot(&tmp, &resolve(svg), (size, size), out_png, browser, "icon.html")?;
    drop(tmp);
    let (width, height) = png_file_size(out_png)?;
    if (i64::from(width), i64::from(height)) != (size, size) {
        let name = out_png
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        return Err(format!(
            "rendered {name} is ({width}, {height}), expected ({size}, {size})"
        ));
    }
    Ok(())
}

/// How one size is rendered: the drawing, the size, the PNG to write and the browser.
pub type Render<'a> = &'a mut dyn FnMut(&Path, i64, &Path, &Path) -> Result<(), String>;
/// How the .ico is packed from the PNGs, by size.
pub type Pack<'a> = &'a dyn Fn(&BTreeMap<u32, Vec<u8>>) -> Result<Vec<u8>, String>;

/// What tests change: how a size is rendered and how the .ico is packed.
pub struct Hooks<'a> {
    pub render: Render<'a>,
    pub pack: Pack<'a>,
}

/// Render the standard PNG set and the .ico, or only `sizes` (the .ico is then left as it is). The SMALL_SIZES
/// come from `small_svg` when it is given. Returns the files written.
pub fn export_all(
    svg: &Path,
    out_dir: &Path,
    browser: &Path,
    sizes: Option<&[i64]>,
    small_svg: Option<&Path>,
) -> Result<Vec<PathBuf>, String> {
    let mut render = render_svg;
    export_all_with(
        svg,
        out_dir,
        browser,
        sizes,
        small_svg,
        Hooks {
            render: &mut render,
            pack: &pack_ico,
        },
    )
}

/// `export_all` with the rendering and packing of `hooks`.
pub fn export_all_with(
    svg: &Path,
    out_dir: &Path,
    browser: &Path,
    sizes: Option<&[i64]>,
    small_svg: Option<&Path>,
    hooks: Hooks,
) -> Result<Vec<PathBuf>, String> {
    let png_dir = out_dir.join("png");
    fs::create_dir_all(&png_dir).map_err(|e| format!("{}: {e}", display(&png_dir)))?;
    let some = sizes.filter(|s| !s.is_empty());
    let mut written = Vec::new();
    for &size in some.unwrap_or(&PNG_SIZES) {
        let target = png_dir.join(format!("thoron_{size}.png"));
        let drawing = match small_svg {
            Some(small) if SMALL_SIZES.contains(&size) => small,
            _ => svg,
        };
        (hooks.render)(drawing, size, &target, browser)?;
        written.push(target);
    }
    if some.is_some() {
        return Ok(written);
    }
    let ico_path = out_dir.join("thoron.ico");
    let mut pngs = BTreeMap::new();
    for size in ICO_SIZES {
        let png = png_dir.join(format!("thoron_{size}.png"));
        pngs.insert(size, fs::read(&png).map_err(|e| format!("{}: {e}", display(&png)))?);
    }
    fs::write(&ico_path, (hooks.pack)(&pngs)?).map_err(|e| format!("{}: {e}", display(&ico_path)))?;
    written.push(ico_path);
    Ok(written)
}
