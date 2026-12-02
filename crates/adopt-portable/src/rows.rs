// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! Every row of one column of a database, read with the operating system's own SQLite as `thoron_common::sqlite`
//! loads it (`winsqlite3.dll` from System32 on Windows, the system's `libsqlite3.so.0` on Linux). That module
//! reads the first row's integer or text; the takeover needs every encrypted value of a table, so this reads
//! cells of any type, and SQLite's own words when it fails (what Python's sqlite3 module reported).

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
type StepFn = unsafe extern "C" fn(Stmt) -> c_int;
type ColumnIntFn = unsafe extern "C" fn(Stmt, c_int) -> c_int;
type ColumnInt64Fn = unsafe extern "C" fn(Stmt, c_int) -> i64;
type ColumnDoubleFn = unsafe extern "C" fn(Stmt, c_int) -> f64;
type ColumnBlobFn = unsafe extern "C" fn(Stmt, c_int) -> *const c_void;
type ColumnTextFn = unsafe extern "C" fn(Stmt, c_int) -> *const u8;
type ErrmsgFn = unsafe extern "C" fn(Db) -> *const c_char;

struct Api {
    open: OpenFn,
    close: CloseFn,
    prepare: PrepareFn,
    step: StepFn,
    column_type: ColumnIntFn,
    column_int: ColumnInt64Fn,
    column_double: ColumnDoubleFn,
    column_blob: ColumnBlobFn,
    column_text: ColumnTextFn,
    column_bytes: ColumnIntFn,
    finalize: StepFn,
    errmsg: ErrmsgFn,
}

// SAFETY: the table only holds addresses of functions of a library that stays loaded.
unsafe impl Send for Api {}
unsafe impl Sync for Api {}

const SQLITE_OPEN_READONLY: c_int = 0x01;
const SQLITE_ROW: c_int = 100;
const SQLITE_DONE: c_int = 101;
const SQLITE_INTEGER: c_int = 1;
const SQLITE_FLOAT: c_int = 2;
const SQLITE_TEXT: c_int = 3;
const SQLITE_BLOB: c_int = 4;

/// One cell, as SQLite stores it.
#[derive(Debug, Clone, PartialEq)]
pub enum Cell {
    Null,
    Integer(i64),
    Float(f64),
    Text(Vec<u8>),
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
        step: symbol!(c"sqlite3_step", StepFn),
        column_type: symbol!(c"sqlite3_column_type", ColumnIntFn),
        column_int: symbol!(c"sqlite3_column_int64", ColumnInt64Fn),
        column_double: symbol!(c"sqlite3_column_double", ColumnDoubleFn),
        column_blob: symbol!(c"sqlite3_column_blob", ColumnBlobFn),
        column_text: symbol!(c"sqlite3_column_text", ColumnTextFn),
        column_bytes: symbol!(c"sqlite3_column_bytes", ColumnIntFn),
        finalize: symbol!(c"sqlite3_finalize", StepFn),
        errmsg: symbol!(c"sqlite3_errmsg", ErrmsgFn),
    })
}

struct Connection {
    api: &'static Api,
    db: Db,
}

impl Drop for Connection {
    fn drop(&mut self) {
        if !self.db.is_null() {
            // SAFETY: an open handle, closed once; every statement was finalized.
            unsafe { (self.api.close)(self.db) };
        }
    }
}

impl Connection {
    fn message(&self) -> String {
        if self.db.is_null() {
            return "out of memory".into();
        }
        // SAFETY: an open handle; SQLite's message is NUL-terminated and valid until the next call.
        let text = unsafe { (self.api.errmsg)(self.db) };
        if text.is_null() {
            return "out of memory".into();
        }
        // SAFETY: as above.
        unsafe { CStr::from_ptr(text) }.to_string_lossy().into_owned()
    }
}

/// The first column of every row `sql` gives from the database at `path`, opened read only (by its path, never as
/// a `file:` address, so a `#` or `?` in it is a name). An error is SQLite's message.
pub fn column(path: &Path, sql: &str) -> Result<Vec<Cell>, String> {
    let api = api().ok_or_else(|| "the system's SQLite could not be loaded".to_string())?;
    #[cfg(windows)]
    let name = path.to_str().map(|text| text.as_bytes().to_vec());
    #[cfg(unix)]
    let name = Some(std::os::unix::ffi::OsStrExt::as_bytes(path.as_os_str()).to_vec());
    let name = name
        .and_then(|bytes| CString::new(bytes).ok())
        .ok_or_else(|| "unable to open database file".to_string())?;
    let mut connection = Connection {
        api,
        db: std::ptr::null_mut(),
    };
    // SAFETY: a NUL-terminated name and a place for the handle; SQLite sets it even when it fails.
    let result = unsafe {
        (api.open)(
            name.as_ptr(),
            &mut connection.db,
            SQLITE_OPEN_READONLY,
            std::ptr::null(),
        )
    };
    if result != 0 {
        return Err(connection.message());
    }
    let sql = CString::new(sql).map_err(|_| "the statement holds a NUL".to_string())?;
    let mut stmt: Stmt = std::ptr::null_mut();
    // SAFETY: an open handle, a NUL-terminated statement, a place for the prepared statement.
    let result = unsafe { (api.prepare)(connection.db, sql.as_ptr(), -1, &mut stmt, std::ptr::null_mut()) };
    if result != 0 {
        // SAFETY: finalize takes a null statement too.
        unsafe { (api.finalize)(stmt) };
        return Err(connection.message());
    }
    let mut cells = Vec::new();
    // SAFETY: a prepared statement, its columns read only while it is on a row (each pointer read before the next
    // call on the statement), then finalized once.
    let step = unsafe {
        loop {
            let step = (api.step)(stmt);
            if step != SQLITE_ROW {
                break step;
            }
            let bytes = |pointer: *const u8| {
                let size = (api.column_bytes)(stmt, 0).max(0) as usize;
                if pointer.is_null() || size == 0 {
                    Vec::new()
                } else {
                    std::slice::from_raw_parts(pointer, size).to_vec()
                }
            };
            cells.push(match (api.column_type)(stmt, 0) {
                SQLITE_INTEGER => Cell::Integer((api.column_int)(stmt, 0)),
                SQLITE_FLOAT => Cell::Float((api.column_double)(stmt, 0)),
                SQLITE_TEXT => Cell::Text(bytes((api.column_text)(stmt, 0))),
                SQLITE_BLOB => Cell::Blob(bytes((api.column_blob)(stmt, 0).cast())),
                _ => Cell::Null,
            });
        }
    };
    // SAFETY: the statement prepared above, finalized once.
    unsafe { (api.finalize)(stmt) };
    if step != SQLITE_DONE {
        return Err(connection.message());
    }
    Ok(cells)
}
