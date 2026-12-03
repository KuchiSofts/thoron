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
use thoron_common::pyargs::{Nargs, Opt, Parser};
use thoron_common::python::open_error;

use crate::browser::{mkdir_parents, png_file_size, scratch, screenshot};
use crate::ico::{pack_ico, ICO_SIZES};

pub const PNG_SIZES: [i64; 8] = [16, 24, 32, 48, 64, 128, 256, 512];
/// Drawn from the small drawing when there is one.
pub const SMALL_SIZES: [i64; 3] = [16, 24, 32];
/// The help of `thoron-branding export-icons` (export_icons.py's docstring, its command line the program's).
pub const DESCRIPTION: &str = "Render the Thoron SVG logo to PNG sizes and a multi-size Windows .ico.

Rasterising uses a headless Chromium-family browser (Edge on Windows 11, or Chromium/Thoron on
Linux) with a throwaway profile, so no extra packages are needed and no real browser profile
is touched. With --small-svg the sizes up to 32 px come from that drawing instead: the same mark with a
wider white band, which stays more than a pixel wide at 16 px where the full drawing's blurs.
    thoron-branding export-icons --svg branding/thoron/thoron-logo.svg --out branding/thoron
        --small-svg branding/thoron/thoron-logo-small.svg";

/// The command line of `thoron-branding export-icons`, as export_icons.py's argparse reads it.
pub fn parser(prog: &str) -> Parser {
    Parser::new(
        prog,
        DESCRIPTION,
        vec![
            Opt::value("--svg").required(),
            Opt::value("--out").required(),
            Opt::value("--browser"),
            Opt::value("--small-svg").help("the drawing for 16 to 32 px"),
            Opt::value("--sizes")
                .int()
                .nargs(Nargs::OneOrMore)
                .help("render only these PNG sizes (e.g. Windows tiles: 70 150)"),
        ],
    )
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
            "RuntimeError: rendered {name} is ({width}, {height}), expected ({size}, {size})"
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
    mkdir_parents(&png_dir)?;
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
        pngs.insert(
            size,
            fs::read(&png).map_err(|e| open_error(&e, &display(&png)).to_string())?,
        );
    }
    let ico = (hooks.pack)(&pngs)?;
    fs::write(&ico_path, ico).map_err(|e| open_error(&e, &display(&ico_path)).to_string())?;
    written.push(ico_path);
    Ok(written)
}
