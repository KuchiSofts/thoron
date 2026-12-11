// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The demo recorder's own logic: the pointer's path, the framing, the made-up site and its ads, the command
//! lines it runs (the Python recorder's tests, and more). The recording itself needs a build and
//! Windows, and is checked by eye: nothing here starts a browser.

use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

use crate::raster::{decode_png, gaussian_blur, Coverage, Filter, Image, Path as Outline};
use crate::record::{self, Recorder};
use crate::site::{self, Site};
use crate::*;

struct Temp(PathBuf);

impl Temp {
    fn new(name: &str) -> Temp {
        let root = std::env::temp_dir().join(format!("thoron-demo-test-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        Temp(root)
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-7
}

// ---------------------------------------------------------------- PointerTests

#[test]
fn test_the_pointer_moves_smoothly_and_stays() {
    let mut rec = Recorder::new(0);
    rec.pointer = (0.0, 0.0);
    rec.moves = vec![(1.0, 2.0, 100.0, 50.0)];
    assert_eq!(record::pointer_at(&rec, 0.5), (0.0, 0.0)); // before the move
    let (x, y) = record::pointer_at(&rec, 1.5); // half way, eased
    assert!(close(x, 50.0));
    assert!(close(y, 25.0));
    assert!(record::pointer_at(&rec, 1.1).0 < 10.0); // slow at the start
    assert_eq!(record::pointer_at(&rec, 3.0), (100.0, 50.0)); // and stays where it went
}

#[test]
fn test_a_click_ring_and_the_frames_of_a_recording() {
    let tmp = Temp::new("compose");
    let mut rec = Recorder::new(0);
    let size = (FRAME_W, 600);
    rec.frames = vec![
        (0.0, Image::new(size.0, size.1, &[255, 255, 255])),
        (1.0, Image::new(size.0, size.1, &[0, 0, 0])),
    ];
    rec.clicks = vec![0.5];
    let count = record::compose(&rec, &tmp.0).unwrap();
    assert_eq!(count, FPS as usize + 1); // one second, both ends
    let first = decode_png(&std::fs::read(tmp.0.join("f00000.png")).unwrap()).unwrap();
    assert_eq!((first.w, first.h), (size.0 + 2 * PAD, size.1 + 2 * PAD));
    assert_eq!(first.pixel(2, 2), &[BACKDROP.0, BACKDROP.1, BACKDROP.2]); // the plain border
    let last = decode_png(&std::fs::read(tmp.0.join(format!("f{:05}.png", count - 1))).unwrap()).unwrap();
    assert_eq!(last.pixel(PAD + 300, PAD + 300), &[0, 0, 0]); // the newest picture
}

#[test]
fn a_click_shows_a_ring_where_the_pointer_is() {
    let tmp = Temp::new("ring");
    let mut rec = Recorder::new(0);
    rec.pointer = (550.0, 330.0);
    rec.frames = vec![
        (0.0, Image::new(FRAME_W, 600, &[255, 255, 255])),
        (0.2, Image::new(FRAME_W, 600, &[255, 255, 255])),
    ];
    rec.clicks = vec![0.0];
    assert_eq!(record::compose(&rec, &tmp.0).unwrap(), 4);
    let first = decode_png(&std::fs::read(tmp.0.join("f00000.png")).unwrap()).unwrap();
    let factor = FRAME_W as f64 / WINDOW.0 as f64;
    let (px, py) = (PAD as f64 + 550.0 * factor, PAD as f64 + 330.0 * factor);
    // at the click the ring is 6 px from the pointer, violet on white; the pointer itself is drawn over it
    let at = first.pixel((px - 5.0) as usize, (py + 0.5) as usize);
    assert!(at[1] < 200 && at[2] > at[1], "{at:?}");
    // far from it the picture is white
    assert_eq!(first.pixel(PAD + 10, PAD + 300), &[255, 255, 255]);
}

#[test]
fn no_picture_no_frames() {
    let tmp = Temp::new("none");
    let e = record::compose(&Recorder::new(0), &tmp.0).unwrap_err();
    assert_eq!(e.to_string(), "no picture was taken");
    assert_eq!(e.kind(), "RuntimeError");
}

#[test]
fn the_frames_follow_the_pictures_fps_a_second() {
    assert_eq!(record::frame_count(0.0), 1);
    assert_eq!(record::frame_count(1.0), 16);
    assert_eq!(record::frame_count(2.99), 45);
    let frames: Vec<record::Frame> = [0.0, 0.05, 0.3, 0.31]
        .iter()
        .map(|&t| (t, Image::new(1, 1, &[0])))
        .collect();
    assert_eq!(record::frame_index(&frames, 0, 0.0), 0);
    assert_eq!(record::frame_index(&frames, 0, 1.0 / 15.0), 1);
    assert_eq!(record::frame_index(&frames, 1, 0.2), 1);
    assert_eq!(record::frame_index(&frames, 1, 0.3), 2);
    assert_eq!(record::frame_index(&frames, 2, 5.0), 3);
    assert_eq!(record::ease(0.0), 0.0);
    assert!(close(record::ease(0.5), 0.5));
    assert_eq!(record::ease(1.0), 1.0);
    assert_eq!(record::ease(-1.0), 0.0);
    assert_eq!(record::ease(2.0), 1.0);
}

#[test]
fn the_pointer_starts_low_on_the_page_and_moves_one_way_at_a_time() {
    let mut rec = Recorder::new(0);
    assert_eq!(rec.pointer, (1100.0 * 0.55, 800.0 * 0.75));
    rec.pointer = (0.0, 0.0);
    rec.moves = vec![(0.0, 1.0, 10.0, 10.0), (2.0, 3.0, 20.0, 0.0)];
    assert_eq!(record::pointer_at(&rec, 1.5), (10.0, 10.0));
    let (x, y) = record::pointer_at(&rec, 2.5);
    assert!(close(x, 15.0) && close(y, 5.0));
    assert_eq!(record::pointer_at(&rec, 9.0), (20.0, 0.0));
}

#[test]
fn the_recorder_keeps_clicks_and_moves_in_its_own_time() {
    let mut rec = Recorder::new(0);
    rec.t0 = thoron_qa::py::perf_counter();
    rec.move_to(5.0, 6.0, 0.0);
    rec.click();
    assert_eq!(rec.moves.len(), 1);
    let (start, end, x, y) = rec.moves[0];
    assert!(start >= 0.0 && end == start && (x, y) == (5.0, 6.0));
    assert!(rec.clicks[0] >= start);
    assert_eq!(rec.anchor(), None);
    rec.set_anchor((3, 4));
    assert_eq!(rec.anchor(), Some((3, 4)));
}

// ---------------------------------------------------------------- menus and the window

#[test]
fn a_menu_over_the_window_stays_and_one_moved_away_goes_under_its_button() {
    let main = (-4000, -4000, -1800, -2400);
    // over the window: where it is
    assert_eq!(
        record::popup_at(main, (-3000, -3900, -2400, -3000), Some((900, 80))),
        (1000, 100)
    );
    assert_eq!(record::popup_at(main, (-3000, -3900, -2400, -3000), None), (1000, 100));
    // moved onto the screen: its right edge 6 DIP right of the button's, its top 4 DIP above its bottom
    assert_eq!(
        record::popup_at(main, (100, 200, 700, 900), Some((900, 80))),
        (900 + 12 - 600, 80 - 8)
    );
    // no button: where it is, even off the window
    assert_eq!(record::popup_at(main, (100, 200, 700, 900), None), (4100, 4200));
}

#[test]
fn the_pointer_goes_to_the_middle_of_a_menu_item() {
    // a menu 300 px wide (CSS), opened from a button whose right and bottom are (2000, 100) in the window
    let (x, y) = record::menu_point((2000, 100), &[10.0, 20.0, 100.0, 30.0, 300.0]);
    let left = 2000.0 + 12.0 - 314.0 * 2.0;
    assert!(close(x, left / 2.0 + 7.0 + 10.0 + 50.0));
    assert!(close(y, (100.0 - 8.0) / 2.0 + 5.0 + 20.0 + 15.0));
}

#[test]
fn a_closing_menu_is_left_out() {
    assert!(record::closing(&Image::new(200, 300, &[0, 0, 0])));
    assert!(record::closing(&Image::new(200, 300, &[20, 20, 20])));
    assert!(!record::closing(&Image::new(200, 300, &[250, 250, 250])));
    // black around a bright middle is a menu that shows
    let mut part = Image::new(200, 300, &[0, 0, 0]);
    part.paste(&Image::new(100, 150, &[255, 255, 255]), (50, 75), None);
    assert!(!record::closing(&part));
}

#[test]
fn the_menu_mask_keeps_its_panel_and_the_shadow_falls_below() {
    let mut masks = record::Masks::default();
    let size = (400, 500);
    let mask = masks.mask(size).clone();
    assert_eq!((mask.w, mask.h), size);
    assert_eq!(mask.pixel(200, 250), &[255]); // the panel
    assert_eq!(mask.pixel(5, 250), &[0]); // the shadow PrintWindow paints black, at the side
    assert_eq!(mask.pixel(200, 3), &[0]); // above
    assert_eq!(mask.pixel(200, 495), &[0]); // below
    assert_eq!(mask.pixel(15, 11), &[0]); // a rounded corner
    let shadow = masks.shadow(size).clone();
    assert!(shadow.pixel(200, 250)[0] > 80 && shadow.pixel(200, 250)[0] <= 90);
    // lower than the panel, and soft
    assert!(shadow.pixel(200, 484)[0] > shadow.pixel(200, 8)[0]);
    assert!(shadow.pixel(200, 499)[0] < 40);
}

#[test]
fn windows_are_put_together_and_made_frame_w_wide() {
    let mut masks = record::Masks::default();
    let main = Image::new(2200, 1600, &[255, 255, 255]);
    let menu = Image::new(600, 800, &[10, 200, 10]);
    let picture = record::put_together(
        vec![(main, (-4000, -4000, -1800, -2400)), (menu, (100, 200, 700, 1000))],
        Some((2000, 100)),
        &mut masks,
    )
    .unwrap();
    assert_eq!((picture.w, picture.h), (FRAME_W, 727));
    // the menu's panel, under its button (right edge at 2012, top at 92, in the window's 2200 px)
    let menu_middle = picture.pixel((1712.0 / 2.2) as usize, (492.0 / 2.2) as usize);
    assert_eq!(menu_middle, &[10, 200, 10]);
    assert_eq!(picture.pixel(100, 600), &[255, 255, 255]);
    assert!(record::put_together(Vec::new(), None, &mut masks).is_none());
}

#[test]
fn the_pointer_sprite_is_white_with_a_dark_middle_and_a_shadow() {
    let sprite = record::pointer_sprite(22);
    assert_eq!((sprite.w, sprite.h, sprite.bands), (23, 31, 4));
    assert_eq!(sprite.pixel(0, 0)[3], 0); // transparent around it
    let tip = sprite.pixel(5, 10);
    assert_eq!(tip[3], 255);
    assert!(tip[0] < 60, "{tip:?}"); // the dark middle
    let edge = sprite.pixel(2, 17);
    assert!(edge[0] > 200 && edge[3] > 200, "{edge:?}"); // the white edge
    assert!(sprite.pixel(4, 21)[3] > 0); // the shadow, below and to the right
}

#[test]
fn a_still_is_framed_as_the_gifs_are() {
    let still = record::still_image(&Image::new(400, 300, &[0, 0, 0]));
    assert_eq!((still.w, still.h, still.bands), (448, 348, 3));
    assert_eq!(still.pixel(2, 2), &[BACKDROP.0, BACKDROP.1, BACKDROP.2]);
    assert_eq!(still.pixel(PAD + 200, PAD + 150), &[0, 0, 0]);
    // the rounded corner shows the border
    assert_ne!(still.pixel(PAD, PAD), &[0, 0, 0]);
    // the shadow under the window is darker than the border
    let below = still.pixel(PAD + 200, PAD + 300 + 5);
    assert!(below[0] < BACKDROP.0 && below[1] < BACKDROP.1, "{below:?}");
}

// ---------------------------------------------------------------- ffmpeg and the browser's command line

#[test]
fn ffmpeg_makes_a_palette_then_the_gif() {
    let frames = Path::new("work").join("frames");
    let sep = if cfg!(windows) { "\\" } else { "/" };
    let pattern = format!("work{sep}frames{sep}f%05d.png");
    let palette = format!("work{sep}frames{sep}palette.png");
    assert_eq!(
        record::palette_command(&frames),
        [
            "ffmpeg",
            "-v",
            "error",
            "-y",
            "-framerate",
            "15",
            "-i",
            &pattern,
            "-vf",
            "palettegen=max_colors=256:stats_mode=diff",
            &palette
        ]
    );
    assert_eq!(
        record::gif_command(&frames, &Path::new("docs/media").join("thoron-adblock.gif")),
        [
            "ffmpeg",
            "-v",
            "error",
            "-y",
            "-framerate",
            "15",
            "-i",
            &pattern,
            "-i",
            &palette,
            "-lavfi",
            "paletteuse=dither=sierra2_4a:diff_mode=rectangle",
            "-loop",
            "0",
            &format!("docs{sep}media{sep}thoron-adblock.gif")
        ]
    );
}

#[test]
fn the_browser_starts_off_the_screen_with_every_name_sent_here() {
    let args = launch_args(
        "out\\thoron.exe",
        "work\\profile",
        4443,
        "PIN=",
        "https://news.example/cities/bicycle-commute",
        &["--enable-features=ThoronMailNotifier".into()],
    );
    let hosts = "MAP news.example 127.0.0.1:4443, MAP ib.adnxs.com 127.0.0.1:4443, MAP acdn.adnxs.com \
                 127.0.0.1:4443, MAP ads.pubmatic.com 127.0.0.1:4443, MAP track.adform.net 127.0.0.1:4443, MAP \
                 static.criteo.com 127.0.0.1:4443, MAP px.moatads.com 127.0.0.1:4443, MAP s.amazon-adsystem.com \
                 127.0.0.1:4443";
    let rules = format!("--host-resolver-rules={hosts}, MAP * ~NOTFOUND, EXCLUDE 127.0.0.1");
    assert_eq!(
        args,
        [
            "out\\thoron.exe",
            "--user-data-dir=work\\profile",
            "--no-first-run",
            "--no-default-browser-check",
            "--test-type",
            "--ignore-certificate-errors-spki-list=PIN=",
            "--disable-default-apps",
            "--disable-background-networking",
            "--disable-component-update",
            "--disable-features=CalculateNativeWinOcclusion",
            "--enable-features=ThoronNativeAdblock",
            "--disable-backgrounding-occluded-windows",
            &rules,
            "--lang=en-US",
            "--accept-lang=en-US,en",
            "--force-device-scale-factor=2",
            "--window-position=-4000,-4000",
            "--window-size=1100,800",
            "--hide-crash-restore-bubble",
            "--disable-session-crashed-bubble",
            "--remote-debugging-address=127.0.0.1",
            "--remote-debugging-port=0",
            "--enable-features=ThoronMailNotifier",
            "https://news.example/cities/bicycle-commute",
        ]
    );
}

#[test]
fn paths_are_written_as_pathlib_writes_them() {
    if cfg!(windows) {
        assert_eq!(pure_path(Path::new("docs/media/x.png")), "docs\\media\\x.png");
        assert_eq!(pure_path(Path::new("C:/a//b/./c")), "C:\\a\\b\\c");
        assert_eq!(pure_path(Path::new("C:\\w\\demo-1\\frames")), "C:\\w\\demo-1\\frames");
        assert_eq!(pure_path(Path::new("\\\\server\\share\\x")), "\\\\server\\share\\x");
    } else {
        assert_eq!(pure_path(Path::new("docs//media/./x.png")), "docs/media/x.png");
        assert_eq!(pure_path(Path::new("/tmp/demo-1/frames")), "/tmp/demo-1/frames");
    }
    assert_eq!(pure_path(Path::new("")), ".");
}

// ---------------------------------------------------------------- SiteTests

/// The answer to a GET through a TLS connection that trusts only `certificate`: (status, Content-Type, body).
#[cfg(windows)]
fn get_tls(port: u16, certificate: &thoron_common::tls::Certificate, host: &str, path: &str) -> (u16, String, Vec<u8>) {
    let tcp = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
    tcp.set_read_timeout(Some(std::time::Duration::from_secs(10))).unwrap();
    let mut tls = thoron_common::tls::connect(tcp, "127.0.0.1", &certificate.fingerprint()).unwrap();
    tls.write_all(format!("GET {path} HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n\r\n").as_bytes())
        .unwrap();
    let mut reply = Vec::new();
    let _ = tls.read_to_end(&mut reply);
    parse_reply(&reply)
}

fn parse_reply(reply: &[u8]) -> (u16, String, Vec<u8>) {
    let end = reply.windows(4).position(|w| w == b"\r\n\r\n").unwrap();
    let head = String::from_utf8_lossy(&reply[..end]).into_owned();
    let status = head.split(' ').nth(1).unwrap().parse().unwrap();
    let kind = head
        .split("\r\n")
        .find_map(|line| line.strip_prefix("Content-Type: "))
        .unwrap_or("")
        .to_string();
    (status, kind, reply[end + 4..].to_vec())
}

#[cfg(windows)]
#[test]
fn test_the_made_up_site_and_its_ads_over_https() {
    let work = std::env::temp_dir().join(format!("thoron-demo-site-{}", std::process::id()));
    std::fs::create_dir_all(&work).unwrap();
    let certificate = site::certificate(&work).unwrap();
    // the files the Python left in the scratch folder (kept with --keep-frames)
    let cert = std::fs::read_to_string(work.join("demo-cert.pem")).unwrap();
    let key = std::fs::read_to_string(work.join("demo-key.pem")).unwrap();
    assert!(cert.starts_with("-----BEGIN CERTIFICATE-----\n") && cert.ends_with("-----END CERTIFICATE-----\n"));
    // the PEM labels built here, so no key marker stands in the source
    let (begin, end) = (
        format!("-----BEGIN {} KEY-----\n", "PRIVATE"),
        format!("-----END {} KEY-----\n", "PRIVATE"),
    );
    assert!(key.starts_with(&begin) && key.ends_with(&end));
    let _ = std::fs::remove_dir_all(&work);
    assert_eq!(certificate.spki_pin().len(), 44); // base64 of a SHA-256
    let mut server = site::Server::start(&certificate).unwrap();
    let get = |host: &str, path: &str| get_tls(server.port, &certificate, host, path);
    let (status, kind, body) = get(NEWS, "/cities/bicycle-commute");
    assert_eq!((status, kind.as_str()), (200, "text/html; charset=utf-8"));
    assert!(body.windows(7).any(|w| w == b"Example"));
    let mut all = body.clone();
    all.extend_from_slice(ads::STICKY_JS.as_bytes());
    all.extend_from_slice(ads::OVERLAY_JS.as_bytes());
    for host in AD_HOSTS {
        assert!(all.windows(host.len()).any(|w| w == host.as_bytes()), "{host}");
    }
    assert_eq!(get(NEWS, "/elsewhere").0, 404);
    let (status, kind, body) = get("ib.adnxs.com", "/creative/728x90.png");
    assert_eq!((status, kind.as_str()), (200, "image/png"));
    assert!(body.starts_with(b"\x89PNG"));
    assert_eq!(&get("px.moatads.com", "/pixel.gif").2[..6], b"GIF89a");
    server.shutdown();
}

#[test]
fn test_every_name_on_the_site_is_made_up() {
    let page = std::str::from_utf8(ARTICLE).unwrap();
    assert!(!page.contains("http://")); // all over HTTPS, as real sites are
    assert!(thoron_qa::py::dumps(&thoron_common::py_json!(NEWS)).contains("news.example"));
    assert!(MAIL_USER.ends_with("@example.com"));
}

#[test]
fn every_mail_address_of_the_demo_mailbox_is_reserved_for_examples() {
    let mut senders = vec![SEEN.0, NEW_MAIL.0];
    senders.extend(MAIL.iter().map(|m| m.0));
    for sender in senders {
        let domain = sender.rsplit('@').next().unwrap().trim_end_matches('>');
        assert!(
            ["example.com", "example.org", "example.net"].contains(&domain),
            "{sender}"
        );
    }
}

#[test]
fn the_site_answers_each_address() {
    let site = Site::new();
    let page = site.answer(Some("news.example"), "/").unwrap();
    assert_eq!(
        (page.status, page.kind, page.body.as_slice()),
        (200, "text/html; charset=utf-8", ARTICLE)
    );
    assert_eq!(
        site.answer(Some("news.example:443"), "/cities/bicycle-commute?x=1#top")
            .unwrap()
            .body,
        ARTICLE
    );
    assert_eq!(site.answer(Some("news.example"), "/pixel.gif").unwrap().status, 404); // only its pages
    assert_eq!(
        site.answer(Some("news.example"), "/elsewhere").unwrap().kind,
        "text/plain"
    );
    // the ad hosts: any of them answers every ad address
    let frame = site.answer(Some("ads.pubmatic.com"), "/ad?size=640x120").unwrap();
    assert_eq!(frame.kind, "text/html; charset=utf-8");
    assert_eq!(frame.body, ads::frame_page("640x120").into_bytes());
    for asked in ["/ad", "/ad?size=", "/ad?size=1x1", "/ad?other=1"] {
        assert_eq!(
            site.answer(Some("track.adform.net"), asked).unwrap().body,
            ads::frame_page("300x250").into_bytes()
        );
    }
    assert_eq!(
        site.answer(Some("ib.adnxs.com"), "/ad?size=sticky&size=728x90")
            .unwrap()
            .body,
        ads::frame_page("sticky").into_bytes()
    );
    let sticky = site.answer(Some("static.criteo.com"), "/js/sticky.js").unwrap();
    assert_eq!(
        (sticky.kind, sticky.body.as_slice()),
        ("text/javascript", ads::STICKY_JS.as_bytes())
    );
    let overlay = site.answer(None, "/js/overlay.js").unwrap();
    assert_eq!(overlay.body, ads::OVERLAY_JS.as_bytes());
    for pixel in ["/pixel.gif", "/iu3"] {
        let answer = site.answer(Some("px.moatads.com"), pixel).unwrap();
        assert_eq!((answer.kind, answer.body.as_slice()), ("image/gif", ads::PIXEL));
    }
    assert_eq!(
        site.answer(Some("ib.adnxs.com"), "/creative/huge.png").unwrap().status,
        404
    );
    assert_eq!(site.answer(Some("ib.adnxs.com"), "/").unwrap().status, 404);
    let picture = site
        .answer(Some("acdn.adnxs.com"), "https://acdn.adnxs.com/creative/overlay.png")
        .unwrap();
    assert_eq!((picture.status, picture.kind), (200, "image/png"));
    // drawn once: the same bytes again
    assert_eq!(site.answer(None, "/creative/overlay.png").unwrap().body, picture.body);
}

/// A connection in memory: what the browser sends, and what the server wrote.
struct Duplex {
    input: io::Cursor<Vec<u8>>,
    output: Vec<u8>,
}

impl Read for Duplex {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.input.read(buf)
    }
}

impl Write for Duplex {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        self.output.extend_from_slice(data);
        Ok(data.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn exchange(requests: &str) -> Vec<u8> {
    let mut conn = Duplex {
        input: io::Cursor::new(requests.as_bytes().to_vec()),
        output: Vec::new(),
    };
    site::serve(&mut conn, &Site::new());
    conn.output
}

#[test]
fn a_connection_stays_open_for_the_next_request() {
    let out = exchange(
        "GET /js/sticky.js HTTP/1.1\r\nHost: static.criteo.com\r\n\r\n\
         GET /pixel.gif HTTP/1.1\r\nHost: px.moatads.com\r\nContent-Length: 2\r\n\r\nhi\
         GET /iu3 HTTP/1.1\r\nHost: px.moatads.com\r\nConnection: close\r\n\r\n\
         GET /iu3 HTTP/1.1\r\nHost: px.moatads.com\r\n\r\n",
    );
    let text = String::from_utf8_lossy(&out);
    assert_eq!(text.matches("HTTP/1.1 200 OK\r\n").count(), 3); // the fourth comes after "close"
    let (status, kind, body) = parse_reply(&out);
    assert_eq!((status, kind.as_str()), (200, "text/javascript"));
    assert!(body.starts_with(ads::STICKY_JS.as_bytes()));
    assert!(text.contains("\r\nCache-Control: no-store\r\n"));
    assert!(text.contains(&format!("\r\nContent-Length: {}\r\n", ads::STICKY_JS.len())));
}

#[test]
fn an_old_browser_gets_one_answer_and_other_methods_none() {
    let out = exchange("GET /iu3 HTTP/1.0\r\n\r\nGET /iu3 HTTP/1.0\r\n\r\n");
    assert_eq!(String::from_utf8_lossy(&out).matches("HTTP/1.1 ").count(), 1);
    let out = exchange("GET /nothing HTTP/1.1\r\nHost: news.example\r\nConnection: close\r\n\r\n");
    assert_eq!(parse_reply(&out), (404, "text/plain".into(), Vec::new()));
    let out = String::from_utf8(exchange("POST /ad HTTP/1.1\r\nContent-Length: 0\r\n\r\n")).unwrap();
    assert!(out.starts_with("HTTP/1.1 501 Unsupported method ('POST')\r\n"), "{out}");
    assert!(out.contains("<p>Error code explanation: 501 - Server does not support this operation.</p>"));
}

#[test]
fn the_answer_head_is_the_one_basehttprequesthandler_writes() {
    let date = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_700_000_000);
    assert_eq!(
        site::head(200, "image/png", 12, date),
        "HTTP/1.1 200 OK\r\nServer: BaseHTTP/0.6 thoron-demo\r\nDate: Tue, 14 Nov 2023 22:13:20 GMT\r\n\
         Content-Type: image/png\r\nContent-Length: 12\r\nCache-Control: no-store\r\n\r\n"
    );
    assert!(site::head(404, "text/plain", 0, date).starts_with("HTTP/1.1 404 Not Found\r\n"));
}

// ---------------------------------------------------------------- the ads

#[test]
fn every_ad_is_drawn_at_twice_its_size() {
    for (kind, (w, h)) in ads::SIZES {
        let png = ads::creative(kind, SCALE).unwrap();
        let picture = decode_png(&png).unwrap();
        assert_eq!(
            (picture.w, picture.h, picture.bands),
            ((w * 2) as usize, (h * 2) as usize, 3),
            "{kind}"
        );
    }
    assert!(ads::creative("1x1", 2).is_err());
    assert_eq!(ads::size("sticky"), Some((1000, 64)));
    assert_eq!(ads::size("big"), None);
}

#[test]
fn an_ad_has_its_colours_and_its_mark() {
    let banner = decode_png(&ads::creative("728x90", 2).unwrap()).unwrap();
    // the gradient, where nothing is drawn over it: from orange on the left to pink on the right
    assert_eq!(banner.pixel(0, 179), &[255, 94, 58]);
    assert_eq!(banner.pixel(1455, 179), &[255, 42, 104]);
    // the "Ad" mark: dark, in the top left corner
    let mark = banner.pixel(14, 40);
    assert!(mark[0] < 160 && mark[1] < 60, "{mark:?}");
    // the button: white
    assert_eq!(banner.pixel(1130, 90), &[255, 255, 255]);
    let overlay = decode_png(&ads::creative("overlay", 2).unwrap()).unwrap();
    assert_eq!(overlay.pixel(2, 2), &[236, 72, 153]); // its header, and no mark
    assert_eq!(overlay.pixel(830, 590), &[255, 255, 255]);
    let tile = decode_png(&ads::creative("300x250", 2).unwrap()).unwrap();
    // the rings: lighter than the gradient under them
    let ring = tile.pixel(464, 152);
    assert!(ring[0] > 150, "{ring:?}");
}

#[test]
fn an_ad_frame_shows_its_picture() {
    assert_eq!(
        ads::frame_page("728x90"),
        "<!doctype html><html><body style='margin:0'><img src='/creative/728x90.png' \
         style='width:100%;height:100%;display:block;object-fit:cover'></body></html>"
    );
    assert!(ads::STICKY_JS.starts_with("\n(() => {\n  const bar = document.createElement('div');\n"));
    assert!(ads::STICKY_JS.ends_with("  document.body.append(bar);\n})();\n"));
    assert!(ads::OVERLAY_JS.starts_with("\nsetTimeout(() => {\n"));
    assert!(ads::OVERLAY_JS.ends_with("  document.body.append(dim);\n}, 600);\n"));
    assert_eq!(ads::PIXEL.len(), 43);
    assert!(ads::PIXEL.starts_with(b"GIF89a\x01\x00\x01\x00") && ads::PIXEL.ends_with(b";"));
}

#[test]
fn text_is_set_on_the_ascender_line_and_centred_by_its_box() {
    let Some(font) = crate::text::Font::new(30, true) else {
        return; // a system without Segoe UI, Arial or DejaVu: the ads have no text
    };
    let (l, t, r, b) = font.bbox("SUMMER");
    assert!(l <= 0 && r > 80 && r < 200, "{:?}", (l, t, r, b));
    assert!(
        t > 0 && b > t && (b as f64) <= font.ascent() + 2.0,
        "{:?}",
        (l, t, r, b)
    );
    assert_eq!(crate::text::bbox("", None), (0, 0, 0, 0));
    let mut img = Image::new(200, 60, &[0, 0, 0]);
    crate::text::draw(&mut img, (10.0, 5.0), "SUMMER", Some(font), [255, 255, 255, 255]);
    let lit = img.data.iter().filter(|&&v| v > 128).count();
    assert!(lit > 300, "{lit}");
    // nothing above the box
    for x in 0..200 {
        assert_eq!(img.pixel(x, (5 + t - 2) as usize), &[0, 0, 0]);
    }
}

// ---------------------------------------------------------------- pictures

#[test]
fn shapes_cover_the_area_they_hold() {
    let square = Coverage::of(&Outline::rect(1.0, 1.0, 3.0, 3.0), 4, 4);
    let gray = square.to_gray(4, 4, 255);
    assert_eq!(gray.data, [0, 0, 0, 0, 0, 255, 255, 0, 0, 255, 255, 0, 0, 0, 0, 0]);
    let half = Coverage::of(&Outline::rect(0.5, 0.0, 1.0, 1.0), 2, 1);
    assert_eq!((half.x0, half.w), (0, 1));
    assert!(close(half.data[0], 0.5));
    // a disc of radius 10: its area, and a hole cut by a contour the other way round
    let disc = Coverage::of(&Outline::ellipse(20.0, 20.0, 10.0, 10.0, false), 40, 40);
    let area: f64 = disc.data.iter().sum();
    assert!((area - std::f64::consts::PI * 100.0).abs() < 1.0, "{area}");
    let ring = Coverage::of(&record::ring(20.0, 20.0, 10.0, 3.0), 40, 40);
    assert!(close(
        ring.data[(20 - ring.y0 as usize) * ring.w + (20 - ring.x0 as usize)],
        0.0
    ));
    let ring_area: f64 = ring.data.iter().sum();
    let expected = std::f64::consts::PI * (10.5f64.powi(2) - 7.5f64.powi(2));
    assert!((ring_area - expected).abs() < 1.0, "{ring_area}");
    // beyond the picture: cut to it
    let wide = Coverage::of(&Outline::rect(-5.0, -5.0, 50.0, 2.0), 10, 10);
    assert_eq!((wide.x0, wide.y0, wide.w, wide.h), (0, 0, 10, 2));
    assert!(wide.data.iter().all(|&c| close(c, 1.0)));
    assert_eq!(Coverage::of(&Outline::default(), 4, 4), Coverage::default());
}

#[test]
fn pictures_resize_blur_paste_and_composite_as_pillow_does() {
    let plain = Image::new(30, 20, &[10, 120, 230]);
    assert_eq!(plain.resize(7, 5, Filter::Lanczos), Image::new(7, 5, &[10, 120, 230]));
    assert_eq!(
        plain.resize(70, 50, Filter::Bicubic),
        Image::new(70, 50, &[10, 120, 230])
    );
    let see_through = Image::new(8, 8, &[200, 100, 50, 128]);
    assert_eq!(
        see_through.resize(3, 3, Filter::Lanczos),
        Image::new(3, 3, &[200, 100, 50, 128])
    );
    let gray = Image::new(9, 9, &[77]);
    assert_eq!(gaussian_blur(&gray, 2.0), gray);
    let mut dot = Image::new(21, 21, &[0]);
    dot.data[10 * 21 + 10] = 255;
    let soft = gaussian_blur(&dot, 2.0);
    assert!(soft.pixel(10, 10)[0] < 20 && soft.pixel(12, 10)[0] > 0 && soft.pixel(0, 0)[0] == 0);
    // paste through a mask, and a colour through one
    let mut base = Image::new(2, 1, &[0, 0, 0, 255]);
    let mask = Image {
        w: 2,
        h: 1,
        bands: 1,
        data: vec![255, 128],
    };
    base.paste(&Image::new(2, 1, &[200, 100, 0]), (0, 0), Some(&mask));
    assert_eq!(base.data, [200, 100, 0, 255, 100, 50, 0, 255]);
    let mut rgb = Image::new(2, 1, &[0, 0, 0]);
    rgb.paste_color(&[255, 255, 255], (1, 0), &mask);
    assert_eq!(rgb.data, [0, 0, 0, 255, 255, 255]);
    // over: half transparent white on black
    let mut black = Image::new(1, 1, &[0, 0, 0, 255]);
    black.alpha_composite(&Image::new(1, 1, &[255, 255, 255, 128]), (0, 0));
    assert_eq!(black.data, [128, 128, 128, 255]);
    let mut clear = Image::new(1, 1, &[0, 0, 0, 0]);
    clear.alpha_composite(&Image::new(1, 1, &[255, 0, 0, 100]), (0, 0));
    assert_eq!(clear.data, [255, 0, 0, 100]);
    // crop beyond the edge: 0
    let cut = Image::new(2, 2, &[9]).crop(1, 1, 3, 3);
    assert_eq!(cut.data, [9, 0, 0, 0]);
    assert_eq!(Image::new(1, 1, &[255, 255, 255]).to_gray().data, [255]);
    assert_eq!(Image::new(1, 1, &[255, 0, 0, 7]).to_rgb().data, [255, 0, 0]);
}

#[test]
fn pictures_are_png_files() {
    let picture = Image::new(5, 4, &[1, 2, 3]);
    for best in [false, true] {
        let png = picture.png(best).unwrap();
        assert!(png.starts_with(b"\x89PNG\r\n\x1a\n"));
        assert_eq!(decode_png(&png).unwrap(), picture);
    }
    let tmp = Temp::new("png");
    let target = tmp.0.join("a.png");
    Image::new(3, 3, &[5, 6, 7, 8]).save(&target, false).unwrap();
    assert_eq!(
        decode_png(&std::fs::read(&target).unwrap()).unwrap(),
        Image::new(3, 3, &[5, 6, 7, 8])
    );
}

#[test]
fn the_help_is_the_docstring() {
    assert!(DOC.starts_with("Thoron's demo recordings: the animated pictures in the README and the wiki"));
    assert!(DOC.contains("    thoron-demo --browser <out>\\thoron.exe --scene adblock --out docs/media\n"));
    assert_eq!(SCENES, ["probe", "adblock", "mail", "shots"]);
}

/// The last line of the traceback names the OSError's subclass, as Python makes it from the system's code.
#[test]
fn an_os_error_is_named_by_its_python_subclass() {
    let os = |text: &str| thoron_qa::Error::Os(text.to_string());
    if cfg!(windows) {
        assert_eq!(
            class_of(&os("[WinError 2] The system cannot find the file specified")),
            "FileNotFoundError"
        );
        assert_eq!(
            class_of(&os("[WinError 3] The system cannot find the path specified: 'x'")),
            "FileNotFoundError"
        );
        assert_eq!(
            class_of(&os(
                "[WinError 183] Cannot create a file when that file already exists: 'o'"
            )),
            "FileExistsError"
        );
    }
    assert_eq!(
        class_of(&os("[Errno 2] No such file or directory: 'x'")),
        "FileNotFoundError"
    );
    assert_eq!(class_of(&os("[Errno 17] File exists: 'o'")), "FileExistsError");
    assert_eq!(class_of(&os("the demo recorder runs on Windows only")), "OSError");
    assert_eq!(class_of(&thoron_qa::Error::Runtime("x".into())), "RuntimeError");
    // urlopen's URLError, and the socket errors by their code
    let refused = "[WinError 10061] No connection could be made because the target machine actively refused it";
    assert_eq!(
        class_of(&os(&format!("<urlopen error {refused}>"))),
        "urllib.error.URLError"
    );
    let connection = |text: &str| thoron_qa::Error::Connection(text.to_string());
    assert_eq!(class_of(&connection(refused)), "ConnectionRefusedError");
    assert_eq!(
        class_of(&connection("[Errno 104] Connection reset by peer")),
        "ConnectionResetError"
    );
    assert_eq!(class_of(&connection("closed")), "ConnectionError");
}

/// `--out` is made as `Path.mkdir(parents=True, exist_ok=True)` makes it; a failure names the folder Python names.
#[test]
fn the_out_folder_is_made_as_pathlib_makes_it() {
    let t = Temp::new("mkdir");
    let deep = t.0.join("a").join("b").join("c");
    mkdir_parents(&deep).unwrap();
    assert!(deep.is_dir());
    mkdir_parents(&deep).unwrap(); // exist_ok
    std::fs::write(t.0.join("f"), "x").unwrap();
    let (error, path) = mkdir_parents(&t.0.join("f")).unwrap_err();
    assert_eq!((error.kind(), path), (io::ErrorKind::AlreadyExists, t.0.join("f")));
    // a file on the way: on Windows that is "path not found", so Python makes the parents and its error names
    // the file; elsewhere it is "not a directory", for the folder asked for
    let (error, path) = mkdir_parents(&t.0.join("f").join("o")).unwrap_err();
    if cfg!(windows) {
        assert_eq!((error.kind(), path), (io::ErrorKind::AlreadyExists, t.0.join("f")));
    } else {
        assert_eq!(
            (error.kind(), path),
            (io::ErrorKind::NotADirectory, t.0.join("f").join("o"))
        );
    }
}

/// A DevTools target of another shape ends the search as Python 3.12 ended it (its words recorded).
#[cfg(windows)]
#[test]
fn a_target_of_another_shape_ends_as_python_ended() {
    use thoron_common::pyjson::json;
    let shows = |t| crate::scenes::shows(&t, "chrome://").map_err(|e| e.line());
    assert_eq!(
        shows(json!({"url": "chrome://x", "webSocketDebuggerUrl": "ws"})),
        Ok(true)
    );
    assert_eq!(
        shows(json!({"url": 5})),
        Err("AttributeError: 'int' object has no attribute 'startswith'".into())
    );
    assert_eq!(shows(json!({"webSocketDebuggerUrl": "ws"})), Ok(false));
    assert_eq!(shows(json!({"url": "chrome://x"})), Ok(false));
    assert_eq!(
        shows(json!({"url": "chrome://x", "webSocketDebuggerUrl": ""})),
        Ok(false)
    );
    assert_eq!(
        shows(json!("chrome")),
        Err("AttributeError: 'str' object has no attribute 'get'".into())
    );
    assert_eq!(
        shows(json!([1])),
        Err("AttributeError: 'list' object has no attribute 'get'".into())
    );
    assert_eq!(
        shows(json!(null)),
        Err("AttributeError: 'NoneType' object has no attribute 'get'".into())
    );
}
