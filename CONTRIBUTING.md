# Contributing to Thoron

Thank you for helping build Thoron. This guide keeps the project secure, honest and well credited.
Please also read our [Code of Conduct](CODE_OF_CONDUCT.md).

## Before you start

- Look at the [roadmap](ROADMAP.md) and reference the task ID (for example **P3.14**) in your pull
  request.
- Security problems go through the private process in [`SECURITY.md`](SECURITY.md), never through
  public issues.
- A review of the code by someone outside the project is wanted: see "Review wanted" in
  [`SECURITY.md`](SECURITY.md#review-wanted).

## Commit messages

Use one of these prefixes; the release-notes generator groups changes by them:

| Prefix | For |
|---|---|
| `sec:` | security fixes and hardening |
| `perf:` | performance and resource use |
| `fix:` | bug fixes |
| `ui:` | user interface and branding |
| `build:` | build, packaging, release tooling |
| `docs:` | documentation only |

Example: `fix: keep tab group colours when importing from Edge (P3.15)`

## Definition of done

A change is complete only when **all** of these are true:

1. Tests: new behaviour has tests that failed before the change and pass after it. For the tools in `crates/`
   run `cargo fmt --all --check`, `cargo clippy --workspace --all-targets -- -D warnings` and
   `cargo test --workspace`, plus any browser tests for the area. Thoron's tools are written in Rust.
2. Security review: you have checked for new network endpoints, binaries, flags, permissions and
   data paths, and explained them in the PR.
3. Docs updated in the same change:
   - `README.md` if anything user-facing changed;
   - `ROADMAP.md`: tick the task, set `· ✅ YYYY-MM-DD`, update `Last updated`, and add any new work
     you discovered. Then run `cargo run -q -p thoron-docs -- roadmap` to refresh the README's
     roadmap section (the linter fails if you forget);
   - `CHANGELOG.md`: an entry under `## [Unreleased]`;
   - `CREDITS.md` / `NOTICE` if code came from someone else;
   - any affected file under `docs/`.
4. Linter and binary policy pass: `cargo run -q -p thoron-docs -- check --private` and
   `cargo run -q -p thoron-audit -- binary-policy` (no prebuilt or proprietary binaries in the repository).

## Copyright and attribution

- Never remove or alter an existing copyright header or licence file.
- New code files start with:
  `Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the LICENSE file.`
  Use the comment syntax of the language.
- Patches taken from other projects keep their original headers and add these lines to the patch
  description:

  ```text
  Origin: <project name and URL of the original patch>
  Author: <original author>
  License: <SPDX identifier of the original licence>
  ```

- Only take code whose licence is known and compatible. If you are unsure, ask in the PR first.
- Credit people: add new upstream sources to `CREDITS.md` and their licence to `NOTICE`.

## Content standards

Thoron is a professional product. Nothing in the code, assets, commit messages, pull requests or
hidden "Easter egg" pages may contain sexual, NSFW, hateful or otherwise offensive material, or link
to it.

- Every new or changed image must be reviewed by a maintainer before merging. That covers
  icons, illustrations, screenshots and anything embedded as data inside patches.
- `thoron-audit audit-diff --strict` fails on adult terms and sites, both in added text and in file
  names. It is a safety net, not a replacement for review.
- Thoron ships no hidden pages or Easter eggs (see ROADMAP **S.11**).

## Merging upstream or Chromium

Every upstream merge is audited first:

```shell
# Audit only what upstream added since our last common commit (not our own divergence):
cargo run -q -p thoron-audit -- audit-diff . "$(git merge-base HEAD <upstream-ref>)" <upstream-ref> --section all --strict
```

A `--strict` failure is not automatically malicious, but **every finding must be reviewed by a person**,
with the outcome noted in the PR.

## Privacy rules

- Never commit browser profile files, keys, tokens, crash dumps, or personal paths and emails.
- Commit with your **GitHub noreply** e-mail address.
- Test builds always use a separate profile: `--user-data-dir=<temporary folder>`.

## Ideas and questions

- An idea for Thoron goes to [Discussions, Ideas](https://github.com/KuchiSofts/thoron/discussions/categories/ideas).
  Others can vote on it and add their own case. An idea we take becomes a roadmap task, and the person who
  first proposed it here is credited by their GitHub name, unless they ask not to be.
- A question about using or building Thoron goes to
  [Discussions, Q&A](https://github.com/KuchiSofts/thoron/discussions/categories/q-a).
- A bug goes to [Issues](https://github.com/KuchiSofts/thoron/issues/new/choose), with the version from
  the About page (menu, Help, About Thoron) and the steps that show it.
- Please write in English, so everyone can follow and search.
- A screenshot as PNG or JPEG is welcome. Attach no crash dump, log or file from your profile: they can hold
  passwords, cookies and history. Quote an error message in a line or two instead.
- Write nothing personal: no names, account names, e-mail addresses or PC names.
- No archives, installers, office files or links to downloads, please: we do not open them.

## How changes from outside are handled

A browser is trusted with passwords, payments and private browsing, so nothing enters it unread.

- Every pull request from outside is read in full by a maintainer before anything from it is built or run: its
  checks do not start until a maintainer allows them. It is read for characters and text a person does not
  see, for changes to the build, the workflows and the dependencies, and for anything that reaches the network
  or a person's data.
- An accepted change is often written again by the maintainers, in the project's style and with its own tests,
  instead of merging the branch. You are credited for it by your GitHub name, unless you ask not to be: in
  [`CREDITS.md`](CREDITS.md), in the changelog, and in the pull request or discussion where it started. Names
  follow the [content standards](#content-standards) like everything else here.
- A pull request that changes workflows, build scripts, dependencies or the release tools needs a maintainer to
  ask for it first. Open an idea in Discussions before you spend time on one.
- Nobody from the project will ever ask you for a password, a token or remote access, in public or in private.

## Pull requests

- Keep each PR focused on one roadmap task where possible.
- Describe what changed, why, how you tested it, and the security impact.
- PRs that don't meet the definition of done will be asked to update before review.
