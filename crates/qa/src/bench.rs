// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! `thoron-qa bench`: the offline benchmark harness (ROADMAP Q.1): start-up time, memory (private bytes) with 1
//! and 20 tabs, idle CPU. Its whole description is [`BENCH_DOC`], the help of `thoron-qa bench`.
//!
//! The browser launcher and its stop ([`launch`], [`stop`]), the local page server ([`PingServer`]) and the
//! process tree's totals ([`processes`], [`total`]) are what most checks take from here.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Condvar, Mutex};

use thoron_common::pyjson::{json, Map, Value};

use crate::cdp::WebSocket;
use crate::error::{Error, Result};
use crate::files;
use crate::http::{self, Server};
use crate::process::Process;
use crate::py;
use crate::setting::Setting;

pub use crate::texts::BENCH_DOC;

pub const REPEATABLE_PCT: f64 = 3.0;
/// Measures near 0 that are also repeatable when their runs are this close, in the measure's own unit.
pub const REPEATABLE_FLOOR: [(&str, f64); 1] = [("idle_cpu_pct", 0.1)];

/// The floor of `key` in [`REPEATABLE_FLOOR`], 0 for the others. The idle CPU with busy background tabs
/// (idle_cpu_<n>_busy_tabs_pct) has that of the idle CPU.
pub fn repeatable_floor(key: &str) -> f64 {
    let busy = key.starts_with("idle_cpu_") && key.ends_with("_busy_tabs_pct");
    let key = if busy { "idle_cpu_pct" } else { key };
    REPEATABLE_FLOOR
        .iter()
        .find(|(k, _)| *k == key)
        .map(|(_, f)| *f)
        .unwrap_or(0.0)
}

/// The page the local server serves (PAGE).
pub fn page() -> String {
    format!(
        "<!doctype html><html><head><meta charset='utf-8'><title>bench</title></head><body><h1>Thoron bench</h1><p>{}\
         </p><script>addEventListener('load', () => fetch('/ping').catch(() => {{}}));</script></body></html>",
        "Lorem ipsum dolor sit amet. ".repeat(200)
    )
}

/// The page of one busy background tab: a turning box, a 10 ms timer that counts up and writes its count into
/// the page, and an animation frame loop. It calls `/ping` only while `document.hidden` is true, at load and at
/// every `visibilitychange`, so a `/ping` from it says that the tab is in the background.
pub fn busy_page() -> String {
    r#"<!doctype html><html><head><meta charset='utf-8'><title>bench busy</title>
<style>
@keyframes turn { to { transform: rotate(360deg); } }
#box { width: 40px; height: 40px; background: #468; animation: turn 1s linear infinite; }
</style></head><body><h1>Thoron bench busy</h1><div id="box"></div><p id="count">0</p>
<script>
let count = 0;
setInterval(() => {
  count += 1;
  document.getElementById('count').textContent = count;
}, 10);
const frame = () => { requestAnimationFrame(frame); };
requestAnimationFrame(frame);
const ping = () => {
  if (document.hidden) fetch('/ping').catch(() => {});
};
addEventListener('load', ping);
addEventListener('visibilitychange', ping);
</script></body></html>"#
        .to_string()
}

/// Start-up varies most from one run to the next: on this PC, quiet, single starts spread with a standard
/// deviation of 14.5 ms (5 % of a start). Three series of 5 starts had medians within 3 % in 43 % of 2000 trials
/// drawn from 96 real starts, of 30 starts in 98 % (2026-11-27), so start-up takes 30 runs; the others keep --runs.
pub const STARTUP_RUNS: i64 = 30;

/// Every page of the harness is on 127.0.0.1. With Windows' "Automatically detect settings" on (its default), a
/// browser first looks for a proxy (WPAD), and every first page waits for that: it measures the network's proxy
/// detection, not the browser, so the harness's browsers use no proxy.
pub const NO_PROXY: &str = "--no-proxy-server";

/// How the browser is told that every `.test` name is this PC and every other name is unreachable, for the pages
/// of `--different-sites`: each tab is on `site-<i>.test`, a site of its own, and the run stays offline. Those
/// names are plain http test sites, so HTTPS upgrades are turned off in such a run too, as in the other checks
/// with test sites.
pub const SITES_RULE: &str = "--host-resolver-rules=MAP *.test 127.0.0.1, MAP * ~NOTFOUND, EXCLUDE 127.0.0.1";

pub const PROFILES: [&str; 4] = ["Default", "Profile 1", "Profile 2", "Profile 3"];

/// The address `url` of the local server with its host `127.0.0.1` replaced by `site-<i>.test`, everything else
/// kept, so tab `i` is a page of a site of its own; an error when `url` is not an address of the local server.
pub fn site_url(url: &str, i: i64) -> Result<String> {
    if !url.contains("://127.0.0.1") {
        return Err(Error::Bench(format!("not an address of the local server: {url}")));
    }
    Ok(url.replacen("://127.0.0.1", &format!("://site-{i}.test"), 1))
}

/// Whether the host of `url` (between `://` and the next `:` or `/`) ends with `.test`.
fn is_test_site(url: &str) -> bool {
    let Some((_, rest)) = url.split_once("://") else {
        return false;
    };
    let host = rest.split([':', '/']).next().unwrap_or(rest);
    host.ends_with(".test")
}

/// The address of each tab of a memory run: tab 0 first, then 1 to `tabs - 1`, and at least one address even when
/// `tabs` is below 1. With `sites`, tab `i` is a page of `site-<i>.test`.
pub fn tab_urls(server: &dyn Pages, tabs: i64, sites: bool) -> Result<Vec<String>> {
    let mut urls = Vec::new();
    for i in 0..tabs.max(1) {
        let url = server.url(&format!("page?{i}"));
        urls.push(if sites { site_url(&url, i)? } else { url });
    }
    Ok(urls)
}

/// A process as [`processes`] lists it.
#[derive(Clone, Debug, PartialEq)]
pub struct Proc {
    pub pid: u64,
    pub ppid: u64,
    /// Private memory in bytes (on Linux `Private_Clean` and `Private_Dirty` of `smaps_rollup`).
    pub ws: u64,
    /// CPU time in seconds.
    pub cpu: f64,
}

/// `root` and every process below it. Windows reuses process ids, so a parent id may name a newer process: two
/// processes can then name each other as parent. Each process is taken once, or the walk would never end.
pub fn tree(procs: &[Proc], root: u64) -> Result<Vec<&Proc>> {
    let by_pid: std::collections::HashMap<u64, &Proc> = procs.iter().map(|p| (p.pid, p)).collect();
    if !by_pid.contains_key(&root) {
        return Err(Error::Bench(format!("process {root} is not running")));
    }
    let (mut out, mut todo, mut seen) = (Vec::new(), vec![root], std::collections::HashSet::from([root]));
    while let Some(pid) = todo.pop() {
        out.push(by_pid[&pid]);
        for p in procs {
            if p.ppid == pid && !seen.contains(&p.pid) {
                seen.insert(p.pid);
                todo.push(p.pid);
            }
        }
    }
    Ok(out)
}

/// A process's private memory when it could not be read (Linux: its `smaps_rollup` refused); [`total`] refuses a
/// tree that holds one rather than count it as nothing.
pub const UNREADABLE: u64 = u64::MAX;

/// The private memory, in bytes, of a `/proc/<pid>/smaps_rollup`: its `Private_Clean` and `Private_Dirty` (kB).
/// None when either is missing.
pub fn smaps_private(text: &str) -> Option<u64> {
    let mut found = 0;
    let mut sum = 0;
    for line in text.lines() {
        for key in ["Private_Clean:", "Private_Dirty:"] {
            if let Some(rest) = line.strip_prefix(key) {
                let kb: u64 = rest.trim().strip_suffix("kB")?.trim().parse().ok()?;
                sum += kb * 1024;
                found += 1;
            }
        }
    }
    (found == 2).then_some(sum)
}

/// The private memory of a process from the read of its `smaps_rollup`: None when the process is gone (the file is
/// not there), 0 when it has ended and is not yet reaped (the read fails with `ESRCH`; `statm` then says 0), and
/// [`UNREADABLE`] when the system refuses it or the text holds no private memory.
pub fn private_of(read: std::io::Result<String>) -> Option<u64> {
    // Linux's ESRCH, named here as libc is a dependency on Unix only
    const ESRCH: i32 = 3;
    match read {
        Ok(text) => Some(smaps_private(&text).unwrap_or(UNREADABLE)),
        Err(e) if e.raw_os_error() == Some(ESRCH) => Some(0),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(_) => Some(UNREADABLE),
    }
}

/// The sum of `key` ("ws" or "cpu") over [`tree`].
pub fn total(procs: &[Proc], root: u64, key: &str) -> Result<f64> {
    let members = tree(procs, root)?;
    match key {
        "ws" => match members.iter().find(|p| p.ws == UNREADABLE) {
            Some(p) => Err(Error::Bench(format!(
                "the private memory of process {} could not be read (/proc/{}/smaps_rollup): measure memory where \
                 the browser's processes can be read",
                p.pid, p.pid
            ))),
            None => Ok(members.iter().map(|p| p.ws).sum::<u64>() as f64),
        },
        "cpu" => Ok(py::sum(members.iter().map(|p| p.cpu))),
        other => Err(Error::key(other)),
    }
}

/// `values` without the first `warmup` of them (Python's slice `values[warmup:]`).
pub fn without_warmup(values: &[f64], warmup: i64) -> Vec<f64> {
    let n = values.len() as i64;
    let start = if warmup < 0 { (n + warmup).max(0) } else { warmup.min(n) };
    values[start as usize..].to_vec()
}

/// A float as json holds it (NaN and the infinities too).
fn float(x: f64) -> Value {
    Value::Float(x)
}

/// A percentage cannot describe a nonzero range around a zero median. Keep the numeric zero that
/// older readers use for the noise allowance, and mark the percentage as undefined in that case.
/// Return the verdict before rounding so each report can keep its existing field order.
fn record_spread(out: &mut Map, prefix: &str, median: f64, range: f64, floor: f64) -> bool {
    let spread = if median != 0.0 {
        Some(range / median.abs() * 100.0)
    } else if range == 0.0 {
        Some(0.0)
    } else {
        None
    };
    out.insert(
        format!("{prefix}spread_pct").into(),
        float(py::round(spread.unwrap_or(0.0), 1)),
    );
    if spread.is_none() {
        out.insert(format!("{prefix}spread_defined").into(), json!(false));
    }
    range <= floor || spread.is_some_and(|pct| pct <= REPEATABLE_PCT)
}

/// Median and spread of `values`; repeatable when the spread is within 3 %, or when the runs are within `floor`
/// of each other (for a measure near 0).
pub fn summarise(values: &[f64], floor: f64) -> Result<Map> {
    if values.len() < 3 {
        return Err(Error::Bench("at least 3 runs are needed".into()));
    }
    let med = py::median(values);
    let rng = py::range(values);
    let mut out = Map::new();
    out.insert("median".into(), float(py::round(med, 1)));
    let repeatable = record_spread(&mut out, "", med, rng, floor);
    out.insert("range".into(), float(py::round(rng, 2)));
    out.insert("runs".into(), json!(values.len()));
    out.insert("repeatable".into(), json!(repeatable));
    out.insert(
        "values".into(),
        Value::List(values.iter().map(|v| float(py::round(*v, 1))).collect()),
    );
    Ok(out)
}

/// The summary of every run of every series, with each series' median and how far those medians spread; the
/// series agree when that spread is within 3 %, or when the medians are within `floor` of each other.
pub fn summarise_series(series: &[Vec<f64>], floor: f64) -> Result<Map> {
    let all: Vec<f64> = series.iter().flatten().copied().collect();
    let mut out = summarise(&all, floor)?;
    let medians = series
        .iter()
        .map(|values| py::median_of(values))
        .collect::<Result<Vec<f64>>>()?;
    let mid = py::median(&medians);
    let rng = py::range(&medians);
    out.insert("series".into(), json!(series.len()));
    out.insert(
        "series_medians".into(),
        Value::List(medians.iter().map(|m| float(py::round(*m, 1))).collect()),
    );
    let agree = record_spread(&mut out, "series_", mid, rng, floor);
    out.insert("series_repeatable".into(), json!(agree));
    Ok(out)
}

/// The report as a Markdown table.
pub fn to_markdown(results: &Map) -> String {
    let is_summary = |s: &Value| s.as_object().is_some_and(|m| m.contains_key("median"));
    let series = results
        .values()
        .any(|s| s.as_object().is_some_and(|m| m.contains_key("series_medians")));
    let field = |s: &Value, key: &str| py::str_of(s.get(key));
    let spread = |s: &Value, prefix: &str| {
        if s.get(format!("{prefix}spread_defined")) == Some(&json!(false)) {
            "n/a".to_string()
        } else {
            format!("{} %", field(s, &format!("{prefix}spread_pct")))
        }
    };
    let mut first = format!(
        "# Benchmark: {} {}",
        results.get("browser").map(py::str).unwrap_or_default(),
        results.get("version").map(py::str).unwrap_or_default()
    );
    if let Some(name) = results
        .get("setting")
        .and_then(|s| s.get("name"))
        .and_then(Value::as_str)
    {
        first = format!("{} with the setting under test {name}", py::rstrip(&first));
    }
    let mut out = vec![py::rstrip(&first).to_string(), String::new()];
    if series {
        out.push(
            "| Measure | Median | Per-run spread | Runs | Medians of the series | Their spread | Series agree |".into(),
        );
        out.push("|---|---|---|---|---|---|---|".into());
    } else {
        out.push("| Measure | Median | Spread | Runs | Repeatable |".into());
        out.push("|---|---|---|---|---|".into());
    }
    for (key, s) in results {
        if is_summary(s) && series {
            let medians: Vec<String> = s
                .get("series_medians")
                .and_then(Value::as_array)
                .map(|m| m.iter().map(py::str).collect())
                .unwrap_or_default();
            out.push(format!(
                "| {key} | {} | {} | {} | {} | {} | {} |",
                field(s, "median"),
                spread(s, ""),
                field(s, "runs"),
                medians.join(", "),
                spread(s, "series_"),
                if py::truthy_of(s.get("series_repeatable")) {
                    "yes"
                } else {
                    "no"
                }
            ));
        } else if is_summary(s) {
            out.push(format!(
                "| {key} | {} | {} | {} | {} |",
                field(s, "median"),
                spread(s, ""),
                field(s, "runs"),
                if py::truthy_of(s.get("repeatable")) {
                    "yes"
                } else {
                    "no"
                }
            ));
        }
    }
    for (key, s) in results {
        let floor = key.as_str().map_or(0.0, repeatable_floor);
        if floor > 0.0 && s.is_object() {
            out.push(String::new());
            let samples = if s.get("series_medians").is_some() {
                "series medians"
            } else {
                "runs"
            };
            out.push(format!(
                "{key} also counts as repeatable if the unrounded range across {samples} is at most {} percentage points.",
                py::float_repr(floor)
            ));
        }
    }
    out.join("\n") + "\n"
}

/// What a page server tells the harness; [`PingServer`] is the real one.
pub trait Pages {
    /// The address of `name` on the server.
    fn url(&self, name: &str) -> String;
    /// Waits up to `timeout` seconds for the first /ping; whether it came.
    fn wait(&self, timeout: f64) -> bool;
    /// When the first /ping came ([`py::perf_counter`]'s clock).
    fn first_ping(&self) -> Option<f64>;
    /// How many different pages have loaded so far.
    fn loaded(&self) -> usize;
}

type Ping = Arc<(Mutex<Option<f64>>, Condvar)>;

/// The pages whose `/ping` came: the `Referer` of each with one, and a count of those without.
#[derive(Default)]
struct LoadedPages {
    referers: std::collections::HashSet<String>,
    anonymous: usize,
}

impl LoadedPages {
    /// Records a `/ping` from a page with `referer` (none when the request had no `Referer` header).
    fn add(&mut self, referer: Option<&str>) {
        match referer {
            Some(referer) => {
                self.referers.insert(referer.to_string());
            }
            None => self.anonymous += 1,
        }
    }

    /// How many different pages have pinged.
    fn count(&self) -> usize {
        self.referers.len() + self.anonymous
    }
}

type Loaded = Arc<Mutex<LoadedPages>>;

/// Serves [`page`] at /page and records the first /ping and the pages that pinged, on 127.0.0.1 only; stopped
/// when dropped.
pub struct PingServer {
    server: Server,
    pub base: String,
    ping: Ping,
    loaded: Loaded,
}

impl PingServer {
    /// Serving from now on.
    pub fn new() -> Result<PingServer> {
        PingServer::with_clock(py::perf_counter)
    }

    /// With the clock the first /ping is timed by (the finest there is, for the real harness).
    pub fn with_clock(clock: fn() -> f64) -> Result<PingServer> {
        let ping: Ping = Arc::new((Mutex::new(None), Condvar::new()));
        let seen = ping.clone();
        let loaded: Loaded = Arc::new(Mutex::new(LoadedPages::default()));
        let counted = loaded.clone();
        let still = page();
        let busy = busy_page();
        let server = Server::start(move |request, reply| {
            if request.method != "GET" {
                let _ = reply.send_error(501, Some(&format!("Unsupported method ('{}')", request.method)));
                return;
            }
            let (body, kind): (&[u8], &str) = if request.path.starts_with("/ping") {
                let (lock, signal) = &*seen;
                let mut first = lock.lock().unwrap_or_else(|e| e.into_inner());
                if first.is_none() {
                    *first = Some(clock());
                    signal.notify_all();
                }
                counted
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .add(request.header("Referer"));
                (b"ok", "text/plain")
            } else if request.path.starts_with("/busy") {
                (busy.as_bytes(), "text/html; charset=utf-8")
            } else {
                (still.as_bytes(), "text/html; charset=utf-8")
            };
            reply.send_response(200);
            reply.send_header("Content-Type", kind);
            reply.send_header("Content-Length", &body.len().to_string());
            if reply.end_headers().is_ok() {
                let _ = reply.write(body);
            }
        })?;
        let base = server.base();
        Ok(PingServer {
            server,
            base,
            ping,
            loaded,
        })
    }

    /// Stops serving (dropping it does too).
    pub fn shutdown(&mut self) {
        self.server.shutdown();
    }
}

impl Pages for PingServer {
    fn url(&self, name: &str) -> String {
        format!("{}/{name}", self.base)
    }

    fn wait(&self, timeout: f64) -> bool {
        let (lock, signal) = &*self.ping;
        let first = lock.lock().unwrap_or_else(|e| e.into_inner());
        let limit = std::time::Duration::from_secs_f64(timeout.max(0.0));
        let (first, _) = signal
            .wait_timeout_while(first, limit, |first| first.is_none())
            .unwrap_or_else(|e| e.into_inner());
        first.is_some()
    }

    fn first_ping(&self) -> Option<f64> {
        *self.ping.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn loaded(&self) -> usize {
        self.loaded.lock().unwrap_or_else(|e| e.into_inner()).count()
    }
}

/// pid, parent, private memory (bytes) and CPU time (s) of every process: on Windows
/// Win32_Process's ProcessId, ParentProcessId, PrivatePageCount and KernelModeTime + UserModeTime, with WMI given
/// 60 s to answer. When WMI cannot list them there are none, as the PowerShell that read them printed none then.
#[cfg(windows)]
pub fn processes() -> Result<Vec<Proc>> {
    use crate::win32_process;
    let listing = match win32_process::list(Some(std::time::Duration::from_secs(60))) {
        Ok(listing) => listing,
        Err(win32_process::Error::Failed(_)) => Vec::new(),
        Err(e) => return Err(Error::Expired(e.to_string())),
    };
    Ok(listing
        .iter()
        .map(|p| Proc {
            pid: u64::from(p.process_id),
            ppid: u64::from(p.parent_process_id),
            ws: p.private_page_count,
            cpu: (p.kernel_mode_time + p.user_mode_time) as f64 / 1e7,
        })
        .collect())
}

/// pid, parent, private memory (bytes: `Private_Clean` and `Private_Dirty` of `smaps_rollup`, as Windows counts
/// private bytes; [`UNREADABLE`] when the system refuses it) and CPU time (s) of every process.
#[cfg(not(windows))]
pub fn processes() -> Result<Vec<Proc>> {
    // SAFETY: sysconf takes plain constants and returns numbers.
    let tick = unsafe { libc::sysconf(libc::_SC_CLK_TCK) };
    let mut procs = Vec::new();
    for entry in fs::read_dir("/proc")?.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.is_empty() || !name.bytes().all(|b| b.is_ascii_digit()) {
            continue;
        }
        let read = || -> Option<Proc> {
            let stat = fs::read_to_string(entry.path().join("stat")).ok()?;
            let f: Vec<&str> = py::split(stat.rsplit_once(')')?.1);
            let ws = private_of(fs::read_to_string(entry.path().join("smaps_rollup")))?;
            Some(Proc {
                pid: name.parse().ok()?,
                ppid: py::int(f.get(1)?)? as u64,
                cpu: (py::int(f.get(11)?)? + py::int(f.get(12)?)?) as f64 / tick as f64,
                ws,
            })
        };
        if let Some(p) = read() {
            procs.push(p);
        }
    }
    Ok(procs)
}

/// The setting under test for every browser the measurement starts (`--setting`, `--browser-arg`), set once from
/// the command line: one build measured with a feature on and off, for example `--enable-features=RustyJpegFeature`.
static SETTING: std::sync::OnceLock<Setting> = std::sync::OnceLock::new();

/// Measures with `setting` from now on, once it is checked against every command line the measurement starts
/// (a switch given twice is refused) and `browser` has no flags file ([`crate::setting::refuse_flags_files`]).
/// A second call keeps the first setting.
pub fn use_setting(setting: Setting, browser: &Path) -> Result<()> {
    crate::setting::refuse_flags_files(browser)?;
    let p = Path::new("profile");
    for base in [
        launch_command(browser, p, &[], true),
        launch_command(browser, p, &["http://site-0.test:1/".into()], true),
        profile_command(browser, p, "Default"),
        picker_command(browser, p),
        settings_command(browser, p, "Default"),
        windows_command(browser, p),
    ] {
        setting.args(&base)?;
    }
    let _ = SETTING.set(setting);
    Ok(())
}

/// The setting under test, if [`use_setting`] gave one.
pub fn setting() -> Option<&'static Setting> {
    SETTING.get()
}

fn with_browser_args(args: Vec<String>) -> Vec<String> {
    match SETTING.get() {
        Some(setting) => setting
            .args(&args)
            .expect("use_setting checked the setting against each command line"),
        None => args,
    }
}

/// The command line [`launch`] starts.
pub fn launch_command(browser: &Path, profile: &Path, urls: &[String], devtools: bool) -> Vec<String> {
    let extra: Vec<String> = if devtools {
        vec![
            "--remote-debugging-address=127.0.0.1".into(),
            "--remote-debugging-port=0".into(),
        ]
    } else {
        Vec::new()
    };
    let mut args = vec![
        browser.display().to_string(),
        "--headless=new".into(),
        format!("--user-data-dir={}", profile.display()),
        "--no-first-run".into(),
        "--no-default-browser-check".into(),
        NO_PROXY.into(),
    ];
    args.extend(extra);
    if urls.iter().any(|url| is_test_site(url)) {
        args.push(SITES_RULE.into());
        // plain http test sites: no HTTPS-First (Thoron turns it on by default, S.21)
        args.push(format!(
            "--disable-features={}",
            crate::adblock_cosmetic_check::NO_HTTPS_FIRST
        ));
    }
    args.extend(urls.iter().cloned());
    with_browser_args(args)
}

/// Starts `args` with its output dropped; on Linux in a session of its own, so [`stop`] ends its whole group.
pub fn spawn(args: &[String], new_session: bool) -> Result<Process> {
    let mut command = Command::new(&args[0]);
    command.args(&args[1..]).stdout(Stdio::null()).stderr(Stdio::null());
    #[cfg(unix)]
    if new_session {
        use std::os::unix::process::CommandExt;
        // SAFETY: setsid is async-signal-safe and touches nothing of the parent; it runs in the child between
        // fork and exec.
        unsafe {
            command.pre_exec(|| {
                libc::setsid();
                Ok(())
            });
        }
    }
    #[cfg(not(unix))]
    let _ = new_session;
    Process::spawn(&mut command)
}

/// `_launch()`: the browser headless on `profile`, without a proxy, opening `urls` (with DevTools on 127.0.0.1
/// and a free port when `devtools`).
pub fn launch(browser: &Path, profile: &Path, urls: &[String], devtools: bool) -> Result<Process> {
    spawn(&launch_command(browser, profile, urls, devtools), !cfg!(windows))
}

/// `_stop()`: the browser's whole process tree ended, then its profile removed.
pub fn stop(proc: &mut Process, profile: &Path) {
    kill_tree(proc);
    let _ = proc.wait_timeout(20.0);
    py::sleep(2.0);
    files::rmtree(profile);
}

/// The process and everything it started, ended at once (taskkill /T /F on Windows, its process group on Linux).
pub fn kill_tree(proc: &mut Process) {
    #[cfg(windows)]
    {
        let _ = crate::process::run(
            Command::new("taskkill").args(["/T", "/F", "/PID", &proc.pid().to_string()]),
            None,
        );
    }
    #[cfg(unix)]
    {
        // SAFETY: killpg takes plain numbers; a group that is gone already gives an error, which is ignored.
        unsafe {
            libc::killpg(proc.pid() as libc::pid_t, libc::SIGKILL);
        }
    }
}

/// What the harness does that tests replace: starting and stopping the browser, its DevTools port, the page
/// server, the pauses, and the measures themselves.
#[allow(clippy::type_complexity)]
pub struct Env {
    pub launch: Box<dyn Fn(&Path, &Path, &[String], bool) -> Result<Process>>,
    pub stop: Box<dyn Fn(&mut Process, &Path)>,
    pub port_file: Box<dyn Fn(&Path, f64) -> Result<u16>>,
    pub close_by_devtools: Box<dyn Fn(u16) -> Result<()>>,
    pub ping_server: Box<dyn Fn() -> Result<Box<dyn Pages>>>,
    pub sleep: Box<dyn Fn(f64)>,
    pub startup_template: Box<dyn Fn(&Env, &Path, &Path, f64) -> Result<PathBuf>>,
    pub run_startup: Box<dyn Fn(&Env, &Path, &Path, i64) -> Result<Vec<f64>>>,
    pub run_memory: Box<dyn Fn(&Env, &Path, &Path, i64, i64) -> Result<Vec<f64>>>,
    pub run_memory_sites: Box<dyn Fn(&Env, &Path, &Path, i64, i64) -> Result<Vec<f64>>>,
    pub run_idle_cpu: Box<dyn Fn(&Env, &Path, &Path, i64) -> Result<Vec<f64>>>,
    pub run_busy_tabs: Box<dyn Fn(&Env, &Path, &Path, i64, i64) -> Result<Vec<f64>>>,
    pub run_startup_profiles: Box<dyn Fn(&Env, &Path, &Path, i64) -> Result<Vec<f64>>>,
    pub run_startup_profile_windows: Box<dyn Fn(&Env, &Path, &Path, i64) -> Result<Vec<f64>>>,
}

impl Default for Env {
    fn default() -> Env {
        Env {
            launch: Box::new(launch),
            stop: Box::new(stop),
            port_file: Box::new(port_file),
            close_by_devtools: Box::new(close_by_devtools),
            ping_server: Box::new(|| Ok(Box::new(PingServer::new()?) as Box<dyn Pages>)),
            sleep: Box::new(py::sleep),
            startup_template: Box::new(startup_template_with),
            run_startup: Box::new(|env, browser, work, runs| run_startup_with(env, browser, work, runs, 60.0)),
            run_memory: Box::new(|env, browser, work, runs, tabs| {
                run_memory_with(env, browser, work, runs, tabs, 20.0, false)
            }),
            run_memory_sites: Box::new(|env, browser, work, runs, tabs| {
                run_memory_with(env, browser, work, runs, tabs, 20.0, true)
            }),
            run_idle_cpu: Box::new(|env, browser, work, runs| run_idle_cpu_with(env, browser, work, runs, 30.0, 15.0)),
            run_busy_tabs: Box::new(|env, browser, work, runs, tabs| {
                run_busy_tabs_with(env, browser, work, runs, tabs, 30.0, 15.0)
            }),
            run_startup_profiles: Box::new(|env, browser, work, runs| {
                run_startup_profiles_with(env, browser, work, runs, 60.0)
            }),
            run_startup_profile_windows: Box::new(|env, browser, work, runs| {
                run_startup_profile_windows_with(env, browser, work, runs, 60.0)
            }),
        }
    }
}

const LEFT_BY_A_BROWSER: [&str; 5] = [
    "DevToolsActivePort",
    "lockfile",
    "SingletonLock",
    "SingletonSocket",
    "SingletonCookie",
];

/// A returning person's profile: made by one start with the local page and closed through DevTools, as a person
/// closes the browser. Start-up is measured on copies of it: a new empty profile makes the browser build the
/// whole profile on the disk first, which added about 280 ms and most of the spread.
pub fn startup_template(browser: &Path, work: &Path, timeout: f64) -> Result<PathBuf> {
    startup_template_with(&Env::default(), browser, work, timeout)
}

pub fn startup_template_with(env: &Env, browser: &Path, work: &Path, timeout: f64) -> Result<PathBuf> {
    let path = new_profile("bench-template-", work, &["Default"])?;
    let mut proc: Option<Process> = None;
    let made = (|| -> Result<()> {
        let server = (env.ping_server)()?;
        proc = Some((env.launch)(browser, &path, &[server.url("page")], true)?);
        if !server.wait(timeout) {
            return Err(Error::Bench(format!(
                "the page did not load within {} s",
                py::num(timeout)
            )));
        }
        (env.sleep)(5.0);
        (env.close_by_devtools)((env.port_file)(&path, timeout)?)?;
        if let Some(proc) = proc.as_mut() {
            proc.wait_timeout(30.0)?;
        }
        Ok(())
    })();
    if let Err(exc) = made {
        // the browser's whole tree is stopped and the half-made template removed, whatever failed
        match proc.as_mut() {
            Some(proc) => (env.stop)(proc, &path),
            None => files::rmtree(&path),
        }
        return Err(match exc {
            Error::Expired(_) => Error::Bench("the browser did not close".into()),
            Error::Bench(text) => Error::Bench(text),
            other => Error::Bench(format!("could not prepare the start-up profile: {other}")),
        });
    }
    (env.sleep)(2.0);
    // what a running browser leaves: Windows' lockfile; Linux's Singleton links, which point nowhere once it is
    // closed and would stop copytree
    for name in LEFT_BY_A_BROWSER {
        let _ = fs::remove_file(path.join(name));
    }
    Ok(path)
}

/// A new profile folder in `work` with the setting under test's preferences in it (profiles `names`), written
/// before any start is timed; the copies of a template carry them.
fn new_profile(prefix: &str, work: &Path, names: &[&str]) -> Result<PathBuf> {
    let profile = files::mkdtemp(prefix, work)?;
    if let Some(setting) = SETTING.get() {
        for name in names {
            if let Err(e) = setting.write_prefs(&profile, name) {
                files::rmtree(&profile);
                return Err(e);
            }
        }
    }
    Ok(profile)
}

/// A fresh copy of `template` in `work`, under a name of its own.
fn copy_of(template: &Path, work: &Path, prefix: &str) -> Result<PathBuf> {
    let profile = files::mkdtemp(prefix, work)?;
    fs::remove_dir_all(&profile)?;
    files::copytree(template, &profile)?;
    Ok(profile)
}

/// The time until the local page answers, each start on its own copy of [`startup_template`].
pub fn run_startup(browser: &Path, work: &Path, runs: i64, timeout: f64) -> Result<Vec<f64>> {
    run_startup_with(&Env::default(), browser, work, runs, timeout)
}

pub fn run_startup_with(env: &Env, browser: &Path, work: &Path, runs: i64, timeout: f64) -> Result<Vec<f64>> {
    let template = (env.startup_template)(env, browser, work, timeout)?;
    let mut values = Vec::new();
    let result = (|| -> Result<()> {
        for _ in 0..runs.max(0) {
            let profile = copy_of(&template, work, "bench-")?;
            let server = (env.ping_server)()?;
            let start = py::perf_counter();
            let mut proc = (env.launch)(browser, &profile, &[server.url("page")], false)?;
            let measured = if !server.wait(timeout) {
                Err(Error::Bench(format!(
                    "the page did not load within {} s",
                    py::num(timeout)
                )))
            } else {
                Ok((server.first_ping().unwrap_or(start) - start) * 1000.0)
            };
            (env.stop)(&mut proc, &profile);
            values.push(measured?);
        }
        Ok(())
    })();
    files::rmtree(&template);
    result.map(|_| values)
}

/// Closes the browser through DevTools, as a person closes it.
pub fn close_by_devtools(port: u16) -> Result<()> {
    let version = http::get_json(&format!("http://127.0.0.1:{port}/json/version"), 10.0)?;
    let mut ws = WebSocket::of_target(&version, 30.0)?;
    let result = match ws.call("Browser.close", Value::Null) {
        Err(e) if e.is_os() => Ok(()),
        other => other.map(|_| ()),
    };
    ws.close();
    result
}

/// `_port_file()`: the DevTools port the browser wrote into `user_data`, waited for up to `limit` seconds.
pub fn port_file(user_data: &Path, limit: f64) -> Result<u16> {
    let end = py::perf_counter() + limit;
    let path = user_data.join("DevToolsActivePort");
    while py::perf_counter() < end {
        if let Ok(text) = files::read_text(&path) {
            if let Some(port) = py::splitlines(&text).first().and_then(|line| py::int(line)) {
                if let Ok(port) = u16::try_from(port) {
                    return Ok(port);
                }
            }
        }
        py::sleep(0.01);
    }
    Err(Error::Bench("DevTools did not start".into()))
}

fn profile_command(browser: &Path, root: &Path, name: &str) -> Vec<String> {
    with_browser_args(vec![
        browser.display().to_string(),
        "--headless=new".into(),
        format!("--user-data-dir={}", root.display()),
        "--no-first-run".into(),
        "--no-default-browser-check".into(),
        NO_PROXY.into(),
        format!("--profile-directory={name}"),
        "--remote-debugging-address=127.0.0.1".into(),
        "--remote-debugging-port=0".into(),
        "about:blank".into(),
    ])
}

/// A folder of profiles with the four of [`PROFILES`], each made by a start of its own.
pub fn profiles_template_with(env: &Env, browser: &Path, work: &Path) -> Result<PathBuf> {
    let root = new_profile("profiles-", work, &PROFILES)?;
    for name in PROFILES {
        let _ = fs::remove_file(root.join("DevToolsActivePort"));
        let mut proc = spawn(&profile_command(browser, &root, name), false)?;
        let made = (|| -> Result<()> {
            let port = (env.port_file)(&root, 60.0)?;
            (env.sleep)(2.0);
            (env.close_by_devtools)(port)?;
            proc.wait_timeout(30.0)?;
            Ok(())
        })();
        if let Err(e) = made {
            if matches!(e, Error::Bench(_) | Error::Expired(_)) || e.is_os() {
                (env.stop)(&mut proc, &files::mkdtemp("stopped-", work)?);
            }
            return Err(e);
        }
    }
    let _ = fs::remove_file(root.join("DevToolsActivePort"));
    Ok(root)
}

/// Whether the targets DevTools lists hold the loaded profile picker.
pub fn picker_ready(listing: &Value) -> Result<bool> {
    // `any(str(t.get("url", "")).startswith(...) for t in listing)`: Python's iteration and get, up to the first
    for t in py::iter_of(listing)? {
        let url = py::get_of(&t, "url")?.map(py::str).unwrap_or_default();
        if url.starts_with("chrome://profile-picker") {
            return Ok(true);
        }
    }
    Ok(false)
}

fn picker_command(browser: &Path, profile: &Path) -> Vec<String> {
    with_browser_args(vec![
        browser.display().to_string(),
        "--headless=new".into(),
        format!("--user-data-dir={}", profile.display()),
        "--no-first-run".into(),
        "--no-default-browser-check".into(),
        NO_PROXY.into(),
        "--remote-debugging-address=127.0.0.1".into(),
        "--remote-debugging-port=0".into(),
    ])
}

/// Polls the browser's target list until `ready` says yes: the time since `start` in ms.
fn time_until(
    env: &Env,
    port: u16,
    start: f64,
    timeout: f64,
    ready: fn(&Value) -> Result<bool>,
    late: &str,
) -> Result<f64> {
    let end = start + timeout;
    loop {
        match http::get(&format!("http://127.0.0.1:{port}/json/list"), 2.0) {
            Ok(body) => {
                if ready(&py::loads_bytes(&body)?)? {
                    return Ok((py::perf_counter() - start) * 1000.0);
                }
            }
            Err(e) if e.is_os() => {}
            Err(e) => return Err(e),
        }
        if py::perf_counter() > end {
            return Err(Error::Bench(format!("{late} within {} s", py::num(timeout))));
        }
        (env.sleep)(0.01);
    }
}

/// Start-up with 4 profiles: the time until the profile picker, which such a start shows, has loaded.
pub fn run_startup_profiles(browser: &Path, work: &Path, runs: i64, timeout: f64) -> Result<Vec<f64>> {
    run_startup_profiles_with(&Env::default(), browser, work, runs, timeout)
}

pub fn run_startup_profiles_with(env: &Env, browser: &Path, work: &Path, runs: i64, timeout: f64) -> Result<Vec<f64>> {
    let template = profiles_template_with(env, browser, work)?;
    let mut values = Vec::new();
    let result = (|| -> Result<()> {
        for _ in 0..runs.max(0) {
            let profile = copy_of(&template, work, "bench-")?;
            let start = py::perf_counter();
            let mut proc = spawn(&picker_command(browser, &profile), false)?;
            let measured = (env.port_file)(&profile, timeout).and_then(|port| {
                time_until(
                    env,
                    port,
                    start,
                    timeout,
                    picker_ready,
                    "the profile picker did not load",
                )
            });
            (env.stop)(&mut proc, &profile);
            values.push(measured?);
        }
        Ok(())
    })();
    files::rmtree(&template);
    result.map(|_| values)
}

fn settings_command(browser: &Path, template: &Path, name: &str) -> Vec<String> {
    with_browser_args(vec![
        browser.display().to_string(),
        "--headless=new".into(),
        format!("--user-data-dir={}", template.display()),
        "--no-first-run".into(),
        "--no-default-browser-check".into(),
        NO_PROXY.into(),
        format!("--profile-directory={name}"),
        "--remote-debugging-address=127.0.0.1".into(),
        "--remote-debugging-port=0".into(),
        "about:blank".into(),
    ])
}

/// Each profile of `template` set, through its own Settings page, to open a page at start (Chromium does not
/// open a further profile's window that would only show a New Tab page, and it protects this setting against a
/// changed file).
pub fn open_page_at_start_with(env: &Env, browser: &Path, template: &Path) -> Result<()> {
    for name in PROFILES {
        let _ = fs::remove_file(template.join("DevToolsActivePort"));
        let mut proc = spawn(&settings_command(browser, template, name), false)?;
        let set = (|| -> Result<()> {
            let port = (env.port_file)(template, 60.0)?;
            (env.sleep)(2.0);
            let page = http::put_json(&format!("http://127.0.0.1:{port}/json/new?chrome://settings/"), 10.0)?;
            (env.sleep)(3.0);
            let mut ws = WebSocket::of_target(&page, 30.0)?;
            let called = (|| -> Result<()> {
                for (pref, value) in [
                    ("session.restore_on_startup", json!(4)),
                    ("session.startup_urls", json!(["about:blank"])),
                ] {
                    let expression = format!(
                        "new Promise((ok) => chrome.settingsPrivate.setPref({}, {}, '', () => ok(1)))",
                        py::dumps(&json!(pref)),
                        py::dumps(&value)
                    );
                    ws.call(
                        "Runtime.evaluate",
                        json!({"awaitPromise": true, "expression": expression}),
                    )?;
                }
                Ok(())
            })();
            ws.close();
            called?;
            (env.sleep)(1.0);
            (env.close_by_devtools)(port)?;
            proc.wait_timeout(30.0)?;
            Ok(())
        })();
        if let Err(e) = set {
            if !(e.is_os() || matches!(e, Error::Bench(_) | Error::Key(_) | Error::Value(_) | Error::Expired(_))) {
                return Err(e);
            }
            let parent = template.parent().unwrap_or(template);
            (env.stop)(&mut proc, &files::mkdtemp("stopped-", parent)?);
            return Err(Error::Bench(format!(
                "could not set {name} to open a page at start: {e}"
            )));
        }
    }
    let _ = fs::remove_file(template.join("DevToolsActivePort"));
    Ok(())
}

/// The four profiles of `template` set to open together, as after an exit with four windows open: no profile
/// picker at start, and the four named as the last ones open (Local State).
pub fn windows_template(template: &Path) -> Result<()> {
    let path = template.join("Local State");
    let mut state = py::loads(&files::read_text(&path)?)?;
    // `profile = state.setdefault("profile", {})`, then `profile[...] = ...`: Python's errors for another shape
    let kind = state.type_name();
    let root = state
        .as_object_mut()
        .ok_or_else(|| Error::Attribute(format!("'{kind}' object has no attribute 'setdefault'")))?;
    let profile = root.entry("profile").or_insert_with(|| Value::Map(Map::new()));
    let kind = profile.type_name();
    let profile = profile.as_object_mut().ok_or_else(|| {
        Error::Type(if kind == "list" {
            "list indices must be integers or slices, not str".to_string()
        } else {
            format!("'{kind}' object does not support item assignment")
        })
    })?;
    profile.insert("show_picker_on_startup".into(), json!(false));
    profile.insert("last_active_profiles".into(), json!(PROFILES));
    files::write_text(&path, &py::dumps(&state))?;
    Ok(())
}

/// Whether the targets DevTools lists hold a page of each of the four profiles' windows (the browser has one
/// DevTools endpoint for all its profiles).
pub fn profile_windows_ready(listing: &Value) -> Result<bool> {
    // `sum(1 for t in listing if t.get("type") == "page")`: every target read with Python's get
    let mut pages = 0;
    for t in py::iter_of(listing)? {
        if py::eq_of(py::get_of(&t, "type")?, &json!("page")) {
            pages += 1;
        }
    }
    Ok(pages >= PROFILES.len())
}

fn windows_command(browser: &Path, profile: &Path) -> Vec<String> {
    with_browser_args(vec![
        browser.display().to_string(),
        format!("--user-data-dir={}", profile.display()),
        "--no-first-run".into(),
        "--no-default-browser-check".into(),
        NO_PROXY.into(),
        "--start-minimized".into(),
        "--disable-background-networking".into(),
        "--disable-component-update".into(),
        "--remote-debugging-address=127.0.0.1".into(),
        "--remote-debugging-port=0".into(),
    ])
}

/// Start-up with 4 profiles that open their windows at once (no picker): the time until the four windows' pages
/// are there. A headless browser opens one profile only, so this start has real windows; they open minimized,
/// out of a person's way.
pub fn run_startup_profile_windows(browser: &Path, work: &Path, runs: i64, timeout: f64) -> Result<Vec<f64>> {
    run_startup_profile_windows_with(&Env::default(), browser, work, runs, timeout)
}

pub fn run_startup_profile_windows_with(
    env: &Env,
    browser: &Path,
    work: &Path,
    runs: i64,
    timeout: f64,
) -> Result<Vec<f64>> {
    let template = profiles_template_with(env, browser, work)?;
    open_page_at_start_with(env, browser, &template)?;
    windows_template(&template)?;
    let mut values = Vec::new();
    let result = (|| -> Result<()> {
        for _ in 0..runs.max(0) {
            let profile = copy_of(&template, work, "bench-")?;
            let start = py::perf_counter();
            let mut proc = spawn(&windows_command(browser, &profile), false)?;
            let measured = (env.port_file)(&profile, timeout).and_then(|port| {
                time_until(
                    env,
                    port,
                    start,
                    timeout,
                    profile_windows_ready,
                    "the four profiles' windows did not open",
                )
            });
            (env.stop)(&mut proc, &profile);
            values.push(measured?);
        }
        Ok(())
    })();
    files::rmtree(&template);
    result.map(|_| values)
}

/// `_open_tabs()`: more tabs opened through the test profile's DevTools endpoint (127.0.0.1, random port): the
/// headless browser does not open several command-line URLs.
pub fn open_tabs(profile: &Path, urls: &[String], timeout: f64) -> Result<()> {
    let port_file = profile.join("DevToolsActivePort");
    let deadline = py::monotonic() + timeout;
    let mut port: i64 = 0;
    while port == 0 {
        // the browser may still be writing the file: on Windows it cannot be read until then, or it is empty
        port = match files::read_text(&port_file) {
            Ok(text) => match py::splitlines(&text).first() {
                Some(first) if !py::strip(first).is_empty() && py::strip(first).bytes().all(|b| b.is_ascii_digit()) => {
                    py::int(first).unwrap_or(0)
                }
                _ => 0,
            },
            Err(e) if e.kind() == std::io::ErrorKind::InvalidData => {
                return Err(Error::Value(format!("'utf-8' codec can't decode the port file: {e}")))
            }
            Err(_) => 0,
        };
        if port == 0 {
            if py::monotonic() > deadline {
                return Err(Error::Bench("the browser did not open its DevTools port".into()));
            }
            py::sleep(0.2);
        }
    }
    for url in urls {
        http::open("PUT", &format!("http://127.0.0.1:{port}/json/new?{url}"), 10.0)?;
    }
    Ok(())
}

/// How long the page of the command line gets for its first `/ping`, in seconds; it takes well under one.
const FIRST_PAGE_S: f64 = 10.0;

/// Waits for the page the browser was started with, before more tabs are opened. Chrome 160 (Chrome for Testing
/// 160.0.8195.19) never starts that navigation headless in a new profile, however long one waits; its tab is then
/// closed and the page opened through DevTools, as the other tabs are.
fn first_page(env: &Env, server: &dyn Pages, profile: &Path, url: &str) -> Result<()> {
    if server.wait(FIRST_PAGE_S) {
        return Ok(());
    }
    let devtools = format!("http://127.0.0.1:{}/json", (env.port_file)(profile, 30.0)?);
    let listing = py::loads_bytes(&http::get(&format!("{devtools}/list"), 10.0)?)?;
    // the new tab first: a browser whose last tab closes ends
    http::open("PUT", &format!("{devtools}/new?{url}"), 10.0)?;
    for tab in listing.as_array().into_iter().flatten() {
        if tab["type"] == "page" {
            if let Some(id) = tab["id"].as_str() {
                http::get(&format!("{devtools}/close/{id}"), 10.0)?;
            }
        }
    }
    Ok(())
}

/// Private memory of the browser's whole tree (MB) after `settle` seconds with `tabs` tabs, one value a run; when
/// `sites` is true tab `i` is a page of `site-<i>.test`, a site of its own.
pub fn run_memory(browser: &Path, work: &Path, runs: i64, tabs: i64, settle: f64, sites: bool) -> Result<Vec<f64>> {
    run_memory_with(&Env::default(), browser, work, runs, tabs, settle, sites)
}

pub fn run_memory_with(
    env: &Env,
    browser: &Path,
    work: &Path,
    runs: i64,
    tabs: i64,
    settle: f64,
    sites: bool,
) -> Result<Vec<f64>> {
    let mut values = Vec::new();
    for _ in 0..runs.max(0) {
        let profile = new_profile("bench-", work, &["Default"])?;
        let server = (env.ping_server)()?;
        let urls = tab_urls(&*server, tabs, sites)?;
        let mut proc = (env.launch)(browser, &profile, &urls[..1], tabs > 1)?;
        let measured = (|| -> Result<f64> {
            if tabs > 1 {
                first_page(env, &*server, &profile, &urls[0])?;
                open_tabs(&profile, &urls[1..], 30.0)?;
            }
            (env.sleep)(settle);
            let loaded = server.loaded();
            if (loaded as i64) < tabs {
                return Err(Error::Bench(format!(
                    "only {loaded} of the {tabs} tabs loaded their page"
                )));
            }
            Ok(total(&processes()?, proc.pid() as u64, "ws")? / (1u64 << 20) as f64)
        })();
        (env.stop)(&mut proc, &profile);
        values.push(measured?);
    }
    Ok(values)
}

/// The CPU the idle browser's whole tree takes, in % of the whole processor, over `seconds`, one value a run.
pub fn run_idle_cpu(browser: &Path, work: &Path, runs: i64, seconds: f64, settle: f64) -> Result<Vec<f64>> {
    run_idle_cpu_with(&Env::default(), browser, work, runs, seconds, settle)
}

pub fn run_idle_cpu_with(
    env: &Env,
    browser: &Path,
    work: &Path,
    runs: i64,
    seconds: f64,
    settle: f64,
) -> Result<Vec<f64>> {
    let (mut values, cpus) = (Vec::new(), py::cpu_count() as f64);
    for _ in 0..runs.max(0) {
        let profile = new_profile("bench-", work, &["Default"])?;
        let server = (env.ping_server)()?;
        let mut proc = (env.launch)(browser, &profile, &[server.url("page")], false)?;
        let measured = (|| -> Result<f64> {
            (env.sleep)(settle);
            let before = total(&processes()?, proc.pid() as u64, "cpu")?;
            (env.sleep)(seconds);
            let after = total(&processes()?, proc.pid() as u64, "cpu")?;
            Ok((after - before) / seconds / cpus * 100.0)
        })();
        (env.stop)(&mut proc, &profile);
        values.push(measured?);
    }
    Ok(values)
}

/// The CPU the browser's whole tree takes, in % of the whole processor, over `seconds`, one value a run, with
/// `tabs` tabs in the background whose pages run a timer and an animation and one still page in front. A run
/// fails when a busy tab is not in the background.
pub fn run_busy_tabs_with(
    env: &Env,
    browser: &Path,
    work: &Path,
    runs: i64,
    tabs: i64,
    seconds: f64,
    settle: f64,
) -> Result<Vec<f64>> {
    let (mut values, cpus) = (Vec::new(), py::cpu_count() as f64);
    for _ in 0..runs.max(0) {
        let profile = new_profile("bench-", work, &["Default"])?;
        let server = (env.ping_server)()?;
        let mut urls = Vec::new();
        for i in 0..tabs.max(1) {
            urls.push(server.url(&format!("busy?{i}")));
        }
        urls.push(server.url("page"));
        let mut proc = (env.launch)(browser, &profile, &urls[..1], true)?;
        let measured = (|| -> Result<f64> {
            first_page(env, &*server, &profile, &urls[0])?;
            open_tabs(&profile, &urls[1..], 30.0)?;
            (env.sleep)(settle);
            let loaded = server.loaded() as i64;
            if loaded < tabs + 1 {
                let busy = (loaded - 1).max(0);
                return Err(Error::Bench(format!(
                    "only {busy} of the {tabs} busy tabs are in the background"
                )));
            }
            let before = total(&processes()?, proc.pid() as u64, "cpu")?;
            (env.sleep)(seconds);
            let after = total(&processes()?, proc.pid() as u64, "cpu")?;
            Ok((after - before) / seconds / cpus * 100.0)
        })();
        (env.stop)(&mut proc, &profile);
        values.push(measured?);
    }
    Ok(values)
}

/// The build version of a browser folder (Chrome-bin): the one folder beside the program named like
/// 158.0.8127.3010; empty when there is more than one. With none beside it, the program's own file version
/// (Windows), else the version folder the program itself is in (Linux: a portable copy and a per-user install).
pub fn build_of(browser: &Path) -> String {
    static VERSION: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new();
    let version = VERSION.get_or_init(|| regex::Regex::new(r"^\d+\.\d+\.\d+\.\d+$").expect("a valid pattern"));
    let parent = match browser.parent() {
        Some(p) if !p.as_os_str().is_empty() => p.to_path_buf(),
        _ => PathBuf::from("."),
    };
    let mut found = Vec::new();
    if parent.is_dir() {
        if let Ok(entries) = std::fs::read_dir(&parent) {
            for entry in entries.flatten() {
                let name = entry.file_name().to_string_lossy().into_owned();
                if entry.path().is_dir() && version.is_match(&name) {
                    found.push(name);
                }
            }
        }
    }
    if found.len() == 1 {
        return found.remove(0);
    }
    // a build's out folder has no version folder: on Windows the program names its own build in its file version
    if !found.is_empty() {
        return String::new();
    }
    let own = file_version(browser);
    if !own.is_empty() {
        return own;
    }
    // the file that runs, not a link to it, and a full path: `./thoron` has no folder name of its own
    let program = std::fs::canonicalize(browser).unwrap_or_else(|_| browser.to_path_buf());
    program
        .parent()
        .and_then(Path::file_name)
        .map(|name| name.to_string_lossy().into_owned())
        .filter(|name| version.is_match(name))
        .unwrap_or_default()
}

/// The file version of a Windows program (158.0.8127.3010); empty elsewhere or when it has none.
#[cfg(windows)]
pub fn file_version(program: &Path) -> String {
    use std::ffi::c_void;
    use std::os::windows::ffi::OsStrExt;
    #[link(name = "version")]
    extern "system" {
        fn GetFileVersionInfoSizeW(name: *const u16, handle: *mut u32) -> u32;
        fn GetFileVersionInfoW(name: *const u16, handle: u32, size: u32, data: *mut c_void) -> i32;
        fn VerQueryValueW(block: *const c_void, sub: *const u16, buffer: *mut *mut c_void, length: *mut u32) -> i32;
    }
    if !program.is_file() {
        return String::new();
    }
    let name: Vec<u16> = program.as_os_str().encode_wide().chain([0]).collect();
    // SAFETY: a NUL-terminated name; the handle argument may be null.
    let size = unsafe { GetFileVersionInfoSizeW(name.as_ptr(), std::ptr::null_mut()) };
    if size == 0 {
        return String::new();
    }
    // u64s: the block holds the structures VerQueryValueW points into, which need that alignment
    let mut data = vec![0u64; (size as usize).div_ceil(8)];
    // SAFETY: `data` holds at least `size` bytes and lives through the call.
    if unsafe { GetFileVersionInfoW(name.as_ptr(), 0, size, data.as_mut_ptr().cast()) } == 0 {
        return String::new();
    }
    let root: Vec<u16> = "\\".encode_utf16().chain([0]).collect();
    let mut fixed: *mut c_void = std::ptr::null_mut();
    let mut length: u32 = 0;
    // SAFETY: `data` is the block read above and lives on; the call points `fixed` into it.
    let found = unsafe { VerQueryValueW(data.as_ptr().cast(), root.as_ptr(), &mut fixed, &mut length) };
    if found == 0 || length < 52 || fixed.is_null() {
        return String::new();
    }
    // VS_FIXEDFILEINFO: signature, struct version, file version MS, LS
    // SAFETY: `fixed` points to at least 52 bytes inside `data`, aligned for u32.
    let (ms, ls) = unsafe {
        let words = fixed.cast::<u32>();
        (words.add(2).read(), words.add(3).read())
    };
    format!("{}.{}.{}.{}", ms >> 16, ms & 0xFFFF, ls >> 16, ls & 0xFFFF)
}

/// The file version of a Windows program: empty on this system.
#[cfg(not(windows))]
pub fn file_version(_program: &Path) -> String {
    String::new()
}

/// The command line of `thoron-qa bench`.
pub struct Options {
    pub browser: PathBuf,
    pub work: PathBuf,
    pub runs: i64,
    pub startup_runs: i64,
    pub warmup: i64,
    pub profiles: bool,
    pub profile_windows: bool,
    pub series: i64,
    /// Only the memory with this many tabs (`--tabs`): memory_<n>_tabs_mb.
    pub tabs: Option<i64>,
    /// Only the CPU with this many tabs in the background running timers and animations (`--busy-tabs`):
    /// idle_cpu_<n>_busy_tabs_pct.
    pub busy_tabs: Option<i64>,
    /// With `--tabs`, each tab a page of its own site (`--different-sites`): memory_<n>_tabs_<n>_sites_mb.
    pub different_sites: bool,
    pub label: String,
    pub out: PathBuf,
    pub md: Option<PathBuf>,
}

fn complain(err: &mut dyn Write, e: &Error) -> u8 {
    match e {
        Error::Bench(text) => {
            let _ = writeln!(err, "bench: {text}");
        }
        other => {
            let _ = writeln!(err, "{}: {other}", other.kind());
        }
    }
    1
}

/// `main()`: the measures, the JSON report (and the Markdown one), the table printed. The exit code.
pub fn main(env: &Env, a: &Options, out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    if let Err(e) = fs::create_dir_all(&a.work) {
        return complain(err, &e.into());
    }
    let browser_name = if a.label.is_empty() {
        a.browser
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default()
    } else {
        a.label.clone()
    };
    let mut results = Map::new();
    results.insert("browser".into(), json!(browser_name));
    // the build that was measured, read from the browser itself and never from the label: the release gate takes
    // a result only for the build it names
    let build = build_of(&a.browser);
    // the binary that was measured (ROADMAP Q.16): a build made again under the same number is another one
    let binary = crate::binary::binary_sha256(&a.browser, Some(&build));
    results.insert("version".into(), json!(build));
    results.insert(crate::binary::FIELD.into(), json!(binary));
    results.insert("warmup".into(), json!(a.warmup));
    // a run with a setting under test says so, and the release gate refuses it (perf_gate::unlike)
    if let Some(setting) = SETTING.get().and_then(Setting::record) {
        results.insert("setting".into(), setting);
    }
    if a.profile_windows {
        let measured = (env.run_startup_profile_windows)(env, &a.browser, &a.work, a.runs + a.warmup)
            .and_then(|values| summarise(&without_warmup(&values, a.warmup), 0.0));
        let summary = match measured {
            Ok(summary) => summary,
            Err(e) => return complain(err, &e),
        };
        results.insert("startup_4_profile_windows_ms".into(), Value::Map(summary.clone()));
        if let Err(e) = write_report(&a.out, &results) {
            return complain(err, &e);
        }
        let _ = writeln!(out, "{}", py::dumps(&Value::Map(summary)));
        return 0;
    }
    let many = a.tabs.map(|n| {
        if a.different_sites {
            format!("memory_{n}_tabs_{n}_sites_mb")
        } else {
            format!("memory_{n}_tabs_mb")
        }
    });
    let busy = a.busy_tabs.map(|n| format!("idle_cpu_{n}_busy_tabs_pct"));
    let mut keys = match (&busy, &many) {
        (Some(key), _) => vec![key.as_str()],
        (None, Some(key)) => vec![key.as_str()],
        (None, None) => vec!["startup_ms", "memory_1_tab_mb", "memory_20_tabs_mb", "idle_cpu_pct"],
    };
    if a.profiles && many.is_none() && busy.is_none() {
        keys.push("startup_4_profiles_ms");
    }
    let measure = |key: &str| -> Result<Vec<f64>> {
        match key {
            "startup_ms" => (env.run_startup)(env, &a.browser, &a.work, a.startup_runs + a.warmup),
            "memory_1_tab_mb" => (env.run_memory)(env, &a.browser, &a.work, a.runs + a.warmup, 1),
            "memory_20_tabs_mb" => (env.run_memory)(env, &a.browser, &a.work, a.runs + a.warmup, 20),
            key if many.as_deref() == Some(key) => {
                if a.different_sites {
                    (env.run_memory_sites)(env, &a.browser, &a.work, a.runs + a.warmup, a.tabs.unwrap_or(20))
                } else {
                    (env.run_memory)(env, &a.browser, &a.work, a.runs + a.warmup, a.tabs.unwrap_or(20))
                }
            }
            key if busy.as_deref() == Some(key) => {
                (env.run_busy_tabs)(env, &a.browser, &a.work, a.runs + a.warmup, a.busy_tabs.unwrap_or(20))
            }
            "idle_cpu_pct" => (env.run_idle_cpu)(env, &a.browser, &a.work, a.runs + a.warmup),
            _ => (env.run_startup_profiles)(env, &a.browser, &a.work, a.runs + a.warmup),
        }
    };
    let measured = (|| -> Result<()> {
        let mut runs: Vec<Vec<Vec<f64>>> = vec![Vec::new(); keys.len()];
        for _ in 0..a.series.max(1) {
            // one whole series after the other
            for (i, key) in keys.iter().enumerate() {
                runs[i].push(without_warmup(&measure(key)?, a.warmup));
            }
        }
        for (key, series) in keys.iter().zip(&runs) {
            let floor = repeatable_floor(key);
            let summary = if a.series > 1 {
                summarise_series(series, floor)?
            } else {
                summarise(&series[0], floor)?
            };
            results.insert(key.to_string().into(), Value::Map(summary));
        }
        Ok(())
    })();
    if let Err(e) = measured {
        return complain(err, &e);
    }
    if let Err(e) = write_report(&a.out, &results) {
        return complain(err, &e);
    }
    if let Some(md) = &a.md {
        if let Err(e) = files::write_text_newline(md, &to_markdown(&results), "\n") {
            return complain(err, &e.into());
        }
    }
    let _ = writeln!(out, "{}", to_markdown(&results));
    0
}

fn write_report(path: &Path, results: &Map) -> Result<()> {
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        fs::create_dir_all(parent)?;
    }
    files::write_text(path, &(py::dumps_indent(&Value::Map(results.clone()), 2) + "\n"))?;
    Ok(())
}
