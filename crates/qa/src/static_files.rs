// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! Python's `http.server.SimpleHTTPRequestHandler` for GET and HEAD: the files of one folder (the address
//! unquoted, `.` and `..` dropped), a folder's index.html or its listing, a folder asked for without its last `/`
//! sent on to it, a missing file answered with Python's 404 page. The codec and video checks serve their clips so.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use thoron_qa::http::{http_date, Handling, Protocol, Responder, SIMPLE_SERVER};

/// How a `SimpleHTTPRequestHandler` is set up: HTTP/1.0, `do_GET` and `do_HEAD` (any other method gets the 501
/// before the handler is called), no body read, and its own name in the Server header.
pub const SIMPLE: Handling = Handling {
    protocol: Protocol::Http10,
    methods: Some(&["GET", "HEAD"]),
    read_body: false,
    server: SIMPLE_SERVER,
};
use thoron_qa::py;

/// `SimpleHTTPRequestHandler.extensions_map` as Python 3.12 has it, before `mimetypes` is asked.
pub const EXTENSIONS: [(&str, &str); 4] = [
    (".gz", "application/gzip"),
    (".Z", "application/octet-stream"),
    (".bz2", "application/x-bzip2"),
    (".xz", "application/x-xz"),
];

/// What `mimetypes.guess_type` gives for the kinds of file these checks serve.
const MIMETYPES: [(&str, &str); 20] = [
    (".html", "text/html"),
    (".htm", "text/html"),
    (".txt", "text/plain"),
    (".json", "application/json"),
    (".js", "text/javascript"),
    (".css", "text/css"),
    (".png", "image/png"),
    (".jpg", "image/jpeg"),
    (".jpeg", "image/jpeg"),
    (".gif", "image/gif"),
    (".svg", "image/svg+xml"),
    (".webp", "image/webp"),
    (".mp4", "video/mp4"),
    (".webm", "video/webm"),
    (".mp3", "audio/mpeg"),
    (".wav", "audio/x-wav"),
    (".m4a", "audio/mp4"),
    (".opus", "audio/opus"),
    (".flac", "audio/flac"),
    (".oga", "audio/ogg"),
];

/// `guess_type(path)`: the handler's own map (as written, then in lower case), then `mimetypes`, then
/// application/octet-stream.
pub fn guess_type(path: &Path, extensions: &[(&str, &str)]) -> String {
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let ext = match name.rfind('.') {
        Some(i) if name[..i].chars().any(|c| c != '.') => name[i..].to_string(),
        _ => String::new(),
    };
    let lookup = |table: &[(&str, &str)], key: &str| table.iter().find(|(k, _)| *k == key).map(|(_, v)| v.to_string());
    if let Some(found) = lookup(extensions, &ext) {
        return found;
    }
    let lower = ext.to_lowercase();
    if let Some(found) = lookup(extensions, &lower) {
        return found;
    }
    lookup(&MIMETYPES, &lower).unwrap_or_else(|| "application/octet-stream".into())
}

/// `urllib.parse.unquote(text)`: %XX as bytes, read as UTF-8 (a byte that is not, replaced).
pub fn unquote(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && bytes[i + 1].is_ascii_hexdigit()
            && bytes[i + 2].is_ascii_hexdigit()
        {
            let digit = |c: u8| (c as char).to_digit(16).unwrap_or(0) as u8;
            out.push(digit(bytes[i + 1]) * 16 + digit(bytes[i + 2]));
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// `translate_path(path)`: the file a request's path names inside `directory`, and whether the path ended with /.
pub fn translate_path(path: &str, directory: &Path) -> (PathBuf, bool) {
    let path = path.split('?').next().unwrap_or("");
    let path = path.split('#').next().unwrap_or("");
    let trailing_slash = py::rstrip(path).ends_with('/');
    let path = unquote(path);
    // posixpath.normpath: "." and empty parts dropped, ".." takes the part before it away
    let absolute = path.starts_with('/');
    let mut words: Vec<&str> = Vec::new();
    for word in path.split('/') {
        match word {
            "" | "." => {}
            ".." => {
                if words.last().is_some_and(|w| *w != "..") {
                    words.pop();
                } else if !absolute {
                    words.push(word);
                }
            }
            other => words.push(other),
        }
    }
    let mut out = directory.to_path_buf();
    for word in words {
        // os.path.dirname(word): a word with a folder (or a drive) of its own is left out
        let has_folder = if cfg!(windows) {
            word.contains(['\\', ':'])
        } else {
            false
        };
        if has_folder || word == "." || word == ".." {
            continue;
        }
        out.push(word);
    }
    (out, trailing_slash)
}

fn html_escape(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

/// `list_directory(path)`: Python's page of the folder's names.
fn list_directory(request_path: &str, folder: &Path, reply: &mut Responder, head_only: bool) {
    let mut names: Vec<String> = match fs::read_dir(folder) {
        Ok(entries) => entries
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect(),
        Err(_) => {
            let _ = reply.send_error(404, Some("No permission to list directory"));
            return;
        }
    };
    names.sort_by_key(|a| a.to_lowercase());
    let shown = html_escape(&unquote(request_path));
    let title = format!("Directory listing for {shown}");
    let mut lines = vec![
        "<!DOCTYPE HTML>".to_string(),
        "<html lang=\"en\">".into(),
        "<head>".into(),
        "<meta charset=\"utf-8\">".into(),
        format!("<title>{title}</title>\n</head>"),
        format!("<body>\n<h1>{title}</h1>"),
        "<hr>\n<ul>".into(),
    ];
    for name in names {
        let full = folder.join(&name);
        let (mut display, mut link) = (name.clone(), name.clone());
        if full.is_dir() {
            display.push('/');
            link.push('/');
        }
        if fs::symlink_metadata(&full).is_ok_and(|m| m.file_type().is_symlink()) {
            display = format!("{name}@");
        }
        lines.push(format!(
            "<li><a href=\"{}\">{}</a></li>",
            py::quote(&link, "/"),
            html_escape(&display)
        ));
    }
    lines.push("</ul>\n<hr>\n</body>\n</html>\n".into());
    let body = lines.join("\n");
    reply.send_response(200);
    reply.send_header("Content-type", "text/html; charset=utf-8");
    reply.send_header("Content-Length", &body.len().to_string());
    if reply.end_headers().is_ok() && !head_only {
        let _ = reply.write(body.as_bytes());
    }
}

/// `do_GET()` (`head_only`: `do_HEAD()`) of `request_path` from `directory`.
pub fn serve(
    request_path: &str,
    directory: &Path,
    extensions: &[(&str, &str)],
    head_only: bool,
    reply: &mut Responder,
) {
    let (mut path, mut trailing_slash) = translate_path(request_path, directory);
    if path.is_dir() {
        let (before_fragment, fragment) = match request_path.split_once('#') {
            Some((a, b)) => (a, Some(b)),
            None => (request_path, None),
        };
        let (only_path, query) = match before_fragment.split_once('?') {
            Some((a, b)) => (a, Some(b)),
            None => (before_fragment, None),
        };
        if !only_path.ends_with('/') {
            let mut location = format!("{only_path}/");
            if let Some(query) = query.filter(|q| !q.is_empty()) {
                location.push('?');
                location.push_str(query);
            }
            if let Some(fragment) = fragment.filter(|f| !f.is_empty()) {
                location.push('#');
                location.push_str(fragment);
            }
            reply.send_response(301);
            reply.send_header("Location", &location);
            reply.send_header("Content-Length", "0");
            let _ = reply.end_headers();
            return;
        }
        match ["index.html", "index.htm"]
            .iter()
            .map(|i| path.join(i))
            .find(|i| i.is_file())
        {
            Some(index) => {
                path = index;
                trailing_slash = false;
            }
            None => return list_directory(request_path, &path, reply, head_only),
        }
    }
    let kind = guess_type(&path, extensions);
    if trailing_slash {
        let _ = reply.send_error(404, Some("File not found"));
        return;
    }
    let mut file = match fs::File::open(&path) {
        Ok(file) if file.metadata().is_ok_and(|m| m.is_file()) => file,
        _ => {
            let _ = reply.send_error(404, Some("File not found"));
            return;
        }
    };
    let meta = match file.metadata() {
        Ok(meta) => meta,
        Err(_) => {
            let _ = reply.send_error(404, Some("File not found"));
            return;
        }
    };
    reply.send_response(200);
    reply.send_header("Content-type", &kind);
    reply.send_header("Content-Length", &meta.len().to_string());
    let modified = meta.modified().unwrap_or(std::time::UNIX_EPOCH);
    reply.send_header("Last-Modified", &http_date(modified));
    if reply.end_headers().is_ok() && !head_only {
        let _ = io::copy(&mut file, reply.stream());
    }
}
