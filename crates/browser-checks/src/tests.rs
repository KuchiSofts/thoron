// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The tests of `thoron-browser-checks smoke` and `mv2-check`: the Python tools' tests, under the same names, and
//! the ones for what the Rust port does itself: Python's JSON, repr, int(), sum() and html.unescape, argparse's
//! wrapping, pathlib's spelling, and the local server answering as Python's http.server did.

#[path = "../tests/support/http.rs"]
mod http_client;

use crate::system;
use crate::value::{index, int_value, str_text, Int, Text, Value};
use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};

/// A folder for one test, removed afterwards (`tempfile.mkdtemp(prefix="thoron-test-")`).
struct Temp(PathBuf);

impl Temp {
    fn new() -> Temp {
        Temp(system::mkdtemp("thoron-test-", &std::env::temp_dir()).unwrap())
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        system::rmtree(&self.0);
    }
}

/// A stand-in browser: `cargo test` builds examples/<name>.rs into target/<profile>/examples, a few folders above
/// the test program.
fn fake(name: &str) -> PathBuf {
    let exe = std::env::current_exe().unwrap();
    let file = format!("{name}{}", std::env::consts::EXE_SUFFIX);
    exe.ancestors()
        .map(|dir| dir.join("examples").join(&file))
        .find(|path| path.is_file())
        .unwrap_or_else(|| panic!("examples/{file} is missing: `cargo test` builds examples/{name}.rs"))
}

fn dict(pairs: Vec<(&str, Value)>) -> Value {
    let mut out = Value::Map(Default::default());
    for (key, value) in pairs {
        out.set(key, value);
    }
    out
}

/// `f` on a thread with a large stack, for values nested thousands deep.
fn deep<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
    std::thread::Builder::new()
        .stack_size(256 << 20)
        .spawn(f)
        .unwrap()
        .join()
        .unwrap()
}

mod smoke_tests {
    use super::*;
    use crate::smoke::{self, Hooks, Proc, ProcInfo, SmokeResult};
    use crate::value::{loads, MOST_DEPTH};
    use crate::Uncaught;
    use std::collections::HashMap;

    fn p(pid: i64, ppid: i64, cmd: &str) -> Proc {
        Proc {
            pid,
            ppid,
            cmd: cmd.into(),
        }
    }

    // SandboxReportTests

    fn report(children: Vec<Proc>, levels: &[(i64, u32)]) -> Vec<String> {
        let mut procs = vec![p(1, 0, "thoron.exe --headless=new")];
        procs.extend(children);
        let levels: HashMap<i64, u32> = levels.iter().copied().collect();
        smoke::sandbox_report(1, &|| Ok(procs.clone()), &|pid| levels.get(&pid).copied()).unwrap()
    }

    #[test]
    fn test_low_or_untrusted_renderers_pass() {
        let kids = vec![
            p(2, 1, "thoron.exe --type=renderer"),
            p(3, 1, "thoron.exe --type=gpu-process"),
            p(4, 2, "thoron.exe --type=renderer"),
        ];
        assert_eq!(
            report(kids, &[(2, 0x0000), (4, 0x1000), (3, 0x2000)]),
            Vec::<String>::new()
        );
    }

    #[test]
    fn test_medium_integrity_renderer_fails() {
        let kids = vec![p(2, 1, "thoron.exe --type=renderer")];
        let problems = report(kids, &[(2, 0x2000)]);
        assert_eq!(problems.len(), 1);
        assert!(problems[0].contains("Medium"), "{problems:?}");
    }

    #[test]
    fn test_no_sandbox_switch_in_any_child_fails() {
        let kids = vec![
            p(2, 1, "thoron.exe --type=renderer"),
            p(3, 1, "thoron.exe --type=utility --no-sandbox"),
        ];
        assert!(report(kids, &[(2, 0)]).iter().any(|p| p.contains("--no-sandbox")));
    }

    #[test]
    fn test_unknown_level_or_no_renderer_fails() {
        assert!(!report(vec![], &[]).is_empty());
        let kids = vec![p(2, 1, "thoron.exe --type=renderer")];
        assert!(!report(kids, &[]).is_empty());
    }

    #[test]
    fn test_processes_of_other_programs_are_ignored() {
        let kids = vec![
            p(2, 1, "thoron.exe --type=renderer"),
            p(9, 77, "other.exe --type=renderer --no-sandbox"),
        ];
        assert_eq!(report(kids, &[(2, 0)]), Vec::<String>::new());
    }

    #[cfg(windows)]
    #[test]
    fn test_integrity_of_this_process_is_medium_or_high() {
        let level = smoke::integrity_rid(i64::from(std::process::id()));
        assert!(matches!(level, Some(0x2000 | 0x3000)), "{level:?}");
    }

    // LinuxSandboxReportTests

    fn info(seccomp: i64, pidns: &str) -> ProcInfo {
        ProcInfo {
            seccomp: Int::from(seccomp),
            pidns: pidns.into(),
        }
    }

    fn linux_report(children: Vec<Proc>, info: Vec<(i64, ProcInfo)>) -> Vec<String> {
        let mut procs = vec![p(1, 0, "thoron --headless=new")];
        procs.extend(children);
        let info: HashMap<i64, ProcInfo> = info.into_iter().collect();
        smoke::linux_sandbox_report(1, &|| Ok(procs.clone()), &|pid| info.get(&pid).cloned()).unwrap()
    }

    #[test]
    fn test_seccomp_and_own_pid_namespace_pass() {
        let kids = vec![p(2, 1, "thoron --type=zygote"), p(3, 2, "thoron --type=renderer")];
        let info = vec![(1, info(0, "pid:[100]")), (3, info(2, "pid:[200]"))];
        assert_eq!(linux_report(kids, info), Vec::<String>::new());
    }

    #[test]
    fn test_renderer_without_seccomp_fails() {
        let kids = vec![p(3, 1, "thoron --type=renderer")];
        let info = vec![(1, info(0, "pid:[100]")), (3, info(0, "pid:[200]"))];
        assert!(linux_report(kids, info).iter().any(|p| p.contains("seccomp")));
    }

    #[test]
    fn test_renderer_in_the_browser_pid_namespace_fails() {
        let kids = vec![p(3, 1, "thoron --type=renderer")];
        let info = vec![(1, info(0, "pid:[100]")), (3, info(2, "pid:[100]"))];
        assert!(linux_report(kids, info).iter().any(|p| p.contains("namespace")));
    }

    #[test]
    fn test_no_sandbox_switch_or_no_renderer_fails() {
        assert!(!linux_report(vec![], vec![(1, info(0, "pid:[100]"))]).is_empty());
        let kids = vec![p(3, 1, "thoron --type=renderer --no-sandbox")];
        let info = vec![(1, info(0, "pid:[1]")), (3, info(2, "pid:[2]"))];
        assert!(linux_report(kids, info).iter().any(|p| p.contains("--no-sandbox")));
    }

    // SmokeTests

    struct SmokeTest {
        tmp: Temp,
        shim: PathBuf,
        log: PathBuf,
    }

    type Check<'a> = smoke::SandboxCheck<'a>;

    impl SmokeTest {
        fn new() -> SmokeTest {
            let tmp = Temp::new();
            let log = tmp.0.join("argv.jsonl");
            SmokeTest {
                shim: fake("fake_browser"),
                log,
                tmp,
            }
        }

        fn run_mode(&self, mode: &str) -> SmokeResult {
            self.run_mode_with(mode, &|_, _| Ok(Vec::new()))
        }

        fn run_mode_with(&self, mode: &str, sandbox_check: Check) -> SmokeResult {
            self.run(mode, sandbox_check, None)
        }

        /// As `run_mode`, from a window of the given integrity level.
        fn run_mode_at(&self, mode: &str, own_level: Option<u32>) -> SmokeResult {
            self.run(mode, &|_, _| Ok(Vec::new()), own_level)
        }

        fn run(&self, mode: &str, sandbox_check: Check, own_level: Option<u32>) -> SmokeResult {
            let env: Vec<(OsString, OsString)> = vec![
                ("FAKE_MODE".into(), mode.into()),
                ("FAKE_ARGV_LOG".into(), self.log.clone().into_os_string()),
            ];
            let hooks = Hooks {
                sandbox_check,
                env: &env,
                own_level,
            };
            smoke::run_smoke_with(&self.shim, &self.tmp.0.join("work"), &Int::from(60i64), None, &hooks).unwrap()
        }

        fn logged(&self) -> Vec<Value> {
            fs::read_to_string(&self.log)
                .unwrap()
                .lines()
                .map(|line| loads(line, MOST_DEPTH).unwrap())
                .collect()
        }
    }

    fn failures(result: &SmokeResult) -> Vec<String> {
        result.failures.iter().map(|f| f.to_string_lossy()).collect()
    }

    fn argv_has(entry: &Value, arg: &str) -> bool {
        matches!(index(entry, "argv"), Ok(Value::List(items)) if items.contains(&Value::str(arg)))
    }

    #[test]
    fn test_ok_build_passes() {
        let t = SmokeTest::new();
        let result = t.run_mode("ok");
        assert!(result.passed, "{:?}", failures(&result));
        assert_eq!(result.exit_code, Some(0));
    }

    #[test]
    fn test_crash_dump_fails() {
        let t = SmokeTest::new();
        let result = t.run_mode("crash");
        assert!(!result.passed);
        assert!(
            failures(&result).iter().any(|f| f.contains("crash")),
            "{:?}",
            failures(&result)
        );
    }

    #[test]
    fn test_nonzero_exit_fails() {
        let t = SmokeTest::new();
        assert!(!t.run_mode("exit1").passed);
    }

    /// A browser started from an administrator window starts itself again without those rights; the process
    /// started here ends well and prints nothing.
    #[test]
    fn test_an_administrator_window_is_named_when_the_browser_ends_without_a_result() {
        const MEDIUM: u32 = 0x2000;
        const HIGH: u32 = 0x3000;
        let t = SmokeTest::new();
        let lost = "no smoke result in browser output";
        let high = t.run_mode_at("gone", Some(HIGH));
        assert_eq!(high.exit_code, Some(0));
        let said = failures(&high);
        assert_eq!(said.len(), 2, "{said:?}");
        assert_eq!(said[0], lost);
        assert!(
            said[1].contains("runs as administrator") && said[1].contains("normal window"),
            "{said:?}"
        );
        // a normal window, and a level that could not be read: the plain failure alone
        for level in [Some(MEDIUM), None] {
            assert_eq!(failures(&t.run_mode_at("gone", level)), [lost], "{level:?}");
        }
        // a browser that failed by itself is not explained away
        let failed = failures(&t.run_mode_at("exit1", Some(HIGH)));
        assert!(!failed.iter().any(|f| f.contains("administrator")), "{failed:?}");
        // with User Account Control off nothing restarts, and a good run passes there
        assert!(t.run_mode_at("ok", Some(HIGH)).passed);
    }

    #[test]
    fn test_missing_capability_fails() {
        let t = SmokeTest::new();
        let result = t.run_mode("missing");
        assert!(!result.passed);
        assert!(
            failures(&result).iter().any(|f| f.contains("jxl")),
            "{:?}",
            failures(&result)
        );
    }

    #[test]
    fn test_webgl_without_a_gpu_passes_when_software_rendering_works() {
        // Chromium 159 no longer falls back to software WebGL by itself; the smoke test asks once more with it
        let t = SmokeTest::new();
        let result = t.run_mode("nogpu");
        assert!(result.passed, "{:?}", failures(&result));
        assert!(result.results.get("webgl_software_only").is_some_and(Value::truthy));
        assert!(t.logged().iter().any(|e| argv_has(e, smoke::SOFTWARE_WEBGL)));
    }

    #[test]
    fn test_webgl_that_fails_with_software_rendering_too_fails() {
        let t = SmokeTest::new();
        let result = t.run_mode("nowebgl");
        assert!(!result.passed);
        assert!(
            failures(&result).iter().any(|f| f.contains("webgl")),
            "{:?}",
            failures(&result)
        );
    }

    #[test]
    fn test_a_working_webgl_needs_no_second_run() {
        let t = SmokeTest::new();
        t.run_mode("ok");
        assert!(!t.logged().iter().any(|e| argv_has(e, smoke::SOFTWARE_WEBGL)));
    }

    #[test]
    fn test_page_that_never_ran_fails() {
        // the page script did not run (e.g. JavaScript broken): the result stays empty or is not an object
        let t = SmokeTest::new();
        for mode in ["empty", "null", "list"] {
            let result = t.run_mode(mode);
            assert!(!result.passed, "{mode}");
            assert!(!result.failures.is_empty(), "{mode}");
        }
    }

    #[test]
    fn test_sandbox_failure_fails_the_smoke_test() {
        let t = SmokeTest::new();
        let result = t.run_mode_with("ok", &|_, _| Ok(vec!["renderer 42 runs at Medium integrity".into()]));
        assert!(!result.passed);
        assert!(failures(&result).contains(&"renderer 42 runs at Medium integrity".to_string()));
    }

    #[test]
    fn test_never_passes_no_sandbox() {
        let t = SmokeTest::new();
        let result = t.run_mode("nosandbox");
        assert!(result.passed, "{:?}", failures(&result));
        assert!(!argv_has(&t.logged()[0], "--no-sandbox"));
    }

    #[test]
    fn test_fresh_profile_each_run() {
        let t = SmokeTest::new();
        t.run_mode("ok");
        t.run_mode("ok");
        let logged = t.logged();
        let [first, second] = logged.as_slice() else {
            panic!("two runs logged: {logged:?}");
        };
        assert_ne!(index(first, "profile").unwrap(), index(second, "profile").unwrap());
        assert_eq!(index(first, "profile_initial").unwrap(), &Value::List(Vec::new()));
        assert_eq!(index(second, "profile_initial").unwrap(), &Value::List(Vec::new()));
    }

    // the Rust port's own

    #[test]
    fn the_failures_and_the_report_read_as_python_wrote_them() {
        let t = SmokeTest::new();
        let result = t.run_mode("list");
        assert_eq!(
            failures(&result),
            [
                "smoke result is not an object: []",
                "smoke result is empty: the page script did not run"
            ]
        );
        let result = t.run_mode("missing");
        assert_eq!(failures(&result), ["capability jxl is None, expected True"]);
        let text = crate::value::dumps(&result.to_value()).unwrap();
        assert!(
            text.starts_with(
                "{\n  \"exit_code\": 0,\n  \"results\": {\n    \"js\": true,\n    \"webgl\": true,\n    \"h264\": true,\n    \
                 \"hevc\": true,\n    \"av1\": true,\n    \"ua\": \"Fake/1.0\"\n  },\n  \"crash_dumps\": [],\n  \
                 \"passed\": false,\n  \"failures\": [\n    \"capability jxl is None, expected True\"\n  ]\n}"
            ),
            "{text}"
        );
        let result = t.run_mode("crash");
        assert_eq!(result.crash_dumps, vec![Text::from("x.dmp")]);
        assert_eq!(failures(&result), ["crash dump(s) written: x.dmp"]);
    }

    #[test]
    fn the_page_is_written_as_python_wrote_it() {
        let t = SmokeTest::new();
        let sample = t.tmp.0.join("small.jxl");
        fs::write(&sample, b"\xff\x0a").unwrap();
        let env = vec![("FAKE_MODE".into(), OsString::from("ok"))];
        let hooks = Hooks {
            sandbox_check: &|_, _| Ok(Vec::new()),
            env: &env,
            own_level: None,
        };
        let work = t.tmp.0.join("work");
        smoke::run_smoke_with(&t.shim, &work, &Int::from(60i64), Some(&sample), &hooks).unwrap();
        let page = fs::read_to_string(work.join("smoke_page.html")).unwrap();
        assert!(page.contains("src=\"data:image/jxl;base64,/wo=\""), "{page}");
        let line_end = if cfg!(windows) { "\r\n" } else { "\n" };
        assert!(
            page.starts_with(&format!("<!doctype html>{line_end}<!-- Copyright")),
            "{page}"
        );
        assert_eq!(
            page.matches('\r').count(),
            if cfg!(windows) { page.matches('\n').count() } else { 0 }
        );
        // a sample that is not there: Python's open() error, before the browser starts
        let missing = t.tmp.0.join("nope.jxl");
        let error = smoke::run_smoke_with(&t.shim, &work, &Int::from(60i64), Some(&missing), &hooks).unwrap_err();
        let shown = Text::from_os(missing.as_os_str()).repr();
        assert_eq!(
            error,
            Uncaught(format!(
                "FileNotFoundError: [Errno 2] No such file or directory: {shown}"
            ))
        );
    }
}

mod mv2_tests {
    use super::*;
    use crate::mv2_check::{
        self as mc, browser_args, parse_result, run_both, verdict, window_mode, Mode, TestServer, AD_HOST, ATTEMPTS,
        LATE_ATTEMPTS, PAGE_HOST,
    };

    fn strings(args: Vec<OsString>) -> Vec<String> {
        args.into_iter().map(|a| a.to_string_lossy().into_owned()).collect()
    }

    fn args(port: u16, extension: Option<&str>, url: &str, mode: Mode) -> Vec<String> {
        strings(browser_args(
            Path::new("b.exe"),
            Path::new("prof"),
            port,
            extension.map(Path::new),
            url,
            mode,
        ))
    }

    fn has(args: &[String], arg: &str) -> bool {
        args.iter().any(|a| a == arg)
    }

    fn starting<'a>(args: &'a [String], start: &str) -> &'a str {
        args.iter().find(|a| a.starts_with(start)).unwrap()
    }

    // ArgsAndParsingTests

    #[test]
    fn test_browser_args_are_safe_and_complete() {
        let args = args(4321, Some("ext"), "http://127.0.0.1:4321/test.html", Mode::default());
        assert!(!has(&args, "--no-sandbox"));
        assert!(has(&args, "--headless=new"));
        // no default apps: the inherited default apps install uBlock Origin from the Web Store into every new profile,
        // which would turn the control run into a blocked run (found on the real M156 build)
        assert!(has(&args, "--disable-default-apps"));
        assert!(has(&args, "--user-data-dir=prof"));
        let rules = starting(&args, "--host-resolver-rules=");
        assert!(rules.contains(&format!("MAP {AD_HOST} 127.0.0.1:4321")));
        assert!(rules.contains("MAP * ~NOTFOUND")); // offline: no other host resolves
        assert!(rules.contains("EXCLUDE 127.0.0.1"));
        assert!(has(&args, "--disable-background-networking"));
        assert!(has(&args, "--disable-component-update"));
        assert!(has(&args, "--load-extension=ext"));
        assert_eq!(args.last().unwrap(), "http://127.0.0.1:4321/test.html");
        let no_extension = super::mv2_tests::args(1, None, "u", Mode::default());
        assert!(!no_extension.iter().any(|a| a.starts_with("--load-extension")));
    }

    #[test]
    fn test_the_page_has_a_host_name_and_the_built_in_blocker_is_off_unless_tested() {
        // element hiding is not applied on a bare IP address, so the page has a host name of its own
        let args = args(4321, None, &format!("http://{PAGE_HOST}/test.html"), Mode::default());
        let rules = starting(&args, "--host-resolver-rules=");
        assert!(rules.contains(&format!("MAP {PAGE_HOST} 127.0.0.1:4321")));
        let disabled = starting(&args, "--disable-features=");
        assert!(disabled.contains("HttpsUpgrades")); // plain HTTP on a host name stays plain HTTP
        assert!(disabled.contains("ThoronNativeAdblock")); // on by default: the control must block nothing
        let native = super::mv2_tests::args(
            4321,
            None,
            "u",
            Mode {
                native: true,
                ..Mode::default()
            },
        );
        assert!(has(&native, "--enable-features=ThoronNativeAdblock"));
        assert!(!starting(&native, "--disable-features=").contains("ThoronNativeAdblock"));
    }

    #[test]
    fn test_a_visible_window_is_on_the_screen() {
        assert_eq!(
            window_mode(false, true),
            ["--window-position=40,40", "--window-size=1024,768"]
        );
        assert!(window_mode(true, false).contains(&"--window-position=-32000,-32000"));
        assert_eq!(window_mode(false, false), ["--headless=new"]);
        let args = args(
            1,
            None,
            "http://x/test.html",
            Mode {
                visible: true,
                ..Mode::default()
            },
        );
        assert_eq!(args.last().unwrap(), "http://x/test.html"); // a real window loads the page; no --dump-dom
        assert!(!has(&args, "--dump-dom"));
    }

    #[test]
    fn test_headed_args_open_a_real_window_off_screen() {
        let args = args(
            1,
            Some("ext"),
            "u",
            Mode {
                headed: true,
                ..Mode::default()
            },
        );
        assert!(!has(&args, "--headless=new"));
        assert!(!has(&args, "--dump-dom"));
        assert!(has(&args, "--window-position=-32000,-32000"));
        assert!(!has(&args, "--no-sandbox"));
        assert_eq!(args.last().unwrap(), "u");
    }

    #[test]
    fn test_bundled_mode_lets_the_browser_install_its_own_ublock() {
        let args = args(
            1,
            None,
            "u",
            Mode {
                headed: true,
                bundled: true,
                ..Mode::default()
            },
        );
        assert!(!has(&args, "--disable-default-apps")); // the built-in uBlock Origin installs itself
        assert!(!args.iter().any(|a| a.starts_with("--load-extension")));
        let control = super::mv2_tests::args(
            1,
            None,
            "u",
            Mode {
                headed: true,
                ..Mode::default()
            },
        );
        assert!(has(&control, "--disable-default-apps")); // the control run has no blocker
    }

    #[test]
    fn test_native_mode_turns_on_the_engine_and_loads_no_extension() {
        let args = args(
            1,
            None,
            "u",
            Mode {
                native: true,
                ..Mode::default()
            },
        );
        assert!(has(&args, "--enable-features=ThoronNativeAdblock"));
        assert!(!args.iter().any(|a| a.starts_with("--load-extension")));
        assert!(has(&args, "--disable-default-apps")); // no uBlock Origin: the engine alone
        let control = super::mv2_tests::args(1, None, "u", Mode::default());
        assert!(!has(&control, "--enable-features=ThoronNativeAdblock"));
    }

    #[test]
    fn test_page_posts_its_result_to_the_local_server() {
        assert!(mc::PAGE.contains("fetch('/result'"));
        let server = TestServer::start(&std::env::temp_dir()).unwrap();
        let url = format!("http://127.0.0.1:{}/result", server.port);
        http_client::request("POST", &url, Some(br#"{"attempts": 10, "frame": true}"#)).unwrap();
        let expected = dict(vec![("attempts", Value::int(10)), ("frame", Value::Bool(true))]);
        assert_eq!(server.posted(), Some(expected.clone()));
        let big = http_client::request("POST", &url, Some(&[b'x'; 70000]));
        assert!(
            !matches!(big, Ok((200..=299, _))),
            "oversized bodies are refused: {big:?}"
        );
        assert_eq!(server.posted(), Some(expected));
    }

    #[test]
    fn test_parse_result() {
        let dom = r#"<html><pre id="thoron-mv2-result">{"attempts": 4, "loaded": 0, "ad_element_hidden": true}</pre>"#;
        let expected = dict(vec![
            ("attempts", Value::int(4)),
            ("loaded", Value::int(0)),
            ("ad_element_hidden", Value::Bool(true)),
        ]);
        assert_eq!(parse_result(dom).unwrap(), Some(expected));
        assert_eq!(parse_result("<html>no result</html>").unwrap(), None);
    }

    // from qa-adblock-engine, which had a copy of the page and the server
    #[test]
    fn test_the_ad_test_page_asks_the_ad_host_ten_times() {
        let page = mc::page();
        assert!(page.contains("const ATTEMPTS = 10;"));
        assert!(page.contains("s.src = 'http://pagead2.googlesyndication.com/pagead/js/adsbygoogle.js?n=' + n++;"));
        assert!(page.contains("}, 2000);\nsetTimeout(addFrame, 14000);"));
        assert!(page.contains("<img src=\"/hold?ms=26000\" alt=\"\">"));
        assert!(!page.contains("%("));
    }

    // from qa-adblock-engine, which had a copy of the page and the server
    #[test]
    fn the_ad_test_server_records_what_arrives() {
        let server = TestServer::start(&std::env::temp_dir()).unwrap();
        let base = format!("http://127.0.0.1:{}", server.port);
        let post = |body: &[u8]| {
            http_client::request("POST", &format!("{base}/result"), Some(body))
                .unwrap()
                .0
        };
        let script = http_client::get(&format!("{base}/pagead/js/adsbygoogle.js?n=3")).unwrap();
        assert_eq!(script, b"window.__thoronAd = 1;");
        assert_eq!(server.ad_requests(), 1);
        assert_eq!(post(b"{\"attempts\": 10}"), 200);
        let expected = dict(vec![("attempts", Value::int(10))]);
        assert_eq!(server.posted(), Some(expected.clone()));
        // a page's text that is not JSON is refused, and what came before stays
        assert_eq!(post(b"not json"), 400);
        assert_eq!(server.posted(), Some(expected));
    }

    #[test]
    fn test_server_counts_ad_requests_only() {
        let server = TestServer::start(&std::env::temp_dir()).unwrap();
        http_client::get(&format!(
            "http://127.0.0.1:{}/pagead/js/adsbygoogle.js?n=1",
            server.port
        ))
        .unwrap();
        http_client::get(&format!("http://127.0.0.1:{}/test.html", server.port)).unwrap();
        assert_eq!(server.ad_requests(), 1);
    }

    // VerdictTests

    struct Run {
        hits: i64,
        late: i64,
        loaded: i64,
        stand_ins: i64,
        errors: i64,
        attempts: Option<i64>,
        hidden: bool,
        frame: bool,
    }

    impl Run {
        fn new(hits: i64, late: i64) -> Run {
            Run {
                hits,
                late,
                loaded: 0,
                stand_ins: 0,
                errors: 0,
                attempts: None,
                hidden: false,
                frame: true,
            }
        }

        fn value(&self) -> Value {
            let page = dict(vec![
                ("attempts", Value::int(self.attempts.unwrap_or(ATTEMPTS))),
                ("loaded", Value::int(self.loaded)),
                ("stand_ins", Value::int(self.stand_ins)),
                ("errors", Value::int(self.errors)),
                ("frame", Value::Bool(self.frame)),
                ("ad_element_hidden", Value::Bool(self.hidden)),
            ]);
            dict(vec![
                ("ok", Value::Bool(true)),
                ("ad_requests", Value::int(self.hits)),
                ("late_ad_requests", Value::int(self.late)),
                ("page", page),
            ])
        }
    }

    fn control() -> Value {
        Run {
            loaded: ATTEMPTS,
            ..Run::new(ATTEMPTS, LATE_ATTEMPTS)
        }
        .value()
    }

    fn verdict_of(control: &Value, with_extension: &Value) -> String {
        verdict(control, with_extension).unwrap().0
    }

    #[test]
    fn test_works_when_both_kinds_of_blocking_happen() {
        let blocked = Run {
            loaded: 3,
            stand_ins: ATTEMPTS - 3,
            hidden: true,
            ..Run::new(3, 0)
        }
        .value();
        assert_eq!(verdict_of(&control(), &blocked), "works");
    }

    #[test]
    fn test_fails_when_extension_changes_nothing() {
        assert_eq!(verdict_of(&control(), &control().clone()), "fails");
    }

    #[test]
    fn test_partial_when_only_one_kind_of_blocking_happens() {
        let cosmetic_only = Run {
            loaded: ATTEMPTS,
            hidden: true,
            ..Run::new(ATTEMPTS, LATE_ATTEMPTS)
        }
        .value();
        assert_eq!(verdict_of(&control(), &cosmetic_only), "partial");
    }

    #[test]
    fn test_invalid_when_control_shows_no_ads() {
        let bad_control = Run {
            errors: ATTEMPTS,
            ..Run::new(0, 0)
        }
        .value();
        assert_eq!(verdict_of(&bad_control, &bad_control), "invalid");
    }

    #[test]
    fn test_invalid_when_a_run_failed() {
        let failed = dict(vec![("ok", Value::Bool(false)), ("error", Value::str("timeout"))]);
        assert_eq!(verdict_of(&failed, &control()), "invalid");
    }

    #[test]
    fn test_invalid_when_the_page_stopped_early() {
        // same traffic as the control but the page made only 4 attempts: no late hits, yet nothing was blocked
        let stopped = Run {
            loaded: 4,
            attempts: Some(4),
            ..Run::new(4, 0)
        }
        .value();
        assert_eq!(verdict_of(&control(), &stopped), "invalid");
    }

    #[test]
    fn test_invalid_when_attempts_did_not_finish() {
        let unfinished = Run::new(0, 0).value(); // 10 attempts, none loaded, none failed
        assert_eq!(verdict_of(&control(), &unfinished), "invalid");
    }

    #[test]
    fn test_invalid_when_the_control_was_blocked_late() {
        let contaminated = Run {
            loaded: 7,
            stand_ins: 3,
            ..Run::new(7, 0)
        }
        .value(); // e.g. a blocker from default apps
        let blocked = Run {
            errors: ATTEMPTS,
            hidden: true,
            ..Run::new(0, 0)
        }
        .value();
        assert_eq!(verdict_of(&contaminated, &blocked), "invalid");
    }

    #[test]
    fn test_invalid_when_the_ad_frame_was_never_checked() {
        let no_frame = Run {
            loaded: ATTEMPTS,
            frame: false,
            ..Run::new(ATTEMPTS, LATE_ATTEMPTS)
        }
        .value();
        let blocked = Run {
            errors: ATTEMPTS,
            hidden: true,
            ..Run::new(0, 0)
        }
        .value();
        assert_eq!(verdict_of(&no_frame, &blocked), "invalid");
    }

    // EndToEndTests

    struct FakeBrowser {
        tmp: Temp,
        ext: PathBuf,
        browser: PathBuf,
    }

    impl FakeBrowser {
        fn new() -> FakeBrowser {
            let tmp = Temp::new();
            let ext = tmp.0.join("ext");
            fs::create_dir(&ext).unwrap();
            FakeBrowser {
                browser: fake("fake_mv2_browser"),
                ext,
                tmp,
            }
        }

        fn run_both(&self) -> Value {
            run_both(
                &self.browser,
                Some(&self.ext),
                &self.tmp.0.join("work"),
                &Int::from(60i64),
                Mode::default(),
            )
            .unwrap()
        }
    }

    fn at<'a>(report: &'a Value, path: &[&str]) -> &'a Value {
        path.iter().fold(report, |value, key| index(value, key).unwrap())
    }

    #[test]
    fn test_working_extension() {
        let t = FakeBrowser::new();
        let report = t.run_both();
        assert_eq!(at(&report, &["verdict"]), &Value::str("works"), "{}", report.repr());
        let hits: Vec<Value> = (0..ATTEMPTS).map(Value::int).collect();
        assert_eq!(at(&report, &["control", "ad_hits"]), &Value::List(hits));
        assert_eq!(at(&report, &["with_extension", "ad_requests"]), &Value::int(0));
    }

    #[test]
    fn test_blocking_that_starts_late_still_counts() {
        // a blocker that is still starting lets the first attempts through; only the last ones matter
        let t = FakeBrowser::new();
        fs::write(t.ext.join("SLOW"), "x").unwrap();
        let report = t.run_both();
        assert!(
            matches!(at(&report, &["with_extension", "ad_requests"]), Value::Int(n) if Int::from_decimal(n).unwrap() > Int::from(0i64))
        );
        assert_eq!(at(&report, &["verdict"]), &Value::str("works"), "{}", report.repr());
    }

    #[test]
    fn test_extension_that_never_runs() {
        let t = FakeBrowser::new();
        fs::write(t.ext.join("BROKEN"), "x").unwrap();
        let report = t.run_both();
        assert_eq!(at(&report, &["verdict"]), &Value::str("fails"), "{}", report.repr());
    }

    // the Rust port's own

    #[test]
    fn the_reasons_read_as_python_wrote_them() {
        let blocked = Run {
            loaded: 3,
            stand_ins: ATTEMPTS - 3,
            hidden: true,
            ..Run::new(3, 0)
        }
        .value();
        let (_, reasons) = verdict(&control(), &blocked).unwrap();
        let reasons: Vec<String> = reasons.iter().map(|r| r.to_string_lossy()).collect();
        assert_eq!(
            reasons,
            [
                "network blocking: yes (ad requests reaching the server: 3 with the extension, 10 without)",
                "cosmetic filtering: yes"
            ]
        );
        let stopped = Run {
            loaded: 4,
            attempts: Some(4),
            ..Run::new(4, 0)
        }
        .value();
        let (_, problems) = verdict(&control(), &stopped).unwrap();
        assert_eq!(problems, vec![Text::from("extension run made 4 of 10 attempts")]);
        let failed = dict(vec![("ok", Value::Bool(false))]);
        let (_, problems) = verdict(&failed, &failed).unwrap();
        assert_eq!(
            problems,
            vec![
                Text::from("control run failed: unknown error"),
                "extension run failed: unknown error".into()
            ]
        );
    }

    #[test]
    fn a_page_python_could_not_add_up_stops_the_check_as_python_did() {
        let mut page = dict(vec![("attempts", Value::str("10")), ("loaded", Value::str("x"))]);
        let run = |page: &Value| dict(vec![("ok", Value::Bool(true)), ("page", page.clone())]);
        assert_eq!(
            verdict(&run(&page), &control()).unwrap_err().0,
            "TypeError: unsupported operand type(s) for +: 'int' and 'str'"
        );
        page.set("loaded", Value::Float(0.5));
        page.set("errors", Value::Null);
        assert_eq!(
            verdict(&run(&page), &control()).unwrap_err().0,
            "TypeError: unsupported operand type(s) for +: 'float' and 'NoneType'"
        );
        let list_page = dict(vec![("ok", Value::Bool(true)), ("page", Value::List(Vec::new()))]);
        assert_eq!(
            verdict(&list_page, &control()).unwrap_err().0,
            "AttributeError: 'list' object has no attribute 'get'"
        );
        // ints and floats count as Python counts them
        let page = dict(vec![
            ("attempts", Value::Float(10.0)),
            ("loaded", Value::Bool(true)),
            ("stand_ins", Value::Float(4.5)),
            ("errors", Value::Float(4.5)),
            ("frame", Value::Bool(true)),
        ]);
        assert_eq!(mc::run_problems("control", &run(&page)).unwrap(), Vec::<Text>::new());
        let page = dict(vec![("attempts", Value::str("ten")), ("frame", Value::int(1))]);
        let problems: Vec<String> = mc::run_problems("control", &run(&page))
            .unwrap()
            .iter()
            .map(|p| p.to_string_lossy())
            .collect();
        assert_eq!(
            problems,
            [
                "control run made ten of 10 attempts",
                "control run: only 0 of ten attempts finished"
            ]
        );
    }

    /// Bytes of a fixture string (each character one byte, as ISO-8859-1).
    fn latin1_bytes(text: &crate::value::Text) -> Vec<u8> {
        text.code_points().map(|cp| cp as u8).collect()
    }

    #[test]
    fn the_server_answers_as_python_http_server_did() {
        // tests/data/server.json: requests sent to the Python tool's own server (Python 3.12) and its answers,
        // the Server and Date headers left out (they are checked after send_response's status line here)
        let fixture = crate::value::loads(include_str!("../tests/data/server.json"), crate::value::MOST_DEPTH).unwrap();
        let server = TestServer::start(&std::env::temp_dir()).unwrap();
        let Value::List(answers) = index(&fixture, "answers").unwrap() else {
            panic!("answers")
        };
        for pair in answers {
            let Value::List(pair) = pair else { panic!("a pair") };
            let (Value::Str(request), Value::Str(expected)) = (&pair[0], &pair[1]) else {
                panic!("strings")
            };
            let answer = http_client::raw(server.port, &latin1_bytes(request)).unwrap_or_default();
            let answer = String::from_utf8_lossy(&answer).into_owned();
            let answer = match answer.split_once("\r\n") {
                Some((status, rest)) if status.starts_with("HTTP/1.0 ") => {
                    let (server_line, rest) = rest.split_once("\r\n").unwrap();
                    let (date_line, rest) = rest.split_once("\r\n").unwrap();
                    assert_eq!(server_line, "Server: BaseHTTP/0.6 thoron-qa");
                    assert!(
                        date_line.starts_with("Date: ") && date_line.ends_with(" GMT"),
                        "{date_line}"
                    );
                    format!("{status}\r\n{rest}")
                }
                _ => answer,
            };
            assert_eq!(
                answer,
                String::from_utf8_lossy(&latin1_bytes(expected)),
                "{}",
                request.repr()
            );
        }
        let hits: Vec<String> = server.ad_hits().iter().map(Int::to_string).collect();
        let Value::List(expected) = index(&fixture, "hits").unwrap() else {
            panic!("hits")
        };
        let expected: Vec<String> = expected.iter().map(|h| str_text(h).to_string_lossy()).collect();
        assert_eq!(hits, expected);
    }

    #[test]
    fn a_request_python_failed_on_is_reported_as_it_was() {
        let shared = mc::Shared::default();
        let cases = [
            (
                &b"GET /pagead/js/adsbygoogle.js?n=x HTTP/1.1\r\n\r\n"[..],
                "ValueError: invalid literal for int() with base 10: 'x'",
            ),
            (
                b"GET /hold?ms=-5 HTTP/1.1\r\n\r\n",
                "ValueError: sleep length must be non-negative",
            ),
            (
                b"POST /result HTTP/1.1\r\nContent-Length: zz\r\n\r\n",
                "ValueError: invalid literal for int() with base 10: 'zz'",
            ),
            (
                b"GET http://[x/frame.html HTTP/1.1\r\n\r\n",
                "ValueError: Invalid IPv6 URL",
            ),
        ];
        for (request, error) in cases {
            let mut out = Vec::new();
            let got = mc::handle(&mut &request[..], &mut out, &shared);
            assert_eq!(got, Err(crate::Uncaught(error.into())));
            assert!(out.is_empty());
        }
        let deep = format!("{}{}", "[".repeat(2993), "]".repeat(2993));
        let request = format!("POST /result HTTP/1.1\r\nContent-Length: {}\r\n\r\n{deep}", deep.len());
        let got = super::deep(move || mc::handle(&mut request.as_bytes(), &mut Vec::new(), &mc::Shared::default()));
        assert_eq!(
            got,
            Err(crate::Uncaught(
                "RecursionError: maximum recursion depth exceeded while decoding a JSON array from a unicode string"
                    .into()
            ))
        );
    }

    /// A Content-Length below -1: Python's BufferedReader refuses to read it (ValueError), which the handler
    /// catches with the JSON's errors, so the page gets "bad result" (Python 3.12's answer, Server and Date
    /// left out). -1 reads to the end, as Python does.
    #[test]
    fn a_negative_length_below_minus_one_is_a_bad_result_as_in_python() {
        let shared = mc::Shared::default();
        for length in ["-5", "-2", " -7 "] {
            let request = format!("POST /result HTTP/1.1\r\nContent-Length: {length}\r\n\r\n{{\"a\": 1}}");
            let mut out = Vec::new();
            mc::handle(&mut request.as_bytes(), &mut out, &shared).unwrap();
            let text = String::from_utf8_lossy(&out).into_owned();
            assert!(text.starts_with("HTTP/1.0 400 Bad Request\r\nServer: "), "{text}");
            assert!(text.ends_with(
                "\r\nContent-Type: text/plain\r\nContent-Length: 10\r\nCache-Control: no-store\r\n\r\nbad result"
            ));
        }
        let request = "POST /result HTTP/1.1\r\nContent-Length: -1\r\n\r\n{\"attempts\": 3}";
        let mut out = Vec::new();
        mc::handle(&mut request.as_bytes(), &mut out, &shared).unwrap();
        assert!(String::from_utf8_lossy(&out).ends_with("\r\n\r\nok"));
    }

    /// The Date header as Python's email.utils.formatdate(t, usegmt=True) writes it.
    #[test]
    fn the_date_header_as_python_writes_it() {
        use std::time::{Duration, UNIX_EPOCH};
        let at = |s| crate::http::http_date(UNIX_EPOCH + Duration::from_secs(s));
        assert_eq!(at(0), "Thu, 01 Jan 1970 00:00:00 GMT");
        assert_eq!(at(1_700_000_000), "Tue, 14 Nov 2023 22:13:20 GMT");
        assert_eq!(at(1_796_299_200), "Thu, 03 Dec 2026 12:00:00 GMT");
    }

    /// An answer starts as http.server's send_response starts it: the status line, then Server (the house value
    /// of thoron-qa's servers) and Date, before the handler's own headers.
    #[test]
    fn an_answer_starts_with_server_and_date_as_http_server() {
        let mut out = Vec::new();
        crate::http::send(&mut out, "HTTP/1.1", 200, "text/plain", b"ok").unwrap();
        let text = String::from_utf8(out).unwrap();
        let lines: Vec<&str> = text.split("\r\n").collect();
        assert_eq!(lines[0], "HTTP/1.0 200 OK");
        assert_eq!(lines[1], "Server: BaseHTTP/0.6 thoron-qa");
        let date = lines[2].strip_prefix("Date: ").unwrap();
        assert!(
            date.ends_with(" GMT") && date.len() == "Thu, 03 Dec 2026 12:00:00 GMT".len(),
            "{date}"
        );
        assert_eq!(
            &lines[3..],
            [
                "Content-Type: text/plain",
                "Content-Length: 2",
                "Cache-Control: no-store",
                "",
                "ok"
            ]
        );
    }
}

mod python_tests {
    use super::*;
    use crate::html::unescape;
    use crate::value::{dumps, dumps_compact, loads, py_sum, LoadError, Text, MOST_DEPTH, MOST_DEPTH_IN_HANDLER};
    use thoron_common::python::float_repr;

    /// Python's int() of a str (thoron-common's).
    fn py_int(text: &Text) -> Result<Int, String> {
        thoron_common::pyint::int(text)
    }

    /// Probes made with Python 3.12 (`json.loads`, `json.dumps(..., indent=2)`, `json.dumps`, `repr`).
    #[test]
    fn json_reads_and_writes_as_python() {
        let text = r#"{"b": [1, 2.50, -0, 1e400, -1E400, NaN, "x\u00e9\ud83d\ude00\ud800\n\t\"/", {}, [], [[]], true, false, null], "a": {"z": 1, "z": 2, "y": 123456789012345678901234567890}}"#;
        let value = loads(text, MOST_DEPTH).unwrap();
        assert_eq!(
            dumps(&value).unwrap(),
            "{\n  \"b\": [\n    1,\n    2.5,\n    0,\n    Infinity,\n    -Infinity,\n    NaN,\n    \
             \"x\\u00e9\\ud83d\\ude00\\ud800\\n\\t\\\"/\",\n    {},\n    [],\n    [\n      []\n    ],\n    true,\n    \
             false,\n    null\n  ],\n  \"a\": {\n    \"z\": 2,\n    \"y\": 123456789012345678901234567890\n  }\n}"
        );
        assert_eq!(
            dumps_compact(&value),
            "{\"b\": [1, 2.5, 0, Infinity, -Infinity, NaN, \"x\\u00e9\\ud83d\\ude00\\ud800\\n\\t\\\"/\", {}, [], [[]], \
             true, false, null], \"a\": {\"z\": 2, \"y\": 123456789012345678901234567890}}"
        );
        assert_eq!(
            value.repr(),
            "{'b': [1, 2.5, 0, inf, -inf, nan, 'x\u{e9}\u{1f600}\\ud800\\n\\t\"/', {}, [], [[]], True, False, None], \
             'a': {'z': 2, 'y': 123456789012345678901234567890}}"
        );
        for bad in [
            "",
            " ",
            "[1,]",
            "{\"a\" 1}",
            "01",
            "1e",
            "\u{feff}{}",
            "\"\\x\"",
            "\"a\nb\"",
            "nul",
            "[1] 2",
            "-",
        ] {
            assert_eq!(loads(bad, MOST_DEPTH), Err(LoadError::Invalid), "{bad:?}");
        }
        assert_eq!(loads(&"1".repeat(4301), MOST_DEPTH), Err(LoadError::Invalid));
        assert_eq!(loads(" 1e5 ", MOST_DEPTH), Ok(Value::Float(100000.0)));
        assert_eq!(loads("\"\\ud800\\u0041\"", MOST_DEPTH).unwrap().repr(), "'\\ud800A'");
    }

    #[test]
    fn json_nested_too_deep_stops_where_python_stops() {
        deep(|| {
            let nested = |n: usize, open: &str, close: &str| format!("{}{}", open.repeat(n), close.repeat(n));
            assert!(loads(&nested(MOST_DEPTH, "[", "]"), MOST_DEPTH).is_ok());
            assert_eq!(
                loads(&nested(MOST_DEPTH + 1, "[", "]"), MOST_DEPTH),
                Err(LoadError::TooDeep(
                    "RecursionError: maximum recursion depth exceeded while decoding a JSON array from a unicode string"
                        .into()
                ))
            );
            let mixed = format!("{}{{}}{}", "[".repeat(MOST_DEPTH), "]".repeat(MOST_DEPTH));
            assert_eq!(
                loads(&mixed, MOST_DEPTH),
                Err(LoadError::TooDeep(
                    "RecursionError: maximum recursion depth exceeded while decoding a JSON object from a unicode \
                     string"
                        .into()
                ))
            );
            assert!(loads(&nested(MOST_DEPTH_IN_HANDLER, "[", "]"), MOST_DEPTH_IN_HANDLER).is_ok());
            // print(json.dumps(..., indent=2)) in main(): 995 levels, a float one more
            let wrap = |depth: usize, leaf: Value| {
                let mut value = leaf;
                for _ in 0..depth {
                    value = Value::List(vec![value]);
                }
                value
            };
            assert!(dumps(&wrap(995, Value::int(1))).is_ok());
            let error = Err(crate::Uncaught(
                "RecursionError: maximum recursion depth exceeded".into(),
            ));
            assert_eq!(dumps(&wrap(996, Value::int(1))), error);
            assert!(dumps(&wrap(994, Value::Float(1.5))).is_ok());
            assert_eq!(dumps(&wrap(995, Value::Float(1.5))), error);
            assert_eq!(dumps(&wrap(995, Value::List(Vec::new()))), error);
        });
    }

    #[test]
    fn floats_read_as_python_writes_them() {
        let cases = [
            (0.0, "0.0"),
            (-0.0, "-0.0"),
            (1.0, "1.0"),
            (1e16, "1e+16"),
            (1e15, "1000000000000000.0"),
            (1e-5, "1e-05"),
            (0.0001, "0.0001"),
            (0.1 + 0.2, "0.30000000000000004"),
            (1.5e300, "1.5e+300"),
            (123456789012345678.0, "1.2345678901234568e+17"),
            (5e-324, "5e-324"),
            (1.7976931348623157e308, "1.7976931348623157e+308"),
            (2.5, "2.5"),
            (100.0, "100.0"),
            (1e22, "1e+22"),
            (1.25e-7, "1.25e-07"),
            (12345.678, "12345.678"),
            (f64::INFINITY, "inf"),
            (f64::NAN, "nan"),
        ];
        for (value, text) in cases {
            assert_eq!(float_repr(value), text);
        }
    }

    #[test]
    fn int_reads_as_python() {
        let ok = [
            ("\u{2003}5\u{2003}", "5"),
            ("\x0b5\x0c", "5"),
            ("0_0", "0"),
            ("00", "0"),
            ("\u{661}\u{662}", "12"),
            ("-0", "0"),
            ("\u{663}_\u{663}", "33"),
            (" +3 ", "3"),
            ("-12", "-12"),
        ];
        for (text, number) in ok {
            assert_eq!(
                py_int(&Text::from(text)).map(|n| n.to_string()),
                Ok(number.to_string()),
                "{text:?}"
            );
        }
        for text in [
            "\x1c5", " 5\x1c", "1__0", "_1", "1_", "-_1", "- 1", "+-1", "\x7f1", "5\0", "\u{b2}", "1 1", "0x10", " ",
            "",
        ] {
            let expected = format!("invalid literal for int() with base 10: {}", Text::from(text).repr());
            assert_eq!(py_int(&Text::from(text)), Err(expected), "{text:?}");
        }
        assert!(py_int(&Text::from(format!("{}x", "1".repeat(4301)).as_str()))
            .unwrap_err()
            .starts_with("invalid"));
        assert_eq!(
            py_int(&Text::from(format!("{} ", "1".repeat(4301)).as_str())),
            Err(
                "Exceeds the limit (4300 digits) for integer string conversion: value has 4301 digits; use \
                 sys.set_int_max_str_digits() to increase the limit"
                    .into()
            )
        );
        assert_eq!(
            py_int(&Text::from("1_".repeat(2200) + "1")).map(|n| n.to_string().len()),
            Ok(2201)
        );
        let long = py_int(&Text::from(format!("-{}", "9".repeat(40)).as_str())).unwrap();
        assert_eq!(long.add(&Int::from(1i64)).to_string(), format!("-{}8", "9".repeat(39)));
    }

    #[test]
    fn sum_adds_as_python_3_12() {
        let sum = |items: Vec<Value>| py_sum(&items.iter().collect::<Vec<_>>()).map(|v| v.repr());
        let f = Value::Float;
        assert_eq!(sum(vec![f(0.1), f(0.2), f(0.3)]), Ok("0.6".into()));
        assert_eq!(sum(vec![Value::int(0), f(0.1), f(0.2), f(0.3)]), Ok("0.6".into()));
        assert_eq!(sum(vec![f(1e16), f(1.0), f(-1e16)]), Ok("1.0".into()));
        assert_eq!(sum(vec![Value::Bool(true), f(2.5), Value::int(1)]), Ok("4.5".into()));
        assert_eq!(sum(vec![Value::int(1), f(0.1), f(0.2)]), Ok("1.3".into()));
        if cfg!(windows) {
            // C's long is 32 bits there: 2**31 leaves the fast path, the rest is added plainly
            assert_eq!(
                sum(vec![Value::int(1 << 31), f(0.1), f(0.2)]),
                Ok("2147483648.2999997".into())
            );
            assert_eq!(
                sum(vec![Value::int(0), f(0.1), f(0.2), Value::int(1 << 40)]),
                Ok("1099511627776.3".into())
            );
        }
        assert_eq!(
            sum(vec![Value::int(0), f(1e308), f(1e308), f(-1e308)]),
            Ok("inf".into())
        );
        assert_eq!(
            sum(vec![Value::int(0), f(0.1), f(0.7), Value::int(3)]),
            Ok("3.8".into())
        );
        let big = int_value(&py_int(&Text::from("1".repeat(400).as_str())).unwrap());
        assert_eq!(
            sum(vec![f(1.5), big]),
            Err(crate::Uncaught(
                "OverflowError: int too large to convert to float".into()
            ))
        );
        assert_eq!(
            sum(vec![Value::int(0), Value::str("x")]),
            Err(crate::Uncaught(
                "TypeError: unsupported operand type(s) for +: 'int' and 'str'".into()
            ))
        );
        assert_eq!(
            sum(vec![f(0.5), Value::Map(Default::default())]),
            Err(crate::Uncaught(
                "TypeError: unsupported operand type(s) for +: 'float' and 'dict'".into()
            ))
        );
    }

    #[test]
    fn html_unescape_reads_as_python() {
        let cases: [(&str, Option<&str>); 26] = [
            ("a &amp; b", Some("a & b")),
            ("&lt;pre&gt;", Some("<pre>")),
            ("&#65;&#x42;&#X43;", Some("ABC")),
            ("&#0;&#13;&#128;&#x81;&#159;", Some("\u{fffd}\r\u{20ac}\u{81}\u{178}")),
            ("&#xD800;&#x110000;&#99999999999;", Some("\u{fffd}\u{fffd}\u{fffd}")),
            ("&#1;&#x7f;&#xFDD0;&#xFFFE;&#x10FFFF;", Some("")),
            ("&amp", Some("&")),
            ("&ampx", Some("&x")),
            ("&notit;", Some("\u{ac}it;")),
            ("&notin;", Some("\u{2209}")),
            ("&AElig", Some("\u{c6}")),
            ("&AEligx", Some("\u{c6}x")),
            ("&zz;", Some("&zz;")),
            ("&;", Some("&;")),
            ("&#;", Some("&#;")),
            ("&#x;", Some("&#x;")),
            ("&quot;&apos;&nbsp;", Some("\"'\u{a0}")),
            ("& amp;", Some("& amp;")),
            ("&ltlt", Some("<lt")),
            ("&#65", Some("A")),
            ("&#x41x", Some("Ax")),
            ("&lt\u{e9}", Some("<\u{e9}")),
            ("&\u{e9}lt;", Some("&\u{e9}lt;")),
            ("&NotNestedGreaterGreater;", Some("\u{2aa2}\u{338}")),
            ("&bne;", Some("=\u{20e5}")),
            ("plain", Some("plain")),
        ];
        for (text, expected) in cases {
            assert_eq!(unescape(text).as_deref(), expected, "{text:?}");
        }
        let long_name = format!("&{};", "a".repeat(40));
        assert_eq!(unescape(&long_name), Some(long_name.clone()));
        assert_eq!(unescape(&format!("&#{};", "1".repeat(4301))), None);
        assert_eq!(unescape(&format!("&#{}65;", "0".repeat(4298))), Some("A".into()));
    }

    #[test]
    fn paths_are_spelled_as_pathlib_spells_them() {
        let cases: &[(&str, &str)] = if cfg!(windows) {
            &[
                ("a//b/./c/", r"a\b\c"),
                ("./w", "w"),
                ("", "."),
                (".", "."),
                ("C:", "C:"),
                ("C:x", "C:x"),
                ("C:/x/", r"C:\x"),
                (r"c:\x\..\y", r"c:\x\..\y"),
                ("//server/share", r"\\server\share\"),
                ("//server/share/x", r"\\server\share\x"),
                (r"\\?\C:\x", r"\\?\C:\x"),
                ("/x", r"\x"),
                (r"x/.\c:y", r"x\c:y"),
                (r".\c:y", r".\c:y"),
                ("//?/UNC/server/share", r"\\?\UNC\server\share\"),
                (r"a\\b", r"a\b"),
            ]
        } else {
            &[
                ("a//b/./c/", "a/b/c"),
                ("./w", "w"),
                ("", "."),
                ("//x/y", "//x/y"),
                ("///x", "/x"),
                ("/a/../b", "/a/../b"),
                ("a/./", "a"),
            ]
        };
        for (given, spelled) in cases {
            assert_eq!(system::pathlib(given.as_ref()), PathBuf::from(spelled), "{given:?}");
        }
        let uris: &[(&str, &str)] = if cfg!(windows) {
            &[
                (r"C:\x\smoke page.html", "file:///C:/x/smoke%20page.html"),
                ("C:\\Th%or\\\u{e9}#?.html", "file:///C:/Th%25or/%C3%A9%23%3F.html"),
                (r"\\server\share\p.html", "file://server/share/p.html"),
            ]
        } else {
            &[
                ("/tmp/a b/c.html", "file:///tmp/a%20b/c.html"),
                ("/x/~y_z-.html", "file:///x/~y_z-.html"),
            ]
        };
        for (path, uri) in uris {
            assert_eq!(system::as_uri(Path::new(path)), *uri);
        }
    }

    #[test]
    fn strings_are_shown_as_python_shows_them() {
        let lone = Text::from_code_points([0x61, 0xD800, 0x27, 0xDC80]);
        assert_eq!(lone.repr(), "\"a\\ud800'\\udc80\"");
        assert_eq!(str_text(&Value::Str(lone.clone())), lone);
        assert_eq!(dumps_compact(&Value::Str(lone)), "\"a\\ud800'\\udc80\"");
        assert_eq!(Text::from("caf\u{e9}").to_os(), OsString::from("caf\u{e9}"));
        assert_eq!(Text::from_os("caf\u{e9}".as_ref()), Text::from("caf\u{e9}"));
    }

    #[test]
    fn the_server_reads_a_query_as_python() {
        use crate::http::{header, query_value, unquote_plus, urlsplit};
        assert_eq!(query_value("m=1&n=+7&n=8", "n").as_deref(), Some(" 7"));
        assert_eq!(query_value("n=&n=3", "n").as_deref(), Some("3"));
        assert_eq!(query_value("%6E=4", "n").as_deref(), Some("4"));
        assert_eq!(query_value("n", "n"), None);
        assert_eq!(unquote_plus("%D9%A5%zz%4"), "\u{665}%zz%4");
        assert_eq!(unquote_plus("%FF"), "\u{fffd}");
        assert_eq!(urlsplit("http://h:1/a?b#c"), Ok(("/a".into(), "b".into())));
        assert_eq!(urlsplit("/p?q=1?2#x?y"), Ok(("/p".into(), "q=1?2".into())));
        assert_eq!(urlsplit("//[x/y"), Err("Invalid IPv6 URL".into()));
        assert_eq!(
            header(
                "A: 1\r\ncontent-length:  4 \r\nContent-Length: 9\r\n\r\n",
                "Content-Length"
            )
            .as_deref(),
            Some("4 ")
        );
        assert_eq!(header("X: 1\r\n folded\r\n\r\n", "x").as_deref(), Some("1\r\n folded"));
        assert_eq!(header("bad line\r\nContent-Length: 3\r\n\r\n", "Content-Length"), None);
    }
}

/// tests/data/reports.json: what the Python smoke test and Manifest V2 check printed (Python 3.12), run against their
/// own stand-in browsers (the smoke test's in each mode, the sandbox check left out; the Manifest V2 check's with a
/// working, a slow and a broken extension). The Rust program prints the same bytes with the Rust stand-ins.
#[test]
fn the_reports_read_as_the_python_tools_printed_them() {
    use crate::smoke::{self, Hooks};
    let reports = crate::value::loads(include_str!("../tests/data/reports.json"), crate::value::MOST_DEPTH).unwrap();
    let expected = |key: &str| str_text(index(&reports, key).unwrap()).to_string_lossy();
    let shim = fake("fake_browser");
    for mode in [
        "ok",
        "crash",
        "exit1",
        "missing",
        "nogpu",
        "nowebgl",
        "empty",
        "null",
        "list",
        "nosandbox",
    ] {
        let tmp = Temp::new();
        let env = vec![("FAKE_MODE".into(), OsString::from(mode))];
        let hooks = Hooks {
            sandbox_check: &|_, _| Ok(Vec::new()),
            env: &env,
            own_level: None,
        };
        let result = smoke::run_smoke_with(&shim, &tmp.0.join("work"), &Int::from(60i64), None, &hooks).unwrap();
        assert_eq!(
            crate::value::dumps(&result.to_value()).unwrap(),
            expected(&format!("smoke-{mode}")),
            "{mode}"
        );
    }
    let browser = fake("fake_mv2_browser");
    for flag in ["", "SLOW", "BROKEN"] {
        let tmp = Temp::new();
        let ext = tmp.0.join("ext");
        fs::create_dir(&ext).unwrap();
        if !flag.is_empty() {
            fs::write(ext.join(flag), "x").unwrap();
        }
        let mut out = String::new();
        let work = tmp.0.join("work");
        let mode = crate::mv2_check::Mode::default();
        crate::mv2_check::main(&browser, Some(&ext), &work, &Int::from(60i64), mode, &mut |text| {
            out.push_str(text)
        })
        .unwrap();
        assert_eq!(out, expected(&format!("mv2-{flag}")) + "\n", "{flag}");
    }
}
