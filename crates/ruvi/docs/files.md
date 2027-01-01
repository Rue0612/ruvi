# File Tree, File Picker, Persistence, Watcher & `.editorconfig`

## Floating File Tree Explorer (`\`)

`\` or `ruvi <dir>` opens it. `file_tree = false` turns it off. It is a box over the dimmed editor, with the keys at its foot.

`file_tree_layout = "preview"` makes the box wider, with the text of the selected file beside the list, as in the searches (`:help search-preview`). It is only read, never opened: the wheel over it scrolls it. A folder shows no text, and on a screen under 90 columns or 16 rows the box is the plain one.

`file_tree_layout = "sidebar"` puts it at the left instead, with the code in sight. It stays open while you edit and after a file is opened.

- `\` opens it, or gives it the keys; inside it, `\` or `q` closes it
- `<C-Left>` or `<C-w>h` from the leftmost window goes to it; `<C-Right>`, `<C-w>l`, `<C-w>w` or `<Esc>` go back to the code
- `:` opens the command line and the sidebar stays; from the box, it closes the box
- A click on it or on the code moves the keys there; the wheel scrolls what is under the pointer
- Drag its last column to make it wider or narrower (`file_tree_width` sets where it starts)

On a screen under 60 columns, and in a plugin's view, `\` shows the box.

A file that differs from the last commit has a mark at the right, and its name the same color: `M` changed, `A` staged and new, `?` not tracked by Git. The marks never run the repository's filters, so a file whose line endings Git converts may show `M`.

A file with errors or warnings has the `•` of the editor before that mark, in the color of its worst one (`E` or `W` without colors). Files that are not open have it too, when their language server checks the whole project: `rust_analyzer` does after each save. A closed folder has the worst mark of what is in it. Infos and hints have no mark here.

- `j` / `k`, `gg` / `G` — Move
- `<CR>` / `l` / `o` — Open a file or folder
- `h` / `<BS>` — Close the folder, or go to its parent
- `a` — Create a file (a folder when the name ends with `/`)
- `r` — Rename; open buffers follow, and so does the code that names the file (below)
- `d` — Move to the trash (`y` confirms, `<CR>` cancels). A file that can't go there stays where it is, and a message says why: Ruvi never deletes it for good. Only Linux for now
- `c` / `x` / `p` — Copy / cut / paste
- `y` — Copy the full path
- `H` — Show or hide dotfiles
- `/` — Show the filter field and filter as you type (`<C-n>` / `<C-p>` move, `<CR>` keeps it, `<Esc>` clears it). It also finds files in closed folders, and shows them open, up to 500 matches. Ignored files are found only in folders that are open
- `R` — Refresh
- `\` / `q` — Close
- `<Esc>` — Clear the filter or the message; with neither, leave the sidebar or close the box
- `m` or a right click — A menu with these actions for that entry

`r` first asks the language servers that run in the project what else changes, such as the `mod` lines and paths of a Rust module. Then it renames the file or folder and makes their edits as `grn` does (`:help lsp`): in the open files and in new tabs, not saved until you write them, with a message that counts them. Nothing is edited outside the folders you trust. When a server fails or takes over 10 seconds, the file is renamed all the same, and the message says that the code is as before. Moving with `x` and `p` only moves.

## File Picker (`<leader>sf`)

A fuzzy finder over the project's files. It follows `.gitignore`, `.ignore` and Git's global excludes, leaves out dotfiles, and lists up to 100000 files. An uppercase letter makes it case-sensitive.

- `<C-n>` / `<C-p>`, `<C-j>` / `<C-k>`, `<Down>` / `<Up>` — Move
- `<CR>` — Open
- `<C-t>` — Show the file in the file tree
- `<C-u>` / `<C-w>` — Clear the text / delete a word
- `<Esc>` / `<C-c>` — Close

Every search on this page opens in the same window: a palette near the top of the screen, only as tall as its results (`:help search-preview` for the ones with the file's text). The first row is the search field, with the list's name and count at its right; a longer list says which part is shown (`1–8 of 12`), and the last row says what the keys do. The code behind is dimmed, except behind the themes.

Theme keys: `float_bg` mixed toward `fg` for the window, `float_bg` for the search field, `dialog_selected_bg` and `float_border_fg` for the selected row and its bar, `dialog_key_fg` for the keys, `plugin_muted_fg` for the count, folders and what the keys do, `gutter_fg` for the window's bar, `statusline_mode_bg` for the matched letters.

## Preview in Searches (`search-preview`)

`picker_layout = "side"` shows the text of the selected file at the right of the list, and `"stacked"` under it. The default, `"palette"`, shows no text and reads no file. With a preview the window takes most of the screen. Under 90 columns or 16 rows, `"side"` becomes `"stacked"`, and under 50 columns or 20 rows that becomes the palette. The searches of keys, commands and themes, and what waits for you in chats, are always a palette.

- The mouse wheel over the text moves the text; over the list it moves the selection.
- The text search starts near the line it found, with `cursorline_bg` behind it. `<leader>sh` shows the help at the topic.
- An open file shows its text in the editor, also when it isn't saved.
- Colors come from the grammars you installed. The preview starts no language server and compiles no grammar.
- Only plain text files of up to 1 MiB inside the project are read. A link that leads out of the project isn't followed, and the area says why there is no text. Files the search leaves out, such as dotfiles and what Git ignores, have no preview either.
- Files are read apart from the keys: the list never waits for one. After 2 seconds the area says that the file takes too long.

Theme keys: `float_bg` behind the text, `gutter_fg` for the numbers, and the syntax colors.

## Project Text Search (`<leader>sg`)

The same window and keys, searching text as you type. The text is literal, not a regex, and an uppercase letter makes it case-sensitive. `<CR>` opens the file at the match. While a new search runs, the last matches stay in `gutter_fg` and can't be opened. It skips files over 1 MiB, binary files and files that aren't UTF-8, and stops at 1000 lines (`1000+`).

## Text of the Open Files (`<leader>s/`)

The same search over the open files only (those of `:ls`), the one you used last first. It searches the text as it is in the editor, so it finds what you haven't saved too, also in files over 1 MiB.

## Lines of This File (`<leader>/`)

The lines of the open file that aren't blank, also when it isn't saved, starting at the cursor's line. The match is fuzzy, and an uppercase letter makes it case-sensitive. `<CR>` goes to the match, and `<C-o>` goes back. Of a very long line, the first 1000 characters after its indent are searched.

## Symbols of This File (`gO`)

The functions, types and other names that the file defines, as its language server tells them, starting at the one the cursor is in. What is inside another symbol is indented under it; while you search, the right side names what holds each match. `<CR>` goes to the name, and `<C-o>` goes back. The list opens when the server answers, unless you moved or typed meanwhile, and holds up to 10,000 symbols.

## Symbols of the Project (`gW`)

The same over the whole project, from the language server of the open file. Type part of a name: the server searches as you type and decides what matches, and the best match of the name comes first. Beside it is what it is, what holds it, and its file and line. `<CR>` goes to the name.

rust-analyzer finds types and modules only. End the text with `#` for functions too, with `*` to look in libraries too, or with `#*` for both.

## Problems (`<leader>sd`)

What the language servers and plugins found in the open files, the active file's first and then the worst. Type part of a message, a file or a code such as `E0308`; `<CR>` goes to the place. For the active file alone, `<leader>q` shows them in a panel (`:help lsp`).

## Word Under the Cursor (`<leader>sw`)

The text search, already holding the word under the cursor and matching it as a whole word only. Once you edit the text, it searches as `<leader>sg` does.

## Help, Keys and Commands (`<leader>sh`, `<leader>sk`, `<leader>sc`)

The same window over a list, matching names first and then what they do:

- `<leader>sh` lists the `:help` tags; `<CR>` opens the help there.
- `<leader>sk` lists the keys in effect, Normal mode first; keys that only work inside their own window are left out. `<CR>` runs a Normal mode key that runs a command, and for any other names the keys to press.
- `<leader>sc` lists the `:` commands, plugin commands included; `<CR>` puts the command on the command line, where another `<CR>` runs it.

## All the Searches (`<leader>ss`)

Every search with the key that opens it, for when you forget one. `<CR>` opens it.

## The Last Search Again (`<leader>sr`)

Opens the search you closed last, with its text and its row, and lists what is there now. It is only in memory: nothing is saved, and it is gone when Ruvi closes.

## Config Files (`<leader>sn`)

The file picker over Ruvi's config folder (`~/.config/ruvi` on Linux), where `config.toml` and your themes are. With no `config.toml` yet, it opens a new one instead.

## Themes (`<leader>st`)

Every theme: the built-in ones, then the files of `~/.config/ruvi/themes`. The list opens on the one in use, and the whole screen shows the selected theme as you move, without dimming what is behind. `<Esc>` gives the old theme back. `<CR>` keeps the selected one and writes it as `theme` in `config.toml`, where nothing else changes. If that file can't be written, the theme stays until Ruvi closes and the message line says why. A theme that can't load says so beside its name and changes nothing; `<CR>` on it says why.

## Changed Files (`<leader>gf`)

The files of the project that differ from the last commit, staged or not, with the letters of the file tree: `M` changed, `A` added, `?` new to Git, `D` deleted. Ignored files are left out. `<CR>` opens the file, where `]c` goes to the next change (`:help git-signs`).

The list is of what is saved. Git is asked in the background each time it opens, and nothing the repository configures runs for it, so a file that a filter rewrites (Git LFS, for one) or whose line endings Git converts can show `M`. Files over 10 MiB and links show only what is staged or deleted, and repositories inside this one are left out.

Theme keys: `git_add_fg`, `git_change_fg`, `git_delete_fg`.

## Recent Files (`<leader>s.`)

The same window and keys, over the files used lately, the latest first. It needs `[history.files]`, which is off by default (below). It leaves out the file being edited and files that no longer exist. A file inside the project is shown from the project's root. It keeps at most 200 files.

## Open Tabs (`<leader><leader>`)

Every tab, chats and help included, the one used last first. The current tab is at the top. `●` marks unsaved changes, as on the tabline. It opens ready to choose, so keys act on the selected row instead of typing. The selected tab shows behind the list as you move; `<CR>` stays on it, and `<Esc>` leaves you on the tab you were on. Looking at a tab this way doesn't count as visiting it (`<S-Tab>`).

- `j` / `k`, `<Down>` / `<Up>`, `<C-n>` / `<C-p>` — Move
- `<CR>` or a click — Go to the tab
- `d` or `<C-x>` — Close the tab. With unsaved changes, Ruvi asks first
- `x` — Save and close the tab
- `/` — Search. `<Esc>` goes back to choosing
- `q` / `<Esc>` / `<C-c>` — Close the list
- `m` or a right click — A menu with these actions for that tab

The keys that choose can be changed under `[keymaps.tab_list]` (`:help config`, Keymaps), with the commands `tab_list.go`, `tab_list.close`, `tab_list.save_close`, `tab_list.search`, `tab_list.menu`, `tab_list.down`, `tab_list.up` and `tab_list.leave`.

## Right Click (`right-click`, `<leader>m`)

A right click opens a menu of actions at the pointer, on a file tree entry, a tab of the tabline, a row of the open tabs, the text of a window, a plugin's chat or a map. Press the key shown beside an action, click it, or move with `j` / `k` and `<CR>`. `<Esc>` or a click beside the menu leaves it.

Without the mouse, `<leader>m` in Normal and Visual mode opens the same menu at the cursor, or at the message or card selected in a chat or a map. In the file tree and the open tabs the key is `m`. The commands are `context_menu.open`, `file_tree.menu` and `tab_list.menu` (`:help config`, Keymaps). The menu opens under that row, or over it when there is no room. On a small screen, long labels are cut, and a menu that is taller than the screen scrolls: `▲` and `▼` say that there is more.

With the mouse, in a window, the cursor first goes where you clicked, unless text is selected. On text, `p` pastes, and `y` and `d` copy and cut a selection. A file with a language also lists `gd`, `grr`, `grn`, `gra` and `K`. If you changed one of these keys in `[keymaps]`, the menu shows yours and does the same. An action left without a key stays in the menu, for the mouse and `<CR>`. In a chat, the message you click is selected and the menu lists what its keys do: open, copy and mark it, then write, show it on the map and what waits for you. On the text box or an empty part of the chat only the second group is there.

On a map, the card you click is selected and the menu lists its actions, under the headings the plugin gives them, then the map's own (go up, show the whole map, go back). The keys are yours from `[keymaps.chat]` and `[keymaps.map]`; a command with no key is left out.

## What Ruvi remembers between sessions (`[history]`)

Nothing, unless you turn it on: a history is a record of what you worked on. Each one has its own table in `config.toml`, with `enabled` (`false`) and `keep_days` (`30`, counted from the last use):

```toml
[history.undo]
enabled = true
keep_days = 90
```

| Table | What is saved |
| :--- | :--- |
| `[history.commands]` | `:` command lines |
| `[history.search]` | Search patterns |
| `[history.files]` | Names of used files |
| `[history.marks]` | Marks `A`-`Z` and `0`-`9` |
| `[history.cursors]` | Where the cursor was in each file |
| `[history.undo]` | Undo history of each file, which holds text of the file. Used only if the file on disk hasn't changed since |
| `[history.breakpoints]` | Breakpoints of each project (`:help breakpoints`). Its days count from the last time Ruvi closed in that project |

Within one session they all work whether on or off. What is off is not written, and what was saved before is erased: at once in a running Ruvi, otherwise the next time it starts. What expired is erased when Ruvi starts or quits. While `config.toml` cannot be understood, nothing saved is read, written or erased.

**Updating from an older Ruvi erases what it saved**, unless you turn it on in `config.toml` before the first start of the new one. An old `undofile = true` counts as turning undo on.

## Recovery

Everything is saved in Ruvi's own folders (`:help xdg`), private to your user. Nothing is written next to your files.

With `swapfile = true` (the default), Ruvi keeps a copy of your unsaved changes, at most 2 seconds old, in case it or the computer stops. If the terminal closes or the computer's session ends, it is written at once. Saving, closing the file or quitting removes it. Files over 64 MiB and buffers without a file have none.

When you open a file that has a copy, Ruvi asks what to do:

- `r` **Recover** — Put the changes back, unsaved. `u` undoes it
- `o` **Open read-only** — Keep the copy, and `:w` needs `!`
- `e` **Edit anyway** — Keep the copy and ask again next time (also `<Esc>`)
- **Delete the copy** — Choose it with `j` / `k` and `<CR>`

If another Ruvi has the file open with unsaved changes, a message says so instead.

## Writing to Another File

`:w {file}` writes a copy to `{file}`, as Neovim does: you stay on your file, and its unsaved changes are still unsaved (their recovery copy stays too). A buffer without a name takes `{file}` as its name instead. To go on in the copy, use `:saveas {file}`: it writes the text there, and `{file}` is the buffer's file from then on. The old file stays on disk as it was last saved.

`:w {file}` doesn't replace a file that already exists: it stops with `E13: File exists (add ! to override)`. `:w! {file}` replaces it, and so does `:saveas! {file}`. A file that is open in another buffer is never written this way: `E139: File is loaded in another buffer`.

## Files That Changed on Disk

If a file's text on disk is no longer what Ruvi last read or wrote, `:w`, `:wq`, `:x`, `:wa`, `:wqa` and `:confirm` ask before writing it:

- `y` **Overwrite** — Write your text over it, then finish the command
- `c` **Cancel** — Write nothing more and don't quit (also `<CR>` and `<Esc>`)
- `s` **Skip this file** — Offered when `:wa` or `:wqa` has other changed files to ask about: keep this one and go on

`:wa` and `:wqa` save the unchanged files before they ask. A skipped file keeps them from quitting. `:w!` writes without asking, `:e!` drops your changes and reads the file again. A deleted file is written without a question.

## Saving by Itself (`auto-save`)

With `auto_save = true` in `config.toml`, Ruvi saves every file with unsaved changes once no key was pressed for a second (`auto_save_delay`, in milliseconds). It waits for Normal mode, and while a command is half typed or a question is open. It is off by default.

It saves as `:w` does, except that it doesn't format, and that the line you are on keeps the spaces at its end. `u` still goes back. Each save also tells the language server, which may check the project again.

It never asks anything and never writes where `:w` would ask. Save these yourself, with `:w`; a message says once why a file was left:

- A file that changed on disk, was deleted, or was never saved
- A read-only file, or one that isn't plain text
- A file with changes that aren't yours: from a plugin, or from a recovery copy, or after `u` went back past what someone else wrote to the file
- A file outside the current folder (`:pwd`), or one of Git's own. A program that opens Ruvi for a text, as `git commit` does, would take the save as a yes
- `config.toml`, because its changes take effect when it is saved

## File Watcher & `.editorconfig`

- **Watcher:** follows open files, `.git` and your themes, never whole folders such as `target/` or `node_modules/`.
- **`autoread = true`:** reloads a file changed on disk, also right after you saved it (`:w | !cargo fmt`); with unsaved changes it only warns. The cursor and the marks stay on their text, and `u` brings back the text from before, also after `:e!`. When a link now leads its path to another file, Ruvi says which one and keeps your text: `:e!` reads the other file.
- **`:w` asks for `!`** when a link now leads the path to another file than the one you opened, and says which one.
- **`.editorconfig`:** `indent_style`, `indent_size`, `tab_width`, `end_of_line`, `charset`, `trim_trailing_whitespace` and `insert_final_newline`. Those around one file count up to 256 KiB together, the nearest first.
- **`trim_trailing_whitespace = true`** (in `.editorconfig`): a save takes the spaces and tabs at the end of every line. `u` brings them back with your last edit. While there is something to redo, a save leaves them, because the redo would be lost.
- **Guess indent** (`guess_indent = true`, the default): reads the first 1028 lines to pick tabs or spaces and their width. It sets `expandtab`, `shiftwidth` and `tabstop`. `.editorconfig` wins, and nothing changes without a clear majority.
