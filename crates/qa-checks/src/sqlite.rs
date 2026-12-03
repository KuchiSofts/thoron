// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! Every row of a query on a database opened as the profile check opened it with Python's sqlite3:
//! `file:...?mode=ro&immutable=1`, read only and as it is on disk (no lock is taken, no journal or WAL file is
//! read or made, so a browser's profile is never written). The operating system's own SQLite, as in
//! thoron-common: `winsqlite3.dll` from System32 on Windows, `libsqlite3.so.0` on Linux. thoron-common's
//! connection reads one value of the first row and opens plain paths; this one reads whole rows and opens URIs.

use std::ffi::{c_char, c_int, c_void, CStr, CString};
use std::path::Path;
use std::sync::OnceLock;

#[cfg(all(windows, target_arch = "x86"))]
compile_error!("winsqlite3 uses stdcall on 32-bit Windows; Thoron is 64-bit only");

type Db = *mut c_void;
type Stmt = *mut c_void;

type OpenFn = unsafe extern "C" fn(*const c_char, *mut Db, c_int, *const c_char) -> c_int;
type CloseFn = unsafe extern "C" fn(Db) -> c_int;
type PrepareFn = unsafe extern "C" fn(Db, *const c_char, c_int, *mut Stmt, *mut *const c_char) -> c_int;
type StmtFn = unsafe extern "C" fn(Stmt) -> c_int;
type ColumnFn = unsafe extern "C" fn(Stmt, c_int) -> c_int;
type ColumnIntFn = unsafe extern "C" fn(Stmt, c_int) -> i64;
type ColumnDoubleFn = unsafe extern "C" fn(Stmt, c_int) -> f64;
type ColumnBlobFn = unsafe extern "C" fn(Stmt, c_int) -> *const c_void;
type ColumnTextFn = unsafe extern "C" fn(Stmt, c_int) -> *const u8;

struct Api {
    open: OpenFn,
    close: CloseFn,
    prepare: PrepareFn,
    step: StmtFn,
    column_count: StmtFn,
    column_type: ColumnFn,
    column_int: ColumnIntFn,
    column_double: ColumnDoubleFn,
    column_blob: ColumnBlobFn,
    column_text: ColumnTextFn,
    column_bytes: ColumnFn,
    finalize: StmtFn,
}

// SAFETY: the table only holds addresses of functions of a library that stays loaded.
unsafe impl Send for Api {}
unsafe impl Sync for Api {}

const SQLITE_OPEN_READWRITE: c_int = 0x02;
const SQLITE_OPEN_CREATE: c_int = 0x04;
const SQLITE_OPEN_URI: c_int = 0x40;
const SQLITE_ROW: c_int = 100;
const SQLITE_DONE: c_int = 101;
const SQLITE_INTEGER: c_int = 1;
const SQLITE_FLOAT: c_int = 2;
const SQLITE_TEXT: c_int = 3;
const SQLITE_BLOB: c_int = 4;

/// One value of a row.
#[derive(Debug, Clone, PartialEq)]
pub enum Cell {
    Null,
    Int(i64),
    Float(f64),
    /// TEXT, which Python's sqlite3 gives as str (it refuses text that is no UTF-8).
    Text(String),
    Blob(Vec<u8>),
}

fn api() -> Option<&'static Api> {
    static API: OnceLock<Option<Api>> = OnceLock::new();
    API.get_or_init(load).as_ref()
}

#[cfg(windows)]
fn library() -> Option<impl Fn(&CStr) -> *mut c_void> {
    #[link(name = "kernel32")]
    extern "system" {
        fn LoadLibraryExW(name: *const u16, file: *mut c_void, flags: u32) -> *mut c_void;
        fn GetProcAddress(module: *mut c_void, name: *const c_char) -> *mut c_void;
    }
    const LOAD_LIBRARY_SEARCH_SYSTEM32: u32 = 0x0000_0800;
    let name: Vec<u16> = "winsqlite3.dll\0".encode_utf16().collect();
    // SAFETY: a NUL-terminated name; the library stays loaded for the life of the process.
    let module = unsafe { LoadLibraryExW(name.as_ptr(), std::ptr::null_mut(), LOAD_LIBRARY_SEARCH_SYSTEM32) };
    if module.is_null() {
        return None;
    }
    // SAFETY: a loaded module and a NUL-terminated name.
    Some(move |symbol: &CStr| unsafe { GetProcAddress(module, symbol.as_ptr()) })
}

#[cfg(unix)]
fn library() -> Option<impl Fn(&CStr) -> *mut c_void> {
    extern "C" {
        fn dlopen(name: *const c_char, flags: c_int) -> *mut c_void;
        fn dlsym(handle: *mut c_void, name: *const c_char) -> *mut c_void;
    }
    const RTLD_NOW: c_int = 2;
    // SAFETY: a NUL-terminated name; the library stays loaded for the life of the process.
    let handle = unsafe { dlopen(c"libsqlite3.so.0".as_ptr(), RTLD_NOW) };
    if handle.is_null() {
        return None;
    }
    // SAFETY: a loaded library and a NUL-terminated name.
    Some(move |symbol: &CStr| unsafe { dlsym(handle, symbol.as_ptr()) })
}

fn load() -> Option<Api> {
    let find = library()?;
    macro_rules! symbol {
        ($name:literal, $type:ty) => {{
            let address = find($name);
            if address.is_null() {
                return None;
            }
            // SAFETY: the library's own function of that name, with the signature SQLite documents for it.
            unsafe { std::mem::transmute::<*mut c_void, $type>(address) }
        }};
    }
    Some(Api {
        open: symbol!(c"sqlite3_open_v2", OpenFn),
        close: symbol!(c"sqlite3_close", CloseFn),
        prepare: symbol!(c"sqlite3_prepare_v2", PrepareFn),
        step: symbol!(c"sqlite3_step", StmtFn),
        column_count: symbol!(c"sqlite3_column_count", StmtFn),
        column_type: symbol!(c"sqlite3_column_type", ColumnFn),
        column_int: symbol!(c"sqlite3_column_int64", ColumnIntFn),
        column_double: symbol!(c"sqlite3_column_double", ColumnDoubleFn),
        column_blob: symbol!(c"sqlite3_column_blob", ColumnBlobFn),
        column_text: symbol!(c"sqlite3_column_text", ColumnTextFn),
        column_bytes: symbol!(c"sqlite3_column_bytes", ColumnFn),
        finalize: symbol!(c"sqlite3_finalize", StmtFn),
    })
}

/// `path.resolve().as_uri()`: a `file:` URI, every byte but letters, digits, `_.-~/` written as %XX.
pub fn file_uri(path: &Path) -> String {
    let resolved = thoron_common::paths::resolve(path);
    let text = resolved.to_string_lossy().replace('\\', "/");
    let quote = |text: &str| -> String {
        let mut out = String::new();
        for byte in text.bytes() {
            if byte.is_ascii_alphanumeric() || b"_.-~/".contains(&byte) {
                out.push(byte as char);
            } else {
                out.push_str(&format!("%{byte:02X}"));
            }
        }
        out
    };
    let bytes = text.as_bytes();
    if cfg!(windows) && bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        format!("file:///{}{}", &text[..2], quote(&text[2..]))
    } else if cfg!(windows) {
        format!("file:{}", quote(&text))
    } else {
        format!("file://{}", quote(&text))
    }
}

/// Every row of `sql` on the database at `path`, opened `?mode=ro&immutable=1`. None when it cannot be opened or
/// read, or a TEXT value is no UTF-8 (each a `sqlite3.Error` to Python).
pub fn rows(path: &Path, sql: &str) -> Option<Vec<Vec<Cell>>> {
    let api = api()?;
    let uri = CString::new(format!("{}?mode=ro&immutable=1", file_uri(path))).ok()?;
    let sql = CString::new(sql).ok()?;
    let mut db: Db = std::ptr::null_mut();
    let flags = SQLITE_OPEN_READWRITE | SQLITE_OPEN_CREATE | SQLITE_OPEN_URI;
    // SAFETY: a NUL-terminated name and a place for the handle; SQLite sets it even when it fails.
    let opened = unsafe { (api.open)(uri.as_ptr(), &mut db, flags, std::ptr::null()) };
    let found = if opened == 0 { query(api, db, &sql) } else { None };
    if !db.is_null() {
        // SAFETY: a handle SQLite gave, closed once; its statement was finalized.
        unsafe { (api.close)(db) };
    }
    found
}

fn query(api: &Api, db: Db, sql: &CStr) -> Option<Vec<Vec<Cell>>> {
    let mut stmt: Stmt = std::ptr::null_mut();
    // SAFETY: an open handle, a NUL-terminated statement, a place for the prepared statement.
    let prepared = unsafe { (api.prepare)(db, sql.as_ptr(), -1, &mut stmt, std::ptr::null_mut()) };
    if prepared != 0 {
        // SAFETY: finalize takes a null statement too.
        unsafe { (api.finalize)(stmt) };
        return None;
    }
    let mut out = Vec::new();
    let mut ok = true;
    // SAFETY: a prepared statement, read only while it is on a row, then finalized once; each pointer SQLite
    // returns is read for the length it gives, before the next step.
    unsafe {
        loop {
            let step = (api.step)(stmt);
            if step == SQLITE_DONE {
                break;
            }
            if step != SQLITE_ROW {
                ok = false;
                break;
            }
            let mut row = Vec::new();
            for column in 0..(api.column_count)(stmt) {
                let cell = match (api.column_type)(stmt, column) {
                    SQLITE_INTEGER => Cell::Int((api.column_int)(stmt, column)),
                    SQLITE_FLOAT => Cell::Float((api.column_double)(stmt, column)),
                    SQLITE_TEXT => {
                        let text = (api.column_text)(stmt, column);
                        let size = (api.column_bytes)(stmt, column).max(0) as usize;
                        let bytes = if text.is_null() {
                            &[][..]
                        } else {
                            std::slice::from_raw_parts(text, size)
                        };
                        match std::str::from_utf8(bytes) {
                            Ok(text) => Cell::Text(text.to_string()),
                            Err(_) => {
                                ok = false;
                                break;
                            }
                        }
                    }
                    SQLITE_BLOB => {
                        let blob = (api.column_blob)(stmt, column);
                        let size = (api.column_bytes)(stmt, column).max(0) as usize;
                        if blob.is_null() {
                            Cell::Blob(Vec::new())
                        } else {
                            Cell::Blob(std::slice::from_raw_parts(blob.cast::<u8>(), size).to_vec())
                        }
                    }
                    _ => Cell::Null,
                };
                row.push(cell);
            }
            if !ok {
                break;
            }
            out.push(row);
        }
        (api.finalize)(stmt);
    }
    ok.then_some(out)
}
