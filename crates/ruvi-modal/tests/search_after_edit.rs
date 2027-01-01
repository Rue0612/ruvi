#![forbid(unsafe_code)]
//! The colors of a search stay on the matches when the text changes.

use ruvi_core::coords::BufferRow;
use ruvi_core::editor::EditorState;
use ruvi_modal::{KeySequence, ModalEngine, ScopeContext};

/// Rows, each with a text that has the color of a match.
type Colored = Vec<(usize, String)>;

struct Session {
    engine: ModalEngine,
    editor: EditorState,
}

impl Session {
    fn new(text: &str) -> Self {
        let mut editor = EditorState::new();
        editor.open_text(text, None);
        editor.set_viewport(40, 10);
        Self {
            engine: ModalEngine::new(),
            editor,
        }
    }

    fn keys(&mut self, keys: &str) -> &mut Self {
        for &key in KeySequence::parse(keys).unwrap().as_slice() {
            let ctx = ScopeContext::new(self.editor.active_buffer_id());
            for action in self.engine.handle_key(key, &ctx) {
                self.engine
                    .execute_action(action, &mut self.editor)
                    .unwrap();
            }
        }
        self
    }

    /// The colored texts of each row, and the count of the statusline, in the
    /// next frame.
    fn colored(&mut self) -> (Colored, Option<(usize, usize)>) {
        self.engine.follow_active_buffer(&mut self.editor);
        let snap = self.editor.render_snapshot("NORMAL", None, None);
        let window = &snap.windows[0];
        let rope = self.editor.active_buffer().rope();
        let text = |row: BufferRow, (start, end): (usize, usize)| {
            let line = rope.line(row.0).to_string();
            (row.0, line[start..end].to_owned())
        };
        let rows = window.search_highlights.iter();
        let colored = rows.flat_map(|(&row, found)| found.iter().map(move |&at| text(row, at)));
        (colored.collect(), window.search_match_count)
    }
}

fn on(rows: &[usize]) -> Colored {
    rows.iter().map(|&row| (row, "foo".to_owned())).collect()
}

#[test]
fn the_colors_move_with_the_text() {
    let mut s = Session::new("a foo b foo\nfoo\n");
    s.keys("/foo<CR>0");
    for (edit, rows, total) in [
        ("x", vec![0, 0, 1], 3),
        ("Onew<Esc>", vec![1, 1, 2], 3),
        ("u", vec![0, 0, 1], 3),
        ("iab", vec![0, 0, 1], 3),
        ("<Esc>ggdd", vec![0], 1),
    ] {
        let (colored, count) = s.keys(edit).colored();
        assert_eq!(colored, on(&rows), "after {edit}");
        assert_eq!(count.map(|(_, total)| total), Some(total), "after {edit}");
    }
}

#[test]
fn a_match_typed_or_broken_changes_its_color_at_once() {
    let mut s = Session::new("foo bar\n");
    assert_eq!(s.keys("/foo<CR>Afo").colored().0, on(&[0]));
    assert_eq!(s.keys("o").colored().0, on(&[0, 0]));
    assert_eq!(s.keys("<Esc>0x").colored().0, on(&[0]));
}

#[test]
fn a_cleared_highlight_stays_off_when_the_text_changes() {
    let mut s = Session::new("a foo\n");
    s.keys("/foo<CR>:noh<CR>0x");
    assert_eq!(s.colored(), (vec![], None));
}
