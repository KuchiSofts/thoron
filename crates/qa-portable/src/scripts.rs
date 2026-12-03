// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The scripts the golden-file makers run in the browsers, word for word as the Python tools sent them.

/// What the test extension's service worker runs before each script. `B` is the base address of the pages.
pub const HELPERS_JS: &str = r#"
  const B = __BASE__;
  const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
  async function settle(id, url) {
    for (let i = 0; i < 300; i++) {
      const t = await chrome.tabs.get(id);
      if (t.status === 'complete' && t.url === url) { await sleep(250); return; }
      await sleep(50);
    }
    throw new Error('not loaded: ' + url);
  }
  async function go(id, name) { await chrome.tabs.update(id, {url: B + name}); await settle(id, B + name); }
  async function open(windowId, names) {
    const t = await chrome.tabs.create({windowId, url: B + names[0], active: false});
    await settle(t.id, B + names[0]);
    for (const n of names.slice(1)) await go(t.id, n);
    return t.id;
  }
  async function find(name) {
    const t = (await chrome.tabs.query({})).find((t) => t.url === B + name);
    if (!t) throw new Error('no tab shows ' + name);
    return t;
  }
"#;

/// The test extension pins the second tab.
pub const PIN_JS: &str = r#"(async () => {
  const B = __BASE__;
  const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
  async function settle(id, url) {
    for (let i = 0; i < 300; i++) {
      const t = await chrome.tabs.get(id);
      if (t.status === 'complete' && t.url === url) { await sleep(250); return; }
      await sleep(50);
    }
    throw new Error('not loaded: ' + url);
  }
  async function go(id, name) { await chrome.tabs.update(id, {url: B + name}); await settle(id, B + name); }
  async function open(windowId, names) {
    const t = await chrome.tabs.create({windowId, url: B + names[0], active: false});
    await settle(t.id, B + names[0]);
    for (const n of names.slice(1)) await go(t.id, n);
    return t.id;
  }
  async function find(name) {
    const t = (await chrome.tabs.query({})).find((t) => t.url === B + name);
    if (!t) throw new Error('no tab shows ' + name);
    return t;
  }

  const t = await find('pinned-2');
  await chrome.tabs.update(t.id, {pinned: true});
  return 'pinned';
})()"#;

/// The test extension makes the groups and chooses a tab.
pub const GROUPS_JS: &str = r#"(async () => {
  const B = __BASE__;
  const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
  async function settle(id, url) {
    for (let i = 0; i < 300; i++) {
      const t = await chrome.tabs.get(id);
      if (t.status === 'complete' && t.url === url) { await sleep(250); return; }
      await sleep(50);
    }
    throw new Error('not loaded: ' + url);
  }
  async function go(id, name) { await chrome.tabs.update(id, {url: B + name}); await settle(id, B + name); }
  async function open(windowId, names) {
    const t = await chrome.tabs.create({windowId, url: B + names[0], active: false});
    await settle(t.id, B + names[0]);
    for (const n of names.slice(1)) await go(t.id, n);
    return t.id;
  }
  async function find(name) {
    const t = (await chrome.tabs.query({})).find((t) => t.url === B + name);
    if (!t) throw new Error('no tab shows ' + name);
    return t;
  }

  const a = await find('work-a2'), b = await find('work-b1'), c = await find('later-c2'), d = await find('plain-d3');
  const work = await chrome.tabs.group({tabIds: [a.id, b.id], createProperties: {windowId: a.windowId}});
  await chrome.tabGroups.update(work, {title: 'Work', color: 'blue'});
  const later = await chrome.tabs.group({tabIds: [c.id], createProperties: {windowId: c.windowId}});
  await chrome.tabGroups.update(later, {title: 'Later', color: 'red'});
  await chrome.tabs.update(d.id, {active: true});
  await sleep(300);
  await chrome.tabGroups.update(later, {collapsed: true});
  const e = await find('notes-e1');
  const notes = await chrome.tabs.group({tabIds: [e.id], createProperties: {windowId: e.windowId}});
  await chrome.tabGroups.update(notes, {title: __NOTES__, color: 'green'});
  return 'grouped';
})()"#;

/// Firefox's chrome code builds the session (Marionette, `arguments`: the pages' address and the accented title).
pub const BUILD_JS: &str = r#"
const [base, notes] = arguments;
return (async () => {
const sys = Services.scriptSecurityManager.getSystemPrincipal();
const first = Services.wm.getMostRecentWindow("navigator:browser");
const pause = (win, ms) => new Promise(r => win.setTimeout(r, ms));

async function settled(win, tab, url) {
  for (let i = 0; i < 200; i++) {
    await pause(win, 50);
    const b = tab.linkedBrowser;
    if (b.currentURI.spec === url && !tab.hasAttribute("busy") && !b.webProgress?.isLoadingDocument) {
      await pause(win, 150);
      return;
    }
  }
  throw new Error("did not load " + url);
}
async function go(win, tab, name) {
  const url = base + name;
  tab.linkedBrowser.fixupAndLoadURIString(url, {triggeringPrincipal: sys});
  await settled(win, tab, url);
}
async function tabWith(win, names, reuse) {
  const g = win.gBrowser;
  const tab = reuse || g.addTab("about:blank", {triggeringPrincipal: sys});
  for (const name of names) await go(win, tab, name);
  return tab;
}
async function back(win, tab, name) {
  tab.linkedBrowser.goBack();
  await settled(win, tab, base + name);
}

// the first window: pinned, "Work" (blue), "Later" (red, collapsed), a plain tab that is chosen
const g1 = first.gBrowser;
const pinned = await tabWith(first, ["pinned-1", "pinned-2"], g1.tabs[0]);
g1.pinTab(pinned);
const workA = await tabWith(first, ["work-a1", "work-a2", "work-a3"]);
await back(first, workA, "work-a2");
const workB = await tabWith(first, ["work-b1"]);
const laterC = await tabWith(first, ["later-c1", "later-c2"]);
const plainD = await tabWith(first, ["plain-d1", "plain-d2", "plain-d3"]);
const closed = await tabWith(first, ["closed-x1", "closed-x2"]);
g1.removeTab(closed, {animate: false});
g1.addTabGroup([workA, workB], {color: "blue", label: "Work", insertBefore: workA});
const later = g1.addTabGroup([laterC], {color: "red", label: "Later", insertBefore: laterC});
g1.selectedTab = plainD;
later.collapsed = true;

// the second window: a group with accented letters in its title, a plain tab that is chosen, minimized
const second = first.OpenBrowserWindow();
await new Promise(resolve => {
  const seen = subject => {
    if (subject === second) {
      Services.obs.removeObserver(seen, "browser-delayed-startup-finished");
      resolve();
    }
  };
  Services.obs.addObserver(seen, "browser-delayed-startup-finished");
});
const g2 = second.gBrowser;
const notesE = await tabWith(second, ["notes-e1"], g2.tabs[0]);
const otherF = await tabWith(second, ["other-f1", "other-f2"]);
g2.addTabGroup([notesE], {color: "green", label: notes, insertBefore: notesE});
g2.selectedTab = otherF;
second.minimize();
first.focus();
await pause(first, 2000);
return {first: g1.tabs.length, second: g2.tabs.length};
})();
"#;
