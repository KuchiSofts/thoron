# Privacy and security

Security and the safety of your data come first in Thoron. This page says what is off by default, which hosts
a fresh profile contacts and why, what protects you from harmful pages, how releases are signed, and how to
report a vulnerability.

## No telemetry

- Thoron sends no telemetry and no usage statistics.
- It sends no crash reports. When a process crashes, Chromium's crash handler writes a dump file on your PC,
  and that is all. The dump stays there; never attach one to a bug report, because it can hold passwords.
- The update check sends no identifier and no usage data, and not even the browser's version.
- Thoron adblock counts what it blocks in memory only. Nothing is stored or sent.

## Off by default

Compared with Thorium and Chromium as they come, Thoron turns these off:

- Google's RLZ tracking and the DRM storage ID (release build settings).
- The Google contacts a fresh profile does not need. A profile nobody signed in to Google with no longer
  contacts Google's optimization guide, the sign-in check, Google's time service or the search engine at the
  start.
- The New Tab page's Google bar and doodle, suggestions fetched ahead and the "AI Mode" question. They are
  asked for only while somebody is signed in to Google.
- Chromium's Gemini plumbing: its "Gemini in Chrome" component is not loaded and Settings has no Google AI
  page. The switch `Glic` brings it back.
- Google's on-device AI models. Their list is fetched only once on-device AI is switched on, and a page's
  language is found by the built-in detector, with no model downloaded for it.
- Client-side phishing detection, which needs a model from Google's optimization guide. Safe Browsing's lists
  and Thoron adblock's lists work as before.
- Thoron M-Notifier does not ask Gmail anything while nobody is signed in to Google in the profile.
- The first start no longer opens Thorium's website.

Widevine, the module some video sites need for protected content, is not bundled. When a site needs it, the
browser downloads it from Google, as Chromium does.

## What a fresh profile contacts

Every host a fresh Thoron profile contacts on its own is listed, request by request, with what asks for it,
when, and how to switch it off, in
[NETWORK.md](https://github.com/KuchiSofts/thoron/blob/main/docs/security/NETWORK.md). Hosts you reach by
browsing are not listed.

Every release is checked against that page: the release tools measure a fresh profile of the release's own
build for 240 seconds and refuse the release when it contacts a host the page does not name. Measured on
2026-11-21, a fresh profile contacted these 8 hosts:

| Host | Why |
|---|---|
| `update.googleapis.com`, `edgedl.me.gvt1.com` | Chromium's component updater: certificate revocations, the certificate transparency log list, file type rules for downloads and other components |
| `clients2.google.com`, `clients2.googleusercontent.com`, `chromewebstore.googleapis.com` | Only where other programs registered extensions for Google Chrome in the Windows registry: their update check, download and Web Store details. Those extensions stay disabled until you approve them |
| `ublockorigin.github.io`, `malware-filter.gitlab.io` | Thoron adblock's filter lists |

A release build also contacts:

- `github.com`, for the update check: three small files of the newest release, and the package when there is
  a newer one. GitHub redirects the downloads to `objects.githubusercontent.com` or
  `release-assets.githubusercontent.com`. A build made for testing has no release key, so it asks nothing.
- `github.com`, for a signed file of Thoron adblock's stand-in scripts, with the same filter list check.
- `mail.google.com`, only while you are signed in to Google in the profile, for Thoron M-Notifier. A mailbox
  you add by address and password is read from the server you named.

Windows itself may look up the name `wpad` on your local network, where it is set to detect a proxy
automatically (its default). No request is sent.

## Protection from harmful pages

- Thoron adblock's default lists include a list of sites that spread malware and a list of phishing pages.
  Such a page is not opened, and a page says why ([Ad blocking](Ad-blocking#pages-that-are-not-opened)). This
  layer is in every build.
- Google's Safe Browsing is the second layer. It needs a Google API key. With one, Google's phishing,
  malware, unwanted-software and billing test pages get the red warning, and test downloads are flagged. For
  pages it sends Google no address, only hash prefixes when a local list has a hit. For a downloaded program
  it does send the address.
- Without a Google API key, a build counts Safe Browsing as off, instead of a switch that protects nothing,
  and the browser asks again before a program is saved.

Thoron ships without Google API keys since 0.1.4 (roadmap item L.8), so Google's Safe Browsing is off and
a fresh profile no longer asks `safebrowsing.googleapis.com` for its lists (measured on 0.1.4). Thoron
adblock's phishing list stops listed hosts without contacting them, and since 0.1.5 (roadmap item S.18)
Thoron adblock's built-in rules also block Google's phishing and malware test pages without contacting
Google. The measurements and the choice are in
[SAFE_BROWSING.md](https://github.com/KuchiSofts/thoron/blob/main/docs/security/SAFE_BROWSING.md).

## Secure connections

From 0.1.9, the first release with it (roadmap item S.21), Thoron tries `https://` first for every `http://` address, and shows a
warning before it loads a page that has no secure version. **Continue to site** on the warning opens that
one site, and Thoron remembers the choice for it. The setting is at `chrome://settings/security`, under
**Always use secure connections** (on for public and private sites by default, on for public sites only, or off), and an update never changes a choice you made.
Step by step:
[Secure connections](https://github.com/KuchiSofts/thoron/blob/main/docs/user/SECURE_CONNECTIONS.md).

## The sandbox

Thoron keeps Chromium's sandbox, and checks it for every release.

- On Windows, renderers run at Untrusted integrity on restricted tokens with win32k lockdown, and the GPU
  process at Low integrity. The network service has no sandbox, by Chromium's design. A Windows release is
  refused without passing sandbox evidence from its own build.
- On Linux, `chrome://sandbox` reads "You are adequately sandboxed": PID and network namespaces and the
  seccomp-BPF layer. The `.deb` brings an AppArmor profile so that Ubuntu 23.10 and later let the sandbox use
  user namespaces. Thoron never runs without its sandbox.

Other settings that keep you safe:

- Flags that weaken security start with a warning on `chrome://flags`, and so does "Allow Third-Party
  Extension Downloads".
- Extra command-line flags are read only from Thoron's own `thoron-flags.conf`, never from Thorium's file.
- The inherited hidden pages `chrome://eggs` and `chrome://robot` are gone, and `chrome://authors` makes no
  network requests.

## Signed releases

Releases are published since 0.1.5, for Windows so far. How they are signed:

- Every release is built from a tagged commit, with build details in `BUILDINFO.json`.
- `SHA256SUMS`, the SHA-256 of every file in a release, is signed with minisign. You can check it yourself
  ([Verifying downloads](Verifying-downloads)).
- The update manifest is signed with Ed25519. The updater checks the signature before it reads anything,
  refuses older and expired manifests, and checks every file's SHA-256.
- The APT repository for Linux is signed with its own OpenPGP key, which apt trusts for that repository only.
- Thoron adblock's scriptlets and stand-ins are signed too, with their own key.
- Windows programs are not Authenticode-signed yet, so Windows warns about an unknown publisher. The release
  tools are ready for a code signing certificate.

### The release keys

Four keys sign what Thoron publishes. They were made on 2026-11-22 (UTC) on a system with no network, and
are kept in a backup encrypted with a passphrase, in two places. They are on the release computer only while
a release is signed.

| Key | Signs | Public half |
|---|---|---|
| Update manifests (Ed25519) | `update.json`, which the built-in updater trusts | Built into every release build |
| Thoron adblock's resources (Ed25519) | The blocker's scriptlets and stand-ins | Built into every release build |
| minisign (Ed25519) | `SHA256SUMS` of each release | `RWRDocGSocH5oNG44mARtklr1fwkUNQ5SaVcmWu0TCRkf196n/H6Wruf` |
| APT (OpenPGP, Ed25519) | The APT repository's index | Fingerprint `82F8C3647375F9842EECD9F74CA0C6EA3B45335B` |

All public halves are in
[docs/release/keys](https://github.com/KuchiSofts/thoron/tree/main/docs/release/keys). Nothing expires,
because an expiry date that passed would cut every installed copy off from its updates. A leak is announced at
once. What is done then, for each of the four keys, is in
[KEYS.md](https://github.com/KuchiSofts/thoron/blob/main/docs/release/KEYS.md).

## Upstream changes

Every change taken from upstream or Chromium passes an automatic audit first
([tools/audit](https://github.com/KuchiSofts/thoron/tree/main/tools/audit)). It looks for added binaries
(including programs disguised as images), submodule changes, network endpoints, download-and-run and
persistence code, and changes to security features. A person reviews every finding.

Security fixes from Chromium come first. The targets: a release within 7 days of a Chrome release that fixes
an actively exploited bug, and within 14 days of each new Chrome major version. How such a release is made
is in [SECURITY_RELEASES.md](https://github.com/KuchiSofts/thoron/blob/main/docs/security/SECURITY_RELEASES.md).
After the first release, only the latest release is supported.

What the updater, the import and the portable passphrase defend against, and what they do not, is in the
[threat model](https://github.com/KuchiSofts/thoron/blob/main/docs/security/THREAT_MODEL.md).

## Report a vulnerability

Please report it privately, never in a public issue, pull request or discussion.

1. Use GitHub's private reporting:
   [Report a vulnerability](https://github.com/KuchiSofts/thoron/security/advisories/new).
2. Include the affected Thoron version and operating system, the steps to reproduce, the impact and, if you
   have one, a proof of concept.
3. You get an answer within 72 hours, and updates while it is looked into.
4. Coordinated disclosure: up to 90 days to fix the issue before it is made public, or less once a fix has
   shipped. Reporters are credited in the advisory and the changelog, unless they prefer to stay anonymous.

| The problem is in | Report it to |
|---|---|
| Thoron's own code: updater, import, packaging, portable encryption, Thoron's patches | Thoron, as above |
| Chromium itself | The Chromium project, at https://issues.chromium.org (security template) |
| Upstream's patches | Thoron, as above. Thoron coordinates with the Thorium project |
| The uBlock Origin extension | Its authors, at https://github.com/gorhill/uBlock |

Details: [SECURITY.md](https://github.com/KuchiSofts/thoron/blob/main/SECURITY.md).
