//! Reporting a `config.toml` that did not load.
//!
//! A bad config must never fail silently (it once made a plugin vanish with
//! only a line in the log). The editor shows [`describe`]'s text on its
//! message line at startup, so the user sees where the file is wrong.

use std::collections::BTreeMap;
use std::fs;
use std::io::ErrorKind;
use std::path::Path;

use super::version::{Upgrade, plan};
use super::{RuviConfig, XdgPaths, shipped, validate, version};

/// First line and column number (editors count from 1).
const FIRST: usize = 1;

/// Name shown in front of the position, as the user knows the file.
pub(super) const FILE_LABEL: &str = "config.toml";

/// Combines one or more warnings into a single concise message-bar line using
/// the `(+N more, see the log)` suffix when more than one warning occurred.
#[must_use]
pub fn summarize_warnings(warnings: &[String]) -> Option<String> {
    let first = warnings.first()?;
    let first_line = first.lines().next().unwrap_or_default();
    match warnings.len() - 1 {
        0 => Some(first_line.to_owned()),
        more => Some(format!("{first_line} (+{more} more, see the log)")),
    }
}

/// Appends an optional extra warning to `warnings` and summarizes them into one line.
#[must_use]
pub fn combine(mut warnings: Vec<String>, extra: Option<String>) -> Option<String> {
    if let Some(msg) = extra {
        warnings.push(msg);
    }
    summarize_warnings(&warnings)
}

impl RuviConfig {
    /// Loads configuration from `path`, returning `(config, all_warnings)`.
    #[must_use]
    pub(crate) fn load_from_path_warnings(path: &Path) -> (Self, Vec<String>) {
        let raw = match fs::read_to_string(path) {
            Ok(s) => s,
            Err(err) if err.kind() == ErrorKind::NotFound => {
                return (shipped::shipped_config(), Vec::new());
            }
            Err(err) => {
                return (
                    Self::default(),
                    vec![format!("failed to read {FILE_LABEL}: {err}")],
                );
            }
        };

        // The common case parses once: a file already at the current
        // version. Anything else goes through the migrators (decision 0026).
        match toml::from_str::<Self>(&raw) {
            Ok(cfg) if cfg.config_version == version::CURRENT_CONFIG_VERSION => {
                let mut warnings = Vec::new();
                validate::validate_raw(&raw, &cfg, &mut warnings);
                (cfg, warnings)
            }
            _ => version::load_other_version_warnings(path, &raw),
        }
    }

    /// Loads configuration from `paths.config_file()`, falling back safely to Layer 1
    /// defaults when missing or malformed. Every warning is logged.
    #[must_use]
    pub fn load(paths: &XdgPaths) -> Self {
        Self::load_reporting(paths).0
    }

    /// Like [`RuviConfig::load`], logging every warning and returning all of them
    /// so startup can combine them with theme warnings before summarizing.
    #[must_use]
    pub(crate) fn load_reporting_all(paths: &XdgPaths) -> (Self, Vec<String>) {
        let path = paths.config_file();
        let (cfg, warnings) = Self::load_from_path_warnings(&path);
        for msg in &warnings {
            log::warn!("{}: {msg}", path.display());
        }
        (cfg, warnings)
    }

    /// Like [`RuviConfig::load`], and also returns the one-line reason (see [`describe`])
    /// when the file could not be fully used, so the caller can show it to the user.
    #[must_use]
    pub fn load_reporting(paths: &XdgPaths) -> (Self, Option<String>) {
        let (cfg, warnings) = Self::load_reporting_all(paths);
        (cfg, summarize_warnings(&warnings))
    }

    /// Loads `config.toml` and its configured theme together, logging every
    /// warning and combining them into one message-bar line.
    #[must_use]
    pub fn load_with_theme(paths: &XdgPaths) -> (Self, ruvi_tui::ui::UiTheme, Option<String>) {
        let (cfg, warnings) = Self::load_reporting_all(paths);
        let (theme, warning) = crate::theme::load_theme_or_default(
            &cfg.theme,
            &paths.themes_dir(),
            cfg.transparent_background,
        );
        (cfg, theme, combine(warnings, warning))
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

/// What a `config.toml` reload while the editor runs produced.
#[derive(Debug)]
pub enum Reload {
    /// The file was usable: the new config and the line to show, if any (a
    /// section with a bad value is dropped and the rest applied, see [`recover_with_table`]).
    Loaded(Box<RuviConfig>, Option<String>),
    /// The file could not be read at all (invalid TOML, unreadable, a version
    /// newer than this Ruvi): keep the running config and show this line.
    Kept(String),
}

impl RuviConfig {
    /// Reads `config.toml` again for a running editor, returning `Ok((cfg, warnings))`
    /// or `Err(kept_message)` when the file could not be read at all.
    pub(crate) fn load_for_reload_warnings(
        paths: &XdgPaths,
    ) -> Result<(Self, Vec<String>), String> {
        let path = paths.config_file();
        usable(&path)?;
        let (cfg, warnings) = Self::load_from_path_warnings(&path);
        for msg in &warnings {
            log::warn!("{}: {msg}", path.display());
        }
        Ok((cfg, warnings))
    }

    /// Reads `config.toml` once and writes nothing: an older version is
    /// migrated in memory alone. For who looks again and again, beside the
    /// editors that keep the file.
    ///
    /// # Errors
    /// Why it can't be used, as in [`load_for_reload_warnings`](Self::load_for_reload_warnings).
    #[cfg(target_os = "linux")]
    pub(crate) fn look(paths: &XdgPaths) -> Result<Self, String> {
        Ok(match usable(&paths.config_file())? {
            None => shipped::shipped_config(),
            Some((_, Upgrade::Migrated { text, .. })) => version::parse(&text, None).0,
            Some((raw, _)) => version::parse(&raw, None).0,
        })
    }

    /// Reads `config.toml` again for a running editor. Unlike [`RuviConfig::load`], a file
    /// that cannot be used at all yields [`Reload::Kept`] instead of the defaults, so a typo
    /// while editing never resets the editor.
    #[must_use]
    pub fn load_for_reload(paths: &XdgPaths) -> Reload {
        match Self::load_for_reload_warnings(paths) {
            Ok((cfg, warnings)) => Reload::Loaded(Box::new(cfg), summarize_warnings(&warnings)),
            Err(message) => Reload::Kept(message),
        }
    }
}

/// The text of the file at `path` and what to do with it. `None` without one.
///
/// # Errors
/// Why nothing of it can be used, for a Ruvi that runs.
fn usable(path: &Path) -> Result<Option<(String, Upgrade)>, String> {
    let raw = match fs::read_to_string(path) {
        Ok(raw) => raw,
        Err(err) if err.kind() == ErrorKind::NotFound => return Ok(None),
        Err(err) => {
            return Err(format!(
                "failed to read {FILE_LABEL}: {err} ({KEPT_PREVIOUS})"
            ));
        }
    };
    if let Err(err) = raw.parse::<toml::Table>() {
        return Err(describe(&raw, &err, KEPT_PREVIOUS));
    }
    match plan(&raw) {
        Upgrade::Refused(message) => Err(message.replace(DROPPED_ALL, KEPT_PREVIOUS)),
        upgrade => Ok(Some((raw, upgrade))),
    }
}

/// Builds the config from the valid top-level sections of `raw`, whose full parse failed with
/// `err` (Rue, 2026-12-16: one bad section must not discard the rest). Invalid TOML syntax,
/// where no section can be told apart, gives the defaults. Also returns the accepted table so
/// callers can validate only the sections that were kept.
pub(super) fn recover_with_table(
    raw: &str,
    err: &toml::de::Error,
) -> (RuviConfig, String, Option<toml::Table>) {
    let Ok(table) = raw.parse::<toml::Table>() else {
        return (RuviConfig::default(), describe(raw, err, DROPPED_ALL), None);
    };
    let (valid, bad): (toml::Table, toml::Table) = table.into_iter().partition(|(key, value)| {
        let single = toml::Table::from_iter([(key.clone(), value.clone())]);
        single.try_into::<RuviConfig>().is_ok()
    });
    let Ok(cfg) = valid.clone().try_into::<RuviConfig>() else {
        return (RuviConfig::default(), describe(raw, err, DROPPED_ALL), None);
    };
    let position = err.span().map(|span| span.start);
    let position = grouped_key_position(raw, err, &bad).or(position);
    let names: Vec<_> = bad.keys().map(String::as_str).collect();
    let note = format!("ignored `{}`, rest applied", names.join("`, `"));
    (cfg, describe_at(raw, err, position, &note), Some(valid))
}

/// Where the value of the key that `err` is about starts, when `err` itself
/// doesn't know: serde reads the keys of a `#[serde(flatten)]` group without
/// their positions, and the error then points at nothing, at the start of the file.
fn grouped_key_position(raw: &str, err: &toml::de::Error, bad: &toml::Table) -> Option<usize> {
    if err.span().is_some_and(|span| !span.is_empty()) {
        return None;
    }
    let positions: BTreeMap<String, toml::Spanned<toml::Value>> = toml::from_str(raw).ok()?;
    bad.iter()
        .filter(|(key, value)| {
            let single = toml::Table::from_iter([((*key).clone(), (*value).clone())]);
            single
                .try_into::<RuviConfig>()
                .is_err_and(|own| own.message() == err.message())
        })
        .filter_map(|(key, _)| positions.get(key))
        .map(|value| value.span().start)
        .min()
}

/// Builds the config from the valid top-level sections of `raw` (see [`recover_with_table`]).
#[cfg(test)]
pub(super) fn recover(raw: &str, err: &toml::de::Error) -> (RuviConfig, String) {
    let (cfg, message, _) = recover_with_table(raw, err);
    (cfg, message)
}

/// What the message says when no section could be kept.
const DROPPED_ALL: &str = "using defaults";

/// What the message says when a reload kept the running config.
const KEPT_PREVIOUS: &str = "kept the previous config";

/// How the error starts for `service` in a plugin's `allow`, which it was
/// before it got its own section (decision 0069).
const SERVICE_WORD: &str = "unknown variant `service`";
/// What to write instead.
const SERVICE_HINT: &str = "`service` is not a word of `allow`: use a [plugin.<name>.service] section with its own `allow`";

/// One line for the message bar: `config.toml:LINE:COL: reason (outcome)`.
fn describe(raw: &str, err: &toml::de::Error, outcome: &str) -> String {
    describe_at(raw, err, err.span().map(|span| span.start), outcome)
}

/// Like [`describe`], for an error at byte `offset` of `raw`.
fn describe_at(raw: &str, err: &toml::de::Error, offset: Option<usize>, outcome: &str) -> String {
    let position = offset.map(|offset| line_col(raw, offset));
    let mut reason = err.message().lines().next().unwrap_or_default();
    if reason.starts_with(SERVICE_WORD) {
        reason = SERVICE_HINT;
    }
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

    /// Keys that the program groups (`serde(flatten)`) are reported at their line too.
    #[test]
    fn grouped_keys_name_their_line() {
        for key in [
            "inlay_hints",
            "server_colors",
            "review_pull_request",
            "direct_pull_requests",
        ] {
            let raw = format!("number = true\n# é\n{key} = 3\n\n[format]\non_save = true\n");
            let err = toml::from_str::<RuviConfig>(&raw).unwrap_err();
            let text = recover(&raw, &err).1;
            let position = format!("config.toml:3:{}:", key.len() + " = ".len() + FIRST);
            assert!(text.starts_with(&position), "{text}");
        }
    }

    /// With two wrong grouped keys, the line is the one of the key that the reason is about.
    #[test]
    fn the_line_belongs_to_the_reason() {
        let raw = "direct_pull_requests = 3\ninlay_hints = 3\n";
        let err = toml::from_str::<RuviConfig>(raw).unwrap_err();
        let text = recover(raw, &err).1;
        let reason = "config.toml:2:15: invalid type: integer `3`, expected a boolean";
        assert!(text.starts_with(reason), "{text}");
    }

    #[test]
    fn service_in_allow_points_at_its_section() {
        let raw = "[plugin.demo]\nurl = \"/x\"\nallow = [\"service\"]\n";
        let err = toml::from_str::<RuviConfig>(raw).unwrap_err();
        let text = recover(raw, &err).1;
        assert!(text.starts_with("config.toml:3:"), "{text}");
        assert!(text.contains("[plugin.<name>.service]"), "{text}");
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

    fn reload_from(raw: &str) -> Reload {
        let current = super::super::version::CURRENT_CONFIG_VERSION;
        reload_verbatim(&format!("config_version = {current}\n{raw}"))
    }

    fn reload_verbatim(text: &str) -> Reload {
        let dir = tempfile::tempdir().unwrap();
        let paths = XdgPaths {
            config_dir: dir.path().to_path_buf(),
            data_dir: dir.path().join("data"),
            state_dir: dir.path().join("state"),
        };
        std::fs::write(paths.config_file(), text).unwrap();
        RuviConfig::load_for_reload(&paths)
    }

    /// A file with invalid syntax must not reset the running editor to the defaults
    /// (the user is probably in the middle of typing): the reload keeps the config and says where.
    #[test]
    fn reload_keeps_the_running_config_on_a_syntax_error() {
        let Reload::Kept(message) = reload_from("number = true\nscrolloff = [oops\n") else {
            panic!("a syntax error must keep the running config");
        };
        assert!(message.starts_with("config.toml:3:"), "{message}");
        assert!(message.ends_with("(kept the previous config)"), "{message}");
    }

    /// A config version newer than this Ruvi is not read, so the reload keeps the running one.
    #[test]
    fn reload_keeps_the_running_config_on_a_newer_version() {
        let Reload::Kept(message) = reload_verbatim("config_version = 99999\n") else {
            panic!("a newer version must keep the running config");
        };
        assert!(
            message.ends_with("kept the previous config; see :help config)")
                || message.contains("kept the previous config"),
            "{message}"
        );
        assert!(!message.contains("using defaults"), "{message}");
    }

    /// A section with a bad value is dropped and the rest applied, as at startup.
    #[test]
    fn reload_applies_the_valid_sections() {
        let Reload::Loaded(cfg, problem) = reload_from("scrolloff = 7\nnumber = \"yes\"\n") else {
            panic!("a bad value only drops its own section");
        };
        assert_eq!(cfg.scrolloff, 7);
        assert!(problem.unwrap().contains("ignored `number`"));
    }

    /// A valid file loads with nothing to report.
    #[test]
    fn reload_of_a_valid_file_reports_nothing() {
        let Reload::Loaded(cfg, problem) = reload_from("scrolloff = 5\n") else {
            panic!("a valid file loads");
        };
        assert_eq!((cfg.scrolloff, problem), (5, None));
    }

    /// Columns count characters, not bytes, so non-ASCII text before the error is fine.
    #[test]
    fn column_counts_characters() {
        assert_eq!(line_col("ação = 1\nx", 11), (2, 1));
        assert_eq!(line_col("ação", 5), (1, 4));
    }

    /// Multiple warnings collapse into one message-bar line with `(+N more, see the log)`.
    #[test]
    fn summarize_warnings_formats_single_and_multiple_messages() {
        assert_eq!(summarize_warnings(&[]), None);
        assert_eq!(
            summarize_warnings(&["config.toml: one\nignored second line".to_owned()]),
            Some("config.toml: one".to_owned())
        );
        let combined = summarize_warnings(&[
            "config.toml: first".to_owned(),
            "config.toml: second".to_owned(),
            "config.toml: third".to_owned(),
        ])
        .unwrap();
        assert_eq!(combined, "config.toml: first (+2 more, see the log)");
        assert!(!combined.contains('\n'));
    }

    /// Hot-reload surfaces unknown keys and semantic warnings while keeping valid sibling settings.
    #[test]
    fn reload_reports_unknown_keys_and_semantic_fallbacks_non_destructively() {
        let Reload::Loaded(cfg, warning) =
            reload_from("scrolloff = 6\nscroll_off = 5\nsigncolumn = \"maybe\"\n")
        else {
            panic!("unknown keys and invalid string options must still load");
        };
        assert_eq!(cfg.scrolloff, 6, "valid sibling key stays applied");
        let warning = warning.expect("must report warnings");
        assert!(warning.contains("scroll_off"), "{warning}");
        assert!(warning.contains("(+1 more, see the log)"), "{warning}");
        assert!(!warning.contains('\n'), "{warning}");
    }

    /// Startup combines config warnings and theme fallback warnings into one line.
    #[test]
    fn load_with_theme_combines_config_and_theme_warnings() {
        let dir = tempfile::tempdir().unwrap();
        let paths = XdgPaths::from_dirs(
            dir.path().to_path_buf(),
            dir.path().join("data"),
            dir.path().join("state"),
        );
        fs::write(
            paths.config_file(),
            "config_version = 6\nscroll_off = 5\ntheme = \"nonexistent\"\n",
        )
        .unwrap();
        let (_cfg, theme, warning) = RuviConfig::load_with_theme(&paths);
        assert_eq!(theme, crate::theme::builtin_default(None));
        let warning = warning.expect("must report combined startup warnings");
        assert!(warning.contains("scroll_off"), "{warning}");
        assert!(warning.contains("(+1 more, see the log)"), "{warning}");
        assert!(!warning.contains('\n'), "{warning}");
    }
}
