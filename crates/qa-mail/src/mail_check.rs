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
use thoron_qa::error::{Error, Result};
use thoron_qa::mail_check::{entry, feed, now_utc, Gmail, GET_STATE, MENU_URL, PRIMARY};
use thoron_qa::mail_imap_check::{loads_or, reply_value, send_expression};
use thoron_qa::{bench, files, py};

use crate::common::{at, attr_get, caught, len, list, tuple, type_error, type_name, verdict, NONE};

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

/// `d.get(key)` of what the page gave: AttributeError for what is not a dict.
fn pget<'a>(value: &'a Value, key: &str) -> Result<&'a Value> {
    Ok(attr_get(value, key)?.unwrap_or(&NONE))
}

/// `d.get(key, default)` of what the page gave.
fn pget_or(value: &Value, key: &str, default: Value) -> Result<Value> {
    Ok(attr_get(value, key)?.cloned().unwrap_or(default))
}

/// `value[0]`, as Python indexes a list, a text or a dict.
fn first_of(value: &Value) -> Result<Value> {
    match value {
        Value::List(items) => items
            .first()
            .cloned()
            .ok_or_else(|| Error::Index("list index out of range".into())),
        Value::Str(text) => text
            .to_string_lossy()
            .chars()
            .next()
            .map(|c| json!(c.to_string()))
            .ok_or_else(|| Error::Index("string index out of range".into())),
        Value::Map(_) => Err(Error::Key("0".into())),
        other => Err(type_error(format!(
            "'{}' object is not subscriptable",
            type_name(other)
        ))),
    }
}

/// `[(a["email"], a["unread"], len(a["latest"])) for a in accounts]`.
fn found_accounts(accounts: &Value) -> Result<Vec<(Value, Value, usize)>> {
    let mut out = Vec::new();
    for a in py::iter_of(accounts)? {
        out.push((
            at(&a, "email")?.clone(),
            at(&a, "unread")?.clone(),
            len(at(&a, "latest")?)?,
        ));
    }
    Ok(out)
}

fn repr_found(found: &[(Value, Value, usize)]) -> String {
    list(
        &found
            .iter()
            .map(|(e, u, n)| tuple(&[py::repr(e), py::repr(u), n.to_string()]))
            .collect::<Vec<_>>(),
    )
}

/// `any(a.get(key) for a in accounts)`: up to the first that answers.
fn any_get(accounts: &Value, key: &str) -> Result<bool> {
    for a in py::iter_of(accounts)? {
        if py::truthy(pget(&a, key)?) {
            return Ok(true);
        }
    }
    Ok(false)
}

/// `accounts_problems(state)`: the two accounts with their counts, nothing new at the first look, the settings
/// as they come, no notices.
pub fn accounts_problems(state: &Value) -> Result<Vec<String>> {
    let got = found_accounts(&pget_or(state, "accounts", json!([]))?)?;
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
    if !eq(pget(state, "total")?, &json!(3)) {
        out.push(format!(
            "accounts: the total is {}, not 3",
            py::str(pget(state, "total")?)
        ));
    }
    // `state.get("accounts", [{}])[0].get("latest", []) if state.get("accounts") else []`
    let latest = if py::truthy(pget(state, "accounts")?) {
        let first = first_of(&pget_or(state, "accounts", json!([{}]))?)?;
        pget_or(&first, "latest", json!([]))?
    } else {
        json!([])
    };
    if py::truthy(&latest) {
        let first = first_of(&latest)?;
        // `latest[0].get("from") != "Sender 1" or not latest[0].get("link", "").startswith("https://")`
        let wrong = !eq(pget(&first, "from")?, &json!("Sender 1"))
            || !py::text_for(&pget_or(&first, "link", json!(""))?, "startswith")?.starts_with("https://");
        if wrong {
            out.push(format!("accounts: the first message reads {}", py::str(&first)));
        }
    }
    // `state.get("totalNew") != 0 or any(a.get("new") for a in state.get("accounts", []))`
    if !eq(pget(state, "totalNew")?, &json!(0)) || any_get(&pget_or(state, "accounts", json!([]))?, "new")? {
        out.push(format!(
            "accounts: mail there at the first look counts as new ({})",
            py::str(pget(state, "totalNew")?)
        ));
    }
    if !eq(pget(state, "choices")?, &DEFAULT_CHOICES) {
        out.push(format!(
            "accounts: the settings are {}, not {}",
            py::str(pget(state, "choices")?),
            py::str(&DEFAULT_CHOICES)
        ));
    }
    if !matches!(pget(state, "notify")?, Value::Bool(false)) {
        out.push(format!(
            "accounts: notices are {} before anyone asked for them",
            py::str(pget(state, "notify")?)
        ));
    }
    Ok(out)
}

/// `alerts_problems(first, quiet, loud)`: `first` after the first new mail, as the M-Notifier comes; `quiet`
/// before, `loud` after new mail with the notice on and the sound off.
pub fn alerts_problems(first: &Value, quiet: &Value, loud: &Value) -> Result<Vec<String>> {
    let mut out = Vec::new();
    if !eq(pget(first, "sounds")?, &json!(1)) || !eq(pget(first, "notices")?, &json!(0)) {
        out.push(format!(
            "alerts: as it comes, new mail made {} sound(s) and {} notice(s), not 1 and 0",
            py::str(pget(first, "sounds")?),
            py::str(pget(first, "notices")?)
        ));
    }
    // `loud.get("sounds") != quiet.get("sounds") or loud.get("notices", 0) - quiet.get("notices", 0) != 1`
    if !eq(pget(loud, "sounds")?, pget(quiet, "sounds")?)
        || py::minus(
            &pget_or(loud, "notices", json!(0))?,
            &pget_or(quiet, "notices", json!(0))?,
        )? != 1.0
    {
        out.push(format!(
            "alerts: with the notice on and the sound off, sounds went from {} to {} and notices from {} to {}",
            py::str(pget(quiet, "sounds")?),
            py::str(pget(loud, "sounds")?),
            py::str(pget(quiet, "notices")?),
            py::str(pget(loud, "notices")?)
        ));
    }
    Ok(out)
}

/// `new_problems(state)`: a message the server added is found and is new.
pub fn new_problems(state: &Value) -> Result<Vec<String>> {
    let accounts = pget_or(state, "accounts", json!([]))?;
    // `not accounts or accounts[0]["unread"] != 4 or len(accounts[0]["latest"]) != 3`
    let wrong = !py::truthy(&accounts)
        || !eq(at(&first_of(&accounts)?, "unread")?, &json!(4))
        || len(at(&first_of(&accounts)?, "latest")?)? != 3;
    if wrong {
        return Ok(vec![format!(
            "new: after a new message, {}",
            repr_found(&found_accounts(&accounts)?)
        )]);
    }
    let first = first_of(&accounts)?;
    let mut marks = Vec::new();
    for m in py::iter_of(at(&first, "latest")?)? {
        marks.push(py::truthy(pget(&m, "isNew")?));
    }
    if !eq(pget(&first, "new")?, &json!(1)) || !eq(pget(state, "totalNew")?, &json!(1)) || marks != [true, false, false]
    {
        let marks: Vec<String> = marks.iter().map(|m| if *m { "True" } else { "False" }.into()).collect();
        return Ok(vec![format!(
            "new: {} new ({} in all), marked {}, not 1 and [True, False, False]",
            py::str(pget(&first, "new")?),
            py::str(pget(state, "totalNew")?),
            list(&marks)
        )]);
    }
    Ok(Vec::new())
}

/// `seen_problems(state)`: the inbox opened, its new mail is counted from then.
pub fn seen_problems(state: &Value) -> Result<Vec<String>> {
    let accounts = pget_or(state, "accounts", json!([]))?;
    // `not accounts or accounts[0].get("new") != 0 or state.get("totalNew") != 0 or accounts[0]["unread"] != 4`
    let wrong = !py::truthy(&accounts)
        || !eq(pget(&first_of(&accounts)?, "new")?, &json!(0))
        || !eq(pget(state, "totalNew")?, &json!(0))
        || !eq(at(&first_of(&accounts)?, "unread")?, &json!(4));
    if !wrong {
        return Ok(Vec::new());
    }
    let mut found = Vec::new();
    for a in py::iter_of(&accounts)? {
        let email = py::repr(at(&a, "email")?);
        let new = py::repr(pget(&a, "new")?);
        found.push(tuple(&[email, new, py::repr(at(&a, "unread")?)]));
    }
    Ok(vec![format!(
        "seen: after the inbox was opened, (address, new, unread) {}, not 0 new and 4 unread",
        list(&found)
    )])
}

/// `settings_problems(changed, refused, unwatched, back)`.
pub fn settings_problems(changed: &Value, refused: &Value, unwatched: &Value, back: &Value) -> Result<Vec<String>> {
    let mut out = Vec::new();
    let want = choices_with(&[("place", "address"), ("count", "unread")]);
    if !eq(pget(changed, "choices")?, &want) {
        out.push(format!(
            "settings: after a change they are {}, not {}",
            py::str(pget(changed, "choices")?),
            py::str(&want)
        ));
    }
    if !eq(pget(refused, "choices")?, &want) {
        out.push(format!(
            "settings: a value not known changed them to {}",
            py::str(pget(refused, "choices")?)
        ));
    }
    // `(unwatched.get("accounts") or [{}])[0]`
    let first = first_of(&py::or_else(pget(unwatched, "accounts")?.clone(), json!([{}])))?;
    if !matches!(pget(&first, "watched")?, Value::Bool(false))
        || !eq(pget(unwatched, "total")?, &json!(0))
        || !eq(pget(unwatched, "totalNew")?, &json!(0))
    {
        out.push(format!(
            "settings: an account not watched: watched {}, total {}, not False and 0",
            py::str(pget(&first, "watched")?),
            py::str(pget(unwatched, "total")?)
        ));
    }
    if !eq(pget(back, "choices")?, &DEFAULT_CHOICES) || !eq(pget(back, "total")?, &json!(4)) {
        out.push(format!(
            "settings: put back, they are {} with {} unread",
            py::str(pget(back, "choices")?),
            py::str(pget(back, "total")?)
        ));
    }
    Ok(out)
}

/// Alice's account of a state ({} when it is not there):
/// `next((a for a in state.get("accounts", []) if a["email"] == "alice@example.com"), {})`.
fn alice(state: &Value) -> Result<Value> {
    for a in py::iter_of(&pget_or(state, "accounts", json!([]))?)? {
        if eq(at(&a, "email")?, &json!("alice@example.com")) {
            return Ok(a);
        }
    }
    Ok(json!({}))
}

/// `any(m.get("spam") for m in messages)`.
fn any_spam(messages: &Value) -> Result<bool> {
    any_get(messages, "spam")
}

/// `which_problems(primary, everything, unknown, inbox)`: Alice's inbox has 5 unread, its Primary tab 1, her spam
/// 2.
pub fn which_problems(primary: &Value, everything: &Value, unknown: &Value, inbox: &Value) -> Result<Vec<String>> {
    let mut out = Vec::new();
    if !eq(pget(&alice(primary)?, "unread")?, &json!(1)) {
        out.push(format!(
            "which: only the Primary tab: {} unread, not 1",
            py::str(pget(&alice(primary)?, "unread")?)
        ));
    }
    // `[m.get("subject") for m in alice(everything).get("latest", []) if m.get("spam")]`
    let mut spam = Vec::new();
    for m in py::iter_of(&pget_or(&alice(everything)?, "latest", json!([]))?)? {
        if py::truthy(pget(&m, "spam")?) {
            spam.push(pget(&m, "subject")?.clone());
        }
    }
    let spam = Value::List(spam);
    if !eq(pget(&alice(everything)?, "unread")?, &json!(7))
        || !eq(&Value::List(py::sorted(&spam)?), &json!(["Prize", "Winner"]))
    {
        out.push(format!(
            "which: the inbox and spam: {} unread with spam {}, not 7 with ['Prize', 'Winner']",
            py::str(pget(&alice(everything)?, "unread")?),
            py::str(&spam)
        ));
    }
    if !eq(pget(&alice(unknown)?, "unread")?, &json!(5)) {
        out.push(format!(
            "which: the Primary tab's feed not known: {} unread, not the inbox's 5",
            py::str(pget(&alice(unknown)?, "unread")?)
        ));
    }
    if !eq(pget(&alice(inbox)?, "unread")?, &json!(5)) || any_spam(&pget_or(&alice(inbox)?, "latest", json!([]))?)? {
        out.push(format!(
            "which: the whole inbox again: {} unread, not 5 without spam",
            py::str(pget(&alice(inbox)?, "unread")?)
        ));
    }
    Ok(out)
}

/// `links_problems(state)`: a message whose link leads off Gmail is shown without the link.
pub fn links_problems(state: &Value) -> Result<Vec<String>> {
    let accounts = pget_or(state, "accounts", json!([]))?;
    // `[m.get("link") for m in (accounts[0]["latest"] if accounts else []) if m.get("subject") == "Elsewhere"]`
    let latest = if py::truthy(&accounts) {
        at(&first_of(&accounts)?, "latest")?.clone()
    } else {
        json!([])
    };
    let mut links = Vec::new();
    for m in py::iter_of(&latest)? {
        if eq(pget(&m, "subject")?, &json!("Elsewhere")) {
            links.push(pget(&m, "link")?.clone());
        }
    }
    let links = Value::List(links);
    if !eq(&links, &json!([""])) {
        return Ok(vec![format!("links: a link off Gmail is shown as {}", py::str(&links))]);
    }
    Ok(Vec::new())
}

/// `out_problems(state)`: an answer of 401 is told as "signed-out", with no account.
pub fn out_problems(state: &Value) -> Result<Vec<String>> {
    if py::truthy(pget(state, "accounts")?) || !eq(pget(state, "problem")?, &json!("signed-out")) {
        return Ok(vec![format!(
            "out: without a sign-in: {} account(s), problem {}",
            len(&pget_or(state, "accounts", json!([]))?)?,
            py::repr(pget(state, "problem")?)
        )]);
    }
    Ok(Vec::new())
}

/// `broken_problems(broken, after)`: a feed that is not XML leaves the notifier working.
pub fn broken_problems(broken: &Value, after: &Value) -> Result<Vec<String>> {
    let mut out = Vec::new();
    if py::truthy(pget(broken, "accounts")?) {
        out.push("broken: a feed that is not XML gave an account".to_string());
    }
    if !py::truthy(pget(after, "accounts")?) {
        out.push("broken: the notifier did not read a good feed after a broken one".to_string());
    }
    Ok(out)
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
    // `[(a['email'], a['unread']) for a in state.get('accounts', [])]`, then `state.get('problem')!r`
    let mut accounts = Vec::new();
    for a in py::iter_of(&pget_or(state, "accounts", json!([]))?)? {
        accounts.push(tuple(&[py::repr(at(&a, "email")?), py::repr(at(&a, "unread")?)]));
    }
    let verdict = if found.is_empty() { "PASS" } else { "FAIL" };
    let _ = writeln!(
        out,
        "{verdict}  {name}: {} problem {}",
        list(&accounts),
        py::repr(pget(state, "problem")?)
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
        settings_problems(&changed, &refused, &unwatched, &back)?,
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
    step(out, problems, "broken", broken_problems(&broken, &after)?, &after)?;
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
