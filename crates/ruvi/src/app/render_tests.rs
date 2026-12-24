//! Tests of what a drawn frame shows of the cursor float.

use ruvi_core::overlays::{DialogChoice, DialogInput, DialogOutcome, DialogSnapshot};
use ruvi_protocols::lsp::navigate::{NavKind, NavOutcome};
use ruvi_tui::ui::CellGrapheme;

use super::*;
use crate::lsp::nav;

const COLS: u16 = 60;
const ROWS: u16 = 16;

/// A frontend of a fixed size that draws nowhere.
struct FixedSize;

impl Frontend for FixedSize {
    fn size(&self) -> Result<(u16, u16), UiError> {
        Ok((COLS, ROWS))
    }
    fn poll_event(&mut self, _timeout: Duration) -> Result<Option<InputEvent>, UiError> {
        Ok(None)
    }
    fn render(&mut self, _grid: &CellGrid) -> Result<(), UiError> {
        Ok(())
    }
    fn invalidate_all(&mut self) {}
    fn suspend_prepare(&mut self) -> Result<(), UiError> {
        Ok(())
    }
    fn resume_rearm(&mut self) -> Result<(), UiError> {
        Ok(())
    }
}

struct Screen {
    editor: EditorState,
    modal: ModalEngine,
}

impl Screen {
    fn new() -> Self {
        let mut editor = EditorState::new();
        editor.open_text("call()\n", None);
        Self {
            editor,
            modal: ModalEngine::new(),
        }
    }

    fn press(&mut self, key: KeyPress) {
        let ctx = build_scope_context(&self.editor);
        for action in self.modal.handle_key(key, &ctx) {
            self.modal.execute_action(action, &mut self.editor).unwrap();
        }
    }

    fn answer(&mut self, kind: NavKind, text: &str) {
        nav::show(&mut self.editor, kind, NavOutcome::Hover(text.to_owned()));
    }

    /// Draws two frames, as the main loop does, and returns the second as text.
    fn frame(&mut self) -> String {
        let theme = builtin_catppuccin_mocha(true);
        let mut grid = CellGrid::new(COLS, ROWS);
        for _ in 0..2 {
            render_frame_with_tree(
                &mut self.editor,
                &self.modal,
                &theme,
                &mut grid,
                &mut FixedSize,
                None,
            )
            .unwrap();
        }
        (0..ROWS)
            .flat_map(|row| (0..COLS).map(move |col| (row, col)))
            .map(|(row, col)| match &grid.get(row, col).unwrap().grapheme {
                CellGrapheme::Inline(text) => text.to_string(),
                CellGrapheme::Interned(_) => String::new(),
            })
            .collect()
    }
}

/// The signature stays on screen while the user is in Insert mode, and typing
/// closes it.
#[test]
fn signature_help_is_drawn_in_insert_mode_until_the_text_changes() {
    let mut screen = Screen::new();
    screen.press(KeyPress::char('i'));
    screen.answer(NavKind::SignatureHelp, "fn call(first: u8)");
    assert!(screen.frame().contains("fn call(first: u8)"));
    screen.press(KeyPress::char('x'));
    assert!(!screen.frame().contains("fn call(first: u8)"));
}

/// Leaving Insert mode closes the signature even when the cursor stays put
/// (column 0).
#[test]
fn signature_help_closes_with_insert_mode() {
    let mut screen = Screen::new();
    screen.press(KeyPress::char('i'));
    screen.answer(NavKind::SignatureHelp, "fn call(first: u8)");
    screen.press(KeyPress::new(ModalKeyCode::Esc, ModalKeyModifiers::NONE));
    assert!(!screen.frame().contains("fn call(first: u8)"));
}

/// Hover belongs to Normal mode: entering Insert mode closes it.
#[test]
fn hover_closes_when_insert_mode_starts() {
    let mut screen = Screen::new();
    screen.answer(NavKind::Hover, "call docs");
    assert!(screen.frame().contains("call docs"));
    screen.press(KeyPress::char('i'));
    assert!(!screen.frame().contains("call docs"));
}

/// A question longer than the screen cannot be allowed before the frames
/// showed every line of it.
#[test]
fn a_long_question_is_allowed_only_after_the_frames_showed_all_of_it() {
    let mut screen = Screen::new();
    let words: Vec<String> = (0..120).map(|n| format!("word{n:03}")).collect();
    screen.editor.set_dialog(Some(DialogSnapshot::new(
        "Allow shell?",
        vec![words.join(" ")],
        vec![
            DialogChoice::new("Deny", None),
            DialogChoice::new("Allow once", Some('y')),
        ],
        0,
    )));
    let mut drawn = String::new();
    for _ in 0..words.len() {
        drawn.push_str(&screen.frame());
        let dialog = screen.editor.dialog_mut().unwrap();
        if dialog.input(DialogInput::Shortcut('y')) == DialogOutcome::Chosen(1) {
            let missing: Vec<_> = words.iter().filter(|w| !drawn.contains(*w)).collect();
            assert_eq!(missing.len(), 0, "never drawn: {missing:?}");
            assert!(!drawn.is_empty());
            return;
        }
        assert!(!drawn.contains(&words[words.len() - 1]), "{drawn}");
        dialog.input(DialogInput::Next);
    }
    panic!("the question never took an answer");
}
