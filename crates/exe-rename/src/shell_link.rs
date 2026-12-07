// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! Shortcut (`.lnk`) files through the shell's own COM objects (IShellLinkW, IPersistFile): what the tool did with
//! WScript.Shell's `CreateShortcut` in PowerShell, field by field. WScript.Shell loaded the file when there was one
//! (a missing or broken one read as an empty shortcut), read and set the fields through the same shell object, and
//! saved it with IPersistFile; so does this, with WScript.Shell's limits: a target and an icon's file are read and
//! set with at most 259 characters, the arguments with at most 1023, a working folder and a description read with
//! at most 260. The same calls in the same order write the same bytes. One difference, on purpose: a working
//! folder longer than 260 characters is cut to 260 before the shell sees it (the shell let a longer one run over
//! the arguments it held, which WScript.Shell then saved garbled).
//!
//! Unlike WScript.Shell, which took every text through the system's ANSI code page, names and fields with letters
//! outside it are read and written as they are (WScript.Shell read such a shortcut as empty and wrote `?`).

use std::path::Path;

use windows::core::{Interface, HSTRING, PCWSTR};
use windows::Win32::Foundation::MAX_PATH;
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, IPersistFile, CLSCTX_INPROC_SERVER,
    COINIT_APARTMENTTHREADED, STGM_READ,
};
use windows::Win32::UI::Shell::{FOLDERID_Desktop, IShellLinkW, SHGetKnownFolderPath, ShellLink, KNOWN_FOLDER_FLAG};
use windows::Win32::UI::WindowsAndMessaging::SHOW_WINDOW_CMD;

use crate::links::{icon_location, parse_icon_location, truncated, MOST_ARGUMENTS, MOST_PATH, MOST_TEXT};

/// The room the target and the icon's file are read into (MAX_PATH): 259 characters, as WScript.Shell read them.
const PATH_ROOM: usize = MAX_PATH as usize;
/// The room a working folder and a description are read into: the 260 characters the shell gives back, and the end.
const TEXT_ROOM: usize = MAX_PATH as usize + 1;
/// The room the arguments are read into (INFOTIPSIZE): 1023 characters, as WScript.Shell read them.
const ARGUMENTS_ROOM: usize = 1024;

/// A shortcut's fields, as WScript.Shell's shortcut object has them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Shortcut {
    /// TargetPath: the program's path (environment variables expanded); empty for a target that is no file.
    pub target: String,
    /// Arguments.
    pub arguments: String,
    /// WorkingDirectory, as it is stored (environment variables kept).
    pub working_dir: String,
    /// IconLocation: `<file>,<index>` (`,0` for none).
    pub icon: String,
    /// Description.
    pub description: String,
    /// Hotkey, as the shell keeps it: the virtual key in the low byte, the modifiers (HOTKEYF_*) in the high one
    /// (WScript.Shell wrote it as a text such as `Alt+Ctrl+T`; no tool reads or sets it).
    pub hotkey: u16,
    /// WindowStyle: the show command (1 normal, 3 maximized, 7 minimized).
    pub show_command: i32,
}

/// What to set before a shortcut is saved; a field left None keeps what the file had.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Changes {
    pub target: Option<String>,
    pub arguments: Option<String>,
    pub working_dir: Option<String>,
    /// `<file>,<index>` as IconLocation took it (an empty one is refused).
    pub icon: Option<String>,
    pub description: Option<String>,
    pub hotkey: Option<u16>,
    pub show_command: Option<i32>,
}

/// COM started on this thread for as long as it lives (a single-threaded apartment, as PowerShell's), ended once
/// if it started.
struct Com(bool);

impl Com {
    fn start() -> Com {
        // SAFETY: COM started for this thread; a thread whose apartment is set already keeps it (the call fails).
        Com(unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.is_ok())
    }
}

impl Drop for Com {
    fn drop(&mut self) {
        if self.0 {
            // SAFETY: once for the start above, after every object made under it is released.
            unsafe { CoUninitialize() };
        }
    }
}

/// The words of a COM error: its message and its code.
fn words(e: &windows::core::Error) -> String {
    let message = e.message();
    let message = message.trim();
    if message.is_empty() {
        format!("error {:#010x}", e.code().0 as u32)
    } else {
        format!("{message} ({:#010x})", e.code().0 as u32)
    }
}

/// The text before the first NUL of a buffer a call filled.
fn filled(buffer: &[u16]) -> String {
    let end = buffer.iter().position(|&unit| unit == 0).unwrap_or(buffer.len());
    String::from_utf16_lossy(&buffer[..end])
}

/// A shell link object holding `path`'s shortcut, loaded when it can be (else empty, as WScript.Shell left it).
/// The object is used under `_com`, which outlives it.
fn open(path: &Path, _com: &Com) -> Result<(IShellLinkW, IPersistFile, HSTRING), String> {
    let name = HSTRING::from(path.as_os_str());
    // SAFETY: ShellLink is the shell's own class and IShellLinkW its interface; COM is started (`_com`).
    unsafe {
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).map_err(|e| words(&e))?;
        let file: IPersistFile = link.cast().map_err(|e| words(&e))?;
        // a missing or broken file is an empty shortcut, as it was
        let _ = file.Load(PCWSTR(name.as_ptr()), STGM_READ);
        Ok((link, file, name))
    }
}

fn fields(link: &IShellLinkW) -> Shortcut {
    let mut path = [0u16; PATH_ROOM];
    let mut text = [0u16; TEXT_ROOM];
    let mut arguments = [0u16; ARGUMENTS_ROOM];
    let mut icon = [0u16; PATH_ROOM];
    let mut index = 0i32;
    // SAFETY: buffers whose lengths the calls are given, each empty before its call.
    unsafe {
        let _ = link.GetPath(&mut path, std::ptr::null_mut(), 0);
        let target = filled(&path);
        let _ = link.GetArguments(&mut arguments);
        let _ = link.GetWorkingDirectory(&mut text);
        let working_dir = filled(&text);
        text.fill(0);
        let _ = link.GetDescription(&mut text);
        let description = filled(&text);
        if link.GetIconLocation(&mut icon, &mut index).is_err() {
            index = 0;
        }
        Shortcut {
            target,
            arguments: filled(&arguments),
            working_dir,
            icon: icon_location(&filled(&icon), index),
            description,
            hotkey: link.GetHotkey().unwrap_or(0),
            show_command: link.GetShowCmd().map_or(1, |command| command.0),
        }
    }
}

/// The shortcut at `path` (an empty one when there is none or it cannot be read).
pub fn read(path: &Path) -> Result<Shortcut, String> {
    let com = Com::start();
    let (link, _file, _name) = open(path, &com)?;
    Ok(fields(&link))
}

/// The shortcut at `path` (made when there is none) with `changes` set, saved; what it then holds.
pub fn write(path: &Path, changes: &Changes) -> Result<Shortcut, String> {
    let com = Com::start();
    let (link, file, name) = open(path, &com)?;
    let fail = |e: windows::core::Error| words(&e);
    // SAFETY: NUL-terminated texts that live through each call, on an object made above.
    unsafe {
        if let Some(target) = &changes.target {
            link.SetPath(&HSTRING::from(truncated(target, MOST_PATH)))
                .map_err(fail)?;
        }
        if let Some(arguments) = &changes.arguments {
            link.SetArguments(&HSTRING::from(truncated(arguments, MOST_ARGUMENTS)))
                .map_err(fail)?;
        }
        if let Some(working_dir) = &changes.working_dir {
            link.SetWorkingDirectory(&HSTRING::from(truncated(working_dir, MOST_TEXT)))
                .map_err(fail)?;
        }
        if let Some(icon) = &changes.icon {
            let Some((icon_path, index)) = parse_icon_location(icon) else {
                return Err("Value does not fall within the expected range.".into());
            };
            link.SetIconLocation(&HSTRING::from(truncated(&icon_path, MOST_PATH)), index)
                .map_err(fail)?;
        }
        if let Some(description) = &changes.description {
            link.SetDescription(&HSTRING::from(description.as_str()))
                .map_err(fail)?;
        }
        if let Some(hotkey) = changes.hotkey {
            link.SetHotkey(hotkey).map_err(fail)?;
        }
        if let Some(command) = changes.show_command {
            link.SetShowCmd(SHOW_WINDOW_CMD(command)).map_err(fail)?;
        }
        file.Save(PCWSTR(name.as_ptr()), true)
            .map_err(|e| format!("Unable to save shortcut \"{}\": {}", path.display(), words(&e)))?;
    }
    Ok(fields(&link))
}

/// The desktop's folder, as `[Environment]::GetFolderPath('Desktop')` gave it: the current user's, empty when
/// Windows has none.
pub fn desktop() -> String {
    // SAFETY: a known folder's id; the text Windows gives is freed with CoTaskMemFree once read.
    unsafe {
        match SHGetKnownFolderPath(&FOLDERID_Desktop, KNOWN_FOLDER_FLAG(0), None) {
            Ok(text) => {
                let path = String::from_utf16_lossy(text.as_wide());
                CoTaskMemFree(Some(text.as_ptr() as *const _));
                path
            }
            Err(_) => String::new(),
        }
    }
}
