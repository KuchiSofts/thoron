// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

use super::*;

fn fixed_point() -> Vec<u8> {
    let mut point = vec![4u8];
    point.extend((1..=64).map(|i| i as u8));
    point
}

#[test]
fn a_certificate_has_the_fields_python_s_had() {
    // built with a stand-in signature: the structure, not the key
    let names = [
        Name::Dns("github.com".into()),
        Name::Ip("127.0.0.1".parse().unwrap()),
        Name::Ip("::1".parse().unwrap()),
    ];
    let der = build(
        "github.com",
        &names,
        1_700_000_000,
        1_700_259_200,
        &[0x40; 16],
        &fixed_point(),
        &mut |_| Ok([0x80; 64]),
    )
    .unwrap();
    let (tag, certificate, rest) = der::read(&der).unwrap();
    assert_eq!((tag, rest.len()), (der::SEQUENCE, 0));
    let parts = der::items(certificate).unwrap();
    assert_eq!(parts.len(), 3);
    let algorithm = der::sequence(&[&der::oid(ECDSA_WITH_SHA256)]);
    assert_eq!(der::tlv(parts[1].0, parts[1].1), algorithm);
    // the signature: SEQUENCE { r, s } (each with a 0 before its top bit), in a BIT STRING
    let mut value = vec![0u8];
    value.extend(der::sequence(&[
        &der::unsigned(&[0x80; 32]),
        &der::unsigned(&[0x80; 32]),
    ]));
    assert_eq!(parts[2], (der::BIT_STRING, &value[..]));
    let fields = der::items(parts[0].1).unwrap();
    assert_eq!(fields.len(), 8);
    assert_eq!(
        der::tlv(fields[0].0, fields[0].1),
        der::context(0, true, &der::small(2))
    );
    assert_eq!(fields[1], (der::INTEGER, &[0x40u8; 16][..]));
    assert_eq!(der::tlv(fields[2].0, fields[2].1), algorithm);
    let name = der::sequence(&[&der::set(&[&der::sequence(&[
        &der::oid(COMMON_NAME),
        &der::utf8_string("github.com"),
    ])])]);
    assert_eq!(der::tlv(fields[3].0, fields[3].1), name);
    assert_eq!(der::tlv(fields[5].0, fields[5].1), name);
    let validity = der::items(fields[4].1).unwrap();
    assert_eq!(validity[0], (der::UTC_TIME, &b"231114221320Z"[..]));
    assert_eq!(validity[1], (der::UTC_TIME, &b"231117221320Z"[..]));
    assert_eq!(der::tlv(fields[6].0, fields[6].1), spki(&fixed_point()));
    // subjectAltName: dNSName [2], iPAddress [7] of 4 and 16 bytes
    let mut general = b"\x82\x0agithub.com\x87\x04\x7f\x00\x00\x01\x87\x10".to_vec();
    general.extend([0u8; 15]);
    general.push(1);
    let alt_names = der::sequence(&[
        &der::oid(SUBJECT_ALT_NAME),
        &der::octet_string(&der::tlv(der::SEQUENCE, &general)),
    ]);
    assert_eq!(
        der::tlv(fields[7].0, fields[7].1),
        der::context(3, true, &der::sequence(&[&alt_names]))
    );
}

#[test]
fn the_private_key_is_pkcs8_as_python_wrote_it() {
    let pkcs8 = ec_pkcs8(&[7u8; 32], &fixed_point());
    let (_, content, _) = der::read(&pkcs8).unwrap();
    let parts = der::items(content).unwrap();
    assert_eq!(parts[0], (der::INTEGER, &[0u8][..]));
    assert_eq!(
        der::tlv(parts[1].0, parts[1].1),
        der::sequence(&[&der::oid(EC_PUBLIC_KEY), &der::oid(PRIME256V1)])
    );
    let (_, inner, _) = der::read(parts[2].1).unwrap();
    let key = der::items(inner).unwrap();
    assert_eq!(key[0], (der::INTEGER, &[1u8][..]));
    assert_eq!(key[1], (der::OCTET_STRING, &[7u8; 32][..]));
    assert_eq!(
        der::tlv(key[2].0, key[2].1),
        der::context(1, true, &der::bit_string(&fixed_point()))
    );
}

#[cfg(not(windows))]
#[test]
fn other_systems_say_it_is_not_supported() {
    let error = Certificate::self_signed("x", &[], 0, 1).err().unwrap();
    assert_eq!(error.kind(), io::ErrorKind::Unsupported);
}

#[cfg(windows)]
mod windows {
    use super::*;
    use std::ffi::c_void;
    use std::net::{TcpListener, TcpStream};
    use std::thread;

    #[repr(C)]
    struct DataBlob {
        size: u32,
        data: *const u8,
    }

    #[link(name = "crypt32", kind = "raw-dylib")]
    extern "system" {
        fn CryptVerifyCertificateSignatureEx(
            provider: usize,
            encoding: u32,
            subject_type: u32,
            subject: *const c_void,
            issuer_type: u32,
            issuer: *const c_void,
            flags: u32,
            extra: *mut c_void,
        ) -> i32;
    }

    #[link(name = "ncrypt", kind = "raw-dylib")]
    extern "system" {
        fn NCryptOpenStorageProvider(provider: *mut usize, name: *const u16, flags: u32) -> i32;
        fn NCryptOpenKey(provider: usize, key: *mut usize, name: *const u16, legacy_key_spec: u32, flags: u32) -> i32;
        fn NCryptFreeObject(object: usize) -> i32;
        fn NCryptCreatePersistedKey(
            provider: usize,
            key: *mut usize,
            algorithm: *const u16,
            name: *const u16,
            legacy_key_spec: u32,
            flags: u32,
        ) -> i32;
        fn NCryptFinalizeKey(key: usize, flags: u32) -> i32;
        fn NCryptDeleteKey(key: usize, flags: u32) -> i32;
    }

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain(Some(0)).collect()
    }

    fn provider() -> usize {
        let name = wide("Microsoft Software Key Storage Provider");
        let mut provider = 0usize;
        // SAFETY: a NUL-terminated name; the handle is written by the call (and freed by the caller).
        assert_eq!(unsafe { NCryptOpenStorageProvider(&mut provider, name.as_ptr(), 0) }, 0);
        provider
    }

    /// No test waits longer than this for the other side.
    const LIMIT: std::time::Duration = std::time::Duration::from_secs(60);

    /// Held while a key is made (and its cleanup of keys runs), so a test can see a key before another test's
    /// cleanup deletes it.
    static KEYS: std::sync::Mutex<()> = std::sync::Mutex::new(());

    fn keys() -> std::sync::MutexGuard<'static, ()> {
        KEYS.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn certificate() -> Certificate {
        let _keys = keys();
        unlocked_certificate()
    }

    fn unlocked_certificate() -> Certificate {
        let now = now();
        Certificate::self_signed(
            "127.0.0.1",
            &[Name::Ip("127.0.0.1".parse().unwrap()), Name::Dns("github.com".into())],
            now - 3600,
            now + 86_400,
        )
        .unwrap()
    }

    /// Whether CNG's software key storage has a key of this name.
    fn key_exists(name: &[u16]) -> bool {
        let provider = provider();
        let mut key = 0usize;
        // SAFETY: a NUL-terminated name; the handles written are freed below.
        unsafe {
            let found = NCryptOpenKey(provider, &mut key, name.as_ptr(), 0, 0) == 0;
            if found {
                NCryptFreeObject(key);
            }
            NCryptFreeObject(provider);
            found
        }
    }

    /// The label of a PEM block (what its first line names).
    fn label(pem: &str) -> &str {
        let first = pem.lines().next().unwrap_or_default();
        first
            .strip_prefix("-----BEGIN ")
            .and_then(|rest| rest.strip_suffix("-----"))
            .unwrap_or_default()
    }

    #[test]
    fn the_certificate_is_signed_by_its_key_and_its_key_goes_with_it() {
        let certificate = certificate();
        let der = certificate.der().to_vec();
        // the subject is the encoded certificate (1), the issuer its context (2), the one Windows made of it
        // SAFETY: the blob points to the DER for its length; the context lives as long as the certificate.
        let verified = unsafe {
            CryptVerifyCertificateSignatureEx(
                0,
                1,
                1,
                (&DataBlob {
                    size: der.len() as u32,
                    data: der.as_ptr(),
                } as *const DataBlob)
                    .cast(),
                2,
                certificate.key.context(),
                0,
                std::ptr::null_mut(),
            )
        };
        assert_ne!(verified, 0, "the signature is the key's");
        assert_eq!(certificate.spki_pin().len(), 44);
        assert_eq!(
            certificate.spki_pin(),
            crate::base64::encode(&sha256::digest(certificate.public_key_der()))
        );
        assert!(der.windows(91).any(|part| part == certificate.public_key_der()));
        assert_eq!(certificate.fingerprint(), sha256::digest(&der));
        // PEM blocks of the labels Python's files had: a certificate, a PKCS#8 key
        assert_eq!(label(&certificate.pem()), "CERTIFICATE");
        assert_eq!(label(&certificate.private_key_pem()), "PRIVATE KEY");
        let other = {
            let _keys = keys();
            Certificate::self_signed("x", &[], 0, 1).unwrap()
        };
        assert_ne!(other.spki_pin(), certificate.spki_pin());

        let name = certificate.key.name().to_vec();
        assert!(key_exists(&name));
        let server = Server::new(&certificate).unwrap();
        drop(certificate);
        assert!(key_exists(&name), "the server keeps it");
        drop(server);
        assert!(!key_exists(&name), "deleted with the certificate");
    }

    /// Stores a key of this name, as a run makes one.
    fn store_key(name: &[u16]) {
        let provider = provider();
        let algorithm = wide("ECDSA_P256");
        let mut key = 0usize;
        // SAFETY: NUL-terminated strings; the handles are freed once (the key stays stored).
        unsafe {
            assert_eq!(
                NCryptCreatePersistedKey(provider, &mut key, algorithm.as_ptr(), name.as_ptr(), 0, 0),
                0
            );
            assert_eq!(NCryptFinalizeKey(key, 0), 0);
            NCryptFreeObject(key);
            NCryptFreeObject(provider);
        }
    }

    /// Deletes the stored key of this name.
    fn remove_key(name: &[u16]) {
        let provider = provider();
        let mut key = 0usize;
        // SAFETY: a NUL-terminated name; NCryptDeleteKey frees the handle; the provider is freed once.
        unsafe {
            assert_eq!(NCryptOpenKey(provider, &mut key, name.as_ptr(), 0, 0), 0);
            assert_eq!(NCryptDeleteKey(key, 0), 0);
            NCryptFreeObject(provider);
        }
    }

    #[test]
    fn keys_a_killed_run_left_are_deleted_by_the_next() {
        // no other test's cleanup (the next test's child too) deletes these keys while they are made
        let _keys = keys();
        let now = now();
        // names older runs gave (no process ID): two days old, and a minute old (that run may still be going)
        let old = wide(&format!("thoron-tls-{}-0123456789abcdef01234567", now - 2 * 86_400));
        let recent = wide(&format!("thoron-tls-{}-fedcba9876543210fedcba98", now - 60));
        // a process that runs (started just now), and an ID no process has
        let mut running = std::process::Command::new("cmd.exe")
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .unwrap();
        let pid = running.id();
        let named = |made: i64, pid: u32| wide(&format!("thoron-tls-{made}-{pid}-00112233445566778899aabb"));
        let ours = named(now - 60, std::process::id());
        let its = named(now, pid);
        let before_it = named(now - 3600, pid);
        let gone = named(now - 60, 0xffff_fffc);
        for name in [&old, &recent, &ours, &its, &before_it, &gone] {
            store_key(name);
        }
        let certificate = unlocked_certificate();
        let _ = running.kill();
        let _ = running.wait();
        assert!(!key_exists(&old), "a day old");
        assert!(key_exists(&recent), "a minute old, its process unknown");
        assert!(key_exists(&ours), "this process runs");
        assert!(key_exists(&its), "its process runs");
        assert!(
            !key_exists(&before_it),
            "made before its process started: another one with its ID made it"
        );
        assert!(!key_exists(&gone), "no process has its ID");
        drop(certificate);
        for name in [&recent, &ours, &its] {
            remove_key(name);
        }
    }

    /// Set in the environment of the next test's child.
    const CHILD: &str = "THORON_TLS_TEST_CHILD";

    /// The child of the next test: a run whose server's connection thread still holds the certificate when the
    /// process ends (as the demo's site and the checks' servers leave theirs), so no Drop deletes the key. It
    /// prints the key's name.
    #[test]
    #[ignore = "run by a_key_a_run_left_with_a_connection_open_is_deleted_by_the_next_run"]
    fn a_run_that_ends_with_a_connection_open() {
        if std::env::var_os(CHILD).is_none() {
            return;
        }
        let certificate = certificate();
        let fingerprint = certificate.fingerprint();
        let name = certificate.key.name().to_vec();
        let server = Server::new(&certificate).unwrap();
        drop(certificate);
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let (open, opened) = std::sync::mpsc::channel();
        thread::spawn(move || {
            let (socket, _) = listener.accept().unwrap();
            let mut tls = server.accept(socket).unwrap();
            open.send(()).unwrap();
            // waits for a request that never comes
            let _ = tls.read(&mut [0u8; 1]);
        });
        let socket = TcpStream::connect(("127.0.0.1", port)).unwrap();
        let _client = connect(socket, "127.0.0.1", &fingerprint).unwrap();
        opened.recv_timeout(LIMIT).unwrap();
        assert!(key_exists(&name));
        println!("key: {}", String::from_utf16_lossy(&name[..name.len() - 1]));
        std::process::exit(0);
    }

    #[test]
    fn a_key_a_run_left_with_a_connection_open_is_deleted_by_the_next_run() {
        // no other test of this process makes a key (and cleans up) meanwhile
        let _keys = keys();
        let child = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "tls::tests::windows::a_run_that_ends_with_a_connection_open",
                "--exact",
                "--ignored",
                "--nocapture",
                "--test-threads=1",
            ])
            .env(CHILD, "1")
            .output()
            .unwrap();
        let out = String::from_utf8_lossy(&child.stdout);
        let errors = String::from_utf8_lossy(&child.stderr);
        // the line follows the harness's "test ... " on the same line
        let Some((_, rest)) = out.split_once("key: ") else {
            panic!("no key name: {out}\n{errors}");
        };
        assert!(child.status.success(), "{:?}: {out}\n{errors}", child.status);
        let name = wide(rest.lines().next().unwrap_or_default());
        assert!(key_exists(&name), "the run ended and left its key");
        let next = unlocked_certificate();
        assert!(
            !key_exists(&name),
            "the next run deleted it: its process no longer runs"
        );
        drop(next);
    }

    fn pattern(length: usize, seed: u8) -> Vec<u8> {
        (0..length)
            .map(|i| (i as u8).wrapping_mul(31).wrapping_add(seed))
            .collect()
    }

    #[test]
    fn a_client_and_the_server_talk_through_tls_on_the_loopback() {
        let certificate = certificate();
        let fingerprint = certificate.fingerprint();
        let server = Server::new(&certificate).unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        const CLIENTS: usize = 4;
        let serving = thread::spawn(move || {
            let mut workers = Vec::new();
            for _ in 0..CLIENTS {
                let (socket, _) = listener.accept().unwrap();
                socket.set_read_timeout(Some(LIMIT)).unwrap();
                let server = server.clone();
                workers.push(thread::spawn(move || {
                    let mut tls = server.accept(socket).unwrap();
                    // TLS 1.3 where the system has it on (Windows 11), else 1.2
                    assert!(["TLSv1.3", "TLSv1.2"].contains(&tls.protocol()), "{}", tls.protocol());
                    // the request: 4 bytes of length, then that many bytes
                    let mut length = [0u8; 4];
                    tls.read_exact(&mut length).unwrap();
                    let mut request = vec![0u8; u32::from_be_bytes(length) as usize];
                    tls.read_exact(&mut request).unwrap();
                    // the answer: the request's SHA-256, then 3 MB, then close_notify
                    tls.write_all(&sha256::digest(&request)).unwrap();
                    tls.write_all(&pattern(3_000_000, request[0])).unwrap();
                    tls.shutdown().unwrap();
                }));
            }
            for worker in workers {
                worker.join().unwrap();
            }
        });
        let clients: Vec<_> = (0..CLIENTS)
            .map(|index| {
                thread::spawn(move || {
                    let socket = TcpStream::connect(("127.0.0.1", port)).unwrap();
                    socket.set_read_timeout(Some(LIMIT)).unwrap();
                    let mut tls = connect(socket, "127.0.0.1", &fingerprint).unwrap();
                    let request = pattern(100_000 + index * 40_000, index as u8);
                    tls.write_all(&(request.len() as u32).to_be_bytes()).unwrap();
                    tls.write_all(&request).unwrap();
                    let mut answer = Vec::new();
                    tls.read_to_end(&mut answer).unwrap();
                    assert_eq!(answer[..32], sha256::digest(&request));
                    assert!(answer[32..] == pattern(3_000_000, request[0]));
                    // the end stays the end
                    assert_eq!(tls.read(&mut [0u8; 10]).unwrap(), 0);
                })
            })
            .collect();
        for client in clients {
            client.join().unwrap();
        }
        serving.join().unwrap();
    }

    #[test]
    fn a_server_with_another_certificate_is_refused() {
        let ours = certificate();
        let theirs = certificate();
        let server = Server::new(&theirs).unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let serving = thread::spawn(move || {
            let (socket, _) = listener.accept().unwrap();
            socket.set_read_timeout(Some(LIMIT)).unwrap();
            // the handshake ends well on this side; the client then hangs up
            if let Ok(mut tls) = server.accept(socket) {
                let mut rest = Vec::new();
                let _ = tls.read_to_end(&mut rest);
                assert!(rest.is_empty());
            }
        });
        let socket = TcpStream::connect(("127.0.0.1", port)).unwrap();
        socket.set_read_timeout(Some(LIMIT)).unwrap();
        let error = connect(socket, "github.com", &ours.fingerprint()).err().unwrap();
        assert_eq!(error.kind(), io::ErrorKind::InvalidData);
        assert_eq!(error.to_string(), "the server's certificate is not the one expected");
        serving.join().unwrap();
    }

    /// Reads exactly what `want` is (failing rather than waiting when it is not).
    fn expect(from: &mut impl Read, want: &[u8]) {
        let mut got = vec![0u8; want.len()];
        from.read_exact(&mut got).unwrap();
        assert_eq!(String::from_utf8_lossy(&got), String::from_utf8_lossy(want));
    }

    #[test]
    fn tls_starts_after_plain_text_as_imap_s_starttls_starts_it() {
        const GREETING: &[u8] = b"* OK [CAPABILITY IMAP4rev1 STARTTLS LOGINDISABLED] ready
";
        const STARTTLS: &[u8] = b"a STARTTLS
";
        const BEGIN: &[u8] = b"a OK Begin TLS negotiation now
";
        const SECURE: &[u8] = b"* OK [CAPABILITY IMAP4rev1 AUTH=PLAIN] ready
";
        const LOGOUT: &[u8] = b"b LOGOUT
";
        let certificate = certificate();
        let fingerprint = certificate.fingerprint();
        let server = Server::new(&certificate).unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let serving = thread::spawn(move || {
            let (mut socket, _) = listener.accept().unwrap();
            socket.set_read_timeout(Some(LIMIT)).unwrap();
            socket.write_all(GREETING).unwrap();
            expect(&mut socket, STARTTLS);
            socket.write_all(BEGIN).unwrap();
            let mut tls = server.accept(socket).unwrap();
            tls.write_all(SECURE).unwrap();
            expect(&mut tls, LOGOUT);
        });
        let mut socket = TcpStream::connect(("127.0.0.1", port)).unwrap();
        socket.set_read_timeout(Some(LIMIT)).unwrap();
        expect(&mut socket, GREETING);
        socket.write_all(STARTTLS).unwrap();
        expect(&mut socket, BEGIN);
        let mut tls = connect(socket, "127.0.0.1", &fingerprint).unwrap();
        expect(&mut tls, SECURE);
        tls.write_all(LOGOUT).unwrap();
        serving.join().unwrap();
    }
}
