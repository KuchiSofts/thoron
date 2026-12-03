// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! thoron-branding: the logo's PNG sizes and .ico, the wordmark, and the social preview and release banner.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use thoron_branding::browser::find_browser;
use thoron_branding::{icons, social, wordmark};
use thoron_common::paths::{as_posix, display};
use thoron_common::python::read_text;
use thoron_pytext::args::{parse, ArgError, Spec};

const USAGE: &str = "\
Thoron's branding images, rendered from the logo SVG with a headless Chromium-family browser.

Usage:
    thoron-branding export-icons --svg <logo.svg> --out <folder> [--browser B] [--small-svg S] [--sizes N ...]
    thoron-branding wordmark --svg <logo.svg> --out <folder>
    thoron-branding social --svg <logo.svg> --out <folder> [--browser B]

thoron-branding <command> --help tells more about each.";

const EXPORT_ICONS: &str = "\
Render the Thoron SVG logo to PNG sizes and a multi-size Windows .ico.

Rasterising uses a headless Chromium-family browser (Edge on Windows 11, or Chromium/Thoron on
Linux) with a throwaway profile, so no real browser profile is touched. With --small-svg the sizes up to
32 px come from that drawing instead: the same mark with a wider white band, which stays more than a
pixel wide at 16 px where the full drawing's blurs.
    thoron-branding export-icons --svg branding/thoron/thoron-logo.svg --out branding/thoron
        --small-svg branding/thoron/thoron-logo-small.svg

    --browser     the browser to render with (default: Edge, or Chromium/Thoron on Linux)
    --small-svg   the drawing for 16 to 32 px
    --sizes       render only these PNG sizes (e.g. Windows tiles: 70 150)";

const WORDMARK: &str = "\
Thoron wordmark (logo + \"thoron\") for the places Chromium shows a product wordmark, such as the
header of chrome://version (ROADMAP B.3). Built from the logo SVG, so it never drifts from it, and
rendered with the same headless browser as export-icons.
    thoron-branding wordmark --svg branding/thoron/thoron-logo.svg --out branding/thoron/png
writes thoron_wordmark.png (dark text) and thoron_wordmark_white.png (white text), 342 x 64 like
Chromium's product_logo.png.";

const SOCIAL: &str = "\
Thoron's GitHub social preview and release banner (ROADMAP B.4), built from the logo SVG so they never drift
from it, and rendered with the same headless browser as export-icons and wordmark.
    thoron-branding social --svg branding/thoron/thoron-logo.svg --out branding/thoron/social
writes thoron-social-preview.png (1280 x 640, what GitHub shows when the repository is linked; its own text
keeps 80 px from every edge, as GitHub asks) and thoron-release-banner.png (1280 x 320, the top of the release
notes), each with the SVG it was made from.

    --browser   a headless-capable Chromium-family browser";

fn refuse(text: &str, usage: &str) -> ExitCode {
    eprintln!("thoron-branding: {text}\n\n{usage}");
    ExitCode::from(2)
}

fn browser_or_found(given: Option<&str>) -> Result<PathBuf, String> {
    given.map_or_else(find_browser, |b| Ok(PathBuf::from(b)))
}

fn read_logo(svg: &Path) -> Result<String, String> {
    read_text(svg).map_err(|e| format!("{}: {e}", display(svg)))
}

fn make_folder(out: &Path) -> Result<(), String> {
    fs::create_dir_all(out).map_err(|e| format!("{}: {e}", display(out)))
}

fn export_icons(
    svg: &Path,
    out: &Path,
    browser: Option<&str>,
    small: Option<&str>,
    sizes: Option<&[i64]>,
) -> Result<(), String> {
    let browser = browser_or_found(browser)?;
    let small = small.map(PathBuf::from);
    for path in icons::export_all(svg, out, &browser, sizes, small.as_deref())? {
        println!("wrote {}", as_posix(&path.to_string_lossy()));
    }
    Ok(())
}

fn make_wordmark(svg: &Path, out: &Path) -> Result<(), String> {
    let browser = find_browser()?;
    let logo = read_logo(svg)?;
    make_folder(out)?;
    for (name, colour) in wordmark::VARIANTS {
        let target = out.join(name);
        let text = wordmark::wordmark_svg(&logo, colour)?;
        wordmark::render(&text, &target, &browser, wordmark::WIDTH, wordmark::HEIGHT)?;
        println!("wrote {}", display(&target));
    }
    Ok(())
}

fn make_social(svg: &Path, out: &Path, browser: Option<&str>) -> Result<(), String> {
    let browser = browser_or_found(browser)?;
    let logo = read_logo(svg)?;
    make_folder(out)?;
    type Make = fn(&str) -> Result<String, String>;
    let images: [(&str, Make, (i64, i64)); 2] = [
        ("thoron-social-preview", social::social_svg, social::SOCIAL),
        ("thoron-release-banner", social::banner_svg, social::BANNER),
    ];
    for (name, make, (width, height)) in images {
        let text = make(&logo)?;
        let svg_path = out.join(format!("{name}.svg"));
        fs::write(&svg_path, &text).map_err(|e| format!("{}: {e}", display(&svg_path)))?;
        let png = out.join(format!("{name}.png"));
        wordmark::render(&text, &png, &browser, width, height)?;
        println!("wrote {}", display(&png));
    }
    Ok(())
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some((command, rest)) = args.split_first() else {
        return refuse("a command is needed", USAGE);
    };
    let (usage, specs): (&str, Vec<Spec>) = match command.as_str() {
        "export-icons" => (EXPORT_ICONS, icons::SPECS.to_vec()),
        "wordmark" => (WORDMARK, vec![Spec::value("--svg"), Spec::value("--out")]),
        "social" => (
            SOCIAL,
            vec![Spec::value("--svg"), Spec::value("--out"), Spec::value("--browser")],
        ),
        "-h" | "--help" => {
            println!("{USAGE}");
            return ExitCode::SUCCESS;
        }
        other => return refuse(&format!("unknown command {other}"), USAGE),
    };
    let options = match parse(rest, &specs) {
        Ok(options) => options,
        Err(ArgError::Help) => {
            println!("{usage}");
            return ExitCode::SUCCESS;
        }
        Err(ArgError::Usage(text)) => return refuse(&text, usage),
    };
    let sizes = match options.values("--sizes").map(icons::parse_sizes).transpose() {
        Ok(sizes) => sizes,
        Err(text) => return refuse(&text, usage),
    };
    let (svg, out) = match (options.required("--svg"), options.required("--out")) {
        (Ok(svg), Ok(out)) => (PathBuf::from(svg), PathBuf::from(out)),
        (Err(ArgError::Usage(text)), _) | (_, Err(ArgError::Usage(text))) => return refuse(&text, usage),
        _ => return refuse("--svg and --out are needed", usage),
    };
    let done = match command.as_str() {
        "export-icons" => export_icons(
            &svg,
            &out,
            options.value("--browser"),
            options.value("--small-svg"),
            sizes.as_deref(),
        ),
        "wordmark" => make_wordmark(&svg, &out),
        _ => make_social(&svg, &out, options.value("--browser")),
    };
    match done {
        Ok(()) => ExitCode::SUCCESS,
        Err(text) => {
            eprintln!("thoron-branding: {text}");
            ExitCode::from(1)
        }
    }
}
