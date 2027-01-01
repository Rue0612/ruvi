//! The worst problem that language servers found in each file, open or not.
//! The file tree marks the files with it.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use ruvi_core::diagnostics::DiagnosticSeverity;
use ruvi_protocols::lsp::diagnostics::severity_from_lsp;
use ruvi_protocols::lsp::sync::{ClosedFileProblems, DiagnosticsUpdate};

/// By file, and then by server. Files without problems aren't here.
#[derive(Debug, Default)]
pub struct FileProblems(BTreeMap<PathBuf, BTreeMap<String, DiagnosticSeverity>>);

impl FileProblems {
    /// Takes what a server said about an open file.
    pub(super) fn open_file(&mut self, update: &DiagnosticsUpdate) {
        let severities = update.items.iter().map(|d| d.severity);
        self.record(ClosedFileProblems {
            path: update.path.clone(),
            server: update.server.clone(),
            worst: severities.map(severity_from_lsp).min(),
        });
    }

    /// Replaces what the same server said about the file. Returns whether
    /// that changed anything.
    pub(crate) fn record(&mut self, news: ClosedFileProblems) -> bool {
        let Some(worst) = news.worst else {
            let Some(servers) = self.0.get_mut(&news.path) else {
                return false;
            };
            let changed = servers.remove(&news.server).is_some();
            if servers.is_empty() {
                self.0.remove(&news.path);
            }
            return changed;
        };
        let servers = self.0.entry(news.path).or_default();
        servers.insert(news.server, worst) != Some(worst)
    }

    /// Forgets what `server` said, or everything: it stopped, and says it
    /// again once it runs.
    pub(super) fn forget_server(&mut self, server: Option<&str>) {
        self.0.retain(|_, servers| {
            servers.retain(|name, _| server.is_some_and(|gone| gone != name));
            !servers.is_empty()
        });
    }

    /// Forgets the file or folder `path`, which is not there any more.
    pub(crate) fn forget_path(&mut self, path: &Path) {
        self.0.retain(|file, _| !file.starts_with(path));
    }

    /// Each file with its worst problem.
    pub(crate) fn worst(&self) -> impl Iterator<Item = (&Path, DiagnosticSeverity)> {
        self.0
            .iter()
            .filter_map(|(path, servers)| Some((path.as_path(), *servers.values().min()?)))
    }
}

#[cfg(test)]
mod tests {
    use DiagnosticSeverity::{Error, Hint, Warn};

    use super::*;

    fn news(path: &str, server: &str, worst: Option<DiagnosticSeverity>) -> ClosedFileProblems {
        ClosedFileProblems {
            path: path.into(),
            server: server.into(),
            worst,
        }
    }

    fn shown(problems: &FileProblems) -> Vec<(&str, DiagnosticSeverity)> {
        let worst = problems.worst();
        worst.map(|(p, s)| (p.to_str().unwrap(), s)).collect()
    }

    #[test]
    fn the_worst_of_all_servers_counts_until_each_takes_it_back() {
        let mut problems = FileProblems::default();
        assert!(problems.record(news("/w/a.rs", "one", Some(Error))));
        assert!(problems.record(news("/w/a.rs", "two", Some(Warn))));
        assert!(!problems.record(news("/w/a.rs", "two", Some(Warn))));
        assert_eq!(shown(&problems), [("/w/a.rs", Error)]);

        assert!(problems.record(news("/w/a.rs", "one", None)));
        assert_eq!(shown(&problems), [("/w/a.rs", Warn)]);
        assert!(problems.record(news("/w/a.rs", "two", None)));
        assert!(!problems.record(news("/w/a.rs", "two", None)));
        assert_eq!(shown(&problems), []);
    }

    #[test]
    fn a_stopped_server_and_a_folder_that_went_leave_no_marks() {
        let mut problems = FileProblems::default();
        problems.record(news("/w/a.rs", "one", Some(Error)));
        problems.record(news("/w/a.rs", "two", Some(Hint)));
        problems.record(news("/w/src/b.rs", "one", Some(Error)));
        problems.record(news("/w/src.rs", "two", Some(Warn)));

        problems.forget_path(Path::new("/w/src"));
        assert_eq!(shown(&problems), [("/w/a.rs", Error), ("/w/src.rs", Warn)]);
        problems.forget_server(Some("one"));
        assert_eq!(shown(&problems), [("/w/a.rs", Hint), ("/w/src.rs", Warn)]);
        problems.forget_server(None);
        assert_eq!(shown(&problems), []);
    }
}
