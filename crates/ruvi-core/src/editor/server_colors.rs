//! Putting the language server's colors on buffers and into the snapshot.

use std::ops::Range;

use super::*;
use crate::coords::ByteIdx;
use crate::highlight::RowHighlights;
use crate::server_colors::{ColorSpan, ServerColors};
use crate::tx::Gravity;

impl EditorState {
    /// Replaces the server's colors of `id` inside `byte_range`. That range
    /// and `spans` are in the text of version `base`, and are carried to the
    /// current one. Returns whether the screen changed; `false` too when the
    /// buffer is gone or its history no longer reaches `base`.
    pub fn merge_server_colors(
        &mut self,
        id: BufferId,
        base: BufferVersion,
        byte_range: Range<usize>,
        spans: Vec<ColorSpan>,
    ) -> bool {
        let Some(buf) = self.buffers.get_mut(&id) else {
            return false;
        };
        let Some(changes) = buf.changes_since(base) else {
            return false;
        };
        let mut carried = ServerColors::default();
        carried.replace_in(&byte_range, spans);
        let mut start = ByteIdx(byte_range.start);
        let mut end = ByteIdx(byte_range.end);
        for change in changes {
            carried.apply(&change.changes);
            start = change.changes.map_offset(start, Gravity::Left);
            end = change.changes.map_offset(end, Gravity::Right);
        }
        let spans = carried.spans().to_vec();
        buf.server_colors_mut().replace_in(&(start.0..end.0), spans)
    }

    /// Takes the server's colors off `id`. Returns whether it had any.
    pub fn clear_server_colors(&mut self, id: BufferId) -> bool {
        self.buffers
            .get_mut(&id)
            .is_some_and(|buf| buf.server_colors_mut().clear())
    }
}

/// Paints the server's colors over the grammar's in the rows of `ranges`.
pub(super) fn paint_server_colors(
    buf: &Buffer,
    ranges: &[Range<usize>],
    rows: &mut BTreeMap<BufferRow, RowHighlights>,
) {
    let names = buf.server_colors();
    if names.spans().is_empty() {
        return;
    }
    let rope = buf.rope();
    for row in ranges.iter().cloned().flatten() {
        if row >= rope.len_lines() {
            break;
        }
        let bytes = rope.line_to_byte(row)..rope.line_to_byte(row + 1);
        let mut colors = rows.remove(&BufferRow(row)).unwrap_or_default();
        names.paint(&bytes, &mut colors);
        if !colors.is_empty() {
            rows.insert(BufferRow(row), colors);
        }
    }
}
