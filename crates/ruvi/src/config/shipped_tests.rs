use std::fs;

use ruvi_core::plugin_api::Capability;
use ruvi_core::sandbox::Unsandboxed;
use tempfile::tempdir;

use super::{
    SHIPPED_CONFIG, enable_unsandboxed_home, shipped_config, shipped_config_for,
    shipped_config_text, shipped_config_text_for, unsandboxed_home_config_text, write_if_missing,
};
use crate::config::RuviConfig;

#[test]
fn the_shipped_config_parses_and_lists_the_home_plugin_explicitly() {
    let parsed: RuviConfig = toml::from_str(SHIPPED_CONFIG).expect("shipped config parses");
    assert_eq!(parsed, shipped_config_for(None));
    assert_eq!(parsed.home, "ruvi-home");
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
    assert_eq!(fs::read_to_string(&path).unwrap(), shipped_config_text());
    fs::write(&path, "number = false\n").unwrap();
    assert!(!write_if_missing(&path).unwrap());
    assert_eq!(fs::read_to_string(&path).unwrap(), "number = false\n");
}

#[test]
fn unsandboxed_platforms_ship_home_disabled_with_commented_plugin() {
    for os in [Unsandboxed::Windows, Unsandboxed::Other] {
        let text = shipped_config_text_for(Some(os));
        let parsed: RuviConfig = toml::from_str(text).expect("platform config parses");
        assert_eq!(parsed, shipped_config_for(Some(os)));
        assert_eq!(parsed.home, "");
        assert!(parsed.plugin.is_empty(), "{os:?} should not enable plugins");
        assert!(text.contains("# [plugin.ruvi-home]"), "{text}");
        assert!(text.contains("allow_unsandboxed = true"), "{text}");
    }
    assert!(shipped_config_text_for(Some(Unsandboxed::Windows)).contains("WSL"));
}

#[test]
fn enable_unsandboxed_home_writes_opt_in_and_preserves_custom_configs() {
    for os in [Unsandboxed::Windows, Unsandboxed::Other] {
        let dir = tempdir().unwrap();
        let path = dir.path().join("config.toml");

        // Works when config.toml does not exist yet.
        assert!(enable_unsandboxed_home(&path, os).unwrap());
        let raw = fs::read_to_string(&path).unwrap();
        assert_eq!(raw, unsandboxed_home_config_text(os));
        let cfg: RuviConfig = toml::from_str(&raw).expect("opted-in config parses");
        assert_eq!(cfg.home, "ruvi-home");
        let spec = cfg.plugin.get("ruvi-home").expect("ruvi-home declared");
        assert!(spec.allow_unsandboxed);
        assert_eq!(spec.allow, vec![Capability::Ui]);

        // Replaces untouched platform-aware shipped config.
        fs::write(&path, shipped_config_text_for(Some(os))).unwrap();
        assert!(enable_unsandboxed_home(&path, os).unwrap());
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            unsandboxed_home_config_text(os)
        );

        // Never overwrites a user-authored config.toml.
        fs::write(&path, "config_version = 6\nnumber = false\n").unwrap();
        assert!(!enable_unsandboxed_home(&path, os).unwrap());
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            "config_version = 6\nnumber = false\n"
        );
    }
}

/// Why: the config folder may be a link into the user's dotfiles; writing
/// there must not change who can open their folder.
#[cfg(unix)]
#[test]
fn writing_the_config_leaves_a_linked_folder_as_it_is() {
    use std::os::unix::fs::{PermissionsExt as _, symlink};

    let tmp = tempfile::tempdir().unwrap();
    let (dotfiles, link) = (tmp.path().join("dotfiles"), tmp.path().join("ruvi"));
    std::fs::create_dir(&dotfiles).unwrap();
    std::fs::set_permissions(&dotfiles, std::fs::Permissions::from_mode(0o755)).unwrap();
    symlink(&dotfiles, &link).unwrap();

    assert!(write_if_missing(&link.join("config.toml")).unwrap());

    let mode = std::fs::metadata(&dotfiles).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o755);
}
