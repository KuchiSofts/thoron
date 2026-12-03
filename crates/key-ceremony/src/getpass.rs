// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! A passphrase typed at the console without being shown, as Python's getpass reads it: the prompt goes to the
//! console, what is typed is not echoed, and the line end is not part of it. With no console to read from, the
//! line is read from the standard input after a warning, as getpass's fallback does.

use std::io::{self, BufRead, Write};

/// The passphrase typed after `prompt`.
pub fn getpass(prompt: &str) -> io::Result<String> {
    match console::read_hidden(prompt) {
        Ok(Some(text)) => Ok(text),
        Ok(None) | Err(_) => fallback(prompt),
    }
}

fn fallback(prompt: &str) -> io::Result<String> {
    let mut err = io::stderr();
    let _ = writeln!(err, "Warning: Password input may be echoed.");
    let _ = write!(err, "{prompt}");
    let _ = err.flush();
    let mut line = String::new();
    if io::stdin().lock().read_line(&mut line)? == 0 {
        return Err(io::Error::new(io::ErrorKind::UnexpectedEof, "EOF when reading a line"));
    }
    if line.ends_with('\n') {
        line.pop();
        if line.ends_with('\r') {
            line.pop();
        }
    }
    Ok(line)
}

#[cfg(windows)]
mod console {
    use std::ffi::c_void;
    use std::fs::OpenOptions;
    use std::io;
    use std::os::windows::io::AsRawHandle;

    #[link(name = "kernel32")]
    extern "system" {
        fn GetConsoleMode(handle: *mut c_void, mode: *mut u32) -> i32;
        fn SetConsoleMode(handle: *mut c_void, mode: u32) -> i32;
        fn ReadConsoleW(
            handle: *mut c_void,
            buffer: *mut u16,
            length: u32,
            read: *mut u32,
            control: *mut c_void,
        ) -> i32;
        fn WriteConsoleW(
            handle: *mut c_void,
            buffer: *const u16,
            length: u32,
            written: *mut u32,
            reserved: *mut c_void,
        ) -> i32;
    }

    const ENABLE_PROCESSED_INPUT: u32 = 0x1;
    const ENABLE_LINE_INPUT: u32 = 0x2;
    const ENABLE_ECHO_INPUT: u32 = 0x4;

    fn write(handle: *mut c_void, text: &str) {
        let wide: Vec<u16> = text.encode_utf16().collect();
        let mut written = 0u32;
        // SAFETY: the buffer and its length describe `wide`, which lives through the call; the handle is a console
        // output handle that the caller keeps open.
        unsafe {
            WriteConsoleW(
                handle,
                wide.as_ptr(),
                wide.len() as u32,
                &mut written,
                std::ptr::null_mut(),
            );
        }
    }

    /// The line typed at the console with its echo off; None when there is no console.
    pub fn read_hidden(prompt: &str) -> io::Result<Option<String>> {
        let Ok(input) = OpenOptions::new().read(true).write(true).open("CONIN$") else {
            return Ok(None);
        };
        let Ok(output) = OpenOptions::new().write(true).open("CONOUT$") else {
            return Ok(None);
        };
        let (input_handle, output_handle) = (input.as_raw_handle(), output.as_raw_handle());
        let mut mode = 0u32;
        // SAFETY: the handle is the open console input; `mode` is a valid place for the answer.
        if unsafe { GetConsoleMode(input_handle, &mut mode) } == 0 {
            return Ok(None);
        }
        write(output_handle, prompt);
        let hidden = (mode | ENABLE_LINE_INPUT | ENABLE_PROCESSED_INPUT) & !ENABLE_ECHO_INPUT;
        // SAFETY: the handle is the open console input; the mode only turns the echo off.
        unsafe { SetConsoleMode(input_handle, hidden) };
        let mut typed: Vec<u16> = Vec::new();
        let mut buffer = [0u16; 256];
        let result = loop {
            let mut read = 0u32;
            // SAFETY: the buffer and its length describe `buffer`; `read` is a valid place for the count.
            let ok = unsafe {
                ReadConsoleW(
                    input_handle,
                    buffer.as_mut_ptr(),
                    buffer.len() as u32,
                    &mut read,
                    std::ptr::null_mut(),
                )
            };
            if ok == 0 {
                break Err(io::Error::last_os_error());
            }
            if read == 0 {
                break Err(io::Error::new(io::ErrorKind::UnexpectedEof, "EOF when reading a line"));
            }
            typed.extend_from_slice(&buffer[..read as usize]);
            if typed.last() == Some(&(b'\n' as u16)) {
                break Ok(());
            }
        };
        // SAFETY: as above; the mode the console had is given back.
        unsafe { SetConsoleMode(input_handle, mode) };
        write(output_handle, "\r\n");
        buffer.fill(0);
        result?;
        while matches!(typed.last(), Some(&c) if c == b'\n' as u16 || c == b'\r' as u16) {
            typed.pop();
        }
        let text = String::from_utf16_lossy(&typed);
        typed.fill(0);
        Ok(Some(text))
    }
}

#[cfg(unix)]
mod console {
    use std::fs::{File, OpenOptions};
    use std::io::{self, BufRead, BufReader, Write};
    use std::process::Command;

    fn stty(tty: &File, setting: &str) -> bool {
        tty.try_clone()
            .ok()
            .and_then(|input| Command::new("stty").arg(setting).stdin(input).status().ok())
            .is_some_and(|status| status.success())
    }

    /// The line typed at the terminal with its echo off; None when there is no terminal.
    pub fn read_hidden(prompt: &str) -> io::Result<Option<String>> {
        let Ok(tty) = OpenOptions::new().read(true).write(true).open("/dev/tty") else {
            return Ok(None);
        };
        if !stty(&tty, "-echo") {
            return Ok(None);
        }
        let mut out = tty.try_clone()?;
        let _ = write!(out, "{prompt}");
        let _ = out.flush();
        let mut line = String::new();
        let read = BufReader::new(tty.try_clone()?).read_line(&mut line);
        stty(&tty, "echo");
        let _ = writeln!(out);
        if read? == 0 {
            return Err(io::Error::new(io::ErrorKind::UnexpectedEof, "EOF when reading a line"));
        }
        while line.ends_with('\n') || line.ends_with('\r') {
            line.pop();
        }
        Ok(Some(line))
    }
}
