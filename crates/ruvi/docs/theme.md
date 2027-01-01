# Themes & Theme Keys

A theme is `~/.config/ruvi/themes/<name>.toml`, chosen with `theme = "<name>"` in `config.toml`, with `:colorscheme`, or interactively with the theme picker (`<leader>st` or `<leader>ss` -> **Themes**). Themes reload when saved. These are built in:

- `ruvi-dark` — The default: flat blocks of strong color on `#151515`.
- `ruvi-light` — The same on white.
- `catppuccin-mocha` — Catppuccin's dark palette.
- `high-contrast` — White and strong colors on black.

`ruvi-dark` and `ruvi-light` paint their own background. The other two leave the terminal's, unless `transparent_background = false`.

## Switching themes interactively

- **Theme picker (`<leader>st`, or `<leader>ss` -> `Themes`):** lists all built-in themes and custom `*.toml` files in `~/.config/ruvi/themes/`. Moving the selection previews each theme live. Press `Enter` to apply for the current session, `Ctrl-s` to apply and save `theme = "<name>"` to `config.toml`, or `Esc` / `Ctrl-c` to cancel and restore the previous theme.
- **`:colorscheme` / `:colo`:**
  - `:colorscheme` — prints the active theme name on the status line.
  - `:colorscheme <name>` — switches to `<name>` for the current session (with Tab completion for built-in and custom themes).
  - `:colorscheme --save <name>` — switches to `<name>` and writes `theme = "<name>"` to `config.toml` while preserving existing comments and keys.

When the `NO_COLOR` environment variable is set and non-empty (`NO_COLOR=1`), Ruvi omits foreground, background, and underline-color escape sequences and keeps text modifiers such as bold, underline, undercurl, and reverse video so the terminal's own colors control readability. Selected text and the current search match are then drawn in reverse video, and the other matches are underlined.

Colors are `"#RRGGBB"`. `inherits = "<parent>"` starts from another theme, and keys you leave out keep the parent's color. Without `inherits`, a theme starts from `catppuccin-mocha`.

```toml
inherits = "catppuccin-mocha"
transparent_background = false
bg = "#101018"

[syntax]
comment = "#6c7086"

[file_icons]
rust = "#fab387"
```

## Top-level keys

- `inherits` — Parent theme
- `transparent_background` — Use the terminal's background. Left out, it is what `config.toml` says, or else the parent theme
- `fg` — Text
- `bg` — Background
- `cursorline_bg` — Cursor line background
- `gutter_fg` — Line numbers
- `gutter_active_fg` — Line number of the cursor line
- `sign_fg` — Signs
- `statusline_fg` — Statusline text
- `statusline_bg` — Statusline background
- `statusline_mode_fg` — Mode text
- `statusline_mode_bg` — Mode background in Normal mode
- `cmdline_fg` — Command line text
- `cmdline_bg` — Command line background
- `float_border_fg` — Float border
- `float_title_fg` — Float title
- `float_fg` — Float text
- `float_bg` — Float background, and that of text fields. Without `dialog_bg`, boxes mix a little of `fg` into it
- `whitespace_fg` — Visible whitespace (`listchars`)
- `tilde_fg` — `~` after the end of the file
- `foldcolumn_fg` — Fold markers
- `folded_fg` — Closed fold text
- `folded_bg` — Closed fold background
- `which_key_group_fg` — Key hint groups
- `which_key_desc_fg` — Key hint descriptions
- `which_key_separator_fg` — Key hint separators and values
- `progress_title_fg` — Server name in the progress window
- `progress_icon_fg` — Spinner and `✔` in the progress window
- `progress_running_fg` — Running job in the progress window
- `progress_done_fg` — Finished job in the progress window
- `dialog_key_fg` — Shortcut letters and keys in a dialog or menu
- `dialog_bg` — Background of every box: dialogs, menus, lists and cards. Left out, it is `float_bg` moved 12% toward `fg`
- `dialog_match_fg` — Letters that a search found in a list. Left out, `statusline_mode_bg`, and `float_border_fg` in the file tree
- `more_msg_fg` — Which lines of a long question or window are shown
- `dialog_selected_bg` — Selected row of a list, menu or dialog
- `dialog_selected_fg` — Text of that row. With it the row is a full block of color, set apart by a stripe and a gap at its left: all its text is bold and in this color, and only the letters a search found keep their hue, made dark or light enough to read. Pick one with a contrast of 4.5:1 or more. Left out, as in the built-in themes, every text keeps its own color and the row has a thin bar
- `mark_sign_fg` — Marks in the sign column
- `git_add_fg`, `git_change_fg`, `git_delete_fg` — Git signs (`:help git-signs`)
- `debug_breakpoint_fg`, `debug_condition_fg`, `debug_log_fg` — Breakpoints: plain, with a condition, that print (`:help debug`)
- `debug_stopped_fg`, `debug_stopped_bg`, `debug_value_fg`, `debug_changed_fg`, `debug_faint_fg` — The line where a debugged program stopped, the values of its variables, those that changed since the last stop, and secondary debugger text
- `diagnostic_error_fg` — Error sign, underline and message, and codes of invisible characters (`:help invisible`)
- `diagnostic_warn_fg` — Warning sign, underline and message
- `diagnostic_info_fg` — Info sign and message
- `diagnostic_hint_fg` — Hint sign and message
- `diagnostic_blocks` — `true` draws the messages of diagnostics on filled blocks, `false` as plain text. `diagnostic_style` in `config.toml` wins over it. The built-in themes use plain text
- `diagnostic_error_block_bg`, `diagnostic_warn_block_bg`, `diagnostic_info_block_bg`, `diagnostic_hint_block_bg` — Fill of a message drawn as a block. Left out, each is the `diagnostic_*_fg` of its kind. Ruvi picks the text: whichever of `fg`, `bg` and `statusline_mode_fg` reads best, moved toward black or white if none reaches a contrast of 4.5:1
- `diagnostic_error_bg` — Background of codes of invisible characters
- `diagnostic_warn_bg` — Not used; kept so that older themes still load
- `diagnostic_info_bg` — Not used; kept so that older themes still load
- `diagnostic_hint_bg` — Not used; kept so that older themes still load
- `inlay_hint_fg`, `inlay_hint_bg` — Types and parameter names inside lines (`:help lsp`)
- `tabline_fill_bg` — Tabline between and after the tabs
- `tabline_hidden_fg` — Counts of the tabs that don't fit (`‹3`, `5›`)
- `tabline_hover_bg` — Background of the tab under the mouse, unless it's the current one
- `tabline_hover_fg` — Its text. Left out, it is `tabline_active_fg`
- `tabline_close_fg` — Close icon of a tab. Where it doesn't read on the tab (under 4.5:1), the icon has the color of the name
- `tabline_preview_fg` — The word `preview` on the current tab (`:help preview-tab`). Unset, it is `tabline_active_fg` faded toward `tabline_active_bg`, still readable
- `statusline_insert_bg` — Mode background in Insert mode
- `statusline_visual_bg` — Mode background in Visual modes
- `statusline_replace_bg` — Mode background in Replace mode
- `statusline_command_bg` — Mode background in Command mode
- `statusline_other_bg` — Mode background in other modes
- `statusline_devinfo_fg` — Git branch, search count and file info text
- `statusline_devinfo_bg` — Git branch, search count and file info background
- `undercurl_warn`, `undercurl_error`, `undercurl_info`, `undercurl_hint` — File tree badges, which nothing shows yet. Underlines in the text use `diagnostic_error_fg` and `diagnostic_warn_fg`
- `visual_bg` — Selection background
- `word_bg` — Uses of what the cursor rests on (`:help lsp`). Left out of a theme that sets `visual_bg`, it takes that color
- `divider_fg` — Line between windows
- `tabline_fg` — Other tabs, text
- `tabline_bg` — Other tabs, background
- `tabline_active_fg` — Current tab, text
- `tabline_active_bg` — Current tab, background
- `statusline_inactive_fg` — Statusline of other windows, text
- `statusline_inactive_bg` — Statusline of other windows, background
- `diff_add_bg` — Added lines. The gutter also marks each changed line, so color is not needed: `+` added, `-` deleted, `~` changed, with the changed words underlined
- `diff_delete_bg` — Deleted lines
- `diff_filler_bg` — Empty rows that keep the two sides of a diff aligned
- `diff_change_bg` — Changed lines
- `diff_text_bg` — Changed text inside a line
- `search_fg` — Search match text. `"syntax"` keeps the hue of the code: each letter gets darker or lighter until it reads 7:1 on `search_bg`, and bold. Text in the color of `fg` becomes `fg`, `bg` or `statusline_mode_fg`, whichever reads best
- `search_bg` — Search match background
- `cursearch_fg` — Text of the match under the cursor. `"syntax"` works as in `search_fg`
- `cursearch_bg` — Background of the match under the cursor
- `cursor_bg` — The cursor. Unset or `"none"`, it keeps the terminal's color, which also comes back when Ruvi exits or is suspended. A letter that wouldn't read under a block cursor gets another background
- `yank_fg` — Yanked text
- `yank_bg` — Yanked text background
- `packages_ok_fg`, `packages_outdated_fg`, `packages_failed_fg`, `packages_busy_fg` — `:packages`: installed, update available, failed, running
- `map_node_bg`, `map_selected_bg`, `map_selected_fg`, `map_group_fg`, `map_link_fg` — Map tab: box, selected box, its line and title, groups, links. Left out of a theme, each takes a general color the theme sets: `cursorline_bg`, `visual_bg`, `float_border_fg`, `diagnostic_hint_fg` and `whitespace_fg`, in that order
- `map_blocks` — `true` draws the cards of maps, boards and reviews as flat blocks: color is only in the bar at their left, in the tab over a column, in the kind of a change of a review that has no answer yet, and in the whole card when it waits for you. `map_selected_fg` is then the text of the selected card, except that kind. The built-in themes keep `false`
- `map_waiting_bg` — With `map_blocks`, a card that waits for you and its bar, how many do, and a change of a review that can run and has no answer yet. Its text is the theme color that reads best on it. Unset, it is `plugin_warn_fg`
- `map_accepted_bg`, `map_rejected_bg` — With `map_blocks`, `accepted` and `rejected` on a change of a review. Their text is the theme color that reads best on them. Unset, they are `plugin_ok_fg` and `plugin_error_fg`
- `plugin_accent_fg`, `plugin_key_fg`, `plugin_muted_fg`, `plugin_ok_fg`, `plugin_warn_fg`, `plugin_error_fg`, `plugin_info_fg`, `plugin_brand_fg`, `plugin_brand_dark_fg` — Plugin styles, in windows, home, map and review: `accent`, `key`, `muted`, `ok`, `warn`, `error`, `info`, `brand`, `brand-dark`. `normal` and `title` use `float_fg` and `float_title_fg`. See "Plugin colors" below
- `transcript_panel_bg`, `transcript_selected_bg` — Chat (`:help harness-chat`): panels, and the selected block. Set both or neither. With neither, they are `float_bg` moved 5% and 12% toward `fg`; with only one, Ruvi warns and ignores it
- `transcript_selected_fg` — Text of the selected block of a chat. With it the block has one text color, and a stripe and a gap at its left, as a row with `dialog_selected_fg`. Set it together with `transcript_selected_bg`, with a contrast of 4.5:1 or more. Left out, every text keeps its own color
- `indent_guide_fg` — Indent guides
- `indent_scope_fg` — Guide and underline of the current scope
- `todo_fix_fg`, `todo_todo_fg`, `todo_hack_fg`, `todo_warn_fg`, `todo_perf_fg`, `todo_test_fg`, `todo_note_fg`, `todo_keyword_fg` — Todo badges (`:help todo_comments`)

## Plugin colors

- **Set all seven styles or none:** `accent`, `key`, `muted`, `ok`, `warn`, `error` and `info`. With only some, Ruvi warns which ones are missing and ignores them all.
- **With none,** they come from the theme's own colors: `accent` = `keyword`, `key` = `number`, `muted` = `sign_fg`, `ok` = `string`, `warn` = `diagnostic_warn_fg`, `error` = `diagnostic_error_fg`, `info` = `function`.
- **The brand colors are optional.** They draw the logo, and default to ruvi's orange (`#E2622A`, `#A8431A`).

A `[plugin.<name>]` table styles one plugin alone. It follows the same rules, wins over the `plugin_*` keys, and adds to the parent theme's table:

```toml
[plugin.ruvi-harness]
accent_fg = "#8839EF"
key_fg = "#FE640B"
muted_fg = "#8C8FA1"
ok_fg = "#40A02B"
warn_fg = "#DF8E1D"
error_fg = "#D20F39"
info_fg = "#1E66F5"
# Optional, for the logo: brand_fg and brand_dark_fg
```

## `[syntax]` groups (`syntax`)

`comment`, `keyword`, `operator`, `punctuation`,
`punctuation_special`, `string`, `escape`, `string_special`, `number`,
`constant`, `constant_builtin`, `function`, `function_builtin`, `macro`,
`type`, `type_builtin`, `constructor`, `enum_variant`, `variable`,
`variable_builtin`, `parameter`, `property`, `attribute`, `attribute_derive`,
`label`, `module`, `tag`, `tag_error`, `heading`, `strong`, `emphasis`,
`link`, `raw`, `diff_plus`, `diff_minus`.

Two groups follow another one when a theme leaves them out, and only Rust uses them for now: `enum_variant` (`None`, `Kind::Small`) follows `constructor`, and `attribute_derive` (the word `derive`) follows `attribute`.

A group keeps its style, such as italic comments. `"none"` uses the normal text color.

## `[file_icons]` kinds (`file_icons`)

`default`, `rust`, `config`, `markdown`, `json`, `lock`,
`shell`, `python`, `lua`, `javascript`, `typescript`, `html`, `css`, `c`, `go`,
`nix`, `git`, `image`, `text`, `license`, `folder`.

`folder` colors the folder icons of the file tree. A theme that leaves it out gives them `statusline_mode_bg`.
