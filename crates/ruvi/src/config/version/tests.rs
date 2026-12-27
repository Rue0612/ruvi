//! Loading `config.toml` at each kind of `config_version` (decision 0026).

use std::fs;

use tempfile::tempdir;

use super::*;
use crate::config::shipped::{SHIPPED_CONFIG, shipped_config};

/// Columns of the narrowest common terminal.
const STANDARD_TERMINAL_WIDTH: usize = 80;

/// A version 1 file in the `[plugins]` form (sample shared with the
/// migrator's tests).
const OLD: &str = include_str!("samples/v1-plugins-table.toml");

/// There is exactly one migrator per step up to the current version.
#[test]
fn one_migrator_per_version_step() {
    let steps = usize::try_from(CURRENT_CONFIG_VERSION - FIRST_CONFIG_VERSION).unwrap();
    assert_eq!(MIGRATORS.len(), steps);
}

/// The shipped file and the defaults are both at the current version, so a
/// fresh install never migrates.
#[test]
fn shipped_config_and_defaults_are_current() {
    assert_eq!(shipped_config().config_version, CURRENT_CONFIG_VERSION);
    assert_eq!(RuviConfig::default().config_version, CURRENT_CONFIG_VERSION);
    let first_setting = SHIPPED_CONFIG
        .lines()
        .find(|line| !line.is_empty() && !line.starts_with('#'));
    assert_eq!(
        first_setting,
        Some(format!("{CONFIG_VERSION_KEY} = {CURRENT_CONFIG_VERSION}").as_str()),
        "config_version is the first setting of the shipped file"
    );
    assert_eq!(plan(SHIPPED_CONFIG), Upgrade::AsIs);
}

/// A file without the key is version 1 and gets the key on its first line.
#[test]
fn missing_key_is_version_one() {
    let Upgrade::Migrated { from, text } = plan("number = false\n") else {
        panic!("expected a migration");
    };
    assert_eq!(from, FIRST_CONFIG_VERSION);
    assert!(text.starts_with(VERSION_COMMENT), "{text}");
    assert!(
        text.ends_with("config_version = 6\n\nnumber = false\n"),
        "{text}"
    );
}

/// An older file is migrated, its old text saved as `config.toml.bak`, the
/// new text written back; the next start reads it with no message.
#[test]
fn older_file_is_migrated_rewritten_and_backed_up() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("config.toml");
    fs::write(&path, OLD).unwrap();

    let (cfg, message) = RuviConfig::load_from_path(&path);
    let message = message.expect("the user is told");
    assert_eq!(
        message,
        "config.toml: migrated to config_version 6; old file kept as config.toml.bak"
    );
    assert!(
        message.chars().count() <= STANDARD_TERMINAL_WIDTH,
        "fits one message line, so the user is not asked to press ENTER"
    );
    assert_eq!(cfg.plugin_host.max_restarts, 2);
    assert_eq!(cfg.config_version, CURRENT_CONFIG_VERSION);

    assert_eq!(fs::read_to_string(backup_path(&path)).unwrap(), OLD);
    let rewritten = fs::read_to_string(&path).unwrap();
    assert!(rewritten.contains("[plugin.ruvi-home]"), "{rewritten}");

    let (again, quiet) = RuviConfig::load_from_path(&path);
    assert_eq!(again, cfg);
    assert_eq!(quiet, None, "a migrated file loads silently");
}

/// When the file cannot be rewritten, the migrated settings still apply,
/// and the message says so (it shows on every start until the file changes).
#[test]
fn unwritable_file_is_migrated_in_memory() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("config.toml");
    fs::write(&path, OLD).unwrap();
    // A directory where the backup goes makes saving fail, even as root.
    fs::create_dir(backup_path(&path)).unwrap();

    let (cfg, message) = RuviConfig::load_from_path(&path);
    assert_eq!(cfg.plugin_host.max_restarts, 2);
    assert!(
        message
            .unwrap()
            .contains("in memory only; cannot rewrite it"),
        "the user is told the file is unchanged"
    );
    assert_eq!(
        fs::read_to_string(&path).unwrap(),
        OLD,
        "never half-written"
    );
}

/// A version newer than this Ruvi is not read and the file is not touched.
#[test]
fn newer_version_is_refused_and_left_alone() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("config.toml");
    let raw = format!(
        "config_version = {}\nnumber = false\n",
        CURRENT_CONFIG_VERSION + 1
    );
    fs::write(&path, &raw).unwrap();

    let (cfg, message) = RuviConfig::load_from_path(&path);
    assert_eq!(cfg, RuviConfig::default());
    let message = message.unwrap();
    assert!(message.contains("is newer than this Ruvi"), "{message}");
    assert!(message.contains("reads up to 6"), "{message}");
    assert_eq!(fs::read_to_string(&path).unwrap(), raw);
    assert!(!backup_path(&path).exists());
}

/// A version that is not a whole number from 1 up is refused like a newer one.
#[test]
fn invalid_versions_are_refused() {
    for value in ["0", "-1", "\"2\"", "1.5", "99999999999999"] {
        let raw = format!("config_version = {value}\n");
        let Upgrade::Refused(message) = plan(&raw) else {
            panic!("{value} must be refused");
        };
        assert!(message.contains("config_version"), "{value}: {message}");
    }
}

/// A current file that fails for another reason is not migrated: the usual
/// report applies, and the version stays as written.
#[test]
fn current_file_with_a_bad_value_is_reported_as_usual() {
    let raw = "config_version = 6\nscrolloff = \"many\"\nnumber = false\n";
    assert_eq!(plan(raw), Upgrade::AsIs);
    let (cfg, message) = load_other_version(std::path::Path::new("unused"), raw);
    assert!(!cfg.number);
    assert!(message.unwrap().starts_with("config.toml:2:"));
}

/// Broken TOML cannot say its version; it goes to the usual report.
#[test]
fn broken_syntax_is_not_migrated() {
    assert_eq!(plan("number = [oops\n"), Upgrade::AsIs);
}

/// Why: another Ruvi that reads the file while it is half written takes it for
/// an old empty one, and then writes that over the user's settings.
#[test]
fn a_migration_never_shows_a_file_without_the_settings() {
    const ROUNDS: usize = 100;
    const READERS: usize = 4;
    let dir = tempdir().unwrap();
    let path = dir.path().join("config.toml");
    let (whole, _) = load_other_version(&dir.path().join("other.toml"), OLD);
    let whole = whole.plugin_specs().len();
    assert_ne!(whole, 0);
    for _ in 0..ROUNDS {
        fs::write(&path, OLD).unwrap();
        std::thread::scope(|scope| {
            for _ in 0..READERS {
                scope.spawn(|| {
                    let (cfg, _) = RuviConfig::load_from_path_warnings(&path);
                    assert_eq!(cfg.plugin_specs().len(), whole);
                });
            }
        });
        let (cfg, _) = RuviConfig::load_from_path_warnings(&path);
        assert_eq!(cfg.plugin_specs().len(), whole, "the file lost them");
    }
}

/// Why: a `config.toml` kept with the dotfiles is a link.
#[cfg(unix)]
#[test]
fn a_migration_keeps_the_link_and_the_permissions() {
    use std::os::unix::fs::{PermissionsExt as _, symlink};

    let dir = tempdir().unwrap();
    let (path, real) = (dir.path().join("config.toml"), dir.path().join("dotfile"));
    fs::write(&real, OLD).unwrap();
    fs::set_permissions(&real, fs::Permissions::from_mode(0o640)).unwrap();
    symlink("dotfile", &path).unwrap();
    let _ = load_other_version(&path, OLD);
    assert!(path.is_symlink());
    let meta = fs::symlink_metadata(&real).unwrap();
    assert!(meta.is_file());
    assert_eq!(meta.permissions().mode() & 0o777, 0o640);
    assert_eq!(plan(&fs::read_to_string(&real).unwrap()), Upgrade::AsIs);
}
