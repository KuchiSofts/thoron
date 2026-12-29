# The browser's source

Thoron's changes to the browser are a patch series on top of [Thorium](https://github.com/Alex313031/thorium)'s,
which is itself a patch series on top of Chromium. This folder holds Thoron's part:

| File | What it is |
|---|---|
| `UPSTREAM.json` | The upstream repository and the one commit Thoron builds on, the Chromium version, and the git tree hash of the finished build tree |
| `overlay/` | Every file Thoron adds or changes on top of that commit, byte for byte |
| `REMOVED.txt` | The upstream files Thoron leaves out |

Upstream's own files are not copied here. The build fetches them at the pinned commit.

## Check it or rebuild the tree

```shell
git init upstream
git -C upstream fetch --depth 1 https://github.com/gz83/thorium <commit>
cargo run -q --release -p thoron-build -- source-tree verify --upstream upstream --source source
cargo run -q --release -p thoron-build -- source-tree materialize --upstream upstream --source source --out <new folder>
```

`<commit>` is the `commit` of `UPSTREAM.json`. It is fetched by its id: one commit is all the build needs, and a
clone would stop having it if upstream rewrote its branches again.

`verify` puts the overlay on the pinned commit and compares the tree hash with the one on record, so a
changed, missing or extra file is noticed. `materialize` writes the build tree that
[`docs/build/WINDOWS.md`](../docs/build/WINDOWS.md) then applies to Chromium.

## Nothing is withheld

Every file of the series is published here, so `materialize` writes the whole build tree from this folder and
the pinned commit (ROADMAP **P2.25**). Until 2026-12-12 two files were recorded by their hash only; the owner
decided both that day:

- `other/thorium-default-api-keys.patch` is left out of the series and listed in `REMOVED.txt`: it carried
  Google API credentials that are not Thoron's, and Thoron ships without them (ROADMAP **L.8**).
- `other/thorium-build-config-and-simd.patch` is the version without the 36 lines from an author who
  publishes no licence, Thorium's and Chromium's text only (BSD-3-Clause; ROADMAP **L.1**,
  [`docs/legal/UNLICENSED_PATCHES.md`](../docs/legal/UNLICENSED_PATCHES.md), section 6).

## Licences and credit

Every patch names its origin, author and licence in its header. The inventory is in
[`docs/legal/PATCH_LICENSES.md`](../docs/legal/PATCH_LICENSES.md), the credits in
[`CREDITS.md`](../CREDITS.md) and the licence texts in [`NOTICE`](../NOTICE).
