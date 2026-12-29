//! The rows `:g` still has to visit, followed through the edits it makes.

use ruvi_core::tx::InputEdit;

/// Rows in order. Edits above all of them, the usual case, cost the same for
/// any number of rows.
pub(super) struct MarkedRows {
    /// Rows still to visit, the next one last, each less `shift`.
    rows: Vec<isize>,
    shift: isize,
}

impl MarkedRows {
    /// `rows` in ascending order.
    pub(super) fn new(rows: Vec<usize>) -> Self {
        let mut rows: Vec<isize> = rows.into_iter().map(usize::cast_signed).collect();
        rows.reverse();
        Self { rows, shift: 0 }
    }

    pub(super) fn next(&mut self) -> Option<usize> {
        let row = self.rows.pop()? + self.shift;
        usize::try_from(row).ok()
    }

    /// How many of the rows are at `row` or below it.
    fn count_from(&self, row: usize) -> usize {
        let row = row.cast_signed() - self.shift;
        self.rows.partition_point(|&marked| marked >= row)
    }

    /// Moves the rows with their lines and drops the ones whose line is gone.
    pub(super) fn follow(&mut self, edit: &InputEdit) {
        let start = edit.start_position.row;
        let old_end = edit.old_end_position.row;
        let new_end = edit.new_end_position.row;
        let delta = new_end.cast_signed() - old_end.cast_signed();
        if delta == 0 {
            return;
        }
        // An edit from the start of a line replaces that line too, and leaves
        // the one it ends in.
        let whole_lines = usize::from(edit.start_position.column == 0);
        let first_gone = (new_end + 1 - whole_lines).max(start + 1 - whole_lines);
        let first_kept = (old_end + 1 - whole_lines).max(first_gone);
        let kept = self.count_from(if delta < 0 {
            first_kept
        } else {
            old_end + 1 - whole_lines
        });
        if delta < 0 {
            let gone = self.count_from(first_gone);
            self.rows.drain(kept..gone);
        }
        // Shift the smaller side.
        if kept * 2 > self.rows.len() {
            self.shift += delta;
            for row in &mut self.rows[kept..] {
                *row -= delta;
            }
        } else {
            for row in &mut self.rows[..kept] {
                *row += delta;
            }
        }
    }
}

#[cfg(test)]
#[path = "marked_rows_tests.rs"]
mod tests;
