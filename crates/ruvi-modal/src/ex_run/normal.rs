//! `:norm {keys}`: types Normal mode keys, once or on each line of a range.

use super::*;
use crate::ex::last_text_row;
use crate::fed_keys::key_for;

/// Deepest `:norm` inside `:norm`, as a macro that runs itself makes.
const MAX_NORMAL_DEPTH: usize = 16;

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
                let fed = self.feed_action(action, editor, Self::dispatch_action)?;
                outcome = fed.outcome;
                if leaves(&outcome) || fed.failed {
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
