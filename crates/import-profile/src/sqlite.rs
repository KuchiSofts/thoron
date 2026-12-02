// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The operating system's own SQLite, to count and check the databases of a copied profile: `winsqlite3.dll`
//! from System32 on Windows (only from there, so a DLL beside the program is never loaded in its place), the
//! system's `libsqlite3.so.0` on Linux. Nothing is downloaded or built in, and Windows Update keeps it current.
//! When it cannot be loaded, every query fails, which the report says ("could not be read").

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
type ColumnIntFn = unsafe extern "C" fn(Stmt, c_int) -> i64;
type ColumnTextFn = unsafe extern "C" fn(Stmt, c_int) -> *const c_char;
type FinalizeFn = unsafe extern "C" fn(Stmt) -> c_int;
type ErrcodeFn = unsafe extern "C" fn(Db) -> c_int;
type ExecFn = unsafe extern "C" fn(Db, *const c_char, *const c_void, *mut c_void, *mut *mut c_char) -> c_int;

struct Api {
    open: OpenFn,
    close: CloseFn,
    prepare: PrepareFn,
    step: StepFn,
    column_int: ColumnIntFn,
    column_text: ColumnTextFn,
    finalize: FinalizeFn,
    errcode: ErrcodeFn,
    exec: ExecFn,
}

// SAFETY: the table only holds addresses of functions of a library that stays loaded.
unsafe impl Send for Api {}
unsafe impl Sync for Api {}

const SQLITE_OPEN_READONLY: c_int = 0x01;
const SQLITE_OPEN_READWRITE: c_int = 0x02;
const SQLITE_OPEN_CREATE: c_int = 0x04;
const SQLITE_ROW: c_int = 100;
const SQLITE_CANTOPEN: c_int = 14;

/// Why a query failed: SQLite's result code, or no SQLite at all.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    Missing,
    Code(c_int),
}

impl Error {
    /// The name of the error Python's sqlite3 module raises for it (what the Python tool reported).
    pub fn python_name(self) -> &'static str {
        match self {
            Error::Missing => "no SQLite library",
            Error::Code(code) => match code & 0xFF {
                2 | 12 => "InternalError",
                7 => "MemoryError",
                1 | 3 | 4 | 5 | 6 | 8 | 9 | 10 | 13 | 14 | 15 | 16 | 17 => "OperationalError",
                18 => "DataError",
                19 | 20 => "IntegrityError",
                21 | 25 => "InterfaceError",
                _ => "DatabaseError",
            },
        }
    }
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
        column_int: symbol!(c"sqlite3_column_int64", ColumnIntFn),
        column_text: symbol!(c"sqlite3_column_text", ColumnTextFn),
        finalize: symbol!(c"sqlite3_finalize", FinalizeFn),
        errcode: symbol!(c"sqlite3_errcode", ErrcodeFn),
        exec: symbol!(c"sqlite3_exec", ExecFn),
    })
}

/// An open database.
pub struct Connection {
    api: &'static Api,
    db: Db,
}

/// The first column of a query's first row.
enum Column {
    Int,
    Text,
}

enum Cell {
    Int(i64),
    Text(Option<String>),
}

impl Connection {
    /// The database at `path`: read only, or read and write (created when missing), as Python's
    /// `sqlite3.connect` opens it.
    pub fn open(path: &Path, read_only: bool) -> Result<Connection, Error> {
        let api = api().ok_or(Error::Missing)?;
        #[cfg(windows)]
        let name = path.to_str().map(|text| text.as_bytes().to_vec());
        #[cfg(unix)]
        let name = Some(std::os::unix::ffi::OsStrExt::as_bytes(path.as_os_str()).to_vec());
        let name = name
            .and_then(|bytes| CString::new(bytes).ok())
            .ok_or(Error::Code(SQLITE_CANTOPEN))?;
        let flags = if read_only {
            SQLITE_OPEN_READONLY
        } else {
            SQLITE_OPEN_READWRITE | SQLITE_OPEN_CREATE
        };
        let mut db: Db = std::ptr::null_mut();
        // SAFETY: a NUL-terminated name and a place for the handle; SQLite sets it even when it fails.
        let result = unsafe { (api.open)(name.as_ptr(), &mut db, flags, std::ptr::null()) };
        let connection = Connection { api, db };
        if result != 0 {
            let code = if db.is_null() { result } else { connection.errcode() };
            return Err(Error::Code(code));
        }
        Ok(connection)
    }

    fn errcode(&self) -> c_int {
        // SAFETY: an open handle.
        unsafe { (self.api.errcode)(self.db) }
    }

    fn first(&self, sql: &str, column: Column) -> Result<Option<Cell>, Error> {
        let sql = CString::new(sql).map_err(|_| Error::Code(1))?;
        let mut stmt: Stmt = std::ptr::null_mut();
        // SAFETY: an open handle, a NUL-terminated statement, a place for the prepared statement.
        let result = unsafe { (self.api.prepare)(self.db, sql.as_ptr(), -1, &mut stmt, std::ptr::null_mut()) };
        if result != 0 {
            // SAFETY: finalize takes a null statement too.
            unsafe { (self.api.finalize)(stmt) };
            return Err(Error::Code(self.errcode()));
        }
        // SAFETY: a prepared statement, read only while it is on a row, then finalized once.
        unsafe {
            let step = (self.api.step)(stmt);
            let cell = if step == SQLITE_ROW {
                Some(match column {
                    Column::Int => Cell::Int((self.api.column_int)(stmt, 0)),
                    Column::Text => {
                        let text = (self.api.column_text)(stmt, 0);
                        Cell::Text((!text.is_null()).then(|| CStr::from_ptr(text).to_string_lossy().into_owned()))
                    }
                })
            } else {
                None
            };
            let failed = step != SQLITE_ROW && step != 101;
            (self.api.finalize)(stmt);
            if failed {
                return Err(Error::Code(step));
            }
            Ok(cell)
        }
    }

    /// The integer in the first column of the first row of `sql` (such as `SELECT count(*) FROM t`).
    pub fn integer(&self, sql: &str) -> Result<Option<i64>, Error> {
        Ok(match self.first(sql, Column::Int)? {
            Some(Cell::Int(value)) => Some(value),
            _ => None,
        })
    }

    /// The text in the first column of the first row of `sql` (such as `PRAGMA integrity_check`).
    pub fn text(&self, sql: &str) -> Result<Option<String>, Error> {
        Ok(match self.first(sql, Column::Text)? {
            Some(Cell::Text(value)) => value,
            _ => None,
        })
    }

    /// Runs every statement of `sql`.
    pub fn execute(&self, sql: &str) -> Result<(), Error> {
        let sql = CString::new(sql).map_err(|_| Error::Code(1))?;
        // SAFETY: an open handle and NUL-terminated statements; no callback, no error text asked for.
        let result = unsafe {
            (self.api.exec)(
                self.db,
                sql.as_ptr(),
                std::ptr::null(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
            )
        };
        if result != 0 {
            return Err(Error::Code(self.errcode()));
        }
        Ok(())
    }
}

impl Drop for Connection {
    fn drop(&mut self) {
        if !self.db.is_null() {
            // SAFETY: an open handle, closed once; every statement was finalized.
            unsafe { (self.api.close)(self.db) };
        }
    }
}

/// Whether the system's SQLite could be loaded.
pub fn available() -> bool {
    api().is_some()
}
