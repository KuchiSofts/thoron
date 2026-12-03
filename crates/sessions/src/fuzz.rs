// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! Fuzzing of the session reader (ROADMAP P3.15): mutated golden files must never crash or hang it.
//!
//! Each input is one of the golden session files (`tools/migrate/tests/data/sessions/*/`, built into the program)
//! or a small made-up one, changed by one to four mutations: flipped bits, bytes set to edge values, cuts, splices
//! from another file, huge lengths written over a command's size or a pickle's length field, commands dropped,
//! doubled or given another id, random bytes put in. Every input is read as a `Session_` and as a `Tabs_` file,
//! and its saved-group links are taken out as the import does. Only `SessionError` may come out; a panic is a
//! crash. Inputs that read must give JSON, the unlinking must not change their reading, and copying a file
//! command by command must give the same bytes. An input slower than --slow seconds counts as a hang.
//!
//! Input N of a run with seed S is made from the seed S + N with Python's random generator, so a failure repeats
//! (and gives the input the Python fuzzer gave): the seed is printed and the input saved to --out
//! (`crash-<seed>.bin`); `--repeat <seed>` runs that one input again and shows the error. The running and the
//! command line are shared with the Firefox session fuzzer.

use std::fs;
use std::io::Write;
use std::panic::{self, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::time::Instant;

use crate::*;
use thoron_common::pyjson::{self, Style};
use thoron_common::pyrandom::Random;

pub const EDGE_BYTES: [u8; 6] = [0x00, 0x01, 0x7F, 0x80, 0xFE, 0xFF];
pub const HUGE: [u32; 7] = [
    0xFFFF,
    0xFFFE,
    0x8000,
    0x7FFF_FFFF,
    0x8000_0000,
    0xFFFF_FFFF,
    0x4000_0000,
];

macro_rules! golden {
    ($($name:literal),* $(,)?) => {
        [$(($name, include_bytes!(concat!("../../../tools/migrate/tests/data/sessions/", $name)) as &[u8])),*]
    };
}

/// The golden session files, in the order of their paths (the Python fuzzer's `sorted`).
pub const GOLDEN: [(&str, &[u8]); 12] = golden![
    "brave/Session_13439420372772768",
    "brave/Tabs_13439420379491021",
    "chrome/Session_13439326313952943",
    "chrome/Tabs_13439326329253375",
    "edge/Session_13439420308096958",
    "edge/Tabs_13439420315090189",
    "opera/Session_13439662568211015",
    "thorium/Session_13439326283003682",
    "thorium/Tabs_13439326289755206",
    "thoron/Session_13439326298546032",
    "thoron/Tabs_13439326305293649",
    "vivaldi/Session_13439662465348350",
];

/// A fixed structure of the browser, little endian (Python's `struct.pack("<...")`).
#[derive(Debug, Clone, Default)]
pub struct Fixed(Vec<u8>);

impl Fixed {
    pub fn new() -> Fixed {
        Fixed::default()
    }

    /// `i`
    pub fn i(mut self, v: i32) -> Fixed {
        self.0.extend_from_slice(&v.to_le_bytes());
        self
    }

    /// `q`
    pub fn q(mut self, v: i64) -> Fixed {
        self.0.extend_from_slice(&v.to_le_bytes());
        self
    }

    /// `Q`
    pub fn uq(mut self, v: u64) -> Fixed {
        self.0.extend_from_slice(&v.to_le_bytes());
        self
    }

    /// `?`
    pub fn b(mut self, v: bool) -> Fixed {
        self.0.push(u8::from(v));
        self
    }

    /// `x` (padding)
    pub fn x(mut self, n: usize) -> Fixed {
        self.0.resize(self.0.len() + n, 0);
        self
    }

    pub fn done(self) -> Vec<u8> {
        self.0
    }
}

/// Small files that reach the commands the golden files do not hold.
pub fn made_up() -> Vec<Vec<u8>> {
    let nav = |tab, index, url: &str, title: &str| navigation_pickle(tab, index, url, title, 0);
    let ii = |a, b| Fixed::new().i(a).i(b).done();
    let saved = "0e4c1a34-5f7c-4b1e-9d2a-6f3b8c2d1e0f";
    let session = snss(
        &[
            command(S_WINDOW_TYPE, &ii(1, 0)),
            command(
                S_WINDOW_BOUNDS2,
                &Fixed::new().i(1).i(0).i(0).i(640).i(480).b(true).x(3).done(),
            ),
            command(S_TAB_WINDOW, &ii(1, 2)),
            command(S_NAVIGATION, &nav(2, 0, "http://127.0.0.1/a", "a")),
            command(S_NAVIGATION, &nav(2, 1, "http://127.0.0.1/b", "b")),
            command(S_NAVIGATION, &nav(2, 2, "http://127.0.0.1/c", "c")),
            command(S_PRUNED, &Fixed::new().i(2).i(0).i(1).done()),
            command(S_PRUNED_BACK, &ii(2, 1)),
            command(S_PRUNED_FRONT, &ii(2, 1)),
            command(
                S_TAB_DATA,
                &PickleWriter::new()
                    .int(2)
                    .int(2)
                    .string("k")
                    .string("v")
                    .string("k2")
                    .string("v2")
                    .done(),
            ),
            command(
                S_USER_AGENT2,
                &PickleWriter::new().int(2).string("ua").bool(true).string("meta").done(),
            ),
            command(
                S_SPLIT_DATA,
                &PickleWriter::new().u64(1).u64(2).double(0.5).string("Vertical").done(),
            ),
            command(S_TAB_EXTRA, &PickleWriter::new().int(2).string("k").string("v").done()),
            command(S_PLATFORM_ID, &PickleWriter::new().string("id").done()),
            command(S_TAB_CLOSED, &Fixed::new().i(9).x(4).q(0).done()),
            command(S_WINDOW_CLOSED, &Fixed::new().i(9).x(4).q(0).done()),
        ],
        true,
        VERSION,
    );
    let closed = snss(
        &[
            command(T_WINDOW_OLD, &Fixed::new().i(5).i(0).i(1).x(4).q(0).done()),
            command(T_SELECTED_NAVIGATION, &ii(6, 0)),
            command(T_NAVIGATION, &nav(6, 0, "http://127.0.0.1/w", "w")),
            command(
                T_CREATE_GROUP,
                &PickleWriter::new()
                    .u64(3)
                    .u64(4)
                    .int(7)
                    .int(1)
                    .int(5)
                    .string16("g")
                    .u32(4)
                    .bool(true)
                    .string(saved)
                    .i64(0)
                    .done(),
            ),
            command(T_SELECTED_NAVIGATION, &Fixed::new().i(8).i(0).q(0).done()),
            command(T_NAVIGATION, &nav(8, 0, "http://127.0.0.1/g", "g")),
            command(
                T_GROUP_DATA,
                &PickleWriter::new()
                    .u64(3)
                    .u64(4)
                    .string16("g")
                    .u32(4)
                    .bool(true)
                    .string(saved)
                    .bool(true)
                    .done(),
            ),
            command(
                T_CREATE_SPLIT,
                &PickleWriter::new()
                    .u64(1)
                    .u64(2)
                    .int(9)
                    .i64(0)
                    .double(0.5)
                    .int(0)
                    .done(),
            ),
            command(T_RESTORED, &Fixed::new().i(9).done()),
        ],
        true,
        VERSION,
    );
    vec![session, closed]
}

/// The inputs a run starts from: the golden files and the made-up ones.
pub fn corpus() -> Vec<Vec<u8>> {
    let mut inputs: Vec<Vec<u8>> = GOLDEN.iter().map(|(_, data)| data.to_vec()).collect();
    inputs.extend(made_up());
    inputs
}

fn command_starts(data: &[u8]) -> Vec<usize> {
    let (mut starts, mut pos) = (Vec::new(), 8);
    while data.len() >= pos + 2 {
        let size = data[pos] as usize | (data[pos + 1] as usize) << 8;
        if size < 1 || size > data.len() - pos - 2 {
            break;
        }
        starts.push(pos);
        pos += 2 + size;
    }
    starts
}

/// One input, drawn from `rng` (each draw in the order the Python fuzzer made it).
pub fn mutate(rng: &mut Random, inputs: &[Vec<u8>]) -> Vec<u8> {
    let mut data = rng.choice(inputs).clone();
    for _ in 0..rng.randint(1, 4) {
        let kind = rng.randrange(10);
        if data.is_empty() {
            data = rng.choice(inputs).clone();
        }
        match kind {
            0 => {
                // flip a few bits
                for _ in 0..rng.randint(1, 8) {
                    let i = rng.randrange(data.len());
                    data[i] ^= 1 << rng.randrange(8);
                }
            }
            1 => {
                // a byte set to an edge value (Python draws the value first)
                let value = *rng.choice(&EDGE_BYTES);
                let i = rng.randrange(data.len());
                data[i] = value;
            }
            2 => {
                // a cut
                let at = rng.randrange(data.len());
                data.truncate(at);
            }
            3 => {
                // a splice from another input
                let other = rng.choice(inputs);
                let a = rng.randrange(other.len());
                let piece = &other[a..(a + rng.randint(1, 512)).min(other.len())];
                let at = rng.randrange(data.len() + 1);
                let over = if rng.random() < 0.5 { piece.len() } else { 0 };
                data.splice(at..(at + over).min(data.len()), piece.iter().copied());
            }
            4 | 5 => {
                // a huge length over a size or a pickle field
                let starts = command_starts(&data);
                if !starts.is_empty() && kind == 4 {
                    let at = *rng.choice(&starts);
                    let value = (*rng.choice(&HUGE) & 0xFFFF) as u16;
                    data[at..at + 2].copy_from_slice(&value.to_le_bytes());
                } else if !starts.is_empty() {
                    let at = *rng.choice(&starts) + 3 + 4 * rng.randrange(8);
                    if at + 4 <= data.len() {
                        let value = *rng.choice(&HUGE);
                        data[at..at + 4].copy_from_slice(&value.to_le_bytes());
                    }
                }
            }
            6 => {
                // a command dropped
                let starts = command_starts(&data);
                if starts.len() > 1 {
                    let i = rng.randrange(starts.len() - 1);
                    data.drain(starts[i]..starts[i + 1]);
                }
            }
            7 => {
                // a run of commands doubled
                let starts = command_starts(&data);
                if starts.len() > 2 {
                    let i = rng.randrange(starts.len() - 1);
                    let j = rng.randrange_from(i + 1, starts.len());
                    let run = data[starts[i]..starts[j]].to_vec();
                    data.splice(starts[j]..starts[j], run);
                }
            }
            8 => {
                // a command given another id (Python draws the id before the command)
                let starts = command_starts(&data);
                if !starts.is_empty() {
                    let id = if rng.random() < 0.3 {
                        rng.randrange(256)
                    } else {
                        rng.randrange(40)
                    };
                    let at = *rng.choice(&starts) + 2;
                    data[at] = id as u8;
                }
            }
            _ => {
                // random bytes put in
                let at = rng.randrange(data.len() + 1);
                let n = rng.randint(1, 64);
                let bytes = rng.randbytes(n);
                data.splice(at..at, bytes);
            }
        }
    }
    data
}

fn crash(error: SessionError) -> String {
    format!("SessionError: {error}")
}

fn broken(promise: &str) -> Result<(), String> {
    Err(format!("AssertionError: {promise}"))
}

/// Read `data` every way the import does: an error names the broken promise (or the error that should not have
/// come out); a panic is a crash too.
pub fn check(data: &[u8]) -> Result<(), String> {
    check_with(data, &read_session)
}

/// [`check`] with another reader of `Session_` files (the tests give one that breaks its promise).
pub fn check_with(
    data: &[u8],
    session_reader: &dyn Fn(&[u8]) -> Result<SessionReading, SessionError>,
) -> Result<(), String> {
    if let Ok(reading) = session_reader(data) {
        pyjson::dumps_bytes(&reading.to_value(), Style::default().ensure_ascii(false));
        let (unlinked, _) = unlink_saved_groups(data, "Session").map_err(crash)?;
        if session_reader(&unlinked).map_err(crash)? != reading {
            return broken("unlinking saved groups changed the Session reading");
        }
        let (copy, _) = prepare_copy(data, "Session").map_err(crash)?;
        let copied = session_reader(&copy).map_err(crash)?;
        if copied.essence() != reading.essence() {
            return broken("the import's copy reads unlike the Session source");
        }
        if copied.skipped.unknown != 0 || copied.skipped.malformed != 0 {
            return broken("the import's copy of the Session file still holds what Thoron would stop at");
        }
    }
    if let Ok(reading) = read_closed(data) {
        pyjson::dumps_bytes(&reading.to_value(), Style::default().ensure_ascii(false));
        let (unlinked, _) = unlink_saved_groups(data, "Tabs").map_err(crash)?;
        if read_closed(&unlinked).map_err(crash)? != reading {
            return broken("unlinking saved groups changed the Tabs reading");
        }
        let (copy, _) = prepare_copy(data, "Tabs").map_err(crash)?;
        let copied = read_closed(&copy).map_err(crash)?;
        if copied.essence() != reading.essence() {
            return broken("the import's copy reads unlike the Tabs source");
        }
        if copied.skipped.unknown != 0 || copied.skipped.malformed != 0 {
            return broken("the import's copy of the Tabs file still holds what Thoron would stop at");
        }
    }
    match rewrite(data, &mut |_, payload| payload) {
        Ok(same) if same != data => broken("copying the file command by command changed its bytes"),
        _ => Ok(()),
    }
}

// --- running ---------------------------------------------------------------------------------------------------

/// The processor time this process has used, in seconds (Python's `time.process_time()`): on a busy PC the wall
/// clock also counts the time the process waited for a processor, which says nothing about the input.
#[cfg(windows)]
pub fn process_time() -> f64 {
    #[repr(C)]
    #[derive(Default)]
    struct FileTime {
        low: u32,
        high: u32,
    }
    extern "system" {
        fn GetCurrentProcess() -> *mut core::ffi::c_void;
        fn GetProcessTimes(
            process: *mut core::ffi::c_void,
            creation: *mut FileTime,
            exit: *mut FileTime,
            kernel: *mut FileTime,
            user: *mut FileTime,
        ) -> i32;
    }
    let (mut creation, mut exit, mut kernel, mut user) = (
        FileTime::default(),
        FileTime::default(),
        FileTime::default(),
        FileTime::default(),
    );
    // SAFETY: the pseudo handle of this process needs no closing, and each pointer is to a FILETIME of this frame.
    let ok = unsafe { GetProcessTimes(GetCurrentProcess(), &mut creation, &mut exit, &mut kernel, &mut user) };
    if ok == 0 {
        return 0.0;
    }
    let ticks = |t: &FileTime| (t.high as u64) << 32 | t.low as u64;
    (ticks(&kernel) + ticks(&user)) as f64 * 1e-7
}

#[cfg(unix)]
pub fn process_time() -> f64 {
    #[repr(C)]
    struct Timespec {
        sec: std::ffi::c_long,
        nsec: std::ffi::c_long,
    }
    extern "C" {
        fn clock_gettime(clock: i32, time: *mut Timespec) -> i32;
    }
    #[cfg(target_os = "macos")]
    const CLOCK_PROCESS_CPUTIME_ID: i32 = 12;
    #[cfg(not(target_os = "macos"))]
    const CLOCK_PROCESS_CPUTIME_ID: i32 = 2;
    let mut time = Timespec { sec: 0, nsec: 0 };
    // SAFETY: the pointer is to a timespec of this frame, which clock_gettime fills.
    if unsafe { clock_gettime(CLOCK_PROCESS_CPUTIME_ID, &mut time) } != 0 {
        return 0.0;
    }
    time.sec as f64 + time.nsec as f64 * 1e-9
}

/// `f"{value:g}"`
pub fn python_g(value: f64) -> String {
    if value.is_nan() {
        return "nan".into();
    }
    if value.is_infinite() {
        return if value > 0.0 { "inf" } else { "-inf" }.into();
    }
    if value == 0.0 {
        return if value.is_sign_negative() { "-0" } else { "0" }.into();
    }
    let trim = |text: &str| -> String {
        if text.contains('.') {
            text.trim_end_matches('0').trim_end_matches('.').to_string()
        } else {
            text.to_string()
        }
    };
    let sci = format!("{value:.5e}");
    let (mantissa, exp) = sci.split_once('e').unwrap_or((&sci, "0"));
    let exp: i32 = exp.parse().unwrap_or(0);
    if (-4..6).contains(&exp) {
        trim(&format!("{value:.*}", (5 - exp) as usize))
    } else {
        format!("{}e{}{:02}", trim(mantissa), if exp < 0 { '-' } else { '+' }, exp.abs())
    }
}

/// What a fuzzer needs: what its inputs are called, the inputs it starts from, how an input is made and how it
/// is checked.
pub struct Fuzzer<'a> {
    /// "fuzz_sessions" or "fuzz_firefox_sessions", for messages.
    pub program: &'a str,
    /// The words for the start: "inputs" or "sessions".
    pub what: &'a str,
    pub corpus_len: usize,
    pub mutate: &'a dyn Fn(&mut Random) -> Vec<u8>,
    pub check: &'a dyn Fn(&[u8]) -> Result<(), String>,
    /// Whether an input slower than a second is reported as the slowest so far.
    pub slowest_note: bool,
    /// The longest crash line (the Firefox fuzzer cuts it at 500 characters).
    pub crash_cut: Option<usize>,
    pub usage: &'a str,
}

/// What a run found.
#[derive(Debug, Clone, PartialEq)]
pub struct Outcome {
    pub seed: i64,
    pub inputs: u64,
    pub crashes: Vec<i64>,
    pub hangs: Vec<i64>,
    pub slowest_ms: i64,
    pub slowest_seed: Option<i64>,
}

fn panic_text(payload: Box<dyn std::any::Any + Send>) -> String {
    let text = payload
        .downcast_ref::<String>()
        .cloned()
        .or_else(|| payload.downcast_ref::<&str>().map(|s| s.to_string()))
        .unwrap_or_else(|| "a panic".into());
    format!("panic: {text}")
}

/// `check(data)`, a panic caught and named.
pub fn checked(fuzzer: &Fuzzer, data: &[u8]) -> Result<(), String> {
    match panic::catch_unwind(AssertUnwindSafe(|| (fuzzer.check)(data))) {
        Ok(result) => result,
        Err(payload) => Err(panic_text(payload)),
    }
}

fn save(out: Option<&Path>, name: String, data: &[u8]) {
    if let Some(out) = out {
        let _ = fs::create_dir_all(out).and_then(|()| fs::write(out.join(name), data));
    }
}

fn seed_text(seed: Option<i64>) -> String {
    seed.map_or("None".into(), |s| s.to_string())
}

/// Runs mutated inputs for `minutes`, the first from `seed`; `say` prints each line.
pub fn run(
    fuzzer: &Fuzzer,
    minutes: f64,
    seed: i64,
    out: Option<&Path>,
    slow: f64,
    say: &mut dyn FnMut(&str),
) -> Outcome {
    let report_every = 60.0;
    let started = Instant::now();
    let mut next_report = report_every;
    let mut found = Outcome {
        seed,
        inputs: 0,
        crashes: Vec::new(),
        hangs: Vec::new(),
        slowest_ms: 0,
        slowest_seed: None,
    };
    let mut slowest = 0.0f64;
    say(&format!(
        "fuzz: seed {seed}, {} {} to start from, {} minute(s)",
        fuzzer.corpus_len,
        fuzzer.what,
        python_g(minutes)
    ));
    while started.elapsed().as_secs_f64() < minutes * 60.0 {
        let input_seed = seed.wrapping_add(found.inputs as i64);
        let data = (fuzzer.mutate)(&mut Random::new(input_seed));
        let begun = process_time();
        if let Err(why) = checked(fuzzer, &data) {
            found.crashes.push(input_seed);
            let mut line = format!("fuzz: CRASH at seed {input_seed}: {why}");
            if let Some(cut) = fuzzer.crash_cut {
                line = line.chars().take(cut).collect();
            }
            say(&line);
            save(out, format!("crash-{input_seed}.bin"), &data);
        }
        let took = process_time() - begun;
        if took > slowest {
            slowest = took;
            found.slowest_seed = Some(input_seed);
            if fuzzer.slowest_note && took > 1.0 {
                say(&format!(
                    "fuzz: slowest so far: seed {input_seed}, {:.0} ms of processor time",
                    took * 1000.0
                ));
            }
        }
        if took > slow {
            found.hangs.push(input_seed);
            say(&format!("fuzz: HANG at seed {input_seed}: {took:.1} s"));
            save(out, format!("slow-{input_seed}.bin"), &data);
        }
        found.inputs += 1;
        if started.elapsed().as_secs_f64() >= next_report {
            say(&format!(
                "fuzz: {} inputs, {} crash(es), {} hang(s), slowest {:.0} ms (seed {})",
                found.inputs,
                found.crashes.len(),
                found.hangs.len(),
                slowest * 1000.0,
                seed_text(found.slowest_seed)
            ));
            next_report += report_every;
        }
    }
    found.slowest_ms = (slowest * 1000.0).round_ties_even() as i64;
    found
}

/// The command line of a fuzzer: its exit status (0 when nothing crashed or hung, 1 when something did, 2 for
/// arguments it does not take). `quiet` keeps a caught panic from being printed where it happens.
pub fn main_with(fuzzer: &Fuzzer, args: &[String], out: &mut dyn Write, err: &mut dyn Write, quiet: &dyn Fn()) -> i32 {
    let (mut minutes, mut seed, mut folder, mut slow, mut repeat) = (1.0f64, None, None::<PathBuf>, 10.0f64, None);
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        let (name, inline) = match arg.split_once('=') {
            Some((name, value)) if name.starts_with("--") => (name, Some(value.to_string())),
            _ => (arg.as_str(), None),
        };
        if name == "-h" || name == "--help" {
            let _ = writeln!(out, "{}", fuzzer.usage);
            return 0;
        }
        if !["--minutes", "--seed", "--out", "--slow", "--repeat"].contains(&name) {
            let _ = writeln!(
                err,
                "{}: unrecognized arguments: {arg}\n\n{}",
                fuzzer.program, fuzzer.usage
            );
            return 2;
        }
        let Some(value) = inline.or_else(|| args.next().cloned()) else {
            let _ = writeln!(err, "{}: argument {name}: expected one argument", fuzzer.program);
            return 2;
        };
        let bad = |kind: &str, err: &mut dyn Write| {
            let _ = writeln!(
                err,
                "{}: argument {name}: invalid {kind} value: '{value}'",
                fuzzer.program
            );
            2
        };
        match name {
            "--minutes" | "--slow" => match value.trim().parse::<f64>() {
                Ok(v) if name == "--minutes" => minutes = v,
                Ok(v) => slow = v,
                Err(_) => return bad("float", err),
            },
            "--seed" | "--repeat" => match value.trim().parse::<i64>() {
                Ok(v) if name == "--seed" => seed = Some(v),
                Ok(v) => repeat = Some(v),
                Err(_) => return bad("int", err),
            },
            _ => folder = Some(PathBuf::from(value)),
        }
    }
    if let Some(repeat) = repeat {
        let data = (fuzzer.mutate)(&mut Random::new(repeat));
        let _ = writeln!(out, "fuzz: seed {repeat}, {} bytes", data.len());
        if let Err(why) = checked(fuzzer, &data) {
            let _ = writeln!(err, "{why}");
            return 1;
        }
        let _ = writeln!(out, "fuzz: no crash");
        return 0;
    }
    let seed = seed.unwrap_or_else(|| now() as i64);
    quiet();
    let found = run(fuzzer, minutes, seed, folder.as_deref(), slow, &mut |line| {
        let _ = writeln!(out, "{line}");
        let _ = out.flush();
    });
    let _ = writeln!(
        out,
        "fuzz: done, {} inputs from seed {}, {} crash(es), {} hang(s), slowest {} ms of processor time (seed {})",
        found.inputs,
        found.seed,
        found.crashes.len(),
        found.hangs.len(),
        found.slowest_ms,
        seed_text(found.slowest_seed)
    );
    for seed in found.crashes.iter().chain(&found.hangs) {
        let _ = writeln!(out, "fuzz: repeat with --repeat {seed}");
    }
    if found.crashes.is_empty() && found.hangs.is_empty() {
        0
    } else {
        1
    }
}

pub const USAGE: &str = "\
Fuzzing of the session reader (ROADMAP P3.15): mutated golden files must never crash or hang it.

Each input is one of the golden session files (tools/migrate/tests/data/sessions/*/, built into the program) or a
small made-up one, changed by one to four mutations: flipped bits, bytes set to edge values, cuts, splices from
another file, huge lengths written over a command's size or a pickle's length field, commands dropped, doubled or
given another id, random bytes put in. Every input is read as a Session_ and as a Tabs_ file, and its saved-group
links are taken out as the import does. Only a SessionError may come out; anything else is a crash. Inputs that
read must give JSON, the unlinking must not change their reading, and copying a file command by command must give
the same bytes. An input slower than --slow seconds counts as a hang.

Input N of a run with seed S is made from the seed S + N, so a failure repeats: the seed is printed and the input
saved to --out (crash-<seed>.bin); --repeat <seed> runs that one input again and shows the error.
    thoron-fuzz-sessions --minutes 20 [--seed 1] [--out <folder>] [--slow <seconds>]
    thoron-fuzz-sessions --repeat 123456
For a long run in the background (PowerShell), with the output in a file:
    Start-Process thoron-fuzz-sessions.exe -ArgumentList '--minutes','1440','--out','<folder>'
        -RedirectStandardOutput <folder>\\fuzz.log -WindowStyle Hidden
Exit status 0 when nothing crashed or hung.";

/// The fuzzer of the session reader, with `check` as its check.
pub fn fuzzer<'a>(
    corpus: &'a [Vec<u8>],
    mutate_one: &'a dyn Fn(&mut Random) -> Vec<u8>,
    check: &'a dyn Fn(&[u8]) -> Result<(), String>,
) -> Fuzzer<'a> {
    Fuzzer {
        program: "fuzz_sessions",
        what: "inputs",
        corpus_len: corpus.len(),
        mutate: mutate_one,
        check,
        slowest_note: true,
        crash_cut: None,
        usage: USAGE,
    }
}
