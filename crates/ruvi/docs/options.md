# Options Reference (`config.toml`)

Every key, with its type, default and use. Keys in a `[table]` are written `table.key`. Unknown keys are ignored, except in `[plugin_host]` and `[plugin.<name>]`, where they are errors (`:help config`, Errors). File location: `:help xdg`.

## General

- `config_version` — Integer, `6`. Format of the file; Ruvi manages it (`:help config`)
- `leader` — String, `" "`. The key `<leader>` stands for; anything that isn't one key means Space
- `localleader` — String, `" "`. The same for `<localleader>`
- `[keymaps]` — Tables. Change, add or disable any key (`:help config`, Keymaps)
- `have_nerd_font` — Bool, `true`. Use Nerd Font icons
- `mouse` — Bool, `true`. Click and scroll with the mouse
- `showmode` — Bool, `false`. No effect; the statusline always shows the mode
- `clipboard` — String, `"unnamedplus"`. Share yanks with the system clipboard; any other value doesn't
- `history.commands.enabled`, `history.search.enabled`, `history.files.enabled`, `history.marks.enabled`, `history.cursors.enabled`, `history.undo.enabled`, `history.breakpoints.enabled` — Bool, `false`. Remember that history between sessions (`:help persistence`)
- `history.commands.keep_days`, `history.search.keep_days`, `history.files.keep_days`, `history.marks.keep_days`, `history.cursors.keep_days`, `history.undo.keep_days`, `history.breakpoints.keep_days` — Integer, `30`. Days an entry stays after its last use
- `swapfile` — Bool, `true`. Keep a copy of unsaved changes, to recover them after a crash (`:help recovery`)
- `auto_save` — Bool, `false`. Save your changes by itself once the keyboard was still for `auto_save_delay` (`:help auto-save`)
- `auto_save_delay` — Integer ms, `1000`. That time
- `confirm` — Bool, `true`. Ask what to do when quitting, or `:e` with no file, would lose unsaved changes; `false` makes them fail (`E37`). Closing one file always asks (`:help confirm`)
- `autoread` — Bool, `true`. Reload files changed on disk when they have no unsaved changes
- `updatetime` — Integer ms, `250`. Idle time before plugins get `CursorHold`, and before `highlight_word` lights the uses of a word
- `timeoutlen` — Integer ms, `300`. Wait for the next key of a mapping, and before key hints show. Vim's own prefixes (`g`, `z`, `Z`, `[`, `]`, `<C-w>`) wait with no limit
- `question_delay` — Integer ms, `500`. A question that opens by itself (from a plugin, a package change, a language server or a recovery copy) waits until you stopped typing for this long, and takes its first key or click only after the same time. A window of a plugin with a text field waits the same way. `0` turns this off
- `theme` — String, `"ruvi-dark"`. Theme name (`:help theme`). Built-in themes are `"ruvi-dark"`, `"ruvi-light"`, `"catppuccin-mocha"` and `"high-contrast"`. Setting the `NO_COLOR` environment variable to a non-empty value suppresses all ANSI color codes while keeping bold, underline, undercurl, and reverse-video modifiers
- `transparent_background` — Bool, unset. `true` uses the terminal's background, `false` the theme's. Unset, the theme decides: `ruvi-dark` and `ruvi-light` paint theirs, the other built-in themes use the terminal's
- `home` — String, `""` (none). Plugin that draws the home screen when Ruvi starts with no file. It must also be listed as `[plugin.<name>]` with `allow = ["ui"]`. The `config.toml` Ruvi writes on the first start uses `"ruvi-home"`
- `[images]` — `paste_key`, `paste`, `open` and `max_bytes`, for images sent to a chat (`:help images`)
- `external_terminal` — Array of strings, `["alacritty", "--working-directory={dir}"]`. Command for `<leader>tt`; `{dir}` is the file's folder. The program is a name in `$PATH` or a full path. `[]` turns the key off
- `browser` — Array of strings, `["xdg-open", "{url}"]` (`"open"` on macOS). Command that opens a web page that a plugin asks for or that `gx` finds, once you say yes, and GitHub's pages for pull requests, unless a plugin opens them (`:help open-pull-request`); `{url}` is its address
- `review_pull_request` — Bool, `true`. Finishing a review offers to send what you accepted to GitHub, as a pull request (`:help review-pull-request`). `false` always writes it to your files
- `direct_pull_requests` — Array of strings, `[]` (none). Plugins that may ask you to send a review to GitHub before you read it, such as `["ruvi-harness"]` (`:help direct-pull-request`)

## Windows & Display

- `number` — Bool, `true`. Line numbers
- `relativenumber` — Bool, `false`. Relative line numbers; the cursor line keeps its own
- `wrap` — Bool, `true`. Wrap long lines (`<leader>uw` toggles it)
- `breakindent` — Bool, `true`. Wrapped lines keep their indent
- `tabstop` — Integer, `8`. Width of a tab
- `expandtab` — Bool, `true`. `<Tab>`, `>` and `<` indent with spaces, not tab characters; `.editorconfig` or `guess_indent` can change it per file
- `shiftwidth` — Integer, `4`. Columns per indent (`0` follows `tabstop`); `.editorconfig` or `guess_indent` can change it per file
- `cursorline` — Bool, `true`. Highlight the cursor line
- `scrolloff` — Integer, `10`. Lines kept visible around the cursor, also in the file picker and tree
- `textwidth` — Integer, `80`. Widest paragraph in the map tab (`:help map-tab`) and in the note over its code (`:help map-code`)
- `default_minimap` — String, `"current_level"`. Minimap shown first over code in the map tab, and over the chat of an agent on a map: `"current_level"` or `"whole_map"` (`:help map-minimap`)
- `map_line_detour` — Integer, `30`. On a map of cards, a line between two cards whose way round is longer than half as long again as the straight one, and this many columns more, shows only while the cursor is on one of them. A larger number shows more lines, with longer ways
- `max_minimaps` — Integer, `1`. Minimaps shown at once: `0`, `1` or `2`
- `map_smooth_scroll` — Boolean, `true`. The map tab glides when its view or one of its cards moves, instead of jumping (`:help map-tab`)
- `map_smooth_scroll_duration` — Integer, `150`. How long that glide takes, in milliseconds
- `map_transition_duration` — Integer, `300`. How long the cards of a map take to go to their places in another view, map or folder, in milliseconds. `0` puts them there at once, and so does `map_smooth_scroll = false` (`:help map-board`)
- `map_folders_layout` — String, `"tabs"`. Where a map with several open projects has the closed ones (`:help map-cards`): `"tabs"` over the open one, in an order that never changes; `"side"` in a column beside it, with more about each. A window with fewer than 80 columns always has tabs
- `review_map` — String, `"steps"`. What the map of an explained pull request (`:help read-pull-request`), or of a review with steps (`:help map-steps`), starts with: `"steps"` shows when something happens, then what follows; `"folders"` shows its files by folder, or the groups of the review. `s` on the map switches
- `signcolumn` — String, `"yes"`. `"no"` hides the sign column
- `foldcolumn` — Bool, `true`. Clickable fold markers (`▾` open, `▸` closed)
- `foldlevel` — Integer, `99`. No effect; folds start open
- `foldlevelstart` — Integer, `99`. No effect; folds start open
- `list` — Bool, `true`. Show whitespace
- `listchars.tab` — String, `"» "`. Shown for a tab
- `listchars.trail` — Char, `"·"`. Shown for trailing spaces
- `listchars.nbsp` — Char, `"␣"`. Shown for non-breaking spaces
- `splitright` — Bool, `true`. `:diffsplit` opens the other file on the right
- `splitbelow` — Bool, `true`. No effect: the terminal never splits one window above another
- `showtabline` — Integer, `1`. `0` never, `1` with two or more tabs, `2` always
- `max_file_tabs` — Integer, `0` (no limit). With more tabs of files than this, those used longest ago close, never one with unsaved changes (`:help close-old-files`)
- `tab_close_button` — String, `"hover"`. Tabs that show a close icon, with `mouse = true`: `"hover"` the one under the mouse, `"current"` also the current one, `"all"` or `"never"`. Tabs keep room for the icon, except with `"never"`
- `tab_close_icon` — String, `""`. The close icon. Empty means `󰅖` with `have_nerd_font`, else `✕`
- `tab_close_padding` — Integer, `1`. Blank columns before the close icon
- `tab_preview_animation` — Boolean, `true`. The preview tab types the word `preview`, then erases it. `false` keeps the word there (`:help preview-tab`)
- `tab_preview_hold` — Integer, `2000`. Milliseconds the typed word stays before it is erased
- `windows.open` — String, `"tab"`. Where new windows open. `"tab"` is the only value: the terminal never splits the screen (`:help window-placement`)
- `windows.help` — String, follows `windows.open`. The same for `:help`
- `windows.lists` — String, `"panel"`. Quickfix, location and LSP lists open in a panel under the code, or in a tab with `"tab"` (`:help window-placement`)
- `windows.split` — String, follows `windows.open`. The same for `:split`, `:vsplit`, `<C-w>s`, `<C-w>v` and plugins, which go to the file's tab
- `windows.diff` — String, `"split"`. `:diffsplit` shows both files side by side; `"tab"` puts the second one in a tab

## Search & Editing

- `ignorecase` — Bool, `true`. Ignore case when searching
- `smartcase` — Bool, `true`. An uppercase letter makes the search case-sensitive
- `hlsearch` — Bool, `true`. Highlight all matches
- `wrapscan` — Bool, `true`. Search wraps around the file
- `inccommand` — String, `"split"`. Preview `:s` in a split and highlight what it replaces; `"nosplit"` turns the preview off
- `yank_highlight` — Integer ms, `150`. Flash yanked text; `0` turns it off
- `autopairs` — Bool, `true`. Close brackets and quotes (`:help autopairs`)
- `guess_indent` — Bool, `true`. Detect the indent when a file opens
- `syntax_indent` — Bool, `true`. Indent new lines by the grammar's syntax tree
- `fixendofline` — Bool, `true`. A save ends the last line with a line break if it has none. An empty file stays empty, and `insert_final_newline` in `.editorconfig` wins
- `which_key` — Bool, `true`. Key hints panel (`:help which-key`), and the letters in the preview of `:s`
- `which_key_position` — `"bottom"` or `"corner"`, `"bottom"`. Where the key hints panel sits
- `which_key_rows` — Number, `0`. Rows of keys in the panel; `0` is 4 at the bottom and 12 in the corner
- `file_tree` — Bool, `true`. The `\` file tree
- `tray_icon` — Bool, `true`. An icon in the system's tray while the services of plugins run (`:help tray-icon`). Linux only
- `file_tree_layout` — Text, `"float"`. `"float"` is a box over the editor, `"preview"` a wider box with the selected file's text beside the list, `"sidebar"` a column at the left (`:help file_tree`)
- `file_tree_width` — Number, `35`. Columns of the sidebar; at least 16, at most half the screen
- `picker_layout` — String, `"palette"`. Where a search shows the text of the selected file: `"palette"` nowhere, `"side"` at the right, or `"stacked"` under the list (`:help search-preview`)

## Tables

- `packages.details` — Bool, `true`. `:packages` opens with the details of the selected row (`<Tab>` hides and shows them)
- `treesitter.ensure_installed` — Array of strings, `["rust"]`. Grammars installed when missing
- `treesitter.disabled` — Array of strings, `[]`. Grammars to turn off. Ruvi says nothing when one of them is missing (`:help packages`)
- `servers.ensure_installed` — Array of strings, `["rust_analyzer", "taplo"]`. Servers installed when missing, unless already in `$PATH`
- `statusline.style` — String, `"modern"`. Or `"classic"`: mode, file name, `row:col`
- `cmdline_completion.enabled` — Bool, `true`. Completion popup for `:` (`:help cmdline-completion`)
- `cmdline_completion.max_items` — Integer, `200`. Most candidates listed
- `cmdline_completion.visible_rows` — Integer, `10`. Rows shown at once
- `cmdline_completion.min_chars` — Integer, `0`. Characters typed before it opens
- `format.on_save` — Bool, `true`. Format before `:w`, `:wq` and `:x` (`:help lsp`). When the save fails, a `:q!` typed before the error showed does not run
- `format.timeout_ms` — Integer, `500`. Longest wait; a slow server means the file is saved as it is
- `format.skip_filetypes` — Array of strings, `["c", "cpp"]`. Not formatted on save; `<leader>f` still works
- `completion.enabled` — Bool, `true`. Completion menu in Insert mode (`:help lsp`)
- `completion.max_items` — Integer, `10`. Rows shown at once
- `completion.min_chars` — Integer, `1`. Letters typed before it opens (`0` counts as `1`); `.`, `::`, `->` and `<C-space>` always open it
- `completion.paths` — Bool, `true`. List the folder of a file path as you type it
- `completion.signature` — Bool, `true`. Show the signature of a call as you type its arguments (`:help lsp`)
- `lsp` — Bool, `true`. Use language servers (`:help lsp`)
- `highlight_word` — Bool, `true`. Light the uses of what the cursor rests on (`:help lsp`)
- `diagnostic_style` — String, `"theme"`. Messages of errors, warnings, infos and hints: `"theme"` as the theme says, `"blocks"` on a filled block, or `"text"` plain text (`:help lsp`)
- `server_colors` — Bool, `true`. Color names by what the language server says they are (`:help lsp`)
- `inlay_hints` — Bool, `false`. Types and parameter names inside lines (`:help lsp`)
- `lsp_progress.enabled` — Bool, `true`. Window with what a server or a package install is doing
- `lsp_progress.linger_ms` — Integer, `3000`. How long finished work stays
- `statuscolumn.marks` — Bool, `true`. Show marks in the sign column
- `statuscolumn.folds_open` — Bool, `true`. Show `▾` on open folds too
- `git_signs.enabled` — Bool, `true`. Mark lines that differ from the Git index (`:help git-signs`)
- `git_signs.signs` — Bool, `true`. A character in the sign column
- `git_signs.number` — Bool, `true`. Color the numbers of changed lines
- `git_signs.line` — Bool, `false`. Color the background of changed lines
- `git_signs.backline` — Bool, `false`. Color the background of their numbers and signs
- `git_signs.chars.add`, `git_signs.chars.change`, `git_signs.chars.delete`, `git_signs.chars.topdelete`, `git_signs.chars.changedelete`, `git_signs.chars.untracked` — String, `"+"`, `"~"`, `"_"`, `"‾"`, `"~"`, `""`. One cell each; `""` draws none
- `textobjects.ai` — Bool, `true`. mini.ai text objects (`:help text-objects`)
- `textobjects.n_lines` — Integer, `500`. Lines they search around the cursor
- `surround.enabled` — Bool, `true`. The `sa`, `sd` and `sr` keys
- `surround.n_lines` — Integer, `20`. Lines `sd` and `sr` search
- `indent_guides.enabled` — Bool, `true`. Guides on indent levels
- `indent_guides.scope` — Bool, `true`. Highlight the scope around the cursor
- `todo_comments.enabled` — Bool, `true`. Highlight `TODO:`, `FIXME:`, `NOTE:` in comments
- `chat_move` — String, `"mixed"`. How `j` and `k` move in a chat (`:help harness-chat`): `"mixed"` takes a block that fits in `chat_block_max_height` in one step and walks a taller one line by line; `"block"` and `"line"` always do one
- `chat_block_max_height` — Number, `0.5`. Share of the chat's height a block fits in, for `"mixed"`

## Plugin host

How Ruvi runs plugins (`:help plugin-api`). Times are in milliseconds, view sizes in percent of the screen (1-100).

- `plugin_host.max_restarts` — Integer, `3`. Crashes allowed inside the window; one more turns the plugin off until Ruvi restarts
- `plugin_host.restart_window_ms` — Integer, `60000`. Older crashes don't count
- `plugin_host.backoff_ms` — Integer, `500`. Wait after a crash; doubles each time
- `plugin_host.backoff_max_ms` — Integer, `30000`. Longest wait
- `plugin_host.startup_timeout_ms` — Integer, `10000`. Time to answer `initialize`
- `plugin_host.shutdown_timeout_ms` — Integer, `2000`. Time to exit before it is killed
- `plugin_host.request_timeout_ms` — Integer, `30000`. Time to finish a command or answer a call
- `plugin_host.long_request_timeout_ms` — Integer, `600000`. The same for `ui/confirm`, `browser/open` and `packages/run`, which wait for you
- `plugin_host.max_message_len` — Integer, `8388608`. Largest message in bytes; a bigger one ends the connection
- `plugin_host.view_float_width` — Integer, `60`. Width of a float that doesn't set its own
- `plugin_host.view_float_height` — Integer, `70`. The most it takes in height; a float is only as tall as its lines need
- `plugin_host.view_panel_width` — Integer, `40`. Width of a right panel
- `plugin_host.view_panel_height` — Integer, `40`. Height of a bottom panel

## Example

```toml
theme = "ruvi-light"
scrolloff = 8

[statusline]
style = "classic"

[treesitter]
ensure_installed = ["rust", "lua"]
```
