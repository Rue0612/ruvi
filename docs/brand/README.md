# ruvi brand guide

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="./svg/ruvi-wordmark-dark.svg">
  <img alt="ruvi wordmark: the name in lowercase with the block cursor on the r" src="./svg/ruvi-wordmark-light.svg" height="96">
</picture>

The ruvi mark is a lowercase **r** next to the editor's own block cursor, in rust orange.
**ruvi harness**, the agent side ([ruvi-harness](https://github.com/Rue0612/ruvi-harness)),
uses the same cursor while it is still being assembled.

The project's name is **ruvi**, written in lowercase in the mark and the wordmark.

## Marks

| | ruvi | ruvi harness |
|---|---|---|
| Large (48 px and up) | r + cursor with the dark-corners V | r + cursor with the top-right piece missing and 13 square dots floating off it |
| Small (24 and 32 px) | same vector | r + the cursor as one braille cell, `⣷` (top-right dot missing, reads as an h) |
| 16 px | hand-placed pixels, with the V | hand-placed pixels, braille `⣷` with 2 × 2 px dots |

| ruvi | ruvi harness |
|---|---|
| <img alt="ruvi app icon" src="./png/ruvi-128-dark.png" width="128"> | <img alt="ruvi harness app icon" src="./png/ruvi-harness-128-dark.png" width="128"> |

### Construction

- The r and the cursor are two JetBrains Mono 500 cells side by side. A cell is 600 × 1320 font units: 1020 above the baseline, 300 below.
- That is exactly the block cursor ruvi asks the terminal for in normal mode (`ESC [2 q`), so the cursor never changes proportion.
- The V is two thirds of the cell width deep, capped at 45 % of its height. The top and the V point are one solid orange shape; the two lower corners are dark orange.
- Harness: the pair is scaled to 84 %, the cursor is cut on a 4 × 9 grid, the top-right piece is gone, and 13 square dots trail off it, following the icon's rounded corner.
- App icon: the mark on a tile in the background color, corner radius 22 % of the side.
- Hidden letters: the r, the u of the cursor's sides, the v at its foot and the i of the cursor itself.

## Colors

Flat colors only. Nothing is ever lighter than the cursor.

These values are for the marks, icons and documentation. Inside the editor every
color still comes from the theme ([AGENTS.md](../../AGENTS.md) rule 4); no code
uses these values.

| Role | Light | Dark | Used for |
|---|---|---|---|
| Background | `#F4F2EC` | `#17181C` | icon tile, terminal |
| Text | `#1D1E22` | `#ECE9E2` | the r, the name |
| Cursor | `#D4571F` | `#E2622A` | cursor, V, dots |
| Corners | `#9C3A12` | `#A8431A` | the V's dark corners |
| Muted | `#8E8B83` | `#6B6A66` | hints, secondary text |

## Font

JetBrains Mono 500, lowercase, for both the mark and the name.
In the name the cursor sits on a letter as in normal mode: on the **r** in `ruvi` (with the V), on the **h** in `ruvi harness` (rust cursor). The letter under it shows in the background color.

The files in this folder hold the letters as outlined paths; no font file is
bundled. JetBrains Mono is under the SIL Open Font License 1.1, whose FAQ says
artwork made with an OFL font is not covered by the OFL.

## Animations

Terminal animations use only characters a cell can hold: letters, and braille (U+2800–U+28FF) drawn with square dots. The cursor blinks every 530 ms; typing is 140 ms per letter.

- **ruvi, command line:** `ruvi` is typed, the cursor walks back to the r and keeps blinking. The first blink is the plain block; from the second on it lights with the V (an imitation: the hardware cursor can't draw the V). The letter under the cursor shows in reverse video.
- **ruvi harness, command line:** `ruvi` is typed, the cursor moves to the h's cell, comes apart into a braille spinner (`⣾⣽⣻⢿⡿⣟⣯⣷`, 70 ms per frame) while `arness` settles out of dots, then blinks on the h, rebuilding `⣀ ⣤ ⣶ ⣷` from the bottom each time it lights.

ruvi itself draws no start screen. A start screen (home) is left to a separate
plugin, so users can pick or replace it.

## Don't

- Add a facet or highlight lighter than the cursor, or a gradient.
- Use ruby or gem imagery, the Rust gear (trademark), or a leaf.
- Copy the Vim, Neovim, Helix or Zed marks.
- Stretch, rotate, or change the font of the mark.

## Files

Each file comes in a `light` and a `dark` version, named after the background it sits on.

- [`svg/ruvi-icon-{light,dark}.svg`](./svg/): ruvi app icon, vector (24 px and up)
- [`svg/ruvi-icon-16-{light,dark}.svg`](./svg/): ruvi app icon, pixel drawing
- [`svg/ruvi-harness-icon-{light,dark}.svg`](./svg/): harness app icon with dots (48 px and up)
- [`svg/ruvi-harness-icon-small-{light,dark}.svg`](./svg/): harness app icon in braille (24 and 32 px)
- [`svg/ruvi-harness-icon-16-{light,dark}.svg`](./svg/): harness app icon, pixel drawing
- [`svg/ruvi-mark-*.svg`, `svg/ruvi-harness-mark-*.svg`](./svg/): the mark without the tile
- [`svg/ruvi-wordmark-*.svg`, `svg/ruvi-harness-wordmark-*.svg`](./svg/): the name with the cursor, outlined
- [`png/{ruvi,ruvi-harness}-{16,24,32,48,64,128,256,512,1024}-{light,dark}.png`](./png/): app icons, each size using the drawing above

The files were drawn once by a script and are the source of truth; edit them
together and keep the light and dark versions in step.
