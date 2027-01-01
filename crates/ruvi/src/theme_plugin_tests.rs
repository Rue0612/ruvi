//! Plugin colors follow any theme (decision 0033).

use ruvi_tui::ui::{Color, PluginRole, UiTheme};
use tempfile::tempdir;

use super::super::{builtin_catppuccin_mocha, load_theme, load_theme_reporting};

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

fn load(files: &[(&str, &str)], name: &str) -> UiTheme {
    let dir = tempdir().unwrap();
    for (file, body) in files {
        std::fs::write(dir.path().join(format!("{file}.toml")), body).unwrap();
    }
    load_theme(name, dir.path(), Some(true)).unwrap()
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
    assert_eq!(
        theme.plugin_fg(PluginRole::Brand),
        Color::Rgb(226, 133, 254)
    );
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

/// The seven style keys of a `[plugin.<name>]` table, set to `color`, with
/// `prefix` before each key (`plugin_` for the shared keys).
fn all_roles(prefix: &str, color: &str) -> String {
    ["accent", "key", "muted", "ok", "warn", "error", "info"]
        .iter()
        .map(|role| format!("{prefix}{role}_fg = \"{color}\"\n"))
        .collect()
}

fn load_reporting(files: &[(&str, &str)], name: &str) -> (UiTheme, Option<String>) {
    let dir = tempdir().unwrap();
    for (file, body) in files {
        std::fs::write(dir.path().join(format!("{file}.toml")), body).unwrap();
    }
    load_theme_reporting(name, dir.path(), Some(true)).unwrap()
}

/// A complete `[plugin.<name>]` table wins for that plugin only; a child
/// theme can complete its parent's table.
#[test]
fn complete_plugin_table_wins_for_its_plugin() {
    let parent = "[plugin.ruvi-harness]\naccent_fg = \"#111111\"\n";
    let rest = all_roles("", "#222222").replace("accent_fg = \"#222222\"\n", "");
    let child = format!("inherits = \"parent\"\n[plugin.ruvi-harness]\n{rest}");
    let (theme, warning) = load_reporting(&[("parent", parent), ("child", &child)], "child");
    assert_eq!(warning, None);
    let harness = theme.for_plugin("ruvi-harness");
    assert_eq!(
        harness.plugin_fg(PluginRole::Accent),
        Color::Rgb(0x11, 0x11, 0x11)
    );
    assert_eq!(
        harness.plugin_fg(PluginRole::Ok),
        Color::Rgb(0x22, 0x22, 0x22)
    );
    let other = theme.for_plugin("ruvi-home");
    assert_eq!(
        other.plugin_fg(PluginRole::Ok),
        theme.derived_plugin_fg(PluginRole::Ok)
    );
}

/// A table with only some style colors is ignored with a line that names
/// the theme, the plugin and the missing keys, logo colors included.
#[test]
fn incomplete_plugin_table_is_ignored_with_a_warning() {
    let body = "[plugin.ruvi-harness]\nok_fg = \"#222222\"\nbrand_fg = \"#333333\"\n";
    let (theme, warning) = load_reporting(&[("half", body)], "half");
    assert_eq!(
        warning.as_deref(),
        Some(
            "theme half: [plugin.ruvi-harness] lacks accent_fg, key_fg, muted_fg, warn_fg, \
             error_fg, info_fg, so the table is ignored"
        )
    );
    let harness = theme.for_plugin("ruvi-harness");
    assert_eq!(
        harness.plugin_fg(PluginRole::Ok),
        theme.derived_plugin_fg(PluginRole::Ok)
    );
    assert_eq!(
        harness.plugin_fg(PluginRole::Brand),
        builtin_catppuccin_mocha(true).plugin_fg(PluginRole::Brand)
    );
}

/// The shared `plugin_*` keys follow the same rule: all seven are used,
/// only some are ignored with a warning.
#[test]
fn shared_keys_are_used_whole_or_ignored() {
    let full = all_roles("plugin_", "#444444");
    let (theme, warning) = load_reporting(&[("full", &full)], "full");
    assert_eq!(warning, None);
    assert_eq!(
        theme.plugin_fg(PluginRole::Warn),
        Color::Rgb(0x44, 0x44, 0x44)
    );
    let (theme, warning) = load_reporting(&[("half", "plugin_ok_fg = \"#444444\"\n")], "half");
    assert!(
        warning
            .unwrap()
            .contains("plugin_* keys lack plugin_accent_fg"),
        "names the shared keys"
    );
    assert_eq!(
        theme.plugin_fg(PluginRole::Ok),
        theme.derived_plugin_fg(PluginRole::Ok)
    );
}

/// The logo colors are optional: setting only them gives no warning.
#[test]
fn logo_colors_alone_need_no_style_colors() {
    let body = "plugin_brand_fg = \"#555555\"\n[plugin.ruvi-home]\nbrand_dark_fg = \"#666666\"\n";
    let (theme, warning) = load_reporting(&[("logo", body)], "logo");
    assert_eq!(warning, None);
    assert_eq!(
        theme.plugin_fg(PluginRole::Brand),
        Color::Rgb(0x55, 0x55, 0x55)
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
    assert!(load_theme("bad", dir.path(), Some(true)).is_err());
}
