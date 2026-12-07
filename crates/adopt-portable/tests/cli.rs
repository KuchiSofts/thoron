// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The program itself, as a person runs it: its arguments, a refusal, and a takeover with its report.

use std::fs;
use std::path::PathBuf;
use std::process::Command;

const PROGRAM: &str = env!("CARGO_BIN_EXE_thoron-adopt-portable");

struct Temp(PathBuf);

impl Temp {
    fn new(name: &str) -> Temp {
        let root = std::env::temp_dir().join(format!("thoron-ap-cli-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        Temp(thoron_common::paths::resolve(&root))
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn run(args: &[&std::ffi::OsStr]) -> (Option<i32>, String, String) {
    // the help is wrapped for the terminal's width, as argparse wraps it: a fixed one here
    let out = Command::new(PROGRAM).args(args).env("COLUMNS", "80").output().unwrap();
    (
        out.status.code(),
        String::from_utf8_lossy(&out.stdout).into(),
        String::from_utf8_lossy(&out.stderr).into(),
    )
}

const USAGE: &str = "usage: thoron-adopt-portable [-h] --from SOURCE --into INTO\n";

#[test]
fn its_help_and_its_arguments() {
    // the Python tool's argparse: its usage, help and words, exit status 2 for a wrong command line
    let (code, out, _) = run(&["--help".as_ref()]);
    assert_eq!(code, Some(0));
    assert!(
        out.starts_with(&format!(
            "{USAGE}\nTake over an upstream Thorium portable folder into a Thoron portable copy"
        )),
        "{out}"
    );
    assert!(out.contains("thoron-adopt-portable --from <Thorium portable folder, or its USER_DATA> --into"));
    assert!(
        out.ends_with(
            "was changed).\n\noptions:\n  -h, --help     show this help message and exit\n  --from SOURCE\n  \
             --into INTO\n"
        ),
        "{out}"
    );
    for (args, error) in [
        (&["--from", "x"][..], "the following arguments are required: --into"),
        (&["--to", "x"], "the following arguments are required: --from, --into"),
        (&["--from=x", "--into"], "argument --into: expected one argument"),
        (&["--fr", "x", "--in", "y", "--x"], "unrecognized arguments: --x"),
    ] {
        let args: Vec<&std::ffi::OsStr> = args.iter().map(|arg| arg.as_ref()).collect();
        let (code, out, err) = run(&args);
        assert_eq!((code, out.as_str()), (Some(2), ""));
        assert_eq!(err, format!("{USAGE}thoron-adopt-portable: error: {error}\n"));
    }
}

#[test]
fn a_folder_that_is_not_upstreams_is_refused() {
    let tmp = Temp::new("refused");
    let nothing = tmp.0.join("nothing-here");
    let (code, out, _) = run(&[
        "--from".as_ref(),
        nothing.as_os_str(),
        "--into".as_ref(),
        tmp.0.as_os_str(),
    ]);
    assert_eq!(code, Some(1));
    assert_eq!(
        out,
        format!(
            "not taken over: {} is not an upstream portable folder: no USER_DATA\\Local State\n",
            nothing.display()
        )
    );
}

#[cfg(windows)]
fn v10(key: &[u8; 32], text: &[u8]) -> String {
    let nonce: [u8; 12] = thoron_adopt_portable::os::random(12).try_into().unwrap();
    let sealed = thoron_adopt_portable::os::seal(key, &nonce, text).unwrap();
    let value = [b"v10".as_slice(), &nonce, &sealed].concat();
    format!("X'{}'", value.iter().map(|b| format!("{b:02x}")).collect::<String>())
}

#[cfg(windows)]
fn upstream(root: &std::path::Path, key: &[u8; 32]) -> PathBuf {
    use std::time::{Duration, SystemTime};
    let user_data = root.join("USER_DATA");
    fs::create_dir_all(root.join("BIN")).unwrap();
    fs::create_dir_all(user_data.join("Default").join("Network")).unwrap();
    let stored = thoron_common::base64::encode(&[b"DPAPI".as_slice(), key].concat());
    fs::write(
        user_data.join("Local State"),
        format!(r#"{{"os_crypt": {{"encrypted_key": "{stored}"}}}}"#),
    )
    .unwrap();
    fs::write(user_data.join("Default").join("Preferences"), "{}").unwrap();
    for (file, table, column, values) in [
        (
            "Login Data",
            "logins",
            "password_value",
            vec![v10(key, b"a"), v10(key, b"b")],
        ),
        ("Network/Cookies", "cookies", "encrypted_value", vec![v10(key, b"c")]),
    ] {
        let path = user_data.join("Default").join(file);
        let db = thoron_common::sqlite::Connection::open(&path, false).unwrap();
        let mut sql = format!("CREATE TABLE {table} ({column} BLOB);");
        for value in values {
            sql.push_str(&format!("INSERT INTO {table} VALUES ({value});"));
        }
        db.execute(&sql).unwrap();
    }
    let hour_ago = SystemTime::now() - Duration::from_secs(3600);
    for file in [
        "Local State",
        "Default/Preferences",
        "Default/Login Data",
        "Default/Network/Cookies",
    ] {
        fs::File::options()
            .write(true)
            .open(user_data.join(file))
            .unwrap()
            .set_modified(hour_ago)
            .unwrap();
    }
    root.to_path_buf()
}

#[cfg(windows)]
#[test]
fn a_takeover_and_its_report() {
    let tmp = Temp::new("taken");
    let key: [u8; 32] = std::array::from_fn(|i| (i * 7) as u8);
    let source = upstream(&tmp.0.join("Thorium Portable"), &key);
    let thoron = tmp.0.join("ThoronPortable");
    fs::create_dir_all(thoron.join("Application")).unwrap();
    fs::write(thoron.join("Thoron.exe"), "launcher").unwrap();
    let bytes: u64 = [
        "Local State",
        "Default/Preferences",
        "Default/Login Data",
        "Default/Network/Cookies",
    ]
    .iter()
    .map(|file| fs::metadata(source.join("USER_DATA").join(file)).unwrap().len())
    .sum();
    let (code, out, err) = run(&[
        "--from".as_ref(),
        source.as_os_str(),
        "--into".as_ref(),
        thoron.as_os_str(),
    ]);
    assert_eq!(code, Some(0), "{out}{err}");
    assert_eq!(
        out,
        format!(
            "{{\n  \"files\": 4,\n  \"bytes\": {bytes},\n  \"source_unchanged\": true,\n  \"key_was\": \"unprotected\",\n  \
             \"secrets\": {{\n    \"saved passwords\": {{\n      \"found\": 2,\n      \"readable\": 2\n    }},\n    \
             \"cookies\": {{\n      \"found\": 1,\n      \"readable\": 1\n    }}\n  }}\n}}\n\
             Taken over. Start the Thoron copy and lock it with a passphrase on chrome://thoron-portable.\n\
             The original folder still keeps its passwords and cookies unprotected: delete it yourself once you are \
             sure, and remember that deleted files on a USB drive can often be recovered.\n"
        )
    );
    assert!(thoron.join("User Data").join("Default").join("Login Data").is_file());
    // again: the copy has a profile now
    let (code, out, _) = run(&[
        "--from".as_ref(),
        source.as_os_str(),
        "--into".as_ref(),
        thoron.as_os_str(),
    ]);
    assert_eq!(code, Some(1));
    assert_eq!(
        out,
        format!(
            "not taken over: the Thoron copy already has a profile in {}; nothing was changed\n",
            thoron.join("User Data").display()
        )
    );
}
