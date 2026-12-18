// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The tests of `thoron-qa-browser rust-readers-check`: the comparison of the two runs, the Brotli check, the
//! samples folder and the hash, without a browser.

use thoron_common::python::TempDir;

use crate::rust_readers_check as rr;

fn cell(value: f64) -> [f64; 4] {
    [value, value, value, 255.0]
}

fn picture(name: &str, width: u32, height: u32, cells: Vec<[f64; 4]>) -> rr::Picture {
    rr::Picture {
        name: name.to_string(),
        decoded: true,
        width,
        height,
        ms: 1.0,
        cells,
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
    }
}

#[test]
fn test_the_same_picture_passes() {
    let left = picture("a.jpg", 10, 10, vec![cell(10.0), cell(20.0)]);
    let right = left.clone();
    let comparison = rr::compare_picture(&left, &right);
    assert_eq!(comparison.problems, Vec::<String>::new());
    assert_eq!(comparison.largest, Some(0.0));
    assert!(!comparison.differs);
}

#[test]
fn test_a_picture_only_cpp_decodes_fails_and_is_named() {
    let comparison = rr::compare_picture(&refused("broken.jpg"), &picture("broken.jpg", 10, 10, vec![cell(10.0)]));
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
    let rust = picture("a.jpeg", 10, 10, vec![cell(10.0)]);
    let cpp = picture("a.jpeg", 12, 10, vec![cell(10.0)]);
    let comparison = rr::compare_picture(&rust, &cpp);
    assert_eq!(comparison.problems.len(), 1);
    assert!(
        comparison.problems[0].contains("sizes differ"),
        "{:?}",
        comparison.problems
    );
    assert!(comparison.problems[0].contains("a.jpeg"), "{:?}", comparison.problems);
}

#[test]
fn test_a_cell_difference_of_two_passes_and_2_1_fails() {
    let cpp = picture("a.jpg", 10, 10, vec![[100.0, 100.0, 100.0, 255.0]]);
    let mut rust = cpp.clone();
    rust.cells[0][0] = 102.0;
    let passes = rr::compare_picture(&rust, &cpp);
    assert_eq!(passes.problems, Vec::<String>::new());
    assert_eq!(passes.largest, Some(2.0));
    rust.cells[0][0] = 102.1;
    let fails = rr::compare_picture(&rust, &cpp);
    assert_eq!(fails.problems.len(), 1);
    assert!(fails.problems[0].contains("a.jpg"), "{:?}", fails.problems);
    assert!(fails.largest.is_some_and(|largest| largest > rr::MAX_CELL_DIFFERENCE));
}

#[test]
fn test_a_mirrored_picture_fails() {
    let cells = vec![
        [0.0, 0.0, 0.0, 255.0],
        [100.0, 50.0, 25.0, 255.0],
        [200.0, 150.0, 175.0, 255.0],
        [255.0, 255.0, 255.0, 255.0],
    ];
    let mirrored = vec![cells[1], cells[0], cells[3], cells[2]];
    let rust = picture("m.ico", 2, 2, cells);
    let cpp = picture("m.ico", 2, 2, mirrored);
    let comparison = rr::compare_picture(&rust, &cpp);
    assert_eq!(comparison.problems.len(), 1);
    assert!(comparison.problems[0].contains("m.ico"), "{:?}", comparison.problems);
    assert!(comparison.differs);
}

#[test]
fn test_grids_of_different_lengths_fail() {
    let rust = picture("a.jpg", 10, 10, vec![cell(10.0)]);
    let cpp = picture("a.jpg", 10, 10, vec![cell(10.0), cell(20.0)]);
    let comparison = rr::compare_picture(&rust, &cpp);
    assert_eq!(comparison.problems.len(), 1);
    assert!(
        comparison.problems[0].contains("different lengths"),
        "{:?}",
        comparison.problems
    );
    assert!(comparison.differs);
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
    let comparison = rr::compare_picture(&picture("new.jpg", 10, 10, vec![cell(10.0)]), &refused("new.jpg"));
    assert_eq!(comparison.problems, Vec::<String>::new());
    assert_eq!(comparison.largest, None);
    assert!(comparison.differs);
}

#[test]
fn test_the_line_counts_the_pictures_that_differ() {
    assert_eq!(
        rr::differing_line(&[true, false, true]),
        "2 of 3 picture(s) differ between the two runs (largest cell difference above 0)"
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
            &all
        ),
        None
    );
    assert_eq!(
        rr::switch_problem(
            "rust",
            Some(&line(&["--enable-features=Z", "--enable-features=B,A"])),
            "--enable-features",
            &all
        ),
        None
    );
    let lacking = rr::switch_problem(
        "cpp",
        Some(&line(&["--disable-features=A"])),
        "--disable-features",
        &all,
    )
    .unwrap();
    assert!(lacking.contains("lacks B"), "{lacking}");
    let without = rr::switch_problem(
        "cpp",
        Some(&line(&["--enable-features=A,B"])),
        "--disable-features",
        &all,
    )
    .unwrap();
    assert!(without.contains("ran without --disable-features"), "{without}");
    let none = rr::switch_problem("rust", None, "--enable-features", &all).unwrap();
    assert!(none.contains("proves nothing"), "{none}");
}
