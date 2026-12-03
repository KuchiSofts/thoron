// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! What the Rust port adds: MD5 and GRIT's message IDs, the Python rules the tool's results depend on (checked
//! against what Python 3.12 gives), the patterns Rust's regex cannot read as Python does, and the GRIT child
//! process.

use super::fake_grit::FAKE_GRIT;
use super::fixtures::*;
use super::*;
use crate::edits::{spec, Pattern};
use crate::pytext::{ignore_case, py_re};
use crate::*;

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

#[test]
fn md5_gives_the_rfc_1321_test_suite() {
    let suite = [
        ("", "d41d8cd98f00b204e9800998ecf8427e"),
        ("a", "0cc175b9c0f1b6a831c399e269772661"),
        ("abc", "900150983cd24fb0d6963f7d28e17f72"),
        ("message digest", "f96b697d7cb7938d525a2f31aaf161d0"),
        ("abcdefghijklmnopqrstuvwxyz", "c3fcd3d76192e4007dfb496cca67e13b"),
        (
            "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789",
            "d174ab98d277d9f5a5611c2c9f419d9f",
        ),
        (
            "12345678901234567890123456789012345678901234567890123456789012345678901234567890",
            "57edf4a22be3c955ac49da2e2107b67a",
        ),
    ];
    for (text, digest) in suite {
        assert_eq!(hex(&md5(text.as_bytes())), digest, "{text:?}");
    }
    // the block edges: 55, 56 and 64 bytes need one or two blocks of padding
    for len in [55, 56, 63, 64, 65, 119, 120] {
        assert_eq!(md5(&vec![b'x'; len]).len(), 16);
    }
}

/// (message, meaning, FP.FingerPrint(message), tclib.GenerateMessageId(message, meaning)) as Python computes them
/// with GRIT's formula.
const GRIT_IDS: [(&str, &str, i64, &str); 9] = [
    ("", "", -3162216497309240828, "6061155539545534980"),
    ("About Thorium", "", -102255753053874793, "9121116283800901015"),
    ("About Thoron", "", -5355970071221729998, "3867401965633045810"),
    (
        "Saved from Thorium",
        "Folder for files saved from Thorium",
        -2043195868028344269,
        "3011555685246019814",
    ),
    (
        "Open folder",
        "Folder made by Thoron",
        -6420058620401582451,
        "5544013234948274783",
    ),
    (
        "\u{4ece} Thorium \u{4e2d}",
        "x",
        3136769156641589015,
        "8423132341355449954",
    ),
    (
        "BEGIN_LINKThorium warns youEND_LINK",
        "",
        -4857668538380613272,
        "4365703498474162536",
    ),
    (
        "Chromium",
        "A positive meaning",
        7337881442233988129,
        "6633745328578428217",
    ),
    ("Hello", "Chromium", -8423251567987060074, "8938122379969419598"),
];

#[test]
fn message_ids_are_grits() {
    for (message, meaning, fp, id) in GRIT_IDS {
        assert_eq!(fingerprint(message), fp, "{message:?}");
        assert_eq!(generate_message_id(message, meaning), id, "{message:?} {meaning:?}");
    }
}

#[test]
fn the_remap_with_grits_ids() {
    let messages = [
        Message {
            id: "9121116283800901015".into(),
            parts: vec![Part::Text("About Thorium".into())],
            meaning: String::new(),
        },
        Message {
            id: "4365703498474162536".into(),
            parts: vec![
                Part::Ph("BEGIN_LINK".into()),
                Part::Text("Thorium warns you".into()),
                Part::Ph("END_LINK".into()),
            ],
            meaning: String::new(),
        },
    ];
    let remap = compute_remap(&messages, &generate_message_id).unwrap();
    assert_eq!(
        remap,
        vec![
            ("9121116283800901015".to_string(), "3867401965633045810".to_string()),
            (
                "4365703498474162536".to_string(),
                generate_message_id("BEGIN_LINKThoron warns youEND_LINK", "")
            ),
        ]
    );
}

#[test]
fn whitespace_is_pythons() {
    let python: Vec<u32> = [
        0x9, 0xa, 0xb, 0xc, 0xd, 0x1c, 0x1d, 0x1e, 0x1f, 0x20, 0x85, 0xa0, 0x1680, 0x2000, 0x2001, 0x2002, 0x2003,
        0x2004, 0x2005, 0x2006, 0x2007, 0x2008, 0x2009, 0x200a, 0x2028, 0x2029, 0x202f, 0x205f, 0x3000,
    ]
    .to_vec();
    let spaces: Vec<u32> = (0..=0x10ffff)
        .filter_map(char::from_u32)
        .filter(|&c| is_space(c))
        .map(|c| c as u32)
        .collect();
    assert_eq!(spaces, python);
    let re = py_re(r"^\s$");
    let mut buf = [0u8; 4];
    let matched: Vec<u32> = (0..=0x10ffff)
        .filter_map(char::from_u32)
        .filter(|c| re.is_match(c.encode_utf8(&mut buf)))
        .map(|c| c as u32)
        .collect();
    assert_eq!(matched, python);
}

#[test]
fn word_characters_are_pythons() {
    for c in [
        'a', 'Z', '7', '_', '\u{e9}', '\u{663}', '\u{b2}', '\u{2163}', '\u{4ece}',
    ] {
        assert!(is_word(c), "{c:?}");
    }
    // a combining mark, the other connector punctuation, a dash, a space
    for c in ['\u{301}', '\u{203f}', '-', ' ', '.'] {
        assert!(!is_word(c), "{c:?}");
    }
    // `\bChromium\b` counts as Python's re does
    let counts = [
        ("Chromium\u{301} x", 1),
        ("x\u{203f}Chromium", 1),
        ("\u{e9}Chromium", 0),
        ("Chromium_", 0),
        ("(Chromium)", 1),
    ];
    for (text, n) in counts {
        let lines = format!("{text}\n").repeat(20);
        let problems = product_name_problems(&lines);
        assert_eq!(problems.len(), n, "{text:?}");
    }
}

#[test]
fn lines_are_split_as_python_does() {
    let text = "a\nb\r\nc\rd\x0be\x0cf\x1cg\x1dh\x1ei\u{85}j\u{2028}k\u{2029}l\x1fm";
    assert_eq!(
        splitlines(text, false),
        ["a", "b", "c", "d", "e", "f", "g", "h", "i", "j", "k", "l\x1fm"]
    );
    assert_eq!(splitlines("a\r\n\nb\r", true), ["a\r\n", "\n", "b\r"]);
    assert!(splitlines("", false).is_empty());
    assert_eq!(splitlines("\n", false), [""]);
}

#[test]
fn decode_errors_read_as_pythons() {
    let cases: [(&[u8], &str); 9] = [
        (b"ab\xff", "byte 0xff in position 2: invalid start byte"),
        (b"\xe2\x82\x28", "bytes in position 0-1: invalid continuation byte"),
        (b"ab\xe2\x82", "bytes in position 2-3: unexpected end of data"),
        (b"\xc3", "byte 0xc3 in position 0: unexpected end of data"),
        (b"\xe0\x80", "byte 0xe0 in position 0: invalid continuation byte"),
        (b"\xed\xa0\x80", "byte 0xed in position 0: invalid continuation byte"),
        (b"\xf5", "byte 0xf5 in position 0: invalid start byte"),
        (b"\xc0\x80", "byte 0xc0 in position 0: invalid start byte"),
        (b"\x80abc", "byte 0x80 in position 0: invalid start byte"),
    ];
    for (bytes, message) in cases {
        assert_eq!(
            decode(bytes.to_vec()),
            Err(format!("UnicodeDecodeError: 'utf-8' codec can't decode {message}"))
        );
    }
    assert_eq!(decode("Thor\u{e9}".as_bytes().to_vec()), Ok("Thor\u{e9}".to_string()));
}

#[test]
fn paths_are_written_as_pathlib_does() {
    let cases: &[(&str, &str)] = if cfg!(windows) {
        &[
            ("C:/x//y/./z/", "C:\\x\\y\\z"),
            ("", "."),
            ("./a", "a"),
            ("a/..", "a\\.."),
            ("//server/share/x", "\\\\server\\share\\x"),
            ("//server/share", "\\\\server\\share\\"),
            ("/a/b", "\\a\\b"),
            ("C:", "C:"),
            ("C:/", "C:\\"),
            ("a\\b/c", "a\\b\\c"),
            (".", "."),
        ]
    } else {
        &[
            ("//a", "//a"),
            ("///a", "/a"),
            ("a/./b/", "a/b"),
            ("", "."),
            ("/", "/"),
            ("./", "."),
        ]
    };
    for (text, path) in cases {
        assert_eq!(py_path(text), PathBuf::from(path), "{text:?}");
    }
    assert_eq!(py_join(Path::new("."), "a/b"), py_path("a/b"));
    assert_eq!(py_join(&py_path("x"), "."), py_path("x"));
}

#[test]
fn ignore_case_is_pythons() {
    let re = Regex::new(&ignore_case("thorium")).unwrap();
    for text in ["THOR\u{130}UM", "thor\u{131}um", "Thorium"] {
        assert!(re.is_match(text), "{text:?}");
    }
    assert!(!re.is_match("thor1um"));
    assert!(Regex::new(&ignore_case("pak")).unwrap().is_match("PA\u{212a}"));
    assert!(Regex::new(&ignore_case("shell")).unwrap().is_match("\u{17f}hell"));
}

fn forbid_hit(rel: &str, specs: &Specs, pattern: usize, text: &str) -> Option<String> {
    spec(specs, rel).forbid[pattern].search(text).map(str::to_string)
}

#[test]
fn patterns_with_a_lookaround_search_as_pythons() {
    let release = |text: &str| forbid_hit("chrome/installer/mini_installer/chrome.release", &EXE_EDITS, 0, text);
    let cases = [
        ("thorium.exe: x\n", Some("thorium.exe:")),
        ("# thorium: x\n", None),
        ("thoron.exe: x\n", None),
        ("Thoron_thorium.dll: x\n", Some("Thoron_thorium.dll:")),
        ("THORIUM.dll: x\n", Some("THORIUM.dll:")),
        ("thor no colon\nthoron: a\n", None),
        ("a\nthor_x: y\n", Some("thor_x:")),
        ("x: thorium\n", None),
        ("ok: 1\r\nthorON: 2\r\nathor: 3\r\n", Some("athor:")),
        ("thor", None),
        ("thoro: 1", Some("thoro:")),
    ];
    for (text, hit) in cases {
        assert_eq!(release(text).as_deref(), hit, "{text:?}");
    }
    let flags = |text: &str| forbid_hit("chrome/browser/thorium_flag_entries.h", &OVERLAY_EDITS, 1, text);
    for text in [
        "Thorium 2024",
        "Thorium Custom Icons",
        "Thorium's custom icons",
        "Thorium2024",
        "Thorium_X",
        "ThoriumOS",
    ] {
        assert_eq!(flags(text), None, "{text:?}");
    }
    for text in ["Thorium Turbo", "a Thorium's GPU", "Thorium"] {
        assert_eq!(flags(text).as_deref(), Some("Thorium"), "{text:?}");
    }
    // `(?=,)`: the SID prefix's strings must be followed by a comma
    let semicolon = INSTALL_MODES.replace("L\"924012148-\",", "L\"924012148-\";");
    let err = edit_install_modes(&semicolon).unwrap_err();
    assert!(
        err.0
            .ends_with("anchors not found exactly once: sandbox_sid_prefix (0 matches)"),
        "{}",
        err.0
    );
}

#[test]
fn word_boundaries_are_pythons() {
    let pak = |text: &str| forbid_hit("chrome/installer/linux/common/installer.py", &LINUX_EDITS, 0, text);
    let cases = [
        ("xpak_link", None),
        ("\u{e9} pak_link", Some("pak_link")),
        ("pak_link2", None),
        ("a.pak_link.b", Some("pak_link")),
        ("/pak\u{e9}", None),
        ("/pak\u{301}", Some("/pak")),
        ("/paks", None),
        ("/pak/", Some("/pak")),
        ("the \"pak\" and /pak", Some("\"pak\"")),
        ("content_shell then /pak", Some("content_shell")),
    ];
    for (text, hit) in cases {
        assert_eq!(pak(text).as_deref(), hit, "{text:?}");
    }
    let info = |text: &str| {
        forbid_hit(
            "chrome/installer/linux/common/chromium-browser.info",
            &LINUX_EDITS,
            0,
            text,
        )
    };
    let cases = [
        ("/opt/thorium", Some("/thorium")),
        ("/thoriumx", None),
        ("/thorium-browser", Some("/thorium")),
        ("x/thorium_y", None),
        ("mail alex313031@x", Some("alex313031@")),
        ("/thorium\u{301}", Some("/thorium")),
    ];
    for (text, hit) in cases {
        assert_eq!(info(text).as_deref(), hit, "{text:?}");
    }
    assert!(matches!(
        spec(&EXE_EDITS, "chrome/installer/mini_installer/chrome.release").forbid[0],
        Pattern::Find(_)
    ));
}

#[test]
fn the_summary_is_printed_as_json_dumps_does() {
    let summary = Summary {
        string_files: 2,
        replacements: 4,
        translation_ids_remapped: 1,
        icons: 35,
        files_changed: 102,
        dry_run: false,
    };
    assert_eq!(
        summary.to_json(),
        "{\n  \"strings\": {\n    \"files\": 2,\n    \"replacements\": 4\n  },\n  \"translation_ids_remapped\": 1,\n  \
         \"icons\": 35,\n  \"files_changed\": 102,\n  \"dry_run\": false\n}"
    );
}

/// Python as the tool runs it, if this computer has it (the GRIT tests need it).
fn python() -> Option<Vec<String>> {
    let python = python_command();
    let ok = std::process::Command::new(&python[0])
        .args(&python[1..])
        .args(["-c", "pass"])
        .output()
        .is_ok_and(|out| out.status.success());
    ok.then_some(python)
}

fn fake_grit(src: &Path) {
    for (rel, text) in FAKE_GRIT {
        write_bytes(&src.join(rel), text.as_bytes());
    }
}

#[test]
fn grit_runs_as_a_child_process() {
    let Some(python) = python() else {
        eprintln!("no Python on this computer: the GRIT child process is not tested");
        return;
    };
    let tmp = Temp::new("grit");
    let src = tmp.0.join("src");
    fs::create_dir_all(&src).unwrap();
    // without GRIT the import fails as it did in the Python tool
    match grit::Grit::start(&python, &src).unwrap() {
        Err(problem) => assert_eq!(problem, "No module named 'grit'"),
        Ok(_) => panic!("GRIT imported from nowhere"),
    }
    fake_grit(&src);
    // one child for every GRD file, as the Python tool had one interpreter
    let mut grit = grit::Grit::start(&python, &src).unwrap().unwrap();
    // a folder name outside ASCII travels in the request
    let grd = src.join("chrome/app/\u{fc}/x.grd");
    write_bytes(
        &grd,
        "<message name=\"IDS_A\">About Thorium</message>\n\
         <message name=\"IDS_B\" meaning=\"Folder made by Thorium\">Open folder</message>\n\
         <message name=\"IDS_C\"><ph name=\"BEGIN_LINK\">&lt;a&gt;</ph>Thorium \u{4ece} \u{1f600}\"\\<ph name=\"END_LINK\">x</ph></message>\n"
            .as_bytes(),
    );
    let grit::Answer::Messages(messages) = grit.messages(&grd).unwrap() else {
        panic!("no messages");
    };
    let third = "Thorium \u{4ece} \u{1f600}\"\\";
    assert_eq!(
        messages,
        vec![
            Message {
                id: generate_message_id("About Thorium", ""),
                parts: vec![Part::Text("About Thorium".into())],
                meaning: String::new(),
            },
            Message {
                id: generate_message_id("Open folder", "Folder made by Thorium"),
                parts: vec![Part::Text("Open folder".into())],
                meaning: "Folder made by Thorium".into(),
            },
            Message {
                id: generate_message_id(&format!("BEGIN_LINK{third}END_LINK"), ""),
                parts: vec![
                    Part::Ph("BEGIN_LINK".into()),
                    Part::Text(third.into()),
                    Part::Ph("END_LINK".into())
                ],
                meaning: String::new(),
            },
        ]
    );
    // GRIT's own error stops the run as it stopped the Python tool; an ImportError is a problem of the run
    write_bytes(&grd, b"raise_error");
    assert_eq!(
        grit.messages(&grd).err(),
        Some(Failure::Crash("ValueError: a GRIT error".into()))
    );
    write_bytes(&grd, b"import_missing");
    assert!(matches!(
        grit.messages(&grd).unwrap(),
        grit::Answer::Problem(p) if p == "No module named 'grit.no_such_module'"
    ));
    drop(grit);
    // no Python: a problem of the run too
    let missing = vec!["thoron-no-such-python".to_string()];
    assert!(matches!(
        grit::Grit::start(&missing, &src).unwrap(),
        Err(p) if p.starts_with("cannot start thoron-no-such-python for the tree's GRIT: ")
    ));
}
