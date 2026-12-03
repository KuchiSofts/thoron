// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! A GET over HTTPS as `urllib.request.urlopen` makes it for the breakage check's site list: redirects followed
//! (also from https to http, at most 10), no cookies kept, the system's proxy settings, a time limit for each
//! step, and the final address, the status, the content type and the first bytes of the body given back. On
//! Windows through WinHTTP, the system's own HTTP client; elsewhere it is refused (the site list is made on
//! Windows).

use thoron_qa::error::{Error, Result};

/// What came back.
#[derive(Clone, Debug, PartialEq)]
pub struct Answer {
    /// The address after the redirects (`r.geturl()`).
    pub url: String,
    pub status: u16,
    pub content_type: String,
    /// At most the bytes asked for.
    pub body: Vec<u8>,
}

/// GET `url` with `headers` ("Name: value"), each step within `timeout` seconds; at most `limit` bytes of the
/// body are read.
#[cfg(windows)]
pub fn get(url: &str, user_agent: &str, headers: &[&str], timeout: f64, limit: usize) -> Result<Answer> {
    windows::get(url, user_agent, headers, timeout, limit)
}

/// GET `url`: refused off Windows.
#[cfg(not(windows))]
pub fn get(url: &str, _user_agent: &str, _headers: &[&str], _timeout: f64, _limit: usize) -> Result<Answer> {
    Err(Error::Os(format!(
        "HTTPS is made through WinHTTP, on Windows only: {url}"
    )))
}

/// The host and path of an `https://` address.
pub fn split_https(url: &str) -> Result<(String, u16, String)> {
    let rest = url
        .strip_prefix("https://")
        .ok_or_else(|| Error::Value(format!("unknown url type: {}", thoron_common::python::repr(url))))?;
    let (authority, path) = match rest.find(['/', '?', '#']) {
        Some(i) => (&rest[..i], rest[i..].to_string()),
        None => (rest, "/".to_string()),
    };
    let path = if path.starts_with('/') {
        path
    } else {
        format!("/{path}")
    };
    let path = path.split('#').next().unwrap_or("/").to_string();
    let (host, port) = match authority.strip_prefix('[') {
        // an IPv6 address: [::1]:port
        Some(rest) => match rest.split_once(']') {
            Some((host, port)) => (host, port.strip_prefix(':').unwrap_or("")),
            None => (rest, ""),
        },
        None => authority.rsplit_once(':').unwrap_or((authority, "")),
    };
    let port = match port {
        "" => 443,
        port => port
            .parse()
            .map_err(|_| Error::Value(format!("nonnumeric port: '{port}'")))?,
    };
    if host.is_empty() {
        return Err(Error::Os("no host given".into()));
    }
    Ok((host.to_string(), port, path))
}

#[cfg(windows)]
mod windows {
    use super::{split_https, Answer};
    use thoron_qa::error::{Error, Result};

    type Handle = *mut core::ffi::c_void;

    #[link(name = "winhttp")]
    extern "system" {
        fn WinHttpOpen(agent: *const u16, access: u32, proxy: *const u16, bypass: *const u16, flags: u32) -> Handle;
        fn WinHttpConnect(session: Handle, server: *const u16, port: u16, reserved: u32) -> Handle;
        fn WinHttpOpenRequest(
            connect: Handle,
            verb: *const u16,
            object: *const u16,
            version: *const u16,
            referrer: *const u16,
            accept: *const *const u16,
            flags: u32,
        ) -> Handle;
        fn WinHttpSetOption(handle: Handle, option: u32, buffer: *const core::ffi::c_void, length: u32) -> i32;
        fn WinHttpSetTimeouts(handle: Handle, resolve: i32, connect: i32, send: i32, receive: i32) -> i32;
        fn WinHttpSendRequest(
            request: Handle,
            headers: *const u16,
            headers_length: u32,
            optional: *const core::ffi::c_void,
            optional_length: u32,
            total_length: u32,
            context: usize,
        ) -> i32;
        fn WinHttpReceiveResponse(request: Handle, reserved: *mut core::ffi::c_void) -> i32;
        fn WinHttpQueryHeaders(
            request: Handle,
            level: u32,
            name: *const u16,
            buffer: *mut core::ffi::c_void,
            length: *mut u32,
            index: *mut u32,
        ) -> i32;
        fn WinHttpQueryOption(handle: Handle, option: u32, buffer: *mut core::ffi::c_void, length: *mut u32) -> i32;
        fn WinHttpReadData(request: Handle, buffer: *mut core::ffi::c_void, length: u32, read: *mut u32) -> i32;
        fn WinHttpCloseHandle(handle: Handle) -> i32;
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn GetLastError() -> u32;
    }

    const WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY: u32 = 4;
    const WINHTTP_FLAG_SECURE: u32 = 0x0080_0000;
    const WINHTTP_OPTION_DISABLE_FEATURE: u32 = 63;
    const WINHTTP_DISABLE_COOKIES: u32 = 0x1;
    const WINHTTP_OPTION_REDIRECT_POLICY: u32 = 88;
    const WINHTTP_OPTION_REDIRECT_POLICY_ALWAYS: u32 = 2;
    const WINHTTP_OPTION_URL: u32 = 34;
    const WINHTTP_QUERY_STATUS_CODE: u32 = 19;
    const WINHTTP_QUERY_CONTENT_TYPE: u32 = 1;
    const WINHTTP_QUERY_FLAG_NUMBER: u32 = 0x2000_0000;
    const ERROR_WINHTTP_HEADER_NOT_FOUND: u32 = 12150;

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain([0]).collect()
    }

    /// A WinHTTP handle, closed when dropped.
    struct Owned(Handle);

    impl Drop for Owned {
        fn drop(&mut self) {
            if !self.0.is_null() {
                // SAFETY: the handle came from WinHTTP and is closed once, here.
                unsafe {
                    WinHttpCloseHandle(self.0);
                }
            }
        }
    }

    fn failed(step: &str) -> Error {
        // SAFETY: a plain call that reads this thread's last error.
        let code = unsafe { GetLastError() };
        let text = match code {
            12002 => "The operation timed out".to_string(),
            12007 => "The server name or address could not be resolved".to_string(),
            12029 => "A connection with the server could not be established".to_string(),
            12030 => "The connection with the server was ended abnormally".to_string(),
            12175 => "A security error occurred".to_string(),
            other => format!("WinHTTP error {other}"),
        };
        Error::Os(format!("<urlopen error {step}: [WinError {code}] {text}>"))
    }

    fn handle(raw: Handle, step: &str) -> Result<Owned> {
        if raw.is_null() {
            Err(failed(step))
        } else {
            Ok(Owned(raw))
        }
    }

    fn set_u32(h: &Owned, option: u32, value: u32) {
        // SAFETY: the option takes a DWORD, whose address and size are passed.
        unsafe {
            WinHttpSetOption(
                h.0,
                option,
                &value as *const u32 as *const core::ffi::c_void,
                std::mem::size_of::<u32>() as u32,
            );
        }
    }

    pub fn get(url: &str, user_agent: &str, headers: &[&str], timeout: f64, limit: usize) -> Result<Answer> {
        let (host, port, path) = split_https(url)?;
        let ms = (timeout * 1000.0).round().clamp(1.0, i32::MAX as f64) as i32;
        let (agent, host_w, path_w, verb) = (wide(user_agent), wide(&host), wide(&path), wide("GET"));
        // SAFETY: every pointer is to a NUL-terminated UTF-16 text that lives until the call returns.
        let session = handle(
            unsafe {
                WinHttpOpen(
                    agent.as_ptr(),
                    WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
                    std::ptr::null(),
                    std::ptr::null(),
                    0,
                )
            },
            "open",
        )?;
        // SAFETY: plain values for a handle that is open.
        unsafe {
            WinHttpSetTimeouts(session.0, ms, ms, ms, ms);
        }
        // SAFETY: the host text lives until the call returns.
        let connect = handle(
            unsafe { WinHttpConnect(session.0, host_w.as_ptr(), port, 0) },
            "connect",
        )?;
        // SAFETY: the texts live until the call returns; no referrer and no accept types are passed.
        let request = handle(
            unsafe {
                WinHttpOpenRequest(
                    connect.0,
                    verb.as_ptr(),
                    path_w.as_ptr(),
                    std::ptr::null(),
                    std::ptr::null(),
                    std::ptr::null(),
                    WINHTTP_FLAG_SECURE,
                )
            },
            "request",
        )?;
        set_u32(&request, WINHTTP_OPTION_DISABLE_FEATURE, WINHTTP_DISABLE_COOKIES);
        set_u32(
            &request,
            WINHTTP_OPTION_REDIRECT_POLICY,
            WINHTTP_OPTION_REDIRECT_POLICY_ALWAYS,
        );
        let extra = wide(&headers.iter().map(|h| format!("{h}\r\n")).collect::<String>());
        // SAFETY: the headers are NUL-terminated (length -1 asks WinHTTP to measure them); no body is sent.
        let sent = unsafe {
            WinHttpSendRequest(request.0, extra.as_ptr(), u32::MAX, std::ptr::null(), 0, 0, 0) != 0
                && WinHttpReceiveResponse(request.0, std::ptr::null_mut()) != 0
        };
        if !sent {
            return Err(failed("send"));
        }
        let mut status: u32 = 0;
        let mut size = std::mem::size_of::<u32>() as u32;
        // SAFETY: the buffer is a DWORD and its size is passed.
        let ok = unsafe {
            WinHttpQueryHeaders(
                request.0,
                WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
                std::ptr::null(),
                &mut status as *mut u32 as *mut core::ffi::c_void,
                &mut size,
                std::ptr::null_mut(),
            ) != 0
        };
        if !ok {
            return Err(failed("status"));
        }
        let content_type = query_text(&request, |h, buffer, length| {
            // SAFETY: the buffer and its size in bytes are passed together.
            unsafe {
                WinHttpQueryHeaders(
                    h,
                    WINHTTP_QUERY_CONTENT_TYPE,
                    std::ptr::null(),
                    buffer,
                    length,
                    std::ptr::null_mut(),
                )
            }
        });
        let final_url = query_text(&request, |h, buffer, length| {
            // SAFETY: the buffer and its size in bytes are passed together.
            unsafe { WinHttpQueryOption(h, WINHTTP_OPTION_URL, buffer, length) }
        });
        let mut body = Vec::new();
        let mut chunk = vec![0u8; 65536];
        while body.len() < limit {
            let want = chunk.len().min(limit - body.len()) as u32;
            let mut read: u32 = 0;
            // SAFETY: at most `want` bytes are written into `chunk`, which is larger.
            let ok = unsafe {
                WinHttpReadData(request.0, chunk.as_mut_ptr() as *mut core::ffi::c_void, want, &mut read) != 0
            };
            if !ok {
                return Err(failed("read"));
            }
            if read == 0 {
                break;
            }
            body.extend_from_slice(&chunk[..read as usize]);
        }
        Ok(Answer {
            url: final_url.unwrap_or_else(|| url.to_string()),
            status: status as u16,
            content_type: content_type.unwrap_or_default(),
            body,
        })
    }

    /// A text WinHTTP gives in a buffer it sizes first; None when it has none.
    fn query_text(h: &Owned, query: impl Fn(Handle, *mut core::ffi::c_void, *mut u32) -> i32) -> Option<String> {
        let mut length: u32 = 0;
        query(h.0, std::ptr::null_mut(), &mut length);
        // SAFETY: a plain call that reads this thread's last error.
        if length == 0 || unsafe { GetLastError() } == ERROR_WINHTTP_HEADER_NOT_FOUND {
            return None;
        }
        let mut buffer = vec![0u16; length as usize / 2 + 1];
        let mut size = (buffer.len() * 2) as u32;
        if query(h.0, buffer.as_mut_ptr() as *mut core::ffi::c_void, &mut size) == 0 {
            return None;
        }
        let n = (size as usize / 2).min(buffer.len());
        Some(
            String::from_utf16_lossy(&buffer[..n])
                .trim_end_matches('\0')
                .to_string(),
        )
    }
}
