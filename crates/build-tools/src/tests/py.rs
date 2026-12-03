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
}
