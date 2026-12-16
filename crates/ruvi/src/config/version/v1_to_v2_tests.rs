//! Migrator 1 to 2 on sample version 1 files: each sample must turn into its
//! `.expected.toml` byte for byte (comments, order and the plugins' own keys
//! included), and the result must load as the plugins the old file declared.

use toml_edit::DocumentMut;

use super::migrate;
use crate::config::RuviConfig;
use crate::config::version::{CURRENT_CONFIG_VERSION, Upgrade, plan};

/// The `[[plugin]]` array form, with comments and a plugin `config` table.
const ARRAY: &str = include_str!("samples/v1-plugin-array.toml");
const ARRAY_EXPECTED: &str = include_str!("samples/v1-plugin-array.expected.toml");
/// The `[plugins]` form: host settings and `[plugins.<name>]` tables.
const TABLE: &str = include_str!("samples/v1-plugins-table.toml");
const TABLE_EXPECTED: &str = include_str!("samples/v1-plugins-table.expected.toml");
/// A version 1 file that already uses the version 2 plugin forms.
const CURRENT_FORMS: &str = include_str!("samples/v1-current-forms.toml");
const CURRENT_FORMS_EXPECTED: &str = include_str!("samples/v1-current-forms.expected.toml");

/// Runs the whole upgrade of `raw` and returns the migrated text.
fn migrated(raw: &str) -> String {
    match plan(raw) {
        Upgrade::Migrated { from, text } => {
            assert_eq!(from, 1);
            text
        }
        other => panic!("expected a migration, got {other:?}"),
    }
}

/// The reason the migrator gives for `raw`.
fn refusal(raw: &str) -> String {
    let mut doc: DocumentMut = raw.parse().unwrap();
    migrate(&mut doc).expect_err("the migrator refuses this file")
}

#[test]
fn plugin_array_becomes_plugin_tables() {
    let text = migrated(ARRAY);
    assert_eq!(text, ARRAY_EXPECTED);
    let cfg: RuviConfig = toml::from_str(&text).unwrap();
    assert_eq!(cfg.config_version, CURRENT_CONFIG_VERSION);
    assert_eq!(cfg.scrolloff, 8);
    let names: Vec<_> = cfg.plugin_specs().into_iter().map(|p| p.name).collect();
    assert_eq!(names, ["ruvi-harness", "ruvi-home"]);
    let home = &cfg.plugin["ruvi-home"];
    assert!(home.name.is_empty(), "the header names it now");
    assert_eq!(
        home.config["name"].as_str(),
        Some("kept: a plugin's own keys are not Ruvi's")
    );
}

#[test]
fn plugins_table_splits_into_plugin_and_plugin_host() {
    let text = migrated(TABLE);
    assert_eq!(text, TABLE_EXPECTED);
    let cfg: RuviConfig = toml::from_str(&text).unwrap();
    assert_eq!(cfg.plugin_host.max_restarts, 2);
    assert_eq!(cfg.home, "ruvi-home");
    let home = &cfg.plugin["ruvi-home"];
    assert_eq!(home.url, "https://github.com/Rue0612/ruvi-home");
    assert_eq!(
        home.config["name"].as_str(),
        Some("kept: a plugin's own keys are not Ruvi's")
    );
}

/// The file most likely to exist: version 1 only because it predates the
/// key. Only the version changes, in place and keeping its comment.
#[test]
fn current_forms_only_get_the_new_version() {
    assert_eq!(migrated(CURRENT_FORMS), CURRENT_FORMS_EXPECTED);
}

#[test]
fn an_entry_without_a_name_is_refused() {
    let reason = refusal("[[plugin]]\nurl = \"https://example.com/p\"\n");
    assert!(reason.contains("no `name`"), "{reason}");
}

#[test]
fn two_entries_with_one_name_are_refused() {
    let raw = "[[plugin]]\nname = \"p\"\nurl = \"a\"\n[[plugin]]\nname = \"p\"\nurl = \"b\"\n";
    assert!(refusal(raw).contains("named `p`"));
}

#[test]
fn a_plugin_in_both_forms_is_refused() {
    let raw = "[plugin.p]\nurl = \"a\"\n[plugins.p]\nurl = \"b\"\n";
    assert!(refusal(raw).contains("both as [plugins.p] and as [plugin.p]"));
}

#[test]
fn a_host_setting_in_both_tables_is_refused() {
    let raw = "[plugins]\nmax_restarts = 1\n[plugin_host]\nmax_restarts = 2\n";
    assert!(refusal(raw).contains("`max_restarts` is set both"));
}

/// Host settings join an existing `[plugin_host]` instead of a second one.
#[test]
fn host_settings_join_an_existing_plugin_host() {
    let raw = "[plugin_host]\nmax_restarts = 1\n[plugins]\nbackoff_ms = 7\n";
    let cfg: RuviConfig = toml::from_str(&migrated(raw)).unwrap();
    assert_eq!(cfg.plugin_host.max_restarts, 1);
    assert_eq!(cfg.plugin_host.backoff_ms, 7);
}

/// A refused migration leaves the file to be read as it is, with a message.
#[test]
fn a_refusal_is_reported_as_stuck() {
    let Upgrade::Stuck(message) = plan("[[plugin]]\nurl = \"x\"\n") else {
        panic!("expected Stuck");
    };
    assert!(
        message.starts_with("config.toml: cannot migrate from config_version 1:"),
        "{message}"
    );
    assert!(message.contains("fix it by hand"), "{message}");
}
