# Native ad blocking in Thoron (design, for the owner's approval)

Status: approved by the owner on 2026-11-09 ("do as you recommend"), with the recommendations in section 11.
Changed by the owner on 2026-11-11: the native blocker replaces uBlock Origin instead of working next to it
(section 12, which overrides sections 2 and 3 where they differ).
Extends the main design, section 10 ("Phase 2"), which already named this option. Roadmap: P5.2 (decided),
steps P5.13-P5.29.

## 1. Why

The owner asked for ad blocking that is built into the browser, so it blocks better, faster and
smarter than an extension. Today Thoron ships the genuine uBlock Origin built in: every new profile
installs it from a signed, SHA-256-pinned copy inside the browser. That works, but an extension has
limits:

- Speed. Every request is handed to the extension's background page and the network waits for
  its answer.
- Fragility. uBlock Origin needs Manifest V2, which Chromium keeps removing; each Chromium
  version needs patches to keep it alive (design 10.1 shows how one 158 change silently broke it).
- Removable. A user can disable or remove it, by accident too.

## 2. Goals, non-goals, anti-goals

**Goals**
- G1. Network blocking runs natively inside the browser, before a request leaves it, for every
  profile, always on by default.
- G2. It reads the same filter lists people already trust (EasyList, EasyPrivacy, uBlock filters,
  malware lists), with the same syntax.
- G3. Faster page loads and lower CPU and memory than uBlock Origin alone, measured with
  `thoron-qa bench` on ad-heavy local test pages.
- G4. It keeps working on every Chromium version, with no dependency on Manifest V2.
- G5. Per-site switch ("block ads on this site": on/off) in the page info bubble, kept across updates.

**Non-goals**
- ~~Replacing uBlock Origin.~~ Withdrawn on 2026-11-11: the native blocker takes over cosmetic
  filtering and scriptlets too (section 12). What stays true: nobody's installed uBlock Origin or its
  settings are touched.
- Our own filter lists. We use the community lists and credit them.

**Anti-goals (would make this a failure even if it works)**
- Breaking sites people use every day more than uBlock Origin does today.
- Any telemetry, "acceptable ads" programme or paid allow-listing.
- Losing anyone's uBlock Origin settings or custom filters.
- Weakening the sandbox or security releases (security releases always ship first, design G2).

## 3. The hybrid (replaced by section 12 on 2026-11-11)

Kept as the record of the first plan. The measurements in 9.1 showed that both blockers together cost
more than uBlock Origin alone, and the owner chose one built-in blocker.

```
page request ──> [native engine: network filters] ──blocked──> cancelled in the browser
                         │ allowed
                         v
                 [uBlock Origin, if installed: cosmetic filters, scriptlets, its own rules]
```

- The native engine decides on network requests first. A request it blocks never reaches the
  network or the extension.
- uBlock Origin keeps running as today and handles cosmetic filtering and scriptlets. It also still
  sees requests the native engine allowed, so nothing it blocks today gets through.
- If uBlock Origin ever stops working on a new Chromium, network blocking still works (G4).

## 4. Engine choice

| | `adblock-rust` (Brave) | Chromium's `subresource_filter` |
|---|---|---|
| Language, licence | Rust, MPL-2.0 (file-level copyleft, compatible with Thoron's BSD and GPL parts) | C++, BSD-3-Clause (already in the tree) |
| Filter syntax | Full ABP and uBlock network syntax, incl. `$redirect`, `$removeparam`, `$csp`, CNAME uncloaking | A subset (no redirects, no `$removeparam`, limited options) |
| Cosmetic filters | Yes (could replace uBlock's later) | No |
| Production use | Brave, tens of millions of users | Chrome's "abusive ads" intervention |
| Work to integrate | Rust crate plus a small C++ bridge; a few crates to vendor (licence-checked) | Smaller, but the syntax gaps block many uBlock rules |

**Recommendation: `adblock-rust`.** Chromium 158 already builds Rust (`enable_rust = true`) and
already vendors most of its dependencies (`regex`, `memchr`, `aho-corasick`, `serde`, `base64`).
Rust also matters for security: filter lists are untrusted input from the network, and Rust parses
them without memory-safety bugs.

### 4.1 What Chromium 158 already has (checked 2026-11-09)

`adblock` 0.13.5 (`brave/adblock-rust` at `09d297c`, MPL-2.0, Rust edition 2024). Chromium 158's own
Rust toolchain (rustc 1.101 nightly) builds edition 2024.

| Dependency | In Chromium 158 |
|---|---|
| `regex`, `bitflags`, `itertools`, `serde`, `serde_json`, `memchr`, `base64` | vendored (`third_party/rust/chromium_crates_io`) |
| ICU4X crates `idna` relies on (`icu_normalizer`, `icu_properties`, v2) | vendored |
| `flatbuffers` | in `third_party/flatbuffers` (25.9.23; `adblock` asks for 25.12.19: check in the spike) |
| `percent-encoding`, `idna`, `seahash`, `rustc-hash`, `arrayvec`, `thiserror` 1.x | to vendor with Chromium's `gnrt` tool, each licence-checked and credited |
| `addr`/`psl`, `cssparser`, `selectors` | optional features, not needed for network blocking |

### 4.2 Spike measurements (P5.13, 2026-11-09)

`adblock` 0.13.5 built with Chromium 158's Rust toolchain, the filter lists Thoron's bundled uBlock
Origin 1.75.0 ships (EasyList, EasyPrivacy, uBlock filters, privacy, badware, quick fixes, unbreak,
URLhaus: 182,989 lines), and 242,945 recorded real page requests (`adblock-rust`'s `data/requests.json`).
Three runs, spread under 5 %, PC busy with other work. Tool: `tools/qa/adblock_bench`.

| Measure | Native engine | uBlock Origin 1.75.0 on the 158 build |
|---|---|---|
| Ready at browser start | 5 ms (load a saved engine); 95 ms to build from the list text | its own start-up |
| Memory | **9.7 MB** | **110.8 MB** private (its extension process, same lists) |
| Time to check one request | **about 5 µs** (median 3.8 µs, slowest 1 %: about 21 µs) | its own matching plus a hop from the network code to the extension process and back for every request |
| Share of the recorded requests blocked | 43.4 % | (same lists) |

**Verdict: go.** The engine is fast and small, builds with Chromium's own toolchain, and parses the
untrusted lists in Rust. What the hybrid gains first is speed (blocked requests never make the extension
round trip) and blocking that survives Manifest V2's removal. While uBlock Origin keeps running for
cosmetic filtering, its memory stays; the memory saving comes when the native engine also takes over
cosmetic filtering (P5.18). Still to do in the spike: link the engine into a Thoron 158 build and block
a real page (it becomes P5.14's first step).

### 4.3 Building it into Chromium (P5.14, 2026-11-09)

- `adblock` **0.13.3**: Chromium's crate tooling refuses versions younger than 14 days (supply-chain rule), so
  0.13.5 waits.
- Crates come from Chromium's own `gnrt` (vendor, then gen), pinned and checksummed in `Cargo.lock`;
  `thoron-build rust-crates` repeats it on Windows (where `gnrt` passes paths git and `gn` reject).
- `regex` outside tests: Chromium lists the Rust `regex` crate for tests only and uses RE2 in C++.
  `adblock` always needs it. Thoron allows it (with `aho-corasick`): memory-safe Rust with guaranteed
  linear-time matching, so a hostile list cannot cause catastrophic backtracking. Recorded in
  `gnrt_config.toml` next to the setting.
- Chromium builds C++ without exceptions, so the bridge reports a failed load as an engine whose
  `is_valid()` is false, which blocks nothing.

### 4.4 First in-browser result (P5.14, 2026-11-09)

The engine runs in a Thoron 158 build: `ChromeContentBrowserClient::WillCreateURLLoaderFactory` puts its
proxy first in front of every document, worker and service-worker subresource loader; blocked requests
end with `ERR_BLOCKED_BY_CLIENT`. It is off unless the `ThoronNativeAdblock` feature is on (since
2026-11-11 `chrome://flags` has a switch for it, section 4.7). The lists
(6.9 MB) are taken at build time from the pinned uBlock Origin CRX and shipped next to the browser; the
engine is built from them on a background thread at the first page load.

On the local ad test page of `thoron-browser-checks mv2-check --native` (offline, fresh profile, no extension),
the engine alone blocked **all 10** ad requests; none reached the server. uBlock Origin on the same page
blocks 9 of 10 (its first request goes out while it starts). Cosmetic filtering stays uBlock Origin's job.

### 4.5 Saved engine shipped with each build (P5.15 step 1, 2026-11-09)

The build now also compiles the lists into a saved engine: a small host tool (`compile_engine`) builds
the engine from the lists, serializes it, checks that the result loads again and writes
`thoron_adblock_engine.dat` (9.6 MB) next to the browser. At start the browser loads this file
instead of parsing 6.9 MB of list text (in the spike, loading a saved engine took 5 ms); if the file is
missing or does not load, it falls back to building from the lists. Both files are in the installer.

Checked: with the lists file removed, the build still blocked all 10 ad requests on the test page, so
the saved engine works alone; with both files present the result is the same; the smoke test passes;
the 154-patch series applies exactly on Chromium 158.0.8127.30. Still to do in P5.15: list updates
(download, validation, and never an "allow everything" state).

### 4.6 Safe list updates (P5.15 step 2, 2026-11-09)

The browser now keeps the lists current (only with the feature on). Two minutes after start, and then
every hour, it looks whether the last check is more than 4 days old; if so it downloads the 8 lists from
the addresses uBlock Origin uses (`docs/security/NETWORK.md`), each with one fallback host, over HTTPS
only, without cookies or other credentials, through the browser's own network context. Each download
is checked on its own and keeps the previous copy (the last accepted download, else the shipped one)
when it:

- is larger than 20 MB, is not UTF-8 text, or is a web page (for example a Wi-Fi sign-in page);
- has no rules, or fewer than half the rules of the copy it would replace;
- holds an exception that allows every request (`@@*`, `@@||^`, `@@|http` and the like, with no site
  limit): no real list has one (checked against all 18 shipped and current lists).

A new engine is built only when at least one list changed, and it must still block each of six probe
requests (well-known ad and tracker scripts) that the current engine blocks; otherwise the whole update
is refused. Accepted lists, the saved engine and a small `state.json` (version, time of the last check,
per list: where it came from, its rule count and what happened) are written atomically to
`<user data dir>/Thoron Adblock/`, the state last, and the engine is swapped in at once. At the next
start the saved engine is used when this browser version wrote it; after a browser update the shipped
engine is used until the next check. Profiles and browsing data are never touched.

Tested offline with `thoron-adblock-update-check` (a local list server, throwaway profiles, the
browser accepts a test list address only on loopback): a good update is used within about 2 seconds and
blocks a new test host; after a restart the saved engine blocks it from the first request with no
download; a shrunken list, a list with `@@*`, a web page instead of a list, and an update that drops
every rule for the probe requests are all refused and the previous engine stays. Observation for P5.17:
the current URLhaus list has about 101,000 rules against 9,300 in the shipped copy, so the engine's
memory after an update must be measured.

### 4.7 Per-site switch (P5.16 step 1, 2026-11-09)

Decision (the builder's call, inside approved goal G5): the switch is Chromium's existing per-site
"Ads" content setting, not a new one. "Allow" on a site means "show ads here", which is exactly what
turning the blocker off for a site means, and it brings for free what a new setting would have to
build: storage in the profile with the person's other site settings (so it survives restarts, browser
updates and the move from Thorium), the row on every site's page in Settings > Site settings, the
"Allowed to show ads" list, and enterprise policy. "Allow" as the default turns native blocking off
everywhere. Chromium's own abusive-ads filter reads the same setting, so the two stay consistent.

- The proxy is inserted only when the top-level site (from the factory's isolation info) is not set to
  "Allow"; the check is made once per document or worker, so it costs nothing per request, and a
  changed setting applies from the next load (page info asks for a reload).
- Page info shows the Ads row on every site while native blocking is on (upstream shows it only after
  Chromium's abusive-ads filter acted on the site).

Tested offline with `thoron-qa-adblock-engine adblock-site-switch-check`, which makes the choice through the
Settings page's own handlers: with no choice all 10 ad requests are blocked; ads allowed on the test
site, or allowed by default, let all 10 through; after a normal browser exit and a new start the choice
is kept and all 10 still load.

Labels (step 2): while native blocking is on, page info and Settings call the setting "Ads and trackers"
and say what it does ("Block ads and trackers" / "Sites can show ads and use trackers", with a short
description and the two site lists named to match); with it off, upstream's "Intrusive ads" wording stays,
because then the setting only controls Chromium's abusive-ads filter. The new English strings have no
translations yet, so other languages show them in English. The check above also reads the Settings page
and fails on upstream's wording.

Blocked count (step 3): each blocked request is counted for its page (the page and all its frames) in
`blocked_count.cc`, as data attached to the page. The count lives only in memory and goes away with the
page: nothing is written to disk and nothing is sent, and no URL is kept or logged. The first blocked
request also marks the page as having blocked ads, which shows Chromium's blocked-ads icon in the address
bar (tooltip "Ads and trackers blocked"). Its bubble says how many ads and trackers were blocked on the
page and has one checkbox, "Always allow ads and trackers on this site", which sets the per-site Ads
setting and reloads the page. Upstream's "Learn more" link is hidden there while native blocking is on,
because it explains Chromium's abusive-ads filter. With the feature off the icon and bubble are
upstream's. The check above reads the page's count from the browser's verbose log
(`--vmodule=blocked_count=1`, the number only) and fails if it is lower than the number of blocked ad
requests: 10 blocked, count 10.

Seen in a desktop window (2026-11-09, throwaway profile, offline test page, read through Windows UI
Automation): the icon appears in the address bar with the label "Ads and trackers blocked"; its bubble
reads "10 ads and trackers blocked on this page", the text above, and the checkbox, with no "Learn more"
link. That look found one fault, fixed in the same step: the icon's label (also its accessible name) still
said upstream's "Ads blocked", because only the tooltip had been changed.

The page info row was read the same way: it is named "Ads and trackers" and shows its state ("Not allowed
(default)" while blocking is on). That look found a second fault, also fixed: the line under the row still
said upstream's "Site shows intrusive or misleading ads", which reads as a warning about the site when the
row is only there because Thoron's blocker is on. It now says "Thoron blocks them unless you allow them on
this site", which is true whether the row is on or off.

Changed after the first proof measurement (section 9.1): the icon no longer has upstream's expanding
label. Upstream shows it only on the rare site its abusive-ads filter acts on; with native blocking the
icon shows on most pages, and animating the label on each load took about 2-3 s of extra browser and GPU
CPU per page load in the measurement (and draws the eye for no reason). The icon, its tooltip and its
accessible name ("Ads and trackers blocked") stay; the bubble is unchanged.

Still to do: translations of the new strings. The bubble's checkbox and the page info toggle were read, not
clicked (the setting they write is the one the check above covers).

Switch on `chrome://flags` (step 4, 2026-11-11). Until native blocking is on by default, the feature
could only be turned on with `--enable-features=ThoronNativeAdblock` on the command line, which nobody does
with the browser they use every day. `chrome://flags` now has an entry, "Built-in ad blocking"
(`#thoron-native-adblock`), that sets the same feature: Default (off for now), Enabled, Disabled. Its text
says what it is and that with uBlock Origin on as well both do the same work, so one of them should be
turned off. It is an ordinary entry of `about_flags.cc`, kept in the profile like every other flag, so it
survives restarts and updates; nothing new is stored and no new code path exists. The entry stays when
native blocking becomes the default (it is then the way to turn it off as a whole).

Checked in the 158.0.8127.3000 build on throwaway profiles: the entry is on the page with its three
choices and shows Default; with Enabled the browser starts with `--enable-features=ThoronNativeAdblock`
between its flag switches, with Disabled with `--disable-features=ThoronNativeAdblock`, and with neither
the feature is off.

Crash record (added 2026-11-11). Reading a list runs the Rust parser inside the browser process, and in
Chromium a Rust panic ends the process. The check was only put on record after the new lists had been
read, so a list that made the parser abort would have ended the browser 2 minutes after every start, for
as long as the list host served it. Now the check is recorded first, with the result "interrupted", and
the final result replaces it; after an abort the next attempt is 4 days away and the previous engine stays
in use. `thoron-adblock-update-check` tests it by serving a valid but very long list and killing the
browser the moment the record appears: the record is there, and the next start downloads nothing, keeps
the previous engine and stays up (8 scenarios pass). Not done: a fuzz run of the parser itself (P5.17).

## 5. Where it plugs in

- Engine host: one engine per browser (not per profile), built from the compiled lists, shared
  read-only, so 10 profiles do not cost 10 engines.
- Request check: a `URLLoaderThrottle` (or the network service's request hook) asks the engine
  for each subresource request: URL, top-level site, resource type, third-party flag. Blocked
  requests are cancelled with `ERR_BLOCKED_BY_CLIENT`, as extensions do today. As built, a proxying
  URLLoaderFactory sits in front of each page's, worker's and service worker's subresource factory, and
  in front of the navigation factory of frames inside a page (only the frame's document is checked; a
  top-level navigation never is).
- Redirect resources (`$redirect=noop.js` and similar) come from a small bundled set of neutral
  stand-ins, the same idea uBlock Origin uses.
- CNAME uncloaking: use Chromium's DNS results to also match the real host behind a tracker's
  CNAME (extensions cannot do this on Chromium).
- Per-site switch: Chromium's own per-site "Ads" content setting (section 4.7), in the page info
  bubble and in Settings; stored in the profile like other site settings.

## 6. Filter lists and updates

- Default lists: EasyList, EasyPrivacy, uBlock filters, uBlock privacy, Peter Lowe's list and a
  malware domain list. Each has its own licence (EasyList: CC BY-SA 3.0 or GPL-3.0; uBlock filters:
  GPL-3.0); all are credited in `CREDITS.md` and `chrome://credits`.
- Updates: downloaded from their published URLs like uBlock Origin does today, at most every 4
  days, over HTTPS only. A compiled copy of known-good lists ships with each release, so a fresh
  install blocks from the first page with no download at all.
- Validation: a downloaded list is checked and compiled in a background step; if it is too large,
  not a list, empty, shrinks by more than half or allows every request, its previous copy stays, and a
  new engine that stops blocking known ads is refused whole (no "everything allowed" state; section 4.6).
- Privacy: list downloads send no identifiers or cookies, and the hosts are listed in
  `docs/security/NETWORK.md`.

## 7. Settings and people's data

- uBlock Origin's settings and custom filters are never touched; it keeps running for existing and new
  profiles.
- The native engine's state is only "on/off" and the per-site switches, stored in the profile and
  covered by the profile check and backups like everything else.
- Which lists are on, the lists a person added and their own rules are kept for the whole browser, next
  to the lists, and edited on `chrome://adblock` (section 12.13).

## 8. Security

- Filter parsing runs in Rust; lists are untrusted input and are size-limited (for example 20 MB per
  list) before parsing.
- No new process gets more privilege; the engine runs where the request decision is made, without
  new IPC that a renderer could abuse to query browsing history of other sites.
- Fuzz the list parser and the request matcher (Chromium's fuzzing setup) before it ships on by
  default. First part done 2026-11-11 with a mutation fuzzer of Thoron's own (9.3); the run with
  Chromium's coverage-guided setup followed on 2026-11-15 (12.58).

## 9. Proof that it is better (measured, not claimed)

Before it is turned on by default, with `thoron-qa bench` and new ad-heavy local test pages (copies
of typical news and recipe page structures with ad and tracker requests, served on 127.0.0.1):

| Measure | Target |
|---|---|
| Ads and trackers blocked on the test pages | at least as many as uBlock Origin alone |
| Page load time on the test pages | faster than uBlock Origin alone (until 2026-11-11: at least 10 % faster; section 11, decision 6) |
| Browser CPU during load | lower than uBlock Origin alone |
| Memory, 1 and 20 tabs | not more than uBlock Origin alone |
| Breakage | the top-100 site list loads with no new breakage compared with uBlock Origin alone |

### 9.1 First measurement (P5.17, 2026-11-10, offline part)

`thoron-qa-adblock-lists adblock-proof` loads three ad-heavy local test pages (news, recipe and blog structures: 48 ad and
tracker requests in all, some added by the ad scripts themselves as real ones do, plus third-party libraries,
fonts and images a page needs) in four configurations on fresh throwaway profiles: no blocker, uBlock Origin
1.75 alone, the native engine alone, and both. It is fully offline: the real ad and tracker host names are sent
to a local server, every other name fails, and each answer from those hosts is held back 40 ms to stand in for
the network. Before measuring, each blocker must be seen blocking and the browser must be idle; the no-blocker
run must receive every request, or the whole measurement is invalid. Results:
`docs/perf/2026-11-10-native-adblock-proof.md` (9 loads per page, 3 memory runs).

| Configuration | Through (of 48) | Load, ms | CPU, s per load | Memory 1 / 20 tabs, MB |
|---|---|---|---|---|
| no blocker | 48 | 533.9 | 0.497 | 344.4 / 809.9 |
| uBlock Origin alone | 0 | 366.6 | 0.341 | 385.1 / 840.1 |
| native alone | 0 | 345.7 | 0.317 | 356.7 / 753.7 |
| native + uBlock Origin | 0 | 434.9 | 0.383 | 395.1 / 837.4 |

- Native alone meets every target but one: it blocks as much as uBlock Origin (everything) with no
  needed resource blocked, uses less CPU and less memory (29 MB less with 1 tab, 86 MB less with 20), and
  loads 5.7 % faster, short of the 10 % target. Offline, both blockers stop the same requests before they
  leave the browser, so the load difference is only each blocker's own overhead; whether the 10 % shows up
  on a real connection is not measured yet.
- Native + uBlock Origin, the planned shipping set-up (section 3), misses load time, CPU and 1-tab memory:
  with both running, uBlock Origin still does its own network filtering (section 3: it "still sees requests
  the native engine allowed"), so its cost stays and the native engine's is added. Its load times also varied the most (worst spread 118 %). The gain the design expects
  needs uBlock Origin's network filtering turned off when the native engine is on, or uBlock Origin's role
  limited to cosmetic filtering; that is a decision for P5.17 before anything is turned on by default.
- Two faults were found and fixed by this measurement: ads in frames were not blocked (the frame's own
  document is loaded as a navigation, which the engine did not see; it now checks the documents of frames
  inside a page, never a top-level navigation, and a top-level visit to an ad host was checked to still load);
  and the expanding label of the address bar icon (section 4.7).
- Not covered yet: the top-100 breakage check, real-network load times, fuzzing, and a run on an idle PC (the
  load times here vary by up to 58 % for native alone, more than the 10 % being measured).

Second measurement (2026-11-11), with a fairer method: the pages are loaded in turn instead of one page
many times in a row, after 3 unmeasured rounds, 15 timed loads per page
(`docs/perf/2026-11-11-native-adblock-proof.md`). The first run had measured some configurations while
they were still warming up; its load time for "native + uBlock Origin" (434.9 ms) came from slow first
loads and should not be relied on. Its memory figure for that set-up stands (about 10 MB more than uBlock
Origin alone, the size of the engine).

| Configuration | Through (of 48) | Load, ms | CPU, s per load | Memory 1 / 20 tabs, MB |
|---|---|---|---|---|
| no blocker | 48 | 474.6 | 0.341 | 354.1 / 831.4 |
| uBlock Origin alone | 0 | 343.4 | 0.316 | 380.9 / 859.2 |
| native alone | 0 | 323.4 | 0.289 | 344.8 / 738.1 |

Native alone against uBlock Origin alone: the same blocking, 5.8 % faster loads (per page 4 % to 8 %), 8.5 %
less CPU, 36 MB less memory with 1 tab and 121 MB less with 20. The load-time target of 10 % is not met
on these pages, twice now with the same result. Both blockers stop the same requests here, so what is
left to gain is only each blocker's own overhead, about 7 ms per page. Whether the target is the right one
is the owner's call; a measurement on a real connection is still open. These numbers are from before the
native blocker does cosmetic filtering and scriptlets (section 12), which will add work; the measurement
is repeated when they are in.

Measured in turns (2026-11-11). The tool used to measure one configuration from start to end
before the next. On a desktop that is also used for other things that is not a fair comparison: if the
machine gets busier half way, only the later configurations pay, and the same build gave the native
blocker 10.2 % in one run and 8.6 % in the next. `thoron-qa-adblock-lists adblock-proof --turns N` now starts all
browsers first and takes the measured loads in N turns, one configuration after the other in each turn
(a different one first each time), counting each turn's CPU on its own. With three turns, on the build
with everything up to P5.25 (`docs/perf/2026-11-11-native-adblock-proof-turns.md`):

| | Control | uBlock Origin | Native |
|---|---|---|---|
| Ads and trackers through (of 48) | 48 | 0 | 0 |
| Load, ms | 471.9 | 348.6 | 327.5 |
| CPU, s per load | 0.339 | 0.354 | 0.300 |
| Memory, 1 / 20 tabs, MB | 352.9 / 822.6 | 393.1 / 846.2 | 354.7 / 770.3 |

The native blocker loads the test pages 6.1 % faster than uBlock Origin, with 15 % less CPU and 38 to
76 MB less memory. That agrees with the quiet morning runs (6.5 %, 15 %) and not with the 10.2 % of the
afternoon. The 10 % load target is not met. Later comparisons should use `--turns`.

### 9.2 Breakage on popular sites (P5.17, 2026-11-11)

`thoron-qa-adblock-lists adblock-breakage` loads real sites: 99 of the first 100 domains of the Tranco research ranking
(list Y895G, 2026-11-10) whose home page is a real page on the same site (`tools/qa/sites/`; one is left out
because the repository's content rules do not allow its name). Each is loaded with
uBlock Origin alone, the native engine alone, and both, in throwaway profiles. A site is flagged when a
configuration does worse than uBlock Origin alone (did not load, a first-party request blocked that uBlock
Origin let through, clearly more script errors, clearly less text), and only if a second load repeats it.
Results: `docs/perf/2026-11-11-native-adblock-breakage.md`.

- 97 sites could be compared (2 did not load with uBlock Origin either). With the native engine alone all
  97 loaded; none lost text and none threw more script errors.
- 4 sites were flagged, all for first-party tracking requests: apple.com (Adobe Analytics), cnn.com (the
  Adobe Launch tag script), vk.com (a CSP report address), applovin.com (an ad script). On apple.com and
  cnn.com uBlock Origin does not let these through either: its lists answer them with a harmless stand-in
  (`redirect=1x1.gif`, `redirect-rule=noopjs`), which the native engine could not do yet and blocked
  outright. That is the first piece of section 12.
- The native engine blocked more requests in all (831 against 716), partly for the same reason: a request
  uBlock Origin answers with a stand-in does not count as blocked.
- Limits: home pages only, no sign-in, no clicking, one location, headless. It finds pages that fail to
  load, not a menu that stops working. Flags are leads to check by hand.
- After stand-ins were added (P5.19, section 12.2) the four flagged sites were loaded again: apple.com and
  cnn.com are no longer flagged. vk.com (a CSP report address) and applovin.com (an ad script) still
  differ; applovin.com also serves the two set-ups pages of different length, so it is a weak comparison.
- With scriptlets and hide rules in (P5.20, P5.21) the 99 sites were loaded again, since those are the
  changes most likely to break a page (`docs/perf/2026-11-11-native-adblock-breakage-p521.md`): 96 could be
  compared, all 96 load with the native blocker, none is flagged for lost text or script errors, and the
  only two flags are the same two tracking requests on vk.com and applovin.com. One caution when reading
  the text counts: uBlock Origin does not hide elements in a headless browser on this build (P2.18), the
  native blocker does, so a page can show a little less text with it (ibm.com: 12 % less) because ad and
  promotion blocks are hidden. Clicking through pages is still not covered.
- With procedural rules, `$removeparam` and `$csp` in (P5.22) the 99 sites were loaded once more
  (`docs/perf/2026-11-11-native-adblock-breakage-p522.md`): 97 could be compared, the only two flags are
  the same two tracking requests on vk.com and applovin.com, and no site shows less than 80 % of the text
  it shows with uBlock Origin. One site, instagram.com, did not load with the native blocker on the first
  try and did on the second, which is why it is not flagged. Loaded twice more with both blockers, it
  loaded with both once (the same text) and with neither once: the site is unsteady in this harness, with
  either blocker. launchpad.net loaded with neither that afternoon.
- One thing learned on the way: starting the browser with `--user-agent` stops uBlock Origin from blocking
  anything on this build, so the tool sets the user agent per tab instead.

### 9.3 Fuzzing the list reading (P5.17, 2026-11-11)

The browser downloads filter lists and reads them in its own process. The engine is Rust, and in
Chromium a Rust panic ends the process, so a list that makes the reading panic would close the browser.
The lists come from a few hosts over HTTPS and are checked first (4.6), but the reading itself has to
survive any text.

- `fuzz_lists` is a build-machine tool in `components/thoron_adblock/` (not shipped). It takes real
  lines of the bundled lists, changes about four in ten (cuts, repeats, splices of other lines, filter
  operators, quotes, brackets, control characters and non-ASCII characters put in), and builds an engine
  from each small list the way the browser does. Then it asks everything the browser asks: what to do
  with requests of every type (WebSocket among them), the clean address, the policy for a document,
  what a document needs, generic hide rules, and saving and loading the engine. It runs the very code
  the browser runs: for that the engine's glue moved out of the bridge file into `engine_core.rs` and
  `cosmetics.rs`, which the bridge now only wraps.
- It also checks what the answers must always keep: a style sheet has one rule per line and nothing
  that leaves its rule; a rule for the page-side runner is valid JSON without a raw `<`; a cleaned
  address is the original with fewer parameters; a policy is plain text and asks for no reports; a
  stand-in comes only with a block; an engine saved and loaded decides as before.
- Result: two runs (2 and 8 minutes, two seeds), 832,376 lists and 26.6 million decisions: no abort,
  no rule broken, no decision that differs after saving and loading. Before that, the two parsers that
  are Thoron's own (procedural selectors, the `$removeparam` forms) took 18 million changed inputs on
  their own without an abort.
- What this is not: it changes text blindly, it does not watch which code a change reaches, so a
  deeply hidden case can escape it. Chromium's own setup does watch (coverage-guided, with memory
  checks). A target for it is the remaining part of this gate. The C++ side is not covered by either:
  it refuses a list that is not valid text before the engine sees it (4.6).
- After an abort the list that caused it is in `fuzz_lists_last.txt`; `fuzz_lists --replay` runs it again.

## 10. Steps (roadmap P5.13-P5.29)

1. P5.13 Spike (throwaway): link `adblock-rust` into a 158 build, block with a hard-coded EasyList,
   measure. Decides go or no-go.
2. P5.14 Engine: vendored crates (licence-checked, credited), C++ bridge, request
   throttle, `ERR_BLOCKED_BY_CLIENT`, redirect resources, tests.
3. P5.15 Lists: bundled compiled lists in each release, safe background updates, validation.
4. P5.16 UI: per-site switch in page info and Settings; a blocked-count badge (local only).
5. P5.17 Proof: the measurements of section 9; fuzzing; on by default only when all targets pass.
6. P5.18 Later: CNAME uncloaking.
7. P5.19-P5.29: the native blocker takes over the rest of uBlock Origin's work (section 12.8).

## 11. Decisions (approved 2026-11-09)

1. Approve the hybrid (native network blocking, uBlock Origin kept for cosmetics and its own rules).
2. Approve `adblock-rust` (MPL-2.0) as the engine.
3. Approve the default lists in section 6.
4. Native blocking on by default for everyone once section 9's targets pass (with the per-site switch
   to turn it off).

Decided 2026-11-11. Three questions were open for the owner. The owner left them to the engineering
judgment: whatever makes the browser faster, better and smarter.

5. New profiles get no built-in uBlock Origin once native blocking is on by default. Two blockers doing
   the same work cost memory and time and block nothing more (9.1). Existing profiles keep uBlock Origin
   and everything in it; nothing is removed, and it stays one click away for anyone who wants it.
6. The bar for turning native blocking on is not a number picked in advance. The 10 % load-time target
   was a guess made before anything was measured. The bar is: not worse than uBlock Origin on any
   measured axis (blocking, load time, CPU, memory, stand-ins), measured in turns. That is met: 6.1 %
   faster, 15 % less CPU, 38 to 76 MB less memory, the same blocking (9.1). What still holds it back is
   correctness, not speed: no flag on the real-site run that is not explained (none is open), WebSocket
   connections blocked (done, 12.12), and the list parser fuzzed (first part done, 9.3; the run with
   Chromium's coverage-guided setup is left). It stays off by default until those are done.
7. Scriptlets and stand-ins update with each Thoron build until signed updates exist (P5.23). They are
   code that runs inside every page; fetching them from anyone at run time without a signature would
   be the less safe choice, however fresh.

## 12. Native only (the owner's decision, 2026-11-11)

Section 9.1 ended with a question: what should uBlock Origin do when the native engine is on, since both
together cost more than uBlock Origin alone? The owner's answer: skip uBlock Origin. Ad blocking is to be
built into the browser, it must still be able to update its scripts and block lists, and it should be
smart. This replaces the hybrid of section 3 and decision 1 of section 11.

### 12.1 What the native blocker takes over

| uBlock Origin does | Native piece | Step |
|---|---|---|
| Network blocking, frames included | the engine and request proxy (4.3-4.6) | done |
| Stand-ins (`$redirect`, `redirect-rule`): a blocked script or image is answered with a harmless copy, so the page does not break | resources from the pinned uBlock Origin package; the proxy answers with the stand-in | done (P5.19) |
| Scriptlets (`##+js(...)`): small scripts that defuse ad and anti-blocker code inside the page | the same resources, run at document start | done (P5.20) |
| Cosmetic filtering for one site (`example.com##.ad`) | a style sheet sent with the document | done (P5.20) |
| Generic cosmetic filtering (`##.ad-banner`) | the page reports the classes and ids it uses; the engine answers with the selectors to hide | done (P5.21) |
| Procedural cosmetic filters (`:has-text()`, `:upward()`), `$removeparam`, `$csp` | a small page-side runner; a clean address (an internal redirect for documents); a policy on the document's response | done (P5.22, section 12.9) |
| A redirected request checked again at each hop | a watcher on every request; an interceptor on every navigation | done (P5.25, section 12.10) |
| The scripts workers and service workers are started from | the request proxy sits in front of those loaders too | done (P5.27, section 12.11) |
| WebSocket connections | the browser is asked before each connection of a frame | done (P5.29, section 12.12) |
| `$urlskip`: a navigation to a redirector goes straight to the destination | a module of the engine and the navigation interceptor (12.14) | done (P5.26, first part) |
| `$permissions`: the lists switch browser features off for a document | a module of the engine and the document throttle (12.15) | done (P5.26, second part) |
| `$header`: a request ends when the server's answer gives it away; the request's real method | a module of the engine, the request watcher and the document throttle (12.16) | done (P5.26, third part) |
| `$uritransform`: a request goes to the address a trusted rule makes of its own | a module of the engine, the navigation interceptor and the request proxy (12.17) | done (P5.26) |
| `:shadow()`: hide rules look inside shadow trees, open or closed | the procedural runner (12.18) | done (P5.26) |
| `$replace`, HTML filtering | rewrite a response's body, which uBlock Origin can do only in Firefox | left out (P5.26) |
| Preloads announced by early hints | a throttle on the browser's own requests (12.19) | done (P5.28) |
| List updates | 4.6 | done |
| Scriptlet and resource updates | 12.4 | P5.23 |
| Per-site switch, blocked count | 4.7 | done |
| Lists on and off, added lists, own rules | a settings page, `chrome://adblock` (12.13) | done (P5.30) |
| Element picker | 12.6 | later |

### 12.2 Resources: scriptlets and stand-ins

Source: the pinned, SHA-256-checked uBlock Origin package the build already downloads, the same one the
lists come from, so lists and scriptlets always match. A build step (`extract_resources.py`, which runs
`assemble_resources.mjs` with the build's own Node.js) unpacks the scriptlet modules and the redirect
resources and writes them as `thoron_adblock_resources.json` next to the browser. For uBlock Origin 1.75.0
that is 98 scriptlets, 53 helper functions and 47 redirect resources. The engine loads the file at start;
the saved engine does not hold resources.

Trust: uBlock Origin marks 34 of them as needing trust (they can set cookies, click elements or rewrite
responses) and lets only its own lists use them. Thoron keeps that rule: those resources carry a permission
bit, and only the lists whose id starts with `ublock-` are parsed with it. EasyList, EasyPrivacy and the
malware list cannot use them.

Stand-ins as built (P5.19, 2026-11-11): the engine's answer for a request is now "allow", "block", or
"block and answer with this stand-in". For the last one the request proxy sends the page a finished 200
response holding the stand-in (an empty script, a 1x1 image, an empty document for a frame), marked as the
network would have marked a real answer (same-site, CORS or opaque), and nothing reaches the network. A
`redirect-rule` filter only supplies its stand-in when another filter blocks the request. Checked:
- 16 engine tests, among them the stand-in rules, a list that is not allowed trusted scriptlets, and a
  saved engine that keeps its rules' trust but needs its resources given again;
- on the offline test pages (`thoron-qa-adblock-lists adblock-proof`, which now tells a stand-in from a real load and
  from a block) the native engine answers the same 12 blocked scripts with stand-ins as uBlock Origin,
  with nothing let through and nothing needed blocked;
- the page's blocked count includes requests answered with a stand-in
  (`thoron-qa-adblock-engine adblock-site-switch-check`: 10 stand-ins, count 10).

### 12.3 In the page

- When a document's navigation is ready to commit, the browser asks the engine what that document needs
  (its hide selectors, its scriptlets, its exceptions) and sends it to the renderer on a channel-associated
  interface, the way Chromium's own subresource filter activates a document. The renderer adds the style
  sheet and runs the script at document start, before any page script.
- Nothing is injected on a site where the person turned blocking off, on `chrome://` pages or on
  extension pages.
- Generic hiding: a small script in an isolated world collects class names and ids as the page builds
  (in batches) and asks the browser for the matching selectors.
- Scriptlets run in the page's own world, as uBlock Origin's do. They are the same code, so a site cannot
  tell Thoron's blocker from uBlock Origin by them.

As built (P5.20, 2026-11-11):
- Browser: one observer per WebContents (attached with Chromium's other universal observers, only while
  the feature is on). At `ReadyToCommitNavigation` of an http(s) document, in the page or in a frame, it
  reads the per-site switch for the page, asks the engine, and sends a style sheet and a script on the
  frame's channel-associated `DocumentAgent` interface. Nothing is sent for error pages, same-document
  navigations, other schemes, or a site where the person allowed ads.
- Renderer: a frame agent keeps what arrived for the document that commits next, and applies it when the
  embedder runs its document-start scripts: the style sheet as a user style sheet (the page's own styles
  cannot take it back), the script in the page's world. A document the browser sent nothing for gets
  nothing; what was sent for an earlier navigation never carries over.
- The script: the site's scriptlets inside one function with a shared `scriptletGlobals`, as uBlock Origin
  runs them, so their helper functions stay out of the page's global scope.
- The style sheet: one `selector{display:none!important}` rule per line. A selector that holds a brace, an
  open comment or a control character is left out, so a list can hide elements but never add other CSS
  to a page (adblock-rust is built without its optional CSS validation).
- Besides a site's own rules the engine returns the generic rules that cannot be looked up by class or
  id (uBlock Origin's "highly generic" set): 546 selectors, about 22 KB, for every document that has no
  `generichide` exception. Rules that can be looked up by class or id are P5.21.
- Checked with `thoron-qa-adblock-engine adblock-cosmetic-check`, which picks a site from the bundled lists that has
  both a simple scriptlet rule and a simple hide rule and serves a page under its name from a local
  server: with blocking on, the scriptlet ran before the page's first script and the element is hidden,
  in the page and inside a frame; with blocking off, or ads allowed on that site, nothing is touched.
  17 engine tests cover the rest (trust per list, the selector check, the wrapper).
- Cost: the measurement of 9.1 was repeated with stand-ins, scriptlets and hide rules in
  (`docs/perf/2026-11-11-native-adblock-proof-p520.md`): the native blocker loads the test pages 7.6 %
  faster than uBlock Origin (306.9 against 332.3 ms; 5.8 % before), with 28 % less CPU per load and 80 to
  90 MB less memory. The added work does not show; the 10 % load target is still not met.
- Known differences from uBlock Origin: 22 of its scriptlets ask for an isolated world and run in the
  page's world here; `war:` arguments (a scriptlet answering a fetch with one of the extension's files)
  resolve to nothing; frames that never navigate (`about:blank`, `srcdoc`) get nothing. (Procedural
  filters came with P5.22: section 12.9.)

Generic hide rules as built (P5.21, 2026-11-11). The lists hold about 13,000 rules of the form
`##.ad-banner` or `###ad-top`. Sending them all to every page would cost every page; instead:
- The frame agent walks its document and collects the class names and ids it has not reported yet: when
  the DOM is ready, at load, and 1, 3, 7 and 15 seconds after load for content the page adds late. It
  sends them to the browser (at most 4,000 names per question, 40,000 per document, names up to 128
  characters) and inserts the style sheet that comes back as a user style sheet.
- The browser answers through a per-frame `DocumentHost` interface. It decides by the address the asking
  frame has committed and the page it is in, never by anything the frame says about itself: the site's
  exceptions are applied, a `generichide` exception or ads allowed on the site means no answer, and a
  question with more than 8,000 names is not answered.
- A rule stays in force once inserted, so elements that arrive later with an already reported class are
  hidden at once. What is missed: a class name that first appears more than 15 seconds after load. A
  mutation observer would catch those and is left for later, if the breakage and blocking checks ask for it.
- Checked with `thoron-qa-adblock-engine adblock-cosmetic-check`: an element with a generic rule's class that is there
  from the start and one the page adds a second after load are both hidden, in the page and in a frame,
  and neither is with blocking off or ads allowed on the site.
- Cost: none that the measurement shows. With generic rules in, the test pages load in 306.8 ms (306.9
  before), 6.5 % faster than uBlock Origin (328.2 ms), with 15 % less CPU per load and 45 to 101 MB less
  memory (`docs/perf/2026-11-11-native-adblock-proof-p521.md`).

### 12.4 Updates

- Lists: as today (4.6): every 4 days, from the list hosts, each list checked, never a fallback to
  "allow everything".
- Scriptlets and resources are code that runs inside every page, so they are never fetched from a list
  host or any other third party while the browser runs. They ship with each Thoron release, built from
  the pinned package. Once the updater exists (P3) they can also arrive between releases as a small data
  update: built by Thoron's release process from a newer pinned uBlock Origin, signed with the release
  key, checked before use, with the shipped copy as the fallback. Until then they update with each
  build, which is the decided way (section 11, decision 7).
- A filter that names a scriptlet the installed resources do not have is ignored, as in uBlock Origin.

### 12.5 uBlock Origin itself

- Existing profiles: nothing is removed or changed. A profile that has uBlock Origin keeps it, with its
  settings and custom filters.
- New profiles: once native blocking is on by default, the built-in uBlock Origin is no longer installed
  into new profiles (decided 2026-11-11: section 11, decision 5); so since 2026-11-15 (12.58).
- A person who runs both gets double filtering. The menu says so, with a button to the extensions page
  and "Keep both" (12.58). Nothing is turned off silently.

### 12.6 Smart, beyond parity (in order of value)

1. CNAME uncloaking (P5.18): match the real host behind a first-party alias, which no extension can do
   on Chromium.
2. A short "what was blocked on this page" list in the bubble, kept in memory only.
3. Custom filters and an element picker in Settings.
4. A one-click "this site is broken" that turns blocking off for the site and keeps the reason on the PC.

### 12.7 Security review of the change

- Scriptlets are the sensitive part: code injected into pages. Their source is pinned by SHA-256 and
  converted at build time; nothing is fetched from third parties at run time; updates must be signed; and
  the powerful scriptlets are limited to uBlock Origin's own lists.
- A list update can choose which of the installed scriptlets runs on which site, with which arguments.
  The lists have the same power in uBlock Origin. The checks of 4.6 and the trust rule limit it, and the
  list hosts are reached over HTTPS only.
- A renderer receives only what its own document needs and cannot ask the browser about other sites. The
  one question it can ask (generic hide rules for class names and ids) is answered by the address the
  frame has committed, is bounded in size, and its answer holds only public list rules, nothing about
  the person or other pages.
- The build runs the package's scriptlet modules once with Node.js to read them. Importing them only
  registers functions, and the package is the pinned one.
- Licence: uBlock Origin's scriptlets and resources are GPL-3.0. They ship unmodified in their own data
  file, with their licence and source named in `CREDITS.md` and `NOTICE`, as the bundled uBlock Origin
  package already is. To be confirmed in the licence inventory (L.1).

Added with P5.22 (procedural rules, `$removeparam`, `$csp`):
- The procedural runner is Thoron's own code and runs in an isolated world, so a page cannot replace the
  DOM functions it uses. It gets its rules as data (JSON, with `<` escaped); nothing from a list is ever
  run as code. A list can make it slow with a costly regular expression or XPath, on the site the rule
  names, as it can in uBlock Origin; the runner limits how often it looks, not how long one look takes.
- A list cannot put the runner on every page: a procedural rule without a site is not applied (12.9).
- The marks it puts on elements are attribute names of 12 random letters, new for every document: a page
  cannot know them beforehand or recognise the blocker by them. A page can still see that an attribute
  appeared, as with uBlock Origin.
- `:style()` declarations go into a user style sheet only if they cannot leave their rule and cannot make
  the page fetch anything (`url(`, `image-set(` and the like are refused, as in uBlock Origin).
- `:remove-attr()` can take any attribute off an element of the site its rule names, a frame's `sandbox`
  included. uBlock Origin gives every list the same power; it is recorded here, not limited.
- `$removeparam` can only make a query shorter. The browser checks what the engine returns: scheme, host,
  port, path, user info and fragment must be the request's own, or the address is not used.
- `$csp` can only take permissions away from a page. adblock-rust lets a rule through whose policy tells
  the page to send reports somewhere (`report-uri`, `report-to`), which a list could use to learn what
  people load; uBlock Origin refuses such rules and so does Thoron. Only the lists' own policy text is
  parsed in the browser process (plain ASCII, at most 4,096 bytes); the site's headers stay as the network
  service parsed them.
- The throttle that does this sees every document request and holds no state beyond the request.

Added with P5.25 (redirects):
- The redirect watcher passes a request's messages on unchanged, both ways. What the renderer sends when
  it follows a redirect is still checked by the network service as coming from that renderer: the
  request's factory keeps the renderer's process id, whoever relays the message.
- The only thing the watcher changes is a redirect's target, and only to the same address with a
  shorter query (the same check as for a request's first address). The network service would refuse a
  target of another origin or one with a user name or password; such a target is left as it is.
- The navigation interceptor answers a request itself in two cases only: an internal redirect to the
  same address with a shorter query, and the refusal of a frame the lists block. A site cannot use it
  to keep a navigation going in circles: an address is cleaned once per navigation.
- Both decide with the engine on the UI thread, by the document that asked, as the request proxy does.

Added with P5.29 (WebSockets):
- A blocked WebSocket is dropped before anything is sent. Every other connection is opened as the
  browser opens it when nobody steps in, or handed to an extension that asked to see it, as before.
  The decision uses the address the frame has committed and the page it is in.

Added with P5.27 (worker scripts):
- The scripts workers and service workers start from are judged like any other request. Whether ads are
  allowed is read for the page of the document that starts a worker, and for a service worker's own site
  (it has no page). A service worker's script is its code for every later visit, so blocking an import
  there matters more than blocking one request: it keeps a third party's code out of the site's service
  worker.

### 12.8 Steps

- P5.19 resources and stand-ins.
- P5.20 scriptlets and site-specific cosmetic filtering.
- P5.21 generic cosmetic filtering.
- P5.22 procedural filters, `$removeparam`, `$csp`.
- P5.23 signed resource updates (with the updater, P3).
- P5.24 the hand-over from uBlock Origin (new profiles; the notice when both run).
- P5.25 a redirected request is checked again at each hop (found while building P5.22; done, 12.10).
- P5.27 the kinds of request that did not pass the request proxy at all (done, 12.11).
- P5.28 preloads announced by early hints, which Chromium offers to nobody (12.11).
- P5.29 WebSocket connections (done, 12.12).
- P5.26 the filter syntax still missing after P5.22 (section 12.9).
- P5.18 stays CNAME uncloaking. **P5.17**'s targets now compare the native blocker alone with
  uBlock Origin alone.

### 12.9 The rest of the syntax (P5.22, 2026-11-11)

What the bundled lists use (counted, uBlock Origin 1.75.0's lists): of about 32,400 hide rules, about 800
need more than CSS (`:has-text()` 533 times, then `:has()` around an operator, `:upward()`, `:others()`,
`:xpath()`, `:matches-css()` and others); 715 rules restyle with `:style()`, about 180 remove an element,
an attribute or a class. 260 rules use `$removeparam` (244 name one parameter, 10 give a pattern, 5 give
nothing and mean every parameter, 1 names a parameter that is a path) and 6 are exceptions to it. About
90 rules use `$csp`.

Procedural hide rules.
- adblock-rust is built here without its CSS parser (it would add two more vendored crates and their
  dependencies), so it hands a rule's selector over as one string. `procedural.rs` splits it into plain
  CSS and a list of tasks, and refuses what cannot be run. A selector without an operator stays CSS
  (`:-abp-has()` becomes `:has()`). Of the lists' hide rules, all but two compile; the two use `:shadow()`.
- Operators: `has-text` (also written `-abp-contains` and `contains`), `upward`, `xpath`, `matches-css`,
  `matches-css-before`, `matches-css-after`, `matches-attr`, `matches-path`, `matches-media`,
  `min-text-length`, `others`, `watch-attr`, `has` and `not` around another procedural selector, and CSS
  that continues after an operator. Not built: `shadow` (2 rules), `matches-prop` (none).
- A procedural rule must name a site, as in uBlock Origin. adblock-rust would accept one written for
  every site (`##div:has-text(Ad)`), and it would then put the runner, and the rule's cost, on every
  page. Such rules are found once per engine (by asking it about a site no list names) and never
  applied. The bundled lists have none.
- Actions: no action hides; `:style(...)`; `:remove()`; `:remove-attr(...)`; `:remove-class(...)`. A
  `:style()` rule with a plain CSS selector is CSS in the document's style sheet and needs no runner.
- The runner (`procedural.js`, about 8 KB, Thoron's own code) is sent only to a document that has such
  rules, with the rules as data, and runs in an isolated world of its own at document start. It marks
  what a rule finds with an attribute; the document's style sheet says what a mark means (hidden, or the
  rule's style). It looks when the DOM is ready and again when the page changes, waiting ten times as
  long as the last look took (at least 50 ms, at most 5 s). An element a rule no longer describes loses
  its mark.

`$removeparam`.
- adblock-rust applies `$removeparam=name` and reports the clean address with its answer for a request.
  It drops the other forms when it reads a list. `query.rs` finds them: no value (every parameter goes),
  a pattern, and exceptions (for everything, or for one parameter). Each kind is rewritten into rules
  adblock-rust can match and kept in a small engine of its own; one first question ("does any of them
  match?") keeps the cost for ordinary requests at one extra lookup. Patterns are not run as regular
  expressions: the shapes the lists use (one word or several, with or without `^`, a group and `\b`:
  `^ad`, `^(cookie|ga_|u_)`, `web_only=`) are matched by a few lines of code, so no pattern from a list
  can make matching slow. That covers 8 of the 10 pattern rules; the other two use a lookahead and are
  not applied, nor is the one rule whose parameter name is a path. These rules are saved with the
  engine, which has a header of its own now; a saved engine of another layout is refused and built
  again from the lists.
- As in uBlock Origin, a rule without a request type applies to documents, frames and fetches.
- A document's own request (a page, or a frame in one) is cleaned before it goes out: the changed
  address becomes an internal redirect, so the address bar, the history and the page's own scripts see
  the clean address, and the server never sees the parameter. Every other request is sent out with the
  clean address without telling the page. (Built first as a loader throttle; since P5.25 a navigation
  interceptor does it, at the start and after every redirect: 12.10.)
- Not built: an exception for a pattern, and "every parameter but this one" (neither is in the lists).

`$csp`.
- A loader throttle adds the lists' policy to a document's response, for a page and for a frame: as a
  header and in the parsed form the navigation reads. For a frame, a rule's `domain=` goes by the
  document that asked for the frame, and by the page it is in when that is not known.
- A policy with `report-uri` or `report-to` is not applied (12.7).

Checked (2026-11-11, on the build with all of it):
- 47 unit tests in the engine crate: 12 for the selector compiler, 7 for the `$removeparam` forms, 10 new
  ones for the bridge (clean addresses, the dropped forms before and after saving, policies, rules for
  the runner, a saved engine of another layout).
- `thoron-qa-adblock-engine adblock-syntax-check`, offline, on throwaway profiles. It runs the runner on a fixture
  page with 25 hand-written rules, one per operator and action, and again after the page changes (a
  watched attribute, a new element, text that no longer matches). Then it takes the first simple real
  rule of each kind from the bundled lists and serves a page under that rule's site name: an element
  with the rule's text is hidden and one without is not; the ancestor a rule climbs to is hidden and the
  one above it is not; an element is removed; a class and an attribute are taken off; a style is applied;
  a parameter is gone from the page's address (the server and the page both see the clean one), from a
  frame's and from a fetch, and stays on an image; a page under a rule's `worker-src 'none'` has its
  worker refused, reported against that very policy. All of it also inside frames of another site's
  page, and none of it with blocking off or with ads allowed on the site.
- The earlier checks still pass: cosmetic rules (4 of 4), the per-site switch, list updates (which now
  save and load the engine in its new layout), and all 154 patches apply.
- Cost (`docs/perf/2026-11-11-native-adblock-proof-p522.md`): with all of it in, the test pages load in
  318.0 ms with the native blocker against 339.8 ms with uBlock Origin, 6.4 % faster (6.5 % before P5.22),
  with nothing let through, the same 12 stand-ins and 27 to 90 MB less memory. CPU per load was 0.264 s
  against 0.285 s, 7 % less, where the run before P5.22 had 15 %. That says little: this run was on a
  busier machine. The control, which runs none of the blocking code, took 20 % more CPU than in the
  morning's run, and every spread was wider. The tool measures one configuration after the other, so a
  machine that gets busier half way moves the comparison; measuring them in turns, on a quiet machine,
  is added to P5.17. Breakage on the 99 real sites did not change (9.2). A first run the same day, on the build before the last three changes and with the
  Python tests running beside it, gave 5.1 % and 11 % and is not used.

Still missing from uBlock Origin's syntax (P5.26), with how often the bundled lists use each: `$urlskip`
(238 rules; skips a redirect page), `$replace` (76; rewrites a response, trusted lists only), `$header`
(39; blocks by response header), `$uritransform` (14), `$permissions` (11; like `$csp` for the
Permissions-Policy header), `:shadow()` (2), HTML filtering (`##^`). Their rules are ignored, as they are
by adblock-rust itself.

### 12.10 Redirects (P5.25, 2026-11-11)

A request the lists allow can be redirected by its server: to a host they block (a "go" link on the
site itself that leads to an ad server), or to an address with a tracking parameter (the link in an
e-mail that goes through a click counter first). uBlock Origin sees every hop of a redirect. Until this
step the native blocker judged a request's first address only.

Requests other than documents.
- Every request the proxy lets out gets a `RedirectWatcher` between its loader in the network service
  and its client in the renderer. It passes everything on, and puts the target of each redirect to the
  engine before the client hears of it. Blocked: the request ends with `ERR_BLOCKED_BY_CLIENT`, as if the
  page had asked for that address itself (no stand-in is served for a redirect's target). Parameters to
  take out: the client is told the redirect leads to the clean address, and the network service follows
  it there.
- The watchers live on one background sequence. Putting the browser's UI thread into the path of every
  response is what makes request-watching extensions slow; here only a redirect asks the UI thread,
  where the engine is.

Documents (a page, a frame in one).
- A `DocumentRequestInterceptor` looks at the request at the start of a navigation and again after
  every redirect, the way the browser's own upgrade to https does. An address with parameters to take
  out is answered with an internal redirect to the clean address, so the address bar ends up clean
  after a redirect too. A frame the lists block is refused, or answered with its stand-in.
- It replaces two earlier pieces: the loader throttle no longer cleans the first address (it only adds
  `$csp` policies), and the request proxy no longer sits in front of frame navigations.
- A site that answers the clean address by sending the browser back to the one with the parameter gets
  its way: an address is cleaned once per navigation, then loaded as it is. Without that, such a site
  would not load at all.

Checked (2026-11-11):
- `thoron-qa-adblock-engine adblock-redirect-check`, offline, on throwaway profiles. A page whose requests all meet
  a redirect first: a script, an image, a fetch, a frame and a script through two redirects that lead to
  an ad host never reach it, and the script does not run; a fetch and a frame redirected to an address
  with a parameter are asked for at the clean address; a script and an image redirected within the site
  still load. A page address reached through a redirect is asked for clean, and the page itself sees
  the clean address. A site that insists on its parameter loads, after one clean try. With blocking off,
  or ads allowed on the site, every redirect is followed as it is. The check also makes sure every hop
  was really asked for, so a request blocked before its redirect cannot pass for a blocked redirect.
- The earlier checks pass on the same build: syntax (runner and all four modes), cosmetic rules, the
  per-site switch with its blocked count, list updates; 154 patches apply.
- Cost. Two runs on this build (`docs/perf/2026-11-11-native-adblock-proof-p525.md`, `...-p525-run2.md`):
  the test pages load 10.2 % and 8.6 % faster than with uBlock Origin (306.1 against 340.8 ms, 325.3
  against 355.8 ms), with 30 % and 27 % less CPU and 25 to 109 MB less memory. The builds before measured
  6.5 % and 6.4 %. The two runs differ from each other as much as the builds do, so they could not say
  whether the 10 % target is met. Measured in turns the same day (9.1), the answer is 6.1 % faster
  with 15 % less CPU: the watcher on every request shows no cost, and the target is not met. The 10.2 %
  was the luck of the order the configurations ran in.
- Real sites (`docs/perf/2026-11-11-native-adblock-breakage-p525.md`): 97 of the 99 could be compared.
  The two known flags are unchanged (vk.com, applovin.com: one tracking request each). baidu.com is
  flagged for less text (189 against 305 characters), which looked like this change, since that site
  redirects on entry. It is not: loaded four more times with both blockers, it gave both the same page
  each time, three times the short one and once the long one. The site serves two versions of its page,
  more often the short one after many visits.

Not covered:
- A page controlled by a service worker that answers the navigation itself: its request is cleaned on
  the way out, but the address bar keeps the address as it was.
- Requests that did not pass the request proxy at all: see 12.11 (P5.27).

### 12.11 Requests outside the request proxy (P5.27, 2026-11-11)

The request proxy sat in front of what a document, a worker and a service worker load once they run.
Chromium fetches some things through loaders of their own. Each kind, and what is done about it:

| Kind of request | What it is | Now |
|---|---|---|
| The script a worker or shared worker starts from | same site as the page by the web's own rules, so only a rule for a path can match | checked (new) |
| The scripts a service worker starts from and imports | an import may come from another site: how push-advertising networks get onto a site | checked (new) |
| `<link rel="prefetch">` | a page asks the browser to fetch something ahead of time | was checked already: it goes through the document's own loader |
| Pages fetched ahead of a visit (speculation rules) | a page's own request, made early | left out on purpose: a page's own request is never blocked, and its address is cleaned when the page is visited |
| Preloads announced by early hints | what a server names before its page arrives | not reachable: Chromium offers these requests neither to the browser layer nor to extensions, so uBlock Origin does not see them either (P5.28) |
| Downloads | a file the person asked for | left out on purpose |
| DevTools' own requests | | left out on purpose |

- A redirect of a worker's script is watched like any other request's (12.10).
- On "new": that these scripts were not checked before is read from the code (the proxy returned at once
  for their loaders); the check was not run against the build before. That prefetches were covered
  already follows from the check: the prefetch is stopped although the loader for pages fetched ahead is
  still left out.
- An early-hint preload of a tracker's script gives the tracker one request per page load. The script
  itself does not run: when the page asks for it, that request is blocked.

Checked (2026-11-11):
- `thoron-qa-adblock-engine adblock-worker-check`, offline, on throwaway profiles, with a page on 127.0.0.1 (a service
  worker needs a trustworthy address). A worker and a shared worker whose script has a path the lists
  block on every site (the first plain rule of that kind in the bundled lists) are not fetched and do
  not start; the site's own service worker registers, and the script it imports from an ad host is not
  fetched; a prefetch of a script on the ad host is not made; a plain worker and a module worker that
  imports another file start. With blocking off, or ads allowed on the site, all of it is fetched and
  runs.
- The earlier checks pass on the same build: redirects, syntax, cosmetic rules, the per-site switch,
  list updates; 154 patches apply. The timing measurement was not repeated: for a page without workers
  nothing changes.
- Real sites (`docs/perf/2026-11-11-native-adblock-breakage-p527.md`): 95 of the 99 could be compared;
  the two known flags are unchanged. One new flag is **open**: digicert.com showed 1,676 characters of
  text with the native blocker against 3,782 with uBlock Origin, with the same nine requests blocked,
  on both loads; every earlier run had 3,782 for both. It could not be loaded again at once: minutes
  later the site answered both blockers with an empty page (its protection against automated visits
  refused this machine). **Closed the same day:** on the next run of the 99 sites, on a build that
  still has this step, the site let the machine in again and gave both blockers 3,782 characters with
  nine requests blocked each (`docs/perf/2026-11-11-native-adblock-breakage-p529.md`). The flag was the
  site tightening its protection, not this step.

### 12.12 WebSocket connections (P5.29, 2026-11-11)

A WebSocket connection is not a request for a file, so the request proxy never sees it. Ad and tracking
scripts use that: what they may not fetch, they send through a socket to the same host. uBlock Origin
blocks such connections; the native blocker did not.

- Chromium asks the browser layer before a frame opens a WebSocket, if the browser layer wants to be
  asked. While native blocking is on, it does. The address is put to the engine as a request of the
  type `websocket`, with the frame's committed address as the document that asks and the per-site
  switch read for the page the frame is in.
- Blocked: the connection is not opened; the page sees it fail, as it sees a blocked request fail, and
  the page's count of blocked requests goes up. Not blocked: the connection is opened as the browser
  opens it when nobody steps in, or handed to an extension that asked to see WebSockets, as before.
- Not covered: a WebSocket opened by a shared worker or a service worker (Chromium has no frame to ask
  about), and WebTransport, which the lists have no type for.
- One side effect, the same as with any extension that watches requests: extra headers set in DevTools
  for testing are not added to a WebSocket's handshake while native blocking is on.

Checked (2026-11-11):
- `thoron-qa-adblock-engine adblock-worker-check` (which now also opens sockets; its server answers a real WebSocket
  handshake): with blocking on, a WebSocket to an ad host is not opened and the server never hears of
  it, while a WebSocket to the site itself opens; with blocking off, or ads allowed on the site, both
  open.
- The redirect, syntax, cosmetic, per-site switch and list update checks pass on the same build; 154
  patches apply.
- Real sites (`docs/perf/2026-11-11-native-adblock-breakage-p529.md`): 96 of the 99 could be compared;
  only the two known flags (vk.com, applovin.com). No site shows less than 94 % of the text it shows
  with uBlock Origin.

### 12.13 The settings page (P5.30, 2026-11-12)

The owner asked that people can add and edit, as they can in uBlock Origin. `chrome://adblock` is the
blocker's settings page:

- Filter lists: the eight built-in lists with their names, rule counts and a checkbox each. A list that
  is switched off is neither used nor downloaded. "Update now" looks for newer lists at once.
- Add a list: by its address. The list is downloaded the way every list is (HTTPS only, redirects
  included, no cookies, no cache, 20 MB at most) and passes the checks of an updated list before it is
  used; a web page or a list with a rule that allows every request is refused, with the reason in plain
  words. Up to 30 lists.
- My filters: the person's own rules in the syntax of the lists, up to 1 MB.
- On, off and allowed sites stay where they are: the page links to the "Ads and trackers" site setting.

Where it is kept. For the whole browser, like the lists themselves, in the store folder next to them
(`settings.json`, `my-filters.txt`, a stored copy of each added list), never in a profile. What is
chosen here stays on the PC; an added list is fetched from the address the person gave, at most every 4
days.

How it is built in. The engine is built from the lists the settings name: the built-in ones that are on,
then the added lists, then the person's rules, each under its own id. Every change builds the engine anew
on the background sequence, saves it, and puts it to use at once, without a restart. A saved engine is
only loaded for the settings it was built for (a fingerprint in the state file); after an update of the
browser the engine is built again from the shipped lists, the stored added lists and the person's rules.

Trust. As for every list, the id decides, never the content: only ids that start with `ublock-` may use
the trusted scriptlets. An added list gets the id `custom-` plus a hash of its address, worked out by the
browser every time, and the person's rules get `my-filters`; nothing in a file can give either the id of
a trusted list. A list or rules that hold a list marker line are refused. A `$csp` rule can only add to a
page's policy, never loosen it (section 12.9).

No crash at every start. Reading a list runs the parser inside the browser, and text a person supplies is
the least predictable there is. Before the lists of changed settings are read, the state file records
which settings are being read. If the browser stops while reading them, the next start finds the record,
does not read them again, uses the engine saved before, and the page says that the last change is not in
use. The next change is read normally.

The page itself. Plain HTML and one module script, kept next to the engine and compiled into it, served
by a data source with Chromium's default policy for such pages: script only from the page itself and from
the browser's own resources, and no markup made from text (the page is built with DOM calls). Its
messages are checked for shape and size before anything is done. The page exists only while the
`ThoronNativeAdblock` feature is on.

Checked with `thoron-qa-adblock-ui adblock-settings-check`, offline, in 14 steps that work the page like a person:
own rules block; a rule that allows everything is refused and the box keeps the text; an added list
blocks, shows its title, and its rule that asks for trust is not carried out; a web page and an address
that is not secure are refused; a list switched off stops blocking and blocks again when switched on, with
its updated copy; every choice survives a restart and an update of the browser; a removed list stops
blocking; after an interruption the settings are not read again and the page says so. Two engine tests
cover the trust of added lists and own rules and that the page holds no inline script.

Still to do: a link to the page from Settings (today: the flag's text and the address bar), translations,
and the element picker (12.6).

### 12.14 `$urlskip` (P5.26, 2026-11-12)

Many links do not lead to a page but to a tracker that notes the click and then sends the browser on. The
lists know these redirectors and where the real address is written inside theirs:
`||out.example/go^$doc,urlskip=?url` says that the destination is the value of the parameter `url`. With
the rule, a navigation to the redirector goes straight to the destination, and the redirector is never
contacted. The bundled lists hold 241 such lines, all in uBlock Origin's own lists.

How it is built:

- adblock-rust does not know the option, so the rules are kept in a module of the engine (`urlskip.rs`).
  An engine of their own, with the rules as filters for documents, says which rule matches a navigation;
  it is built without fusing rules, so that it can name the one that matched.
- The steps after `urlskip=` are carried out one after the other: `?name` (a parameter's value), `&2` (the
  name of the second parameter), `#` (what follows the `#`), `/re/` (the first group of a regular
  expression), `+https`, `-base64`, `-safebase64`, `-uricomponent`. `-blocked` lets a rule apply to a
  redirector the lists block. A rule whose steps or options are not understood in full is not used.
- Only rules of trusted lists count, as for the trusted scriptlets: a list a person added, or a rule of
  their own, cannot send a navigation somewhere else.
- It applies to navigations of the main frame made with GET, in the navigation interceptor (12.10), before
  the address is cleaned. A frame and a form sent with POST go to the redirector as they are. The guard
  against going in circles is the one of the address cleaning.
- What the steps find is only a suggestion. The browser follows it only when it is a valid http or https
  address without a user name, and not the address it came from. The new address is then a navigation like
  any other: it is checked, cleaned, and may be skipped again.
- With ads allowed on the redirector's site (the per-site switch), nothing is skipped.
- The rules are saved with the engine (the saved layout is now 2; an engine saved in layout 1 is refused
  and the shipped one is used).
- The regular expressions use the `regex` crate, which matches in linear time. It is now a direct
  dependency in Chromium's crate lists, so that the engine's own code may use it.

Coverage: 240 of the 241 lines. The one left out is a rule for a podcast's audio files (`$media`), which
is not a navigation.

Checked: 15 engine tests (every step, the parsing of rules with options before and after the steps, trust
by list id, saving, `-blocked`), and `thoron-qa-adblock-engine adblock-urlskip-check`, offline, with two real rules of
the lists: one that reads the destination from a parameter and one that also decodes it from base64. With
native blocking on, the destination is reached and the redirector is never asked; a form sent with POST and
a frame go to the redirector; with native blocking off nothing is skipped.

Security review. The destination is one the redirector itself would send the browser to, so the rule
opens no door the link did not already have; it is limited to http and https, never carries a user name,
is at most 8,192 characters long after at most 8 steps, and comes only from rules of trusted lists.

### 12.15 `$permissions` (P5.26, 2026-11-12)

A site can say which browser features its pages may use, with the `Permissions-Policy` header. uBlock
Origin's lists use the same header against features that were built for ad targeting, or that help to tell
one browser from another: `*$permissions=browsing-topics=(),from=~localhost|...` switches the ad topics off
on every site that is not on the PC itself. The bundled lists hold 10 such rules (ad topics, ad auctions
and interest groups, attribution reporting, private aggregation, private state tokens, idle detection, the
keyboard map, compute pressure) and one exception, all in uBlock Origin's own lists.

How it is built:

- adblock-rust does not know the option. It knows `$csp`, which works the same way: the values of all the
  rules that match a document are collected, without those an exception takes away. So the rules are
  rewritten as `$csp` rules for an engine of their own (`permissions.rs`), which is asked once per document.
- Only a value that switches a feature off (`name=()`) is taken. A rule that would give a feature to a
  page or a frame (`camera=*`, `(self)`, an origin) is left out whole, and what the engine returns is
  checked once more: the header Thoron adds can take a feature away and never give one.
- Only rules of trusted lists count, as for `$urlskip`: a list a person added, or a rule of their own,
  cannot change what a page may use.
- The throttle that adds the `$csp` policy to a document's response (12.9) adds this header too, for a
  page and for a frame. When the site sends a policy of its own for the same feature, the one of the lists
  counts.
- With ads allowed on the site (the per-site switch), nothing is added.
- The saved engine is now in layout 3: the lines that only trusted lists may bring (`$urlskip`,
  `$permissions`) are in a section of their own, apart from the `$removeparam` lines, which come from every
  list. A line of a list without trust can so never be read as one of them, also not after saving. An
  engine saved in an older layout is refused and the shipped one is used.

Coverage: all 11 lines.

Checked: 5 engine tests (the rewriting, what is left out, the policy of a page and of a frame, exceptions,
trust by list id, saving, and a `$removeparam` rule of an untrusted list that names the other options too),
and two new cases in `thoron-qa-adblock-engine adblock-syntax-check`, offline, with the real rules: a page whose own
header keeps every feature for the site, and a page on the site of the exception. With native blocking on,
every feature the rules name that this build has is off for the first page (6 of the 10; the other four,
for ad auctions, interest groups, attribution reporting and private aggregation, are not in a plain http
page of this build), and on the second only the excepted one stays. With native blocking off, and with ads
allowed on the site, all of them are allowed.

Security review. The header only narrows what a page may do, comes only from trusted lists, holds only
`name=()` entries with names of lower-case letters, digits and `-`, and is at most 2,048 characters long.

### 12.16 `$header` and the request method (P5.26, 2026-11-12)

Some ad servers change their names and addresses all the time, but their answers give them away: a
header that only their software sends (`popads-node`, `x-77-pop`), a value of a common header (`via`,
`etag`, `link`) or a redirect to a known address. uBlock Origin's lists catch them with `$header`:
`://www.*.css|$script,xhr,3p,to=com,header=popads-node` ends a script request from another site to a
`.com` host when the answer carries that header. The bundled lists hold 52 such lines.

How it is built:

- adblock-rust does not know the option, so the rules are kept in a module of the engine (`header.rs`).
  It works in two steps. When a request starts, a small engine of its own says which rules could apply
  (address, who asks, type, method). adblock-rust names only one matching rule per question, except for
  `$csp` rules, of which it names all, so each rule is given to it as a `$csp` rule whose value is the
  rule's number. What those rules ask of the answer goes with the request as a few lines of text; for
  nearly every request there are none.
- When the answer arrives, its headers are tested against those lines. A redirect is an answer too. This
  happens in the watcher that already sits on every request a page, a worker or a service worker makes
  (12.10), before the page sees any of the answer, and for frames in the throttle on the frame's
  navigation (12.9). A page's own request is never ended.
- The value is read exactly as uBlock Origin reads it: `name` (the header is there), `name:text` (the
  value holds the text, in any case; `*` and `?` are wildcards), `name:/re/` and `name:/re/i` (a regular
  expression), and `~` for the opposite. Only the first header of a name counts. A rule's options are
  found and split as uBlock Origin does it: the last `$` that an option follows, and a comma ends an
  option only when another option follows, so a value may hold commas (`header=via:/, 1\.1 google$/`).
- `to=` is checked by the module: adblock-rust reads the option and then leaves the whole rule out.
  `strict1p` and `strict3p` (the very host of the document, or not), request types and `important` are
  checked there too.
- An exception rule of the lists for the request (`@@||site.example^`) spares it, except from a rule
  marked `important`; an exception with `header=` counts only when the answer is as it says.
- A rule can only end a request, like any blocking rule, so every list may bring such rules.
- Requests of a type no rule is for (images, style sheets, fonts) are passed over at once. Measured with
  the bundled lists on 400 kinds of requests: 5.9 microseconds a request against 4.5 without the rules,
  and 30 of the 400 wait for their answer.
- The rules are saved with the engine, in the section of rules every list may bring (layout 4).

The request's real method now reaches the engine too. Before, every request was checked as a `GET`, so
the lists' 58 rules with `method=` (a tracker that only receives `POST`, probes sent with `HEAD`) were
never or wrongly applied.

Coverage: 50 of the 52 lines. Left out: one rule that tests a header the browser sends
(`requestheader=Cookie`; the cookies are added where this code does not see them), and one line that is
an address with `&header=` in it, not a rule of this kind.

Checked: 17 engine tests (the value syntax, the opposite, regular expressions and wildcards, splitting
the options, `to=`, `strict1p`, exceptions and `important`, types passed over, saving, the method), and
`thoron-qa-adblock-engine adblock-header-check`, offline, with four real rules of the lists: a header by name, a header
by value, a redirect to a known address, and a frame. Each has an answer with the header and one without:
with native blocking on, only the first is stopped; with blocking off, and with ads allowed on the site,
both load. `thoron-qa-adblock-engine adblock-syntax-check` has a case for `method=` with a real rule: a `POST` to the
tracker is stopped and a `GET` to the same address is not.

Security review. Nothing new is sent anywhere; an answer can only end its own request. The values are
read as bytes, the regular expressions use the `regex` crate (linear time, a size limit of 1 MB to
prepare), at most 16 rules go with one request, and a value is at most 1,024 characters.

### 12.17 `$uritransform` (P5.26, 2026-11-12)

A rule of uBlock Origin's own lists can make another address of a request's own, with a regular expression and
a replacement: `||shop.example/dp/*/ref=$doc,uritransform=/\/ref=[^\/?#]+//` takes the tracking part out of a
product page's address, `$uritransform=/adblock%3Dtrue/adblock%3Dfalse/` answers an anti-blocker's check. The
bundled lists hold 16 such lines.

- adblock-rust does not know the option, so the rules are kept in a module of the engine (`uritransform.rs`). A
  small engine of their own says which rules match a request (each rule as a `$csp` rule whose value is its
  number, as for `$header`, 12.16); exceptions (`@@...$uritransform`, with or without a value) in a second one.
- The value is read as uBlock Origin reads it: `/pattern/replacement/flags`, "\/", "\$" and "\," unescaped,
  an empty pattern standing for the rule's own regular expression, `$1`, `$&` and `$$` in the replacement as in
  JavaScript, the flags `i` and `g`. The pattern is tried on the whole address; of the matching rules the first
  that changes it is used.
- Only rules of trusted lists count: a rule sends a request somewhere else.
- A page or a frame goes to the new address by a redirect the browser sees (the navigation interceptor, 12.10),
  before `$urlskip` and the removal of tracking parameters, as in uBlock Origin. Any other request is sent to
  the new address without the page being told, so only to another address of the same origin.
- Coverage: 16 of the 16 lines. Checked by 9 engine tests and
  `thoron-qa-adblock-engine adblock-uritransform-check`, offline, with two real rules (a page whose address is rewritten, a
  script fetched from its rewritten address): with native blocking on only the new address is asked for; with
  blocking off, and with ads allowed on the site, only the old one.

### 12.18 `:shadow()` (P5.26, 2026-11-12)

Some widgets keep their content in a shadow tree, which the page's own selectors and a user style sheet do not
reach. `:shadow(selector)` looks inside: `[id^="outbrain_widget_"]:has(:shadow(a[rel*="sponsored"]))`.

- The engine passes the operator to the procedural runner (12.9); the runner looks in the element's shadow tree,
  open or closed. A closed one is reached through `thoronShadowRoot()`, which the browser gives only to the
  runner's isolated world (what `chrome.dom.openOrClosedShadowRoot` is to an extension): the page's world never
  sees it.
- uBlock Origin finds elements in a shadow tree but its hiding style does not reach them. Thoron's runner gives
  an element it marks inside a shadow tree the declarations of its mark in its own style while it is marked,
  and gives the old style back when the mark goes.
- Coverage: both lines of the bundled lists. Checked by two engine tests, a rule of the runner battery (an element
  in an open shadow tree is hidden) and a case of `thoron-qa-adblock-engine adblock-syntax-check` with the real rule: a widget
  whose shadow tree holds the sponsored link is marked whether the tree is open or closed, one without it is not.

### 12.19 Preloads announced by "103 Early Hints" (P5.28, 2026-11-12)

While a server works on a page, it may send "103 Early Hints" with `Link: rel=preload` headers, and Chromium
fetches those files at once, before the page arrives and outside the request proxy. They do pass Chromium's
throttles for browser requests (`CreateURLLoaderThrottles`), so a throttle of the component
(`subresource_loader_throttle.cc`) puts each to the engine like any request of the page: one the lists block is
not made, a redirect is checked again, and an answer that gives an ad server away is ended (`$header`). It looks
only at scripts, style sheets, fonts, images, tracks and media; documents, worker scripts and downloads are left
to the pieces that handle them. No change to Chromium's navigation code was needed. Checked by
`thoron-qa-adblock-engine adblock-earlyhints-check`, offline (with Chromium's switch for early hints over HTTP/1.1, as the
local server speaks it): with native blocking on the ad host is never asked and the plain host is; with
blocking off, and with ads allowed on the site, both are.

### 12.20 What was blocked on the page (P5.31, 2026-11-12)

The bubble of the shield in the address bar lists the sites the page's blocked requests were for, the most
first, with how many each (up to 8, then "and N more sites"). The counter keeps them in memory with the page, as
it keeps the count: nothing is stored or sent.

### 12.21 The shield in the toolbar and its menu (P5.31, P5.32, P5.33, 2026-11-12)

The owner asked for the blocker to work like uBlock Origin from the toolbar: "1:1 same options", a smart
menu, the count on the icon, and blocking of elements.

- The shield (`thoron_adblock_button.cc`) sits in the toolbar where an ad blocker's icon sits, while
  the blocker is on. Its badge shows what was blocked on the active tab's page ("12", "1k"), as uBlock
  Origin's does; it is greyed out on a site where ads are allowed and on pages that are not web pages. It
  follows the active tab and every blocked request (BlockedCount tells it).
- The menu (`chrome://adblock-menu.top-chrome`, a top-chrome WebUI in a bubble, like Chromium's tab
  search): the big switch for the site (the "Ads and trackers" site setting, which the blocker already
  follows; the tab reloads), the counts (this page, the sites, the total so far), the tools (Block element,
  Zapper, Logger, Settings) and the per-site switches: pop-ups and JavaScript (Chrome's own site settings),
  large media (audio or video files larger than 50 KB are ended by their answer), no hiding (no hide
  rules, no scriptlets) and remote fonts (no font is loaded). The three switches of the blocker are kept
  in `<user data>/Thoron Adblock/site-switches.json`, by host, and count for the hosts below it too; the
  total in `stats.json`, written at most every 30 seconds. Nothing leaves the computer.
- The element picker (`picker.js`, P5.32) runs in the isolated world of the procedural runner: the page
  cannot reach it. Hovering shows an element, a click picks it, and a panel offers rules for it, from the
  element itself to the elements around it and the address of an image or frame; the rule can be edited,
  previewed, and created (Enter or "Create"). The browser takes a rule only from a page it started a picker
  in during the last ten minutes, once per opening, only one line of at most 2,000 characters, and only a
  hide rule for that page's own site or a rule that blocks an address (`picker.cc`); it then adds it to "My
  filters", where it is in use at once. **The zapper** removes elements until the page is loaded again.
- The dashboard (`chrome://adblock`, P5.33) gets a top bar (Filter lists, My filters, Sites, Logger),
  the total, a **Sites** section (the sites where ads are allowed, each removable, a box to allow a site;
  the menu's switches by host, each removable) and a live **Logger**: every request blocked on the open
  tabs of the profile, the newest first, per tab, with a filter (kept in memory with each page; nothing is
  stored or sent).

Checked by `thoron-qa-adblock-ui adblock-menu-check`, offline, on a test page: the menu names the site and counts
and lists the blocked ad host; each switch has its effect while on and none while off (the font is not
asked for, the large sound fails, a generic hide rule hides nothing, the ad host is asked for); the picker,
driven by mouse and Enter, puts a rule for the site into My filters and the element is hidden after a
reload; the zapper removes one element and keeps the rest.

### 12.22 More lists, and no empty boxes (P5.34, P5.35, 2026-11-12)

- More lists. `chrome://adblock` offers the 62 lists uBlock Origin offers besides its defaults (its
  `assets.json`): cookie notices and other annoyances, more privacy, phishing, and the lists for regions and
  languages, grouped as uBlock Origin groups them, each with a checkbox. A list switched on is added like any
  list a person adds (12.13): fetched over HTTPS without cookies, checked, in use at once, and without trust
  (the few trusted scriptlets of uBlock Origin's own optional lists are left out, as for any added list).
- No empty boxes. A blocked image, frame or embedded object used to leave an empty box (a broken image,
  an error page in a frame). The blocker now ends such a request with Chromium's flag for it
  (`should_collapse_initiator`, which Chromium's own ad filter uses), so the element is collapsed and the page
  closes up, as uBlock Origin's "hide placeholders of blocked elements" does. It applies to the request
  proxy, to redirects and to frames. Checked by `thoron-qa-adblock-ui adblock-menu-check`: a blocked 300x250 ad image
  and ad frame take up no space.

### 12.23 Pop-ups (P5.36, 2026-11-12)

- `$popup` rules. adblock-rust does not read the option and leaves such rules out, so the 3,112 pop-up
  rules of the bundled lists (nearly all EasyList's) did nothing, and neither did the pop-up part of the
  8,970 `$all` rules (uBlock Origin's badware list uses `$all`, which covers pop-ups). `popup.rs` reads them:
  each becomes a `$document` rule in a small engine of its own, keeping `domain=`, `from=`, `denyallow=`,
  first or third party, `important`, `match-case` and `badfilter`. A rule with anything else (`~popup`,
  `popunder`, `redirect=`, `csp=`...) is left out, as is any rule adblock-rust would not read as written. As
  in uBlock Origin, a rule without `$popup` or `$all` never blocks a window, and `domain=` and first or third
  party are read against the page of the tab that opens it. The rules are saved with the engine (layout 6);
  an engine saved in the old layout is built again from the stored lists.
- Where. In `ChromeContentBrowserClient::CanCreateWindow`, before Chromium's own pop-up blocker: a window
  the rules block is never created (`window.open()` returns null, a link with a target opens nothing). A page
  can also open a blank window and send it to the ad afterwards; the first navigation of a window that has
  an opener and holds only its first blank document is checked too, and the window is closed. Each is
  counted on the page, so the shield and the logger show it. Nothing happens on a site where ads are allowed.
- "No pop-ups". The menu's switch was Chromium's pop-up setting, which still lets a click open a window.
  It is now the blocker's own, as in uBlock Origin: every window the site opens is stopped, also one a click
  opens. It is kept with the other switches (site-switches.json) and listed under Sites on `chrome://adblock`.
- Checked by `thoron-qa-adblock-ui adblock-popup-check`: with blocking off the ad window opens; with it on,
  `window.open()` of the ad address returns null and the ad host is never asked, a link to it opens nothing,
  a blank window sent to it is closed, a plain window opens, the menu counts the three, and with "no pop-ups"
  on neither a window nor a link to the plain host opens; with ads allowed on the site the ad window opens.
  Seven engine tests cover the rules.

### 12.24 Strict blocking: pages the lists block are not opened (P5.37, 2026-11-12)

- What was missing. A page's own address was never blocked, so the lists that exist to keep people
  away from harmful pages did little: uBlock Origin's badware list (2,542 `$doc` and 1,308 `$all` rules),
  the 7,563 `$all` addresses of the malware list (URLhaus) and the phishing list of "More lists" only
  blocked what such a page loaded, not the page.
- What happens now, as in uBlock Origin: a page is not opened when a rule for whole pages matches it
  (`$doc`, `$document`, `$all`), or a rule that names its whole host and nothing more (`||ads.example^`,
  about 90,000 in the bundled lists), never by a rule for a part of an address (`/ads/*`). A page that says
  why is shown in its place: the address, its site, and how to open it anyway (the shield's big button
  allows the site). When the blocked
  page is a redirector that names where it sends on to (`?url=https%3A...`) and that address is not
  blocked itself, the page offers it as a link, as uBlock Origin does. A redirector a `$urlskip` rule goes
  past is not stopped: the navigation goes straight on. Redirects are checked too.
- How. adblock-rust already reads a page's own request the way uBlock Origin does: a rule for whole
  pages, and a rule for a whole host (also with `$important`) match it, a rule for a part of an address or
  for other sites only (`$third-party`) does not, and an exception for the host, `$badfilter` or an
  exception for the page (`@@...$document`) keeps it open (engine test). What was missing was asking it.
  A navigation throttle on the main frame of a tab (`page_block_throttle.cc`) asks before the request is
  made, so the server is never reached; the page is Chromium's error page with Thoron's own text (plain
  HTML, no scripts, every address escaped). Nothing happens on a site where ads are allowed. No new data:
  the saved engine stays as it was.
- Checked by `thoron-qa-adblock-engine adblock-strict-check`: with blocking off every page opens; with it on, pages
  on a host rule of EasyList, a `$doc` and an `$all` host of the badware list are not opened (the server is
  never asked) and the page names the site, a plain page opens, a redirect to a blocked host ends on the
  blocked page, a blocked redirector offers where it sends on to and the link opens it; with ads allowed on
  the site its page opens. An engine test covers what blocks a page and what does not.

### 12.25 Settings, as uBlock Origin's (P5.38, 2026-11-12)

- What. `chrome://adblock` has a Settings section with the options of uBlock Origin's settings page:
  - *Appearance:* show the number of blocked requests on the shield (on by default).
  - *Privacy:* disable pre-fetching, disable hyperlink auditing, prevent WebRTC from leaking local IP
    addresses, block CSP reports.
  - *Default behavior:* disable cosmetic filtering, block media elements larger than 50 KB, block remote
    fonts, disable JavaScript, for every site.
  - *Filtering:* ignore generic cosmetic filters.
- How. The blocker's own options are kept in `<store>/options.json` (`badge`, `block-csp-reports`,
  `ignore-generic`, `default-media`, `default-cosmetic`, `default-fonts`; only known names with true or
  false are read). The pre-fetching, hyperlink-auditing and WebRTC options are the browser's own settings
  (`net.network_prediction_options`, `enable_a_ping`, `webrtc.ip_handling_policy`), which uBlock Origin
  also changes; "disable JavaScript" is the browser's default for JavaScript. They show the same in
  Chromium's settings, and the page reads back what is in force. A CSP report is a request of the kind
  "report"; with the option it is blocked like any blocked request.
- Defaults and sites. As in uBlock Origin, a default is the menu's switch for every site, and the
  menu changes it for one site: a site where the default is on can be kept out (stored as `-fonts` and so
  on, listed under Sites as "remote fonts allowed"). A switch is stored for a site only when it differs
  from what the site would have without it.
- Checked by `thoron-qa-adblock-ui adblock-options-check`: the defaults read as uBlock Origin's; with every
  setting on, the CSP report is not sent, the element of a generic rule is shown, the font is not asked
  for; the menu's switch keeps one site out of the font default and chrome://adblock lists it; "disable
  JavaScript" stops the page's script; off again, every setting reads off.

### 12.26 The menu's counts, as uBlock Origin's (P5.39, 2026-11-12)

- The menu showed what was blocked on the page and how many sites. It now shows what uBlock Origin's does:
  blocked on this page with the share of the page's requests that was (12 (20%)), and the domains
  connected out of all the page asked (8 of 11: three were only ever blocked). A domain is the name a site
  registered (`example.co.uk`), or the host for an IP address.
- Every request the blocker lets through is counted with its page as well (`BlockedCount::Allowed`), in
  memory only, like the blocked ones: at most 500 domains a page, nothing stored or sent.
- Checked by `thoron-qa-adblock-ui adblock-menu-check`: the share reads as a percentage, and the domains connected
  are at least one and fewer than all (the ad's domain is never reached).

### 12.27 Back up, restore, reset (P5.40, 2026-11-12)

- What. As in uBlock Origin's Settings: "Back up to file" saves a JSON file (`format`
  `thoron-adblock-backup`, `version` 1) with the built-in lists that are off, the lists the person added
  (their addresses), their own rules, the allowed sites (as the site settings write them), the menu's
  switches by host, and the Settings. "Restore from file" makes everything as the file has it;
  "Reset to default settings" does the same with the defaults, after the person confirms it.
- How. The page makes the file from what it already asks the browser for (nothing new is read), and
  the browser saves it like any download: nothing leaves the computer. A restore reads the file in the
  page (at most 4 MB, the format and version checked, every part type checked, only known setting names,
  added lists only with `https://`), then makes each change through the page's usual messages, so every
  check those messages do still applies (an added list is downloaded and checked like any; own rules at
  most 1 MB). Two messages are new: one allows a site by the pattern the site settings wrote (never every
  site at once), one sets a host's switches (only known names, at most 16).
- Checked by `thoron-qa-adblock-lists adblock-backup-check`: settings, own rules, an allowed site, switches and a
  list switched off are all in the saved file; after a reset each is at its default; after restoring the
  file each is as it was.

### 12.28 "Block element..." in the page's context menu (P5.41, 2026-11-12)

- What. As uBlock Origin adds it: a right-click on a page has "Block element...", which starts the
  element picker with its panel already open on what was clicked; the rule is chosen, edited and created
  as from the shield's menu (12.21).
- How. A context menu item of Chromium's own (`IDC_CONTENT_CONTEXT_THORON_BLOCK_ELEMENT`, above
  "Inspect"), shown only while native ad blocking is on and the page is a web page. The point of the click
  is turned into the page's own pixels (divided by its zoom) and given to the picker, which takes the
  element there the way a click in the picker does. The picker is the one of the menu, with the same
  limits on what it may add to My filters. The item is counted in Chromium's context-menu histogram like
  every item (a value of its own).
- Checked by `thoron-qa-adblock-lists adblock-context-check` (Windows): a browser with a window, off the screen,
  is right-clicked on an element of a test page, the item is chosen with UI Automation, Enter creates the
  rule, and after a reload the element is hidden.

### 12.29 The logger, as uBlock Origin's (P5.42, 2026-11-12)

- What. The logger on `chrome://adblock` listed the blocked requests of the open tabs. Now, while it is
  open, it also lists the requests let through, marked as such, with a choice to show all, the blocked or
  the let-through ones. Each row has a button that makes a rule, as uBlock Origin's logger does: "Block" on
  a request let through adds `||host^` to My filters; "Allow" on a blocked one adds
  `@@||host^$domain=<the tab's site>`, which lets that host through on that site only.
- How. Requests let through are kept with their page only while the logger asks: every two seconds,
  also from a tab in the background, where Chromium may slow it to about once a minute; 90 seconds after
  the last question nothing more is kept, so pages carry no extra memory once the logger is closed. A rule from a button goes into My filters the way the element picker's does: one
  line, at most 2,000 characters, and it is in use at once.
- Checked by `thoron-qa-adblock-ui adblock-logger-check`: an ad image is listed as blocked and a plain one as let
  through, the filter shows one kind, "Allow" makes the ad host asked again, and "Block" stops the plain one.

### 12.30 Third-party scripts and frames: uBlock Origin's "medium mode" (P5.43, 2026-11-12)

- What. Two more switches in the menu, "3rd-party scripts" and "3rd-party frames": on a site, no script
  and no frame is loaded from another site than the page's. Both can be on for every site (Settings,
  Default behavior), which is what uBlock Origin's "medium mode" does with its dynamic rules
  `* * 3p-script block` and `* * 3p-frame block`; a site that needs them is then let through from the
  menu, as uBlock Origin's `noop` rules do.
- How. They are switches like the others (12.25): stored by host, with defaults in `options.json`
  (`default-3p-script`, `default-3p-frame`). "Another site" means another registered name (`example.co.uk`),
  or another host where there is none. A script is checked in the request proxy, a frame where its
  document is asked for; either ends like any blocked request (a frame leaves no empty box).
- Checked by the menu check: with each switch on, the script or the frame of another site on the test
  page is never asked for; off again, it is. The options check reads the two defaults back.

### 12.31 "My rules": uBlock Origin's dynamic filtering (P5.44, 2026-11-12)

- What. A section "My rules" on `chrome://adblock` takes rules as uBlock Origin writes them:
  `source destination type action`. `source` is the page's site or `*`, `destination` a host or `*` (a
  host covers the hosts under it), `type` one of `*`, `3p`, `1p-script`, `3p-script`, `3p-frame`, `image`,
  `inline-script` (with a named destination only `*`), `action` one of `block`, `allow`, `noop`. `block`
  blocks whatever the lists say, `allow` lets through whatever they say, `noop` leaves it to them.
- Precedence, as in uBlock Origin. A named destination first (its own host before the broader ones);
  then, for any destination, the request's party and type: a third-party script `3p-script`, a frame
  `3p-frame`, then `3p`; a first-party script `1p-script`; then `image` for an image; then `*`. At each of
  these the page's own host is asked before the hosts above it and `*`. `<site> * inline-script block` adds
  the policy uBlock Origin adds, `script-src 'unsafe-eval' * blob: data:`, so no script written in the page
  runs. The rules apply to subresources and frames, never to a page's own navigation (strict blocking does).
  In uBlock Origin the menu's switches for third-party scripts and frames are rules too, so a rule that
  allows a host on a site beats them; here the switches are their own layer, and an `allow` skips them.
- How. `dynamic.rs` reads the text (at most 20,000 rules; a line that is not a rule is named on the
  page and left out); the browser keeps it in `<store>/my-rules.txt` (at most 1 MB, UTF-8 only) and asks it
  before the lists for every request the blocker sees. A backup holds the rules too. Eight engine tests
  cover reading and precedence.
- Checked by `thoron-qa-adblock-engine adblock-rules-check`: without rules the lists decide; with
  `* * 3p-script block`, `<page> <ad host> * allow` and `<page> * inline-script block`, the other site's
  script is not asked for, the ad image is (the rule beats EasyList), the page's script does not run, and a
  line that is not a rule is named; `<page> * 3p-script noop` gives the other site's script back to the
  lists; with the setting that blocks third-party scripts on every site turned on, `<page> <other host> *
  allow` still lets that script through.

### 12.32 The menu's grid of rules: uBlock Origin's dynamic filtering pane (P5.45, 2026-11-13)

- What. "Rules for this page" in the toolbar menu, as uBlock Origin's popup has it for advanced users:
  a row for every request, images, third-party requests, inline scripts, first-party scripts, third-party
  scripts and third-party frames, then a row for each domain the page asked (the page's own first), with
  the hosts under it it asked, and how many requests each got and how many were blocked. Each row has a
  cell for every site and one for this site, each with allow, noop and block. A rule set in that cell
  is shown strong; one that comes from a broader rule (a broader source or a host above) light, as
  uBlock Origin shows it. A click on the rule that is set takes it out.
- For now, until saved. As in uBlock Origin, what the grid changes is in force at once (after a
  reload) but only for now: the menu says "not saved". **Save** (uBlock Origin's padlock) keeps the cells
  of this page in "My rules": every type for `* *` and `<site> *`, and `* <host>` and `<site> <host>` for
  each host the page asked, the cells uBlock Origin copies. **Revert** (the eraser) sets them back to the
  saved ones. Rules of other sites and hosts the page did not ask stay as they are. Saving "My rules" on
  `chrome://adblock` replaces what the grid changed for now. **Reload** reloads the page.
- How. `dynamic.rs` gains `cell_state` (the cell and whether it is set there), `with_cell` (one line
  of the text set or taken out, comments and every other line kept) and `copy_cells`; the browser keeps
  the saved text and the text in force side by side. `BlockedCount` counts every host a page asked. The
  menu takes only a type it knows or a host the page asked, so a message cannot write any other rule; the
  grid is at most 200 rows. Nothing is changed before the saved rules are read at start, so Save cannot
  write over them.
- Fixed on the way. The blocker's folder in the profile is made when a setting is written: on a new
  profile nothing had made it yet, so switches, settings, the counter and My rules set before the first
  list update were not kept.
- Checked by `thoron-qa-adblock-ui adblock-grid-check`: the rows; "Block" for another site's host on this site
  stops its script after a reload but is not on disk; Save puts it on disk; "Allow" for the ad host lets
  the ad through; Revert takes that back and keeps the saved block; a block for every site shows light
  in the cell for this site; with the saved rule taken out and saved, the script is asked for again.
  Three new engine tests (116 in all).

### 12.33 The last of uBlock Origin's settings (P5.46, 2026-11-13)

- What. Four settings of uBlock Origin that `chrome://adblock` did not have yet, in the places uBlock
  Origin has them: "Auto-update filter lists" (under the lists, on), "Make use of the context menu"
  ("Block element..." on a right-click, on), "I am an advanced user" (the menu's grid of rules; on here,
  off in uBlock Origin, as the grid is what this browser offers instead of a separate advanced mode), and
  the size in "Block media elements larger than N kB" (50 unless changed, 1 to 1,048,576). A backup holds
  them; a reset takes them back.
- How. The three switches are options in `options.json`; the size is `media-kb` there, written only when
  it is not 50. With auto-update off the updater looks again every hour whether it was switched back on,
  and "Update now" still downloads every list. The updater does not decide before the saved settings are
  read. The proxy takes the size from the setting instead of a fixed 50 kB; the menu's "Large media"
  button names it.
- Not taken over. "Purge all caches": "Update now" already downloads every list in use, checks each and
  keeps the previous copy of one that fails, which is what uBlock Origin's purge and update do together.
  Color-blind colors, a theme of its own and an accent color: the pages follow the browser's theme.
- Checked by `thoron-qa-adblock-ui adblock-advanced-check` (with auto-update off no list is downloaded on its
  own and "Update now" downloads them; the grid hides and shows with its setting; an 86 kB sound is
  blocked at 50 kB and loads at 200 kB; `options.json` has both) and by `adblock-context-check` (with
  the setting off, a right-click opens the menu without "Block element...").

### 12.34 The logger's "Why?" (P5.47, 2026-11-13)

- What. As uBlock Origin's logger names the filter of each request, a "Why?" button on every row of the
  logger says which rule blocked the request or let it through, and from which list: "Blocked by
  `||ads.example^` (EasyList)", "Let through by `@@||ads.example^$domain=site.example` (My filters), which
  wins over `||ads.example^` (EasyList)", "Blocked by My rules: `* * 3p-script block`", or "Blocked by the
  switch ... in the menu for this site". Each row also shows the request's type.
- How. The engine in use does not keep the text of its rules (that would cost memory all the time). The
  first "Why?" reads the lists in use once more, as the engine was built from them (`RulesInUse`), into a
  second engine that keeps each rule's text and list (`Explainer`, adblock-rust's debug mode); it is
  dropped 5 minutes after the last question, and when the lists or own filters change (one being built
  then is built again). The rule of "My rules" that decides comes from `deciding_rule` (the same walk as
  for every request, with nothing allocated on the way); the menu's switches are asked as the blocker
  asks them. The logger records the type of each request for it.
- Bounds. Only web and WebSocket addresses are explained; a type is lower-case letters and "_" (else
  "other"); at most 200 answers are kept on the page. A request blocked by something that is not a rule of
  the lists (strict blocking, a pop-up rule) is named as such.
- Checked by `thoron-qa-adblock-ui adblock-logger-check`: "Why?" on the blocked ad image names the EasyList rule;
  after "Allow", on the ad image let through, the exception from My filters and the rule it wins over. Two
  new engine tests (118 in all).

### 12.35 My filters as uBlock Origin's: trust, import and export (P5.48, 2026-11-13)

- What. Under "My filters": uBlock Origin's "Allow custom filters requiring trust" (off), and its
  "Import and append" and "Export" buttons. With trust on, the person's own filters may use what only
  uBlock Origin's lists may use otherwise: the scriptlets that need trust (`trusted-set-cookie`,
  `trusted-click-element`...) and the options that send a request elsewhere or change what a page may use
  (`$urlskip`, `$uritransform`, `$permissions`). Import adds the lines of a text file (at most 1 MB) below
  the filters, to be saved like typed ones; Export saves them as a text file.
- How. Trust is given by a list's id, never by what a list says: own filters are built in under
  `my-filters`, or `my-filters-trusted` when the setting is on (`is_trusted`). The setting is saved with the
  list settings, so changing it builds the filters again (it is part of the fingerprint of a saved engine).
- Security. Off unless the person turns it on, with a note what it allows. A backup never turns it on:
  it is not in the backup file, and only the switch on the page changes it. A downloaded list never gets
  it (its id is always worked out from its address).
- Checked by `thoron-qa-adblock-lists adblock-trust-check`: My filters hold a plain scriptlet and one that needs
  trust; off, only the plain one works; on, both; off again, only the plain one.

### 12.36 Opening a page strict blocking stopped (P5.49, 2026-11-13)

- What. uBlock Origin's blocked page has "Proceed" and "Don't warn me again about this site". Here the
  same two choices are in the menu of the shield, which shows them while the tab holds the blocked page:
  "Open it now" (strict blocking off for that site until the browser closes) and "Always on this site"
  (the site switch `no-strict`, listed with the other switches on `chrome://adblock` and removable there,
  kept in a backup). The page reloads and opens; requests in it are still filtered as on any page.
- Why in the menu. The blocked page is a web page of the blocked site's address. A button on it would
  need a secret the page itself, or the site once opened, could read and use to open other blocked pages.
  The menu is the browser's own page, which no web page can press. The blocked page says where the
  choices are.
- How. `EngineService::StrictOff` (hosts opened for now, kept only in memory, and the switch), asked by
  `PageBlockThrottle` before it blocks. The menu acts only when the tab shows an error page for an address
  the lists block as a whole.
- Checked by `thoron-qa-adblock-engine adblock-proceed-check` with the first `$doc` and `$all` hosts of uBlock
  Origin's badware list: blocked and offered; "Open it now" opens it and saves no switch; another blocked
  site stays blocked; "Always on this site" opens it and saves `no-strict` for it.

### 12.37 Keyboard shortcuts (P5.50, 2026-11-13)

- What. uBlock Origin's commands as keyboard shortcuts, set under "Shortcuts" on `chrome://adblock` (an
  extension sets them on Chromium's shortcuts page, which a built-in blocker has no part in): the element
  picker, the zapper, the logger, the settings, blocking off or on for the site (as the menu's big button),
  hiding off or on for the site, JavaScript off or on for the site. None is set unless the person sets it,
  as in uBlock Origin. A box takes the keys pressed in it: Ctrl or Alt (and Shift) with a letter, a digit or
  F1 to F12, so typing is never taken; keys another command had move to the new one; Clear takes one out.
- How. The browser asks first, before the page and before its own shortcuts, while a page has the focus
  (`BrowserWebContentsDelegate::PreHandleKeyboardEvent` calls `HandleShortcut`); a key press that is a
  shortcut does not reach the page, any other does. The keys are written the same way in the page and in
  the browser ("Ctrl+Alt+Z") and kept in `options.json`; what the file holds is checked as when it is set.
- Checked by `thoron-qa-adblock-ui adblock-shortcuts-check`: two shortcuts set by pressing keys in their boxes;
  the zapper's starts the zapper (an element clicked is gone); JavaScript's reloads the page without its
  script and, again, with it; a key press that is no shortcut reaches the page, and so does a cleared one.

### 12.38 The pages in the browser's language (P5.51, 2026-11-13)

- What. As uBlock Origin's pages follow the browser's language, `chrome://adblock` and the menu of the
  shield do: English as written, and Spanish, French, German, Portuguese and Russian. Rules, addresses,
  host names, the names of lists, request types and what a person types stay as they are.
- How. The browser writes its language and direction into `<html lang dir>` when it serves a page
  (`LocalizedPage`, from the application locale). `i18n.js`, which both pages load first, translates every
  text the page shows from a table with a column per language: the texts there at the start, every text
  shown later (a MutationObserver), and titles, labels and placeholders; sentences with a changing part (a
  number, a name, a rule) by patterns. So the pages' own code stays in English, and a text with no
  translation stays in English rather than breaking anything. Another language is one more column; for a
  language written right to left, rules and addresses stay left to right.
- Safe to serve. Like the page's own script, `i18n.js` makes no HTML from text (it only changes text
  nodes and attributes), and the pages still run no inline script (an engine test checks both).
- Checked by `thoron-qa-adblock-lists adblock-i18n-check`: with the browser in English the pages are as written;
  in each of the five languages both pages say so and no text they show is still one of the English texts,
  beyond names, rules and addresses (the menu with its counts and grid included).

### 12.39 The address bar icon, the picker and the zapper as uBlock Origin's (P5.52, 2026-11-14)

- The address bar icon. When the blocker stops something, the address bar shows "Ads and trackers
  blocked". A click on it now opens the blocker's own menu, as a click on uBlock Origin's icon does, the
  same menu as the shield in the toolbar (a second click closes it). Each window's shield registers as the
  one that opens the menu for its tabs (`menu_opener`), so the address bar asks it without knowing it.
- The picker offers, besides the rules for the element and the elements around it, a rule for every
  address the element loads, as uBlock Origin's: its source (an image, a frame, a video or sound and their
  `<source>` children, a plugin's data, a video's poster) and its background image. "Pick again" goes back
  to picking another element without closing.
- The zapper, after taking out an element, lets the page scroll again when something had locked it (a
  cookie wall or a sign-up box sets `overflow: hidden` on the page), as uBlock Origin's zapper does.
- Checked by `thoron-qa-adblock-lists adblock-icon-check` (a real window, off the screen: the icon shows after an ad
  host was stopped; a click on it with Windows UI Automation opens the menu) and by a new step of
  `adblock-menu-check` (a page locked as a cookie wall locks it can scroll after the zapper).

### 12.40 Subscribe links and the frame picker (P5.53, 2026-11-14)

- Subscribe links. Filter list sites offer "subscribe" links: `abp:subscribe?location=<list>&title=<name>`,
  or the same at `https://subscribe.adblockplus.org/`. As in uBlock Origin, a click on one opens
  `chrome://adblock`, which asks "Add the filter list ...?" and adds it only when the person says so (through
  the same checks as any list one adds). An `abp:` link is never handed to a program of the system. Only a
  click opens the page: a page that goes to such a link on its own opens nothing. The link must name a web
  address (no user name or password), at most 2,048 characters, with a title of at most 200.
- Context menu. "Subscribe to filter list..." on such a link, and "Block element in frame..." in a frame:
  the picker opens in that frame, and its rules are for the frame's site (the browser checks the rule
  against the frame's address, as for a page). Both follow "Make use of the context menu".
- The picker in a small frame. Its hint lets clicks through to the page (only its button takes them),
  and its panel is never taller than the frame (it scrolls).
- Checked by `thoron-qa-adblock-ui adblock-subscribe-check` (a click on each kind of link opens the question;
  "Add the list" adds it; without a click nothing opens) and by `adblock-context-check` (the item on a
  subscribe link opens the question; in a frame of another site the picker makes a rule for that site).

### 12.41 The tools of the settings page (P5.54, 2026-11-14)

What uBlock Origin's dashboard and logger have, and the settings page had not yet:

- Logger. A filter by type (the types of the tab's requests), **Pause** (what is shown stays as it is
  until **Resume**; the page still asks, as the browser keeps the requests let through only while the logger
  asks), **Clear** (only what comes after is shown; nothing is deleted in the browser) and **Export** (what
  is shown, as a text file: time, blocked or let through, type and address, one request a line).
- My filters are checked. After Save, the page names the lines that are not filters this blocker can
  use, each with why, as uBlock Origin's editor marks them. The engine parses each line on its own
  (`filter_problems`, at most 50 named, comments and headers skipped); the lines are saved as typed.
- Import and export. For My rules ("Import and append" adds a file's lines below, "Export" saves the box)
  and for the allowed sites (a site, an address or a pattern as exported, one a line, at most 1,000; "Export"
  saves the patterns). Files are read and saved by the page only: at most 1 MB, nothing is sent anywhere.
- Troubleshooting info, as uBlock Origin's support page: the browser's version, the lists in use with
  their rule counts, how many filters, rules, allowed sites and switches there are (not what they say), the
  settings that differ from the defaults and when lists were last looked for. No address of a page visited
  or of a site allowed is in it. It goes to the clipboard, or to a file when the clipboard is not offered.
- Color-blind friendly, as uBlock Origin's: the menu's grid of rules in blue and orange instead of green
  and red (also in the dark theme). Off by default; a backup keeps it.
- Checked by `thoron-qa-adblock-ui adblock-tools-check`: each tool on a test page, with the saved files read back,
  and the troubleshooting info checked for addresses it must not hold.

### 12.42 The list viewer (P5.55, 2026-11-14)

- What. As uBlock Origin shows a list when its name is clicked: "View" next to each list in use (also
  the lists added under "More lists") opens its rules, read only, exactly as the engine uses them: the
  update when there is one, else the shipped copy; for a list one added, its stored copy. Above them, what
  the list says about itself near its top (version, last change, "Expires", homepage, license), as it says
  it. "Show only lines with" narrows the lines to those with some words, and says how many of all. Up
  to 200,000 lines are shown at once (all of every shipped list); for a longer list the page says so.
- How. `ListInUse` (list_store.cc) picks the copy the same way the engine and the logger's "Why?" do
  (one helper, `CopyInUse`), on the background sequence. The page asks with a list id only (lowercase
  letters, digits and `-`, at most 64): no path or address comes from the page. A list switched off, or
  an id of no list, gives nothing; only valid UTF-8 text reaches the page, which shows it as text.
- Checked by `thoron-qa-adblock-ui adblock-viewer-check`: EasyList's rules and its own "Expires" line, the
  find box, a list added from a local server shown exactly, no "View" for a list switched off, and
  nothing for an unknown id or a path.

### 12.43 Each list on its own schedule (P5.56, 2026-11-14)

- What. As uBlock Origin does it, each list is looked for when its own time has come: its
  "! Expires: <n> days" (or "hours") line near its top says how often, read as uBlock Origin reads it,
  from 12 hours to 14 days; 4 days without one. EasyList, which says 6 days, is looked for every 6 days; a
  list of quick fixes that says 1 day, daily. The settings page shows each list's "Next check".
- How. After an update the state file holds, per list, when it is looked for next (`next`): as the
  list says after a download (also when the download was refused, so a bad update is not fetched again
  within the hour); 6 hours after a failed download (when other lists came); as before for a list that was
  not due. The hourly check downloads only the lists that are due (`DueLists`); "Update now" all of them.
  A list with no time on record (a state of an older version, or none yet) is due as before, 4 days after
  the last check; a time more than 14 days ahead (a clock that went back) counts as due.
- Safety kept. Before any list is read, the lists being looked for are put on record as not due for
  4 days: a list that stopped the browser while it was read is not fetched again at every start. Every
  check an update must pass (size, shrinking, allow-all, probes) is unchanged.
- Checked by `thoron-adblock-update-check`: after the "good" update each list's next time is what
  its Expires line says; with only EasyList's time passed, only EasyList is downloaded (new "due-one"
  step); every earlier scenario still passes. The reading of the Expires line has engine tests.

### 12.44 The logger's filter and party (P5.57, 2026-11-14)

- Filter expressions, as uBlock Origin's logger takes them: words that must all be in a request's
  address (or its type), `-word` for one that must not be, `/.../` for a regular expression (one that is
  not valid is taken as text). Each word is tested on the address and on the type apart, so a regular
  expression may anchor at the end of the address. Matching is done in the page, on what is shown.
- First or third party. The browser marks each request to another site than the tab's ("3p"), by
  registrable domain as uBlock Origin does; the logger shows the mark, filters by it and exports it.
- Checked by `thoron-qa-adblock-ui adblock-logger-check` (new steps "party" and "words", with an image of the
  page's own site on the test page) and `adblock-tools-check` (the export's party column).

### 12.45 uBlock Origin's switch lines in My rules (P5.58, 2026-11-14)

- What. My rules as uBlock Origin exports them hold switch lines too: `no-popups`, `no-large-media`,
  `no-cosmetic-filtering`, `no-remote-fonts`, `no-scripting`, `no-strict-blocking` and `no-csp-reports`, each
  as `<switch>: <host> true|false`. Saved here, each is applied where this browser keeps it: a host's line
  to the switches of that site (`false` takes back a switch that is on for every site), a `*` line to the
  setting for every site. uBlock Origin's lines for `behind-the-scene` (requests of no page) are taken and
  change nothing. A line with no meaning here (`no-popups: * true`, a host's `no-csp-reports`) is named
  and not used. The lines leave the box: the page shows the switches under the sites and the settings.
- Export of My rules writes the rules and every switch now set, as uBlock Origin writes them, so the
  file works in uBlock Origin too.
- JavaScript of a site. The menu's JavaScript switch and `no-scripting: <host> true` are the same
  site setting, now for the host and the hosts under it, whatever the scheme, as uBlock Origin's switch
  (before, only the one address). Off takes back both forms. `thoron_adblock_site_javascript.cc`.
- Checked by `thoron-qa-adblock-ui adblock-switchlines-check`: uBlock Origin's text applied, the sites'
  switches and settings, the lines without meaning named, scripts stopped on the host and a host under
  it, the export, and the menu's switch letting the scripts run again.

### 12.46 The theme of the pages (P5.59, 2026-11-14)

- As uBlock Origin's "Theme": the settings page and the menu as the system has it, light or dark. The
  choice is kept with the options (`theme` in options.json: none, `light` or `dark`). Both pages are served
  with it in `<html data-theme>`, so they open in its colours; the menu follows a change the next time it
  opens. The colours: the system's (`prefers-color-scheme`) unless `data-theme` says otherwise.
- Checked by `thoron-qa-adblock-ui adblock-theme-check`: as the system with a light and a dark system (emulated),
  "Light" with a dark system, "Dark" with a light one, for both pages, and the choice after a restart.

### 12.47 Address rules in My rules (P5.60, 2026-11-14)

- uBlock Origin's dynamic URL filtering: `source address type action`, where `address` is an http, https,
  ws or wss address a request's starts with, `type` `*` or a request type (the blocker's names and uBlock
  Origin's: `sub_frame`, `xhr`...) and `action` block, allow or noop. They come before the rules of hosts:
  the longest address decides, then the most specific source (a host covers the hosts under it), then a
  named type; `noop` leaves the request to the lists. At most 5,000; the last line for the same source,
  address and type wins. The logger's "Why?" names the address rule that decided.
- Checked by `thoron-qa-adblock-engine adblock-urlrules-check` (block, allow over a host's block, noop, "Why?",
  lines that are no rule) and by engine tests (precedence, types, the host in lower case).

### 12.48 Hide rules in the logger (P5.61, 2026-11-14)

- As uBlock Origin's logger: while it is open, the hide rules that hide something on a page loaded since are
  listed as "hidden" rows (type `cosmetic`), with the rule (`##selector`). The browser tells each document
  the logger is open; the document looks, after it loaded and at the follow-ups it already makes for late
  content, which selectors of its hide rules (the site's and the generic ones it was sent) match an element,
  and reports each once (`DocumentHost.ReportHidden`). The rows are text in the logger only: nothing is
  counted or changed by them; a report is bounded (200 selectors of at most 1,000 characters) and taken only
  while the logger is open.
- Checked by `thoron-qa-adblock-ui adblock-tools-check` (new step: a site's and a generic hide rule that hid an
  element are listed, one that hid nothing is not).

### 12.49 Temporarily allow large media (P5.62, 2026-11-14)

- As uBlock Origin: with "no large media" on for a site, a video or audio stopped for its size gets a bar
  just after it ("Large media was blocked. Click to load it."). A click lets large media through on that
  site until the browser closes, and loads it again. The bar is in a closed shadow tree, made by `media.js`
  in the isolated world, which the browser sends only to documents whose site blocks large media. Its call
  (`thoronAllowMedia`) exists only in that world; the renderer and the browser each take it only with the
  person's click (transient user activation), and the browser only where large media is blocked.
- Checked by `thoron-qa-adblock-engine adblock-largemedia-check`: the bar after a stopped video, nothing from the
  page's own world or its own click, a person's click letting the video through, another site still
  stopped.

### 12.50 Temporary rules on the settings page (P5.63, 2026-11-14)

- As uBlock Origin's My rules with their temporary pane: what the menu's grid changed and did not save shows
  under "Changed in the menu for now" (`+` a rule in force, not saved; `-` a saved rule taken out for now),
  with "Save them" (the rules in force become My rules) and "Revert them" (My rules as saved are in force
  again). The section shows only when there is a change.
- Checked by `thoron-qa-adblock-ui adblock-grid-check` (new step: a block made in the grid shows on the settings
  page, "Save them" saves it and the section goes).

### 12.51 Temporarily allow large media elements, in the context menu (P5.64, 2026-11-14)

- uBlock Origin's item of that name, in the page's context menu where the page's site has large media
  stopped (and "Make use of the context menu" is on): large media is let through on the site until the
  browser closes, and every frame of the page loads the media its bar was put after again (media.js,
  `thoronReloadMedia`, run in the isolated world by the browser's message). The browser's own menu is the
  person's choice, so no click on the page is needed.
- Checked by `thoron-qa-adblock-lists adblock-context-check` (new step: the item is in the menu, the bar goes and the
  video is let through).

### 12.52 Scriptlets and procedural rules in the logger (P5.65, 2026-11-14)

- As uBlock Origin's logger: while it is open, a page loaded since lists the scriptlets it got, as
  "injected" rows written as uBlock Origin writes them (`##+js(set-constant, a, 1)`), and the procedural
  rules that acted on it (`##p:has-text(Ad)`, `:remove()`, `:style()`...), as "hidden" rows.
- Scriptlets. adblock-rust hands over a page's scriptlets as one script, each call in its own `try`
  (`setConstant("a", "1")`). When the scriptlet resources load, the engine notes the function each one
  defines and its uBlock Origin name; the calls of a page's script are read back into rules
  (`cosmetics::scriptlet_labels`, at most 200). The browser logs them on the page once its navigation
  commits.
- Procedural rules. Each rule the runner gets carries its text (`"r"`); the runner names a rule to
  the browser the first time it finds an element, through `thoronReportHit`, which its isolated world has
  only while the logger is open. The runner's own random marks are not reported as hide rules.
- Checked by `thoron-qa-adblock-ui adblock-tools-check` (the scriptlet listed, and it ran; the procedural rule
  listed) and engine tests.

### 12.53 HTML filtering, response headers and `$replace`, in every page (P5.66, 2026-11-14)

uBlock Origin can change an answer before the page reads it only in Firefox, whose extensions may read a
response's body. Thoron is the browser, so it does it for every page:

- HTML filtering (`site##^script:has-text(adblock)`): the elements a rule names are taken out of a
  page's or a frame's HTML before it is parsed, so such a script never runs. A rule names one element by
  its tag (one whose content is text, as `script` or `style`, or that has none, as `meta`), its attributes
  (`[src*="ads"]`, `[http-equiv="refresh"]`), its id and classes, `:has-text(text)` or
  `:has-text(/pattern/flags)` and `:not()` of those: 357 of the bundled lists' 386 rules. A rule that
  needs the page's structure goes to the page runner (12.55): the other 29. `#@#^` takes a rule back on
  the sites it names. Not where the menu's "no hiding" switch is on, nor where ads are allowed. From any
  list.
- `##^responseheader(name)`: the header is taken out of a document's answer; only the headers uBlock
  Origin allows (`location`, `refresh`, `report-to`, `set-cookie`), from trusted lists only.
- `$replace=/pattern/text/flags`: the text is replaced in an answer where the rule's address and
  options apply (pages, frames and other requests whose answer is text), from trusted lists only;
  `@@...$replace` takes it back.
- How. The rules are read in `html.rs` and saved with the engine. A page's or a frame's answer is
  taken over by its navigation throttle (`URLLoaderThrottle::Delegate::InterceptResponse`), another
  request's by its response watcher; a transformer reads the whole body (up to 16 MB; a larger one
  passes unchanged), applies the rules and writes the result, and the end of the answer follows the
  rewritten text. The logger lists the rules that changed an answer.
- Checked by `thoron-qa-adblock-engine adblock-htmlfilter-check` (a script taken out, a meta refresh and a Refresh
  header gone, a text replaced in a page and its script, the logger rows, another site untouched, an
  exception) and engine tests.

### 12.54 Cloud storage (P5.67, 2026-11-14)

- As uBlock Origin's "Send to cloud storage" and "Restore from cloud storage": the same backup as the file
  (lists, own rules, allowed sites, switches, settings), at most 100 kB, kept in a synced preference of the
  profile (`thoron_adblock.cloud_backup`, in the browser's list of syncable preferences). The browser's own
  sync carries it to the person's other computers when it is on for settings; without sync it stays on
  this computer. It is written only when the person chooses "Send to cloud storage".
- Checked by `thoron-qa-adblock-lists adblock-backup-check` (new step: send, reset, restore from cloud storage).

### 12.55 HTML filters on the page's structure (P5.68, 2026-11-14)

- The HTML filters that need the whole page to decide (`html > head > link[rel="canonical"]:not(...):upward(1)
  > script`, `body:not(:has(#player)) > script`, any element with content) are compiled as the page runner's
  rules (procedural.rs) and sent with the document, flagged to be taken out early. The runner watches the
  document from its start and takes out what they find as soon as the parser adds it: the parser lets
  pending observers run before it runs a script it added, and a script taken out by then never runs. With
  12.53, every HTML filter of the bundled lists is applied (357 on the text, 29 by the runner).
- Checked by `thoron-qa-adblock-engine adblock-htmlfilter-check` (new step: two such rules keep their scripts from
  running where their conditions hold, and let them run where they do not) and engine tests.

### 12.56 The last of uBlock Origin's settings (P5.69, 2026-11-14)

- Accent color, as uBlock Origin's "Custom accent color": a colour (`#rrggbb`, nothing else is taken) for
  the settings page and the menu, kept with the options; "As it was" takes it back.
- Disable tooltips, as uBlock Origin's: no tooltip on either page while it is on.
- Storage used, as uBlock Origin shows it: what the blocker's store takes on disk (lists, engine,
  settings), measured on the background sequence.
- The logger's "Reload": reloads the tab the logger shows, as uBlock Origin's logger.
- "Update now" downloads every list again, with no saved copy reused: uBlock Origin's "Purge all caches"
  and "Update now" in one; the page says so.
- Checked by `thoron-qa-adblock-ui adblock-tools-check` (new step "look") and `adblock-backup-check` (the
  accent colour is taken back by a reset).

### 12.57 Off and on at any time, for every site (P5.70, 2026-11-15)

- The blocker's own switch, as switching uBlock Origin off and on: once "Built-in ad blocking" is on,
  blocking is switched off and on for every site while the browser runs, with no relaunch. Off, nothing is
  blocked, hidden, changed or counted in any profile: every decision of the lists answers "nothing"
  (`EngineService::Active`), the loader factory passes requests through untouched, and the menu's site
  switches, "My rules" and large media are not applied. The lists are still kept current.
- For good or for a while: off for good is kept (the option `blocking`); off for 5 minutes, an hour or
  until the browser closes is kept in memory only and ends by itself (a timer, and the time itself is
  checked too, for a computer that slept). On also sets the browser's own "Ads and trackers" back to its
  default where it let every site show ads, so on means on.
- Where: the menu (a switch in its header asks for how long; while off, its big button turns blocking
  on again; the tab is loaded again), `chrome://adblock` ("Block ads and trackers on every site" and the
  "for a while" choices, with when it comes back), the shortcut "Blocking off or on for every site", and
  the shield, which is grey and says "off for every site". A backup does not carry the switch.
- The lists, smarter: a check that could download no list (no network) is made again 20 seconds after
  the network is back instead of an hour later, and one is made a minute after the computer wakes up, so
  a list that fell due while it slept is not late.
- Checked by `thoron-qa-adblock-ui adblock-power-check` (on, off, back, menu, shortcut, while, kept), and the
  updates by `thoron-qa-adblock-lists adblock-live-update-check`: online, unlike the other checks, it has a
  throwaway profile ask for "Update now" from the lists' real servers (the requests the browser makes by
  itself every few days) and wants every list in use downloaded, checked and taken in.

### 12.58 On by default, and the hand-over from uBlock Origin (P5.17, P5.24, 2026-11-15)

- The last proofs that section 9 and 8 asked for before the default changes:
  - Load times on the real network (`docs/perf/2026-11-15-native-adblock-realnet.md`): 186 pages (the
    99 home pages and 87 pages beyond them), uBlock Origin alone and the native engine alone taking turns
    page by page, two rounds: the native engine is about 5 % faster per page (median ratio 0.950 with empty
    caches, 0.947 with warm ones) and faster on 61 % of the pages, as offline (6.1 %).
  - Pages beyond the home page (`docs/perf/2026-11-15-native-adblock-breakage-inner.md`): 2 of 87
    flagged, neither broken (the same or more text, no script error; the extra blocks are a security-policy
    report beacon and an ad-blocker detection script).
  - Coverage-guided fuzzing with Chromium's libFuzzer setup and AddressSanitizer
    (`thoron_adblock_engine_fuzzer`, `engine_fuzzer.cc`): the input is list text and a request; the engine
    is built from it, saved and read back, and asked about the request every way the browser asks, and the
    list is read as the settings page and the updater read it. Chromium's setup instruments C and C++ only,
    so the engine's own Rust code gets cargo-fuzz's coverage flags in a fuzzing build
    (`engine_fuzz_coverage`); the adblock-rust crate it builds on is fuzzed upstream. In its first minutes
    it found a bug, fixed at once: a rule's site written as `.*` alone (a name under any ending, with no
    name) made the search for the page's site look past the end of the host's name and panic, which ends
    the browser on every page such a rule is checked for (`html.rs`; `uritransform.rs` searched the same
    way but its rules never get there). `.*` alone now names no site, and the search stops at the end;
    an engine test keeps it so. Then, on the fixed engine: 750,486 inputs in 60 minutes (3 workers), 5,558 covered edges of the engine's own code, no crash, no panic, no sanitizer report. On Windows, AddressSanitizer's checks
    of global variables are off for the run: they report libFuzzer's own printf of an empty string, a
    false alarm in the C runtime.
- On by default: `ThoronNativeAdblock` is enabled by default. "Disabled" on `chrome://flags` takes the
  blocker out entirely; its own switch (12.57) turns blocking off and on while the browser runs.
- The hand-over (section 11, decision 5): a new profile gets no built-in uBlock Origin while the
  built-in blocker is on (`preinstalled_extensions.cc`); a profile that has it keeps it, with its settings.
  When both are on, the menu says so, with "Open extensions" (the extensions page at uBlock Origin) and
  "Keep both" (not shown again).
- The QA tools that compare with uBlock Origin alone or with no blocker now turn the native engine off
  themselves (`adblock-breakage`, `adblock-proof`, `adblock-cosmetic-check`,
  `adblock-syntax-check`).
- Checked by `thoron-qa-adblock-engine adblock-handover-check` (default, off, kept, both) with the browser started as
  a person starts it.

### 12.60 Rules nested too deeply (P5.17, 2026-11-15)

- Found by the fuzzer in a longer run (three hours planned): a hide rule with about a thousand `:has(` or
  `:not(` inside each other ran the parsers out of stack (adblock-rust's selector parser reads every rule of a
  list, when the engine is built and when a list is checked), which ends the browser. Any list, or My
  filters, could hold such a line.
- Fixed: a line nested deeper than 32 levels of parentheses, brackets and braces is left out before any
  parser sees it (`engine_core::without_deep_lines`, `MAX_NESTING`), as a line that is not understood is;
  uBlock Origin's own rules nest a few levels. The check of My filters names it "nested too deeply", and the
  page runner's parser refuses such a selector as well. An engine test keeps it so, and inputs nested 1,500,
  5,000 and 9,000 levels deep (each place a rule can nest, and pages nested as deep) run clean.
- Fuzzing on the fixed engine: 702,946 more inputs in two hours (3 workers), 6,105 covered edges,
  no crash, no panic, no sanitizer report.

### 12.59 The shield in the address bar, and the filter lists in the menu (P5.71, 2026-11-15)

- The address bar's shield: the icon Chromium shows there for blocked ads ("Ads and trackers blocked",
  only once something was blocked) is now the blocker's own shield, on every web page: Thoron's teal while
  it blocks, grey where it is off (for the site or for every site), and the count of what it blocked on the
  page as a badge (`ThoronAdblockShield`, drawn for `ContentSettingImageView`); it says the same as a
  tooltip. It is drawn again while a page blocks (at most every 150 ms) and when the switch or an option
  changes. A click opens the menu from the shield itself, and a click again closes it.
- Opening and closing: the menu opened from the address bar was anchored to the toolbar's shield; it
  now opens from the shield that was clicked. A press that closes the menu (it closes when anything else is
  pressed) no longer opens it again a moment later. The menu's page is kept between openings, and brought
  up to date the moment it shows.
- The menu that did not open (reported by the owner): Chromium keeps a menu's page for 30 seconds
  after the menu closes, and a menu's bubble waits until its page says it is ready to show. A kept page
  said so only when it first loaded, so a menu opened again within those 30 seconds stayed hidden, and
  every click after it only closed and opened that hidden bubble. Now a menu with a kept page is shown at
  once (`ThoronAdblockButton::ShowMenu`). Loading the page again instead does not work: with each
  navigation Chromium makes a new controller for the page, and the bubble does not know the new one. The
  icon check had missed it because the page reports itself visible as soon as the bubble is made, before
  its window shows; it now looks for the menu's own window, and fails when a click leaves a closed menu
  closed.
- The toolbar's shield stays, with the same look: "Show the shield in the toolbar too (it is always in
  the address bar)" on `chrome://adblock` takes it away; the menu then opens from the address bar.
- The filter lists in the menu, as on `chrome://adblock`: each list with its rule count, a switch for
  each built-in list, a way to remove a list that was added, "Update now", and a list added by its address;
  every change is in use at once, and the section says what it did and when the lists were last looked for.
- Checked by `thoron-qa-adblock-lists adblock-icon-check` (the shield before anything is blocked, its count, the
  menu from it, six clicks in a row with the mouse messages a click sends) and the new
  `adblock-menulists-check` (shown, off, update, add); online, `adblock-live-update-check` does the
  same in the menu with the real servers (switch, add: a list of the catalog by its address, and removed).

### 12.61 Google Docs, the start, the name, where the shield is, a faster menu (P5.72, 2026-11-15)

- Google Docs kept disconnecting and reconnecting (reported by the owner). EasyPrivacy blocks Docs'
  `/logImpressions` calls, and uBlock Origin's own list answers them inside the page instead
  (`docs.google.com##+js(no-xhr-if, method:POST url:/logImpressions)`): the page gets an empty success and
  never learns they were blocked. A page that meets the network's refusal takes it for being offline and
  shows "Trying to connect", and in the end "You have been signed out. You must sign in again to save
  changes to this file", although the account is still signed in (the sign-in traffic itself, cookie
  rotation, account lists and OAuth frames included, is blocked by no list: checked against the bundled
  lists). Thoron adblock gave Docs that scriptlet, and it worked on a page that loaded
  normally (checked on a public document: the call was answered in the page and never sent), but a page
  that starts without its scriptlets met the refusal: the tabs the browser opens again at start (the engine
  started loading only when the first page arrived, after that page had asked for its scriptlets), and
  pages opened while blocking was off for a while and switched on again later.
- Fixed, at the network: a blocked XMLHttpRequest or fetch request that one of the requesting page's own
  `prevent-xhr` or `prevent-fetch` calls (`no-xhr-if`, `no-fetch-if`, the trusted ones) matches gets the very
  answer the scriptlet would give, as a stand-in: an empty success, or `{}` and `[]` where the call says so
  (`fakes.rs`). The calls' arguments are read as uBlock Origin reads them (`parsePropertiesToMatchFn`,
  `initPattern`: text, `/regex/flags`, `!`), tested against the address in both forms a page may have used
  (whole, or without its site) and the method; a call whose test or answer cannot be reproduced (a fetch
  test of the body or headers, an opaque answer, a literal body) leaves the request refused, as before. Each
  site's calls are worked out once (at most 256 sites kept, reset with new scriptlets); a page with its
  scriptlets never sends such a request, so nothing changes for it.
- Fixed, at the start: the engine starts loading when the first page starts (`PageBlockThrottle`, which
  tells it first where its lists are kept), and a page that starts while it loads waits for it, four
  seconds at most, as uBlock Origin's "Suspend network activity until all filter lists are loaded" (on by
  default there). The engine loads in a few milliseconds from its saved form, so the wait is short. Such a
  page now gets its hiding rules and scriptlets, and strict blocking applies to it. The wait is not a
  setting: whether it is wanted would only be known once the saved settings are read, which is when the
  engine is ready anyway.
- The name: the built-in blocker is called Thoron adblock in the browser (the menu, `chrome://adblock`,
  the shields' tooltips, the flag, the page strict blocking shows, the task manager) and in the docs.
  uBlock Origin stays the name of the extension it is compared with and credited to.
- Where the shield is: `chrome://adblock` sets it: in the address bar and in the toolbar (the default
  until 12.79 made it the toolbar only), in the address bar only, or in the toolbar only, next to the
  address bar where extensions' icons sit (`address-shield`, `toolbar-shield`). Never neither: with both
  off, the address bar's is shown. The menu opens from whichever shield was clicked.
- A faster menu: the menu's page is loaded ahead of the click, when the address bar's shield is drawn
  and when the pointer comes over the toolbar's (`ThoronMenuBubbleManager`, the bubble manager Chromium
  uses with a `WarmUp`). Shown with such a page, or with one kept since the menu closed, the page is told
  so: it brings itself up to date for the tab in front, then asks to be shown, a moment later (shown as it
  is after 250 ms if it does not). The bubble's page is told where it is (`?bubble=warm` or `open`) and when
  the menu closes: loaded ahead, or kept after the menu closed, it asks the browser nothing until it is shown
  again; open, and as a tab, it is brought up to date every second as before.
- Checked by `thoron-qa-adblock-engine adblock-fakes-check` (page, worker, plain), by the icon check's new steps (where
  the shield is; how long each opening of the menu took, more than a second fails) and an engine test.

### 12.62 The shield's size and position, flags, finding a list or a setting (P5.73, 2026-11-15)

- The shield was off its place (reported by the owner: "not the right size like all the other icons").
  Measured on a picture of the window: the shields were drawn 2 px right of and below the icons next to them.
  The count's badge is drawn by the image extensions use (`IconWithBadgeImageSource`), which places an icon as
  if it were an extension's (16 px); the shield is as large as the icons next to it (20 px). Now the shield is
  drawn on its own, in the middle of its place, and the badge is laid over it (`DrawShield`). Measured again:
  14 x 16 px, as the bookmark star beside it, on their line.
- Where it sits: `chrome://adblock` sets, besides the place (P5.72), the position: in the toolbar right
  after the address bar, after the extensions (the default) or next to the menu (`toolbar-position`; the
  toolbar's buttons are reordered, `ThoronAdblockButton::ApplyPosition`), and in the address bar with the
  other icons (the default), before them or at the far end (`address-position`; `LocationBarView::Layout`
  lays the shield out first or last of the right-hand icons). A preview of the toolbar on the page shows the
  choice. Both are named choices kept with the options (`EngineService::Choice`), in backups, and in use at once.
- Flags for the regional lists: uBlock Origin's catalog names the countries by flag emoji, which Windows has
  no pictures for, so they showed as letters. The page draws the 59 flags itself, simplified to the size of a
  line of text (shapes on a 30 x 20 field, built with DOM calls; Thoron's own drawings), names the countries
  in the page's language (`Intl.DisplayNames`) and sorts the lists by them.
- Smarter: "Suggested for your languages" lists the regional lists for the countries of the browser's
  languages (`Intl.Locale(...).maximize()`; nothing is added by itself, nothing leaves the browser). "Find a
  list, a country or a language" and "Find a setting" keep only what holds the words typed, under their
  headings, in the page's language.
- Checked by `thoron-qa-adblock-ui adblock-catalog-check` (flags, suggest, find, setting, preview; the browser in
  German) and the icon check's new steps (size: each shield on the line of its neighbours within 1 px and as
  tall within 2 px, measured on a picture; position: each of the six positions by the order of the buttons).

### 12.63 Thoron adblock's own shield, and Windows Security in front (P5.74, 2026-11-15)

- The icon (the owner: "make a super professional and smart icon"). Chromium's generic shield is replaced by
  Thoron adblock's own, drawn for the place it is in (`ShieldSource`, a 20 x 20 grid as large as the icons next
  to it): Thoron's T in a shield filled with Thoron's teal (`#0D9488`, where white reads well) while it blocks;
  an outline in the toolbar's own colour where it does not: with the T where there is nothing to block (not a web
  page), with a slash where the site is allowed, and with two bars while blocking is off for every site. The
  count's badge is laid over it as before. The menu's header and the settings page's preview draw the same shield.
- **Windows Security behind the browser (reported by the owner, for passwords, passkeys and a password manager's
  check).** Windows asks "is it you?" (Windows Hello, the PIN) in a window of its own process, and may open it
  behind the browser. Thoron watches, from the first browser window on, for that window (Windows' class
  "Credential Dialog Xaml Host") to be shown (`SetWinEventHook`, out of context: Windows tells the browser's UI
  thread; nothing is loaded into another process) and, when the browser is in front or one of its windows covers
  the prompt, brings the prompt above every window and gives it the keyboard (allowed while the browser is in
  front), once more 350 ms later in case it falls behind while it lays itself out. The calls are posted to the
  prompt's own thread (`SWP_ASYNCWINDOWPOS`), so the browser never waits on it. Other windows are never moved.
  One watch covers every case: the browser's own requests and a password manager's (whose desktop program asks
  Windows).
- Checked by `thoron-qa-adblock-lists windows-security-check`, which opens a stand-in window of that class behind an
  off-screen test browser and an ordinary window the same way: the first is brought in front, the second stays.
  No real prompt is opened. The icon check measures the new shield on a picture of the window.

### 12.64 Thoron's mail notifier, Gmail first (P5.75, 2026-11-16)

- Why (the owner): "add our own X-notifier, super smart, that we can add all our emails"; the X-notifier
  extension the owner runs signs in to the accounts itself, with stored passwords, in the same browser, and is
  the strongest suspect for the Google sign-outs the owner sees. Thoron's own needs no password at all.
- How it reads mail: Gmail's feed of unread mail (`mail.google.com/mail/u/N/feed/atom`, Atom 0.3) of each
  Google account the profile is signed in to, with the profile's own sign-in, as Gmail's page is sent it
  (`thoron_mail::MailService`, a browser-process loader with the profile's cookies for mail.google.com). Accounts
  are found by asking u/0, u/1, ... until one is not there (401, a page to sign in, or the first account again),
  ten at most. The feed is parsed in the data decoder's sandboxed process (`ParseXmlIsolated`), never in the
  browser; texts are cut at 400 characters; a message's link is kept only if it leads to mail.google.com (made
  https). It looks 15 s after the browser starts, then every 2 minutes (1, 2, 5, 10, 15 or 30), and when its menu
  opens; a failed look keeps what the last one found.
- New mail: a message not seen at the last look (Gmail's id) is new; the first look only learns what is
  there. Up to three new messages make a notice each (sender, subject, the account), more make one notice that
  counts them (`ThoronMailCenter::OnNewMail`, the browser's own notifications). A click opens the message in the
  Gmail tab of that account when one is open, else in a new tab.
- The toolbar: an envelope next to the shield (`ThoronMailButton`): teal with the count as a badge while there
  is unread mail; not in an off-the-record window. Its menu (`chrome://mail-notifier.top-chrome`) lists each
  account with its count and newest five messages, "Open inbox", "Check now", "Add an account" (Google's own
  page), "Tell me of new mail" and "Look every"; in es/fr/de/pt/ru as well, times in the browser's language.
- Settings: `thoron_mail.notify` and `thoron_mail.interval_minutes`, the profile's. The flag
  `thoron-mail-notifier` turns it off.
- Checked by `thoron-qa-mail mail-check`: a local server stands in for Gmail (a switch only a local server is
  accepted for) with made-up accounts: two accounts found, a new message, a link off Gmail dropped, no sign-in,
  and a feed that is not XML. Outlook/Hotmail, Yahoo and Proton Mail come next.

### 12.65 Thoron M-Notifier: where it is, new mail since you looked, its settings (P5.76, 2026-11-16)

- Why (the owner): call it "Thoron M-Notifier"; the same settings as X-notifier; next to the address bar or
  in it, with a position, as Thoron adblock's shield; opening an account's mailbox resets its new-mail counter;
  spam is not counted; smooth, with no memory leak. The owner also asked to add a Gmail address with its
  password: Thoron does not take or keep Google passwords (Google signs a person in only on its own page, and a
  password kept by the browser is one more thing to steal). **Add an account** opens Google's own sign-in, and
  the account is found from then on.
- New mail since you looked: each account remembers when its inbox was last opened from the M-Notifier (its
  address, **Open inbox**, or a notice; `thoron_mail.looked`, by address, at most 50). A message is new when it
  came after that; an account seen for the first time starts from that moment, so what was there before is not
  new, and mail that comes while Thoron is closed is new at the next start. Opening the inbox counts from then:
  the account shows 0 new and still its unread count. The icon counts the new mail (or all unread mail, a
  setting); new messages have a red dot in the menu.
- Spam: the count is Gmail's feed of the inbox, so spam, trash and archived mail are never counted.
- Settings (the menu's gear; one pref each, `thoron_mail.<name>`, a value it does not know is the default):
  where (next to the address bar, in it, or both), where in the toolbar (right after the address bar, after the
  extensions, next to the menu), where in the address bar (with the other icons, before them, at the far end),
  what the icon counts (new or unread), how often it looks (1 to 30 minutes), notices of new mail and their
  sound, where mail opens (the account's open Gmail tab or a new tab), and which accounts are watched (one not
  watched is listed, but not counted and not told of; `thoron_mail.ignored`).
- Two envelopes, one menu code: `ThoronMailButton` (the toolbar, moved where its position says as the
  shield is) and `ThoronMailAddressIcon` (the address bar, laid out by `LocationBarView::Layout`, as large as its
  other icons) draw the same envelope and open the same menu (`ThoronMailMenu`, a kept page shown at once).
  Both follow the settings as soon as they change.
- No leak, smooth: each envelope observes the service with a scoped observation (it ends with the view);
  timers are one-shot and stop with their owner; the remembered times keep only the accounts there are (50 at
  most); a look is one request at a time; the menu draws with the browser's own elements, no HTML strings.
- Checked by `thoron-qa-mail mail-check`: also that what was there at the first look is not new, a new
  message counts and is marked, opening the inbox resets the count, a setting changes and an unknown value is
  refused, and an account not watched is not counted; `thoron-qa-mail mail-place-check` (a window off the
  screen, Windows UI Automation): the envelope in the toolbar, the address bar or both, what it says as mail
  comes and the inbox is opened, and each position.

### 12.66 CNAME uncloaking (P5.18, 2026-11-16)

- Why: a tracker can hide under a site's own name: `metrics.news.example` is, in DNS, a name for the
  tracker's host, so a rule for the tracker never sees the request. uBlock Origin finds these only in Firefox
  (which lets an extension ask DNS); in Chromium no extension can. Brave does it in its own engine.
- How, at no extra cost: the network service tells the browser a host's canonical names with each answer
  (`URLResponseHead::dns_aliases`, from the lookup it made anyway). The watcher between a request and the page
  (`RedirectWatcher`) holds an answer that came with such a name until the engine has looked at it: the
  alias's origin (`https://<alias>/`, as uBlock Origin replays it) is checked against the lists for the same
  page and type (`EngineService::BlocksAlias`, `engine_core::blocks_alias`). Blocked: the page never gets the
  answer, and the request is on the shield's count. No DNS lookup of Thoron's own: nothing more leaves the
  PC, and with a proxy (where the proxy looks names up) nothing changes.
- Learned: the host found hiding a tracker is remembered (in memory, two hours as uBlock Origin's
  `cnameMaxTTL`, 500 hosts at most, forgotten when the lists or "My filters" change), and its next requests
  are blocked before they leave (`EngineService::IsCloak` in the request proxy). Only the first request to
  such a host reaches it.
- Not checked (as uBlock Origin's defaults): a canonical name of the site's own (`cnameIgnore1stParty`:
  `www.example.com` at `example.com`'s servers), a request an exception rule of the lists allows
  (`cnameIgnoreExceptions`: a list that keeps a site's own address working wins), a request "My rules"
  allow, and pages and frames themselves (`cnameIgnoreRootDocument`). Eight names per answer at most.
- Cost: most answers carry no canonical name of another site and go on at once; one that does waits for
  one look-up of the engine on the UI thread, as a redirect already does. The setting "Uncloak canonical
  names" (Privacy, on by default, as uBlock Origin's on Firefox) turns it off. Measured (the check's cost
  step, 30 images of each host in turns): 0.9 ms in the middle for an answer with a canonical name that is
  looked at and let through, 0.8 ms for one without.
- Checked by `thoron-qa-adblock-engine adblock-cname-check`: a switch the browser accepts only for answers from
  127.0.0.1 gives the canonical names DNS would; the hidden tracker is blocked, its next request never leaves,
  a name no list names, one of the site's own and an excepted host load, and the setting turns it off and on.
  The engine's part is unit-tested (`a_tracker_under_a_site_s_own_name_is_found_by_its_canonical_name`).

### 12.67 Thoron adblock in the side menu of Settings (P5.30, 2026-11-16)

- Why: the browser's own Settings should lead to the blocker's page, as they lead to the extensions.
- How: an entry "Thoron adblock" with a shield, below "Extensions" in the side menu of `chrome://settings`,
  opens `chrome://adblock` in a new tab (the same kind of link as "Extensions": not a page of Settings, so
  the menu neither selects it nor stops its click). It is shown while the built-in blocker is on
  (`thoronAdblock`, given by the strings of Settings); its name is a name and is not translated.
- Checked by `thoron-qa-adblock-ui adblock-settings-link-check`: the entry shown with its name and address, a click
  of the mouse opens the page in a new tab, and with the blocker off the entry is hidden. The check found that
  the menu stopped every click but the one on "Extensions"; Thoron's is let through as well.

### 12.68 The browser's own strings of Thoron adblock, translated (P5.16, 2026-11-16)

- What: the strings Thoron adds to the browser's own pages (page info and site settings: "Ads and
  trackers" and what it does; the shield's bubble; "Block element...", "Subscribe to filter list..." and
  "Temporarily allow large media elements" in the context menu; the menus' names) in es, fr, de, pt-BR, pt-PT
  and ru, as the pages of the blocker already are (`i18n.js`). Other languages show the English.
- How: in the browser's translation files (`components/strings/components_strings_<lang>.xtb`), each under
  the id grit gives the English text (computed with grit itself from the messages, so a changed English text
  needs its translations again). Plurals in ICU form, with Russian's four forms. "ads.example (3)" reads the
  same in every language and is not translated.
- Checked by `thoron-qa-adblock-ui adblock-strings-check`: the browser started in each language shows the
  translated heading and description of the setting in Settings, not the English (a translation whose id
  does not match is silently left out).

### 12.69 Signed updates of the scriptlets and stand-ins (P5.23, 2026-11-16)

- Why (the owner, 2026-11-11): the built-in blocker must "still be able to update the scripts and
  blocklists". The lists update by themselves; the scriptlets and stand-ins were fixed at build time (P5.19).
  They run inside every page, so a copy is only taken in when Thoron signed it.
- The file: `thoron-adblock-resources 1`, `serial: YYYYMMDDNN`, `signature: <base64>`, an empty line, then
  the resources as the shipped `thoron_adblock_resources.json`. The Ed25519 signature is over the file without
  its signature line (the header names the kind of file, so a signature over something else never fits).
- In the browser (`list_store.cc`, `list_updater.cc`): after each check of the lists the updater asks for
  `thoron_adblock_resources.signed` (a release asset of the Thoron repository, over HTTPS, as a list is
  fetched: no cookies, no cache, 20 MB at most). It is taken in only when the signature holds with Thoron's
  public key (BoringSSL's `ED25519_verify`), its serial is higher than the copy in use
  (`kShippedResourcesSerial` for the shipped one) and the engine accepts it as a resource list; it is written
  atomically to `<user data>/Thoron Adblock/resources.signed`, and the engine is rebuilt with it at once.
  Every time the engine is built the stored copy is verified again; anything that does not hold leaves the
  shipped copy in use. A newer browser with newer shipped resources (a higher serial) uses its own.
- No key, no update: the key is GN's `thoron_adblock_resources_public_key`, which release builds set
  (ROADMAP P2.11, `docs/release/KEYS.md`); a build without it asks for no update.
  Until then nothing is asked for and only the shipped copy is used. For the offline check a switch gives a
  key made for that run, honoured only while the lists come from a local server.
- Making one: `thoron-adblock-resources keygen` (`crates/adblock-resources`) makes the key (offline; the private key goes to a
  file outside the repository, the public key is printed as the C++ array), `sign` signs a resource list with
  a serial, `verify` checks a file as the browser does.
- With a release: `thoron-release release prepare --adblock-key <private key file> --adblock-public-key
  <base64> --adblock-serial <YYYYMMDDNN>` signs the `thoron_adblock_resources.json` of the build it packages
  and writes `thoron_adblock_resources.signed` into the release folder, once it verifies with the key copies
  hold. Without the key the step is left out. The file is not part of the draft: copies ask the release tagged
  `adblock-resources` for it, and the owner uploads it there.
- Checked by `thoron-qa-adblock-lists adblock-resources-check`: no update, a forged update (changed after signing),
  a signed newer one (in use at once), an older one (refused), a restart (the stored copy is checked again
  and used), another key and no key (the shipped copy; with no key nothing is asked for).

### 12.70 Thoron's icons the browser's way: colours, counts, order, alerts (P5.78, 2026-11-16)

- Why (the owner): the M-Notifier should only count, like X-notifier, with a sound and without pop-ups
  unless asked; both icons should fit the browser's colours and design, show their counts the way Chrome shows
  an extension's so the icon is not hidden, and be moved with the mouse, also before or after each other.
- Colours (`thoron::ColorsOf`): the browser theme's. The shield is filled with the theme's primary colour
  while it blocks (its T in the colour that reads on it), the envelope is in it while there is mail to count;
  a count in the toolbar is in the theme's plainest strong pair (on-surface and surface), so it reads on
  both. No fixed colour is left in the icons.
- Counts: in the toolbar the button's image is larger than its icon by 8 px, as an extension's (a 28 px
  image around a 20 px icon; the button's insets are smaller by as much, so the button is as large as the
  others), and the count is a 14 px badge in the image's bottom right corner with a ring cleared around it
  (`thoron::WithCountBadge`): it covers a quarter of the icon at most. In the address bar the icons are small,
  so the count is next to the icon (`thoron::WithCountBeside`) and covers nothing.
- Order, by mouse (`thoron::ToolbarDrag`, `thoron::ArrangeToolbar`): a toolbar button that is dragged goes,
  while it is dragged, to the nearest of the three places (right after the address bar, after the extensions,
  next to the menu: the button's own setting) and before or after Thoron's other button there, once the
  pointer passes that button's middle. The order is the profile's (`thoron.toolbar_order`, "mail,adblock");
  every window follows it at once. A press that became a drag opens no menu. In the address bar the envelope
  dragged past the shield changes places with it, and the layout puts the two in that order wherever they
  are next to each other (the far end, before the other icons, with the other icons).
- The M-Notifier only counts unless asked for more, three separate settings: "Play a sound for new mail"
  (on: Windows' own new-mail sound, played by the M-Notifier itself, so it comes with or without a notice),
  "Show a notice for new mail" (off; a notice is silent, the sound being the M-Notifier's) and "List the
  messages in this menu" (off: the menu shows each account with its counts; a click opens its inbox and
  counts its new mail from then).
- The pages: the M-Notifier's menu and Thoron adblock's menu and settings read the browser theme's colours
  (`chrome://theme/colors.css`) and use them, with their old colours as the fallback; a person's own theme or
  accent on `chrome://adblock` still wins. A kept menu reads the colours again each time it is shown.
- Checked by `mail-check` (as it comes: a sound and no notice for new mail; with the notice on and the
  sound off, a notice and no sound; the checks count the sound and do not make it), `mail-place-check` (the
  envelope dragged past the shield and back, and from the menu to the address bar's end; for the time of a
  drag the check tells the test browser's own input thread that the button is held, since the browser asks
  Windows, and no other program sees it) and `adblock-icon-check` (the shield's places, size and menu).

### 12.71 Mailboxes by address and password, what is counted, a backup (P5.77, 2026-11-16)

- Why (the owner): "allow me to add users and passwords, so I am not limited to the Google accounts
  signed in"; "change whether it shows only new messages in Primary, or with the others, and with spam"; "save
  and back up the list to Google Drive, export to JSON or to an encrypted file with a password".
- A mailbox by address and password is looked at over IMAP, the protocol mail programs use
  (`thoron_mail::ImapCheck`). One look: connect over TLS, sign in (SASL PLAIN, or LOGIN where a server has no
  other way), open the inbox read-only, count its unread messages, read the sender and the subject of the
  newest 20 without marking them (`BODY.PEEK`), sign out. Nothing in the mailbox is changed.
  - The connection is the network service's (`ProxyResolvingSocketFactory`, TLS on, the server's
    certificate checked as for any site), so the person's proxy settings hold and the browser process parses no
    TLS. A look ends after 30 seconds at the latest.
  - What the server sends is read in Rust (`imap.rs`): a state machine that is given the bytes and says
    what to send; C++ only carries bytes. A look takes 2 MB at most and 64 KB for one message's headers; a
    server that sends more ends it. Words outside ASCII (RFC 2047) are decoded there and turned into text by
    ICU for the charsets a message names. 13 unit tests: a whole look, both ways to sign in, a refused
    password, a refused inbox, an inbox without unread mail, too much data, a dropped connection, dates, folded
    headers, addresses, encoded words, literals.
  - The password is typed into Thoron's own page, sent once to the browser process, and kept in the
    profile encrypted by the system (os_crypt: on Windows a key only this Windows account can use), next to the
    address, the server and the port (`thoron_mail.imap_accounts`). It is never given back to a page, never
    written as it is, never logged; in memory it is overwritten once sent. A mailbox is signed in to once before
    it is kept, so a wrong password is told at once.
  - Which services: any with IMAP over TLS and a password. Known by name (server and mail page filled in):
    Gmail (Google takes only an "app password" here, and says so in its account settings; the page tells the
    person), Yahoo, AOL, iCloud, GMX, Mail.ru, Yandex, Zoho, Fastmail; any other by `imap.<its domain>` or the
    server the person names. **Not possible this way:** Outlook, Hotmail and Live (Microsoft takes no password
    from a mail program any more; it needs Microsoft's own sign-in and an application registered with
    Microsoft) and Proton Mail (only through its Bridge program). The page says so instead of failing.
  - A mailbox that could not be read keeps the counts of the last look that could, and shows why ("sign-in
    refused", "could not be reached").
- What of Gmail is counted (the browser's Google accounts): the whole inbox (as before), only its Primary
  tab (Gmail's feed of the label `^sq_ig_i_personal`; where Gmail does not know it, the inbox), or the inbox
  and spam (the spam's feed is read too, its messages marked "Spam"). A mailbox added by address and password
  counts its whole inbox.
- An account that is new to the M-Notifier is only learned: what it has at its first look is not new mail
  and makes no sound.
- The M-Notifier's own page (`chrome://mail-notifier.top-chrome/#manage`, opened in a tab from the menu):
  the accounts, every setting, the form for a mailbox, and the backup. A menu closes when another window is
  used (a password manager); a tab does not.
- The backup (`thoron_mail::SealBackup`, `OpenBackup`): the mailboxes and the settings as one file. With a
  passphrase it is sealed and holds the passwords: scrypt (N 32768, r 8, p 1) makes the key, AES-256-GCM seals
  the backup's JSON, bound to this kind of file, so a wrong passphrase and a changed file both simply do not
  open. Without a passphrase it is plain JSON and holds no password unless the person asks. Read back, it
  brings the mailboxes and settings (each checked as when a person sets it); a mailbox without its password in
  the file keeps the one it has here, or is left out. The file is saved where the person chooses (a folder
  that is synced, Google Drive's for one, keeps it in the cloud). Thoron does not sign in to Google Drive
  itself: it has no Google API keys by design.
- **Changed 2026-12-25 (an internal review of the portable lock; Thoron 0.1.13; threat model E12).**
  os_crypt's format says nothing about what a value is for. In a portable copy, whose drive someone else may
  write to, an encrypted value of the profile could be copied into a mailbox entry that named another
  server, and the next look would have signed in there with it. In a portable copy, locked or not, and in
  any copy opened with its passphrase in that start, a password is now encrypted together with what it is
  for (`bound_secret`, `thoron_mail::SecretOf`: a label, then the server, the port, the pinned certificate,
  the address, the mail page and the sign-in name, then the password). `TakeSecret` gives the password back
  only when the value starts with exactly the entry's details.
  - An entry in the old form (`secret`) is kept, but nothing connects to it until the person confirms its
    server: the list says "Confirm its server", the page shows the server, the port and the sign-in name the
    password would be sent to, and "This is its server" or the password typed again confirms it. The
    confirmation names those three and does nothing for an entry not kept with exactly them. Until then
    the entry is written back in the old form, marked `unconfirmed`.
  - An installed copy keeps the old form and asks nothing: whoever can write its profile already runs as
    the person.
  - A backup read back takes the password kept here only when the server, the port, the sign-in name and
    the pin are the same (`SameServer`); else the mailbox waits for the same confirmation, on every copy.
    One entry counts for an address.
  - Thoron 0.1.12 does not read the new form: on a portable copy it leaves those mailboxes out until their
    passwords are typed there again.
  - Checked by `thoron-qa-mail mail-portable-bind-check` (Windows; a local stand-in mail server that counts
    each connection) and four tests of `components/thoron_mail/imap_check_unittest.cc`.
- Checked by `thoron-qa-mail mail-imap-check` (a local stand-in mail server; a switch that takes only a
  loopback address sends every look there in plain text): a refused password, a mailbox added and read with
  its words decoded, the password nowhere in the profile's files as it is nor given to the page, new mail and
  its sound, the count reset, a restart, and the backup (sealed, bare, with passwords; the mailbox removed and
  brought back; a wrong passphrase, none, and a changed file refused), and by `thoron-qa-mail mail-check` (what of
  Gmail is counted).

### 12.72 chrome://adblock as a dashboard with tabs (P5.79, 2026-11-16)

- Why (the owner): the settings should match the browser's colours and style, be more professional, "with
  tabs and a smart UI".
- The page: a header that stays in view (the shield, the state On / Paused / Off, a search box), a bar of
  eight tabs, one panel at a time:
  Overview (on, off and for how long; five numbers; quick actions; troubleshooting), Settings (a card each
  for appearance, privacy, default behavior, filtering, shortcuts, advanced), Filter lists (the lists in
  use, add a list, the catalog), My filters, My rules, Sites (allowed sites, the menu's switches), Logger,
  Backup (file, cloud storage, starting over).
- Addresses: the tab is in the address (`chrome://adblock/#lists`), so a reload, a link, Back and Forward
  keep it. Every address that worked before still does: an old anchor, or the id of anything on the page,
  opens the tab it is on and goes to it (the menu's "Logger" and "Settings", the shortcuts, a subscribe
  link).
- Keyboard: the tabs follow the usual pattern (arrow keys, Home and End); `/` goes to the search; Ctrl+S
  saves in the two editors.
- The look: the browser theme's colours (twelve of them, from `chrome://theme/colors.css`), each with a
  colour of the page's own behind it. A person's choice of light or dark and their accent colour still win;
  a theme chosen against the browser's uses the page's own colours of that kind. Cards on a quiet
  background, pill buttons, switches for what is on or off, as the browser's own settings have them; from
  480 px wide to three columns on a wide screen.
- Smarter: one search over tabs, settings (also by the choices of a select), buttons, lists in use,
  catalog lists by name, address or country, and sites; counts on four tabs; a mark for unsaved changes in
  both editors and an undo for My rules; empty states that say what to do; a red mark on a list that could
  not be downloaded.
- Nothing given up: every id, every `data-setting`, every control and every message of the page is kept
  (97 ids of the settings page, 38 of the menu), no HTML strings, no outside resources; the new strings (21)
  are in es, fr, de, pt and ru. Found on the way and fixed: importing allowed sites always ended in an error.
- Checked: the 32 offline checks that work these pages pass on it. Three were written for the page as one
  long sheet and follow the tabs now: the catalog check (a setting counts as shown when nothing it is in is
  hidden), the theme check (a light page is told from a dark one by its text, and "as the system" is the
  browser's own), the tools check (the colour-blind colours where a page names its light and dark shade at
  once).

### 12.73 X-notifier's file of accounts, and a list of Google accounts (P5.80, 2026-11-16)

- Why (the owner): "I want to be able to save all the email accounts like in X-notifier, and like this
  file from X-notifier": a person who used X-notifier has a file of accounts sealed with a passphrase and
  expects Thoron M-Notifier to take it, keep the accounts and save them again.
- The file (`chrome.xn`): text in sections. `[---<info>---]` and a line holding the file's token
  (digits); `[---<preferences>---]` and lines of name, kind and value, among them the name a person gave an
  account; `[---<accounts>---]` and a line for each account with its kind, user, password and the token;
  `[------]`. The info line and the account lines are encrypted with the passphrase: AES in counter mode,
  the first 8 bytes where the counter starts, in base64; the key is the passphrase's first 32 bytes
  encrypted once with themselves. Only the form is used, none of X-notifier's code;
  thoron-qa-checks' `xn_file` writes and reads it for the checks.
- Where it is read: in the M-Notifier's page, with the browser's own cryptography for pages. The
  browser process is given the accounts, never the file: a file from outside is not parsed where a mistake
  would cost most. A wrong passphrase is known by the token (it is not digits), and a line that does not
  end in the file's token is left out.
- What is taken: the entries of the kind "gmail" (a user written without "@" is a Gmail address);
  other kinds (forums, scripts) are not mail and are left out, and the page says how many.
- The list: each account's address, the name it had, and its password encrypted by the system, as the
  browser keeps its own passwords (`thoron_mail.google_accounts`). X-notifier signs in to Google by itself
  with these passwords, in the browser's own session, and signs out again when the order of accounts does
  not fit; that is brittle and is the likely cause of Google sign-outs seen with it. Thoron M-Notifier does
  not sign in for anybody. An account is counted while Thoron is signed in to it at Google, and the list
  shows which are: "Sign in" opens Google's own page with the address filled in, and "Copy password" puts
  the kept password on the clipboard for that page (written by the browser, marked as confidential, never
  sent to a page). A sign-in at Google lasts, so this is done once for an account.
- App passwords: a password of 16 letters is the shape of an app password, which opens the mailbox
  itself: such an account is also added as a mailbox (12.71), and stays in the list in case the mail server
  does not take it.
- One account, one line: addresses are compared the way Gmail does (capitals, dots, `googlemail.com`),
  so an account found at Google and the same one as a mailbox or in the list are one.
- Thirty accounts: the M-Notifier asked Gmail for at most 10 accounts; a person with more had the rest
  left out without a word. It is 30 now.
- Backup: the M-Notifier's own backup (12.71) holds the list: without passwords, with them, or sealed.
- Checked: `thoron-qa-mail mail-xn-check`, with a made-up file and stand-ins for Gmail and a mail server: a wrong
  passphrase, the reading, no password as text in the profile or in what the page is told, counted or
  not, twelve accounts, the sign-in page only for an address of the list, the list after a restart, and
  the backup.

### 12.74 Lines that only name a host (S.14, 2026-11-16)

- Found by measuring: the optional phishing list was fetched and stopped none of its own hosts, while
  the malware list stopped all of them. The malware list is written as rules (`||host^$all`); the
  phishing list, like many lists of harmful sites, is plain host names, one a line.
- Cause: the rule parser takes a line that is only a host name for a piece of text to look for in
  addresses. That can stop a request inside a page, and never the page itself.
- As uBlock Origin: a line that is nothing but a host name ("ads.example.com"), or a line of a hosts
  file ("0.0.0.0 ads.example.com", with or without a comment), is the rule for that whole host, on pages
  and in pages. Thoron adblock rewrites such a line to `||host^$all` before the parser sees it
  (`engine_core.rs`, `plain_hosts_as_rules`), for every list and for "My filters".
- What is not such a line: anything with a path, an option, a wildcard, a cosmetic part or a comment
  mark; a number (an address); one word alone ("localhost"); the names a hosts file gives the machine
  itself. As in uBlock Origin, a pattern that happens to look like a host name ("banner.gif") is read as
  a host; lists write such patterns with a separator.
- Checked: two engine tests (the page, another name of the host, a request in a page; a page that
  only mentions the host stays open) and `adblock-hosts-check` end to end, with the server not asked
  for a stopped page.

### 12.75 The accounts' order, editing, and a backup the browser writes (P5.81, 2026-11-19)

- The owner's asks: reorder the list, edit the addresses and passwords of the list, and "Save a backup..."
  saved an empty file.
- The empty file: the page wrote the file itself (the File System Access API). Its Save picker makes the
  file at once, empty; the text is written beside it and put in its place only when the page closes the file.
  When that last step failed, the empty file stayed, and the page took the error for the dialog being closed
  and said nothing. Now the browser asks for the file with the system's own Save dialog, writes
  the backup next to it, reads it back, and puts it in its place; where a folder takes no such move, it is
  written in place and read back. Anything short of the whole backup is told to the person, and an empty file
  it made is removed. The file is named with the day and the next save starts in the last folder.
- The order: a list of addresses (as Gmail sees them: no dots, one domain) in the profile. Accounts it
  does not name come after, as they were found, so a new account never pushes others aside. Dragged, moved with
  arrows, or with Alt and an arrow key; part of the backup.
- Editing: the password is never shown; an empty field keeps it. What a mailbox signs in with (address,
  sign-in name, server, port, password) is signed in to before it is kept, as when it is added, so a typo
  changes nothing; its mail page alone is kept at once. A new address takes the order, the watched setting and
  the last look along. On the list, a new app password makes the account a mailbox, or gives its mailbox the
  password, so the two never disagree.
- Security: no new network use. The file is written by the browser process to the path the person picked in
  the system's dialog (`ChromeSelectFilePolicy`, so a policy that forbids file dialogs is followed); what it holds
  is what the backup held before (passwords only sealed, or when the person ticks it). The checks' switch
  `--thoron-mail-backup-file-for-testing` names the file instead of the dialog, as `--thoron-mail-feeds-for-testing`
  stands in for Gmail: it changes only where a backup the person asked for goes, and needs the command line,
  which already reaches the profile.
- Checked: `mail-manage-check`, offline with a stand-in mail server.

### 12.76 The page in tabs, one list of accounts, sounds (P5.82, 2026-11-19)

- The owner's asks: the page showed every address three times (the menu's list, "Accounts to watch", the
  list of Google accounts); the menu's gear should open the settings page; more sounds and smart sounds, free or
  credited, nothing under copyright.
- One list: the accounts counted and those of the person's list are merged by address (as Gmail reads it)
  and shown once, in the person's order. A row has what is needed at a glance (name, kind, new and unread mail, a
  switch to count it); the rest is in its opened part (its own sound, its place, edit, remove). The menu's list
  is the menu's alone: the page hides it. Removing takes two presses, without a dialog that would block the
  page.
- Tabs: Accounts, Alerts and sounds, Counting, Display, Backup, in the browser's own settings style (a
  column of tabs, cards of settings, switches for on and off); the tab is kept in the address. The menu's gear
  opens the page instead of a panel squeezed into the menu.
- Sounds without copyright: the browser makes each sound from tones when it plays it (`mail_sounds.cc`: a
  note is a pitch with overtones, a short rise, a fall and a fade at its end; bell-like sounds take overtones
  that are not whole multiples, as a struck bell's are). No file is shipped and no recording is used, so there
  is nothing to license or credit beyond our own (CREDITS.md says so). Windows' new-mail sound stays the
  default: it is the person's own sound scheme, played by name. The volume follows the ear (a power curve), and
  the loudest sample never passes the volume's share. A sound plays from memory; the one playing is stopped
  before its memory is reused.
- Smart quiet, in order: an account set to no sound; quiet hours (they hold the notices too, as "do not
  disturb" does); the account's own inbox or mail page as the active tab of the active window (the person is
  looking at it); and Windows' own answer to "may I disturb now" (`SHQueryUserNotificationState`: a full-screen
  program, a Direct3D game, presentation mode, a full-screen app). The offline checks do not ask Windows, so a
  full-screen window on the PC cannot change their result.
- Checked: `mail-settings-check` (tabs, the Settings button, one list, every sound, an account's own
  sound, quiet hours, the backup) and `mail-manage-check` again on the new list.

### 12.77 A backup written by itself into a chosen folder (P5.77, 2026-11-19)

- When: a timer of the M-Notifier (every two minutes) builds what a backup would hold and compares it with
  the last one written; only a change (or the last file gone from the folder) writes a new one. A timer instead
  of a hook in every setting: nothing that changes the backup can be missed, and the look is cheap (a few
  accounts as JSON and a hash). Nothing is written at shutdown.
- What it holds: with a passphrase kept for it, the whole backup sealed as "Save a backup..." seals it
  (`mail_backup.cc`: scrypt, AES-256-GCM), passwords included; without one, everything except the passwords.
  A file with the passwords as they are is never written by itself.
- What the profile keeps: one setting (`thoron_mail.auto_backup`): on or off, the folder, how many to keep,
  the passphrase encrypted by the system (os_crypt, as the mailboxes' passwords), and the last file's name and
  time. To know whether anything changed it keeps a hash of the last backup, its passphrase, its folder and how
  many are kept; the hash is encrypted by the system too, so the profile holds no hash of a password that could
  be guessed against outside the browser.
- Writing: off the UI thread, through the same `WriteBackupFile` as the manual backup (a whole file or
  none, read back). Names are `thoron-m-notifier-auto-YYYY-MM-DD-HHMMSS.thoron` (sealed) or `.json`; the
  newest `keep` of exactly those names stay, and no other file of the folder is read, changed or deleted.
- Errors: a folder that is gone, a file that cannot be written or read back, and a passphrase that cannot
  be decrypted here are kept and shown on the Backup tab; the next look tries again.
- Checked: `mail-auto-backup-check` (off, plain, unchanged, changed, sealed, kept, restart, gone, now)
  with the browser told to look every few seconds and given the folder.
- **Changed 2026-12-25 (found while fixing 12.71's weakness; Thoron 0.1.13; threat model E12).** The
  passphrase kept for this backup had the same weakness: another encrypted value of the profile put in its
  place would have sealed the next backup, passwords included, with a passphrase someone else knew. Where
  12.71 binds a mailbox's password, the passphrase is encrypted together with a label of its own
  (`bound_secret` in `thoron_mail.auto_backup`), and a value without that label is not used. A passphrase
  kept in the old form in such a copy is asked for again on the Backup tab, and no backup is written until
  then. An installed copy keeps the old form. Thoron 0.1.12 does not read the new form and writes the
  backup without passwords until the passphrase is typed there again. Checked by the `backup-` steps of
  `thoron-qa-mail mail-portable-bind-check`.

### 12.78 Proton Mail through Proton Mail Bridge (P5.77, 2026-11-20)

- Why Bridge: Proton Mail stores mail end-to-end encrypted, so it has no IMAP server on the internet. Its
  own app, Proton Mail Bridge, decrypts on the person's computer and serves IMAP on `127.0.0.1` (port 1143 by
  default), with a password of its own for each address and a certificate it makes itself.
- Only this computer: a mailbox whose server is `127.0.0.1` or `localhost` is reached directly by the
  network service (`CreateTCPConnectedSocket` to 127.0.0.1, never a proxy, never another address).
- TLS either way: Bridge greets in plain text and starts TLS on STARTTLS (its default), or waits silently
  for TLS ("SSL" in its settings). A greeting gets STARTTLS; 1.5 s of silence starts TLS at once. Nothing the
  server said in plain text is used after TLS (its capabilities are asked for again), and a server here that
  refuses STARTTLS is refused: the password is never sent in plain text.
- Its certificate: no authority signs it, so the authority check is skipped for this connection only
  (`unsafely_skip_cert_verification`, which the network service allows its own callers) and the certificate
  is checked by its SHA-256 instead. The pin is taken when the mailbox is added, and again only when the person
  edits the mailbox and types Bridge's password again (Bridge made a new certificate after being installed
  again). A look with another certificate stops before the password is sent and shows "Certificate changed". A
  look never trusts a certificate on its own. The pin is kept with the mailbox and in the backup (it is not a
  secret); a backup without it keeps the pin there is.
- The form: Proton's addresses (`proton.me`, `protonmail.com`, `protonmail.ch`, `pm.me`) fill in
  `127.0.0.1` and `1143` and say to use Bridge's password; Proton's mail page opens from the menu.
- What stays open: a run against the real Bridge with a Proton account (the owner's), and Outlook/Hotmail.
- Checked: `mail-bridge-check` with local stand-ins for Bridge (STARTTLS and SSL, certificates made for
  the run): the form, both ways in, a wrong password, a server here without TLS (no password sent), a new
  certificate (shown, no password sent), trusting it again, an edit that keeps the pin, a restart.

### 12.79 The shield in the toolbar by default (P5.87, 2026-12-17)

The owner's ask: the shield outside the address bar by default, and blocking on by default.

- The default: one shield, in the toolbar after the extensions, and none in the address bar.
  `address-shield` is off unless chosen: in the engine's table of options (`kOptions`,
  `engine_service.cc`) and in the settings page's own list (`SETTING_DEFAULTS`, which "Reset to default
  settings", the troubleshooting info and the backup read). `chrome://adblock` still offers the address bar
  only, and both. Blocking was on by default already (the feature, the switch for every site, the
  browser's setting for ads) and is unchanged.
- An install that is updated: only a place a person chose is stored (`Thoron Adblock/options.json`, one
  file for the whole user data folder). An install where nobody chose follows the new default, so its
  address bar's shield goes. A stored choice stays. A reset or a restored backup of an older build stored
  both places, so such an install keeps both.
- The rule "never neither" is computed, not stored, and holds as before.
- The menu ahead of the click: its page is loaded when the address bar's shield is drawn and when the
  pointer comes over the toolbar's (12.61). With the toolbar's shield alone, only the second happens.
- What stays open (P5.88): a pop-up window and an app window have no toolbar, so with this default they
  show no shield. Blocking works there; the count and the menu are missing. Before, this happened only to
  a person who chose the toolbar only. The fix keeps the address bar's shield in a window without a
  toolbar.
- Checked: by tests of the checks' own logic. `adblock-icon-check` expects one shield in a new user data
  folder, the toolbar's, and sets each place from there, with a click on the one shield;
  `adblock-backup-check` expects `address-shield` off after a reset; `adblock-catalog-check` expects one
  shield in the preview. Their runs against the Thoron 0.1.10 build are still to do.

### 12.80 The shield in the title bar of a window started with --app (P5.90, 2026-12-19)

- A window started with `--app=<address>` for a page that is not an installed app is upstream's legacy app
  window (`TYPE_APP`, or `TYPE_APP_POPUP` for its pop-ups, with no app controller). Upstream gives it a title
  bar but neither a toolbar nor an address bar, so neither of the places of 12.79 and P5.88 is there.
- The shield goes into the title bar, at the end of the title next to the window buttons: the toolbar's
  shield button (`ThoronAdblockButton`) in a third place, `kTitleBar`. It is as large as the window's own
  icon (16 px, with its count in the corner), always shown while the title is, and not moved with the
  mouse. It draws on the same events as the toolbar's shield and has no timer. Unlike the toolbar's, it
  loads no menu page ahead when the pointer crosses it on its way to the window buttons (a page made ready
  stays until the window closes, as in P5.88's windows). It is also the window's menu opener, so the
  toolbar of such a window no longer gets the hidden button of P5.88.
- The window's frame owns it (`BrowserFrameView`, shared by Windows and Linux): the frame that makes the
  title adds it, shortens the title to make room, hides it with the title (full screen), answers the hit
  test with HTCLIENT over it so that a press opens the menu instead of dragging the window, and removes it
  when the browser view goes, since the frame outlives the browser view and the shield uses the browser's
  tabs. Windows lays it out in `BrowserFrameViewWin::LayoutTitleBar`; the custom frame (Linux, and
  Windows with a theme's frame) in `OpaqueBrowserFrameView::Layout`.
- An installed app's window is unchanged: it keeps the address bar's shield in its own title bar (P5.88).
- Checked: `adblock-icon-check` on Windows (one shield in the window, its menu, its count, the hit test at
  the shield and, as a control, beside it on the title, closing the window). The Linux frames are written,
  not built; full screen and a maximized window were not tried.

## 13. Credits

The procedural operators and the rest of the filter syntax are uBlock Origin's (with forms from Adblock
Plus and AdGuard); Thoron's compiler and page-side runner for them are its own code.

`adblock-rust` is by Brave Software and contributors (MPL-2.0). The filter lists are by their
maintainers (EasyList authors, Raymond Hill and the uBlock Origin contributors, Peter Lowe, the
malware list authors). uBlock Origin is by Raymond Hill and contributors (GPL-3.0). All are credited in
`CREDITS.md`, `NOTICE` and `chrome://credits`.
