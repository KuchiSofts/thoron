// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! A copy of thoron-common's `tls` (crates/common/src/tls.rs and tls/), which this branch started before; once the
//! branches are merged, this crate uses thoron_common::tls and these files go.
//!
//! TLS for the local stand-ins of Thoron's checks: a fake github.com for the updater, a Proton Mail Bridge that
//! speaks IMAP over TLS, the demo's news site. Python's checks served them with its `ssl` module and a throwaway
//! certificate made by `cryptography`; here Windows' own TLS (SChannel) does it, with a self-signed certificate
//! made in memory for the run.
//!
//! The certificate's key is an ECDSA P-256 key of CNG's software key storage. SChannel signs in the system's
//! security process, which reaches a key only by its name (it refuses a key held only in memory), so the key is
//! stored under a name of its own (`thoron-tls-<time>-<random>`) for as long as the certificate lives and deleted
//! when it is dropped; a key that a killed run left is deleted by a later one once it is a day old. No
//! certificate store is touched.
//!
//! The browser is told to trust the certificate by the SHA-256 of its public key (`spki_pin`, what
//! `--ignore-certificate-errors-spki-list` takes); a mailbox pins the SHA-256 of the whole certificate
//! (`fingerprint`). `connect` is a client that trusts one certificate by that fingerprint, for tests and checks.
//! Other systems: not supported yet (every call says so).

use std::io::{self, Read, Write};
use std::net::IpAddr;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::der;
use thoron_common::sha256;

const ECDSA_WITH_SHA256: &str = "1.2.840.10045.4.3.2";
const EC_PUBLIC_KEY: &str = "1.2.840.10045.2.1";
const PRIME256V1: &str = "1.2.840.10045.3.1.7";
const COMMON_NAME: &str = "2.5.4.3";
const SUBJECT_ALT_NAME: &str = "2.5.29.17";

/// A name a certificate is for (its subjectAltName).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Name {
    Dns(String),
    Ip(IpAddr),
}

/// The time now, in seconds since 1970 (for a certificate's validity).
pub fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_secs() as i64)
        .unwrap_or(0)
}

/// A self-signed certificate made for one run, with its private key.
#[derive(Clone)]
pub struct Certificate {
    der: Arc<Vec<u8>>,
    public_key: Arc<Vec<u8>>,
    private_key: Arc<Vec<u8>>,
    #[cfg_attr(not(windows), allow(dead_code))]
    key: Arc<imp::Key>,
}

impl Certificate {
    /// A certificate for `names` whose subject is `common_name`, valid from `not_before` to `not_after`
    /// (seconds since 1970), as Python's checks made theirs: X.509 v3, a random serial, ECDSA with SHA-256.
    pub fn self_signed(common_name: &str, names: &[Name], not_before: i64, not_after: i64) -> io::Result<Certificate> {
        let key = imp::Key::new()?;
        let point = key.public_point()?;
        let mut serial = imp::random(16)?;
        // positive, and 16 bytes long
        serial[0] = (serial[0] & 0x7f) | 0x40;
        let der = build(
            common_name,
            names,
            not_before,
            not_after,
            &serial,
            &point,
            &mut |digest| key.sign(digest),
        )?;
        let private_key = key.pkcs8()?;
        let key = key.attach(&der)?;
        Ok(Certificate {
            der: Arc::new(der),
            public_key: Arc::new(spki(&point)),
            private_key: Arc::new(private_key),
            key: Arc::new(key),
        })
    }

    /// The certificate (DER).
    pub fn der(&self) -> &[u8] {
        &self.der
    }

    /// The certificate in PEM, as Python's checks wrote `server.crt`.
    pub fn pem(&self) -> String {
        der::pem("CERTIFICATE", &self.der)
    }

    /// The public key: its SubjectPublicKeyInfo (DER).
    pub fn public_key_der(&self) -> &[u8] {
        &self.public_key
    }

    /// The private key in PKCS#8 PEM, as Python's checks wrote `server.key` (for a server run elsewhere: in a
    /// test machine, Windows Sandbox).
    pub fn private_key_pem(&self) -> String {
        der::pem("PRIVATE KEY", &self.private_key)
    }

    /// base64 of the SHA-256 of the public key: what Chromium's `--ignore-certificate-errors-spki-list` takes.
    pub fn spki_pin(&self) -> String {
        der::base64(&sha256::digest(&self.public_key))
    }

    /// The SHA-256 of the certificate (`cert.fingerprint(hashes.SHA256())`).
    pub fn fingerprint(&self) -> [u8; 32] {
        sha256::digest(&self.der)
    }
}

fn spki(point: &[u8]) -> Vec<u8> {
    der::sequence(&[
        &der::sequence(&[&der::oid(EC_PUBLIC_KEY), &der::oid(PRIME256V1)]),
        &der::bit_string(point),
    ])
}

/// The certificate: `sign` is given the SHA-256 of the to-be-signed part and gives r and s.
fn build(
    common_name: &str,
    names: &[Name],
    not_before: i64,
    not_after: i64,
    serial: &[u8],
    point: &[u8],
    sign: &mut dyn FnMut(&[u8; 32]) -> io::Result<[u8; 64]>,
) -> io::Result<Vec<u8>> {
    let algorithm = der::sequence(&[&der::oid(ECDSA_WITH_SHA256)]);
    let name = der::sequence(&[&der::set(&[&der::sequence(&[
        &der::oid(COMMON_NAME),
        &der::utf8_string(common_name),
    ])])]);
    let validity = der::sequence(&[&der::time(not_before), &der::time(not_after)]);
    let mut parts = vec![
        der::context(0, true, &der::small(2)),
        der::unsigned(serial),
        algorithm.clone(),
        name.clone(),
        validity,
        name,
        spki(point),
    ];
    if !names.is_empty() {
        let mut general = Vec::new();
        for name in names {
            general.extend(match name {
                Name::Dns(host) => der::context(2, false, host.as_bytes()),
                Name::Ip(IpAddr::V4(ip)) => der::context(7, false, &ip.octets()),
                Name::Ip(IpAddr::V6(ip)) => der::context(7, false, &ip.octets()),
            });
        }
        let alt_names = der::sequence(&[
            &der::oid(SUBJECT_ALT_NAME),
            &der::octet_string(&der::tlv(der::SEQUENCE, &general)),
        ]);
        parts.push(der::context(3, true, &der::sequence(&[&alt_names])));
    }
    let parts: Vec<&[u8]> = parts.iter().map(Vec::as_slice).collect();
    let to_be_signed = der::sequence(&parts);
    let signature = sign(&sha256::digest(&to_be_signed))?;
    let value = der::sequence(&[&der::unsigned(&signature[..32]), &der::unsigned(&signature[32..])]);
    Ok(der::sequence(&[&to_be_signed, &algorithm, &der::bit_string(&value)]))
}

/// The PKCS#8 PrivateKeyInfo of a P-256 key: its scalar `d` and public point.
#[cfg_attr(not(windows), allow(dead_code))]
fn ec_pkcs8(d: &[u8], point: &[u8]) -> Vec<u8> {
    der::sequence(&[
        &der::small(0),
        &der::sequence(&[&der::oid(EC_PUBLIC_KEY), &der::oid(PRIME256V1)]),
        &der::octet_string(&der::sequence(&[
            &der::small(1),
            &der::octet_string(d),
            &der::context(1, true, &der::bit_string(point)),
        ])),
    ])
}

/// The server side: accepts TLS connections with a certificate (`ssl.SSLContext(PROTOCOL_TLS_SERVER)` with
/// `load_cert_chain`). One server serves any number of connections, from any thread.
#[derive(Clone)]
pub struct Server {
    credential: Arc<imp::Credential>,
}

impl Server {
    pub fn new(certificate: &Certificate) -> io::Result<Server> {
        Ok(Server {
            credential: Arc::new(imp::Credential::server(certificate)?),
        })
    }

    /// The TLS handshake on an accepted connection (`wrap_socket(sock, server_side=True)`), then a stream that
    /// reads and writes through TLS. `stream` may have carried plain text before (IMAP's STARTTLS).
    pub fn accept<S: Read + Write>(&self, stream: S) -> io::Result<TlsStream<S>> {
        Ok(TlsStream {
            inner: imp::Stream::accept(stream, self.credential.clone())?,
        })
    }
}

/// A TLS client that trusts only the certificate whose SHA-256 is `fingerprint` (no system trust at all), for
/// `server_name` (sent as SNI when it is a host name).
pub fn connect<S: Read + Write>(stream: S, server_name: &str, fingerprint: &[u8; 32]) -> io::Result<TlsStream<S>> {
    Ok(TlsStream {
        inner: imp::Stream::connect(stream, server_name, fingerprint)?,
    })
}

/// A connection through TLS. Reading gives 0 at the end: the peer's close_notify, or the connection closed
/// between records (as Python's `ssl` sockets read it).
pub struct TlsStream<S: Read + Write> {
    inner: imp::Stream<S>,
}

impl<S: Read + Write> TlsStream<S> {
    /// The connection under TLS (to set its time limits).
    pub fn get_ref(&self) -> &S {
        self.inner.get_ref()
    }

    pub fn get_mut(&mut self) -> &mut S {
        self.inner.get_mut()
    }

    /// The protocol as Python's `SSLSocket.version()` names it: "TLSv1.3", "TLSv1.2".
    pub fn protocol(&mut self) -> &'static str {
        self.inner.protocol()
    }

    /// Sends TLS's close_notify (the connection itself stays open until dropped).
    pub fn shutdown(&mut self) -> io::Result<()> {
        self.inner.shutdown()
    }
}

impl<S: Read + Write> Read for TlsStream<S> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.inner.read(buf)
    }
}

impl<S: Read + Write> Write for TlsStream<S> {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        self.inner.write(data)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.inner.flush()
    }
}

#[cfg(windows)]
#[path = "tls/windows.rs"]
mod imp;

#[cfg(not(windows))]
mod imp {
    use std::convert::Infallible;
    use std::io::{self, Read, Write};
    use std::marker::PhantomData;
    use std::sync::Arc;

    fn unsupported() -> io::Error {
        io::Error::new(
            io::ErrorKind::Unsupported,
            "TLS servers are made with Windows' SChannel; this system is not supported yet",
        )
    }

    pub fn random(_count: usize) -> io::Result<Vec<u8>> {
        Err(unsupported())
    }

    pub struct Key(Infallible);

    impl Key {
        pub fn new() -> io::Result<Key> {
            Err(unsupported())
        }

        pub fn public_point(&self) -> io::Result<Vec<u8>> {
            match self.0 {}
        }

        pub fn sign(&self, _digest: &[u8; 32]) -> io::Result<[u8; 64]> {
            match self.0 {}
        }

        pub fn pkcs8(&self) -> io::Result<Vec<u8>> {
            match self.0 {}
        }

        pub fn attach(self, _der: &[u8]) -> io::Result<Key> {
            match self.0 {}
        }
    }

    pub struct Credential(Infallible);

    impl Credential {
        pub fn server(_certificate: &super::Certificate) -> io::Result<Credential> {
            Err(unsupported())
        }
    }

    pub struct Stream<S>(Infallible, PhantomData<S>);

    impl<S: Read + Write> Stream<S> {
        pub fn accept(_stream: S, _credential: Arc<Credential>) -> io::Result<Stream<S>> {
            Err(unsupported())
        }

        pub fn connect(_stream: S, _server_name: &str, _fingerprint: &[u8; 32]) -> io::Result<Stream<S>> {
            Err(unsupported())
        }

        pub fn get_ref(&self) -> &S {
            match self.0 {}
        }

        pub fn get_mut(&mut self) -> &mut S {
            match self.0 {}
        }

        pub fn shutdown(&mut self) -> io::Result<()> {
            match self.0 {}
        }

        pub fn protocol(&mut self) -> &'static str {
            match self.0 {}
        }

        pub fn read(&mut self, _buf: &mut [u8]) -> io::Result<usize> {
            match self.0 {}
        }

        pub fn write(&mut self, _data: &[u8]) -> io::Result<usize> {
            match self.0 {}
        }

        pub fn flush(&mut self) -> io::Result<()> {
            match self.0 {}
        }
    }
}

#[cfg(test)]
mod tests;
