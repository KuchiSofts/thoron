// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! What the takeover asks of the operating system: Windows' DPAPI for the account running it (crypt32), AES-256-GCM
//! for the values Chromium encrypts (Windows' CNG, bcrypt) and random bytes. Nothing of it is written here: the
//! system's own code does the cryptography. On other systems there is no DPAPI and no takeover, and nothing
//! decrypts.

/// Bytes that are set to zero when they go, for keys and what decrypts with them: all the room they hold, also
/// what is past their length after a truncate.
pub struct Secret(pub Vec<u8>);

impl Drop for Secret {
    fn drop(&mut self) {
        wipe_all(&mut self.0);
    }
}

/// Every byte of `bytes`' room set to zero, past its length too (it never grows: the room is there already).
fn wipe_all(bytes: &mut Vec<u8>) {
    bytes.resize(bytes.capacity(), 0);
    wipe(bytes);
}

/// A text that held a key (its base64, or a file that holds it) set to zero and emptied.
pub fn wipe_string(text: &mut String) {
    wipe_all(&mut std::mem::take(text).into_bytes());
}

pub fn wipe(bytes: &mut [u8]) {
    for byte in bytes.iter_mut() {
        // SAFETY: a valid, aligned byte of the slice; the volatile write keeps the zeroing from being left out.
        unsafe { std::ptr::write_volatile(byte, 0) };
    }
    std::sync::atomic::compiler_fence(std::sync::atomic::Ordering::SeqCst);
}

#[cfg(windows)]
mod windows {
    use super::{wipe, Secret};
    use std::ffi::c_void;
    use std::ptr::{null, null_mut};

    #[repr(C)]
    struct Blob {
        size: u32,
        data: *mut u8,
    }

    #[link(name = "crypt32")]
    extern "system" {
        fn CryptProtectData(
            input: *const Blob,
            description: *const u16,
            entropy: *const Blob,
            reserved: *mut c_void,
            prompt: *const c_void,
            flags: u32,
            output: *mut Blob,
        ) -> i32;
        fn CryptUnprotectData(
            input: *const Blob,
            description: *mut *mut u16,
            entropy: *const Blob,
            reserved: *mut c_void,
            prompt: *const c_void,
            flags: u32,
            output: *mut Blob,
        ) -> i32;
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn LocalFree(memory: *mut c_void) -> *mut c_void;
    }

    const CRYPTPROTECT_UI_FORBIDDEN: u32 = 0x1;

    /// CryptProtectData or CryptUnprotectData for the current Windows account, no extra entropy and no question
    /// to the person (as Chromium's os_crypt does); None when it fails.
    pub fn dpapi(data: &[u8], protect: bool) -> Option<Secret> {
        let mut copy = Secret(data.to_vec());
        let input = Blob {
            size: u32::try_from(copy.0.len()).ok()?,
            data: copy.0.as_mut_ptr(),
        };
        let mut output = Blob {
            size: 0,
            data: null_mut(),
        };
        // SAFETY: an input blob that points into `copy` for the length given, null for every optional argument,
        // and an output blob the call fills.
        let done = unsafe {
            if protect {
                CryptProtectData(
                    &input,
                    null(),
                    null(),
                    null_mut(),
                    null(),
                    CRYPTPROTECT_UI_FORBIDDEN,
                    &mut output,
                )
            } else {
                CryptUnprotectData(
                    &input,
                    null_mut(),
                    null(),
                    null_mut(),
                    null(),
                    CRYPTPROTECT_UI_FORBIDDEN,
                    &mut output,
                )
            }
        };
        if done == 0 || output.data.is_null() {
            return None;
        }
        // SAFETY: on success the output blob is `size` bytes the system allocated with LocalAlloc; they are copied,
        // zeroed and freed once.
        unsafe {
            let bytes = std::slice::from_raw_parts_mut(output.data, output.size as usize);
            let result = Secret(bytes.to_vec());
            wipe(bytes);
            LocalFree(output.data.cast());
            Some(result)
        }
    }

    type Handle = *mut c_void;

    #[repr(C)]
    struct AuthInfo {
        size: u32,
        version: u32,
        nonce: *mut u8,
        nonce_size: u32,
        auth_data: *mut u8,
        auth_data_size: u32,
        tag: *mut u8,
        tag_size: u32,
        mac_context: *mut u8,
        mac_context_size: u32,
        aad_size: u32,
        data_size: u64,
        flags: u32,
    }

    #[link(name = "bcrypt")]
    extern "system" {
        fn BCryptOpenAlgorithmProvider(algorithm: *mut Handle, id: *const u16, provider: *const u16, flags: u32)
            -> i32;
        fn BCryptCloseAlgorithmProvider(algorithm: Handle, flags: u32) -> i32;
        fn BCryptSetProperty(object: Handle, property: *const u16, input: *const u8, size: u32, flags: u32) -> i32;
        fn BCryptGenerateSymmetricKey(
            algorithm: Handle,
            key: *mut Handle,
            object: *mut u8,
            object_size: u32,
            secret: *const u8,
            secret_size: u32,
            flags: u32,
        ) -> i32;
        fn BCryptDestroyKey(key: Handle) -> i32;
        fn BCryptEncrypt(
            key: Handle,
            input: *const u8,
            input_size: u32,
            padding: *const c_void,
            iv: *mut u8,
            iv_size: u32,
            output: *mut u8,
            output_size: u32,
            written: *mut u32,
            flags: u32,
        ) -> i32;
        fn BCryptDecrypt(
            key: Handle,
            input: *const u8,
            input_size: u32,
            padding: *const c_void,
            iv: *mut u8,
            iv_size: u32,
            output: *mut u8,
            output_size: u32,
            written: *mut u32,
            flags: u32,
        ) -> i32;
        fn BCryptGenRandom(algorithm: Handle, buffer: *mut u8, size: u32, flags: u32) -> i32;
    }

    const BCRYPT_USE_SYSTEM_PREFERRED_RNG: u32 = 0x2;
    const TAG: usize = 16;

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain(std::iter::once(0)).collect()
    }

    /// An AES-256 key in GCM mode, its handles closed when it goes.
    struct GcmKey {
        algorithm: Handle,
        key: Handle,
    }

    impl Drop for GcmKey {
        fn drop(&mut self) {
            // SAFETY: handles this value opened, each closed once (a null one was never opened).
            unsafe {
                if !self.key.is_null() {
                    BCryptDestroyKey(self.key);
                }
                if !self.algorithm.is_null() {
                    BCryptCloseAlgorithmProvider(self.algorithm, 0);
                }
            }
        }
    }

    impl GcmKey {
        fn new(secret: &[u8; 32]) -> Option<GcmKey> {
            let mut key = GcmKey {
                algorithm: null_mut(),
                key: null_mut(),
            };
            let (aes, mode, gcm) = (wide("AES"), wide("ChainingMode"), wide("ChainingModeGCM"));
            // SAFETY: NUL-terminated names, a place for each handle, the property's value with its terminator,
            // and the 32 key bytes; the key object is the system's own (null and 0).
            unsafe {
                if BCryptOpenAlgorithmProvider(&mut key.algorithm, aes.as_ptr(), null(), 0) != 0 {
                    return None;
                }
                if BCryptSetProperty(
                    key.algorithm,
                    mode.as_ptr(),
                    gcm.as_ptr().cast(),
                    (gcm.len() * 2) as u32,
                    0,
                ) != 0
                {
                    return None;
                }
                if BCryptGenerateSymmetricKey(key.algorithm, &mut key.key, null_mut(), 0, secret.as_ptr(), 32, 0) != 0 {
                    return None;
                }
            }
            Some(key)
        }

        fn info(nonce: &mut [u8; 12], tag: &mut [u8; TAG], size: usize) -> AuthInfo {
            AuthInfo {
                size: std::mem::size_of::<AuthInfo>() as u32,
                version: 1,
                nonce: nonce.as_mut_ptr(),
                nonce_size: 12,
                auth_data: null_mut(),
                auth_data_size: 0,
                tag: tag.as_mut_ptr(),
                tag_size: TAG as u32,
                mac_context: null_mut(),
                mac_context_size: 0,
                aad_size: 0,
                data_size: size as u64,
                flags: 0,
            }
        }
    }

    /// AES-256-GCM: `text` encrypted with `key` and the 12-byte `nonce`, no associated data, the 16-byte tag after
    /// it (as Python's `AESGCM(key).encrypt(nonce, text, None)` gives it).
    pub fn seal(key: &[u8; 32], nonce: &[u8; 12], text: &[u8]) -> Option<Vec<u8>> {
        let gcm = GcmKey::new(key)?;
        let (mut nonce, mut tag) = (*nonce, [0u8; TAG]);
        let info = GcmKey::info(&mut nonce, &mut tag, text.len());
        let mut out = vec![0u8; text.len().max(1)];
        let mut written = 0u32;
        // SAFETY: the input and output buffers are as long as given (the output never empty), the mode info points
        // at the nonce and tag above, which outlive the call.
        let status = unsafe {
            BCryptEncrypt(
                gcm.key,
                text.as_ptr(),
                u32::try_from(text.len()).ok()?,
                (&info as *const AuthInfo).cast(),
                null_mut(),
                0,
                out.as_mut_ptr(),
                text.len() as u32,
                &mut written,
                0,
            )
        };
        if status != 0 {
            return None;
        }
        out.truncate(written as usize);
        out.extend_from_slice(&tag);
        Some(out)
    }

    /// The text of `sealed` (the encrypted text, then its 16-byte tag), when it decrypts with `key` and `nonce`
    /// and its tag holds; None otherwise.
    pub fn open(key: &[u8; 32], nonce: &[u8], sealed: &[u8]) -> Option<Secret> {
        let nonce: [u8; 12] = nonce.try_into().ok()?;
        if sealed.len() < TAG {
            return None;
        }
        let (body, tag) = sealed.split_at(sealed.len() - TAG);
        let gcm = GcmKey::new(key)?;
        let (mut nonce, mut tag) = (nonce, <[u8; TAG]>::try_from(tag).ok()?);
        let info = GcmKey::info(&mut nonce, &mut tag, body.len());
        let mut out = Secret(vec![0u8; body.len().max(1)]);
        let mut written = 0u32;
        // SAFETY: as in `seal`; the output is never a null pointer, so the tag is always checked.
        let status = unsafe {
            BCryptDecrypt(
                gcm.key,
                body.as_ptr(),
                u32::try_from(body.len()).ok()?,
                (&info as *const AuthInfo).cast(),
                null_mut(),
                0,
                out.0.as_mut_ptr(),
                body.len() as u32,
                &mut written,
                0,
            )
        };
        if status != 0 {
            return None;
        }
        out.0.truncate(written as usize);
        Some(out)
    }

    /// `n` random bytes from the system's generator.
    pub fn random(n: usize) -> Vec<u8> {
        let mut bytes = vec![0u8; n];
        // SAFETY: a buffer of the length given; the system's preferred generator needs no algorithm handle.
        let status = unsafe {
            BCryptGenRandom(
                null_mut(),
                bytes.as_mut_ptr(),
                n as u32,
                BCRYPT_USE_SYSTEM_PREFERRED_RNG,
            )
        };
        assert_eq!(status, 0, "the system's random generator failed");
        bytes
    }
}

#[cfg(windows)]
pub use windows::{dpapi, open, random, seal};

#[cfg(unix)]
mod unix {
    use super::Secret;
    use std::io::Read;

    /// There is no DPAPI here: nothing is protected or opened.
    pub fn dpapi(_data: &[u8], _protect: bool) -> Option<Secret> {
        None
    }

    /// Chromium's "v10" values are a Windows matter here: nothing decrypts.
    pub fn open(_key: &[u8; 32], _nonce: &[u8], _sealed: &[u8]) -> Option<Secret> {
        None
    }

    /// `n` random bytes from the system's generator.
    pub fn random(n: usize) -> Vec<u8> {
        let mut bytes = vec![0u8; n];
        std::fs::File::open("/dev/urandom")
            .and_then(|mut file| file.read_exact(&mut bytes))
            .expect("the system's random generator failed");
        bytes
    }
}

#[cfg(unix)]
pub use unix::{dpapi, open, random};
