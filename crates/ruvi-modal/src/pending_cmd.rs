//! Public getters for active macro recording and pending command display (`showcmd`).

use std::fmt::Write as _;

use ruvi_core::registers::RegisterName;

use crate::ModalEngine;
use crate::actions::{AiSearch, FindCharKind, Mode, OperatorKind};
use crate::grammar::{GrammarState, LiteralArg, PendingOperator};
use crate::scopes::KeySequence;

impl ModalEngine {
    /// Returns the register currently being recorded as a macro, if any.
    #[must_use]
    pub const fn recording_register(&self) -> Option<char> {
        self.macro_recorder.recording_register()
    }

    /// Formats the currently pending Normal/Visual/Operator-Pending command, if any.
    #[must_use]
    pub fn pending_command(&self) -> Option<String> {
        if !matches!(
            self.mode,
            Mode::Normal | Mode::Visual(_) | Mode::OperatorPending
        ) {
            return None;
        }
        format_pending_command(self.count, &self.pending_keys, &self.grammar)
    }
}

fn format_pending_command(
    count: Option<usize>,
    pending_keys: &KeySequence,
    grammar: &GrammarState,
) -> Option<String> {
    let mut out = String::new();
    if let Some(reg) = grammar.pending_register {
        out.push('"');
        out.push(register_char(reg));
    }
    if let Some(op_count) = grammar.op_count {
        let _ = write!(out, "{op_count}");
    } else if let Some(surround_count) = grammar.surround_count {
        let _ = write!(out, "{surround_count}");
    }
    if let Some(op) = grammar.pending_op {
        out.push_str(operator_notation(op));
    }
    if let Some(n) = count {
        let _ = write!(out, "{n}");
    }
    if let Some(lit) = grammar.literal_arg {
        push_literal_arg(&mut out, lit);
    }
    if !pending_keys.is_empty() {
        out.push_str(&pending_keys.to_notation());
    }
    if out.is_empty() { None } else { Some(out) }
}

const fn register_char(reg: RegisterName) -> char {
    match reg {
        RegisterName::Unnamed => '"',
        RegisterName::Numbered(n) => (b'0' + n) as char,
        RegisterName::SmallDelete => '-',
        RegisterName::Named(c) | RegisterName::NamedAppend(c) => c,
        RegisterName::BlackHole => '_',
        RegisterName::ClipboardPlus => '+',
        RegisterName::ClipboardStar => '*',
        RegisterName::LastSearch => '/',
        RegisterName::LastExCommand => ':',
        RegisterName::LastInserted => '.',
        RegisterName::CurrentFile => '%',
        RegisterName::AlternateFile => '#',
    }
}

const fn operator_notation(op: PendingOperator) -> &'static str {
    match op {
        PendingOperator::Builtin(OperatorKind::Delete) => "d",
        PendingOperator::Builtin(OperatorKind::Change) => "c",
        PendingOperator::Builtin(OperatorKind::Yank) => "y",
        PendingOperator::Builtin(OperatorKind::Indent) => ">",
        PendingOperator::Builtin(OperatorKind::Dedent) => "<",
        PendingOperator::SurroundAdd => "sa",
    }
}

const fn ai_search_suffix(search: AiSearch) -> &'static str {
    match search {
        AiSearch::Next => "n",
        AiSearch::Prev => "l",
        AiSearch::Cover | AiSearch::CoverOrNext => "",
    }
}

fn push_literal_arg(out: &mut String, lit: LiteralArg) {
    match lit {
        LiteralArg::FindChar(FindCharKind::Forward) => out.push('f'),
        LiteralArg::FindChar(FindCharKind::Backward) => out.push('F'),
        LiteralArg::FindChar(FindCharKind::TillForward) => out.push('t'),
        LiteralArg::FindChar(FindCharKind::TillBackward) => out.push('T'),
        LiteralArg::ReplaceChar => out.push('r'),
        LiteralArg::SetMark => out.push('m'),
        LiteralArg::JumpMark { linewise: true } => out.push('\''),
        LiteralArg::JumpMark { linewise: false } => out.push('`'),
        LiteralArg::Register => out.push('"'),
        LiteralArg::RecordMacro => out.push('q'),
        LiteralArg::PlayMacro => out.push('@'),
        LiteralArg::TextObject { inner } => out.push(if inner { 'i' } else { 'a' }),
        LiteralArg::AiTextObject { inner, search } => {
            out.push(if inner { 'i' } else { 'a' });
            out.push_str(ai_search_suffix(search));
        }
        LiteralArg::SurroundAddChar => out.push_str("sa"),
        LiteralArg::SurroundDelete { search } => {
            out.push_str("sd");
            out.push_str(ai_search_suffix(search));
        }
        LiteralArg::SurroundReplaceInput { search } => {
            out.push_str("sr");
            out.push_str(ai_search_suffix(search));
        }
        LiteralArg::SurroundReplaceOutput { search, input } => {
            out.push_str("sr");
            out.push_str(ai_search_suffix(search));
            out.push(input);
        }
        LiteralArg::AiGoto { right: false } => out.push_str("g["),
        LiteralArg::AiGoto { right: true } => out.push_str("g]"),
    }
}

#[cfg(test)]
mod tests {
    use ruvi_core::editor::{BufferId, EditorState};

    use crate::ModalEngine;
    use crate::actions::Mode;
    use crate::scopes::{KeyCode, KeyModifiers, KeyPress, ScopeContext};

    fn press(engine: &mut ModalEngine, editor: &mut EditorState, key: KeyPress) {
        let ctx = ScopeContext::new(BufferId(1));
        for action in engine.handle_key(key, &ctx) {
            let _ = engine.execute_action(action, editor);
        }
    }

    #[test]
    fn recording_register_tracks_start_append_and_stop() {
        let mut editor = EditorState::new();
        let mut engine = ModalEngine::new();
        assert_eq!(engine.recording_register(), None);

        // `q` enters literal-arg substate without starting recording yet.
        press(&mut engine, &mut editor, KeyPress::char('q'));
        assert_eq!(engine.recording_register(), None);
        assert_eq!(engine.pending_command().as_deref(), Some("q"));

        // `qa` starts recording into register `a` and clears pending `q`.
        press(&mut engine, &mut editor, KeyPress::char('a'));
        assert_eq!(engine.recording_register(), Some('a'));
        assert_eq!(engine.pending_command(), None);

        // `q` stops recording.
        press(&mut engine, &mut editor, KeyPress::char('q'));
        assert_eq!(engine.recording_register(), None);

        // `qA` (uppercase register = append) reports register `a`.
        press(&mut engine, &mut editor, KeyPress::char('q'));
        press(&mut engine, &mut editor, KeyPress::char('A'));
        assert_eq!(engine.recording_register(), Some('a'));

        // Stop append recording.
        press(&mut engine, &mut editor, KeyPress::char('q'));
        assert_eq!(engine.recording_register(), None);
    }

    #[test]
    fn pending_command_formats_compound_register_count_operator_and_motion() {
        let mut editor = EditorState::new();
        editor.open_text("one two three four", None);
        let mut engine = ModalEngine::new();
        assert_eq!(engine.pending_command(), None);

        press(&mut engine, &mut editor, KeyPress::char('"'));
        assert_eq!(engine.pending_command().as_deref(), Some("\""));

        press(&mut engine, &mut editor, KeyPress::char('a'));
        assert_eq!(engine.pending_command().as_deref(), Some("\"a"));

        press(&mut engine, &mut editor, KeyPress::char('2'));
        assert_eq!(engine.pending_command().as_deref(), Some("\"a2"));

        press(&mut engine, &mut editor, KeyPress::char('d'));
        assert_eq!(engine.mode(), Mode::OperatorPending);
        assert_eq!(engine.pending_command().as_deref(), Some("\"a2d"));

        press(&mut engine, &mut editor, KeyPress::char('3'));
        assert_eq!(engine.pending_command().as_deref(), Some("\"a2d3"));

        press(&mut engine, &mut editor, KeyPress::char('w'));
        assert_eq!(engine.mode(), Mode::Normal);
        assert_eq!(engine.pending_command(), None);
    }

    #[test]
    fn pending_command_formats_literal_args_and_prefix_keys() {
        let mut editor = EditorState::new();
        editor.open_text("hello world", None);
        let mut engine = ModalEngine::new();

        for (key, expected) in [
            (KeyPress::char('f'), "f"),
            (KeyPress::char('r'), "r"),
            (KeyPress::char('m'), "m"),
            (KeyPress::char('q'), "q"),
            (KeyPress::char('g'), "g"),
            (KeyPress::ctrl('w'), "<C-w>"),
        ] {
            press(&mut engine, &mut editor, key);
            assert_eq!(
                engine.pending_command().as_deref(),
                Some(expected),
                "after {key:?}"
            );
            press(
                &mut engine,
                &mut editor,
                KeyPress::new(KeyCode::Esc, KeyModifiers::NONE),
            );
            assert_eq!(engine.pending_command(), None, "after Esc for {key:?}");
        }

        // Count + prefix key.
        press(&mut engine, &mut editor, KeyPress::char('2'));
        press(&mut engine, &mut editor, KeyPress::char('g'));
        assert_eq!(engine.pending_command().as_deref(), Some("2g"));
    }
}
