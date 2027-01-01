use std::fs;

use tempfile::tempdir;

use super::*;

#[test]
fn discover_lists_builtins_when_dir_missing() {
    let dir = tempdir().unwrap();
    let missing = dir.path().join("does-not-exist");
    let names: Vec<String> = discover_themes(Some(&missing))
        .into_iter()
        .map(|e| e.name)
        .collect();
    assert_eq!(
        names,
        vec![
            "ruvi-dark",
            "ruvi-light",
            "catppuccin-mocha",
            "high-contrast"
        ]
    );
}

#[test]
fn discover_adds_custom_themes_and_deduplicates_builtin_overrides() {
    let dir = tempdir().unwrap();
    fs::write(dir.path().join("gruvbox.toml"), "fg = \"#ebdbb2\"\n").unwrap();
    fs::write(dir.path().join("nord.toml"), "fg = \"#d8dee9\"\n").unwrap();
    fs::write(dir.path().join("ruvi-dark.toml"), "fg = \"#ffffff\"\n").unwrap();
    fs::write(dir.path().join("README.md"), "ignore me\n").unwrap();
    fs::create_dir(dir.path().join("subdir.toml")).unwrap();

    let entries = discover_themes(Some(dir.path()));
    let names: Vec<&str> = entries.iter().map(|e| e.name.as_str()).collect();
    assert_eq!(
        names,
        vec![
            "ruvi-dark",
            "ruvi-light",
            "catppuccin-mocha",
            "high-contrast",
            "gruvbox",
            "nord",
        ]
    );
    assert!(
        entries[0].custom,
        "ruvi-dark override should be marked custom"
    );
    assert!(!entries[1].custom, "ruvi-light should remain built-in");
    assert!(entries[4].custom, "gruvbox should be marked custom");
}

#[test]
fn save_theme_preserves_comments_and_other_keys() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("config.toml");
    let initial = "# Top comment\nconfig_version = 6\n# Theme comment\ntheme = \"ruvi-dark\" # inline\ntabstop = 4\n\n[statusline]\nstyle = \"compact\"\n";
    fs::write(&path, initial).unwrap();

    save_theme_to_config(&path, "ruvi-light").unwrap();
    let updated = fs::read_to_string(&path).unwrap();
    assert!(updated.contains("# Top comment"), "{updated}");
    assert!(updated.contains("# Theme comment"), "{updated}");
    assert!(updated.contains("theme = \"ruvi-light\""), "{updated}");
    assert!(updated.contains("tabstop = 4"), "{updated}");
    assert!(updated.contains("[statusline]"), "{updated}");
}

#[test]
fn save_theme_inserts_key_at_top_level_when_missing() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("config.toml");
    let initial = "# User config\nconfig_version = 6\ntabstop = 2\n\n[keymaps.normal]\n\"<leader>x\" = false\n";
    fs::write(&path, initial).unwrap();

    save_theme_to_config(&path, "high-contrast").unwrap();
    let updated = fs::read_to_string(&path).unwrap();
    let parsed: crate::config::RuviConfig = toml::from_str(&updated).unwrap();
    assert_eq!(parsed.theme, "high-contrast");
    assert_eq!(parsed.tabstop, 2);
    assert!(updated.contains("# User config"), "{updated}");
}

#[test]
fn save_theme_creates_new_config_file_with_current_version() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("nested").join("config.toml");
    assert!(!path.exists());

    save_theme_to_config(&path, "ruvi-light").unwrap();
    let text = fs::read_to_string(&path).unwrap();
    let parsed: crate::config::RuviConfig = toml::from_str(&text).unwrap();
    assert_eq!(parsed.theme, "ruvi-light");
    assert_eq!(parsed.config_version, CURRENT_CONFIG_VERSION);
}

#[test]
fn save_theme_refuses_malformed_config_without_clobbering() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("config.toml");
    let broken = "theme = [unclosed\n";
    fs::write(&path, broken).unwrap();

    let err = save_theme_to_config(&path, "ruvi-light").unwrap_err();
    assert!(!err.contains('\n'), "error must be single-line: {err}");
    assert_eq!(fs::read_to_string(&path).unwrap(), broken);
}
