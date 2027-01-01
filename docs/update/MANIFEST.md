# Update manifest, schema 1 (ROADMAP P3.1, P3.2)

The update manifest is the one file that tells a copy of Thoron what the newest release is and where its
packages are. It is signed. This page is the format and the rules for reading it, written for whoever
builds the updater in the browser (P3.3) and the small installer (P3.19).

The reference is the program `thoron-update-manifest` ([`crates/update-manifest`](../../crates/update-manifest)),
which the release program uses too; it makes the bytes and signatures the Python tool `tools/update/manifest.py`
made before it. It builds, checks, signs and verifies manifests, and its tests
([`crates/update-manifest/src/tests.rs`](../../crates/update-manifest/src/tests.rs)) hold this page and the
code together. The C++ side gives the same answer as `check_update()` there for
every input. Where this page and the reference differ, that is a bug in one of them.

Background: [design, section 7](../design/2026-11-07-thoron-design.md) and the
[release program](../design/2026-11-12-release-program.md).

## 1. The two files

| File | What it is |
|---|---|
| `update.json` | The manifest: one JSON object, at most 262144 bytes |
| `update.json.sig` | Its signature: exactly 64 bytes, nothing else |

Both are assets of the GitHub release and are fetched from the newest one:
`https://github.com/KuchiSofts/thoron/releases/latest/download/update.json` (and `.sig`).
That address is the `stable` channel's. Thoron has no other channel yet; one that is added gets an
address of its own, because "the newest release" can only be one channel's. The records of the releases
(`docs/perf/follow-up/`) name no channel either, and `thoron-release release prepare` holds a Linux
release's manifest against the newest of them: a second channel needs them to name theirs.

- One manifest describes **one release of one channel**, with every variant that release ships.
- The signature is detached, so the manifest stays a plain file a person can read before publishing.
- A manifest is never changed after it is signed. A change of one bit, in either file, is a refusal.
- This file name holds schema 1 for good. A later schema gets a new file name, and `update.json` keeps
  being published in schema 1 for as long as updaters that read schema 1 are in use. That is how the
  format can be strict about unknown keys and still grow.

## 2. Decisions and their reasons

| Decision | Reason |
|---|---|
| The signature covers the exact bytes of the file, and is checked before any byte is read as data | A JSON reader never sees bytes Thoron did not sign, so a flaw in the reader is out of an attacker's reach. No step that rewrites the data sits between the file and the check |
| What is signed starts with a fixed prefix that names the purpose | The same key may sign other things (the ad blocker's resources, checksums). A signature made for one of them can never be passed off as a manifest's, or the reverse |
| The signature file is the raw 64 bytes | Nothing to decode, so nothing to decode wrongly: text forms such as base64 have more than one spelling of the same bytes |
| One written form (section 3), and anything else is refused | One content, one byte sequence. Two readers cannot understand the same file differently, because whatever they could read differently (repeated keys, number spellings, escapes, spacing) is not in that form |
| Printable ASCII and LF only; no lists, no null, no fractions; whole numbers up to 2147483647 | Every JSON library reads these the same way. Text encodings and large or fractional numbers are where libraries differ |
| Objects keyed by variant, package kind and delta base, not lists | No duplicates by construction, and the updater finds its entry by one exact name |
| Unknown keys are refused at every level | A key the updater does not know is a key it cannot check. Growth goes through a new schema (section 1) |
| Times are text in UTC (`2026-12-01T12:00:00Z`), not numbers | Readable in review, one spelling, and no 32-bit limit in 2038 |
| `serial` is the UTC day of `published` plus a two-digit count | It only goes up, and it cannot run ahead of the calendar: a manifest dated in the future is refused before its serial is stored, so no mistake can use up the serials that later manifests need |
| The build version (four numbers) decides what is newer; the Thoron version is for people | It is the version Windows, the installer and Chromium compare, see [`thoron-release version`](../../crates/release/src/version.rs). `chromium_version` must agree with it, so the three cannot drift apart |
| `min_updater_version` is a build version | The updater is built with the browser, so its version is the build it came with. No second counter to keep |
| A manifest is good for 30 days by default and never for more than 90; the clock may be off by 24 hours | The expiry bounds how long a copy can be kept on an old release by replaying an old manifest. 24 hours covers a wrongly set time zone and is small next to 30 days |
| The same version is "up to date"; a lower one is refused; the same serial is accepted | A copy that checks daily fetches the same manifest most days. Only something newer is ever installed, and only a manifest at least as new as the last accepted one is believed |
| Download addresses are plain `https://host/path` on hosts the caller allows, compared as whole names | The updater connects nowhere else, whatever the manifest says. No user, port, query, escape or `..` means there is one way to read an address |
| The channel is inside the signed bytes | A manifest of another channel is still validly signed; only the name in it tells them apart |
| A public key that is all zero, or another point of small order, is no key | A build made before the real key is put in holds zeros. Under such a key a signature anybody can write down fits one manifest in four, so with it everything is refused (section 5) |
| The release tool signs only what a copy would accept today: a valid manifest, dated by the clock, not below the manifest before it, with the key copies hold; and it verifies the signature it made | A manifest that copies would refuse must fail at the desk, not after publishing. A manifest dated ahead could be kept and served later |

## 3. The bytes

A manifest is refused (`malformed`) unless all of this holds:

1. It is 1 to 262144 bytes long.
2. Every byte is LF (0x0A) or printable ASCII (0x20 to 0x7E). No CR, no tab, no byte order mark.
3. It is JSON (RFC 8259) in which no object has the same key twice and every number is a whole number
   written with digits only.
4. It follows the schema of section 4.
5. It is in the one written form below: writing the parsed content out again gives the same bytes.

The written form:

- An object is `{`, a line end, its members, a line end, the indent of the object, `}`.
- Members are in ascending order of their keys, compared byte by byte. Each is on its own line: two
  spaces for each level of nesting, the key in double quotes, `: ` (colon, one space), the value.
  Members are separated by `,` at the end of the line.
- A string is its characters in double quotes. No valid string holds a character that needs an escape.
- A number is its decimal digits: no sign, no leading zero, no fraction, no exponent.
- A boolean is `true` or `false`.
- The file ends with one LF after the last `}`. Line ends are LF.

A valid manifest holds no list, no null, no empty object and no zero. The form is Python's
`json.dumps(data, indent=2, sort_keys=True) + "\n"`; the example in section 8 shows it byte for byte.

## 4. The fields

All eleven top-level keys are required. No other key is allowed, here or at any level below.

| Key | Type | Rule | Meaning |
|---|---|---|---|
| `schema` | number | Exactly `1` | The schema of this page |
| `channel` | string | A lower-case letter, then up to 31 lower-case letters, digits or `-` | The channel this manifest speaks for, such as `stable`. A copy accepts only its own channel |
| `serial` | number | 1 to 2147483647, and `serial / 100` (whole division) is the UTC day of `published` as YYYYMMDD | Counts the manifests of a channel: every manifest signed has a higher serial than the one before. `2026120100` is the first of 1 December 2026 |
| `published` | string | A time (below) | When this manifest was made |
| `expires` | string | A time, later than `published` and at most 90 days after it | After this, the manifest no longer shows what the newest release is |
| `version` | string | A build version (below), higher than `0.0.0.0` | The build version of the release. This is what is compared with the installed copy |
| `thoron_version` | string | Three numbers of 0 to 9999 joined by `.`, no leading zeros | Thoron's own version, shown to people: `0.1.2` |
| `chromium_version` | string | A build version in form, and equal to `version` with its last number divided by 100 (whole division) | The Chromium version the release is built on: build `158.0.8127.4500` is Chromium `158.0.8127.45` |
| `critical` | boolean | `true` or `false` | `true` for a security release that should not wait: the browser makes the prompt stand out |
| `min_updater_version` | string | A build version, not higher than `version` | The oldest updater that may apply this release. An updater from an older build does not (section 6, step 12) |
| `packages` | object | At least one variant | What can be downloaded, per variant and package kind |

**A time** is exactly 20 characters, `YYYY-MM-DDTHH:MM:SSZ`: UTC, to the second, a real date of the
calendar, year 1970 or later, hours 00 to 23, minutes and seconds 00 to 59. No other spelling is accepted
(no offset, no fraction, no lower-case letters).

**A build version** is four numbers joined by `.`, each 0 to 65535 and written without leading zeros, as
`158.0.8127.4500`. Two build versions are compared number by number from the left. Because there is one
spelling, equal versions are equal strings. `0.0.0.0` stands for "nothing installed" (the installer's
installed version): it is never the `version` of a manifest and never the base of a delta.

Digits are the ten ASCII digits everywhere. The serial ties schema 1 to dates up to the end of 2147.

### Packages

```
packages
  <variant>                one of the six below
    <kind>                 installed, portable, or both
      full                 a file: the whole package
      deltas               optional; 1 to 8 members
        <build version>    a file: the delta that applies from exactly this version
```

| Variant | For |
|---|---|
| `win-x64-avx2` | Windows, x64 processors with AVX2 |
| `win-x64-sse4` | Windows, x64 processors without AVX2 |
| `win-arm64-armv8` | Windows on ARM64 |
| `linux-x64-avx2` | Linux, x64 processors with AVX2 |
| `linux-x64-sse4` | Linux, x64 processors without AVX2 |
| `linux-arm64-armv8` | Linux on ARM64 |
| `win-x64-avx512` | Windows, x64 processors with AVX-512 (F, CD, VL, BW, DQ); opt-in |
| `linux-x64-avx512` | Linux, x64 processors with AVX-512 (F, CD, VL, BW, DQ); opt-in |

The two AVX-512 names are in schema 1 from the start (ROADMAP P5.11), although no AVX-512 package is made
yet: a reader refuses a manifest that names a variant it does not know, so a variant added after the first
release would cut every older copy off from updates. They are opt-in: an updater or installer never picks
one on its own (`VariantsFor` in `components/thoron_update/package.h`), a copy runs one only when the person
chose it, and an AVX-512 copy whose release has no AVX-512 package gets `no_package`, as any copy does.

| Kind | Windows | Linux |
|---|---|---|
| `installed` | The installer (`.exe`) for an installed copy | The `.deb` (named only: APT updates such a copy) |
| `portable` | The portable archive (`.zip`) | The update `.zip` (`thoron-<version>-<variant>-update.zip`) |

On Linux both copies that update themselves, a portable copy and the per-user install, take `portable`. Its file
is the version folder of the portable package as a `.zip` (`thoron-release portable-linux update-zip`), not
the `.tar.xz` people download: the updater opens `.zip` packages only, the same code on Windows and Linux. A
copy installed from the `.deb` is updated by APT; its About page reads this manifest only to say what is out.

- A variant holds `installed`, `portable` or both, and nothing else. An empty variant is refused.
- A package holds `full` and, only when there are deltas, `deltas`. An empty `deltas` is refused.
- Each key of `deltas` is a build version lower than `version` and higher than `0.0.0.0`. The delta
  under it turns exactly that installed version into `version`. The release policy is the previous 3
  releases; the limit of 8 leaves room.
- A variant or kind that is missing has no update in this manifest (`no_package`).

A **file** (`full`, and each member of `deltas`) has exactly these three keys:

| Key | Type | Rule |
|---|---|---|
| `url` | string | At most 1024 characters. `https://`, a host, then a path. The host is lower-case letters, digits, `.` and `-`, and is one of the hosts the updater allows, compared as a whole name (a sub-domain of an allowed host is not allowed). The path is one or more segments, each a `/` followed by one or more of `A-Z a-z 0-9 . _ ~ + -`; no segment is `.` or `..`. So: no user name, port, query, fragment, `%` escape, backslash, empty segment or slash at the end |
| `size` | number | 1 to 2147483647: the length of the file in bytes |
| `sha256` | string | 64 characters of `0-9a-f`: the SHA-256 of the file |

The hosts are not part of the manifest. The updater has its own list, compiled in; the reference takes
it from the caller, and the command line defaults to `github.com`.

## 5. The signature

- Algorithm: Ed25519 as in RFC 8032, over the message itself (no pre-hash, no context).
- Message: the 26 bytes `thoron-update-manifest-v1` and LF
  (hex `74 68 6f 72 6f 6e 2d 75 70 64 61 74 65 2d 6d 61 6e 69 66 65 73 74 2d 76 31 0a`),
  followed by every byte of `update.json` as fetched.
- `update.json.sig`: the 64 bytes of the signature (R, then S). No encoding, no line end.
- Public key: 32 bytes, compiled into the updater and into the small installer of a release build (GN `thoron_update_public_key`, [KEYS.md](../release/KEYS.md), section 1a).
- Private key: the release key of the key ceremony (P2.11). It is never in the repository, the
  build tree or a log. The tool reads it from a file holding the 32 bytes in base64, the form the ad
  blocker's tool (`thoron-adblock-resources`, [`crates/adblock-resources`](../../crates/adblock-resources)) uses.

The check is the strict one: a signature whose S is not below the group order is refused (BoringSSL's
`ED25519_verify` does this). The prefix belongs to this schema; a later schema signs under another one.

**What is no key.** Before the signature is checked, the public key itself is: clear the top bit of its
last byte and compare the 32 bytes with the seven values below. If it is one of them, there is no key,
and every check ends in `bad_signature`. The first is all zeros, which is what a build holds until the
real key is put in. Together the seven are the points of small order of the curve, in every spelling:
under them a signature that anybody can write down (for example R `01 00 .. 00` and S zero) fits at
least one message in eight. The Ed25519 check alone does not refuse them (seen with OpenSSL), so this
comparison is a step of its own.

```
0000000000000000000000000000000000000000000000000000000000000000
0100000000000000000000000000000000000000000000000000000000000000
26e8958fc2b227b045c3f489f2ef98f0d5dfac05d3c63339b13802886d53fc05
c7176a703d4dd84fba3c0b760d10670f2a2053fa2c39ccc64ec7fd7792ac037a
ecffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff7f
edffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff7f
eeffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff7f
```

## 6. Reading a manifest: the order of the checks

The updater knows, without the manifest: the public key, the hosts it allows, its channel, the installed
build version, its own build version, its variant and package kind, the highest serial it has accepted
on the channel (0 on a fresh copy), and the clock. The installer (P3.19) has nothing installed: its
installed version is `0.0.0.0` and its serial 0.

Each step ends the check with the outcome named, or goes on to the next.

| Step | Check | Outcome when it fails |
|---|---|---|
| 1 | `update.json` is 1 to 262144 bytes (read at most 262145: a file that long is too long) | `malformed` |
| 2 | The public key is a key (section 5), `update.json.sig` is 64 bytes, and it is the signature of prefix plus manifest under that key | `bad_signature` |
| 3 | Every byte is LF or printable ASCII | `malformed` |
| 4 | It parses as JSON with no repeated key and whole numbers only | `malformed` |
| 5 | Every rule of section 4 holds, with the updater's own hosts | `malformed` |
| 6 | It is in the written form of section 3 | `malformed` |
| 7 | `channel` is the updater's channel | `wrong_channel` |
| 8 | `serial` is not below the highest serial accepted | `replayed` |
| 9 | `published` is not later than the clock plus 24 hours | `not_yet_valid` |
| 10 | The clock is not later than `expires` plus 24 hours | `expired` |
| | *The manifest is now the channel's current word: store its serial as the highest accepted* | |
| 11 | `version` is not below the installed version; if it is equal, the copy is current | `downgrade`; `up_to_date` |
| 12 | The updater's own version is not below `min_updater_version` | `updater_too_old` |
| 13 | `packages` has this variant and, in it, this kind | `no_package` |
| 14 | Nothing left to check | `update` |

- Nothing of the manifest is looked at before step 2 has passed. Steps 3 to 6 all end in `malformed`,
  so their order among themselves does not show.
- The bytes that step 2 checks are the bytes that steps 3 to 6 read: one buffer that nothing can change
  in between, never a second read of the file.
- What the updater knows about itself (its channel, versions, variant, kind) is not input from the
  network. The reference treats a value there that makes no sense as an error, before it looks at
  the files.
- With `update`, the updater has the `full` file and, when `deltas` has a key equal to the installed
  version, that delta. Which of the two it downloads is P4.2. A delta is never used from any other
  version.
- The stored serial only goes up. It is kept per channel, outside the profile.
- The download is P3.4: over HTTPS, no more than `size` bytes, and the file is opened or run only
  after its length is `size` and its SHA-256 is `sha256`. GitHub answers a release download with a
  redirect to another host; which hosts a redirect may lead to is decided there. Either way it is the
  size and the hash that make the file trusted, not the host it came from. The browser's updater names
  the local file after the last part of the address only when that is a plain name (letters, digits,
  `.`, `-` and `_`, at most 128 characters, not starting with a dot); otherwise it calls it `package` or
  `package.delta`. `ThoronSetup.exe` names its download after the start of the package's SHA-256. In both, the name
  decides neither where the file goes nor whether it is trusted.
- The manifest and its signature are fetched one after the other, and the key statements after them. A check that falls between the upload of a new
  manifest and of its signature gets `bad_signature`; the updater checks again later, as after any
  other outcome.
- A manifest that cannot be fetched at all is the updater's "error", not one of these outcomes.

## 7. The outcomes

| Outcome | What it means | About page (P3.9) | Serial stored |
|---|---|---|---|
| `update` | A newer release with a package for this copy | Downloading, then ready to relaunch | Yes |
| `up_to_date` | The channel's current manifest names the installed version | Up to date | Yes |
| `bad_signature` | The signature does not hold. Nothing was read | Cannot verify | No |
| `malformed` | Not a schema 1 manifest: empty, too long, or signed and still against section 3 or 4 | Cannot verify | No |
| `wrong_channel` | A manifest of another channel | Cannot verify | No |
| `replayed` | Older than a manifest this copy has already accepted | Cannot verify | No |
| `not_yet_valid` | Dated after the clock: the clock is behind, or the manifest is wrong | Cannot verify, with a hint to check the date and time | No |
| `expired` | Too old to show what the newest release is | Cannot verify | No |
| `downgrade` | Names a version below the installed one. Nothing is installed | Cannot verify | Yes |
| `updater_too_old` | A newer release that this updater may not apply | Installs like an update when the release has a package for the copy: the old updater fetches the full package (never a delta) and the updater inside it applies the release (P4.6); else its own message: update with the installer | Yes |
| `no_package` | A newer release with nothing for this variant and kind | Its own message: a newer version exists, but not for this computer | Yes |

Only `up_to_date` is ever shown as "up to date". The seven outcomes from `bad_signature` to `downgrade`
are the "cannot verify updates" state of the design: the updater does not know whether this copy is
current, and says so. The wording on the page is P3.9's.

## 8. An example

Made by `thoron-update-manifest example`. The packages and their hashes are made up.

```json
{
  "channel": "stable",
  "chromium_version": "158.0.8127.45",
  "critical": true,
  "expires": "2026-12-31T12:00:00Z",
  "min_updater_version": "158.0.8127.3000",
  "packages": {
    "win-x64-avx2": {
      "installed": {
        "deltas": {
          "158.0.8127.3000": {
            "sha256": "d1453fc2ac526446e9daf1379c4701e2af24ee7eb8686ffc6dd7700c45d49f29",
            "size": 9437184,
            "url": "https://github.com/KuchiSofts/thoron/releases/download/v0.1.2/thoron-158.0.8127.3000-to-158.0.8127.4500-win-x64-avx2-installed.delta"
          }
        },
        "full": {
          "sha256": "ac60555676060f4ff7febfa0fdb5c52754fe64ed443f6951de80230807218ed4",
          "size": 104857600,
          "url": "https://github.com/KuchiSofts/thoron/releases/download/v0.1.2/thoron-158.0.8127.4500-win-x64-avx2-installer.exe"
        }
      },
      "portable": {
        "full": {
          "sha256": "b915dcbaad935d13eb57f786379fe66736d250c87fe38219936e5e9f1b10fad0",
          "size": 157286400,
          "url": "https://github.com/KuchiSofts/thoron/releases/download/v0.1.2/thoron-158.0.8127.4500-win-x64-avx2-portable.zip"
        }
      }
    },
    "win-x64-sse4": {
      "installed": {
        "full": {
          "sha256": "4369d3f54d229f8c0dade05b13e4429c392f3408303033618a5a12fbedbd7eac",
          "size": 103809024,
          "url": "https://github.com/KuchiSofts/thoron/releases/download/v0.1.2/thoron-158.0.8127.4500-win-x64-sse4-installer.exe"
        }
      }
    }
  },
  "published": "2026-12-01T12:00:00Z",
  "schema": 1,
  "serial": 2026120100,
  "thoron_version": "0.1.2",
  "version": "158.0.8127.4500"
}
```

These are 1644 bytes with the SHA-256
`78694825ce6c7e4f5c7549946bd23b546530599b9419461a7a42658d41cfc8de`.

What copies on channel `stable` make of it (the tests run every row):

| Installed | Updater | Variant | Kind | Clock | Highest serial accepted | Outcome |
|---|---|---|---|---|---|---|
| `158.0.8127.3000` | `158.0.8127.3000` | `win-x64-avx2` | `installed` | `2026-12-02T00:00:00Z` | `0` | `update`: the full package, or the delta from `158.0.8127.3000` |
| `158.0.8127.2900` | `158.0.8127.3000` | `win-x64-avx2` | `installed` | `2026-12-02T00:00:00Z` | `0` | `update`: the full package only |
| `158.0.8127.2900` | `158.0.8127.2900` | `win-x64-avx2` | `installed` | `2026-12-02T00:00:00Z` | `0` | `updater_too_old` |
| `0.0.0.0` | `158.0.8127.4500` | `win-x64-sse4` | `installed` | `2026-12-02T00:00:00Z` | `0` | `update`: the full package only (the installer) |
| `158.0.8127.3000` | `158.0.8127.3000` | `win-x64-sse4` | `portable` | `2026-12-02T00:00:00Z` | `0` | `no_package` |
| `158.0.8127.3000` | `158.0.8127.3000` | `linux-x64-avx2` | `installed` | `2026-12-02T00:00:00Z` | `0` | `no_package` |
| `158.0.8127.4500` | `158.0.8127.4500` | `win-x64-avx2` | `installed` | `2026-12-02T00:00:00Z` | `0` | `up_to_date` |
| `158.0.8127.4600` | `158.0.8127.4600` | `win-x64-avx2` | `installed` | `2026-12-02T00:00:00Z` | `0` | `downgrade` |
| `158.0.8127.3000` | `158.0.8127.3000` | `win-x64-avx2` | `installed` | `2026-12-02T00:00:00Z` | `2026120100` | `update`: the same manifest again, with the delta from `158.0.8127.3000` |
| `158.0.8127.3000` | `158.0.8127.3000` | `win-x64-avx2` | `installed` | `2026-12-02T00:00:00Z` | `2026120101` | `replayed` |
| `158.0.8127.3000` | `158.0.8127.3000` | `win-x64-avx2` | `installed` | `2026-11-30T12:00:00Z` | `0` | `update`: 24 hours before `published`, with the delta from `158.0.8127.3000` |
| `158.0.8127.3000` | `158.0.8127.3000` | `win-x64-avx2` | `installed` | `2026-11-30T11:59:59Z` | `0` | `not_yet_valid` |
| `158.0.8127.3000` | `158.0.8127.3000` | `win-x64-avx2` | `installed` | `2027-01-01T12:00:00Z` | `0` | `update`: 24 hours after `expires`, with the delta from `158.0.8127.3000` |
| `158.0.8127.3000` | `158.0.8127.3000` | `win-x64-avx2` | `installed` | `2027-01-01T12:00:01Z` | `0` | `expired` |
| `158.0.8127.4500` | `158.0.8127.4500` | `win-x64-avx2` | `installed` | `2027-01-01T12:00:01Z` | `0` | `expired`, not `up_to_date` |

### A signature to test against

The example was signed once with a key made for that and thrown away, so the C++ tests have a fixed
vector without any private key existing. It is a test value only and signs nothing else.

```
public key (32 bytes, hex)
a21d28d09d8eb9b329c984c3a47d1c885630be54588bfc6720634ef2d23cccbc

update.json.sig (64 bytes, hex)
945aa027baf3df0751a4dbf005dacc89f9d100fb24d2e3d7bcfbf62e6027abed
45fd2727f0d246fd41da72cdcb1a5d937290f265dfe017c5076ec50544fad70a
```

With this key, the example verifies; with any one bit of the example or of the signature changed, it
does not.

## 9. Threats and what answers them

| Threat | Answer |
|---|---|
| A forged or altered manifest | The Ed25519 signature over the exact bytes (step 2). The key is not on GitHub, so a taken-over account can publish files but not sign them |
| A crafted file aimed at the JSON reader | Nothing is parsed before the signature holds, and the read is capped at 262144 bytes |
| A signature made for something else, shown as a manifest's | The purpose prefix (section 5) |
| A build that went out without its real key, or with a key of small order | Such a key is no key: every manifest is refused (section 5, step 2) |
| An old, vulnerable release offered as an update | Only a higher build version is installed (step 11) |
| An older manifest replayed to a copy that has seen a newer one | The serial (step 8) |
| Updates withheld by serving an old manifest again and again (freeze) | The expiry (step 10): at most 90 days, 30 by default. An expired manifest is "cannot verify", never "up to date" |
| A wrong clock, or one set back on purpose | 24 hours of tolerance both ways; a manifest from the future is `not_yet_valid` and its serial is not stored |
| A serial so high that no later manifest could follow it | The serial is tied to the day of `published` and is stored only after steps 9 and 10 |
| A manifest of one channel served on another | The channel is signed and compared (step 7) |
| A download from somewhere unexpected, or an address read two ways | HTTPS only, the updater's own host list, one plain form of address (section 4) |
| A swapped, cut or padded package | `size` and `sha256` come from the signed manifest and are checked before the file is used (P3.4) |
| A package for another processor or install type | Fixed variant and kind names, found by exact match |
| An old updater with a flaw applying a new release | `min_updater_version` (step 12) |
| Two programs reading the same manifest differently | The one written form, ASCII only, no repeated keys, small whole numbers (section 3) |
| A mistake at signing: a wrong date, a wrong key file, a manifest that goes back | The tool signs only what a copy would accept today, dated by its own clock; it is told the public key copies hold and refuses a private key that is not its other half; it compares with the manifest before; it verifies the signature it made |
| A manifest dated ahead, kept and served when its day comes | The tool does not sign one: `published` is at most 10 minutes ahead of the signer's clock |
| A lost or stolen signing key | Not answered by the manifest: the key is kept offline (P2.11), and rotation is P4.7 |

## 10. Making and signing a manifest

The release script makes the manifest with the release.
[`thoron-release release prepare`](../../crates/release/src/release/mod.rs) calls the tool's functions: `file_entry`
(the size and hash of each package as it lies in the release folder), `build` (the bytes of the manifest,
with the next serial) and `sign`.

```
thoron-release release prepare <the release's options> --manifest-key <private key file> --manifest-public-key <base64> --gh-repo KuchiSofts/thoron --previous-manifest <the last update.json>
thoron-release release publish --dist <release folder> --version <Thoron version> --gh-repo KuchiSofts/thoron --manifest-public-key <base64> [--repo <repository>]
```

- `prepare` takes the build version and Thoron's version from the build tree (`chrome/VERSION`), and
  gives each package the address it will have as an asset of the release tagged `v<Thoron version>`.
  A Windows release names two packages for its variant: the installer as `installed` and the portable
  `.zip` as `portable`. A Linux release (`--platform linux`) names the `.deb` as `installed` and
  `thoron-<version>-<variant>-update.zip` as `portable` (ROADMAP P3.23). `thoron-release release combine`
  makes the one manifest of a release with several variants, Windows and Linux. Every Linux release
  needs the evidence that it updates itself (`--own-update-check` and `--own-per-user-update-check`),
  and one after its variant's first the evidence that copies of the release before update themselves to it
  (`--update-check` and `--per-user-update-check`). The repository decides which release that was, by the
  newest record of an earlier version (`docs/perf/follow-up/`) that names the variant. A
  `--previous-manifest` of a later release than the newest record of an earlier version, or of another
  build than its release's record, is refused. So is one of an earlier release, which is a halt or not the
  channel's current manifest, unless `--halted <the manifest the halt replaced>` shows it to be the halt,
  and one that names the variant when no record up to its release names it, or the newest that does is of
  an earlier one; `--first-manifest` does not get a release past the record
  ([`SECURITY_RELEASES.md`](../security/SECURITY_RELEASES.md), step 13).
  `--critical` marks a security release; `--channel` and `--manifest-days` change `stable` and 30 days.
- `--previous-manifest` is the manifest this one replaces. The first manifest of a channel is made with
  `--first-manifest --min-updater-version <build version>` instead. Later manifests keep the
  `min_updater_version` of the one before; giving the option again changes it.
- What would stop the manifest is found before anything is packaged: a private key that is not the other
  half of `--manifest-public-key`, a version that does not follow the manifest before, a variant this
  schema does not know, a build without Thoron's version.
- Without `--manifest-key` there is no manifest, and `prepare` says so; it never writes an unsigned one.
  The key is read from the file named and from nowhere else, and a key file inside the repository, the
  build tree or the release folder is refused unread.
- `prepare` reads back the two files it wrote and verifies them with the public key.
- `publish` makes no draft of a release folder whose manifest is missing, unsigned, does not verify
  with `--manifest-public-key`, would be refused by a copy today for its dates, or names a file whose
  address, size or SHA-256 is not that of the file in the folder under the draft's tag. So the draft is
  made with `--version <Thoron version>`.
- `update.json` is not listed in `SHA256SUMS`. It carries its own signature, and it is replaced by a
  newer one while its release is still the newest.

For signing and for checking by hand there is a command line (`cargo build --release -p
thoron-update-manifest` builds it into `target\release`):

```
thoron-update-manifest validate update.json
thoron-update-manifest sign update.json --key <private key file> --public-key <base64> --previous <the last update.json>
thoron-update-manifest renew update.json --out update-renewed.json [--valid-days 30]
thoron-update-manifest halt update.json --to <the last good update.json> --out update-halt.json [--valid-days 30]
thoron-update-manifest verify update.json --public-key <base64>
thoron-update-manifest verify update.json --public-key <base64> --installed 158.0.8127.3000 --variant win-x64-avx2 --kind installed
thoron-update-manifest example --out example.json
```

- `validate` lists every problem of a manifest. `verify` checks the signature first, then the manifest,
  then its dates; with `--installed` it shows what that copy would do. `example` gives the manifest of
  section 8, for reading and for tests. Exit codes: 0 fine, 1 refused, 2 could not run.
- `sign` writes `update.json.sig` next to the manifest. It needs three things besides the private key:
  - `--public-key`, the key that copies of Thoron hold. A private key that is not its other half signs
    nothing, so a wrong key file is noticed at the desk.
  - `--previous`, the manifest this one replaces, or `--first` when the channel has none. With
    `--previous` it refuses a manifest whose serial is not higher, whose `published` is earlier, whose
    version is lower, whose channel differs, or whose Thoron version does not move together with the
    build version.
  - a right clock: it refuses a manifest whose `published` is more than 10 minutes ahead of it, and one
    that has expired.
- `--host` (repeatable) sets the allowed hosts; the default is `github.com`.
- `sign` and `verify` use Ed25519 of Thoron's own code (`thoron-common`); nothing else is installed.
- The tool never overwrites a file. Of a file that is no manifest (another file given by mistake), a
  message names at most the keys, never the content.
- A manifest is good for 30 days. Sign a new one (the same release, new dates, the next serial) at every
  release and, when there is none, at the latest a week before the current one expires: `renew` writes it
  from the current one (published now, a higher serial, a later `expires`; the release and its packages
  as they were), then `sign --previous <the current one>` signs it; the two new files take the place of
  the old ones in the newest release. When none is signed in time, every copy
  shows "cannot verify updates" until one is.
- A bad release is stopped with `halt` (ROADMAP P3.29): it writes the last good release, as the manifest it
  was published with has it, in a new manifest that follows the current one (published now, the serial
  after the current one's), and `sign --halt --previous <the current one> --to <the good one>` signs it.
  `sign --halt` keeps every rule of `--previous` but one: the release must be an earlier one than the
  current manifest's, on the same channel; and `--to` holds it to the good release as it was published
  (versions, `critical`, minimum updater and packages), so a halt cannot carry other packages. Copies
  need nothing new for it. A copy still on the good release finds itself current and installs nothing; a
  copy that already took the bad release reads a lower version, which is `downgrade`, and is never sent
  back (threat model U3, U11). The halt names only the good release, so the first release after it is
  signed with `--halted <the bad release's manifest>` as well: its build and Thoron versions must be above
  the halted release's, or the copies on that release would never take it, and the manifest before it
  (`--previous`) must be a halt of that release, because the good release's own manifest reads as the halt
  does. Only that first release takes `--halted`: its renewal and the releases after it follow the fix's
  manifest, which is no halt, and are signed with `--previous` alone. `thoron-release release prepare`
  takes the same option beside `--previous-manifest <the halt>` and holds the two manifests the same way;
  a Linux fix is asked for the update from the good release and from each halted one
  (`--halted-update-check`, `--halted-per-user-update-check`). The procedure is in
  [`SECURITY_RELEASES.md`](../security/SECURITY_RELEASES.md), section 3. From Thoron 0.1.11 the About page
  of a copy on the halted release says that its version is newer than the release Thoron offers now (for
  example because it was halted) and that the fix or the next release comes through updates, and such a
  look counts as a verified one (`last-verified`, ROADMAP P3.32). Any copy newer than the manifest's
  release sees the same words.
- A new release is taken up in turns (ROADMAP P3.29, from Thoron 0.1.11), so a halt still reaches most
  copies before they install the bad release. A look of the browser that would install by itself waits
  this copy's share of `kMostTakeUpWait` (48 hours, fixed in the code, `update_log.h`), counted from the first
  look that saw the release's version (a renewal moves `published` and the serial, never that moment). The
  share is a random number from 0 to 1 drawn on the PC for each release (so the moment a copy downloads
  one release tells the update host nothing of the next) and never sent or logged; a damaged one is drawn
  again, one out of range waits the whole limit, and a first sight dated after the clock (a clock set back)
  counts from now. The share, the release and its first sight are the file `take-up` in the update folder
  (`update_log.h`, `kTakeUpFile`), which every browser of the copy and the daily task of an installed copy
  (ThoronSetup `--scheduled`, exit 11 while it waits) read and write, so as a rule they wait one wait. No
  lock holds it between them: a browser writes it on its own sequence, ThoronSetup in its own process, and
  each replaces the whole file, so when two of them see a new release at the same moment each may draw a
  share and the last write is the one kept; the wait still never passes the limit. The record moves only to
  a newer release (ROADMAP P3.44): the sight of an older one (a halt, or a manifest one part of the copy took
  and another refused as replayed) keeps the record and waits as long, so two parts that see two releases in
  turn never start the wait again. A record that cannot
  be written waits nothing (in the browser and in ThoronSetup alike), rather than a wait drawn again at
  every look. A line the build does not know is let be, so a copy that went back to an older version
  (P3.30) keeps a newer build's share, release and first sight; such lines are not written back when the
  record next changes, and a file over 256 bytes is read as no record. A copy without an update folder (installed for every user) never
  installs by itself and keeps none. A release marked `critical` and a look the person asked for (the
  About page's Check again) never wait. The manifest carries nothing for it (schema 1 is unchanged).
- Nobody has to remember the date: the workflow `signed-files-watch.yml` reads the live `update.json`
  every day with the public key of [`PUBLIC-KEYS.json`](../release/keys/PUBLIC-KEYS.json), and opens an
  issue when the file is missing, does not verify, or runs out in under 10 days. It holds no key.
- Write the file once and leave it alone: an editor or a transfer that changes line ends breaks the
  signature. `build()` and `example --out` write the bytes as they must be; redirecting the output of
  `example` in PowerShell does not, because PowerShell re-encodes what it redirects.

## 11. Left for later stages

- P3.3, P3.19: the C++ reader. It keeps the highest accepted serial per channel outside the profile,
  caps the fetch, and sends no cookies or identifiers.
- P3.2, P2.12: `thoron-release release prepare` packages one variant at a time, so its manifest names one variant.
  A release of several variants needs the build matrix of P2.12 first. Signing the manifest of the same
  release again before it expires (section 10) has no command of its own yet.
- P4.2: schema 1 lists deltas that lead straight to `version`. A chain over releases in between
  would need their deltas too.
- P4.1, 2026-11-16: `thoron-release release prepare --delta-from <older Chrome-bin>` (up to 3) makes the portable
  package's deltas (`thoron-<older>-to-<version>-<variant>-portable.delta`, `thoron-release delta`), lists
  them in `SHA256SUMS`, names them in the manifest under the portable package's `deltas`, and writes their
  sizes in the notes. Installed copies get the full installer; a delta for them would be Chromium's
  differential installer, which is not made yet.
- P4.4: the reference looks up one variant. A processor with AVX2 can also run `sse4`; whether the
  updater falls back to it when `avx2` is missing is decided there.
- P4.6, decided 2026-11-16: the release's own updater applies the release. With `updater_too_old`
  the decision names the release's full package for the copy, when there is one, and never a delta: the
  old updater fetches it, checks its length and SHA-256 against the signed manifest and unpacks it, and
  `--apply` then copies the `thoron_update.exe` of the staged folder out of it, checks the copy against
  its entry in the package's files and hands the apply to it (`components/thoron_update/README.md`). So
  an old updater never runs the swap or a delta of a release it may not apply, and schema 1 needs no new
  key (an old reader refuses unknown keys). What old code still does is fetch, hash and unpack, which is
  why that part stays the smallest. Every updater from this build on hands off on every apply, and no
  release was published before it. The small installer is an updater too: a `min_updater_version` above
  its own build stops it as well, so it is raised only when old updaters must really not be used.
- P4.7, decided 2026-11-16: the signature file still names no key; an updater that trusts several keys
  tries each. A release that moves to a new key publishes a key statement beside the manifest,
  `update.key`: 96 bytes, the new public key (32) and the Ed25519 signature (64) of a key the copy already
  trusts over the 21 bytes `thoron-update-key-v1` and LF, then the new key. A copy that trusts the signing
  key then trusts the new one too, and keeps it; statements are followed as a chain, at most 8; a statement
  no trusted key signed, or one that introduces no key (section 5), is ignored. The purpose prefix keeps a
  statement from ever being taken for a manifest's signature, and the other way round.
  `thoron-update-manifest key-statement` writes one, `check-key-statement` checks it; the drill is
  in `crates/update-manifest/src/tests.rs` (before, `tools/update/tests/test_key_rotation.py`), and the
  updater's own check reads a statement made by the tool
  (`components/thoron_update/key_rotation_unittest.cc`).
- `critical` speaks for this release only. A copy two releases behind does not learn that the release
  it skipped was critical.
- One version per manifest: when a platform ships later than the others, its copies get `no_package`
  until it does.
