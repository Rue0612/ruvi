#![forbid(unsafe_code)]
//! While `:s` is typed, the text it would replace is highlighted in the file.

use std::collections::BTreeMap;

use ruvi_core::coords::{BufferRow, VisualRow};
use ruvi_core::editor::{BufferId, EditorState};
use ruvi_modal::{IncCommandMode, KeySequence, ModalEngine, ScopeContext};

type Rows = BTreeMap<BufferRow, Vec<(usize, usize)>>;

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
        let ctx = ScopeContext::new(BufferId(1));
        for &kp in KeySequence::parse(keys).expect("keys").as_slice() {
            for action in self.engine.handle_key(kp, &ctx) {
                let _ = self.engine.execute_action(action, &mut self.editor);
            }
        }
        self
    }

    fn marked(&mut self) -> Rows {
        let snap = self.editor.render_snapshot("COMMAND", None, None);
        snap.windows[0].search_highlights.clone()
    }

    /// Matches, changed lines, and whether the preview stopped counting early.
    fn preview_counts(&mut self) -> (usize, usize, bool) {
        let snap = self.editor.render_snapshot("COMMAND", None, None);
        let preview = snap.substitute_preview.expect("a preview");
        (preview.total_matches, preview.affected_lines, preview.more)
    }
}

fn rows(expected: &[(usize, &[(usize, usize)])]) -> Rows {
    expected
        .iter()
        .map(|&(row, ranges)| (BufferRow(row), ranges.to_vec()))
        .collect()
}

#[test]
fn marks_every_match_of_the_range_with_the_g_flag() {
    let mut s = Session::new("a a\nb\na a");
    s.keys(":%s/a/x/g");
    let both: &[(usize, usize)] = &[(0, 1), (2, 3)];
    assert_eq!(s.marked(), rows(&[(0, both), (2, both)]));
}

#[test]
fn marks_only_the_first_match_of_each_line_without_the_g_flag() {
    let mut s = Session::new("a a\na a");
    s.keys(":%s/a/x");
    assert_eq!(s.marked(), rows(&[(0, &[(0, 1)]), (1, &[(0, 1)])]));
}

#[test]
fn marks_only_the_cursor_line_without_a_range() {
    let mut s = Session::new("a\na\na");
    s.keys("j:s/a/x");
    assert_eq!(s.marked(), rows(&[(1, &[(0, 1)])]));
}

#[test]
fn marks_lines_beyond_the_preview_panes_limit() {
    let mut s = Session::new(&"a\n".repeat(50));
    s.keys("G:%s/a/x");
    assert!(s.marked().contains_key(&BufferRow(49)));
}

#[test]
fn esc_brings_the_earlier_search_highlight_back() {
    let mut s = Session::new("foo bar\nfoo bar");
    s.keys("/bar<CR>");
    let search = s.marked();
    s.keys(":%s/foo/x");
    assert_eq!(s.marked(), rows(&[(0, &[(0, 3)]), (1, &[(0, 3)])]));
    s.keys("<Esc>");
    assert_eq!(s.marked(), search);
}

#[test]
fn running_the_command_leaves_no_mark_behind() {
    let mut s = Session::new("foo\nfoo");
    s.keys(":%s/foo/x<CR>");
    assert!(s.marked().is_empty());
}

#[test]
fn a_command_that_stops_being_a_substitute_drops_the_mark() {
    let mut s = Session::new("foo");
    s.keys(":%s/foo/");
    assert!(!s.marked().is_empty());
    s.keys("<BS>");
    assert!(s.marked().is_empty());
}

#[test]
fn a_pattern_that_matches_nothing_marks_nothing() {
    let mut s = Session::new("foo bar");
    s.keys("/bar<CR>:%s/zzz/");
    assert!(s.marked().is_empty());
}

#[test]
fn nosplit_turns_the_marks_off_with_the_preview() {
    let mut s = Session::new("foo");
    s.engine.set_inccommand(IncCommandMode::NoSplit);
    s.keys(":%s/foo/x");
    assert!(s.marked().is_empty());
}

#[test]
fn a_key_marks_only_the_lines_on_screen() {
    let mut s = Session::new(&"a\n".repeat(5_000));
    s.keys(":%s/a/x");
    let marked = s.marked();
    assert!(marked.contains_key(&BufferRow(0)));
    assert!(
        marked.len() < 100,
        "{} lines marked, far more than a screen",
        marked.len()
    );
}

#[test]
fn scrolling_while_typing_marks_the_new_lines() {
    let mut s = Session::new(&"a\n".repeat(5_000));
    s.keys(":%s/a/x");
    s.editor.set_active_top_visual_row(VisualRow(3_000));
    s.engine.follow_active_buffer(&mut s.editor);
    assert!(s.marked().contains_key(&BufferRow(3_000)));
}

#[test]
fn a_small_file_is_counted_whole() {
    let mut s = Session::new(&"a\n".repeat(100));
    s.keys(":%s/a/x");
    assert_eq!(s.preview_counts(), (100, 100, false));
}

#[test]
fn a_huge_file_is_counted_in_part_and_says_so() {
    let mut s = Session::new(&"a\n".repeat(100_000));
    s.keys(":%s/a/x");
    let (matches, lines, more) = s.preview_counts();
    assert!(more);
    assert!(matches > 0 && matches < 100_000 && lines == matches);
}

#[test]
fn a_huge_file_with_no_match_near_the_top_does_not_claim_none() {
    let mut s = Session::new(&format!("{}zzz\n", "a\n".repeat(100_000)));
    s.keys(":%s/zzz/x");
    assert_eq!(s.preview_counts(), (0, 0, true));
}
