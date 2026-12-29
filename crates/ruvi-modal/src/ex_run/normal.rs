//! `:norm {keys}`: types Normal mode keys, once or on each line of a range.

use super::*;
use crate::ex::last_text_row;

/// Deepest `:norm` inside `:norm`, as a macro that runs itself makes.
const MAX_NORMAL_DEPTH: usize = 16;

/// The key that types `ch`: control characters are keys such as `<Esc>`.
fn key_for(ch: char) -> KeyPress {
    /// From a control character to the letter typed with `<C-…>`.
    const CONTROL_TO_LETTER: u8 = 0x60;
    let key = match ch {
        '\u{1b}' => KeyPress::new(KeyCode::Esc, KeyModifiers::NONE),
        '\r' | '\n' => KeyPress::new(KeyCode::Enter, KeyModifiers::NONE),
        '\t' => KeyPress::new(KeyCode::Tab, KeyModifiers::NONE),
        '\u{8}' | '\u{7f}' => KeyPress::new(KeyCode::Backspace, KeyModifiers::NONE),
        '\u{1}'..='\u{1a}' => {
            let letter = u8::try_from(ch).map_or('@', |c| char::from(c + CONTROL_TO_LETTER));
            KeyPress::new(KeyCode::Char(letter), KeyModifiers::CTRL)
        }
        _ => KeyPress::char(ch),
    };
    key.normalized()
}

/// Where the cursor and the text are, to tell a key that did nothing.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Place {
    cursor: CharIdx,
    version: ruvi_core::tx::BufferVersion,
    mode: Mode,
}

impl Place {
    fn of(mode: Mode, editor: &EditorState) -> Self {
        Self {
            cursor: editor.cursor(),
            version: editor.active_buffer().version(),
            mode,
        }
    }
}

/// Whether `action` fails in Vim when it goes nowhere, which drops the keys
/// after it: `:%norm f=D` leaves the lines without a `=` alone.
fn fails_in_place(action: &Action) -> bool {
    let must_move = |kind: &MotionKind| {
        matches!(
            kind,
            MotionKind::Left
                | MotionKind::Right
                | MotionKind::Up
                | MotionKind::Down
                | MotionKind::WordForward
                | MotionKind::BigWordForward
                | MotionKind::WordBack
                | MotionKind::BigWordBack
                | MotionKind::WordEnd
                | MotionKind::BigWordEnd
                | MotionKind::FindChar { .. }
                | MotionKind::RepeatFindChar { .. }
        )
    };
    match action {
        Action::MoveLeft(_)
        | Action::MoveRight(_)
        | Action::MoveUp(_)
        | Action::MoveDown(_)
        | Action::WordForward(_)
        | Action::WordBack(_)
        | Action::WordEnd(_) => true,
        Action::Motion { kind, .. } => must_move(kind),
        Action::ApplyOperator {
            op: OperatorKind::Delete | OperatorKind::Change,
            target,
            ..
        } => match target {
            OperatorTarget::Motion { motion, .. } => must_move(motion),
            OperatorTarget::TextObject { .. } => true,
            _ => false,
        },
        _ => false,
    }
}

impl ModalEngine {
    /// Types `keys` at the cursor, or at the start of each line of `rows`.
    /// As in Neovim the lines are counted beforehand, not followed.
    pub(super) fn run_normal(
        &mut self,
        rows: Option<(usize, usize)>,
        keys: &str,
        remap: bool,
        editor: &mut EditorState,
    ) -> Result<DispatchOutcome, ModalError> {
        if self.ex_run.normal_depth >= MAX_NORMAL_DEPTH {
            return Err(ModalError::MacroLimitExceeded);
        }
        let keys: Vec<KeyPress> = keys.chars().map(key_for).collect();
        // `:norm!`: only the keys Vim has, not the shortcuts on top.
        let shortcuts = (!remap).then(|| {
            let builtin = KeymapRegistry::with_leaders(Leaders::DEFAULT);
            std::mem::replace(&mut self.registry, builtin)
        });
        // Keys such as `gj` ask where lines are on the screen.
        let held = editor.release_layout();
        let was_feeding = std::mem::replace(&mut self.feeding_keys, true);
        self.ex_run.normal_depth += 1;

        let result = self.type_on_rows(rows, &keys, editor);

        if held {
            editor.hold_layout();
        }
        self.ex_run.normal_depth -= 1;
        self.feeding_keys = was_feeding;
        if let Some(shortcuts) = shortcuts {
            self.registry = shortcuts;
        }
        result
    }

    fn type_on_rows(
        &mut self,
        rows: Option<(usize, usize)>,
        keys: &[KeyPress],
        editor: &mut EditorState,
    ) -> Result<DispatchOutcome, ModalError> {
        let Some((start, end)) = rows else {
            return self.type_keys(keys, editor);
        };
        let mut failed = None;
        for row in start..=end {
            self.ex_run.check_interrupt()?;
            if row > last_text_row(editor.active_buffer()) {
                break;
            }
            set_cursor_row_char_col(editor, row, 0);
            self.motion_state.curswant = None;
            match self.type_keys(keys, editor) {
                Ok(outcome) if leaves(&outcome) => return Ok(outcome),
                Ok(_) if self.asks_something() => return Ok(DispatchOutcome::Continue),
                Ok(outcome) => text_only(&outcome)?,
                Err(ModalError::Interrupted) => return Err(ModalError::Interrupted),
                Err(err) => {
                    failed.get_or_insert(err);
                }
            }
        }
        failed.map_or(Ok(DispatchOutcome::Continue), Err)
    }

    fn type_keys(
        &mut self,
        keys: &[KeyPress],
        editor: &mut EditorState,
    ) -> Result<DispatchOutcome, ModalError> {
        let typed = self.type_until_failure(keys, editor);
        self.finish_typed_command(editor)?;
        typed
    }

    fn type_until_failure(
        &mut self,
        keys: &[KeyPress],
        editor: &mut EditorState,
    ) -> Result<DispatchOutcome, ModalError> {
        let mut outcome = DispatchOutcome::Continue;
        for &key in keys {
            let ctx = build_scope_ctx(editor);
            for action in self.handle_key(key, &ctx) {
                let before = Place::of(self.mode, editor);
                let may_fail = fails_in_place(&action);
                outcome = self.dispatch_action(action, editor)?;
                let failed = may_fail
                    && before.mode != Mode::Insert
                    && before == Place::of(self.mode, editor);
                if leaves(&outcome) || failed {
                    return Ok(outcome);
                }
            }
        }
        // The keys may be the start of a longer shortcut too.
        for action in self.on_timeout() {
            outcome = self.dispatch_action(action, editor)?;
        }
        Ok(outcome)
    }

    /// Ends what the keys left open, as `<Esc>` does. A selection stays.
    fn finish_typed_command(&mut self, editor: &mut EditorState) -> Result<(), ModalError> {
        self.pending_keys = KeySequence::new();
        self.pending_started_at = None;
        self.count = None;
        match self.mode {
            Mode::Insert | Mode::Select => {
                self.dispatch_action(Action::ExitInsert, editor)?;
            }
            Mode::Command => {
                self.dispatch_action(Action::CancelCommand, editor)?;
            }
            Mode::OperatorPending => self.mode = Mode::Normal,
            Mode::Normal | Mode::Visual(_) => {}
        }
        self.grammar.clear();
        Ok(())
    }
}
