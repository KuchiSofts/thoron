# Security Policy

Security is Thoron's first priority. Thank you for helping keep its users safe.

## Supported versions

| Version | Supported |
|---|---|
| The latest release | ✅ |
| Any older release | - |

Thoron aims to ship within **7 days** of a Chrome release that fixes an actively exploited
vulnerability, and within **14 days** of each new Chrome major version (see [ROADMAP](ROADMAP.md#release-policy)).
How such a release is made is in [`docs/security/SECURITY_RELEASES.md`](docs/security/SECURITY_RELEASES.md).

## Reporting a vulnerability

**Please report privately.** Never use public issues, pull requests or discussions for security
problems.

1. Use GitHub's private reporting: **[Report a vulnerability](https://github.com/KuchiSofts/thoron/security/advisories/new)**.
2. Include:
   - the affected Thoron version and OS;
   - the steps to reproduce;
   - the impact;
   - and, if you have one, a proof of concept.
3. We **acknowledge within 72 hours** and keep you updated as we investigate.
4. Coordinated disclosure: we ask for up to **90 days** to fix the issue before public disclosure,
   or less once a fix has shipped. We credit reporters in the advisory and the changelog, unless you
   prefer to stay anonymous.

### What goes where

| The problem is in... | Report it to |
|---|---|
| Thoron's own code: updater, import, packaging, portable encryption, Thoron patches | Thoron (above) |
| Chromium itself | The Chromium project at https://issues.chromium.org (security template). We will pick up the fix and credit you. |
| Upstream Thorium patches | Thoron (above). We will coordinate with the Thorium project. Thorium's own policy is in its repository: https://github.com/Alex313031/thorium/blob/main/SECURITY.md |
| uBlock Origin (if installed in an existing profile) | Its authors: https://github.com/gorhill/uBlock |

## Review wanted

The passphrase lock of the portable copy is waiting for a review by someone outside the project.
[Issue #128](https://github.com/KuchiSofts/thoron/issues/128) says what to read and how to get the code
without a Chromium checkout. A review of the updater or of the import from other browsers is just as
welcome (sections 4 and 5 of the [threat model](docs/security/THREAT_MODEL.md)).

A vulnerability goes through the [private report](#reporting-a-vulnerability), never in a comment on
the issue. If you are not sure whether a finding is one, report it privately too. Design feedback,
questions and review notes can be comments on the issue.

## How releases will be protected

Every release since the first (0.1.5) has traceable builds, signed checksums, signed self-updates, built-in ad
and phishing/malware blocking, and the portable passphrase lock (with per-update profile snapshots on the
portable updater's command line; since 0.1.11 the browser also takes one before a new major version opens the
profiles, ROADMAP P3.27). The upstream audit, the binary policy and the automated Chrome Releases watch run on every change.

- Every release is built from a tagged commit, with build details in `BUILDINFO.json`.
- `SHA256SUMS` and the update manifest are signed (Ed25519). The updater verifies the signature before
  reading anything, refuses older (downgrade) or expired manifests, and verifies every file's SHA-256.
- Every upstream or Chromium change merged into Thoron is first audited with
  [`tools/audit`](tools/audit/README.md) (in place now). It checks:
  - added binaries (including executables disguised as images);
  - submodule changes;
  - network endpoints;
  - remote-execution and persistence patterns;
  - changes to security features.

  A human reviews every finding.
- An extension bundled with a release is pinned by SHA-256 to the author's official release, its CRX3
  RSA signature is verified, and its ID is checked against the expected author key
  (`thoron-audit crx-id --expect <id>`); Chromium verifies the signature again at install time. No
  release bundles one now: Thoron adblock replaced the bundled uBlock Origin (ROADMAP P5.24).
- Thoron only contacts its update manifest and package URLs for itself, and sends no telemetry (see
  ROADMAP **S.10**).
- The updater never writes inside your profile. A portable copy's updater can take a verified snapshot of
  the profile before an update and put it back on a rollback. Since Thoron 0.1.11 the browser takes one by
  itself at the first start of a new major version, before it opens the profiles (ROADMAP P3.27, P3.39).
  From Thoron 0.1.12 a copy installed for one user can go back to the release it ran before from its About
  page, once it has updated from a release it recorded, and from 0.1.13 so can a portable copy.
- What the updater, the import and portable encryption defend against, and what they do not, is in
  [`docs/security/THREAT_MODEL.md`](docs/security/THREAT_MODEL.md).
- Every Windows program of a release is checked for ASLR, DEP, Control Flow Guard and hardware shadow stacks
  before it can ship; what each one stops and what 0.1.5 has is in
  [`docs/security/MITIGATIONS.md`](docs/security/MITIGATIONS.md) (ROADMAP **S.20**).
- Thoron's own parsers (the update manifest, its key statements and delta list, the adblock engine, the
  portable key files and the open tabs list) run under libFuzzer with AddressSanitizer every week, an hour
  each, and every crash becomes a test once fixed. How it runs is in
  [`docs/security/FUZZING.md`](docs/security/FUZZING.md); the last report is
  [`docs/security/fuzzing/LATEST.md`](docs/security/fuzzing/LATEST.md) (ROADMAP **S.22**).
- The repository itself is watched by GitHub: CodeQL code scanning of the Rust code and the workflows on every
  pull request and change to `main`, Dependabot alerts for dependencies with a known vulnerability, and secret
  scanning with push protection.

## Security history inherited from Thorium

Credit: **Alex313031** and the Thorium project. Major vulnerabilities that Thorium fixed, as listed in
the original Thorium security policy:

- libwebp WebP bug [CVE-2023-4863](https://nvd.nist.gov/vuln/detail/CVE-2023-4863): fixed in M117
- libvpx VP8 bug [CVE-2023-5217](https://nvd.nist.gov/vuln/detail/CVE-2023-5217): fixed in M117
- USB data validation bug [CVE-2023-5482](https://github.com/advisories/GHSA-7cjp-92p9-vr97): fixed in M120
- USB integer overflow bug [CVE-2023-5849](https://github.com/advisories/GHSA-pq78-6h8h-rcf4): fixed in M120
- Use-after-free bug [CVE-2024-4671](https://nvd.nist.gov/vuln/detail/CVE-2024-4671): fixed in M124
