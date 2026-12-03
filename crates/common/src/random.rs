// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! Random bytes from the operating system's own generator (BCryptGenRandom on Windows, /dev/urandom elsewhere),
//! for new keys, salts and nonces, and for overwriting a file.

use std::io;

#[cfg(windows)]
#[link(name = "bcrypt")]
extern "system" {
    fn BCryptGenRandom(algorithm: *mut core::ffi::c_void, buffer: *mut u8, length: u32, flags: u32) -> i32;
}

/// Fills `buffer` with random bytes.
#[cfg(windows)]
pub fn fill(buffer: &mut [u8]) -> io::Result<()> {
    const BCRYPT_USE_SYSTEM_PREFERRED_RNG: u32 = 0x0000_0002;
    for chunk in buffer.chunks_mut(u32::MAX as usize) {
        // SAFETY: the pointer and the length describe `chunk`, which is valid for writes; no algorithm handle is
        // passed, as the flag asks.
        let status = unsafe {
            BCryptGenRandom(
                core::ptr::null_mut(),
                chunk.as_mut_ptr(),
                chunk.len() as u32,
                BCRYPT_USE_SYSTEM_PREFERRED_RNG,
            )
        };
        if status != 0 {
            return Err(io::Error::other(format!(
                "the system's random generator failed (status {status:#x})"
            )));
        }
    }
    Ok(())
}

/// Fills `buffer` with random bytes.
#[cfg(not(windows))]
pub fn fill(buffer: &mut [u8]) -> io::Result<()> {
    use std::io::Read;
    std::fs::File::open("/dev/urandom")?.read_exact(buffer)
}

#[cfg(test)]
mod tests {
    #[test]
    fn two_fills_differ_and_are_not_empty() {
        let (mut a, mut b) = ([0u8; 64], [0u8; 64]);
        super::fill(&mut a).unwrap();
        super::fill(&mut b).unwrap();
        assert_ne!(a, b);
        assert!(a.iter().any(|x| *x != 0));
    }
}
