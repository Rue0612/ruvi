# File Tree, File Picker, Persistence, Watcher & `.editorconfig`

## Floating File Tree Explorer (`\`)

`\` or `ruvi <dir>` opens it. `file_tree = false` turns it off.

- `j` / `k`, `gg` / `G` — Move
- `<CR>` / `l` / `o` — Open a file or folder
- `h` / `<BS>` — Close the folder, or go to its parent
- `a` — Create a file (a folder when the name ends with `/`)
- `r` — Rename; open buffers follow
- `d` — Move to the trash (`y`/`<CR>` confirms)
- `c` / `x` / `p` — Copy / cut / paste
- `y` — Copy the full path
- `H` — Show or hide dotfiles
- `/` — Filter as you type (`<CR>` keeps it, `<Esc>` clears it)
- `R` — Refresh
- `\` / `q` / `<Esc>` — Close

## File Picker (`<leader>sf`)

A fuzzy finder over the project's files. It follows `.gitignore`, `.ignore` and Git's global excludes, leaves out dotfiles, and lists up to 100000 files. An uppercase letter makes it case-sensitive.

- `<C-n>` / `<C-p>`, `<C-j>` / `<C-k>`, `<Down>` / `<Up>` — Move
- `<CR>` — Open
- `<C-t>` — Show the file in the file tree
- `<C-u>` / `<C-w>` — Clear the text / delete a word
- `<Esc>` / `<C-c>` — Close

Theme keys: `float_*`, `cursorline_bg`, `gutter_fg`, `statusline_mode_bg`.

## Project Text Search (`<leader>sg`)

The same window and keys, searching text as you type. The text is literal, not a regex, and an uppercase letter makes it case-sensitive. `<CR>` opens the file at the match. While a new search runs, the last matches stay in `gutter_fg` and can't be opened. It skips files over 1 MiB, binary files and files that aren't UTF-8, and stops at 1000 lines (`1000+`).

## Recent Files (`<leader>s.`)

The same window and keys, over the files used lately in any session, the latest first. It leaves out the file being edited and files that no longer exist. A file inside the project is shown from the project's root. The list is saved in `state.bin` when Ruvi quits and keeps 200 files.

## Persistent Undo, Recovery & Session State

Everything is saved in Ruvi's own folders (`:help xdg`), private to your user. Nothing is written next to your files.

- **Undo history** (`undofile = true`): used only if the file on disk hasn't changed since.
- **Recovery** (`swapfile = true`): a copy of your unsaved changes, at most 2 seconds old, in case Ruvi or the computer stops. Saving, closing the file or quitting removes it. Files over 64 MiB and buffers without a file have none.
- **Session** (`state.bin`): recent files, command and search history, global marks and last cursor positions.

When you open a file that has a copy, Ruvi asks what to do:

- `r` **Recover** — Put the changes back, unsaved. `u` undoes it
- `o` **Open read-only** — Keep the copy, and `:w` needs `!`
- `e` **Edit anyway** — Keep the copy and ask again next time (also `<Esc>`)
- **Delete the copy** — Choose it with `j` / `k` and `<CR>`

If another Ruvi has the file open with unsaved changes, a message says so instead.

## Writing to Another File

`:w {file}` writes a copy to `{file}`, as Neovim does: you stay on your file, and its unsaved changes are still unsaved (their recovery copy stays too). A buffer without a name takes `{file}` as its name instead. To edit the copy, open it with `:e {file}`.

`:w {file}` doesn't replace a file that already exists: it stops with `E13: File exists (add ! to override)`. `:w! {file}` replaces it. A file that is open in another buffer is never written this way: `E139: File is loaded in another buffer`.

## Files That Changed on Disk

If a file's text on disk is no longer what Ruvi last read or wrote, `:w`, `:wq`, `:x`, `:wa`, `:wqa` and `:confirm` ask before writing it:

- `y` **Overwrite** — Write your text over it, then finish the command
- `c` **Cancel** — Write nothing more and don't quit (also `<CR>` and `<Esc>`)
- `s` **Skip this file** — Offered when `:wa` or `:wqa` has other changed files to ask about: keep this one and go on

`:wa` and `:wqa` save the unchanged files before they ask. A skipped file keeps them from quitting. `:w!` writes without asking, `:e!` drops your changes and reads the file again. A deleted file is written without a question.

## File Watcher & `.editorconfig`

- **Watcher:** follows open files, `.git` and your themes, never whole folders such as `target/` or `node_modules/`.
- **`autoread = true`:** reloads a file changed on disk; with unsaved changes it only warns.
- **`.editorconfig`:** `indent_style`, `indent_size`, `tab_width`, `end_of_line`, `charset`, `trim_trailing_whitespace` and `insert_final_newline`.
- **Guess indent** (`guess_indent = true`, the default): reads the first 1028 lines to pick tabs or spaces and their width. It sets `expandtab`, `shiftwidth` and `tabstop`. `.editorconfig` wins, and nothing changes without a clear majority.
