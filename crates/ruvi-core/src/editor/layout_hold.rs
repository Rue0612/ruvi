//! One layout of the window for a command that makes many changes: laying it
//! out after each one costs as many times the size of the file.

use super::{
    BufferEdits, EditorState, WindowState, ensure_cursor_visible_in_window,
    rebuild_window_display_map_with_edits,
};
use crate::tx::InputEdit;

/// The changes that a window whose layout is held still has to show.
#[derive(Clone, Debug, Default)]
pub(super) struct HeldLayout {
    edits: Vec<InputEdit>,
    /// The whole text was replaced.
    reset: bool,
}

impl WindowState {
    /// Keeps `edits` for later when the layout is held.
    pub(super) fn holds_layout(&mut self, edits: Option<BufferEdits<'_>>) -> bool {
        let Some(held) = &mut self.held_layout else {
            return false;
        };
        match edits {
            Some(BufferEdits::Incremental(edits)) => held.edits.extend_from_slice(edits),
            Some(BufferEdits::Reset) => held.reset = true,
            None => {}
        }
        true
    }
}

impl EditorState {
    /// Leaves the windows on the active buffer as they are laid out until
    /// [`Self::release_layout`]. Meanwhile nothing may ask where a line is on
    /// the screen. Returns `false` when they are held already.
    pub fn hold_layout(&mut self) -> bool {
        if self.active_window().held_layout.is_some() {
            return false;
        }
        let buffer = self.active_buffer_id();
        for win in self.windows.values_mut() {
            if win.buffer_id == buffer {
                win.held_layout = Some(HeldLayout::default());
            }
        }
        true
    }

    /// Lays out the windows that [`Self::hold_layout`] held, and scrolls them
    /// to their cursor. Returns `false` when none was held.
    pub fn release_layout(&mut self) -> bool {
        let mut released = false;
        for win in self.windows.values_mut() {
            let Some(held) = win.held_layout.take() else {
                continue;
            };
            released = true;
            if let Some(buf) = self.buffers.get(&win.buffer_id) {
                let edits = if held.reset {
                    BufferEdits::Reset
                } else {
                    BufferEdits::Incremental(&held.edits)
                };
                rebuild_window_display_map_with_edits(win, buf, Some(edits));
                ensure_cursor_visible_in_window(win, buf);
            }
        }
        released
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::coords::{ByteIdx, CharIdx};
    use crate::tx::{ChangeSet, Edit, Transaction, TxOrigin};

    fn insert(editor: &mut EditorState, at: usize, text: &str) {
        let edit = Edit::new(ByteIdx(at), ByteIdx(at), text);
        let changes = ChangeSet::single(edit, editor.active_buffer().rope()).unwrap();
        let tx = Transaction::new(changes, None, None, None, TxOrigin::User);
        editor.commit_active(tx).unwrap();
    }

    #[test]
    fn a_released_window_looks_as_if_it_was_never_held() {
        let change = |editor: &mut EditorState| {
            insert(editor, 2, "x\ny\n");
            insert(editor, 0, "top\n");
            editor.set_cursor(CharIdx(12));
        };
        let text = "a\nb\nc\nd\ne\nf\n";
        let mut plain = EditorState::new();
        plain.open_text(text, None);
        plain.close_fold_range(3, 4);
        let mut held = EditorState::new();
        held.open_text(text, None);
        held.close_fold_range(3, 4);

        change(&mut plain);
        assert!(held.hold_layout());
        assert!(!held.hold_layout(), "held once");
        change(&mut held);
        assert!(held.release_layout());
        assert!(!held.release_layout(), "released once");

        let rows = |editor: &EditorState| {
            let map = editor.active_window().display_map();
            (0..map.visual_line_count())
                .map(|row| map.visual_row(crate::coords::VisualRow(row)).cloned())
                .collect::<Vec<_>>()
        };
        assert_eq!(rows(&held), rows(&plain));
        assert_eq!(held.closed_fold_at(6), Some((6, 7)));
        assert_eq!(held.closed_fold_at(6), plain.closed_fold_at(6));
        assert_eq!(
            held.active_window().top_visual_row,
            plain.active_window().top_visual_row
        );
    }
}
