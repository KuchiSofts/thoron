// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! `thoron-qa-adblock-lists windows-security-check`: Windows Security prompts brought to the front, checked offline
//! (ROADMAP P5.74). Windows only. No real prompt is opened: a stand-in window of the same kind (the window class
//! Windows uses, "Credential Dialog Xaml Host") is opened behind a test browser's window, off the screen, without
//! taking the focus, and an ordinary window the same way; the stand-in must be brought above the browser's window, the
//! ordinary one left where it was. The command line: [`crate::texts::WINDOWS_SECURITY_DOC`].

use std::io::Write;
use std::path::Path;

pub const PROMPT_CLASS: &str = "Credential Dialog Xaml Host";
pub const OTHER_CLASS: &str = "Thoron Check Ordinary Window";
pub const SETTLE_S: f64 = 4.0;
pub const WAIT_S: f64 = 1.5;

/// `order.get(key)`.
fn place(order: &[(String, i64)], key: &str) -> Option<i64> {
    order.iter().find(|(k, _)| k == key).map(|(_, v)| *v)
}

/// `order`: the place of each window from the top (0 is in front): "browser", "prompt" and "other".
pub fn zorder_problems(order: &[(String, i64)]) -> Vec<String> {
    let (Some(prompt), Some(browser)) = (place(order, "prompt"), place(order, "browser")) else {
        return vec!["front: the windows were not found".into()];
    };
    let mut out = Vec::new();
    if prompt > browser {
        out.push("front: the stand-in Windows Security window stayed behind the browser's window".into());
    }
    if place(order, "other").is_some_and(|other| other < browser) {
        out.push("others: an ordinary window was brought in front of the browser's window too".into());
    }
    out
}

/// `repr()` of the places, as the dict Python printed: `{'prompt': 3, 'browser': 7}`.
pub fn repr_order(order: &[(String, i64)]) -> String {
    let parts: Vec<String> = order
        .iter()
        .map(|(k, v)| format!("{}: {v}", thoron_common::python::repr(k)))
        .collect();
    format!("{{{}}}", parts.join(", "))
}

/// The browser's command line: a real window, off the screen.
pub fn launch_command(browser: &Path, profile: &Path) -> Vec<String> {
    vec![
        browser.display().to_string(),
        format!("--user-data-dir={}", profile.display()),
        "--no-first-run".into(),
        "--no-default-browser-check".into(),
        "--disable-background-networking".into(),
        "--disable-component-update".into(),
        "--host-resolver-rules=MAP * ~NOTFOUND".into(),
        // off the screen: the check needs a real window, not the person's attention
        "--window-position=-4000,-4000".into(),
        "--window-size=900,600".into(),
        "about:blank".into(),
    ]
}

#[cfg(windows)]
mod windows {
    use super::*;
    use std::process::Command;
    use std::sync::mpsc;
    use std::thread::JoinHandle;
    use std::time::Duration;

    use thoron_qa::error::Result;
    use thoron_qa::win::{self, Hwnd};
    use thoron_qa::{bench, files, process, py};

    use crate::common::{self, Steps};

    type WndProc = unsafe extern "system" fn(Hwnd, u32, usize, isize) -> isize;

    #[repr(C)]
    struct WndClass {
        style: u32,
        wnd_proc: WndProc,
        cls_extra: i32,
        wnd_extra: i32,
        instance: isize,
        icon: isize,
        cursor: isize,
        background: isize,
        menu_name: *const u16,
        class_name: *const u16,
    }

    #[repr(C)]
    struct Msg {
        hwnd: Hwnd,
        message: u32,
        wparam: usize,
        lparam: isize,
        time: u32,
        x: i32,
        y: i32,
        private: u32,
    }

    #[link(name = "user32")]
    extern "system" {
        fn DefWindowProcW(hwnd: Hwnd, message: u32, wparam: usize, lparam: isize) -> isize;
        fn RegisterClassW(class: *const WndClass) -> u16;
        fn CreateWindowExW(
            ex_style: u32,
            class: *const u16,
            title: *const u16,
            style: u32,
            x: i32,
            y: i32,
            w: i32,
            h: i32,
            parent: Hwnd,
            menu: isize,
            instance: isize,
            param: *mut core::ffi::c_void,
        ) -> Hwnd;
        fn SetWindowPos(hwnd: Hwnd, after: Hwnd, x: i32, y: i32, w: i32, h: i32, flags: u32) -> i32;
        fn ShowWindow(hwnd: Hwnd, show: i32) -> i32;
        fn GetMessageW(msg: *mut Msg, hwnd: Hwnd, first: u32, last: u32) -> i32;
        fn TranslateMessage(msg: *const Msg) -> i32;
        fn DispatchMessageW(msg: *const Msg) -> isize;
        fn DestroyWindow(hwnd: Hwnd) -> i32;
        fn PostThreadMessageW(thread: u32, message: u32, wparam: usize, lparam: isize) -> i32;
        fn GetTopWindow(hwnd: Hwnd) -> Hwnd;
        fn GetWindow(hwnd: Hwnd, command: u32) -> Hwnd;
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn GetModuleHandleW(name: *const u16) -> isize;
        fn GetCurrentThreadId() -> u32;
    }

    unsafe extern "system" fn window_proc(hwnd: Hwnd, message: u32, wparam: usize, lparam: isize) -> isize {
        // SAFETY: the arguments are the ones Windows passed for this window.
        unsafe { DefWindowProcW(hwnd, message, wparam, lparam) }
    }

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain([0]).collect()
    }

    /// The two windows, made and served by a thread of their own (a window's thread must answer its messages).
    pub struct Windows {
        pub handles: Vec<(String, Hwnd)>,
        thread_id: u32,
        thread: Option<JoinHandle<()>>,
    }

    impl Windows {
        /// Made right behind `below`, shown there without the focus; waits up to 10 s for them.
        pub fn start(below: Hwnd, rect: (i32, i32, i32, i32)) -> Windows {
            let (tx, rx) = mpsc::channel();
            let thread = std::thread::spawn(move || {
                let (x, y, w, h) = rect;
                // SAFETY: a plain call; None asks for this program's own module.
                let instance = unsafe { GetModuleHandleW(std::ptr::null()) };
                let title = wide("Thoron check");
                let mut names = Vec::new();
                let mut handles = Vec::new();
                for (key, name) in [("prompt", PROMPT_CLASS), ("other", OTHER_CLASS)] {
                    names.push(wide(name));
                    let class_name = names.last().expect("just added").as_ptr();
                    let class = WndClass {
                        style: 0,
                        wnd_proc: window_proc,
                        cls_extra: 0,
                        wnd_extra: 0,
                        instance,
                        icon: 0,
                        cursor: 0,
                        background: 0,
                        menu_name: std::ptr::null(),
                        class_name,
                    };
                    // SAFETY: the class and its name live until the windows are gone (the end of this thread);
                    // WS_POPUP, hidden; WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE: no taskbar button, never the focus.
                    let hwnd = unsafe {
                        RegisterClassW(&class);
                        CreateWindowExW(
                            0x0000_0080 | 0x0800_0000,
                            class_name,
                            title.as_ptr(),
                            0x8000_0000,
                            x + 40,
                            y + 40,
                            w / 2,
                            h / 2,
                            0,
                            0,
                            instance,
                            std::ptr::null_mut(),
                        )
                    };
                    // right behind the browser's window, then shown there without the focus
                    // SAFETY: plain values for a window of this thread.
                    unsafe {
                        SetWindowPos(hwnd, below, 0, 0, 0, 0, 0x0001 | 0x0002 | 0x0010);
                        ShowWindow(hwnd, 4); // SW_SHOWNOACTIVATE
                    }
                    handles.push((key.to_string(), hwnd));
                }
                // SAFETY: a plain call.
                let thread_id = unsafe { GetCurrentThreadId() };
                let _ = tx.send((handles.clone(), thread_id));
                let mut msg = Msg {
                    hwnd: 0,
                    message: 0,
                    wparam: 0,
                    lparam: 0,
                    time: 0,
                    x: 0,
                    y: 0,
                    private: 0,
                };
                // SAFETY: `msg` is a MSG (and a little more) that each call fills in.
                unsafe {
                    while GetMessageW(&mut msg, 0, 0, 0) > 0 {
                        TranslateMessage(&msg);
                        DispatchMessageW(&msg);
                    }
                    for (_, hwnd) in &handles {
                        DestroyWindow(*hwnd);
                    }
                }
                drop(names);
            });
            let (handles, thread_id) = rx.recv_timeout(Duration::from_secs(10)).unwrap_or_default();
            Windows {
                handles,
                thread_id,
                thread: Some(thread),
            }
        }

        /// WM_QUIT to the windows' thread, which closes them; waits up to 5 s for it.
        pub fn stop(&mut self) {
            // SAFETY: plain values.
            unsafe {
                PostThreadMessageW(self.thread_id, 0x0012, 0, 0);
            }
            if let Some(thread) = self.thread.take() {
                let end = py::monotonic() + 5.0;
                while !thread.is_finished() && py::monotonic() < end {
                    py::sleep(0.01);
                }
                if thread.is_finished() {
                    let _ = thread.join();
                }
            }
        }
    }

    /// Each window's place among all the top-level windows, from the top, in the order they were met.
    pub fn zorder(handles: &[(String, Hwnd)]) -> Vec<(String, i64)> {
        let mut found: Vec<(String, i64)> = Vec::new();
        let mut at = 0;
        // SAFETY: plain calls that walk the windows from the top.
        let mut hwnd = unsafe { GetTopWindow(0) };
        while hwnd != 0 && found.len() < handles.len() {
            if let Some((key, _)) = handles.iter().find(|(_, h)| *h == hwnd) {
                if !found.iter().any(|(k, _)| k == key) {
                    found.push((key.clone(), at));
                }
            }
            // SAFETY: GW_HWNDNEXT of a window handle.
            hwnd = unsafe { GetWindow(hwnd, 2) };
            at += 1;
        }
        found
    }

    pub fn run(browser: &Path, work: &Path, out: &mut dyn Write) -> Result<Vec<String>> {
        let profile = common::mkdtemp("winsec-", work)?;
        let proc = bench::spawn(&launch_command(browser, &profile), false)?;
        let mut report = Steps::new(out);
        let result = (|| -> Result<Vec<String>> {
            py::sleep(SETTLE_S);
            let main = win::browser_windows(proc.pid());
            let Some(first) = main.first() else {
                return Ok(vec!["front: the test browser opened no window".into()]);
            };
            let r = win::window_rect(*first);
            let mut windows = Windows::start(*first, (r.left, r.top, r.width(), r.height()));
            py::sleep(WAIT_S);
            let mut handles = windows.handles.clone();
            handles.push(("browser".into(), *first));
            let order = zorder(&handles);
            let found = zorder_problems(&order);
            for step in ["front", "others"] {
                let mine: Vec<String> = found
                    .iter()
                    .filter(|f| f.starts_with(&format!("{step}:")))
                    .cloned()
                    .collect();
                report.say(&format!(
                    "{}  {step}: places from the top {}",
                    common::verdict(&mine),
                    repr_order(&order)
                ));
            }
            windows.stop();
            Ok(found)
        })();
        let _ = process::run(
            Command::new("taskkill").args(["/T", "/F", "/PID", &proc.pid().to_string()]),
            None,
        );
        py::sleep(2.0);
        files::rmtree(&profile);
        result
    }
}

/// `main()` after its command line: the exit status.
pub fn main(browser: &Path, work: &Path, out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    #[cfg(windows)]
    {
        if let Err(e) = crate::common::make_work(work) {
            return crate::common::crashed(&e, err);
        }
        match windows::run(&thoron_common::paths::resolve(browser), work, out) {
            Ok(problems) => crate::common::finish(out, &problems, "WINDOWS SECURITY CHECK"),
            Err(e) => crate::common::crashed(&e, err),
        }
    }
    #[cfg(not(windows))]
    {
        let _ = (browser, work, err);
        let _ = writeln!(out, "WINDOWS SECURITY CHECK: does not apply (Windows only)");
        0
    }
}
