# Themes & Theme Keys

A theme is a TOML file `~/.config/ruvi/themes/<name>.toml`; choose it with
`theme = "<name>"` (`:help theme`). The built-in `catppuccin-mocha` needs no
file. Saved themes hot-reload. Every color in Ruvi comes from the active theme.

Colors are `"#RRGGBB"` strings. `inherits = "<parent>"` starts from another
theme (cycles are reported); keys you leave out keep the parent's value.

```toml
inherits = "catppuccin-mocha"
transparent_background = false
bg = "#101018"

[syntax]
comment = "#6c7086"
keyword = "#cba6f7"

[file_icons]
rust = "#fab387"
```

## Top-level keys

- `inherits` — Optional parent theme name to inherit from
- `transparent_background` — Optional override for transparent terminal background (`Color::Reset`)
- `fg` — Normal text foreground color
- `bg` — Normal buffer background color
- `cursorline_bg` — Cursorline background color
- `gutter_fg` — Inactive gutter line-number foreground color
- `gutter_active_fg` — Active gutter line-number foreground color
- `sign_fg` — Signcolumn glyph foreground color
- `statusline_fg` — Statusline foreground color
- `statusline_bg` — Statusline background color
- `statusline_mode_fg` — Statusline mode badge foreground color
- `statusline_mode_bg` — Statusline mode badge background color
- `cmdline_fg` — Command-line foreground color
- `cmdline_bg` — Command-line background color
- `float_border_fg` — Floating window border color
- `float_title_fg` — Floating window title color
- `float_fg` — Floating window interior foreground color
- `float_bg` — Floating window interior background color
- `whitespace_fg` — Visible `listchars` whitespace glyph color
- `tilde_fg` — Post-EOF `~` filler glyph color
- `foldcolumn_fg` — Fold marker color in the fold column
- `folded_fg` — Closed fold line foreground color
- `folded_bg` — Closed fold line background color
- `which_key_group_fg` — Key hint popup group color
- `which_key_desc_fg` — Key hint popup description color
- `which_key_separator_fg` — Key hint popup separator and value color
- `progress_title_fg` — Language server name in the work progress window
- `progress_icon_fg` — Spinner and `✔` in the work progress window
- `progress_running_fg` — Title of a job still running in the work progress window
- `progress_done_fg` — Title of a finished job in the work progress window
- `dialog_key_fg` — Shortcut letters and the `❯` marker in a choice dialog (like the trust question)
- `more_msg_fg` — The "Press ENTER" and "-- More --" prompts under a long message
- `dialog_selected_bg` — Background of the selected answer in a choice dialog
- `mark_sign_fg` — Mark letters in the sign column
- `diagnostic_error_fg` — Error sign, undercurl and virtual text color (`DiagnosticError`).
- `diagnostic_warn_fg` — Warning sign, undercurl and virtual text color (`DiagnosticWarn`).
- `diagnostic_info_fg` — Info sign and virtual text color (`DiagnosticInfo`).
- `diagnostic_hint_fg` — Hint sign and virtual text color (`DiagnosticHint`).
- `diagnostic_error_bg` — Error virtual text background (`DiagnosticVirtualTextError`).
- `diagnostic_warn_bg` — Warning virtual text background.
- `diagnostic_info_bg` — Info virtual text background.
- `diagnostic_hint_bg` — Hint virtual text background.
- `tabline_fill_bg` — Tabline background between the tabs and after the last tab
- `tabline_count_fg` — Tabline window-count color
- `tabline_indicator_fg` — Color of the `▎` mark before the current tab's label
- `tabline_inactive_indicator_fg` — Color of the `▎` mark before every other tab's label
- `tabline_hover_bg` — Background of a tab under the mouse (not the current tab)
- `tabline_close_fg` — Color of a tab's close icon (`tab_close_button` in `config.toml`)
- `statusline_insert_bg` — Statusline mode color in Insert mode
- `statusline_visual_bg` — Statusline mode color in Visual modes
- `statusline_replace_bg` — Statusline mode color in Replace mode
- `statusline_command_bg` — Statusline mode color in Command mode
- `statusline_other_bg` — Statusline mode color in other modes (Select, Terminal, ...)
- `statusline_devinfo_fg` — Statusline git/diagnostics and file info text color
- `statusline_devinfo_bg` — Statusline git/diagnostics and file info background color
- `undercurl_warn` — Warning undercurl color
- `undercurl_error` — Error undercurl color
- `undercurl_info` — Info undercurl color
- `undercurl_hint` — Hint undercurl color
- `visual_bg` — Active Visual selection highlight background color
- `divider_fg` — Split pane divider (`│` / `─`) foreground color
- `tabline_fg` — Inactive tabline text foreground color
- `tabline_bg` — Inactive tabline background color
- `tabline_active_fg` — Active tabline tab foreground color
- `tabline_active_bg` — Active tabline tab background color
- `statusline_inactive_fg` — Inactive split pane statusline foreground color
- `statusline_inactive_bg` — Inactive split pane statusline background color
- `diff_add_bg` — Added diff line background color
- `diff_delete_bg` — Deleted diff line background color
- `diff_change_bg` — Modified diff line background color
- `diff_text_bg` — Inline changed byte span background color inside modified diff lines
- `diff_filler_bg` — Background of the empty rows that keep the two sides of a diff aligned
- `search_fg` — Search match foreground color (`Search`)
- `search_bg` — Search match background color (`Search`)
- `cursearch_fg` — Current focused search match foreground color (`CurSearch`)
- `cursearch_bg` — Current focused search match background color (`CurSearch`)
- `yank_fg` — Just-yanked text foreground (`IncSearch`)
- `yank_bg` — Just-yanked text background (`IncSearch`)
- `packages_ok_fg`, `packages_outdated_fg`, `packages_failed_fg`, `packages_busy_fg` — `:Packages` colors: installed and current, update available, failed and error messages, the running job (`:help packages`)
- `map_node_bg`, `map_selected_bg`, `map_selected_fg`, `map_group_fg`, `map_link_fg` — the map tab (`:help map-tab`): a box's background, the selected box's background, its line and title (and the tab's title), the line and node count of a group box, and the links between boxes. A theme that leaves one out but sets the general color it stands for gets that color: `cursorline_bg`, `visual_bg`, `float_border_fg`, `diagnostic_hint_fg` and `whitespace_fg`, in that order
- `plugin_accent_fg`, `plugin_key_fg`, `plugin_muted_fg`, `plugin_ok_fg`, `plugin_warn_fg`, `plugin_error_fg`, `plugin_info_fg`, `plugin_brand_fg`, `plugin_brand_dark_fg` — colors of plugin UI (windows, home, map, review, decision 0033), one per style (`accent`, `key`, `muted`, `ok`, `warn`, `error`, `info`, `brand`, `brand-dark`); the `normal` and `title` styles use `float_fg` and `float_title_fg`, and a span's `bg` uses the same keys. A theme sets the seven style keys all together or none of them. With none, ruvi takes them from the theme's own colors, so plugins stay readable in themes that don't know them: `accent` = syntax `keyword`, `key` = `number`, `muted` = `sign_fg`, `ok` = `string`, `warn` = `diagnostic_warn_fg`, `error` = `diagnostic_error_fg`, `info` = `function`. The brand keys default to ruvi's rust orange (`#E2622A`) and its darker shade (`#A8431A`) in every theme that doesn't set them, since they draw the logo; they are optional and need no style key (`:help plugin-api`). A theme that sets only some style keys gets a warning naming the missing ones, and ruvi takes all seven from the theme's own colors
- `transcript_panel_bg`, `transcript_selected_bg` — the harness chat (`:help harness-chat`): the background of a panel (your message, a review, a question) and of the selected block. Set both or neither. With neither, ruvi moves `float_bg` toward `fg`, 5% for a panel and 12% for the selected block. Only one gets a warning and ruvi mixes both
- `indent_guide_fg` — Indent guide color (`IblIndent`)
- `indent_scope_fg` — Scope guide and underline color (`IblScope`)
- `todo_fix_fg`, `todo_todo_fg`, `todo_hack_fg`, `todo_warn_fg`, `todo_perf_fg`, `todo_test_fg`, `todo_note_fg`, `todo_keyword_fg` — todo comment badge colors (`:help todo_comments`)

## Per-plugin colors

A `[plugin.<name>]` table colors one plugin alone, with the style names above
(`accent_fg`, `key_fg`, `muted_fg`, `ok_fg`, `warn_fg`, `error_fg`, `info_fg`)
and the optional logo colors (`brand_fg`, `brand_dark_fg`). A table gives all
seven style colors, and then it wins over the shared `plugin_*_fg` keys for that
plugin. A table that gives only some is ignored with a warning naming the
theme, the plugin and the missing keys, and that plugin's colors come from the
theme. A child theme adds to its parent's table.

```toml
[plugin.ruvi-harness]
accent_fg = "#8839EF"
key_fg = "#FE640B"
muted_fg = "#8C8FA1"
ok_fg = "#40A02B"
warn_fg = "#DF8E1D"
error_fg = "#D20F39"
info_fg = "#1E66F5"
```

## `[syntax]` groups (`syntax`)

Tree-sitter highlight groups: `comment`, `keyword`, `operator`, `punctuation`,
`punctuation_special`, `string`, `escape`, `string_special`, `number`,
`constant`, `constant_builtin`, `function`, `function_builtin`, `macro`,
`type`, `type_builtin`, `constructor`, `variable`, `variable_builtin`,
`parameter`, `property`, `attribute`, `label`, `module`, `tag`, `tag_error`,
`heading`, `strong`, `emphasis`, `link`, `raw`, `diff_plus`, `diff_minus`.
A color override keeps the group's modifiers (comments stay italic); `"none"` keeps the normal text color.

## `[file_icons]` kinds (`file_icons`)

File tree icon colors: `default`, `rust`, `config`, `markdown`, `json`, `lock`,
`shell`, `python`, `lua`, `javascript`, `typescript`, `html`, `css`, `c`, `go`,
`nix`, `git`, `image`, `text`, `license`.
