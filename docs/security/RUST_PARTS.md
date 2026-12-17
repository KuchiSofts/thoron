# Chromium's Rust parts in Thoron (ROADMAP S.23)

Most of the browser's serious bugs are memory bugs in C++ code that reads what a web page sends: images,
compressed responses, fonts. Chromium is replacing several of those readers with Rust code, which cannot have
that kind of bug. Chromium turns each one on by default only after a long trial; Chrome reaches many users
earlier through field trials, which Thoron does not use. So in Thoron a Rust part is on only when it is on by
default, or when Thoron turns it on itself.

Thoron turns a part on when three things are true:

1. it reads untrusted data (from a page, a download or a file a person opens);
2. Google already runs it in a field trial on every desktop platform, so it is past the experimental stage;
3. Thoron's own measurements show no loss, with the part on against the same build with it off: start-up,
   memory and idle CPU before it is turned on; Speedometer 3, JetStream 2 and the page checks on the first
   release that carries it. A part that loses there is turned off again in the next update.

## Chromium 160

| Part | Reads | Chromium 160 default | Google's field trial | Thoron |
|---|---|---|---|---|
| PNG decoder (`SkPngRustDecoder`) | images on pages | on, the only PNG decoder | - | on (Chromium's default) |
| CBOR reader and writer | security keys (WebAuthn) data | on | - | on (Chromium's default) |
| OpenH264 encoding glue | video calls | on | - | on (Chromium's default) |
| JPEG decoder (`RustyJpegFeature`) | images on pages | off | all platforms | **on** (`ks-rust-readers-on.patch`) |
| ICO decoder (`RustyIcoFeature`) | site icons | off | all platforms | **on** (`ks-rust-readers-on.patch`) |
| Brotli decoder in the network stack (`RustBrotliInNet`) | compressed responses | off | all platforms | **on** (`ks-rust-readers-on.patch`) |
| HTTP chunked decoder (`HttpChunkedDecoderInRust`) | responses of every HTTP/1.1 server | off | desktop and Android | off: start-up measured 11.6 % slower, measured again before a decision |
| ORB sniffers (`OrbSniffersInRust`) | responses checked before a page may read them | off | desktop and Android | off: start-up measured 6.0 % slower, measured again before a decision |
| Process security policy (`ChildProcessSecurityPolicyRust`) | the browser's own record of what each process may open | off | desktop and Android | off until Chromium turns it on: it is no reader of data but the rule of what each process may open, and a mistake in a new version of it could let a page reach what it should not |
| Phishing model loader (`RustPhishingModelSetter`) | Safe Browsing's model | off | desktop and Android | not used: Safe Browsing is off without keys ([SAFE_BROWSING.md](SAFE_BROWSING.md)) |
| CSV password import (`UseRustCsvPasswordParser`) | a passwords file a person imports | off | none | stays off until Google trials it |
| PDF fonts (`PdfEnableFontations`) | fonts inside PDF files | off | none | stays off until Google trials it |

The disk image reader for Safe Browsing (`SafeBrowsingRustDmgParser`) is for macOS only.

## How it is checked

The table is read from the source of each Chromium version Thoron is built on: the `BASE_FEATURE` lines (their
default) and `testing/variations/fieldtrial_testing_config.json` (Google's trials). A part measured as a loss
stays off, with its numbers recorded here.

## The measurements (2026-12-16)

Thoron 0.1.9 (AVX2, 160.0.8195.1900), `thoron-qa bench --series 3 --runs 5 --browser-arg=--enable-features=<part>`,
one part on at a time, against the same build with all of them off. Medians; the change against the build without
the part in brackets.

| Part on | Start-up | Memory, 1 tab | Memory, 20 tabs | Idle CPU |
|---|---|---|---|---|
| none (the build as released) | 274.3 ms | 276.1 MB | 628.2 MB | 0.0 % |
| JPEG | 279.4 ms (+1.9 %) | 278.0 MB (+0.7 %) | 641.3 MB (+2.1 %) | 0.0 % |
| ICO | 270.2 ms (-1.5 %) | 277.8 MB (+0.6 %) | 634.2 MB (+1.0 %) | 0.0 % |
| Brotli in the network stack | 276.8 ms (+0.9 %) | 276.3 MB (+0.1 %) | 635.5 MB (+1.2 %) | 0.0 % |
| HTTP chunked decoder | 306.0 ms (+11.6 %) | 275.1 MB (-0.4 %) | 633.9 MB (+0.9 %) | 0.0 % |
| ORB sniffers | 290.8 ms (+6.0 %) | 276.4 MB (+0.1 %) | 637.2 MB (+1.4 %) | 0.0 % |
| Process security policy | 278.7 ms (+1.6 %) | 275.2 MB (-0.3 %) | 631.8 MB (+0.6 %) | 0.0 % |

The start-up of the two slower parts varied by 4 % and 9 % between series, more than the 3 % a measure needs to
count as repeatable, so they are measured again, side by side with the build without them, before they are judged.

Thoron 0.1.11 is the first release with the JPEG, ICO and Brotli readers on. Its Speedometer 3, JetStream 2 and
page loads are measured against 0.1.10 after it is out, and the results are added here.
