// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! Where a person can still read "Thorium" in a build: the offline check (ROADMAP B.3).
//! The Python tests of `thoron-identity-check`.

use super::{run_cli, Temp};
use crate::identity_check as ic;
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

fn utf16(text: &str) -> Vec<u8> {
    text.encode_utf16().flat_map(u16::to_le_bytes).collect()
}

fn pad4(n: usize) -> usize {
    (4 - n % 4) % 4
}

/// A version resource with the given named texts.
fn make_version(strings: &[(&str, &str)]) -> Vec<u8> {
    fn node(key: &str, value: &[u8], children: &[u8], text: bool) -> Vec<u8> {
        let head = 6 + 2 * (key.encode_utf16().count() + 1);
        let body = if children.is_empty() {
            value.to_vec()
        } else {
            [value, &vec![0; pad4(value.len())], children].concat()
        };
        let size = if text { value.len() / 2 } else { value.len() };
        let mut out = Vec::new();
        out.extend(((head + pad4(head) + body.len()) as u16).to_le_bytes());
        out.extend((size as u16).to_le_bytes());
        out.extend(u16::from(text).to_le_bytes());
        out.extend(utf16(&format!("{key}\0")));
        out.extend(vec![0; pad4(head)]);
        out.extend(body);
        out
    }
    let mut entries = Vec::new();
    for (key, value) in strings {
        let entry = node(key, &utf16(&format!("{value}\0")), &[], true);
        let pad = pad4(entry.len());
        entries.extend(entry);
        entries.extend(vec![0; pad]);
    }
    let info = node("StringFileInfo", &[], &node("040904b0", &[], &entries, false), false);
    node("VS_VERSION_INFO", &[0; 52], &info, false)
}

/// One block of a string table: (block number, bytes).
fn make_strings(first_number: usize, texts: &[&str]) -> (i64, Vec<u8>) {
    let mut slots: Vec<&str> = vec![""; first_number % 16];
    slots.extend(texts);
    slots.resize(16, "");
    let mut blob = Vec::new();
    for t in slots {
        blob.extend((t.encode_utf16().count() as u16).to_le_bytes());
        blob.extend(utf16(t));
    }
    ((first_number / 16 + 1) as i64, blob)
}

/// A resource's type or name: a number or a text.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Key {
    // texts sort before numbers, as the Python helper's (isinstance(k, int), k) does
    Text(String),
    Id(u32),
}

fn id(n: u32) -> Key {
    Key::Id(n)
}

fn text(t: &str) -> Key {
    Key::Text(t.to_string())
}

/// A minimal 64-bit program file with resources: (type, name, bytes).
fn make_pe(resources: &[(Key, Key, Vec<u8>)]) -> Vec<u8> {
    let mut by_type: BTreeMap<Key, BTreeMap<Key, Vec<u8>>> = BTreeMap::new();
    for (kind, name, blob) in resources {
        by_type
            .entry(kind.clone())
            .or_default()
            .insert(name.clone(), blob.clone());
    }
    let kinds: Vec<&Key> = by_type.keys().collect();
    let leaves: Vec<(&Key, &Key, &Vec<u8>)> = kinds
        .iter()
        .flat_map(|kind| by_type[*kind].iter().map(move |(name, blob)| (*kind, name, blob)))
        .collect();
    let mut type_at = Vec::new();
    let mut pos = 16 + 8 * kinds.len();
    for kind in &kinds {
        type_at.push(pos);
        pos += 16 + 8 * by_type[*kind].len();
    }
    let (leaf_at, entry_at) = (pos, pos + 24 * leaves.len());
    let text_at = entry_at + 16 * leaves.len();
    let mut texts = Vec::new();
    let mut text_pos: BTreeMap<String, usize> = BTreeMap::new();
    let named: Vec<&String> = kinds
        .iter()
        .filter_map(|k| match k {
            Key::Text(t) => Some(t),
            Key::Id(_) => None,
        })
        .chain(leaves.iter().filter_map(|(_, n, _)| match n {
            Key::Text(t) => Some(t),
            Key::Id(_) => None,
        }))
        .collect();
    for key in named {
        if !text_pos.contains_key(key) {
            text_pos.insert(key.clone(), text_at + texts.len());
            texts.extend((key.encode_utf16().count() as u16).to_le_bytes());
            texts.extend(utf16(key));
        }
    }
    let data_at = (text_at + texts.len() + 3) & !3;
    let (rva, raw) = (0x1000usize, 0x200usize);
    let directory = |entries: &[(&Key, usize)]| -> Vec<u8> {
        let named = entries.iter().filter(|(k, _)| matches!(k, Key::Text(_))).count();
        let mut out = vec![0u8; 12];
        out.extend((named as u16).to_le_bytes());
        out.extend(((entries.len() - named) as u16).to_le_bytes());
        for (key, target) in entries {
            let name = match key {
                Key::Text(t) => 0x8000_0000 | text_pos[t] as u32,
                Key::Id(n) => *n,
            };
            out.extend(name.to_le_bytes());
            out.extend((*target as u32).to_le_bytes());
        }
        out
    };
    let top: Vec<(&Key, usize)> = kinds
        .iter()
        .enumerate()
        .map(|(i, k)| (*k, 0x8000_0000 | type_at[i]))
        .collect();
    let mut section = directory(&top);
    let mut index = 0;
    for kind in &kinds {
        let mut entries = Vec::new();
        for name in by_type[*kind].keys() {
            entries.push((name, 0x8000_0000 | (leaf_at + 24 * index)));
            index += 1;
        }
        section.extend(directory(&entries));
    }
    let language = id(1033);
    for i in 0..leaves.len() {
        section.extend(directory(&[(&language, entry_at + 16 * i)]));
    }
    let mut blobs = Vec::new();
    for (_, _, blob) in &leaves {
        section.extend(((rva + data_at + blobs.len()) as u32).to_le_bytes());
        section.extend((blob.len() as u32).to_le_bytes());
        section.extend([0u8; 8]);
        blobs.extend(blob.iter());
        blobs.extend(vec![0; pad4(blob.len())]);
    }
    section.extend(texts);
    section.resize(data_at, 0);
    section.extend(blobs);
    let mut head = vec![0u8; raw];
    head[..2].copy_from_slice(b"MZ");
    head[0x3C..0x40].copy_from_slice(&0x80u32.to_le_bytes());
    head[0x80..0x84].copy_from_slice(b"PE\0\0");
    let file_header = [
        &0x8664u16.to_le_bytes()[..],
        &1u16.to_le_bytes(),
        &[0; 12],
        &240u16.to_le_bytes(),
        &0x22u16.to_le_bytes(),
    ]
    .concat();
    head[0x84..0x84 + 20].copy_from_slice(&file_header);
    head[0x98..0x9A].copy_from_slice(&0x20Bu16.to_le_bytes());
    let dir = 0x98 + 112 + 16;
    head[dir..dir + 4].copy_from_slice(&(rva as u32).to_le_bytes());
    head[dir + 4..dir + 8].copy_from_slice(&(section.len() as u32).to_le_bytes());
    let table = 0x98 + 240;
    head[table..table + 5].copy_from_slice(b".rsrc");
    for (i, value) in [section.len(), rva, section.len(), raw].iter().enumerate() {
        head[table + 8 + 4 * i..table + 12 + 4 * i].copy_from_slice(&(*value as u32).to_le_bytes());
    }
    [head, section].concat()
}

/// A resource pack (format 5) with the given entries.
fn make_pak(entries: &[(u16, Vec<u8>)]) -> Vec<u8> {
    let mut sorted = entries.to_vec();
    sorted.sort_by_key(|(n, _)| *n);
    let start = 12 + 6 * (sorted.len() + 1);
    let (mut index, mut body) = (Vec::new(), Vec::new());
    for (number, data) in &sorted {
        index.extend(number.to_le_bytes());
        index.extend(((start + body.len()) as u32).to_le_bytes());
        body.extend(data);
    }
    index.extend(0u16.to_le_bytes());
    index.extend(((start + body.len()) as u32).to_le_bytes());
    let mut out = 5u32.to_le_bytes().to_vec();
    out.extend([1, 0, 0, 0]);
    out.extend((sorted.len() as u16).to_le_bytes());
    out.extend(0u16.to_le_bytes());
    [out, index, body].concat()
}

/// `gzip.compress(data, mtime=0)`.
fn gzip(data: &[u8]) -> Vec<u8> {
    thoron_common::deflate::gzip(data)
}

const CASES: [(&str, &[&str]); 6] = [
    (
        "seen",
        &[
            "About Thorium",
            "Do you want to install Thorium?",
            "<h1>Thorium URLs</h1>",
            "Thorium Rectangular Tabs UI",
            "Thoriumin asetukset",
            "Thorium-Profil",
            "ku-Thorium.",
            "从Thorium中移除",
            "This Thorium flag is enabled by default.",
            "https://thorium.rocks/welcome/",
            "href=\"https://github.com/Alex313031/thorium\">$i18n{company}</a>",
            "ThoriumOS could not save Thorium data",
            "Enable Experimental Thorium 2024 (Th24) UI",
            "Disable Thorium Custom Icons",
            "instead of Thorium's custom icons throughout the browser UI.",
        ],
    ),
    ("unsorted", &["https://thorium.rocks/optimizations", "Thorium/Thorium"]),
    (
        "identity",
        &[
            "Software\\Thorium",
            "Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\Thorium",
            "SOFTWARE\\Thorium\\NativeMessagingHosts",
        ],
    ),
    (
        "kept",
        &[
            "Thoron is an independent browser by KuchiSofts, based on Thorium by Alex313031 and Chromium by The \
             Chromium Authors. It is not affiliated with or endorsed by the Thorium project or Google.",
            "<title>Thorium Authors</title>",
            "<span class=\"title\">Thorium</span>",
            "here</a>. Thorium source code is available <a href=\"x\">here</a>",
            "https://github.com/Alex313031/Thorium",
        ],
    ),
    (
        "chromeos",
        &["Restart ThoriumOS", "ThoriumVox", "ThoriumOS-Einstellungen"],
    ),
    (
        "internal",
        &[
            "thorium",
            "thorium-2024",
            "kStarThoriumIcon",
            "Thorium2024",
            "images/hazard_thorium.svg",
            "text/thorium_version.txt",
            "THORIUM_DEBUG",
            "IDR_THORIUM_FOLDER_CLOSED",
            "disable-thorium-icons",
            "Use thorium:// for internal URLs",
            ":host-context([thorium-2024]){border-radius:4px}",
            "$i18n{thorium2024} $i18n{webuiRefresh2026}",
            "getBoolean(\"thoriumInternalUrlSchemeBranding\")",
            "no name in here",
        ],
    ),
];

#[test]
fn test_the_browser_a_profile_is_imported_from_keeps_its_name_only_in_a_program_s_own_strings() {
    let item = |file: &str, place: &str, text: &str| ic::Found {
        file: file.into(),
        place: place.into(),
        text: text.into(),
        class: "",
    };
    // the importer's two texts, as a Windows library and a Linux program hold them
    assert!(ic::imported_from(&item(
        "160.0.8195.1901/chrome.dll",
        "text",
        "Thorium"
    )));
    assert!(ic::imported_from(&item(
        "160.0.8195.1901/chrome.dll",
        "text",
        "Thorium\\User Data"
    )));
    assert!(ic::imported_from(&item("thoron", "text", " Thorium ")));
    // the same word where a person reads the product's name is not the importer's
    assert!(!ic::imported_from(&item("resources.pak", "entry 12", "Thorium")));
    assert!(!ic::imported_from(&item(
        "thoron.exe",
        "properties: ProductName",
        "Thorium"
    )));
    assert!(!ic::imported_from(&item("thoron.exe", "string 7", "Thorium")));
    assert!(!ic::imported_from(&item("locales/en-US.pak", "text", "Thorium")));
    // nor is it the importer's in a program the importer is not built into
    for file in [
        "thoron.exe",
        "160.0.8195.1901/chrome_elf.dll",
        "160.0.8195.1901/Installer/setup.exe",
        "thoron_update",
    ] {
        assert!(!ic::imported_from(&item(file, "text", ic::IMPORTED_FROM[0])), "{file}");
    }
    // and only the whole text: a sentence with the name in it is judged as before
    assert!(!ic::imported_from(&item(
        "160.0.8195.1901/chrome.dll",
        "text",
        "Open Thorium"
    )));
    assert_eq!(ic::classify("Thorium"), "seen");
    assert_eq!(ic::classify("Thorium\\User Data"), "unsorted");
}

#[test]
fn test_each_kind_of_text() {
    for (expected, texts) in CASES {
        for text in texts {
            assert_eq!(ic::classify(text), expected, "{text}");
        }
    }
}

#[test]
fn test_the_chromeos_texts_of_a_windows_or_linux_build_are_seen_under_upstream_s_name() {
    for text in ic::DESKTOP_OS_TEXTS {
        // as a resource pack holds them: with no gap after the text before
        let packed = |os: &str| format!("Read your browsing history{}", text.replace("{}", os));
        assert_eq!(ic::classify(&packed("ThoriumOS")), "seen", "{text}");
        // ChromeOS, as Thoron has them, holds no name at all
        assert_eq!(ic::classify(&packed("ChromeOS")), "internal", "{text}");
    }
    // every other text about ChromeOS is of its own kind, one about a device too
    assert_eq!(ic::classify("Your ThoriumOS device will restart"), "chromeos");
}

#[test]
fn test_the_most_serious_name_in_a_text_counts() {
    assert_eq!(
        ic::classify("thorium-2024 and kThoriumIcon, then: Open Thorium"),
        "seen"
    );
    assert_eq!(ic::classify("Software\\Thorium and thorium-2024"), "identity");
}

#[test]
fn test_a_credit_far_from_the_name_does_not_cover_it() {
    assert_eq!(
        ic::classify(&format!("by Alex313031{} Open Thorium now", " x".repeat(100))),
        "seen"
    );
}

#[test]
fn names_are_matched_with_python_s_idea_of_case_and_letters() {
    // a dotted or dotless i matches "i" in Python's case-insensitive patterns
    assert_eq!(ic::classify("THORİUM"), "unsorted");
    assert_eq!(ic::classify("Software\\THORİUM"), "identity");
    // \b after "thorium" is a word's end by Python's letters: a letter of any script continues the word
    assert_eq!(ic::classify("x-thoriumä"), "unsorted");
    assert_eq!(ic::classify("x-thorium ä"), "internal");
    assert_eq!(ic::classify("Thorıum"), "unsorted");
    assert_eq!(ic::classify("THORIUM_X"), "internal");
    assert_eq!(ic::classify("a/thorium.svg"), "unsorted");
}

fn pairs(found: &[(String, String)]) -> Vec<(&str, &str)> {
    found.iter().map(|(a, b)| (a.as_str(), b.as_str())).collect()
}

#[test]
fn test_version_texts() {
    let blob = make_version(&[
        ("ProductName", "Thoron"),
        ("FileDescription", "Thoron Installer"),
        ("Comments", "a b"),
    ]);
    assert_eq!(
        pairs(&ic::version_strings(&blob)),
        [
            ("ProductName", "Thoron"),
            ("FileDescription", "Thoron Installer"),
            ("Comments", "a b")
        ]
    );
    assert_eq!(ic::version_strings(&[0; 40]), []);
}

#[test]
fn test_string_table() {
    let (block, blob) = make_strings(1602, &["Do you want to install $1?", "", "Thorium-apps"]);
    assert_eq!(
        ic::string_table(&blob, block),
        [
            (1602, "Do you want to install $1?".to_string()),
            (1604, "Thorium-apps".to_string())
        ]
    );
}

#[test]
fn test_program_resources_by_number_and_by_name() {
    let data = make_pe(&[
        (id(16), id(1), b"VERSION!".to_vec()),
        (text("B7"), text("CHROME.PACKED.7Z"), b"7z-data".to_vec()),
        (id(6), id(101), b"table".to_vec()),
    ]);
    let found: BTreeMap<(String, String), Vec<u8>> = ic::pe_resources(&data)
        .unwrap()
        .into_iter()
        .map(|(kind, name, start, size)| ((kind, name), data[start..start + size].to_vec()))
        .collect();
    let want: BTreeMap<(String, String), Vec<u8>> = [
        (("16".to_string(), "1".to_string()), b"VERSION!".to_vec()),
        (("B7".to_string(), "CHROME.PACKED.7Z".to_string()), b"7z-data".to_vec()),
        (("6".to_string(), "101".to_string()), b"table".to_vec()),
    ]
    .into_iter()
    .collect();
    assert_eq!(found, want);
    assert_eq!(ic::pe_resources(b"not a program").unwrap(), []);
    assert_eq!(
        ic::installer_payloads(&data).unwrap(),
        [("CHROME.PACKED.7Z".to_string(), b"7z-data".to_vec())]
    );
}

#[test]
fn test_pack_entries() {
    let pak = make_pak(&[
        (7, b"seven".to_vec()),
        (9, Vec::new()),
        (300, b"three hundred".to_vec()),
    ]);
    let entries: Vec<(u16, Vec<u8>)> = ic::pak_entries(&pak)
        .unwrap()
        .into_iter()
        .map(|(n, b)| (n, b.to_vec()))
        .collect();
    assert_eq!(
        entries,
        [
            (7, b"seven".to_vec()),
            (9, Vec::new()),
            (300, b"three hundred".to_vec())
        ]
    );
    let unknown = [&3u32.to_le_bytes()[..], &[0; 20]].concat();
    assert_eq!(
        ic::pak_entries(&unknown).unwrap_err().0,
        "ValueError: resource pack format 3 is not known"
    );
}

#[test]
fn a_packed_entry_with_damaged_deflate_data_stops_with_zlibs_words() {
    // Python: gzip.decompress raises zlib.error (not caught: it is no OSError) in zlib's own words
    let mut entry = gzip(b"<h1>Thorium URLs</h1>");
    entry[10] = 0xff;
    let pak = make_pak(&[(102, entry)]);
    assert_eq!(
        ic::scan_pak("resources.pak", &pak, None, None).unwrap_err().0,
        "zlib.error: Error -3 while decompressing data: invalid block type"
    );
    let mut entry = gzip(b"<h1>Thorium URLs</h1>");
    entry[10] ^= 0x02;
    let pak = make_pak(&[(102, entry)]);
    assert_eq!(
        ic::scan_pak("resources.pak", &pak, None, None).unwrap_err().0,
        "zlib.error: Error -3 while decompressing data: invalid stored block lengths"
    );
    // a packed pack whose data ends early: EOFError, not caught
    let packed = gzip(&make_pak(&[(102, b"x".to_vec())]));
    assert_eq!(
        ic::scan_pak("resources.pak", &packed[..packed.len() - 9], None, None)
            .unwrap_err()
            .0,
        "EOFError: Compressed file ended before the end-of-stream marker was reached"
    );
}

#[test]
fn test_text_in_bytes_as_8_bit_and_utf16() {
    let data = [
        &b"\x00\x01\xff\xfeOpen Thorium now\x00\x02"[..],
        &utf16("Software\\Thorium"),
        b"\x00\x00\x07\x00",
        "Kirjaudu Thoriumiin".as_bytes(),
        b"\x00",
    ]
    .concat();
    let mut found = ic::texts_in(&data, &[]);
    found.sort();
    assert_eq!(found, ["Kirjaudu Thoriumiin", "Open Thorium now", "Software\\Thorium"]);
    assert_eq!(ic::texts_in(&data, &[(0, data.len())]), Vec::<String>::new());
}

/// The test's build folder, as setUp makes it.
struct Build {
    tmp: Temp,
    build: PathBuf,
}

impl Build {
    fn new(name: &str) -> Build {
        let tmp = Temp::new(&format!("identity-{name}"));
        let build = tmp.path().join("Chrome-bin");
        fs::create_dir_all(build.join("1.2.3.4").join("Locales")).unwrap();
        Build { tmp, build }
    }

    fn write_build(&self, product: &str, strings: &[(u16, Vec<u8>)]) {
        let version = make_version(&[("ProductName", product), ("CompanyName", "KuchiSofts")]);
        let program = make_pe(&[(id(16), id(1), version)]);
        fs::write(
            self.build.join("thoron.exe"),
            [program, b"\0kStarThoriumIcon\0".to_vec()].concat(),
        )
        .unwrap();
        fs::write(
            self.build.join("1.2.3.4").join("Locales").join("en-US.pak"),
            make_pak(strings),
        )
        .unwrap();
    }
}

fn classes(result: &ic::Scan) -> BTreeMap<(String, String), &'static str> {
    result
        .found
        .iter()
        .map(|f| {
            (
                (f.file.rsplit('/').next().unwrap_or("").to_string(), f.text.clone()),
                f.class,
            )
        })
        .collect()
}

fn expect(pairs: &[(&str, &str, &'static str)]) -> BTreeMap<(String, String), &'static str> {
    pairs
        .iter()
        .map(|(file, text, class)| ((file.to_string(), text.to_string()), *class))
        .collect()
}

#[test]
fn test_the_importer_s_names_are_kept_in_the_browser_s_library_and_seen_in_every_other_program() {
    let b = Build::new("importer");
    let [name, folder] = ic::IMPORTED_FROM;
    let program = || {
        let version = make_version(&[("ProductName", "Thoron"), ("CompanyName", "KuchiSofts")]);
        [
            make_pe(&[(id(16), id(1), version)]),
            format!("\0{name}\0{folder}\0").into_bytes(),
        ]
        .concat()
    };
    fs::write(b.build.join("1.2.3.4").join("chrome.dll"), program()).unwrap();
    fs::write(b.build.join("1.2.3.4").join("chrome_elf.dll"), program()).unwrap();
    fs::write(b.build.join("thoron.exe"), program()).unwrap();
    // a Linux build's programs have no suffix: the browser's own, and another one
    fs::write(b.build.join("thoron"), program()).unwrap();
    fs::write(b.build.join("thoron_update"), program()).unwrap();
    let result = ic::scan(Some(&b.build), None, None, None, None).unwrap();
    assert_eq!(
        classes(&result),
        expect(&[
            ("thoron", name, "kept"),
            ("thoron", folder, "kept"),
            ("thoron_update", name, "seen"),
            ("thoron_update", folder, "unsorted"),
            ("chrome.dll", name, "kept"),
            ("chrome.dll", folder, "kept"),
            ("chrome_elf.dll", name, "seen"),
            ("chrome_elf.dll", folder, "unsorted"),
            ("thoron.exe", name, "seen"),
            ("thoron.exe", folder, "unsorted"),
        ])
    );
}

#[test]
fn test_a_build_that_still_names_thorium() {
    let b = Build::new("thorium");
    let mut brotli = ic::BROTLI_MAGIC.to_vec();
    brotli.extend([0; 20]);
    b.write_build(
        "Thorium",
        &[
            (100, b"About Thorium".to_vec()),
            (101, b"based on Thorium by Alex313031".to_vec()),
            (102, gzip(b"<h1>Thorium URLs</h1>")),
            (103, brotli),
        ],
    );
    let result = ic::scan(Some(&b.build), None, None, None, None).unwrap();
    assert_eq!(
        classes(&result),
        expect(&[
            ("thoron.exe", "Thorium", "seen"),
            ("thoron.exe", "kStarThoriumIcon", "internal"),
            ("en-US.pak", "About Thorium", "seen"),
            ("en-US.pak", "based on Thorium by Alex313031", "kept"),
            ("en-US.pak", "<h1>Thorium URLs</h1>", "seen"),
        ])
    );
    let version = &result.properties.iter().find(|(f, _)| f == "thoron.exe").unwrap().1;
    assert_eq!(version.iter().find(|(k, _)| k == "ProductName").unwrap().1, "Thorium");
    assert_eq!(
        result.notes,
        ["1 packed page(s) and script(s) were not read (give --brotli)"]
    );
    let place = |text: &str| result.found.iter().find(|f| f.text == text).unwrap().place.clone();
    assert_eq!(
        (place("Thorium"), place("About Thorium")),
        ("properties: ProductName".into(), "entry 100".into())
    );
}

#[test]
fn test_an_installer_with_its_setup_program() {
    let b = Build::new("installer");
    let (block, table) = make_strings(1600, &["Thorium-apps", "Thoron"]);
    let setup = make_pe(&[(id(16), id(1), make_version(&[("ProductName", "Thorium Installer")]))]);
    let installer = b.tmp.path().join("thoron_mini_installer.exe");
    let program = make_pe(&[
        (id(6), id(block as u32), table),
        (
            id(16),
            id(1),
            make_version(&[("Comments", "https://github.com/Alex313031/Thorium")]),
        ),
        (text("BN"), text("SETUP.EXE"), setup),
        (
            text("B7"),
            text("CHROME.PACKED.7Z"),
            [&b"7z"[..], &b"Thorium".repeat(3)].concat(),
        ),
    ]);
    fs::write(&installer, [program, utf16("Software\\Thorium")].concat()).unwrap();
    let work = b.tmp.path().join("work");
    let result = ic::scan(
        None,
        Some(&installer),
        Some("not-needed-for-an-unpacked-setup"),
        None,
        Some(&work),
    )
    .unwrap();
    assert_eq!(
        classes(&result),
        expect(&[
            ("thoron_mini_installer.exe", "Thorium-apps", "seen"),
            (
                "thoron_mini_installer.exe",
                "https://github.com/Alex313031/Thorium",
                "seen"
            ), // a file property
            ("thoron_mini_installer.exe", "Software\\Thorium", "identity"),
            ("thoron_mini_installer.exe: setup.exe", "Thorium Installer", "seen"), // nothing from the archive
        ])
    );
    assert_eq!(result.notes, Vec::<String>::new());
    let without = ic::scan(None, Some(&installer), None, None, None).unwrap();
    assert_eq!(
        without.notes,
        ["the setup program inside the installer was not read (give --sevenzip)"]
    );
}

fn main_of(build: &Path, json: Option<&Path>) -> (u8, String) {
    let build = build.display().to_string();
    let json = json.map(|j| j.display().to_string());
    let mut args = vec!["--build", build.as_str()];
    if let Some(json) = &json {
        args.extend(["--json", json.as_str()]);
    }
    let (code, out, err) = run_cli(ic::cli, &args);
    assert_eq!(err, "");
    (code, out)
}

#[test]
fn test_exit_status_and_report() {
    let b = Build::new("report");
    b.write_build(
        "Thorium",
        &[(100, b"About Thorium".to_vec()), (101, b"Restart ThoriumOS".to_vec())],
    );
    let found_json = b.tmp.path().join("found.json");
    let (status, text) = main_of(&b.build, Some(&found_json));
    assert_eq!(status, 1);
    assert!(text.contains("seen: 2"));
    assert!(text.contains("    [entry] About Thorium"));
    assert!(text.contains("chromeos: 1 in 1 file(s)"));
    assert!(text.contains("properties of thoron.exe: ProductName=Thorium; CompanyName=KuchiSofts"));
    assert!(text.trim_end().ends_with("identity check: 2 to fix or sort"));
    assert!(found_json.is_file());
    // the whole report, as the Python tool printed it
    assert_eq!(
        text,
        "seen: 2\n  1.2.3.4/Locales/en-US.pak: 1 in 1 text(s)\n    [entry] About Thorium\n  thoron.exe: 1 in 1 \
         text(s)\n    [properties:] Thorium\nunsorted: 0\nidentity: 0 in 0 file(s)\nkept: 0 in 0 file(s)\nchromeos: 1 \
         in 1 file(s)\ninternal: 1 in 1 file(s)\nproperties of thoron.exe: ProductName=Thorium; \
         CompanyName=KuchiSofts\nidentity check: 2 to fix or sort\n"
    );
    let written = crate::py::universal_newlines(&fs::read_to_string(&found_json).unwrap());
    assert!(written.starts_with(
        "{\n \"found\": [\n  {\n   \"file\": \"1.2.3.4/Locales/en-US.pak\",\n   \"where\": \"entry 100\",\n   \
         \"text\": \"About Thorium\",\n   \"class\": \"seen\"\n  },"
    ));
}

#[test]
fn test_a_clean_build_passes() {
    let b = Build::new("clean");
    b.write_build(
        "Thoron",
        &[
            (100, b"About Thoron".to_vec()),
            (101, b"based on Thorium by Alex313031".to_vec()),
            (102, b"Restart ThoriumOS".to_vec()),
        ],
    );
    let (status, text) = main_of(&b.build, None);
    assert_eq!(status, 0);
    assert!(text.trim_end().ends_with("identity check: OK"));
}

#[test]
fn neither_a_build_nor_an_installer_is_refused() {
    let (code, out, err) = run_cli(ic::cli, &[]);
    assert_eq!((code, out.as_str()), (2, ""));
    assert!(
        err.ends_with("thoron-identity-check: error: give --build, --installer or both\n"),
        "{err}"
    );
}
