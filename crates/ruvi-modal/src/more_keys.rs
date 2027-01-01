//! Built-in Normal, Visual and Operator-pending keys that `grammar.rs` doesn't
//! have. [`single_key`] and [`multi_key`] try them first and then ask it.

use super::*;
use crate::edit_commands::signed;
use crate::grammar::{builtin_multi_key_sequence, builtin_normal_single_key_or_substate};
use ruvi_core::buffer::StateDistance;

/// The operators written with a key after `g` or `z`.
fn prefixed_operator(prefix: char, key: char) -> Option<OperatorKind> {
    Some(match (prefix, key) {
        ('g', 'u') => OperatorKind::Case(CaseChange::Lower),
        ('g', 'U') => OperatorKind::Case(CaseChange::Upper),
        ('g', '~') => OperatorKind::Case(CaseChange::Toggle),
        ('g', '?') => OperatorKind::Case(CaseChange::Rot13),
        ('g', 'c') => OperatorKind::Comment,
        ('g', 'q') => OperatorKind::Missing("gq"),
        ('g', 'w') => OperatorKind::Missing("gw"),
        ('g', '@') => OperatorKind::Missing("g@"),
        ('z', 'f') => OperatorKind::Missing("zf"),
        _ => return None,
    })
}

/// The operators with one key that `grammar.rs` doesn't have.
const fn one_key_operator(key: char) -> Option<OperatorKind> {
    match key {
        '=' => Some(OperatorKind::Missing("=")),
        '!' => Some(OperatorKind::Filter),
        _ => None,
    }
}

impl OperatorKind {
    /// The operator as it is typed.
    pub(crate) fn notation(&self) -> &str {
        match self {
            Self::Delete => "d",
            Self::Change => "c",
            Self::Yank => "y",
            Self::Indent => ">",
            Self::Dedent => "<",
            Self::Case(CaseChange::Lower) => "gu",
            Self::Case(CaseChange::Upper) => "gU",
            Self::Case(CaseChange::Toggle) => "g~",
            Self::Case(CaseChange::Rot13) => "g?",
            Self::Comment => "gc",
            Self::Filter => "!",
            Self::Missing(keys) => keys,
            Self::Hook(id) if id.as_str() == grammar::SURROUND_ADD_HOOK => "sa",
            Self::Hook(id) => id.as_str(),
        }
    }
}

/// `true` for keys that need one more key before they can be a command, after
/// a prefix that already has two.
pub(crate) fn waits_for_more(seq: &[KeyPress]) -> bool {
    seq == [KeyPress::ctrl('w'), KeyPress::char('g')]
}

fn take_count(count: &mut Option<usize>) -> usize {
    count.take().unwrap_or(1).max(1)
}

fn on_selection(op: OperatorKind, grammar: &mut GrammarState) -> Action {
    Action::ApplyOperator {
        op,
        register: grammar.pending_register.take(),
        count: 1,
        target: OperatorTarget::VisualSelection,
    }
}

/// Runs `op` on the selection, or waits for what it takes.
fn start_operator(
    op: OperatorKind,
    mode: &mut Mode,
    count: &mut Option<usize>,
    grammar: &mut GrammarState,
) -> Vec<Action> {
    if mode.is_visual() {
        *count = None;
        return vec![on_selection(op, grammar)];
    }
    grammar.pending_op = Some(op);
    grammar.op_count = count.take();
    *mode = Mode::OperatorPending;
    Vec::new()
}

/// Ends the pending operator with `target`.
fn finish_operator(
    target: OperatorTarget,
    mode: &mut Mode,
    count: &mut Option<usize>,
    grammar: &mut GrammarState,
) -> Option<Vec<Action>> {
    let op = grammar.pending_op.take()?;
    let total = grammar
        .op_count
        .take()
        .unwrap_or(1)
        .saturating_mul(count.take().unwrap_or(1))
        .clamp(1, 1_000_000);
    *mode = Mode::Normal;
    Some(vec![Action::ApplyOperator {
        op,
        register: grammar.pending_register.take(),
        count: total,
        target,
    }])
}

const fn plain_char(key: KeyPress) -> Option<char> {
    match key.code {
        KeyCode::Char(ch) if key.modifiers.is_empty() => Some(ch),
        _ => None,
    }
}

/// `<C-a>` adds and `<C-x>` subtracts.
fn number_key(key: KeyPress) -> Option<i64> {
    match key {
        k if k == KeyPress::ctrl('a') => Some(1),
        k if k == KeyPress::ctrl('x') => Some(-1),
        _ => None,
    }
}

pub(crate) fn single_key(
    key: KeyPress,
    mode: &mut Mode,
    count: &mut Option<usize>,
    grammar: &mut GrammarState,
    is_recording: bool,
) -> Vec<Action> {
    new_single_key(key, mode, count, grammar).unwrap_or_else(|| {
        builtin_normal_single_key_or_substate(key, mode, count, grammar, is_recording)
    })
}

fn new_single_key(
    key: KeyPress,
    mode: &mut Mode,
    count: &mut Option<usize>,
    grammar: &mut GrammarState,
) -> Option<Vec<Action>> {
    if *mode == Mode::OperatorPending {
        // The last key again takes whole lines: `guu`, `gcc`.
        let op = grammar.pending_op.as_ref()?;
        let doubled = op.rewrites_text() && op.notation().chars().last() == plain_char(key);
        return doubled
            .then(|| finish_operator(OperatorTarget::Linewise, mode, count, grammar))
            .flatten();
    }
    if let Some(sign) = number_key(key) {
        let amount = signed(take_count(count)).saturating_mul(sign);
        grammar.clear();
        return Some(vec![Action::Edit(EditCommand::AddToNumber {
            amount,
            progressive: false,
        })]);
    }
    if *mode == Mode::Normal && key == KeyPress::new(KeyCode::Insert, KeyModifiers::NONE) {
        let n = take_count(count);
        return Some(vec![Action::EnterInsertCount(InsertPos::Before, n)]);
    }
    if *mode == Mode::Normal && key == KeyPress::ctrl('g') {
        grammar.clear();
        let count = count.take().unwrap_or(0);
        return Some(vec![Action::RunEx(ExCommand::FileInfo(count))]);
    }
    let ch = plain_char(key)?;
    if let Some(op) = one_key_operator(ch) {
        return Some(start_operator(op, mode, count, grammar));
    }
    if let Mode::Visual(kind) = *mode {
        return visual_key(ch, kind, count, grammar);
    }
    if ch != 'R' {
        return None;
    }
    grammar.clear();
    let n = take_count(count);
    Some(vec![Action::EnterInsertCount(InsertPos::Replace, n)])
}

fn visual_key(
    ch: char,
    kind: VisualKind,
    count: &mut Option<usize>,
    grammar: &mut GrammarState,
) -> Option<Vec<Action>> {
    let op = match ch {
        'u' => OperatorKind::Case(CaseChange::Lower),
        'U' => OperatorKind::Case(CaseChange::Upper),
        'D' | 'X' => OperatorKind::Delete,
        'C' | 'R' => OperatorKind::Change,
        _ => return None,
    };
    *count = None;
    let act = on_selection(op, grammar);
    Some(match (ch, kind) {
        ('u' | 'U', _) | (_, VisualKind::Line) => vec![act],
        // On a block, these two reach the ends of its lines.
        ('D' | 'C', VisualKind::Block) => vec![Action::LineEnd(1), act],
        _ => vec![Action::EnterVisual(VisualKind::Line), act],
    })
}

pub(crate) fn multi_key(
    seq: &[KeyPress],
    mode: &mut Mode,
    count: &mut Option<usize>,
    grammar: &mut GrammarState,
) -> Option<Vec<Action>> {
    new_multi_key(seq, mode, count, grammar)
        .or_else(|| builtin_multi_key_sequence(seq, mode, count, grammar))
}

fn new_multi_key(
    seq: &[KeyPress],
    mode: &mut Mode,
    count: &mut Option<usize>,
    grammar: &mut GrammarState,
) -> Option<Vec<Action>> {
    let &[first, second] = seq else {
        return None;
    };
    let prefix = plain_char(first)?;
    if prefix == 'g'
        && let Some(sign) = number_key(second)
        && mode.is_visual()
    {
        let amount = signed(take_count(count)).saturating_mul(sign);
        return Some(vec![Action::Edit(EditCommand::AddToNumber {
            amount,
            progressive: true,
        })]);
    }
    let key = plain_char(second)?;
    if let Some(op) = prefixed_operator(prefix, key) {
        if *mode != Mode::OperatorPending {
            return Some(start_operator(op, mode, count, grammar));
        }
        let target = if op == OperatorKind::Comment {
            OperatorTarget::CommentLines
        } else if grammar.pending_op.as_ref() == Some(&op) {
            OperatorTarget::Linewise
        } else {
            return None;
        };
        return finish_operator(target, mode, count, grammar);
    }
    if prefix == 'g' && matches!(key, 'n' | 'N') {
        let forward = key == 'n';
        if *mode == Mode::OperatorPending {
            let target = OperatorTarget::SearchMatch { forward };
            return finish_operator(target, mode, count, grammar);
        }
        *count = None;
        return Some(vec![Action::Edit(EditCommand::SelectMatch { forward })]);
    }
    if *mode == Mode::OperatorPending {
        return None;
    }
    let action = two_key_action(prefix, key, *mode, count, grammar)?;
    *count = None;
    grammar.clear();
    Some(vec![action])
}

fn two_key_action(
    prefix: char,
    key: char,
    mode: Mode,
    count: &mut Option<usize>,
    grammar: &mut GrammarState,
) -> Option<Action> {
    Some(match (prefix, key) {
        ('g', 'p' | 'P') => Action::Edit(EditCommand::PasteAndMove {
            register: grammar.pending_register.take(),
            after: key == 'p',
            count: take_count(count),
        }),
        ('g', 'J') if mode.is_visual() => Action::JoinLines {
            count: 1,
            preserve_spaces: true,
        },
        _ if mode != Mode::Normal => return None,
        ('g', 'i') => Action::EnterInsertCount(InsertPos::LastInsert, take_count(count)),
        ('g', 'I') => Action::EnterInsertCount(InsertPos::ColumnZero, take_count(count)),
        ('[' | ']', ' ') => Action::Edit(EditCommand::AddBlankLines {
            above: prefix == '[',
            count: take_count(count),
        }),
        ('g', 'f' | 'F') => Action::RunEx(ExCommand::OpenNamed { line: key == 'F' }),
        ('g', 'x') => Action::RunEx(ExCommand::OpenPage),
        ('g', 'a') => Action::RunEx(ExCommand::CharCode),
        ('g', '-' | '+') => Action::RunEx(ExCommand::TextState {
            back: key == '-',
            distance: StateDistance::Changes(take_count(count)),
        }),
        ('Z', 'Z') => Action::RunEx(ExCommand::Exit),
        ('Z', 'Q') => Action::ForceQuit,
        _ => return None,
    })
}

impl ModalEngine {
    /// `true` while the first of the pending keys starts Vim's own commands
    /// (`g`, `z`): Vim waits for the next key as long as it takes. Timing out
    /// would leave that key to do something else, such as `u` after `g`.
    pub(crate) fn waits_like_vim(&self) -> bool {
        let normal = matches!(
            self.mode,
            Mode::Normal | Mode::Visual(_) | Mode::OperatorPending
        );
        let seq = self.pending_keys.as_slice();
        let scopes = self
            .last_scope_ctx
            .as_ref()
            .map(|ctx| ctx.scopes_in_order(self.mode))
            .unwrap_or_default();
        normal
            && seq
                .first()
                .is_some_and(|&key| is_builtin_prefix(key, self.mode))
            && self.registry.resolve_exact(&scopes, seq).is_none()
    }

    /// Fails when `action` starts typing (`i`, `s`, `cc`, `.`) in a text the
    /// user can't change: a map, a chat, `:help`. Insert mode would have
    /// nothing to do there. The other edits fail by themselves.
    pub(crate) fn check_typing_allowed(
        action: &Action,
        editor: &EditorState,
    ) -> Result<(), ModalError> {
        let starts_typing = matches!(
            action,
            Action::EnterInsert(_)
                | Action::EnterInsertCount(..)
                | Action::SubstituteChars { .. }
                | Action::SubstituteLines { .. }
                | Action::VisualInsert(..)
                | Action::RepeatLastChange(_)
                | Action::ApplyOperator {
                    op: OperatorKind::Change,
                    ..
                }
        );
        if starts_typing && editor.is_scratch(editor.active_buffer_id()) {
            return Err(ruvi_core::tx::TxError::NotModifiable.into());
        }
        Ok(())
    }

    /// Drops keys that are no command, all of them, and says so. Running the
    /// last ones by themselves would edit the text (`<leader>u` + `x`).
    pub(crate) fn drop_unknown_keys(&mut self, keys: &KeySequence) {
        let mut typed = String::new();
        if self.mode == Mode::OperatorPending {
            if let Some(op) = &self.grammar.pending_op {
                typed.push_str(op.notation());
            }
            self.mode = Mode::Normal;
        }
        self.grammar.clear();
        self.count = None;
        typed.push_str(&keys.to_notation());
        self.status_message.show(format!("No command for {typed}"));
    }
}

#[cfg(test)]
#[path = "more_keys_tests.rs"]
mod tests;
