# File Tree, File Picker, Persistence, Watcher & `.editorconfig`

## Floating File Tree Explorer (`\`)

Press `\` in Normal mode (or launch `ruvi <dir>`) to toggle the floating rounded File Tree explorer.

- `j` / `k`, `gg` / `G` — Navigate entries
- `<CR>` / `l` / `o` — Expand directory or open file
- `h` / `<BS>` — Collapse directory or jump to parent
- `a` — Create file (or directory when name ends with `/`)
- `r` — Rename entry (updates open buffer paths)
- `d` — Move entry to OS Trash (`y`/`<CR>` confirms)
- `c` / `x` / `p` — Copy / cut / paste entry
- `y` — Yank full path to register
- `H` — Toggle hidden dotfiles
- `/` — Incremental live filter (`<CR>` keeps filter, `<Esc>` clears)
- `R` — Refresh directory listing
- `\` / `q` / `<Esc>` — Close File Tree

Press `<C-t>` in the file picker (see below) to open the tree with that file selected.

## File Picker (`<leader>sf`)

`<leader>sf` opens a floating fuzzy finder over the project's files. It lists
files relative to the project root and honors `.gitignore`, `.ignore` and git's
global excludes; dotfiles and `.git` are left out. The list is scanned when the
picker opens, so it costs nothing at startup. At most 100000 files are listed.

Type to filter. Matching is fuzzy and smart-case (an uppercase letter makes the
query case-sensitive); matched letters are highlighted. The best match is first.

- `<C-n>` / `<C-p>` / `<Down>` / `<Up>` — Move the selection
- `<CR>` — Open the selected file
- `<C-t>` — Reveal the selected file in the file tree
- `<C-u>` / `<C-w>` — Clear the query / delete the last word
- `<Esc>` / `<C-c>` — Close the picker

The file tree and the picker are separate windows that share one file index
(ignore rules, hidden files, icons and theme colors); the tree's `/` filters the
tree, the picker's `<C-t>` jumps into it. The picker colors come from the
theme's `float_*`, `cursorline_bg`, `gutter_fg` and `statusline_mode_bg` keys
(`:help theme`). See `:help picker`.

## Project Text Search (`<leader>sg`)

`<leader>sg` opens the same floating window as a live text search over the
project. Type any text and every keystroke searches the files, listing each
matching line as `path:line  text` with the match highlighted. `<CR>` opens the
file with the cursor on the match.

The search uses the picker's file list, so `.gitignore`, `.ignore` and hidden
files are handled the same way. The text is literal, not a regex, and smart-case:
an uppercase letter makes it case-sensitive, otherwise ASCII letters match in
either case. Files over 1 MiB, binary files and files that are not UTF-8 are
skipped, and the list stops at 1000 lines (the count shows `1000+`). Typing more
characters only searches the files that matched before. Keys are the same as in
the file picker, including `<C-t>` to reveal the file in the tree. See
`:help picker`.

## Persistent Undo, Recovery & Session State

All persistence files live under XDG data/state directories (`0700` dirs / `0600` files on Unix)
so Ruvi never drops `.swp` or `.un~` clutter in your working directory:

- **Undofile** (`undofile = true`): Compressed `postcard` + `lz4_flex` undo history verified by SHA-256 disk hash.
- **Recovery snapshots**: Periodic atomic recovery snapshots with live-PID staleness detection.
- **Session state** (`state.bin`): Persists MRU files, command/search history, global marks, and last cursors.

## File Watcher & `.editorconfig`

- **Ignore-safe watcher**: Watches open buffer parent directories (`NonRecursive`), `.git`, and `~/.config/ruvi/themes` (debounced at `250 ms`), never recursively walking `target/` or `node_modules/`.
- **`autoread = true`**: Automatically reloads externally modified clean buffers and warns on dirty buffers.
- **`.editorconfig`**: Resolves `indent_style`, `indent_size`, `tab_width`, `end_of_line`, `charset`, `trim_trailing_whitespace`, and `insert_final_newline` automatically.
- **Guess indent** (`guess_indent = true`, the default): like guess-indent.nvim in Rue's Neovim, opening a file looks at its first 1028 lines (skipping blank and comment lines) and picks tabs or spaces. Tabs turn `expandtab` off; spaces turn it on and set `shiftwidth` and `tabstop` to the detected width (2, 4, ...). Nothing changes when there is no clear majority, or when `.editorconfig` sets `indent_style`, `indent_size` or `tab_width` (editorconfig wins). `guess_indent = false` turns it off.
