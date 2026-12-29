# Building Thoron on Windows 11

This guide makes the Windows x64 AVX2 build of Thoron from a clean Windows 11 machine, from the source in this
repository. It started as the record of the first build, upstream's M156 (ROADMAP **P1.1**, **P1.3**, **P1.4**;
[section 10](#10-the-first-build-upstreams-m156)). It was then followed on a second, newly installed machine, to a
browser that passes the smoke test of section 9 (ROADMAP **P1.9**).

Work through the sections in order, in one PowerShell window from section 3 on.

## What you need

- Windows 11 x64 and administrator rights for the one-time installs.
- A local NTFS drive with at least 250 GB free. The build folder must not be inside a cloud-synced
  folder (Google Drive, OneDrive, Dropbox and so on), and its path must not contain spaces. The
  examples use `C:\thoron-build`; set `THORON_BUILD_ROOT` to use another folder.
- 32 GB of RAM at least; 64 GB is recommended.
- Git for Windows. Chromium's build runs Python (gn, grit and its scripts); depot_tools brings its own
  (step 3). Thoron's own tools are Rust programs; the few scripts of Chromium and of upstream that they
  start run with that same Python, or with the launcher `py` on a PC that has one. No Python has to be
  installed.
- Rust (rustup's stable toolchain), for Thoron's own build tools.
- Visual Studio 2026 (version 18.x) Community or higher, with:
  - the **Desktop development with C++** workload and its recommended components
    (`Microsoft.VisualStudio.Workload.NativeDesktop`);
  - C++ ATL and MFC (`Microsoft.VisualStudio.Component.VC.ATLMFC`);
  - for the Windows ARM64 build only: the MSVC ARM64 build tools
    (`Microsoft.VisualStudio.Component.VC.Tools.ARM64`, which bring the ARM64 runtime folder Chromium copies
    into the out folder) and ATL for ARM64 (`Microsoft.VisualStudio.Component.VC.ATL.ARM64`, which the
    DirectX shader compiler links).
- Windows SDK 10.0.28000 or newer, including **Debugging Tools for Windows** 10.0.26100.3323 or
  newer. The standalone SDK installer includes them.

The installers, each from its own maker:

| Installer | From |
|---|---|
| Git for Windows (64-bit) | <https://gitforwindows.org> |
| `rustup-init.exe` | <https://rustup.rs> |
| `winsdksetup.exe`, the "Installer" link of SDK 10.0.28000 | <https://learn.microsoft.com/windows/apps/windows-sdk/downloads> |
| `vs_community.exe` | <https://aka.ms/vs/18/stable/vs_community.exe> |

Check the signature of the Git and Microsoft installers before you run them:

```powershell
Get-AuthenticodeSignature .\vs_community.exe | Format-List Status, SignerCertificate
```

`Status` must be `Valid`, and the signer of the two Microsoft installers must be Microsoft Corporation.
`rustup-init.exe` is not signed; its page is served over HTTPS and lists its SHA-256.

## 1. Install the tools

Install Git for Windows with its defaults, then the Windows SDK and Visual Studio, and Rust last, because
`rustup-init.exe` looks for Visual Studio's linker (its default answer, the stable toolchain, is right).

Each installer shows one administrator prompt. For the ARM64 build, add
`--add Microsoft.VisualStudio.Component.VC.Tools.ARM64 --add Microsoft.VisualStudio.Component.VC.ATL.ARM64`
(to an installed Visual Studio: `vs_installer.exe modify --installPath <its folder> --add ...`), then run
`gn gen` again so that the build takes the new library paths.

```powershell
.\winsdksetup.exe /features + /quiet /norestart /ceip off
.\vs_community.exe --add Microsoft.VisualStudio.Workload.NativeDesktop `
    --add Microsoft.VisualStudio.Component.VC.ATLMFC --includeRecommended --passive --norestart --wait
```

To keep the system drive free, add `--installPath <folder>` to the Visual Studio command. An existing
Visual Studio 2022 can stay installed. Exit code 3010 means the install succeeded and Windows asks
for a restart; restart before the first build.

Check the result:

```powershell
& "${env:ProgramFiles(x86)}\Microsoft Visual Studio\Installer\vswhere.exe" -version "[18.0,19.0)" -property installationVersion
Test-Path "${env:ProgramFiles(x86)}\Windows Kits\10\Include\10.0.28000.0"
(Get-Item "${env:ProgramFiles(x86)}\Windows Kits\10\Debuggers\x64\cdb.exe").VersionInfo.ProductVersion
```

The first command must print a version starting with `18.`, the second `True`, and the third
10.0.26100.3323 or newer.

On a newly installed Windows, let Windows Update finish before the long steps: Settings, Windows Update, Check
for updates, install what it finds and restart until it finds nothing more. A new Windows fetches its updates in
the background and restarts for them by itself, also in the middle of a build.

## 2. Microsoft Defender

Keep real-time protection on. The build needs no antivirus exclusion.

One Attack Surface Reduction (ASR) rule can block the build: "Block executable files from running
unless they meet a prevalence, age, or trusted list criterion"
(`c1db55ab-c21a-4637-bb3f-a12568109d35`). depot_tools downloads tools that are new and unsigned, and
the build creates its own, so this rule stops them. The symptom is
`Failed to bootstrap or update CIPD client ... Access is denied`, with event 1121 in the
*Microsoft-Windows-Windows Defender/Operational* log.

Check the rule's mode (1 means block). No output means the rule is not set, which is how a fresh
Windows comes:

```powershell
$p = Get-MpPreference
$ids = @($p.AttackSurfaceReductionRules_Ids)
for ($i = 0; $i -lt $ids.Count; $i++) {
    if ($ids[$i] -eq 'c1db55ab-c21a-4637-bb3f-a12568109d35') { $p.AttackSurfaceReductionRules_Actions[$i] }
}
```

If it prints `1`, exclude only the build folder, and only from this one rule. Run this in an
administrator PowerShell:

```powershell
Add-MpPreference -AttackSurfaceReductionRules_RuleSpecificExclusions_Id c1db55ab-c21a-4637-bb3f-a12568109d35 `
    -AttackSurfaceReductionRules_RuleSpecificExclusions C:\thoron-build
```

Every other ASR rule, and antivirus scanning, stay active, including inside the build folder. Do not
switch the rule to audit mode or turn it off.

## 3. depot_tools and the build environment

Open a new PowerShell window, so that it finds Git and Rust. Open a normal one, not one started with "Run as
administrator": the release builds are made from a normal window, and the smoke test of section 9 cannot follow a
browser that was started from an administrator window. Get Thoron's source, not into the build folder and not into
a cloud-synced one:

```powershell
git clone https://github.com/KuchiSofts/thoron C:\thoron
cd C:\thoron
```

Thoron's own build tools are Rust programs in this repository (`crates/`). Build them once with Rust's own
toolchain (rustup, stable) and put them on the window's `PATH`; the steps below run them by name:

```powershell
cargo build --release --locked -p thoron-build -p thoron-identity -p thoron-audit -p thoron-browser-checks -p thoron-release
$env:PATH = "$PWD\target\release;$env:PATH"
```

`thoron-build win-env` prepares the current PowerShell window only; it changes nothing
machine-wide. A program cannot set the variables of the window that started it, so it prints the
PowerShell lines that do, and `Invoke-Expression` runs them. When it cannot make a folder or write
the git config, it prints nothing for the window and says why. It:

- sets `THORON_BUILD_ROOT` (default `C:\thoron-build`, or `--build-root <folder>`);
- moves `TEMP` and `TMP` into the build folder, to keep build files off the system drive;
- puts depot_tools first on `PATH`;
- uses the installed Visual Studio (`DEPOT_TOOLS_WIN_TOOLCHAIN=0`, `vs2026_install`);
- pins depot_tools (`DEPOT_TOOLS_UPDATE=0`), so that it changes only when you update it on purpose:
  one `gclient --version` with `$env:DEPOT_TOOLS_UPDATE = '1'`, as in its first run below;
- writes a build-only git config that includes your own (so your hooks still run) and adds the
  settings a Chromium checkout needs: `core.autocrlf=false`, `core.filemode=false`,
  `core.longpaths=true`, `core.preloadindex=true`, `core.fscache=true`.

```powershell
thoron-build win-env | Invoke-Expression
git clone https://chromium.googlesource.com/chromium/tools/depot_tools.git $env:THORON_BUILD_ROOT\depot_tools
$env:DEPOT_TOOLS_UPDATE = '1'
gclient --version
$env:DEPOT_TOOLS_UPDATE = '0'
Test-Path $env:THORON_BUILD_ROOT\depot_tools\python3_bin_reldir.txt
```

depot_tools downloads its own tools (the CIPD client and Python; Git is the one you installed) only on
a `gclient` run that may update it, so the pin is lifted for this first run and set again after it. The
run prints the `gclient` help text with exit code 0, and the last line must print `True`. Where it
prints `False`, `gn` stops later with `python3_bin_reldir.txt not found`: run the last four lines again.

All of this holds for that one window. In a window opened later (after a restart, or on another day), prepare it
again with these three lines, with the same `--build-root` if you gave one, and go on where you stopped:

```powershell
cd C:\thoron
$env:PATH = "$PWD\target\release;$env:PATH"
thoron-build win-env | Invoke-Expression
```

The variables of the old window (`$upstream`, `$outDir`, `$started`) are gone with it, so set the ones the next
command needs again. Section 8 can be run again from its first line: the build goes on from what is built, and a
finished one compiles nothing.

## 4. Preflight

```powershell
thoron-build pipeline preflight --root $env:THORON_BUILD_ROOT --need-gb 250
```

Expected: `preflight: OK`. It checks free space, cloud-synced paths and drives, and spaces in the
path.

## 5. Chromium source

[`source/UPSTREAM.json`](../../source/UPSTREAM.json) names the Chromium version Thoron is built on, today
`160.0.8195.80`. Create `<build root>\chromium160\.gclient` pinned to that version:

```python
solutions = [
  {
    "name": "src",
    "url": "https://chromium.googlesource.com/chromium/src.git@refs/tags/160.0.8195.80",
    "managed": False,
    "custom_deps": {},
    "custom_vars": {"checkout_pgo_profiles": True},
  },
]
target_os = ["win"]
```

Then, in the same `win-env` window:

```powershell
cd $env:THORON_BUILD_ROOT\chromium160
gclient sync --nohooks --no-history -D
gclient runhooks
Get-Content src\chrome\VERSION
```

`--no-history` fetches only the pinned revision of each repository, without git history, which
makes the download much smaller. `checkout_pgo_profiles` downloads Chromium's profile-guided
optimisation data, which the release build uses. `chrome\VERSION` must read `160.0.8195.80`.
On the reference machine the sync took 8 minutes, the hooks 2 minutes, and the tree is 27 GB.

Check that the toolchain works on unmodified Chromium:

```powershell
cd src
gn gen out\stock-check --args="is_debug=false is_component_build=false"
Remove-Item -Recurse -Force out\stock-check
cd C:\thoron
```

Expected: `Done. Made ... targets`.

## 6. Thoron's source on top

`source/` holds what Thoron adds to one commit of [gz83/thorium](https://github.com/gz83/thorium), named in
`source/UPSTREAM.json`. Get that commit by its id (one commit is all the build needs, and a clone would stop
having it if upstream rewrote its branches again), check the two against the tree hash on record, write the
build tree and put it on Chromium:

```powershell
$upstream = Get-Content source\UPSTREAM.json -Raw | ConvertFrom-Json
git init $env:THORON_BUILD_ROOT\upstream
git -C $env:THORON_BUILD_ROOT\upstream fetch --depth 1 $upstream.repository "+$($upstream.commit):refs/heads/pinned"
thoron-build source-tree verify --upstream $env:THORON_BUILD_ROOT\upstream --source source
thoron-build source-tree materialize --upstream $env:THORON_BUILD_ROOT\upstream `
    --source source --out $env:THORON_BUILD_ROOT\thoron-tree
thoron-build pipeline apply --tree $env:THORON_BUILD_ROOT\thoron-tree `
    --src $env:THORON_BUILD_ROOT\chromium160\src --profile avx2 `
    --log $env:THORON_BUILD_ROOT\logs\apply-win.log
```

Expected: `upstream overlay and patch series applied: 0 rejects`, in about a minute. The wrapper stops on any
rejected hunk and keeps the full log.

The upstream overlay includes Google's proprietary Widevine binaries, which upstream's setup copies
into the local checkout. Thoron never bundles or redistributes them (ROADMAP **P2.6**).

## 7. Thoron identity

`thoron-identity` makes the browser its own product: name, icons, program and installer file names, install and
profile folder, registry, app ID, ProgIDs, and COM class and interface IDs (ROADMAP **P2.19**). It stops without
changing anything if an expected spot is missing, and running it again changes nothing. Then the Rust crates of
Thoron adblock are fetched into the tree, and the build gets its version:

```powershell
thoron-identity --src $env:THORON_BUILD_ROOT\chromium160\src --dry-run
thoron-identity --src $env:THORON_BUILD_ROOT\chromium160\src
thoron-build rust-crates --src $env:THORON_BUILD_ROOT\chromium160\src
thoron-release version set --src $env:THORON_BUILD_ROOT\chromium160\src --rebuild 0
```

A release also gets Thoron's own version number, with `thoron-release version thoron`
([`SECURITY_RELEASES.md`](../security/SECURITY_RELEASES.md), step 8). A build for yourself does not need it.

What still carries Thorium's name on purpose, and how to check a finished build for the rest, is in
[`IDENTITY_LEFT.md`](IDENTITY_LEFT.md). For a tree without the inherited Linux installer patch, add
`--without-linux-installer`: the step leaves `chrome/installer/linux` as Chromium has it and still requires every
other change ([`M159_REBASE.md`](M159_REBASE.md)).

## 8. Build

The release configuration is upstream's `other\AVX2\win_AVX2_args.gn` with Thoron's privacy
choices applied by `thoron-build release-args` (no RLZ tracking library, no bundled Widevine,
no Google API keys in `args.gn`; every choice and its reason is in [`RELEASE_ARGS.md`](RELEASE_ARGS.md),
which also covers the keys upstream's patch compiles in, ROADMAP L.8).
Widevine itself stays enabled, and the browser downloads it from Google when a site needs it.
A release signed with Thoron's certificate adds `thoron_authenticode_command_file` to `args.gn`, so the
installer's archive step signs what it packs ([`docs/release/SIGNING.md`](../release/SIGNING.md)).

```powershell
cd $env:THORON_BUILD_ROOT\chromium160\src
$outDir = 'out\thoron-m160-avx2'
New-Item -ItemType Directory -Force $outDir | Out-Null
thoron-build release-args compose --platform win `
    --upstream $env:THORON_BUILD_ROOT\thoron-tree\other\AVX2\win_AVX2_args.gn `
    --source "gz83 a6b4ebfd other/AVX2/win_AVX2_args.gn" --out "$outDir\args.gn"
thoron-build release-args check --platform win --args "$outDir\args.gn"
gn gen $outDir
(Get-Process -Id $PID).PriorityClass = 'BelowNormal'
$started = [DateTimeOffset]::UtcNow.ToUnixTimeSeconds()
autoninja -j 12 -C $outDir chrome mini_installer thoron_launcher thoron_update_cli
$finished = [DateTimeOffset]::UtcNow.ToUnixTimeSeconds()
```

- The other variants, each in an out folder of its own: `other\SSE4.2\win64_SSE4.2_args.gn` for SSE4
  (`args_SSE4.2.gn` beside it is the Linux file) and `arm\win_ARM_args.gn` for ARM64.

- Priority: the build inherits the window's below-normal priority, so the PC stays usable.
- Parallel jobs: `-j 12` suits a 64 GB machine that also runs other heavy workloads such as WSL.
  Without `-j`, the build uses one job per CPU thread, which ran out of memory on the reference
  machine. If a build stops for any reason, run the same command again; it continues where it
  stopped. After a restart, prepare a new window first (the end of section 3) and run this section's
  commands from the top. `$started` is then the start of that last run, so the build record of section 9
  holds the time of that run only.
- Time: about 2 hours 35 minutes on the reference machine, with a 12 GB output folder
  ([`BUILD_BUDGET.md`](BUILD_BUDGET.md)).
- A reused output folder: after the version is raised, delete the `<build version>.manifest` files of older
  versions, `chrome.7z`, `thoron_launcher.exe` and `thoron_update.exe` from it before building. The launcher
  and the updater hold no version, so a build that finds nothing changed would leave the old files. The
  installer's file list takes every `*.*.*.*.manifest` it finds, and `thoron-release release prepare` refuses
  an installer or a browser folder with the manifest of another version, and a launcher or an updater that is
  older than `chrome/VERSION`.

The outputs are `thoron.exe`, `chrome.dll` and the installer `thoron_AVX2_mini_installer.exe`.
The installer installs no upstream-named file: the upstream updater's `thor_ver` marker, the upstream
icons and the content shell entries are left out, so nothing needs to be copied into the build
folder first. The prebuilt `pak_mingw*.exe` tools that upstream's setup copies into `out\thorium`
are not used either: they are unverified binaries (ROADMAP **L.6**) and the browser does not need
them.

**Installing Thoron next to Thorium.** `thoron_AVX2_mini_installer.exe --silent` installs Thoron
per user into `%LOCALAPPDATA%\Thoron` without asking, with its own folder, program file, registry
key, `App Paths` entry and ProgIDs, so Thorium is left exactly as it was and either one can be
uninstalled without affecting the other. To bring your Thorium profile over, close both browsers
and copy it with a verified copy (`cargo build --release -p thoron-import-profile` builds the program into
`target\release`):

```powershell
.\thoron-import-profile.exe --from "$env:LOCALAPPDATA\Thorium\User Data" --to "$env:LOCALAPPDATA\Thoron\User Data"
```

Then use Thoron and keep Thorium closed as a backup: two copies of a profile used online at the
same time can make sites sign one of them out, and both sync as the same device.

**Bringing the open tabs of another browser.** The whole-profile copy above already brings
Thorium's windows and tabs. From another browser of the Chromium family (Chrome, for example), the
open windows, tabs, tab groups and each tab's history can be copied into a Thoron profile that has
started once (`cargo build --release -p thoron-sessions` builds the program into `target\release`). Close
both browsers first; the other browser's files are only read:

```powershell
.\thoron-sessions.exe read --profile "$env:LOCALAPPDATA\Google\Chrome\User Data\Default"
.\thoron-sessions.exe import --from "$env:LOCALAPPDATA\Google\Chrome\User Data\Default" --to "$env:LOCALAPPDATA\Thoron\User Data\Default" --set-aside --restore-on-next-start
```

`read` prints what would come over, as JSON. `import` keeps Thoron's own last session in a folder
inside `Sessions` (`--set-aside`) and makes the next start of Thoron open the imported windows once
(`--restore-on-next-start`), without changing the start-up setting. The groups come over as
Thoron's own: their link to the other browser's saved groups is left out, because Thoron would
otherwise close a group it does not know. A minimized window opens as a normal one, as Thoron does
with its own session.

**Moving over an install made before the rename.** Thoron builds from before ROADMAP **P2.20**
installed `thorium.exe` and took over Thorium's `App Paths` entry. After installing a newer build
over such an install (with Thoron closed and backed up), run this once (the program is in a release's
tools file, `thoron-<version>-win-x64-tools.zip`; `cargo build --release -p thoron-exe-rename` builds it
into `target\release`):

```powershell
.\thoron-exe-rename.exe plan
.\thoron-exe-rename.exe apply --backup-dir "$env:USERPROFILE\ThoriumBackups\<date>_exe-rename"
```

The installer itself already updates Thoron's own shortcuts and registry entries. `plan` only shows
what is left to change. `apply` retargets any other shortcuts (desktop, Start menu, taskbar
pins, keeping their arguments), updates Thoron's own registry values, gives `App Paths\thorium.exe`
back to Thorium, and moves the old `thorium.exe` and the other Thorium-named leftovers into the
backup folder. It never touches `User Data` or Thorium. `thoron-exe-rename.exe restore --backup-dir
<same folder>` undoes it.

**Upgrading an existing Thorium.** A profile used by a newer version cannot be opened by an older
one, so going back means restoring a backup. Never skip these steps (ROADMAP **Q.7**):

1. Close the browser completely (no `thorium.exe` or `thoron.exe` left in Task Manager) and give it
   half a minute: it can still be writing to its profile for some seconds after its windows closed,
   and a backup taken in that moment is not a clean one.
2. Back up the whole `%LOCALAPPDATA%\Thorium` folder (program and `User Data`) and verify the copy.
3. Rehearse the update on a copy of the profile (`cargo build --release -p thoron-qa-portable` builds the
   program into `target\release`):

   ```powershell
   target\release\thoron-qa-portable.exe profile-rehearsal --browser <out dir>\thoron.exe `
       --user-data "$env:LOCALAPPDATA\Thorium\User Data" --work <private local folder> `
       --before-out <private local folder>\before.json
   ```

   The tool copies `User Data` to a new folder under the work folder, snapshots the copy
   (as `thoron-profile-check` does: counts only, nothing is decrypted), opens the copy with the new
   build **fully offline**, so it can neither sync nor make websites rotate your login cookies (which
   could sign out the real browser), lets it run for a minute, closes it the normal way, snapshots
   again and compares. A window with your tabs opens and closes by itself: do not use it. The last
   line must say that the new build kept everything. The copy is deleted whatever happened, and your
   real `User Data` is only read. A build that does not close when asked does not count as a pass.
   With `--browser-log <private local folder>\rehearsal.log` the new build also writes its own log
   there: kept when the rehearsal fails, to find out why (it names your pages, so it stays on your
   PC), and deleted when it passes.
4. Only then install over the real Thorium. The installer first asks "Do you want to install
   Thorium?".
5. When you have used the new version and closed it again, compare the real profile with the
   snapshot from before (`cargo build --release -p thoron-qa-checks` builds the program into
   `target\release`):
   `target\release\thoron-profile-check.exe snapshot "$env:LOCALAPPDATA\Thorium\User Data" --out after.json`,
   then `target\release\thoron-profile-check.exe compare before.json after.json` must report 1:1.

The tool refuses to start while the browser of that profile runs or the profile was written a moment
ago, or when the work folder is inside
the profile, inside a git repository or in a folder whose name looks cloud-synced. Tabs and tab
groups are compared for a profile that is set to continue where you left off. With any other setting
a start opens a new tab page and the earlier tabs are not expected back, so they are not compared;
with `--headless` (no window) they are not compared either. In both cases the tools say so. To look
at the copy yourself instead, copy
`User Data` by hand, take the two snapshots with `thoron-profile-check`, and open the copy with:

```powershell
& <out dir>\thoron.exe --user-data-dir="<copy>\User Data" --no-first-run --no-default-browser-check `
    --disable-sync --disable-background-networking --disable-component-update `
    --proxy-server=http://127.0.0.1:9 --proxy-bypass-list="<-loopback>" `
    --host-resolver-rules="MAP * ~NOTFOUND" --force-webrtc-ip-handling-policy=disable_non_proxied_udp
```

Keep backups, profile copies and snapshots only on a local drive that is not cloud-synced, never in
a cloud folder or in this repository, and delete the profile copy when you are done: it contains
your cookies and saved passwords.

## 9. Check the build

Write the build record before changing the tree or updating its compilers. Give `--src` the trusted
Chromium tree that built this variant and `--args` the `args.gn` in that build's out folder. `$started` and
`$finished` are the ones section 8 set; in a window opened later, run section 8's block again first (a finished
build compiles nothing and is through in a few minutes).

```powershell
cd C:\thoron
$src = "$env:THORON_BUILD_ROOT\chromium160\src"
$out = "$src\out\thoron-m160-avx2"
thoron-build pipeline buildinfo --root $env:THORON_BUILD_ROOT --src $src `
    --repo . --upstream-ref "gz83 a6b4ebfd" --variant win-x64-avx2 `
    --args $out\args.gn --started $started --finished $finished `
    --out $out\BUILDINFO.json
```

The command reads Visual Studio, MSVC and the Windows SDK from the include and library paths in
`environment.x64` beside `args.gn` (`environment.arm64` for ARM64). A custom Visual Studio install
folder must identify the version, for example `2022\Community` or `18\Community`. The command
stops if it cannot identify one toolchain. It never takes the compiler from the saved `PATH`. It reads
`args.gn` strictly, so give it the file `thoron-build release-args compose` wrote, and it refuses an
`args.gn` that sets `clang_base_path` or `rust_sysroot_absolute`, because the record names the tree's
own compilers.

It runs `clang-cl --version` and `rustc --version` from the tree's `third_party\llvm-build\Release+Asserts\bin`
and `third_party\rust-toolchain\bin` and reads `build\util\LASTCHANGE`. Check the record before
sharing it. Keep the environment file private.

Then run the smoke test. It starts the browser with a fresh, throwaway profile, always with the
sandbox on, and checks JavaScript, WebGL, H.264, HEVC, AV1 and JPEG XL, and that nothing crashed:

```powershell
thoron-browser-checks smoke --browser $out\thoron.exe --work $env:THORON_BUILD_ROOT\smoke\win `
    --jxl-sample $src\third_party\blink\web_tests\external\wpt\jpegxl\resources\3x3_srgb_lossless.jxl
```

Expected: `SMOKE: PASSED`. On a machine without a GPU for WebGL, see the note in [LINUX.md](LINUX.md) section 5.

Run it from a normal window. With User Account Control on, a browser started from an administrator window starts
itself again without administrator rights, and the process the smoke test started ends at once with exit code 0.
The smoke test then fails with `no smoke result in browser output` and `no renderer process found, so the sandbox
could not be checked`, and says that the window runs as administrator. Open a normal window, prepare it (the end
of section 3), set `$src` and `$out` again and run the smoke test there.

**The SSE4 build (P2.7)**, for processors without AVX, is upstream's `other\SSE4.2\win64_SSE4.2_args.gn` composed the
same way into its own out folder. `thoron-sandbox-sse4-sde-check` (`cargo build --release -p thoron-qa-checks`
builds it into `target\release`) runs it in Windows Sandbox with no network under Intel SDE emulating a Westmere
(SSE4.2, no AVX). SDE follows every child process and logs each
instruction the emulated processor lacks, one file per process; the AVX2 build is the control and must log some.
SDE is free for any use under the Intel Simplified Software License: download it from Intel's page, check its
SHA-256 there, and unpack it as data; it only runs inside the Sandbox.

```powershell
target\release\thoron-sandbox-sse4-sde-check.exe --sde <sde-external-...-win folder> `
    --sse4 <SSE4 out dir>\gen\chrome\installer\mini_installer\mini_installer\temp_installer_archive\Chrome-bin `
    --avx2 <AVX2 out dir>\gen\chrome\installer\mini_installer\mini_installer\temp_installer_archive\Chrome-bin
```

Expected: `WINDOWS SSE4 SDE CHECK: PASSED`. The SSE4 browser does not get to draw its page under SDE: SDE reports
an access fault outside the browser's modules in every child process, under a Haswell's emulation too, so the
fault is the emulator's. On Linux, QEMU's Westmere draws the page ([LINUX.md](LINUX.md)).

## Tool versions of the reference build

| Tool | Version |
|---|---|
| Chromium | 156.0.8078.28 |
| Visual Studio Community 2026 | 18.11.12328.437 (MSVC 14.51.36231) |
| Windows SDK | 10.0.28000.2526 |
| Debugging Tools for Windows (`cdb.exe`) | 10.0.28000.2526 |
| depot_tools | `289a37bda` (2026-11-06) |
| GN | 2578 (`510ec7992c30`) |
| Siso (build runner) | 1.6.3 |
| Clang (Chromium's) | 24.0.0git (`86922d51225d`) |
| Rust (Chromium's) | 1.100.0-nightly (`1edd55dcf`, 2026-09-09) |
| Python | 3.12.8 |
| Git for Windows | 2.51.1 |

Every build also writes `BUILDINFO.json` next to its output with the exact versions it used
(ROADMAP **P1.6**).

## 10. The first build: upstream's M156

Phase P1 reproduced upstream's own M156 before anything was changed (2026-11-07). It is kept here as the record;
the steps are those above with these differences:

- Chromium `156.0.8078.28` in `.gclient`, in the folder `chromium`.
- No `source/`: tag `M156.0.8078.28` of [gz83/thorium](https://github.com/gz83/thorium), commit `de9a1bc6`, as a
  local worktree of the Thoron clone, made in the `win-env` window so that the patches keep their LF line endings.
  Nothing from it is ever pushed.

  ```powershell
  git fetch --no-tags https://github.com/gz83/thorium.git refs/tags/M156.0.8078.28
  git worktree add --detach $env:THORON_BUILD_ROOT\upstream-M156 FETCH_HEAD
  ```

- With the `avx2` profile 149 of the 152 patches applied; the other 3 are only for the `sse2` and `raspi` profiles.
- `thoron-identity` changed about 610 files: 575 string and translation files, 24 icons, the install modes,
  `BRANDING` and the 12 build and installer files that name the program file. On a Chromium 158 tree that already
  carried the earlier identity, the step as of 2026-11-16 changed about 295 more (ROADMAP **B.3**).
- No `rust-crates` and no version step: both came later.
