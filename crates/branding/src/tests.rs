// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The tests of `thoron-branding` (the .ico packing, `export-icons`, `social` and `wordmark`): the Python tool's
//! tests, under the same names, and the program's own. No browser is started.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use thoron_common::python::TempDir;

use crate::icons::{export_all_with, Hooks, PNG_SIZES, SMALL_SIZES};
use crate::{file_icons, ico, social, wordmark};

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("..")
}

/// The repository's file, with the line ends of the repository (a Windows checkout may hold CRLF).
fn repo_text(rel: &str) -> String {
    thoron_common::python::read_text(&repo().join(rel)).unwrap()
}

fn crc32(data: &[u8]) -> u32 {
    thoron_common::deflate::crc32(data, 0)
}

/// zlib's format with stored (uncompressed) blocks.
fn zlib_stored(data: &[u8]) -> Vec<u8> {
    let mut out = vec![0x78, 0x01];
    let chunks: Vec<&[u8]> = if data.is_empty() {
        vec![&[]]
    } else {
        data.chunks(65535).collect()
    };
    for (i, chunk) in chunks.iter().enumerate() {
        out.push(u8::from(i + 1 == chunks.len()));
        let len = chunk.len() as u16;
        out.extend_from_slice(&len.to_le_bytes());
        out.extend_from_slice(&(!len).to_le_bytes());
        out.extend_from_slice(chunk);
    }
    let (mut a, mut b) = (1u32, 0u32);
    for &byte in data {
        a = (a + u32::from(byte)) % 65521;
        b = (b + a) % 65521;
    }
    out.extend_from_slice(&((b << 16) | a).to_be_bytes());
    out
}

/// A minimal valid RGBA PNG filled with one colour (make_png of the Python tests).
fn make_png(width: u32, height: u32) -> Vec<u8> {
    let chunk = |kind: &[u8], data: &[u8]| -> Vec<u8> {
        let body = [kind, data].concat();
        [
            &(data.len() as u32).to_be_bytes()[..],
            &body,
            &crc32(&body).to_be_bytes(),
        ]
        .concat()
    };
    let row: Vec<u8> = std::iter::once(0)
        .chain([0x7b, 0x2f, 0xf7, 0xff].repeat(width as usize))
        .collect();
    let mut ihdr = Vec::new();
    ihdr.extend_from_slice(&width.to_be_bytes());
    ihdr.extend_from_slice(&height.to_be_bytes());
    ihdr.extend_from_slice(&[8, 6, 0, 0, 0]);
    [
        ico::PNG_SIGNATURE.to_vec(),
        chunk(b"IHDR", &ihdr),
        chunk(b"IDAT", &zlib_stored(&row.repeat(height as usize))),
        chunk(b"IEND", b""),
    ]
    .concat()
}

// IcoTests

#[test]
fn test_pack_and_read_roundtrip() {
    let data = ico::pack_ico(&BTreeMap::from([(256, make_png(256, 256)), (16, make_png(16, 16))])).unwrap();
    assert!(data.starts_with(b"\x00\x00\x01\x00"));
    assert_eq!(ico::read_ico_sizes(&data).unwrap(), [16, 256]);
}

#[test]
fn test_rejects_unsupported_size() {
    assert!(ico::pack_ico(&BTreeMap::from([(20, make_png(20, 20))])).is_err());
}

#[test]
fn test_rejects_mismatched_png() {
    assert!(ico::pack_ico(&BTreeMap::from([(32, make_png(16, 16))])).is_err());
}

#[test]
fn test_png_size_rejects_non_png() {
    assert!(ico::png_size(b"GIF89a").is_err());
}

#[test]
fn test_png_size_reads_ihdr() {
    assert_eq!(ico::png_size(&make_png(48, 24)).unwrap(), (48, 24));
}

// ExtraSizesTests

fn fake_pack(_: &BTreeMap<u32, Vec<u8>>) -> Result<Vec<u8>, String> {
    Ok(b"ico".to_vec())
}

#[test]
fn test_custom_sizes_render_only_those_and_keep_the_ico() {
    let tmp = TempDir::new("thoron-test-").unwrap();
    let ico_path = tmp.path().join("thoron.ico");
    fs::write(&ico_path, b"existing icon").unwrap();
    let rendered = RefCell::new(Vec::new());
    let mut render = |_: &Path, size: i64, out: &Path, _: &Path| {
        rendered.borrow_mut().push(size);
        fs::write(out, b"png").map_err(|e| e.to_string())
    };
    let hooks = Hooks {
        render: &mut render,
        pack: &ico::pack_ico,
    };
    let written = export_all_with(
        Path::new("logo.svg"),
        tmp.path(),
        Path::new("browser.exe"),
        Some(&[70, 150]),
        None,
        hooks,
    )
    .unwrap();
    assert_eq!(*rendered.borrow(), [70, 150]);
    let names: Vec<String> = written
        .iter()
        .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
        .collect();
    assert_eq!(names, ["thoron_70.png", "thoron_150.png"]);
    assert_eq!(fs::read(&ico_path).unwrap(), b"existing icon");
}

#[test]
fn test_the_small_sizes_come_from_the_small_drawing() {
    let tmp = TempDir::new("thoron-test-").unwrap();
    let drawn = RefCell::new(BTreeMap::new());
    let mut render = |svg: &Path, size: i64, out: &Path, _: &Path| {
        drawn
            .borrow_mut()
            .insert(size, svg.file_name().unwrap().to_string_lossy().into_owned());
        fs::write(out, b"png").map_err(|e| e.to_string())
    };
    let small = Path::new("logo-small.svg");
    let hooks = Hooks {
        render: &mut render,
        pack: &fake_pack,
    };
    export_all_with(
        Path::new("logo.svg"),
        tmp.path(),
        Path::new("browser.exe"),
        None,
        Some(small),
        hooks,
    )
    .unwrap();
    let from = |name: &str| -> BTreeSet<i64> {
        drawn
            .borrow()
            .iter()
            .filter(|(_, n)| *n == name)
            .map(|(s, _)| *s)
            .collect()
    };
    assert_eq!(from("logo-small.svg"), SMALL_SIZES.into_iter().collect());
    assert_eq!(
        from("logo.svg"),
        PNG_SIZES.into_iter().filter(|s| !SMALL_SIZES.contains(s)).collect()
    );
    // without one, every size comes from the drawing given
    drawn.borrow_mut().clear();
    let hooks = Hooks {
        render: &mut render,
        pack: &fake_pack,
    };
    export_all_with(
        Path::new("logo.svg"),
        tmp.path(),
        Path::new("browser.exe"),
        None,
        None,
        hooks,
    )
    .unwrap();
    let names: BTreeSet<String> = drawn.borrow().values().cloned().collect();
    assert_eq!(names, BTreeSet::from(["logo.svg".to_string()]));
    assert_eq!(fs::read(tmp.path().join("thoron.ico")).unwrap(), b"ico");
}

#[test]
fn test_cli_parses_sizes() {
    let parse = |args: &[&str]| {
        let args: Vec<String> = args.iter().map(|s| s.to_string()).collect();
        crate::icons::parser("thoron-branding export-icons").parse(&args)
    };
    let a = parse(&["--svg", "a.svg", "--out", "o", "--sizes", "70", "150"]).unwrap();
    assert_eq!(a.values("--sizes").unwrap(), ["70", "150"]);
    // argparse's type=int: " +1_0 " is 10 and "-5" a value; "x" is refused with exit status 2
    let a = parse(&["--svg", "a", "--out", "o", "--sizes", " +1_0 ", "-5"]).unwrap();
    let sizes: Vec<i64> = a
        .values("--sizes")
        .unwrap()
        .iter()
        .filter_map(|s| thoron_common::python::int64(s))
        .collect();
    assert_eq!(sizes, [10, -5]);
    let refused = parse(&["--svg", "a", "--out", "o", "--sizes", "x"]).unwrap_err();
    assert_eq!(refused.code(), 2);
}

/// The help and the refusals are argparse's, as the Python tool printed them (the usage names the program).
#[test]
fn the_export_icons_help_is_python_s() {
    let help = crate::icons::parser("thoron-branding export-icons").format_help_for(80);
    let usage = r"usage: thoron-branding export-icons [-h] --svg SVG --out OUT
                                    [--browser BROWSER]
                                    [--small-svg SMALL_SVG]
                                    [--sizes SIZES [SIZES ...]]
";
    let options = r"options:
  -h, --help            show this help message and exit
  --svg SVG
  --out OUT
  --browser BROWSER
  --small-svg SMALL_SVG
                        the drawing for 16 to 32 px
  --sizes SIZES [SIZES ...]
                        render only these PNG sizes (e.g. Windows tiles: 70
                        150)
";
    assert!(help.starts_with(usage), "{help}");
    assert!(help.ends_with(options), "{help}");
}

/// The errors are the last lines of Python's tracebacks: a browser that fails, a missing PNG, a folder in the way.
#[test]
fn errors_are_python_s_last_traceback_lines() {
    let cmd = ["b.exe".to_string(), "--headless".to_string()];
    assert_eq!(
        crate::browser::called_process_error(&cmd, 3),
        "Command '['b.exe', '--headless']' returned non-zero exit status 3."
    );
    assert_eq!(
        crate::browser::called_process_error(&cmd, -9),
        "Command '['b.exe', '--headless']' died with <Signals.SIGKILL: 9>."
    );
    assert_eq!(
        crate::browser::called_process_error(&cmd, -40),
        "Command '['b.exe', '--headless']' died with unknown signal 40."
    );
    let tmp = TempDir::new("thoron-test-").unwrap();
    let missing = tmp.path().join("gone.png");
    let err = crate::browser::png_file_size(&missing).unwrap_err();
    assert!(
        err.starts_with("FileNotFoundError: [Errno 2] No such file or directory: '"),
        "{err}"
    );
    let file = tmp.path().join("o");
    fs::write(&file, "x").unwrap();
    let err = crate::browser::mkdir_parents(&file.join("png")).unwrap_err();
    // Path.mkdir(parents=True, exist_ok=True): on Windows it names the file in the way, not the folder asked for
    let named = |path: &Path| thoron_common::python::repr(&thoron_common::paths::display(path));
    if cfg!(windows) {
        assert!(err.starts_with("FileExistsError: [WinError 183] "), "{err}");
        assert!(err.ends_with(&named(&file)), "{err}");
    } else {
        assert_eq!(
            err,
            format!(
                "NotADirectoryError: [Errno 20] Not a directory: {}",
                named(&file.join("png"))
            )
        );
    }
    crate::browser::mkdir_parents(&tmp.path().join("a").join("b")).unwrap();
    crate::browser::mkdir_parents(&tmp.path().join("a")).unwrap();
}

// SocialTests

#[test]
fn test_sizes_logo_name_and_the_readme_s_line() {
    let logo = repo_text("branding/thoron/thoron-logo.svg");
    let readme = repo_text("README.md");
    type Make = fn(&str) -> Result<String, String>;
    let makes: [(Make, (i64, i64)); 2] = [
        (social::social_svg, social::SOCIAL),
        (social::banner_svg, social::BANNER),
    ];
    for (make, (width, height)) in makes {
        let svg = make(&logo).unwrap();
        assert!(svg.contains(&format!("width=\"{width}\" height=\"{height}\"")));
        assert!(svg.contains("viewBox=\"0 0 512 512\"")); // the logo itself, inside
        assert!(svg.contains(">Thoron</text>"));
        assert!(readme.contains(&social::TAGLINE.join(" ")));
        assert!(!svg.contains('\u{2014}'));
    }
}

#[test]
fn test_the_social_preview_keeps_github_s_margin() {
    let svg = social::social_svg(&repo_text("branding/thoron/thoron-logo.svg")).unwrap();
    let mut seen = 0;
    for tag in ["<svg x=\"", "<text x=\""] {
        for (at, _) in svg.match_indices(tag) {
            let digits: String = svg[at + tag.len()..].chars().take_while(char::is_ascii_digit).collect();
            assert!(digits.parse::<i64>().unwrap() >= social::MARGIN);
            seen += 1;
        }
    }
    assert_eq!(seen, 4);
}

#[test]
fn test_refuses_a_logo_without_a_512_viewbox() {
    assert!(social::social_svg("<svg viewBox=\"0 0 10 10\"></svg>").is_err());
}

/// The release script's banner (RELEASE_BANNER of `thoron-release release`); its address is the release tool's test.
const RELEASE_BANNER: &str = "branding/thoron/social/thoron-release-banner.png";

#[test]
fn test_the_committed_images_have_their_sizes() {
    let folder = repo().join("branding/thoron/social");
    let size = |name: &str| ico::png_size(&fs::read(folder.join(name)).unwrap()).unwrap();
    let wanted = |(w, h): (i64, i64)| (w as u32, h as u32);
    assert_eq!(size("thoron-social-preview.png"), wanted(social::SOCIAL));
    assert_eq!(size("thoron-release-banner.png"), wanted(social::BANNER));
    assert!(repo().join(RELEASE_BANNER).is_file());
}

// WordmarkTests

const LOGO: &str =
    "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 512 512\" width=\"512\" height=\"512\">\n  \
                    <!-- Thoron logo (c) 2026 KuchiSofts, CC BY 4.0 -->\n  <defs><linearGradient id=\"a-bg\"><stop \
                    offset=\"0\" stop-color=\"#7B2FF7\"/></linearGradient></defs>\n  <circle cx=\"256\" cy=\"256\" \
                    r=\"200\" fill=\"url(#a-bg)\"/>\n</svg>\n";

#[test]
fn test_size_logo_and_name() {
    let svg = wordmark::wordmark_svg(LOGO, "#202124", BIG).unwrap();
    // the root element and its size (Python parsed the document with ElementTree)
    let root = &svg[..svg.find('>').unwrap()];
    assert!(root.starts_with("<svg xmlns=\"http://www.w3.org/2000/svg\""));
    assert!(root.contains(" width=\"342\" height=\"64\""));
    assert!(svg.contains("fill=\"url(#a-bg)\"")); // the logo is inlined, not linked
    assert!(!svg.contains("href="));
    let text = &svg[svg.find("<text ").unwrap()..];
    assert!(text.contains(" fill=\"#202124\">thoron</text>"));
    assert_eq!(svg.matches("<text").count(), 1);
}

/// The size of the big wordmark.
const BIG: (i64, i64) = (wordmark::WIDTH, wordmark::HEIGHT);

#[test]
fn test_the_small_wordmark_is_the_same_drawing_in_its_own_size() {
    let (big, small) = (
        wordmark::wordmark_svg(LOGO, "#202124", BIG).unwrap(),
        wordmark::wordmark_svg(LOGO, "#202124", (194, 44)).unwrap(),
    );
    assert!(big.contains(" viewBox=\"0 0 342 64\""));
    assert!(small.contains(" width=\"194\" height=\"44\" viewBox=\"0 0 282.18"));
    let drawing = |svg: &str| svg[svg.find('>').unwrap()..].to_string();
    assert_eq!(drawing(&big), drawing(&small));
}

#[test]
fn test_white_variant() {
    assert!(wordmark::wordmark_svg(LOGO, "#ffffff", BIG)
        .unwrap()
        .contains("fill=\"#ffffff\""));
}

#[test]
fn test_keeps_the_logo_credit() {
    assert!(wordmark::wordmark_svg(LOGO, "#202124", BIG)
        .unwrap()
        .contains("CC BY 4.0"));
}

#[test]
fn test_refuses_a_logo_without_a_512_viewbox_wordmark() {
    assert!(wordmark::wordmark_svg(&LOGO.replace("0 0 512 512", "0 0 100 100"), "#202124", BIG).is_err());
}

#[test]
fn test_refuses_bad_colours() {
    assert_eq!(
        wordmark::wordmark_svg(LOGO, "red;onload=x", BIG).unwrap_err(),
        "ValueError: colour must be #rrggbb, got 'red;onload=x'"
    );
}

// --- what the Rust program does itself -----------------------------------------------------

#[test]
fn the_committed_social_images_are_the_ones_made_from_the_logo() {
    let logo = repo_text("branding/thoron/thoron-logo.svg");
    let social_svg = social::social_svg(&logo).unwrap();
    let banner_svg = social::banner_svg(&logo).unwrap();
    assert_eq!(
        social_svg,
        repo_text("branding/thoron/social/thoron-social-preview.svg")
    );
    assert_eq!(
        banner_svg,
        repo_text("branding/thoron/social/thoron-release-banner.svg")
    );
}

#[test]
fn the_committed_ico_is_the_one_packed_from_the_committed_pngs() {
    let png = |size: u32| fs::read(repo().join(format!("branding/thoron/png/thoron_{size}.png"))).unwrap();
    let pngs: BTreeMap<u32, Vec<u8>> = ico::ICO_SIZES.iter().map(|&s| (s, png(s))).collect();
    assert_eq!(
        ico::pack_ico(&pngs).unwrap(),
        fs::read(repo().join("branding/thoron/thoron.ico")).unwrap()
    );
}

#[test]
fn the_logo_s_drawing_is_found_as_python_s_pattern_finds_it() {
    assert_eq!(wordmark::svg_inner("<svg a='1'>in</svg>\n \n"), Some("in"));
    assert_eq!(wordmark::svg_inner("x<svgz><svg>a</svg>b</svg>"), Some("a</svg>b"));
    assert_eq!(wordmark::svg_inner("<svg>a</svg> x"), None);
    assert_eq!(wordmark::svg_inner("<svg></svg>"), Some(""));
    assert_eq!(wordmark::svg_inner("<svg"), None);
    assert!(wordmark::wordmark_svg(LOGO, "#ABCDEF\n", BIG).is_ok()); // Python's `$` lets a last "\n" through
    assert!(wordmark::wordmark_svg(LOGO, "#ABCDEF\n\n", BIG).is_err());
}

#[test]
fn icons_messages_name_sizes_as_python_prints_them() {
    let err = ico::pack_ico(&BTreeMap::from([(20, make_png(20, 20))])).unwrap_err();
    assert_eq!(
        err,
        "ValueError: unsupported icon size 20; allowed: (16, 24, 32, 48, 64, 128, 256)"
    );
    let err = ico::pack_ico(&BTreeMap::from([(32, make_png(16, 16))])).unwrap_err();
    assert_eq!(err, "ValueError: PNG for size 32 is (16, 16)");
}

// --- file-icons (ROADMAP B.5) --------------------------------------------------------------------------------------

#[test]
fn every_type_the_windows_installer_registers_has_an_icon_of_its_own_colour() {
    // ShellUtil::kPotentialFileAssociations, and .pdf
    let registered = [
        ".htm", ".html", ".mhtml", ".shtml", ".svg", ".xht", ".xhtml", ".webp", ".pdf",
    ];
    let mut covered: Vec<&str> = file_icons::TYPES.iter().flat_map(|t| t.3.iter().copied()).collect();
    covered.sort_unstable();
    let mut wanted = registered.to_vec();
    wanted.sort_unstable();
    assert_eq!(covered, wanted);
    let colours: BTreeSet<&str> = file_icons::TYPES.iter().map(|t| t.2).collect();
    assert_eq!(colours.len(), file_icons::TYPES.len());
}

#[test]
fn a_file_icon_carries_its_name_only_in_the_large_drawing() {
    let large = file_icons::file_icon_svg(LOGO, Some("PDF"), "#DC2626").unwrap();
    let small = file_icons::file_icon_svg(LOGO, None, "#DC2626").unwrap();
    assert!(large.contains(">PDF</text>") && large.contains("fill=\"#DC2626\""));
    assert!(!small.contains("<text") && small.contains("fill=\"#DC2626\""));
    assert!(file_icons::file_icon_svg(LOGO, Some("<b>"), "#DC2626").is_err());
    assert!(file_icons::file_icon_svg(LOGO, Some("PDF"), "red;x").is_err());
    assert!(file_icons::file_icon_svg(&LOGO.replace("0 0 512 512", "0 0 9 9"), None, "#DC2626").is_err());
}

#[test]
fn file_icons_writes_each_type_s_drawings_sizes_and_ico() {
    let tmp = TempDir::new("thoron-test-").unwrap();
    let mut drawn: Vec<(String, i64)> = Vec::new();
    let mut render = |svg: &Path, size: i64, out: &Path, _: &Path| {
        drawn.push((svg.file_name().unwrap().to_string_lossy().into_owned(), size));
        fs::write(out, make_png(size as u32, size as u32)).unwrap();
        Ok(())
    };
    let written = file_icons::export_with(LOGO, LOGO, tmp.path(), Path::new("b"), &mut render).unwrap();
    assert_eq!(written.len(), 7 * (2 + ico::ICO_SIZES.len() + 1));
    assert!(drawn.contains(&("pdf-small.svg".to_string(), 32)));
    assert!(drawn.contains(&("pdf.svg".to_string(), 48)));
    let sizes = ico::read_ico_sizes(&fs::read(tmp.path().join("webp.ico")).unwrap()).unwrap();
    assert_eq!(sizes, ico::ICO_SIZES.to_vec());
}

#[test]
fn the_committed_file_icons_are_the_ones_made_from_the_logo() {
    let logo = repo_text("branding/thoron/thoron-logo.svg");
    let small = repo_text("branding/thoron/thoron-logo-small.svg");
    for (name, label, colour, _) in file_icons::TYPES {
        let folder = "branding/thoron/file-icons";
        assert_eq!(
            file_icons::file_icon_svg(&logo, Some(label), colour).unwrap(),
            repo_text(&format!("{folder}/{name}.svg"))
        );
        assert_eq!(
            file_icons::file_icon_svg(&small, None, colour).unwrap(),
            repo_text(&format!("{folder}/{name}-small.svg"))
        );
        let png = |size: u32| fs::read(repo().join(format!("{folder}/png/{name}_{size}.png"))).unwrap();
        let pngs: BTreeMap<u32, Vec<u8>> = ico::ICO_SIZES.iter().map(|&s| (s, png(s))).collect();
        assert_eq!(
            ico::pack_ico(&pngs).unwrap(),
            fs::read(repo().join(format!("{folder}/{name}.ico"))).unwrap()
        );
    }
}
