// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! SHA-256, the JSON reader and Python's text.

mod inflate;
mod net;
mod netfx;
mod paths;
mod powershell;
mod powershell_from_json;
mod pyargs;
mod pyargs_cases;
mod pyint;
mod python;
mod python_program;
mod urllib;
mod windows_sandbox;
use crate::json::{self, Json};
use crate::python::list as python_list;
use crate::sha256::{self, Sha256};
use crate::sqlite;

#[test]
fn sha256_gives_the_standard_s_digests() {
    // FIPS 180-4 examples (NIST CSRC), and the empty message
    let cases: [(&[u8], &str); 3] = [
        (
            b"abc",
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad",
        ),
        (b"", "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"),
        (
            b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq",
            "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1",
        ),
    ];
    for (data, want) in cases {
        assert_eq!(sha256::hex(&sha256::digest(data)), want);
        let mut portable = Sha256::portable();
        portable.update(data);
        assert_eq!(sha256::hex(&portable.finish()), want);
    }
    let mut million = Sha256::new();
    for _ in 0..1000 {
        million.update(&[b'a'; 1000]);
    }
    assert_eq!(
        sha256::hex(&million.finish()),
        "cdc76e5c9914fb9281a1c7e284d73e67f1809a48a497200e046d39ccc7112cd0"
    );
}

#[test]
fn sha256_s_two_ways_agree_on_every_length_and_split() {
    // the processor's SHA instructions (when this one has them) and the portable rounds
    let data: Vec<u8> = (0..4099u32)
        .map(|i| (i.wrapping_mul(2_654_435_761) >> 13) as u8)
        .collect();
    for length in (0..300).chain([1000, 4096, 4099]) {
        let part = &data[..length];
        let mut fast = Sha256::new();
        let mut portable = Sha256::portable();
        let split = length / 3;
        fast.update(&part[..split]);
        fast.update(&part[split..]);
        portable.update(part);
        assert_eq!(fast.finish(), portable.finish(), "length {length}");
    }
}

#[test]
fn json_reads_what_python_reads() {
    let truthy = |text: &str| Json::parse(text).map(|doc| doc.root().truthy());
    assert_eq!(truthy("NaN"), Some(true));
    assert_eq!(truthy("-Infinity"), Some(true));
    assert_eq!(truthy("-0"), Some(false));
    assert_eq!(truthy("0.0e5"), Some(false));
    assert_eq!(truthy("1e-400"), Some(false)); // too small for a float: 0.0
    assert_eq!(truthy("1e400"), Some(true));
    assert_eq!(truthy(r#""""#), Some(false));
    assert_eq!(truthy(r#""0""#), Some(true));
    assert_eq!(truthy(" [] "), Some(false));
    assert_eq!(truthy("{\"a\": 1}"), Some(true));
    // a repeated key: the last one counts, and it is one key
    let doc = Json::parse(r#"{"type": "folder", "type": "url"}"#).unwrap();
    assert!(doc.root().get("type").unwrap().is_text("url"));
    assert_eq!(doc.root().values().len(), 1);
    // escapes, a surrogate pair and a lone surrogate
    let doc = Json::parse(r#"{"k": "\u0075\u0072\u006c", "p": "\ud83d\ude00", "l": "\udc80x"}"#).unwrap();
    assert!(doc.root().get("k").unwrap().is_text("url"));
    assert!(doc.root().get("p").unwrap().is_text("\u{1F600}"));
    assert!(doc.root().get("l").unwrap().truthy());
    // what Python refuses
    for text in [
        "",
        "{",
        "[1,]",
        "{\"a\": 1,}",
        "{'a': 1}",
        "01",
        "1.",
        "\"a\nb\"",
        "\"\\x\"",
        "\"\\u12g4\"",
        "\u{feff}{}",
        "[1] 2",
        "nul",
        "{\"a\" 1}",
        "\"\\ud800\\u12g4\"",
    ] {
        assert!(Json::parse(text).is_none(), "{text:?}");
    }
    // an integer of 4300 digits is read, one of 4301 is not (Python's int limit); a float of any length is
    assert!(Json::parse(&"7".repeat(4300)).is_some());
    assert!(Json::parse(&"7".repeat(4301)).is_none());
    assert!(Json::parse(&format!("0.{}", "7".repeat(5000))).is_some());
    // nesting: as deep as Python 3.12 reads, and no deeper
    let nest = |n: usize| format!("{}{}", "[".repeat(n), "]".repeat(n));
    assert!(Json::parse(&nest(json::MOST_DEPTH)).is_some());
    assert!(Json::parse(&nest(json::MOST_DEPTH + 1)).is_none());
}

#[test]
fn a_document_with_too_many_values_is_not_read() {
    let many = format!("[{}0]", "0,".repeat(json::MOST_NODES - 2));
    assert!(Json::parse(&many).is_some());
    let too_many = format!("[{}0]", "0,".repeat(json::MOST_NODES));
    assert!(Json::parse(&too_many).is_none());
}

#[test]
fn lists_are_printed_as_python_prints_them() {
    let items = ["Default/Login Data".to_string(), "it's".into(), "a\\b".into()];
    assert_eq!(python_list(&items), r#"['Default/Login Data', "it's", 'a\\b']"#);
    assert_eq!(python_list(&[]), "[]");
}

#[test]
fn the_system_s_sqlite_is_there() {
    // winsqlite3.dll on every Windows 10 and 11; libsqlite3.so.0 on the CI's Ubuntu
    assert!(sqlite::available());
}

fn scratch_db(name: &str) -> std::path::PathBuf {
    let path = std::env::temp_dir().join(format!("thoron-common-{name}-{}.db", std::process::id()));
    let _ = std::fs::remove_file(&path);
    path
}

#[test]
fn every_row_comes_back_with_its_kind_of_value() {
    let path = scratch_db("rows");
    {
        let db = sqlite::Connection::open(&path, false).unwrap();
        db.execute(
            "CREATE TABLE t (n INTEGER, x REAL, s TEXT, b BLOB, z); \
             INSERT INTO t VALUES (1, 1.5, 'one', x'00ff10', NULL); \
             INSERT INTO t VALUES (-2, 0.25, 'tw\u{e9}', x'', 7);",
        )
        .unwrap();
        let found = db.query("SELECT n, x, s, b, z FROM t ORDER BY rowid", &[]).unwrap();
        assert_eq!(found.columns, ["n", "x", "s", "b", "z"]);
        assert_eq!(
            found.rows,
            vec![
                vec![
                    sqlite::Value::Integer(1),
                    sqlite::Value::Real(1.5),
                    sqlite::Value::Text("one".into()),
                    sqlite::Value::Blob(vec![0, 0xff, 0x10]),
                    sqlite::Value::Null,
                ],
                vec![
                    sqlite::Value::Integer(-2),
                    sqlite::Value::Real(0.25),
                    sqlite::Value::Text("tw\u{e9}".into()),
                    sqlite::Value::Blob(Vec::new()),
                    sqlite::Value::Integer(7),
                ],
            ]
        );
        // a query without rows, and the names of a pragma's columns
        assert!(db.rows("SELECT n FROM t WHERE n > 5", &[]).unwrap().is_empty());
        let info = db.rows("PRAGMA table_info(t)", &[]).unwrap();
        let names: Vec<&str> = info.iter().filter_map(|row| row[1].as_text()).collect();
        assert_eq!(names, ["n", "x", "s", "b", "z"]);
    }
    let _ = std::fs::remove_file(&path);
}

#[test]
fn parameters_are_bound_to_their_places() {
    let db = sqlite::Connection::open(std::path::Path::new(":memory:"), false).unwrap();
    db.execute("CREATE TABLE logins (url TEXT, user TEXT, value BLOB, n INTEGER)")
        .unwrap();
    let blob = b"v10\x00\x01binary".to_vec();
    let changed = db
        .run(
            "INSERT INTO logins (url, user, value, n) VALUES (?, ?, ?, ?)",
            &[
                "https://example.net/login".into(),
                String::from("it's a 'name'").into(),
                blob.clone().into(),
                42i64.into(),
            ],
        )
        .unwrap();
    assert_eq!(changed, 1);
    db.run(
        "INSERT INTO logins VALUES (?, NULL, ?, ?)",
        &["b".into(), b"".as_slice().into(), sqlite::Value::Null],
    )
    .unwrap();
    let rows = db
        .rows(
            "SELECT user, value, n FROM logins WHERE url = ?",
            &["https://example.net/login".into()],
        )
        .unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0][0].as_text(), Some("it's a 'name'"));
    assert_eq!(rows[0][1].as_blob(), Some(blob.as_slice()));
    assert_eq!(rows[0][2].as_integer(), Some(42));
    let other = db
        .rows("SELECT user, value, n FROM logins WHERE url = 'b'", &[])
        .unwrap();
    assert_eq!(
        other,
        vec![vec![
            sqlite::Value::Null,
            sqlite::Value::Blob(Vec::new()),
            sqlite::Value::Null
        ]]
    );
    assert_eq!(db.run("DELETE FROM logins", &[]).unwrap(), 2);
}

#[test]
fn a_wrong_number_of_parameters_and_text_that_is_not_utf8_are_errors() {
    let db = sqlite::Connection::open(std::path::Path::new(":memory:"), false).unwrap();
    db.execute("CREATE TABLE t (s TEXT)").unwrap();
    let wrong = db.run("INSERT INTO t VALUES (?)", &[]).unwrap_err();
    assert_eq!(wrong, sqlite::Error::Bindings);
    assert_eq!(wrong.python_name(), "ProgrammingError");
    assert_eq!(
        db.run("INSERT INTO t VALUES (?)", &["a".into(), "b".into()])
            .unwrap_err(),
        sqlite::Error::Bindings
    );
    db.execute("INSERT INTO t VALUES (CAST(x'ff00' AS TEXT))").unwrap();
    assert_eq!(db.rows("SELECT s FROM t", &[]).unwrap_err(), sqlite::Error::Decode);
    assert_eq!(
        db.rows("SELECT nothing FROM t", &[]).unwrap_err().python_name(),
        "OperationalError"
    );
}

#[test]
fn one_statement_is_run_and_a_second_is_refused_as_python_refuses_it() {
    let db = sqlite::Connection::open(std::path::Path::new(":memory:"), false).unwrap();
    db.execute("CREATE TABLE t (a)").unwrap();
    // what Python 3.12's sqlite3 refuses, then what it takes: after the statement only white space and comments
    for sql in [
        "SELECT 1; SELECT 2",
        "SELECT 1;;",
        "SELECT 1; -",
        "SELECT 1; - x",
        "SELECT 1;\x0b",
        "SELECT 1; --c\n x",
    ] {
        let error = db.rows(sql, &[]).unwrap_err();
        assert_eq!(error, sqlite::Error::Multiple, "{sql:?}");
        assert_eq!(error.python_name(), "ProgrammingError");
        assert_eq!(db.error_text(error), "You can only execute one statement at a time.");
        assert_eq!(db.integer(sql).unwrap_err(), sqlite::Error::Multiple);
        assert_eq!(db.text(sql).unwrap_err(), sqlite::Error::Multiple);
    }
    for sql in [
        "SELECT 1;",
        "SELECT 1; -- c",
        "SELECT 1; /* c */",
        "SELECT 1; /* open",
        "SELECT 1;\x0c",
        "SELECT 1 /* a */ ; /**/ -- x",
    ] {
        assert_eq!(db.integer(sql).unwrap(), Some(1), "{sql:?}");
        assert_eq!(db.rows(sql, &[]).unwrap(), vec![vec![sqlite::Value::Integer(1)]]);
    }
    // the first statement is not run either
    assert_eq!(
        db.run("INSERT INTO t VALUES (1); INSERT INTO t VALUES (2)", &[])
            .unwrap_err(),
        sqlite::Error::Multiple
    );
    assert_eq!(db.integer("SELECT count(*) FROM t").unwrap(), Some(0));
    // no statement at all: no rows (Python's fetchone() gives None)
    for sql in ["", "   ", "-- only", "/* only */"] {
        assert_eq!(db.rows(sql, &[]).unwrap(), Vec::<Vec<sqlite::Value>>::new());
        assert_eq!(db.integer(sql).unwrap(), None);
        assert_eq!(db.run(sql, &[]).unwrap(), -1);
    }
}

#[test]
fn run_gives_the_rowcount_python_s_cursor_has() {
    // the rows an INSERT, UPDATE, DELETE or REPLACE touched; -1 for any other statement (Python 3.12's values)
    let db = sqlite::Connection::open(std::path::Path::new(":memory:"), false).unwrap();
    assert_eq!(db.run("CREATE TABLE t (a)", &[]).unwrap(), -1);
    assert_eq!(db.run("insert into t values (1)", &[]).unwrap(), 1);
    assert_eq!(db.run("  INSERT into t values (?)", &[2i64.into()]).unwrap(), 1);
    assert_eq!(db.run("/*x*/ update t set a = 3", &[]).unwrap(), 2);
    assert_eq!(db.run("-- c\ndelete from t where a = 9", &[]).unwrap(), 0);
    assert_eq!(db.run("replace into t values (4)", &[]).unwrap(), 1);
    assert_eq!(
        db.run("with x as (select 1) insert into t select * from x", &[])
            .unwrap(),
        -1
    );
    assert_eq!(db.run("select * from t", &[]).unwrap(), -1);
    assert_eq!(db.run("insert into t values (5) returning a", &[]).unwrap(), 1);
    assert_eq!(db.run("pragma user_version", &[]).unwrap(), -1);
    assert_eq!(db.integer("SELECT count(*) FROM t").unwrap(), Some(5));
}

#[test]
fn a_database_another_connection_locks_is_read_once_the_lock_goes() {
    // Python's connect(timeout=5.0): a query waits for a lock up to 5 seconds instead of failing at once
    // ("database is locked")
    let path = scratch_db("busy");
    sqlite::Connection::open(&path, false)
        .unwrap()
        .execute("CREATE TABLE t (n INTEGER); INSERT INTO t VALUES (7);")
        .unwrap();
    let (locked, wait) = std::sync::mpsc::channel();
    let holder = {
        let path = path.clone();
        std::thread::spawn(move || {
            let db = sqlite::Connection::open(&path, false).unwrap();
            db.execute("BEGIN EXCLUSIVE").unwrap();
            locked.send(()).unwrap();
            std::thread::sleep(std::time::Duration::from_secs(1));
            db.execute("COMMIT").unwrap();
        })
    };
    wait.recv().unwrap();
    let start = std::time::Instant::now();
    let db = sqlite::Connection::open(&path, true).unwrap();
    assert_eq!(
        db.rows("SELECT n FROM t", &[]).unwrap(),
        vec![vec![sqlite::Value::Integer(7)]]
    );
    assert!(
        start.elapsed() >= std::time::Duration::from_millis(500),
        "it waited for the lock"
    );
    holder.join().unwrap();
    drop(db);
    let _ = std::fs::remove_file(&path);
}

#[test]
fn a_database_is_read_as_it_is_on_disk_through_a_file_uri() {
    // the profile checks' reading (qa-checks' copy): `file:...?mode=ro&immutable=1`, nothing written beside it
    let folder = std::env::temp_dir().join(format!("thoron-common-uri-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    let path = folder.join("a #b%").join("Login Data");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    {
        let db = sqlite::Connection::open(&path, false).unwrap();
        db.execute("CREATE TABLE logins (u TEXT, v BLOB); INSERT INTO logins VALUES ('a', x'0102');")
            .unwrap();
    }
    let rows = sqlite::immutable_rows(&path, "SELECT u, v FROM logins").unwrap();
    assert_eq!(
        rows,
        vec![vec![sqlite::Value::Text("a".into()), sqlite::Value::Blob(vec![1, 2])]]
    );
    let names: Vec<String> = std::fs::read_dir(path.parent().unwrap())
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(names, ["Login Data"]);
    assert_eq!(sqlite::immutable_rows(&path, "SELECT nothing FROM logins"), None);
    assert_eq!(sqlite::immutable_rows(&folder.join("missing"), "SELECT 1"), None);
    // whitespace only is no statement and no rows, as in Python (the copy said it could not be read)
    assert_eq!(sqlite::immutable_rows(&path, "  "), Some(Vec::new()));
    std::fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn errors_are_told_in_sqlite_s_own_words() {
    // adopt-portable's copy: what str() of Python's sqlite3.Error gave
    let db = sqlite::Connection::open(std::path::Path::new(":memory:"), false).unwrap();
    let error = db.rows("SELECT x FROM logins", &[]).unwrap_err();
    assert_eq!(db.error_text(error), "no such table: logins");
    let missing = std::env::temp_dir().join(format!("thoron-common-no-folder-{}", std::process::id()));
    let error = sqlite::Connection::open(&missing.join("db"), true).err().unwrap();
    assert_eq!(sqlite::error_text(error), "unable to open database file");
    let path = scratch_db("text");
    std::fs::write(&path, b"not a database, just text").unwrap();
    let db = sqlite::Connection::open(&path, true).unwrap();
    let error = db.rows("SELECT * FROM logins", &[]).unwrap_err();
    assert_eq!(db.error_text(error), "file is not a database");
    drop(db);
    let _ = std::fs::remove_file(&path);
}

#[test]
fn file_uris_are_pathlib_s() {
    let uri = crate::paths::file_uri(std::path::Path::new("x y#%.db"));
    let cwd = crate::paths::resolve(std::path::Path::new("."));
    assert!(uri.starts_with("file:///"), "{uri}");
    assert!(uri.ends_with("/x%20y%23%25.db"), "{uri}");
    if cfg!(windows) {
        let drive = &cwd.to_string_lossy()[..2];
        assert!(uri.starts_with(&format!("file:///{drive}/")), "{uri}");
    }
}

#[test]
fn test_utf8_errors_in_pythons_words() {
    let check = |data: &[u8], want: &str| {
        let error = std::str::from_utf8(data).unwrap_err();
        assert_eq!(crate::python::utf8_error(data, error), want);
    };
    check(
        b"\xff",
        "'utf-8' codec can't decode byte 0xff in position 0: invalid start byte",
    );
    check(
        b"ab\xe4A",
        "'utf-8' codec can't decode byte 0xe4 in position 2: invalid continuation byte",
    );
    check(
        b"\xf0\x9fA",
        "'utf-8' codec can't decode bytes in position 0-1: invalid continuation byte",
    );
    check(
        b"\xe4\xb8",
        "'utf-8' codec can't decode bytes in position 0-1: unexpected end of data",
    );
}

fn two_stored_entries() -> Vec<u8> {
    let mut writer = crate::zip::Writer::new(std::io::Cursor::new(Vec::new()));
    for (name, data) in [("a.txt", &b"first entry"[..]), ("b.txt", &b"second"[..])] {
        let info = crate::zip::ZipInfo::new(name, [1980, 1, 1, 0, 0, 0]).unwrap();
        writer.writestr(info, data).unwrap();
    }
    writer.close().unwrap().into_inner()
}

#[test]
fn zip_entries_that_overlap_are_refused_as_python_3_12_refuses_them() {
    // the audit tool's copy checked this; thoron-release's did not
    let mut zip = two_stored_entries();
    let mut reader = crate::zip::Reader::new(std::io::Cursor::new(&zip[..])).unwrap();
    let infos = reader.infos.clone();
    assert_eq!(reader.read(&infos[0], None).unwrap(), b"first entry");
    assert_eq!(infos[0].end_offset, Some(infos[1].header_offset));
    // the first entry says it is longer than the room before the second
    let central = zip.windows(4).position(|w| w == b"PK\x01\x02").unwrap();
    zip[central + 20] = 40;
    let mut reader = crate::zip::Reader::new(std::io::Cursor::new(&zip[..])).unwrap();
    let infos = reader.infos.clone();
    assert_eq!(
        reader.read(&infos[0], None).unwrap_err(),
        crate::zip::ZipError::Bad("Overlapped entries: 'a.txt' (possible zip bomb)".into())
    );
}

#[test]
fn zip_methods_python_does_not_know_are_refused_in_its_words() {
    // the audit tool's copy said this for them; thoron-release's named the method ("compression type 1 (shrink)"),
    // which Python never says when reading (its _check_compression refuses first)
    let mut zip = two_stored_entries();
    let central = zip.windows(4).position(|w| w == b"PK\x01\x02").unwrap();
    zip[central + 10] = 1;
    let mut reader = crate::zip::Reader::new(std::io::Cursor::new(&zip[..])).unwrap();
    let infos = reader.infos.clone();
    assert_eq!(
        reader.read(&infos[0], None).unwrap_err(),
        crate::zip::ZipError::Other("That compression method is not supported".into())
    );
}
