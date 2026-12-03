// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! RSA keys made by Windows' CNG (BCryptGenerateKeyPair), for the test extension of the native messaging check:
//! Python made it with `cryptography`'s `rsa.generate_private_key(65537, 2048)` and kept only the public key's
//! `SubjectPublicKeyInfo` (the manifest's `key`, which Chromium makes the extension's ID from).
//!
//! thoron-common gets RSA with the platform work (crates/common/src/rsa.rs, not in this branch yet); this module
//! has the public part of that API (`KeyPair::generate`, `bits`, `public_pkcs1_der`, `public_spki_der`), so the
//! check moves to it once it is merged and this file goes. The private half is never exported here. On other
//! systems making a key says it is not supported.

use std::io;

use crate::der;

const RSA_ENCRYPTION: &str = "1.2.840.113549.1.1.1";

/// The public half of an RSA key pair: the numbers big-endian, without leading zeros.
#[derive(Clone, Debug, PartialEq)]
pub struct KeyPair {
    pub modulus: Vec<u8>,
    pub public_exponent: Vec<u8>,
}

impl KeyPair {
    /// A new key of `bits` bits (512 to 16384 in steps of 64) with the public exponent 65537.
    pub fn generate(bits: u32) -> io::Result<KeyPair> {
        if !(512..=16384).contains(&bits) || bits % 64 != 0 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("RSA keys have 512 to 16384 bits in steps of 64, not {bits}"),
            ));
        }
        imp::generate(bits)
    }

    /// The size of the modulus in bits.
    pub fn bits(&self) -> usize {
        let skip = self.modulus.iter().take_while(|&&b| b == 0).count();
        let digits = &self.modulus[skip..];
        match digits.first() {
            Some(top) => digits.len() * 8 - top.leading_zeros() as usize,
            None => 0,
        }
    }

    /// PKCS#1 `RSAPublicKey`: SEQUENCE { modulus, publicExponent }.
    pub fn public_pkcs1_der(&self) -> Vec<u8> {
        der::sequence(&[&der::unsigned(&self.modulus), &der::unsigned(&self.public_exponent)])
    }

    /// `SubjectPublicKeyInfo` (RFC 5280; `PublicFormat.SubjectPublicKeyInfo` in Python's `cryptography`).
    pub fn public_spki_der(&self) -> Vec<u8> {
        der::sequence(&[
            &der::sequence(&[&der::oid(RSA_ENCRYPTION), &der::null()]),
            &der::bit_string(&self.public_pkcs1_der()),
        ])
    }
}

/// The key of a `BCRYPT_RSAPUBLIC_BLOB` (a BCRYPT_RSAKEY_BLOB header, then the exponent and the modulus,
/// big-endian).
pub fn from_public_blob(blob: &[u8]) -> io::Result<KeyPair> {
    const RSA1: u32 = 0x3141_5352; // BCRYPT_RSAPUBLIC_MAGIC
    let field = |i: usize| -> io::Result<usize> {
        blob.get(i * 4..i * 4 + 4)
            .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize)
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "an RSA key blob too short for its header"))
    };
    if field(0)? != RSA1 as usize {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "not an RSA public key blob"));
    }
    let (exponent, modulus) = (field(2)?, field(3)?);
    let start = 24;
    let end = start + exponent + modulus;
    if blob.len() < end {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "an RSA key blob shorter than its numbers",
        ));
    }
    let strip = |n: &[u8]| n[n.iter().take_while(|&&b| b == 0).count()..].to_vec();
    Ok(KeyPair {
        public_exponent: strip(&blob[start..start + exponent]),
        modulus: strip(&blob[start + exponent..end]),
    })
}

#[cfg(windows)]
mod imp {
    use super::KeyPair;
    use std::ffi::c_void;
    use std::io;

    type Handle = *mut c_void;

    #[link(name = "bcrypt")]
    extern "system" {
        fn BCryptOpenAlgorithmProvider(
            algorithm: *mut Handle,
            id: *const u16,
            implementation: *const u16,
            flags: u32,
        ) -> i32;
        fn BCryptCloseAlgorithmProvider(algorithm: Handle, flags: u32) -> i32;
        fn BCryptGenerateKeyPair(algorithm: Handle, key: *mut Handle, bits: u32, flags: u32) -> i32;
        fn BCryptFinalizeKeyPair(key: Handle, flags: u32) -> i32;
        fn BCryptExportKey(
            key: Handle,
            export_key: Handle,
            blob_type: *const u16,
            output: *mut u8,
            size: u32,
            written: *mut u32,
            flags: u32,
        ) -> i32;
        fn BCryptDestroyKey(key: Handle) -> i32;
    }

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain(std::iter::once(0)).collect()
    }

    fn check(status: i32, what: &str) -> io::Result<()> {
        if status < 0 {
            Err(io::Error::other(format!(
                "{what} failed (NTSTATUS {:#010x})",
                status as u32
            )))
        } else {
            Ok(())
        }
    }

    /// The algorithm provider, closed when dropped.
    struct Provider(Handle);

    impl Drop for Provider {
        fn drop(&mut self) {
            // SAFETY: the handle came from BCryptOpenAlgorithmProvider and is closed once, here.
            unsafe { BCryptCloseAlgorithmProvider(self.0, 0) };
        }
    }

    /// A key, destroyed when dropped.
    struct Key(Handle);

    impl Drop for Key {
        fn drop(&mut self) {
            // SAFETY: the handle came from BCryptGenerateKeyPair and is destroyed once, here.
            unsafe { BCryptDestroyKey(self.0) };
        }
    }

    pub fn generate(bits: u32) -> io::Result<KeyPair> {
        let id = wide("RSA");
        let mut provider: Handle = std::ptr::null_mut();
        // SAFETY: `id` is a NUL-terminated UTF-16 string that outlives the call; `provider` is written by it.
        check(
            unsafe { BCryptOpenAlgorithmProvider(&mut provider, id.as_ptr(), std::ptr::null(), 0) },
            "BCryptOpenAlgorithmProvider",
        )?;
        let provider = Provider(provider);
        let mut key: Handle = std::ptr::null_mut();
        // SAFETY: the provider handle is open; `key` is written by the call.
        check(
            unsafe { BCryptGenerateKeyPair(provider.0, &mut key, bits, 0) },
            "BCryptGenerateKeyPair",
        )?;
        let key = Key(key);
        // SAFETY: the key handle is a key pair not yet finalized; CNG's default public exponent is 65537.
        check(unsafe { BCryptFinalizeKeyPair(key.0, 0) }, "BCryptFinalizeKeyPair")?;
        let blob_type = wide("RSAPUBLICBLOB");
        let mut size = 0u32;
        // SAFETY: a null output asks only for the size, written to `size`.
        check(
            unsafe {
                BCryptExportKey(
                    key.0,
                    std::ptr::null_mut(),
                    blob_type.as_ptr(),
                    std::ptr::null_mut(),
                    0,
                    &mut size,
                    0,
                )
            },
            "BCryptExportKey",
        )?;
        let mut blob = vec![0u8; size as usize];
        // SAFETY: `blob` holds `size` bytes, as the call before asked for; `size` gets what was written.
        check(
            unsafe {
                BCryptExportKey(
                    key.0,
                    std::ptr::null_mut(),
                    blob_type.as_ptr(),
                    blob.as_mut_ptr(),
                    size,
                    &mut size,
                    0,
                )
            },
            "BCryptExportKey",
        )?;
        blob.truncate(size as usize);
        super::from_public_blob(&blob)
    }
}

#[cfg(not(windows))]
mod imp {
    use super::KeyPair;
    use std::io;

    pub fn generate(_bits: u32) -> io::Result<KeyPair> {
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "making an RSA key is not supported on this system",
        ))
    }
}
