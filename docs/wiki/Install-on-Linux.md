# Install on Linux

Thoron for Linux runs on Ubuntu 24.04 and newer, and on other Debian-based systems. It comes in two forms:

- The `.deb` package installs Thoron for the whole computer, with a menu entry and the command
  `thoron-browser`. Installing it needs administrator rights (`sudo`).
- The portable package is one folder that you unpack and start. Nothing is installed, and your profile stays
  inside the folder. The same folder can also install Thoron for you alone, without `sudo`.

Linux is not released yet: the first release, 0.1.5, is for Windows, and Linux follows once the Windows updater
has carried one release to the next. The packages are built and their steps are followed on clean Ubuntu 24.04
and 26.04 test machines. Until a Linux release is out they exist only for people who build Thoron themselves
([Building from source](Building-from-source)).

## Which package fits your processor

| In the name | Runs on |
|---|---|
| `linux-x64-avx2` | Most x64 processors from 2013 on |
| `linux-x64-sse4` | Older x64 processors without AVX |
| `linux-arm64-armv8` | 64-bit ARM. Checked under emulation so far, not yet on an ARM64 PC |

To see whether your processor has AVX2, run `grep -m1 -o avx2 /proc/cpuinfo`. It prints `avx2` when it has.
The portable launcher checks this too, and starts nothing on a processor its package cannot run.

## Check the download

With `SHA256SUMS` and `SHA256SUMS.minisig` from the same release in the folder of your download:

```bash
sudo apt install minisign                                   # once
minisign -Vm SHA256SUMS -P RWRDocGSocH5oNG44mARtklr1fwkUNQ5SaVcmWu0TCRkf196n/H6Wruf
sha256sum --check --ignore-missing SHA256SUMS
```

minisign must answer `Signature and comment signature verified`, and `sha256sum` must print `OK` after your
file's name. Anything else: delete the files and do not install them. More in
[Verifying downloads](Verifying-downloads).

## The .deb package

```bash
sudo apt install ./thoron-<version>-linux-x64-avx2.deb
```

- The AVX2 and ARM64 builds are the package `thoron-browser`, the SSE4 build is `thoron-browser-sse4`. The
  two x64 packages exclude each other, so an update never swaps one for the other.
- The program goes to `/opt/kuchisofts/thoron`. Start it from the menu (**Thoron**) or with
  `thoron-browser`.
- Your profile is `~/.config/thoron`. It stays when you install a newer version and when you remove Thoron.
- Thoron installs beside upstream Thorium (`thorium-browser`), which keeps its own profile in
  `~/.config/thorium`. Neither touches the other's.
- Ubuntu 23.10 and later let only programs named in an AppArmor profile use the user namespaces the
  browser's sandbox needs. The package brings its own profile (`/etc/apparmor.d/thoron-browser`), so the
  sandbox works with nothing else to do.
- Saved passwords use your desktop's keyring under the name `Chromium Safe Storage`, the same as Thorium's,
  so a profile brought over from Thorium keeps its passwords readable.

To remove it: `sudo apt remove thoron-browser`. Your profile stays in `~/.config/thoron`. Delete that folder
yourself only if you want your bookmarks, passwords and history gone for good.

### Updates through apt

Thoron's APT repository is signed with Thoron's own OpenPGP key, and apt trusts it for this repository only. It goes live with the first release; until then the steps below have nothing to fetch.

Fingerprint of the repository's signing key: `82F8C3647375F9842EECD9F74CA0C6EA3B45335B`.

```bash
curl -fsSLo /tmp/thoron-archive-keyring.gpg https://github.com/KuchiSofts/thoron/releases/download/apt/thoron-archive-keyring.gpg
gpg --show-keys /tmp/thoron-archive-keyring.gpg   # the fingerprint must be the one above
sudo install -m 0644 /tmp/thoron-archive-keyring.gpg /usr/share/keyrings/thoron-archive-keyring.gpg
sudo tee /etc/apt/sources.list.d/thoron.sources > /dev/null <<'EOF'
Types: deb
URIs: https://github.com/KuchiSofts/thoron/releases/download/
Suites: apt/
Signed-By: /usr/share/keyrings/thoron-archive-keyring.gpg
EOF
sudo apt update
sudo apt install thoron-browser        # or thoron-browser-sse4 on an x64 processor without AVX2
```

apt then refuses an index that is not signed by that key, one that was changed, and one past its expiry
date, so an old index cannot be served again to hold back an update.

## The portable package

```bash
tar -xf thoron-<version>-linux-x64-avx2-portable.tar.xz
./ThoronPortable/thoron
```

- The profile is the folder's own `User Data`, and crash reports stay in the folder too. Nothing is written
  to `~/.config/thoron`.
- You can rename or move the folder. Thoron starts from it with the same profile. The folder's name may
  hold spaces and letters of any language.
- On Ubuntu 23.10 and later the launcher may say that this Linux lets only programs with an AppArmor profile
  use the sandbox. A portable copy has none, and Thoron never runs without its sandbox. An administrator can
  add a profile for the folder's program (the folder's `README.txt`, section "The sandbox", says how), or
  install the `.deb`, which brings its own.
- `chrome://thoron-portable` can lock the copy's saved passwords and cookies with a passphrase. The `thoron`
  file then asks for it at each start ([Portable](Portable#on-linux)).

A Linux portable copy updates itself: Thoron looks for a release while it runs (and when you open
**Settings > About Thoron**), downloads it beside the old version and asks you to relaunch. Your profile stays
as it is, and nothing asks for `sudo`. You can also unpack a newer package and move your old folder's
`User Data` into it, with Thoron closed.

## For this user only

The portable folder can install Thoron for you alone, without administrator rights:

```bash
./ThoronPortable/install-for-this-user
```

- The program goes to `~/.local/share/thoron`, with a menu entry (**Thoron**). Its profile is
  `~/.config/thoron`, as with the `.deb`.
- A systemd user timer (`thoron-update.timer`) starts Thoron once a day, with no window and a profile folder
  of its own, to look for an update while Thoron is closed. It puts a newer release in place, and the next
  start runs it with your profile as it was. While Thoron runs, it looks and updates as the portable copy
  does.
- On Ubuntu 23.10 and later an administrator must allow the sandbox once with an AppArmor profile, as for
  the portable copy. Thoron itself never asks for `sudo`.

To remove it: `~/.local/share/thoron/install-for-this-user --remove` takes away the program, the menu entry
and the timer. Your profile stays in `~/.config/thoron`.

## Bring your data over

Thoron's Settings import reads the other browsers in `~/.config` (Thorium, Chrome, Edge, Brave, Vivaldi,
Opera, Chromium), including saved passwords kept in GNOME's keyring or KDE's KWallet. See
[Import and default browser](Import-and-default-browser#on-linux).

The step-by-step guide: [INSTALL_LINUX.md](https://github.com/KuchiSofts/thoron/blob/main/docs/user/INSTALL_LINUX.md).
