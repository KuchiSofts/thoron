// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! `without-admin`: runs a program without administrator rights and ends with its exit code (ROADMAP P3.54).
//!
//! What the Sandbox starts at logon has those rights, and so has every program it starts; an update a person's
//! Thoron installs has not. The program gets this one's token as Windows makes it for a normal user (Safer's level
//! of that name: the administrators' group only denies) with the medium integrity such a program has.

use crate::shared::Inside;

pub const COMMAND: &str = "without-admin";
/// What runs inside the Sandbox.
pub const INSIDE: &[Inside] = &[(COMMAND, main)];

fn main(args: &[String]) -> u8 {
    if args.is_empty() {
        eprintln!(
            "usage: {} {COMMAND} <program> [arguments]",
            crate::shared::INSIDE_PROGRAM
        );
        return 2;
    }
    match run(&args[0], &args[1..]) {
        // an installer's exit code can be more than a byte
        Ok(code) => std::process::exit(code),
        Err(error) => {
            eprintln!("{COMMAND}: {error}");
            1
        }
    }
}

/// The program's command line: its path in quotes, its arguments joined with spaces and not quoted (Start-Process).
pub fn command_line(program: &str, args: &[String]) -> String {
    let mut line = format!("\"{program}\"");
    for arg in args {
        line.push(' ');
        line.push_str(arg);
    }
    line
}

/// The program run without administrator rights: its exit code once it ended.
#[cfg(windows)]
pub fn run(program: &str, args: &[String]) -> std::io::Result<i32> {
    use std::ffi::c_void;
    use windows::core::{PCWSTR, PWSTR};
    use windows::Win32::Foundation::{CloseHandle, HANDLE};
    use windows::Win32::Security::AppLocker::{
        SaferCloseLevel, SaferComputeTokenFromLevel, SaferCreateLevel, SAFER_COMPUTE_TOKEN_FROM_LEVEL_FLAGS,
        SAFER_LEVELID_NORMALUSER, SAFER_LEVEL_OPEN, SAFER_SCOPEID_USER,
    };
    use windows::Win32::Security::{
        CreateWellKnownSid, SetTokenInformation, TokenIntegrityLevel, WinMediumLabelSid, PSID, SAFER_LEVEL_HANDLE,
        SID_AND_ATTRIBUTES, TOKEN_MANDATORY_LABEL,
    };
    use windows::Win32::System::Threading::{
        CreateProcessAsUserW, GetExitCodeProcess, WaitForSingleObject, INFINITE, PROCESS_CREATION_FLAGS,
        PROCESS_INFORMATION, STARTUPINFOW,
    };

    const SE_GROUP_INTEGRITY: u32 = 0x20;
    let mut line: Vec<u16> = command_line(program, args).encode_utf16().chain([0]).collect();
    // SAFETY: every pointer is to a local that outlives its call, and each handle is closed once
    unsafe {
        let mut level = SAFER_LEVEL_HANDLE::default();
        SaferCreateLevel(
            SAFER_SCOPEID_USER,
            SAFER_LEVELID_NORMALUSER,
            SAFER_LEVEL_OPEN,
            &mut level,
            None,
        )?;
        let mut token = HANDLE::default();
        let made = SaferComputeTokenFromLevel(level, None, &mut token, SAFER_COMPUTE_TOKEN_FROM_LEVEL_FLAGS(0), None);
        let _ = SaferCloseLevel(level);
        made?;
        let mut sid = [0u32; 17]; // SECURITY_MAX_SID_SIZE is 68 bytes
        let mut size = std::mem::size_of_val(&sid) as u32;
        let sid = PSID(sid.as_mut_ptr().cast::<c_void>());
        let label = TOKEN_MANDATORY_LABEL {
            Label: SID_AND_ATTRIBUTES {
                Sid: sid,
                Attributes: SE_GROUP_INTEGRITY,
            },
        };
        let start = STARTUPINFOW {
            cb: std::mem::size_of::<STARTUPINFOW>() as u32,
            ..Default::default()
        };
        let mut process = PROCESS_INFORMATION::default();
        let started = CreateWellKnownSid(WinMediumLabelSid, None, Some(sid), &mut size)
            .and_then(|()| {
                SetTokenInformation(
                    token,
                    TokenIntegrityLevel,
                    (&raw const label).cast::<c_void>(),
                    std::mem::size_of::<TOKEN_MANDATORY_LABEL>() as u32 + size,
                )
            })
            .and_then(|()| {
                CreateProcessAsUserW(
                    Some(token),
                    PCWSTR::null(),
                    Some(PWSTR(line.as_mut_ptr())),
                    None,
                    None,
                    false,
                    PROCESS_CREATION_FLAGS(0),
                    None,
                    PCWSTR::null(),
                    &start,
                    &mut process,
                )
            });
        let _ = CloseHandle(token);
        started?;
        WaitForSingleObject(process.hProcess, INFINITE);
        let mut code = 0;
        let read = GetExitCodeProcess(process.hProcess, &mut code);
        let _ = CloseHandle(process.hThread);
        let _ = CloseHandle(process.hProcess);
        read?;
        Ok(code as i32)
    }
}

#[cfg(not(windows))]
pub fn run(_program: &str, _args: &[String]) -> std::io::Result<i32> {
    Err(std::io::Error::other("runs on Windows only"))
}
