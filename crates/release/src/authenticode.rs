// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

#![doc = include_str!("doc/authenticode.txt")]

use std::collections::HashMap;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use regex::Regex;

use crate::elf_check::{path_key, rglob};
use crate::pe_check::suffix;
use crate::py;
use crate::run::{self, Done};
use thoron_common::pyargs::{Nargs, Opt, Parser};

pub const DOC: &str = include_str!("doc/authenticode.txt");

pub const SUFFIXES: &[&str] = &[".exe", ".dll"];
/// files per signtool call (a command line has a length limit)
pub const BATCH: usize = 50;
pub const SDK_BIN: &str = r"C:\Program Files (x86)\Windows Kits\10\bin";

/// What Windows PowerShell's Get-AuthenticodeSignature reported of a file, as the check read it (its status in
/// words, whether a timestamp countersigns the signature, the signer's subject): Windows' own WinVerifyTrust and
/// the signer's certificate, read here as Get-AuthenticodeSignature reads them ([`signature`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Signature {
    /// `[string]$s.Status`: Valid, NotSigned, HashMismatch, NotTrusted, NotSupportedFileFormat, Incompatible or
    /// UnknownError (empty when Get-AuthenticodeSignature gave nothing).
    pub status: String,
    /// `[bool]$s.TimeStamperCertificate`.
    pub timestamped: bool,
    /// `[string]$s.SignerCertificate.Subject` ("CN=..., O=..., C=..."; empty without a signer).
    pub signer: String,
}

/// How each file's signature is read: its [`Signature`], or the words of the error that stopped the check there
/// (the PowerShell that read them stopped at its first error, the rest of the files unread). Tests give stand-ins.
pub type Reader<'a> = &'a mut dyn FnMut(&Path) -> Result<Signature, String>;

/// How files are checked: each file that is not signed, trusted and timestamped, and why
/// ([`signatures_check`]); the error is one Python did not catch. Tests give stand-ins.
pub type Checker<'a> = &'a mut dyn FnMut(&[PathBuf]) -> Result<Vec<(PathBuf, String)>, String>;

pub const NO_ERROR: u32 = 0;
pub const NTE_BAD_ALGID: u32 = 0x8009_0008;
pub const TRUST_E_NOSIGNATURE: u32 = 0x800B_0100;
pub const TRUST_E_BAD_DIGEST: u32 = 0x8009_6010;
pub const CRYPT_E_BAD_MSG: u32 = 0x8009_200D;
pub const TRUST_E_PROVIDER_UNKNOWN: u32 = 0x800B_0001;
pub const TRUST_E_EXPLICIT_DISTRUST: u32 = 0x800B_0111;

/// The status PowerShell names for WinVerifyTrust's answer (GetSignatureStatusFromWin32Error).
pub fn status_of(error: u32) -> &'static str {
    match error {
        NO_ERROR => "Valid",
        NTE_BAD_ALGID => "Incompatible",
        TRUST_E_NOSIGNATURE => "NotSigned",
        TRUST_E_BAD_DIGEST | CRYPT_E_BAD_MSG => "HashMismatch",
        TRUST_E_PROVIDER_UNKNOWN => "NotSupportedFileFormat",
        TRUST_E_EXPLICIT_DISTRUST => "NotTrusted",
        _ => "UnknownError",
    }
}

/// The answer PowerShell takes for a SIGNATURE_STATE of WTGetSignatureInfo (GetErrorFromSignatureState).
pub fn error_of_state(state: i32) -> u32 {
    match state {
        // unsigned: missing, unsupported, by policy
        0..=2 => TRUST_E_NOSIGNATURE,
        // invalid: corrupt
        3 => TRUST_E_BAD_DIGEST,
        // invalid: by policy
        4 => CRYPT_E_BAD_MSG,
        // valid, trusted
        5 | 6 => NO_ERROR,
        // untrusted
        7 => TRUST_E_EXPLICIT_DISTRUST,
        _ => TRUST_E_NOSIGNATURE,
    }
}

/// A refusal or a failure of signing or of the check.
#[derive(Debug, PartialEq, Eq)]
pub struct SigningError(pub String);

/// How other programs are run: the command line and the most seconds it may take. Tests give stand-ins.
pub type Runner<'a> = &'a mut dyn FnMut(&[String], u64) -> Result<Done, String>;

/// Programs run for real, stopped after their time (Python's `subprocess.run(..., timeout=...)`).
pub fn real_run(command: &[String], timeout: u64) -> Result<Done, String> {
    run::output_timeout(command, std::time::Duration::from_secs(timeout))
}

fn name_of(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// Every .exe and .dll of `paths`: a folder whole (recursively), a file as it is.
pub fn files_of(paths: &[PathBuf]) -> Result<Vec<PathBuf>, SigningError> {
    let mut found = Vec::new();
    for path in paths {
        if path.is_dir() {
            let mut inside: Vec<PathBuf> = rglob(path)
                .into_iter()
                .filter(|p| p.is_file() && SUFFIXES.contains(&suffix(p).to_lowercase().as_str()))
                .collect();
            inside.sort_by_key(|p| path_key(p));
            found.extend(inside);
        } else if path.is_file() {
            if !SUFFIXES.contains(&suffix(path).to_lowercase().as_str()) {
                return Err(SigningError(format!(
                    "{}: not a program or library (.exe, .dll)",
                    name_of(path)
                )));
            }
            found.push(path.clone());
        } else {
            return Err(SigningError(format!("{}: not there", py::path_str(path))));
        }
    }
    Ok(found)
}

/// The newest x64 signtool.exe of the Windows SDK in `sdk_bin`, or None.
pub fn find_signtool_in(sdk_bin: &Path) -> Option<PathBuf> {
    let version = |folder: &Path| -> Vec<u64> {
        name_of(folder)
            .split('.')
            .filter(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()))
            .map(|p| p.parse().unwrap_or(0))
            .collect()
    };
    let entries = fs::read_dir(sdk_bin).ok()?;
    let mut candidates: Vec<PathBuf> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|d| {
            let name = name_of(d);
            let matches = if cfg!(windows) {
                name.to_lowercase().starts_with("10.")
            } else {
                name.starts_with("10.")
            };
            matches && d.join("x64").join("signtool.exe").is_file()
        })
        .map(|d| d.join("x64").join("signtool.exe"))
        .collect();
    candidates.sort_by_key(|p| path_key(p));
    let mut best: Option<(PathBuf, Vec<u64>)> = None;
    for candidate in candidates {
        let v = version(candidate.parent()?.parent()?);
        if best.as_ref().is_none_or(|(_, b)| v > *b) {
            best = Some((candidate, v));
        }
    }
    best.map(|(p, _)| p)
}

/// The newest x64 signtool.exe of the Windows SDK, or None.
pub fn find_signtool() -> Option<PathBuf> {
    find_signtool_in(Path::new(SDK_BIN))
}

fn thumbprint_ok(text: &str) -> bool {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| Regex::new(r"^[0-9A-Fa-f]{40}\n?\z").unwrap())
        .is_match(text)
}

fn timestamp_ok(text: &str) -> bool {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| Regex::new(r#"^https?://[^\s"']+\n?\z"#).unwrap())
        .is_match(text)
}

/// signtool's command lines for `files`, in batches.
pub fn sign_commands(
    signtool: &Path,
    thumbprint: &str,
    timestamp: &str,
    description: &str,
    files: &[PathBuf],
) -> Result<Vec<Vec<String>>, SigningError> {
    if !thumbprint_ok(thumbprint) {
        return Err(SigningError(
            "the thumbprint is the certificate's SHA-1: 40 hexadecimal characters".into(),
        ));
    }
    if !timestamp_ok(timestamp) {
        return Err(SigningError(
            "the timestamp server is an http or https address (RFC 3161, the issuer's)".into(),
        ));
    }
    let head: Vec<String> = [
        &py::path_str(signtool),
        "sign",
        "/sha1",
        &thumbprint.to_uppercase(),
        "/fd",
        "sha256",
        "/tr",
        timestamp,
        "/td",
        "sha256",
        "/d",
        description,
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    Ok(files
        .chunks(BATCH)
        .map(|batch| {
            let mut line = head.clone();
            line.extend(batch.iter().map(|f| py::path_str(f)));
            line
        })
        .collect())
}

/// `os.path.normcase`: on Windows without case and with `\`.
fn normcase(path: &str) -> String {
    if cfg!(windows) {
        path.replace('/', "\\").to_lowercase()
    } else {
        path.to_string()
    }
}

/// The problem of each file that is not signed, not trusted or not timestamped, in the files' order (empty when
/// all are), from each file's signature as `read` gives it. A file given twice has one problem, in its first
/// place; once a file could not be read, neither could the files after it (the check stopped there).
pub fn check_with(files: &[PathBuf], read: Reader) -> Vec<(PathBuf, String)> {
    // the signatures by the path as the check printed it, as Python's dict had them
    let mut seen: HashMap<String, Signature> = HashMap::new();
    let mut stopped = String::new();
    for f in files {
        match read(f) {
            Ok(signature) => {
                seen.insert(normcase(&py::path_str(f)), signature);
            }
            Err(said) => {
                stopped = said;
                break;
            }
        }
    }
    let mut problems: Vec<(PathBuf, String)> = Vec::new();
    let mut note = |f: &PathBuf, why: String| match problems.iter_mut().find(|(p, _)| path_key(p) == path_key(f)) {
        Some(pair) => pair.1 = why,
        None => problems.push((f.clone(), why)),
    };
    for f in files {
        let Some(signature) = seen.get(&normcase(&py::path_str(f))) else {
            let said: String = py::strip(&stopped).chars().take(200).collect();
            note(f, format!("its signature could not be read ({said})"));
            continue;
        };
        if signature.status != "Valid" {
            note(f, format!("not signed as Windows trusts it ({})", signature.status));
        } else if !signature.timestamped {
            note(f, format!("signed by {} but without a timestamp", signature.signer));
        }
    }
    problems
}

/// Each of `files` that is not signed, not trusted or not timestamped, and why, in the files' order; empty when
/// all are. Each signature is read as Get-AuthenticodeSignature reads it ([`signature`]). Get-AuthenticodeSignature
/// is Windows': elsewhere the check ends as it did when no PowerShell could be started, with an error Python did
/// not catch.
pub fn signatures_check(files: &[PathBuf]) -> Result<Vec<(PathBuf, String)>, String> {
    if files.is_empty() {
        return Ok(Vec::new());
    }
    #[cfg(windows)]
    {
        let mut reader = wintrust::Signatures::new();
        Ok(check_with(files, &mut |path| reader.read(path)))
    }
    #[cfg(not(windows))]
    {
        Err(run::spawn_error(
            &std::io::Error::from(std::io::ErrorKind::NotFound),
            "powershell",
        ))
    }
}

/// [`signatures_check`], for the callers that gave the check a way to run programs: none is run any more.
pub fn check(files: &[PathBuf], _run: Runner) -> Result<Vec<(PathBuf, String)>, String> {
    signatures_check(files)
}

/// `Get-AuthenticodeSignature -LiteralPath <path>` as the check read it, with Windows' own functions (WinTrust and
/// crypt32): the signature of a catalog first (WTGetSignatureInfo), and when that is not valid the file's own
/// (WinVerifyTrust, no revocation check), as Windows PowerShell 5.1 does; the error that stopped the check when
/// the file is not there or cannot be opened. Each call starts as a new PowerShell did.
#[cfg(windows)]
pub fn signature(path: &Path) -> Result<Signature, String> {
    wintrust::Signatures::new().read(path)
}

/// Windows' WinTrust and crypt32, as Windows PowerShell 5.1's Get-AuthenticodeSignature calls them
/// (System.Management.Automation's SignatureHelper).
#[cfg(windows)]
pub mod wintrust {
    use std::ffi::c_void;
    use std::os::windows::ffi::OsStrExt;
    use std::path::Path;
    use std::ptr::{null, null_mut};

    use super::{error_of_state, status_of, Signature, NO_ERROR};

    #[repr(C)]
    pub struct Guid {
        data1: u32,
        data2: u16,
        data3: u16,
        data4: [u8; 8],
    }

    /// WINTRUST_ACTION_GENERIC_VERIFY_V2: Authenticode's policy.
    pub const GENERIC_VERIFY_V2: Guid = Guid {
        data1: 0x00AA_C56B,
        data2: 0xCD44,
        data3: 0x11D0,
        data4: [0x8C, 0xC2, 0x00, 0xC0, 0x4F, 0xC2, 0x95, 0xEE],
    };

    #[repr(C)]
    struct FileInfo {
        size: u32,
        path: *const u16,
        file: isize,
        known_subject: *const Guid,
    }

    /// WINTRUST_DATA as PowerShell declares it (without pSignatureSettings, so its size is the shorter one).
    #[repr(C)]
    struct Data {
        size: u32,
        policy_callback_data: *mut c_void,
        sip_client_data: *mut c_void,
        ui_choice: u32,
        revocation_checks: u32,
        union_choice: u32,
        file: *mut FileInfo,
        state_action: u32,
        state_data: isize,
        url_reference: *const u16,
        provider_flags: u32,
        ui_context: u32,
    }

    /// The first fields of CRYPT_PROVIDER_CERT.
    #[repr(C)]
    struct ProviderCert {
        size: u32,
        cert: *const c_void,
    }

    /// CRYPT_PROVIDER_SGNR.
    #[repr(C)]
    struct ProviderSigner {
        size: u32,
        verify_as_of: [u32; 2],
        cert_chain_count: u32,
        cert_chain: *mut ProviderCert,
        signer_type: u32,
        signer: *mut c_void,
        error: u32,
        counter_signer_count: u32,
        counter_signers: *mut ProviderSigner,
        chain_context: *mut c_void,
    }

    /// SIGNATURE_INFO of WTGetSignatureInfo.
    #[repr(C)]
    struct SignatureInfo {
        size: u32,
        state: i32,
        kind: i32,
        signature_info_availability: u32,
        info_availability: u32,
        display_name: *mut u16,
        display_name_chars: u32,
        publisher_name: *mut u16,
        publisher_name_chars: u32,
        more_info_url: *mut u16,
        more_info_url_chars: u32,
        hash: *mut u8,
        hash_bytes: u32,
        os_binary: i32,
    }

    #[link(name = "wintrust", kind = "raw-dylib")]
    extern "system" {
        fn WinVerifyTrust(hwnd: isize, action: *const Guid, data: *mut c_void) -> i32;
        fn WTHelperProvDataFromStateData(state: isize) -> *mut c_void;
        fn WTHelperGetProvSignerFromChain(
            provider: *mut c_void,
            signer: u32,
            counter_signer: i32,
            counter_signer_index: u32,
        ) -> *mut ProviderSigner;
        fn WTHelperGetProvCertFromChain(signer: *mut ProviderSigner, cert: u32) -> *mut ProviderCert;
        fn WTGetSignatureInfo(
            path: *const u16,
            file: isize,
            flags: u32,
            info: *mut SignatureInfo,
            cert: *mut *const c_void,
            state: *mut isize,
        ) -> i32;
    }

    #[link(name = "crypt32", kind = "raw-dylib")]
    extern "system" {
        fn CertGetNameStringW(
            cert: *const c_void,
            kind: u32,
            flags: u32,
            type_para: *const c_void,
            name: *mut u16,
            chars: u32,
        ) -> u32;
        fn CertFreeCertificateContext(cert: *const c_void) -> i32;
    }

    #[link(name = "kernel32", kind = "raw-dylib")]
    extern "system" {
        fn CreateFileW(
            path: *const u16,
            access: u32,
            share: u32,
            security: *const c_void,
            disposition: u32,
            flags: u32,
            template: isize,
        ) -> isize;
        fn CloseHandle(handle: isize) -> i32;
    }

    const WTD_UI_NONE: u32 = 2;
    const WTD_REVOKE_NONE: u32 = 0;
    const WTD_CHOICE_FILE: u32 = 1;
    const WTD_STATEACTION_VERIFY: u32 = 1;
    const WTD_STATEACTION_CLOSE: u32 = 2;
    /// WinVerifyTrust fetches nothing from the network (the tests' own setting, never the check's).
    pub const WTD_CACHE_ONLY_URL_RETRIEVAL: u32 = 0x1000;
    /// SIF_AUTHENTICODE_SIGNED | SIF_CATALOG_SIGNED | SIF_CHECK_OS_BINARY | SIF_BASE_VERIFICATION | SIF_CATALOG_FIRST
    const SIGNATURE_INFO_FLAGS: u32 = 0x0001 | 0x0002 | 0x0800 | 0x1000 | 0x2000;
    const CERT_NAME_RDN_TYPE: u32 = 2;
    const CERT_X500_NAME_STR: u32 = 3;
    const CERT_NAME_STR_REVERSE_FLAG: u32 = 0x0200_0000;
    const GENERIC_READ: u32 = 0x8000_0000;
    const FILE_SHARE_READ: u32 = 1;
    const OPEN_EXISTING: u32 = 3;
    const FILE_ATTRIBUTE_NORMAL: u32 = 0x80;
    const INVALID_HANDLE_VALUE: isize = -1;
    const ERROR_ACCESS_DENIED: i32 = 5;
    const ERROR_SHARING_VIOLATION: i32 = 32;

    /// The Signature object PowerShell made: WinVerifyTrust's answer, the signer's certificate (its subject) and
    /// whether a timestamper's certificate was there.
    struct Found {
        error: u32,
        signer: Option<String>,
        timestamped: bool,
    }

    fn wide(path: &Path) -> Vec<u16> {
        path.as_os_str().encode_wide().chain([0]).collect()
    }

    /// `X509Certificate.Subject`: the subject as CertGetNameString's RDN type gives it, in X.500 form, the last
    /// part first ("CN=..., O=..., C=US").
    fn subject(cert: *const c_void) -> String {
        let kind = CERT_X500_NAME_STR | CERT_NAME_STR_REVERSE_FLAG;
        let para = (&kind as *const u32).cast::<c_void>();
        // SAFETY: the certificate is a CERT_CONTEXT Windows gave; the first call asks for the size, the second
        // writes at most that many characters into a buffer of that size.
        unsafe {
            let chars = CertGetNameStringW(cert, CERT_NAME_RDN_TYPE, 0, para, null_mut(), 0);
            if chars <= 1 {
                return String::new();
            }
            let mut name = vec![0u16; chars as usize];
            let written = CertGetNameStringW(cert, CERT_NAME_RDN_TYPE, 0, para, name.as_mut_ptr(), chars);
            String::from_utf16_lossy(&name[..written.saturating_sub(1).min(chars) as usize])
        }
    }

    /// GetCertFromChain: the first certificate of a signer's chain (its own), or null.
    ///
    /// # Safety
    /// `signer` is a CRYPT_PROVIDER_SGNR of WinTrust's state data that is still open.
    unsafe fn first_cert(signer: *mut ProviderSigner) -> *const c_void {
        // SAFETY: as the caller promises; WinTrust gives null for a signer without certificates.
        unsafe {
            let cert = WTHelperGetProvCertFromChain(signer, 0);
            if cert.is_null() {
                null()
            } else {
                (*cert).cert
            }
        }
    }

    /// The first signer of WinTrust's state data, or null.
    ///
    /// # Safety
    /// `state` is WinTrust's state data that is still open (or 0).
    unsafe fn first_signer(state: isize) -> *mut ProviderSigner {
        // SAFETY: as the caller promises; WinTrust gives null for state data without a signer.
        unsafe {
            let provider = WTHelperProvDataFromStateData(state);
            if provider.is_null() {
                return null_mut();
            }
            WTHelperGetProvSignerFromChain(provider, 0, 0, 0)
        }
    }

    /// Whether the signer has a timestamper's certificate: one countersigner, with a certificate.
    ///
    /// # Safety
    /// `signer` is a CRYPT_PROVIDER_SGNR of WinTrust's state data that is still open.
    unsafe fn timestamped(signer: *mut ProviderSigner) -> bool {
        // SAFETY: as the caller promises; the countersigners are WinTrust's own, as many as it counts.
        unsafe { (*signer).counter_signer_count == 1 && !first_cert((*signer).counter_signers).is_null() }
    }

    /// WinTrust's state data closed (WTD_STATEACTION_CLOSE), as PowerShell's FreeWVTStateData and
    /// DestroyWintrustDataStruct do.
    fn close(state: isize, file: &mut FileInfo) {
        let mut data = Data {
            size: std::mem::size_of::<Data>() as u32,
            policy_callback_data: null_mut(),
            sip_client_data: null_mut(),
            ui_choice: WTD_UI_NONE,
            revocation_checks: WTD_REVOKE_NONE,
            union_choice: WTD_CHOICE_FILE,
            file,
            state_action: WTD_STATEACTION_CLOSE,
            state_data: state,
            url_reference: null(),
            provider_flags: 0,
            ui_context: 0,
        };
        // SAFETY: the data names the state WinTrust gave, which is closed once.
        unsafe { WinVerifyTrust(0, &GENERIC_VERIFY_V2, (&mut data as *mut Data).cast()) };
    }

    /// .NET's words for a file that could not be opened for reading.
    fn open_error(path: &Path, error: std::io::Error) -> String {
        let shown = path.display();
        match error.raw_os_error() {
            Some(ERROR_SHARING_VIOLATION) => {
                format!("The process cannot access the file '{shown}' because it is being used by another process.")
            }
            Some(ERROR_ACCESS_DENIED) => format!("Access to the path '{shown}' is denied."),
            _ => {
                let text = error.to_string();
                text.rsplit_once(" (os error ")
                    .map_or(text.clone(), |(t, _)| t.to_string())
            }
        }
    }

    /// Get-AuthenticodeSignature's reading of files, with what one PowerShell remembers between them: whether
    /// the catalog API works (CatalogApiAvailable, unknown until a file's catalog signature is not valid).
    pub struct Signatures {
        pub catalog: Option<bool>,
        /// WinVerifyTrust's dwProvFlags: 0, as PowerShell gives it.
        pub provider_flags: u32,
    }

    impl Default for Signatures {
        fn default() -> Signatures {
            Signatures::new()
        }
    }

    impl Signatures {
        pub fn new() -> Signatures {
            Signatures {
                catalog: None,
                provider_flags: 0,
            }
        }

        /// `Get-AuthenticodeSignature -LiteralPath <path>`: its Signature, or the words of its error (that
        /// stopped the check).
        pub fn read(&mut self, path: &Path) -> Result<Signature, String> {
            let shown = path.display();
            if path.is_dir() {
                return Err(
                    "Get-AuthenticodeSignature : The Get-AuthenticodeSignature cmdlet does not support directories. \
                     Supply a path to a file and retry."
                        .into(),
                );
            }
            if !path.is_file() {
                return Err(format!("Get-AuthenticodeSignature : File {shown} was not found."));
            }
            let found = self.get(path).map_err(|e| format!("Get-AuthenticodeSignature : {e}"))?;
            Ok(match found {
                Some(found) => Signature {
                    status: status_of(found.error).into(),
                    timestamped: found.timestamped,
                    signer: found.signer.unwrap_or_default(),
                },
                // nothing written: $s is $null
                None => Signature {
                    status: String::new(),
                    timestamped: false,
                    signer: String::new(),
                },
            })
        }

        /// SignatureHelper.GetSignature: a catalog's signature first, the file's own when that is not valid.
        fn get(&mut self, path: &Path) -> Result<Option<Found>, String> {
            let in_catalog = self.catalog_signature(path)?;
            if in_catalog.as_ref().is_some_and(|f| f.error == NO_ERROR) {
                return Ok(in_catalog);
            }
            Ok(self.own_signature(path))
        }

        /// GetSignatureFromCatalog: WTGetSignatureInfo, catalogs first. None when the catalog API is known not to
        /// work, or did not answer.
        fn catalog_signature(&mut self, path: &Path) -> Result<Option<Found>, String> {
            if self.catalog == Some(false) {
                return Ok(None);
            }
            if !path.is_file() {
                // SecuritySupport.CheckIfFileExists: a FileNotFoundException whose message is the path
                return Err(path.display().to_string());
            }
            let name = wide(path);
            // File.OpenRead: read, others may read too
            // SAFETY: a NUL-terminated path; the handle is closed below.
            let handle = unsafe {
                CreateFileW(
                    name.as_ptr(),
                    GENERIC_READ,
                    FILE_SHARE_READ,
                    null(),
                    OPEN_EXISTING,
                    FILE_ATTRIBUTE_NORMAL,
                    0,
                )
            };
            if handle == INVALID_HANDLE_VALUE {
                return Err(open_error(path, std::io::Error::last_os_error()));
            }
            let mut info = SignatureInfo {
                size: std::mem::size_of::<SignatureInfo>() as u32,
                state: 0,
                kind: 0,
                signature_info_availability: 0,
                info_availability: 0,
                display_name: null_mut(),
                display_name_chars: 0,
                publisher_name: null_mut(),
                publisher_name_chars: 0,
                more_info_url: null_mut(),
                more_info_url_chars: 0,
                hash: null_mut(),
                hash_bytes: 0,
                os_binary: 0,
            };
            let mut cert: *const c_void = null();
            let mut state: isize = 0;
            // SAFETY: the path and the open handle are the same file; the info has its size set; the certificate
            // and the state data written are freed below, once.
            let answer = unsafe {
                WTGetSignatureInfo(
                    name.as_ptr(),
                    handle,
                    SIGNATURE_INFO_FLAGS,
                    &mut info,
                    &mut cert,
                    &mut state,
                )
            };
            let mut found = None;
            if answer >= 0 {
                let error = error_of_state(info.state);
                found = Some(if cert.is_null() {
                    Found {
                        error,
                        signer: None,
                        timestamped: false,
                    }
                } else {
                    // SAFETY: the state data is still open.
                    let signer = unsafe { first_signer(state) };
                    Found {
                        error,
                        signer: Some(subject(cert)),
                        // SAFETY: the signer is of the state data, still open.
                        timestamped: !signer.is_null() && unsafe { timestamped(signer) },
                    }
                });
            } else {
                self.catalog = Some(false);
            }
            let mut file = FileInfo {
                size: std::mem::size_of::<FileInfo>() as u32,
                path: name.as_ptr(),
                file: 0,
                known_subject: null(),
            };
            if state != 0 {
                close(state, &mut file);
            }
            // SAFETY: the certificate WTGetSignatureInfo gave is freed once; the handle is closed once.
            unsafe {
                if !cert.is_null() {
                    CertFreeCertificateContext(cert);
                }
                CloseHandle(handle);
            }
            if answer >= 0 && self.catalog.is_none() && found.as_ref().is_some_and(|f| f.error != NO_ERROR) {
                // whether the catalog API works at all, by Windows PowerShell's own module (catalog signed): not
                // when even that is not valid
                let product = product_file();
                if path.as_os_str().to_string_lossy().to_lowercase() == product.to_string_lossy().to_lowercase() {
                    self.catalog = Some(false);
                } else {
                    let product_signature = self.catalog_signature(&product)?;
                    self.catalog = Some(product_signature.is_some_and(|f| f.error == NO_ERROR));
                }
            }
            Ok(found)
        }

        /// GetSignatureFromWinVerifyTrust: Authenticode's policy on the file itself, no revocation check.
        fn own_signature(&self, path: &Path) -> Option<Found> {
            let name = wide(path);
            let mut file = FileInfo {
                size: std::mem::size_of::<FileInfo>() as u32,
                path: name.as_ptr(),
                file: 0,
                known_subject: null(),
            };
            let mut data = Data {
                size: std::mem::size_of::<Data>() as u32,
                policy_callback_data: null_mut(),
                sip_client_data: null_mut(),
                ui_choice: WTD_UI_NONE,
                revocation_checks: WTD_REVOKE_NONE,
                union_choice: WTD_CHOICE_FILE,
                file: &mut file,
                state_action: WTD_STATEACTION_VERIFY,
                state_data: 0,
                url_reference: null(),
                provider_flags: self.provider_flags,
                ui_context: 0,
            };
            // SAFETY: the data and the file info live through the call; the state data it opens is closed below.
            let error = unsafe { WinVerifyTrust(0, &GENERIC_VERIFY_V2, (&mut data as *mut Data).cast()) } as u32;
            let state = data.state_data;
            // GetSignatureFromWintrustData: the signer's certificate, and a timestamper's when one countersigns
            // SAFETY: the state data is still open; what is read of it is WinTrust's own.
            let signed = unsafe {
                let signer = first_signer(state);
                let cert = if signer.is_null() { null() } else { first_cert(signer) };
                if cert.is_null() {
                    None
                } else {
                    Some((subject(cert), timestamped(signer)))
                }
            };
            if state != 0 {
                close(state, &mut file);
            }
            match signed {
                Some((subject, timestamped)) => Some(Found {
                    error,
                    signer: Some(subject),
                    timestamped,
                }),
                None if error != NO_ERROR => Some(Found {
                    error,
                    signer: None,
                    timestamped: false,
                }),
                None => None,
            }
        }
    }

    /// `$PSHOME\Modules\PSDiagnostics\PSDiagnostics.psm1`: a file of Windows PowerShell that is catalog signed.
    fn product_file() -> std::path::PathBuf {
        let root = std::env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into());
        Path::new(&root).join(r"System32\WindowsPowerShell\v1.0\Modules\PSDiagnostics\PSDiagnostics.psm1")
    }
}

/// Signs `files` (signtool, run by `run`), then checks them (`check`: [`signatures_check`] for real).
pub fn sign(
    files: &[PathBuf],
    thumbprint: &str,
    timestamp: &str,
    signtool: Option<&Path>,
    description: &str,
    run: Runner,
    check: Checker,
) -> Result<Result<(), SigningError>, String> {
    let Some(tool) = signtool.map(Path::to_path_buf).or_else(find_signtool) else {
        return Ok(Err(SigningError(
            "no signtool.exe: install the Windows SDK's signing tools, or give --signtool".into(),
        )));
    };
    let commands = match sign_commands(&tool, thumbprint, timestamp, description, files) {
        Ok(commands) => commands,
        Err(e) => return Ok(Err(e)),
    };
    for command in commands {
        let done = run(&command, 3600)?;
        if !done.ok() {
            let said = format!("{}{}", run::text(&done.stdout), run::text(&done.stderr));
            let said = py::strip(&py::universal_newlines(&said)).to_string();
            let chars: Vec<char> = said.chars().collect();
            let tail: String = chars[chars.len().saturating_sub(600)..].iter().collect();
            return Ok(Err(SigningError(format!(
                "signtool stopped with {}: {tail}",
                done.returncode()
            ))));
        }
    }
    let problems = check(files)?;
    if !problems.is_empty() {
        let text: Vec<String> = problems
            .iter()
            .map(|(p, why)| format!("{}: {why}", name_of(p)))
            .collect();
        return Ok(Err(SigningError(text.join("; "))));
    }
    Ok(Ok(()))
}

const COMMANDS: &[(&str, &str)] = &[("sign", ""), ("check", "")];

pub fn main(argv: &[String], out: &mut dyn Write, err: &mut dyn Write) -> i32 {
    main_with(argv, out, err, &mut real_run)
}

/// The command line, with signtool run by `run` and the signatures read for real.
pub fn main_with(argv: &[String], out: &mut dyn Write, err: &mut dyn Write, run: Runner) -> i32 {
    main_hooks(argv, out, err, run, &mut signatures_check)
}

/// The command line, with signtool run by `run` and the files checked by `check`.
pub fn main_hooks(argv: &[String], out: &mut dyn Write, err: &mut dyn Write, run: Runner, check: Checker) -> i32 {
    let prog = "thoron-release authenticode";
    let parser = Parser::with_commands(prog, DOC, "action", COMMANDS, |action: &str| {
        let mut opts = if action == "sign" {
            vec![
                Opt::value("--thumbprint").required(),
                Opt::value("--timestamp").required(),
                Opt::value("--signtool"),
                Opt::value("--description"),
            ]
        } else {
            Vec::new()
        };
        opts.push(Opt::positional("paths").nargs(Nargs::OneOrMore));
        opts
    });
    let a = match parser.parse(argv) {
        Ok(a) => a,
        Err(stop) => return stop.write(out, err),
    };
    let action = a.get("action").unwrap_or_default().to_string();
    let paths: Vec<PathBuf> = a.list("paths").iter().map(PathBuf::from).collect();
    let refused = |err: &mut dyn Write, e: SigningError| {
        let _ = writeln!(err, "authenticode: {}", e.0);
        1
    };
    // an error Python did not catch: its traceback's last line
    let uncaught = |err: &mut dyn Write, text: String| {
        let _ = writeln!(err, "{}", run::exception_line(&text));
        1
    };
    let files = match files_of(&paths) {
        Ok(files) if files.is_empty() => return refused(err, SigningError("no .exe or .dll to sign".into())),
        Ok(files) => files,
        Err(e) => return refused(err, e),
    };
    if action == "sign" {
        let signtool = a.get("--signtool").map(PathBuf::from);
        let description = a.get("--description").unwrap_or("Thoron");
        return match sign(
            &files,
            a.get("--thumbprint").unwrap_or_default(),
            a.get("--timestamp").unwrap_or_default(),
            signtool.as_deref(),
            description,
            run,
            check,
        ) {
            Ok(Ok(())) => {
                let _ = writeln!(
                    out,
                    "authenticode: {} file(s) signed, timestamped and checked",
                    files.len()
                );
                0
            }
            Ok(Err(e)) => refused(err, e),
            Err(text) => uncaught(err, text),
        };
    }
    let problems = match check(&files) {
        Ok(problems) => problems,
        Err(text) => return uncaught(err, text),
    };
    for (path, why) in &problems {
        let _ = writeln!(out, "NOT SIGNED  {}: {why}", py::path_str(path));
    }
    let _ = writeln!(
        out,
        "authenticode: {} of {} file(s) signed and timestamped",
        files.len() - problems.len(),
        files.len()
    );
    if problems.is_empty() {
        0
    } else {
        1
    }
}
