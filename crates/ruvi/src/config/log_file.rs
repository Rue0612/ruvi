//! `ruvi.log`: the writer behind the `log` macros.
//!
//! One line per record, `2026-01-31T12:00:00.000000Z  WARN ruvi::config: text`.
//! What would break the line or hide in it is written as its code, the way
//! the screen shows it (`<U+001B>`), wherever in the record it came from.

use std::fmt::Write as _;
use std::fs::{self, File, OpenOptions};
use std::io::Write as _;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use log::{LevelFilter, Log, Metadata, Record};
use ruvi_core::persistence::create_private_dir;
use ruvi_core::visible_text::is_invisible;

use super::{ConfigError, XdgPaths};

/// Picks what is written, as `RUVI_LOG=warn,ruvi::lsp=debug`.
const LEVEL_VARIABLE: &str = "RUVI_LOG";
/// What is written when `RUVI_LOG` is unset or can't be read.
const DEFAULT_LEVEL: LevelFilter = LevelFilter::Warn;
/// Only Ruvi's own records are written: a library could log what the user
/// types or copies.
const OWN_TARGETS: &str = "ruvi";

/// Starts logging to `paths.log_file()` (`~/.local/state/ruvi/ruvi.log`).
///
/// Logs never go to `stderr`, so the terminal is never corrupted.
pub fn init_logging(paths: &XdgPaths) -> Result<(), ConfigError> {
    init_logging_to_path(&paths.log_file())
}

/// Starts logging to `log_path` (`0o700` dir, `0o600` file), as `RUVI_LOG`
/// asks. Safe to call again: the first logger stays.
pub fn init_logging_to_path(log_path: &Path) -> Result<(), ConfigError> {
    let file = open_private(log_path)?;
    let filter = std::env::var(LEVEL_VARIABLE)
        .ok()
        .and_then(|asked| Filter::parse(&asked))
        .unwrap_or_default();
    let max = filter.max_level();
    if log::set_boxed_logger(Box::new(FileLog { file, filter })).is_ok() {
        log::set_max_level(max);
    }
    Ok(())
}

fn open_private(log_path: &Path) -> Result<File, ConfigError> {
    if let Some(parent) = log_path.parent()
        && !parent.as_os_str().is_empty()
    {
        create_private_dir(parent)?;
    }

    let mut opts = OpenOptions::new();
    opts.create(true).append(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let file = opts.open(log_path)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        file.set_permissions(fs::Permissions::from_mode(0o600))?;
    }
    Ok(file)
}

/// The levels `RUVI_LOG` asks for.
#[derive(Debug, PartialEq, Eq)]
struct Filter {
    /// `(start of a target, level)`; the longest start that matches wins.
    rules: Vec<(String, LevelFilter)>,
}

impl Default for Filter {
    fn default() -> Self {
        Self {
            rules: vec![(String::new(), DEFAULT_LEVEL)],
        }
    }
}

impl Filter {
    /// Reads a comma separated list of `level`, `target` (all its levels) and
    /// `target=level`. `None` if it is empty or any part of it is wrong.
    fn parse(asked: &str) -> Option<Self> {
        let mut rules: Vec<(String, LevelFilter)> = Vec::new();
        for part in asked.split(',').map(str::trim).filter(|p| !p.is_empty()) {
            let (target, level) = match part.split_once('=') {
                Some((target, "")) => (target, LevelFilter::Trace),
                Some((target, level)) => (target, level.parse().ok()?),
                None => part
                    .parse()
                    .map_or((part, LevelFilter::Trace), |level| ("", level)),
            };
            if !target
                .chars()
                .all(|c| c.is_alphanumeric() || matches!(c, '_' | '-' | ':'))
            {
                return None;
            }
            rules.retain(|(known, _)| known != target);
            rules.push((target.to_owned(), level));
        }
        (!rules.is_empty()).then_some(Self { rules })
    }

    fn level_of(&self, target: &str) -> LevelFilter {
        self.rules
            .iter()
            .filter(|(start, _)| target.starts_with(start.as_str()))
            .max_by_key(|(start, _)| start.len())
            .map_or(LevelFilter::Off, |&(_, level)| level)
    }

    fn max_level(&self) -> LevelFilter {
        let levels = self.rules.iter().map(|&(_, level)| level);
        levels.max().unwrap_or(LevelFilter::Off)
    }
}

struct FileLog {
    file: File,
    filter: Filter,
}

impl Log for FileLog {
    fn enabled(&self, metadata: &Metadata<'_>) -> bool {
        let target = metadata.target();
        target.starts_with(OWN_TARGETS) && metadata.level() <= self.filter.level_of(target)
    }

    fn log(&self, record: &Record<'_>) {
        if self.enabled(record.metadata()) {
            // One write, so that lines of two Ruvis don't mix. A line that
            // can't be written has nowhere to be reported.
            let _ = (&self.file).write_all(line(record, SystemTime::now()).as_bytes());
        }
    }

    fn flush(&self) {}
}

fn line(record: &Record<'_>, now: SystemTime) -> String {
    let mut line = format!("{} {:>5} ", utc(now), record.level());
    push_visible(&mut line, record.target());
    line.push_str(": ");
    push_visible(&mut line, &record.args().to_string());
    line.push('\n');
    line
}

fn push_visible(line: &mut String, text: &str) {
    for ch in text.chars() {
        if is_invisible(ch) {
            let _ = write!(line, "<U+{:04X}>", u32::from(ch));
        } else {
            line.push(ch);
        }
    }
}

/// `time` in UTC, as `2026-01-31T12:00:00.000000Z`.
fn utc(time: SystemTime) -> String {
    let since = time.duration_since(UNIX_EPOCH).unwrap_or_default();
    let secs = since.as_secs();
    let (year, month, day) = date(secs / 86_400);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}.{:06}Z",
        secs / 3600 % 24,
        secs / 60 % 60,
        secs % 60,
        since.subsec_micros()
    )
}

/// The date `days` after 1970-01-01 (Howard Hinnant's `civil_from_days`,
/// which counts years from March in eras of 400).
const fn date(days: u64) -> (u64, u64, u64) {
    let days = days + 719_468;
    let era = days / 146_097;
    let of_era = days % 146_097;
    let year_of_era = (of_era - of_era / 1460 + of_era / 36_524 - of_era / 146_096) / 365;
    let of_year = of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let from_march = (5 * of_year + 2) / 153;
    let day = of_year - (153 * from_march + 2) / 5 + 1;
    let month = if from_march < 10 {
        from_march + 3
    } else {
        from_march - 9
    };
    let year = era * 400 + year_of_era + if month <= 2 { 1 } else { 0 };
    (year, month, day)
}

#[cfg(test)]
#[path = "log_file_tests.rs"]
mod tests;
