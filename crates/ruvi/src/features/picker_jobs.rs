//! The picker's background work: the project index and the live text search.

use std::path::Path;
use std::sync::Arc;
#[cfg(test)]
use std::time::Duration;

use super::files::FilesSource;
use super::grep::GrepSource;
use super::worker::WorkerResult;
use super::{CachedIndex, Picker};
use crate::file_index::FileIndex;

impl Picker {
    /// Returns the cached index for `self.root` (if any) and starts a background
    /// scan when uncached or marked stale.
    pub(super) fn prepare_index(&mut self) -> (Option<Arc<FileIndex>>, bool) {
        let (cached, needs_scan) = match self.index_cache.get(&self.root) {
            Some(entry) => (Some(Arc::clone(&entry.index)), entry.stale),
            None => (None, true),
        };
        if needs_scan && self.scanning_root.as_ref() != Some(&self.root) {
            self.active_scan_gen = self.worker.submit_scan(self.root.clone());
            self.scanning_root = Some(self.root.clone());
        }
        let scanning = needs_scan || self.scanning_root.as_ref() == Some(&self.root);
        (cached, scanning)
    }

    /// Marks any cached index covering `path` as stale so the next open refreshes it.
    pub fn invalidate_path(&mut self, path: &Path) {
        let mut matched = false;
        for (root, entry) in &mut self.index_cache {
            if path.starts_with(root) {
                entry.stale = true;
                matched = true;
            }
        }
        if !matched {
            self.invalidate_all();
        }
    }

    /// Marks every cached root index as stale so the next open refreshes it.
    pub fn invalidate_all(&mut self) {
        for entry in self.index_cache.values_mut() {
            entry.stale = true;
        }
    }

    /// Drains completed background scan and grep jobs; returns `true` if UI state changed.
    pub fn poll(&mut self) -> bool {
        let mut changed = self.take_changes();
        for result in self.worker.take_results() {
            match result {
                WorkerResult::Scanned {
                    root,
                    index,
                    generation,
                } => {
                    self.index_cache.insert(
                        root.clone(),
                        CachedIndex {
                            index: Arc::clone(&index),
                            stale: false,
                        },
                    );
                    if self.scanning_root.as_ref() == Some(&root)
                        && generation == self.active_scan_gen
                    {
                        self.scanning_root = None;
                    }
                    if root == self.root {
                        changed |= self.apply_scanned_index(index);
                    }
                }
                WorkerResult::Grepped {
                    needle,
                    results,
                    generation,
                } => {
                    if let Some(grep) = self.source_as_mut::<GrepSource>()
                        && grep.apply_results(needle, results, generation)
                    {
                        self.select_first();
                        changed = true;
                    }
                }
            }
        }
        changed
    }

    fn apply_scanned_index(&mut self, index: Arc<FileIndex>) -> bool {
        let query = self.query.clone();
        let chosen = self.selected;
        if let Some(files) = self.source_as_mut::<FilesSource>() {
            let row = files.set_index(index, &query, chosen);
            // On the first row nothing was chosen yet: the best match stays there.
            match row.filter(|_| chosen > 0 && self.restoring.is_none()) {
                Some(row) => self.selected = row,
                None => self.select_first(),
            }
            return true;
        }
        if let Some(grep) = self.source_as_mut::<GrepSource>()
            && !grep.is_of_open_files()
        {
            grep.set_index(index, &query);
            self.dispatch_pending_grep(true);
            return true;
        }
        false
    }

    pub(super) fn dispatch_pending_grep(&mut self, immediate: bool) {
        let (pending, cancel) = {
            let Some(grep) = self.source_as_mut::<GrepSource>() else {
                return;
            };
            (grep.take_pending_search(), grep.take_needs_cancel())
        };
        if let Some(req) = pending {
            let generation = self
                .worker
                .submit_grep(req.index, req.needle, req.only, immediate);
            if let Some(grep) = self.source_as_mut::<GrepSource>() {
                grep.set_active_generation(generation);
            }
        } else if cancel {
            self.worker.cancel_grep();
            if let Some(grep) = self.source_as_mut::<GrepSource>() {
                grep.set_active_generation(0);
            }
        }
    }

    /// Deterministically drains all in-flight background scans and grep jobs.
    #[cfg(test)]
    pub(crate) fn wait_for_idle(&mut self) {
        loop {
            self.worker.wait_idle();
            let changed = self.poll();
            if self.worker.is_idle() && !changed {
                return;
            }
        }
    }

    #[cfg(test)]
    pub(crate) const fn worker_started(&self) -> bool {
        self.worker.is_started()
    }

    /// Configures grep debounce duration in tests.
    #[cfg(test)]
    pub(crate) fn set_grep_debounce(&self, debounce: Duration) {
        self.worker.set_grep_debounce(debounce);
    }

    /// Pauses or resumes the background worker in tests to inspect loading states.
    #[cfg(test)]
    pub(crate) fn set_worker_paused(&self, paused: bool) {
        self.worker.set_paused(paused);
    }
}
