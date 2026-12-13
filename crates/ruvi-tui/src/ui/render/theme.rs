//! The colors the renderer uses: syntax and file icon palettes and the
//! [`UiTheme`] every UI color comes from.

use super::*;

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

    /// Style for `group`, if the theme defines one.
    #[must_use]
    pub const fn get(&self, group: HighlightGroup) -> Option<SyntaxStyle> {
        self.0[group as usize]
    }

    /// Sets (or clears) the style for `group`.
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

/// File categories that get their own icon color in file explorers (like `nvim-web-devicons`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FileIconKind {
    /// Any file without a more specific kind.
    Default,
    /// Rust sources and Cargo manifests.
    Rust,
    /// TOML, YAML, INI and similar config files.
    Config,
    /// Markdown and other prose documents.
    Markdown,
    /// JSON files.
    Json,
    /// Lockfiles.
    Lock,
    /// Shell scripts.
    Shell,
    /// Python sources.
    Python,
    /// Lua sources.
    Lua,
    /// JavaScript sources.
    JavaScript,
    /// TypeScript sources.
    TypeScript,
    /// HTML documents.
    Html,
    /// CSS/SCSS stylesheets.
    Css,
    /// C/C++ sources and headers.
    C,
    /// Go sources.
    Go,
    /// Nix expressions.
    Nix,
    /// Git metadata (`.gitignore`, `.gitattributes`, ...).
    Git,
    /// Raster and vector images.
    Image,
    /// Plain text and logs.
    Text,
    /// License files.
    License,
}

impl FileIconKind {
    /// Every kind, in declaration order.
    pub const ALL: [Self; 20] = [
        Self::Default,
        Self::Rust,
        Self::Config,
        Self::Markdown,
        Self::Json,
        Self::Lock,
        Self::Shell,
        Self::Python,
        Self::Lua,
        Self::JavaScript,
        Self::TypeScript,
        Self::Html,
        Self::Css,
        Self::C,
        Self::Go,
        Self::Nix,
        Self::Git,
        Self::Image,
        Self::Text,
        Self::License,
    ];

    /// Key used in a theme's `[file_icons]` table.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Default => "default",
            Self::Rust => "rust",
            Self::Config => "config",
            Self::Markdown => "markdown",
            Self::Json => "json",
            Self::Lock => "lock",
            Self::Shell => "shell",
            Self::Python => "python",
            Self::Lua => "lua",
            Self::JavaScript => "javascript",
            Self::TypeScript => "typescript",
            Self::Html => "html",
            Self::Css => "css",
            Self::C => "c",
            Self::Go => "go",
            Self::Nix => "nix",
            Self::Git => "git",
            Self::Image => "image",
            Self::Text => "text",
            Self::License => "license",
        }
    }

    /// Parses a `[file_icons]` key.
    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|k| k.name() == name)
    }
}

/// Icon colors for every [`FileIconKind`], indexed by the kind.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FileIconPalette([Color; FileIconKind::ALL.len()]);

impl FileIconPalette {
    /// Icon color for `kind`.
    #[must_use]
    pub const fn get(&self, kind: FileIconKind) -> Color {
        self.0[kind as usize]
    }

    /// Sets the icon color for `kind`.
    pub const fn set(&mut self, kind: FileIconKind, color: Color) {
        self.0[kind as usize] = color;
    }

    /// Catppuccin Mocha icon colors (as the `catppuccin/nvim` devicons integration uses them).
    #[must_use]
    pub const fn catppuccin_mocha() -> Self {
        const RED: Color = Color::Rgb(243, 139, 168);
        const MAROON: Color = Color::Rgb(235, 160, 172);
        const PEACH: Color = Color::Rgb(250, 179, 135);
        const YELLOW: Color = Color::Rgb(249, 226, 175);
        const GREEN: Color = Color::Rgb(166, 227, 161);
        const SKY: Color = Color::Rgb(137, 220, 235);
        const SAPPHIRE: Color = Color::Rgb(116, 199, 236);
        const BLUE: Color = Color::Rgb(137, 180, 250);
        const MAUVE: Color = Color::Rgb(203, 166, 247);
        const SUBTEXT0: Color = Color::Rgb(166, 173, 200);
        const OVERLAY1: Color = Color::Rgb(127, 132, 156);

        let mut p = Self([SUBTEXT0; FileIconKind::ALL.len()]);
        p.set(FileIconKind::Rust, PEACH);
        p.set(FileIconKind::Config, MAROON);
        p.set(FileIconKind::Markdown, SKY);
        p.set(FileIconKind::Json, YELLOW);
        p.set(FileIconKind::Lock, OVERLAY1);
        p.set(FileIconKind::Shell, GREEN);
        p.set(FileIconKind::Python, YELLOW);
        p.set(FileIconKind::Lua, BLUE);
        p.set(FileIconKind::JavaScript, YELLOW);
        p.set(FileIconKind::TypeScript, BLUE);
        p.set(FileIconKind::Html, PEACH);
        p.set(FileIconKind::Css, BLUE);
        p.set(FileIconKind::C, BLUE);
        p.set(FileIconKind::Go, SAPPHIRE);
        p.set(FileIconKind::Nix, SKY);
        p.set(FileIconKind::Git, RED);
        p.set(FileIconKind::Image, MAUVE);
        p.set(FileIconKind::Text, OVERLAY1);
        p.set(FileIconKind::License, YELLOW);
        p
    }
}

/// Color palette used by [`render_snapshot_to_grid`] and UI chrome primitives.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UiTheme {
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
    /// Split pane divider (`│` / `─`) foreground color.
    pub divider_fg: Color,
    /// Inactive tabline text foreground color.
    pub tabline_fg: Color,
    /// Inactive tabline background color (`Color::Reset` preserves terminal transparency).
    pub tabline_bg: Color,
    /// Active tabline tab foreground color.
    pub tabline_active_fg: Color,
    /// Active tabline tab background color.
    pub tabline_active_bg: Color,
    /// Tabline background after the last tab (`Color::Reset` keeps transparency).
    pub tabline_fill_bg: Color,
    /// Tabline window-count color (Neovim's `Title`).
    pub tabline_count_fg: Color,
    /// Inactive split pane statusline foreground color.
    pub statusline_inactive_fg: Color,
    /// Inactive split pane statusline background color.
    pub statusline_inactive_bg: Color,
    /// Added diff line background color.
    pub diff_add_bg: Color,
    /// Deleted/filler diff line background color.
    pub diff_delete_bg: Color,
    /// Modified diff line background color.
    pub diff_change_bg: Color,
    /// Inline changed byte span background color inside modified diff lines.
    pub diff_text_bg: Color,
    /// Search match foreground color (`Search`).
    pub search_fg: Color,
    /// Search match background color (`Search`).
    pub search_bg: Color,
    /// Current focused search match foreground color (`CurSearch`).
    pub cursearch_fg: Color,
    /// Current focused search match background color (`CurSearch`).
    pub cursearch_bg: Color,
    /// Just-yanked text foreground (`IncSearch`, like `vim.hl.on_yank()`).
    pub yank_fg: Color,
    /// Just-yanked text background (`IncSearch`).
    pub yank_bg: Color,
    /// `:Packages`: a package that is installed and current (Green).
    pub packages_ok_fg: Color,
    /// `:Packages`: a package with an update available (Yellow).
    pub packages_outdated_fg: Color,
    /// `:Packages`: a failed install or update, and error messages (Red).
    pub packages_failed_fg: Color,
    /// `:Packages`: the running job in the header (Blue).
    pub packages_busy_fg: Color,
    /// Highlighted text in plugin views.
    pub plugin_accent_fg: Color,
    /// Key names in a plugin view's legend.
    pub plugin_key_fg: Color,
    /// Secondary text in plugin views.
    pub plugin_muted_fg: Color,
    /// Plugin view text: something went well.
    pub plugin_ok_fg: Color,
    /// Plugin view text: needs attention.
    pub plugin_warn_fg: Color,
    /// Plugin view text: failed.
    pub plugin_error_fg: Color,
    /// Plugin view text: neutral information.
    pub plugin_info_fg: Color,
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
            statusline_fg: Color::Rgb(205, 214, 244), // Text #CDD6F4
            statusline_bg: Color::Rgb(24, 24, 37),    // Mantle #181825
            statusline_mode_fg: Color::Rgb(24, 24, 37), // Mantle #181825
            statusline_mode_bg: Color::Rgb(137, 180, 250), // Blue #89B4FA
            cmdline_fg: Color::Rgb(205, 214, 244),    // Text #CDD6F4
            cmdline_bg: Color::Reset,                 // Transparent terminal bg
            float_border_fg: Color::Rgb(137, 180, 250), // Blue #89B4FA
            float_title_fg: Color::Rgb(180, 190, 254), // Lavender #B4BEFE
            float_fg: Color::Rgb(205, 214, 244),      // Text #CDD6F4
            float_bg: Color::Rgb(24, 24, 37),         // Mantle #181825
            whitespace_fg: Color::Rgb(88, 91, 112),   // Surface2 #585B70
            tilde_fg: Color::Rgb(69, 71, 90),         // Surface1 #45475A
            undercurl_warn: Color::Rgb(249, 226, 175), // Yellow #F9E2AF
            undercurl_error: Color::Rgb(243, 139, 168), // Red #F38BA8
            undercurl_info: Color::Rgb(137, 220, 235), // Sky #89DCEB
            undercurl_hint: Color::Rgb(148, 226, 213), // Teal #94E2D5
            visual_bg: Color::Rgb(69, 71, 90),        // Surface1 #45475A
            divider_fg: Color::Rgb(69, 71, 90),       // Surface1 #45475A
            tabline_fg: Color::Rgb(108, 112, 134),    // Overlay0 #6C7086
            tabline_bg: Color::Rgb(17, 17, 27),       // Crust #11111B
            tabline_active_fg: Color::Rgb(205, 214, 244), // Text #CDD6F4
            tabline_active_bg: Color::Reset,          // Normal: transparent
            tabline_fill_bg: Color::Reset,            // Transparent terminal bg
            tabline_count_fg: Color::Rgb(137, 180, 250), // Blue #89B4FA (Title)
            statusline_inactive_fg: Color::Rgb(137, 180, 250), // Blue #89B4FA
            statusline_inactive_bg: Color::Rgb(24, 24, 37), // Mantle #181825
            diff_add_bg: Color::Rgb(36, 56, 48),
            diff_delete_bg: Color::Rgb(62, 35, 45),
            diff_change_bg: Color::Rgb(42, 46, 68),
            diff_text_bg: Color::Rgb(68, 76, 112),
            search_fg: Color::Rgb(205, 214, 244), // Text #CDD6F4
            search_bg: Color::Rgb(62, 87, 103),   // Teal-tinted match bg
            cursearch_fg: Color::Rgb(17, 17, 27), // Crust #11111B
            cursearch_bg: Color::Rgb(250, 179, 135), // Peach #FAB387
            yank_fg: Color::Rgb(24, 24, 37),      // Mantle #181825 (IncSearch)
            yank_bg: Color::Rgb(126, 201, 216),   // Sky 90% over Base (IncSearch)
            packages_ok_fg: Color::Rgb(166, 227, 161), // Green #A6E3A1
            packages_outdated_fg: Color::Rgb(249, 226, 175), // Yellow #F9E2AF
            packages_failed_fg: Color::Rgb(243, 139, 168), // Red #F38BA8
            packages_busy_fg: Color::Rgb(137, 180, 250), // Blue #89B4FA
            plugin_accent_fg: Color::Rgb(203, 166, 247), // Mauve #CBA6F7
            plugin_key_fg: Color::Rgb(250, 179, 135), // Peach #FAB387
            plugin_muted_fg: Color::Rgb(127, 132, 156), // Overlay1 #7F849C
            plugin_ok_fg: Color::Rgb(166, 227, 161), // Green #A6E3A1
            plugin_warn_fg: Color::Rgb(249, 226, 175), // Yellow #F9E2AF
            plugin_error_fg: Color::Rgb(243, 139, 168), // Red #F38BA8
            plugin_info_fg: Color::Rgb(137, 180, 250), // Blue #89B4FA
            indent_guide_fg: Color::Rgb(49, 50, 68), // Surface0 #313244 (IblIndent)
            indent_scope_fg: Color::Rgb(147, 153, 178), // Overlay2 #9399B2 (IblScope)
            todo_fix_fg: Color::Rgb(243, 139, 168), // Red #F38BA8
            todo_todo_fg: Color::Rgb(137, 220, 235), // Sky #89DCEB
            todo_hack_fg: Color::Rgb(249, 226, 175), // Yellow #F9E2AF
            todo_warn_fg: Color::Rgb(249, 226, 175), // Yellow #F9E2AF
            todo_perf_fg: Color::Rgb(242, 205, 205), // Flamingo #F2CDCD
            todo_note_fg: Color::Rgb(148, 226, 213), // Teal #94E2D5
            todo_test_fg: Color::Rgb(242, 205, 205), // Flamingo #F2CDCD
            todo_keyword_fg: Color::Rgb(0, 0, 0), // Black #000000 (todo-comments' dark contrast)
            foldcolumn_fg: Color::Rgb(108, 112, 134), // Overlay0 #6C7086
            folded_fg: Color::Rgb(137, 180, 250), // Blue #89B4FA
            folded_bg: Color::Reset,              // Transparent terminal bg
            which_key_group_fg: Color::Rgb(137, 180, 250), // Blue #89B4FA
            which_key_desc_fg: Color::Rgb(245, 194, 231), // Pink #F5C2E7
            which_key_separator_fg: Color::Rgb(108, 112, 134), // Overlay0 #6C7086
            progress_title_fg: Color::Rgb(137, 180, 250), // Blue #89B4FA (Title)
            progress_icon_fg: Color::Rgb(137, 180, 250), // Blue #89B4FA (Question)
            progress_running_fg: Color::Rgb(249, 226, 175), // Yellow #F9E2AF (WarningMsg)
            progress_done_fg: Color::Rgb(250, 179, 135), // Peach #FAB387 (Constant)
            dialog_key_fg: Color::Rgb(250, 179, 135), // Peach #FAB387
            dialog_selected_bg: Color::Rgb(69, 71, 90), // Surface1 #45475A (PmenuSel)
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
