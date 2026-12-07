// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

use super::*;

fn unhex(text: &str) -> Vec<u8> {
    (0..text.len())
        .step_by(2)
        .map(|at| u8::from_str_radix(&text[at..at + 2], 16).unwrap())
        .collect()
}

/// A public key and its two encodings as Python's `cryptography` wrote them (tests/data/rsa/public-2048.txt:
/// the modulus, the SubjectPublicKeyInfo, the PKCS#1 RSAPublicKey, in hex).
#[test]
fn public_keys_are_encoded_as_python_encodes_them() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/rsa/public-2048.txt");
    let text = std::fs::read_to_string(path).unwrap();
    let lines: Vec<&str> = text.lines().collect();
    let pair = KeyPair {
        modulus: unhex(lines[0]),
        public_exponent: vec![1, 0, 1],
        private_exponent: Vec::new(),
        prime1: Vec::new(),
        prime2: Vec::new(),
        exponent1: Vec::new(),
        exponent2: Vec::new(),
        coefficient: Vec::new(),
    };
    assert_eq!(pair.bits(), 2048);
    assert_eq!(pair.public_spki_der(), unhex(lines[1]));
    assert_eq!(pair.public_pkcs1_der(), unhex(lines[2]));
}

#[test]
fn private_keys_have_pkcs1_s_nine_integers() {
    // a toy key (61 * 53), small enough to check by hand
    let pair = KeyPair {
        modulus: vec![0x0c, 0xa1],
        public_exponent: vec![17],
        private_exponent: vec![0x0a, 0xc1],
        prime1: vec![61],
        prime2: vec![53],
        exponent1: vec![53],
        exponent2: vec![49],
        coefficient: vec![38],
    };
    let pkcs1 = pair.private_pkcs1_der();
    let (tag, content, rest) = der::read(&pkcs1).unwrap();
    assert_eq!((tag, rest.len()), (der::SEQUENCE, 0));
    let numbers: Vec<Vec<u8>> = der::items(content)
        .unwrap()
        .into_iter()
        .map(|(tag, value)| {
            assert_eq!(tag, der::INTEGER);
            value.to_vec()
        })
        .collect();
    assert_eq!(
        numbers,
        [
            vec![0],
            vec![0x0c, 0xa1],
            vec![17],
            vec![0x0a, 0xc1],
            vec![61],
            vec![53],
            vec![53],
            vec![49],
            vec![38]
        ]
    );
    let pkcs8 = pair.private_pkcs8_der();
    let (_, content, _) = der::read(&pkcs8).unwrap();
    let parts = der::items(content).unwrap();
    assert_eq!(parts[0], (der::INTEGER, &[0u8][..]));
    assert_eq!(parts[2], (der::OCTET_STRING, &pkcs1[..]));
    assert!(
        !format!("{pair:?}").contains("61"),
        "no private number in the debug text"
    );
}

#[test]
fn test_a_public_key_blob_of_cng_is_read() {
    // from qa-sandbox's copy (the native messaging check's key)
    // BCRYPT_RSAKEY_BLOB: RSA1, bits, the sizes of the exponent and the modulus, no primes; then the numbers
    let modulus = unhex(
        "bf7f78463cfb2ab1c39336606acdc9fcadc29a9a9a7f368256bada617760dc65f2f255190b8098425dcdd9c1d4740d3d88edfcb339a4\
         3873d516538b722d9a780446420d25d3a377be0aa586c6d79e70b5bb86593e003dc22120e51a510b75b735f2f9a9403c6dbea4446d4fa\
         df7e268e48cfbbf8b32b8e9c0c7b77b07f30c75",
    );
    let mut blob = Vec::new();
    for field in [0x3141_5352u32, 1024, 3, modulus.len() as u32, 0, 0] {
        blob.extend_from_slice(&field.to_le_bytes());
    }
    blob.extend_from_slice(&[1, 0, 1]);
    blob.extend_from_slice(&modulus);
    let key = from_public_blob(&blob).unwrap();
    assert_eq!(
        (key.modulus.clone(), key.public_exponent.clone()),
        (modulus, vec![1, 0, 1])
    );
    assert!(key.private_exponent.is_empty() && key.prime1.is_empty() && key.coefficient.is_empty());
    assert_eq!(key.bits(), 1024);
    assert!(from_public_blob(&blob[..30]).is_err());
    blob[0] = 0;
    assert!(from_public_blob(&blob).is_err());
}

#[test]
fn bits_skips_leading_zero_bytes_and_an_empty_modulus_has_none() {
    // the two copies' bits() differed here (qa-sandbox's skipped zero bytes); a key's numbers have none
    assert_eq!(KeyPair::public(vec![0, 0, 0x80, 0], vec![3]).bits(), 16);
    assert_eq!(KeyPair::public(vec![0x01], vec![3]).bits(), 1);
    assert_eq!(KeyPair::public(Vec::new(), vec![3]).bits(), 0);
}

#[test]
fn only_sizes_rsa_has_are_asked_for() {
    for bits in [0, 256, 1000, 16448] {
        assert_eq!(
            KeyPair::generate(bits).unwrap_err().kind(),
            io::ErrorKind::InvalidInput,
            "{bits}"
        );
    }
}

#[cfg(windows)]
mod windows {
    use super::*;
    use std::ffi::{c_char, c_void, CStr};

    #[repr(C)]
    struct Blob {
        size: u32,
        data: *const u8,
    }

    #[repr(C)]
    struct BitBlob {
        size: u32,
        data: *const u8,
        unused_bits: u32,
    }

    #[repr(C)]
    struct AlgorithmId {
        oid: *const c_char,
        parameters: Blob,
    }

    #[repr(C)]
    struct PublicKeyInfo {
        algorithm: AlgorithmId,
        key: BitBlob,
    }

    #[repr(C)]
    struct PrivateKeyInfo {
        version: u32,
        algorithm: AlgorithmId,
        key: Blob,
        attributes: *const c_void,
    }

    #[repr(C)]
    struct PaddingInfo {
        algorithm: *const u16,
    }

    #[link(name = "crypt32", kind = "raw-dylib")]
    extern "system" {
        fn CryptDecodeObjectEx(
            encoding: u32,
            kind: *const c_char,
            encoded: *const u8,
            size: u32,
            flags: u32,
            parameters: *const c_void,
            out: *mut c_void,
            out_size: *mut u32,
        ) -> i32;
        fn CryptImportPublicKeyInfoEx2(
            encoding: u32,
            info: *const PublicKeyInfo,
            flags: u32,
            aux: *const c_void,
            key: *mut *mut c_void,
        ) -> i32;
    }

    #[link(name = "bcrypt", kind = "raw-dylib")]
    extern "system" {
        fn BCryptVerifySignature(
            key: *mut c_void,
            padding: *const c_void,
            hash: *const u8,
            hash_size: u32,
            signature: *const u8,
            signature_size: u32,
            flags: u32,
        ) -> i32;
        fn BCryptDestroyKey(key: *mut c_void) -> i32;
    }

    #[link(name = "kernel32", kind = "raw-dylib")]
    extern "system" {
        fn LocalFree(memory: *mut c_void) -> *mut c_void;
    }

    const X509_ASN_ENCODING: u32 = 1;
    const X509_PUBLIC_KEY_INFO: usize = 8;
    const PKCS_RSA_PRIVATE_KEY: usize = 43;
    const PKCS_PRIVATE_KEY_INFO: usize = 44;
    const CRYPT_DECODE_ALLOC_FLAG: u32 = 0x8000;

    /// Windows' own DER decoder's reading of `der` as `kind`, in memory it allocated (freed when dropped).
    struct Decoded(*mut c_void);

    impl Drop for Decoded {
        fn drop(&mut self) {
            // SAFETY: CryptDecodeObjectEx allocated it with LocalAlloc (CRYPT_DECODE_ALLOC_FLAG).
            unsafe { LocalFree(self.0) };
        }
    }

    fn decode(der: &[u8], kind: usize) -> Option<(Decoded, usize)> {
        let mut out: *mut c_void = std::ptr::null_mut();
        let mut size = 0u32;
        // SAFETY: `kind` is one of the predefined structure types (an integer in the pointer, as wincrypt.h
        // passes them); with CRYPT_DECODE_ALLOC_FLAG the call writes a pointer to memory it allocated.
        let done = unsafe {
            CryptDecodeObjectEx(
                X509_ASN_ENCODING,
                kind as *const c_char,
                der.as_ptr(),
                der.len() as u32,
                CRYPT_DECODE_ALLOC_FLAG,
                std::ptr::null(),
                (&mut out as *mut *mut c_void).cast(),
                &mut size,
            )
        };
        (done != 0).then(|| (Decoded(out), size as usize))
    }

    #[test]
    fn a_new_key_is_read_by_windows_and_its_signature_verifies() {
        let pair = KeyPair::generate(2048).unwrap();
        assert_eq!(pair.bits(), 2048);
        assert_eq!(pair.public_exponent, [1, 0, 1]);
        assert_eq!(pair.prime1.len() + pair.prime2.len(), 256);

        // PKCS#1: a CryptoAPI PRIVATEKEYBLOB ("RSA2", the size, the exponent, the modulus little-endian)
        let (blob, size) = decode(&pair.private_pkcs1_der(), PKCS_RSA_PRIVATE_KEY).expect("Windows reads PKCS#1");
        // SAFETY: Windows wrote `size` bytes there.
        let blob = unsafe { std::slice::from_raw_parts(blob.0 as *const u8, size) };
        assert_eq!(&blob[8..12], b"RSA2");
        assert_eq!(u32::from_le_bytes(blob[12..16].try_into().unwrap()), 2048);
        assert_eq!(u32::from_le_bytes(blob[16..20].try_into().unwrap()), 65537);
        let modulus: Vec<u8> = blob[20..20 + 256].iter().rev().copied().collect();
        assert_eq!(modulus, pair.modulus);

        // PKCS#8: rsaEncryption and the PKCS#1 key
        let (info, _) = decode(&pair.private_pkcs8_der(), PKCS_PRIVATE_KEY_INFO).expect("Windows reads PKCS#8");
        // SAFETY: Windows wrote a CRYPT_PRIVATE_KEY_INFO there.
        let info = unsafe { &*(info.0 as *const PrivateKeyInfo) };
        // SAFETY: the OID is a NUL-terminated string and the key a blob, both inside the decoded memory.
        let (oid, key) = unsafe {
            (
                CStr::from_ptr(info.algorithm.oid).to_str().unwrap(),
                std::slice::from_raw_parts(info.key.data, info.key.size as usize),
            )
        };
        assert_eq!(oid, "1.2.840.113549.1.1.1");
        assert_eq!(key, pair.private_pkcs1_der());

        // the SubjectPublicKeyInfo, imported by Windows, verifies a signature made with the private key
        let message = b"the manifest of a test extension";
        let signature = pair.sign_sha256(message).unwrap();
        assert_eq!(signature.len(), 256);
        let (spki, _) = decode(&pair.public_spki_der(), X509_PUBLIC_KEY_INFO).expect("Windows reads the SPKI");
        let mut key: *mut c_void = std::ptr::null_mut();
        // SAFETY: Windows decoded a CERT_PUBLIC_KEY_INFO there; the key handle is written by the call.
        let imported = unsafe {
            CryptImportPublicKeyInfoEx2(
                X509_ASN_ENCODING,
                spki.0 as *const PublicKeyInfo,
                0,
                std::ptr::null(),
                &mut key,
            )
        };
        assert_ne!(imported, 0);
        let sha256: Vec<u16> = "SHA256".encode_utf16().chain(Some(0)).collect();
        let padding = PaddingInfo {
            algorithm: sha256.as_ptr(),
        };
        let verify = |message: &[u8]| {
            let digest = crate::sha256::digest(message);
            // SAFETY: the key was imported above; the padding names SHA-256 by a live string.
            unsafe {
                BCryptVerifySignature(
                    key,
                    (&padding as *const PaddingInfo).cast(),
                    digest.as_ptr(),
                    32,
                    signature.as_ptr(),
                    signature.len() as u32,
                    2,
                )
            }
        };
        assert_eq!(verify(message), 0);
        assert_ne!(verify(b"another message"), 0);
        // SAFETY: imported above, destroyed once.
        unsafe { BCryptDestroyKey(key) };
    }

    #[test]
    fn two_keys_differ() {
        let one = KeyPair::generate(1024).unwrap();
        let two = KeyPair::generate(1024).unwrap();
        assert_eq!(one.bits(), 1024);
        assert_ne!(one.modulus, two.modulus);
    }
}
