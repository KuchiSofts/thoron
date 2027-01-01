# Building from source

What a release is built from is in the repository, and anyone can rebuild it and check it. This page sums up
how the source is laid out, what a build needs and how it is checked. The
[Windows 11 build guide](https://github.com/KuchiSofts/thoron/blob/main/docs/build/WINDOWS.md)
lists every command and its expected output.

## How the source is laid out

Thoron's changes to the browser are a patch series on top of Thorium's, which is itself a patch series on top
of Chromium. The repository holds only Thoron's part, in
[source/](https://github.com/KuchiSofts/thoron/tree/main/source):

| File | What it is |
|---|---|
| `UPSTREAM.json` | The upstream repository and the one commit Thoron builds on, the Chromium version, and the git tree hash of the finished build tree |
| `overlay/` | Every file Thoron adds or changes on top of that commit, byte for byte |
| `REMOVED.txt` | The upstream files Thoron leaves out |

Today `UPSTREAM.json` pins commit `a6b4ebfd` of [gz83/thorium](https://github.com/gz83/thorium) and Chromium
160.0.8195.80. Upstream's own files are not copied into the repository: the build fetches them at the pinned
commit.

To check the overlay, or to write the build tree:

```shell
git init upstream
git -C upstream fetch --depth 1 https://github.com/gz83/thorium <commit>
cargo run -q --release -p thoron-build -- source-tree verify --upstream upstream --source source
cargo run -q --release -p thoron-build -- source-tree materialize --upstream upstream --source source --out <new folder>
```

`<commit>` is the `commit` of `UPSTREAM.json`. It is fetched by its id: one commit is all the build needs, and a
clone would stop having it if upstream rewrote its branches again.

`verify` puts the overlay on the pinned commit and compares the tree hash with the one on record, so a
changed, missing or extra file is noticed. `materialize` writes the build tree that the build guides then
apply to Chromium.

Nothing of the series is withheld: every file a release is built from is in `source/`. Since Thoron 0.1.4
the series has no Google API keys (upstream's `thorium-default-api-keys.patch` is not used), and
`other/thorium-build-config-and-simd.patch` is the version without the 36 lines from an author who
publishes no licence.

Every patch names its origin, author and licence in its header. The inventory is in
[PATCH_LICENSES.md](https://github.com/KuchiSofts/thoron/blob/main/docs/legal/PATCH_LICENSES.md).

## What you need

### Windows

- Windows 11 x64, and administrator rights for the one-time installs.
- A local NTFS drive with at least 250 GB free. The build folder must not be in a cloud-synced folder, and its
  path must not contain spaces. The examples use `C:\thoron-build`.
- 32 GB of RAM at least; 64 GB is recommended.
- Git for Windows. Chromium's build runs Python (gn, grit and its scripts); depot_tools brings its own.
- Rust (rustup's stable toolchain), for Thoron's own tools.
- Visual Studio 2026 (version 18.x) Community or higher, with the Desktop development with C++ workload and
  C++ ATL and MFC. For the ARM64 build, also the MSVC ARM64 build tools and ATL for ARM64.
- Windows SDK 10.0.28000 or newer, with Debugging Tools for Windows.

Download installers only from Microsoft, and check each one's signature before you run it. Keep Microsoft
Defender's real-time protection on: the build needs no antivirus exclusion. One Attack Surface Reduction rule
can block the tools the build makes; the guide shows how to exclude only the build folder from that one rule.

### Linux

Linux development is paused. The [archived build guide](https://github.com/KuchiSofts/thoron/blob/main/docs/build/LINUX.md)
records the environment used for test packages.

- Ubuntu 24.04 LTS (x64), natively or in a dedicated WSL2 distro.
- At least 200 GB free and 32 GB of RAM.
- Git and Python 3, which come with Ubuntu. Python is for Chromium's own build; Thoron's tools need Rust
  (rustup's stable toolchain).

## The build, step by step

The Windows guide, in short:

1. Install Visual Studio and the Windows SDK.
2. Build Thoron's own build tools (Rust programs of this repository) and prepare the PowerShell
   window with `thoron-build win-env | Invoke-Expression`. It changes nothing machine-wide: it sets the
   build folder, moves `TEMP` into it, puts depot_tools first on `PATH` and pins depot_tools.
3. Get depot_tools, and run the preflight check (`thoron-build pipeline preflight`): free space, cloud-synced
   paths and spaces in the path.
4. Fetch the Chromium source with `gclient`, pinned to the release tag, without git history.
5. Write the build tree from `source/` and apply it to Chromium (`thoron-build source-tree materialize`, then
   `thoron-build pipeline apply`). It stops on any rejected
   hunk and keeps the full log.
6. Make the tree Thoron (`thoron-identity`): the name, icons, program and installer file names,
   install and profile folder, registry, app ID and COM IDs. It stops without changing anything if an expected
   spot is missing, and running it again changes nothing.
7. Compose the release settings with `thoron-build release-args`: upstream's arguments for the processor
   variant with Thoron's privacy choices (no RLZ tracking library, no bundled Widevine, no Google API keys in
   `args.gn`).
   Every choice and its reason is in
   [RELEASE_ARGS.md](https://github.com/KuchiSofts/thoron/blob/main/docs/build/RELEASE_ARGS.md).
8. Build with `autoninja`, at below-normal priority so the PC stays usable. If the build stops, run the same
   command again: it continues where it stopped.

The outputs are `thoron.exe`, `chrome.dll` and the installer `thoron_AVX2_mini_installer.exe`. On the reference
machine a Windows build took about 2 hours 35 minutes, with a 12 GB output folder. Measured times are in
[BUILD_BUDGET.md](https://github.com/KuchiSofts/thoron/blob/main/docs/build/BUILD_BUDGET.md).

In the archived Linux builds, `autoninja` built `chrome` and then the `.deb`
(`chrome/installer/linux:stable_deb`). A Linux build took about 2 hours 37 minutes on the reference machine.
The tool `thoron-release portable-linux` made the portable `.tar.xz` from the `.deb`.

### Other processors

- SSE4, for processors without AVX: upstream's SSE4.2 arguments, composed the same way into an out folder of its
  own. Intel SDE in Windows Sandbox checks the build on an emulated processor without AVX.
- Windows 11 ARM64 builds are cross-compiled on x64 with Visual Studio's ARM64 build tools. The
  architecture of each program and library is checked. Real-device tests are still needed before the
  beta label can be removed. The beta has not been published yet.

The archived Linux builds used QEMU for the SSE4 check and the Debian arm64 sysroot for cross-compilation.

## Checking the build

1. Write the build record, `BUILDINFO.json`, with `thoron-build pipeline buildinfo`. It holds the exact tool
   versions and no personal paths.
2. Run the smoke test, `thoron-browser-checks smoke`. It starts the browser with a fresh, throwaway profile, always with
   the sandbox on, and checks JavaScript, WebGL, H.264, HEVC, AV1 and JPEG XL, and that nothing crashed. It must
   print `SMOKE: PASSED`. Use a normal Windows terminal. A browser started from an administrator window
   restarts without those rights, and the smoke test cannot follow it. The Linux tests also checked
   `/proc` for a seccomp-BPF filter and a separate PID namespace for each renderer.

Never start a test build with `--no-sandbox`, and always give a test build its own `--user-data-dir`, never your
real profile. Before you install a new build over a profile you use, the guide's rehearsal
(`thoron-qa-portable profile-rehearsal`) opens a copy of that profile with the new build fully offline and compares it
before and after.

## The repository's own tools

The repository's tools are Rust programs in `crates/` (docs, audit, build, import, release, QA and more); they
need Rust (rustup's stable toolchain) and no Python of your own:

```shell
cargo test --workspace --locked                 # the tools' tests
cargo run -q -p thoron-docs -- check            # docs, links, house style
cargo run -q -p thoron-audit -- binary-policy   # no prebuilt or proprietary binaries
```

Contributions are welcome.
[CONTRIBUTING.md](https://github.com/KuchiSofts/thoron/blob/main/CONTRIBUTING.md) covers the commit style, the
definition of done, copyright and attribution, and the content standards. The original upstream build guides
are in the [Thorium repository](https://github.com/Alex313031/thorium/tree/main/docs).
