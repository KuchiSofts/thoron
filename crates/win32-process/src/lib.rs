// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The running processes as WMI's Win32_Process class gives them: what Thoron's tools read with Windows
//! PowerShell's `Get-CimInstance Win32_Process`, now read through WMI's own COM interfaces (IWbemLocator,
//! IWbemServices), so no tool starts PowerShell for it.
//!
//! [`list`] gives every process in WMI's order with the properties the tools select (its id, its parent, its name,
//! command line and program, its memory and processor time). WMI is asked as Get-CimInstance asks it: in
//! root\cimv2, as the user who runs the tool (impersonated), so a process this user cannot read (another user's, an
//! elevated or protected one) has no command line and no program path, as it had none in PowerShell. The query runs
//! on a thread of its own, so the caller's COM apartment does not matter, and can have a time limit.
//!
//! [`starts_with_ignore_case`] is how the tools compared a program's path with a folder: .NET's
//! `StartsWith(..., OrdinalIgnoreCase)`, Windows' comparison of names without regard to case.
//!
//! `thoron-qa` gives it to the checks as `thoron_qa::win32_process`. It is a crate of its own because a program the
//! release ships reads it too (thoron-exe-rename, which must not carry the checks' thoron-qa), and so does the
//! smoke check of thoron-browser-checks, which needs nothing else of thoron-qa.

use std::fmt;
use std::time::Duration;

/// A process as Win32_Process gives it. A number WMI leaves empty is 0, as the tools read it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Process {
    /// ProcessId.
    pub process_id: u32,
    /// ParentProcessId.
    pub parent_process_id: u32,
    /// Name: the program's file name.
    pub name: Option<String>,
    /// CommandLine: None for a process this user cannot read.
    pub command_line: Option<String>,
    /// ExecutablePath: None for a process this user cannot read.
    pub executable_path: Option<String>,
    /// WorkingSetSize, in bytes.
    pub working_set_size: u64,
    /// PrivatePageCount, in bytes.
    pub private_page_count: u64,
    /// KernelModeTime, in 100 ns.
    pub kernel_mode_time: u64,
    /// UserModeTime, in 100 ns.
    pub user_mode_time: u64,
}

/// Why there is no list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Error {
    /// Not Windows: there is no WMI.
    NotWindows,
    /// WMI did not answer within the time limit.
    TimedOut(Duration),
    /// WMI could not be asked, or refused: its words.
    Failed(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Error::NotWindows => write!(f, "WMI's Win32_Process is Windows'"),
            Error::TimedOut(limit) => write!(
                f,
                "WMI's Win32_Process did not answer within {} seconds",
                limit.as_secs_f64()
            ),
            Error::Failed(words) => write!(f, "WMI's Win32_Process: {words}"),
        }
    }
}

impl std::error::Error for Error {}

/// The properties asked for, in the order [`Process`] has them.
pub const PROPERTIES: [&str; 9] = [
    "ProcessId",
    "ParentProcessId",
    "Name",
    "CommandLine",
    "ExecutablePath",
    "WorkingSetSize",
    "PrivatePageCount",
    "KernelModeTime",
    "UserModeTime",
];

/// The WQL query [`list`] sends.
pub fn query() -> String {
    format!("SELECT {} FROM Win32_Process", PROPERTIES.join(","))
}

/// A property's value as WMI gives it: a text (a uint64 comes as its decimal digits), a number, or nothing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Field {
    Text(String),
    Number(u64),
    Null,
}

impl Field {
    /// The value as a number: a text of decimal digits read, anything else 0.
    pub fn number(&self) -> u64 {
        match self {
            Field::Number(n) => *n,
            Field::Text(text) => text.trim().parse().unwrap_or(0),
            Field::Null => 0,
        }
    }

    /// The value as a text, None for nothing (a number is never a text here).
    pub fn text(&self) -> Option<String> {
        match self {
            Field::Text(text) => Some(text.clone()),
            _ => None,
        }
    }
}

/// A process made of its fields in [`PROPERTIES`]' order (a missing one counts as nothing).
pub fn process_of(fields: &[Field]) -> Process {
    let field = |i: usize| fields.get(i).cloned().unwrap_or(Field::Null);
    Process {
        process_id: field(0).number() as u32,
        parent_process_id: field(1).number() as u32,
        name: field(2).text(),
        command_line: field(3).text(),
        executable_path: field(4).text(),
        working_set_size: field(5).number(),
        private_page_count: field(6).number(),
        kernel_mode_time: field(7).number(),
        user_mode_time: field(8).number(),
    }
}

/// Every process, in WMI's order. `limit`: how long to wait for WMI at most (None: as long as it takes).
pub fn list(limit: Option<Duration>) -> Result<Vec<Process>, Error> {
    #[cfg(windows)]
    {
        let (send, receive) = std::sync::mpsc::channel();
        std::thread::Builder::new()
            .name("win32-process".into())
            .spawn(move || {
                let _ = send.send(wmi::processes());
            })
            .map_err(|e| Error::Failed(e.to_string()))?;
        let gone = || Error::Failed("the thread that asked WMI ended without an answer".into());
        match limit {
            Some(limit) => match receive.recv_timeout(limit) {
                Ok(answer) => answer,
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => Err(Error::TimedOut(limit)),
                Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => Err(gone()),
            },
            None => receive.recv().unwrap_or_else(|_| Err(gone())),
        }
    }
    #[cfg(not(windows))]
    {
        let _ = limit;
        Err(Error::NotWindows)
    }
}

/// .NET's `text.StartsWith(prefix, StringComparison.OrdinalIgnoreCase)`: the first UTF-16 units of `text` are
/// `prefix`'s, each compared without regard to case (Windows' upper case table; elsewhere Unicode's simple upper
/// case mapping).
pub fn starts_with_ignore_case(text: &str, prefix: &str) -> bool {
    let text: Vec<u16> = text.encode_utf16().collect();
    let prefix: Vec<u16> = prefix.encode_utf16().collect();
    text.len() >= prefix.len() && equal_ignore_case(&text[..prefix.len()], &prefix)
}

#[cfg(windows)]
fn equal_ignore_case(a: &[u16], b: &[u16]) -> bool {
    use windows::Win32::Globalization::{CompareStringOrdinal, CSTR_EQUAL};
    if a.is_empty() || b.is_empty() {
        return a.len() == b.len();
    }
    // SAFETY: two slices that live through the call, with their lengths.
    unsafe { CompareStringOrdinal(a, b, true) == CSTR_EQUAL }
}

#[cfg(not(windows))]
fn equal_ignore_case(a: &[u16], b: &[u16]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(x, y)| upper(*x) == upper(*y))
}

/// The simple upper case of one UTF-16 unit (a surrogate, or a letter whose upper case is more than one unit,
/// stays as it is).
#[cfg(not(windows))]
fn upper(unit: u16) -> u16 {
    let Some(c) = char::from_u32(u32::from(unit)) else {
        return unit;
    };
    let mut up = c.to_uppercase();
    match (up.next(), up.next()) {
        (Some(one), None) if (one as u32) <= 0xFFFF => one as u32 as u16,
        _ => unit,
    }
}

/// WMI through its COM interfaces.
#[cfg(windows)]
mod wmi {
    use windows::core::{BSTR, PCWSTR};
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CoSetProxyBlanket, CoUninitialize, CLSCTX_INPROC_SERVER,
        COINIT_MULTITHREADED, EOAC_NONE, RPC_C_AUTHN_LEVEL_CALL, RPC_C_IMP_LEVEL_IMPERSONATE,
    };
    use windows::Win32::System::Variant::{VARIANT, VT_BSTR, VT_I4, VT_I8, VT_UI4, VT_UI8};
    use windows::Win32::System::Wmi::{
        IWbemClassObject, IWbemLocator, WbemLocator, WBEM_FLAG_FORWARD_ONLY, WBEM_FLAG_RETURN_IMMEDIATELY,
        WBEM_GENERIC_FLAG_TYPE, WBEM_INFINITE,
    };

    use super::{process_of, query, Error, Field, Process, PROPERTIES};

    /// RPC_C_AUTHN_WINNT: NTLM, as COM's own calls to WMI on this machine.
    const AUTHN_WINNT: u32 = 10;
    /// RPC_C_AUTHZ_NONE.
    const AUTHZ_NONE: u32 = 0;
    /// How many processes one call of Next fetches.
    const BATCH: usize = 64;

    /// The words of a COM error: its message, or its code when Windows has none (WMI's own codes have none).
    fn words(e: &windows::core::Error) -> String {
        let message = e.message();
        let message = message.trim();
        if message.is_empty() {
            format!("error {:#010x}", e.code().0 as u32)
        } else {
            format!("{message} ({:#010x})", e.code().0 as u32)
        }
    }

    /// A VARIANT as a [`Field`].
    fn field(value: &VARIANT) -> Field {
        // SAFETY: the union is read as the member its type tag names.
        unsafe {
            let inner = &value.Anonymous.Anonymous;
            match inner.vt {
                VT_BSTR => Field::Text(String::from_utf16_lossy(&inner.Anonymous.bstrVal)),
                VT_I4 => Field::Number(u64::from(inner.Anonymous.lVal as u32)),
                VT_UI4 => Field::Number(u64::from(inner.Anonymous.ulVal)),
                VT_I8 => Field::Number(inner.Anonymous.llVal as u64),
                VT_UI8 => Field::Number(inner.Anonymous.ullVal),
                _ => Field::Null,
            }
        }
    }

    fn row(object: &IWbemClassObject) -> Result<Process, Error> {
        let mut fields = Vec::with_capacity(PROPERTIES.len());
        for name in PROPERTIES {
            let mut value = VARIANT::default();
            let name: Vec<u16> = name.encode_utf16().chain([0]).collect();
            // SAFETY: a NUL-terminated name and a VARIANT that the call fills and that frees itself.
            unsafe { object.Get(PCWSTR(name.as_ptr()), 0, &mut value, None, None) }
                .map_err(|e| Error::Failed(words(&e)))?;
            fields.push(field(&value));
        }
        Ok(process_of(&fields))
    }

    fn ask() -> Result<Vec<Process>, Error> {
        let fail = |e: windows::core::Error| Error::Failed(words(&e));
        // SAFETY: COM is started on this thread before (`processes`); WbemLocator is Windows' own class and
        // IWbemLocator its interface; every object is released before COM ends.
        unsafe {
            let locator: IWbemLocator = CoCreateInstance(&WbemLocator, None, CLSCTX_INPROC_SERVER).map_err(fail)?;
            let empty = BSTR::new();
            let services = locator
                .ConnectServer(&BSTR::from(r"ROOT\CIMV2"), &empty, &empty, &empty, 0, &empty, None)
                .map_err(fail)?;
            // as the user who runs the tool, as PowerShell's CIM session asks
            CoSetProxyBlanket(
                &services,
                AUTHN_WINNT,
                AUTHZ_NONE,
                PCWSTR::null(),
                RPC_C_AUTHN_LEVEL_CALL,
                RPC_C_IMP_LEVEL_IMPERSONATE,
                None,
                EOAC_NONE,
            )
            .map_err(fail)?;
            let flags = WBEM_GENERIC_FLAG_TYPE(WBEM_FLAG_FORWARD_ONLY.0 | WBEM_FLAG_RETURN_IMMEDIATELY.0);
            let rows = services
                .ExecQuery(&BSTR::from("WQL"), &BSTR::from(query()), flags, None)
                .map_err(fail)?;
            let mut found = Vec::new();
            loop {
                let mut objects: [Option<IWbemClassObject>; BATCH] = std::array::from_fn(|_| None);
                let mut returned = 0u32;
                let status = rows.Next(WBEM_INFINITE, &mut objects, &mut returned);
                status.ok().map_err(fail)?;
                for object in objects.iter().take(returned as usize).flatten() {
                    found.push(row(object)?);
                }
                // WBEM_S_FALSE: fewer than asked, the end
                if returned == 0 || status.0 != 0 {
                    return Ok(found);
                }
            }
        }
    }

    /// The processes, asked on this thread with COM started for it (a multithreaded apartment) and ended after.
    pub fn processes() -> Result<Vec<Process>, Error> {
        // SAFETY: COM is started once for this thread, and ended once if it started, after every object of
        // `ask` is released.
        unsafe {
            let started = CoInitializeEx(None, COINIT_MULTITHREADED).is_ok();
            let found = ask();
            if started {
                CoUninitialize();
            }
            found
        }
    }
}

#[cfg(test)]
mod tests;
