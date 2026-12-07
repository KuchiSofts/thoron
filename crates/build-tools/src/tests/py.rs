// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! What the programs do the way Python does (each answer checked against Python 3.12).

use crate::py;

#[test]
fn test_list2cmdline_as_python() {
    let args: Vec<String> = ["py", "-I", "C:\\a b\\setup.py", "x\"y", "", "end\\"]
        .iter()
        .map(|s| s.to_string())
        .collect();
    assert_eq!(py::list2cmdline(&args), r#"py -I "C:\a b\setup.py" x\"y "" end\"#);
}

#[test]
fn test_civil_time() {
    assert_eq!(py::civil(0), (1970, 1, 1, 0, 0, 0));
    assert_eq!(py::civil(951_782_400), (2000, 2, 29, 0, 0, 0));
    assert_eq!(py::civil(-1), (1969, 12, 31, 23, 59, 59));
    assert_eq!(py::utc_seconds(1.9999999), Some(2));
    assert_eq!(py::utc_seconds(-0.5), Some(-1));
    assert_eq!(py::utc_seconds(1e15), Some(1_000_000_000_000_000));
    assert_eq!(py::utc_seconds(1e19), None);
    assert_eq!(py::utc_seconds(f64::INFINITY), None);
}

/// `datetime.fromtimestamp(t, tz=timezone.utc)` on Windows: OSError outside -43200 to 32536850399 (Python 3.12).
#[cfg(windows)]
#[test]
fn test_utc_range_as_python_on_windows() {
    let message = |s| py::utc_range_error(s).map(|f| format!("{}: {}", f.name, f.message));
    assert_eq!(message(-43_200), None);
    assert_eq!(message(32_536_850_399), None);
    assert_eq!(
        message(-43_201).as_deref(),
        Some("OSError: [Errno 22] Invalid argument")
    );
    assert_eq!(
        message(32_536_850_400).as_deref(),
        Some("OSError: [Errno 22] Invalid argument")
    );
}

/// The same on Linux: the years 1 to 9999 only.
#[cfg(not(windows))]
#[test]
fn test_utc_range_as_python_on_linux() {
    let message = |s| py::utc_range_error(s).map(|f| format!("{}: {}", f.name, f.message));
    assert_eq!(message(-86_401), None);
    assert_eq!(message(253_402_300_799), None);
    assert_eq!(
        message(253_402_300_800).as_deref(),
        Some("ValueError: year 10000 is out of range")
    );
    assert_eq!(
        message(-62_135_596_801).as_deref(),
        Some("ValueError: year 0 is out of range")
    );
}
