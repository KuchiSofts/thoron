// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The tests of tools/branding/tests (test_ico.py, test_export_icons.py, test_social.py, test_wordmark.py), under
//! the same names, and the program's own. No browser is started.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use thoron_pytext::temp::TempDir;

use crate::icons::{export_all_with, parse_sizes, Hooks, PNG_SIZES, SMALL_SIZES, SPECS};
use crate::{ico, social, wordmark};

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("..")
}

/// The repository's file, with the line ends of the repository (a Windows checkout may hold CRLF).
fn repo_text(rel: &str) -> String {
    thoron_pytext::text::read_text(&repo().join(rel)).unwrap()
}

fn crc32(data: &[u8]) -> u32 {
    let mut crc = !0u32;
    for &byte in data {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            crc = if crc & 1 != 0 {
                (crc >> 1) ^ 0xedb8_8320
            } else {
                crc >> 1
            };
        }
    }
    !crc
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

/// A minimal valid RGBA PNG filled with one colour (test_ico.py's make_png).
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
    let args: Vec<String> = ["--svg", "a.svg", "--out", "o", "--sizes", "70", "150"]
        .iter()
        .map(|s| s.to_string())
        .collect();
    let options = thoron_pytext::args::parse(&args, &SPECS).unwrap();
    assert_eq!(parse_sizes(options.values("--sizes").unwrap()).unwrap(), [70, 150]);
    assert!(parse_sizes(&["x".to_string()]).is_err());
    assert_eq!(
        parse_sizes(&[" +1_0 ".to_string(), "-5".to_string()]).unwrap(),
        [10, -5]
    );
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

/// The release script's banner (tools/release/release.py RELEASE_BANNER); its address is the release tool's test.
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
    let svg = wordmark::wordmark_svg(LOGO, "#202124").unwrap();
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

#[test]
fn test_white_variant() {
    assert!(wordmark::wordmark_svg(LOGO, "#ffffff")
        .unwrap()
        .contains("fill=\"#ffffff\""));
}

#[test]
fn test_keeps_the_logo_credit() {
    assert!(wordmark::wordmark_svg(LOGO, "#202124").unwrap().contains("CC BY 4.0"));
}

#[test]
fn test_refuses_a_logo_without_a_512_viewbox_wordmark() {
    assert!(wordmark::wordmark_svg(&LOGO.replace("0 0 512 512", "0 0 100 100"), "#202124").is_err());
}

#[test]
fn test_refuses_bad_colours() {
    assert_eq!(
        wordmark::wordmark_svg(LOGO, "red;onload=x").unwrap_err(),
        "colour must be #rrggbb, got 'red;onload=x'"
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
    assert!(wordmark::wordmark_svg(LOGO, "#ABCDEF\n").is_ok()); // Python's `$` lets a last "\n" through
    assert!(wordmark::wordmark_svg(LOGO, "#ABCDEF\n\n").is_err());
}

#[test]
fn icons_messages_name_sizes_as_python_prints_them() {
    let err = ico::pack_ico(&BTreeMap::from([(20, make_png(20, 20))])).unwrap_err();
    assert_eq!(err, "unsupported icon size 20; allowed: (16, 24, 32, 48, 64, 128, 256)");
    let err = ico::pack_ico(&BTreeMap::from([(32, make_png(16, 16))])).unwrap_err();
    assert_eq!(err, "PNG for size 32 is (16, 16)");
}
