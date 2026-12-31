//! The breakpoints that the debugger has, kept like the editor's.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

use ruvi_core::editor::{EditorState, PlacedBreakpoint};
use ruvi_protocols::dap::types::SourceBreakpoint;
use ruvi_protocols::dap::worker::Order;
use ruvi_protocols::dap::{FileBreakpoints, Step};

use super::run::{NOT_STOPPED, Phase, Run};
use crate::lsp::trust::real_path;

/// Breakpoints by the real path of the file.
pub(super) type SentBreakpoints = BTreeMap<PathBuf, Vec<SourceBreakpoint>>;

/// The debugger counts lines from 1.
fn line_of(row: usize) -> u32 {
    u32::try_from(row + 1).unwrap_or(u32::MAX)
}

/// `breakpoints` as the debugger takes them, by the real path of the file.
pub(super) fn by_file(breakpoints: &[PlacedBreakpoint<'_>]) -> SentBreakpoints {
    let mut files: SentBreakpoints = BTreeMap::new();
    // One that waits for the user's yes never reaches the debugger.
    for placed in breakpoints.iter().filter(|p| !p.breakpoint.waiting) {
        let point = placed.breakpoint.clone();
        let file = files.entry(real_path(placed.path)).or_default();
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
    /// Goes on until the program reaches the cursor's line, or a breakpoint.
    pub(super) fn run_to_cursor(&mut self, editor: &EditorState) {
        let Some(path) = editor.active_buffer().path() else {
            return self.say(NOT_STOPPED);
        };
        if self.stopped.is_some() {
            let row = editor.cursor_row_byte_col().0.0;
            self.until = Some((real_path(path), line_of(row)));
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
        if !matches!(self.phase, Phase::On(_)) {
            return;
        }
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
    }
}
