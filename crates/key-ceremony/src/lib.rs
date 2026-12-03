// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! Thoron's release keys (ROADMAP P2.11, docs/release/KEYS.md): made once on a computer with no network, kept in a
//! backup encrypted with a passphrase, and unlocked only for the time a release is signed.
//!
//! The keys:
//! - `update-manifest.key`: Ed25519, 32 bytes in base64; signs update.json (docs/update/MANIFEST.md). Its public half
//!   is built into Thoron (GN thoron_update_public_key) and is thoron-release release's --manifest-public-key.
//! - `adblock-resources.key`: Ed25519, the same form; signs Thoron adblock's scriptlets and stand-ins (GN
//!   thoron_adblock_resources_public_key, components/thoron_adblock/args.gni).
//! - `minisign.key`: minisign; signs SHA256SUMS (SHA256SUMS.minisig); public key minisign.pub, in the README. Not
//!   encrypted by minisign itself: the backup is what protects it.
//! - `apt-gnupg/`: a GnuPG home: an Ed25519 root that only certifies, and an Ed25519 subkey that signs the APT
//!   repository's InRelease; public keyring thoron-archive-keyring.gpg; the root's revocation certificate is in
//!   openpgp-revocs.d.
//!
//! Passphrases are typed, never given on a command line or read from a file, and no private key is printed. The key
//! folders are refused in a git repository or in a folder a cloud service synchronises; the encrypted backup may be
//! kept anywhere. Everything here reads and writes what tools/release/key_ceremony.py reads and writes: a backup one
//! made, the other opens.

pub mod cli;
pub mod crypto;
pub mod getpass;
pub mod sandbox;
pub mod zip;

use std::collections::BTreeMap;
use std::fmt;
use std::io::{self, Write};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, UdpSocket};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use thoron_common::pyjson::{self, Value};
use thoron_common::{base64, ed25519, random, sha256};
use thoron_update_manifest::python;

pub const UPDATE_KEY: &str = "update-manifest.key";
pub const ADBLOCK_KEY: &str = "adblock-resources.key";
pub const MINISIGN_KEY: &str = "minisign.key";
pub const APT_HOME: &str = "apt-gnupg";
pub const PUBLIC: &str = "public";
pub const PUBLIC_JSON: &str = "PUBLIC-KEYS.json";
pub const MINISIGN_PUB: &str = "minisign.pub";
pub const KEYRING: &str = "thoron-archive-keyring.gpg";
/// The same keyring as text, as the repository holds it (docs/release/keys).
pub const ARMORED: &str = "thoron-archive-key.asc";
pub const TOP: [&str; 5] = [UPDATE_KEY, ADBLOCK_KEY, MINISIGN_KEY, APT_HOME, PUBLIC];
pub const APT_NAME: &str = "Thoron archive signing key";
pub const MAGIC: &[u8] = b"THORON-KEYS\n";
pub const MIN_PASSPHRASE: usize = 20;
pub const MAX_BACKUP: u64 = 64 * 1024 * 1024;
pub const SYNCED: [&str; 8] = [
    "onedrive",
    "google drive",
    "googledrive",
    "my drive",
    "dropbox",
    "icloud",
    "box sync",
    "pcloud",
];
pub const TEST_MESSAGE: &[u8] = b"Thoron key ceremony: a restored key signs, and its published public half verifies.\n";
/// GnuPG's agent may put its sockets in the home folder, and a socket's path has at most 107 characters.
pub const LONGEST_SOCKET: &str = "/S.gpg-agent.browser";

/// Why the ceremony stopped: one line for the person at the keyboard.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CeremonyError(pub String);

impl fmt::Display for CeremonyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.crash_line().unwrap_or(&self.0))
    }
}

/// Marks an error the Python tool did not catch.
const CRASH: char = '\u{0}';

impl CeremonyError {
    /// An error the Python tool did not catch, as the last line of its traceback (`EOFError`, `AttributeError:
    /// 'list' object has no attribute 'get'`): the program prints that line alone and stops with exit status 1.
    pub fn crash(line: impl Into<String>) -> CeremonyError {
        CeremonyError(format!("{CRASH}{}", line.into()))
    }

    /// The traceback's last line, for an error the Python tool did not catch.
    pub fn crash_line(&self) -> Option<&str> {
        self.0.strip_prefix(CRASH)
    }
}

/// An OSError the Python tool did not catch, from `open()` of `path`.
fn open_crash(error: &io::Error, path: &Path) -> CeremonyError {
    CeremonyError::crash(thoron_common::python::open_error(error, &shown(path)).to_string())
}

impl std::error::Error for CeremonyError {}

pub type Result<T> = std::result::Result<T, CeremonyError>;

fn refused<T>(text: impl Into<String>) -> Result<T> {
    Err(CeremonyError(text.into()))
}

fn os(error: &io::Error, path: &Path) -> CeremonyError {
    CeremonyError(python::os_error(error, path))
}

/// `Path(text)` of a command line's value: an empty one is the current folder, `.`.
pub fn py_path(text: &str) -> PathBuf {
    PathBuf::from(if text.is_empty() { "." } else { text })
}

/// `str(Path)` of a path, as the Python tool printed it.
pub fn shown(path: &Path) -> String {
    python::path_text(path)
}

pub fn b64(data: &[u8]) -> String {
    base64::encode(data)
}

/// Python's `str.strip()` for the whitespace text holds.
fn py_strip(text: &str) -> &str {
    text.trim_matches(|c: char| c.is_whitespace() || ('\u{1c}'..='\u{1f}').contains(&c))
}

/// Python's `str.splitlines()`.
fn py_splitlines(text: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut start = 0;
    let chars: Vec<(usize, char)> = text.char_indices().collect();
    let mut i = 0;
    while i < chars.len() {
        let (at, c) = chars[i];
        let breaks = matches!(
            c,
            '\n' | '\r' | '\u{b}' | '\u{c}' | '\u{1c}' | '\u{1d}' | '\u{1e}' | '\u{85}' | '\u{2028}' | '\u{2029}'
        );
        if breaks {
            out.push(&text[start..at]);
            let mut next = at + c.len_utf8();
            if c == '\r' && chars.get(i + 1).map(|x| x.1) == Some('\n') {
                next += 1;
                i += 1;
            }
            start = next;
        }
        i += 1;
    }
    if start < text.len() {
        out.push(&text[start..]);
    }
    out
}

/// Reads a text file as Python's `read_text(encoding="ascii")` does: line ends made LF; an error for a byte that is
/// not ASCII.
fn read_ascii(path: &Path) -> io::Result<String> {
    let raw = std::fs::read(path)?;
    if let Some(at) = raw.iter().position(|b| !b.is_ascii()) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!(
                "'ascii' codec can't decode byte 0x{:02x} in position {at}: ordinal not in range(128)",
                raw[at]
            ),
        ));
    }
    let text = String::from_utf8(raw).unwrap_or_default();
    Ok(text.replace("\r\n", "\n").replace('\r', "\n"))
}

/// [`read_ascii`] where Python's `read_text(encoding="ascii")` raised a UnicodeDecodeError that nothing caught: the
/// error is that crash; what is left is the text or the OSError, for the caller.
fn read_ascii_or_crash(path: &Path) -> Result<io::Result<String>> {
    match read_ascii(path) {
        Err(error) if error.kind() == io::ErrorKind::InvalidData => {
            Err(CeremonyError::crash(format!("UnicodeDecodeError: {error}")))
        }
        read => Ok(read),
    }
}

/// `base64.b64decode(text, validate=True)` of a published key, whose errors the Python tool did not catch.
fn b64decode_or_crash(text: &str) -> Result<Vec<u8>> {
    if !text.is_ascii() {
        return Err(CeremonyError::crash(
            "ValueError: string argument should contain only ASCII characters",
        ));
    }
    base64::decode_text(text, true).map_err(|error| CeremonyError::crash(format!("binascii.Error: {error}")))
}

/// A text file written as Python's `write_text(..., encoding="ascii")` writes it: on Windows each LF is CRLF.
fn write_text_native(path: &Path, text: &str) -> io::Result<()> {
    let text = if cfg!(windows) {
        text.replace('\n', "\r\n")
    } else {
        text.to_string()
    };
    std::fs::write(path, text)
}

/// A new folder in the system's temporary folder, named `prefix` and eight random letters (tempfile.mkdtemp).
pub fn temp_folder(prefix: &str) -> io::Result<PathBuf> {
    const LETTERS: &[u8] = b"abcdefghijklmnopqrstuvwxyz0123456789_";
    loop {
        let mut noise = [0u8; 8];
        random::fill(&mut noise)?;
        let name: String = noise
            .iter()
            .map(|b| LETTERS[*b as usize % LETTERS.len()] as char)
            .collect();
        let path = std::env::temp_dir().join(format!("{prefix}{name}"));
        match make_private_dir(&path) {
            Ok(()) => return Ok(path),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error),
        }
    }
}

/// A new folder only this account may enter (mode 700 where there are modes).
fn make_private_dir(path: &Path) -> io::Result<()> {
    #[allow(unused_mut)]
    let mut builder = std::fs::DirBuilder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder.create(path)
}

// --- where keys may be ---------------------------------------------------------------------------------------------

/// Connecting a UDP socket sends nothing; it only asks the system for a route. These are documentation addresses.
pub const ROUTE_PROBES: [(IpAddr, u16); 2] = [
    (IpAddr::V4(Ipv4Addr::new(192, 0, 2, 1)), 9),
    (IpAddr::V6(Ipv6Addr::new(0x2001, 0xdb8, 0, 0, 0, 0, 0, 1)), 9),
];

/// True when the computer could send to the internet now (it has a route to an address outside it).
pub fn network_route() -> bool {
    network_route_with(&mut |address| {
        let local: SocketAddr = match address {
            SocketAddr::V4(_) => (Ipv4Addr::UNSPECIFIED, 0).into(),
            SocketAddr::V6(_) => (Ipv6Addr::UNSPECIFIED, 0).into(),
        };
        UdpSocket::bind(local)?.connect(address)
    })
}

/// network_route() with the connecting given (tests).
pub fn network_route_with(connect: &mut dyn FnMut(SocketAddr) -> io::Result<()>) -> bool {
    ROUTE_PROBES
        .iter()
        .any(|(ip, port)| connect(SocketAddr::new(*ip, *port)).is_ok())
}

/// Why `folder` must not hold private keys: inside a git repository, or synchronised by a cloud service.
pub fn private_place_problem(folder: &Path) -> Option<String> {
    let place = thoron_common::paths::resolve(folder);
    let lower = place.to_string_lossy().to_lowercase();
    if SYNCED.iter().any(|name| lower.contains(name)) {
        return Some(format!(
            "{} looks like a folder a cloud service synchronises; private keys never go there",
            shown(folder)
        ));
    }
    for parent in place.ancestors() {
        if parent.join(".git").exists() {
            return Some(format!(
                "{} is inside a git repository ({}); private keys are kept out of every repository",
                shown(folder),
                shown(parent)
            ));
        }
    }
    None
}

pub fn new_folder(folder: &Path) -> Result<PathBuf> {
    if let Some(problem) = private_place_problem(folder) {
        return refused(problem);
    }
    let busy = folder.exists()
        && (!folder.is_dir()
            || std::fs::read_dir(folder)
                .map(|mut entries| entries.next().is_some())
                .unwrap_or(true));
    if busy {
        return refused(format!(
            "{} exists and is not an empty folder; keys are never written over anything",
            shown(folder)
        ));
    }
    std::fs::create_dir_all(folder).map_err(|error| os(&error, folder))?;
    Ok(folder.to_path_buf())
}

/// The files under `folder`, links not followed, in the order os.walk gives them with its lists sorted.
fn walk(folder: &Path, files: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(folder) else {
        return;
    };
    let mut names: Vec<(String, PathBuf, std::fs::FileType)> = entries
        .flatten()
        .filter_map(|entry| {
            let kind = entry.file_type().ok()?;
            Some((entry.file_name().to_string_lossy().into_owned(), entry.path(), kind))
        })
        .collect();
    names.sort_by(|a, b| a.0.cmp(&b.0));
    for (_, path, kind) in &names {
        if !kind.is_dir() {
            files.push(path.clone());
        }
    }
    for (_, path, kind) in &names {
        if kind.is_dir() && !kind.is_symlink() {
            walk(path, files);
        }
    }
}

/// Every file overwritten with zeros, then the folder deleted. On an SSD old blocks can stay readable, which is why
/// keys are made and unlocked in a throwaway system or on an encrypted disk (docs/release/KEYS.md).
pub fn wipe(folder: &Path) {
    let mut files = Vec::new();
    walk(folder, &mut files);
    for path in files {
        let Ok(meta) = std::fs::symlink_metadata(&path) else {
            continue;
        };
        if !meta.file_type().is_file() {
            continue;
        }
        if let Ok(mut file) = std::fs::OpenOptions::new().read(true).write(true).open(&path) {
            let zeros = vec![0u8; meta.len() as usize];
            let _ = file
                .write_all(&zeros)
                .and_then(|_| file.flush())
                .and_then(|_| file.sync_all());
        }
    }
    let _ = std::fs::remove_dir_all(folder);
}

// --- Ed25519 and minisign ------------------------------------------------------------------------------------------

/// A new key pair: (private 32 bytes, public 32 bytes).
pub fn ed25519_new() -> io::Result<([u8; 32], [u8; 32])> {
    let mut seed = [0u8; 32];
    random::fill(&mut seed)?;
    Ok((seed, ed25519::public_key(&seed)))
}

/// The private key signs TEST_MESSAGE and the public key verifies the signature.
pub fn ed25519_signs(private: &[u8], public: &[u8]) -> bool {
    let Ok(seed) = <&[u8; 32]>::try_from(private) else {
        return false;
    };
    ed25519::verify(public, TEST_MESSAGE, &ed25519::sign(seed, TEST_MESSAGE))
}

fn minisign_checksum(key_id: &[u8], secret: &[u8]) -> Vec<u8> {
    crypto::blake2b(&[b"Ed", key_id, secret].concat(), 32)
}

/// A minisign key pair as `minisign -G -W` writes it: (secret key file, public key file).
pub fn minisign_new() -> io::Result<(String, String)> {
    let (seed, _) = ed25519_new()?;
    let mut key_id = [0u8; 8];
    random::fill(&mut key_id)?;
    Ok(minisign_from(&seed, &key_id))
}

/// The minisign key pair of an Ed25519 `seed` with `key_id`, as `minisign -G -W` writes it.
pub fn minisign_from(seed: &[u8; 32], key_id: &[u8; 8]) -> (String, String) {
    let (seed, key_id, public) = (*seed, *key_id, ed25519::public_key(seed));
    let secret = [&seed[..], &public[..]].concat(); // libsodium's 64-byte secret key
    let raw_secret = [
        &b"Ed"[..],
        b"\0\0",
        b"B2",
        &[0u8; 48],
        &key_id,
        &secret,
        &minisign_checksum(&key_id, &secret),
    ]
    .concat();
    let shown = format!("{:016X}", u64::from_le_bytes(key_id));
    (
        format!("untrusted comment: minisign secret key {shown}\n{}\n", b64(&raw_secret)),
        format!(
            "untrusted comment: minisign public key {shown}\n{}\n",
            b64(&[&b"Ed"[..], &key_id, &public].concat())
        ),
    )
}

/// (key id, 32-byte seed) of a secret key file that minisign did not encrypt.
fn minisign_secret(text: &str) -> Result<([u8; 8], [u8; 32])> {
    let lines = py_splitlines(text);
    let Some(raw) = lines.get(1).and_then(|line| base64::decode_text(line, true).ok()) else {
        return refused("minisign.key is not a minisign secret key");
    };
    if raw.len() != 158 || &raw[..2] != b"Ed" || &raw[4..6] != b"B2" {
        return refused("minisign.key is not a minisign Ed25519 secret key");
    }
    if &raw[2..4] != b"\0\0" {
        return refused("minisign.key is encrypted by minisign; the ceremony's keys are protected by the backup");
    }
    let (key_id, secret, checksum) = (&raw[54..62], &raw[62..126], &raw[126..158]);
    // minisign -G -W leaves the checksum zero (it checks one only when it decrypts); the ceremony writes it
    if checksum != [0u8; 32] && minisign_checksum(key_id, secret) != checksum {
        return refused("minisign.key fails its own checksum");
    }
    let mut id = [0u8; 8];
    id.copy_from_slice(key_id);
    let mut seed = [0u8; 32];
    seed.copy_from_slice(&secret[..32]);
    Ok((id, seed))
}

fn minisign_public(text: &str) -> Result<(Vec<u8>, Vec<u8>)> {
    let lines = py_splitlines(text);
    let Some(raw) = lines.get(1).and_then(|line| base64::decode_text(line, true).ok()) else {
        return refused("minisign.pub is not a minisign public key");
    };
    if raw.len() != 42 || &raw[..2] != b"Ed" {
        return refused("minisign.pub is not a minisign Ed25519 public key");
    }
    Ok((raw[2..10].to_vec(), raw[10..].to_vec()))
}

/// A .minisig of `data` as minisign -S writes it (prehashed, BLAKE2b-512).
pub fn minisign_sign(secret_text: &str, data: &[u8], trusted_comment: &str) -> Result<String> {
    let (key_id, seed) = minisign_secret(secret_text)?;
    let key = ed25519::SigningKey::from_seed(&seed);
    let signature = key.sign(&crypto::blake2b(data, 64));
    let global_signature = key.sign(&[&signature[..], trusted_comment.as_bytes()].concat());
    Ok(format!(
        "untrusted comment: signature from minisign secret key\n{}\ntrusted comment: {trusted_comment}\n{}\n",
        b64(&[&b"ED"[..], &key_id, &signature].concat()),
        b64(&global_signature)
    ))
}

pub fn minisign_verifies(public_text: &str, data: &[u8], signature_text: &str) -> Result<bool> {
    let (key_id, public) = minisign_public(public_text)?;
    let lines = py_splitlines(signature_text);
    let read = || -> Option<(Vec<u8>, &str, Vec<u8>)> {
        let raw = base64::decode_text(lines.get(1)?, true).ok()?;
        let comment = lines.get(2)?;
        let comment = comment.strip_prefix("trusted comment: ").unwrap_or(comment);
        let global = base64::decode_text(lines.get(3)?, true).ok()?;
        Some((raw, comment, global))
    };
    let Some((raw, comment, global)) = read() else {
        return Ok(false);
    };
    if raw.len() != 74 || raw[2..10] != key_id[..] || !(&raw[..2] == b"ED" || &raw[..2] == b"Ed") {
        return Ok(false);
    }
    if !lines[2].starts_with("trusted") {
        return Ok(false);
    }
    let message = if &raw[..2] == b"ED" {
        crypto::blake2b(data, 64)
    } else {
        data.to_vec()
    };
    Ok(ed25519::verify(&public, &message, &raw[10..])
        && ed25519::verify(&public, &[&raw[10..], comment.as_bytes()].concat(), &global))
}

// --- the APT key (GnuPG) -------------------------------------------------------------------------------------------

/// `shutil.which(name)`: the program on PATH (on Windows with the endings of PATHEXT).
pub fn which(name: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    let endings: Vec<String> = if cfg!(windows) {
        let ext = std::env::var("PATHEXT").unwrap_or_else(|_| ".COM;.EXE;.BAT;.CMD".into());
        let mut all = vec![String::new()];
        all.extend(ext.split(';').filter(|e| !e.is_empty()).map(str::to_string));
        all
    } else {
        vec![String::new()]
    };
    for folder in std::env::split_paths(&path) {
        for ending in &endings {
            let candidate = folder.join(format!("{name}{ending}"));
            if candidate.is_file() && (cfg!(windows) || is_executable(&candidate)) {
                return Some(candidate);
            }
        }
    }
    None
}

#[cfg(unix)]
fn is_executable(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(path).is_ok_and(|m| m.permissions().mode() & 0o111 != 0)
}

#[cfg(not(unix))]
fn is_executable(_: &Path) -> bool {
    true
}

/// True for the GnuPG of Git for Windows: a POSIX program, to which C:/x is a relative path.
fn posix_gpg() -> bool {
    static FOUND: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *FOUND.get_or_init(|| {
        cfg!(windows) && which("gpg").is_some_and(|gpg| gpg.parent().is_some_and(|p| p.join("msys-2.0.dll").is_file()))
    })
}

/// A path as the gpg found takes it: /c/x for Git's GnuPG, the path itself for any other.
pub fn gnupg_path(path: &Path) -> String {
    let absolute = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
    let text = python::path_text(&absolute).replace('\\', "/");
    let b = text.as_bytes();
    if posix_gpg() && b.len() > 2 && b[1] == b':' {
        return format!("/{}{}", text[..1].to_lowercase(), &text[2..]);
    }
    text
}

fn exit_code(output: &Output) -> i32 {
    if let Some(code) = output.status.code() {
        return code;
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::ExitStatusExt;
        if let Some(signal) = output.status.signal() {
            return -signal;
        }
    }
    -1
}

/// gpg on `home` only, never the person's own keyring; keys there have no passphrase (the backup has one).
pub fn gpg(home: &Path, args: &[&str], data: Option<&[u8]>) -> Result<Output> {
    if gnupg_path(home).chars().count() + LONGEST_SOCKET.len() > 107 {
        return refused(format!(
            "the path of {} is too long for GnuPG's sockets; use a folder nearer the top of its drive",
            shown(home)
        ));
    }
    let mut command = Command::new("gpg");
    command
        .args([
            "--homedir",
            &gnupg_path(home),
            "--batch",
            "--no-tty",
            "--pinentry-mode",
            "loopback",
        ])
        .args(["--passphrase", ""])
        .args(args)
        .stdin(if data.is_some() { Stdio::piped() } else { Stdio::null() })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    // no gpg: subprocess's FileNotFoundError, which the Python tool did not catch
    let mut child = command
        .spawn()
        .map_err(|error| CeremonyError::crash(thoron_common::python::spawn_error(&error, "gpg").to_string()))?;
    if let Some(data) = data {
        if let Some(mut input) = child.stdin.take() {
            let _ = input.write_all(data);
        }
    }
    let done = child
        .wait_with_output()
        .map_err(|error| CeremonyError(format!("gpg: {error}")))?;
    if !done.status.success() {
        let said = String::from_utf8_lossy(&done.stderr);
        let said: Vec<char> = py_strip(&said).chars().collect();
        let tail: String = said[said.len().saturating_sub(300)..].iter().collect();
        return refused(format!(
            "gpg {} stopped with {}: {tail}",
            args.first().unwrap_or(&""),
            exit_code(&done)
        ));
    }
    Ok(done)
}

pub fn stop_agent(home: &Path) {
    if home.is_dir() && which("gpgconf").is_some() {
        let _ = Command::new("gpgconf")
            .args(["--homedir", &gnupg_path(home), "--kill", "all"])
            .stdin(Stdio::null())
            .output();
    }
}

fn colons(home: &Path, secret: bool) -> Result<Vec<Vec<String>>> {
    let which = if secret { "--list-secret-keys" } else { "--list-keys" };
    let listed = gpg(home, &["--with-colons", "--fingerprint", "--fingerprint", which], None)?;
    Ok(py_splitlines(&String::from_utf8_lossy(&listed.stdout))
        .iter()
        .map(|line| line.split(':').map(str::to_string).collect())
        .collect())
}

pub fn apt_fingerprint(home: &Path) -> Result<String> {
    let rows = colons(home, false)?;
    let primaries: Vec<usize> = (0..rows.len()).filter(|i| rows[*i][0] == "pub").collect();
    if primaries.len() != 1 {
        return refused(format!("the APT GnuPG home holds {} keys, not one", primaries.len()));
    }
    rows[primaries[0]..]
        .iter()
        .find(|row| row[0] == "fpr")
        .and_then(|row| row.get(9).cloned())
        .ok_or_else(|| CeremonyError("the APT key has no fingerprint".into()))
}

fn secret_primary(home: &Path) -> Result<Vec<String>> {
    colons(home, true)?
        .into_iter()
        .find(|row| row[0] == "sec")
        .ok_or_else(|| CeremonyError("the APT GnuPG home holds no secret key".into()))
}

/// The APT key: made, checked and unlocked with GnuPG (the tests stand in for it where GnuPG is not run).
pub trait Apt {
    /// The APT key in a new GnuPG home: an Ed25519 root that only certifies and an Ed25519 signing subkey, neither
    /// expiring (a date that passes would cut every copy off from its updates; a lost subkey is revoked by the
    /// root). `when` is the creation time written into the key: midnight UTC of the day, so the key tells no hour.
    fn make(&self, home: &Path, public: &Path, when: i64) -> Result<String>;
    /// The APT key signs and a GnuPG home holding only the published keyring verifies the signature as made by a
    /// subkey of `fingerprint`; with `root_needed` the root's secret and its revocation certificate are there too.
    fn check(&self, home: &Path, keyring: &Path, fingerprint: &str, root_needed: bool) -> Result<String>;
    /// Only the signing subkey (and the root's public part) into a new GnuPG home: the root stays offline.
    fn unlock(&self, source: &Path, target: &Path, fingerprint: &str) -> Result<()>;
    fn stop_agent(&self, home: &Path);
}

/// The APT key in GnuPG, run for real.
pub struct Gpg;

impl Apt for Gpg {
    fn make(&self, home: &Path, public: &Path, when: i64) -> Result<String> {
        make_private_dir(home).map_err(|error| os(&error, home))?;
        let clock = format!("{when}!");
        gpg(
            home,
            &[
                "--faked-system-time",
                &clock,
                "--quick-gen-key",
                APT_NAME,
                "ed25519",
                "cert",
                "never",
            ],
            None,
        )?;
        let fingerprint = apt_fingerprint(home)?;
        gpg(
            home,
            &[
                "--faked-system-time",
                &clock,
                "--quick-add-key",
                &fingerprint,
                "ed25519",
                "sign",
                "never",
            ],
            None,
        )?;
        let exported = gpg(home, &["--export", &fingerprint], None)?.stdout;
        let keyring = public.join(KEYRING);
        std::fs::write(&keyring, exported).map_err(|error| os(&error, &keyring))?;
        stop_agent(home);
        Ok(fingerprint)
    }

    fn check(&self, home: &Path, keyring: &Path, fingerprint: &str, root_needed: bool) -> Result<String> {
        // short: GnuPG's sockets go in it
        let work = temp_folder("tv-").map_err(|error| CeremonyError(error.to_string()))?;
        let status = (|| {
            let message = work.join("message");
            std::fs::write(&message, TEST_MESSAGE).map_err(|error| os(&error, &message))?;
            let signature = gnupg_path(&work.join("message.sig"));
            gpg(
                home,
                &[
                    "--local-user",
                    fingerprint,
                    "--digest-algo",
                    "SHA512",
                    "--detach-sign",
                    "--output",
                    &signature,
                    &gnupg_path(&message),
                ],
                None,
            )?;
            let verifier = work.join("v");
            make_private_dir(&verifier).map_err(|error| os(&error, &verifier))?;
            let checked = gpg(&verifier, &["--import", &gnupg_path(keyring)], None).and_then(|_| {
                gpg(
                    &verifier,
                    &["--status-fd", "1", "--verify", &signature, &gnupg_path(&message)],
                    None,
                )
            });
            stop_agent(&verifier);
            checked
        })();
        let _ = std::fs::remove_dir_all(&work);
        let status = status?;
        let text = String::from_utf8_lossy(&status.stdout).into_owned();
        let valid: Vec<Vec<&str>> = py_splitlines(&text)
            .into_iter()
            .filter(|line| line.starts_with("[GNUPG:] VALIDSIG "))
            .map(|line| line.split_whitespace().collect())
            .collect();
        if valid.is_empty() || valid[0].last() != Some(&fingerprint) {
            return refused("the APT key's signature does not verify under the published keyring");
        }
        if valid[0].get(2) == Some(&fingerprint) {
            return refused("the APT signature was made by the root; the signing subkey must make it");
        }
        if root_needed {
            let primary = secret_primary(home)?;
            if primary.len() > 14 && primary[14] == "#" {
                return refused("the backup holds no secret APT root (only its stub)");
            }
            if !home
                .join("openpgp-revocs.d")
                .join(format!("{fingerprint}.rev"))
                .is_file()
            {
                return refused("the APT root's revocation certificate is missing");
            }
        }
        Ok(format!(
            "APT key {fingerprint}: its signing subkey signs, the published keyring verifies"
        ))
    }

    fn unlock(&self, source: &Path, target: &Path, fingerprint: &str) -> Result<()> {
        let subkeys = gpg(source, &["--export-secret-subkeys", fingerprint], None)?.stdout;
        make_private_dir(target).map_err(|error| os(&error, target))?;
        gpg(target, &["--import"], Some(&subkeys))?;
        let primary = secret_primary(target)?;
        if primary.len() <= 14 || primary[14] != "#" {
            return refused("the unlocked APT home would hold the root's secret; nothing was unlocked");
        }
        stop_agent(target);
        Ok(())
    }

    fn stop_agent(&self, home: &Path) {
        stop_agent(home);
    }
}

// --- making and checking the keys ----------------------------------------------------------------------------------

/// Midnight UTC of the day of `now` (the clock when None), in seconds since 1970.
pub fn midnight_utc(now: Option<f64>) -> i64 {
    let now = now.unwrap_or_else(|| {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs_f64())
            .unwrap_or(0.0)
    });
    (now.floor() as i64).div_euclid(86400) * 86400
}

/// `time.strftime("%Y-%m-%d", time.gmtime(seconds))`.
fn day_text(seconds: i64) -> String {
    let full = thoron_update_manifest::format_time(seconds).unwrap_or_default();
    full.get(..10).unwrap_or("").to_string()
}

/// scrypt's settings for the backup's key.
#[derive(Clone, Copy, Debug)]
pub struct Scrypt {
    pub n: u64,
    pub r: usize,
    pub p: usize,
}

/// 256 MiB and about a second for each guess.
pub const SCRYPT: Scrypt = Scrypt { n: 1 << 18, r: 8, p: 1 };

/// The ceremony with its APT key and scrypt settings (the tests give a stand-in and quicker settings).
pub struct Ceremony<'a> {
    pub apt: &'a dyn Apt,
    pub scrypt: Scrypt,
}

/// The ceremony as it runs: GnuPG and the backup's own settings.
pub fn real() -> Ceremony<'static> {
    Ceremony {
        apt: &Gpg,
        scrypt: SCRYPT,
    }
}

/// A field of PUBLIC-KEYS.json as text ("" when it is not there).
pub fn field(info: &Value, name: &str) -> String {
    info.get(name).and_then(Value::as_str).unwrap_or("").to_string()
}

fn write_lf(path: &Path, text: &str) -> Result<()> {
    std::fs::write(path, text).map_err(|error| os(&error, path))
}

impl Ceremony<'_> {
    /// Every key into `out` (new or empty), the public halves into out/public; returns PUBLIC-KEYS.json.
    pub fn make(&self, out: &Path, offline: bool, now: Option<f64>) -> Result<Value> {
        new_folder(out)?;
        let public = out.join(PUBLIC);
        std::fs::create_dir(&public).map_err(|error| os(&error, &public))?;
        let made = self.make_in(out, &public, offline, now);
        if made.is_err() {
            self.apt.stop_agent(&out.join(APT_HOME));
            wipe(out);
        }
        made
    }

    fn make_in(&self, out: &Path, public: &Path, offline: bool, now: Option<f64>) -> Result<Value> {
        let io_error = |error: io::Error| CeremonyError(error.to_string());
        let (update_private, update_public) = ed25519_new().map_err(io_error)?;
        let (adblock_private, adblock_public) = ed25519_new().map_err(io_error)?;
        for (name, private) in [(UPDATE_KEY, &update_private), (ADBLOCK_KEY, &adblock_private)] {
            let path = out.join(name);
            write_text_native(&path, &format!("{}\n", b64(private))).map_err(|error| os(&error, &path))?;
        }
        let (secret, minisign_public) = minisign_new().map_err(io_error)?;
        write_lf(&out.join(MINISIGN_KEY), &secret)?;
        write_lf(&public.join(MINISIGN_PUB), &minisign_public)?;
        let when = midnight_utc(now);
        let fingerprint = self.apt.make(&out.join(APT_HOME), public, when)?;
        let keyring = public.join(KEYRING);
        let keyring_bytes = std::fs::read(&keyring).map_err(|error| os(&error, &keyring))?;
        let info = Value::map([
            ("format", Value::from(1)),
            ("made", Value::from(day_text(when))),
            ("made_offline", Value::Bool(offline)),
            ("update_manifest", Value::from(b64(&update_public))),
            ("adblock_resources", Value::from(b64(&adblock_public))),
            ("minisign", Value::from(py_splitlines(&minisign_public)[1])),
            ("apt_fingerprint", Value::from(fingerprint)),
            (
                "apt_keyring_sha256",
                Value::from(sha256::hex(&sha256::digest(&keyring_bytes))),
            ),
        ]);
        let text = pyjson::dumps(&info, pyjson::Style::default().indent(2));
        write_lf(&public.join(PUBLIC_JSON), &format!("{text}\n"))?;
        self.check_keys(out, public, true)?;
        Ok(info)
    }

    /// Each key in `keys` signs, and the public halves in `public` verify; the error names the first that does not.
    pub fn check_keys(&self, keys: &Path, public: &Path, root_needed: bool) -> Result<Vec<String>> {
        let info = read_public(public)?;
        let mut found = Vec::new();
        for (name, which) in [(UPDATE_KEY, "update_manifest"), (ADBLOCK_KEY, "adblock_resources")] {
            let published = b64decode_or_crash(&field(&info, which))?;
            if !thoron_update_manifest::usable_key(&published) {
                return refused(format!("the published {which} key is no usable key"));
            }
            let private = thoron_update_manifest::read_private_key(&keys.join(name))
                .map_err(|error| CeremonyError(format!("{name}: {error}")))?;
            if !ed25519_signs(&private, &published) {
                return refused(format!("{name} does not belong to the published {which} key"));
            }
            found.push(format!("{name}: signs, the published key verifies"));
        }
        let Ok(secret) = read_ascii_or_crash(&keys.join(MINISIGN_KEY))? else {
            return refused(format!("{MINISIGN_KEY} is missing"));
        };
        let minisign_pub = public.join(MINISIGN_PUB);
        let minisign_public = read_ascii_or_crash(&minisign_pub)?.map_err(|error| open_crash(&error, &minisign_pub))?;
        let signature = minisign_sign(&secret, TEST_MESSAGE, "thoron key ceremony")?;
        if !minisign_verifies(&minisign_public, TEST_MESSAGE, &signature)? {
            return refused(format!("{MINISIGN_KEY} does not belong to the published minisign key"));
        }
        if which("minisign").is_some() {
            let work = temp_folder("thoron-minisign-check-").map_err(|error| CeremonyError(error.to_string()))?;
            let written = [
                ("m", TEST_MESSAGE.to_vec()),
                ("m.minisig", signature.clone().into_bytes()),
                ("k.pub", minisign_public.clone().into_bytes()),
            ]
            .iter()
            .all(|(name, content)| std::fs::write(work.join(name), content).is_ok());
            let done = Command::new("minisign")
                .arg("-V")
                .arg("-q")
                .arg("-p")
                .arg(work.join("k.pub"))
                .arg("-m")
                .arg(work.join("m"))
                .stdin(Stdio::null())
                .output();
            let _ = std::fs::remove_dir_all(&work);
            if !written || !done.is_ok_and(|d| d.status.success()) {
                return refused("minisign itself does not verify the minisign key's signature");
            }
            found.push(format!(
                "{MINISIGN_KEY}: signs, the published key verifies (minisign itself too)"
            ));
        } else {
            found.push(format!("{MINISIGN_KEY}: signs, the published key verifies"));
        }
        let keyring =
            public_keyring(public).ok_or_else(|| CeremonyError(format!("{KEYRING} (or {ARMORED}) is missing")))?;
        found.push(self.apt.check(
            &keys.join(APT_HOME),
            &keyring,
            &field(&info, "apt_fingerprint"),
            root_needed,
        )?);
        Ok(found)
    }

    /// The encrypted backup of `files`: the header (scrypt's settings, its salt and the nonce) in the clear and
    /// authenticated, then the zip of the files under AES-256-GCM.
    pub fn seal(&self, files: &[(String, Vec<u8>)], passphrase: &str) -> Result<Vec<u8>> {
        self.seal_packed(&zip::pack(files), passphrase)
    }

    fn seal_packed(&self, packed: &[u8], passphrase: &str) -> Result<Vec<u8>> {
        let mut salt = [0u8; 16];
        let mut nonce = [0u8; 12];
        random::fill(&mut salt).map_err(|error| CeremonyError(error.to_string()))?;
        random::fill(&mut nonce).map_err(|error| CeremonyError(error.to_string()))?;
        self.seal_with(packed, passphrase, &salt, &nonce)
    }

    /// The backup of the zip `packed` with the salt and nonce given (the tests give fixed ones).
    pub fn seal_with(&self, packed: &[u8], passphrase: &str, salt: &[u8; 16], nonce: &[u8; 12]) -> Result<Vec<u8>> {
        let (salt, nonce) = (*salt, *nonce);
        let s = self.scrypt;
        let header = Value::map([
            ("n", Value::from(s.n as i64)),
            ("r", Value::from(s.r as i64)),
            ("p", Value::from(s.p as i64)),
            ("format", Value::from(1)),
            ("kdf", Value::from("scrypt")),
            ("cipher", Value::from("AES-256-GCM")),
            ("salt", Value::from(b64(&salt))),
            ("nonce", Value::from(b64(&nonce))),
        ]);
        let style = pyjson::Style::default().sort_keys(true);
        let head = [MAGIC, pyjson::dumps(&header, style).as_bytes(), b"\n"].concat();
        let mut key = backup_key(passphrase, &salt, s)?;
        let sealed = [head.clone(), crypto::aes_gcm_encrypt(&key, &nonce, packed, &head)].concat();
        key.fill(0);
        std::hint::black_box(&key);
        Ok(sealed)
    }

    /// Checks the keys, writes the encrypted backup (never over a file) and reads it back.
    pub fn backup(&self, keys: &Path, out: &Path, passphrase: &str) -> Result<Vec<String>> {
        self.apt.stop_agent(&keys.join(APT_HOME));
        let found = self.check_keys(keys, &keys.join(PUBLIC), true)?;
        self.apt.stop_agent(&keys.join(APT_HOME));
        let files = folder_files(keys);
        let sealed = self.seal(&files, passphrase)?;
        let written = std::fs::OpenOptions::new().write(true).create_new(true).open(out);
        let mut file = match written {
            Ok(file) => file,
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
                return refused(format!("{} exists; a backup is never written over a file", shown(out)))
            }
            Err(error) => return Err(os(&error, out)),
        };
        file.write_all(&sealed)
            .and_then(|_| file.flush())
            .and_then(|_| file.sync_all())
            .map_err(|error| os(&error, out))?;
        drop(file);
        let back = std::fs::read(out).map_err(|error| os(&error, out))?;
        if as_map(&opened(&back, passphrase)?) != as_map(&files) {
            return refused(format!("{} does not read back as written", shown(out)));
        }
        Ok(found)
    }

    /// The backup decrypts, and every key in it signs what the published public halves verify.
    pub fn restore_test(&self, backup_file: &Path, public: &Path, passphrase: &str) -> Result<Vec<String>> {
        let files = opened(&read_backup(backup_file)?, passphrase)?;
        // short: GnuPG's sockets go in it
        let work = temp_folder("tk-").map_err(|error| CeremonyError(error.to_string()))?;
        let checked = write_files(&files, &work).and_then(|_| self.check_keys(&work, public, true));
        self.apt.stop_agent(&work.join(APT_HOME));
        wipe(&work);
        checked
    }

    /// The keys a release signs with into `out`: the two Ed25519 keys, minisign's, and a GnuPG home with only the
    /// APT signing subkey. Checked before it is handed over.
    pub fn unlock(&self, backup_file: &Path, out: &Path, passphrase: &str) -> Result<Value> {
        let files = opened(&read_backup(backup_file)?, passphrase)?;
        new_folder(out)?;
        let work = temp_folder("tk-").map_err(|error| CeremonyError(error.to_string()))?;
        let unlocked = (|| {
            write_files(&files, &work)?;
            let info = read_public(&work.join(PUBLIC))?;
            for name in [UPDATE_KEY, ADBLOCK_KEY, MINISIGN_KEY] {
                std::fs::copy(work.join(name), out.join(name)).map_err(|error| os(&error, &work.join(name)))?;
            }
            copy_tree(&work.join(PUBLIC), &out.join(PUBLIC))?;
            self.apt.unlock(
                &work.join(APT_HOME),
                &out.join(APT_HOME),
                &field(&info, "apt_fingerprint"),
            )?;
            self.check_keys(out, &out.join(PUBLIC), false)?;
            Ok(info)
        })();
        if unlocked.is_err() {
            self.apt.stop_agent(&out.join(APT_HOME));
            wipe(out);
        }
        self.apt.stop_agent(&work.join(APT_HOME));
        wipe(&work);
        unlocked
    }

    /// Deletes a folder `make` or `unlock` wrote, and nothing else.
    pub fn lock(&self, keys: &Path) -> Result<()> {
        if !keys.is_dir() {
            return refused(format!("{} is not a folder", shown(keys)));
        }
        let names: Vec<String> = std::fs::read_dir(keys)
            .map_err(|error| os(&error, keys))?
            .flatten()
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .collect();
        let ours = !names.is_empty()
            && names.iter().all(|name| TOP.contains(&name.as_str()))
            && names
                .iter()
                .any(|name| [UPDATE_KEY, MINISIGN_KEY, APT_HOME].contains(&name.as_str()));
        if !ours {
            return refused(format!(
                "{} is not a key folder this tool wrote; nothing was deleted",
                shown(keys)
            ));
        }
        self.apt.stop_agent(&keys.join(APT_HOME));
        wipe(keys);
        Ok(())
    }
}

fn as_map(files: &[(String, Vec<u8>)]) -> BTreeMap<&str, &[u8]> {
    files
        .iter()
        .map(|(name, content)| (name.as_str(), content.as_slice()))
        .collect()
}

fn copy_tree(from: &Path, to: &Path) -> Result<()> {
    std::fs::create_dir(to).map_err(|error| os(&error, to))?;
    let entries = std::fs::read_dir(from).map_err(|error| os(&error, from))?;
    for entry in entries.flatten() {
        let (source, target) = (entry.path(), to.join(entry.file_name()));
        if entry.file_type().is_ok_and(|t| t.is_dir()) {
            copy_tree(&source, &target)?;
        } else {
            std::fs::copy(&source, &target).map_err(|error| os(&error, &source))?;
        }
    }
    Ok(())
}

/// The key of a backup: scrypt over the passphrase in its NFC form, in UTF-8.
fn backup_key(passphrase: &str, salt: &[u8], s: Scrypt) -> Result<[u8; 32]> {
    let nfc = icu_normalizer::ComposingNormalizerBorrowed::new_nfc().normalize(passphrase);
    let mut derived = crypto::scrypt(nfc.as_bytes(), salt, s.n, s.r, s.p, 32).map_err(CeremonyError)?;
    let mut key = [0u8; 32];
    key.copy_from_slice(&derived);
    derived.fill(0);
    Ok(key)
}

pub fn read_public(public: &Path) -> Result<Value> {
    let path = public.join(PUBLIC_JSON);
    let text = std::fs::read(&path)
        .map_err(|error| CeremonyError(format!("{}: {}", shown(&path), python::os_error(&error, &path))))?;
    let text = match std::str::from_utf8(&text) {
        Ok(text) => thoron_common::python::universal_newlines(text),
        Err(error) => {
            let reason = thoron_common::python::utf8_error(&text, error);
            return refused(format!("{}: {reason}", shown(&path)));
        }
    };
    let info = pyjson::loads(&text).map_err(|error| CeremonyError(format!("{}: {error}", shown(&path))))?;
    if !info.is_map() {
        // info.get() of what is not a dict
        return Err(CeremonyError::crash(format!(
            "AttributeError: '{}' object has no attribute 'get'",
            info.type_name()
        )));
    }
    for name in [
        "update_manifest",
        "adblock_resources",
        "minisign",
        "apt_fingerprint",
        "apt_keyring_sha256",
    ] {
        if !matches!(info.get(name), Some(Value::Str(_))) {
            return refused(format!("{PUBLIC_JSON} has no {name}"));
        }
    }
    let matches = match public_keyring(public) {
        Some(keyring) => sha256::hex(&sha256::digest(&keyring_bytes(&keyring)?)) == field(&info, "apt_keyring_sha256"),
        None => false,
    };
    if !matches {
        return refused(format!(
            "{KEYRING} (or {ARMORED}) is missing or is not the one {PUBLIC_JSON} names"
        ));
    }
    let Ok(minisign_public) = read_ascii_or_crash(&public.join(MINISIGN_PUB))? else {
        return refused(format!("{MINISIGN_PUB} is missing"));
    };
    if py_splitlines(&minisign_public).get(1).copied() != Some(field(&info, "minisign").as_str()) {
        return refused(format!("{MINISIGN_PUB} is not the key {PUBLIC_JSON} names"));
    }
    Ok(info)
}

/// The APT keyring of a public folder: as GnuPG exports it, or the same armored (the repository's copy).
pub fn public_keyring(public: &Path) -> Option<PathBuf> {
    [KEYRING, ARMORED]
        .iter()
        .map(|name| public.join(name))
        .find(|path| path.is_file())
}

/// The bytes of an ASCII-armored OpenPGP public key block (RFC 4880, section 6.2).
pub fn dearmor(text: &str) -> Result<Vec<u8>> {
    let lines: Vec<&str> = py_splitlines(py_strip(text)).into_iter().map(py_strip).collect();
    let begin = lines.iter().position(|l| *l == "-----BEGIN PGP PUBLIC KEY BLOCK-----");
    let end = lines.iter().position(|l| *l == "-----END PGP PUBLIC KEY BLOCK-----");
    let (Some(begin), Some(end)) = (begin, end) else {
        return refused(format!("{ARMORED} is not an armored OpenPGP public key"));
    };
    let mut body: &[&str] = if begin < end { &lines[begin + 1..end] } else { &[] };
    if let Some(blank) = body.iter().position(|l| l.is_empty()) {
        body = &body[blank + 1..]; // the armor headers end with an empty line
    }
    let joined: String = body.iter().filter(|l| !l.starts_with('=')).copied().collect();
    base64::decode_text(&joined, true).or_else(|_| refused(format!("{ARMORED} is damaged")))
}

pub fn keyring_bytes(path: &Path) -> Result<Vec<u8>> {
    if path.file_name().is_some_and(|n| n == ARMORED) {
        dearmor(&read_ascii_or_crash(path)?.map_err(|error| open_crash(&error, path))?)
    } else {
        std::fs::read(path).map_err(|error| open_crash(&error, path))
    }
}

// --- the encrypted backup ------------------------------------------------------------------------------------------

/// The files of a key folder by their paths in it; GnuPG's sockets and lock files (which name the computer) are
/// left out.
pub fn folder_files(keys: &Path) -> Vec<(String, Vec<u8>)> {
    let mut files = Vec::new();
    walk(keys, &mut files);
    let mut out = Vec::new();
    for path in files {
        let Ok(meta) = std::fs::symlink_metadata(&path) else {
            continue;
        };
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        if !meta.file_type().is_file() || name.starts_with("S.") || name.starts_with(".#lk") || name.ends_with(".lock")
        {
            continue;
        }
        let Ok(relative) = path.strip_prefix(keys) else {
            continue;
        };
        let parts: Vec<String> = relative.iter().map(|p| p.to_string_lossy().into_owned()).collect();
        if let Ok(content) = std::fs::read(&path) {
            out.push((parts.join("/"), content));
        }
    }
    out
}

/// `int(value)` of a header field as Python reads it: None where Python's int() raises the ValueError or TypeError
/// the tool caught; the crash of the OverflowError it did not catch (an infinite float).
fn py_int(value: &Value) -> Result<Option<i128>> {
    Ok(match value {
        Value::Int(digits) => digits
            .parse()
            .ok()
            .or(Some(if digits.starts_with('-') { i128::MIN } else { i128::MAX })),
        Value::Bool(b) => Some(*b as i128),
        Value::Float(x) if x.is_infinite() => {
            return Err(CeremonyError::crash(
                "OverflowError: cannot convert float infinity to integer",
            ))
        }
        Value::Float(x) if x.is_nan() => None,
        Value::Float(x) => Some(x.trunc() as i128),
        Value::Str(text) => text.as_str().and_then(thoron_common::python::int),
        _ => None,
    })
}

/// Python's `value == 1` for what JSON gives: 1, 1.0 and true are equal to it.
fn equals_one(value: Option<&Value>) -> bool {
    match value {
        Some(Value::Int(digits)) => digits == "1",
        Some(Value::Bool(b)) => *b,
        Some(Value::Float(x)) => *x == 1.0,
        _ => false,
    }
}

/// The files of a backup, by their paths in the folder.
pub fn opened(sealed: &[u8], passphrase: &str) -> Result<Vec<(String, Vec<u8>)>> {
    let near = &sealed[MAGIC.len().min(sealed.len())..(MAGIC.len() + 1024).min(sealed.len())];
    if !sealed.starts_with(MAGIC) || !near.contains(&b'\n') {
        return refused("not a Thoron key backup");
    }
    let end = MAGIC.len() + near.iter().position(|b| *b == b'\n').unwrap_or(0) + 1;
    let damaged = || CeremonyError("the backup's header is damaged".into());
    // json.loads() of the bytes: UTF-8, or what a byte order mark names
    let header = pyjson::loads_bytes(&sealed[MAGIC.len()..end]).map_err(|_| damaged())?;
    if !header.is_map() {
        return Err(damaged());
    }
    // base64.b64decode() of a str: only ASCII, and what is not base64 left out
    let decode = |name: &str| match header.get(name) {
        Some(Value::Str(text)) => text
            .as_str()
            .filter(|text| text.is_ascii())
            .and_then(|text| base64::decode_text(text, false).ok()),
        _ => None,
    };
    let salt = decode("salt").ok_or_else(damaged)?;
    let nonce = decode("nonce").ok_or_else(damaged)?;
    let number = |name: &str| match header.get(name) {
        Some(value) => py_int(value)?.ok_or_else(damaged),
        None => Err(damaged()),
    };
    let (n, r, p) = (number("n")?, number("r")?, number("p")?);
    let known = equals_one(header.get("format"))
        && header.get("kdf").and_then(Value::as_str) == Some("scrypt")
        && header.get("cipher").and_then(Value::as_str) == Some("AES-256-GCM")
        && (14..=20).any(|e| n == 1 << e)
        && (r, p) == (8, 1)
        && salt.len() == 16
        && nonce.len() == 12;
    if !known {
        return refused("the backup's header names settings this tool does not use");
    }
    let nonce: [u8; 12] = nonce.try_into().map_err(|_| damaged())?;
    let mut key = backup_key(
        passphrase,
        &salt,
        Scrypt {
            n: n as u64,
            r: 8,
            p: 1,
        },
    )?;
    let packed = crypto::aes_gcm_decrypt(&key, &nonce, &sealed[end..], &sealed[..end]);
    key.fill(0);
    std::hint::black_box(&key);
    let Some(packed) = packed else {
        return refused("the passphrase is wrong, or the backup was changed or damaged");
    };
    let mut files: Vec<(String, Vec<u8>)> = Vec::new();
    for entry in zip::entries(&packed).map_err(CeremonyError)? {
        let name = &entry.filename;
        let parts: Vec<&str> = name.split('/').collect();
        let unexpected = entry.is_dir()
            || name.starts_with('/')
            || name.contains('\\')
            || parts.contains(&"..")
            || !TOP.contains(&parts[0])
            || name.contains(':');
        if unexpected {
            return refused(format!(
                "the backup holds an unexpected path: {}",
                thoron_common::python::repr(name)
            ));
        }
        let content = zip::read(&packed, &entry).map_err(CeremonyError)?;
        match files.iter_mut().find(|(known, _)| known == name) {
            Some(slot) => slot.1 = content,
            None => files.push((name.clone(), content)),
        }
    }
    Ok(files)
}

pub fn write_files(files: &[(String, Vec<u8>)], keys: &Path) -> Result<()> {
    for (name, content) in files {
        let mut path = keys.to_path_buf();
        for part in name.split('/').filter(|p| !p.is_empty()) {
            path.push(part);
        }
        if let Some(parent) = path.parent() {
            let mut builder = std::fs::DirBuilder::new();
            builder.recursive(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::DirBuilderExt;
                builder.mode(0o700);
            }
            builder.create(parent).map_err(|error| os(&error, parent))?;
        }
        std::fs::write(&path, content).map_err(|error| os(&error, &path))?;
    }
    Ok(())
}

fn read_backup(path: &Path) -> Result<Vec<u8>> {
    // path.stat(): an os function's error, [WinError 2] on Windows
    let meta = std::fs::metadata(path).map_err(|error| {
        let said = thoron_common::python::os_error(&error, &shown(path)).message;
        CeremonyError(format!("{}: {said}", shown(path)))
    })?;
    if meta.len() > MAX_BACKUP {
        return refused(format!("{} is too large to be a key backup", shown(path)));
    }
    std::fs::read(path).map_err(|error| CeremonyError(format!("{}: {}", shown(path), python::os_error(&error, path))))
}

pub fn where_they_go(info: &Value) -> Vec<String> {
    let update = field(info, "update_manifest");
    let adblock = field(info, "adblock_resources");
    let mut lines = vec![
        format!("update manifest key (base64): {update}"),
        format!("    GN: thoron_update_public_key = \"{update}\" and thoron-release release --manifest-public-key"),
        format!("Thoron adblock resources key (base64): {adblock}"),
        format!("    GN: thoron_adblock_resources_public_key = \"{adblock}\" and thoron-release release --adblock-public-key"),
        format!(
            "minisign public key: {}   (README, release notes: minisign -Vm SHA256SUMS -P <key>)",
            field(info, "minisign")
        ),
        format!(
            "APT key fingerprint: {}   (README; {KEYRING} beside the APT repository)",
            field(info, "apt_fingerprint")
        ),
    ];
    if !info.get("made_offline").is_some_and(Value::truthy) {
        lines.insert(
            0,
            "TEST KEYS: made on a computer with a network; never build them into a release".into(),
        );
    }
    lines
}

#[cfg(test)]
mod tests;
