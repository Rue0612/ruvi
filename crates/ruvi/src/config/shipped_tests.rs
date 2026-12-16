use std::fs;

use ruvi_core::plugin_api::Capability;
use tempfile::tempdir;

use super::{SHIPPED_CONFIG, shipped_config, write_if_missing};
use crate::config::RuviConfig;

#[test]
fn the_shipped_config_parses_and_lists_the_home_plugin_explicitly() {
    let parsed: RuviConfig = toml::from_str(SHIPPED_CONFIG).expect("shipped config parses");
    assert_eq!(parsed, shipped_config());
    assert_eq!(parsed.home, "ruvi-home");
    assert!(
        parsed.removed_plugins.is_none(),
        "the shipped config uses [plugin.<name>]"
    );
    let home_specs = parsed.plugin_specs();
    let home = home_specs
        .iter()
        .find(|p| p.name == parsed.home)
        .expect("the home plugin has its own [plugin.ruvi-home] entry");
    assert!(home.validate().is_ok(), "{:?}", home.validate());
    assert_eq!(home.url, "https://github.com/Rue0612/ruvi-home");
    assert!(home.version.is_some() && home.rev.is_none());
    assert_eq!(home.allow, vec![Capability::Ui]);
}

#[test]
fn the_shipped_config_changes_nothing_else() {
    let shipped = shipped_config();
    let only_home = RuviConfig {
        home: shipped.home.clone(),
        plugin: shipped.plugin.clone(),
        ..RuviConfig::default()
    };
    assert_eq!(shipped, only_home);
    assert_eq!(RuviConfig::default().home, "");
}

#[test]
fn write_if_missing_writes_once_and_never_replaces_a_file() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("ruvi").join("config.toml");
    assert!(write_if_missing(&path).unwrap());
    assert_eq!(fs::read_to_string(&path).unwrap(), SHIPPED_CONFIG);
    fs::write(&path, "number = false\n").unwrap();
    assert!(!write_if_missing(&path).unwrap());
    assert_eq!(fs::read_to_string(&path).unwrap(), "number = false\n");
}
