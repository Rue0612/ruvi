# Search, `:substitute` & `inccommand=split`

Patterns use Rust's `regex` syntax. `^` and `$` match at every line.

## Search

- `/pattern<CR>` — Search forward, previewed as you type (`<Esc>` goes back)
- `?pattern<CR>` — Search backward
- `n` / `N` — Next match, same / opposite direction
- `*` / `#` — The whole word under the cursor, forward / backward
- `<Esc>` / `:noh` (`:nohlsearch`) — Clear the highlight

## Options

- `ignorecase` (default: `on`) — Ignore case
- `smartcase` (default: `on`) — An uppercase letter makes the pattern case-sensitive
- `\c` / `\C` — Ignore / match case, anywhere in the pattern
- `wrapscan` (default: `on`) — Wrap around the file (`E384`/`E385` when off)
- `hlsearch` (default: `on`) — Highlight all matches

## `:substitute` (`:s`)

`:[range]s/pattern/replacement/[flags]`

- **Ranges:** `%` (whole buffer), `.` (this line), `$` (last line), `1,5`, `'<,'>` (selection)
- **Delimiters:** any character that isn't a letter or digit (`/`, `#`, `|`, `:`); escape it with `\`, as in `\/`
- **Replacement:** `&` and `\0` (whole match), `\1`..`\9` (groups), `\&`, `\\`, `\n`, `\t`
- **Flags:**
  - `g` — Every match on the line
  - `i` / `I` — Ignore / match case
  - `c` — Ask each time (`y` yes, `n` no, `a` all, `q`/`<Esc>` quit, `l` last)
  - `n` — Only count

## Live Preview (`inccommand=split`)

While you type `:%s/foo/bar`, a split at the bottom shows each changed line and the count, and the file highlights the text that would be replaced. In a large file only the start of the range is read, so that typing stays quick: the counts then end in `+` (at least that many). `<Esc>` brings the last search highlight back. `:set inccommand=nosplit` turns the preview off.
