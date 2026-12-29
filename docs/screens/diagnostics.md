# Diagnostics and the boxes at the cursor

What a language server says about the code, and the small boxes that open at the cursor. `:help config`, under Diagnostics and Language servers, says what each key does. Pictures: default theme, 100×28 cells, with a scripted stand-in language server.

## What it is for

To read a problem, a function's documentation or its signature without leaving the line you are on.

## States

### Beside the code

A line with a problem has a `•` in the sign column, the range is underlined for errors and warnings, and the message follows the text in the same color, with no fill. A message that doesn't fit ends in `…`.

### A problem (`]d`, `[d`, `<C-w>d`)

A box with a bar in the severity's color and the message, nothing else. Its first line is bold in that color.

![A problem](https://raw.githubusercontent.com/Rue0612/ruvi-media/07d9100d5b17e29b6bf896cca776940a112781e0/ruvi/diagnostics-cursor-box/1-diagnostic-f.png)

Several problems come one under the other, an empty row between them, each with its own color. Long ones wrap at words.

![Several problems](https://raw.githubusercontent.com/Rue0612/ruvi-media/07d9100d5b17e29b6bf896cca776940a112781e0/ruvi/diagnostics-cursor-box/6-several-f.png)

### Documentation (`K`) and signature (`<C-k>`)

The same box, with the bar in the accent color.

![Documentation](https://raw.githubusercontent.com/Rue0612/ruvi-media/07d9100d5b17e29b6bf896cca776940a112781e0/ruvi/diagnostics-cursor-box/2-hover-f.png)

![Signature](https://raw.githubusercontent.com/Rue0612/ruvi-media/07d9100d5b17e29b6bf896cca776940a112781e0/ruvi/diagnostics-cursor-box/4-signature-f.png)

### Menus: code actions and completion

The selected row has its own background. There is no mark before it.

![Code actions](https://raw.githubusercontent.com/Rue0612/ruvi-media/07d9100d5b17e29b6bf896cca776940a112781e0/ruvi/diagnostics-cursor-box/3-actions-f.png)

![Completion](https://raw.githubusercontent.com/Rue0612/ruvi-media/07d9100d5b17e29b6bf896cca776940a112781e0/ruvi/diagnostics-cursor-box/5-completion-f.png)

## Actions

| Action (`config.toml`) | Key | Does |
| --- | --- | --- |
| `diagnostics.float` | `<C-w>d` | All the problems of the line in a box |
| `lsp.hover` | `K` | Documentation |
| `lsp.signature_help` | `<C-k>` in Insert mode | Signature |
| `lsp.code_action` | `gra` | Code actions |

A box closes when the cursor or the text changes, or when its mode ends. A list too tall for the screen says how much of it shows, as `1–10 of 24`.

## Colors

`diagnostic_error_fg`, `diagnostic_warn_fg`, `diagnostic_info_fg`, `diagnostic_hint_fg`: the mark, the underline, the messages and the bar. `float_border_fg`: the bar of the other boxes. `cursorline_bg`: the fill. `dialog_selected_bg`: the selected row.

## Idea or terminal

Any front end keeps: the box holds only its text, sits at the cursor and takes no key; severity is told by color beside the code and in the box. Only the terminal forces the one-cell bar and the mark being a character.

Without colors (`NO_COLOR`) the severity is written: `E`, `W`, `I` or `H` beside the code, and `E:` and so on before a message.

## Choices

- The box is the shared one of [decision 0099](../decisions/0099-one-look-for-every-box.md), with no title and no keys.
- `•` and not `●`, so that an error doesn't look like a breakpoint.
- The message's code (`E0308`) and source are left out of the box. The command line says the code after `]d`.

## Not built yet

The panel with all of a file's problems on `<leader>q`. Today that key opens the location list.
