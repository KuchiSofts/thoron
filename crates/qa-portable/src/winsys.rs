// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The Windows calls these checks make through ctypes in Python: processes held and told by their program file,
//! the list of running processes, drive letters and their file systems, the registry's key names and times, a
//! process's memory searched, the processor's features and a drive's free room. On another system each says
//! that it does not apply (an error, or nothing found), as the checks run on Windows only.

#[cfg(windows)]
pub use self::windows::*;

#[cfg(not(windows))]
pub use self::elsewhere::*;

use thoron_qa::error::{Error, Result};

/// The parts of a memory region that `read(offset, into)` could read into `buffer`, as (start, end): the whole
/// region at once, or, when that read fails, a page at a time. A page can be freed or guarded after the region was
/// queried (the process keeps running), and one such page must not hide the rest of the region from the search.
pub fn read_runs(buffer: &mut [u8], mut read: impl FnMut(usize, &mut [u8]) -> Option<usize>) -> Vec<(usize, usize)> {
    const PAGE: usize = 4096;
    if let Some(got) = read(0, buffer) {
        return vec![(0, got.min(buffer.len()))];
    }
    let mut runs = Vec::new();
    let mut start = 0;
    let mut at = 0;
    while at < buffer.len() {
        let n = PAGE.min(buffer.len() - at);
        if read(at, &mut buffer[at..at + n]) != Some(n) {
            if at > start {
                runs.push((start, at));
            }
            start = at + n;
        }
        at += n;
    }
    if buffer.len() > start {
        runs.push((start, buffer.len()));
    }
    runs
}

/// `subprocess.TimeoutExpired(f"process {pid}", timeout)` as `str()` gives it.
pub fn expired(pid: u32, timeout: Option<f64>) -> Error {
    let after = timeout.map_or("None".to_string(), thoron_qa::py::num);
    Error::Expired(format!("Command 'process {pid}' timed out after {after} seconds"))
}

#[cfg(windows)]
mod windows {
    use super::expired;
    use std::ffi::c_void;
    use thoron_qa::error::{Error, Result};

    type Handle = *mut c_void;

    const PROCESS_QUERY_LIMITED_INFORMATION: u32 = 0x1000;
    const PROCESS_QUERY_INFORMATION: u32 = 0x0400;
    const PROCESS_VM_READ: u32 = 0x0010;
    const SYNCHRONIZE: u32 = 0x0010_0000;
    const TH32CS_SNAPPROCESS: u32 = 2;
    const INVALID_HANDLE_VALUE: isize = -1;
    const WAIT_OBJECT_0: u32 = 0;
    const HKEY_CURRENT_USER: isize = 0x8000_0001u32 as i32 as isize;
    const KEY_READ: u32 = 0x20019;

    #[repr(C)]
    struct ProcessEntry {
        size: u32,
        usage: u32,
        pid: u32,
        heap: usize,
        module: u32,
        threads: u32,
        parent: u32,
        priority: i32,
        flags: u32,
        exe: [u16; 260],
    }

    #[repr(C)]
    #[derive(Default)]
    struct MemoryInfo {
        base: u64,
        allocation_base: u64,
        allocation_protect: u32,
        partition: u16,
        pad1: u16,
        size: u64,
        state: u32,
        protect: u32,
        kind: u32,
        pad2: u32,
    }

    #[repr(C)]
    #[derive(Default)]
    struct FileTime {
        low: u32,
        high: u32,
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn OpenProcess(access: u32, inherit: i32, pid: u32) -> Handle;
        fn CloseHandle(handle: Handle) -> i32;
        fn WaitForSingleObject(handle: Handle, ms: u32) -> u32;
        fn QueryFullProcessImageNameW(handle: Handle, flags: u32, name: *mut u16, size: *mut u32) -> i32;
        fn CreateToolhelp32Snapshot(flags: u32, pid: u32) -> Handle;
        fn Process32FirstW(snapshot: Handle, entry: *mut ProcessEntry) -> i32;
        fn Process32NextW(snapshot: Handle, entry: *mut ProcessEntry) -> i32;
        fn GetLogicalDrives() -> u32;
        fn GetVolumeInformationW(
            root: *const u16,
            name: *mut u16,
            name_size: u32,
            serial: *mut u32,
            longest: *mut u32,
            flags: *mut u32,
            file_system: *mut u16,
            file_system_size: u32,
        ) -> i32;
        fn IsProcessorFeaturePresent(feature: u32) -> i32;
        fn VirtualQueryEx(process: Handle, address: u64, info: *mut MemoryInfo, size: usize) -> usize;
        fn ReadProcessMemory(process: Handle, address: u64, buffer: *mut u8, size: usize, read: *mut usize) -> i32;
        fn K32GetMappedFileNameW(process: Handle, address: u64, name: *mut u16, size: u32) -> u32;
        fn GetDiskFreeSpaceExW(dir: *const u16, caller: *mut u64, total: *mut u64, free: *mut u64) -> i32;
        fn GetLastError() -> u32;
    }

    #[link(name = "advapi32")]
    extern "system" {
        fn RegOpenKeyExW(key: isize, sub: *const u16, options: u32, access: u32, out: *mut isize) -> i32;
        fn RegQueryInfoKeyW(
            key: isize,
            class: *mut u16,
            class_size: *mut u32,
            reserved: *mut u32,
            subkeys: *mut u32,
            longest_subkey: *mut u32,
            longest_class: *mut u32,
            values: *mut u32,
            longest_value_name: *mut u32,
            longest_value: *mut u32,
            security: *mut u32,
            written: *mut FileTime,
        ) -> i32;
        fn RegEnumKeyExW(
            key: isize,
            index: u32,
            name: *mut u16,
            name_size: *mut u32,
            reserved: *mut u32,
            class: *mut u16,
            class_size: *mut u32,
            written: *mut FileTime,
        ) -> i32;
        fn RegCloseKey(key: isize) -> i32;
    }

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain([0]).collect()
    }

    fn image_name(handle: Handle) -> Option<String> {
        let mut size = 32768u32;
        let mut text = vec![0u16; size as usize];
        // SAFETY: the buffer and its size in characters are passed together; the handle is open.
        let ok = unsafe { QueryFullProcessImageNameW(handle, 0, text.as_mut_ptr(), &mut size) };
        (ok != 0).then(|| String::from_utf16_lossy(&text[..size as usize]))
    }

    /// `program_of(pid)`: the program file of a process, asked with the right to read that name and nothing
    /// more; None when it cannot be asked.
    pub fn program_of(pid: u32) -> Option<String> {
        // SAFETY: plain call; a null handle is checked before use.
        let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
        if handle.is_null() {
            return None;
        }
        let name = image_name(handle);
        // SAFETY: the handle was opened above and is closed once.
        unsafe { CloseHandle(handle) };
        name
    }

    /// `Started(pid)`: a running process held by an open handle (to wait for it and ask for its program), so its
    /// number is not given to another process while it is held.
    pub struct Started {
        pid: u32,
        handle: Handle,
    }

    impl Started {
        pub fn new(pid: u32) -> Result<Started> {
            // SAFETY: plain call; a null handle is checked before use.
            let handle = unsafe { OpenProcess(SYNCHRONIZE | PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
            if handle.is_null() {
                return Err(Error::Os(format!("process {pid} is not there any more")));
            }
            Ok(Started { pid, handle })
        }

        pub fn pid(&self) -> u32 {
            self.pid
        }

        /// The program file of the process, as Windows names it.
        pub fn program(&self) -> Result<String> {
            if self.handle.is_null() {
                return Err(Error::Os("the program of a process cannot be read".into()));
            }
            image_name(self.handle).ok_or_else(|| Error::Os("the program of a process cannot be read".into()))
        }

        /// `wait(timeout)`: 0 once it has ended; [`Error::Expired`] while it still runs.
        pub fn wait(&self, timeout: Option<f64>) -> Result<i64> {
            let limit = timeout.map_or(0xFFFF_FFFF, |t| (t * 1000.0) as u32);
            // SAFETY: the handle is open while `self` holds it.
            if self.handle.is_null() || unsafe { WaitForSingleObject(self.handle, limit) } != WAIT_OBJECT_0 {
                return Err(expired(self.pid, timeout));
            }
            Ok(0)
        }

        pub fn close(&mut self) {
            if !self.handle.is_null() {
                // SAFETY: the handle was opened in new() and is closed once.
                unsafe { CloseHandle(self.handle) };
                self.handle = std::ptr::null_mut();
            }
        }
    }

    impl Drop for Started {
        fn drop(&mut self) {
            self.close();
        }
    }

    /// Every running process: (number, parent's number, its program's file name).
    pub fn processes() -> Result<Vec<(u32, u32, String)>> {
        // SAFETY: plain call; the snapshot handle is checked, then closed once.
        let snapshot = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
        if snapshot.is_null() || snapshot as isize == INVALID_HANDLE_VALUE {
            return Err(Error::Os("the processes cannot be listed".into()));
        }
        let mut out = Vec::new();
        // SAFETY: the entry is a PROCESSENTRY32W with its size set, as Process32FirstW/NextW ask.
        unsafe {
            let mut entry: ProcessEntry = std::mem::zeroed();
            entry.size = std::mem::size_of::<ProcessEntry>() as u32;
            let mut more = Process32FirstW(snapshot, &mut entry);
            while more != 0 {
                let end = entry.exe.iter().position(|c| *c == 0).unwrap_or(entry.exe.len());
                out.push((entry.pid, entry.parent, String::from_utf16_lossy(&entry.exe[..end])));
                more = Process32NextW(snapshot, &mut entry);
            }
            CloseHandle(snapshot);
        }
        Ok(out)
    }

    /// The drive letters in use, a bit each (A is bit 0).
    pub fn logical_drives() -> u32 {
        // SAFETY: plain call.
        unsafe { GetLogicalDrives() }
    }

    /// The file system Windows reports for a drive ("FAT32", "exFAT", "NTFS"); "" when there is no such drive.
    pub fn file_system(letter: &str) -> String {
        let root = wide(&format!("{letter}:\\"));
        let mut name = [0u16; 261];
        // SAFETY: the root is NUL-terminated; the name buffer and its size are passed together; the other
        // answers are not asked for.
        let ok = unsafe {
            GetVolumeInformationW(
                root.as_ptr(),
                std::ptr::null_mut(),
                0,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                name.as_mut_ptr(),
                name.len() as u32,
            )
        };
        if ok == 0 {
            return String::new();
        }
        let end = name.iter().position(|c| *c == 0).unwrap_or(name.len());
        String::from_utf16_lossy(&name[..end])
    }

    /// Whether the processor has a feature (IsProcessorFeaturePresent; 41: AVX-512).
    pub fn processor_feature(feature: u32) -> bool {
        // SAFETY: plain call.
        unsafe { IsProcessorFeaturePresent(feature) != 0 }
    }

    fn os_error() -> Error {
        Error::from(std::io::Error::last_os_error())
    }

    struct Key(isize);

    impl Drop for Key {
        fn drop(&mut self) {
            // SAFETY: a key this module opened, closed once.
            unsafe { RegCloseKey(self.0) };
        }
    }

    fn open_key(path: &str) -> Result<Key> {
        let name = wide(path);
        let mut key = 0isize;
        // SAFETY: the name is NUL-terminated and `key` a place for the handle.
        let status = unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, name.as_ptr(), 0, KEY_READ, &mut key) };
        if status != 0 {
            return Err(Error::from(std::io::Error::from_raw_os_error(status)));
        }
        Ok(Key(key))
    }

    /// One key: when it was last written (FILETIME as one number) and its children's names.
    fn key_info(path: &str) -> Result<(i64, Vec<String>)> {
        let key = open_key(path)?;
        let (mut count, mut longest) = (0u32, 0u32);
        let mut written = FileTime::default();
        // SAFETY: an open key; the answers asked for have places, the others are null.
        let status = unsafe {
            RegQueryInfoKeyW(
                key.0,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                &mut count,
                &mut longest,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                &mut written,
            )
        };
        if status != 0 {
            return Err(Error::from(std::io::Error::from_raw_os_error(status)));
        }
        let mut children = Vec::new();
        for i in 0..count {
            let mut name = vec![0u16; 256.max(longest as usize + 1)];
            let mut size = name.len() as u32;
            // SAFETY: the buffer and its size in characters are passed together.
            let status = unsafe {
                RegEnumKeyExW(
                    key.0,
                    i,
                    name.as_mut_ptr(),
                    &mut size,
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                )
            };
            if status != 0 {
                return Err(Error::from(std::io::Error::from_raw_os_error(status)));
            }
            children.push(String::from_utf16_lossy(&name[..size as usize]));
        }
        Ok((((written.high as i64) << 32) | written.low as i64, children))
    }

    /// `registry_keys(path)`: every key below `path` of the current user (its own name "" first) with the time of
    /// its last write, in the order they are visited. Read only, no values. None when `path` cannot be read.
    pub fn registry_keys(path: &str) -> Option<Vec<(String, i64)>> {
        fn walk(path: &str, sub: &str, out: &mut Vec<(String, i64)>) -> Result<()> {
            let full = if sub.is_empty() {
                path.to_string()
            } else {
                format!("{path}\\{sub}")
            };
            let (written, children) = key_info(&full)?;
            out.push((sub.to_string(), written));
            for child in children {
                let name = if sub.is_empty() {
                    child
                } else {
                    format!("{sub}\\{child}")
                };
                let _ = walk(path, &name, out);
            }
            Ok(())
        }
        let mut out = Vec::new();
        walk(path, "", &mut out).ok()?;
        Some(out)
    }

    const MEM_COMMIT: u32 = 0x1000;
    const MEM_PRIVATE: u32 = 0x20000;
    const MEM_MAPPED: u32 = 0x40000;
    const MEM_IMAGE: u32 = 0x100_0000;
    const PAGE_NOACCESS: u32 = 0x01;
    const PAGE_GUARD: u32 = 0x100;

    fn kind_name(kind: u32) -> String {
        match kind {
            MEM_PRIVATE => "private".into(),
            MEM_MAPPED => "mapped".into(),
            MEM_IMAGE => "image".into(),
            other => format!("{other:#x}"),
        }
    }

    /// Every place `needle` starts in `data`, overlapping ones too (`data.find(needle, at + 1)` in turn).
    fn finds(data: &[u8], needle: &[u8]) -> Vec<usize> {
        let mut out = Vec::new();
        let Some(&first) = needle.first() else {
            return (0..=data.len()).collect();
        };
        let mut at = 0;
        while at + needle.len() <= data.len() {
            match data[at..=data.len() - needle.len()].iter().position(|b| *b == first) {
                Some(offset) => {
                    let start = at + offset;
                    if data[start..].starts_with(needle) {
                        out.push(start);
                    }
                    at = start + 1;
                }
                None => break,
            }
        }
        out
    }

    /// `find_in_process(pid, needles)`: where each needle lies in the readable memory of `pid`, one line a copy;
    /// the memory itself is never kept.
    pub fn find_in_process(pid: u32, needles: &[(String, Vec<u8>)]) -> Result<Vec<String>> {
        // SAFETY: plain call; a null handle is checked before use.
        let handle = unsafe { OpenProcess(PROCESS_QUERY_INFORMATION | PROCESS_VM_READ, 0, pid) };
        if handle.is_null() {
            // SAFETY: plain call, right after the failed one.
            let code = unsafe { GetLastError() };
            return Err(Error::Os(format!("the browser process could not be opened ({code})")));
        }
        let mut found = Vec::new();
        let mut address = 0u64;
        let mut info = MemoryInfo::default();
        // SAFETY: an open handle; `info` is a MEMORY_BASIC_INFORMATION of the 64-bit layout and its size is
        // passed; each read goes into a buffer of the size passed, and only what was read is looked at.
        unsafe {
            while VirtualQueryEx(handle, address, &mut info, std::mem::size_of::<MemoryInfo>()) != 0 {
                let size = info.size;
                let readable =
                    info.state == MEM_COMMIT && info.protect & (PAGE_NOACCESS | PAGE_GUARD) == 0 && info.protect != 0;
                if readable && size <= 1 << 30 {
                    let mut buffer = vec![0u8; size as usize];
                    let base = info.base;
                    let runs = super::read_runs(&mut buffer, |at, into| {
                        let mut got = 0usize;
                        let ok = ReadProcessMemory(handle, base + at as u64, into.as_mut_ptr(), into.len(), &mut got);
                        (ok != 0).then_some(got)
                    });
                    for (from, to) in runs {
                        let data = &buffer[from..to];
                        for (name, needle) in needles {
                            for at in finds(data, needle).into_iter().map(|at| at + from) {
                                let mut module = String::new();
                                if info.kind == MEM_IMAGE || info.kind == MEM_MAPPED {
                                    let mut file = [0u16; 1024];
                                    let n = K32GetMappedFileNameW(handle, info.base, file.as_mut_ptr(), 1024);
                                    if n != 0 {
                                        let text = String::from_utf16_lossy(&file[..n as usize]);
                                        module = format!(" of {}", text.rsplit('\\').next().unwrap_or(""));
                                    }
                                }
                                found.push(format!(
                                    "{name} in {} memory{module} (protection {:#x}) at offset {at:#x} of a \
                                     {size:#x}-byte region",
                                    kind_name(info.kind),
                                    info.protect
                                ));
                            }
                        }
                    }
                    buffer.iter_mut().for_each(|b| *b = 0);
                    std::hint::black_box(&buffer); // keeps the zeroing from being dropped as a dead store
                }
                let next = info.base.wrapping_add(size);
                if next <= address {
                    break;
                }
                address = next;
            }
            CloseHandle(handle);
        }
        Ok(found)
    }

    /// `shutil.disk_usage(path).free`: the bytes free on the drive of `path`.
    pub fn disk_free(path: &std::path::Path) -> Result<u64> {
        let dir: Vec<u16> = path.as_os_str().to_string_lossy().encode_utf16().chain([0]).collect();
        let (mut caller, mut total, mut free) = (0u64, 0u64, 0u64);
        // SAFETY: the path is NUL-terminated and the three answers have places.
        if unsafe { GetDiskFreeSpaceExW(dir.as_ptr(), &mut caller, &mut total, &mut free) } == 0 {
            return Err(os_error());
        }
        Ok(free)
    }

    #[link(name = "user32")]
    extern "system" {
        fn GetDlgItem(dialog: isize, item: i32) -> isize;
        fn SendMessageW(hwnd: isize, message: u32, wparam: usize, lparam: isize) -> isize;
    }

    /// Whether the dialog has the control `item`.
    pub fn has_item(dialog: isize, item: i32) -> bool {
        // SAFETY: plain call on a window handle; a window that is gone gives null.
        unsafe { GetDlgItem(dialog, item) != 0 }
    }

    /// A dialog's check box ticked (BM_SETCHECK, BST_CHECKED).
    pub fn check(dialog: isize, item: i32) {
        const BM_SETCHECK: u32 = 0x00F1;
        const BST_CHECKED: usize = 1;
        // SAFETY: plain calls on window handles; SendMessageW takes no pointer here.
        unsafe {
            SendMessageW(GetDlgItem(dialog, item), BM_SETCHECK, BST_CHECKED, 0);
        }
    }
}

#[cfg(not(windows))]
mod elsewhere {
    use super::expired;
    use thoron_qa::error::{Error, Result};

    fn not_here() -> Error {
        Error::Os("only on Windows".into())
    }

    pub fn has_item(_dialog: isize, _item: i32) -> bool {
        false
    }

    pub fn check(_dialog: isize, _item: i32) {}

    pub fn program_of(_pid: u32) -> Option<String> {
        None
    }

    pub struct Started {
        pid: u32,
    }

    impl Started {
        pub fn new(_pid: u32) -> Result<Started> {
            Err(not_here())
        }

        pub fn pid(&self) -> u32 {
            self.pid
        }

        pub fn program(&self) -> Result<String> {
            Err(not_here())
        }

        pub fn wait(&self, timeout: Option<f64>) -> Result<i64> {
            Err(expired(self.pid, timeout))
        }

        pub fn close(&mut self) {}
    }

    pub fn processes() -> Result<Vec<(u32, u32, String)>> {
        Err(not_here())
    }

    pub fn logical_drives() -> u32 {
        u32::MAX
    }

    pub fn file_system(_letter: &str) -> String {
        String::new()
    }

    pub fn processor_feature(_feature: u32) -> bool {
        false
    }

    pub fn registry_keys(_path: &str) -> Option<Vec<(String, i64)>> {
        None
    }

    pub fn find_in_process(_pid: u32, _needles: &[(String, Vec<u8>)]) -> Result<Vec<String>> {
        Err(not_here())
    }

    /// `shutil.disk_usage(path).free`: f_bavail * f_frsize of statvfs.
    pub fn disk_free(path: &std::path::Path) -> Result<u64> {
        use std::os::unix::ffi::OsStrExt;
        let name = std::ffi::CString::new(path.as_os_str().as_bytes()).map_err(|e| Error::Value(e.to_string()))?;
        // SAFETY: statvfs fills the zeroed struct it is given; the path is NUL-terminated.
        unsafe {
            let mut buf: libc::statvfs = std::mem::zeroed();
            if libc::statvfs(name.as_ptr(), &mut buf) != 0 {
                return Err(Error::from(std::io::Error::last_os_error()));
            }
            Ok(buf.f_bavail as u64 * buf.f_frsize as u64)
        }
    }
}

/// The result type, for the users of this module.
pub type Outcome<T> = Result<T>;
