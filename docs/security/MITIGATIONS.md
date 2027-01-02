# Exploit mitigations of Thoron's Windows programs (ROADMAP S.20)

A bug in a browser is only the first half of an attack: the attacker still has to turn it into running code.
Windows has protections that make that second half much harder, but a program only gets them when it is
built for them. Every release of Thoron is checked for them before it can ship:
`thoron-release pe-check`, and the release's own gate, read every `.exe` and `.dll` of the browser, of
`ThoronSetup.exe`, of the full installer and of the tools archive, and refuse a release in which one is
missing.

| Protection | What it stops | How the check reads it |
|---|---|---|
| ASLR | Code and data land at a different address on every start, so an attacker cannot know where to jump | `IMAGE_DLLCHARACTERISTICS_DYNAMIC_BASE` |
| High-entropy ASLR | The same with the whole 64-bit address space, so guessing the address is hopeless | `IMAGE_DLLCHARACTERISTICS_HIGH_ENTROPY_VA` (64-bit programs) |
| DEP | Data cannot be run as code, so a buffer full of an attacker's bytes stays data | `IMAGE_DLLCHARACTERISTICS_NX_COMPAT` |
| Control Flow Guard | An indirect call may only go to the start of a real function, not into the middle of one | `IMAGE_DLLCHARACTERISTICS_GUARD_CF` and the load configuration's `IMAGE_GUARD_CF_INSTRUMENTED`: the code must really carry the checks |
| Hardware shadow stacks (CET) | The processor keeps a second copy of every return address; an overwritten one stops the program instead of returning where the attacker wants | `IMAGE_DLLCHARACTERISTICS_EX_CET_COMPAT` in the debug directory (x64; ARM64 has no CET) |

## Windows x64 checks for 0.1.13

On 2027-01-02 we checked the published [0.1.13 downloads](https://github.com/KuchiSofts/thoron/releases/tag/v0.1.13)
for build `160.0.8195.8001`. The [signature on the checksum list](../../README.md#verifying-downloads)
verified. All nine files on the list matched their SHA-256 hashes. Both build records pointed to the source
commit for the release tag.

| Download | What passed |
|---|---|
| AVX2 and SSE4.2 portable packages | The ZIP and extracted folder audits, the application file check and the Windows binary checks on 16 programs and libraries per package. |
| Web installer and both offline installers | All three installer executables passed the Windows binary checks. The build number in the web installer matched both build records. |
| Tools archive | All seven programs passed the Windows binary checks. |

Both copies of `chrome.dll` matched the hashes in the [release record](../perf/follow-up/0.1.13.json).
The binary checks read the architecture, dependencies and protection flags from the files. The three CET
exceptions listed below still apply. The offline installer check covers the outer executable only.

To repeat the checks, verify the signed list first. Run `thoron-release portable audit --package <path>` on each ZIP
and its extracted folder, then `thoron-release package-audit --platform win --dir <path>` on its application folder.
Use `thoron-release pe-check --folder <folder> --variant <variant>` for each package, each installer in a
folder of its own, and the extracted tools. Use `win-x64-avx2` for AVX2 and `win-x64-sse4` for SSE4.2 and
the shared files.

These checks did not start the browser, installers or tools. Speed and stability require separate runs.

## What 0.1.5 has

Measured on 2026-12-15 on the files of the published release:

- The browser (13 programs and libraries in each build): all five, except hardware shadow stacks in
  `chrome_proxy.exe`, `chrome_pwa_launcher.exe` and `notification_helper.exe`. Chromium links these three
  without CET, so the check lets them through by name until Thoron's build adds it to them (S.20 is open
  until then).
- `ThoronSetup.exe` and the full installers: all five.
- The tools archive (7 programs written in Rust): ASLR, high-entropy ASLR and DEP, but **neither Control Flow
  Guard nor CET**. The release after 0.1.5 builds them with both (`.cargo/config.toml`), and the check now
  refuses tools without them.

## What the running browser must show

The browser adds its own protections on top of these, which a file check cannot see, so they are checked in a
running Thoron: `thoron-qa-browser sandbox-check` starts the release's browser on a throwaway profile, and
`thoron-release release prepare --sandbox-evidence` refuses a Windows release whose evidence does not show all
three passing. Evidence written by a check from before site isolation and the V8 sandbox were added is refused
too, with a note to run the check again.

| Protection | What it stops | How the check sees it in the running browser |
|---|---|---|
| Chromium's sandbox (S.5) | Code that an attacker gets running in a renderer has almost no rights: it cannot open files, start programs or reach the rest of the system | What Windows says about every renderer, the GPU process and the sandboxed utilities (integrity level, restricted token, job object, win32k shut off), plus `chrome://sandbox` and `chrome://gpu`; negative control: `--no-sandbox` |
| Full site isolation | Every site gets its own renderer process, so a bug in one page cannot read the memory of another site (Spectre-style reads, or a hijacked renderer asking for another site's data) | A local test page holds a frame of another site; the page fills 256 MiB and the frame 512 MiB, and Windows' count of each renderer's private memory must show the two in two different processes. `chrome://process-internals` must say the mode is "Site Per Process" and count an out-of-process frame, and no process may carry a switch that turns isolation off. Negative control: `--disable-site-isolation-trials`, which all three must catch |
| The V8 sandbox | A bug in the JavaScript engine that corrupts memory can only reach memory inside V8's own sandbox, not the rest of the renderer | Windows' map of each renderer's address space (VirtualQueryEx): V8 reserves its sandbox as one unbroken run of 1376 GiB of private address space (1 TiB, with 64 GiB of guard before it and 288 GiB after it). Every renderer must hold it, and the GPU process, which runs no JavaScript, must not |

Two things about these witnesses are worth knowing:

- The V8 sandbox has no negative control. It is chosen when the browser is built (`v8_enable_sandbox`), and no
  switch turns it off in a release build. What a broken one looks like is still known: when V8 cannot reserve
  the whole range it falls back to a sandbox that is only partly reserved (8 GiB) and gives no protection, and
  the check reports that. The GPU process is the comparison that shows the witness can tell the sandbox from
  other memory. The Control Flow Guard bitmap (2 TiB) is mapped memory, not private, so it is not counted.
- The site isolation witness in Windows does not take the browser's word for it: which process holds which
  frame is read from the memory Windows charges to each process.

Linux is not checked by `sandbox-check` yet (there is no Linux package to check). Its sandbox evidence comes
from `thoron-qa-linux linux-apparmor-vm-check`; site isolation and the V8 sandbox on Linux wait for the Linux
half of `sandbox-check`.

Still open in S.20: hardware shadow stacks (CET) in the three helpers above. Chromium turns CET off for them on
purpose, and the build PC's processor has no user-mode CET, so a build with it cannot be tested here; it waits
for a test machine with CET (`docs/qa/TEST_MACHINES.md`).
