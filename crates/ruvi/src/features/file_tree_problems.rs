//! The mark of each file in the tree that has errors or warnings. A closed
//! folder has the worst mark of what is in it.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::path::PathBuf;

use ruvi_core::diagnostics::DiagnosticSeverity;

use super::{FileTree, FileTreeEntry};

/// The worst problem of each file, by full path.
#[derive(Debug, Default)]
pub(super) struct Problems(RefCell<BTreeMap<PathBuf, DiagnosticSeverity>>);

impl Problems {
    pub(super) fn of(&self, entry: &FileTreeEntry) -> Option<DiagnosticSeverity> {
        let files = self.0.borrow();
        if !entry.is_dir {
            return files.get(&entry.path).copied();
        }
        // An open folder shows the files themselves.
        if entry.expanded {
            return None;
        }
        // Paths are in order, so what is in a folder comes right after it.
        files
            .range(entry.path.clone()..)
            .take_while(|(path, _)| path.starts_with(&entry.path))
            .map(|(_, severity)| *severity)
            .min()
    }
}

impl FileTree {
    /// Takes the worst problem of each file, for the frame being drawn. Only
    /// errors and warnings are marked.
    pub fn show_problems(&self, mut files: BTreeMap<PathBuf, DiagnosticSeverity>) {
        files.retain(|_, severity| *severity <= DiagnosticSeverity::Warn);
        self.problems.0.replace(files);
    }
}

#[cfg(test)]
#[path = "file_tree_problems_tests.rs"]
mod tests;
