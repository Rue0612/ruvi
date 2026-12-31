# Search, `:substitute` & `inccommand=split`

Patterns use Rust's `regex` syntax. `^` and `$` match at every line.

## Search

- `/pattern<CR>` — Search forward, previewed as you type (`<Esc>` goes back)
- `?pattern<CR>` — Search backward
- `n` / `N` — Next match, same / opposite direction
- `*` / `#` — The whole word under the cursor, forward / backward
- The match under the cursor has its own color, however you got there. Between matches no match has it
- `<Esc>` / `:noh` (`:nohlsearch`) — Clear the highlight

## Options

- `ignorecase` (default: `on`) — Ignore case
- `smartcase` (default: `on`) — An uppercase letter makes the pattern case-sensitive
- `\c` / `\C` — Ignore / match case, anywhere in the pattern
- `wrapscan` (default: `on`) — Wrap around the file (`E384`/`E385` when off)
- `hlsearch` (default: `on`) — Highlight all matches

## `:substitute` (`:s`)

`:[range]s/pattern/replacement/[flags]`

- **Ranges:** `%` (whole buffer), `1,5`, `'<,'>` (selection) and the others in `:help ex`
- **Delimiters:** any character that isn't a letter, a digit, `"`, `|`, `&` or `\` (`/`, `#`, `:`); escape it with `\`, as in `\/`
- **Replacement:** `&` and `\0` (whole match), `\1`..`\9` (groups), `\&`, `\\`, `\n`, `\t`
- **Flags:**
  - `g` — Every match on the line
  - `i` / `I` — Ignore / match case
  - `c` — Ask each time (`y` yes, `n` no, `a` all, `q`/`<Esc>` quit, `l` last)
  - `n` — Only count

To do the last one again, on this line or a range:

- `:s` or `:&` — Without its flags; add new ones after it (`:&g`)
- `:&&` or `&` — With its flags. `3&` takes three lines
- `:~` — Without its flags, looking for the last search instead
- `g&` — On the whole file, with its flags, looking for the last search

## Live Preview (`inccommand=split`)

While you type `:%s/foo/bar`, the file highlights the text that would be replaced, and a `Preview` over the statusline shows:

- the count, and the first two lines that change, as they would be;
- the letters the command takes, with `✓` before the ones that are on: `%` whole file, `g` every match, `c` ask first, `i` any case;
- `foo → bar` in the statusline, where the file's name is otherwise.

In a large file only the start of the range is read, so that typing stays quick: the counts then end in `+` (at least that many). `<Esc>` brings the last search highlight back. `which_key = false` hides the letters. `:set inccommand=nosplit` turns the preview off.
