# Fuzzing run 2026-12-16

Thoron's own parsers under libFuzzer with AddressSanitizer, 60 s each (ROADMAP S.22, `docs/security/FUZZING.md`).

| Fuzzer | Ran (s) | Inputs run | Code reached (cov) | Corpus | Findings |
|---|---|---|---|---|---|
| `thoron_update_manifest_fuzzer` | 61 | 405645 | 392 | 190 | 0 |
| `thoron_update_key_statement_fuzzer` | 61 | 123464 | 337 | 382 | 0 |
| `thoron_update_delta_list_fuzzer` | 61 | 491965 | 188 | 153 | 0 |
| `thoron_adblock_engine_fuzzer` | 61 | 90189 | 2816 | 1022 | 0 |
| `thoron_portable_key_file_fuzzer` | 61 | 10907677 | 74 | 19 | 0 |
| `thoron_portable_key_keyring_blob_fuzzer` | 61 | 1100835 | 362 | 87 | 0 |
| `thoron_portable_key_prelock_fuzzer` | 61 | 3317520 | 62 | 33 | 0 |
| `thoron_open_tabs_fuzzer` | 61 | 775759 | 931 | 486 | 0 |

No finding: every fuzzer ran its time without a memory error, a leak, a hang or running out of memory.
