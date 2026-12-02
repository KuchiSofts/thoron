# Audit of upstream's M158 work after Thoron's base (ROADMAP P2.27)

Thoron's Chromium 158 series is built on upstream Thorium's commit `efc0fff` (audited in
[UPSTREAM_AUDIT_M158.md](UPSTREAM_AUDIT_M158.md)). Upstream went on: 37 commits to `b288286`, from
2026-11-06 to 2026-11-20, 164 files. This is their audit (ROADMAP **S.1**), done 2026-11-23 with
[`tools/audit`](../../tools/audit/README.md) and then read by a person, and the decision for each change.

Status: audited, and the changes Thoron takes are in the series (section 5). No finding needs the owner.

## 1. Range and method

- `py -3 -I tools/audit/audit_diff.py <upstream clone> efc0fff b288286 --strict`: everything the range adds.
- `py -3 -I tools/audit/patch_delta.py <upstream clone> efc0fff b288286 [--show]`: what each patch file now does
  differently, as opposed to a patch refreshed for another Chromium version.
- Each patch Thoron's series uses (`patch_scripts/series/series`) was read where it really changed.

Thoron's series is on Chromium 158.0.8127.65; upstream refreshed its patches for 158.0.8127.41. A refresh for
.41 is of no use to Thoron's series, which was already refreshed for .65 (ROADMAP S.9, the drill of
2026-11-17).

## 2. What `audit_diff --strict` found

| Finding | Where | Verdict |
|---|---|---|
| No binary, no submodule or `.gitmodules` change, no remote code, no encoded payload, no dynamic code, no credentials, no mining or tracking address | the whole range | fine |
| A CI workflow changed | `.github/workflows/macos-smoke-test.yml` | fine: upstream's macOS CI, which Thoron neither runs nor ships |
| `api.github.com` | `infra/Arch_Linux/.nvchecker.toml` | fine: Arch packaging's version watcher |
| `chromeenterprise.google` | `other/fix-policy-templates.patch` | fine: the patch removes Google's documentation link from the policy templates |
| `gist.githubusercontent.com`, `github.com/actions`, `github.com/win32ss` | `docs/PATCHES.md`, `infra/macos/README.md`, `TODO.md` | fine: documentation |
| `globalprivacycontrol.org` | `other/GPC.patch` | fine: a "learn more" link in Settings, opened only by a click; the patch is not in Thoron's series |
| A daily cron job (persistence) | `infra/Arch_Linux/PKGBUILD` | fine: Arch's package, not Thoron's |
| `--no-sandbox` (security disabled) | `infra/macos/smoke_test.py` | fine: upstream's macOS test |
| 8 flag entries | `thorium_flag_entries.h`, `windows-gdi-font-rendering.patch`, `android-extensions-support.patch`, `classic-omnibox.patch` | reviewed below; all are opt-in |
| An adult term | `other/disable-thorium-icons.patch` | false: letters inside a git index hash |

## 3. What changed inside the patches

`patch_delta`: 128 patch files differ; 87 only refreshed (the same lines added and removed), 34 changed, 5 new,
2 withdrawn. Of the 34, 23 are in Thoron's series:

| Kind | Patches | Verdict |
|---|---|---|
| Chromium API refreshes for .41 (`WindowOpenDisposition::kNewForegroundTab` and the like, a `CHECK` with `NotFatalUntil`, an include, tab sizes from `GetBottomExtensionWidth`) | incognito themes, open bookmarks and omnibox URLs in a new tab, quick extension toggle, classic omnibox, custom tab width, default browser prompt, restore download shelf, open in same tab, startup logging, tab strip combo button, 2024 UI core, browser resource branding, chrome build targets, content shell branding | nothing to take: Thoron's .65 series already builds; any of these Chromium .65 also needs is in it |
| Moved code (Android extension UI from `developer-crx-installation.patch` to the Android patches; ChromeOS-only icons) | developer CRX installation, disable Thorium icons | nothing to take: Thoron ships neither Android nor ChromeOS |
| The removed lines of Chromium's policy template writer, reindented as Chromium reformatted that file | fix policy templates | nothing to take: a refresh, like the ones above |
| HEVC: HDR color spaces (BT.2020 with PQ or HLG) pass the color-space gate | enable HEVC ffmpeg decoding | take: a fix to which videos play |
| Rust's float contraction flag removed ("Clang-only; keep Rust's default semantics") | build config and SIMD | nothing to take: Thoron's .65 refresh had already emptied it (Chromium 158's Rust toolchain has no such option), so Rust code has its default semantics in both |
| The installer closes the running browser through Windows' Restart Manager: only processes whose program is exactly the installed browser's own file, the ones without a running parent first | mini installer (285 lines gained) | left: Thoron's installer already does this ([INSTALLER.md](../release/INSTALLER.md), section 1): it asks the running browser to end its session the way Windows does at sign-out and ends what still runs after 15 s (upstream: 5 s), and that path passed the Sandbox check of an update while Thoron ran; upstream's Restart Manager code is safe in scope but new and untested here |
| `keyboard_shortcuts.patch` withdrawn ("for redesign") | keyboard shortcuts | kept: Thoron's copy builds and works on .65; upstream withdrew it to redesign it, and its new form will be audited when it comes |

The 11 changes outside Thoron's series are Android, macOS, Arch, the AC3/E-AC3 decoders and GPC: nothing to take.

## 4. The new patches

| Patch | What it does | Verdict |
|---|---|---|
| `fix-extensions-menu-scrollbar.patch` | a scrollbar fix in the extensions menu | take |
| `context-menu-other-search-engines.patch` | search a selected text with another configured engine from the context menu | take: the engines are the person's own; nothing is asked of anyone until a search is chosen |
| `multi-column-bookmarks.patch` | bookmark menus in several columns, behind a flag | take: off by default |
| `windows-gdi-font-rendering.patch`, `windows-gdi-font-rendering-skia.patch` | text drawn with GDI so that hooks such as MacType can draw web content, behind a flag | **leave out**: with the flag on, renderers get win32k, may load non-system fonts and no longer require Microsoft-signed code, so that unsigned DLLs can be injected into them. That opt-in weakens the renderer sandbox too far for Thoron |
| (withdrawn) `enable-ctrl-tab-mru.patch` | not in Thoron's series | nothing to do |

## 5. Taken into the series

- The HEVC color-space check, in Thoron's copy of `enable-hevc-ffmpeg-decoding.patch` (the same lines as
  upstream's).
- `context-menu-other-search-engines.patch`, `multi-column-bookmarks.patch` and `fix-extensions-menu-scrollbar.patch`,
  each with its author in its header (Ho Cheung, upstream Thorium, BSD-3-Clause) and in the licence inventory
  (`docs/legal/PATCH_LICENSES.md`).
- The context menu's metrics numbers: upstream's two new commands take 175 and 176, which Thoron adblock's four
  menu items had; those move to 177 to 180 (they only have to be unique, and Thoron sends no metrics).

The series applies to Chromium 158.0.8127.65 (154 of 154, `tools/build/rebase_report.py`). The Windows build
passed the smoke test and the context-menu check of Thoron adblock (2026-11-23).

## 6. For the release notes

Lines a person can read; `release.py prepare` puts them into the notes.

- Built on Thorium's patch series as of 2026-11-20. Every change Thorium made after the version audited before
  (37 commits, 164 files) was checked by Thoron's audit tools and read by a person.
- Nothing hidden came in: no program files, no new update or tracking addresses, no keys or passwords.
- Taken from Thorium: HDR videos in HEVC (BT.2020 with PQ or HLG) play; a selected text can be searched with another
  of your search engines from the context menu; bookmark menus can show several columns (a flag, off by default);
  a scrollbar fix in the extensions menu.
- Left out: Thorium's GDI font rendering (text drawn by Windows' GDI, for tools such as MacType), because with it on,
  web pages run with a weaker sandbox.
