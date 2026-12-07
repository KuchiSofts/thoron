// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The operating system's own SQLite, to count and check the databases of a copied profile: `winsqlite3.dll`
//! from System32 on Windows (only from there, so a DLL beside the program is never loaded in its place), the
//! system's `libsqlite3.so.0` on Linux. Nothing is downloaded or built in, and Windows Update keeps it current.
//! When it cannot be loaded, every query fails, which the report says ("could not be read"). Queries read every row
//! with values of each kind SQLite keeps (as Python's `sqlite3` gives them: None, int, float, str, bytes) and take
//! parameters for their `?` places.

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
type ColumnCountFn = unsafe extern "C" fn(Stmt) -> c_int;
type ColumnTypeFn = unsafe extern "C" fn(Stmt, c_int) -> c_int;
type ColumnDoubleFn = unsafe extern "C" fn(Stmt, c_int) -> f64;
type ColumnBlobFn = unsafe extern "C" fn(Stmt, c_int) -> *const c_void;
type ColumnBytesFn = unsafe extern "C" fn(Stmt, c_int) -> c_int;
type ColumnNameFn = unsafe extern "C" fn(Stmt, c_int) -> *const c_char;
type BindCountFn = unsafe extern "C" fn(Stmt) -> c_int;
type BindNullFn = unsafe extern "C" fn(Stmt, c_int) -> c_int;
type BindIntFn = unsafe extern "C" fn(Stmt, c_int, i64) -> c_int;
type BindDoubleFn = unsafe extern "C" fn(Stmt, c_int, f64) -> c_int;
// the last argument is the destructor; SQLITE_TRANSIENT (-1) has SQLite copy the bytes at once
type BindTextFn = unsafe extern "C" fn(Stmt, c_int, *const c_char, c_int, isize) -> c_int;
type BindBlobFn = unsafe extern "C" fn(Stmt, c_int, *const c_void, c_int, isize) -> c_int;
type ChangesFn = unsafe extern "C" fn(Db) -> c_int;
type ErrmsgFn = unsafe extern "C" fn(Db) -> *const c_char;
type ErrstrFn = unsafe extern "C" fn(c_int) -> *const c_char;
type BusyTimeoutFn = unsafe extern "C" fn(Db, c_int) -> c_int;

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
    column_count: ColumnCountFn,
    column_type: ColumnTypeFn,
    column_double: ColumnDoubleFn,
    column_blob: ColumnBlobFn,
    column_bytes: ColumnBytesFn,
    column_name: ColumnNameFn,
    bind_count: BindCountFn,
    bind_null: BindNullFn,
    bind_int: BindIntFn,
    bind_double: BindDoubleFn,
    bind_text: BindTextFn,
    bind_blob: BindBlobFn,
    changes: ChangesFn,
    errmsg: ErrmsgFn,
    errstr: ErrstrFn,
    busy_timeout: BusyTimeoutFn,
}

// SAFETY: the table only holds addresses of functions of a library that stays loaded.
unsafe impl Send for Api {}
unsafe impl Sync for Api {}

const SQLITE_OPEN_READONLY: c_int = 0x01;
const SQLITE_OPEN_READWRITE: c_int = 0x02;
const SQLITE_OPEN_CREATE: c_int = 0x04;
const SQLITE_OPEN_URI: c_int = 0x40;
const SQLITE_ROW: c_int = 100;
const SQLITE_DONE: c_int = 101;
const SQLITE_CANTOPEN: c_int = 14;
const SQLITE_TOOBIG: c_int = 18;
const SQLITE_INTEGER: c_int = 1;
const SQLITE_FLOAT: c_int = 2;
const SQLITE_TEXT: c_int = 3;
const SQLITE_BLOB: c_int = 4;
const SQLITE_TRANSIENT: isize = -1;
/// How long a query waits for a lock another connection holds (Python's `connect(timeout=5.0)`).
const BUSY_TIMEOUT_MS: c_int = 5000;

/// Why a query failed: SQLite's result code, or no SQLite at all.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    Missing,
    Code(c_int),
    /// The query has another number of `?` places than parameters were given.
    Bindings,
    /// A text column that is not UTF-8.
    Decode,
    /// Another statement after the one to run (only white space and comments may follow it).
    Multiple,
}

impl Error {
    /// The name of the error Python's sqlite3 module raises for it (what the Python tool reported).
    pub fn python_name(self) -> &'static str {
        match self {
            Error::Missing => "no SQLite library",
            Error::Bindings | Error::Multiple => "ProgrammingError",
            Error::Decode => "OperationalError",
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

/// A value of a column, or a parameter of a query, as Python's `sqlite3` gives and takes them: None, int,
/// float, str and bytes.
#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    Null,
    Integer(i64),
    Real(f64),
    Text(String),
    Blob(Vec<u8>),
}

impl Value {
    /// The text of a TEXT value.
    pub fn as_text(&self) -> Option<&str> {
        match self {
            Value::Text(text) => Some(text),
            _ => None,
        }
    }

    /// The number of an INTEGER value.
    pub fn as_integer(&self) -> Option<i64> {
        match self {
            Value::Integer(n) => Some(*n),
            _ => None,
        }
    }

    /// The bytes of a BLOB value.
    pub fn as_blob(&self) -> Option<&[u8]> {
        match self {
            Value::Blob(bytes) => Some(bytes),
            _ => None,
        }
    }
}

impl From<&str> for Value {
    fn from(text: &str) -> Value {
        Value::Text(text.to_string())
    }
}

impl From<String> for Value {
    fn from(text: String) -> Value {
        Value::Text(text)
    }
}

impl From<i64> for Value {
    fn from(n: i64) -> Value {
        Value::Integer(n)
    }
}

impl From<f64> for Value {
    fn from(x: f64) -> Value {
        Value::Real(x)
    }
}

impl From<Vec<u8>> for Value {
    fn from(bytes: Vec<u8>) -> Value {
        Value::Blob(bytes)
    }
}

impl From<&[u8]> for Value {
    fn from(bytes: &[u8]) -> Value {
        Value::Blob(bytes.to_vec())
    }
}

/// The rows of a query: the names of its columns, then its rows in order.
#[derive(Debug, Clone, PartialEq)]
pub struct Rows {
    pub columns: Vec<String>,
    pub rows: Vec<Vec<Value>>,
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
        column_count: symbol!(c"sqlite3_column_count", ColumnCountFn),
        column_type: symbol!(c"sqlite3_column_type", ColumnTypeFn),
        column_double: symbol!(c"sqlite3_column_double", ColumnDoubleFn),
        column_blob: symbol!(c"sqlite3_column_blob", ColumnBlobFn),
        column_bytes: symbol!(c"sqlite3_column_bytes", ColumnBytesFn),
        column_name: symbol!(c"sqlite3_column_name", ColumnNameFn),
        bind_count: symbol!(c"sqlite3_bind_parameter_count", BindCountFn),
        bind_null: symbol!(c"sqlite3_bind_null", BindNullFn),
        bind_int: symbol!(c"sqlite3_bind_int64", BindIntFn),
        bind_double: symbol!(c"sqlite3_bind_double", BindDoubleFn),
        bind_text: symbol!(c"sqlite3_bind_text", BindTextFn),
        bind_blob: symbol!(c"sqlite3_bind_blob", BindBlobFn),
        changes: symbol!(c"sqlite3_changes", ChangesFn),
        errmsg: symbol!(c"sqlite3_errmsg", ErrmsgFn),
        errstr: symbol!(c"sqlite3_errstr", ErrstrFn),
        busy_timeout: symbol!(c"sqlite3_busy_timeout", BusyTimeoutFn),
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
        Connection::open_name(api, &name, flags)
    }

    /// The database a `file:` URI names, as Python's `sqlite3.connect(uri, uri=True)` opens it: read and write,
    /// created when missing, unless the URI's own parameters say otherwise (`mode=ro`, `immutable=1`).
    pub fn open_uri(uri: &str) -> Result<Connection, Error> {
        let api = api().ok_or(Error::Missing)?;
        let name = CString::new(uri).map_err(|_| Error::Code(SQLITE_CANTOPEN))?;
        Connection::open_name(api, &name, SQLITE_OPEN_READWRITE | SQLITE_OPEN_CREATE | SQLITE_OPEN_URI)
    }

    fn open_name(api: &'static Api, name: &CStr, flags: c_int) -> Result<Connection, Error> {
        let mut db: Db = std::ptr::null_mut();
        // SAFETY: a NUL-terminated name and a place for the handle; SQLite sets it even when it fails.
        let result = unsafe { (api.open)(name.as_ptr(), &mut db, flags, std::ptr::null()) };
        let connection = Connection { api, db };
        if result != 0 {
            let code = if db.is_null() { result } else { connection.errcode() };
            return Err(Error::Code(code));
        }
        // a database another connection holds locked is waited for up to 5 seconds, as Python's
        // `sqlite3.connect(timeout=5.0)` waits (its default)
        // SAFETY: an open handle.
        unsafe { (api.busy_timeout)(db, BUSY_TIMEOUT_MS) };
        Ok(connection)
    }

    fn errcode(&self) -> c_int {
        // SAFETY: an open handle.
        unsafe { (self.api.errcode)(self.db) }
    }

    /// SQLite's own words for this connection's last error (`sqlite3_errmsg`, such as "no such table: logins"):
    /// what `str()` of Python's `sqlite3.Error` gave.
    pub fn message(&self) -> String {
        // SAFETY: an open handle; the message is NUL-terminated and copied before the next call on it.
        let text = unsafe { (self.api.errmsg)(self.db) };
        if text.is_null() {
            return "out of memory".into();
        }
        // SAFETY: as above.
        unsafe { CStr::from_ptr(text) }.to_string_lossy().into_owned()
    }

    /// The words for `error`, an error of a query on this connection: SQLite's own ([`Connection::message`]) for
    /// an error of SQLite, else [`error_text`]'s.
    pub fn error_text(&self, error: Error) -> String {
        match error {
            Error::Code(_) => self.message(),
            other => error_text(other),
        }
    }

    /// The one statement of `sql` prepared, as Python's sqlite3 prepares it: refused when another statement
    /// follows it (only white space and comments may). None when `sql` has no statement at all.
    fn prepare(&self, sql: &str) -> Result<Option<Stmt>, Error> {
        let sql = CString::new(sql).map_err(|_| Error::Code(1))?;
        let mut stmt: Stmt = std::ptr::null_mut();
        let mut tail: *const c_char = std::ptr::null();
        // SAFETY: an open handle, a NUL-terminated statement, places for the prepared statement and for where
        // the text after it starts.
        let result = unsafe { (self.api.prepare)(self.db, sql.as_ptr(), -1, &mut stmt, &mut tail) };
        if result != 0 {
            // SAFETY: finalize takes a null statement too.
            unsafe { (self.api.finalize)(stmt) };
            return Err(Error::Code(self.errcode()));
        }
        let rest = if tail.is_null() {
            &[][..]
        } else {
            // SAFETY: SQLite points the tail into `sql`, at or before its NUL, and `sql` lives until the end of
            // this function.
            unsafe { CStr::from_ptr(tail) }.to_bytes()
        };
        if lstrip_sql(rest).is_some() {
            // SAFETY: the statement was prepared above (or is null, which finalize takes too) and is not used again.
            unsafe { (self.api.finalize)(stmt) };
            return Err(Error::Multiple);
        }
        Ok((!stmt.is_null()).then_some(stmt))
    }

    fn first(&self, sql: &str, column: Column) -> Result<Option<Cell>, Error> {
        let Some(stmt) = self.prepare(sql)? else {
            // no statement: no row, as Python's `fetchone()` gives None
            return Ok(None);
        };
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

    /// Every row of the one statement `sql`, with `params` bound to its `?` places in order
    /// (`db.execute(sql, params).fetchall()`, and `cursor.description`'s names).
    pub fn query(&self, sql: &str, params: &[Value]) -> Result<Rows, Error> {
        self.statement(sql, params, true).map(|(rows, _)| rows)
    }

    /// Every row of `sql` with `params` bound ([`Connection::query`] without the names).
    pub fn rows(&self, sql: &str, params: &[Value]) -> Result<Vec<Vec<Value>>, Error> {
        self.query(sql, params).map(|found| found.rows)
    }

    /// Runs the one statement `sql` with `params` bound to its `?` places (`db.execute(sql, params)`): its
    /// cursor's `rowcount`, the number of rows an INSERT, UPDATE, DELETE or REPLACE inserted, changed or deleted,
    /// and -1 for any other statement.
    pub fn run(&self, sql: &str, params: &[Value]) -> Result<i64, Error> {
        let (_, changed) = self.statement(sql, params, false)?;
        Ok(if is_dml(sql.as_bytes()) { changed as i64 } else { -1 })
    }

    fn statement(&self, sql: &str, params: &[Value], keep_rows: bool) -> Result<(Rows, usize), Error> {
        let Some(stmt) = self.prepare(sql)? else {
            // only white space or a comment: no statement, no rows
            return Ok((
                Rows {
                    columns: Vec::new(),
                    rows: Vec::new(),
                },
                0,
            ));
        };
        let found = self.bind_and_step(stmt, params, keep_rows);
        // SAFETY: the statement was prepared above and is finalized once, after its last use.
        unsafe { (self.api.finalize)(stmt) };
        found
    }

    fn bind_and_step(&self, stmt: Stmt, params: &[Value], keep_rows: bool) -> Result<(Rows, usize), Error> {
        // SAFETY: a prepared statement.
        let wanted = unsafe { (self.api.bind_count)(stmt) };
        if usize::try_from(wanted).ok() != Some(params.len()) {
            return Err(Error::Bindings);
        }
        for (i, param) in params.iter().enumerate() {
            let place = i as c_int + 1;
            // SAFETY: a prepared statement and a place it has; SQLITE_TRANSIENT makes SQLite copy text and
            // bytes before the call returns, so they need not outlive it.
            let result = unsafe {
                match param {
                    Value::Null => (self.api.bind_null)(stmt, place),
                    Value::Integer(n) => (self.api.bind_int)(stmt, place, *n),
                    Value::Real(x) => (self.api.bind_double)(stmt, place, *x),
                    Value::Text(text) => {
                        let n = c_int::try_from(text.len()).map_err(|_| Error::Code(SQLITE_TOOBIG))?;
                        (self.api.bind_text)(stmt, place, text.as_ptr().cast(), n, SQLITE_TRANSIENT)
                    }
                    Value::Blob(bytes) => {
                        let n = c_int::try_from(bytes.len()).map_err(|_| Error::Code(SQLITE_TOOBIG))?;
                        (self.api.bind_blob)(stmt, place, bytes.as_ptr().cast(), n, SQLITE_TRANSIENT)
                    }
                }
            };
            if result != 0 {
                return Err(Error::Code(result));
            }
        }
        // SAFETY: a prepared statement; the names stay valid until it is finalized and are copied at once.
        let columns = unsafe {
            let count = (self.api.column_count)(stmt);
            (0..count)
                .map(|i| {
                    let name = (self.api.column_name)(stmt, i);
                    if name.is_null() {
                        String::new()
                    } else {
                        CStr::from_ptr(name).to_string_lossy().into_owned()
                    }
                })
                .collect::<Vec<_>>()
        };
        let mut rows = Vec::new();
        loop {
            // SAFETY: a prepared statement with every place bound.
            let step = unsafe { (self.api.step)(stmt) };
            if step == SQLITE_DONE {
                break;
            }
            if step != SQLITE_ROW {
                return Err(Error::Code(self.errcode()));
            }
            if keep_rows {
                rows.push(self.row(stmt, columns.len())?);
            }
        }
        // SAFETY: an open handle.
        let changed = unsafe { (self.api.changes)(self.db) };
        Ok((Rows { columns, rows }, usize::try_from(changed).unwrap_or(0)))
    }

    fn row(&self, stmt: Stmt, count: usize) -> Result<Vec<Value>, Error> {
        let mut row = Vec::with_capacity(count);
        for i in 0..count as c_int {
            // SAFETY: a statement on a row and a column it has; the bytes are copied before the next step. The
            // length is asked for after the pointer, as SQLite documents.
            let value = unsafe {
                match (self.api.column_type)(stmt, i) {
                    SQLITE_INTEGER => Value::Integer((self.api.column_int)(stmt, i)),
                    SQLITE_FLOAT => Value::Real((self.api.column_double)(stmt, i)),
                    SQLITE_TEXT => {
                        let text = (self.api.column_text)(stmt, i);
                        let n = (self.api.column_bytes)(stmt, i).max(0) as usize;
                        let bytes = if text.is_null() || n == 0 {
                            Vec::new()
                        } else {
                            std::slice::from_raw_parts(text.cast::<u8>(), n).to_vec()
                        };
                        Value::Text(String::from_utf8(bytes).map_err(|_| Error::Decode)?)
                    }
                    SQLITE_BLOB => {
                        let blob = (self.api.column_blob)(stmt, i);
                        let n = (self.api.column_bytes)(stmt, i).max(0) as usize;
                        Value::Blob(if blob.is_null() || n == 0 {
                            Vec::new()
                        } else {
                            std::slice::from_raw_parts(blob.cast::<u8>(), n).to_vec()
                        })
                    }
                    _ => Value::Null,
                }
            };
            row.push(value);
        }
        Ok(row)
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

/// The words for `error` without its connection (a database that could not be opened): SQLite's own for its
/// result code (`sqlite3_errstr`, such as "unable to open database file").
pub fn error_text(error: Error) -> String {
    match (error, api()) {
        (Error::Code(code), Some(api)) => {
            // SAFETY: errstr takes any code and gives a static NUL-terminated text.
            let text = unsafe { (api.errstr)(code) };
            if text.is_null() {
                return "unknown error".into();
            }
            // SAFETY: as above.
            unsafe { CStr::from_ptr(text) }.to_string_lossy().into_owned()
        }
        (Error::Code(_) | Error::Missing, _) => "the system's SQLite could not be loaded".into(),
        (Error::Bindings, _) => "the number of parameters is not the number of ? places".into(),
        (Error::Decode, _) => "a text value is not UTF-8".into(),
        (Error::Multiple, _) => "You can only execute one statement at a time.".into(),
    }
}

/// Python's `lstrip_sql`: where `sql` goes on after white space and comments (`--` to the end of the line,
/// `/* */`), None when nothing else is there (an open comment too).
fn lstrip_sql(sql: &[u8]) -> Option<usize> {
    let mut at = 0;
    while at < sql.len() {
        match sql[at] {
            b' ' | b'\t' | 0x0c | b'\n' | b'\r' => at += 1,
            // a comment to the end of the line, or to `*/`: one that does not end leaves nothing
            b'-' if sql.get(at + 1) == Some(&b'-') => at += 2 + sql[at + 2..].iter().position(|&b| b == b'\n')? + 1,
            b'/' if sql.get(at + 1) == Some(&b'*') => {
                at += 2 + sql[at + 2..].windows(2).position(|pair| pair == b"*/")? + 2
            }
            _ => return Some(at),
        }
    }
    None
}

/// Whether Python's sqlite3 counts the rows of `sql` (`is_dml`): INSERT, UPDATE, DELETE or REPLACE first, in
/// any case, after white space and comments. Its cursor's `rowcount` is -1 for any other statement.
fn is_dml(sql: &[u8]) -> bool {
    let Some(at) = lstrip_sql(sql) else {
        return false;
    };
    let rest = &sql[at..];
    ["insert", "update", "delete", "replace"].iter().any(|word| {
        rest.get(..word.len())
            .is_some_and(|start| start.eq_ignore_ascii_case(word.as_bytes()))
    })
}

/// Every row of `sql` on the database at `path`, opened as Thoron's checks opened a browser's databases with
/// Python's sqlite3 (`sqlite3.connect(path.resolve().as_uri() + "?mode=ro&immutable=1", uri=True)`): read only and
/// as it is on disk, so no lock is taken and no journal or WAL file is read or made. None when it cannot be
/// opened or read, or a text value is not UTF-8 (each a `sqlite3.Error` to Python).
pub fn immutable_rows(path: &Path, sql: &str) -> Option<Vec<Vec<Value>>> {
    let uri = format!("{}?mode=ro&immutable=1", crate::paths::file_uri(path));
    Connection::open_uri(&uri).ok()?.rows(sql, &[]).ok()
}
