// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! What this crate does itself, beyond the Python tests: Python's file server, the seeded preferences, the local
//! sites of the checks, and the values written the way Python writes them.

use std::path::Path;

use serde_json::json;
use thoron_qa::http::{self, Server};
use thoron_qa::py;

use super::Temp;
use crate::{codec_check, language_detect_check, netlog_hosts, password_check, soak, static_files, util, video_check};

#[test]
fn files_are_found_as_python_finds_them() {
    let dir = Path::new("served");
    let (path, slash) = static_files::translate_path("/a/b%20c.mp4?x=1#y", dir);
    assert_eq!((path, slash), (dir.join("a").join("b c.mp4"), false));
    // ".." never climbs out of the folder
    let (path, _) = static_files::translate_path("/../../secret.txt", dir);
    assert_eq!(path, dir.join("secret.txt"));
    let (path, _) = static_files::translate_path("/a/../b/./c", dir);
    assert_eq!(path, dir.join("b").join("c"));
    let (path, slash) = static_files::translate_path("/clips/", dir);
    assert_eq!((path, slash), (dir.join("clips"), true));
    assert_eq!(static_files::unquote("%41%zz%4"), "A%zz%4");
    assert_eq!(static_files::unquote("caf%C3%A9"), "café");
}

#[test]
fn types_come_from_the_handler_s_map_first() {
    let guess = |name: &str, map: &[(&str, &str)]| static_files::guess_type(Path::new(name), map);
    assert_eq!(guess("a.mp4", &static_files::EXTENSIONS), "video/mp4");
    assert_eq!(guess("a.gz", &static_files::EXTENSIONS), "application/gzip");
    assert_eq!(guess("a.MP4", &static_files::EXTENSIONS), "video/mp4");
    assert_eq!(
        guess("a.unknown", &static_files::EXTENSIONS),
        "application/octet-stream"
    );
    assert_eq!(guess("tone.ogg", &video_check::EXTENSIONS), "audio/ogg");
    assert_eq!(guess(".mp4", &static_files::EXTENSIONS), "application/octet-stream");
}

fn fetch(url: &str) -> http::Reply {
    http::fetch("GET", url, None, &[], 5.0).unwrap()
}

#[test]
fn the_codec_site_serves_the_page_and_the_clips() {
    let tmp = Temp::new("codec");
    std::fs::write(tmp.0.join("h264-1080p60.mp4"), b"clip").unwrap();
    std::fs::create_dir(tmp.0.join("more")).unwrap();
    let mut site = codec_check::Site::new(&tmp.0).unwrap();
    let base = format!("http://127.0.0.1:{}", site.port);
    let page = fetch(&format!("{base}/play/h264-1080p60.mp4"));
    assert_eq!(page.status, 200);
    let text = String::from_utf8(page.body).unwrap();
    assert!(text.contains("src=\"/media/h264-1080p60.mp4\""));
    assert!(!text.contains("%s"));
    let clip = fetch(&format!("{base}/media/h264-1080p60.mp4"));
    assert_eq!((clip.status, clip.body.as_slice()), (200, b"clip".as_slice()));
    assert_eq!(clip.header("Content-type"), Some("video/mp4"));
    assert!(clip.header("Last-Modified").is_some_and(|d| d.ends_with(" GMT")));
    assert_eq!(fetch(&format!("{base}/media/missing.mp4")).status, 404);
    assert_eq!(fetch(&format!("{base}/elsewhere")).status, 404);
    // a folder: sent on to its address with a /, then listed
    let moved = fetch(&format!("{base}/media/more"));
    assert_eq!((moved.status, moved.header("Location")), (301, Some("/more/")));
    let listed = fetch(&format!("{base}/media/"));
    assert_eq!(listed.status, 200);
    let listing = String::from_utf8(listed.body).unwrap();
    assert!(listing.contains("<title>Directory listing for /</title>"));
    assert!(listing.contains("<li><a href=\"h264-1080p60.mp4\">h264-1080p60.mp4</a></li>"));
    assert!(listing.contains("<li><a href=\"more/\">more/</a></li>"));
    site.shutdown();
}

#[test]
fn the_video_site_serves_the_page_at_its_root() {
    let tmp = Temp::new("video");
    std::fs::write(tmp.0.join("tone.flac"), b"tone").unwrap();
    let server: Server = video_check::server(&tmp.0).unwrap();
    let page = fetch(&format!("{}/", server.base()));
    assert_eq!(page.header("Content-Type"), Some("text/html; charset=utf-8"));
    assert_eq!(page.body, video_check::PAGE.as_bytes());
    let tone = fetch(&format!("{}/tone.flac", server.base()));
    assert_eq!((tone.status, tone.header("Content-type")), (200, Some("audio/flac")));
}

#[test]
fn the_language_pages_are_served_and_nothing_else() {
    let server = language_detect_check::pages().unwrap();
    let page = fetch(&format!("{}/declared-es?x", server.base()));
    assert_eq!(page.status, 200);
    assert_eq!(
        page.body,
        language_detect_check::page("es", language_detect_check::SPANISH)
    );
    let other = fetch(&format!("{}/other", server.base()));
    assert_eq!((other.status, other.body.as_slice()), (404, b"none".as_slice()));
}

#[test]
fn the_sign_in_page_takes_a_form() {
    let server = password_check::site().unwrap();
    assert_eq!(
        fetch(&format!("{}/login", server.base())).body,
        password_check::LOGIN_PAGE
    );
    let posted = http::fetch("POST", &format!("{}/done", server.base()), Some(b"user=a"), &[], 5.0).unwrap();
    assert_eq!(posted.body, password_check::DONE_PAGE);
}

#[test]
fn preferences_are_seeded_as_a_tree() {
    let tmp = Temp::new("prefs");
    netlog_hosts::seed_prefs(
        &tmp.0,
        &[
            ("download.default_directory", json!("x")),
            ("download.prompt_for_download", json!(false)),
            ("safebrowsing.enabled", json!(false)),
        ],
    )
    .unwrap();
    let text = std::fs::read_to_string(tmp.0.join("Default").join("Preferences")).unwrap();
    assert_eq!(
        text,
        "{\"download\": {\"default_directory\": \"x\", \"prompt_for_download\": false}, \
         \"safebrowsing\": {\"enabled\": false}}"
    );
}

#[test]
fn values_are_written_as_python_writes_them() {
    assert_eq!(
        util::tuple_repr(&["plain-fr", "fr - French"]),
        "('plain-fr', 'fr - French')"
    );
    assert_eq!(util::tuple_repr(&["one"]), "('one',)");
    assert_eq!(util::head("rivière et forêt", 7), "rivière");
    assert_eq!(util::loads_or(&json!(""), "[]").unwrap(), json!([]));
    assert_eq!(util::loads_or(&json!(null), "{}").unwrap(), json!({}));
    assert_eq!(util::loads_or(&json!("[1]"), "[]").unwrap(), json!([1]));
    assert!(util::loads_or(&json!(5), "[]").is_err());
    assert_eq!(
        soak::csv_line(&["1.0".into(), "a,b".into(), "say \"x\"".into()]),
        "1.0,\"a,b\",\"say \"\"x\"\"\"\r\n"
    );
    assert_eq!(py::format_g(5.0), "5");
}
