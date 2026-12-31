# Diagnostics and the boxes at the cursor

What a language server says about the code, and the small boxes that open at the cursor. `:help config`, under Diagnostics and Language servers, says what each key does. Pictures: the `catppuccin-mocha` theme, 100×28 cells, with a scripted stand-in language server.

## What it is for

To read a problem, a function's documentation or its signature without leaving the line you are on.

## States

### Beside the code

A line with a problem has a `•` in the sign column, the range is underlined for errors and warnings, and the message follows the text in the same color, with no fill. Several messages follow one another, worst first. A message that doesn't fit ends in `…` at the edge.

![Messages as plain text](https://raw.githubusercontent.com/Rue0612/ruvi-media/2b34a8a77b8c91460e84e15ed969244b5a664406/ruvi/diagnostic-blocks/2-plain.png)

A theme can put messages on flat blocks instead (`diagnostic_blocks`), and `diagnostic_style` in `config.toml` chooses one way for every theme. A block has a blank at each side, and a blank parts it from the next.

![Messages on blocks](https://raw.githubusercontent.com/Rue0612/ruvi-media/2b34a8a77b8c91460e84e15ed969244b5a664406/ruvi/diagnostic-blocks/1-blocks.png)

A plugin's message, or why a debugged program stopped, is under its line and wraps to the window. On a block, all its lines are one, as wide as the longest; the `╰─` that leads to it is outside.

![Under the line, plain text](https://raw.githubusercontent.com/Rue0612/ruvi-media/2b34a8a77b8c91460e84e15ed969244b5a664406/ruvi/diagnostic-blocks/6-under-plain.png)

![Under the line, on blocks](https://raw.githubusercontent.com/Rue0612/ruvi-media/2b34a8a77b8c91460e84e15ed969244b5a664406/ruvi/diagnostic-blocks/5-under-blocks.png)

### A problem (`]d`, `[d`, `<C-w>d`)

A box with a bar in the severity's color and the message, nothing else. Its first line is bold, in the color of ordinary text.

![A problem](https://raw.githubusercontent.com/Rue0612/ruvi-media/05418c5dc28dee2be10506f795a3d3c796b4f97b/ruvi/box-colors/problem.png)

Several problems come one under the other, an empty row between them, each with its own bar. Long ones wrap at words.

![Several problems](https://raw.githubusercontent.com/Rue0612/ruvi-media/05418c5dc28dee2be10506f795a3d3c796b4f97b/ruvi/box-colors/several-problems.png)

### Documentation (`K`) and signature (`<C-k>`)

The same box, with the bar in the accent color. Code in it has the colors of its language: the one its block names, or the file's. A link is its text alone, without the address, since nothing in the box opens it.

![Documentation](https://raw.githubusercontent.com/Rue0612/ruvi-media/1b29eea01c04f2d3b8f1b62d9f85b8dbbae67d55/ruvi/doc-links/after.png)

A box by the cursor with more lines than fit says which ones it shows and `C-d/C-u`, the keys that scroll it without entering it.

![A long box by the cursor, scrolled](https://raw.githubusercontent.com/Rue0612/ruvi-media/ca62c63929a1da6e3cef564f469e08ec0803e1c7/ruvi/stitch-20261230/466-depois-2.png)

The signature is one line, above the cursor's. It opens as the arguments of a call are typed, and stays with the completion menu, which is below. With no room above, it goes below; with no room left beside the menu, it waits. The parameter being typed is underlined and bold.

![Signature](https://raw.githubusercontent.com/Rue0612/ruvi-media/0ac35e2e4fe6e643dbefa25b7677241d96ccdcad/ruvi/signature-while-typing/1-typing.png)

![Signature above, completion menu below](https://raw.githubusercontent.com/Rue0612/ruvi-media/0ac35e2e4fe6e643dbefa25b7677241d96ccdcad/ruvi/signature-while-typing/2-with-menu.png)

### Menus: code actions and completion

The selected row has its own background. There is no mark before it. In completion, the letters the typed word matched stand out, and the types are muted and start in one column. A name that still needs an import has its path there instead of the type.

![Code actions](https://raw.githubusercontent.com/Rue0612/ruvi-media/07d9100d5b17e29b6bf896cca776940a112781e0/ruvi/diagnostics-cursor-box/3-actions-f.png)

![Completion](https://raw.githubusercontent.com/Rue0612/ruvi-media/d9e5bf29703742b203ae19b51365a154147176b1/ruvi/float-details/3-completion-f.png)

![Names that need an import, among others that don't](https://raw.githubusercontent.com/Rue0612/ruvi-media/b05c3d21ab3ef77e47d7b1c7586571f4ae10aec3/ruvi/automatic-imports/1-menu.png)

A file path lists its folder, folders first, each entry with its file icon. Without a Nerd Font, `dir` and `fil` take their place.

![The folder of a path](https://raw.githubusercontent.com/Rue0612/ruvi-media/c834b1973c8d7d060ec87a3c7be785b75f1f7759/ruvi/path-completion/1-folder.png)

### All of a file's problems (`<leader>q`)

A panel under the code, above the statusline. It says "Problems" and how many there are of each severity, then one row for each: the mark, the line and column, the message and its code. Below the rows are the keys. It is as tall as its entries need, up to 10, and never more than half the screen. A longer list scrolls.

![The problems panel](https://raw.githubusercontent.com/Rue0612/ruvi-media/7d7e7d54632125366686d11e5808c9dd1453a67b/ruvi/diagnostics-panel/1-problems-f.png)

`<CR>` goes to the entry and leaves the panel open.

![After going to an entry](https://raw.githubusercontent.com/Rue0612/ruvi-media/7d7e7d54632125366686d11e5808c9dd1453a67b/ruvi/diagnostics-panel/2-after-enter-f.png)

### The other lists (quickfix and location)

The same panel. The title is what filled the list, the count is of entries and files, and each row has the file, the line and column, and the text.

![References](https://raw.githubusercontent.com/Rue0612/ruvi-media/7d7e7d54632125366686d11e5808c9dd1453a67b/ruvi/diagnostics-panel/3-references-f.png)

## Actions

| Action (`config.toml`) | Key | Does |
| --- | --- | --- |
| `diagnostics.float` | `<C-w>d` | All the problems of the line in a box |
| `lsp.hover` | `K` | Documentation |
| `lsp.signature_help` | `<C-k>` in Insert mode | Show or hide the signature |
| `lsp.code_action` | `gra` | Code actions |
| `diagnostics.to_loclist` | `<leader>q` | The problems panel |
| | `j` / `k` in a panel | Move between entries |
| | `<CR>` in a panel | Go to the entry |
| `window.close` | `<Esc>` in a panel | Close it |

A box closes when the cursor or the text changes, or when its mode ends. The signature stays while its call is typed. A list too tall for the screen says how much of it shows, as `1–10 of 24`.

## Colors

`diagnostic_error_fg`, `diagnostic_warn_fg`, `diagnostic_info_fg`, `diagnostic_hint_fg`: the mark, the underline, the bar and the message beside the code, as its text or as its block. `float_fg`: the message in a box ([decision 0131](../decisions/0131-the-colors-of-boxes-have-keys.md)). `diagnostic_*_block_bg`: a block of another color than the mark. Its text is the color of the theme that reads best on it, 4.5:1 or more. `float_border_fg`: the bar of the other boxes. `cursorline_bg`: the fill. `syntax.*`: code in a box. `dialog_match_fg`, or `statusline_mode_bg`: matched letters. `plugin_muted_fg`: types in completion. `dialog_selected_bg`: the selected row.

## Idea or terminal

A list is a fixed panel, not a split ([decision 0051](../decisions/0051-no-splits-in-the-terminal.md)): Ruvi places it, and the screen keeps one statusline. `[windows] lists = "tab"` opens it in its own tab instead. A front end keeps the title, the counts, the rows and the keys.

Any front end keeps: the box holds only its text, sits at the cursor and takes no key; severity is told by color beside the code and in the box. Only the terminal forces the one-cell bar and the mark being a character.

Without colors (`NO_COLOR`) the severity is written: `E`, `W`, `I` or `H` beside the code, and `E:` and so on before a message, which has no block.

## Choices

- A theme chooses between plain text and flat blocks for messages ([decision 0123](../decisions/0123-a-theme-can-draw-messages-as-blocks.md)).
- The box is the shared one of [decision 0099](../decisions/0099-one-look-for-every-box.md), with no title and no keys.
- `•` and not `●`, so that an error doesn't look like a breakpoint.
- The message's code (`E0308`) and source are left out of the box. The command line says the code after `]d`.
