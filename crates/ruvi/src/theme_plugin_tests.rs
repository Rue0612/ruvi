//! Plugin colors follow any theme (decision 0033).

use ruvi_tui::ui::{Color, PluginRole};
use tempfile::tempdir;

use super::super::{builtin_catppuccin_mocha, load_theme};

/// A light theme that sets only general colors and knows no plugin.
const LIGHT: &str = r##"
transparent_background = false
fg = "#4C4F69"
bg = "#EFF1F5"
sign_fg = "#8C8FA1"
diagnostic_warn_fg = "#DF8E1D"
diagnostic_error_fg = "#D20F39"

[syntax]
keyword = "#8839EF"
number = "#FE640B"
string = "#40A02B"
function = "#1E66F5"
"##;

fn load(files: &[(&str, &str)], name: &str) -> ruvi_tui::ui::UiTheme {
    let dir = tempdir().unwrap();
    for (file, body) in files {
        std::fs::write(dir.path().join(format!("{file}.toml")), body).unwrap();
    }
    load_theme(name, dir.path(), true).unwrap()
}

/// Built-in Mocha sets only the brand roles; derived, the others are its
/// old colors.
#[test]
fn mocha_keeps_its_plugin_colors_when_derived() {
    let theme = builtin_catppuccin_mocha(true);
    let expected = [
        (PluginRole::Accent, Color::Rgb(203, 166, 247)),
        (PluginRole::Key, Color::Rgb(250, 179, 135)),
        (PluginRole::Muted, Color::Rgb(127, 132, 156)),
        (PluginRole::Ok, Color::Rgb(166, 227, 161)),
        (PluginRole::Warn, Color::Rgb(249, 226, 175)),
        (PluginRole::Error, Color::Rgb(243, 139, 168)),
        (PluginRole::Info, Color::Rgb(137, 180, 250)),
    ];
    assert_eq!(theme.plugin_fg(PluginRole::Brand), Color::Rgb(226, 98, 42));
    for (role, color) in expected {
        assert_eq!(theme.plugin.get(role), None, "{role:?} is set");
        assert_eq!(theme.plugin_fg(role), color, "{role:?}");
    }
}

/// A theme that doesn't know plugins gets plugin colors from its own
/// general colors, not Mocha's.
#[test]
fn theme_without_plugin_keys_derives_them() {
    let theme = load(&[("light", LIGHT)], "light");
    assert_eq!(
        theme.plugin_fg(PluginRole::Accent),
        Color::Rgb(0x88, 0x39, 0xEF)
    );
    assert_eq!(
        theme.plugin_fg(PluginRole::Key),
        Color::Rgb(0xFE, 0x64, 0x0B)
    );
    assert_eq!(
        theme.plugin_fg(PluginRole::Muted),
        Color::Rgb(0x8C, 0x8F, 0xA1)
    );
    assert_eq!(
        theme.plugin_fg(PluginRole::Ok),
        Color::Rgb(0x40, 0xA0, 0x2B)
    );
    assert_eq!(
        theme.plugin_fg(PluginRole::Warn),
        Color::Rgb(0xDF, 0x8E, 0x1D)
    );
    assert_eq!(
        theme.plugin_fg(PluginRole::Error),
        Color::Rgb(0xD2, 0x0F, 0x39)
    );
    assert_eq!(
        theme.plugin_fg(PluginRole::Info),
        Color::Rgb(0x1E, 0x66, 0xF5)
    );
}

/// A shared role a parent sets is kept by a child; `[plugin.<name>]` wins
/// for that plugin only.
#[test]
fn shared_roles_inherit_and_plugin_tables_win() {
    let parent = "plugin_accent_fg = \"#111111\"\n[plugin.ruvi-harness]\nok_fg = \"#222222\"\n";
    let child = "inherits = \"parent\"\n[plugin.ruvi-harness]\naccent_fg = \"#333333\"\n";
    let theme = load(&[("parent", parent), ("child", child)], "child");
    assert_eq!(
        theme.plugin_fg(PluginRole::Accent),
        Color::Rgb(0x11, 0x11, 0x11)
    );
    let harness = theme.for_plugin("ruvi-harness");
    assert_eq!(
        harness.plugin_fg(PluginRole::Accent),
        Color::Rgb(0x33, 0x33, 0x33)
    );
    assert_eq!(
        harness.plugin_fg(PluginRole::Ok),
        Color::Rgb(0x22, 0x22, 0x22)
    );
    let other = theme.for_plugin("ruvi-home");
    assert_eq!(
        other.plugin_fg(PluginRole::Accent),
        Color::Rgb(0x11, 0x11, 0x11)
    );
    assert_eq!(
        other.plugin_fg(PluginRole::Ok),
        theme.derived_plugin_fg(PluginRole::Ok)
    );
}

#[test]
fn unknown_role_in_a_plugin_table_is_an_error() {
    let dir = tempdir().unwrap();
    std::fs::write(
        dir.path().join("bad.toml"),
        "[plugin.x]\nnope_fg = \"#000000\"\n",
    )
    .unwrap();
    assert!(load_theme("bad", dir.path(), true).is_err());
}
