//! The colors the renderer uses: the syntax palette and the
//! [`UiTheme`] every UI color comes from.

use super::*;

#[path = "debug_theme.rs"]
mod debug_theme;
pub use self::debug_theme::DebugTheme;
#[path = "diagnostic_theme.rs"]
mod diagnostic_theme;
pub use self::diagnostic_theme::DiagnosticBlocks;
#[path = "diff_theme.rs"]
mod diff_theme;
pub use self::diff_theme::DiffTheme;
#[path = "git_theme.rs"]
mod git_theme;
pub use self::git_theme::GitTheme;
#[path = "file_icons.rs"]
mod file_icons;
pub use self::file_icons::{FileIconKind, FileIconPalette};
#[path = "tabline_theme.rs"]
mod tabline_theme;
pub use self::tabline_theme::TablineTheme;
#[path = "plugin_colors.rs"]
mod plugin_colors;
pub use self::plugin_colors::{PluginColors, PluginRole};
#[path = "chat_colors.rs"]
mod chat_colors;
pub use self::chat_colors::ChatColors;
pub(crate) use self::chat_colors::mix;
#[path = "high_contrast.rs"]
mod high_contrast;

/// Foreground color and text modifiers for one syntax [`HighlightGroup`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SyntaxStyle {
    /// Foreground color; `None` keeps the normal text color.
    pub fg: Option<Color>,
    /// Bold / italic / underline.
    pub modifiers: CellModifiers,
}

impl SyntaxStyle {
    /// A plain colored style.
    #[must_use]
    pub const fn fg(color: Color) -> Self {
        Self {
            fg: Some(color),
            modifiers: CellModifiers::NONE,
        }
    }

    /// A colored style with modifiers.
    #[must_use]
    pub const fn with(color: Color, modifiers: CellModifiers) -> Self {
        Self {
            fg: Some(color),
            modifiers,
        }
    }
}

/// Styles for every [`HighlightGroup`], indexed by the group.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SyntaxPalette([Option<SyntaxStyle>; HighlightGroup::ALL.len()]);

impl SyntaxPalette {
    /// A palette that leaves all text in the default color.
    pub const EMPTY: Self = Self([None; HighlightGroup::ALL.len()]);

    /// Style for `group`, or for the group it follows when it has none.
    #[must_use]
    pub const fn get(&self, group: HighlightGroup) -> Option<SyntaxStyle> {
        match (self.0[group as usize], group.fallback()) {
            (None, Some(followed)) => self.0[followed as usize],
            (style, _) => style,
        }
    }

    /// Sets (or clears) the style for `group`. Without one, a group that
    /// follows another has that one's; any other has the default text color.
    pub const fn set(&mut self, group: HighlightGroup, style: Option<SyntaxStyle>) {
        self.0[group as usize] = style;
    }

    /// Catppuccin Mocha syntax colors (matching `catppuccin/nvim`).
    #[must_use]
    pub const fn catppuccin_mocha() -> Self {
        const ROSEWATER: Color = Color::Rgb(245, 224, 220);
        const PINK: Color = Color::Rgb(245, 194, 231);
        const MAUVE: Color = Color::Rgb(203, 166, 247);
        const RED: Color = Color::Rgb(243, 139, 168);
        const MAROON: Color = Color::Rgb(235, 160, 172);
        const PEACH: Color = Color::Rgb(250, 179, 135);
        const YELLOW: Color = Color::Rgb(249, 226, 175);
        const GREEN: Color = Color::Rgb(166, 227, 161);
        const TEAL: Color = Color::Rgb(148, 226, 213);
        const SKY: Color = Color::Rgb(137, 220, 235);
        const SAPPHIRE: Color = Color::Rgb(116, 199, 236);
        const BLUE: Color = Color::Rgb(137, 180, 250);
        const LAVENDER: Color = Color::Rgb(180, 190, 254);
        const TEXT: Color = Color::Rgb(205, 214, 244);
        const OVERLAY2: Color = Color::Rgb(147, 153, 178);

        let mut p = Self::EMPTY;
        p.set(
            HighlightGroup::Comment,
            Some(SyntaxStyle::with(OVERLAY2, CellModifiers::ITALIC)),
        );
        p.set(HighlightGroup::Keyword, Some(SyntaxStyle::fg(MAUVE)));
        p.set(HighlightGroup::Operator, Some(SyntaxStyle::fg(SKY)));
        p.set(HighlightGroup::Punctuation, Some(SyntaxStyle::fg(OVERLAY2)));
        p.set(
            HighlightGroup::PunctuationSpecial,
            Some(SyntaxStyle::fg(SKY)),
        );
        p.set(HighlightGroup::String, Some(SyntaxStyle::fg(GREEN)));
        p.set(HighlightGroup::Escape, Some(SyntaxStyle::fg(PINK)));
        p.set(HighlightGroup::StringSpecial, Some(SyntaxStyle::fg(PINK)));
        p.set(HighlightGroup::Number, Some(SyntaxStyle::fg(PEACH)));
        p.set(HighlightGroup::Constant, Some(SyntaxStyle::fg(PEACH)));
        p.set(
            HighlightGroup::ConstantBuiltin,
            Some(SyntaxStyle::fg(PEACH)),
        );
        p.set(HighlightGroup::Function, Some(SyntaxStyle::fg(BLUE)));
        p.set(
            HighlightGroup::FunctionBuiltin,
            Some(SyntaxStyle::fg(PEACH)),
        );
        p.set(HighlightGroup::Macro, Some(SyntaxStyle::fg(TEAL)));
        p.set(HighlightGroup::Type, Some(SyntaxStyle::fg(YELLOW)));
        p.set(HighlightGroup::TypeBuiltin, Some(SyntaxStyle::fg(YELLOW)));
        p.set(HighlightGroup::Constructor, Some(SyntaxStyle::fg(SAPPHIRE)));
        p.set(HighlightGroup::VariableBuiltin, Some(SyntaxStyle::fg(RED)));
        p.set(HighlightGroup::Parameter, Some(SyntaxStyle::fg(MAROON)));
        p.set(HighlightGroup::Property, Some(SyntaxStyle::fg(LAVENDER)));
        p.set(HighlightGroup::Attribute, Some(SyntaxStyle::fg(YELLOW)));
        p.set(HighlightGroup::Label, Some(SyntaxStyle::fg(SAPPHIRE)));
        p.set(HighlightGroup::Module, Some(SyntaxStyle::fg(LAVENDER)));
        p.set(HighlightGroup::Tag, Some(SyntaxStyle::fg(MAUVE)));
        p.set(HighlightGroup::TagError, Some(SyntaxStyle::fg(RED)));
        p.set(
            HighlightGroup::Heading,
            Some(SyntaxStyle::with(BLUE, CellModifiers::BOLD)),
        );
        p.set(
            HighlightGroup::Strong,
            Some(SyntaxStyle::with(MAROON, CellModifiers::BOLD)),
        );
        p.set(
            HighlightGroup::Emphasis,
            Some(SyntaxStyle::with(TEXT, CellModifiers::ITALIC)),
        );
        p.set(
            HighlightGroup::Link,
            Some(SyntaxStyle::with(ROSEWATER, CellModifiers::UNDERLINE)),
        );
        p.set(HighlightGroup::Raw, Some(SyntaxStyle::fg(GREEN)));
        p.set(HighlightGroup::DiffPlus, Some(SyntaxStyle::fg(GREEN)));
        p.set(HighlightGroup::DiffMinus, Some(SyntaxStyle::fg(RED)));
        p
    }
}

/// The colors of the map tab (decision 0031), `map_*` in theme files.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MapTheme {
    /// The background of a box (`map_node_bg`).
    pub node_bg: Color,
    /// The background of the selected box (`map_selected_bg`).
    pub selected_bg: Color,
    /// The selected box's line and title, and the tab's title
    /// (`map_selected_fg`).
    pub selected_fg: Color,
    /// The line of a group box and its node count (`map_group_fg`).
    pub group_fg: Color,
    /// The links between boxes (`map_link_fg`).
    pub link_fg: Color,
}

impl MapTheme {
    /// The map colors of the built-in Catppuccin Mocha theme.
    #[must_use]
    pub const fn catppuccin_mocha() -> Self {
        Self {
            node_bg: Color::Rgb(49, 50, 68),        // Surface0 #313244
            selected_bg: Color::Rgb(69, 71, 90),    // Surface1 #45475A
            selected_fg: Color::Rgb(180, 190, 254), // Lavender #B4BEFE
            group_fg: Color::Rgb(148, 226, 213),    // Teal #94E2D5
            link_fg: Color::Rgb(108, 112, 134),     // Overlay0 #6C7086
        }
    }
}

/// Color palette used by [`render_snapshot_to_grid`] and UI chrome primitives.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UiTheme {
    /// Whether the frontend drops the colors (`NO_COLOR`): what a color
    /// alone would tell is then written in letters.
    pub no_color: bool,
    /// Normal buffer text foreground color.
    pub fg: Color,
    /// Normal buffer background color (`Color::Reset` preserves terminal transparency).
    pub bg: Color,
    /// Background color for the active visual cursor line.
    pub cursorline_bg: Color,
    /// Foreground color for inactive line numbers in the gutter.
    pub gutter_fg: Color,
    /// Foreground color for the active cursor line number in the gutter.
    pub gutter_active_fg: Color,
    /// Foreground color for signcolumn glyphs.
    pub sign_fg: Color,
    /// Mark letters (`a`, `B`, ...) in the sign column.
    pub mark_sign_fg: Color,
    /// Error sign, undercurl and virtual text color (`DiagnosticError`).
    pub diagnostic_error_fg: Color,
    /// Warning sign, undercurl and virtual text color (`DiagnosticWarn`).
    pub diagnostic_warn_fg: Color,
    /// Info sign and virtual text color (`DiagnosticInfo`).
    pub diagnostic_info_fg: Color,
    /// Hint sign and virtual text color (`DiagnosticHint`).
    pub diagnostic_hint_fg: Color,
    /// Error virtual text background (`DiagnosticVirtualTextError`).
    pub diagnostic_error_bg: Color,
    /// Warning virtual text background.
    pub diagnostic_warn_bg: Color,
    /// Info virtual text background.
    pub diagnostic_info_bg: Color,
    /// Hint virtual text background.
    pub diagnostic_hint_bg: Color,
    /// Messages as blocks (`diagnostic_blocks`, `diagnostic_*_block_bg`).
    pub diagnostic_blocks: DiagnosticBlocks,
    /// Text of inlay hints (types and parameter names inside lines).
    pub inlay_hint_fg: Color,
    /// Background of inlay hints.
    pub inlay_hint_bg: Color,
    /// Statusline text foreground color.
    pub statusline_fg: Color,
    /// Statusline bar background color.
    pub statusline_bg: Color,
    /// Statusline mode badge foreground color.
    pub statusline_mode_fg: Color,
    /// Statusline mode badge background color.
    pub statusline_mode_bg: Color,
    /// Command-line and message row foreground color.
    pub cmdline_fg: Color,
    /// Command-line and message row background color.
    pub cmdline_bg: Color,
    /// Floating window border color.
    pub float_border_fg: Color,
    /// Floating window title color.
    pub float_title_fg: Color,
    /// Floating window interior text foreground color.
    pub float_fg: Color,
    /// Floating window interior background color.
    pub float_bg: Color,
    /// Foreground color for visible `listchars` whitespace glyphs (`» `, `·`, `␣`).
    pub whitespace_fg: Color,
    /// Foreground color for post-EOF `~` filler lines.
    pub tilde_fg: Color,
    /// Diagnostic warning undercurl color.
    pub undercurl_warn: Color,
    /// Diagnostic error undercurl color.
    pub undercurl_error: Color,
    /// Diagnostic info undercurl color.
    pub undercurl_info: Color,
    /// Diagnostic hint undercurl color.
    pub undercurl_hint: Color,
    /// Active Visual selection highlight background color.
    pub visual_bg: Color,
    /// Background of the other uses of what is under the cursor.
    pub word_bg: Color,
    /// Split pane divider (`│` / `─`) foreground color.
    pub divider_fg: Color,
    /// Tabline colors.
    pub tabline: TablineTheme,
    /// Inactive split pane statusline foreground color.
    pub statusline_inactive_fg: Color,
    /// Inactive split pane statusline background color.
    pub statusline_inactive_bg: Color,
    /// The colors of a diff, `diff_*` in theme files.
    pub diff: DiffTheme,
    /// The colors of the Git signs, `git_*` in theme files.
    pub git: GitTheme,
    /// The colors of the debugger, `debug_*` in theme files.
    pub debug: DebugTheme,
    /// Search match text; `None` keeps the hue of its code.
    pub search_fg: Option<Color>,
    /// Search match background color (`Search`).
    pub search_bg: Color,
    /// Current match text; `None` keeps the hue of its code.
    pub cursearch_fg: Option<Color>,
    /// Current focused search match background color (`CurSearch`).
    pub cursearch_bg: Color,
    /// The terminal's cursor (`cursor_bg`); `None` leaves it as it is.
    pub cursor_bg: Option<Color>,
    /// Just-yanked text foreground (`IncSearch`, like `vim.hl.on_yank()`).
    pub yank_fg: Color,
    /// Just-yanked text background (`IncSearch`).
    pub yank_bg: Color,
    /// `:packages`: a package that is installed and current (Green).
    pub packages_ok_fg: Color,
    /// `:packages`: a package with an update available (Yellow).
    pub packages_outdated_fg: Color,
    /// `:packages`: a failed install or update, and error messages (Red).
    pub packages_failed_fg: Color,
    /// `:packages`: the running job in the header (Blue).
    pub packages_busy_fg: Color,
    /// Plugin UI colors the theme sets; unset roles are derived
    /// ([`UiTheme::plugin_fg`], decision 0033).
    pub plugin: PluginColors,
    /// Per-plugin colors (`[plugin.<name>]`), which win over `plugin`.
    pub plugin_themes: BTreeMap<String, PluginColors>,
    /// The harness chat's panel colors the theme sets (`transcript_*`).
    pub transcript: ChatColors,
    /// The map tab's colors (`map_*`, decision 0031).
    pub map: MapTheme,
    /// Indent guide color (`IblIndent`, indent-blankline.nvim).
    pub indent_guide_fg: Color,
    /// Guide and underline color of the scope around the cursor (`IblScope`).
    pub indent_scope_fg: Color,
    /// Todo comment color: `FIX`, `FIXME`, `BUG`, `FIXIT`, `ISSUE` (`TodoFgFIX`).
    pub todo_fix_fg: Color,
    /// Todo comment color: `TODO` (`TodoFgTODO`).
    pub todo_todo_fg: Color,
    /// Todo comment color: `HACK` (`TodoFgHACK`).
    pub todo_hack_fg: Color,
    /// Todo comment color: `WARN`, `WARNING`, `XXX` (`TodoFgWARN`).
    pub todo_warn_fg: Color,
    /// Todo comment color: `PERF`, `OPTIM`, `PERFORMANCE`, `OPTIMIZE` (`TodoFgPERF`).
    pub todo_perf_fg: Color,
    /// Todo comment color: `NOTE`, `INFO` (`TodoFgNOTE`).
    pub todo_note_fg: Color,
    /// Todo comment color: `TEST`, `TESTING`, `PASSED`, `FAILED` (`TodoFgTEST`).
    pub todo_test_fg: Color,
    /// Text color of the todo keyword badge, drawn on the keyword color (`TodoBg*`).
    pub todo_keyword_fg: Color,
    /// Fold marker (`▾` / `▸`) color in the fold column (`FoldColumn`).
    pub foldcolumn_fg: Color,
    /// Closed fold line foreground color (`Folded`).
    pub folded_fg: Color,
    /// Closed fold line background color (`Folded`).
    pub folded_bg: Color,
    /// Key hint popup: group entries (`WhichKeyGroup`).
    pub which_key_group_fg: Color,
    /// Key hint popup: descriptions (`WhichKeyDesc`).
    pub which_key_desc_fg: Color,
    /// Key hint popup: `➜` separators and register/mark values (`WhichKeySeparator`).
    pub which_key_separator_fg: Color,
    /// Progress window: the server name (fidget.nvim's group, `Title`).
    pub progress_title_fg: Color,
    /// Progress window: the spinner and the done mark (`Question`).
    pub progress_icon_fg: Color,
    /// Progress window: the title of running work (`WarningMsg`).
    pub progress_running_fg: Color,
    /// Progress window: the title of finished work (`Constant`).
    pub progress_done_fg: Color,
    /// Choice dialog: shortcut letters and the selection marker.
    pub dialog_key_fg: Color,
    /// Choice dialog: background of the selected answer (`PmenuSel`).
    pub dialog_selected_bg: Color,
    /// Text of the selected row of a list, which then is a full block of color.
    pub dialog_selected_fg: Option<Color>,
    /// Hit-enter and more prompts under a long message (`MoreMsg`).
    pub more_msg_fg: Color,
    /// Statusline mode color in Insert mode.
    pub statusline_insert_bg: Color,
    /// Statusline mode color in Visual modes.
    pub statusline_visual_bg: Color,
    /// Statusline mode color in Replace mode.
    pub statusline_replace_bg: Color,
    /// Statusline mode color in Command mode.
    pub statusline_command_bg: Color,
    /// Statusline mode color in other modes (Select, Terminal, ...).
    pub statusline_other_bg: Color,
    /// Statusline git/diagnostics and file info text color.
    pub statusline_devinfo_fg: Color,
    /// Statusline git/diagnostics and file info background color.
    pub statusline_devinfo_bg: Color,
    /// Tree-sitter syntax highlight styles.
    pub syntax: SyntaxPalette,
    /// File explorer icon colors by file kind.
    pub file_icons: FileIconPalette,
}

impl UiTheme {
    /// Returns the built-in Catppuccin Mocha theme with transparent (`Color::Reset`) background.
    #[must_use]
    pub const fn catppuccin_mocha_transparent() -> Self {
        Self {
            fg: Color::Rgb(205, 214, 244),               // Text #CDD6F4
            bg: Color::Reset,                            // Transparent terminal bg
            cursorline_bg: Color::Rgb(49, 50, 68),       // Surface0 #313244
            gutter_fg: Color::Rgb(108, 112, 134),        // Overlay0 #6C7086
            gutter_active_fg: Color::Rgb(180, 190, 254), // Lavender #B4BEFE
            sign_fg: Color::Rgb(127, 132, 156),          // Overlay1 #7F849C
            mark_sign_fg: Color::Rgb(148, 226, 213),     // Teal #94E2D5 (DiagnosticHint)
            diagnostic_error_fg: Color::Rgb(243, 139, 168),
            diagnostic_warn_fg: Color::Rgb(249, 226, 175),
            diagnostic_info_fg: Color::Rgb(137, 220, 235),
            diagnostic_hint_fg: Color::Rgb(148, 226, 213),
            diagnostic_error_bg: Color::Rgb(50, 40, 58),
            diagnostic_warn_bg: Color::Rgb(51, 49, 58),
            diagnostic_info_bg: Color::Rgb(40, 48, 64),
            diagnostic_hint_bg: Color::Rgb(41, 49, 62),
            diagnostic_blocks: DiagnosticBlocks::UNSET,
            inlay_hint_fg: Color::Rgb(166, 173, 200), // Subtext0 #A6ADC8
            inlay_hint_bg: Color::Rgb(42, 43, 60),
            statusline_fg: Color::Rgb(205, 214, 244), // Text #CDD6F4
            statusline_bg: Color::Rgb(24, 24, 37),    // Mantle #181825
            statusline_mode_fg: Color::Rgb(24, 24, 37), // Mantle #181825
            statusline_mode_bg: Color::Rgb(137, 180, 250), // Blue #89B4FA
            cmdline_fg: Color::Rgb(205, 214, 244),    // Text #CDD6F4
            cmdline_bg: Color::Reset,                 // Transparent terminal bg
            no_color: false,
            float_border_fg: Color::Rgb(137, 180, 250), // Blue #89B4FA
            float_title_fg: Color::Rgb(180, 190, 254),  // Lavender #B4BEFE
            float_fg: Color::Rgb(205, 214, 244),        // Text #CDD6F4
            float_bg: Color::Rgb(24, 24, 37),           // Mantle #181825
            whitespace_fg: Color::Rgb(88, 91, 112),     // Surface2 #585B70
            tilde_fg: Color::Rgb(69, 71, 90),           // Surface1 #45475A
            undercurl_warn: Color::Rgb(249, 226, 175),  // Yellow #F9E2AF
            undercurl_error: Color::Rgb(243, 139, 168), // Red #F38BA8
            undercurl_info: Color::Rgb(137, 220, 235),  // Sky #89DCEB
            undercurl_hint: Color::Rgb(148, 226, 213),  // Teal #94E2D5
            visual_bg: Color::Rgb(69, 71, 90),          // Surface1 #45475A
            word_bg: Color::Rgb(69, 71, 90),            // Surface1 #45475A
            divider_fg: Color::Rgb(69, 71, 90),         // Surface1 #45475A
            tabline: TablineTheme::catppuccin_mocha(),
            statusline_inactive_fg: Color::Rgb(137, 180, 250), // Blue #89B4FA
            statusline_inactive_bg: Color::Rgb(24, 24, 37),    // Mantle #181825
            diff: DiffTheme::catppuccin_mocha(),
            git: GitTheme::catppuccin_mocha(),
            debug: DebugTheme::catppuccin_mocha(),
            search_fg: Some(Color::Rgb(205, 214, 244)), // Text #CDD6F4
            search_bg: Color::Rgb(62, 87, 103),         // Teal-tinted match bg
            cursearch_fg: Some(Color::Rgb(17, 17, 27)), // Crust #11111B
            cursearch_bg: Color::Rgb(250, 179, 135),    // Peach #FAB387
            cursor_bg: None,
            yank_fg: Color::Rgb(24, 24, 37), // Mantle #181825 (IncSearch)
            yank_bg: Color::Rgb(126, 201, 216), // Sky 90% over Base (IncSearch)
            packages_ok_fg: Color::Rgb(166, 227, 161), // Green #A6E3A1
            packages_outdated_fg: Color::Rgb(249, 226, 175), // Yellow #F9E2AF
            packages_failed_fg: Color::Rgb(247, 174, 194), // Light Red #F7AEC2
            packages_busy_fg: Color::Rgb(137, 180, 250), // Blue #89B4FA
            plugin: PluginColors {
                brand_fg: Some(Color::Rgb(226, 98, 42)), // ruvi brand cursor #E2622A
                brand_dark_fg: Some(Color::Rgb(168, 67, 26)), // ruvi brand corners #A8431A
                ..PluginColors::UNSET
            },
            plugin_themes: BTreeMap::new(),
            transcript: ChatColors::UNSET,
            map: MapTheme::catppuccin_mocha(),
            indent_guide_fg: Color::Rgb(49, 50, 68), // Surface0 #313244 (IblIndent)
            indent_scope_fg: Color::Rgb(147, 153, 178), // Overlay2 #9399B2 (IblScope)
            todo_fix_fg: Color::Rgb(243, 139, 168),  // Red #F38BA8
            todo_todo_fg: Color::Rgb(137, 220, 235), // Sky #89DCEB
            todo_hack_fg: Color::Rgb(249, 226, 175), // Yellow #F9E2AF
            todo_warn_fg: Color::Rgb(249, 226, 175), // Yellow #F9E2AF
            todo_perf_fg: Color::Rgb(242, 205, 205), // Flamingo #F2CDCD
            todo_note_fg: Color::Rgb(148, 226, 213), // Teal #94E2D5
            todo_test_fg: Color::Rgb(242, 205, 205), // Flamingo #F2CDCD
            todo_keyword_fg: Color::Rgb(0, 0, 0),    // Black #000000 (todo-comments' dark contrast)
            foldcolumn_fg: Color::Rgb(108, 112, 134), // Overlay0 #6C7086
            folded_fg: Color::Rgb(137, 180, 250),    // Blue #89B4FA
            folded_bg: Color::Reset,                 // Transparent terminal bg
            which_key_group_fg: Color::Rgb(137, 180, 250), // Blue #89B4FA
            which_key_desc_fg: Color::Rgb(205, 214, 244), // Text #CDD6F4
            which_key_separator_fg: Color::Rgb(186, 194, 222), // Subtext1 #BAC2DE
            progress_title_fg: Color::Rgb(137, 180, 250), // Blue #89B4FA (Title)
            progress_icon_fg: Color::Rgb(137, 180, 250), // Blue #89B4FA (Question)
            progress_running_fg: Color::Rgb(249, 226, 175), // Yellow #F9E2AF (WarningMsg)
            progress_done_fg: Color::Rgb(250, 179, 135), // Peach #FAB387 (Constant)
            dialog_key_fg: Color::Rgb(250, 179, 135), // Peach #FAB387
            dialog_selected_bg: Color::Rgb(69, 71, 90), // Surface1 #45475A (PmenuSel)
            dialog_selected_fg: None,
            more_msg_fg: Color::Rgb(166, 227, 161), // Green #A6E3A1 (MoreMsg)
            statusline_insert_bg: Color::Rgb(166, 227, 161), // Green #A6E3A1
            statusline_visual_bg: Color::Rgb(203, 166, 247), // Mauve #CBA6F7
            statusline_replace_bg: Color::Rgb(243, 139, 168), // Red #F38BA8
            statusline_command_bg: Color::Rgb(250, 179, 135), // Peach #FAB387
            statusline_other_bg: Color::Rgb(148, 226, 213), // Teal #94E2D5
            statusline_devinfo_fg: Color::Rgb(186, 194, 222), // Subtext1 #BAC2DE
            statusline_devinfo_bg: Color::Rgb(69, 71, 90), // Surface1 #45475A
            syntax: SyntaxPalette::catppuccin_mocha(),
            file_icons: FileIconPalette::catppuccin_mocha(),
        }
    }
}

impl Default for UiTheme {
    fn default() -> Self {
        Self::catppuccin_mocha_transparent()
    }
}

#[cfg(test)]
#[path = "theme_contrast_tests.rs"]
mod contrast_tests;
