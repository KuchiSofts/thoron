// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The tests of `thoron-qa-browser rust-readers-check`: the comparison of the two runs, the Brotli check, the
//! samples folder and the hash, without a browser.

use thoron_common::python::TempDir;

use crate::rust_readers_check as rr;

/// A decoded picture whose every pixel is (value, value, value, 255).
fn picture(name: &str, width: u32, height: u32, value: u8) -> rr::Picture {
    let rgba = [value, value, value, 255].repeat(width as usize * height as usize);
    rr::Picture {
        name: name.to_string(),
        decoded: true,
        width,
        height,
        ms: 1.0,
        cells: vec![[f64::from(value), f64::from(value), f64::from(value), 255.0]],
        rgba,
    }
}

fn refused(name: &str) -> rr::Picture {
    rr::Picture {
        name: name.to_string(),
        decoded: false,
        width: 0,
        height: 0,
        ms: 1.0,
        cells: Vec::new(),
        rgba: Vec::new(),
    }
}

fn set_pixel(picture: &mut rr::Picture, x: usize, y: usize, channel: usize, value: u8) {
    let index = (y * picture.width as usize + x) * 4 + channel;
    picture.rgba[index] = value;
}

#[test]
fn test_the_same_picture_passes() {
    let left = picture("a.jpg", 10, 10, 10);
    let comparison = rr::compare_picture(&left, &left.clone());
    assert_eq!(comparison.problems, Vec::<String>::new());
    assert_eq!(comparison.largest, Some(0));
    assert_eq!(comparison.over, 0);
    assert!(!comparison.differs);
}

#[test]
fn test_a_picture_only_cpp_decodes_fails_and_is_named() {
    let comparison = rr::compare_picture(&refused("broken.jpg"), &picture("broken.jpg", 10, 10, 10));
    assert_eq!(comparison.problems.len(), 1);
    assert!(
        comparison.problems[0].contains("broken.jpg"),
        "{:?}",
        comparison.problems
    );
    assert!(comparison.differs);
}

#[test]
fn test_sizes_that_differ_fail() {
    let comparison = rr::compare_picture(&picture("a.jpeg", 10, 10, 10), &picture("a.jpeg", 12, 10, 10));
    assert_eq!(comparison.problems.len(), 1);
    assert!(
        comparison.problems[0].contains("sizes differ"),
        "{:?}",
        comparison.problems
    );
    assert!(comparison.problems[0].contains("a.jpeg"), "{:?}", comparison.problems);
}

#[test]
fn test_one_channel_off_by_two_passes_and_by_three_fails() {
    let cpp = picture("a.jpg", 10, 10, 100);
    let mut rust = cpp.clone();
    set_pixel(&mut rust, 3, 4, 0, 102);
    let passes = rr::compare_picture(&rust, &cpp);
    assert_eq!(passes.problems, Vec::<String>::new());
    assert_eq!(passes.largest, Some(2));
    assert!(passes.differs);
    set_pixel(&mut rust, 3, 4, 0, 103);
    let fails = rr::compare_picture(&rust, &cpp);
    assert_eq!(fails.problems.len(), 1);
    assert!(
        fails.problems[0].contains("a.jpg: the pictures differ (largest pixel difference 3, 1 pixel(s) over 2)"),
        "{:?}",
        fails.problems
    );
}

#[test]
fn test_one_damaged_block_in_a_large_picture_fails() {
    // The case a grid of mean colours missed: one 8 by 8 block 30 levels off in 512 by 512.
    let cpp = picture("photo.jpg", 512, 512, 120);
    let mut rust = cpp.clone();
    for y in 200..208 {
        for x in 300..308 {
            set_pixel(&mut rust, x, y, 1, 150);
        }
    }
    let comparison = rr::compare_picture(&rust, &cpp);
    assert_eq!(comparison.largest, Some(30));
    assert_eq!(comparison.over, 64);
    assert_eq!(comparison.problems.len(), 1, "{:?}", comparison.problems);
}

#[test]
fn test_a_mirrored_picture_fails() {
    let cpp = picture("m.ico", 2, 1, 0);
    let mut rust = cpp.clone();
    set_pixel(&mut rust, 0, 0, 0, 255);
    let mut mirrored = cpp.clone();
    set_pixel(&mut mirrored, 1, 0, 0, 255);
    let comparison = rr::compare_picture(&rust, &mirrored);
    assert_eq!(comparison.problems.len(), 1);
    assert!(comparison.problems[0].contains("m.ico"), "{:?}", comparison.problems);
}

#[test]
fn test_pixels_of_the_wrong_length_fail() {
    let cpp = picture("a.jpg", 10, 10, 10);
    let mut rust = cpp.clone();
    rust.rgba.truncate(396);
    let comparison = rr::compare_picture(&rust, &cpp);
    assert_eq!(comparison.problems.len(), 1);
    assert!(
        comparison.problems[0].contains("the Rust run gave 396 bytes of pixels, 400 expected"),
        "{:?}",
        comparison.problems
    );
    assert!(comparison.differs);
}

#[test]
fn test_a_picture_over_4096_is_refused_by_the_check() {
    let mut rust = refused("huge.jpg");
    rust.decoded = true;
    rust.width = 5000;
    rust.height = 10;
    let comparison = rr::compare_picture(&rust, &rust.clone());
    assert_eq!(comparison.problems.len(), 1);
    assert!(
        comparison.problems[0].contains("larger than 4096 by 4096"),
        "{:?}",
        comparison.problems
    );
}

#[test]
fn test_both_refuse_passes() {
    let comparison = rr::compare_picture(&refused("bad.jpg"), &refused("bad.jpg"));
    assert_eq!(comparison.problems, Vec::<String>::new());
    assert_eq!(comparison.largest, None);
    assert!(!comparison.differs);
}

#[test]
fn test_only_rust_decodes_passes() {
    let comparison = rr::compare_picture(&picture("new.jpg", 10, 10, 10), &refused("new.jpg"));
    assert_eq!(comparison.problems, Vec::<String>::new());
    assert_eq!(comparison.largest, None);
    assert!(comparison.differs);
}

fn names(list: &[&str]) -> Vec<String> {
    list.iter().map(|name| name.to_string()).collect()
}

#[test]
fn test_compare_runs_passes_alike_runs_with_a_picture_both_refuse() {
    let rust = vec![picture("a.jpg", 4, 4, 9), refused("bad.ico")];
    let cpp = rust.clone();
    let (comparisons, problems) = rr::compare_runs(&rust, &cpp, &names(&["a.jpg", "bad.ico"]));
    assert_eq!(problems, Vec::<String>::new());
    assert_eq!(comparisons.len(), 2);
    assert_eq!(comparisons[0].0, "a.jpg");
}

#[test]
fn test_compare_runs_names_a_missing_or_extra_picture() {
    let samples = names(&["a.jpg", "b.ico"]);
    let both = vec![picture("a.jpg", 4, 4, 9), picture("b.ico", 4, 4, 9)];
    let (_, problems) = rr::compare_runs(&both[..1], &both, &samples);
    assert_eq!(problems, vec!["b.ico: missing from the rust run".to_string()]);
    let (_, problems) = rr::compare_runs(&both, &both[..1], &samples);
    assert_eq!(problems, vec!["b.ico: missing from the cpp run".to_string()]);
    let mut extra = both.clone();
    extra.push(picture("c.jpg", 4, 4, 9));
    let (_, problems) = rr::compare_runs(&extra, &both, &samples);
    assert_eq!(problems, vec!["c.jpg: in the rust run but not a sample".to_string()]);
}

#[test]
fn test_compare_runs_fails_when_cpp_decoded_nothing() {
    let none = vec![refused("a.jpg"), refused("b.ico")];
    let (_, problems) = rr::compare_runs(&none, &none, &names(&["a.jpg", "b.ico"]));
    assert_eq!(
        problems,
        vec!["the C++ run decoded no picture: the page or the server failed".to_string()]
    );
}

#[test]
fn test_base64_decodes_what_btoa_writes() {
    assert_eq!(rr::base64_decode(""), Some(Vec::new()));
    assert_eq!(rr::base64_decode("AA=="), Some(vec![0]));
    assert_eq!(rr::base64_decode("AAE="), Some(vec![0, 1]));
    assert_eq!(rr::base64_decode("/+8A"), Some(vec![255, 239, 0]));
    assert_eq!(rr::base64_decode("AAE"), None);
    assert_eq!(rr::base64_decode("A=AA"), None);
    assert_eq!(rr::base64_decode("AA==AAAA"), None);
    assert_eq!(rr::base64_decode("AA*A"), None);
}

#[test]
fn test_the_line_counts_the_pictures_that_differ() {
    assert_eq!(
        rr::differing_line(&[true, false, true]),
        "2 of 3 picture(s) differ between the two runs (a pixel differs at all)"
    );
    assert_eq!(
        rr::differing_line(&[false, false]),
        "NOTE: the two runs gave the same pixels for every picture: check that the switches reach the browser"
    );
}

#[test]
fn test_brotli_needs_the_right_length_and_hash() {
    let good = rr::Brotli {
        ok: true,
        length: 12,
        hash: 0x1234_5678,
        ms: 1.0,
    };
    assert_eq!(
        rr::brotli_problems("rust", &good, 12, 0x1234_5678),
        Vec::<String>::new()
    );
    let mut wrong_length = good.clone();
    wrong_length.length = 13;
    let found = rr::brotli_problems("rust", &wrong_length, 12, 0x1234_5678);
    assert_eq!(found.len(), 1);
    assert!(found[0].contains("13"), "{found:?}");
    let mut wrong_hash = good.clone();
    wrong_hash.hash = 0x1234_5679;
    let found = rr::brotli_problems("cpp", &wrong_hash, 12, 0x1234_5678);
    assert_eq!(found.len(), 1);
    assert!(found[0].contains("hash"), "{found:?}");
}

#[test]
fn test_fnv1a_known_values() {
    assert_eq!(rr::fnv1a(b""), 0x811c_9dc5);
    assert_eq!(rr::fnv1a(b"a"), 0xe40c_292c);
}

fn make_samples(names: &[&str]) -> TempDir {
    let temp = TempDir::new("rust-readers-samples-").unwrap();
    for name in names {
        std::fs::write(temp.path().join(name), b"x").unwrap();
    }
    temp
}

#[test]
fn test_the_samples_folder_holds_pictures_and_the_brotli_pair() {
    let temp = make_samples(&["a.jpg", "b.ico", "sample.br", "sample.txt"]);
    let samples = rr::check_samples(temp.path()).unwrap();
    assert_eq!(
        samples.pictures,
        vec![
            ("a.jpg".to_string(), "image/jpeg".to_string()),
            ("b.ico".to_string(), "image/x-icon".to_string())
        ]
    );
    assert_eq!(
        samples.brotli.file_name().and_then(|name| name.to_str()),
        Some("sample.br")
    );
    assert_eq!(
        samples.text.file_name().and_then(|name| name.to_str()),
        Some("sample.txt")
    );
}

#[test]
fn test_each_missing_kind_of_sample_is_refused_and_named() {
    let no_jpeg = make_samples(&["b.ico", "sample.br", "sample.txt"]);
    let error = rr::check_samples(no_jpeg.path()).unwrap_err();
    assert!(error.contains("JPEG"), "{error}");

    let no_ico = make_samples(&["a.jpeg", "sample.br", "sample.txt"]);
    let error = rr::check_samples(no_ico.path()).unwrap_err();
    assert!(error.contains("ICO"), "{error}");

    let no_brotli = make_samples(&["a.jpg", "b.ico", "sample.txt"]);
    let error = rr::check_samples(no_brotli.path()).unwrap_err();
    assert!(error.contains("sample.br"), "{error}");

    let no_text = make_samples(&["a.jpg", "b.ico", "sample.br"]);
    let error = rr::check_samples(no_text.path()).unwrap_err();
    assert!(error.contains("sample.txt"), "{error}");

    let empty = make_samples(&[]);
    let error = rr::check_samples(empty.path()).unwrap_err();
    for kind in ["JPEG", "ICO", "sample.br", "sample.txt"] {
        assert!(error.contains(kind), "{kind} missing from {error}");
    }
}

#[test]
fn test_features_are_added_to_the_same_switch() {
    let mut args = vec!["--disable-features=CalculateNativeWinOcclusion".to_string()];
    rr::add_feature_switch(&mut args, "--disable-features", &["A", "B"]);
    assert_eq!(
        args,
        vec!["--disable-features=CalculateNativeWinOcclusion,A,B".to_string()]
    );
    let mut args = vec!["--mute-audio".to_string()];
    rr::add_feature_switch(&mut args, "--enable-features", &["A", "B"]);
    assert_eq!(
        args,
        vec!["--mute-audio".to_string(), "--enable-features=A,B".to_string()]
    );
}

#[test]
fn test_a_run_without_proof_of_its_switch_is_a_problem() {
    let all = ["A", "B"];
    let line = |args: &[&str]| args.iter().map(|a| a.to_string()).collect::<Vec<String>>();
    assert_eq!(
        rr::switch_problem(
            "rust",
            Some(&line(&["x", "--enable-features=A,B"])),
            "--enable-features",
            "--disable-features",
            &all
        ),
        None
    );
    assert_eq!(
        rr::switch_problem(
            "rust",
            Some(&line(&["--enable-features=Z", "--enable-features=B,A"])),
            "--enable-features",
            "--disable-features",
            &all
        ),
        None
    );
    let lacking = rr::switch_problem(
        "cpp",
        Some(&line(&["--disable-features=A"])),
        "--disable-features",
        "--enable-features",
        &all,
    )
    .unwrap();
    assert!(lacking.contains("lacks B"), "{lacking}");
    let without = rr::switch_problem(
        "cpp",
        Some(&line(&["--enable-features=A,B"])),
        "--disable-features",
        "--enable-features",
        &all,
    )
    .unwrap();
    assert!(without.contains("ran without --disable-features"), "{without}");
    let none = rr::switch_problem("rust", None, "--enable-features", "--disable-features", &all).unwrap();
    assert!(none.contains("proves nothing"), "{none}");
}

#[test]
fn test_the_other_switch_may_not_name_the_features() {
    let all = ["A", "B"];
    let line = |args: &[&str]| args.iter().map(|a| a.to_string()).collect::<Vec<String>>();
    let crossed = rr::switch_problem(
        "rust",
        Some(&line(&["--enable-features=A,B", "--disable-features=Occlusion,B"])),
        "--enable-features",
        "--disable-features",
        &all,
    )
    .unwrap();
    assert_eq!(
        crossed,
        "rust: --disable-features of the browser names B, so the run proves nothing"
    );
    assert_eq!(
        rr::switch_problem(
            "rust",
            Some(&line(&[
                "--enable-features=A,B",
                "--disable-features=CalculateNativeWinOcclusion"
            ])),
            "--enable-features",
            "--disable-features",
            &all,
        ),
        None
    );
}
