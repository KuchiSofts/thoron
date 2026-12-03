// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The real backend: the per-user registry through Windows' own functions, read and written as Python's `winreg`
//! does it; `.lnk` files through the shell's own COM objects (IShellLinkW, IPersistFile: what WScript.Shell used
//! under the PowerShell of the Python tool); the running programs through WMI's Win32_Process (what PowerShell's
//! Get-CimInstance read); the desktop's folder through SHGetKnownFolderPath (what
//! `[Environment]::GetFolderPath('Desktop')` asked).

use std::ffi::c_void;
use std::fs;
use std::io;
use std::os::windows::fs::MetadataExt;
use std::path::Path;
use std::ptr::{null, null_mut};

use crate::narrow;
use thoron_win32_process as win32_process;

use crate::{links, paths, shell_link, Backend, Failure, Link, RegValue, Row, Values};

type Hkey = *mut c_void;

/// HKEY_CURRENT_USER: the handle value 0x80000001, sign-extended as Windows' headers make it.
const HKEY_CURRENT_USER: Hkey = 0x8000_0001_u32 as i32 as isize as Hkey;
const KEY_READ: u32 = 0x2_0019;
const KEY_SET_VALUE: u32 = 0x0002;
const ERROR_MORE_DATA: i32 = 234;
const REG_SZ: u32 = 1;
const REG_EXPAND_SZ: u32 = 2;
const REG_DWORD: u32 = 4;
const REG_MULTI_SZ: u32 = 7;
const REG_QWORD: u32 = 11;

#[link(name = "advapi32")]
extern "system" {
    fn RegOpenKeyExW(key: Hkey, subkey: *const u16, options: u32, access: u32, result: *mut Hkey) -> i32;
    fn RegCreateKeyExW(
        key: Hkey,
        subkey: *const u16,
        reserved: u32,
        class: *const u16,
        options: u32,
        access: u32,
        security: *const c_void,
        result: *mut Hkey,
        disposition: *mut u32,
    ) -> i32;
    fn RegCloseKey(key: Hkey) -> i32;
    fn RegQueryInfoKeyW(
        key: Hkey,
        class: *mut u16,
        class_len: *mut u32,
        reserved: *mut u32,
        subkeys: *mut u32,
        max_subkey_len: *mut u32,
        max_class_len: *mut u32,
        values: *mut u32,
        max_value_name_len: *mut u32,
        max_value_len: *mut u32,
        security_len: *mut u32,
        last_write: *mut c_void,
    ) -> i32;
    fn RegEnumValueW(
        key: Hkey,
        index: u32,
        name: *mut u16,
        name_len: *mut u32,
        reserved: *mut u32,
        kind: *mut u32,
        data: *mut u8,
        data_len: *mut u32,
    ) -> i32;
    fn RegEnumKeyExW(
        key: Hkey,
        index: u32,
        name: *mut u16,
        name_len: *mut u32,
        reserved: *mut u32,
        class: *mut u16,
        class_len: *mut u32,
        last_write: *mut c_void,
    ) -> i32;
    fn RegSetValueExW(key: Hkey, name: *const u16, reserved: u32, kind: u32, data: *const u8, size: u32) -> i32;
    fn RegDeleteValueW(key: Hkey, name: *const u16) -> i32;
    fn RegDeleteKeyW(key: Hkey, subkey: *const u16) -> i32;
}

fn wide_z(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

fn os_error(code: i32) -> Failure {
    Failure::Failed(io::Error::from_raw_os_error(code).to_string())
}

/// An open key of HKEY_CURRENT_USER, closed when it goes.
struct Key(Hkey);

impl Drop for Key {
    fn drop(&mut self) {
        // SAFETY: a key this value opened, closed once.
        unsafe { RegCloseKey(self.0) };
    }
}

impl Key {
    fn open(path: &str, access: u32) -> Result<Key, i32> {
        let name = wide_z(path);
        let mut key: Hkey = null_mut();
        // SAFETY: a predefined root, a NUL-terminated path and a place for the handle.
        let status = unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, name.as_ptr(), 0, access, &mut key) };
        if status != 0 {
            return Err(status);
        }
        Ok(Key(key))
    }

    fn create(path: &str, access: u32) -> Result<Key, Failure> {
        let name = wide_z(path);
        let mut key: Hkey = null_mut();
        // SAFETY: a predefined root, a NUL-terminated path, no class or security, a place for the handle.
        let status = unsafe {
            RegCreateKeyExW(
                HKEY_CURRENT_USER,
                name.as_ptr(),
                0,
                null(),
                0,
                access,
                null(),
                &mut key,
                null_mut(),
            )
        };
        if status != 0 {
            return Err(os_error(status));
        }
        Ok(Key(key))
    }

    /// `winreg.EnumValue(key, index)`: None at the end, or on any error (where the Python tool stopped).
    fn value(&self, index: u32) -> Option<(String, RegValue, u32)> {
        let (mut most_name, mut most_data) = (0u32, 0u32);
        // SAFETY: an open key; only the two longest-value sizes are asked for.
        let status = unsafe {
            RegQueryInfoKeyW(
                self.0,
                null_mut(),
                null_mut(),
                null_mut(),
                null_mut(),
                null_mut(),
                null_mut(),
                null_mut(),
                &mut most_name,
                &mut most_data,
                null_mut(),
                null_mut(),
            )
        };
        if status != 0 {
            return None;
        }
        let (name_room, mut data_room) = (most_name + 1, most_data + 1);
        let mut name = vec![0u16; name_room as usize];
        let mut data = vec![0u8; data_room as usize];
        let (mut name_len, mut data_len, mut kind) = (name_room, data_room, 0u32);
        for _ in 0..32 {
            // SAFETY: buffers as long as the sizes given; the call writes the sizes it used.
            let status = unsafe {
                RegEnumValueW(
                    self.0,
                    index,
                    name.as_mut_ptr(),
                    &mut name_len,
                    null_mut(),
                    &mut kind,
                    data.as_mut_ptr(),
                    &mut data_len,
                )
            };
            if status == 0 {
                let end = name.iter().position(|&unit| unit == 0).unwrap_or(name.len());
                data.truncate(data_len as usize);
                return Some((narrow(&name[..end]), reg2py(&data, kind), kind));
            }
            if status != ERROR_MORE_DATA {
                return None;
            }
            data_room = data_room.saturating_mul(2);
            data.resize(data_room as usize, 0);
            (name_len, data_len) = (name_room, data_room);
        }
        None
    }

    /// `winreg.EnumKey(key, index)`: None at the end or on any error.
    fn subkey(&self, index: u32) -> Option<String> {
        // 256 characters and the NUL, as winreg reads them
        let mut name = [0u16; 257];
        let mut len = name.len() as u32;
        // SAFETY: a buffer of the length given; no class or time asked for.
        let status = unsafe {
            RegEnumKeyExW(
                self.0,
                index,
                name.as_mut_ptr(),
                &mut len,
                null_mut(),
                null_mut(),
                null_mut(),
                null_mut(),
            )
        };
        (status == 0).then(|| narrow(&name[..len as usize]))
    }

    fn set(&self, name: &str, value: &RegValue, kind: u32) -> Result<(), Failure> {
        let data = py2reg(value, kind)?;
        let name = wide_z(name);
        let size = u32::try_from(data.len()).map_err(|_| Failure::Failed("the value is too large".into()))?;
        // SAFETY: an open key, a NUL-terminated name, data of the size given (null when empty).
        let status = unsafe {
            RegSetValueExW(
                self.0,
                name.as_ptr(),
                0,
                kind,
                if data.is_empty() { null() } else { data.as_ptr() },
                size,
            )
        };
        if status != 0 {
            return Err(os_error(status));
        }
        Ok(())
    }
}

/// `winreg`'s Reg2Py: the data of a value as Python holds it.
fn reg2py(data: &[u8], kind: u32) -> RegValue {
    let units = || -> Vec<u16> {
        data.chunks_exact(2)
            .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
            .collect()
    };
    let number = |size: usize| {
        let mut bytes = [0u8; 8];
        let n = data.len().min(size);
        bytes[..n].copy_from_slice(&data[..n]);
        u64::from_le_bytes(bytes)
    };
    match kind {
        REG_DWORD => RegValue::Int(number(4)),
        REG_QWORD => RegValue::Int(number(8)),
        REG_SZ | REG_EXPAND_SZ => {
            let units = units();
            let end = units.iter().position(|&unit| unit == 0).unwrap_or(units.len());
            RegValue::Str(units[..end].to_vec())
        }
        REG_MULTI_SZ => {
            let mut units = units();
            if units.last() == Some(&0) {
                units.pop();
            }
            let mut strings = Vec::new();
            let mut at = 0;
            while at < units.len() {
                let end = units[at..]
                    .iter()
                    .position(|&unit| unit == 0)
                    .map_or(units.len(), |n| at + n);
                strings.push(units[at..end].to_vec());
                at = end + 1;
            }
            RegValue::Multi(strings)
        }
        _ if data.is_empty() => RegValue::None,
        _ => RegValue::Bytes(data.to_vec()),
    }
}

/// `winreg`'s Py2Reg: the bytes Python writes for a value of a kind.
fn py2reg(value: &RegValue, kind: u32) -> Result<Vec<u8>, Failure> {
    let wrong = || Failure::Failed("Could not convert the data to the specified type.".into());
    let utf16 = |units: &[u16]| units.iter().flat_map(|unit| unit.to_le_bytes()).collect::<Vec<u8>>();
    Ok(match (kind, value) {
        (REG_DWORD, RegValue::None) => 0u32.to_le_bytes().to_vec(),
        (REG_DWORD, RegValue::Int(n)) => u32::try_from(*n)
            .map_err(|_| Failure::Failed("Python int too large to convert to C unsigned long".into()))?
            .to_le_bytes()
            .to_vec(),
        (REG_QWORD, RegValue::None) => 0u64.to_le_bytes().to_vec(),
        (REG_QWORD, RegValue::Int(n)) => n.to_le_bytes().to_vec(),
        (REG_SZ | REG_EXPAND_SZ, RegValue::None) => vec![0, 0],
        (REG_SZ | REG_EXPAND_SZ, RegValue::Str(units)) => utf16(&[units.as_slice(), &[0]].concat()),
        (REG_MULTI_SZ, RegValue::None) => vec![0, 0],
        (REG_MULTI_SZ, RegValue::Multi(items)) => {
            let mut units = Vec::new();
            for item in items {
                units.extend_from_slice(item);
                units.push(0);
            }
            units.push(0);
            utf16(&units)
        }
        (REG_DWORD | REG_QWORD | REG_SZ | REG_EXPAND_SZ | REG_MULTI_SZ, _) => return Err(wrong()),
        (_, RegValue::None) => Vec::new(),
        (_, RegValue::Bytes(bytes)) => bytes.clone(),
        (_, other) => {
            let name = match other {
                RegValue::Int(_) => "int",
                RegValue::Str(_) => "str",
                _ => "list",
            };
            return Err(Failure::Failed(format!(
                "Objects of type '{name}' can not be used as binary registry values"
            )));
        }
    })
}

const FILE_ATTRIBUTE_HIDDEN: u32 = 0x2;
const FILE_ATTRIBUTE_DIRECTORY: u32 = 0x10;
const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;

/// `<folder>\<name>`, as .NET's FullName joined them (no second `\` after a folder that ends with one).
fn joined(folder: &str, name: &str) -> String {
    if folder.ends_with(['\\', '/']) {
        format!("{folder}{name}")
    } else {
        format!("{folder}\\{name}")
    }
}

/// The shortcut files in `folder` and the folders below it, as Windows PowerShell's
/// `Get-ChildItem -LiteralPath <folder> -Recurse -Filter *.lnk -File` (without -Force) listed them: a folder's
/// own shortcuts in the order Windows lists its entries, then each of its folders the same way, in that order. A
/// hidden file is not listed and a hidden folder not entered, nor a folder that is a link to another (a junction
/// or a symbolic link); a folder that cannot be read is passed over without a word.
pub fn link_files(folder: &str, found: &mut Vec<String>) {
    let Ok(entries) = fs::read_dir(folder) else { return };
    let mut folders = Vec::new();
    for entry in entries.flatten() {
        // the attributes Windows listed the entry with (a link's own)
        let Ok(attributes) = entry.metadata().map(|meta| meta.file_attributes()) else {
            continue;
        };
        let name = entry.file_name().to_string_lossy().into_owned();
        if attributes & FILE_ATTRIBUTE_DIRECTORY != 0 {
            if attributes & (FILE_ATTRIBUTE_HIDDEN | FILE_ATTRIBUTE_REPARSE_POINT) == 0 {
                folders.push(joined(folder, &name));
            }
        } else if attributes & FILE_ATTRIBUTE_HIDDEN == 0 && links::is_link_name(&name) {
            found.push(joined(folder, &name));
        }
    }
    for inner in folders {
        link_files(&inner, found);
    }
}

/// Per-user registry (Windows' functions), .lnk files (the shell's IShellLinkW) and the running programs (WMI's
/// Win32_Process).
#[derive(Default)]
pub struct WindowsBackend;

impl WindowsBackend {
    pub fn new() -> WindowsBackend {
        WindowsBackend
    }

    /// Makes a shortcut, for the test that reads and retargets a real one: as WScript.Shell made it with its
    /// TargetPath, Arguments and WorkingDirectory set.
    pub fn create_shortcut_for_test(
        &mut self,
        path: &str,
        target: &str,
        arguments: &str,
        working_dir: &str,
    ) -> Result<(), Failure> {
        let changes = shell_link::Changes {
            target: Some(target.into()),
            arguments: Some(arguments.into()),
            working_dir: Some(working_dir.into()),
            ..shell_link::Changes::default()
        };
        shell_link::write(Path::new(path), &changes).map_err(Failure::Failed)?;
        Ok(())
    }

    /// The folders whose shortcuts are looked at: the desktop, the Start menu and the taskbar pins. The pins are
    /// in Quick Launch's hidden `User Pinned` folder, which the walk (as PowerShell's Get-ChildItem without -Force)
    /// does not enter, so it is named here itself: the Python meant to retarget the pins and never reached them.
    pub fn default_shortcut_dirs(&mut self) -> Result<Vec<String>, Failure> {
        let appdata = std::env::var("APPDATA").map_err(|_| Failure::Failed("KeyError: 'APPDATA'".into()))?;
        Ok(vec![
            shell_link::desktop(),
            paths::join(&appdata, r"Microsoft\Windows\Start Menu\Programs"),
            paths::join(&appdata, r"Microsoft\Internet Explorer\Quick Launch"),
            paths::join(&appdata, r"Microsoft\Internet Explorer\Quick Launch\User Pinned"),
        ])
    }

    /// Every value under `path` and its subkeys, each key's values before its subkeys.
    fn walk(&self, path: &str, rows: &mut Vec<Row>) {
        let Ok(key) = Key::open(path, KEY_READ) else { return };
        let mut index = 0;
        while let Some((name, value, kind)) = key.value(index) {
            rows.push(Row {
                key: path.to_string(),
                name,
                value,
                kind,
            });
            index += 1;
        }
        let mut subkeys = Vec::new();
        while let Some(name) = key.subkey(subkeys.len() as u32) {
            subkeys.push(name);
        }
        drop(key);
        for name in subkeys {
            self.walk(&format!("{path}\\{name}"), rows);
        }
    }
}

impl Backend for WindowsBackend {
    /// The programs of every running process (ExecutablePath), in WMI's order; a process this user cannot read
    /// has none.
    fn processes(&mut self) -> Result<Vec<String>, Failure> {
        let found = win32_process::list(None).map_err(|e| Failure::Failed(e.to_string()))?;
        Ok(found
            .into_iter()
            .filter_map(|process| process.executable_path)
            .filter(|path| !path.is_empty())
            .collect())
    }

    fn read_values(&mut self, roots: &[&str]) -> Result<Vec<Row>, Failure> {
        let mut rows = Vec::new();
        for root in roots {
            self.walk(root, &mut rows);
        }
        Ok(rows)
    }

    fn read_key(&mut self, path: &str) -> Result<Option<Values>, Failure> {
        let Ok(key) = Key::open(path, KEY_READ) else {
            return Ok(None);
        };
        let mut values = Values::new();
        while let Some(value) = key.value(values.len() as u32) {
            values.push(value);
        }
        Ok(Some(values))
    }

    fn set_value(&mut self, path: &str, name: &str, value: &RegValue, kind: u32) -> Result<(), Failure> {
        Key::create(path, KEY_SET_VALUE)?.set(name, value, kind)
    }

    fn write_key(&mut self, path: &str, values: &Values) -> Result<(), Failure> {
        let current = self.read_key(path)?.unwrap_or_default();
        let key = Key::create(path, KEY_SET_VALUE)?;
        for (name, ..) in &current {
            if values.iter().all(|(other, ..)| other != name) {
                let name = wide_z(name);
                // SAFETY: an open key and a NUL-terminated name.
                let status = unsafe { RegDeleteValueW(key.0, name.as_ptr()) };
                if status != 0 {
                    return Err(os_error(status));
                }
            }
        }
        for (name, value, kind) in values {
            key.set(name, value, *kind)?;
        }
        Ok(())
    }

    fn delete_key(&mut self, path: &str) -> Result<(), Failure> {
        let name = wide_z(path);
        // SAFETY: a predefined root and a NUL-terminated path; a key with subkeys is never forced.
        let status = unsafe { RegDeleteKeyW(HKEY_CURRENT_USER, name.as_ptr()) };
        if status != 0 {
            return Err(os_error(status));
        }
        Ok(())
    }

    /// The shortcuts in `dirs` and the folders below them, in that order (a folder that is not there is passed
    /// over), with their target, arguments, working folder and icon.
    fn shortcuts(&mut self, dirs: &[String]) -> Result<Vec<Link>, Failure> {
        let mut links = Vec::new();
        for dir in dirs {
            if !Path::new(dir).is_dir() {
                continue;
            }
            let mut found = Vec::new();
            link_files(dir, &mut found);
            for path in found {
                let shortcut = shell_link::read(Path::new(&path)).map_err(Failure::Failed)?;
                links.push(Link {
                    path,
                    target: shortcut.target,
                    arguments: shortcut.arguments,
                    working_dir: shortcut.working_dir,
                    icon: shortcut.icon,
                });
            }
        }
        Ok(links)
    }

    /// A shortcut retargeted (or put back): its target and working folder set, and its icon when one is given.
    fn set_shortcut(&mut self, path: &str, target: &str, working_dir: &str, icon: &str) -> Result<(), Failure> {
        let changes = shell_link::Changes {
            target: Some(target.into()),
            working_dir: Some(working_dir.into()),
            icon: (!icon.is_empty()).then(|| icon.into()),
            ..shell_link::Changes::default()
        };
        shell_link::write(Path::new(path), &changes).map_err(Failure::Failed)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A key of this test's own under HKEY_CURRENT_USER\Software, removed with its one subkey when the test ends.
    struct TestKey(String);

    impl Drop for TestKey {
        fn drop(&mut self) {
            let mut backend = WindowsBackend::new();
            let _ = backend.delete_key(&format!("{}\\sub", self.0));
            let _ = backend.delete_key(&self.0);
        }
    }

    #[test]
    fn a_round_trip_through_the_real_registry_in_a_test_key() {
        let key = TestKey(format!(r"Software\ThoronTest-{}", std::process::id()));
        let root = key.0.as_str();
        let mut backend = WindowsBackend::new();
        assert_eq!(backend.read_key(root).unwrap(), None);
        let multi = |items: &[&str]| RegValue::Multi(items.iter().map(|item| crate::wide(item)).collect());
        // every kind the program reads and writes, as winreg wrote and read them
        let written: Values = vec![
            (String::new(), RegValue::text("the default"), REG_SZ),
            ("sz".into(), RegValue::text("a \u{fc} \u{1F600} b"), REG_SZ),
            ("expand".into(), RegValue::text(r"%TEMP%\x"), REG_EXPAND_SZ),
            ("dword".into(), RegValue::Int(0xdead_beef), REG_DWORD),
            ("qword".into(), RegValue::Int(u64::MAX), REG_QWORD),
            ("multi".into(), multi(&["a", "", "b"]), REG_MULTI_SZ),
            ("binary".into(), RegValue::Bytes(vec![1, 2, 3]), 3),
            ("empty binary".into(), RegValue::None, 3),
        ];
        for (name, value, kind) in &written {
            backend.set_value(root, name, value, *kind).unwrap();
        }
        let mut read = backend.read_key(root).unwrap().unwrap();
        let mut want = written.clone();
        read.sort_by(|a, b| a.0.cmp(&b.0));
        want.sort_by(|a, b| a.0.cmp(&b.0));
        assert_eq!(read, want);
        // a subkey: read with the key's values first, then its own
        let sub = format!("{root}\\sub");
        backend.set_value(&sub, "x", &RegValue::text("y"), REG_SZ).unwrap();
        let rows = backend.read_values(&[root]).unwrap();
        assert_eq!(rows.len(), written.len() + 1);
        assert!(rows[..written.len()].iter().all(|row| row.key == root));
        assert_eq!(
            rows.last().unwrap(),
            &Row {
                key: sub.clone(),
                name: "x".into(),
                value: RegValue::text("y"),
                kind: REG_SZ,
            }
        );
        // write_key: the key holds exactly the values given afterwards
        let kept: Values = vec![
            (String::new(), RegValue::text("new"), REG_SZ),
            ("dword".into(), RegValue::Int(5), REG_DWORD),
        ];
        backend.write_key(root, &kept).unwrap();
        let mut read = backend.read_key(root).unwrap().unwrap();
        read.sort_by(|a, b| a.0.cmp(&b.0));
        assert_eq!(read, kept);
        // delete_key never forces a key that has subkeys
        assert!(backend.delete_key(root).is_err());
        backend.delete_key(&sub).unwrap();
        backend.delete_key(root).unwrap();
        assert_eq!(backend.read_key(root).unwrap(), None);
        assert!(backend.read_values(&[root]).unwrap().is_empty());
    }

    #[test]
    fn values_read_and_written_as_winreg_does() {
        let utf16 = |text: &str| {
            text.encode_utf16()
                .flat_map(|unit| unit.to_le_bytes())
                .collect::<Vec<u8>>()
        };
        assert_eq!(reg2py(&utf16("a\0junk"), REG_SZ), RegValue::text("a"));
        assert_eq!(reg2py(&utf16("abc"), REG_EXPAND_SZ), RegValue::text("abc"));
        assert_eq!(reg2py(&[1, 2, 0, 0], REG_DWORD), RegValue::Int(0x0201));
        assert_eq!(reg2py(&[], REG_DWORD), RegValue::Int(0));
        assert_eq!(
            reg2py(&[1, 0, 0, 0, 0, 0, 0, 1], REG_QWORD),
            RegValue::Int(0x0100_0000_0000_0001)
        );
        let multi = |items: &[&str]| RegValue::Multi(items.iter().map(|item| crate::wide(item)).collect());
        assert_eq!(reg2py(&utf16("a\0b\0\0"), REG_MULTI_SZ), multi(&["a", "b"]));
        assert_eq!(reg2py(&utf16("a\0\0b\0\0"), REG_MULTI_SZ), multi(&["a", "", "b"]));
        assert_eq!(reg2py(&utf16("a"), REG_MULTI_SZ), multi(&["a"]));
        assert_eq!(reg2py(&utf16("\0"), REG_MULTI_SZ), multi(&[]));
        assert_eq!(reg2py(&[], 3), RegValue::None);
        assert_eq!(reg2py(&[7, 8], 3), RegValue::Bytes(vec![7, 8]));
        assert_eq!(py2reg(&RegValue::text("ab"), REG_SZ).unwrap(), utf16("ab\0"));
        assert_eq!(py2reg(&RegValue::None, REG_SZ).unwrap(), utf16("\0"));
        assert_eq!(py2reg(&multi(&["a", "b"]), REG_MULTI_SZ).unwrap(), utf16("a\0b\0\0"));
        assert_eq!(py2reg(&multi(&[]), REG_MULTI_SZ).unwrap(), utf16("\0"));
        assert_eq!(py2reg(&RegValue::Int(5), REG_DWORD).unwrap(), vec![5, 0, 0, 0]);
        assert_eq!(py2reg(&RegValue::None, 3).unwrap(), Vec::<u8>::new());
        assert_eq!(
            py2reg(&RegValue::text("x"), REG_DWORD).unwrap_err().to_string(),
            "Could not convert the data to the specified type."
        );
        assert_eq!(
            py2reg(&RegValue::Int(1 << 32), REG_DWORD).unwrap_err().to_string(),
            "Python int too large to convert to C unsigned long"
        );
    }
}
