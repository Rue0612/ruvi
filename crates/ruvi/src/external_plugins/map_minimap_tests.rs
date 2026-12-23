//! Tests of which minimaps show and what heads them.

use super::{MinimapOptions, MinimapScope, scopes};
use crate::config::{DefaultMinimap, RuviConfig};

/// One minimap by default; a second only when allowed and inside a group,
/// where the two maps differ.
#[test]
fn scopes_follow_max_minimaps_and_the_level() {
    use MinimapScope::{CurrentLevel, WholeMap};
    assert_eq!(scopes(CurrentLevel, 0, true), []);
    assert_eq!(scopes(CurrentLevel, 1, true), [CurrentLevel]);
    assert_eq!(scopes(WholeMap, 2, true), [WholeMap, CurrentLevel]);
    assert_eq!(scopes(WholeMap, 2, false), [WholeMap]);
}

/// `default_minimap` and `max_minimaps` reach the map tab.
#[test]
fn options_come_from_config() {
    let mut config = RuviConfig::default();
    assert_eq!(MinimapOptions::of(&config), MinimapOptions::default());
    config.default_minimap = DefaultMinimap::WholeMap;
    config.max_minimaps = 2;
    let options = MinimapOptions::of(&config);
    assert_eq!(options.first, MinimapScope::WholeMap);
    assert_eq!(options.max, 2);
}

/// `config.toml` takes the documented names.
#[test]
fn config_reads_the_minimap_options() {
    let config: RuviConfig =
        toml::from_str("default_minimap = \"whole_map\"\nmax_minimaps = 0\n").unwrap();
    assert_eq!(config.default_minimap, DefaultMinimap::WholeMap);
    assert_eq!(config.max_minimaps, 0);
    assert!(toml::from_str::<RuviConfig>("default_minimap = \"level\"\n").is_err());
}
