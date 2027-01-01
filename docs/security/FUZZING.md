# Fuzzing Thoron's own parsers (ROADMAP S.22)

Thoron adds code to Chromium that reads data from outside: the update manifest and the key statements beside it,
the delta package's file list, the records of an installed copy's way back, the ad blocker's filter lists, the portable key file with its "Remember this PC"
blob, and the open tabs imported from other browsers. A mistake in such a reader is the kind of bug an attacker
looks for first. Each of them has a fuzzer: a small program that feeds the reader millions of made-up inputs,
built with AddressSanitizer so that any read or write outside memory stops it at once.

## The fuzzers

| Fuzzer | What it reads | Where |
|---|---|---|
| `thoron_update_manifest_fuzzer` | the signed update manifest (`update.json`) | `components/thoron_update` |
| `thoron_update_key_statement_fuzzer` | the key statements beside a manifest (`update.key`) | `components/thoron_update` |
| `thoron_update_delta_list_fuzzer` | the file list of a delta package | `components/thoron_update` |
| `thoron_update_release_record_fuzzer` | the records of an installed copy's way back (`installed-release`, `previous-release`) | `components/thoron_update` |
| `thoron_adblock_engine_fuzzer` | filter lists, as the ad blocker's engine reads them | `components/thoron_adblock` |
| `thoron_portable_key_file_fuzzer` | the portable copy's key file | `components/thoron_portable_key` |
| `thoron_portable_key_keyring_blob_fuzzer` | the "Remember this PC" blob of a Linux copy, in the key file | `components/thoron_portable_key` |
| `thoron_portable_key_prelock_fuzzer` | the file that keeps a locked copy's earlier keys until its values are moved | `components/thoron_portable_key` |
| `thoron_open_tabs_fuzzer` | the open tabs of another browser, at import | `components/user_data_importer/chromium_family` |

## The fuzzing build

A build of its own, beside the release builds, with these arguments (`args.gn`):

```
target_os = "win"
target_cpu = "x64"
is_debug = false
is_component_build = false
is_asan = true
use_libfuzzer = true
dcheck_always_on = true
symbol_level = 1
```

plus the Thoron arguments the components need (`thorium_x86_profile`, `use_official_google_api_keys = false`,
the two public keys). Only the fuzzers are built:

```
autoninja -C out\thoron-fuzz thoron_update_manifest_fuzzer thoron_update_key_statement_fuzzer ^
    thoron_update_delta_list_fuzzer thoron_update_release_record_fuzzer ^
    thoron_adblock_engine_fuzzer thoron_portable_key_file_fuzzer ^
    thoron_portable_key_keyring_blob_fuzzer thoron_portable_key_prelock_fuzzer thoron_open_tabs_fuzzer
```

On Windows the linker would fold string constants that AddressSanitizer pads to the same bytes, and ASan
then stops every program the build runs (`protoc` first). `ks-fuzz-asan-no-folding.patch` links ASan builds
without that folding; release builds do not change.

## The weekly run

```
thoron-qa fuzz-run --build out\thoron-fuzz --work C:\thoron-build\fuzz --md report.md --json report.json
```

Each fuzzer runs for an hour on a corpus of its own in `--work`, which is kept, so each week starts where the last
one stopped. libFuzzer keeps every input that made a fuzzer fail (`crash-*`, `leak-*`, `timeout-*`, `oom-*`) in
`--work\findings\<fuzzer>`; the report lists them, read from libFuzzer's own log, so an input that fails again in a
later week counts again.

A clean run (exit 0) requires at least one result. Each selected fuzzer must exit successfully, run for
the full requested duration and report at least one executed input. The check uses elapsed time before
rounding it for display. A finding takes priority (exit 1), even if another fuzzer failed to finish.
Otherwise an incomplete run returns 2. The Markdown table gives the reason and the JSON report records
it in `problem`. Failure to write either requested report also returns 2.

A fuzzer gets its dictionary (`<fuzzer>.dict` in the build folder) and its seed corpus (`<fuzzer>_seed_corpus.zip`,
unpacked to `--work\seeds\<fuzzer>` and only read) when the build declares them. A fuzzer still running five
minutes after its time is stopped and reported as hung, and the run goes on with the next. Leaks are found only
where LeakSanitizer exists (Linux); a Windows report says they were not checked.

Every week the run is repeated on the newest source, by a scheduled task on the build PC: a small script
rebuilds the nine fuzzers in `out\thoron-fuzz`, stops when that fails, and then runs `fuzz-run`, at a low priority, for about nine
hours. The script names the fuzzers it rebuilds, so a new one is added to it when its `thoron-qa` is replaced. On Windows, for example:

```
schtasks /Create /TN "Thoron weekly fuzzing" /SC WEEKLY /D SUN /ST 03:00 /TR "C:\thoron-build\fuzz-weekly\run.cmd"
schtasks /Delete /TN "Thoron weekly fuzzing"
```

The report of the last run is [`docs/security/fuzzing/LATEST.md`](fuzzing/LATEST.md), linked from
[`SECURITY.md`](../../SECURITY.md); a run with a finding is published only after the fix.

## A finding

1. Reproduce it: run the fuzzer with the kept input as its only argument.
2. Fix the reader, in the patch that adds it.
3. Turn the input into a test of the component's unit tests, so the bug cannot come back.
4. Run the fuzzer again on its corpus to see that it stays quiet.
