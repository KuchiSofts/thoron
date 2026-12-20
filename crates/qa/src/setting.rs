// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! A setting under test (ROADMAP Q.12 to Q.15): the same build started with more switches, or with preferences
//! written into its new profile before it starts. Each one is a JSON file of its own,
//! `tools/qa/settings/<name>.json`:
//!
//! ```json
//! {"name": "quic-off", "about": "HTTP/3 off", "switches": ["--disable-quic"],
//!  "local_state": {}, "preferences": {"net.network_prediction_options": 2}}
//! ```
//!
//! `local_state` goes into the user data folder's `Local State`, `preferences` into the profile's `Preferences`;
//! "a.b.c" names a value inside dictionaries. A written `Preferences` changes more than its one value: the browser
//! then takes the profile for one made before (`Profile::IsNewProfile` is false, and its `created_by_version`
//! stays 1.0.0.0), so a setting with `preferences` is compared with a control that writes the default value of
//! the same preference (`preload-standard` for `preload-off`), never with the build started on an empty profile.
//! A run that measured a setting records it, and the release gates refuse such a run, so a report never takes a
//! setting's numbers for the build's own.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use thoron_common::pyjson::{json, Map, Value};

use crate::error::{Error, Result};
use crate::{files, py};

/// Switches the harness decides: a setting that gave them would move the throwaway profile (or point at the
/// person's own one), the DevTools connection the harness reads, the window, or where the requests go. Every
/// `--remote-debugging-` switch is one of them too.
pub const HARNESS_SWITCHES: [&str; 7] = [
    "--user-data-dir",
    "--profile-directory",
    "--remote-allow-origins",
    "--headless",
    "--host-resolver-rules",
    "--proxy-server",
    "--proxy-pac-url",
];

/// Switches no setting gives: they turn a protection off, or load code from outside the build.
pub const UNSAFE_SWITCHES: [&str; 4] = [
    "--no-sandbox",
    "--disable-web-security",
    "--disable-site-isolation-trials",
    "--load-extension",
];

/// The file an inherited patch reads more switches from at start, and adds after the ones the browser was given.
pub const FLAGS_FILE: &str = "thoron-flags.conf";

/// Lists Chromium reads from one switch each, with the switch of the same kind that does the opposite. Chromium
/// keeps only the last of a switch given twice (`CommandLine::AppendSwitchNative`), and on Windows a switch's name
/// in any case is the same switch, so two of them are joined into one.
const LISTS: [(&str, &str); 4] = [
    ("--enable-features", "--disable-features"),
    ("--disable-features", "--enable-features"),
    ("--enable-blink-features", "--disable-blink-features"),
    ("--disable-blink-features", "--enable-blink-features"),
];

/// The keys a setting's file may have.
const KEYS: [&str; 5] = ["name", "about", "switches", "local_state", "preferences"];

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Setting {
    /// Empty for the build as it ships.
    pub name: String,
    pub switches: Vec<String>,
    pub local_state: Map,
    pub preferences: Map,
}

/// The name of a switch (`--a=b` gives `--a`).
fn switch_name(switch: &str) -> &str {
    switch.split('=').next().unwrap_or(switch)
}

/// The feature a list entry names: `*Name:param/value` and `Name<Trial` give `Name`.
fn feature(entry: &str) -> &str {
    let entry = entry.trim().trim_start_matches('*');
    entry.split([':', '<']).next().unwrap_or(entry)
}

/// The list switch an argument is (its name in any case), and its entries.
fn list_of(arg: &str) -> Option<(&'static str, Vec<&str>)> {
    let (name, value) = arg.split_once('=')?;
    let (list, _) = LISTS.iter().find(|(list, _)| list.eq_ignore_ascii_case(name))?;
    Some((*list, value.split(',').filter(|e| !e.trim().is_empty()).collect()))
}

/// `base` with `extra` added. The lists Chromium reads once are joined into one switch each, and the last mention
/// of a feature wins: an entry drops every earlier entry of the same feature in both lists of its kind (the
/// features, or the Blink features), whatever its parameters, so `extra` wins over the base and a later switch of
/// `extra` over an earlier one. The other switches of `extra` follow the base's.
pub fn merge_switches(base: &[String], extra: &[String]) -> Vec<String> {
    let mut lists: Vec<(&str, Vec<String>)> = LISTS.iter().map(|(name, _)| (*name, Vec::new())).collect();
    let mut out = Vec::new();
    for arg in base.iter().chain(extra) {
        let Some((name, entries)) = list_of(arg) else {
            out.push(arg.clone());
            continue;
        };
        let opposite = LISTS.iter().find(|(n, _)| *n == name).map_or("", |(_, o)| *o);
        for entry in entries {
            let entry = entry.trim().to_string();
            for (list, held) in lists.iter_mut() {
                if *list == name || *list == opposite {
                    held.retain(|e| feature(e) != feature(&entry));
                }
            }
            lists
                .iter_mut()
                .find(|(n, _)| *n == name)
                .expect("a list of LISTS")
                .1
                .push(entry);
        }
    }
    for (name, entries) in lists {
        if !entries.is_empty() {
            out.push(format!("{name}={}", entries.join(",")));
        }
    }
    out
}

/// `args` with a switch given twice in the same way kept once; an error when a switch's name (in any case) comes
/// twice with different values, as Chromium would quietly keep only the last.
fn without_twice(args: Vec<String>) -> Result<Vec<String>> {
    let mut seen: Vec<(String, String)> = Vec::new();
    let mut out = Vec::new();
    for arg in args {
        if !arg.starts_with("--") {
            out.push(arg);
            continue;
        }
        let name = switch_name(&arg).to_ascii_lowercase();
        let value = arg[switch_name(&arg).len()..].to_string();
        match seen.iter().find(|(n, _)| *n == name) {
            Some((_, v)) if *v == value => {}
            Some((_, v)) => {
                return Err(Error::Value(format!(
                    "the browser would be given {name} twice ({name}{v} and {arg}), and Chromium keeps only the \
                     last: give it once"
                )))
            }
            None => {
                seen.push((name, value));
                out.push(arg);
            }
        }
    }
    Ok(out)
}

/// The files the browser would read more switches from ([`FLAGS_FILE`]), of those that exist: on Windows beside
/// the program and in `%APPDATA%\Thoron`, on Linux `$XDG_CONFIG_HOME/thoron` (`~/.config/thoron`), which the
/// launcher script reads. `env` reads an environment variable.
pub fn flags_files_with(browser: &Path, env: impl Fn(&str) -> Option<OsString>) -> Vec<PathBuf> {
    let mut places = Vec::new();
    if cfg!(windows) {
        if let Some(dir) = browser.parent() {
            places.push(dir.join(FLAGS_FILE));
        }
        if let Some(appdata) = env("APPDATA").filter(|v| !v.is_empty()) {
            places.push(PathBuf::from(appdata).join("Thoron").join(FLAGS_FILE));
        }
    } else {
        let config = env("XDG_CONFIG_HOME")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .or_else(|| env("HOME").map(|home| PathBuf::from(home).join(".config")));
        if let Some(config) = config {
            places.push(config.join("thoron").join(FLAGS_FILE));
        }
    }
    places.into_iter().filter(|p| p.exists()).collect()
}

/// An error naming the first [`flags_files_with`] file that exists for `browser`: its switches would be added to
/// the tool's, unseen, so nothing measured would be the build as the tool started it.
pub fn refuse_flags_files(browser: &Path) -> Result<()> {
    match flags_files_with(browser, |name| std::env::var_os(name)).first() {
        Some(file) => Err(Error::Value(format!(
            "{} exists: the browser adds the switches in it to the ones the tool gives; move it away while \
             measuring",
            file.display()
        ))),
        None => Ok(()),
    }
}

/// An error when one preference name holds another ("a" and "a.b"), or has an empty part: both could not be set.
fn check_pref_names(prefs: &Map, key: &str) -> Result<()> {
    let names: Vec<String> = prefs.keys().map(|k| k.to_string_lossy()).collect();
    for name in &names {
        if name.split('.').any(str::is_empty) {
            return Err(Error::Value(format!("{key}: {name:?} is not a preference name")));
        }
        if let Some(inner) = names.iter().find(|other| other.starts_with(&format!("{name}."))) {
            return Err(Error::Value(format!(
                "{key}: {name:?} and {inner:?} set the same place: give one"
            )));
        }
    }
    Ok(())
}

/// `prefs` (dotted names) set in the JSON file `path`, which keeps everything else it holds; made when missing.
fn merge_prefs(path: &Path, prefs: &Map) -> Result<()> {
    let mut tree = match files::read_text(path) {
        Ok(text) => py::loads(&text)?
            .into_object()
            .ok_or_else(|| Error::Value(format!("{}: not a JSON object", path.display())))?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Map::new(),
        Err(e) => return Err(e.into()),
    };
    for (name, value) in prefs.iter() {
        let name = name.to_string_lossy();
        let parts: Vec<&str> = name.split('.').collect();
        let (last, parents) = parts.split_last().expect("split gives at least one part");
        let mut node = &mut tree;
        for part in parents {
            let child = node.entry(*part).or_insert_with(|| Value::Map(Map::new()));
            node = child.as_object_mut().ok_or_else(|| {
                Error::Value(format!(
                    "{}: {name} names a value inside one that is not a dictionary",
                    path.display()
                ))
            })?;
        }
        node.insert((*last).into(), value.clone());
    }
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    files::write_text(path, &py::dumps(&Value::Map(tree)))?;
    Ok(())
}

impl Setting {
    /// Switches given on a tool's command line (`--switch`, `--browser-arg`), as a setting of their own.
    pub fn of_switches(switches: &[String]) -> Result<Setting> {
        let setting = Setting {
            name: if switches.is_empty() {
                String::new()
            } else {
                "switches".into()
            },
            switches: switches.to_vec(),
            ..Setting::default()
        };
        setting.check_switches()?;
        Ok(setting)
    }

    /// A setting's file, as text.
    pub fn parse(text: &str) -> Result<Setting> {
        let value = py::loads(text)?;
        let map = value
            .as_object()
            .ok_or_else(|| Error::Value("a setting is a JSON object".into()))?;
        if let Some(key) = map.keys().find(|k| !KEYS.contains(&k.to_string_lossy().as_str())) {
            return Err(Error::Value(format!(
                "a setting has no key {}: it has {}",
                key.repr(),
                KEYS.join(", ")
            )));
        }
        let name = map.get("name").and_then(Value::as_str).unwrap_or("").to_string();
        let good_name = (1..=40).contains(&name.len())
            && name
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-');
        if !good_name {
            return Err(Error::Value(format!(
                "a setting's name is 1 to 40 of a-z, 0-9 and -, not {name:?}"
            )));
        }
        let switches = match map.get("switches") {
            None => Vec::new(),
            Some(list) => list
                .as_list()
                .ok_or_else(|| Error::Value("switches is a list of strings".into()))?
                .iter()
                .map(|s| s.as_str().map(str::to_string))
                .collect::<Option<Vec<String>>>()
                .ok_or_else(|| Error::Value("switches is a list of strings".into()))?,
        };
        let prefs = |key: &str| -> Result<Map> {
            match map.get(key) {
                None => Ok(Map::new()),
                Some(v) => v
                    .as_object()
                    .cloned()
                    .ok_or_else(|| Error::Value(format!("{key} is an object of preferences"))),
            }
        };
        let setting = Setting {
            name,
            switches,
            local_state: prefs("local_state")?,
            preferences: prefs("preferences")?,
        };
        check_pref_names(&setting.local_state, "local_state")?;
        check_pref_names(&setting.preferences, "preferences")?;
        setting.check_switches()?;
        if setting.record().is_none() {
            return Err(Error::Value(format!(
                "the setting {} changes nothing: give switches, local_state or preferences",
                setting.name
            )));
        }
        Ok(setting)
    }

    /// The setting in `file`.
    pub fn read(file: &Path) -> Result<Setting> {
        let text = files::read_text(file).map_err(|e| Error::Os(format!("{}: {e}", file.display())))?;
        Setting::parse(&text).map_err(|e| Error::Value(format!("{}: {e}", file.display())))
    }

    fn check_switches(&self) -> Result<()> {
        for switch in &self.switches {
            let name = switch_name(switch).to_ascii_lowercase();
            if !switch.starts_with("--") || name == "--" {
                return Err(Error::Value(format!(
                    "{switch:?} is not a switch (--name or --name=value)"
                )));
            }
            if HARNESS_SWITCHES.contains(&name.as_str()) || name.starts_with("--remote-debugging-") {
                return Err(Error::Value(format!("{switch:?}: the harness gives {name} itself")));
            }
            if UNSAFE_SWITCHES.contains(&name.as_str()) {
                return Err(Error::Value(format!(
                    "{switch:?}: a setting may not give {name}, which turns a protection off or loads code from \
                     outside the build"
                )));
            }
        }
        Ok(())
    }

    /// This setting with more switches from the command line.
    pub fn with_switches(mut self, switches: &[String]) -> Result<Setting> {
        if self.name.is_empty() && !switches.is_empty() {
            self.name = "switches".into();
        }
        self.switches.extend(switches.iter().cloned());
        self.check_switches()?;
        Ok(self)
    }

    /// The command line `base` with this setting's switches ([`merge_switches`]); an error when it would give a
    /// switch twice with different values. A tool calls it on its command line before anything starts.
    pub fn args(&self, base: &[String]) -> Result<Vec<String>> {
        if self.switches.is_empty() {
            return Ok(base.to_vec());
        }
        without_twice(merge_switches(base, &self.switches))
    }

    /// Writes the setting's preferences into a user data folder before the browser starts on it: `local_state`
    /// into its `Local State`, `preferences` into the `Preferences` of its profile `profile` ("Default").
    pub fn write_prefs(&self, user_data: &Path, profile: &str) -> Result<()> {
        if !self.local_state.is_empty() {
            merge_prefs(&user_data.join("Local State"), &self.local_state)?;
        }
        if !self.preferences.is_empty() {
            merge_prefs(&user_data.join(profile).join("Preferences"), &self.preferences)?;
        }
        Ok(())
    }

    /// What a run's result keeps of the setting; `None` for the build as it ships.
    pub fn record(&self) -> Option<Value> {
        if self.switches.is_empty() && self.local_state.is_empty() && self.preferences.is_empty() {
            return None;
        }
        let mut out = Map::new();
        out.insert("name".into(), json!(self.name));
        out.insert(
            "switches".into(),
            Value::List(self.switches.iter().map(|s| json!(s)).collect()),
        );
        out.insert("local_state".into(), Value::Map(self.local_state.clone()));
        out.insert("preferences".into(), Value::Map(self.preferences.clone()));
        Some(Value::Map(out))
    }

    /// The setting a result recorded ([`Setting::record`]).
    pub fn of_record(record: &Value) -> Setting {
        let prefs = |key: &str| record.get(key).and_then(Value::as_object).cloned().unwrap_or_default();
        Setting {
            name: record.get("name").and_then(Value::as_str).unwrap_or("").to_string(),
            switches: record
                .get("switches")
                .and_then(Value::as_list)
                .unwrap_or_default()
                .iter()
                .filter_map(|s| s.as_str().map(str::to_string))
                .collect(),
            local_state: prefs("local_state"),
            preferences: prefs("preferences"),
        }
    }

    /// One line for a report: the name and what it changes.
    pub fn said(&self) -> String {
        let mut parts: Vec<String> = self.switches.clone();
        for (file, prefs) in [("Local State", &self.local_state), ("Preferences", &self.preferences)] {
            for (name, value) in prefs.iter() {
                parts.push(format!("{file} {} = {}", name.to_string_lossy(), py::dumps(value)));
            }
        }
        format!("{}: {}", self.name, parts.join(", "))
    }
}
