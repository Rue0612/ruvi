//! The places that use what is under the cursor, lit while it rests there.

use std::ops::Range;

use super::*;

/// Where the uses were asked for, and the uses.
#[derive(Debug)]
pub(super) struct WordUses {
    buffer: BufferId,
    version: BufferVersion,
    cursor: CharIdx,
    /// Sorted bytes that don't touch one another.
    ranges: Vec<Range<usize>>,
}

impl EditorState {
    /// Lights `ranges`, bytes of the active buffer, for as long as neither the
    /// cursor nor the text changes.
    pub fn set_word_uses(&mut self, mut ranges: Vec<Range<usize>>) {
        let len = self.active_buffer().rope().len_bytes();
        for range in &mut ranges {
            range.end = range.end.min(len);
        }
        ranges.sort_unstable_by_key(|range| (range.start, range.end));
        ranges.dedup_by(|next, kept| {
            let joined = next.start <= kept.end;
            if joined {
                kept.end = kept.end.max(next.end);
            }
            joined
        });
        self.word_uses = (!ranges.is_empty()).then(|| WordUses {
            buffer: self.active_buffer_id(),
            version: self.active_buffer().version(),
            cursor: self.cursor(),
            ranges,
        });
    }

    /// Puts out what is lit. Returns whether anything was.
    pub fn clear_word_uses(&mut self) -> bool {
        self.word_uses.take().is_some()
    }

    /// The bytes to light in each visible row of `win`, which shows `buf`.
    pub(super) fn window_word_uses(
        &self,
        win: &WindowState,
        buf: &Buffer,
        height: u16,
    ) -> BTreeMap<BufferRow, Vec<(usize, usize)>> {
        let Some(uses) = self.word_uses.as_ref().filter(|uses| {
            uses.buffer == win.buffer_id
                && uses.buffer == self.active_buffer_id()
                && uses.version == buf.version()
                && uses.cursor == self.cursor()
        }) else {
            return BTreeMap::new();
        };
        let rope = buf.rope();
        let rows = visible_buffer_rows(win, height);
        (rows.start..rows.end.min(rope.len_lines()))
            .filter_map(|row| {
                let (start, end) = (rope.line_to_byte(row), rope.line_to_byte(row + 1));
                let first = uses.ranges.partition_point(|range| range.end <= start);
                let found: Vec<_> = uses.ranges[first..]
                    .iter()
                    .take_while(|range| range.start < end)
                    .map(|range| (range.start.max(start) - start, range.end.min(end) - start))
                    .collect();
                (!found.is_empty()).then_some((BufferRow(row), found))
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::coords::ByteIdx;
    use crate::tx::{ChangeSet, Edit, TxOrigin};

    fn lit(editor: &EditorState) -> Vec<(usize, Vec<(usize, usize)>)> {
        let snapshot = editor.render_snapshot("NORMAL", None, None);
        let rows = snapshot.windows[0].word_uses.iter();
        rows.map(|(row, ranges)| (row.0, ranges.clone())).collect()
    }

    fn editor() -> EditorState {
        let mut editor = EditorState::new();
        editor.open_text("let a = 1;\nb(a, a);\n", None);
        editor.sync_visible_viewports(40, 10, |_, _| 0);
        editor
    }

    #[test]
    fn uses_are_lit_by_row_until_the_cursor_moves() {
        let mut editor = editor();
        // In any order, and one of them twice.
        editor.set_word_uses(vec![16..17, 4..5, 13..14, 4..5]);
        let all = vec![(0, vec![(4, 5)]), (1, vec![(2, 3), (5, 6)])];
        assert_eq!(lit(&editor), all);
        editor.set_cursor(CharIdx(2));
        assert_eq!(lit(&editor), []);
    }

    #[test]
    fn a_change_of_the_text_puts_them_out() {
        let mut editor = editor();
        editor.set_word_uses(vec![4..5, 13..14]);
        let edit = Edit::new(ByteIdx(11), ByteIdx(11), "x");
        let edit = ChangeSet::single(edit, editor.active_buffer().rope()).unwrap();
        let edit = Transaction::new(edit, None, None, None, TxOrigin::User);
        editor.commit_active(edit).unwrap();
        assert_eq!(lit(&editor), []);
    }

    /// Why: a server may name more than a word, or a place past the end.
    #[test]
    fn a_range_over_several_rows_is_cut_into_them() {
        let mut editor = editor();
        editor.set_word_uses(vec![8..13, 19..900]);
        let cut = vec![(0, vec![(8, 11)]), (1, vec![(0, 2), (8, 9)])];
        assert_eq!(lit(&editor), cut);
    }
}
