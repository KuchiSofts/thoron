// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The messages of the GRD files, read by the tree's own GRIT (src/tools/grit, the Python library Chromium's
//! build runs on these files anyway). One Python child process, given a small script with -c, imports GRIT as the
//! Python tool did, then does what the tool's `grd_messages` did for each GRD file asked for on its stdin, in the
//! same interpreter as the tool did. It answers one JSON line per request (ASCII only, so the pipe's encoding
//! cannot matter). What GRIT prints while it works is printed here, as it was by the Python tool.

use std::io::{self, BufRead, BufReader, Write};
use std::path::Path;
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

use thoron_common::json::{dumps, Out};

use crate::{Failure, Message, Part};

/// Python, for the tree's GRIT, with `-I`: `py -3` on Windows, or depot_tools' own Python where there is no
/// launcher; `python3` elsewhere.
pub fn python_command() -> Vec<String> {
    let (program, first) = thoron_common::python_program::python();
    let mut command = vec![program];
    command.extend(first);
    command.push("-I".to_string());
    command
}

/// What starts the script's answers: anything else on its stdout (never expected) is printed as it is.
const MARK: &str = "thoron-identity-answer ";

/// argv[1] is the tree's src; each line of stdin is a GRD file (a JSON string).
const SCRIPT: &str = r#"import io, json, re, sys, traceback
from pathlib import Path
out = sys.stdout
grit = {}

def answer(work):
    sys.stdout = io.StringIO()
    reply = {}
    try:
        reply.update(work())
    except ImportError as exc:
        reply["import_error"] = str(exc)
    except Exception as exc:
        reply["error"] = "".join(traceback.format_exception_only(exc))
    reply["printed"] = sys.stdout.getvalue().encode("utf-8", "replace").decode("utf-8")
    sys.stdout = out
    out.write("thoron-identity-answer " + json.dumps(reply) + "\n")
    out.flush()
    return "import_error" not in reply and "error" not in reply

def load():
    path = str(Path(sys.argv[1]) / "tools" / "grit")
    if path not in sys.path:
        sys.path.insert(0, path)
    from grit import grd_reader
    from grit.extern import tclib
    from grit.node import message
    grit.update(grd_reader=grd_reader, message=message)
    return {}

def grd_messages(grd):
    load()
    grd_reader, message = grit["grd_reader"], grit["message"]
    names = set()
    for f in [grd] + sorted(grd.parent.rglob("*.grdp")):
        for expr in re.findall(r'expr="([^"]*)"', f.read_text(encoding="utf-8", errors="replace")):
            names.update(re.findall(r"[A-Za-z_]\w*", expr))
    defines = {n: False for n in names if n not in ("and", "or", "not", "True", "False", "lang", "pp_ifdef", "pp_if")}
    defines.update({"_chromium": True, "is_win": True})
    root = grd_reader.Parse(str(grd), defines=defines, target_platform="win32", debug=False)
    found = []
    for node in root.Preorder():
        if isinstance(node, message.MessageNode):
            try:
                clique = node.GetCliques()[0]
                msg = clique.GetMessage()
                parts = [c if isinstance(c, str) else ("ph", c.GetPresentation()) for c in msg.GetContent()]
                found.append((clique.GetId(), parts, msg.GetMeaning() or ""))
            except Exception:
                continue
    return {"messages": found}

if answer(load):
    while True:
        line = sys.stdin.readline()
        if not line:
            break
        grd = Path(json.loads(line))
        answer(lambda: grd_messages(grd))
"#;

/// What GRIT answered.
pub enum Answer {
    Messages(Vec<Message>),
    /// A problem of the run: GRIT cannot be imported (or Python cannot be started).
    Problem(String),
}

/// The Python child process with the tree's GRIT imported.
pub struct Grit {
    child: Child,
    stdin: Option<ChildStdin>,
    stdout: BufReader<ChildStdout>,
    python: String,
}

impl Grit {
    /// Start Python and import the tree's GRIT, as the Python tool did before it looked at any GRD file; a problem
    /// of the run when it cannot.
    pub fn start(python: &[String], src: &Path) -> Result<Result<Grit, String>, Failure> {
        let Some((program, first)) = python.split_first() else {
            return Ok(Err("no Python to run the tree's GRIT".to_string()));
        };
        let mut command = Command::new(program);
        command.args(first).arg("-c").arg(SCRIPT).arg(src);
        command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit());
        let mut child = match command.spawn() {
            Ok(child) => child,
            Err(e) => {
                return Ok(Err(format!(
                    "cannot start {} for the tree's GRIT: {e}",
                    python.join(" ")
                )))
            }
        };
        let stdin = child.stdin.take();
        let stdout = BufReader::new(child.stdout.take().expect("a piped stdout"));
        let mut grit = Grit {
            child,
            stdin,
            stdout,
            python: python.join(" "),
        };
        match grit.answer()? {
            Answer::Problem(problem) => Ok(Err(problem)),
            Answer::Messages(_) => Ok(Ok(grit)),
        }
    }

    /// The messages of `grd`: (ID, the text in parts, meaning) for each.
    pub fn messages(&mut self, grd: &Path) -> Result<Answer, Failure> {
        let request = format!("{}\n", dumps(&Out::Text(grd.to_string_lossy().into_owned())));
        let sent = match self.stdin.as_mut() {
            Some(stdin) => stdin.write_all(request.as_bytes()).and_then(|_| stdin.flush()).is_ok(),
            None => false,
        };
        if !sent {
            return Err(self.unreadable());
        }
        self.answer()
    }

    fn unreadable(&mut self) -> Failure {
        self.stdin.take();
        let status = self
            .child
            .wait()
            .map(|s| s.to_string())
            .unwrap_or_else(|e| e.to_string());
        Failure::Crash(format!(
            "translation IDs: {} ended without an answer from the tree's GRIT ({status})",
            self.python
        ))
    }

    /// The script's next answer, what GRIT printed printed here.
    fn answer(&mut self) -> Result<Answer, Failure> {
        let text = loop {
            let mut line = Vec::new();
            match self.stdout.read_until(b'\n', &mut line) {
                Ok(0) | Err(_) => return Err(self.unreadable()),
                Ok(_) => {}
            }
            let line = String::from_utf8_lossy(&line).into_owned();
            match line.strip_prefix(MARK) {
                Some(answer) => break answer.trim_end().to_string(),
                None => print_now(&line),
            }
        };
        let Some(Json::Map(answer)) = Reader::new(&text).document() else {
            return Err(self.unreadable());
        };
        let field = |name: &str| answer.iter().find(|(key, _)| key == name).map(|(_, value)| value);
        if let Some(Json::Text(printed)) = field("printed") {
            print_now(printed);
        }
        if let Some(Json::Text(error)) = field("error") {
            return Err(Failure::Crash(error.trim_end_matches('\n').to_string()));
        }
        if let Some(Json::Text(error)) = field("import_error") {
            return Ok(Answer::Problem(error.clone()));
        }
        let Some(found) = field("messages") else {
            return Ok(Answer::Messages(Vec::new()));
        };
        let found = match found {
            Json::List(found) => found.iter().map(message).collect::<Option<Vec<Message>>>(),
            _ => None,
        };
        match found {
            Some(found) => Ok(Answer::Messages(found)),
            None => Err(self.unreadable()),
        }
    }
}

impl Drop for Grit {
    fn drop(&mut self) {
        // no more requests: the script ends
        self.stdin.take();
        let _ = self.child.wait();
    }
}

fn print_now(text: &str) {
    print!("{text}");
    let _ = io::stdout().flush();
}

/// One message as the script writes it: [id, [text or ["ph", presentation], ...], meaning].
fn message(item: &Json) -> Option<Message> {
    let Json::List(fields) = item else { return None };
    let [Json::Text(id), Json::List(parts), Json::Text(meaning)] = fields.as_slice() else {
        return None;
    };
    let parts = parts
        .iter()
        .map(|part| match part {
            Json::Text(text) => Some(Part::Text(text.clone())),
            Json::List(ph) => match ph.as_slice() {
                [_, Json::Text(presentation)] => Some(Part::Ph(presentation.clone())),
                _ => None,
            },
            _ => None,
        })
        .collect::<Option<Vec<Part>>>()?;
    Some(Message {
        id: id.clone(),
        parts,
        meaning: meaning.clone(),
    })
}

/// The JSON the script writes: objects, arrays, strings, true, false and null.
enum Json {
    Null,
    Bool,
    Text(String),
    List(Vec<Json>),
    Map(Vec<(String, Json)>),
}

struct Reader<'a> {
    b: &'a [u8],
    i: usize,
}

impl<'a> Reader<'a> {
    fn new(text: &'a str) -> Reader<'a> {
        Reader {
            b: text.as_bytes(),
            i: 0,
        }
    }

    fn document(&mut self) -> Option<Json> {
        let value = self.value(0)?;
        self.space();
        (self.i == self.b.len()).then_some(value)
    }

    fn space(&mut self) {
        while matches!(self.b.get(self.i), Some(b' ' | b'\t' | b'\n' | b'\r')) {
            self.i += 1;
        }
    }

    fn word(&mut self, word: &str, value: Json) -> Option<Json> {
        self.b[self.i..].starts_with(word.as_bytes()).then(|| {
            self.i += word.len();
            value
        })
    }

    fn value(&mut self, depth: usize) -> Option<Json> {
        if depth > 16 {
            return None;
        }
        self.space();
        match *self.b.get(self.i)? {
            b'"' => self.text().map(Json::Text),
            b'n' => self.word("null", Json::Null),
            b't' => self.word("true", Json::Bool),
            b'f' => self.word("false", Json::Bool),
            b'[' => {
                self.i += 1;
                let mut items = Vec::new();
                self.space();
                if self.b.get(self.i) == Some(&b']') {
                    self.i += 1;
                    return Some(Json::List(items));
                }
                loop {
                    items.push(self.value(depth + 1)?);
                    self.space();
                    match *self.b.get(self.i)? {
                        b',' => self.i += 1,
                        b']' => {
                            self.i += 1;
                            return Some(Json::List(items));
                        }
                        _ => return None,
                    }
                }
            }
            b'{' => {
                self.i += 1;
                let mut pairs = Vec::new();
                self.space();
                if self.b.get(self.i) == Some(&b'}') {
                    self.i += 1;
                    return Some(Json::Map(pairs));
                }
                loop {
                    self.space();
                    if self.b.get(self.i) != Some(&b'"') {
                        return None;
                    }
                    let key = self.text()?;
                    self.space();
                    if self.b.get(self.i) != Some(&b':') {
                        return None;
                    }
                    self.i += 1;
                    pairs.push((key, self.value(depth + 1)?));
                    self.space();
                    match *self.b.get(self.i)? {
                        b',' => self.i += 1,
                        b'}' => {
                            self.i += 1;
                            return Some(Json::Map(pairs));
                        }
                        _ => return None,
                    }
                }
            }
            _ => None,
        }
    }

    fn hex4(&mut self) -> Option<u32> {
        let digits = std::str::from_utf8(self.b.get(self.i..self.i + 4)?).ok()?;
        let value = u32::from_str_radix(digits, 16).ok()?;
        self.i += 4;
        Some(value)
    }

    /// A string; a lone surrogate (never in GRIT's text, which comes from XML) makes it unreadable.
    fn text(&mut self) -> Option<String> {
        self.i += 1;
        let mut out = Vec::new();
        loop {
            let c = *self.b.get(self.i)?;
            self.i += 1;
            match c {
                b'"' => return String::from_utf8(out).ok(),
                b'\\' => {
                    let escape = *self.b.get(self.i)?;
                    self.i += 1;
                    let c = match escape {
                        b'"' => '"',
                        b'\\' => '\\',
                        b'/' => '/',
                        b'b' => '\u{8}',
                        b'f' => '\u{c}',
                        b'n' => '\n',
                        b'r' => '\r',
                        b't' => '\t',
                        b'u' => {
                            let first = self.hex4()?;
                            let code = if (0xd800..0xdc00).contains(&first) {
                                if self.b.get(self.i..self.i + 2) != Some(b"\\u") {
                                    return None;
                                }
                                self.i += 2;
                                let second = self.hex4()?;
                                if !(0xdc00..0xe000).contains(&second) {
                                    return None;
                                }
                                0x10000 + ((first - 0xd800) << 10) + (second - 0xdc00)
                            } else {
                                first
                            };
                            char::from_u32(code)?
                        }
                        _ => return None,
                    };
                    let mut buf = [0u8; 4];
                    out.extend_from_slice(c.encode_utf8(&mut buf).as_bytes());
                }
                c if c < 0x20 => return None,
                c => out.push(c),
            }
        }
    }
}
