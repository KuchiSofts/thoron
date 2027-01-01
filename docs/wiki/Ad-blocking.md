# Ad blocking

Thoron has two ad blockers:

- Thoron adblock is built into the browser itself, on by default and meant to replace the extension.
- The uBlock Origin extension stays in a profile that already has it. A new profile no longer gets it.

Most of this page is about Thoron adblock. It reads the same filter lists as uBlock Origin and has uBlock
Origin's tools: the element picker and zapper, the logger, My filters, My rules and the per-site switches.

![Thoron adblock's shield (the recording was made when it also sat in the address bar): its menu opens, blocking is turned off for a demo news page and then on again](https://github.com/KuchiSofts/thoron/raw/main/docs/media/thoron-adblock.gif)

## How it works

- It uses uBlock Origin's lists: EasyList, EasyPrivacy, the uBlock filter lists (ads, privacy, badware,
  quick fixes, unbreak), a list of sites that spread malware and a list of pages that steal passwords
  (phishing).
- It works from the first page. The lists come with the browser, already prepared, so nothing has to be
  downloaded before it blocks. The phishing list is the exception: each browser fetches it from the list's
  own project, and a new profile had it two minutes after its first start.
- It blocks a request before it leaves. A request for an ad or a tracker is stopped inside the browser. This
  covers pages, frames, redirects, web workers and WebSocket connections.
- It does not open harmful pages. A page its lists name as malware, phishing or an ad site is not opened; a
  page that says why is shown instead.
- It sees through disguised ad servers. Some ad servers change their names all the time. When a server's
  answer gives it away, the answer is thrown away before the page sees it.
- It skips tracking detours. A link that leads to a tracker first, which then sends you on, goes straight to
  the real page.
- It switches off browser features built for ad targeting, or that help to tell your browser from others
  (ad topics, ad auctions, idle detection and a few more), on every site.
- It takes the tracking parts out of addresses, also where a site writes them into the path.
- It cleans the page. Leftover ad boxes are hidden, also inside widgets that keep their content apart.
  Small scripts from uBlock Origin defuse anti-blocker code. A blocked script that a page needs is answered
  with a harmless stand-in, so the page keeps working.
- It counts what it blocks in memory only. Nothing is stored or sent.

Because it is part of the browser, it starts before any page script runs. With the same blocking it measures
faster and lighter than the extension, about 5 % faster per page on real sites.

When the browser starts, the tabs it opens again wait for Thoron adblock to be ready, a few milliseconds as
a rule and four seconds at most, so they are filtered like every other page.

### Keeping the lists current

Each list is fetched again as often as it says, from twice a day to every two weeks, and every 4 days when it
says nothing. The requests go over HTTPS, without cookies or identifiers. A list that looks wrong is refused
and the previous one stays. The page `chrome://adblock` shows each list's next check.

The lists stay up to date also while blocking is off. They are looked for every few days, again as soon as
the network is back, and after the computer wakes up.

## The shield

The shield is in the toolbar, next to the address bar, where extensions' icons sit.

- It shows Thoron's T on teal while it blocks.
- Where blocking is off it is an outline: with a slash where you allowed the site, and with two bars while
  blocking is off for every site.
- Its number is what was blocked on the page you look at. Ad windows and tabs a page tries to open
  (pop-ups) are not opened at all, and count too.

Click it for the menu, and click it again to close it. The menu is loaded ahead, so it opens at once. Drag the
shield to another place in the toolbar, or past Thoron M-Notifier's envelope to change their order.

`chrome://adblock` sets where the shield is: in the toolbar only, in the address bar only, or in both
places. It also sets where exactly: in the toolbar right after the address bar, after the extensions or next
to the menu; in the address bar with the other icons, before them or at the far end. A small preview shows
your choice.

Until Thoron 0.1.9 the shield was in both places unless you chose. From 0.1.10 it is in the toolbar only
unless you chose, and a place you chose is kept. A pop-up window and the window of an installed app have no
toolbar: from 0.1.11 they keep the shield in the address bar or the app's title bar, whatever you chose. A window
started with `--app`, which has no address bar either, shows it in its title bar, and so does a pop-up window an
extension opens. Blocking works in all these windows.

In the archived Linux builds, the shield was untested in the title bar and was absent with
"Use system title bar and borders".

## The menu

- The **On** switch at the top turns blocking off or on for every site. Turning it off asks for how long (see
  [Off and on](#off-and-on)).
- The big power button turns blocking off or on for this site. The page reloads.
- The counts: what was blocked on this page (and its share of the page's requests), the domains connected
  out of all the page asked for, and what was blocked so far.
- Under **Filter lists** you see every list with its number of rules. Switch a list off or on, choose **Update now**,
  add a list by its address, or remove one you added. A change is in use at once.
- With **Block element**, click the thing you want gone, choose or edit the rule, and press Enter or **Create**.
  The rule goes into My filters and works at once.
- With **Zapper**, click things to remove them until the page reloads. Esc stops. A page that a cookie wall had
  locked can scroll again.
- The **Logger** button opens the logger ([below](#logger)).
- Choosing **Settings** opens the full page, `chrome://adblock`.
- The switches for this site: pop-ups (no window the site opens, also from a click), large media (sound and
  video over 50 KB, or the size you set; a stopped one gets a bar, click it to load it), no hiding, remote
  fonts, JavaScript, 3rd-party scripts and 3rd-party frames (nothing of that kind from other sites). A blue
  switch means it is on.
- Under **Rules for this page** is uBlock Origin's grid. Open it once and it stays open ([below](#rules-for-this-page)).

### The page's right-click menu

- Choose **Block element...** to open the picker on the thing you right-clicked.
- Inside a frame, **Block element in frame...** picks in that frame.
- Where large media was stopped, **Temporarily allow large media elements** lets it through on the site until
  you close the browser.
- On a filter list website, **Subscribe to filter list...** on a "subscribe" link (or a click on the link)
  opens the settings page, which asks before it adds the list.

### Rules for this page

The grid has a row for each kind of request and for each domain the page used, with how many requests went
there and how many were blocked. Each row has a cell for every site and one for this site: allow (a tick),
leave it to the lists (a circle) or block (a cross).

- A strong colour is a rule set there. A light one comes from a broader rule.
- Click a set rule again to take it out.
- Changes work after **Reload**, but only for now. **Save** keeps them in My rules, **Revert** takes them
  back.
- On `chrome://adblock`, My rules show these changes too, under "Changed in the menu for now", with "Save
  them" and "Revert them".

The grid is in the menu when "I am an advanced user" is on in the settings.

## Off and on

You switch Thoron adblock off and on whenever you like, with no relaunch:

- in the shield's menu, with the **On** switch at the top. It asks for how long: 5 minutes, 1 hour, until the
  browser closes, or until you turn it on. While it is off the shield is grey, and the menu's big button
  turns it on again;
- on `chrome://adblock`, with "Block ads and trackers on every site" and "Turn it off for a while";
- with a keyboard shortcut you set there, "Blocking off or on for every site".

While it is off, nothing is blocked or hidden on any site. Off for a while comes back on by itself. Off for
good stays off until you turn it on.

To take Thoron adblock out entirely, set "Thoron adblock" to **Disabled** on
`chrome://flags/#thoron-native-adblock` and relaunch.

## Allowing a site

- In the shield's menu, the big power button switches blocking off for the site.
- Or click the icon left of the address, open "Site settings" and set "Ads and trackers" to Allow. Reload
  the page.
- On `chrome://adblock`, under Sites, add an allowed site or take one out. **Import** and **Export** read and
  write them as a text file, one site a line.
- To allow ads everywhere: Settings, "Privacy and security", "Site settings", "Additional content settings",
  "Ads and trackers".

## Pages that are not opened

A page your lists name as harmful (malware, phishing) or as an ad site is not opened, and a page says why.
To open it anyway, click the shield:

- "Open it now" opens that site until you close the browser.
- "Always on this site" opens it for good. You can take that back on `chrome://adblock`, under the switches
  of sites.

If the blocked page only sends you on somewhere else, the page offers that address as a link.

## The dashboard: chrome://adblock

Open `chrome://adblock`, or choose **Thoron adblock** in the side menu of Settings (below Extensions). The page
has the tabs Overview, Settings, Filter lists, My filters, My rules, Sites, Logger and Backup, and one search
box that finds a setting, a list, a country or a site on any of them.

![The Overview tab of chrome://adblock](https://github.com/KuchiSofts/thoron/raw/main/docs/media/thoron-adblock-dashboard.png)

Every change is in use at once, and stays after a restart and after an update of the browser. What you choose
stays on your computer.

### Settings

The settings are uBlock Origin's:

- showing the count on the shield;
- privacy options: no pre-fetching, no hyperlink auditing, WebRTC without local IP addresses, no CSP reports,
  and uncloaking canonical names;
- what every site gets by default: no hiding, no large media, no remote fonts, no JavaScript, no third-party
  scripts or frames (uBlock Origin's "medium mode"). The menu's switches change these for one site;
- ignoring hide rules written for every site, and the size of "large media";
- "Block element..." in the right-click menu;
- the grid of rules in the menu ("I am an advanced user"), in blue and orange with "Color-blind friendly";
- the look of these pages: the theme (as the system, light or dark), the accent colour and "Disable
  tooltips";
- under the lists, whether they update on their own. Otherwise only "Update now" downloads them.

Type in "Find a setting" and only what matches stays.

The settings page and the menu follow the browser's language: English, Spanish, French, German, Portuguese or
Russian. Rules, addresses and list names stay as they are.

### Keyboard shortcuts

You set the shortcuts yourself. On the Settings tab, click a box and press Ctrl or Alt with a letter, a digit
or F1 to F12. Shortcuts can open the picker, the zapper or the logger, switch blocking,
hiding or JavaScript for the site, or switch blocking off or on for every site. They work while a page has
the focus.

### Filter lists

![The Filter lists tab of chrome://adblock](https://github.com/KuchiSofts/thoron/raw/main/docs/media/thoron-adblock-lists.png)

- Every list has a checkbox. A list that is switched off is neither used nor downloaded.
- More lists are there as uBlock Origin offers them: cookie notices, annoyances, more privacy, and lists for
  your region or language. Tick a list to add it, untick it to remove it.
- Type in "Find a list, a country or a language" and only what matches stays. The lists for regions and
  languages show each country's flag and name, and the ones for your browser's languages are suggested at
  the top. Nothing is added unless you tick it.
- Choose **View** to see the rules of a list in use, and what the list says about itself. "Show only lines with"
  finds the lines with some words.
- Choose **Update now** to look for newer lists at once.
- To add a list, paste its address (it must start with `https://`) and press **Add**. The list is checked
  first. Something that is not a filter list is refused, and the page says why. **Remove** takes it out
  again.

### My filters

Write your own rules here, one per line, and press **Save**. For example:

- `||ads.example.com^` blocks a host;
- `example.com##.banner` hides something on a site;
- `@@||example.com^` allows a site.

After Save, the page names any line that is not a filter it can use, and why. "Import and append" adds the
lines of a text file, and "Export" saves your filters as one.

Rules of a list you add, and your own rules, block and hide like any other. They cannot use the powerful
scripts that only uBlock Origin's own lists may use. "Allow custom filters requiring trust" lets your own
filters use them (scriptlets that set cookies or click elements, for example): turn it on only for filters
you understand.

### My rules

My rules are uBlock Origin's dynamic filtering, one rule per line. The most specific rule decides.

- `* * 3p-script block` blocks scripts from other sites everywhere.
- `example.com * 3p-script noop` gives them back to the lists on example.com.
- `example.com cdn.example.net * allow` lets a host through on a site, also when the menu's switches block
  other sites' scripts or frames.
- A rule can name an address too, as in uBlock Origin: `example.com https://cdn.example.net/ads/ * block`
  blocks what starts with that address on example.com, before the rules of hosts.

uBlock Origin's switch lines work too (`no-scripting: example.com true`, `no-large-media: * true` and the
others). When you save, they go to the sites' switches and the settings. "Import and append" adds the lines of
a text file, and "Export" saves your rules, switch lines included, so the file also works in uBlock Origin.

### Sites

The sites where ads are allowed, and the sites with their own switches. Add or remove a site, or **Import**
and **Export** them as a text file, one site a line.

### Logger

The logger shows the requests of your open tabs, blocked and let through.

- "Block" or "Allow" on a row makes a rule for that host.
- "Why?" names the rule that blocked a request or let it through, and its list.
- "3p" marks a request to another site. Show first-party or third-party requests only, or one type of
  request only.
- The filter takes words that must all be there, `-word` for one that must not, and `/.../` for a regular
  expression.
- Use **Pause** to keep what is there, **Clear** to see only what comes next, and **Export** to save what is
  shown as a text file.
- While it is open, the hide rules that hid something on a page you load are listed too, as "hidden", and the
  scriptlets the page got, as "injected".

### Backup

- "Back up to file" saves your lists, own rules, allowed sites, switches and settings in a file. "Restore
  from file" brings them back, on this or another computer.
- "Reset to default settings" starts over. Back up first.
- "Send to cloud storage" keeps the same backup in the browser's synced preference inside your profile, and
  "Restore from cloud storage" brings it back. Because Thoron ships without Google API keys, browser sync is
  off and nothing is sent to Google's servers; use "Back up to file" to move settings to another computer.
- "Restore from file" also reads uBlock Origin's own backup file
  ([Import and default browser](Import-and-default-browser#ublock-origins-settings)).

"Copy troubleshooting info" copies the browser's version, the lists in use and the settings you changed, to
paste where you ask for help. It holds no address you visited.

## Beyond uBlock Origin in Chromium

- HTML filtering, `##^responseheader()` and `$replace` work on every page. uBlock Origin can do these only in
  Firefox. A script a list names is taken out of the page before it runs, also when the rule depends on the
  rest of the page.
- Some rules answer a blocked request inside the page with an empty success, so the site does not notice
  (Google Docs needs this, or it keeps reconnecting). Thoron adblock gives the same answer at the network as
  well, so it holds for a page that started before its rules were ready, and for the page's workers.
- Some sites give a tracker one of their own names (`metrics.news.example`), so a rule for the tracker never
  sees it. Thoron adblock reads the real name the network learns anyway, blocks the tracker, and blocks that
  name from the start next time. uBlock Origin can do this only in Firefox. No extra DNS lookups are made.
  "Uncloak canonical names" in the settings turns it off.

## uBlock Origin

The uBlock Origin extension in Thoron is the genuine, unmodified one. Its dashboard has everything it always
had: choosing lists, your own filters, the element picker and the logger. Thoron never changes its settings
or your filters.

A new profile no longer gets uBlock Origin; a profile that has it keeps it. When both run, the shield's menu
says so: two blockers do the same work and slow pages down. Turn one of them off ("Open extensions"), or
choose "Keep both".

Thoron adblock uses code and lists by others: the adblock-rust engine by Brave Software, uBlock Origin's
scriptlets and resources by Raymond Hill and contributors, and the lists' own authors. They are named, with
their licences, in [CREDITS.md](https://github.com/KuchiSofts/thoron/blob/main/CREDITS.md) and on
`chrome://credits`.
