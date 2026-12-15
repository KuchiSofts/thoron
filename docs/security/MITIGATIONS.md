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

The browser adds its own protections on top of these, which a file check cannot see: Chromium's sandbox for
every renderer, site isolation and the V8 sandbox. Checking them in a running Thoron is the rest of S.20.
