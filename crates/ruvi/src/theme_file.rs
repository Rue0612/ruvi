//! The TOML shape of a theme file (`~/.config/ruvi/themes/<name>.toml`).

use ruvi_tui::ui::UiTheme;
use serde::{Deserialize, Serialize};

use super::{ThemeError, apply_color};

/// Deserialized TOML representation of `~/.config/ruvi/themes/<name>.toml`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ThemeFile {
    /// Optional parent theme name to inherit from.
    pub inherits: Option<String>,
    /// Optional override for transparent terminal background (`Color::Reset`).
    pub transparent_background: Option<bool>,
    /// Normal text foreground color.
    pub fg: Option<String>,
    /// Normal buffer background color.
    pub bg: Option<String>,
    /// Cursorline background color.
    pub cursorline_bg: Option<String>,
    /// Inactive gutter line-number foreground color.
    pub gutter_fg: Option<String>,
    /// Active gutter line-number foreground color.
    pub gutter_active_fg: Option<String>,
    /// Signcolumn glyph foreground color.
    pub sign_fg: Option<String>,
    /// Statusline foreground color.
    pub statusline_fg: Option<String>,
    /// Statusline background color.
    pub statusline_bg: Option<String>,
    /// Statusline mode badge foreground color.
    pub statusline_mode_fg: Option<String>,
    /// Statusline mode badge background color.
    pub statusline_mode_bg: Option<String>,
    /// Command-line foreground color.
    pub cmdline_fg: Option<String>,
    /// Command-line background color.
    pub cmdline_bg: Option<String>,
    /// Floating window border color.
    pub float_border_fg: Option<String>,
    /// Floating window title color.
    pub float_title_fg: Option<String>,
    /// Floating window interior foreground color.
    pub float_fg: Option<String>,
    /// Floating window interior background color.
    pub float_bg: Option<String>,
    /// Visible `listchars` whitespace glyph color.
    pub whitespace_fg: Option<String>,
    /// Post-EOF `~` filler glyph color.
    pub tilde_fg: Option<String>,
    /// Fold marker color in the fold column.
    pub foldcolumn_fg: Option<String>,
    /// Closed fold line foreground color.
    pub folded_fg: Option<String>,
    /// Closed fold line background color.
    pub folded_bg: Option<String>,
    /// Key hint popup group color.
    pub which_key_group_fg: Option<String>,
    /// Key hint popup description color.
    pub which_key_desc_fg: Option<String>,
    /// Key hint popup separator and value color.
    pub which_key_separator_fg: Option<String>,
    /// Progress window server name color.
    pub progress_title_fg: Option<String>,
    /// Progress window spinner and done mark color.
    pub progress_icon_fg: Option<String>,
    /// Progress window running work title color.
    pub progress_running_fg: Option<String>,
    /// Progress window finished work title color.
    pub progress_done_fg: Option<String>,
    /// Choice dialog shortcut letters and selection marker.
    pub dialog_key_fg: Option<String>,
    /// Choice dialog background of the selected answer.
    pub dialog_selected_bg: Option<String>,
    /// Text of the selected row of a list, which then is a full block.
    pub dialog_selected_fg: Option<String>,
    /// Hit-enter and more prompts under a long message.
    pub more_msg_fg: Option<String>,
    /// Mark letters in the sign column.
    pub mark_sign_fg: Option<String>,
    /// Error sign, undercurl and virtual text color (`DiagnosticError`).
    pub diagnostic_error_fg: Option<String>,
    /// Warning sign, undercurl and virtual text color (`DiagnosticWarn`).
    pub diagnostic_warn_fg: Option<String>,
    /// Info sign and virtual text color (`DiagnosticInfo`).
    pub diagnostic_info_fg: Option<String>,
    /// Hint sign and virtual text color (`DiagnosticHint`).
    pub diagnostic_hint_fg: Option<String>,
    /// Draw the messages of diagnostics as blocks.
    pub diagnostic_blocks: Option<bool>,
    /// Fill of an error's message drawn as a block.
    pub diagnostic_error_block_bg: Option<String>,
    /// Fill of a warning's message drawn as a block.
    pub diagnostic_warn_block_bg: Option<String>,
    /// Fill of an info's message drawn as a block.
    pub diagnostic_info_block_bg: Option<String>,
    /// Fill of a hint's message drawn as a block.
    pub diagnostic_hint_block_bg: Option<String>,
    /// Error virtual text background (`DiagnosticVirtualTextError`).
    pub diagnostic_error_bg: Option<String>,
    /// Warning virtual text background.
    pub diagnostic_warn_bg: Option<String>,
    /// Info virtual text background.
    pub diagnostic_info_bg: Option<String>,
    /// Hint virtual text background.
    pub diagnostic_hint_bg: Option<String>,
    pub inlay_hint_fg: Option<String>,
    pub inlay_hint_bg: Option<String>,
    /// Tabline background after the last tab.
    pub tabline_fill_bg: Option<String>,
    /// Color of the counts of tabs that don't fit.
    pub tabline_hidden_fg: Option<String>,
    /// Background of a tab under the mouse.
    pub tabline_hover_bg: Option<String>,
    /// Text of a tab under the mouse.
    pub tabline_hover_fg: Option<String>,
    /// The word `preview` on the current tab.
    pub tabline_preview_fg: Option<String>,
    /// Color of a tab's close icon.
    pub tabline_close_fg: Option<String>,
    /// Statusline mode color in Insert mode.
    pub statusline_insert_bg: Option<String>,
    /// Statusline mode color in Visual modes.
    pub statusline_visual_bg: Option<String>,
    /// Statusline mode color in Replace mode.
    pub statusline_replace_bg: Option<String>,
    /// Statusline mode color in Command mode.
    pub statusline_command_bg: Option<String>,
    /// Statusline mode color in other modes (Select, Terminal, ...).
    pub statusline_other_bg: Option<String>,
    /// Statusline git/diagnostics and file info text color.
    pub statusline_devinfo_fg: Option<String>,
    /// Statusline git/diagnostics and file info background color.
    pub statusline_devinfo_bg: Option<String>,
    /// Warning undercurl color.
    pub undercurl_warn: Option<String>,
    /// Error undercurl color.
    pub undercurl_error: Option<String>,
    /// Info undercurl color.
    pub undercurl_info: Option<String>,
    /// Hint undercurl color.
    pub undercurl_hint: Option<String>,
    /// Active Visual selection highlight background color.
    pub visual_bg: Option<String>,
    /// Background of the other uses of what is under the cursor (`LspReferenceText`).
    pub word_bg: Option<String>,
    /// Split pane divider (`│` / `─`) foreground color.
    pub divider_fg: Option<String>,
    /// Inactive tabline text foreground color.
    pub tabline_fg: Option<String>,
    /// Inactive tabline background color.
    pub tabline_bg: Option<String>,
    /// Active tabline tab foreground color.
    pub tabline_active_fg: Option<String>,
    /// Active tabline tab background color.
    pub tabline_active_bg: Option<String>,
    /// Inactive split pane statusline foreground color.
    pub statusline_inactive_fg: Option<String>,
    /// Inactive split pane statusline background color.
    pub statusline_inactive_bg: Option<String>,
    /// Added diff line background color.
    pub diff_add_bg: Option<String>,
    /// Deleted/filler diff line background color.
    pub diff_delete_bg: Option<String>,
    /// Modified diff line background color.
    pub diff_change_bg: Option<String>,
    /// Inline changed byte span background color inside modified diff lines.
    pub diff_text_bg: Option<String>,
    /// Background of the empty rows that keep the two sides of a diff aligned.
    pub diff_filler_bg: Option<String>,
    /// Added lines in the sign column, and new files in the file tree.
    pub git_add_fg: Option<String>,
    /// Changed lines in the sign column.
    pub git_change_fg: Option<String>,
    /// Deleted lines in the sign column.
    pub git_delete_fg: Option<String>,
    /// A breakpoint that stops every time.
    pub debug_breakpoint_fg: Option<String>,
    /// A breakpoint with a condition.
    pub debug_condition_fg: Option<String>,
    /// A breakpoint that prints a message.
    pub debug_log_fg: Option<String>,
    /// The line where the debugged program stopped.
    pub debug_stopped_fg: Option<String>,
    /// Background of that line.
    pub debug_stopped_bg: Option<String>,
    /// Value of a variable in the debugger's panel.
    pub debug_value_fg: Option<String>,
    /// Value of a variable that changed since the last stop.
    pub debug_changed_fg: Option<String>,
    /// Search match text, or `"syntax"` to keep the hue of its code.
    pub search_fg: Option<String>,
    /// Search match background color (`Search`).
    pub search_bg: Option<String>,
    /// Current match text, or `"syntax"` to keep the hue of its code.
    pub cursearch_fg: Option<String>,
    /// Current focused search match background color (`CurSearch`).
    pub cursearch_bg: Option<String>,
    /// The terminal's cursor, or `"none"` for the terminal's own color.
    pub cursor_bg: Option<String>,
    /// Just-yanked text foreground (`IncSearch`).
    pub yank_fg: Option<String>,
    /// Just-yanked text background (`IncSearch`).
    pub yank_bg: Option<String>,
    /// `:packages`: an installed, current package.
    pub packages_ok_fg: Option<String>,
    /// `:packages`: a package with an update available.
    pub packages_outdated_fg: Option<String>,
    /// `:packages`: a failed job and error messages.
    pub packages_failed_fg: Option<String>,
    /// `:packages`: the running job.
    pub packages_busy_fg: Option<String>,
    /// Plugin views: highlighted text in plugin views.
    pub plugin_accent_fg: Option<String>,
    /// Plugin views: key names in a plugin view's legend.
    pub plugin_key_fg: Option<String>,
    /// Plugin views: secondary text in plugin views.
    pub plugin_muted_fg: Option<String>,
    /// Plugin views: plugin view text: something went well.
    pub plugin_ok_fg: Option<String>,
    /// Plugin views: plugin view text: needs attention.
    pub plugin_warn_fg: Option<String>,
    /// Plugin views: plugin view text: failed.
    pub plugin_error_fg: Option<String>,
    /// Plugin views: plugin view text: neutral information.
    pub plugin_info_fg: Option<String>,
    /// Plugin views: the brand color (`brand` style).
    pub plugin_brand_fg: Option<String>,
    /// Plugin views: the darker brand color (`brand-dark` style).
    pub plugin_brand_dark_fg: Option<String>,
    /// The harness chat's panel background (decision 0032).
    pub transcript_panel_bg: Option<String>,
    /// The harness chat's selected block background.
    pub transcript_selected_bg: Option<String>,
    /// Map tab: the background of a box.
    pub map_node_bg: Option<String>,
    /// Map tab: the background of the selected box.
    pub map_selected_bg: Option<String>,
    /// Map tab: the selected box's line and title, and the tab's title.
    pub map_selected_fg: Option<String>,
    /// Map tab: the line of a group box and its node count.
    pub map_group_fg: Option<String>,
    /// Map tab: the links between boxes.
    pub map_link_fg: Option<String>,
    /// Maps of cards: cards are flat blocks (decision 0129).
    pub map_blocks: Option<bool>,
    /// Maps of cards: the fill of one that waits for the user, in blocks.
    pub map_waiting_bg: Option<String>,
    /// Map of a review, in blocks: the fill of `accepted`.
    pub map_accepted_bg: Option<String>,
    /// Map of a review, in blocks: the fill of `rejected`.
    pub map_rejected_bg: Option<String>,
    /// Indent guide color (`IblIndent`).
    pub indent_guide_fg: Option<String>,
    /// Scope guide and underline color (`IblScope`).
    pub indent_scope_fg: Option<String>,
    /// Todo comment color: `FIX`, `FIXME`, `BUG`, `FIXIT`, `ISSUE` (`TodoFgFIX`).
    pub todo_fix_fg: Option<String>,
    /// Todo comment color: `TODO` (`TodoFgTODO`).
    pub todo_todo_fg: Option<String>,
    /// Todo comment color: `HACK` (`TodoFgHACK`).
    pub todo_hack_fg: Option<String>,
    /// Todo comment color: `WARN`, `WARNING`, `XXX` (`TodoFgWARN`).
    pub todo_warn_fg: Option<String>,
    /// Todo comment color: `PERF`, `OPTIM`, `PERFORMANCE`, `OPTIMIZE` (`TodoFgPERF`).
    pub todo_perf_fg: Option<String>,
    /// Todo comment color: `NOTE`, `INFO` (`TodoFgNOTE`).
    pub todo_note_fg: Option<String>,
    /// Todo comment color: `TEST`, `TESTING`, `PASSED`, `FAILED` (`TodoFgTEST`).
    pub todo_test_fg: Option<String>,
    /// Text color of the todo keyword badge, drawn on the keyword color (`TodoBg*`).
    pub todo_keyword_fg: Option<String>,
    /// Syntax colors by highlight group (`[syntax]` table, e.g. `keyword = "#CBA6F7"`;
    /// `"none"` keeps the normal text color).
    pub syntax: Option<std::collections::BTreeMap<String, String>>,
    /// File explorer icon colors by file kind (`[file_icons]` table, e.g. `rust = "#FAB387"`).
    pub file_icons: Option<std::collections::BTreeMap<String, String>>,
    /// One plugin's own colors (`[plugin.<name>]`), over the shared roles.
    pub plugin: Option<super::theme_plugin::PluginTables>,
}

impl ThemeFile {
    /// The plugin colors (`plugin_*_fg`, `[plugin.<name>]`, decision 0033),
    /// `word_bg`, the selected row's text and the colors of the map tab.
    pub(super) fn apply_plugin_colors(&self, theme: &mut UiTheme) -> Result<(), ThemeError> {
        super::theme_plugin::apply_plugin_colors(theme, self)?;
        self.apply_word_color(theme)?;
        self.apply_selected_text(theme)?;
        self.apply_map_colors(theme)
    }

    /// Applies `word_bg`. A file that leaves it out and sets `visual_bg` gets
    /// that one, as with the map's colors.
    fn apply_word_color(&self, theme: &mut UiTheme) -> Result<(), ThemeError> {
        if self.visual_bg.is_some() {
            theme.word_bg = theme.visual_bg;
        }
        apply_color(&mut theme.word_bg, self.word_bg.as_deref(), "word_bg")
    }

    /// Applies `dialog_selected_fg`. A file that leaves it out and sets
    /// `dialog_selected_bg` has none: its parent's was for another background.
    fn apply_selected_text(&self, theme: &mut UiTheme) -> Result<(), ThemeError> {
        if let Some(raw) = &self.dialog_selected_fg {
            theme.dialog_selected_fg = Some(super::parse_color(raw, "dialog_selected_fg")?);
        } else if self.dialog_selected_bg.is_some() {
            theme.dialog_selected_fg = None;
        }
        Ok(())
    }

    /// Applies the `map_*` colors. A key the file leaves out follows the
    /// general color it stands for, when the file sets that one, so a theme
    /// that knows nothing of the map still draws it in its own colors (the
    /// built-in theme's map colors are these same general colors).
    pub(super) fn apply_map_colors(&self, theme: &mut UiTheme) -> Result<(), ThemeError> {
        let general = [
            (self.cursorline_bg.is_some(), theme.cursorline_bg),
            (self.visual_bg.is_some(), theme.visual_bg),
            (self.float_border_fg.is_some(), theme.float_border_fg),
            (self.diagnostic_hint_fg.is_some(), theme.diagnostic_hint_fg),
            (self.whitespace_fg.is_some(), theme.whitespace_fg),
        ];
        let map = &mut theme.map;
        let keys = [
            (&mut map.node_bg, &self.map_node_bg, "map_node_bg"),
            (
                &mut map.selected_bg,
                &self.map_selected_bg,
                "map_selected_bg",
            ),
            (
                &mut map.selected_fg,
                &self.map_selected_fg,
                "map_selected_fg",
            ),
            (&mut map.group_fg, &self.map_group_fg, "map_group_fg"),
            (&mut map.link_fg, &self.map_link_fg, "map_link_fg"),
        ];
        for ((target, raw, field), (set_here, color)) in keys.into_iter().zip(general) {
            if raw.is_none() && set_here {
                *target = color;
            }
            apply_color(target, raw.as_deref(), field)?;
        }
        if let Some(blocks) = self.map_blocks {
            map.blocks = blocks;
        }
        let node_bg = map.node_bg;
        let fills = [
            (
                &mut map.waiting_bg,
                &self.map_waiting_bg,
                "map_waiting_bg",
                &self.plugin_warn_fg,
            ),
            (
                &mut map.accepted_bg,
                &self.map_accepted_bg,
                "map_accepted_bg",
                &self.plugin_ok_fg,
            ),
            (
                &mut map.rejected_bg,
                &self.map_rejected_bg,
                "map_rejected_bg",
                &self.plugin_error_fg,
            ),
        ];
        for (fill, raw, field, general) in fills {
            // The parent's fill stood for the parent's own color.
            if general.is_some() {
                *fill = None;
            }
            if let Some(raw) = raw.as_deref() {
                let mut color = node_bg;
                apply_color(&mut color, Some(raw), field)?;
                *fill = Some(color);
            }
        }
        Ok(())
    }
}
