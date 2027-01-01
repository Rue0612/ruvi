# Configuration, Themes & Keymaps

Every option is in `:help options`. This page explains the ones that need more than a line.

## XDG Paths

- Config: `~/.config/ruvi/config.toml`
- Themes: `~/.config/ruvi/themes/<name>.toml`
- Extra servers and grammars: `~/.config/ruvi/servers.toml`, `~/.config/ruvi/grammars.toml`
- Package lockfile: `~/.config/ruvi/packages.lock`
- Data (undo history, recovery copies, session, trusted folders, packages): `~/.local/share/ruvi/`
- Log (`ruvi.log`, see `:help cli`): `~/.local/state/ruvi/`

## The shipped `config.toml`

With no `config.toml`, Ruvi writes this one after the first screen:

```toml
config_version = 6
home = "ruvi-home"

[plugin.ruvi-home]
url     = "https://github.com/Rue0612/ruvi-home"
version = "0.1"
allow   = ["ui"]
```

The home screen shows once the download ends, unless you already started working. Ruvi never changes an existing file for this: copy the lines to get the home there. It never installs a plugin that isn't listed.

## Errors

Errors show at startup, with line and column, and go to `ruvi.log`:

```
config.toml:12:9: invalid type: string "many", expected usize (ignored `scrolloff`, rest applied)
```

A bad top-level key or table uses its default and the rest applies. So one mistake in any `[plugin.<name>]` turns off all plugins until you fix it. If the file isn't valid TOML, everything uses the defaults, with no plugins.

## Reloading `config.toml`

Saving the file applies it. These wait for a restart, and the message names them: `leader`, `localleader`, `have_nerd_font`, `file_tree`, `external_terminal`, `lsp`, `tray_icon` (from the next start of the services), `[lsp_progress]`, `[servers]`, `[treesitter]`, `[packages]`, `[plugin.<name>]` (except `sites`, which applies at once), `[plugin_host]` and `home`.

If the new file can't be used, Ruvi keeps the running config and says why.

## `config_version` and migrations

It says which format the file uses. With no key, it is version 1. When a new Ruvi changes the format, it saves the old file as `config.toml.bak` and rewrites `config.toml`, keeping comments and order.

- If it can't write the file, it migrates in memory and says so on every start.
- If the old file is ambiguous (a plugin listed twice, for example), it is left alone and the message says what to fix.
- A newer or invalid version is not read: the defaults apply. Update Ruvi or restore the backup.
- Options in `[plugin.<name>.config]` belong to the plugin and are copied as they are.

Step 1 to 2 turned `[[plugin]]` and `[plugins.<name>]` into `[plugin.<name>]`, and moved the settings of `[plugins]` to `[plugin_host]`. Step 4 to 5 removed `"network"` from `allow`: list the `sites` instead (`:help plugin-sites`). Step 5 to 6 removed `"git-write"`: no permission is for changing a project's `.git` (`:help plugin-sandbox`).

## Folds (`folds`)

They come from Tree-sitter and start open. A closed fold shows its first line and a summary: `fn login(user: &str) {...}`.

- `zc` / `zo` / `za` / `zR` / `zM` — As in Vim
- `<leader>z` / `<leader>Z` / `<leader>O` — Toggle / close all / open all

You can click the markers too. Theme keys: `folded_fg`, `folded_bg`, `foldcolumn_fg`.

## Gutter (`statuscolumn`)

From left to right: signs and marks, line number, fold marker, Git sign (`:help git-signs`), as in `q   12 ▾+ fn main() {`. Options: `[statuscolumn]`. Theme keys: `mark_sign_fg`, `sign_fg`, `gutter_fg`, `gutter_active_fg`, `foldcolumn_fg`.

## Git signs (`git-signs`)

Works like gitsigns.nvim. In a file of a Git repository, each line that differs from the index has a sign, updated as you type: `+` added, `~` changed (also when more lines went than came), `_` lines deleted below, `‾` lines deleted above the first line. In a file Git doesn't track every line is new, so there is no sign and the numbers keep their color; `untracked = "┆"` in `[git_signs.chars]` shows a faint one. Ignored and unmerged files, diffs and reviews have none.

The sign has its own column, after the fold marker. With `foldcolumn = false` it goes in the last cell of the sign column, where another sign of the line comes first, and with no sign column either, in the space after the number.

- `]c` / `[c` — Next / previous change, from the last to the first too. In a diff, the next / previous diff hunk
- `git.next_change` / `git.prev_change` — The same, to bind other keys in `[keymaps]`

Work with the change under the cursor. In brackets, the action for `[keymaps]`:

- `<leader>gs` — Stage it: put it in the index for the next commit. In Visual mode, only the selected lines (`git.stage_hunk`)
- `<leader>gS` — Stage every change of the file, or a file new to Git (`git.stage_buffer`)
- `<leader>gu` — Undo the last stage of this file, until you commit or close it (`git.undo_stage`)
- `<leader>gr` — Reset it: put back the lines of the index. In Visual mode, only the selected lines (`git.reset_hunk`)
- `<leader>gR` — Reset every change of the file (`git.reset_buffer`)
- `<leader>gp` — Preview it: the lines of the index, then yours (`git.preview_hunk`)

See the history of the file:

- `<leader>gb` — Who last changed this line, in a float: commit, author, age and summary (`git.blame_line`)
- `<leader>ub` — Show that at the end of the cursor's line, or stop (`git.toggle_line_blame`). `blame_line = true` shows it from the start
- `<leader>gd` — The file beside what the index holds, as a diff. The same key closes it (`git.diff_index`)
- `<leader>gD` — The file beside what the last commit holds (`git.diff_head`)

A line that differs from the last commit reads `Not committed yet`.

The statusline counts the lines added, changed and removed since the index, as `+1 ~2 -3`.

Staging takes the text on screen, saved or not, and never writes your file. Resetting only edits the text: `u` brings it back, and nothing is saved until you save.

If the index changed since the signs were drawn, nothing is staged and the signs are updated: look again and repeat. Some files need `git add`: those a filter rewrites (Git LFS), those with an `ident` or `working-tree-encoding` attribute and those that are not UTF-8. Nothing is staged either where Git has a `post-index-change` hook in its configuration, since it would run a program.

Ruvi reads the index with `git`, in the background, when you open or save a file, when the index changes and when the terminal gets the focus back. Nothing a repository configures runs for it: no filters, hooks or file system monitor, and nothing is fetched. So a file that a filter rewrites (Git LFS, for one) shows as changed. For the same reason, blame reads the last commit, never your file.

Choose what a changed line shows, or turn it all off with `enabled = false`:

```toml
[git_signs]
signs = true    # the character
number = true   # the color of the line number
line = false    # the background of the line
backline = false # the background of its number and signs
blame_line = false # who changed the cursor's line, at its end

[git_signs.chars]
add = "+"       # one cell, "" for none; also change, delete,
change = "~"    # topdelete, changedelete and untracked
```

Theme keys: `git_add_fg`, `git_change_fg`, `git_delete_fg`, and `diff_add_bg`, `diff_change_bg`, `diff_delete_bg` for the backgrounds.

## Indent Guides

Works like indent-blankline: a `▎` on every indent level, across blank lines too. The scope around the cursor has its own color and an underlined first line; it needs the language's grammar. Buffers with no filetype, `help` and `gitcommit` show none. Options: `[indent_guides]`. Theme keys: `indent_guide_fg`, `indent_scope_fg`.

## Todo Comments

Works like todo-comments.nvim. A keyword with a colon inside a comment gets a badge, and its text takes the color, over several lines too. It needs the language's grammar and skips lines over 400 bytes.

Uppercase keywords: `FIX` (`FIXME`, `BUG`, `FIXIT`, `ISSUE`), `TODO`, `HACK`, `WARN` (`WARNING`, `XXX`), `PERF` (`OPTIM`, `PERFORMANCE`, `OPTIMIZE`), `NOTE` (`INFO`), `TEST` (`TESTING`, `PASSED`, `FAILED`).

Theme keys: `todo_fix_fg`, `todo_todo_fg`, `todo_hack_fg`, `todo_warn_fg`, `todo_perf_fg`, `todo_test_fg`, `todo_note_fg`, `todo_keyword_fg`.

## Images

In a chat that takes them, such as an agent's, you can send images with your message (PNG, JPEG, GIF or WebP, checked by content; not SVG).

- `<C-v>` pastes the copied image, such as a screenshot. The text gets `[image 1]`; delete it to drop the image.
- A file path in the text (`/home/you/shot.png`, `~/shot.png` or `file://…`) goes as an image too.

An agent's image shows as a card in the chat: its name, format, size in pixels and in bytes. `<CR>` or a click opens it in your viewer.

Ruvi shows an agent's image only from the project, the plugin's data folder, the folders of the tabs the plugin opened, and the images you sent to it. A file anywhere else, or behind a link that leads out of them, is shown as outside those folders.

Under the text, one line for each image says what will be sent. Up to 8 go with one message. An image that the text names and that can't go has its own line with the reason: no such file, too large, another format, or a name that doesn't match its content. The message itself still goes.

If `<C-v>` finds no image, the message line says why, in the words of the clipboard program when it gives any.

```toml
[images]
paste_key = "<C-v>"
# Writes the copied image as PNG. `wl-paste` on Wayland, `xclip` otherwise.
paste = ["wl-paste", "--type", "image/png"]
open = ["xdg-open", "{path}"]
max_bytes = 5242880
```

Ruvi installs neither program: get `wl-clipboard` or `xclip` from your system's package manager. A pasted image is kept in a private folder that goes when Ruvi closes.

## External terminal

`<leader>tt` opens a separate terminal window in the file's folder. It stays open when Ruvi quits. The command is `external_terminal`:

```toml
external_terminal = ["kitty", "--directory", "{dir}"]
```

## Web browser

When a plugin wants to open a web page, such as a sign-in, Ruvi shows the site and the whole address, and opens it only if you say yes. `gx` asks the same about an address in your text. "Copy the address" copies it whole and opens nothing. Without a system clipboard, as over SSH, Ruvi asks the terminal to copy it and says so, as the terminal doesn't answer. It also opens GitHub's page when you send a review there (`:help review-pull-request`), or ask for the page of a pull request that you read (`:help read-pull-request`). The command is `browser`:

```toml
browser = ["firefox", "{url}"]
```

## Statusline

From left to right:

- **Mode:** a block in the mode's color, set apart by a stripe and a gap
- **Git branch**
- **File:** its path, `●` with unsaved changes, the number of errors and of warnings as small blocks, and the lines Git sees as added, changed and removed (`:help git-signs`)
- **Search count, file type and `LINE:COL`,** at the right

Infos and hints are counted as `I1` and `H1`. Without colors (`NO_COLOR`) errors and warnings also have their letter, `E2` and `W1`. Narrow windows shorten it. The branch shows only for files of the project's repository, and other windows show only their path. `style = "classic"` is a simpler bar.

Theme keys: `statusline_mode_fg`, `statusline_mode_bg`, `statusline_insert_bg`, `statusline_visual_bg`, `statusline_replace_bg`, `statusline_command_bg`, `statusline_other_bg`, `statusline_devinfo_fg`, `statusline_devinfo_bg`, `statusline_fg`, `statusline_bg`, `statusline_inactive_fg`, `statusline_inactive_bg`. Errors and warnings have the colors of `diagnostic_error_block_bg` and `diagnostic_warn_block_bg`, and Git's counts those of `git_add_fg`, `git_change_fg` and `git_delete_fg`.

## Key Hints (`which-key`)

A panel shows the keys that can come next, after `<leader>`, `g`, `z`, `[`, `]`, `<C-w>`, `"` (registers), `'` / `` ` `` (marks), an operator such as `d`, and charwise `v`. While it is open, the keys don't time out.

- `<BS>` — Go back one key
- `<C-d>` / `<C-u>`, or the mouse wheel over the panel — Next / previous screenful
- `<Esc>` — Close

The title row shows the keys typed so far and, when the list doesn't fit, how much of it is shown (`1–12 of 24`).

- `which_key_position = "bottom"` — A low band across the screen (default); `"corner"` is a box at the bottom right, above the status line
- `which_key_rows = 0` — Rows of keys; `0` is 4 at the bottom and 12 in the corner

The panel takes at most half of the screen's height, and moves to the top or gets shorter so it never covers the cursor.

Theme keys: `which_key_group_fg` (groups), `which_key_desc_fg`, `which_key_separator_fg` (register and mark contents). The box, its keys and its title use the colors of every dialog (`:help theme`).

## Keymaps

`[keymaps]` changes, adds or disables keys. `:help keymaps` lists the ones in effect.

```toml
[keymaps.normal]
"<leader>x" = "fold.toggle"                         # bind a key
"<leader>w" = { action = ":write", desc = "Save" }  # with a description
"<leader>sg" = false                                # disable a key (`""` works too)

[keymaps.file_tree]                                 # inside the file tree
"<C-j>" = "file_tree.down"

[keymaps.filetype.rust.normal]                      # only in Rust files
"<leader>x" = "lsp.hover"

[keymaps.dialog]                                    # in questions
"A" = "dialog.approve"                              # say yes with `A`, not `y`
```

- **Tables:** `normal`, `insert`, `visual`, `command`, `operator_pending`, `select`, `file_tree`, `map` (`:help map-tab`), `map_edit` (`:help map-code`), `chat` (`:help harness-chat`), `home` (a plugin's home tab, `:help plugin-api`), `pull_requests` (`:help pull-requests`), `dialog` (questions) and `filetype.<filetype>.<mode>`.
- **Keys:** Vim notation: `<leader>sf`, `<C-Left>`, `<CR>`, `gd`, `<Bslash>`.
- **Actions:** a name below, `":command"`, or a plugin's command (`plugin.<name>.<Command>`).
- **Priority:** popup, then filetype, then mode, then the built-in Vim keys. Yours win over the defaults.
- `false` removes a key, and stops a built-in one such as `x` from doing anything (in a filetype table, only there). `"none"` binds a key to nothing.
- `dialog` has one action, `dialog.approve` (default `y`): one letter, not `j`, `k` or `q`. It is the yes of every question, in dialogs and in a chat: allow once, trust, apply. A yes that deletes, such as removing a package, has no key. It never means "always". Its case counts, so `Y` says nothing. In a chat it says yes only while the open question is selected, and copies everywhere else.
- A mistake is skipped and shown once. The other keys still apply.
- Not configurable yet: the Vim grammar itself (only disable or replace a key), and keys inside the picker, the package screen, prompts and key hints.

| Action | Does |
| --- | --- |
| `picker.files` / `picker.grep` | Find files / text |
| `file_tree.toggle` | Open or close the file tree |
| `context_menu.open` | Open the menu of what is at the cursor (`:help right-click`) |
| `external_term.open` | Open a terminal |
| `lsp.hover` / `lsp.signature_help` / `lsp.definition` / `lsp.declaration` / `lsp.implementation` / `lsp.type_definition` / `lsp.references` / `lsp.rename` / `lsp.code_action` / `lsp.format` | Language server requests |
| `diagnostics.to_loclist` / `diagnostics.float` | Diagnostics in the location list / in a float |
| `search.clear_highlight` | Clear the search highlight |
| `quickfix.select` | Go to the list entry |
| `wrap.toggle` | Toggle line wrap |
| `fold.toggle` / `fold.open` / `fold.close` / `fold.open_all` / `fold.close_all` | Folds |
| `window.focus_left` / `_down` / `_up` / `_right` | Window on that side |
| `window.switch_recent` | Last window used |
| `window.close` / `window.only` / `window.equalize` | Close, keep only, make equal |
| `tab.next` / `tab.prev` | Next / previous tab |
| `scroll.center` / `scroll.top` / `scroll.bottom` | Place the cursor line |
| `scroll.half_down` / `half_up` / `page_down` / `page_up` | Scroll |
| `edit.undo` / `edit.redo` | Undo / redo |
| `editor.write` / `editor.quit` / `editor.suspend` | Save / quit / suspend |
| `mode.command` / `mode.visual` / `mode.visual_line` | Enter that mode |
| `cmdline.complete_next` / `complete_prev` | Next / previous `:` candidate |
| `cmdline.complete_next_or_history` / `complete_prev_or_history` | The same, or history with no popup |
| `cmdline.complete_dismiss` | Close the `:` popup |
| `file_tree.close` / `down` / `up` / `top` / `bottom` / `activate` / `collapse_or_parent` / `create` / `rename` / `delete` / `copy` / `cut` / `paste` / `yank_path` / `menu` / `toggle_hidden` / `filter` / `refresh` / `dismiss` / `leave` / `command_line` | File tree keys |
| `review.accept_hunk` / `reject_hunk` / `accept_file` / `reject_file` / `finish` / `quit` / `toggle_view` / `toggle_map` | Plugin review |
| `map.select_left` / `select_down` / `select_up` / `select_right` / `pan_left` / `pan_down` / `pan_up` / `pan_right` / `zoom_in` / `zoom_out` / `whole` / `frame` / `next_node` / `prev_node` / `enter` / `next_filter` / `prev_filter` / `next_waiting` | Map tab |
| `none` | Nothing |

## Language Servers

Ruvi installs servers from official releases (SHA-256 checked) or with `cargo install --locked`, at the version its catalog pins. It never uses npm or your system's package manager.

| Server | Filetypes | Install |
| --- | --- | --- |
| `rust_analyzer` | `rust` | download |
| `clangd` | `c`, `cpp` | download (x86_64) |
| `jsonls` | `json` | by you; Ruvi shows the command |
| `taplo` | `toml` | download |
| `lua_ls` | `lua` | download |

- `[servers] ensure_installed` (default: `rust_analyzer` and `taplo`) or `ruvi --install-server <name>` installs. Downloads need `curl`, `gzip`, `tar` and `unzip`.
- A server Ruvi installed wins over one in `$PATH`. One you install yourself is used once it is in `$PATH`.
- After you install, update or remove a server, open files switch to it at once.

### Trust

A server can run code from the project, such as build scripts. The first time, Ruvi asks `Trust this folder?`. `Trust` saves the folder in `~/.local/share/ruvi/trusted_roots.toml`; `Not now` keeps servers off until you restart. Trust only projects you know.

Trust covers one Git repository. Ruvi asks again for another repository inside it, like a clone or a submodule, for each worktree, and for each folder that isn't in a repository. Trusting your home covers only the home itself.

The files of a library, such as one that `gd` opens, are outside the project. Ruvi asks once per project whether the server already running for it can answer there too; no other server starts. `:trust libraries` asks again, to change the answer. After a no, `gd` still opens the file. Only files that this server led you to count, also with a yes.

The edits of a server, such as a rename, apply only when all the files are in folders you trust.

Servers never start in a plugin's folder (`~/.local/share/ruvi/plugin-data/`), where agents keep their worktrees, because nobody has reviewed that code yet. Accept the changes and the servers of your own project see them.

Every dialog in Ruvi uses the same keys. Others are ignored while it is open:

| Keys | Do |
| --- | --- |
| `j` `k`, `<Down>` `<Up>`, `<C-n>` `<C-p>`, `<Tab>` `<S-Tab>`, wheel | Move |
| `<CR>`, click | Choose |
| The letter shown (`s`, `n`) | Choose that answer |
| `y` | Say yes: the answer that shows it |
| `<Esc>`, `q`, `<C-c>` | Cancel |

A question longer than the window says how many more lines it has where it is cut, and which key goes on. There `j` `k`, the arrows and the wheel only read, so a key too many at the end doesn't change the selected answer. The answers stay dimmed until you reach the last line. Before that only cancelling works, and the answers that do nothing of what the question is about, by their letter or a click: they are not dimmed. Then `<Tab>` `<S-Tab>` or `<C-n>` `<C-p>` select one. If the window is too small for the question, enlarge it to answer.

Theme keys: `float_fg`, `float_bg`, `float_border_fg`, `dialog_selected_bg`, `dialog_key_fg`, `more_msg_fg`, `gutter_fg`, `plugin_muted_fg`, `plugin_warn_fg`, `plugin_error_fg`.

A question that asks for a permission is in the warning color, with `▲`. One that can't be undone is in the error color and says so. `Plugin <name>` beside the title says which plugin asks.

### Work progress

A small window in the bottom-right corner shows what a server is doing, and which packages Ruvi installs or updates. It goes away `linger_ms` after the work ends. Options: `[lsp_progress]`. Theme keys: `progress_title_fg`, `progress_icon_fg`, `progress_running_fg`, `progress_done_fg`.

### Hover and go to

- `K` — Documentation in a float; it closes when you move. Links show their text, not their address
- `<C-k>` in Insert mode — Shows or hides the signature of the call you are typing
- `grd` / `gd` / `grD` / `grt` / `gri` — Definition, definition, declaration, type, implementation
- `grr` — References
- `gO` / `gW` — A search over what this file, or the whole project, defines (`:help picker`)

One result jumps there (`<C-o>` goes back). Several open the quickfix list. An answer that arrives after you moved or typed is dropped, and Ruvi waits 5 seconds at most.

### Signature

As you type the arguments of a call, its signature shows above the line, with the current parameter underlined. It closes at the end of the call. `<C-k>` hides it, and shows it again. To have it only with `<C-k>`, set `completion.signature = false`.

### Rename and code actions

- `grn` — Opens a box at the name, with the name in it; `<CR>` renames it in every file, `<Esc>` cancels. `:lsprename {name}` does it without the box
- `gra` — Lists the code actions, also for a selection; `<CR>` or a digit runs one

A change applies to all files or to none, as one undo step per file. Files that weren't open get a tab at the end of the bar, unsaved: `:wa` writes them. Ruvi refuses changes that create, rename or delete files, and edits a server sends later with `workspace/applyEdit`.

### Uses of a word

When the cursor rests on a name for `updatetime`, every place where this file uses the same thing lights up, in Normal and Insert mode. It is the thing that counts, not its letters: another variable of the same name stays dark. Moving the cursor or changing the text puts the light out. With some servers other words light their partners too, such as `return` and the places where its function ends. To turn it off, set `highlight_word = false`.

### Colors of names

The language server says what each name is, and it gets that color: in `io::stdin()`, `io` is a module. Names in the line of a closed fold too. The rest of the code keeps the colors of its grammar, and so does a name you change until you leave Insert mode. The colors are the theme's (`:help syntax`). To turn it off, set `server_colors = false`.

### Inlay hints

`<leader>uh` shows or hides, in this buffer, the types and parameter names the server infers, such as `let total`**`: u32`** `= add(`**`a:`** `1, 2)`. They aren't part of the file: the cursor skips them, and they are never saved or copied. To have them on from the start, set `inlay_hints = true`. They update when you leave Insert mode.

### Format

`<leader>f` formats the whole buffer, as one undo step. `:w`, `:wq` and `:x` also format the active buffer first; if the server is slow or fails, the file is saved as it is. `:wa` and `:wqa` don't format the other buffers. Only language servers format. Options: `[format]`.

### Completion

The menu opens as you type a word, `.`, `::` or `->`. The match is fuzzy. Names that still need an import are listed too, with their path beside them.

- `<Tab>` / `<C-y>` — Accept, and import the name if it needs it: one `u` takes back both
- `<C-n>` / `<Down>`, `<C-p>` / `<Up>` — Next / previous
- `<C-e>` — Hide until you type
- `<C-space>` — Open

If the server doesn't give the import within half a second, the name goes in alone and a message says so. What you type meanwhile comes after the name.

Some entries bring fields to fill in, such as a function's arguments. The first one is selected, in Select mode, and what you type takes its place:

- `<Tab>` / `<S-Tab>` — Next / previous field; with the menu open, `<Tab>` accepts first
- `<BS>` — Empty the selected field
- `<Esc>` — Normal mode; back in Insert mode inside that text, `<Tab>` still goes on

A field that appears more than once changes everywhere as you type. The fields end at the last one, or when the cursor leaves that text; `<Tab>` then indents again.

A path with a `/` lists its folder instead, folders first, even in files with no language server: `./`, `../`, `~/`, `$NAME/`, `/`, and in quotes any relative path. Relative ones start at the folder of the file. Accepting a folder goes on with what is in it. Hidden files show after a `.`.

Words of the file aren't candidates. Options: `[completion]`.

### Diagnostics

Each line shows a `•` beside the code in the color of its worst diagnostic, an underline for errors and warnings, and the message after the text, in the same color. New ones wait until you leave Insert mode. The statusline counts them, and the file tree marks the files with errors and warnings (`:help file-tree`). Without colors (`NO_COLOR`) the letter `E`, `W`, `I` or `H` stands for the `•`, and messages start with `E:`, `W:`, `I:` or `H:`.

The theme says whether messages are plain text or on a filled block. `diagnostic_style = "blocks"` or `"text"` chooses one for every theme. It also changes the messages under a line: those of plugins, and why a debugged program stopped.

- `]d` / `[d` — Next / previous, with a float
- `<C-w>d` — All of this line in a float
- `<leader>q` — All of the buffer in the location list, shown as the "Problems" panel (`:help window-placement`)

The float is a small box at the cursor: a bar in the severity's color and the message, its first line in that color too. It closes when you move or type.

Theme keys: `diagnostic_error_fg`, `diagnostic_warn_fg`, `diagnostic_info_fg`, `diagnostic_hint_fg`, and for blocks `diagnostic_blocks`, `diagnostic_error_block_bg`, `diagnostic_warn_block_bg`, `diagnostic_info_block_bg`, `diagnostic_hint_block_bg` (`:help theme`).

### Add a server

Add or replace servers in `~/.config/ruvi/servers.toml`. An entry with a built-in name replaces it completely.

```toml
[[server]]
name = "mylang_ls"
languages = ["mylang"]
command = ["mylang-ls", "--stdio"]
version = "1.0.0"

[server.download.x86_64-linux]   # x86_64/aarch64 + linux/macos/windows
url = "https://example.com/mylang-ls-1.0.0-linux.tar.gz"
sha256 = "<64 hex digits>"
archive = "tar.gz"               # gz | tar.gz | zip | binary
bin = "bin/mylang-ls"            # executable inside the package

# or build it with `cargo install --locked`:
# [server.cargo]
# crate = "mylang-ls"
# version = "1.0.0"
# features = ["lsp"]

# or show the user how to install it (package manager -> package):
# [server.system]
# pacman = "mylang-ls"
# brew = "mylang-ls"

[server.init_options]             # sent as initializationOptions
provideFormatter = true

[server.settings.mylang]          # answers workspace/configuration
lint = { enable = true }
```
