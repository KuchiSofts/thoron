# Rebase to Chromium 159 (ROADMAP P2.28)

Chrome 159 went stable on 2026-11-18 (159.0.8154.13), and Chrome 158 gets no security fixes once a newer major is
out, so Thoron's first release is built on 159. Upstream Thorium (gz83) was still on M158 (its last commit
2026-11-20), so Thoron moved the series itself, as it did for 158 ([M158_REBASE.md](M158_REBASE.md)). When
upstream publishes its own M159 series, it is audited like every upstream change and compared with this one
patch by patch (`tools/audit/patch_delta.py`).

## Method

`tools/build/rebase_merge.py` applies the series, in order, to Chromium 158.0.8127.65 (where it applies exactly)
and to Chromium 159.0.8154.13, each on a temporary git index, so neither checkout is touched. A patch that does not
apply to 159 exactly or with less context is merged file by file: the file in 158 before the patch, after it,
and in 159 so far (git merge-file). A merge that leaves conflicts stops the run; each conflict was resolved by
hand, keeping Chromium 159's code and putting the patch's change on it, and the run went on. Every patch is then
written again from 159's index before and after it, with its header (origin, author, licence) kept.

Measured first (`M159_REBASE_REPORT.md`): 101 of 154 applied, 19 only with less context, 34 rejected.

## Result

The series on `ks/M159` (local, as `ks/M158`): all 154 patches, each applying exactly to 159.0.8154.13
(`tools/build/rebase_report.py`); 106 applied as they were, 16 with less context (written again), 5 merged by
the tool, 26 resolved by hand and 1 ported by hand.

The Windows build (159.0.8154.1300, Thoron 0.1.1, AVX2) passed the smoke test, all 55 checks of the full
verification, and the About page's updater check with Thoron's release key, directly and through a
proxy (2026-11-23).

## Decisions

| Patch | Decision | Why |
|---|---|---|
| `thorium-linux-installer-packaging` | resolved to the patch's side | The patch replaces Chromium's Linux installer code (`installer.py`, the rpm and deb builders, the beta, unstable and canary packages) with Thorium's own. Chromium 159 changed that code only for Snap packages, which Thorium does not build (`enable_snap_package` stays false), and dropped `fakeroot` from its own rpm command, which Thorium's replaces. First deferred on the wrong belief that 159 had rewritten its installer; measured against 158.0.8127.65 it changed 61 lines of `BUILD.gn`, 11 of `installer.py` and 1 of the rpm builder. Thoron adblock's pieces in `installer.py` and the Debian builder (the copyright file, P2.9) are on Thorium's code again, as on 158. |
| `dom-distiller-reader-mode` | ported | 159 renamed `components/dom_distiller` to `components/web_distiller` (and `IsDomDistillerEnabled` to `IsWebDistillerEnabled`): the same changes on the new files. |
| `thorium-content-shell-branding` | resolved | 159 added a dependency beside the renamed shell target; both kept. |
| `thorium-common-branding-paths` | resolved | 159 moved the desktop file name into `version_info::nix::GetDesktopName`; Chrome builds call it, Thoron keeps `$CHROME_DESKTOP` and its own name. |
| `tab-strip-combo-button-position` | resolved | 159 removed its horizontal split view and a Tab Search setting next to the patch's feature; only the patch's feature and helper kept. |
| `omnibox-search-engine-icon-branding` | resolved | 159 added an include where the patch removes `search.h`. |
| `disable-startup-warning-infobars` | resolved | 159 changed how the API key bar is made; the patch's empty function kept. |
| `ftp-support-thorium` | resolved | 159's new auth cache loop for isolated sessions is HTTP only: inside the patch's `else`. Its new `<object>` comment kept after the patch's FTP listing. |
| `disable-middle-click-paste-with-autoscroll`, `toolbar-avatar-button-visibility` | resolved to 159's code | 159 does the same itself now. |
| `new-tab-to-left-context-menu`, `add-flag-for-right-click-close-tab`, `add-flag-for-tab-hover-cards`, `add-flag-to-hide-extensions-menu`, `disable-qr-code-generator`, `disable-background-mode-by-default` | resolved | the patch's line on 159's renamed or rewritten code (`IsSplit()`, `HoverCardUpdateType`, new includes, a new Linux autostart pref). |
| `add-flag-for-open-bookmarks-in-new-tab` | resolved | 159 added a callback, an early return and the `ui::mojom::WindowOpenDisposition` names. |
| `thorium-2024-ui-core` | resolved | the omnibox focus ring, installed outside the Thorium 2024 look only, keeps 159's new rule for the WebUI popup; the input indents keep Thorium's values for the 2024 look and 159's layout constants otherwise. |
| `restore_download_shelf` | resolved | 159 moved the password reuse dialog into `password_protection/`; the restored scanning dialogs added beside it. |
| `open_in_same_tab`, `context-menu-other-search-engines`, `ks-native-adblock-hook` | context menu metrics renumbered | 159 took the value 174; "open link in this tab" 175, the search commands 176 and 177, Thoron adblock's items 178 to 181 (they only have to be unique; Thoron sends no metrics). Two strings the search patch had beside its own are gone from 159 and unused, so not added back. |
| `multi-column-bookmarks` | resolved | 159 delays favicon updates and keeps a focused text field while scrolling; the columns' behaviour put on that code. |
| `disable-thorium-icons` | resolved | includes; the find bar's icons are set by 159's `SetCommonButtonAttributes`, the close button keeps Thorium's icon; the flags warning takes 159's pass key; the sharing hub's back arrow is gone in 159, so that file is not changed. |
| `disable-privacy-sandbox` | resolved to 159's code | 159 removed the Android feature it switched off. |
| `thoriumos-sample-system-web-app`, `android-disable-signin-without-account-manager` | resolved | ChromeOS and Android only (not built); the patch's intent on 159's new arguments. |
| `ks-native-adblock-hook` (Thoron's own) | resolved | its world ID after 159's two new ones; the import dialog's checkboxes and prefs on 159's template; the AI page's switch on 159's new condition; the address bar shield takes 159's resolved icon color; the settings menu item moved to `settings_menu.html.ts` (159 turned the menu into a Lit template); the on-device model list's gate (S.15) moved into 159's `ManifestProviderImpl`. |

## Found on the way to the build

- While the Linux installer patch was deferred, the identity step stopped, as it expects the names that patch
  brings. `thoron_identity.py --without-linux-installer` leaves `chrome/installer/linux` as Chromium has it and
  still requires every other change; the first 159 tree was made this way, for the Windows build. A tree with
  the whole series needs no option.
- On `ks/M159` the hook patch's resolution of the Debian builder had also turned off the file's run permission
  (mode 755 to 644); the port put it back.
- Chromium 159 has its own `[patch.crates-io]` section (harfrust 0.15, sfv 0.15), so the one Thoron's crate
  patch added on 158 (harfrust 0.14) made a duplicate key, and Cargo refused the list. It is gone.
- The text merge of `Cargo.lock` had dropped the `source` line of itertools. The lock is now the one Cargo
  writes for the list, without checksums, as Chromium keeps it: base64 0.22.1 and thiserror 1.0.69 stay for
  adblock-rust alone, next to Chromium's base64 0.23 and thiserror 2.
- Thoron adblock and the IMAP reader of Thoron M-Notifier use base64 0.23, Chromium's own. They use only
  `Engine` and `general_purpose::STANDARD`, which 0.23 keeps (it only adds engines and constants).
- `rebase_merge.py` wrote its copy of the series list at the top of its output; it now writes it to
  `patch_scripts/series/series`, where the tree keeps it.
- A review of every merged, resolved and ported patch (the lines each adds on 158 against those it adds on 159)
  found one change of meaning: Thorium's search engines patch sets the engine data version one above
  Chromium's (215 to 216 on 158), so that a profile takes Thorium's list. Chromium 159 is at 216 itself, so the
  merge left the line alone, and a profile from Thoron on 158 (already 216) would never take 159's list. On 159
  the patch sets 217. Every other lost line is a metrics number moved, code 159 moved or now has itself, or a
  file 159 removed (as in the table above).
- The first build on 159 found what the patches name that 159 renamed (each fixed in the tree and carried into
  its patch with `patch_edit.py`): the page action priority categories (`enable-sharing-hub-page-action`: the
  sharing hub is a quiet utility, as 159 made the other site utilities); the button background setter
  (`SetBgColorOverride`) and the new folder of the advanced protection headers (`restore_download_shelf`);
  the tab 159 now passes to a tab menu command (`new-tab-to-left-context-menu`); and the sharing hub's
  title string, which 159 removed: the label is 159's own "Share" (`IDS_SAVE_AND_SHARE_MENU_SHARE`), so it
  stays translated; and the two tab group tooltips of Thorium's hover card flag (`--tab-hover-cards=tooltip`),
  which 159 removed with their translations: back in `add-flag-for-tab-hover-cards`, with Chromium 158's
  translations in the languages Thoron translates into (Spanish, French, German, Portuguese and Russian,
  with their regional variants; a long dash some used is the English text's `-`); the others show the
  English text.
  Thoron adblock's menu bubble takes 159's `views::BubbleAnchor`, as 159's own WebUI bubbles do. And a
  warning, not an error, that would have been a bug: 159's new switch over the tab menu commands did not
  know "new tab to the left", so its function could end without a value; that command now brings the
  window forward like "new tab to the right".
- `rebase_merge.py` also wrote every merged or resolved file as a plain file, so the refreshed patches turned off
  the run permission of nine scripts (the Linux package's `wrapper`, `postinst`, `postrm` and `prerm`, the deb
  and rpm builders, two build scripts and the Windows installer's archive script). A file now keeps its mode, and
  the nine sections lost their mode lines; on Windows the permission does not count, so the build was not affected.

## Open

The Linux build on 159 (2026-11-23, in WSL): all 154 patches apply, the identity step needs no option, the
browser, its `.deb` and the updater built in 208 minutes, and the smoke test passed. One change of Chromium 159
showed there: without a GPU it no longer falls back to software rendering for WebGL (SwiftShader compiles code
at run time, which is attack surface); Thoron keeps that, and the smoke test checks WebGL once more with
`--enable-unsafe-swiftshader` on such a machine. On clean Ubuntu 24.04 and 26.04 test machines the `.deb`
passed every step of the package check (install, names, beside upstream's package, sandbox, lintian,
upgrade, and a removal that keeps the person's profile). WSLg's display had stalled every Chromium-based
browser that day (Thoron 158 alike), so the check now makes the profile with a headless start pointed at
the person's profile folder when no window could, and says so when none was made at all.

## Changing a patch on 159

The generator that made Thoron's patches from the 158 tree (`make_ks_adblock_hook.py`, on the build machine)
removed Thoron's known pieces from each file, so it does not fit the 159 text. `tools/build/patch_edit.py` (now
`thoron-build patch-edit`) takes
its place, for any patch of the series: `snapshot` records the built tree (`refs/thoron/built`, HEAD and the
index untouched); after a change, `push --patch <series path>` merges only that change into the file as the
series has it right after that patch, checks that every later patch still applies, and writes the patch again.
The tree's identity step and the other patches' changes stay out of it.
