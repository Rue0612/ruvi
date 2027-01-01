# Editing, Visual Mode, Registers & Undo

## Insert and Normal edits

- `i` / `a` / `I` / `A` / `o` / `O` — Enter Insert mode (`<Esc>` or `<C-[>` leaves it)
- `gi` / `gI` — Insert where you last left Insert mode / in the first column
- `R` — Replace mode: each character replaces one, and `<BS>` brings the old one back
- `]<Space>` / `[<Space>` — Add an empty line below / above
- `x` / `X` — Delete the character under / before the cursor (`<Del>` is `x`)
- `D` / `C` / `Y` — Delete / change / yank to the end of the line
- `r{char}` — Replace a character
- `s` / `S` — Replace characters / lines
- `J` / `gJ` — Join lines with / without a space
- `~` — Toggle case
- `<C-a>` / `<C-x>` — Add / subtract `[count]` on the next number of the line (decimal, `0x`, `0b`)
- `p` / `P` — Paste after / before; `gp` / `gP` also go after the pasted text
- `.` — Repeat the last change

## Operators

`[count]["reg]<operator>[count]<motion|text-object>`

- `d` — Delete (`dd` a line)
- `c` — Change (`cc` a line)
- `y` — Yank (`yy` a line)
- `>` / `<` — Indent / dedent (`>>`, `<<`) by `shiftwidth`; in Visual mode a count gives the levels (`2>`)
- `gu` / `gU` / `g~` — Lowercase / uppercase / toggle case (`guu`, `gUU`, `g~~` a line); `g?` is Rot13
- `gc` — Comment or uncomment (`gcc` a line). After another operator, `gc` is the comment block around the cursor (`dgc`)
- `!` — Pass the lines through a program that you type next (`!!` a line), such as `sort` (`:help :!`). `.` doesn't run it again

The file type gives the comment style. In a kind of file without comments, or that Ruvi doesn't know, `gc` says so and changes nothing. Ruvi doesn't have `=`, `gq`, `gw`, `g@` and `zf` yet: they take their motion and say so.

## Visual Mode

- `v` — Characters. `$` and `l` at the end of a line take the line break too (`v$d` joins the next line)
- `V` — Lines
- `<C-v>` — Block (`I` / `A` insert on every row)
- `d` `x` / `c` `s` / `y` — Delete / change / yank (`Y`, `S`: whole lines)
- `r{char}`, `~`, `J`, `>`, `<`, `p` — As in Normal mode, on the selection
- `u` / `U`, `gc`, `!` — Lowercase / uppercase, comment, pass the lines through a program
- `I` / `A` — Insert at the start of the first line / after the cursor
- `D` / `X`, `C` / `R` — Delete / change whole lines (`D` and `C` of a block reach the ends of its lines)
- `<C-a>` / `<C-x>` — Add to / subtract from the first number of each line; `g<C-a>` / `g<C-x>` add one more on each line
- `gn` / `gN` — Extend to the next / previous search match
- `o` / `O` — Swap the two ends
- `gv` — Select the last selection again

## Registers and macros

- `"a`..`"z` — Named registers (`"A`..`"Z` append)
- `""`, `"0`, `"1`..`"9`, `"+`, `"*`, `"_`, `"/`, `":`, `".`, `"%` — Special registers
- `:reg [names]` — Show what the registers hold: all, or the named ones (`:reg ab`). `^J` is a line break and `^I` a tab. `:messages` doesn't keep it
- `clipboard = "unnamedplus"` (default) — Yanks go to the system clipboard
- `q{reg}` — Record a macro (`q` stops); `@{reg}` / `@@` replays it
- A macro stops at the first command that fails, such as `j` on the last line or `f;` where there is no `;`, and its repeats stop with it. So `99@q` runs `@q` as far as it goes
- After `q`, a key that names no register (`<leader>`, `]c`) does its own work

## Undo & Redo

- `u` — Undo (`:undo`)
- `<C-r>` — Redo (`:redo`). The cursor goes where the change found it, or to the first line that changed
- `g-` / `g+` — Go to the text before / after, in the order the changes were made. `:earlier [N]` / `:later [N]` do the same
- `:undo {N}` — Go to the text that change `N` left; `:undo 0` is the oldest. The message of `g-` tells the numbers (`Change 3 of 5`)
- `:earlier 10m` / `:later 10m` — Go by time, counted from the last change, to the change made closest to it: `s`, `m`, `h`, `d`
- `:earlier 1f` / `:later 1f` — Go to the text of the previous / next save, or to the oldest / newest text when there is none

A change made after an undo doesn't lose the ones undone: `u` and `<C-r>` no longer reach them, but `g-`, `:undo {N}` and `:earlier` do. They stay in memory until the file closes and are never saved: `history.undo` keeps only what `u` and `<C-r>` reach. Changes from another session have no time, so `:earlier 10m` doesn't count them.

A whole `:s` is one undo step.

## Invisible characters

A character that draws nothing, or reorders the text around it, shows its code in the theme's error colors: `<U+200B>`, `<U+202E>`. That holds for files, reviews, maps, names, messages and questions. The file doesn't change: the cursor takes a code as one character, or as part of the letter it follows, and `x` deletes it.

- Emoji stay whole: `👨‍👩‍👧`, `❤️`, `1️⃣`.
- Accents and right-to-left letters show as usual. Only the characters that change the direction, or join letters, show their code.

## Indentation (`syntax_indent = true`, the default)

With a grammar that has `indents.scm` (see `:help treesitter`), a new line is indented by the code around it, as nvim-treesitter does it:

- `o`, `O`, `<CR>` and `cc` start the line at the right level.
- Typing `}`, `)` or `]` as the first character of a line moves it back. Each language adds its own: `else` in Lua and Python, `end` in Lua, `:` in Python.
- A line left with only its indent is emptied when you leave Insert mode.

Without such a grammar, or with `syntax_indent = false`, a new line copies the indent of the line it came from.

## Auto Pairs (`autopairs = true`, the default)

Works like nvim-autopairs, in Insert mode:

- `(` `[` `{` `"` `` ` `` and `'` add their closing half. Not before a letter, a digit, `%`, `'`, `[`, `"`, `.`, `` ` `` or `$`, not for quotes inside a string, and not when the line already closes more than it opens.
- Typing the closing half moves over it.
- `(` before a string at the end of the line wraps it: `|"abc"` becomes `("abc")`.
- `<BS>` in an empty pair deletes both halves. `<CR>` opens an indented line between them.
- Rust `'` doesn't pair after a letter, `<` or `&`, nor before `>`. Other languages skip `'` after a letter, except Python string prefixes (`f'`).
- Python and TOML pair `"""` and `'''`. Markdown pairs ```` ``` ```` and `<!-- -->`, and HTML pairs `<!-- -->`. Vim script skips `"` at the start of a line.
- A pair starts its own undo step.
- Off while a macro records or runs.

## Surround (`[surround] enabled = true`, the default)

Works like mini.surround. `s` alone still replaces, after `timeoutlen` or another key.

- `sa` / `sa{motion}{char}` — Add: `saiw)` gives `(word)`. Any motion works, a search too: `sa/end<CR>)` surrounds up to the next `end`, and `.` doesn't repeat that one. In Visual mode, `sa{char}`. A count repeats it (`2saiw)`).
- `sd` / `sd{char}` — Delete: `sd)`, `sd"`, `sdf` (function call), `sdt` (tag). `sdn{char}` / `sdl{char}` use the next / previous one.
- `sr` / `sr{old}{new}` — Replace: `sr)]`. `srn` / `srl` use the next / previous one.
- `(` `[` `{` `<` — Add or remove inner spaces; `)` `]` `}` `>` and `b` don't. `q` is any quote. Any other character surrounds with itself.
- `.` — Repeats `sa`, `sd` and `sr`
- Adding a function call (`f`), a tag (`t`) or custom text (`?`) does nothing yet

```toml
[surround]
enabled = true
n_lines = 20  # lines searched by sd / sr
```
