// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! Python's `http.server.SimpleHTTPRequestHandler` for GET and HEAD: the files of one folder (the address
//! unquoted, `.` and `..` dropped), a folder's index.html or its listing, a folder asked for without its last `/`
//! sent on to it, a missing file answered with Python's 404 page. The codec and video checks serve their clips so.

use std::collections::HashMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::http::{http_date, Handling, Protocol, Responder, SIMPLE_SERVER};

/// How a `SimpleHTTPRequestHandler` is set up: HTTP/1.0, `do_GET` and `do_HEAD` (any other method gets the 501
/// before the handler is called), no body read, and its own name in the Server header.
pub const SIMPLE: Handling = Handling {
    protocol: Protocol::Http10,
    methods: Some(&["GET", "HEAD"]),
    read_body: false,
    server: SIMPLE_SERVER,
    log: false,
};
use crate::py;

/// `SimpleHTTPRequestHandler.extensions_map` as Python 3.12 has it, before `mimetypes` is asked.
pub const EXTENSIONS: [(&str, &str); 4] = [
    (".gz", "application/gzip"),
    (".Z", "application/octet-stream"),
    (".bz2", "application/x-bzip2"),
    (".xz", "application/x-xz"),
];

/// Python 3.12's own table (mimetypes._types_map_default), before the system adds to it.
pub const TYPES: [(&str, &str); 151] = [
    (".3g2", "audio/3gpp2"),
    (".3gp", "audio/3gpp"),
    (".3gpp", "audio/3gpp"),
    (".3gpp2", "audio/3gpp2"),
    (".a", "application/octet-stream"),
    (".aac", "audio/aac"),
    (".adts", "audio/aac"),
    (".ai", "application/postscript"),
    (".aif", "audio/x-aiff"),
    (".aifc", "audio/x-aiff"),
    (".aiff", "audio/x-aiff"),
    (".ass", "audio/aac"),
    (".au", "audio/basic"),
    (".avi", "video/x-msvideo"),
    (".avif", "image/avif"),
    (".bat", "text/plain"),
    (".bcpio", "application/x-bcpio"),
    (".bin", "application/octet-stream"),
    (".bmp", "image/bmp"),
    (".c", "text/plain"),
    (".cdf", "application/x-netcdf"),
    (".cpio", "application/x-cpio"),
    (".csh", "application/x-csh"),
    (".css", "text/css"),
    (".csv", "text/csv"),
    (".dll", "application/octet-stream"),
    (".doc", "application/msword"),
    (".dot", "application/msword"),
    (".dvi", "application/x-dvi"),
    (".eml", "message/rfc822"),
    (".eps", "application/postscript"),
    (".etx", "text/x-setext"),
    (".exe", "application/octet-stream"),
    (".gif", "image/gif"),
    (".gtar", "application/x-gtar"),
    (".h", "text/plain"),
    (".h5", "application/x-hdf5"),
    (".hdf", "application/x-hdf"),
    (".heic", "image/heic"),
    (".heif", "image/heif"),
    (".htm", "text/html"),
    (".html", "text/html"),
    (".ico", "image/vnd.microsoft.icon"),
    (".ief", "image/ief"),
    (".jpe", "image/jpeg"),
    (".jpeg", "image/jpeg"),
    (".jpg", "image/jpeg"),
    (".js", "text/javascript"),
    (".json", "application/json"),
    (".ksh", "text/plain"),
    (".latex", "application/x-latex"),
    (".loas", "audio/aac"),
    (".m1v", "video/mpeg"),
    (".m3u", "application/vnd.apple.mpegurl"),
    (".m3u8", "application/vnd.apple.mpegurl"),
    (".man", "application/x-troff-man"),
    (".markdown", "text/markdown"),
    (".md", "text/markdown"),
    (".me", "application/x-troff-me"),
    (".mht", "message/rfc822"),
    (".mhtml", "message/rfc822"),
    (".mif", "application/x-mif"),
    (".mjs", "text/javascript"),
    (".mov", "video/quicktime"),
    (".movie", "video/x-sgi-movie"),
    (".mp2", "audio/mpeg"),
    (".mp3", "audio/mpeg"),
    (".mp4", "video/mp4"),
    (".mpa", "video/mpeg"),
    (".mpe", "video/mpeg"),
    (".mpeg", "video/mpeg"),
    (".mpg", "video/mpeg"),
    (".ms", "application/x-troff-ms"),
    (".n3", "text/n3"),
    (".nc", "application/x-netcdf"),
    (".nq", "application/n-quads"),
    (".nt", "application/n-triples"),
    (".nws", "message/rfc822"),
    (".o", "application/octet-stream"),
    (".obj", "application/octet-stream"),
    (".oda", "application/oda"),
    (".opus", "audio/opus"),
    (".p12", "application/x-pkcs12"),
    (".p7c", "application/pkcs7-mime"),
    (".pbm", "image/x-portable-bitmap"),
    (".pdf", "application/pdf"),
    (".pfx", "application/x-pkcs12"),
    (".pgm", "image/x-portable-graymap"),
    (".pl", "text/plain"),
    (".png", "image/png"),
    (".pnm", "image/x-portable-anymap"),
    (".pot", "application/vnd.ms-powerpoint"),
    (".ppa", "application/vnd.ms-powerpoint"),
    (".ppm", "image/x-portable-pixmap"),
    (".pps", "application/vnd.ms-powerpoint"),
    (".ppt", "application/vnd.ms-powerpoint"),
    (".ps", "application/postscript"),
    (".pwz", "application/vnd.ms-powerpoint"),
    (".py", "text/x-python"),
    (".pyc", "application/x-python-code"),
    (".pyo", "application/x-python-code"),
    (".qt", "video/quicktime"),
    (".ra", "audio/x-pn-realaudio"),
    (".ram", "application/x-pn-realaudio"),
    (".ras", "image/x-cmu-raster"),
    (".rdf", "application/xml"),
    (".rgb", "image/x-rgb"),
    (".roff", "application/x-troff"),
    (".rtx", "text/richtext"),
    (".sgm", "text/x-sgml"),
    (".sgml", "text/x-sgml"),
    (".sh", "application/x-sh"),
    (".shar", "application/x-shar"),
    (".snd", "audio/basic"),
    (".so", "application/octet-stream"),
    (".src", "application/x-wais-source"),
    (".srt", "text/plain"),
    (".sv4cpio", "application/x-sv4cpio"),
    (".sv4crc", "application/x-sv4crc"),
    (".svg", "image/svg+xml"),
    (".swf", "application/x-shockwave-flash"),
    (".t", "application/x-troff"),
    (".tar", "application/x-tar"),
    (".tcl", "application/x-tcl"),
    (".tex", "application/x-tex"),
    (".texi", "application/x-texinfo"),
    (".texinfo", "application/x-texinfo"),
    (".tif", "image/tiff"),
    (".tiff", "image/tiff"),
    (".tr", "application/x-troff"),
    (".trig", "application/trig"),
    (".tsv", "text/tab-separated-values"),
    (".txt", "text/plain"),
    (".ustar", "application/x-ustar"),
    (".vcf", "text/x-vcard"),
    (".vtt", "text/vtt"),
    (".wasm", "application/wasm"),
    (".wav", "audio/x-wav"),
    (".webm", "video/webm"),
    (".webmanifest", "application/manifest+json"),
    (".wiz", "application/msword"),
    (".wsdl", "application/xml"),
    (".xbm", "image/x-xbitmap"),
    (".xlb", "application/vnd.ms-excel"),
    (".xls", "application/vnd.ms-excel"),
    (".xml", "text/xml"),
    (".xpdl", "application/xml"),
    (".xpm", "image/x-xpixmap"),
    (".xsl", "application/xml"),
    (".xwd", "image/x-xwindowdump"),
    (".zip", "application/zip"),
];

/// What Windows' registry gave Python's `mimetypes` for the kinds of file these checks serve on Windows (Python
/// reads the registry there, over its own table).
#[cfg(windows)]
const REGISTRY: [(&str, &str); 4] = [
    (".webp", "image/webp"),
    (".m4a", "audio/mp4"),
    (".flac", "audio/flac"),
    (".oga", "audio/ogg"),
];

/// `mimetypes.suffix_map`.
const SUFFIXES: [(&str, &str); 6] = [
    (".svgz", ".svg.gz"),
    (".tgz", ".tar.gz"),
    (".taz", ".tar.gz"),
    (".tz", ".tar.gz"),
    (".tbz2", ".tar.bz2"),
    (".txz", ".tar.xz"),
];

/// `mimetypes.encodings_map`'s endings.
const ENCODINGS: [&str; 5] = [".gz", ".Z", ".bz2", ".xz", ".br"];

/// `mimetypes.knownfiles`: what `mimetypes.init()` reads on Linux, in this order (a later one wins).
#[cfg(unix)]
const KNOWN_FILES: [&str; 9] = [
    "/etc/mime.types",
    "/etc/httpd/mime.types",
    "/etc/httpd/conf/mime.types",
    "/etc/apache/mime.types",
    "/etc/apache2/mime.types",
    "/usr/local/etc/httpd/conf/mime.types",
    "/usr/local/lib/netscape/mime.types",
    "/usr/local/etc/httpd/conf/mime.types",
    "/usr/local/etc/mime.types",
];

/// `MimeTypes.readfp`: each line's type and its endings, up to a word that starts with `#`.
pub fn read_mime_types(text: &str, into: &mut HashMap<String, String>) {
    for line in text.lines() {
        let words: Vec<&str> = py::split(line);
        let words: Vec<&str> = words.iter().take_while(|w| !w.starts_with('#')).copied().collect();
        if let Some((kind, suffixes)) = words.split_first() {
            for suffix in suffixes {
                into.insert(format!(".{suffix}"), kind.to_string());
            }
        }
    }
}

/// The types `mimetypes` knows: Python's own table, then (on Linux) the system's files.
fn types_map() -> &'static HashMap<String, String> {
    static MAP: OnceLock<HashMap<String, String>> = OnceLock::new();
    MAP.get_or_init(|| {
        let mut map: HashMap<String, String> = TYPES.iter().map(|(e, t)| (e.to_string(), t.to_string())).collect();
        #[cfg(windows)]
        map.extend(REGISTRY.iter().map(|(e, t)| (e.to_string(), t.to_string())));
        #[cfg(unix)]
        for file in KNOWN_FILES {
            if let Ok(text) = fs::read(file) {
                read_mime_types(&String::from_utf8_lossy(&text), &mut map);
            }
        }
        map
    })
}

/// `posixpath.splitext(p)`: the last `.` part of the last `/` part, unless it is the leading dots of a name.
pub fn splitext(p: &str) -> (String, String) {
    let sep = p.rfind('/').map_or(0, |i| i + 1);
    if let Some(dot) = p.rfind('.').filter(|&d| d >= sep) {
        if p[sep..dot].chars().any(|c| c != '.') {
            return (p[..dot].to_string(), p[dot..].to_string());
        }
    }
    (p.to_string(), String::new())
}

/// `mimetypes.guess_type(name)[0]`: the endings `suffix_map` stands for, an encoding's ending set aside, the type
/// of what is left (in lower case).
pub fn mimetypes_guess(name: &str) -> Option<String> {
    let (mut base, mut ext) = splitext(name);
    while let Some((_, longer)) = SUFFIXES.iter().find(|(s, _)| *s == ext.to_lowercase()) {
        (base, ext) = splitext(&format!("{base}{longer}"));
    }
    if ENCODINGS.contains(&ext.as_str()) {
        (_, ext) = splitext(&base);
    }
    types_map().get(&ext.to_lowercase()).cloned()
}

/// `guess_type(path)`: the handler's own map (as written, then in lower case), then `mimetypes`, then
/// application/octet-stream.
pub fn guess_type(path: &Path, extensions: &[(&str, &str)]) -> String {
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let ext = splitext(&name).1;
    let lookup = |table: &[(&str, &str)], key: &str| table.iter().find(|(k, _)| *k == key).map(|(_, v)| v.to_string());
    if let Some(found) = lookup(extensions, &ext) {
        return found;
    }
    let lower = ext.to_lowercase();
    if let Some(found) = lookup(extensions, &lower) {
        return found;
    }
    mimetypes_guess(&name).unwrap_or_else(|| "application/octet-stream".into())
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

/// `email._parseaddr._parsedate_tz(data)`: year, month, day, hour, minute, second and the zone's distance from
/// UTC in seconds (None when the date names no zone, or "-0000"); None when Python cannot read it.
#[allow(clippy::type_complexity)]
pub fn parsedate_tz(data: &str) -> Option<(i128, i128, i128, i128, i128, i128, Option<i128>)> {
    const MONTHS: [&str; 24] = [
        "jan",
        "feb",
        "mar",
        "apr",
        "may",
        "jun",
        "jul",
        "aug",
        "sep",
        "oct",
        "nov",
        "dec",
        "january",
        "february",
        "march",
        "april",
        "may",
        "june",
        "july",
        "august",
        "september",
        "october",
        "november",
        "december",
    ];
    const DAYS: [&str; 7] = ["mon", "tue", "wed", "thu", "fri", "sat", "sun"];
    const ZONES: [(&str, i128); 14] = [
        ("UT", 0),
        ("UTC", 0),
        ("GMT", 0),
        ("Z", 0),
        ("AST", -400),
        ("ADT", -300),
        ("EST", -500),
        ("EDT", -400),
        ("CST", -600),
        ("CDT", -500),
        ("MST", -700),
        ("MDT", -600),
        ("PST", -800),
        ("PDT", -700),
    ];
    let mut data: Vec<String> = py::split(data).iter().map(|w| w.to_string()).collect();
    if data.is_empty() {
        return None;
    }
    if data[0].ends_with(',') || DAYS.contains(&data[0].to_lowercase().as_str()) {
        data.remove(0);
    } else if let Some(i) = data[0].rfind(',') {
        data[0] = data[0][i + 1..].to_string();
    }
    if data.len() == 3 {
        let stuff: Vec<String> = data[0].split('-').map(str::to_string).collect();
        if stuff.len() == 3 {
            data = stuff.into_iter().chain(data[1..].iter().cloned()).collect();
        }
    }
    if data.len() == 4 {
        let s = data[3].clone();
        let i = s.find('+').or_else(|| s.find('-'));
        match i {
            Some(i) if i > 0 => {
                data.truncate(3);
                data.push(s[..i].to_string());
                data.push(s[i..].to_string());
            }
            _ => data.push(String::new()),
        }
    }
    if data.len() < 5 {
        return None;
    }
    let (mut dd, mut mm, mut yy, mut tm, mut tz) = (
        data[0].clone(),
        data[1].clone(),
        data[2].clone(),
        data[3].clone(),
        data[4].clone(),
    );
    if dd.is_empty() || mm.is_empty() || yy.is_empty() {
        return None;
    }
    mm = mm.to_lowercase();
    if !MONTHS.contains(&mm.as_str()) {
        (dd, mm) = (mm, dd.to_lowercase());
        if !MONTHS.contains(&mm.as_str()) {
            return None;
        }
    }
    let mut month = MONTHS.iter().position(|m| *m == mm)? as i128 + 1;
    if month > 12 {
        month -= 12;
    }
    if dd.ends_with(',') {
        dd.pop();
    }
    if yy.find(':').is_some_and(|i| i > 0) {
        (yy, tm) = (tm, yy);
    }
    if yy.ends_with(',') {
        yy.pop();
        if yy.is_empty() {
            return None;
        }
    }
    if !yy
        .chars()
        .next()
        .is_some_and(|c| thoron_common::python::isdigit(&c.to_string()))
    {
        (yy, tz) = (tz, yy);
    }
    if tm.ends_with(',') {
        tm.pop();
    }
    let parts: Vec<String> = tm.split(':').map(str::to_string).collect();
    let (thh, tmm, tss) = match parts.len() {
        2 => (parts[0].clone(), parts[1].clone(), "0".to_string()),
        3 => (parts[0].clone(), parts[1].clone(), parts[2].clone()),
        1 if parts[0].contains('.') => {
            let dotted: Vec<String> = parts[0].split('.').map(str::to_string).collect();
            match dotted.len() {
                2 => (dotted[0].clone(), dotted[1].clone(), "0".to_string()),
                3 => (dotted[0].clone(), dotted[1].clone(), dotted[2].clone()),
                _ => return None,
            }
        }
        _ => return None,
    };
    let int = |t: &str| thoron_common::python::int(t);
    let (mut year, day, hour, minute, second) = (int(&yy)?, int(&dd)?, int(&thh)?, int(&tmm)?, int(&tss)?);
    if year < 100 {
        year += if year > 68 { 1900 } else { 2000 };
    }
    let tz = tz.to_uppercase();
    let mut offset = match ZONES.iter().find(|(z, _)| *z == tz) {
        Some((_, o)) => Some(*o),
        None => int(&tz),
    };
    if offset == Some(0) && tz.starts_with('-') {
        offset = None;
    }
    let offset = offset.map(|o| {
        if o == 0 {
            0
        } else {
            let (sign, o) = if o < 0 { (-1, -o) } else { (1, o) };
            sign * ((o / 100) * 3600 + (o % 100) * 60)
        }
    });
    Some((year, month, day, hour, minute, second, offset))
}

/// `send_head()`'s reading of If-Modified-Since: the time it names (seconds since 1970), when it is a valid date
/// in UTC or with no zone; None when Python ignores it.
pub fn if_modified_since(text: &str) -> Option<i64> {
    let (year, month, day, hour, minute, second, offset) = parsedate_tz(text)?;
    let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
    let days_in = [31, if leap { 29 } else { 28 }, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];
    let valid = (1..=9999).contains(&year)
        && (1..=12).contains(&month)
        && day >= 1
        && day <= days_in[(month - 1) as usize]
        && (0..24).contains(&hour)
        && (0..60).contains(&minute)
        && (0..60).contains(&second);
    // datetime(...) refuses the rest; a zone of a day or more is refused too; only UTC is compared
    if !valid || offset.is_some_and(|o| o != 0) {
        return None;
    }
    // days from 1970-01-01 to the date (Howard Hinnant's days_from_civil)
    let y = if month <= 2 { year - 1 } else { year };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (month + 9) % 12;
    let doy = (153 * mp + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    Some((days * 86400 + hour * 3600 + minute * 60 + second) as i64)
}

/// `datetime.fromtimestamp(mtime, utc).replace(microsecond=0)`: the second of a file's time (rounded to
/// microseconds first, as datetime does).
fn whole_second(time: SystemTime) -> i64 {
    match time.duration_since(UNIX_EPOCH) {
        Ok(d) => {
            let micros = (u64::from(d.subsec_nanos()) + 500) / 1000;
            d.as_secs() as i64 + i64::from(micros >= 1_000_000)
        }
        Err(e) => {
            let d = e.duration();
            let micros = (u64::from(d.subsec_nanos()) + 500) / 1000;
            -(d.as_secs() as i64) - i64::from(micros > 0 && micros < 1_000_000)
        }
    }
}

/// `do_GET()` (`head_only`: `do_HEAD()`) of `request_path` from `directory`, with the request's `headers` (an
/// If-Modified-Since the file is not newer than is answered 304, as `send_head()` answers it).
pub fn serve(
    request_path: &str,
    directory: &Path,
    extensions: &[(&str, &str)],
    head_only: bool,
    headers: &[(String, String)],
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
    let modified = meta.modified().unwrap_or(UNIX_EPOCH);
    let header = |name: &str| {
        headers
            .iter()
            .find(|(n, _)| n.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    };
    if let (Some(since), None) = (header("If-Modified-Since"), header("If-None-Match")) {
        if if_modified_since(since).is_some_and(|ims| whole_second(modified) <= ims) {
            reply.send_response(304);
            let _ = reply.end_headers();
            return;
        }
    }
    reply.send_response(200);
    reply.send_header("Content-type", &kind);
    reply.send_header("Content-Length", &meta.len().to_string());
    reply.send_header("Last-Modified", &http_date(modified));
    if reply.end_headers().is_ok() && !head_only {
        let _ = io::copy(&mut file, reply.stream());
    }
}
