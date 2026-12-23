# Fuzzing run 2026-12-23

Thoron's own parsers under libFuzzer with AddressSanitizer on Linux, 3600 s each (ROADMAP S.22, `docs/security/FUZZING.md`).

| Fuzzer | Ran (s) | Inputs run | Code reached (cov) | Corpus | Findings |
|---|---|---|---|---|---|
| `thoron_update_manifest_fuzzer` | 3601 | 24159043 | 579 | 577 | 0 |
| `thoron_update_key_statement_fuzzer` | 3601 | 7065479 | 335 | 400 | 0 |
| `thoron_update_delta_list_fuzzer` | 3601 | 57165123 | 307 | 445 | 0 |
| `thoron_update_release_record_fuzzer` | 3601 | 174401934 | 361 | 282 | 0 |
| `thoron_adblock_engine_fuzzer` | 3602 | 2176678 | 4177 | 10123 | 0 |
| `thoron_portable_key_file_fuzzer` | 3606 | 97258355 | 174 | 94 | 0 |
| `thoron_portable_key_keyring_blob_fuzzer` | 3607 | 50701600 | 335 | 171 | 0 |
| `thoron_portable_key_prelock_fuzzer` | 3607 | 102742145 | 356 | 180 | 0 |
| `thoron_open_tabs_fuzzer` | 3604 | 12043765 | 3350 | 4676 | 0 |

No finding: every fuzzer ran its time without a memory error, a leak, a hang or running out of memory. 527 million inputs in all.

This is the first full hour of each of the nine. It was started by hand on the source of 0.1.12 with the changes that wait for 0.1.13. The updater's four ran directly under libFuzzer, the other five through `thoron-qa fuzz-run`.
