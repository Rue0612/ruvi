//! What the panel of a quickfix or location list shows: a title, counts and
//! one row for each entry in view.

use std::collections::BTreeSet;
use std::path::Path;

use crate::quickfix::{DiagSeverity, QuickfixEntry};

/// Title of the list `<leader>q` fills with the file's diagnostics.
pub const PROBLEMS_TITLE: &str = "Problems";

/// Most entries a panel is opened tall enough to show.
pub const LIST_PANEL_ROWS: u16 = 10;

/// Shortest window in which the panel has its empty rows and its keys.
const ROOMY_HEIGHT: u16 = 8;

/// Rows of a list window of `height` rows above and under its entries.
#[must_use]
pub const fn list_chrome(height: u16) -> (u16, u16) {
    if height >= ROOMY_HEIGHT {
        (3, 3)
    } else if height >= 2 {
        (1, 0)
    } else {
        (0, 0)
    }
}

/// One entry of a panel.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ListRow {
    /// Of a problem; `None` for a place, such as a reference.
    pub severity: Option<DiagSeverity>,
    /// Where it is: the file, unless all are in one, then line and column.
    pub place: String,
    /// The message or the line found.
    pub text: String,
    /// Diagnostic code (`E0308`), if it has one.
    pub code: Option<String>,
}

/// The panel of a list window.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ListPanel {
    /// What the list holds.
    pub title: String,
    /// How many there are.
    pub beside: String,
    /// The entries in view.
    pub rows: Vec<ListRow>,
}

impl ListPanel {
    /// The panel of `entries`, showing `count` of them from `first`. Paths
    /// are shown from `root` when they are inside it.
    #[must_use]
    pub fn new(
        title: &str,
        entries: &[QuickfixEntry],
        (first, count): (usize, usize),
        root: Option<&Path>,
    ) -> Self {
        let problems = title == PROBLEMS_TITLE;
        let rows = entries
            .iter()
            .skip(first)
            .take(count)
            .map(|entry| {
                let at = format!("{}:{}", entry.row.0 + 1, entry.col + 1);
                let place = if problems {
                    at
                } else {
                    let path = root
                        .and_then(|root| entry.path.strip_prefix(root).ok())
                        .unwrap_or(&entry.path);
                    format!("{} {at}", path.display())
                };
                ListRow {
                    severity: problems.then_some(entry.severity),
                    place,
                    text: entry.text.clone(),
                    code: entry.code.clone(),
                }
            })
            .collect();
        Self {
            title: title.to_owned(),
            beside: if problems {
                severity_counts(entries)
            } else {
                place_counts(entries)
            },
            rows,
        }
    }
}

/// `1 error   2 warnings`, leaving out the severities with none.
fn severity_counts(entries: &[QuickfixEntry]) -> String {
    [
        (DiagSeverity::Error, "error"),
        (DiagSeverity::Warning, "warning"),
        (DiagSeverity::Info, "info"),
        (DiagSeverity::Hint, "hint"),
    ]
    .into_iter()
    .filter_map(|(severity, name)| {
        let n = entries.iter().filter(|e| e.severity == severity).count();
        let plural = if n == 1 || severity == DiagSeverity::Info {
            ""
        } else {
            "s"
        };
        (n > 0).then(|| format!("{n} {name}{plural}"))
    })
    .collect::<Vec<_>>()
    .join("   ")
}

/// `2 in 1 file`.
fn place_counts(entries: &[QuickfixEntry]) -> String {
    let files: BTreeSet<&Path> = entries.iter().map(|e| e.path.as_path()).collect();
    let plural = if files.len() == 1 { "" } else { "s" };
    format!("{} in {} file{plural}", entries.len(), files.len())
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;
    use crate::coords::BufferRow;

    fn entry(path: &str, severity: DiagSeverity) -> QuickfixEntry {
        QuickfixEntry {
            path: PathBuf::from(path),
            buffer_id: None,
            row: BufferRow(14),
            col: 8,
            text: "unused".to_owned(),
            severity,
            code: None,
        }
    }

    #[test]
    fn problems_count_severities_and_leave_out_the_file() {
        let entries = [
            entry("/p/a.rs", DiagSeverity::Warning),
            entry("/p/a.rs", DiagSeverity::Error),
            entry("/p/a.rs", DiagSeverity::Warning),
        ];
        let panel = ListPanel::new(PROBLEMS_TITLE, &entries, (1, 1), None);
        assert_eq!(panel.beside, "1 error   2 warnings");
        assert_eq!(panel.rows.len(), 1);
        assert_eq!(panel.rows[0].place, "15:9");
        assert_eq!(panel.rows[0].severity, Some(DiagSeverity::Error));
    }

    #[test]
    fn places_name_the_file_from_the_root() {
        let entries = [entry("/p/src/a.rs", DiagSeverity::Info)];
        let panel = ListPanel::new("References", &entries, (0, 5), Some(Path::new("/p")));
        assert_eq!(panel.beside, "1 in 1 file");
        assert_eq!(panel.rows[0].place, "src/a.rs 15:9");
        assert_eq!(panel.rows[0].severity, None);
    }
}
