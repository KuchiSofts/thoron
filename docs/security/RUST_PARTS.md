# Chromium's Rust parts in Thoron (ROADMAP S.23)

Most of the browser's serious bugs are memory bugs in C++ code that reads what a web page sends: images,
compressed responses, fonts. Chromium is replacing several of those readers with Rust code, which cannot have
that kind of bug. Chromium turns each one on by default only after a long trial; Chrome reaches many users
earlier through field trials, which Thoron does not use. So in Thoron a Rust part is on only when it is on by
default, or when Thoron turns it on itself.

Thoron turns a part on when three things are true:

1. it reads untrusted data (from a page, a download or a file a person opens);
2. Google already runs it in a field trial on every desktop platform, so it is past the experimental stage;
3. Thoron's own measurements show no loss: the Q.1 suite (Speedometer 3, JetStream 2, start-up, memory) and
   the page checks, with the part on against the same build with it off.

## Chromium 160

| Part | Reads | Chromium 160 default | Google's field trial | Thoron |
|---|---|---|---|---|
| PNG decoder (`SkPngRustDecoder`) | images on pages | on, the only PNG decoder | - | on (Chromium's default) |
| CBOR reader and writer | security keys (WebAuthn) data | on | - | on (Chromium's default) |
| OpenH264 encoding glue | video calls | on | - | on (Chromium's default) |
| JPEG decoder (`RustyJpegFeature`) | images on pages | off | all platforms | to measure |
| ICO decoder (`RustyIcoFeature`) | site icons | off | all platforms | to measure |
| Brotli decoder in the network stack (`RustBrotliInNet`) | compressed responses | off | all platforms | to measure |
| HTTP chunked decoder (`HttpChunkedDecoderInRust`) | responses of every HTTP/1.1 server | off | desktop and Android | to measure |
| ORB sniffers (`OrbSniffersInRust`) | responses checked before a page may read them | off | desktop and Android | to measure |
| Process security policy (`ChildProcessSecurityPolicyRust`) | the browser's own record of what each process may open | off | desktop and Android | to measure |
| Phishing model loader (`RustPhishingModelSetter`) | Safe Browsing's model | off | desktop and Android | not used: Safe Browsing is off without keys ([SAFE_BROWSING.md](SAFE_BROWSING.md)) |
| CSV password import (`UseRustCsvPasswordParser`) | a passwords file a person imports | off | none | stays off until Google trials it |
| PDF fonts (`PdfEnableFontations`) | fonts inside PDF files | off | none | stays off until Google trials it |

The disk image reader for Safe Browsing (`SafeBrowsingRustDmgParser`) is for macOS only.

## How it is checked

The table is read from the source of each Chromium version Thoron is built on: the `BASE_FEATURE` lines (their
default) and `testing/variations/fieldtrial_testing_config.json` (Google's trials). A part measured as a loss
stays off, with its numbers recorded here.
