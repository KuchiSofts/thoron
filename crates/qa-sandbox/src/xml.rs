// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! What the Sandbox scripts read through PowerShell's `[xml]`: an XML document's elements, their attributes and
//! their text, and the way PowerShell's XML adapter finds them (`$xml.rss.channel.item`: by local name, the
//! prefix left out, case ignored). Only what a feed needs: no DTD is read, and the entities are XML's own five
//! and character references.

/// An element: its name as written (prefix included), its attributes in order, what is in it.
#[derive(Clone, Debug, PartialEq)]
pub struct Element {
    pub name: String,
    pub attributes: Vec<(String, String)>,
    pub children: Vec<Element>,
    /// The text in it (its own, not its children's), entities read.
    pub text: String,
}

/// A name without its prefix (`sparkle:version` is `version`).
pub fn local(name: &str) -> &str {
    name.rsplit(':').next().unwrap_or(name)
}

impl Element {
    /// The child elements of this local name (case ignored), in order.
    pub fn named<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a Element> + 'a {
        self.children
            .iter()
            .filter(move |c| local(&c.name).eq_ignore_ascii_case(name))
    }

    /// The value of the attribute of this local name (case ignored).
    pub fn attribute(&self, name: &str) -> Option<&str> {
        self.attributes
            .iter()
            .find(|(n, _)| local(n).eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }
}

/// The most elements one in another that are read.
pub const MOST_DEPTH: usize = 256;

struct Reader<'a> {
    text: &'a str,
    at: usize,
}

impl<'a> Reader<'a> {
    fn rest(&self) -> &'a str {
        &self.text[self.at..]
    }

    fn skip_space(&mut self) {
        let rest = self.rest();
        self.at += rest.len() - rest.trim_start_matches([' ', '\t', '\r', '\n']).len();
    }

    /// Up to and past `end`. Err: it is not there.
    fn past(&mut self, end: &str) -> Result<&'a str, String> {
        let rest = self.rest();
        let found = rest.find(end).ok_or_else(|| ended(&[]))?;
        self.at += found + end.len();
        Ok(&rest[..found])
    }

    fn name(&mut self) -> Result<&'a str, String> {
        let rest = self.rest();
        let len = rest
            .find(|c: char| c.is_whitespace() || matches!(c, '/' | '>' | '=' | '<'))
            .unwrap_or(rest.len());
        if len == 0 {
            return Err("Name cannot begin with the given character.".into());
        }
        self.at += len;
        Ok(&rest[..len])
    }

    /// A comment, a processing instruction, a DOCTYPE or CDATA where one starts; true when one was passed. CDATA's
    /// text is added to `text`.
    fn other(&mut self, text: &mut String) -> Result<bool, String> {
        let rest = self.rest();
        if rest.starts_with("<!--") {
            self.at += 4;
            self.past("-->")?;
        } else if rest.starts_with("<?") {
            self.at += 2;
            self.past("?>")?;
        } else if rest.starts_with("<![CDATA[") {
            self.at += 9;
            text.push_str(self.past("]]>")?);
        } else if rest.starts_with("<!") {
            // a DOCTYPE, its internal subset included
            let mut depth = 0;
            for (i, c) in rest.char_indices() {
                match c {
                    '[' => depth += 1,
                    ']' => depth -= 1,
                    '>' if depth == 0 => {
                        self.at += i + 1;
                        return Ok(true);
                    }
                    _ => {}
                }
            }
            return Err(ended(&[]));
        } else {
            return Ok(false);
        }
        Ok(true)
    }

    fn element(&mut self, open: &mut Vec<String>) -> Result<Element, String> {
        // each level is a call: a document from the network may not run the stack out
        if open.len() >= MOST_DEPTH {
            return Err("The document is nested too deeply.".into());
        }
        self.at += 1; // '<'
        let name = self.name()?.to_string();
        let mut attributes = Vec::new();
        loop {
            self.skip_space();
            let rest = self.rest();
            if rest.starts_with("/>") {
                self.at += 2;
                return Ok(Element {
                    name,
                    attributes,
                    children: Vec::new(),
                    text: String::new(),
                });
            }
            if rest.starts_with('>') {
                self.at += 1;
                break;
            }
            if rest.is_empty() {
                return Err(ended(open));
            }
            let key = self.name()?.to_string();
            self.skip_space();
            if !self.rest().starts_with('=') {
                return Err(format!("'{key}' is missing its value."));
            }
            self.at += 1;
            self.skip_space();
            let quote = self.rest().chars().next().ok_or_else(|| ended(open))?;
            if quote != '"' && quote != '\'' {
                return Err(format!(
                    "'{quote}' is an unexpected token. The expected token is '\"' or '''."
                ));
            }
            self.at += 1;
            let value = self.past(&quote.to_string())?;
            attributes.push((key, entities(value)?));
        }
        open.push(name.clone());
        let mut children = Vec::new();
        let mut text = String::new();
        loop {
            let rest = self.rest();
            if rest.is_empty() {
                return Err(ended(open));
            }
            if let Some(after) = rest.strip_prefix("</") {
                let len = after.find('>').ok_or_else(|| ended(open))?;
                let closing = after[..len].trim_end();
                if closing != name {
                    return Err(format!(
                        "The '{name}' start tag does not match the end tag of '{closing}'."
                    ));
                }
                self.at += 2 + len + 1;
                open.pop();
                return Ok(Element {
                    name,
                    attributes,
                    children,
                    text,
                });
            }
            if self.other(&mut text)? {
                continue;
            }
            if rest.starts_with('<') {
                children.push(self.element(open)?);
                continue;
            }
            let len = rest.find('<').unwrap_or(rest.len());
            text.push_str(&entities(&rest[..len])?);
            self.at += len;
        }
    }
}

/// .NET's words for a document that ends before its elements do.
fn ended(open: &[String]) -> String {
    if open.is_empty() {
        return "Unexpected end of file has occurred.".into();
    }
    let names: Vec<&str> = open.iter().rev().map(String::as_str).collect();
    format!(
        "Unexpected end of file has occurred. The following elements are not closed: {}.",
        names.join(", ")
    )
}

/// The entities of a text read: XML's five and character references.
fn entities(text: &str) -> Result<String, String> {
    let mut out = String::new();
    let mut rest = text;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        let after = &rest[at + 1..];
        let end = after.find(';').ok_or("An error occurred while parsing EntityName.")?;
        let name = &after[..end];
        let c = match name {
            "lt" => '<',
            "gt" => '>',
            "amp" => '&',
            "quot" => '"',
            "apos" => '\'',
            _ => {
                let code = if let Some(hex) = name.strip_prefix("#x") {
                    u32::from_str_radix(hex, 16).ok()
                } else if let Some(dec) = name.strip_prefix('#') {
                    dec.parse().ok()
                } else {
                    return Err(format!("Reference to undeclared entity '{name}'."));
                };
                code.and_then(char::from_u32)
                    .ok_or_else(|| format!("Invalid character reference '&{name};'."))?
            }
        };
        out.push(c);
        rest = &after[end + 1..];
    }
    out.push_str(rest);
    Ok(out)
}

/// `[xml]$text`: the document's element. Err: why the text is not a document (.NET's words for the common cases).
pub fn parse(text: &str) -> Result<Element, String> {
    let mut reader = Reader {
        text: text.strip_prefix('\u{feff}').unwrap_or(text),
        at: 0,
    };
    let mut ignored = String::new();
    loop {
        reader.skip_space();
        if !reader.other(&mut ignored)? {
            break;
        }
    }
    if !reader.rest().starts_with('<') {
        return Err(if reader.rest().is_empty() {
            "Root element is missing.".into()
        } else {
            "Data at the root level is invalid.".into()
        });
    }
    let root = reader.element(&mut Vec::new())?;
    loop {
        reader.skip_space();
        if reader.rest().is_empty() {
            return Ok(root);
        }
        if !reader.other(&mut ignored)? {
            return Err("There are multiple root elements.".into());
        }
    }
}
