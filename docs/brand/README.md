# ruvi brand guide

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="./svg/ruvi-wordmark-dark.svg">
  <img alt="ruvi wordmark: the name in lowercase with the block cursor on the r" src="./svg/ruvi-wordmark-light.svg" height="96">
</picture>

The name is **ruvi**, always lowercase. "IDE" is not part of it, only of a tagline.

## The marks

| | ruvi | ruvi harness |
|---|---|---|
| Light | <img alt="ruvi app icon, light" src="./svg/ruvi-icon-light.svg" width="180"> | <img alt="ruvi harness app icon, light" src="./svg/ruvi-harness-icon-light.svg" width="180"> |
| Dark | <img alt="ruvi app icon, dark" src="./svg/ruvi-icon-dark.svg" width="180"> | <img alt="ruvi harness app icon, dark" src="./svg/ruvi-harness-icon-dark.svg" width="180"> |
| | The r and the editor's block cursor, with a V cut in its foot. | The same pair, with the cursor still being built. |

- **Letters:** the mark spells its name. In ruvi, the cursor's sides and bottom make the u, the cut is the v and the stroke is the i. In ruvi harness there is no v, and the missing corner makes the h.
- **Orange:** a nod to Rust, but not Rust's own color, and never with a gear, because of the trademark.
- **Cursor:** exactly the block the terminal draws, so the mark and the editor match.
- **Harness dots:** the cursor is rusting, or still being assembled by agents.

## Construction

<img alt="Construction of the ruvi mark: two 600 by 1320 cells, baseline at 1020, V two thirds of the cell width deep" src="./guide/construction.svg" width="620">

- Two JetBrains Mono 500 cells of 600 × 1320 units, 1020 above the baseline.
- The V is two thirds of the cell width deep, and at most 45% of its height. The lower corners are darker, never lighter.
- Harness: scaled to 84%, cut on a 4 × 9 grid, with 13 square dots that follow the icon's corner.
- Icon: the mark on a tile, with a corner radius of 22%.

## Colors

Flat only. Nothing is lighter than the cursor.

| Role | Light | Dark |
|---|---|---|
| Background | <img alt="" src="./guide/swatch-background-light.svg" width="20"> `#F4F2EC` | <img alt="" src="./guide/swatch-background-dark.svg" width="20"> `#17181C` |
| Text | <img alt="" src="./guide/swatch-text-light.svg" width="20"> `#1D1E22` | <img alt="" src="./guide/swatch-text-dark.svg" width="20"> `#ECE9E2` |
| Cursor, V and dots | <img alt="" src="./guide/swatch-cursor-light.svg" width="20"> `#D4571F` | <img alt="" src="./guide/swatch-cursor-dark.svg" width="20"> `#E2622A` |
| Corners of the V | <img alt="" src="./guide/swatch-corners-light.svg" width="20"> `#9C3A12` | <img alt="" src="./guide/swatch-corners-dark.svg" width="20"> `#A8431A` |
| Muted text | <img alt="" src="./guide/swatch-muted-light.svg" width="20"> `#8E8B83` | <img alt="" src="./guide/swatch-muted-dark.svg" width="20"> `#6B6A66` |

They are for marks, icons and docs. In the editor, colors come from the theme.

## Font

JetBrains Mono 500, lowercase. The cursor sits on the **r** of `ruvi` and on the **h** of `ruvi harness`, and the letter under it takes the background color. The files hold outlines, so no font is bundled. Its license (OFL 1.1) doesn't cover artwork.

| | ruvi | ruvi harness |
|---|---|---|
| Light | <img alt="ruvi wordmark, light" src="./svg/ruvi-wordmark-light.svg" height="48"> | <img alt="ruvi harness wordmark, light" src="./svg/ruvi-harness-wordmark-light.svg" height="60"> |
| Dark | <img alt="ruvi wordmark, dark" src="./svg/ruvi-wordmark-dark.svg" height="48"> | <img alt="ruvi harness wordmark, dark" src="./svg/ruvi-harness-wordmark-dark.svg" height="60"> |

## Icon sizes

| Size (px) | ruvi | ruvi harness |
|---|---|---|
| 48 and up | vector | vector with dots |
| 24 and 32 | vector | braille cursor `⣷` |
| 16 | pixel drawing | pixel drawing, braille `⣷` |

Small sizes use the braille cell because the dots disappear there. Every size is in [`png/`](./png/).

## Animations

They use only characters a terminal can show. The cursor blinks every 600 ms, and typing takes 140 ms per letter.

- **ruvi:** the name is typed, then the cursor goes back to the r and blinks. The V shows from the second blink.
- **ruvi harness:** `ruvi` is typed, the cursor becomes a braille spinner (`⣾⣽⣻⢿⡿⣟⣯⣷`, 70 ms per frame) while `arness` forms from dots, then it blinks on the h, rebuilding `⣀ ⣤ ⣶ ⣷`.

## Don't

- Add a gradient, or anything lighter than the cursor.
- Use rubies or gems, the Rust gear, or a leaf.
- Copy the marks of Vim, Neovim, Helix or Zed.
- Stretch or rotate the mark, or change its font.

## Files

Each has a `light` and a `dark` version, named after the background. They are the source of truth: edit both together.

| File in [`svg/`](./svg/) | What |
|---|---|
| `ruvi-icon`, `ruvi-harness-icon` | App icons |
| `ruvi-harness-icon-small` | Harness icon in braille |
| `ruvi-icon-16`, `ruvi-harness-icon-16` | 16 px icons |
| `ruvi-mark`, `ruvi-harness-mark` | The mark with no tile |
| `ruvi-wordmark`, `ruvi-harness-wordmark` | The name |

[`guide/`](./guide/) holds the pictures of this page.
