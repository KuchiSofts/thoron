# Install

Thoron for Windows comes in two forms:

- Installed: `ThoronSetup.exe` or the full installer puts Thoron into your Windows account.
- Portable: one folder that you unpack and start. Nothing is installed, and your profile stays inside the
  folder. It has its own page, [Portable](Portable).

Thoron 0.1.10 for Windows 11 x64 is out. The quickest way in: [download `ThoronSetup.exe`](https://github.com/KuchiSofts/thoron/releases/latest/download/ThoronSetup.exe), run it,
and it installs the fastest build for your processor. Every other file is in the [latest release](https://github.com/KuchiSofts/thoron/releases/latest).
Linux has its own page, [Install on Linux](Install-on-Linux).

## Which build fits your processor

Every Windows package is made for one kind of processor, and its file name says which:

| In the file name | For |
|---|---|
| `win-x64-avx2` | x64 processors with AVX2. The faster build: try this one first |
| `win-x64-sse4` | Older x64 processors without AVX2. They need SSE4.2 at least |
| `win-arm64-armv8` | Windows on ARM64. Beta until it has been tested on real devices |

You do not have to know which one you need:

- `ThoronSetup.exe` picks the fastest build your x64 processor runs (AVX2, then SSE4); on Windows on ARM64,
  use `ThoronSetup-arm64.exe` once ARM64 beta builds are published.
- The portable launcher checks the processor before it starts anything, and says so when the package does
  not fit ([the launcher's messages](Troubleshooting#thoron-does-not-start)).
- An installed AVX2 build does not check. On a processor without AVX2 it stops at once, without a message.
  Install the SSE4 build there.

## ThoronSetup

`ThoronSetup.exe` is a small program that installs the newest release for Windows x64 (`ThoronSetup-arm64.exe`
for Windows on ARM64 once ARM64 beta builds are published). The same file serves every release, so one
download link stays valid.

1. Download `ThoronSetup.exe` from the newest [release](https://github.com/KuchiSofts/thoron/releases).
2. Check it ([Verifying downloads](Verifying-downloads)), then run it.

What it does, in order:

1. It fetches the signed update manifest of the newest release from GitHub, through Windows' own HTTP
   client: HTTPS only, no cookies, your system's proxy.
2. It checks the manifest the way the browser's updater does. A forged or expired manifest installs
   nothing.
3. It picks the fastest build your processor runs and downloads that release's full installer, with a small
   progress window.
4. It checks the download on the disk against the size and SHA-256 in the signed manifest. A changed
   installer is deleted and never run.
5. It runs the installer.

A processor that no build of the release runs on is told so. A release that needs a newer ThoronSetup than
yours asks you to download a new one.

Status: ThoronSetup is built and was checked on a clean Windows with test releases (a real installer
installed, then the next release over it; a changed installer and a forged manifest refused). Its own run,
signed with Thoron's real release key, comes with the first published release.

## The full installer

Every release also has the full installer, one for each processor variant, named
`thoron-<version>-<variant>-installer.exe`. It needs no network, so it also suits a PC that is offline.

1. Download the installer for your processor from the
   [releases page](https://github.com/KuchiSofts/thoron/releases).
2. Check it ([Verifying downloads](Verifying-downloads)).
3. Run it from a folder your account can write to, such as Downloads. It unpacks its files next to itself,
   and from a read-only folder it stops with code 109.
4. Windows may warn about an unknown publisher (see below).
5. The installer asks whether to install Thoron. Choose **Install** (Cancel is the default button). When it
   is done it says so: choose **OK**.

Run with `--silent`, it asks nothing and shows nothing.

## What gets installed

- Thoron is installed for your Windows account only, into `%LOCALAPPDATA%\Thoron`. No administrator rights
  are needed.
- The program is `%LOCALAPPDATA%\Thoron\Application\thoron.exe`, with the version in a folder next to it.
  Your profile is `%LOCALAPPDATA%\Thoron\User Data`.
- Thoron appears in Windows' list of installed apps as "Thoron", with Thoron's own version.
- A task in Task Scheduler looks for a newer release once a day with your own rights, so it never shows an
  administrator prompt ([Updates](Updates#the-daily-task)). Uninstalling Thoron removes it.
- At the first start a welcome page offers to import from your other browser and to make Thoron your
  default browser ([Import and default browser](Import-and-default-browser)).

Installing a newer version while Thoron runs leaves it running. The new program waits as `new_thoron.exe`
next to `thoron.exe` and takes its place when you close Thoron or start it next time.

## For every user of the PC

Someone with administrator rights can run the full installer with `--system-level`. Thoron then goes into
`C:\Program Files\Thoron`, and each user of the PC still has a profile of their own.

- Such a copy does not update itself, because the browser never asks for administrator rights. The About
  page says when a newer release is out, and someone with administrator rights installs it the same way.
- Installing over a running copy closes it, after asking it to save the tabs of every window and its data,
  as Windows does when you sign out. Thoron then starts on the new version with its tabs and profile.
- There is no daily update task for such a copy.

## Next to other browsers

Thoron installs next to Thorium and Chrome and leaves them as they are. It has its own folder, program
file, profile, registry key, file associations and COM interface IDs. Either one can be removed without
affecting the other. To bring your Thorium profile over, see
[Import and default browser](Import-and-default-browser#a-whole-thorium-profile).

## Windows warns about an unknown publisher

Thoron's programs are not Authenticode-signed yet: that needs a code signing certificate, and the release
tools are ready for one. Until then Windows SmartScreen may show "Windows protected your PC" for a
downloaded installer or launcher.

1. Check the download first ([Verifying downloads](Verifying-downloads)). If the check fails, delete the
   file.
2. When the check passed, choose **More info**, then **Run anyway**.

## Remove Thoron

1. Close Thoron.
2. To be safe, copy `%LOCALAPPDATA%\Thoron\User Data` somewhere first.
3. Open Windows **Settings**, then **Apps**, then **Installed apps**. Find Thoron, open its **...** menu and
   choose **Uninstall**.
4. Leave the box that also deletes your browsing data unticked. Your profile then stays in
   `%LOCALAPPDATA%\Thoron\User Data`. Tick it only if you want your profile gone.

The uninstaller removes the program, its entry in the list of apps and the daily update task. It keeps the
profile unless you tick that box, and it does not touch Thorium. This is checked on a clean Windows for
every build: install, first start, update and uninstall.

A portable copy is removed by deleting its folder ([Portable](Portable#remove-a-portable-copy)).

## Other platforms

| Platform | Status | Packages |
|---|---|---|
| Windows 11 x64 | First release | `ThoronSetup.exe`, full installer, portable `.zip` |
| Windows 11 ARM64 | Built; beta until tested on real devices | Installer, portable `.zip` |
| Ubuntu 24.04 and newer, x64 | Built and tested; after Windows | `.deb` through a signed APT repository, portable `.tar.xz` |
| Ubuntu, ARM64 | Built; checked under emulation only | `.deb`, portable `.tar.xz` |

People with a Windows-on-ARM PC or an ARM64 Linux device can help remove the beta label with the
[ARM beta checklist](https://github.com/KuchiSofts/thoron/blob/main/docs/qa/ARM_BETA_CHECKLIST.md).

The step-by-step guide, with every command: [INSTALL.md](https://github.com/KuchiSofts/thoron/blob/main/docs/user/INSTALL.md).
