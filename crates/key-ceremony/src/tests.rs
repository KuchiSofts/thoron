// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The key ceremony (ROADMAP P2.11): minisign's formats, the offline check, the encrypted backup, the restore test
//! and unlock; then the Sandbox's folders. The tests of tools/release/tests/test_key_ceremony.py and
//! test_key_ceremony_sandbox.py under their names. Every key here is made for a test, in a temporary folder.
//! GnuPG runs for real on Linux; elsewhere a stand-in plays the APT key, as in the Python tests.

use super::*;
use std::cell::RefCell;
use std::sync::atomic::{AtomicUsize, Ordering};

const PASSPHRASE: &str = "correct horse battery staple again";
const FAST: Scrypt = Scrypt { n: 1 << 14, r: 8, p: 1 };

fn real_gpg() -> bool {
    cfg!(unix) && which("gpg").is_some()
}

/// A stand-in APT key where GnuPG is not run: a fixed keyring, its "secret" a file in the home.
struct FakeApt;

impl Apt for FakeApt {
    fn make(&self, home: &Path, public: &Path, _when: i64) -> Result<String> {
        std::fs::create_dir(home).unwrap();
        let mut secret = [0u8; 16];
        random::fill(&mut secret).unwrap();
        std::fs::write(home.join("secret"), secret).unwrap();
        std::fs::write(public.join(KEYRING), [&b"keyring of "[..], &secret].concat()).unwrap();
        Ok("A".repeat(40))
    }

    fn check(&self, home: &Path, keyring: &Path, fingerprint: &str, _root_needed: bool) -> Result<String> {
        let secret = std::fs::read(home.join("secret")).unwrap_or_default();
        if std::fs::read(keyring).unwrap_or_default() != [&b"keyring of "[..], &secret].concat() {
            return refused("the APT key's signature does not verify under the published keyring");
        }
        Ok(format!("APT key {fingerprint}: stand-in"))
    }

    fn unlock(&self, source: &Path, target: &Path, _fingerprint: &str) -> Result<()> {
        copy_tree(source, target)
    }

    fn stop_agent(&self, _home: &Path) {}
}

static FAKE: FakeApt = FakeApt;

/// A folder of its own for one test, removed after it.
struct Case {
    root: PathBuf,
}

impl Case {
    fn new() -> Case {
        static COUNT: AtomicUsize = AtomicUsize::new(0);
        let n = COUNT.fetch_add(1, Ordering::SeqCst);
        let root = std::env::temp_dir().join(format!("kc-test-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        Case { root }
    }

    fn ceremony(&self) -> Ceremony<'static> {
        Ceremony {
            apt: if real_gpg() { &Gpg } else { &FAKE },
            scrypt: FAST,
        }
    }

    fn made(&self, name: &str) -> PathBuf {
        self.ceremony().make(&self.root.join(name), true, None).unwrap();
        self.root.join(name)
    }
}

impl Drop for Case {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn names(folder: &Path) -> Vec<String> {
    let mut found: Vec<String> = std::fs::read_dir(folder)
        .unwrap()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    found.sort();
    found
}

fn top_sorted() -> Vec<String> {
    let mut top: Vec<String> = TOP.iter().map(|s| s.to_string()).collect();
    top.sort();
    top
}

fn error_of<T: std::fmt::Debug>(result: Result<T>) -> String {
    result.unwrap_err().0
}

/// The public folder as the repository holds it: the keyring armored (RFC 4880, CRC-24 included).
fn armored_public(keys: &Path, folder: &Path) -> PathBuf {
    std::fs::create_dir(folder).unwrap();
    for name in [PUBLIC_JSON, MINISIGN_PUB] {
        std::fs::copy(keys.join(PUBLIC).join(name), folder.join(name)).unwrap();
    }
    let raw = std::fs::read(keys.join(PUBLIC).join(KEYRING)).unwrap();
    let mut crc: u32 = 0xB704CE;
    for byte in &raw {
        crc ^= (*byte as u32) << 16;
        for _ in 0..8 {
            crc <<= 1;
            if crc & 0x1000000 != 0 {
                crc ^= 0x1864CFB;
            }
        }
    }
    let body = b64(&raw);
    let lines: Vec<&str> = body
        .as_bytes()
        .chunks(64)
        .map(|c| std::str::from_utf8(c).unwrap())
        .collect();
    let text = format!(
        "-----BEGIN PGP PUBLIC KEY BLOCK-----\n\n{}\n={}\n-----END PGP PUBLIC KEY BLOCK-----\n",
        lines.join("\n"),
        b64(&(crc & 0xFFFFFF).to_be_bytes()[1..])
    );
    write_text_native(&folder.join(ARMORED), &text).unwrap();
    folder.to_path_buf()
}

// --- MinisignTests -------------------------------------------------------------------------------------------------

#[test]
fn test_a_key_signs_and_its_public_key_verifies() {
    let (secret, public) = minisign_new().unwrap();
    let signature = minisign_sign(&secret, b"SHA256SUMS", "timestamp:0").unwrap();
    assert!(minisign_verifies(&public, b"SHA256SUMS", &signature).unwrap());
    assert!(!minisign_verifies(&public, b"SHA256SUMs", &signature).unwrap());
    let (_, other) = minisign_new().unwrap();
    assert!(!minisign_verifies(&other, b"SHA256SUMS", &signature).unwrap());
    let changed = signature.replace("timestamp:0", "timestamp:1");
    assert!(!minisign_verifies(&public, b"SHA256SUMS", &changed).unwrap());
}

#[test]
fn test_the_file_forms_are_minisign_s() {
    let (secret, public) = minisign_new().unwrap();
    let raw_secret = base64::decode_text(py_splitlines(&secret)[1], true).unwrap();
    let raw_public = base64::decode_text(py_splitlines(&public)[1], true).unwrap();
    assert_eq!((raw_secret.len(), &raw_secret[..6]), (158, &b"Ed\0\0B2"[..]));
    assert_eq!((raw_public.len(), &raw_public[..2]), (42, &b"Ed"[..]));
    assert_eq!(raw_secret[54..62], raw_public[2..10]); // the same key id
    assert_eq!(raw_secret[94..126], raw_public[10..]); // libsodium's secret key ends with the public
    assert!(public.starts_with("untrusted comment: minisign public key "));
}

#[test]
fn test_a_damaged_or_encrypted_secret_key_is_refused() {
    let (secret, _) = minisign_new().unwrap();
    let mut raw = base64::decode_text(py_splitlines(&secret)[1], true).unwrap();
    raw[100] ^= 1;
    let text = |raw: &[u8]| format!("c\n{}\n", b64(raw));
    assert!(error_of(minisign_sign(&text(&raw), b"x", "t")).contains("checksum"));
    raw[100] ^= 1;
    raw[2..4].copy_from_slice(b"Sc");
    assert!(error_of(minisign_sign(&text(&raw), b"x", "t")).contains("encrypted by minisign"));
}

// --- PlaceTests ----------------------------------------------------------------------------------------------------

#[test]
fn test_a_route_is_seen_without_sending() {
    let connected = RefCell::new(Vec::new());
    let mut unreachable = |address: SocketAddr| {
        connected.borrow_mut().push(address.ip().to_string());
        Err(io::Error::other("unreachable"))
    };
    assert!(!network_route_with(&mut unreachable));
    assert_eq!(*connected.borrow(), ["192.0.2.1", "2001:db8::1"]);
    assert!(network_route_with(&mut |_| Ok(())));
}

#[test]
fn test_synced_folders_and_repositories_are_refused() {
    let case = Case::new();
    let root = &case.root;
    assert_eq!(private_place_problem(&root.join("keys")), None);
    assert!(private_place_problem(&root.join("Google Drive").join("keys"))
        .unwrap()
        .contains("cloud"));
    assert!(private_place_problem(&root.join("OneDrive - Work").join("keys"))
        .unwrap()
        .contains("cloud"));
    std::fs::create_dir_all(root.join("repo").join(".git")).unwrap();
    let problem = private_place_problem(&root.join("repo").join("sub").join("keys")).unwrap();
    assert!(problem.contains("git repository"), "{problem}");
}

#[test]
fn test_a_gnupg_folder_too_deep_for_its_sockets_is_refused() {
    let deep = std::env::temp_dir().join("d".repeat(90));
    assert!(error_of(gpg(&deep, &["--version"], None)).contains("too long for GnuPG"));
}

#[test]
fn test_the_gpg_creation_time_is_midnight_utc() {
    assert_eq!(midnight_utc(Some(1795375800.5)), 1795305600); // 2026-11-22 19:30:00.5 UTC
}

// --- CeremonyTests -------------------------------------------------------------------------------------------------

#[test]
fn test_make_writes_four_keys_and_their_public_halves() {
    let case = Case::new();
    let keys = case.made("keys");
    assert_eq!(names(&keys), top_sorted());
    let info = read_public(&keys.join(PUBLIC)).unwrap();
    assert_eq!(info.get("made_offline"), Some(&Value::Bool(true)));
    let private = thoron_update_manifest::read_private_key(&keys.join(UPDATE_KEY)).unwrap();
    assert_eq!(
        b64(&thoron_update_manifest::public_key_of(&private)),
        field(&info, "update_manifest")
    );
    assert_ne!(field(&info, "update_manifest"), field(&info, "adblock_resources"));
    let published: Vec<u8> = std::fs::read_dir(keys.join(PUBLIC))
        .unwrap()
        .flatten()
        .flat_map(|e| std::fs::read(e.path()).unwrap())
        .collect();
    let contains = |needle: &[u8]| published.windows(needle.len()).any(|w| w == needle);
    for secret in [UPDATE_KEY, ADBLOCK_KEY] {
        let text = std::fs::read_to_string(keys.join(secret)).unwrap();
        assert!(!contains(text.trim().as_bytes()));
    }
    let minisign = std::fs::read_to_string(keys.join(MINISIGN_KEY)).unwrap();
    assert!(!contains(py_splitlines(&minisign)[1].as_bytes()));
    assert_eq!(
        case.ceremony()
            .check_keys(&keys, &keys.join(PUBLIC), true)
            .unwrap()
            .len(),
        4
    );
    // the key files are as the Python tool wrote them: base64 and the system's line end
    let written = std::fs::read(keys.join(UPDATE_KEY)).unwrap();
    assert!(written.ends_with(if cfg!(windows) { b"=\r\n" } else { b"=\n" }));
}

#[test]
fn test_make_never_writes_into_a_folder_that_holds_something() {
    let case = Case::new();
    let busy = case.root.join("busy");
    std::fs::create_dir(&busy).unwrap();
    std::fs::write(busy.join("note.txt"), "mine").unwrap();
    assert!(error_of(case.ceremony().make(&busy, true, None)).contains("not an empty folder"));
    assert_eq!(std::fs::read_to_string(busy.join("note.txt")).unwrap(), "mine");
}

#[test]
fn test_backup_then_restore_test() {
    let case = Case::new();
    let ceremony = case.ceremony();
    let keys = case.made("keys");
    let sealed = case.root.join("keys.thoronkeys");
    ceremony.backup(&keys, &sealed, PASSPHRASE).unwrap();
    let public = case.root.join("published");
    copy_tree(&keys.join(PUBLIC), &public).unwrap();
    ceremony.lock(&keys).unwrap();
    assert!(!keys.exists());
    assert_eq!(ceremony.restore_test(&sealed, &public, PASSPHRASE).unwrap().len(), 4);
    let again = case.made("again");
    assert!(error_of(ceremony.backup(&again, &sealed, PASSPHRASE)).contains("backup is never written over"));
}

#[test]
fn test_the_backup_holds_no_key_in_the_clear() {
    let case = Case::new();
    let keys = case.made("keys");
    let sealed = case.root.join("keys.thoronkeys");
    case.ceremony().backup(&keys, &sealed, PASSPHRASE).unwrap();
    let raw = std::fs::read(&sealed).unwrap();
    assert!(raw.starts_with(MAGIC));
    let contains = |needle: &[u8]| raw.windows(needle.len()).any(|w| w == needle);
    for name in [UPDATE_KEY, ADBLOCK_KEY] {
        let key = std::fs::read_to_string(keys.join(name)).unwrap();
        assert!(!contains(key.trim().as_bytes()));
        assert!(!contains(&base64::decode_text(key.trim(), true).unwrap()));
    }
    assert!(!contains(b"minisign"));
}

#[test]
fn test_a_wrong_passphrase_or_a_changed_byte_is_refused() {
    let case = Case::new();
    let ceremony = case.ceremony();
    let keys = case.made("keys");
    let sealed = case.root.join("keys.thoronkeys");
    ceremony.backup(&keys, &sealed, PASSPHRASE).unwrap();
    let wrong = format!("{PASSPHRASE}!");
    assert!(error_of(ceremony.restore_test(&sealed, &keys.join(PUBLIC), &wrong)).contains("passphrase is wrong"));
    let mut raw = std::fs::read(&sealed).unwrap();
    let at = raw.len() - 20;
    raw[at] ^= 1;
    std::fs::write(case.root.join("changed"), &raw).unwrap();
    let refused = error_of(ceremony.restore_test(&case.root.join("changed"), &keys.join(PUBLIC), PASSPHRASE));
    assert!(refused.contains("changed or damaged"), "{refused}");
    let header = String::from_utf8_lossy(&std::fs::read(&sealed).unwrap()[..200]).into_owned();
    assert!(header.contains("\"r\": 8"));
    let mut changed = std::fs::read(&sealed).unwrap();
    let at = changed.windows(6).position(|w| w == b"\"r\": 8").unwrap();
    changed[at + 5] = b'9';
    std::fs::write(case.root.join("header"), &changed).unwrap();
    let refused = error_of(ceremony.restore_test(&case.root.join("header"), &keys.join(PUBLIC), PASSPHRASE));
    assert!(refused.contains("settings"), "{refused}");
}

#[test]
fn test_a_backup_of_other_keys_fails_the_restore_test() {
    let case = Case::new();
    let ceremony = case.ceremony();
    let (keys, other) = (case.made("one"), case.made("two"));
    let sealed = case.root.join("one.thoronkeys");
    ceremony.backup(&keys, &sealed, PASSPHRASE).unwrap();
    assert!(ceremony.restore_test(&sealed, &other.join(PUBLIC), PASSPHRASE).is_err());
}

#[test]
fn test_a_path_out_of_the_folder_is_refused() {
    let case = Case::new();
    let packed = zip::pack(&[("../outside.txt".to_string(), b"x".to_vec())]);
    let sealed = case.ceremony().seal_packed(&packed, PASSPHRASE).unwrap();
    assert!(error_of(opened(&sealed, PASSPHRASE)).contains("unexpected path"));
}

#[test]
fn test_unlock_gives_what_a_release_signs_with() {
    let case = Case::new();
    let ceremony = case.ceremony();
    let keys = case.made("keys");
    let sealed = case.root.join("keys.thoronkeys");
    ceremony.backup(&keys, &sealed, PASSPHRASE).unwrap();
    let out = case.root.join("unlocked");
    let info = ceremony.unlock(&sealed, &out, PASSPHRASE).unwrap();
    assert_eq!(names(&out), top_sorted());
    assert_eq!(
        std::fs::read(out.join(MINISIGN_KEY)).unwrap(),
        std::fs::read(keys.join(MINISIGN_KEY)).unwrap()
    );
    let published = read_public(&keys.join(PUBLIC)).unwrap();
    assert_eq!(field(&info, "apt_fingerprint"), field(&published, "apt_fingerprint"));
    ceremony.lock(&out).unwrap();
    assert!(!out.exists());
}

#[test]
fn test_lock_deletes_only_a_key_folder() {
    let case = Case::new();
    let other = case.root.join("photos");
    std::fs::create_dir(&other).unwrap();
    std::fs::write(other.join("a.jpg"), b"x").unwrap();
    assert!(error_of(case.ceremony().lock(&other)).contains("nothing was deleted"));
    assert!(other.join("a.jpg").exists());
}

#[test]
fn test_the_repository_s_armored_keyring_reads_as_the_exported_one() {
    let case = Case::new();
    let keys = case.made("keys");
    let public = armored_public(&keys, &case.root.join("repo-public"));
    assert_eq!(public_keyring(&public).unwrap().file_name().unwrap(), ARMORED);
    assert_eq!(read_public(&public).unwrap(), read_public(&keys.join(PUBLIC)).unwrap());
    write_text_native(&public.join(ARMORED), "not a key\n").unwrap();
    assert!(error_of(read_public(&public)).contains("not an armored"));
}

#[test]
fn test_test_keys_are_marked() {
    let case = Case::new();
    case.ceremony().make(&case.root.join("online"), false, None).unwrap();
    let info = read_public(&case.root.join("online").join(PUBLIC)).unwrap();
    assert!(where_they_go(&info)[0].contains("TEST KEYS"));
    assert!(where_they_go(&info)
        .join("\n")
        .contains("thoron_adblock_resources_public_key"));
}

#[test]
fn test_make_refuses_with_a_network_route() {
    let case = Case::new();
    let target = case.root.join("k").to_string_lossy().into_owned();
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let mut ask = |_: &str| -> io::Result<String> { panic!("nothing is asked") };
    let code = cli::main_with(
        &["make".to_string(), "--out".to_string(), target],
        &mut cli::Env {
            ceremony: case.ceremony(),
            ask: &mut ask,
            network_route: &|| true,
            out: &mut out,
            err: &mut err,
        },
    );
    assert_eq!(code, 1);
    assert!(String::from_utf8(err)
        .unwrap()
        .starts_with("key ceremony: this computer has a network route"));
    assert!(!case.root.join("k").exists());
}

// --- GnuPGTests (Linux with GnuPG) ---------------------------------------------------------------------------------

#[test]
fn test_the_apt_root_only_certifies_and_stays_in_the_backup() {
    if !real_gpg() {
        return; // GnuPG on Linux
    }
    let case = Case::new();
    let ceremony = case.ceremony();
    let keys = case.made("keys");
    let rows = colons(&keys.join(APT_HOME), true).unwrap();
    let own: Vec<(String, String)> = rows
        .iter()
        .filter(|r| r[0] == "sec" || r[0] == "ssb")
        .map(|r| (r[11].chars().filter(char::is_ascii_lowercase).collect(), r[0].clone()))
        .collect();
    assert_eq!(own, [("c".into(), "sec".into()), ("s".into(), "ssb".into())]); // the root only certifies
    let created: Vec<&str> = rows
        .iter()
        .filter(|r| r[0] == "sec" || r[0] == "ssb")
        .map(|r| r[5].as_str())
        .collect();
    let midnight = midnight_utc(None).to_string();
    assert_eq!(created, [midnight.as_str(), midnight.as_str()]);
    let expiry: Vec<&str> = rows
        .iter()
        .filter(|r| r[0] == "sec" || r[0] == "ssb")
        .map(|r| r[6].as_str())
        .collect();
    assert_eq!(expiry, ["", ""]); // no expiry
    let sealed = case.root.join("keys.thoronkeys");
    ceremony.backup(&keys, &sealed, PASSPHRASE).unwrap();
    let out = case.root.join("unlocked");
    ceremony.unlock(&sealed, &out, PASSPHRASE).unwrap();
    let unlocked = colons(&out.join(APT_HOME), true).unwrap();
    let stubs: Vec<&str> = unlocked
        .iter()
        .filter(|r| r[0] == "sec")
        .map(|r| r[14].as_str())
        .collect();
    assert_eq!(stubs, ["#"]); // only the root's stub
    assert!(!out.join(APT_HOME).join("openpgp-revocs.d").exists());
    ceremony.lock(&out).unwrap();
}

#[test]
fn test_the_restore_test_takes_the_repository_s_public_folder() {
    if !real_gpg() {
        return; // GnuPG on Linux
    }
    let case = Case::new();
    let ceremony = case.ceremony();
    let keys = case.made("keys");
    let sealed = case.root.join("keys.thoronkeys");
    ceremony.backup(&keys, &sealed, PASSPHRASE).unwrap();
    let public = armored_public(&keys, &case.root.join("repo-public"));
    assert_eq!(ceremony.restore_test(&sealed, &public, PASSPHRASE).unwrap().len(), 4);
}

#[test]
fn test_apt_repo_signs_with_the_unlocked_subkey() {
    // apt_repo.py signs InRelease; here the unlocked home signs with gpg itself as apt_repo does, and gpgv checks
    if !real_gpg() {
        return; // GnuPG on Linux
    }
    let case = Case::new();
    let ceremony = case.ceremony();
    let keys = case.made("keys");
    let sealed = case.root.join("keys.thoronkeys");
    ceremony.backup(&keys, &sealed, PASSPHRASE).unwrap();
    let out = case.root.join("unlocked");
    let info = ceremony.unlock(&sealed, &out, PASSPHRASE).unwrap();
    let release = case.root.join("Release");
    std::fs::write(&release, b"Origin: Thoron\n").unwrap();
    let detached = case.root.join("Release.gpg");
    gpg(
        &out.join(APT_HOME),
        &[
            "--local-user",
            &field(&info, "apt_fingerprint"),
            "--digest-algo",
            "SHA512",
            "--detach-sign",
            "--output",
            &gnupg_path(&detached),
            &gnupg_path(&release),
        ],
        None,
    )
    .unwrap();
    if which("gpgv").is_some() {
        let done = Command::new("gpgv")
            .arg("--keyring")
            .arg(out.join(PUBLIC).join(KEYRING))
            .arg(&detached)
            .arg(&release)
            .output()
            .unwrap();
        assert!(done.status.success(), "{}", String::from_utf8_lossy(&done.stderr));
    }
    ceremony.lock(&out).unwrap();
}

// --- the backups of the Python tool --------------------------------------------------------------------------------

#[test]
fn a_backup_the_python_tool_made_opens_and_one_made_here_has_its_form() {
    // made by tools/release/key_ceremony.py's seal with scrypt at n = 2^14 (its tests' setting)
    let python = base64::decode_text(
        "VEhPUk9OLUtFWVMKeyJjaXBoZXIiOiAiQUVTLTI1Ni1HQ00iLCAiZm9ybWF0IjogMSwgImtkZiI6ICJzY3J5cHQiLCAibiI6\
         IDE2Mzg0LCAibm9uY2UiOiAiNjBzN3VqK0Joemhad3FtdiIsICJwIjogMSwgInIiOiA4LCAic2FsdCI6ICJMWmU0bzJhd0xJ\
         QTNZUmQxWnpPZHZBPT0ifQqpSeSzEbl4ZQT0O8TkxdZ3VR9A/lRw8BJ7CX0Od1pHGTN8Mm5reABU5A5xZLw8tQkIJF2R2+6v\
         DduL+AnqrOODoR3gK3UzcCO+9HC51oLm0FIy995rat9Ksl232CxFIjlo7OkY7KxAlzQl9lixgf9Xxg1gTroygAG3l8m9H/Oz\
         eX7pVUol//J/f7jkTufZjld5MCqOJXmM3N/CkJ8DOo8o5JdY5F9ARbUuypENKN9ZJizX4lDWJpZ3xoAptMhlbHCj2V8A64Kk\
         iH0fLSBeLZsZ1zftczy/24fpG6GiP0o7+60AZe/a7C0aswvmhPWRsansj4DgW2Oekn3NlCVY+MMwcE3SBCthkj4SUrwcko96\
         Q7C8gyAQb/3GVbxzgs2+RWW6piQVFu4663BkxARpz/srXT+4QOhH22TxUGlRZPsyhDr+4v8alzXqJBkrFSPg/kr7+F0hvJEB\
         DCr03XlmHJjVZWdgo3aXDmAJKW82qnA5kDQtm2pHevpa0s+BaVcAvd5uPd2uJ1/APJQGZyss8c8TblAXnwXN1PcYGENScWjd\
         +lGcoa5E7zLuEbeLEG3vLCombuJqvhW0BKjCrOZn4hcZSrS1//TIWX7T81ebZprs3qwahmDbY2v9/7l7+Z6/i5ipU+Sc0mdv\
         C5xb+sfgyCfF9wHdEYNMP67G+4HozBqKVAHw+w79BwsiBQVYB21AbrM=",
        true,
    )
    .unwrap();
    let files = opened(&python, PASSPHRASE).unwrap();
    let want = vec![
        (
            "update-manifest.key".to_string(),
            b"bm90IGEga2V5LCBhIHRlc3Qgb2YgdGhlIGJhY2t1cCBmb3JtYXQ=\r\n".to_vec(),
        ),
        ("apt-gnupg/private-keys-v1.d/x.key".to_string(), (0..40).collect()),
        (
            "public/PUBLIC-KEYS.json".to_string(),
            b"{\n  \"format\": 1\n}\n".to_vec(),
        ),
    ];
    assert_eq!(files, want);
    assert!(error_of(opened(&python, "correct horse battery staple agaim")).contains("passphrase is wrong"));
    // a passphrase is taken in its NFC form: one typed decomposed opens with the same typed composed
    let decomposed = base64::decode_text(
        "VEhPUk9OLUtFWVMKeyJjaXBoZXIiOiAiQUVTLTI1Ni1HQ00iLCAiZm9ybWF0IjogMSwgImtkZiI6ICJzY3J5cHQiLCAibiI6\
         IDE2Mzg0LCAibm9uY2UiOiAia1B4eDlmb294V1J4TzJlVyIsICJwIjogMSwgInIiOiA4LCAic2FsdCI6ICIzMWpQNW1JV3dn\
         d0hXbHhVUjJ0N0hRPT0ifQov8W41+qsTZpCHOSWK2BPpqekAVOgrN1xrih0Jemn4aXr1tXmEbxcBlk5fA6EpXCV7Vj6RU1Wt\
         jtBFfcJJwqp1w9wXGZDVt6Hd9jrECMSsBzf/AQMSklLdkLiBYr5O1OTocdqA88ae5IAaHv9u2QoPPYSvTKfojjYhTHQsrEo1\
         WS+lHAtMGvgm2rPw",
        true,
    )
    .unwrap();
    let composed = "caf\u{e9} cr\u{e8}me br\u{fb}l\u{e9}e, a test only";
    assert_eq!(
        opened(&decomposed, composed).unwrap(),
        [("minisign.key".to_string(), b"x".to_vec())]
    );
    // the header of a backup made here, in the Python tool's form
    let case = Case::new();
    let sealed = case.ceremony().seal(&want, PASSPHRASE).unwrap();
    let head_end = sealed.iter().skip(MAGIC.len()).position(|b| *b == b'\n').unwrap() + MAGIC.len();
    let head = std::str::from_utf8(&sealed[MAGIC.len()..head_end]).unwrap();
    assert!(head
        .starts_with("{\"cipher\": \"AES-256-GCM\", \"format\": 1, \"kdf\": \"scrypt\", \"n\": 16384, \"nonce\": \""));
    assert!(head.contains("\", \"p\": 1, \"r\": 8, \"salt\": \"") && head.ends_with("==\"}"));
    assert_eq!(opened(&sealed, PASSPHRASE).unwrap(), want);
}

#[test]
fn what_is_no_backup_is_refused_in_the_python_tool_s_words() {
    assert_eq!(error_of(opened(b"PK\x03\x04", PASSPHRASE)), "not a Thoron key backup");
    let header = |text: &str| [MAGIC, text.as_bytes(), b"\nrest"].concat();
    assert_eq!(
        error_of(opened(&header("[1]"), PASSPHRASE)),
        "the backup's header is damaged"
    );
    assert_eq!(
        error_of(opened(&header("{\"salt\": 1}"), PASSPHRASE)),
        "the backup's header is damaged"
    );
    let settings = "{\"cipher\": \"AES-256-GCM\", \"format\": 1, \"kdf\": \"scrypt\", \"n\": 1024, \"nonce\": \
                    \"AAAAAAAAAAAAAAAA\", \"p\": 1, \"r\": 8, \"salt\": \"AAAAAAAAAAAAAAAAAAAAAA==\"}";
    assert_eq!(
        error_of(opened(&header(settings), PASSPHRASE)),
        "the backup's header names settings this tool does not use"
    );
    // n as text and format as true are what Python's int() and == take
    let loose = settings
        .replace("\"n\": 1024", "\"n\": \"16384\"")
        .replace("\"format\": 1", "\"format\": true");
    assert_eq!(
        error_of(opened(&header(&loose), PASSPHRASE)),
        "the passphrase is wrong, or the backup was changed or damaged"
    );
}

// --- the Sandbox (test_key_ceremony_sandbox.py) ----------------------------------------------------------------------

#[test]
fn test_no_network_and_only_the_out_folder_is_writable() {
    let config = sandbox::wsb(
        &[("in", PathBuf::from(r"C:\w\in")), ("git", PathBuf::from(r"C:\git"))],
        Path::new(r"C:\o"),
    );
    assert!(config.contains("<Networking>Disable</Networking>"));
    assert!(config.contains("<ClipboardRedirection>Disable</ClipboardRedirection>"));
    for name in ["in", "git"] {
        assert!(config.contains(&format!(
            "<SandboxFolder>C:\\Ceremony\\{name}</SandboxFolder><ReadOnly>true</ReadOnly>"
        )));
    }
    if cfg!(windows) {
        assert!(config.contains(
            "<HostFolder>C:\\o</HostFolder><SandboxFolder>C:\\Ceremony\\out</SandboxFolder><ReadOnly>false</ReadOnly>"
        ));
    }
    assert_eq!(config.matches("<ReadOnly>false</ReadOnly>").count(), 1);
    assert!(config.contains(r"C:\Ceremony\in\thoron-key-ceremony-sandbox.exe --in-sandbox</Command>"));
}

#[test]
fn test_the_sandbox_gets_the_ceremony_and_a_passphrase_only_when_given() {
    let case = Case::new();
    let program = case.root.join("program.exe");
    std::fs::write(&program, b"MZ the program").unwrap();
    let folders = sandbox::stage(&case.root.join("w"), None, None, &program, PathBuf::from(r"C:\git")).unwrap();
    let inside = &folders[0].1;
    assert_eq!(folders[0].0, "in");
    assert_eq!(std::fs::read(inside.join(sandbox::PROGRAM)).unwrap(), b"MZ the program");
    assert!(!inside.join("passphrase.txt").exists());
    sandbox::stage(
        &case.root.join("t"),
        Some("a test passphrase"),
        None,
        &program,
        PathBuf::from(r"C:\git"),
    )
    .unwrap();
    assert!(case.root.join("t").join("in").join("passphrase.txt").is_file());
}

#[test]
fn test_a_made_passphrase_is_long_random_and_never_written_over() {
    let case = Case::new();
    let file = case.root.join("pass").join("passphrase.txt");
    let made = sandbox::make_passphrase(&file).unwrap();
    assert_eq!(made.len(), 39);
    assert_eq!(made.matches('-').count(), 7);
    assert!(made
        .replace('-', "")
        .chars()
        .all(|c| sandbox::PASSPHRASE_LETTERS.contains(c)));
    assert!(made.replace('-', "").len() as f64 * 4.95 >= 158.0); // bits: 32 letters of 31
    assert_eq!(std::fs::read_to_string(&file).unwrap(), format!("{made}\n"));
    assert_ne!(
        made,
        sandbox::make_passphrase(&case.root.join("pass").join("other.txt")).unwrap()
    );
    assert!(error_of(sandbox::make_passphrase(&file)).contains("never written over"));
    let synced = case.root.join("Google Drive").join("passphrase.txt");
    assert!(error_of(sandbox::make_passphrase(&synced)).contains("the passphrase"));
}

#[test]
fn test_backup_copies_are_checked_and_never_written_over() {
    let case = Case::new();
    let backup = case.root.join("thoron-keys-2026-11-23.thoronkeys");
    std::fs::write(&backup, [MAGIC, &(0..=255).collect::<Vec<u8>>()].concat()).unwrap();
    let copies = sandbox::copy_backup(&backup, &[case.root.join("a"), case.root.join("b")]).unwrap();
    let content = std::fs::read(&backup).unwrap();
    assert!(copies.iter().all(|c| std::fs::read(c).unwrap() == content));
    assert_eq!(copies.len(), 2);
    assert!(error_of(sandbox::copy_backup(&backup, &[case.root.join("a")])).contains("never written over"));
}

#[test]
fn test_a_folder_that_holds_something_is_refused() {
    let case = Case::new();
    std::fs::write(case.root.join("note.txt"), "mine").unwrap();
    let machine = sandbox::Machine {
        sandbox: case.root.join("note.txt"), // a file that is there stands in for Windows Sandbox
        running: &|| false,
    };
    let refused = error_of(sandbox::run(&case.root, 1.0, None, None, &machine));
    assert!(refused.contains("not an empty folder"), "{refused}");
    assert_eq!(std::fs::read_to_string(case.root.join("note.txt")).unwrap(), "mine");
}

#[test]
fn the_ceremony_runs_only_in_a_sandbox_and_times_are_written_as_python_writes_them() {
    assert_eq!(sandbox::g_for_tests(7200.0), "7200");
    assert_eq!(sandbox::g_for_tests(1.5), "1.5");
    assert_eq!(sandbox::g_for_tests(1e7), "1e+07");
    assert_eq!(sandbox::g_for_tests(0.25), "0.25");
    // here (a test, not C:\Ceremony\in as the Sandbox's account) the ceremony refuses and shuts nothing down
    assert_eq!(sandbox::inside(), 1);
}

#[test]
fn python_s_text_helpers() {
    assert_eq!(py_splitlines("a\r\nb\rc\n"), ["a", "b", "c"]);
    assert_eq!(py_splitlines("a\n\nb"), ["a", "", "b"]);
    assert_eq!(py_strip("\u{1f} x \t"), "x");
    assert_eq!(midnight_utc(Some(-0.5)), -86400);
}

// --- byte for byte as tools/release/key_ceremony.py ---------------------------------------------------------------
// Computed by the Python tool with os.urandom and its Ed25519 key given (salt 1..16, nonce 101..112, seed 32..63,
// key id f0 01 02 03 04 05 06 87) and scrypt's n at 2**14.

#[cfg(windows)]
const PY_SEALED: &str = "VEhPUk9OLUtFWVMKeyJjaXBoZXIiOiAiQUVTLTI1Ni1HQ00iLCAiZm9ybWF0IjogMSwgImtkZiI6ICJzY3J5cHQiLCAibiI6IDE2Mzg0LCAibm9uY2UiOiAiWldabmFHbHFhMnh0Ym05dyIsICJwIjogMSwgInIiOiA4LCAic2FsdCI6ICJBUUlEQkFVR0J3Z0pDZ3NNRFE0UEVBPT0ifQokbXWYrpE0R+elAELlRAR5bdWcCfC+evj5BApFa+QLG2HgtQ4/B0M3ViCfoc+v/EOmMlNelZQjA6psDyQLew6TyQ+z1suONyBOauxfkEiMF1yDEOIGE6epgmelfqEG2y0b4+7Aa3H0nrho2X0AucpQnM+EHdvkvCuigPfaRpRBfwhP0DZidv2C//a03nmZ7EX8f31FB/rE5pIsmD1gRrm6lAR/yre/oa0jcnPgotkGqclt+Y8Dhvk2dhI27MA1TfLkfIzePVd0G8RlGT/C9TkVZjFMJzOo4Wi4dKjxATKRlC/Vda0iqXUvGdHdPTrF/bdOmuAo+dMhhnT0Xurbj0MzcWSnNFOtXRf5UNDpoJFwuRiL1N/4sefc+mawTKfE2csve3wpeSGpWh+td/Wk9Fr/tQRHsNnsH/7bdUoFbgCCZfkZ+9vkgH6KCVZwBPz7jx5QfMauVK+mXGNO3PcjVDURlNN1GHPoxM3NrifpB4wXcWTq1I7TyT0eneAgltCO2lEMYj1KiFUf9Wauzk6Tr2oE7LBgb+OVexHV/FBXP+rxWhrUEFtiqz5vWLk904WXP1j8Em1G6H8B32eIeCacxsmzAbsnptOli+hGZaFpDOo22QDl6z8N+ElxdE4nrdrqcDVPxo8c3sZKKbwN1PZQHsatBpYe18qtwAYXpIdpohT730CvK3RwRj9xoXTb/LdXzL9iIxeFtVLvBgTffgC41K0OuRH1WOHwLLYzLNyR+CvY";
#[cfg(windows)]
const PY_SEALED_NFD: &str = "VEhPUk9OLUtFWVMKeyJjaXBoZXIiOiAiQUVTLTI1Ni1HQ00iLCAiZm9ybWF0IjogMSwgImtkZiI6ICJzY3J5cHQiLCAibiI6IDE2Mzg0LCAibm9uY2UiOiAiWldabmFHbHFhMnh0Ym05dyIsICJwIjogMSwgInIiOiA4LCAic2FsdCI6ICJBUUlEQkFVR0J3Z0pDZ3NNRFE0UEVBPT0ifQq0gK/Vyeg9lwEfXWmV1AcbHqXounaeJXOXyEf84KVpxIXunywBpQCzFjW8kONQkrdXBfSOR7yOOKFKzO9kyzt7UVnkhNvav7C3TfBF2hzaLhzZGsmTddBUoUbFuiLs8wcPC82R8IMOnMhq0utx6UG/I8dUe+DK2V5tSddEvVjpe1vMKGqys2DhLH0e0Y09Cj1+3BXrnzvWQv7x/muyVjTeXbmhYpvRfXocYHzrkBmvey0+47UaA2v1R4ExCCwh9gRWIXSI19Ayy3eJ59jS5KOY8IP7hDJJ5ns60XEnPEiKVvio9fy7phlgUs8e4ch5MubhlGjSVPtQ/6q4xnpdE9WbrHDjkQEQPlccUDA2GoPkNQrekuZvH/rKGT97UrDyDibfTQ4obiIQEg/el1ivJu44y5QCF1j14EQeowi1d6jDoaAZwkuQ3n7U/iFQKqtFNj1PB31v8ZngzgATESJZ/sUFimzAUZ/DgClhOaqmJbt+b0Fex9RguvEainhWubwF0nIlPl0LOaihA4WNECpqu5jJfFg7dDwq7+w2fSuS9OCrxHD8aRit9TKHjxrqotZo2HHkg+Bg0RRFvHzTkSk7ZOyznl+gu6LbGAKSk9SLunEepSlxUy8tyKFWWNyfUZCB9Asae/GFBDkI/uFCuAo6pNSsX0NPW9vM9wK3rLrpcX9u79uFvfIsB513y4oLzcl/MsENXk5K+hRiUt0rRJrRSlJb4gBUDobhEM7YSaXKKYrP";

#[cfg(windows)]
fn python_files() -> Vec<(String, Vec<u8>)> {
    vec![
        ("update-manifest.key".into(), b"AAAA\r\n".to_vec()),
        ("public/minisign.pub".into(), b"untrusted comment: x\nRWQ\n".to_vec()),
        ("apt-gnupg/private-keys-v1.d/a.key".into(), [0u8, 0xff].repeat(10)),
        ("minisign.key".into(), Vec::new()),
    ]
}

// The backup the Python made on Windows: its zip says "made on" 0 (Windows); Python's zipfile writes 3 on Linux,
// so these bytes are Windows' as they were Python's.
#[cfg(windows)]
#[test]
fn test_the_backup_is_python_s_byte_for_byte() {
    let ceremony = Ceremony {
        apt: &FakeApt,
        scrypt: FAST,
    };
    let salt: [u8; 16] = std::array::from_fn(|i| i as u8 + 1);
    let nonce: [u8; 12] = std::array::from_fn(|i| i as u8 + 101);
    let packed = zip::pack(&python_files());
    let sealed = ceremony.seal_with(&packed, PASSPHRASE, &salt, &nonce).unwrap();
    assert_eq!(b64(&sealed), PY_SEALED);
    // the passphrase in its NFC form: e and a combining acute accent are one letter
    let nfd = "cafe\u{301} horse battery staple again";
    let sealed = ceremony.seal_with(&packed, nfd, &salt, &nonce).unwrap();
    assert_eq!(b64(&sealed), PY_SEALED_NFD);
    assert_eq!(
        opened(&sealed, "caf\u{e9} horse battery staple again").unwrap(),
        python_files()
    );
    let python = base64::decode_text(PY_SEALED, true).unwrap();
    assert_eq!(opened(&python, PASSPHRASE).unwrap(), python_files());
}

#[test]
fn test_the_minisign_files_are_python_s_byte_for_byte() {
    let seed: [u8; 32] = std::array::from_fn(|i| i as u8 + 32);
    let (secret, public) = minisign_from(&seed, &[0xf0, 1, 2, 3, 4, 5, 6, 0x87]);
    assert_eq!(secret, "untrusted comment: minisign secret key 87060504030201F0\nRWQAAEIyAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA8AECAwQFBocgISIjJCUmJygpKissLS4vMDEyMzQ1Njc4OTo7PD0+PymsuuFBvMrwsi4alNNNC8c2HlJtC/4SyJeUvJMilm3XFGgnPcWxmXmMDmEOnk7DyrwOBp980GAKjsqgvTtCwKE=\n");
    assert_eq!(public, "untrusted comment: minisign public key 87060504030201F0\nRWTwAQIDBAUGhymsuuFBvMrwsi4alNNNC8c2HlJtC/4SyJeUvJMilm3X\n");
    let signature = minisign_sign(&secret, b"SHA256SUMS\n", "timestamp:1700000000\tfile:SHA256SUMS").unwrap();
    assert_eq!(signature, "untrusted comment: signature from minisign secret key\nRUTwAQIDBAUGh5+qIFjNWxz2IhfHOEhOgQkH/0rAe/njsHpU5eA8BuJuW+8GKqIVSrHRmEl7ytIw9O/iloSgNBr7aZPmNuGTZgM=\ntrusted comment: timestamp:1700000000\tfile:SHA256SUMS\nMRb1xZOHLNfc3m2qWtYLQ/krOMiEWGN8aX0llaCD56RowcDsEuL2MVo5Trsdqsu+HP4D4lN/Slw6XWHmNEBnDw==\n");
    assert_eq!(
        minisign_sign(&secret, b"", "\u{e9}t\u{e9}").unwrap(),
        "untrusted comment: signature from minisign secret key\nRUTwAQIDBAUGh5CyaW9XiXK3HHc1mh1CK4F1xS4TupLnBcHDoGn+J1aTAK7nA+Bv5CxsaltF16hTm56zaMWvziOLYjSS49zeSgE=\ntrusted comment: \u{e9}t\u{e9}\nPZNyQC3zcC3xzvf2bmpREXdit2EKI9lRCnOVYAl/VQPQo4d2di6vEUF9+E0DZyiUWhnnmr87sVDeyRbtNw5uCw==\n"
    );
}

/// A public folder whose PUBLIC-KEYS.json is `json`, with a keyring that matches the one in `public_json(..)`.
fn odd_public(case: &Case, json: &[u8], minisign_pub: &[u8]) -> PathBuf {
    let public = case.root.join("odd-public");
    std::fs::create_dir_all(&public).unwrap();
    std::fs::write(public.join(PUBLIC_JSON), json).unwrap();
    std::fs::write(public.join(KEYRING), b"keyring").unwrap();
    std::fs::write(public.join(MINISIGN_PUB), minisign_pub).unwrap();
    public
}

fn public_json() -> Vec<u8> {
    let sha = sha256::hex(&sha256::digest(b"keyring"));
    format!(
        "{{\"update_manifest\": \"a\", \"adblock_resources\": \"b\", \"minisign\": \"RWQ\", \"apt_fingerprint\": \"F\", \
         \"apt_keyring_sha256\": \"{sha}\"}}"
    )
    .into_bytes()
}

#[test]
fn test_read_public_words_its_refusals_as_python() {
    // what key_ceremony.py printed (or the last line of its traceback, for what it did not catch)
    let case = Case::new();
    let crash = |json: &[u8], minisign_pub: &[u8]| {
        let error = read_public(&odd_public(&case, json, minisign_pub)).unwrap_err();
        error.crash_line().map(str::to_string).ok_or(error.0)
    };
    for (json, kind) in [
        ("[]", "list"),
        ("\"x\"", "str"),
        ("5", "int"),
        ("null", "NoneType"),
        ("1.5", "float"),
    ] {
        let line = format!("AttributeError: '{kind}' object has no attribute 'get'");
        assert_eq!(crash(json.as_bytes(), b""), Ok(line));
    }
    let refused = |json: &[u8]| {
        let public = odd_public(&case, json, b"");
        let error = read_public(&public).unwrap_err();
        assert_eq!(error.crash_line(), None);
        error.0.replace(&format!("{}: ", shown(&public.join(PUBLIC_JSON))), "")
    };
    // the text's line ends are made LF before JSON reads it, as read_text() does
    assert_eq!(
        refused(b"{\r\n  \"a\": 1,\r\n  \"b\": \r\n}\r\n"),
        "Expecting value: line 4 column 1 (char 20)"
    );
    assert_eq!(
        refused(b"{\"a\": \"\xc3(\"}"),
        "'utf-8' codec can't decode byte 0xc3 in position 7: invalid continuation byte"
    );
    assert_eq!(
        refused(b"{\"a\": \"\xe2\x82"),
        "'utf-8' codec can't decode bytes in position 7-8: unexpected end of data"
    );
    // a minisign.pub that is not ASCII is a UnicodeDecodeError, not a missing file
    assert_eq!(
        crash(&public_json(), "untr\u{e9}sted\nRWQ\n".as_bytes()),
        Ok("UnicodeDecodeError: 'ascii' codec can't decode byte 0xc3 in position 4: ordinal not in range(128)".into())
    );
    let info = read_public(&odd_public(&case, &public_json(), b"c\nRWQ\n")).unwrap();
    assert_eq!(field(&info, "minisign"), "RWQ");
}

#[test]
fn test_the_backup_header_is_read_as_python_reads_it() {
    // int() of a header number takes digits of any script and white space; an infinite float was an OverflowError
    // that key_ceremony.py did not catch; json.loads() of the bytes takes a UTF-8 byte order mark
    let backup = |header: &str| {
        let mut raw = MAGIC.to_vec();
        raw.extend_from_slice(header.as_bytes());
        raw.extend_from_slice(b"\nnot the ciphertext");
        opened(&raw, PASSPHRASE).unwrap_err()
    };
    let fields = |n: &str| {
        format!(
            "{{\"cipher\": \"AES-256-GCM\", \"format\": 1, \"kdf\": \"scrypt\", \"n\": {n}, \"nonce\": \
             \"ZWZnaGlqa2xtbm9w\", \"p\": 1, \"r\": 8, \"salt\": \"AQIDBAUGBwgJCgsMDQ4PEA==\"}}"
        )
    };
    let wrong = "the passphrase is wrong, or the backup was changed or damaged";
    for n in [
        "16384",
        "\" 16384 \"",
        "\"16_384\"",
        "\"\u{ff11}\u{ff16}\u{ff13}\u{ff18}\u{ff14}\"",
        "16384.9",
    ] {
        assert_eq!(backup(&fields(n)).0, wrong, "{n}");
    }
    assert_eq!(backup(&format!("\u{feff}{}", fields("16384"))).0, wrong);
    for n in ["1e400", "-Infinity"] {
        assert_eq!(
            backup(&fields(n)).crash_line(),
            Some("OverflowError: cannot convert float infinity to integer")
        );
    }
    for n in ["NaN", "\"0x4000\"", "null", "[16384]"] {
        assert_eq!(backup(&fields(n)).0, "the backup's header is damaged", "{n}");
    }
    let salt = fields("16384").replace("\"AQID", "\"\u{e9}AQID");
    assert_eq!(backup(&salt).0, "the backup's header is damaged");
    let junk = fields("16384").replace("AQIDBAUG", "AQ!ID*BAUG ");
    assert_eq!(backup(&junk).0, wrong);
}

#[test]
fn test_a_missing_backup_is_named_as_python_named_it() {
    let case = Case::new();
    let missing = case.root.join("nope.thoronkeys");
    let said = error_of(case.ceremony().restore_test(&missing, &case.root, PASSPHRASE));
    let reason = if cfg!(windows) {
        "[WinError 2] The system cannot find the file specified"
    } else {
        "[Errno 2] No such file or directory"
    };
    let path = shown(&missing);
    assert_eq!(
        said,
        format!("{path}: {reason}: {}", thoron_common::python::repr(&path))
    );
}

#[test]
fn test_a_passphrase_file_that_cannot_be_read_ends_as_python_did() {
    // key_ceremony_sandbox.py did not catch these: the last line of its traceback, exit status 1, no Sandbox
    let case = Case::new();
    let run = |file: &Path| {
        let args: Vec<String> = ["--restore-test", "b.thoronkeys", "--public", "pub", "--passphrase-file"]
            .iter()
            .map(|a| a.to_string())
            .chain([file.to_string_lossy().into_owned()])
            .collect();
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let code = sandbox::main_with(&args, &mut out, &mut err);
        (code, String::from_utf8(err).unwrap())
    };
    let missing = case.root.join("nope.txt");
    let path = thoron_common::python::repr(&shown(&missing));
    assert_eq!(
        run(&missing),
        (
            1,
            format!("FileNotFoundError: [Errno 2] No such file or directory: {path}\n")
        )
    );
    let bad = case.root.join("bad.txt");
    std::fs::write(&bad, b"secret\xff").unwrap();
    assert_eq!(
        run(&bad),
        (
            1,
            "UnicodeDecodeError: 'utf-8' codec can't decode byte 0xff in position 6: invalid start byte\n".into()
        )
    );
}

#[test]
fn test_an_uncaught_error_is_left_to_the_caller() {
    // key_ceremony.py's main did not catch it: the program prints its traceback's last line; the Sandbox's ceremony,
    // which ran that main, keeps the exception as the step's error, with nothing of the step said
    let case = Case::new();
    let public = odd_public(&case, b"[]", b"");
    let run = |argv: &[&str], crash: bool| {
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let mut ask = |_: &str| -> io::Result<String> { Err(io::Error::new(io::ErrorKind::UnexpectedEof, "EOF")) };
        let mut env = cli::Env {
            ceremony: case.ceremony(),
            ask: &mut ask,
            network_route: &|| false,
            out: &mut out,
            err: &mut err,
        };
        let argv: Vec<String> = argv.iter().map(|a| a.to_string()).collect();
        let done = if crash {
            cli::run_cli(&argv, &mut env).map_err(|error| error.crash_line().map(str::to_string))
        } else {
            Ok(cli::main_with(&argv, &mut env))
        };
        (done, String::from_utf8(err).unwrap())
    };
    let shown = public.to_string_lossy().into_owned();
    let list = "AttributeError: 'list' object has no attribute 'get'";
    assert_eq!(
        run(&["show", "--public", &shown], true),
        (Err(Some(list.into())), String::new())
    );
    assert_eq!(run(&["show", "--public", &shown], false), (Ok(1), format!("{list}\n")));
    let backup = case.root.join("b").to_string_lossy().into_owned();
    let restore = ["restore-test", "--backup", &backup, "--public", &shown];
    assert_eq!(run(&restore, true), (Err(Some("EOFError".into())), String::new()));
    assert_eq!(run(&restore, false), (Ok(1), "EOFError\n".into()));
    let missing = case.root.join("none").to_string_lossy().into_owned();
    let refused = run(&["show", "--public", &missing], true);
    assert_eq!(refused.0, Ok(1));
    assert!(refused.1.starts_with("key ceremony: "), "{}", refused.1);
}
