# User guides

Step-by-step guides for people who use Thoron. Each guide says what works today and what comes later,
with the stage of the [roadmap](../../ROADMAP.md) that brings it (an ID such as P3.20).

Thoron targets Windows 11 only. [Download the latest x64 release](https://github.com/KuchiSofts/thoron/releases/latest).
The Windows 11 ARM64 beta has not been published yet.

| Guide | What it covers |
|---|---|
| [Install](INSTALL.md) | The portable package and the installer, which package fits your processor, moving a portable copy and USB drives, removing Thoron |
| [Import](IMPORT.md) | Bringing your profile, open tabs and passwords over from Thorium and Chrome, today with small command-line tools |
| [Updates and rollback](UPDATES.md) | How Thoron looks for updates, what the About page says, the update modes, updating and rolling back a portable copy |
| [Secure connections](SECURE_CONNECTIONS.md) | HTTPS by default: what the warning before an insecure page means, opening one site anyway, the setting (from 0.1.9) |
| [Portable passphrase](PORTABLE_PASSPHRASE.md) | Locking a portable copy's passwords and sign-ins with a passphrase, a recovery key and remembered PCs (in the Windows releases; its security review is still to come) |

## How the guides are tested

The Windows steps of [Install](INSTALL.md) (the installer, the portable package, removing both) and the
update mode of [Updates](UPDATES.md) are followed on a clean Windows for each build, clicks included:
`thoron-qa-sandbox sandbox-guides-check` runs them in Windows Sandbox and checks that each step shows what the
guide says. Sections 1 and 2 of [Import](IMPORT.md) (finding the browsers, bringing a whole Thorium profile
over, and each refusal: while Thorium runs, right after it closed, into a Thoron that has a profile) are
followed the same way by `thoron-qa-sandbox sandbox-import-guide-check`, with a Thorium profile made in the
Sandbox. What they cannot follow yet: downloading from GitHub and the minisign check of a published
release, the warning "Windows protected your PC" for a
downloaded file, and the sections of Import that need Chrome or Firefox installed.

## Archived Linux guide

Linux development is paused. [Install on Linux](INSTALL_LINUX.md) documents test packages for Ubuntu 24.04
and 26.04. No Linux release was published. In the original checks, `thoron-qa linux-package-check` verified
that the `.deb` kept profiles separate and left them intact on removal. `thoron-qa-linux linux-portable-check`
verified that moving the portable folder preserved its profile. WSL could not test the AppArmor steps.

## How to read the guides

- Commands are typed in Windows PowerShell (Windows Terminal opens it).
- `$env:LOCALAPPDATA` in a command is your account's local application folder; PowerShell fills it in for
  you. In the text it is written `%LOCALAPPDATA%`, which also opens that folder when you type it into File
  Explorer's address bar.
- `<folder>` stands for a folder you chose, and `<version>` for a version number, such as
  `159.0.8154.1300`. Type your own in their place, without the `<` and `>`.

More about Thoron: the [wiki](https://github.com/KuchiSofts/thoron/wiki) and the [README](../../README.md).
