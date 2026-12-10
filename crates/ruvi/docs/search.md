# Search, `:substitute` & `inccommand=split`

Ruvi uses Rust's `regex` engine with multi-line `^`/`$` anchoring enabled by default.

## Interactive Search

- `/pattern<CR>` — Search forward (`incsearch` previews live while typing; `<Esc>` restores origin)
- `?pattern<CR>` — Search backward
- `n` / `N` — Repeat last search in same / opposite direction
- `*` / `#` — Search whole word (`\bword\b`) under cursor forward / backward
- `<Esc>` / `:noh` (`:nohlsearch`) — Clear active `hlsearch` highlighting

## Case Sensitivity & Options

- `ignorecase` (default: `on`) — Case-insensitive matching
- `smartcase` (default: `on`) — Overrides `ignorecase` if pattern contains unescaped uppercase
- `\c` / `\C` — Inline case-insensitive / case-sensitive override anywhere in pattern
- `wrapscan` (default: `on`) — Wrap past EOF/BOF (`E384`/`E385` when disabled)
- `hlsearch` (default: `on`) — Highlight all matches (`Search`) and current match (`CurSearch`)

## `:substitute` (`:s`)

Syntax: `:[range]s/pattern/replacement/[flags]`

- **Ranges:** `%` (whole buffer), `.` (current line), `$` (last line), `1,5` (1-based lines), `'<,'>` (marks)
- **Delimiters:** Any non-alphanumeric delimiter (`/`, `#`, `|`, `:`, etc.); escape literal delimiters with `\/`
- **Replacement escapes:** `&` and `\0` (whole match), `\1`..`\9` (captures), `\&`, `\\`, `\n`, `\t`
- **Flags:**
  - `g` — Replace all matches on each line
  - `i` / `I` — Force case-insensitive / case-sensitive
  - `c` — Interactive confirmation (`y` yes, `n` no, `a` all, `q`/`<Esc>` quit, `l` last)
  - `n` — Count matches only without modifying the buffer

## Live Preview (`inccommand=split`)

With `inccommand = "split"` (enabled by default), typing `:%s/foo/bar` opens a read-only
bottom split showing matched lines (`before` -> `after`) and total match count before committing.
Toggle with `:set inccommand=nosplit` or `:set inccommand=split`.
