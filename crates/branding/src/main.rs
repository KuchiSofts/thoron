// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! thoron-branding: the logo's PNG sizes and .ico, the wordmark, and the social preview and release banner.
//!
//! Each command reads its command line as the Python tool's argparse did (the same help, the same refusals with
//! exit status 2); an error ends it with the last line of the traceback the Python tool ended with, exit status 1.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use thoron_branding::browser::{find_browser, mkdir_parents};
use thoron_branding::{file_icons, icons, social, wordmark};
use thoron_common::paths::{as_posix, display};
use thoron_common::pyargs::{Opt, Parser};
use thoron_common::python::{int64, is_decode_error, open_error, read_text, write_text_newline};

const USAGE: &str = "\
usage: thoron-branding [-h] {export-icons,wordmark,social,file-icons} ...

Thoron's branding images, rendered from the logo SVG with a headless Chromium-family browser.

Commands:
    thoron-branding export-icons --svg <logo.svg> --out <folder> [--browser B] [--small-svg S] [--sizes N ...]
    thoron-branding wordmark --svg <logo.svg> --small-svg <small.svg> --out <folder> [--browser B]
    thoron-branding social --svg <logo.svg> --out <folder> [--browser B]
    thoron-branding file-icons --svg <logo.svg> --small-svg <small.svg> --out <folder> [--browser B]

thoron-branding <command> --help tells more about each.";

/// The help of `thoron-branding wordmark`: the Python tool's docstring, its command line the program's.
const WORDMARK: &str = "\
Thoron wordmark (logo + \"thoron\") for the places Chromium shows a product wordmark, such as the
header of chrome://version (ROADMAP B.3). Built from the logo SVG, so it never drifts from it, and
rendered with the same headless browser as export-icons.
    thoron-branding wordmark --svg branding/thoron/thoron-logo.svg
        --small-svg branding/thoron/thoron-logo-small.svg --out branding/thoron/png
writes thoron_wordmark.png (dark text) and thoron_wordmark_white.png (white text), 342 x 64 like
Chromium's product_logo.png, and the same two at 97 x 22 and 194 x 44 (thoron_wordmark_22.png,
thoron_wordmark_44.png and their _white) for the footer of the payment dialog; the logo at 97 x 22 is
the small drawing.";

/// The help of `thoron-branding social`: the Python tool's docstring, its command line the program's.
const SOCIAL: &str = "\
Thoron's GitHub social preview and release banner (ROADMAP B.4), built from the logo SVG so they never drift
from it, and rendered with the same headless browser as export-icons and wordmark.
    thoron-branding social --svg branding/thoron/thoron-logo.svg --out branding/thoron/social
writes thoron-social-preview.png (1280 x 640, what GitHub shows when the repository is linked; its own text
keeps 80 px from every edge, as GitHub asks) and thoron-release-banner.png (1280 x 320, the top of the release
notes), each with the SVG it was made from.";

/// The help of `thoron-branding file-icons`.
const FILE_ICONS: &str = "\
Thoron's icons for the files it opens (ROADMAP B.5): a page with the logo and a band in the type's own colour
with its name (HTML, SHTML, XHTML, MHTML, SVG, WEBP, PDF), so a type is told apart by its colour at 16 px and
by its name from 48 px; up to 32 px the drawing comes from the small logo and has no name. Built from the logo
SVGs and rendered with the same headless browser as export-icons.
    thoron-branding file-icons --svg branding/thoron/thoron-logo.svg
        --small-svg branding/thoron/thoron-logo-small.svg --out branding/thoron/file-icons
writes <type>.svg and <type>-small.svg, png/<type>_<size>.png (16 to 256) and <type>.ico for each type.";

fn refuse(text: &str) -> ExitCode {
    eprintln!("thoron-branding: {text}\n\n{USAGE}");
    ExitCode::from(2)
}

/// `args.browser or find_browser()`.
fn browser_or_found(given: Option<&str>) -> Result<PathBuf, String> {
    given.map_or_else(find_browser, |b| Ok(PathBuf::from(b)))
}

/// `path.read_text(encoding="utf-8")` with Python's errors.
fn read_logo(svg: &Path) -> Result<String, String> {
    read_text(svg).map_err(|e| {
        if is_decode_error(&e) {
            format!("UnicodeDecodeError: {e}")
        } else {
            open_error(&e, &display(svg)).to_string()
        }
    })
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

fn make_wordmark(svg: &Path, small: &Path, out: &Path, browser: Option<&str>) -> Result<(), String> {
    let browser = browser_or_found(browser)?;
    let (logo, small) = (read_logo(svg)?, read_logo(small)?);
    mkdir_parents(out)?;
    for (name, colour, (width, height)) in wordmark::VARIANTS {
        let target = out.join(name);
        let drawing = if height <= wordmark::SMALL_HEIGHT {
            &small
        } else {
            &logo
        };
        let text = wordmark::wordmark_svg(drawing, colour, (width, height))?;
        wordmark::render(&text, &target, &browser, width, height)?;
        println!("wrote {}", display(&target));
    }
    Ok(())
}

fn make_social(svg: &Path, out: &Path, browser: Option<&str>) -> Result<(), String> {
    let browser = browser_or_found(browser)?;
    let logo = read_logo(svg)?;
    mkdir_parents(out)?;
    type Make = fn(&str) -> Result<String, String>;
    let images: [(&str, Make, (i64, i64)); 2] = [
        ("thoron-social-preview", social::social_svg, social::SOCIAL),
        ("thoron-release-banner", social::banner_svg, social::BANNER),
    ];
    for (name, make, (width, height)) in images {
        let text = make(&logo)?;
        let svg_path = out.join(format!("{name}.svg"));
        write_text_newline(&svg_path, &text, "\n").map_err(|e| open_error(&e, &display(&svg_path)).to_string())?;
        let png = out.join(format!("{name}.png"));
        wordmark::render(&text, &png, &browser, width, height)?;
        println!("wrote {}", display(&png));
    }
    Ok(())
}

fn make_file_icons(svg: &Path, small: &Path, out: &Path, browser: Option<&str>) -> Result<(), String> {
    let browser = browser_or_found(browser)?;
    let (logo, small) = (read_logo(svg)?, read_logo(small)?);
    let mut render = icons::render_svg;
    for path in file_icons::export_with(&logo, &small, out, &browser, &mut render)? {
        println!("wrote {}", as_posix(&path.to_string_lossy()));
    }
    Ok(())
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some((command, rest)) = args.split_first() else {
        return refuse("a command is needed");
    };
    let prog = format!("thoron-branding {command}");
    let parser = match command.as_str() {
        "export-icons" => icons::parser(&prog),
        "wordmark" => Parser::new(
            prog,
            WORDMARK,
            vec![
                Opt::value("--svg").required(),
                Opt::value("--small-svg").required(),
                Opt::value("--out").required(),
                Opt::value("--browser").help("a headless-capable Chromium-family browser"),
            ],
        ),
        "social" => Parser::new(
            prog,
            SOCIAL,
            vec![
                Opt::value("--svg").required(),
                Opt::value("--out").required(),
                Opt::value("--browser").help("a headless-capable Chromium-family browser"),
            ],
        ),
        "file-icons" => Parser::new(
            prog,
            FILE_ICONS,
            vec![
                Opt::value("--svg").required(),
                Opt::value("--small-svg").required(),
                Opt::value("--out").required(),
                Opt::value("--browser").help("a headless-capable Chromium-family browser"),
            ],
        ),
        "-h" | "--help" => {
            println!("{USAGE}");
            return ExitCode::SUCCESS;
        }
        other => return refuse(&format!("unknown command {other}")),
    };
    let a = match parser.parse(rest) {
        Ok(a) => a,
        Err(stop) => return ExitCode::from(stop.print() as u8),
    };
    // both are required: the parser has refused a command line without them
    let svg = PathBuf::from(a.get("--svg").unwrap_or_default());
    let out = PathBuf::from(a.get("--out").unwrap_or_default());
    let sizes: Option<Vec<i64>> = a
        .values("--sizes")
        .map(|given| given.iter().filter_map(|s| int64(s)).collect());
    let done = match command.as_str() {
        "export-icons" => export_icons(&svg, &out, a.get("--browser"), a.get("--small-svg"), sizes.as_deref()),
        "wordmark" => make_wordmark(
            &svg,
            Path::new(a.get("--small-svg").unwrap_or_default()),
            &out,
            a.get("--browser"),
        ),
        "file-icons" => make_file_icons(
            &svg,
            Path::new(a.get("--small-svg").unwrap_or_default()),
            &out,
            a.get("--browser"),
        ),
        _ => make_social(&svg, &out, a.get("--browser")),
    };
    match done {
        Ok(()) => ExitCode::SUCCESS,
        Err(text) => {
            eprintln!("{text}");
            ExitCode::from(1)
        }
    }
}
