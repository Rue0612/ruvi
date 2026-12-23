# Configuration, Themes & Keymaps

## XDG Paths

- Config: `~/.config/ruvi/config.toml`
- Themes: `~/.config/ruvi/themes/<name>.toml`
- Data (undofile, state, trusted roots, packages): `~/.local/share/ruvi/`
- Package lockfile: `~/.config/ruvi/packages.lock` (`:help packages`)
- State & Logs (recovery, `ruvi.log`): `~/.local/state/ruvi/`

## The shipped `config.toml`

When `~/.config/ruvi/config.toml` does not exist, Ruvi uses the config it
ships with and, after the first screen is drawn, writes it there so you can
see and change it. It only sets the home screen and lists its plugin:

```toml
config_version = 2
home = "ruvi-home"

[plugin.ruvi-home]
url     = "https://github.com/Rue0612/ruvi-home"
version = "0.1"
allow   = ["ui"]
```

Ruvi installs `ruvi-home` in the background like any listed plugin, and the
home screen appears as soon as the download finishes, on that same first
start, unless you already opened a file, typed or entered Insert mode.
Offline, a message says the plugin could not be installed and Ruvi tries
again at the next start. An existing `config.toml` is never
changed: to get the home screen there, copy these lines into it. Plugins are
always listed in `config.toml`; Ruvi never installs one on its own (decision
0019). Everything else keeps the defaults below.

## When `config.toml` has an error

If `config.toml` cannot be read or parsed, Ruvi says so on the message line
at startup, with the place of the error (line and column start at 1):

```
config.toml:12:9: invalid type: string "many", expected usize (ignored `scrolloff`, rest applied)
```

A top-level key or section with a bad value is ignored and uses its default;
every other section of your file still applies. When the file is not valid
TOML at all (an unclosed bracket, say), Ruvi cannot tell the sections apart
and uses the built-in defaults (no plugins, no home screen), and the message
ends with `(using defaults)`. Fix the file and save it (`:help config-reload`).
The same message is written to `~/.local/state/ruvi/ruvi.log`.

## Reloading `config.toml`

Ruvi reads `config.toml` again when you save it, and the message line says
`config.toml reloaded`. A save that changes nothing says nothing. Most options
apply at once: the display options (`number`, `wrap`, `scrolloff`, `list`, ...),
search and `inccommand`, `timeoutlen`, `updatetime`, `which_key`, `autopairs`,
`[textobjects]`, `[surround]`, `[statusline]`, `[statuscolumn]`, `showtabline`,
`[windows]`, `[cmdline_completion]`, `[completion]`, `[format]`, `clipboard`, `theme`, and every `[keymaps]`
entry (a key you remove goes back to its default). A window whose `tabstop`
came from an `.editorconfig` keeps it unless you change `tabstop`.

These options run something once at startup, so a change to them waits for the
next start; Ruvi keeps the running value and names them in the message, for
example `config.toml reloaded (restart to apply: lsp, plugin)`:
`leader`, `localleader`, `have_nerd_font`, `file_tree`, `external_terminal`,
`lsp`, `[lsp_progress]`, `[servers]`, `[treesitter]`, `[plugin.<name>]`,
`[plugin_host]` and `home`.

If the new file cannot be used at all (invalid TOML, or a `config_version` newer
than this Ruvi), Ruvi keeps the config it was running and says why, with the
place of the error and `(kept the previous config)`. A section with a bad value
is ignored as at startup (the rest applies). Nothing is reset while you type.

## `config_version` and migrations

The first setting of `config.toml` says which format the file is written in:

```toml
config_version = 2
```

A file without it is version 1, the format before the key existed. When a
new Ruvi changes the format, it raises the version and ships a migrator for
the step. This is the only time Ruvi writes to an existing `config.toml`. On
start, a file at an older version is migrated one version at a
time: Ruvi saves the text it read as `config.toml.bak`, next to
`config.toml` (replacing an older backup), and writes the migrated file back.
Comments, blank lines and the order of your keys are kept. The message line
says it once:

```
config.toml: migrated to config_version 2; old file kept as config.toml.bak
```

- If the file cannot be written (read-only, or a link into a read-only
  store), the migrated settings still apply and the message says
  `in memory only` on every start, until the file is updated by hand.
- If an old file cannot be migrated as it is (say, a plugin declared both as
  `[plugins.x]` and `[plugin.x]`), Ruvi leaves it alone, reads what it can
  and says what to fix.
- A `config_version` newer than the running Ruvi, or one that is not a whole
  number from 1 up, is not read: Ruvi uses the defaults, says which version
  it supports and leaves the file untouched. Update Ruvi, or restore
  `config.toml.bak`.
- Ruvi migrates only its own keys. A plugin's options, under
  `[plugin.<name>.config]`, belong to the plugin and are copied unchanged.

The steps so far: 1 to 2 turns the old plugin forms, `[[plugin]]` entries
and `[plugins.<name>]` tables, into `[plugin.<name>]`, and moves the
settings of `[plugins]` to `[plugin_host]` (`:help packages`). Decision 0026
has the reasons.

## Layer-1 Defaults (`config.toml`)

```toml
config_version = 2   # the file format (:help config_version)
leader = " "
localleader = " "
have_nerd_font = true
number = true
relativenumber = false
mouse = true
showmode = false
clipboard = "unnamedplus"
wrap = true
breakindent = true
tabstop = 8
expandtab = true    # indent with spaces (editorconfig/guess_indent can override)
shiftwidth = 4
undofile = true
ignorecase = true
smartcase = true
hlsearch = true
wrapscan = true
signcolumn = "yes"
foldcolumn = true   # clickable fold markers: ▾ open, ▸ closed
yank_highlight = 150 # flash yanked text for 150 ms (0 = off)
autopairs = true     # close brackets and quotes as you type
external_terminal = ["alacritty", "--working-directory={dir}"] # <leader>tt
guess_indent = true  # detect tabs/spaces and indent width on open (:help files)
updatetime = 250
timeoutlen = 300
splitright = true
splitbelow = true
list = true
inccommand = "split"
cursorline = true
scrolloff = 10
confirm = true
autoread = true
theme = "catppuccin-mocha"
transparent_background = true
home = ""            # no home screen; the shipped config.toml sets "ruvi-home"
```

## Themes & Hot-Reload

Ruvi ships with a built-in **Catppuccin Mocha** theme (`transparent_background = true` emits `Color::Reset` for terminal transparency).
Custom TOML themes in `~/.config/ruvi/themes/<name>.toml` support `inherits = "<parent>"` and hot-reload automatically when saved.

## Folds

Folds come from the language's tree-sitter `folds.scm` and start open.
`zc` / `zo` / `za` / `zR` / `zM` work as in Vim, plus `<leader>z` (toggle),
`<leader>Z` (close all) and `<leader>O` (open all). Clicking a fold marker
in the fold column toggles that fold.

A closed fold shows its first line, indentation and syntax colors kept,
followed by a summary of what is hidden in the comment color:
`fn login(user: &str) {...}`, `let token = login(...);`,
`local function add(a, b)...`. Theme keys: `folded_fg`, `folded_bg`
(rest of the line), `foldcolumn_fg` (markers).

## Gutter (statuscolumn)

The gutter left of the text works like snacks.nvim's statuscolumn: the
sign column (2 cells) shows marks (`a`-`z`, and `A`-`Z` set in this file)
on their lines, then the line number, then the fold marker (`▾` open,
`▸` closed; click it to toggle the fold, with `foldcolumn = true`).
Example: `q   12 ▾ fn main() {`.

```toml
[statuscolumn]
marks = true      # marks in the sign column
folds_open = true # also mark open folds, not only closed ones
```

Theme keys: `mark_sign_fg` (marks), `sign_fg`, `gutter_fg`,
`gutter_active_fg` (line numbers), `foldcolumn_fg` (fold markers).

## Yank Highlight

Like `vim.hl.on_yank()` in Rue's Neovim, yanked text flashes for
`yank_highlight` milliseconds (`150`; `0` turns it off), also after a Visual
yank, but not while a macro runs. Theme keys: `yank_fg`, `yank_bg`
(Catppuccin's `IncSearch`).

## Indent Guides

Like indent-blankline.nvim (ibl, default setup) in Rue's Neovim: a `▎` on
every indent level (`shiftwidth`), also across blank lines, which take the
indentation of the next line (plus one more guide before a `}`, `]`, `)` or
`end` line). Alignment spaces deeper than the previous level get no guide
(ibl's smart indent cap). With `list`, tab indents show the `listchars` tab
character in the guide color. Wrapped lines repeat the guides over their
`breakindent`. Buffers without a filetype, `help` and `gitcommit` show none.
Theme key: `indent_guide_fg` (Catppuccin's `IblIndent`, Surface0).

Scope (`scope = true`, the default, needs the language's tree-sitter
grammar): the guide of the scope around the cursor (the innermost block,
function, `if`, `match` arm, object, ... from ibl's per-language node list)
takes `indent_scope_fg` (Catppuccin's `IblScope`, Overlay2) from the line
after its start to its end, and the scope's first line is underlined in that
color (its last line too, when it is indented deeper than the first).

```toml
[indent_guides]
enabled = true
scope = true
```

## Todo Comments

Like todo-comments.nvim in Rue's Neovim (`signs = false`, other options at
their defaults). A keyword followed by a colon inside a comment (needs the
language's tree-sitter grammar) gets a bold badge in the keyword's color, one
cell wider on each side, and the rest of the line takes that color. The next
comment lines continue the color from the keyword's column (multiline todos).
Keywords are case-sensitive and must start a word; lines longer than 400
bytes are ignored. Groups: `FIX` (`FIXME`, `BUG`, `FIXIT`, `ISSUE`), `TODO`,
`HACK`, `WARN` (`WARNING`, `XXX`), `PERF` (`OPTIM`, `PERFORMANCE`,
`OPTIMIZE`), `NOTE` (`INFO`), `TEST` (`TESTING`, `PASSED`, `FAILED`).
Theme keys (Catppuccin Mocha defaults): `todo_fix_fg` (Red), `todo_todo_fg`
(Sky), `todo_hack_fg` and `todo_warn_fg` (Yellow), `todo_perf_fg` and
`todo_test_fg` (Flamingo), `todo_note_fg` (Teal), and `todo_keyword_fg`
(black text on the badge).

```toml
[todo_comments]
enabled = true
```

## Auto Pairs

`autopairs = true` (the default) closes brackets and quotes in Insert mode
like nvim-autopairs with its default setup; see `:help editing` (Auto Pairs)
for the rules. `autopairs = false` turns it off.

## Text Objects

`[textobjects]` turns on mini.ai text objects (`ai = true`, default) and
sets how many lines around the cursor they search (`n_lines = 500`). See
`:help text-objects` for the objects and keys.

```toml
[textobjects]
ai = true
n_lines = 500
```

## Surround

`[surround]` turns on the mini.surround keys `sa`, `sd`, `sr` (`enabled =
true`, default) and sets how many lines `sd` / `sr` search (`n_lines = 20`).
See `:help surround` for the keys.

```toml
[surround]
enabled = true
n_lines = 20
```

## File Tree

The built-in file tree opens with `\` and with `ruvi <dir>`. Set
`file_tree = false` to turn it off: the `\` key is left unmapped and
`ruvi <dir>` opens no tree.

## External terminal

`<leader>tt` opens a separate terminal window in the directory of the
current file (the working directory for an unnamed buffer). The window is
detached, so it stays open when Ruvi quits. The command is
`external_terminal` in `config.toml`; `{dir}` stands for the directory:

```toml
external_terminal = ["alacritty", "--working-directory={dir}"] # default
```

An empty list (`external_terminal = []`) leaves `<leader>tt` unmapped. When
the program cannot start, the command line shows a `WARN` message.

## Statusline

Each window has a statusline. The default `[statusline] style = "modern"`
follows Neovim's `mini.statusline`: mode | git branch | file name | fill | file info |
search count and `LINE:COL`, for example
` Normal   main  /home/rue/ruvi/src/main.rs[+]  ...  rust utf-8[unix] 4.21KiB  3/7 12:5 `.
The mode block and the right block take the mode color (Normal blue, Insert
green, Visual mauve, Replace red, Command peach, others teal). Narrow
windows shorten it like mini.statusline: below 120 columns the mode is one
letter and file info is only the type; below 140 the path is relative to
the working directory; below 75 the search count hides; below 40 the
branch hides. The branch shows only for files in the project repository,
and windows without focus show only their full path. With
`have_nerd_font = false` icons become text (`Git main`).

`style = "classic"` keeps the older bar (`NORMAL`, file name, `row:col`).

```toml
[statusline]
style = "modern" # or "classic"
```

Theme keys: `statusline_mode_fg`, `statusline_mode_bg` (Normal),
`statusline_insert_bg`, `statusline_visual_bg`, `statusline_replace_bg`,
`statusline_command_bg`, `statusline_other_bg`, `statusline_devinfo_fg`,
`statusline_devinfo_bg` (git and file info), `statusline_fg`,
`statusline_bg` (file name and fill), `statusline_inactive_fg`,
`statusline_inactive_bg`.

## Tabline

`showtabline = 1` (default) shows a Neovim-style tabline only when two or
more tabpages are open; `0` hides it, `2` always shows it. See `:help
splits` for what it shows.

```toml
tab_close_button = "hover"   # "hover", "current", "all" or "never"
tab_close_icon = ""          # empty: 󰅖 with have_nerd_font, ✕ without
tab_close_padding = 2        # blank columns between the label and the icon
```

## Key Hints (which-key)

With `which_key = true` (default), starting a multi-key command opens a
panel at the bottom listing the keys that can come next: `<leader>`, `g`,
`z`, `[`, `]`, `<C-w>`, `"` (registers and their contents), `'` / `` ` ``
(marks), an operator such as `d` (motions, then `i` / `a` text objects),
and charwise `v`. Single-key commands and single letters other than `g` /
`z` never open it. Groups show as `+Name` after the commands. While it is
open the prefix does not time out: `<BS>` goes back one key, `<Esc>`
closes, `<C-d>` / `<C-u>` scroll a long list. The command line shows the
keys typed so far (`<leader> » u`). Theme keys: `which_key_group_fg`,
`which_key_desc_fg`, `which_key_separator_fg`.

## Keymaps

Every key bound by Ruvi's features can be changed, added or disabled in the
`[keymaps]` section of `config.toml`. `:help keymaps` lists the keys in effect
right now (the defaults plus your changes); which-key shows the same keys.
`leader` and `localleader` (one key each, `" "` by default) set what
`<leader>` and `<localleader>` mean in default keys and in your own.

```toml
[keymaps.normal]
"<leader>x" = "fold.toggle"                         # bind a key
"<leader>w" = { action = ":write", desc = "Save" }  # with your own description
"<leader>sg" = false                                # disable a key (`""` works too)
"<leader>sf" = "picker.grep"                        # change what a default key does

[keymaps.file_tree]                                 # keys inside the file tree
q = false
"<C-j>" = "file_tree.down"

[keymaps.filetype.rust.normal]                      # only in Rust buffers
"<leader>x" = "lsp.hover"
```

- **Contexts** (the sub-table name): `normal`, `insert`, `visual` (all three
  Visual modes), `command`, `operator_pending`, `select`, the popup name
  `file_tree`, `map` (the map tab, `:help map-tab`), `map_edit` (editing
  code in the map tab, `:help map-code`), and
  `filetype.<filetype>.<mode>` for one filetype.
- **Keys** use Vim notation: `<leader>sf`, `<C-Left>`, `<CR>`, `gd`, `<Bslash>`.
- **Actions** are one of: a built-in action name (table below); a feature
  command id (`picker.files`, `picker.grep`, `file_tree.toggle`,
  `external_term.open`, `lsp.hover`, `lsp.signature_help`, `lsp.definition`, `lsp.declaration`,
  `lsp.implementation`, `lsp.type_definition`, `lsp.references`, and the
  `file_tree.*` commands: `close`, `down`, `up`, `top`, `bottom`, `activate`,
  `collapse_or_parent`, `create`, `rename`, `delete`, `copy`, `cut`, `paste`,
  `yank_path`, `toggle_hidden`, `filter`, `refresh`, and the plugin review's
  `review.accept_hunk`, `review.reject_hunk`, `review.accept_file`,
  `review.reject_file`, `review.finish`, `review.quit`, `review.toggle_view`,
  `review.toggle_map`, and the map tab's `map.select_left`, `select_down`,
  `select_up`, `select_right`, `pan_left`, `pan_down`, `pan_up`,
  `pan_right`, `zoom_in`, `zoom_out`, `whole`, `frame`, `next_node`,
  `prev_node`, `enter`, `next_filter`, `prev_filter`);
  or `":command"` to run
  an Ex command (`":write"`, `":set wrap!"`); or the id of an external
  plugin's command, `plugin.<name>.<Command>` (`:help plugin-api`). A plugin's
  default keys are bound before yours, so you can move or disable them too.
- Disabling (`false`) removes a default key. Disabling a key that is
  built into the editing grammar (`x`) makes it do nothing; disabling it in
  `filetype.<ft>.<mode>` hides it only there. `"none"` binds a key to nothing.
- Your keys win over the defaults, a filetype key over a mode key, and a
  popup key over both. A mistake (unknown action, bad notation, unknown
  context) is skipped, shown once in the command line and written to the
  log; the other keys still apply.
- Changes apply when you save `config.toml` (`:help config-reload`), except `leader` and `localleader`, which wait for a restart.
- Not configurable yet: the keys of the grammar itself (`hjkl`, operators,
  text objects: disable them, or bind a key to an Ex command), keys typed
  inside the picker, the package screen and prompts, and the which-key popup.

| Action | Does |
| --- | --- |
| `search.clear_highlight` | Clear search highlight |
| `diagnostics.to_loclist` / `diagnostics.float` | Diagnostics in the location list / float |
| `quickfix.select` | Jump to the quickfix entry |
| `wrap.toggle` | Toggle line wrap |
| `fold.toggle` / `fold.open` / `fold.close` | Toggle / open / close the fold under the cursor |
| `fold.open_all` / `fold.close_all` | Open / close all folds |
| `window.focus_left` / `_down` / `_up` / `_right` | Focus the window on that side |
| `window.switch_recent` | Switch to the previously used window in any tab (`<S-Tab>`) |
| `window.close` / `window.only` / `window.equalize` | Close / keep only / equalize windows |
| `tab.next` / `tab.prev` | Next / previous tab |
| `scroll.center` / `scroll.top` / `scroll.bottom` | Cursor line to center / top / bottom |
| `scroll.half_down` / `half_up` / `page_down` / `page_up` | Scroll |
| `edit.undo` / `edit.redo` | Undo / redo |
| `editor.write` / `editor.quit` / `editor.suspend` | Save / quit / suspend |
| `mode.command` / `mode.visual` / `mode.visual_line` | Enter command line / Visual / Visual line |
| `cmdline.complete_next` / `complete_prev` | Next / previous `:` completion (`[keymaps.command]`; built in: `<Tab>` / `<S-Tab>`) |
| `cmdline.complete_next_or_history` / `complete_prev_or_history` | Same, falling back to history (built in: `<C-n>` / `<C-p>`) |
| `cmdline.complete_dismiss` | Close the `:` completion popup (built in: `<C-e>`) |
| `none` | Do nothing |

## Command-line Completion

```toml
[cmdline_completion]
enabled = true       # false turns the `:` popup off
max_items = 200
visible_rows = 10
min_chars = 0
```

See `:help cmdline-completion`.

## Windows

```toml
[windows]
open = "tab"     # "tab" or "split"; where new windows open
# help = "tab"   # per-kind overrides: help, lists, split
diff = "split"   # a diff needs both sides visible
```

See `:help window-placement`.

## Keymap Scopes

Keybindings resolve strictly in layered precedence:
`Popup(float_id)` > `BufferLocal(buf_id)` > `ModeFiletype(mode, ft)` > `Global(mode)` > Built-in modal grammar.
The `[keymaps]` contexts above fill these scopes.

## Language Servers

Ruvi installs language servers itself, like Mason, from a built-in catalog
pinned to exact versions (checksums are verified before unpacking). Ruvi
installs a server only from an official prebuilt release (SHA-256 checked) or
with `cargo install --locked` of a pinned crate. It never uses npm and never
runs your system package manager (that needs `sudo` and is not pinned).

| Server | Filetypes | Install |
| --- | --- | --- |
| `rust_analyzer` | `rust` | release download |
| `clangd` | `c`, `cpp` | release download (x86_64) |
| `jsonls` | `json` | not installed by Ruvi: install it yourself (see below) |
| `taplo` | `toml` | release download |
| `lua_ls` | `lua` | release download |

- `[servers] ensure_installed` (default `["rust_analyzer"]`) lists servers
  Ruvi keeps installed; exact versions are locked in `packages.lock`
  (`:help packages`).
- `ruvi --install-server rust_analyzer,lua_ls` installs (or reinstalls)
  servers into `~/.local/share/ruvi/servers/<name>/`. Downloading and
  unpacking use `curl` (HTTPS only), `gzip`, `tar` and `unzip`.
- `ruvi --remove-server <name>` uninstalls a server Ruvi installed;
  `ruvi --rollback-server <name>` undoes that or the last update.
- `[plugin.<name>]` tables (`url`, and `version` like `"1.2"`, or a full commit `rev`) install external
  plugins; see `:help packages`. `allow = [...]` grants a plugin capabilities (default none); see
  `:help plugin-api`. `env = [...]` names environment variables passed to it (default none; a
  plugin never inherits the rest of Ruvi's environment, `:help plugin-env`). `allow_unsandboxed = true`
  lets it run where Ruvi has no plugin sandbox, such as macOS and native Windows (default `false`, `:help allow_unsandboxed`). The `[plugin_host]` table sets how plugins run: restarts,
  timeouts, message size and window sizes (`:help plugin_host.max_restarts`).
- A server Ruvi cannot install (no release and no crate, like `jsonls`) is
  not an error: Ruvi shows a warning with the command for your package
  manager (for example `sudo pacman -S vscode-langservers-extracted`), and
  uses the server automatically once it is in `$PATH`.
- `ruvi --list-servers` shows every known server and where it was found:
  installed by Ruvi, found in `$PATH` (system packages, rustup, Mason), or
  missing with the command to install it.

### Open files and servers

With `lsp = true` (default) Ruvi tells installed servers about the files
you open: it sends the text when a file opens, every edit (only the changed
part, or the whole text when the server wants it, or after a reload from
disk), a note when you save, and a note when you close the buffer. The first
open file of a filetype starts its server in the project root, at most one
per root, and only in roots you trust (listed in
`~/.local/share/ruvi/trusted_roots.toml`). When a server could start in a
root you have not trusted yet, Ruvi asks once, in Normal mode, in a choice
dialog in the middle of the screen titled `Trust this folder?`. It names the
server and the root and lists two answers: `Trust` saves the root to
`trusted_roots.toml` and starts the servers for the files already open
there; `Not now` keeps them off until you restart Ruvi. A server can run
code from the folder (build scripts, macros), so only trust projects you
know. Trust covers the rest of the same git repository inside the root.
Another repository in it (a clone, a submodule) is asked about on its own, and
so is every folder inside a root that is not in a git repository. Your home
directory (or one above it) covers only itself.

Every choice dialog in Ruvi reads the same keys, like the code action menu
and `vim.ui.select` in a picker:

| Keys | What they do |
| --- | --- |
| `j` `k`, `<Down>` `<Up>`, `<C-n>` `<C-p>`, `<Tab>` `<S-Tab>` | Move the selection (it wraps around) |
| `<CR>` | Choose the selected answer |
| `1` to `9` | Choose that answer |
| The letter at the right of an answer (`y` Trust, `n` Not now) | Choose it at once |
| `<Esc>`, `q`, `<C-c>` | Cancel (the trust dialog takes it as Not now) |
| Mouse wheel, click (with `mouse = true`) | Move the selection; choose the answer clicked |

Other keys and clicks are ignored while a dialog is open. The dialog uses
the theme keys `float_fg`, `float_bg` and `float_border_fg`, plus
`dialog_selected_bg` (selected answer) and `dialog_key_fg` (shortcut letters
and the `❯` marker).
Servers run on a background thread, so typing never waits for one,
and nothing starts unless a server for the filetype is installed. Set
`lsp = false` to turn all of it off.

You do not need to reopen files after installing, updating, removing or
rolling back a server (in `:Packages`, or by the
startup sync for `ensure_installed`). Ruvi reads the
catalog again, stops a server whose program changed or disappeared, and
attaches the files that are already open to the new one. Roots you have not
trusted still get the question above. Servers that did not change keep
running.

### Work progress

While a server works (indexing, `cargo check`, `clippy`), a small rounded
window in the bottom-right corner, above the statusline, shows what it is
doing, like fidget.nvim in Neovim: the server's name with a spinner, then one
line per job with its message and percentage, and the job's title. When all
of a server's jobs finish, the spinner turns into `✔`, each job says
`Completed`, and the window goes away after `linger_ms`.

- `lsp_progress.enabled` — show the window (default `true`).
- `lsp_progress.linger_ms` — how long finished work stays on screen, in
  milliseconds (default `3000`).

```toml
[lsp_progress]
enabled = true
linger_ms = 3000
```

Colors are theme keys: `progress_title_fg` (server name),
`progress_icon_fg` (spinner and `✔`), `progress_running_fg` (title of a job
still running), `progress_done_fg` (title of a finished job), and
`float_fg`, `float_bg`, `float_border_fg` for the window.

### Hover and go to

Ask the language server about the symbol under the cursor (Normal mode, keys
as in Rue's Neovim):

- `K` opens a rounded float with the documentation (the hover text, wrapped
  at 76 columns, at most 30 lines). It uses the theme keys `float_fg`,
  `float_bg` and `float_border_fg`, and closes when the cursor moves, the
  text changes or you leave Normal mode.
- `<C-k>` in Insert mode opens the same float with the signature of the
  call being typed: the signature, the active parameter (marked `▸`) with its
  documentation, then the signature's documentation. It closes when the
  cursor moves, the text changes or you leave Insert mode, so press it again
  after typing.
- `grd` (also `gd`) goes to the definition, `grD` to the declaration,
  `grt` to the type definition and `gri` to an implementation.
- `grr` lists the references.

One location jumps right there (and `<C-o>` goes back). Several fill the
quickfix list, titled with the request, and open it; `<CR>` jumps to an
entry. When nothing is found the command line says so. The answer is shown
only if the cursor and the text have not changed while the server worked;
a server that takes longer than 5 seconds is given up on.

### Rename and code actions

- `grn` opens the command line with `:LspRename {word}`, the word under the
  cursor, ready to edit; `<CR>` renames the symbol and every use of it, in
  every file the server says (also files that are not open). `:LspRename {name}`
  can be typed directly.
- `gra` (Normal and Visual mode) lists the code actions for the cursor or the
  selection in a rounded float. `j` / `k`, the arrows and `<C-n>` / `<C-p>`
  move, a digit or `<CR>` runs the entry, `<Esc>`, `q` or `<C-c>` closes it.
  The server's diagnostics at the cursor are sent along, so quick fixes show up.
  The float uses the theme keys `float_fg`, `float_bg` and `float_border_fg`.

The edits are applied to all files or to none, and each file is one undo step
(`u` in that file). A file that was not open is loaded without a window; it is
left unsaved, so `:wa` writes it (and `:ls` lists it). Nothing is applied when
a file changed while the server worked, or when the server also wants to
create, rename or delete files: the command line says why. Commands a server
runs itself (`workspace/executeCommand`) are supported, but edits a server
pushes later with `workspace/applyEdit` are not.

### Format

`<leader>f` (Normal and Visual mode) formats the whole buffer with the
language server and applies the edits as one undo step (`u`). A file that is
already formatted says so on the command line; a buffer no server formats says
that too. Only language servers format: there are no separate formatters like
`stylua` or `rustfmt` (rust-analyzer already runs `rustfmt`).

Formatting also runs on save, like conform.nvim in Rue's Neovim: just before
`:w`, `:wq`, `:x` or `ZZ` writes the active buffer, Ruvi waits at most
`timeout_ms` for the server. When the server is slow, fails or does not
format the file, the file is written as it is. `:wa` and `:wqa` write the
other buffers without formatting them.

- `format.on_save` — format before writing (default `true`).
- `format.timeout_ms` — longest wait for the server, in milliseconds
  (default `500`).
- `format.skip_filetypes` — filetypes not formatted on save (default
  `["c", "cpp"]`); `<leader>f` still formats them. The list replaces the default.

```toml
[format]
on_save = true
timeout_ms = 500
skip_filetypes = ["c", "cpp"]
```

### Completion

While you type in Insert mode, Ruvi asks the language server for
completions (like blink.cmp in Rue's Neovim, `super-tab` preset). The menu
opens under the cursor after a word character, `.` or `::`, narrows to what
you have typed (fuzzy, best match first) and closes when the word ends.

- `<Tab>` or `<C-y>` accept the selected entry (the typed word is replaced;
  auto-imports a server adds are applied too). It is one undo step.
- `<C-n>` / `<Down>` and `<C-p>` / `<Up>` move the selection.
- `<C-e>` hides the menu until you type again.
- `<C-space>` opens it by hand, also on an empty word.
- Every other key goes on typing; `<Tab>` is a normal Tab when no menu is open.

The sources are the language servers only: there are no buffer words, file
paths or snippets yet, and snippet entries are inserted as plain text. A
server that does not offer completion shows no menu. The selected row uses
the theme key `dialog_selected_bg`; the rest uses `float_fg`, `float_bg` and
`float_border_fg`.

- `completion.enabled` — turn the menu off with `false` (default `true`).
- `completion.max_items` — rows shown at once (default `10`).
- `completion.min_chars` — characters of a word before the menu opens by
  itself (default `1`).

```toml
[completion]
enabled = true
max_items = 10
min_chars = 1
```

### Diagnostics

Errors and warnings that servers report show up like in Rue's Neovim:

- A sign in the sign column (`E`, `W`, `I`, `H`; the worst one on the line).
  A mark on the same line moves one cell to the right.
- A colored undercurl under the text of errors and warnings (infos and hints
  are not underlined).
- The first line of each message after the end of the line, worst first,
  as `■ message`, four spaces after the text.
- `]d` / `[d` jump to the next / previous diagnostic (wrapping around the file,
  with a count), show its message on the command line, with the source
  when several tools report on the line, and open a rounded float below the
  cursor (above it when there is no room) with the diagnostics under the
  cursor. The float closes when the cursor moves, the text changes or you
  leave Normal mode.
- `<C-w>d` opens the same float with every diagnostic of the cursor line.
  With several, they are numbered and the source is shown when more than one
  tool reported.
- `<leader>q` puts the buffer's diagnostics in the window's location list
  (title `Diagnostics`) and opens it, like `:lopen`; `<CR>` jumps to an entry.
- The statusline (`modern` style) shows the counts after the git branch as
  `Diag E2 W1` (an icon replaces `Diag` when icons are on), for windows at
  least 75 columns wide. Levels with no diagnostics are left out.

They stay on the right text while you edit: a diagnostic moves with its code
when you type above it, shrinks or grows with edits inside it, and goes away
when its text is deleted. New reports wait while you are in Insert mode and
appear when you leave it. Colors are theme keys: `diagnostic_error_fg`,
`diagnostic_warn_fg`, `diagnostic_info_fg`, `diagnostic_hint_fg` (signs,
undercurls and text) and `diagnostic_error_bg`, `diagnostic_warn_bg`,
`diagnostic_info_bg`, `diagnostic_hint_bg` (message background).

```toml
lsp = true
```

A server Ruvi installed is preferred over one in `$PATH`. Add or override
servers in `~/.config/ruvi/servers.toml` with the same format as the
built-in catalog:

```toml
[[server]]
name = "mylang_ls"
languages = ["mylang"]
command = ["mylang-ls", "--stdio"]
version = "1.0.0"

[server.download.x86_64-linux]   # <arch>-<os>: x86_64/aarch64 + linux/macos/windows
url = "https://example.com/mylang-ls-1.0.0-linux.tar.gz"
sha256 = "<64 hex digits>"
archive = "tar.gz"               # gz | tar.gz | zip | binary
bin = "bin/mylang-ls"            # executable inside the package

# or, instead of downloads (built with `cargo install --locked`):
# [server.cargo]
# crate = "mylang-ls"
# version = "1.0.0"
# features = ["lsp"]            # optional

# shown to the user when Ruvi cannot install it (package manager -> package):
# [server.system]
# pacman = "mylang-ls"
# brew = "mylang-ls"

[server.init_options]             # sent as initializationOptions
provideFormatter = true

[server.settings.mylang]          # answers workspace/configuration
lint = { enable = true }
```

The built-in `jsonls` entry sets `provideFormatter = true` so it can format
JSON, and `lua_ls` sets `Lua.workspace.checkThirdParty = false`. A user
entry with the same name replaces the built-in one completely.

Starting servers for open files comes in the next LSP step.
