//! The built-in `high-contrast` dark palette (WCAG 2.2 Technique G174).

use super::*;

impl SyntaxPalette {
    /// High-contrast syntax colors targeting >= 7.0:1 on black and >= 4.5:1 on highlight surfaces.
    #[must_use]
    pub const fn high_contrast() -> Self {
        const WHITE: Color = Color::Rgb(255, 255, 255);
        const LIGHT_GRAY: Color = Color::Rgb(224, 230, 240);
        const YELLOW: Color = Color::Rgb(255, 240, 128);
        const GREEN: Color = Color::Rgb(166, 255, 178);
        const CYAN: Color = Color::Rgb(166, 248, 255);
        const SKY: Color = Color::Rgb(184, 232, 255);
        const BLUE: Color = Color::Rgb(204, 226, 255);
        const MAGENTA: Color = Color::Rgb(245, 212, 255);
        const PINK: Color = Color::Rgb(255, 214, 238);
        const ORANGE: Color = Color::Rgb(255, 220, 176);
        const CORAL: Color = Color::Rgb(255, 206, 214);
        const MINT: Color = Color::Rgb(186, 255, 232);

        let mut p = Self::EMPTY;
        p.set(
            HighlightGroup::Comment,
            Some(SyntaxStyle::with(LIGHT_GRAY, CellModifiers::ITALIC)),
        );
        p.set(HighlightGroup::Keyword, Some(SyntaxStyle::fg(MAGENTA)));
        p.set(HighlightGroup::Operator, Some(SyntaxStyle::fg(CYAN)));
        p.set(
            HighlightGroup::Punctuation,
            Some(SyntaxStyle::fg(LIGHT_GRAY)),
        );
        p.set(
            HighlightGroup::PunctuationSpecial,
            Some(SyntaxStyle::fg(CYAN)),
        );
        p.set(HighlightGroup::String, Some(SyntaxStyle::fg(GREEN)));
        p.set(HighlightGroup::Escape, Some(SyntaxStyle::fg(PINK)));
        p.set(HighlightGroup::StringSpecial, Some(SyntaxStyle::fg(PINK)));
        p.set(HighlightGroup::Number, Some(SyntaxStyle::fg(ORANGE)));
        p.set(HighlightGroup::Constant, Some(SyntaxStyle::fg(ORANGE)));
        p.set(
            HighlightGroup::ConstantBuiltin,
            Some(SyntaxStyle::fg(ORANGE)),
        );
        p.set(HighlightGroup::Function, Some(SyntaxStyle::fg(BLUE)));
        p.set(
            HighlightGroup::FunctionBuiltin,
            Some(SyntaxStyle::fg(ORANGE)),
        );
        p.set(HighlightGroup::Macro, Some(SyntaxStyle::fg(MINT)));
        p.set(HighlightGroup::Type, Some(SyntaxStyle::fg(YELLOW)));
        p.set(HighlightGroup::TypeBuiltin, Some(SyntaxStyle::fg(YELLOW)));
        p.set(HighlightGroup::Constructor, Some(SyntaxStyle::fg(SKY)));
        p.set(
            HighlightGroup::VariableBuiltin,
            Some(SyntaxStyle::fg(CORAL)),
        );
        p.set(HighlightGroup::Parameter, Some(SyntaxStyle::fg(PINK)));
        p.set(HighlightGroup::Property, Some(SyntaxStyle::fg(BLUE)));
        p.set(HighlightGroup::Attribute, Some(SyntaxStyle::fg(YELLOW)));
        p.set(HighlightGroup::Label, Some(SyntaxStyle::fg(SKY)));
        p.set(HighlightGroup::Module, Some(SyntaxStyle::fg(BLUE)));
        p.set(HighlightGroup::Tag, Some(SyntaxStyle::fg(MAGENTA)));
        p.set(HighlightGroup::TagError, Some(SyntaxStyle::fg(CORAL)));
        p.set(
            HighlightGroup::Heading,
            Some(SyntaxStyle::with(BLUE, CellModifiers::BOLD)),
        );
        p.set(
            HighlightGroup::Strong,
            Some(SyntaxStyle::with(WHITE, CellModifiers::BOLD)),
        );
        p.set(
            HighlightGroup::Emphasis,
            Some(SyntaxStyle::with(WHITE, CellModifiers::ITALIC)),
        );
        p.set(
            HighlightGroup::Link,
            Some(SyntaxStyle::with(CYAN, CellModifiers::UNDERLINE)),
        );
        p.set(HighlightGroup::Raw, Some(SyntaxStyle::fg(GREEN)));
        p.set(HighlightGroup::DiffPlus, Some(SyntaxStyle::fg(GREEN)));
        p.set(HighlightGroup::DiffMinus, Some(SyntaxStyle::fg(CORAL)));
        p
    }
}

impl MapTheme {
    /// The map colors of the built-in `high-contrast` theme.
    #[must_use]
    pub const fn high_contrast() -> Self {
        Self {
            node_bg: Color::Rgb(24, 28, 40), // #181C28 (3.03:1 vs selected_bg)
            selected_bg: Color::Rgb(92, 102, 142), // #5C668E (3.75:1 vs black)
            selected_fg: Color::Rgb(255, 255, 255), // #FFFFFF
            group_fg: Color::Rgb(186, 255, 232), // #BAFFE8
            link_fg: Color::Rgb(176, 184, 204), // #B0B8CC (10.3:1 vs black)
        }
    }
}

impl TablineTheme {
    /// The tabline colors of the built-in `high-contrast` theme.
    #[must_use]
    pub const fn high_contrast() -> Self {
        Self {
            fg: Color::Rgb(255, 255, 255),                    // #FFFFFF
            bg: Color::Rgb(0, 0, 0),                          // #000000
            active_fg: Color::Rgb(0, 0, 0),                   // #000000
            active_bg: Color::Rgb(255, 255, 255),             // #FFFFFF (21:1)
            fill_bg: Color::Rgb(0, 0, 0),                     // #000000
            count_fg: Color::Rgb(0, 0, 0),                    // #000000 on active_bg
            hidden_fg: Color::Rgb(255, 255, 255),             // #FFFFFF on fill_bg
            indicator_fg: Color::Rgb(0, 0, 0),                // #000000 on active_bg
            inactive_indicator_fg: Color::Rgb(176, 184, 204), // #B0B8CC (10.3:1 vs black)
            hover_bg: Color::Rgb(86, 90, 112),                // #565A70 (3.08:1 vs black)
            close_fg: Color::Rgb(0, 0, 0),                    // #000000 on active_bg
            preview_fg: None,
        }
    }
}

impl DiffTheme {
    /// The diff colors of the built-in `high-contrast` theme.
    #[must_use]
    pub const fn high_contrast() -> Self {
        Self {
            add_bg: Color::Rgb(0, 48, 24),
            delete_bg: Color::Rgb(64, 12, 24),
            change_bg: Color::Rgb(16, 32, 64),
            text_bg: Color::Rgb(42, 62, 108),
            filler_bg: Color::Rgb(24, 24, 32),
        }
    }
}

impl ChatColors {
    /// The chat's colors in the high contrast theme.
    #[must_use]
    pub const fn high_contrast() -> Self {
        Self {
            panel_bg: Some(Color::Rgb(36, 40, 54)),     // #242836
            selected_bg: Some(Color::Rgb(82, 90, 124)), // #525A7C (2.2:1 vs panel_bg)
        }
    }
}

impl UiTheme {
    /// Returns the built-in dark `high-contrast` theme with transparent (`Color::Reset`) background.
    #[must_use]
    pub const fn high_contrast_transparent() -> Self {
        Self {
            fg: Color::Rgb(255, 255, 255),               // #FFFFFF (21:1 on black)
            bg: Color::Reset,                            // Transparent terminal bg
            cursorline_bg: Color::Rgb(36, 40, 54),       // #242836 (2.2:1 vs visual_bg)
            gutter_fg: Color::Rgb(255, 255, 255),        // #FFFFFF
            gutter_active_fg: Color::Rgb(255, 240, 128), // #FFF080
            sign_fg: Color::Rgb(255, 255, 255),          // #FFFFFF
            mark_sign_fg: Color::Rgb(186, 255, 232),     // #BAFFE8
            diagnostic_error_fg: Color::Rgb(255, 196, 208),
            diagnostic_warn_fg: Color::Rgb(255, 240, 128),
            diagnostic_info_fg: Color::Rgb(184, 250, 255), // #B8FAFF (14.41:1 on block_bg, 4.71:1 on dialog_selected_bg)
            diagnostic_hint_fg: Color::Rgb(186, 255, 232),
            diagnostic_error_bg: Color::Rgb(64, 12, 24),
            diagnostic_warn_bg: Color::Rgb(58, 44, 0),
            diagnostic_info_bg: Color::Rgb(0, 42, 58),
            diagnostic_hint_bg: Color::Rgb(0, 48, 36),
            diagnostic_blocks: DiagnosticBlocks::UNSET,
            inlay_hint_fg: Color::Rgb(208, 208, 208),
            inlay_hint_bg: Color::Rgb(32, 32, 32),
            statusline_fg: Color::Rgb(255, 255, 255), // #FFFFFF
            statusline_bg: Color::Rgb(0, 0, 0),       // #000000
            statusline_mode_fg: Color::Rgb(0, 0, 0),  // #000000
            statusline_mode_bg: Color::Rgb(0, 229, 255), // #00E5FF (14.2:1)
            cmdline_fg: Color::Rgb(255, 255, 255),    // #FFFFFF
            cmdline_bg: Color::Reset,                 // Transparent terminal bg
            no_color: false,
            float_border_fg: Color::Rgb(255, 255, 255), // #FFFFFF (21:1)
            float_title_fg: Color::Rgb(255, 240, 128),  // #FFF080
            float_fg: Color::Rgb(255, 255, 255),        // #FFFFFF
            float_bg: Color::Rgb(0, 0, 0),              // #000000
            whitespace_fg: Color::Rgb(176, 184, 204),   // #B0B8CC (10.3:1)
            tilde_fg: Color::Rgb(176, 184, 204),        // #B0B8CC (10.3:1)
            undercurl_warn: Color::Rgb(255, 240, 128),
            undercurl_error: Color::Rgb(255, 196, 208),
            undercurl_info: Color::Rgb(166, 248, 255),
            undercurl_hint: Color::Rgb(186, 255, 232),
            visual_bg: Color::Rgb(82, 90, 124), // #525A7C (3.10:1 vs black)
            word_bg: Color::Rgb(82, 90, 124),   // #525A7C (3.10:1 vs black)
            divider_fg: Color::Rgb(255, 255, 255), // #FFFFFF (21:1)
            tabline: TablineTheme::high_contrast(),
            statusline_inactive_fg: Color::Rgb(224, 230, 240), // #E0E6F0
            statusline_inactive_bg: Color::Rgb(0, 0, 0),       // #000000
            diff: DiffTheme::high_contrast(),
            git: GitTheme::high_contrast(),
            debug: DebugTheme::high_contrast(),
            search_fg: Some(Color::Rgb(0, 0, 0)),    // #000000
            search_bg: Color::Rgb(166, 248, 255),    // #A6F8FF (17.5:1)
            cursearch_fg: Some(Color::Rgb(0, 0, 0)), // #000000
            cursearch_bg: Color::Rgb(255, 240, 128), // #FFF080 (18.6:1)
            cursor_bg: None,
            yank_fg: Color::Rgb(0, 0, 0),       // #000000
            yank_bg: Color::Rgb(166, 255, 178), // #A6FFB2 (17.4:1)
            packages_ok_fg: Color::Rgb(166, 255, 178),
            packages_outdated_fg: Color::Rgb(255, 240, 128),
            packages_failed_fg: Color::Rgb(255, 229, 235), // #FFE5EB (4.58:1 on dialog_selected_bg)
            packages_busy_fg: Color::Rgb(166, 248, 255),
            plugin: PluginColors {
                brand_fg: Some(Color::Rgb(255, 160, 96)), // High-contrast orange #FFA060
                brand_dark_fg: Some(Color::Rgb(255, 196, 140)), // High-contrast light orange #FFC48C
                ..PluginColors::UNSET
            },
            plugin_themes: BTreeMap::new(),
            transcript: ChatColors::high_contrast(),
            map: MapTheme::high_contrast(),
            indent_guide_fg: Color::Rgb(176, 184, 204), // #B0B8CC (10.3:1)
            indent_scope_fg: Color::Rgb(255, 255, 255), // #FFFFFF (21:1)
            todo_fix_fg: Color::Rgb(255, 196, 208),
            todo_todo_fg: Color::Rgb(166, 248, 255),
            todo_hack_fg: Color::Rgb(255, 240, 128),
            todo_warn_fg: Color::Rgb(255, 240, 128),
            todo_perf_fg: Color::Rgb(255, 214, 238),
            todo_note_fg: Color::Rgb(186, 255, 232),
            todo_test_fg: Color::Rgb(255, 214, 238),
            todo_keyword_fg: Color::Rgb(0, 0, 0),
            foldcolumn_fg: Color::Rgb(255, 255, 255),
            folded_fg: Color::Rgb(255, 255, 255),
            folded_bg: Color::Reset,
            which_key_group_fg: Color::Rgb(166, 248, 255),
            which_key_desc_fg: Color::Rgb(255, 255, 255),
            which_key_separator_fg: Color::Rgb(255, 240, 128),
            progress_title_fg: Color::Rgb(166, 248, 255),
            progress_icon_fg: Color::Rgb(255, 240, 128),
            progress_running_fg: Color::Rgb(255, 240, 128),
            progress_done_fg: Color::Rgb(166, 255, 178),
            dialog_key_fg: Color::Rgb(255, 240, 128),
            dialog_selected_bg: Color::Rgb(95, 104, 142), // #5F688E (3.06:1 vs block_bg, 3.86:1 vs black)
            dialog_selected_fg: None,
            more_msg_fg: Color::Rgb(166, 255, 178),
            statusline_insert_bg: Color::Rgb(166, 255, 178),
            statusline_visual_bg: Color::Rgb(245, 212, 255),
            statusline_replace_bg: Color::Rgb(255, 196, 208),
            statusline_command_bg: Color::Rgb(255, 240, 128),
            statusline_other_bg: Color::Rgb(186, 255, 232),
            statusline_devinfo_fg: Color::Rgb(255, 255, 255),
            statusline_devinfo_bg: Color::Rgb(82, 90, 124),
            syntax: SyntaxPalette::high_contrast(),
            file_icons: FileIconPalette::high_contrast(),
        }
    }
}
