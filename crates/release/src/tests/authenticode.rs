// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! Authenticode signing of the Windows programs (ROADMAP S.8): the command lines, the reading of the check with
//! stand-ins for signtool and for the signatures, and (on Windows) the signatures read for real: of a program
//! nobody signed, of copies signed here with a certificate made in memory (never a real key), and of a file of
//! Windows itself. The real signing is checked in Windows Sandbox.

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use super::support::{put, Temp};
use crate::authenticode::{self as ac, Signature};
use crate::run::Done;

const THUMB: &str = "0123456789abcdef0123456789abcdef01234567";
const TS: &str = "http://timestamp.example.com/rfc3161";

fn done(code: i32, stdout: &str, stderr: &str) -> Done {
    Done {
        code: Some(code),
        stdout: stdout.as_bytes().to_vec(),
        stderr: stderr.as_bytes().to_vec(),
    }
}

fn sig(status: &str, timestamped: bool, signer: &str) -> Signature {
    Signature {
        status: status.into(),
        timestamped,
        signer: signer.into(),
    }
}

/// The paths a stand-in was asked for.
type Asked = Rc<RefCell<Vec<PathBuf>>>;

/// A stand-in for Get-AuthenticodeSignature: the signature of each file it knows (by the path as given), and for
/// any other the error that stops the check; the paths it was asked for.
fn reader(known: Vec<(&str, Signature)>) -> (impl FnMut(&Path) -> Result<Signature, String> + '_, Asked) {
    let asked: Asked = Rc::new(RefCell::new(Vec::new()));
    let seen = asked.clone();
    let read = move |path: &Path| {
        seen.borrow_mut().push(path.to_path_buf());
        known
            .iter()
            .find(|(p, _)| Path::new(p) == path)
            .map(|(_, s)| s.clone())
            .ok_or_else(|| format!("Get-AuthenticodeSignature : File {} was not found.", path.display()))
    };
    (read, asked)
}

fn files_dir() -> Temp {
    let dir = Temp::new("ac");
    for name in [
        "thoron.exe",
        "1.0/chrome.dll",
        "1.0/Locales/en-US.pak",
        "1.0/notification_helper.exe",
    ] {
        put(&dir.join(name), b"MZ");
    }
    dir
}

#[test]
fn test_a_folder_gives_its_programs_and_libraries() {
    let dir = files_dir();
    let mut names: Vec<String> = ac::files_of(std::slice::from_ref(&dir.0))
        .unwrap()
        .iter()
        .map(|p| crate::elf_check::relative(p, dir.path()))
        .collect();
    names.sort();
    assert_eq!(
        names,
        vec!["1.0/chrome.dll", "1.0/notification_helper.exe", "thoron.exe"]
    );
}

#[test]
fn test_what_is_not_a_program_or_not_there_is_refused() {
    let dir = files_dir();
    assert!(ac::files_of(&[dir.join("1.0").join("Locales").join("en-US.pak")]).is_err());
    assert!(ac::files_of(&[dir.join("missing.exe")]).is_err());
}

#[test]
fn test_sha256_digests_a_timestamp_and_the_store_certificate() {
    let commands = ac::sign_commands(
        Path::new("signtool.exe"),
        THUMB,
        TS,
        "Thoron",
        &[PathBuf::from("a.exe")],
    )
    .unwrap();
    let want: Vec<String> = [
        "signtool.exe",
        "sign",
        "/sha1",
        &THUMB.to_uppercase(),
        "/fd",
        "sha256",
        "/tr",
        TS,
        "/td",
        "sha256",
        "/d",
        "Thoron",
        "a.exe",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    assert_eq!(commands, vec![want]);
    // never a key file or a password on the command line
    for flag in ["/f", "/p", "/csp", "/kc"] {
        assert!(!commands[0].iter().any(|a| a == flag));
    }
}

#[test]
fn test_many_files_go_in_batches() {
    let files: Vec<PathBuf> = (0..ac::BATCH + 3).map(|n| PathBuf::from(format!("{n}.dll"))).collect();
    let commands = ac::sign_commands(Path::new("signtool.exe"), THUMB, TS, "Thoron", &files).unwrap();
    assert_eq!(
        commands.iter().map(|c| c.len() - 12).collect::<Vec<_>>(),
        vec![ac::BATCH, 3]
    );
}

#[test]
fn test_a_bad_thumbprint_or_timestamp_is_refused() {
    let one = [PathBuf::from("a.exe")];
    assert!(ac::sign_commands(Path::new("signtool.exe"), "not-a-thumbprint", TS, "Thoron", &one).is_err());
    assert!(ac::sign_commands(
        Path::new("signtool.exe"),
        THUMB,
        "timestamp.example.com",
        "Thoron",
        &one
    )
    .is_err());
}

#[test]
fn test_the_newest_sdk_signtool_is_found() {
    let root = Temp::new("sdk");
    for version in ["10.0.22621.0", "10.0.28000.0", "10.0.9200.0"] {
        put(&root.join(version).join("x64").join("signtool.exe"), b"MZ");
    }
    assert_eq!(
        ac::find_signtool_in(root.path()),
        Some(root.join("10.0.28000.0").join("x64").join("signtool.exe"))
    );
}

#[test]
fn test_the_status_words_are_powershells() {
    assert_eq!(ac::status_of(0), "Valid");
    assert_eq!(ac::status_of(0x800B_0100), "NotSigned");
    assert_eq!(ac::status_of(0x8009_6010), "HashMismatch");
    assert_eq!(ac::status_of(0x8009_200D), "HashMismatch");
    assert_eq!(ac::status_of(0x800B_0111), "NotTrusted");
    assert_eq!(ac::status_of(0x800B_0001), "NotSupportedFileFormat");
    assert_eq!(ac::status_of(0x8009_0008), "Incompatible");
    // an untrusted root, an expired certificate, anything else
    assert_eq!(ac::status_of(0x800B_0109), "UnknownError");
    assert_eq!(ac::status_of(0x800B_0101), "UnknownError");
    // what a catalog's signature state stands for
    let states: Vec<&str> = (0..=8).map(|s| ac::status_of(ac::error_of_state(s))).collect();
    assert_eq!(
        states,
        [
            "NotSigned",
            "NotSigned",
            "NotSigned",
            "HashMismatch",
            "HashMismatch",
            "Valid",
            "Valid",
            "NotTrusted",
            "NotSigned"
        ]
    );
}

// Windows paths, as the check reports them: Authenticode is checked on Windows only
#[cfg(windows)]
#[test]
fn test_every_file_must_be_trusted_and_timestamped() {
    let files: Vec<PathBuf> = [
        r"C:\r\good.exe",
        r"C:\r\untrusted.dll",
        r"C:\r\nostamp.dll",
        r"C:\r\missing.exe",
    ]
    .iter()
    .map(PathBuf::from)
    .collect();
    let (mut read, _) = reader(vec![
        (r"C:\r\good.exe", sig("Valid", true, "CN=Thoron")),
        (r"C:\r\untrusted.dll", sig("UnknownError", true, "CN=x")),
        (r"C:\r\nostamp.dll", sig("Valid", false, "CN=Thoron")),
    ]);
    let problems = ac::check_with(&files, &mut read);
    let mut names: Vec<String> = problems
        .iter()
        .map(|(p, _)| p.file_name().unwrap().to_string_lossy().into_owned())
        .collect();
    names.sort();
    assert_eq!(names, vec!["missing.exe", "nostamp.dll", "untrusted.dll"]);
    let why = |f: &PathBuf| problems.iter().find(|(p, _)| p == f).map(|(_, w)| w.clone()).unwrap();
    assert!(why(&files[1]).contains("UnknownError"));
    assert_eq!(why(&files[2]), "signed by CN=Thoron but without a timestamp");
    assert_eq!(
        why(&files[3]),
        r"its signature could not be read (Get-AuthenticodeSignature : File C:\r\missing.exe was not found.)"
    );
}

#[cfg(windows)]
#[test]
fn test_paths_are_compared_as_windows_does() {
    // one file in two spellings: the later reading is the one for both, as Python's dict by normcase kept it
    let files = [PathBuf::from(r"C:\r\good.exe"), PathBuf::from("c:/R/Good.EXE")];
    let (mut read, _) = reader(vec![
        (r"C:\r\good.exe", sig("NotSigned", false, "")),
        ("c:/R/Good.EXE", sig("Valid", true, "CN=T")),
    ]);
    assert_eq!(ac::check_with(&files, &mut read), vec![]);
}

#[test]
fn test_the_check_stops_at_the_first_file_it_cannot_read() {
    let files: Vec<PathBuf> = ["a.exe", "gone.exe", "b.exe"].iter().map(PathBuf::from).collect();
    let (mut read, asked) = reader(vec![
        ("a.exe", sig("Valid", true, "CN=T")),
        ("b.exe", sig("Valid", true, "CN=T")),
    ]);
    let problems = ac::check_with(&files, &mut read);
    assert_eq!(*asked.borrow(), files[..2]);
    let said = "its signature could not be read (Get-AuthenticodeSignature : File gone.exe was not found.)";
    assert_eq!(
        problems,
        vec![
            (files[1].clone(), said.to_string()),
            (files[2].clone(), said.to_string())
        ]
    );
    // what stopped it is cut to 200 characters, the white space around it gone
    let long = format!("  {}\n", "x".repeat(300));
    let problems = ac::check_with(&files[..1], &mut |_: &Path| Err(long.clone()));
    assert_eq!(
        problems[0].1,
        format!("its signature could not be read ({})", "x".repeat(200))
    );
    // a file without a signature and one Get-AuthenticodeSignature gave nothing for
    let (mut read, _) = reader(vec![
        ("a.exe", sig("NotSigned", false, "")),
        ("b.exe", sig("", false, "")),
    ]);
    let problems = ac::check_with(&[files[0].clone(), files[2].clone()], &mut read);
    let words: Vec<&str> = problems.iter().map(|(_, w)| w.as_str()).collect();
    assert_eq!(
        words,
        [
            "not signed as Windows trusts it (NotSigned)",
            "not signed as Windows trusts it ()"
        ]
    );
    assert_eq!(ac::signatures_check(&[]), Ok(Vec::new()));
}

#[cfg(not(windows))]
#[test]
fn test_elsewhere_the_check_ends_as_without_powershell() {
    assert_eq!(
        ac::signatures_check(&[PathBuf::from("a.exe")]),
        Err("[Errno 2] No such file or directory: 'powershell'".to_string())
    );
}

#[test]
fn test_signing_then_checking() {
    let mut calls: Vec<String> = Vec::new();
    let mut checked: Vec<Vec<PathBuf>> = Vec::new();
    let mut run = |command: &[String], _: u64| {
        calls.push(command[0].clone());
        Ok(done(0, "", ""))
    };
    let mut check = |files: &[PathBuf]| {
        checked.push(files.to_vec());
        let (mut read, _) = reader(vec![("a.exe", sig("Valid", true, "CN=Thoron"))]);
        Ok(ac::check_with(files, &mut read))
    };
    let signed = ac::sign(
        &[PathBuf::from("a.exe")],
        THUMB,
        TS,
        Some(Path::new("signtool.exe")),
        "Thoron",
        &mut run,
        &mut check,
    );
    assert_eq!(signed, Ok(Ok(())));
    assert_eq!(calls, vec!["signtool.exe"]);
    assert_eq!(checked, vec![vec![PathBuf::from("a.exe")]]);
}

#[test]
fn test_a_signtool_failure_or_a_bad_result_stops_it() {
    let one = [PathBuf::from("a.exe")];
    let mut never = |_: &[PathBuf]| -> Result<Vec<(PathBuf, String)>, String> { panic!("not checked") };
    let mut failing = |_: &[String], _: u64| Ok(done(1, "", "SignTool Error: No certificates were found"));
    assert_eq!(
        ac::sign(
            &one,
            THUMB,
            TS,
            Some(Path::new("signtool.exe")),
            "Thoron",
            &mut failing,
            &mut never
        ),
        Ok(Err(ac::SigningError(
            "signtool stopped with 1: SignTool Error: No certificates were found".into()
        )))
    );
    let mut run = |_: &[String], _: u64| Ok(done(0, "", ""));
    let mut check = |files: &[PathBuf]| {
        let (mut read, _) = reader(vec![("a.exe", sig("NotSigned", false, ""))]);
        Ok(ac::check_with(files, &mut read))
    };
    assert_eq!(
        ac::sign(
            &one,
            THUMB,
            TS,
            Some(Path::new("signtool.exe")),
            "Thoron",
            &mut run,
            &mut check
        ),
        Ok(Err(ac::SigningError(
            "a.exe: not signed as Windows trusts it (NotSigned)".into()
        )))
    );
}

#[test]
fn test_the_check_command_names_each_file_that_is_not_signed() {
    let dir = files_dir();
    let (exe, dll) = (dir.join("thoron.exe"), dir.join("1.0").join("chrome.dll"));
    let argv: Vec<String> = [
        "check".to_string(),
        crate::py::path_str(&exe),
        crate::py::path_str(&dll),
    ]
    .to_vec();
    let mut run = |_: &[String], _: u64| -> Result<Done, String> { panic!("nothing is run") };
    let exe_shown = crate::py::path_str(&exe);
    let mut check = |files: &[PathBuf]| {
        let (mut read, _) = reader(vec![(exe_shown.as_str(), sig("Valid", true, "CN=Thoron"))]);
        Ok(ac::check_with(files, &mut read))
    };
    let (mut out, mut err) = (Vec::new(), Vec::new());
    assert_eq!(ac::main_hooks(&argv, &mut out, &mut err, &mut run, &mut check), 1);
    assert_eq!(
        String::from_utf8(out).unwrap(),
        format!(
            "NOT SIGNED  {}: its signature could not be read (Get-AuthenticodeSignature : File {} was not found.)\n\
             authenticode: 1 of 2 file(s) signed and timestamped\n",
            crate::py::path_str(&dll),
            dll.display()
        )
    );
    assert!(err.is_empty());
}

#[test]
fn test_a_signtool_that_cannot_start_ends_as_python_did() {
    // sign() did not catch the OSError of subprocess.run: Python's traceback ended with its class and text
    let dir = files_dir();
    let mut gone = |_: &[String], _: u64| Err("[WinError 2] The system cannot find the file specified".to_string());
    let argv: Vec<String> = [
        "sign",
        "--thumbprint",
        THUMB,
        "--timestamp",
        TS,
        "--signtool",
        "nothere.exe",
        &dir.join("thoron.exe").to_string_lossy(),
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    let (mut out, mut err) = (Vec::new(), Vec::new());
    assert_eq!(ac::main_with(&argv, &mut out, &mut err, &mut gone), 1);
    assert_eq!(
        String::from_utf8(err).unwrap(),
        "FileNotFoundError: [WinError 2] The system cannot find the file specified\n"
    );
    assert!(out.is_empty());
}

#[test]
fn test_the_class_of_an_uncaught_error() {
    use crate::run::exception_line;
    assert_eq!(
        exception_line("[WinError 5] Access is denied"),
        "PermissionError: [WinError 5] Access is denied"
    );
    assert_eq!(
        exception_line("[Errno 2] No such file or directory: 'x'"),
        "FileNotFoundError: [Errno 2] No such file or directory: 'x'"
    );
    assert_eq!(
        exception_line("Command '['a']' timed out after 3600 seconds"),
        "subprocess.TimeoutExpired: Command '['a']' timed out after 3600 seconds"
    );
    assert_eq!(
        exception_line("[WinError 193] %1 is not a valid Win32 application"),
        "OSError: [WinError 193] %1 is not a valid Win32 application"
    );
}

/// The DACL of a file or folder in SDDL ("D:P(A;OICI;FA;;;OW)..."), as Get-Acl's Sddl gave it from "D:" on (its
/// entries sorted).
#[cfg(windows)]
fn dacl_of(path: &Path) -> String {
    use std::ffi::c_void;
    use std::os::windows::ffi::OsStrExt;

    #[link(name = "advapi32", kind = "raw-dylib")]
    extern "system" {
        fn GetNamedSecurityInfoW(
            name: *const u16,
            kind: u32,
            info: u32,
            owner: *mut *mut c_void,
            group: *mut *mut c_void,
            dacl: *mut *mut c_void,
            sacl: *mut *mut c_void,
            descriptor: *mut *mut c_void,
        ) -> u32;
        fn ConvertSecurityDescriptorToStringSecurityDescriptorW(
            descriptor: *const c_void,
            revision: u32,
            info: u32,
            text: *mut *mut u16,
            length: *mut u32,
        ) -> i32;
    }
    #[link(name = "kernel32", kind = "raw-dylib")]
    extern "system" {
        fn LocalFree(memory: *mut c_void) -> *mut c_void;
    }
    const SE_FILE_OBJECT: u32 = 1;
    const DACL_SECURITY_INFORMATION: u32 = 4;
    let name: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
    let mut descriptor: *mut c_void = std::ptr::null_mut();
    let mut text: *mut u16 = std::ptr::null_mut();
    let mut length = 0u32;
    // SAFETY: a NUL-terminated name; the descriptor and the text Windows allocates are freed once with LocalFree;
    // the text is read for the length Windows gives.
    let sddl = unsafe {
        let null = std::ptr::null_mut();
        assert_eq!(
            GetNamedSecurityInfoW(
                name.as_ptr(),
                SE_FILE_OBJECT,
                DACL_SECURITY_INFORMATION,
                null,
                null,
                null,
                null,
                &mut descriptor
            ),
            0
        );
        let made = ConvertSecurityDescriptorToStringSecurityDescriptorW(
            descriptor,
            1,
            DACL_SECURITY_INFORMATION,
            &mut text,
            &mut length,
        );
        assert_ne!(made, 0);
        let sddl = String::from_utf16_lossy(std::slice::from_raw_parts(text, length as usize));
        LocalFree(text.cast());
        LocalFree(descriptor);
        sddl
    };
    let sddl = sddl.trim_end_matches('\0');
    sorted_dacl(&sddl[sddl.find("D:").unwrap()..])
}

/// A DACL in SDDL with its entries sorted: Windows keeps them in the order they were written, Get-Acl's .NET form
/// in an order of its own; the same entries are the same DACL.
#[cfg(windows)]
fn sorted_dacl(sddl: &str) -> String {
    let start = sddl.find('(').unwrap_or(sddl.len());
    let mut entries: Vec<String> = sddl[start..].split_inclusive(')').map(String::from).collect();
    entries.sort();
    format!("{}{}", &sddl[..start], entries.concat())
}

#[cfg(windows)]
#[test]
fn test_a_delta_scratch_folder_is_owner_only() {
    let base = Temp::new("ac-private");
    let made = crate::delta::mkdtemp("delta-", Some(base.path())).unwrap();
    assert!(made.file_name().unwrap().to_string_lossy().starts_with("delta-"));
    assert_eq!(
        dacl_of(&made),
        sorted_dacl("D:P(A;OICI;FA;;;OW)(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)")
    );
}

/// The signatures read for real, with Windows' own functions: never with a real key, and nothing fetched from the
/// network (WinVerifyTrust uses only what it has; the catalogs looked in are this PC's).
#[cfg(windows)]
mod real {
    use std::ffi::c_void;
    use std::os::windows::ffi::OsStrExt;
    use std::path::Path;
    use std::ptr::{null, null_mut};

    use super::super::support::Temp;
    use super::sig;
    use crate::authenticode::wintrust::{Signatures, WTD_CACHE_ONLY_URL_RETRIEVAL};

    #[repr(C)]
    struct Blob {
        size: u32,
        data: *const u8,
    }

    #[repr(C)]
    struct Algorithm {
        oid: *const u8,
        parameters: Blob,
    }

    #[repr(C)]
    struct KeyContext {
        size: u32,
        key: usize,
        key_spec: u32,
    }

    #[repr(C)]
    struct SignerFileInfo {
        size: u32,
        name: *const u16,
        file: isize,
    }

    #[repr(C)]
    struct SignerSubjectInfo {
        size: u32,
        index: *mut u32,
        choice: u32,
        file: *const SignerFileInfo,
    }

    #[repr(C)]
    struct SignerCertStoreInfo {
        size: u32,
        cert: *const c_void,
        policy: u32,
        store: *mut c_void,
    }

    #[repr(C)]
    struct SignerCert {
        size: u32,
        choice: u32,
        store_info: *const SignerCertStoreInfo,
        hwnd: isize,
    }

    #[repr(C)]
    struct SignerSignatureInfo {
        size: u32,
        hash_algorithm: u32,
        attribute_choice: u32,
        authcode: *const c_void,
        authenticated: *const c_void,
        unauthenticated: *const c_void,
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
        fn NCryptSetProperty(object: usize, property: *const u16, value: *const u8, size: u32, flags: u32) -> i32;
        fn NCryptFinalizeKey(key: usize, flags: u32) -> i32;
        fn NCryptFreeObject(object: usize) -> i32;
    }

    #[link(name = "crypt32", kind = "raw-dylib")]
    extern "system" {
        fn CertOpenStore(
            provider: usize,
            encoding: u32,
            crypt_provider: usize,
            flags: u32,
            para: *const c_void,
        ) -> *mut c_void;
        fn CertAddCertificateContextToStore(
            store: *mut c_void,
            cert: *const c_void,
            disposition: u32,
            added: *mut *const c_void,
        ) -> i32;
        fn CertCloseStore(store: *mut c_void, flags: u32) -> i32;
        fn CertStrToNameW(
            encoding: u32,
            x500: *const u16,
            kind: u32,
            reserved: *const c_void,
            encoded: *mut u8,
            size: *mut u32,
            error: *mut *const u16,
        ) -> i32;
        fn CertCreateSelfSignCertificate(
            key: usize,
            subject: *const Blob,
            flags: u32,
            key_provider: *const c_void,
            algorithm: *const Algorithm,
            start: *const c_void,
            end: *const c_void,
            extensions: *const c_void,
        ) -> *const c_void;
        fn CertSetCertificateContextProperty(
            cert: *const c_void,
            property: u32,
            flags: u32,
            data: *const c_void,
        ) -> i32;
        fn CertFreeCertificateContext(cert: *const c_void) -> i32;
    }

    #[link(name = "mssign32", kind = "raw-dylib")]
    extern "system" {
        fn SignerSignEx(
            flags: u32,
            subject: *const SignerSubjectInfo,
            cert: *const SignerCert,
            signature: *const SignerSignatureInfo,
            provider: *const c_void,
            timestamp_url: *const u16,
            request: *const c_void,
            sip_data: *const c_void,
            context: *mut *mut c_void,
        ) -> i32;
        fn SignerFreeSignerContext(context: *mut c_void) -> i32;
    }

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain([0]).collect()
    }

    /// The certificate's subject as it is written in it: the most general part first, as issuers write theirs.
    const NAME: &str = "O=Example, CN=Thoron test signer";
    /// The subject as X509Certificate.Subject shows it: the last part first.
    const SUBJECT: &str = "CN=Thoron test signer, O=Example";

    /// A certificate made in memory for the test, signed by a key that exists only in this process (never
    /// stored): its context, with the key attached.
    fn certificate() -> *const c_void {
        // SAFETY: NUL-terminated strings and blobs alive for each call; every handle made is handed over to the
        // certificate context (the key, through CERT_KEY_CONTEXT_PROP_ID) or freed once (the provider).
        unsafe {
            let mut provider = 0usize;
            let name = wide("Microsoft Software Key Storage Provider");
            assert_eq!(NCryptOpenStorageProvider(&mut provider, name.as_ptr(), 0), 0);
            let mut key = 0usize;
            let rsa = wide("RSA");
            assert_eq!(
                NCryptCreatePersistedKey(provider, &mut key, rsa.as_ptr(), null(), 0, 0),
                0
            );
            let bits = 2048u32.to_le_bytes();
            let length = wide("Length");
            assert_eq!(NCryptSetProperty(key, length.as_ptr(), bits.as_ptr(), 4, 0), 0);
            assert_eq!(NCryptFinalizeKey(key, 0), 0);
            NCryptFreeObject(provider);

            let x500 = wide(NAME);
            let mut size = 0u32;
            assert_ne!(
                CertStrToNameW(1, x500.as_ptr(), 3, null(), null_mut(), &mut size, null_mut()),
                0
            );
            let mut encoded = vec![0u8; size as usize];
            assert_ne!(
                CertStrToNameW(1, x500.as_ptr(), 3, null(), encoded.as_mut_ptr(), &mut size, null_mut()),
                0
            );
            let subject = Blob {
                size,
                data: encoded.as_ptr(),
            };
            let algorithm = Algorithm {
                oid: c"1.2.840.113549.1.1.11".as_ptr().cast(),
                parameters: Blob { size: 0, data: null() },
            };
            // CERT_CREATE_SELFSIGN_NO_KEY_INFO: a key without a name has no key information to keep (asked for
            // it, the call never came back)
            let cert = CertCreateSelfSignCertificate(key, &subject, 2, null(), &algorithm, null(), null(), null());
            assert!(!cert.is_null());
            // the key goes with the certificate (CERT_NCRYPT_KEY_SPEC), so signing finds it
            let context = KeyContext {
                size: std::mem::size_of::<KeyContext>() as u32,
                key,
                key_spec: 0xFFFF_FFFF,
            };
            assert_ne!(
                CertSetCertificateContextProperty(cert, 5, 0, (&context as *const KeyContext).cast()),
                0
            );
            cert
        }
    }

    /// `path` signed in place with the certificate, SHA-256, without a timestamp: the certificate taken from a store
    /// in memory that holds only it (SIGNER_CERT_POLICY_STORE), so no chain is built and nothing is fetched.
    fn sign(path: &Path, cert: *const c_void) {
        // SAFETY: a store in memory (CERT_STORE_PROV_MEMORY), closed below; the certificate is copied into it.
        let store = unsafe {
            let store = CertOpenStore(2, 0, 0, 0, null());
            assert!(!store.is_null());
            assert_ne!(CertAddCertificateContextToStore(store, cert, 4, null_mut()), 0);
            store
        };
        let name: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
        let file = SignerFileInfo {
            size: std::mem::size_of::<SignerFileInfo>() as u32,
            name: name.as_ptr(),
            file: 0,
        };
        let mut index = 0u32;
        let subject = SignerSubjectInfo {
            size: std::mem::size_of::<SignerSubjectInfo>() as u32,
            index: &mut index,
            choice: 1,
            file: &file,
        };
        let store_info = SignerCertStoreInfo {
            size: std::mem::size_of::<SignerCertStoreInfo>() as u32,
            cert,
            policy: 1,
            store,
        };
        let signer = SignerCert {
            size: std::mem::size_of::<SignerCert>() as u32,
            choice: 2,
            store_info: &store_info,
            hwnd: 0,
        };
        let signature = SignerSignatureInfo {
            size: std::mem::size_of::<SignerSignatureInfo>() as u32,
            hash_algorithm: 0x800C,
            attribute_choice: 0,
            authcode: null(),
            authenticated: null(),
            unauthenticated: null(),
        };
        let mut context: *mut c_void = null_mut();
        // SAFETY: every structure lives through the call; the signer context it makes is freed once.
        let answer = unsafe {
            SignerSignEx(
                0,
                &subject,
                &signer,
                &signature,
                null(),
                null(),
                null(),
                null(),
                &mut context,
            )
        };
        // SAFETY: the context SignerSignEx made and the store opened above, each freed once.
        unsafe {
            if !context.is_null() {
                SignerFreeSignerContext(context);
            }
            CertCloseStore(store, 0);
        }
        assert_eq!(answer, 0, "SignerSignEx: {answer:#x}");
    }

    /// A program nobody signed: a copy of this test program.
    fn unsigned_program(dir: &Temp, name: &str) -> std::path::PathBuf {
        let copy = dir.join(name);
        std::fs::copy(std::env::current_exe().unwrap(), &copy).unwrap();
        copy
    }

    /// Get-AuthenticodeSignature's reading, without the network: the catalog API taken as working (`catalog`) or
    /// not.
    fn offline(catalog: bool) -> Signatures {
        Signatures {
            catalog: Some(catalog),
            provider_flags: WTD_CACHE_ONLY_URL_RETRIEVAL,
        }
    }

    #[test]
    fn test_a_program_nobody_signed_is_not_signed() {
        let dir = Temp::new("ac-unsigned");
        let program = unsigned_program(&dir, "unsigned.exe");
        assert_eq!(offline(true).read(&program), Ok(sig("NotSigned", false, "")));
        assert_eq!(offline(false).read(&program), Ok(sig("NotSigned", false, "")));
    }

    #[test]
    fn test_a_folder_or_a_file_that_is_gone_stops_the_check() {
        let dir = Temp::new("ac-gone");
        assert_eq!(
            offline(true).read(dir.path()),
            Err(
                "Get-AuthenticodeSignature : The Get-AuthenticodeSignature cmdlet does not support directories. \
                 Supply a path to a file and retry."
                    .into()
            )
        );
        let gone = dir.join("gone.exe");
        assert_eq!(
            offline(true).read(&gone),
            Err(format!(
                "Get-AuthenticodeSignature : File {} was not found.",
                gone.display()
            ))
        );
    }

    #[test]
    fn test_a_signature_windows_does_not_trust_and_a_file_changed_after_signing() {
        let dir = Temp::new("ac-signed");
        let program = unsigned_program(&dir, "signed.exe");
        let size = std::fs::metadata(&program).unwrap().len() as usize;
        let cert = certificate();
        sign(&program, cert);
        // SAFETY: the certificate made above, freed once (its key with it).
        unsafe { CertFreeCertificateContext(cert) };
        // signed by a certificate no root of this PC vouches for: UnknownError, with its signer
        let read = offline(false).read(&program).unwrap();
        assert_eq!(read, sig("UnknownError", false, SUBJECT));
        // a byte of the program changed after signing: its hash is no longer the signed one
        let mut bytes = std::fs::read(&program).unwrap();
        bytes[size / 2] ^= 0xFF;
        std::fs::write(&program, &bytes).unwrap();
        assert_eq!(offline(false).read(&program), Ok(sig("HashMismatch", false, SUBJECT)));
    }

    #[test]
    fn test_a_file_of_windows_is_valid_and_signed_by_microsoft() {
        let root = std::env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into());
        let kernel32 = Path::new(&root).join("System32").join("kernel32.dll");
        if !kernel32.is_file() {
            return;
        }
        let read = offline(true).read(&kernel32).unwrap();
        assert_eq!(read.status, "Valid");
        assert!(
            read.signer.starts_with("CN=Microsoft Windows, O=Microsoft Corporation"),
            "{}",
            read.signer
        );
    }
}
