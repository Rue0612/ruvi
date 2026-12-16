//! Reporting a `config.toml` that did not load.
//!
//! A bad config must never fail silently (it once made a plugin vanish with
//! only a line in the log). The editor shows [`describe`]'s text on its
//! message line at startup, so the user sees where the file is wrong.

use super::{RuviConfig, XdgPaths};

/// First line and column number (editors count from 1).
const FIRST: usize = 1;

/// Name shown in front of the position, as the user knows the file.
const FILE_LABEL: &str = "config.toml";

impl RuviConfig {
    /// Loads configuration from `paths.config_file()`, falling back safely to Layer 1
    /// defaults when missing or malformed. The reason is logged.
    #[must_use]
    pub fn load(paths: &XdgPaths) -> Self {
        Self::load_reporting(paths).0
    }

    /// Like [`RuviConfig::load`], and also returns the one-line reason (see [`describe`])
    /// when the file could not be used, so the caller can show it to the user.
    #[must_use]
    pub fn load_reporting(paths: &XdgPaths) -> (Self, Option<String>) {
        let path = paths.config_file();
        let (cfg, warning) = Self::load_from_path(&path);
        if let Some(msg) = &warning {
            tracing::warn!(path = %path.display(), "{msg}");
        }
        (cfg, warning)
    }

    /// Like [`RuviConfig::load`] for a command-line run (`--sync`, `--plugin`,
    /// ...): the reason the file could not be fully used goes to stderr.
    #[must_use]
    pub fn load_for_cli(paths: &XdgPaths) -> Self {
        let (cfg, warning) = Self::load_reporting(paths);
        if let Some(msg) = warning {
            eprintln!("ruvi: {msg}");
        }
        cfg
    }
}

/// See-also pointer at the end of a removed-form message.
const SEE_HELP: &str = "see :help packages";

/// A line telling the user that `config.toml` still has a `[plugins]` table,
/// which decision 0023 replaced, or `None` when it has none. Its plugins are
/// not installed, so this must not fail silently.
pub(super) fn removed_plugins_note(cfg: &RuviConfig) -> Option<String> {
    let removed = cfg.removed_plugins.as_ref()?;
    let first_plugin = removed
        .as_table()
        .and_then(|t| t.iter().find(|(_, v)| v.is_table()).map(|(k, _)| k));
    Some(match first_plugin {
        Some(name) => format!(
            "{FILE_LABEL}: [plugins.{name}] is no longer read; rename it to [plugin.{name}], and move [plugins] settings to [plugin_host] ({SEE_HELP})"
        ),
        None => format!(
            "{FILE_LABEL}: [plugins] is no longer read; move its settings to [plugin_host] ({SEE_HELP})"
        ),
    })
}

/// A line for a `[[plugin]]` array, the form decision 0023 removed, naming
/// the header its first entry now takes; `None` when `value` is not one.
fn removed_array_note(value: &toml::Value) -> Option<String> {
    let first = value.as_array()?.first();
    let name = first
        .and_then(|entry| entry.get("name"))
        .and_then(toml::Value::as_str)
        .unwrap_or("<name>");
    Some(format!(
        "{FILE_LABEL}: [[plugin]] is no longer read; write [plugin.{name}] without `name` ({SEE_HELP})"
    ))
}

/// Builds the config from the valid top-level sections of `raw`, whose full parse failed with
/// `err` (Rue, 2026-12-16: one bad section must not discard the rest). Invalid TOML syntax,
/// where no section can be told apart, gives the defaults. Returns the config and the message.
pub(super) fn recover(raw: &str, err: &toml::de::Error) -> (RuviConfig, String) {
    let Ok(table) = raw.parse::<toml::Table>() else {
        return (RuviConfig::default(), describe(raw, err, DROPPED_ALL));
    };
    let (valid, bad): (toml::Table, toml::Table) = table.into_iter().partition(|(key, value)| {
        let single = toml::Table::from_iter([(key.clone(), value.clone())]);
        single.try_into::<RuviConfig>().is_ok()
    });
    let Ok(cfg) = valid.try_into::<RuviConfig>() else {
        return (RuviConfig::default(), describe(raw, err, DROPPED_ALL));
    };
    let names: Vec<_> = bad.keys().map(String::as_str).collect();
    let note = format!("ignored `{}`, rest applied", names.join("`, `"));
    let message = match bad.get(PLUGIN_KEY).and_then(removed_array_note) {
        Some(removed) => format!("{removed} ({note})"),
        None => describe(raw, err, &note),
    };
    match removed_plugins_note(&cfg) {
        Some(removed) => (cfg, format!("{message}; {removed}")),
        None => (cfg, message),
    }
}

/// Top-level key of the `[plugin.<name>]` tables.
const PLUGIN_KEY: &str = "plugin";

/// What the message says when no section could be kept.
const DROPPED_ALL: &str = "using defaults";

/// One line for the message bar: `config.toml:LINE:COL: reason (outcome)`.
fn describe(raw: &str, err: &toml::de::Error, outcome: &str) -> String {
    let position = err.span().map(|span| line_col(raw, span.start));
    let reason = err.message().lines().next().unwrap_or_default();
    match position {
        Some((line, col)) => format!("{FILE_LABEL}:{line}:{col}: {reason} ({outcome})"),
        None => format!("{FILE_LABEL}: {reason} ({outcome})"),
    }
}

/// 1-based line and column (in characters) of byte `offset` in `text`.
fn line_col(text: &str, offset: usize) -> (usize, usize) {
    let before = &text[..offset.min(text.len())];
    let line = before.matches('\n').count() + FIRST;
    let line_start = before.rfind('\n').map_or(0, |i| i + 1);
    (line, before[line_start..].chars().count() + FIRST)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A syntax error is reported with the line and column where it is.
    #[test]
    fn syntax_error_names_line_and_column() {
        let raw = "number = true\nscrolloff = [unclosed\n";
        let err = toml::from_str::<RuviConfig>(raw).unwrap_err();
        let text = recover(raw, &err).1;
        assert!(text.starts_with("config.toml:2:"), "{text}");
        assert!(text.ends_with("(using defaults)"), "{text}");
        assert!(!text.contains('\n'), "it must fit the one-line message bar");
    }

    /// A wrong value type is reported at its line, not as a bare message.
    #[test]
    fn type_error_names_its_line() {
        let raw = "number = true\n\nscrolloff = \"many\"\n";
        let err = toml::from_str::<RuviConfig>(raw).unwrap_err();
        assert!(recover(raw, &err).1.starts_with("config.toml:3:"));
    }

    /// Loading a file with invalid syntax returns the defaults and the one-line reason the editor shows.
    #[test]
    fn broken_file_yields_defaults_and_a_message() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        std::fs::write(&path, "number = true\nscrolloff = [oops\n").unwrap();
        let (cfg, message) = RuviConfig::load_from_path(&path);
        assert_eq!(cfg, RuviConfig::default());
        assert!(message.unwrap().starts_with("config.toml:2:"));
    }

    /// A section with a bad value is dropped; the valid sections stay applied.
    #[test]
    fn bad_section_is_dropped_and_the_rest_kept() {
        let raw = "scrolloff = 7\nnumber = \"yes\"\n";
        let err = toml::from_str::<RuviConfig>(raw).unwrap_err();
        let (cfg, text) = recover(raw, &err);
        assert_eq!(cfg.scrolloff, 7, "the valid key stays");
        assert_eq!(
            cfg.number,
            RuviConfig::default().number,
            "the bad key resets"
        );
        assert!(text.starts_with("config.toml:2:"), "{text}");
        assert!(text.ends_with("(ignored `number`, rest applied)"), "{text}");
    }

    /// The removed `[[plugin]]` array names the header to write instead, and
    /// the other sections still apply.
    #[test]
    fn removed_plugin_array_names_the_new_header() {
        let raw =
            "scrolloff = 7\n[[plugin]]\nname = \"ruvi-home\"\nurl = \"https://example.com/h\"\n";
        let err = toml::from_str::<RuviConfig>(raw).unwrap_err();
        let (cfg, text) = recover(raw, &err);
        assert_eq!(cfg.scrolloff, 7);
        assert!(cfg.plugin.is_empty());
        assert!(text.contains("[plugin.ruvi-home]"), "{text}");
        assert!(text.ends_with("(ignored `plugin`, rest applied)"), "{text}");
    }

    /// A `[plugins.<name>]` table, from before decision 0023, is reported
    /// with the header to rename it to, not ignored silently.
    #[test]
    fn removed_plugins_table_is_reported() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        let raw =
            "[plugins]\nmax_restarts = 2\n[plugins.ruvi-home]\nurl = \"https://example.com/h\"\n";
        std::fs::write(&path, raw).unwrap();
        let (cfg, message) = RuviConfig::load_from_path(&path);
        let message = message.expect("reported");
        assert!(
            message.contains("rename it to [plugin.ruvi-home]"),
            "{message}"
        );
        assert!(message.contains("[plugin_host]"), "{message}");
        assert_eq!(cfg.plugin_specs(), Vec::new());

        let only_settings = toml::from_str::<RuviConfig>("[plugins]\nmax_restarts = 2\n").unwrap();
        let note = removed_plugins_note(&only_settings).expect("reported");
        assert!(
            note.contains("move its settings to [plugin_host]"),
            "{note}"
        );
        assert_eq!(removed_plugins_note(&RuviConfig::default()), None);
    }

    /// Columns count characters, not bytes, so non-ASCII text before the error is fine.
    #[test]
    fn column_counts_characters() {
        assert_eq!(line_col("ação = 1\nx", 11), (2, 1));
        assert_eq!(line_col("ação", 5), (1, 4));
    }
}
