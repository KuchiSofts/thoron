// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The tests of `thoron-qa-browser sandbox-check`: sandbox verification (ROADMAP S.5), the three witnesses and the
//! negative control.

use thoron_qa::error::Result;

use super::Temp;
use crate::sandbox_check::{self as sc, Facts, Found, Isolation, Proc, Region, Row, Seen};

const LOCKED: [&str; 4] = [
    "strict handle checks",
    "win32k lockdown",
    "no extension points",
    "no child processes",
];
const NETWORK: &str = "thoron.exe --type=utility --utility-sub-type=network.mojom.NetworkService \
                       --service-sandbox-type=none";
const STORAGE: &str = "thoron.exe --type=utility --utility-sub-type=storage.mojom.StorageService \
                       --service-sandbox-type=service";

fn facts() -> Facts {
    Facts {
        integrity: Some(0x0000),
        restricted: true,
        appcontainer: false,
        privileges: 0,
        in_job: true,
        mitigations: LOCKED.iter().map(|m| m.to_string()).collect(),
        reserved: sc::V8_SANDBOX_BYTES,
    }
}

fn proc(pid: u64, kind: &str, cmd: &str, facts: Facts) -> Proc {
    Proc {
        pid,
        kind: kind.into(),
        cmd: cmd.into(),
        facts: Some(facts),
    }
}

/// A process with the browser's own rights: what every child is without the sandbox.
fn free(pid: u64, kind: &str, cmd: &str, in_job: bool) -> Proc {
    proc(
        pid,
        kind,
        cmd,
        Facts {
            integrity: Some(0x2000),
            restricted: false,
            privileges: 5,
            in_job,
            mitigations: Vec::new(),
            reserved: if kind == "gpu" {
                32 * sc::GIB
            } else {
                sc::V8_SANDBOX_BYTES
            },
            ..facts()
        },
    )
}

const HEADER: [&str; 9] = [
    "Process",
    "Type",
    "Name",
    "Sandbox",
    "Lockdown",
    "Integrity",
    "Mitigations",
    "Component Filter",
    "Lowbox/AppContainer",
];

fn table(rows: &[&[&str]]) -> Vec<Vec<String>> {
    rows.iter().map(|r| r.iter().map(|c| c.to_string()).collect()).collect()
}

fn sandbox_on() -> Seen {
    let procs = vec![
        free(10, "browser", "thoron.exe --headless=new about:blank", false),
        free(11, "other", "thoron.exe --type=crashpad-handler", false),
        proc(
            12,
            "gpu",
            "thoron.exe --type=gpu-process",
            Facts {
                integrity: Some(0x1000),
                privileges: 1,
                mitigations: vec!["no extension points".into()],
                reserved: 32 * sc::GIB,
                ..facts()
            },
        ),
        free(13, "utility", NETWORK, true),
        proc(14, "utility", STORAGE, facts()),
        proc(15, "renderer", "thoron.exe --type=renderer", facts()),
        proc(
            16,
            "renderer",
            "thoron.exe --type=renderer --extension-process",
            facts(),
        ),
    ];
    let rows = table(&[
        &HEADER,
        &[
            "12",
            "GPU",
            "GPU",
            "GPU",
            "Limited",
            "S-1-16-4096 Low",
            "0111",
            "0001",
            "",
        ],
        &["13", "Utility", "Network Service", "Not Sandboxed", "", "", "", "", ""],
        &[
            "14",
            "Utility",
            "Storage Service",
            "Service",
            "Lockdown",
            "S-1-16-0 Untrusted",
            "0111",
            "0001",
            "",
        ],
        &[
            "15",
            "Renderer",
            "",
            "Renderer",
            "Lockdown",
            "S-1-16-0 Untrusted",
            "0111",
            "0001",
            "",
        ],
        &[
            "16",
            "Renderer",
            "",
            "Renderer",
            "Lockdown",
            "S-1-16-0 Untrusted",
            "0111",
            "0001",
            "",
        ],
    ]);
    Seen {
        procs,
        rows: sc::parse_rows(&rows),
        gpu: Some(true),
        browser: "Thoron/1.2.3".into(),
        features: vec!["NetworkServiceSandbox: off".into()],
        isolation: isolated(),
    }
}

/// Site isolation as the real build shows it: the test page's frame in a renderer of its own.
fn isolated() -> Isolation {
    Isolation {
        mode: Some("Site Per Process, Origin Keyed Processes by Default".into()),
        oopifs: Some(1),
        grown: vec![(15, 3 * MIB), (17, 300 * MIB), (18, 530 * MIB)],
    }
}

const MIB: i64 = sc::MIB as i64;

/// A browser started with --disable-site-isolation-trials: its sandbox is on, its sites share their processes.
fn isolation_off() -> Seen {
    let mut seen = sandbox_on();
    for p in seen
        .procs
        .iter_mut()
        .filter(|p| matches!(p.kind.as_str(), "browser" | "renderer"))
    {
        p.cmd.push_str(" --disable-site-isolation-trials");
    }
    seen.isolation = Isolation {
        mode: Some("Disabled".into()),
        oopifs: Some(0),
        grown: vec![(15, MIB), (17, 790 * MIB)],
    };
    seen
}

fn sandbox_off() -> Seen {
    let switch = " --no-sandbox";
    let procs = vec![
        free(
            10,
            "browser",
            "thoron.exe --headless=new --no-sandbox about:blank",
            false,
        ),
        free(12, "gpu", &format!("thoron.exe --type=gpu-process{switch}"), false),
        free(13, "utility", &format!("{NETWORK}{switch}"), true),
        free(14, "utility", &format!("{STORAGE}{switch}"), false),
        free(15, "renderer", &format!("thoron.exe --type=renderer{switch}"), false),
    ];
    let mut rows = vec![HEADER.iter().map(|c| c.to_string()).collect::<Vec<String>>()];
    for (pid, kind) in [(12, "GPU"), (13, "Utility"), (14, "Utility"), (15, "Renderer")] {
        let row = [pid.to_string(), kind.into(), String::new(), "Not Sandboxed".into()];
        rows.push(row.into_iter().chain(std::iter::repeat_n(String::new(), 5)).collect());
    }
    Seen {
        procs,
        rows: sc::parse_rows(&rows),
        gpu: Some(false),
        browser: "Thoron/1.2.3".into(),
        features: Vec::new(),
        isolation: isolated(),
    }
}

fn changed(pid: u64, change: impl Fn(&mut Facts)) -> Seen {
    let mut seen = sandbox_on();
    let p = seen.procs.iter_mut().find(|p| p.pid == pid).unwrap();
    change(p.facts.as_mut().unwrap());
    seen
}

fn judge(seen: &Seen) -> Found {
    sc::judge(seen, sc::windows_problems)
}

#[test]
fn test_table_of_the_sandbox_page() {
    let rows = sandbox_on().rows;
    assert_eq!(rows.iter().map(|r| r.pid).collect::<Vec<_>>(), [12, 13, 14, 15, 16]);
    assert_eq!(
        rows[0],
        Row {
            pid: 12,
            kind: "GPU".into(),
            name: "GPU".into(),
            sandbox: "GPU".into(),
            lockdown: "Limited".into(),
            integrity: "S-1-16-4096 Low".into(),
            rid: Some(0x1000),
        }
    );
    assert_eq!((rows[1].sandbox.as_str(), rows[1].rid), ("Not Sandboxed", None));
    assert_eq!(rows[3].rid, Some(0));
}

#[test]
fn test_table_with_other_columns_or_nothing() {
    let moved = table(&[
        &["Integrity", "Sandbox", "Process"],
        &["S-1-16-0 Untrusted", "Renderer", "7"],
        &["", "", "total"],
    ]);
    assert_eq!(
        sc::parse_rows(&moved),
        [Row {
            pid: 7,
            kind: "".into(),
            name: "".into(),
            sandbox: "Renderer".into(),
            lockdown: "".into(),
            integrity: "S-1-16-0 Untrusted".into(),
            rid: Some(0),
        }]
    );
    assert_eq!(sc::parse_rows(&[]), []);
    assert_eq!(sc::parse_rows(&table(&[&HEADER])), []);
    assert_eq!(sc::parse_rows(&table(&[&HEADER, &["15"]]))[0].sandbox, "");
}

#[test]
fn test_features() {
    let raw = "features: [\n  {\"enabled\": false, \"name\": \"NetworkServiceSandbox\"},\n  \
               {\"enabled\": true, \"name\": \"WinSboxZeroAppShim\"}\n]\npolicies: [{\"processId\": 1}]";
    assert_eq!(
        sc::parse_features(raw),
        ["NetworkServiceSandbox: off", "WinSboxZeroAppShim: on"]
    );
    assert_eq!(
        sc::parse_features("features: [oops]\npolicies: []"),
        Vec::<String>::new()
    );
    assert_eq!(sc::parse_features(""), Vec::<String>::new());
}

#[test]
fn test_gpu_page() {
    // the page's text has the name, the colon and the value on lines of their own
    assert_eq!(
        sc::gpu_sandboxed(&["Driver Information", "Sandboxed", ":", "true", "GPU0"].join("\n")),
        Some(true)
    );
    assert_eq!(sc::gpu_sandboxed("Sandboxed: false"), Some(false));
    assert_eq!(
        sc::gpu_sandboxed("unable to reset the D3D device in the GPU process sandbox"),
        None
    );
}

#[test]
fn test_mitigations() {
    assert_eq!(
        sc::mitigation_names(&[(4, 0x5), (6, 0x1), (10, 0x3), (13, 0x0)]),
        [
            "win32k lockdown",
            "no extension points",
            "no remote images",
            "no low-integrity images"
        ]
    );
    assert_eq!(sc::mitigation_names(&[(4, 0x4)]), Vec::<String>::new()); // another bit of that policy
    assert_eq!(sc::mitigation_names(&[]), Vec::<String>::new());
    let all: Vec<&str> = sc::MITIGATIONS
        .iter()
        .flat_map(|(_, bits)| bits.iter().map(|(_, n)| *n))
        .collect();
    assert!(all.contains(&sc::RENDERER_MUST_HAVE[0]));
}

#[test]
fn test_what_a_command_line_says() {
    let declared: Vec<String> = [NETWORK, STORAGE, "thoron.exe"]
        .iter()
        .map(|c| sc::declared(c))
        .collect();
    assert_eq!(declared, ["none", "service", ""]);
    assert!(sc::by_design("utility", NETWORK));
    assert!(sc::by_design("utility", "x --service-sandbox-type=none_and_elevated"));
    assert!(!sc::by_design("utility", STORAGE));
    assert!(!sc::by_design(
        "renderer",
        "x --type=renderer --service-sandbox-type=none"
    ));
    assert_eq!(
        sc::who(13, "utility", NETWORK),
        "utility 13 (network.mojom.NetworkService)"
    );
    assert_eq!(sc::who(15, "renderer", "x"), "renderer 15");
}

#[test]
#[cfg(windows)]
fn test_reads_this_process_from_windows() {
    let mine = sc::windows_facts(u64::from(std::process::id())).unwrap();
    // an ordinary process is not sandboxed
    assert!([Some(0x2000), Some(0x3000), Some(0x4000)].contains(&mine.integrity));
    assert!(!mine.appcontainer);
    assert!(mine.privileges > 0);
    assert!(!mine.mitigations.iter().any(|m| m == "win32k lockdown"));
    let level = sc::level(mine.integrity);
    let one = [proc(1, "renderer", "", mine)];
    assert_eq!(
        sc::windows_problems(&one)[0],
        format!("renderer 1 runs at {level} integrity (not sandboxed)")
    );
}

#[test]
fn test_the_sandbox_on_passes_every_witness() {
    assert_eq!(judge(&sandbox_on()), Found::default());
    assert_eq!(sc::WITNESSES, ["switch", "system", "pages"]);
    fn other(_: &[Proc]) -> Vec<String> {
        vec!["said by another system's rules".into()]
    }
    assert_eq!(
        sc::judge(&sandbox_on(), other).system,
        ["said by another system's rules"]
    );
    // SYSTEMS["nt"]: Windows' facts and rules
    #[cfg(windows)]
    {
        let system = sc::system().unwrap();
        assert_eq!(
            (system.rules)(&sandbox_off().procs),
            sc::windows_problems(&sandbox_off().procs)
        );
    }
}

#[test]
fn test_switch() {
    let mut seen = sandbox_on();
    seen.procs[5].cmd.push_str(" --no-sandbox --lang=en");
    assert_eq!(judge(&seen).switch, ["renderer 15 runs with --no-sandbox"]);
    seen.procs[5].cmd = "thoron.exe --type=renderer --no-sandbox-zygote".into();
    assert_eq!(judge(&seen).switch, Vec::<String>::new());
}

/// A change to one process's facts.
type Change = fn(&mut Facts);

#[test]
fn test_windows_on_a_renderer() {
    let cases: [(Change, &str); 6] = [
        (
            |f| f.integrity = Some(0x2000),
            "renderer 15 runs at Medium integrity (not sandboxed)",
        ),
        (
            |f| f.integrity = None,
            "renderer 15 runs at unknown integrity (not sandboxed)",
        ),
        (|f| f.restricted = false, "renderer 15: its token is not restricted"),
        (
            |f| f.privileges = 5,
            "renderer 15 holds 5 privileges, no fewer than the browser itself",
        ),
        (|f| f.in_job = false, "renderer 15 is in no job object"),
        (
            |f| f.mitigations = vec!["no extension points".into()],
            "renderer 15: win32k lockdown is off",
        ),
    ];
    for (change, said) in cases {
        let found = judge(&changed(15, change));
        assert_eq!(found.system, [said]);
        assert_eq!(found.switch, Vec::<String>::new());
    }
}

#[test]
fn test_windows_on_the_other_processes() {
    assert_eq!(
        judge(&changed(12, |f| f.integrity = Some(0x2000))).system,
        ["gpu 12 runs at Medium integrity (not sandboxed)"]
    );
    assert_eq!(
        judge(&changed(14, |f| f.restricted = false)).system,
        ["utility 14 (storage.mojom.StorageService): its token is not restricted"]
    );
    // only a renderer must be in a job, hold fewer privileges and have win32k shut off
    let loose = changed(12, |f| {
        f.in_job = false;
        f.privileges = 9;
        f.mitigations = Vec::new();
    });
    assert_eq!(judge(&loose).system, Vec::<String>::new());
    // an AppContainer does the work of a restricted token
    let boxed = changed(14, |f| {
        f.restricted = false;
        f.appcontainer = true;
        f.integrity = Some(0x1000);
    });
    assert_eq!(judge(&boxed).system, Vec::<String>::new());
    // the network service declares that it has no sandbox: named in the notes, not a problem
    assert_eq!(
        judge(&changed(13, |f| f.integrity = Some(0x3000))).system,
        Vec::<String>::new()
    );
}

#[test]
fn test_windows_could_not_look() {
    let mut seen = sandbox_on();
    seen.procs[5].facts = None;
    assert_eq!(
        judge(&seen).system,
        ["renderer 15: its security token could not be read"]
    );
    seen.procs.truncate(5);
    assert_eq!(
        judge(&seen).system,
        ["no renderer process found, so the sandbox could not be checked"]
    );
}

#[test]
fn test_pages() {
    let mut seen = sandbox_on();
    seen.rows[3].sandbox = "Not Sandboxed".into();
    seen.rows[3].rid = None;
    assert_eq!(judge(&seen).pages, ["chrome://sandbox: renderer 15 is not sandboxed"]);
    let mut seen = sandbox_on();
    seen.rows[2].sandbox = "Not Sandboxed".into();
    seen.rows[2].rid = None;
    assert_eq!(
        judge(&seen).pages,
        ["chrome://sandbox: utility 14 (storage.mojom.StorageService) is not sandboxed"]
    );
    assert_eq!(
        judge(&Seen {
            gpu: Some(false),
            ..sandbox_on()
        })
        .pages,
        ["chrome://gpu says the GPU process is not sandboxed"]
    );
    assert_eq!(
        judge(&Seen {
            gpu: None,
            ..sandbox_on()
        })
        .pages,
        ["chrome://gpu does not say whether the GPU process is sandboxed"]
    );
    assert_eq!(
        judge(&Seen {
            rows: Vec::new(),
            ..sandbox_on()
        })
        .pages,
        ["chrome://sandbox lists no process"]
    );
}

#[test]
fn test_pages_and_windows_must_agree() {
    let found = judge(&changed(15, |f| f.integrity = Some(0x1000)));
    assert_eq!(found.system, Vec::<String>::new()); // Low is below Medium
    assert_eq!(
        found.pages,
        ["renderer 15: chrome://sandbox says S-1-16-0 Untrusted, Windows says Low integrity"]
    );
    let mut seen = sandbox_on();
    seen.rows.truncate(3); // the page lists none of the renderers
    assert_eq!(
        judge(&seen).pages,
        ["no renderer is both in chrome://sandbox and in the process tree: nothing was compared"]
    );
    let mut late = sandbox_on();
    late.rows.truncate(4); // one renderer started after the page was read
    assert_eq!(judge(&late).pages, Vec::<String>::new());
}

fn missed(name: &str) -> String {
    format!("negative control: the {name} witness did not notice a browser started with --no-sandbox")
}

#[test]
fn test_negative_control() {
    let control = sandbox_off();
    let caught = judge(&control);
    let counts: Vec<usize> = sc::WITNESSES.iter().map(|name| caught.get(name).len()).collect();
    assert_eq!(counts, [5, 9, 4]);
    assert_eq!(sc::control_problems(&control, &caught), Vec::<String>::new());
    assert!(caught
        .system
        .contains(&"renderer 15 runs at Medium integrity (not sandboxed)".to_string()));
    assert!(caught
        .pages
        .contains(&"chrome://gpu says the GPU process is not sandboxed".to_string()));
    for name in sc::WITNESSES {
        assert_eq!(
            sc::control_problems(&control, &caught.with(name, Vec::new())),
            [missed(name)],
            "silent {name}"
        );
    }
    assert_eq!(sc::control_problems(&sandbox_on(), &judge(&sandbox_on())).len(), 3);
}

#[test]
fn test_negative_control_must_be_caught_for_the_right_reason() {
    // a control browser that showed no renderer: "no renderer found" is a report, not the control caught
    let mut empty = sandbox_off();
    empty.procs.truncate(4);
    let found = judge(&empty);
    assert!(!found.system.is_empty() && !found.pages.is_empty());
    assert_eq!(
        sc::control_problems(&empty, &found),
        [missed("system"), missed("pages")]
    );
    // reports about the GPU process alone do not show that an unsandboxed renderer is seen
    let control = sandbox_off();
    let found = judge(&control);
    let gpu_only = Found {
        system: found.system.iter().filter(|r| r.starts_with("gpu")).cloned().collect(),
        pages: found
            .pages
            .iter()
            .filter(|r| !r.contains("renderer"))
            .cloned()
            .collect(),
        ..found.clone()
    };
    assert_eq!(
        sc::control_problems(&control, &gpu_only),
        [missed("system"), missed("pages")]
    );
    // the system must name every renderer; the pages may have been read before the last one started
    let mut two = sandbox_off();
    two.procs
        .push(free(150, "renderer", "thoron.exe --type=renderer --no-sandbox", false));
    let found = judge(&two);
    assert_eq!(sc::control_problems(&two, &found), Vec::<String>::new());
    let about_15: Vec<String> = found
        .system
        .iter()
        .filter(|r| !r.starts_with("renderer 150"))
        .cloned()
        .collect();
    assert_eq!(
        sc::control_problems(&two, &found.with("system", about_15)),
        [missed("system")]
    );
}

#[test]
fn test_evidence_text() {
    let mut seen = sandbox_on();
    seen.procs[0].facts.as_mut().unwrap().integrity = Some(0x3000);
    assert_eq!(
        sc::notes(&seen),
        [
            "utility 13 (network.mojom.NetworkService) is not sandboxed by design (--service-sandbox-type=none)",
            "the browser itself runs at High integrity: it was started from an elevated shell"
        ]
    );
    assert_eq!(sc::notes(&sandbox_on()).len(), 1);
    let text = sc::describe("Sandbox on", &seen);
    assert!(text.starts_with("Sandbox on (Thoron/1.2.3)\n"));
    assert!(text.contains(
        "    renderer 15: Untrusted integrity, token restricted, 0 privileges, in a job; sandbox mitigations: \
         strict handle checks, win32k lockdown, no extension points, no child processes"
    ));
    assert!(text.contains(
        "    browser 10: High integrity, token not restricted, 5 privileges, in no job; sandbox mitigations: none"
    ));
    assert!(text.contains("    13 Utility Network Service: Not Sandboxed\n"));
    assert!(text.contains("    15 Renderer: Renderer, Lockdown, S-1-16-0 Untrusted\n"));
    assert!(text.contains("    features: NetworkServiceSandbox: off\n"));
    assert!(text.contains("  chrome://gpu shows: Sandboxed: true\n"));
    assert!(text.contains("  note: the browser itself runs"));
    let mut unread = seen.clone();
    unread.procs[5].facts = None;
    let bare = Seen {
        rows: Vec::new(),
        gpu: None,
        ..unread.clone()
    };
    assert!(sc::describe("x", &bare).contains("    renderer 15: token could not be read"));
    let barer = Seen {
        features: Vec::new(),
        ..bare
    };
    assert!(sc::describe("x", &barer)
        .contains("  chrome://sandbox shows:\n    nothing\n  chrome://gpu shows: Sandboxed: not said"));
}

/// What `run_with` gives: the problems, the text, what was said, and the switches each start was given.
type Ran = (Vec<String>, String, Vec<String>, Vec<Vec<String>>);

/// `sc.run()` with `observe` answering `seen` in turn: (problems, text, what was said, the switches each start
/// was given).
fn run_with(seen: Vec<Seen>, switches: &[&str]) -> Ran {
    let mut said = Vec::new();
    let mut started = Vec::new();
    let mut answers = seen.into_iter();
    let mut observe = |extra: &[String]| -> Result<Seen> {
        started.push(extra.to_vec());
        Ok(answers.next().unwrap())
    };
    let switches: Vec<String> = switches.iter().map(|s| s.to_string()).collect();
    let (problems, text) = sc::run(&mut observe, sc::windows_problems, &switches, &mut |line| {
        said.push(line.to_string())
    })
    .unwrap();
    (problems, text, said, started)
}

#[test]
fn test_sandbox_on_and_control_caught() {
    let (problems, text, said, started) = run_with(vec![sandbox_on(), sandbox_off(), isolation_off()], &[]);
    assert_eq!(problems, Vec::<String>::new());
    assert_eq!(
        started,
        [
            Vec::<String>::new(),
            vec!["--no-sandbox".to_string()],
            vec!["--disable-site-isolation-trials".to_string()]
        ]
    );
    let verdicts: Vec<&String> = said
        .iter()
        .filter(|l| l.starts_with("PASS") || l.starts_with("FAIL"))
        .collect();
    assert_eq!(
        verdicts,
        [
            "PASS  the browser's sandbox: no witness reports a problem",
            "PASS  negative control: switch 5 report(s), system 9 report(s), pages 4 report(s)",
            "PASS  site isolation: no witness reports a problem",
            "PASS  the V8 sandbox: no witness reports a problem",
            "PASS  site isolation's negative control: switch 3 report(s), system 1 report(s), pages 2 report(s)"
        ]
    );
    assert!(text.starts_with("Sandbox on (Thoron/1.2.3)\n"));
    assert!(text.contains("\n\nNegative control, started with --no-sandbox (Thoron/1.2.3)\n"));
    assert!(text.contains("\n\nNegative control, started with --disable-site-isolation-trials (Thoron/1.2.3)\n"));
    assert!(text.contains("every witness reported the browser started with --disable-site-isolation-trials."));
    assert!(text.ends_with("\n\nSITE ISOLATION: PASSED\nV8 SANDBOX: PASSED"));
}

#[test]
fn test_a_browser_without_its_sandbox_fails() {
    let (problems, text, said, _) = run_with(vec![sandbox_off(), sandbox_off(), isolation_off()], &[]);
    assert_eq!(problems.len(), 18);
    assert!(said.contains(&"FAIL  the browser's sandbox: 18 problem(s)".to_string()));
    assert!(text.ends_with(&format!(
        "{}\n\nSITE ISOLATION: PASSED\nV8 SANDBOX: PASSED",
        problems.join("\n")
    )));
}

#[test]
fn test_a_browser_without_site_isolation_or_v8_sandbox_fails() {
    let mut seen = isolation_off();
    seen.procs[5].facts.as_mut().unwrap().reserved = 8 * sc::GIB;
    let (problems, text, said, _) = run_with(vec![seen, sandbox_off(), isolation_off()], &[]);
    assert_eq!(
        problems,
        [
            "browser 10 runs with --disable-site-isolation-trials",
            "renderer 15 runs with --disable-site-isolation-trials",
            "renderer 16 runs with --disable-site-isolation-trials",
            "renderer 17 grew by 790 MiB, the memory of the test page and of its cross-site frame: they share one \
             process",
            "chrome://process-internals says the site isolation mode is \"Disabled\", not Site Per Process (full site \
             isolation)",
            "chrome://process-internals counts no out-of-process frame, though the test page holds a cross-site one",
            "renderer 15 holds no V8 sandbox: its longest reservation is 8 GiB, the sandbox and its guard regions \
             take 1376 GiB"
        ]
    );
    assert!(said.contains(&"PASS  the browser's sandbox: no witness reports a problem".to_string()));
    assert!(said.contains(&"FAIL  site isolation: 6 problem(s)".to_string()));
    assert!(said.contains(&"FAIL  the V8 sandbox: 1 problem(s)".to_string()));
    assert!(text.ends_with("\n\nSITE ISOLATION: FAILED\nV8 SANDBOX: FAILED"));
}

#[test]
fn test_a_site_isolation_control_that_is_not_caught_fails() {
    let (problems, text, said, _) = run_with(vec![sandbox_on(), sandbox_off(), sandbox_on()], &[]);
    let expected: Vec<String> = sc::WITNESSES.iter().map(|name| isolation_missed(name)).collect();
    assert_eq!(problems, expected);
    assert!(said.contains(
        &"FAIL  site isolation's negative control: switch 0 report(s), system 0 report(s), pages 0 report(s)"
            .to_string()
    ));
    assert!(text.ends_with("\n\nSITE ISOLATION: FAILED\nV8 SANDBOX: PASSED"));
}

#[test]
fn test_a_control_that_is_not_caught_fails() {
    let (problems, _, said, _) = run_with(vec![sandbox_on(), sandbox_on(), isolation_off()], &[]);
    let expected: Vec<String> = sc::WITNESSES.iter().map(|name| missed(name)).collect();
    assert_eq!(problems, expected);
    assert!(
        said.contains(&"FAIL  negative control: switch 0 report(s), system 0 report(s), pages 0 report(s)".to_string())
    );
}

#[test]
fn test_a_system_that_is_not_checked_yet_is_not_a_pass() {
    let tmp = Temp::new("sandbox");
    let work = tmp.0.join("never-made");
    let options = sc::Options {
        browser: "thoron.exe".into(),
        work: work.clone(),
        evidence: None,
        switches: Vec::new(),
    };
    let (mut out, mut err) = (Vec::new(), Vec::new());
    assert_eq!(sc::main(None, &options, &mut out, &mut err), 2);
    assert!(String::from_utf8(out).unwrap().contains("SANDBOX CHECK: NOT RUN"));
    assert!(!work.exists());
}

#[test]
fn test_a_weakened_browser_is_named() {
    let weak = changed(12, |f| {
        f.integrity = Some(0x2000);
        f.restricted = false;
    });
    let (problems, text, _, started) = run_with(vec![weak, sandbox_off(), isolation_off()], &["--disable-gpu-sandbox"]);
    assert_eq!(started[0], ["--disable-gpu-sandbox"]);
    assert!(text.starts_with("Started with --disable-gpu-sandbox (Thoron/1.2.3)\n"));
    assert_eq!(
        problems[..2],
        [
            "gpu 12 runs at Medium integrity (not sandboxed)",
            "gpu 12: its token is not restricted"
        ]
    );
}

/// chrome://sandbox's table read as Python 3.12's parse_rows read it, every shape a real page never gives
/// included (its answers recorded).
#[test]
fn test_a_table_of_any_shape_is_read_as_python_read_it() {
    use thoron_common::pyjson::json;
    let pids = |t: thoron_common::pyjson::Value| {
        sc::parse_table(&t)
            .map(|rows| rows.iter().map(|r| r.pid).collect::<Vec<_>>())
            .map_err(|e| e.line())
    };
    assert_eq!(pids(json!([[1, "Process"], ["5", "x"]])), Ok(vec![]));
    assert_eq!(pids(json!([["Process"], "12"])), Ok(vec![1]));
    assert_eq!(pids(json!([["Process", "Process"], ["1", "2"]])), Ok(vec![2]));
    assert_eq!(pids(json!([{"Process": 0}, ["1"]])), Ok(vec![1]));
    assert_eq!(pids(json!([["Process"], ["\u{ff11}"]])), Ok(vec![1]));
    assert_eq!(pids(json!([["Process"], ["5", "x"]])), Ok(vec![5]));
    assert_eq!(pids(json!([[], ["1"]])), Ok(vec![]));
    assert_eq!(pids(json!("ab")), Ok(vec![]));
    assert_eq!(
        pids(json!([["Process", "Type"], 5])),
        Err("TypeError: object of type 'int' has no len()".into())
    );
    assert_eq!(
        pids(json!(5)),
        Err("TypeError: 'int' object is not subscriptable".into())
    );
    assert_eq!(pids(json!([5])), Err("TypeError: 'int' object is not iterable".into()));
    assert_eq!(
        pids(json!([["Process"], [5]])),
        Err("AttributeError: 'int' object has no attribute 'isdigit'".into())
    );
    assert_eq!(
        pids(json!([["Integrity", "Process"], [1, "3"]])),
        Err("TypeError: expected string or bytes-like object, got 'int'".into())
    );
    assert_eq!(pids(json!([["Process"], {"a": 1}])), Err("KeyError: 0".into()));
    assert_eq!(pids(json!({"a": 1})), Err("KeyError: 0".into()));
}

// --- site isolation and the V8 sandbox (ROADMAP S.20) -------------------------------------------------------------

fn isolation_missed(name: &str) -> String {
    format!(
        "negative control: the {name} witness did not notice a browser started with --disable-site-isolation-trials"
    )
}

fn region(base: u64, size: u64, kind: u32) -> Region {
    Region {
        base,
        size,
        state: 0x2000, // MEM_RESERVE
        kind,
    }
}

#[test]
fn test_the_longest_reservation() {
    const MAPPED: u32 = 0x4_0000;
    let g = sc::GIB;
    // V8's sandbox as Windows lists it in a real renderer: placeholders side by side, split as they are used
    let sandbox = [
        region(0x200 * g, 64 * g, sc::MEM_PRIVATE),
        region(0x240 * g, 16 * g, sc::MEM_PRIVATE),
        region(0x250 * g, 1008 * g, sc::MEM_PRIVATE),
        region(0x640 * g, 288 * g, sc::MEM_PRIVATE),
    ];
    assert_eq!(sc::longest_reserved(&sandbox), sc::V8_SANDBOX_BYTES);
    assert_eq!(sc::gib(sc::V8_SANDBOX_BYTES), "1376 GiB");
    // the Control Flow Guard bitmap is mapped memory, larger still: it does not count
    let mut with_cfg = sandbox.to_vec();
    with_cfg.push(region(0x7df5_e114_0000, 2048 * g, MAPPED));
    assert_eq!(sc::longest_reserved(&with_cfg), sc::V8_SANDBOX_BYTES);
    // a gap, a free region or a mapped region breaks the run
    let mut broken = sandbox.to_vec();
    broken[2].base += 4096;
    assert_eq!(sc::longest_reserved(&broken), 1008 * g); // the moved region now touches neither neighbour
    let mut freed = sandbox.to_vec();
    freed[1].state = sc::MEM_FREE;
    assert_eq!(sc::longest_reserved(&freed), 1296 * g);
    let mut mapped = sandbox.to_vec();
    mapped[2].kind = MAPPED;
    assert_eq!(sc::longest_reserved(&mapped), 288 * g);
    // shared memory V8 put into its sandbox (an ArrayBuffer over shared memory): a small mapped view inside keeps
    // the run whole
    let mut shared = sandbox.to_vec();
    shared[2] = region(0x250 * g, 500 * g, sc::MEM_PRIVATE);
    shared.insert(3, region(0x250 * g + 500 * g, 2 * g, MAPPED));
    shared.insert(4, region(0x250 * g + 502 * g, 506 * g, sc::MEM_PRIVATE));
    assert_eq!(sc::longest_reserved(&shared), sc::V8_SANDBOX_BYTES);
    // but a mapped view never starts a run, and one larger than the limit ends it
    assert_eq!(sc::longest_reserved(&[region(0, 4 * g, MAPPED)]), 0);
    let mut big = shared.clone();
    big[3].size = sc::MAPPED_IN_RUN_MOST + g;
    big[4].base = big[3].base + big[3].size;
    assert!(sc::longest_reserved(&big) < sc::V8_SANDBOX_BYTES);
    assert_eq!(sc::longest_reserved(&[]), 0);
    // a region at the very top of the address space does not overflow
    assert_eq!(sc::longest_reserved(&[region(u64::MAX - 10, 11, sc::MEM_PRIVATE)]), 11);
}

#[test]
#[cfg(windows)]
fn test_reads_this_processs_address_space_from_windows() {
    // this test program runs no V8: its longest private reservation is far from a V8 sandbox, but not nothing
    let mine = sc::windows_facts(u64::from(std::process::id())).unwrap();
    assert!(mine.reserved > 0);
    assert!(mine.reserved < sc::V8_SANDBOX_BYTES);
}

#[test]
fn test_v8_sandbox() {
    assert_eq!(sc::v8_problems(&sandbox_on().procs), Vec::<String>::new());
    let partial = changed(15, |f| f.reserved = 8 * sc::GIB);
    assert_eq!(
        sc::v8_problems(&partial.procs),
        ["renderer 15 holds no V8 sandbox: its longest reservation is 8 GiB, the sandbox and its guard regions take \
          1376 GiB"]
    );
    let gpu = changed(12, |f| f.reserved = 2 * sc::V8_SANDBOX_BYTES);
    assert_eq!(
        sc::v8_problems(&gpu.procs),
        [
            "gpu 12 runs no JavaScript but holds a reservation of 2752 GiB: the V8 sandbox cannot be told from other \
          memory"
        ]
    );
    // only renderers and the GPU process are judged: the browser and the utilities may run V8 or not
    let other = changed(14, |f| f.reserved = 0);
    assert_eq!(sc::v8_problems(&other.procs), Vec::<String>::new());
    let mut unread = sandbox_on();
    unread.procs[5].facts = None;
    unread.procs[2].facts = None;
    assert_eq!(
        sc::v8_problems(&unread.procs),
        ["renderer 15: its address space could not be read"]
    );
    unread.procs.truncate(5);
    assert_eq!(
        sc::v8_problems(&unread.procs),
        ["no renderer process found, so the V8 sandbox could not be checked"]
    );
}

#[test]
fn test_site_isolation_switches() {
    assert_eq!(sc::isolation_switch_problems(&sandbox_on().procs), Vec::<String>::new());
    let mut seen = sandbox_on();
    seen.procs[0]
        .cmd
        .push_str(" --single-process --disable-site-isolation-for-policy");
    seen.procs[5].cmd.push_str(" --disable-site-isolation-trials-x");
    assert_eq!(
        sc::isolation_switch_problems(&seen.procs),
        [
            "browser 10 runs with --disable-site-isolation-for-policy",
            "browser 10 runs with --single-process"
        ]
    );
    assert!(sc::carries("a --no-sandbox", "--no-sandbox"));
    assert!(!sc::carries("a --no-sandbox-zygote", "--no-sandbox"));
}

#[test]
fn test_site_isolation_modes() {
    assert!(sc::full_isolation("Site Per Process"));
    assert!(sc::full_isolation("Site Per Process, Isolate Origins, COOP"));
    assert!(!sc::full_isolation("Site Per Process (Ads Excluded)"));
    assert!(!sc::full_isolation("Isolate Origins, COOP"));
    assert!(!sc::full_isolation("Disabled"));
    assert!(!sc::full_isolation(""));
    assert_eq!(sc::isolation_modes(" a,, b "), ["a", "b"]);
}

#[test]
fn test_site_isolation_pages() {
    assert_eq!(sc::isolation_page_problems(&isolated()), Vec::<String>::new());
    let ads = Isolation {
        mode: Some("Site Per Process (Ads Excluded)".into()),
        ..isolated()
    };
    assert_eq!(
        sc::isolation_page_problems(&ads),
        [
            "chrome://process-internals says the site isolation mode is \"Site Per Process (Ads Excluded)\", not Site \
          Per Process (full site isolation)"
        ]
    );
    assert_eq!(
        sc::isolation_page_problems(&Isolation::default()),
        [
            "chrome://process-internals does not say the site isolation mode",
            "chrome://process-internals does not say how many out-of-process frames there are"
        ]
    );
}

#[test]
fn test_site_isolation_from_windows_memory() {
    assert_eq!(sc::isolation_system_problems(&isolated()), Vec::<String>::new());
    let shared = |grown: Vec<(u64, i64)>| sc::isolation_system_problems(&Isolation { grown, ..isolated() });
    assert_eq!(
        shared(vec![(15, MIB), (17, 790 * MIB)]),
        ["renderer 17 grew by 790 MiB, the memory of the test page and of its cross-site frame: they share one process"]
    );
    assert_eq!(
        shared(vec![(15, 20 * MIB)]),
        ["no renderer grew by the 512 MiB the test page's cross-site frame filled: site isolation could not be checked"]
    );
    assert_eq!(shared(Vec::new()), shared(vec![(15, 20 * MIB)]));
    assert_eq!(
        shared(vec![(17, 520 * MIB), (18, 40 * MIB)]),
        [
            "no renderer but 17 (the cross-site frame's) grew by the 256 MiB the test page filled: the page's own \
          process was not seen"
        ]
    );
    // a renderer that shrank does not count
    assert_eq!(
        shared(vec![(17, 520 * MIB), (18, -300 * MIB), (19, 260 * MIB)]),
        Vec::<String>::new()
    );
    assert_eq!(
        sc::growth(&[(15, 100), (16, 50)], &[(15, 160), (17, 30)]),
        [(15, 60), (17, 30)]
    );
}

#[test]
fn test_site_isolation_control() {
    let found = sc::judge_isolation(&isolation_off());
    assert_eq!(sc::isolation_control_problems(&found), Vec::<String>::new());
    assert_eq!(sc::judge_isolation(&sandbox_on()), Found::default());
    for name in sc::WITNESSES {
        assert_eq!(
            sc::isolation_control_problems(&found.with(name, Vec::new())),
            [isolation_missed(name)],
            "silent {name}"
        );
    }
    // seeing nothing is not catching the control
    let mut blind = isolation_off();
    blind.isolation = Isolation::default();
    assert_eq!(
        sc::isolation_control_problems(&sc::judge_isolation(&blind)),
        [isolation_missed("system"), isolation_missed("pages")]
    );
}

#[test]
fn test_runtime_evidence_text() {
    let text = sc::describe("Sandbox on", &sandbox_on());
    assert!(text.contains(
        "  site isolation:\n    chrome://process-internals shows: mode \"Site Per Process, Origin Keyed Processes \
         by Default\", out-of-process frames 1\n    Windows: while the page filled 256 MiB and its cross-site frame \
         512 MiB, grew: renderer 17 by 300 MiB, renderer 18 by 530 MiB\n"
    ));
    assert!(text.contains(
        "  V8 sandbox (the longest reservation of private address space, Windows):\n    gpu 12: 32 GiB\n    \
         renderer 15: 1376 GiB\n    renderer 16: 1376 GiB"
    ));
    let mut bare = sandbox_on();
    bare.isolation = Isolation::default();
    bare.procs[5].facts = None;
    let text = sc::describe("x", &bare);
    assert!(text.contains("mode not said, out-of-process frames not said\n"));
    assert!(text.contains("no renderer grew\n"));
    assert!(text.contains("    renderer 15: not read\n"));
}

/// ROADMAP Q.16: the evidence file names the binary that ran, after what was seen and before the verdict, and the
/// release's sandbox gate still reads it from its first line.
#[test]
fn test_the_evidence_file_names_the_binary_that_ran() {
    let text = "Sandbox on (Thoron/158.0.8127.3000)\nSITE ISOLATION: PASSED\nV8 SANDBOX: PASSED";
    let file = sc::evidence_file(text, &"cd".repeat(32), "SANDBOX CHECK: PASSED");
    assert_eq!(
        file,
        format!("{text}\n\nbinary_sha256: {}\nSANDBOX CHECK: PASSED\n", "cd".repeat(32))
    );
    assert_eq!(thoron_release::release::evidence_binary(&file), Some("cd".repeat(32)));
    let temp = Temp::new("sandbox-evidence");
    let path = temp.0.join("sandbox.txt");
    std::fs::write(&path, &file).unwrap();
    assert_eq!(
        thoron_release::release::sandbox_evidence_problems(Some(&path), "158.0.8127.3000", "win").unwrap(),
        Vec::<String>::new()
    );
    assert!(sc::evidence_file(text, "", "SANDBOX CHECK: FAILED (1 problem(s))").contains("\nbinary_sha256: unknown\n"));
}
