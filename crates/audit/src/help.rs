// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The usage lines and help texts, as Python's argparse (3.12) prints them for these programs at 80 columns.

pub const AUDIT_DIFF_USAGE: &str = "usage: thoron-audit audit-diff [-h]
                               [--section {files,hosts,patterns,security,all}]
                               [--json] [--strict]
                               repo base target
";
pub const AUDIT_DIFF_HELP: &str = "usage: thoron-audit audit-diff [-h]
                               [--section {files,hosts,patterns,security,all}]
                               [--json] [--strict]
                               repo base target

Security audit of everything a revision ADDS relative to a base revision.

Run before every upstream merge and before every release:
    thoron-audit audit-diff REPO BASE TARGET [--section files|hosts|patterns|security|all]
                            [--json] [--strict]
--strict exits 1 when non-image binaries, submodule changes, .gitmodules changes, CI workflow changes
or high-risk patterns are added; every such finding needs a human review.

Robustness (hostile input is expected here): the file list comes from `git diff --raw -z`, file
contents are read by blob id (never by path, never through the user's diff/textconv settings),
added lines of modified files come from a blob-to-blob diff parsed by hunk line counts, and text is
split on \"\\n\" only.

positional arguments:
  repo
  base
  target

options:
  -h, --help            show this help message and exit
  --section {files,hosts,patterns,security,all}
  --json                machine-readable output
  --strict              exit 1 on binaries, submodule/.gitmodules changes, CI
                        workflow changes or high-risk patterns
";

pub const BINARY_POLICY_USAGE: &str = "usage: thoron-audit binary-policy [-h] [--root ROOT] [--allowlist ALLOWLIST]
";
pub const BINARY_POLICY_HELP: &str = "usage: thoron-audit binary-policy [-h] [--root ROOT] [--allowlist ALLOWLIST]

Repository binary policy (ROADMAP L.6).

The repository carries no prebuilt executables, libraries, packages or archives unless
`tools/audit/binary_allowlist.txt` records the file's SHA-256, licence and source. Proprietary
blobs that may not be redistributed (the Widevine CDM, Flash Player) are never allowed, listed or
not. Binaries are recognised by their content, so a renamed executable is still caught. Only
tracked files are checked; build output is ignored.

Allowlist format, one file per line, tab-separated:  <sha256>  <path>  <licence>  <source>
    thoron-audit binary-policy [--root .] [--allowlist tools/audit/binary_allowlist.txt]
--root defaults to the git repository of the current folder (the current folder outside one).
Exit status 1 on any problem.

options:
  -h, --help            show this help message and exit
  --root ROOT
  --allowlist ALLOWLIST
";

pub const PATCH_DELTA_USAGE: &str = "usage: thoron-audit patch-delta [-h] [--show] [--json]
                                repo base target [paths ...]
";
pub const PATCH_DELTA_HELP: &str = "usage: thoron-audit patch-delta [-h] [--show] [--json]
                                repo base target [paths ...]

What changed INSIDE the patch files between two revisions.

Upstream is a patch series, so most of its commits change patch files. A refreshed patch differs in
every hunk header and index line although it makes the same change; a patch with one new line looks
no different in a diffstat. This tool compares what each patch does:

    same      the patch adds and removes the same lines in the same files; only context, offsets
              or index lines moved
    changed   lines the patch adds or removes were gained or lost (--show prints them)
    added, deleted

    thoron-audit patch-delta REPO BASE TARGET [PATH ...] [--show] [--json]

BASE and TARGET are commits or trees, so a folder of patches can be compared with upstream's:
    thoron-audit patch-delta . <upstream commit> HEAD:source/overlay other/<name>.patch --show

Like audit-diff it only reads: the file list comes from `git diff --raw -z`, contents are read by
blob id, and each hunk is consumed by the line counts its header declares, so a line that looks like a
header cannot hide a change. Lines outside the hunks (file names, modes, binary payloads, the text
above the first file) are compared as well; only `index` lines and hunk headers are left out.

positional arguments:
  repo
  base
  target
  paths       only these patch files (paths as in the trees)

options:
  -h, --help  show this help message and exit
  --show      print the lines a changed patch gained or lost
  --json      machine-readable output
";
