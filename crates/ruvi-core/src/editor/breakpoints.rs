//! The breakpoints of every file, open or closed (`:help debug`).

use std::collections::BTreeMap;
use std::path::Path;

use super::{BufferId, BufferRow, EditorState, WindowState, visible_buffer_rows};
use crate::breakpoints::{Breakpoint, BreakpointKind};
use crate::buffer::Buffer;

/// One breakpoint and where it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PlacedBreakpoint<'a> {
    /// Its file.
    pub path: &'a Path,
    /// 0-based row.
    pub row: usize,
    /// When it stops.
    pub breakpoint: &'a Breakpoint,
}

impl EditorState {
    /// Puts a plain breakpoint on the cursor's line, or takes away the one
    /// there. Returns `false` when the text is not a file's.
    pub fn toggle_breakpoint(&mut self) -> bool {
        let id = self.active_buffer_id();
        if !self.takes_breakpoints(id) {
            return false;
        }
        let row = self.cursor_row_byte_col().0.0;
        let new = self.breakpoint_at_cursor().is_none();
        self.set_breakpoint(id, row, new.then(Breakpoint::default));
        true
    }

    /// Whether buffer `id` can have breakpoints: it shows a file.
    #[must_use]
    pub fn takes_breakpoints(&self, id: BufferId) -> bool {
        let file = self.buffers.get(&id).is_some_and(|b| b.path().is_some());
        file && !self.is_scratch(id) && !self.is_draft(id)
    }

    /// Sets or takes away the breakpoint of `row` in buffer `id`.
    pub fn set_breakpoint(&mut self, id: BufferId, row: usize, breakpoint: Option<Breakpoint>) {
        let Some(buffer) = self.buffers.get_mut(&id) else {
            return;
        };
        let points = buffer.breakpoints_mut();
        match breakpoint {
            Some(breakpoint) => points.set(row, breakpoint),
            None => drop(points.remove(row)),
        }
    }

    /// The breakpoint on the cursor's line.
    #[must_use]
    pub fn breakpoint_at_cursor(&self) -> Option<&Breakpoint> {
        let row = self.cursor_row_byte_col().0.0;
        self.active_buffer().breakpoints().get(row)
    }

    /// Every breakpoint, by file and row.
    #[must_use]
    pub fn breakpoints(&self) -> Vec<PlacedBreakpoint<'_>> {
        let open = self.buffers.values();
        let open = open.filter_map(|b| Some((b.path()?.as_path(), b.breakpoints())));
        let closed = self.closed_breakpoints.iter();
        let mut all: Vec<_> = open
            .chain(closed.map(|(path, points)| (path.as_path(), points)))
            .flat_map(|(path, points)| {
                points
                    .iter()
                    .map(move |(row, breakpoint)| PlacedBreakpoint {
                        path,
                        row,
                        breakpoint,
                    })
            })
            .collect();
        all.sort_by_key(|p| (p.path, p.row));
        all
    }

    /// Remembers the breakpoints of a file that is being closed.
    pub(super) fn keep_breakpoints(&mut self, id: BufferId) {
        if let Some(buffer) = self.buffers.get_mut(&id)
            && !buffer.breakpoints().is_empty()
            && let Some(path) = buffer.path().cloned()
        {
            let points = std::mem::take(buffer.breakpoints_mut());
            self.closed_breakpoints.insert(path, points);
        }
    }

    /// Gives a file that is being opened the breakpoints it had when closed.
    pub(super) fn restore_breakpoints(&mut self, buffer: &mut Buffer) {
        let points = buffer
            .path()
            .and_then(|path| self.closed_breakpoints.remove(path));
        if let Some(mut points) = points {
            points.clamp(buffer.rope().len_lines());
            *buffer.breakpoints_mut() = points;
        }
    }
}

/// The breakpoints on the rows `win` shows.
pub(super) fn window_breakpoints(
    win: &WindowState,
    buf: &Buffer,
    height: u16,
) -> BTreeMap<BufferRow, BreakpointKind> {
    let rows = visible_buffer_rows(win, height);
    let points = buf.breakpoints().iter();
    points
        .filter(|(row, _)| win.options.signcolumn && rows.contains(row))
        .map(|(row, point)| (BufferRow(row), point.kind()))
        .collect()
}

#[cfg(test)]
#[path = "breakpoints_tests.rs"]
mod tests;
