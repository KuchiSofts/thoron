// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! What the side-by-side runs against the restored Python (tools/qa) pinned: the bytes urllib sends, the names
//! Python gives its errors, and the errors of reading a file.

use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::mpsc;

use crate::error::{os_kind, Error};
use crate::{files, http};

use super::Temp;

/// What one request to a local listener sent, byte for byte (the listener answers 200 and closes).
fn sent(send: impl FnOnce(&str)) -> String {
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let base = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
    let (tx, rx) = mpsc::channel();
    let serving = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut data = Vec::new();
        let mut buf = [0u8; 4096];
        while !data.windows(4).any(|w| w == b"\r\n\r\n") {
            let n = stream.read(&mut buf).unwrap();
            data.extend_from_slice(&buf[..n]);
        }
        let text = String::from_utf8_lossy(&data).into_owned();
        let length: usize = text
            .lines()
            .find_map(|l| l.strip_prefix("Content-Length: "))
            .map(|n| n.trim().parse().unwrap())
            .unwrap_or(0);
        let head_end = data.windows(4).position(|w| w == b"\r\n\r\n").unwrap() + 4;
        while data.len() < head_end + length {
            let n = stream.read(&mut buf).unwrap();
            data.extend_from_slice(&buf[..n]);
        }
        stream
            .write_all(b"HTTP/1.0 200 OK\r\nContent-Length: 2\r\n\r\nok")
            .unwrap();
        tx.send(String::from_utf8_lossy(&data).into_owned()).unwrap();
    });
    send(&base);
    serving.join().unwrap();
    let port = base.rsplit(':').next().unwrap().to_string();
    rx.recv().unwrap().replace(&port, "PORT")
}

#[test]
fn urlopen_sends_what_urllib_sends() {
    // Python 3.12's urlopen, captured the same way; only the program's name differs ("Python-urllib/3.12")
    let get = sent(|base| {
        http::fetch("GET", &format!("{base}/json/version"), None, &[], 5.0).unwrap();
    });
    assert_eq!(
        get,
        "GET /json/version HTTP/1.1\r\nAccept-Encoding: identity\r\nHost: 127.0.0.1:PORT\r\nUser-Agent: thoron-qa\r\n\
         Connection: close\r\n\r\n"
    );
    let put = sent(|base| {
        http::fetch("PUT", &format!("{base}/json/new?chrome://adblock/"), None, &[], 5.0).unwrap();
    });
    assert_eq!(
        put,
        "PUT /json/new?chrome://adblock/ HTTP/1.1\r\nAccept-Encoding: identity\r\nContent-Length: 0\r\n\
         Host: 127.0.0.1:PORT\r\nUser-Agent: thoron-qa\r\nConnection: close\r\n\r\n"
    );
    let post = sent(|base| {
        http::fetch("POST", &format!("{base}/post"), Some(b"{\"a\": 1}"), &[], 5.0).unwrap();
    });
    assert_eq!(
        post,
        "POST /post HTTP/1.1\r\nAccept-Encoding: identity\r\nContent-Type: application/x-www-form-urlencoded\r\n\
         Content-Length: 8\r\nHost: 127.0.0.1:PORT\r\nUser-Agent: thoron-qa\r\nConnection: close\r\n\r\n{\"a\": 1}"
    );
    let typed = sent(|base| {
        http::fetch(
            "POST",
            &format!("{base}/post2"),
            Some(b"x"),
            &[("content-type", "application/json")],
            5.0,
        )
        .unwrap();
    });
    assert_eq!(
        typed,
        "POST /post2 HTTP/1.1\r\nAccept-Encoding: identity\r\nContent-Length: 1\r\nHost: 127.0.0.1:PORT\r\n\
         User-Agent: thoron-qa\r\nContent-Type: application/json\r\nConnection: close\r\n\r\nx"
    );
}

#[test]
fn a_refused_connection_is_a_urlerror() {
    // a port just freed; a test running beside this one may take it in between, and then answers: try another
    let mut tries = 0;
    let e = loop {
        let port = {
            let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
            listener.local_addr().unwrap().port()
        };
        let e = http::fetch("GET", &format!("http://127.0.0.1:{port}/json/version"), None, &[], 5.0);
        tries += 1;
        match e {
            Err(e) if e.kind() == "urllib.error.URLError" || tries == 10 => break e,
            _ => continue,
        }
    };
    assert!(e.is_os());
    assert_eq!(e.kind(), "urllib.error.URLError");
    assert!(e.to_string().starts_with("<urlopen error ["), "{e}");
    assert!(e.to_string().ends_with('>'), "{e}");
}

#[test]
fn errors_are_named_as_python_names_them() {
    assert_eq!(
        Error::Os("[Errno 2] No such file or directory: 'x'".into()).kind(),
        "FileNotFoundError"
    );
    assert_eq!(
        Error::Os("[WinError 3] The system cannot find the path specified: 'x'".into()).kind(),
        "FileNotFoundError"
    );
    assert_eq!(
        Error::Os("[WinError 5] Access is denied: 'x'".into()).kind(),
        "PermissionError"
    );
    assert_eq!(
        Error::Os("[WinError 183] Cannot create a file: 'x'".into()).kind(),
        "FileExistsError"
    );
    assert_eq!(Error::Os("[Errno 22] Invalid argument: 'x'".into()).kind(), "OSError");
    assert_eq!(Error::Os("no address for x".into()).kind(), "OSError");
    assert_eq!(
        Error::Os("HTTP Error 404: Not Found".into()).kind(),
        "urllib.error.HTTPError"
    );
    assert_eq!(
        Error::Connection("DevTools closed the connection".into()).kind(),
        "ConnectionError"
    );
    assert_eq!(Error::Timeout("timed out".into()).kind(), "TimeoutError");
    assert_eq!(
        Error::Type("the JSON object must be str, bytes or bytearray, not NoneType".into()).kind(),
        "TypeError"
    );
    assert_eq!(
        Error::Value("Expecting value: line 1 column 1 (char 0)".into()).kind(),
        "json.decoder.JSONDecodeError"
    );
    assert_eq!(
        Error::Value("'utf-8' codec can't decode byte 0xff in position 0: invalid start byte".into()).kind(),
        "UnicodeDecodeError"
    );
    assert_eq!(Error::Value("invalid literal".into()).kind(), "ValueError");
    assert_eq!(
        Error::Expired("Command 'x' timed out after 1 seconds".into()).kind(),
        "subprocess.TimeoutExpired"
    );
    if cfg!(windows) {
        assert_eq!(
            os_kind("[WinError 10061] No connection"),
            Some("ConnectionRefusedError")
        );
        assert_eq!(os_kind("[WinError 10054] reset"), Some("ConnectionResetError"));
    } else {
        assert_eq!(
            os_kind("[Errno 111] Connection refused"),
            Some("ConnectionRefusedError")
        );
    }
    // a TypeError is not a ValueError: `except (OSError, RuntimeError, ValueError)` lets it through
    let e = Error::Type("x".into());
    assert!(!e.is_os() && !e.is_runtime() && !matches!(e, Error::Value(_)));
}

#[test]
fn a_program_that_runs_too_long_is_named_by_its_argument_list() {
    // subprocess.TimeoutExpired: "Command '<repr of the list>' timed out after <timeout> seconds"
    let (program, args): (&str, &[&str]) = if cfg!(windows) {
        ("ping", &["-n", "3", "127.0.0.1"])
    } else {
        ("sleep", &["2"])
    };
    let e = match crate::process::run(std::process::Command::new(program).args(args), Some(0.2)) {
        Err(e) => e,
        Ok(_) => panic!("it should not have ended in time"),
    };
    let mut items = vec![program.to_string()];
    items.extend(args.iter().map(|a| a.to_string()));
    assert_eq!(
        e.to_string(),
        format!(
            "Command '{}' timed out after 0.2 seconds",
            thoron_common::python::list(&items)
        )
    );
    assert_eq!(e.kind(), "subprocess.TimeoutExpired");
}

#[test]
fn a_crash_ends_with_the_last_line_python_prints() {
    assert_eq!(Error::Iteration.line(), "StopIteration");
    assert_eq!(Error::Runtime(String::new()).line(), "RuntimeError");
    assert_eq!(Error::key("b").line(), "KeyError: 'b'");
    let out = crate::process::Output {
        code: 0,
        stdout: b"a\r\nb\rc\n".to_vec(),
        stderr: Vec::new(),
    };
    // text=True reads every line end as \n
    assert_eq!(out.text(), "a\nb\nc\n");
}

#[test]
fn reading_a_file_fails_as_python_open_fails() {
    let tmp = Temp::new("parity-read");
    let missing = tmp.0.join("none.txt");
    let e = files::read_text_py(&missing).unwrap_err();
    assert_eq!(e.kind(), "FileNotFoundError");
    let name = thoron_common::python::repr(&files::py_path(&missing));
    assert_eq!(e.to_string(), format!("[Errno 2] No such file or directory: {name}"));
    let binary = tmp.0.join("binary.txt");
    std::fs::write(&binary, b"ok\n\xff").unwrap();
    let e = files::read_text_py(&binary).unwrap_err();
    assert_eq!(e.kind(), "UnicodeDecodeError");
    assert_eq!(
        e.to_string(),
        "'utf-8' codec can't decode byte 0xff in position 3: invalid start byte"
    );
    if cfg!(windows) {
        // the C runtime's open() refuses a folder
        let e = files::read_text_py(&tmp.0).unwrap_err();
        assert_eq!(e.kind(), "PermissionError");
        assert!(e.to_string().starts_with("[Errno 13] Permission denied: "), "{e}");
    }
    assert_eq!(files::py_path(std::path::Path::new("a//b/./c/")), {
        let sep = std::path::MAIN_SEPARATOR;
        format!("a{sep}b{sep}c")
    });
}

/// `path.write_text(...)` into a folder that is not there fails as Python's open() fails, with the path.
#[test]
fn writing_a_file_fails_as_python_open_fails() {
    let tmp = Temp::new("parity-write");
    let missing = tmp.0.join("Default").join("Preferences");
    let e = files::write_text_py(&missing, "{}").unwrap_err();
    assert_eq!(e.kind(), "FileNotFoundError");
    let name = thoron_common::python::repr(&files::py_path(&missing));
    assert_eq!(e.to_string(), format!("[Errno 2] No such file or directory: {name}"));
    let fine = tmp.0.join("fine.txt");
    files::write_text_py(&fine, "a\n").unwrap();
    assert_eq!(files::read_text_py(&fine).unwrap(), "a\n");
}

/// pathlib's `mkdir(parents=True, exist_ok=True)`: the parents made, a folder that is there kept, and the error of
/// the part that is a file, with its path; a program that is not there fails as Python's CreateProcess fails.
#[test]
fn folders_are_made_as_pathlib_makes_them() {
    let tmp = Temp::new("parity-mkdir");
    let deep = tmp.0.join("a").join("b").join("c");
    files::mkdir(&deep, true, true).unwrap();
    files::mkdir(&deep, true, true).unwrap();
    assert!(deep.is_dir());
    let file = tmp.0.join("f");
    std::fs::write(&file, b"x").unwrap();
    let e = files::mkdir(&file.join("manifest"), true, true).unwrap_err();
    assert_eq!(
        e.kind(),
        if cfg!(windows) {
            "FileExistsError"
        } else {
            "NotADirectoryError"
        }
    );
    let name = thoron_common::python::repr(&files::py_path(&file));
    if cfg!(windows) {
        assert_eq!(
            e.to_string(),
            format!("[WinError 183] Cannot create a file when that file already exists: {name}")
        );
    }
    let e = files::mkdir(&tmp.0.join("x").join("y"), false, true).unwrap_err();
    assert_eq!(e.kind(), "FileNotFoundError");
    let missing = std::process::Command::new(tmp.0.join("no-such-program.exe"))
        .output()
        .unwrap_err();
    if cfg!(windows) {
        assert_eq!(
            crate::error::os_text(&missing),
            "[WinError 2] The system cannot find the file specified"
        );
    }
}
