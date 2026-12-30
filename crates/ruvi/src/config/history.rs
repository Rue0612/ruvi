//! `[history]` in `config.toml`: what Ruvi remembers between sessions
//! (decision 0049). Everything is off unless turned on.

use std::fs;
use std::io::ErrorKind;
use std::path::Path;
use std::time::Duration;

use ruvi_core::persistence::Keep;
use serde::{Deserialize, Serialize};

use super::RuviConfig;
use super::version::{CONFIG_VERSION_KEY, CURRENT_CONFIG_VERSION};

const SECS_PER_DAY: u64 = 24 * 60 * 60;
/// How long an entry is kept after its last use, unless set.
const DEFAULT_KEEP_DAYS: u64 = 30;
/// The table in `config.toml`.
const TABLE: &str = "history";

/// One history (`[history.<name>]`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Kept {
    pub enabled: bool,
    pub keep_days: u64,
}

impl Default for Kept {
    fn default() -> Self {
        Self {
            enabled: false,
            keep_days: DEFAULT_KEEP_DAYS,
        }
    }
}

impl Kept {
    const fn duration(self) -> Option<Duration> {
        if self.enabled {
            let secs = self.keep_days.saturating_mul(SECS_PER_DAY);
            Some(Duration::from_secs(secs))
        } else {
            None
        }
    }
}

/// The histories that can stay on disk after Ruvi quits.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct HistoryConfig {
    pub commands: Kept,
    pub search: Kept,
    pub files: Kept,
    pub marks: Kept,
    pub cursors: Kept,
    pub undo: Kept,
    pub breakpoints: Kept,
}

impl HistoryConfig {
    /// How long each history is kept.
    #[must_use]
    pub const fn keep(&self) -> Keep {
        Keep {
            commands: self.commands.duration(),
            search: self.search.duration(),
            files: self.files.duration(),
            marks: self.marks.duration(),
            cursors: self.cursors.duration(),
            undo: self.undo.duration(),
            breakpoints: self.breakpoints.duration(),
        }
    }
}

/// Whether what `config.toml` at `path` says about histories is known. When it
/// is not (a syntax error, a bad value, a newer format), nothing saved may be
/// erased on the strength of the defaults.
#[must_use]
pub fn is_readable(path: &Path) -> bool {
    let text = match fs::read_to_string(path) {
        Ok(text) => text,
        Err(err) => return err.kind() == ErrorKind::NotFound,
    };
    let Ok(table) = text.parse::<toml::Table>() else {
        return false;
    };
    let newer = table.get(CONFIG_VERSION_KEY).is_some_and(|version| {
        version
            .as_integer()
            .is_none_or(|version| version > i64::from(CURRENT_CONFIG_VERSION))
    });
    // A file an older format still holds could not be migrated: `undofile`
    // there may be the user's yes.
    let unmigrated = table.contains_key("undofile")
        && table
            .get(CONFIG_VERSION_KEY)
            .and_then(toml::Value::as_integer)
            .is_none_or(|version| version < i64::from(CURRENT_CONFIG_VERSION));
    let valid = table
        .get(TABLE)
        .is_none_or(|history| history.clone().try_into::<HistoryConfig>().is_ok());
    !newer && !unmigrated && valid
}

impl RuviConfig {
    /// How long undo history is kept, if at all.
    #[must_use]
    pub const fn keeps_undo(&self) -> bool {
        self.history.undo.enabled
    }
}

#[cfg(test)]
#[path = "history_tests.rs"]
mod tests;
