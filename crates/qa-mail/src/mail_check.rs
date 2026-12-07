// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! `thoron-qa-mail mail-check`: Thoron M-Notifier, Thoron's mail notifier, checked end to end and offline (ROADMAP
//! P5.75, P5.76): a local server stands in for Gmail's feeds, the notifier's menu is opened as a tab and asked
//! what it shows. The whole text is [`crate::texts::MAIL_DOC`]. The feeds made up, the server and the page's
//! script are in thoron-qa (`mail_check`), which the other mail checks share.

use std::io::Write;
use std::path::Path;
use std::sync::LazyLock;

use thoron_common::pyjson::{json, Value};
use thoron_qa::adblock_site_switch_check::{close_browser, devtools_port, open};
use thoron_qa::cdp::WebSocket;
use thoron_qa::error::Result;
use thoron_qa::mail_check::{entry, feed, now_utc, Gmail, GET_STATE, MENU_URL, PRIMARY};
use thoron_qa::mail_imap_check::{loads_or, reply_value, send_expression};
use thoron_qa::{bench, files, py};

use crate::common::{
    at, caught, count, get, get_none, get_or, items, len, list, nth, tuple, type_error, type_name, verdict, EMPTY,
    NO_ITEMS,
};

/// How long a look at the feeds is given (s).
pub const LOOK_S: f64 = 4.0;

/// The notifier's settings as it comes.
pub static DEFAULT_CHOICES: LazyLock<Value> = LazyLock::new(|| {
    json!({"sound": "on", "count": "new", "open": "reuse", "messages": "off", "which": "inbox",
           "place": "toolbar", "toolbar-position": "extensions", "address-position": "icons"})
});

/// `dict(DEFAULT_CHOICES, **changes)`.
pub fn choices_with(changes: &[(&str, &str)]) -> Value {
    let mut out = DEFAULT_CHOICES.clone();
    for (k, v) in changes {
        out[*k] = json!(v);
    }
    out
}

fn eq(a: &Value, b: &Value) -> bool {
    py::eq(a, b)
}

/// `(a["email"], a["unread"], len(a["latest"]))` of every account.
fn found_accounts(state: &Value) -> Result<Vec<(Value, Value, usize)>> {
    items(get_or(state, "accounts", &NO_ITEMS))
        .iter()
        .map(|a| {
            Ok((
                at(a, "email")?.clone(),
                at(a, "unread")?.clone(),
                len(at(a, "latest")?)?,
            ))
        })
        .collect()
}

fn repr_found(found: &[(Value, Value, usize)]) -> String {
    list(
        &found
            .iter()
            .map(|(e, u, n)| tuple(&[py::repr(e), py::repr(u), n.to_string()]))
            .collect::<Vec<_>>(),
    )
}

/// `accounts_problems(state)`: the two accounts with their counts, nothing new at the first look, the settings
/// as they come, no notices.
pub fn accounts_problems(state: &Value) -> Result<Vec<String>> {
    let got = found_accounts(state)?;
    let want = "[('alice@example.com', 3, 2), ('bob@example.com', 0, 0)]";
    let same = got.len() == 2
        && eq(&got[0].0, &json!("alice@example.com"))
        && eq(&got[0].1, &json!(3))
        && got[0].2 == 2
        && eq(&got[1].0, &json!("bob@example.com"))
        && eq(&got[1].1, &json!(0))
        && got[1].2 == 0;
    let mut out = Vec::new();
    if !same {
        out.push(format!("accounts: found {}, not {want}", repr_found(&got)));
    }
    if !eq(get_none(state, "total"), &json!(3)) {
        out.push(format!(
            "accounts: the total is {}, not 3",
            py::str(get_none(state, "total"))
        ));
    }
    let accounts = get(state, "accounts");
    let latest = if accounts.is_some_and(py::truthy) {
        let first = nth(accounts.unwrap_or(&NO_ITEMS), 0)?;
        get_or(first, "latest", &NO_ITEMS).clone()
    } else {
        Value::List(Vec::new())
    };
    if py::truthy(&latest) {
        let first = nth(&latest, 0)?;
        let wrong = !eq(get_none(first, "from"), &json!("Sender 1")) || {
            match get(first, "link").unwrap_or(&json!("")) {
                Value::Str(link) => !link.starts_with("https://"),
                other => {
                    return Err(type_error(format!(
                        "'{}' object has no attribute 'startswith'",
                        type_name(other)
                    )))
                }
            }
        };
        if wrong {
            out.push(format!("accounts: the first message reads {}", py::repr(first)));
        }
    }
    let any_new = items(get_or(state, "accounts", &NO_ITEMS))
        .iter()
        .any(|a| py::truthy(get_none(a, "new")));
    if !eq(get_none(state, "totalNew"), &json!(0)) || any_new {
        out.push(format!(
            "accounts: mail there at the first look counts as new ({})",
            py::str(get_none(state, "totalNew"))
        ));
    }
    if !eq(get_none(state, "choices"), &DEFAULT_CHOICES) {
        out.push(format!(
            "accounts: the settings are {}, not {}",
            py::str(get_none(state, "choices")),
            py::str(&DEFAULT_CHOICES)
        ));
    }
    if !matches!(get(state, "notify"), Some(Value::Bool(false))) {
        out.push(format!(
            "accounts: notices are {} before anyone asked for them",
            py::str(get_none(state, "notify"))
        ));
    }
    Ok(out)
}

/// `alerts_problems(first, quiet, loud)`: `first` after the first new mail, as the M-Notifier comes; `quiet`
/// before, `loud` after new mail with the notice on and the sound off.
pub fn alerts_problems(first: &Value, quiet: &Value, loud: &Value) -> Result<Vec<String>> {
    let mut out = Vec::new();
    if !eq(get_none(first, "sounds"), &json!(1)) || !eq(get_none(first, "notices"), &json!(0)) {
        out.push(format!(
            "alerts: as it comes, new mail made {} sound(s) and {} notice(s), not 1 and 0",
            py::str(get_none(first, "sounds")),
            py::str(get_none(first, "notices"))
        ));
    }
    if !eq(get_none(loud, "sounds"), get_none(quiet, "sounds"))
        || count(loud, "notices")? - count(quiet, "notices")? != 1
    {
        out.push(format!(
            "alerts: with the notice on and the sound off, sounds went from {} to {} and notices from {} to {}",
            py::str(get_none(quiet, "sounds")),
            py::str(get_none(loud, "sounds")),
            py::str(get_none(quiet, "notices")),
            py::str(get_none(loud, "notices"))
        ));
    }
    Ok(out)
}

/// `new_problems(state)`: a message the server added is found and is new.
pub fn new_problems(state: &Value) -> Result<Vec<String>> {
    let accounts = items(get_or(state, "accounts", &NO_ITEMS));
    let first_ok = match accounts.first() {
        None => false,
        Some(a) => eq(at(a, "unread")?, &json!(4)) && len(at(a, "latest")?)? == 3,
    };
    if !first_ok {
        return Ok(vec![format!(
            "new: after a new message, {}",
            repr_found(&found_accounts(state)?)
        )]);
    }
    let first = &accounts[0];
    let marks: Vec<bool> = items(at(first, "latest")?)
        .iter()
        .map(|m| py::truthy(get_none(m, "isNew")))
        .collect();
    if !eq(get_none(first, "new"), &json!(1))
        || !eq(get_none(state, "totalNew"), &json!(1))
        || marks != [true, false, false]
    {
        let marks: Vec<String> = marks.iter().map(|m| if *m { "True" } else { "False" }.into()).collect();
        return Ok(vec![format!(
            "new: {} new ({} in all), marked {}, not 1 and [True, False, False]",
            py::str(get_none(first, "new")),
            py::str(get_none(state, "totalNew")),
            list(&marks)
        )]);
    }
    Ok(Vec::new())
}

/// `seen_problems(state)`: the inbox opened, its new mail is counted from then.
pub fn seen_problems(state: &Value) -> Result<Vec<String>> {
    let accounts = items(get_or(state, "accounts", &NO_ITEMS));
    let ok = match accounts.first() {
        None => false,
        Some(a) => {
            eq(get_none(a, "new"), &json!(0))
                && eq(get_none(state, "totalNew"), &json!(0))
                && eq(at(a, "unread")?, &json!(4))
        }
    };
    if ok {
        return Ok(Vec::new());
    }
    let found: Vec<String> = accounts
        .iter()
        .map(|a| {
            Ok(tuple(&[
                py::repr(at(a, "email")?),
                py::repr(get_none(a, "new")),
                py::repr(at(a, "unread")?),
            ]))
        })
        .collect::<Result<_>>()?;
    Ok(vec![format!(
        "seen: after the inbox was opened, (address, new, unread) {}, not 0 new and 4 unread",
        list(&found)
    )])
}

/// `settings_problems(changed, refused, unwatched, back)`.
pub fn settings_problems(changed: &Value, refused: &Value, unwatched: &Value, back: &Value) -> Vec<String> {
    let mut out = Vec::new();
    let want = choices_with(&[("place", "address"), ("count", "unread")]);
    if !eq(get_none(changed, "choices"), &want) {
        out.push(format!(
            "settings: after a change they are {}, not {}",
            py::str(get_none(changed, "choices")),
            py::str(&want)
        ));
    }
    if !eq(get_none(refused, "choices"), &want) {
        out.push(format!(
            "settings: a value not known changed them to {}",
            py::str(get_none(refused, "choices"))
        ));
    }
    let accounts = get(unwatched, "accounts").filter(|a| py::truthy(a));
    let first = accounts
        .and_then(|a| a.as_array())
        .and_then(|a| a.first())
        .unwrap_or(&EMPTY);
    if !matches!(get(first, "watched"), Some(Value::Bool(false)))
        || !eq(get_none(unwatched, "total"), &json!(0))
        || !eq(get_none(unwatched, "totalNew"), &json!(0))
    {
        out.push(format!(
            "settings: an account not watched: watched {}, total {}, not False and 0",
            py::str(get_none(first, "watched")),
            py::str(get_none(unwatched, "total"))
        ));
    }
    if !eq(get_none(back, "choices"), &DEFAULT_CHOICES) || !eq(get_none(back, "total"), &json!(4)) {
        out.push(format!(
            "settings: put back, they are {} with {} unread",
            py::str(get_none(back, "choices")),
            py::str(get_none(back, "total"))
        ));
    }
    out
}

/// Alice's account of a state ({} when it is not there).
fn alice(state: &Value) -> Result<&Value> {
    for a in items(get_or(state, "accounts", &NO_ITEMS)) {
        if eq(at(a, "email")?, &json!("alice@example.com")) {
            return Ok(a);
        }
    }
    Ok(&EMPTY)
}

/// `sorted(spam) == ["Prize", "Winner"]`: a TypeError when what is sorted is not all texts.
fn spam_is_prize_and_winner(spam: &[Value]) -> Result<bool> {
    let mut sorted: Vec<String> = Vec::new();
    for s in spam {
        match s {
            Value::Str(text) => sorted.push(text.to_string_lossy()),
            other if spam.len() > 1 => {
                return Err(type_error(format!(
                    "'<' not supported between instances of '{}' and 'str'",
                    type_name(other)
                )))
            }
            _ => return Ok(false),
        }
    }
    sorted.sort();
    Ok(sorted == ["Prize", "Winner"])
}

/// `which_problems(primary, everything, unknown, inbox)`: Alice's inbox has 5 unread, its Primary tab 1, her spam
/// 2.
pub fn which_problems(primary: &Value, everything: &Value, unknown: &Value, inbox: &Value) -> Result<Vec<String>> {
    let mut out = Vec::new();
    if !eq(get_none(alice(primary)?, "unread"), &json!(1)) {
        out.push(format!(
            "which: only the Primary tab: {} unread, not 1",
            py::str(get_none(alice(primary)?, "unread"))
        ));
    }
    let all = alice(everything)?;
    let spam: Vec<Value> = items(get_or(all, "latest", &NO_ITEMS))
        .iter()
        .filter(|m| py::truthy(get_none(m, "spam")))
        .map(|m| get_none(m, "subject").clone())
        .collect();
    if !eq(get_none(all, "unread"), &json!(7)) || !spam_is_prize_and_winner(&spam)? {
        out.push(format!(
            "which: the inbox and spam: {} unread with spam {}, not 7 with ['Prize', 'Winner']",
            py::str(get_none(all, "unread")),
            list(&spam.iter().map(py::repr).collect::<Vec<_>>())
        ));
    }
    if !eq(get_none(alice(unknown)?, "unread"), &json!(5)) {
        out.push(format!(
            "which: the Primary tab's feed not known: {} unread, not the inbox's 5",
            py::str(get_none(alice(unknown)?, "unread"))
        ));
    }
    let whole = alice(inbox)?;
    let any_spam = items(get_or(whole, "latest", &NO_ITEMS))
        .iter()
        .any(|m| py::truthy(get_none(m, "spam")));
    if !eq(get_none(whole, "unread"), &json!(5)) || any_spam {
        out.push(format!(
            "which: the whole inbox again: {} unread, not 5 without spam",
            py::str(get_none(whole, "unread"))
        ));
    }
    Ok(out)
}

/// `links_problems(state)`: a message whose link leads off Gmail is shown without the link.
pub fn links_problems(state: &Value) -> Result<Vec<String>> {
    let accounts = items(get_or(state, "accounts", &NO_ITEMS));
    let latest = match accounts.first() {
        Some(a) => items(at(a, "latest")?).to_vec(),
        None => Vec::new(),
    };
    let links: Vec<Value> = latest
        .iter()
        .filter(|m| eq(get_none(m, "subject"), &json!("Elsewhere")))
        .map(|m| get_none(m, "link").clone())
        .collect();
    if links.len() != 1 || !eq(&links[0], &json!("")) {
        return Ok(vec![format!(
            "links: a link off Gmail is shown as {}",
            list(&links.iter().map(py::repr).collect::<Vec<_>>())
        )]);
    }
    Ok(Vec::new())
}

/// `out_problems(state)`: an answer of 401 is told as "signed-out", with no account.
pub fn out_problems(state: &Value) -> Result<Vec<String>> {
    if py::truthy(get_none(state, "accounts")) || !eq(get_none(state, "problem"), &json!("signed-out")) {
        return Ok(vec![format!(
            "out: without a sign-in: {} account(s), problem {}",
            len(get_or(state, "accounts", &NO_ITEMS))?,
            py::repr(get_none(state, "problem"))
        )]);
    }
    Ok(Vec::new())
}

/// `broken_problems(broken, after)`: a feed that is not XML leaves the notifier working.
pub fn broken_problems(broken: &Value, after: &Value) -> Vec<String> {
    let mut out = Vec::new();
    if py::truthy(get_none(broken, "accounts")) {
        out.push("broken: a feed that is not XML gave an account".to_string());
    }
    if !py::truthy(get_none(after, "accounts")) {
        out.push("broken: the notifier did not read a good feed after a broken one".to_string());
    }
    out
}

/// The command line the check starts the browser with.
pub fn launch_command(browser: &Path, profile: &Path, gmail_port: u16) -> Vec<String> {
    vec![
        browser.display().to_string(),
        "--headless=new".into(),
        format!("--user-data-dir={}", profile.display()),
        "--no-first-run".into(),
        "--no-default-browser-check".into(),
        "--disable-background-networking".into(),
        "--disable-component-update".into(),
        "--enable-features=ThoronMailNotifier".into(),
        "--host-resolver-rules=MAP * ~NOTFOUND, EXCLUDE 127.0.0.1".into(),
        format!("--thoron-mail-feeds-for-testing=http://127.0.0.1:{gmail_port}/"),
        "--remote-debugging-address=127.0.0.1".into(),
        "--remote-debugging-port=0".into(),
        "about:blank".into(),
    ]
}

/// The notifier's menu, through DevTools.
struct Menu {
    ws: WebSocket,
}

impl Menu {
    fn read(&mut self) -> Result<Value> {
        let reply = self.ws.call(
            "Runtime.evaluate",
            json!({"expression": GET_STATE, "awaitPromise": true, "returnByValue": true}),
        )?;
        loads_or(&reply_value(&reply)?, "{}")
    }

    fn look(&mut self) -> Result<Value> {
        self.ws
            .call("Runtime.evaluate", json!({"expression": "chrome.send('checkNow'); 1"}))?;
        py::sleep(LOOK_S);
        self.read()
    }

    fn send(&mut self, name: &str, args: &[Value]) -> Result<Value> {
        self.ws
            .call("Runtime.evaluate", json!({"expression": send_expression(name, args)}))?;
        py::sleep(0.5);
        self.read()
    }

    fn look_with(&mut self, which: &str) -> Result<Value> {
        self.send("setChoice", &[json!("which"), json!(which)])?;
        self.look()
    }
}

/// `step(name, found, state)`: the step's line, with the accounts and the problem the menu shows.
fn step(out: &mut dyn Write, problems: &mut Vec<String>, name: &str, found: Vec<String>, state: &Value) -> Result<()> {
    let accounts: Vec<String> = items(get_or(state, "accounts", &NO_ITEMS))
        .iter()
        .map(|a| Ok(tuple(&[py::repr(at(a, "email")?), py::repr(at(a, "unread")?)])))
        .collect::<Result<_>>()?;
    let verdict = if found.is_empty() { "PASS" } else { "FAIL" };
    let _ = writeln!(
        out,
        "{verdict}  {name}: {} problem {}",
        list(&accounts),
        py::repr(get_none(state, "problem"))
    );
    problems.extend(found);
    Ok(())
}

fn steps(menu: &mut Menu, gmail: &Gmail, out: &mut dyn Write, problems: &mut Vec<String>) -> Result<()> {
    let alice = vec![entry(1, "Hello", "", ""), entry(2, "Lunch", "", "")];
    gmail
        .state()
        .answers
        .insert(0, (200, feed("alice@example.com", 3, &alice)));
    gmail.state().answers.insert(1, (200, feed("bob@example.com", 0, &[])));
    let state = menu.look()?;
    step(out, problems, "accounts", accounts_problems(&state)?, &state)?;

    let mut newer = vec![entry(3, "New one", "", &now_utc())];
    newer.extend(alice.iter().cloned());
    gmail
        .state()
        .answers
        .insert(0, (200, feed("alice@example.com", 4, &newer)));
    py::sleep(2.5); // the new message came after the first look
    let state = menu.look()?;
    step(out, problems, "new", new_problems(&state)?, &state)?;
    let first_new = state;

    // the address pressed in the menu: its inbox opens (a tab that goes nowhere here: no network)
    menu.ws.call(
        "Runtime.evaluate",
        json!({"expression": "chrome.send('openInbox', [0]); 1"}),
    )?;
    py::sleep(1.0);
    let state = menu.read()?;
    step(out, problems, "seen", seen_problems(&state)?, &state)?;

    let choice = |k: &str, v: &str| [json!(k), json!(v)];
    menu.send("setChoice", &choice("place", "address"))?;
    let changed = menu.send("setChoice", &choice("count", "unread"))?;
    let refused = menu.send("setChoice", &choice("place", "nowhere"))?;
    let unwatched = menu.send("setWatched", &[json!("alice@example.com"), json!(false)])?;
    menu.send("setWatched", &[json!("alice@example.com"), json!(true)])?;
    menu.send("setChoice", &choice("place", "toolbar"))?;
    let back = menu.send("setChoice", &choice("count", "new"))?;
    step(
        out,
        problems,
        "settings",
        settings_problems(&changed, &refused, &unwatched, &back),
        &back,
    )?;

    menu.send("setNotify", &[json!(true)])?;
    let quiet = menu.send("setChoice", &choice("sound", "off"))?;
    let mut more = vec![entry(6, "Another", "", &now_utc()), entry(3, "New one", "", "")];
    more.extend(alice.iter().cloned());
    gmail
        .state()
        .answers
        .insert(0, (200, feed("alice@example.com", 5, &more)));
    py::sleep(2.5);
    let loud = menu.look()?;
    menu.send("setNotify", &[json!(false)])?;
    menu.send("setChoice", &choice("sound", "on"))?;
    step(
        out,
        problems,
        "alerts",
        alerts_problems(&first_new, &quiet, &loud)?,
        &loud,
    )?;

    {
        let mut s = gmail.state();
        s.labels.insert(
            (0, PRIMARY.to_string()),
            (200, feed("alice@example.com", 1, &[entry(6, "Another", "", "")])),
        );
        s.labels
            .insert((1, PRIMARY.to_string()), (200, feed("bob@example.com", 0, &[])));
        s.labels.insert(
            (0, "spam".to_string()),
            (
                200,
                feed(
                    "alice@example.com",
                    2,
                    &[entry(7, "Winner", "", ""), entry(8, "Prize", "", "")],
                ),
            ),
        );
    }
    let primary = menu.look_with("primary")?;
    let everything = menu.look_with("all")?;
    gmail.state().labels.remove(&(0, PRIMARY.to_string()));
    let unknown = menu.look_with("primary")?;
    let inbox = menu.look_with("inbox")?;
    step(
        out,
        problems,
        "which",
        which_problems(&primary, &everything, &unknown, &inbox)?,
        &inbox,
    )?;

    gmail.state().answers.insert(
        0,
        (
            200,
            feed(
                "alice@example.com",
                1,
                &[entry(4, "Elsewhere", "https://ads.example.test/x", "")],
            ),
        ),
    );
    let state = menu.look()?;
    step(out, problems, "links", links_problems(&state)?, &state)?;

    gmail.state().answers.remove(&0);
    gmail.state().answers.remove(&1);
    let state = menu.look()?;
    step(out, problems, "out", out_problems(&state)?, &state)?;

    gmail.state().answers.insert(
        0,
        (200, "<feed><title>Gmail - Inbox for broken@example.com<".to_string()),
    );
    let broken = menu.look()?;
    gmail
        .state()
        .answers
        .insert(0, (200, feed("alice@example.com", 1, &[entry(5, "Back", "", "")])));
    let after = menu.look()?;
    step(out, problems, "broken", broken_problems(&broken, &after), &after)?;
    Ok(())
}

/// `run(browser, work)`: every step; the problems found.
pub fn run(browser: &Path, work: &Path, out: &mut dyn Write) -> Result<Vec<String>> {
    let profile = files::mkdtemp("mail-", work)?;
    let mut problems = Vec::new();
    let mut gmail = Gmail::start()?;
    let mut proc = bench::spawn(&launch_command(browser, &profile, gmail.port), false)?;
    let mut port = None;
    let mut menu: Option<Menu> = None;
    let result = (|| -> Result<()> {
        let devtools = devtools_port(&profile)?;
        port = Some(devtools);
        let target = open(devtools, MENU_URL)?;
        let url = py::str(at(&target, "webSocketDebuggerUrl")?);
        menu = Some(Menu {
            ws: WebSocket::new(&url)?,
        });
        py::sleep(3.0);
        let Some(m) = menu.as_mut() else { return Ok(()) };
        steps(m, &gmail, out, &mut problems)
    })();
    let failed = match result {
        Ok(()) => None,
        Err(e)
            if caught(
                &e,
                &[
                    "OSError",
                    "RuntimeError",
                    "ValueError",
                    "KeyError",
                    "TypeError",
                    "IndexError",
                ],
            ) =>
        {
            problems.push(format!("the run failed: {e}"));
            None
        }
        Err(e) => Some(e),
    };
    if let Some(m) = menu {
        m.ws.close();
    }
    match port {
        Some(port) => close_browser(port, &mut proc)?,
        None => bench::stop(&mut proc, &profile),
    }
    files::rmtree(&profile);
    gmail.shutdown();
    match failed {
        Some(e) => Err(e),
        None => Ok(problems),
    }
}

/// `main()` after the command line: the work folder made, the check run, its verdict.
pub fn main(browser: &Path, work: &Path, out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    if let Err(e) = std::fs::create_dir_all(work) {
        return crate::common::ended(err, &e.into());
    }
    match run(&thoron_common::paths::resolve(browser), work, out) {
        Ok(problems) => verdict(out, &problems, "MAIL CHECK"),
        Err(e) => crate::common::ended(err, &e),
    }
}
