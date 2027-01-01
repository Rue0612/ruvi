# Screens

One page per screen of Ruvi, written so that the same screen can be built again in another front end, such as a graphical one. Today the terminal is the only one.

A page doesn't repeat what [`docs/decisions/`](../decisions/README.md) and `:help` say in full. It links to them and keeps what a front end needs: what is on the screen, its states, what you can do, and the colors.

| Screen | Page |
| --- | --- |
| Main window | [main-window.md](main-window.md) |
| Command line and search | [command-line.md](command-line.md) |
| Earlier messages, and what a program printed | [messages.md](messages.md) |
| What doesn't work (`:checkhealth`) | [health.md](health.md) |
| Comparing two files | [diff.md](diff.md) |
| Questions, and the box every screen uses | [questions.md](questions.md) |
| Right-click menu | [context-menu.md](context-menu.md) |
| Windows of plugins, and the home screen | [plugin-windows.md](plugin-windows.md) |
| Chat of a plugin | [chat.md](chat.md) |
| Review of an agent's work | [review.md](review.md) |
| List of pull requests | [list-pull-requests.md](list-pull-requests.md) |
| Reading a pull request | [read-pull-request.md](read-pull-request.md) |
| File tree | [file-tree.md](file-tree.md) |
| Diagnostics, documentation, signature, completion and lists | [diagnostics.md](diagnostics.md) |
| Debugger | [debug.md](debug.md) |
| Key hints | [key-hints.md](key-hints.md) |
| Packages (`:packages`) | [packages.md](packages.md) |
| A map of cards, its board and its timeline | [board.md](board.md) |
| The parts of a program | [program-parts.md](program-parts.md) |
| Search | [pickers.md](pickers.md) |
| Messages, `:s` and rename | [messages-and-substitute.md](messages-and-substitute.md) |
| Tray icon of the services | [tray-icon.md](tray-icon.md) |

## What a page holds

1. **What it is for.**
2. **States,** each with a picture of the real screen.
3. **Actions,** by the name used in `config.toml`, with the default key.
4. **Colors,** by theme key. A front end never picks a color of its own.
5. **Idea or terminal.** What any front end must keep, and what only the terminal forces.
6. **Choices:** what was decided, and what was rejected, with links.
7. **Not built yet,** and known gaps.

## Easy to read

Rules for every screen, new or changed. They come from the preview of `:s`, which was hard to read until it followed them.

- **Contrast:** 4.5:1 or more between any text and its background, text that is off or less important too. 3:1 for a line that parts two areas. `UiTheme::muted_on` and `UiTheme::readable` give a gray that reads on its box, and `BlockRow::fg` a text on the selected row. Test a new box as `theme_box_contrast_tests.rs` does.
- **Not by color alone:** a state has a mark, bold text or a word besides its color. Look at the screen in grayscale.
- **Same columns:** what belongs together lines up. Code shown near its file keeps the file's columns for numbers and text.
- **Few backgrounds:** two in one area at most. Part things with an empty row or a line before adding another one.
- **The bar is for boxes** that float over the screen. A strip that is part of the editor, at its edge, has none.
- **Say it once:** the same text isn't highlighted in two places.

## Keeping a page current

A pull request that changes a screen updates its page and replaces the pictures that changed. The pictures are in [`ruvi-media`](https://github.com/Rue0612/ruvi-media), like the ones of pull requests, linked by commit, so this repository doesn't grow with them.
