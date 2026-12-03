// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! UI Automation as the Chrome passwords guide's scripts used it (Windows PowerShell's System.Windows.Automation):
//! elements found from the desktop by a condition, their properties read, Invoke, focus and a value set. The
//! commands `guide-click` and `guide-setpw` are written against [`Desktop`] and [`Element`], so the tests run their
//! searches over a made-up tree; [`com`] is the real desktop, through UI Automation's COM interfaces.

use std::collections::HashSet;
use std::fmt;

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
    /// `Current.ControlType`, as UI Automation's control type ID.
    fn control_type(&self) -> Result<i32, Failure>;
    /// `Current.IsPassword`.
    fn is_password(&self) -> Result<bool, Failure>;
    /// `GetCurrentPattern(InvokePattern.Pattern).Invoke()`.
    fn invoke(&self) -> Result<(), Failure>;
    /// `SetFocus()`: refused for an element that cannot take the keyboard focus.
    fn set_focus(&self) -> Result<(), Failure>;
    /// `GetCurrentPattern(ValuePattern.Pattern).SetValue(value)`.
    fn set_value(&self, value: &str) -> Result<(), Failure>;
}

/// The rest of what the scripts used: the desktop, the processes, the keyboard and the clock.
pub trait Desktop {
    type Element: Element;
    /// `AutomationElement.RootElement`: the desktop.
    fn root(&self) -> Result<Self::Element, Failure>;
    /// `Get-Process <name> -ErrorAction SilentlyContinue`: the IDs of its processes (none when there are none).
    fn pids(&self, name: &str) -> HashSet<u32>;
    /// `SendKeys.SendWait("{ENTER}")`: Enter to the window in front.
    fn enter(&self) -> Result<(), Failure>;
    /// `Start-Sleep`.
    fn sleep(&self, seconds: f64);
    /// The clock of the waits, in seconds.
    fn now(&self) -> f64;
}

/// `ControlType.ProgrammaticName` of a control type ID: "ControlType.Button" and so on; empty for one that
/// System.Windows.Automation does not know (it knows those up to Separator).
pub fn control_type_name(id: i32) -> &'static str {
    const NAMES: [&str; 39] = [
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
    usize::try_from(id - 50000)
        .ok()
        .and_then(|i| NAMES.get(i))
        .copied()
        .unwrap_or("")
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

/// The real desktop, through UI Automation's COM interfaces (CUIAutomation), searched in the control view as
/// System.Windows.Automation searches it.
#[cfg(windows)]
pub mod com {
    use std::collections::HashSet;
    use std::mem::ManuallyDrop;
    use std::rc::Rc;

    use windows::core::{Interface, BSTR};
    use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED};
    use windows::Win32::System::Variant::{VariantClear, VARIANT, VT_BSTR};
    use windows::Win32::UI::Accessibility::{
        CUIAutomation, IUIAutomation, IUIAutomationCacheRequest, IUIAutomationCondition, IUIAutomationElement,
        IUIAutomationElementArray, IUIAutomationInvokePattern, IUIAutomationValuePattern, TreeScope,
        TreeScope_Children, TreeScope_Descendants, UIA_AutomationIdPropertyId, UIA_ClassNamePropertyId,
        UIA_InvokePatternId, UIA_ValuePatternId, UIA_PROPERTY_ID,
    };

    use super::{Condition, Failure, Scope, CANNOT_FOCUS, UNSUPPORTED_PATTERN};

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
        fn property(&self, id: UIA_PROPERTY_ID, text: &str) -> windows::core::Result<IUIAutomationCondition> {
            let mut value = VARIANT::default();
            // SAFETY: the VARIANT is made a VT_BSTR holding a BSTR it owns; the condition copies the value, and
            // VariantClear frees the BSTR afterwards.
            unsafe {
                (*value.Anonymous.Anonymous).vt = VT_BSTR;
                (*value.Anonymous.Anonymous).Anonymous.bstrVal = ManuallyDrop::new(BSTR::from(text));
                let made = self.automation.CreatePropertyCondition(id, &value);
                let _ = VariantClear(&mut value);
                made
            }
        }

        fn condition(&self, condition: Condition) -> windows::core::Result<IUIAutomationCondition> {
            // SAFETY: plain calls of the automation object this process made.
            unsafe {
                match condition {
                    Condition::True => self.automation.CreateTrueCondition(),
                    Condition::AutomationId(id) => self.property(UIA_AutomationIdPropertyId, id),
                    Condition::NotAutomationId(id) => self
                        .automation
                        .CreateNotCondition(&self.property(UIA_AutomationIdPropertyId, id)?),
                    Condition::ClassName(name) => self.property(UIA_ClassNamePropertyId, name),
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

        fn pids(&self, name: &str) -> HashSet<u32> {
            crate::guide_run::pids_of(&format!("{name}.exe")).unwrap_or_default()
        }

        fn enter(&self) -> Result<(), Failure> {
            crate::guide_run::key(crate::guide_run::VK_RETURN, false);
            crate::guide_run::key(crate::guide_run::VK_RETURN, true);
            Ok(())
        }

        fn sleep(&self, seconds: f64) {
            thoron_qa::py::sleep(seconds);
        }

        fn now(&self) -> f64 {
            thoron_qa::py::monotonic()
        }
    }

    /// An element of the desktop's tree.
    pub struct ComElement {
        element: IUIAutomationElement,
        uia: Rc<Uia>,
    }

    impl ComElement {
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

    impl super::Element for ComElement {
        fn find_first(&self, scope: Scope, condition: Condition) -> Result<Option<ComElement>, Failure> {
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

        fn find_all(&self, scope: Scope, condition: Condition) -> Result<Vec<ComElement>, Failure> {
            let fail = |e: windows::core::Error| Failure::new("FindAll", 2, words(&e));
            let condition = self.uia.condition(condition).map_err(fail)?;
            // SAFETY: a plain call of an element UI Automation gave, with a condition and a cache request it made.
            match unsafe {
                self.element
                    .FindAllBuildCache(tree_scope(scope), &condition, &self.uia.cache)
            } {
                Ok(found) => self.elements(&found).map_err(fail),
                Err(e) if nothing(&e) => Ok(Vec::new()),
                Err(e) => Err(fail(e)),
            }
        }

        fn process_id(&self) -> Result<u32, Failure> {
            // SAFETY: a plain property read of an element UI Automation gave.
            unsafe { self.element.CurrentProcessId() }
                .map(|pid| pid as u32)
                .map_err(|e| Failure::new("get_ProcessId", 0, words(&e)))
        }

        fn automation_id(&self) -> Result<String, Failure> {
            // SAFETY: a plain property read of an element UI Automation gave.
            unsafe { self.element.CurrentAutomationId() }
                .map(|id| id.to_string())
                .map_err(|e| Failure::new("get_AutomationId", 0, words(&e)))
        }

        fn control_type(&self) -> Result<i32, Failure> {
            // SAFETY: a plain property read of an element UI Automation gave.
            unsafe { self.element.CurrentControlType() }
                .map(|kind| kind.0)
                .map_err(|e| Failure::new("get_ControlType", 0, words(&e)))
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
    }
}
