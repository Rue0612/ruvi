//! Editor, chrome, and syntax foreground/background pairs audited by
//! `theme_contrast_tests`.

use super::super::*;

pub(super) fn audited_editor_text_pairs(theme: &UiTheme) -> Vec<(&'static str, Color, Color)> {
    let chat_panel = theme.chat_panel_bg();
    let chat_selected = theme.chat_selected_bg();
    vec![
        ("fg on bg", theme.fg, theme.bg),
        ("fg on cursorline_bg", theme.fg, theme.cursorline_bg),
        ("fg on visual_bg", theme.fg, theme.visual_bg),
        ("gutter_fg on bg", theme.gutter_fg, theme.bg),
        (
            "gutter_fg on cursorline_bg",
            theme.gutter_fg,
            theme.cursorline_bg,
        ),
        (
            "gutter_active_fg on cursorline_bg",
            theme.gutter_active_fg,
            theme.cursorline_bg,
        ),
        ("sign_fg on bg", theme.sign_fg, theme.bg),
        ("sign_fg on float_bg", theme.sign_fg, theme.float_bg),
        (
            "PluginRole::Muted on chat_panel_bg",
            theme.plugin_fg(PluginRole::Muted),
            chat_panel,
        ),
        (
            "PluginRole::Accent on chat_panel_bg",
            theme.plugin_fg(PluginRole::Accent),
            chat_panel,
        ),
        (
            "PluginRole::Key on chat_panel_bg",
            theme.plugin_fg(PluginRole::Key),
            chat_panel,
        ),
        (
            "PluginRole::Muted on chat_selected_bg",
            theme.plugin_fg(PluginRole::Muted),
            chat_selected,
        ),
        ("foldcolumn_fg on bg", theme.foldcolumn_fg, theme.bg),
        (
            "foldcolumn_fg on cursorline_bg",
            theme.foldcolumn_fg,
            theme.cursorline_bg,
        ),
        (
            "which_key_separator_fg on float_bg",
            theme.which_key_separator_fg,
            theme.float_bg,
        ),
        ("folded_fg on folded_bg", theme.folded_fg, theme.folded_bg),
        (
            "search_fg on search_bg",
            theme.search_fg.unwrap(),
            theme.search_bg,
        ),
        (
            "cursearch_fg on cursearch_bg",
            theme.cursearch_fg.unwrap(),
            theme.cursearch_bg,
        ),
        ("yank_fg on yank_bg", theme.yank_fg, theme.yank_bg),
        (
            "inlay_hint_fg on inlay_hint_bg",
            theme.inlay_hint_fg,
            theme.inlay_hint_bg,
        ),
    ]
}

pub(super) fn audited_chrome_text_pairs(t: &UiTheme) -> Vec<(&'static str, Color, Color)> {
    vec![
        (
            "map.selected_fg on map.selected_bg",
            t.map.selected_fg,
            t.map.selected_bg,
        ),
        ("fg on map.node_bg", t.fg, t.map.node_bg),
        ("fg on map.selected_bg", t.fg, t.map.selected_bg),
        ("indent_scope_fg on bg", t.indent_scope_fg, t.bg),
        ("map.group_fg on map.node_bg", t.map.group_fg, t.map.node_bg),
        ("fg on dialog_selected_bg", t.fg, t.dialog_selected_bg),
        (
            "dialog_key_fg on dialog_selected_bg",
            t.dialog_key_fg,
            t.dialog_selected_bg,
        ),
        (
            "float_fg on dialog_selected_bg",
            t.float_fg,
            t.dialog_selected_bg,
        ),
        (
            "statusline_fg on statusline_bg",
            t.statusline_fg,
            t.statusline_bg,
        ),
        (
            "statusline_mode_fg on statusline_mode_bg",
            t.statusline_mode_fg,
            t.statusline_mode_bg,
        ),
        ("git.added on statusline_bg", t.git.added, t.statusline_bg),
        (
            "git.changed on statusline_bg",
            t.git.changed,
            t.statusline_bg,
        ),
        (
            "git.deleted on statusline_bg",
            t.git.deleted,
            t.statusline_bg,
        ),
        (
            "statusline_devinfo_fg on statusline_devinfo_bg",
            t.statusline_devinfo_fg,
            t.statusline_devinfo_bg,
        ),
        (
            "diagnostic_error_fg on diagnostic_error_bg",
            t.diagnostic_error_fg,
            t.diagnostic_error_bg,
        ),
        (
            "diagnostic_warn_fg on diagnostic_warn_bg",
            t.diagnostic_warn_fg,
            t.diagnostic_warn_bg,
        ),
        (
            "diagnostic_info_fg on diagnostic_info_bg",
            t.diagnostic_info_fg,
            t.diagnostic_info_bg,
        ),
        (
            "diagnostic_hint_fg on diagnostic_hint_bg",
            t.diagnostic_hint_fg,
            t.diagnostic_hint_bg,
        ),
        (
            "PluginRole::Brand on bg",
            t.plugin_fg(PluginRole::Brand),
            t.bg,
        ),
        (
            "PluginRole::BrandDark on bg",
            t.plugin_fg(PluginRole::BrandDark),
            t.bg,
        ),
        (
            "PluginRole::BrandDark on float_bg",
            t.plugin_fg(PluginRole::BrandDark),
            t.float_bg,
        ),
    ]
}

pub(super) fn audited_syntax_pairs(theme: &UiTheme) -> Vec<(&'static str, Color, Color)> {
    let surfaces = [
        ("bg", theme.bg),
        ("cursorline_bg", theme.cursorline_bg),
        ("visual_bg", theme.visual_bg),
        ("diff.add_bg", theme.diff.add_bg),
        ("diff.delete_bg", theme.diff.delete_bg),
        ("diff.change_bg", theme.diff.change_bg),
        ("diff.text_bg", theme.diff.text_bg),
    ];
    let groups = [
        HighlightGroup::Comment,
        HighlightGroup::Punctuation,
        HighlightGroup::Function,
        HighlightGroup::Keyword,
        HighlightGroup::Operator,
        HighlightGroup::String,
        HighlightGroup::Number,
        HighlightGroup::Type,
        HighlightGroup::Macro,
        HighlightGroup::Constructor,
        HighlightGroup::VariableBuiltin,
        HighlightGroup::Parameter,
        HighlightGroup::Property,
    ];
    let mut out = Vec::new();
    for group in groups {
        let fg = theme
            .syntax
            .get(group)
            .and_then(|st| st.fg)
            .unwrap_or(theme.fg);
        for &(surf_name, bg) in &surfaces {
            out.push((surf_name, fg, bg));
        }
    }
    out
}
