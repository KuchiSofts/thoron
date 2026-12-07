// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The report the Linux checks print of their probe's results, as Python 3.12 ran it, for every shape a broken
//! probe can write: `linux-apt-repo-check` (notes cut at 150) and `linux-portable-lock-check` (at 160, then its
//! launcher note). Each case's answer was recorded with the Python lines themselves: what was printed, then the
//! last line of the traceback, or the problems counted.

use thoron_common::pyjson;

use crate::machine::report_steps;
use crate::portable_lock::report;

const CASES: &[(&str, &str, &str, &str)] = &[
    ("apt", "{\"problems\": {\"update\": [], \"install\": [\"no\", 3, null]}, \"notes\": {\"update\": \"fine\", \"install\": \"x\"}}", "PASS  update: fine\nFAIL  install: x\n      no\n      3\n      None\n", "failed 3"),
    ("lock", "{\"problems\": {\"update\": [], \"install\": [\"no\", 3, null]}, \"notes\": {\"update\": \"fine\", \"install\": \"x\"}}", "PASS  update: fine\nFAIL  install: x\n      no\n      3\n      None\n", "failed 3"),
    ("apt", "\"x\"", "", "AttributeError: 'str' object has no attribute 'get'"),
    ("lock", "\"x\"", "", "AttributeError: 'str' object has no attribute 'get'"),
    ("apt", "1", "", "AttributeError: 'int' object has no attribute 'get'"),
    ("lock", "1", "", "AttributeError: 'int' object has no attribute 'get'"),
    ("apt", "[]", "", "AttributeError: 'list' object has no attribute 'get'"),
    ("lock", "[]", "", "AttributeError: 'list' object has no attribute 'get'"),
    ("apt", "null", "", "AttributeError: 'NoneType' object has no attribute 'get'"),
    ("lock", "null", "", "AttributeError: 'NoneType' object has no attribute 'get'"),
    ("apt", "{\"problems\": [true, 0], \"notes\": [7]}", "", "AttributeError: 'list' object has no attribute 'items'"),
    ("lock", "{\"problems\": [true, 0], \"notes\": [7]}", "", "AttributeError: 'list' object has no attribute 'items'"),
    ("apt", "{\"problems\": false}", "", "AttributeError: 'bool' object has no attribute 'items'"),
    ("lock", "{\"problems\": false}", "", "AttributeError: 'bool' object has no attribute 'items'"),
    ("apt", "{\"problems\": {\"update\": false, \"install\": [\"a\"]}}", "PASS  update: \n", "TypeError: 'bool' object is not iterable"),
    ("lock", "{\"problems\": {\"update\": false, \"install\": [\"a\"]}}", "PASS  update: \n", "TypeError: 'bool' object is not iterable"),
    ("apt", "{\"problems\": {\"update\": 0}}", "PASS  update: \n", "TypeError: 'int' object is not iterable"),
    ("lock", "{\"problems\": {\"update\": 0}}", "PASS  update: \n", "TypeError: 'int' object is not iterable"),
    ("apt", "{\"problems\": {\"update\": 2.5}}", "FAIL  update: \n", "TypeError: 'float' object is not iterable"),
    ("lock", "{\"problems\": {\"update\": 2.5}}", "FAIL  update: \n", "TypeError: 'float' object is not iterable"),
    ("apt", "{\"problems\": {\"update\": null}}", "PASS  update: \n", "TypeError: 'NoneType' object is not iterable"),
    ("lock", "{\"problems\": {\"update\": null}}", "PASS  update: \n", "TypeError: 'NoneType' object is not iterable"),
    ("apt", "{\"problems\": {\"update\": \"abé\"}}", "FAIL  update: \n      a\n      b\n      é\n", "failed 3"),
    ("lock", "{\"problems\": {\"update\": \"abé\"}}", "FAIL  update: \n      a\n      b\n      é\n", "failed 3"),
    ("apt", "{\"problems\": {\"update\": {\"k\": 1, \"j\": 2}}}", "FAIL  update: \n      k\n      j\n", "failed 2"),
    ("lock", "{\"problems\": {\"update\": {\"k\": 1, \"j\": 2}}}", "FAIL  update: \n      k\n      j\n", "failed 2"),
    ("apt", "{\"problems\": {\"update\": []}, \"notes\": []}", "", "AttributeError: 'list' object has no attribute 'get'"),
    ("lock", "{\"problems\": {\"update\": []}, \"notes\": []}", "", "AttributeError: 'list' object has no attribute 'get'"),
    ("apt", "{\"problems\": {\"update\": []}, \"notes\": {\"update\": [1, \"a\", null]}}", "PASS  update: [1, 'a', None]\n", "failed 0"),
    ("lock", "{\"problems\": {\"update\": []}, \"notes\": {\"update\": [1, \"a\", null]}}", "PASS  update: [1, 'a', None]\n", "failed 0"),
    ("apt", "{\"problems\": {\"update\": []}, \"notes\": {\"update\": {\"k\": 1}}}", "", "KeyError: slice(None, 150, None)"),
    ("lock", "{\"problems\": {\"update\": []}, \"notes\": {\"update\": {\"k\": 1}}}", "", "KeyError: slice(None, 160, None)"),
    ("apt", "{\"problems\": {\"update\": []}, \"notes\": {\"update\": null}}", "", "TypeError: 'NoneType' object is not subscriptable"),
    ("lock", "{\"problems\": {\"update\": []}, \"notes\": {\"update\": null}}", "", "TypeError: 'NoneType' object is not subscriptable"),
    ("apt", "{\"problems\": {\"update\": []}, \"notes\": {\"update\": 3}}", "", "TypeError: 'int' object is not subscriptable"),
    ("lock", "{\"problems\": {\"update\": []}, \"notes\": {\"update\": 3}}", "", "TypeError: 'int' object is not subscriptable"),
    ("apt", "{\"problems\": {\"update\": []}, \"notes\": {\"update\": true}}", "", "TypeError: 'bool' object is not subscriptable"),
    ("lock", "{\"problems\": {\"update\": []}, \"notes\": {\"update\": true}}", "", "TypeError: 'bool' object is not subscriptable"),
    ("apt", "{\"problems\": {\"update\": [\"x\"]}, \"notes\": {\"update\": \"nnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnn\"}}", "FAIL  update: nnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnn\n      x\n", "failed 1"),
    ("lock", "{\"problems\": {\"update\": [\"x\"]}, \"notes\": {\"update\": \"nnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnn\"}}", "FAIL  update: nnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnn\n      x\n", "failed 1"),
    ("apt", "{\"problems\": {\"update\": [\"x\"]}, \"notes\": {\"update\": [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27, 28, 29, 30, 31, 32, 33, 34, 35, 36, 37, 38, 39, 40, 41, 42, 43, 44, 45, 46, 47, 48, 49, 50, 51, 52, 53, 54, 55, 56, 57, 58, 59, 60, 61, 62, 63, 64, 65, 66, 67, 68, 69, 70, 71, 72, 73, 74, 75, 76, 77, 78, 79, 80, 81, 82, 83, 84, 85, 86, 87, 88, 89, 90, 91, 92, 93, 94, 95, 96, 97, 98, 99, 100, 101, 102, 103, 104, 105, 106, 107, 108, 109, 110, 111, 112, 113, 114, 115, 116, 117, 118, 119, 120, 121, 122, 123, 124, 125, 126, 127, 128, 129, 130, 131, 132, 133, 134, 135, 136, 137, 138, 139, 140, 141, 142, 143, 144, 145, 146, 147, 148, 149, 150, 151, 152, 153, 154, 155, 156, 157, 158, 159, 160, 161, 162, 163, 164, 165, 166, 167, 168, 169]}}", "FAIL  update: [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27, 28, 29, 30, 31, 32, 33, 34, 35, 36, 37, 38, 39, 40, 41, 42, 43, 44, 45, 46, 47, 48, 49, 50, 51, 52, 53, 54, 55, 56, 57, 58, 59, 60, 61, 62, 63, 64, 65, 66, 67, 68, 69, 70, 71, 72, 73, 74, 75, 76, 77, 78, 79, 80, 81, 82, 83, 84, 85, 86, 87, 88, 89, 90, 91, 92, 93, 94, 95, 96, 97, 98, 99, 100, 101, 102, 103, 104, 105, 106, 107, 108, 109, 110, 111, 112, 113, 114, 115, 116, 117, 118, 119, 120, 121, 122, 123, 124, 125, 126, 127, 128, 129, 130, 131, 132, 133, 134, 135, 136, 137, 138, 139, 140, 141, 142, 143, 144, 145, 146, 147, 148, 149]\n      x\n", "failed 1"),
    ("lock", "{\"problems\": {\"update\": [\"x\"]}, \"notes\": {\"update\": [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27, 28, 29, 30, 31, 32, 33, 34, 35, 36, 37, 38, 39, 40, 41, 42, 43, 44, 45, 46, 47, 48, 49, 50, 51, 52, 53, 54, 55, 56, 57, 58, 59, 60, 61, 62, 63, 64, 65, 66, 67, 68, 69, 70, 71, 72, 73, 74, 75, 76, 77, 78, 79, 80, 81, 82, 83, 84, 85, 86, 87, 88, 89, 90, 91, 92, 93, 94, 95, 96, 97, 98, 99, 100, 101, 102, 103, 104, 105, 106, 107, 108, 109, 110, 111, 112, 113, 114, 115, 116, 117, 118, 119, 120, 121, 122, 123, 124, 125, 126, 127, 128, 129, 130, 131, 132, 133, 134, 135, 136, 137, 138, 139, 140, 141, 142, 143, 144, 145, 146, 147, 148, 149, 150, 151, 152, 153, 154, 155, 156, 157, 158, 159, 160, 161, 162, 163, 164, 165, 166, 167, 168, 169]}}", "FAIL  update: [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27, 28, 29, 30, 31, 32, 33, 34, 35, 36, 37, 38, 39, 40, 41, 42, 43, 44, 45, 46, 47, 48, 49, 50, 51, 52, 53, 54, 55, 56, 57, 58, 59, 60, 61, 62, 63, 64, 65, 66, 67, 68, 69, 70, 71, 72, 73, 74, 75, 76, 77, 78, 79, 80, 81, 82, 83, 84, 85, 86, 87, 88, 89, 90, 91, 92, 93, 94, 95, 96, 97, 98, 99, 100, 101, 102, 103, 104, 105, 106, 107, 108, 109, 110, 111, 112, 113, 114, 115, 116, 117, 118, 119, 120, 121, 122, 123, 124, 125, 126, 127, 128, 129, 130, 131, 132, 133, 134, 135, 136, 137, 138, 139, 140, 141, 142, 143, 144, 145, 146, 147, 148, 149, 150, 151, 152, 153, 154, 155, 156, 157, 158, 159]\n      x\n", "failed 1"),
    ("apt", "{\"problems\": {\"update\": [\"x\"]}, \"notes\": {\"launcher\": \"the end\\nof it\"}}", "FAIL  update: \n      x\n", "failed 1"),
    ("lock", "{\"problems\": {\"update\": [\"x\"]}, \"notes\": {\"launcher\": \"the end\\nof it\"}}", "FAIL  update: \n      x\nlauncher output (end):\nthe end\nof it\n", "failed 1"),
    ("apt", "{\"problems\": {\"update\": [\"x\"]}, \"notes\": {\"launcher\": [1]}}", "FAIL  update: \n      x\n", "failed 1"),
    ("lock", "{\"problems\": {\"update\": [\"x\"]}, \"notes\": {\"launcher\": [1]}}", "FAIL  update: \n      x\n", "TypeError: can only concatenate str (not \"list\") to str"),
    ("apt", "{\"problems\": {\"update\": [\"x\"]}, \"notes\": {\"launcher\": 5}}", "FAIL  update: \n      x\n", "failed 1"),
    ("lock", "{\"problems\": {\"update\": [\"x\"]}, \"notes\": {\"launcher\": 5}}", "FAIL  update: \n      x\n", "TypeError: can only concatenate str (not \"int\") to str"),
    ("apt", "{\"problems\": {\"update\": [\"x\"]}, \"notes\": {\"launcher\": \"\"}}", "FAIL  update: \n      x\n", "failed 1"),
    ("lock", "{\"problems\": {\"update\": [\"x\"]}, \"notes\": {\"launcher\": \"\"}}", "FAIL  update: \n      x\n", "failed 1"),
    ("apt", "{\"problems\": {}, \"notes\": \"s\"}", "", "failed 0"),
    ("lock", "{\"problems\": {}, \"notes\": \"s\"}", "", "failed 0"),
    ("apt", "{}", "", "failed 0"),
    ("lock", "{}", "", "failed 0"),
];

#[test]
fn test_every_shape_of_a_probe_s_results_is_reported_as_python_reported_it() {
    for &(check, doc, printed, last) in CASES {
        let found = pyjson::loads(doc).unwrap();
        let mut out = Vec::new();
        let done = if check == "apt" {
            report_steps(&found, 150, &mut out).map(|(failed, _)| failed)
        } else {
            report(&found, 0, &mut out)
        };
        let ended = match done {
            Ok(failed) => format!("failed {failed}"),
            Err(e) => e.line(),
        };
        assert_eq!(
            (String::from_utf8(out).unwrap().as_str(), ended.as_str()),
            (printed, last),
            "{check} {doc}"
        );
    }
}
