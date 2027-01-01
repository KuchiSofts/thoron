# Test machines (ROADMAP Q.6)

Thoron is checked on machines that go back to a clean state in one step, so that every run starts from a PC
that never had Thoron.

## Windows 11 x64: Windows Sandbox

Windows Sandbox is a clean Windows at every start and is gone when it closes. The checks of `thoron-qa-sandbox`
write a configuration (networking off unless a check needs it, no GPU, one folder it may only read and one it writes its findings to)
and what runs at logon (a command of `thoron-qa-sandbox-inside`, the program they copy in, or a PowerShell
script for the checks not yet moved to it), start the Sandbox and read the findings back. They cover the
installer, the first start, updates while Thoron runs, ThoronSetup installing one release after another,
the portable package on exFAT and FAT32 drives, a portable copy's traces, policies, imports and the portable passphrase on a new PC. Run on 2026-12-21 on test-key builds: the cases of `sandbox-browser-update-check` beside the update (`--modes`: the update mode chosen on the About page, the next look and the daily task in each mode (the task run with `schtasks /Run /I`, as its run otherwise waits for a network), then the notice once the Sandbox's clock is moved 20 days, P3.26 and P3.32; `--every-user`: a copy installed for every user offered a critical release, P3.33), passed; the swaps of `sandbox-thoron-setup-check` between Setup's check of the installer and its launch, with the SHA-256 of the installer that then runs (P3.35), and its `--way-back` (P3.27), passed; with a file of B's version folder held open through the way back (`--hold-newer`), the daily task after it took the leftover folder for the installed version, which failed that run (P3.43). Since those runs the checks are stricter: a blocked look before the clock moves must give no notice, only what update.log gains after the move counts, a copy for every user must have its page read and no update folder in Program Files either, and the way back must remove a `DowngradeVersion` put there before it, from a key that holds the installer's `pv`, and `sandbox-thoron-setup-check` also runs ThoronSetup by hand while `next` holds the update lock (`locked`: exit 15 and `busy` in `update.log`) and once more after `next` finishes (`locked_free`: exit 4 `download_failed` with no `busy` line, P3.46). Run on 2026-12-22 on the next pair of test-key builds and passed: `--way-back --hold-newer` with the leftover folder no longer taken for a version (P3.43), `--metered` (P3.33) and the two browsers of `--portable`, which download a release once (P3.42). `--metered` needs a build made for tests as its older build: a switch of that build alone says that the network is metered, as no Windows setting made Windows Sandbox report it so. `--way-back --crashed-starts` (P3.30) needs one as its newer build, which a switch ends in a crash at start and which has the browser's own hand-off to Setup, not in Thoron 0.1.12: it passed on 2026-12-22, and an installed copy went back by itself after three such starts. The Setup built for tests ran there in place of the newer version's own, whose window and download the check does not show. Run on 2026-12-23 and passed: `--halt` (P3.29), and `--modes` and `--every-user` with the overdue notice in the app menu and on the About page (P3.44). Run the same day on three test-key builds of the code held for 0.1.13, two of Chromium 160 and one that calls itself 161, and passed: `sandbox-start-guard-check` (P3.30), `sandbox-profile-question-check` and `--crashed-starts --answer` with both answers (P3.52), and `sandbox-go-back-check` within one major version and across two (P3.27). The installed release that follows a way back (`--after`) has not run yet. `sandbox-browser-update-check --published` (P3.26, P3.27) passed on 2026-12-27 with the published 0.1.12 and 0.1.13: the last published release, installed by its own installer and set to Automatic on its About page, is updated to the newest release on GitHub by its daily task, then goes back from its About page, and the daily task after that leaves the newer release alone. It is the one case with the Sandbox's network on; the network stays off in every other case of that check and of `sandbox-thoron-setup-check`, and the Sandbox's clock is changed only inside it. Dialog buttons are found by their IDs, never by their words, because the
Sandbox shows the host's Windows language.

### What the build PC cannot test

Its processor has no user-mode hardware shadow stacks (CET; `IsUserCetAvailableInEnvironment` says no), and
the Sandbox has the host's processor. A program built with CET therefore runs here as if it had none. Turning
CET on for Chromium's three helpers that Chromium builds without it (ROADMAP S.20) waits for a PC with an Intel
processor of the 11th generation or newer, or an AMD Zen 3 or newer.

## Ubuntu 24.04 and 26.04 LTS x64: WSL test distributions

Two WSL distributions, `thoron-test-2404` and `thoron-test-2604`, made from Microsoft's store images of
Ubuntu 24.04 and 26.04 LTS. Each has a plain user `tester` who may use sudo, and nothing else installed. Right
after that a clean snapshot of each was exported. `thoron-qa wsl-test-vm` (`crates/qa`; `cargo build --release -p
thoron-qa` builds it into `target\release`):

```powershell
.\thoron-qa.exe wsl-test-vm list --root C:\thoron-build\vm
.\thoron-qa.exe wsl-test-vm restore --root C:\thoron-build\vm --name thoron-test-2404
.\thoron-qa.exe wsl-test-vm run --root C:\thoron-build\vm --name thoron-test-2604 -- <command>
```

`restore` removes the machine and imports its clean snapshot again: one step, about 15 seconds (measured
2026-11-20: a file written into the 26.04 machine was gone after it). The tool only ever touches distributions
whose name starts with `thoron-test-`; a person's own distributions are never named, stopped or changed.

Making them again on another PC:

```powershell
wsl --install Ubuntu-24.04 --name thoron-test-2404 --location C:\thoron-build\vm\thoron-test-2404 --no-launch
wsl --install Ubuntu-26.04 --name thoron-test-2604 --location C:\thoron-build\vm\thoron-test-2604 --no-launch
# as root in each: a user `tester` with sudo, made the default user in /etc/wsl.conf
wsl --export thoron-test-2404 C:\thoron-build\vm\clean\thoron-test-2404.tar
wsl --export thoron-test-2604 C:\thoron-build\vm\clean\thoron-test-2604.tar
```

**What they are not.** WSL has no AppArmor by default, so the AppArmor side of Chromium's Linux sandbox (Ubuntu's
rule for unprivileged user namespaces, P2.9 and S.5) is not what a desktop Ubuntu has; its desktop is WSLg
(Wayland and X11 windows, no GNOME or KDE session and no GNOME keyring unless one is installed for a test). A
check that needs those says so and still needs a full Ubuntu desktop.

**KDE's KWallet without a desktop.** A KDE session's wallet is made and opened at sign-in by KDE's PAM module,
which hands the wallet daemon a hash of the password (`pamOpen`). The KDE checks do the same over D-Bus with a
made-up hash, in a D-Bus session that says it is KDE's (`XDG_CURRENT_DESKTOP=KDE`), so the first-use dialog
never comes and the browsers choose KWallet by themselves. KWallet asks nothing when a program opens an open
wallet unless "Prompt on Open" is set (it is not by default). Since KWallet 6.24 the wallets live in `ksecretd`,
with `kwalletd6` in front of it; the login path goes to `ksecretd`, which must run before the wallet is made, or
the front sees no wallet and the browser waits on it. KWallet's programs run on a virtual display inside the
test machine (Xvfb), nothing on the PC's screen.

**Ubuntu's own kernel, with AppArmor.** For the AppArmor side, `thoron-qa-linux linux-apparmor-vm-check` boots
Ubuntu 24.04's own cloud image (from cloud-images.ubuntu.com, its `SHA256SUMS` checked with `gpgv` against
Ubuntu's cloud image key) in QEMU inside a test machine, with cloud-init doing the steps and the results coming
back on the VM's second serial port. This PC's WSL exposes no virtualisation to its machines (no `/dev/kvm`), so
QEMU emulates the processor: one run takes about 15 minutes. The kernel is Ubuntu's (6.8), AppArmor is on and
unprivileged user namespaces are restricted, as on the desktop; there is still no desktop session.

**Sharing the WSL machine.** Every WSL distribution runs in one virtual machine, so a test machine shares its
memory with whatever else runs in WSL on the PC. Each check's script marks its processes as the first the
kernel ends when memory runs out (`oom_score_adj` 1000), so a check never costs other work its processes.

**dpkg's lock (P2.36).** A machine just put back to its clean state may run Ubuntu's daily apt jobs (unattended
upgrades), which hold dpkg's lock; apt then stops at once ("Could not get lock /var/lib/dpkg/lock-frontend"). So
each check's script first stops those jobs (`systemctl stop apt-daily.timer apt-daily-upgrade.timer
apt-daily.service apt-daily-upgrade.service unattended-upgrades.service`, the same units on 24.04 and 26.04; a
running unattended upgrade is asked to stop, finishes the package it is on, and the stop waits for it), then
writes `DPkg::Lock::Timeout "600";` into apt's configuration (`/etc/apt/apt.conf.d/99thoron-check-lock-wait`), and
every `apt` and `apt-get` in the machine, those of the programs a check runs included, waits up to 10 minutes for
whatever still holds the lock (one helper, `waiting_for_dpkg_lock` in `crates/qa`, adds both to every script).
Before the stop, a check on 24.04 waited about 8 minutes of those 10 for an unattended upgrade, a margin that
shrinks as the clean snapshot ages; with it, an unattended upgrade that held the lock stopped within 60 s and left
nothing half installed. dpkg itself has no such wait, so the scripts install and remove packages
with `apt-get` only, never `dpkg -r`; dpkg's queries (`dpkg -L`, `dpkg-query`) and `dpkg --add-architecture` take no
lock. One lock is not covered: `apt-get update` takes the package lists' own lock, and apt does not wait for that
one.

**Nothing left on the PC.** When a test machine runs, WSLg makes a folder for its desktop apps in the person's
Start menu (`Programs\thoron-test-2404`). Putting a machine back (`restore`) takes that folder away: only for a
test machine's name, only its shortcuts (`.lnk`, never one reached through a link), and the folder itself once it
is empty. The Start menu folders of other distributions are never touched.

The checks that use them, each from Windows, each putting the machines back to their clean state first
(`thoron-qa linux-package-check`, and the commands of `thoron-qa-linux`, `crates/qa-linux`). Inside a machine they
run the Linux build of the same programs (`thoron-qa`, `thoron-qa-linux`, `thoron-profile-check`,
`thoron-import-profile`), which each check copies in from `--linux-tools`: the target folder of a build of the
workspace for Linux (`cargo build --release -p thoron-qa -p thoron-qa-linux -p thoron-qa-checks -p
thoron-import-profile`, on Linux or in a WSL distribution of its own, never in a test machine). Build them from the
commit of the program that runs the check on Windows: the two are halves of one check, and a check copies them in
without comparing them with itself.

| Check | What it proves |
|---|---|
| `thoron-qa linux-package-check` | the `.deb` installs with apt; no file named after Thorium, no Widevine; upstream's `thorium-browser` installs beside it and both open with their own profile; `chrome://sandbox` is on (its text is kept as evidence); lintian finds no error; an upgrade keeps the profile byte for byte; with `--online` Widevine comes when asked; with `--netlog` the hosts a fresh profile contacts (P2.4, P2.6, P2.9, P2.21, S.5, S.10) |
| `thoron-qa-linux linux-dark-mode-check` | Thoron follows the desktop's light and dark style while it runs, through the XDG desktop portal (P2.22) |
| `thoron-qa-linux linux-apparmor-vm-check` | on Ubuntu's own kernel with AppArmor: the `.deb`'s profile is loaded and its `chrome://sandbox` is on; the portable copy without a profile says so and refuses to run without its sandbox; with the README's profile it is sandboxed (S.5, D.2) |
| `thoron-qa-linux linux-apt-repo-check` | Thoron's signed APT repository with apt: update, install, an upgrade that keeps the SSE4.2 package, and a changed, foreign-key, expired or mismatched index refused (P2.10) |
| `thoron-qa-linux linux-browser-update-check` | a portable copy, and a per-user install from its About page or its timer, updates itself through a stand-in for github.com with a manifest signed with the update test key, or with the key of `--manifest-key` (a release build trusts only the release key), one relaunch, the profile 1:1 (P3.23, P3.29); the manifest names the package under the variant the package tells itself, so an SSE4 package is checked as an SSE4 one (the check has not been run on an ARM64 package); with `--previous` the copy is the last release's and updates to this build's package itself, the program that runs afterwards must be that package's own by its SHA-256, and `--evidence` writes the run down; with `--badge` the `.deb` copy installed with apt, in a window on a virtual display inside the machine (Xvfb): its About page makes it look, the app menu's button says "Update" and its menu names the release or, after 14 days without a look that worked, the overdue notice (P3.44; the button read and pressed through UI DevTools, the open menu read from the window's accessibility tree on chrome://accessibility), and nothing is installed (P3.33); with `--two-at-once` two browsers of one portable copy look at once, one installs, the other must find the update busy, then opens its About page again and finds its version already current, and the copy ends with one whole update, the same files byte for byte (P3.36); with `--crashed-starts` a version that crashes at start is left by itself and the release after it installs (P3.30); with `--profile-question` it asks first across a major version (P3.52); with `--go-back` the About page takes a copy back (P3.27); these three and the overdue notice of `--badge` passed on Ubuntu 24.04 and 26.04 on 2026-12-23, on a test build of the code held for 0.1.13 |
| `thoron-qa-linux linux-portable-lock-check` | the Linux portable copy locked with a passphrase: the launcher's question, the values encrypted again, recovery key, remember this PC, change, removal (P4.9) |
| `thoron-qa-linux linux-portable-lock-edges-check` | the same copy when something goes wrong: the browser killed just before and just after the key file goes, Local State that cannot be written, something beside the key file that cannot be deleted, a Local State written late by a browser that was still closing, linked or damaged files, values its key does not open, and no passphrase in the launcher's memory (P4.9) |
| `thoron-qa-linux linux-keyring-check` | with GNOME's keyring, and with `--desktop kde` with KDE's KWallet (6 on Ubuntu 26.04, 5 on 24.04): a password Thorium saved is readable in Thoron after the profile is copied, Thoron's own survive a restart, all encrypted with the keyring's key, which both share (P3.16, P5.8) |
| `thoron-qa-linux linux-settings-import-check` | Settings' import from Thorium on Linux: bookmarks, history, both kinds of saved password and a cookie come over, the report counts them, Thorium's files are untouched; with GNOME's keyring, and with `--desktop kde` with KDE's KWallet (6 on 26.04, 5 on 24.04) (P3.14) |
