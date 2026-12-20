# Release build configuration (ROADMAP P2.17)

A Thoron release `args.gn` is upstream's args file for the platform
(`other/AVX2/win_AVX2_args.gn` on Windows, `other/AVX2/AVX2_args.gn` on Linux) with Thoron's
deliberate choices applied by [`thoron-build release-args`](../../crates/build-tools/src/release_args.rs).
The tool writes each reason as a `# Thoron:` comment on the line it sets, and `check` refuses an
args file that differs from these choices or carries Google API keys:

```powershell
thoron-build release-args compose --upstream <upstream>\other\AVX2\win_AVX2_args.gn `
    --platform win --source "gz83 <commit> other/AVX2/win_AVX2_args.gn" --out out\<dir>\args.gn
thoron-build release-args check --args out\<dir>\args.gn --platform win
```

Reviewed on 2026-11-09 against Chromium 158.0.8127.30 with upstream 156.0.8078.80
args, using the values GN resolves for the release output folder (`gn args <out> --list=<name>`).

## Set by Thoron

| Argument | Upstream | Thoron | Why |
|---|---|---|---|
| `enable_rlz` | `true` (Windows) | `false` | RLZ is Google's promotion-tracking library (install and first-search pings with a brand code). Chromium turns it on only for Google Chrome; no inherited patch needs it. |
| `enable_cdm_storage_id` | `true` (Windows) | `false` | Gives DRM modules a per-device storage ID. It needs a private key that only Google Chrome has; with the empty key upstream uses, the ID is always empty, so the setting only made the browser read the machine ID. Chromium turns it off for non-Google builds. |
| `bundle_widevine_cdm` | `true` | `false` | Google's proprietary Widevine module may not be redistributed. Chromium downloads it from Google's component updater when a site needs DRM (ROADMAP **P2.6**). |
| `thoron_update_public_key` | Thoron's (empty) | Thoron's update key | The built-in updater takes only an `update.json` this key signed. Empty in a build made for testing, which then asks for no update ([KEYS.md](../release/KEYS.md), section 1a). |
| `thoron_adblock_resources_public_key` | Thoron's (empty) | Thoron adblock's resources key | Only scriptlets and stand-ins this key signed replace the shipped ones; empty in a build made for testing, which then asks for none. |
| `use_official_google_api_keys` | not set | `false` | Never build with Google's official Chrome keys. (Keys compiled in by a patch are a separate matter, see below.) |
| `enable_downgrade_processing` | `true` (Windows, Linux) | `false` | With it on, the first start of an older Chromium major moves `User Data` aside as `*.CHROME_DELETE` and deletes it after a downgrade the installer marked (`DowngradeVersion`), and on a managed PC puts back a snapshot Chromium took at the major update instead. No start of Thoron moves, deletes or replaces a profile because of a version; Thoron's own way back decides (design doc section 7.6a, call 1; ROADMAP **P3.27**). Clear browsing data still removes the person's data from snapshots Chromium took before, and the installer never writes `DowngradeVersion` and deletes one it finds, whatever this flag says. Added 2026-12-20: an args file without it is refused, so the next release build runs `compose` again. |

## Kept from upstream, now checked

| Argument | Value | Why |
|---|---|---|
| `enable_widevine` | `true` | DRM video sites keep working; the module is only fetched on demand. |
| `enable_reporting` | `false` | Web pages cannot make the browser send Reporting API or Network Error Logging reports, a channel sites can use to observe users' networks. |
| `enable_hangout_services_extension` | `false` | No hidden component extension that gives Google Meet pages extra system information. |
| `disable_fieldtrial_testing_config` | `true` | No Google field-trial configuration is compiled in; features keep their coded defaults. |
| `google_api_key`, `google_default_client_id`, `google_default_client_secret` | not set | `check` refuses any non-empty value. |
| `symbol_level`, `v8_symbol_level`, `blink_symbol_level` | `0` | The Windows build still writes a `.pdb` per program with function names (no source lines), which `thoron-release release prepare` keeps beside the release folder for crash triage (`docs/qa/CRASH_TRIAGE.md`, section 7). |

## No Google API keys

`args.gn` sets no Google API keys, and since Thoron 0.1.4 no patch compiles any in. Upstream's
`thorium-default-api-keys.patch` compiled Google API keys and OAuth sign-in credentials into the browser
(found on 2026-11-09 by watching a fresh profile's traffic, `docs/security/NETWORK.md`); they belong to Google
and other projects. The owner decided on 2026-12-12 that Thoron ships without them (ROADMAP **L.8**), so the
patch is left out of the series. Without keys, Google sign-in and sync, Google's translation and Google's Safe
Browsing do not work; Safe Browsing then counts as off and Thoron adblock's phishing list protects instead
(`docs/security/SAFE_BROWSING.md`), and the warning bar about missing keys is not shown
(`disable-startup-warning-infobars.patch`).

## Chromium defaults reviewed and kept

These add no hidden contact in a Thoron build, or contact a server only when the user uses the
feature. Every endpoint will be listed in `docs/security/NETWORK.md` (ROADMAP **S.10**).

| Argument | Value | Note |
|---|---|---|
| `is_chrome_branded` | `false` | No Google Chrome-only code or services. |
| `build_with_internal_optimization_guide`, `enable_ml_internal` | `false` | Google's internal on-device models are not built in. |
| `enable_updater` | `false` | Google's updater is not built; Thoron has its own (ROADMAP **P3**). |
| `enable_service_discovery`, `enable_mdns` | `true` | Local network only: finding printers and Cast devices. |
| `safe_browsing_mode` | `1` | The Safe Browsing code is built, but without a Google API key it cannot query Google. Choosing a working Safe Browsing setup is ROADMAP **S.14**. |
| `enable_lens_desktop`, `enable_compose`, `enable_on_device_translation`, `enable_screen_ai_service` | `true` | Only when the user starts the feature; models or components come from Google's component updater. Reviewed again with S.10. |
| `enable_background_mode`, `enable_supervised_users`, `enable_remoting`, `enable_print_preview`, `enable_vr`, `enable_openxr` | `true` | No network contact of their own. |
| `enable_bound_session_credentials`, `enable_device_bound_sessions` | `true` | Security features: sign-in cookies bound to the device. |
