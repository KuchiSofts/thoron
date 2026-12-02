# Questions and answers

## About Thoron

### Why another browser?

Thoron keeps what makes Thorium fast and adds a set of commitments that apply from its first release: every
release built from a tagged commit, signed update manifests and checksums, an updater that refuses anything
unsigned, altered or older, updates and imports that never touch your profile, no telemetry, security fixes on
a schedule, an audit of every upstream change, and credit for everyone it builds on. It also adds its own ad
blocker, mail notifier and import from other browsers. See [Home](Home#what-thoron-promises).

### Is Thoron the same as Thorium?

No. Thoron is an independent browser by KuchiSofts, based on Thorium and Chromium. It is not affiliated with
or endorsed by the Thorium project or Google. Thorium was created by Alexander Frick (Alex313031), and its
current day-to-day maintainer is Ho Cheung (gz83). Thoron builds on one pinned commit of Thorium's source and
credits everyone in [CREDITS.md](https://github.com/KuchiSofts/thoron/blob/main/CREDITS.md).

### Where does the name come from?

Thoron is the gas that thorium naturally turns into: a browser born from Thorium.

### Is there a release I can download?

Not yet. The first release will be Thoron 0.1.1 for Windows x64. What is left before it is at the top of the
[roadmap](https://github.com/KuchiSofts/thoron/blob/main/ROADMAP.md). Until then the packages exist only for
people who build Thoron themselves.

### What is the licence?

Thoron is open source. The code is BSD-3-Clause, as Thorium's. Some patches come from GPL-3.0
projects, and the programs that contain them are distributed under GPL-3.0 terms with the source in the
repository. The Thoron logo is CC BY 4.0. Details are in
[NOTICE](https://github.com/KuchiSofts/thoron/blob/main/NOTICE).

## Platforms

### Which platforms does it run on?

Windows 11 x64 comes first. Linux (Ubuntu 24.04 and newer, x64) and Windows on ARM64 follow once Windows
releases run smoothly. See [Install](Install#other-platforms).

### Does it run on Linux?

Yes. The `.deb` package (with a signed APT repository), the portable `.tar.xz` and a per-user install are built,
and their steps are followed on clean Ubuntu 24.04 and 26.04 test machines. They are released after Windows
([Install on Linux](Install-on-Linux)).

### Does it run on ARM64?

ARM64 builds exist for Windows (an installer and a portable package) and for Linux (a `.deb` and a portable
package). They are cross-compiled on an x64 machine and so far checked only statically and under emulation, so
they are labelled beta until people have tested them on real devices. If you have a Windows-on-ARM PC or an
ARM64 Linux device, the
[ARM beta checklist](https://github.com/KuchiSofts/thoron/blob/main/docs/qa/ARM_BETA_CHECKLIST.md) says what to
test and how to report it.

### My processor is old. Will Thoron run?

There are builds for x64 processors with AVX2 and for older ones with SSE4.2. A processor without SSE4.2 is too
old for Thoron. `ThoronSetup.exe` and the portable launcher pick or check the build for you
([Install](Install#which-build-fits-your-processor)).

## Privacy

### Does Thoron send telemetry?

No. It sends no telemetry, no usage statistics and no crash reports, and the update check carries no
identifier. Every host a fresh profile contacts by itself is listed, with the reason, on
[Privacy and security](Privacy-and-security#what-a-fresh-profile-contacts).

### Can I sign in to Google and use sync?

Signing in to Google in the browser, Chrome sync, translation and Google's Safe Browsing need Google API keys.
Whether the first release ships with keys of Thoron's own or without any is still open (roadmap item L.8).
Without keys, those features are off.

## Features

### Do my Chrome extensions work?

Yes. Thoron runs Chromium extensions from the Chrome Web Store. Manifest V2 extensions run too: uBlock Origin
was checked on the release build. Extensions you import from another browser arrive off, and you turn each one
on after you have seen the access it asks for.

### Do I still need uBlock Origin?

No. Thoron adblock is built in, on by default, and reads the same lists as uBlock Origin. A new profile no
longer gets uBlock Origin. A profile that has it keeps it, unchanged, and the shield's menu says when both run.
Your uBlock Origin settings come over with its own backup file ([Ad blocking](Ad-blocking#ublock-origin)).

### Does Thoron play protected video?

Widevine, which protected video needs, is not bundled. When a site needs it, the browser downloads it from
Google, as Chromium does.

### Which video and audio formats does it play?

H.264, H.265 (HEVC, also 10-bit), AV1, VP9 (also 10-bit) and VP8 video, in MP4 and WebM, with AAC, Opus,
Vorbis, MP3, FLAC and WAV audio, also as streams. Thoron's video check plays every one of them to its end, at
1080p and 4K and 60 frames a second, and counts the frames it drops
([results](https://github.com/KuchiSofts/thoron/blob/main/docs/qa/VIDEO.md)). Where the PC's graphics can, the
GPU decodes all of them except VP8.

### Does it work with a download manager such as Prism?

Yes. A download manager's browser extension talks to the program on your PC through native messaging: the
program registers a small helper under the registry key of each browser it knows. Thoron looks under its own
key first, then under Thorium's and Chromium's, then under Chrome's, so a program that registered for any of
these reaches it. [Prism Download Manager](https://github.com/FortoGraphy/prism-download-manager) registers for
Thorium and Chrome, among others.

1. Install Prism and start it once, so it registers its helper.
2. In Thoron, add Prism's extension from the Chrome Web Store (the link is in Prism's README).
3. Pin the extension's icon. Prism's extension then hands Prism the downloads you start in Thoron, as it does
   in Chrome.

If Prism says the browser is not connected, choose **Repair** in its browser settings and restart Thoron.

## Updates and data

### Will an update change my data?

No. An update only replaces the program. It never deletes, moves or changes your bookmarks, passwords, history,
tabs or extensions ([Updates](Updates)).

### Can I go back to the version before?

A portable copy can, with its updater's `--rollback` ([Updates](Updates#roll-back)). For an installed Thoron
there is no rollback, so copy your profile before you install a newer version by hand. Never put an older
version over a newer one: a profile a newer Chromium version has opened cannot be opened by an older one.

### Can I use it next to Thorium or Chrome?

Yes. Thoron has its own folder, program file, profile and registry key, and does not touch another browser.
Import copies and never moves, so the other browser keeps working.

### Why do my passwords not work on another PC?

A portable copy's passwords and sign-ins are locked to the Windows account that saved them. The passphrase lock
lets them open on any PC; it is built and tested, but not in a release yet ([Portable](Portable#the-passphrase-lock)).

## Help

### How do I report a bug?

Open an issue with the bug form in the [issues](https://github.com/KuchiSofts/thoron/issues). It asks for:

- what happened, and what you expected instead;
- the steps to reproduce it;
- your system: the operating system, x64 or ARM64, the Thoron version from `chrome://version`, and whether it
  is installed or portable;
- whether it also happens in a new profile: start Thoron with `--user-data-dir=<an empty folder>` and try
  again;
- whether it also happens in Chromium or upstream Thorium of the same version.

Never attach files from your real profile or a crash dump (`.dmp`): they can contain passwords, cookies and
history. Describe a crash in words. Check [Troubleshooting](Troubleshooting) first.

### Where do I report a security problem?

Privately, never in a public issue: through
[GitHub's private reporting](https://github.com/KuchiSofts/thoron/security/advisories/new). See
[Privacy and security](Privacy-and-security#report-a-vulnerability).

### Can I help?

Yes. Once ARM64 builds are published, reports from real devices are what removes their beta label (see
above). Code and docs follow
[CONTRIBUTING.md](https://github.com/KuchiSofts/thoron/blob/main/CONTRIBUTING.md), and
[Building from source](Building-from-source) shows how to build Thoron.
