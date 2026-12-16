# ruvi brand guide

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="./svg/ruvi-wordmark-dark.svg">
  <img alt="ruvi wordmark: the name in lowercase with the block cursor on the r" src="./svg/ruvi-wordmark-light.svg" height="96">
</picture>

The ruvi mark is a lowercase **r** next to the editor's own block cursor, in rust orange.
**ruvi harness**, the agent side ([ruvi-harness](https://github.com/Rue0612/ruvi-harness)),
uses the same cursor while it is still being assembled.

The project's name is **ruvi**, written in lowercase in the mark and the wordmark.

## The marks

| | ruvi | ruvi harness |
|---|---|---|
| Light | <img alt="ruvi app icon, light" src="./svg/ruvi-icon-light.svg" width="180"> | <img alt="ruvi harness app icon, light" src="./svg/ruvi-harness-icon-light.svg" width="180"> |
| Dark | <img alt="ruvi app icon, dark" src="./svg/ruvi-icon-dark.svg" width="180"> | <img alt="ruvi harness app icon, dark" src="./svg/ruvi-harness-icon-dark.svg" width="180"> |
| | The r and the editor's block cursor, with the dark-corners V at its foot. | The same pair, with the cursor still being built: a piece is missing and dots come off it. |

## Why it looks this way

### One idea: the letter and the cursor

The mark is the editor at its simplest: a letter with the block cursor next
to it. It follows editors with a simple mark, such as Neovim: one idea,
one shape, and still readable at 16 px.

### Every letter of the name is in the mark

Like the Toyota emblem, which hides every letter of its name, the mark spells
the name it stands for.

| Letter | ruvi | ruvi harness |
|---|---|---|
| r | the letter itself | the letter itself |
| u | the cursor's two sides and bottom | the cursor's two sides and bottom |
| v | the V cut in the cursor's foot | missing: the cursor isn't finished, so the V isn't cut yet |
| i | the cursor itself, one tall stroke | the cursor itself |
| h | | the cursor with its top-right piece gone, tall on the left and lower on the right; at small sizes the braille `⣷` |

So ruvi hides r, u, v and i. ruvi harness keeps r, u and i, loses the v and
gains the h: the same cursor, still being built.

<picture><source media="(prefers-color-scheme: dark)" srcset="./svg/ruvi-mark-dark.svg"><img alt="ruvi mark: r, u, v and i" src="./svg/ruvi-mark-light.svg" width="128"></picture> <picture><source media="(prefers-color-scheme: dark)" srcset="./svg/ruvi-harness-mark-dark.svg"><img alt="ruvi harness mark: r, u, i and h" src="./svg/ruvi-harness-mark-light.svg" width="128"></picture>

### The V: a hint of a ruby

The V makes the cursor feel like a cut ruby, with a single cut in a flat
block. A full ruby or gem drawing was dropped because it points to Ruby on
Rails. The top and the V point are one solid shape and the corners are darker,
never lighter, so the cursor stays the brightest thing in the mark, as it is
on screen.

### The harness cursor: rust and work in progress

The harness cursor has the same shape with a piece missing and dots coming
off it. It reads two ways: the cursor rusting, for Rust, and the cursor still
being assembled, for AI agents doing work in progress. The dots follow the
icon's rounded corner, as if they were bending around it.

### Small sizes stay apart

At 16 px the 13 dots disappear and the two icons would look the same. So at
32 px and below the harness cursor turns into one braille cell, `⣷`: ruvi
stays solid and the harness reads as dotted. The 16 px icons are drawn pixel
by pixel for the same reason.

| | ruvi | ruvi harness |
|---|---|---|
| 16 px, actual size | <img alt="ruvi 16 px icon" src="./png/ruvi-16-dark.png" width="16"> <img alt="ruvi 16 px icon, light" src="./png/ruvi-16-light.png" width="16"> | <img alt="ruvi harness 16 px icon" src="./png/ruvi-harness-16-dark.png" width="16"> <img alt="ruvi harness 16 px icon, light" src="./png/ruvi-harness-16-light.png" width="16"> |
| 16 px, enlarged 4 times | <img alt="ruvi 16 px icon enlarged" src="./svg/ruvi-icon-16-dark.svg" width="64"> <img alt="ruvi 16 px icon enlarged, light" src="./svg/ruvi-icon-16-light.svg" width="64"> | <img alt="ruvi harness 16 px icon enlarged" src="./svg/ruvi-harness-icon-16-dark.svg" width="64"> <img alt="ruvi harness 16 px icon enlarged, light" src="./svg/ruvi-harness-icon-16-light.svg" width="64"> |

### Rust orange

The orange ties the mark to Rust, the language ruvi is written in. It is close
to Rust's orange but not the same color, and there is no gear, to stay clear
of the Rust trademark.

### The cursor is the real cursor

The block has the exact size of the cursor ruvi asks the terminal for, one full
JetBrains Mono cell. The mark and the editor show the same cursor.

### JetBrains Mono

The mark is made of two monospace cells, like the terminal. JetBrains Mono's r
has no foot, like the first sketch of the mark; fonts whose r has slab feet
were dropped.

### The name

The name is just **ruvi**, from "Rue's vi". "IDE" is not part of it and may
appear only in a tagline. In the wordmark the cursor sits on the r, as in
normal mode; in **ruvi harness** it is being built on the h.

### Terminal-only animations

The animations use only characters a terminal cell can show, so they run in
any terminal. Braille dots are what many command-line loading spinners use,
and they are good for taking the cursor apart and building words. The V shows only from the cursor's second blink: with it from the start,
the animation showed too much at once.

## Construction

<img alt="Construction of the ruvi mark: two 600 by 1320 cells, baseline at 1020, V two thirds of the cell width deep" src="./guide/construction.svg" width="620">

- The r and the cursor are two JetBrains Mono 500 cells side by side. A cell is 600 × 1320 font units: 1020 above the baseline, 300 below.
- That is exactly the block cursor ruvi asks the terminal for in normal mode (`ESC [2 q`), so the cursor never changes proportion.
- The V is two thirds of the cell width deep, capped at 45 % of its height. The top and the V point are one solid orange shape; the two lower corners are dark orange.
- Harness: the pair is scaled to 84 %, the cursor is cut on a 4 × 9 grid, the top-right piece is gone, and 13 square dots trail off it, following the icon's rounded corner.
- App icon: the mark on a tile in the background color, corner radius 22 % of the side.

## Colors

Flat colors only. Nothing is ever lighter than the cursor.

| Role | Light | Dark | Used for |
|---|---|---|---|
| Background | <img alt="" src="./guide/swatch-background-light.svg" width="20"> `#F4F2EC` | <img alt="" src="./guide/swatch-background-dark.svg" width="20"> `#17181C` | icon tile, terminal |
| Text | <img alt="" src="./guide/swatch-text-light.svg" width="20"> `#1D1E22` | <img alt="" src="./guide/swatch-text-dark.svg" width="20"> `#ECE9E2` | the r, the name |
| Cursor | <img alt="" src="./guide/swatch-cursor-light.svg" width="20"> `#D4571F` | <img alt="" src="./guide/swatch-cursor-dark.svg" width="20"> `#E2622A` | cursor, V, dots |
| Corners | <img alt="" src="./guide/swatch-corners-light.svg" width="20"> `#9C3A12` | <img alt="" src="./guide/swatch-corners-dark.svg" width="20"> `#A8431A` | the V's dark corners |
| Muted | <img alt="" src="./guide/swatch-muted-light.svg" width="20"> `#8E8B83` | <img alt="" src="./guide/swatch-muted-dark.svg" width="20"> `#6B6A66` | hints, secondary text |

These values are for the marks, icons and documentation. Inside the editor every
color still comes from the theme ([AGENTS.md](../../AGENTS.md) rule 4); no code
uses these values.

## Font and name

JetBrains Mono 500, lowercase, for both the mark and the name.
In the name the cursor sits on a letter as in normal mode: on the **r** in `ruvi` (with the V), on the **h** in `ruvi harness` (rust cursor). The letter under it shows in the background color.

The files in this folder hold the letters as outlined paths; no font file is
bundled. JetBrains Mono is under the SIL Open Font License 1.1, whose FAQ says
artwork made with an OFL font is not covered by the OFL.

Light:

| Height | ruvi | ruvi harness |
|---|---|---|
| 96 px | <img alt="ruvi wordmark, light" src="./svg/ruvi-wordmark-light.svg" height="96"> | <img alt="ruvi harness wordmark, light" src="./svg/ruvi-harness-wordmark-light.svg" height="119"> |
| 48 px | <img alt="ruvi wordmark, light" src="./svg/ruvi-wordmark-light.svg" height="48"> | <img alt="ruvi harness wordmark, light" src="./svg/ruvi-harness-wordmark-light.svg" height="60"> |
| 28 px | <img alt="ruvi wordmark, light" src="./svg/ruvi-wordmark-light.svg" height="28"> | <img alt="ruvi harness wordmark, light" src="./svg/ruvi-harness-wordmark-light.svg" height="35"> |
| 18 px | <img alt="ruvi wordmark, light" src="./svg/ruvi-wordmark-light.svg" height="18"> | <img alt="ruvi harness wordmark, light" src="./svg/ruvi-harness-wordmark-light.svg" height="22"> |

Dark:

| Height | ruvi | ruvi harness |
|---|---|---|
| 96 px | <img alt="ruvi wordmark, dark" src="./svg/ruvi-wordmark-dark.svg" height="96"> | <img alt="ruvi harness wordmark, dark" src="./svg/ruvi-harness-wordmark-dark.svg" height="119"> |
| 48 px | <img alt="ruvi wordmark, dark" src="./svg/ruvi-wordmark-dark.svg" height="48"> | <img alt="ruvi harness wordmark, dark" src="./svg/ruvi-harness-wordmark-dark.svg" height="60"> |
| 28 px | <img alt="ruvi wordmark, dark" src="./svg/ruvi-wordmark-dark.svg" height="28"> | <img alt="ruvi harness wordmark, dark" src="./svg/ruvi-harness-wordmark-dark.svg" height="35"> |
| 18 px | <img alt="ruvi wordmark, dark" src="./svg/ruvi-wordmark-dark.svg" height="18"> | <img alt="ruvi harness wordmark, dark" src="./svg/ruvi-harness-wordmark-dark.svg" height="22"> |

## Icons at every size

Which drawing each size uses:

| Size (px) | ruvi | ruvi harness |
|---|---|---|
| 512 and 1024 | the 256 px vector | the 256 px vector |
| 48 to 256 | vector with the V | vector with the dots |
| 24 and 32 | vector with the V | vector with the braille cursor `⣷` |
| 16 | hand-placed pixels, with the V | hand-placed pixels, braille `⣷` with 2 × 2 px dots |

Each icon below is shown at its actual size; 512 and 1024 px are in [`png/`](./png/).

| | 16 px | 24 px | 32 px | 48 px | 64 px | 128 px | 256 px |
|---|---|---|---|---|---|---|---|
| ruvi, light | <img alt="ruvi 16 px light" src="./png/ruvi-16-light.png" width="16"> | <img alt="ruvi 24 px light" src="./png/ruvi-24-light.png" width="24"> | <img alt="ruvi 32 px light" src="./png/ruvi-32-light.png" width="32"> | <img alt="ruvi 48 px light" src="./png/ruvi-48-light.png" width="48"> | <img alt="ruvi 64 px light" src="./png/ruvi-64-light.png" width="64"> | <img alt="ruvi 128 px light" src="./png/ruvi-128-light.png" width="128"> | <img alt="ruvi 256 px light" src="./png/ruvi-256-light.png" width="256"> |
| ruvi, dark | <img alt="ruvi 16 px dark" src="./png/ruvi-16-dark.png" width="16"> | <img alt="ruvi 24 px dark" src="./png/ruvi-24-dark.png" width="24"> | <img alt="ruvi 32 px dark" src="./png/ruvi-32-dark.png" width="32"> | <img alt="ruvi 48 px dark" src="./png/ruvi-48-dark.png" width="48"> | <img alt="ruvi 64 px dark" src="./png/ruvi-64-dark.png" width="64"> | <img alt="ruvi 128 px dark" src="./png/ruvi-128-dark.png" width="128"> | <img alt="ruvi 256 px dark" src="./png/ruvi-256-dark.png" width="256"> |
| ruvi harness, light | <img alt="ruvi-harness 16 px light" src="./png/ruvi-harness-16-light.png" width="16"> | <img alt="ruvi-harness 24 px light" src="./png/ruvi-harness-24-light.png" width="24"> | <img alt="ruvi-harness 32 px light" src="./png/ruvi-harness-32-light.png" width="32"> | <img alt="ruvi-harness 48 px light" src="./png/ruvi-harness-48-light.png" width="48"> | <img alt="ruvi-harness 64 px light" src="./png/ruvi-harness-64-light.png" width="64"> | <img alt="ruvi-harness 128 px light" src="./png/ruvi-harness-128-light.png" width="128"> | <img alt="ruvi-harness 256 px light" src="./png/ruvi-harness-256-light.png" width="256"> |
| ruvi harness, dark | <img alt="ruvi-harness 16 px dark" src="./png/ruvi-harness-16-dark.png" width="16"> | <img alt="ruvi-harness 24 px dark" src="./png/ruvi-harness-24-dark.png" width="24"> | <img alt="ruvi-harness 32 px dark" src="./png/ruvi-harness-32-dark.png" width="32"> | <img alt="ruvi-harness 48 px dark" src="./png/ruvi-harness-48-dark.png" width="48"> | <img alt="ruvi-harness 64 px dark" src="./png/ruvi-harness-64-dark.png" width="64"> | <img alt="ruvi-harness 128 px dark" src="./png/ruvi-harness-128-dark.png" width="128"> | <img alt="ruvi-harness 256 px dark" src="./png/ruvi-harness-256-dark.png" width="256"> |

## Animations

GitHub can't play them here, so they are described in words. Terminal animations use only characters a cell can hold: letters, and braille (U+2800–U+28FF) drawn with square dots. The cursor blinks every 600 ms (lit, then dark, like GTK); typing is 140 ms per letter.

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
- [`guide/`](./guide/): the pictures this guide uses (construction drawing, color swatches)

The files were drawn once by a script and are the source of truth; edit them
together and keep the light and dark versions in step.
