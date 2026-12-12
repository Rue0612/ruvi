//! Viewport renderer, theme palette, and rounded floating box primitives.

use std::borrow::Cow;
use std::collections::BTreeMap;

use ropey::RopeSlice;
use ruvi_core::buffer::LineEnding;
use ruvi_core::coords::{BufferRow, CharIdx, DisplayCol, VisualPoint, VisualRow};
use ruvi_core::diagnostics::{DiagnosticRow, DiagnosticSeverity};
use ruvi_core::diff::DiffRowKind;
use ruvi_core::display_map::DisplayMap;
use ruvi_core::editor::{
    CursorFloatSnapshot, RenderSnapshot, TabId, TabSnapshot, VisualSelectionKind,
    VisualSelectionSnapshot, WindowOptions, tabline_visible,
};
use ruvi_core::highlight::{HighlightGroup, RowHighlights};
use ruvi_core::indent_guides::{GuideColor, GuideRow};
use ruvi_core::layout::Rect;
use ruvi_core::statusline::{StatuslineSettings, StatuslineStyle};
use ruvi_core::todo_comments::{TodoKind, TodoRow};
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

use crate::ui::grid::{CellGrid, CellModifiers, Color, CursorShape};
use crate::ui::sanitize::{sanitize_char, sanitize_grapheme, sanitize_text};
use crate::ui::statusline::{ModeKind, ModernInput, Role, modern_pieces};
use crate::ui::tabline::layout_tabline;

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

/// Finds the syntax style covering `byte` in a row's sorted, disjoint spans.
fn syntax_style_at(
    spans: &[(usize, usize, HighlightGroup)],
    byte: usize,
    palette: &SyntaxPalette,
) -> Option<SyntaxStyle> {
    let idx = spans.partition_point(|&(_, end, _)| end <= byte);
    let &(start, end, group) = spans.get(idx)?;
    if start <= byte && byte < end {
        palette.get(group)
    } else {
        None
    }
}

/// The keyword color of a todo comment group.
const fn todo_color(kind: TodoKind, theme: &UiTheme) -> Color {
    match kind {
        TodoKind::Fix => theme.todo_fix_fg,
        TodoKind::Todo => theme.todo_todo_fg,
        TodoKind::Hack => theme.todo_hack_fg,
        TodoKind::Warn => theme.todo_warn_fg,
        TodoKind::Perf => theme.todo_perf_fg,
        TodoKind::Note => theme.todo_note_fg,
        TodoKind::Test => theme.todo_test_fg,
    }
}

/// Layers todo-comments.nvim's highlights over the syntax style of the
/// cell at `byte`: the badge (`TodoBg`: bold `todo_keyword_fg` on the
/// keyword color), then the text (`TodoFg`: keyword color, keeping the
/// badge background, so the colon cell shows the keyword color on itself).
fn apply_todo_style(
    todo: &TodoRow,
    byte: usize,
    theme: &UiTheme,
    (fg, bg, mods): (&mut Color, &mut Color, &mut CellModifiers),
) {
    let color = todo_color(todo.kind, theme);
    if todo.badge.is_some_and(|(s, e)| s <= byte && byte < e) {
        *fg = theme.todo_keyword_fg;
        *bg = color;
        *mods = CellModifiers::BOLD;
    }
    if todo.text.0 <= byte && byte < todo.text.1 {
        *fg = color;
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

/// Draws a closed fold's line: its first line in syntax colors (others in
/// `folded_fg`), the summary in the comment color, then blanks to the edge.
#[allow(clippy::too_many_arguments)]
fn render_fold_row(
    grid: &mut CellGrid,
    row: u16,
    (start_col, end_col): (u16, u16),
    text: &ruvi_core::foldtext::FoldText,
    spans: &[(usize, usize, HighlightGroup)],
    bg: Color,
    theme: &UiTheme,
) {
    let comment = theme.syntax.get(HighlightGroup::Comment);
    let summary_fg = comment.and_then(|st| st.fg).unwrap_or(theme.folded_fg);
    let summary_mods = comment.map_or(CellModifiers::NONE, |st| st.modifiers);
    let head = text.head.grapheme_indices(true).map(|(byte, g)| {
        let style = syntax_style_at(spans, byte, &theme.syntax);
        let fg = style.and_then(|st| st.fg).unwrap_or(theme.folded_fg);
        (g, fg, style.map_or(CellModifiers::NONE, |st| st.modifiers))
    });
    let summary = text
        .summary
        .graphemes(true)
        .map(|g| (g, summary_fg, summary_mods));
    let mut col = start_col;
    for (g, fg, mods) in head.chain(summary) {
        let width = u16::try_from(g.width()).unwrap_or(1);
        if width == 0 {
            continue;
        }
        if col + width > end_col {
            break;
        }
        grid.set_cell(row, col, g, fg, bg, None, mods);
        if width == 2 {
            grid.set_continuation(row, col + 1, fg, bg, None, mods);
        }
        col += width;
    }
    for c in col..end_col {
        grid.set_cell_with_char(row, c, ' ', theme.folded_fg, bg, None, CellModifiers::NONE);
    }
}

/// Computes the gutter column width (`signcolumn` + line numbers + fold markers)
/// for `line_count` and `options`.
#[must_use]
pub fn gutter_width(line_count: usize, options: &WindowOptions) -> u16 {
    let (sign_cols, num_cols, fold_cols) = gutter_parts(line_count, options);
    sign_cols.saturating_add(num_cols).saturating_add(fold_cols)
}

/// Widths of the gutter parts, left to right, like snacks.nvim's statuscolumn:
/// sign column (marks and signs, 2), line number (with a trailing space), and
/// fold markers (marker + space, 2).
#[must_use]
pub fn gutter_parts(line_count: usize, options: &WindowOptions) -> (u16, u16, u16) {
    let sign_cols: u16 = if options.signcolumn { 2 } else { 0 };
    let fold_cols: u16 = if options.foldcolumn { 2 } else { 0 };
    let num_cols: u16 = if options.number || options.relativenumber {
        let digits = u16::try_from(line_count.max(1).ilog10() + 1).unwrap_or(6);
        digits.max(3) + 1
    } else {
        0
    };
    (sign_cols, num_cols, fold_cols)
}

/// Screen column offset of the fold marker inside the gutter, if any.
#[must_use]
pub fn fold_marker_offset(line_count: usize, options: &WindowOptions) -> Option<u16> {
    let (sign_cols, num_cols, fold_cols) = gutter_parts(line_count, options);
    (fold_cols > 0).then_some(sign_cols + num_cols)
}

/// Computes the editable text viewport `(cols, rows)` inside a terminal of `(term_cols, term_rows)`.
///
/// Matches the layout used by [`render_snapshot_to_grid`] so callers can synchronize
/// `EditorState::set_viewport` with rendering.
#[must_use]
pub fn viewport_text_size(
    term_cols: u16,
    term_rows: u16,
    line_count: usize,
    options: &WindowOptions,
) -> (u16, u16) {
    if term_cols == 0 || term_rows == 0 {
        return (0, 0);
    }

    let gutter = gutter_width(line_count, options).min(term_cols.saturating_sub(1));
    let text_cols = term_cols.saturating_sub(gutter).max(1);
    let reserved_bottom: u16 = if term_rows >= 3 {
        2
    } else if term_rows == 2 {
        1
    } else {
        0
    };
    let text_rows = term_rows.saturating_sub(reserved_bottom).max(1);
    (text_cols, text_rows)
}

/// Draws a rounded-corner border box (`╭ ─ ╮ │ ╰ ╯`) and clears its interior to `bg`.
///
/// Any unsafe control characters in `title` are stripped by the sanitizer. Out-of-bounds
/// coordinates are clipped safely to `grid` dimensions.
#[allow(clippy::too_many_arguments)]
pub fn draw_rounded_box(
    grid: &mut CellGrid,
    row: u16,
    col: u16,
    width: u16,
    height: u16,
    title: Option<&str>,
    border_fg: Color,
    bg: Color,
) {
    if width < 2 || height < 2 || row >= grid.height() || col >= grid.width() {
        return;
    }

    let right = col.saturating_add(width - 1);
    let bottom = row.saturating_add(height - 1);

    // Clear interior
    for r in (row + 1)..bottom {
        if r >= grid.height() {
            break;
        }
        for c in (col + 1)..right {
            if c >= grid.width() {
                break;
            }
            grid.set_cell_with_char(r, c, ' ', border_fg, bg, None, CellModifiers::NONE);
        }
    }

    // Corners
    grid.set_cell_with_char(row, col, '╭', border_fg, bg, None, CellModifiers::NONE);
    grid.set_cell_with_char(row, right, '╮', border_fg, bg, None, CellModifiers::NONE);
    grid.set_cell_with_char(bottom, col, '╰', border_fg, bg, None, CellModifiers::NONE);
    grid.set_cell_with_char(bottom, right, '╯', border_fg, bg, None, CellModifiers::NONE);

    // Horizontal borders
    for c in (col + 1)..right {
        if c >= grid.width() {
            break;
        }
        grid.set_cell_with_char(row, c, '─', border_fg, bg, None, CellModifiers::NONE);
        grid.set_cell_with_char(bottom, c, '─', border_fg, bg, None, CellModifiers::NONE);
    }

    // Vertical borders
    for r in (row + 1)..bottom {
        if r >= grid.height() {
            break;
        }
        grid.set_cell_with_char(r, col, '│', border_fg, bg, None, CellModifiers::NONE);
        grid.set_cell_with_char(r, right, '│', border_fg, bg, None, CellModifiers::NONE);
    }

    // Optional sanitized title on top border
    if let Some(raw_title) = title
        && width >= 4
    {
        let clean = sanitize_text(raw_title);
        let max_title_cols = usize::from(width - 4);
        let mut cur_col = col + 2;
        let mut used = 0usize;
        let mut wrote_any = false;
        for g in clean.graphemes(true) {
            let gw = UnicodeWidthStr::width(g);
            if gw == 0 {
                continue;
            }
            if used + gw > max_title_cols || cur_col >= right {
                break;
            }
            if gw == 2 && cur_col + 1 >= right {
                break;
            }
            if !wrote_any {
                grid.set_cell_with_char(
                    row,
                    col + 1,
                    ' ',
                    border_fg,
                    bg,
                    None,
                    CellModifiers::NONE,
                );
                wrote_any = true;
            }
            grid.set_cell(row, cur_col, g, border_fg, bg, None, CellModifiers::BOLD);
            if gw == 2 {
                grid.set_continuation(row, cur_col + 1, border_fg, bg, None, CellModifiers::BOLD);
            }
            cur_col = cur_col.saturating_add(u16::try_from(gw).unwrap_or(1));
            used += gw;
        }
        if wrote_any && cur_col < right {
            grid.set_cell_with_char(row, cur_col, ' ', border_fg, bg, None, CellModifiers::NONE);
        }
    }
}

/// Hit-tests terminal coordinates `(col, row)` against the rendered tabline.
///
/// Returns the [`TabId`] whose tab occupies `(col, row)` on row `0`, using the
/// same layout as tabline rendering. The close `X` (last column) is not a tab:
/// see [`tabline_close_hit`].
#[must_use]
pub fn tabline_hit_test(tabs: &[TabSnapshot], term_cols: u16, col: u16, row: u16) -> Option<TabId> {
    if row != 0 || col >= term_cols || tabline_close_hit(tabs, term_cols, col, row) {
        return None;
    }
    let (spans, _) = layout_tabline(tabs, term_cols);
    spans
        .iter()
        .find(|s| col >= s.start && col < s.end)
        .map(|s| s.id)
}

/// Whether `(col, row)` is the tabline's close `X`, drawn in the last column
/// with two or more tabs (closes the current tab, like Neovim).
#[must_use]
pub fn tabline_close_hit(tabs: &[TabSnapshot], term_cols: u16, col: u16, row: u16) -> bool {
    row == 0 && term_cols > 0 && col == term_cols - 1 && layout_tabline(tabs, term_cols).1
}

/// Renders an immutable [`RenderSnapshot`] into `grid` using `theme`.
///
/// Renders:
/// - Neovim-style tabline on row `0` per `showtabline` (default: with 2+ tabs)
/// - Single- or multi-window split panes clipped strictly to their [`Rect`] bounds
/// - Sign column and line numbers (`number` / `relativenumber`, blank on continuation rows)
/// - `cursorline`, Visual selection (`Char` / `Line` / `Block`), and diff row/filler/inline highlights
/// - `DisplayMap` visual rows with `breakindent` and horizontal `left_col` slicing
/// - `listchars` (`tab`, `trail`, `nbsp`) respecting `tabstop`
/// - Split dividers (`│` / `─`), active/inactive statuslines, command-line/status message, and floats
/// - Terminal cursor screen position and mode-dependent [`CursorShape`]
pub fn render_snapshot_to_grid(snapshot: &RenderSnapshot, grid: &mut CellGrid, theme: &UiTheme) {
    grid.clear(theme.fg, theme.bg);
    let term_cols = grid.width();
    let term_rows = grid.height();
    if term_cols == 0 || term_rows == 0 {
        grid.set_cursor(None, CursorShape::Block);
        return;
    }

    let mut active_cursor_pos: Option<(u16, u16)> = None;

    let show_tabline = tabline_visible(snapshot.showtabline, snapshot.tabs.len(), term_rows);
    if !show_tabline && snapshot.windows.len() <= 1 {
        let line_count = snapshot.rope.len_lines().max(1);
        let (_, text_rows) =
            viewport_text_size(term_cols, term_rows, line_count, &snapshot.options);
        let pane_height = if term_rows >= 3 {
            text_rows.saturating_add(1)
        } else {
            text_rows
        };
        let win0 = snapshot.windows.first();
        let pane = PaneView {
            rect: Rect {
                row: 0,
                col: 0,
                width: term_cols,
                height: pane_height,
            },
            rope: &snapshot.rope,
            display_map: &snapshot.display_map,
            top_visual_row: snapshot.top_visual_row,
            left_col: snapshot.left_col,
            cursor: snapshot.cursor,
            options: &snapshot.options,
            dirty: snapshot.dirty,
            readonly: snapshot.readonly,
            file_name: snapshot.file_name.as_deref(),
            active: true,
            diff_highlights: win0.map(|w| &w.diff_highlights),
            diff_inline: win0.map(|w| &w.diff_inline),
            diff_filler_before: win0.map(|w| &w.diff_filler_before),
            diff_filler_eof: win0.map_or(0, |w| w.diff_filler_eof),
            search_highlights: win0.map(|w| &w.search_highlights),
            yank_highlights: win0.map(|w| &w.yank_highlights),
            current_search_match: win0.and_then(|w| w.current_search_match),
            syntax_highlights: win0.map(|w| &w.syntax_highlights),
            fold_markers: win0.map(|w| &w.fold_markers),
            mark_signs: win0.map(|w| &w.mark_signs),
            indent_guides: win0.map(|w| &w.indent_guides),
            todo_comments: win0.map(|w| &w.todo_comments),
            diagnostics: win0.map(|w| &w.diagnostics),
            diagnostic_counts: win0.map_or([0; 4], |w| w.diagnostic_counts),
            filetype: win0.and_then(|w| w.filetype.as_deref()),
            line_ending: win0.map_or(LineEnding::Lf, |w| w.line_ending),
        };
        active_cursor_pos = render_pane(&pane, snapshot, grid, theme);
    } else {
        if show_tabline {
            render_tabline(&snapshot.tabs, grid, theme);
        }

        if snapshot.windows.is_empty() {
            let top_row: u16 = u16::from(show_tabline);
            let cmd_rows: u16 = u16::from(term_rows >= 2);
            let pane_height = term_rows.saturating_sub(top_row + cmd_rows);
            let pane = PaneView {
                rect: Rect {
                    row: top_row,
                    col: 0,
                    width: term_cols,
                    height: pane_height,
                },
                rope: &snapshot.rope,
                display_map: &snapshot.display_map,
                top_visual_row: snapshot.top_visual_row,
                left_col: snapshot.left_col,
                cursor: snapshot.cursor,
                options: &snapshot.options,
                dirty: snapshot.dirty,
                readonly: snapshot.readonly,
                file_name: snapshot.file_name.as_deref(),
                active: true,
                diff_highlights: None,
                diff_inline: None,
                diff_filler_before: None,
                diff_filler_eof: 0,
                search_highlights: None,
                yank_highlights: None,
                current_search_match: None,
                syntax_highlights: None,
                fold_markers: None,
                mark_signs: None,
                indent_guides: None,
                todo_comments: None,
                diagnostics: None,
                diagnostic_counts: [0; 4],
                filetype: None,
                line_ending: LineEnding::Lf,
            };
            active_cursor_pos = render_pane(&pane, snapshot, grid, theme);
        } else {
            for win in &snapshot.windows {
                let pane = PaneView {
                    rect: win.rect,
                    rope: &win.rope,
                    display_map: &win.display_map,
                    top_visual_row: win.top_visual_row,
                    left_col: win.left_col,
                    cursor: win.cursor,
                    options: &win.options,
                    dirty: win.dirty,
                    readonly: win.readonly,
                    file_name: win.file_name.as_deref(),
                    active: win.active,
                    diff_highlights: Some(&win.diff_highlights),
                    diff_inline: Some(&win.diff_inline),
                    diff_filler_before: Some(&win.diff_filler_before),
                    diff_filler_eof: win.diff_filler_eof,
                    search_highlights: Some(&win.search_highlights),
                    yank_highlights: Some(&win.yank_highlights),
                    current_search_match: win.current_search_match,
                    syntax_highlights: Some(&win.syntax_highlights),
                    fold_markers: Some(&win.fold_markers),
                    mark_signs: Some(&win.mark_signs),
                    indent_guides: Some(&win.indent_guides),
                    todo_comments: Some(&win.todo_comments),
                    diagnostics: Some(&win.diagnostics),
                    diagnostic_counts: win.diagnostic_counts,
                    filetype: win.filetype.as_deref(),
                    line_ending: win.line_ending,
                };
                let pos = render_pane(&pane, snapshot, grid, theme);
                if win.active {
                    active_cursor_pos = pos;
                }
            }
        }

        render_dividers(&snapshot.dividers, grid, theme);
    }

    // Command line, confirm prompt, or status message on bottom row (when term_rows >= 2)
    let cmd_row = if term_rows >= 2 {
        Some(term_rows - 1)
    } else {
        None
    };

    if let (Some(preview), Some(bottom_row)) = (&snapshot.substitute_preview, cmd_row)
        && term_rows >= 3
    {
        render_substitute_preview(preview, grid, bottom_row, theme);
    }

    let mut cmd_cursor: Option<(u16, u16)> = None;

    if let Some(row) = cmd_row {
        if let Some(cmd) = &snapshot.cmdline {
            cmd_cursor = render_cmdline(cmd, grid, row, theme);
            if let Some(completion) = &cmd.completion {
                render_cmdline_completion(completion, &cmd.text, grid, row, theme);
            }
        } else if let Some(prompt) = &snapshot.confirm_prompt {
            render_status_message(prompt, grid, row, theme);
        } else if let Some(msg) = &snapshot.status_msg {
            render_status_message(msg, grid, row, theme);
        }
    }

    // Floating windows
    for float in &snapshot.floats {
        draw_rounded_box(
            grid,
            float.row,
            float.col,
            float.width,
            float.height,
            float.title.as_deref(),
            theme.float_border_fg,
            theme.float_bg,
        );
        if float.width >= 3 && float.height >= 3 {
            let max_lines = usize::from(float.height - 2);
            let max_cols = usize::from(float.width - 2);
            for (idx, line) in float.lines.iter().take(max_lines).enumerate() {
                let r = float
                    .row
                    .saturating_add(1 + u16::try_from(idx).unwrap_or(0));
                if r >= grid.height() {
                    break;
                }
                let clean = sanitize_text(line);
                let mut col_offset = 0usize;
                for g in clean.graphemes(true) {
                    let gw = UnicodeWidthStr::width(g);
                    if gw == 0 {
                        continue;
                    }
                    if col_offset + gw > max_cols {
                        break;
                    }
                    let c = float
                        .col
                        .saturating_add(1 + u16::try_from(col_offset).unwrap_or(0));
                    if c >= grid.width() || (gw == 2 && c + 1 >= grid.width()) {
                        break;
                    }
                    grid.set_cell(
                        r,
                        c,
                        g,
                        theme.float_fg,
                        theme.float_bg,
                        None,
                        CellModifiers::NONE,
                    );
                    if gw == 2 {
                        grid.set_continuation(
                            r,
                            c + 1,
                            theme.float_fg,
                            theme.float_bg,
                            None,
                            CellModifiers::NONE,
                        );
                    }
                    col_offset += gw;
                }
            }
        }
    }

    if let (Some(float), Some(anchor)) = (&snapshot.cursor_float, active_cursor_pos) {
        render_cursor_float(float, anchor, grid, theme);
    }

    // Terminal cursor position and mode-appropriate shape
    let mode_upper = snapshot.mode.trim();
    let shape = if mode_upper.eq_ignore_ascii_case("INSERT")
        || mode_upper.eq_ignore_ascii_case("COMMAND")
        || snapshot.cmdline.is_some()
    {
        CursorShape::Bar
    } else {
        CursorShape::Block
    };

    if let Some(pos) = cmd_cursor {
        grid.set_cursor(Some(pos), CursorShape::Bar);
    } else {
        grid.set_cursor(active_cursor_pos, shape);
    }
}

/// Draws the float anchored at the cursor: below it when it fits there,
/// above it otherwise, and shifted left to stay on screen.
fn render_cursor_float(
    float: &CursorFloatSnapshot,
    (cursor_row, cursor_col): (u16, u16),
    grid: &mut CellGrid,
    theme: &UiTheme,
) {
    const MAX_WIDTH: usize = 80;
    let (cols, rows) = (grid.width(), grid.height());
    if cols < 5 || rows < 5 {
        return;
    }
    let lines: Vec<String> = float
        .lines
        .iter()
        .map(|(_, l)| sanitize_text(l).into_owned())
        .collect();
    let text_width = lines
        .iter()
        .map(|l| UnicodeWidthStr::width(l.as_str()))
        .chain(std::iter::once(
            UnicodeWidthStr::width(float.title.as_str()) + 2,
        ))
        .max()
        .unwrap_or(0)
        .min(MAX_WIDTH.min(usize::from(cols) - 2));
    let width = u16::try_from(text_width + 2).unwrap_or(cols);
    // Rows between the editor text and the bottom two lines (status, command).
    let below = rows.saturating_sub(cursor_row.saturating_add(3));
    let above = cursor_row;
    let wanted = u16::try_from(lines.len() + 2).unwrap_or(u16::MAX);
    let (top, height) = if wanted <= below || below >= above {
        (cursor_row + 1, wanted.min(below))
    } else {
        let h = wanted.min(above);
        (cursor_row - h, h)
    };
    if height < 3 {
        return;
    }
    let col = cursor_col.min(cols.saturating_sub(width));
    draw_rounded_box(
        grid,
        top,
        col,
        width,
        height,
        Some(&float.title),
        theme.float_border_fg,
        theme.float_bg,
    );
    let max_lines = usize::from(height - 2);
    for (idx, ((severity, _), line)) in float.lines.iter().zip(&lines).take(max_lines).enumerate() {
        let fg = if float.plain {
            theme.float_fg
        } else {
            diagnostic_fg(*severity, theme)
        };
        let r = top + 1 + u16::try_from(idx).unwrap_or(0);
        let mut offset = 0usize;
        for g in line.graphemes(true) {
            let gw = UnicodeWidthStr::width(g);
            if gw == 0 {
                continue;
            }
            if offset + gw > text_width {
                break;
            }
            let c = col + 1 + u16::try_from(offset).unwrap_or(0);
            grid.set_cell(r, c, g, fg, theme.float_bg, None, CellModifiers::NONE);
            if gw == 2 {
                grid.set_continuation(r, c + 1, fg, theme.float_bg, None, CellModifiers::NONE);
            }
            offset += gw;
        }
    }
}

struct PaneView<'a> {
    rect: Rect,
    rope: &'a ropey::Rope,
    display_map: &'a DisplayMap,
    top_visual_row: VisualRow,
    left_col: DisplayCol,
    cursor: (BufferRow, CharIdx, VisualPoint),
    options: &'a WindowOptions,
    dirty: bool,
    readonly: bool,
    file_name: Option<&'a str>,
    active: bool,
    diff_highlights: Option<&'a BTreeMap<BufferRow, DiffRowKind>>,
    diff_inline: Option<&'a BTreeMap<BufferRow, Vec<(usize, usize)>>>,
    diff_filler_before: Option<&'a BTreeMap<BufferRow, u16>>,
    diff_filler_eof: u16,
    search_highlights: Option<&'a BTreeMap<BufferRow, Vec<(usize, usize)>>>,
    yank_highlights: Option<&'a BTreeMap<BufferRow, Vec<(usize, usize)>>>,
    current_search_match: Option<(BufferRow, usize, usize)>,
    syntax_highlights: Option<&'a BTreeMap<BufferRow, RowHighlights>>,
    fold_markers: Option<&'a BTreeMap<BufferRow, bool>>,
    mark_signs: Option<&'a BTreeMap<BufferRow, char>>,
    indent_guides: Option<&'a BTreeMap<BufferRow, GuideRow>>,
    todo_comments: Option<&'a BTreeMap<BufferRow, TodoRow>>,
    diagnostics: Option<&'a BTreeMap<BufferRow, DiagnosticRow>>,
    diagnostic_counts: [usize; 4],
    filetype: Option<&'a str>,
    line_ending: LineEnding,
}

enum VisualBounds {
    Char {
        min_row: usize,
        max_row: usize,
        start_byte_in_min_row: usize,
        end_byte_in_max_row: usize,
    },
    Line {
        min_row: usize,
        max_row: usize,
    },
    Block {
        min_row: usize,
        max_row: usize,
        min_dcol: usize,
        max_dcol: usize,
        block_want_eol: bool,
    },
}

impl VisualBounds {
    fn from_snapshot(
        sel: &VisualSelectionSnapshot,
        rope: &ropey::Rope,
        tabstop: usize,
    ) -> Option<Self> {
        let len_chars = rope.len_chars();
        let a_char = sel.anchor.0.min(len_chars);
        let c_char = sel.cursor.0.min(len_chars);
        let (start_char, end_char) = if a_char <= c_char {
            (a_char, c_char)
        } else {
            (c_char, a_char)
        };
        let min_row = rope.char_to_line(start_char);
        let max_row = rope.char_to_line(end_char);

        match sel.kind {
            VisualSelectionKind::Char => {
                let start_byte_in_min_row = rope
                    .char_to_byte(start_char)
                    .saturating_sub(rope.line_to_byte(min_row));
                let end_byte_in_max_row = rope
                    .char_to_byte(end_char)
                    .saturating_sub(rope.line_to_byte(max_row));
                Some(Self::Char {
                    min_row,
                    max_row,
                    start_byte_in_min_row,
                    end_byte_in_max_row,
                })
            }
            VisualSelectionKind::Line => Some(Self::Line { min_row, max_row }),
            VisualSelectionKind::Block => {
                let a_row = rope.char_to_line(a_char);
                let a_byte = rope
                    .char_to_byte(a_char)
                    .saturating_sub(rope.line_to_byte(a_row));
                let a_line = line_content_str(rope.line(a_row));
                let a_dcol = display_width_prefix(a_line.as_ref(), a_byte, tabstop);

                let c_row = rope.char_to_line(c_char);
                let c_byte = rope
                    .char_to_byte(c_char)
                    .saturating_sub(rope.line_to_byte(c_row));
                let c_line = line_content_str(rope.line(c_row));
                let c_dcol = display_width_prefix(c_line.as_ref(), c_byte, tabstop);

                Some(Self::Block {
                    min_row,
                    max_row,
                    min_dcol: a_dcol.min(c_dcol),
                    max_dcol: a_dcol.max(c_dcol),
                    block_want_eol: sel.block_want_eol,
                })
            }
        }
    }

    fn row_in_range(&self, buf_row: usize) -> bool {
        match *self {
            Self::Char {
                min_row, max_row, ..
            }
            | Self::Line { min_row, max_row }
            | Self::Block {
                min_row, max_row, ..
            } => buf_row >= min_row && buf_row <= max_row,
        }
    }

    fn is_line_mode(&self, buf_row: usize) -> bool {
        matches!(*self, Self::Line { min_row, max_row } if buf_row >= min_row && buf_row <= max_row)
    }

    fn char_byte_bounds(&self, buf_row: usize) -> Option<(usize, usize)> {
        if let Self::Char {
            min_row,
            max_row,
            start_byte_in_min_row,
            end_byte_in_max_row,
        } = *self
        {
            if buf_row < min_row || buf_row > max_row {
                return None;
            }
            let s = if buf_row == min_row {
                start_byte_in_min_row
            } else {
                0
            };
            let e = if buf_row == max_row {
                end_byte_in_max_row
            } else {
                usize::MAX
            };
            Some((s, e))
        } else {
            None
        }
    }

    fn cell_selected(
        &self,
        buf_row: usize,
        abs_byte: usize,
        byte_len: usize,
        dcol_start: usize,
        dcol_width: usize,
    ) -> bool {
        if !self.row_in_range(buf_row) {
            return false;
        }
        match *self {
            Self::Line { .. } => true,
            Self::Char { .. } => {
                if let Some((s, e)) = self.char_byte_bounds(buf_row) {
                    abs_byte.saturating_add(byte_len) > s && abs_byte <= e
                } else {
                    false
                }
            }
            Self::Block {
                min_dcol,
                max_dcol,
                block_want_eol,
                ..
            } => {
                let dcol_end = dcol_start.saturating_add(dcol_width.max(1));
                dcol_end > min_dcol && (block_want_eol || dcol_start <= max_dcol)
            }
        }
    }

    fn eol_cell_selected(&self, buf_row: usize, line_len: usize) -> bool {
        if !self.row_in_range(buf_row) {
            return false;
        }
        match *self {
            Self::Line { .. } => true,
            Self::Char { .. } => {
                if let Some((s, e)) = self.char_byte_bounds(buf_row) {
                    line_len == 0 || (e >= line_len && s <= line_len)
                } else {
                    false
                }
            }
            Self::Block { min_dcol, .. } => line_len == 0 && min_dcol == 0,
        }
    }
}

fn render_pane(
    pane: &PaneView<'_>,
    snapshot: &RenderSnapshot,
    grid: &mut CellGrid,
    theme: &UiTheme,
) -> Option<(u16, u16)> {
    let term_cols = grid.width();
    let term_rows = grid.height();
    let col_start = pane.rect.col;
    let col_end = pane.rect.col.saturating_add(pane.rect.width).min(term_cols);
    let row_start = pane.rect.row;
    let row_end = pane
        .rect
        .row
        .saturating_add(pane.rect.height)
        .min(term_rows);

    if col_start >= col_end || row_start >= row_end {
        return None;
    }

    let pane_width = col_end - col_start;
    let pane_height = row_end - row_start;
    let has_statusline = pane.rect.height >= 2 && pane_height >= 2;
    let text_rows = if has_statusline {
        pane_height - 1
    } else {
        pane_height
    };

    let line_count = pane.rope.len_lines().max(1);
    let gutter = gutter_width(line_count, pane.options).min(pane_width.saturating_sub(1));
    let text_cols = pane_width.saturating_sub(gutter).max(1);
    let text_start_col = col_start + gutter;

    let (want_sign, _, want_fold) = gutter_parts(line_count, pane.options);
    let sign_cols = want_sign.min(gutter);
    let fold_cols = want_fold.min(gutter - sign_cols);
    let num_cols: u16 = gutter.saturating_sub(fold_cols + sign_cols);

    let tab_chars = TabListGlyphs::from_options(pane.options);
    let trail_char = sanitize_char(pane.options.listchars.trail).unwrap_or(' ');
    let nbsp_char = sanitize_char(pane.options.listchars.nbsp).unwrap_or(' ');
    let tabstop = usize::from(pane.options.tabstop.max(1));

    let left_col = if pane.options.wrap {
        0usize
    } else {
        pane.left_col.0
    };
    let text_cols_usize = usize::from(text_cols);

    let visual_bounds = if pane.active {
        snapshot
            .visual_selection
            .as_ref()
            .and_then(|sel| VisualBounds::from_snapshot(sel, pane.rope, tabstop))
    } else {
        None
    };

    let mut vrow_idx = pane.top_visual_row.0;
    let mut screen_offset: u16 = 0;
    let mut filler_checked_row: Option<BufferRow> = None;
    let mut pending_fillers: u16 = 0;
    let mut eof_fillers_remaining: u16 = pane.diff_filler_eof;
    let mut cursor_rendered_row: Option<u16> = None;

    while screen_offset < text_rows {
        let abs_row = row_start + screen_offset;
        let Some(entry) = pane.display_map.visual_row(VisualRow(vrow_idx)) else {
            if eof_fillers_remaining > 0 {
                render_diff_filler_row(grid, abs_row, col_start, text_start_col, col_end, theme);
                eof_fillers_remaining -= 1;
                screen_offset += 1;
                continue;
            }
            // Post-EOF tilde row
            if text_start_col < col_end {
                grid.set_cell_with_char(
                    abs_row,
                    text_start_col,
                    '~',
                    theme.tilde_fg,
                    theme.bg,
                    None,
                    CellModifiers::NONE,
                );
            }
            screen_offset += 1;
            continue;
        };

        if !entry.is_continuation && filler_checked_row != Some(entry.buffer_row) {
            filler_checked_row = Some(entry.buffer_row);
            pending_fillers = pane
                .diff_filler_before
                .and_then(|m| m.get(&entry.buffer_row))
                .copied()
                .unwrap_or(0);
        }

        if pending_fillers > 0 {
            render_diff_filler_row(grid, abs_row, col_start, text_start_col, col_end, theme);
            pending_fillers -= 1;
            screen_offset += 1;
            continue;
        }

        if vrow_idx == pane.cursor.2.row.0 {
            cursor_rendered_row = Some(abs_row);
        }

        let is_cursorline =
            pane.active && pane.options.cursorline && vrow_idx == pane.cursor.2.row.0;
        let row_bg = if is_cursorline {
            theme.cursorline_bg
        } else {
            theme.bg
        };

        let diff_row_bg = pane
            .diff_highlights
            .and_then(|m| m.get(&entry.buffer_row))
            .and_then(|kind| match kind {
                DiffRowKind::Equal => None,
                DiffRowKind::Added => Some(theme.diff_add_bg),
                DiffRowKind::Deleted | DiffRowKind::Filler => Some(theme.diff_delete_bg),
                DiffRowKind::Modified => Some(theme.diff_change_bg),
            });

        if is_cursorline {
            for c in col_start..col_end {
                grid.set_cell_with_char(
                    abs_row,
                    c,
                    ' ',
                    theme.fg,
                    row_bg,
                    None,
                    CellModifiers::NONE,
                );
            }
        }

        if let Some(dbg) = diff_row_bg {
            for c in text_start_col..col_end {
                grid.set_cell_with_char(abs_row, c, ' ', theme.fg, dbg, None, CellModifiers::NONE);
            }
        }

        // Render gutter like snacks.nvim's statuscolumn: signs/marks, line number, fold marker
        if sign_cols > 0 {
            let mark = pane
                .mark_signs
                .and_then(|m| m.get(&entry.buffer_row))
                .filter(|_| !entry.is_continuation)
                .copied();
            let diag_sign = pane
                .diagnostics
                .and_then(|m| m.get(&entry.buffer_row))
                .filter(|_| !entry.is_continuation)
                .and_then(|row| row.sign);
            for c in col_start..(col_start + sign_cols) {
                // A diagnostic takes the first cell; a mark on the same row moves right.
                let (ch, fg) = match (diag_sign, mark) {
                    (Some(sev), _) if c == col_start => (sev.sign(), diagnostic_fg(sev, theme)),
                    (Some(_), Some(name)) if c == col_start + 1 => (name, theme.mark_sign_fg),
                    (None, Some(name)) if c == col_start => (name, theme.mark_sign_fg),
                    _ => (' ', theme.sign_fg),
                };
                grid.set_cell_with_char(abs_row, c, ch, fg, row_bg, None, CellModifiers::NONE);
            }
        }
        if fold_cols > 0 {
            let fold_col = col_start + sign_cols + num_cols;
            let marker = pane
                .fold_markers
                .and_then(|m| m.get(&entry.buffer_row))
                .filter(|_| !entry.is_continuation)
                .map_or(' ', |&closed| if closed { '\u{25b8}' } else { '\u{25be}' });
            for c in fold_col..(fold_col + fold_cols) {
                let ch = if c == fold_col { marker } else { ' ' };
                grid.set_cell_with_char(
                    abs_row,
                    c,
                    ch,
                    theme.foldcolumn_fg,
                    row_bg,
                    None,
                    CellModifiers::NONE,
                );
            }
        }

        if num_cols > 0 && !entry.is_continuation {
            let line_num =
                compute_display_line_number(entry.buffer_row.0, pane.cursor.0.0, pane.options);
            let num_fg = if entry.buffer_row == pane.cursor.0 {
                theme.gutter_active_fg
            } else {
                theme.gutter_fg
            };
            write_gutter_number(
                grid,
                abs_row,
                col_start + sign_cols,
                num_cols,
                line_num,
                num_fg,
                row_bg,
            );
        }

        let base_text_bg = diff_row_bg.unwrap_or(row_bg);

        if entry.fold_end.is_some() {
            let empty = ruvi_core::foldtext::FoldText::default();
            let text = pane
                .display_map
                .folds()
                .iter()
                .find(|f| f.start_row == entry.buffer_row)
                .map_or(&empty, |f| &f.text);
            let spans = pane
                .syntax_highlights
                .and_then(|m| m.get(&entry.buffer_row))
                .map_or(&[][..], Vec::as_slice);
            let bg = if theme.folded_bg == Color::Reset {
                row_bg
            } else {
                theme.folded_bg
            };
            render_fold_row(
                grid,
                abs_row,
                (text_start_col, col_end),
                text,
                spans,
                bg,
                theme,
            );
        } else if entry.buffer_row.0 < pane.rope.len_lines() {
            // Render text content
            let line_cow = line_content_str(pane.rope.line(entry.buffer_row.0));
            let line = line_cow.as_ref();

            let seg_start = entry.byte_range.start.min(line.len());
            let seg_end = entry.byte_range.end.min(line.len());
            if seg_start <= seg_end
                && line.is_char_boundary(seg_start)
                && line.is_char_boundary(seg_end)
            {
                let inline_ranges = pane
                    .diff_inline
                    .and_then(|m| m.get(&entry.buffer_row))
                    .map(Vec::as_slice)
                    .unwrap_or(&[]);
                let search_ranges = pane
                    .search_highlights
                    .and_then(|m| m.get(&entry.buffer_row))
                    .map(Vec::as_slice)
                    .unwrap_or(&[]);
                let yank_ranges = pane
                    .yank_highlights
                    .and_then(|m| m.get(&entry.buffer_row))
                    .map(Vec::as_slice)
                    .unwrap_or(&[]);
                let cur_search_range = pane
                    .current_search_match
                    .and_then(|(r, s, e)| (r == entry.buffer_row).then_some((s, e)));
                let syntax_spans = pane
                    .syntax_highlights
                    .and_then(|m| m.get(&entry.buffer_row))
                    .map(Vec::as_slice)
                    .unwrap_or(&[]);
                let todo_row = pane.todo_comments.and_then(|m| m.get(&entry.buffer_row));

                let trailing_space_start = if pane.options.list {
                    line.len() - line.bytes().rev().take_while(|&b| b == b' ').count()
                } else {
                    usize::MAX
                };

                let mut vis_col = 0usize;
                let line_mode_row = visual_bounds
                    .as_ref()
                    .is_some_and(|vb| vb.is_line_mode(entry.buffer_row.0));
                let breakindent_bg = if line_mode_row {
                    theme.visual_bg
                } else {
                    base_text_bg
                };

                // Breakindent spaces
                for _ in 0..entry.breakindent_cols {
                    if vis_col >= left_col && vis_col < left_col + text_cols_usize {
                        let sc = text_start_col + u16::try_from(vis_col - left_col).unwrap_or(0);
                        grid.set_cell_with_char(
                            abs_row,
                            sc,
                            ' ',
                            theme.fg,
                            breakindent_bg,
                            None,
                            CellModifiers::NONE,
                        );
                    }
                    vis_col += 1;
                }

                let mut logical_col = display_width_prefix(line, seg_start, tabstop);
                let segment = &line[seg_start..seg_end];

                for (rel_byte, g) in segment.grapheme_indices(true) {
                    let abs_byte = seg_start + rel_byte;
                    let is_inline = is_byte_in_inline_diff(line, abs_byte, g.len(), inline_ranges);
                    let is_search = is_byte_in_inline_diff(line, abs_byte, g.len(), search_ranges);
                    let is_yank = is_byte_in_inline_diff(line, abs_byte, g.len(), yank_ranges);
                    let is_cur_search = cur_search_range
                        .is_some_and(|rng| is_byte_in_inline_diff(line, abs_byte, g.len(), &[rng]));

                    if g == "\t" {
                        let tab_w = tabstop - (logical_col % tabstop);
                        for step in 0..tab_w {
                            let step_dcol = logical_col + step;
                            let is_vis = visual_bounds.as_ref().is_some_and(|vb| {
                                vb.cell_selected(
                                    entry.buffer_row.0,
                                    abs_byte,
                                    g.len(),
                                    step_dcol,
                                    1,
                                )
                            });
                            let base_fg = if pane.options.list {
                                theme.whitespace_fg
                            } else {
                                theme.fg
                            };
                            let (cell_fg, cell_bg) = resolve_highlight_colors(
                                is_vis,
                                is_yank,
                                is_cur_search,
                                is_search,
                                is_inline,
                                base_fg,
                                base_text_bg,
                                theme,
                            );
                            if vis_col >= left_col && vis_col < left_col + text_cols_usize {
                                let sc =
                                    text_start_col + u16::try_from(vis_col - left_col).unwrap_or(0);
                                let ch = if pane.options.list {
                                    if step == 0 {
                                        tab_chars.first
                                    } else {
                                        tab_chars.rest
                                    }
                                } else {
                                    ' '
                                };
                                grid.set_cell_with_char(
                                    abs_row,
                                    sc,
                                    ch,
                                    cell_fg,
                                    cell_bg,
                                    None,
                                    CellModifiers::NONE,
                                );
                            }
                            vis_col += 1;
                        }
                        logical_col += tab_w;
                        continue;
                    }

                    if pane.options.list && g == "\u{00A0}" {
                        let is_vis = visual_bounds.as_ref().is_some_and(|vb| {
                            vb.cell_selected(entry.buffer_row.0, abs_byte, g.len(), logical_col, 1)
                        });
                        let (cell_fg, cell_bg) = resolve_highlight_colors(
                            is_vis,
                            is_yank,
                            is_cur_search,
                            is_search,
                            is_inline,
                            theme.whitespace_fg,
                            base_text_bg,
                            theme,
                        );
                        if vis_col >= left_col && vis_col < left_col + text_cols_usize {
                            let sc =
                                text_start_col + u16::try_from(vis_col - left_col).unwrap_or(0);
                            grid.set_cell_with_char(
                                abs_row,
                                sc,
                                nbsp_char,
                                cell_fg,
                                cell_bg,
                                None,
                                CellModifiers::NONE,
                            );
                        }
                        vis_col += 1;
                        logical_col += 1;
                        continue;
                    }

                    if pane.options.list && g == " " && abs_byte >= trailing_space_start {
                        let is_vis = visual_bounds.as_ref().is_some_and(|vb| {
                            vb.cell_selected(entry.buffer_row.0, abs_byte, g.len(), logical_col, 1)
                        });
                        let (cell_fg, cell_bg) = resolve_highlight_colors(
                            is_vis,
                            is_yank,
                            is_cur_search,
                            is_search,
                            is_inline,
                            theme.whitespace_fg,
                            base_text_bg,
                            theme,
                        );
                        if vis_col >= left_col && vis_col < left_col + text_cols_usize {
                            let sc =
                                text_start_col + u16::try_from(vis_col - left_col).unwrap_or(0);
                            grid.set_cell_with_char(
                                abs_row,
                                sc,
                                trail_char,
                                cell_fg,
                                cell_bg,
                                None,
                                CellModifiers::NONE,
                            );
                        }
                        vis_col += 1;
                        logical_col += 1;
                        continue;
                    }

                    let cleaned = sanitize_grapheme(g);
                    if cleaned.is_empty() {
                        continue;
                    }

                    let gw = UnicodeWidthStr::width(cleaned.as_ref());
                    if gw == 0 {
                        continue;
                    }

                    let is_vis = visual_bounds.as_ref().is_some_and(|vb| {
                        vb.cell_selected(entry.buffer_row.0, abs_byte, g.len(), logical_col, gw)
                    });
                    let syntax = syntax_style_at(syntax_spans, abs_byte, &theme.syntax);
                    let mut text_fg = syntax.and_then(|st| st.fg).unwrap_or(theme.fg);
                    let mut text_mods = syntax.map_or(CellModifiers::NONE, |st| st.modifiers);
                    let mut text_bg = base_text_bg;
                    if let Some(todo) = todo_row {
                        apply_todo_style(
                            todo,
                            abs_byte,
                            theme,
                            (&mut text_fg, &mut text_bg, &mut text_mods),
                        );
                    }
                    let (cell_fg, cell_bg) = resolve_highlight_colors(
                        is_vis,
                        is_yank,
                        is_cur_search,
                        is_search,
                        is_inline,
                        text_fg,
                        text_bg,
                        theme,
                    );

                    if gw == 1 {
                        if vis_col >= left_col && vis_col < left_col + text_cols_usize {
                            let sc =
                                text_start_col + u16::try_from(vis_col - left_col).unwrap_or(0);
                            grid.set_cell(
                                abs_row,
                                sc,
                                cleaned.as_ref(),
                                cell_fg,
                                cell_bg,
                                None,
                                text_mods,
                            );
                        }
                    } else {
                        // Wide (2-column) grapheme
                        if vis_col + 1 == left_col {
                            grid.set_cell_with_char(
                                abs_row,
                                text_start_col,
                                ' ',
                                cell_fg,
                                cell_bg,
                                None,
                                CellModifiers::NONE,
                            );
                        } else if vis_col >= left_col && vis_col < left_col + text_cols_usize {
                            let rel_col = vis_col - left_col;
                            let sc = text_start_col + u16::try_from(rel_col).unwrap_or(0);
                            if rel_col + 1 < text_cols_usize && sc + 1 < col_end {
                                grid.set_cell(
                                    abs_row,
                                    sc,
                                    cleaned.as_ref(),
                                    cell_fg,
                                    cell_bg,
                                    None,
                                    text_mods,
                                );
                                grid.set_continuation(
                                    abs_row,
                                    sc + 1,
                                    cell_fg,
                                    cell_bg,
                                    None,
                                    text_mods,
                                );
                            } else if text_cols_usize == 1 {
                                grid.set_cell(
                                    abs_row,
                                    sc,
                                    cleaned.as_ref(),
                                    cell_fg,
                                    cell_bg,
                                    None,
                                    text_mods,
                                );
                            } else {
                                grid.set_cell_with_char(
                                    abs_row,
                                    sc,
                                    ' ',
                                    cell_fg,
                                    cell_bg,
                                    None,
                                    CellModifiers::NONE,
                                );
                            }
                        }
                    }

                    vis_col += gw;
                    logical_col += gw;
                }

                // Highlight EOL / empty-line cell when covered by Visual selection
                if seg_end == line.len()
                    && let Some(ref vb) = visual_bounds
                    && vb.eol_cell_selected(entry.buffer_row.0, line.len())
                    && vis_col >= left_col
                    && vis_col < left_col + text_cols_usize
                {
                    let sc = text_start_col + u16::try_from(vis_col - left_col).unwrap_or(0);
                    grid.set_cell_with_char(
                        abs_row,
                        sc,
                        ' ',
                        theme.fg,
                        theme.visual_bg,
                        None,
                        CellModifiers::NONE,
                    );
                }
            }
        }

        // Indent guides (indent-blankline.nvim): an overlay from display
        // column 0 that keeps each cell's background. Wrapped rows repeat it
        // over their breakindent, like `virt_text_repeat_linebreak`.
        if let Some(guide) = pane.indent_guides.and_then(|m| m.get(&entry.buffer_row)) {
            // Scope start / end lines: their text is underlined in the scope color.
            if entry.fold_end.is_none()
                && !guide.underlines.is_empty()
                && entry.buffer_row.0 < pane.rope.len_lines()
            {
                let line_cow = line_content_str(pane.rope.line(entry.buffer_row.0));
                let line = line_cow.as_ref();
                let seg_start = entry.byte_range.start.min(line.len());
                let seg_end = entry.byte_range.end.min(line.len());
                let seg_dcol = display_width_prefix(line, seg_start, tabstop);
                for &(from, to) in &guide.underlines {
                    let (from, to) = (from.max(seg_start), to.min(seg_end));
                    if from >= to || !line.is_char_boundary(from) || !line.is_char_boundary(to) {
                        continue;
                    }
                    let d0 = display_width_prefix(line, from, tabstop) - seg_dcol;
                    let d1 = display_width_prefix(line, to, tabstop) - seg_dcol;
                    for d in d0..d1 {
                        let vcol = entry.breakindent_cols + d;
                        if vcol < left_col || vcol - left_col >= text_cols_usize {
                            continue;
                        }
                        let sc = text_start_col + u16::try_from(vcol - left_col).unwrap_or(0);
                        underline_cell(grid, abs_row, sc, theme.indent_scope_fg);
                    }
                }
            }
            let guide_cells = &guide.cells;
            let limit = if entry.is_continuation {
                entry.breakindent_cols.min(guide_cells.len())
            } else {
                guide_cells.len()
            };
            let shift = if entry.is_continuation { 0 } else { left_col };
            for (dcol, cell) in guide_cells.iter().enumerate().take(limit).skip(shift) {
                let rel = dcol - shift;
                if rel >= text_cols_usize {
                    break;
                }
                let sc = text_start_col + u16::try_from(rel).unwrap_or(0);
                let Some(existing) = grid.get(abs_row, sc) else {
                    continue;
                };
                let (bg, mut mods, mut ul) =
                    (existing.bg, existing.modifiers, existing.underline_color);
                let fg = match cell.color {
                    GuideColor::Indent => theme.indent_guide_fg,
                    GuideColor::Scope => theme.indent_scope_fg,
                    GuideColor::Whitespace => theme.whitespace_fg,
                };
                if cell.underline {
                    mods |= CellModifiers::UNDERLINE;
                    ul = Some(theme.indent_scope_fg);
                }
                grid.set_cell_with_char(abs_row, sc, cell.ch, fg, bg, ul, mods);
            }
        }

        if let Some(diag) = pane.diagnostics.and_then(|m| m.get(&entry.buffer_row))
            && entry.fold_end.is_none()
            && entry.buffer_row.0 < pane.rope.len_lines()
        {
            render_diagnostics(
                grid,
                abs_row,
                entry,
                diag,
                line_content_str(pane.rope.line(entry.buffer_row.0)).as_ref(),
                DiagnosticLayout {
                    text_start_col,
                    col_end,
                    left_col,
                    text_cols: text_cols_usize,
                    tabstop,
                },
                theme,
            );
        }

        vrow_idx += 1;
        screen_offset += 1;
    }

    if has_statusline {
        let status_row = row_start + pane_height - 1;
        if snapshot.statusline.style == StatuslineStyle::Modern {
            render_modern_statusline(
                pane,
                &snapshot.mode,
                &snapshot.statusline,
                grid,
                status_row,
                col_start,
                col_end,
                theme,
            );
        } else {
            render_pane_statusline(
                pane,
                &snapshot.mode,
                grid,
                status_row,
                col_start,
                col_end,
                theme,
            );
        }
    }

    if pane.active
        && let Some(sr) = cursor_rendered_row
    {
        let vis_col = pane.cursor.2.col.0;
        if vis_col >= left_col {
            let mut rel_col = vis_col - left_col;
            if pane.options.wrap && rel_col >= text_cols_usize {
                rel_col = text_cols_usize.saturating_sub(1);
            }
            if rel_col < text_cols_usize {
                let sc = text_start_col + u16::try_from(rel_col).unwrap_or(0);
                if sc < col_end {
                    return Some((sr, sc));
                }
            }
        }
    }

    None
}

#[allow(clippy::fn_params_excessive_bools, clippy::too_many_arguments)]
fn resolve_highlight_colors(
    is_vis: bool,
    is_yank: bool,
    is_cur_search: bool,
    is_search: bool,
    is_inline_diff: bool,
    base_fg: Color,
    base_bg: Color,
    theme: &UiTheme,
) -> (Color, Color) {
    if is_vis {
        (base_fg, theme.visual_bg)
    } else if is_yank {
        (theme.yank_fg, theme.yank_bg)
    } else if is_cur_search {
        (theme.cursearch_fg, theme.cursearch_bg)
    } else if is_search {
        (theme.search_fg, theme.search_bg)
    } else if is_inline_diff {
        (base_fg, theme.diff_text_bg)
    } else {
        (base_fg, base_bg)
    }
}

fn render_substitute_preview(
    preview: &ruvi_core::editor::SubstitutePreviewSnapshot,
    grid: &mut CellGrid,
    cmd_row: u16,
    theme: &UiTheme,
) {
    let width = grid.width();
    if width == 0 || cmd_row < 2 {
        return;
    }
    let max_panel_height = (grid.height() / 3).max(2).min(cmd_row);
    let desired_height = u16::try_from(preview.lines.len().saturating_add(1)).unwrap_or(u16::MAX);
    let panel_height = desired_height.min(max_panel_height);
    let panel_top = cmd_row.saturating_sub(panel_height);

    for r in panel_top..cmd_row {
        for c in 0..width {
            grid.set_cell_with_char(
                r,
                c,
                ' ',
                theme.float_fg,
                theme.float_bg,
                None,
                CellModifiers::NONE,
            );
        }
    }

    let raw_header = format!(
        "─ :substitute preview ({} matches, {} lines) ─",
        preview.total_matches, preview.affected_lines
    );
    let header = sanitize_text(&raw_header);
    let header_end = write_span(
        grid,
        panel_top,
        0,
        width,
        header.as_ref(),
        theme.float_title_fg,
        theme.float_bg,
        CellModifiers::BOLD,
    );
    for c in header_end..width {
        grid.set_cell_with_char(
            panel_top,
            c,
            '─',
            theme.float_border_fg,
            theme.float_bg,
            None,
            CellModifiers::NONE,
        );
    }

    let max_rows = usize::from(panel_height.saturating_sub(1));
    for (idx, line) in preview.lines.iter().take(max_rows).enumerate() {
        let r = panel_top + 1 + u16::try_from(idx).unwrap_or(0);
        if r >= cmd_row {
            break;
        }
        let raw_line = format!("{}: {}", line.row.0 + 1, line.after);
        let clean = sanitize_text(&raw_line);
        let _ = write_span(
            grid,
            r,
            0,
            width,
            clean.as_ref(),
            theme.float_fg,
            theme.float_bg,
            CellModifiers::NONE,
        );
    }
}

fn is_byte_in_inline_diff(
    line: &str,
    abs_byte: usize,
    byte_len: usize,
    ranges: &[(usize, usize)],
) -> bool {
    let line_len = line.len();
    let g_end = abs_byte.saturating_add(byte_len);
    for &(raw_start, raw_end) in ranges {
        let mut s = raw_start.min(line_len);
        while s > 0 && !line.is_char_boundary(s) {
            s -= 1;
        }
        let mut e = raw_end.min(line_len);
        while e < line_len && !line.is_char_boundary(e) {
            e += 1;
        }
        if s < e && g_end > s && abs_byte < e {
            return true;
        }
    }
    false
}

fn render_diff_filler_row(
    grid: &mut CellGrid,
    row: u16,
    col_start: u16,
    text_start_col: u16,
    col_end: u16,
    theme: &UiTheme,
) {
    for c in col_start..text_start_col {
        grid.set_cell_with_char(
            row,
            c,
            ' ',
            theme.gutter_fg,
            theme.bg,
            None,
            CellModifiers::NONE,
        );
    }
    for c in text_start_col..col_end {
        grid.set_cell_with_char(
            row,
            c,
            '-',
            theme.gutter_fg,
            theme.diff_delete_bg,
            None,
            CellModifiers::NONE,
        );
    }
}

fn render_dividers(dividers: &[ruvi_core::layout::Divider], grid: &mut CellGrid, theme: &UiTheme) {
    let term_cols = grid.width();
    let term_rows = grid.height();
    for div in dividers {
        if div.vertical {
            if div.col >= term_cols {
                continue;
            }
            for offset in 0..div.len {
                let r = div.row.saturating_add(offset);
                if r >= term_rows {
                    break;
                }
                grid.set_cell_with_char(
                    r,
                    div.col,
                    '│',
                    theme.divider_fg,
                    theme.bg,
                    None,
                    CellModifiers::NONE,
                );
            }
        } else {
            if div.row >= term_rows {
                continue;
            }
            for offset in 0..div.len {
                let c = div.col.saturating_add(offset);
                if c >= term_cols {
                    break;
                }
                grid.set_cell_with_char(
                    div.row,
                    c,
                    '─',
                    theme.divider_fg,
                    theme.bg,
                    None,
                    CellModifiers::NONE,
                );
            }
        }
    }
}

fn render_tabline(tabs: &[TabSnapshot], grid: &mut CellGrid, theme: &UiTheme) {
    let width = grid.width();
    if width == 0 || grid.height() == 0 {
        return;
    }
    for c in 0..width {
        grid.set_cell_with_char(
            0,
            c,
            ' ',
            theme.tabline_active_fg,
            theme.tabline_fill_bg,
            None,
            CellModifiers::NONE,
        );
    }

    let (spans, close) = layout_tabline(tabs, width);
    for span in &spans {
        let (fg, bg) = if span.active {
            (theme.tabline_active_fg, theme.tabline_active_bg)
        } else {
            (theme.tabline_fg, theme.tabline_bg)
        };
        let mut col = write_span(
            grid,
            0,
            span.start,
            span.end,
            " ",
            fg,
            bg,
            CellModifiers::NONE,
        );
        if let Some(count) = &span.count {
            col = write_span(
                grid,
                0,
                col,
                span.end,
                count,
                theme.tabline_count_fg,
                bg,
                CellModifiers::BOLD,
            );
        }
        if span.modified {
            col = write_span(grid, 0, col, span.end, "+", fg, bg, CellModifiers::NONE);
        }
        if span.count.is_some() || span.modified {
            col = write_span(grid, 0, col, span.end, " ", fg, bg, CellModifiers::NONE);
        }
        col = write_span(
            grid,
            0,
            col,
            span.end,
            &span.label,
            fg,
            bg,
            CellModifiers::NONE,
        );
        let _ = write_span(grid, 0, col, span.end, " ", fg, bg, CellModifiers::NONE);
    }
    if close {
        grid.set_cell_with_char(
            0,
            width - 1,
            'X',
            theme.tabline_fg,
            theme.tabline_bg,
            None,
            CellModifiers::NONE,
        );
    }
}

fn render_pane_statusline(
    pane: &PaneView<'_>,
    mode: &str,
    grid: &mut CellGrid,
    row: u16,
    col_start: u16,
    col_end: u16,
    theme: &UiTheme,
) {
    if col_start >= col_end || row >= grid.height() {
        return;
    }
    let pane_width = col_end - col_start;
    let (fg, bg) = if pane.active {
        (theme.statusline_fg, theme.statusline_bg)
    } else {
        (theme.statusline_inactive_fg, theme.statusline_inactive_bg)
    };

    for c in col_start..col_end {
        grid.set_cell_with_char(row, c, ' ', fg, bg, None, CellModifiers::NONE);
    }

    // Right-aligned 1-based cursor coordinates (row:col)
    let buf_row = pane.cursor.0.0;
    let line_1 = buf_row + 1;
    let line_start_char = if buf_row < pane.rope.len_lines() {
        pane.rope.line_to_char(buf_row)
    } else {
        0
    };
    let col_1 = pane.cursor.1.0.saturating_sub(line_start_char) + 1;

    let mut pos_buf = [0u8; 48];
    let pos_str = format_cursor_pos(&mut pos_buf, line_1, col_1);
    let pos_len = u16::try_from(pos_str.len()).unwrap_or(0);
    let left_limit = if pos_len < pane_width {
        col_end - pos_len
    } else {
        col_end
    };

    let mut col = col_start;
    if pane.active {
        let mode_clean = sanitize_text(mode);
        col = write_span(
            grid,
            row,
            col,
            left_limit,
            " ",
            theme.statusline_mode_fg,
            theme.statusline_mode_bg,
            CellModifiers::BOLD,
        );
        col = write_span(
            grid,
            row,
            col,
            left_limit,
            mode_clean.as_ref(),
            theme.statusline_mode_fg,
            theme.statusline_mode_bg,
            CellModifiers::BOLD,
        );
        col = write_span(
            grid,
            row,
            col,
            left_limit,
            " ",
            theme.statusline_mode_fg,
            theme.statusline_mode_bg,
            CellModifiers::BOLD,
        );
    }

    let raw_name = pane.file_name.unwrap_or("[No Name]");
    let clean_name = sanitize_text(raw_name);
    col = write_span(grid, row, col, left_limit, " ", fg, bg, CellModifiers::NONE);
    col = write_span(
        grid,
        row,
        col,
        left_limit,
        clean_name.as_ref(),
        fg,
        bg,
        CellModifiers::NONE,
    );
    if pane.dirty {
        col = write_span(
            grid,
            row,
            col,
            left_limit,
            " [+]",
            fg,
            bg,
            CellModifiers::BOLD,
        );
    }
    if pane.readonly {
        let _ = write_span(
            grid,
            row,
            col,
            left_limit,
            " [RO]",
            fg,
            bg,
            CellModifiers::NONE,
        );
    }

    if pos_len < pane_width {
        let start_col = col_end - pos_len;
        let _ = write_span(
            grid,
            row,
            start_col,
            col_end,
            pos_str,
            fg,
            bg,
            CellModifiers::NONE,
        );
    }
}

/// Draws one window's statusline in the `modern` style (see [`crate::ui::statusline`]).
#[allow(clippy::too_many_arguments)]
fn render_modern_statusline(
    pane: &PaneView<'_>,
    mode: &str,
    settings: &StatuslineSettings,
    grid: &mut CellGrid,
    row: u16,
    col_start: u16,
    col_end: u16,
    theme: &UiTheme,
) {
    if col_start >= col_end || row >= grid.height() {
        return;
    }
    let full_path = pane.file_name.map(|name| {
        let path = std::path::Path::new(name);
        match settings.cwd.as_deref() {
            Some(cwd) if path.is_relative() => cwd.join(path),
            _ => path.to_path_buf(),
        }
    });
    let relative_path = full_path.as_deref().map(|full| {
        settings
            .cwd
            .as_deref()
            .and_then(|cwd| full.strip_prefix(cwd).ok())
            .unwrap_or(full)
    });
    let in_repo = match (settings.git_root.as_deref(), full_path.as_deref()) {
        (None, Some(_)) => true,
        (Some(root), Some(full)) => full.starts_with(root),
        (_, None) => false,
    };
    let full_text = full_path.as_deref().map(|p| p.display().to_string());
    let relative_text = relative_path.map(|p| p.display().to_string());
    let full_clean = full_text.as_deref().map(sanitize_text);
    let relative_clean = relative_text.as_deref().map(sanitize_text);

    let buf_row = pane.cursor.0.0;
    let (line_text, cursor_byte) = if buf_row < pane.rope.len_lines() {
        let line = pane.rope.line(buf_row);
        let line_start = pane.rope.line_to_char(buf_row);
        let char_in_line = pane
            .cursor
            .1
            .0
            .saturating_sub(line_start)
            .min(line.len_chars());
        (Cow::from(line), line.char_to_byte(char_in_line))
    } else {
        (Cow::Borrowed(""), 0)
    };
    let tabstop = usize::from(pane.options.tabstop.max(1));
    let virtual_col = display_width_prefix(line_text.as_ref(), cursor_byte, tabstop) + 1;

    let search = pane.search_highlights.and_then(|hl| {
        let total: usize = hl.values().map(Vec::len).sum();
        (total > 0).then(|| {
            let current = hl
                .iter()
                .flat_map(|(r, ranges)| ranges.iter().map(move |(start, _)| (r.0, *start)))
                .filter(|&(r, start)| (r, start) <= (buf_row, cursor_byte))
                .count();
            (current, total)
        })
    });

    let newline_bytes = match pane.line_ending {
        LineEnding::Lf => 0,
        LineEnding::CrLf => pane.rope.len_lines().saturating_sub(1),
    };
    let input = ModernInput {
        width: col_end - col_start,
        active: pane.active,
        mode,
        icons: settings.icons,
        git_head: settings.git_head.as_deref().filter(|_| in_repo),
        diagnostics: pane.diagnostic_counts,
        full_path: full_clean.as_deref(),
        relative_path: relative_clean.as_deref(),
        dirty: pane.dirty,
        readonly: pane.readonly,
        filetype: pane.filetype,
        line_ending: pane.line_ending,
        size_bytes: pane.rope.len_bytes() + newline_bytes,
        search,
        line: buf_row + 1,
        virtual_col,
    };

    let mut col = col_start;
    for piece in modern_pieces(&input) {
        let (fg, bg, modifiers) = match piece.role {
            Role::Mode(kind) => {
                let bg = match kind {
                    ModeKind::Normal => theme.statusline_mode_bg,
                    ModeKind::Insert => theme.statusline_insert_bg,
                    ModeKind::Visual => theme.statusline_visual_bg,
                    ModeKind::Replace => theme.statusline_replace_bg,
                    ModeKind::Command => theme.statusline_command_bg,
                    ModeKind::Other => theme.statusline_other_bg,
                };
                (theme.statusline_mode_fg, bg, CellModifiers::BOLD)
            }
            Role::Devinfo | Role::Fileinfo => (
                theme.statusline_devinfo_fg,
                theme.statusline_devinfo_bg,
                CellModifiers::NONE,
            ),
            Role::Filename => (
                theme.statusline_fg,
                theme.statusline_bg,
                CellModifiers::NONE,
            ),
            Role::Inactive => (
                theme.statusline_inactive_fg,
                theme.statusline_inactive_bg,
                CellModifiers::NONE,
            ),
        };
        col = write_span(grid, row, col, col_end, &piece.text, fg, bg, modifiers);
    }
    // Wide glyphs that did not fit leave cells behind; paint them like the fill.
    for c in col..col_end {
        grid.set_cell_with_char(
            row,
            c,
            ' ',
            theme.statusline_fg,
            theme.statusline_bg,
            None,
            CellModifiers::NONE,
        );
    }
}

fn render_cmdline(
    cmd: &ruvi_core::editor::CmdlineSnapshot,
    grid: &mut CellGrid,
    row: u16,
    theme: &UiTheme,
) -> Option<(u16, u16)> {
    let width = grid.width();
    for c in 0..width {
        grid.set_cell_with_char(
            row,
            c,
            ' ',
            theme.cmdline_fg,
            theme.cmdline_bg,
            None,
            CellModifiers::NONE,
        );
    }

    let prompt = sanitize_char(cmd.prompt).unwrap_or(':');
    grid.set_cell_with_char(
        row,
        0,
        prompt,
        theme.cmdline_fg,
        theme.cmdline_bg,
        None,
        CellModifiers::NONE,
    );

    let clean = sanitize_text(&cmd.text);
    let _ = write_span(
        grid,
        row,
        1,
        width,
        clean.as_ref(),
        theme.cmdline_fg,
        theme.cmdline_bg,
        CellModifiers::NONE,
    );

    let clamped_byte = cmd.cursor_byte.min(cmd.text.len());
    let mut boundary = clamped_byte;
    while boundary > 0 && !cmd.text.is_char_boundary(boundary) {
        boundary -= 1;
    }
    let clean_prefix = sanitize_text(&cmd.text[..boundary]);
    let prefix_width = UnicodeWidthStr::width(clean_prefix.as_ref());
    let cursor_col = 1usize
        .saturating_add(prefix_width)
        .min(usize::from(width.saturating_sub(1)));
    Some((row, u16::try_from(cursor_col).unwrap_or(0)))
}

/// Draws the Ex completion popup in the rows right above the command line,
/// left-aligned with the word being completed. Styled like the key hints
/// panel: panel background, key-colored labels, muted details.
fn render_cmdline_completion(
    completion: &ruvi_core::editor::CmdlineCompletionSnapshot,
    text: &str,
    grid: &mut CellGrid,
    cmd_row: u16,
    theme: &UiTheme,
) {
    let rows = u16::try_from(completion.items.len())
        .unwrap_or(u16::MAX)
        .min(cmd_row);
    if rows == 0 || grid.width() < 8 {
        return;
    }
    let label_width = completion
        .items
        .iter()
        .map(|(l, _)| UnicodeWidthStr::width(sanitize_text(l).as_ref()))
        .max()
        .unwrap_or(0);
    let detail_width = completion
        .items
        .iter()
        .map(|(_, d)| UnicodeWidthStr::width(sanitize_text(d).as_ref()))
        .max()
        .unwrap_or(0);
    let gap = if detail_width > 0 { 2 } else { 0 };
    // One cell of padding on each side.
    let wanted = label_width + gap + detail_width + 2;
    let width = u16::try_from(wanted).unwrap_or(u16::MAX).min(grid.width());
    let mut start = text.len().min(completion.start_byte);
    while start > 0 && !text.is_char_boundary(start) {
        start -= 1;
    }
    let word_col = 1 + UnicodeWidthStr::width(sanitize_text(&text[..start]).as_ref());
    let left = u16::try_from(word_col)
        .unwrap_or(u16::MAX)
        .min(grid.width().saturating_sub(width));
    let first_row = cmd_row - rows;
    for (i, (label, detail)) in completion.items.iter().take(usize::from(rows)).enumerate() {
        let row = first_row + u16::try_from(i).unwrap_or(0);
        let selected = completion.selected == Some(i);
        let bg = if selected {
            theme.cursorline_bg
        } else {
            theme.float_bg
        };
        for c in left..left + width {
            grid.set_cell_with_char(row, c, ' ', theme.float_fg, bg, None, CellModifiers::NONE);
        }
        let end = left + width;
        let mut col = write_span(
            grid,
            row,
            left + 1,
            end,
            sanitize_text(label).as_ref(),
            theme.which_key_group_fg,
            bg,
            CellModifiers::NONE,
        );
        if !detail.is_empty() {
            let detail_col = left + 1 + u16::try_from(label_width + gap).unwrap_or(0);
            col = col.max(detail_col);
            write_span(
                grid,
                row,
                col,
                end,
                sanitize_text(detail).as_ref(),
                theme.which_key_separator_fg,
                bg,
                CellModifiers::NONE,
            );
        }
    }
}

fn render_status_message(msg: &str, grid: &mut CellGrid, row: u16, theme: &UiTheme) {
    let width = grid.width();
    for c in 0..width {
        grid.set_cell_with_char(
            row,
            c,
            ' ',
            theme.cmdline_fg,
            theme.cmdline_bg,
            None,
            CellModifiers::NONE,
        );
    }
    let clean = sanitize_text(msg);
    let _ = write_span(
        grid,
        row,
        0,
        width,
        clean.as_ref(),
        theme.cmdline_fg,
        theme.cmdline_bg,
        CellModifiers::NONE,
    );
}

#[allow(clippy::too_many_arguments)]
fn write_span(
    grid: &mut CellGrid,
    row: u16,
    start_col: u16,
    max_col: u16,
    text: &str,
    fg: Color,
    bg: Color,
    modifiers: CellModifiers,
) -> u16 {
    let mut col = start_col;
    for g in text.graphemes(true) {
        let gw = UnicodeWidthStr::width(g);
        if gw == 0 {
            continue;
        }
        if col.saturating_add(u16::try_from(gw).unwrap_or(1)) > max_col {
            break;
        }
        grid.set_cell(row, col, g, fg, bg, None, modifiers);
        if gw == 2 {
            grid.set_continuation(row, col + 1, fg, bg, None, modifiers);
        }
        col = col.saturating_add(u16::try_from(gw).unwrap_or(1));
    }
    col
}

struct TabListGlyphs {
    first: char,
    rest: char,
}

impl TabListGlyphs {
    fn from_options(options: &WindowOptions) -> Self {
        let mut chars = options.listchars.tab.chars().filter_map(sanitize_char);
        let first = chars.next().unwrap_or(' ');
        let rest = chars.next().unwrap_or(' ');
        Self { first, rest }
    }
}

fn compute_display_line_number(
    buffer_row: usize,
    cursor_row: usize,
    options: &WindowOptions,
) -> usize {
    if options.relativenumber {
        if buffer_row == cursor_row {
            if options.number { buffer_row + 1 } else { 0 }
        } else {
            buffer_row.abs_diff(cursor_row)
        }
    } else {
        buffer_row + 1
    }
}

fn write_gutter_number(
    grid: &mut CellGrid,
    row: u16,
    start_col: u16,
    num_cols: u16,
    value: usize,
    fg: Color,
    bg: Color,
) {
    let digit_cols = usize::from(num_cols.saturating_sub(1));
    let mut digits = [b' '; 24];
    let len = format_usize_to_buf(&mut digits, value);

    for i in 0..digit_cols {
        let ch = if i + len >= digit_cols {
            char::from(digits[i + len - digit_cols])
        } else {
            ' '
        };
        let col = start_col + u16::try_from(i).unwrap_or(0);
        grid.set_cell_with_char(row, col, ch, fg, bg, None, CellModifiers::NONE);
    }

    if num_cols > 0 {
        let sep_col = start_col + num_cols - 1;
        grid.set_cell_with_char(row, sep_col, ' ', fg, bg, None, CellModifiers::NONE);
    }
}

fn format_usize_to_buf(buf: &mut [u8; 24], mut n: usize) -> usize {
    if n == 0 {
        buf[0] = b'0';
        return 1;
    }
    let mut rev = [0u8; 24];
    let mut count = 0usize;
    while n > 0 && count < rev.len() {
        rev[count] = b'0' + u8::try_from(n % 10).unwrap_or(0);
        n /= 10;
        count += 1;
    }
    for i in 0..count {
        buf[i] = rev[count - 1 - i];
    }
    count
}

fn format_cursor_pos(buf: &mut [u8; 48], line: usize, col: usize) -> &str {
    let mut tmp = [0u8; 24];
    let mut pos = 0usize;

    buf[pos] = b' ';
    pos += 1;

    let l_len = format_usize_to_buf(&mut tmp, line);
    buf[pos..pos + l_len].copy_from_slice(&tmp[..l_len]);
    pos += l_len;

    buf[pos] = b':';
    pos += 1;

    let c_len = format_usize_to_buf(&mut tmp, col);
    buf[pos..pos + c_len].copy_from_slice(&tmp[..c_len]);
    pos += c_len;

    buf[pos] = b' ';
    pos += 1;

    std::str::from_utf8(&buf[..pos]).unwrap_or(" ")
}

fn line_content_str(slice: RopeSlice<'_>) -> Cow<'_, str> {
    let raw: Cow<'_, str> = match slice.as_str() {
        Some(s) => Cow::Borrowed(s),
        None => Cow::Owned(slice.to_string()),
    };
    match raw {
        Cow::Borrowed(s) => Cow::Borrowed(trim_line_ending(s)),
        Cow::Owned(mut s) => {
            let trimmed_len = trim_line_ending(&s).len();
            s.truncate(trimmed_len);
            Cow::Owned(s)
        }
    }
}

fn trim_line_ending(s: &str) -> &str {
    let s = s.strip_suffix('\n').unwrap_or(s);
    s.strip_suffix('\r').unwrap_or(s)
}

/// Adds an underline in `color` to the cell at (`row`, `col`), keeping the rest.
/// Foreground color of a diagnostic severity.
const fn diagnostic_fg(severity: DiagnosticSeverity, theme: &UiTheme) -> Color {
    match severity {
        DiagnosticSeverity::Error => theme.diagnostic_error_fg,
        DiagnosticSeverity::Warn => theme.diagnostic_warn_fg,
        DiagnosticSeverity::Info => theme.diagnostic_info_fg,
        DiagnosticSeverity::Hint => theme.diagnostic_hint_fg,
    }
}

/// Virtual text background of a diagnostic severity.
const fn diagnostic_bg(severity: DiagnosticSeverity, theme: &UiTheme) -> Color {
    match severity {
        DiagnosticSeverity::Error => theme.diagnostic_error_bg,
        DiagnosticSeverity::Warn => theme.diagnostic_warn_bg,
        DiagnosticSeverity::Info => theme.diagnostic_info_bg,
        DiagnosticSeverity::Hint => theme.diagnostic_hint_bg,
    }
}

/// Where the text of a pane starts and how it is scrolled.
#[derive(Clone, Copy)]
struct DiagnosticLayout {
    text_start_col: u16,
    col_end: u16,
    left_col: usize,
    text_cols: usize,
    tabstop: usize,
}

/// Spaces between the end of the text and the first diagnostic message
/// (`vim.diagnostic.config` `virtual_text.spacing`).
const VIRTUAL_TEXT_SPACING: usize = 4;

/// Draws the diagnostics of one visual row over its text: an undercurl
/// (colored like the severity) under WARN and ERROR ranges, then, on the last
/// visual row of the line, the first line of each message after the text
/// (`virtual_text = true`), worst first.
fn render_diagnostics(
    grid: &mut CellGrid,
    abs_row: u16,
    entry: &ruvi_core::display_map::VisualRowEntry,
    diag: &DiagnosticRow,
    line: &str,
    layout: DiagnosticLayout,
    theme: &UiTheme,
) {
    let seg_start = entry.byte_range.start.min(line.len());
    let seg_end = entry.byte_range.end.min(line.len());
    let seg_dcol = display_width_prefix(line, seg_start, layout.tabstop);
    let screen_col = |vcol: usize| -> Option<u16> {
        let rel = vcol.checked_sub(layout.left_col)?;
        (rel < layout.text_cols)
            .then(|| layout.text_start_col + u16::try_from(rel).unwrap_or(u16::MAX))
    };
    for &(from, to, severity) in &diag.underlines {
        let (from, to) = (from.max(seg_start), to.min(seg_end));
        if from >= to || !line.is_char_boundary(from) || !line.is_char_boundary(to) {
            continue;
        }
        let d0 = display_width_prefix(line, from, layout.tabstop) - seg_dcol;
        let d1 = display_width_prefix(line, to, layout.tabstop) - seg_dcol;
        for d in d0..d1 {
            if let Some(sc) = screen_col(entry.breakindent_cols + d) {
                curl_cell(grid, abs_row, sc, diagnostic_fg(severity, theme));
            }
        }
    }

    if seg_end < line.len() || diag.virtual_text.is_empty() {
        return;
    }
    let mut vcol = entry.breakindent_cols + display_width_prefix(line, seg_end, layout.tabstop)
        - seg_dcol
        + VIRTUAL_TEXT_SPACING;
    for (i, (severity, message)) in diag.virtual_text.iter().enumerate() {
        if i > 0 {
            vcol += 1;
        }
        let (fg, bg) = (
            diagnostic_fg(*severity, theme),
            diagnostic_bg(*severity, theme),
        );
        for ch in std::iter::once('\u{25a0}')
            .chain(std::iter::once(' '))
            .chain(message.chars())
        {
            let ch = if ch.is_control() { ' ' } else { ch };
            let w = UnicodeWidthChar::width(ch).unwrap_or(0);
            if w == 0 {
                continue;
            }
            // Stop at the pane edge; never draw half of a wide character.
            let Some(sc) = screen_col(vcol) else {
                return;
            };
            if sc + u16::try_from(w).unwrap_or(1) > layout.col_end {
                return;
            }
            grid.set_cell_with_char(abs_row, sc, ch, fg, bg, None, CellModifiers::NONE);
            if w == 2 {
                grid.set_continuation(abs_row, sc + 1, fg, bg, None, CellModifiers::NONE);
            }
            vcol += w;
        }
    }
}

/// Gives the cell an undercurl in `color`, keeping its text and colors.
fn curl_cell(grid: &mut CellGrid, row: u16, col: u16, color: Color) {
    let Some(cell) = grid.get(row, col).cloned() else {
        return;
    };
    let mods = cell.modifiers | CellModifiers::UNDERCURL;
    if cell.is_continuation {
        grid.set_continuation(row, col, cell.fg, cell.bg, Some(color), mods);
    } else {
        let text = grid.resolve_grapheme(&cell.grapheme).to_owned();
        grid.set_cell(row, col, &text, cell.fg, cell.bg, Some(color), mods);
    }
}

fn underline_cell(grid: &mut CellGrid, row: u16, col: u16, color: Color) {
    let Some(cell) = grid.get(row, col).cloned() else {
        return;
    };
    let mods = cell.modifiers | CellModifiers::UNDERLINE;
    if cell.is_continuation {
        grid.set_continuation(row, col, cell.fg, cell.bg, Some(color), mods);
    } else {
        let text = grid.resolve_grapheme(&cell.grapheme).to_owned();
        grid.set_cell(row, col, &text, cell.fg, cell.bg, Some(color), mods);
    }
}

fn display_width_prefix(line: &str, byte_end: usize, tabstop: usize) -> usize {
    let clamped = byte_end.min(line.len());
    if clamped == 0 || !line.is_char_boundary(clamped) {
        return 0;
    }
    let mut col = 0usize;
    for g in line[..clamped].graphemes(true) {
        if g == "\t" {
            col += tabstop - (col % tabstop);
        } else {
            let cleaned = sanitize_grapheme(g);
            col += UnicodeWidthStr::width(cleaned.as_ref());
        }
    }
    col
}
