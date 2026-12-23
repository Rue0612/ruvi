# Options Reference (`config.toml`)

Every `config.toml` key, with type, default and an example. Keys in a
`[table]` are written `table.key`. Run `:help <name>` to jump to one (for
example `:help scrolloff` or `:help statusline.style`). Unknown keys are
ignored; other errors: `:help config`. File location: `:help xdg`.

## General

### `config_version`
Integer, default `2`. The format the file is written in; leave it as Ruvi
wrote it. Migrations: `:help config` ("config_version and migrations").

### `leader`
String, default `" "` (Space). The one key that `<leader>` stands for, in
default keys and in `[keymaps]` (`:help config`, "Keymaps"). Anything that is
not one key falls back to Space.

### `localleader`
String, default `" "`. The one key `<localleader>` stands for. Same rules as `leader`.

### `[keymaps]`
Tables of key bindings: change, add or disable any key, per mode and filetype.
See `:help config` (Keymaps); `:help keymaps` shows the keys in effect.

### `have_nerd_font`
Bool, default `true`. Use Nerd Font icons in the file tree, which-key and the
gutter. Set `false` for plain-text fallbacks.

### `mouse`
Bool, default `true`. Click to move the cursor, click fold arrows and tabs,
scroll with the wheel. `false` ignores the mouse.

### `showmode`
Bool, default `false`. Accepted; the mode is always shown in the statusline.

### `clipboard`
String, default `"unnamedplus"`. `"unnamedplus"` syncs the unnamed register
with the OS clipboard (`"+`); any other value keeps registers private to Ruvi.

### `undofile`
Bool, default `true`. Keep undo history across sessions (`:help persistence`).

### `confirm`
Bool, default `true`. Ask `[S]ave / [D]iscard / [C]ancel` instead of failing on
`:q`, `:qa`, `:bd` and `:e` with unsaved changes (`:help confirm`).

### `autoread`
Bool, default `true`. Reload files changed on disk when the buffer is clean
(`:help watcher`).

### `updatetime`
Integer ms, default `250`. Idle time in Normal mode before plugins get their
idle (CursorHold) event.

### `timeoutlen`
Integer ms, default `300`. How long Ruvi waits for the next key of a mapping
before acting on what was typed (also the `s` / surround delay and the
which-key popup delay).

### `theme`
String, default `"catppuccin-mocha"`. Theme name; see `:help theme`.

### `transparent_background`
Bool, default `true`. Use the terminal background instead of the theme's `bg`.

### `home`
String, default `""` (no home screen). The external plugin that draws the
home screen when Ruvi starts without a file, a directory or text on stdin.
The plugin must also have its own `[plugin.<name>]` table with `allow = ["ui"]`:
Ruvi never installs a plugin that `config.toml` does not list. The
`config.toml` that Ruvi writes on its first start sets `home = "ruvi-home"`
and lists that plugin (`:help config`); set `home = ""` to start on an empty
buffer. The home never delays Frame 1 and goes away when you open a file,
change the text or enter Insert mode. Writing your own home:
`:help plugin-api`.

```toml
home = "ruvi-home"

[plugin.ruvi-home]
url     = "https://github.com/Rue0612/ruvi-home"
version = "0.1"
allow   = ["ui"]
```

### `external_terminal`
Array of strings, default `["alacritty", "--working-directory={dir}"]`.
Command run by `<leader>tt`; `{dir}` becomes the current file's directory (or
the working directory).

```toml
external_terminal = ["kitty", "--directory", "{dir}"]
```

## Windows & Display

### `number`
Bool, default `true`. Absolute line numbers.

### `relativenumber`
Bool, default `false`. Relative line numbers (the cursor line keeps its absolute number).

### `wrap`
Bool, default `true`. Soft-wrap long lines (`<leader>uw` toggles it).

### `breakindent`
Bool, default `true`. Wrapped lines keep the indent of their line.

### `tabstop`
Integer, default `8`. Display width of a tab.

### `expandtab`
Bool, default `true`. New buffers indent with spaces instead of tabs. An
`.editorconfig` or `guess_indent` can change it for one file; `:set expandtab`
changes it for the current buffer until Ruvi exits.

### `shiftwidth`
Integer, default `4`. Columns per indent level in new buffers (`0` follows
`tabstop`). An `.editorconfig` or `guess_indent` can change it for one file;
`:set shiftwidth=<N>` changes it for the current buffer until Ruvi exits.

### `cursorline`
Bool, default `true`. Highlight the cursor line.

### `scrolloff`
Integer, default `10`. Lines kept visible above and below the cursor. The
file picker and the file tree keep the same margin around the selected entry.
`:set scrolloff=<N>` changes it until Ruvi exits; config.toml stays the source.

### `textwidth`
Integer, default `80`. The widest a paragraph gets, in cells. The map tab
wraps a node's explanation at this width when the node grows (`:help
map-tab`), and the note over a code node's code is at most this wide, its
left line included (`:help map-code`).

### `default_minimap`
String, default `"current_level"`. The minimap that full-screen code in the
map tab starts with: `"current_level"` shows the map of the level you are in,
`"whole_map"` the whole flow's map. `<leader>hto` switches while Ruvi runs
(`:help map-minimap`).

### `max_minimaps`
Integer, default `1`. How many minimaps show at once over full-screen code in
the map tab. `0` shows none; `2` shows both, inside a group's map. Values above
`2` show both.

### `chat_move`
String, default `"mixed"`. How `j` and `k` move in a plugin's chat (`:help
harness-chat`): `"mixed"` takes a block that fits in `chat_block_max_height`
in one step and walks a taller one line by line, `"block"` always moves one
block, `"line"` always one line.

### `chat_block_max_height`
Number, default `0.5`. With `chat_move = "mixed"`, the tallest block `j` and
`k` take in one step, as a share of the chat's height (`0` to `1`).

### `signcolumn`
String, default `"yes"`. `"yes"` always reserves the sign column; `"no"`
hides it.

### `foldcolumn`
Bool, default `true`. Fold markers in the gutter (`▾` open, `▸` closed; clickable).

### `foldlevel`
Integer, default `99`. Accepted; folds start open (`:help folds`).

### `foldlevelstart`
Integer, default `99`. Accepted; folds start open.

### `list`
Bool, default `true`. Show invisible whitespace.

### `listchars.tab`
String, default `"» "`. Glyphs for a tab.

### `listchars.trail`
Char, default `"·"`. Glyph for trailing spaces.

### `listchars.nbsp`
Char, default `"␣"`. Glyph for non-breaking spaces.

### `splitright`
Bool, default `true`. Vertical splits open to the right.

### `splitbelow`
Bool, default `true`. Horizontal splits open below.

### `showtabline`
Integer, default `1`. `0` never, `1` only with two or more tabs, `2` always
(`:help tabs`).

### `tab_close_button`
String, default `"hover"`. Which tabs show a close icon after the label; a
click on it closes that tab: `"hover"` only the tab under the mouse,
`"current"` the current tab and the tab under the mouse, `"all"` every tab,
`"never"` none. Every tab keeps room for the icon, shown or not, so tabs
never move when the mouse passes over them; `"never"` keeps no room.
Needs `mouse = true`.

### `tab_close_icon`
String, default `""`. The close icon. Empty picks `󰅖` with
`have_nerd_font = true` and `✕` without.

### `tab_close_padding`
Integer, default `2`. Blank columns between a tab's label and its close icon.

### `windows.open`
String, default `"tab"`. Where new windows open: `"tab"` puts each one in a
new tab after the current one, so only one window is on screen; `"split"`
splits the current window like Vim. The keys below override it per kind
(`:help window-placement`).

```toml
[windows]
open = "tab"
help = "split"   # keep :help next to the code
```

### `windows.help`
String, no default (uses `windows.open`). Where `:help` opens. An open help
window is reused: from any tab with `"tab"`, from the current tab with
`"split"`.

### `windows.lists`
String, no default (uses `windows.open`). Where quickfix and location lists
open (`:copen`, `:lopen`, LSP references, `<leader>q` diagnostics).

### `windows.split`
String, no default (uses `windows.open`). Where `:split`, `:vsplit`,
`<C-w>s` and `<C-w>v` open.

### `windows.diff`
String, default `"split"`. Where `:diffsplit` opens; a diff needs both sides
on screen.

## Search & Editing

### `ignorecase`
Bool, default `true`. Case-insensitive search (`:help search`).

### `smartcase`
Bool, default `true`. An uppercase letter in the pattern makes it case-sensitive.

### `hlsearch`
Bool, default `true`. Highlight every match of the last search (`:noh` clears
it until the next search).

### `wrapscan`
Bool, default `true`. `n` and `N` wrap around the end of the buffer.

### `inccommand`
String, default `"split"`. `"split"` previews `:s` in a bottom split;
`"nosplit"` does not.

### `yank_highlight`
Integer ms, default `150`. Flash yanked text; `0` turns it off.

### `autopairs`
Bool, default `true`. Close brackets and quotes as you type (`:help autopairs`).

### `guess_indent`
Bool, default `true`. Detect tabs/spaces and indent width when a file opens
(`:help guess_indent`).

### `which_key`
Bool, default `true`. Key hint popup after `<leader>` and other prefixes
(`:help which-key`).

### `file_tree`
Bool, default `true`. Enable the `\` file tree; `false` leaves `\` unbound.

## Tables

### `treesitter.ensure_installed`
Array of strings, default `["rust"]`. Grammar packages installed when missing
(`:help grammars`).

### `treesitter.disabled`
Array of strings, default `[]`. Installed grammars to keep turned off.

### `servers.ensure_installed`
Array of strings, default `["rust_analyzer"]`. Language servers installed when
missing, unless the server is already in `$PATH` (`:help packages`).

### `statusline.style`
String, default `"modern"`. `"modern"` (like mini.statusline) or `"classic"`
(mode, file name, `row:col`).

### `cmdline_completion.enabled`
Bool, default `true`. Show the live completion popup while typing a `:`
command (`:help cmdline-completion`). `false` turns the popup and its keys off.

### `cmdline_completion.max_items`
Integer, default `200`. Most candidates computed and listed.

### `cmdline_completion.visible_rows`
Integer, default `10`. Rows of the popup shown at once; it scrolls.

### `cmdline_completion.min_chars`
Integer, default `0`. Characters typed on the line before the popup opens
(`0` opens it as soon as `:` is typed).

### `format.on_save`
Bool, default `true`. Format the active buffer with the language server just
before `:w`, `:wq`, `:x` and `ZZ` write it (`:help lsp`, "Format").

### `format.timeout_ms`
Integer, default `500`. Longest wait for the server when formatting before a
write, in milliseconds; a slow server means the file is written as it is.

### `format.skip_filetypes`
Array of strings, default `["c", "cpp"]`. Filetypes not formatted on save;
`<leader>f` still formats them. The list replaces the default.

### `completion.enabled`
Bool, default `true`. Show the completion menu while typing in Insert mode
(`:help lsp`, "Completion"). `false` turns the menu and its keys off.

### `completion.max_items`
Integer, default `10`. Rows of the completion menu shown at once; it scrolls.

### `completion.min_chars`
Integer, default `1`. Characters of a word typed before the menu opens by
itself (`0` counts as `1`). `.` and `::` open it at any time, and `<C-space>`
opens it by hand.

### `plugin_host.max_restarts`
Integer, default `3`. How many times an external plugin may crash inside
`plugin_host.restart_window_ms` and still be restarted; one more turns it off until
Ruvi restarts (`:help plugin-api`).

### `plugin_host.restart_window_ms`
Integer, default `60000`. Crashes older than this many milliseconds no longer
count.

### `plugin_host.backoff_ms`
Integer, default `500`. Milliseconds a crashed plugin waits before it may be
started again; the wait doubles with each crash in the window.

### `plugin_host.backoff_max_ms`
Integer, default `30000`. Longest wait between a crash and the next start.

### `plugin_host.startup_timeout_ms`
Integer, default `10000`. Time a plugin gets to answer `initialize`.

### `plugin_host.shutdown_timeout_ms`
Integer, default `2000`. Time a plugin gets to answer `shutdown` and exit
before Ruvi kills it.

### `plugin_host.request_timeout_ms`
Integer, default `30000`. Time a plugin gets to finish a command, and Ruvi gets
to answer a plugin's call.

### `plugin_host.long_request_timeout_ms`
Integer, default `600000` (10 minutes). Time Ruvi has to answer a plugin's
`packages/run` call, which waits for your y/n and for the download. Other calls
use `plugin_host.request_timeout_ms`.

### `plugin_host.max_message_len`
Integer, default `8388608`. Largest message in bytes accepted from a plugin; a
bigger one ends the connection.

### `plugin_host.view_float_width`
Integer, default `60`. Width, in percent of the screen (1-100), of a floating
plugin window that does not choose its own (`:help plugin-api`, "Views").

### `plugin_host.view_float_height`
Integer, default `70`. Height of such a floating window, in percent.

### `plugin_host.view_panel_width`
Integer, default `40`. Width of a plugin panel at the right edge, in percent.

### `plugin_host.view_panel_height`
Integer, default `40`. Height of a plugin panel at the bottom edge, in percent.

### `statuscolumn.marks`
Bool, default `true`. Show marks `a-z` / `A-Z` in the sign column.

### `statuscolumn.folds_open`
Bool, default `true`. Also show `▾` on open folds, not only `▸` on closed ones.

### `textobjects.ai`
Bool, default `true`. mini.ai text objects instead of plain Vim ones.

### `textobjects.n_lines`
Integer, default `500`. Lines searched around the cursor.

### `surround.enabled`
Bool, default `true`. `sa` / `sd` / `sr` keys.

### `surround.n_lines`
Integer, default `20`. Lines searched by `sd` / `sr`.

### `indent_guides.enabled`
Bool, default `true`. Draw `▎` guides on indent levels.

### `indent_guides.scope`
Bool, default `true`. Highlight the tree-sitter scope around the cursor.

### `todo_comments.enabled`
Bool, default `true`. Highlight `TODO:`, `FIXME:`, `NOTE:` ... in comments
(`:help todo_comments`).

## Example

```toml
theme = "catppuccin-mocha"
scrolloff = 8
relativenumber = true

[statusline]
style = "classic"

[treesitter]
ensure_installed = ["rust", "lua"]
```
