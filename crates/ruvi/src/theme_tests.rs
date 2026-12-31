use ruvi_core::highlight::HighlightGroup;
use ruvi_tui::ui::{CellModifiers, PluginRole};
use tempfile::tempdir;

use super::*;

#[test]
fn builtin_catppuccin_mocha_respects_transparent_background() {
    let transparent = builtin_catppuccin_mocha(true);
    assert_eq!(transparent.bg, Color::Reset);
    assert_eq!(transparent.cmdline_bg, Color::Reset);

    let opaque = builtin_catppuccin_mocha(false);
    assert_eq!(opaque.bg, Color::Rgb(0x1E, 0x1E, 0x2E));
    assert_eq!(opaque.cmdline_bg, Color::Rgb(0x1E, 0x1E, 0x2E));
    assert_eq!(opaque.fg, transparent.fg);
}

#[test]
fn resolves_inherits_chain_from_toml() {
    let dir = tempdir().unwrap();
    fs::write(
        dir.path().join("base.toml"),
        r##"
inherits = "catppuccin-mocha"
fg = "#ECEFF4"
statusline_mode_bg = "#A3BE8C"
"##,
    )
    .unwrap();
    fs::write(
        dir.path().join("child.toml"),
        r##"
inherits = "base"
cursorline_bg = "#2E3440"
"##,
    )
    .unwrap();

    let theme = load_theme("child", dir.path(), Some(true)).unwrap();
    assert_eq!(theme.fg, Color::Rgb(0xEC, 0xEF, 0xF4));
    assert_eq!(theme.statusline_mode_bg, Color::Rgb(0xA3, 0xBE, 0x8C));
    assert_eq!(theme.cursorline_bg, Color::Rgb(0x2E, 0x34, 0x40));
    assert_eq!(theme.bg, Color::Reset);
}

#[test]
fn detects_inheritance_cycles_without_recursing_infinitely() {
    let dir = tempdir().unwrap();
    fs::write(dir.path().join("a.toml"), "inherits = \"b\"\n").unwrap();
    fs::write(dir.path().join("b.toml"), "inherits = \"a\"\n").unwrap();

    let err = load_theme("a", dir.path(), Some(true)).unwrap_err();
    assert_eq!(
        err,
        ThemeError::CycleDetected(vec!["a".to_owned(), "b".to_owned(), "a".to_owned()])
    );

    // Graceful fallback never panics and surfaces a one-line warning
    let (theme, warning) = load_theme_or_default("a", dir.path(), Some(true));
    assert_eq!(theme, builtin_default(Some(true)));
    let warning = warning.expect("cycle fallback should return a warning");
    assert!(warning.contains(DEFAULT_THEME), "{warning}");
    assert!(!warning.contains('\n'), "{warning}");
}

#[test]
fn rejects_path_traversal_and_invalid_hex() {
    let dir = tempdir().unwrap();
    assert!(matches!(
        load_theme("../evil", dir.path(), Some(true)),
        Err(ThemeError::InvalidName(_))
    ));

    fs::write(dir.path().join("bad.toml"), "fg = \"#GGGGGG\"\n").unwrap();
    assert!(matches!(
        load_theme("bad", dir.path(), Some(true)),
        Err(ThemeError::InvalidColor { field: "fg", .. })
    ));
}

#[test]
fn loads_wave2a_extended_fields_and_preserves_m1_compatibility() {
    let dir = tempdir().unwrap();
    // M1-only theme file must still load cleanly with default Wave 2A palette fields.
    fs::write(
        dir.path().join("m1_only.toml"),
        r##"
inherits = "catppuccin-mocha"
fg = "#E0E0E0"
"##,
    )
    .unwrap();
    let m1 = load_theme("m1_only", dir.path(), Some(true)).unwrap();
    let defaults = builtin_catppuccin_mocha(true);
    assert_eq!(m1.fg, Color::Rgb(0xE0, 0xE0, 0xE0));
    assert_eq!(m1.visual_bg, defaults.visual_bg);
    assert_eq!(m1.divider_fg, defaults.divider_fg);
    assert_eq!(m1.tabline.bg, defaults.tabline.bg);
    assert_eq!(m1.tabline.fill_bg, defaults.tabline.fill_bg);
    assert_eq!(m1.diff.add_bg, defaults.diff.add_bg);

    // Extended Wave 2A fields override and inherit properly.
    fs::write(
        dir.path().join("wave2a.toml"),
        r##"
inherits = "m1_only"
visual_bg = "#112233"
divider_fg = "#223344"
tabline_fg = "#334455"
tabline_bg = "#445566"
tabline_active_fg = "#556677"
tabline_active_bg = "#667788"
statusline_inactive_fg = "#778899"
statusline_inactive_bg = "#8899AA"
diff_add_bg = "#102010"
diff_delete_bg = "#201010"
diff_change_bg = "#101020"
diff_text_bg = "#303050"
"##,
    )
    .unwrap();
    let ext = load_theme("wave2a", dir.path(), Some(true)).unwrap();
    assert_eq!(ext.fg, Color::Rgb(0xE0, 0xE0, 0xE0));
    assert_eq!(ext.visual_bg, Color::Rgb(0x11, 0x22, 0x33));
    assert_eq!(ext.divider_fg, Color::Rgb(0x22, 0x33, 0x44));
    assert_eq!(ext.tabline.fg, Color::Rgb(0x33, 0x44, 0x55));
    assert_eq!(ext.tabline.bg, Color::Rgb(0x44, 0x55, 0x66));
    assert_eq!(ext.tabline.active_fg, Color::Rgb(0x55, 0x66, 0x77));
    assert_eq!(ext.tabline.active_bg, Color::Rgb(0x66, 0x77, 0x88));
    assert_eq!(ext.statusline_inactive_fg, Color::Rgb(0x77, 0x88, 0x99));
    assert_eq!(ext.statusline_inactive_bg, Color::Rgb(0x88, 0x99, 0xAA));
    assert_eq!(ext.diff.add_bg, Color::Rgb(0x10, 0x20, 0x10));
    assert_eq!(ext.diff.delete_bg, Color::Rgb(0x20, 0x10, 0x10));
    assert_eq!(ext.diff.change_bg, Color::Rgb(0x10, 0x10, 0x20));
    assert_eq!(ext.diff.text_bg, Color::Rgb(0x30, 0x30, 0x50));

    fs::write(
        dir.path().join("bad_diff.toml"),
        "diff_add_bg = \"not-hex\"\n",
    )
    .unwrap();
    assert!(matches!(
        load_theme("bad_diff", dir.path(), Some(true)),
        Err(ThemeError::InvalidColor {
            field: "diff_add_bg",
            ..
        })
    ));
}

#[test]
fn syntax_table_overrides_groups() {
    let mut theme = builtin_catppuccin_mocha(true);
    let file: ThemeFile = toml::from_str(
        "[syntax]\nkeyword = \"#010203\"\ncomment = \"#0A0B0C\"\nstring = \"none\"\n",
    )
    .unwrap();
    apply_theme_file(&mut theme, &file).unwrap();
    assert_eq!(
        theme.syntax.get(HighlightGroup::Keyword).unwrap().fg,
        Some(Color::Rgb(1, 2, 3))
    );
    // Overriding the color keeps the group's modifiers (comments stay italic).
    let comment = theme.syntax.get(HighlightGroup::Comment).unwrap();
    assert_eq!(comment.fg, Some(Color::Rgb(10, 11, 12)));
    assert_eq!(comment.modifiers, CellModifiers::ITALIC);
    assert_eq!(theme.syntax.get(HighlightGroup::String), None);

    let bad: ThemeFile = toml::from_str("[syntax]\nnot_a_group = \"#000000\"\n").unwrap();
    assert_eq!(
        apply_theme_file(&mut theme, &bad),
        Err(ThemeError::UnknownSyntaxGroup("not_a_group".into()))
    );
}

#[test]
fn file_icons_table_overrides_kinds() {
    let mut theme = builtin_catppuccin_mocha(true);
    let default_md = theme.file_icons.get(FileIconKind::Markdown);
    let file: ThemeFile = toml::from_str("[file_icons]\nrust = \"#010203\"\n").unwrap();
    apply_theme_file(&mut theme, &file).unwrap();
    assert_eq!(
        theme.file_icons.get(FileIconKind::Rust),
        Color::Rgb(1, 2, 3)
    );
    assert_eq!(theme.file_icons.get(FileIconKind::Markdown), default_md);
    assert_eq!(theme.file_icons.folder, None);

    let folder: ThemeFile = toml::from_str("[file_icons]\nfolder = \"#FFFFFF\"\n").unwrap();
    apply_theme_file(&mut theme, &folder).unwrap();
    assert_eq!(theme.file_icons.folder, Some(Color::Rgb(255, 255, 255)));

    let bad: ThemeFile = toml::from_str("[file_icons]\nnope = \"#000000\"\n").unwrap();
    assert_eq!(
        apply_theme_file(&mut theme, &bad),
        Err(ThemeError::UnknownFileIconKind("nope".into()))
    );
}

#[test]
fn plugin_brand_colors_come_from_the_theme_file() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(
        dir.path().join("brand.toml"),
        "plugin_brand_fg = \"#D4571F\"\nplugin_brand_dark_fg = \"#9C3A12\"\n",
    )
    .unwrap();
    let theme = load_theme("brand", dir.path(), Some(true)).unwrap();
    assert_eq!(
        theme.plugin_fg(PluginRole::Brand),
        Color::Rgb(0xD4, 0x57, 0x1F)
    );
    assert_eq!(
        theme.plugin_fg(PluginRole::BrandDark),
        Color::Rgb(0x9C, 0x3A, 0x12)
    );
    let builtin = builtin_catppuccin_mocha(true);
    assert_ne!(
        builtin.plugin_fg(PluginRole::Brand),
        builtin.plugin_fg(PluginRole::BrandDark)
    );
}

/// Why: a light theme from before `word_bg` must not get a dark box in it.
#[test]
fn the_word_color_follows_the_selection_of_a_theme_that_does_not_name_it() {
    let builtin = builtin_catppuccin_mocha(true);
    assert_eq!(builtin.word_bg, builtin.visual_bg);
    let dir = tempfile::tempdir().unwrap();
    let load = |text: &str| {
        fs::write(dir.path().join("mine.toml"), text).unwrap();
        load_theme("mine", dir.path(), Some(true)).unwrap()
    };
    let light = Color::Rgb(0xAC, 0xB0, 0xBE);
    assert_eq!(load("visual_bg = \"#ACB0BE\"").word_bg, light);
    let both = load("visual_bg = \"#112233\"\nword_bg = \"#ACB0BE\"");
    assert_eq!(both.word_bg, light);
}

/// The built-in map colors are general colors of the same theme, so a theme
/// that sets those general colors but no `map_*` key draws the map in its
/// own colors; a `map_*` key it sets wins.
#[test]
fn map_colors_follow_a_theme_that_does_not_name_them() {
    let builtin = builtin_catppuccin_mocha(true);
    assert_eq!(builtin.map.node_bg, builtin.cursorline_bg);
    assert_eq!(builtin.map.selected_bg, builtin.visual_bg);
    assert_eq!(builtin.map.selected_fg, builtin.float_title_fg);
    assert_eq!(builtin.map.group_fg, builtin.diagnostic_hint_fg);
    assert_eq!(builtin.map.link_fg, builtin.gutter_fg);

    let dir = tempfile::tempdir().unwrap();
    fs::write(
        dir.path().join("light.toml"),
        "cursorline_bg = \"#E6E9EF\"\nvisual_bg = \"#ACB0BE\"\n\
         float_border_fg = \"#1E66F5\"\nmap_link_fg = \"#9CA0B0\"\n",
    )
    .unwrap();
    let theme = load_theme("light", dir.path(), Some(true)).unwrap();
    assert_eq!(theme.map.node_bg, Color::Rgb(0xE6, 0xE9, 0xEF));
    assert_eq!(theme.map.selected_bg, Color::Rgb(0xAC, 0xB0, 0xBE));
    assert_eq!(theme.map.selected_fg, Color::Rgb(0x1E, 0x66, 0xF5));
    assert_eq!(
        theme.map.group_fg, builtin.map.group_fg,
        "not set: inherited"
    );
    assert_eq!(theme.map.link_fg, Color::Rgb(0x9C, 0xA0, 0xB0));
}

#[test]
fn a_theme_draws_cards_as_blocks_and_fills_the_one_that_waits() {
    let dir = tempfile::tempdir().unwrap();
    let write = |name: &str, text: &str| fs::write(dir.path().join(name), text).unwrap();
    write(
        "solid.toml",
        "map_blocks = true\nmap_waiting_bg = \"#FEB100\"\nmap_rejected_bg = \"#B43C45\"\n",
    );
    write(
        "child.toml",
        "inherits = \"solid\"\nplugin_warn_fg = \"#00D878\"\n",
    );
    write("plain.toml", "inherits = \"solid\"\nmap_blocks = false\n");
    let map = |name: &str| load_theme(name, dir.path(), Some(true)).unwrap().map;
    assert!(!builtin_catppuccin_mocha(true).map.blocks);
    assert!(map("solid").blocks);
    assert_eq!(map("solid").waiting_bg, Some(Color::Rgb(0xFE, 0xB1, 0x00)));
    assert!(map("child").blocks, "inherited");
    assert_eq!(map("child").waiting_bg, None, "follows its own warnings");
    let wine = Some(Color::Rgb(0xB4, 0x3C, 0x45));
    assert_eq!(map("child").rejected_bg, wine, "inherited");
    assert_eq!(map("child").accepted_bg, None);
    assert!(!map("plain").blocks);
}

#[test]
fn builtin_high_contrast_loads_without_theme_file_and_supports_inherits() {
    let dir = tempdir().unwrap();
    let transparent = load_theme("high-contrast", dir.path(), Some(true)).unwrap();
    assert_eq!(transparent, builtin_high_contrast(true));
    assert_eq!(transparent.bg, Color::Reset);
    assert_eq!(transparent.cmdline_bg, Color::Reset);
    assert_eq!(transparent.fg, Color::Rgb(255, 255, 255));

    let opaque = load_theme("high-contrast", dir.path(), Some(false)).unwrap();
    assert_eq!(opaque, builtin_high_contrast(false));
    assert_eq!(opaque.bg, Color::Rgb(0, 0, 0));
    assert_eq!(opaque.cmdline_bg, Color::Rgb(0, 0, 0));

    fs::write(
        dir.path().join("custom_hc.toml"),
        "inherits = \"high-contrast\"\nfloat_border_fg = \"#00FF00\"\n",
    )
    .unwrap();
    let child = load_theme("custom_hc", dir.path(), Some(false)).unwrap();
    assert_eq!(child.bg, Color::Rgb(0, 0, 0));
    assert_eq!(child.fg, Color::Rgb(255, 255, 255));
    assert_eq!(child.float_border_fg, Color::Rgb(0, 255, 0));
}

/// Why: a parent's text was chosen for the parent's background.
#[test]
fn the_selected_row_has_a_text_color_only_when_its_theme_names_it() {
    let dir = tempfile::tempdir().unwrap();
    let load = |name: &str, text: &str| {
        fs::write(dir.path().join(format!("{name}.toml")), text).unwrap();
        load_theme(name, dir.path(), Some(true)).map(|theme| theme.boxes.selected_fg)
    };
    let block = "dialog_selected_bg = \"#AEA798\"\ndialog_selected_fg = \"#151515\"";
    let night = Some(Color::Rgb(0x15, 0x15, 0x15));
    assert_eq!(load("block", block).unwrap(), night);
    let child = |rest: &str| format!("inherits = \"block\"\n{rest}");
    assert_eq!(load("same", &child("")).unwrap(), night);
    let other = child("dialog_selected_bg = \"#003634\"");
    assert_eq!(load("other", &other).unwrap(), None);
    assert!(load("wrong", "dialog_selected_fg = \"sand\"").is_err());
}

/// Why: a color picked for one background can be unreadable on another.
#[test]
fn a_color_of_the_boxes_goes_with_the_general_color_it_was_picked_for() {
    let dir = tempfile::tempdir().unwrap();
    let load = |name: &str, text: &str| {
        fs::write(dir.path().join(format!("{name}.toml")), text).unwrap();
        load_theme(name, dir.path(), Some(true)).unwrap()
    };
    let parent = load(
        "parent",
        "dialog_bg = \"#FFFFFF\"\ndialog_match_fg = \"#9A01A7\"\n\
         transcript_panel_bg = \"#232323\"\ntranscript_selected_bg = \"#AEA798\"\n\
         transcript_selected_fg = \"#151515\"",
    );
    let found = |theme: &UiTheme| {
        let chat = theme.transcript.selected_fg;
        (theme.boxes.bg, theme.boxes.match_fg, chat)
    };
    let white = Some(Color::Rgb(0xFF, 0xFF, 0xFF));
    let purple = Some(Color::Rgb(0x9A, 0x01, 0xA7));
    let night = Some(Color::Rgb(0x15, 0x15, 0x15));
    assert_eq!(found(&parent), (white, purple, night));
    assert_eq!(found(&UiTheme::default()), (None, None, None));

    let child =
        |name: &str, line: &str| found(&load(name, &format!("inherits = \"parent\"\n{line}")));
    assert_eq!(child("same", ""), (white, purple, night));
    let floats = child("floats", "float_bg = \"#102030\"");
    assert_eq!(floats, (None, None, night));
    let mode = child("mode", "statusline_mode_bg = \"#102030\"");
    assert_eq!(mode, (white, None, night));
    let chat = child("chat", "transcript_selected_bg = \"#102030\"");
    assert_eq!(chat, (white, purple, None));
}
