//! Macro recording (`q{reg}` / `q`) and bounded replay (`@{reg}` / `@@`).

use ruvi_core::editor::EditorState;
use ruvi_core::registers::{RegisterEntry, RegisterKind, RegisterName};

use crate::grammar::{LiteralArg, is_abort_key};
use crate::scopes::{KeyCode, KeyPress, KeySequence};
use crate::{ModalEngine, ModalError};

/// Maximum nested macro call depth (`@{reg}` invoking another macro).
pub const MAX_MACRO_DEPTH: usize = 64;

/// Maximum total key presses replayed across an entire macro execution tree.
pub const MAX_MACRO_STEPS: usize = 100_000;

/// Active macro recording buffer.
#[derive(Clone, Debug, PartialEq, Eq)]
struct ActiveRecording {
    reg: char,
    append: bool,
    keys: Vec<KeyPress>,
}

/// Manages Vim macro recording (`q{reg}` / `q`) and replay (`@{reg}` / `@@`).
#[derive(Clone, Debug, Default)]
pub(crate) struct MacroRecorder {
    active: Option<ActiveRecording>,
    last_played: Option<char>,
    replay_depth: usize,
    replay_steps: usize,
    /// The last macro stopped at a command that failed.
    pub stopped: bool,
}

impl MacroRecorder {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    /// Returns `true` if a macro recording is active.
    pub(crate) const fn is_recording(&self) -> bool {
        self.active.is_some()
    }

    /// Returns the register currently being recorded, if any.
    pub(crate) const fn recording_register(&self) -> Option<char> {
        match self.active {
            Some(ref rec) => Some(rec.reg),
            None => None,
        }
    }

    /// Begins recording into `reg` (`'a'..='z'`, `'A'..='Z'` for append, `'0'..='9'`).
    pub(crate) fn start_recording(&mut self, reg: char) -> Result<(), ModalError> {
        if !is_valid_macro_register(reg) {
            return Err(ModalError::InvalidRegister(reg));
        }
        let append = reg.is_ascii_uppercase();
        let lower = reg.to_ascii_lowercase();
        self.active = Some(ActiveRecording {
            reg: lower,
            append,
            keys: Vec::new(),
        });
        Ok(())
    }

    /// Records a single normalized [`KeyPress`] if recording is active and not inside replay.
    pub(crate) fn record_key(&mut self, key: KeyPress) {
        if self.replay_depth > 0 {
            return;
        }
        if let Some(ref mut rec) = self.active {
            rec.keys.push(key.normalized());
        }
    }

    /// Finishes active recording and writes the key sequence into [`EditorState`]'s `RegisterStore`.
    pub(crate) fn stop_recording(&mut self, editor: &mut EditorState) {
        let Some(rec) = self.active.take() else {
            return;
        };
        let text = KeySequence::from_presses(rec.keys).to_notation();
        let reg_name = if rec.append {
            RegisterName::NamedAppend(rec.reg.to_ascii_uppercase())
        } else {
            RegisterName::parse(rec.reg).unwrap_or(RegisterName::Named(rec.reg))
        };
        let entry = RegisterEntry {
            text,
            kind: RegisterKind::Charwise,
            block_width: None,
        };
        editor.registers_mut().set(reg_name, entry);
    }

    /// Resolves the register key sequence for `@{reg}` or `@@`.
    pub(crate) fn prepare_replay(
        &mut self,
        reg: Option<char>,
        editor: &mut EditorState,
    ) -> Result<Option<(char, Vec<KeyPress>)>, ModalError> {
        let target = match reg {
            Some('@') | None => match self.last_played {
                Some(prev) => prev,
                None => return Ok(None),
            },
            Some(c) => {
                if !is_valid_macro_play_register(c) {
                    return Err(ModalError::InvalidRegister(c));
                }
                c
            }
        };

        let Some(reg_name) = RegisterName::parse(target.to_ascii_lowercase()) else {
            return Err(ModalError::InvalidRegister(target));
        };
        let Some(entry) = editor.read_register_with(reg_name, None, None, None) else {
            self.last_played = Some(target.to_ascii_lowercase());
            return Ok(None);
        };

        self.last_played = Some(target.to_ascii_lowercase());
        if entry.text.is_empty() {
            return Ok(None);
        }

        let presses = match KeySequence::parse(&entry.text) {
            Ok(seq) => seq.0,
            Err(_) => entry
                .text
                .chars()
                .map(|ch| KeyPress::char(ch).normalized())
                .collect(),
        };
        Ok(Some((target, presses)))
    }

    pub(crate) fn enter_replay(&mut self) -> Result<(), ModalError> {
        if self.replay_depth >= MAX_MACRO_DEPTH {
            return Err(ModalError::MacroLimitExceeded);
        }
        if self.replay_depth == 0 {
            self.replay_steps = 0;
        }
        self.replay_depth += 1;
        Ok(())
    }

    /// Whether a macro is being replayed (`@q`).
    pub(crate) const fn is_replaying(&self) -> bool {
        self.replay_depth > 0
    }

    pub(crate) fn exit_replay(&mut self) {
        self.replay_depth = self.replay_depth.saturating_sub(1);
        if self.replay_depth == 0 {
            self.replay_steps = 0;
        }
    }

    pub(crate) fn tick_step(&mut self) -> Result<(), ModalError> {
        self.replay_steps += 1;
        if self.replay_steps > MAX_MACRO_STEPS {
            return Err(ModalError::MacroLimitExceeded);
        }
        Ok(())
    }
}

impl ModalEngine {
    /// The command that waits for `key` as its argument. A `q` stops waiting
    /// when `key` names no register, and `key` does its own work: `q` closes
    /// many windows, so one `q` too many must not take the `<leader>` of the
    /// next shortcut and leave its letters to edit the file.
    pub(crate) fn literal_arg_for(&mut self, key: KeyPress) -> Option<LiteralArg> {
        let names_register = matches!(key.code, KeyCode::Char(ch) if is_valid_macro_register(ch))
            && !key.modifiers.ctrl
            && !key.modifiers.alt;
        if self.grammar.literal_arg == Some(LiteralArg::RecordMacro)
            && !names_register
            && !is_abort_key(key)
        {
            self.grammar.clear();
            self.count = None;
        }
        self.grammar.literal_arg
    }
}

pub(crate) const fn is_valid_macro_register(ch: char) -> bool {
    ch.is_ascii_alphabetic() || ch.is_ascii_digit()
}

pub(crate) const fn is_valid_macro_play_register(ch: char) -> bool {
    ch.is_ascii_alphabetic() || ch.is_ascii_digit() || matches!(ch, '"' | '@' | '*' | '+')
}

#[cfg(test)]
#[path = "macros_tests.rs"]
mod tests;
