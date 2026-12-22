// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! UI Automation as Thoron's tools used it through Windows PowerShell's System.Windows.Automation: elements found
//! from the desktop by a condition (in the control view, as System.Windows.Automation searches), their properties
//! read, Invoke, focus and a value set. Everything is written against [`Desktop`] and [`Element`], so the tests run
//! the searches over a made-up tree ([`fake`]); [`com`] is the real desktop, through UI Automation's COM
//! interfaces.
//!
//! The searches the checks and the demo ran as PowerShell scripts, each with the same searches in the same order,
//! the same waits and the same data the script printed: [`small_buttons`] (UIA_BUTTONS), [`menu_items`]
//! (UIA_MENU_ITEMS), [`press`] (UIA_PRESS), [`shields`] (adblock_icon_check's UIA), [`choose_menu_item`]
//! (adblock_context_check's INVOKE) and [`named_elements`] (the demo's UIA). The Chrome passwords guide's
//! `guide-click` and `guide-setpw` (thoron-qa-sandbox) use the rest.

use std::collections::HashSet;
use std::fmt;

use thoron_common::pyjson::{Map, Value};

pub mod fake;

/// TreeScope: where a search looks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scope {
    Children,
    Descendants,
}

/// The conditions the scripts searched with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Condition<'a> {
    /// `Condition.TrueCondition`: every element.
    True,
    /// `PropertyCondition(AutomationIdProperty, id)`.
    AutomationId(&'a str),
    /// `NotCondition(PropertyCondition(AutomationIdProperty, id))`.
    NotAutomationId(&'a str),
    /// `PropertyCondition(ClassNameProperty, name)`.
    ClassName(&'a str),
    /// `PropertyCondition(ProcessIdProperty, [int]pid)`.
    ProcessId(u32),
    /// `PropertyCondition(ControlTypeProperty, ControlType.X)`, by the control type's ID.
    ControlType(i32),
    /// `AndCondition(a, b)`.
    And(&'a Condition<'a>, &'a Condition<'a>),
}

impl<'a> Condition<'a> {
    /// The process a search is limited to, and what else it asks for.
    pub fn of_process(self) -> Option<(u32, Condition<'a>)> {
        match self {
            Condition::ProcessId(pid) => Some((pid, Condition::True)),
            Condition::And(Condition::ProcessId(pid), rest) => Some((*pid, *rest)),
            _ => None,
        }
    }
}

/// What `search` finds in those of the top `windows` that are process `pid`'s by Windows' word while UI Automation
/// names no process for them (0). `pids` gives a window's two answers, UI Automation's first. A window that closes
/// meanwhile is left out.
pub fn in_unnamed_windows<E>(
    windows: Vec<E>,
    pid: u32,
    pids: impl Fn(&E) -> (u32, Option<u32>),
    search: impl Fn(&E) -> Result<Vec<E>, Failure>,
) -> Vec<E> {
    let mine = windows.iter().filter(|window| pids(window) == (0, Some(pid)));
    mine.filter_map(|window| search(window).ok()).flatten().collect()
}

/// A call that failed: the .NET method that threw, its number of arguments and its exception's message, as
/// PowerShell names them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Failure {
    pub method: &'static str,
    pub arguments: usize,
    pub message: String,
}

impl Failure {
    pub fn new(method: &'static str, arguments: usize, message: impl Into<String>) -> Failure {
        Failure {
            method,
            arguments,
            message: message.into(),
        }
    }
}

/// The first line PowerShell writes for it.
impl fmt::Display for Failure {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(
            f,
            "Exception calling \"{}\" with \"{}\" argument(s): \"{}\"",
            self.method, self.arguments, self.message
        )
    }
}

/// The message of System.Windows.Automation's GetCurrentPattern for a pattern the element does not have.
pub const UNSUPPORTED_PATTERN: &str = "Unsupported Pattern.";
/// The message of System.Windows.Automation's SetFocus for an element that cannot take the keyboard focus.
pub const CANNOT_FOCUS: &str = "Target element cannot receive focus.";
/// The message of `AutomationElement.FromHandle` for the handle 0 (measured).
pub const NO_HANDLE: &str = "hwnd cannot be IntPtr.Zero or null.";

/// ControlType.Button's ID.
pub const BUTTON: i32 = 50000;
/// ControlType.CheckBox's ID.
pub const CHECK_BOX: i32 = 50002;
/// ControlType.MenuItem's ID.
pub const MENU_ITEM: i32 = 50011;

/// `Current.BoundingRectangle`: a System.Windows.Rect, where the element is on the screen.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

impl Rect {
    /// `Rect.Empty`: what System.Windows.Automation gives for an element without a rectangle.
    pub const EMPTY: Rect = Rect {
        x: f64::INFINITY,
        y: f64::INFINITY,
        width: f64::NEG_INFINITY,
        height: f64::NEG_INFINITY,
    };

    /// `new Rect(left, top, width, height)` of the four numbers UI Automation gives, as System.Windows.Automation
    /// makes it (a negative size is refused, as the Rect constructor refuses it).
    pub fn new(left: f64, top: f64, width: f64, height: f64) -> Result<Rect, Failure> {
        if width < 0.0 || height < 0.0 {
            return Err(Failure::new(
                "get_BoundingRectangle",
                0,
                "Width and Height must be non-negative.",
            ));
        }
        Ok(Rect {
            x: left,
            y: top,
            width,
            height,
        })
    }
}

/// An AutomationElement: what the scripts read of it and did to it.
pub trait Element: Sized {
    /// `FindFirst(scope, condition)`: the first match in the tree's order, or none.
    fn find_first(&self, scope: Scope, condition: Condition) -> Result<Option<Self>, Failure>;
    /// `FindAll(scope, condition)`: every match in the tree's order.
    fn find_all(&self, scope: Scope, condition: Condition) -> Result<Vec<Self>, Failure>;
    /// `Current.ProcessId`.
    fn process_id(&self) -> Result<u32, Failure>;
    /// `Current.AutomationId`.
    fn automation_id(&self) -> Result<String, Failure>;
    /// `Current.Name`.
    fn name(&self) -> Result<String, Failure>;
    /// `Current.ClassName`.
    fn class_name(&self) -> Result<String, Failure>;
    /// `Current.ControlType`, as UI Automation's control type ID.
    fn control_type(&self) -> Result<i32, Failure>;
    /// `Current.BoundingRectangle` ([`Rect::EMPTY`] when the element has none).
    fn bounding_rectangle(&self) -> Result<Rect, Failure>;
    /// `Current.IsPassword`.
    fn is_password(&self) -> Result<bool, Failure>;
    /// `GetCurrentPattern(InvokePattern.Pattern).Invoke()`.
    fn invoke(&self) -> Result<(), Failure>;
    /// `SetFocus()`: refused for an element that cannot take the keyboard focus.
    fn set_focus(&self) -> Result<(), Failure>;
    /// `GetCurrentPattern(ValuePattern.Pattern).SetValue(value)`.
    fn set_value(&self, value: &str) -> Result<(), Failure>;
    /// `GetCurrentPattern(TogglePattern.Pattern).Current.ToggleState`, as its number ([`toggle_state_name`]).
    fn toggle_state(&self) -> Result<i32, Failure>;
}

/// A ToggleState as PowerShell writes it in a text: its name (Off, On, Indeterminate), or its number for one the
/// enumeration does not name.
pub fn toggle_state_name(state: i32) -> String {
    match state {
        0 => "Off".into(),
        1 => "On".into(),
        2 => "Indeterminate".into(),
        other => other.to_string(),
    }
}

/// The rest of what the scripts used: the desktop, the processes, the keyboard and the clock.
pub trait Desktop {
    type Element: Element;
    /// `AutomationElement.RootElement`: the desktop.
    fn root(&self) -> Result<Self::Element, Failure>;
    /// `AutomationElement.FromHandle(<window>)`: the element of a window ([`NO_HANDLE`] for the handle 0).
    fn window_element(&self, window: isize) -> Result<Self::Element, Failure>;
    /// `Get-Process <name> -ErrorAction SilentlyContinue`: the IDs of its processes (none when there are none).
    fn pids(&self, name: &str) -> HashSet<u32>;
    /// `SendKeys.SendWait("{ENTER}")`: Enter to the window in front.
    fn enter(&self) -> Result<(), Failure>;
    /// `Start-Sleep`.
    fn sleep(&self, seconds: f64);
    /// The clock of the waits, in seconds.
    fn now(&self) -> f64;
}

/// The control types System.Windows.Automation knows (those up to Separator), from ID 50000 on.
const CONTROL_TYPES: [&str; 39] = [
    "ControlType.Button",
    "ControlType.Calendar",
    "ControlType.CheckBox",
    "ControlType.ComboBox",
    "ControlType.Edit",
    "ControlType.Hyperlink",
    "ControlType.Image",
    "ControlType.ListItem",
    "ControlType.List",
    "ControlType.Menu",
    "ControlType.MenuBar",
    "ControlType.MenuItem",
    "ControlType.ProgressBar",
    "ControlType.RadioButton",
    "ControlType.ScrollBar",
    "ControlType.Slider",
    "ControlType.Spinner",
    "ControlType.StatusBar",
    "ControlType.Tab",
    "ControlType.TabItem",
    "ControlType.Text",
    "ControlType.ToolBar",
    "ControlType.ToolTip",
    "ControlType.Tree",
    "ControlType.TreeItem",
    "ControlType.Custom",
    "ControlType.Group",
    "ControlType.Thumb",
    "ControlType.DataGrid",
    "ControlType.DataItem",
    "ControlType.Document",
    "ControlType.SplitButton",
    "ControlType.Window",
    "ControlType.Pane",
    "ControlType.Header",
    "ControlType.HeaderItem",
    "ControlType.Table",
    "ControlType.TitleBar",
    "ControlType.Separator",
];

/// `ControlType.ProgrammaticName` of a control type ID: "ControlType.Button" and so on; None (PowerShell's $null)
/// for one that System.Windows.Automation does not know.
pub fn programmatic_name(id: i32) -> Option<&'static str> {
    usize::try_from(id - 50000)
        .ok()
        .and_then(|i| CONTROL_TYPES.get(i))
        .copied()
}

/// [`programmatic_name`], empty for a control type System.Windows.Automation does not know.
pub fn control_type_name(id: i32) -> &'static str {
    programmatic_name(id).unwrap_or("")
}

/// A script's `param(...)` read from a command line as PowerShell binds it: `-Name value` (the name in any case,
/// or the start of one name only), `-Name:value`, and the other values in the order of the names. The value of
/// each name, or PowerShell's words for what does not bind.
pub fn bind(args: &[String], names: &[&str]) -> Result<Vec<Option<String>>, String> {
    let mut values: Vec<Option<String>> = vec![None; names.len()];
    let mut positional = Vec::new();
    let mut rest = args.iter();
    while let Some(arg) = rest.next() {
        let Some(flag) = arg.strip_prefix('-').filter(|f| !f.is_empty()) else {
            positional.push(arg.clone());
            continue;
        };
        let (name, inline) = match flag.split_once(':') {
            Some((name, value)) => (name, Some(value.to_string())),
            None => (flag, None),
        };
        let lower = name.to_lowercase();
        let exact = names.iter().position(|n| n.to_lowercase() == lower);
        let starts: Vec<usize> = (0..names.len())
            .filter(|&i| names[i].to_lowercase().starts_with(&lower))
            .collect();
        let index = match (exact, starts.as_slice()) {
            (Some(i), _) | (None, &[i]) => i,
            (None, []) => {
                return Err(format!(
                    "A parameter cannot be found that matches parameter name '{name}'."
                ))
            }
            (None, many) => {
                let all: Vec<String> = many.iter().map(|&i| format!("-{}", names[i])).collect();
                return Err(format!(
                    "Parameter cannot be processed because the parameter name '{name}' is ambiguous. Possible \
                     matches include: {}.",
                    all.join(" ")
                ));
            }
        };
        let value = match inline {
            Some(value) => value,
            None => rest.next().cloned().ok_or_else(|| {
                format!(
                    "Missing an argument for parameter '{}'. Specify a parameter of type 'System.String' and try \
                     again.",
                    names[index]
                )
            })?,
        };
        values[index] = Some(value);
    }
    for value in positional {
        match values.iter_mut().find(|v| v.is_none()) {
            Some(slot) => *slot = Some(value),
            None => {
                return Err(format!(
                    "A positional parameter cannot be found that accepts argument '{value}'."
                ))
            }
        }
    }
    Ok(values)
}

/// `[int]` of a parameter's value as PowerShell converts it: a whole number, or a number rounded to the nearest
/// even one.
pub fn int_param(name: &str, value: &str) -> Result<i32, String> {
    let text = value.trim();
    if let Ok(n) = text.parse::<i32>() {
        return Ok(n);
    }
    match text.parse::<f64>() {
        Ok(x) if x.is_finite() && x.round_ties_even().abs() <= f64::from(i32::MAX) => Ok(x.round_ties_even() as i32),
        _ => Err(format!(
            "Cannot process argument transformation on parameter '{name}'. Cannot convert value \"{value}\" to type \
             \"System.Int32\". Error: \"Input string was not in a correct format.\""
        )),
    }
}

/// `[int]` of a number as PowerShell converts it (Convert.ToInt32): rounded to the nearest whole number, a half to
/// the even one; None where PowerShell refuses it (not a number, or out of an Int32's range), which ends the
/// statement it is in.
pub fn int(x: f64) -> Option<i64> {
    let rounded = x.round_ties_even();
    (rounded >= f64::from(i32::MIN) && rounded <= f64::from(i32::MAX)).then_some(rounded as i64)
}

/// A hashtable of the scripts as `ConvertTo-Json` wrote it and `json.loads` read it back: its keys in the order
/// Windows PowerShell's Hashtable gives them (not the order they were written in).
fn object(pairs: Vec<(&str, Value)>) -> Value {
    Value::Map(pairs.into_iter().map(|(k, v)| (k.to_string(), v)).collect::<Map>())
}

fn is_button<E: Element>(element: &E) -> bool {
    element
        .control_type()
        .is_ok_and(|kind| programmatic_name(kind) == Some("ControlType.Button"))
}

/// The scripts' `$root.FindAll([TreeScope]::Descendants, $cond)`: a search that fails (a script's statement that
/// threw) finds nothing.
fn find_all<E: Element>(root: &Result<E, Failure>, condition: Condition) -> Option<Vec<E>> {
    root.as_ref().ok()?.find_all(Scope::Descendants, condition).ok()
}

/// UIA_BUTTONS (the Python icon check's UIA_ALL): the small buttons of process `pid` (Button, under 50 px high,
/// wider than 0), in the tree's order: `{name, x, y, w, h}` each, as the script printed them.
pub fn small_buttons<D: Desktop>(desktop: &D, pid: u32) -> Vec<Value> {
    let root = desktop.root();
    let Some(found) = find_all(&root, Condition::ProcessId(pid)) else {
        return Vec::new();
    };
    found
        .iter()
        .filter(|e| is_button(*e) && e.bounding_rectangle().is_ok_and(|r| r.height < 50.0 && r.width > 0.0))
        .filter_map(button_of)
        .collect()
}

/// A button's `{name, x, y, w, h}`; nothing when it went away or has no place.
fn button_of<E: Element>(e: &E) -> Option<Value> {
    let r = e.bounding_rectangle().ok()?;
    let name = e.name().ok()?;
    let (x, y, w, h) = (int(r.x)?, int(r.y)?, int(r.width)?, int(r.height)?);
    Some(object(vec![
        ("y", y.into()),
        ("w", w.into()),
        ("name", name.into()),
        ("h", h.into()),
        ("x", x.into()),
    ]))
}

/// The app menu's button of process `pid`, `{name, x, y, w, h}`, found by the class of Chromium's view. Its name
/// says too little: it is "Thoron" until a badge gives the button a label of its own, and the address bar of an
/// internal page has a button named "Thoron" too.
pub fn app_menu_button<D: Desktop>(desktop: &D, pid: u32) -> Option<Value> {
    find_all(&desktop.root(), Condition::ProcessId(pid))?
        .iter()
        .filter(|e| e.class_name().is_ok_and(|class| class == "BrowserAppMenuButton"))
        .find_map(button_of)
}

/// Whether process `pid` shows a view of this class of Chromium's.
pub fn shows_view<D: Desktop>(desktop: &D, pid: u32, class: &str) -> bool {
    let (mine, view) = (Condition::ProcessId(pid), Condition::ClassName(class));
    find_all(&desktop.root(), Condition::And(&mine, &view)).is_some_and(|found| !found.is_empty())
}

/// UIA_MENU_ITEMS (the Python context menu check's LIST): the names of the menu items of process `pid`, asked up to 24
/// times 250 ms apart until there is one; read as the callers read the script's lines (the whole stripped, the
/// blank lines left out).
pub fn menu_items<D: Desktop>(desktop: &D, pid: u32) -> Vec<String> {
    let root = desktop.root();
    let (mine, items) = (Condition::ProcessId(pid), Condition::ControlType(MENU_ITEM));
    let mut names: Vec<String> = Vec::new();
    let mut i = 0;
    while i < 24 && names.is_empty() {
        if let Some(found) = find_all(&root, Condition::And(&mine, &items)) {
            names = found.iter().filter_map(|e| e.name().ok()).collect();
        }
        if names.is_empty() {
            desktop.sleep(0.25);
        }
        i += 1;
    }
    let text = names.join("\n");
    crate::py::splitlines(crate::py::strip(&text))
        .into_iter()
        .filter(|n| !crate::py::strip(n).is_empty())
        .map(String::from)
        .collect()
}

/// PowerShell's `-eq` of two strings: without case.
fn same_text(a: &str, b: &str) -> bool {
    a == b || a.to_lowercase() == b.to_lowercase()
}

/// UIA_PRESS (the Python password check's): the button named `name` (PowerShell's -eq: in any case) of process `pid`
/// pressed with Invoke, looked for `tries` times 0.5 s apart; whether it was found ("pressed", not "absent"). A
/// press that fails still counts, as the script went on to say "pressed".
pub fn press<D: Desktop>(desktop: &D, pid: u32, name: &str, tries: u32) -> bool {
    for _ in 0..tries {
        let button = find_all(&desktop.root(), Condition::ProcessId(pid)).and_then(|found| {
            found
                .into_iter()
                .find(|e| is_button(e) && e.name().is_ok_and(|n| same_text(&n, name)))
        });
        if let Some(button) = button {
            let _ = button.invoke();
            return true;
        }
        desktop.sleep(0.5);
    }
    false
}

/// How the shield's name starts.
pub const SHIELD: &str = "Thoron adblock:";

/// The Python icon check's UIA: the shields of process `pid` (Buttons whose name starts with "Thoron adblock:"),
/// left to right, asked up to `tries` times 250 ms apart until there is one: `{name, x, y, w}` each, x and y the
/// middle of the button.
pub fn shields<D: Desktop>(desktop: &D, pid: u32, tries: u32) -> Vec<Value> {
    shields_under(desktop, desktop.root(), pid, tries)
}

/// [`shields`], but only those in window `window`'s own tree (`AutomationElement.FromHandle`), so that a shield of
/// another window of the browser, over or under it on the screen, never counts for it (ROADMAP P5.88).
pub fn window_shields<D: Desktop>(desktop: &D, window: isize, pid: u32, tries: u32) -> Vec<Value> {
    shields_under(desktop, desktop.window_element(window), pid, tries)
}

fn shields_under<D: Desktop>(desktop: &D, root: Result<D::Element, Failure>, pid: u32, tries: u32) -> Vec<Value> {
    let mut found: Vec<D::Element> = Vec::new();
    let mut i = 0;
    while i < tries && found.is_empty() {
        if let Some(all) = find_all(&root, Condition::ProcessId(pid)) {
            let mut keyed: Vec<(Option<f64>, D::Element)> = all
                .into_iter()
                .filter(|e| is_button(e) && e.name().is_ok_and(|n| n.starts_with(SHIELD)))
                .map(|e| (e.bounding_rectangle().ok().map(|r| r.x), e))
                .collect();
            // Sort-Object { $_.Current.BoundingRectangle.X }: one that could not be read ($null) first
            keyed.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
            found = keyed.into_iter().map(|(_, e)| e).collect();
        }
        if found.is_empty() {
            desktop.sleep(0.25);
        }
        i += 1;
    }
    found
        .iter()
        .filter_map(|e| {
            let r = e.bounding_rectangle().ok()?;
            let name = e.name().ok()?;
            let (x, y, w) = (int(r.x + r.width / 2.0)?, int(r.y + r.height / 2.0)?, int(r.width)?);
            Some(object(vec![
                ("y", y.into()),
                ("w", w.into()),
                ("name", name.into()),
                ("x", x.into()),
            ]))
        })
        .collect()
}

/// The Python context menu check's INVOKE: the menu item of process `pid` whose name starts with `prefix` chosen with
/// Invoke, looked for up to 24 times 250 ms apart. What the script printed: "chosen", or "no item". A choice that
/// fails still says "chosen", as the script did.
pub fn choose_menu_item<D: Desktop>(desktop: &D, pid: u32, prefix: &str) -> String {
    let root = desktop.root();
    let (mine, items) = (Condition::ProcessId(pid), Condition::ControlType(MENU_ITEM));
    let mut item = None;
    let mut i = 0;
    while i < 24 && item.is_none() {
        if let Some(found) = find_all(&root, Condition::And(&mine, &items)) {
            item = found
                .into_iter()
                .find(|e| e.name().is_ok_and(|n| n.starts_with(prefix)));
        }
        if item.is_none() {
            desktop.sleep(0.25);
        }
        i += 1;
    }
    match item {
        None => "no item".into(),
        Some(item) => {
            let _ = item.invoke();
            "chosen".into()
        }
    }
}

/// The demo's UIA (the scenes of `thoron-demo`): the named elements of process `pid` that have a width (buttons,
/// fields, the window), in the tree's order: `{name, kind, x, y, w, h}` each, `kind` the control type's
/// programmatic name (null for one System.Windows.Automation does not know).
pub fn named_elements<D: Desktop>(desktop: &D, pid: u32) -> Vec<Value> {
    let root = desktop.root();
    let Some(found) = find_all(&root, Condition::ProcessId(pid)) else {
        return Vec::new();
    };
    found
        .iter()
        .filter(|e| e.bounding_rectangle().is_ok_and(|r| r.width > 0.0) && e.name().is_ok_and(|n| !n.is_empty()))
        .filter_map(|e| {
            let r = e.bounding_rectangle().ok()?;
            let name = e.name().ok()?;
            let kind = programmatic_name(e.control_type().ok()?).map_or(Value::Null, Value::from);
            let (x, y, w, h) = (int(r.x)?, int(r.y)?, int(r.width)?, int(r.height)?);
            Some(object(vec![
                ("h", h.into()),
                ("name", name.into()),
                ("y", y.into()),
                ("kind", kind),
                ("x", x.into()),
                ("w", w.into()),
            ]))
        })
        .collect()
}

/// The real desktop, through UI Automation's COM interfaces (CUIAutomation), searched in the control view as
/// System.Windows.Automation searches it.
#[cfg(windows)]
pub mod com {
    use std::collections::HashSet;
    use std::rc::Rc;

    use windows::core::{Interface, BSTR};
    use windows::Win32::Foundation::{CloseHandle, HWND};
    use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED};
    use windows::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
    };
    use windows::Win32::System::Ole::{
        SafeArrayAccessData, SafeArrayGetLBound, SafeArrayGetUBound, SafeArrayUnaccessData,
    };
    use windows::Win32::System::Variant::{VARENUM, VARIANT, VT_ARRAY, VT_R8};
    use windows::Win32::UI::Accessibility::{
        CUIAutomation, IUIAutomation, IUIAutomationCacheRequest, IUIAutomationCondition, IUIAutomationElement,
        IUIAutomationElementArray, IUIAutomationInvokePattern, IUIAutomationTogglePattern, IUIAutomationValuePattern,
        TreeScope, TreeScope_Children, TreeScope_Descendants, TreeScope_Subtree, UIA_AutomationIdPropertyId,
        UIA_BoundingRectanglePropertyId, UIA_ClassNamePropertyId, UIA_ControlTypePropertyId, UIA_InvokePatternId,
        UIA_ProcessIdPropertyId, UIA_TogglePatternId, UIA_ValuePatternId, UIA_PROPERTY_ID,
    };
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYBD_EVENT_FLAGS, KEYEVENTF_KEYUP, VK_RETURN,
    };

    use super::{Condition, Failure, Rect, Scope, CANNOT_FOCUS, NO_HANDLE, UNSUPPORTED_PATTERN};

    /// The words of a COM error: its message, or its code when Windows has none.
    fn words(e: &windows::core::Error) -> String {
        let message = e.message();
        let message = message.trim();
        if message.is_empty() {
            format!(
                "Error HRESULT {} has been returned from a call to a COM component.",
                e.code()
            )
        } else {
            message.to_string()
        }
    }

    /// An empty result (a null pointer where an element or a pattern was asked for): S_OK with nothing.
    fn nothing(e: &windows::core::Error) -> bool {
        e.code().is_ok()
    }

    struct Uia {
        automation: IUIAutomation,
        /// The cache request of the searches: a new one's, whose filter is the control view.
        cache: IUIAutomationCacheRequest,
    }

    impl Uia {
        fn property(&self, id: UIA_PROPERTY_ID, value: VARIANT) -> windows::core::Result<IUIAutomationCondition> {
            // SAFETY: a plain call of the automation object this process made; the condition copies the value,
            // which frees itself afterwards.
            unsafe { self.automation.CreatePropertyCondition(id, &value) }
        }

        fn condition(&self, condition: Condition) -> windows::core::Result<IUIAutomationCondition> {
            // SAFETY: plain calls of the automation object this process made.
            unsafe {
                match condition {
                    Condition::True => self.automation.CreateTrueCondition(),
                    Condition::AutomationId(id) => self.property(UIA_AutomationIdPropertyId, VARIANT::from(id)),
                    Condition::NotAutomationId(id) => self
                        .automation
                        .CreateNotCondition(&self.property(UIA_AutomationIdPropertyId, VARIANT::from(id))?),
                    Condition::ClassName(name) => self.property(UIA_ClassNamePropertyId, VARIANT::from(name)),
                    // [int]$env:THORON_PID: an Int32, as the property is
                    Condition::ProcessId(pid) => self.property(UIA_ProcessIdPropertyId, VARIANT::from(pid as i32)),
                    Condition::ControlType(kind) => self.property(UIA_ControlTypePropertyId, VARIANT::from(kind)),
                    Condition::And(a, b) => self
                        .automation
                        .CreateAndCondition(&self.condition(*a)?, &self.condition(*b)?),
                }
            }
        }
    }

    fn tree_scope(scope: Scope) -> TreeScope {
        match scope {
            Scope::Children => TreeScope_Children,
            Scope::Descendants => TreeScope_Descendants,
        }
    }

    /// The desktop of this session, as UI Automation shows it.
    pub struct ComDesktop {
        uia: Rc<Uia>,
    }

    impl ComDesktop {
        /// COM started for this thread (a multithreaded apartment, as UI Automation's clients are advised) and
        /// UI Automation's object made.
        pub fn new() -> Result<ComDesktop, Failure> {
            let fail = |e: windows::core::Error| Failure::new("CoCreateInstance", 3, words(&e));
            // SAFETY: COM is started for this thread before its first COM call; CUIAutomation is Windows' own class
            // and IUIAutomation its interface.
            let (automation, cache) = unsafe {
                let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
                let automation: IUIAutomation =
                    CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER).map_err(fail)?;
                let cache = automation.CreateCacheRequest().map_err(fail)?;
                (automation, cache)
            };
            Ok(ComDesktop {
                uia: Rc::new(Uia { automation, cache }),
            })
        }
    }

    /// The IDs of the processes whose program is `image` (as tasklist's IMAGENAME filter: in any case).
    fn pids_of(image: &str) -> HashSet<u32> {
        let mut found = HashSet::new();
        let wanted = image.to_lowercase();
        // SAFETY: the snapshot is closed once; each entry is a PROCESSENTRY32W with its size set, which the calls
        // fill in.
        unsafe {
            let Ok(snapshot) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
                return found;
            };
            let mut entry = PROCESSENTRY32W {
                dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
                ..Default::default()
            };
            let mut more = Process32FirstW(snapshot, &mut entry).is_ok();
            while more {
                let length = entry
                    .szExeFile
                    .iter()
                    .position(|&c| c == 0)
                    .unwrap_or(entry.szExeFile.len());
                if String::from_utf16_lossy(&entry.szExeFile[..length]).to_lowercase() == wanted {
                    found.insert(entry.th32ProcessID);
                }
                more = Process32NextW(snapshot, &mut entry).is_ok();
            }
            let _ = CloseHandle(snapshot);
        }
        found
    }

    /// A key pressed or let go, as the keyboard sends it.
    fn key(vk: u16, up: bool) {
        let input = INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: windows::Win32::UI::Input::KeyboardAndMouse::VIRTUAL_KEY(vk),
                    wScan: 0,
                    dwFlags: if up { KEYEVENTF_KEYUP } else { KEYBD_EVENT_FLAGS(0) },
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        };
        // SAFETY: one INPUT of the size given, alive for the call.
        unsafe { SendInput(&[input], std::mem::size_of::<INPUT>() as i32) };
    }

    impl super::Desktop for ComDesktop {
        type Element = ComElement;

        fn root(&self) -> Result<ComElement, Failure> {
            // SAFETY: a plain call of the automation object this process made.
            let element = unsafe { self.uia.automation.GetRootElement() }
                .map_err(|e| Failure::new("get_RootElement", 0, words(&e)))?;
            Ok(ComElement {
                element,
                uia: self.uia.clone(),
            })
        }

        fn window_element(&self, window: isize) -> Result<ComElement, Failure> {
            if window == 0 {
                return Err(Failure::new("FromHandle", 1, NO_HANDLE));
            }
            // SAFETY: a plain call of the automation object this process made; a handle that names no window is
            // refused by UI Automation with an error.
            let element = unsafe { self.uia.automation.ElementFromHandle(HWND(window as *mut _)) }
                .map_err(|e| Failure::new("FromHandle", 1, words(&e)))?;
            Ok(ComElement {
                element,
                uia: self.uia.clone(),
            })
        }

        fn pids(&self, name: &str) -> HashSet<u32> {
            pids_of(&format!("{name}.exe"))
        }

        fn enter(&self) -> Result<(), Failure> {
            key(VK_RETURN.0, false);
            key(VK_RETURN.0, true);
            Ok(())
        }

        fn sleep(&self, seconds: f64) {
            crate::py::sleep(seconds);
        }

        fn now(&self) -> f64 {
            crate::py::monotonic()
        }
    }

    /// An element of the desktop's tree.
    pub struct ComElement {
        element: IUIAutomationElement,
        uia: Rc<Uia>,
    }

    impl ComElement {
        /// UI Automation's own search.
        fn search(&self, scope: TreeScope, condition: Condition) -> Result<Vec<ComElement>, Failure> {
            let fail = |e: windows::core::Error| Failure::new("FindAll", 2, words(&e));
            let condition = self.uia.condition(condition).map_err(fail)?;
            // SAFETY: a plain call of an element UI Automation gave, with a condition and a cache request it made.
            match unsafe { self.element.FindAllBuildCache(scope, &condition, &self.uia.cache) } {
                Ok(found) => self.elements(&found).map_err(fail),
                Err(e) if nothing(&e) => Ok(Vec::new()),
                Err(e) => Err(fail(e)),
            }
        }

        /// The element's process as UI Automation names it, and the one of its own window as Windows does.
        fn pids(&self) -> (u32, Option<u32>) {
            // SAFETY: a plain property read of an element UI Automation gave.
            let named = unsafe { self.element.CurrentProcessId() };
            // one that does not answer is not one without a process
            (named.map_or(u32::MAX, |pid| pid as u32), self.window_pid())
        }

        /// The process of the element's own window, as Windows gives it; none for an element without a window.
        fn window_pid(&self) -> Option<u32> {
            // SAFETY: a plain property read of an element UI Automation gave.
            let window = unsafe { self.element.CurrentNativeWindowHandle() }.ok()?;
            (!window.is_invalid()).then(|| crate::win::window_pid(window.0 as isize))
        }

        fn wrap(&self, element: IUIAutomationElement) -> ComElement {
            ComElement {
                element,
                uia: self.uia.clone(),
            }
        }

        fn elements(&self, array: &IUIAutomationElementArray) -> windows::core::Result<Vec<ComElement>> {
            // SAFETY: plain calls of an array UI Automation gave; the indexes are within its length.
            unsafe {
                let count = array.Length()?;
                (0..count).map(|i| Ok(self.wrap(array.GetElement(i)?))).collect()
            }
        }

        fn pattern<T: Interface>(&self, id: windows::Win32::UI::Accessibility::UIA_PATTERN_ID) -> Result<T, Failure> {
            // SAFETY: a plain call of an element UI Automation gave; the interface asked for is the pattern's own.
            match unsafe { self.element.GetCurrentPatternAs::<T>(id) } {
                Ok(pattern) => Ok(pattern),
                Err(e) if nothing(&e) => Err(Failure::new("GetCurrentPattern", 1, UNSUPPORTED_PATTERN)),
                Err(e) => Err(Failure::new("GetCurrentPattern", 1, words(&e))),
            }
        }
    }

    /// The doubles of a VT_ARRAY | VT_R8 value; None for any other value (one the element does not support).
    fn doubles(value: &VARIANT) -> Option<Vec<f64>> {
        if value.vt() != VARENUM(VT_ARRAY.0 | VT_R8.0) {
            return None;
        }
        // SAFETY: the value is an array of doubles (its type says so); its data is read between Access and
        // Unaccess, within its bounds.
        unsafe {
            let array = value.Anonymous.Anonymous.Anonymous.parray;
            if array.is_null() {
                return None;
            }
            let (low, high) = (SafeArrayGetLBound(array, 1).ok()?, SafeArrayGetUBound(array, 1).ok()?);
            let count = usize::try_from(high - low + 1).unwrap_or(0);
            let mut data: *mut std::ffi::c_void = std::ptr::null_mut();
            SafeArrayAccessData(array, &mut data).ok()?;
            let numbers = std::slice::from_raw_parts(data as *const f64, count).to_vec();
            let _ = SafeArrayUnaccessData(array);
            Some(numbers)
        }
    }

    impl super::Element for ComElement {
        fn find_first(&self, scope: Scope, condition: Condition) -> Result<Option<ComElement>, Failure> {
            if condition.of_process().is_some() {
                return Ok(self.find_all(scope, condition)?.into_iter().next());
            }
            let fail = |e: windows::core::Error| Failure::new("FindFirst", 2, words(&e));
            let condition = self.uia.condition(condition).map_err(fail)?;
            // SAFETY: a plain call of an element UI Automation gave, with a condition and a cache request it made.
            match unsafe {
                self.element
                    .FindFirstBuildCache(tree_scope(scope), &condition, &self.uia.cache)
            } {
                Ok(found) => Ok(Some(self.wrap(found))),
                Err(e) if nothing(&e) => Ok(None),
                Err(e) => Err(fail(e)),
            }
        }

        /// Where UI Automation names no process (every element's is 0, as in Windows Sandbox on some versions of
        /// Windows), a search by process looks under the windows Windows itself says are the process's.
        fn find_all(&self, scope: Scope, condition: Condition) -> Result<Vec<ComElement>, Failure> {
            let found = self.search(tree_scope(scope), condition)?;
            let Some((pid, rest)) = condition.of_process() else {
                return Ok(found);
            };
            if !found.is_empty() || scope != Scope::Descendants {
                return Ok(found);
            }
            if self.pids() == (0, Some(pid)) {
                return self.search(TreeScope_Descendants, rest);
            }
            let windows = self.search(TreeScope_Children, Condition::True)?;
            // the window itself too, as a search from the desktop finds it
            Ok(super::in_unnamed_windows(windows, pid, ComElement::pids, |window| {
                window.search(TreeScope_Subtree, rest)
            }))
        }

        fn process_id(&self) -> Result<u32, Failure> {
            // SAFETY: a plain property read of an element UI Automation gave.
            unsafe { self.element.CurrentProcessId() }
                .map(|pid| match pid as u32 {
                    0 => self.window_pid().unwrap_or(0),
                    pid => pid,
                })
                .map_err(|e| Failure::new("get_ProcessId", 0, words(&e)))
        }

        fn automation_id(&self) -> Result<String, Failure> {
            // SAFETY: a plain property read of an element UI Automation gave.
            unsafe { self.element.CurrentAutomationId() }
                .map(|id| id.to_string())
                .map_err(|e| Failure::new("get_AutomationId", 0, words(&e)))
        }

        fn name(&self) -> Result<String, Failure> {
            // SAFETY: a plain property read of an element UI Automation gave.
            unsafe { self.element.CurrentName() }
                .map(|name| name.to_string())
                .map_err(|e| Failure::new("get_Name", 0, words(&e)))
        }

        fn class_name(&self) -> Result<String, Failure> {
            // SAFETY: a plain property read of an element UI Automation gave.
            unsafe { self.element.CurrentClassName() }
                .map(|name| name.to_string())
                .map_err(|e| Failure::new("get_ClassName", 0, words(&e)))
        }

        fn control_type(&self) -> Result<i32, Failure> {
            // SAFETY: a plain property read of an element UI Automation gave.
            unsafe { self.element.CurrentControlType() }
                .map(|kind| kind.0)
                .map_err(|e| Failure::new("get_ControlType", 0, words(&e)))
        }

        fn bounding_rectangle(&self) -> Result<Rect, Failure> {
            // the four doubles System.Windows.Automation reads (a RECT would round them); one the element does not
            // support is Rect.Empty, the property's default
            // SAFETY: a plain property read of an element UI Automation gave.
            let value = unsafe {
                self.element
                    .GetCurrentPropertyValueEx(UIA_BoundingRectanglePropertyId, true)
            }
            .map_err(|e| Failure::new("get_BoundingRectangle", 0, words(&e)))?;
            match doubles(&value).as_deref() {
                Some(&[left, top, width, height]) => Rect::new(left, top, width, height),
                _ => Ok(Rect::EMPTY),
            }
        }

        fn is_password(&self) -> Result<bool, Failure> {
            // SAFETY: a plain property read of an element UI Automation gave.
            unsafe { self.element.CurrentIsPassword() }
                .map(|yes| yes.as_bool())
                .map_err(|e| Failure::new("get_IsPassword", 0, words(&e)))
        }

        fn invoke(&self) -> Result<(), Failure> {
            let pattern: IUIAutomationInvokePattern = self.pattern(UIA_InvokePatternId)?;
            // SAFETY: a plain call of a pattern UI Automation gave.
            unsafe { pattern.Invoke() }.map_err(|e| Failure::new("Invoke", 0, words(&e)))
        }

        fn set_focus(&self) -> Result<(), Failure> {
            let fail = |e: windows::core::Error| Failure::new("SetFocus", 0, words(&e));
            // SAFETY: plain calls of an element UI Automation gave.
            unsafe {
                // System.Windows.Automation refuses an element that cannot take the keyboard focus
                if !self.element.CurrentIsKeyboardFocusable().map_err(fail)?.as_bool() {
                    return Err(Failure::new("SetFocus", 0, CANNOT_FOCUS));
                }
                self.element.SetFocus().map_err(fail)
            }
        }

        fn set_value(&self, value: &str) -> Result<(), Failure> {
            let pattern: IUIAutomationValuePattern = self.pattern(UIA_ValuePatternId)?;
            // SAFETY: a plain call of a pattern UI Automation gave, with a BSTR alive for the call.
            unsafe { pattern.SetValue(&BSTR::from(value)) }.map_err(|e| Failure::new("SetValue", 1, words(&e)))
        }

        fn toggle_state(&self) -> Result<i32, Failure> {
            let pattern: IUIAutomationTogglePattern = self.pattern(UIA_TogglePatternId)?;
            // SAFETY: a plain property read of a pattern UI Automation gave.
            unsafe { pattern.CurrentToggleState() }
                .map(|state| state.0)
                .map_err(|e| Failure::new("get_ToggleState", 0, words(&e)))
        }
    }
}
