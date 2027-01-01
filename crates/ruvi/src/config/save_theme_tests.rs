use super::*;
use crate::config::RuviConfig;
use crate::config::shipped::SHIPPED_CONFIG;

/// A file of the user, with what a rewrite could lose.
const MINE: &str = "\
# mine
config_version = 6
theme   = 'ruvi-light'   # at home
number = true

# the home
[plugin.ruvi-home]
url = \"https://example.com\"   # odd   spaces
";

/// Why: the file is the user's, so nothing but the name may change.
#[test]
fn only_the_name_changes() {
    let new = with_theme(MINE, "mine").unwrap().unwrap();
    assert_eq!(new, MINE.replace("'ruvi-light'", "\"mine\""));
}

#[test]
fn a_file_without_the_option_gets_it_above_its_tables() {
    let new = with_theme(SHIPPED_CONFIG, "high-contrast").unwrap();
    let new = new.unwrap();
    let line = "theme = \"high-contrast\"\n";
    assert_eq!(new.replacen(line, "", 1), SHIPPED_CONFIG);
    let (config, old): (RuviConfig, RuviConfig) = (
        toml::from_str(&new).unwrap(),
        toml::from_str(SHIPPED_CONFIG).unwrap(),
    );
    assert_eq!(config.theme, "high-contrast");
    assert_eq!(config.plugin, old.plugin);
}

/// Why: a theme file can have any name, which must stay one value.
#[test]
fn a_name_never_becomes_more_than_a_name() {
    let name = "a\"\nlsp = false #";
    let new = with_theme(MINE, name).unwrap().unwrap();
    let config: RuviConfig = toml::from_str(&new).unwrap();
    assert_eq!(config.theme, name);
    assert!(config.lsp);
}

#[test]
fn a_file_that_has_the_theme_is_not_written() {
    assert_eq!(with_theme(MINE, "ruvi-light"), Ok(None));
    assert_eq!(with_theme(SHIPPED_CONFIG, "ruvi-dark"), Ok(None));
}

/// Why: Ruvi must not write what it can't read.
#[test]
fn a_broken_file_or_another_format_stays_as_it_is() {
    for text in [
        "config_version = 6\ntheme = [",
        "config_version = 999\n",
        "number = true\n",
    ] {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        fs::write(&path, text).unwrap();
        assert!(save_theme(&path, "mine").is_err(), "{text}");
        assert_eq!(fs::read_to_string(&path).unwrap(), text);
    }
}

/// Why: many keep `config.toml` as a link into a folder of their own.
#[cfg(unix)]
#[test]
fn a_link_stays_a_link() {
    let dir = tempfile::tempdir().unwrap();
    let (real, path) = (dir.path().join("real.toml"), dir.path().join("config.toml"));
    fs::write(&real, MINE).unwrap();
    std::os::unix::fs::symlink(&real, &path).unwrap();
    assert_eq!(save_theme(&path, "mine"), Ok(true));
    assert!(path.symlink_metadata().unwrap().is_symlink());
    assert!(fs::read_to_string(&real).unwrap().contains("\"mine\""));
}
