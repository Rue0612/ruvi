//! What a service wrote to its log, to say why it didn't start.

use std::fs::File;
use std::io::{Read as _, Seek as _, SeekFrom};
use std::path::Path;

use ruvi_core::sandbox::{ReportLine, SandboxReport};

use crate::external_plugins::confirm::sanitize_line;

/// How much of the end of the log Ruvi reads.
const LOG_TAIL_BYTES: u64 = 4 * 1024;
/// Longest line of the log in a message, in characters.
const MAX_REASON_CHARS: usize = 300;

/// Ends `what` with the last line of the file at `log`, and where it is.
pub(crate) fn explain(log: &Path, what: &str) -> String {
    let reason = last_line(log).map_or_else(String::new, |line| format!(": {line}"));
    format!("{what}{reason} (log: {})", log.display())
}

/// The last line of the file at `path` that says something to the user.
fn last_line(path: &Path) -> Option<String> {
    let mut file = File::open(path).ok()?;
    let start = file.metadata().ok()?.len().saturating_sub(LOG_TAIL_BYTES);
    file.seek(SeekFrom::Start(start)).ok()?;
    let mut tail = Vec::new();
    file.take(LOG_TAIL_BYTES).read_to_end(&mut tail).ok()?;
    let tail = String::from_utf8_lossy(&tail);
    let said = tail.lines().rev().find_map(|line| {
        match SandboxReport::parse_line(line) {
            // The sandbox is fine, and says so to Ruvi alone.
            Some(ReportLine::Report(_)) => None,
            Some(ReportLine::Error(reason)) => Some(reason),
            None => (!line.trim().is_empty()).then(|| line.trim().to_owned()),
        }
    })?;
    let short: String = said.chars().take(MAX_REASON_CHARS).collect();
    Some(sanitize_line(&short))
}
