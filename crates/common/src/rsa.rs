// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! RSA keys made by Windows' CNG (BCryptGenerateKeyPair), and their DER encodings: the public key as PKCS#1
//! `RSAPublicKey` and as `SubjectPublicKeyInfo` (what Chromium reads from an extension's manifest `key`, and the
//! extension's ID is made from), the private key as PKCS#1 `RSAPrivateKey` and PKCS#8 `PrivateKeyInfo`; and
//! RSASSA-PKCS1-v1_5 signatures with SHA-256 (CRX3's). Python's checks made them with `cryptography`'s
//! `rsa.generate_private_key(65537, 2048)`. On other systems making a key says it is not supported (yet); the
//! encodings of a key already made work everywhere.

use std::io;

use crate::der;

const RSA_ENCRYPTION: &str = "1.2.840.113549.1.1.1";

/// An RSA key pair: every number big-endian, without leading zeros.
#[derive(Clone)]
pub struct KeyPair {
    pub modulus: Vec<u8>,
    pub public_exponent: Vec<u8>,
    pub private_exponent: Vec<u8>,
    pub prime1: Vec<u8>,
    pub prime2: Vec<u8>,
    pub exponent1: Vec<u8>,
    pub exponent2: Vec<u8>,
    pub coefficient: Vec<u8>,
}

impl std::fmt::Debug for KeyPair {
    /// The public half only: a private key is not for logs.
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.debug_struct("KeyPair")
            .field("bits", &self.bits())
            .field("public_exponent", &self.public_exponent)
            .finish_non_exhaustive()
    }
}

impl KeyPair {
    /// A new key of `bits` bits (2048 as Python's checks made them; 512 to 16384 in steps of 64) with the
    /// public exponent 65537.
    pub fn generate(bits: u32) -> io::Result<KeyPair> {
        if !(512..=16384).contains(&bits) || bits % 64 != 0 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("RSA keys have 512 to 16384 bits in steps of 64, not {bits}"),
            ));
        }
        imp::generate(bits)
    }

    /// A public key alone (the private numbers empty), for its encodings.
    pub fn public(modulus: Vec<u8>, public_exponent: Vec<u8>) -> KeyPair {
        KeyPair {
            modulus,
            public_exponent,
            private_exponent: Vec::new(),
            prime1: Vec::new(),
            prime2: Vec::new(),
            exponent1: Vec::new(),
            exponent2: Vec::new(),
            coefficient: Vec::new(),
        }
    }

    /// The size of the modulus in bits (leading zero bytes skipped, 0 for no modulus).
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

    /// PKCS#1 `RSAPrivateKey` (version 0, two primes).
    pub fn private_pkcs1_der(&self) -> Vec<u8> {
        der::sequence(&[
            &der::small(0),
            &der::unsigned(&self.modulus),
            &der::unsigned(&self.public_exponent),
            &der::unsigned(&self.private_exponent),
            &der::unsigned(&self.prime1),
            &der::unsigned(&self.prime2),
            &der::unsigned(&self.exponent1),
            &der::unsigned(&self.exponent2),
            &der::unsigned(&self.coefficient),
        ])
    }

    /// PKCS#8 `PrivateKeyInfo` (RFC 5208) holding the PKCS#1 key.
    pub fn private_pkcs8_der(&self) -> Vec<u8> {
        der::sequence(&[
            &der::small(0),
            &der::sequence(&[&der::oid(RSA_ENCRYPTION), &der::null()]),
            &der::octet_string(&self.private_pkcs1_der()),
        ])
    }

    /// The RSASSA-PKCS1-v1_5 signature with SHA-256 of `message`, as long as the modulus.
    pub fn sign_sha256(&self, message: &[u8]) -> io::Result<Vec<u8>> {
        imp::sign_sha256(self, &crate::sha256::digest(message))
    }
}

/// The public key of a `BCRYPT_RSAPUBLIC_BLOB` (a BCRYPT_RSAKEY_BLOB header, then the exponent and the modulus,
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
    Ok(KeyPair::public(
        strip(&blob[start + exponent..end]),
        strip(&blob[start..start + exponent]),
    ))
}

#[cfg(windows)]
mod imp {
    use super::KeyPair;
    use std::ffi::c_void;
    use std::io;

    type Handle = *mut c_void;

    #[link(name = "bcrypt", kind = "raw-dylib")]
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
            output_size: u32,
            result: *mut u32,
            flags: u32,
        ) -> i32;
        fn BCryptImportKeyPair(
            algorithm: Handle,
            import_key: Handle,
            blob_type: *const u16,
            key: *mut Handle,
            input: *const u8,
            input_size: u32,
            flags: u32,
        ) -> i32;
        fn BCryptSignHash(
            key: Handle,
            padding: *const c_void,
            hash: *const u8,
            hash_size: u32,
            output: *mut u8,
            output_size: u32,
            result: *mut u32,
            flags: u32,
        ) -> i32;
        fn BCryptDestroyKey(key: Handle) -> i32;
    }

    fn trimmed(bytes: &[u8]) -> Vec<u8> {
        let skip = bytes.iter().take_while(|&&byte| byte == 0).count();
        bytes[skip..].to_vec()
    }

    const BCRYPT_PAD_PKCS1: u32 = 2;
    const FULL_PRIVATE_MAGIC: u32 = 0x3341_5352; // "RSA3"

    #[repr(C)]
    struct Pkcs1PaddingInfo {
        algorithm: *const u16,
    }

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain(Some(0)).collect()
    }

    fn check(what: &str, status: i32) -> io::Result<()> {
        if status < 0 {
            return Err(io::Error::other(format!(
                "{what} failed: NTSTATUS 0x{:08x}",
                status as u32
            )));
        }
        Ok(())
    }

    /// The RSA provider and a key of it, closed when dropped.
    struct Key {
        algorithm: Handle,
        key: Handle,
    }

    impl Drop for Key {
        fn drop(&mut self) {
            // SAFETY: the handles were opened by this module and are closed once, the key before its provider.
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

    fn provider() -> io::Result<Key> {
        let mut key = Key {
            algorithm: std::ptr::null_mut(),
            key: std::ptr::null_mut(),
        };
        let id = wide("RSA");
        // SAFETY: `id` is a NUL-terminated UTF-16 string that outlives the call; the handle is written once.
        check("BCryptOpenAlgorithmProvider", unsafe {
            BCryptOpenAlgorithmProvider(&mut key.algorithm, id.as_ptr(), std::ptr::null(), 0)
        })?;
        Ok(key)
    }

    pub fn generate(bits: u32) -> io::Result<KeyPair> {
        let mut key = provider()?;
        // SAFETY: the provider handle is open; the key handle is written by the call.
        check("BCryptGenerateKeyPair", unsafe {
            BCryptGenerateKeyPair(key.algorithm, &mut key.key, bits, 0)
        })?;
        // SAFETY: the key handle was just made.
        check("BCryptFinalizeKeyPair", unsafe { BCryptFinalizeKeyPair(key.key, 0) })?;
        let blob_type = wide("RSAFULLPRIVATEBLOB");
        let mut size = 0u32;
        // SAFETY: a null output asks for the size only.
        check("BCryptExportKey", unsafe {
            BCryptExportKey(
                key.key,
                std::ptr::null_mut(),
                blob_type.as_ptr(),
                std::ptr::null_mut(),
                0,
                &mut size,
                0,
            )
        })?;
        let mut blob = vec![0u8; size as usize];
        // SAFETY: `blob` is writable for `size` bytes, the size the call asked for.
        check("BCryptExportKey", unsafe {
            BCryptExportKey(
                key.key,
                std::ptr::null_mut(),
                blob_type.as_ptr(),
                blob.as_mut_ptr(),
                size,
                &mut size,
                0,
            )
        })?;
        blob.truncate(size as usize);
        let pair = parse_full_private(&blob);
        blob.fill(0);
        pair
    }

    /// BCRYPT_RSAKEY_BLOB (magic, bits, and the sizes of the exponent, modulus and primes), then the public
    /// exponent, modulus, primes, exponents, coefficient and private exponent, big-endian.
    fn parse_full_private(blob: &[u8]) -> io::Result<KeyPair> {
        let field = |at: usize| u32::from_le_bytes([blob[at], blob[at + 1], blob[at + 2], blob[at + 3]]) as usize;
        if blob.len() < 24 || field(0) as u32 != FULL_PRIVATE_MAGIC {
            return Err(io::Error::other("CNG exported no full RSA private key"));
        }
        let (exponent, modulus, prime1, prime2) = (field(8), field(12), field(16), field(20));
        let sizes = [exponent, modulus, prime1, prime2, prime1, prime2, prime1, modulus];
        if blob.len() < 24 + sizes.iter().sum::<usize>() {
            return Err(io::Error::other("CNG exported a short RSA private key"));
        }
        let mut at = 24;
        let mut parts = sizes.iter().map(|&size| {
            let part = trimmed(&blob[at..at + size]);
            at += size;
            part
        });
        let mut next = || parts.next().expect("eight parts");
        Ok(KeyPair {
            public_exponent: next(),
            modulus: next(),
            prime1: next(),
            prime2: next(),
            exponent1: next(),
            exponent2: next(),
            coefficient: next(),
            private_exponent: next(),
        })
    }

    /// The key back as CNG takes it (the numbers padded to the sizes the header gives).
    fn full_private_blob(pair: &KeyPair) -> Vec<u8> {
        let modulus = pair.modulus.len();
        let prime = pair.prime1.len().max(pair.prime2.len());
        let pad = |part: &[u8], size: usize| {
            let mut out = vec![0u8; size - part.len().min(size)];
            out.extend_from_slice(part);
            out
        };
        let mut blob = Vec::new();
        for value in [
            FULL_PRIVATE_MAGIC,
            pair.bits() as u32,
            pair.public_exponent.len() as u32,
            modulus as u32,
            prime as u32,
            prime as u32,
        ] {
            blob.extend_from_slice(&value.to_le_bytes());
        }
        blob.extend(&pair.public_exponent);
        blob.extend(pad(&pair.modulus, modulus));
        for (part, size) in [
            (&pair.prime1, prime),
            (&pair.prime2, prime),
            (&pair.exponent1, prime),
            (&pair.exponent2, prime),
            (&pair.coefficient, prime),
            (&pair.private_exponent, modulus),
        ] {
            blob.extend(pad(part, size));
        }
        blob
    }

    pub fn sign_sha256(pair: &KeyPair, digest: &[u8; 32]) -> io::Result<Vec<u8>> {
        let mut key = provider()?;
        let mut blob = full_private_blob(pair);
        let blob_type = wide("RSAFULLPRIVATEBLOB");
        // SAFETY: `blob` holds the key in the layout the blob type names, for the length given.
        let status = unsafe {
            BCryptImportKeyPair(
                key.algorithm,
                std::ptr::null_mut(),
                blob_type.as_ptr(),
                &mut key.key,
                blob.as_ptr(),
                blob.len() as u32,
                0,
            )
        };
        blob.fill(0);
        check("BCryptImportKeyPair", status)?;
        let algorithm = wide("SHA256");
        let padding = Pkcs1PaddingInfo {
            algorithm: algorithm.as_ptr(),
        };
        let mut signature = vec![0u8; pair.modulus.len()];
        let mut size = 0u32;
        // SAFETY: the padding names SHA-256 by a string that outlives the call; the digest is 32 bytes; the
        // output is as long as the modulus, which is what a signature takes.
        check("BCryptSignHash", unsafe {
            BCryptSignHash(
                key.key,
                (&padding as *const Pkcs1PaddingInfo).cast(),
                digest.as_ptr(),
                32,
                signature.as_mut_ptr(),
                signature.len() as u32,
                &mut size,
                BCRYPT_PAD_PKCS1,
            )
        })?;
        signature.truncate(size as usize);
        Ok(signature)
    }
}

#[cfg(not(windows))]
mod imp {
    use super::KeyPair;
    use std::io;

    fn unsupported() -> io::Error {
        io::Error::new(
            io::ErrorKind::Unsupported,
            "RSA keys are made by Windows' CNG; this system is not supported yet",
        )
    }

    pub fn generate(_bits: u32) -> io::Result<KeyPair> {
        Err(unsupported())
    }

    pub fn sign_sha256(_pair: &KeyPair, _digest: &[u8; 32]) -> io::Result<Vec<u8>> {
        Err(unsupported())
    }
}

#[cfg(test)]
mod tests;
