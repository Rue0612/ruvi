//! Places remembered by line, such as the jumps of `<C-o>`, which stay on
//! their line while lines come and go above it, as in Vim.

use crate::coords::BufferRow;
use crate::tx::InputEdit;

/// Whether `edits` put any line somewhere else.
fn move_lines(edits: &[InputEdit]) -> bool {
    edits
        .iter()
        .any(|edit| edit.old_end_position.row != edit.new_end_position.row)
}

/// Where line `row` is after `edit`. A line that is gone leaves the place to
/// the one that took it.
const fn row_after(row: usize, edit: &InputEdit) -> usize {
    let (start, old_end, new_end) = (
        edit.start_position,
        edit.old_end_position,
        edit.new_end_position,
    );
    let whole_lines = start.column == 0 && old_end.column == 0 && new_end.column == 0;
    if row > old_end.row || (row == old_end.row && (row > start.row || whole_lines)) {
        row - old_end.row + new_end.row
    } else if row > start.row {
        start.row
    } else {
        row
    }
}

/// Moves `rows` along with `edits`, each in the coordinates the ones before
/// it left.
pub(crate) fn follow_lines<'a>(
    rows: impl IntoIterator<Item = &'a mut BufferRow>,
    edits: &[InputEdit],
) {
    if !move_lines(edits) {
        return;
    }
    for row in rows {
        row.0 = edits.iter().fold(row.0, row_after);
    }
}

#[cfg(test)]
#[path = "moved_lines_tests.rs"]
mod tests;
