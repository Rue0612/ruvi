# ruvi brand guide

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="./svg/ruvi-wordmark-dark.svg">
  <img alt="ruvi wordmark: the name in lowercase with the block cursor on the r" src="./svg/ruvi-wordmark-light.svg" height="96">
</picture>

This guide has the ruvi mark and the rules both marks share. ruvi-harness has [its own guide](https://github.com/Rue0612/ruvi-harness/blob/main/docs/brand/README.md).

## The mark

| Light | Dark |
|---|---|
| <img alt="ruvi app icon, light" src="./svg/ruvi-icon-light.svg" width="180"> | <img alt="ruvi app icon, dark" src="./svg/ruvi-icon-dark.svg" width="180"> |

A letter and the editor's block cursor: one idea, one shape, readable at 16 px.

## Every letter is in the icon

Inspired by the Toyota emblem, which hides every letter of its name.

<img alt="The letters in the ruvi mark: r, u, v, i" src="./guide/letters.svg" width="640">

- **r** is the r.
- **u** is the edge of the cursor: its two sides and bottom.
- **v** is the cut inside the cursor.
- **i** is the whole cursor.

## Why

- **Cursor:** it is the block the terminal really draws in normal mode, so the icon and the editor match.
- **V:** it hints at a cut ruby. A full gem would point to Ruby on Rails.
- **Dark corners:** the cursor stays the brightest thing, as on screen.
- **Purple:** normal mode's color in ruvi's own themes, so the cursor is in normal mode in the icon too. It is darker on a light background, where the theme's own shade is hard to see. The first color was an orange, and with it the icon looked like that of another product for terminal users.
- **JetBrains Mono:** its r has no foot, so it stays simple next to the cursor.
- **Lowercase "ruvi":** that is the whole name. "IDE" only fits in a tagline.

## Construction

<img alt="Construction of the ruvi mark: two 600 by 1320 cells, baseline at 1020, V two thirds of the cell width deep" src="./guide/construction.svg" width="620">

- Two JetBrains Mono 500 cells of 600 × 1320 units: 1020 above the baseline, 300 below.
- The V is two thirds of the cell width deep, and at most 45% of its height.
- The icon is the mark on a tile, with a corner radius of 22%.

## Colors

Flat only. Nothing is lighter than the cursor.

| Role | Light | Dark | Used for |
|---|---|---|---|
| Background | <img alt="" src="./guide/swatch-background-light.svg" width="20"> `#F4F2EC` | <img alt="" src="./guide/swatch-background-dark.svg" width="20"> `#17181C` | icon tile, terminal |
| Text | <img alt="" src="./guide/swatch-text-light.svg" width="20"> `#1D1E22` | <img alt="" src="./guide/swatch-text-dark.svg" width="20"> `#ECE9E2` | the r, the name |
| Cursor | <img alt="" src="./guide/swatch-cursor-light.svg" width="20"> `#B03AD6` | <img alt="" src="./guide/swatch-cursor-dark.svg" width="20"> `#E285FE` | cursor, V, harness dots |
| Corners | <img alt="" src="./guide/swatch-corners-light.svg" width="20"> `#74208F` | <img alt="" src="./guide/swatch-corners-dark.svg" width="20"> `#9A3FB8` | dark corners of the V |
| Muted | <img alt="" src="./guide/swatch-muted-light.svg" width="20"> `#8E8B83` | <img alt="" src="./guide/swatch-muted-dark.svg" width="20"> `#6B6A66` | hints |

They are for marks, icons and docs. In the editor, colors come from the theme.

## Wordmark

JetBrains Mono 500, lowercase. The cursor sits on a letter, as in normal mode, and that letter takes the background color.

| Light | Dark |
|---|---|
| <img alt="ruvi wordmark, light" src="./svg/ruvi-wordmark-light.svg" height="72"> | <img alt="ruvi wordmark, dark" src="./svg/ruvi-wordmark-dark.svg" height="72"> |

The files hold outlines, so no font is bundled. Its license (OFL 1.1) doesn't cover artwork.

## Icon sizes

| | 16 px | 24 px | 32 px | 48 px | 64 px | 128 px | 256 px |
|---|---|---|---|---|---|---|---|
| Light | <img alt="ruvi 16 px light" src="./png/ruvi-16-light.png" width="16"> | <img alt="ruvi 24 px light" src="./png/ruvi-24-light.png" width="24"> | <img alt="ruvi 32 px light" src="./png/ruvi-32-light.png" width="32"> | <img alt="ruvi 48 px light" src="./png/ruvi-48-light.png" width="48"> | <img alt="ruvi 64 px light" src="./png/ruvi-64-light.png" width="64"> | <img alt="ruvi 128 px light" src="./png/ruvi-128-light.png" width="128"> | <img alt="ruvi 256 px light" src="./png/ruvi-256-light.png" width="256"> |
| Dark | <img alt="ruvi 16 px dark" src="./png/ruvi-16-dark.png" width="16"> | <img alt="ruvi 24 px dark" src="./png/ruvi-24-dark.png" width="24"> | <img alt="ruvi 32 px dark" src="./png/ruvi-32-dark.png" width="32"> | <img alt="ruvi 48 px dark" src="./png/ruvi-48-dark.png" width="48"> | <img alt="ruvi 64 px dark" src="./png/ruvi-64-dark.png" width="64"> | <img alt="ruvi 128 px dark" src="./png/ruvi-128-dark.png" width="128"> | <img alt="ruvi 256 px dark" src="./png/ruvi-256-dark.png" width="256"> |

The 16 px icon is drawn pixel by pixel, so the V stays sharp. [`png/`](./png/) also has 512 and 1024 px.

## Animation

<img alt="ruvi is typed, then the cursor goes back to the r and blinks" src="./guide/animation.gif" width="248">

- Only characters a terminal can show, so it runs anywhere.
- The name is typed (140 ms per letter), then the cursor goes back to the r and blinks (600 ms).
- The V shows from the second blink. From the start, it was too much at once.

## Don't

- Add a gradient, or anything lighter than the cursor.
- Use rubies or gems, the Rust gear, or a leaf.
- Copy the marks of Vim, Neovim, Helix or Zed.
- Stretch or rotate the mark, or change its font.

## Files

Each has a `light` and a `dark` version, named after the background. They are the source of truth: edit both together.

| File in [`svg/`](./svg/) | What |
|---|---|
| `ruvi-icon` | App icon, 24 px and up |
| `ruvi-icon-16` | App icon, 16 px |
| `ruvi-mark` | The mark with no tile |
| `ruvi-wordmark` | The name |

[`guide/`](./guide/) holds the pictures of this page.
