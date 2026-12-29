# The tools in a release (ROADMAP R.2)

A release carries the small programs a person runs beside Thoron, beside the installer and the portable
package, one archive per platform and processor, so that nobody needs Rust to import a profile, open tabs or
Chrome's passwords ([IMPORT.md](../user/IMPORT.md)), to take a Thorium portable folder over
([PORTABLE_PASSPHRASE.md](../user/PORTABLE_PASSPHRASE.md)) or to move an install from before the program
rename over ([WINDOWS.md](../build/WINDOWS.md)).

| File | What it holds |
|---|---|
| `thoron-<version>-win-x64-tools.zip` | One folder, `ThoronTools`, with `thoron-detect.exe`, `thoron-import-profile.exe`, `thoron-sessions.exe`, `thoron-firefox-sessions.exe`, `thoron-chrome-passwords.exe`, `thoron-adopt-portable.exe`, `thoron-exe-rename.exe` and a `README.txt` that names each one and points to its guide |
| `thoron-<version>-win-arm64-tools.zip` | The same programs built for ARM64, when the release is given them |
| `thoron-<version>-linux-x64-tools.tar.xz` | `ThoronTools` with the first five programs for Linux (no `.exe`, executable) and the `README.txt` |
| `thoron-<version>-linux-arm64-tools.tar.xz` | The same for 64-bit ARM, when the release is given them |

The portable takeover needs Windows' own key protection (DPAPI) and the program rename moves a Windows install,
so on Linux both only refuse; they stay out of the Linux archive, and `prepare` does not ask for them there.
`<version>` is the build version, as in the other files of a release. The programs need no AVX2, so one
archive serves every variant of a processor (AVX2 and SSE4.2). The same programs give the same bytes: sorted
names, one fixed time, no owner. An architecture whose programs are not given gets no archive, and the notes
then name none.

## 1. Making it

1. Build the programs from the release's source commit, for the variant's processor, with the folders of
   this PC remapped: without it, each program holds the folder of the package cache its libraries were
   built from (in their messages), about 85 times. Run it in the repository's folder:

   ```powershell
   $cargo = if ($env:CARGO_HOME) { $env:CARGO_HOME } else { "$env:USERPROFILE\.cargo" }
   $target = "$(Get-Location)\target-tools"
   $remap = "['--remap-path-prefix=$cargo=/cargo', '--remap-path-prefix=$(Get-Location)=/thoron']"
   cargo build --release --locked --target-dir $target --config "target.x86_64-pc-windows-msvc.rustflags=$remap" `
       -p thoron-detect -p thoron-import-profile -p thoron-sessions -p thoron-firefox-sessions `
       -p thoron-chrome-passwords -p thoron-adopt-portable -p thoron-exe-rename
   ```

   The remapping goes in through `--config`, which adds to the flags of `.cargo/config.toml` (the static
   C runtime, Control Flow Guard and CET, which `prepare` checks) and keeps a folder with spaces in one
   piece; `RUSTFLAGS` would replace those flags and split such a folder. For ARM64 Windows the key is
   `target.aarch64-pc-windows-msvc.rustflags`; on Linux it is `build.rustflags`, with
   `${CARGO_HOME:-$HOME/.cargo}` and `$PWD` in the two flags. The programs land in `target-tools\release`
   (`target-tools/release` on Linux). The release tool never builds them itself.
2. Give that folder to `thoron-release release prepare --tools <folder>`, with the release's other options
   ([SECURITY_RELEASES.md](../security/SECURITY_RELEASES.md), step 13). Before anything is packaged,
   `prepare` stops when one of the programs is missing, when one is built for another processor than the
   variant's (the PE machine on Windows; the ELF class, machine and loader on Linux, as the checks of the
   browser's own programs read them), or when one does not end with 0 on `--help`. It also stops when a program of the archive, a
   program of the browser or any file of its browser folder (`Chrome-bin`) holds a folder of this PC: the
   repository, the source and out folders, the home folder, the package cache (`CARGO_HOME`), or the user
   or computer name as part of a path, with either slash, in any case, as text or UTF-16. It says how many
   places, never the path (ROADMAP P2.31). On Linux the files inside the package are read the same way, and
   so are the files of its control archive and the names and link targets of its members; a file the
   package installs packed (`*.gz`) is read unpacked as well. A member of the package that is not owned by
   root, by name and by number, stops `prepare` too: a package made outside `fakeroot` is owned by the
   user who built it. So does a date of the package's changelog in another time zone than UTC.
   The folders are those `prepare` is given and those of its shell (`CARGO_HOME`, `CARGO_TARGET_DIR`, the
   home folder), so run it in the shell the release was built in. It starts the programs
   only where this computer can run them (a Windows x64 release on Windows x64, a Linux x64 one on Linux
   x64), and says so when it could not.
3. The archive goes into the release folder and into `SHA256SUMS`, so the minisign signature of
   `SHA256SUMS` covers it; the notes list it under Downloads, and `publish` uploads it with the rest. The
   update manifest does not name it: the browser's updater has no use for it.

With `--authenticode-command` ([SIGNING.md](SIGNING.md)) the Windows programs in the archive are signed
copies, each checked to be signed, trusted and timestamped before the archive is written; the files in the
build folder stay as they were.

## 2. Several variants

`combine` takes a file that several single-variant folders share only when it is the same in each. Their
update manifests must be the same apart from their packages and their signing time (`published`, `expires`,
`serial`: each `prepare` signs at its own time); the combined manifest keeps the newest signing time. A file
that each variant would carry differs between them when it is signed with Authenticode (a signature carries
its own timestamp), and ThoronSetup.exe differs even unsigned, because each build makes its own (the AVX2
build compiles it with its AVX2 profile; ARM64 for another processor). So one variant carries each of them:

- `--tools` goes to one variant of each processor (or, unsigned, the same folder to each of them);
- `--without-setup` leaves `ThoronSetup.exe` out of the other x64 variant's folder. **Decision (ROADMAP
  P2.29, 2026-12-13):** in a multi-variant Windows release, `win-x64-sse4` carries `ThoronSetup.exe` (it
  runs on every x64 CPU and selects `win-x64-avx2` on AVX2 PCs or `win-x64-sse4` on SSE4.2-only PCs),
  `win-x64-avx2` is prepared with `--without-setup`, and `win-arm64-armv8` carries its own native ARM64
  setup as `ThoronSetup-arm64.exe` (checked by `pe-check` to be ARM64, signed with Authenticode, and
  combined without colliding with x64 `ThoronSetup.exe`).

`combine` names the file and says which of the two to use when it refuses.

Windows ARM64: its programs come from a build for ARM64 (on an ARM64 PC, or cross-compiled with
`--target aarch64-pc-windows-msvc`, whose programs land in `target\aarch64-pc-windows-msvc\release`), given to
the ARM64 variant's `prepare`. Without them the release simply has no ARM64 archive. On an ARM64 PC the x64
programs run as well, emulated by Windows.

## 3. What is tested

`thoron-release`'s unit tests (`crates/release/src/tests/release_tools.rs`), with made-up programs that have
the headers of real ones: the names, the README, each refusal of the gate, the archive's contents and bytes
(zip and tar.xz, the Linux one without the two Windows programs), signed copies and a program left unsigned,
`SHA256SUMS`, the notes, the draft command, the ARM64 archive, a combined release that takes the archive once,
and a signed release of two or three Windows variants (`win-x64-avx2` with `--without-setup`,
`win-x64-sse4` with `ThoronSetup.exe`, and `win-arm64-armv8` with native `ThoronSetup-arm64.exe`): refused
while two x64 variants both carry `ThoronSetup.exe` or when `ThoronSetup.exe` is built for the wrong
processor, and whole once each processor carries its own. A real program's `--help` is run once. On
2026-12-11 a dry run of `prepare --tools` ran with
all seven release-built Windows x64 programs (`test_real_release_tools_dry_run` with `THORON_REAL_TOOLS_DIR` set to
`target\release`): real PE check (`thoron-release pe-check`, 7 programs OK), real `--help` (exit 0 for each),
`SHA256SUMS`, `NOTES.md`, `publish` verification, and byte-for-byte identical `.zip` archives across two runs.
