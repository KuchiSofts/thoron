// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! TLS servers through the system's OpenSSL (`libssl.so.3`), on Linux, for the browser update check's stand-in of
//! github.com inside the test machine: what Python's `ssl` module (OpenSSL too) gave its server there. The library
//! is loaded when it is first needed; nothing is linked in, and every call to it is made here.

use std::ffi::{c_char, c_int, c_void, CString};
use std::io::{self, Read, Write};
use std::net::TcpStream;
use std::os::unix::io::AsRawFd;
use std::path::Path;
use std::sync::OnceLock;

type Method = unsafe extern "C" fn() -> *const c_void;
type CtxNew = unsafe extern "C" fn(*const c_void) -> *mut c_void;
type CtxFile = unsafe extern "C" fn(*mut c_void, *const c_char) -> c_int;
type CtxKey = unsafe extern "C" fn(*mut c_void, *const c_char, c_int) -> c_int;
type SslNew = unsafe extern "C" fn(*mut c_void) -> *mut c_void;
type SetFd = unsafe extern "C" fn(*mut c_void, c_int) -> c_int;
type Accept = unsafe extern "C" fn(*mut c_void) -> c_int;
type Io = unsafe extern "C" fn(*mut c_void, *mut c_void, c_int) -> c_int;
type Free = unsafe extern "C" fn(*mut c_void);
type GetError = unsafe extern "C" fn(*const c_void, c_int) -> c_int;
type Clear = unsafe extern "C" fn();

const RTLD_NOW: c_int = 2;
const SSL_FILETYPE_PEM: c_int = 1;
const SSL_ERROR_WANT_READ: c_int = 2;
const SSL_ERROR_WANT_WRITE: c_int = 3;
const SSL_ERROR_SYSCALL: c_int = 5;

struct Api {
    method: Method,
    ctx_new: CtxNew,
    chain_file: CtxFile,
    key_file: CtxKey,
    ssl_new: SslNew,
    set_fd: SetFd,
    accept: Accept,
    read: Io,
    write: Io,
    shutdown: Accept,
    free: Free,
    get_error: GetError,
    clear_errors: Clear,
}

extern "C" {
    fn dlopen(name: *const c_char, flags: c_int) -> *mut c_void;
    fn dlsym(handle: *mut c_void, name: *const c_char) -> *mut c_void;
}

fn api() -> Option<&'static Api> {
    static API: OnceLock<Option<Api>> = OnceLock::new();
    API.get_or_init(|| {
        let mut handle = std::ptr::null_mut();
        for name in [c"libssl.so.3", c"libssl.so.1.1"] {
            // SAFETY: dlopen takes a NUL-terminated name; a library that is not there gives null.
            handle = unsafe { dlopen(name.as_ptr(), RTLD_NOW) };
            if !handle.is_null() {
                break;
            }
        }
        if handle.is_null() {
            return None;
        }
        let symbol = |name: &std::ffi::CStr| -> Option<*mut c_void> {
            // SAFETY: an open library handle and a NUL-terminated name; a missing symbol gives null.
            let found = unsafe { dlsym(handle, name.as_ptr()) };
            (!found.is_null()).then_some(found)
        };
        // SAFETY: each symbol is OpenSSL's own function of that name, whose C signature is the type it is given.
        unsafe {
            Some(Api {
                method: std::mem::transmute::<*mut c_void, Method>(symbol(c"TLS_server_method")?),
                ctx_new: std::mem::transmute::<*mut c_void, CtxNew>(symbol(c"SSL_CTX_new")?),
                chain_file: std::mem::transmute::<*mut c_void, CtxFile>(symbol(c"SSL_CTX_use_certificate_chain_file")?),
                key_file: std::mem::transmute::<*mut c_void, CtxKey>(symbol(c"SSL_CTX_use_PrivateKey_file")?),
                ssl_new: std::mem::transmute::<*mut c_void, SslNew>(symbol(c"SSL_new")?),
                set_fd: std::mem::transmute::<*mut c_void, SetFd>(symbol(c"SSL_set_fd")?),
                accept: std::mem::transmute::<*mut c_void, Accept>(symbol(c"SSL_accept")?),
                read: std::mem::transmute::<*mut c_void, Io>(symbol(c"SSL_read")?),
                write: std::mem::transmute::<*mut c_void, Io>(symbol(c"SSL_write")?),
                shutdown: std::mem::transmute::<*mut c_void, Accept>(symbol(c"SSL_shutdown")?),
                free: std::mem::transmute::<*mut c_void, Free>(symbol(c"SSL_free")?),
                get_error: std::mem::transmute::<*mut c_void, GetError>(symbol(c"SSL_get_error")?),
                // libcrypto's, found through libssl, which needs it
                clear_errors: std::mem::transmute::<*mut c_void, Clear>(symbol(c"ERR_clear_error")?),
            })
        }
    })
    .as_ref()
}

/// A server's TLS settings: its certificate and key (`context.load_cert_chain(cert, key)`).
pub struct Context {
    ctx: usize,
}

fn c_path(path: &Path) -> io::Result<CString> {
    use std::os::unix::ffi::OsStrExt;
    CString::new(path.as_os_str().as_bytes()).map_err(io::Error::other)
}

impl Context {
    pub fn new(cert: &Path, key: &Path) -> io::Result<Context> {
        let api = api().ok_or_else(|| io::Error::other("OpenSSL (libssl.so.3) could not be loaded"))?;
        // SAFETY: OpenSSL's own functions with the arguments they take; the method is a static table.
        let ctx = unsafe { (api.ctx_new)((api.method)()) };
        if ctx.is_null() {
            return Err(io::Error::other("SSL_CTX_new failed"));
        }
        let (cert, key) = (c_path(cert)?, c_path(key)?);
        // SAFETY: a context just made, and NUL-terminated paths that live through the calls.
        let loaded = unsafe {
            (api.chain_file)(ctx, cert.as_ptr()) == 1 && (api.key_file)(ctx, key.as_ptr(), SSL_FILETYPE_PEM) == 1
        };
        if !loaded {
            return Err(io::Error::other("the certificate or its key could not be loaded"));
        }
        Ok(Context { ctx: ctx as usize })
    }

    /// The TLS handshake on an accepted connection, as the server.
    pub fn accept(&self, stream: TcpStream) -> io::Result<Tls> {
        let api = api().ok_or_else(|| io::Error::other("OpenSSL could not be loaded"))?;
        // SAFETY: the context made in `new`, which lives as long as the program (it is never freed).
        let ssl = unsafe { (api.ssl_new)(self.ctx as *mut c_void) };
        if ssl.is_null() {
            return Err(io::Error::other("SSL_new failed"));
        }
        let tls = Tls {
            ssl: ssl as usize,
            stream,
        };
        // SAFETY: a new SSL object and the socket's descriptor, which `tls` keeps open while the object lives.
        let ok = unsafe { (api.set_fd)(ssl, tls.stream.as_raw_fd()) == 1 && (api.accept)(ssl) == 1 };
        if !ok {
            return Err(io::Error::other("the TLS handshake failed"));
        }
        Ok(tls)
    }
}

/// One connection over TLS.
pub struct Tls {
    ssl: usize,
    stream: TcpStream,
}

impl Tls {
    /// What made SSL_read or SSL_write give `n` (0 or less), as Python's `ssl` takes it: the system's error (a
    /// connection the other end reset) is its OSError, a socket that would block is BlockingIOError; None for the
    /// rest (the other end's close, an end without its close; another failure of TLS, which Python raises as an
    /// SSLError, is taken as the end too). `errno` is read right after the call.
    fn failure(&self, api: &Api, n: c_int, errno: io::Error) -> Option<io::Error> {
        // SAFETY: the connection's SSL object and what the call on it returned.
        match unsafe { (api.get_error)(self.ssl as *const c_void, n) } {
            SSL_ERROR_WANT_READ | SSL_ERROR_WANT_WRITE => Some(io::ErrorKind::WouldBlock.into()),
            SSL_ERROR_SYSCALL if errno.raw_os_error().is_some_and(|e| e != 0) => Some(errno),
            _ => None,
        }
    }
}

/// `sock` for the shared HTTP server, which reads and writes through the TLS and closes the TCP under it.
impl thoron_qa::http::Conn for Tls {
    fn tcp(&self) -> &TcpStream {
        &self.stream
    }
}

impl Read for Tls {
    /// `recv_into` with `suppress_ragged_eofs`: the end of the connection reads as 0 bytes.
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let api = api().ok_or_else(|| io::Error::other("OpenSSL could not be loaded"))?;
        let len = buf.len().min(c_int::MAX as usize) as c_int;
        // SAFETY: no arguments; the thread's queue of OpenSSL errors is emptied, so SSL_get_error tells this call's.
        unsafe { (api.clear_errors)() };
        // SAFETY: the connection's SSL object, and a buffer of at least `len` bytes.
        let n = unsafe { (api.read)(self.ssl as *mut c_void, buf.as_mut_ptr().cast(), len) };
        if n > 0 {
            return Ok(n as usize);
        }
        let errno = io::Error::last_os_error();
        self.failure(api, n, errno).map_or(Ok(0), Err)
    }
}

impl Write for Tls {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        let api = api().ok_or_else(|| io::Error::other("OpenSSL could not be loaded"))?;
        let len = buf.len().min(c_int::MAX as usize) as c_int;
        // SAFETY: no arguments; the thread's queue of OpenSSL errors is emptied, so SSL_get_error tells this call's.
        unsafe { (api.clear_errors)() };
        // SAFETY: the connection's SSL object, and `len` bytes that OpenSSL only reads.
        let n = unsafe { (api.write)(self.ssl as *mut c_void, buf.as_ptr() as *mut c_void, len) };
        if n <= 0 {
            let errno = io::Error::last_os_error();
            return Err(self
                .failure(api, n, errno)
                .unwrap_or_else(|| io::Error::new(io::ErrorKind::BrokenPipe, "the TLS connection closed")));
        }
        Ok(n as usize)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Drop for Tls {
    fn drop(&mut self) {
        if let Some(api) = api() {
            // SAFETY: the connection's SSL object, shut down and freed once; the socket is still open.
            unsafe {
                (api.shutdown)(self.ssl as *mut c_void);
                (api.free)(self.ssl as *mut c_void);
            }
        }
        let _ = self.stream.shutdown(std::net::Shutdown::Both);
    }
}
