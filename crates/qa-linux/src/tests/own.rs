// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! What this crate does that the Python checks left to Python: the certificate for the stand-in of github.com
//! (P-256, DER, PEM), the AppArmor VM's results read from its serial port, the APT check's command line, the file
//! server of the AppArmor check's machine, and Python's slices.

use std::path::Path;

use base64::Engine;
use num_bigint::BigUint;
use thoron_common::pyjson::{json, Map, Value};
use thoron_common::{sha256, tar};

use super::{failed_names, Temp, SANDBOX};
use crate::machine::{head, issues, tail};

fn hex(text: &str) -> BigUint {
    BigUint::parse_bytes(text.as_bytes(), 16).unwrap()
}

mod cert {
    use super::*;
    use crate::cert::*;

    #[test]
    fn test_the_public_key_of_a_known_private_key() {
        // RFC 6979, A.2.5: the P-256 key
        let curve = p256();
        let d = hex("C9AFA9D845BA75166B5C215767B1D6934E50C3DB36E89B127B8A622B120F6721");
        let (x, y) = curve.multiply(&d, &curve.g).unwrap();
        assert_eq!(
            x,
            hex("60FED4BA255A9D31C961EB74C6356D68C049B8923B61FA6CE669622E60F29FB6")
        );
        assert_eq!(
            y,
            hex("7903FE1008B8BC99A41AE9E95628BC64F2F1B20C2D7E9F5177A3C294D4462299")
        );
        assert_eq!(curve.multiply(&BigUint::from(1u32), &curve.g).unwrap(), curve.g);
        assert!(curve.multiply(&curve.n, &curve.g).is_none());
    }

    #[test]
    fn test_a_known_signature() {
        // RFC 6979, A.2.5: SHA-256, message "sample", its k
        let d = hex("C9AFA9D845BA75166B5C215767B1D6934E50C3DB36E89B127B8A622B120F6721");
        let k = hex("A6E3C57DD01ABE90086538398355DD4C3B17AA873382B0F24D6129493D8AAD60");
        let (r, s) = sign_with(&d, &sha256::digest(b"sample"), &k).unwrap();
        assert_eq!(
            r,
            hex("EFD48B2AACB6A8FD1140DD9CD45E81D69D2C877B56AAF991C34D0EA84EAF3716")
        );
        assert_eq!(
            s,
            hex("F7CB1C942D657C41D436C7A1B6E29F65F3E900DBB9AFF4064DC4AB2F843ACDA8")
        );
        let q = p256().multiply(&d, &p256().g).unwrap();
        assert!(verify(&q, &sha256::digest(b"sample"), &r, &s));
        assert!(!verify(&q, &sha256::digest(b"other"), &r, &s));
    }

    #[test]
    fn test_der_as_openssl_reads_it() {
        assert_eq!(integer(&BigUint::from(0x80u32)), [0x02, 0x02, 0x00, 0x80]);
        assert_eq!(integer(&BigUint::from(1u32)), [0x02, 0x01, 0x01]);
        assert_eq!(
            oid("1.2.840.10045.2.1"),
            [0x06, 0x07, 0x2a, 0x86, 0x48, 0xce, 0x3d, 0x02, 0x01]
        );
        assert_eq!(der(0x04, &[7u8; 200])[..3], [0x04, 0x81, 200]);
        assert_eq!(der(0x04, &[7u8; 300])[..4], [0x04, 0x82, 0x01, 0x2c]);
        let text = pem("CERTIFICATE", &[1u8; 100]);
        assert!(text.starts_with("-----BEGIN CERTIFICATE-----\n"));
        assert!(text.ends_with("\n-----END CERTIFICATE-----\n"));
        assert!(text.lines().all(|l| l.len() <= 64));
    }

    #[test]
    fn test_the_certificate_names_github_and_its_signature_holds() {
        let tmp = Temp::new("certificate");
        let (key, crt, spki_hash) = certificate(tmp.path()).unwrap();
        let read = |path: &Path, label: &str| {
            let text = std::fs::read_to_string(path).unwrap();
            let body: String = text.lines().filter(|l| !l.starts_with("-----")).collect();
            assert!(text.contains(&format!("-----BEGIN {label}-----")));
            base64::engine::general_purpose::STANDARD.decode(body).unwrap()
        };
        let cert = read(&crt, "CERTIFICATE");
        let pkcs8 = read(&key, "PRIVATE KEY");
        assert!(cert.windows(10).filter(|w| w == b"github.com").count() >= 3);
        // the SPKI in the certificate is the one whose hash is given, and the key file holds its private half
        let start = cert.windows(9).position(|w| w == oid("1.2.840.10045.2.1")).unwrap() - 4;
        let spki_der = &cert[start..start + 91];
        assert_eq!(spki_der[..2], [0x30, 0x59]);
        let hash = base64::engine::general_purpose::STANDARD.encode(sha256::digest(spki_der));
        assert_eq!(hash, spki_hash);
        let point = &spki_der[spki_der.len() - 65..];
        assert!(pkcs8.windows(65).any(|w| w == point));
        // the signature over the to-be-signed part holds under the key
        let (_, outer, _) = element(&cert, 0);
        let (_, tbs_head, tbs_len) = element(&cert, outer);
        let tbs = &cert[outer..outer + tbs_head + tbs_len];
        let algorithm_at = outer + tbs_head + tbs_len;
        let (_, algorithm_head, algorithm_len) = element(&cert, algorithm_at);
        let bits_at = algorithm_at + algorithm_head + algorithm_len;
        let (tag, bits_head, _) = element(&cert, bits_at);
        assert_eq!(tag, 0x03);
        let q = (
            BigUint::from_bytes_be(&point[1..33]),
            BigUint::from_bytes_be(&point[33..]),
        );
        // the bit string's first byte is its count of unused bits
        let (r, s) = read_signature(&cert[bits_at + bits_head + 1..]);
        assert!(verify(&q, &sha256::digest(tbs), &r, &s));
    }

    /// The DER element at `at`: its tag, the length of its header and the length of its content.
    fn element(der: &[u8], at: usize) -> (u8, usize, usize) {
        let first = der[at + 1] as usize;
        if first < 0x80 {
            return (der[at], 2, first);
        }
        let count = first & 0x7f;
        let len = der[at + 2..at + 2 + count]
            .iter()
            .fold(0usize, |n, b| (n << 8) | *b as usize);
        (der[at], 2 + count, len)
    }

    /// ECDSA-Sig-Value: SEQUENCE { INTEGER r, INTEGER s }.
    fn read_signature(der: &[u8]) -> (BigUint, BigUint) {
        assert_eq!(der[0], 0x30);
        let mut at = 2;
        let mut numbers = Vec::new();
        for _ in 0..2 {
            assert_eq!(der[at], 0x02);
            let len = der[at + 1] as usize;
            numbers.push(BigUint::from_bytes_be(&der[at + 2..at + 2 + len]));
            at += 2 + len;
        }
        (numbers[0].clone(), numbers[1].clone())
    }
}

mod apparmor {
    use super::*;
    use crate::apparmor::*;

    fn serial(files: &[(&str, &str)]) -> String {
        let mut raw = Vec::new();
        {
            let mut t = tar::Writer::new(&mut raw, tar::Format::Gnu);
            let mut folder = tar::Header::new(".");
            folder.kind = tar::DIRECTORY;
            t.add(&folder).unwrap();
            for (name, text) in files {
                t.add_data(&tar::Header::new(&format!("./{name}")), text.as_bytes())
                    .unwrap();
            }
            t.finish().unwrap();
        }
        let packed = base64::engine::general_purpose::STANDARD.encode(thoron_common::deflate::gzip(&raw));
        let lines: Vec<String> = packed
            .as_bytes()
            .chunks(76)
            .map(|c| String::from_utf8_lossy(c).into_owned())
            .collect();
        format!(
            "boot noise\n{BEGIN}\n{}\n{END}\nreboot: Power down\n",
            lines.join("\r\n")
        )
    }

    fn good() -> Vec<(&'static str, &'static str)> {
        vec![
            ("system.txt", "6.8.0-49-generic\nrestrict=1\nenabled=Yes\n"),
            ("install_exit", "0\n"),
            ("aa-status.txt", "   thoron-browser\n"),
            ("sandbox-deb.txt", SANDBOX),
            (
                "portable-stderr.txt",
                "This copy needs an AppArmor profile to start its sandbox.",
            ),
            ("portable_exit", "1\n"),
            ("parser_exit", "0\n"),
            ("sandbox-readme.txt", SANDBOX),
        ]
    }

    #[test]
    fn test_the_vm_s_files_come_back_from_its_serial_port() {
        let found = results(&serial(&[("system.txt", "restrict=1\n"), ("a b.txt", "\u{e9}")])).unwrap();
        let names: Vec<&thoron_common::pyjson::Text> = found.keys().collect();
        assert_eq!(names, ["system.txt", "a b.txt"]);
        assert_eq!(found["a b.txt"], json!("\u{e9}"));
        assert!(results("no markers at all").unwrap().is_empty());
    }

    #[test]
    fn test_a_good_vm_passes_and_each_failure_lands_in_its_step() {
        let found = results(&serial(&good())).unwrap();
        assert_eq!(failed_names(&problems(&found)), Vec::<String>::new());
        for (step, change) in [
            ("system", ("system.txt", "restrict=0\nenabled=Yes")),
            ("deb", ("aa-status.txt", "")),
            ("portable", ("portable_exit", "0")),
            ("readme", ("parser_exit", "1")),
        ] {
            let mut files = good();
            files.retain(|(n, _)| *n != change.0);
            files.push(change);
            let got = problems(&results(&serial(&files)).unwrap());
            assert_eq!(failed_names(&got), [step], "{change:?}");
        }
    }

    #[test]
    fn test_the_evidence_is_the_release_s_text() {
        let found = results(&serial(&good())).unwrap();
        let text = evidence_text(&found, "0.1.1", &"ab".repeat(32), 0);
        assert!(text.starts_with(
            "Sandbox on (linux/0.1.1) under AppArmor, Ubuntu's own kernel in a VM\n== the system\n6.8.0-49-generic\n"
        ));
        assert!(text.contains("== the portable copy without a profile (it must refuse)\nThis copy needs"));
        let hash_line = format!("binary_sha256: {}\n", "ab".repeat(32));
        assert!(text.ends_with(&format!(
            "You are adequately sandboxed.\n{hash_line}LINUX SANDBOX CHECK: PASSED\n"
        )));
        assert!(evidence_text(&Map::new(), "0.1.1", "", 2)
            .ends_with("binary_sha256: unknown\nLINUX SANDBOX CHECK: FAILED (2 problem(s))\n"));
    }

    #[test]
    fn test_the_scripts_run_the_linux_tools() {
        assert!(HOST_SCRIPT.contains("\"$TOOLS/thoron-qa-linux\" http-server 18099 --bind 0.0.0.0"));
        assert!(VM_SCRIPT.contains("/opt/qa/tools/thoron-qa cdp --browser"));
        assert!(!HOST_SCRIPT.contains("python3") && !VM_SCRIPT.contains("python3"));
        assert!(USER_DATA.starts_with("#cloud-config\n"));
    }
}

mod apt_repo {
    use crate::apt_repo::*;

    #[test]
    fn test_a_package_is_named_by_its_variant() {
        assert_eq!(deb_arg("sse4=a/b.deb").unwrap(), ("sse4".to_string(), "a/b.deb".into()));
        for bad in ["avx512=a.deb", "sse4=", "a.deb"] {
            assert_eq!(
                deb_arg(bad).unwrap_err(),
                "--deb is avx2=<path>, sse4=<path> or arm64=<path>"
            );
        }
        let pairs = by_variant(vec![
            ("sse4".into(), "1".into()),
            ("avx2".into(), "2".into()),
            ("sse4".into(), "3".into()),
        ]);
        assert_eq!(
            pairs,
            [("sse4".to_string(), "3".into()), ("avx2".to_string(), "2".into())]
        );
    }

    #[test]
    fn test_gnupg_s_sockets_and_locks_stay_behind() {
        for name in ["S.gpg-agent", "pubring.kbx.lock", ".#lk0x0001"] {
            assert!(gnupg_ignored(name), "{name}");
        }
        for name in ["pubring.kbx", "private-keys-v1.d", "trustdb.gpg"] {
            assert!(!gnupg_ignored(name), "{name}");
        }
    }

    #[test]
    fn test_the_script_runs_the_probe_of_the_linux_build() {
        assert!(SCRIPT.contains("\"$TOOLS/thoron-qa-linux\" linux-apt-repo-check probe --tools \"$TOOLS\""));
        assert_eq!(
            BASE,
            format!("http://127.0.0.1:{PORT}/KuchiSofts/thoron/releases/download/")
        );
    }
}

mod http_server {
    use std::collections::HashMap;

    use thoron_qa::static_files::{mimetypes_guess, read_mime_types};

    #[test]
    fn test_the_served_files_have_python_s_types() {
        assert_eq!(mimetypes_guess("tools.tar").as_deref(), Some("application/x-tar"));
        // Windows: Python's own table; Linux: the system's mime files read first, as Python's mimetypes reads
        // them (Ubuntu 24.04 says text/x-sh)
        if cfg!(windows) {
            assert_eq!(mimetypes_guess("vm-check.sh").as_deref(), Some("application/x-sh"));
        }
        assert_eq!(mimetypes_guess("x.tgz").as_deref(), Some("application/x-tar"));
        let mut map = HashMap::new();
        read_mime_types(
            "# a comment\napplication/vnd.debian.binary-package deb ddeb # udeb\n\ntext/x-made-up MADE\n",
            &mut map,
        );
        assert_eq!(
            map.get(".deb").map(String::as_str),
            Some("application/vnd.debian.binary-package")
        );
        assert_eq!(
            map.get(".ddeb").map(String::as_str),
            Some("application/vnd.debian.binary-package")
        );
        assert!(!map.contains_key(".udeb"));
        assert_eq!(map.get(".MADE").map(String::as_str), Some("text/x-made-up"));
    }
}

mod slices {
    use super::*;

    #[test]
    fn test_python_s_slices_count_characters() {
        assert_eq!(tail("abc\u{e9}", 2), "c\u{e9}");
        assert_eq!(tail("ab", 5), "ab");
        assert_eq!(tail("ab", 0), "");
        assert_eq!(head("\u{e9}abc", 2), "\u{e9}a");
        assert_eq!(head("ab", 5), "ab");
    }

    #[test]
    fn test_a_step_s_issues_are_read_by_name() {
        let steps = vec![("a".to_string(), vec!["x".to_string()]), ("b".to_string(), Vec::new())];
        assert_eq!(issues(&steps, "a"), ["x"]);
        assert!(issues(&steps, "c").is_empty());
        let _: Value = json!(null);
    }
}

mod local_servers {
    /// The Widevine check's page server and the APT check's in-machine server were BaseHTTPRequestHandlers with
    /// do_GET alone: any other method gets the 501 page.
    #[test]
    fn test_only_get_is_answered() {
        let page = crate::widevine::local().unwrap();
        let posted = thoron_qa::http::fetch("POST", &format!("{}/play", page.base()), Some(b"x"), &[], 5.0).unwrap();
        assert_eq!(posted.status, 501);
        let got = thoron_qa::http::fetch("GET", &format!("{}/play", page.base()), None, &[], 5.0).unwrap();
        assert_eq!(got.status, 200);
    }
}
