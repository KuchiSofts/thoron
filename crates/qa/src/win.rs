// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The test browser's own windows on Windows, one copy of what several checks wrote for themselves: its visible
//! top-level windows (`adblock-icon-check`, `ui-look-check`, `portable-passphrase-check`), a picture of one
//! of them as it draws itself (PrintWindow, never the screen: only a window of the process asked for is taken),
//! clicks and keys posted to a window (the real mouse and keyboard are never used), the controls of a dialog,
//! and UI Automation (the toolbar's buttons, a menu's items, a button pressed by its name: [`crate::uia`], run on
//! the real desktop with the time limit the PowerShell scripts that did it had).

use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::Duration;

use thoron_common::pyjson::Value;

use crate::error::{Error, Result};
use crate::py;
use crate::uia::{self, com::ComDesktop};

pub type Hwnd = isize;

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl Rect {
    pub fn width(&self) -> i32 {
        self.right - self.left
    }

    pub fn height(&self) -> i32 {
        self.bottom - self.top
    }
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Point {
    x: i32,
    y: i32,
}

#[repr(C)]
struct BitmapInfoHeader {
    size: u32,
    width: i32,
    height: i32,
    planes: u16,
    bits: u16,
    compression: u32,
    image: u32,
    xppm: i32,
    yppm: i32,
    used: u32,
    important: u32,
}

type EnumProc = unsafe extern "system" fn(Hwnd, isize) -> i32;

#[link(name = "user32")]
extern "system" {
    fn EnumWindows(each: EnumProc, lparam: isize) -> i32;
    fn GetWindowThreadProcessId(hwnd: Hwnd, pid: *mut u32) -> u32;
    fn IsWindowVisible(hwnd: Hwnd) -> i32;
    fn GetClassNameW(hwnd: Hwnd, name: *mut u16, size: i32) -> i32;
    fn GetWindowRect(hwnd: Hwnd, rect: *mut Rect) -> i32;
    fn GetWindowLongW(hwnd: Hwnd, index: i32) -> i32;
    fn SetProcessDpiAwarenessContext(value: isize) -> i32;
    fn ScreenToClient(hwnd: Hwnd, point: *mut Point) -> i32;
    fn PostMessageW(hwnd: Hwnd, message: u32, wparam: usize, lparam: isize) -> i32;
    fn SendMessageW(hwnd: Hwnd, message: u32, wparam: usize, lparam: isize) -> isize;
    fn SendMessageTimeoutW(
        hwnd: Hwnd,
        message: u32,
        wparam: usize,
        lparam: isize,
        flags: u32,
        timeout_ms: u32,
        result: *mut usize,
    ) -> isize;
    fn GetDlgItem(dialog: Hwnd, item: i32) -> Hwnd;
    fn GetWindowDC(hwnd: Hwnd) -> isize;
    fn ReleaseDC(hwnd: Hwnd, dc: isize) -> i32;
    fn PrintWindow(hwnd: Hwnd, dc: isize, flags: u32) -> i32;
}

#[link(name = "shell32")]
extern "system" {
    fn SHGetFolderPathW(hwnd: Hwnd, csidl: i32, token: isize, flags: u32, path: *mut u16) -> i32;
}

/// The signed-in person's desktop folder, for [`shell_folder`].
pub const CSIDL_DESKTOPDIRECTORY: i32 = 0x10;
/// The signed-in person's Start menu programs folder, for [`shell_folder`].
pub const CSIDL_PROGRAMS: i32 = 0x02;

/// A folder of the signed-in person by its CSIDL (where Windows really keeps it, a desktop moved elsewhere
/// included), or None.
pub fn shell_folder(csidl: i32) -> Option<std::path::PathBuf> {
    let mut path = [0u16; 260];
    // SAFETY: the buffer holds MAX_PATH characters, as the call requires.
    let hr = unsafe { SHGetFolderPathW(0, csidl, 0, 0, path.as_mut_ptr()) };
    if hr != 0 {
        return None;
    }
    let n = path.iter().position(|&c| c == 0).unwrap_or(path.len());
    Some(std::path::PathBuf::from(String::from_utf16_lossy(&path[..n])))
}

#[link(name = "gdi32")]
extern "system" {
    fn CreateCompatibleDC(dc: isize) -> isize;
    fn CreateCompatibleBitmap(dc: isize, width: i32, height: i32) -> isize;
    fn SelectObject(dc: isize, object: isize) -> isize;
    fn GetDIBits(
        dc: isize,
        bitmap: isize,
        start: u32,
        lines: u32,
        bits: *mut u8,
        info: *mut BitmapInfoHeader,
        usage: u32,
    ) -> i32;
    fn DeleteObject(object: isize) -> i32;
    fn DeleteDC(dc: isize) -> i32;
}

pub const WM_SETTEXT: u32 = 0x000c;
pub const WM_GETTEXT: u32 = 0x000d;
pub const WM_GETTEXTLENGTH: u32 = 0x000e;
pub const WM_CHAR: u32 = 0x0102;
pub const WM_COMMAND: u32 = 0x0111;
const WM_KEYDOWN: u32 = 0x0100;
const WM_KEYUP: u32 = 0x0101;
const VK_ESCAPE: usize = 0x1B;
pub const WM_MOUSEMOVE: u32 = 0x0200;
pub const WM_LBUTTONDOWN: u32 = 0x0201;
pub const WM_LBUTTONUP: u32 = 0x0202;
pub const MK_LBUTTON: usize = 0x0001;
pub const WM_CLOSE: u32 = 0x0010;
pub const WM_NCHITTEST: u32 = 0x0084;
/// [`hit_test`]'s answer of a window that lets the press through, to the window of its thread under it.
pub const HTTRANSPARENT: i64 = -1;
const SMTO_ABORTIFHUNG: u32 = 0x0002;
const GWL_EXSTYLE: i32 = -20;
const WS_EX_TRANSPARENT: i32 = 0x20;
const PW_RENDERFULLCONTENT: u32 = 2;

unsafe extern "system" fn collect(hwnd: Hwnd, found: isize) -> i32 {
    // SAFETY: `found` is the address of the Vec that top_level_windows() lends EnumWindows for the call.
    let found = unsafe { &mut *(found as *mut Vec<Hwnd>) };
    found.push(hwnd);
    1
}

/// Every top-level window, in the order Windows lists them.
pub fn top_level_windows() -> Vec<Hwnd> {
    let mut found: Vec<Hwnd> = Vec::new();
    // SAFETY: the callback only pushes into `found`, which lives until EnumWindows has returned.
    unsafe {
        EnumWindows(collect, &mut found as *mut Vec<Hwnd> as isize);
    }
    found
}

/// The process a window belongs to.
pub fn window_pid(hwnd: Hwnd) -> u32 {
    let mut pid = 0u32;
    // SAFETY: `pid` is a valid place for the answer; a window that is gone gives 0.
    unsafe {
        GetWindowThreadProcessId(hwnd, &mut pid);
    }
    pid
}

pub fn is_visible(hwnd: Hwnd) -> bool {
    // SAFETY: plain call on a window handle; a handle that is gone gives false.
    unsafe { IsWindowVisible(hwnd) != 0 }
}

/// Whether a window never takes the mouse (WS_EX_TRANSPARENT), as Chromium's status bubble and tooltips do.
pub fn ignores_mouse(hwnd: Hwnd) -> bool {
    // SAFETY: plain call on a window handle; a handle that is gone gives 0.
    unsafe { GetWindowLongW(hwnd, GWL_EXSTYLE) & WS_EX_TRANSPARENT != 0 }
}

/// Per monitor v2: this process sees real pixels everywhere, as the browser and UI Automation do.
pub fn dpi_aware() {
    // SAFETY: a plain call with a constant (DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2); it fails harmlessly
    // when the process has its awareness already.
    unsafe {
        SetProcessDpiAwarenessContext(-4);
    }
}

/// A window's class name (up to 63 characters, as the checks read it).
pub fn class_name(hwnd: Hwnd) -> String {
    let mut name = [0u16; 64];
    // SAFETY: the buffer and its size in characters are passed together.
    let n = unsafe { GetClassNameW(hwnd, name.as_mut_ptr(), name.len() as i32) };
    String::from_utf16_lossy(&name[..n.max(0) as usize])
}

/// Where a window is on the screen.
pub fn window_rect(hwnd: Hwnd) -> Rect {
    let mut rect = Rect::default();
    // SAFETY: `rect` is a valid RECT for the answer.
    unsafe {
        GetWindowRect(hwnd, &mut rect);
    }
    rect
}

/// The visible top-level windows of process `pid`, in the order Windows lists them; only those of class `class`
/// when one is given ("Chrome_WidgetWin_1": the browser's window and its menus; "#32770": a dialog).
pub fn windows_of_class(pid: u32, class: Option<&str>) -> Vec<Hwnd> {
    top_level_windows()
        .into_iter()
        .filter(|hwnd| window_pid(*hwnd) == pid && is_visible(*hwnd))
        .filter(|hwnd| class.is_none_or(|class| class_name(*hwnd) == class))
        .collect()
}

/// The browser's visible top-level windows (class Chrome_WidgetWin_1): its window, and a menu while it shows.
pub fn browser_windows(pid: u32) -> Vec<Hwnd> {
    windows_of_class(pid, Some("Chrome_WidgetWin_1"))
}

/// The visible dialogs (class #32770) of process `pid`.
pub fn dialogs(pid: u32) -> Vec<Hwnd> {
    windows_of_class(pid, Some("#32770"))
}

/// The visible top-level windows of process `pid` with where they are on the screen, the largest first.
pub fn windows_of(pid: u32) -> Vec<(Hwnd, Rect)> {
    let mut found: Vec<(i64, Hwnd, Rect)> = windows_of_class(pid, None)
        .into_iter()
        .map(|hwnd| {
            let r = window_rect(hwnd);
            (r.width() as i64 * r.height() as i64, hwnd, r)
        })
        .collect();
    // as Python sorts the tuples (area, hwnd, rectangle) from the largest
    found.sort_by_key(|a| std::cmp::Reverse((a.0, a.1, (a.2.left, a.2.top, a.2.right, a.2.bottom))));
    found.into_iter().map(|(_, hwnd, r)| (hwnd, r)).collect()
}

/// A window's picture.
pub struct Capture {
    /// Where the window was on the screen.
    pub left: i32,
    pub top: i32,
    pub w: u32,
    pub h: u32,
    /// BGRA, the top row first.
    pub data: Vec<u8>,
}

impl Capture {
    /// The pixel at (x, y) as (r, g, b).
    pub fn rgb(&self, x: u32, y: u32) -> (u8, u8, u8) {
        let i = ((y * self.w + x) * 4) as usize;
        (self.data[i + 2], self.data[i + 1], self.data[i])
    }

    /// The picture as RGB, the top row first.
    pub fn to_rgb(&self) -> Vec<u8> {
        self.data.chunks_exact(4).flat_map(|p| [p[2], p[1], p[0]]).collect()
    }
}

/// The window `hwnd` as it draws itself (PrintWindow with its full content, also off the screen), only when it
/// is a window of process `pid`: the screen itself, and any other program's window, is never taken.
pub fn capture(pid: u32, hwnd: Hwnd) -> Result<Capture> {
    if window_pid(hwnd) != pid || pid == 0 {
        return Err(Error::Value(format!("window {hwnd} is not one of process {pid}")));
    }
    let r = window_rect(hwnd);
    let (w, h) = (r.width(), r.height());
    if w <= 0 || h <= 0 {
        return Err(Error::Value(format!("window {hwnd} has no size")));
    }
    let mut data = vec![0u8; w as usize * h as usize * 4];
    // SAFETY: every handle made here is released before the block ends; GetDIBits writes at most h rows of w
    // 32-bit pixels, which is the size of `data`, as the header asks (negative height: the top row first).
    let printed = unsafe {
        let window_dc = GetWindowDC(hwnd);
        let memory_dc = CreateCompatibleDC(window_dc);
        let bitmap = CreateCompatibleBitmap(window_dc, w, h);
        let old = SelectObject(memory_dc, bitmap);
        let printed = PrintWindow(hwnd, memory_dc, PW_RENDERFULLCONTENT);
        let mut header = BitmapInfoHeader {
            size: std::mem::size_of::<BitmapInfoHeader>() as u32,
            width: w,
            height: -h,
            planes: 1,
            bits: 32,
            compression: 0,
            image: 0,
            xppm: 0,
            yppm: 0,
            used: 0,
            important: 0,
        };
        if printed != 0 {
            GetDIBits(memory_dc, bitmap, 0, h as u32, data.as_mut_ptr(), &mut header, 0);
        }
        SelectObject(memory_dc, old);
        DeleteObject(bitmap);
        DeleteDC(memory_dc);
        ReleaseDC(hwnd, window_dc);
        printed
    };
    if printed == 0 {
        return Err(Error::Os(format!("PrintWindow could not draw window {hwnd}")));
    }
    Ok(Capture {
        left: r.left,
        top: r.top,
        w: w as u32,
        h: h as u32,
        data,
    })
}

/// The LPARAM of a mouse message at a point of the window's client area.
fn mouse_lparam(x: i32, y: i32) -> isize {
    ((y as isize) << 16) | ((x & 0xffff) as isize)
}

/// A mouse message posted to `hwnd` at a point on the screen; the real mouse is not moved.
pub fn post_mouse(hwnd: Hwnd, message: u32, keys: usize, x: i32, y: i32) {
    let mut point = Point { x, y };
    // SAFETY: `point` is a valid POINT; PostMessageW copies its arguments.
    unsafe {
        ScreenToClient(hwnd, &mut point);
        PostMessageW(hwnd, message, keys, mouse_lparam(point.x, point.y));
    }
}

/// What a click sends to the window, at a point on the screen: move, left down, left up, 60 ms apart; the real
/// mouse is not moved.
pub fn click(hwnd: Hwnd, x: i32, y: i32) {
    for (message, keys) in [(WM_MOUSEMOVE, 0), (WM_LBUTTONDOWN, MK_LBUTTON), (WM_LBUTTONUP, 0)] {
        post_mouse(hwnd, message, keys, x, y);
        py::sleep(0.06);
    }
}

/// What `hwnd` answers Windows asking what is at a point on the screen (WM_NCHITTEST): 1 (HTCLIENT) where a press
/// goes to the window's own content, 2 (HTCAPTION) on its title bar, which a press drags, -1 ([`HTTRANSPARENT`])
/// where a press goes through it, 0 (HTNOWHERE) also when it did not answer within 5 s. The real mouse is not moved.
pub fn hit_test(hwnd: Hwnd, x: i32, y: i32) -> i64 {
    let mut result = 0usize;
    // SAFETY: `result` is a valid usize the call writes the answer into; the message carries no pointer.
    let sent = unsafe {
        SendMessageTimeoutW(
            hwnd,
            WM_NCHITTEST,
            0,
            mouse_lparam(x, y),
            SMTO_ABORTIFHUNG,
            5000,
            &mut result,
        )
    };
    if sent == 0 {
        return 0;
    }
    // the answer is a small signed number (HTERROR is -2)
    result as isize as i64
}

/// A command of the browser's own menus (its number in chrome/app/chrome_command_ids.h) sent to its window, as a
/// menu sends it: it needs neither the focus nor the real keyboard.
pub fn command(hwnd: Hwnd, id: u16) {
    // SAFETY: PostMessageW copies its arguments.
    unsafe {
        PostMessageW(hwnd, WM_COMMAND, usize::from(id), 0);
    }
}

/// Esc sent to `hwnd`, which closes the menu it has open; the real keyboard is not used.
pub fn escape(hwnd: Hwnd) {
    // SAFETY: PostMessageW copies its arguments; the numbers are those a real Esc brings (one press, scan code 1).
    unsafe {
        PostMessageW(hwnd, WM_KEYDOWN, VK_ESCAPE, 0x0001_0001);
        PostMessageW(hwnd, WM_KEYUP, VK_ESCAPE, 0xC001_0001_u32 as i32 as isize);
    }
}

/// `hwnd` asked to close, as its close button does; the real mouse is not moved.
pub fn close(hwnd: Hwnd) {
    // SAFETY: PostMessageW copies its arguments.
    unsafe {
        PostMessageW(hwnd, WM_CLOSE, 0, 0);
    }
}

/// The pointer over the page (400, 400 in the window), so that no button is drawn as hovered; the real mouse is
/// not moved.
pub fn park_pointer(hwnd: Hwnd) {
    // SAFETY: PostMessageW copies its arguments.
    unsafe {
        PostMessageW(hwnd, WM_MOUSEMOVE, 0, mouse_lparam(400, 400));
    }
}

/// The text of a dialog's control.
pub fn dialog_text(dialog: Hwnd, item: i32) -> String {
    // SAFETY: the buffer and its size in characters are passed together; SendMessageW returns when the control
    // has written into it.
    unsafe {
        let control = GetDlgItem(dialog, item);
        let length = SendMessageW(control, WM_GETTEXTLENGTH, 0, 0).max(0) as usize;
        let mut text = vec![0u16; length + 1];
        let n = SendMessageW(control, WM_GETTEXT, length + 1, text.as_mut_ptr() as isize).max(0) as usize;
        String::from_utf16_lossy(&text[..n.min(length)])
    }
}

/// The text of a dialog's control set to `value`.
pub fn set_dialog_text(dialog: Hwnd, item: i32, value: &str) {
    let text: Vec<u16> = value.encode_utf16().chain([0]).collect();
    // SAFETY: the text ends with a 0 and lives until SendMessageW returns.
    unsafe {
        SendMessageW(GetDlgItem(dialog, item), WM_SETTEXT, 0, text.as_ptr() as isize);
    }
}

/// A dialog's button pressed: its WM_COMMAND posted (the dialog may take a second or two to answer).
pub fn press_dialog_button(dialog: Hwnd, item: i32) {
    // SAFETY: PostMessageW copies its arguments.
    unsafe {
        PostMessageW(dialog, WM_COMMAND, item as usize, GetDlgItem(dialog, item));
    }
}

/// `text` typed into a dialog's control as a keyboard gives it: a WM_CHAR message a character, posted 20 ms
/// apart.
pub fn type_into(dialog: Hwnd, item: i32, text: &str) {
    // SAFETY: plain call on a dialog handle.
    let control = unsafe { GetDlgItem(dialog, item) };
    for c in text.chars() {
        // SAFETY: PostMessageW copies its arguments.
        unsafe {
            PostMessageW(control, WM_CHAR, c as usize, 1);
        }
        py::sleep(0.02);
    }
}

/// UI Automation's `work` on the desktop, on a thread of its own (with COM started there), given at most
/// `seconds` as the PowerShell that did it was: [`Error::Expired`] when it has not answered by then (the thread is
/// left to end by itself).
pub fn with_desktop<T: Send + 'static>(
    seconds: f64,
    work: impl FnOnce(&ComDesktop) -> T + Send + 'static,
) -> Result<T> {
    let (sender, answer) = mpsc::channel();
    std::thread::spawn(move || {
        let done = ComDesktop::new().map(|desktop| work(&desktop));
        let _ = sender.send(done);
    });
    match answer.recv_timeout(Duration::from_secs_f64(seconds.max(0.0))) {
        Ok(done) => done.map_err(|failure| Error::Os(failure.to_string())),
        Err(RecvTimeoutError::Timeout) => Err(Error::Expired(format!(
            "UI Automation timed out after {} seconds",
            py::num(seconds)
        ))),
        Err(RecvTimeoutError::Disconnected) => Err(Error::Os("UI Automation stopped without an answer".into())),
    }
}

/// A small button UI Automation found.
#[derive(Clone, Debug, PartialEq)]
pub struct Button {
    pub name: String,
    pub x: i64,
    pub y: i64,
    pub w: i64,
    pub h: i64,
}

impl Button {
    fn of(b: &Value) -> Button {
        let number = |k: &str| b.get(k).and_then(Value::as_i64).unwrap_or(0);
        Button {
            name: b.get("name").map(py::str).unwrap_or_default(),
            x: number("x"),
            y: number("y"),
            w: number("w"),
            h: number("h"),
        }
    }
}

/// The small buttons (under 50 px high) of the process's windows, by UI Automation ([`uia::small_buttons`]), in
/// the tree's order, as the script printed them.
pub fn small_buttons(pid: u32) -> Result<Vec<Value>> {
    with_desktop(60.0, move |desktop| uia::small_buttons(desktop, pid))
}

/// The small buttons (under 50 px high) of the process's windows, by UI Automation ([`uia::small_buttons`]), in
/// the order of the screen: top to bottom, then left to right.
pub fn buttons(pid: u32) -> Result<Vec<Button>> {
    let mut buttons: Vec<Button> = small_buttons(pid)?.iter().map(Button::of).collect();
    buttons.sort_by_key(|b| (b.y, b.x));
    Ok(buttons)
}

/// The app menu's button of the process's window ([`uia::app_menu_button`]).
pub fn app_menu_button(pid: u32) -> Result<Option<Button>> {
    with_desktop(60.0, move |desktop| {
        uia::app_menu_button(desktop, pid).as_ref().map(Button::of)
    })
}

/// Whether the process shows a view of this class of Chromium's ("FindBarView"), asked for up to 6 s.
pub fn shows_view(pid: u32, class: &'static str) -> Result<bool> {
    with_desktop(60.0, move |desktop| {
        (0..12).any(|i| {
            if i > 0 {
                py::sleep(0.5);
            }
            uia::shows_view(desktop, pid, class)
        })
    })
}

/// The names of the menu items the process shows, waited for up to 6 s ([`uia::menu_items`]).
pub fn menu_items(pid: u32) -> Result<Vec<String>> {
    with_desktop(60.0, move |desktop| uia::menu_items(desktop, pid))
}

/// The button named `name` pressed by UI Automation (Invoke), looked for `tries` times 0.5 s apart
/// ([`uia::press`]); whether it was found and pressed.
pub fn press_button(pid: u32, name: &str, tries: u32) -> Result<bool> {
    let name = name.to_string();
    with_desktop(120.0, move |desktop| uia::press(desktop, pid, &name, tries))
}

/// The shields of Thoron adblock among the process's buttons, left to right, asked for up to `tries` times
/// ([`uia::shields`]).
pub fn shields(pid: u32, tries: u32) -> Result<Vec<Value>> {
    with_desktop(60.0, move |desktop| uia::shields(desktop, pid, tries))
}

/// The shields of Thoron adblock in window `hwnd` only, by its own UI Automation tree, left to right, asked for up to
/// `tries` times ([`uia::window_shields`]).
pub fn window_shields(pid: u32, hwnd: Hwnd, tries: u32) -> Result<Vec<Value>> {
    with_desktop(60.0, move |desktop| uia::window_shields(desktop, hwnd, pid, tries))
}

/// The menu item whose name starts with `prefix` chosen by UI Automation (Invoke), looked for up to 6 s
/// ([`uia::choose_menu_item`]): "chosen", or "no item".
pub fn choose_menu_item(pid: u32, prefix: &str) -> Result<String> {
    let prefix = prefix.to_string();
    with_desktop(60.0, move |desktop| uia::choose_menu_item(desktop, pid, &prefix))
}

/// The named elements of the process's windows that have a width ([`uia::named_elements`]).
pub fn named_elements(pid: u32) -> Result<Vec<Value>> {
    with_desktop(120.0, move |desktop| uia::named_elements(desktop, pid))
}
