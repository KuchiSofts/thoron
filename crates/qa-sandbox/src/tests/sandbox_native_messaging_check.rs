// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The tests of `thoron-qa-sandbox sandbox-native-messaging-check`: the check's own logic (the run itself needs Windows
//! Sandbox and a build); and what runs inside the Sandbox in place of Python: the stand-in host's framing, the .bat and
//! manifest of a host, the refusal outside the Sandbox. The RSA key's encodings (thoron-common's) are tested here too,
//! with a fixed key made by Python's `cryptography`; reading CNG's public key blob is tested in thoron-common.

use std::fs;
use std::path::Path;

use thoron_common::pyjson::{json, Map, Value};
use thoron_common::rsa::KeyPair;

use super::fake_system::FakeSystem;
use super::Temp;
use crate::sandbox_native_messaging_check::*;

/// What the test extension heard: host name -> the host that answered, or None for an error.
fn answers(hosts: &[(&str, Option<&str>)]) -> Map {
    let mut out = Map::new();
    for (name, host) in hosts {
        let answer = match host {
            Some(host) => json!({"reply": {"echo": {"ping": name}, "host": host}, "error": ""}),
            None => json!({"reply": null, "error": "Specified native messaging host not found."}),
        };
        out.insert(name.to_string().into(), answer);
    }
    let mut found = Map::new();
    found.insert("done".into(), json!(true));
    found.insert("answers".into(), Value::Map(out));
    found
}

fn good() -> Map {
    let mut hosts: Vec<(&str, Option<&str>)> = HOSTS.iter().map(|(name, _, step)| (*name, Some(*step))).collect();
    for host in hosts.iter_mut() {
        if host.0 == "dev.thoron.test.edge" {
            host.1 = None;
        }
    }
    hosts.push((BOTH, Some("thoron")));
    answers(&hosts)
}

fn failed(found: &Map) -> Vec<String> {
    let mut steps: Vec<String> = problems(found)
        .unwrap()
        .into_iter()
        .filter(|(_, v)| !v.is_empty())
        .map(|(k, _)| k)
        .collect();
    steps.sort();
    steps
}

fn answer_of<'a>(found: &'a mut Map, name: &str) -> &'a mut Value {
    found.get_mut("answers").unwrap().get_mut(name).unwrap()
}

#[test]
fn test_every_step_passes_when_thoron_reads_its_keys_in_order() {
    assert_eq!(failed(&good()), Vec::<String>::new());
    let steps: Vec<String> = problems(&good()).unwrap().into_iter().map(|(k, _)| k).collect();
    assert_eq!(steps, ["thoron", "thorium", "chromium", "chrome", "edge", "order"]);
}

#[test]
fn test_a_missing_key_an_extra_key_and_the_wrong_order_fail() {
    let mut found = good();
    *answer_of(&mut found, "dev.thoron.test.chromium") = json!({"reply": null, "error": "not found"});
    *answer_of(&mut found, "dev.thoron.test.edge") =
        json!({"reply": {"echo": {"ping": "dev.thoron.test.edge"}, "host": "edge"}, "error": ""});
    answer_of(&mut found, BOTH)["reply"]["host"] = json!("chrome");
    assert_eq!(failed(&found), ["chromium", "edge", "order"]);
}

#[test]
fn test_an_answer_to_another_message_does_not_count() {
    let mut found = good();
    answer_of(&mut found, "dev.thoron.test.thoron")["reply"]["echo"] = json!({"ping": "something else"});
    let thoron = problems(&found)
        .unwrap()
        .into_iter()
        .find(|(k, _)| k == "thoron")
        .unwrap()
        .1;
    assert!(!thoron.is_empty());
}

#[test]
fn test_the_texts_of_each_problem() {
    let mut found = good();
    *answer_of(&mut found, "dev.thoron.test.edge") =
        json!({"reply": {"echo": {"ping": "dev.thoron.test.edge"}, "host": "edge"}, "error": ""});
    found
        .get_mut("answers")
        .unwrap()
        .as_object_mut()
        .unwrap()
        .remove("dev.thoron.test.chrome");
    found.insert("error".into(), json!("OSError: x"));
    let all: Vec<(String, Vec<String>)> = problems(&found)
        .unwrap()
        .into_iter()
        .filter(|(_, v)| !v.is_empty())
        .collect();
    assert_eq!(
        all,
        vec![
            ("thoron".to_string(), vec!["the run stopped: OSError: x".to_string()]),
            (
                "chrome".to_string(),
                vec!["the host under Software\\Google\\Chrome did not answer: None".to_string()]
            ),
            (
                "edge".to_string(),
                vec![
                    "a host only under Software\\Microsoft\\Edge should not be found; it answered 'edge' ('')"
                        .to_string()
                ]
            ),
        ]
    );
}

// --- ExtensionTests ------------------------------------------------------------------------------------------------

/// A 1024-bit key made by Python's `cryptography` (rsa.generate_private_key(65537, 1024)): its modulus, its
/// SubjectPublicKeyInfo and PKCS#1 encodings, and the extension id Chromium makes of it.
const MODULUS: &str = "bf7f78463cfb2ab1c39336606acdc9fcadc29a9a9a7f368256bada617760dc65f2f255190b8098425dcdd9c1d4740d3d88edfcb339a43873d516538b722d9a780446420d25d3a377be0aa586c6d79e70b5bb86593e003dc22120e51a510b75b735f2f9a9403c6dbea4446d4fadf7e268e48cfbbf8b32b8e9c0c7b77b07f30c75";
const SPKI: &str = "30819f300d06092a864886f70d010101050003818d0030818902818100bf7f78463cfb2ab1c39336606acdc9fcadc29a9a9a7f368256bada617760dc65f2f255190b8098425dcdd9c1d4740d3d88edfcb339a43873d516538b722d9a780446420d25d3a377be0aa586c6d79e70b5bb86593e003dc22120e51a510b75b735f2f9a9403c6dbea4446d4fadf7e268e48cfbbf8b32b8e9c0c7b77b07f30c750203010001";
const PKCS1: &str = "30818902818100bf7f78463cfb2ab1c39336606acdc9fcadc29a9a9a7f368256bada617760dc65f2f255190b8098425dcdd9c1d4740d3d88edfcb339a43873d516538b722d9a780446420d25d3a377be0aa586c6d79e70b5bb86593e003dc22120e51a510b75b735f2f9a9403c6dbea4446d4fadf7e268e48cfbbf8b32b8e9c0c7b77b07f30c750203010001";
const ID: &str = "iihpdkgpfgjgccacljmhpjcmgdpobfcj";

fn unhex(text: &str) -> Vec<u8> {
    (0..text.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&text[i..i + 2], 16).unwrap())
        .collect()
}

fn fixed_key() -> KeyPair {
    KeyPair::public(unhex(MODULUS), vec![1, 0, 1])
}

#[test]
fn test_the_key_is_encoded_as_cryptography_encodes_it() {
    let key = fixed_key();
    assert_eq!(key.bits(), 1024);
    assert_eq!(key.public_pkcs1_der(), unhex(PKCS1));
    assert_eq!(key.public_spki_der(), unhex(SPKI));
}

#[test]
fn test_the_id_is_the_one_chromium_derives_from_the_key() {
    let temp = Temp::new("nm-ext");
    let dest = temp.path().join("ext");
    let ext_id = extension_with_key(&dest, &unhex(SPKI)).unwrap();
    assert_eq!(ext_id, ID);
    let manifest = thoron_qa::py::loads(&fs::read_to_string(dest.join("manifest.json")).unwrap()).unwrap();
    let key = {
        use base64::Engine;
        base64::engine::general_purpose::STANDARD
            .decode(manifest["key"].as_str().unwrap())
            .unwrap()
    };
    let digest = thoron_common::sha256::hex(&thoron_common::sha256::digest(&key));
    let derived: String = digest[..32]
        .chars()
        .map(|c| "abcdefghijklmnop".as_bytes()[c.to_digit(16).unwrap() as usize] as char)
        .collect();
    assert_eq!(ext_id, derived);
    assert_eq!(ext_id.len(), 32);
    assert_eq!(manifest["permissions"], json!(["nativeMessaging"]));
    assert_eq!(manifest["manifest_version"], json!(3));
    assert_eq!(
        fs::read_to_string(dest.join("test.html")).unwrap(),
        "<!doctype html><title>native messaging test</title>"
    );
}

#[cfg(windows)]
#[test]
fn test_cng_makes_a_key_of_2048_bits() {
    let key = KeyPair::generate(2048).unwrap();
    assert_eq!(key.bits(), 2048);
    assert_eq!(key.public_exponent, vec![1, 0, 1]);
    let spki = key.public_spki_der();
    assert_eq!(&spki[..4], &[0x30, 0x82, 0x01, 0x22]); // 294 bytes, as every 2048-bit key with 65537
    assert_eq!(spki.len(), 294);
    assert!(KeyPair::generate(1000).is_err());
}

#[test]
fn test_the_sandbox_script_refuses_outside_the_sandbox() {
    // the logon stops at once, as run.ps1's first line did (exit 2)
    let system = FakeSystem::elsewhere();
    let mut out = Vec::new();
    assert_eq!(logon(&system, &mut out), 2);
    assert_eq!(String::from_utf8(out).unwrap(), "only inside Windows Sandbox\n");
    assert!(system.done.borrow().is_empty(), "{:?}", system.done.borrow());
    assert_eq!(refusal("someone"), Some("only inside Windows Sandbox"));
    assert_eq!(refusal("WDAGUtilityAccount"), None);
    assert_eq!(refusal("wdagutilityaccount"), None);
}

// --- inside the Sandbox --------------------------------------------------------------------------------------------

#[test]
fn test_the_script_runs_the_program_inside_not_python() {
    // run.ps1: & "$in\tools\thoron-qa-sandbox-inside.exe" native-messaging *> 'C:\ThoronTest\out\inside.txt', then
    // Stop-Computer -Force, whatever came of the program
    for starts in [true, false] {
        let mut system = FakeSystem::sandbox();
        if !starts {
            system.not_starting.push(crate::logon::inside_program());
        }
        let mut out = Vec::new();
        assert_eq!(logon(&system, &mut out), 0);
        assert!(out.is_empty());
        assert_eq!(
            *system.done.borrow(),
            [
                r"C:\ThoronTest\in\tools\thoron-qa-sandbox-inside.exe native-messaging *> C:\ThoronTest\out\inside.txt",
                "Stop-Computer -Force"
            ]
        );
    }
    let names: Vec<&str> = INSIDE.iter().map(|(name, _)| *name).collect();
    assert_eq!(names, ["native-messaging-logon", "native-messaging", "native-host"]);
    assert_eq!(LOGON, names[0]);
}

#[test]
fn test_the_host_answers_with_the_message_and_its_name() {
    let message = br#"{"ping": "dev.thoron.test.thoron"}"#;
    let mut input = (message.len() as u32).to_le_bytes().to_vec();
    input.extend_from_slice(message);
    let mut output = Vec::new();
    host("thoron", &mut input.as_slice(), &mut output).unwrap();
    let reply = br#"{"echo": {"ping": "dev.thoron.test.thoron"}, "host": "thoron"}"#;
    assert_eq!(&output[..4], &(reply.len() as u32).to_le_bytes());
    assert_eq!(&output[4..], reply);
}

#[test]
fn test_the_host_refuses_a_message_without_its_length() {
    let mut output = Vec::new();
    assert_eq!(
        host("thoron", &mut [1u8, 0].as_slice(), &mut output),
        Err("struct.error: unpack requires a buffer of 4 bytes".to_string())
    );
    assert!(output.is_empty());
}

#[test]
fn test_the_host_echoes_what_python_s_json_keeps() {
    // integers of any size, NaN and lone surrogates come back as the Python host script's json.loads and json.dumps
    // gave them
    let message = br#"{"b": 12345678901234567890123, "n": NaN, "s": "\ud800", "f": 1e5}"#;
    let mut input = (message.len() as u32).to_le_bytes().to_vec();
    input.extend_from_slice(message);
    let mut output = Vec::new();
    host("chrome", &mut input.as_slice(), &mut output).unwrap();
    let reply =
        br#"{"echo": {"b": 12345678901234567890123, "n": NaN, "s": "\ud800", "f": 100000.0}, "host": "chrome"}"#;
    assert_eq!(&output[4..], reply);
    let message = br#"{"bad"#;
    let mut input = (message.len() as u32).to_le_bytes().to_vec();
    input.extend_from_slice(message);
    assert_eq!(
        host("chrome", &mut input.as_slice(), &mut Vec::new()),
        Err("json.decoder.JSONDecodeError: Unterminated string starting at: line 1 column 2 (char 1)".to_string())
    );
}

#[test]
fn test_a_hosts_bat_and_manifest() {
    let program = Path::new(r"C:\ThoronTest\in\tools\thoron-qa-sandbox-inside.exe");
    assert_eq!(
        bat_text(program, "chrome"),
        "@\"C:\\ThoronTest\\in\\tools\\thoron-qa-sandbox-inside.exe\" native-host chrome\r\n"
    );
    let manifest = host_manifest(
        "dev.thoron.test.both",
        Path::new(r"C:\nm\dev.thoron.test.both-chrome.bat"),
        "chrome-extension://abc/",
    );
    assert_eq!(
        manifest,
        r#"{"name": "dev.thoron.test.both", "description": "Thoron test host", "path": "C:\\nm\\dev.thoron.test.both-chrome.bat", "type": "stdio", "allowed_origins": ["chrome-extension://abc/"]}"#
    );
}

#[test]
fn test_the_question_names_every_host() {
    let text = ask(&json!(["a.b", "c.d"]));
    assert_eq!(
        text,
        "Promise.all([\"a.b\", \"c.d\"].map((n) => new Promise((done) => chrome.runtime.sendNativeMessage(n, \
         {ping: n}, (reply) => done([n, reply || null, chrome.runtime.lastError ? chrome.runtime.lastError.message : \
         ''])))))"
    );
}

#[test]
fn test_prepare_needs_the_program_inside() {
    let temp = Temp::new("nm-prepare");
    let tools = temp.path().join("release");
    fs::create_dir_all(&tools).unwrap();
    let work = temp.path().join("work");
    let refused = prepare(&temp.path().join("browser"), &work, &tools).unwrap_err();
    assert!(
        refused.0.contains("has no thoron-qa-sandbox-inside.exe"),
        "{}",
        refused.0
    );
}

#[test]
fn test_the_configuration_shares_the_browser_read_only() {
    let text = wsb(Path::new(r"C:\out\Release"), Path::new(r"C:\work"));
    assert!(text.contains(
        r"<MappedFolder><HostFolder>C:\out\Release</HostFolder><SandboxFolder>C:\ThoronTest\browser</SandboxFolder><ReadOnly>true</ReadOnly></MappedFolder></MappedFolders>"
    ));
    assert!(text.contains("<Networking>Disable</Networking>"));
    // the program inside starts at logon, where PowerShell ran run.ps1
    assert!(text.contains(
        r"<LogonCommand><Command>C:\ThoronTest\in\tools\thoron-qa-sandbox-inside.exe native-messaging-logon</Command></LogonCommand>"
    ));
    assert!(!text.to_lowercase().contains("powershell"), "{text}");
}

#[cfg(windows)]
#[test]
fn test_prepare_writes_no_script() {
    let temp = Temp::new("nm-prepare-all");
    let tools = temp.path().join("release");
    fs::create_dir_all(&tools).unwrap();
    fs::write(tools.join("thoron-qa-sandbox-inside.exe"), b"MZ").unwrap();
    let work = temp.path().join("work");
    prepare(&temp.path().join("browser"), &work, &tools).unwrap();
    assert!(!work.join("in").join("run.ps1").exists());
    assert!(work
        .join("in")
        .join("tools")
        .join("thoron-qa-sandbox-inside.exe")
        .is_file());
    let text = fs::read_to_string(work.join("native-messaging.wsb")).unwrap();
    assert!(text.contains("native-messaging-logon</Command>"), "{text}");
}

#[test]
fn test_the_answers_are_read_and_a_question_that_threw_is_an_error() {
    // measured in the Sandbox: the page asked before chrome.runtime was there
    let threw = json!({
        "result": {"type": "object", "value": {}},
        "exceptionDetails": {"text": "Uncaught (in promise)", "exception": {
            "description": "TypeError: Cannot read properties of undefined (reading 'sendNativeMessage')"}}});
    assert_eq!(
        crate::sandbox_native_messaging_check::answers(&threw)
            .unwrap_err()
            .to_string(),
        "the page's question threw: Uncaught (in promise) TypeError: Cannot read properties of undefined \
         (reading 'sendNativeMessage')"
    );
    let not_a_list = json!({"result": {"type": "object", "value": {}}});
    assert_eq!(
        crate::sandbox_native_messaging_check::answers(&not_a_list)
            .unwrap_err()
            .to_string(),
        "the page answered {} where a list of answers was asked for"
    );
    let found = json!({"result": {"value": [
        ["thorium", {"ok": 1}, ""],
        ["thoron", null, "Specified native messaging host not found."]]}});
    let mut expected = Map::new();
    expected.insert("thorium".into(), json!({"reply": {"ok": 1}, "error": ""}));
    expected.insert(
        "thoron".into(),
        json!({"reply": null, "error": "Specified native messaging host not found."}),
    );
    assert_eq!(
        crate::sandbox_native_messaging_check::answers(&found).unwrap(),
        expected
    );
    assert!(crate::sandbox_native_messaging_check::answers(&json!({"result": {"value": [["x", null]]}})).is_err());
    // the page is ready once it can send a native message
    assert!(READY.contains("typeof chrome.runtime.sendNativeMessage === 'function'"));
}

/// Answers of another shape end the check as Python 3.12 ended it (its words recorded), before any step is
/// written; a host that answered null is no host.
#[test]
fn test_answers_of_another_shape_end_as_python_ended() {
    let first = HOSTS[0].0;
    let edge = "dev.thoron.test.edge";
    let ended = |answers: Value| {
        let found: Map = [("answers".to_string(), answers)].into_iter().collect();
        problems(&found).map(|_| ()).map_err(|e| e.line())
    };
    let no = |t: &str, m: &str| Err(format!("AttributeError: '{t}' object has no attribute '{m}'"));
    assert_eq!(ended(json!([1])), no("list", "get"));
    assert_eq!(ended(json!({first: [1]})), no("list", "get"));
    assert_eq!(ended(json!({first: {"reply": "x"}})), no("str", "get"));
    assert_eq!(ended(json!({edge: {"error": null}})), no("NoneType", "lower"));
    assert_eq!(ended(json!({edge: {"error": 5}})), no("int", "lower"));
    let found: Map = [(
        "answers".to_string(),
        json!({first: {"reply": {"echo": {"ping": first}, "host": null}}}),
    )]
    .into_iter()
    .collect();
    let thoron = problems(&found)
        .unwrap()
        .into_iter()
        .find(|(k, _)| k == "thoron")
        .unwrap()
        .1;
    assert_eq!(
        thoron,
        vec![
            "the host under Software\\Thoron did not answer: {'reply': {'echo': {'ping': 'dev.thoron.test.thoron'}, \
              'host': None}}"
                .to_string()
        ]
    );
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let found: Map = [("answers".to_string(), json!([1]))].into_iter().collect();
    assert_eq!(report(&found, &mut out, &mut err), 1);
    assert!(out.is_empty());
    assert_eq!(
        String::from_utf8(err).unwrap(),
        "AttributeError: 'list' object has no attribute 'get'\n"
    );
}
