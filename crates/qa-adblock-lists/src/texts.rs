// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The checks' long texts, word for word as the Python checks have them: their docstrings (the help of each
//! command), and the scripts they give the browser.

/// The help of `thoron-qa-adblock-lists adblock-live-update-check` (the Python check's docstring).
pub const LIVE_UPDATE_DOC: &str = r#"Native ad blocking, filter list updates from the real list servers (ROADMAP P5.70). ONLINE, unlike the
other checks: run it on purpose.

A throwaway profile asks for "Update now" on chrome://adblock, as a person does. The browser downloads every
list that is in use from its own address (no cookies, nothing that tells who asks: the same requests it makes
by itself every few days) and checks each one before it is used. Steps:

    update    "Update now" ends without an error, and every list in use was downloaded and taken in
              ("updated", or "unchanged" when the server had nothing new); none was kept back as failed
    rules     each list holds a plausible number of rules, and together they hold more than 100,000
    switch    (P5.71) in the menu of the shield, EasyPrivacy switched off and on again: so it is for the blocker
    add       in the menu, a real list of the settings page's catalog added by its address (uBlock Origin's
              "Block Outsider Intrusion into LAN", from its own site): downloaded, checked and in use; removed
              again: gone

    thoron-qa-adblock-lists adblock-live-update-check --browser <out>\thoron.exe --work <scratch dir>
Exit status 0 only when every step passes.
"#;

/// The MENU_ROWS of `adblock-live-update-check`: the menu's state line and its lists.
pub const LIVE_UPDATE_MENU_ROWS: &str = r#"JSON.stringify({state: document.getElementById('lists-state').textContent,
  rows: Array.from(document.querySelectorAll('#lists .list')).map((r) => ({
    name: r.querySelector('label span').textContent,
    on: r.querySelector('input') ? r.querySelector('input').checked : null, remove: !!r.querySelector('.remove')}))})"#;

/// The help of `thoron-qa-adblock-lists adblock-menulists-check` (the Python check's docstring).
pub const MENULISTS_DOC: &str = r#"Native ad blocking, the filter lists in the blocker's menu, checked end to end and offline (ROADMAP P5.71).

The menu of the shield holds the filter lists, as chrome://adblock does: a list switched off or on, every list
downloaded again now, a list added by its address and removed again, each in use at once. The browser runs
headless with `--thoron-adblock-lists-url-for-testing`, which points the list updater at a local server (only
loopback addresses are taken there); the menu is opened as a tab, where it works on the tab before it. Steps:

    shown    the section lists the built-in lists, each with its switch and rule count, and how many are on
    off      EasyPrivacy switched off in the menu: it is off for the blocker too; on again: on again
    update   "Update now": every list in use is asked for from the server, and the menu says it looked
    add      a list added by its address: it is in use and shows with a way to remove it; removed: gone

    thoron-qa-adblock-lists adblock-menulists-check --browser <out>\thoron.exe --work <scratch dir>
Exit status 0 only when every step passes.
"#;

/// The READ of `adblock-menulists-check`: the menu's lists section as it shows.
pub const MENULISTS_READ: &str = r#"JSON.stringify({count: document.getElementById('lists-count').textContent,
  state: document.getElementById('lists-state').textContent,
  rows: Array.from(document.querySelectorAll('#lists .list')).map((r) => ({
    name: r.querySelector('label span').textContent, box: !!r.querySelector('input'),
    on: r.querySelector('input') ? r.querySelector('input').checked : null,
    remove: !!r.querySelector('.remove'), n: r.querySelector('.n').textContent}))})"#;

/// The CALL of `adblock-menulists-check`: the lists as the blocker has them.
pub const MENULISTS_CALL: &str = r#"(async () => { const {sendWithPromise} = await import('chrome://resources/js/cr.js');
  return JSON.stringify(await sendWithPromise('getLists')); })()"#;

/// The help of `thoron-qa-adblock-lists adblock-resources-check` (the Python check's docstring).
pub const RESOURCES_DOC: &str = r#"Signed updates of Thoron adblock's scriptlets and stand-ins, checked end to end and offline (ROADMAP P5.23).

The scriptlets run inside every page, so a newer copy is only taken in when it is signed with Thoron's key and
newer than the copy in use (thoron-adblock-resources makes such a file). Here a local server stands in
for the list servers and for the place updates come from (the browser accepts only loopback addresses for
that), and a key made for this run stands in for Thoron's (a switch the browser honours only then). The
update adds a scriptlet that marks the page; "My filters" ask for it on a test page. Steps:

    shipped     no update on offer: the scriptlet is unknown, the page is not marked
    forged      an update whose text was changed after signing: refused, nothing stored, page not marked
    updated     a signed, newer update: stored and in use at once, the page is marked "A"
    older       a signed update older than the one in use: refused, the page keeps "A"
    restart     the browser starts again: the stored copy is checked again and used, the page is marked "A"
    other-key   started with another key: the stored copy does not verify, the shipped copy is used
    no-key      started without the switch, on a build that holds no key: the shipped copy is used, and the
                update is not even asked for
    built-in    the same on a build that holds Thoron's key (a release build, since the key ceremony): it asks
                for the update, which is signed with this run's key and so refused; the shipped copy is used

    thoron-qa-adblock-lists adblock-resources-check --browser <out>\thoron.exe --work <scratch dir>
Exit status 0 only when every step passes.
"#;

/// The help of `thoron-qa-adblock-lists adblock-backup-check` (the Python check's docstring).
pub const BACKUP_DOC: &str = r#"Native ad blocking, back up to a file, reset and restore from the file, checked end to end and offline
(ROADMAP P5.40).

As uBlock Origin's Settings do: "Back up to file" saves the lists, the person's own rules, the allowed sites,
the menu's switches and the settings; "Reset to default settings" takes all of them back to the defaults;
"Restore from file" makes them as the file has them. Nothing is downloaded from the network: the check
changes no added lists. Steps:

    change   a few settings on, own rules, an allowed site, switches for a host, a built-in list off
    backup   the file is saved and holds every one of those
    reset    after "Reset to default settings" (confirmed), each is back to its default
    restore  after "Restore from file" with that file, each is as it was changed again
    cloud    (P5.67) "Send to cloud storage", "Reset", then "Restore from cloud storage": each is as it was
             changed again (the browser's own sync is off here: it stays on the computer)
    ublock   (P5.1) "Restore from file" with uBlock Origin's own backup file (made up here, as its "Back up to
             file" writes it): its own filters, lists, trusted sites, switches and changed settings come over,
             Thoron's own phishing list stays on, and what has no place here is named
    round    (P5.1) a backup made after that holds what came over from uBlock Origin

    thoron-qa-adblock-lists adblock-backup-check --browser <out>\thoron.exe --work <scratch dir>
Exit status 0 only when every step passes.
"#;

/// The CHANGE of `adblock-backup-check`: the settings, rules, site, switches and list changed.
pub const BACKUP_CHANGE: &str = r#"(async () => {
  const {sendWithPromise} = await import('chrome://resources/js/cr.js');
  for (const name of ["block-csp-reports", "default-fonts"]) await sendWithPromise('setSetting', name, true);
  await sendWithPromise('setMyFilters', "||mine-backup.test^\n");
  await sendWithPromise('allowSite', "allowed-backup.test");
  await sendWithPromise('setHostSwitches', "switch-backup.test", ["-fonts", "popups"]);
  await sendWithPromise('setListEnabled', "easyprivacy", false);
  return 'changed';
})()"#;

/// The READ of `adblock-backup-check`: the state as the dashboard reads it.
pub const BACKUP_READ: &str = r#"(async () => {
  const {sendWithPromise} = await import('chrome://resources/js/cr.js');
  const [state, sites, settings] = await Promise.all(
      [sendWithPromise('getState'), sendWithPromise('getSites'), sendWithPromise('getSettings')]);
  return JSON.stringify({
    disabled: state.lists.filter((l) => l.builtin && !l.enabled).map((l) => l.id),
    myFilters: state.myFilters, allowed: sites.allowed,
    switches: Object.fromEntries(sites.switches.map((s) => [s.host, s.names])), settings});
})()"#;

/// The help of `thoron-qa-adblock-lists adblock-proof` (the Python check's docstring).
pub const PROOF_DOC: &str = r#"Native ad blocking, proof measurements (ROADMAP P5.17; design section 9), the offline part.

Loads three ad-heavy local test pages (news, recipe and blog page structures) in four configurations,
each on fresh throwaway profiles with the sandbox on:

    control     no blocker
    ubo         uBlock Origin alone (an unpacked copy, --extension), its bundled lists
    native      Thoron's native engine alone (the ThoronNativeAdblock feature)
    native+ubo  both, as Thoron would ship them

The pages ask for scripts, images, frames and beacons on real ad and tracker host names, and for a few
third-party resources a page needs to work (libraries, fonts, thumbnails). Fully offline: Chrome's
host-resolver rules send those host names to a local server on 127.0.0.1 and make every other name
fail. Some ad scripts ask for more ads once they run, as real ones do. Every answer for a mapped host
is held back --remote-delay ms to stand in for a network round trip (local answers are instant), so
the load times show the shape of the gain, not what a person sees on a real connection.

Measured per configuration: ad and tracker requests that reached the server, needed resources that
did not, blocked scripts that were answered with a harmless stand-in (the page sees them load, the
server never sees them), page load time (navigation start to the load event; median of --runs loads per page, taken
page after page in turn after --warm unmeasured rounds, and summed over the pages), CPU time of the
whole browser per page load, and private memory with 1 and 20 tabs.
`native` and `native+ubo` are then compared with `ubo` against the design's targets. The breakage
target on real sites is not covered here.

By default each configuration is measured from start to end before the next. On a machine that is also
used for other things that is not a fair comparison: if it gets busier half way, only the later
configurations pay. With --turns N all browsers are started first and the measured loads are taken in N
turns, one configuration after the other in each turn (a different one first each time), with the CPU
of each turn counted on its own. Memory is still measured per configuration, on fresh profiles.
    thoron-qa-adblock-lists adblock-proof --browser <out>\thoron.exe --extension <unpacked uBO>
        --work C:\thoron-build\proof --out docs/perf/<name>.json --md docs/perf/<name>.md
Exit status 0 when every configuration ran and gave valid numbers (whether or not the targets are met).
"#;

/// The PROBE of `adblock-proof`: the readiness page of a blocker.
pub const PROOF_PROBE: &str = r#"<!doctype html><meta charset="utf-8"><title>probe</title><script>
let n = 0, blocked = 0;
const timer = setInterval(() => {
  window.__ad = 0;
  const s = document.createElement('script');
  s.src = 'http://pagead2.googlesyndication.com/pagead/js/adsbygoogle.js?r=probe&n=' + n++;
  const done = (ad) => {
    blocked = ad ? 0 : blocked + 1;
    if (blocked === 3) { clearInterval(timer); fetch('/ready', {method: 'POST', body: String(n)}); }
  };
  s.onload = () => done(window.__ad === 1);
  s.onerror = () => done(false);
  document.head.appendChild(s);
}, 700);
</script>"#;

/// The PROBE_WS of `adblock-proof`: the readiness page of uBlock Origin.
pub const PROOF_PROBE_WS: &str = r#"<!doctype html><meta charset="utf-8"><title>probe</title><script>
let n = 0;
setInterval(() => {
  const k = n++;
  try { new WebSocket('ws://pagead2.googlesyndication.com/ws?n=' + k).onerror = () => {}; } catch (e) {}
  setTimeout(() => fetch('/tick?n=' + k, {method: 'POST'}), 500);
}, 700);
</script>"#;

/// The help of `thoron-qa-adblock-lists adblock-breakage` (the Python check's docstring).
pub const BREAKAGE_DOC: &str = r#"Native ad blocking, breakage on popular sites (ROADMAP P5.17; design section 9).

Two steps:

    list   picks the sites: the first N domains of a Tranco list (https://tranco-list.eu, a research
           ranking that combines several sources) whose home page is a real page on the same site (an HTML
           answer of at least 20 KB with a title), which leaves out CDNs, DNS, ad and API hosts and
           placeholder pages, and the few domains in EXCLUDED. Writes a plain text list with its source.
    run    loads every site of a list with uBlock Origin alone, with the native engine alone, and with
           both, each configuration in its own throwaway profile, a new tab per site. Online: these are
           the real sites. Nothing about the person using the PC is sent (throwaway profiles, sandbox on,
           no sign-in, background networking off), and the report keeps only domains, counts and, for
           first-party requests that were blocked, the address without its query.

For each site and configuration it records whether the page loaded, how many requests were blocked, which
first-party requests were blocked, how many script errors were thrown and how much text the page shows.
A site is flagged when the native configuration does worse than uBlock Origin alone: it did not load,
blocked a first-party request uBlock Origin allowed, threw clearly more script errors, or shows clearly
less text. Real sites change from one load to the next, so every flagged site is loaded again in both
configurations and a flag counts only when it repeats. Flags are leads for a person to check, not proof.
    thoron-qa-adblock-lists adblock-breakage list --tranco top.csv --list-id Y895G --date 2026-11-10 --n 100
        --out tools/qa/sites/tranco-Y895G-top100.txt [--exclude a.example,b.example]
    inner  for every site of a list, one page beyond its home page: the most article-like link of the home
           page that stays on the site (not a sign-in, help, legal or shop page), found with no blocker,
           written as a list of addresses (without their queries) that `run` and `time` take as well.
           Keep that list and the JSON results of a run on it in a private folder: a site may send the
           browser to a page for the PC's own country or language. The Markdown reports name sites by
           domain only and first-party requests by host only.
    time   load times on the real network (P5.17): uBlock Origin alone and the native engine alone, each in
           its own throwaway profile, both open at once and taking turns page by page (which goes first
           changes every page and every round), so a network that gets slower or faster meets both alike.
           Per page the time to the load event (Navigation Timing); the report gives the median of each
           and of the per-page ratio, round by round (round 1 with empty caches).

    thoron-qa-adblock-lists adblock-breakage run --browser <out>\thoron.exe --extension <unpacked uBO>
        --sites tools/qa/sites/tranco-Y895G-top99.txt --work C:\thoron-build\breakage
        --out docs/perf/<name>.json --md docs/perf/<name>.md
    thoron-qa-adblock-lists adblock-breakage inner --browser <out>\thoron.exe --sites <list> --work <dir>
        --out tools/qa/sites/<name>-inner.txt
    thoron-qa-adblock-lists adblock-breakage time --browser <out>\thoron.exe --extension <unpacked uBO>
        --sites <list> --work <dir> --rounds 2 --out docs/perf/<name>.json --md docs/perf/<name>.md
"#;

/// The INNER_LINK_JS of `adblock-breakage`: the most article-like link of a page.
pub const BREAKAGE_INNER_LINK_JS: &str = r#"(() => {
  const host = location.hostname.replace(/^www\./, '');
  const bad = /(log-?in|sign-?in|sign-?up|register|account|privacy|terms|cookie|legal|help|support|contact|about|career|jobs|download|store|cart|checkout|subscribe|policy|search|password|settings)/i;
  const found = [];
  for (const a of document.querySelectorAll('a[href]')) {
    let u;
    try { u = new URL(a.href, location.href); } catch (e) { continue; }
    const h = u.hostname.replace(/^www\./, '');
    if (u.protocol !== 'https:' || (h !== host && !h.endsWith('.' + host))) continue;
    const p = u.pathname;
    if (p.length < 8 || p === location.pathname || bad.test(p) || /\.(pdf|zip|exe|dmg|apk|jpe?g|png|gif|svg)$/i.test(p)) continue;
    const r = a.getBoundingClientRect();
    if (r.width < 1 || r.height < 1) continue;
    const parts = p.split('/').filter(Boolean).length;
    found.push([parts * 10 + (/[-_]/.test(p) ? 20 : 0) + (/\d/.test(p) ? 5 : 0) + Math.min(p.length, 60) / 6,
                u.origin + p]);
  }
  found.sort((x, y) => y[0] - x[0]);
  return found.length ? found[0][1] : '';
})()"#;

/// The help of `thoron-qa-adblock-lists adblock-trust-check` (the Python check's docstring).
pub const TRUST_DOC: &str = r#"Native ad blocking, "Allow custom filters requiring trust" for My filters, checked end to end and offline
(ROADMAP P5.48).

As in uBlock Origin, the person's own filters may use the scriptlets that need trust only when this setting is
on. A local server serves a test page under a name of its own (host-resolver rules; every other name fails, so
nothing leaves the PC). My filters hold two rules for it: one with a scriptlet any list may use
(`set-local-storage-item`) and one with a scriptlet that needs trust (`trusted-set-local-storage-item`).
Steps:

    off      the plain scriptlet sets its item, the trusted one does not
    on       with the setting on, both set their item
    off      off again, the trusted one does not (the plain one still does)

    thoron-qa-adblock-lists adblock-trust-check --browser <out>\thoron.exe --work <scratch dir>
Exit status 0 only when every step passes.
"#;

/// The help of `thoron-qa-adblock-lists adblock-i18n-check` (the Python check's docstring).
pub const I18N_DOC: &str = r#"Native ad blocking, its pages in the browser's language, checked end to end and offline (ROADMAP P5.51).

As uBlock Origin's pages are in the language of the browser, chrome://adblock and the menu of the shield are
in the browser's language: the browser writes it into the page, and i18n.js translates every text the page
shows. A local server serves a test page under a name of its own (host-resolver rules; every other name fails,
so nothing leaves the PC) so that the menu has a site, its counts and its grid. Steps:

    english   with the browser in English (--lang=en-US) the pages are as written: lang "en", left to right;
              every text they show is noted
    <lang>    for each language (es, fr, de, pt, ru): both pages say so (lang, left to right), and no text
              they show is still one of the English texts: names (uBlock Origin, JavaScript, Ctrl...), rules,
              addresses and the titles of lists stay as they are

    thoron-qa-adblock-lists adblock-i18n-check --browser <out>\thoron.exe --work <scratch dir>
Exit status 0 only when every step passes.
"#;

/// The READ of `adblock-i18n-check`: every text a page shows, but not code, rules or names.
pub const I18N_READ: &str = r#"(() => {
  const keep = 'code, pre, textarea, script, style, .url, td.url, td.type, option.type, .host, .site, .title,' +
               ' #log-tab, #my-filters, .grid-row.host .name, .grid-row.domain .name, #lists input, #catalog input,' +
               // the countries of a regional list and their flags: the browser names them in the page's
               // language (P5.73)
               ' #catalog .countries, svg.flag';
  const out = [];
  const walk = (node) => {
    if (node.nodeType === Node.TEXT_NODE) {
      const text = node.nodeValue.trim().replace(/\s+/g, ' ');
      if (text && !(node.parentElement && node.parentElement.closest(keep))) out.push(text);
      return;
    }
    if (node.nodeType !== Node.ELEMENT_NODE || node.matches(keep)) return;
    for (const name of ['title', 'aria-label', 'placeholder']) {
      const value = node.getAttribute(name);
      if (value && value.trim()) out.push(value.trim().replace(/\s+/g, ' '));
    }
    node.childNodes.forEach(walk);
  };
  walk(document.documentElement);
  return JSON.stringify({lang: document.documentElement.lang, dir: document.documentElement.dir, texts: out});
})()"#;

/// The help of `thoron-qa-adblock-lists adblock-icon-check` (the Python check's docstring).
pub const ICON_DOC: &str = r#"Thoron adblock, its shield in the address bar and in the toolbar, checked end to end and offline (ROADMAP
P5.52, P5.71, P5.72, P5.88, P5.90). Windows only.

The toolbar holds the blocker's own shield, with the count of what it blocked on the page; chrome://adblock
puts it in the address bar instead, or in both. A click on it opens the blocker's menu
(chrome://adblock-menu.top-chrome) from the shield, as uBlock Origin's icon does, and a click on it again
closes it. The toolbar and the address bar are part of the window, which a headless browser does not draw, so
this check runs the browser with a window, placed off the screen: it finds the shield with
Windows UI Automation and clicks it with the mouse messages a click sends to the window (the real mouse is
not moved). A local server serves a test page with an image from an ad host EasyList blocks (host-resolver
rules; every other name fails, so nothing leaves the PC). Steps:

    icon    the shield is there as soon as the page is shown, before anything is blocked
    count   it says how much was blocked once the ad image is stopped
    menu    a click on it opens the blocker's menu
    again   six clicks in a row: a click on the shield while the menu is closed opens it, every time, and the
            browser answers all along. The menu is seen by its own window: the page of a menu once kept saying
            it was shown while its window stayed hidden, and the menu did not open again for 30 seconds after
            it had closed (the page kept for a new opening). A menu closes when it loses the focus, which a
            window off the screen may make it do by itself; a click that closes an open menu is no failure.
            How long each opening took is shown; one that takes more than a second fails.
    place   a new user data folder has one shield, the toolbar's (P5.87). chrome://adblock says where it is:
            in the address bar only (the toolbar has none, and a click on the address bar's opens the menu),
            in the toolbar only (the same, the other way round), and in both.
    size    each shield is drawn on the line of the icons next to it (1 px) and in the middle of its place
            sideways, and as tall as those icons (2 px): measured on a picture of the window (P5.73)
    position chrome://adblock sets where in the toolbar (right after the address bar, next to the menu, after the
            extensions) and where in the address bar (at the far end, before the other icons, with them); the
            order of the buttons shows it (P5.73)
    pop-up  with the shield in the toolbar only, a pop-up the page opens, which has no toolbar, has one shield,
            the address bar's, and a click on it opens the menu (P5.88)
    app window  the same in the window of the page installed as an app (its manifest, installed and opened by
            DevTools), whose shield is in its title bar; shields are told apart by the window that holds them;
            then the app is uninstalled the same way, and no shortcut of it may stay on the desktop or in the
            Start menu (one that does is removed, and the step fails)
    --app window  the same in a window started with --app, for a page that is not installed (the browser started
            again on the same user data folder hands it to the running one): it has neither a toolbar nor an
            address bar, and its shield is in its title bar (P5.90). Windows asked what is at the shield must
            hear the window's content, so that a real press reaches it, and one shield's width left of it the
            title bar; on the shield's top row, where the window's top resize edge runs over the title, it must
            hear that edge too; then the window is closed, and the browser must still answer

    thoron-qa-adblock-lists adblock-icon-check --browser <out>\thoron.exe --work <scratch dir>
Exit status 0 when every step passes (or the check does not apply, on another system).
"#;

/// The help of `thoron-qa-adblock-lists adblock-context-check` (the Python check's docstring).
pub const CONTEXT_DOC: &str = r#"Native ad blocking, "Block element..." in the page's context menu, checked end to end and offline (ROADMAP
P5.41). Windows only.

A context menu is a window of its own, which a headless browser never shows, so this check runs the browser
with a window, placed off the screen. It right-clicks an element of a local test page (host-resolver rules;
every other name fails, so nothing leaves the PC), chooses "Block element..." in the menu with Windows UI
Automation, and checks that the picker opened on that very element: Enter puts a rule for it in My filters,
and after a reload the element is hidden. On a subscribe link (abp:subscribe), "Subscribe to filter list..." opens
the page that asks about the list; in a frame of another site, "Block element in frame..." starts the picker in
that frame, and the rule it makes is for the frame's site (P5.53). With the site's large media stopped, "Temporarily
allow large media elements" takes the bar of the stopped video away and the video is let through (P5.64). Then,
with "Make use of the context menu" off on chrome://adblock (P5.46), a right-click opens the menu without the item.

    thoron-qa-adblock-lists adblock-context-check --browser <out>\thoron.exe --work <scratch dir>
Exit status 0 when the step passes (or the check does not apply, on another system).
"#;

/// The PAGE of `adblock-context-check`: the test page.
pub const CONTEXT_PAGE: &str = r#"<!doctype html><title>Thoron context menu check</title>
<p>text</p><div id="promo-box" class="promo" style="width:240px;height:90px;background:#c33;color:#fff">a promo</div>
<p id="keep">this stays</p>
<a id="sub" href="abp:subscribe?location=https%3A%2F%2Flists.example%2Fcheck.txt&amp;title=Check%20list">a list</a>
<p><iframe id="frame" src="http://context-frame.test/frame.html" width="400" height="140"></iframe></p>
<video id="vid" src="/big.mp4" muted width="200" height="60"></video>"#;

/// The FRAME of `adblock-context-check`: the page in the frame of another site.
pub const CONTEXT_FRAME: &str = r#"<!doctype html><title>frame</title><body style="margin:0">
<div id="in-frame" style="width:300px;height:80px;background:#c0c;color:#fff">a promo in a frame</div>"#;

/// The MEDIA_LOG of `adblock-context-check`: the video's requests in the logger.
pub const CONTEXT_MEDIA_LOG: &str = r#"(async () => { const {sendWithPromise} = await import('chrome://resources/js/cr.js');
  const tab = (await sendWithPromise('getLog')).find((t) => t.url.includes('context-check.test')) || {entries: []};
  return JSON.stringify(tab.entries.filter((e) => e.url.endsWith('/big.mp4')).map((e) => e.blocked !== false));
})()"#;

/// The help of `thoron-qa-adblock-lists ui-look-check` (the Python check's docstring).
pub const UI_LOOK_DOC: &str = r#"Pictures of the hand-ported upstream UI options in a running build, beside the same in an older one
(ROADMAP P2.23): the tab strip's combo button on the right (default) and on the left, the 2024 UI,
the classic omnibox, rectangular tabs, a custom tab width, the link menu's "Open link in this tab", and
where a short message opens (P2.43): alone, under an information bar, with the app menu opened by a click just
above it, beside a find bar that was open before it or opens under it, over an open bubble of the address bar,
beside the side panel, in a narrow window, in full screen without and with the side panel, from right to left, and
at the start after an update.

Each configuration starts the browser in a real window on the screen (three minutes in all), in English, with a
throwaway profile of its own, offline, with three local tabs; the window is captured and closed. For the link
menu a right click is sent to a link and the open menu is captured; for a message the tab is added to the reading
list, or the profile says that an older build ran last. The clicks and keys are sent to the browser's window; the
real mouse and keyboard are not used. Only the browser's own windows are captured, each by itself (Windows'
PrintWindow), never the screen: nothing else that is open on the PC can be in a picture. The pictures are written
to --out as <label>-<configuration>.png, for a person to compare.

A configuration fails, and leaves <label>-<configuration>-failed.png, when its menu or its message did not come,
or the message closed before the picture; when the find bar, the bubble or the side panel did not open; when the message's shadow is not over the lowest row of the app menu's
button, or the message takes a click there; or when it stays where it was while the find bar opens, or does not
go back once that is closed. A message gets a second try, which is said. The run goes on with the next one. A build from before P2.43 opens its messages in
the middle: its message-click and its message-then-find fail, as they should, and the command ends with 1.
    thoron-qa-adblock-lists ui-look-check --browser <Thoron>\thoron.exe --label thoron158
        [--browser <Thorium>\thorium.exe --label thorium156] --out <folder> --work <scratch dir>
Windows only.
"#;

/// The PAGE of `ui-look-check`, with `%d` for the tab's number.
pub const UI_LOOK_PAGE: &str = r#"<!doctype html><meta charset="utf-8"><title>Tab %d</title>
<body style="font: 20px sans-serif; margin: 40px"><a id="link" href="/2" style="font-size: 28px">A link</a></body>"#;

/// The help of `thoron-qa-adblock-lists windows-security-check` (the Python check's docstring).
pub const WINDOWS_SECURITY_DOC: &str = r#"Windows Security prompts brought to the front, checked offline (ROADMAP P5.74). Windows only.

Windows asks "is it you?" (Windows Hello, the PIN: for showing and filling saved passwords, for passkeys and for a
password manager's own check) in a window of its own process, and it may open it behind the browser. Thoron brings
such a window to the front when it opens while the browser is in front or behind one of the browser's windows. No
real prompt is opened here: this check opens a stand-in window of the same kind (the window class Windows uses,
"Credential Dialog Xaml Host") behind a test browser's window, off the screen, without taking the focus, and an
ordinary window the same way. Steps:

    front   the stand-in is brought above the browser's window
    others  the ordinary window is left where it was, behind the browser's window

    thoron-qa-adblock-lists windows-security-check --browser <out>\thoron.exe --work <scratch dir>
Exit status 0 when both steps pass (or the check does not apply, on another system).
"#;
