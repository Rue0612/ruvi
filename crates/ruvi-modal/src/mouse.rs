//! What the mouse and a change of window do to the mode.

use super::*;

impl ModalEngine {
    /// Leaves Visual mode for Normal mode, and Select mode for Insert mode, when window or tab focus changes externally (e.g. mouse click).
    pub fn exit_visual_on_focus_change(&mut self) {
        self.visual = None;
        self.grammar.clear();
        if self.mode == Mode::Select {
            self.mode = Mode::Insert;
        } else if self.mode.is_visual() || self.mode == Mode::OperatorPending {
            self.mode = Mode::Normal;
        }
    }

    /// Handles a left-button mouse press inside the active window (`mouse=a`).
    ///
    /// Like Neovim's `<LeftMouse>`, a press ends any active Visual selection (recording
    /// `'<`/`'>` and `gv` state) and cancels a pending operator. In Select mode it goes back
    /// to Insert mode. The caller then moves the cursor to the clicked position.
    pub fn mouse_press(&mut self, editor: &mut EditorState) {
        if self.mode.is_visual() {
            self.grammar.clear();
            self.finish_visual_to_normal(editor);
        } else if self.mode == Mode::Select {
            self.unselect(editor);
        } else if self.mode == Mode::OperatorPending {
            self.grammar.clear();
            self.mode = Mode::Normal;
        }
    }

    /// Handles a left-button mouse drag to `target` inside the active window (`mouse=a`).
    ///
    /// Like Neovim's `<LeftDrag>`: from Normal (or Insert, which is left first) it starts a
    /// characterwise Visual selection anchored where the button was pressed (the current
    /// cursor); in Visual mode it only extends the selection. The cursor follows `target`.
    ///
    /// # Errors
    ///
    /// Returns [`ModalError`] when leaving Insert mode fails.
    pub fn mouse_drag(
        &mut self,
        editor: &mut EditorState,
        target: CharIdx,
    ) -> Result<(), ModalError> {
        match self.mode {
            Mode::Visual(_) => {}
            // A drag that has not left the pressed cell does not start a selection.
            _ if target == editor.cursor() => return Ok(()),
            Mode::Normal | Mode::OperatorPending | Mode::Insert => {
                let anchor = editor.cursor();
                if self.mode == Mode::Insert {
                    self.exit_insert(editor)?;
                }
                self.grammar.clear();
                let max_char = editor.active_buffer().text_end().0;
                let anchor = CharIdx(anchor.0.min(max_char));
                self.mode = Mode::Visual(VisualKind::Char);
                self.visual = Some(VisualState {
                    kind: VisualKind::Char,
                    anchor,
                    block_want_eol: false,
                });
            }
            Mode::Command | Mode::Select => return Ok(()),
        }
        editor.set_cursor(target);
        Ok(())
    }
}
