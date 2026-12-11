# Thoron brand assets

## The logo: "Vortex"

A ring of three turning blades in one hue, violet in three depths, around a violet core, with a white
band between them. It sits in the family of the round emblems of Chromium-based browsers, a coloured ring
around a core, and is drawn its own way: the blades have curved edges, so the ring seems to turn, and
the colour is Thoron's violet. It replaces "Radiant Core" (2026-11-07), whose idea it keeps: a core with
three arcs around it. Redrawn on 2026-11-11 at the owner's request for a mark closer to that family,
"unique, modern but classic, professional". The owner chose it on 2026-11-11 from three candidates of
that study (it was shown as "Vortex Mono"); all three are in [`concepts/2026-11-11/`](concepts/2026-11-11/); the earlier logo and its concepts are in
[`concepts/`](concepts/).

| File | Use |
|---|---|
| `thoron-logo.svg` | Primary colour logo |
| `thoron-logo-small.svg` | The same logo for 16 to 32 px: a wider white band (from radius 96 to 144 of 512) and a slightly smaller core, so the band stays 1.5 px wide at 16 px, where the primary drawing's blurs into the blades |
| `thoron-logo-mono.svg` | Single-colour mark on a transparent background (three blades with gaps and the core), for monochrome or symbolic icons; recolour as needed |
| `thoron-logo-mono-white.svg` | The same mark in white, 24 px: the small mark next to the title of the settings, history, downloads and extensions pages in dark mode (the identity step puts it in place of Chromium's) |
| `png/thoron_<size>.png`, `thoron.ico` | Generated raster sizes (16-512 px) and the Windows multi-size icon: regenerate, never edit by hand |
| `social/thoron-social-preview.png` (1280 x 640), `social/thoron-release-banner.png` (1280 x 320), each with its `.svg` | The repository's social preview (GitHub, Settings, Social preview) and the banner at the top of every release's notes: regenerate, never edit by hand |
| `png/thoron_wordmark.png`, `png/thoron_wordmark_white.png` | The mark plus the name "thoron" (342 x 64), dark and white text, where Chromium shows a product wordmark: regenerate, never edit by hand |

### Concepts for a new icon in indigo (ROADMAP B.6, 2026-12-11)

Three concepts in a deeper indigo, each using the whole of its square, in
[`concepts/2026-12-11/`](concepts/2026-12-11/) with a sheet of every size on light and dark
([`preview.png`](concepts/2026-12-11/preview.png)); the owner chooses one, then the pipeline below makes every
asset from it:

- **A, Indigo Vortex**: the Vortex as it is, in indigo `#A5B4FC` to `#1E1B4B`, grown to the edge of its square.
- **B, Indigo Tile**: the blades in white and pale indigo on a rounded indigo tile that fills the square, the
  core white inside an indigo ring; a tile reads the same on any background.
- **C, Indigo Orbit**: the blades to the edge around a deep indigo band and a glowing core, no white.

Until one is chosen the Vortex below stays the logo.

Colours: light violet `#B097FA` to `#9A80E6`, violet `#894EEF` to `#7235DA`, deep violet `#5E34A0` to
`#461B89` (each blade a soft gradient), core `#6D28D9`, band `#FFFFFF`.

**Design rules:**
- The mark has no text (the wordmark adds the name next to it).
- It must stay legible at 16 px.
- The white band between ring and core is at least 1.5 px at every size: the 16, 24 and 32 px icons come from
  `thoron-logo-small.svg` for that reason.
- No shape of another browser's logo is reused: Chrome's and Chromium's ring is cut by straight lines
  that touch the inner circle; Thoron's blades have curved edges.
- It works on light and dark backgrounds.

## Regenerating the raster icons

```shell
cargo run -q -p thoron-branding -- export-icons --svg branding/thoron/thoron-logo.svg --out branding/thoron --small-svg branding/thoron/thoron-logo-small.svg
cargo run -q -p thoron-branding -- export-icons --svg branding/thoron/thoron-logo.svg --out branding/thoron --sizes 252 504 70 150
cargo run -q -p thoron-branding -- wordmark --svg branding/thoron/thoron-logo.svg --out branding/thoron/png
cargo run -q -p thoron-branding -- social --svg branding/thoron/thoron-logo.svg --out branding/thoron/social
```

## Licence

The Thoron logo artwork is © 2026 KuchiSofts, licensed under
[Creative Commons Attribution 4.0 International (CC BY 4.0)](https://creativecommons.org/licenses/by/4.0/).
The logo is original artwork and is not derived from the Thorium, Chromium or Chrome logos. Thorium's own logos remain the
work of Alex313031; see [`CREDITS.md`](../../CREDITS.md) and [`NOTICE`](../../NOTICE).
