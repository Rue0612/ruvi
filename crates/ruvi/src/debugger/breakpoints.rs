//! The breakpoints that the debugger has, kept like the editor's.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use ruvi_core::editor::{EditorState, PlacedBreakpoint};
use ruvi_protocols::dap::types::SourceBreakpoint;
use ruvi_protocols::dap::worker::Order;
use ruvi_protocols::dap::{FileBreakpoints, Step};

use super::run::{NOT_STOPPED, Run};
use crate::lsp::trust::real_path;

/// Breakpoints by the real path of the file.
pub(super) type SentBreakpoints = BTreeMap<PathBuf, Vec<SourceBreakpoint>>;

/// The debugger counts lines from 1.
fn line_of(row: usize) -> u32 {
    u32::try_from(row + 1).unwrap_or(u32::MAX)
}

fn canonical_path(path: &Path) -> PathBuf {
    #[cfg(test)]
    super::view::metrics::record_real_path();
    real_path(path)
}

/// `breakpoints` as the debugger takes them, by the real path of the file.
pub(super) fn by_file(breakpoints: &[PlacedBreakpoint<'_>]) -> SentBreakpoints {
    let mut files: SentBreakpoints = BTreeMap::new();
    let mut resolved: BTreeMap<&Path, PathBuf> = BTreeMap::new();
    // One that waits for the user's yes never reaches the debugger.
    for placed in breakpoints.iter().filter(|p| !p.breakpoint.waiting) {
        let point = placed.breakpoint.clone();
        let real = resolved
            .entry(placed.path)
            .or_insert_with(|| canonical_path(placed.path));
        let file = if let Some(file) = files.get_mut(real.as_path()) {
            file
        } else {
            files.entry(real.clone()).or_default()
        };
        file.push(SourceBreakpoint {
            line: line_of(placed.row),
            condition: point.condition,
            hit_condition: point.hits,
            log_message: point.message,
        });
    }
    files
}

impl Run {
    pub(super) fn set_until(&mut self, until: Option<(PathBuf, u32)>) {
        if self.until != until {
            self.until = until;
            self.until_revision = self.until_revision.wrapping_add(1);
        }
    }

    /// Goes on until the program reaches the cursor's line, or a breakpoint.
    pub(super) fn run_to_cursor(&mut self, editor: &EditorState) {
        let Some(path) = editor.active_buffer().path() else {
            return self.say(NOT_STOPPED);
        };
        if self.stopped.is_some() {
            let row = editor.cursor_row_byte_col().0.0;
            self.set_until(Some((canonical_path(path), line_of(row))));
            self.send_breakpoints(editor);
        }
        self.step(Step::Continue);
    }

    /// The breakpoints the debugger should have now.
    pub(super) fn wanted_breakpoints(&self, editor: &EditorState) -> SentBreakpoints {
        let mut now = by_file(&editor.breakpoints());
        if let Some((path, line)) = &self.until {
            let points = now.entry(path.clone()).or_default();
            // A condition of the user on that line doesn't count now.
            points.retain(|point| point.line != *line);
            points.push(SourceBreakpoint {
                line: *line,
                ..SourceBreakpoint::default()
            });
        }
        now
    }

    /// Sends the breakpoints that changed since the last time.
    pub(super) fn send_breakpoints(&mut self, editor: &EditorState) {
        if !self.has_debugger() {
            return;
        }
        let key = (editor.breakpoints_revision(), self.until_revision);
        if self.synced_breakpoints == Some(key) {
            return;
        }
        #[cfg(test)]
        super::view::metrics::record_breakpoint_sync();
        let now = self.wanted_breakpoints(editor);
        let files: BTreeSet<&PathBuf> = now.keys().chain(self.sent.keys()).collect();
        for path in files {
            if now.get(path) != self.sent.get(path) {
                self.order(Order::SetBreakpoints(FileBreakpoints {
                    path: path.clone(),
                    breakpoints: now.get(path).cloned().unwrap_or_default(),
                }));
            }
        }
        self.sent = now;
        self.synced_breakpoints = Some(key);
    }
}
