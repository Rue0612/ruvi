use std::fs;

use ruvi_tui::ui::PluginRole;
use tempfile::tempdir;

use super::super::load_theme;
use super::*;

const FILES: [(&str, &str); 2] = [(RUVI_DARK, RUVI_DARK_FILE), (RUVI_LIGHT, RUVI_LIGHT_FILE)];
/// Least contrast of text (WCAG 2.2, 1.4.3).
const TEXT_CONTRAST: f64 = 4.5;
/// Least contrast of UI components and graphical objects (WCAG 2.2, 1.4.11).
const NON_TEXT_CONTRAST: f64 = 3.0;

fn painted(name: &str) -> UiTheme {
    builtin_theme(name, None).unwrap()
}

/// The WCAG 2.2 contrast of two colors.
fn contrast(a: Color, b: Color) -> f64 {
    let light = |color| {
        let Color::Rgb(red, green, blue) = color else {
            panic!("not a color: {color:?}");
        };
        let part = |channel| {
            let c = f64::from(channel) / 255.0;
            if c <= 0.04045 {
                c / 12.92
            } else {
                ((c + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * part(red) + 0.7152 * part(green) + 0.0722 * part(blue)
    };
    let (a, b) = (light(a), light(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

#[test]
fn the_built_in_files_are_whole_themes() {
    for (name, text) in FILES {
        let file: ThemeFile = toml::from_str(text).unwrap();
        assert_eq!(file.inherits, None, "{name}");
        let on = |mut start: UiTheme| {
            apply_theme_file(&mut start, &file).unwrap();
            start
        };
        let one = on(builtin_catppuccin_mocha(false));
        let other = on(builtin_high_contrast(false));
        assert_eq!(one.syntax, other.syntax, "{name}: a color is missing");
        assert_eq!(
            one.file_icons, other.file_icons,
            "{name}: an icon is missing"
        );
        assert_eq!(one, other, "{name}: a color is missing");
        assert_eq!(painted(name), one, "{name}");
    }
}

#[test]
fn an_unknown_key_in_a_built_in_file_is_a_mistake() {
    for (name, text) in FILES {
        let file: ThemeFile = toml::from_str(text).unwrap();
        let known = toml::Value::try_from(&file).unwrap();
        for key in text.parse::<toml::Table>().unwrap().keys() {
            assert!(known.get(key).is_some(), "{name}: unknown key {key}");
        }
    }
}

#[test]
fn the_new_themes_paint_their_background_unless_the_user_says_no() {
    for (name, _) in FILES {
        assert_ne!(painted(name).bg, Color::Reset, "{name}");
        assert_eq!(builtin_theme(name, Some(false)), Some(painted(name)));
        let see_through = builtin_theme(name, Some(true)).unwrap();
        assert_eq!(see_through.bg, Color::Reset, "{name}");
        assert_eq!(see_through.cmdline_bg, Color::Reset, "{name}");
    }
    for name in ["catppuccin-mocha", "high-contrast"] {
        assert_eq!(builtin_theme(name, None), builtin_theme(name, Some(true)));
    }
}

#[test]
fn text_reads_in_both_themes() {
    for (name, _) in FILES {
        let t = painted(name);
        let boxes = t.boxes.bg.unwrap();
        let on_page = [
            ("fg", t.fg),
            ("gutter_fg", t.gutter_fg),
            ("sign_fg", t.sign_fg),
            ("more_msg_fg", t.more_msg_fg),
        ];
        let in_boxes = [
            ("float_fg", t.float_fg),
            ("float_title_fg", t.float_title_fg),
            ("dialog_key_fg", t.dialog_key_fg),
            ("dialog_match_fg", t.boxes.match_fg.unwrap()),
            ("which_key_group_fg", t.which_key_group_fg),
            ("which_key_desc_fg", t.which_key_desc_fg),
            ("which_key_separator_fg", t.which_key_separator_fg),
        ];
        let (badge_fg, badge_bg) = t.debug_badge_colors();
        let pairs = on_page
            .map(|(key, fg)| (key, fg, t.bg))
            .into_iter()
            .chain(on_page.map(|(key, fg)| (key, fg, t.cursorline_bg)))
            .chain(in_boxes.map(|(key, fg)| (key, fg, boxes)))
            .chain([
                ("statusline", t.statusline_fg, t.statusline_bg),
                ("added lines", t.git.added, t.statusline_bg),
                ("changed lines", t.git.changed, t.statusline_bg),
                ("deleted lines", t.git.deleted, t.statusline_bg),
                ("mode", t.statusline_mode_fg, t.statusline_mode_bg),
                ("insert", t.statusline_mode_fg, t.statusline_insert_bg),
                ("visual", t.statusline_mode_fg, t.statusline_visual_bg),
                ("replace", t.statusline_mode_fg, t.statusline_replace_bg),
                ("debug badge", badge_fg, badge_bg),
                (
                    "chosen row",
                    t.boxes.selected_fg.unwrap(),
                    t.dialog_selected_bg,
                ),
                (
                    "chosen message",
                    t.transcript.selected_fg.unwrap(),
                    t.chat_selected_bg(),
                ),
                ("tab", t.tabline.fg, t.tabline.bg),
                ("current tab", t.tabline.active_fg, t.tabline.active_bg),
                (
                    "tab under the mouse",
                    t.tabline.hover_text(),
                    t.tabline.hover_bg,
                ),
                ("card text", t.fg, t.card_bg()),
                ("card float text", t.float_fg, t.card_bg()),
                ("card title", t.float_title_fg, t.card_bg()),
            ]);
        for (key, fg, bg) in pairs {
            let ratio = contrast(fg, bg);
            assert!(ratio >= TEXT_CONTRAST, "{name}: {key} is {ratio:.2}:1");
        }
    }
}

#[test]
fn diagnostics_debug_and_brand_text_read_in_both_themes() {
    for (name, _) in FILES {
        let t = painted(name);
        let d = &t.debug;
        let brand = t.plugin_fg(PluginRole::Brand);
        let brand_dark = t.plugin_fg(PluginRole::BrandDark);
        let pairs = [
            ("diagnostic_error_fg on bg", t.diagnostic_error_fg, t.bg),
            (
                "diagnostic_error_fg on cursorline_bg",
                t.diagnostic_error_fg,
                t.cursorline_bg,
            ),
            (
                "diagnostic_error_fg on debug_stopped_bg",
                t.diagnostic_error_fg,
                d.stopped_bg,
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
            ("plugin_brand_fg on bg", brand, t.bg),
            ("plugin_brand_fg on float_bg", brand, t.float_bg),
            ("plugin_brand_dark_fg on bg", brand_dark, t.bg),
            ("plugin_brand_dark_fg on float_bg", brand_dark, t.float_bg),
            ("debug.stopped_fg on bg", d.stopped_fg, t.bg),
            (
                "debug.stopped_fg on debug.stopped_bg",
                d.stopped_fg,
                d.stopped_bg,
            ),
            (
                "debug.stopped_fg on statusline_bg",
                d.stopped_fg,
                t.statusline_bg,
            ),
            ("fg on debug.stopped_bg", t.fg, d.stopped_bg),
            ("indent_scope_fg on bg", t.indent_scope_fg, t.bg),
        ];
        for (key, fg, bg) in pairs {
            let ratio = contrast(fg, bg);
            assert!(ratio >= TEXT_CONTRAST, "{name}: {key} is {ratio:.2}:1");
        }
        let debug_fgs = [
            ("debug.breakpoint", d.breakpoint),
            ("debug.condition", d.condition),
            ("debug.log", d.log),
            ("debug.value", d.value),
            ("debug.changed", d.changed),
            ("debug.faint", d.faint),
        ];
        let debug_bgs = [
            ("bg", t.bg),
            ("cursorline_bg", t.cursorline_bg),
            ("visual_bg", t.visual_bg),
            ("float_bg", t.float_bg),
        ];
        for (fg_name, fg) in debug_fgs {
            for (bg_name, bg) in debug_bgs {
                let ratio = contrast(fg, bg);
                assert!(
                    ratio >= TEXT_CONTRAST,
                    "{name}: {fg_name} on {bg_name} is {ratio:.2}:1"
                );
            }
        }
    }
}

#[test]
fn ui_components_and_states_meet_nontext_contrast_in_both_themes() {
    for (name, _) in FILES {
        let t = painted(name);
        let block_bg = t.block_bg();
        let folder_icon = t.file_icons.folder.unwrap_or(t.statusline_mode_bg);
        let pairs = [
            (
                "diagnostic_error_fg bar on block_bg",
                t.diagnostic_error_fg,
                block_bg,
            ),
            ("visual_bg on bg", t.visual_bg, t.bg),
            ("debug.stopped_bg on bg", t.debug.stopped_bg, t.bg),
            ("indent_guide_fg on bg", t.indent_guide_fg, t.bg),
            ("indent_scope_fg on bg", t.indent_scope_fg, t.bg),
            (
                "indent_scope_fg on map.node_bg",
                t.indent_scope_fg,
                t.map.node_bg,
            ),
            (
                "indent_scope_fg on map.selected_bg",
                t.indent_scope_fg,
                t.map.selected_bg,
            ),
            ("map.waiting_bg on bg", t.map.waiting_bg.unwrap(), t.bg),
            ("map.accepted_bg on bg", t.map.accepted_bg.unwrap(), t.bg),
            ("map.rejected_bg on bg", t.map.rejected_bg.unwrap(), t.bg),
            (
                "dialog_selected_bg on block_bg",
                t.dialog_selected_bg,
                block_bg,
            ),
            (
                "dialog_selected_bg on float_bg",
                t.dialog_selected_bg,
                t.float_bg,
            ),
            (
                "tabline.hover_bg on tabline.bg",
                t.tabline.hover_bg,
                t.tabline.bg,
            ),
            (
                "chat_selected_bg on chat_panel_bg",
                t.chat_selected_bg(),
                t.chat_panel_bg(),
            ),
            (
                "chat_selected_bg on float_bg",
                t.chat_selected_bg(),
                t.float_bg,
            ),
            ("chat_selected_bg on bg", t.chat_selected_bg(), t.bg),
            ("card_bg on block_bg", t.card_bg(), block_bg),
            ("folder icon on block_bg", folder_icon, block_bg),
            ("divider_fg on bg", t.divider_fg, t.bg),
            ("float_border_fg on bg", t.float_border_fg, t.bg),
            ("float_border_fg on block_bg", t.float_border_fg, block_bg),
        ];
        for (key, a, b) in pairs {
            let ratio = contrast(a, b);
            assert!(ratio >= NON_TEXT_CONTRAST, "{name}: {key} is {ratio:.2}:1");
        }
    }
}

/// Regression: the tab under the mouse had the background of the bar.
#[test]
fn the_tab_under_the_mouse_is_a_block_in_the_color_of_a_chosen_row() {
    for (name, _) in FILES {
        let t = painted(name);
        assert_eq!(t.tabline.hover_bg, t.dialog_selected_bg, "{name}");
        assert_ne!(t.tabline.hover_bg, t.tabline.fill_bg, "{name}");
        assert_ne!(t.tabline.hover_bg, t.tabline.active_bg, "{name}");
    }
}

#[test]
fn code_reads_on_every_background_of_both_themes() {
    for (name, text) in FILES {
        let t = painted(name);
        let grounds = [
            t.bg,
            t.cursorline_bg,
            t.visual_bg,
            t.debug.stopped_bg,
            t.diff.add_bg,
            t.diff.delete_bg,
        ]
        .into_iter()
        .chain([t.diff.change_bg, t.diff.text_bg]);
        let file: ThemeFile = toml::from_str(text).unwrap();
        for ground in grounds {
            for (group, color) in file.syntax.as_ref().unwrap() {
                let ratio = contrast(super::super::parse_color(color, "syntax").unwrap(), ground);
                assert!(
                    ratio >= TEXT_CONTRAST,
                    "{name}: {group} on {ground:?} is {ratio:.2}:1"
                );
            }
        }
    }
}

/// A theme that somebody already has keeps its look (decision 0139).
#[test]
fn themes_of_the_user_stay_as_they_were() {
    let dir = tempdir().unwrap();
    fs::write(dir.path().join("mine.toml"), "fg = \"#123456\"\n").unwrap();
    let mut expected = builtin_catppuccin_mocha(true);
    expected.fg = Color::Rgb(0x12, 0x34, 0x56);
    assert_eq!(load_theme("mine", dir.path(), None).unwrap(), expected);

    // A file with the name of a built-in theme comes first.
    fs::write(dir.path().join("ruvi-dark.toml"), "fg = \"#123456\"\n").unwrap();
    assert_eq!(load_theme(RUVI_DARK, dir.path(), None).unwrap(), expected);
}

#[test]
fn a_file_that_inherits_a_painted_theme_keeps_its_background() {
    let dir = tempdir().unwrap();
    fs::write(dir.path().join("a.toml"), "inherits = \"ruvi-light\"\n").unwrap();
    assert_eq!(load_theme("a", dir.path(), None), Ok(painted(RUVI_LIGHT)));

    let see_through = "inherits = \"ruvi-light\"\ntransparent_background = true\n";
    fs::write(dir.path().join("b.toml"), see_through).unwrap();
    let theme = load_theme("b", dir.path(), None).unwrap();
    assert_eq!(theme.bg, Color::Reset);
}

/// Why: their grays were chosen by hand, and read in every box as they are.
#[test]
fn the_grays_of_ruvis_own_themes_stay_as_they_are() {
    for name in [RUVI_DARK, RUVI_LIGHT] {
        let theme = painted(name);
        let muted = theme.plugin_fg(ruvi_tui::ui::PluginRole::Muted);
        for bg in [theme.block_bg(), theme.float_bg, theme.chat_panel_bg()] {
            assert_eq!(theme.muted_on(bg), muted, "{name}");
            assert_eq!(theme.readable(theme.gutter_fg, bg), theme.gutter_fg);
        }
    }
}
