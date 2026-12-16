# Rebase to Chromium 160 (issue #133)

Chrome 160 is the stable version that gets security fixes, so Thoron's next release, 0.1.9, is built on
Chromium 160.0.8195.19 (a Class B security release, `docs/security/SECURITY_RELEASES.md`, target 2026-12-23).
Upstream Thorium is still on an older Chromium, so Thoron moved the series itself, as for 158 and 159
([M159_REBASE.md](M159_REBASE.md)).

## Method

`thoron-build rebase-merge` moved the series from 159.0.8154.34 (where it applies exactly) to 160.0.8195.19,
each patch on a temporary git index, with a three-way merge where a patch no longer applies. A conflict stops
the run; each one was resolved by hand, keeping Chromium 160's code and putting the patch's change on it, and
the run went on. A conflict only in the list of features (`chrome/browser/ui/ui_features.h` and `.cc`) was
resolved the same way every time: 160's lines, then only the lines the patch itself adds.

## Result

All 156 patches reached: 111 applied as they were, 13 with less context, 30 resolved by hand, 2 deferred.
The series applies to 160.0.8195.19 with `0 rejects`; the string step, `thoron-identity` (with
`--without-linux-installer`, as the Linux packaging patch is deferred) and `thoron-build rust-crates` ran.
Versions: Thoron 0.1.9, build 160.0.8195.1900.

## Decisions

| Patch | Decision | Why |
|---|---|---|
| `windows-thorium-flags-conf` | resolved | 160 removes `--disable-web-security` unless the profile folder is a confirmed non-default one. Thorium's flags file is read first, so a switch the file adds goes through that check as well and cannot get around it. |
| `multi-column-bookmarks` | resolved | 160 hit-tests long menus with a list of the visible items stacked top to bottom. A menu in columns is not one list, so it clears that list and uses the plain hit-testing; the visibility and layer notifications of 160 are kept beside the patch's. |
| `windows-profile-shortcut-icon-version` | resolved | 160 raised the icon version to 11; Thoron on 159 used 12. Now 13, so a shortcut made by either is made again. |
| `force-disable-tab-outlines` | resolved | 160 renamed the contrast constant (`kMinimumActiveTabContrastRatio`); the patch's switch kept. |
| `add-flag-for-incognito-themes` | resolved | 160 asks `IsIncognitoBranded()`; the patch's switch kept beside it. |
| `allow-insecure-downloads` | resolved | 160 no longer records a histogram there; only the patch's switch kept. |
| `disable-thorium-icons` | resolved | 160 moved the tab group menu's items into `AddSavedGroupItems`; the switch is on the "leave group" icon there. 160 removed the memory toast the patch also changed (its id is retired), so that part is gone. |
| `add-quick-extension-toggle-menu` | resolved | 160 closes the menu with a reason (`CloseBubbleWithReason`); the patch's quick toggles kept. |
| `fix-extensions-menu-scrollbar` | resolved | The patch's scroll view, with 160's pointer to it kept. |
| `ks-about-page` | resolved | 160 moved the Relaunch string into `shared_settings_strings.grdp` and joined the non-ChromeOS blocks of the page; Thoron's four strings and "Check again" kept, the duplicate dropped. |
| `ks-native-adblock-crates` | resolved | 160 itself now allows unsafe code in `aho-corasick`; `regex` stays in the `safe` group for the ad blocker. |
| `ks-native-adblock-hook` | resolved | 160 passes the browser context to `WillInterceptWebSocket`; Thoron's check kept. 160 itself turned on `kSkipListAccountsWithoutGaiaCookies` (S.15), so the patch no longer changes it. The settings menu's ad blocker link has 160's menu classes. The Debian builder's copyright file (P2.9) is on 160's code. |
| `downloads-page-enhancements` | resolved | 160 removed the URL link's click handler, which only recorded a metric; the full URL is shown without it. 160's stricter page checks: the flag is a plain read-only field, not a reactive property. |
| `thorium-linux-installer-packaging` | deferred | 160 changed the code the patch replaces: 77 lines of `installer.py`, 71 of `BUILD.gn`, 37 of the rpm builder and 12 of the Debian builder. That is a port, not a rewrite. Linux packages are not released yet, so it follows the Windows release (ROADMAP). |
| `android-disable-signin-without-account-manager` | deferred | Android only, and Android is not a Thoron platform. |

Checked again as on 159: Thorium's search engine data version stays one above Chromium's (160 is still at
216, the patch sets 217), so a profile takes Thoron's list.

## Found on the way to the build

- Git for Windows had written about 64,000 files of the new checkout with CRLF ends (`core.autocrlf` on), so
  patches made against LF text did not apply in `third_party/ffmpeg`. The checkout and its nested repositories
  now have `core.autocrlf` off, and those files were written again. `SECURITY_RELEASES.md` step 7 says so.
- The string step named `chromeos/chromeos_strings.grd`, which 160 moved to `chromeos/resources/` with its
  translations. Upstream's string lists stay as they are: `thoron-build setup` knows the moved files
  (`MOVED_STRING_FILES` in `crates/build-tools/src/setup.rs`) and hands upstream's scripts copies of the lists
  with the new paths, only where the file really moved.
- 160's page checks (ESLint) refuse a protected member the template does not use and a reactive property
  read once from `loadTimeData`: the import dialog's four pref mirrors and one method of the downloads item
  are private now; the downloads page's URL flag and the settings menu's ad blocker flag are plain read-only
  fields.
- The first build on 160 found what the patches name that 160 removed, each fixed in the tree and carried
  into its patch with `thoron-build patch-edit`:
  - `restore_download_shelf`: the `VectorExperimental` pointer kind is gone, and the shelf's item list is
    a plain `raw_ptr` now, which keeps the full use-after-free protection, as 160 did with most such lists;
  - the shelf's "Send" and "This file is dangerous" strings are gone, so it uses 160's own translated strings
    of the same meaning ("Scan", "This file is dangerous");
  - its drag metric is gone with its function (Thoron sends no metrics).
  - `ks-native-adblock-hook`: the new tab page's doodle check (S.15) includes the identity manager
    headers itself, since 160 no longer brings them in.
