# Chromium's Rust parts in Thoron (ROADMAP S.23)

Most of the browser's serious bugs are memory bugs in C++ code that reads what a web page sends: images,
compressed responses, fonts. Chromium is replacing several of those readers with Rust code, which cannot have
that kind of bug. Chromium turns each one on by default only after a long trial; Chrome reaches many users
earlier through field trials, which Thoron does not use. So in Thoron a Rust part is on only when it is on by
default, or when Thoron turns it on itself.

Thoron turns a part on when three things are true:

1. it reads untrusted data (from a page, a download or a file a person opens);
2. Google already runs it in a field trial on every desktop platform, so it is past the experimental stage;
3. Thoron's own checks show no loss, with the part on against the same build with it off: what the reader reads
   comes out the same (for the three readers below: every picture the C++ reader shows is shown, and looks the
   same, and a Brotli response gives the same bytes); start-up, memory and idle CPU, which show what having the
   part switched on costs; and Speedometer 3, JetStream 2 and the page loads on the first release that carries
   it. A part that loses there is turned off again in the next update.

## Chromium 160

| Part | Reads | Chromium 160 default | Google's field trial | Thoron |
|---|---|---|---|---|
| PNG decoder (`SkPngRustDecoder`) | images on pages | on, the only PNG decoder | - | on (Chromium's default) |
| CBOR reader and writer | security keys (WebAuthn) data | on | - | on (Chromium's default) |
| OpenH264 encoding glue | video calls | on | - | on (Chromium's default) |
| JPEG decoder (`RustyJpegFeature`) | images on pages; the switch also moves the browser's own JPEG encoding and decoding (`ui/gfx/codec`) | off | all platforms | off: refuses a CMYK picture the C++ reader shows and shifts the colours of another (the reader check below) |
| ICO decoder (`RustyIcoFeature`) | site icons | off | all platforms | off: draws two damaged icons differently from the C++ reader (the reader check below) |
| Brotli decoder in the network stack (`RustBrotliInNet`) | compressed responses, and compressed TLS certificates | off | all platforms | **on** (`ks-rust-readers-on.patch`) |
| HTTP chunked decoder (`HttpChunkedDecoderInRust`) | responses of every HTTP/1.1 server | off | desktop and Android | off: start-up measured 11.6 % slower, not repeatably; measured again before a decision |
| ORB sniffers (`OrbSniffersInRust`) | responses checked before a page may read them | off | desktop and Android | off: start-up measured 6.0 % slower, not repeatably; measured again before a decision |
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

What these numbers show, and what they do not:

- The benchmark loads a plain page, so it runs none of the readers. It shows what having a part switched on
  costs at start and in memory. It cannot show a reader that is slower or that fails on a picture: the reader
  check and the page loads show that.
- Memory repeated between series in every row but one (one tab with the process security policy on, 3.7 %),
  and its medians stay within 2.1 % of the build without the part.
- Start-up did not repeat between series in any row but the last (the build as released 4.2 %, JPEG 4.7 %, ICO
  3.5 %, Brotli 9.3 %, the HTTP chunked decoder 4.0 %, the ORB sniffers 8.6 %; a measure needs 3 % to count as
  repeatable), so that column decides nothing by itself. The two parts that read slowest there stay off until
  they are measured again, side by side with the build without them.

## The reader check (2026-12-18)

`thoron-qa-browser rust-readers-check` runs one build twice on throwaway profiles, once with the three readers on
(`--enable-features`) and once with them off (`--disable-features`), and checks from the browser's own command
line that each run had its switch and that the other switch names none of the three. Every sample picture is
drawn at its own size on a page from a local server and read back pixel by pixel; the two runs must give every
sample, the same size, and no channel of any pixel may differ by more than 2 of 255. A Brotli response must
decode to the same bytes in both runs. The samples are Chromium's own test files: JPEG and ICO pictures from
`third_party/blink/web_tests/images/resources` (baseline, progressive and CMYK JPEGs, photos up to 3024 by 4032,
damaged files), and `net/http/transport_security_state_static.json` (10.8 MB) packed with Chromium's `brotli`
at quality 11 and window 24 (661 KB).

On Thoron 0.1.10 (AVX2, 160.0.8195.1901), 37 pictures and the Brotli pair:

| Reader | Result |
|---|---|
| Brotli | the same 10,782,759 bytes in both runs |
| JPEG | 18 of 21 pictures pass (15 the same pixel for pixel, baseline and progressive, and 3 CMYK within 1), and one damaged file both refuse; `cs-uma-cmyk-unknown-transform.jpg` is refused by Rust and shown by C++ (Chromium's own JPEG test expects it shown); `cmyk-jpeg.jpg` differs by 4 in 4,080 of its 4,096 pixels. Large photos decode slower: 51 ms against 32 ms for 3024 by 4032 |
| ICO | 14 of 16 icons the same pixel for pixel; two damaged test icons differ entirely: `wrong-frame-dimensions.ico` (C++ draws nothing, Rust a picture) and `bug653075.ico` (199 of 289 pixels) |

So Thoron 0.1.11 turns on the Brotli reader only. The JPEG and ICO readers stay at Chromium's default, off, and
the check runs again on each Chromium version; a reader is turned on when it passes.

Measured after 0.1.11 was out, against 0.1.10 on the same PC (2026-12-25), all within noise: Speedometer 3 31.6 for
both, JetStream 2 387.9 against 386.6, and over the 25 kept pages a median cold largest contentful paint of 204 ms for
both ([the report](../perf/2026-12-25-0.1.10-to-0.1.11.md), [the page loads](../perf/page-load-baseline.json)).
