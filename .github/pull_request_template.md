<!-- If this could reveal a vulnerability, stop and report it privately.
https://github.com/KuchiSofts/thoron/security/advisories/new
Omit personal details, local paths, logs, crash dumps and profile files. -->

## What changed and why

<!-- Link the issue or name the roadmap task. Describe the problem and the result people will see. -->

## Verification

<!-- Give the commands, platform and results. For a fix, name the test that failed before and passed after.
For browser changes, include the before and after measurements. Say what still needs checking. -->

## Security review

<!-- Describe new inputs, data paths, files, binaries, flags, permissions and network contacts.
Explain how each is guarded. If none changed, say so. -->

## Before review

- [ ] Tests, formatting and workspace Clippy pass as described in the [contribution guide](https://github.com/KuchiSofts/thoron/blob/main/CONTRIBUTING.md#definition-of-done).
- [ ] The roadmap, changelog and affected guides are current. I refreshed the README with `cargo run -q -p thoron-docs -- roadmap`.
- [ ] `cargo run -q -p thoron-docs -- check --private` and `cargo run -q -p thoron-audit -- binary-policy` pass.
- [ ] Copyright and licence headers are intact and any outside work is credited.
