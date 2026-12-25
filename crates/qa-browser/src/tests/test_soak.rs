// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The tests of `thoron-qa-browser soak`: the memory-leak soak test (ROADMAP Q.4), its verdict, the process tree, the
//! test pages and the report.

use std::cell::{Cell, RefCell};
use std::io::Read;
use std::path::Path;
use std::rc::Rc;

use thoron_common::pyjson::{json, Value};
use thoron_common::pyrandom::Random;
use thoron_qa::error::{Error, Result};
use thoron_qa::http;

use super::{assert_almost, assert_near, Temp};
use crate::soak::{self, Proc, SoakResult, Verdict};

/// Python's `random.Random` with its `gauss()`.
struct Gauss {
    rnd: Random,
    next: Option<f64>,
}

impl Gauss {
    fn new(seed: i64) -> Gauss {
        Gauss {
            rnd: Random::new(seed),
            next: None,
        }
    }

    fn gauss(&mut self, mu: f64, sigma: f64) -> f64 {
        let z = match self.next.take() {
            Some(z) => z,
            None => {
                let x2pi = self.rnd.random() * std::f64::consts::TAU;
                let g2rad = (-2.0 * (1.0 - self.rnd.random()).ln()).sqrt();
                self.next = Some(x2pi.sin() * g2rad);
                x2pi.cos() * g2rad
            }
        };
        mu + z * sigma
    }
}

/// What `series()` is given.
struct S {
    level: f64,
    count: usize,
    every: f64,
    per_hour: f64,
    noise: f64,
    seed: i64,
    step_at: Option<usize>,
    step: f64,
}

impl Default for S {
    fn default() -> S {
        S {
            level: 400.0,
            count: 97,
            every: 300.0,
            per_hour: 0.0,
            noise: 0.0,
            seed: 1,
            step_at: None,
            step: 0.0,
        }
    }
}

/// Settled samples: `count` of them, one every `every` seconds (97 every 5 minutes: an 8 h run).
fn series(s: S) -> Vec<(f64, f64)> {
    let mut rnd = Gauss::new(s.seed);
    let mut out = Vec::new();
    for i in 0..s.count {
        let noise = if s.noise != 0.0 { rnd.gauss(0.0, s.noise) } else { 0.0 };
        let mb = s.level + s.per_hour * i as f64 * s.every / 3600.0 + noise;
        let step = if s.step_at.is_some_and(|at| i >= at) {
            s.step
        } else {
            0.0
        };
        out.push((i as f64 * s.every, mb + step));
    }
    out
}

fn analyse(samples: &[(f64, f64)]) -> Verdict {
    soak::analyse(samples, soak::THRESHOLD_MB_PER_HOUR)
}

#[test]
fn test_steady() {
    let v = analyse(&series(S::default()));
    assert!(v.judged);
    assert!(!v.leak);
    assert_eq!((v.slope, v.growth, v.noise), (0.0, 0.0, 0.0));
    assert_eq!((v.samples, v.judged_samples), (97, 49));
    assert_almost(v.hours, 4.0, 7);
}

#[test]
fn test_noisy_but_flat() {
    for seed in 0..25 {
        assert!(
            !analyse(&series(S {
                noise: 8.0,
                seed,
                ..S::default()
            }))
            .leak,
            "seed {seed}"
        );
        // a 10-minute run, a sample every 30 s: the same noise is far steeper per hour, and still no leak
        let short = series(S {
            noise: 8.0,
            seed,
            count: 21,
            every: 30.0,
            ..S::default()
        });
        assert!(!analyse(&short).leak, "seed {seed}");
    }
}

#[test]
fn test_leaking() {
    for seed in 0..25 {
        let v = analyse(&series(S {
            per_hour: 30.0,
            noise: 4.0,
            seed,
            ..S::default()
        }));
        assert!(v.leak, "seed {seed}");
        assert_near(v.slope, 30.0, 4.0);
        assert_near(v.growth, 120.0, 16.0);
    }
}

#[test]
fn test_a_slow_leak_under_the_limit_passes_and_a_lower_limit_catches_it() {
    let slow = series(S {
        per_hour: 4.0,
        ..S::default()
    });
    assert!(!analyse(&slow).leak);
    assert!(soak::analyse(&slow, 2.0).leak);
}

#[test]
fn test_a_step_up_then_flat() {
    // in the warm-up half and anywhere in the judged half
    for at in [5, 20, 47, 55, 60, 72, 80, 90] {
        let stepped = S {
            step_at: Some(at),
            step: 80.0,
            ..S::default()
        };
        assert!(!analyse(&series(stepped)).leak, "at {at}");
        let noisy = S {
            step_at: Some(at),
            step: 80.0,
            noise: 3.0,
            ..S::default()
        };
        assert!(!analyse(&series(noisy)).leak, "at {at}");
    }
}

#[test]
fn test_growth_that_stopped_is_not_a_leak() {
    // climbs 40 MB per hour through the third quarter of the run, flat in the last one
    let samples: Vec<(f64, f64)> = series(S::default())
        .iter()
        .map(|(t, _)| (*t, 400.0 + 40.0 * (t - 14400.0).clamp(0.0, 7200.0) / 3600.0))
        .collect();
    let v = analyse(&samples);
    assert!(v.slope > v.threshold);
    assert!(v.growth > v.floor);
    assert_eq!(v.tail_slope, 0.0);
    assert!(!v.leak);
}

#[test]
fn test_a_leak_that_starts_late_is_caught() {
    let samples: Vec<(f64, f64)> = series(S::default())
        .iter()
        .map(|(t, _)| (*t, 400.0 + 60.0 * (t - 21600.0).max(0.0) / 3600.0))
        .collect();
    assert!(analyse(&samples).leak);
}

#[test]
fn test_a_saw_tooth_is_not_a_leak() {
    let samples: Vec<(f64, f64)> = series(S::default())
        .iter()
        .enumerate()
        .map(|(i, (t, _))| (*t, 400.0 + 30.0 * (i % 6) as f64 / 6.0))
        .collect();
    assert!(!analyse(&samples).leak);
}

#[test]
fn test_growth_below_the_noise_floor_is_not_judged_a_leak() {
    // 40 MB per hour is a leak over 8 hours; over the judged 5 minutes of a 10-minute run it is 3 MB
    assert!(
        analyse(&series(S {
            per_hour: 40.0,
            ..S::default()
        }))
        .leak
    );
    let short = analyse(&series(S {
        per_hour: 40.0,
        count: 21,
        every: 30.0,
        ..S::default()
    }));
    assert!(short.slope > short.threshold);
    assert!(short.growth < short.floor);
    assert!(!short.leak);
}

#[test]
fn test_too_few_samples_are_not_judged() {
    let v = analyse(&series(S {
        count: soak::MIN_SETTLED - 1,
        per_hour: 500.0,
        ..S::default()
    }));
    assert_eq!((v.judged, v.leak, v.samples), (false, false, soak::MIN_SETTLED - 1));
    assert!(
        analyse(&series(S {
            count: soak::MIN_SETTLED,
            ..S::default()
        }))
        .judged
    );
}

#[test]
fn test_trend_line() {
    let line: Vec<(f64, f64)> = (0..20).map(|x| (x as f64, 2.0 * x as f64 + 1.0)).collect();
    assert_almost(soak::theil_sen(&line), 2.0, 7);
    assert_almost(soak::scatter(&line, 2.0), 0.0, 7);
    let mut wild = line[..8].to_vec();
    wild.extend([(8.0, 500.0), (9.0, -300.0)]);
    wild.extend_from_slice(&line[10..]);
    assert_almost(soak::theil_sen(&wild), 2.0, 7); // two outliers do not move it
    assert_eq!(soak::theil_sen(&[(1.0, 5.0)]), 0.0);
    assert_eq!(soak::theil_sen(&[(1.0, 5.0), (1.0, 9.0)]), 0.0);
    assert_almost(
        soak::scatter(&[(0.0, 0.0), (1.0, 2.0), (2.0, -2.0), (3.0, 0.0)], 0.0),
        1.4826,
        7,
    );
}

#[test]
fn test_noise_from_the_jumps() {
    assert_eq!(soak::jump_scatter(&[(0.0, 5.0)]), 0.0);
    // a steady climb is no noise
    assert_almost(
        soak::jump_scatter(&series(S {
            per_hour: 50.0,
            ..S::default()
        })),
        0.0,
        7,
    );
    // nor is one step
    let stepped = series(S {
        step_at: Some(40),
        step: 90.0,
        ..S::default()
    });
    assert_eq!(soak::jump_scatter(&stepped), 0.0);
    let mut rnd = Gauss::new(7);
    let noisy: Vec<(f64, f64)> = (0..2000)
        .map(|i| (i as f64, 300.0 + 2.0 * i as f64 + rnd.gauss(0.0, 6.0)))
        .collect();
    assert_near(soak::jump_scatter(&noisy), 6.0, 0.6);
    assert_near(soak::scatter(&noisy, 2.0), 6.0, 0.6);
}

#[test]
fn test_the_larger_noise_estimate_counts() {
    // few samples: the scatter around the line of the judged half can come out small by chance
    let samples = series(S {
        noise: 8.0,
        seed: 13,
        count: 21,
        every: 30.0,
        ..S::default()
    });
    let v = analyse(&samples);
    let half = &samples[samples.len() / 2..];
    assert!(v.noise > soak::scatter(half, soak::theil_sen(half)));
    assert_eq!(v.noise, soak::jump_scatter(&samples));
    assert_eq!(v.floor, soak::NOISE_TIMES * v.noise);
    assert!(!v.leak);
}

#[test]
fn test_waiting_until_the_processes_stand_still() {
    fn waited(counts: Vec<usize>, quiet: f64, limit: f64) -> (bool, f64) {
        let clock = Cell::new(0.0);
        let left = RefCell::new(counts);
        let mut count = || -> Result<usize> {
            let mut left = left.borrow_mut();
            Ok(if left.len() > 1 { left.remove(0) } else { left[0] })
        };
        let ok = soak::wait_quiet(&mut count, quiet, limit, &|s| clock.set(clock.get() + s), &|| {
            clock.get()
        })
        .unwrap();
        (ok, clock.get())
    }

    assert_eq!(waited(vec![9], 5.0, 30.0), (true, 5.0)); // still from the start
    assert_eq!(waited(vec![15, 12, 9], 5.0, 30.0), (true, 7.0)); // two more leave, then 5 s of quiet
    assert_eq!(waited(vec![15, 15, 15, 12, 9], 5.0, 30.0), (true, 9.0));
    assert_eq!(waited((1..=100).rev().collect(), 5.0, 30.0), (false, 30.0)); // never still: it gives up
    assert_eq!(waited(vec![9], 0.5, 30.0), (true, 0.5));
}

#[test]
fn test_a_sample_taken_before_the_browser_was_at_rest_has_one_note() {
    let gc = "garbage collection could not be forced: timed out";
    let restless = "the browser's processes did not stand still within 60 s";
    assert_eq!(soak::unsettled(String::new(), true, 60.0), None);
    assert_eq!(soak::unsettled(gc.into(), true, 60.0), Some(gc.into()));
    assert_eq!(soak::unsettled(String::new(), false, 60.0), Some(restless.into()));
    assert_eq!(
        soak::unsettled(gc.into(), false, 60.0),
        Some(format!("{gc}; {restless}"))
    );
}

#[test]
fn test_lengths_of_time() {
    let got: Vec<f64> = ["8h", "5m", "90s", "45", "1.5h", " 10 M "]
        .iter()
        .map(|t| soak::seconds(t).unwrap())
        .collect();
    assert_eq!(got, [28800.0, 300.0, 90.0, 45.0, 5400.0, 600.0]);
    for bad in ["", "0", "abc", "-5m", "5d", "h"] {
        assert!(soak::seconds(bad).is_err(), "{bad}");
    }
}

fn proc(pid: u64, ppid: u64, born: u64, cmd: &str, mb: u64) -> Proc {
    Proc {
        pid,
        ppid,
        born,
        cmd: cmd.into(),
        private: mb * 1_048_576,
    }
}

fn tree() -> Vec<Proc> {
    vec![
        proc(1, 0, 10, "init", 5),
        proc(10, 1, 100, "thoron.exe --user-data-dir=x about:blank", 100),
        proc(11, 10, 110, "thoron.exe --type=renderer --lang=en-US", 40),
        proc(12, 10, 105, "thoron.exe --type=gpu-process", 60),
        proc(
            13,
            10,
            106,
            "thoron.exe --type=utility --utility-sub-type=network.mojom.NetworkService",
            20,
        ),
        proc(
            14,
            10,
            103,
            "thoron.exe --type=crashpad-handler --monitor-self-argument=--type=crashpad-handler",
            6,
        ),
        proc(15, 14, 104, "thoron.exe --type=crashpad-handler", 6),
        proc(16, 10, 120, "thoron.exe --type=renderer --extension-process", 30),
        proc(20, 1, 50, "another.exe", 9999),
        proc(
            21,
            11,
            60,
            "orphan.exe: its parent 11 has gone, and the number went to a renderer",
            7777,
        ),
    ]
}

fn pids(procs: &[Proc]) -> Vec<u64> {
    let mut out: Vec<u64> = procs.iter().map(|p| p.pid).collect();
    out.sort();
    out
}

#[test]
fn test_family_is_every_descendant_and_nothing_else() {
    assert_eq!(pids(&soak::family(&tree(), 10).unwrap()), [10, 11, 12, 13, 14, 15, 16]);
}

#[test]
fn test_a_process_older_than_its_parent_number_is_not_a_child() {
    assert!(!pids(&soak::family(&tree(), 10).unwrap()).contains(&21));
    let unborn: Vec<Proc> = tree().into_iter().map(|p| Proc { born: 0, ..p }).collect();
    assert!(pids(&soak::family(&unborn, 10).unwrap()).contains(&21));
}

#[test]
fn test_a_missing_root_is_an_error() {
    // SoakError: a RuntimeError here
    assert!(matches!(soak::family(&tree(), 99), Err(Error::Runtime(_))));
}

#[test]
fn test_process_types() {
    let types: Vec<&str> = tree()[2..7].iter().map(|p| soak::process_type(&p.cmd)).collect();
    assert_eq!(types, ["renderer", "gpu", "utility", "other", "other"]);
    assert_eq!(soak::process_type("helper.exe"), "other");
}

#[test]
fn test_memory_by_type() {
    let m = soak::by_type(&soak::family(&tree(), 10).unwrap(), 10);
    let by: Vec<(&str, f64)> = soak::TYPES.iter().map(|t| (*t, m.get(t))).collect();
    assert_eq!(
        by,
        [
            ("browser", 100.0),
            ("gpu", 60.0),
            ("renderer", 70.0),
            ("utility", 20.0),
            ("other", 12.0)
        ]
    );
    assert_eq!((m.total, m.processes, m.renderers), (262.0, 7, 2));
}

#[test]
fn test_csv_row_matches_the_header() {
    let row = soak::csv_row(
        12.34,
        "settled",
        0,
        &soak::by_type(&soak::family(&tree(), 10).unwrap(), 10),
    );
    assert_eq!(row.len(), soak::csv_header().len());
    assert_eq!(row[..4], ["12.3", "settled", "0", "262.0"]);
    assert_eq!(row[row.len() - 2..], ["7", "2"]);
}

#[test]
fn test_linux_private_memory() {
    let status = "Name:\tthoron\nVmRSS:\t  90000 kB\nRssAnon:\t   40000 kB\nRssFile:\t   50000 kB\n\
                  VmSwap:\t    2000 kB\n";
    assert_eq!(soak::linux_private(status), 42000 * 1024);
    assert_eq!(soak::linux_private("Name:\tkthreadd\n"), 0);
}

#[test]
#[cfg(any(windows, target_os = "linux"))]
fn test_reads_this_process_and_a_child_from_the_system() {
    let (program, args, marker): (&str, &[&str], &str) = if cfg!(windows) {
        ("ping", &["-n", "60", "127.0.0.1"], "-n 60 127.0.0.1")
    } else {
        ("sleep", &["60"], "sleep 60")
    };
    let mut child = std::process::Command::new(program)
        .args(args)
        .stdout(std::process::Stdio::null())
        .spawn()
        .unwrap();
    let me = u64::from(std::process::id());
    let read = soak::process_tree(me);
    let _ = child.kill();
    let _ = child.wait();
    let tree = read.unwrap();
    assert_eq!(tree[0].pid, me);
    assert!(tree[0].private > 1_048_576);
    let mine: Vec<&Proc> = tree.iter().filter(|p| p.pid == u64::from(child.id())).collect();
    assert_eq!(mine.len(), 1);
    assert!(mine[0].cmd.contains(marker), "{}", mine[0].cmd);
    assert!(mine[0].born >= tree[0].born);
}

fn chunks(data: &[u8]) -> Vec<(Vec<u8>, Vec<u8>)> {
    let mut out = Vec::new();
    let mut at = 8;
    while at < data.len() {
        let size = u32::from_be_bytes(data[at..at + 4].try_into().unwrap()) as usize;
        let kind = data[at + 4..at + 8].to_vec();
        let body = data[at + 8..at + 8 + size].to_vec();
        let crc = u32::from_be_bytes(data[at + 8 + size..at + 12 + size].try_into().unwrap());
        let mut hasher = crc32fast::Hasher::new();
        hasher.update(&kind);
        hasher.update(&body);
        assert_eq!(crc, hasher.finalize());
        out.push((kind, body));
        at += 12 + size;
    }
    out
}

#[test]
fn test_png_is_a_valid_picture_of_noise() {
    let data = soak::png(40, 30, 3);
    assert_eq!(&data[..8], b"\x89PNG\r\n\x1a\n");
    let found = chunks(&data);
    let kinds: Vec<&[u8]> = found.iter().map(|(k, _)| k.as_slice()).collect();
    assert_eq!(kinds, [b"IHDR".as_slice(), b"IDAT", b"IEND"]);
    let header = &found[0].1;
    assert_eq!(header[..8], [0, 0, 0, 40, 0, 0, 0, 30]);
    assert_eq!(header[8..], [8, 2, 0, 0, 0]);
    let mut raw = Vec::new();
    flate2::read::ZlibDecoder::new(found[1].1.as_slice())
        .read_to_end(&mut raw)
        .unwrap();
    assert_eq!(raw.len(), 30 * (1 + 40 * 3));
    assert_eq!(data, soak::png(40, 30, 3));
    assert_ne!(data, soak::png(40, 30, 4));
}

#[test]
fn test_pages_say_when_they_are_done_and_ask_for_nothing_outside() {
    let pages = [
        ("dom", soak::dom_page(1500)),
        ("images", soak::images_page(12)),
        ("script", soak::script_page()),
    ];
    let kinds: Vec<&str> = pages.iter().map(|(k, _)| *k).collect();
    assert_eq!(kinds, soak::KINDS);
    for (kind, page) in &pages {
        assert!(page.contains(&format!("fetch('/done/{kind}')")), "{kind}");
        assert!(page.contains("done();"), "{kind}");
        assert!(!page.contains("http"), "{kind}");
        assert!(!page.replace("</", "").contains("//"), "{kind}");
    }
    assert_eq!(soak::dom_page(7).matches("<tr ").count(), 7);
    assert_eq!(soak::images_page(5).matches("<img ").count(), 5);
}

#[test]
fn test_server_serves_the_pages_and_counts_the_finished_ones() {
    let pages = soak::Pages::new().unwrap();
    assert!(pages.base.starts_with("http://127.0.0.1:"));
    for kind in soak::KINDS {
        let reply = http::fetch("GET", &pages.url(kind), None, &[], 5.0).unwrap();
        assert_eq!(reply.status, 200);
        assert_eq!(reply.header("Cache-Control"), Some("no-store"));
        assert!(String::from_utf8(reply.body)
            .unwrap()
            .contains(&format!("<title>soak {kind}</title>")));
    }
    // the Python soak test's handler answers in HTTP/1.1 (its protocol_version) and has do_GET alone
    let page = std::net::TcpStream::connect(pages.base.trim_start_matches("http://")).unwrap();
    let mut page = (page.try_clone().unwrap(), std::io::BufReader::new(page));
    std::io::Write::write_all(&mut page.0, b"GET /dom HTTP/1.1\r\nHost: x\r\n\r\n").unwrap();
    let mut status = String::new();
    std::io::BufRead::read_line(&mut page.1, &mut status).unwrap();
    assert_eq!(status, "HTTP/1.1 200 OK\r\n");
    let posted = http::fetch("POST", &pages.url("dom"), Some(b"x"), &[], 5.0).unwrap();
    assert_eq!(posted.status, 501);
    let picture = http::fetch("GET", &pages.url("image/7.png"), None, &[], 5.0).unwrap();
    assert_eq!(picture.header("Content-Type"), Some("image/png"));
    assert_eq!(&picture.body[..8], b"\x89PNG\r\n\x1a\n");
    for missing in ["nothing", "image/x.png"] {
        let reply = http::fetch("GET", &pages.url(missing), None, &[], 5.0).unwrap();
        assert_eq!(reply.status, 404, "{missing}");
    }
    assert!(!pages.wait(1, 0.05));
    http::get(&pages.url("done/dom"), 5.0).unwrap();
    http::get(&pages.url("done/script"), 5.0).unwrap();
    assert!(pages.wait(2, 5.0));
    assert_eq!(pages.loaded(), 2);
}

/// Stands in for the browser's process: it counts how often it is ended.
struct FakeBrowser {
    alive: Rc<Cell<bool>>,
    killed: usize,
}

impl soak::Browser for FakeBrowser {
    fn poll(&mut self) -> Option<i64> {
        if self.alive.get() {
            None
        } else {
            Some(0)
        }
    }

    fn kill(&mut self) {
        self.killed += 1;
        self.alive.set(false);
    }

    fn wait_timeout(&mut self, _seconds: f64) -> Result<i64> {
        Ok(0)
    }
}

#[test]
fn test_the_browser_is_started_offline_with_its_sandbox_on() {
    let args = soak::launch_args(
        Path::new("thoron.exe"),
        Path::new("profile"),
        &["--one-more".to_string()],
    );
    assert_eq!(args[0], "thoron.exe");
    let profile = format!("--user-data-dir={}", Path::new("profile").display());
    for wanted in [
        "--headless=new",
        profile.as_str(),
        "--disable-background-networking",
        "--host-resolver-rules=MAP * ~NOTFOUND, EXCLUDE 127.0.0.1",
        "--remote-debugging-address=127.0.0.1",
        "--remote-debugging-port=0",
    ] {
        assert!(args.iter().any(|a| a == wanted), "{wanted}");
    }
    assert_eq!(args[args.len() - 2..], ["--one-more", "about:blank"]);
    assert!(!args
        .iter()
        .any(|a| a.contains("no-sandbox") || a.contains("disable-gpu-sandbox")));
}

struct Socket {
    calls: Rc<RefCell<Vec<String>>>,
    alive: Rc<Cell<bool>>,
}

impl soak::Socket for Socket {
    fn call(&mut self, method: &str, _params: Value) -> Result<Value> {
        self.calls.borrow_mut().push(method.into());
        self.alive.set(false);
        Ok(Value::Null)
    }

    fn close(self: Box<Self>) {
        self.calls.borrow_mut().push("closed".into());
    }
}

#[test]
fn test_stop_asks_the_browser_to_close() {
    let alive = Rc::new(Cell::new(true));
    let calls = Rc::new(RefCell::new(Vec::new()));
    let mut browser = FakeBrowser {
        alive: alive.clone(),
        killed: 0,
    };
    let (seen, alive_too) = (calls.clone(), alive.clone());
    let connect = move |url: &str| -> Result<Box<dyn soak::Socket>> {
        seen.borrow_mut().push(url.to_string());
        Ok(Box::new(Socket {
            calls: seen.clone(),
            alive: alive_too.clone(),
        }))
    };
    let hooks = soak::Hooks {
        get: &|_, _| Ok(json!({"webSocketDebuggerUrl": "ws://127.0.0.1:9/x"})),
        connect: &connect,
        sleep: &|_| {},
    };
    let tmp = Temp::new("soak");
    let profile = tmp.0.join("profile");
    std::fs::create_dir_all(profile.join("Default")).unwrap();
    soak::stop(&mut browser, Some(9), &profile, &hooks).unwrap();
    assert!(!profile.exists());
    assert_eq!(*calls.borrow(), ["ws://127.0.0.1:9/x", "Browser.close", "closed"]);
    assert_eq!(browser.killed, 0);
    // no taskkill: stop runs no program at all, it has nothing to end anything by name or number with
}

#[test]
fn test_stop_ends_only_the_process_it_started_when_it_does_not_close() {
    for port in [None, Some(9)] {
        let tmp = Temp::new("soak");
        let mut browser = FakeBrowser {
            alive: Rc::new(Cell::new(true)),
            killed: 0,
        };
        let profile = tmp.0.join("profile");
        std::fs::create_dir_all(&profile).unwrap();
        let hooks = soak::Hooks {
            get: &|_, _| Err(Error::Os("no answer".into())),
            connect: &|_| panic!("no connection without an answer"),
            sleep: &|_| {},
        };
        soak::stop(&mut browser, port, &profile, &hooks).unwrap();
        assert_eq!(browser.killed, 1, "{port:?}"); // through its own handle
        assert!(!profile.exists());
    }
}

fn result(samples: &[(f64, f64)]) -> SoakResult {
    SoakResult {
        seconds: samples.last().map_or(0.0, |(t, _)| *t),
        rounds: 100,
        tabs: 6,
        opened: 600,
        loaded: 600,
        peak: 800.0,
        verdict: analyse(samples),
        ..SoakResult::default()
    }
}

#[test]
fn test_a_clean_run_passes() {
    let good = result(&series(S {
        noise: 2.0,
        ..S::default()
    }));
    assert_eq!(soak::problems(&good), Vec::<String>::new());
    let text = soak::report(&good);
    assert!(text.contains("8.00 h, 100 rounds of 6 tabs, 600 pages opened, 600 finished their work, 97 settled"));
    assert!(text.contains("with the tabs open: at most 800.0"));
    assert!(text.contains("trend over the second half (4.00 h, 49 samples)"));
    assert!(text.contains("trend by process type, MB per hour: browser +0.00, gpu +0.00"));
    assert!(text.ends_with("SOAK: PASSED"));
    // ROADMAP Q.16: the binary that ran, after the build; unknown when it could not be read
    assert!(text.contains("\nBuild: unknown\nbinary_sha256: unknown\n"), "{text}");
    let named = SoakResult {
        build: "158.0.8127.3000".into(),
        binary: "ab".repeat(32),
        ..good
    };
    let text = soak::report(&named);
    assert!(
        text.contains(&format!(
            "\nBuild: 158.0.8127.3000\nbinary_sha256: {}\n",
            "ab".repeat(32)
        )),
        "{text}"
    );
    // the report passes the release's soak gate of that build and names that binary
    assert_eq!(thoron_release::release::evidence_binary(&text), Some("ab".repeat(32)));
    // ROADMAP Q.13: a soak with a setting under test names it, so the release's gate can refuse it
    assert!(!text.contains("Setting under test"), "{text}");
    let set = soak::report(&SoakResult {
        setting: "renderer-process-limit-20: --renderer-process-limit=20".into(),
        ..named
    });
    assert!(
        set.contains(&format!(
            "binary_sha256: {}\nSetting under test: renderer-process-limit-20: --renderer-process-limit=20\n",
            "ab".repeat(32)
        )),
        "{set}"
    );
}

#[test]
fn test_a_leak_fails_with_its_numbers() {
    let leaking = result(&series(S {
        per_hour: 30.0,
        ..S::default()
    }));
    let found = soak::problems(&leaking);
    assert_eq!(found.len(), 1);
    assert!(
        found[0].contains("memory keeps growing: +30.0 MB per hour"),
        "{}",
        found[0]
    );
    assert!(found[0].contains("the limit is 10 MB per hour"));
    assert!(soak::report(&leaking).ends_with("SOAK: FAILED (1 problem(s))"));
}

#[test]
fn test_what_else_fails_a_run() {
    let flat = series(S::default());
    let loaded = SoakResult {
        loaded: 500,
        ..result(&flat)
    };
    assert!(soak::problems(&loaded)[0].contains("only 500 of 600 pages"));
    // a few closed mid-load is no failure
    assert_eq!(
        soak::problems(&SoakResult {
            loaded: 580,
            ..result(&flat)
        }),
        Vec::<String>::new()
    );
    let none = SoakResult {
        opened: 0,
        loaded: 0,
        ..result(&flat)
    };
    assert!(soak::problems(&none)[0].contains("only 0 of 0 pages"));
    let crashed = SoakResult {
        crash_dumps: vec!["a.dmp".into()],
        ..result(&flat)
    };
    assert!(soak::problems(&crashed)[0].contains("crash dump(s) written: a.dmp"));
    let stopped = SoakResult {
        errors: vec!["the run stopped early: x".into()],
        ..result(&flat)
    };
    assert_eq!(soak::problems(&stopped), ["the run stopped early: x"]);
    let short = result(&series(S {
        count: 5,
        ..S::default()
    }));
    assert!(soak::problems(&short)[0].contains("only 5 settled sample(s), 20 are needed"));
    assert!(soak::report(&short).contains("SOAK: FAILED"));
}

#[test]
fn test_a_run_too_short_for_its_samples_is_refused_before_it_starts() {
    let (hour, minute) = (3600.0, 60.0);
    // an hour with a sample each 5 minutes took 13 samples and failed at its end; the 8 hours took 97
    assert_eq!(soak::settled_at_most(hour, 5.0 * minute), 13);
    assert_eq!(soak::settled_at_most(8.0 * hour, 5.0 * minute), 97);
    let why = soak::too_short(hour, 5.0 * minute).unwrap();
    assert!(
        why.starts_with("--duration and --interval allow 13 settled sample(s) at most, 20 are needed"),
        "{why}"
    );
    assert!(why.ends_with("(a run of 1 h takes them with --interval 2m)"), "{why}");
    // the same hour with a sample each 2 minutes, and the full run with the default
    assert_eq!(soak::settled_at_most(hour, 2.0 * minute), 31);
    assert_eq!(soak::too_short(hour, 2.0 * minute), None);
    assert_eq!(soak::too_short(8.0 * hour, 5.0 * minute), None);
    // the limit: the sample before the first round and 19 more. 18 whole intervals give 19 samples (the round
    // that crosses the end takes the last one, and no closing sample follows it), one second more gives 20
    assert_eq!(soak::settled_at_most(18.0 * minute, minute), 19);
    assert!(soak::too_short(18.0 * minute, minute).is_some());
    assert_eq!(soak::too_short(18.0 * minute + 1.0, minute), None);
    assert_eq!(soak::too_short(19.0 * minute, minute), None);
    // an interval longer than the run: the sample before and the one after
    assert_eq!(soak::settled_at_most(minute, hour), 2);
    // numbers no run has do not wrap around into a low count
    assert_eq!(soak::too_short(f64::MAX, 1e-18), None);
}

#[test]
fn test_garbage_collection_that_could_not_be_forced() {
    let why = "garbage collection could not be forced: timed out";
    let now_and_then = SoakResult {
        unforced: vec![why.into(); 3],
        ..result(&series(S::default()))
    };
    assert_eq!(soak::problems(&now_and_then), Vec::<String>::new());
    assert!(soak::report(&now_and_then).contains(&format!("Note: before 3 settled sample(s), {why}\n")));
    assert!(!soak::report(&result(&series(S::default()))).contains("Note:"));
    let never = SoakResult {
        unforced: vec![why.into(); 97],
        ..result(&series(S::default()))
    };
    assert_eq!(
        soak::problems(&never),
        [format!("no settled sample is comparable: every time, {why}")]
    );
}

#[test]
fn test_the_report_names_the_build_of_the_browser_folder() {
    let tmp = Temp::new("soak");
    let folder = &tmp.0;
    std::fs::create_dir(folder.join("158.0.8127.3010")).unwrap();
    std::fs::create_dir(folder.join("Extensions")).unwrap();
    assert_eq!(soak::build_of(&folder.join("thoron.exe")), "158.0.8127.3010");
    std::fs::create_dir(folder.join("158.0.8127.3000")).unwrap();
    assert_eq!(soak::build_of(&folder.join("thoron.exe")), ""); // two: which one ran is not known
}

#[test]
#[cfg(windows)]
fn test_a_build_out_folder_names_its_build_by_the_program_s_file_version() {
    // a build's out folder has no version folder beside the program; the program says which build it is (the
    // Python test copied its own interpreter; a test program has no version, so Windows' own cmd.exe stands in,
    // and its copy is the one compared: in System32 Windows reads the version of its language file instead)
    let system = std::path::PathBuf::from(std::env::var_os("SystemRoot").unwrap()).join("System32");
    let source = system.join("cmd.exe");
    let tmp = Temp::new("soak");
    let program = tmp.0.join("thoron.exe");
    std::fs::copy(&source, &program).unwrap();
    let found = soak::build_of(&program);
    let version = regex::Regex::new(r"^\d+\.\d+\.\d+\.\d+$").unwrap();
    assert!(version.is_match(&found), "{found}");
    assert_eq!(found, soak::file_version(&program));
    assert!(!soak::file_version(&source).is_empty());
    assert_eq!(soak::file_version(&tmp.0.join("missing.exe")), "");
}

/// `next(t for t in targets if t.get("type") == "page")` ends as Python 3.12 ended it (its words recorded).
#[test]
fn test_the_first_page_is_found_as_python_found_it() {
    let found = |targets: Value| {
        crate::soak::first_where(targets.as_array().unwrap(), "type", &json!("page")).map_err(|e| e.line())
    };
    assert_eq!(found(json!([])), Err("StopIteration".to_string()));
    assert_eq!(found(json!([{"type": "other"}])), Err("StopIteration".to_string()));
    assert_eq!(
        found(json!([{"type": "other"}, 5])),
        Err("AttributeError: 'int' object has no attribute 'get'".to_string())
    );
    assert_eq!(
        found(json!(["x"])),
        Err("AttributeError: 'str' object has no attribute 'get'".to_string())
    );
    assert_eq!(
        found(json!([{"type": "page", "id": 7}])),
        Ok(json!({"type": "page", "id": 7}))
    );
}

// --- ROADMAP Q.17: paired soak against the previous release ----------------------------------------------------

#[test]
fn test_paired_soak_passes_when_both_leak_alike_or_baseline_leaks_more() {
    // 1 h run (31 samples every 2 min): both builds leak +25 MB/h alike on the same PC (both fail solo, diff 0)
    // -> passes by the difference rule.
    let one_hour = |per_hour: f64, noise: f64, seed: i64| {
        series(S {
            count: 31,
            every: 120.0,
            per_hour,
            noise,
            seed,
            ..S::default()
        })
    };
    let cand = soak::analyse(&one_hour(25.0, 0.5, 1), soak::THRESHOLD_MB_PER_HOUR);
    let base = soak::analyse(&one_hour(25.0, 0.5, 2), soak::THRESHOLD_MB_PER_HOUR);
    assert!(cand.judged && base.judged && cand.leak && base.leak);
    let paired = soak::analyse_paired(&cand, &base);
    assert!(paired.judged);
    assert!(!paired.leak);
    assert!(!paired.diff_leak && !paired.solo_only_leak);
    assert_near(paired.slope_diff, 0.0, 2.0);
    assert_almost(paired.noise, cand.noise.hypot(base.noise), 7);
    assert_almost(
        paired.floor,
        (soak::NOISE_TIMES * paired.noise).max(soak::NOISE_FLOOR_MB),
        7,
    );
    assert_almost(paired.detectable_diff, paired.floor / paired.hours, 7);

    // Baseline leaks more (+35 MB/h) than new (+20 MB/h, both fail solo): passes.
    let slower_cand = soak::analyse(&one_hour(20.0, 0.5, 1), soak::THRESHOLD_MB_PER_HOUR);
    let faster_base = soak::analyse(&one_hour(35.0, 0.5, 2), soak::THRESHOLD_MB_PER_HOUR);
    assert!(slower_cand.leak && faster_base.leak);
    let better = soak::analyse_paired(&slower_cand, &faster_base);
    assert!(better.judged && !better.leak && better.slope_diff < 0.0);
}

#[test]
fn test_paired_soak_fails_when_new_leaks_solo_and_baseline_is_clean() {
    // New build leaks +25 MB/h (solo leak: +12.5 MB > 5 MB floor), while baseline climbs +18 MB/h with higher
    // scatter so baseline is solo-clean (growth +9 MB < 10.5 MB floor). Even though slope_diff (+7 MB/h) is below
    // the 10 MB/h difference limit, the paired verdict must FAIL so a paired run never passes what solo fails
    // unless the baseline fails solo too in the same run.
    let cand = soak::analyse(
        &series(S {
            count: 31,
            every: 120.0,
            per_hour: 25.0,
            ..S::default()
        }),
        soak::THRESHOLD_MB_PER_HOUR,
    );
    let mut base = soak::analyse(
        &series(S {
            count: 31,
            every: 120.0,
            per_hour: 18.0,
            ..S::default()
        }),
        soak::THRESHOLD_MB_PER_HOUR,
    );
    base.noise = 3.5;
    base.floor = soak::NOISE_TIMES * base.noise;
    base.leak = false;
    assert!(cand.leak && !base.leak);
    let paired = soak::analyse_paired(&cand, &base);
    assert!(paired.judged);
    assert!(!paired.diff_leak);
    assert!(paired.solo_only_leak);
    assert!(paired.leak);

    let res = soak::PairedSoakResult {
        candidate: SoakResult {
            verdict: cand,
            ..result(&series(S {
                count: 31,
                every: 120.0,
                per_hour: 25.0,
                ..S::default()
            }))
        },
        baseline: SoakResult {
            verdict: base,
            ..result(&series(S {
                count: 31,
                every: 120.0,
                per_hour: 18.0,
                ..S::default()
            }))
        },
        verdict: paired,
    };
    let found = soak::paired_problems(&res);
    assert_eq!(found.len(), 1);
    assert!(
        found[0].contains("fails the solo leak rule while baseline passes"),
        "{}",
        found[0]
    );
    let text = soak::paired_report(&res);
    assert!(text.contains("  solo verdict: leak"));
    assert!(text.contains("  solo verdict: pass"));
    assert!(text.ends_with("SOAK: FAILED (1 problem(s))"));
}

#[test]
fn test_paired_soak_fails_when_new_grows_faster_beyond_combined_noise() {
    // Both leak solo, and new build leaks +40 MB/h while baseline climbs +12 MB/h (diff +28 MB/h > 10,
    // growth_diff +14 MB > 5 MB floor, tail_diff +28 > 5).
    let cand = soak::analyse(
        &series(S {
            count: 31,
            every: 120.0,
            per_hour: 40.0,
            ..S::default()
        }),
        soak::THRESHOLD_MB_PER_HOUR,
    );
    let base = soak::analyse(
        &series(S {
            count: 31,
            every: 120.0,
            per_hour: 12.0,
            ..S::default()
        }),
        soak::THRESHOLD_MB_PER_HOUR,
    );
    assert!(cand.leak && base.leak);
    let paired = soak::analyse_paired(&cand, &base);
    assert!(paired.judged);
    assert!(paired.diff_leak && !paired.solo_only_leak && paired.leak);
    assert_almost(paired.slope_diff, 28.0, 5);
    assert_almost(paired.growth_diff, 14.0, 5);
    assert_almost(paired.tail_diff, 28.0, 5);

    // Same slope difference over 1 h, both leaking solo, but both noisy enough that growth_diff (+14 MB) stays
    // inside the combined noise floor (3 * hypot(6, 6) = 25.5 MB): difference rule must not judge a leak.
    let noisy_cand = Verdict {
        noise: 6.0,
        ..cand.clone()
    };
    let noisy_base = Verdict {
        noise: 6.0,
        ..base.clone()
    };
    let noisy = soak::analyse_paired(&noisy_cand, &noisy_base);
    assert!(noisy.floor > 25.0);
    assert!(!noisy.diff_leak && !noisy.leak);

    // New build stopped climbing faster in the final quarter (tail_diff <= threshold / 2) while both leak solo:
    // difference rule must not fail.
    let flat_tail = Verdict {
        tail_slope: base.tail_slope + 2.0,
        ..cand
    };
    let flat = soak::analyse_paired(&flat_tail, &base);
    assert!(!flat.diff_leak && !flat.leak);
}

#[test]
fn test_paired_soak_side_not_judged_and_shrinking_baseline() {
    let short = series(S {
        count: 10,
        every: 120.0,
        per_hour: 0.0,
        ..S::default()
    });
    let full = series(S {
        count: 31,
        every: 120.0,
        per_hour: 0.0,
        ..S::default()
    });
    // Baseline has too few settled samples (< 20): paired verdict is not judged and paired_problems fails.
    let cand_full = result(&full);
    let base_short = result(&short);
    assert!(cand_full.verdict.judged && !base_short.verdict.judged);
    let unjudged = soak::PairedSoakResult {
        verdict: soak::analyse_paired(&cand_full.verdict, &base_short.verdict),
        candidate: cand_full,
        baseline: base_short,
    };
    assert!(!unjudged.verdict.judged);
    let found = soak::paired_problems(&unjudged);
    assert_eq!(found.len(), 1);
    assert!(
        found[0].starts_with("baseline: only 10 settled sample(s)"),
        "{}",
        found[0]
    );
    assert!(soak::paired_report(&unjudged).ends_with("SOAK: FAILED (1 problem(s))"));

    // New under the 10 MB/h limit (+5 MB/h, solo pass) with baseline shrinking modestly (-2 MB/h): diff +7 <= 10
    // -> passes. With baseline shrinking sharply (-15 MB/h): diff +20 > 10, growth_diff +10 > 5 MB floor -> fails
    // by the difference rule.
    let new_under = soak::analyse(
        &series(S {
            count: 31,
            every: 120.0,
            per_hour: 5.0,
            ..S::default()
        }),
        soak::THRESHOLD_MB_PER_HOUR,
    );
    let mild_shrink = soak::analyse(
        &series(S {
            count: 31,
            every: 120.0,
            per_hour: -2.0,
            ..S::default()
        }),
        soak::THRESHOLD_MB_PER_HOUR,
    );
    let sharp_shrink = soak::analyse(
        &series(S {
            count: 31,
            every: 120.0,
            per_hour: -15.0,
            ..S::default()
        }),
        soak::THRESHOLD_MB_PER_HOUR,
    );
    assert!(!new_under.leak && !mild_shrink.leak && !sharp_shrink.leak);
    assert!(!soak::analyse_paired(&new_under, &mild_shrink).leak);
    let regressed = soak::analyse_paired(&new_under, &sharp_shrink);
    assert!(regressed.diff_leak && !regressed.solo_only_leak && regressed.leak);
    assert_almost(regressed.slope_diff, 20.0, 5);
}

#[test]
fn test_paired_report_names_both_binaries_both_trends_and_difference() {
    let one_hour = |per_hour: f64| {
        series(S {
            count: 31,
            every: 120.0,
            per_hour,
            ..S::default()
        })
    };
    let cand_res = SoakResult {
        build: "160.0.8195.8000".into(),
        binary: "aa".repeat(32),
        slopes: [2.0, 1.0, 12.0, 0.5, 0.0],
        ..result(&one_hour(15.5))
    };
    let base_res = SoakResult {
        build: "160.0.8195.4500".into(),
        binary: "bb".repeat(32),
        slopes: [2.5, 1.0, 14.0, 0.5, 0.0],
        ..result(&one_hour(18.0))
    };
    let paired = soak::PairedSoakResult {
        verdict: soak::analyse_paired(&cand_res.verdict, &base_res.verdict),
        candidate: cand_res,
        baseline: base_res,
    };
    assert_eq!(soak::paired_problems(&paired), Vec::<String>::new());
    let text = soak::paired_report(&paired);
    assert!(text.contains(
        "Soak: 1.00 h, 100 rounds of 6 tabs, 600 pages opened, 600 finished their work, 31 settled samples (paired)"
    ));
    assert!(text.contains(&format!(
        "\nBuild: 160.0.8195.8000\nbinary_sha256: {}\n",
        "aa".repeat(32)
    )));
    assert!(text.contains(&format!(
        "\nBaseline build: 160.0.8195.4500\nbaseline_binary_sha256: {}\n",
        "bb".repeat(32)
    )));
    assert!(text.contains("  solo verdict: leak"));
    assert!(text.contains("Difference (new minus baseline):"));
    assert!(text.contains("trend over the second half (0.50 h): -2.50 MB per hour"));
    assert!(text.contains("smallest detectable difference: 10.0 MB per hour"));
    assert!(text.contains("trend by process type, MB per hour: browser -0.50, gpu +0.00, renderer -2.00"));
    assert!(text.ends_with("SOAK: PASSED"));
    // Q.16: evidence_binary still sees exactly one binary_sha256 line (the new build's).
    assert_eq!(thoron_release::release::evidence_binary(&text), Some("aa".repeat(32)));
}

#[test]
fn test_paired_problems_fail_when_baseline_crashes_or_new_leaks_faster() {
    let one_hour = |per_hour: f64| {
        series(S {
            count: 31,
            every: 120.0,
            per_hour,
            ..S::default()
        })
    };
    let good_cand = result(&one_hour(15.0));
    let crashed_base = SoakResult {
        crash_dumps: vec!["base.dmp".into()],
        ..result(&one_hour(15.0))
    };
    let paired = soak::PairedSoakResult {
        verdict: soak::analyse_paired(&good_cand.verdict, &crashed_base.verdict),
        candidate: good_cand,
        baseline: crashed_base,
    };
    let found = soak::paired_problems(&paired);
    assert_eq!(found, ["baseline: crash dump(s) written: base.dmp"]);
    assert!(soak::paired_report(&paired).ends_with("SOAK: FAILED (1 problem(s))"));

    // New build leaks +40 MB/h vs baseline +12 MB/h (both leak solo): fails with the +28 MB/h difference.
    let leaky_cand = result(&one_hour(40.0));
    let leaking_base = result(&one_hour(12.0));
    let leaky = soak::PairedSoakResult {
        verdict: soak::analyse_paired(&leaky_cand.verdict, &leaking_base.verdict),
        candidate: leaky_cand,
        baseline: leaking_base,
    };
    let found = soak::paired_problems(&leaky);
    assert_eq!(found.len(), 1);
    assert!(
        found[0].contains("new build grows faster than baseline: +28.0 MB per hour"),
        "{}",
        found[0]
    );
}

#[test]
fn test_baseline_csv_path_is_beside_csv() {
    assert_eq!(
        soak::baseline_csv_path(Path::new("work/soak.csv")),
        Path::new("work/soak-baseline.csv")
    );
    assert_eq!(
        soak::baseline_csv_path(Path::new("work/run.out")),
        Path::new("work/run-baseline.out")
    );
    assert_eq!(
        soak::baseline_csv_path(Path::new("work/run")),
        Path::new("work/run-baseline.csv")
    );
}

#[test]
fn test_paired_soak_refuses_missing_baseline_before_creating_work() {
    let tmp = Temp::new("soak-missing-base");
    let cand = tmp.0.join("thoron.exe");
    std::fs::write(&cand, b"").unwrap();
    let missing_base = tmp.0.join("missing").join("thoron.exe");
    let work = tmp.0.join("work");
    let opts = soak::Options {
        browser: cand,
        baseline: Some(missing_base),
        work: work.clone(),
        duration: 3600.0,
        interval: 120.0,
        threshold: soak::THRESHOLD_MB_PER_HOUR,
        tabs: 6,
        settle: 10.0,
        csv: None,
        report: None,
        setting: thoron_qa::setting::Setting::default(),
    };
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = soak::main(&opts, &mut out, &mut err);
    assert_ne!(code, 0);
    assert!(!work.exists());
    let err_text = String::from_utf8_lossy(&err);
    assert!(err_text.contains("baseline browser not found"), "{err_text}");
}

#[cfg(windows)]
#[test]
fn test_paired_soak_refuses_flags_file_beside_baseline_before_creating_work() {
    let tmp = Temp::new("soak-base-flags");
    let cand_dir = tmp.0.join("cand");
    let base_dir = tmp.0.join("base");
    std::fs::create_dir_all(&cand_dir).unwrap();
    std::fs::create_dir_all(&base_dir).unwrap();
    let cand = cand_dir.join("thoron.exe");
    let base = base_dir.join("thoron.exe");
    std::fs::write(&cand, b"").unwrap();
    std::fs::write(&base, b"").unwrap();
    std::fs::write(base_dir.join(thoron_qa::setting::FLAGS_FILE), "--disable-quic\n").unwrap();
    let work = tmp.0.join("work");
    let opts = soak::Options {
        browser: cand,
        baseline: Some(base),
        work: work.clone(),
        duration: 3600.0,
        interval: 120.0,
        threshold: soak::THRESHOLD_MB_PER_HOUR,
        tabs: 6,
        settle: 10.0,
        csv: None,
        report: None,
        setting: thoron_qa::setting::Setting::default(),
    };
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = soak::main(&opts, &mut out, &mut err);
    assert_ne!(code, 0);
    assert!(!work.exists());
    let err_text = String::from_utf8_lossy(&err);
    assert!(err_text.contains(thoron_qa::setting::FLAGS_FILE), "{err_text}");
}
