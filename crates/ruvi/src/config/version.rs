//! The format version of `config.toml` and the migrators between versions
//! (decision 0026).
//!
//! Loading parses a file at [`CURRENT_CONFIG_VERSION`] once and never comes
//! here. Any other file does: an older one is migrated one version at a time,
//! the text Ruvi read is kept as `config.toml.bak` and the migrated text is
//! written back; a newer or invalid version is refused, so this Ruvi never
//! reads a format it does not know. Migrators edit the document with
//! `toml_edit`, so comments and the order of keys survive, and they touch
//! only Ruvi's own keys: `[plugin.<name>.config]` belongs to each plugin.

use std::fs::{self, File};
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

use toml_edit::{DocumentMut, Item, Value};

use super::RuviConfig;
use super::report::{self, FILE_LABEL};
use super::validate;

mod capabilities;
mod v1_to_v2;
mod v2_to_v3;
mod v3_to_v4;
mod v4_to_v5;
mod v5_to_v6;

/// The version of a file without `config_version`: the format before
/// decision 0026, when no release existed yet.
pub const FIRST_CONFIG_VERSION: u32 = 1;

/// The format this Ruvi writes and reads.
pub const CURRENT_CONFIG_VERSION: u32 = 6;

/// The top-level key that holds the version.
pub const CONFIG_VERSION_KEY: &str = "config_version";

/// Turns a document of one version into the next. The error is the reason,
/// for the user, why the file cannot be migrated as it is.
type Migrator = fn(&mut DocumentMut) -> Result<(), String>;

/// `MIGRATORS[i]` turns version `FIRST_CONFIG_VERSION + i` into the next.
/// Append one for every new version; never edit or remove an old one.
const MIGRATORS: &[Migrator] = &[
    v1_to_v2::migrate,
    v2_to_v3::migrate,
    v3_to_v4::migrate,
    v4_to_v5::migrate,
    v5_to_v6::migrate,
];

/// Appended to the file name of `config.toml` for the copy of the old text.
const BACKUP_SUFFIX: &str = ".bak";
/// End of the name of the file that takes the place of `config.toml`.
const NEW_SUFFIX: &str = ".new";

/// See-also pointer at the end of every message from this module.
const SEE_HELP: &str = ":help config_version";

/// Written above `config_version` when a migration adds it to a file that
/// had none.
const VERSION_COMMENT: &str =
    "# Format of this file. Ruvi updates it when it migrates the file (`:help config_version`).\n";

/// Serde default of `config_version`: a file without it is the first version.
#[must_use]
pub const fn first_config_version() -> u32 {
    FIRST_CONFIG_VERSION
}

/// What to do with a file whose version is not the current one.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Upgrade {
    /// Read the text as it is: the version is current (the file failed to
    /// load for another reason), or the TOML is too broken to tell.
    AsIs,
    /// Read `text`, the file migrated from version `from`.
    Migrated { from: u32, text: String },
    /// An older file the migrators cannot convert unambiguously: read it as
    /// it is and show the message, which says what to fix.
    Stuck(String),
    /// A newer or invalid version: use the defaults and show the message.
    Refused(String),
}

/// Loads a file that did not parse at the current version: migrates and
/// rewrites an older one, refuses a newer one, and otherwise reads it as it
/// is. Returns the config and every one-line warning to show or log.
pub(super) fn load_other_version_warnings(path: &Path, raw: &str) -> (RuviConfig, Vec<String>) {
    match plan(raw) {
        Upgrade::AsIs => parse(raw, None),
        Upgrade::Stuck(message) => parse(raw, Some(message)),
        Upgrade::Refused(message) => (RuviConfig::default(), vec![message]),
        Upgrade::Migrated { from, text } => {
            let note = write_back(path, raw, &text, from);
            parse(&text, Some(note))
        }
    }
}

/// Like [`load_other_version_warnings`], returning a single summarized warning line.
#[cfg(test)]
pub(super) fn load_other_version(path: &Path, raw: &str) -> (RuviConfig, Option<String>) {
    let (cfg, warnings) = load_other_version_warnings(path, raw);
    (cfg, report::summarize_warnings(&warnings))
}

/// Decides what to do with `raw` without touching the disk.
pub(super) fn plan(raw: &str) -> Upgrade {
    let Ok(mut doc) = raw.parse::<DocumentMut>() else {
        return Upgrade::AsIs;
    };
    let from = match version_of(&doc) {
        Ok(version) => version,
        Err(message) => return Upgrade::Refused(message),
    };
    if from == CURRENT_CONFIG_VERSION {
        return Upgrade::AsIs;
    }
    match run_migrators(&mut doc, from) {
        Ok(()) => Upgrade::Migrated {
            from,
            text: with_current_version(doc),
        },
        Err(reason) => Upgrade::Stuck(format!(
            "{FILE_LABEL}: cannot migrate from {CONFIG_VERSION_KEY} {from}: {reason}; fix it by hand ({SEE_HELP})"
        )),
    }
}

/// The file's version: [`FIRST_CONFIG_VERSION`] when the key is missing, an
/// error message when it is newer than this Ruvi or not a valid version.
pub(super) fn version_of(doc: &DocumentMut) -> Result<u32, String> {
    let Some(item) = doc.get(CONFIG_VERSION_KEY) else {
        return Ok(FIRST_CONFIG_VERSION);
    };
    let invalid = || {
        format!(
            "{FILE_LABEL}: {CONFIG_VERSION_KEY} must be a whole number from {FIRST_CONFIG_VERSION} to {CURRENT_CONFIG_VERSION} (using defaults; {SEE_HELP})"
        )
    };
    match item.as_integer() {
        Some(number) if number > i64::from(CURRENT_CONFIG_VERSION) => Err(format!(
            "{FILE_LABEL}: {CONFIG_VERSION_KEY} {number} is newer than this Ruvi, which reads up to {CURRENT_CONFIG_VERSION}; update Ruvi (using defaults; {SEE_HELP})"
        )),
        Some(number) => u32::try_from(number)
            .ok()
            .filter(|version| *version >= FIRST_CONFIG_VERSION)
            .ok_or_else(invalid),
        None => Err(invalid()),
    }
}

/// Runs every migrator from version `from` up to the current one, in order.
fn run_migrators(doc: &mut DocumentMut, from: u32) -> Result<(), String> {
    let done = usize::try_from(from - FIRST_CONFIG_VERSION).unwrap_or(usize::MAX);
    MIGRATORS
        .iter()
        .skip(done)
        .try_for_each(|migrate| migrate(doc))
}

/// The text of `doc` with `config_version` set to the current version: in
/// place, keeping its comment, when the file has the key; otherwise as the
/// first line of the file.
fn with_current_version(mut doc: DocumentMut) -> String {
    let current = i64::from(CURRENT_CONFIG_VERSION);
    if set_value(&mut doc, CONFIG_VERSION_KEY, Value::from(current)) {
        return doc.to_string();
    }
    format!("{VERSION_COMMENT}{CONFIG_VERSION_KEY} = {current}\n\n{doc}")
}

/// Puts `new` in the place of the value of the top-level `key`, keeping its
/// comment. Returns `false` when `doc` has no such value.
pub(super) fn set_value(doc: &mut DocumentMut, key: &str, mut new: Value) -> bool {
    let Some(value) = doc.get_mut(key).and_then(Item::as_value_mut) else {
        return false;
    };
    *new.decor_mut() = value.decor().clone();
    *value = new;
    true
}

/// Saves `old` as the backup, then writes `new` to `path`. Returns the line
/// telling the user what happened, short enough for one message line; when
/// the file cannot be rewritten, the migrated settings are used in memory only.
fn write_back(path: &Path, old: &str, new: &str, from: u32) -> String {
    let backup = backup_path(path);
    match save(path, &backup, old, new) {
        Ok(()) => {
            let kept = backup.file_name().unwrap_or(backup.as_os_str());
            format!(
                "{FILE_LABEL}: migrated to {CONFIG_VERSION_KEY} {CURRENT_CONFIG_VERSION}; old file kept as {}",
                kept.display()
            )
        }
        Err(err) => format!(
            "{FILE_LABEL}: migrated from {CONFIG_VERSION_KEY} {from} in memory only; cannot rewrite it: {err} ({SEE_HELP})"
        ),
    }
}

/// Writes the backup first, so the old text is safe before the file changes.
fn save(path: &Path, backup: &Path, old: &str, new: &str) -> io::Result<()> {
    ruvi_core::persistence::write_private_atomic(backup, old.as_bytes())?;
    replace(path, new)
}

/// Puts `text` in the place of the file at `path` in one step: another Ruvi
/// reads the old text or the new one, never a part. A link stays and what it
/// leads to changes, with the same permissions.
pub(super) fn replace(path: &Path, text: &str) -> io::Result<()> {
    /// Two threads of one Ruvi never write the same file.
    static WRITES: AtomicU32 = AtomicU32::new(0);
    let real = path.canonicalize()?;
    let write = WRITES.fetch_add(1, Ordering::Relaxed);
    let mut name = real.as_os_str().to_owned();
    name.push(format!(".{}-{write}{NEW_SUFFIX}", std::process::id()));
    let new = PathBuf::from(name);
    let replaced = File::create_new(&new)
        .and_then(|mut file| {
            file.set_permissions(fs::metadata(&real)?.permissions())?;
            file.write_all(text.as_bytes())?;
            file.sync_all()
        })
        .and_then(|()| fs::rename(&new, &real));
    if replaced.is_err() {
        let _ = fs::remove_file(&new);
    }
    replaced
}

/// `config.toml.bak`, next to `config.toml`.
fn backup_path(path: &Path) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(BACKUP_SUFFIX);
    PathBuf::from(name)
}

/// Parses `text`, recovering the valid sections when it fails, validates
/// unknown keys and semantic values, and collects every warning.
pub(super) fn parse(text: &str, note: Option<String>) -> (RuviConfig, Vec<String>) {
    let mut warnings = Vec::new();
    if let Some(note) = note {
        warnings.push(note);
    }
    match toml::from_str::<RuviConfig>(text) {
        Ok(cfg) => {
            validate::validate_raw(text, &cfg, &mut warnings);
            (cfg, warnings)
        }
        Err(err) => {
            let (cfg, message, valid_table) = report::recover_with_table(text, &err);
            warnings.push(message);
            if let Some(table) = valid_table {
                validate::validate_table_and_config(&table, &cfg, &mut warnings);
            }
            (cfg, warnings)
        }
    }
}

#[cfg(test)]
mod tests;
