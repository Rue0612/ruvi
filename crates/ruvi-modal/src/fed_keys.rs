//! Keys that come from a macro or `:norm`, not from the keyboard. As in Vim, a
//! command that fails drops the keys after it.

use super::*;

/// From a control character to the letter typed with `<C-…>`.
const CONTROL_TO_LETTER: u8 = 0x60;

/// The key that types `ch`: control characters are keys such as `<Esc>`.
pub(crate) fn key_for(ch: char) -> KeyPress {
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

/// The control character that `key` is in a line of text, which [`key_for`]
/// turns back into the key.
pub(crate) fn control_char_of(key: KeyPress) -> Option<char> {
    match key.code {
        KeyCode::Esc if key.modifiers.is_empty() => Some('\u{1b}'),
        KeyCode::Enter if key.modifiers.is_empty() => Some('\r'),
        KeyCode::Char(ch @ 'a'..='z') if key.modifiers == KeyModifiers::CTRL => {
            let letter = u8::try_from(ch).ok()?;
            Some(char::from(letter - CONTROL_TO_LETTER)).filter(|&ch| ch != '\n')
        }
        _ => None,
    }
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

/// Motions that fail when they go nowhere, with an operator too. `%` is not
/// one: in Neovim the keys after it go on.
const fn must_move(motion: &MotionKind) -> bool {
    matches!(
        motion,
        MotionKind::Up
            | MotionKind::Down
            | MotionKind::FirstNonBlankUp
            | MotionKind::FirstNonBlankDown
            | MotionKind::VisualLineUp
            | MotionKind::VisualLineDown
            | MotionKind::WordBack
            | MotionKind::BigWordBack
            | MotionKind::WordEndBack
            | MotionKind::BigWordEndBack
            | MotionKind::FindChar { .. }
            | MotionKind::RepeatFindChar { .. }
    )
}

/// Motions that fail when they go nowhere, but not with an operator: `x` on
/// an empty line is no failure.
const fn must_move_alone(motion: &MotionKind) -> bool {
    matches!(
        motion,
        MotionKind::Left
            | MotionKind::Right
            | MotionKind::SpaceForward
            | MotionKind::BackspaceBackward
            | MotionKind::WordForward
            | MotionKind::BigWordForward
            | MotionKind::WordEnd
            | MotionKind::BigWordEnd
    )
}

/// Whether `action` fails in Vim when it goes nowhere: `:%norm f=D` leaves
/// the lines without a `=` alone.
fn fails_in_place(action: &Action) -> bool {
    match action {
        Action::MoveLeft(_)
        | Action::MoveRight(_)
        | Action::MoveUp(_)
        | Action::MoveDown(_)
        | Action::WordForward(_)
        | Action::WordBack(_)
        | Action::WordEnd(_) => true,
        Action::Motion { kind, .. } => must_move(kind) || must_move_alone(kind),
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

/// What came of an action whose key was not typed.
pub(crate) struct Fed {
    pub outcome: DispatchOutcome,
    /// Whether the keys after it are dropped.
    pub failed: bool,
}

impl ModalEngine {
    /// The actions of `key` as Vim has it, whatever shortcut the registry
    /// puts on that key.
    pub fn handle_vim_key(&mut self, key: KeyPress, ctx: &ScopeContext) -> Vec<Action> {
        let shortcuts = self.without_shortcuts();
        let actions = self.handle_key(key, ctx);
        self.registry = shortcuts;
        actions
    }

    /// Leaves only the keys Vim has, and returns the shortcuts to put back.
    pub(crate) fn without_shortcuts(&mut self) -> KeymapRegistry {
        let builtin = KeymapRegistry::with_leaders(Leaders::DEFAULT);
        std::mem::replace(&mut self.registry, builtin)
    }

    /// Runs `action` with `run` and tells whether it failed. A macro inside
    /// it that stopped counts too.
    pub(crate) fn feed_action(
        &mut self,
        action: Action,
        editor: &mut EditorState,
        run: fn(&mut Self, Action, &mut EditorState) -> Result<DispatchOutcome, ModalError>,
    ) -> Result<Fed, ModalError> {
        let before = Place::of(self.mode, editor);
        let may_fail = fails_in_place(&action) && self.mode != Mode::Insert;
        self.macro_recorder.stopped = false;
        let outcome = run(self, action, editor)?;
        let stopped = std::mem::take(&mut self.macro_recorder.stopped);
        let failed = stopped || (may_fail && before == Place::of(self.mode, editor));
        Ok(Fed { outcome, failed })
    }
}

#[cfg(test)]
#[path = "fed_keys_tests.rs"]
mod tests;
