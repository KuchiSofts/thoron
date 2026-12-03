// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! SChannel (secur32), CNG keys (ncrypt) and certificate contexts (crypt32), by their C interfaces.

use std::ffi::c_void;
use std::io::{self, Read, Write};
use std::sync::Arc;

// --- the C interfaces ------------------------------------------------------------------------------------------

#[repr(C)]
#[derive(Clone, Copy)]
struct SecHandle {
    lower: usize,
    upper: usize,
}

/// SecInvalidateHandle's value.
const INVALID: SecHandle = SecHandle {
    lower: usize::MAX,
    upper: usize::MAX,
};

impl SecHandle {
    fn valid(&self) -> bool {
        self.lower != usize::MAX || self.upper != usize::MAX
    }
}

#[repr(C)]
struct SecBuffer {
    size: u32,
    kind: u32,
    data: *mut c_void,
}

impl SecBuffer {
    fn empty(kind: u32) -> SecBuffer {
        SecBuffer {
            size: 0,
            kind,
            data: std::ptr::null_mut(),
        }
    }

    fn of(kind: u32, data: *mut u8, size: usize) -> SecBuffer {
        SecBuffer {
            size: size as u32,
            kind,
            data: data.cast(),
        }
    }

    /// The bytes the buffer points to.
    ///
    /// # Safety
    /// `data` must point to `size` readable bytes, or be null.
    unsafe fn bytes(&self) -> &[u8] {
        if self.data.is_null() || self.size == 0 {
            return &[];
        }
        // SAFETY: as the caller promised.
        unsafe { std::slice::from_raw_parts(self.data as *const u8, self.size as usize) }
    }
}

#[repr(C)]
struct SecBufferDesc {
    version: u32,
    count: u32,
    buffers: *mut SecBuffer,
}

impl SecBufferDesc {
    fn of(buffers: &mut [SecBuffer]) -> SecBufferDesc {
        SecBufferDesc {
            version: 0,
            count: buffers.len() as u32,
            buffers: buffers.as_mut_ptr(),
        }
    }
}

#[repr(C)]
#[derive(Default, Clone, Copy)]
struct StreamSizes {
    header: u32,
    trailer: u32,
    max_message: u32,
    buffers: u32,
    block: u32,
}

/// SecPkgContext_ConnectionInfo.
#[repr(C)]
#[derive(Default)]
struct ConnectionInfo {
    protocol: u32,
    cipher: u32,
    cipher_strength: u32,
    hash: u32,
    hash_strength: u32,
    exchange: u32,
    exchange_strength: u32,
}

#[repr(C)]
struct CertContext {
    encoding: u32,
    encoded: *const u8,
    encoded_size: u32,
    info: *mut c_void,
    store: *mut c_void,
}

/// SCH_CREDENTIALS (Windows 10 1809 and later).
#[repr(C)]
struct SchCredentials {
    version: u32,
    cred_format: u32,
    creds: u32,
    cred_list: *const *const CertContext,
    root_store: *mut c_void,
    mappers: u32,
    mapper_list: *mut c_void,
    session_lifespan: u32,
    flags: u32,
    tls_parameters_count: u32,
    tls_parameters: *mut c_void,
}

/// NCryptKeyName.
#[repr(C)]
struct KeyName {
    name: *const u16,
    algorithm: *const u16,
    legacy_key_spec: u32,
    flags: u32,
}

/// CRYPT_KEY_PROV_INFO.
#[repr(C)]
struct KeyProvInfo {
    container: *const u16,
    provider: *const u16,
    provider_type: u32,
    flags: u32,
    parameters_count: u32,
    parameters: *mut c_void,
    key_spec: u32,
}

#[link(name = "secur32", kind = "raw-dylib")]
extern "system" {
    fn AcquireCredentialsHandleW(
        principal: *const u16,
        package: *const u16,
        credential_use: u32,
        logon_id: *const c_void,
        auth_data: *const c_void,
        get_key: *const c_void,
        get_key_argument: *const c_void,
        credential: *mut SecHandle,
        expiry: *mut i64,
    ) -> i32;
    fn FreeCredentialsHandle(credential: *mut SecHandle) -> i32;
    fn AcceptSecurityContext(
        credential: *mut SecHandle,
        context: *mut SecHandle,
        input: *mut SecBufferDesc,
        requirements: u32,
        data_representation: u32,
        new_context: *mut SecHandle,
        output: *mut SecBufferDesc,
        attributes: *mut u32,
        expiry: *mut i64,
    ) -> i32;
    fn InitializeSecurityContextW(
        credential: *mut SecHandle,
        context: *mut SecHandle,
        target: *const u16,
        requirements: u32,
        reserved1: u32,
        data_representation: u32,
        input: *mut SecBufferDesc,
        reserved2: u32,
        new_context: *mut SecHandle,
        output: *mut SecBufferDesc,
        attributes: *mut u32,
        expiry: *mut i64,
    ) -> i32;
    fn DeleteSecurityContext(context: *mut SecHandle) -> i32;
    fn FreeContextBuffer(buffer: *mut c_void) -> i32;
    fn QueryContextAttributesW(context: *mut SecHandle, attribute: u32, buffer: *mut c_void) -> i32;
    fn EncryptMessage(context: *mut SecHandle, quality: u32, message: *mut SecBufferDesc, sequence: u32) -> i32;
    fn DecryptMessage(context: *mut SecHandle, message: *mut SecBufferDesc, sequence: u32, quality: *mut u32) -> i32;
    fn ApplyControlToken(context: *mut SecHandle, input: *mut SecBufferDesc) -> i32;
}

#[link(name = "crypt32", kind = "raw-dylib")]
extern "system" {
    fn CertCreateCertificateContext(encoding: u32, encoded: *const u8, size: u32) -> *const CertContext;
    fn CertFreeCertificateContext(context: *const CertContext) -> i32;
    fn CertSetCertificateContextProperty(
        context: *const CertContext,
        property: u32,
        flags: u32,
        data: *const c_void,
    ) -> i32;
}

#[link(name = "ncrypt", kind = "raw-dylib")]
extern "system" {
    fn NCryptOpenStorageProvider(provider: *mut usize, name: *const u16, flags: u32) -> i32;
    fn NCryptCreatePersistedKey(
        provider: usize,
        key: *mut usize,
        algorithm: *const u16,
        name: *const u16,
        legacy_key_spec: u32,
        flags: u32,
    ) -> i32;
    fn NCryptSetProperty(object: usize, property: *const u16, input: *const u8, size: u32, flags: u32) -> i32;
    fn NCryptFinalizeKey(key: usize, flags: u32) -> i32;
    fn NCryptExportKey(
        key: usize,
        export_key: usize,
        blob_type: *const u16,
        parameters: *const c_void,
        output: *mut u8,
        size: u32,
        result: *mut u32,
        flags: u32,
    ) -> i32;
    fn NCryptSignHash(
        key: usize,
        padding: *const c_void,
        hash: *const u8,
        hash_size: u32,
        signature: *mut u8,
        signature_size: u32,
        result: *mut u32,
        flags: u32,
    ) -> i32;
    fn NCryptDeleteKey(key: usize, flags: u32) -> i32;
    fn NCryptFreeObject(object: usize) -> i32;
    fn NCryptEnumKeys(
        provider: usize,
        scope: *const u16,
        key_name: *mut *mut KeyName,
        state: *mut *mut c_void,
        flags: u32,
    ) -> i32;
    fn NCryptOpenKey(provider: usize, key: *mut usize, name: *const u16, legacy_key_spec: u32, flags: u32) -> i32;
    fn NCryptFreeBuffer(buffer: *mut c_void) -> i32;
}

#[link(name = "bcrypt", kind = "raw-dylib")]
extern "system" {
    fn BCryptGenRandom(algorithm: *mut c_void, buffer: *mut u8, size: u32, flags: u32) -> i32;
}

#[link(name = "kernel32", kind = "raw-dylib")]
extern "system" {
    fn OpenProcess(access: u32, inherit: i32, pid: u32) -> *mut c_void;
    fn WaitForSingleObject(handle: *mut c_void, milliseconds: u32) -> u32;
    // the times are FILETIMEs: two u32 halves, low first, the layout of a little-endian u64
    fn GetProcessTimes(
        process: *mut c_void,
        creation: *mut u64,
        exit: *mut u64,
        kernel: *mut u64,
        user: *mut u64,
    ) -> i32;
    fn CloseHandle(handle: *mut c_void) -> i32;
}

const SEC_E_OK: i32 = 0;
const SEC_I_CONTINUE_NEEDED: i32 = 0x0009_0312;
const SEC_I_CONTEXT_EXPIRED: i32 = 0x0009_0317;
const SEC_I_RENEGOTIATE: i32 = 0x0009_0321;
const SEC_E_INCOMPLETE_MESSAGE: i32 = 0x8009_0318_u32 as i32;

const SECBUFFER_EMPTY: u32 = 0;
const SECBUFFER_DATA: u32 = 1;
const SECBUFFER_TOKEN: u32 = 2;
const SECBUFFER_EXTRA: u32 = 5;
const SECBUFFER_STREAM_TRAILER: u32 = 6;
const SECBUFFER_STREAM_HEADER: u32 = 7;
const SECBUFFER_ALERT: u32 = 17;

const SECPKG_CRED_INBOUND: u32 = 1;
const SECPKG_CRED_OUTBOUND: u32 = 2;
const SECPKG_ATTR_STREAM_SIZES: u32 = 4;
const SECPKG_ATTR_REMOTE_CERT_CONTEXT: u32 = 0x53;
const SECPKG_ATTR_CONNECTION_INFO: u32 = 0x5a;
const SCH_CREDENTIALS_VERSION: u32 = 5;
const SCH_CRED_MANUAL_CRED_VALIDATION: u32 = 0x8;
const SCH_CRED_NO_DEFAULT_CREDS: u32 = 0x10;
const SCH_USE_STRONG_CRYPTO: u32 = 0x0040_0000;
const SCHANNEL_SHUTDOWN: u32 = 1;

const ISC_REQ: u32 = 0x4 | 0x8 | 0x10 | 0x100 | 0x4000 | 0x8000; // replay, sequence, confidentiality, allocate, extended error, stream
const ASC_REQ: u32 = 0x4 | 0x8 | 0x10 | 0x100 | 0x8000 | 0x10000; // replay, sequence, confidentiality, allocate, extended error, stream

const X509_ASN_ENCODING: u32 = 0x1;
const PKCS_7_ASN_ENCODING: u32 = 0x10000;
const CERT_KEY_PROV_INFO_PROP_ID: u32 = 2;
const NCRYPT_ALLOW_EXPORT_FLAG: u32 = 0x1;
const NCRYPT_ALLOW_PLAINTEXT_EXPORT_FLAG: u32 = 0x2;
const BCRYPT_USE_SYSTEM_PREFERRED_RNG: u32 = 0x2;
const ECDSA_PUBLIC_P256_MAGIC: u32 = 0x3153_4345;
const ECDSA_PRIVATE_P256_MAGIC: u32 = 0x3253_4345;

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(Some(0)).collect()
}

/// An SSPI or NCrypt status as an error (their codes are HRESULTs: Windows has their text).
fn failed(what: &str, status: i32) -> io::Error {
    let text = io::Error::from_raw_os_error(status);
    io::Error::other(format!("{what} failed: 0x{:08x} {text}", status as u32))
}

fn check(what: &str, status: i32) -> io::Result<()> {
    if status != 0 {
        return Err(failed(what, status));
    }
    Ok(())
}

pub fn random(count: usize) -> io::Result<Vec<u8>> {
    let mut out = vec![0u8; count];
    // SAFETY: the buffer is writable for its length; the system's preferred generator needs no handle.
    let status = unsafe {
        BCryptGenRandom(
            std::ptr::null_mut(),
            out.as_mut_ptr(),
            count as u32,
            BCRYPT_USE_SYSTEM_PREFERRED_RNG,
        )
    };
    if status < 0 {
        return Err(io::Error::other(format!(
            "BCryptGenRandom failed: 0x{:08x}",
            status as u32
        )));
    }
    Ok(out)
}

// --- the key and the certificate ------------------------------------------------------------------------------

const PROVIDER: &str = "Microsoft Software Key Storage Provider";
/// The keys' names: this, the time they were made (seconds since 1970), the ID of the process that made them and
/// a random part (names that older runs gave have no process ID).
const KEY_PREFIX: &str = "thoron-tls-";
/// A key older than this was left by a run that ended without deleting it: no run lasts so long.
const STALE: i64 = 86_400;
/// How much later than its key a process may seem to have started and still be the one that made it (the clock
/// may be set back a little while it runs).
const CLOCK_MARGIN: i64 = 60;

const PROCESS_QUERY_LIMITED_INFORMATION: u32 = 0x1000;
const SYNCHRONIZE: u32 = 0x0010_0000;
const ERROR_INVALID_PARAMETER: i32 = 87;
const WAIT_OBJECT_0: u32 = 0;
/// A FILETIME (100 ns since 1601) of the start of 1970.
const FILETIME_1970: u64 = 116_444_736_000_000_000;

/// The name of a key made at `made` (seconds since 1970) by this process.
fn key_name(made: i64, random: &[u8]) -> String {
    let random: String = random.iter().map(|byte| format!("{byte:02x}")).collect();
    format!("{KEY_PREFIX}{made}-{}-{random}", std::process::id())
}

/// When the key of this name was made, and the ID of the process that made it (None in a name an older run gave);
/// None for a name that is not of these keys.
fn key_maker(name: &str) -> Option<(i64, Option<u32>)> {
    let parts: Vec<&str> = name.strip_prefix(KEY_PREFIX)?.split('-').collect();
    let made = parts[0].parse::<i64>().ok()?;
    let pid = match parts[..] {
        [_, pid, _] => pid.parse::<u32>().ok(),
        _ => None,
    };
    Some((made, pid))
}

/// Whether process `pid` may be the one that made a key at `made` (seconds since 1970): it runs, and it started
/// before then. A process that cannot be asked about counts as the one.
fn maker_runs(pid: u32, made: i64) -> bool {
    if pid == std::process::id() {
        return true;
    }
    // SAFETY: a plain call; the handle it gives is closed below.
    let process = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION | SYNCHRONIZE, 0, pid) };
    if process.is_null() {
        // no such process; any other failure (access denied) keeps the key
        return io::Error::last_os_error().raw_os_error() != Some(ERROR_INVALID_PARAMETER);
    }
    let (mut created, mut exited, mut kernel, mut user) = (0u64, 0u64, 0u64, 0u64);
    // SAFETY: an open process handle and four writable FILETIMEs; the handle is closed once.
    let (ended, known) = unsafe {
        let ended = WaitForSingleObject(process, 0) == WAIT_OBJECT_0;
        let known = GetProcessTimes(process, &mut created, &mut exited, &mut kernel, &mut user) != 0;
        CloseHandle(process);
        (ended, known)
    };
    // a process that started after the key was made only has the ID of the one that made it, which ended
    let started = (created.saturating_sub(FILETIME_1970) / 10_000_000) as i64;
    !ended && (!known || started <= made + CLOCK_MARGIN)
}

/// Deletes a stored key by its handle, which is freed either way (NCryptDeleteKey frees it only when it deletes).
///
/// # Safety
/// `key` is an open key handle that is not used again.
unsafe fn delete_key(key: usize) {
    // SAFETY: as the caller promised.
    unsafe {
        if NCryptDeleteKey(key, 0) != 0 {
            NCryptFreeObject(key);
        }
    }
}

/// Deletes the keys of certificates that runs left when they ended without deleting them (killed, or ended while a
/// connection's thread still held the certificate): at once when the process that made one no longer runs, else
/// once it is a day old. Best effort: what cannot be read or deleted stays.
fn delete_stale_keys(provider: usize) {
    let mut stale = Vec::new();
    let mut state: *mut c_void = std::ptr::null_mut();
    loop {
        let mut found: *mut KeyName = std::ptr::null_mut();
        // SAFETY: the provider is open; the call writes a key name and its enumeration state, both freed below.
        let status = unsafe { NCryptEnumKeys(provider, std::ptr::null(), &mut found, &mut state, 0) };
        if status != 0 || found.is_null() {
            break;
        }
        // SAFETY: the key name is a NUL-terminated UTF-16 string of the structure the call gave.
        let name = unsafe {
            let at = (*found).name;
            let length = (0..).take_while(|&i| *at.add(i) != 0).count();
            String::from_utf16_lossy(std::slice::from_raw_parts(at, length))
        };
        // SAFETY: given by NCryptEnumKeys, freed once.
        unsafe { NCryptFreeBuffer(found.cast()) };
        let Some((made, pid)) = key_maker(&name) else {
            continue;
        };
        if super::now() - made > STALE || pid.is_some_and(|pid| !maker_runs(pid, made)) {
            stale.push(name);
        }
    }
    if !state.is_null() {
        // SAFETY: the enumeration state NCryptEnumKeys made, freed once.
        unsafe { NCryptFreeBuffer(state) };
    }
    for name in stale {
        let name = wide(&name);
        let mut key = 0usize;
        // SAFETY: the name is NUL-terminated; the handle the call gives is deleted (and freed) once.
        unsafe {
            if NCryptOpenKey(provider, &mut key, name.as_ptr(), 0, 0) == 0 {
                delete_key(key);
            }
        }
    }
}

/// An ECDSA P-256 key of CNG's software key storage, stored under a name of its own while it lives (SChannel
/// opens it by that name), and the certificate context it is the key of.
pub struct Key {
    provider: usize,
    key: usize,
    name: Vec<u16>,
    context: *const CertContext,
}

// SAFETY: CNG key and provider handles and certificate contexts may be used from any thread; this type only
// reads them after it is made, and frees them once, in Drop.
unsafe impl Send for Key {}
unsafe impl Sync for Key {}

impl Drop for Key {
    fn drop(&mut self) {
        // SAFETY: each handle was made by this type and is freed once here. delete_key deletes the stored key and
        // frees its handle.
        unsafe {
            if !self.context.is_null() {
                CertFreeCertificateContext(self.context);
            }
            if self.key != 0 {
                delete_key(self.key);
            }
            if self.provider != 0 {
                NCryptFreeObject(self.provider);
            }
        }
    }
}

impl Key {
    pub fn new() -> io::Result<Key> {
        let mut key = Key {
            provider: 0,
            key: 0,
            name: Vec::new(),
            context: std::ptr::null(),
        };
        let provider = wide(PROVIDER);
        // SAFETY: the name is a NUL-terminated UTF-16 string; the handle is written by the call.
        check("NCryptOpenStorageProvider", unsafe {
            NCryptOpenStorageProvider(&mut key.provider, provider.as_ptr(), 0)
        })?;
        delete_stale_keys(key.provider);
        key.name = wide(&key_name(super::now(), &random(12)?));
        let algorithm = wide("ECDSA_P256");
        // SAFETY: the strings are NUL-terminated UTF-16 and outlive the call; the handle is written by it.
        check("NCryptCreatePersistedKey", unsafe {
            NCryptCreatePersistedKey(key.provider, &mut key.key, algorithm.as_ptr(), key.name.as_ptr(), 0, 0)
        })?;
        // the private key is written out for servers that run elsewhere (private_key_pem)
        let policy = (NCRYPT_ALLOW_EXPORT_FLAG | NCRYPT_ALLOW_PLAINTEXT_EXPORT_FLAG).to_le_bytes();
        let property = wide("Export Policy");
        // SAFETY: the property name is NUL-terminated; the value is the 4 bytes of a DWORD.
        check("NCryptSetProperty", unsafe {
            NCryptSetProperty(key.key, property.as_ptr(), policy.as_ptr(), 4, 0)
        })?;
        // SAFETY: the key handle was just made and is finalized once.
        check("NCryptFinalizeKey", unsafe { NCryptFinalizeKey(key.key, 0) })?;
        Ok(key)
    }

    fn export(&self, blob_type: &str) -> io::Result<Vec<u8>> {
        let blob_type = wide(blob_type);
        let mut size = 0u32;
        // SAFETY: a null output asks for the size only.
        check("NCryptExportKey", unsafe {
            NCryptExportKey(
                self.key,
                0,
                blob_type.as_ptr(),
                std::ptr::null(),
                std::ptr::null_mut(),
                0,
                &mut size,
                0,
            )
        })?;
        let mut blob = vec![0u8; size as usize];
        // SAFETY: the output is writable for the size asked for.
        check("NCryptExportKey", unsafe {
            NCryptExportKey(
                self.key,
                0,
                blob_type.as_ptr(),
                std::ptr::null(),
                blob.as_mut_ptr(),
                size,
                &mut size,
                0,
            )
        })?;
        blob.truncate(size as usize);
        Ok(blob)
    }

    /// The public point, uncompressed (0x04, X, Y).
    pub fn public_point(&self) -> io::Result<Vec<u8>> {
        let blob = self.export("ECCPUBLICBLOB")?;
        if blob.len() != 8 + 64 || blob[..4] != ECDSA_PUBLIC_P256_MAGIC.to_le_bytes() {
            return Err(io::Error::other("CNG exported no P-256 public key"));
        }
        let mut point = vec![4u8];
        point.extend_from_slice(&blob[8..]);
        Ok(point)
    }

    /// The key in PKCS#8.
    pub fn pkcs8(&self) -> io::Result<Vec<u8>> {
        let mut blob = self.export("ECCPRIVATEBLOB")?;
        if blob.len() != 8 + 96 || blob[..4] != ECDSA_PRIVATE_P256_MAGIC.to_le_bytes() {
            return Err(io::Error::other("CNG exported no P-256 private key"));
        }
        let mut point = vec![4u8];
        point.extend_from_slice(&blob[8..72]);
        let pkcs8 = super::ec_pkcs8(&blob[72..], &point);
        blob.fill(0);
        Ok(pkcs8)
    }

    /// The ECDSA signature (r and s) of a SHA-256 digest.
    pub fn sign(&self, digest: &[u8; 32]) -> io::Result<[u8; 64]> {
        let mut signature = [0u8; 64];
        let mut size = 0u32;
        // SAFETY: the digest is 32 bytes, the output 64, what a P-256 signature takes.
        check("NCryptSignHash", unsafe {
            NCryptSignHash(
                self.key,
                std::ptr::null(),
                digest.as_ptr(),
                32,
                signature.as_mut_ptr(),
                64,
                &mut size,
                0,
            )
        })?;
        if size != 64 {
            return Err(io::Error::other("NCryptSignHash gave no P-256 signature"));
        }
        Ok(signature)
    }

    /// The name the key is stored under (NUL-terminated UTF-16).
    #[cfg(test)]
    pub(super) fn name(&self) -> &[u16] {
        &self.name
    }

    /// The certificate context (a PCCERT_CONTEXT).
    #[cfg(test)]
    pub(super) fn context(&self) -> *const c_void {
        self.context.cast()
    }

    /// The certificate `der` as a context whose private key is this key (named by its provider and name).
    pub fn attach(mut self, der: &[u8]) -> io::Result<Key> {
        // SAFETY: `der` is readable for its length; the context made is freed in Drop.
        self.context = unsafe {
            CertCreateCertificateContext(X509_ASN_ENCODING | PKCS_7_ASN_ENCODING, der.as_ptr(), der.len() as u32)
        };
        if self.context.is_null() {
            return Err(io::Error::last_os_error());
        }
        let provider = wide(PROVIDER);
        let info = KeyProvInfo {
            container: self.name.as_ptr(),
            provider: provider.as_ptr(),
            provider_type: 0,
            flags: 0,
            parameters_count: 0,
            parameters: std::ptr::null_mut(),
            key_spec: 0,
        };
        // SAFETY: the context is valid and the structure's strings outlive the call (the property is copied).
        let done = unsafe {
            CertSetCertificateContextProperty(
                self.context,
                CERT_KEY_PROV_INFO_PROP_ID,
                0,
                (&info as *const KeyProvInfo).cast(),
            )
        };
        if done == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(self)
    }
}

// --- credentials and streams ------------------------------------------------------------------------------------

/// An SChannel credential: the server's (with its certificate) or a client's.
pub struct Credential {
    handle: SecHandle,
    server: bool,
    _certificate: Option<super::Certificate>,
}

// SAFETY: an SSPI credential handle may be used by any number of contexts on any threads; it is freed once.
unsafe impl Send for Credential {}
unsafe impl Sync for Credential {}

impl Drop for Credential {
    fn drop(&mut self) {
        // SAFETY: the handle was acquired by this type and is freed once.
        unsafe { FreeCredentialsHandle(&mut self.handle) };
    }
}

impl Credential {
    fn acquire(direction: u32, certificate: Option<&super::Certificate>, flags: u32) -> io::Result<Credential> {
        let certificates: Vec<*const CertContext> = certificate.iter().map(|c| c.key.context).collect();
        let data = SchCredentials {
            version: SCH_CREDENTIALS_VERSION,
            cred_format: 0,
            creds: certificates.len() as u32,
            cred_list: if certificates.is_empty() {
                std::ptr::null()
            } else {
                certificates.as_ptr()
            },
            root_store: std::ptr::null_mut(),
            mappers: 0,
            mapper_list: std::ptr::null_mut(),
            session_lifespan: 0,
            flags,
            tls_parameters_count: 0,
            tls_parameters: std::ptr::null_mut(),
        };
        let package = wide("Microsoft Unified Security Protocol Provider");
        let mut handle = INVALID;
        let mut expiry = 0i64;
        // SAFETY: the package name is NUL-terminated; `data` and the certificate list outlive the call; the
        // handle is written by it.
        let status = unsafe {
            AcquireCredentialsHandleW(
                std::ptr::null(),
                package.as_ptr(),
                direction,
                std::ptr::null(),
                (&data as *const SchCredentials).cast(),
                std::ptr::null(),
                std::ptr::null(),
                &mut handle,
                &mut expiry,
            )
        };
        check("AcquireCredentialsHandle", status)?;
        Ok(Credential {
            handle,
            server: direction == SECPKG_CRED_INBOUND,
            _certificate: certificate.cloned(),
        })
    }

    pub fn server(certificate: &super::Certificate) -> io::Result<Credential> {
        Credential::acquire(SECPKG_CRED_INBOUND, Some(certificate), SCH_USE_STRONG_CRYPTO)
    }

    fn client() -> io::Result<Credential> {
        Credential::acquire(
            SECPKG_CRED_OUTBOUND,
            None,
            SCH_CRED_MANUAL_CRED_VALIDATION | SCH_CRED_NO_DEFAULT_CREDS | SCH_USE_STRONG_CRYPTO,
        )
    }
}

/// The most a record takes (16 KiB of data and what TLS adds), read at a time.
const RECEIVE: usize = 16 * 1024 + 512;

pub struct Stream<S> {
    stream: S,
    credential: Arc<Credential>,
    context: SecHandle,
    /// The client's name of the server, for SChannel.
    target: Vec<u16>,
    /// The client's pin: the SHA-256 of the certificate the server must have.
    fingerprint: Option<[u8; 32]>,
    sizes: StreamSizes,
    /// Bytes received and not yet decrypted (or handed to the handshake).
    incoming: Vec<u8>,
    plain: Vec<u8>,
    plain_at: usize,
    closed: bool,
}

impl<S> Drop for Stream<S> {
    fn drop(&mut self) {
        if self.context.valid() {
            // SAFETY: the context was made by this stream's handshake and is deleted once.
            unsafe { DeleteSecurityContext(&mut self.context) };
        }
    }
}

impl<S: Read + Write> Stream<S> {
    fn new(stream: S, credential: Arc<Credential>) -> Stream<S> {
        Stream {
            stream,
            credential,
            context: INVALID,
            target: wide(""),
            fingerprint: None,
            sizes: StreamSizes::default(),
            incoming: Vec::new(),
            plain: Vec::new(),
            plain_at: 0,
            closed: false,
        }
    }

    pub fn accept(stream: S, credential: Arc<Credential>) -> io::Result<Stream<S>> {
        let mut this = Stream::new(stream, credential);
        this.handshake(true)?;
        Ok(this)
    }

    pub fn connect(stream: S, server_name: &str, fingerprint: &[u8; 32]) -> io::Result<Stream<S>> {
        let mut this = Stream::new(stream, Arc::new(Credential::client()?));
        this.target = wide(server_name);
        this.fingerprint = Some(*fingerprint);
        this.handshake(false)?;
        Ok(this)
    }

    pub fn get_ref(&self) -> &S {
        &self.stream
    }

    /// The protocol as Python's `SSLSocket.version()` names it.
    pub fn protocol(&mut self) -> &'static str {
        let mut info = ConnectionInfo::default();
        // SAFETY: the context is established; the structure is the one SECPKG_ATTR_CONNECTION_INFO fills.
        let status = unsafe {
            QueryContextAttributesW(
                &mut self.context,
                SECPKG_ATTR_CONNECTION_INFO,
                (&mut info as *mut ConnectionInfo).cast(),
            )
        };
        // SP_PROT_*: the server's bit and the client's bit of each version
        match (status, info.protocol) {
            (0, 0x1000 | 0x2000) => "TLSv1.3",
            (0, 0x400 | 0x800) => "TLSv1.2",
            (0, 0x100 | 0x200) => "TLSv1.1",
            (0, 0x40 | 0x80) => "TLSv1",
            _ => "unknown",
        }
    }

    pub fn get_mut(&mut self) -> &mut S {
        &mut self.stream
    }

    /// Reads what the connection has (up to a record) after `incoming`; 0 at its end.
    fn receive(&mut self) -> io::Result<usize> {
        let at = self.incoming.len();
        self.incoming.resize(at + RECEIVE, 0);
        let result = loop {
            match self.stream.read(&mut self.incoming[at..]) {
                Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                other => break other,
            }
        };
        self.incoming.truncate(at + *result.as_ref().unwrap_or(&0));
        result
    }

    /// One call of the handshake (AcceptSecurityContext or InitializeSecurityContextW), with `incoming` as its
    /// input when `with_input`; sends the token it gives and keeps the input it did not take.
    fn call(&mut self, with_input: bool) -> io::Result<i32> {
        let mut input = [
            SecBuffer::of(SECBUFFER_TOKEN, self.incoming.as_mut_ptr(), self.incoming.len()),
            SecBuffer::empty(SECBUFFER_EMPTY),
        ];
        let mut input_desc = SecBufferDesc::of(&mut input);
        let input_pointer: *mut SecBufferDesc = if with_input {
            &mut input_desc
        } else {
            std::ptr::null_mut()
        };
        let mut output = [
            SecBuffer::empty(SECBUFFER_TOKEN),
            SecBuffer::empty(SECBUFFER_ALERT),
            SecBuffer::empty(SECBUFFER_EMPTY),
        ];
        let mut output_desc = SecBufferDesc::of(&mut output);
        let mut credential = self.credential.handle;
        let context: *mut SecHandle = &mut self.context;
        let existing = if self.context.valid() {
            context
        } else {
            std::ptr::null_mut()
        };
        let mut attributes = 0u32;
        let mut expiry = 0i64;
        // SAFETY: the buffers point to `incoming` (alive and not moved during the call) or are empty for SChannel
        // to fill (ALLOCATE_MEMORY); the credential is a live handle copied for the call; the context is this
        // stream's own (made by the first call, then updated in place).
        let status = unsafe {
            if self.credential.server {
                AcceptSecurityContext(
                    &mut credential,
                    existing,
                    input_pointer,
                    ASC_REQ,
                    0,
                    context,
                    &mut output_desc,
                    &mut attributes,
                    &mut expiry,
                )
            } else {
                InitializeSecurityContextW(
                    &mut credential,
                    existing,
                    self.target.as_ptr(),
                    ISC_REQ,
                    0,
                    0,
                    input_pointer,
                    0,
                    context,
                    &mut output_desc,
                    &mut attributes,
                    &mut expiry,
                )
            }
        };
        let mut sent = Ok(());
        for buffer in &output {
            if buffer.data.is_null() {
                continue;
            }
            if buffer.kind == SECBUFFER_TOKEN && sent.is_ok() {
                // SAFETY: SChannel allocated `size` bytes there.
                sent = self
                    .stream
                    .write_all(unsafe { buffer.bytes() })
                    .and_then(|()| self.stream.flush());
            }
            // SAFETY: allocated by SChannel (ALLOCATE_MEMORY), freed once.
            unsafe { FreeContextBuffer(buffer.data) };
        }
        if with_input && status != SEC_E_INCOMPLETE_MESSAGE {
            let extra = if input[1].kind == SECBUFFER_EXTRA {
                input[1].size as usize
            } else {
                0
            };
            let taken = self.incoming.len() - extra.min(self.incoming.len());
            self.incoming.drain(..taken);
        }
        sent?;
        Ok(status)
    }

    /// The handshake, until SChannel says it is done (also for TLS 1.3's messages after it).
    fn handshake(&mut self, mut with_input: bool) -> io::Result<()> {
        let mut need_more = with_input && self.incoming.is_empty();
        loop {
            if need_more && self.receive()? == 0 {
                return Err(io::Error::new(
                    io::ErrorKind::ConnectionAborted,
                    "the connection closed during the TLS handshake",
                ));
            }
            let status = self.call(with_input)?;
            with_input = true;
            match status {
                SEC_E_OK => return self.established(),
                SEC_I_CONTINUE_NEEDED => need_more = self.incoming.is_empty(),
                SEC_E_INCOMPLETE_MESSAGE => need_more = true,
                other => return Err(failed("the TLS handshake", other)),
            }
        }
    }

    /// After the handshake: the record sizes, and the client's check of the server's certificate.
    fn established(&mut self) -> io::Result<()> {
        // SAFETY: the context is established; the structure is the one SECPKG_ATTR_STREAM_SIZES fills.
        check("QueryContextAttributes", unsafe {
            QueryContextAttributesW(
                &mut self.context,
                SECPKG_ATTR_STREAM_SIZES,
                (&mut self.sizes as *mut StreamSizes).cast(),
            )
        })?;
        let Some(fingerprint) = self.fingerprint else {
            return Ok(());
        };
        let mut remote: *const CertContext = std::ptr::null();
        // SAFETY: the attribute gives a certificate context, freed below.
        check("QueryContextAttributes", unsafe {
            QueryContextAttributesW(
                &mut self.context,
                SECPKG_ATTR_REMOTE_CERT_CONTEXT,
                (&mut remote as *mut *const CertContext).cast(),
            )
        })?;
        if remote.is_null() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "the server sent no certificate",
            ));
        }
        // SAFETY: the context is valid until freed; its encoded certificate is `encoded_size` bytes.
        let got = unsafe {
            let der = std::slice::from_raw_parts((*remote).encoded, (*remote).encoded_size as usize);
            let got = crate::sha256::digest(der);
            CertFreeCertificateContext(remote);
            got
        };
        if got != fingerprint {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "the server's certificate is not the one expected",
            ));
        }
        Ok(())
    }

    pub fn shutdown(&mut self) -> io::Result<()> {
        let mut token = SCHANNEL_SHUTDOWN;
        let mut buffers = [SecBuffer::of(SECBUFFER_TOKEN, (&mut token as *mut u32).cast(), 4)];
        let mut desc = SecBufferDesc::of(&mut buffers);
        // SAFETY: the context is established; the token buffer is the 4 bytes of a DWORD alive for the call.
        check("ApplyControlToken", unsafe {
            ApplyControlToken(&mut self.context, &mut desc)
        })?;
        match self.call(false)? {
            SEC_E_OK | SEC_I_CONTEXT_EXPIRED => Ok(()),
            other => Err(failed("TLS close_notify", other)),
        }
    }

    /// Decrypts the first record of `incoming`: false when more bytes are needed.
    fn decrypt(&mut self) -> io::Result<bool> {
        let mut buffers = [
            SecBuffer::of(SECBUFFER_DATA, self.incoming.as_mut_ptr(), self.incoming.len()),
            SecBuffer::empty(SECBUFFER_EMPTY),
            SecBuffer::empty(SECBUFFER_EMPTY),
            SecBuffer::empty(SECBUFFER_EMPTY),
        ];
        let mut desc = SecBufferDesc::of(&mut buffers);
        // SAFETY: the data buffer is `incoming`, decrypted in place; the other buffers are filled with pointers
        // into it.
        let status = unsafe { DecryptMessage(&mut self.context, &mut desc, 0, std::ptr::null_mut()) };
        match status {
            SEC_E_INCOMPLETE_MESSAGE => return Ok(false),
            SEC_I_CONTEXT_EXPIRED => {
                self.closed = true;
                self.incoming.clear();
                return Ok(true);
            }
            SEC_E_OK | SEC_I_RENEGOTIATE => {}
            other => return Err(failed("TLS decryption", other)),
        }
        let mut plain = Vec::new();
        let mut extra = Vec::new();
        for buffer in &buffers {
            // SAFETY: SChannel pointed these buffers into `incoming`, which is still alive and unchanged.
            match buffer.kind {
                SECBUFFER_DATA => plain = unsafe { buffer.bytes() }.to_vec(),
                SECBUFFER_EXTRA => extra = unsafe { buffer.bytes() }.to_vec(),
                _ => {}
            }
        }
        self.incoming = extra;
        self.plain = plain;
        self.plain_at = 0;
        if status == SEC_I_RENEGOTIATE {
            // TLS 1.3's messages after the handshake (a session ticket, a key update) go to the handshake call
            self.handshake(true)?;
        }
        Ok(true)
    }

    pub fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        loop {
            if self.plain_at < self.plain.len() {
                let n = buf.len().min(self.plain.len() - self.plain_at);
                buf[..n].copy_from_slice(&self.plain[self.plain_at..self.plain_at + n]);
                self.plain_at += n;
                return Ok(n);
            }
            if self.closed || buf.is_empty() {
                return Ok(0);
            }
            if !self.incoming.is_empty() && self.decrypt()? {
                continue;
            }
            if self.receive()? == 0 {
                if self.incoming.is_empty() {
                    self.closed = true;
                    return Ok(0);
                }
                return Err(io::Error::new(
                    io::ErrorKind::UnexpectedEof,
                    "the connection closed inside a TLS record",
                ));
            }
        }
    }

    pub fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        if data.is_empty() {
            return Ok(0);
        }
        let StreamSizes {
            header,
            trailer,
            max_message,
            ..
        } = self.sizes;
        let (header, trailer) = (header as usize, trailer as usize);
        let n = data.len().min(max_message as usize);
        let mut message = vec![0u8; header + n + trailer];
        message[header..header + n].copy_from_slice(&data[..n]);
        let base = message.as_mut_ptr();
        // SAFETY: the three buffers are consecutive parts of `message`.
        let mut buffers = unsafe {
            [
                SecBuffer::of(SECBUFFER_STREAM_HEADER, base, header),
                SecBuffer::of(SECBUFFER_DATA, base.add(header), n),
                SecBuffer::of(SECBUFFER_STREAM_TRAILER, base.add(header + n), trailer),
                SecBuffer::empty(SECBUFFER_EMPTY),
            ]
        };
        let mut desc = SecBufferDesc::of(&mut buffers);
        // SAFETY: the buffers point into `message`, which outlives the call; SChannel encrypts in place.
        check("TLS encryption", unsafe {
            EncryptMessage(&mut self.context, 0, &mut desc, 0)
        })?;
        for buffer in &buffers[..3] {
            // SAFETY: the buffers still point into `message`, with the sizes SChannel set.
            self.stream.write_all(unsafe { buffer.bytes() })?;
        }
        Ok(n)
    }

    pub fn flush(&mut self) -> io::Result<()> {
        self.stream.flush()
    }
}
