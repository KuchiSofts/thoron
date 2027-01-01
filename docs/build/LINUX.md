# Building Thoron on Linux (Ubuntu 24.04, in WSL2 or native)

> **Scope as of 2027-01-01.** Thoron targets only Windows 11 on x64 and ARM64. Linux work is frozen.
> This guide records the earlier Ubuntu builds. Linux CI still checks the project tools.

This guide makes the Linux x64 AVX2 build of Thoron from the source in this repository. It was followed on the
reference machine in a dedicated Ubuntu 24.04 WSL2 distro, first for upstream's M156 (ROADMAP **P1.2**, **P1.5**)
and again for each Chromium since; sections 3 and 4 hold the steps of the build on 160.0.8195.80. On a native Ubuntu 24.04
machine, skip the WSL parts.

## What you need

- Ubuntu 24.04 LTS (x64), at least 200 GB free on its disk, 32 GB of RAM at least (the release
  build used 16 parallel jobs within 44 GB).
- Git and Python 3 (both come with Ubuntu). Python is for Chromium's own build (gn, grit and its scripts);
  Thoron's own tools are Rust programs and need none.

## 1. A dedicated WSL distro (Windows only)

Keep the build away from any distro you already use:

```powershell
wsl --install -d Ubuntu-24.04 --location C:\thoron-build\wsl\Ubuntu-24.04 --no-launch
wsl -d Ubuntu-24.04 -u root -- useradd -m -s /bin/bash thoron
```

In the distro's `/etc/wsl.conf`, make `thoron` the default user and keep the Windows `PATH` out of
Linux, which would otherwise confuse the build:

```ini
[user]
default=thoron

[interop]
appendWindowsPath=false
```

The `thoron` user has no password and no `sudo`; the one step that needs root is run with
`wsl -d Ubuntu-24.04 -u root`.

WSL limits its memory (24 GB on the reference machine). For the build, raise it only while
building, with a byte-exact backup of `.wslconfig` (`thoron-build wslconfig`, built as in
[`WINDOWS.md`](WINDOWS.md), section 3), then restore it:

```powershell
thoron-build wslconfig raise                     # prints the backup file name (see BUILD_BUDGET for values)
wsl --shutdown                                   # stops every WSL distro briefly
# ... build ...
thoron-build wslconfig restore <backup file>
wsl --shutdown
```

## 2. depot_tools and the Chromium source

As `thoron`, in `~/thoron-build`:

```bash
export DEPOT_TOOLS_UPDATE=0 PATH="$HOME/thoron-build/depot_tools:$PATH"
git clone https://chromium.googlesource.com/chromium/tools/depot_tools.git ~/thoron-build/depot_tools
~/thoron-build/depot_tools/ensure_bootstrap
mkdir -p ~/thoron-build/chromium160 && cd ~/thoron-build/chromium160
```

Create `.gclient` exactly as for Windows ([`WINDOWS.md`](WINDOWS.md#5-chromium-source)), but with
`target_os = ["linux"]`, then:

```bash
gclient sync --nohooks --no-history -D
```

The sync took 11 minutes on the reference machine (31 GB). Then install Chromium's build
dependencies as root, and run the hooks and the arm64 sysroot as `thoron`:

```bash
sudo ./src/build/install-build-deps.sh --no-prompt --no-chromeos-fonts      # as root in WSL: no sudo
gclient runhooks
src/build/linux/sysroot_scripts/install-sysroot.py --arch=arm64
```

Check that the toolchain works on unmodified Chromium, for both architectures:

```bash
cd src
gn gen out/stock-check-x64 --args='is_debug=false is_component_build=false target_cpu="x64"'
gn gen out/stock-check-arm64 --args='is_debug=false is_component_build=false target_cpu="arm64"'
```

## 3. Thoron's source on top

Upstream's source is the one commit that `source/UPSTREAM.json` names. It is fetched by its id: one commit is all
the build needs, and a clone would stop having it if upstream rewrote its branches again. Get Thoron's source and
that commit into the Linux file system, and
build Thoron's own tools there, Rust programs of this repository (rustup's stable Rust and `build-essential` for
its linker):

```bash
git clone https://github.com/KuchiSofts/thoron ~/thoron
cd ~/thoron
repository=$(grep -o '"repository": *"[^"]*"' source/UPSTREAM.json | cut -d'"' -f4)
commit=$(grep -o '"commit": *"[0-9a-f]*"' source/UPSTREAM.json | cut -d'"' -f4)
git init ~/thoron-build/upstream
git -C ~/thoron-build/upstream fetch --depth 1 "$repository" "+$commit:refs/heads/pinned"
cargo build --release --locked -p thoron-build -p thoron-identity -p thoron-browser-checks -p thoron-release
export PATH="$PWD/target/release:$PATH"
```

Then the same steps as on Windows ([`WINDOWS.md`](WINDOWS.md), sections 6 and 7, say what each one does): the
build tree from `source/`, the patches, Thoron's identity, the Rust crates and the version:

```bash
SRC=~/thoron-build/chromium160/src
thoron-build source-tree verify --upstream ~/thoron-build/upstream --source source
thoron-build source-tree materialize --upstream ~/thoron-build/upstream --source source \
    --out ~/thoron-build/thoron-tree
thoron-build pipeline apply --tree ~/thoron-build/thoron-tree --src $SRC --profile avx2 \
    --log ~/thoron-build/logs/apply-linux.log
thoron-identity --src $SRC
thoron-build rust-crates --src $SRC
thoron-release version set --src $SRC --rebuild 0
```

Expected: `upstream overlay and patch series applied: 0 rejects`. Some upstream files are stored with Windows
line endings; that is how upstream ships them, so do not convert them.

## 4. Build

The release configuration is upstream's `other/AVX2/AVX2_args.gn` with Thoron's privacy choices
applied by `thoron-build release-args` (see [`RELEASE_ARGS.md`](RELEASE_ARGS.md); Widevine is
downloaded from Google at runtime instead of being bundled). `chrome/installer/linux:stable_deb` is the package:

```bash
cd $SRC
OUT=out/thoron-m160-avx2
mkdir -p $OUT
thoron-build release-args compose --platform linux --upstream ~/thoron-build/thoron-tree/other/AVX2/AVX2_args.gn \
    --source "gz83 a6b4ebfd other/AVX2/AVX2_args.gn" --out $OUT/args.gn
thoron-build release-args check --platform linux --args $OUT/args.gn
gn gen $OUT
thoron-build pipeline preflight --root ~/thoron-build --need-gb 100 --require-wsl-memory-gb 40   # the last only in WSL
autoninja -j 16 -C $OUT chrome chrome/installer/linux:stable_deb components/thoron_update:thoron_update_cli
```

On the reference machine the build took about 2 hours 37 minutes (9.6 GB output). Raise WSL's
memory only for the build: 36 GB with 32 GB of swap and `autoMemoryReclaim=dropCache` kept Windows
responsive with 10 jobs (see [`BUILD_BUDGET.md`](BUILD_BUDGET.md)). If GitHub cannot be reached,
the step that downloads the bundled uBlock Origin package fails; it accepts a copy placed in
`out/<dir>/gen/chrome/browser/resources/ublock_origin/` only if its SHA-256 matches the pinned value.

## 5. Check the build

Write `BUILDINFO.json` with `thoron-build pipeline buildinfo` as in [the Windows guide](WINDOWS.md#9-check-the-build),
using this build's paths and Linux variant. On Linux the command runs `clang --version` and `rustc --version`
from the trusted Chromium tree and reads `build/util/LASTCHANGE`. It skips the Windows tool versions.

Run the smoke test with a fresh profile. On Linux it proves the sandbox from `/proc`: every renderer
must run under a seccomp-BPF filter and in its own PID namespace.

```bash
thoron-browser-checks smoke --browser $OUT/thoron --work ~/thoron-build/smoke/linux \
    --jxl-sample third_party/blink/web_tests/external/wpt/jpegxl/resources/3x3_srgb_lossless.jxl
```

Expected: `SMOKE: PASSED`. Without a GPU for WebGL (headless in WSL), Chromium 159 does not fall back to
software rendering by itself, and Thoron keeps that: the smoke test then opens its page once more with
`--enable-unsafe-swiftshader` and reports `webgl_software_only`. On the reference build the renderer ran with `Seccomp: 2` in its own PID
namespace. The build also starts in a normal window under WSLg.

Never start a test build with `--no-sandbox`. (The exceptions are the emulated smoke tests below, ARM64 and SSE4, which run under QEMU's
user-mode emulation, where the sandbox cannot work, headless, on a throwaway profile and a local page.)

## 6. The builds so far, the package, the other processors, fuzzing

The 159 tree is `~/thoron-build/chromium159/src` (the 158 one, `~/thoron-build/chromium158/src`, is kept). It is
Chromium 159.0.8154.13 synced without history, with the patch series of this repository's `source/` and the
repository's tools put in from archives with LF line endings (`git -c core.autocrlf=false -c core.eol=lf
archive`), then the same steps as on Windows: the series, the identity step, the version, the Rust crates and
the release settings. On a shared WSL machine the build's own copy of `build/config/compiler/BUILD.gn` links
ThinLTO with `--thinlto-jobs=4` instead of `all` (the same output, less memory). The build with 6 jobs took
208 minutes. The program is `out/<dir>/thoron`; the commands below name the 158 out folders, the 159 ones are
`out/thoron-m159-<variant>`.

**Chromium 159.0.8154.34** (2026-11-26, Thoron 0.1.1, build 159.0.8154.3401) is `~/thoron-build/chromium159-34/src`,
made the same way: all 154 patches applied as they were, the build 210 minutes with 6 jobs, the smoke test passed.
Both archive options are needed: with `core.autocrlf=false` alone, the series worktree's own settings still
wrote CRLF into the archive, and the identity step then stopped on the launcher wrapper. A Linux tree takes that
wrapper from the processor profile (`other/thor_ver_linux/wrapper-avx2`), not from the packaging patch as the
Windows tree does. On clean Ubuntu 24.04 and 26.04 the `.deb` passed the package check (24.04's upgrade step
once failed to see the window and passed when run again); the About page shows its update line, asks github.com
and says "Based on Chromium" (`thoron-qa-linux linux-about-updater-check --expect-key`); and with manifests signed with the
release key a portable copy updated itself from its About page, and a per-user install through its daily timer,
to the next build with one relaunch and the profile 1:1 (`thoron-qa-linux linux-browser-update-check`).

**Chromium 160.0.8195.45** (2026-12-20) is `~/thoron-build/chromium160-45/src`: a test build of main as Thoron
0.1.12, build 160.0.8195.4501, that trusts the update test key and is not released, made the same way. On 160 the
Linux installer patch had been left out of the series, so this build first needed it ported
(`docs/build/M160_REBASE.md`); then all 158 patches applied and the identity step passed with the Linux installer.
The updater's and the portable key's unit tests ran first (33 minutes, 6 jobs), then `chrome`, the `.deb` and
`thoron_update` (197 minutes, 6 jobs, ThinLTO with 4 jobs). The smoke test passed, and the `.deb` holds the same
283 files as 159's, with the same dependencies. The profile wrappers have Chromium 160's two launcher fixes (no
`exec -a "$0"`, so a restart from inside the browser leaves no extra process, P2.35; such a restart does not run
the wrapper, so it keeps the flags of the first start, and `thoron-flags.conf` is read again only at the next
start from the menu or the command line), and the package's second
desktop file (`org.kuchisofts.Thoron.desktop`, named by the app ID for the desktop portal) is hidden from the menu
and names no file types or window class, so Thoron shows once in the menu and in "Open with" (P2.37).

**The package.** After `chrome`, `autoninja -C out/thoron-m158-avx2 chrome/installer/linux:stable_deb` makes
`thoron-browser_<version>_<variant>.deb` (`AVX2`, `SSE4.2` or `arm64`). Build with `-k 0` so that one failing
file does not hide the next.

**The portable package (P2.9, P3.12)** is made from that `.deb`: its files under `/opt/kuchisofts/thoron` go into
`ThoronPortable/Application/<version>/`, beside a shell launcher `thoron`, `variant` and `Application/current`
(the Windows package's layout), packed reproducibly into `thoron-<version>-<variant>-portable.tar.xz` by
`thoron-release`, the release program (`cargo build --release -p thoron-release` builds it into
`target/release`; it packs with the `xz` program of XZ Utils):

```bash
autoninja -C out/thoron-m158-avx2 components/thoron_update:thoron_update_cli   # the updater's command line
thoron-release portable-linux build --deb out/thoron-m158-avx2/thoron-browser_<version>_AVX2.deb \
    --variant linux-x64-avx2 --dist <folder> --updater out/thoron-m158-avx2/thoron_update
```

A release also gets `thoron-<version>-<variant>-update.zip`, the same version folder as a `.zip`, because the
browser's updater opens no `.tar.xz` (`thoron-release portable-linux update-zip --archive <the .tar.xz> --dist
<folder>`, which `thoron-release release` runs too; it checks that the `.zip` holds the `.tar.xz`'s files byte for byte, each
once and with its Unix mode);
the update manifest names it. `thoron-qa-linux linux-browser-update-check` updates a portable copy from its About
page, and a per-user install from its About page or through its daily timer's own command, on a clean Ubuntu
machine as a user without sudo: one relaunch, the profile 1:1 (`--per-user`, `--scheduled`, `--manifest-key`).
Its manifest names the package under the variant the package tells itself (its file `variant`), so an SSE4
package is checked as an SSE4 one; a package without that file is refused. The check has not been run on an ARM64
package: it starts the browser with its sandbox, which the emulation of the ARM64 smoke test below cannot give. A
release is asked for its evidence whatever the variant (below), so a Linux ARM64 release waits for a run on an
ARM64 machine.
With `--previous <the last release's portable .tar.xz>` the copy in the machine is the last release's and the offer
is the update `.zip` of `--archive` itself, with nothing renamed and no version raised (`--deb` is then the last
release's `.deb`, and `--archive` must be of the same variant and a higher version). After the relaunch the program
that runs must be the package's own, by its SHA-256, and `--evidence <file>` writes the run down, a failed one too.
`--evidence` without `--previous` writes down the build's own update: the copy in the machine is `--archive`
itself, the offer is the same package under the version after it, and `--deb` must be this build's own. It is the
one run in which this build is the copy that looks for a release and downloads it; in an update from the last
release, that release's copy does. `thoron-release release prepare` asks every Linux release for that file of the
build's own two runs: `--own-update-check` takes the plain one, `--own-per-user-update-check` the one with
`--per-user`. From a variant's second release on it asks for both runs with `--previous` too: `--update-check`
takes the plain one, `--per-user-update-check` the one with `--per-user` (`docs/security/SECURITY_RELEASES.md`,
step 13). The evidence names the updater of `--archive` too (`updater_sha256`), which the `.deb` does not hold:
`prepare` refuses a file whose package held another `thoron_update` than the one it packages, so the package and
the runs are made again after any build of the updater. With `--previous` or `--evidence` the check refuses a
package made without `--updater`.
The fix after a halted release is asked for both runs twice: from the last good release with these two options, and
from the halted release with `--halted-update-check` and `--halted-per-user-update-check` (the same file, "Halting a
bad release").
A build with the staged take-up (from Thoron 0.1.11) waits its turn first: the check gives the copy a share of 1
in its take-up record (`Update/take-up`), so the About page says it installs by itself within 48 hours and the
package is not asked for, and then presses Check again; the timer's run first ends by itself and installs
nothing, then runs again with a share of 0 (ROADMAP P3.38).
Two more runs of it: `--badge` installs the `.deb` with apt and starts it in a window on a virtual display
(Xvfb, inside the machine), opens its About page so that it looks at once, and reads the app menu: the button
must say "Update" and its menu name the release ("Thoron <version> is available"), while nothing is downloaded
and `dpkg --verify` finds the package as apt installed it (ROADMAP P3.33). The button is read and pressed through
UI DevTools (`--enable-ui-devtools`), and the open menu is read from the window's accessibility tree on
chrome://accessibility, both on 127.0.0.1 inside the machine. `--two-at-once` starts two browsers of one portable
copy (the launcher, and the version's own program with a second profile) and opens both About pages together:
one installs, the other finds the copy busy (`update.lock`; a run without `busy` in update.log fails), opens
its page again and asks for a relaunch: with a build newer than Thoron 0.1.11 without a second download, with an
older one after an install that finds the version current (exit 11) (ROADMAP P3.42); the copy ends with
one whole update, the next version's folder holding the same files byte for byte (ROADMAP P3.36). The stand-in
sends the `.zip` at about 30 MB a second, so the two looks meet. The copy's own view after the relaunch (its
About page up to date) is shown on Windows only, where two builds are used; here the next version is the same
build with its folder renamed.

The launcher sets `BREAKPAD_DUMP_LOCATION`, because Chromium on Linux otherwise keeps crash reports beside the
default profile (`~/.config/thoron`) whatever `--user-data-dir` says. `thoron-qa-linux linux-portable-check` checks the
package on a clean Ubuntu machine, the update of a moved copy to a newer version and back included.

**ARM64 (P2b.2)**, cross-compiled on the x64 machine with the Debian arm64 sysroot that `gclient sync` puts into
`build/linux/debian_bullseye_arm64-sysroot`. The arguments are upstream's `arm/raspi/raspi_args.gn` with
Thoron's decisions (its only tuning, `-mtune=cortex-a72`, changes no instruction: any ARMv8-A runs the result):

```bash
thoron-build release-args compose --platform linux --upstream <upstream>/arm/raspi/raspi_args.gn \
    --source "gz83 <commit> arm/raspi/raspi_args.gn" --out out/thoron-m158-arm64/args.gn
autoninja -C out/thoron-m158-arm64 chrome chrome/installer/linux:stable_deb
thoron-release elf-check --deb out/thoron-m158-arm64/thoron-browser_<version>_arm64.deb --variant linux-arm64
```

The smoke test (P2b.3) is `thoron-qa-linux linux-arm64-smoke-check`: on a clean x64 Ubuntu test machine it adds
Ubuntu's ARM64 libraries from the ports archive (`dpkg --add-architecture arm64`), installs `qemu-user` and the ARM64
`.deb` with apt, restarts the machine (QEMU's handling of the browser's ARM64 child processes works from the next
start on) and runs `qemu-aarch64 -L / /opt/kuchisofts/thoron/thoron --headless=new --no-zygote --no-sandbox
--user-data-dir=<throwaway> --dump-dom <a local page>`, which must print the page as its script changed it. The
build's sysroot cannot be used for this: its loader is a stub for linking only. `--single-process` stops on a
check of its own.

**SSE4 (P2.7)**, for processors without AVX: upstream's `other/SSE4.2/args_SSE4.2.gn` composed the same way into
`out/thoron-m158-sse4`. `thoron-qa-linux linux-sse4-smoke-check` installs its `.deb` on a clean test machine and runs
every process of it under QEMU's emulation of a processor without AVX (`qemu-x86_64 -cpu Westmere`): the browser
directly, its renderer, utility and GPU processes through Chromium's own launch prefixes (`--renderer-cmd-prefix`,
`--utility-cmd-prefix`, `--gpu-launcher`). An AVX instruction outside the code that picks one at run time would
stop it with an illegal instruction; the AVX2 package, run the same way as the control, must stop so.

**Fuzzing (S.2, P4.9, P3.22).** libFuzzer with AddressSanitizer, in its own out folder (`is_asan = true`,
`use_libfuzzer = true`, `dcheck_always_on = true`, `treat_warnings_as_errors = false`, a release and static build):
`thoron_update_manifest_fuzzer`, `thoron_update_delta_list_fuzzer`, `thoron_update_key_statement_fuzzer`,
`thoron_update_release_record_fuzzer`, `thoron_portable_key_file_fuzzer` and `thoron_open_tabs_fuzzer`, each started
from its seeds (`thoron-qa-mail update-fuzz seeds`; the golden session files of `tools/migrate/tests/data/sessions`)
with `-max_total_time`. On Windows the AddressSanitizer build of these targets stops in the build's own `protoc`,
so they run on Linux.

**The checks on clean Ubuntu machines** (`thoron-qa wsl-test-vm`, [`../qa/TEST_MACHINES.md`](../qa/TEST_MACHINES.md)):
`thoron-qa linux-package-check` (install, names, coexistence with upstream's package, `chrome://sandbox`, lintian,
upgrade; `--online` Widevine; `--netlog` the hosts a fresh profile contacts), and the commands of `thoron-qa-linux`:
`linux-portable-check`, `linux-dark-mode-check`, `linux-keyring-check`, `linux-settings-import-check` (Settings'
import from an installed Thorium, with GNOME's keyring), `linux-arm64-smoke-check` and `linux-sse4-smoke-check`. What
runs inside a machine is the Linux build of the same programs, which each check copies in from `--linux-tools`.

