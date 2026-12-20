# Anyway Audio logo

This is a temporary logo, picked on 2026-12-20, and a designer may redraw it later. In it, the
Corner mark is drawn around the word: a rule above, a rule on the left, and the full stop of
"anyway." is the mark's route square. The product name follows in regular weight.

Everything is drawn on one grid. One unit is 1/16 of the Corner mark, and the word's x-height
is 16 units. The rules are 2 units thick, and the full stop is a 6 x 6 square. The type is
Inter Display Bold and Regular, outlined to paths, so no font needs to be installed. Inter is
under the SIL Open Font License 1.1 (`OFL-Inter.txt`).

## Files

| File | What it is |
| --- | --- |
| `h-<product>-{black,white,current}.svg` | Horizontal lockup: `anyway. audio`, `route`, `stream`, `control` |
| `h-<product>-r3-*.svg` | The same with 3-unit rules, for large sizes only (see below) |
| `s-audio-*.svg`, `s-audio-r3-*.svg` | Stacked lockup, with "audio" under "anyway." |
| `corner-{black,white,current}.svg` | The Corner mark alone, for favicons, avatars and app icons |
| `corner-favicon.svg` | The Corner mark, black, and white when the browser is dark |
| `avatar-white-on-black.png`, `avatar-black-on-white.png` | 512 x 512 px, for the GitHub organisation and social profiles |

`-current` files fill with `currentColor`, for inline use in a page that switches between
light and dark, as the routing page's header does.

## Use

- **Black and white only.** Use black on white or white on black, and nothing else: no
  colours, tints, gradients, outlines or shadows. Red is kept for errors on the routing page.
- **Clear space:** leave at least 8 units on every side, which is the distance from the outer
  edge of a rule to the word. Nothing else goes in that space.
- **Minimum sizes:**
  - Horizontal lockup: 1 px a unit, so 30 px tall. The routing page's header uses this size.
  - Corner mark: 16 px. At 16, 32 and 64 px every edge falls on a whole pixel.
- **Rule weight:** use the 2-unit files up to 3 px a unit. From 3 px a unit up (a lockup
  91 px tall or more), use the `-r3` files, whose rules are 3 units thick. The thin rules look
  weak next to the bold letters at those sizes. The grid does not change: the rules grow
  inward, and the word, the square and the ends of the rules stay where they are.
- Don't redraw, respace, re-set or stretch the logo. Use the files as they are.
- The Corner mark alone stands for Anyway Audio as a whole, not for one product.

The source files and the generator are kept outside this repository: `tools/final.py`
builds every SVG from the font and the grid.
